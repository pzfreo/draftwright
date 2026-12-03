`hub_rim_steps.step` is generated: a wheel whose turned hub (⌀30, z −8 to 12, ⌀12 bore) is joined
to a ⌀110/⌀96 rim (z −5 to 5) by four 10 × 6 spokes, each cut to the ring between hub and rim so
that its ends are arcs on both. The hub's outside is then one cylindrical face, with the spokes'
openings as inner wires, carrying a turned step below the rim and one above it: two `turned_steps`
on the same faces, which before #589 refused the whole part. Our own sizes, built the way a
handwheel's hub, rim and spokes are. Used by `tests/native.rs`. Regenerate with
`uv run --no-project --with build123d python -I gen_hub_rim_steps.py hub_rim_steps.step`
(build123d's `export_step`), from this script:

```python
"""Hub ⌀30 (z -8..12, bore ⌀12) and rim ⌀110/⌀96 (z -5..5) joined by four 10 x 6 spokes cut to
the ring between them. usage: gen_hub_rim_steps.py <out.step>"""
import sys
from build123d import Box, Cylinder, Pos, Rot, export_step
rim = Cylinder(55, 10) - Cylinder(48, 10)
hub = Pos(0, 0, 2) * (Cylinder(15, 20) - Cylinder(6, 20))
spoke = (Cylinder(48, 6) - Cylinder(15, 6)) & (Pos(30, 0, 0) * Box(60, 10, 6))
part = rim + hub
for k in range(4):
    part = part + Rot(0, 0, 45 + 90 * k) * spoke
export_step(part, sys.argv[1])
```
