//! From areas on a map, which ends at 180 degrees and at the poles, to rings on a globe,
//! which does not.

use crate::inside::{Edge, Inside};
use atlas_geo::{Areas, Geodetic, Place, cube, geodetic_to_ecef};
use atlas_math::DVec3;
use std::collections::HashMap;

/// An outline on the globe, closed, with the area on its left. Directions from the centre,
/// in unit space. Between two of them it runs in a plane with the centre.
pub struct Ring {
    pub points: Vec<DVec3>,
    /// What it encloses, seen from the centre through its middle, on a plane at the distance
    /// 1: the scale of a face of the cube in its middle.
    pub area: f64,
}

/// An edge is straight in latitude and longitude, which on the globe is a curve. In parts
/// of a tenth of a degree it is off by a metre at most.
const PART: i32 = Place::DEGREE / 10;
const EAST: i32 = 180 * Place::DEGREE;
const POLE: i32 = 90 * Place::DEGREE;

/// Where on the globe a place is. On the map some have several longitudes.
fn key(p: Place) -> (i32, i32) {
    let lon = if p.lat().abs() == POLE {
        0
    } else if p.lon() == -EAST {
        EAST
    } else {
        p.lon()
    };
    (p.lat(), lon)
}

/// A way over the globe, from the place `from` to the place `to`.
struct Way {
    from: (i32, i32),
    to: (i32, i32),
    points: Vec<DVec3>,
}

impl Way {
    fn begin(p: Place) -> Self {
        Self { from: key(p), to: key(p), points: vec![direction(f64::from(p.lat()), f64::from(p.lon()))] }
    }

    /// On from `a`, where it has come to, to `b`.
    fn go(&mut self, a: Place, b: Place) {
        let (lat, lon) = (f64::from(b.lat()) - f64::from(a.lat()), f64::from(b.lon()) - f64::from(a.lon()));
        let parts = (lat.abs().max(lon.abs()) / f64::from(PART)).ceil().max(1.0);
        for part in 1..=parts as u32 {
            let t = f64::from(part) / parts;
            self.points.push(direction(f64::from(a.lat()) + t * lat, f64::from(a.lon()) + t * lon));
        }
        self.to = key(b);
    }
}

/// The direction of a place in unit space, from latitude and longitude in steps.
fn direction(lat: f64, lon: f64) -> DVec3 {
    let degree = f64::from(Place::DEGREE);
    cube::to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat / degree, lon / degree, 0.0)))
}

/// All outlines, without the cuts that a map makes along 180 degrees and at the poles.
pub fn rings(areas: &Areas, inside: &Inside) -> Result<Vec<Ring>, String> {
    let mut ways = Vec::new();
    let mut seam = Vec::new();
    let mut ring = 0;
    for area in 0..areas.len() {
        for places in areas.rings_of(area) {
            let n = places.len();
            // Which side of the ring the area is on: the inner one, unless the ring is around
            // a hole. By three edges, because rings may touch in one.
            let edge = |i: usize| Edge { from: places[i], to: places[(i + 1) % n], ring, area: area as u32 };
            let votes = [0, n / 3, 2 * n / 3].map(|i| inside.others(edge(i)));
            let hole = votes.iter().filter(|hole| **hole).count() >= 2;
            let turned = (twice_area(places) > 0) == hole;
            let at = |i: usize| places[if turned { n - 1 - i % n } else { i % n }];
            let cut = |i: usize| {
                let (a, b) = (at(i), at(i + 1));
                (a.lon() == b.lon() && a.lon().abs() == EAST) || (a.lat() == b.lat() && a.lat().abs() == POLE)
            };
            let first = (0..n).find(|i| cut(*i)).map_or(0, |i| i + 1);
            let mut way = Way::begin(at(first));
            for i in first..first + n {
                let (a, b) = (at(i), at(i + 1));
                if !cut(i) {
                    way.go(a, b);
                    continue;
                }
                if a.lat() != b.lat() {
                    seam.push((a.lat(), b.lat()));
                }
                ways.push(std::mem::replace(&mut way, Way::begin(b)));
            }
            ways.push(way);
            ring += 1;
        }
    }
    ways.retain(|way| way.points.len() > 1);
    ways.extend(left_over(&seam));
    join(ways)
}

fn twice_area(ring: &[Place]) -> i128 {
    let cross = |(i, a): (usize, &Place)| {
        let b = ring[(i + 1) % ring.len()];
        i128::from(a.lon()) * i128::from(b.lat()) - i128::from(b.lon()) * i128::from(a.lat())
    };
    ring.iter().enumerate().map(cross).sum()
}

