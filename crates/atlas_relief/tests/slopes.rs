//! What is in the image for light and shadow, against the ground itself.
//!
//! How steep the ground is to the east and to the north is known here in two other ways, both in `f64`: for
//! heights that are a sum of waves through space, as their slope at that place; and for any heights, out
//! of how the place on the ellipsoid moves when one goes across a face or up. Which place a texel stands
//! for is taken from the specification of Vulkan ("Cube Map Face Selection") and from nothing else.
#![forbid(unsafe_code)]

use atlas_gate::Heights;
use atlas_geo::cube::{FACES, Tile, from_face, to_face};
use atlas_geo::heights::{CELLS, Grid, METRE, Room, Steps, finer};
use atlas_geo::{WGS84_A, WGS84_B, ecef_to_geodetic, enu_basis};
use atlas_math::DVec3;
use atlas_measure::{AllocScope, CountingAlloc};
use atlas_relief::{MOST, SMALLER, Slopes, TEXEL, TILE, side, squares, tile, tiles};
use core::f64::consts::TAU;

#[global_allocator]
static HEAP: CountingAlloc = CountingAlloc;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    /// From -1 to 1.
    fn part(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

/// Has every height told, column and row.
struct Told<F: FnMut(usize, usize) -> i32>(F);

impl<F: FnMut(usize, usize) -> i32> Steps for Told<F> {
    fn row(&mut self, [column, row]: [usize; 2], expected: &[i32], _: &[u8], steps: &mut [i32]) {
        for (i, steps) in steps.iter_mut().enumerate() {
            *steps = self.0(column + 2 * i, row) - expected[i];
        }
    }
}

/// The heights of a tile, in 64ths of a metre: column and row.
fn grid(height: impl FnMut(usize, usize) -> i32) -> Grid {
    let mut out = Grid::flat();
    finer(None, 0, 1, &mut Told(height), &mut Room::default(), &mut out);
    out
}

/// Any heights at all, up to 2 km above and below the sea.
fn any_grid(random: &mut Random) -> Grid {
    grid(|_, _| (random.part() * 2000.0 * f64::from(METRE)) as i32)
}

/// For each layer of the image, the directions in which its columns and its rows go, and the one that it
/// is in.
const LAYERS: [[DVec3; 3]; 6] = [
    [DVec3::new(0.0, 0.0, -1.0), DVec3::new(0.0, -1.0, 0.0), DVec3::X],
    [DVec3::Z, DVec3::new(0.0, -1.0, 0.0), DVec3::new(-1.0, 0.0, 0.0)],
    [DVec3::X, DVec3::Z, DVec3::Y],
    [DVec3::X, DVec3::new(0.0, 0.0, -1.0), DVec3::new(0.0, -1.0, 0.0)],
    [DVec3::X, DVec3::new(0.0, -1.0, 0.0), DVec3::Z],
    [DVec3::new(-1.0, 0.0, 0.0), DVec3::new(0.0, -1.0, 0.0), DVec3::new(0.0, 0.0, -1.0)],
];

/// The middle of a texel, in unit space, if a layer has `n` in each row.
fn direction(layer: usize, n: u32, [column, row]: [u32; 2]) -> DVec3 {
    let [along, down, out] = LAYERS[layer];
    let [s, t] = [column, row].map(|i| f64::from(2 * i + 1) / f64::from(n) - 1.0);
    out + along * s + down * t
}

/// Where that is on the ellipsoid, in metres.
fn on_the_ground(direction: DVec3) -> DVec3 {
    direction.normalize().mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B))
}

/// East and north at a place on the ellipsoid.
fn east_north(at: DVec3) -> [DVec3; 2] {
    let place = ecef_to_geodetic(at);
    let (east, north, _) = enu_basis(place.lat, place.lon);
    [east, north]
}

/// The slopes that a byte stands for: half a step to both sides.
fn stands_for(byte: u8) -> [f64; 2] {
    let slope = |b: f64| (b / 127.0) * (b / 127.0).abs() * MOST;
    let b = f64::from(byte as i8);
    [slope(b - 0.5), slope(b + 0.5)]
}

/// An image with all its smaller copies: `mips[mip][layer]`, row by row. `None` where nobody has been.
struct Image(Vec<[Vec<Option<[u8; 2]>>; 6]>);

