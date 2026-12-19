// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::time::Duration;

use crate::error::Error;
use crate::image::{Rect, RgbImage};

const TILE_WIDTH: usize = 16;
const TILE_HEIGHT: usize = 8;

#[derive(Clone, Debug)]
pub struct Damage {
    pub rectangles: Vec<Rect>,
    pub pixels: u64,
    pub full: bool,
}

impl Damage {
    #[doc = include_str!("../docs/damage.md")]
    pub fn between(previous: Option<&RgbImage>, current: &RgbImage) -> Result<Self, Error> {
        let width =
            usize::try_from(current.width()).map_err(|_| Error::new("invalid frame width"))?;
        let height =
            usize::try_from(current.height()).map_err(|_| Error::new("invalid frame height"))?;
        let full = previous.is_none_or(|previous| {
            previous.width() != current.width() || previous.height() != current.height()
        });
        if full {
            return Ok(Self {
                rectangles: vec![Rect::new(
                    0,
                    0,
                    i32::try_from(width).map_err(|_| Error::new("frame too wide"))?,
                    i32::try_from(height).map_err(|_| Error::new("frame too tall"))?,
                )],
                pixels: u64::from(current.width()) * u64::from(current.height()),
                full,
            });
        }
        let older = previous.map_or_default(RgbImage::quantized_rgb565);
        let newer = current.quantized_rgb565();
        let mut rectangles: Vec<Rect> = Vec::new();
        let mut previous_row: HashMap<(usize, usize), usize> = HashMap::new();
        for y in (0..height).step_by(TILE_HEIGHT) {
            let bottom = (y + TILE_HEIGHT).min(height);
            let changed = |x: usize| {
                let right = (x + TILE_WIDTH).min(width);
                (y..bottom).any(|row| {
                    older.get(row * width + x..row * width + right)
                        != newer.get(row * width + x..row * width + right)
                })
            };
            let mut row = HashMap::new();
            let mut x = 0;
            while x < width {
                if !changed(x) {
                    x += TILE_WIDTH;
                    continue;
                }
                let start = x;
                x += TILE_WIDTH;
                while x < width && changed(x) {
                    x += TILE_WIDTH;
                }
                let span = (start, x.min(width) - start);
                if let Some(&index) = previous_row.get(&span) {
                    if let Some(rect) = rectangles.get_mut(index) {
                        rect.height += i32::try_from(bottom - y)
                            .map_err(|_| Error::new("invalid tile height"))?;
                    }
                    row.insert(span, index);
                } else {
                    row.insert(span, rectangles.len());
                    rectangles.push(Rect::new(
                        i32::try_from(start).map_err(|_| Error::new("invalid tile x"))?,
                        i32::try_from(y).map_err(|_| Error::new("invalid tile y"))?,
                        i32::try_from(span.1).map_err(|_| Error::new("invalid tile width"))?,
                        i32::try_from(bottom - y).map_err(|_| Error::new("invalid tile height"))?,
                    ));
                }
            }
            previous_row = row;
        }
        let pixels = rectangles
            .iter()
            .filter_map(|rect| {
                u64::try_from(rect.width)
                    .ok()
                    .zip(u64::try_from(rect.height).ok())
            })
            .map(|(width, height)| width * height)
            .sum();
        Ok(Self {
            rectangles,
            pixels,
            full,
        })
    }
}

#[derive(Default)]
pub struct PixelBudget {
    next: Duration,
}

impl PixelBudget {
    pub const fn reset(&mut self) {
        self.next = Duration::ZERO;
    }

    #[must_use]
    pub const fn wait(&self, now: Duration) -> Duration {
        self.next.saturating_sub(now)
    }

    pub const fn record(&mut self, pixels: u64, now: Duration, full: bool) {
        if !full {
            self.next = now.saturating_add(Duration::from_nanos(
                pixels.saturating_mul(1_000_000_000).div_ceil(40_000),
            ));
        }
    }
}
