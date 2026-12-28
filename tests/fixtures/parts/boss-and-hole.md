`boss-and-hole-1.step.gz` and `boss-and-hole-3.step.gz` are our own parts, made with build123d to the
sizes of the CadQuery script that tryingET published in draftwright#671: a 100 × 60 × 20 plate with a
ø34 boss and a ø4.5 hole, whose centre lies 1 or 3 mm beside the boss's in x. No drawing of them is
free of findings, and the sheet search used to keep the A0 at 5:1 and the A2 at 2:1 it had met first.

```python
from build123d import *

base = (Align.CENTER, Align.CENTER, Align.MIN)
for dx in (1, 3):
    part = Box(100, 60, 20, align=base) + Pos(2, -10, 0) * Cylinder(17, 43, align=base)
    part -= Pos(2 - dx, -2, -10) * Cylinder(2.25, 100, align=base)
    export_step(part, f"boss-and-hole-{dx}.step")
```
