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

The helper uses an exclusive `flock` on the opened tty and sets the kernel
`TIOCEXCL` flag, so another open of the same tty fails with `EBUSY`. On drop it
clears exclusivity with `TIOCNXCL` before closing the descriptor, so a
completed, failed or timed-out run never leaves the tty exclusive. The drain
shares the opened descriptor. A timed-out drain flushes the output queue, gives
the worker a short grace period and returns without waiting indefinitely for a
hung worker. The helper closes the port on every error, so the CLI releases the
port when it exits. A second helper instance does not send commands while the
first owns the port.

After opening and before applying any terminal settings, `fstat` must match the
tty device number read from sysfs; a replacement between discovery and open is
rejected without reconfiguring the wrong device. Immediately after opening and
before applying terminal settings, the helper also re-reads all D1 sysfs fields
for that tty and compares the full USB identity with the discovery result before
sending HELLO. A third-party process that already holds a descriptor is
reported as busy if it prevents the open.

The repository ships a narrow udev rule for the target only:

```text
packaging/udev/70-omarchy-turzx.rules
```

The USB rule matches the device itself by `ATTR` vendor, product and serial
and sets `ID_MM_DEVICE_IGNORE` only on that device. The tty rule uses the
tty's own udev identity properties `ID_VENDOR_ID`, `ID_MODEL_ID`,
`ID_SERIAL_SHORT`, `ID_USB_INTERFACE_NUM`, `ID_USB_DRIVER` and `ID_MODEL`, so
its VID/PID and other conditions are not assembled from different parents. It
adds `TAG+="uaccess"` instead of world-writable permissions, so the active
local user receives the ACL. Do not change group membership or permissions of
other serial ports.

Administrator installation and rollback are separate actions:

First check the rule against the real sysfs without installing it. The target
must gain `uaccess`; a control tty must not:

```sh
udevadm test -D packaging/udev /sys/class/tty/ttyACM0
udevadm test -D packaging/udev /sys/class/tty/ttyS0
udevadm verify packaging/udev/70-omarchy-turzx.rules
```

Then install the rule and trigger only the selected target path, not the whole
tty subsystem:

```sh
sudo install -m 0644 packaging/udev/70-omarchy-turzx.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger --action=add /sys/class/tty/ttyACM0
```

Rollback removes `/etc/udev/rules.d/70-omarchy-turzx.rules`, reloads udev and
triggers the same target path with `--action=change`. Removing the rule does not
revoke an already granted `uaccess` ACL, so delete the rule first and remove the
extended ACL on that target explicitly:

```sh
sudo rm /etc/udev/rules.d/70-omarchy-turzx.rules
sudo udevadm control --reload-rules
sudo udevadm trigger --action=change /sys/class/tty/ttyACM0
sudo setfacl -x u:"$USER" /dev/ttyACM0
sudo setfacl -b /dev/ttyACM0
```

`setfacl -x` removes the named user entry, and `setfacl -b` removes the
remaining extended ACL while keeping the base `root:uucp` mode. Both must
target only `/dev/ttyACM0`. Replace `ttyACM0` with the currently selected name
if it changed. After rollback, `getfacl -p /dev/ttyACM0` must show only the base
owner, group and other entries. The helper never asks the shell for privileges.

## Serial Protocol

The serial parameters are 115200 baud, 8 data bits, no parity, 1 stop bit and
hardware RTS/CTS flow control.

The helper applies 115200 8N1 and RTS/CTS explicitly, including clearing a
previous parity, stop-bit or word-size setting. HELLO first discards stale input,
then sends six bytes `0x45` and reads six bytes. The first response byte must
arrive within one second. Once a response has started, it may complete within
the six-second operation deadline as long as every next byte arrives within one
second. Input that arrived before the request is discarded, so an earlier or
stale response cannot be mistaken for the answer to this HELLO. If the first
byte has not arrived after one second, the helper records the documented Turing
silence mode.

| Response | Meaning |
| --- | --- |
| six `0x01` | UsbMonitor 3.5" |
| six `0x02` or `0x03` | 5" or 7", rejected |
| silence | documented original Turing 3.5" mode, only after exact D1 validation |
| short or unknown | rejected; do not reset automatically |

The six-byte command layout carries the rectangle and command. Orientation uses
a 16-byte command; 0°/90°/180°/270° map to portrait/landscape/reverse-portrait/
reverse-landscape. The host renders portrait for 0°/180° and landscape for
90°. For 270° it pre-rotates the landscape frame by 180°, because the panel's
reverse-landscape command does not compensate for the stand; this was confirmed
on the physical display. The orientation command still applies the mounting.
Brightness is validated before the port is opened or any byte is written, then
inverted (`0` brightest, `255` darkest)
with the same truncation as the reference encoder. Frames are RGB565
little-endian, sent after a rectangle header in chunks of `panel_width * 8`
bytes. The header and payload are written separately, and short writes are
completed or fail explicitly. A frame has a six-second operation deadline and
aborts after one second without write progress. Completion waits for `tcdrain`
under a one-second drain deadline. On expiry the output queue is flushed, the
worker gets a 100 ms grace period and the call returns without waiting
indefinitely for a hung worker. The worker shares the opened descriptor instead
of duplicating it.
Read operations require the first byte within one second.

## Control Image and Limits

The control image is a single deterministic `omarchy` frame. It is rendered
from the fixed metrics snapshot and passed through the same RGB565 encoder used
by the preview. The `push` command detects and rechecks the target immediately
before opening it; `--dry-run` renders and reports the selected port without
opening it. No sensor polling, profile, QML or package installation is included.

The simulator and pseudo-terminal tests cover selection, delayed and stale
HELLO responses, unknown responses, kernel exclusivity, a wrong descriptor
before configuration, explicit 8N1, invalid brightness before writes, the
six-second frame deadline, one-second progress, one-second draining with a hung
worker, RGB565 bytes, single-application rotation, post-open USB identity
changes, two consecutive runs after success, port release after a HELLO error or
timeout, and the narrow udev match. A physical
write requires the udev ACL or equivalent permission for the active user.
Without that access the helper reports the permission failure and leaves the
device untouched.
