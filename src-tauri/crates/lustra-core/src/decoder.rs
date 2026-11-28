//! Bounded decoding for the formats Lustra accepts as photo inputs.

use image::{DynamicImage, GenericImageView, ImageDecoder, ImageError, ImageReader, Limits};
use std::{
    fmt,
    io::{BufRead, Cursor, Read, Seek},
    path::Path,
};

const MAX_INPUT_PIXELS: u64 = 90_000_000;
const MAX_INPUT_EDGE: u32 = 32_768;
const MAX_DECODE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ENCODED_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug)]
pub struct DecodedImage {
    pub image: DynamicImage,
    pub icc_profile: Option<Vec<u8>>,
    /// Full oriented source dimensions before JPEG reduced-resolution decoding.
    pub source_dimensions: (u32, u32),
}

#[derive(Debug)]
pub enum DecodeError {
    Image(ImageError),
    UnsupportedFormat,
    TooLarge,
    Jpeg(String),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Image(error) => write!(f, "{error}"),
            Self::UnsupportedFormat => {
                f.write_str("Unsupported image format. Use JPEG, PNG, or WebP.")
            }
            Self::TooLarge => f.write_str("The image is too large to process safely."),
            Self::Jpeg(error) => write!(f, "JPEG decoding failed: {error}"),
        }
    }
}

impl std::error::Error for DecodeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Image(error) => Some(error),
            Self::UnsupportedFormat | Self::TooLarge | Self::Jpeg(_) => None,
        }
    }
}

impl From<ImageError> for DecodeError {
    fn from(error: ImageError) -> Self {
        Self::Image(error)
    }
}

/// Decode a JPEG, PNG, or WebP image, applying its EXIF orientation to pixels.
///
/// The decoder rejects excessive dimensions, pixel counts, and estimated
/// decoded allocation before allocating the output image.
pub fn decode_reader<R: BufRead + Seek>(reader: R) -> Result<DynamicImage, DecodeError> {
    decode_reader_with_profile(reader).map(|decoded| decoded.image)
}

/// Decode an image while preserving its embedded ICC profile bytes.
pub fn decode_reader_with_profile<R: BufRead + Seek>(
    reader: R,
) -> Result<DecodedImage, DecodeError> {
    decode_reader_with_profile_for_export(reader, None, (1.0, 1.0))
}

/// Decode an export input, using JPEG's reduced IDCT sizes for short-edge exports.
/// The crop fractions keep the reduced source detailed enough for the photo area.
pub fn decode_reader_with_profile_for_export<R: BufRead + Seek>(
    reader: R,
    short_edge: Option<u32>,
    crop_fraction: (f64, f64),
) -> Result<DecodedImage, DecodeError> {
    let image_reader = ImageReader::new(reader)
        .with_guessed_format()
        .map_err(ImageError::IoError)?;
    let format = image_reader
        .format()
        .ok_or(DecodeError::UnsupportedFormat)?;
    if format == image::ImageFormat::Jpeg && short_edge.is_some() {
        let mut encoded = Vec::new();
        image_reader
            .into_inner()
            .take(MAX_ENCODED_BYTES + 1)
            .read_to_end(&mut encoded)
            .map_err(|error| DecodeError::Image(ImageError::IoError(error)))?;
        if encoded.len() as u64 > MAX_ENCODED_BYTES {
            return Err(DecodeError::TooLarge);
        }
        if let Some(edge) = short_edge {
            if let Some(decoded) = decode_scaled_jpeg(&encoded, edge, crop_fraction)? {
                return Ok(decoded);
            }
        }
        return decode_image_reader(ImageReader::with_format(Cursor::new(encoded), format));
    }
    decode_image_reader(image_reader)
}

