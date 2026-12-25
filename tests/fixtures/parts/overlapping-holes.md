The two `overlapping-holes-*.step.gz` are our own parts, made with build123d and no customer
geometry. Each has a flat face with two overlapping holes, a fault some files have: quiddity 0.7.4
gives no public area for such a face. Sizes in mm.

- **level**: a 120 × 40 × 30 block with a channel from x = 50 to 100, floor at 12; two ⌀8 holes
  through the floor, 6 apart.
- **riser**: a 120 × 60 × 30 block with a step at x = 50, 12 high; two ⌀6 holes along x through its
  riser, 5 apart.

```python
import re
from build123d import *

corner = (Align.MIN,) * 3
rise = (Align.CENTER, Align.CENTER, Align.MIN)

def moved(part, name, old, new):
    "the part with the second hole moved over the first, in the STEP text: overlapping holes"
    export_step(part, name)
    text = open(name).read()
    text = re.sub(r"(CARTESIAN_POINT\('',\()([^)]*)\)", lambda m: m[1] + old(m[2], new) + ")", text)
    open(name, "w").write(text)

def shift(axis, lo, hi):
    def change(at, by):
        v = at.split(",")
        if len(v) == 3 and lo < float(v[axis]) <= hi:
            v[axis] = repr(float(v[axis]) + by)
        return ",".join(v)
    return change

# a channel 50 wide with its floor at 12; two 8 mm holes through the floor, 18 apart, then 6
floor = Box(120, 40, 30, align=corner) - Pos(50, 0, 12) * Box(50, 40, 18, align=corner)
for x in (62, 80):
    floor -= Pos(x, 20, 0) * Cylinder(4, 12, align=rise)
moved(floor, "overlapping-holes-level.step", shift(0, 75, 85), -12)

# a step 50 along and 12 high; two 6 mm holes along x through its riser, 16 apart, then 5
riser = Box(120, 60, 30, align=corner) - Pos(50, 0, 12) * Box(70, 60, 18, align=corner)
for y in (22, 38):
    riser -= Plane(origin=(0, y, 21), x_dir=(0, 1, 0), z_dir=(1, 0, 0)) * Cylinder(3, 50, align=rise)
moved(riser, "overlapping-holes-riser.step", shift(1, 33, 43), -11)
```
