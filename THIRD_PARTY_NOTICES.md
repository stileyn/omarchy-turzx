# Third-Party Notices

Omarchy TURZX is distributed under GPL-3.0-only; see [LICENSE](LICENSE). The
Rust helper reads a closed catalogue of themes and fonts. The versions and
licenses below are checked by `cargo deny` and by the tests.

## Direct Rust Dependencies

| Crate | Version | License | Purpose |
| --- | --- | --- | --- |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | Typed catalogue and theme structures |
| `serde-saphyr` | 3.0.0 | MIT OR Apache-2.0 | YAML parsing |
| `imagesize` | 0.15.0 | MIT | PNG/JPEG dimensions from headers |
| `sha2` | 0.11.3 | MIT OR Apache-2.0 | Pinned font hashes |

The exact dependency graph is recorded in `helper/Cargo.lock`. Transitive
licenses and advisories are checked with `cargo deny` and `cargo audit`. The
build does not include the C++ controller, CMake, Qt, libusb or any network
client.

## Themes

The theme data is copied without changes from USB-monitor-controller revision
`0ad0a61fe9cf5d98b8aebab9076cb4ce93f7ac8f`. That collection originates from
[turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python)
and is distributed under GPL-3.0. Each packaged theme keeps an `ORIGIN.md` with
its source path, author and license.

| Theme | Author | License |
| --- | --- | --- |
| `demo-320x480` | USB-monitor-controller contributors | GPL-3.0-or-later |
| `3.5inchTheme2` | `@mathoudebine` | GPL-3.0 |
| `SimpleBlue` | `@takattila` | GPL-3.0 |

## Fonts

The font files are copied without changes from the controller's font tree,
which imports them from `turing-smart-screen-python`. Full license texts are
stored next to the files, and `resources/fonts.yaml` pins their SHA-256 values.

| File | Family | License text |
| --- | --- | --- |
| `helper/resources/fonts/RobotoMono-Regular.ttf` | Roboto Mono | `helper/resources/fonts/roboto-mono/LICENSE.txt` (Apache-2.0) |
| `helper/resources/fonts/jetbrains-mono/JetBrainsMono-Bold.ttf` | JetBrains Mono | `helper/resources/fonts/jetbrains-mono/OFL.txt` (SIL OFL 1.1) |
| `helper/resources/fonts/generale-mono/GeneraleMonoA.ttf` | Generale Mono | `helper/resources/fonts/generale-mono/LICENSE.txt` (SIL OFL 1.1) |

## Reference Images

`helper/tests/reference/*.png` were produced by the earlier prototype from the
same themes and the recorded fixed metrics. Their provenance and hashes are in
`helper/tests/reference/README.md`. They are test inputs, not redistributed
third-party artwork beyond the theme licenses above.
