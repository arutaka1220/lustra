//! Platform-independent image processing for Lustra.
//!
//! This crate deliberately has no Tauri, GUI toolkit, or operating-system API
//! dependencies. Export orchestration and filesystem permissions stay in the
//! application crate; deterministic image operations live here.

pub mod color;
pub mod decoder;
pub mod encoder;
pub mod geometry;
pub mod pipeline;
pub mod raster;
pub mod typography;