impl Image {
    /// Out of the slopes of all tiles of `levels` levels, in the order in which they are to come.
    fn new(levels: u8, mut ground: impl FnMut(Tile) -> Grid) -> Self {
        let n = side(levels);
        let mut image = Self((0..=n.ilog2()).map(|mip| [(); 6].map(|()| vec![None; ((n >> mip) as usize).pow(2)])).collect());
        let mut slopes = Slopes::default();
        for tile in (0..tiles(levels)).map(tile) {
            slopes.take(tile, &ground(tile));
            assert_eq!(slopes.tile(), tile);
            for square in squares(tile, levels) {
                assert_eq!(square.offset % 4, 0, "where a copy may begin");
                let row = (n >> square.mip) as usize;
                let layer = &mut image.0[square.mip as usize][usize::from(tile.face)];
                let texels = slopes.bytes()[square.offset..].chunks_exact(TEXEL);
                let places = (0..square.side).flat_map(|y| (0..square.side).map(move |x| (y, x)));
                for ((y, x), texel) in places.zip(texels) {
                    assert!(square.x + x < row as u32 && square.y + y < row as u32, "{tile:?}, {square:?}");
                    let before = layer[(square.y + y) as usize * row + (square.x + x) as usize].replace([texel[0], texel[1]]);
                    assert_eq!(before, None, "{tile:?} writes where another one has been");
                }
            }
        }
        let missing = image.0.iter().flatten().flatten().filter(|texel| texel.is_none()).count();
        assert_eq!(missing, 0, "texels that no tile has");
        image
    }
}

/// Ground that rises and falls in waves which go through space in any direction, each some 3,000 km long.
struct Waves([(DVec3, f64, f64); 5]);

impl Waves {
    /// How many times the longest and the shortest wave turn on a metre of way.
    const TURNS: [f64; 2] = [1.0 / 3.5e6, 1.0 / 2.5e6];

    fn new() -> Self {
        let mut random = Random(11);
        Self([(); 5].map(|()| {
            let along = DVec3::new(random.part(), random.part(), random.part()).normalize();
            let turns = Self::TURNS[0] + (Self::TURNS[1] - Self::TURNS[0]) * random.part().abs();
            // (With 5 km each it is as steep as mountains are.)
            (along * (TAU * turns), 5000.0 * (0.5 + 0.5 * random.part().abs()), TAU * random.part())
        }))
    }

    fn height(&self, at: DVec3) -> f64 {
        self.0.iter().map(|(wave, high, from)| high * (wave.dot(at) + from).sin()).sum()
    }

    /// In which direction it rises most, and by how much on a metre.
    fn slope(&self, at: DVec3) -> DVec3 {
        self.0.iter().fold(DVec3::ZERO, |sum, (wave, high, from)| sum + *wave * (high * (wave.dot(at) + from).cos()))
    }

    /// No slope is steeper.
    fn steepest(&self) -> f64 {
        self.0.iter().map(|(wave, high, _)| wave.length() * high).sum()
    }
}

/// Every texel of the levels themselves, wherever Vulkan puts it, says how steep the ground is there.
#[test]
fn a_texel_says_how_steep_the_ground_is_there() {
    const LEVELS: u8 = 3;
    let waves = Waves::new();
    let image = Image::new(LEVELS, |tile| {
        let at = |i: usize| i as f64 / CELLS as f64;
        grid(|column, row| (waves.height(on_the_ground(tile.at(at(column), at(row)))) * f64::from(METRE)).round() as i32)
    });
    let mut used = [0; 256];
    for (mip, layers) in image.0.iter().take(usize::from(LEVELS)).enumerate() {
        let n = side(LEVELS) >> mip;
        // From one side of a cell to the other the ground bends, and that at a place is not quite the mean of it.
        // (Cells are widest in the middle of a face.) Heights are whole 64ths of a metre.
        let cell = 2.0 * WGS84_A / f64::from(n);
        let bends = (TAU * Waves::TURNS[1] * cell).powi(2) / 6.0 + 2.0 * (cell / WGS84_A).powi(2);
        let off = bends * waves.steepest() + 1.0 / (f64::from(METRE) * cell);
        assert!(off < 0.02 * waves.steepest());
        for (layer, texels) in layers.iter().enumerate() {
            for (i, texel) in texels.iter().enumerate().step_by(3) {
                let at = on_the_ground(direction(layer, n, [i as u32 % n, i as u32 / n]));
                let steep = waves.slope(at);
                for (byte, way) in texel.unwrap().into_iter().zip(east_north(at)) {
                    let [least, most] = stands_for(byte);
                    let slope = steep.dot(way);
                    let holds = (least - off..=most + off).contains(&slope);
                    assert!(holds, "mip {mip}, layer {layer}, texel {i}: {slope:.6} is not in {least:.6} to {most:.6}");
                    used[usize::from(byte)] += 1;
                }
            }
        }
    }
    // Gentle and steep, up and down.
    let rare = (-20..=20i8).filter(|n| *n != 0 && used[usize::from(*n as u8)] < 1000).count();
    assert_eq!(rare, 0, "{used:?}");
}

