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
fn temperature_and_source_each_change_the_builtin_frame() -> Result<(), Box<dyn std::error::Error>>
{
    let metrics = Metrics::demo();
    let base = render_omarchy(&resources(), Rotation::Deg90, original_palette(), &metrics)?;
    let mut missing_cpu = metrics.clone();
    missing_cpu.cpu_temperature_c = None;
    let missing_cpu = render_omarchy(
        &resources(),
        Rotation::Deg90,
        original_palette(),
        &missing_cpu,
    )?;
    assert!(
        base.image != missing_cpu.image,
        "CPU temperature was not drawn"
    );
    let mut gpu_unavailable = metrics.clone();
    gpu_unavailable.gpu_temperature_c = None;
    let gpu_unavailable = render_omarchy(
        &resources(),
        Rotation::Deg90,
        original_palette(),
        &gpu_unavailable,
    )?;
    assert!(
        base.image != gpu_unavailable.image,
        "GPU temperature was not drawn"
    );
    for source in ["AMD", "unknown"] {
        let mut selected = metrics.clone();
        selected.gpu_source = Some(source.to_owned());
        let selected =
            render_omarchy(&resources(), Rotation::Deg90, original_palette(), &selected)?;
        assert!(base.image != selected.image, "GPU source was not drawn");
    }
    Ok(())
}

#[test]
fn degree_glyph_and_extreme_values_fit_without_overlapping_text()
-> Result<(), Box<dyn std::error::Error>> {
    let library = freetype::Library::init()?;
    let face = library.new_face(resources().join("fonts/RobotoMono-Regular.ttf"), 0)?;
    assert!(face.get_char_index('°' as usize).is_some());
    for rotation in [
        Rotation::Deg0,
        Rotation::Deg90,
        Rotation::Deg180,
        Rotation::Deg270,
    ] {
        for value in [Some(100.0), None] {
            let mut metrics = Metrics::demo();
            metrics.cpu_percent = value;
            metrics.gpu_percent = value;
            metrics.memory_percent = value;
            metrics.disk_percent = value;
            metrics.cpu_temperature_c = value;
            metrics.gpu_temperature_c = value;
            metrics.gpu_source = Some("NVIDIA".to_owned());
            let preview = render_omarchy(&resources(), rotation, original_palette(), &metrics)?;
            for (index, rect) in preview.text_boxes.iter().enumerate() {
                assert!(rect.x >= 0 && rect.y >= 0);
                assert!(rect.right() <= i32::try_from(preview.image.width())?);
                assert!(rect.bottom() <= i32::try_from(preview.image.height())?);
                for other in preview.text_boxes.iter().skip(index + 1) {
                    assert!(
                        rect.right() <= other.x
                            || other.right() <= rect.x
                            || rect.bottom() <= other.y
                            || other.bottom() <= rect.y,
                        "{rotation:?}: {rect:?} overlaps {other:?}"
                    );
                }
            }
        }
    }
    Ok(())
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
            "76ac986bdba384f3f2d527551af6f50fa83efecf03a92606a3a06140b3a62d94",
        ),
        (
            "90",
            Rotation::Deg90,
            "a539ecd67024ef1cf9487455839ffa4dea0608cc6733d27db360fbd00e55cd36",
        ),
        (
            "180",
            Rotation::Deg180,
            "e5dd239b7abd0d552a7c1f15fd8e7d073379ddc0d80272d165b4160ed1e6b243",
        ),
        (
            "270",
            Rotation::Deg270,
            "bb1fc9626633c90db010e9a19982b67f002786b1c50ffaf43c7dcc30d13cf0b6",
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
    assert_eq!(Rotation::Deg270.render_rotation(), Rotation::Deg90);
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
    metrics.clear_gpu();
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
