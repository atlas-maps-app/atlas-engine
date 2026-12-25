//! Lines in tiles against the same lines on the map. Where a line is is worked out here in latitude
//! and longitude, step by step along it. Nothing of that knows about joining, tiles or rounding.
#![forbid(unsafe_code)]

use atlas_assembler::{Kind, strokes, strokes_seen, write_strokes};
use atlas_geo::cube::{self, Tile};
use atlas_geo::mosaic::{Corner, STEPS};
use atlas_geo::strokes::{LAST_RANK, ROADS_FROM, Strokes, road_rank, road_seen_from, seen_from};
use atlas_geo::{Geodetic, Lines, Place, WGS84_A, WGS84_B, geodetic_to_ecef};
use atlas_math::DVec3;
use std::collections::HashMap;

/// Natural Earth's land for maps at 1:110 million, public domain. Its coasts are lines here.
const LAND: &[u8] = include_bytes!("data/ne_110m_land.zip");

/// SplitMix64.
struct Random(u64);

impl Random {
    fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// From `low` to `high`.
    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (self.bits() >> 11) as f64 / (1u64 << 53) as f64 * (high - low)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.bits() % n as u64) as usize
    }
}

fn place(lat: f64, lon: f64) -> Place {
    Place::from_degrees(lat, lon).expect("a place")
}

/// One line of one course each.
fn lines_of(courses: &[Vec<Place>]) -> Lines {
    let ends = |mut end: u32| {
        move |course: &Vec<Place>| {
            end += course.len() as u32;
            end
        }
    };
    Lines::new(courses.concat(), courses.iter().map(ends(0)).collect(), (1..=courses.len() as u32).collect()).expect("lines")
}

const fn solid(rank: u8) -> Kind {
    Kind { rank, dashed: false }
}

const fn dashed(rank: u8) -> Kind {
    Kind { rank, dashed: true }
}

/// Lines as they are, and what the assembler makes of them.
fn cut(courses: &[(Kind, Vec<Place>)], levels: u8) -> Strokes {
    let kinds: Vec<_> = courses.iter().map(|(kind, _)| Some(*kind)).collect();
    let places: Vec<_> = courses.iter().map(|(_, course)| course.clone()).collect();
    strokes(&lines_of(&places), &kinds, levels).unwrap_or_else(|why| panic!("{why}"))
}

/// Coasts of all the Earth, each a line that ends where it began, and all seen from anywhere or each
/// from somewhere else.
fn coasts(mut rank: impl FnMut() -> u8) -> Vec<(Kind, Vec<Place>)> {
    let file = atlas_gate::unzip(LAND, "ne_110m_land.shp", 1 << 20).unwrap();
    let land = atlas_gate::shapefile_areas(&file).unwrap();
    land.rings().map(|ring| (solid(rank()), ring.iter().chain(&ring[..1]).copied().collect())).collect()
}

/// A line that wanders over the globe from somewhere, with corners so many degrees apart.
fn wandering(random: &mut Random, corners: usize, apart: f64) -> Vec<Place> {
    let mut at = [random.between(-70.0, 70.0), random.between(-150.0, 150.0)];
    let mut to = random.between(0.0, std::f64::consts::TAU);
    let mut course = Vec::new();
    for _ in 0..corners {
        course.push(place(at[0], at[1]));
        to += random.between(-0.5, 0.5);
        let far = apart * random.between(0.2, 1.0);
        let next = [at[0] + far * to.sin(), at[1] + far * to.cos() / f64::cos(at[0].to_radians()).max(0.2)];
        // Back from where a map ends.
        if next[0].abs() > 80.0 || next[1].abs() > 179.0 {
            to += 3.0;
        }
        at = [next[0].clamp(-80.0, 80.0), next[1].clamp(-179.0, 179.0)];
    }
    course.dedup();
    course
}

/// In unit space, where a map has the places of a course, `apart` degrees from each other at most.
fn on_the_map(course: &[Place], apart: f64) -> Vec<DVec3> {
    let degrees = |p: Place| [p.lat(), p.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE));
    let at = |lat, lon| cube::to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0)));
    let mut all = Vec::new();
    for two in course.windows(2) {
        let [a, b] = [two[0], two[1]].map(degrees);
        let parts = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()) / apart).ceil().max(1.0);
        let on = |i: u32| f64::from(i) / parts;
        all.extend((0..parts as u32).map(on).map(|t| at(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)));
    }
    let end = degrees(course[course.len() - 1]);
    all.push(at(end[0], end[1]));
    all
}

/// The unit sphere's radius in steps of a level where steps are longest, in the middle of a face.
fn radius(level: u8) -> f64 {
    f64::from(STEPS) * 0.5 * f64::from(level).exp2()
}

/// Straight pieces, to be found by where they are.
struct Near {
    cells: HashMap<[i32; 3], Vec<u32>>,
    pieces: Vec<[DVec3; 2]>,
    size: f64,
}

