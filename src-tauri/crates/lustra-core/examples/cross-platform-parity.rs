use image::{ImageBuffer, Rgba, RgbaImage};
use lustra_core::{
    color::OutputColorSpace,
    encoder::OutputFormat,
    geometry::{CanvasLayout, FrameKind, LayoutRequest, OutputSize},
    pipeline::{export_path, ExportRequest},
    raster::{BlurredBackground, CropTransform, SolidFrame},
    typography::{AnchoredText, TextAnchor, TextAnchorMode, TypographyEngine},
};
use std::{env, fs, path::Path, path::PathBuf};

const CASES: [&str; 3] = ["frame", "effects", "japanese-text"];
const COMPARED_IMAGES: [&str; 4] = ["source", "frame", "effects", "japanese-text"];
const TEST_FONT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/NotoSansJP-test.ttf"
);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("render") => {
            let output = PathBuf::from(args.next().ok_or("missing output directory")?);
            if args.next().is_some() {
                return Err("unexpected extra argument".into());
            }
            render_cases(&output)?;
        }
        Some("compare") => {
            let artifacts = PathBuf::from(args.next().ok_or("missing artifact directory")?);
            let differences = PathBuf::from(args.next().ok_or("missing difference directory")?);
            if args.next().is_some() {
                return Err("unexpected extra argument".into());
            }
            compare_platforms(&artifacts, &differences)?;
        }
        _ => {
            return Err(
                "usage: cross-platform-parity <render OUTPUT | compare ARTIFACTS DIFFS>".into(),
            )
        }
    }
    Ok(())
}

fn render_cases(output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(output)?;
    let source_path = output.join("source.png");
    let source = ImageBuffer::from_fn(120, 80, |x, y| {
        Rgba([
            (x * 255 / 119) as u8,
            (y * 255 / 79) as u8,
            ((x * 3 + y * 5) % 256) as u8,
            255,
        ])
    });
    fs::write(
        &source_path,
        lustra_core::encoder::encode_rgba(&source, OutputFormat::Png, 100)?,
    )?;

    for case in CASES {
        let frame = frame_for(case);
        let text = if case == "japanese-text" {
            vec![AnchoredText {
                text: "Lustra 写真フレーム 0123 ABC abc",
                anchor: TextAnchor::BottomCenter,
                anchor_mode: TextAnchorMode::Canvas,
                x: 0.0,
                y: -8.0,
                size: 42.0,
                font_family: "Noto Sans JP",
                weight: 400,
                color: [250, 248, 242, 255],
                opacity: 100.0,
            }]
        } else {
            Vec::new()
        };
        let mut typography = TypographyEngine::new_with_font_files([PathBuf::from(TEST_FONT)]);
        let bytes = export_path(
            &source_path,
            ExportRequest {
                frame,
                text: &text,
                format: OutputFormat::Png,
                quality: 100,
                color_space: OutputColorSpace::Srgb,
            },
            &mut typography,
        )?;
        let pixels = image::load_from_memory(&bytes)?.to_rgba8();
        if case == "japanese-text" {
            let visible_text_pixels = pixels
                .pixels()
                .filter(|pixel| pixel[0] > 240 && pixel[1] > 238 && pixel[2] > 232)
                .count();
            if visible_text_pixels < 8 {
                return Err("the shared Noto Sans JP fixture produced no visible text".into());
            }
        }
        fs::write(output.join(format!("{case}.png")), bytes)?;
    }
    Ok(())
}

fn frame_for(case: &str) -> SolidFrame {
    let mut frame = SolidFrame {
        layout: LayoutRequest {
            source_width: 120,
            source_height: 80,
            size: OutputSize::ShortEdge(192),
            canvas: CanvasLayout::Standard,
            frame: FrameKind::Framed,
            padding_top: 12.0,
            padding_bottom: 18.0,
            padding_left: 10.0,
            padding_right: 16.0,
            ..LayoutRequest::default()
        },
        background: [34, 46, 58, 255],
        crop: None,
        blurred_background: None,
        show_shadow: false,
        inset_color: None,
        edge_stretch: None,
        ambient_gradient: None,
    };
    if case == "effects" {
        frame.crop = Some(CropTransform {
            x: 0.08,
            y: 0.06,
            width: 0.84,
            height: 0.88,
            rotation: 5.0,
        });
        frame.blurred_background = Some(BlurredBackground {
            strength: 10.0,
            brightness: 0.8,
            opacity: 0.75,
        });
        frame.show_shadow = true;
        frame.inset_color = Some([238, 232, 220, 210]);
    }
    frame
}

