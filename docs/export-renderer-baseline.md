# Export renderer baseline

Phase 1 records the behavior of the renderer that ships before the Rust core migration. This document is the comparison contract for later renderer work.

## Phase 1 implementation before the core cutover

The export command and batch lifecycle live in `src-tauri/src/export.rs`. They own destination grants, single-run registration, progress, cancellation, collision-safe output creation, cleanup, and retry results. Shared layout calculations also live there. `src-tauri/src/export/metadata.rs` parses and attaches EXIF/XMP metadata.

Before the Phase 3 cutover, pixel rendering was macOS-only: `src-tauri/src/export/macos.rs` called the Objective-C implementation in `src-tauri/src/export/macos.m`. It used CoreGraphics, CoreText, ImageIO, and optionally statically linked libwebp/sharpyuv discovered by `build.rs`. Windows reported that export was unavailable. This section describes the Phase 1 baseline, not the current production renderer.

### Existing output surface

- Formats: JPEG, PNG, WebP; quality is passed to JPEG/WebP encoding.
- Sizes: Original and short-edge 720 / 1080 / 1440 / 2160.
- Layouts: Standard and Portrait Card; percentage padding; None preserves the source canvas.
- Frame styles: None, Black, White, Soft White, Soft Black, Custom, Blurred, Ambient Gradient, Edge Stretch.
- Image transforms: crop and rotation; source files are opened read-only.
- Overlays: text with font family, weight, anchors, photo-relative placement, color, opacity and metadata-driven values.
- Rendering effects: inset, shadow, blur, brightness/opacity, ambient color sampling and edge stretch.
- Metadata: category-filtered EXIF/XMP, GPS and serial controls, corrections, and sRGB/original color-space options.
- Batch behavior: asynchronous jobs, progress, cancellation policy, collision-safe names, partial success and retry support are handled by Tauri-facing code.

The frontend preview is implemented separately in TypeScript/Canvas/Pixi paths. Similarity is expected for geometry, colors, text placement and effects; raster antialiasing and interpolation may differ.

## Reproducible renderer samples

The developer CLI uses the production renderer and emits nine PNGs, one for each frame style plus Portrait Card:

```sh
cargo run --manifest-path src-tauri/Cargo.toml --bin documentation-media-examples -- \
  scripts/media/fixtures/jellyfish.jpg /tmp/lustra-export-baseline
```

The input is the repository's documentation sample, not a user's photo. The generated images are intentionally kept outside the repository; attach them to a CI artifact or review bundle when comparing a later renderer. The generator currently covers frame styles and Portrait Card but does not cover text, metadata, crop, ICC, or encoder quality; those require dedicated fixtures in the next implementation phase.

For an individual case with explicit format, size, metadata, crop, and text settings, use the developer-only `export-renderer-baseline-case` binary. Pass a job JSON and export settings JSON so the saved artifact can be recreated exactly:

```sh
cargo run --release --manifest-path src-tauri/Cargo.toml \
  --bin export-renderer-baseline-case -- \
  scripts/media/fixtures/jellyfish.jpg /tmp/job.json /tmp/settings.json /tmp/baseline.png [count]
```

The optional count renders the same input repeatedly within one process into a directory, for measuring the renderer loop at 10/30/100 items. A directory may be passed as the source; supported image files in that directory are sorted by name and cycled through the requested count. Add `legacy` or `rust` after the count to select the implementation. The binary calls the same metadata filtering path as batch export. It is test tooling only; it does not add a user-facing CLI product surface.

The `documentation-media-examples` binary accepts the optional `legacy` or `rust` engine argument and generates the same nine styles through that renderer. The shell wrapper passes its selected engine to this sample generator as well as to explicit text/crop, Original-format, and batch cases.

The repository fixture `src-tauri/tests/fixtures/export-renderer-baseline/text-crop.json` exercises a rotated crop, blurred background, inset/shadow, mixed Japanese/English text, two anchors, font weights, opacity, and photo-relative placement. Pair it with `png-1440-srgb.json` and the documented `jellyfish.jpg` source to regenerate this case. The current baseline uses the local system's Arial and fallback fonts; cross-OS typography comparisons must use an identical redistributable font file and record its checksum.

