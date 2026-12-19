# Rust Helper

The helper is a Cargo package that becomes the single user process behind
the Omarchy plugin. It provides the local theme catalogue, deterministic PNG
previews and a `push` command that sends one control frame to a detected TURZX.
The catalogue and preview paths do not open a serial port or collect sensors.
The helper does not start a service or use the network.

## Host Metrics

The host sampler accepts an explicit monotonic clock and a wall clock. CPU and
RAM update at most once per second; CPU temperature and the home filesystem
update at most once every five seconds. Missed intervals are skipped. Resetting
after sleep clears the CPU history and starts fresh sampling deadlines. A CPU
percentage needs two valid counter snapshots; an unreadable or reset counter
clears the previous interval instead of producing a stale percentage.

`procfs` reads typed `/proc/stat` and `/proc/meminfo` records. CPU utilization
uses the changes in user, nice, system, idle, iowait, irq, softirq and steal;
guest counters are already included in user/nice and are not added again. RAM
uses `MemTotal - MemAvailable`. Missing `MemAvailable` is unavailable data,
without an estimate from cache or free memory. CPU frequency is the mean of
readable cpufreq policy `scaling_cur_freq` values, converted from kHz to MHz.

CPU temperature comes from a CPU hwmon driver (`k10temp`, `zenpower` or
`coretemp`), preferring Tctl, then Tdie, package and core labels. An ACPI sensor
is not substituted. A faulted, disabled, missing or malformed temperature is
unavailable. The filesystem containing the supplied home directory is measured
with `statvfs`: used space is total minus free blocks, while free space reports
blocks available to the user. Reserved blocks therefore need not make used and
available space add up to the total.

Snapshots store bytes and degrees Celsius with independent optional values;
zero is a measurement. They carry monotonic sampling times. Renderers keep their
existing display units and draw `--` for unavailable fields. Calendar fields
use Jiff and the system time zone; failure leaves those fields unavailable.
Fixtures replace the proc/sysfs roots and clocks without reading host sensors.
The `stream` command combines these APIs with event subscriptions and a
bounded serial sender; catalogue and preview commands keep using fixed inputs.

## GPU Metrics

GPU selection inspects DRM devices in a stable PCI order, preferring an active
NVIDIA device with working NVML, then an active AMD device. The device's
`power/runtime_status` must say `active` before NVML initialization or sensor
reads. Suspended or unknown states are skipped. Missing NVML falls back to AMD;
GPU values always belong to one selected device. A source change drops the
cached temperature immediately.

NVIDIA readings use `nvml-wrapper` and lazy `nvmlInit_v2`, which does not
enumerate devices during initialization. The same runtime power state is
checked again before obtaining the selected PCI handle; a card that suspended
during initialization is skipped. No device-index scan is performed. The NVML
handle is released after each sample. Utilization, memory and temperature
can fail independently. AMD uses `gpu_busy_percent`, VRAM byte counts and its
own hwmon temperature. Fast readings are limited to one sample per second and
temperature to one per five seconds. Fixtures verify that suspended NVIDIA
causes no NVML call. Hardware power behaviour requires separate observation;
an active-state check alone does not prove that repeated queries permit sleep.

The strict duplicate-dependency checks retain two narrow exceptions.
`syn` 2.0.119 is required by `nvml-wrapper` 0.13.0 through
`wrapcenum-derive`/`darling` and
`thiserror-impl`, while `serde_derive` requires `syn` 3. Clippy permits only that
crate name; cargo-deny skips only the exact old version for duplicate detection.
Both versions still receive security and license checks. Remove both exceptions
when the NVML wrapper's macros support `syn` 3; no dependency subtree is skipped.

A second duplicate exception covers `windows-sys`: `udev` 0.9.3 requires
the locked `io-lifetimes` 1.0.11, whose `cfg(windows)` dependency is
`windows-sys` 0.48.0, while dbus/errno/rustix resolve to the locked 0.61.2.
Neither version is in the Linux runtime.
Clippy permits that crate name and cargo-deny skips only 0.48.0 for duplicate
detection; security and license checks still cover both. Remove this exception
when the udev/io-lifetimes chain supports the compatible newer Windows bindings.

