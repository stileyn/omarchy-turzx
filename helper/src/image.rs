// SPDX-License-Identifier: GPL-3.0-only

//! RGB frame storage, PNG I/O and rectangle operations for previews.

use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::Error;

/// An opaque RGB colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };
    pub const WHITE: Self = Self {
        r: 255,
        g: 255,
        b: 255,
    };

    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// An axis-aligned rectangle with an exclusive right and bottom edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    #[must_use]
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub const fn right(self) -> i32 {
        self.x + self.width
    }

    #[must_use]
    pub const fn bottom(self) -> i32 {
        self.y + self.height
    }

    #[must_use]
    pub const fn expanded(self, margin: i32) -> Self {
        Self::new(
            self.x - margin,
            self.y - margin,
            self.width + 2 * margin,
            self.height + 2 * margin,
        )
    }

    #[must_use]
    pub const fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    #[must_use]
    pub const fn from_corners(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self::new(left, top, right - left, bottom - top)
    }

    #[must_use]
    pub fn clipped(self, width: i32, height: i32) -> Self {
        Self::from_corners(
            self.x.max(0),
            self.y.max(0),
            self.right().min(width),
            self.bottom().min(height),
        )
    }

    #[must_use]
    pub fn united(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self::from_corners(
            self.x.min(other.x),
            self.y.min(other.y),
            self.right().max(other.right()),
            self.bottom().max(other.bottom()),
        )
    }
}

