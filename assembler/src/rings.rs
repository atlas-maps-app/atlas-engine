//! From areas on a map, which ends at 180 degrees and at the poles, to outlines on a globe,
//! which does not.

use crate::sine::sine_and_cosine;
use atlas_geo::{Areas, Place, WGS84_A, WGS84_B, WGS84_E2};
use atlas_math::DVec3;
use std::cmp::Ordering;
use std::collections::HashMap;

/// A way over the map, from place to place.
pub type Way = Vec<Place>;

/// An outline on the globe, closed, with the area on its left. Directions from the centre,
/// in unit space. Between two of them it runs in a plane with the centre.
pub struct Ring {
    pub points: Vec<DVec3>,
    /// What it encloses, on its left or on its right: as on the faces of the cube, planes at the
    /// distance 1, where those show it largest. Endless if it reaches the other half of the globe.
    pub area: f64,
}

/// So far may an outline be from where the map has it, in parts of the Earth's radius: 5 mm, less
/// than half a step of the map.
const OFF: f64 = 0.005 / WGS84_A;
/// No way between two points is longer, in steps. (From half of the globe on, the straight one goes
/// the other way round.)
const LONGEST: f64 = 10.0 * Place::DEGREE as f64;
/// All curves together have no more points than this, their ends not counted. (Those of Natural
/// Earth's finest land have 1.6 million. An edge from pole to pole, half way round the globe, has
/// 57,000.)
const POINTS: usize = 10_000_000;
const EAST: i32 = 180 * Place::DEGREE;
const POLE: i32 = 90 * Place::DEGREE;

/// Where on the globe a place is. On the map some have several longitudes.
pub fn key(p: Place) -> (i32, i32) {
    let lon = if p.lat().abs() == POLE {
        0
    } else if p.lon() == -EAST {
        EAST
    } else {
        p.lon()
    };
    (p.lat(), lon)
}

/// The direction of a place in unit space, from latitude and longitude in steps.
///
/// The meridians of 0, 90 and 180 degrees go through the middle of the cube's faces, where on all
/// levels but the first the tiles have a border. What is on them is so to the last bit. (The sine of
/// 180 degrees is 1.2e-16 for a computer. With that a coast along such a meridian would be in the
/// tile on one side of the border here, and in the one on the other side there.)
pub fn direction(lat: f64, lon: f64) -> DVec3 {
    let [[up, out], [y, x]] = [lat, lon].map(sine_and_cosine);
    // Out to the surface of the ellipsoid, whose axes are 1 here.
    let far = 1.0 / (1.0 - WGS84_E2 * up * up).sqrt();
    DVec3::new(far * out * x, far * out * y, far * (WGS84_B / WGS84_A) * up)
}

/// An edge of the map on the globe, without its last point. It is straight in latitude and
/// longitude, which on the globe is a curve, and goes in as many parts as that asks for.
pub fn along(a: Place, b: Place) -> impl ExactSizeIterator<Item = DVec3> {
    let [from, to] = [a, b].map(|p| [p.lat(), p.lon()].map(f64::from));
    let steps = [to[0] - from[0], to[1] - from[1]];
    let radians = |steps: f64| (steps / f64::from(Place::DEGREE)).to_radians();
    // Its latitudes farthest from the equator and nearest to it, which may be on the way.
    let [far, near] = {
        let [a, b] = [from[0].abs(), to[0].abs()];
        [a.max(b), if (from[0] < 0.0) == (to[0] < 0.0) { a.min(b) } else { 0.0 }].map(sine_and_cosine)
    };
    let [north, east] = steps.map(radians);
    let long = (north * north + east * near[1] * (east * near[1])).sqrt();
    // What goes evenly by `north` and `east` leaves the straight way over the globe like something
    // that is pulled aside, by `east` times the sine of the latitude times what is in brackets. (So
    // along a meridian it is straight, and along the equator.) In the middle it is off by an
    // eighth of that. If it is pulled everywhere as much as where that is most:
    let off = east.abs() * far[0] * (long + north * north / long) / 8.0;
    // Each of so many parts is off by the square of that less.
    let parts = (off / OFF).sqrt().max(steps[0].abs().max(steps[1].abs()) / LONGEST).ceil().max(1.0);
    (0..parts as u32).map(move |part| {
        let t = f64::from(part) / parts;
        direction(from[0] + t * steps[0], from[1] + t * steps[1])
    })
}

