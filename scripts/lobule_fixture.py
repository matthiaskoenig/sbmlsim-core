"""Write `crates/plot/tests/specs/lobule.json`, the lobule of pkpdsim polygons are compared with.

The figure is the hexagonal lobule of `pkpdsim.zonation.figures.draw_lobule` with the 20 bands
of `pkpdsim.zonation.render.lobule_bands(20)` and the values 0..19 on the scale viridis from 0
to 19, whose fills python computes (`ColorScale.colors`) and writes as the colour of one
`polygon` element per band. The test `polygons_render_like_the_hand_coloured_lobule` of
`crates/plot/tests/render_polygons.rs` draws the same rings as one `polygons` element coloured
by the renderer and compares the paths and the fills of both drawings.

It runs where pkpdsim and sbmlsim import, e.g. in the environment of a checkout of sbmlsim with
the sources of pkpdsim on the path:

    PYTHONPATH=<pkpdsim>/src uv run --no-sync python scripts/lobule_fixture.py \
        > crates/plot/tests/specs/lobule.json
"""

import json

import numpy as np
from pkpdsim.zonation.figures import ColorScale, draw_lobule, lobule_axes
from sbmlsim.plot.chart import Chart

ZONES = 20

chart = Chart(400, 360)
x, y = lobule_axes(400 / 360)
plot = chart.plot(x=x, y=y, legend=False)
draw_lobule(plot, np.arange(ZONES, dtype=float), scale=ColorScale(0.0, ZONES - 1.0))
print(json.dumps(chart.spec(), allow_nan=False, separators=(",", ":")))
