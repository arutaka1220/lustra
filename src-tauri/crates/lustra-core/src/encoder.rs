//! Cross-platform output encoders for Lustra's supported export formats.

use image::{
    codecs::jpeg::JpegEncoder, codecs::png::PngEncoder, ExtendedColorType, ImageEncoder, RgbaImage,
};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Jpeg,
    Png,
    Webp,
}

#[derive(Debug)]
pub enum EncodeError {
    Image(image::ImageError),
    Webp(String),
    Profile(String),
    InvalidDimensions,
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Image(error) => write!(f, "{error}"),
            Self::Webp(error) => write!(f, "WebP encoding failed: {error}"),
            Self::Profile(error) => write!(f, "ICC profile embedding failed: {error}"),
            Self::InvalidDimensions => f.write_str("Invalid image dimensions for encoding."),
        }
    }
}

impl std::error::Error for EncodeError {}

impl From<image::ImageError> for EncodeError {
    fn from(error: image::ImageError) -> Self {
        Self::Image(error)
    }
}

/// Encode RGBA pixels. JPEG quality is clamped to 1–100; WebP quality to 0–100.
pub fn encode_rgba(
    image: &RgbaImage,
    format: OutputFormat,
    quality: u8,
) -> Result<Vec<u8>, EncodeError> {
    encode_rgba_with_profile(image, format, quality, None)
}

/// Encode pixels with an optional ICC profile embedded in the output container.
pub fn encode_rgba_with_profile(
    image: &RgbaImage,
    format: OutputFormat,
    quality: u8,
    icc_profile: Option<&[u8]>,
) -> Result<Vec<u8>, EncodeError> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Err(EncodeError::InvalidDimensions);
    }

    match format {
        OutputFormat::Jpeg => {
            let rgb = image::RgbImage::from_fn(width, height, |x, y| {
                let pixel = image.get_pixel(x, y);
                image::Rgb([pixel.0[0], pixel.0[1], pixel.0[2]])
            });
            let mut output = Vec::new();
            let mut encoder = JpegEncoder::new_with_quality(&mut output, quality.clamp(1, 100));
            if let Some(profile) = icc_profile {
                encoder
                    .set_icc_profile(profile.to_vec())
                    .map_err(|error| EncodeError::Profile(error.to_string()))?;
            }
            encoder.encode(rgb.as_raw(), width, height, ExtendedColorType::Rgb8)?;
            Ok(output)
        }
        OutputFormat::Png => {
            let mut output = Vec::new();
            let mut encoder = PngEncoder::new(&mut output);
            if let Some(profile) = icc_profile {
                encoder
                    .set_icc_profile(profile.to_vec())
                    .map_err(|error| EncodeError::Profile(error.to_string()))?;
            }
            encoder.write_image(image.as_raw(), width, height, ExtendedColorType::Rgba8)?;
            Ok(output)
        }
        OutputFormat::Webp => {
            if width > 16_383 || height > 16_383 {
                return Err(EncodeError::InvalidDimensions);
            }
            let encoded = webp::Encoder::from_rgba(image.as_raw(), width, height)
                .encode(f32::from(quality.min(100)));
            let bytes = encoded.to_vec();
            match icc_profile {
                Some(profile) if !profile.is_empty() => {
                    add_webp_profile(bytes, width, height, profile)
                }
                _ => Ok(bytes),
            }
        }
    }
}

