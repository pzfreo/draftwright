`discs-behind-round-end.step.gz`, `discs-behind-round-end-small.step.gz` and
`discs-behind-round-end-large.step.gz` are our own build123d copies of the part in draftwright#670,
reported by tryingET with its CadQuery script: two stepped discs about y, a block and a round end
about x. The first has the sizes of the report, the others are two more sizes. The front view shows
the smaller disc's rim only as a hidden edge, and the round end hides the disc in the side view;
the plan view shows it.

```python
from build123d import *

base = (Align.CENTER, Align.CENTER, Align.MIN)

def disc(r, h, y):  # about y, from y - h to y
    return Pos(0, y, 0) * Rot(90, 0, 0) * Cylinder(r, h, align=base)

def part(r1, r2, block, end):
    p = disc(r1, 20, -11) + disc(r2, 16, -15) + Pos(62, 0, 0) * Box(80, block, block)
    return p + Pos(98, 0, 0) * Rot(0, 90, 0) * Cylinder(*end, align=base)

export_step(part(36, 40, 60, (40, 60)), "discs-behind-round-end.step")
export_step(part(30, 34, 50, (36, 60)), "discs-behind-round-end-small.step")
export_step(part(44, 50, 70, (48, 80)), "discs-behind-round-end-large.step")
```
