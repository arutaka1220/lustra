# lustra-core

`lustra-core` is the platform-independent image pipeline. It has no Tauri, GUI, or OS API dependency. The Tauri crate remains responsible for IPC, file permissions, export jobs, progress, cancellation, and metadata policy.

## Current modules

- `decoder`: bounded JPEG, PNG, and WebP decoding, EXIF orientation, and ICC extraction. Paths remain `Path` values so non-UTF-8 and Unicode paths work.
- `geometry`: canvas, padding, short-edge, Original, None, and Portrait Card layout calculations. Output is capped at 90 megapixels and 32,768 pixels per edge.
- `raster`: CPU composition, source-to-output crop resizing, rotation, blurred background, Ambient Gradient, Edge Stretch, shadow, inset, and text over the same output buffer.
- `typography`: shaped Unicode text, system font discovery through `cosmic-text`, font fallback, weight, tracking, anchor geometry, and opacity.
- `color`: ICC parsing and sRGB / Original transforms through `moxcms`, plus Ambient Gradient color extraction.
- `encoder`: JPEG, PNG, and lossy WebP encoding with optional ICC embedding.
- `pipeline`: file-oriented decode, render, color-convert, and encode entry point. It returns bytes and never changes the source file.

The app adapter must resolve metadata templates and corrections before passing text overlays. It also supplies export settings and continues to own EXIF/XMP filtering and destination-file safety.

## Dependencies

| Crate | Role and reason | License / minimum Rust |
|---|---|---|
| `image` 0.25.10 | JPEG/PNG/WebP decoding, EXIF orientation, ICC access, resizing, and JPEG/PNG encoding | MIT OR Apache-2.0 / Rust 1.88 |
| `jpeg-decoder` 0.3.2 | JPEG reduced-IDCT decoding for short-edge exports, avoiding a full-resolution pixel allocation | MIT OR Apache-2.0 / Rust 1.61 |
| `cosmic-text` 0.19.0 | Unicode shaping, glyph rasterization, installed-font discovery, and fallback | MIT OR Apache-2.0 / Rust 1.89 |
| `fast_image_resize` 6.2.0 | SIMD Lanczos resizing and source-window cropping directly into the output photo rectangle, avoiding a full-size intermediate crop | MIT OR Apache-2.0 / Rust 1.87 |
| `moxcms` 0.8.1 | ICC profile parsing and CPU color transforms; SIMD paths are selected by target features | BSD-3-Clause OR Apache-2.0 / Rust 1.85 |
| `webp` 0.3.1 + `libwebp-sys` 0.9.6 | Lossy WebP quality control; `image`'s WebP encoder is lossless-only. The binding is MIT and bundled libwebp source is BSD-3-Clause. | MIT OR Apache-2.0 / wrapper MSRV not declared |

The core declares Rust 1.89 because `cosmic-text` sets that minimum. JPEG reduced decoding uses an eighth-, quarter-, half-, or full-resolution IDCT chosen from the requested output and crop; EXIF orientation and full source dimensions are preserved separately for geometry. SIMD Lanczos resizing is used for the photo-to-canvas step and selects supported CPU extensions at runtime; the pixel comparison remains close to the prior Lanczos path. `tiny-skia` was not added because the renderer uses `image` buffers and focused CPU operations. Rayon remains deferred: the app's existing job manager bounds complete-image parallelism, and per-image pixel operations are already SIMD-accelerated.

The Tauri adapter uses `sysinfo` 0.38.4 to query available memory before selecting one or two concurrent image jobs. It stays outside `lustra-core`; the core does not inspect host resources or manage scheduling.

`webp` builds bundled C source through `cc`. Native builds need a C compiler; cross-compiling needs a compiler for the target triple. No system WebP codec is loaded at runtime.

The cross-platform comparison fixture uses a small subset of Noto Sans JP under SIL Open Font License 1.1. Its source URL, full-font checksum, subset character list, and subset checksum are recorded in `tests/fixtures/README.md`; the license is included beside the font.

## Commands

From the repository root:

```sh
cargo fmt --manifest-path src-tauri/Cargo.toml -p lustra-core -- --check
cargo test --locked --manifest-path src-tauri/Cargo.toml -p lustra-core
cargo clippy --locked --manifest-path src-tauri/Cargo.toml -p lustra-core --all-targets -- -D warnings
cargo test --locked --manifest-path src-tauri/Cargo.toml --workspace
cargo run --locked --manifest-path src-tauri/Cargo.toml -p lustra-core --example cross-platform-parity -- render /tmp/lustra-export-parity
cargo run --locked --manifest-path src-tauri/Cargo.toml -p lustra-core --example cross-platform-parity -- compare /tmp/lustra-export-parity-artifacts /tmp/lustra-export-parity-diffs
```

Linux core tests should run on a Linux runner with its standard C build tools installed. A macOS cross-check needs a target C compiler for bundled libwebp; installing only the Rust target is not sufficient.

## Renderer comparison

The current comparison example writes the same deterministic source, frame, crop/effect, and Japanese text renders on each CI operating system. The `Export core` workflow downloads all three runner artifacts, compares canvas dimensions and decoded pixels, reports mean/p99/max channel differences and SSIM, and uploads amplified diff PNGs with the metrics. Geometry mismatches fail the workflow. Pixel metrics are reported without a chosen similarity pass threshold, so interpolation and CPU-target differences remain visible rather than being hidden by an invented bound.

The examples can also be run locally. First generate one platform's set:

```sh
cargo run --locked --manifest-path src-tauri/Cargo.toml -p lustra-core --example cross-platform-parity -- render /tmp/lustra-export-parity
```

The historical legacy-to-Rust performance and image measurements remain in `docs/export-renderer-baseline.md`. The macOS measurement script now measures only the shared Rust renderer. Recreating historical Objective-C measurements requires a temporary worktree at the pre-removal Phase 2 commit.

## Migration status

The production Tauri export command on macOS and Windows calls the shared Rust core. The adapter keeps IPC, destination authorization, job lifecycle, progress, cancellation, output-file safety, and EXIF filtering in the app. The Objective-C export renderer and its FFI/build integration were removed in Phase 4. Historical legacy comparisons are preserved in `docs/export-renderer-baseline.md`; reproducing them requires a temporary worktree at the pre-removal Phase 2 commit. Linux core builds, tests, and cross-platform image comparisons run in CI; Linux desktop packaging and app UI are outside this migration. A physical Windows desktop export/UI check is still outstanding.

The app integration tests render real JPEG, PNG, and WebP outputs from Unicode paths, decode each output again, and verify metadata corrections and privacy filtering. The Tauri job test also processes a 100-photo batch, confirms one failed item does not stop the other 99, retries that failed ID, and re-decodes all generated files. Cross-platform core tests run on macOS, Windows, and Linux, while Tauri app tests run on macOS, Windows, and through the existing Linux validation job. Windows physical-device UI/export verification remains a separate manual check.
