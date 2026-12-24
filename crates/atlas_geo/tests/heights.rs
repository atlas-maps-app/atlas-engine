//! Heights on the tiles of the globe, told by how many steps they are off what is expected. What
//! exactly is expected at each place, and how much it is in doubt, is judged where a file has to be
//! read by it: `crates/atlas_gate/tests/heights.rs`.
#![forbid(unsafe_code)]

use atlas_geo::cube::{ABOVE, BELOW, FACES, LEFT, RIGHT, Tile, from_face};
use atlas_geo::heights::{Bounds, CELLS, DOUBTS, Grid, METRE, Room, SIDE, Steps, finer};
use atlas_math::DVec3;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    /// From 0 to 1.
    fn part(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Tells every place of a tile, column and row, by so many steps. Out of what is expected there it may
/// make what it likes.
struct Told<F: FnMut([usize; 2], i32) -> i32>(F);

impl<F: FnMut([usize; 2], i32) -> i32> Steps for Told<F> {
    fn row(&mut self, [column, row]: [usize; 2], expected: &[i32], doubts: &[u8], steps: &mut [i32]) {
        assert!(expected.len() == doubts.len() && doubts.len() == steps.len());
        assert!(doubts.iter().all(|doubt| usize::from(*doubt) < DOUBTS));
        for (i, steps) in steps.iter_mut().enumerate() {
            *steps = self.0([column + 2 * i, row], expected[i]);
        }
    }
}

fn told(coarse: Option<&Grid>, quarter: u32, step: i32, by: impl FnMut([usize; 2], i32) -> i32) -> Grid {
    let mut out = Grid::flat();
    finer(coarse, quarter, step, &mut Told(by), &mut Room::default(), &mut out);
    out
}

/// A grid of any heights.
fn grid(mut height: impl FnMut(usize, usize) -> i32) -> Grid {
    told(None, 0, 1, |[x, y], expected| height(x, y) - expected)
}

/// All tiles of the first levels, each before its quarters.
fn tiles(levels: u8) -> Vec<Tile> {
    let mut all: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    let mut i = 0;
    while all[i].level + 1 < levels {
        all.extend([0, 1, 2, 3].map(|quarter| all[i].quarter(quarter)));
        i += 1;
    }
    all
}

#[test]
fn e2e_tiles_are_numbered_quarter_by_quarter() {
    for level in 0..6 {
        let of_level = |tile: &Tile| tile.level == level;
        for (i, tile) in tiles(6).into_iter().filter(of_level).enumerate() {
            assert_eq!(tile.number(), i as u64, "{tile:?}");
            for quarter in 0..4 {
                assert_eq!(tile.quarter(quarter).within(), Some((tile, quarter)));
                assert_eq!(tile.quarter(quarter).number(), 4 * tile.number() + u64::from(quarter));
            }
        }
    }
    assert_eq!(Tile::whole(3).within(), None);
    // The last one of the finest level that this is good for, and one that is not beside it.
    let last = Tile { level: 16, face: 5, x: 65_535, y: 65_535 };
    assert_eq!(last.number(), 6 * 4u64.pow(16) - 1);
    assert_eq!(Tile { x: 0b1011_0000_1111_0101, y: 0, ..last }.number(), 5 << 32 | 0b01_00_01_01_00_00_00_00_01_01_01_01_00_01_00_01);
}

#[test]
fn e2e_a_tile_is_found_from_the_centre() {
    let mut r = Random(1);
    for i in 0..20_000 {
        // On the last level that there can be a tile is some 5 mm wide.
        let level = (i % 32) as u8;
        // Anywhere, and not only on the unit sphere.
        let s = DVec3::new(r.part() - 0.5, r.part() - 0.5, r.part() - 0.5) * (1.0 + 9.0 * r.part());
        let (tile, [x, y]) = Tile::seen(s, level);
        assert!((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
        assert!(tile.x < 1 << level && tile.y < 1 << level && tile.level == level);
        // On the ground that is 6 nanometres.
        assert!((tile.at(x, y) - s.normalize()).length() < 1e-15, "{tile:?} {x} {y}");
    }
    // On an edge of the cube and at a corner it is on one of the faces that meet there, at its end.
    for face in 0..FACES {
        for (u, v) in [(1.0, 0.3), (-1.0, 0.3), (0.3, 1.0), (0.3, -1.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
            let s = from_face(face, DVec3::new(u, v, 1.0));
            for level in [0, 1, 7, 16, 31] {
                let (tile, [x, y]) = Tile::seen(s, level);
                assert!(tile.x < 1 << level && tile.y < 1 << level && (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
                assert!((tile.at(x, y) - s.normalize()).length() < 1e-15);
            }
        }
    }
}

/// Every place on the globe is told by a number of its own, whichever tile it is in. Nothing says to
/// a tile what its neighbours have.
#[test]
fn e2e_neighbours_have_the_same_heights_on_their_border() {
    // The same for the same place: on an edge of the cube two faces have exactly the same one.
    let number = |tile: Tile, x: usize, y: usize| {
        let s = tile.at(x as f64 / CELLS as f64, y as f64 / CELLS as f64);
        let mut r = Random([s.x, s.y, s.z].iter().fold(u64::from(tile.level), |sum, at| Random(sum ^ (at + 0.0).to_bits()).next()));
        // Often none, seldom many.
        let most = 1 << (r.next() % 9);
        (r.next() % (2 * most + 1)) as i32 - most as i32
    };
    // From steps of 32 m on. On the last level the ground is as rough as it gets.
    let mut all: Vec<(Tile, Grid)> = Vec::new();
    for tile in tiles(4) {
        let within = tile.within().map(|(coarser, quarter)| (&all.iter().find(|(tile, _)| *tile == coarser).unwrap().1, quarter));
        let (coarse, quarter) = within.unzip();
        let grid = told(coarse, quarter.unwrap_or(0), (32 * METRE) >> tile.level, |[x, y], _| number(tile, x, y));
        all.push((tile, grid));
    }
    let side = |grid: &Grid, side: u8| -> Vec<i32> {
        let rows = grid.rows();
        match side {
            RIGHT => rows.iter().map(|row| row[CELLS]).collect(),
            LEFT => rows.iter().map(|row| row[0]).collect(),
            ABOVE => rows[CELLS].to_vec(),
            _ => rows[0].to_vec(),
        }
    };
    let mut different = 0;
    for (tile, grid) in &all {
        for i in [RIGHT, LEFT, ABOVE, BELOW] {
            let (other, back) = tile.beside(i);
            let beside = &all.iter().find(|(tile, _)| *tile == other).unwrap().1;
            assert_eq!(side(grid, i), side(beside, back), "{tile:?} and {other:?}");
        }
        let border = side(grid, RIGHT);
        different += border.windows(2).filter(|two| two[0] != two[1]).count();
    }
    assert!(different > 100 * all.len(), "a border with heights: {different}");
}

/// A coarser grid has averages of the finer one, so where the ground bends it is not on the ground. A
/// ground that bends evenly is expected exactly all the same.
#[test]
fn e2e_a_ground_that_bends_evenly_is_expected_as_it_is() {
    let mut r = Random(2);
    for _ in 0..50 {
        // In 64ths of a metre, by places of the finer grid from the middle of the coarser tile. All that
        // is divided below is a multiple of 16.
        let mut number = |most: f64| 16 * (most * (2.0 * r.part() - 1.0)) as i32;
        let [across, up, both, right, above, all] = [3.0, 3.0, 3.0, 60.0, 60.0, 9000.0].map(&mut number);
        let ground = |x: i32, y: i32| {
            let [x, y] = [x, y].map(|at| at - CELLS as i32);
            across * x * x + up * y * y + both * x * y + right * x + above * y + all
        };
        // Each cell has the mean of its corners, each place that of the four cells around it.
        let average = |x: usize, y: usize| {
            let (x, y) = (2 * x as i32, 2 * y as i32);
            let cell = |i: i32, j: i32| ground(x, y) + ground(x + i, y) + ground(x, y + j) + ground(x + i, y + j);
            let sum = cell(1, 1) + cell(1, -1) + cell(-1, 1) + cell(-1, -1);
            assert_eq!(sum % 16, 0);
            sum / 16
        };
        let coarse = grid(average);
        for quarter in 0..4 {
            let [left, below] = [quarter % 2, quarter / 2].map(|i| i as i32 * CELLS as i32);
            let finer = told(Some(&coarse), quarter, METRE, |_, _| 0);
            let mut judged = 0;
            for (y, row) in (below..).zip(finer.rows()) {
                for (x, height) in (left..).zip(row) {
                    // On the border of the coarser tile nobody knows how the ground goes on behind it, so
                    // there and next to it something is missing.
                    let within = |at: i32| (6..=2 * CELLS as i32 - 6).contains(&at);
                    if within(x) && within(y) {
                        assert_eq!(*height, ground(x, y), "{x} {y}");
                        judged += 1;
                    }
                }
            }
            assert_eq!(judged, (SIDE - 6) * (SIDE - 6));
        }
    }
}

/// What is drawn and what stands on it have to be on the same two triangles of every cell.
#[test]
fn e2e_the_ground_is_two_triangles_in_every_cell() {
    let mut r = Random(5);
    // (Even numbers, so that what is halfway between two of them is a whole one.)
    let heights: Vec<i32> = (0..SIDE * SIDE).map(|_| 2 * (r.next() % 500_000) as i32 - 500_000).collect();
    let coarse = grid(|x, y| heights[y * SIDE + x]);
    let corner = |x: usize, y: usize| DVec3::new(x as f64, y as f64, f64::from(heights[y * SIDE + x]) / 64.0);
    let cells = CELLS as f64;
    for _ in 0..10_000 {
        let [i, j] = [(); 2].map(|()| r.next() as usize % CELLS);
        let [lower_left, lower_right, upper_left, upper_right] = [corner(i, j), corner(i + 1, j), corner(i, j + 1), corner(i + 1, j + 1)];
        for [a, b, c] in [[lower_left, lower_right, upper_right], [lower_left, upper_right, upper_left]] {
            // Any place in the triangle.
            let [u, v] = [r.part(), r.part()];
            let [u, v] = if u + v > 1.0 { [1.0 - u, 1.0 - v] } else { [u, v] };
            let place = a + (b - a) * u + (c - a) * v;
            let ground = coarse.ground(place.x / cells, place.y / cells);
            assert!((ground - place.z).abs() < 1e-7, "{ground} instead of {}", place.z);
        }
    }
    for (x, y) in [(0, 0), (CELLS, 0), (0, CELLS), (CELLS, CELLS), (77, 3)] {
        assert_eq!(coarse.ground(x as f64 / cells, y as f64 / cells), corner(x, y).z);
    }
    // Beyond it is what is at its end.
    assert_eq!(coarse.ground(-0.5, 2.0), corner(0, CELLS).z);
    assert_eq!(coarse.ground(f64::INFINITY, f64::NEG_INFINITY), corner(CELLS, 0).z);
    assert!(coarse.ground(f64::NAN, 0.5).is_nan() && coarse.ground(0.5, f64::NAN).is_nan());

    // A coarse triangle is four finer ones: a quarter that stands on the ground of the coarser tile at
    // all of its places is the same ground, and not only there.
    for quarter in 0..4 {
        let [left, below] = [quarter % 2, quarter / 2].map(|i| f64::from(i) * 0.5);
        let on_it = |x: f64, y: f64| coarse.ground(left + 0.5 * x, below + 0.5 * y);
        let finer = grid(|x, y| {
            let height = on_it(x as f64 / cells, y as f64 / cells) * 64.0;
            assert_eq!(height.fract(), 0.0);
            height as i32
        });
        for _ in 0..2_000 {
            let [x, y] = [r.part(), r.part()];
            let (ground, expected) = (finer.ground(x, y), on_it(x, y));
            assert!((ground - expected).abs() < 1e-7, "{ground} instead of {expected}");
        }
    }
}

/// Whatever somebody says who tells them, heights stay near the Earth and nothing overflows.
#[test]
fn e2e_heights_that_nobody_has_do_no_harm() {
    let mut r = Random(3);
    let mut highest = 0;
    for step in [1, 2, 64, 65_535, i32::MAX, 0, -5, i32::MIN] {
        for kind in 0..5 {
            let mut grid = Grid::flat();
            for quarter in 0..4 {
                grid = told(Some(&grid), quarter, step, |_, _| match kind {
                    0 => i32::MAX,
                    1 => i32::MIN,
                    2 => [i32::MIN, i32::MAX][(r.next() % 2) as usize],
                    3 => [-32_767, 32_767][(r.next() % 2) as usize],
                    _ => r.next() as i32,
                });
                let [low, high] = grid.extent();
                assert!(low >= -32_768 * METRE && high <= 32_768 * METRE);
                highest = highest.max(high);
            }
        }
    }
    assert_eq!(highest, 32_768 * METRE);
}

#[test]
fn e2e_between_its_places_a_height_goes_straight() {
    let mut r = Random(4);
    let heights: Vec<i32> = (0..SIDE * SIDE).map(|_| (r.next() % 1_000_000) as i32 - 500_000).collect();
    let grid = grid(|x, y| heights[y * SIDE + x]);
    assert!(grid.rows().iter().flatten().eq(&heights), "rows from below, each from the left");
    assert_eq!(grid.extent(), [*heights.iter().min().unwrap(), *heights.iter().max().unwrap()]);
    let metres = |x: usize, y: usize| f64::from(heights[y * SIDE + x]) / 64.0;
    let cells = CELLS as f64;
    for (x, y) in [(0, 0), (CELLS, 0), (0, CELLS), (CELLS, CELLS), (77, 3)] {
        assert_eq!(grid.height(x as f64 / cells, y as f64 / cells), metres(x, y));
    }
    for _ in 0..10_000 {
        let [x, y] = [r.part() * cells, r.part() * cells];
        let (i, j) = (x as usize, y as usize);
        let (x, y) = (x - i as f64, y - j as f64);
        // A plane, and what the last corner is off it.
        let [a, b, c, d] = [metres(i, j), metres(i + 1, j), metres(i, j + 1), metres(i + 1, j + 1)];
        let expected = a + (b - a) * x + (c - a) * y + (a + d - b - c) * x * y;
        let height = grid.height((i as f64 + x) / cells, (j as f64 + y) / cells);
        assert!((height - expected).abs() < 1e-7, "{height} instead of {expected}");
    }
    // Beyond it is what is at its end.
    assert_eq!(grid.height(-0.5, 2.0), metres(0, CELLS));
    assert_eq!(grid.height(f64::INFINITY, f64::NEG_INFINITY), metres(CELLS, 0));
    assert!(grid.height(f64::NAN, 0.5).is_nan());

    let bounds = |lowest, highest| Bounds { lowest, highest };
    assert!(bounds(-5, 7).hold(bounds(-5, 7)) && bounds(-5, 7).hold(bounds(0, 0)));
    assert!(!bounds(-5, 7).hold(bounds(-6, 0)) && !bounds(-5, 7).hold(bounds(0, 8)));
}
