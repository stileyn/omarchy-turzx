// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use omarchy_turzx::{
    Metrics, compare_frames, encode_rgb565,
    image::{Rgb, RgbImage},
    layout::Metric,
    omarchy::Rotation,
    render_preview, render_preview_with_rotation, verify_rgb565,
};
use sha2::{Digest, Sha256};

const THEMES: [&str; 3] = ["demo", "classic-blue", "simple-blue"];

fn resources() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("resources")
}

#[test]
fn approved_frames_match_pinned_rgb_hashes() -> Result<(), Box<dyn std::error::Error>> {
    let expected = [
        (
            "demo",
            "e77915c20354b85b705ede382031ce326bcd645d2ea127bc737fe21cdb3d5ff4",
        ),
        (
            "classic-blue",
            "9b15d09eb76d607eb3b94b3a5c5d3985224d3cb8524c171ea8c842c201fabfdc",
        ),
        (
            "simple-blue",
            "243b0d62783c3ed5f95e3245b5e4586a6bda6035b53354690e2554d8793124e5",
        ),
    ];
    for (theme, expected_hash) in expected {
        let preview = render_preview(&resources(), theme, &Metrics::demo())?;
        let digest = Sha256::digest(preview.image.pixels());
        assert_eq!(hex_digest(&digest), expected_hash, "{theme}");
    }
    Ok(())
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut text, "{byte:02x}");
    }
    text
}

#[test]
fn missing_gpu_marks_every_gpu_view_unavailable() -> Result<(), Box<dyn std::error::Error>> {
    let metrics = without_gpu(&Metrics::demo());
    for metric in [
        Metric::GpuPercent,
        Metric::GpuMemoryPercent,
        Metric::GpuMemoryBytes,
        Metric::GpuTemperature,
    ] {
        assert!(!metric.read(&metrics).available, "{metric:?}");
    }
    let base = render_preview(&resources(), "demo", &Metrics::demo())?;
    let missing = render_preview(&resources(), "demo", &metrics)?;
    assert_ne!(base.image, missing.image);
    Ok(())
}

#[test]
fn exact_comparison_detects_one_changed_pixel() -> Result<(), Box<dyn std::error::Error>> {
    let expected = RgbImage::new(2, 2, Rgb::BLACK)?;
    let mut actual = expected.clone();
    actual.set_pixel(1, 0, Rgb::WHITE);
    let comparison = compare_frames("one-pixel", &expected, &actual)?;
    assert_eq!(comparison.differing, 1);
    assert_eq!(comparison.outside_text, 1);
    assert_eq!(comparison.first, Some((1, 0)));
    assert!(!comparison.is_match());
    Ok(())
}

