//! Image-derived ambient frame colors in a bounded, deterministic sRGB space.

use image::{imageops, DynamicImage, Rgba, RgbaImage};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
use std::fmt;

#[derive(Clone, Copy, Debug)]
pub struct AmbientGradient {
    /// Percentage from 0 through 100.
    pub intensity: f64,
    /// Percentage from 0 through 100.
    pub softness: f64,
    /// Percentage from -100 through 100.
    pub brightness: f64,
    pub edges_only: bool,
}

#[derive(Debug)]
pub enum ColorError {
    InvalidProfile(String),
    UnsupportedProfile,
    Transform(String),
}

impl fmt::Display for ColorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProfile(error) => write!(f, "Invalid ICC profile: {error}"),
            Self::UnsupportedProfile => {
                f.write_str("Only RGB and grayscale ICC profiles are supported.")
            }
            Self::Transform(error) => write!(f, "Color conversion failed: {error}"),
        }
    }
}

impl std::error::Error for ColorError {}

/// Pixels converted into sRGB for shared rendering, plus their validated source profile.
pub struct WorkingImage {
    pub image: RgbaImage,
    original_profile: Option<(ColorProfile, Vec<u8>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputColorSpace {
    Srgb,
    Original,
}

/// Convert decoded source pixels into the common sRGB working space.
pub fn to_srgb(image: DynamicImage, profile: Option<&[u8]>) -> Result<WorkingImage, ColorError> {
    let Some(bytes) = profile else {
        return Ok(WorkingImage {
            image: into_rgba_reusing_rgb_buffer(image),
            original_profile: None,
        });
    };
    let source_profile = ColorProfile::new_from_slice(bytes)
        .map_err(|error| ColorError::InvalidProfile(error.to_string()))?;
    if !matches!(
        source_profile.color_space,
        DataColorSpace::Rgb | DataColorSpace::Gray
    ) {
        return Err(ColorError::UnsupportedProfile);
    }
    let source = into_rgba_reusing_rgb_buffer(image);
    let width = source.width();
    let height = source.height();
    let rgb_profile = ColorProfile::new_srgb();
    let layout = if source_profile.color_space == DataColorSpace::Gray {
        Layout::Gray
    } else {
        Layout::Rgb
    };
    let transform = source_profile
        .create_transform_8bit(
            layout,
            &rgb_profile,
            Layout::Rgb,
            TransformOptions::default(),
        )
        .map_err(|error| ColorError::Transform(error.to_string()))?;
    let mut rgba = RgbaImage::new(width, height);
    let mut input = Vec::with_capacity(width as usize * layout.channels());
    let mut converted = vec![0; width as usize * 3];
    for y in 0..height {
        input.clear();
        for x in 0..width {
            let pixel = source.get_pixel(x, y);
            if layout == Layout::Gray {
                input.push(pixel.0[0]);
            } else {
                input.extend_from_slice(&pixel.0[..3]);
            }
        }
        transform
            .transform(&input, &mut converted)
            .map_err(|error| ColorError::Transform(error.to_string()))?;
        for x in 0..width {
            rgba.get_pixel_mut(x, y).0.copy_from_slice(&[
                converted[x as usize * 3],
                converted[x as usize * 3 + 1],
                converted[x as usize * 3 + 2],
                source.get_pixel(x, y).0[3],
            ]);
        }
    }
    Ok(WorkingImage {
        image: rgba,
        original_profile: Some((source_profile, bytes.to_vec())),
    })
}

fn into_rgba_reusing_rgb_buffer(image: DynamicImage) -> RgbaImage {
    match image {
        DynamicImage::ImageRgb8(image) => {
            let (width, height) = image.dimensions();
            let mut pixels = image.into_raw();
            let pixel_count = (width as usize) * (height as usize);
            pixels.reserve_exact(pixel_count);
            pixels.resize(pixel_count * 4, 255);
            for index in (0..pixel_count).rev() {
                let source = index * 3;
                let destination = index * 4;
                let red = pixels[source];
                let green = pixels[source + 1];
                let blue = pixels[source + 2];
                pixels[destination..destination + 4].copy_from_slice(&[red, green, blue, 255]);
            }
            RgbaImage::from_raw(width, height, pixels)
                .expect("RGB image dimensions determine the expanded RGBA buffer size")
        }
        image => image.into_rgba8(),
    }
}

/// Convert rendered sRGB pixels to the requested output space and return its ICC bytes.
pub fn from_srgb(
    mut image: RgbaImage,
    working: &WorkingImage,
    output: OutputColorSpace,
) -> Result<(RgbaImage, Vec<u8>), ColorError> {
    let (profile, profile_bytes) = match output {
        OutputColorSpace::Srgb => (
            ColorProfile::new_srgb(),
            ColorProfile::new_srgb()
                .encode()
                .map_err(|error| ColorError::InvalidProfile(error.to_string()))?,
        ),
        OutputColorSpace::Original => match &working.original_profile {
            Some((profile, bytes)) => (profile.clone(), bytes.clone()),
            None => (
                ColorProfile::new_srgb(),
                ColorProfile::new_srgb()
                    .encode()
                    .map_err(|error| ColorError::InvalidProfile(error.to_string()))?,
            ),
        },
    };
    if output == OutputColorSpace::Srgb || working.original_profile.is_none() {
        return Ok((image, profile_bytes));
    }
    let srgb = ColorProfile::new_srgb();
    let transform = srgb
        .create_transform_8bit(
            Layout::Rgb,
            &profile,
            Layout::Rgb,
            TransformOptions::default(),
        )
        .map_err(|error| ColorError::Transform(error.to_string()))?;
    let mut input = Vec::with_capacity(image.width() as usize * 3);
    let mut converted = vec![0; image.width() as usize * 3];
    for y in 0..image.height() {
        input.clear();
        for x in 0..image.width() {
            input.extend_from_slice(&image.get_pixel(x, y).0[..3]);
        }
        transform
            .transform(&input, &mut converted)
            .map_err(|error| ColorError::Transform(error.to_string()))?;
        for x in 0..image.width() {
            let alpha = image.get_pixel(x, y).0[3];
            image.get_pixel_mut(x, y).0.copy_from_slice(&[
                converted[x as usize * 3],
                converted[x as usize * 3 + 1],
                converted[x as usize * 3 + 2],
                alpha,
            ]);
        }
    }
    Ok((image, profile_bytes))
}

#[derive(Clone, Copy, Default)]
struct Bin {
    count: u32,
    red: u64,
    green: u64,
    blue: u64,
    x: u64,
    y: u64,
}

#[derive(Clone, Copy, Default)]
struct Sample {
    rgb: [f64; 3],
    hue: f64,
    saturation: f64,
    value: f64,
    x: f64,
    y: f64,
    weight: f64,
}

/// Create the fixed-size ambient color mesh used as a frame backdrop.
pub fn ambient_gradient(source: &RgbaImage, settings: AmbientGradient) -> RgbaImage {
    let sample = imageops::resize(source, 96, 96, imageops::FilterType::Lanczos3);
    let mut histogram = vec![Bin::default(); 9 * 4096];
    for y in 0..96u32 {
        for x in 0..96u32 {
            if settings.edges_only && (17..79).contains(&x) && (17..79).contains(&y) {
                continue;
            }
            let pixel = sample.get_pixel(x, y).0;
            let tile = (y / 32 * 3 + x / 32) as usize;
            let key = tile * 4096
                + (usize::from(pixel[0] >> 4) << 8)
                + (usize::from(pixel[1] >> 4) << 4)
                + usize::from(pixel[2] >> 4);
            let bin = &mut histogram[key];
            bin.count += 1;
            bin.red += u64::from(pixel[0]);
            bin.green += u64::from(pixel[1]);
            bin.blue += u64::from(pixel[2]);
            bin.x += u64::from(x);
            bin.y += u64::from(y);
        }
    }
    let mut max_per_tile = [1u32; 9];
    for (index, bin) in histogram.iter().enumerate() {
        max_per_tile[index / 4096] = max_per_tile[index / 4096].max(bin.count);
    }
    let mut selected = vec![false; histogram.len()];
    let mut samples = Vec::with_capacity(5);
    for _ in 0..5 {
        let mut best: Option<(usize, f64, [f64; 3])> = None;
        for (index, bin) in histogram.iter().enumerate() {
            if bin.count == 0 || selected[index] {
                continue;
            }
            let tile = index / 4096;
            if f64::from(bin.count) < 3.0f64.max(f64::from(max_per_tile[tile]) * 0.0125) {
                continue;
            }
            let rgb = [bin.red, bin.green, bin.blue].map(|sum| sum as f64 / f64::from(bin.count));
            if samples.iter().any(|sample: &Sample| {
                ((rgb[0] - sample.rgb[0]).powi(2)
                    + (rgb[1] - sample.rgb[1]).powi(2)
                    + (rgb[2] - sample.rgb[2]).powi(2))
                .sqrt()
                    < 48.0
            }) {
                continue;
            }
            let chroma = (rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2])) / 255.0;
            let light = (rgb[0] + rgb[1] + rgb[2]) / 765.0;
            let score = (f64::from(bin.count) / f64::from(max_per_tile[tile])).sqrt()
                * (0.35 + (chroma * 2.0).min(0.9) + (light * 0.06).min(0.06));
            if best.as_ref().is_none_or(|(_, current, _)| score > *current) {
                best = Some((index, score, rgb));
            }
        }
        let Some((index, _, rgb)) = best else { break };
        selected[index] = true;
        let bin = histogram[index];
        let (hue, saturation, value) = rgb_to_hsv(rgb[0], rgb[1], rgb[2]);
        samples.push(Sample {
            rgb,
            hue,
            saturation,
            value,
            x: bin.x as f64 / f64::from(bin.count) / 95.0,
            y: bin.y as f64 / f64::from(bin.count) / 95.0,
            weight: (f64::from(bin.count) / 9216.0).sqrt(),
        });
    }
    if samples.is_empty() {
        return RgbaImage::from_pixel(256, 256, Rgba([119, 119, 119, 255]));
    }
    let intensity = finite_clamp(settings.intensity, 0.0, 100.0, 85.0) / 100.0;
    let softness = finite_clamp(settings.softness, 0.0, 100.0, 65.0) / 100.0;
    let brightness = finite_clamp(settings.brightness, -100.0, 100.0, 0.0);
    let sigma = 0.16 + softness * 0.28;
    let factor = if brightness < 0.0 {
        (1.0 + brightness / 120.0).max(0.0)
    } else {
        1.0
    };
    let lift = if brightness > 0.0 {
        brightness * 1.36
    } else {
        0.0
    };
    let mut output = RgbaImage::new(256, 256);
    for py in 0..256 {
        for px in 0..256 {
            let nx = f64::from(px) / 255.0;
            let ny = 1.0 - f64::from(py) / 255.0;
            let (mut total, mut value, mut saturation, mut hue_total, mut hue_x, mut hue_y) =
                (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            let (mut fallback_hue, mut fallback_strength) = (0.0, -1.0);
            for sample in &samples {
                let dx = nx - sample.x;
                let dy = ny - sample.y;
                let weight = sample.weight * (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp();
                let hue_weight = sample.saturation * weight * weight;
                let radians = sample.hue.to_radians();
                total += weight;
                value += sample.value * weight;
                saturation += sample.saturation * weight;
                hue_total += hue_weight;
                hue_x += radians.cos() * hue_weight;
                hue_y += radians.sin() * hue_weight;
                if hue_weight > fallback_strength {
                    fallback_strength = hue_weight;
                    fallback_hue = sample.hue;
                }
            }
            let vector_length = hue_x.hypot(hue_y);
            let hue = if vector_length / hue_total.max(1e-9) < 0.12 {
                fallback_hue
            } else {
                (hue_y.atan2(hue_x).to_degrees() + 360.0) % 360.0
            };
            let v = ((0.47 + (value / total - 0.47) * intensity) * factor + lift / 255.0)
                .clamp(0.0, 1.0);
            let s = (saturation / total * intensity * (1.0 + intensity * 0.35)).clamp(0.0, 0.96);
            let (r, g, b) = hsv_to_rgb(hue, s, v);
            output.put_pixel(
                px,
                py,
                Rgba([r.round() as u8, g.round() as u8, b.round() as u8, 255]),
            );
        }
    }
    output
}

fn rgb_to_hsv(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.0) * 60.0
    } else if max == g {
        ((b - r) / delta + 2.0) * 60.0
    } else {
        ((r - g) / delta + 4.0) * 60.0
    };
    (hue, if max == 0.0 { 0.0 } else { delta / max }, max)
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    ((r + m) * 255.0, (g + m) * 255.0, (b + m) * 255.0)
}

