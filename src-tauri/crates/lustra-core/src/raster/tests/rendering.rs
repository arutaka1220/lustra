use super::*;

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
