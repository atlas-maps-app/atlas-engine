//! A tile that is made alone, of nothing but what touches it, against the same one in an Earth that is
//! made at once. And what holds a place in it, against the map, in whole numbers.
#![forbid(unsafe_code)]

use atlas_assembler::{Kind, Seen, mosaic_of, strokes_of, tiles_near_areas, tiles_near_lines, write, write_strokes};
use atlas_geo::cube::{self, Tile};
use atlas_geo::mosaic::{Corner, Cover, Mosaic, STEPS};
use atlas_geo::strokes::{ROADS_FROM, Strokes, road_rank, road_seen_from, seen_from};
use atlas_geo::{Areas, Geodetic, Lines, Place, WGS84_A, WGS84_B, ecef_to_geodetic, geodetic_to_ecef};
use atlas_math::DVec3;
use std::collections::BTreeMap;

/// Natural Earth's land for maps at 1:110 million, public domain.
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

/// Degrees, latitude first.
type Degrees = [f64; 2];
/// Areas, each of them rings.
type World = Vec<Vec<Vec<Place>>>;

/// Where a place on the unit sphere is on the map.
fn on_the_map(unit: DVec3) -> Degrees {
    let place = ecef_to_geodetic(unit.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
    [place.lat.to_degrees(), place.lon.to_degrees()]
}

fn position([lat, lon]: Degrees) -> DVec3 {
    geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))
}

/// Somewhere, and often where it is most difficult: at a corner of the cube, on an edge, at a pole or
/// in the middle of another face, where tiles of all levels have a corner, or where maps end.
fn somewhere(random: &mut Random) -> Degrees {
    loop {
        let at = [0, 1, 2].map(|_| match random.below(5) {
            0 => -1.0,
            1 => 1.0,
            2 => 0.0,
            _ => random.between(-1.0, 1.0),
        });
        if at.iter().any(|at| *at != 0.0) {
            return on_the_map(DVec3::new(at[0], at[1], at[2]).normalize());
        }
    }
}

/// A ring on the map, if there is anything in it. What is beyond 180 degrees is cut off.
fn ring(corners: impl Iterator<Item = Degrees>) -> Option<Vec<Place>> {
    let place = |[lat, lon]: Degrees| Place::from_degrees(lat.clamp(-90.0, 90.0), lon.clamp(-180.0, 180.0)).unwrap();
    let mut ring: Vec<Place> = corners.map(place).collect();
    ring.dedup();
    while ring.len() > 1 && ring[0] == ring[ring.len() - 1] {
        ring.pop();
    }
    (ring.len() > 2).then_some(ring)
}

/// The same rings where they are, and once round the Earth to both sides: areas over 180 degrees are two.
fn round_the_earth(rings: &[Vec<Degrees>]) -> World {
    let beside = |by: f64| -> Vec<Vec<Place>> {
        rings.iter().filter_map(|corners| ring(corners.iter().map(|[lat, lon]| [*lat, lon + by]))).collect()
    };
    [-360.0, 0.0, 360.0].map(beside).into_iter().filter(|area| !area.is_empty()).collect()
}

/// How many degrees to the east are as far as one to the north, but not any number.
fn wide(lat: f64) -> f64 {
    1.0 / lat.to_radians().cos().max(0.05)
}

/// An area with any number of corners, and maybe a lake in it, and an island in that.
fn star(random: &mut Random, [lat, lon]: Degrees, size: f64) -> World {
    let corners = 3 + random.below(30);
    let rings: Vec<Vec<Degrees>> = (0..1 + random.below(3))
        .map(|k| {
            let turn = random.between(0.0, 1.0);
            let corner = |i: usize| {
                let (sin, cos) = ((i as f64 / corners as f64 + turn) * std::f64::consts::TAU).sin_cos();
                let far = size / (1 + 2 * k) as f64 * random.between(0.3, 1.0);
                [lat + far * sin, lon + far * wide(lat) * cos]
            };
            (0..corners).map(corner).collect()
        })
        .collect();
    round_the_earth(&rings)
}

/// Fields side by side. Their common edges are drawn one way by one of them, and any way by the other.
fn fields(random: &mut Random, [lat, lon]: Degrees, size: f64) -> World {
    let n = 2 + random.below(6);
    let node = |random: &mut Random, y: usize, x: usize| {
        let [north, east] = [y, x].map(|at| (at as f64 + random.between(0.0, 0.4)) / n as f64 - 0.5);
        [lat + 2.0 * size * north, lon + 2.0 * size * wide(lat) * east]
    };
    let nodes: Vec<Vec<Degrees>> = (0..=n).map(|y| (0..=n).map(|x| node(random, y, x)).collect()).collect();
    let mut world = World::new();
    for (y, x) in (0..n).flat_map(|y| (0..n).map(move |x| (y, x))) {
        let mut field = vec![nodes[y][x], nodes[y][x + 1], nodes[y + 1][x + 1], nodes[y + 1][x]];
        if random.below(2) == 0 {
            field.reverse();
        }
        if random.below(4) > 0 {
            world.extend(round_the_earth(&[field]));
        }
    }
    world
}

/// Some centimetres to metres wide, and long: a wall, or a cut in an area.
fn narrow(random: &mut Random, [lat, lon]: Degrees, size: f64) -> World {
    let [a, b] = [0, 1].map(|_| [lat + size * random.between(-0.5, 0.5), lon + size * wide(lat) * random.between(-0.5, 0.5)]);
    let (north, east) = (b[0] - a[0], b[1] - a[1]);
    let far = 10f64.powf(random.between(-7.0, -5.0)) / north.hypot(east).max(1e-7);
    let part = random.between(0.2, 0.8);
    let wall = vec![a, b, [a[0] + part * north + far * east, a[1] + part * east - far * north]];
    let around = [[-1.0, -1.0], [-1.0, 1.0], [1.0, 1.0], [1.0, -1.0]].map(|[y, x]| [lat + size * y, lon + size * wide(lat) * x]).to_vec();
    round_the_earth(&if random.below(2) == 0 { vec![around, wall] } else { vec![wall] })
}

/// Between two parallels and two meridians, of which many are borders of tiles or of faces: some of what is
/// on one side of such a border, and some of what is on the other side.
fn blocks(random: &mut Random, [lat, lon]: Degrees, size: f64) -> World {
    let near = |random: &mut Random, at: f64, every: f64| {
        let border = (at / every).round() * every;
        if random.below(3) == 0 { at + size * random.between(-0.5, 0.5) } else { border }
    };
    let mut world = World::new();
    for _ in 0..1 + random.below(5) {
        let [south, west] = [near(random, lat, 90.0), near(random, lon, 45.0)];
        let [north, east] = [south, west].map(|at| at + size * random.between(0.1, 1.0) * if random.below(2) == 0 { 1.0 } else { -1.0 });
        world.extend(round_the_earth(&[vec![[south, west], [south, east], [north, east], [north, west]]]));
    }
    world
}

/// A world by chance for so many levels: things that are together, or somewhere else, over each other or not,
/// and so large that their outlines do not pass more than some hundred tiles of the last level.
fn by_chance(random: &mut Random, levels: u8) -> World {
    let finest = f64::from(levels.max(9) - 9);
    let together = somewhere(random);
    let mut world = World::new();
    for _ in 0..1 + random.below(4) {
        let size = 40.0 * 10f64.powf(-random.between(0.0, 0.5) * f64::from(levels.min(10))) * 0.5f64.powf(finest);
        let near = [0, 1].map(|axis| together[axis] + size * random.between(-0.5, 0.5));
        let at = if random.below(2) == 0 { somewhere(random) } else { [near[0].clamp(-90.0, 90.0), near[1]] };
        world.extend(match random.below(4) {
            0 => star(random, at, size),
            1 => fields(random, at, size),
            2 => blocks(random, at, size),
            _ => narrow(random, at, size),
        });
    }
    world
}

fn areas_of<'a>(world: impl Iterator<Item = &'a Vec<Vec<Place>>>) -> Areas {
    let (mut places, mut ends, mut area_ends) = (Vec::new(), Vec::new(), Vec::new());
    for area in world {
        for ring in area {
            places.extend_from_slice(ring);
            ends.push(places.len() as u32);
        }
        area_ends.push(ends.len() as u32);
    }
    Areas::new(places, ends, area_ends).unwrap()
}

/// So many ids, none of them twice, in no order.
fn ids(n: usize) -> Vec<u64> {
    (1..=n as u64).map(|i| i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 7).collect()
}

/// What is in a tile, and whether it has finer ones.
type Of<T> = BTreeMap<Tile, (T, bool)>;
/// The same for some of these tiles.
type Within<'a, T> = Vec<(Tile, &'a (T, bool))>;
/// Whether it is inside, and outlines.
type Drawn = (Cover, Vec<Vec<Corner>>);

fn drawn(mosaic: &Mosaic) -> Of<Drawn> {
    let chains = |i: usize| mosaic.chains(i).map(<[_]>::to_vec).collect();
    mosaic.pieces().iter().enumerate().map(|(i, piece)| (piece.tile, ((piece.cover, chains(i)), piece.quarters().is_some()))).collect()
}

