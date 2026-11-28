//! CPU raster composition shared by every application target.

use crate::color::{
    ambient_gradient, from_srgb, to_srgb, AmbientGradient, ColorError, OutputColorSpace,
};
use crate::geometry::{calculate_layout, CanvasLayout, FrameKind, LayoutRequest};
use crate::typography::{AnchoredText, TextSpec, TypographyEngine};
use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::{imageops, DynamicImage, ImageBuffer, Rgba, RgbaImage};
use std::fmt;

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
) -> Result<(RgbaImage, crate::geometry::CanvasLayoutResult), RenderError> {
    let (crop_left, crop_top, crop_width, crop_height) = request
        .crop
        .map(|crop| crop_bounds(source, crop))
        .unwrap_or((0, 0, source.width(), source.height()));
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
    let mut canvas = ImageBuffer::from_pixel(layout.width, layout.height, Rgba(request.background));
    if let Some(ambient) = request.ambient_gradient {
        let backdrop = ambient_gradient(&photo, ambient);
        let backdrop = imageops::resize(
            &backdrop,
            layout.width,
            layout.height,
            imageops::FilterType::Lanczos3,
        );
        imageops::overlay(&mut canvas, &backdrop, 0, 0);
    }
    if let Some(edge) = request.edge_stretch {
        let backdrop = make_edge_stretch(&photo, layout, edge);
        for (x, y, pixel) in canvas.enumerate_pixels_mut() {
            let backdrop_x = x * backdrop.width() / layout.width;
            let backdrop_y = y * backdrop.height() / layout.height;
            blend_pixel(pixel, backdrop.get_pixel(backdrop_x, backdrop_y).0);
        }
    }
    if let Some(blur) = request.blurred_background {
        let backdrop = make_blurred_background(
            &photo,
            layout.width,
            layout.height,
            request.background,
            blur,
        );
        let (backdrop_width, backdrop_height) = backdrop.dimensions();
        for (x, y, pixel) in canvas.enumerate_pixels_mut() {
            *pixel = *backdrop.get_pixel(
                x * backdrop_width / layout.width,
                y * backdrop_height / layout.height,
            );
        }
    }
    let unit = f64::from(layout.width.min(layout.height)) / 1080.0;
    if request.show_shadow {
        draw_shadow(&mut canvas, layout.image, layout.visible_image, unit);
    }
    imageops::overlay(
        &mut canvas,
        &photo,
        round_rect_position(layout.image.x),
        round_rect_position(layout.image.y),
    );
    if let Some(color) = request.inset_color {
        draw_inset(&mut canvas, layout.visible_image, color, unit);
    }
    Ok((canvas, layout))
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

fn make_blurred_background(
    source: &RgbaImage,
    width: u32,
    height: u32,
    matte: [u8; 4],
    settings: BlurredBackground,
) -> RgbaImage {
    let scale = (640.0 / f64::from(width.max(height))).min(1.0);
    let layer_width = (f64::from(width) * scale).round().max(1.0) as u32;
    let layer_height = (f64::from(height) * scale).round().max(1.0) as u32;
    let blur =
        finite_clamp(settings.strength, 0.0, 120.0, 0.0) * f64::from(width.min(height)) / 1080.0;
    let cover = ((f64::from(width) + 4.0 * blur) / f64::from(source.width()))
        .max((f64::from(height) + 4.0 * blur) / f64::from(source.height()));
    let image_width = (f64::from(source.width()) * cover * scale).round().max(1.0) as u32;
    let image_height = (f64::from(source.height()) * cover * scale)
        .round()
        .max(1.0) as u32;
    let resized = imageops::resize(
        source,
        image_width,
        image_height,
        imageops::FilterType::Lanczos3,
    );
    let left = image_width.saturating_sub(layer_width) / 2;
    let top = image_height.saturating_sub(layer_height) / 2;
    let mut layer = imageops::crop_imm(&resized, left, top, layer_width, layer_height).to_image();
    let radius = (blur * scale).round() as u32;
    for _ in 0..3 {
        if radius > 0 {
            layer = box_blur(&layer, radius);
        }
    }
    let brightness = finite_clamp(settings.brightness, 0.0, 2.0, 1.0);
    let opacity = finite_clamp(settings.opacity, 0.0, 1.0, 1.0);
    for pixel in layer.pixels_mut() {
        let alpha = f64::from(pixel.0[3]) / 255.0 * opacity;
        for (channel, matte_channel) in matte.iter().enumerate().take(3) {
            let foreground = (f64::from(pixel.0[channel]) * brightness).clamp(0.0, 255.0);
            pixel.0[channel] =
                (foreground * alpha + f64::from(*matte_channel) * (1.0 - alpha)).round() as u8;
        }
        pixel.0[3] = 255;
    }
    layer
}

fn make_edge_stretch(
    source: &RgbaImage,
    layout: crate::geometry::CanvasLayoutResult,
    settings: EdgeStretch,
) -> RgbaImage {
    let scale = (640.0 / f64::from(layout.width.max(layout.height))).min(1.0);
    let (width, height) = (
        (f64::from(layout.width) * scale).round().max(1.0) as u32,
        (f64::from(layout.height) * scale).round().max(1.0) as u32,
    );
    let image = crate::geometry::Rect {
        x: layout.image.x * scale,
        y: layout.image.y * scale,
        width: layout.image.width * scale,
        height: layout.image.height * scale,
    };
    let visible = crate::geometry::Rect {
        x: layout.visible_image.x * scale,
        y: layout.visible_image.y * scale,
        width: layout.visible_image.width * scale,
        height: layout.visible_image.height * scale,
    };
    let image_width = image.width.round().max(1.0) as u32;
    let image_height = image.height.round().max(1.0) as u32;
    let resized = imageops::resize(
        source,
        image_width,
        image_height,
        imageops::FilterType::Lanczos3,
    );
    let mut layer = RgbaImage::new(width, height);
    imageops::overlay(
        &mut layer,
        &resized,
        round_rect_position(image.x),
        round_rect_position(image.y),
    );
    let left = visible
        .x
        .floor()
        .clamp(0.0, f64::from(width.saturating_sub(1))) as u32;
    let right = ((visible.x + visible.width).ceil() - 1.0)
        .clamp(0.0, f64::from(width.saturating_sub(1))) as u32;
    let top = visible
        .y
        .floor()
        .clamp(0.0, f64::from(height.saturating_sub(1))) as u32;
    let bottom = ((visible.y + visible.height).ceil() - 1.0)
        .clamp(0.0, f64::from(height.saturating_sub(1))) as u32;
    if left > right || top > bottom {
        return layer;
    }
    let original = layer.clone();
    let fade = finite_clamp(settings.fade, 0.0, 40.0, 12.0)
        * f64::from(layout.width.min(layout.height))
        / 1080.0
        * scale;
    let depth = fade.round().max(1.0) as u32;
    for y in 0..height {
        for x in 0..width {
            if (left..=right).contains(&x) && (top..=bottom).contains(&y) {
                continue;
            }
            let sx = edge_coordinate(x, left, right, settings.mirror);
            let sy = edge_coordinate(y, top, bottom, settings.mirror);
            let ix = edge_inward(x, left, right, depth);
            let iy = edge_inward(y, top, bottom, depth);
            let dx = left.saturating_sub(x).max(x.saturating_sub(right));
            let dy = top.saturating_sub(y).max(y.saturating_sub(bottom));
            let distance = dx.max(dy);
            let t = if fade > 0.0 {
                (1.0 - f64::from(distance) / fade).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let weight = t * t * (3.0 - 2.0 * t);
            let edge = original.get_pixel(sx, sy).0;
            let inward = original.get_pixel(ix, iy).0;
            let pixel = layer.get_pixel_mut(x, y);
            for channel in 0..4 {
                pixel.0[channel] = (f64::from(edge[channel]) * (1.0 - weight)
                    + f64::from(inward[channel]) * weight)
                    .round() as u8;
            }
        }
    }
    let blur = finite_clamp(settings.blur, 0.0, 40.0, 8.0)
        * f64::from(layout.width.min(layout.height))
        / 1080.0
        * scale;
    if blur >= 0.5 {
        let radius = blur.round() as u32;
        for _ in 0..3 {
            layer = box_blur(&layer, radius);
        }
    }
    layer
}

fn edge_coordinate(value: u32, start: u32, end: u32, mirror: bool) -> u32 {
    if value < start {
        if mirror {
            start + (start - value - 1) % (end - start + 1)
        } else {
            start
        }
    } else if value > end {
        if mirror {
            end - (value - end - 1) % (end - start + 1)
        } else {
            end
        }
    } else {
        value
    }
}

fn edge_inward(value: u32, start: u32, end: u32, depth: u32) -> u32 {
    if value < start {
        start.saturating_add(depth).min(end)
    } else if value > end {
        end.saturating_sub(depth).max(start)
    } else {
        value
    }
}

fn box_blur(source: &RgbaImage, radius: u32) -> RgbaImage {
    let (width, height) = source.dimensions();
    if width == 0 || height == 0 || radius == 0 {
        return source.clone();
    }
    let radius = radius.min(width.max(height));
    let mut horizontal = RgbaImage::new(width, height);
    let mut output = RgbaImage::new(width, height);
    blur_lines(source, &mut horizontal, width, height, radius, true);
    blur_lines(&horizontal, &mut output, height, width, radius, false);
    output
}

fn blur_lines(
    source: &RgbaImage,
    output: &mut RgbaImage,
    line_length: u32,
    line_count: u32,
    radius: u32,
    horizontal: bool,
) {
    let last = line_length - 1;
    let diameter = u64::from(radius) * 2 + 1;
    for line in 0..line_count {
        let mut sums = [0u64; 4];
        let first = source
            .get_pixel(
                if horizontal { 0 } else { line },
                if horizontal { line } else { 0 },
            )
            .0;
        for (channel, sum) in sums.iter_mut().enumerate() {
            *sum = u64::from(first[channel]) * (u64::from(radius) + 1);
        }
        for index in 1..=radius {
            let position = index.min(last);
            let (x, y) = if horizontal {
                (position, line)
            } else {
                (line, position)
            };
            let pixel = source.get_pixel(x, y).0;
            for (channel, sum) in sums.iter_mut().enumerate() {
                *sum += u64::from(pixel[channel]);
            }
        }
        for index in 0..line_length {
            let (x, y) = if horizontal {
                (index, line)
            } else {
                (line, index)
            };
            let pixel = output.get_pixel_mut(x, y);
            for (channel, sum) in sums.iter().enumerate() {
                pixel.0[channel] = ((*sum + u64::from(radius)) / diameter) as u8;
            }
            let incoming = index.saturating_add(radius).saturating_add(1).min(last);
            let outgoing = index.saturating_sub(radius);
            let (incoming_x, incoming_y) = if horizontal {
                (incoming, line)
            } else {
                (line, incoming)
            };
            let (outgoing_x, outgoing_y) = if horizontal {
                (outgoing, line)
            } else {
                (line, outgoing)
            };
            let incoming_pixel = source.get_pixel(incoming_x, incoming_y).0;
            let outgoing_pixel = source.get_pixel(outgoing_x, outgoing_y).0;
            for channel in 0..4 {
                sums[channel] += u64::from(incoming_pixel[channel]);
                sums[channel] -= u64::from(outgoing_pixel[channel]);
            }
        }
    }
}

fn draw_shadow(
    canvas: &mut RgbaImage,
    image: crate::geometry::Rect,
    visible: crate::geometry::Rect,
    unit: f64,
) {
    let (width, height) = canvas.dimensions();
    if width == 0 || height == 0 {
        return;
    }
    let scale = (640.0 / f64::from(width.max(height))).min(1.0);
    let (layer_width, layer_height) = (
        (f64::from(width) * scale).round().max(1.0) as u32,
        (f64::from(height) * scale).round().max(1.0) as u32,
    );
    let mut mask = RgbaImage::from_pixel(layer_width, layer_height, Rgba([0, 0, 0, 0]));
    let shadow_rect = crate::geometry::Rect {
        x: image.x,
        y: image.y - 4.0 * unit,
        ..image
    };
    fill_rect(&mut mask, shadow_rect, scale, [0, 0, 0, 255]);
    let radius = (8.0 * unit * scale).round() as u32;
    for _ in 0..3 {
        if radius > 0 {
            mask = box_blur(&mask, radius);
        }
    }
    for y in 0..height {
        for x in 0..width {
            let px = x * layer_width / width;
            let py = y * layer_height / height;
            let alpha = u32::from(mask.get_pixel(px, py).0[3]) * 76 / 255;
            let inside = f64::from(x) >= visible.x
                && f64::from(x) < visible.x + visible.width
                && f64::from(y) >= visible.y
                && f64::from(y) < visible.y + visible.height;
            if inside || alpha == 0 {
                continue;
            }
            let pixel = canvas.get_pixel_mut(x, y);
            for channel in pixel.0.iter_mut().take(3) {
                *channel = ((u32::from(*channel) * (255 - alpha) + 127) / 255) as u8;
            }
        }
    }
}

fn fill_rect(canvas: &mut RgbaImage, rect: crate::geometry::Rect, scale: f64, color: [u8; 4]) {
    let (width, height) = canvas.dimensions();
    let left = (rect.x * scale).floor().max(0.0) as u32;
    let top = (rect.y * scale).floor().max(0.0) as u32;
    let right = ((rect.x + rect.width) * scale)
        .ceil()
        .clamp(0.0, f64::from(width)) as u32;
    let bottom = ((rect.y + rect.height) * scale)
        .ceil()
        .clamp(0.0, f64::from(height)) as u32;
    for y in top.min(height)..bottom {
        for x in left.min(width)..right {
            canvas.put_pixel(x, y, Rgba(color));
        }
    }
}

fn draw_inset(canvas: &mut RgbaImage, visible: crate::geometry::Rect, color: [u8; 4], unit: f64) {
    let inset = 7.0 * unit;
    let thickness = unit.max(1.0);
    let left = (visible.x + inset).ceil().max(0.0) as u32;
    let top = (visible.y + inset).ceil().max(0.0) as u32;
    let right = (visible.x + visible.width - inset).floor().max(0.0) as u32;
    let bottom = (visible.y + visible.height - inset).floor().max(0.0) as u32;
    let (width, height) = canvas.dimensions();
    if right <= left || bottom <= top {
        return;
    }
    let t = (thickness.round() as u32).max(1);
    for y in top.min(height)..bottom.min(height) {
        for x in left.min(width)..right.min(width) {
            if x - left < t || right - x <= t || y - top < t || bottom - y <= t {
                blend_pixel(canvas.get_pixel_mut(x, y), color);
            }
        }
    }
}

fn blend_pixel(destination: &mut Rgba<u8>, source: [u8; 4]) {
    let alpha = u32::from(source[3]);
    for (channel, source_channel) in source.iter().enumerate().take(3) {
        destination.0[channel] = ((u32::from(*source_channel) * alpha
            + u32::from(destination.0[channel]) * (255 - alpha)
            + 127)
            / 255) as u8;
    }
    destination.0[3] = (alpha + u32::from(destination.0[3]) * (255 - alpha) / 255).min(255) as u8;
}

fn crop_bounds(source: &RgbaImage, crop: CropTransform) -> (u32, u32, u32, u32) {
    crop_rect(source.width(), source.height(), crop)
}

fn crop_dimensions(source_width: u32, source_height: u32, crop: CropTransform) -> (u32, u32) {
    let (_, _, width, height) = crop_rect(source_width, source_height, crop);
    (width, height)
}

fn crop_rect(source_width: u32, source_height: u32, crop: CropTransform) -> (u32, u32, u32, u32) {
    let x = finite_clamp(crop.x, 0.0, 0.999, 0.0);
    let y = finite_clamp(crop.y, 0.0, 0.999, 0.0);
    let width = finite_clamp(crop.width, 0.001, 1.0 - x, 1.0);
    let height = finite_clamp(crop.height, 0.001, 1.0 - y, 1.0);
    let left = (x * f64::from(source_width)).floor() as u32;
    let top = (y * f64::from(source_height)).floor() as u32;
    let right = ((x + width) * f64::from(source_width))
        .ceil()
        .min(f64::from(source_width)) as u32;
    let bottom = ((y + height) * f64::from(source_height))
        .ceil()
        .min(f64::from(source_height)) as u32;
    (left, top, (right - left).max(1), (bottom - top).max(1))
}

fn rotate_cover(source: &RgbaImage, rotation: f64) -> RgbaImage {
    let angle = finite_clamp(rotation, -3600.0, 3600.0, 0.0).to_radians();
    if angle.abs() < 1e-12 {
        return source.clone();
    }
    let (width, height) = source.dimensions();
    let (w, h) = (f64::from(width), f64::from(height));
    let (sin, cos) = angle.sin_cos();
    let abs_cos = cos.abs();
    let abs_sin = sin.abs();
    let cover = (w / (w * abs_cos + h * abs_sin)).max(h / (h * abs_cos + w * abs_sin));
    let mut output = RgbaImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let dx = f64::from(x) + 0.5 - w / 2.0;
            let dy = f64::from(y) + 0.5 - h / 2.0;
            let source_x = (cos * dx + sin * dy) / cover + w / 2.0 - 0.5;
            let source_y = (-sin * dx + cos * dy) / cover + h / 2.0 - 0.5;
            *output.get_pixel_mut(x, y) = sample_bilinear(source, source_x, source_y);
        }
    }
    output
}

