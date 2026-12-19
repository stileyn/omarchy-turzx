// SPDX-License-Identifier: GPL-3.0-only

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use omarchy_turzx::device::{Detection, Detector};
use omarchy_turzx::image::RgbImage;
use omarchy_turzx::omarchy::{
    Rotation, manual_palette, original_palette, parse_hex, system_palette,
};
use omarchy_turzx::transport::{Hello, Link, RevA, SerialLink, validate_brightness};
use omarchy_turzx::{
    Catalog, Comparison, Error, Metrics, Preview, preview::render_omarchy,
    render_preview_with_rotation, verify_references,
};

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode, String> {
    let mut arguments = env::args().skip(1);
    let Some(command) = arguments.next() else {
        return Err(usage());
    };
    match command.as_str() {
        "catalog" => run_catalog(arguments),
        "preview" => run_preview(arguments),
        "omarchy" => run_omarchy(arguments),
        "push" => run_push(arguments),
        "stream" => run_stream(arguments),
        "verify" => run_verify(arguments),
        _ => Err(usage()),
    }
}

fn run_stream(arguments: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let mut resources = None;
    let mut rotation = 90_i32;
    let mut brightness = 50_u8;
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--resources" => {
                resources = Some(PathBuf::from(next_value(&mut arguments, "--resources")?));
            }
            "--rotation" => {
                rotation = next_value(&mut arguments, "--rotation")?
                    .parse()
                    .map_err(|_| "rotation must be an integer".to_owned())?;
            }
            "--brightness" => {
                brightness = next_value(&mut arguments, "--brightness")?
                    .parse()
                    .map_err(|_| "brightness must be an integer".to_owned())?;
            }
            _ => return Err(format!("unknown option: {argument}")),
        }
    }
    let resources = resources.ok_or_else(|| "--resources is required".to_owned())?;
    let rotation = Rotation::parse(rotation).map_err(|error| error.to_string())?;
    validate_brightness(brightness).map_err(|error| error.to_string())?;
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is required".to_owned())?;
    let stats = omarchy_turzx::stream::run(&omarchy_turzx::stream::StreamOptions {
        resources,
        home,
        rotation,
        brightness,
    })
    .map_err(|error| error.to_string())?;
    println!(
        "stream stopped: {} full frames ({} bytes), {} changed frames ({} bytes), {} replaced frames, max sample-to-send {} ms, elapsed {} ms",
        stats.full_frames,
        stats.full_bytes,
        stats.changed_frames,
        stats.steady_bytes,
        stats.replaced_frames,
        stats.maximum_latency.as_millis(),
        stats.elapsed.as_millis()
    );
    Ok(ExitCode::SUCCESS)
}

