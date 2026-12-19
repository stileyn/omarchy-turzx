// SPDX-License-Identifier: GPL-3.0-only

//! Built-in Omarchy theme, rotations and palette modes.

use std::path::Path;

use freetype::Library;

use crate::error::Error;
use crate::image::{Rect, Rgb, RgbImage};
use crate::layout::{Metric, MetricReading, Metrics, TextStyle};
use crate::text;
use crate::theme::ThemeSummary;

pub const THEME_ID: &str = "omarchy";
pub const THEME_TITLE: &str = "Omarchy";
pub const CONTRAST_THRESHOLD: f64 = 4.5;

/// A clockwise display rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    #[must_use]
    pub const fn is_landscape(self) -> bool {
        matches!(self, Self::Deg90 | Self::Deg270)
    }

    #[must_use]
    pub const fn turns_around(self) -> bool {
        matches!(self, Self::Deg180 | Self::Deg270)
    }

    /// Parses one of the four supported clockwise angles.
    ///
    /// # Errors
    ///
    /// Returns an error for any other value.
    pub fn parse(value: i32) -> Result<Self, Error> {
        match value {
            0 => Ok(Self::Deg0),
            90 => Ok(Self::Deg90),
            180 => Ok(Self::Deg180),
            270 => Ok(Self::Deg270),
            _ => Err(Error::new("rotation must be 0, 90, 180 or 270 degrees")),
        }
    }

    #[must_use]
    pub const fn degrees(self) -> i32 {
        match self {
            Self::Deg0 => 0,
            Self::Deg90 => 90,
            Self::Deg180 => 180,
            Self::Deg270 => 270,
        }
    }

    #[must_use]
    pub const fn render_rotation(self) -> Self {
        match self {
            Self::Deg180 => Self::Deg0,
            Self::Deg270 => Self::Deg90,
            other => other,
        }
    }

    #[must_use]
    pub const fn dimensions(self) -> (u32, u32) {
        if self.is_landscape() {
            (480, 320)
        } else {
            (320, 480)
        }
    }
}

/// A palette role set for the built-in theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub background: Rgb,
    pub text: Rgb,
    pub accent: Rgb,
}

impl Palette {
    #[must_use]
    pub const fn new(background: Rgb, text: Rgb, accent: Rgb) -> Self {
        Self {
            background,
            text,
            accent,
        }
    }
}

/// Fixed colours of the built-in theme.
#[must_use]
pub const fn original_palette() -> Palette {
    Palette::new(
        Rgb::new(30, 34, 44),
        Rgb::new(236, 240, 248),
        Rgb::new(97, 190, 255),
    )
}

/// Parses `#RRGGBB` and computes its manual palette.
///
/// # Errors
///
/// Returns an error for an invalid colour or a text/background contrast below
/// 4.5:1 after RGB565 quantization.
pub fn manual_palette(background: &str, text: &str, accent: &str) -> Result<Palette, Error> {
    let palette = Palette::new(parse_hex(background)?, parse_hex(text)?, parse_hex(accent)?);
    ensure_contrast(palette)?;
    Ok(palette)
}

/// Builds a system palette, replacing unreadable text with white or black.
#[must_use]
pub fn system_palette(background: Rgb, text: Rgb, accent: Rgb) -> Palette {
    if contrast_ratio(background, text) >= CONTRAST_THRESHOLD {
        return Palette::new(background, text, accent);
    }
    let white = contrast_ratio(background, Rgb::WHITE);
    let black = contrast_ratio(background, Rgb::BLACK);
    let fallback = if white >= black {
        Rgb::WHITE
    } else {
        Rgb::BLACK
    };
    Palette::new(background, fallback, accent)
}

/// Parses a strict `#RRGGBB` colour.
///
/// # Errors
///
/// Returns an error unless the value is exactly a hash and six hexadecimal
/// digits.
pub fn parse_hex(value: &str) -> Result<Rgb, Error> {
    let Some(digits) = value.strip_prefix('#') else {
        return Err(Error::new("colour must use #RRGGBB"));
    };
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::new("colour must use #RRGGBB"));
    }
    let channel = |start: usize| -> Result<u8, Error> {
        let Some(part) = digits.get(start..start + 2) else {
            return Err(Error::new("colour must use #RRGGBB"));
        };
        u8::from_str_radix(part, 16).map_err(|_| Error::new("colour must use #RRGGBB"))
    };
    Ok(Rgb::new(channel(0)?, channel(2)?, channel(4)?))
}

/// Returns the sRGB contrast ratio after RGB565 quantization.
#[must_use]
pub fn contrast_ratio(first: Rgb, second: Rgb) -> f64 {
    let first = luminance(quantize(first));
    let second = luminance(quantize(second));
    let (lighter, darker) = if first >= second {
        (first, second)
    } else {
        (second, first)
    };
    (lighter + 0.05) / (darker + 0.05)
}

