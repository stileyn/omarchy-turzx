# Omarchy TURZX

Omarchy TURZX will let you preview and apply dashboard themes to a
3.5-inch TURZX USB display from the Omarchy bar.

**Status** — The plugin is in the design stage. No installable release is
available. This change introduces a Rust helper that validates the packaged
theme catalogue without opening the display. Rendering, the Omarchy widget and
the serial transport remain future work.

## Theme Catalogue

The helper ships a closed catalogue of three portrait themes:

| ID | Original directory | Author | Layout |
| --- | --- | --- | --- |
| `demo` | `demo-320x480` | USB-monitor-controller contributors | CPU, GPU, memory, disk and time blocks |
| `classic-blue` | `3.5inchTheme2` | `@mathoudebine` | Icon-heavy rows with JetBrains Mono text |
| `simple-blue` | `SimpleBlue` | `@takattila` | Large numbers with Generale Mono text |

For every catalogue entry the helper checks the theme YAML, image headers,
font files, colours and geometry. A broken theme stays visible with its reason
while the remaining themes stay usable. The helper reads only local files from
the packaged resource roots; it does not scan neighbouring directories, read
controller environment variables, open a serial port, read sensors or use the
network.

The catalogue is data, not a plugin registry. A theme becomes available only
after its directory is added to the packaged resources and listed in
`catalog.yaml`. Unknown YAML fields, external commands, unsupported views,
absolute paths, path traversal and symbolic links are rejected.

See [helper/README.md](helper/README.md) for the resource contract, error
examples, library choice and verification commands.

## Hardware

The first target is a 320 × 480 TURZX Rev A display with USB ID `1a86:5722`.
The USB ID alone does not establish compatibility. Physical testing is still
pending.

The display uses its USB CDC serial interface. The Omarchy interface stays in
QML and talks to one user process over stdin and stdout. The helper renders
frames and owns the serial port in later milestones.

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