/// The tile of a level in which a finer one is, or itself.
fn above(mut tile: Tile, level: u8) -> Tile {
    while let Some((within, _)) = tile.within().filter(|_| tile.level > level) {
        tile = within;
    }
    tile
}

/// Holds tiles of a level that are made alone against the whole Earth. `near`: which of the things have to be
/// known for which tiles. `made` makes one out of these, last ones first. `nothing`: what is there where
/// nothing is drawn. Says how many tiles were compared, and in how many of them something is.
fn hold<T: PartialEq + std::fmt::Debug>(
    whole: &Of<T>,
    level: u8,
    near: &[Vec<Tile>],
    most: usize,
    random: &mut Random,
    made: impl Fn(Tile, &[usize]) -> Of<T>,
    nothing: impl Fn(&T) -> T,
) -> [usize; 2] {
    let mut there: BTreeMap<Tile, Within<T>> = BTreeMap::new();
    for (tile, what) in whole.iter().filter(|(tile, _)| tile.level > level) {
        there.entry(above(*tile, level)).or_default().push((*tile, what));
    }
    let mut needed: BTreeMap<Tile, Vec<usize>> = there.keys().map(|tile| (*tile, Vec::new())).collect();
    for (thing, tiles) in near.iter().enumerate().rev() {
        tiles.iter().for_each(|tile| needed.entry(*tile).or_default().push(thing));
    }
    let mut needed: Vec<(Tile, Vec<usize>)> = needed.into_iter().collect();
    while needed.len() > most {
        needed.swap_remove(random.below(needed.len()));
    }
    let mut met = [0; 2];
    for (tile, things) in needed {
        let alone = made(tile, &things);
        met[0] += alone.len();
        met[1] += alone.values().filter(|(what, _)| *what != nothing(what)).count();
        let Some(there) = there.get(&tile) else {
            // Nothing begins, ends or goes through here: so it is what is around it.
            let around = (0..=level).rev().find_map(|level| whole.get(&above(tile, level))).unwrap();
            let quarters: Of<T> = [0, 1, 2, 3].map(|i| (tile.quarter(i), (nothing(&around.0), false))).into_iter().collect();
            assert_eq!(alone, quarters, "in {tile:?}");
            continue;
        };
        assert!(alone.keys().eq(there.iter().map(|(tile, _)| tile)), "there are other tiles in {tile:?}");
        for ((tile, alone), (_, whole)) in alone.iter().zip(there) {
            assert_eq!(alone, *whole, "{tile:?}");
        }
    }
    met
}

/// For each of the areas all tiles of a level for which somebody has to know it, one by one: what lies in an
/// area as a whole is told by coarser ones.
fn near_areas(areas: &Areas, level: u8, levels: u8) -> Vec<Vec<Tile>> {
    fn all_in(tile: Tile, level: u8) -> Vec<Tile> {
        if tile.level == level { vec![tile] } else { (0..4).flat_map(|i| all_in(tile.quarter(i), level)).collect() }
    }
    let near = tiles_near_areas(areas, level, levels).unwrap();
    near.into_iter().map(|tiles| tiles.into_iter().flat_map(|tile| all_in(tile, level)).collect()).collect()
}

fn hold_areas(whole: &Of<Drawn>, world: &World, ids: &[u64], [level, levels]: [u8; 2], most: usize, random: &mut Random) -> [usize; 2] {
    let near = near_areas(&areas_of(world.iter()), level, levels);
    let made = |tile: Tile, things: &[usize]| {
        let ids: Vec<u64> = things.iter().map(|i| ids[*i]).collect();
        let alone = mosaic_of(Some(tile), &areas_of(things.iter().map(|i| &world[*i])), &ids, levels);
        drawn(&alone.unwrap_or_else(|why| panic!("{tile:?}: {why}")))
    };
    hold(whole, level, &near, most, random, made, |(cover, _)| (*cover, Vec::new()))
}

/// Holds one tile that is made alone, of one area, against the whole Earth. Says whether something is drawn
/// in it, or `None` if nobody needs the area there.
fn hold_tile(area: &[Vec<Place>], tile: Tile, levels: u8) -> Option<bool> {
    let areas = areas_of([area.to_vec()].iter());
    if !near_areas(&areas, tile.level, levels)[0].contains(&tile) {
        return None;
    }
    let mut whole = drawn(&mosaic_of(None, &areas, &[1], levels).unwrap());
    whole.retain(|other, _| other.level <= tile.level || above(*other, tile.level) == tile);
    let made = |_: Tile, _: &[usize]| drawn(&mosaic_of(Some(tile), &areas, &[1], levels).unwrap_or_else(|why| panic!("{area:?}: {why}")));
    Some(hold(&whole, tile.level, &[vec![tile]], 1, &mut Random(0), made, |(cover, _)| (*cover, Vec::new()))[1] > 0)
}

/// Everybody who makes a tile gets the same one, whatever else he knows, and in whatever order. Its
/// coasts are those of all areas together, at faces' edges and corners, at the poles and where maps end.
#[test]
fn a_tile_with_areas_made_alone_is_the_one_of_the_whole_earth() {
    let mut met = [0; 2];
    for seed in 0..120 {
        let mut random = Random(seed);
        let levels = 2 + random.below(if seed % 4 == 3 { 15 } else { 9 }) as u8;
        let world = by_chance(&mut random, levels);
        let ids = ids(world.len());
        let whole = mosaic_of(None, &areas_of(world.iter()), &ids, levels).unwrap_or_else(|why| panic!("world {seed}: {why}"));
        let whole = drawn(&whole);
        for level in (0..levels - 1).filter(|level| level % 3 == seed as u8 % 3) {
            let more = hold_areas(&whole, &world, &ids, [level, levels], 25, &mut random);
            (met[0], met[1]) = (met[0] + more[0], met[1] + more[1]);
        }
    }
    assert!(met[0] > 20_000 && met[1] > 10_000, "{met:?}");
}

/// Lines, each of them courses, and how they are drawn.
type LinesByChance = Vec<(Option<Kind>, Vec<Vec<Place>>)>;

/// The way over some corners as courses on a map, which ends at 180 degrees and begins again at -180.
fn courses(corners: &[Degrees]) -> Vec<Vec<Place>> {
    let place = |[lat, lon]: Degrees, turns: f64| Place::from_degrees(lat, (lon - 360.0 * turns).clamp(-180.0, 180.0)).unwrap();
    let turns = |[_, lon]: Degrees| ((lon + 180.0) / 360.0).floor();
    let mut courses = vec![vec![place(corners[0], turns(corners[0]))]];
    for two in corners.windows(2) {
        let [a, b] = [two[0], two[1]].map(turns);
        if a != b {
            let end = 360.0 * a.max(b) - 180.0;
            let lat = two[0][0] + (end - two[0][1]) / (two[1][1] - two[0][1]) * (two[1][0] - two[0][0]);
            courses.last_mut().unwrap().push(place([lat, end], a));
            courses.push(vec![place([lat, end], b)]);
        }
        courses.last_mut().unwrap().push(place(two[1], b));
    }
    courses.iter_mut().for_each(Vec::dedup);
    courses.retain(|course| course.len() > 1);
    courses
}

/// Lines that wander about, some of them along parallels and meridians, or from a corner of another one on.
/// They are given in pieces, of which each may go either way and be a line of its own.
fn lines_by_chance(random: &mut Random, levels: u8) -> LinesByChance {
    let mut lines: LinesByChance = Vec::new();
    for _ in 0..1 + random.below(6) {
        let finest = f64::from(levels.max(9) - 9);
        let size = 20.0 * 10f64.powf(-random.between(0.0, 0.5) * f64::from(levels.min(10))) * 0.5f64.powf(finest);
        let mut at = somewhere(random);
        if let Some((_, courses)) = lines.last().filter(|_| random.below(2) == 0) {
            let there = courses[0][random.below(courses[0].len())];
            at = [there.lat(), there.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE));
        }
        let mut corners = vec![at];
        for _ in 0..1 + random.below(30) {
            let far = [0, 1].map(|_| if random.below(6) == 0 { 0.0 } else { size * random.between(-0.5, 0.5) });
            at = [(at[0] + far[0]).clamp(-90.0, 90.0), at[1] + far[1] * wide(at[0])];
            corners.push(at);
        }
        let rank = random.below(4 * usize::from(levels)).min(62) as u8;
        let kind = (random.below(8) > 0).then_some(Kind { dashed: random.below(3) == 0, rank });
        for course in courses(&corners) {
            let mut from = 0;
            while from + 1 < course.len() {
                let to = (from + 1 + random.below(12)).min(course.len() - 1);
                let mut piece = course[from..=to].to_vec();
                if random.below(2) == 0 {
                    piece.reverse();
                }
                match lines.last_mut().filter(|line| line.0 == kind && random.below(3) == 0) {
                    Some((_, courses)) => courses.push(piece),
                    None => lines.push((kind, vec![piece])),
                }
                from = to;
            }
        }
    }
    lines
}

