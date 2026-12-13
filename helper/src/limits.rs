// SPDX-License-Identifier: GPL-3.0-only

//! Shared limits for the catalogue and theme validator.

pub const SCREEN_WIDTH: u32 = 320;
pub const SCREEN_HEIGHT: u32 = 480;
pub const MAX_CATALOG_BYTES: u64 = 16 * 1024;
pub const MAX_THEME_BYTES: u64 = 64 * 1024;
pub const MAX_IMAGE_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_FONT_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_LICENSE_BYTES: u64 = 1024 * 1024;
pub const MAX_RESOURCE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_THEMES: usize = 64;
pub const MAX_ITEMS: usize = 256;
pub const MAX_ID_BYTES: usize = 64;
pub const MAX_TITLE_BYTES: usize = 128;
pub const MAX_AUTHOR_BYTES: usize = 128;
pub const MAX_TEXT_BYTES: usize = 512;
pub const MAX_PATH_BYTES: usize = 255;
pub const MAX_FONT_SIZE: u32 = 200;
pub const MAX_MIN_SIZE: u32 = 32;
pub const MAX_INTERVAL: u32 = 3600;
pub const MAX_COLOR_CHANNEL: u32 = 255;
pub const DEFAULT_FONT: &str = "RobotoMono-Regular.ttf";
