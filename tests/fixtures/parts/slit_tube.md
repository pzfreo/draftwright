`slit_tube.step` is generated: a ⌀20 × 30 tube with a ⌀12 bore and two crossing slits, 2 wide and
8 deep, cut into its top end. quiddity finds the slits as four `Pocket`s and refuses each as a
section recess (`unsupported_support_geometry`), as their ends are the tube's own cylinders. It
was made for these tests with PartUp 0.2.21 from this Partdown source:

```
partdown 2
part "slit_tube" {
    sketch s on xy { outline = circle(d: 20) - circle(d: 12) }
    tube = extrude(s, 30)
    sketch g on tube.end { cross = rect(30, 2) + rect(2, 30) }
    slits = cut(g, depth: 8)
}
```
