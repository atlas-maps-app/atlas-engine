//! Places in whole numbers on the faces of the cube. A place of the map becomes one of them once. From
//! there on nothing is rounded but where outlines cross something, and that comes out the same for
//! everybody who asks.

use crate::curve::{along, direction};
use crate::faces::parts;
use atlas_geo::cube;
use atlas_geo::{Place, WGS84_A, WGS84_B, ecef_to_geodetic};
use atlas_math::DVec3;
use std::ops::Neg;

/// Units from the middle of a face to its edge. There one is 11.9 mm on the ground, as much as a step
/// of the map, and an eighth of a step of the finest tiles that there can be.
pub const HALF: i32 = 1 << 29;

/// A place on a face, across and up, in units from its middle. On the edge between two faces it is the
/// same place in space for both ([`in_space`]).
pub type Point = [i32; 2];

/// A part of a way that is straight on a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub face: u8,
    pub from: Point,
    pub to: Point,
}

/// `a` : `b`, to the nearest whole number, up if it is in the middle. (So it is the same if both are
/// turned round, which a way is that goes back.)
pub fn nearest(a: i64, b: i64) -> i64 {
    let (a, b) = if b < 0 { (-a, -b) } else { (a, b) };
    (2 * a + b).div_euclid(2 * b)
}

impl Segment {
    /// Both ends, in numbers to count with.
    pub fn ends(&self) -> [[i64; 2]; 2] {
        [self.from, self.to].map(|end| end.map(i64::from))
    }

    /// Where it passes the line on which all places are as far across (0), or up (1): how far the other
    /// way that is. It has to go to both sides of the line.
    pub fn at(&self, axis: usize, line: i64) -> i64 {
        let [a, b] = self.ends();
        let way = [0, 1].map(|axis| b[axis] - a[axis]);
        a[1 - axis] + nearest(way[1 - axis] * (line - a[axis]), way[axis])
    }
}

/// The nearest point to a place on a face, from -1 to 1 across and up.
fn point(at: [f64; 2]) -> Point {
    at.map(|at| (at * f64::from(HALF)).round() as i32)
}

/// Where on which face a place of the map is.
pub fn on_a_face(place: Place) -> (u8, Point) {
    let s = direction(f64::from(place.lat()), f64::from(place.lon()));
    let face = cube::face_of(s);
    let q = cube::to_face(face, s);
    (face, point([q.x / q.z, q.y / q.z]))
}

