//! CPU raster composition shared by every application target.

use crate::color::{
    ambient_gradient, from_srgb, to_srgb, AmbientGradient, ColorError, OutputColorSpace,
};
use crate::geometry::{
    calculate_layout, CanvasLayout, CanvasLayoutResult, FrameKind, LayoutRequest,
};
use crate::typography::{AnchoredText, TextSpec, TypographyEngine};
use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::{imageops, DynamicImage, ImageBuffer, Rgba, RgbaImage};
use std::fmt;

mod decorations;
mod effects;
mod transform;

use decorations::{blend_pixel, draw_inset, draw_shadow};
#[cfg(test)]
use effects::box_blur;
use effects::{make_blurred_background, make_edge_stretch};
use transform::{
    crop_bounds, crop_dimensions, rotate_cover, round_rect_dimension, round_rect_position,
};
#[cfg(test)]
mod tests;

#[derive(Debug)]
pub enum RenderError {
    Geometry(crate::geometry::GeometryError),
    Color(ColorError),
    BufferAllocation,
    Resize(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Geometry(error) => write!(f, "{error}"),
            Self::Color(error) => write!(f, "{error}"),
            Self::BufferAllocation => f.write_str("Could not allocate the output canvas."),
            Self::Resize(error) => write!(f, "Could not resize the image: {error}"),
        }
    }
}

impl std::error::Error for RenderError {}

impl From<crate::geometry::GeometryError> for RenderError {
    fn from(error: crate::geometry::GeometryError) -> Self {
        Self::Geometry(error)
    }
}

