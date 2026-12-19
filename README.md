# Omarchy TURZX

Omarchy TURZX will let you preview and apply dashboard themes to a
3.5-inch TURZX USB display from the Omarchy bar.

**Status** — The plugin is in the implementation stage. No installable release
is available. The Rust helper validates the packaged theme catalogue, renders
deterministic previews and can send one control frame to a detected TURZX over
the Revision A serial protocol. The Omarchy widget, continuous metrics and
physical acceptance remain future work.

## Theme Catalogue

The helper ships a closed catalogue with a built-in Omarchy theme and three
portrait themes from the controller:

| ID | Original directory | Author | Layout |
| --- | --- | --- | --- |
| `omarchy` | built in | Omarchy TURZX | Four metric rows in portrait, 2×2 grid in landscape |
| `demo` | `demo-320x480` | USB-monitor-controller contributors | CPU, GPU, memory, disk and time blocks |
| `classic-blue` | `3.5inchTheme2` | `@mathoudebine` | Icon-heavy rows with JetBrains Mono text |
| `simple-blue` | `SimpleBlue` | `@takattila` | Large numbers with Generale Mono text |

For every catalogue entry the helper checks the theme YAML, image headers,
font files, colours and geometry. A broken theme stays visible with its reason
while the remaining themes stay usable. The catalogue and preview paths read
only local files from the packaged resource roots; they do not scan
neighbouring directories, read controller environment variables, open a serial
port, read sensors or use the network. The separate `push` command opens the
serial port only after device and session validation.

The catalogue is data, not a plugin registry. A theme becomes available only
after its directory is added to the packaged resources and listed in
`catalog.yaml`. Unknown YAML fields, external commands, unsupported views,
absolute paths, path traversal and symbolic links are rejected.

See [helper/README.md](helper/README.md) for the resource contract, error
examples, library choice and verification commands. Device selection, Rev A
transport, access rules and the control image are described in
[docs/turzx-transport.md](docs/turzx-transport.md).

Continuous local readings are available through `stream`; see the
[continuous output contract](docs/turzx-transport.md#continuous-output-contract).
It covers real readings, changed rectangles and recovery after USB or session
changes. Deterministic previews and the existing single-frame command remain
available. Profiles and the QML interface are still under development.

## Theme Preview

The preview renders each catalogue theme to a 320 × 480 PNG from the fixed
metrics and timestamp in `helper/tests/fixtures/demo-metrics.yaml`. The input is
the validated theme layout, its packaged background and fonts, and a synthetic
snapshot. The renderer does not read sensors, open a serial port or use the
network.

Static images and static text are drawn first, then the metric views in theme
order. Text uses the packaged fonts, colours and anchors from the theme, and
missing values render as dashes. A theme that fails validation stays unavailable
instead of producing a partial frame.

The PNG is compared pixel by pixel with the independent files in
`helper/tests/reference/`. Those files are fixed inputs and are never generated
from the renderer under test. A difference is reported with its pixel count and
area before either the renderer or the reference is changed.

The same frame is converted to little-endian RGB565 for the Rev A stream. A
separate simulator decoder rebuilds the frame from those bytes and compares
every pixel with the preview after the same RGB565 quantization. The decoder
does not use the encoder to calculate expected pixels, and no device is opened.

## Omarchy Theme

The built-in `omarchy` theme is generated from three palette roles: background,
text and accent. Portrait layouts show CPU, GPU, memory and disk in four rows;
landscape layouts show the same values in a 2×2 grid. Rotations 0° and 180° use
the portrait layout, rotations 90° and 270° use the landscape layout. No
element is clipped at any angle.

Portrait catalogue themes accept only 0° and 180°; 90° and 270° are rejected
instead of being cropped. The built-in theme accepts all four angles. Its
catalogue entry is valid only when the pinned font passes the FontIndex
checksum check.

The original palette is fixed. The manual palette accepts `#RRGGBB` values and
is rejected for an invalid colour or text/background contrast below 4.5:1 after
RGB565 quantization. The system palette follows the Omarchy `background`,
`foreground` and `accent` roles; if its text pair misses the threshold, text
falls back to the more readable of white and black. The generated theme has no
raster background, and palette changes never rewrite packaged resources.

## Hardware

The first target is a 320 × 480 TURZX Rev A display with USB ID `1a86:5722`,
USB serial `USB35INCHIPSV2`, product `UsbMonitor`, CDC ACM interface `00` and
driver `cdc_acm`. The USB ID alone does not establish compatibility. Detection
also requires an active local session, the exact sysfs identity and a single
match. A live-output smoke test passed; physical reconnect, session switching,
suspend/resume and suspended-GPU acceptance remain outstanding.

The display uses its USB CDC serial interface. The Omarchy interface stays in
QML and talks to one user process over stdin and stdout. The `push` command
owns the port for one control frame, applies 115200 8N1 with RTS/CTS, and keeps
the tty exclusive until the link is dropped. A narrow udev rule in
`packaging/udev/70-omarchy-turzx.rules` grants the active seat access only to
the target USB device and interface; installation requires administrator
action. See [docs/turzx-transport.md](docs/turzx-transport.md) for the full
device and access contract. The `stream` command adds continuous updates;
the widget remains future work.

## Contributing

Keep each pull request focused on one problem. Write the title, description,
commit messages and documentation in English. Explain what changes for the
user, why the change is needed and how you verified it. Distinguish tests on a
physical display from simulator results.

To run the repository checks on Linux x86-64, install [mise][mise], review
`mise.toml`, and run the following commands from the repository root:

```bash
mise trust
mise install --locked
mise run check
mise run check-helper
```

`mise run check` checks documentation, workflow configuration, exposed secrets
and known vulnerabilities in the development tools. `mise run check-helper`
checks the Rust formatting, strict Clippy lints, unit and doc tests, rustdoc,
licenses and advisories, and builds the helper in Debug and Release with
`--locked`. GitHub Actions runs both commands in the required `Project checks`
job on `ubuntu-24.04`.

## License

This project is licensed under [GPL-3.0-only](LICENSE).

[mise]: https://mise.jdx.dev/getting-started.html