/// Refuses ways whose curves have too many points.
pub fn check<'a>(ways: impl Iterator<Item = &'a Way>) -> Result<(), String> {
    check_edges(ways.flat_map(|way| way.windows(2)).map(|two| [two[0], two[1]]))
}

/// Refuses edges whose curves have too many points, before anybody makes them.
pub fn check_edges(edges: impl Iterator<Item = [Place; 2]>) -> Result<(), String> {
    let points: usize = edges.map(|[a, b]| along(a, b).len() - 1).sum();
    if points > POINTS { Err(format!("outlines with more than {POINTS} points on their curves")) } else { Ok(()) }
}

/// Ways that follow each other, on the globe.
pub fn over_the_globe(ways: &[Way]) -> impl Iterator<Item = DVec3> {
    let end = ways.last().and_then(|way| way.last()).map(|p| direction(f64::from(p.lat()), f64::from(p.lon())));
    ways.iter().flat_map(|way| way.windows(2)).flat_map(|two| along(two[0], two[1])).chain(end)
}

/// All outlines, as rings on the globe. One after the other: a long edge has many points.
pub fn rings(one: &Areas) -> Result<impl Iterator<Item = Ring>, String> {
    let outlines = outlines(one)?;
    check(outlines.iter().flatten())?;
    let ring = |ways: Vec<Way>| {
        let points: Vec<DVec3> = ways.iter().flat_map(|way| way.windows(2)).flat_map(|two| along(two[0], two[1])).collect();
        Ring { area: enclosed(&points), points }
    };
    Ok(outlines.into_iter().map(ring))
}

/// All outlines, without the cuts that a map makes along 180 degrees and at the poles. Each is
/// closed on the globe, and on the map one way or several, end to beginning, from an end of the
/// map to an end of the map. A way that is closed there ends with its first place. The area is
/// one, as [`crate::union`] makes it: on the left of all its rings. And as there every hole has an
/// outline of its own, also where it touches another one in a corner.
pub fn outlines(one: &Areas) -> Result<Vec<Vec<Way>>, String> {
    let is_end = |p: Place| p.lon().abs() == EAST || p.lat().abs() == POLE;
    let mut ways = Vec::new();
    let mut seam = Vec::new();
    for places in one.rings() {
        let n = places.len();
        let at = |i: usize| places[i % n];
        // Each way goes from an end of the map to the next time that it comes to one, if it does.
        let first = (0..n).find(|i| is_end(at(*i))).unwrap_or(0);
        let mut way = vec![at(first)];
        for i in first..first + n {
            let (a, b) = (at(i), at(i + 1));
            way.push(b);
            if !is_end(b) {
                continue;
            }
            let way = std::mem::replace(&mut way, vec![b]);
            if a.lon() == b.lon() && a.lon().abs() == EAST {
                seam.push((a.lat(), b.lat()));
            } else if a.lat() != b.lat() || a.lat().abs() != POLE {
                ways.push(way);
            }
        }
        ways.push(way);
    }
    ways.retain(|way| way.len() > 1);
    let left = left_over(&seam, &ways);
    ways.extend(left);
    join(ways)
}

/// The edges along 180 degrees, from both ends of the map, laid on each other. Where one
/// goes north and one goes south there is land on both sides, and no coast. What is left
/// over are short stretches where the two ends do not fit, from where one of the ways ends to the
/// next such place.
fn left_over(seam: &[(i32, i32)], ways: &[Way]) -> Vec<Way> {
    let there = ways.iter().flat_map(|way| [way[0], way[way.len() - 1]]).filter(|p| p.lon().abs() == EAST);
    let edges = seam.iter().flat_map(|(from, to)| [(*from, 1), (*to, -1)]);
    let mut ends: Vec<(i32, i32)> = edges.chain(there.map(|p| (p.lat(), 0))).collect();
    ends.sort_unstable();
    let mut left = Vec::new();
    let mut north = 0;
    for two in ends.windows(2) {
        // How many more edges go north here than south.
        north += two[0].1;
        let [low, high] = [two[0].0, two[1].0].map(|lat| Place::new(lat, EAST).expect("the latitude of a place"));
        if low != high {
            for _ in 0..north.abs() {
                left.push(if north > 0 { vec![low, high] } else { vec![high, low] });
            }
        }
    }
    left
}