impl From<ColorError> for RenderError {
    fn from(error: ColorError) -> Self {
        Self::Color(error)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SolidFrame {
    pub layout: LayoutRequest,
    pub background: [u8; 4],
    pub crop: Option<CropTransform>,
    pub blurred_background: Option<BlurredBackground>,
    pub show_shadow: bool,
    pub inset_color: Option<[u8; 4]>,
    pub edge_stretch: Option<EdgeStretch>,
    pub ambient_gradient: Option<AmbientGradient>,
}

#[derive(Clone, Copy, Debug)]
pub struct BlurredBackground {
    pub strength: f64,
    pub brightness: f64,
    pub opacity: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct EdgeStretch {
    pub mirror: bool,
    pub blur: f64,
    pub fade: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct CropTransform {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Degrees clockwise, matching the editor's canvas rotation direction.
    pub rotation: f64,
}

impl Default for CropTransform {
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

/// Composite an image onto a single-color frame using the shared canvas rules.
/// Higher-level style, crop, text, and color management settings are layered
/// onto this low-level CPU rendering operation.
pub fn render_solid_frame(
    source: &DynamicImage,
    request: SolidFrame,
) -> Result<RgbaImage, RenderError> {
    render_solid_frame_rgba(&source.to_rgba8(), request)
}

fn render_solid_frame_rgba(
    source: &RgbaImage,
    request: SolidFrame,
) -> Result<RgbaImage, RenderError> {
    render_solid_frame_rgba_with_layout(source, request).map(|(image, _)| image)
}

fn render_solid_frame_rgba_with_layout(
    source: &RgbaImage,
    request: SolidFrame,
) -> Result<(RgbaImage, CanvasLayoutResult), RenderError> {
    let layout = frame_layout(source, request)?;
    let photo = prepare_photo(source, request, layout)?;
    let mut canvas = frame_backdrop(&photo, layout, request);
    draw_frame_foreground(&mut canvas, &photo, layout, request);
    Ok((canvas, layout))
}

fn frame_layout(
    source: &RgbaImage,
    request: SolidFrame,
) -> Result<CanvasLayoutResult, RenderError> {
    let source_geometry = (
        if request.layout.source_width > 0 {
            request.layout.source_width
        } else {
            source.width()
        },
        if request.layout.source_height > 0 {
            request.layout.source_height
        } else {
            source.height()
        },
    );
    let (layout_crop_width, layout_crop_height) = request
        .crop
        .map(|crop| crop_dimensions(source_geometry.0, source_geometry.1, crop))
        .unwrap_or(source_geometry);
    // The existing renderer derives Standard and Frame None canvas sizes from
    // the uncropped source. Portrait Card is the exception: its canvas follows
    // the cropped photo dimensions.
    let (layout_width, layout_height) = if request.layout.canvas == CanvasLayout::PortraitCard {
        (layout_crop_width, layout_crop_height)
    } else {
        source_geometry
    };
    let mut layout = calculate_layout(LayoutRequest {
        source_width: layout_width,
        source_height: layout_height,
        ..request.layout
    })?;
    if request.layout.canvas == CanvasLayout::Standard && request.layout.frame != FrameKind::None {
        let crop_aspect = f64::from(layout_crop_width) / f64::from(layout_crop_height);
        let image_aspect = layout.image.width / layout.image.height;
        if crop_aspect > image_aspect {
            let height = layout.image.width / crop_aspect;
            layout.image.y += (layout.image.height - height) / 2.0;
            layout.image.height = height;
        } else {
            let width = layout.image.height * crop_aspect;
            layout.image.x += (layout.image.width - width) / 2.0;
            layout.image.width = width;
        }
    }
    Ok(layout)
}

fn prepare_photo(
    source: &RgbaImage,
    request: SolidFrame,
    layout: CanvasLayoutResult,
) -> Result<RgbaImage, RenderError> {
    let (crop_left, crop_top, crop_width, crop_height) = request
        .crop
        .map(|crop| crop_bounds(source, crop))
        .unwrap_or((0, 0, source.width(), source.height()));
    // Crop directly from the decoded source into the final photo rectangle.
    // This avoids allocating and rotating a full-resolution crop when the
    // requested output is only a short-edge export.
    let target_width = round_rect_dimension(layout.image.width)?;
    let target_height = round_rect_dimension(layout.image.height)?;
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
        .crop(
            f64::from(crop_left),
            f64::from(crop_top),
            f64::from(crop_width),
            f64::from(crop_height),
        );
    let mut photo = RgbaImage::new(target_width, target_height);
    Resizer::new()
        .resize(source, &mut photo, Some(&options))
        .map_err(|error| RenderError::Resize(error.to_string()))?;
    if let Some(crop) = request.crop {
        photo = rotate_cover(&photo, crop.rotation);
    }
    Ok(photo)
}

fn frame_backdrop(photo: &RgbaImage, layout: CanvasLayoutResult, request: SolidFrame) -> RgbaImage {
    let mut canvas = ImageBuffer::from_pixel(layout.width, layout.height, Rgba(request.background));
    if let Some(ambient) = request.ambient_gradient {
        let backdrop = ambient_gradient(photo, ambient);
        let backdrop = imageops::resize(
            &backdrop,
            layout.width,
            layout.height,
            imageops::FilterType::Lanczos3,
        );
        imageops::overlay(&mut canvas, &backdrop, 0, 0);
    }
    if let Some(edge) = request.edge_stretch {
        let backdrop = make_edge_stretch(photo, layout, edge);
        for (x, y, pixel) in canvas.enumerate_pixels_mut() {
            let backdrop_x = x * backdrop.width() / layout.width;
            let backdrop_y = y * backdrop.height() / layout.height;
            blend_pixel(pixel, backdrop.get_pixel(backdrop_x, backdrop_y).0);
        }
    }
    if let Some(blur) = request.blurred_background {
        let backdrop =
            make_blurred_background(photo, layout.width, layout.height, request.background, blur);
        let (backdrop_width, backdrop_height) = backdrop.dimensions();
        for (x, y, pixel) in canvas.enumerate_pixels_mut() {
            *pixel = *backdrop.get_pixel(
                x * backdrop_width / layout.width,
                y * backdrop_height / layout.height,
            );
        }
    }
    canvas
}

fn draw_frame_foreground(
    canvas: &mut RgbaImage,
    photo: &RgbaImage,
    layout: CanvasLayoutResult,
    request: SolidFrame,
) {
    let unit = f64::from(layout.width.min(layout.height)) / 1080.0;
    if request.show_shadow {
        draw_shadow(canvas, layout.image, layout.visible_image, unit);
    }
    imageops::overlay(
        canvas,
        photo,
        round_rect_position(layout.image.x),
        round_rect_position(layout.image.y),
    );
    if let Some(color) = request.inset_color {
        draw_inset(canvas, layout.visible_image, color, unit);
    }
}

/// Render a frame and its shaped text overlays through the same CPU image path.
pub fn render_frame_with_text(
    source: &DynamicImage,
    frame: SolidFrame,
    text: &[TextSpec<'_>],
    typography: &mut TypographyEngine,
) -> Result<RgbaImage, RenderError> {
    let mut output = render_solid_frame(source, frame)?;
    for item in text {
        typography.draw(&mut output, item);
    }
    Ok(output)
}

/// Render a frame and text in sRGB, then convert and tag the selected output space.
pub fn render_color_managed(
    source: DynamicImage,
    source_icc: Option<&[u8]>,
    frame: SolidFrame,
    text: &[TextSpec<'_>],
    typography: &mut TypographyEngine,
    output_space: OutputColorSpace,
) -> Result<(RgbaImage, Vec<u8>), RenderError> {
    let working = to_srgb(source, source_icc)?;
    let mut output = render_solid_frame_rgba(&working.image, frame)?;
    for item in text {
        typography.draw(&mut output, item);
    }
    Ok(from_srgb(output, &working, output_space)?)
}

/// Render app-style text anchors against the exact photo bounds used by the frame renderer.
pub fn render_color_managed_with_anchored_text(
    source: DynamicImage,
    source_icc: Option<&[u8]>,
    frame: SolidFrame,
    text: &[AnchoredText<'_>],
    typography: &mut TypographyEngine,
    output_space: OutputColorSpace,
) -> Result<(RgbaImage, Vec<u8>), RenderError> {
    let working = to_srgb(source, source_icc)?;
    let (mut output, layout) = render_solid_frame_rgba_with_layout(&working.image, frame)?;
    for item in text {
        typography.draw_anchored(&mut output, item, layout.visible_image);
    }
    Ok(from_srgb(output, &working, output_space)?)
}
