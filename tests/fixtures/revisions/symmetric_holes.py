"""Build the symmetric revision pairs: a plate whose two holes are twins.

Requires build123d. Run from the repository root. Our own sizes: a 90 x 50 plate with two
⌀7 through holes at x = 25 and x = 65 on its centre line, so a half turn about the vertical
axis through the plate's centre takes each hole onto the other.

- `symmetric_thickened`: the plate 6 → 9 thick, nothing else. The part changed, and the half
  turn fits it as well as the identity, so which old hole is which new one is a tie.
- `symmetric_turned`: the plate saved turned a half turn about that axis, nothing else changed.
- `symmetric_hole_moved`: the hole at x = 65 moved to x = 70. The plate still fits the half turn
  as well as the identity (each keeps one hole), so which hole is which is a tie.
"""
from pathlib import Path
import gzip
import tempfile

from build123d import Box, Cylinder, Pos, Rot, export_step

root = Path(__file__).resolve().parent


def plate(thickness, holes=(25, 65)):
    body = Pos(45, 25, thickness / 2) * Box(90, 50, thickness)
    for x in holes:
        body -= Pos(x, 25, thickness / 2) * Cylinder(3.5, thickness + 2)
    return body


def write(shape, name):
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "part.step"
        export_step(shape, str(path))
        data = path.read_bytes()
    with gzip.GzipFile(root / f"{name}.step.gz", "wb", mtime=0) as out:
        out.write(data)


old = plate(6)
write(old, "symmetric_thickened.old")
write(plate(9), "symmetric_thickened.new")
write(old, "symmetric_turned.old")
write(Pos(45, 25, 0) * Rot(0, 0, 180) * Pos(-45, -25, 0) * plate(6), "symmetric_turned.new")
write(old, "symmetric_hole_moved.old")
write(plate(6, (25, 70)), "symmetric_hole_moved.new")