To reproduce the local 24 MP / 45 MP measurements on macOS, use the repeatable wrapper. It builds the release CLIs, scales the chosen source and three repository documentation photos into temporary JPEG inputs, records environment and checksums, and stores per-run `time -l` logs and rendered outputs at the destination. It measures frame variants and text/crop PNG at 1440 px, Original-size JPEG/PNG/WebP from `plain-black.json`, and same-source plus mixed-source loops at 10/30/100:

```sh
scripts/export-renderer-baseline.sh \
  scripts/media/fixtures/jellyfish.jpg /tmp/lustra-export-baseline-legacy 5 legacy
scripts/export-renderer-baseline.sh \
  scripts/media/fixtures/jellyfish.jpg /tmp/lustra-export-baseline-rust 5 rust
```

Run it from any working directory. The script requires macOS, `sips`, Rust/Cargo, and a repository checkout; no generated images are added to Git.

Record alongside every comparison: git SHA, OS/version, CPU architecture, Rust toolchain, input SHA-256, JSON job settings, selected font file and SHA-256, output format/quality/size, wall time, peak resident memory, and output byte size. Compare dimensions and geometry exactly; compare pixels/SSIM for raster output, and inspect metadata separately. Do not use encoded file hashes as an image-quality metric.

### Initial shared-core comparison (macOS)

On 2026-11-29, the same `jellyfish.jpg` fixture, JSON settings, and local system fonts were rendered with the legacy CoreGraphics path and `lustra-core`. The 1440-short-edge output dimensions matched at 2165 × 1441. FFmpeg SSIM / PSNR results were:

| Case | SSIM | PSNR | Notes |
|---|---:|---:|---|
| Plain black frame, no crop or text, Original PNG | 0.9941 | 47.15 dB | Main image geometry and resize |
| Black frame, rotated crop, no text, 1440 PNG | 0.9676 | 31.69 dB | Includes crop, rotation, scaling and frame geometry |
| Blurred frame, rotated crop, no text, 1440 PNG | 0.9665 | 32.09 dB | Same fixture with blurred background enabled |
| Full text/crop fixture, blurred frame, 1440 PNG | 0.9574 | 26.34 dB | Also includes two text overlays, inset and shadow |

The un-cropped base case is close. Crop/rotation and typography/interpolation account for larger pixel differences, while the blur implementation has its own bounded CPU kernel and does not reproduce CoreGraphics sampling exactly. The comparison images were inspected at full size and show similar overall composition, but this is not yet a cross-platform golden-image acceptance result. The values are diagnostic only; no passing threshold has been selected. Re-run both engines on the same machine after renderer changes and investigate any geometry changes or visually significant difference before switching production export.

## Shared-core comparison after resize and reduced-JPEG optimization

On the same Apple M2/macOS 26.6.2 setup, the current core was measured five times per case on the generated 24 MP and 45 MP JPEG fixtures. The source dimensions below match the legacy canvas dimensions exactly. Text/crop PNG comparisons against the legacy outputs produce SSIM 0.9612 / PSNR 26.36 dB at 24 MP and SSIM 0.9538 / PSNR 25.65 dB at 45 MP. The 45 MP JPEG uses reduced-IDCT decoding for this short-edge export; the detail difference is visible in the similarity scores, while frame and photo placement remain aligned. These are macOS diagnostic comparisons, not approved cross-platform thresholds.

The text/crop fixture requested Arial. Font source reporting from the Rust shaped runs resolved these files on the measurement Mac:

| Font file used by shaped glyphs | SHA-256 |
|---|---|
| `/System/Library/Fonts/Supplemental/Arial.ttf` | `525979822591a3447cfc49d943d6f7683508e25543407871c0ed8fed05fd2bd9` |
| `/System/Library/AssetsV2/com_apple_MobileAsset_Font8/86ba2c91f017a3749571a82f2c6d890ac7ffb2fb.asset/AssetData/PingFang.ttc` | `9ff3ce9439fe285cdabb46f9ceb46b1ac58f1ca07e6f4a764e8286db621a0af9` |
| `/System/Library/Fonts/ヒラギノ角ゴシック W4.ttc` | `e1ee608f584acdaffc898efac7e2c9fa1c19457474bf215f6b7031ca720993d1` |
| `/System/Library/Fonts/SFNS.ttf` | `2bfd40dc72e6759e248f82a52a40d551338979fffc9b5c070e685b4b7ad19e66` |

