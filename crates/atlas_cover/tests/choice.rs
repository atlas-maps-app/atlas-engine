//! Which tiles a picture reads. The reference is the rule of the shader (`shaders/ground_cover.glsl`), worked out anew for single pixels
//! in 64 bits.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_cover::{Choice, MOST_PLACES, What};
use atlas_frame::View;
use atlas_geo::cube::{FACES, Tile, face_of, to_face, to_unit};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B};
use atlas_math::{DQuat, DVec3};
use atlas_measure::{AllocScope, CountingAlloc};
use std::collections::BTreeSet;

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

    /// From anywhere above the ground, 200 m to 30,000 km, looking down, ahead or anywhere, through any lens, to a picture of any shape.
    fn view(&mut self) -> View {
        let height = 10f64.powf(self.within(2.3, 7.5));
        let place = Geodetic::from_degrees(self.within(-1.0, 1.0f64).asin().to_degrees(), self.within(-180.0, 180.0), height);
        let pitch = if self.next() < 0.5 { -1.57 } else { self.within(-1.57, 0.1) };
        let camera =
            Camera::from_geodetic(place, self.within(0.0, std::f64::consts::TAU), pitch, self.within(-3.0, 3.0), self.within(0.2, 1.4));
        view(camera, [self.within(300.0, 3000.0) as u32, self.within(300.0, 2200.0) as u32])
    }
}

fn view(camera: Camera, [width, height]: [u32; 2]) -> View {
    View { camera, width, height, density: 1.0, sun_dir: DVec3::Z, sun_illuminance: 1.0, exposure: 1.0 }
}

/// The tiles that a pixel reads, and how fine it would like them. `None`: it shows no ground.
fn read(view: &View, x: f64, y: f64, finest: u8, coarser: f64) -> Option<(Vec<Tile>, f64)> {
    let cam = &view.camera;
    let tan = (cam.fov_y * 0.5).tan();
    let (wide, high) = (f64::from(view.width), f64::from(view.height));
    let across = cam.right() * ((2.0 * x / wide - 1.0) * tan * wide / high);
    let dir = cam.forward() + across + cam.up() * ((1.0 - 2.0 * y / high) * tan);
    // The whole way in unit space, as the shader does it.
    let to = dir.mul_elem(DVec3::new(1.0, 1.0, WGS84_A / WGS84_B));
    let (at, long) = (to_unit(cam.pos), to.length());
    let d = to * (1.0 / long);
    let b = at.dot(d);
    let under = b * b - (at.length_squared() - 1.0);
    let t = -b - under.max(0.0).sqrt();
    if under < 0.0 || t < 0.0 {
        return None;
    }
    let s = (at + d * t).normalize();
    let along = t * (2.0 * tan / high) / (long * (-d.dot(s)).max(0.05));
    let q = to_face(face_of(s), s);
    let wanted = -0.5 * ((128.0 * along).powi(2) / q.z.powi(3)).log2();
    let level = (wanted - coarser).clamp(0.0, f64::from(finest));
    let mut levels = vec![level as u8];
    if level.fract() > 0.75 {
        levels.push(level as u8 + 1);
    }
    Some((levels.into_iter().map(|level| Tile::seen(s, level).0).collect(), wanted))
}

