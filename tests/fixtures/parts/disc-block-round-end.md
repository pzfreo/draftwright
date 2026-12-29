`disc-block-round-end.step.gz` is our own part, made with build123d: two stepped discs about y, a block
and a round end about x, 206 mm long. It has the shape of `discs-behind-round-end.md` with the block
8 mm further out. The fill rule chooses A3 at 1:1 (61% filled). On A4 a leader lies on an extension
line at 1:2, and the search for the largest clean scale used to take 1:5, with 14% filled.

```python
from build123d import *

base = (Align.CENTER, Align.CENTER, Align.MIN)

def disc(r, h, y):  # about y, from y - h to y
    return Pos(0, y, 0) * Rot(90, 0, 0) * Cylinder(r, h, align=base)

part = disc(36, 20, -11) + disc(40, 16, -15) + Pos(70, 0, 0) * Box(80, 60, 60)
part += Pos(106, 0, 0) * Rot(0, 90, 0) * Cylinder(40, 60, align=base)
export_step(part, "disc-block-round-end.step")
```