fn run_catalog(arguments: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let mut resources = None;
    let mut check = false;
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--resources" => resources = Some(next_value(&mut arguments, "--resources")?),
            "--check" => check = true,
            _ => return Err(format!("unknown option: {argument}")),
        }
    }
    let resources = resources.ok_or_else(|| "--resources is required".to_owned())?;
    let catalog = Catalog::load(&PathBuf::from(resources)).map_err(|error| error.to_string())?;

    println!("{:<20} {:<24} {:<24} STATUS", "ID", "TITLE", "AUTHOR");
    for entry in catalog.entries() {
        match entry.summary() {
            Ok(summary) => {
                let author = summary.author.as_deref().unwrap_or("-");
                println!(
                    "{:<20} {:<24} {:<24} ok ({} {}, {} views)",
                    entry.id(),
                    entry.title(),
                    author,
                    summary.display_size,
                    summary.orientation,
                    summary.views
                );
            }
            Err(error) => {
                println!(
                    "{:<20} {:<24} {:<24} unavailable: {}",
                    entry.id(),
                    entry.title(),
                    "-",
                    error
                );
            }
        }
    }

    if check && !catalog.all_valid() {
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

fn run_preview(arguments: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let mut resources = None;
    let mut theme = None;
    let mut output = None;
    let mut rotation = 0_i32;
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--resources" => resources = Some(next_value(&mut arguments, "--resources")?),
            "--theme" => theme = Some(next_value(&mut arguments, "--theme")?),
            "--output" => output = Some(next_value(&mut arguments, "--output")?),
            "--rotation" => {
                rotation = next_value(&mut arguments, "--rotation")?
                    .parse()
                    .map_err(|_| "rotation must be an integer".to_owned())?;
            }
            _ => return Err(format!("unknown option: {argument}")),
        }
    }
    let resources = PathBuf::from(resources.ok_or_else(|| "--resources is required".to_owned())?);
    let theme = theme.ok_or_else(|| "--theme is required".to_owned())?;
    let output = PathBuf::from(output.ok_or_else(|| "--output is required".to_owned())?);
    ensure_output_outside_resources(&resources, &output)?;
    let rotation = Rotation::parse(rotation).map_err(|error| error.to_string())?;
    let preview = render_preview_with_rotation(&resources, &theme, &Metrics::demo(), rotation)
        .map_err(|error| error.to_string())?;
    preview
        .image
        .save_png(&output)
        .map_err(|error| error.to_string())?;
    println!(
        "rendered {} ({}x{}) to {}",
        preview.theme,
        preview.image.width(),
        preview.image.height(),
        output.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn run_omarchy(arguments: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let mut resources = None;
    let mut output = None;
    let mut rotation = 0_i32;
    let mut palette_mode = "original".to_owned();
    let mut background = None;
    let mut text = None;
    let mut accent = None;
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--resources" => resources = Some(next_value(&mut arguments, "--resources")?),
            "--output" => output = Some(next_value(&mut arguments, "--output")?),
            "--rotation" => {
                rotation = next_value(&mut arguments, "--rotation")?
                    .parse()
                    .map_err(|_| "rotation must be an integer".to_owned())?;
            }
            "--palette" => palette_mode = next_value(&mut arguments, "--palette")?,
            "--background" => background = Some(next_value(&mut arguments, "--background")?),
            "--text" => text = Some(next_value(&mut arguments, "--text")?),
            "--accent" => accent = Some(next_value(&mut arguments, "--accent")?),
            _ => return Err(format!("unknown option: {argument}")),
        }
    }
    let resources = PathBuf::from(resources.ok_or_else(|| "--resources is required".to_owned())?);
    let output = PathBuf::from(output.ok_or_else(|| "--output is required".to_owned())?);
    ensure_output_outside_resources(&resources, &output)?;
    let rotation = Rotation::parse(rotation).map_err(|error| error.to_string())?;
    let palette = match palette_mode.as_str() {
        "original" => original_palette(),
        "manual" => manual_palette(
            &required_colour(background.as_deref(), "--background")?,
            &required_colour(text.as_deref(), "--text")?,
            &required_colour(accent.as_deref(), "--accent")?,
        )
        .map_err(|error| error.to_string())?,
        "system" => system_palette(
            parse_hex(&required_colour(background.as_deref(), "--background")?)
                .map_err(|error| error.to_string())?,
            parse_hex(&required_colour(text.as_deref(), "--text")?)
                .map_err(|error| error.to_string())?,
            parse_hex(&required_colour(accent.as_deref(), "--accent")?)
                .map_err(|error| error.to_string())?,
        ),
        _ => return Err("--palette must be original, manual or system".to_owned()),
    };
    let preview = render_omarchy(&resources, rotation, palette, &Metrics::demo())
        .map_err(|error| error.to_string())?;
    preview
        .image
        .save_png(&output)
        .map_err(|error| error.to_string())?;
    println!(
        "rendered omarchy {} degrees ({}x{}) to {}",
        rotation.degrees(),
        preview.image.width(),
        preview.image.height(),
        output.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn required_colour(value: Option<&str>, option: &str) -> Result<String, String> {
    value
        .map(str::to_owned)
        .ok_or_else(|| format!("{option} is required for this palette"))
}

#[expect(
    clippy::too_many_lines,
    reason = "the push command keeps detection, safety checks and frame output together"
)]
fn run_push(arguments: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let mut resources = None;
    let mut device = None;
    let mut rotation = 0_i32;
    let mut brightness = 50_u8;
    let mut dry_run = false;
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--resources" => resources = Some(next_value(&mut arguments, "--resources")?),
            "--device" => device = Some(PathBuf::from(next_value(&mut arguments, "--device")?)),
            "--rotation" => {
                rotation = next_value(&mut arguments, "--rotation")?
                    .parse()
                    .map_err(|_| "rotation must be an integer".to_owned())?;
            }
            "--brightness" => {
                brightness = next_value(&mut arguments, "--brightness")?
                    .parse()
                    .map_err(|_| "brightness must be an integer".to_owned())?;
            }
            "--dry-run" => dry_run = true,
            _ => return Err(format!("unknown option: {argument}")),
        }
    }
    let resources = PathBuf::from(resources.ok_or_else(|| "--resources is required".to_owned())?);
    let rotation = Rotation::parse(rotation).map_err(|error| error.to_string())?;
    validate_brightness(brightness).map_err(|error| error.to_string())?;
    let preview = render_push_preview(&resources, rotation).map_err(|error| error.to_string())?;

    let selected = if let Some(requested) = device {
        match Detector::new()
            .detect()
            .map_err(|error| error.to_string())?
        {
            Detection::One(detected) if detected.tty == requested => detected,
            Detection::One(detected) => {
                return Err(format!(
                    "requested device {} is not the selected target {}",
                    requested.display(),
                    detected.tty.display()
                ));
            }
            Detection::None => return Err("no compatible TURZX found".to_owned()),
            Detection::Ambiguous(found) => {
                return Err(format!(
                    "ambiguous TURZX selection: {} matches",
                    found.len()
                ));
            }
        }
    } else {
        match Detector::new()
            .detect()
            .map_err(|error| error.to_string())?
        {
            Detection::One(detected) => detected,
            Detection::None => return Err("no compatible TURZX found".to_owned()),
            Detection::Ambiguous(found) => {
                return Err(format!(
                    "ambiguous TURZX selection: {} matches",
                    found.len()
                ));
            }
        }
    };

    if dry_run {
        println!(
            "would send {}x{} frame to {} at {} degrees and {}% brightness",
            preview.image.width(),
            preview.image.height(),
            selected.tty.display(),
            rotation.degrees(),
            brightness
        );
        return Ok(ExitCode::SUCCESS);
    }

    let current = Detector::new()
        .detect()
        .map_err(|error| error.to_string())?;
    match current {
        Detection::One(device) if device == selected => {}
        Detection::One(device) => {
            return Err(format!(
                "selected device changed from {} to {}",
                selected.tty.display(),
                device.tty.display()
            ));
        }
        Detection::None => return Err("selected device disappeared before open".to_owned()),
        Detection::Ambiguous(found) => {
            return Err(format!(
                "device selection became ambiguous: {} matches",
                found.len()
            ));
        }
    }

    let link = SerialLink::open_checked(&selected.tty, selected.rdev, || {
        Detector::new().verify(&selected)
    })
    .map_err(|error| error.to_string())?;
    let hello = send_control_frame(link, &preview.image, rotation, brightness)
        .map_err(|error| error.to_string())?;
    println!(
        "sent control frame to {} ({}) with {} degrees and {}% brightness",
        selected.tty.display(),
        match hello {
            Hello::UsbMonitor35 => "UsbMonitor 3.5",
            Hello::TuringSilence => "Turing silence mode",
        },
        rotation.degrees(),
        brightness
    );
    Ok(ExitCode::SUCCESS)
}

