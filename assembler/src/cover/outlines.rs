//! Outlines of many things on a map, and which cells of it are inside of each. In whole steps of a [`Place`], and nothing is rounded: a cell is
//! inside if its middle is, whichever part of the map is looked at.

use super::Sheet;
use atlas_geo::Place;
use std::collections::HashSet;
use std::ops::Range;

/// Cells to a degree, both ways, and how many steps of a [`Place`] one is wide. (An even number, so that there is a step in its middle.)
pub const PER_DEGREE: u32 = 20_000;
const STEP: i64 = DEGREE / PER_DEGREE as i64;
/// Cells along a side of a sheet, which is a 20th of a degree wide.
pub const CELLS: u32 = 1000;
const SIDE: i64 = CELLS as i64 * STEP;

const DEGREE: i64 = Place::DEGREE as i64;
/// Edges of a ring that are looked at together.
const TOGETHER: usize = 64;

/// In so many strips from south to north, or in fewer, an area is measured. In all of Switzerland 60 areas need more, and are off by 0.004 % at
/// the most. But rings in rings by the ten thousand, which nobody draws, would take minutes from corner to corner.
const STRIPS: usize = 10_000;

/// So many sheets may a country have, for each takes up to 100 bytes. Russia has about a million.
const MOST: usize = 2_000_000;

/// Which rings belong to something. What is inside of an odd number of them is inside of it.
pub type Rings = Range<u32>;

/// Corners, one after the other. It goes on from the last one to the first.
#[derive(Clone, Copy, Debug)]
struct Ring {
    start: u32,
    end: u32,
    /// The first of its [`Run`]s.
    run: u32,
}

/// Where some edges are that follow each other: [`TOGETHER`] of a ring, or what is left of it.
#[derive(Clone, Copy, Debug)]
struct Run {
    south: i32,
    north: i32,
    west: i32,
}

/// From the south-west to the north-east: latitudes and longitudes, with both ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Around {
    pub low: [i32; 2],
    pub high: [i32; 2],
}

impl Around {
    const NOTHING: Self = Self { low: [i32::MAX; 2], high: [i32::MIN; 2] };

    pub fn of(places: impl Iterator<Item = Place>) -> Self {
        places.map(|place| [place.lat(), place.lon()]).fold(Self::NOTHING, |all, at| Self {
            low: [0, 1].map(|i| all.low[i].min(at[i])),
            high: [0, 1].map(|i| all.high[i].max(at[i])),
        })
    }

    /// What is in both.
    pub fn and(&self, other: &Self) -> Option<Self> {
        let both = Self { low: [0, 1].map(|i| self.low[i].max(other.low[i])), high: [0, 1].map(|i| self.high[i].min(other.high[i])) };
        (0..2).all(|i| both.low[i] <= both.high[i]).then_some(both)
    }

    /// The sheets that it touches, counted from 180 degrees west and from the north pole on.
    pub fn sheets(&self) -> impl Iterator<Item = [u32; 2]> + use<> {
        // (The south pole is in the last row, and 180 degrees east in the last column.)
        let row = |lat: i32| ((90 * DEGREE - i64::from(lat)) / SIDE).min(180 * DEGREE / SIDE - 1) as u32;
        let column = |lon: i32| ((180 * DEGREE + i64::from(lon)) / SIDE).min(360 * DEGREE / SIDE - 1) as u32;
        let (rows, columns) = (row(self.high[0])..=row(self.low[0]), column(self.low[1])..=column(self.high[1]));
        rows.flat_map(move |y| columns.clone().map(move |x| [x, y]))
    }
}

/// Cells in rows from the north-west on. All is in steps of a [`Place`].
#[derive(Clone, Copy)]
struct Grid {
    /// The middle of the first cell.
    north: i64,
    west: i64,
    /// From one cell to the next.
    step: i64,
    columns: i64,
}

impl Grid {
    /// Every sheet of the Earth is a cell.
    const OF_SHEETS: Self = Self { north: 90 * DEGREE - SIDE / 2, west: SIDE / 2 - 180 * DEGREE, step: SIDE, columns: 360 * DEGREE / SIDE };

    fn of(Sheet { place: [x, y] }: Sheet) -> Self {
        let [north, west] = [90 * DEGREE - i64::from(y) * SIDE - STEP / 2, i64::from(x) * SIDE - 180 * DEGREE + STEP / 2];
        Self { north, west, step: STEP, columns: i64::from(CELLS) }
    }
}

/// `a` : `b`, up to the next whole number.
fn up(a: i64, b: i64) -> i64 {
    -(-a).div_euclid(b)
}

