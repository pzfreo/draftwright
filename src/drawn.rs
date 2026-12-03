//! The box of the faces haecceity's hidden-line removal draws.

use haecceity::Part;
use haecceity::geom::Bounds;

/// The box of *faces*, the part's drawn faces ([`crate::quiddity_interim::drawn_faces`]): its
/// envelope.
pub(crate) fn drawn_bounds(part: &Part, faces: &[usize]) -> Bounds {
    let mut b = Bounds::empty();
    for &f in faces {
        b.merge(&part.face_bounds(f));
    }
    b
}