#[test]
fn saves_png_atomically_and_cleans_temporary_files() -> Result<(), Box<dyn std::error::Error>> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let directory = std::env::temp_dir().join(format!(
        "omarchy-turzx-image-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(&directory)?;
    let image = RgbImage::new(2, 2, Rgb::WHITE)?;
    let target = directory.join("preview.png");
    image.save_png(&target)?;
    assert!(target.is_file());
    assert_eq!(RgbImage::load_png(&target)?, image);
    assert_no_temporary_files(&directory)?;

    let blocked = directory.join("blocked");
    fs::create_dir(&blocked)?;
    assert!(image.save_png(&blocked).is_err());
    assert_no_temporary_files(&directory)?;

    fs::remove_dir_all(directory)?;
    Ok(())
}

fn assert_no_temporary_files(directory: &Path) -> Result<(), Box<dyn std::error::Error>> {
    for entry in fs::read_dir(directory)? {
        let name = entry?.file_name();
        assert!(
            !name.to_string_lossy().ends_with(".tmp"),
            "temporary file remained: {}",
            name.to_string_lossy()
        );
    }
    Ok(())
}

#[test]
fn preview_is_reproducible() -> Result<(), Box<dyn std::error::Error>> {
    for theme in THEMES {
        let first = render_preview(&resources(), theme, &Metrics::demo())?;
        let second = render_preview(&resources(), theme, &Metrics::demo())?;
        assert_eq!(first.image, second.image, "{theme} is not deterministic");
        assert_eq!(first.image.width(), 320);
        assert_eq!(first.image.height(), 480);
    }
    Ok(())
}

#[test]
fn rgb565_round_trip_matches_every_pixel() -> Result<(), Box<dyn std::error::Error>> {
    for theme in THEMES {
        let preview = render_preview(&resources(), theme, &Metrics::demo())?;
        let comparison = verify_rgb565(&preview.image)?;
        assert!(
            comparison.is_match(),
            "{theme} RGB565 differs: {} pixels, first {:?}",
            comparison.differing,
            comparison.first
        );
        let bytes = encode_rgb565(&preview.image);
        assert_eq!(bytes.len(), 320 * 480 * 2);
    }
    Ok(())
}

#[test]
fn renders_edge_values_and_missing_gpu() -> Result<(), Box<dyn std::error::Error>> {
    let demo = Metrics::demo();
    let variants = [
        ("zero", with_percentages(&demo, 0.0)),
        ("nine", with_percentages(&demo, 9.0)),
        ("hundred", with_percentages(&demo, 100.0)),
        ("missing-gpu", without_gpu(&demo)),
    ];
    for theme in THEMES {
        let base = render_preview(&resources(), theme, &demo)?;
        for (name, metrics) in &variants {
            let preview = render_preview(&resources(), theme, metrics)?;
            assert_eq!(preview.image.width(), 320, "{theme} {name}");
            assert_eq!(preview.image.height(), 480, "{theme} {name}");
            assert_ne!(preview.image, base.image, "{theme} {name} did not change");
        }
    }
    Ok(())
}

#[test]
fn portrait_themes_rotate_180_and_reject_landscape() -> Result<(), Box<dyn std::error::Error>> {
    let rotated =
        render_preview_with_rotation(&resources(), "demo", &Metrics::demo(), Rotation::Deg180)?;
    assert_eq!(rotated.image.width(), 320);
    assert_eq!(rotated.image.height(), 480);
    for text_box in &rotated.text_boxes {
        assert!(text_box.x >= 0 && text_box.y >= 0);
        assert!(text_box.right() <= 320 && text_box.bottom() <= 480);
    }
    for rotation in [Rotation::Deg90, Rotation::Deg270] {
        assert!(
            render_preview_with_rotation(&resources(), "demo", &Metrics::demo(), rotation).is_err()
        );
    }
    for rotation in [Rotation::Deg90, Rotation::Deg270] {
        let omarchy =
            render_preview_with_rotation(&resources(), "omarchy", &Metrics::demo(), rotation)?;
        assert_eq!(omarchy.image.width(), 480);
        assert_eq!(omarchy.image.height(), 320);
    }
    Ok(())
}

#[test]
fn previews_the_built_in_omarchy_theme() -> Result<(), Box<dyn std::error::Error>> {
    let preview = render_preview(&resources(), "omarchy", &Metrics::demo())?;
    assert_eq!(preview.image.width(), 320);
    assert_eq!(preview.image.height(), 480);
    assert_ne!(preview.text_boxes.len(), 0);
    Ok(())
}

#[test]
fn rejects_an_unknown_theme() {
    match render_preview(&resources(), "missing", &Metrics::demo()) {
        Err(_) => {}
        Ok(_) => panic!("missing theme unexpectedly rendered"),
    }
}

fn with_percentages(base: &Metrics, value: f64) -> Metrics {
    let mut metrics = base.clone();
    metrics.cpu_percent = Some(value);
    metrics.gpu_percent = Some(value);
    metrics.gpu_memory_percent = Some(value);
    metrics.memory_percent = Some(value);
    metrics.disk_percent = Some(value);
    metrics
}

fn without_gpu(base: &Metrics) -> Metrics {
    let mut metrics = base.clone();
    metrics.clear_gpu();
    metrics
}
