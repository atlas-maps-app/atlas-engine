//! Areas in tiles against the same areas on the map. What is inside is decided here in
//! latitude and longitude, by the number of outlines between a place and the north pole.
//! Nothing of that knows about cubes, tiles or rounding.
#![forbid(unsafe_code)]

use atlas_assembler::{mosaic, union, write};
use atlas_gate::{Refused, Why};
use atlas_geo::cube::{self, FACES};
use atlas_geo::mosaic::{Cover, Mosaic, STEPS};
use atlas_geo::{Areas, Geodetic, Place, WGS84_A, WGS84_B, ecef_to_geodetic, geodetic_to_ecef};
use atlas_math::DVec3;
use std::collections::HashMap;

/// Natural Earth's land for maps at 1:110 million, public domain. Where it comes from:
/// docs/parts/assembler.md.
const LAND: &[u8] = include_bytes!("data/ne_110m_land.zip");

fn land() -> Areas {
    let file = atlas_gate::unzip(LAND, "ne_110m_land.shp", 1 << 20).unwrap();
    atlas_gate::shapefile_areas(&file).unwrap()
}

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

fn degrees(p: Place) -> Degrees {
    [p.lat(), p.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE))
}

fn edges(ring: &[Place]) -> impl Iterator<Item = [Degrees; 2]> {
    (0..ring.len()).map(|i| [degrees(ring[i]), degrees(ring[(i + 1) % ring.len()])])
}

/// Whether the map has the place in one of its areas.
fn on_map(areas: &Areas, [lat, lon]: Degrees) -> bool {
    let north_of = |[a, b]: [Degrees; 2]| (a[1] <= lon) != (b[1] <= lon) && a[0] + (lon - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) > lat;
    (0..areas.len()).any(|i| areas.rings_of(i).flat_map(edges).filter(|edge| north_of(*edge)).count() % 2 == 1)
}

fn position([lat, lon]: Degrees) -> DVec3 {
    geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))
}

/// Where a place on the unit sphere is on the map.
fn on_the_map(unit: DVec3) -> Degrees {
    let place = ecef_to_geodetic(unit.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
    [place.lat.to_degrees(), place.lon.to_degrees()]
}

/// Every outline as places a tenth of a degree apart at most, the ends of the map left out,
/// where land goes on.
fn coast(areas: &Areas) -> Vec<[DVec3; 2]> {
    let mut parts = Vec::new();
    for [a, b] in areas.rings().flat_map(edges) {
        if (a[1].abs() == 180.0 && a[1] == b[1]) || (a[0].abs() == 90.0 && a[0] == b[0]) {
            continue;
        }
        let n = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()) * 10.0).ceil().max(1.0);
        let at = |i: f64| position([a[0] + (b[0] - a[0]) * i / n, a[1] + (b[1] - a[1]) * i / n]);
        parts.extend((0..n as u32).map(|i| [at(f64::from(i)), at(f64::from(i) + 1.0)]));
    }
    parts
}

