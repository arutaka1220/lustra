//! Shaped text rasterization with system-font fallback.

use cosmic_text::{
    fontdb, Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight,
    Wrap,
};
use image::RgbaImage;
use std::path::PathBuf;

use crate::geometry::Rect;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlignment {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAnchor {
    TopLeft,
    TopCenter,
    TopRight,
    Center,
    #[default]
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAnchorMode {
    #[default]
    Canvas,
    Photo,
}

#[derive(Clone, Debug)]
pub struct AnchoredText<'a> {
    pub text: &'a str,
    pub anchor: TextAnchor,
    pub anchor_mode: TextAnchorMode,
    /// Offset from the anchor in 1080-reference units.
    pub x: f64,
    /// Positive values move down from the anchor, matching the live preview.
    pub y: f64,
    pub size: f64,
    pub font_family: &'a str,
    pub weight: u16,
    pub color: [u8; 4],
    pub opacity: f64,
}

#[derive(Clone, Debug)]
pub struct TextSpec<'a> {
    pub text: &'a str,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub font_family: &'a str,
    pub font_size: f32,
    pub line_height: f32,
    pub weight: u16,
    pub letter_spacing: f32,
    pub color: [u8; 4],
    pub alignment: TextAlignment,
}

pub struct TypographyEngine {
    fonts: FontSystem,
    raster_cache: SwashCache,
    track_font_sources: bool,
    font_sources: Vec<PathBuf>,
}

impl Default for TypographyEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TypographyEngine {
    /// Load installed fonts once and retain the shaped glyph cache across renders.
    pub fn new() -> Self {
        Self::with_font_system(FontSystem::new())
    }

    /// Load only the supplied font files. This is useful for deterministic
    /// rendering fixtures that must use the same font database on every OS.
    pub fn new_with_font_files(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let sources = paths.into_iter().map(fontdb::Source::File);
        Self::with_font_system(FontSystem::new_with_fonts(sources))
    }

    fn with_font_system(fonts: FontSystem) -> Self {
        Self {
            fonts,
            raster_cache: SwashCache::new(),
            track_font_sources: false,
            font_sources: Vec::new(),
        }
    }

    /// Enable recording the system font files that supplied shaped glyphs.
    /// Developer comparison tooling uses this to fingerprint font inputs.
    pub fn enable_font_source_report(&mut self) {
        self.track_font_sources = true;
    }

    pub fn resolved_font_sources(&self) -> &[PathBuf] {
        &self.font_sources
    }

