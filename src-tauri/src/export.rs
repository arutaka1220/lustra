use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, Metadata, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
};
use tauri::{ipc::Channel, AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_fs::FsExt;

mod metadata;
mod rust_core;

fn available_memory_bytes() -> u64 {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    system.available_memory()
}

fn export_worker_count(
    job_count: usize,
    original_size: bool,
    cpu_count: usize,
    available_memory: u64,
) -> usize {
    if original_size || cpu_count < 6 || available_memory < 12 * 1024 * 1024 * 1024 {
        1
    } else {
        job_count.min(2)
    }
}

#[cfg(test)]
mod export_worker_tests {
    use super::export_worker_count;

    const PLENTY_OF_MEMORY: u64 = 16 * 1024 * 1024 * 1024;

    #[test]
    fn full_resolution_exports_are_serial() {
        assert_eq!(export_worker_count(50, true, 12, PLENTY_OF_MEMORY), 1);
    }

    #[test]
    fn short_edge_exports_are_serial_on_small_cpu_or_memory_budgets() {
        assert_eq!(export_worker_count(50, false, 4, PLENTY_OF_MEMORY), 1);
        assert_eq!(
            export_worker_count(50, false, 12, 8 * 1024 * 1024 * 1024),
            1
        );
    }

    #[test]
    fn short_edge_export_parallelism_is_capped_at_two() {
        assert_eq!(export_worker_count(1, false, 12, PLENTY_OF_MEMORY), 1);
        assert_eq!(export_worker_count(2, false, 12, PLENTY_OF_MEMORY), 2);
        assert_eq!(export_worker_count(50, false, 12, PLENTY_OF_MEMORY), 2);
    }
}

/// Render one explicit export job through the shared Rust core for baseline tooling.
/// This is developer-only and is not registered as a Tauri command.
pub fn render_export_core_example(
    source: PathBuf,
    job_json: &str,
    settings_json: &str,
) -> Result<Vec<u8>, String> {
    let settings: ExportSettings =
        serde_json::from_str(settings_json).map_err(|error| error.to_string())?;
    if matches!(settings.size, ExportSize::ShortEdge(0)) {
        return Err("Invalid export size.".to_owned());
    }
    let mut job: ExportJob = serde_json::from_str(job_json).map_err(|error| error.to_string())?;
    job.path = source.clone();
    let bytes = rust_core::render(&source, &job, &settings)?;
    match metadata::filtered_exif(&source, &settings, &job.metadata)? {
        Some(metadata) => metadata::attach_exif(bytes, metadata, settings.format),
        None => Ok(bytes),
    }
}

static DESTINATION: Mutex<Option<DestinationGrant>> = Mutex::new(None);
static ACTIVE: Mutex<Option<ActiveRun>> = Mutex::new(None);
static RUN_SEQUENCE: AtomicU64 = AtomicU64::new(1);
const RUNNING: u8 = 0;
const KEEP_OUTPUTS: u8 = 1;
const DELETE_OUTPUTS: u8 = 2;
const FINISHED: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Jpeg,
    Png,
    Webp,
}

