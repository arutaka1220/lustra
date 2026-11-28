//! Shared export canvas geometry.

use std::fmt;

pub const MAX_OUTPUT_PIXELS: u64 = 90_000_000;
pub const MAX_OUTPUT_EDGE: u32 = 32_768;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasLayout {
    Standard,
    PortraitCard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    None,
    Framed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutputSize {
    Original,
    ShortEdge(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutRequest {
    pub source_width: u32,
    pub source_height: u32,
    pub size: OutputSize,
    pub canvas: CanvasLayout,
    pub frame: FrameKind,
    /// Padding percentages are measured against the completed canvas.
    pub padding_top: f64,
    pub padding_bottom: f64,
    pub padding_left: f64,
    pub padding_right: f64,
    pub portrait_ratio: f64,
    pub portrait_photo_size: f64,
    /// Position offset as a fraction of the maximum canvas/photo displacement.
    pub portrait_vertical_position: f64,
}

impl Default for LayoutRequest {
    fn default() -> Self {
        Self {
            source_width: 0,
            source_height: 0,
            size: OutputSize::Original,
            canvas: CanvasLayout::Standard,
            frame: FrameKind::Framed,
            padding_top: 0.0,
            padding_bottom: 0.0,
            padding_left: 0.0,
            padding_right: 0.0,
            portrait_ratio: 0.8,
            portrait_photo_size: 80.0,
            portrait_vertical_position: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasLayoutResult {
    pub width: u32,
    pub height: u32,
    /// Photo rectangle in canvas coordinates. It can extend beyond the canvas
    /// for Portrait Card, matching the existing crop-and-clip behavior.
    pub image: Rect,
    pub visible_image: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryError {
    InvalidSourceDimensions,
    InvalidOutputSize,
    OutputTooLarge,
}

impl fmt::Display for GeometryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSourceDimensions => "Invalid image or canvas dimensions.",
            Self::InvalidOutputSize => "Invalid export size.",
            Self::OutputTooLarge => {
                "The output dimensions are too large. Choose a smaller export size."
            }
        })
    }
}

impl std::error::Error for GeometryError {}

pub fn calculate_layout(request: LayoutRequest) -> Result<CanvasLayoutResult, GeometryError> {
    let LayoutRequest {
        source_width,
        source_height,
        size,
        canvas,
        frame,
        padding_top,
        padding_bottom,
        padding_left,
        padding_right,
        portrait_ratio,
        portrait_photo_size,
        portrait_vertical_position,
    } = request;
    if source_width == 0 || source_height == 0 {
        return Err(GeometryError::InvalidSourceDimensions);
    }

    if canvas == CanvasLayout::PortraitCard {
        let ratio = finite_clamp(portrait_ratio, 0.2, 5.0, 0.8);
        let source_width = f64::from(source_width);
        let source_height = f64::from(source_height);
        let base_height = source_width / ratio;
        let scale = match size {
            OutputSize::Original => 1.0,
            OutputSize::ShortEdge(edge) if edge > 0 => {
                f64::from(edge) / base_height.min(source_width)
            }
            OutputSize::ShortEdge(_) => return Err(GeometryError::InvalidOutputSize),
        };
        let width = checked_round_dimension(source_width * scale)?;
        let height = checked_round_dimension(f64::from(width) / ratio)?;
        check_output(width, height)?;
        let photo_width =
            f64::from(width) * finite_clamp(portrait_photo_size, 40.0, 90.0, 80.0) / 100.0;
        let photo_height = photo_width * source_height / source_width;
        let position = finite_clamp(portrait_vertical_position, -0.5, 0.5, 0.0);
        let max_offset = (f64::from(height) + photo_height) / 2.0;
        let image = Rect {
            x: (f64::from(width) - photo_width) / 2.0,
            y: (f64::from(height) - photo_height) / 2.0 + position * max_offset,
            width: photo_width,
            height: photo_height,
        };
        return Ok(CanvasLayoutResult {
            width,
            height,
            image,
            visible_image: Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(width),
                height: f64::from(height),
            },
        });
    }

    if frame == FrameKind::None {
        let scale = match size {
            OutputSize::Original => 1.0,
            OutputSize::ShortEdge(edge) if edge > 0 => {
                f64::from(edge) / f64::from(source_width.min(source_height))
            }
            OutputSize::ShortEdge(_) => return Err(GeometryError::InvalidOutputSize),
        };
        let width = checked_round_dimension(f64::from(source_width) * scale)?;
        let height = checked_round_dimension(f64::from(source_height) * scale)?;
        check_output(width, height)?;
        let image = Rect {
            x: 0.0,
            y: 0.0,
            width: f64::from(width),
            height: f64::from(height),
        };
        return Ok(CanvasLayoutResult {
            width,
            height,
            image,
            visible_image: image,
        });
    }

    let fraction = |value: f64| finite_clamp(value, 0.0, 49.0, 0.0) / 100.0;
    let left = fraction(padding_left);
    let right = fraction(padding_right);
    let top = fraction(padding_top);
    let bottom = fraction(padding_bottom);
    let canvas_width_exact = f64::from(source_width) / (1.0 - left - right);
    let canvas_height_exact = f64::from(source_height) / (1.0 - top - bottom);
    let scale = match size {
        OutputSize::Original => 1.0,
        OutputSize::ShortEdge(edge) if edge > 0 => {
            f64::from(edge) / canvas_width_exact.min(canvas_height_exact)
        }
        OutputSize::ShortEdge(_) => return Err(GeometryError::InvalidOutputSize),
    };
    let width = checked_ceil_dimension(canvas_width_exact * scale)?;
    let height = checked_ceil_dimension(canvas_height_exact * scale)?;
    check_output(width, height)?;
    let image = Rect {
        x: f64::from(width) * left,
        y: f64::from(height) * top,
        width: f64::from(source_width) * scale,
        height: f64::from(source_height) * scale,
    };
    Ok(CanvasLayoutResult {
        width,
        height,
        image,
        visible_image: image,
    })
}

fn finite_clamp(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn checked_round_dimension(value: f64) -> Result<u32, GeometryError> {
    checked_dimension(value.round())
}

fn checked_ceil_dimension(value: f64) -> Result<u32, GeometryError> {
    checked_dimension(value.ceil())
}

fn checked_dimension(value: f64) -> Result<u32, GeometryError> {
    if !value.is_finite() || value < 1.0 || value > f64::from(MAX_OUTPUT_EDGE) {
        return Err(GeometryError::OutputTooLarge);
    }
    Ok(value as u32)
}

fn check_output(width: u32, height: u32) -> Result<(), GeometryError> {
    if u64::from(width) * u64::from(height) > MAX_OUTPUT_PIXELS
        || width > MAX_OUTPUT_EDGE
        || height > MAX_OUTPUT_EDGE
    {
        return Err(GeometryError::OutputTooLarge);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(width: u32, height: u32) -> LayoutRequest {
        LayoutRequest {
            source_width: width,
            source_height: height,
            ..LayoutRequest::default()
        }
    }

    #[test]
    fn original_padding_is_solved_against_final_canvas() {
        let result = calculate_layout(LayoutRequest {
            padding_top: 10.0,
            padding_bottom: 10.0,
            padding_left: 5.0,
            padding_right: 5.0,
            ..request(4000, 3000)
        })
        .unwrap();
        assert_eq!((result.width, result.height), (4445, 3750));
        assert_eq!(result.image.x, 222.25);
        assert_eq!(result.image.y, 375.0);
        assert_eq!(result.image.width, 4000.0);
        assert_eq!(result.image.height, 3000.0);
    }

    #[test]
    fn short_edge_scales_the_complete_padded_canvas() {
        let result = calculate_layout(LayoutRequest {
            size: OutputSize::ShortEdge(1000),
            padding_top: 10.0,
            padding_bottom: 10.0,
            ..request(4000, 3000)
        })
        .unwrap();
        assert_eq!(result.height, 1000);
        assert_eq!(result.width, 1067);
        assert_eq!(result.image.y, 100.0);
    }

    #[test]
    fn none_style_ignores_saved_padding() {
        let result = calculate_layout(LayoutRequest {
            frame: FrameKind::None,
            padding_top: 20.0,
            padding_left: 30.0,
            ..request(4000, 3000)
        })
        .unwrap();
        assert_eq!((result.width, result.height), (4000, 3000));
        assert_eq!(
            result.image,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 4000.0,
                height: 3000.0
            }
        );
    }

    #[test]
    fn portrait_card_keeps_photo_geometry_and_clips_to_canvas() {
        let result = calculate_layout(LayoutRequest {
            canvas: CanvasLayout::PortraitCard,
            portrait_ratio: 0.8,
            portrait_photo_size: 80.0,
            portrait_vertical_position: 0.5,
            ..request(4000, 3000)
        })
        .unwrap();
        assert_eq!((result.width, result.height), (4000, 5000));
        assert_eq!(
            result.visible_image,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 4000.0,
                height: 5000.0
            }
        );
        assert!(result.image.y + result.image.height > f64::from(result.height));
    }

    #[test]
    fn rejects_zero_size_and_hostile_dimensions() {
        assert_eq!(
            calculate_layout(request(0, 3000)),
            Err(GeometryError::InvalidSourceDimensions)
        );
        assert_eq!(
            calculate_layout(LayoutRequest {
                size: OutputSize::ShortEdge(0),
                ..request(4000, 3000)
            }),
            Err(GeometryError::InvalidOutputSize)
        );
        assert_eq!(
            calculate_layout(request(32_768, 32_768)),
            Err(GeometryError::OutputTooLarge)
        );
    }
}
