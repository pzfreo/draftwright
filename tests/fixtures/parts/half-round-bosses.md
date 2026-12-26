`half-round-boss-behind.step.gz` and `half-round-bosses.step.gz` are our own parts, made with
build123d and no customer geometry. Sizes in mm.

- **boss-behind**: a 60 × 10 × 40 plate with a half-disc boss R9, 8 long, on its back. The front
  view shows the boss's arc only as a hidden edge.
- **bosses**: a 70 × 30 × 30 block with such a boss on its back and another R9 half disc on its
  top, which the plan view shows.

```python
from build123d import *

corner = (Align.MIN,) * 3
part = Box(60, 10, 40, align=corner)
# a boss on the back, 8 long: a half disc R9 about y, its flat side down
part += Pos(20, 10, 15) * Rot(90, 0, 0) * Cylinder(9, 8, arc_size=180, align=(Align.CENTER, Align.CENTER, Align.MAX))
export_step(part, "half-round-boss-behind.step")

# the same with a second half disc R9 on a deeper block's top, where the plan view shows it
part = Box(70, 30, 30, align=corner)
part += Pos(20, 30, 12) * Rot(90, 0, 0) * Cylinder(9, 6, arc_size=180, align=(Align.CENTER, Align.CENTER, Align.MAX))
part += Pos(50, 12, 30) * Cylinder(9, 5, arc_size=180, align=(Align.CENTER, Align.CENTER, Align.MIN))
export_step(part, "half-round-bosses.step")
```
