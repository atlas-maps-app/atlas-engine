//! Which areas a place lies in, after the areas themselves: latitude and longitude in
//! whole steps, no rounding, nothing that has been cut or simplified.

use atlas_geo::{Areas, Place};

/// Bands of latitude, a tenth of a degree each. A place is compared with the edges of
/// its own band only.
const BANDS: usize = 1800;

#[derive(Clone, Copy)]
pub struct Edge {
    pub from: Place,
    pub to: Place,
    /// Counted through all areas.
    pub ring: u32,
    pub area: u32,
}

pub struct Inside {
    bands: Vec<Vec<Edge>>,
}

/// The edges of all rings.
pub fn edges(areas: &Areas) -> impl Iterator<Item = Edge> {
    let rings = (0..areas.len()).flat_map(|area| areas.rings_of(area).map(move |ring| (area as u32, ring)));
    rings.enumerate().flat_map(|(ring, (area, places))| {
        (0..places.len()).map(move |i| Edge { from: places[i], to: places[(i + 1) % places.len()], ring: ring as u32, area })
    })
}

fn band(lat: i64) -> usize {
    let south = i64::from(90 * Place::DEGREE);
    ((lat + south) * BANDS as i64 / (2 * south)).clamp(0, BANDS as i64 - 1) as usize
}

impl Inside {
    pub fn new(areas: &Areas) -> Self {
        Self::of(edges(areas))
    }

    pub fn of(edges: impl Iterator<Item = Edge>) -> Self {
        let mut bands: Vec<Vec<Edge>> = (0..BANDS).map(|_| Vec::new()).collect();
        for edge in edges {
            let (a, b) = (band(edge.from.lat().into()), band(edge.to.lat().into()));
            bands[a.min(b)..=a.max(b)].iter_mut().for_each(|band| band.push(edge));
        }
        Self { bands }
    }

    /// Every edge that is met on the way west from a place, along its parallel or just north of
    /// it. An odd number of edges of a ring: the place is inside of it. The place is given in
    /// half steps.
    pub fn west_of(&self, lat: i64, lon: i64) -> impl Iterator<Item = &Edge> {
        self.bands[band(lat.div_euclid(2))].iter().filter(move |edge| {
            let [(ay, ax), (by, bx)] = [edge.from, edge.to].map(|p| (2 * i64::from(p.lat()), 2 * i64::from(p.lon())));
            if (ay <= lat) == (by <= lat) {
                return false;
            }
            // Twice the area of the triangle with the place. Up to 5.2e19: too much for an i64.
            let side = i128::from(bx - ax) * i128::from(lat - ay) - i128::from(lon - ax) * i128::from(by - ay);
            (side < 0) == (by > ay) && side != 0
        })
    }

    /// Whether a place lies in any of the areas.
    pub fn any(&self, lat: i64, lon: i64) -> bool {
        let mut met: Vec<u32> = self.west_of(2 * lat, 2 * lon).map(|edge| edge.area).collect();
        met.sort_unstable();
        met.chunk_by(|a, b| a == b).any(|edges| edges.len() % 2 == 1)
    }

    /// Whether the middle of an edge lies in an odd number of the area's rings, not counting its
    /// own.
    pub fn others(&self, edge: Edge) -> bool {
        let middle = |axis: fn(Place) -> i32| i64::from(axis(edge.from)) + i64::from(axis(edge.to));
        let west = self.west_of(middle(Place::lat), middle(Place::lon));
        west.filter(|other| other.area == edge.area && other.ring != edge.ring).count() % 2 == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inside_is_an_odd_number_of_rings_of_one_area() {
        let square = |south: i32, west: i32, size: i32| {
            [[0, 0], [0, size], [size, size], [size, 0]]
                .map(|[y, x]| Place::new((south + y) * Place::DEGREE, (west + x) * Place::DEGREE).unwrap())
        };
        // One area with a lake and an island in it, and another one over its corner.
        let places = [square(-40, -100, 80), square(-20, -80, 40), square(-10, -70, 20), square(30, -30, 20)].concat();
        let areas = Areas::new(places, vec![4, 8, 12, 16], vec![3, 4]).unwrap();
        let inside = Inside::new(&areas);
        let degree = i64::from(Place::DEGREE);
        let at = |lat: i64, lon: i64| inside.any(lat * degree, lon * degree);
        assert!(at(-30, -90) && at(39, -99) && at(-39, -21), "land");
        assert!(!at(-15, -75) && !at(19, -41), "the lake");
        assert!(at(-5, -65) && at(9, -51), "the island");
        assert!(at(35, -25), "in both areas");
        assert!(at(45, -15), "in the other one");
        assert!(!at(-41, -90) && !at(0, -101) && !at(0, -19) && !at(45, -99) && !at(90, 180) && !at(-90, -180));
        // By ring: the island is in the lake and in the land, the lake in the land.
        let all: Vec<Edge> = edges(&areas).collect();
        let hole = [false, true, false, false].map(|hole| [hole; 4]).concat();
        assert_eq!(all.iter().map(|edge| inside.others(*edge)).collect::<Vec<_>>(), hole);
    }
}