/// Every tile that a pixel reads is on the list, with all that are coarser there, and there is a place for each. And the list is not
/// much longer than it has to be.
#[test]
fn a_picture_gets_every_tile_that_it_reads() {
    let mut random = Random(11);
    let (mut listed, mut needed, mut crowded, mut pictures) = (0, 0, 0, 0);
    for round in 0..1500 {
        let view = random.view();
        let levels = 1 + (random.next() * 14.0) as u8;
        let places = if round % 3 == 0 { random.within(6.0, 60.0) as usize } else { MOST_PLACES };
        let mut choice = Choice::new(places, levels);
        choice.look(&view);
        let seen: BTreeSet<Tile> = choice.seen().iter().copied().collect();
        assert_eq!(seen.len(), choice.seen().len(), "round {round}: a tile twice");
        assert!(seen.len() <= places && choice.seen().windows(2).all(|two| two[0].level <= two[1].level), "round {round}");
        assert!(seen.iter().all(|tile| tile.level < levels && tile.within().is_none_or(|(above, _)| seen.contains(&above))));
        let mut used = BTreeSet::new();
        for i in 0..3000 {
            let (mut x, mut y) = (random.next() * f64::from(view.width), random.next() * f64::from(view.height));
            if i < 4 {
                (x, y) = (f64::from(view.width) * f64::from(i % 2), f64::from(view.height) * f64::from(i / 2));
            }
            for tile in read(&view, x, y, levels - 1, choice.coarser().into()).map_or(vec![], |(tiles, _)| tiles) {
                assert!(seen.contains(&tile), "round {round}: {tile:?} is read at {x} {y}, and nobody knows");
                used.extend((0..=tile.level).map(|level| tile.above(level)));
            }
        }
        crowded += i32::from(choice.coarser() > 0.0);
        if !used.is_empty() {
            (listed, needed, pictures) = (listed + seen.len(), needed + used.len(), pictures + 1);
        }
    }
    println!("{pictures} pictures with ground read {needed} tiles, and {listed} are listed; {crowded} had too few places");
    assert!(pictures > 900 && crowded > 100);
    assert!(listed < 2 * needed, "{listed} are listed, and {needed} are read");
}

/// Pictures as they are: how many tiles they read, and whether there is a place for all of them as fine as their pixels are. With 112
/// places a phone reads half a level less at the most, and a large window three quarters of one.
#[test]
fn the_places_are_enough_for_a_phone() {
    let from = |degrees_down: f64, height: f64| {
        Camera::from_geodetic(Geodetic::from_degrees(46.5, 9.0, height), 0.6, -degrees_down.to_radians(), 0.0, 0.8)
    };
    let mut tiles = 0;
    for (size, most) in [([1080, 2400], 1), ([1440, 3120], 2), ([1920, 1080], 1), ([2880, 1800], 3)] {
        for down in [90.0, 60.0, 30.0, 12.0] {
            for height in [800.0, 3e3, 12e3, 50e3, 300e3, 2e6, 12e6] {
                let mut choice = Choice::new(112, 12);
                choice.look(&view(from(down, height), size));
                let less = (4.0 * choice.coarser()) as i32;
                assert!(less <= most, "{size:?}, {down} degrees down from {height}: {less} quarters of a level less");
                tiles = tiles.max(choice.seen().len());
            }
        }
    }
    println!("{tiles} tiles at the most");
}

/// What a file has: some tiles of one class, some of which nothing finer is known.
fn is(tile: Tile) -> What {
    match (tile.x * 7 + tile.y * 13 + u32::from(tile.level) * 5) % 9 {
        0 if tile.level > 2 => What::All((tile.x % 12) as u8),
        1 if tile.level > 3 => What::Nothing,
        _ => What::Cells,
    }
}