/// The slopes of a square of `cells` x `cells` cells of a tile, the mean of all of them: `i` such squares are to
/// the left of it and `j` below.
fn mean(tile: Tile, ground: &Grid, cells: usize, i: usize, j: usize) -> [f64; 2] {
    let rows = ground.rows();
    let mut rise = [0.0; 2];
    for (y, x) in (j * cells..(j + 1) * cells).flat_map(|y| (i * cells..(i + 1) * cells).map(move |x| (y, x))) {
        let [a, b, c, d] = [rows[y][x], rows[y][x + 1], rows[y + 1][x], rows[y + 1][x + 1]].map(f64::from);
        rise[0] += (b - a + d - c) / 2.0;
        rise[1] += (c - a + d - b) / 2.0;
    }
    // In metres, for a step from one corner of the tile to the next.
    let rise = rise.map(|sum| sum / (cells * cells) as f64 * CELLS as f64 / f64::from(METRE));
    // Such a step is so many metres to the east and to the north, there in the middle.
    let [x, y] = [i, j].map(|n| (n as f64 + 0.5) * cells as f64 / CELLS as f64);
    let step = 1e-5;
    let at = |x: f64, y: f64| on_the_ground(tile.at(x, y));
    let [across, up] = [at(x + step, y) - at(x - step, y), at(x, y + step) - at(x, y - step)].map(|way| way * (1.0 / (2.0 * step)));
    let [east, north] = east_north(at(x, y));
    let [[a, b], [c, d]] = [across, up].map(|way| [way.dot(east), way.dot(north)]);
    // rise[0] = a * slope[0] + b * slope[1], rise[1] = c * slope[0] + d * slope[1]
    let whole = a * d - b * c;
    [(rise[0] * d - rise[1] * b) / whole, (rise[1] * a - rise[0] * c) / whole]
}

/// Requires that every `every`th texel of a tile is what [`mean`] says, and returns the steepest byte.
#[track_caller]
fn is_the_mean(tile: Tile, ground: &Grid, slopes: &Slopes, every: usize) -> u8 {
    let levels = tile.level + 1;
    for square in squares(tile, levels) {
        let (cells, n) = (CELLS / square.side as usize, side(levels) >> square.mip);
        for i in (0..square.side * square.side).step_by(if square.side as usize == CELLS { every } else { 1 }) {
            let [x, y] = [i % square.side, i / square.side];
            // Which square of cells that is, is found over its place on the globe.
            let place = direction(tile.face.into(), n, [square.x + x, square.y + y]);
            let on_face = to_face(tile.face, place);
            let [right, up] = [on_face.x / on_face.z, on_face.y / on_face.z].map(|at| ((at + 1.0) / 2.0 * f64::from(n)) as usize);
            let [i_there, j_there] = [right - tile.x as usize * CELLS / cells, up - tile.y as usize * CELLS / cells];
            // (At a pole itself no way goes east. There the ground counts as flat.)
            let pole = (place.x, place.y) == (0.0, 0.0);
            let expected = if pole { [0.0; 2] } else { mean(tile, ground, cells, i_there, j_there) };
            let texel = &slopes.bytes()[square.offset + i as usize * TEXEL..][..TEXEL];
            for (byte, slope) in texel.iter().zip(expected) {
                let [least, most] = stands_for(*byte);
                // (Beyond the steepest there is no step.)
                let slope = slope.clamp(-MOST, MOST);
                let holds = (least - 1e-8..=most + 1e-8).contains(&slope);
                assert!(holds, "{tile:?}, {cells} cells, texel {x}, {y}: {slope} is not in {least} to {most}");
            }
        }
    }
    slopes.bytes().iter().map(|byte| (*byte as i8).unsigned_abs()).max().unwrap()
}

/// Exactly, on all faces, for the smaller copies too, whatever the heights are.
#[test]
fn slopes_are_the_mean_of_the_cells() {
    let mut random = Random(5);
    let mut slopes = Slopes::default();
    for face in 0..FACES {
        for tile in [Tile::whole(face), Tile { level: 2, face, x: 1, y: 3 }, Tile { level: 5, face, x: 30, y: 7 }] {
            let ground = any_grid(&mut random);
            slopes.take(tile, &ground);
            let steepest = is_the_mean(tile, &ground, &slopes, 5);
            // (On level 5 cells are 3 km wide, and such ground is as steep as a wall.)
            assert_eq!(steepest == 127, tile.level == 5, "{tile:?}: {steepest}");
            assert_eq!(slopes.bytes().len(), if tile.level == 0 { TILE + SMALLER } else { TILE });
        }
    }
}

