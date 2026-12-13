// SPDX-License-Identifier: GPL-3.0-only

//! Deterministic theme preview, reference comparison and RGB565 round trip.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use freetype::Library;

use crate::catalog::Catalog;
use crate::error::Error;
use crate::image::{Rect, Rgb, RgbImage};
use crate::layout::{
    GraphStyle, MetricReading, Metrics, Preview, RenderItem, RenderTheme, TextStyle,
};
use crate::limits::{SCREEN_HEIGHT, SCREEN_WIDTH};
use crate::resources::{canonical_dir, resolve_dir};
use crate::text;
use crate::theme::load_render_theme;

/// The result of a pixel comparison.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    pub label: String,
    pub differing: usize,
    pub outside_text: usize,
    pub first: Option<(u32, u32)>,
    pub bounds: Option<Rect>,
}

impl Comparison {
    #[must_use]
    pub const fn is_match(&self) -> bool {
        self.outside_text == 0
    }

    #[must_use]
    pub const fn glyph_differing(&self) -> usize {
        self.differing.saturating_sub(self.outside_text)
    }
}

/// Renders one catalogue theme with the supplied snapshot.
///
/// # Errors
///
/// Returns an error when the catalogue, theme, resources or text rendering
/// cannot be loaded.
pub fn render_preview(
    resources: &Path,
    theme_id: &str,
    metrics: &Metrics,
) -> Result<Preview, Error> {
    let resources = canonical_dir(resources, "resources")?;
    let catalog = Catalog::load(&resources)?;
    let entry = catalog
        .entries()
        .iter()
        .find(|entry| entry.id() == theme_id)
        .ok_or_else(|| Error::new(format!("unknown theme id: {theme_id}")))?;
    if let Err(error) = entry.summary() {
        return Err(error.clone());
    }
    let themes = canonical_dir(&resources.join("themes"), "themes")?;
    let theme_dir = resolve_dir(&themes, Path::new(entry.directory()))?;
    let fonts_root = canonical_dir(&resources.join("fonts"), "fonts")?;
    let theme = load_render_theme(&theme_dir, &fonts_root)?;
    let (image, text_boxes) = render_theme(&theme, metrics)?;
    Ok(Preview {
        theme: theme_id.to_owned(),
        image,
        text_boxes,
    })
}

/// Renders every catalogue theme and compares it with the fixed references.
///
/// # Errors
///
/// Returns an error when a theme, reference PNG or comparison input is invalid.
pub fn verify_references(resources: &Path, references: &Path) -> Result<Vec<Comparison>, Error> {
    let resources = canonical_dir(resources, "resources")?;
    let catalog = Catalog::load(&resources)?;
    let mut comparisons = Vec::new();
    for entry in catalog.entries() {
        if let Err(error) = entry.summary() {
            return Err(error.clone());
        }
        let preview = render_preview(&resources, entry.id(), &Metrics::demo())?;
        let reference_path = references.join(format!("{}.png", entry.id()));
        let reference = RgbImage::load_png(&reference_path)?;
        comparisons.push(compare_images(
            entry.id(),
            &reference,
            &preview.image,
            &preview.text_boxes,
        )?);
        let mut rgb565 = verify_rgb565(&preview.image)?;
        rgb565.label = format!("{} (RGB565)", entry.id());
        comparisons.push(rgb565);
    }
    Ok(comparisons)
}

/// Encodes a frame as little-endian RGB565 pairs.
#[must_use]
pub fn encode_rgb565(image: &RgbImage) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(image.pixels().len() / 3 * 2);
    for value in image.quantized_rgb565() {
        bytes.push(u8::try_from(value & 0xFF).unwrap_or(0));
        bytes.push(u8::try_from(value >> 8).unwrap_or(0));
    }
    bytes
}

/// Decodes little-endian RGB565 pairs without using the encoder.
///
/// # Errors
///
/// Returns an error for an odd byte count or a word count that does not match
/// the requested dimensions.
pub fn decode_rgb565(bytes: &[u8], width: u32, height: u32) -> Result<RgbImage, Error> {
    if !bytes.len().is_multiple_of(2) {
        return Err(Error::new("RGB565 stream has an odd number of bytes"));
    }
    let values: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[low, high]| u16::from_le_bytes([*low, *high]))
        .collect();
    RgbImage::from_rgb565(width, height, &values)
}

/// Quantizes a frame and checks that encode/decode preserves every pixel.
///
/// # Errors
///
/// Returns an error when the frame cannot be recreated from its RGB565 words.
pub fn verify_rgb565(image: &RgbImage) -> Result<Comparison, Error> {
    let encoded = encode_rgb565(image);
    let decoded = decode_rgb565(&encoded, image.width(), image.height())?;
    let quantized = image.quantize_rgb565()?;
    compare_images("RGB565", &quantized, &decoded, &[])
}

fn render_theme(theme: &RenderTheme, metrics: &Metrics) -> Result<(RgbImage, Vec<Rect>), Error> {
    let mut frame = RgbImage::new(SCREEN_WIDTH, SCREEN_HEIGHT, Rgb::BLACK)?;
    let mut images = HashMap::new();
    let mut painted_text = Vec::new();
    for image in &theme.images {
        let source = cached_image(&mut images, &image.path)?;
        frame.blit(source, image.x, image.y);
    }
    let library = Library::init()
        .map_err(|error| Error::new(format!("FreeType: cannot initialize: {error}")))?;
    let mut text_boxes = HashMap::new();
    for text_item in &theme.texts {
        if let Some(rect) = draw_text(
            &library,
            &mut frame,
            &text_item.text,
            &text_item.style,
            &mut images,
            &mut text_boxes,
        )? {
            painted_text.push(rect);
        }
    }
    for item in &theme.items {
        match item {
            RenderItem::Text {
                metric,
                style,
                show_unit,
                min_size,
            } => {
                let reading = metric.read(metrics);
                let value = format_reading(&reading, *show_unit, *min_size);
                if let Some(rect) = draw_text(
                    &library,
                    &mut frame,
                    &value,
                    style,
                    &mut images,
                    &mut text_boxes,
                )? {
                    painted_text.push(rect);
                }
            }
            RenderItem::Graph { metric, style } => {
                let reading = metric.read(metrics);
                draw_graph(&mut frame, style, &reading, &mut images)?;
            }
        }
    }
    Ok((frame, painted_text))
}

