# Omarchy TURZX

Omarchy TURZX will let you preview and apply dashboard themes to a
3.5-inch TURZX USB display from the Omarchy bar.

**Status** — The plugin is in the design stage. No installable release is
available yet.

## Planned Features

- Browse dashboard themes and preview a layout on your desktop, even when
  the display is unplugged.
- Keep the theme's colors, follow the current Omarchy palette, or pick your
  own colors. Adjust brightness and rotation before applying the changes.
- Show CPU and GPU load and temperature, memory use, and disk usage on the
  default dashboard.
- Restore the selected dashboard after sleep or a USB reconnection.

## Hardware

The first target is a 320 × 480 TURZX Rev A display with USB ID `1a86:5722`.
The USB ID alone does not establish compatibility. Physical testing is still
pending.

The plan is to use [USB-monitor-controller][controller] in a separate
process to render dashboards and communicate with the display. The plugin
will provide the controls in Omarchy.

## Contributing

Keep each pull request focused on one problem. Write the title, description,
commit messages, and documentation in English. Explain what changes for the
user, why the change is needed, and how you verified it. Distinguish tests
on a physical display from simulator results.

To run the repository checks on Linux x86-64, install [mise][mise], review
`mise.toml`, and run the following commands from the repository root.

```bash
mise trust
mise install --locked
mise run check
```

These checks cover documentation, workflow configuration, exposed secrets,
and known vulnerabilities in the development tools.

## License

This project is licensed under [GPL-3.0-only](LICENSE).

[controller]: https://gitlab.com/ooo.manu.ooo/usb-monitor-controller
[mise]: https://mise.jdx.dev/getting-started.html