impl Near {
    /// `reach`: no distance that is asked for is larger.
    fn new(pieces: Vec<[DVec3; 2]>, reach: f64) -> Self {
        let mut near = Self { cells: HashMap::new(), pieces: Vec::new(), size: 2.0 * reach };
        for (i, [a, b]) in pieces.iter().enumerate() {
            // Every half of a cell. So it is in the cells round it, or a neighbour of one is.
            let parts = ((*b - *a).length() / (0.5 * near.size)).ceil().max(1.0) as u32;
            let mut last = None;
            for part in 0..=parts {
                let cell = near.cell(*a + (*b - *a) * (f64::from(part) / f64::from(parts)));
                if last.replace(cell) != Some(cell) {
                    near.cells.entry(cell).or_default().push(i as u32);
                }
            }
        }
        near.pieces = pieces;
        near
    }

    fn cell(&self, p: DVec3) -> [i32; 3] {
        [p.x, p.y, p.z].map(|at| (at / self.size).floor() as i32)
    }

    /// How far it is to the nearest of them, or endless if that is farther than anybody asks.
    fn distance(&self, p: DVec3) -> f64 {
        let [x, y, z] = self.cell(p);
        let mut nearest = f64::INFINITY;
        for n in 0..27 {
            let cell = [x + n % 3 - 1, y + n / 3 % 3 - 1, z + n / 9 - 1];
            for i in self.cells.get(&cell).into_iter().flatten() {
                let [a, b] = self.pieces[*i as usize];
                let (d, q) = (b - a, p - a);
                let t = if d.length_squared() > 0.0 { (q.dot(d) / d.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
                nearest = nearest.min((q - d * t).length());
            }
        }
        nearest
    }
}

/// The strokes on a level: in which tile, of which rank, and places on them in unit space. (What is
/// straight from corner to corner is so on a face of the cube. On the globe it goes over the ground,
/// and straight through it would be steps too deep: so the places are as close as it takes for that
/// to be a hundredth of a step, 13 steps on the first level.)
fn drawn(strokes: &Strokes, level: u8) -> Vec<(Tile, u8, Vec<DVec3>)> {
    let apart = (0.08 * radius(level)).sqrt().min(100.0);
    let mut all = Vec::new();
    for (i, piece) in strokes.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == level) {
        let on = |[x, y]: [f64; 2]| piece.tile.at(x / f64::from(STEPS), y / f64::from(STEPS));
        for stroke in strokes.of(i) {
            let corners: Vec<[f64; 2]> = stroke.corners.iter().map(|corner| corner.map(f64::from)).collect();
            let mut places = vec![on(corners[0])];
            for two in corners.windows(2) {
                let [x, y] = [0, 1].map(|axis| two[1][axis] - two[0][axis]);
                let parts = (x.hypot(y) / apart).ceil();
                let part = |i: u32| f64::from(i) / parts;
                places.extend((1..=parts as u32).map(part).map(|t| on([two[0][0] + x * t, two[0][1] + y * t])));
            }
            all.push((piece.tile, stroke.rank, places));
        }
    }
    all
}

fn pieces_of(ways: impl IntoIterator<Item = impl AsRef<[DVec3]>>) -> Vec<[DVec3; 2]> {
    ways.into_iter().flat_map(|way| way.as_ref().windows(2).map(|two| [two[0], two[1]]).collect::<Vec<_>>()).collect()
}

/// How much of the Earth a pixel shows at least in a tile that is drawn as large as one ever is,
/// 724 pixels from side to side, in metres. (Its sides are as long as its longer diagonal says.)
fn least(tile: Tile) -> f64 {
    let at = |x, y| tile.at(x, y).mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
    let long = |a: DVec3, b: DVec3| (a - b).length();
    long(at(0.0, 0.0), at(1.0, 1.0)).max(long(at(1.0, 0.0), at(0.0, 1.0))) / 2f64.sqrt() / 724.0
}

/// So far may a line be from where the map has it, in steps: it is simplified by four, and its
/// corners go to whole steps. (And a little for what is taken for straight here.)
const MOST: f64 = 4.0 + 0.7072 + 0.02;

/// On a level the tiles have the lines that the map has, where it has them, and nothing else.
/// Returns how many places of lines were found, and of strokes.
fn check(courses: &[(Kind, Vec<Place>)], strokes: &Strokes, level: u8) -> [usize; 2] {
    let step = 1.0 / radius(level);
    let last = level + 1 == strokes.levels();
    let mut found = [0; 2];
    let drawn = drawn(strokes, level);
    let mut ranks: Vec<u8> = courses.iter().map(|(kind, _)| kind.rank).collect();
    ranks.sort_unstable();
    ranks.dedup();
    for rank in ranks {
        let of_rank = || courses.iter().filter(|(kind, _)| kind.rank == rank);
        // (0.02 degrees are 2 km, and what is straight from one to the next is off by 0.1 m.)
        let ways: Vec<Vec<DVec3>> = of_rank().map(|(_, course)| on_the_map(course, 0.02)).collect();
        let there: Vec<_> = drawn.iter().filter(|(_, other, _)| *other == rank).collect();
        let near = Near::new(pieces_of(there.iter().map(|(_, _, corners)| corners)), 2.0 * MOST * step);
        for p in ways.iter().flatten() {
            // Which tile it is in. Close to its side it may be drawn in the next one.
            let tile = tile_of(*p, level);
            if !last && seen_from(rank) <= least(tile) * 1.02 {
                continue;
            }
            let off = near.distance(*p) / step;
            assert!(off < MOST, "rank {rank}, level {level}: a line is {off} steps from where it should be, at {p:?}");
            found[0] += 1;
        }
        let near = Near::new(pieces_of(&ways), 2.0 * MOST * step);
        for (tile, _, places) in there {
            assert!(last || seen_from(rank) > least(*tile) * 0.98, "rank {rank} in {tile:?}, where nobody can see it");
            for p in places {
                let off = near.distance(*p) / step;
                assert!(off < MOST, "rank {rank}, level {level}: a stroke is {off} steps from every line, at {p:?} in {tile:?}");
                found[1] += 1;
            }
        }
    }
    found
}

/// The tile of a level that a place is in.
fn tile_of(p: DVec3, level: u8) -> Tile {
    let face = cube::face_of(p);
    let q = cube::to_face(face, p);
    let tiles = f64::from(1u32 << level);
    let [x, y] = [q.x / q.z, q.y / q.z].map(|at| ((at + 1.0) * 0.5 * tiles).clamp(0.0, tiles - 1.0) as u32);
    Tile { level, face, x, y }
}

/// All tiles of a level that a place is in, for it may be right where they meet: as many as four.
/// (There a rounding error decides which one [`tile_of`] says.)
fn tiles_at(p: DVec3, level: u8) -> Vec<Tile> {
    let tile = tile_of(p, level);
    let q = cube::to_face(tile.face, p);
    let tiles = f64::from(1u32 << level);
    let either = |at: f64, one: u32| {
        let at = (at + 1.0) * 0.5 * tiles;
        let is_between = (at - at.round()).abs() < 1e-9 && at.round() > 0.0 && at.round() < tiles;
        if is_between { vec![at.round() as u32 - 1, at.round() as u32] } else { vec![one] }
    };
    let (across, up) = (either(q.x / q.z, tile.x), either(q.y / q.z, tile.y));
    across.iter().flat_map(|x| up.iter().map(|y| Tile { x: *x, y: *y, ..tile })).collect()
}

/// Where strokes end, in half steps of their level on the cube, and how many of them. A place on the
/// border between two faces has the same three whole numbers on both.
fn ends(strokes: &Strokes, level: u8) -> HashMap<[i64; 3], u32> {
    let mut ends = HashMap::new();
    for (i, piece) in strokes.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == level) {
        let tile = piece.tile;
        let half = i64::from(STEPS) << level;
        for stroke in strokes.of(i) {
            for corner in [stroke.corners[0], stroke.corners[stroke.corners.len() - 1]] {
                let [x, y] = [0, 1].map(|axis| 2 * (i64::from([tile.x, tile.y][axis]) * i64::from(STEPS) + i64::from(corner[axis])) - half);
                let p = cube::from_face(tile.face, DVec3::new(x as f64, y as f64, half as f64));
                *ends.entry([p.x as i64, p.y as i64, p.z as i64]).or_default() += 1;
            }
        }
    }
    ends
}

