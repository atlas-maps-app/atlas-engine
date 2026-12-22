//! Areas in tiles against the same areas on the map. What is inside is decided here in
//! latitude and longitude, by the number of outlines between a place and the north pole.
//! Nothing of that knows about cubes, tiles or rounding.
#![forbid(unsafe_code)]

use atlas_assembler::{mosaic, write};
use atlas_gate::{Refused, Why};
use atlas_geo::cube::{self, FACES};
use atlas_geo::mosaic::{Cover, Mosaic, STEPS};
use atlas_geo::{Areas, Geodetic, Place, WGS84_A, geodetic_to_ecef};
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
            let near = atlas_geo::ecef_to_geodetic(coast[random.below(coast.len())][0]);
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