/// The edges along 180 degrees, from both ends of the map, laid on each other. Where one
/// goes north and one goes south there is land on both sides, and no coast. What is left
/// over are short stretches where the two ends do not fit.
fn left_over(seam: &[(i32, i32)]) -> Vec<Way> {
    let mut ends: Vec<(i32, i32)> = seam.iter().flat_map(|(from, to)| [(*from, 1), (*to, -1)]).collect();
    ends.sort_unstable();
    let mut left = Vec::new();
    let mut north = 0;
    for two in ends.windows(2) {
        // How many more edges go north here than south.
        north += two[0].1;
        let [low, high] = [two[0].0, two[1].0].map(|lat| Place::new(lat, EAST).expect("the latitude of a place"));
        if low != high {
            for _ in 0..north.abs() {
                let (from, to) = if north > 0 { (low, high) } else { (high, low) };
                let mut way = Way::begin(from);
                way.go(from, to);
                left.push(way);
            }
        }
    }
    left
}

/// Joins ways, end to beginning, until all are closed.
fn join(mut ways: Vec<Way>) -> Result<Vec<Ring>, String> {
    let mut beginnings: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, way) in ways.iter().enumerate().rev() {
        beginnings.entry(way.from).or_default().push(i);
    }
    let mut rings = Vec::new();
    let mut joined = vec![false; ways.len()];
    for i in 0..ways.len() {
        if joined[i] {
            continue;
        }
        let begin = ways[i].from;
        let (mut points, mut next) = (Vec::new(), i);
        loop {
            joined[next] = true;
            points.pop();
            points.append(&mut ways[next].points);
            let end = ways[next].to;
            if end == begin {
                break;
            }
            next = beginnings
                .get_mut(&end)
                .and_then(|there| {
                    there.retain(|way| !joined[*way]);
                    there.pop()
                })
                .ok_or_else(|| format!("an outline ends at {:.7}, {:.7} and none goes on there", degrees(end.0), degrees(end.1)))?;
        }
        // The last point is the first one again.
        points.pop();
        rings.push(Ring { area: enclosed(&points), points });
    }
    Ok(rings)
}

fn degrees(steps: i32) -> f64 {
    f64::from(steps) / f64::from(Place::DEGREE)
}

