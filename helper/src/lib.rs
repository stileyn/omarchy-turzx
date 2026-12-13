// SPDX-License-Identifier: GPL-3.0-only

//! Local theme catalogue for Omarchy TURZX.
//!
//! The catalogue milestone reads a closed manifest, validates the supported
//! theme subset and reports one result per theme. It does not render a frame or
//! touch a display, sensors or the network.

pub mod catalog;
pub mod error;
mod fonts;
mod limits;
mod resources;
mod theme;

pub use catalog::{Catalog, CatalogEntry};
pub use error::Error;
pub use theme::ThemeSummary;
