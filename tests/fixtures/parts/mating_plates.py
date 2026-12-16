"""Build123d mating plates made for #643 by draftwright's maintainers."""
import sys
import build123d as bd

LOW = (bd.Align.CENTER, bd.Align.CENTER, bd.Align.MIN)
grid = [(x, y) for x in (-17, 0, 17) for y in (-11.5, 11.5)]
upper = grid + ([(34, -11.5), (34, 11.5)] if sys.argv[2] == "eight" else [])


def plate(z, floor, holes):
    body = bd.Pos(0, 0, z) * bd.Box(100, 70, 12, align=LOW)
    for x, y in holes:
        body -= bd.Pos(x, y, floor) * bd.Cylinder(2.5, 6, align=LOW)
    return body


# One product of two solids: the lower plate's holes open up, the upper's down, at z = 12.
solids = [plate(0, 6, grid).solids()[0], plate(12, 12, upper).solids()[0]]
bd.export_step(bd.Compound(solids), sys.argv[1])