## Catalogue Contract

`resources/catalog.yaml` is the complete list of installed themes. Each entry
has a stable `id`, one relative `directory` and a display `title`. The helper
does not discover themes by scanning directories. Adding a file outside this
manifest cannot add it to the gallery.

The first catalogue contains `demo`, `classic-blue` and `simple-blue`. They
are copied without changes from USB-monitor-controller revision
`0ad0a61fe9cf5d98b8aebab9076cb4ce93f7ac8f`; every directory keeps an
`ORIGIN.md` with the upstream path, author and license.

For each entry the helper reports either a summary or the first validation
failure. A failed theme remains in the catalogue result so the gallery can show
its name and reason while other themes stay usable. The summary includes the
author, display size, orientation and counts of images, static texts and
metric views.

## Preview Contract

`tests/fixtures/demo-metrics.yaml` fixes the input frame: display size,
orientation, timestamp, CPU, GPU, memory and disk values. The renderer consumes
only this snapshot, the validated theme layout and packaged resources. It does
not call the sensor code, open a serial port or follow links outside the theme
and font roots.

The output is an in-memory 320 × 480 RGB frame. Static background images and
static text are drawn first, then metric text and graphs in theme order. Text
uses the packaged font, size, colour, anchor and optional background image.
Percentages use integer rounding; temperatures use whole degrees; frequency uses
two decimals in GHz; memory uses MiB; disk uses decimal gigabytes. An
unavailable metric renders `--` without a unit instead of reusing stale data.
`MEMORY.VIRTUAL.USED` is drawn when the theme enables it. A progress bar is
empty at 0 %, uses `floor(fraction * width)` otherwise and fills completely at
100 %.

Preview rendering is limited to the documented catalogue subset. A missing
font, image or required field, or an unsupported view, leaves the theme
unavailable with its validation reason. Catalogue validation decodes PNG content,
and the renderer rechecks each image against its declared size; text and graph
backgrounds must be 320 × 480. The renderer does not fall back to another theme
and does not write into the theme directory. The `preview` command refuses an
output path inside the packaged resources. PNG output is written to a temporary
file, finished through the encoder, and renamed; a failed write removes the
temporary file.

## Reference Comparison

The fixed PNG files in `tests/reference/` are independent inputs. They are never
regenerated from the renderer under test. `verify` fails on any differing pixel
and reports the total and how many differences lie outside text boxes. No
difference is treated as success.

The references were produced with FreeType 2.15.0. The bundled 2.13.2 toolchain
can change glyph antialiasing, and `classic-blue` now draws the corrected
`MEMORY.VIRTUAL.USED` value. Those findings must be resolved by the reference
review; they are not recorded as an accepted baseline, and the reference files
are never rewritten from the renderer output.

## Approved Frames

The architect visually approved the three current frames at revision
`e04aa6adaf29c27e2fdc1e1ec7593dae3016a7f0`. The regression test pins the
SHA-256 of their decoded RGB bytes:

| Theme | SHA-256 |
| --- | --- |
| `demo` | `e77915c20354b85b705ede382031ce326bcd645d2ea127bc737fe21cdb3d5ff4` |
| `classic-blue` | `9b15d09eb76d607eb3b94b3a5c5d3985224d3cb8524c171ea8c842c201fabfdc` |
| `simple-blue` | `243b0d62783c3ed5f95e3245b5e4586a6bda6035b53354690e2554d8793124e5` |

These are approved frames, not replacements for the independent reference
PNGs. The original references remain the migration inputs and are never
rewritten from the renderer output.

The architect visually approved the four current Omarchy frames with CPU/GPU
temperatures and the GPU source on December 19, 2026. Their decoded RGB hashes are
pinned in the same regression test:

