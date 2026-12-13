`turned_three.step` is generated: a solid of revolution about z with three bands, ⌀30 x 40 (z 0..40),
⌀22 x 20 (z 40..60) and ⌀16 x 30 (z 60..90), so the larger flat end is low. Used by
`tests/dims_turned.rs`. Regenerate with
`uv run --no-project --with build123d python -I gen_turned_three.py turned_three.step`
(build123d's `export_step`), from this script:

```python
"""Three-band solid of revolution about z: D30 x 40 (z 0..40), D22 x 20 (z 40..60),
D16 x 30 (z 60..90), so the larger flat end is low.
usage: gen_turned_three.py <out.step>"""
import sys
from build123d import Cylinder, Pos, Align, export_step
above = (Align.CENTER, Align.CENTER, Align.MIN)
part = Cylinder(15, 40, align=above)
part += Pos(0, 0, 40) * Cylinder(11, 20, align=above)
part += Pos(0, 0, 60) * Cylinder(8, 30, align=above)
export_step(part, sys.argv[1])
```