fn finite_clamp(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradient_is_opaque_bounded_and_responds_to_source_colors() {
        let source = RgbaImage::from_fn(96, 96, |x, _y| {
            if x < 48 {
                Rgba([220, 30, 20, 255])
            } else {
                Rgba([20, 40, 220, 255])
            }
        });
        let result = ambient_gradient(
            &source,
            AmbientGradient {
                intensity: 85.0,
                softness: 65.0,
                brightness: 0.0,
                edges_only: false,
            },
        );
        assert_eq!(result.dimensions(), (256, 256));
        assert!(result.pixels().all(|pixel| pixel.0[3] == 255));
        assert_ne!(result.get_pixel(30, 128).0, result.get_pixel(225, 128).0);
    }

    #[test]
    fn invalid_parameters_fall_back_without_nan_output() {
        let source = RgbaImage::from_pixel(8, 8, Rgba([250, 200, 100, 255]));
        let result = ambient_gradient(
            &source,
            AmbientGradient {
                intensity: f64::NAN,
                softness: f64::INFINITY,
                brightness: f64::NAN,
                edges_only: true,
            },
        );
        let fallback = ambient_gradient(
            &source,
            AmbientGradient {
                intensity: 85.0,
                softness: 65.0,
                brightness: 0.0,
                edges_only: true,
            },
        );
        assert_eq!(result, fallback);
    }

    #[test]
    fn icc_round_trip_preserves_pixels_and_profile_bytes() {
        let profile = ColorProfile::new_srgb().encode().unwrap();
        let source =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(2, 1, Rgba([32, 120, 220, 91])));
        let working = to_srgb(source.clone(), Some(&profile)).unwrap();
        assert_eq!(working.image.get_pixel(0, 0).0[3], 91);
        let (output, output_profile) =
            from_srgb(working.image.clone(), &working, OutputColorSpace::Original).unwrap();
        assert_eq!(output, source.to_rgba8());
        assert_eq!(output_profile, profile);
    }

    #[test]
    fn rgb8_to_srgb_reuses_pixel_values_and_adds_opaque_alpha() {
        let source = DynamicImage::ImageRgb8(image::RgbImage::from_fn(5, 2, |x, y| {
            image::Rgb([x as u8 * 20, y as u8 * 40, 90])
        }));
        let converted = to_srgb(source, None).unwrap();
        assert_eq!(converted.image.dimensions(), (5, 2));
        for (index, pixel) in converted.image.pixels().enumerate() {
            let x = (index % 5) as u8;
            let y = (index / 5) as u8;
            assert_eq!(pixel.0, [x * 20, y * 40, 90, 255]);
        }
    }

    #[test]
    fn adobe_rgb_is_converted_to_srgb_and_back_for_original_output() {
        let profile = ColorProfile::new_adobe_rgb().encode().unwrap();
        let source =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, Rgba([100, 120, 140, 255])));
        let working = to_srgb(source.clone(), Some(&profile)).unwrap();
        assert_ne!(
            working.image.get_pixel(0, 0).0[..3],
            source.to_rgba8().get_pixel(0, 0).0[..3]
        );
        let (output, returned_profile) =
            from_srgb(working.image.clone(), &working, OutputColorSpace::Original).unwrap();
        for (actual, expected) in output.get_pixel(0, 0).0[..3]
            .iter()
            .zip(source.to_rgba8().get_pixel(0, 0).0[..3].iter())
        {
            assert!(
                actual.abs_diff(*expected) <= 5,
                "round-trip channel {actual} differs from {expected}"
            );
        }
        assert_eq!(returned_profile, profile);
    }

    #[test]
    fn malformed_icc_profile_is_rejected() {
        let source = DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 255])));
        assert!(matches!(
            to_srgb(source, Some(b"not an ICC profile")),
            Err(ColorError::InvalidProfile(_))
        ));
    }
}