fn lines_of<'a>(lines: impl Iterator<Item = &'a (Option<Kind>, Vec<Vec<Place>>)>) -> (Lines, Vec<Option<Kind>>) {
    let (mut places, mut ends, mut line_ends, mut kinds) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (kind, courses) in lines {
        for course in courses {
            places.extend_from_slice(course);
            ends.push(places.len() as u32);
        }
        line_ends.push(ends.len() as u32);
        kinds.push(*kind);
    }
    (Lines::new(places, ends, line_ends).unwrap(), kinds)
}

/// The rank of each stroke, whether it is to be dashed, and its corners.
type Strokes3 = Vec<(u8, bool, Vec<Corner>)>;

fn drawn_strokes(strokes: &Strokes) -> Of<Strokes3> {
    let of = |i: usize| {
        let whole = strokes.of(i).len() - strokes.dashes(i);
        strokes.of(i).enumerate().map(|(n, stroke)| (stroke.rank, n >= whole, stroke.corners.to_vec())).collect()
    };
    strokes.pieces().iter().enumerate().map(|(i, piece)| (piece.tile, (of(i), piece.quarters().is_some()))).collect()
}

fn hold_lines(
    whole: &Of<Strokes3>,
    lines: &LinesByChance,
    ids: &[u64],
    [level, levels]: [u8; 2],
    most: usize,
    random: &mut Random,
) -> [usize; 2] {
    let near = tiles_near_lines(&lines_of(lines.iter()).0, level, levels).unwrap();
    let made = |tile: Tile, things: &[usize]| {
        let ids: Vec<u64> = things.iter().map(|i| ids[*i]).collect();
        let (some, kinds) = lines_of(things.iter().map(|i| &lines[*i]));
        drawn_strokes(&strokes_of(Some(tile), &some, &kinds, &ids, levels, seen_from).unwrap_or_else(|why| panic!("{tile:?}: {why}")))
    };
    hold(whole, level, &near, most, random, made, |_| Vec::new())
}

/// The same for lines: which of them are one, where that begins, and what of it is drawn does not hang on
/// what is known of it elsewhere.
#[test]
fn a_tile_with_lines_made_alone_is_the_one_of_the_whole_earth() {
    let mut met = [0; 2];
    for seed in 0..200 {
        let mut random = Random(1000 + seed);
        let levels = 2 + random.below(if seed % 4 == 3 { 15 } else { 9 }) as u8;
        let lines = lines_by_chance(&mut random, levels);
        let ids = ids(lines.len());
        let (all, kinds) = lines_of(lines.iter());
        let whole = strokes_of(None, &all, &kinds, &ids, levels, seen_from).unwrap_or_else(|why| panic!("world {seed}: {why}"));
        let whole = drawn_strokes(&whole);
        for level in (0..levels - 1).filter(|level| level % 3 == seed as u8 % 3) {
            let more = hold_lines(&whole, &lines, &ids, [level, levels], 25, &mut random);
            (met[0], met[1]) = (met[0] + more[0], met[1] + more[1]);
        }
    }
    assert!(met[0] > 20_000 && met[1] > 10_000, "{met:?}");
}

/// Which rank a line has that begins to be seen in this one of 31 steps.
type Rank = fn(u8) -> u8;

/// The rank of a road says in another way from when on it is seen. Made alone it is where another line is
/// that is seen from as far, and nowhere else.
#[test]
fn a_road_made_alone_is_where_another_line_is_that_is_seen_from_as_far() {
    let mut met = [0; 2];
    for seed in 0..100 {
        let mut random = Random(6000 + seed);
        let levels = 3 + random.below(6) as u8;
        let lines = lines_by_chance(&mut random, levels);
        let (all, kinds) = lines_of(lines.iter());
        let ranks: [(Rank, Seen); 2] = [(|n| ROADS_FROM + n, seen_from), (|n| road_rank(ROADS_FROM + n, false), road_seen_from)];
        for tile in [None, Some(Tile::whole(seed as u8 % 6))] {
            let [others, roads] = ranks.map(|(rank, seen_from)| {
                // Roads have as many.
                let kind = |kind: &Option<Kind>| kind.map(|kind| Kind { rank: rank(kind.rank % 31), ..kind });
                let kinds: Vec<Option<Kind>> = kinds.iter().map(kind).collect();
                drawn_strokes(&strokes_of(tile, &all, &kinds, &ids(lines.len()), levels, seen_from).unwrap())
            });
            let of = |(rank, dashed, corners): &(u8, bool, Vec<Corner>)| (ROADS_FROM + rank / 2, *dashed, corners.clone());
            let as_others = roads.iter().map(|(tile, (strokes, more))| (*tile, (strokes.iter().map(of).collect(), *more)));
            assert!(as_others.collect::<Of<Strokes3>>() == others, "world {seed}, {tile:?}");
            // Tiles with finer ones, in which are lines, and in which are none yet.
            let first = others.values().filter(|(_, more)| *more);
            first.for_each(|(strokes, _)| met[usize::from(strokes.is_empty())] += 1);
        }
    }
    assert!(met[0] > 1000 && met[1] > 500, "{met:?}");
}

/// The coasts of the Earth, as areas and as lines, all tiles of three levels one by one.
#[test]
fn the_land_made_tile_by_tile_is_the_land_made_at_once() {
    let file = atlas_gate::unzip(LAND, "ne_110m_land.shp", 1 << 20).unwrap();
    let land = atlas_gate::shapefile_areas(&file).unwrap();
    let world: World = (0..land.len()).map(|area| land.rings_of(area).map(<[_]>::to_vec).collect()).collect();
    let kind = |rank: usize| Some(Kind { dashed: rank % 3 == 0, rank: rank as u8 });
    let lines: LinesByChance = land.rings().enumerate().map(|(i, ring)| (kind(i % 20), vec![[ring, &ring[..1]].concat()])).collect();
    let mut random = Random(5);
    let levels = 6;

    let whole = drawn(&mosaic_of(None, &land, &ids(world.len()), levels).unwrap());
    let met = [0, 2, 3].map(|level| hold_areas(&whole, &world, &ids(world.len()), [level, levels], usize::MAX, &mut random));
    // All that are finer than the first level, the third and the fourth.
    assert_eq!(met[0][0], whole.len() - 6);
    assert!(met[1][1] > 1000 && met[2][1] > 1000, "{met:?}");

    let (all, kinds) = lines_of(lines.iter());
    let whole = drawn_strokes(&strokes_of(None, &all, &kinds, &ids(lines.len()), levels, seen_from).unwrap());
    let met = [0, 2, 3].map(|level| hold_lines(&whole, &lines, &ids(lines.len()), [level, levels], usize::MAX, &mut random));
    assert_eq!(met[0][0], whole.len() - 6);
    assert!(met[1][1] > 1000 && met[2][1] > 1000, "{met:?}");
}

/// Somebody has to know a thing for a tile if it comes closer to that than a 64th of its side, or holds it.
/// Nobody has to for one that stays away: so that nobody reads what he does not need.
#[test]
fn a_tile_needs_what_comes_closer_than_a_64th_of_its_side() {
    let place = |at: DVec3| {
        let [lat, lon] = on_the_map(at);
        Place::from_degrees(lat, lon).unwrap()
    };
    // In the middle of a face, on the edge of one with other axes than its neighbour, at a corner of the cube,
    // and a whole face. (None at 180 degrees or at a pole: on a map an edge from one side of them to the other
    // goes round the Earth.)
    let tiles = [(3, 0, 2, 5), (3, 2, 0, 3), (3, 1, 7, 7), (2, 4, 3, 2), (3, 5, 5, 0), (0, 3, 0, 0)];
    let tiles = tiles.map(|(level, face, x, y)| Tile { level, face, x, y });
    for tile in tiles {
        let levels = tile.level + 9;
        for (far, is_needed) in [(0.0, true), (0.7, true), (1.4, false), (3.0, false)] {
            for side in 0..4 {
                for along in [0.0, 0.31, 1.0] {
                    // A thing so far from the tile, and much smaller than that.
                    let out = 1.0 + far / 64.0;
                    let corner = |far: f64, along: f64| match side {
                        0 => place(tile.at(far, along)),
                        1 => place(tile.at(1.0 - far, along)),
                        2 => place(tile.at(along, far)),
                        _ => place(tile.at(along, 1.0 - far)),
                    };
                    let thing = vec![corner(out, along), corner(out + 0.0005, along + 0.0002), corner(out + 0.0005, along - 0.0002)];
                    let near = tiles_near_areas(&areas_of([vec![thing.clone()]].iter()), tile.level, levels).unwrap();
                    assert_eq!(near[0].contains(&tile), is_needed, "an area {far} from side {side} of {tile:?}");
                    let near = tiles_near_lines(&lines_of([(None, vec![thing])].iter()).0, tile.level, levels).unwrap();
                    assert_eq!(near[0].contains(&tile), is_needed, "a line {far} from side {side} of {tile:?}");
                }
            }
        }
    }
    // What comes close to a corner of a tile, and is in none of the four beside it.
    for (far, is_needed) in [(0.05, true), (0.9, true), (1.2, false)] {
        for [x, y] in [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]] {
            let out = |far: f64| 0.5 + far / 64.0;
            let corner = |a: f64, b: f64| place(tiles[0].at(0.5 + x * out(far + a), 0.5 + y * out(far + b)));
            let thing = vec![corner(0.0, 0.0), corner(0.03, 0.01), corner(0.01, 0.03)];
            let near = tiles_near_areas(&areas_of([vec![thing]].iter()), tiles[0].level, tiles[0].level + 9).unwrap();
            assert_eq!(near[0].contains(&tiles[0]), is_needed, "an area {far} from the corner at {x}, {y}");
        }
    }
    // Around a pole, where maps end and four tiles meet.
    for (pole, face) in [(90.0, 4), (-90.0, 5)] {
        let corner = |[lat, lon]: Degrees| Place::from_degrees(lat, lon).unwrap();
        let cap = [[0.9999 * pole, -180.0], [0.9999 * pole, 180.0], [pole, 180.0], [pole, -180.0]].map(corner).to_vec();
        let near = tiles_near_areas(&areas_of([vec![cap]].iter()), 4, 10).unwrap();
        assert_eq!(near[0], [(7, 7), (7, 8), (8, 7), (8, 8)].map(|(x, y)| Tile { level: 4, face, x, y }));
    }
    // What holds the tile, and what goes through it without a corner in it.
    let tile = Tile { level: 4, face: 0, x: 9, y: 9 };
    let around = [[-1.5, -1.5], [2.5, -1.5], [2.5, 2.5], [-1.5, 2.5]].map(|[x, y]| place(tile.at(x, y))).to_vec();
    let through = vec![place(tile.at(-2.5, 0.4)), place(tile.at(3.5, 0.7))];
    let around = areas_of([vec![around]].iter());
    let near = near_areas(&around, 4, 10);
    assert!(near[0].contains(&tile) && near[0].len() == 25, "{} tiles", near[0].len());
    // And of a level that is six times finer it holds all 4^6 in there.
    let near = near_areas(&around, 10, 16);
    assert_eq!(near[0].iter().filter(|finer| above(**finer, 4) == tile).count(), 4096);
    let near = tiles_near_lines(&lines_of([(None, vec![through])].iter()).0, 4, 10).unwrap();
    assert!(near[0].contains(&tile) && near[0].len() == 7, "{} tiles", near[0].len());
}

