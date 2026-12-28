`boss-in-tray.step.gz` is our own part, made with build123d and no customer geometry: a tray, open
at the back, with a round boss that ends 0.2 mm below the rim of its walls. The front view hides the
boss. From the side its end lies within a leader's tolerance of the walls' rim at 1:5, and outside
it at the larger scales the sheet search tries first (draftwright#670).

```python
from build123d import *

base = (Align.CENTER, Align.CENTER, Align.MIN)
# a 600 x 400 tray, open at the back (+y), its walls 60 high; a boss in it ends 0.2 below their rim
tray = Box(600, 400, 60, align=base) - Pos(0, 0, 10) * Box(560, 360, 50, align=base)
part = Rot(-90, 0, 0) * (tray + Pos(0, 0, 10) * Cylinder(60, 49.8, align=base))
export_step(part, "boss-in-tray.step")
```
