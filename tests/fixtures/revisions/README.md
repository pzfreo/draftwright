# Revision pairs

Pairs of revisions of a small part (`<case>.old.step.gz`, `<case>.new.step.gz`) for
`tests/revision.rs` (ADR R3). The first five are quiddity-rust's correspondence fixtures
(`tests/fixtures/revisions`), copied unchanged:

| Case | What changed |
| --- | --- |
| `hole_moved` | the Ø6 hole moved from x = 40 to x = 25 |
| `hole_removed` | the Ø7 hole at (30, 30) removed; the holes after it renumber |
| `boss_resized` | the boss Ø20 → Ø26 |
| `plate_thickened` | the plate 10 → 12 thick; its holes are not placed symmetrically, so quiddity aligns it at the identity (quiddity#427) |
| `whole_part_moved` | the whole part turned and moved, nothing else |

Three pairs are draftwright's own, built by `symmetric_holes.py` (build123d): a 90 x 50 plate with
two ⌀7 through holes that a half turn takes onto each other.

| Case | What changed |
| --- | --- |
| `symmetric_thickened` | the plate 6 → 9 thick: changed, and which hole is which is a tie |
| `symmetric_turned` | nothing, but saved turned a half turn: which hole is which is a tie |
| `symmetric_hole_moved` | the hole at x = 65 moved to x = 70: still a tie, which both holes are asked about |