/// Units from the middle of a face to its edge. In whole ones all places are that anything is made of.
const HALF: i64 = 1 << 29;

/// On which face a place of the map is, and where, in units and parts of them.
fn units(place: Place) -> (u8, [f64; 2]) {
    let s = cube::to_unit(position([place.lat(), place.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE))));
    let face = cube::face_of(s);
    let q = cube::to_face(face, s);
    (face, [q.x / q.z, q.y / q.z].map(|at| at * HALF as f64))
}

/// The place of the map that is nearest to a unit of a face. Whether it is that unit, and nothing beside it,
/// is said, too. (Not every unit has one: at the corners of the cube they are smaller than the steps of the
/// map.)
fn aim(face: u8, at: [i64; 2]) -> (Place, bool) {
    let [x, y] = at.map(|at| at as f64 / HALF as f64);
    let [lat, lon] = on_the_map(cube::from_face(face, DVec3::new(x, y, 1.0)).normalize());
    let there = Place::from_degrees(lat, lon).unwrap();
    let far = |place: &Place| {
        let (other, is) = units(*place);
        if other == face { (is[0] - at[0] as f64).abs().max((is[1] - at[1] as f64).abs()) } else { f64::INFINITY }
    };
    let around = (0..49).filter_map(|i| Place::new(there.lat() + i % 7 - 3, there.lon() + i / 7 - 3));
    let nearest = around.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap();
    (nearest, far(&nearest) < 0.499)
}

/// A tile by chance that touches no edge of its face, and where it begins there, in units.
fn tile_by_chance(random: &mut Random, level: u8, face: u8) -> (Tile, [i64; 2]) {
    let [x, y] = [0, 1].map(|_| 1 + random.below((1 << level) - 2) as u32);
    (Tile { level, face, x, y }, [x, y].map(|at| (i64::from(at) << (30 - level)) - HALF))
}

/// What is looked at for a tile ends one rim beside it. An outline exactly on the left side of that, or past
/// the corner of a cell there within some units, is counted once, as elsewhere. (By chance one is hardly ever
/// there.)
#[test]
fn an_outline_on_the_side_of_what_is_looked_at_counts_once() {
    let mut met = [0; 2];
    for seed in 0..160 {
        let mut random = Random(9000 + seed);
        let (level, face) = (2 + random.below(5) as u8, random.below(6) as u8);
        let last = level + 1 + random.below(6) as u8;
        let (tile, [x, y]) = tile_by_chance(&mut random, level, face);
        let [side, cell] = [level, last].map(|level| 1i64 << (30 - level));
        let wide = ((64i64 << (last - level)) / 4096).max(1) * cell;
        let left = x - wide;
        let mut some = |from: i64, to: i64| from + random.below((to - from) as usize) as i64;
        let corners: Vec<[i64; 2]> = if seed % 2 == 0 {
            // With corners all along that side, for on the map it is bent.
            let [low, high] = [y - wide - 1000, y + side + wide + 1000];
            let along = (0..200).map(|i| [left, high - (high - low) * i / 200]);
            [[left, low], [x + some(side / 8, side), low], [x + some(side / 8, side), high]].into_iter().chain(along).collect()
        } else {
            let corner = y - wide + cell * some(1, (side + 2 * wide) / cell);
            let [a, b, c, d] = [0; 4].map(|_: i64| some(0, 5));
            let (sign, far) = (1 - 2 * some(0, 2), side / 3);
            let beside = [[left - a, corner + sign * b], [left + 1 + c, corner - sign * d]];
            beside.into_iter().chain([[left + far, corner - sign * far], [left + far, corner + sign * far]]).collect()
        };
        let places: Vec<(Place, bool)> = corners.into_iter().map(|at| aim(face, at)).collect();
        if seed % 2 == 0 || places.iter().all(|(_, is_there)| *is_there) {
            let mut ring: Vec<Place> = places.into_iter().map(|(place, _)| place).collect();
            ring.dedup();
            met[seed as usize % 2] += usize::from(hold_tile(&[ring], tile, last + 1).unwrap());
        }
    }
    assert!(met[0] > 70 && met[1] > 25, "{met:?}");
}

/// A bar on the end of a wall that is ten centimetres wide and goes out of the tile: straight, or round a
/// corner. It is drawn, or not, as whoever sees all of the wall has it, wherever that ends: a little behind
/// the rim, or before it.
#[test]
fn what_is_on_a_wall_that_goes_out_of_a_tile_is_drawn_as_by_who_sees_all_of_it() {
    let mut met = [0; 2];
    for (level, face) in [3, 5, 7].into_iter().flat_map(|level| (0..6).map(move |face| (level, face))) {
        let mut random = Random(u64::from(face) * 31 + u64::from(level));
        for i in 0..12 {
            // Steps of the quarters of the tile.
            let step = 1i64 << (30 - 13 - level);
            let (tile, [x, y]) = tile_by_chance(&mut random, level, face);
            let mut some = |from: usize, to: usize| (from + random.below(to - from)) as i64;
            let (wide, bar) = (9, 9 * step);
            let (x, top) = (x + step * some(4096, 5120), y + step * some(5, 60));
            let mut ring = if i % 2 == 0 {
                let end = y - step * some(20, 700);
                vec![[x, end], [x + wide, end]]
            } else {
                let (end, aside) = (y - step * some(140, 400), x + step * some(20, 700));
                vec![[x, end], [aside, end], [aside, end + wide], [x + wide, end + wide]]
            };
            ring.extend([[x + wide, top], [x + bar, top], [x + bar, top + step / 3], [x - bar, top + step / 3], [x - bar, top], [x, top]]);
            let ring: Vec<Place> = ring.into_iter().map(|at| aim(face, at).0).collect();
            met[usize::from(hold_tile(&[ring], tile, level + 8).unwrap())] += 1;
        }
    }
    assert!(met[1] > 100, "{met:?}");
}