/// Every tile that a line passes has finer ones, down to the last level, and no other has. (Where tiles
/// meet it is one of them that a line passes, and which one is nobody's business. This used to ask for
/// the one that a rounding error picked, and got it, for the assembler made the same error. Since that
/// one takes the poles and the meridians between faces for what they are, the error picked a tile at the
/// South Pole that Antarctica's outline only touches with a corner.)
fn check_quarters(courses: &[(Kind, Vec<Place>)], strokes: &Strokes) {
    let mut there: HashMap<Tile, bool> = HashMap::new();
    for (i, piece) in strokes.pieces().iter().enumerate() {
        there.insert(piece.tile, piece.quarters().is_some());
        let Some(first) = piece.quarters() else {
            assert!(piece.tile.level + 1 == strokes.levels() || strokes.of(i).len() == 0, "a line that never gets finer");
            continue;
        };
        for k in 0..4 {
            assert_eq!(strokes.pieces()[first + k].tile, piece.tile.quarter(k as u32));
        }
    }
    for level in 0..strokes.levels() - 1 {
        // Not those that only an end of an edge, or a side of theirs, lies on.
        let passed: std::collections::HashSet<Vec<Tile>> =
            courses.iter().flat_map(|(_, course)| on_the_map(course, 0.02)).map(|p| tiles_at(p, level)).collect();
        for tiles in &passed {
            assert!(tiles.iter().any(|tile| there.get(tile) == Some(&true)), "a line passes one of {tiles:?}");
        }
        let passed: std::collections::HashSet<Tile> = passed.into_iter().map(|tiles| tiles[0]).collect();
        let finer = there.iter().filter(|(tile, finer)| tile.level == level && **finer).count();
        assert!(finer <= passed.len() + passed.len() / 10 + 4, "level {level}: {finer} tiles have finer ones, lines pass {}", passed.len());
    }
}