fn render_push_preview(resources: &Path, rotation: Rotation) -> Result<Preview, Error> {
    render_preview_with_rotation(
        resources,
        "omarchy",
        &Metrics::demo(),
        rotation.render_rotation(),
    )
}

fn send_control_frame(
    link: impl Link,
    image: &RgbImage,
    rotation: Rotation,
    brightness: u8,
) -> Result<Hello, Error> {
    validate_brightness(brightness)?;
    let mut rev = RevA::new(link, image.width(), image.height());
    let hello = rev.hello(true)?;
    rev.screen_on()?;
    rev.orientation(rotation_to_orientation(rotation))?;
    rev.brightness(brightness)?;
    rev.frame(image)?;
    Ok(hello)
}

const fn rotation_to_orientation(rotation: Rotation) -> u8 {
    match rotation {
        Rotation::Deg0 => 0,
        Rotation::Deg180 => 1,
        Rotation::Deg90 => 2,
        Rotation::Deg270 => 3,
    }
}

fn run_verify(arguments: impl Iterator<Item = String>) -> Result<ExitCode, String> {
    let mut resources = None;
    let mut references = None;
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--resources" => resources = Some(next_value(&mut arguments, "--resources")?),
            "--references" => {
                references = Some(next_value(&mut arguments, "--references")?);
            }
            _ => return Err(format!("unknown option: {argument}")),
        }
    }
    let resources = PathBuf::from(resources.ok_or_else(|| "--resources is required".to_owned())?);
    let references =
        PathBuf::from(references.ok_or_else(|| "--references is required".to_owned())?);
    let comparisons =
        verify_references(&resources, &references).map_err(|error| error.to_string())?;
    let mut failed = false;
    for comparison in &comparisons {
        print_comparison(comparison);
        failed |= !comparison.is_match();
    }
    if failed {
        Ok(ExitCode::FAILURE)
    } else {
        Ok(ExitCode::SUCCESS)
    }
}