fn ensure_contrast(palette: Palette) -> Result<(), Error> {
    if contrast_ratio(palette.background, palette.text) < CONTRAST_THRESHOLD {
        return Err(Error::new(
            "text and background contrast is below 4.5:1 after RGB565 quantization",
        ));
    }
    Ok(())
}

const fn quantize(color: Rgb) -> Rgb {
    Rgb::new(color.r & 0xF8, color.g & 0xFC, color.b & 0xF8)
}

fn luminance(color: Rgb) -> f64 {
    let channel = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.039_28 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    channel(color.r).mul_add(
        0.212_6,
        channel(color.g).mul_add(0.715_2, 0.072_2 * channel(color.b)),
    )
}

/// Renders the built-in theme and returns its text boxes.
///
/// # Errors
///
/// Returns an error when the font cannot be loaded or rendered.
pub fn render(
    metrics: &Metrics,
    rotation: Rotation,
    palette: Palette,
    font: &Path,
) -> Result<(RgbImage, Vec<Rect>), Error> {
    let (width, height) = rotation.dimensions();
    let mut frame = RgbImage::new(width, height, palette.background)?;
    let library = Library::init()
        .map_err(|error| Error::new(format!("FreeType: cannot initialize: {error}")))?;
    let mut boxes = Vec::new();
    let cells = layout_cells(width, height);
    for (index, (label, metric)) in [
        ("CPU", Metric::CpuPercent),
        ("GPU", Metric::GpuPercent),
        ("MEMORY", Metric::MemoryPercent),
        ("DISK", Metric::DiskPercent),
    ]
    .into_iter()
    .enumerate()
    {
        let Some(rect) = cells.get(index).copied() else {
            continue;
        };
        let detail = match metric {
            Metric::CpuPercent => {
                let temperature = Metric::CpuTemperature.read(metrics);
                Some(format!("{}{}", temperature.text, temperature.unit))
            }
            Metric::GpuPercent => {
                let temperature = Metric::GpuTemperature.read(metrics);
                let source = match metrics.gpu_source.as_deref() {
                    Some("AMD") => "AMD",
                    Some("NVIDIA") => "NVIDIA",
                    _ => "--",
                };
                Some(format!(
                    "{source}  {}{}",
                    temperature.text, temperature.unit
                ))
            }
            _ => None,
        };
        draw_cell(
            &mut frame,
            &library,
            font,
            palette,
            rect,
            label,
            &metric.read(metrics),
            detail.as_deref(),
            &mut boxes,
        )?;
    }
    if rotation.turns_around() {
        frame = frame.rotate(180)?;
        boxes = boxes
            .into_iter()
            .map(|rect| rotate_rect_180(rect, width, height))
            .collect();
    }
    Ok((frame, boxes))
}

#[must_use]
pub fn built_in_summary() -> ThemeSummary {
    ThemeSummary {
        author: Some("Omarchy TURZX".to_owned()),
        display_size: "3.5".to_owned(),
        orientation: "portrait/landscape".to_owned(),
        images: 0,
        texts: 4,
        views: 10,
    }
}

fn layout_cells(width: u32, height: u32) -> Vec<Rect> {
    let portrait = height > width;
    let columns = if portrait { 1 } else { 2 };
    let rows = if portrait { 4 } else { 2 };
    let cell_width = i32::try_from(width / columns).unwrap_or(0);
    let cell_height = i32::try_from(height / rows).unwrap_or(0);
    let margin = 12;
    let mut cells = Vec::with_capacity(4);
    for row in 0..rows {
        for column in 0..columns {
            let x = i32::try_from(column).unwrap_or(0) * cell_width + margin;
            let y = i32::try_from(row).unwrap_or(0) * cell_height + margin;
            cells.push(Rect::new(
                x,
                y,
                cell_width - margin * 2,
                cell_height - margin * 2,
            ));
        }
    }
    cells
}

