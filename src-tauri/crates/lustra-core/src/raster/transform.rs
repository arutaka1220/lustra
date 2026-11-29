use super::{CropTransform, RenderError};
use image::{Rgba, RgbaImage};

pub(super) fn crop_bounds(source: &RgbaImage, crop: CropTransform) -> (u32, u32, u32, u32) {
    crop_rect(source.width(), source.height(), crop)
}

pub(super) fn crop_dimensions(
    source_width: u32,
    source_height: u32,
    crop: CropTransform,
) -> (u32, u32) {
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

pub(super) fn rotate_cover(source: &RgbaImage, rotation: f64) -> RgbaImage {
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

pub(super) fn finite_clamp(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

pub(super) fn round_rect_dimension(value: f64) -> Result<u32, RenderError> {
    let value = value.round();
    if !value.is_finite() || value < 1.0 || value > f64::from(u32::MAX) {
        return Err(RenderError::BufferAllocation);
    }
    Ok(value as u32)
}

pub(super) fn round_rect_position(value: f64) -> i64 {
    if value.is_finite() {
        value.round().clamp(i64::MIN as f64, i64::MAX as f64) as i64
    } else {
        0
    }
}