fn draw_text(
    library: &Library,
    frame: &mut RgbImage,
    value: &str,
    style: &TextStyle,
    images: &mut HashMap<PathBuf, RgbImage>,
    boxes: &mut HashMap<(i32, i32), Rect>,
) -> Result<Option<Rect>, Error> {
    let previous = boxes.get(&(style.x, style.y)).copied();
    let background = match &style.background_image {
        Some(path) => Some(cached_image(images, path)?),
        None => None,
    };
    let result = text::draw_text(library, frame, value, style, background, previous)?;
    if !result.current.is_empty() {
        boxes.insert((style.x, style.y), result.current);
    }
    Ok(result.painted)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the bar is bounded by the 320-pixel screen and cannot overflow i32"
)]
fn draw_graph(
    frame: &mut RgbImage,
    style: &GraphStyle,
    reading: &MetricReading,
    images: &mut HashMap<PathBuf, RgbImage>,
) -> Result<(), Error> {
    if style.width <= 0 || style.height <= 0 || style.max_value <= style.min_value {
        return Ok(());
    }
    let mut canvas = match &style.background_image {
        Some(path) => {
            cached_image(images, path)?.crop(style.x, style.y, style.width, style.height)?
        }
        None => RgbImage::new(
            u32::try_from(style.width).unwrap_or(0),
            u32::try_from(style.height).unwrap_or(0),
            style.background_color,
        )?,
    };
    let value = if reading.available {
        reading.value
    } else {
        style.min_value
    };
    let value = value.clamp(style.min_value, style.max_value);
    let fraction = (value - style.min_value) / (style.max_value - style.min_value);
    let filled = (fraction * f64::from(style.width)) as i32 - 1;
    let filled = filled.max(0);
    canvas.fill_rect(Rect::new(0, 0, filled + 1, style.height), style.bar_color);
    if style.outline {
        canvas.fill_rect(Rect::new(0, 0, style.width, 1), style.bar_color);
        canvas.fill_rect(
            Rect::new(0, style.height - 1, style.width, 1),
            style.bar_color,
        );
        canvas.fill_rect(Rect::new(0, 0, 1, style.height), style.bar_color);
        canvas.fill_rect(
            Rect::new(style.width - 1, 0, 1, style.height),
            style.bar_color,
        );
    }
    frame.blit(&canvas, style.x, style.y);
    Ok(())
}

fn format_reading(reading: &MetricReading, show_unit: bool, min_size: usize) -> String {
    if !reading.available {
        return pad("--", min_size);
    }
    let mut result = pad(&reading.text, min_size);
    if show_unit {
        result.push_str(&reading.unit);
    }
    result
}

fn pad(value: &str, min_size: usize) -> String {
    let mut result = String::with_capacity(value.len().max(min_size));
    for _ in value.len()..min_size {
        result.push(' ');
    }
    result.push_str(value);
    result
}

fn cached_image<'a>(
    images: &'a mut HashMap<PathBuf, RgbImage>,
    path: &Path,
) -> Result<&'a RgbImage, Error> {
    if !images.contains_key(path) {
        let image = RgbImage::load_png(path)?;
        images.insert(path.to_path_buf(), image);
    }
    images
        .get(path)
        .ok_or_else(|| Error::new("image cache lost a loaded image"))
}

fn compare_images(
    label: &str,
    expected: &RgbImage,
    actual: &RgbImage,
    text_boxes: &[Rect],
) -> Result<Comparison, Error> {
    if expected.width() != actual.width() || expected.height() != actual.height() {
        return Err(Error::new(format!(
            "{label}: image sizes differ: {}x{} and {}x{}",
            expected.width(),
            expected.height(),
            actual.width(),
            actual.height()
        )));
    }
    let mut differing = 0_usize;
    let mut outside_text = 0_usize;
    let mut first = None;
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0_u32;
    let mut max_y = 0_u32;
    for (index, (left, right)) in expected
        .pixels()
        .as_chunks::<3>()
        .0
        .iter()
        .zip(actual.pixels().as_chunks::<3>().0.iter())
        .enumerate()
    {
        if left == right {
            continue;
        }
        differing += 1;
        let Ok(index) = u32::try_from(index) else {
            continue;
        };
        let x = index % expected.width();
        let y = index / expected.width();
        let x_i32 = i32::try_from(x).unwrap_or(0);
        let y_i32 = i32::try_from(y).unwrap_or(0);
        if !text_boxes
            .iter()
            .any(|text_box| text_box.expanded(2).contains(x_i32, y_i32))
        {
            outside_text += 1;
        }
        first.get_or_insert((x, y));
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let bounds = if differing == 0 {
        None
    } else {
        Some(Rect::from_corners(
            i32::try_from(min_x).unwrap_or(0),
            i32::try_from(min_y).unwrap_or(0),
            i32::try_from(max_x).unwrap_or(0) + 1,
            i32::try_from(max_y).unwrap_or(0) + 1,
        ))
    };
    Ok(Comparison {
        label: label.to_owned(),
        differing,
        outside_text,
        first,
        bounds,
    })
}