/// The ends of an edge, the southern one first. So everything is the same whichever way round it is told.
fn from_south(from: Place, to: Place) -> [Place; 2] {
    if from.lat() <= to.lat() { [from, to] } else { [to, from] }
}

/// At which longitude an edge from the south to the north is on a parallel between its ends, up to the next step.
fn on([south, north]: [Place; 2], lat: i64) -> i64 {
    let [[ay, ax], [by, bx]] = [south, north].map(|end| [end.lat(), end.lon()].map(i64::from));
    // (Up to 1.8e9 times 3.6e9: that fits.)
    ax + up((lat - ay) * (bx - ax), by - ay)
}

/// The same if it passes that parallel at all. It begins at its southern end and ends just before its northern one, so where two meet one
/// of them passes.
fn passes(from: Place, to: Place, lat: i64) -> Option<i64> {
    let edge = from_south(from, to);
    (i64::from(edge[0].lat()) <= lat && lat < i64::from(edge[1].lat())).then(|| on(edge, lat))
}

#[derive(Default)]
pub struct Outlines {
    corners: Vec<Place>,
    rings: Vec<Ring>,
    runs: Vec<Run>,
}

impl Outlines {
    /// With room for so many corners.
    pub fn new(corners: usize) -> Self {
        Self { corners: Vec::with_capacity(corners), ..Self::default() }
    }

    /// Adds a ring. A row of less than three corners is none.
    pub fn push(&mut self, corners: impl Iterator<Item = Place>) {
        let start = self.corners.len();
        self.corners.extend(corners);
        let end = self.corners.len();
        if end - start < 3 {
            self.corners.truncate(start);
            return;
        }
        self.rings.push(Ring { start: start as u32, end: end as u32, run: self.runs.len() as u32 });
        for first in (start..end).step_by(TOGETHER) {
            // With the end of the last edge.
            let corners = (first..=(first + TOGETHER).min(end)).map(|i| self.corners[if i == end { start } else { i }]);
            let Around { low: [south, west], high: [north, _] } = Around::of(corners);
            self.runs.push(Run { south, north, west });
        }
    }

    /// How many rings there are.
    pub fn len(&self) -> u32 {
        self.rings.len() as u32
    }

    /// How many corners they have.
    pub fn corners(&self, rings: Rings) -> usize {
        rings.map(|ring| self.corners_of(ring).len()).sum()
    }

    fn corners_of(&self, ring: u32) -> &[Place] {
        let Ring { start, end, .. } = self.rings[ring as usize];
        &self.corners[start as usize..end as usize]
    }

    pub fn around(&self, rings: Rings) -> Around {
        Around::of(rings.flat_map(|ring| self.corners_of(ring)).copied())
    }

    /// All edges that may pass a parallel from the first to the last of these, but not those that are only to the east of `east`.
    fn edges(&self, rings: Rings, [south, north]: [i64; 2], east: i64, mut see: impl FnMut(Place, Place)) {
        for ring in rings {
            let corners = self.corners_of(ring);
            let runs = &self.runs[self.rings[ring as usize].run as usize..];
            for (first, run) in (0..corners.len()).step_by(TOGETHER).zip(runs) {
                if i64::from(run.north) < south || i64::from(run.south) > north || i64::from(run.west) > east {
                    continue;
                }
                for i in first..(first + TOGETHER).min(corners.len()) {
                    see(corners[i], corners[if i + 1 == corners.len() { 0 } else { i + 1 }]);
                }
            }
        }
    }

    /// Whether a place is inside. (On an outline it belongs to what is to the north or to the east of that.)
    pub fn holds(&self, rings: Rings, at: Place) -> bool {
        let [lat, lon] = [at.lat(), at.lon()].map(i64::from);
        let mut inside = false;
        self.edges(rings, [lat; 2], lon, |from, to| inside ^= passes(from, to, lat).is_some_and(|there| there <= lon));
        inside
    }

