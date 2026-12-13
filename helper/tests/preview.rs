// SPDX-License-Identifier: GPL-3.0-only

use std::path::{Path, PathBuf};

use omarchy_turzx::{Metrics, encode_rgb565, render_preview, verify_references, verify_rgb565};

const THEMES: [&str; 3] = ["demo", "classic-blue", "simple-blue"];

fn resources() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("resources")
}

fn references() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference")
}

#[test]
fn renders_every_reference_without_structural_differences() -> Result<(), Box<dyn std::error::Error>>
{
    let comparisons = verify_references(&resources(), &references())?;
    assert_eq!(comparisons.len(), THEMES.len() * 2);
    for comparison in &comparisons {
        assert!(
            comparison.is_match(),
            "{} differs: {} pixels, {} outside text, first {:?}, bounds {:?}",
            comparison.label,
            comparison.differing,
            comparison.outside_text,
            comparison.first,
            comparison.bounds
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
fn rejects_an_unknown_theme() {
    match render_preview(&resources(), "missing", &Metrics::demo()) {
        Err(_) => {}
        Ok(_) => panic!("missing theme unexpectedly rendered"),
    }
}

fn with_percentages(base: &Metrics, value: f64) -> Metrics {
    let mut metrics = base.clone();
    metrics.cpu_percent = value;
    metrics.gpu_percent = value;
    metrics.gpu_memory_percent = value;
    metrics.memory_percent = value;
    metrics.disk_percent = value;
    metrics
}

fn without_gpu(base: &Metrics) -> Metrics {
    let mut metrics = base.clone();
    metrics.gpu_available = false;
    metrics
}
