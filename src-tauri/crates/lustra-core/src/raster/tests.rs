use super::*;
use crate::geometry::{CanvasLayout, FrameKind, OutputSize};

fn source(width: u32, height: u32, color: [u8; 4]) -> DynamicImage {
    DynamicImage::ImageRgba8(ImageBuffer::from_pixel(width, height, Rgba(color)))
}
mod decorations;
mod effects;
mod rendering;