/// Flies, and brings a few tiles with every picture. What the table says is always what the places hold, and what a picture reads and
/// does not get comes: as soon as the camera rests all is there, and then nothing is asked for any more, nothing changes, and
/// nothing takes memory. In flight nothing takes memory either.
#[test]
fn in_flight_every_place_holds_what_the_table_says() {
    let mut random = Random(5);
    for places in [20, MOST_PLACES] {
        let mut choice = Choice::new(places, 12);
        let mut image: Vec<Option<Tile>> = vec![None; places];
        let mut brought = 0;
        for leg in 0..40 {
            let from =
                Geodetic::from_degrees(random.within(-60.0, 60.0), random.within(-180.0, 180.0), 10f64.powf(random.within(3.0, 6.5)));
            let mut camera = Camera::from_geodetic(from, 0.3, random.within(-1.57, -0.3), 0.0, 0.8);
            let steps = 40;
            for step in 0..steps + 60 {
                if step < steps {
                    camera.pos += camera.right() * (0.02 * from.height);
                    camera.orient = camera.orient.mul(DQuat::from_axis_angle(DVec3::Z, 0.01));
                }
                let view = view(camera, [1080, 2000]);
                let taken = AllocScope::begin();
                choice.look(&view);
                let next: [Option<Tile>; 4] = {
                    let mut missing = choice.missing();
                    [(); 4].map(|()| missing.next())
                };
                for tile in next.into_iter().flatten() {
                    let what = is(tile);
                    if let Some(place) = choice.put(tile, what) {
                        assert_eq!(what, What::Cells);
                        if let Some(before) = image[place] {
                            assert!(!choice.seen().contains(&before), "leg {leg}: what the picture reads is gone");
                        }
                        image[place] = Some(tile);
                        brought += 1;
                    }
                }
                assert_eq!(taken.allocs(), 0, "leg {leg}, step {step}: memory was taken");
                if step + 20 > steps + 60 {
                    assert_eq!(choice.missing().count(), 0, "leg {leg}, step {step}");
                }
                check(&choice, &image);
            }
            let (changes, view) = (choice.changes(), view(camera, [1080, 2000]));
            choice.look(&view);
            assert_eq!(choice.changes(), changes, "leg {leg}: the table changes at rest");
            // Where it has been before makes no difference to how fine it is.
            let mut anew = Choice::new(places, 12);
            anew.look(&view);
            assert_eq!(anew.coarser(), choice.coarser(), "leg {leg}");
        }
        assert!(brought > 4 * places, "{brought}");
    }
}

/// Finds every tile of the last picture in the table as the shader does, and compares it with what there is.
fn check(choice: &Choice, image: &[Option<Tile>]) {
    let words = choice.table().words();
    let scatter = words[560];
    for tile in choice.seen() {
        let number = ((((1 << tile.level) + tile.y) << tile.level) + tile.x) * 8 + u32::from(tile.face);
        let number = number.wrapping_mul(scatter);
        let row = &words[4 * (number >> 25) as usize..][..4];
        let told = row.iter().filter(|entry| **entry >> 7 == number & 0x1ff_ffff).fold(0, |told, entry| told | entry & 127);
        // The coarsest one that says all, else the tile itself.
        let above = (0..tile.level).map(|level| tile.above(level)).find(|above| is(*above) != What::Cells);
        let right = match (told, is(above.unwrap_or(*tile))) {
            (0, What::Nothing) => true,
            // (It may not have come yet.)
            (0, _) => choice.missing().next().is_some() || above.is_some(),
            (1..=115, What::Cells) => image[told as usize - 1] == Some(*tile),
            (told, What::All(class)) => told == 116 + u32::from(class),
            _ => false,
        };
        assert!(right, "{tile:?}: the table says {told}");
    }
}

/// Without ground in sight there is next to nothing to read, and no camera makes trouble.
#[test]
fn from_nowhere_nothing_is_read() {
    let mut choice = Choice::new(40, 12);
    let up = Camera::from_geodetic(Geodetic::from_degrees(10.0, 20.0, 5000.0), 0.0, 1.5, 0.0, 0.8);
    choice.look(&view(up, [800, 600]));
    // (No more than those that are around the viewer, of each level one: they are too large to be behind them.)
    assert!(choice.seen().len() <= 13, "{}", choice.seen().len());
    let mut below = up;
    below.pos = below.pos * 0.9;
    let nowhere = Camera { pos: DVec3::new(f64::NAN, 0.0, 0.0), ..up };
    let blind = Camera { fov_y: 0.0, ..up };
    for camera in [below, nowhere, blind] {
        choice.look(&view(camera, [800, 600]));
        assert_eq!(choice.seen().len(), 0);
    }
    choice.look(&view(Camera::from_geodetic(Geodetic::from_degrees(10.0, 20.0, 5000.0), 0.0, -1.5, 0.0, 0.8), [800, 600]));
    assert!(choice.seen().len() > 10);
    assert_eq!(choice.missing().collect::<Vec<_>>(), [Tile::whole(0)], "the whole face comes before what is in it");
    assert!(choice.seen()[0].face < FACES);
}
