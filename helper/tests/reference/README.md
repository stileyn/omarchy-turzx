# Reference Previews

These PNG files were produced with the fixed metrics in
`../fixtures/demo-metrics.yaml`. They are retained as independent inputs for the
preview milestone and are not produced or checked by the theme catalogue
milestone.

| File | SHA-256 |
| --- | --- |
| `demo.png` | `671f5e69bd4138c62df5455eca4783b5d5b6f7d2ef312689798e71ba26661d0b` |
| `classic-blue.png` | `3143acd5dd412e0f6f156a3be51cf472f52ebd14a3c438ed13002cc0293b4ec4` |
| `simple-blue.png` | `10bf6ab549774450b9139d10efda16ca5e5af30afab99040af4042d8f23ced6e` |

The preview milestone must compare decoded pixels against these files, not
regenerate them from the code under test. If a renderer differs, record the
area, the number of differing pixels and the cause before changing either the
renderer or the reference.

`verify` fails on any differing pixel and reports the total and how many fall
outside a text box. The references were produced with FreeType 2.15.0. The
bundled 2.13.2 renderer can change glyph antialiasing, and `classic-blue` now
draws the corrected `MEMORY.VIRTUAL.USED` value. Those findings require explicit
reference review; they are not an accepted baseline, and the reference is never
rewritten from the renderer output.

The architect-approved decoded RGB hashes are recorded in
[`../../README.md`](../../README.md) and pinned by a regression test. They are
not replacements for these independent reference files.

## Transport Byte Examples

The transport tests use literal command bytes from USB-monitor-controller
revision
[`0ad0a61fe9cf5d98b8aebab9076cb4ce93f7ac8f`](https://github.com/zx97/usb-monitor-controller/blob/0ad0a61fe9cf5d98b8aebab9076cb4ce93f7ac8f/src/drivers/rev_a.cpp).
`sendCommand`, `hello`, `screenOn`, `screenOff`, `setBrightness`,
`setOrientation` and `displayPILImage` define the examples. Mode values come
from `include/lcdctl/types.hpp`; angle mapping comes from `src/types.cpp` at
the same revision. The tests keep expected bytes independent of the Rust
encoder and decode the panel rotation independently of its rotation helpers.

Opposite angles use identical full-frame headers and RGB565 little-endian
payloads, with only the orientation mode changing. Tests cover every pixel of
the quantized preview and distinguish all four corners of an asymmetric frame.
An odd-height frame exercises the short final block. These checks do not build
or run C++, access a physical display, or replace its visual acceptance.
