`crowded-plate.step.gz` is our own part, made with build123d and no customer geometry: an 80 × 50 × 12
plate with a boss and four small holes whose places lie close together in x. The first search draws all
of it on A0 at 5:1. Among the smaller drawings, one leaves a location out and others draw every one
close together, so it checks that completeness comes first (draftwright#671).

```python
from build123d import *

base = (Align.CENTER, Align.CENTER, Align.MIN)
part = Box(80, 50, 12, align=base) + Pos(-2, -16, 0) * Cylinder(5, 37, align=base)
for x, y, r, bottom in [(12, 3, 1.25, -10), (23.2, -2.5, 1, -10), (8, -6.5, 1.5, 6), (25, 11.5, 1.25, 6)]:
    part -= Pos(x, y, bottom) * Cylinder(r, 100, align=base)
export_step(part, "crowded-plate.step")
```
