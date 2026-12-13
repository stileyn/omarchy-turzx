// SPDX-License-Identifier: GPL-3.0-only

//! Local, symlink-free resource access and bounded YAML reads.

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::de::DeserializeOwned;

use crate::error::Error;
use crate::limits::MAX_PATH_BYTES;

pub fn safe_relative(value: &str) -> Result<PathBuf, Error> {
    if value.is_empty()
        || value.len() > MAX_PATH_BYTES
        || value.contains('\\')
        || value.contains(':')
        || value.contains('\0')
        || value.contains("://")
    {
        return Err(Error::new(format!("invalid relative path: {value}")));
    }
    let path = Path::new(value);
    if path.is_absolute() {
        return Err(Error::new(format!("absolute path is not allowed: {value}")));
    }
    let normalized: PathBuf = path.components().collect();
    if normalized.as_os_str() != path.as_os_str() {
        return Err(Error::new(format!("path is not normalized: {value}")));
    }
    for component in path.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(Error::new(format!(
                "path traversal is not allowed: {value}"
            )));
        }
    }
    Ok(path.to_path_buf())
}

pub fn has_extension(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            allowed
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        })
}

pub fn canonical_dir(path: &Path, label: &str) -> Result<PathBuf, Error> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| Error::new(format!("{label}: cannot inspect directory: {error}")))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(Error::new(format!("{label}: not a real directory")));
    }
    path.canonicalize()
        .map_err(|error| Error::new(format!("{label}: cannot resolve directory: {error}")))
}

pub fn resolve_file(
    root: &Path,
    relative: &Path,
    maximum_bytes: u64,
) -> Result<(PathBuf, u64), Error> {
    let path = resolve_path(root, relative)?;
    let metadata = fs::symlink_metadata(&path)
        .map_err(|error| Error::new(format!("cannot inspect {}: {error}", path.display())))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(Error::new(format!(
            "{} is not a regular file",
            relative.display()
        )));
    }
    let size = metadata.len();
    if size == 0 || size > maximum_bytes {
        return Err(Error::new(format!(
            "{}: file size must be from 1 to {maximum_bytes} bytes",
            relative.display()
        )));
    }
    let canonical = path
        .canonicalize()
        .map_err(|error| Error::new(format!("cannot resolve {}: {error}", relative.display())))?;
    if !canonical.starts_with(root) {
        return Err(Error::new(format!(
            "{} escapes its resource root",
            relative.display()
        )));
    }
    Ok((canonical, size))
}

pub fn resolve_dir(root: &Path, relative: &Path) -> Result<PathBuf, Error> {
    let path = resolve_path(root, relative)?;
    let metadata = fs::symlink_metadata(&path)
        .map_err(|error| Error::new(format!("cannot inspect {}: {error}", relative.display())))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(Error::new(format!(
            "{} is not a real directory",
            relative.display()
        )));
    }
    let canonical = path
        .canonicalize()
        .map_err(|error| Error::new(format!("cannot resolve {}: {error}", relative.display())))?;
    if !canonical.starts_with(root) {
        return Err(Error::new(format!(
            "{} escapes its resource root",
            relative.display()
        )));
    }
    Ok(canonical)
}

pub fn resolve_path(root: &Path, relative: &Path) -> Result<PathBuf, Error> {
    let mut current = root.to_path_buf();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return Err(Error::new("path traversal is not allowed"));
        };
        current.push(part);
        let metadata = fs::symlink_metadata(&current).map_err(|error| {
            Error::new(format!("cannot inspect {}: {error}", relative.display()))
        })?;
        if metadata.file_type().is_symlink() {
            return Err(Error::new(format!(
                "{}: symbolic links are not allowed",
                relative.display()
            )));
        }
    }
    Ok(current)
}

pub fn read_yaml<T: DeserializeOwned>(
    path: &Path,
    label: &str,
    maximum_bytes: u64,
) -> Result<T, Error> {
    let bytes = fs::read(path)
        .map_err(|error| Error::new(format!("{label}: cannot read file: {error}")))?;
    if bytes.is_empty() || bytes.len() as u64 > maximum_bytes {
        return Err(Error::new(format!(
            "{label}: file size must be from 1 to {maximum_bytes} bytes"
        )));
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| Error::new(format!("{label}: file is not UTF-8")))?;
    serde_saphyr::from_str(text)
        .map_err(|error| Error::new(format!("{label}: invalid YAML: {error}")))
}
