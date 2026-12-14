// SPDX-License-Identifier: GPL-3.0-only

//! `FreeType` text measurement and drawing for the preview frame.

use std::path::Path;

use freetype::face::LoadFlag;
use freetype::{Face, Library};

use crate::error::Error;
use crate::image::{Rect, Rgb, RgbImage};
use crate::layout::TextStyle;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TextMetrics {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextDraw {
    pub painted: Option<Rect>,
    pub current: Rect,
}

pub fn draw_text(
    library: &Library,
    surface: &mut RgbImage,
    text: &str,
    style: &TextStyle,
    background: Option<&RgbImage>,
    previous: Option<Rect>,
) -> Result<TextDraw, Error> {
    let face = load_face(library, &style.font, style.font_size)?;
    let ink = ink_box(&face, text);
    let advance = measure(&face, text).right;
    if ink.right <= ink.left && ink.bottom <= ink.top {
        return Ok(TextDraw {
            painted: None,
            current: Rect::default(),
        });
    }

    let mut anchor = style.anchor.chars();
    let horizontal = anchor.next().unwrap_or('l');
    let vertical = anchor.next().unwrap_or('a');
    let boxed = style.width > 0 && style.height > 0;
    let ascent = ascent(&face);
    let descent = descent(&face);

    let (pen_x, baseline, current) = if boxed {
        let left = style.x;
        let top = style.y;
        let right = style.x + style.width;
        let bottom = style.y + style.height;
        let anchor_x = match horizontal {
            'm' => left + style.width / 2,
            'r' => right,
            _ => left,
        };
        let anchor_y = match vertical {
            'm' => top + style.height / 2,
            'b' | 'd' => bottom,
            _ => top,
        };
        let pen_x = match horizontal {
            'm' => anchor_x - advance / 2,
            'r' => anchor_x - advance,
            _ => anchor_x,
        };
        let baseline = match vertical {
            't' => anchor_y - ink.top,
            'a' => anchor_y + ascent,
            'm' => anchor_y + (ascent - descent) / 2,
            's' => anchor_y,
            _ => anchor_y - descent,
        };
        (
            pen_x,
            baseline,
            Rect::from_corners(left, top, right, bottom),
        )
    } else {
        let pen_x = match horizontal {
            'm' => style.x - advance / 2,
            'r' => style.x - advance,
            _ => style.x,
        };
        let baseline = match vertical {
            't' => style.y - ink.top,
            'a' => style.y + ascent,
            'm' => style.y + (ascent - descent) / 2,
            's' => style.y,
            _ => style.y - descent,
        };
        let current = Rect::from_corners(
            pen_x + ink.left,
            baseline + ink.top,
            pen_x + ink.right,
            baseline + ink.bottom,
        );
        (pen_x, baseline, current)
    };

    let merged = previous.map_or(current, |previous| previous.united(current));
    let clipped = merged.clipped(
        i32::try_from(surface.width()).unwrap_or(i32::MAX),
        i32::try_from(surface.height()).unwrap_or(i32::MAX),
    );
    if clipped.is_empty() {
        return Ok(TextDraw {
            painted: None,
            current,
        });
    }

    let mut canvas = match background {
        Some(background) => background.crop(clipped.x, clipped.y, clipped.width, clipped.height)?,
        None => RgbImage::new(
            u32::try_from(clipped.width).unwrap_or(0),
            u32::try_from(clipped.height).unwrap_or(0),
            style.background_color,
        )?,
    };
    draw_at_baseline(
        &face,
        &mut canvas,
        pen_x - clipped.x,
        baseline - clipped.y,
        text,
        style.color,
    );
    surface.blit(&canvas, clipped.x, clipped.y);
    Ok(TextDraw {
        painted: Some(clipped),
        current,
    })
}

fn load_face(library: &Library, path: &Path, size: u32) -> Result<Face, Error> {
    let face = library
        .new_face(path, 0)
        .map_err(|error| Error::new(format!("FreeType: cannot load font: {error}")))?;
    face.set_pixel_sizes(0, size)
        .map_err(|error| Error::new(format!("FreeType: cannot set font size: {error}")))?;
    Ok(face)
}

fn measure(face: &Face, text: &str) -> TextMetrics {
    let mut pen = 0_i32;
    let mut top = i32::MAX;
    let mut bottom = i32::MIN;
    for character in text.chars() {
        if face
            .load_char(character as usize, LoadFlag::RENDER)
            .is_err()
        {
            continue;
        }
        let glyph = face.glyph();
        let bitmap = glyph.bitmap();
        let glyph_top = -glyph.bitmap_top();
        let glyph_bottom = glyph_top + bitmap.rows();
        top = top.min(glyph_top);
        bottom = bottom.max(glyph_bottom);
        pen += i32::try_from(glyph.advance().x >> 6).unwrap_or(0);
    }
    if top == i32::MAX {
        return TextMetrics::default();
    }
    let ascent = ascent(face);
    TextMetrics {
        left: 0,
        right: pen,
        top: ascent + top,
        bottom: ascent + bottom,
    }
}

fn ink_box(face: &Face, text: &str) -> TextMetrics {
    let mut pen = 0_i32;
    let mut left = i32::MAX;
    let mut top = i32::MAX;
    let mut right = i32::MIN;
    let mut bottom = i32::MIN;
    for character in text.chars() {
        if face
            .load_char(character as usize, LoadFlag::RENDER)
            .is_err()
        {
            continue;
        }
        let glyph = face.glyph();
        let bitmap = glyph.bitmap();
        let glyph_left = pen + glyph.bitmap_left();
        let glyph_top = -glyph.bitmap_top();
        left = left.min(glyph_left);
        right = right.max(glyph_left + bitmap.width());
        top = top.min(glyph_top);
        bottom = bottom.max(glyph_top + bitmap.rows());
        pen += i32::try_from(glyph.advance().x >> 6).unwrap_or(0);
    }
    if left == i32::MAX {
        return TextMetrics::default();
    }
    TextMetrics {
        left: left.min(0),
        right: right.max(pen),
        top,
        bottom,
    }
}

fn draw_at_baseline(
    face: &Face,
    canvas: &mut RgbImage,
    x: i32,
    baseline: i32,
    text: &str,
    color: Rgb,
) {
    let mut pen = x;
    for character in text.chars() {
        if face
            .load_char(character as usize, LoadFlag::RENDER)
            .is_err()
        {
            continue;
        }
        let glyph = face.glyph();
        let bitmap = glyph.bitmap();
        let glyph_x = pen + glyph.bitmap_left();
        let glyph_y = baseline - glyph.bitmap_top();
        let Some(pitch) = usize::try_from(bitmap.pitch()).ok() else {
            pen += i32::try_from(glyph.advance().x >> 6).unwrap_or(0);
            continue;
        };
        let buffer = bitmap.buffer();
        for row in 0..bitmap.rows() {
            for column in 0..bitmap.width() {
                let Some(index) = usize::try_from(row)
                    .ok()
                    .and_then(|row| row.checked_mul(pitch))
                    .and_then(|row| row.checked_add(usize::try_from(column).ok()?))
                else {
                    continue;
                };
                let Some(&coverage) = buffer.get(index) else {
                    continue;
                };
                if coverage == 0 {
                    continue;
                }
                canvas.blend_pixel(glyph_x + column, glyph_y + row, color, coverage);
            }
        }
        pen += i32::try_from(glyph.advance().x >> 6).unwrap_or(0);
    }
}

fn ascent(face: &Face) -> i32 {
    let Some(metrics) = face.size_metrics() else {
        return 0;
    };
    i32::try_from(metrics.ascender >> 6).unwrap_or(0)
}

fn descent(face: &Face) -> i32 {
    let Some(metrics) = face.size_metrics() else {
        return 0;
    };
    i32::try_from(-(metrics.descender >> 6)).unwrap_or(0)
}