/// The place of the map that is nearest to one on a face, given in units from its middle.
pub fn on_the_map(face: u8, at: [f64; 2]) -> Option<Place> {
    let [x, y] = at.map(|at| at / f64::from(HALF));
    let s = cube::from_face(face, DVec3::new(x, y, 1.0)).normalize();
    let at = ecef_to_geodetic(s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
    Place::from_degrees(at.lat.to_degrees(), at.lon.to_degrees())
}

/// Puts the way from one place of the map to another one behind others, in its parts on the globe.
///
/// They are worked out from the smaller of the two places on, whichever way it goes. So what is on both
/// sides of it has the same way.
pub fn go(from: Place, to: Place, way: &mut Vec<Segment>) {
    let (first, last) = (from.min(to), from.max(to));
    let curve = along(first, last);
    let begin = way.len();
    for (face, places) in parts(curve.chain([direction(f64::from(last.lat()), f64::from(last.lon()))])) {
        let places: Vec<Point> = places.into_iter().map(point).collect();
        let steps = places.windows(2).filter(|two| two[0] != two[1]);
        way.extend(steps.map(|two| Segment { face, from: two[0], to: two[1] }));
    }
    if first != from {
        way[begin..].reverse();
        way[begin..].iter_mut().for_each(|part| std::mem::swap(&mut part.from, &mut part.to));
    }
}

/// A vector in the axes of a face, in those of space.
pub fn turned<N: Copy + Neg<Output = N>>(face: u8, [across, up, out]: [N; 3]) -> [N; 3] {
    let axes = cube::axes(face);
    let mut all = [out; 3];
    (all[axes[0]], all[axes[1]]) = (across, up);
    all[axes[2]] = if face % 2 == 0 { out } else { -out };
    all
}

/// Where a point is, from the middle of the cube.
pub fn in_space(face: u8, [x, y]: Point) -> [i32; 3] {
    turned(face, [x, y, HALF])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_half_is_rounded_up_whichever_way_it_goes() {
        for (a, b, n) in [(7, 2, 4), (-7, 2, -3), (5, 2, 3), (-5, 2, -2), (9, 3, 3), (-10, 3, -3), (-11, 3, -4), (0, 5, 0)] {
            assert_eq!([nearest(a, b), nearest(-a, -b)], [n; 2], "{a} : {b}");
        }
        // As far as it goes: from one edge of a face to the other.
        let whole = 2 * i64::from(HALF);
        assert_eq!(nearest(whole * whole, whole), whole);
        assert_eq!(nearest(-whole * (whole - 1), whole), 1 - whole);
    }

    /// There and back it is the same way, and it ends where the next one begins: on one face, over
    /// edges and corners of the cube, over 180 degrees and to a pole.
    #[test]
    fn a_way_back_is_the_same_way() {
        let place = |lat: f64, lon: f64| Place::from_degrees(lat, lon).unwrap();
        let ways = [
            [place(1.0, 2.0), place(-3.0, 9.0)],
            [place(10.0, 40.0), place(12.0, 57.3)],
            [place(30.0, 40.1), place(40.0, 50.0)],
            [place(-70.0, -100.0), place(-20.0, 100.0)],
            [place(60.0, 180.0), place(90.0, 180.0)],
            [place(60.0, -180.0), place(90.0, -180.0)],
            [place(0.000_000_1, 45.0), place(0.0, 45.000_000_1)],
        ];
        for [a, b] in ways {
            let [there, back] = [[a, b], [b, a]].map(|[from, to]| {
                let mut way = Vec::new();
                go(from, to, &mut way);
                way
            });
            let turned: Vec<Segment> = back.iter().rev().map(|part| Segment { from: part.to, to: part.from, ..*part }).collect();
            assert_eq!(there, turned);
            let ends = |part: &Segment| [part.from, part.to].map(|end| in_space(part.face, end));
            assert!(there.windows(2).all(|two| ends(&two[0])[1] == ends(&two[1])[0]), "{there:?}");
            let on = |place: Place| {
                let (face, at) = on_a_face(place);
                in_space(face, at)
            };
            assert_eq!([ends(&there[0])[0], ends(&there[there.len() - 1])[1]], [on(a), on(b)]);
        }
        // Where maps end it is one place.
        let [east, west] = [180.0, -180.0].map(|lon| on_a_face(place(23.0, lon)));
        assert_eq!(east, west);
        assert_eq!([on_a_face(place(90.0, 10.0)), on_a_face(place(90.0, -170.0))], [(4, [0, 0]); 2]);
    }

    #[test]
    fn a_place_on_a_face_is_the_nearest_unit() {
        for i in 0..20_000 {
            let part = |step: f64| (0.5 + f64::from(i) * step).fract();
            let place = Place::from_degrees(180.0 * part(0.754_877_666) - 90.0, 360.0 * part(0.569_840_291) - 180.0).unwrap();
            let (face, at) = on_a_face(place);
            assert!(at.iter().all(|at| at.abs() <= HALF));
            // A unit is as much as a step or less. So of a place's own unit no other place can be nearer
            // than a step.
            let back = on_the_map(face, at.map(f64::from)).unwrap();
            let shrunk = f64::from(place.lat()) / f64::from(Place::DEGREE);
            let far = [back.lat() - place.lat(), ((back.lon() - place.lon()).abs() as f64 * shrunk.to_radians().cos()).round() as i32];
            assert!(far.iter().all(|steps| steps.abs() <= 1), "{place:?} is {far:?} steps from {back:?}");
        }
    }
}
