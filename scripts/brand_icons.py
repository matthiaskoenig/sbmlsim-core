# /// script
# requires-python = ">=3.12"
# dependencies = [
#     "pillow>=11",
#     "resvg-py>=0.2",
# ]
# ///
"""The favicons and app icons of sbmlsim, rendered from the two drawings of the mark.

`docs/images/brand/sbmlsim.svg` is the mark, `sbmlsim-small.svg` the same mark drawn for
32 px and less. Every raster file next to them is written by this script, so a change of the
mark is a change of the two drawings and a rerun:

    uv run scripts/brand_icons.py

The files are written into `docs/images/brand/`, or into the folder given as the first
argument (sbmlsim copies them into `docs/images/favicon/`). The colours of the mark are
the `--brand-*` variables of `docs/stylesheets/extra.css`.
"""

from __future__ import annotations

import io
import json
import re
import sys
from pathlib import Path

import resvg_py
from PIL import Image

BRAND = Path(__file__).resolve().parent.parent / "docs" / "images" / "brand"
NAVY = "#12263A"


def render(svg: str, px: int) -> Image.Image:
    """The drawing `svg` as an RGBA image of `px` x `px` pixels."""
    png = bytes(resvg_py.svg_to_bytes(svg_string=svg, width=px, height=px))
    return Image.open(io.BytesIO(png)).convert("RGBA")


def full_bleed(svg: str) -> str:
    """The drawing without the rounded corners of its tile: iOS rounds the icon itself."""
    return re.sub(r'(<rect width="64" height="64") rx="\d+"', r"\1", svg, count=1)


def main(out: Path) -> None:
    """Write the favicons, the app icons and the manifest into `out`."""
    out.mkdir(parents=True, exist_ok=True)
    mark = (BRAND / "sbmlsim.svg").read_text()
    small = (BRAND / "sbmlsim-small.svg").read_text()

    for px in (16, 32):
        render(small, px).save(out / f"favicon-{px}x{px}.png", optimize=True)
    for px in (192, 512):
        render(mark, px).save(out / f"icon-{px}.png", optimize=True)
    render(full_bleed(mark), 180).save(out / "apple-touch-icon.png", optimize=True)

    # one file of three images: the small drawing at 16 and 32 px, the mark at 48 px
    ico = render(mark, 48)
    ico.save(
        out / "favicon.ico",
        sizes=[(16, 16), (32, 32), (48, 48)],
        append_images=[render(small, 16), render(small, 32)],
    )

    manifest = {
        "name": "sbmlsim",
        "short_name": "sbmlsim",
        "icons": [
            {"src": "icon-192.png", "sizes": "192x192", "type": "image/png"},
            {"src": "icon-512.png", "sizes": "512x512", "type": "image/png"},
        ],
        "theme_color": NAVY,
        "background_color": NAVY,
        "display": "standalone",
    }
    (out / "site.webmanifest").write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    main(Path(sys.argv[1]) if len(sys.argv) > 1 else BRAND)
