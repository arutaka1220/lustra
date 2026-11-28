//! Adapter from persisted Tauri export settings to the OS-independent core.

use super::{
    ColorSpace, ExportFormat, ExportJob, ExportSettings, ExportSize, FrameStyle, OriginalSize,
};
use lustra_core::{
    color::{AmbientGradient, OutputColorSpace},
    encoder::OutputFormat,
    geometry::{CanvasLayout, FrameKind, LayoutRequest, OutputSize},
    pipeline::{export_path, ExportRequest},
    raster::{BlurredBackground, CropTransform, EdgeStretch, SolidFrame},
    typography::{AnchoredText, TextAnchor, TextAnchorMode, TypographyEngine},
};
use std::cell::RefCell;

thread_local! {
    static TYPOGRAPHY: RefCell<TypographyEngine> = RefCell::new(TypographyEngine::new());
}

pub fn render(
    path: &std::path::Path,
    job: &ExportJob,
    settings: &ExportSettings,
) -> Result<Vec<u8>, String> {
    let format = match settings.format {
        ExportFormat::Jpeg => OutputFormat::Jpeg,
        ExportFormat::Png => OutputFormat::Png,
        ExportFormat::Webp => OutputFormat::Webp,
    };
    let size = match settings.size {
        ExportSize::Original(OriginalSize::Original) => OutputSize::Original,
        ExportSize::ShortEdge(edge) => OutputSize::ShortEdge(edge),
    };
    let frame_kind = if matches!(job.frame.style, FrameStyle::None) {
        FrameKind::None
    } else {
        FrameKind::Framed
    };
    let canvas = if job.frame.canvas_layout == "portraitCard" {
        CanvasLayout::PortraitCard
    } else {
        CanvasLayout::Standard
    };
    let layout = LayoutRequest {
        source_width: 0,
        source_height: 0,
        size,
        canvas,
        frame: frame_kind,
        padding_top: job.frame.top,
        padding_bottom: job.frame.bottom,
        padding_left: job.frame.left,
        padding_right: job.frame.right,
        portrait_ratio: job.frame.portrait_ratio,
        portrait_photo_size: job.frame.portrait_photo_size,
        portrait_vertical_position: job.frame.portrait_vertical_position,
    };
    let background = match job.frame.style {
        FrameStyle::Black => [0, 0, 0, 255],
        FrameStyle::White => [255, 255, 255, 255],
        FrameStyle::SoftWhite => [0xfa, 0xfa, 0xf8, 255],
        FrameStyle::SoftBlack => [0x24, 0x24, 0x24, 255],
        FrameStyle::Custom => parse_color(job.frame.custom_color.as_deref().unwrap_or("#000000")),
        FrameStyle::AmbientGradient => [0x77, 0x77, 0x77, 255],
        FrameStyle::EdgeStretch | FrameStyle::Blurred => [0x45, 0x48, 0x42, 255],
        FrameStyle::None => [0, 0, 0, 0],
    };
    let crop = CropTransform {
        x: job.crop.x,
        y: job.crop.y,
        width: job.crop.width,
        height: job.crop.height,
        rotation: job.crop.rotation,
    };
    let is_framed = !matches!(job.frame.style, FrameStyle::None);
    let inset_color = if job.frame.show_inset && is_framed {
        Some(
            if matches!(job.frame.style, FrameStyle::White | FrameStyle::SoftWhite) {
                [0x18, 0x19, 0x16, 0x61]
            } else {
                [255, 255, 255, 0x99]
            },
        )
    } else {
        None
    };
    let frame = SolidFrame {
        layout,
        background,
        crop: Some(crop),
        blurred_background: matches!(job.frame.style, FrameStyle::Blurred).then_some(
            BlurredBackground {
                strength: job.frame.blur_strength,
                brightness: job.frame.background_brightness / 100.0,
                opacity: job.frame.background_opacity / 100.0,
            },
        ),
        show_shadow: job.frame.show_shadow && is_framed,
        inset_color,
        edge_stretch: matches!(job.frame.style, FrameStyle::EdgeStretch).then_some(EdgeStretch {
            mirror: job.frame.edge_stretch_mode == "mirror",
            blur: job.frame.edge_stretch_blur,
            fade: job.frame.edge_stretch_fade,
        }),
        ambient_gradient: matches!(job.frame.style, FrameStyle::AmbientGradient).then_some(
            AmbientGradient {
                intensity: job.frame.ambient_intensity,
                softness: job.frame.ambient_softness,
                brightness: job.frame.ambient_brightness,
                edges_only: job.frame.ambient_color_source == "edges",
            },
        ),
    };
    let text = job
        .text
        .iter()
        .map(|item| {
            if item.text.contains('\0') || item.font_family.contains('\0') {
                return Err("The frame text or font contains an invalid character.".to_owned());
            }
            Ok(AnchoredText {
                text: &item.text,
                anchor: match item.anchor.as_str() {
                    "top-left" => TextAnchor::TopLeft,
                    "top-center" => TextAnchor::TopCenter,
                    "top-right" => TextAnchor::TopRight,
                    "center" => TextAnchor::Center,
                    "bottom-center" => TextAnchor::BottomCenter,
                    "bottom-right" => TextAnchor::BottomRight,
                    _ => TextAnchor::BottomLeft,
                },
                anchor_mode: if item.anchor_mode.as_deref() == Some("photo") {
                    TextAnchorMode::Photo
                } else {
                    TextAnchorMode::Canvas
                },
                x: item.x,
                y: item.y,
                size: item.size,
                font_family: &item.font_family,
                weight: item.weight.clamp(100, 900) as u16,
                color: parse_color(&item.color),
                opacity: item.opacity.unwrap_or(100.0),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let output_space = match settings.color_space {
        ColorSpace::Srgb => OutputColorSpace::Srgb,
        ColorSpace::Original => OutputColorSpace::Original,
    };
    TYPOGRAPHY.with(|typography| {
        let mut typography = typography.borrow_mut();
        let report_fonts = std::env::var_os("LUSTRA_EXPORT_FONT_REPORT").is_some();
        if report_fonts {
            typography.enable_font_source_report();
        }
        let result = export_path(
            path,
            ExportRequest {
                frame,
                text: &text,
                format,
                quality: settings.quality,
                color_space: output_space,
            },
            &mut typography,
        )
        .map_err(|error| error.to_string());
        if report_fonts {
            for font_path in typography.resolved_font_sources() {
                eprintln!("LUSTRA_FONT_SOURCE={}", font_path.display());
            }
        }
        result
    })
}

fn parse_color(value: &str) -> [u8; 4] {
    let value = value.strip_prefix('#').unwrap_or(value);
    match value.len() {
        6 if value.bytes().all(|byte| byte.is_ascii_hexdigit()) => u32::from_str_radix(value, 16)
            .map(|rgb| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255])
            .unwrap_or([255; 4]),
        8 if value.bytes().all(|byte| byte.is_ascii_hexdigit()) => u32::from_str_radix(value, 16)
            .map(|rgba| {
                [
                    (rgba >> 24) as u8,
                    (rgba >> 16) as u8,
                    (rgba >> 8) as u8,
                    rgba as u8,
                ]
            })
            .unwrap_or([255; 4]),
        _ => [255; 4],
    }
}