/// The direction from a place to another one, in steps to the east and to the north. Before that: at
/// a pole, where all meridians are one place, which of them it is on, against the clock.
type Direction = (i64, [i64; 2]);

fn direction_to(to: Place, from: Place) -> Direction {
    let [[lon, lat], [to_lon, to_lat]] = [from, to].map(|p| [p.lon(), p.lat()].map(i64::from));
    let meridian = if from.lat().abs() == POLE { lon * lat.signum() } else { 0 };
    (meridian.rem_euclid(2 * i64::from(EAST)), [to_lon - lon, to_lat - lat])
}

/// The order of directions against the clock.
fn against_the_clock((meridian, a): Direction, (other, b): Direction) -> Ordering {
    let is_south = |[east, north]: [i64; 2]| north < 0 || (north == 0 && east < 0);
    let left = i128::from(a[0]) * i128::from(b[1]) - i128::from(a[1]) * i128::from(b[0]);
    meridian.cmp(&other).then(is_south(a).cmp(&is_south(b))).then(0.cmp(&left))
}

/// Joins ways, end to beginning, until all are closed. Where several go on, each does with the one
/// that has the same part of what is outside on its right: the first one against the clock from
/// where it comes from.
fn join(mut ways: Vec<Way>) -> Result<Vec<Vec<Way>>, String> {
    let mut beginnings: HashMap<(i32, i32), Vec<(Direction, usize)>> = HashMap::new();
    for (i, way) in ways.iter().enumerate() {
        beginnings.entry(key(way[0])).or_default().push((direction_to(way[1], way[0]), i));
    }
    beginnings.values_mut().for_each(|there| there.sort_unstable_by(|a, b| against_the_clock(a.0, b.0)));
    let next = |way: &Way| {
        let (end, before) = (way[way.len() - 1], way[way.len() - 2]);
        let there = beginnings.get(&key(end)).ok_or_else(|| format!("an outline ends at {end:?} and none goes on there"))?;
        let from = direction_to(before, end);
        let after = there.partition_point(|(to, _)| against_the_clock(*to, from).is_le());
        Ok::<usize, String>(there.get(after).unwrap_or(&there[0]).1)
    };
    let follows = ways.iter().map(next).collect::<Result<Vec<usize>, String>>()?;
    let mut outlines = Vec::new();
    for first in 0..ways.len() {
        let mut outline = Vec::new();
        let mut i = first;
        // (What is joined already is empty.)
        while !ways[i].is_empty() {
            outline.push(std::mem::take(&mut ways[i]));
            i = follows[i];
        }
        if !outline.is_empty() {
            outlines.push(outline);
        }
    }
    Ok(outlines)
}

