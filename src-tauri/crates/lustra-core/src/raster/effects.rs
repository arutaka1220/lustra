use super::transform::finite_clamp;
use super::{round_rect_position, BlurredBackground, EdgeStretch};
use crate::geometry::CanvasLayoutResult;
use image::{imageops, RgbaImage};

pub(super) fn make_blurred_background(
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

pub(super) fn make_edge_stretch(
    source: &RgbaImage,
    layout: CanvasLayoutResult,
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

pub(super) fn box_blur(source: &RgbaImage, radius: u32) -> RgbaImage {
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
