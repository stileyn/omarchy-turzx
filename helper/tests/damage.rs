// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;
use std::time::Duration;

use omarchy_turzx::Metrics;
use omarchy_turzx::damage::{Damage, PixelBudget};
use omarchy_turzx::image::{Rect, Rgb, RgbImage};
use omarchy_turzx::omarchy::{Rotation, original_palette};
use omarchy_turzx::preview::{decode_rgb565, render_omarchy};
use omarchy_turzx::transport::{RevA, SimulatedLink};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn damage_ignores_rgb_bits_the_panel_cannot_display_and_clears_previous_digits() -> TestResult {
    let mut previous = RgbImage::new(32, 24, Rgb::BLACK)?;
    let mut current = previous.clone();
    current.set_pixel(7, 9, Rgb::new(7, 3, 7));
    assert_eq!(Damage::between(Some(&previous), &current)?.rectangles, []);
    previous.fill_rect(Rect::new(0, 0, 32, 16), Rgb::WHITE);
    current.fill_rect(Rect::new(0, 0, 8, 8), Rgb::WHITE);
    let damage = Damage::between(Some(&previous), &current)?;
    let mut applied = previous.quantize_rgb565()?;
    for rect in &damage.rectangles {
        let source = current
            .crop(rect.x, rect.y, rect.width, rect.height)?
            .quantize_rgb565()?;
        applied.blit(&source, rect.x, rect.y);
    }
    assert_eq!(applied, current.quantize_rgb565()?);
    assert!(damage.pixels <= 32 * 16);
    assert_eq!(
        Damage::between(None, &current)?.rectangles,
        [Rect::new(0, 0, 32, 24)]
    );
    Ok(())
}

#[test]
fn rectangle_stream_is_inclusive_and_invalid_regions_write_nothing() -> TestResult {
    let mut frame = RgbImage::new(5, 7, Rgb::BLACK)?;
    frame.set_pixel(2, 3, Rgb::new(255, 0, 0));
    frame.set_pixel(4, 6, Rgb::WHITE);
    let mut link = SimulatedLink::new([], 1);
    RevA::new(&mut link, 5, 7).region(&frame, Rect::new(2, 3, 3, 4))?;
    assert_eq!(
        link.written.get(..6),
        Some([0, 128, 48, 16, 6, 197].as_slice())
    );
    let data = link.written.get(6..).ok_or("missing pixels")?;
    let decoded = decode_rgb565(data, 3, 4)?;
    assert_eq!(decoded, frame.crop(2, 3, 3, 4)?.quantize_rgb565()?);
    for rect in [
        Rect::new(-1, 0, 1, 1),
        Rect::new(0, 0, 0, 1),
        Rect::new(4, 6, 2, 2),
    ] {
        let mut rejected = SimulatedLink::new([], 1);
        assert!(RevA::new(&mut rejected, 5, 7).region(&frame, rect).is_err());
        assert_eq!(rejected.written, []);
    }
    Ok(())
}

#[test]
fn hundred_to_nine_to_nine_transmits_only_changed_pixels_identically_for_opposite_mounts()
-> TestResult {
    let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
    for pair in [
        [Rotation::Deg0, Rotation::Deg180],
        [Rotation::Deg90, Rotation::Deg270],
    ] {
        let mut streams = Vec::new();
        for mounting in pair {
            let rotation = mounting.render_rotation();
            let mut metrics = Metrics::demo();
            metrics.cpu_percent = Some(100.0);
            metrics.gpu_percent = Some(100.0);
            metrics.memory_percent = Some(100.0);
            metrics.disk_percent = Some(100.0);
            let before = render_omarchy(&resources, rotation, original_palette(), &metrics)?.image;
            metrics.cpu_percent = Some(9.0);
            metrics.gpu_percent = Some(9.0);
            metrics.memory_percent = Some(9.0);
            metrics.disk_percent = Some(9.0);
            let after = render_omarchy(&resources, rotation, original_palette(), &metrics)?.image;
            let plan = Damage::between(Some(&before), &after)?;
            assert!(
                plan.pixels <= 40_000,
                "{mounting:?}: {} pixels",
                plan.pixels
            );
            let mut link = SimulatedLink::new([], 1);
            let mut rev = RevA::new(&mut link, after.width(), after.height());
            for rect in &plan.rectangles {
                rev.region(&after, *rect)?;
            }
            streams.push(link.written);
            assert_eq!(Damage::between(Some(&after), &after)?.rectangles, []);
        }
        assert_eq!(streams.first(), streams.get(1));
    }
    Ok(())
}

#[test]
fn pixel_budget_excludes_initial_frames_and_does_not_accumulate_idle_credit() {
    let mut budget = PixelBudget::default();
    assert_eq!(budget.wait(Duration::ZERO), Duration::ZERO);
    budget.record(40_000, Duration::ZERO, false);
    assert_eq!(
        budget.wait(Duration::from_millis(250)),
        Duration::from_millis(750)
    );
    budget.record(400, Duration::from_secs(10), false);
    assert_eq!(
        budget.wait(Duration::from_secs(10)),
        Duration::from_millis(10)
    );
    budget.reset();
    budget.record(153_600, Duration::ZERO, true);
    assert_eq!(budget.wait(Duration::ZERO), Duration::ZERO);
}
