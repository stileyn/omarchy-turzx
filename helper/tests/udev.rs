// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;

#[test]
fn rule_is_narrow_and_uses_uaccess() -> Result<(), Box<dyn std::error::Error>> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/udev/70-omarchy-turzx.rules");
    let rule = std::fs::read_to_string(path)?;
    assert!(rule.contains("idVendor") && rule.contains("1a86"));
    assert!(rule.contains("idProduct") && rule.contains("5722"));
    assert!(rule.contains("ID_SERIAL_SHORT") && rule.contains("USB35INCHIPSV2"));
    assert!(rule.contains("ID_USB_INTERFACE_NUM") && rule.contains("00"));
    assert!(rule.contains("ID_USB_DRIVER") && rule.contains("cdc_acm"));
    assert!(rule.contains("TAG+=\"uaccess\""));
    assert!(!rule.contains("MODE=\"0666\""));
    assert!(!rule.contains("ttyUSB"));
    Ok(())
}