/// All coasts of the Earth as lines: on every level where the map has them, and closed.
#[test]
fn lines_in_tiles_are_the_lines_on_the_map() {
    const LEVELS: u8 = 6;
    let coasts = coasts(|| 0);
    let strokes = cut(&coasts, LEVELS);
    check_quarters(&coasts, &strokes);
    for level in 0..LEVELS {
        let found = check(&coasts, &strokes, level);
        assert!(found.iter().all(|places| *places > 5_000), "level {level}: {found:?}");
        // Each goes round. So wherever one stroke ends another begins, in the next tile or on the
        // next face.
        let ends = ends(&strokes, level);
        let open: Vec<_> = ends.iter().filter(|(_, n)| *n % 2 != 0).collect();
        assert!(open.is_empty() && ends.len() > 50, "level {level}: {} of {} ends are open: {:?}", open.len(), ends.len(), open.first());
    }
}

/// Lines of every rank: each is in the tiles in which it can be seen, and on the last level.
#[test]
fn a_line_is_in_the_tiles_in_which_it_can_be_seen() {
    const LEVELS: u8 = 6;
    let mut random = Random(5);
    let coasts = coasts(|| random.below(usize::from(LAST_RANK) + 1) as u8);
    let strokes = cut(&coasts, LEVELS);
    check_quarters(&coasts, &strokes);
    let on_level: Vec<usize> = (0..LEVELS)
        .map(|level| {
            check(&coasts, &strokes, level);
            let mut ranks: Vec<u8> = drawn(&strokes, level).iter().map(|(_, rank, _)| *rank).collect();
            ranks.sort_unstable();
            ranks.dedup();
            ranks.len()
        })
        .collect();
    // From four levels to the next there are four ranks more, and at the end all that there are.
    assert!(on_level.windows(2).all(|two| two[0] < two[1]) && on_level[0] > 5 && on_level[5] > 40, "{on_level:?}");
}

/// The same for lines of all ranks on one way. In whatever tile it is, some rank can only just be seen
/// there, and another only just not.
#[test]
fn every_rank_begins_where_it_can_be_seen() {
    const LEVELS: u8 = 5;
    let way = wandering(&mut Random(12), 60, 6.0);
    let courses: Vec<(Kind, Vec<Place>)> = (0..=LAST_RANK).map(|rank| (solid(rank), way.clone())).collect();
    let strokes = cut(&courses, LEVELS);
    for level in 0..LEVELS {
        check(&courses, &strokes, level);
    }
}

/// Lines that wander over faces, their edges and corners, and to the ends of the map.
#[test]
fn any_line_anywhere_is_the_same_in_tiles() {
    let mut random = Random(6);
    for round in 0..40 {
        let levels = 3 + (round % 8) as u8;
        let apart = 10f64.powf(random.between(-2.0, 1.0));
        let mut courses: Vec<(Kind, Vec<Place>)> =
            (0..6).map(|_| (solid(random.below(3) as u8), wandering(&mut random, 40, apart))).collect();
        // Over the ends of the map: along them, to them, and over a pole.
        courses.push((solid(0), vec![place(10.0, 180.0), place(20.0, 180.0), place(21.0, 170.0)]));
        courses.push((solid(0), vec![place(20.0, -180.0), place(25.0, -170.0), place(-10.0, -180.0)]));
        courses.push((solid(1), vec![place(80.0, 20.0), place(90.0, 20.0), place(90.0, -70.0), place(75.0, -70.0)]));
        // Along borders of tiles and faces.
        courses.push((solid(2), vec![place(0.0, 0.0), place(0.0, 45.0), place(20.0, 45.0), place(-20.0, 45.0)]));
        let strokes = cut(&courses, levels);
        check_quarters(&courses, &strokes);
        for level in 0..levels {
            check(&courses, &strokes, level);
        }
    }
}

/// How long all strokes of a level are, in steps.
fn all_together(strokes: &Strokes, level: u8) -> f64 {
    let there = strokes.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == level);
    let long = |two: &[Corner]| (f64::from(two[0][0]) - f64::from(two[1][0])).hypot(f64::from(two[0][1]) - f64::from(two[1][1]));
    there.flat_map(|(i, _)| strokes.of(i)).flat_map(|stroke| stroke.corners.windows(2)).map(long).sum()
}

