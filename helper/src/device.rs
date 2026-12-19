// SPDX-License-Identifier: GPL-3.0-only

//! TURZX discovery from sysfs and the active local session.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::Error;

pub const VENDOR_ID: &str = "1a86";
pub const PRODUCT_ID: &str = "5722";
pub const USB_SERIAL: &str = "USB35INCHIPSV2";
pub const USB_PRODUCT: &str = "UsbMonitor";
pub const INTERFACE: &str = "00";
pub const DRIVER: &str = "cdc_acm";

/// One fully matched TURZX serial interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub tty: PathBuf,
    pub serial: String,
    pub product: String,
    pub interface: String,
    pub driver: String,
    pub rdev: u64,
}

/// Result of scanning the local sysfs tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detection {
    None,
    One(Device),
    Ambiguous(Vec<Device>),
}

/// Discovers devices under explicit roots for tests or the real system.
#[derive(Clone, Debug)]
pub struct Detector {
    sys_root: PathBuf,
    run_root: PathBuf,
    tty_root: PathBuf,
    uid: u32,
}

impl Detector {
    /// Uses `/sys`, `/run` and `/dev` for the current user.
    #[must_use]
    pub fn new() -> Self {
        Self {
            sys_root: PathBuf::from("/sys"),
            run_root: PathBuf::from("/run"),
            tty_root: PathBuf::from("/dev"),
            uid: nix::unistd::getuid().as_raw(),
        }
    }

    /// Uses explicit roots, primarily for tests.
    #[must_use]
    pub fn with_roots(
        sys_root: impl Into<PathBuf>,
        run_root: impl Into<PathBuf>,
        tty_root: impl Into<PathBuf>,
        uid: u32,
    ) -> Self {
        Self {
            sys_root: sys_root.into(),
            run_root: run_root.into(),
            tty_root: tty_root.into(),
            uid,
        }
    }

    /// Finds all complete matches under the configured sysfs root.
    ///
    /// # Errors
    ///
    /// Returns an error when there is no active local session of the current
    /// user or the sysfs directory cannot be read.
    pub fn detect(&self) -> Result<Detection, Error> {
        let session = std::env::var("XDG_SESSION_ID").map_err(|_| {
            Error::new("XDG_SESSION_ID is not set; active local session is unknown")
        })?;
        self.detect_with_session(&session)
    }

    /// Detects using an explicit session identifier.
    ///
    /// # Errors
    ///
    /// Returns an error when the session is not an active local display session
    /// of the current user or sysfs cannot be read.
    pub fn detect_with_session(&self, session: &str) -> Result<Detection, Error> {
        self.require_active_session(session)?;
        let class = self.sys_root.join("class/tty");
        let entries = fs::read_dir(&class)
            .map_err(|error| Error::new(format!("cannot read {}: {error}", class.display())))?;
        let mut matches = Vec::new();
        for entry in entries {
            let entry =
                entry.map_err(|error| Error::new(format!("cannot read tty entry: {error}")))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !name.starts_with("ttyACM") {
                continue;
            }
            if let Some(device) = self.read_device(name, &entry.path()) {
                matches.push(device);
            }
        }
        match matches.len() {
            0 => Ok(Detection::None),
            1 => Ok(Detection::One(matches.remove(0))),
            _ => Ok(Detection::Ambiguous(matches)),
        }
    }

    /// Re-reads the full D1 identity of an already selected tty.
    ///
    /// # Errors
    ///
    /// Returns an error when the tty name is invalid or its sysfs identity no
    /// longer matches the selected device.
    pub fn verify(&self, expected: &Device) -> Result<(), Error> {
        let Some(name) = expected.tty.file_name().and_then(|name| name.to_str()) else {
            return Err(Error::new("selected tty has no device name"));
        };
        let class_entry = self.sys_root.join("class/tty").join(name);
        let Some(device) = self.read_device(name, &class_entry) else {
            return Err(Error::new("TURZX USB identity disappeared after open"));
        };
        if device != *expected {
            return Err(Error::new("TURZX USB identity changed after open"));
        }
        Ok(())
    }

    fn require_active_session(&self, session: &str) -> Result<(), Error> {
        if session.is_empty() || !session.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err(Error::new("invalid logind session identifier"));
        }
        let path = self.run_root.join("systemd/sessions").join(session);
        let content = fs::read_to_string(&path).map_err(|error| {
            Error::new(format!("cannot read session {}: {error}", path.display()))
        })?;
        let mut values = std::collections::BTreeMap::new();
        for line in content.lines() {
            if let Some((key, value)) = line.split_once('=') {
                values.insert(key, value);
            }
        }
        let active = values.get("ACTIVE").is_some_and(|value| *value == "1");
        let state = values.get("STATE").is_some_and(|value| *value == "active");
        let local = values.get("REMOTE").is_some_and(|value| *value == "0");
        let display = values
            .get("TYPE")
            .is_some_and(|value| matches!(*value, "wayland" | "x11"));
        let uid = values
            .get("UID")
            .and_then(|value| value.parse::<u32>().ok())
            .is_some_and(|value| value == self.uid);
        if active && state && local && display && uid {
            Ok(())
        } else {
            Err(Error::new("active local display session is required"))
        }
    }

    fn read_device(&self, name: &str, class_entry: &Path) -> Option<Device> {
        let device = fs::canonicalize(class_entry.join("device")).ok()?;
        let parent = device.parent()?;
        let vendor = read_trim(&parent.join("idVendor"))?;
        let product_id = read_trim(&parent.join("idProduct"))?;
        let serial = read_trim(&parent.join("serial"))?;
        let product = read_trim(&parent.join("product"))?;
        let interface = read_trim(&device.join("bInterfaceNumber"))?;
        let uevent = read_trim(&device.join("uevent"))?;
        let dev = read_trim(&class_entry.join("dev"))?;
        let (major, minor) = dev.split_once(':')?;
        let major = major.parse::<u32>().ok()?;
        let minor = minor.parse::<u32>().ok()?;
        let rdev = nix::sys::stat::makedev(u64::from(major), u64::from(minor));
        if vendor != VENDOR_ID
            || product_id != PRODUCT_ID
            || serial != USB_SERIAL
            || product != USB_PRODUCT
            || interface != INTERFACE
            || !uevent
                .lines()
                .any(|line| line == format!("DRIVER={DRIVER}"))
        {
            return None;
        }
        let tty = self.tty_root.join(name);
        if !tty.exists() {
            return None;
        }
        Some(Device {
            tty,
            serial,
            product,
            interface,
            driver: DRIVER.to_owned(),
            rdev,
        })
    }
}

impl Default for Detector {
    fn default() -> Self {
        Self::new()
    }
}

fn read_trim(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_owned())
}