impl ExportFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum OriginalSize {
    Original,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum ExportSize {
    Original(OriginalSize),
    ShortEdge(u32),
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ColorSpace {
    Srgb,
    Original,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSettings {
    format: ExportFormat,
    size: ExportSize,
    quality: u8,
    keep_camera: bool,
    keep_lens: bool,
    keep_exposure: bool,
    keep_date: bool,
    keep_gps: bool,
    keep_serial: bool,
    apply_metadata_corrections: bool,
    color_space: ColorSpace,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportJob {
    id: String,
    path: PathBuf,
    frame: Frame,
    #[serde(default)]
    crop: Crop,
    #[serde(default)]
    text: Vec<TextItem>,
    #[serde(default)]
    metadata: MetadataCorrections,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Crop {
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default = "one")]
    width: f64,
    #[serde(default = "one")]
    height: f64,
    #[serde(default)]
    rotation: f64,
}
fn one() -> f64 {
    1.0
}
impl Default for Crop {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            rotation: 0.0,
        }
    }
}

#[derive(Clone, Default, Deserialize)]
pub struct MetadataCorrections {
    camera: Option<String>,
    lens: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum FrameStyle {
    None,
    Black,
    White,
    Blurred,
    #[serde(alias = "softWhite")]
    SoftWhite,
    #[serde(alias = "softBlack")]
    SoftBlack,
    Custom,
    #[serde(alias = "ambientGradient")]
    AmbientGradient,
    #[serde(alias = "edgeStretch")]
    EdgeStretch,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Frame {
    style: FrameStyle,
    #[serde(default)]
    canvas_layout: String,
    #[serde(default = "portrait_ratio_default")]
    portrait_ratio: f64,
    #[serde(default = "portrait_size_default")]
    portrait_photo_size: f64,
    #[serde(default)]
    portrait_vertical_position: f64,
    #[serde(default)]
    custom_color: Option<String>,
    top: f64,
    bottom: f64,
    left: f64,
    right: f64,
    blur_strength: f64,
    background_brightness: f64,
    #[serde(default = "full_opacity")]
    background_opacity: f64,
    show_inset: bool,
    show_shadow: bool,
    #[serde(default = "ambient_intensity_default")]
    ambient_intensity: f64,
    #[serde(default = "ambient_softness_default")]
    ambient_softness: f64,
    #[serde(default)]
    ambient_brightness: f64,
    #[serde(default = "ambient_source_default")]
    ambient_color_source: String,
    #[serde(default = "edge_mode_default")]
    edge_stretch_mode: String,
    #[serde(default = "edge_blur_default")]
    edge_stretch_blur: f64,
    #[serde(default = "edge_fade_default")]
    edge_stretch_fade: f64,
}

fn portrait_ratio_default() -> f64 {
    0.8
}
fn portrait_size_default() -> f64 {
    80.0
}

fn ambient_intensity_default() -> f64 {
    85.0
}
fn ambient_softness_default() -> f64 {
    65.0
}
fn ambient_source_default() -> String {
    "fullImage".to_owned()
}
fn edge_mode_default() -> String {
    "extend".to_owned()
}
fn edge_blur_default() -> f64 {
    8.0
}
fn edge_fade_default() -> f64 {
    12.0
}

fn full_opacity() -> f64 {
    100.0
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextItem {
    text: String,
    #[serde(default = "bottom_left")]
    anchor: String,
    x: f64,
    y: f64,
    size: f64,
    font_family: String,
    weight: u32,
    color: String,
    #[serde(default)]
    opacity: Option<f64>,
    #[serde(default)]
    anchor_mode: Option<String>,
}

fn bottom_left() -> String {
    "bottom-left".to_owned()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportCapabilities {
    formats: Vec<ExportFormat>,
    metadata_formats: Vec<ExportFormat>,
    icc_formats: Vec<ExportFormat>,
}

#[tauri::command]
pub fn get_export_capabilities() -> ExportCapabilities {
    let formats = vec![ExportFormat::Jpeg, ExportFormat::Png, ExportFormat::Webp];
    ExportCapabilities {
        metadata_formats: formats.clone(),
        icc_formats: formats.clone(),
        formats,
    }
}

#[cfg(test)]
mod rust_engine_tests {
    use super::*;
    use exif::{experimental::Writer, Field, In, Reader, Tag, Value};
    use std::{
        io::Cursor,
        sync::atomic::{AtomicU64, Ordering},
    };

    const SOURCE_PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0x12,
        0x16, 0xf1, 0x4d, 0x00, 0x00, 0x00, 0x11, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0x00, 0x41, 0x30, 0xfa, 0x3f, 0x03, 0x00, 0x3e, 0xd5, 0x05, 0xfb, 0xa8, 0x2e,
        0x2f, 0x4d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    struct ScratchDirectory(PathBuf);

    impl ScratchDirectory {
        fn new() -> Self {
            let nonce = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "lustra-rust-export-写真-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for ScratchDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn job(path: PathBuf) -> ExportJob {
        serde_json::from_value(serde_json::json!({
            "id": "cross-platform-export",
            "path": path,
            "frame": {
                "style": "white",
                "canvasLayout": "standard",
                "top": 12.0,
                "bottom": 12.0,
                "left": 12.0,
                "right": 12.0,
                "blurStrength": 20.0,
                "backgroundBrightness": 100.0,
                "showInset": true,
                "showShadow": true
            },
            "text": [{
                "text": "写真 Lustra",
                "anchor": "bottom-center",
                "x": 0.0,
                "y": -2.0,
                "size": 12.0,
                "fontFamily": "Arial",
                "weight": 700,
                "color": "#202020",
                "opacity": 90.0
            }]
        }))
        .unwrap()
    }

    fn settings(format: ExportFormat) -> ExportSettings {
        ExportSettings {
            format,
            size: ExportSize::Original(OriginalSize::Original),
            quality: 90,
            keep_camera: true,
            keep_lens: false,
            keep_exposure: false,
            keep_date: false,
            keep_gps: false,
            keep_serial: false,
            apply_metadata_corrections: true,
            color_space: ColorSpace::Srgb,
        }
    }

    fn source_with_exif() -> Vec<u8> {
        let fields = [
            (
                Tag::Make,
                In::PRIMARY,
                Value::Ascii(vec![b"NIKON".to_vec()]),
            ),
            (
                Tag::Model,
                In::PRIMARY,
                Value::Ascii(vec![b"Old Camera".to_vec()]),
            ),
            (
                Tag::BodySerialNumber,
                In::PRIMARY,
                Value::Ascii(vec![b"private-serial".to_vec()]),
            ),
            (
                Tag::GPSLatitudeRef,
                In::PRIMARY,
                Value::Ascii(vec![b"N".to_vec()]),
            ),
        ]
        .into_iter()
        .map(|(tag, ifd_num, value)| Field {
            tag,
            ifd_num,
            value,
        })
        .collect::<Vec<_>>();
        let mut writer = Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        let mut payload = Cursor::new(Vec::new());
        writer.write(&mut payload, false).unwrap();
        metadata::attach_exif(SOURCE_PNG.to_vec(), payload.into_inner(), ExportFormat::Png).unwrap()
    }

    #[test]
    fn rust_renderer_is_advertised_for_every_export_format() {
        assert_eq!(
            get_export_capabilities().formats,
            [ExportFormat::Jpeg, ExportFormat::Png, ExportFormat::Webp]
        );
    }

    #[test]
    fn shared_export_path_renders_unicode_jobs_and_applies_metadata_privacy_for_every_format() {
        let directory = ScratchDirectory::new();
        let source_path = directory.0.join("旅行写真.png");
        let source = source_with_exif();
        fs::write(&source_path, &source).unwrap();
        let export_job = job(source_path.clone());

        for format in [ExportFormat::Jpeg, ExportFormat::Png, ExportFormat::Webp] {
            let export_settings = settings(format);
            let pixels = rust_core::render(&source_path, &export_job, &export_settings).unwrap();
            let filtered = metadata::filtered_exif(
                &source_path,
                &export_settings,
                &MetadataCorrections {
                    camera: Some("NIKON New Camera".to_owned()),
                    lens: None,
                },
            )
            .unwrap()
            .unwrap();
            let output = metadata::attach_exif(pixels, filtered, format).unwrap();
            let output_path = directory.0.join(format!("出力.{}", format.extension()));
            fs::write(&output_path, &output).unwrap();
            assert_eq!(fs::read(&source_path).unwrap(), source);

            let decoded = lustra_core::decoder::decode_reader(Cursor::new(output)).unwrap();
            assert!(decoded.width() > 0 && decoded.height() > 0);
            let parsed = Reader::new()
                .read_from_container(&mut Cursor::new(fs::read(output_path).unwrap()))
                .unwrap();
            assert!(matches!(
                &parsed.get_field(Tag::Model, In::PRIMARY).unwrap().value,
                Value::Ascii(values) if values[0] == b"New Camera"
            ));
            assert!(parsed
                .get_field(Tag::BodySerialNumber, In::PRIMARY)
                .is_none());
            assert!(parsed.get_field(Tag::GPSLatitudeRef, In::PRIMARY).is_none());
        }
    }

    #[test]
    fn native_export_batch_continues_after_failure_and_retries_only_that_photo() {
        let directory = ScratchDirectory::new();
        let sources = directory.0.join("sources");
        let destination = directory.0.join("output");
        fs::create_dir(&sources).unwrap();
        fs::create_dir(&destination).unwrap();
        let source_bytes = SOURCE_PNG.to_vec();
        let mut jobs = Vec::with_capacity(100);
        let missing_path = sources.join("missing.png");
        let mut failed_job = job(missing_path);
        failed_job.id = "photo-000".to_owned();
        jobs.push(failed_job.clone());
        let mut source_paths = Vec::with_capacity(99);
        for index in 1..100 {
            let source = sources.join(format!("写真-{index:03}.png"));
            fs::write(&source, &source_bytes).unwrap();
            source_paths.push(source.clone());
            let mut export_job = job(source);
            export_job.id = format!("photo-{index:03}");
            jobs.push(export_job);
        }

        let first_events = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
        run_export_with(
            destination.clone(),
            &jobs,
            &settings(ExportFormat::Png),
            event_channel(first_events.clone()),
            Arc::new(AtomicU8::new(RUNNING)),
            "batch-100",
            render_test_job,
        );

        let first_events = first_events.lock().unwrap();
        let photo_events = first_events
            .iter()
            .filter(|event| event["type"] == "photo")
            .collect::<Vec<_>>();
        assert_eq!(photo_events.len(), 100);
        assert_eq!(
            photo_events
                .iter()
                .filter(|event| event["outcome"]["type"] == "failed")
                .count(),
            1
        );
        assert_eq!(
            photo_events
                .iter()
                .filter(|event| event["outcome"]["type"] == "success")
                .count(),
            99
        );
        assert_eq!(first_events.last().unwrap()["type"], "finished");
        drop(first_events);
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 99);
        for source in &source_paths {
            assert_eq!(fs::read(source).unwrap(), source_bytes);
        }

        failed_job.path = source_paths[0].clone();
        let retry_events = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
        run_export_with(
            destination.clone(),
            &[failed_job],
            &settings(ExportFormat::Png),
            event_channel(retry_events.clone()),
            Arc::new(AtomicU8::new(RUNNING)),
            "retry-failed",
            render_test_job,
        );
        let retry_events = retry_events.lock().unwrap();
        assert_eq!(retry_events[0]["id"], "photo-000");
        assert_eq!(retry_events[0]["outcome"]["type"], "success");
        drop(retry_events);

        let outputs = fs::read_dir(destination)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(outputs.len(), 100);
        for output in outputs {
            let decoded =
                lustra_core::decoder::decode_reader(Cursor::new(fs::read(output).unwrap()))
                    .unwrap();
            assert_eq!((decoded.width(), decoded.height()), (4, 3));
        }
    }

    fn event_channel(events: Arc<Mutex<Vec<serde_json::Value>>>) -> Channel<ExportEvent> {
        Channel::new(move |message: tauri::ipc::InvokeResponseBody| {
            if let tauri::ipc::InvokeResponseBody::Json(json) = message {
                events
                    .lock()
                    .unwrap()
                    .push(serde_json::from_str(&json).unwrap());
            }
            Ok(())
        })
    }

    fn render_test_job(
        destination: &Path,
        job: &ExportJob,
        settings: &ExportSettings,
        status: &AtomicU8,
        run_id: &str,
        index: usize,
    ) -> Result<Option<OutputFile>, String> {
        let source = job
            .path
            .canonicalize()
            .map_err(|error| format!("Cannot access the source photo: {error}"))?;
        render_file(&source, destination, job, settings, status, run_id, index)
    }
}

#[derive(Deserialize, Serialize)]
struct DestinationGrant {
    path: PathBuf,
    identity: (u64, u64),
}

fn grant_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|directory| directory.join("export-destination.json"))
}

fn save_grant(app: &AppHandle, grant: &DestinationGrant) -> io::Result<()> {
    let path = grant_path(app)
        .ok_or_else(|| io::Error::other("Application data directory unavailable"))?;
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid application data directory"))?;
    fs::create_dir_all(directory)?;
    let nonce = RUN_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = directory.join(format!(
        "export-destination-{}-{nonce}.tmp",
        std::process::id()
    ));
    let metadata = write_new(&temporary, &serde_json::to_vec(grant)?)?;
    let temporary = TemporaryOutput::new(temporary, &metadata);
    fs::rename(&temporary.path, path)
}

#[tauri::command]
pub async fn choose_export_destination(
    app: AppHandle,
    default_path: Option<PathBuf>,
    title: Option<String>,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app
            .dialog()
            .file()
            .set_title(title.as_deref().unwrap_or("Choose export folder"));
        if let Some(path) = default_path.filter(|path| path.is_dir()) {
            dialog = dialog.set_directory(path);
        }
        let Some(selected) = dialog.blocking_pick_folder() else {
            return Ok(None);
        };
        let path = selected.into_path().map_err(|error| error.to_string())?;
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        let displayed_path = path
            .to_str()
            .ok_or("The destination path is not valid UTF-8.")?
            .to_owned();
        let metadata = path.metadata().map_err(|error| error.to_string())?;
        let grant = DestinationGrant {
            path,
            identity: file_identity(&metadata),
        };
        let mut destination = DESTINATION.lock().map_err(|error| error.to_string())?;
        let _ = save_grant(&app, &grant);
        *destination = Some(grant);
        Ok(Some(displayed_path))
    })
    .await
    .map_err(|error| error.to_string())?
}

fn authorized_destination(app: &AppHandle, path: &Path) -> Option<PathBuf> {
    let resolved = path.canonicalize().ok()?;
    let metadata = resolved.metadata().ok()?;
    let mut stored = DESTINATION.lock().ok()?;
    if stored.is_none() {
        let path = grant_path(app)?;
        let bytes = fs::read(path).ok()?;
        *stored = serde_json::from_slice(&bytes).ok();
    }
    let grant = stored.as_ref()?;
    (metadata.is_dir() && grant.path == resolved && grant.identity == file_identity(&metadata))
        .then_some(resolved)
}

#[tauri::command]
pub fn check_export_destination(app: AppHandle, destination: PathBuf) -> bool {
    authorized_destination(&app, &destination).is_some()
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CancelPolicy {
    Keep,
    Delete,
}

struct ActiveRun {
    id: String,
    status: Arc<AtomicU8>,
}

#[derive(Clone, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ExportEvent {
    Photo {
        id: String,
        outcome: ExportOutcome,
        processed: usize,
        total: usize,
    },
    Finished {
        cancelled: bool,
        cleanup_errors: Vec<String>,
        deleted_ids: Vec<String>,
    },
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ExportOutcome {
    Success { path: String },
    Failed { message: String },
}

#[tauri::command]
pub fn begin_export(
    app: AppHandle,
    destination: PathBuf,
    jobs: Vec<ExportJob>,
    settings: ExportSettings,
    on_event: Channel<ExportEvent>,
) -> Result<String, String> {
    let destination = authorized_destination(&app, &destination)
        .ok_or("Select the destination folder in Lustra before exporting.")?;
    if jobs.is_empty() {
        return Err("There are no photos to export.".to_owned());
    }
    if jobs.iter().any(|job| !job.path.is_absolute()) {
        return Err("Every export job needs an absolute source path.".to_owned());
    }
    let unique_ids: HashSet<_> = jobs.iter().map(|job| &job.id).collect();
    if unique_ids.len() != jobs.len() {
        return Err("The export batch contains duplicate job IDs.".to_owned());
    }
    if matches!(settings.size, ExportSize::ShortEdge(edge) if ![720, 1080, 1440, 2160].contains(&edge))
    {
        return Err("The short edge needs to be 720, 1080, 1440, or 2160 pixels.".to_owned());
    }
    if !(1..=100).contains(&settings.quality) {
        return Err("Quality must be between 1 and 100.".to_owned());
    }

    let id = format!(
        "{}-{}",
        std::process::id(),
        RUN_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    let status = Arc::new(AtomicU8::new(RUNNING));
    register_active_run(&id, status.clone())?;
    let worker_id = id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        run_export(
            app,
            destination,
            &jobs,
            &settings,
            on_event,
            status,
            &worker_id,
        )
    });
    Ok(id)
}

fn register_active_run(id: &str, status: Arc<AtomicU8>) -> Result<(), String> {
    let mut active = ACTIVE.lock().map_err(|error| error.to_string())?;
    if active.is_some() {
        return Err("An export is already running.".to_owned());
    }
    *active = Some(ActiveRun {
        id: id.to_owned(),
        status,
    });
    Ok(())
}

#[cfg(test)]
mod active_run_tests {
    use super::*;

