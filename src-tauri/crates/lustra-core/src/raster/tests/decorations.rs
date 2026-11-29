use super::*;

#[test]
fn shadow_darkens_the_matte_next_to_the_photo_without_tinting_the_photo() {
    let output = render_solid_frame(
        &source(1000, 1000, [255, 255, 255, 255]),
        SolidFrame {
            layout: LayoutRequest {
                padding_left: 10.0,
                padding_right: 10.0,
                ..LayoutRequest::default()
            },
            background: [255, 255, 255, 255],
            crop: None,
            blurred_background: None,
            show_shadow: true,
            inset_color: None,
            edge_stretch: None,
            ambient_gradient: None,
        },
    )
    .unwrap();
    assert_eq!(output.get_pixel(125, 625).0, [255, 255, 255, 255]);
    assert!(output.get_pixel(123, 625).0[0] < 255);
    assert_eq!(output.get_pixel(126, 625).0, [255, 255, 255, 255]);
}

#[test]
fn inset_is_clipped_to_the_photo_and_uses_alpha_compositing() {
    let output = render_solid_frame(
        &source(1000, 1000, [255, 255, 255, 255]),
        SolidFrame {
            layout: LayoutRequest {
                padding_left: 10.0,
                padding_right: 10.0,
                ..LayoutRequest::default()
            },
            background: [0, 0, 0, 255],
            crop: None,
            blurred_background: None,
            show_shadow: false,
            inset_color: Some([0, 0, 0, 128]),
            edge_stretch: None,
            ambient_gradient: None,
        },
    )
    .unwrap();
    assert_eq!(output.dimensions(), (1250, 1000));
    assert_eq!(output.get_pixel(0, 500).0, [0, 0, 0, 255]);
    assert!(output.get_pixel(132, 500).0[0] < 255);
    assert_eq!(output.get_pixel(140, 500).0, [255, 255, 255, 255]);
}