The baseline script asks the Rust adapter to report glyph-resolved font files and stores their paths and checksums in `environment.txt`. These macOS system-font files cannot serve as cross-OS goldens; the cross-platform font comparison must use the same redistributable fixture font on every runner.

The same fixture was rendered once through both engines for the nine frame samples. All canvas dimensions matched; the table records SSIM after the Edge Stretch alpha-composite correction. The images were inspected at full size. Remaining Ambient Gradient and Edge Stretch differences come from their bounded color-sampling and blur kernels, so those effects still need review on more source images before cutover.

| Frame sample | Dimensions | SSIM |
|---|---:|---:|
| White | 2165 × 1441 | 0.9835 |
| Soft White | 2165 × 1441 | 0.9837 |
| Black | 2165 × 1441 | 0.9911 |
| Soft Black | 2165 × 1441 | 0.9907 |
| Custom | 2165 × 1441 | 0.9855 |
| Blurred | 2165 × 1441 | 0.9900 |
| Ambient Gradient | 2165 × 1441 | 0.9500 |
| Edge Stretch | 2165 × 1441 | 0.9312 |
| Portrait Card | 1440 × 1800 | 0.9878 |

For text/crop PNG, the five cold one-request runs have a median of 0.51 s (0.50–0.52 s) at 24 MP and 0.50 s (0.49–0.50 s) at 45 MP. The Phase 1 legacy medians were 0.21 s in both cases. The Rust CLI starts a new process and loads system fonts for every measured request; the production adapter retains its shaped-font database per worker thread. The batch figures below therefore describe the warmed renderer loop more closely.

| Workload | Input | Legacy wall time | Rust core wall time (median, range) | Legacy max RSS | Rust core max RSS | Rust CPU use (median) |
|---|---:|---:|---:|---:|---:|---:|
| Same-source batch, 10 | 24 MP | 1.70 s | 1.91 s (1.87–1.94) | 194,854,912 B | 120,422,400 B | 91.1% |
| Same-source batch, 30 | 24 MP | 5.02 s | 4.96 s (4.95–4.97) | 257,916,928 B | 114,753,536 B | 101.4% |
| Same-source batch, 100 | 24 MP | 16.68 s | 15.67 s (15.64–15.72) | 257,982,464 B | 116,736,000 B | 105.7% |
| Same-source batch, 10 | 45 MP | 1.69 s | 1.85 s (1.83–1.86) | 160,104,448 B | 78,249,984 B | 89.8% |
| Same-source batch, 30 | 45 MP | 4.95 s | 4.81 s (4.79–4.82) | 213,876,736 B | 80,330,752 B | 99.8% |
| Same-source batch, 100 | 45 MP | 16.33 s | 15.14 s (15.11–15.16) | 214,204,416 B | 87,703,552 B | 104.0% |
| Mixed-source batch, 100 | mixed 24 / 45 MP | 16.68 s | 15.82 s (15.79–15.86) | 257,048,576 B | 206,110,720 B | 105.3% |

The legacy batch values are Phase 1 five-run medians; this table reports five Rust runs and shows the legacy peak RSS from the recorded run. Rust's 100-item loop is 6.1% faster for 24 MP and 7.3% faster for 45 MP in these measurements. Peak RSS is 54.8% lower at 24 MP and 59.1% lower at 45 MP. The repeated-source batches cycle the same photo and do not represent 100 unique files.

The Rust measurement run's `environment.txt` records base commit `3ecfee9692a86721a5a1cf1fb3936c70e96a329a`; the Phase 2 renderer sources were uncommitted changes on that base at measurement time. The raw five-run logs and images are retained under `/tmp/lustra-export-rust-final` on the developer machine and are not repository artifacts.

Original-size output dimensions also match the legacy measurements: 7,895 × 5,264 for 24 MP and 9,869 × 7,895 for 45 MP. Five-run Rust PNG medians are 0.43 s / 507,641,856 B RSS / 18,581,532 output bytes (24 MP) and 0.72 s / 929,628,160 B / 29,657,473 bytes (45 MP). The legacy PNG medians were 1.03 s / 618,954,752 B / 23,505,324 bytes and 1.82 s / 1,130,561,536 B / 38,726,429 bytes, respectively. Original JPEG medians are 0.63 s and 1.10 s; lossy WebP medians are 2.00 s and 3.59 s. Rust WebP peak RSS reached 657,932,288 B at 24 MP and 1,220,132,864 B at 45 MP, above the legacy values of 487,178,240 B and 892,911,616 B. This is a known encoder memory cost: bundled libwebp imports the full RGBA canvas into its internal picture buffer. Its low-memory mode was tested at 45 MP; it reduced maximum RSS by only about 2.5% and increased wall time from 3.59 s to 6.33 s, so it is not enabled. This needs another look before the production cutover, especially for memory-constrained devices.