| Rotation | SHA-256 |
| --- | --- |
| 0° | `76ac986bdba384f3f2d527551af6f50fa83efecf03a92606a3a06140b3a62d94` |
| 90° | `a539ecd67024ef1cf9487455839ffa4dea0608cc6733d27db360fbd00e55cd36` |
| 180° | `e5dd239b7abd0d552a7c1f15fd8e7d073379ddc0d80272d165b4160ed1e6b243` |
| 270° | `bb1fc9626633c90db010e9a19982b67f002786b1c50ffaf43c7dcc30d13cf0b6` |

## Omarchy Theme

`omarchy` is a built-in catalogue entry, not a theme directory. It uses the
same frozen metrics as the preview and draws four rows in portrait 320 × 480 or
a 2×2 grid in landscape 480 × 320. Rotations 0° and 180° use portrait;
90° and 270° use landscape. Portrait catalogue themes accept only 0° and 180°;
90° and 270° are rejected instead of being cropped. The layout is generated
from the palette, so no raster background is read or overwritten. CPU and GPU
show temperatures independently of utilization. GPU also labels its selected
AMD or NVIDIA source; an unavailable field displays `--`.

The built-in font is resolved through the pinned `FontIndex`; a missing,
modified or substituted `RobotoMono-Regular.ttf` fails both the catalogue entry
and the preview with its checksum reason.

