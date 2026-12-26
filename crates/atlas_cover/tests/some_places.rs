//! Tiles that are only there for some places, as photos are, and a ground that is a surface with mountains. The reference is the rule of the
//! shader (`shaders/ground_photos.glsl`), worked out anew for single places in 64 bits.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_cover::{Choice, What};
use atlas_frame::View;
use atlas_geo::cube::{FACES, Tile, face_of, to_face, to_unit};
use atlas_geo::{Geodetic, WGS84_A, geodetic_to_ecef};
use atlas_math::DVec3;
use atlas_measure::{AllocScope, CountingAlloc};
use std::collections::{BTreeMap, BTreeSet};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

struct Random(u64);

impl Random {
    /// From 0 to 1.
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn within(&mut self, from: f64, to: f64) -> f64 {
        from + (to - from) * self.next()
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() * n as f64) as usize
    }
}

fn view(camera: Camera, [width, height]: [u32; 2]) -> View {
    View { camera, width, height, density: 1.0, sun_dir: DVec3::Z, sun_illuminance: 1.0, exposure: 1.0 }
}

fn direction(lat: f64, lon: f64) -> DVec3 {
    to_unit(geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))).normalize()
}

/// A file: which tiles are there, whether they have cells, and which of their quarters are there.
struct File {
    tiles: BTreeMap<Tile, (bool, u8)>,
    levels: u8,
}

impl File {
    /// Around each of these places, in degrees, everything up to so many kilometres away, on this level and all that are coarser. The coarsest have
    /// no cells: a photo would be less than one of them.
    fn new(places: &[(f64, f64, f64, u8)], first: u8) -> Self {
        let mut tiles = BTreeMap::new();
        for (lat, lon, far, level) in places {
            let (middle, far) = (direction(*lat, *lon), far * 1000.0 / WGS84_A);
            let mut waiting: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
            while let Some(tile) = waiting.pop() {
                let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| tile.at(x, y));
                let own = tile.at(0.5, 0.5);
                let reach = corners.iter().map(|corner| (*corner - own).length()).fold(0.0, f64::max);
                if (own - middle).length() > far + reach {
                    continue;
                }
                if tile.level < *level {
                    waiting.extend((0..4).map(|i| tile.quarter(i)));
                } else {
                    (0..=tile.level).for_each(|level| _ = tiles.insert(tile.above(level), (level >= first, 0)));
                }
            }
        }
        let all: Vec<Tile> = tiles.keys().copied().collect();
        for (above, quarter) in all.iter().filter_map(|tile| tile.within()) {
            tiles.get_mut(&above).unwrap().1 |= 1 << quarter;
        }
        let levels = 1 + all.iter().map(|tile| tile.level).max().unwrap();
        Self { tiles, levels }
    }

    fn is(&self, tile: Tile) -> What {
        self.tiles.get(&tile).map_or(What::Nothing, |(cells, quarters)| What::Some { cells: *cells, quarters: *quarters })
    }
}

/// Brings all that a picture misses, some at a time and in any order, until nothing is missing.
fn settle(choice: &mut Choice, file: &File, image: &mut [Option<Tile>], random: &mut Random) {
    for round in 0.. {
        assert!(round < 400, "there is no end to it");
        choice.look_again();
        choice.rest();
        let mut missing: Vec<Tile> = choice.missing().collect();
        if missing.is_empty() {
            return;
        }
        for _ in 0..1 + random.below(60) {
            if missing.is_empty() {
                break;
            }
            let tile = missing.swap_remove(random.below(missing.len()));
            assert!(tile.level == 0 || file.tiles.contains_key(&tile), "nobody has {tile:?}");
            if let Some(place) = choice.put(tile, file.is(tile)) {
                image[place] = Some(tile);
            }
        }
    }
}

/// What the table says of a tile, as the shader finds it.
fn told(choice: &Choice, tile: Tile) -> u32 {
    let words = choice.table().words();
    let number = ((((1 << tile.level) + tile.y) << tile.level) + tile.x) * 8 + u32::from(tile.face);
    let number = number.wrapping_mul(words[560]);
    let row = &words[4 * (number >> 25) as usize..][..4];
    row.iter().filter(|entry| **entry >> 7 == number & 0x1ff_ffff).fold(0, |told, entry| told | entry & 127)
}

