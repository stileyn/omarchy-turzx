# Rust Helper

The helper is a Cargo package that becomes the single user process behind
the Omarchy plugin. This milestone covers only the local theme catalogue. It
does not render a frame, start a service, open `/dev/tty*`, collect sensor data
or use the network.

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

## Supported Resources

The supported theme subset covers the three accepted layouts:

- a 320 × 480 portrait background;
- static PNG or JPEG images referenced by `PATH`;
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

The complete selection record is in `resources/THEME_SELECTION.md`. Reference
PNG files from the earlier prototype stay in `tests/reference/` for the next
milestone; this milestone does not claim to reproduce them. The fixed demo
metrics and timestamp used by those references are recorded in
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

`serde_yaml_ng` was also rejected: `cargo audit` reports its
`unsafe-libyaml` dependency as unmaintained (RUSTSEC-2024-0449). The helper
therefore uses the maintained `serde-saphyr` parser directly:

| Crate | Version | License | Role |
| --- | --- | --- | --- |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | Typed catalogue, font manifest and theme subset |
| `serde-saphyr` | 3.0.0 | MIT OR Apache-2.0 | YAML parsing after size and path checks |
| `imagesize` | 0.15.0 | MIT | PNG/JPEG dimensions from headers before decoding |
| `sha2` | 0.11.3 | MIT OR Apache-2.0 | Pinned font integrity checks |

`bezel` was reviewed at `3f6144fe7dce7c14f2d79a8f23bbe27e0315e353`. Its theme
crate is part of a larger Tauri workspace and targets a different native theme
format; importing it would add unrelated dependencies. `lcdd` was reviewed at
`87744aceab5db60b37095fb5773076a557efbec8`. Its protocol notes are useful for
the later device milestone, but its HTTP server and runtime are outside this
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
limits, unknown fields and external commands. The CLI test runs a catalogue
scan with no serial device and checks that the process does not require a tty.

## Scope

This milestone does not include PNG rendering, fonts in a framebuffer, the
RGB565 stream, a profile, a service protocol, the Omarchy widget or the serial
port. Reference images and demo metrics are kept only as inputs for the next
milestone.
