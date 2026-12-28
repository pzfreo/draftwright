The seven `hexagon-*.step.gz` are our own parts for #661, made with build123d and no customer
geometry. Sizes in mm; every hexagon runs along y with two flats square to z, 6 across flats in
the first two parts and the last two, 9 in the others.

- **round bottom**: a 60 × 24 × 17 block standing on a ⌀30 half round (total height 32), with a
  through hexagon at x = 10, z = 20 and a ⌀5 through hole at x = 50, z = 24. Its heights are
  measured from the top. The block's underside lies 17 below the top, and one side of the hexagon
  lies 17 above the bottom.
- **row**: an 80 × 24 × 17 block with four blind hexagons, 8 deep, at x = 15, 31, 47 and 63, z = 7.
- **bolt circle**: an 80 × 20 × 80 block with six ⌀5 through holes on a ⌀50 circle about its
  middle, the first at 13°, each in a hexagon 6 deep.
- **bolt circle level**: the same bolt circle starting at 0°, so two holes lie on its horizontal
  centre line.
- **grid**: an 80 × 20 × 50 block with six such holes, 3 × 2, 28 and 26 apart.

```python
import math
from build123d import *

def hexagon(x, z, y1, af=6):
    r = af / math.sqrt(3)
    pts = [(r * math.cos(math.radians(60 * i)), r * math.sin(math.radians(60 * i))) for i in range(6)]
    plane = Plane(origin=(x, 0, z), x_dir=(1, 0, 0), z_dir=(0, 1, 0))
    return extrude(plane * make_face(Polyline(*pts, close=True)), amount=y1)

def cylinder(x, z, d):
    return extrude(Plane(origin=(x, 0, z), x_dir=(1, 0, 0), z_dir=(0, 1, 0)) * Circle(d / 2), amount=24)

corner = (Align.MIN,) * 3
bottom = Pos(0, 0, 15) * Box(60, 24, 17, align=corner) + cylinder(30, 15, 30)
export_step(bottom - hexagon(10, 20, 24) - cylinder(50, 24, 5), "hexagon-round-bottom.step")
row = Box(80, 24, 17, align=corner) - [hexagon(x, 7, 8) for x in (15, 31, 47, 63)]
export_step(row, "hexagon-row.step")

def nuts(block, at):
    for x, z in at:
        block = block - hexagon(x, z, 6, 9) - cylinder(x, z, 5)
    return block

angles = [math.radians(60 * i + 13) for i in range(6)]
circle = [(40 + 25 * math.cos(a), 40 + 25 * math.sin(a)) for a in angles]
export_step(nuts(Box(80, 20, 80, align=corner), circle), "hexagon-bolt-circle.step")
grid = [(x, z) for x in (12, 40, 68) for z in (12, 38)]
export_step(nuts(Box(80, 20, 50, align=corner), grid), "hexagon-grid.step")
```

- **thru**: a 50 × 24 × 17 block with a through hexagon at x = 18, z = 7; its heights rise 4
  and 10 to the hexagon's two flats.
- **tee**: a T, a 60 × 24 × 16 top on a 16 wide stem 14 high at x = 22 (total height 30), with a
  through hexagon at x = 12, z = 19 and a ⌀5 through hole at x = 48, z = 21. The stem gives two
  through steps whose legs state the same intervals.

They are `a_thru` and `tee` of the review's generators, with these lines, saved as
`hexagon-thru.step` and `hexagon-tee.step`:

```python
import math
from build123d import *
def hexp(c,af,axis,depth_from,depth_to,rot=0):
    "hexagonal prism along axis; two flats square to z for x/y axes when rot=0"
    r=af/math.sqrt(3)
    pts=[(r*math.cos(math.radians(60*i+rot)),r*math.sin(math.radians(60*i+rot))) for i in range(6)]
    pl={'y':Plane(origin=(c[0],depth_from,c[2]),x_dir=(1,0,0),z_dir=(0,1,0)),
        'x':Plane(origin=(depth_from,c[1],c[2]),x_dir=(0,1,0),z_dir=(1,0,0)),
        'z':Plane(origin=(c[0],c[1],depth_from),x_dir=(1,0,0),z_dir=(0,0,1))}[axis]
    f=pl*make_face(Polyline(*[(p[0],p[1]) for p in pts],close=True))
    return extrude(f,amount=depth_to-depth_from)
def box(x,y,z): return Box(x,y,z,align=(Align.MIN,)*3)
def cyl(c,d,axis,a,b):
    o={'y':Plane(origin=(c[0],a,c[2]),x_dir=(1,0,0),z_dir=(0,1,0)),'x':Plane(origin=(a,c[1],c[2]),x_dir=(0,1,0),z_dir=(1,0,0)),'z':Plane(origin=(c[0],c[1],a))}[axis]
    return extrude(o*Circle(d/2),amount=b-a)
P={}
P['a_thru']=box(50,24,17)-hexp((18,0,7),6,'y',0,24)
P['tee']=Pos(22,0,0)*box(16,24,14)+Pos(0,0,14)*box(60,24,16)-hexp((12,0,19),6,'y',0,24)-cyl((48,0,21),5,'y',0,24)
for k,s in P.items():
    export_step(s,k+'.step')
```
