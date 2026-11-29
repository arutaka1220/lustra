use super::*;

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
