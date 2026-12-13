// SPDX-License-Identifier: GPL-3.0-only

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use omarchy_turzx::Catalog;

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
    if command != "catalog" {
        return Err(usage());
    }

    let mut resources = None;
    let mut check = false;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--resources" => {
                resources = Some(
                    arguments
                        .next()
                        .ok_or_else(|| "--resources requires a directory".to_owned())?,
                );
            }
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

fn usage() -> String {
    "usage: omarchy-turzx catalog --resources <dir> [--check]".to_owned()
}
