//! File-oriented export pipeline, independent of Tauri and the filesystem UI.

use crate::{
    color::OutputColorSpace,
    decoder::{self, DecodeError},
    encoder::{self, EncodeError, OutputFormat},
    raster::{render_color_managed_with_anchored_text, RenderError, SolidFrame},
    typography::{AnchoredText, TypographyEngine},
};
use std::{fmt, path::Path};

#[derive(Debug)]
pub enum ExportError {
    Decode(DecodeError),
    Render(RenderError),
    Encode(EncodeError),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decode(error) => write!(f, "{error}"),
            Self::Render(error) => write!(f, "{error}"),
            Self::Encode(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ExportError {}

impl From<DecodeError> for ExportError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}
impl From<RenderError> for ExportError {
    fn from(error: RenderError) -> Self {
        Self::Render(error)
    }
}
impl From<EncodeError> for ExportError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

pub struct ExportRequest<'a> {
    pub frame: SolidFrame,
    pub text: &'a [AnchoredText<'a>],
    pub format: OutputFormat,
    pub quality: u8,
    pub color_space: OutputColorSpace,
}

/// Export one supported image path. The source is only read; this function
/// never modifies it and returns the complete encoded output bytes.
pub fn export_path(
    source: &Path,
    request: ExportRequest<'_>,
    typography: &mut TypographyEngine,
) -> Result<Vec<u8>, ExportError> {
    let short_edge = match request.frame.layout.size {
        crate::geometry::OutputSize::Original => None,
        crate::geometry::OutputSize::ShortEdge(edge) => Some(edge),
    };
    let crop_fraction = request
        .frame
        .crop
        .map(|crop| (crop.width, crop.height))
        .unwrap_or((1.0, 1.0));
    let decoded = decoder::decode_path_with_profile_for_export(source, short_edge, crop_fraction)?;
    let mut frame = request.frame;
    frame.layout.source_width = decoded.source_dimensions.0;
    frame.layout.source_height = decoded.source_dimensions.1;
    let (pixels, profile) = render_color_managed_with_anchored_text(
        decoded.image,
        decoded.icc_profile.as_deref(),
        frame,
        request.text,
        typography,
        request.color_space,
    )?;
    Ok(encoder::encode_rgba_with_profile(
        &pixels,
        request.format,
        request.quality,
        Some(&profile),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry::{FrameKind, LayoutRequest},
        typography::TypographyEngine,
    };
    use image::{ImageBuffer, Rgba};
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn file_pipeline_converts_all_input_formats_to_every_output_format_at_unicode_paths() {
        let nonce = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("lustra-core-写真-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let image = ImageBuffer::from_fn(16, 8, |x, _y| {
            if x < 8 {
                Rgba([220, 40, 30, 255])
            } else {
                Rgba([20, 80, 220, 180])
            }
        });
        let mut typography = TypographyEngine::new();
        for input_format in [OutputFormat::Jpeg, OutputFormat::Png, OutputFormat::Webp] {
            let source = directory.join(format!("入力_日本.{:?}", input_format).to_lowercase());
            fs::write(
                &source,
                encoder::encode_rgba(&image, input_format, 90).unwrap(),
            )
            .unwrap();
            for output_format in [OutputFormat::Jpeg, OutputFormat::Png, OutputFormat::Webp] {
                let frame = SolidFrame {
                    layout: LayoutRequest {
                        source_width: 16,
                        source_height: 8,
                        frame: FrameKind::None,
                        ..LayoutRequest::default()
                    },
                    background: [0, 0, 0, 0],
                    crop: None,
                    blurred_background: None,
                    show_shadow: false,
                    inset_color: None,
                    edge_stretch: None,
                    ambient_gradient: None,
                };
                let bytes = export_path(
                    &source,
                    ExportRequest {
                        frame,
                        text: &[],
                        format: output_format,
                        quality: 88,
                        color_space: OutputColorSpace::Srgb,
                    },
                    &mut typography,
                )
                .unwrap();
                let decoded = image::load_from_memory(&bytes).unwrap();
                assert_eq!(decoded.width(), 16);
                assert_eq!(decoded.height(), 8);
            }
        }
        fs::remove_dir_all(directory).unwrap();
    }
}