/// Zermatt with a finer part, and something far away from it.
fn alps() -> File {
    File::new(&[(46.0, 7.7, 14.0, 13), (45.98, 7.7, 2.0, 14), (47.4, 8.5, 5.0, 12)], 7)
}

/// From above the photos or beside them, from 100 m to 3,000 km. Half of the time it is near them, and looks down.
fn anywhere(random: &mut Random) -> View {
    let is_near = random.next() < 0.5;
    let (far, highest, flattest) = if is_near { (0.1, 5.0, -0.9) } else { (0.5, 6.5, 0.0) };
    let height = 10f64.powf(random.within(if is_near { 3.5 } else { 2.0 }, highest));
    let place = Geodetic::from_degrees(random.within(46.0 - far, 46.0 + far), random.within(7.7 - far, 7.7 + far), height);
    let camera = Camera::from_geodetic(place, random.within(0.0, 6.2), random.within(-1.5, flattest), 0.0, random.within(0.3, 1.2));
    view(camera, [random.within(300.0, 2500.0) as u32, random.within(300.0, 1600.0) as u32])
}

/// Whatever was seen before, and in whatever order tiles come: at rest a picture reads the same ones, and all of them are there. None is asked for
/// that does not exist, and one without cells takes no place.
#[test]
fn at_rest_a_picture_does_not_depend_on_what_came_first() {
    let (file, mut random) = (alps(), Random(3));
    let (mut crowded, mut some, mut read) = (0, 0, 0);
    for round in 0..90 {
        let places = [112, 40, 20][round % 3];
        let last = anywhere(&mut random);
        let mut seen = Vec::new();
        for flights in [0, 1, 4] {
            let (mut choice, mut image) = (Choice::of_some_places(places, file.levels), vec![None; places]);
            if round % 2 == 0 {
                choice.lie_on(4500.0);
            }
            for _ in 0..flights {
                choice.look(&anywhere(&mut random));
                // (Some of it comes, and then the camera is somewhere else.)
                let mut waiting: Vec<Tile> = choice.missing().collect();
                for _ in 0..random.below(60) {
                    let Some(tile) = waiting.pop() else { break };
                    if let Some(place) = choice.put(tile, file.is(tile)) {
                        image[place] = Some(tile);
                    }
                    choice.look_again();
                    waiting.extend(choice.missing().filter(|tile| random.next() < 0.5 && tile.level > 0));
                    waiting.sort();
                    waiting.dedup();
                }
            }
            choice.look(&last);
            settle(&mut choice, &file, &mut image, &mut random);
            // The table says of each where it is.
            let mut with_cells = 0;
            for tile in choice.seen() {
                let has_cells = file.is(*tile).has_cells();
                with_cells += usize::from(has_cells);
                let told = told(&choice, *tile) as usize;
                assert_eq!(told > 0, has_cells, "round {round}: {tile:?}");
                assert!(told == 0 || image[told - 1] == Some(*tile), "round {round}: {tile:?} is not where the table says");
            }
            assert!(with_cells <= places && !choice.may_be_finer());
            let list: BTreeSet<Tile> = choice.seen().iter().copied().filter(|tile| file.tiles.contains_key(tile)).collect();
            some += usize::from(with_cells > 0);
            read += with_cells;
            crowded += usize::from(choice.coarser() > 0.0);
            seen.push((choice.coarser(), list));
            // And then nothing changes any more.
            let changes = choice.changes();
            assert!(!choice.look(&last) && !choice.look_again());
            choice.rest();
            assert_eq!((choice.changes(), choice.missing().count()), (changes, 0));
        }
        assert!(
            seen.iter().all(|one| *one == seen[0]),
            "round {round}: {:?}",
            seen.iter().map(|(coarser, list)| (coarser, list.len())).collect::<Vec<_>>()
        );
    }
    assert!(some > 150 && crowded > 60, "{some} with photos, {crowded} with too few places");
    println!("{some} pictures with photos read {read} tiles, {crowded} had too few places");
}