fn add_webp_profile(
    mut bytes: Vec<u8>,
    width: u32,
    height: u32,
    profile: &[u8],
) -> Result<Vec<u8>, EncodeError> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12) != Some(b"WEBP") {
        return Err(EncodeError::Profile(
            "The WebP encoder produced an invalid file.".to_owned(),
        ));
    }
    if bytes.get(12..16) == Some(b"VP8X") {
        if bytes.len() < 30 {
            return Err(EncodeError::Profile(
                "The WebP encoder produced an invalid extended file.".to_owned(),
            ));
        }
        if bytes[20] & 0x20 == 0 {
            let chunk = webp_chunk(b"ICCP", profile)?;
            bytes.splice(30..30, chunk);
            bytes[20] |= 0x20;
        }
    } else {
        let pixel_chunk = bytes.get(12..16);
        if pixel_chunk != Some(b"VP8 ") && pixel_chunk != Some(b"VP8L") {
            return Err(EncodeError::Profile(
                "The WebP encoder produced an unexpected pixel chunk.".to_owned(),
            ));
        }
        let mut extended = b"RIFF\0\0\0\0WEBP".to_vec();
        let mut header = [0; 10];
        header[0] = 0x20;
        header[4..7].copy_from_slice(&(width - 1).to_le_bytes()[..3]);
        header[7..10].copy_from_slice(&(height - 1).to_le_bytes()[..3]);
        extended.extend(webp_chunk(b"VP8X", &header)?);
        extended.extend(webp_chunk(b"ICCP", profile)?);
        extended.extend_from_slice(&bytes[12..]);
        bytes = extended;
    }
    let riff_length = u32::try_from(bytes.len() - 8)
        .map_err(|_| EncodeError::Profile("The WebP file is too large.".to_owned()))?;
    bytes[4..8].copy_from_slice(&riff_length.to_le_bytes());
    Ok(bytes)
}

fn webp_chunk(name: &[u8; 4], payload: &[u8]) -> Result<Vec<u8>, EncodeError> {
    let length = u32::try_from(payload.len())
        .map_err(|_| EncodeError::Profile("A WebP chunk is too large.".to_owned()))?;
    let mut chunk = Vec::with_capacity(payload.len() + 9);
    chunk.extend_from_slice(name);
    chunk.extend_from_slice(&length.to_le_bytes());
    chunk.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        chunk.push(0);
    }
    Ok(chunk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GenericImageView, ImageDecoder, ImageReader};
    use std::io::Cursor;

    fn sample() -> RgbaImage {
        image::ImageBuffer::from_fn(8, 5, |x, y| {
            if x == 0 {
                image::Rgba([220, 30, 10, 0])
            } else {
                image::Rgba([x as u8 * 20, y as u8 * 30, 90, 255])
            }
        })
    }

    #[test]
    fn every_output_format_round_trips_to_expected_dimensions() {
        for format in [OutputFormat::Jpeg, OutputFormat::Png, OutputFormat::Webp] {
            let encoded = encode_rgba(&sample(), format, 88).unwrap();
            let decoded = image::load_from_memory(&encoded).unwrap();
            assert_eq!(decoded.dimensions(), (8, 5));
        }
    }

    #[test]
    fn png_keeps_alpha_and_jpeg_discards_it() {
        let image = sample();
        let png = image::load_from_memory(&encode_rgba(&image, OutputFormat::Png, 90).unwrap())
            .unwrap()
            .to_rgba8();
        let jpeg = image::load_from_memory(&encode_rgba(&image, OutputFormat::Jpeg, 90).unwrap())
            .unwrap()
            .to_rgba8();
        assert_eq!(png.get_pixel(0, 0).0[3], 0);
        assert_eq!(jpeg.get_pixel(0, 0).0[3], 255);
    }

    #[test]
    fn webp_rejects_dimensions_over_vp8_limit() {
        let image = RgbaImage::new(16_384, 1);
        assert!(matches!(
            encode_rgba(&image, OutputFormat::Webp, 80),
            Err(EncodeError::InvalidDimensions)
        ));
    }

    #[test]
    fn embeds_icc_profile_in_jpeg_png_and_webp() {
        let profile = moxcms::ColorProfile::new_srgb().encode().unwrap();
        for format in [OutputFormat::Jpeg, OutputFormat::Png, OutputFormat::Webp] {
            let encoded = encode_rgba_with_profile(&sample(), format, 88, Some(&profile)).unwrap();
            let reader = ImageReader::new(Cursor::new(encoded))
                .with_guessed_format()
                .unwrap();
            let mut decoder = reader.into_decoder().unwrap();
            assert_eq!(
                decoder.icc_profile().unwrap().as_deref(),
                Some(profile.as_slice())
            );
        }
    }
}