/// See [`Ring::area`].
fn enclosed(ring: &[DVec3]) -> f64 {
    let first = ring[0];
    // What is opposite to its first point has no direction from there, and close to that the sum
    // below goes wrong. But a ring that reaches the other half of the globe is not small.
    if ring.iter().any(|p| first.dot(*p) < 0.0) {
        return f64::INFINITY;
    }
    // The solid angles of the triangles between that point and all edges (A. van Oosterom and J.
    // Strackee, "The solid angle of a plane triangle", 1983). Those that go round the other way
    // count less than nothing. It does not matter where its points are, nor how many are there.
    let triangle = |(i, a): (usize, &DVec3)| {
        let b = ring[(i + 1) % ring.len()];
        let volume = (*a - first).cross(b - first).dot(first);
        2.0 * volume.atan2(1.0 + first.dot(*a) + a.dot(b) + b.dot(first))
    };
    let all: f64 = ring.iter().enumerate().map(triangle).sum();
    // Away from the middle of a face everything is larger on it.
    let out = ring.iter().map(|p| p.x.abs().max(p.y.abs()).max(p.z.abs())).fold(1.0, f64::min);
    all.abs() / (out * out * out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_geo::cube;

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
        super::rings(&crate::union(&[areas]).unwrap()).map(Iterator::collect)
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

    /// Where tiles have a border on every level but the first.
    #[test]
    fn what_is_on_the_middle_of_a_face_is_there_to_the_last_bit() {
        let degree = f64::from(Place::DEGREE);
        for lat in (-90..=90).map(|lat| 0.999 * f64::from(lat) * degree) {
            for lon in [0.0, 180.0, -180.0].map(|lon| lon * degree) {
                let at = direction(lat, lon);
                assert!(at.y == 0.0 && (at.x > 0.0) == (lon == 0.0), "{at:?}");
            }
            for lon in [90.0, -90.0].map(|lon| lon * degree) {
                let at = direction(lat, lon);
                assert!(at.x == 0.0 && (at.y > 0.0) == (lon > 0.0), "{at:?}");
            }
            // And nothing else is.
            assert!([direction(lat, 1.0), direction(lat, 90.0 * degree - 1.0)].iter().all(|at| at.x > 0.0 && at.y > 0.0));
        }
        for lon in (-180..=180).map(|lon| f64::from(lon) * degree) {
            assert_eq!([90.0, -90.0].map(|lat| direction(lat * degree, lon)), [DVec3::Z, -DVec3::Z]);
            assert_eq!(direction(0.0, lon).z, 0.0);
        }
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
        // (There were 901, in tenths of a degree, off by up to 1.3 m. Outlines closer to each other
        // than that could cross on the globe. Now there are as many as it takes to be off by 5 mm at
        // most, less than half a step of the map. At 60 degrees half of that is along the axis.)
        assert_eq!(along, 13_053 + 1);
        for two in rings[0].points.windows(2).filter(|two| two.iter().all(|p| (p.z - north).abs() < 1e-12)) {
            let middle = ((two[0] + two[1]) * 0.5).normalize();
            assert!((middle.z - north) * atlas_geo::WGS84_A < 0.0026, "off by {} m", (middle.z - north) * atlas_geo::WGS84_A);
        }
    }

    #[test]
    fn an_edge_in_any_direction_is_where_the_map_has_it() {
        // Half a step of the map is 5.6 mm. Where the map has the middle of a part, against where
        // the way over the globe has it.
        let step = f64::to_radians(1.0 / f64::from(Place::DEGREE)) * atlas_geo::WGS84_A;
        let mut most = 0.0f64;
        for i in 0..400 {
            let part = |k: f64| (f64::from(i) * k).fract() * 2.0 - 1.0;
            let (a, b) = (place(89.0 * part(0.618_034), 179.0 * part(0.754_878)), place(89.0 * part(0.569_840), 179.0 * part(0.324_718)));
            let points: Vec<DVec3> = along(a, b).chain([direction(f64::from(b.lat()), f64::from(b.lon()))]).collect();
            let n = points.len() - 1;
            for k in [0, n / 3, n / 2, n - 1] {
                let t = (k as f64 + 0.5) / n as f64;
                let [lat, lon] = [[a.lat(), b.lat()], [a.lon(), b.lon()]].map(|[a, b]| f64::from(a) + t * (f64::from(b) - f64::from(a)));
                let (map, from, to) = (direction(lat, lon), points[k], points[k + 1]);
                let along = (to - from).normalize();
                most = most.max(((map - from) - along * (map - from).dot(along)).cross(map).length() * atlas_geo::WGS84_A);
            }
        }
        assert!((0.7 * 0.5..0.5).contains(&(most / step)), "off by {most} m, a step is {step}");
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
            // (There were 3600, in tenths of a degree. Now as many as it takes to be off by 5 mm.)
            assert_eq!(rings[0].points.len(), 2 * 23_589);
            let cap = band(67.5, 90.0, 360.0);
            assert!((covered(&rings) - cap).abs() < 1e-6, "{} is not {cap}", covered(&rings));
            // All the world but that continent.
            let rest: &[(f64, f64)] = &[(coast, -180.0), (coast, 180.0), (-pole, 180.0), (-pole, -180.0)];
            assert!((covered(&rings_of(&[rest]).unwrap()) + cap - 4.0 * std::f64::consts::PI).abs() < 1e-6);
        }
    }

    /// However many of its corners are in one place. (The middle of a ring was the mean of them, and
    /// its size what it encloses as seen from there: with most of them on one side it could be next to
    /// nothing, and half of the Earth was left out as too small.)
    #[test]
    fn a_ring_has_its_size_wherever_its_corners_are() {
        for (i, wide) in [0.01, 0.1, 1.0, 10.0, 60.0, 180.0, 300.0].into_iter().enumerate() {
            for (south, high) in [(-90.0, 180.0), (-90.0, 90.0), (-60.0, 60.0), (10.0, 30.0), (-20.0, 1.0), (89.0, 0.9), (44.0, 0.01)] {
                let west = [-180.0, -170.0, -37.0][i % 3];
                let [north, east] = [south + high, west + wide];
                // All of them on a hundredth of the eastern side, or in its middle, or none.
                for (from, corners) in [(0.0, 0), (0.0, 5000), (0.99, 5000), (0.5, 20_000)] {
                    let side = (0..corners).map(|k| (south + high * (from + 0.01 * f64::from(k + 1) / f64::from(corners + 1)), east));
                    let mut ring: Vec<_> =
                        [(north, west), (south, west), (south, east)].into_iter().chain(side).chain([(north, east)]).collect();
                    ring.dedup_by_key(|(lat, lon)| place(*lat, *lon));
                    let rings = rings_of(&[&ring]).unwrap();
                    assert_eq!(rings.len(), 1);
                    // On a face things are 1 to 5.2 times as large as on the globe.
                    let least = band(south, north, wide).min(4.0 * std::f64::consts::PI - band(south, north, wide));
                    let area = rings[0].area;
                    assert!(
                        area > 0.999 * least,
                        "{area} and not {least}: {wide} by {high} degrees from {south}, {corners} corners from {from}"
                    );
                    assert!(area < 5.21 * least || area.is_infinite() && wide.max(high) > 60.0, "{area} and not {least}: {wide} by {high}");
                }
            }
        }
    }

    /// Two continents on opposite sides of the globe with a bridge between them. All that goes round
    /// one side goes round the other the other way.
    #[test]
    fn what_is_on_both_sides_of_the_globe_is_not_small() {
        let coast = [
            (-40.0, -130.0),
            (-40.0, -50.0),
            (-0.1, -50.0),
            (-0.1, 50.0),
            (-40.0, 50.0),
            (-40.0, 130.0),
            (40.0, 130.0),
            (40.0, 50.0),
            (0.1, 50.0),
            (0.1, -50.0),
            (40.0, -50.0),
            (40.0, -130.0),
        ];
        let rings = rings_of(&[&coast]).unwrap();
        let points = &rings[0].points;
        let around = (0..points.len()).fold(DVec3::ZERO, |sum, i| sum + points[i].cross(points[(i + 1) % points.len()]));
        assert!(around.length() < 0.02 && rings[0].area > 1.0, "{around:?} {}", rings[0].area);
    }

    /// As many points as the curve of an edge asks for: a meridian is straight on the globe, and so is
    /// the equator. (There was one every 320th of a degree: 80 triangles from pole to pole took 470 MB.)
    #[test]
    fn a_straight_edge_has_few_points() {
        let points = |a: (f64, f64), b: (f64, f64)| along(place(a.0, a.1), place(b.0, b.1)).count();
        assert_eq!(points((-90.0, 12.0), (90.0, 12.0)), 18);
        assert_eq!(points((0.0, -180.0), (0.0, 180.0)), 36);
        assert_eq!(points((3.0, 4.0), (3.0, 4.000_000_1)), 1);
        // Half a degree to the east from pole to pole. Across the globe there are 57,000.
        assert!((1000..5000).contains(&points((-89.0, 0.0), (89.0, 0.5))), "{}", points((-89.0, 0.0), (89.0, 0.5)));
        // As short a part as before is only where it goes as far north as east near a pole.
        assert!((300..=330).contains(&points((88.0, 0.0), (89.0, 1.0))), "{}", points((88.0, 0.0), (89.0, 1.0)));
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
