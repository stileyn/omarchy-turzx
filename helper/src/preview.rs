// SPDX-License-Identifier: GPL-3.0-only

//! Deterministic theme preview, reference comparison and RGB565 round trip.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use freetype::Library;

use crate::catalog::Catalog;
use crate::error::Error;
use crate::fonts::FontIndex;
use crate::image::{Rect, Rgb, RgbImage};
use crate::layout::{
    GraphStyle, MetricReading, Metrics, Preview, RenderItem, RenderTheme, TextStyle,
};
use crate::limits::{MAX_CATALOG_BYTES, SCREEN_HEIGHT, SCREEN_WIDTH};
use crate::omarchy::{self, Palette, Rotation, THEME_ID as OMARCHY_ID};
use crate::resources::{canonical_dir, resolve_dir, resolve_file};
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
        self.differing == 0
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
    render_preview_with_rotation(resources, theme_id, metrics, Rotation::Deg0)
}

/// Renders one catalogue theme with an explicit rotation.
///
/// Portrait catalogue themes support 0° and 180°. Only the built-in Omarchy
/// theme supports landscape rotations.
///
/// # Errors
///
/// Returns an error for an unknown or invalid theme, an unsupported rotation,
/// or a resource or text-rendering failure.
pub fn render_preview_with_rotation(
    resources: &Path,
    theme_id: &str,
    metrics: &Metrics,
    rotation: Rotation,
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
    if entry.is_built_in() {
        return render_omarchy(&resources, rotation, omarchy::original_palette(), metrics);
    }
    if rotation.is_landscape() {
        return Err(Error::new(format!(
            "theme {theme_id} does not support 90 or 270 degree rotation"
        )));
    }
    let themes = canonical_dir(&resources.join("themes"), "themes")?;
    let theme_dir = resolve_dir(&themes, Path::new(entry.directory()))?;
    let fonts_root = canonical_dir(&resources.join("fonts"), "fonts")?;
    let theme = load_render_theme(&theme_dir, &fonts_root)?;
    let (mut image, mut text_boxes) = render_theme(&theme, metrics)?;
    if rotation.turns_around() {
        image = image.rotate(180)?;
        text_boxes = text_boxes
            .into_iter()
            .map(|rect| omarchy::rotate_rect_180(rect, image.width(), image.height()))
            .collect();
    }
    Ok(Preview {
        theme: theme_id.to_owned(),
        image,
        text_boxes,
    })
}

