# TURZX Device and Serial Transport

This milestone selects one compatible TURZX, opens it only after validating
the local session, and sends one control frame over the Revision A CDC serial
protocol. It does not start continuous sensor sampling.

## Device Identity

The target is a Turing UsbMonitor 3.5" Revision A:

| Field | Required value |
| --- | --- |
| USB vendor/product | `1a86:5722` |
| USB serial | `USB35INCHIPSV2` |
| USB product | `UsbMonitor` |
| Interface | CDC ACM interface `00`, driver `cdc_acm` |
| Display | 320 × 480, portrait or landscape orientation |

`/dev/serial/by-id` is useful for diagnostics but is not sufficient for
selection: the tty number can change and another device may share VID/PID.
Discovery reads the sysfs parent, interface number, driver, product and serial.
A device that shares VID/PID but has another serial is ignored.

The helper requires an active local logind session of the same user. The
session must be active, local and a display session. A missing session or an
ambiguous session blocks writes.

Exactly one full match is selected. Zero matches wait for a later check; two or
more full matches are reported as ambiguous and no bytes are written. The
device and its sysfs identity are checked again immediately before the port is
opened.

## Ownership and Access

The helper uses an exclusive `flock` on the opened tty and closes it on every
error. A second helper instance does not send commands while the first owns the
port. After opening, `fstat` must match the tty device number read from sysfs;
a replacement between discovery and open is rejected. A third-party process that
already holds a descriptor is reported as busy if it prevents the open.

The repository ships a narrow udev rule for the target only:

```text
packaging/udev/70-omarchy-turzx.rules
```

It uses `TAG+="uaccess"` instead of world-writable permissions, so the active
local user receives the ACL. Do not change group membership or permissions of
other serial ports.

Administrator installation and rollback are separate actions:

```sh
sudo udevadm verify packaging/udev/70-omarchy-turzx.rules
sudo install -m 0644 packaging/udev/70-omarchy-turzx.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=tty
```

Rollback removes `/etc/udev/rules.d/70-omarchy-turzx.rules`, reloads udev and
triggers the tty subsystem again. The helper never asks the shell for
privileges.

## Serial Protocol

The serial parameters are 115200 baud, 8 data bits, no parity, 1 stop bit and
hardware RTS/CTS flow control.

HELLO sends six bytes `0x45` and reads six bytes with a one-second timeout:

| Response | Meaning |
| --- | --- |
| six `0x01` | UsbMonitor 3.5" |
| six `0x02` or `0x03` | 5" or 7", rejected |
| silence | documented original Turing 3.5" mode, only after exact D1 validation |
| short or unknown | rejected; do not reset automatically |

The six-byte command layout carries the rectangle and command. Orientation uses
a 16-byte command; 0°/90°/180°/270° map to portrait/landscape/reverse-portrait/
reverse-landscape. Brightness is inverted (`0` brightest, `255` darkest) and
uses the same truncation as the reference encoder. Frames are RGB565
little-endian, sent after a rectangle header in chunks of `panel_width * 8`
bytes. The header and payload are written separately, and short writes are
completed or fail explicitly. Read operations use a one-second deadline and a
full frame a six-second write deadline. The frame waits for `tcdrain` so the
output queue has reached the device before it is reported successful.

## Control Image and Limits

The control image is a single deterministic `omarchy` frame. It is rendered
from the fixed metrics snapshot and passed through the same RGB565 encoder used
by the preview. The `push` command detects and rechecks the target immediately
before opening it; `--dry-run` renders and reports the selected port without
opening it. No sensor polling, profile, QML or package installation is included.

The simulator and pseudo-terminal tests cover selection, HELLO variants,
unknown responses, busy ownership, short writes, timeouts, RGB565 bytes and
rectangle bounds. A physical write requires the udev ACL or equivalent
permission for the active user. Without that access the helper reports the
permission failure and leaves the device untouched.
