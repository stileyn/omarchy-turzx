// SPDX-License-Identifier: GPL-3.0-only

//! Local theme catalogue and deterministic preview for Omarchy TURZX.
//!
//! The helper validates the closed catalogue, renders an RGB preview from a
//! fixed snapshot and verifies the RGB565 frame path. The `push` command
//! detects one TURZX and sends one control frame over its serial port. The
//! library does not start sensors, run a service or use the network.

pub mod catalog;
pub mod damage;
pub mod device;
pub mod error;
mod fonts;
pub mod gpu;
pub mod image;
pub mod latest;
pub mod layout;
mod limits;
pub mod metrics;
pub mod omarchy;
pub mod preview;
mod resources;
mod text;
mod theme;
pub mod transport;

pub use catalog::{Catalog, CatalogEntry};
pub use error::Error;
pub use layout::{Metrics, Preview};
pub use preview::{
    Comparison, compare_frames, decode_rgb565, encode_rgb565, render_preview,
    render_preview_with_rotation, verify_references, verify_rgb565,
};
pub use theme::ThemeSummary;
