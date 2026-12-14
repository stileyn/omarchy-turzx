// SPDX-License-Identifier: GPL-3.0-only

//! Pinned font manifest and per-font integrity results.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::error::Error;
use crate::limits::{MAX_CATALOG_BYTES, MAX_FONT_BYTES, MAX_LICENSE_BYTES};
use crate::resources::{has_extension, read_yaml, resolve_file, safe_relative};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FontManifest {
    version: u8,
    fonts: Vec<FontDefinition>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FontDefinition {
    path: String,
    sha256: String,
    license: String,
}

#[derive(Debug)]
pub struct FontFile {
    pub path: PathBuf,
    pub size: u64,
}

#[derive(Debug)]
pub struct FontIndex {
    entries: BTreeMap<String, Result<FontFile, Error>>,
}

impl FontIndex {
    pub fn load(manifest_path: &Path, fonts_root: &Path) -> Result<Self, Error> {
        let manifest: FontManifest = read_yaml(manifest_path, "fonts.yaml", MAX_CATALOG_BYTES)?;
        if manifest.version != 1 {
            return Err(Error::new("fonts.yaml: only version 1 is supported"));
        }
        if manifest.fonts.is_empty() {
            return Err(Error::new("fonts.yaml: at least one font is required"));
        }

        let mut entries = BTreeMap::new();
        let mut paths = BTreeSet::new();
        for definition in manifest.fonts {
            let relative = safe_relative(&definition.path)
                .map_err(|error| Error::new(format!("fonts.yaml: {error}")))?;
            let license = safe_relative(&definition.license)
                .map_err(|error| Error::new(format!("fonts.yaml: {error}")))?;
            let path = relative
                .to_str()
                .ok_or_else(|| Error::new("fonts.yaml: font path is not UTF-8"))?
                .to_owned();
            if !paths.insert(path.clone()) {
                return Err(Error::new(format!(
                    "fonts.yaml: duplicate font path {path}"
                )));
            }
            let loaded = load_font(&definition, &relative, &license, fonts_root);
            entries.insert(path, loaded);
        }
        Ok(Self { entries })
    }

    pub fn get(&self, path: &str) -> Result<&FontFile, Error> {
        match self.entries.get(path) {
            Some(Ok(file)) => Ok(file),
            Some(Err(error)) => Err(error.clone()),
            None => Err(Error::new(format!("font is not listed: {path}"))),
        }
    }
}

fn load_font(
    definition: &FontDefinition,
    relative: &Path,
    license: &Path,
    fonts_root: &Path,
) -> Result<FontFile, Error> {
    if !has_extension(relative, &["ttf", "otf"]) {
        return Err(Error::new(format!(
            "{}: unsupported font extension",
            definition.path
        )));
    }
    if definition.sha256.len() != 64
        || !definition
            .sha256
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(Error::new(format!("{}: invalid sha256", definition.path)));
    }
    resolve_file(fonts_root, license, MAX_LICENSE_BYTES)?;
    let (path, size) = resolve_file(fonts_root, relative, MAX_FONT_BYTES)?;
    let bytes = fs::read(&path)
        .map_err(|error| Error::new(format!("{}: cannot read font: {error}", definition.path)))?;
    let digest = Sha256::digest(bytes);
    let mut actual = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        write!(&mut actual, "{byte:02x}")
            .map_err(|_| Error::new(format!("{}: cannot format checksum", definition.path)))?;
    }
    if actual != definition.sha256.to_ascii_lowercase() {
        return Err(Error::new(format!(
            "{}: checksum mismatch",
            definition.path
        )));
    }
    Ok(FontFile { path, size })
}