    /// How much ground is inside, in square kilometres on a ball: what [`Self::fill`] would fill if cells had no size. It goes from the parallel
    /// of one corner to that of the next one, for between these all edges are straight, and asks only what is between them. So it is the same
    /// at whichever corner a ring begins and in whatever order they come, and rings may have edges and corners in common. (What has corners
    /// on more than [`STRIPS`] parallels is measured from every second one of them to the next, or every third, and so on.)
    pub fn square_km(&self, rings: Rings) -> f64 {
        // A step along a meridian.
        const KM: f64 = 111.2 / DEGREE as f64;
        let mut edges = Vec::with_capacity(self.corners(rings.clone()));
        self.edges(rings, [-90 * DEGREE, 90 * DEGREE], 180 * DEGREE, |a, b| edges.extend((a.lat() != b.lat()).then(|| from_south(a, b))));
        edges.sort_unstable_by_key(|[south, _]| south.lat());
        let mut parallels: Vec<i32> = edges.iter().flatten().map(|end| end.lat()).collect();
        parallels.sort_unstable();
        parallels.dedup();
        let mut parallels: Vec<i32> =
            parallels.iter().copied().step_by(parallels.len().div_ceil(STRIPS).max(1)).chain(parallels.last().copied()).collect();
        parallels.dedup();
        let (mut rest, mut here, mut at) = (&edges[..], Vec::<[Place; 2]>::new(), Vec::new());
        let mut sum = 0.0;
        for two in parallels.windows(2) {
            // All edges that are somewhere between the two.
            here.retain(|[_, north]| north.lat() > two[0]);
            let (new, others) = rest.split_at(rest.partition_point(|[south, _]| south.lat() < two[1]));
            here.extend(new);
            rest = others;
            let [low, high] = [two[0], two[1]].map(i64::from);
            // A quarter from either end: if two edges cross in the middle, there is nothing between them there.
            let quarter = (high - low) / 4;
            let mut wide = 0;
            for lat in [low + quarter, high - 1 - quarter] {
                at.clear();
                at.extend(here.iter().filter_map(|[south, north]| passes(*south, *north, lat)));
                at.sort_unstable();
                wide += at.chunks_exact(2).map(|two| two[1] - two[0]).sum::<i64>();
            }
            let middle = 0.5 * (low + high) as f64 / DEGREE as f64;
            sum += 0.5 * wide as f64 * (high - low) as f64 * middle.to_radians().cos();
        }
        sum * KM * KM
    }

    /// The sheets in which something is inside, or on an outline, from the north-west on. `None` if they are more than [`MOST`].
    pub fn sheets(&self, rings: Rings) -> Option<Vec<Sheet>> {
        let mut found = HashSet::new();
        // What an outline goes through. (A little more than that, if an edge goes a long way.)
        self.edges(rings.clone(), [-90 * DEGREE, 90 * DEGREE], 180 * DEGREE, |a, b| {
            if found.len() <= MOST {
                found.extend(Around::of([a, b].into_iter()).sheets().take(MOST + 1));
            }
        });
        // What is inside with all of it is so with its middle as well.
        let mut rows = vec![Vec::new(); (180 * DEGREE / SIDE) as usize];
        self.fill_in(rings, Grid::OF_SHEETS, &mut rows, |y, columns| {
            if found.len() <= MOST {
                found.extend(columns.map(|x| [x as u32, y as u32]));
            }
        });
        let mut sheets: Vec<Sheet> = found.into_iter().map(|place| Sheet { place }).collect();
        sheets.sort_unstable_by_key(|Sheet { place: [x, y] }| [*y, *x]);
        (sheets.len() <= MOST).then_some(sheets)
    }

    /// Says row by row which cells of a sheet are inside. `rows` is room for that: a list for each row, all of them empty.
    pub fn fill(&self, rings: Rings, sheet: Sheet, rows: &mut [Vec<u32>], fill: impl FnMut(usize, Range<usize>)) {
        self.fill_in(rings, Grid::of(sheet), rows, fill);
    }

    fn fill_in(&self, rings: Rings, grid: Grid, rows: &mut [Vec<u32>], mut fill: impl FnMut(usize, Range<usize>)) {
        let Grid { north, west, step, columns } = grid;
        let last_row = rows.len() as i64 - 1;
        self.edges(rings, [north - last_row * step, north], west + (columns - 1) * step, |from, to| {
            let [low, high] = [from.lat().min(to.lat()), from.lat().max(to.lat())].map(i64::from);
            let first = ((north - high).div_euclid(step) + 1).max(0);
            for row in first..=(north - low).div_euclid(step).min(last_row) {
                if let Some(lon) = passes(from, to, north - row * step) {
                    rows[row as usize].push(up(lon - west, step).clamp(0, columns) as u32);
                }
            }
        });
        for (row, at) in rows.iter_mut().enumerate().filter(|(_, at)| !at.is_empty()) {
            at.sort_unstable();
            for two in at.chunks(2) {
                // (What is only to the east of all cells was not looked at.)
                let cells = two[0] as usize..two.get(1).map_or(columns as usize, |end| *end as usize);
                if !cells.is_empty() {
                    fill(row, cells);
                }
            }
            at.clear();
        }
    }
}