/// Lines along the meridians that are borders of tiles on every level but the first are there from
/// end to end, dashed or not. (The cosine of 90 degrees is no nought for a computer. So what runs
/// along that meridian was in one tile on one level, and in the one beside it on the next: up to
/// half of the dashes of one line were lost, and nobody said so.)
#[test]
fn lines_along_a_meridian_are_there_from_end_to_end() {
    const LEVELS: u8 = 7;
    let mut random = Random(10);
    for meridian in [0.0, 90.0, -90.0, 180.0, -180.0] {
        for _ in 0..50 {
            let south = random.between(-85.0, 80.0);
            let north = (south + random.between(1.0, 9.0)).min(88.0);
            let mut course = vec![place(south, meridian), place(north, meridian)];
            if random.below(2) == 0 {
                course.reverse();
            }
            for kind in [solid(0), dashed(0)] {
                let courses = [(kind, course.clone())];
                let strokes = cut(&courses, LEVELS);
                for level in 0..LEVELS {
                    // Along the middle of a face, or from its middle to its edge.
                    let on = |p: DVec3| {
                        let face = cube::face_of(p);
                        let q = cube::to_face(face, p);
                        (face, [q.x / q.z * radius(level), q.y / q.z * radius(level)])
                    };
                    let two = |two: &[DVec3]| {
                        let [(a, p), (b, q)] = [two[0], two[1]].map(on);
                        if a == b { (p[0] - q[0]).hypot(p[1] - q[1]) } else { 0.0 }
                    };
                    let far: f64 = on_the_map(&course, 0.001).windows(2).map(two).sum();
                    let whole = if kind.dashed { (far / 104.0).floor() * 48.0 + (far % 104.0).min(48.0) } else { far };
                    let long = all_together(&strokes, level);
                    // (Half a step at each end of a dash and of a tile, and what the edge between two
                    // faces takes away here.)
                    let ends = strokes
                        .pieces()
                        .iter()
                        .enumerate()
                        .filter(|(_, piece)| piece.tile.level == level)
                        .map(|(i, _)| strokes.of(i).len());
                    let most = 1.0 + ends.sum::<usize>() as f64 + 0.0002 * radius(level);
                    assert!(
                        (long - whole).abs() < most,
                        "{kind:?} {course:?} on level {level}: {long} steps of {whole}, {most} may be missing"
                    );
                }
            }
        }
    }
}

/// Dashes are 48 steps long and 56 apart, on every level and over all borders, and begin where the
/// line does.
#[test]
fn dashes_go_on_from_tile_to_tile() {
    let mut random = Random(7);
    let mut judged = [0; 2];
    for round in 0..30 {
        const LEVELS: u8 = 5;
        let course = wandering(&mut random, 25, 5.0);
        let courses = [(dashed(0), course.clone())];
        let strokes = cut(&courses, LEVELS);
        for level in 0..LEVELS {
            let half = radius(level);
            let ways = on_the_map(&course, 0.01);
            // How far it is along the line, in steps, on whichever face it is.
            let mut far = 0.0;
            let mut along = vec![0.0];
            for two in ways.windows(2) {
                let face = cube::face_of((two[0] + two[1]) * 0.5);
                let [a, b] = [two[0], two[1]].map(|p| cube::to_face(face, p)).map(|q| [q.x / q.z * half, q.y / q.z * half]);
                far += (a[0] - b[0]).hypot(a[1] - b[1]);
                along.push(far);
            }
            let drawn = drawn(&strokes, level);
            let step = 1.0 / half;
            let near = Near::new(pieces_of(drawn.iter().map(|(_, _, corners)| corners)), 40.0 * step);
            // Where the line comes close to itself, or turns back, nobody can say which part of it is there.
            // (Every seventh place is 40 steps from the next at most.)
            let itself = |i: usize| {
                let is_near = |k: usize, along_it: f64, straight: f64| {
                    (along[k] - along[i]).abs() > along_it && (ways[k] - ways[i]).length() < straight * step
                };
                let close = |k: &usize| (along[*k] - along[i]).abs() < 150.0;
                (0..ways.len()).step_by(7).any(|k| is_near(k, 104.0, 30.0))
                    || (i..ways.len()).take_while(close).chain((0..i).rev().take_while(close)).any(|k| is_near(k, 15.0, 8.0))
            };
            for i in (0..ways.len()).step_by(3) {
                let at = along[i] % 104.0;
                let off = near.distance(ways[i]) / step;
                // (A dash is simplified by four steps, and a step is up to twice as short away from the
                // middle of a face.)
                if (6.0..42.0).contains(&at) {
                    assert!(off < MOST, "round {round}, level {level}: {at} steps into a dash there is none, but {off} beside it");
                    judged[0] += 1;
                } else if (64.0..88.0).contains(&at) && !itself(i) {
                    assert!(
                        off > 2.0,
                        "round {round}, level {level}: {at} steps into a dash, behind its end, something is {off} beside it"
                    );
                    judged[1] += 1;
                }
            }
            // All of them together, but for the last, which may be cut short.
            let long = all_together(&strokes, level);
            let dashes = far / 104.0;
            assert!((long / 48.0 - dashes).abs() < 1.0 + 0.02 * dashes, "round {round}, level {level}: {long} steps of {far}");
        }
    }
    assert!(judged.iter().all(|places| *places > 20_000), "{judged:?}");
}

