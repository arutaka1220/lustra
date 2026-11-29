use super::{
    destination::authorized_destination,
    metadata,
    output::{remove_output, write_output, OutputFile},
    rust_core, ExportJob, ExportSettings, ExportSize, RUN_SEQUENCE,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU8, AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
};
use tauri::{ipc::Channel, AppHandle, Manager};
use tauri_plugin_fs::FsExt;

static ACTIVE: Mutex<Option<ActiveRun>> = Mutex::new(None);
const RUNNING: u8 = 0;
const KEEP_OUTPUTS: u8 = 1;
const DELETE_OUTPUTS: u8 = 2;
const FINISHED: u8 = 3;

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

#[cfg(test)]
mod rust_engine_tests {
    use super::super::{
        get_export_capabilities, ColorSpace, ExportFormat, MetadataCorrections, OriginalSize,
    };
    use super::*;
    use exif::{experimental::Writer, Field, In, Reader, Tag, Value};
    use std::{
        fs,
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
