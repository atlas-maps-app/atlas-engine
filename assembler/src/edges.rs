//! Coasts and borders, and how far it is to the nearest one.

use atlas_geo::{Areas, Lines, Place, geodetic_to_ecef};
use atlas_math::DVec3;

/// So many edges are asked one by one.
const FEW: usize = 8;

/// Coasts and borders: straight from one place to another one, in metres from the middle of the Earth.
///
/// They are in a box, one half of them is in a box of its own, the others in another one, and so on until
/// there are [`FEW`] in each. Whoever looks for the nearest one leaves out all boxes that are farther away
/// than one that was found.
#[derive(Clone, Debug)]
pub struct Edges {
    all: Vec<[DVec3; 2]>,
    /// The corners of the boxes. The halves of box n are in box 2 n + 1 and in box 2 n + 2.
    boxes: Vec<[[f64; 3]; 2]>,
}

fn numbers(at: DVec3) -> [f64; 3] {
    [at.x, at.y, at.z]
}

impl Edges {
    pub fn new(areas: &Areas, lines: &Lines) -> Self {
        let coasts = areas.rings().flat_map(|ring| (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]]));
        let borders = lines.courses().flat_map(|course| course.windows(2).map(|two| [two[0], two[1]]));
        let edges = coasts.filter(|coast| !is_end_of_map(coast)).chain(borders);
        Self::of(edges.map(|edge| edge.map(|place| geodetic_to_ecef(place.geodetic(0.0)))).collect())
    }

    pub(crate) fn of(mut all: Vec<[DVec3; 2]>) -> Self {
        let mut boxes = Vec::new();
        put(&mut all, 0, &mut boxes);
        Self { all, boxes }
    }

    /// How far it is from a place to the nearest one, metres.
    pub(crate) fn room(&self, place: Place) -> f64 {
        let mut squared = f64::INFINITY;
        self.look(geodetic_to_ecef(place.geodetic(0.0)), 0, 0, self.all.len(), &mut squared);
        squared.sqrt()
    }

    /// Whether one of those from `first` up to `end`, which are all of a box, is nearer than what was found.
    fn look(&self, at: DVec3, n: usize, first: usize, end: usize, squared: &mut f64) {
        if end - first <= FEW {
            for [from, to] in &self.all[first..end] {
                *squared = squared.min(self::squared(at, &[*from, *to]));
            }
            return;
        }
        let half = first + (end - first) / 2;
        let mut halves = [(2 * n + 1, first, half), (2 * n + 2, half, end)].map(|(n, first, end)| (self.to_box(at, n), n, first, end));
        if halves[0].0 > halves[1].0 {
            halves.reverse();
        }
        for (far, n, first, end) in halves {
            if far < *squared {
                self.look(at, n, first, end, squared);
            }
        }
    }

    /// How far it is to a box, squared.
    fn to_box(&self, at: DVec3, n: usize) -> f64 {
        let [low, high] = self.boxes[n];
        let at = numbers(at);
        (0..3).map(|k| (low[k] - at[k]).max(at[k] - high[k]).max(0.0).powi(2)).sum()
    }
}

/// How far a point is from the nearest one of an edge, times itself.
pub(crate) fn squared(at: DVec3, [from, to]: &[DVec3; 2]) -> f64 {
    let (along, there) = (*to - *from, at - *from);
    let t = (along.dot(there) / along.dot(along)).clamp(0.0, 1.0);
    (there - along * t).length_squared()
}

/// Puts edges into box `n`, and each half of them into one of the next.
fn put(edges: &mut [[DVec3; 2]], n: usize, boxes: &mut Vec<[[f64; 3]; 2]>) {
    let mut around = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for at in edges.iter().flatten().map(|at| numbers(*at)) {
        around = [[0, 1, 2].map(|k| around[0][k].min(at[k])), [0, 1, 2].map(|k| around[1][k].max(at[k]))];
    }
    if boxes.len() <= n {
        boxes.resize(n + 1, around);
    }
    boxes[n] = around;
    if edges.len() > FEW {
        let long = |k: &usize| around[1][*k] - around[0][*k];
        let k = (0..3).max_by(|one, other| long(one).total_cmp(&long(other))).unwrap_or(0);
        let middle = |edge: &[DVec3; 2]| numbers(edge[0])[k] + numbers(edge[1])[k];
        let half = edges.len() / 2;
        edges.select_nth_unstable_by(half, |one, other| middle(one).total_cmp(&middle(other)));
        let (some, others) = edges.split_at_mut(half);
        put(some, 2 * n + 1, boxes);
        put(others, 2 * n + 2, boxes);
    }
}

/// Whether an edge runs along 180 degrees or a pole, where the map ends but the land does not.
fn is_end_of_map([from, to]: &[Place; 2]) -> bool {
    let (north, east) = (from.lat() == to.lat(), from.lon() == to.lon());
    north && from.lat().abs() == 90 * Place::DEGREE || east && from.lon().abs() == 180 * Place::DEGREE
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SplitMix64: a number from -1 to 1.
    fn next(state: &mut u64) -> f64 {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    /// Whatever the boxes leave out, the nearest one is among those that are asked.
    #[test]
    fn room_is_as_far_as_the_nearest_of_all_edges() {
        let mut state = 7;
        let mut place = |around: [f64; 2], far: f64| {
            let [lat, lon] = around.map(|n| n + far * next(&mut state));
            Place::from_degrees(lat.clamp(-90.0, 90.0), lon.clamp(-180.0, 180.0)).unwrap()
        };
        for count in [1, 7, 8, 9, 16, 17, 100, 1000] {
            // Most of them short, as on maps, in heaps here and there, and one in ten across half of the globe.
            let courses: Vec<Place> = (0..count)
                .flat_map(|i| {
                    let heap = [f64::from(i % 5) * 30.0 - 60.0, f64::from(i % 7) * 50.0 - 150.0];
                    if i % 10 == 9 { [place([0.0; 2], 90.0), place([0.0; 2], 170.0)] } else { [place(heap, 5.0), place(heap, 5.0)] }
                })
                .collect();
            let ends: Vec<u32> = (1..=count as u32).map(|i| 2 * i).collect();
            let lines = Lines::new(courses.clone(), ends.clone(), ends.iter().map(|end| end / 2).collect()).unwrap();
            let edges = Edges::new(&Areas::new(vec![], vec![], vec![]).unwrap(), &lines);
            for i in 0..200 {
                let at = if i % 2 == 0 { place([0.0; 2], 180.0) } else { courses[i % courses.len()] };
                let ecef = |place: Place| geodetic_to_ecef(place.geodetic(0.0));
                let to = |two: &[Place]| {
                    let [from, along] = [ecef(two[0]), ecef(two[1]) - ecef(two[0])];
                    let t = ((ecef(at) - from).dot(along) / along.dot(along)).clamp(0.0, 1.0);
                    (ecef(at) - from - along * t).length()
                };
                let nearest = courses.chunks(2).map(to).fold(f64::INFINITY, f64::min);
                assert!((edges.room(at) - nearest).abs() < 1e-6, "{at:?} among {count}: {} and {nearest}", edges.room(at));
            }
        }
        // And without any there is no end of it.
        let none = Edges::new(&Areas::new(vec![], vec![], vec![]).unwrap(), &Lines::new(vec![], vec![], vec![]).unwrap());
        assert_eq!(none.room(place([0.0; 2], 90.0)), f64::INFINITY);
    }
}
