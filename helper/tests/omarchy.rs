// SPDX-License-Identifier: GPL-3.0-only

use std::path::{Path, PathBuf};

use omarchy_turzx::omarchy::{
    CONTRAST_THRESHOLD, Rotation, contrast_ratio, manual_palette, original_palette, parse_hex,
    system_palette,
};
use omarchy_turzx::preview::render_omarchy;
use omarchy_turzx::{Metrics, verify_rgb565};

fn resources() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("resources")
}

#[test]
fn rotations_have_expected_dimensions_and_stay_inside_the_frame()
-> Result<(), Box<dyn std::error::Error>> {
    for rotation in [
        Rotation::Deg0,
        Rotation::Deg90,
        Rotation::Deg180,
        Rotation::Deg270,
    ] {
        let preview = render_omarchy(&resources(), rotation, original_palette(), &Metrics::demo())?;
        let (width, height) = rotation.dimensions();
        assert_eq!(preview.image.width(), width, "{rotation:?}");
        assert_eq!(preview.image.height(), height, "{rotation:?}");
        for text_box in &preview.text_boxes {
            assert!(text_box.x >= 0, "{rotation:?}: {text_box:?}");
            assert!(text_box.y >= 0, "{rotation:?}: {text_box:?}");
            assert!(text_box.right() <= i32::try_from(width)?, "{rotation:?}");
            assert!(text_box.bottom() <= i32::try_from(height)?, "{rotation:?}");
        }
    }
    Ok(())
}

#[test]
fn every_omarchy_rotation_survives_rgb565() -> Result<(), Box<dyn std::error::Error>> {
    for rotation in [
        Rotation::Deg0,
        Rotation::Deg90,
        Rotation::Deg180,
        Rotation::Deg270,
    ] {
        let preview = render_omarchy(&resources(), rotation, original_palette(), &Metrics::demo())?;
        let comparison = verify_rgb565(&preview.image)?;
        assert!(comparison.is_match(), "{rotation:?}: {comparison:?}");
    }
    Ok(())
}

#[test]
fn original_palette_meets_the_contrast_threshold() {
    let palette = original_palette();
    assert!(contrast_ratio(palette.background, palette.text) >= CONTRAST_THRESHOLD);
}

#[test]
fn manual_palette_validates_hex_and_contrast() -> Result<(), Box<dyn std::error::Error>> {
    assert!(parse_hex("#12345").is_err());
    assert!(parse_hex("123456").is_err());
    assert!(parse_hex("#GGGGGG").is_err());
    assert!(manual_palette("#000000", "#767676", "#FF0000").is_err());
    let palette = manual_palette("#000000", "#FFFFFF", "#FF0000")?;
    assert_eq!(palette.text, omarchy_turzx::image::Rgb::WHITE);
    Ok(())
}

#[test]
fn system_palette_falls_back_to_the_readable_text_colour() {
    let light = system_palette(
        omarchy_turzx::image::Rgb::WHITE,
        omarchy_turzx::image::Rgb::new(238, 238, 238),
        omarchy_turzx::image::Rgb::new(0, 120, 255),
    );
    assert_eq!(light.text, omarchy_turzx::image::Rgb::BLACK);
    let dark = system_palette(
        omarchy_turzx::image::Rgb::BLACK,
        omarchy_turzx::image::Rgb::new(17, 17, 17),
        omarchy_turzx::image::Rgb::new(0, 120, 255),
    );
    assert_eq!(dark.text, omarchy_turzx::image::Rgb::WHITE);
    let valid_light = system_palette(
        omarchy_turzx::image::Rgb::WHITE,
        omarchy_turzx::image::Rgb::BLACK,
        omarchy_turzx::image::Rgb::new(0, 120, 255),
    );
    assert_eq!(valid_light.text, omarchy_turzx::image::Rgb::BLACK);
    let valid_dark = system_palette(
        omarchy_turzx::image::Rgb::BLACK,
        omarchy_turzx::image::Rgb::WHITE,
        omarchy_turzx::image::Rgb::new(0, 120, 255),
    );
    assert_eq!(valid_dark.text, omarchy_turzx::image::Rgb::WHITE);
}

#[test]
fn palettes_change_the_generated_frame() -> Result<(), Box<dyn std::error::Error>> {
    let base = render_omarchy(
        &resources(),
        Rotation::Deg0,
        original_palette(),
        &Metrics::demo(),
    )?;
    let changed = render_omarchy(
        &resources(),
        Rotation::Deg0,
        manual_palette("#000000", "#FFFFFF", "#FF0000")?,
        &Metrics::demo(),
    )?;
    assert_ne!(base.image, changed.image);
    Ok(())
}

#[test]
fn missing_gpu_renders_without_a_gpu_value() -> Result<(), Box<dyn std::error::Error>> {
    let mut metrics = Metrics::demo();
    metrics.gpu_available = false;
    let preview = render_omarchy(&resources(), Rotation::Deg0, original_palette(), &metrics)?;
    let base = render_omarchy(
        &resources(),
        Rotation::Deg0,
        original_palette(),
        &Metrics::demo(),
    )?;
    assert_ne!(preview.image, base.image);
    Ok(())
}
