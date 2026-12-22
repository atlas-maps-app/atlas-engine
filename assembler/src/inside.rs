//! Which areas a place lies in, after the areas themselves: latitude and longitude in
//! whole steps, no rounding, nothing that has been cut or simplified.

use atlas_geo::{Areas, Place};

/// Bands of latitude, a tenth of a degree each. A place is compared with the edges of
/// its own band only.
const BANDS: usize = 1800;

struct Edge {
    from: Place,
    to: Place,
    ring: u32,
    area: u32,
}

pub struct Inside {
    bands: Vec<Vec<Edge>>,
}

fn band(lat: i64) -> usize {
    let south = i64::from(90 * Place::DEGREE);
    ((lat + south) * BANDS as i64 / (2 * south)).clamp(0, BANDS as i64 - 1) as usize
}

impl Inside {
    /// Rings are counted through all areas.
    pub fn new(areas: &Areas) -> Self {
        let mut bands: Vec<Vec<Edge>> = (0..BANDS).map(|_| Vec::new()).collect();
        let mut ring = 0;
        for area in 0..areas.len() {
            for places in areas.rings_of(area) {
                for (i, &from) in places.iter().enumerate() {
                    let to = places[(i + 1) % places.len()];
                    let (a, b) = (band(from.lat().into()), band(to.lat().into()));
                    for edges in &mut bands[a.min(b)..=a.max(b)] {
                        edges.push(Edge { from, to, ring, area: area as u32 });
                    }
                }
                ring += 1;
            }
        }
        Self { bands }
    }

    /// The ring and the area of every edge that is met on the way west from a place, along
    /// its parallel. An odd number of edges of a ring: the place is inside of it.
    fn west_of(&self, lat: i64, lon: i64) -> impl Iterator<Item = (u32, u32)> {
        self.bands[band(lat)].iter().filter_map(move |edge| {
            let [(ay, ax), (by, bx)] = [edge.from, edge.to].map(|p| (i64::from(p.lat()), i64::from(p.lon())));
            if (ay <= lat) == (by <= lat) {
                return None;
            }
            // Twice the area of the triangle with the place. Up to 1.3e19: too much for an i64.
            let side = i128::from(bx - ax) * i128::from(lat - ay) - i128::from(lon - ax) * i128::from(by - ay);
            ((side < 0) == (by > ay) && side != 0).then_some((edge.ring, edge.area))
        })
    }

    /// Whether a place lies in any of the areas.
    pub fn any(&self, lat: i64, lon: i64) -> bool {
        let mut met: Vec<u32> = self.west_of(lat, lon).map(|(_, area)| area).collect();
        met.sort_unstable();
        met.chunk_by(|a, b| a == b).any(|edges| edges.len() % 2 == 1)
    }

    /// Whether a place lies in an odd number of the area's rings, not counting one.
    pub fn others(&self, area: u32, but: u32, place: Place) -> bool {
        self.west_of(place.lat().into(), place.lon().into()).filter(|(ring, a)| *a == area && *ring != but).count() % 2 == 1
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
        let inside = Inside::new(&Areas::new(places, vec![4, 8, 12, 16], vec![3, 4]).unwrap());
        let degree = i64::from(Place::DEGREE);
        let at = |lat: i64, lon: i64| inside.any(lat * degree, lon * degree);
        assert!(at(-30, -90) && at(39, -99) && at(-39, -21), "land");
        assert!(!at(-15, -75) && !at(19, -41), "the lake");
        assert!(at(-5, -65) && at(9, -51), "the island");
        assert!(at(35, -25), "in both areas");
        assert!(at(45, -15), "in the other one");
        assert!(!at(-41, -90) && !at(0, -101) && !at(0, -19) && !at(45, -99) && !at(90, 180) && !at(-90, -180));
        // By ring: the island is in the lake and in the land, the lake in the land.
        let corner = |south, west| Place::new(south * Place::DEGREE, west * Place::DEGREE).unwrap();
        assert!(inside.others(0, 1, corner(-20, -80)) && !inside.others(0, 2, corner(-10, -70)) && !inside.others(0, 0, corner(-40, -100)));
    }
}