For device access, discovery requires the exact sysfs identity and an active
local session. The opened tty is locked with `flock` and kernel `TIOCEXCL`, and
`fstat` checks the device number before any terminal settings are applied.
Dropping the link clears exclusivity with `TIOCNXCL`, so the next run can open
the port even if an old descriptor lingered. After opening and before applying
terminal settings, all D1 sysfs fields are re-read and compared with the
selected USB identity, then HELLO is sent. The udev rule matches the USB device
itself for the ModemManager ignore flag and uses the tty's own
`ID_VENDOR_ID`, `ID_MODEL_ID`, `ID_SERIAL_SHORT`, `ID_USB_INTERFACE_NUM`,
`ID_USB_DRIVER` and `ID_MODEL` properties for `uaccess`, so VID/PID and other
conditions are not taken from different parents.
Verify with `udevadm test -D packaging/udev /sys/class/tty/ttyACM0`; install and
rollback trigger only that target path. Rollback deletes the rule first;
removing it can leave an existing `uaccess` ACL. Follow the
[access rollback procedure](../docs/turzx-transport.md#ownership-and-access):
save the original ACL and mask, verify the device and unchanged grant before
restoring it, and preserve pre-existing user and group access. HELLO
discards stale input, waits up to one second for the first byte, and completes a
started response within six seconds with one second of progress at most.
Silence is accepted only after exact D1 validation; short, unknown and non-3.5
responses are errors. The port is configured explicitly for 115200 8N1 with
RTS/CTS. A frame has a six-second overall deadline and aborts after one second
without progress. Completion waits for `tcdrain` with a one-second limit. A
timed-out drain flushes the queue, gives the worker a short grace and returns
without waiting indefinitely for a hung worker; the descriptor is shared, not
duplicated. Brightness is validated before the port is opened. The host layout
is portrait for 0°/180° and landscape for 90°/270°, with identical transmitted
pixels within each pair. The display performs the selected rotation, matching
USB-monitor-controller revision `0ad0a61`; the preview models that rotation
locally. Physical orientation still requires visual confirmation on the panel.

Palette modes:

- **original** — fixed background, text and accent colours;
- **manual** — strict `#RRGGBB` values; invalid input or text/background contrast
  below 4.5:1 after RGB565 quantization is an error;
- **system** — background, foreground and accent from Omarchy; a failing text
  pair falls back to the more readable of white and black.

Contrast is calculated from quantized RGB565 values with the sRGB relative
luminance formula. The frame is generated in memory and can be rotated through
0, 90, 180 and 270 degrees for tests and previews.

The preview frame is then quantized exactly as the Rev A RGB565 stream does
(`R` and `B` keep five bits, `G` keeps six) and encoded as little-endian pairs.
A separate decoder reconstructs RGB pixels from those bytes without calling the
encoder. The decoded frame must equal the preview after the same quantization at
every pixel. This check stays in memory; it does not open a device.

## Supported Resources

The supported theme subset covers the three accepted layouts:

- a 320 × 480 portrait background;
- static PNG images referenced by `PATH`;
- static text with local fonts, colours and optional background images;
- CPU, GPU, memory, disk and date sections with `TEXT` and `GRAPH` views.

The following are rejected with an explicit reason:

- unknown YAML fields, unsupported sections or views such as `RADIAL`,
  `LINE_GRAPH`, `NET`, `CUSTOM`, `WEATHER` and `PING`;
- missing images or fonts, an unexpected image size, or an image that is larger
  than its declared rectangle;
- absolute paths, `..` components, symbolic links, network URLs and files
  outside the packaged theme and font roots;
- invalid colours, negative coordinates, rectangles outside 320 × 480 and
  intervals outside 0–3600 seconds;
- more than 64 catalogue entries, more than 256 metric views, a theme YAML
  larger than 64 KiB, an image larger than 4 MiB or a font larger than 8 MiB;
- a font whose path is not listed in `resources/fonts.yaml` or whose SHA-256
  does not match the pinned value.

Examples that must stay rejected:

- `Terminal` requires `geforce/GeForce-Bold.ttf`, which has no verified license
  file and is not packaged;
- the `Simple*Gauge` themes use `RADIAL.BAR_DECORATION`, which this milestone
  does not support, and place text at a negative X coordinate.

The complete selection record is in `resources/THEME_SELECTION.md`.
Reference PNG files stay in `tests/reference/` for the next milestone; this
milestone does not claim to reproduce them. The fixed demo metrics and
timestamp used by those references are recorded in
`tests/fixtures/demo-metrics.yaml`.

## Library Choice

The pinned `tsm-core` revision `b104593ce38157b7ea135981d13f372b0a6ccf3a`
was built in isolation. It is not used:

- it reads `themes/default.yaml` on every load and fails for this catalogue;
- with an empty `default.yaml` it accepts `X: "not-a-number"` because values
  are parsed leniently, which is incompatible with the catalogue contract;
- the crate compiles an application `config.yaml` from the repository root via
  `include_str!` and resolves resource paths through process environment and
  executable ancestors.

`tsm-monitor::preview` was also reviewed at the same revision. It compiles, but
it drives the full monitor and simulated display stack, adds sensor, serial and
network dependencies, and rasterizes text with `ab_glyph`. The preserved
references were produced with FreeType. The preview therefore keeps a small
renderer over the validated catalogue subset and uses FreeType for text instead
of importing the TSM engine.

`serde_yaml_ng` was also rejected: `cargo audit` reports its
`unsafe-libyaml` dependency as unmaintained (RUSTSEC-2024-0449). The helper
therefore uses the maintained `serde-saphyr` parser directly:

| Crate | Version | License | Role |
| --- | --- | --- | --- |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | Typed catalogue, font manifest and theme subset |
| `serde-saphyr` | 3.0.0 | MIT OR Apache-2.0 | YAML parsing after size and path checks |
| `imagesize` | 0.15.0 | MIT | PNG dimensions from headers before decoding |
| `png` | 0.18.1 | MIT OR Apache-2.0 | Local PNG decoding and preview encoding |
| `freetype-rs` | 0.38.0 | MIT | Text metrics and glyph rasterization |
| `sha2` | 0.11.3 | MIT OR Apache-2.0 | Pinned font integrity checks |

FreeType 2.13.2 is compiled through the `freetype-sys` bundled source, so the
build does not require a system development package. The references were
produced with FreeType 2.15.0; glyph antialiasing inside text boxes can differ
from that toolchain. Structural pixels must still match.

`bezel` was reviewed at `3f6144fe7dce7c14f2d79a8f23bbe27e0315e353`. Its theme
crate is part of a larger Tauri workspace and targets a different native theme
format; importing it would add unrelated dependencies. `lcdd` was reviewed at
`87744aceab5db60b37095fb5773076a557efbec8`. Its protocol notes are useful for
the device transport, but its HTTP server and runtime are outside this
catalogue task.

## Commands

The catalogue commands are:

```sh
cargo run --locked --manifest-path helper/Cargo.toml -- \
  catalog --resources helper/resources
cargo run --locked --manifest-path helper/Cargo.toml -- \
  catalog --check --resources helper/resources
```

`catalog` prints one line per theme and returns success even when a theme is
unavailable, because the gallery must show it. `--check` additionally fails
when any listed theme is invalid.

The preview commands are:

```sh
cargo run --locked --manifest-path helper/Cargo.toml -- \
  preview --resources helper/resources --theme demo --output /tmp/demo.png
cargo run --locked --manifest-path helper/Cargo.toml -- \
  verify --resources helper/resources --references helper/tests/reference
```

`preview` writes one deterministic PNG for the selected theme. `verify` renders
all three reference themes, compares decoded pixels with the fixed files, prints
the differing pixel count and exits nonzero on a mismatch.

The Omarchy theme commands are:

```sh
cargo run --locked --manifest-path helper/Cargo.toml -- \
  omarchy --resources helper/resources --rotation 90 \
  --palette original --output /tmp/omarchy-90.png
cargo run --locked --manifest-path helper/Cargo.toml -- \
  omarchy --resources helper/resources --rotation 0 \
  --palette manual --background '#000000' --text '#FFFFFF' \
  --accent '#FF0000' --output /tmp/omarchy-manual.png
```

`--rotation` accepts 0, 90, 180 and 270. `--palette` accepts `original`,
`manual` or `system`; manual and system require `--background`, `--text` and
`--accent` in `#RRGGBB` form. Manual palettes below the RGB565 contrast
threshold fail; system palettes fall back to white or black text.

The continuous-output command is:

```sh
cargo run --locked --release --manifest-path helper/Cargo.toml -- \
  stream --resources helper/resources --rotation 90 --brightness 50
```

It runs until SIGINT or SIGTERM. No profile is saved. The final summary reports
completed full/changed bitmap bytes and frames, replacements and maximum
sample-to-completion latency. See the [continuous output contract](../docs/turzx-transport.md#continuous-output-contract)
for source intervals, cancellation, retry and budget limits.

The control-frame command is:

```sh
cargo run --locked --manifest-path helper/Cargo.toml -- \
  push --resources helper/resources --rotation 0 --brightness 50 --dry-run
```

Without `--dry-run` the command selects the single matching TURZX, rechecks it,
opens the port exclusively and sends the frame. `--device /dev/ttyACM0` is
accepted only when it is the same target selected by discovery. The udev rule
is in [`../packaging/udev/70-omarchy-turzx.rules`](../packaging/udev/70-omarchy-turzx.rules).

## Verification

```sh
mise run check-helper
```

This runs:

- `cargo fmt --check`;
- `cargo clippy --locked --all-targets --all-features -- -D warnings`;
- `cargo test --locked --all-targets`;
- `cargo deny check`;
- `cargo audit`.

The tests cover all three accepted themes, the catalogue and font manifests,
the preserved reference hashes, corrupted theme copies, wrong types, missing
resources, path escapes, symlinks, image sizes, colour ranges, geometry,
limits, unknown fields and external commands. Preview tests render each theme
with the fixed snapshot, compare every decoded pixel with the preserved PNG and
check the RGB565 encode/decode round trip at every pixel. The CLI test runs a
catalogue scan with no serial device and checks that the process does not
require a tty.

## Scope

The helper includes deterministic PNG rendering, the fixed preview input,
reference comparison, in-memory RGB565 verification, single-target discovery
a Revision A control frame, host/GPU sensors, changed-region output and the
continuous `stream` command. It does not include a profile, a service protocol,
the Omarchy widget or a package installer. Physical observations are reported
separately from fixtures and pseudo-terminal checks.