fn decode_image_reader<R: BufRead + Seek>(
    mut image_reader: ImageReader<R>,
) -> Result<DecodedImage, DecodeError> {
    let format = image_reader
        .format()
        .ok_or(DecodeError::UnsupportedFormat)?;
    if !matches!(
        format,
        image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP
    ) {
        return Err(DecodeError::UnsupportedFormat);
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_INPUT_EDGE);
    limits.max_image_height = Some(MAX_INPUT_EDGE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    image_reader.limits(limits);
    let mut decoder = image_reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    if width == 0
        || height == 0
        || u64::from(width) * u64::from(height) > MAX_INPUT_PIXELS
        || decoder.total_bytes() > MAX_DECODE_BYTES
    {
        return Err(DecodeError::TooLarge);
    }
    let orientation = decoder.orientation()?;
    let icc_profile = decoder.icc_profile()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let source_dimensions = image.dimensions();
    Ok(DecodedImage {
        image,
        icc_profile,
        source_dimensions,
    })
}

fn decode_scaled_jpeg(
    encoded: &[u8],
    short_edge: u32,
    crop_fraction: (f64, f64),
) -> Result<Option<DecodedImage>, DecodeError> {
    let mut decoder = jpeg_decoder::Decoder::new(Cursor::new(encoded));
    decoder.set_max_decoding_buffer_size(MAX_DECODE_BYTES as usize);
    decoder
        .read_info()
        .map_err(|error| DecodeError::Jpeg(error.to_string()))?;
    let source = decoder
        .info()
        .ok_or_else(|| DecodeError::Jpeg("JPEG headers are missing.".to_owned()))?;
    let source_width = u32::from(source.width);
    let source_height = u32::from(source.height);
    if source_width == 0
        || source_height == 0
        || u64::from(source_width) * u64::from(source_height) > MAX_INPUT_PIXELS
        || source_width.max(source_height) > MAX_INPUT_EDGE
    {
        return Err(DecodeError::TooLarge);
    }
    let orientation = decoder
        .exif_data()
        .and_then(image::metadata::Orientation::from_exif_chunk)
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let icc_profile = decoder.icc_profile();
    let crop_width = finite_crop_fraction(crop_fraction.0);
    let crop_height = finite_crop_fraction(crop_fraction.1);
    let detail_scale = (0.75 / crop_width.min(crop_height)).clamp(0.75, 1.0);
    let requested_short = (f64::from(short_edge) * detail_scale).round() as u32;
    let requested_long = (f64::from(source_width.max(source_height)) * f64::from(requested_short)
        / f64::from(source_width.min(source_height)))
    .ceil() as u32;
    let request = if source_width <= source_height {
        (requested_short, requested_long)
    } else {
        (requested_long, requested_short)
    };
    decoder
        .scale(
            request.0.min(u32::from(u16::MAX)) as u16,
            request.1.min(u32::from(u16::MAX)) as u16,
        )
        .map_err(|error| DecodeError::Jpeg(error.to_string()))?;
    let pixels = decoder
        .decode()
        .map_err(|error| DecodeError::Jpeg(error.to_string()))?;
    let info = decoder
        .info()
        .ok_or_else(|| DecodeError::Jpeg("JPEG frame data is missing.".to_owned()))?;
    let width = u32::from(info.width);
    let height = u32::from(info.height);
    let bytes_per_pixel = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => 1,
        jpeg_decoder::PixelFormat::L16 => 2,
        jpeg_decoder::PixelFormat::RGB24 => 3,
        jpeg_decoder::PixelFormat::CMYK32 => 4,
    };
    if width == 0
        || height == 0
        || u64::from(width) * u64::from(height) * bytes_per_pixel > MAX_DECODE_BYTES
    {
        return Err(DecodeError::TooLarge);
    }
    let image = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => DynamicImage::ImageLuma8(
            image::GrayImage::from_raw(width, height, pixels).ok_or(DecodeError::TooLarge)?,
        ),
        jpeg_decoder::PixelFormat::RGB24 => DynamicImage::ImageRgb8(
            image::RgbImage::from_raw(width, height, pixels).ok_or(DecodeError::TooLarge)?,
        ),
        jpeg_decoder::PixelFormat::CMYK32 => {
            let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
            for cmyk in pixels.as_chunks::<4>().0 {
                let black = u16::from(cmyk[3]);
                rgba.extend_from_slice(&[
                    ((255 - u16::from(cmyk[0])) * (255 - black) / 255) as u8,
                    ((255 - u16::from(cmyk[1])) * (255 - black) / 255) as u8,
                    ((255 - u16::from(cmyk[2])) * (255 - black) / 255) as u8,
                    255,
                ]);
            }
            DynamicImage::ImageRgba8(
                image::RgbaImage::from_raw(width, height, rgba).ok_or(DecodeError::TooLarge)?,
            )
        }
        jpeg_decoder::PixelFormat::L16 => return Ok(None),
    };
    let source_dimensions = oriented_dimensions(source_width, source_height, orientation);
    let mut image = image;
    image.apply_orientation(orientation);
    Ok(Some(DecodedImage {
        image,
        icc_profile,
        source_dimensions,
    }))
}

fn oriented_dimensions(
    width: u32,
    height: u32,
    orientation: image::metadata::Orientation,
) -> (u32, u32) {
    match orientation {
        image::metadata::Orientation::Rotate90
        | image::metadata::Orientation::Rotate90FlipH
        | image::metadata::Orientation::Rotate270
        | image::metadata::Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    }
}

fn finite_crop_fraction(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.001, 1.0)
    } else {
        1.0
    }
}

/// Open a supported photo path without converting it through a UTF-8 string.
pub fn decode_path(path: &Path) -> Result<DynamicImage, DecodeError> {
    decode_path_with_profile(path).map(|decoded| decoded.image)
}