/// See [`Ring::area`]. Rings with a hemisphere inside or outside have no such middle, and
/// are large.
fn enclosed(ring: &[DVec3]) -> f64 {
    let area = ring.iter().enumerate().fold(DVec3::ZERO, |sum, (i, a)| sum + a.cross(ring[(i + 1) % ring.len()])) * 0.5;
    let sum = ring.iter().fold(DVec3::ZERO, |sum, a| sum + *a);
    if sum.length() < 0.5 * ring.len() as f64 {
        return f64::INFINITY;
    }
    let middle = sum.normalize();
    // Away from the middle of a face everything is larger on it.
    let out = middle.x.abs().max(middle.y.abs()).max(middle.z.abs());
    area.dot(middle).abs() / (out * out * out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(lat: f64, lon: f64) -> Place {
        Place::from_degrees(lat, lon).unwrap()
    }

    fn rings_of(rings: &[&[(f64, f64)]]) -> Result<Vec<Ring>, String> {
        let places = rings.iter().flat_map(|ring| ring.iter().map(|(lat, lon)| place(*lat, *lon))).collect();
        let ends: Vec<u32> = rings
            .iter()
            .scan(0, |end, ring| {
                *end += ring.len() as u32;
                Some(*end)
            })
            .collect();
        let areas = Areas::new(places, ends, vec![rings.len() as u32]).unwrap();
        super::rings(&areas, &Inside::new(&areas))
    }

    /// The solid angle on the left of a ring in unit space, by the angles at its corners,
    /// less what lies on the right of others: what the areas cover.
    fn covered(rings: &[Ring]) -> f64 {
        let total: f64 = rings
            .iter()
            .map(|ring| {
                let n = ring.points.len();
                // Fans of spherical triangles around the first corner (Van Oosterom, Strackee).
                (1..n - 1)
                    .map(|i| {
                        let [a, b, c] = [ring.points[0], ring.points[i], ring.points[i + 1]].map(|p| p.normalize());
                        2.0 * a.dot(b.cross(c)).atan2(1.0 + a.dot(b) + b.dot(c) + c.dot(a))
                    })
                    .sum::<f64>()
            })
            .sum();
        total.rem_euclid(4.0 * std::f64::consts::PI)
    }

    /// The same in unit space between two parallels and two meridians.
    fn band(south: f64, north: f64, width: f64) -> f64 {
        let z = |lat: f64| direction(lat * f64::from(Place::DEGREE), 0.0).z;
        (z(north) - z(south)) * width.to_radians()
    }

    #[test]
    fn a_ring_has_the_area_on_its_left() {
        let with_the_clock: &[(f64, f64)] = &[(10.0, 20.0), (30.0, 20.0), (30.0, 60.0), (10.0, 60.0)];
        let against_it: Vec<(f64, f64)> = with_the_clock.iter().rev().copied().collect();
        let land = band(10.0, 30.0, 40.0);
        for outer in [with_the_clock, &against_it] {
            let rings = rings_of(&[outer]).unwrap();
            assert_eq!(rings.len(), 1);
            assert!((covered(&rings) - land).abs() < 1e-6);
            for lake in [[(15.0, 30.0), (15.0, 40.0), (25.0, 40.0), (25.0, 30.0)], [(25.0, 30.0), (25.0, 40.0), (15.0, 40.0), (15.0, 30.0)]]
            {
                let rings = rings_of(&[outer, &lake]).unwrap();
                assert_eq!(rings.len(), 2);
                assert!((covered(&rings) - (land - band(15.0, 25.0, 10.0))).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn an_edge_follows_its_parallel() {
        let rings = rings_of(&[&[(60.0, 0.0), (60.0, 90.0), (50.0, 90.0), (50.0, 0.0)]]).unwrap();
        // Straight from corner to corner the northern edge would be off by hundreds of
        // kilometres.
        let north = direction(60.0 * f64::from(Place::DEGREE), 0.0).z;
        let along = rings[0].points.iter().filter(|p| (p.z - north).abs() < 1e-12).count();
        assert_eq!(along, 901, "in tenths of a degree");
        for two in rings[0].points.windows(2).filter(|two| two.iter().all(|p| (p.z - north).abs() < 1e-12)) {
            let middle = ((two[0] + two[1]) * 0.5).normalize();
            assert!((middle.z - north) * atlas_geo::WGS84_A < 1.3, "off by {} m", (middle.z - north) * atlas_geo::WGS84_A);
        }
    }

    #[test]
    fn a_map_ends_at_180_degrees_and_a_ring_does_not() {
        // An island over the seam, in two halves that fit.
        let west: &[(f64, f64)] = &[(10.0, 170.0), (10.0, 180.0), (20.0, 180.0), (20.0, 170.0)];
        let east: &[(f64, f64)] = &[(10.0, -180.0), (10.0, -170.0), (20.0, -170.0), (20.0, -180.0)];
        let rings = rings_of(&[west, east]).unwrap();
        assert_eq!(rings.len(), 1);
        assert!((covered(&rings) - band(10.0, 20.0, 20.0)).abs() < 1e-6);
        // Halves that do not fit: the coast follows the seam where only one has land.
        let short: &[(f64, f64)] = &[(12.0, -180.0), (12.0, -170.0), (19.0, -170.0), (19.0, -180.0)];
        let rings = rings_of(&[west, short]).unwrap();
        assert_eq!(rings.len(), 1);
        assert!((covered(&rings) - band(10.0, 20.0, 10.0) - band(12.0, 19.0, 10.0)).abs() < 1e-6);
        // Land on one side only.
        let rings = rings_of(&[east]).unwrap();
        assert_eq!(rings.len(), 1);
        assert!((covered(&rings) - band(10.0, 20.0, 10.0)).abs() < 1e-6);
    }

    #[test]
    fn a_continent_around_a_pole_has_one_coast() {
        for pole in [-90.0, 90.0] {
            let coast = pole * 0.75;
            let map: &[(f64, f64)] = &[(coast, -180.0), (coast, 0.0), (coast, 180.0), (pole, 180.0), (pole, 0.0), (pole, -180.0)];
            let rings = rings_of(&[map]).unwrap();
            assert_eq!(rings.len(), 1);
            assert_eq!(rings[0].points.len(), 3600);
            let cap = band(67.5, 90.0, 360.0);
            assert!((covered(&rings) - cap).abs() < 1e-6, "{} is not {cap}", covered(&rings));
            // All the world but that continent.
            let rest: &[(f64, f64)] = &[(coast, -180.0), (coast, 180.0), (-pole, 180.0), (-pole, -180.0)];
            assert!((covered(&rings_of(&[rest]).unwrap()) + cap - 4.0 * std::f64::consts::PI).abs() < 1e-6);
        }
    }

    #[test]
    fn an_island_has_the_size_that_it_has_on_its_face() {
        // In the middle of a face, on the edge between two, near a corner of the cube.
        for (lat, lon) in [(0.0, 0.0), (0.0, 45.0), (35.0, 45.0), (89.0, 10.0)] {
            let island = [(lat - 0.05, lon - 0.05), (lat - 0.05, lon + 0.05), (lat + 0.05, lon + 0.05), (lat + 0.05, lon - 0.05)];
            let rings = rings_of(&[&island]).unwrap();
            let face = cube::face_of(rings[0].points[0]);
            let on_face: Vec<[f64; 2]> = rings[0].points.iter().map(|p| cube::to_face(face, *p)).map(|q| [q.x / q.z, q.y / q.z]).collect();
            let area: f64 = (0..on_face.len())
                .map(|i| (on_face[i], on_face[(i + 1) % on_face.len()]))
                .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
                .sum::<f64>()
                * 0.5;
            assert!((rings[0].area / area - 1.0).abs() < 0.01, "{} is not {area} at {lat}, {lon}", rings[0].area);
        }
        let continent = rings_of(&[&[(-60.0, -100.0), (-60.0, 100.0), (60.0, 100.0), (60.0, -100.0)]]).unwrap();
        assert!(continent[0].area > 1.0);
    }
}