/// The coarsest tiles with a photo may be more than there are places. That is found out only when they come, for nobody knows of a tile that it has
/// cells before. Then the picture reads coarser ones, which have none, and nobody asks for the others again and again.
#[test]
fn too_many_of_the_coarsest_photos_have_an_end() {
    let (file, mut random) = (File::new(&[(46.0, 7.7, 30.0, 13)], 12), Random(12));
    let mut without = 0;
    for places in [6, 7, 8, 12, 20] {
        for _ in 0..20 {
            let from = Geodetic::from_degrees(random.within(45.9, 46.1), random.within(7.6, 7.8), random.within(5000.0, 12_000.0));
            let camera = Camera::from_geodetic(from, random.within(0.0, 6.2), random.within(-1.5, -1.0), 0.0, 0.8);
            let (mut choice, mut image) = (Choice::of_some_places(places, file.levels), vec![None; places]);
            choice.look(&view(camera, [1600, 900]));
            settle(&mut choice, &file, &mut image, &mut random);
            without += usize::from(choice.coarser() > 0.0 && choice.seen().iter().all(|tile| !file.is(*tile).has_cells()));
        }
    }
    assert!(without > 20, "{without} pictures have no photo for want of places");
}

/// Whoever stands among mountains is on the ground, as far as is known here, and what is on the ground has no distance. Even with hardly any places
/// there is a level that is coarse enough.
#[test]
fn among_mountains_there_is_an_end() {
    let (file, mut random) = (alps(), Random(1865));
    let mut crowded = 0;
    for _ in 0..60 {
        let from = Geodetic::from_degrees(random.within(45.9, 46.1), random.within(7.6, 7.8), random.within(1600.0, 4400.0));
        let camera = Camera::from_geodetic(from, random.within(0.0, 6.2), random.within(-1.5, 0.0), 0.0, 0.8);
        let mut choice = Choice::of_some_places(6, file.levels);
        choice.lie_on(4500.0);
        choice.look(&view(camera, [1200, 675]));
        settle(&mut choice, &file, &mut [None; 6], &mut random);
        crowded += usize::from(choice.coarser() > 0.0);
    }
    assert!(crowded > 50, "{crowded}");
}

/// Every tile that a place asks for that is in the picture is on the list, if it is there: on the ellipsoid, and on mountains.
#[test]
fn every_tile_that_a_mountain_reads_is_there() {
    let (file, mut random) = (alps(), Random(29));
    let mut read = 0;
    for round in 0..300 {
        const HIGHEST: f64 = 4500.0;
        let height = 10f64.powf(random.within(3.0, 5.5));
        let (mut from, mut way) =
            ([random.within(45.8, 46.2), random.within(7.4, 8.0)], [random.within(0.0, 6.2), random.within(-1.5, 0.2)]);
        if round % 3 == 0 {
            // From the west, so far away that only the mountains are over the horizon.
            (from, way) = ([random.within(45.9, 46.1), random.within(5.0, 5.8)], [random.within(1.5, 1.64), random.within(-0.05, 0.05)]);
        }
        let from = Geodetic::from_degrees(from[0], from[1], if round % 3 == 0 { random.within(100.0, 1000.0) } else { height });
        let camera = Camera::from_geodetic(from, way[0], way[1], 0.0, random.within(0.3, 1.2));
        let view = view(camera, [1200, 675]);
        let (mut choice, mut image) = (Choice::of_some_places(112, file.levels), vec![None; 112]);
        choice.lie_on(HIGHEST);
        choice.look(&view);
        settle(&mut choice, &file, &mut image, &mut random);
        let seen: BTreeSet<Tile> = choice.seen().iter().copied().collect();
        for _ in 0..3000 {
            let place = Geodetic::from_degrees(random.within(45.86, 46.14), random.within(7.5, 7.9), random.within(0.0, HIGHEST));
            let to = geodetic_to_ecef(place) - camera.pos;
            let tan = (camera.fov_y * 0.5).tan();
            // (Nothing is seen through the Earth.)
            if atlas_geo::ray_ellipsoid(camera.pos, to.normalize()).is_some_and(|(near, _)| near > 0.0 && near < to.length() - 100.0) {
                continue;
            }
            let [right, up, depth] = [camera.right(), camera.up(), camera.forward()].map(|axis| to.dot(axis));
            if depth <= 0.1 || right.abs() > depth * tan * 1200.0 / 675.0 || up.abs() > depth * tan {
                continue;
            }
            // So wide is a pixel there, and longer on a slope that is seen from the side.
            let slant = random.within(0.1, 1.0);
            let along = depth * 2.0 * tan / 675.0 / WGS84_A / slant.sqrt();
            let s = direction(place.lat.to_degrees(), place.lon.to_degrees());
            let middle = to_face(face_of(s), s).z;
            let wanted = -0.5 * ((128.0 * along).powi(2) / middle.powi(3)).log2() - f64::from(choice.coarser());
            let level = wanted.clamp(0.0, f64::from(file.levels - 1));
            let levels = [Some(level as u8), (level.fract() > 0.75).then_some(level as u8 + 1)];
            for tile in levels.into_iter().flatten().map(|level| Tile::seen(s, level).0) {
                // (What is not there is shown out of the finest one that is.)
                let there = (0..=tile.level).rev().map(|level| tile.above(level)).find(|tile| file.tiles.contains_key(tile));
                if let Some(tile) = there {
                    assert!(seen.contains(&tile), "round {round}: {tile:?} is read {} m up, and nobody knows", place.height);
                    read += 1;
                }
            }
        }
    }
    assert!(read > 100_000, "{read}");
}

