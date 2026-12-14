// SPDX-License-Identifier: GPL-3.0-only

//! Closed catalogue orchestration.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

use crate::error::Error;
use crate::fonts::FontIndex;
use crate::limits::{MAX_CATALOG_BYTES, MAX_ID_BYTES, MAX_THEMES, MAX_TITLE_BYTES};
use crate::omarchy::{THEME_ID as OMARCHY_ID, THEME_TITLE as OMARCHY_TITLE, built_in_summary};
use crate::resources::{canonical_dir, read_yaml, resolve_dir, resolve_file, safe_relative};
use crate::theme::{ThemeSummary, validate_theme};

/// A loaded catalogue with one result per listed theme.
#[derive(Debug)]
pub struct Catalog {
    entries: Vec<CatalogEntry>,
}

impl Catalog {
    /// Loads the catalogue and validates every listed theme.
    ///
    /// # Errors
    ///
    /// Returns an error when the resource roots, catalogue manifest or font
    /// manifest are malformed, or when a catalogue entry is duplicated.
    pub fn load(resources: &Path) -> Result<Self, Error> {
        let resources = canonical_dir(resources, "resources")?;
        let themes_root = canonical_dir(&resources.join("themes"), "themes")?;
        let fonts_root = canonical_dir(&resources.join("fonts"), "fonts")?;
        let fonts_path = resolve_file(&resources, Path::new("fonts.yaml"), MAX_CATALOG_BYTES)?;
        let fonts = FontIndex::load(&fonts_path.0, &fonts_root)?;
        let catalog_path = resolve_file(&resources, Path::new("catalog.yaml"), MAX_CATALOG_BYTES)?;
        let manifest: CatalogFile = read_yaml(&catalog_path.0, "catalog.yaml", MAX_CATALOG_BYTES)?;

        if manifest.version != 1 {
            return Err(Error::new("catalog.yaml: only version 1 is supported"));
        }
        if manifest.themes.is_empty() || manifest.themes.len() + 1 > MAX_THEMES {
            return Err(Error::new(format!(
                "catalog.yaml: themes must contain 1 to {} entries excluding the built-in theme",
                MAX_THEMES - 1
            )));
        }

        let mut ids = BTreeSet::new();
        ids.insert(OMARCHY_ID.to_owned());
        let mut directories = BTreeSet::new();
        let mut entries = Vec::with_capacity(manifest.themes.len() + 1);
        entries.push(CatalogEntry {
            id: OMARCHY_ID.to_owned(),
            title: OMARCHY_TITLE.to_owned(),
            directory: String::new(),
            built_in: true,
            summary: fonts
                .get("RobotoMono-Regular.ttf")
                .map(|_| built_in_summary()),
        });

        for item in manifest.themes {
            validate_id(&item.id)?;
            validate_title(&item.title)?;
            let directory = safe_relative(&item.directory)?;
            if directory.components().count() != 1 {
                return Err(Error::new(format!(
                    "catalog.yaml: theme {} directory must be one path component",
                    item.id
                )));
            }
            if !ids.insert(item.id.clone()) {
                return Err(Error::new(format!(
                    "catalog.yaml: duplicate theme id {}",
                    item.id
                )));
            }
            if !directories.insert(item.directory.clone()) {
                return Err(Error::new(format!(
                    "catalog.yaml: duplicate theme directory {}",
                    item.directory
                )));
            }
            let theme_dir = resolve_dir(&themes_root, &directory);
            let summary = theme_dir.and_then(|dir| validate_theme(&dir, &fonts));
            entries.push(CatalogEntry {
                id: item.id,
                title: item.title,
                directory: item.directory,
                built_in: false,
                summary,
            });
        }

        Ok(Self { entries })
    }

    /// Returns the catalogue entries in manifest order.
    #[must_use]
    pub fn entries(&self) -> &[CatalogEntry] {
        &self.entries
    }

    /// Returns true when every listed theme passed validation.
    #[must_use]
    pub fn all_valid(&self) -> bool {
        self.entries.iter().all(CatalogEntry::is_valid)
    }
}

/// One catalogue entry and its validation result.
#[derive(Debug)]
pub struct CatalogEntry {
    id: String,
    title: String,
    directory: String,
    built_in: bool,
    summary: Result<ThemeSummary, Error>,
}

impl CatalogEntry {
    /// Returns the stable catalogue identifier.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the user-visible title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the relative theme directory.
    #[must_use]
    pub fn directory(&self) -> &str {
        &self.directory
    }

    /// Returns the summary or the reason why the theme is unavailable.
    ///
    /// # Errors
    ///
    /// Returns the validation failure stored for this entry.
    pub const fn summary(&self) -> Result<&ThemeSummary, &Error> {
        self.summary.as_ref()
    }

    /// Returns true when this theme passed validation.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.summary.is_ok()
    }

    /// Returns true for the generated Omarchy theme.
    #[must_use]
    pub const fn is_built_in(&self) -> bool {
        self.built_in
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile {
    version: u8,
    themes: Vec<CatalogTheme>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogTheme {
    id: String,
    directory: String,
    title: String,
}

fn validate_id(id: &str) -> Result<(), Error> {
    if id.is_empty()
        || id.len() > MAX_ID_BYTES
        || id.starts_with('-')
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(Error::new(format!(
            "catalog.yaml: invalid theme id {id}; use lowercase letters, digits and '-'"
        )));
    }
    Ok(())
}

fn validate_title(title: &str) -> Result<(), Error> {
    if title.is_empty() || title.len() > MAX_TITLE_BYTES || title.chars().any(char::is_control) {
        return Err(Error::new("catalog.yaml: invalid theme title"));
    }
    Ok(())
}