fn print_comparison(comparison: &Comparison) {
    if comparison.is_match() {
        println!("{}: 0 differing pixels", comparison.label);
        return;
    }
    let first = comparison
        .first
        .map_or_else(|| "none".to_owned(), |(x, y)| format!("{x},{y}"));
    let bounds = comparison.bounds.map_or_else(
        || "none".to_owned(),
        |bounds| {
            format!(
                "{},{} {}x{}",
                bounds.x, bounds.y, bounds.width, bounds.height
            )
        },
    );
    println!(
        "{}: {} differing pixels, {} outside text (first {}, bounds {})",
        comparison.label, comparison.differing, comparison.outside_text, first, bounds
    );
}

fn ensure_output_outside_resources(resources: &Path, output: &Path) -> Result<(), String> {
    let resources = resources
        .canonicalize()
        .map_err(|error| format!("cannot resolve resources: {error}"))?;
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = parent
        .canonicalize()
        .map_err(|error| format!("cannot resolve output directory: {error}"))?;
    let name = output
        .file_name()
        .ok_or_else(|| "output path has no file name".to_owned())?;
    let candidate = parent.join(name);
    if candidate.starts_with(&resources) {
        return Err("preview output must be outside the packaged resources".to_owned());
    }
    if let Ok(target) = output.canonicalize()
        && target.starts_with(&resources)
    {
        return Err("preview output must be outside the packaged resources".to_owned());
    }
    Ok(())
}

fn next_value(
    arguments: &mut impl Iterator<Item = String>,
    option: &str,
) -> Result<String, String> {
    arguments
        .next()
        .ok_or_else(|| format!("{option} requires a value"))
}

