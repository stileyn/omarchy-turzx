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
`XDG_SESSION_ID` must be a nonempty ASCII alphanumeric identifier, matching
systemd's session identifier validation. Paths, separators and other characters
are rejected before reading the session file or accessing any device.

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

Before installation, stop every sender and record the selected device identity,
device-node identity and complete numeric ACL, including its mask. Keep the
device connected and the active session unchanged until rollback completes.
Stop on any command failure. These snapshots are private local state:

```sh
turzx_device=/dev/ttyACM0
turzx_devpath="$(udevadm info --query=path --name="$turzx_device")" || exit 1
if [[ "$turzx_devpath" != /devices/* ]] ||
   [[ ! -d "/sys$turzx_devpath" ]] ||
   [[ "$(readlink --canonicalize-existing \
      "/sys/class/tty/${turzx_device##*/}")" != "/sys$turzx_devpath" ]]; then
  printf '%s\n' 'Invalid or changed target sysfs path; stop.' >&2
  exit 1
fi
turzx_sysfs="/sys$turzx_devpath"
turzx_access_state="$(mktemp -d "${XDG_RUNTIME_DIR:?}/turzx-access.XXXXXX")"
turzx_identity_keys=DEVPATH,ID_VENDOR_ID,ID_MODEL_ID,ID_SERIAL_SHORT
turzx_identity_keys+=,ID_USB_INTERFACE_NUM,ID_USB_DRIVER,ID_MODEL
udevadm info --query=property --property="$turzx_identity_keys" \
  --name="$turzx_device" > "$turzx_access_state/identity.before"
stat --format='%d:%i:%t:%T:%u:%g' -- "$turzx_device" \
  > "$turzx_access_state/node.before"
getfacl --omit-header --numeric --no-effective -- "$turzx_device" \
  > "$turzx_access_state/acl.before"
getfacl --absolute-names --numeric /dev/ttyS0 \
  > "$turzx_access_state/control.before"
```

The examples use Bash. Confirm every required identity field against the table
above; a saved pathname alone does not identify a TURZX. Choose an unrelated
control tty that exists on the host. Installation and rollback require separate
administrator authorization; the helper never requests privileges.

Do not overwrite an existing rule with the same name, even if its contents
match. The GNU `cp` option below fails rather than replacing an existing file,
directory or symbolic link. Stop for administrator review if the name exists.
Install the rule and wait for the event on only the selected target path:

```sh
if ! sudo cp --update=none-fail --no-target-directory \
    packaging/udev/70-omarchy-turzx.rules \
    /etc/udev/rules.d/70-omarchy-turzx.rules; then
  printf '%s\n' 'Rule was not installed; stop.' >&2
  exit 1
fi
sudo chmod 0644 /etc/udev/rules.d/70-omarchy-turzx.rules || exit 1
sudo udevadm control --reload-rules
sudo udevadm trigger --action=add --settle "$turzx_sysfs"
getfacl --omit-header --numeric --no-effective -- "$turzx_device" \
  > "$turzx_access_state/acl.granted"
diff -u "$turzx_access_state/acl.before" "$turzx_access_state/acl.granted"
```

For `diff`, exit status 1 reports the expected ACL difference; 0 means no
difference and a status greater than 1 is an error. Review the diff: only the
active user's entry and the effective mask may change. Confirm the control tty
is unchanged. If other entries changed, stop and reconcile that change before
running the helper.

For rollback, stop every sender and recheck all identity fields, the sysfs path,
and the node identity against the snapshots before triggering an event. If the
tty number changed or the device reconnected, rediscover and validate the target
again; do not apply the old ACL to a replacement node. Remove the installed rule
first, reload udev and wait for only the verified target's event:

```sh
sudo rm /etc/udev/rules.d/70-omarchy-turzx.rules
sudo udevadm control --reload-rules
sudo udevadm trigger --action=change --settle "$turzx_sysfs"
udevadm info --query=property --property="$turzx_identity_keys" \
  --name="$turzx_device" > "$turzx_access_state/identity.current"
stat --format='%d:%i:%t:%T:%u:%g' -- "$turzx_device" \
  > "$turzx_access_state/node.current"
getfacl --omit-header --numeric --no-effective -- "$turzx_device" \
  > "$turzx_access_state/acl.current"
```

Removing the rule can leave the granted ACL. Restore the original entries and
mask only if the device and node are unchanged and the current ACL exactly
matches the recorded grant. An ACL already equal to the original needs no
write; an unexpected change needs administrator review:

