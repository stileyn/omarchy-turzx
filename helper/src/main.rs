// SPDX-License-Identifier: GPL-3.0-only

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use omarchy_turzx::{Catalog, Comparison, Metrics, render_preview, verify_references};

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
        "verify" => run_verify(arguments),
        _ => Err(usage()),
    }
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
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--resources" => resources = Some(next_value(&mut arguments, "--resources")?),
            "--theme" => theme = Some(next_value(&mut arguments, "--theme")?),
            "--output" => output = Some(next_value(&mut arguments, "--output")?),
            _ => return Err(format!("unknown option: {argument}")),
        }
    }
    let resources = PathBuf::from(resources.ok_or_else(|| "--resources is required".to_owned())?);
    let theme = theme.ok_or_else(|| "--theme is required".to_owned())?;
    let output = PathBuf::from(output.ok_or_else(|| "--output is required".to_owned())?);
    let preview =
        render_preview(&resources, &theme, &Metrics::demo()).map_err(|error| error.to_string())?;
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

fn next_value(
    arguments: &mut impl Iterator<Item = String>,
    option: &str,
) -> Result<String, String> {
    arguments
        .next()
        .ok_or_else(|| format!("{option} requires a value"))
}

fn usage() -> String {
    "usage: omarchy-turzx <catalog|preview|verify> [options]".to_owned()
}