/// What comes to one unit has no outline. So it holds nothing, also not a place at which the map is asked
/// what is there: a hole of some millimetres makes no sea of a whole tile, nor an island land.
#[test]
fn what_is_no_larger_than_a_unit_holds_no_place() {
    // Three places around one, as close as they can be, if all of them come to one unit.
    let smallest = |p: Place| {
        let unit = |place: &Place| (units(*place).0, units(*place).1.map(f64::round));
        let around =
            |[west, east, top]: [i32; 3]| [[0, west], [0, east], [1, top]].map(|[y, x]| Place::new(p.lat() + y, p.lon() + x).unwrap());
        let all = [[-1, 1, 0], [0, 1, 0], [0, 1, 1], [0, 2, 1], [-1, 1, 1], [-1, 1, -1], [0, 1, -1], [0, 3, 1], [-2, 1, 0]].map(around);
        all.into_iter().find(|three| three.iter().all(|place| unit(place) == unit(&three[0]))).map(Vec::from)
    };
    let (levels, mut met) = (13, [0; 3]);
    for i in 0..16_800 {
        let level = 3 + (i % 7) as u8;
        let (tile, _) = tile_by_chance(&mut Random(i), level, (i / 7 % 6) as u8);
        let on = |[x, y]: [f64; 2]| {
            let [lat, lon] = on_the_map(tile.at(x, y));
            Place::from_degrees(lat, lon).unwrap()
        };
        // Where it is asked first what is in a tile and its rim.
        let rim = (1.0 / 64.0f64).max(0.5f64.powi(i32::from(levels - 1 - level)));
        if let Some(three) = smallest(on([0.37, 0.61].map(|part| part * (1.0 + 2.0 * rim) - rim))) {
            // As a hole in land that holds the tile. (Not where a map ends or at a pole: there it does not.)
            let land = [[-0.4, -0.4], [1.4, -0.4], [1.4, 1.4], [-0.4, 1.4]].map(on).to_vec();
            met[0] += usize::from(hold_tile(&[land, three.clone()], tile, levels).is_some());
            // As an island in the sea.
            let alone = drawn(&mosaic_of(Some(tile), &areas_of([vec![three.clone()]].iter()), &[1], levels).unwrap());
            assert!(alone.values().all(|((cover, _), _)| *cover == Cover::None), "{three:?} in {tile:?}");
            met[1] += 1;
        }
        // Where it is asked whether a tile lies in an area, if that has something in the tile beside it.
        if let Some(three) = smallest(on([0.4, 0.3])) {
            let beside = Tile { x: tile.x ^ 1, ..tile };
            let to_there = f64::from(beside.x) - f64::from(tile.x);
            let island = [[0.3, 0.3], [0.7, 0.3], [0.5, 0.7]].map(|[x, y]| on([x + to_there, y])).to_vec();
            let near = |rings: &[Vec<Place>]| near_areas(&areas_of([rings.to_vec()].iter()), level, levels);
            assert_eq!(near(&[island.clone(), three.clone()]), near(&[island]), "{three:?}");
            met[2] += 1;
        }
    }
    assert!(met.iter().all(|met| *met > 15), "{met:?}");
}

/// A thing of four corners may be needed for very many tiles. Those that lie in it are said by few, however
/// fine the level. Those along its outline are said one by one, which takes as long as there are of them.
/// (All were sorted again for every cell, once there were 65,536.) And what is too much for whoever makes a
/// tile is so here.
#[test]
fn for_what_is_large_the_tiles_are_told_in_few_words() {
    let all = |corners: &[Degrees]| areas_of([vec![ring_of(corners.to_vec())]].iter());
    // All that is north of 60 degrees: a circle on the face around the pole, of whose half side it takes this part.
    let cap = all(&[[60.0, -180.0], [60.0, 180.0], [90.0, 180.0], [90.0, -180.0]]);
    let part = WGS84_A / WGS84_B / 60.0f64.to_radians().tan();
    for level in [6, 8, 10] {
        let side = f64::from(1u32 << level);
        let near = tiles_near_areas(&cap, level, level + 6).unwrap().remove(0);
        let count: u64 = near.iter().map(|tile| 1u64 << (2 * (level - tile.level))).sum();
        // It passes 8 borders of tiles for each one along its radius. Half of the tiles there are more than
        // what is in it, and some are only near it.
        let (inside, along) = (std::f64::consts::PI / 4.0 * (part * side).powi(2), 4.0 * part * side);
        let more = (count as f64 - inside) / along;
        assert!((0.45..0.6).contains(&more), "{more} of the {along} tiles along it are more than the {inside} in it on level {level}");
        assert!((near.len() as f64) < 4.0 * along, "{} tiles for {count} on level {level}", near.len());
    }
    // 11 m wide, and so many degrees long.
    let strip = |far: f64| all(&[[40.0, -180.0], [40.0, far - 180.0], [40.0001, far - 180.0], [40.0001, -180.0]]);
    let time = |far: f64| {
        // The least of three: a machine that has much else to do may let this one wait.
        let once = || {
            let begin = std::time::Instant::now();
            let near = tiles_near_areas(&strip(far), 14, 16).unwrap();
            (begin.elapsed().as_secs_f64(), near[0].len())
        };
        (0..3).map(|_| once()).reduce(|a, b| (a.0.min(b.0), a.1)).unwrap()
    };
    let [(short, few), (long, many)] = [80.0, 154.0].map(time);
    assert!(few < 65_536 && many > 66_000 && long < 10.0 * short + 1.0, "{few} tiles in {short:.2} s, and {many} in {long:.2} s");
    // From pole to pole and back.
    let to_and_fro = |n: i32| (0..n).map(|k| [f64::from(k % 2 * 178 - 89), f64::from(k) * 0.001]).collect::<Vec<Degrees>>();
    let why = "one thing that passes more than 2000000 borders of tiles";
    assert_eq!(tiles_near_areas(&all(&to_and_fro(40)), 0, 16).unwrap_err(), why);
    assert_eq!(tiles_near_lines(&lines_of([(None, vec![ring_of(to_and_fro(40))])].iter()).0, 0, 16).unwrap_err(), why);
}

/// Nothing is drawn of a line that comes to one unit. But two others are one because of it, if it goes from
/// where one of them ends to where the other one begins. And two that end in one place are not, if it ends
/// there, too. So whoever makes a tile there has to know it.
#[test]
fn a_line_that_is_no_larger_than_a_unit_joins_others_and_parts_them() {
    let kind = Some(Kind { dashed: false, rank: 0 });
    let (mut random, mut met) = (Random(12), [0; 2]);
    for i in 0..160 {
        // Somewhere, and on borders of tiles: the equator and three meridians.
        let place = |lat: f64, lon: f64| Place::from_degrees(lat, lon).unwrap();
        let [lat, lon] = [random.between(-75.0, 75.0), random.between(-175.0, 175.0)];
        let a = match i % 4 {
            0 => place(0.0, lon),
            1 => place(lat, f64::from(i % 3) * 90.0 - 90.0),
            _ => place(lat, lon),
        };
        let b = Place::new(a.lat(), a.lon() + 1).unwrap();
        let [one, other] = [a, b].map(units);
        if (one.0, one.1.map(f64::round)) != (other.0, other.1.map(f64::round)) {
            continue;
        }
        let far = |from: Place, north: i32, east: i32| Place::new(from.lat() + north, from.lon() + east).unwrap();
        let first = vec![far(a, -5_000_000, -7_000_000), a];
        for (parted, last) in [vec![b, far(b, 4_000_000, 8_000_000)], vec![a, far(a, 4_000_000, 8_000_000)]].into_iter().enumerate() {
            let lines: LinesByChance = [first.clone(), vec![a, b], last].map(|course| (kind, vec![course])).to_vec();
            let (all, kinds) = lines_of(lines.iter());
            let ids = ids(3);
            let whole = drawn_strokes(&strokes_of(None, &all, &kinds, &ids, 9, seen_from).unwrap());
            for level in [2, 4, 6] {
                met[parted] += hold_lines(&whole, &lines, &ids, [level, 9], usize::MAX, &mut random)[1];
            }
        }
    }
    assert!(met.iter().all(|met| *met > 500), "{met:?}");
}

/// Where outlines meet in a point each goes on with the one that has the same part of what is outside on its
/// right. So two islands that touch there have one outline, and two lakes two. It is told by their size: on a
/// level on which one of them is too small to be drawn, and both together are not.
#[test]
fn outlines_that_meet_in_a_point_go_on_along_the_same_sea() {
    let level = 6;
    let steps = f64::from(STEPS) * f64::from(1u32 << level);
    for face in 0..6 {
        // In the middle of a tile, where four cells meet, somewhere in it, and on the edge between two faces.
        for [x, y] in [[20.5, 33.5], [20.5001, 33.5003], [64.0, 21.5], [64.0, 21.5003], [40.5, 0.0]].map(|at| at.map(|at| at / 64.0)) {
            // A square from so many steps to so many, up and to the right.
            let square = |from: f64, to: f64| {
                let on = |[a, b]: [f64; 2]| on_the_map(Tile::whole(face).at(x + a / steps, y + b / steps));
                ring_of([[from, from], [to, from], [to, to], [from, to]].map(on).to_vec())
            };
            // Two of these go round 13 square steps each. (What goes round 19.2 is drawn.)
            let [one, other, around] = [square(-3.6, 0.0), square(0.0, 3.6), square(-90.0, 90.0)];
            assert_eq!(one.iter().filter(|place| other.contains(place)).count(), 1);
            // How many corners are drawn there on that level.
            let there = |world: World| {
                let mosaic = mosaic_of(None, &areas_of(world.iter()), &ids(world.len()), level + 3).unwrap();
                let pieces = mosaic.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == level);
                let corners = pieces.flat_map(|(i, piece)| mosaic.chains(i).flatten().map(|corner| (piece.tile, *corner)));
                let far = |(tile, [a, b]): (Tile, Corner)| {
                    let at = tile.at(f64::from(a) / f64::from(STEPS), f64::from(b) / f64::from(STEPS));
                    (at - Tile::whole(face).at(x, y)).length() * steps / 2.0
                };
                corners.map(far).filter(|far| *far < 10.0).count()
            };
            let at = format!("{x} {y} of face {face}");
            assert_eq!(there(vec![vec![one.clone()]]), 0, "an island at {at}");
            assert!(there(vec![vec![one.clone()], vec![other.clone()]]) > 0, "two islands at {at}");
            assert_eq!(there(vec![vec![around.clone(), one.clone(), other.clone()]]), 0, "two lakes at {at}");
        }
    }
}

