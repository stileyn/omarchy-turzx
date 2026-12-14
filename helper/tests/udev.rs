// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;

#[test]
fn rule_is_narrow_and_uses_uaccess() -> Result<(), Box<dyn std::error::Error>> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/udev/70-omarchy-turzx.rules");
    let rule = std::fs::read_to_string(path)?;
    assert!(rule.contains("SUBSYSTEM==\"usb\""));
    assert!(rule.contains("idVendor") && rule.contains("1a86"));
    assert!(rule.contains("idProduct") && rule.contains("5722"));
    assert!(rule.contains("ATTRS{serial}") && rule.contains("USB35INCHIPSV2"));
    assert!(rule.contains("ATTRS{bInterfaceNumber}") && rule.contains("00"));
    assert!(rule.contains("ATTRS{bInterfaceClass}") && rule.contains("02"));
    assert!(rule.contains("ATTRS{bInterfaceSubClass}") && rule.contains("02"));
    assert!(rule.contains("ATTRS{bInterfaceProtocol}") && rule.contains("01"));
    assert!(rule.contains("KERNEL==\"ttyACM[0-9]*\""));
    assert!(rule.contains("TAG+=\"uaccess\""));
    assert!(!rule.contains("MODE=\"0666\""));
    assert!(!rule.contains("KERNEL==\"ttyACM*\""));
    assert!(!rule.contains("ttyUSB"));
    Ok(())
}