    #[test]
    fn duplicate_registration_keeps_the_original_run_and_status() {
        let first_status = Arc::new(AtomicU8::new(RUNNING));
        let second_status = Arc::new(AtomicU8::new(RUNNING));

        register_active_run("first", first_status.clone()).unwrap();
        let duplicate = register_active_run("second", second_status.clone());

        assert!(duplicate.unwrap_err().contains("already running"));
        let active = ACTIVE.lock().unwrap();
        let current = active.as_ref().expect("first run remains active");
        assert_eq!(current.id, "first");
        assert!(Arc::ptr_eq(&current.status, &first_status));
        drop(active);
        *ACTIVE.lock().unwrap() = None;
    }
}

#[tauri::command]
pub fn cancel_export(run_id: String, policy: CancelPolicy) -> Result<(), String> {
    let active = ACTIVE.lock().map_err(|error| error.to_string())?;
    let Some(run) = active.as_ref().filter(|run| run.id == run_id) else {
        return Ok(());
    };
    let status = match policy {
        CancelPolicy::Keep => KEEP_OUTPUTS,
        CancelPolicy::Delete => DELETE_OUTPUTS,
    };
    let _ = run
        .status
        .compare_exchange(RUNNING, status, Ordering::AcqRel, Ordering::Acquire);
    Ok(())
}

struct OutputFile {
    path: PathBuf,
    metadata: Metadata,
}

fn render_one(
    app: &AppHandle,
    destination: &Path,
    job: &ExportJob,
    settings: &ExportSettings,
    status: &AtomicU8,
    run_id: &str,
    index: usize,
) -> Result<Option<OutputFile>, String> {
    let source = job
        .path
        .canonicalize()
        .map_err(|error| format!("Cannot access the source photo: {error}"))?;
    if !source.is_file()
        || !(app.fs_scope().is_allowed(&source) || app.asset_protocol_scope().is_allowed(&source))
    {
        return Err("The source photo needs to be selected or relinked in Lustra.".to_owned());
    }
    let is_photo = source.extension().is_some_and(|extension| {
        ["jpg", "jpeg", "png", "webp"]
            .iter()
            .any(|supported| extension.eq_ignore_ascii_case(supported))
    });
    if !is_photo {
        return Err("The source is not a supported image file.".to_owned());
    }

    render_file(&source, destination, job, settings, status, run_id, index)
}

fn render_file(
    source: &Path,
    destination: &Path,
    job: &ExportJob,
    settings: &ExportSettings,
    status: &AtomicU8,
    run_id: &str,
    index: usize,
) -> Result<Option<OutputFile>, String> {
    let bytes = rust_core::render(source, job, settings)?;
    if status.load(Ordering::Acquire) != RUNNING {
        return Ok(None);
    }

    let metadata = metadata::filtered_exif(source, settings, &job.metadata)?;
    let bytes = match metadata {
        Some(metadata) => metadata::attach_exif(bytes, metadata, settings.format)?,
        None => bytes,
    };
    if status.load(Ordering::Acquire) != RUNNING {
        return Ok(None);
    }

    let stem = job
        .path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or("Invalid photo filename.")?;
    write_output(destination, stem, settings.format, &bytes, run_id, index)
        .map(Some)
        .map_err(|error| format!("Cannot write the output file: {error}"))
}

fn run_export(
    app: AppHandle,
    destination: PathBuf,
    jobs: &[ExportJob],
    settings: &ExportSettings,
    events: Channel<ExportEvent>,
    status: Arc<AtomicU8>,
    run_id: &str,
) {
    run_export_with(
        destination,
        jobs,
        settings,
        events,
        status,
        run_id,
        |destination, job, settings, status, run_id, index| {
            render_one(&app, destination, job, settings, status, run_id, index)
        },
    );
}

fn run_export_with<F>(
    destination: PathBuf,
    jobs: &[ExportJob],
    settings: &ExportSettings,
    events: Channel<ExportEvent>,
    status: Arc<AtomicU8>,
    run_id: &str,
    render_job: F,
) where
    F: Fn(
            &Path,
            &ExportJob,
            &ExportSettings,
            &AtomicU8,
            &str,
            usize,
        ) -> Result<Option<OutputFile>, String>
        + Send
        + Sync,
{
    let cpu_count = std::thread::available_parallelism().map_or(1, usize::from);
    let worker_count = export_worker_count(
        jobs.len(),
        matches!(settings.size, ExportSize::Original(_)),
        cpu_count,
        available_memory_bytes(),
    );
    let next_job = AtomicUsize::new(0);
    let (sent, received) = mpsc::channel();
    let mut written = Vec::new();
    let mut processed = 0;

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            let sent = sent.clone();
            let next_job = &next_job;
            let status = &status;
            let destination = &destination;
            let render_job = &render_job;
            scope.spawn(move || {
                while status.load(Ordering::Acquire) == RUNNING {
                    let index = next_job.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(index) else { break };
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        render_job(destination, job, settings, status, run_id, index)
                    }))
                    .unwrap_or_else(|_| Err("The image renderer stopped unexpectedly.".to_owned()));
                    if sent.send((job, outcome)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(sent);
        for (job, result) in received {
            let outcome = match result {
                Ok(Some(output)) => {
                    let path = output.path.to_string_lossy().into_owned();
                    written.push((job.id.clone(), output));
                    ExportOutcome::Success { path }
                }
                Ok(None) => continue,
                Err(message) => ExportOutcome::Failed { message },
            };
            processed += 1;
            if events
                .send(ExportEvent::Photo {
                    id: job.id.clone(),
                    outcome,
                    processed,
                    total: jobs.len(),
                })
                .is_err()
            {
                let _ = status.compare_exchange(
                    RUNNING,
                    KEEP_OUTPUTS,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
        }
    });

    let final_status = status.swap(FINISHED, Ordering::AcqRel);
    let mut cleanup_errors = Vec::new();
    let mut deleted_ids = Vec::new();
    if final_status == DELETE_OUTPUTS {
        for (id, output) in written {
            match remove_output(&output) {
                Ok(()) => deleted_ids.push(id),
                Err(error) => cleanup_errors.push(format!("{}: {error}", output.path.display())),
            }
        }
    }
    if let Ok(mut active) = ACTIVE.lock() {
        *active = None;
    }
    let _ = events.send(ExportEvent::Finished {
        cancelled: final_status != RUNNING,
        cleanup_errors,
        deleted_ids,
    });
}

struct TemporaryOutput {
    path: PathBuf,
    identity: (u64, u64),
}

impl TemporaryOutput {
    fn new(path: PathBuf, metadata: &Metadata) -> Self {
        Self {
            path,
            identity: file_identity(metadata),
        }
    }
}

impl Drop for TemporaryOutput {
    fn drop(&mut self) {
        remove_if_owned(&self.path, self.identity);
    }
}

fn remove_if_owned(path: &Path, identity: (u64, u64)) {
    if fs::symlink_metadata(path)
        .is_ok_and(|file| file.is_file() && file_identity(&file) == identity)
    {
        let _ = fs::remove_file(path);
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<Metadata> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        file.metadata()
    })();
    if result.is_err() {
        let identity = file.metadata().ok().as_ref().map(file_identity);
        drop(file);
        if let Some(identity) = identity {
            remove_if_owned(path, identity);
        }
    }
    result
}

fn write_output(
    directory: &Path,
    stem: &str,
    format: ExportFormat,
    bytes: &[u8],
    run_id: &str,
    index: usize,
) -> io::Result<OutputFile> {
    let temporary_path = directory.join(format!(".lustra-export-{run_id}-{index}.tmp"));
    let metadata = write_new(&temporary_path, bytes)?;
    let temporary = TemporaryOutput::new(temporary_path, &metadata);
    let mut can_link = true;
    for number in 1..=10_000 {
        let extra = if number == 1 {
            String::new()
        } else {
            format!("_{number}")
        };
        let path = directory.join(format!("{stem}_framed{extra}.{}", format.extension()));
        if can_link {
            match fs::hard_link(&temporary.path, &path) {
                Ok(()) => return Ok(OutputFile { path, metadata }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error)
                    if [
                        io::ErrorKind::Unsupported,
                        io::ErrorKind::PermissionDenied,
                        io::ErrorKind::CrossesDevices,
                    ]
                    .contains(&error.kind()) =>
                {
                    can_link = false
                }
                Err(error) => return Err(error),
            }
        }

        // Some removable and network volumes cannot create hard links. Use a
        // no-replace create there and remove an incomplete file on write failure.
        match write_new(&path, bytes) {
            Ok(metadata) => return Ok(OutputFile { path, metadata }),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "All numbered output names already exist.",
    ))
}

fn remove_output(output: &OutputFile) -> io::Result<()> {
    let current = match fs::symlink_metadata(&output.path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !current.is_file()
        || current.len() != output.metadata.len()
        || current.modified().ok() != output.metadata.modified().ok()
        || file_identity(&current) != file_identity(&output.metadata)
    {
        return Err(io::Error::other(
            "The file changed after export and was left in place.",
        ));
    }
    fs::remove_file(&output.path)
}

#[cfg(unix)]
fn file_identity(metadata: &Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (metadata.dev(), metadata.ino())
}

#[cfg(not(unix))]
fn file_identity(metadata: &Metadata) -> (u64, u64) {
    let created = metadata
        .created()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
    created.map_or((0, 0), |time| {
        (time.as_secs(), u64::from(time.subsec_nanos()))
    })
}

#[cfg(test)]
mod export_file_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    struct ScratchDirectory(PathBuf);

    impl ScratchDirectory {
        fn new() -> Self {
            let nonce = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "lustra-export-output-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for ScratchDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn output_collision_is_numbered_and_cancel_cleanup_preserves_replaced_files() {
        let directory = ScratchDirectory::new();
        let existing = directory.0.join("photo_framed.jpg");
        fs::write(&existing, b"existing output").unwrap();
        let output = write_output(
            &directory.0,
            "photo",
            ExportFormat::Jpeg,
            b"rendered bytes",
            "test",
            0,
        )
        .unwrap();
        assert_eq!(output.path.file_name().unwrap(), "photo_framed_2.jpg");
        assert_eq!(fs::read(&existing).unwrap(), b"existing output");

        let replacement = directory.0.join("replacement.jpg");
        fs::write(&replacement, b"a different file written by another process").unwrap();
        fs::rename(replacement, &output.path).unwrap();
        assert!(remove_output(&output).is_err());
        assert_eq!(
            fs::read(&output.path).unwrap(),
            b"a different file written by another process"
        );
    }
}