/// An id says for everybody who comes first. So each is there once, for every thing.
#[test]
fn things_without_ids_of_their_own_are_refused() {
    let place = |lat: f64, lon: f64| Place::from_degrees(lat, lon).unwrap();
    let triangle = |lon: f64| vec![place(1.0, lon), place(1.0, lon + 1.0), place(2.0, lon)];
    let areas = areas_of([vec![triangle(1.0)], vec![triangle(5.0)], vec![triangle(9.0)]].iter());
    let kind = Some(Kind { dashed: false, rank: 0 });
    let (lines, kinds) = lines_of([(kind, vec![triangle(1.0)]), (kind, vec![triangle(5.0)]), (kind, vec![triangle(9.0)])].iter());
    let tile = Some(Tile::whole(0));
    let made = |tile, ids: &[u64], levels| {
        (mosaic_of(tile, &areas, ids, levels).err(), strokes_of(tile, &lines, &kinds, ids, levels, seen_from).err())
    };
    let same = |why: &str| (Some(why.to_string()), Some(why.to_string()));
    assert_eq!(made(tile, &[7, 3, 9], 2), (None, None));
    assert_eq!(made(tile, &[7, 3, 7], 2), same("two things with the id 7"));
    assert_eq!(made(tile, &[7, 3], 2), same("3 things, and ids for 2"));
    for (tile, levels) in [(tile, 1), (None, 0), (None, 17), (Some(Tile { level: 16, face: 0, x: 0, y: 0 }), 17)] {
        assert_eq!(made(tile, &[7, 3, 9], levels), same("no such number of levels"), "{levels} levels in {tile:?}");
    }
    assert_eq!(tiles_near_areas(&areas, 3, 3).err(), Some("no such number of levels".into()));
    assert_eq!(tiles_near_lines(&lines, 3, 3).err(), Some("no such number of levels".into()));
}

/// Whether the map has a place in one of its areas, in whole numbers.
fn is_held(world: &World, p: Place) -> bool {
    let at = |p: Place| [p.lat(), p.lon()].map(i128::from);
    let [y, x] = at(p);
    let is_north = |a: Place, b: Place| {
        let ([ay, ax], [by, bx]) = (at(a), at(b));
        (ax <= x) != (bx <= x) && ((by - ay) * (x - ax) - (y - ay) * (bx - ax)).signum() == (bx - ax).signum()
    };
    let passed = |ring: &Vec<Place>| (0..ring.len()).filter(|i| is_north(ring[*i], ring[(i + 1) % ring.len()])).count();
    world.iter().any(|area| area.iter().map(passed).sum::<usize>() % 2 == 1)
}

/// Metres in a step of a level where steps are longest, in the middle of a face.
fn step(level: u8) -> f64 {
    2.0 * WGS84_A / (f64::from(STEPS) * f64::from(level).exp2())
}

/// Every outline as straight pieces on the globe, nowhere farther from it than `off` metres.
fn coasts(world: &World, off: f64) -> Vec<[DVec3; 2]> {
    // A piece of so many metres is by its square, 8 times the Earth's radius, beside a curve like the Earth's.
    let long = (8.0 * 6.3e6 * off).sqrt() / 112_000.0;
    let degrees = |p: Place| [p.lat(), p.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE));
    let mut pieces = Vec::new();
    for ring in world.iter().flatten() {
        for i in 0..ring.len() {
            let [a, b] = [ring[i], ring[(i + 1) % ring.len()]].map(degrees);
            let n = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()) / long).ceil();
            let at = |i: f64| position([a[0] + (b[0] - a[0]) * i / n, a[1] + (b[1] - a[1]) * i / n]);
            pieces.extend((0..n as u32).map(|i| [at(f64::from(i)), at(f64::from(i) + 1.0)]));
        }
    }
    pieces
}

/// Metres to the nearest coast.
fn to_coast(coasts: &[[DVec3; 2]], p: DVec3) -> f64 {
    let distance = |[a, b]: &[DVec3; 2]| {
        let (d, q) = (*b - *a, p - *a);
        (q - d * (q.dot(d) / d.length_squared()).clamp(0.0, 1.0)).length_squared()
    };
    coasts.iter().map(distance).fold(f64::INFINITY, f64::min).sqrt()
}

/// What is drawn of areas that lie over each other, side by side and in each other is where the map has any
/// of them. A place that is farther from every coast than 4 steps, and half a step each way, is on the right
/// side of it. And every corner is a place on a coast, but for that half of a step.
#[test]
fn a_place_is_inside_if_and_only_if_an_area_holds_it() {
    let (mut judged, mut corners) = ([0; 2], 0);
    for seed in 0..80 {
        let mut random = Random(2000 + seed);
        let levels = 2 + random.below(if seed % 4 == 3 { 15 } else { 9 }) as u8;
        let world = by_chance(&mut random, levels);
        let mosaic = mosaic_of(None, &areas_of(world.iter()), &ids(world.len()), levels).unwrap();
        for level in (0..levels).filter(|level| level % 4 == seed as u8 % 4 || level + 1 == levels) {
            // In places of the map a millimetre is nothing. (Its steps are 11 mm long.)
            let off = step(level) / 20.0;
            let coasts = coasts(&world, off);
            let most = (4.0 + 0.5f64.sqrt()) * step(level) + off + 0.02;
            for i in 0..80 {
                let at = if i % 4 == 0 || coasts.is_empty() {
                    somewhere(&mut random)
                } else {
                    let there = coasts[random.below(coasts.len())][0];
                    let beside = [0, 1, 2].map(|_| random.between(-12.0, 12.0) * step(level));
                    on_the_map(cube::to_unit(there + DVec3::new(beside[0], beside[1], beside[2])).normalize())
                };
                let place = Place::from_degrees(at[0], at[1]).unwrap();
                let at = position([place.lat(), place.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE)));
                if to_coast(&coasts, at) < most {
                    continue;
                }
                let (piece, there) = mosaic.find(cube::to_unit(at), level);
                let should = is_held(&world, place);
                assert_eq!(mosaic.winding(piece, there) != 0, should, "{place:?} in world {seed}, on level {level} of {levels}");
                judged[usize::from(should)] += 1;
            }
            let pieces = mosaic.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == level);
            let there = pieces.flat_map(|(i, piece)| mosaic.chains(i).flatten().map(|corner| (piece.tile, *corner)));
            for (tile, corner) in there.step_by(3).take(60) {
                let [x, y] = corner.map(|at| f64::from(at) / f64::from(STEPS));
                let far = to_coast(&coasts, tile.at(x, y).mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
                assert!(far < 0.5f64.sqrt() * step(level) + off + 0.02, "{corner:?} in {tile:?} of world {seed} is {far} m from a coast");
                corners += 1;
            }
        }
    }
    assert!(judged[0] > 8000 && judged[1] > 1500 && corners > 4000, "{judged:?} {corners}");
}

/// Parts of an outline stand in a tile as they follow each other, from where it comes to another face on.
/// That is one place for all tiles of all levels. So what follows each other in a tile does so in its
/// quarters, and a file that has them after it can say less.
#[test]
fn parts_of_an_outline_stand_in_the_same_order_on_every_level() {
    let round = std::f64::consts::TAU;
    let mut more = 0;
    // Stars with their middle close to the edge between two faces, or between three. Seen from there the way
    // round one always goes on in the same direction.
    for (middle, first) in [([3.0, 44.0], 0), ([-8.0, -137.0], 17), ([36.0, 43.0], 50), ([-34.0, 134.0], 79)] {
        let corner = |i: usize| {
            let far = if i % 2 == 0 { 8.0 } else { 30.0 };
            let (sin, cos) = ((i + first) as f64 / 80.0 * round).sin_cos();
            [middle[0] + far * sin, middle[1] + far * cos]
        };
        let star = areas_of([vec![ring((0..80).map(corner)).unwrap()]].iter());
        let mosaic = mosaic_of(None, &star, &[0], 5).unwrap();
        // For each tile the directions in which its outlines begin.
        let direction = |tile: Tile, [x, y]: Corner| {
            let [lat, lon] = on_the_map(tile.at(f64::from(x) / f64::from(STEPS), f64::from(y) / f64::from(STEPS)));
            (lat - middle[0]).atan2(lon - middle[1])
        };
        let begins = |i: usize| -> Vec<f64> { mosaic.chains(i).map(|chain| direction(mosaic.pieces()[i].tile, chain[0])).collect() };
        let all: Vec<Vec<f64>> = (0..mosaic.pieces().len()).map(begins).collect();
        let is_one_way = |from: f64| {
            all.iter().all(|begins| {
                let mut to: Vec<f64> = begins.iter().map(|to| (to - from).rem_euclid(round)).collect();
                // What begins there may do so up to a step before it.
                to.iter_mut().take(1).filter(|to| **to > round - 0.01).for_each(|to| *to = 0.0);
                to.is_sorted()
            })
        };
        assert!(all.iter().flatten().any(|begin| is_one_way(*begin)), "the star at {middle:?}");
        more += all.iter().filter(|begins| begins.len() > 3).count();
    }
    assert!(more > 100, "{more} tiles with some parts");
}