#[expect(
    clippy::too_many_arguments,
    reason = "the cell renderer keeps frame, style and output explicit"
)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the bar is clamped to the cell width and bounded by the screen"
)]
fn draw_cell(
    frame: &mut RgbImage,
    library: &Library,
    font: &Path,
    palette: Palette,
    rect: Rect,
    label: &str,
    reading: &MetricReading,
    detail: Option<&str>,
    boxes: &mut Vec<Rect>,
) -> Result<(), Error> {
    let label_style = TextStyle {
        x: rect.x,
        y: rect.y,
        width: 0,
        height: 0,
        font: font.to_path_buf(),
        font_size: 18,
        color: palette.text,
        background_color: palette.background,
        background_image: None,
        anchor: "lt".to_owned(),
    };
    if let Some(rect) = text::draw_text(library, frame, label, &label_style, None, None)?.painted {
        boxes.push(rect);
    }

    let value = if reading.available {
        format!("{}%", reading.text)
    } else {
        "--".to_owned()
    };
    let value_style = TextStyle {
        x: rect.right() - 8,
        y: rect.y,
        width: 0,
        height: 0,
        font: font.to_path_buf(),
        font_size: 36,
        color: palette.text,
        background_color: palette.background,
        background_image: None,
        anchor: "rt".to_owned(),
    };
    if let Some(rect) = text::draw_text(library, frame, &value, &value_style, None, None)?.painted {
        boxes.push(rect);
    }

    if let Some(detail) = detail {
        let detail_style = TextStyle {
            x: rect.x,
            y: rect.y + 48,
            font_size: 22,
            anchor: "lt".to_owned(),
            ..label_style
        };
        if let Some(rect) =
            text::draw_text(library, frame, detail, &detail_style, None, None)?.painted
        {
            boxes.push(rect);
        }
    }

    let bar_y = rect.y + rect.height - 22;
    let bar_height = 14;
    let fraction = if reading.available {
        (reading.value / 100.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let filled = ((fraction * f64::from(rect.width)).floor()) as i32;
    frame.fill_rect(Rect::new(rect.x, bar_y, filled, bar_height), palette.accent);
    Ok(())
}

pub(crate) fn rotate_rect_180(rect: Rect, width: u32, height: u32) -> Rect {
    let width = i32::try_from(width).unwrap_or(0);
    let height = i32::try_from(height).unwrap_or(0);
    Rect::new(
        width - rect.right(),
        height - rect.bottom(),
        rect.width,
        rect.height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics_with(value: f64) -> Metrics {
        let mut metrics = Metrics::demo();
        metrics.cpu_percent = Some(value);
        metrics.gpu_percent = Some(value);
        metrics.memory_percent = Some(value);
        metrics.disk_percent = Some(value);
        metrics
    }

    fn bar_rect(rotation: Rotation, index: usize) -> Rect {
        let (width, height) = rotation.dimensions();
        let cells = layout_cells(width, height);
        let Some(cell) = cells.get(index) else {
            panic!("missing layout cell");
        };
        Rect::new(cell.x, cell.y + cell.height - 22, cell.width, 14)
    }

    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test values are bounded percentages and cell widths"
    )]
    fn bars_match_0_9_and_100_percent_in_both_orientations()
    -> Result<(), Box<dyn std::error::Error>> {
        let font =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/fonts/RobotoMono-Regular.ttf");
        for rotation in [Rotation::Deg0, Rotation::Deg90] {
            for value in [0.0, 9.0, 100.0] {
                let metrics = metrics_with(value);
                let (frame, _) = render(&metrics, rotation, original_palette(), &font)?;
                for index in 0..4 {
                    let bar = bar_rect(rotation, index);
                    let filled = ((value / 100.0) * f64::from(bar.width)).floor() as i32;
                    if filled == 0 {
                        assert_eq!(
                            frame.pixel(bar.x, bar.y),
                            Some(original_palette().background)
                        );
                    } else {
                        assert_eq!(frame.pixel(bar.x, bar.y), Some(original_palette().accent));
                        assert_eq!(
                            frame.pixel(bar.x + filled - 1, bar.y),
                            Some(original_palette().accent)
                        );
                    }
                    if filled < bar.width {
                        assert_eq!(
                            frame.pixel(bar.x + filled, bar.y),
                            Some(original_palette().background)
                        );
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn missing_gpu_clears_only_the_gpu_bar_in_both_orientations()
    -> Result<(), Box<dyn std::error::Error>> {
        let font =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/fonts/RobotoMono-Regular.ttf");
        let mut metrics = Metrics::demo();
        metrics.clear_gpu();
        for rotation in [Rotation::Deg0, Rotation::Deg90] {
            let (frame, _) = render(&metrics, rotation, original_palette(), &font)?;
            let gpu = bar_rect(rotation, 1);
            for x in gpu.x..gpu.right() {
                assert_eq!(frame.pixel(x, gpu.y), Some(original_palette().background));
            }
            let cpu = bar_rect(rotation, 0);
            assert_eq!(frame.pixel(cpu.x, cpu.y), Some(original_palette().accent));
            let (width, height) = rotation.dimensions();
            let cells = layout_cells(width, height);
            let Some(cell) = cells.get(1) else {
                panic!("missing GPU cell");
            };
            let text_pixels = (cell.x + cell.width / 2..cell.right())
                .filter(|&x| {
                    (cell.y..cell.y + 40)
                        .any(|y| frame.pixel(x, y) == Some(original_palette().text))
                })
                .count();
            assert!(text_pixels > 0, "missing GPU value is not drawn");
        }
        Ok(())
    }
}