    pub fn draw(&mut self, canvas: &mut RgbaImage, spec: &TextSpec<'_>) {
        if spec.text.is_empty()
            || !spec.font_size.is_finite()
            || spec.font_size <= 0.0
            || !spec.width.is_finite()
            || spec.width <= 0.0
            || !spec.height.is_finite()
            || spec.height <= 0.0
        {
            return;
        }

        let line_height = if spec.line_height.is_finite() && spec.line_height > 0.0 {
            spec.line_height
        } else {
            spec.font_size * 1.2
        };
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(spec.font_size, line_height));
        buffer.set_size(Some(spec.width as f32), Some(spec.height as f32));
        buffer.set_wrap(Wrap::None);
        let family = if spec.font_family.is_empty() {
            Family::SansSerif
        } else {
            Family::Name(spec.font_family)
        };
        let mut attrs = Attrs::new().family(family).weight(Weight(spec.weight));
        if spec.letter_spacing.is_finite() && spec.letter_spacing != 0.0 {
            attrs = attrs.letter_spacing(spec.letter_spacing / spec.font_size);
        }
        let alignment = match spec.alignment {
            TextAlignment::Left => Align::Left,
            TextAlignment::Center => Align::Center,
            TextAlignment::Right => Align::Right,
        };
        buffer.set_text(spec.text, &attrs, Shaping::Advanced, Some(alignment));
        if self.track_font_sources {
            buffer.shape_until_scroll(&mut self.fonts, false);
            for font_id in buffer
                .layout_runs()
                .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.font_id))
            {
                let Some((source, _)) = self.fonts.db().face_source(font_id) else {
                    continue;
                };
                let path = match source {
                    fontdb::Source::File(path) => path,
                    fontdb::Source::SharedFile(path, _) => path,
                    _ => continue,
                };
                if !self.font_sources.contains(&path) {
                    self.font_sources.push(path);
                }
            }
        }
        let base = Color::rgba(spec.color[0], spec.color[1], spec.color[2], spec.color[3]);
        let offset_x = finite_i32(spec.x);
        let offset_y = finite_i32(spec.y);
        let (canvas_width, canvas_height) = canvas.dimensions();
        buffer.draw(
            &mut self.fonts,
            &mut self.raster_cache,
            base,
            |x, y, width, height, color| {
                let mut color = color.as_rgba();
                color[3] = (u16::from(color[3]) * u16::from(spec.color[3]) / 255) as u8;
                for dy in 0..height {
                    let target_y = offset_y.saturating_add(y).saturating_add(dy as i32);
                    if target_y < 0 || target_y as u32 >= canvas_height {
                        continue;
                    }
                    for dx in 0..width {
                        let target_x = offset_x.saturating_add(x).saturating_add(dx as i32);
                        if target_x < 0 || target_x as u32 >= canvas_width {
                            continue;
                        }
                        blend(
                            canvas.get_pixel_mut(target_x as u32, target_y as u32),
                            color,
                        );
                    }
                }
            },
        );
    }

    /// Draw text using Lustra's canvas/photo anchors and 1080-reference offsets.
    pub fn draw_anchored(
        &mut self,
        canvas: &mut RgbaImage,
        spec: &AnchoredText<'_>,
        photo_bounds: Rect,
    ) {
        let (canvas_width, canvas_height) = canvas.dimensions();
        let bounds = match spec.anchor_mode {
            TextAnchorMode::Canvas => Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(canvas_width),
                height: f64::from(canvas_height),
            },
            TextAnchorMode::Photo => photo_bounds,
        };
        let (horizontal, vertical) = match spec.anchor {
            TextAnchor::TopLeft => (0.0, 0.0),
            TextAnchor::TopCenter => (0.5, 0.0),
            TextAnchor::TopRight => (1.0, 0.0),
            TextAnchor::Center => (0.5, 0.5),
            TextAnchor::BottomLeft => (0.0, 1.0),
            TextAnchor::BottomCenter => (0.5, 1.0),
            TextAnchor::BottomRight => (1.0, 1.0),
        };
        let unit = f64::from(canvas_width.min(canvas_height)) / 1080.0;
        let font_size = finite_positive(spec.size * unit, 0.0);
        if font_size <= 0.0 || spec.text.is_empty() || bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }
        let line_height = font_size * 1.2;
        let line_count = spec.text.split('\n').count() as f64;
        let height = line_height * line_count;
        let x = bounds.x + spec.x * unit;
        let y = bounds.y + vertical * bounds.height + spec.y * unit - vertical * height;
        let alignment = match horizontal {
            0.0 => TextAlignment::Left,
            0.5 => TextAlignment::Center,
            _ => TextAlignment::Right,
        };
        let opacity = finite_clamp(spec.opacity, 0.0, 100.0, 100.0) / 100.0;
        let mut color = spec.color;
        color[3] = (f64::from(color[3]) * opacity).round() as u8;
        self.draw(
            canvas,
            &TextSpec {
                text: spec.text,
                x,
                y,
                width: bounds.width,
                height,
                font_family: spec.font_family,
                font_size: font_size as f32,
                line_height: line_height as f32,
                weight: spec.weight.clamp(100, 900),
                letter_spacing: 0.0,
                color,
                alignment,
            },
        );
    }
}