fn compare_platforms(root: &Path, differences: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(differences)?;
    let mut platforms = fs::read_dir(root)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    platforms.sort();
    if platforms.len() != 3 {
        return Err(format!(
            "expected three platform artifacts, found {}",
            platforms.len()
        )
        .into());
    }

    let reference = &platforms[0];
    let mut failed = false;
    let mut report = String::new();
    for platform in platforms.iter().skip(1) {
        for case in COMPARED_IMAGES {
            let reference_image = image::open(reference.join(format!("{case}.png")))?.to_rgba8();
            let actual = image::open(platform.join(format!("{case}.png")))?.to_rgba8();
            if reference_image.dimensions() != actual.dimensions() {
                failed = true;
                report.push_str(&format!(
                    "{case}: dimensions differ between {} and {}: {:?} vs {:?}\n",
                    reference.file_name().unwrap().to_string_lossy(),
                    platform.file_name().unwrap().to_string_lossy(),
                    reference_image.dimensions(),
                    actual.dimensions()
                ));
                continue;
            }
            let (mean, p99, max) = channel_differences(&reference_image, &actual);
            let ssim = structural_similarity(&reference_image, &actual);
            let diff = difference_image(&reference_image, &actual);
            let pair_name = format!("{}-{case}", platform.file_name().unwrap().to_string_lossy());
            diff.save(differences.join(format!("{pair_name}-diff.png")))?;
            let line = format!(
                "{case}: {} vs {} dimensions={:?} mean_abs={mean:.3} p99_abs={p99} max_abs={max} ssim={ssim:.6}\n",
                reference.file_name().unwrap().to_string_lossy(),
                platform.file_name().unwrap().to_string_lossy(),
                actual.dimensions()
            );
            print!("{line}");
            report.push_str(&line);
        }
    }
    fs::write(differences.join("metrics.txt"), report)?;
    if failed {
        return Err("cross-platform output dimensions differ; see comparison artifacts".into());
    }
    Ok(())
}

fn channel_differences(left: &RgbaImage, right: &RgbaImage) -> (f64, u8, u8) {
    let mut deltas = left
        .pixels()
        .zip(right.pixels())
        .flat_map(|(a, b)| {
            a.0.into_iter()
                .zip(b.0)
                .map(|(left, right)| left.abs_diff(right))
        })
        .collect::<Vec<_>>();
    let sum = deltas.iter().map(|value| u64::from(*value)).sum::<u64>();
    let mean = sum as f64 / deltas.len() as f64;
    deltas.sort_unstable();
    let p99_index = (deltas.len() - 1) * 99 / 100;
    (mean, deltas[p99_index], *deltas.last().unwrap())
}

fn structural_similarity(left: &RgbaImage, right: &RgbaImage) -> f64 {
    let count = (left.width() * left.height() * 3) as f64;
    let mut sum_left = 0.0;
    let mut sum_right = 0.0;
    let mut sum_left_squared = 0.0;
    let mut sum_right_squared = 0.0;
    let mut sum_product = 0.0;
    for (a, b) in left.pixels().zip(right.pixels()) {
        for channel in 0..3 {
            let a = f64::from(a.0[channel]);
            let b = f64::from(b.0[channel]);
            sum_left += a;
            sum_right += b;
            sum_left_squared += a * a;
            sum_right_squared += b * b;
            sum_product += a * b;
        }
    }
    let mean_left = sum_left / count;
    let mean_right = sum_right / count;
    let variance_left = sum_left_squared / count - mean_left * mean_left;
    let variance_right = sum_right_squared / count - mean_right * mean_right;
    let covariance = sum_product / count - mean_left * mean_right;
    let c1 = (0.01_f64 * 255.0).powi(2);
    let c2 = (0.03_f64 * 255.0).powi(2);
    ((2.0 * mean_left * mean_right + c1) * (2.0 * covariance + c2))
        / ((mean_left.powi(2) + mean_right.powi(2) + c1) * (variance_left + variance_right + c2))
}

fn difference_image(left: &RgbaImage, right: &RgbaImage) -> RgbaImage {
    ImageBuffer::from_fn(left.width(), left.height(), |x, y| {
        let a = left.get_pixel(x, y).0;
        let b = right.get_pixel(x, y).0;
        Rgba([
            a[0].abs_diff(b[0]).saturating_mul(4),
            a[1].abs_diff(b[1]).saturating_mul(4),
            a[2].abs_diff(b[2]).saturating_mul(4),
            255,
        ])
    })
}
