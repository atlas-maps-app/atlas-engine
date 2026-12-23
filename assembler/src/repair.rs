//! What maps have and the Earth has not: gaps between what was drawn apart, and outlines that
//! end just before the map does.

use crate::rings::{Way, outlines};
use crate::union::union;
use atlas_geo::{Areas, Place};

/// Of the sphere with the surface of the ellipsoid.
const EARTH_RADIUS_KM: f64 = 6371.007;
/// Its surface.
const EARTH_SQUARE_KM: f64 = 4.0 * std::f64::consts::PI * EARTH_RADIUS_KM * EARTH_RADIUS_KM;
/// The map, twice, in square steps.
const MAP: i128 = 2 * (360 * Place::DEGREE as i128) * (180 * Place::DEGREE as i128);
/// Its corners with the clock. At each begins one of its four ends: the south pole, 180 degrees
/// west, the north pole, 180 degrees east.
const CORNERS: [Place; 4] = [corner(-90, 180), corner(-90, -180), corner(90, -180), corner(90, 180)];

const fn corner(lat: i32, lon: i32) -> Place {
    Place::new(lat * Place::DEGREE, lon * Place::DEGREE).expect("a corner of the map")
}

/// The same without its holes of less than so many square kilometres, and without what lies in
/// them: where areas should touch and do not quite. The area is one, as [`union`] makes it. Refuses
/// what [`union`] does.
pub fn filled(one: &Areas, smallest: f64) -> Result<Areas, String> {
    let (mut places, mut ring_ends, mut area_ends) = (Vec::new(), Vec::new(), Vec::new());
    for (rings, _) in holes(one).filter(|(_, size)| *size < smallest) {
        for ring in rings {
            places.extend(ring);
            ring_ends.push(places.len() as u32);
        }
        // Each is an area of its own, and all that is in it is in that.
        area_ends.push(ring_ends.len() as u32);
    }
    if area_ends.is_empty() {
        return Ok(one.clone());
    }
    // Nothing crosses, so nothing moves.
    let gaps = Areas::new(places, ring_ends, area_ends).expect("rings of an area");
    union(&[one.clone(), gaps])
}

/// The holes in what [`union`] made, each as the rings of an area on the map, and how many square
/// kilometres it has. It has several rings if it lies across the 180th meridian, where a map ends
/// on two sides. One around a pole goes from side to side, and ends with the map. (More than half
/// of the map is no hole in it.)
pub fn holes(one: &Areas) -> impl Iterator<Item = (Vec<Vec<Place>>, f64)> {
    let outlines = outlines(one).expect("outlines of an area are closed");
    outlines.into_iter().filter_map(|ways| {
        let mut rings: Vec<Way> = ways.into_iter().map(ring).collect();
        // What is on the right of an outline is what is on the right of all of its rings together,
        // and besides the whole map as often as they go round it. In whole numbers: of a hole a
        // step wide and long the size is about as small as the error of its size.
        let right = -rings.iter().map(|ring| twice_area(ring)).sum::<i128>();
        let (maps, hole) = (right.div_euclid(MAP), right.rem_euclid(MAP));
        if hole == 0 || hole > MAP / 2 {
            return None;
        }
        let size = -rings.iter().map(|ring| square_km(ring)).sum::<f64>() - maps as f64 * EARTH_SQUARE_KM;
        if maps % 2 != 0 {
            rings.push(CORNERS.to_vec());
        }
        rings.retain(|ring| ring.len() > 2);
        Some((rings, size))
    })
}

/// A way as a ring. If it is not closed it goes on along the ends of the map, with the clock, to
/// the one where it began.
fn ring(mut way: Way) -> Way {
    let [first, last] = [way[0], way[way.len() - 1]];
    if first != last {
        // Which end a place is on. In a corner: the one that begins there.
        let [south, west, north, east] = [CORNERS[0].lat(), CORNERS[1].lon(), CORNERS[2].lat(), CORNERS[3].lon()];
        let end = |p: Place| {
            let on = [p.lat() == south, p.lon() == west, p.lat() == north, p.lon() == east];
            (0..4).find(|i| on[*i] && !on[(i + 1) % 4]).expect("a way ends where the map does")
        };
        let (mut at, to) = (end(last), end(first));
        while at != to {
            at = (at + 1) % 4;
            way.push(CORNERS[at]);
        }
    }
    if way.len() > 1 && way[way.len() - 1] == first {
        way.pop();
    }
    way
}

/// On the map, in square steps. Less than 0 if that is on the right of the ring.
fn twice_area(ring: &[Place]) -> i128 {
    let cross = |(i, a): (usize, &Place)| {
        let b = ring[(i + 1) % ring.len()];
        i128::from(a.lon()) * i128::from(b.lat()) - i128::from(b.lon()) * i128::from(a.lat())
    };
    ring.iter().enumerate().map(cross).sum()
}

/// What a ring encloses, on a globe that is a sphere. Less than 0 if that is on its right.
pub fn square_km(ring: &[Place]) -> f64 {
    let [lat, lon] = [Place::lat, Place::lon].map(|axis| move |p: Place| (f64::from(axis(p)) / f64::from(Place::DEGREE)).to_radians());
    // Below every edge there is a strip down to the parallel of the first corner. How high it
    // is, along the axis of the Earth, is the mean of the sine of all latitudes on the edge.
    let height = |a: Place, b: Place| {
        let (middle, half) = ((lat(a) + lat(b)) * 0.5, (lat(b) - lat(a)) * 0.5);
        middle.sin() * if half == 0.0 { 1.0 } else { half.sin() / half }
    };
    let edges = (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()]));
    let strips = edges.map(|(a, b)| (lon(a) - lon(b)) * (height(a, b) - lat(ring[0]).sin()));
    strips.sum::<f64>() * EARTH_RADIUS_KM * EARTH_RADIUS_KM
}

/// The same with every place on the end of the map, at 180 degrees, that is less than so many
/// steps from it. What goes on behind it has no coast there.
pub fn up_to_the_end(areas: &Areas, steps: i32) -> Areas {
    let end = 180 * Place::DEGREE;
    let moved = |p: &Place| {
        let near = end - p.lon().abs() < steps;
        Place::new(p.lat(), if near { end * p.lon().signum() } else { p.lon() }).expect("the latitude of a place")
    };
    let (mut places, mut ring_ends, mut area_ends) = (Vec::with_capacity(areas.places().len()), Vec::new(), Vec::new());
    for area in 0..areas.len() {
        let rings = ring_ends.len();
        for ring in areas.rings_of(area) {
            let mut ring: Vec<Place> = ring.iter().map(moved).collect();
            // Corners that were beside each other may be one now.
            ring.dedup();
            while ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            if ring.len() > 2 {
                places.append(&mut ring);
                ring_ends.push(places.len() as u32);
            }
        }
        if ring_ends.len() > rings {
            area_ends.push(ring_ends.len() as u32);
        }
    }
    Areas::new(places, ring_ends, area_ends).expect("rings of three corners or more")
}
