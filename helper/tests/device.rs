// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use omarchy_turzx::device::{Detection, Detector};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> io::Result<Self> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "omarchy-turzx-device-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("sys/class/tty"))?;
        fs::create_dir_all(root.join("sys/devices/usb1/1-1"))?;
        fs::create_dir_all(root.join("run/systemd/sessions"))?;
        fs::create_dir_all(root.join("dev"))?;
        Ok(Self { root })
    }

    fn add_device(&self, name: &str, serial: &str, product: &str) -> io::Result<PathBuf> {
        let interface = self.root.join("sys/devices/usb1/1-1/1-1:1.0");
        fs::create_dir_all(&interface)?;
        fs::write(interface.join("bInterfaceNumber"), "00")?;
        fs::write(
            interface.join("uevent"),
            "DEVTYPE=usb_interface\nDRIVER=cdc_acm\n",
        )?;
        let parent = interface
            .parent()
            .ok_or_else(|| io::Error::other("fixture interface has no parent"))?;
        fs::write(parent.join("idVendor"), "1a86")?;
        fs::write(parent.join("idProduct"), "5722")?;
        fs::write(parent.join("serial"), serial)?;
        fs::write(parent.join("product"), product)?;
        let class = self.root.join("sys/class/tty").join(name);
        fs::create_dir_all(&class)?;
        fs::write(class.join("dev"), "166:0")?;
        symlink(&interface, class.join("device"))?;
        let tty = self.root.join("dev").join(name);
        fs::write(&tty, b"")?;
        Ok(tty)
    }

    fn session(&self, id: &str, remote: &str, state: &str) -> io::Result<()> {
        fs::write(
            self.root.join("run/systemd/sessions").join(id),
            format!(
                "UID={}\nACTIVE=1\nSTATE={state}\nREMOTE={remote}\nTYPE=wayland\n",
                nix::unistd::getuid().as_raw()
            ),
        )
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
fn selects_one_full_match() -> TestResult {
    let fixture = Fixture::new()?;
    let tty = fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor")?;
    fixture.session("1", "0", "active")?;
    match fixture.detector().detect_with_session("1")? {
        Detection::One(device) => {
            assert_eq!(device.tty, tty);
            assert_eq!(device.interface, "00");
            assert_eq!(device.driver, "cdc_acm");
            assert_eq!(device.rdev, nix::sys::stat::makedev(166, 0));
        }
        other => panic!("unexpected detection: {other:?}"),
    }
    Ok(())
}

#[test]
fn verify_accepts_the_unchanged_identity() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor")?;
    fixture.session("1", "0", "active")?;
    let Detection::One(device) = fixture.detector().detect_with_session("1")? else {
        panic!("expected one device");
    };
    fixture.detector().verify(&device)?;
    Ok(())
}

#[test]
fn verify_rejects_a_changed_serial() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor")?;
    fixture.session("1", "0", "active")?;
    let Detection::One(device) = fixture.detector().detect_with_session("1")? else {
        panic!("expected one device");
    };
    fs::write(fixture.root.join("sys/devices/usb1/1-1/serial"), "OTHER")?;
    assert!(fixture.detector().verify(&device).is_err());
    Ok(())
}

#[test]
fn ignores_the_same_usb_ids_with_another_serial() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.add_device("ttyACM0", "OTHER", "UsbMonitor")?;
    fixture.session("1", "0", "active")?;
    assert_eq!(
        fixture.detector().detect_with_session("1")?,
        Detection::None
    );
    Ok(())
}

#[test]
fn ignores_a_wrong_product_interface_or_driver() -> TestResult {
    for (file, value) in [
        ("product", "Other"),
        ("bInterfaceNumber", "01"),
        ("uevent", "DEVTYPE=usb_interface\nDRIVER=usb\n"),
    ] {
        let fixture = Fixture::new()?;
        fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor")?;
        let path = if file == "product" {
            fixture.root.join("sys/devices/usb1/1-1/product")
        } else {
            fixture.root.join("sys/devices/usb1/1-1/1-1:1.0").join(file)
        };
        fs::write(path, value)?;
        fixture.session("1", "0", "active")?;
        assert_eq!(
            fixture.detector().detect_with_session("1")?,
            Detection::None,
            "{file}"
        );
    }
    Ok(())
}

#[test]
fn reports_two_full_matches_as_ambiguous() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor")?;
    fixture.add_device("ttyACM1", "USB35INCHIPSV2", "UsbMonitor")?;
    fixture.session("1", "0", "active")?;
    assert!(matches!(
        fixture.detector().detect_with_session("1")?,
        Detection::Ambiguous(devices) if devices.len() == 2
    ));
    Ok(())
}

#[test]
fn rejects_remote_or_inactive_sessions() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor")?;
    fixture.session("remote", "1", "active")?;
    assert!(fixture.detector().detect_with_session("remote").is_err());
    fixture.session("inactive", "0", "closing")?;
    assert!(fixture.detector().detect_with_session("inactive").is_err());
    Ok(())
}

#[test]
fn no_device_is_not_an_error() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.session("1", "0", "active")?;
    assert_eq!(
        fixture.detector().detect_with_session("1")?,
        Detection::None
    );
    Ok(())
}

#[test]
fn rejects_session_paths_before_reading_logind_state() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor")?;
    fixture.session("outside", "0", "active")?;
    let sessions = fixture.root.join("run/systemd/sessions");
    let external = fixture.root.join("outside");
    fs::copy(sessions.join("outside"), &external)?;
    let absolute = external.to_str().ok_or("fixture path is not UTF-8")?;
    for session in [
        absolute,
        "../../../outside",
        "./outside",
        "outside/../outside",
        "outside/",
        "outside\\child",
        "",
        ".",
        "..",
        "bad-name",
        "bad_name",
        "not ascii é",
        "outside\n",
    ] {
        let Err(error) = fixture.detector().detect_with_session(session) else {
            return Err(format!("invalid session identifier was accepted: {session:?}").into());
        };
        assert_eq!(
            error.to_string(),
            "invalid logind session identifier",
            "{session:?}"
        );
    }
    Ok(())
}

#[test]
fn accepts_ascii_alphanumeric_session_identifiers() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.add_device("ttyACM0", "USB35INCHIPSV2", "UsbMonitor")?;
    for session in ["1", "c2", "SessionA9"] {
        fixture.session(session, "0", "active")?;
        assert!(matches!(
            fixture.detector().detect_with_session(session)?,
            Detection::One(_)
        ));
    }
    Ok(())
}

#[test]
fn real_sysfs_detection_is_read_only() {
    let detector = Detector::new();
    if Path::new("/sys/class/tty").is_dir() {
        let _ = detector.detect();
    }
}