/// Edges that two fields have in common, each drawn the way of its own field, are no outlines: in no tile is
/// there anything of them.
#[test]
fn what_fields_have_in_common_is_no_outline() {
    let mut corners = 0;
    for seed in 0..40 {
        let mut random = Random(3000 + seed);
        let levels = 4 + random.below(if seed % 4 == 3 { 13 } else { 7 }) as u8;
        let size = 30.0 * 0.5f64.powf(random.between(0.0, f64::from(levels - 3)));
        let middle = somewhere(&mut random).map(|at| at * 0.8 + 3.0);
        let n = 2 + random.below(5);
        let node = |random: &mut Random, [y, x]: [usize; 2]| {
            let [north, east] = [y, x].map(|at| (at as f64 + random.between(0.0, 0.4)) / n as f64 - 0.5);
            Place::from_degrees(middle[0] + size * north, middle[1] + size * wide(middle[0]).min(3.0) * east).unwrap()
        };
        let nodes: Vec<Vec<Place>> = (0..=n).map(|y| (0..=n).map(|x| node(&mut random, [y, x])).collect()).collect();
        let field = |i: usize| {
            let (x, y) = (i % n, i / n);
            vec![vec![nodes[y][x], nodes[y][x + 1], nodes[y + 1][x + 1], nodes[y + 1][x]]]
        };
        let mut world: World = (0..n * n).map(field).collect();
        world.iter_mut().filter(|_| random.below(2) == 0).for_each(|field| field[0].reverse());
        // Round all of them.
        let sides = [(0..n).map(|x| nodes[0][x]).collect::<Vec<_>>(), (0..n).map(|y| nodes[y][n]).collect()];
        let back = [(0..n).map(|x| nodes[n][n - x]).collect::<Vec<_>>(), (0..n).map(|y| nodes[n - y][0]).collect()];
        let around = vec![vec![sides.concat().into_iter().chain(back.concat()).collect::<Vec<_>>()]];
        let mosaic =
            mosaic_of(None, &areas_of(world.iter()), &ids(world.len()), levels).unwrap_or_else(|why| panic!("world {seed}: {why}"));
        for level in 0..levels {
            let off = step(level) / 20.0;
            let coasts = coasts(&around, off);
            let pieces = mosaic.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == level);
            for (tile, corner) in pieces.flat_map(|(i, piece)| mosaic.chains(i).flatten().map(|corner| (piece.tile, *corner))) {
                let [x, y] = corner.map(|at| f64::from(at) / f64::from(STEPS));
                let far = to_coast(&coasts, tile.at(x, y).mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
                assert!(
                    far < 0.5f64.sqrt() * step(level) + off + 0.02,
                    "{corner:?} in {tile:?} of world {seed} is {far} m from the outer edge"
                );
                corners += 1;
            }
        }
    }
    assert!(corners > 3000, "{corners}");
}

/// A wall a few centimetres wide goes round next to nothing, however long it is, and nobody misses it. On a
/// level on which all of it is in one tile it is not drawn: whoever makes that tile sees all of it. A tile that
/// it goes through has both of its sides, there and back, for who makes that one does not know how narrow it is
/// elsewhere.
#[test]
fn what_is_narrow_is_drawn_only_if_it_goes_from_tile_to_tile() {
    let mut random = Random(8);
    let mut met = [0; 2];
    for i in 0..60 {
        let level = 2 + i % 4;
        let within = Tile { level, face: i / 4 % 6, x: random.below(1 << level) as u32, y: random.below(1 << level) as u32 };
        let [a, b] = [0, 1].map(|_| on_the_map(within.at(random.between(0.1, 0.9), random.between(0.1, 0.9))));
        let [north, east] = [b[0] - a[0], b[1] - a[1]];
        let aside = 5e-7 / north.hypot(east);
        let on = |t: f64, far: f64| [a[0] + t * north + far * east, a[1] + t * east - far * north];
        let world: World = vec![vec![ring_of(vec![a, b, on(0.5, aside)])]];
        let levels = level + 4;
        let whole = drawn(&mosaic_of(None, &areas_of(world.iter()), &ids(1), levels).unwrap());
        for level in 0..levels {
            // The tiles in which it is, one after the other, each with where along the wall that is.
            let mut passed: Vec<(Tile, [f64; 2])> = Vec::new();
            for t in (0..=4000).map(|k| f64::from(k) / 4000.0) {
                let s = cube::to_unit(position(on(t, 0.0)));
                let face = cube::face_of(s);
                let q = cube::to_face(face, s);
                let [x, y] = [q.x / q.z, q.y / q.z].map(|at| ((at + 1.0) / 2.0 * f64::from(1 << level)) as u32);
                match passed.last_mut().filter(|(tile, _)| *tile == Tile { level, face, x, y }) {
                    Some((_, [_, to])) => *to = t,
                    None => passed.push((Tile { level, face, x, y }, [t; 2])),
                }
            }
            if passed.len() == 1 {
                let there = whole.iter().filter(|(tile, ((_, chains), _))| tile.level == level && !chains.is_empty()).count();
                assert_eq!(there, 0, "{world:?} on level {level}");
                met[0] += 1;
            }
            // (Close to its ends its sides are one, for they are less than a unit apart.)
            for (tile, _) in passed.iter().filter(|(_, [from, to])| *from > 0.25 && *to < 0.75 && to - from > 0.01) {
                assert!(whole[tile].0.1.len() > 1, "{world:?} in {tile:?}");
                met[1] += 1;
            }
        }
        hold_areas(&whole, &world, &ids(1), [level, levels], usize::MAX, &mut random);
    }
    assert!(met.iter().all(|met| *met > 50), "{met:?}");
}

/// Islands that are too small to be drawn, on the corners of tiles of six levels, all over the Earth: also at
/// the corners of the cube, on its edges, at the poles and where maps end. No tile is land because of them,
/// nor is one sea because of a lake there. What a tile is is told at its corner.
#[test]
fn what_is_too_small_to_be_drawn_on_the_corner_of_a_tile_does_not_tell_what_that_is() {
    let mut random = Random(6);
    let mut corners: Vec<Degrees> = Vec::new();
    for level in 0..6u8 {
        for face in 0..6 {
            for i in 0..9 {
                let mut at = || random.below((1 << level) + 1) as f64;
                // Those of the face itself, and any others.
                let [x, y] = if level == 0 { [f64::from(i % 3) / 2.0, f64::from(i / 3) / 2.0] } else { [at(), at()] };
                let across = if level == 0 { 1.0 } else { f64::from(1 << level) };
                corners.push(on_the_map(Tile::whole(face).at(x / across, y / across)));
            }
        }
    }
    corners.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    corners.dedup_by(|a, b| (a[0] - b[0]).abs() < 0.01 && ((a[1] - b[1]).abs() < 0.01 || a[0].abs() > 89.0));
    // 220 m wide, where a step of the fifth level is 195 m in the middle of a face, and 65 m at its corner.
    let around = |[lat, lon]: &Degrees| {
        let d = 0.001;
        let [south, north] = [lat - 0.7 * d, lat + 1.3 * d];
        let [west, east] = if lat.abs() > 89.0 { [-180.0, 180.0] } else { [lon - 1.3 * d * wide(*lat), lon + 0.7 * d * wide(*lat)] };
        let ring = vec![[south, west], [south, east], [north, east], [north, west]];
        if lat.abs() > 89.0 { vec![vec![ring_of(ring)]] } else { round_the_earth(&[ring]) }
    };
    let islands: World = corners.iter().flat_map(around).collect();
    let map = ring_of(vec![[-90.0, -180.0], [-90.0, 180.0], [90.0, 180.0], [90.0, -180.0]]);
    let land: World = vec![std::iter::once(map).chain(islands.iter().flatten().cloned()).collect()];
    for (world, cover) in [(islands, Cover::None), (land, Cover::All)] {
        let levels = 9;
        let whole = drawn(&mosaic_of(None, &areas_of(world.iter()), &ids(world.len()), levels).unwrap());
        for (tile, ((there, _), has_quarters)) in whole.iter().filter(|(tile, _)| tile.level < 5) {
            assert!(*there == cover && (tile.level > 0 || *has_quarters), "{there:?} in {tile:?}, where it is {cover:?}");
        }
        assert!(whole.values().filter(|((_, chains), _)| !chains.is_empty()).count() > corners.len());
        if cover == Cover::None {
            for level in [1, 3] {
                hold_areas(&whole, &world, &ids(world.len()), [level, levels], usize::MAX, &mut random);
            }
        }
    }
}

fn ring_of(corners: Vec<Degrees>) -> Vec<Place> {
    ring(corners.into_iter()).unwrap()
}