```sh
if ! cmp -s "$turzx_access_state/identity.before" \
    "$turzx_access_state/identity.current" ||
   ! cmp -s "$turzx_access_state/node.before" \
    "$turzx_access_state/node.current"; then
  printf '%s\n' 'Device changed; do not restore this snapshot.' >&2
elif cmp -s "$turzx_access_state/acl.before" \
    "$turzx_access_state/acl.current"; then
  printf '%s\n' 'Original ACL already restored.'
elif cmp -s "$turzx_access_state/acl.granted" \
    "$turzx_access_state/acl.current"; then
  sudo setfacl --no-mask --set-file="$turzx_access_state/acl.before" \
    -- "$turzx_device"
else
  printf '%s\n' 'ACL changed; reconcile only the added access.' >&2
fi
getfacl --omit-header --numeric --no-effective -- "$turzx_device" \
  > "$turzx_access_state/acl.final"
cmp "$turzx_access_state/acl.before" "$turzx_access_state/acl.final"
getfacl --absolute-names --numeric /dev/ttyS0 \
  > "$turzx_access_state/control.final"
cmp "$turzx_access_state/control.before" "$turzx_access_state/control.final"
```

Do not delete all extended ACLs or blindly delete the current user's entry:
either may have existed before installation. `--no-mask --set-file` preserves
the saved effective mask as well as named user and group entries. It is safe
here only under the identity and unchanged-grant checks above, with no
concurrent device, session or permission changes. If those conditions cannot be
maintained, leave permissions untouched for administrator reconciliation.
Keep the snapshots until both comparisons pass and the rule is absent.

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

