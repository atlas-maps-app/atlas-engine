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
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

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

/// The axes of space (0 to 2) that go across a face, up it and out of it. Out of every
/// second face it is the other way.
pub const fn axes(face: u8) -> [usize; 3] {
    let out = face as usize / 2;
    let (one, two) = ((out + 1) % 3, (out + 2) % 3);
    if face % 2 == 0 { [one, two, out] } else { [two, one, out] }
}

/// The sides of a tile, in the order in which [`Tile::beside`] counts them.
pub const RIGHT: u8 = 0;
pub const LEFT: u8 = 1;
pub const ABOVE: u8 = 2;
pub const BELOW: u8 = 3;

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

    /// The tile that this is a quarter of, and which one. A whole face is none.
    pub const fn within(self) -> Option<(Self, u32)> {
        if self.level == 0 {
            return None;
        }
        let coarser = Self { level: self.level - 1, face: self.face, x: self.x >> 1, y: self.y >> 1 };
        Some((coarser, (self.x & 1) + 2 * (self.y & 1)))
    }

    /// Where it stands among the tiles of its level (16 at most), if they are taken face by face, and
    /// on each quarter by quarter. The four quarters of number n are the numbers 4 n to 4 n + 3.
    pub const fn number(self) -> u64 {
        /// Puts a 0 before every binary digit.
        const fn apart(digits: u32) -> u64 {
            let mut x = digits as u64 & 0xffff;
            x = (x | x << 8) & 0x00ff_00ff;
            x = (x | x << 4) & 0x0f0f_0f0f;
            x = (x | x << 2) & 0x3333_3333;
            (x | x << 1) & 0x5555_5555
        }
        (self.face as u64) << (2 * self.level) | apart(self.x) | apart(self.y) << 1
    }

    /// The tile of a level (31 at most) that is seen from the centre in the direction `s` (unit
    /// space), and where in it that is, from 0 to 1 across and up.
    pub fn seen(s: DVec3, level: u8) -> (Self, [f64; 2]) {
        let face = face_of(s);
        let q = to_face(face, s);
        let tiles = (1u64 << level) as f64;
        let [x, y] = [q.x / q.z, q.y / q.z].map(|at| {
            let at = (at + 1.0) * 0.5 * tiles;
            let tile = at.floor().clamp(0.0, tiles - 1.0);
            (tile as u32, at - tile)
        });
        (Self { level, face, x: x.0, y: y.0 }, [x.1, y.1])
    }

    /// The tile of a level that has this one in it. It is not finer than this one.
    pub const fn above(self, level: u8) -> Self {
        let finer = self.level - level;
        Self { level, face: self.face, x: self.x >> finer, y: self.y >> finer }
    }

    /// The tile of the same level on the other side of a side, and which of its own
    /// sides that is. Beyond the edge of a face the next face goes on.
    pub fn beside(self, side: u8) -> (Self, u8) {
        let last = (1u32 << self.level) - 1;
        // Across or up, and to larger numbers or to smaller ones.
        let (axis, on) = (usize::from(side / 2), side % 2 == 0);
        let mut at = [self.x, self.y];
        if at[axis] != if on { last } else { 0 } {
            at[axis] = if on { at[axis] + 1 } else { at[axis] - 1 };
            return (Self { x: at[0], y: at[1], ..self }, side ^ 1);
        }
        let [across, up, out] = axes(self.face);
        let face = 2 * [across, up][axis] as u8 + u8::from(!on);
        // Along the edge both faces count the same. The other way that face ends where this
        // one is.
        let edge = if self.face % 2 == 0 { last } else { 0 };
        let along = at[1 - axis];
        let first = axes(face)[0] == out;
        let [x, y] = if first { [edge, along] } else { [along, edge] };
        (Self { face, x, y, ..self }, 2 * u8::from(!first) + self.face % 2)
    }

    /// Where on its face, from -1 to 1 across and up, a point of the tile is.
    /// `x` and `y` go from 0 to 1, from the lower left corner.
    pub fn on_face(self, x: f64, y: f64) -> [f64; 2] {
        let tiles = (1u64 << self.level) as f64;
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

    /// Above a tile are all those that it is a quarter of, or a quarter of a quarter, and so on.
    #[test]
    fn above_a_tile_is_what_has_it_in_it() {
        for s in directions() {
            let face = face_of(s);
            let mut way = vec![Tile::whole(face)];
            for level in 0..20 {
                // Now one of its quarters and now another.
                way.push(way[level].quarter((s.x.abs() * 4e9) as u32 >> level & 3));
                let above: Vec<Tile> = (0..way.len()).map(|to| way[level + 1].above(to as u8)).collect();
                assert_eq!(above, way);
            }
        }
    }

    #[test]
    fn a_place_is_in_one_tile_of_every_level() {
        for s in directions() {
            let mut tile = Tile::whole(face_of(s));
            for level in 0..25 {
                let holding = Tile::seen(s, level).0;
                assert_eq!(holding, tile);
                // In the same quarter of it as the next one is.
                let next = Tile::seen(s, level + 1).0;
                tile = [0, 1, 2, 3].map(|i| tile.quarter(i)).into_iter().find(|t| *t == next).expect("a quarter of the one before");
                let q = to_face(tile.face, s);
                let ([left, below], [right, above]) = (tile.on_face(0.0, 0.0), tile.on_face(1.0, 1.0));
                assert!((left..right).contains(&(q.x / q.z)) && (below..above).contains(&(q.y / q.z)), "{s:?} in {tile:?}");
            }
        }
        // Edges and corners of the cube belong to some tile as well, and so do the poles.
        for x in [-1.0, 0.0, 1.0] {
            for y in [-1.0, 0.0, 1.0] {
                for z in [-1.0, 0.0, 1.0].into_iter().filter(|z| [x, y, *z] != [0.0; 3]) {
                    let s = DVec3::new(x, y, z).normalize();
                    for level in 0..25 {
                        let tile = Tile::seen(s, level).0;
                        assert!(tile.level == level && tile.face < FACES && tile.x >> level == 0 && tile.y >> level == 0);
                        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| (tile.at(x, y) - s).length());
                        assert!(corners.iter().any(|far| *far < 1e-15) || level == 0, "{s:?} is no corner of {tile:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn beside_a_tile_is_the_one_that_shares_its_side() {
        // A side from one end to the other, as the tile counts along it.
        let ends = |t: Tile, side: u8| match side {
            RIGHT => [t.at(1.0, 0.0), t.at(1.0, 1.0)],
            LEFT => [t.at(0.0, 0.0), t.at(0.0, 1.0)],
            ABOVE => [t.at(0.0, 1.0), t.at(1.0, 1.0)],
            _ => [t.at(0.0, 0.0), t.at(1.0, 0.0)],
        };
        for level in 0..4 {
            let tiles = (0..FACES).flat_map(|face| (0..1 << (2 * level)).map(move |i| (face, i)));
            for (face, i) in tiles {
                let tile = Tile { level, face, x: i % (1 << level), y: i >> level };
                let mut around = Vec::new();
                for side in [RIGHT, LEFT, ABOVE, BELOW] {
                    let (other, back) = tile.beside(side);
                    assert_eq!(other.level, level);
                    assert!(other.x < 1 << level && other.y < 1 << level && other != tile);
                    // Nothing else is there: the same two places, in the same order.
                    assert_eq!(ends(tile, side), ends(other, back), "{tile:?}, side {side}");
                    assert_eq!(other.beside(back), (tile, side), "and back");
                    around.push(other);
                }
                around.sort_unstable();
                around.dedup();
                assert_eq!(around.len(), 4, "four different ones");
            }
        }
        for face in 0..FACES {
            for (i, axis) in axes(face).into_iter().enumerate() {
                let one = |k: usize| DVec3::new(f64::from(u8::from(k == 0)), f64::from(u8::from(k == 1)), f64::from(u8::from(k == 2)));
                let sign = if i == 2 && face % 2 == 1 { -1.0 } else { 1.0 };
                assert_eq!(from_face(face, one(i)), one(axis) * sign);
            }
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
