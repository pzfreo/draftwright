`far_steps.step` is generated: a 40 x 40 x 10 plate (top face at z = 0) with a ⌀8 through hole,
a ⌀20 x 2 counterbore from the top, and from the bottom a ⌀16 x 1.5 counterbore with a ⌀11 x 2
step inside it, which quiddity reads as the hole's `far_steps`. Used by
`tests/dims_mouth_chamfer.rs`. Regenerate with
`uv run --no-project --with build123d python -I gen_far_steps.py far_steps.step`
(build123d's `export_step`), from this script:

```python
"""Plate 40 x 40 x 10 (top face at z = 0) with a D8 through hole, a D20 x 2 counterbore from
the top, and from the bottom a D16 x 1.5 counterbore with a D11 x 2 step inside it.
usage: gen_far_steps.py <out.step>"""
import sys
from build123d import Box, Cylinder, Pos, Align, export_step
below = (Align.CENTER, Align.CENTER, Align.MAX)
above = (Align.CENTER, Align.CENTER, Align.MIN)
part = Box(40, 40, 10, align=below)
part -= Cylinder(4, 12, align=below)
part -= Cylinder(10, 2, align=below)
part -= Pos(0, 0, -10) * Cylinder(8, 1.5, align=above)
part -= Pos(0, 0, -10) * Cylinder(5.5, 3.5, align=above)
export_step(part, sys.argv[1])
```