The byte reference is USB-monitor-controller revision
[`0ad0a61fe9cf5d98b8aebab9076cb4ce93f7ac8f`](https://github.com/zx97/usb-monitor-controller/blob/0ad0a61fe9cf5d98b8aebab9076cb4ce93f7ac8f/src/drivers/rev_a.cpp).
The six-byte command layout carries the inclusive rectangle and command.
Orientation uses a 16-byte command, with `0x79` at byte 5, mode at byte 6,
big-endian width and height at bytes 7–10, and zeros elsewhere:

| Rotation | Mode byte | Frame size |
| --- | --- | --- |
| 0° | 100, portrait | 320 × 480 |
| 90° | 102, landscape | 480 × 320 |
| 180° | 101, reverse portrait | 320 × 480 |
| 270° | 103, reverse landscape | 480 × 320 |

The host sends the same base portrait pixels for 0°/180° and the same base
landscape pixels for 90°/270°. The display performs the rotation; the stand's
position is handled by choosing an angle. Preview rendering models the display
by turning the base image by 180° for 180° and 270°. Independent byte examples
and simulated panel rotation must match the complete quantized preview. A
successful write alone does not confirm the physical orientation.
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

## Continuous Output Contract

The `stream` command outputs real local readings. It accepts the resource root,
rotation and brightness and displays the built-in Omarchy layout. The defaults
are 90° and 50 %. The existing deterministic previews and single-frame `push`
command keep their contracts. Profiles, the panel
interface and package installation belong to later milestones.

### Metrics and Missing Readings

Each snapshot carries its sample time, selected GPU source and an independent
optional value for every reading. A measured zero stays zero. Missing,
unsupported or failed readings display `--` and clear their graphs; previous
values are not reused after a source disappears. GPU usage, memory and
temperature always refer to the same selected card, and temperature can be
unavailable while its other readings remain valid.

| Reading | Source and calculation | Interval |
| --- | --- | --- |
| CPU usage | Difference of aggregate `/proc/stat` counters without counting guest time twice | 1 second |
| RAM usage | `(MemTotal - MemAvailable) / MemTotal` | 1 second |
| Home filesystem | Used blocks divided by total blocks from `statvfs` for the home directory | 5 seconds |
| CPU temperature | Labelled hwmon source, preferring k10temp Tctl when present | 5 seconds |
| GPU usage and memory | Active NVIDIA through optional NVML, otherwise available AMD DRM data | 1 second |
| GPU temperature | hwmon or NVML for the selected active card | 5 seconds |

Sizes are stored in bytes, temperatures in degrees Celsius, and percentages
in the inclusive range 0–100. The first CPU sample is unavailable until two
valid counter snapshots exist. Counter reset, suspend and a source change
discard the corresponding history. Sampling uses independent monotonic
deadlines; the duration of a USB write does not extend an interval.

A suspended discrete GPU is skipped before NVML initialization or device
queries. A missing NVML library is an ordinary unavailable source. Monitoring
must not keep a discrete card awake just to obtain its readings. The displayed
GPU label identifies the selected source.

### Transfer and Reconnection

The sender owns the tty in one worker. Sampling and rendering publish one
replaceable latest frame while one frame is being transmitted. Newer readings
replace a waiting frame, so a slow link cannot accumulate a playback queue.
Connection cancellation is a retained queue item, so cancellation arriving before
a worker starts waiting still closes its previous tty. Termination closes the
event receiver before joining sources; full event queues cannot block shutdown.

On a new connection the helper revalidates the device and active local session,
performs HELLO, applies screen-on, orientation and brightness, and sends the
latest full frame. Afterwards it compares RGB565 pixels against the last
successfully transmitted image and sends only changed rectangles. Repeating an
unchanged snapshot sends no bitmap data. Changes are grouped into 16×8-pixel
tiles and merged into adjacent rectangles. All regions and their drains share
one six-second frame deadline. Shorter text clears the previous
digits because each comparison uses a fully rendered frame.

Rectangle coordinates are logical layout coordinates with inclusive final
pixels. Opposite orientations use identical rectangle headers and payloads;
the display performs the rotation. The steady Omarchy layout targets at most
40,000 changed pixels per second. The initial full frame is outside that
steady-state budget.

USB, session and resume events trigger re-identification. Temporary transport
errors close the link, discard partial output and retry after 1, 2, 4 and then
8 seconds. Retry history resets only after a complete frame, including its
drains; HELLO alone does not reset it. Connection, resume and explicit retry
events bypass that delay.
Permission and compatibility errors wait for conditions to change. Missing,
ambiguous or inactive devices stop sensor sampling; only event subscriptions
remain active. Resume resets CPU deltas even if the tty name did not change.
Removal of the selected tty invalidates the connection even when a queued add
event has already reused its name and device number. Removing an unrelated tty
preserves the current connection. A resume signal also invalidates the baseline
when its preceding suspend signal was missed.

A reconnect never continues a partially transmitted frame. It revalidates the
connection and sends the newest full image instead of queued intermediate
images. On the target stand the first full image must return within 10 seconds
of port readiness and an active local session. Program success is recorded only
after the whole image has drained.

Verification uses fixed counters and clocks, independent optional readings,
GPU awake/asleep fixtures, pseudo-terminals and deliberately slow or interrupted
links. Hardware checks compare readings with their Linux sources and confirm
GPU sleep, USB reconnect, session changes and resume separately from simulation.

Run the stream as the active user after granting device access:

```sh
cargo run --locked --release --manifest-path helper/Cargo.toml -- \
  stream --resources helper/resources --rotation 90 --brightness 50
```

Stop with Ctrl+C or SIGTERM. The command releases the tty without saving a
profile. Its final summary separates full frames from changed frames and gives
completed bitmap bytes, replaced waiting frames, maximum sample-to-completion
latency and elapsed time. Control commands and incomplete writes are outside
those bitmap totals. Record initial frames separately when calculating steady
traffic. Idle time does not accumulate extra bandwidth credit.

Linux builds need `pkg-config`, libudev and D-Bus development libraries in
addition to the Rust toolchain. CI installs `libudev-dev`, `libdbus-1-dev` and
`pkg-config` on its Ubuntu runner. Runtime operation needs libudev and libdbus;
NVIDIA's NVML library is optional and is never bundled.

### Hardware Smoke Test

On December 19, 2026, a Release build ran the built-in layout at 90° and 50 %
brightness for 45.055 seconds on one Linux stand. It completed one initial
307,206-byte bitmap and 39 changed updates totalling 190,880 bytes, with no
reported serial error or replaced waiting frame. Changed traffic averaged
4.24 kB/s and 0.87 updates/s over the whole trial; the initial bitmap is counted
separately. Maximum sample-to-completion latency was 1.947 seconds, including
the initial image. SIGTERM stopped the helper and released its port.

Child CPU time measured immediately around the helper process was 0.984 seconds,
about 2.18 % of one core over the trial. One-second samples of its own
`/proc/<pid>/status` and `smaps_rollup` gave median RSS 14.37 MiB and median PSS
9.53 MiB; maximum sampled RSS was 35.53 MiB and maximum PSS 30.68 MiB. These
figures include startup and are measurements of this stand, without a matched
Python or shell-overhead comparison.

The temporary target rule was removed after the test. The complete original
ACLs of the target and an unrelated serial port, node identities and groups
were verified unchanged; no process retained the target port. Before access was
granted, a separate run waited on one permission error, wrote zero bitmap bytes
and stopped on SIGTERM.

A separate 15-sample sensor probe selected NVIDIA, which was active before and
after every sample. This does not verify that sampling permits the card to
enter sleep. Physical cable reconnect,
session switching and suspend/resume also remain outstanding. Their automated
fixtures and pseudo-terminal results are separate from physical acceptance.
Visual acceptance of the live screen remains outstanding.
