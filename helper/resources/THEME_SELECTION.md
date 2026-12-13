# Theme Selection

The initial catalogue is deliberately smaller than the controller's collection.
The three accepted themes exercise different layouts, fonts and backgrounds.
All candidates were checked with the pinned `lcd-theme validate`, rendered to
PNG, and validated by the helper before they were added to `catalog.yaml`.

## Accepted

| Catalogue ID | Directory | Author | Why |
| --- | --- | --- | --- |
| `demo` | `demo-320x480` | USB-monitor-controller contributors | Reference layout with CPU, GPU, memory, disk and time blocks. |
| `classic-blue` | `3.5inchTheme2` | `@mathoudebine` | Icon-heavy layout with a different composition and JetBrains Mono text. |
| `simple-blue` | `SimpleBlue` | `@takattila` | Large numbers and Generale Mono; visually distinct from the other two. |

All three use a 320 × 480 portrait background, only local images, only packaged
fonts, and only supported `STATS` views. Their reference PNGs are stored in
`tests/reference/` and are checked pixel by pixel.

## Rejected

| Theme | Reason |
| --- | --- |
| `SimpleBlueGauge` | Uses the unsupported `RADIAL.BAR_DECORATION` feature and places text at `X: -2`. |
| `SimpleCyberpunkGauge` | Same unsupported radial decoration and negative text origin. |
| `SimpleFireGauge` | Same unsupported radial decoration and negative text origin. |
| `SimpleGreenGauge` | Same unsupported radial decoration and negative text origin. |
| `SimpleNeonGauge` | Same unsupported radial decoration and negative text origin. |
| `SimpleOrangeGauge` | Same unsupported radial decoration and negative text origin. |
| `SimplePurpleGauge` | Same unsupported radial decoration and negative text origin. |
| `SimpleRedGauge` | Same unsupported radial decoration and negative text origin. |
| `SimpleRedGaugeRedBg` | Same unsupported radial decoration and negative text origin. |
| `SimpleYellowGauge` | Same unsupported radial decoration and negative text origin. |
| `Terminal` | References `geforce/GeForce-Bold.ttf`, which has no verified license file and is not packaged. |

The rejection is visible in the catalogue validation result; the remaining
themes stay available. No external file or command is added to the catalogue.

## Valid but Outside the Initial Catalogue

These themes passed the controller validator and the earlier prototype profile,
but are not part of the Rust catalogue in this milestone and are not validated
by it. They can be evaluated later without changing the renderer:

`bash-dark-green`, `bash-dark-green-gpu`, `Cyberpunk`, `Cyberpunk-net`,
`SimpleBlueFall`, `SimpleFire`, `SimpleGreen`, `SimpleGreenFall`,
`SimpleMulticolor`, `SimpleNeon`, `SimpleOarngeFall`, `SimpleOrange`,
`SimplePurple`, `SimplePurpleFall`, `SimpleRed`, `SimpleRedFall`,
`SimpleYellow`, `SimpleYellowFall`.

The helper does not scan this directory automatically. A theme becomes visible
only after it is copied into `themes/`, given an `ORIGIN.md`, and listed in
`catalog.yaml`.