/// Renders the built-in Omarchy theme with an explicit rotation and palette.
///
/// # Errors
///
/// Returns an error when the packaged font cannot be loaded or rendering fails.
pub fn render_omarchy(
    resources: &Path,
    rotation: Rotation,
    palette: Palette,
    metrics: &Metrics,
) -> Result<Preview, Error> {
    let resources = canonical_dir(resources, "resources")?;
    let fonts_root = canonical_dir(&resources.join("fonts"), "fonts")?;
    let fonts_path = resolve_file(&resources, Path::new("fonts.yaml"), MAX_CATALOG_BYTES)?;
    let fonts = FontIndex::load(&fonts_path.0, &fonts_root)?;
    let font = fonts.get("RobotoMono-Regular.ttf")?.path.clone();
    let (image, text_boxes) = omarchy::render(metrics, rotation, palette, &font)?;
    Ok(Preview {
        theme: OMARCHY_ID.to_owned(),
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
        if entry.is_built_in() {
            continue;
        }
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
    compare_frames("RGB565", &quantized, &decoded)
}

fn render_theme(theme: &RenderTheme, metrics: &Metrics) -> Result<(RgbImage, Vec<Rect>), Error> {
    let mut frame = RgbImage::new(SCREEN_WIDTH, SCREEN_HEIGHT, Rgb::BLACK)?;
    let mut images = HashMap::new();
    let mut painted_text = Vec::new();
    for image in &theme.images {
        let source = cached_image(&mut images, &image.path)?;
        if source.width() != image.width || source.height() != image.height {
            return Err(Error::new(format!(
                "theme image {} is {}x{}, expected {}x{}",
                image.path.display(),
                source.width(),
                source.height(),
                image.width,
                image.height
            )));
        }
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
        Some(path) => Some(cached_background(images, path)?),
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
    reason = "the result is clamped to the bar width, which is bounded by the screen"
)]
fn bar_pixels(width: i32, value: f64, min_value: f64, max_value: f64) -> i32 {
    if width <= 0 || max_value <= min_value {
        return 0;
    }
    let value = value.clamp(min_value, max_value);
    let fraction = (value - min_value) / (max_value - min_value);
    let pixels = (fraction * f64::from(width)).floor() as i32;
    pixels.clamp(0, width)
}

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
    let filled = bar_pixels(style.width, value, style.min_value, style.max_value);
    if filled > 0 {
        canvas.fill_rect(Rect::new(0, 0, filled, style.height), style.bar_color);
    }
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

fn cached_background<'a>(
    images: &'a mut HashMap<PathBuf, RgbImage>,
    path: &Path,
) -> Result<&'a RgbImage, Error> {
    let image = cached_image(images, path)?;
    if image.width() != SCREEN_WIDTH || image.height() != SCREEN_HEIGHT {
        return Err(Error::new(format!(
            "background {} is {}x{}, expected {}x{}",
            path.display(),
            image.width(),
            image.height(),
            SCREEN_WIDTH,
            SCREEN_HEIGHT
        )));
    }
    Ok(image)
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

/// Compares two frames exactly, pixel by pixel.
///
/// # Errors
///
/// Returns an error when the frames have different dimensions.
pub fn compare_frames(
    label: &str,
    expected: &RgbImage,
    actual: &RgbImage,
) -> Result<Comparison, Error> {
    compare_images(label, expected, actual, &[])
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
            .any(|text_box| text_box.expanded(4).contains(x_i32, y_i32))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Rgb;
    use crate::layout::{RenderImage, RenderText};

    #[test]
    fn bar_pixels_hits_the_edges() {
        assert_eq!(bar_pixels(100, 0.0, 0.0, 100.0), 0);
        assert_eq!(bar_pixels(100, 9.0, 0.0, 100.0), 9);
        assert_eq!(bar_pixels(100, 50.0, 0.0, 100.0), 50);
        assert_eq!(bar_pixels(100, 100.0, 0.0, 100.0), 100);
        assert_eq!(bar_pixels(100, -1.0, 0.0, 100.0), 0);
        assert_eq!(bar_pixels(100, 101.0, 0.0, 100.0), 100);
    }

    #[test]
    fn unavailable_values_render_dashes_and_empty_bars() -> Result<(), Error> {
        let reading = MetricReading {
            available: false,
            value: 50.0,
            text: "50".to_owned(),
            unit: "%".to_owned(),
        };
        assert_eq!(format_reading(&reading, true, 3), " --");
        let style = GraphStyle {
            x: 0,
            y: 0,
            width: 10,
            height: 5,
            min_value: 0.0,
            max_value: 100.0,
            bar_color: Rgb::WHITE,
            outline: false,
            background_color: Rgb::BLACK,
            background_image: None,
        };
        let mut frame = RgbImage::new(10, 5, Rgb::BLACK)?;
        let mut images = HashMap::new();
        draw_graph(&mut frame, &style, &reading, &mut images)?;
        assert!(
            frame
                .pixels()
                .as_chunks::<3>()
                .0
                .iter()
                .all(|pixel| pixel == &[0, 0, 0])
        );
        Ok(())
    }

    #[test]
    fn rejects_a_static_image_with_wrong_dimensions() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let theme = RenderTheme {
            images: vec![RenderImage {
                path: root.join("tests/fixtures/tiny.png"),
                x: 0,
                y: 0,
                width: SCREEN_WIDTH,
                height: SCREEN_HEIGHT,
            }],
            texts: Vec::new(),
            items: Vec::new(),
        };
        assert!(render_theme(&theme, &Metrics::demo()).is_err());
    }

    #[test]
    fn rejects_a_text_background_with_wrong_dimensions() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let theme = RenderTheme {
            images: Vec::new(),
            texts: vec![RenderText {
                text: "x".to_owned(),
                style: TextStyle {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                    font: root.join("resources/fonts/RobotoMono-Regular.ttf"),
                    font_size: 10,
                    color: Rgb::WHITE,
                    background_color: Rgb::BLACK,
                    background_image: Some(root.join("tests/fixtures/tiny.png")),
                    anchor: "lt".to_owned(),
                },
            }],
            items: Vec::new(),
        };
        assert!(render_theme(&theme, &Metrics::demo()).is_err());
    }
}
