`blind-half-rounds.step.gz` is our own part for #667, made with build123d and no customer
geometry. Sizes in mm: a 70 × 12 × 20 block with two half rounds R5, 6 deep, cut into its top edge
from the front at x = 20 and x = 45, and a ⌀4 through hole at x = 20, z = 7. The hole's location
also states where the first half round lies; nothing states it for the second.

```python
from build123d import *

def cylinder(x, z, r, depth):
    plane = Plane(origin=(x, 0, z), x_dir=(1, 0, 0), z_dir=(0, 1, 0))
    return extrude(plane * Circle(r), amount=depth)

block = Box(70, 12, 20, align=(Align.MIN,) * 3)
part = block - cylinder(20, 20, 5, 6) - cylinder(45, 20, 5, 6) - cylinder(20, 7, 2, 12)
export_step(part, "blind-half-rounds.step")
```