fn usage() -> String {
    "usage: omarchy-turzx <catalog|preview|omarchy|push|stream|verify> [options]".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn rotation_maps_to_driver_orientation() {
        assert_eq!(rotation_to_orientation(Rotation::Deg0), 0);
        assert_eq!(rotation_to_orientation(Rotation::Deg90), 2);
        assert_eq!(rotation_to_orientation(Rotation::Deg180), 1);
        assert_eq!(rotation_to_orientation(Rotation::Deg270), 3);
    }

    #[test]
    fn push_uses_identical_base_pixels_for_opposite_orientations()
    -> Result<(), Box<dyn std::error::Error>> {
        let resources = Path::new("resources");
        let portrait = render_push_preview(resources, Rotation::Deg0)?;
        let upside_down = render_push_preview(resources, Rotation::Deg180)?;
        assert_eq!(upside_down.image, portrait.image);
        let landscape = render_push_preview(resources, Rotation::Deg90)?;
        let reversed = render_push_preview(resources, Rotation::Deg270)?;
        assert!(
            reversed.image == landscape.image,
            "opposite landscape orientations must transmit the same base pixels"
        );
        assert_ne!(landscape.image, portrait.image);
        Ok(())
    }

    #[test]
    fn control_stream_matches_rev_a_bytes_and_the_complete_preview()
    -> Result<(), Box<dyn std::error::Error>> {
        use omarchy_turzx::transport::SimulatedLink;

        let mut frames = std::collections::BTreeMap::new();
        for (rotation, orientation, rectangle) in [
            (
                Rotation::Deg0,
                [0, 0, 0, 0, 0, 121, 100, 1, 64, 1, 224, 0, 0, 0, 0, 0],
                [0, 0, 4, 253, 223, 197],
            ),
            (
                Rotation::Deg180,
                [0, 0, 0, 0, 0, 121, 101, 1, 64, 1, 224, 0, 0, 0, 0, 0],
                [0, 0, 4, 253, 223, 197],
            ),
            (
                Rotation::Deg90,
                [0, 0, 0, 0, 0, 121, 102, 1, 224, 1, 64, 0, 0, 0, 0, 0],
                [0, 0, 7, 125, 63, 197],
            ),
            (
                Rotation::Deg270,
                [0, 0, 0, 0, 0, 121, 103, 1, 224, 1, 64, 0, 0, 0, 0, 0],
                [0, 0, 7, 125, 63, 197],
            ),
        ] {
            let resources = Path::new("resources");
            let base = render_push_preview(resources, rotation)?;
            let mut link = SimulatedLink::new([1; 6], 7);
            assert_eq!(
                send_control_frame(&mut link, &base.image, rotation, 50)?,
                Hello::UsbMonitor35
            );
            let expected = [
                [69; 6].as_slice(),
                [0, 0, 0, 0, 0, 109].as_slice(),
                orientation.as_slice(),
                [31, 192, 0, 0, 0, 110].as_slice(),
                rectangle.as_slice(),
            ]
            .concat();
            assert_eq!(link.written.get(..40), Some(expected.as_slice()));
            let frame = link.written.get(34..).ok_or("missing frame")?;
            if let Some(previous) = frames.insert(rotation.dimensions(), frame.to_vec()) {
                assert!(
                    previous == frame,
                    "opposite orientations changed frame bytes"
                );
            }
            let payload = link.written.get(40..).ok_or("missing pixel payload")?;
            let (words, remainder) = payload.as_chunks::<2>();
            assert_eq!(remainder, []);
            let mut panel: Vec<_> = words.iter().map(|word| u16::from_le_bytes(*word)).collect();
            if matches!(link.written.get(18), Some(101 | 103)) {
                panel.reverse();
            }
            let preview =
                render_preview_with_rotation(resources, "omarchy", &Metrics::demo(), rotation)?;
            let expected: Vec<_> = preview
                .image
                .pixels()
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&[red, green, blue]| {
                    u16::from(red / 8) * 2048 + u16::from(green / 4) * 32 + u16::from(blue / 8)
                })
                .collect();
            assert!(
                panel == expected,
                "panel differs from preview at {rotation:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn invalid_brightness_is_rejected_before_any_device_write()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::fs::File;
        use std::io::Read as _;
        use std::os::fd::AsFd as _;

        use nix::fcntl::{FcntlArg, OFlag, fcntl};
        use omarchy_turzx::image::{Rgb, RgbImage};

        let pty = nix::pty::openpty(None, None)?;
        let mut master = File::from(pty.master);
        fcntl(&master, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
        let _slave_keep = pty.slave.as_fd().try_clone_to_owned()?;
        let link = SerialLink::from_file(File::from(pty.slave))?;
        let image = RgbImage::new(320, 480, Rgb::WHITE)?;
        assert!(send_control_frame(link, &image, Rotation::Deg0, 101).is_err());
        let mut byte = [0_u8; 1];
        let Err(error) = master.read(&mut byte) else {
            return Err("invalid brightness unexpectedly wrote bytes".into());
        };
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        Ok(())
    }

    #[test]
    fn rejects_preview_output_inside_resources() -> Result<(), Box<dyn std::error::Error>> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "omarchy-turzx-output-{}-{nonce}",
            std::process::id()
        ));
        let resources = root.join("resources");
        let outside = root.join("outside");
        fs::create_dir_all(&resources)?;
        fs::create_dir_all(&outside)?;
        assert!(
            ensure_output_outside_resources(&resources, &resources.join("preview.png")).is_err()
        );
        assert!(ensure_output_outside_resources(&resources, &outside.join("preview.png")).is_ok());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