fn sample_bilinear(image: &RgbaImage, x: f64, y: f64) -> Rgba<u8> {
    let max_x = f64::from(image.width().saturating_sub(1));
    let max_y = f64::from(image.height().saturating_sub(1));
    let (x, y) = (x.clamp(0.0, max_x), y.clamp(0.0, max_y));
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = (
        (x0 + 1).min(image.width() - 1),
        (y0 + 1).min(image.height() - 1),
    );
    let (fx, fy) = (x - f64::from(x0), y - f64::from(y0));
    let p00 = image.get_pixel(x0, y0).0;
    let p10 = image.get_pixel(x1, y0).0;
    let p01 = image.get_pixel(x0, y1).0;
    let p11 = image.get_pixel(x1, y1).0;
    let mut result = [0; 4];
    for channel in 0..4 {
        let top = f64::from(p00[channel]) * (1.0 - fx) + f64::from(p10[channel]) * fx;
        let bottom = f64::from(p01[channel]) * (1.0 - fx) + f64::from(p11[channel]) * fx;
        result[channel] = (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8;
    }
    Rgba(result)
}

fn finite_clamp(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn round_rect_dimension(value: f64) -> Result<u32, RenderError> {
    let value = value.round();
    if !value.is_finite() || value < 1.0 || value > f64::from(u32::MAX) {
        return Err(RenderError::BufferAllocation);
    }
    Ok(value as u32)
}

fn round_rect_position(value: f64) -> i64 {
    if value.is_finite() {
        value.round().clamp(i64::MIN as f64, i64::MAX as f64) as i64
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{CanvasLayout, FrameKind, OutputSize};

    fn source(width: u32, height: u32, color: [u8; 4]) -> DynamicImage {
        DynamicImage::ImageRgba8(ImageBuffer::from_pixel(width, height, Rgba(color)))
    }

    #[test]
    fn solid_frame_places_photo_and_keeps_background_color() {
        let output = render_solid_frame(
            &source(4, 2, [10, 20, 30, 255]),
            SolidFrame {
                layout: LayoutRequest {
                    source_width: 4,
                    source_height: 2,
                    padding_left: 25.0,
                    padding_right: 25.0,
                    ..LayoutRequest::default()
                },
                background: [240, 230, 220, 255],
                crop: None,
                blurred_background: None,
                show_shadow: false,
                inset_color: None,
                edge_stretch: None,
                ambient_gradient: None,
            },
        )
        .unwrap();
        assert_eq!(output.dimensions(), (8, 2));
        assert_eq!(output.get_pixel(0, 0).0, [240, 230, 220, 255]);
        assert_eq!(output.get_pixel(2, 0).0, [10, 20, 30, 255]);
        assert_eq!(output.get_pixel(5, 1).0, [10, 20, 30, 255]);
        assert_eq!(output.get_pixel(7, 1).0, [240, 230, 220, 255]);
    }

    #[test]
    fn none_style_preserves_source_canvas_dimensions() {
        let output = render_solid_frame(
            &source(4, 2, [1, 2, 3, 255]),
            SolidFrame {
                layout: LayoutRequest {
                    source_width: 4,
                    source_height: 2,
                    frame: FrameKind::None,
                    size: OutputSize::Original,
                    padding_top: 30.0,
                    ..LayoutRequest::default()
                },
                background: [0, 0, 0, 0],
                crop: None,
                blurred_background: None,
                show_shadow: false,
                inset_color: None,
                edge_stretch: None,
                ambient_gradient: None,
            },
        )
        .unwrap();
        assert_eq!(output.dimensions(), (4, 2));
        assert_eq!(output.get_pixel(3, 1).0, [1, 2, 3, 255]);
    }

    #[test]
    fn portrait_photo_is_clipped_to_canvas() {
        let output = render_solid_frame(
            &source(4, 6, [9, 8, 7, 255]),
            SolidFrame {
                layout: LayoutRequest {
                    source_width: 4,
                    source_height: 6,
                    canvas: CanvasLayout::PortraitCard,
                    portrait_vertical_position: 0.5,
                    ..LayoutRequest::default()
                },
                background: [255, 255, 255, 255],
                crop: None,
                blurred_background: None,
                show_shadow: false,
                inset_color: None,
                edge_stretch: None,
                ambient_gradient: None,
            },
        )
        .unwrap();
        assert_eq!(output.height(), 5);
        assert!(output
            .pixels()
            .all(|pixel| { pixel.0 == [9, 8, 7, 255] || pixel.0 == [255, 255, 255, 255] }));
    }

    #[test]
    fn crop_uses_normalized_coordinates_before_layout() {
        let source = DynamicImage::ImageRgba8(ImageBuffer::from_fn(4, 2, |x, _| {
            image::Rgba([x as u8 * 50, 0, 0, 255])
        }));
        let output = render_solid_frame(
            &source,
            SolidFrame {
                layout: LayoutRequest {
                    source_width: 4,
                    source_height: 2,
                    frame: FrameKind::None,
                    ..LayoutRequest::default()
                },
                background: [0, 0, 0, 0],
                crop: Some(CropTransform {
                    x: 0.5,
                    y: 0.0,
                    width: 0.5,
                    height: 1.0,
                    rotation: 0.0,
                }),
                blurred_background: None,
                show_shadow: false,
                inset_color: None,
                edge_stretch: None,
                ambient_gradient: None,
            },
        )
        .unwrap();
        // Frame None keeps the original canvas dimensions while fitting the
        // selected crop into that canvas, matching the legacy export path.
        assert_eq!(output.dimensions(), (4, 2));
        assert!((70..=120).contains(&output.get_pixel(0, 0).0[0]));
        assert!((130..=180).contains(&output.get_pixel(3, 1).0[0]));
    }

    #[test]
    fn arbitrary_rotation_keeps_the_crop_canvas_size() {
        let source = DynamicImage::ImageRgba8(ImageBuffer::from_fn(3, 2, |x, y| {
            image::Rgba([x as u8 * 80, y as u8 * 120, 0, 255])
        }));
        let output = render_solid_frame(
            &source,
            SolidFrame {
                layout: LayoutRequest {
                    source_width: 3,
                    source_height: 2,
                    frame: FrameKind::None,
                    ..LayoutRequest::default()
                },
                background: [0, 0, 0, 0],
                crop: Some(CropTransform {
                    rotation: 23.5,
                    ..CropTransform::default()
                }),
                blurred_background: None,
                show_shadow: false,
                inset_color: None,
                edge_stretch: None,
                ambient_gradient: None,
            },
        )
        .unwrap();
        assert_eq!(output.dimensions(), (3, 2));
        assert!(output.pixels().all(|pixel| pixel.0[3] == 255));
    }

    #[test]
    fn blurred_background_softens_source_and_composites_over_matte() {
        let source = ImageBuffer::from_fn(100, 100, |x, _| {
            if x < 50 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        });
        let output = make_blurred_background(
            &source,
            100,
            100,
            [20, 30, 40, 255],
            BlurredBackground {
                strength: 120.0,
                brightness: 1.0,
                opacity: 0.0,
            },
        );
        assert_eq!(output.get_pixel(50, 50).0, [20, 30, 40, 255]);

        let output = make_blurred_background(
            &source,
            100,
            100,
            [20, 30, 40, 255],
            BlurredBackground {
                strength: 120.0,
                brightness: 1.0,
                opacity: 1.0,
            },
        );
        let seam = output.get_pixel(50, 50).0;
        assert!(seam[0] > 0 && seam[2] > 0);
        assert_eq!(seam[3], 255);
    }

    #[test]
    fn box_blur_uses_constant_kernel_with_replicated_edge_pixels() {
        let source = ImageBuffer::from_fn(3, 1, |x, _| {
            let value = (x * 30) as u8;
            Rgba([value, value, value, 255])
        });
        let output = box_blur(&source, 1);
        assert_eq!(output.get_pixel(0, 0).0, [10, 10, 10, 255]);
        assert_eq!(output.get_pixel(1, 0).0, [30, 30, 30, 255]);
        assert_eq!(output.get_pixel(2, 0).0, [50, 50, 50, 255]);
    }

    #[test]
    fn frame_and_shaped_text_share_one_output_buffer() {
        let source = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(120, 40, Rgba([0, 0, 0, 0])));
        let text = [TextSpec {
            text: "日本語 Lustra",
            x: 6.0,
            y: 2.0,
            width: 108.0,
            height: 35.0,
            font_family: "",
            font_size: 20.0,
            line_height: 24.0,
            weight: 600,
            letter_spacing: 0.0,
            color: [255, 220, 180, 255],
            alignment: crate::typography::TextAlignment::Left,
        }];
        let mut typography = TypographyEngine::new();
        let output = render_frame_with_text(
            &source,
            SolidFrame {
                layout: LayoutRequest {
                    source_width: 120,
                    source_height: 40,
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
            },
            &text,
            &mut typography,
        )
        .unwrap();
        assert!(output
            .pixels()
            .any(|pixel| pixel.0[0] > 200 && pixel.0[1] > 150 && pixel.0[3] > 0));
    }

    #[test]
    fn shadow_darkens_the_matte_next_to_the_photo_without_tinting_the_photo() {
        let output = render_solid_frame(
            &source(1000, 1000, [255, 255, 255, 255]),
            SolidFrame {
                layout: LayoutRequest {
                    padding_left: 10.0,
                    padding_right: 10.0,
                    ..LayoutRequest::default()
                },
                background: [255, 255, 255, 255],
                crop: None,
                blurred_background: None,
                show_shadow: true,
                inset_color: None,
                edge_stretch: None,
                ambient_gradient: None,
            },
        )
        .unwrap();
        assert_eq!(output.get_pixel(125, 625).0, [255, 255, 255, 255]);
        assert!(output.get_pixel(123, 625).0[0] < 255);
        assert_eq!(output.get_pixel(126, 625).0, [255, 255, 255, 255]);
    }

    #[test]
    fn inset_is_clipped_to_the_photo_and_uses_alpha_compositing() {
        let output = render_solid_frame(
            &source(1000, 1000, [255, 255, 255, 255]),
            SolidFrame {
                layout: LayoutRequest {
                    padding_left: 10.0,
                    padding_right: 10.0,
                    ..LayoutRequest::default()
                },
                background: [0, 0, 0, 255],
                crop: None,
                blurred_background: None,
                show_shadow: false,
                inset_color: Some([0, 0, 0, 128]),
                edge_stretch: None,
                ambient_gradient: None,
            },
        )
        .unwrap();
        assert_eq!(output.dimensions(), (1250, 1000));
        assert_eq!(output.get_pixel(0, 500).0, [0, 0, 0, 255]);
        assert!(output.get_pixel(132, 500).0[0] < 255);
        assert_eq!(output.get_pixel(140, 500).0, [255, 255, 255, 255]);
    }

    #[test]
    fn edge_stretch_extends_border_pixels_across_the_padding() {
        let source = ImageBuffer::from_fn(4, 2, |x, _| {
            if x < 2 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        });
        let layout = calculate_layout(LayoutRequest {
            source_width: 4,
            source_height: 2,
            padding_left: 25.0,
            padding_right: 25.0,
            ..LayoutRequest::default()
        })
        .unwrap();
        let output = make_edge_stretch(
            &source,
            layout,
            EdgeStretch {
                mirror: false,
                blur: 0.0,
                fade: 0.0,
            },
        );
        assert_eq!(output.dimensions(), (8, 2));
        assert_eq!(output.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(output.get_pixel(2, 0).0, [255, 0, 0, 255]);
        assert_eq!(output.get_pixel(5, 0).0, [0, 0, 255, 255]);
        assert_eq!(output.get_pixel(7, 0).0, [0, 0, 255, 255]);
    }

    #[test]
    fn edge_stretch_composites_transparent_backdrop_over_the_frame_matte() {
        let source = DynamicImage::ImageRgba8(ImageBuffer::from_fn(4, 2, |x, _| {
            if x < 2 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        }));
        let output = render_solid_frame(
            &source,
            SolidFrame {
                layout: LayoutRequest {
                    padding_left: 25.0,
                    padding_right: 25.0,
                    ..LayoutRequest::default()
                },
                background: [30, 40, 50, 255],
                crop: None,
                blurred_background: None,
                show_shadow: false,
                inset_color: None,
                edge_stretch: Some(EdgeStretch {
                    mirror: false,
                    blur: 0.0,
                    fade: 0.0,
                }),
                ambient_gradient: None,
            },
        )
        .unwrap();

        assert_eq!(output.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(output.get_pixel(7, 0).0, [0, 0, 255, 255]);
    }

    #[test]
    fn ambient_gradient_fills_the_matte_and_keeps_the_photo_on_top() {
        let source = DynamicImage::ImageRgba8(ImageBuffer::from_fn(96, 96, |x, _| {
            if x < 48 {
                Rgba([220, 30, 20, 255])
            } else {
                Rgba([20, 40, 220, 255])
            }
        }));
        let output = render_solid_frame(
            &source,
            SolidFrame {
                layout: LayoutRequest {
                    padding_left: 25.0,
                    padding_right: 25.0,
                    ..LayoutRequest::default()
                },
                background: [0x77, 0x77, 0x77, 255],
                crop: None,
                blurred_background: None,
                show_shadow: false,
                inset_color: None,
                edge_stretch: None,
                ambient_gradient: Some(AmbientGradient {
                    intensity: 85.0,
                    softness: 65.0,
                    brightness: 0.0,
                    edges_only: false,
                }),
            },
        )
        .unwrap();
        assert_eq!(output.dimensions(), (192, 96));
        assert_ne!(output.get_pixel(10, 48).0, [0x77, 0x77, 0x77, 255]);
        assert_eq!(output.get_pixel(60, 48).0, [220, 30, 20, 255]);
    }

    #[test]
    fn color_managed_renderer_returns_pixels_and_the_selected_icc_profile() {
        let profile = moxcms::ColorProfile::new_adobe_rgb().encode().unwrap();
        let input = source(4, 2, [100, 120, 140, 255]);
        let frame = SolidFrame {
            layout: LayoutRequest {
                source_width: 4,
                source_height: 2,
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
        let mut typography = TypographyEngine::new();
        let (output, output_profile) = render_color_managed(
            input.clone(),
            Some(&profile),
            frame,
            &[],
            &mut typography,
            OutputColorSpace::Original,
        )
        .unwrap();
        assert_eq!(output.dimensions(), input.to_rgba8().dimensions());
        assert_eq!(output_profile, profile);
        for (actual, expected) in output.pixels().zip(input.to_rgba8().pixels()) {
            for channel in 0..3 {
                assert!(actual.0[channel].abs_diff(expected.0[channel]) <= 5);
            }
        }
    }

    #[test]
    fn anchored_photo_text_uses_the_same_padded_photo_bounds_as_rendering() {
        let text = [AnchoredText {
            text: "Lustra",
            anchor: crate::typography::TextAnchor::TopLeft,
            anchor_mode: crate::typography::TextAnchorMode::Photo,
            x: 0.0,
            y: 0.0,
            size: 500.0,
            font_family: "sans-serif",
            weight: 400,
            color: [255, 0, 0, 255],
            opacity: 100.0,
        }];
        let frame = SolidFrame {
            layout: LayoutRequest {
                source_width: 100,
                source_height: 50,
                padding_left: 25.0,
                padding_right: 25.0,
                ..LayoutRequest::default()
            },
            background: [255, 255, 255, 255],
            crop: None,
            blurred_background: None,
            show_shadow: false,
            inset_color: None,
            edge_stretch: None,
            ambient_gradient: None,
        };
        let mut typography = TypographyEngine::new();
        let (output, _) = render_color_managed_with_anchored_text(
            source(100, 50, [80, 80, 80, 255]),
            None,
            frame,
            &text,
            &mut typography,
            OutputColorSpace::Srgb,
        )
        .unwrap();
        let red = output
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel.0[0] > 150 && pixel.0[1] < 100 && pixel.0[2] < 100)
            .collect::<Vec<_>>();
        assert!(!red.is_empty());
        assert!(red.iter().all(|(x, y, _)| (50..150).contains(x) && *y < 30));
    }
}