## Measurement protocol

For an apples-to-apples baseline, use the same generated 24 MP and 45 MP source images, same job JSON and output settings for both implementations. Warm up once, then run at least five measured iterations per case and report median and range. Measure single-image cases first, then batches of 10, 30 and 100; record wall time, peak RSS, CPU utilization and output bytes. Include JPEG/PNG/WebP, Original and short-edge sizes, plain frame, blur background and text overlay. Preserve all raw measurements and machine details with the comparison artifact. Do not compare across different hardware as a performance regression.

## Measurements available at Phase 1

An initial local baseline was collected on 2026-11-29. Environment: macOS 26.6.2 (Darwin 25.6.0), Apple M2, 16 GiB RAM, arm64, Rust 1.93.1, release build from commit `8808834`. The source was `scripts/media/fixtures/jellyfish.jpg` (3000 × 1996, SHA-256 `d8d595e1c43e12e691434297b11e3bd92c14191a365af1e913defee7a8f264d0`). `sips` produced temporary JPEG inputs at 6000 × 4000 (24 MP) and 7500 × 6000 (45 MP); their hashes and outputs were kept under `/tmp/lustra-renderer-baseline-2026-11-29`, not committed.

Each measured invocation ran the production `documentation-media-examples` CLI once, producing nine PNGs (the eight Standard frame styles plus Portrait Card) at the CLI's fixed short edge of 1440 px. A second case used the text/crop JSON fixture and the explicit-settings baseline CLI at a 1440 px short edge. A release build and one warm-up per case were completed before timing. Five invocations per input were timed with `/usr/bin/time -l`; values below are wall time, with maximum RSS and output bytes from a measured run:

| Input | Runs | Wall time (median, range) | Maximum RSS (range) | PNG output bytes (run 5) |
|---|---:|---:|---:|---:|
| 24 MP | 5 | 1.29 s (1.22–1.34 s) | 149,209,088–151,420,928 bytes | 21,688,320 |
| 45 MP | 5 | 1.18 s (1.17–1.22 s) | 127,369,216–129,155,072 bytes | 18,456,576 |

The separate text/crop case measures one PNG export with a blurred background, inset and shadow, rotated crop, and two text overlays including Japanese fallback:

| Input | Runs | Wall time (median, range) | Maximum RSS (range) | PNG output bytes |
|---|---:|---:|---:|---:|
| 24 MP | 5 | 0.21 s (0.21–0.22 s) | 100,384,768–100,548,608 bytes | 2,620,365 |
| 45 MP | 5 | 0.21 s (0.21–0.21 s) | 79,233,024–79,265,792 bytes | 2,203,589 |

Original-size measurements use `plain-black.json` (12% padding, no crop or text), quality 90, and sRGB. Output dimensions include padding:

| Input | Format | Output dimensions | Wall time median (range) | Maximum RSS range | Output bytes |
|---|---|---:|---:|---:|---:|
| 24 MP | JPEG | 7895 × 5264 | 0.35 s (0.35–0.37 s) | 576,552,960–576,585,728 bytes | 3,081,553 |
| 24 MP | PNG | 7895 × 5264 | 1.03 s (1.02–1.05 s) | 618,872,832–618,954,752 bytes | 23,505,324 |
| 24 MP | WebP | 7895 × 5264 | 1.96 s (1.96–1.97 s) | 487,178,240 bytes | 774,522 |
| 45 MP | JPEG | 9869 × 7895 | 0.61 s (0.61–0.61 s) | 1,061,863,424–1,061,879,808 bytes | 5,124,766 |
| 45 MP | PNG | 9869 × 7895 | 1.82 s (1.81–1.82 s) | 1,130,512,384–1,130,561,536 bytes | 38,726,429 |
| 45 MP | WebP | 9869 × 7895 | 3.59 s (3.59–3.60 s) | 892,895,232–892,911,616 bytes | 1,266,842 |

