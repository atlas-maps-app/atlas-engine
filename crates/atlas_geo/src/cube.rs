//! The globe cut into tiles: the six faces of a cube around it, each a square
//! that is quartered again and again.
//!
//! In *unit space* (metres divided by the ellipsoid's semi-axes) the ellipsoid is
//! the unit sphere. A face is what is seen of it from its centre through one side
//! of the cube. So a line that is straight on a face lies in a plane through the
//! centre, wherever it goes on, and two faces agree about every place on the edge
//! they share. No place is special: the poles are in the middle of a face, and the
//! smallest tile of a level (at a corner of the cube) covers a fifth of what the
//! largest covers.
//!
//! Every face has three axes: across, up, and out of the globe. Seen from outside
//! they are right-handed on all six, so what goes round an area against the clock
//! on the globe does so on its face. Across and up are axes of space, never turned
//! round: along the edge that two faces share both count the same way.

use crate::{WGS84_A, WGS84_B};
use atlas_math::DVec3;

/// Faces of the cube: +X, -X, +Y, -Y, +Z, -Z.
pub const FACES: u8 = 6;

/// From metres (ECEF) to unit space.
pub fn to_unit(p: DVec3) -> DVec3 {
    p.mul_elem(DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B))
}

/// The face that is seen in the direction `s` (unit space) from the centre.
pub fn face_of(s: DVec3) -> u8 {
    let (x, y, z) = (s.x.abs(), s.y.abs(), s.z.abs());
    let (axis, value) = if x >= y && x >= z {
        (0, s.x)
    } else if y >= z {
        (1, s.y)
    } else {
        (2, s.z)
    };
    2 * axis + u8::from(value < 0.0)
}

/// A vector of unit space in the axes of a face.
pub fn to_face(face: u8, s: DVec3) -> DVec3 {
    match face {
        0 => DVec3::new(s.y, s.z, s.x),
        1 => DVec3::new(s.z, s.y, -s.x),
        2 => DVec3::new(s.z, s.x, s.y),
        3 => DVec3::new(s.x, s.z, -s.y),
        4 => DVec3::new(s.x, s.y, s.z),
        _ => DVec3::new(s.y, s.x, -s.z),
    }
}

/// The inverse of [`to_face`].
pub fn from_face(face: u8, q: DVec3) -> DVec3 {
    match face {
        0 => DVec3::new(q.z, q.x, q.y),
        1 => DVec3::new(-q.z, q.y, q.x),
        2 => DVec3::new(q.y, q.z, q.x),
        3 => DVec3::new(q.x, -q.z, q.y),
        4 => DVec3::new(q.x, q.y, q.z),
        _ => DVec3::new(q.y, q.x, -q.z),
    }
}

/// One tile: at level 0 a whole face, at every next one a quarter of the one
/// before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tile {
    pub level: u8,
    pub face: u8,
    /// Tiles to the left of it on its face, and below it.
    pub x: u32,
    pub y: u32,
}

impl Tile {
    /// The tile that is a whole face.
    pub const fn whole(face: u8) -> Self {
        Self { level: 0, face, x: 0, y: 0 }
    }

    /// A quarter: 0 is the lower left one, 1 to the right of it, 2 and 3 above.
    pub const fn quarter(self, i: u32) -> Self {
        Self { level: self.level + 1, face: self.face, x: 2 * self.x + (i & 1), y: 2 * self.y + (i >> 1) }
    }

    /// Where on its face, from -1 to 1 across and up, a point of the tile is.
    /// `x` and `y` go from 0 to 1, from the lower left corner.
    pub fn on_face(self, x: f64, y: f64) -> [f64; 2] {
        let tiles = f64::from(self.level).exp2();
        [2.0 * (f64::from(self.x) + x) / tiles - 1.0, 2.0 * (f64::from(self.y) + y) / tiles - 1.0]
    }

    /// The place on the unit sphere of a point of the tile.
    pub fn at(self, x: f64, y: f64) -> DVec3 {
        let [u, v] = self.on_face(x, y);
        from_face(self.face, DVec3::new(u, v, 1.0)).normalize()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Geodetic, geodetic_to_ecef};

    /// Directions all around, none of them on an edge.
    fn directions() -> impl Iterator<Item = DVec3> {
        (0..2000).map(|i| {
            let z = 1.0 - (2.0 * f64::from(i) + 1.0) / 2000.0;
            let (s, c) = (2.399963 * f64::from(i)).sin_cos();
            let r = (1.0 - z * z).sqrt();
            DVec3::new(r * c, r * s, z)
        })
    }

    #[test]
    fn a_face_is_what_is_seen_through_one_side_of_the_cube() {
        let middles = [DVec3::X, -DVec3::X, DVec3::Y, -DVec3::Y, DVec3::Z, -DVec3::Z];
        for (face, middle) in middles.into_iter().enumerate() {
            assert_eq!(face_of(middle), face as u8);
            assert_eq!(to_face(face as u8, middle), DVec3::Z, "out of the globe");
            let [across, up, out] = [DVec3::X, DVec3::Y, DVec3::Z].map(|axis| from_face(face as u8, axis));
            assert_eq!(across.cross(up), out, "right-handed on every face");
            assert!([across, up].iter().all(|axis| [DVec3::X, DVec3::Y, DVec3::Z].contains(axis)), "two faces count the same way");
        }
        let mut seen = [0; 6];
        for s in directions() {
            let face = face_of(s);
            seen[face as usize] += 1;
            let q = to_face(face, s);
            assert_eq!(from_face(face, q), s);
            assert!(q.z > 0.0 && q.x.abs() <= q.z && q.y.abs() <= q.z, "{s:?} is not on face {face}");
            // On no other.
            for other in (0..FACES).filter(|f| *f != face) {
                let q = to_face(other, s);
                assert!(q.z < 0.0 || q.x.abs() > q.z || q.y.abs() > q.z);
            }
        }
        // All of the same size.
        assert!(seen.iter().all(|n| (323..=343).contains(n)), "{seen:?}");
    }

    #[test]
    fn the_quarters_of_a_tile_are_the_tile() {
        for s in directions() {
            let face = face_of(s);
            let q = to_face(face, s);
            let at = [q.x / q.z, q.y / q.z];
            let mut tile = Tile::whole(face);
            for level in 0..20 {
                assert_eq!(tile.level, level);
                let holds = |t: &Tile| {
                    let ([left, below], [right, above]) = (t.on_face(0.0, 0.0), t.on_face(1.0, 1.0));
                    left <= at[0] && at[0] < right && below <= at[1] && at[1] < above
                };
                assert!(holds(&tile));
                let quarters = [0, 1, 2, 3].map(|i| tile.quarter(i));
                let mut holding = quarters.into_iter().filter(holds);
                tile = holding.next().expect("one of the quarters");
                assert_eq!(holding.next(), None, "and only one");
            }
            // Ten metres across by now.
            assert!((tile.at(0.5, 0.5) - s).length() * WGS84_A < 20.0);
        }
    }

    #[test]
    fn unit_space_is_the_unit_sphere() {
        for lat in -90..=90 {
            let p = geodetic_to_ecef(Geodetic::from_degrees(f64::from(lat), 7.0 * f64::from(lat), 0.0));
            assert!((to_unit(p).length() - 1.0).abs() < 1e-15);
        }
    }
}
