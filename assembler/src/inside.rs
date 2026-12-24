//! Which areas a place lies in, after the areas themselves: latitude and longitude in
//! whole steps, no rounding, nothing that has been cut or simplified.

use atlas_geo::{Areas, Place};

/// So often the way from pole to pole is halved. The last halves are 0.09 degrees wide.
const HALVINGS: u32 = 11;

#[derive(Clone, Copy)]
pub struct Edge {
    pub from: Place,
    pub to: Place,
    pub area: u32,
}

impl Edge {
    /// Its latitudes, from south to north.
    pub fn lats(&self) -> [i32; 2] {
        [self.from.lat().min(self.to.lat()), self.from.lat().max(self.to.lat())]
    }

    /// Its longitudes, from west to east.
    pub fn lons(&self) -> [i32; 2] {
        [self.from.lon().min(self.to.lon()), self.from.lon().max(self.to.lon())]
    }
}

/// Edges in bands of latitude, among which those are found soon that pass a parallel. The first
/// band is the whole map, then come its two halves, their halves, and so on. An edge is in the
/// narrowest ones of which it touches no more than two. (In all bands of one width there would
/// be up to a thousand times as much of it.)
pub struct Inside {
    bands: Vec<Vec<Edge>>,
}

/// The edges of all rings.
pub fn edges(areas: &Areas) -> impl Iterator<Item = Edge> {
    (0..areas.len()).flat_map(|area| edges_of(areas, area))
}

/// Those of one area.
pub fn edges_of(areas: &Areas, area: usize) -> impl Iterator<Item = Edge> {
    let edge = move |places: &[Place], i: usize| Edge { from: places[i], to: places[(i + 1) % places.len()], area: area as u32 };
    areas.rings_of(area).flat_map(move |places| (0..places.len()).map(move |i| edge(places, i)))
}

/// The band around a latitude after so many halvings, counted through all of them.
fn band(halvings: u32, lat: i64) -> usize {
    let (bands, south) = (1 << halvings, i64::from(90 * Place::DEGREE));
    let here = (lat + south) * bands / (2 * south);
    (bands - 1 + here.min(bands - 1)) as usize
}

impl Inside {
    pub fn of(edges: impl Iterator<Item = Edge>) -> Self {
        let mut bands: Vec<Vec<Edge>> = (0..(2 << HALVINGS) - 1).map(|_| Vec::new()).collect();
        for edge in edges {
            let around = |halvings| edge.lats().map(|lat| band(halvings, lat.into()));
            let narrow = (0..=HALVINGS).rev().map(around).find(|[south, north]| north - south < 2);
            let [south, north] = narrow.expect("the whole map is one band");
            bands[south..=north].iter_mut().for_each(|band| band.push(edge));
        }
        Self { bands }
    }

    /// Every edge that is met on the way west from a place, along its parallel or just north of
    /// it. An odd number of edges of a ring: the place is inside of it. The place is given in
    /// half steps.
    pub fn west_of(&self, lat: i64, lon: i64) -> impl Iterator<Item = &Edge> {
        let near = (0..=HALVINGS).flat_map(move |halvings| &self.bands[band(halvings, lat.div_euclid(2))]);
        near.filter(move |edge| {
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
        let inside = Inside::of(edges(&areas));
        let degree = i64::from(Place::DEGREE);
        let at = |lat: i64, lon: i64| inside.any(lat * degree, lon * degree);
        assert!(at(-30, -90) && at(39, -99) && at(-39, -21), "land");
        assert!(!at(-15, -75) && !at(19, -41), "the lake");
        assert!(at(-5, -65) && at(9, -51), "the island");
        assert!(at(35, -25), "in both areas");
        assert!(at(45, -15), "in the other one");
        assert!(!at(-41, -90) && !at(0, -101) && !at(0, -19) && !at(45, -99) && !at(90, 180) && !at(-90, -180));
        // By ring: the island is in the lake and in the land, the lake in the land. (Four corners
        // each. From the middle of an edge that edge is not met.)
        let all: Vec<Edge> = edges(&areas).enumerate().map(|(i, edge)| Edge { area: i as u32 / 4, ..edge }).collect();
        let of_rings = Inside::of(all.iter().copied());
        let hole = all.iter().map(|edge| {
            let middle = |axis: fn(Place) -> i32| i64::from(axis(edge.from)) + i64::from(axis(edge.to));
            let west = of_rings.west_of(middle(Place::lat), middle(Place::lon));
            west.filter(|other| other.area != edge.area && (other.area < 3) == (edge.area < 3)).count() % 2 == 1
        });
        assert_eq!(hole.collect::<Vec<_>>(), [false, true, false, false].map(|hole| [hole; 4]).concat());
        for edge in &all {
            let middle = |axis: fn(Place) -> i32| i64::from(axis(edge.from)) + i64::from(axis(edge.to));
            assert!(of_rings.west_of(middle(Place::lat), middle(Place::lon)).all(|other| other.from != edge.from));
        }
    }

    /// Edges of every height at every latitude, from one pole to the other: each is found
    /// wherever it passes, once, and is in no more than two bands.
    #[test]
    fn an_edge_is_met_once_wherever_it_passes() {
        let pole = 90 * Place::DEGREE;
        let mut seed = 5u64;
        let mut random = |n: i64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 1) as i64 % n
        };
        let mut all = Vec::new();
        for i in 0..3000 {
            let south = random(2 * i64::from(pole)) - i64::from(pole);
            let north = (south + 1 + random(10i64.pow(1 + i % 10))).min(pole.into());
            let ends = [south, north].map(|lat| Place::new(lat as i32, 0).unwrap());
            if south < north {
                all.push(Edge { from: ends[(i % 2) as usize], to: ends[1 - (i % 2) as usize], area: all.len() as u32 });
            }
        }
        let map = [-pole, pole].map(|lat| Place::new(lat, 0).unwrap());
        all.push(Edge { from: map[0], to: map[1], area: all.len() as u32 });
        let inside = Inside::of(all.iter().copied());
        assert!(inside.bands.iter().map(Vec::len).sum::<usize>() <= 2 * all.len());
        for k in 0..2000 {
            // Anywhere, and at the ends of edges, where they begin or just do not.
            let edge = all[k % all.len()];
            let lat =
                [random(4 * i64::from(pole)) - 2 * i64::from(pole), 2 * i64::from(edge.lats()[k / 2 % 2]) - (k / 4 % 2) as i64][k % 2];
            let passes = |edge: &&Edge| 2 * i64::from(edge.lats()[0]) <= lat && lat < 2 * i64::from(edge.lats()[1]);
            let expected: Vec<u32> = all.iter().filter(passes).map(|edge| edge.area).collect();
            let mut met: Vec<u32> = inside.west_of(lat, 1).map(|edge| edge.area).collect();
            met.sort_unstable();
            assert_eq!(met, expected, "at {lat} half steps");
            assert_eq!(inside.west_of(lat, -1).count(), 0);
        }
    }
}
