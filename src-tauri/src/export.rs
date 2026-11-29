use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::atomic::AtomicU64};

pub(crate) mod destination;
mod metadata;
mod output;
mod rust_core;
pub(crate) mod worker;

pub(super) static RUN_SEQUENCE: AtomicU64 = AtomicU64::new(1);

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