Repeated-render batches use the mixed Japanese/English text/crop case at a 1440 px short edge. Each item repeats the same source and settings in one process; this measures renderer throughput and memory reuse, not Tauri scheduling, IPC progress events, cancellation, or varied-source decode behavior.

| Input | Items | Wall time median (range) | Median per item | Maximum RSS range | Output bytes per run |
|---|---:|---:|---:|---:|---:|
| 24 MP | 10 | 1.70 s (1.69–1.73 s) | 170.0 ms | 194,691,072–194,756,608 bytes | 26,203,650 |
| 24 MP | 30 | 4.98 s (4.96–5.01 s) | 166.0 ms | 257,703,936–257,785,856 bytes | 78,610,950 |
| 24 MP | 100 | 16.68 s (16.54–16.71 s) | 166.8 ms | 257,736,704–257,884,160 bytes | 262,036,500 |
| 45 MP | 10 | 1.69 s (1.69–1.72 s) | 169.0 ms | 159,875,072–160,006,144 bytes | 22,035,890 |
| 45 MP | 30 | 4.95 s (4.93–4.95 s) | 165.0 ms | 213,549,056–213,647,360 bytes | 66,107,670 |
| 45 MP | 100 | 16.33 s (16.29–16.35 s) | 163.3 ms | 213,925,888–215,384,064 bytes | 220,358,900 |

Mixed-source batches cycle through four files: 24 MP jellyfish, aviation and illumination images, plus a 45 MP alley image. This samples repeated decode across several paths and image contents; it is not a 100-unique-photo workload.

| Items | Wall time median (range) | Median per item | Maximum RSS range | Output bytes per run |
|---:|---:|---:|---:|---:|
| 10 | 1.72 s (1.71–1.72 s) | 172.0 ms | 195,166,208–195,215,360 bytes | 26,055,957 |
| 30 | 5.02 s (5.02–5.03 s) | 167.3 ms | 256,475,136–256,540,672 bytes | 78,636,207 |
| 100 | 16.68 s (16.67–16.75 s) | 166.8 ms | 256,573,440–257,032,192 bytes | 262,901,250 |

An on-disk metadata smoke comparison also used a temporary copy of `test_exif_01.jpg`, with fictional camera/lens/date/exposure/GPS values written into that copy. JPEG, PNG, and WebP outputs all retained the selected corrected model/lens, exposure, ISO, and date fields; GPS fields were absent with `keepGps=false`. ExifTool read each actual output file. The source copy's SHA-256 was identical before and after rendering. This fixture did not contain a serial-number tag, so serial deletion is covered by the existing synthetic Rust test rather than claimed by this file-level check.

These numbers are a renderer baseline, not a full application throughput matrix: metadata retention sweeps, encoder quality sweeps, 100 unique photos, and Tauri-level progress/cancellation are not covered. The fixed-short-edge cases should not be compared as evidence that larger input is faster; they use distinct source dimensions and the outputs are scaled to 1440 px. Original-size cases show a substantial peak-RSS range and are specific to this Apple M2/macOS environment. The historical Objective-C implementation could only be measured on macOS; current shared-core tests run on macOS, Windows, and Linux.

## Known compatibility boundary

The Phase 3 production export path switched macOS and Windows to `lustra-core`; Phase 4 then removed the Objective-C renderer, FFI, and its build integration. The current baseline script measures only the shared Rust renderer. The legacy-to-Rust results above are retained as historical measurements. To rerun the old engine for comparison, create a temporary worktree at the pre-removal Phase 2 commit `2f7366d` and use the baseline tooling there. Linux desktop packaging is outside the current support surface; Linux validates the shared core and the existing headless app test path in CI. Real installed system-font comparisons are distinct from the identical-font fixture comparison below and have not been performed on a physical Windows device.

## Cross-platform core comparison

The `Export core` GitHub Actions workflow runs the shared core tests on macOS, Windows, and Linux. Each runner also writes the same synthetic frame, crop/effect, and Japanese text PNGs using the subsetted Noto Sans JP test font at `src-tauri/crates/lustra-core/tests/fixtures/NotoSansJP-test.ttf`. A comparison job checks exact output dimensions and reports mean, p99, and maximum channel difference plus global SSIM. It uploads amplified difference PNGs and `metrics.txt` as artifacts. Dimensions are required to match; pixel metrics are reported without a pass threshold until representative runner measurements justify one. The fixture source and license are recorded beside the font.
