`half-round-boss-behind.step.gz` is our own part, made with build123d and no customer geometry.
Sizes in mm: a 60 × 10 × 40 plate with a half-disc boss R9, 8 long, on its back. The front view
shows the boss's arc only as a hidden edge.

```python
from build123d import *

corner = (Align.MIN,) * 3
part = Box(60, 10, 40, align=corner)
# a boss on the back, 8 long: a half disc R9 about y, its flat side down
part += Pos(20, 10, 15) * Rot(90, 0, 0) * Cylinder(9, 8, arc_size=180, align=(Align.CENTER, Align.CENTER, Align.MAX))
export_step(part, "half-round-boss-behind.step")
```