/// A stroke: in which tile, of which rank, and its corners.
type There = (Tile, u8, Vec<Corner>);

fn in_order(mut all: Vec<There>) -> Vec<There> {
    all.sort_by_key(|(tile, rank, corners)| (tile.level, tile.face, tile.x, tile.y, *rank, corners.clone()));
    all
}

/// What is drawn, whichever way round.
fn what_is_drawn(strokes: &Strokes) -> Vec<There> {
    in_order([false, true].map(|dashes| what_is_drawn_as(dashes, strokes)).concat())
}

/// The dashes, or everything else.
fn what_is_drawn_as(dashes: bool, strokes: &Strokes) -> Vec<There> {
    let mut all = Vec::new();
    for (i, piece) in strokes.pieces().iter().enumerate() {
        let whole = strokes.of(i).len() - strokes.dashes(i);
        for (_, stroke) in strokes.of(i).enumerate().filter(|(n, _)| (*n >= whole) == dashes) {
            let mut corners = stroke.corners.to_vec();
            if corners[0] > corners[corners.len() - 1] {
                corners.reverse();
            }
            all.push((piece.tile, stroke.rank, corners));
        }
    }
    in_order(all)
}

/// What is drawn of a line is the same whatever others there are. Its dashes begin where it begins, not
/// where the ones of the line before it have left off: short ones would be gone, for all that there is
/// of them is a gap. And one that is dashed and one that is not are two, even if they are of one rank
/// and meet. (A reviewer planted both faults, and no test noticed.)
#[test]
fn a_line_is_the_same_whatever_others_there_are() {
    const LEVELS: u8 = 6;
    let (mut random, mut shorter) = (Random(11), 0);
    for _ in 0..20 {
        let mut courses: Vec<(Kind, Vec<Place>)> = Vec::new();
        for n in 0..24 {
            // Every other one is a few steps of the last level long. (A degree has 1144 or more of them.)
            let course = if n % 2 == 0 {
                let [lat, lon, far] = [(-70.0, 70.0), (-170.0, 170.0), (0.003, 0.03)].map(|(low, high)| random.between(low, high));
                vec![place(lat, lon), place(lat + far * random.between(-0.5, 0.5), lon + far * random.between(0.5, 1.0))]
            } else {
                wandering(&mut random, 12, 2.0)
            };
            let kind = Kind { rank: random.below(3) as u8, dashed: random.below(2) == 0 };
            // And one of the other kind that goes on where it ends.
            let end = course[course.len() - 1];
            let [lat, lon] = [end.lat(), end.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE));
            let next = vec![end, place(lat + random.between(-0.5, 0.5), lon + random.between(0.1, 0.5))];
            courses.extend([(kind, course), (Kind { dashed: !kind.dashed, ..kind }, next)]);
        }
        let alone: Vec<_> = courses.iter().map(|one| what_is_drawn(&cut(std::slice::from_ref(one), LEVELS))).collect();
        for ((kind, course), drawn) in courses.iter().zip(&alone).step_by(4).filter(|((kind, _), _)| kind.dashed) {
            let whole = cut(&[(solid(kind.rank), course.clone())], LEVELS);
            // Shorter than a dash: there from end to end.
            if all_together(&whole, LEVELS - 1) < 47.0 {
                assert_eq!(*drawn, what_is_drawn(&whole), "{course:?}");
                shorter += 1;
            }
        }
        assert_eq!(what_is_drawn(&cut(&courses, LEVELS)), in_order(alone.concat()));
    }
    assert!(shorter > 30, "{shorter} dashed lines that are shorter than a dash");
}

