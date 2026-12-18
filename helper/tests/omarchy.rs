// SPDX-License-Identifier: GPL-3.0-only

use std::path::{Path, PathBuf};

use omarchy_turzx::omarchy::{
    CONTRAST_THRESHOLD, Rotation, contrast_ratio, manual_palette, original_palette, parse_hex,
    system_palette,
};
use omarchy_turzx::preview::render_omarchy;
use omarchy_turzx::{Metrics, verify_rgb565};
use sha2::{Digest, Sha256};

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
fn approved_omarchy_frames_have_pinned_rgb_hashes() -> Result<(), Box<dyn std::error::Error>> {
    let expected = [
        (
            "0",
            Rotation::Deg0,
            "cf3aa0b72f2de2d045fbe3e0c6e720cb22943c3f5e0d91809d81d8a7e154b495",
        ),
        (
            "90",
            Rotation::Deg90,
            "820e61ed0ca2d0d1e8f8a6bed8c4fce3ab9fc81c617ee1ba4a45b605eea0348b",
        ),
        (
            "180",
            Rotation::Deg180,
            "9dc6641c6a15463cc7a274f858a5ef815df7fdb53ec33fed68c9ef0fb65dcdaa",
        ),
        (
            "270",
            Rotation::Deg270,
            "a59df2847c7ab8e0dd3703ad1f9b957bdadfef492dddfcae7e5bb485dd5cacee",
        ),
    ];
    for (label, rotation, expected_hash) in expected {
        let preview = render_omarchy(&resources(), rotation, original_palette(), &Metrics::demo())?;
        let digest = Sha256::digest(preview.image.pixels());
        let mut actual = String::with_capacity(64);
        for byte in digest {
            use std::fmt::Write as _;
            write!(&mut actual, "{byte:02x}")?;
        }
        assert_eq!(actual, expected_hash, "{label}");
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
fn opposite_orientation_frames_are_180_degree_turns() -> Result<(), Box<dyn std::error::Error>> {
    let portrait = render_omarchy(
        &resources(),
        Rotation::Deg0,
        original_palette(),
        &Metrics::demo(),
    )?;
    let reverse_portrait = render_omarchy(
        &resources(),
        Rotation::Deg180,
        original_palette(),
        &Metrics::demo(),
    )?;
    assert_eq!(reverse_portrait.image, portrait.image.rotate(180)?);

    let landscape = render_omarchy(
        &resources(),
        Rotation::Deg90,
        original_palette(),
        &Metrics::demo(),
    )?;
    let reverse_landscape = render_omarchy(
        &resources(),
        Rotation::Deg270,
        original_palette(),
        &Metrics::demo(),
    )?;
    assert_eq!(reverse_landscape.image, landscape.image.rotate(180)?);
    Ok(())
}

#[test]
fn mounting_rotation_selects_the_host_layout() {
    assert_eq!(Rotation::Deg0.render_rotation(), Rotation::Deg0);
    assert_eq!(Rotation::Deg90.render_rotation(), Rotation::Deg90);
    assert_eq!(Rotation::Deg180.render_rotation(), Rotation::Deg0);
    assert_eq!(Rotation::Deg270.render_rotation(), Rotation::Deg270);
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

#[test]
fn built_in_theme_checks_the_pinned_font() -> Result<(), Box<dyn std::error::Error>> {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let root =
        std::env::temp_dir().join(format!("omarchy-turzx-font-{}-{nonce}", std::process::id()));
    let resources_dir = root.join("resources");
    fs::create_dir_all(resources_dir.join("fonts"))?;
    fs::copy(
        resources().join("fonts.yaml"),
        resources_dir.join("fonts.yaml"),
    )?;
    copy_fonts(&resources().join("fonts"), &resources_dir.join("fonts"))?;
    let font = resources_dir.join("fonts/RobotoMono-Regular.ttf");
    fs::write(&font, b"not a font")?;
    assert!(
        render_omarchy(
            &resources_dir,
            Rotation::Deg0,
            original_palette(),
            &Metrics::demo()
        )
        .is_err()
    );
    fs::remove_dir_all(root)?;
    Ok(())
}

fn copy_fonts(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let destination = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&destination)?;
            copy_fonts(&entry.path(), &destination)?;
        } else {
            std::fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}