/// Metres to the nearest coast.
fn to_coast(coast: &[[DVec3; 2]], p: DVec3) -> f64 {
    let distance = |[a, b]: &[DVec3; 2]| {
        let (d, q) = (*b - *a, p - *a);
        let t = if d.length_squared() > 0.0 { (q.dot(d) / d.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
        (q - d * t).length_squared()
    };
    coast.iter().map(distance).fold(f64::INFINITY, f64::min).sqrt()
}

/// Metres in a step of a level where steps are longest, in the middle of a face.
fn step(level: u8) -> f64 {
    2.0 * WGS84_A / (f64::from(STEPS) * f64::from(level).exp2())
}

fn in_tiles(mosaic: &Mosaic, level: u8, place: Degrees) -> bool {
    let (piece, at) = mosaic.find(cube::to_unit(position(place)), level);
    mosaic.winding(piece, at) != 0
}

/// Holds a mosaic against the map: every place that is farther from a coast than outlines
/// may be simplified and rounded is on the right side of it. Half of the places are close
/// to a coast. Says how many places were judged.
fn check_places(areas: &Areas, mosaic: &Mosaic, level: u8, random: &mut Random, n: usize) -> usize {
    let coast = coast(areas);
    // Four steps, and half a step each way.
    let most = (4.0 + 0.5f64.sqrt()) * step(level) + 1.5;
    let mut judged = 0;
    for i in 0..n {
        let place = if i % 2 == 0 {
            [random.between(-1.0, 1.0).asin().to_degrees(), random.between(-180.0, 180.0)]
        } else {
            let near = ecef_to_geodetic(coast[random.below(coast.len())][0]);
            let [north, east] = [0, 1].map(|_| random.between(-15.0, 15.0) * step(level) / 111_000.0);
            let lon = near.lon.to_degrees() + east / near.lat.cos().max(0.01);
            [(near.lat.to_degrees() + north).clamp(-90.0, 90.0), (lon + 180.0).rem_euclid(360.0) - 180.0]
        };
        let (map, tiles) = (on_map(areas, place), in_tiles(mosaic, level, place));
        let far = map != tiles || i % 2 == 1;
        let off = if far { to_coast(&coast, position(place)) } else { f64::INFINITY };
        assert!(
            map == tiles || off < most,
            "{place:?} at level {level} is {off:.0} m from a coast, on the wrong side of it: land on the map is {map}"
        );
        judged += usize::from(off >= most);
    }
    judged
}

/// All outlines of a level, over all tiles and faces, are closed: where one ends at the
/// border of its tile, one goes on in the next. A place on the border between two faces has
/// the same three whole numbers on both.
fn check_borders(mosaic: &Mosaic) {
    let mut ends: HashMap<(u8, [i64; 3]), i32> = HashMap::new();
    let mut met = 0;
    for (i, piece) in mosaic.pieces().iter().enumerate() {
        let tile = piece.tile;
        // In half steps, which are whole in the middle of the coarsest face too.
        let half = i64::from(STEPS) << tile.level;
        for chain in mosaic.chains(i) {
            if chain.first() == chain.last() {
                continue;
            }
            for (corner, turn) in [(chain[0], 1), (chain[chain.len() - 1], -1)] {
                let [x, y] = [0, 1].map(|axis| 2 * (i64::from([tile.x, tile.y][axis]) * i64::from(STEPS) + i64::from(corner[axis])) - half);
                let p = cube::from_face(tile.face, DVec3::new(x as f64, y as f64, half as f64));
                *ends.entry((tile.level, [p.x as i64, p.y as i64, p.z as i64])).or_default() += turn;
                met += 1;
            }
        }
    }
    let open: Vec<_> = ends.iter().filter(|end| *end.1 != 0).collect();
    assert!(open.is_empty(), "{} of {met} ends have no other side: {:?}", open.len(), &open[..open.len().min(5)]);
}

/// Every tile with an outline has finer ones, down to the last level.
fn check_quarters(mosaic: &Mosaic) {
    for (i, piece) in mosaic.pieces().iter().enumerate() {
        let Some(first) = piece.quarters() else {
            assert!(piece.tile.level + 1 == mosaic.levels() || mosaic.chains(i).len() == 0, "an outline that never gets finer");
            continue;
        };
        for k in 0..4 {
            assert_eq!(mosaic.pieces()[first + k].tile, piece.tile.quarter(k as u32));
        }
    }
}

#[test]
fn land_in_tiles_is_the_land_on_the_map() {
    let areas = land();
    let mosaic = mosaic(&areas, 6).unwrap();
    check_borders(&mosaic);
    check_quarters(&mosaic);
    let mut random = Random(1);
    let mut judged = [0; 6];
    for level in 0..6 {
        judged[level as usize] = check_places(&areas, &mosaic, level, &mut random, 4000);
    }
    // Most places are far enough from a coast to say something.
    assert!(judged.iter().all(|n| *n > 3000), "{judged:?}");
    // Places everybody knows.
    let city = |name: &str, lat, lon, land| {
        for level in 0..6 {
            assert_eq!(in_tiles(&mosaic, level, [lat, lon]), land, "{name} at level {level}");
        }
    };
    city("Madrid", 40.4, -3.7, true);
    city("Ulaanbaatar", 47.9, 106.9, true);
    city("Brasilia", -15.8, -47.9, true);
    city("the south pole", -90.0, 0.0, true);
    city("Chukotka, on the 180th meridian", 68.0, 180.0, true);
    city("Chukotka, on the 180th meridian", 68.0, -180.0, true);
    city("the north pole", 90.0, 0.0, false);
    city("the middle of the Atlantic", 30.0, -45.0, false);
    city("the equator at 0 degrees", 0.0, 0.0, false);
    city("the Pacific at the 180th meridian", 0.0, 180.0, false);
}

/// Rings around one of the other, each a star: any number of corners, any shape.
fn star(random: &mut Random, middle: Degrees, size: f64, corners: usize) -> Vec<Place> {
    let turn = random.between(0.0, 1.0);
    let mut ring: Vec<Place> = (0..corners)
        .map(|i| {
            let (s, c) = ((i as f64 / corners as f64 + turn) * std::f64::consts::TAU).sin_cos();
            let r = size * random.between(0.5, 1.0);
            Place::from_degrees((middle[0] + r * s).clamp(-90.0, 90.0), (middle[1] + r * c).clamp(-180.0, 180.0)).unwrap()
        })
        .collect();
    ring.dedup();
    if ring.len() > 1 && ring[0] == ring[ring.len() - 1] {
        ring.pop();
    }
    if random.bits() % 2 == 0 {
        ring.reverse();
    }
    ring
}

fn areas_of(all: &[Vec<Vec<Place>>]) -> Areas {
    let rings = || all.iter().flatten();
    let ends = rings()
        .scan(0, |end, ring| {
            *end += ring.len() as u32;
            Some(*end)
        })
        .collect();
    let area_ends = all
        .iter()
        .scan(0, |end, area| {
            *end += area.len() as u32;
            Some(*end)
        })
        .collect();
    Areas::new(rings().flatten().copied().collect(), ends, area_ends).unwrap()
}

#[test]
fn any_shape_anywhere_is_the_same_in_tiles() {
    let mut random = Random(2);
    // Where tiles, faces and maps end: the corner of a cube, its edges, the poles, the
    // equator and the meridians, and anywhere.
    let corner = 35.264;
    let middles = [
        [corner, 45.0],
        [-corner, -135.0],
        [0.0, 45.0],
        [44.0, 90.0],
        [0.0, 0.0],
        [10.0, -170.0],
        [-80.0, 100.0],
        [80.0, -20.0],
        [0.0, 170.0],
        [-45.0, -90.0],
    ];
    for round in 0..60 {
        let anywhere = [random.between(-80.0, 80.0), random.between(-170.0, 170.0)];
        let middle = *middles.get(round % 15).unwrap_or(&anywhere);
        let size = 10f64.powf(random.between(-1.5, 1.6)).min(90.0 - f64::abs(middle[0])).min(180.0 - f64::abs(middle[1]));
        let corners = 3 + random.below(60);
        // Land, a lake in it, an island in the lake.
        let rings: Vec<Vec<Place>> =
            [1.0, 0.45, 0.2][..1 + round % 3].iter().map(|part| star(&mut random, middle, size * part, corners)).collect();
        let areas = areas_of(&[rings]);
        let levels = 4 + (round % 7) as u8;
        let mosaic = mosaic(&areas, levels).unwrap_or_else(|why| panic!("round {round}: {why}"));
        check_borders(&mosaic);
        check_quarters(&mosaic);
        for level in 0..levels {
            check_places(&areas, &mosaic, level, &mut random, 100);
        }
    }
}

#[test]
fn outlines_along_the_borders_of_tiles_do_no_harm() {
    // The equator and the meridians 0, 45, 90 and 180 are borders of tiles and faces.
    let p = |lat: f64, lon: f64| Place::from_degrees(lat, lon).unwrap();
    let mut random = Random(3);
    let shapes: [&[(f64, f64)]; 9] = [
        &[(0.0, 0.0), (0.0, 20.0), (20.0, 20.0), (20.0, 0.0)],
        &[(-20.0, 0.0), (-20.0, 20.0), (0.0, 20.0), (0.0, 0.0)],
        &[(-20.0, -20.0), (-20.0, 0.0), (0.0, 0.0), (0.0, -20.0)],
        &[(0.0, -20.0), (0.0, 0.0), (20.0, 0.0), (20.0, -20.0)],
        &[(0.0, 45.0), (0.0, 90.0), (30.0, 90.0), (30.0, 45.0)],
        &[(-30.0, 25.0), (-30.0, 45.0), (30.0, 45.0), (30.0, 25.0)],
        // A map's end, with nothing behind it.
        &[(-10.0, 160.0), (-10.0, 180.0), (10.0, 180.0), (10.0, 160.0)],
        &[(0.0, -180.0), (0.0, -90.0), (60.0, -90.0), (60.0, -180.0)],
        // Along the equator, into the tile above it and back, and on.
        &[(0.0, 5.0), (0.0, 10.0), (5.0, 11.0), (0.0, 12.0), (0.0, 30.0), (-15.0, 30.0), (-15.0, 5.0)],
    ];
    for shape in shapes {
        for turned in [false, true] {
            let mut ring: Vec<Place> = shape.iter().map(|(lat, lon)| p(*lat, *lon)).collect();
            if turned {
                ring.reverse();
            }
            let areas = areas_of(&[vec![ring]]);
            let mosaic = mosaic(&areas, 6).unwrap_or_else(|why| panic!("{shape:?}: {why}"));
            check_borders(&mosaic);
            for level in 0..6 {
                check_places(&areas, &mosaic, level, &mut random, 400);
            }
        }
    }
}

/// The meridians of 0, 90 and 180 degrees go through the middles of faces, where on all levels but
/// the first the tiles have a border. An area with a side on one of them is made into tiles wherever
/// that side begins and ends. (The sine of 180 degrees is no nought for a computer. So a third of
/// those that are up to 3000 km high were refused, if they were east of 180 degrees: a piece of
/// their coast was in one tile on one level, and in the one beside it on the next.)
#[test]
fn a_coast_along_a_meridian_is_in_the_same_tiles_on_every_level() {
    let mut random = Random(4);
    let mut judged = 0;
    for (meridian, away) in [(-180.0, 1.0), (180.0, -1.0), (-90.0, 1.0), (-90.0, -1.0), (90.0, 1.0), (90.0, -1.0), (0.0, 1.0), (0.0, -1.0)]
    {
        for round in 0..40 {
            let south = random.between(-80.0, 75.0);
            let north = (south + 10f64.powf(random.between(-0.5, 1.4))).min(85.0);
            let beside = meridian + away * random.between(0.5, 20.0);
            let ring = [[south, meridian], [south, beside], [north, beside], [north, meridian]];
            let areas = areas_of(&[vec![ring.map(|[lat, lon]| Place::from_degrees(lat, lon).unwrap()).to_vec()]]);
            let mosaic = mosaic(&areas, 7).unwrap_or_else(|why| panic!("{ring:?}: {why}"));
            check_borders(&mosaic);
            check_quarters(&mosaic);
            if round < 4 {
                judged += (0..7).map(|level| check_places(&areas, &mosaic, level, &mut random, 200)).sum::<usize>();
            }
        }
    }
    assert!(judged > 30_000, "{judged}");
}

#[test]
fn an_island_is_shown_as_soon_as_it_can_be_seen_and_keeps_its_size() {
    // An ellipse, three kilometres across and half as wide, in the middle of a face and at
    // its corner, where a step is as long as in the middle one way and shorter the other. And
    // a narrow bow: on the 8th level it is 70 steps long, 5 from there to its northern side
    // and 3.5 to its southern one. Simplified by 4 steps it would be a triangle a third as
    // large.
    let (ellipse, bow) = ((0.0068, 0.0135, 1.0), (0.00055, 0.00385, 0.7));
    for (middle, shorter, (north, east, south)) in [([1.0, 1.0], 1.0, ellipse), ([35.0, 45.2], 5.2, ellipse), ([1.0, 1.0], 1.0, bow)] {
        let across = f64::to_radians(middle[0]).cos();
        let ring: Vec<Place> = (0..60)
            .map(|i| (f64::from(i) / 60.0 * std::f64::consts::TAU).sin_cos())
            .map(|(s, c)| (if s < 0.0 { south * s } else { s }, c))
            .map(|(s, c)| Place::from_degrees(middle[0] + north * s, middle[1] + east * c / across).unwrap())
            .collect();
        let mosaic = mosaic(&areas_of(&[vec![ring]]), 12).unwrap();
        let round = std::f64::consts::PI * (1.0 + south) / 2.0;
        let square_metres = round * north * 110_600.0 * east * 111_300.0;
        for level in 0..12 {
            // It has a tile at every level, shown or not: from there on it gets finer.
            assert!(level == 11 || mosaic.pieces().iter().any(|piece| piece.tile.level == level && piece.quarters().is_some()));
            // Places in a box around it that is twice as large.
            let n = 160;
            let shown = (0..n * n)
                .map(|k| [k % n, k / n].map(|k| (f64::from(k) + 0.5) / f64::from(n) * 4.0 - 2.0))
                .filter(|[x, y]| in_tiles(&mosaic, level, [middle[0] + north * y, middle[1] + east * x / across]))
                .count();
            let part = shown as f64 / (f64::from(n * n) * round / 16.0);
            // Smaller than 19 square steps it is left out.
            let steps = square_metres / (step(level) * step(level)) * shorter;
            if steps < 17.0 {
                assert_eq!(shown, 0, "level {level}: {steps:.1} square steps");
            } else if steps > 22.0 {
                let most = if steps > 1.0e5 {
                    0.03
                } else if steps > 3000.0 {
                    0.2
                } else {
                    0.5
                };
                assert!((part - 1.0).abs() < most, "level {level}: {steps:.0} square steps, {part:.3} of the island");
            }
        }
    }
}

/// What a tile without any outline to draw is, sea or land, is asked at places in it. One of them
/// may be on an island that is too small to be drawn, or in such a lake.
#[test]
fn a_tile_is_not_what_is_too_small_to_be_drawn_in_it() {
    let p = |lat: f64, lon: f64| Place::from_degrees(lat, lon).unwrap();
    let around = |[lat, lon]: Degrees, d: f64| vec![p(lat - d, lon - d), p(lat - d, lon + d), p(lat + d, lon + d), p(lat + d, lon - d)];
    let tile = cube::Tile { level: 2, face: 0, x: 1, y: 2 };
    for at in [[0.37, 0.61], [0.83, 0.19], [0.5, 0.5]] {
        let middle = on_the_map(tile.at(at[0], at[1]));
        // 200 m, where a step is 780 m. And as a lake in land that fills the tile.
        let island = areas_of(&[vec![around(middle, 0.001)]]);
        let lake = areas_of(&[vec![around(middle, 40.0), around(middle, 0.001)]]);
        for (areas, cover) in [(island, Cover::None), (lake, Cover::All)] {
            let mosaic = mosaic(&areas, 8).unwrap();
            let piece = mosaic.pieces().iter().find(|piece| piece.tile == tile).unwrap();
            assert_eq!(piece.cover, cover, "{at:?}");
            // It is there where it can be seen.
            assert!(piece.quarters().is_some() && in_tiles(&mosaic, 7, middle) == (cover == Cover::None), "{at:?}");
        }
    }
}

/// A coast that goes to and fro, farther each time. Parted where it is farthest from what it becomes
/// it lost one corner each time, and 20,000 took 9 s instead of a tenth.
#[test]
fn a_coast_that_loses_its_corners_one_by_one_takes_no_longer() {
    let place = |north: i32, east: i32| Place::new(north, east).unwrap();
    let n = 20_000;
    // The least of three: a machine that has much else to do may let this one wait.
    let time = |far: &dyn Fn(i32) -> i32| {
        let coast = (0..n).map(|k| place(100 * k, far(k) * (500 + k % 2 * 500))).chain([place(100 * n, -10), place(0, -10)]);
        let areas = areas_of(&[vec![coast.collect()]]);
        let once = || {
            let begin = std::time::Instant::now();
            let mosaic = mosaic(&areas, 7).unwrap();
            (begin.elapsed().as_secs_f64(), mosaic)
        };
        let (time, mosaic) = (0..3).map(|_| once()).reduce(|a, b| (a.0.min(b.0), a.1)).unwrap();
        (time, areas, mosaic)
    };
    // As far, but in any order.
    let (mixed, ..) = time(&|k| k * 7919 % n);
    let (one_by_one, areas, mosaic) = time(&|k| k);
    assert!(one_by_one < 10.0 * mixed + 1.0, "{one_by_one:.2} s, and {mixed:.2} s in any order");
    check_borders(&mosaic);
    let mut random = Random(23);
    for level in 0..7 {
        assert!(check_places(&areas, &mosaic, level, &mut random, 200) > 90);
    }
}

/// Islands that are too small to be drawn on every place that a tile is asked at first: it was
/// land then if there were more of them than places without one.
#[test]
fn many_small_islands_make_no_land() {
    let p = |[lat, lon]: Degrees| Place::from_degrees(lat, lon).unwrap();
    let around = |[lat, lon]: Degrees, d: f64| [[-d, -d], [-d, d], [d, d], [d, -d]].map(|[y, x]| p([lat + y, lon + x])).to_vec();
    // The nine places of before, and the first nine of now.
    let mut places =
        vec![[0.37, 0.61], [0.83, 0.19], [0.11, 0.29], [0.59, 0.89], [0.73, 0.47], [0.23, 0.79], [0.47, 0.13], [0.91, 0.67], [0.07, 0.93]];
    places.extend((1..9).map(|i| [0.37 + f64::from(i) * 0.754_877_666_2, 0.61 + f64::from(i) * 0.569_840_291].map(f64::fract)));
    let tile = cube::Tile { level: 2, face: 0, x: 1, y: 2 };
    let middles: Vec<Degrees> = places.iter().map(|[x, y]| on_the_map(tile.at(*x, *y))).collect();
    let islands: Vec<Vec<Place>> = middles.iter().map(|middle| around(*middle, 0.005)).collect();
    let sea = areas_of(&islands.iter().map(|ring| vec![ring.clone()]).collect::<Vec<_>>());
    let land = areas_of(&[[vec![around(on_the_map(tile.at(0.5, 0.5)), 40.0)], islands].concat()]);
    for (areas, cover) in [(sea, Cover::None), (land, Cover::All)] {
        let mosaic = mosaic(&areas, 7).unwrap();
        assert_eq!(mosaic.pieces().iter().find(|piece| piece.tile == tile).unwrap().cover, cover);
        assert!(middles.iter().all(|middle| in_tiles(&mosaic, 6, *middle) == (cover == Cover::None)));
    }
}

/// A cut in a continent, or a wall in the sea, a few centimetres wide and hundreds of kilometres
/// long. Its two sides are on the same step of a tile's border, or on two beside each other. On the
/// globe they once were off by more than they are apart, crossed, and tiles that had one of
/// them end first were sea as a whole.
#[test]
fn what_is_a_few_centimetres_wide_makes_no_tile_sea_or_land() {
    let p = |[lat, lon]: Degrees| Place::from_degrees(lat, lon).unwrap();
    let ring = |corners: &[Degrees]| corners.iter().copied().map(p).collect::<Vec<Place>>();
    let square = ring(&[[-70.0, -70.0], [-70.0, 70.0], [70.0, 70.0], [70.0, -70.0]]);
    let mut random = Random(11);
    let known = [[33.851_068_1, 42.067_384_5], [29.927_414_3, 46.218_216_2], [33.052_212_4, 42.912_494]];
    let mut tiles_beside = 0;
    for i in 0..400 {
        let narrow = if i == 0 {
            known
        } else {
            let a = [0, 1].map(|_| random.between(-50.0, 50.0));
            let b = a.map(|at| at + random.between(-8.0, 8.0));
            // One corner beside the way from one end to the other, 1 to 40 steps away.
            let (north, east) = (b[0] - a[0], b[1] - a[1]);
            let (part, far) = (random.between(0.2, 0.8), 10f64.powf(random.between(0.0, 1.6)) * 1e-7 / north.hypot(east));
            [a, b, [a[0] + part * north + far * east, a[1] + part * east - far * north]]
        };
        let outline = ring(&narrow);
        if i % 2 == 0 && union(&[areas_of(&[vec![outline.clone()]])]).unwrap().is_empty() {
            continue;
        }
        let areas = areas_of(&[if i % 2 == 0 { vec![square.clone(), outline] } else { vec![outline] }]);
        let mosaic = mosaic(&areas, 7).unwrap_or_else(|why| panic!("{why}: {narrow:?}"));
        let mut met = std::collections::BTreeSet::new();
        for k in 0..300 {
            let part = f64::from(k) / 300.0;
            let [lat, lon] = [0, 1].map(|axis| narrow[0][axis] + part * (narrow[1][axis] - narrow[0][axis]));
            for [north, east] in [[0.03, 0.03], [-0.03, 0.03], [0.03, -0.03], [-0.03, -0.03]] {
                let place = [lat + north, lon + east];
                // Beside it, a hundred steps and more, but where it goes the same way.
                let away = (north * (narrow[1][1] - narrow[0][1]) - east * (narrow[1][0] - narrow[0][0])).abs();
                if away > 0.01 * (narrow[1][0] - narrow[0][0]).hypot(narrow[1][1] - narrow[0][1]) {
                    assert_eq!(in_tiles(&mosaic, 6, place), i % 2 == 0, "{place:?} beside {narrow:?}");
                    met.insert(mosaic.find(cube::to_unit(position(place)), 6).0);
                }
            }
        }
        tiles_beside += met.len();
    }
    assert!(tiles_beside > 2000, "{tiles_beside}");
}

/// Half of the Earth, with most of its corners in one place. (It was left out as too small to be
/// drawn, and there was no word of it: two in three places on the first level were wrong.)
#[test]
fn half_of_the_earth_is_not_too_small_to_be_drawn() {
    let step = 1.0 / f64::from(Place::DEGREE);
    let place = |[lat, lon]: Degrees| Place::from_degrees(lat, lon).unwrap();
    // To and fro beside the north pole. And as it is, with a coast full of detail on one meridian.
    let near_the_pole = [[-90.0, -170.0], [-90.0, 10.0], [90.0 - step, 10.0], [90.0 - 2.0 * step, -169.0]];
    let and_back = [[90.0 - 3.0 * step, -169.0], [90.0 - 4.0 * step, 9.0], [90.0 - 5.0 * step, 9.0], [90.0 - 6.0 * step, -170.0]];
    let detailed = (0..120_000).map(|k| [-5.0 + 10.0 * f64::from(k) / 120_000.0, 10.0]);
    let half = [[90.0, 10.0], [90.0, -170.0], [-90.0, -170.0], [-90.0, 10.0]].into_iter().chain(detailed);
    let mut random = Random(17);
    for ring in [near_the_pole.into_iter().chain(and_back).map(place).collect::<Vec<_>>(), half.map(place).collect()] {
        let areas = areas_of(&[vec![ring]]);
        let mosaic = mosaic(&areas, 7).unwrap();
        check_borders(&mosaic);
        for level in 0..7 {
            assert!(check_places(&areas, &mosaic, level, &mut random, 300) > 100);
        }
    }
}

/// Areas with a side along a pole. On the map that is as long as any other, on the globe it is one
/// place, where their outline goes on.
#[test]
fn a_wedge_that_ends_in_a_pole_has_one_outline() {
    let mut random = Random(19);
    for pole in [-90.0, 90.0] {
        let wedge = |from: f64, to: f64| vec![[pole * 0.8, from], [pole * 0.8, to], [pole, to], [pole, from]];
        let all = [wedge(0.0, 40.0), wedge(130.0, 180.0), wedge(-180.0, -110.0)];
        let ring = |ring: &Vec<Degrees>| vec![ring.iter().map(|[lat, lon]| Place::from_degrees(*lat, *lon).unwrap()).collect()];
        let areas = areas_of(&all.iter().map(ring).collect::<Vec<_>>());
        let mosaic = mosaic(&areas, 5).unwrap();
        check_borders(&mosaic);
        for level in 0..5 {
            assert!(check_places(&areas, &mosaic, level, &mut random, 400) > 150);
        }
        for (lon, inside) in [(20.0, true), (150.0, true), (180.0, true), (-120.0, true), (60.0, false), (-60.0, false)] {
            assert_eq!(in_tiles(&mosaic, 4, [pole * 0.99, lon]), inside, "{lon} at {pole}");
        }
    }
}

/// An outline that is in one tile as a whole says nothing about the corner of that tile. That is
/// asked at places, and all of them are inside of this one: a continent that fills a face of the
/// cube but for a rim, and a sea like that in a world of land.
#[test]
fn around_a_continent_that_fills_a_tile_there_is_sea() {
    let p = |lat: f64, lon: f64| Place::from_degrees(lat, lon).unwrap();
    // Around the face against the clock, ten corners for each side, 0.04 from its edge.
    let sides = |i: usize| match (i / 10, i as f64 % 10.0 * 0.092 + 0.04) {
        (0, at) => (at, 0.04),
        (1, at) => (0.96, at),
        (2, at) => (1.0 - at, 0.96),
        (_, at) => (0.04, 1.0 - at),
    };
    let around: Vec<Place> =
        (0..40).map(sides).map(|(x, y)| on_the_map(cube::Tile::whole(0).at(x, y))).map(|[lat, lon]| p(lat, lon)).collect();
    let map = vec![p(-90.0, -180.0), p(-90.0, 180.0), p(90.0, 180.0), p(90.0, -180.0)];
    let mut random = Random(4);
    for (rings, land_around) in [(vec![around.clone()], false), (vec![map, around], true)] {
        let areas = areas_of(&[rings]);
        let mosaic = mosaic(&areas, 4).unwrap();
        let first = mosaic.pieces()[mosaic.find(DVec3::X, 0).0];
        assert_eq!(first.cover, Cover::Part { corner: land_around });
        check_borders(&mosaic);
        for level in 0..4 {
            check_places(&areas, &mosaic, level, &mut random, 600);
        }
    }
}

#[test]
fn e2e_the_gate_reads_what_the_assembler_writes() {
    for levels in [1, 4, 6] {
        let land = mosaic(&land(), levels).unwrap();
        let file = write(&land);
        let limit = land.size().bytes().unwrap();
        assert_eq!(atlas_gate::mosaic(&file, limit), Ok(land));
        assert_eq!(atlas_gate::mosaic(&file, limit - 1), Err(Refused { at: 9, why: Why::TooLarge }));
    }
}

#[test]
fn a_world_without_a_coast_has_one_piece_for_each_face() {
    let areas = areas_of(&[]);
    let none = mosaic(&areas, 5).unwrap();
    assert_eq!(none.pieces().len(), FACES as usize);
    assert!(none.pieces().iter().all(|piece| piece.cover == Cover::None && piece.quarters().is_none()));
    // The whole map: its outline is no coast.
    let p = |lat, lon| Place::from_degrees(lat, lon).unwrap();
    let all = mosaic(&areas_of(&[vec![vec![p(-90.0, -180.0), p(-90.0, 180.0), p(90.0, 180.0), p(90.0, -180.0)]]]), 5).unwrap();
    assert_eq!(all.pieces().len(), FACES as usize);
    assert!(all.pieces().iter().all(|piece| piece.cover == Cover::All && piece.quarters().is_none()));
}

#[test]
fn areas_that_overlap_are_refused() {
    let p = |lat, lon| Place::from_degrees(lat, lon).unwrap();
    let square =
        |south: f64, west: f64| vec![vec![p(south, west), p(south, west + 20.0), p(south + 20.0, west + 20.0), p(south + 20.0, west)]];
    // Both over the border between two faces.
    let why = mosaic(&areas_of(&[square(0.0, 30.0), square(5.0, 35.0)]), 1).unwrap_err();
    assert!(why.contains("do not fit together"), "{why}");
    assert!(mosaic(&areas_of(&[square(0.0, 30.0), square(25.0, 35.0)]), 1).is_ok());
}

/// Whether two of the areas have a place in common decides, and not only where they meet the border
/// of a tile: a third of such worlds had been cut into tiles in silence.
#[test]
fn areas_are_refused_if_and_only_if_they_overlap() {
    let mut random = Random(12);
    let (mut refused, mut taken) = (0, 0);
    for world in 0..3000 {
        // Rings with corners on a grid of 6 by 6, 2 degrees wide.
        let mut all = Vec::new();
        for _ in 0..2 + world % 3 {
            let mut ring: Vec<Place> = (0..3 + random.below(2))
                .map(|_| [0, 1].map(|_| 3.0 + 2.0 * random.below(6) as f64))
                .map(|[lat, lon]| Place::from_degrees(lat, lon).unwrap())
                .collect();
            ring.dedup();
            if ring.len() > 2 && ring[0] != ring[ring.len() - 1] {
                all.push(vec![ring]);
            }
        }
        // As much together as one by one, on the map: a crossing moves by a step, and two triangles
        // of that grid have a thousandth of a square of it in common, or nothing.
        let size = |areas: &[Vec<Vec<Place>>]| {
            let one = union(&[areas_of(areas)]).unwrap();
            one.rings().flat_map(edges).map(|[a, b]| (a[1] - b[1]) * (a[0] + b[0]) * 0.5).sum::<f64>()
        };
        let apart: f64 = all.iter().map(|area| size(std::slice::from_ref(area))).sum();
        let overlap = apart - size(&all);
        assert!(overlap > 1e-4 || overlap.abs() < 1e-5, "{overlap}");
        match mosaic(&areas_of(&all), 1 + (world % 2) as u8) {
            Ok(_) => assert!(overlap < 1e-5, "{overlap} square degrees twice in {all:?}"),
            Err(why) => assert!(overlap > 1e-4 && why == "areas that overlap do not fit together", "{why}: {all:?}"),
        }
        *(if overlap > 1e-4 { &mut refused } else { &mut taken }) += 1;
    }
    assert!(refused > 1000 && taken > 500, "{refused} {taken}");
}

/// A file that ships, made by `xtask` out of Natural Earth's finest maps.
fn that_ships(name: &str) -> Mosaic {
    let file = std::fs::read(format!("{}/../assets/{name}.mosaic", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mosaic = atlas_gate::mosaic(&file, 8 << 20).unwrap();
    assert_eq!(mosaic.levels(), 7);
    check_borders(&mosaic);
    check_quarters(&mosaic);
    mosaic
}

/// Square kilometres of what is in the tiles between two parallels and two meridians.
fn square_km(mosaic: &Mosaic, level: u8, [south, north]: Degrees, [west, east]: Degrees) -> f64 {
    let n = 200;
    let [low, high] = [south, north].map(|lat| lat.to_radians().sin());
    let place = |k: i32| [(f64::from(k / n) + 0.5) / f64::from(n), (f64::from(k % n) + 0.5) / f64::from(n)];
    let held = (0..n * n)
        .map(place)
        .filter(|[up, right]| in_tiles(mosaic, level, [(low + up * (high - low)).asin().to_degrees(), west + right * (east - west)]))
        .count();
    held as f64 / f64::from(n * n) * (high - low) * (east - west).to_radians() * 6371.0 * 6371.0
}

/// Areas have the size that everybody can look up, in square kilometres, on the last level.
/// Coarser ones may differ from that by a little.
fn check_sizes(mosaic: &Mosaic, known: &[(&str, f64, Degrees, Degrees)]) {
    for &(name, size, lat, lon) in known {
        let last = square_km(mosaic, 6, lat, lon);
        assert!((last / size - 1.0).abs() < 0.06, "{name} has {last:.0} square kilometres and not {size:.0}");
        for level in 2..6 {
            let shown = square_km(mosaic, level, lat, lon);
            assert!(
                (shown / last - 1.0).abs() < 0.02,
                "{name} has {shown:.0} square kilometres at level {level}, and {last:.0} on the last"
            );
        }
    }
}

/// Places that everybody can look up. On the first two levels a step is 3 and 1.6 km.
fn check_known(mosaic: &Mosaic, places: &[(&str, f64, f64, bool)]) {
    for &(name, lat, lon, inside) in places {
        for level in 2..7 {
            assert_eq!(in_tiles(mosaic, level, [lat, lon]), inside, "{name} at level {level}");
        }
    }
}

#[test]
fn e2e_the_lakes_that_ship_are_lakes_of_the_earth() {
    let mosaic = that_ships("lakes");
    check_sizes(
        &mosaic,
        &[
            ("Lake Superior", 82_100.0, [46.4, 49.1], [-92.2, -84.3]),
            ("Lake Tanganyika", 32_900.0, [-8.9, -3.2], [29.0, 31.3]),
            ("Lake Baikal", 31_700.0, [51.4, 55.9], [103.6, 110.0]),
            ("the Great Bear Lake", 31_200.0, [64.7, 67.1], [-125.3, -117.4]),
            ("Lake Titicaca", 8_370.0, [-16.8, -15.2], [-70.1, -68.5]),
            ("Vänern", 5_650.0, [58.3, 59.5], [12.3, 14.2]),
        ],
    );
    check_known(
        &mosaic,
        &[
            ("Lake Victoria", -1.0, 33.0, true),
            ("Lake Baikal", 53.6, 108.3, true),
            ("Lake Geneva", 46.45, 6.6, true),
            ("Lake Constance", 47.6, 9.4, true),
            ("Lake Balaton", 46.85, 17.8, true),
            ("the Dead Sea", 31.5, 35.48, true),
            ("the Great Salt Lake", 41.1, -112.6, true),
            ("Lake Nasser", 23.0, 32.7, true),
            ("Lake Taupo", -38.8, 175.9, true),
            // Islands in lakes.
            ("Isle Royale", 48.0, -88.9, false),
            ("Manitoulin", 45.75, -82.2, false),
            ("Olkhon", 53.15, 107.4, false),
            ("Samosir", 2.6, 98.8, false),
            // Seas, one of them without a way to the ocean. It is in the file of the land.
            ("the Caspian Sea", 42.0, 51.0, false),
            ("the Black Sea", 43.0, 34.0, false),
            ("Paris", 48.85, 2.35, false),
            ("the south pole", -90.0, 0.0, false),
        ],
    );
}

#[test]
fn e2e_the_ice_that_ships_is_the_ice_of_the_earth() {
    let mosaic = that_ships("ice");
    check_sizes(
        &mosaic,
        &[
            // With its shelves, which are 1.5 million.
            ("Antarctica", 13_920_000.0, [-90.0, -63.0], [-180.0, 180.0]),
            // To 60 degrees west. A twentieth of it is further west, beside Canada's.
            ("Greenland", 1_800_000.0 * 0.96, [59.5, 83.7], [-60.0, -12.0]),
            ("Vatnajökull", 8_100.0, [63.8, 64.9], [-18.3, -15.2]),
            ("the Southern Patagonian Ice Field", 12_400.0, [-51.6, -48.2], [-74.4, -72.8]),
        ],
    );
    check_known(
        &mosaic,
        &[
            ("the south pole", -90.0, 0.0, true),
            ("Vostok", -78.46, 106.84, true),
            ("the Ross Ice Shelf", -81.0, -175.0, true),
            ("the Ross Ice Shelf where maps end", -81.0, 180.0, true),
            ("the Ronne Ice Shelf", -78.5, -60.0, true),
            ("the Filchner Ice Shelf", -80.0, -40.0, true),
            ("the Amery Ice Shelf", -70.0, 71.0, true),
            ("the top of Greenland", 72.58, -38.46, true),
            ("Austfonna", 79.7, 25.0, true),
            ("Jostedalsbreen", 61.7, 7.0, true),
            ("the Aletsch Glacier", 46.45, 8.05, true),
            ("the Columbia Icefield", 52.15, -117.3, true),
            ("the Fedchenko Glacier", 38.8, 72.3, true),
            ("the Siachen Glacier", 35.45, 77.1, true),
            ("the Ross Sea", -76.0, -175.0, false),
            ("Drake Passage", -60.0, -65.0, false),
            // What floats and comes and goes is another thing.
            ("the north pole", 90.0, 0.0, false),
            ("Tromsø", 69.65, 18.95, false),
            ("Berlin", 52.5, 13.4, false),
        ],
    );
    // Where maps end the Ross Ice Shelf does not. Its eastern half ended a few metres before.
    for level in 0..7 {
        for k in 0..100 {
            let (piece, _) = mosaic.find(cube::to_unit(position([-84.5 + 0.06 * f64::from(k), 180.0])), level);
            let tile = mosaic.pieces()[piece].tile;
            let on_it =
                |corner: &[u16; 2]| on_the_map(tile.at(f64::from(corner[0]) / 4096.0, f64::from(corner[1]) / 4096.0))[1].abs() > 179.99;
            let along = mosaic.chains(piece).flat_map(|chain| chain.windows(2)).filter(|two| two.iter().all(on_it));
            assert_eq!(along.count(), 0, "a coast along the 180th meridian in {tile:?}");
        }
    }
    // Rocks that rise out of the ice are more than a square kilometre each. What is smaller is
    // a gap between the ice and its shelves, which come from two files.
    let last = mosaic.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == 6);
    let holes = last.flat_map(|(i, _)| mosaic.chains(i)).filter(|chain| chain.first() == chain.last()).filter_map(|chain| {
        let twice: i64 =
            chain.windows(2).map(|two| [two[0], two[1]].map(|c| c.map(i64::from))).map(|[a, b]| a[0] * b[1] - b[0] * a[1]).sum();
        (twice < 0).then_some(-0.5 * twice as f64 * (step(6) / 1000.0).powi(2))
    });
    let holes: Vec<f64> = holes.collect();
    let smallest = holes.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(holes.len() > 300 && smallest > 1.0, "{} holes, the smallest has {smallest} square kilometres", holes.len());
}

/// Lakes are in the land, and so is the ice but for its shelves. No land in Antarctica is
/// without ice. Whoever draws one over the other leaves nothing open between them.
#[test]
fn e2e_the_files_that_ship_fit_each_other() {
    let [land, lakes, ice] = ["land", "lakes", "ice"].map(that_ships);
    let n = 200_000;
    let (mut lake, mut on_land, mut shelf, mut both) = (0, 0, 0, 0);
    for i in 0..n {
        let z = (2.0 * f64::from(i) + 1.0) / f64::from(n) - 1.0;
        let lon = (f64::from(i) * 0.618_033_988_749_895).fract() * 360.0 - 180.0;
        let place = [z.asin().to_degrees(), lon];
        let [land, lakes, ice] = [&land, &lakes, &ice].map(|mosaic| in_tiles(mosaic, 6, place));
        let antarctica = place[0] < -60.0;
        assert!(land || !lakes, "{place:?} is a lake at sea");
        assert!(land || !ice || antarctica, "{place:?} is ice at sea");
        assert!(ice || !land || !antarctica, "{place:?} is land without ice");
        lake += u32::from(lakes);
        on_land += u32::from(ice && land);
        shelf += u32::from(ice && !land);
        both += u32::from(ice && lakes);
    }
    // Of 510 million square kilometres 1.26 are lakes, 14.7 ice on land, 1.57 shelves.
    let millions = [lake, on_land, shelf].map(|count| f64::from(count) / f64::from(n) * 510.07);
    assert!((millions[0] - 1.26).abs() < 0.05 && (millions[1] - 14.67).abs() < 0.1 && (millions[2] - 1.57).abs() < 0.05, "{millions:?}");
    assert!(both < 3, "{both} places are ice and a lake");
}

/// The file that ships, made of Natural Earth's finest land by `xtask land`.
#[test]
fn e2e_the_land_that_ships_is_the_land_of_the_earth() {
    let file = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/land.mosaic")).unwrap();
    let mosaic = atlas_gate::mosaic(&file, 8 << 20).unwrap();
    assert_eq!(mosaic.levels(), 7);
    check_borders(&mosaic);
    check_quarters(&mosaic);
    // Places that stand for equal areas, all over the globe: on a spiral from pole to pole.
    // And what the coarsest map has there, which was drawn apart from the finest.
    let coarse = land();
    let coast = coast(&coarse);
    let n = 20_000;
    let places: Vec<(Degrees, bool)> = (0..n)
        .map(|i| {
            let z = (2.0 * f64::from(i) + 1.0) / f64::from(n) - 1.0;
            let lon = (f64::from(i) * 0.618_033_988_749_895).fract() * 360.0 - 180.0;
            // On the ellipsoid parallels between which equal areas are lie elsewhere than on a
            // sphere, by 0.13 degrees at most.
            let lat = z.asin();
            [(lat + 0.00224 * (2.0 * lat).sin()).to_degrees(), lon]
        })
        .map(|place| (place, on_map(&coarse, place)))
        .collect();
    for level in 0..7 {
        let (mut land, mut lost, mut found) = (0, 0, 0);
        for (place, expected) in &places {
            let shown = in_tiles(&mosaic, level, *place);
            land += usize::from(shown);
            if shown != *expected && to_coast(&coast, position(*place)) > 100_000.0 {
                *(if shown { &mut found } else { &mut lost }) += 1;
            }
        }
        // The Earth has 148.9 million square kilometres of land with its ice shelves, which
        // are 1.5 million and are not land here.
        let area = land as f64 / f64::from(n) * 510.07;
        assert!((area - 147.4).abs() < 0.8, "{area} million square kilometres at level {level}");
        // Straits and gulfs that the coarse map does not have, and islands.
        assert!(lost < 5 && (5..30).contains(&found), "level {level}: {lost} places inland are sea, {found} at sea are land");
    }
    for (name, lat, lon, land) in [
        ("Mauna Loa", 19.475, -155.608, true),
        ("Teide", 28.272, -16.642, true),
        ("Iceland", 64.9, -18.5, true),
        ("Tasmania", -42.0, 146.6, true),
        ("Corsica", 42.2, 9.1, true),
        ("Jamaica", 18.1, -77.3, true),
        ("Zealand", 55.5, 11.7, true),
        ("the Isle of Man", 54.2, -4.5, true),
        ("Kerguelen", -49.3, 69.4, true),
        ("between Africa and Asia", 30.2, 32.7, true),
        ("between the Americas", 9.1, -79.75, true),
        ("the Strait of Gibraltar", 35.95, -5.6, false),
        ("the Strait of Dover", 51.0, 1.45, false),
        ("the Sound", 55.8, 12.7, false),
        ("the Bosporus", 41.12, 29.075, false),
        ("the Dardanelles", 40.2, 26.4, false),
        ("Bab el-Mandeb", 12.6, 43.35, false),
        ("Cook Strait", -41.3, 174.5, false),
        ("the Oslofjord", 59.5, 10.6, false),
        ("the Caspian Sea", 42.0, 51.0, false),
        ("the Ross Ice Shelf", -81.0, -175.0, false),
    ] {
        // On the first two levels a step is 3 and 1.6 km.
        for level in 2..7 {
            assert_eq!(in_tiles(&mosaic, level, [lat, lon]), land, "{name} at level {level}");
        }
    }
}