/// In every tile it is said which strokes are dashes: all those of dashed lines, and no others, however
/// short they are.
#[test]
fn dashes_are_told_from_lines_that_are_drawn_as_a_whole() {
    const LEVELS: u8 = 6;
    let (mut random, mut shorter) = (Random(12), 0);
    for _ in 0..10 {
        let courses: Vec<(Kind, Vec<Place>)> = (0..16)
            .map(|n| {
                let kind = Kind { rank: 9 * random.below(3) as u8, dashed: n % 2 == 0 };
                // Some of them are shorter than a dash.
                (kind, if n < 8 { wandering(&mut random, 12, 2.0) } else { wandering(&mut random, 2, 0.02) })
            })
            .collect();
        let strokes = cut(&courses, LEVELS);
        for dashes in [false, true] {
            let these: Vec<_> = courses.iter().filter(|(kind, _)| kind.dashed == dashes).cloned().collect();
            let there = what_is_drawn_as(dashes, &strokes);
            assert!(there == what_is_drawn(&cut(&these, LEVELS)), "dashes: {dashes}");
            let long = |corners: &[Corner]| (0..2).map(|axis| corners[0][axis].abs_diff(corners[corners.len() - 1][axis])).max();
            shorter += there.iter().filter(|(_, _, corners)| !dashes && long(corners) < Some(48)).count();
        }
    }
    assert!(shorter > 100, "{shorter} strokes that are no dashes, and as short");
}

/// A road has another rank than a river that begins to be seen with it, and is in the same tiles.
#[test]
fn a_road_is_cut_like_another_line_that_is_seen_from_as_far() {
    const LEVELS: u8 = 6;
    let mut random = Random(13);
    let courses: Vec<Vec<Place>> = (0..62).map(|_| wandering(&mut random, 12, 2.0)).collect();
    let lines = lines_of(&courses);
    let begins = |n: usize| ROADS_FROM + n as u8 / 2;
    let kinds = |rank: &dyn Fn(usize) -> u8| -> Vec<Option<Kind>> { (0..courses.len()).map(|n| Some(solid(rank(n)))).collect() };
    let rivers = strokes(&lines, &kinds(&begins), LEVELS).unwrap();
    let roads = strokes_seen(&lines, &kinds(&|n| road_rank(begins(n), n % 2 == 1)), LEVELS, road_seen_from).unwrap();
    let as_rivers = what_is_drawn(&roads).into_iter().map(|(tile, rank, corners)| (tile, ROADS_FROM + rank / 2, corners));
    assert!(in_order(as_rivers.collect()) == what_is_drawn(&rivers));
    // Every second one is a motorway, on the last level at any rate.
    let last = what_is_drawn(&roads).into_iter().filter(|(tile, ..)| tile.level == LEVELS - 1);
    let [others, motorways] = last.fold([0; 2], |[a, b], (_, rank, _)| if rank % 2 == 1 { [a, b + 1] } else { [a + 1, b] });
    assert!(others > 200 && motorways > 200, "{others} {motorways}");
}

/// Courses that go on where others end are one line, whichever way they go and in whatever order.
#[test]
fn courses_that_follow_each_other_are_one_line() {
    let mut random = Random(8);
    for _ in 0..40 {
        let course = wandering(&mut random, 60, 3.0);
        let whole = cut(&[(solid(3), course.clone())], 5);
        let mut parts = Vec::new();
        let mut from = 0;
        while from + 1 < course.len() {
            let to = (from + 1 + random.below(12)).min(course.len() - 1);
            let mut part = course[from..=to].to_vec();
            if random.below(2) == 0 {
                part.reverse();
            }
            parts.insert(random.below(parts.len() + 1), (solid(3), part));
            from = to;
        }
        assert!(parts.len() > 4);
        assert_eq!(what_is_drawn(&cut(&parts, 5)), what_is_drawn(&whole));
    }

    // A star of three: nobody can say which two of them are one line. And two of different kinds.
    let [middle, a, b, c] = [(10.0, 10.0), (12.0, 10.0), (9.0, 12.0), (9.0, 8.0)].map(|(lat, lon)| place(lat, lon));
    let strokes_of = |courses: &[(Kind, Vec<Place>)]| cut(courses, 1).size().strokes;
    let star = [(solid(0), vec![middle, a]), (solid(0), vec![b, middle]), (solid(0), vec![middle, c])];
    assert_eq!((strokes_of(&star), strokes_of(&star[..2])), (3, 1));
    let [rank_0, rank_1] = [0, 1].map(|rank| (solid(rank), if rank == 0 { vec![middle, a] } else { vec![b, middle] }));
    assert_eq!(strokes_of(&[rank_0, rank_1]), 2);
    // Both halves of a ring, and one that is closed by itself: it begins and ends with the same corner.
    for ring in [vec![vec![a, b, c], vec![a, c]], vec![vec![b, c, a, b]]] {
        let strokes = cut(&ring.into_iter().map(|course| (solid(0), course)).collect::<Vec<_>>(), 1);
        let all: Vec<Vec<Corner>> = strokes.of(0).map(|stroke| stroke.corners.to_vec()).collect();
        assert!(all.len() == 1 && all[0].len() == 4 && all[0][0] == all[0][3], "{all:?}");
    }
    // Where two maps end, at 180 degrees, one line goes on in the other, and so it does at a pole.
    let over = [(solid(0), vec![place(10.0, 178.0), place(11.0, 180.0)]), (solid(0), vec![place(11.0, -180.0), place(12.0, -178.0)])];
    assert_eq!(strokes_of(&over), 1);
    let pole = [(solid(0), vec![place(88.0, 10.0), place(90.0, 10.0)]), (solid(0), vec![place(90.0, 150.0), place(88.0, 150.0)])];
    assert_eq!(strokes_of(&pole), 1);
}