/// Slopes that ship: every tile, and none of them too steep for a byte.
#[test]
fn slopes_of_the_ground_that_ships() {
    let file = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/ground.heights")).expect("the heights");
    let heights = Heights::new(&file, file.len() as u64, 1 << 20).expect("heights");
    assert_eq!((heights.levels(), tiles(heights.levels()), side(heights.levels())), (4, 510, 1024));
    let (mut way, mut slopes) = (heights.way(&file), Slopes::default());
    let mut steepest = 0;
    for tile in (0..tiles(4)).map(tile) {
        let ground = way.to(tile).expect("a tile");
        slopes.take(tile, ground);
        steepest = steepest.max(is_the_mean(tile, ground, &slopes, 97));
    }
    // 0.40, on the wall of a rift in the floor of the Indian Ocean (36.8 degrees south, 52.2 east).
    assert_eq!(steepest, 113);
}

/// Level after level, and on each of them every tile after the one that it is a quarter of has gone by.
#[test]
fn tiles_come_from_the_coarse_ones_on() {
    let mut before = 0;
    for level in 0..8 {
        let count = u32::from(FACES) << (2 * level);
        assert_eq!(tiles(level), before);
        for n in 0..count {
            let tile = tile(before + n);
            assert_eq!((tile.level, tile.number()), (level, u64::from(n)));
            assert!(tile.face < FACES && tile.x < 1 << level && tile.y < 1 << level);
        }
        before += count;
    }
    // A tile of heights is told by how far it is off the coarser one that it is a quarter of. Whoever reads them keeps the
    // last one of every level (`atlas_gate::Way`), and then has to unpack so many for the four levels that ship. (With
    // nothing kept it would be 1,878.)
    let (mut kept, mut unpacked) = ([None; 4], 0);
    for tile in (0..tiles(4)).map(tile) {
        let part = |level: u8| Tile { level, face: tile.face, x: tile.x >> (tile.level - level), y: tile.y >> (tile.level - level) };
        let there = (0..=tile.level).rev().find(|level| kept[usize::from(*level)] == Some(part(*level)));
        for level in there.map_or(0, |there| there + 1)..=tile.level {
            kept[usize::from(level)] = Some(part(level));
            unpacked += 1;
        }
    }
    assert_eq!((tiles(4), unpacked), (510, 672));
}

/// What a file says can be anything up to 32 km high. Then no sum is too large, and what is too steep is as steep as a
/// byte can say. (And a flat tile is flat to the last byte.)
#[test]
fn the_steepest_and_the_flattest_ground() {
    const FAR: i32 = 1 << 21;
    let mut slopes = Slopes::default();
    for (tile, column, row) in [(Tile::whole(4), 1, 0), (Tile::whole(1), 0, 1), (Tile { level: 15, face: 2, x: 0, y: 1 }, 1, 1)] {
        // Up and down from cell to cell, from one half to the other, and from one side of the tile to the other.
        for half in [2, 64, 128] {
            slopes.take(tile, &grid(|x, y| if ((column * x + row * y) / half) % 2 == 0 { FAR } else { -FAR }));
            assert!(slopes.bytes().contains(&127) || slopes.bytes().contains(&129));
            assert!(!slopes.bytes().contains(&128), "-128 is no slope");
        }
        slopes.take(tile, &grid(|_, _| -FAR));
        assert!(slopes.bytes().iter().all(|byte| *byte == 0));
    }
}

#[test]
fn slopes_take_no_memory_once_it_is_there() {
    let mut random = Random(9);
    let grounds = [any_grid(&mut random), any_grid(&mut random)];
    let mut slopes = Slopes::default();
    let scope = AllocScope::begin();
    for (n, ground) in grounds.iter().enumerate() {
        slopes.take(tile(7 * n as u32), ground);
        assert!(squares(slopes.tile(), 4).count() > 0);
    }
    assert_eq!((scope.allocs(), scope.bytes()), (0, 0));
}

/// The table of the layers above is the faces of the cube, turned and mirrored: that is what [`texel`](atlas_relief::texel)
/// is for.
#[test]
fn layers_are_the_faces_in_another_order() {
    for (layer, [along, down, out]) in LAYERS.into_iter().enumerate() {
        let face = layer as u8;
        assert_eq!(from_face(face, DVec3::Z), out);
        assert_eq!(along.cross(down) + out, DVec3::ZERO, "seen from outside");
        let n = 8;
        for (column, row) in (0..n).flat_map(|column| (0..n).map(move |row| (column, row))) {
            let on_face = to_face(face, direction(layer, n, [column, row]));
            assert_eq!(on_face.z, 1.0);
            let cell = [on_face.x, on_face.y].map(|at| ((at + 1.0) / 2.0 * f64::from(n)) as u32);
            assert_eq!(atlas_relief::texel(face, n, cell, 1), [column, row], "{layer}: {cell:?}");
            // A square goes where its cells go.
            for size in [2, 4] {
                let corner = cell.map(|at| at / size * size);
                assert_eq!(atlas_relief::texel(face, n, corner, size), [column, row].map(|at| at / size * size));
            }
        }
    }
}
