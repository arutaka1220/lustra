use super::effects::box_blur;
use image::{Rgba, RgbaImage};

pub(super) fn draw_shadow(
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

pub(super) fn fill_rect(
    canvas: &mut RgbaImage,
    rect: crate::geometry::Rect,
    scale: f64,
    color: [u8; 4],
) {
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

pub(super) fn draw_inset(
    canvas: &mut RgbaImage,
    visible: crate::geometry::Rect,
    color: [u8; 4],
    unit: f64,
) {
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

pub(super) fn blend_pixel(destination: &mut Rgba<u8>, source: [u8; 4]) {
    let alpha = u32::from(source[3]);
    for (channel, source_channel) in source.iter().enumerate().take(3) {
        destination.0[channel] = ((u32::from(*source_channel) * alpha
            + u32::from(destination.0[channel]) * (255 - alpha)
            + 127)
            / 255) as u8;
    }
    destination.0[3] = (alpha + u32::from(destination.0[3]) * (255 - alpha) / 255).min(255) as u8;
}