/// Who knows all of a line has its strokes in every tile in the order in which they follow each other, and all in
/// the direction of the line, however many pieces it came in. So what follows each other in a tile does so in its
/// quarters, and a file that has them after it can say less.
#[test]
fn strokes_of_a_line_stand_in_every_tile_as_they_follow_each_other() {
    let mut random = Random(9);
    let mut more = 0;
    for _ in 0..40 {
        let course = wandering(&mut random, 200, 3.0);
        let of = |strokes: &Strokes, i: usize| -> Vec<Vec<Corner>> { strokes.of(i).map(|stroke| stroke.corners.to_vec()).collect() };
        let whole = cut(&[(solid(3), course.clone())], 5);
        let whole: Vec<Vec<Vec<Corner>>> = (0..whole.pieces().len()).map(|i| of(&whole, i)).collect();
        let mut parts: Vec<(Kind, Vec<Place>)> = course.windows(2).map(|two| (solid(3), two.to_vec())).collect();
        parts.iter_mut().filter(|_| random.below(2) == 0).for_each(|(_, part)| part.reverse());
        (1..parts.len()).for_each(|i| parts.swap(i, random.below(i + 1)));
        let parts = cut(&parts, 5);
        let turned = |mut strokes: Vec<Vec<Corner>>| {
            strokes.reverse();
            strokes.iter_mut().for_each(|corners| corners.reverse());
            strokes
        };
        let is_same = (0..whole.len()).all(|i| of(&parts, i) == whole[i]);
        assert!(is_same || (0..whole.len()).all(|i| turned(of(&parts, i)) == whole[i]));
        more += whole.iter().filter(|strokes| strokes.len() > 2).count();
    }
    assert!(more > 100, "{more} tiles with some strokes");
}

/// Those that are not to be drawn are not there, and each line has a kind.
#[test]
fn what_cannot_be_drawn_is_refused() {
    let courses = [vec![place(1.0, 1.0), place(2.0, 3.0)], vec![place(5.0, 1.0), place(6.0, 3.0)]];
    let lines = lines_of(&courses);
    let of = |kinds: &[Option<Kind>]| strokes(&lines, kinds, 3).map(|strokes| strokes.size().strokes);
    assert_eq!((of(&[Some(solid(0)), Some(solid(0))]), of(&[None, None])), (Ok(6), Ok(0)));
    assert_eq!(of(&[None, Some(solid(LAST_RANK))]), Ok(1), "on the last level only");
    assert_eq!(of(&[Some(solid(0))]).unwrap_err(), "2 lines, and kinds for 1");
    assert_eq!(of(&[None, Some(solid(LAST_RANK + 1))]).unwrap_err(), "line 1 has a rank of 63");
    // Somebody who draws all the globe full of lines: they pass 2.4 million borders of tiles on the last
    // level, or have more dashes than anybody could count.
    let to_and_fro = |times: u32, lat: f64| {
        let end = |i: u32| place(lat - f64::from(i) * 1e-4, if i % 2 == 0 { -40.0 } else { 40.0 });
        lines_of(&[(0..times).map(end).collect()])
    };
    let why = |lines: &Lines, kind: Kind, levels: u8| strokes(lines, &[Some(kind)], levels).map(|_| ()).unwrap_err();
    assert_eq!(why(&to_and_fro(1400, 0.0), solid(0), 12), "lines that pass more than 2000000 borders of tiles");
    assert_eq!(why(&to_and_fro(200, 0.0), dashed(0), 10), "lines of more than 500000 dashes");
    assert_eq!(why(&to_and_fro(1500, 60.0), solid(0), 1), "outlines with more than 10000000 points on their curves");
}

/// What is written is what the engine reads.
#[test]
fn e2e_strokes_go_through_the_gate_as_they_are() {
    let mut random = Random(9);
    for levels in [1, 4, 7] {
        let courses: Vec<(Kind, Vec<Place>)> = (0..30)
            .map(|_| (Kind { rank: random.below(63) as u8, dashed: random.below(3) == 0 }, wandering(&mut random, 30, 2.0)))
            .collect();
        let strokes = cut(&courses, levels);
        let memory = strokes.size().bytes().unwrap();
        assert_eq!(atlas_gate::strokes(&write_strokes(&strokes), memory).unwrap(), strokes);
        assert!(atlas_gate::strokes(&write_strokes(&strokes), memory - 1).is_err());
    }
}