/// Two lines of one kind that end in one place are one, unless a third one ends there. If that place is on
/// the border of a tile, all of the third one may be in another tile, or on another face.
#[test]
fn a_line_that_ends_on_the_border_of_a_tile_parts_two_that_end_there() {
    let kind = Some(Kind { dashed: false, rank: 0 });
    // On the equator and on the meridians of 0 and 90 degrees tiles meet, on that of 45 two faces, and at 45
    // degrees and some more on both sides of the equator three of them.
    let corner = on_the_map(DVec3::new(1.0, 1.0, 1.0).normalize());
    for (middle, level) in [([0.0, 10.0], 2), ([0.0, 0.0], 1), ([20.0, 90.0], 3), ([-7.0, 45.0], 0), ([0.0, -45.0], 2), (corner, 0)] {
        let place = |[north, east]: Degrees| Place::from_degrees(middle[0] + north, middle[1] + east).unwrap();
        // Up, to the right and down.
        let ways = [[1.0, 0.3], [0.4, 1.0], [-1.0, -0.8]];
        for turn in 0..4 {
            let end = |[north, east]: Degrees| [[north, east], [east, -north], [-north, -east], [-east, north]][turn];
            let line = |i: usize| {
                let course = vec![place([0.0, 0.0]), place(end(ways[i]))];
                (kind, vec![if i == 1 { course } else { course.into_iter().rev().collect() }])
            };
            for (n, strokes) in [(3, 3), (2, 1)] {
                let lines: LinesByChance = (0..n).map(line).collect();
                let (all, kinds) = lines_of(lines.iter());
                let ids = ids(lines.len());
                let whole = drawn_strokes(&strokes_of(None, &all, &kinds, &ids, 9, seen_from).unwrap());
                // On the first level: each of the faces that something is on has all of it that is there.
                let first: usize = whole.iter().filter(|(tile, _)| tile.level == 0).map(|(_, (strokes, _))| strokes.len()).sum();
                assert!(first >= strokes && (first == strokes || middle[1].abs() == 45.0), "{first} strokes at {middle:?}");
                let met = hold_lines(&whole, &lines, &ids, [level, 9], usize::MAX, &mut Random(0));
                assert!(met[1] > 3, "{met:?} at {middle:?}");
            }
        }
    }
}

/// What is away from all coasts is asked of the map, at one place for each face. That may not be on a coast,
/// also if there is one at each of the first nine places that are tried, nor so close to one that nobody can
/// say on which side it is: on a face a coast is some millimetres beside where the map has it.
#[test]
fn the_map_is_asked_where_no_coast_is_near() {
    let mut random = Random(7);
    let step = |random: &mut Random| random.between(-3.0, 3.0).round();
    for face in 0..6 {
        let tried = |i: u32| {
            let [x, y] = [(0.37, 0.754_877_666_246_692_8), (0.61, 0.569_840_290_998_053_3)]
                .map(|(first, next): (f64, f64)| (first + f64::from(i) * next).fract());
            let [lat, lon] = on_the_map(Tile::whole(face).at(x, y));
            Place::from_degrees(lat, lon).unwrap()
        };
        let beside = |p: Place, [north, east]: Degrees| Place::new(p.lat() + north as i32, p.lon() + east as i32).unwrap();
        let is_inside = |mosaic: &Mosaic, p: Place| {
            let at = position([p.lat(), p.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE)));
            let (piece, there) = mosaic.find(cube::to_unit(at), 2);
            mosaic.winding(piece, there) != 0
        };
        // Islands of some hundred metres, each with a corner at one of these places.
        let islands: World = (0..9).map(tried).map(|p| vec![vec![p, beside(p, [2e4, 3e4]), beside(p, [5e4, -1e4])]]).collect();
        let sea = mosaic_of(None, &areas_of(islands.iter()), &ids(9), 3).unwrap();
        assert!(!is_inside(&sea, beside(tried(0), [2e7, 2e7])) && !is_inside(&sea, tried(20)));
        // Coasts that pass the first of them closer than anybody can say, and land on one side.
        for i in 0..40 {
            let (p, turn) = (tried(0), f64::from(i) * 0.61 + random.between(0.0, 0.1));
            let wide = wide(f64::from(p.lat()) / f64::from(Place::DEGREE));
            let along = |far: f64, turn: f64| {
                [far * turn.sin(), far * wide * turn.cos()].map(|degrees| (degrees * f64::from(Place::DEGREE)).round())
            };
            let [ahead, aside] = [along(random.between(3.0, 9.0), turn), along(7.0, turn + 1.5)];
            let by = [step(&mut random), step(&mut random)];
            let coast = [beside(p, ahead.map(|at| -at)), beside(p, [ahead[0] + by[0], ahead[1] + by[1]]), beside(p, aside)];
            let land = mosaic_of(None, &areas_of([vec![coast.to_vec()]].iter()), &[1], 3).unwrap();
            let half = aside.map(|at| (at / 2.0).round());
            assert!(
                is_inside(&land, beside(p, half)) && !is_inside(&land, beside(p, half.map(|at| -at))),
                "{coast:?}, {by:?} beside {p:?}"
            );
        }
    }
}

/// As many strips from the south to the north as from the west to the east, each across all of the others: more than
/// a million places where two outlines cross, but no more than some thirty thousand in a cell. What can be asked for
/// is limited for all cells together.
#[test]
fn what_is_worked_on_in_parts_has_one_limit() {
    let made = |strips: i32| {
        let strip = |i: i32| {
            let ([a, b], [low, high]) = ([0.0, 0.01].map(|wide| f64::from(i / 2) * 0.02 + wide - 5.003), [-5.1, 5.3]);
            let corners = if i % 2 == 0 { [[low, a], [low, b], [high, b], [high, a]] } else { [[a, low], [a, high], [b, high], [b, low]] };
            vec![corners.map(|[lat, lon]| Place::from_degrees(lat, lon).unwrap()).to_vec()]
        };
        let world: World = (0..2 * strips).map(strip).collect();
        mosaic_of(None, &areas_of(world.iter()), &ids(world.len()), 7).map(|mosaic| mosaic.size().corners)
    };
    assert_eq!(made(510).unwrap_err(), "outlines that cross each other more than 1000000 times");
    assert!(made(100).unwrap() > 40_000);
}

/// The same file comes out on every machine, to the last bit: whoever makes a part of the Earth may have
/// another one than who makes the part beside it. (If the rule by which tiles are made is changed on purpose
/// these two numbers change with it, and so do all files that ship.)
#[test]
fn every_machine_makes_the_same_file() {
    let file = atlas_gate::unzip(LAND, "ne_110m_land.shp", 1 << 20).unwrap();
    let land = atlas_gate::shapefile_areas(&file).unwrap();
    let coasts: LinesByChance =
        land.rings().map(|ring| (Some(Kind { dashed: false, rank: 0 }), vec![[ring, &ring[..1]].concat()])).collect();
    let (lines, kinds) = lines_of(coasts.iter());
    let areas = write(&mosaic_of(None, &land, &ids(land.len()), 7).unwrap());
    let lines = write_strokes(&strokes_of(None, &lines, &kinds, &ids(coasts.len()), 7, seen_from).unwrap());
    // All bytes in one number (FNV-1a).
    let number =
        |file: &[u8]| file.iter().fold(0xcbf2_9ce4_8422_2325u64, |all, byte| (all ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3));
    assert_eq!(
        [number(&areas), number(&lines)],
        [0xb73f_13b5_f1bf_36a0, 0xd85f_4cd9_3fa7_beb4],
        "{:#x} {:#x}",
        number(&areas),
        number(&lines)
    );
}

/// Nor has anybody to believe that what ships was made of what it is said to be: whoever makes it once more
/// gets the same file. (Dashes begin where a line does, at one of its ends or the other.)
#[test]
fn every_machine_makes_the_same_earth() {
    let file = atlas_gate::unzip(LAND, "ne_110m_land.shp", 1 << 20).unwrap();
    let land = atlas_gate::shapefile_areas(&file).unwrap();
    // Every third coast is dashed. Each comes in two pieces, and every second one has a gap.
    let halves = land.rings().enumerate().flat_map(|(i, ring)| {
        let kind = Some(Kind { dashed: i % 3 == 0, rank: (i % 20) as u8 });
        [ring[..=ring.len() / 2].to_vec(), [&ring[ring.len() / 2..], &ring[..1 - i % 2]].concat()].map(|half| (kind, vec![half]))
    });
    let halves: LinesByChance = halves.collect();
    let (lines, kinds) = lines_of(halves.iter());
    let areas = write(&atlas_assembler::mosaic(&atlas_assembler::union(&[land]).unwrap(), 7).unwrap());
    let lines = write_strokes(&atlas_assembler::strokes(&lines, &kinds, 7).unwrap());
    // As above.
    let number =
        |file: &[u8]| file.iter().fold(0xcbf2_9ce4_8422_2325u64, |all, byte| (all ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3));
    assert_eq!(
        [number(&areas), number(&lines)],
        [0xd00b_bd8f_bff6_5fee, 0x450b_344f_5bc8_fd74],
        "{:#x} {:#x}",
        number(&areas),
        number(&lines)
    );
}