/// Photos of a small place have all places for themselves: what is around them, where there is none, takes nothing.
#[test]
fn what_is_not_there_takes_no_place() {
    let (file, mut random) = (alps(), Random(8));
    let from = Geodetic::from_degrees(45.9836, 7.7847, 3300.0);
    let camera = Camera::from_geodetic(from, 265f64.to_radians(), 0.035, 0.0, 0.52);
    let view = view(camera, [1200, 675]);
    let coarser = [Choice::of_some_places(112, file.levels), Choice::new(112, file.levels)].map(|mut choice| {
        choice.lie_on(4700.0);
        choice.look(&view);
        if choice.seen().len() <= 6 {
            settle(&mut choice, &file, &mut [None; 112], &mut random);
        }
        choice.coarser()
    });
    assert!(coarser[0] + 1.0 <= coarser[1], "{coarser:?}");
}

/// A picture has the finest level for which there is room: with so many places as it needs it is as fine as with more, though many tiles have no
/// cells and are only on the way to others.
#[test]
fn as_many_places_as_there_are_photos_are_enough() {
    let (file, mut random) = (File::new(&[(46.0, 7.7, 14.0, 13), (45.0, 9.0, 5.0, 13), (47.4, 8.5, 5.0, 12)], 12), Random(77));
    let mut looked = 0;
    for round in 0..200 {
        let view = anywhere(&mut random);
        let mut settled = |places: usize| {
            let mut choice = Choice::of_some_places(places, file.levels);
            choice.look(&view);
            settle(&mut choice, &file, &mut vec![None; places], &mut random);
            (choice.coarser(), choice.seen().iter().filter(|tile| file.is(**tile).has_cells()).count())
        };
        let (coarser, count) = settled(112);
        if coarser == 0.0 && count >= 6 {
            assert_eq!(settled(count), (0.0, count), "round {round}");
            assert!(count == 6 || settled(count - 1).0 > 0.0, "round {round}");
            looked += 1;
        }
    }
    assert!(looked > 20, "{looked}");
}

/// In flight nothing takes memory, also where it is found out only little by little what is there.
#[test]
fn in_flight_no_memory_is_taken() {
    let (file, mut random) = (alps(), Random(41));
    let (mut choice, mut brought) = (Choice::of_some_places(112, file.levels), 0);
    choice.lie_on(4500.0);
    let views: Vec<View> = (0..300).map(|_| anywhere(&mut random)).collect();
    let scope = AllocScope::begin();
    for view in &views {
        choice.look(view);
        for _ in 0..20 {
            let Some(tile) = choice.missing().next() else { break };
            choice.put(tile, file.is(tile));
            choice.look_again();
            brought += 1;
        }
    }
    assert_eq!(scope.allocs(), 0);
    assert!(brought > 1500, "{brought}");
}
