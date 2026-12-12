# Brand

sbmlsim and sbmlsim-core share one mark and one set of colours. They are used by the
documentation of both projects, by the PEtab dashboard and in the READMEs.

## The mark

![The mark of sbmlsim](images/brand/sbmlsim.svg){ width="128" }
![The mark of sbmlsim at 32 px](images/brand/sbmlsim-small.svg){ width="32" style="margin-left: 2rem" }
![The mark of sbmlsim at 16 px](images/brand/sbmlsim-small.svg){ width="16" style="margin-left: 1rem" }

The mark is a reaction network reduced to its graph: a species (teal) is converted by a
reaction (the amber arrow) into another species, and a product forms beside them. It is
drawn twice, on a grid of 64 units:

| Drawing | Use |
| --- | --- |
| `docs/images/brand/sbmlsim.svg` | 48 px and more: the READMEs, the overview, the app icons |
| `docs/images/brand/sbmlsim-small.svg` | 32 px and less: the favicons, the logo in the header of the documentation and of the dashboard. Heavier strokes, larger species and no line to the product |

Every raster file next to them (`favicon.ico` with 16, 32 and 48 px, `favicon-16x16.png`,
`favicon-32x32.png`, `apple-touch-icon.png`, `icon-192.png`, `icon-512.png` and
`site.webmanifest`) is written by a script, so a change of the mark is a change of the two
drawings and a rerun:

```bash
uv run scripts/brand_icons.py                                  # into docs/images/brand/
uv run scripts/brand_icons.py ../sbmlsim/docs/images/favicon   # the copy of sbmlsim
```

sbmlsim keeps a copy of the two drawings and of these files in `docs/images/favicon/`, with
`sbmlsim-100x100-300dpi.png`, the mark at 100 px, which the release notes of its old releases
link.

## Colours

| Colour | Hex | Use |
| --- | --- | --- |
| Navy | `#12263A` | the tile of the mark, the bar of the dashboard, the theme colour of the manifest |
| Slate | `#33506B` | the line to the product, the lighter primary of the documentation |
| Teal | `#3FB8AF` | the species; links and the accent on dark pages |
| Teal ink | `#1B7A73` | links and the accent on light pages (5.2:1 on white) |
| Amber | `#F2A541` | the reaction; the accent of the documentation on dark pages |
| Amber ink | `#A35F0B` | the accent of the documentation on light pages (5.0:1 on white) |

Teal and amber are too light for text on white (2.4:1 and 2.1:1), so a light page writes them
in their inks. The documentation sets them as the palette `custom` of `zensical.toml` in
`docs/stylesheets/extra.css`, the dashboard in `apps/petab-dashboard/src/style.css`. The
colours of data in figures are not brand colours and stay as they are.