/// A packed RGB frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl RgbImage {
    /// Creates a frame filled with one colour.
    ///
    /// # Errors
    ///
    /// Returns an error for zero, oversized or overflowing dimensions.
    pub fn new(width: u32, height: u32, fill: Rgb) -> Result<Self, Error> {
        if width == 0 || height == 0 {
            return Err(Error::new("frame dimensions must be positive"));
        }
        let length = usize::try_from(width)
            .ok()
            .and_then(|width| width.checked_mul(usize::try_from(height).ok()?))
            .and_then(|pixels| pixels.checked_mul(3))
            .ok_or_else(|| Error::new("frame dimensions are too large"))?;
        let mut pixels = vec![0; length];
        for pixel in pixels.as_chunks_mut::<3>().0 {
            *pixel = [fill.r, fill.g, fill.b];
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    #[must_use]
    pub fn pixel(&self, x: i32, y: i32) -> Option<Rgb> {
        let index = self.index(x, y)?;
        let pixel = self.pixels.get(index..index + 3)?;
        let [red, green, blue] = pixel else {
            return None;
        };
        Some(Rgb::new(*red, *green, *blue))
    }

    pub fn set_pixel(&mut self, x: i32, y: i32, color: Rgb) {
        let Some(index) = self.index(x, y) else {
            return;
        };
        let Some(pixel) = self.pixels.get_mut(index..index + 3) else {
            return;
        };
        let [red, green, blue] = pixel else {
            return;
        };
        *red = color.r;
        *green = color.g;
        *blue = color.b;
    }

    pub fn blend_pixel(&mut self, x: i32, y: i32, color: Rgb, coverage: u8) {
        let Some(index) = self.index(x, y) else {
            return;
        };
        let Some(pixel) = self.pixels.get_mut(index..index + 3) else {
            return;
        };
        let coverage = u16::from(coverage);
        let inverse = 255 - coverage;
        for (channel, color_value) in pixel.iter_mut().zip([color.r, color.g, color.b]) {
            *channel = u8::try_from(
                (u16::from(color_value) * coverage + u16::from(*channel) * inverse) / 255,
            )
            .unwrap_or(0);
        }
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Rgb) {
        let clipped = rect.clipped(
            i32::try_from(self.width).unwrap_or(i32::MAX),
            i32::try_from(self.height).unwrap_or(i32::MAX),
        );
        if clipped.is_empty() {
            return;
        }
        let width = usize::try_from(self.width).unwrap_or(0);
        let Some(rows) = usize::try_from(clipped.height).ok() else {
            return;
        };
        let Some(line_bytes) = usize::try_from(clipped.width)
            .ok()
            .and_then(|value| value.checked_mul(3))
        else {
            return;
        };
        for row in 0..rows {
            let Some(y) = usize::try_from(clipped.y)
                .ok()
                .and_then(|value| value.checked_add(row))
            else {
                continue;
            };
            let Some(start) = clipped
                .x
                .try_into()
                .ok()
                .and_then(|x: usize| y.checked_mul(width)?.checked_add(x)?.checked_mul(3))
            else {
                continue;
            };
            let Some(end) = start.checked_add(line_bytes) else {
                continue;
            };
            let Some(slice) = self.pixels.get_mut(start..end) else {
                continue;
            };
            for pixel in slice.as_chunks_mut::<3>().0 {
                *pixel = [color.r, color.g, color.b];
            }
        }
    }

    pub fn blit(&mut self, source: &Self, x: i32, y: i32) {
        let start_x = 0_i32.max(-x);
        let start_y = 0_i32.max(-y);
        let end_x = i32::try_from(source.width)
            .unwrap_or(i32::MAX)
            .min(i32::try_from(self.width).unwrap_or(i32::MAX) - x);
        let end_y = i32::try_from(source.height)
            .unwrap_or(i32::MAX)
            .min(i32::try_from(self.height).unwrap_or(i32::MAX) - y);
        if start_x >= end_x || start_y >= end_y {
            return;
        }
        let Ok(width) = usize::try_from(end_x - start_x) else {
            return;
        };
        let Some(line_bytes) = width.checked_mul(3) else {
            return;
        };
        let source_width = usize::try_from(source.width).unwrap_or(0);
        let destination_width = usize::try_from(self.width).unwrap_or(0);
        for row in start_y..end_y {
            let Ok(source_row) = usize::try_from(row) else {
                continue;
            };
            let Ok(source_x) = usize::try_from(start_x) else {
                continue;
            };
            let Some(source_start) = source_row
                .checked_mul(source_width)
                .and_then(|value| value.checked_add(source_x))
                .and_then(|value| value.checked_mul(3))
            else {
                continue;
            };
            let Some(source_end) = source_start.checked_add(line_bytes) else {
                continue;
            };
            let Some(source_slice) = source.pixels.get(source_start..source_end) else {
                continue;
            };
            let Ok(destination_y) = usize::try_from(y + row) else {
                continue;
            };
            let Ok(destination_x) = usize::try_from(x + start_x) else {
                continue;
            };
            let Some(destination_start) = destination_y
                .checked_mul(destination_width)
                .and_then(|value| value.checked_add(destination_x))
                .and_then(|value| value.checked_mul(3))
            else {
                continue;
            };
            let Some(destination_end) = destination_start.checked_add(line_bytes) else {
                continue;
            };
            let Some(destination_slice) = self.pixels.get_mut(destination_start..destination_end)
            else {
                continue;
            };
            destination_slice.copy_from_slice(source_slice);
        }
    }

    /// Crops a rectangle, clamping it to the frame.
    ///
    /// # Errors
    ///
    /// Returns an error for non-positive or unrepresentable dimensions.
    pub fn crop(&self, x: i32, y: i32, width: i32, height: i32) -> Result<Self, Error> {
        if width <= 0 || height <= 0 {
            return Err(Error::new("crop dimensions must be positive"));
        }
        let source_width =
            i32::try_from(self.width).map_err(|_| Error::new("frame width is out of range"))?;
        let source_height =
            i32::try_from(self.height).map_err(|_| Error::new("frame height is out of range"))?;
        let x = x.clamp(0, source_width - 1);
        let y = y.clamp(0, source_height - 1);
        let width = width.min(source_width - x);
        let height = height.min(source_height - y);
        let mut output = Self::new(
            u32::try_from(width).map_err(|_| Error::new("crop width is out of range"))?,
            u32::try_from(height).map_err(|_| Error::new("crop height is out of range"))?,
            Rgb::BLACK,
        )?;
        output.blit(self, -x, -y);
        Ok(output)
    }

    /// Rotates the frame clockwise by 0, 90, 180 or 270 degrees.
    ///
    /// # Errors
    ///
    /// Returns an error for any other angle or unrepresentable dimensions.
    pub fn rotate(&self, degrees: i32) -> Result<Self, Error> {
        let normalized = degrees.rem_euclid(360);
        if normalized == 0 {
            return Ok(self.clone());
        }
        if normalized != 90 && normalized != 180 && normalized != 270 {
            return Err(Error::new("rotation supports 0, 90, 180 and 270 degrees"));
        }
        let swap = normalized == 90 || normalized == 270;
        let width = if swap { self.height } else { self.width };
        let height = if swap { self.width } else { self.height };
        let mut output = Self::new(width, height, Rgb::BLACK)?;
        let source_width = i32::try_from(self.width).unwrap_or(0);
        let source_height = i32::try_from(self.height).unwrap_or(0);
        for row in 0..source_height {
            for column in 0..source_width {
                let Some(pixel) = self.pixel(column, row) else {
                    continue;
                };
                let (next_x, next_y) = match normalized {
                    90 => (source_height - 1 - row, column),
                    180 => (source_width - 1 - column, source_height - 1 - row),
                    270 => (row, source_width - 1 - column),
                    _ => (column, row),
                };
                output.set_pixel(next_x, next_y, pixel);
            }
        }
        Ok(output)
    }

    /// Writes the frame as an RGBA PNG through a temporary file and rename.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be created, encoded or renamed.
    /// A failed write removes its temporary file.
    pub fn save_png(&self, path: &Path) -> Result<(), Error> {
        let Some(file_name) = path.file_name() else {
            return Err(Error::new("PNG output path has no file name"));
        };
        let file_name = file_name.to_string_lossy();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let temporary =
            path.with_file_name(format!(".{file_name}.{}.{nonce}.tmp", std::process::id()));
        let result = self.write_png(&temporary).and_then(|()| {
            fs::rename(&temporary, path)
                .map_err(|error| Error::new(format!("cannot replace PNG: {error}")))
        });
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    fn write_png(&self, path: &Path) -> Result<(), Error> {
        let file = File::create(path)
            .map_err(|error| Error::new(format!("cannot create PNG: {error}")))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|error| Error::new(format!("cannot write PNG header: {error}")))?;
        let mut rgba = Vec::with_capacity(self.pixels.len() / 3 * 4);
        for [red, green, blue] in self.pixels.as_chunks::<3>().0 {
            rgba.extend_from_slice(&[*red, *green, *blue, 255]);
        }
        writer
            .write_image_data(&rgba)
            .map_err(|error| Error::new(format!("cannot write PNG data: {error}")))?;
        writer
            .finish()
            .map_err(|error| Error::new(format!("cannot finish PNG: {error}")))
    }

    /// Loads an 8-bit PNG and drops alpha.
    ///
    /// # Errors
    ///
    /// Returns an error for unreadable, unsupported or truncated PNG files.
    pub fn load_png(path: &Path) -> Result<Self, Error> {
        let file =
            File::open(path).map_err(|error| Error::new(format!("cannot open PNG: {error}")))?;
        let mut decoder = png::Decoder::new(BufReader::new(file));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|error| Error::new(format!("cannot read PNG: {error}")))?;
        let buffer_size = reader
            .output_buffer_size()
            .ok_or_else(|| Error::new("PNG output is too large"))?;
        let mut buffer = vec![0; buffer_size];
        let info = reader
            .next_frame(&mut buffer)
            .map_err(|error| Error::new(format!("cannot decode PNG: {error}")))?;
        let bytes = buffer
            .get(..info.buffer_size())
            .ok_or_else(|| Error::new("PNG buffer is shorter than declared"))?;
        let channels = match info.color_type {
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Indexed => {
                return Err(Error::new("indexed PNG was not expanded"));
            }
        };
        if info.bit_depth != png::BitDepth::Eight {
            return Err(Error::new("only 8-bit PNG images are supported"));
        }
        let expected = usize::try_from(info.width)
            .ok()
            .and_then(|width| width.checked_mul(usize::try_from(info.height).ok()?))
            .and_then(|pixels| pixels.checked_mul(channels))
            .ok_or_else(|| Error::new("PNG dimensions are too large"))?;
        if bytes.len() != expected {
            return Err(Error::new("PNG pixel data has an unexpected size"));
        }
        let mut image = Self::new(info.width, info.height, Rgb::BLACK)?;
        for (index, source) in bytes.chunks_exact(channels).enumerate() {
            let (red, green, blue) = match channels {
                1 | 2 => {
                    let Some(&value) = source.first() else {
                        continue;
                    };
                    (value, value, value)
                }
                3 | 4 => {
                    let [red, green, blue, ..] = source else {
                        continue;
                    };
                    (*red, *green, *blue)
                }
                _ => return Err(Error::new("unsupported PNG channel count")),
            };
            let Ok(index) = u32::try_from(index) else {
                continue;
            };
            let width = image.width;
            let column = index % width;
            let row = index / width;
            image.set_pixel(
                i32::try_from(column).unwrap_or(0),
                i32::try_from(row).unwrap_or(0),
                Rgb::new(red, green, blue),
            );
        }
        Ok(image)
    }

    #[must_use]
    pub fn quantized_rgb565(&self) -> Vec<u16> {
        self.pixels
            .as_chunks::<3>()
            .0
            .iter()
            .map(|[red, green, blue]| {
                (u16::from(red >> 3) << 11) | (u16::from(green >> 2) << 5) | u16::from(blue >> 3)
            })
            .collect()
    }

    /// Quantizes every pixel to RGB565 and expands it back to RGB.
    ///
    /// # Errors
    ///
    /// Returns an error for unrepresentable dimensions.
    pub fn quantize_rgb565(&self) -> Result<Self, Error> {
        let mut image = Self::new(self.width, self.height, Rgb::BLACK)?;
        for (index, [red, green, blue]) in self.pixels.as_chunks::<3>().0.iter().enumerate() {
            let Ok(index) = u32::try_from(index) else {
                continue;
            };
            let column = index % self.width;
            let row = index / self.width;
            image.set_pixel(
                i32::try_from(column).unwrap_or(0),
                i32::try_from(row).unwrap_or(0),
                Rgb::new(red & 0xF8, green & 0xFC, blue & 0xF8),
            );
        }
        Ok(image)
    }

    /// Rebuilds a frame from RGB565 words using the Rev A bit expansion.
    ///
    /// # Errors
    ///
    /// Returns an error when the word count does not match the dimensions.
    pub fn from_rgb565(width: u32, height: u32, values: &[u16]) -> Result<Self, Error> {
        let expected = usize::try_from(width)
            .ok()
            .and_then(|value| value.checked_mul(usize::try_from(height).ok()?))
            .ok_or_else(|| Error::new("frame dimensions are too large"))?;
        if values.len() != expected {
            return Err(Error::new("RGB565 frame has an unexpected size"));
        }
        let mut image = Self::new(width, height, Rgb::BLACK)?;
        for (index, value) in values.iter().enumerate() {
            let Ok(index) = u32::try_from(index) else {
                continue;
            };
            let column = index % width;
            let row = index / width;
            image.set_pixel(
                i32::try_from(column).unwrap_or(0),
                i32::try_from(row).unwrap_or(0),
                Rgb::new(
                    u8::try_from((value >> 11) & 0x1F).unwrap_or(0) * 8,
                    u8::try_from((value >> 5) & 0x3F).unwrap_or(0) * 4,
                    u8::try_from(value & 0x1F).unwrap_or(0) * 8,
                ),
            );
        }
        Ok(image)
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let x = usize::try_from(x).ok()?;
        let y = usize::try_from(y).ok()?;
        let width = usize::try_from(self.width).ok()?;
        let height = usize::try_from(self.height).ok()?;
        if x >= width || y >= height {
            return None;
        }
        y.checked_mul(width)?.checked_add(x)?.checked_mul(3)
    }
}
