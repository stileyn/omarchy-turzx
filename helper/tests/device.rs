#![allow(clippy::unwrap_used, clippy::useless_format)]

// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use omarchy_turzx::device::{Detection, Detector};

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "omarchy-turzx-device-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("sys/class/tty")).unwrap();
        fs::create_dir_all(root.join("sys/devices/usb1/1-1")).unwrap();
        fs::create_dir_all(root.join("run/systemd/sessions")).unwrap();
        fs::create_dir_all(root.join("dev")).unwrap();
        Self { root }
    }

    fn add_device(&self, name: &str, serial: &str, product: &str) -> PathBuf {
        let interface = self.root.join("sys/devices/usb1/1-1/1-1:1.0");
        fs::create_dir_all(&interface).unwrap();
        fs::write(interface.join("bInterfaceNumber"), "00").unwrap();
        fs::write(
            interface.join("uevent"),
            "DEVTYPE=usb_interface\nDRIVER=cdc_acm\n",
        )
        .unwrap();
        let parent = interface.parent().unwrap();
        fs::write(parent.join("idVendor"), "1a86").unwrap();
        fs::write(parent.join("idProduct"), "5722").unwrap();
        fs::write(parent.join("serial"), serial).unwrap();
        fs::write(parent.join("product"), product).unwrap();
        let class = self.root.join(format!("sys/class/tty/{name}"));
        fs::create_dir_all(&class).unwrap();
        fs::write(class.join("dev"), "166:0").unwrap();
        symlink(&interface, class.join("device")).unwrap();
        let tty = self.root.join("dev").join(name);
        fs::write(&tty, b"").unwrap();
        tty
    }

    fn session(&self, id: &str, remote: &str, state: &str) {
        fs::write(
            self.root.join("run/systemd/sessions").join(id),
            format!(
                "UID={}\nACTIVE=1\nSTATE={state}\nREMOTE={remote}\nTYPE=wayland\n",
                nix::unistd::getuid().as_raw()
            ),
        )
        .unwrap();
    }

    fn detector(&self) -> Detector {
        Detector::with_roots(
            self.root.join("sys"),
            self.root.join("run"),
            self.root.join("dev"),
            nix::unistd::getuid().as_raw(),
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn selects_one_full_match() {
    let fixture = Fixture::new();
    let tty = fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor");
    fixture.session("1", "0", "active");
    let detection = fixture.detector().detect_with_session("1").unwrap();
    match detection {
        Detection::One(device) => {
            assert_eq!(device.tty, tty);
            assert_eq!(device.interface, "00");
            assert_eq!(device.driver, "cdc_acm");
            assert_eq!(device.rdev, nix::sys::stat::makedev(166, 0));
        }
        other => panic!("unexpected detection: {other:?}"),
    }
}

#[test]
fn verify_accepts_the_unchanged_identity() {
    let fixture = Fixture::new();
    fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor");
    fixture.session("1", "0", "active");
    let Detection::One(device) = fixture.detector().detect_with_session("1").unwrap() else {
        panic!("expected one device");
    };
    fixture.detector().verify(&device).unwrap();
}

#[test]
fn verify_rejects_a_changed_serial() {
    let fixture = Fixture::new();
    fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor");
    fixture.session("1", "0", "active");
    let Detection::One(device) = fixture.detector().detect_with_session("1").unwrap() else {
        panic!("expected one device");
    };
    fs::write(fixture.root.join("sys/devices/usb1/1-1/serial"), "OTHER").unwrap();
    assert!(fixture.detector().verify(&device).is_err());
}

#[test]
fn ignores_the_same_usb_ids_with_another_serial() {
    let fixture = Fixture::new();
    fixture.add_device("ttyACM0", "OTHER", "UsbMonitor");
    fixture.session("1", "0", "active");
    assert_eq!(
        fixture.detector().detect_with_session("1").unwrap(),
        Detection::None
    );
}

#[test]
fn ignores_a_wrong_product_interface_or_driver() {
    for (file, value) in [
        ("product", "Other"),
        ("bInterfaceNumber", "01"),
        ("uevent", "DEVTYPE=usb_interface\nDRIVER=usb\n"),
    ] {
        let fixture = Fixture::new();
        fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor");
        let path = if file == "product" {
            fixture.root.join("sys/devices/usb1/1-1/product")
        } else {
            fixture.root.join("sys/devices/usb1/1-1/1-1:1.0").join(file)
        };
        fs::write(path, value).unwrap();
        fixture.session("1", "0", "active");
        assert_eq!(
            fixture.detector().detect_with_session("1").unwrap(),
            Detection::None,
            "{file}"
        );
    }
}

#[test]
fn reports_two_full_matches_as_ambiguous() {
    let fixture = Fixture::new();
    fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor");
    fixture.add_device("ttyACM1", "USB35INCHIPSV2", "UsbMonitor");
    fixture.session("1", "0", "active");
    assert!(matches!(
        fixture.detector().detect_with_session("1").unwrap(),
        Detection::Ambiguous(devices) if devices.len() == 2
    ));
}

#[test]
fn rejects_remote_or_inactive_sessions() {
    let fixture = Fixture::new();
    fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor");
    fixture.session("remote", "1", "active");
    assert!(fixture.detector().detect_with_session("remote").is_err());
    fixture.session("inactive", "0", "closing");
    assert!(fixture.detector().detect_with_session("inactive").is_err());
}

#[test]
fn no_device_is_not_an_error() {
    let fixture = Fixture::new();
    fixture.session("1", "0", "active");
    assert_eq!(
        fixture.detector().detect_with_session("1").unwrap(),
        Detection::None
    );
}

#[test]
fn real_sysfs_detection_is_read_only() {
    let detector = Detector::new();
    if Path::new("/sys/class/tty").is_dir() {
        let _ = detector.detect();
    }
}