/// Open a supported photo path and preserve its ICC bytes without requiring UTF-8 paths.
pub fn decode_path_with_profile(path: &Path) -> Result<DecodedImage, DecodeError> {
    let reader =
        ImageReader::open(path).map_err(|error| DecodeError::Image(ImageError::IoError(error)))?;
    decode_reader_with_profile(reader.into_inner())
}

/// Export decoder with a reduced-size JPEG path for short-edge outputs.
pub fn decode_path_with_profile_for_export(
    path: &Path,
    short_edge: Option<u32>,
    crop_fraction: (f64, f64),
) -> Result<DecodedImage, DecodeError> {
    let file = std::fs::File::open(path)
        .map_err(|error| DecodeError::Image(ImageError::IoError(error)))?;
    decode_reader_with_profile_for_export(std::io::BufReader::new(file), short_edge, crop_fraction)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{
        codecs::{jpeg::JpegEncoder, png::PngEncoder},
        ExtendedColorType, GenericImageView, ImageEncoder,
    };
    use std::io::Cursor;

    #[test]
    fn decodes_png_and_preserves_alpha() {
        let image = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            3,
            2,
            image::Rgba([20, 40, 60, 80]),
        ));
        let mut encoded = Cursor::new(Vec::new());
        image
            .write_to(&mut encoded, image::ImageFormat::Png)
            .unwrap();
        let decoded = decode_reader(Cursor::new(encoded.into_inner())).unwrap();
        assert_eq!(decoded.dimensions(), (3, 2));
        assert_eq!(decoded.to_rgba8().get_pixel(0, 0).0, [20, 40, 60, 80]);
    }

    #[test]
    fn rejects_corrupt_and_unsupported_inputs() {
        assert!(matches!(
            decode_reader(Cursor::new(b"not an image")),
            Err(DecodeError::UnsupportedFormat)
        ));
        assert!(decode_reader(Cursor::new(b"\x89PNG\r\n\x1a\ninvalid".to_vec())).is_err());
    }

    #[test]
    fn preserves_embedded_icc_bytes_when_decoding() {
        let profile = moxcms::ColorProfile::new_srgb().encode().unwrap();
        let mut encoded = Vec::new();
        let image = image::RgbaImage::from_pixel(2, 1, image::Rgba([50, 100, 150, 255]));
        let mut encoder = PngEncoder::new(&mut encoded);
        encoder.set_icc_profile(profile.clone()).unwrap();
        encoder
            .write_image(image.as_raw(), 2, 1, ExtendedColorType::Rgba8)
            .unwrap();
        let decoded = decode_reader_with_profile(Cursor::new(encoded)).unwrap();
        assert_eq!(decoded.icc_profile.as_deref(), Some(profile.as_slice()));
        assert_eq!(decoded.image.dimensions(), (2, 1));
    }

    #[test]
    fn applies_exif_orientation_before_returning_pixels() {
        let mut encoded = Vec::new();
        let pixels = image::RgbImage::from_fn(2, 3, |x, y| {
            image::Rgb([(x * 100) as u8, (y * 80) as u8, 0])
        });
        let mut encoder = JpegEncoder::new(&mut encoded);
        encoder
            .set_exif_metadata(vec![
                b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0,
                0, 0, 0,
            ])
            .unwrap();
        encoder
            .encode(pixels.as_raw(), 2, 3, ExtendedColorType::Rgb8)
            .unwrap();
        let decoded = decode_reader(Cursor::new(encoded)).unwrap();
        assert_eq!(decoded.dimensions(), (3, 2));
    }

    #[test]
    fn scales_jpeg_during_decode_for_short_edge_exports() {
        let image = image::RgbImage::from_fn(160, 96, |x, y| {
            image::Rgb([(x % 255) as u8, (y % 255) as u8, 120])
        });
        let mut encoded = Vec::new();
        let mut encoder = JpegEncoder::new(&mut encoded);
        encoder
            .set_exif_metadata(vec![
                b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0,
                0, 0, 0,
            ])
            .unwrap();
        encoder
            .encode(image.as_raw(), 160, 96, ExtendedColorType::Rgb8)
            .unwrap();
        let decoded =
            decode_reader_with_profile_for_export(Cursor::new(encoded), Some(24), (1.0, 1.0))
                .unwrap();
        assert_eq!(decoded.image.dimensions(), (24, 40));
        assert_eq!(decoded.source_dimensions, (96, 160));
        let layout = crate::geometry::calculate_layout(crate::geometry::LayoutRequest {
            source_width: decoded.source_dimensions.0,
            source_height: decoded.source_dimensions.1,
            size: crate::geometry::OutputSize::ShortEdge(24),
            ..crate::geometry::LayoutRequest::default()
        })
        .unwrap();
        assert_eq!((layout.width, layout.height), (24, 40));
    }
}