fn finite_positive(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn finite_clamp(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn finite_i32(value: f64) -> i32 {
    if value.is_finite() {
        value
            .round()
            .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    } else {
        0
    }
}

fn blend(destination: &mut image::Rgba<u8>, source: [u8; 4]) {
    let alpha = u32::from(source[3]);
    if alpha == 0 {
        return;
    }
    let inverse = 255 - alpha;
    for (channel, source_channel) in source.iter().enumerate().take(3) {
        destination.0[channel] = ((u32::from(*source_channel) * alpha
            + u32::from(destination.0[channel]) * inverse
            + 127)
            / 255) as u8;
    }
    destination.0[3] = (alpha + u32::from(destination.0[3]) * inverse / 255).min(255) as u8;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;
    use image::{ImageBuffer, Rgba};

    #[test]
    fn shapes_and_draws_unicode_text_with_reusable_font_engine() {
        let mut engine = TypographyEngine::new();
        engine.enable_font_source_report();
        let mut canvas = ImageBuffer::from_pixel(420, 100, Rgba([0, 0, 0, 0]));
        engine.draw(
            &mut canvas,
            &TextSpec {
                text: "Lustra 日本語 — café",
                x: 8.0,
                y: 4.0,
                width: 400.0,
                height: 80.0,
                font_family: "",
                font_size: 28.0,
                line_height: 34.0,
                weight: 500,
                letter_spacing: 0.4,
                color: [245, 220, 180, 230],
                alignment: TextAlignment::Left,
            },
        );
        assert!(canvas.pixels().any(|pixel| pixel.0[3] > 0));
        assert!(canvas
            .pixels()
            .all(|pixel| pixel.0[0] == 0 || pixel.0[1] > 0));
        assert!(!engine.resolved_font_sources().is_empty());
        assert!(engine
            .resolved_font_sources()
            .iter()
            .all(|path| path.is_file()));
    }

    #[test]
    fn empty_or_invalid_text_bounds_do_not_draw() {
        let mut engine = TypographyEngine::new();
        let mut canvas = ImageBuffer::from_pixel(10, 10, Rgba([0, 0, 0, 0]));
        engine.draw(
            &mut canvas,
            &TextSpec {
                text: "ignored",
                x: 0.0,
                y: 0.0,
                width: f64::NAN,
                height: 10.0,
                font_family: "",
                font_size: 12.0,
                line_height: 14.0,
                weight: 400,
                letter_spacing: 0.0,
                color: [255, 255, 255, 255],
                alignment: TextAlignment::Left,
            },
        );
        assert!(canvas.pixels().all(|pixel| pixel.0 == [0, 0, 0, 0]));
    }

    #[test]
    fn photo_anchors_and_opacity_use_shared_canvas_units() {
        let mut engine = TypographyEngine::new();
        let mut top = RgbaImage::new(400, 200);
        let mut bottom = RgbaImage::new(400, 200);
        let bounds = Rect {
            x: 100.0,
            y: 40.0,
            width: 200.0,
            height: 120.0,
        };
        let top_spec = AnchoredText {
            text: "Anchor",
            anchor: TextAnchor::TopLeft,
            anchor_mode: TextAnchorMode::Photo,
            x: 0.0,
            y: 0.0,
            size: 80.0,
            font_family: "sans-serif",
            weight: 400,
            color: [255, 255, 255, 255],
            opacity: 50.0,
        };
        engine.draw_anchored(&mut top, &top_spec, bounds);
        let bottom_spec = AnchoredText {
            anchor: TextAnchor::BottomLeft,
            ..top_spec
        };
        engine.draw_anchored(&mut bottom, &bottom_spec, bounds);
        let top_pixels = top
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel.0[3] > 0)
            .collect::<Vec<_>>();
        let bottom_pixels = bottom
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel.0[3] > 0)
            .collect::<Vec<_>>();
        assert!(!top_pixels.is_empty());
        assert!(!bottom_pixels.is_empty());
        let top_y = top_pixels.iter().map(|(_, y, _)| *y).min().unwrap();
        let bottom_y = bottom_pixels.iter().map(|(_, y, _)| *y).min().unwrap();
        assert!(top_y < bottom_y);
        assert!(
            top_pixels.iter().all(|(_, _, pixel)| pixel.0[3] <= 128),
            "max alpha {}",
            top_pixels
                .iter()
                .map(|(_, _, pixel)| pixel.0[3])
                .max()
                .unwrap()
        );
        assert!(bottom_pixels.iter().all(|(x, _, _)| *x >= 100));
    }
}
