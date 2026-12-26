//! The world drawn smaller than the picture and enlarged, with names as sharp as ever over it (`docs/parts/pace.md`).
//!
//! It comes apart into four statements, and each is judged by itself: the world's picture is bit for bit the one that
//! the engine draws for a target of that size; what is made of it is what the formula says; names are those of a picture
//! drawn in one pass; and it costs what it says, which is nothing at all for whoever does not ask for it.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::vulkan_trace::answers::{Report, change_reports, change_surface_capabilities};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{Engine, GpuError, Scene, Settings, SurfaceSource, build_frame_with};
use atlas_frame::{Features, Frame, FrameTarget, Layer, OutputMode, Sky, View, scale};
use atlas_gate::Heights;
use atlas_geo::{Geodetic, enu_basis, geodetic_to_ecef};
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_ground::{Ground, Maker, Surface};
use atlas_math::{DQuat, DVec3};
use atlas_measure::{AllocScope, FrameStats, heap_tracking_active};
use atlas_vk::*;
use e2e::enlarging::{Enlarged, numbers};
use e2e::failing::{command, fail_each_call};
use e2e::ground::{degree_of_mountains, whole_globe};
use e2e::land::{World, from};
use e2e::life::{SDR, above, calls, few_hills, few_names, few_stars, live, norway, shown_as};
use e2e::lines::LINES;
use e2e::northern_lights::{AIRLESS, NIGHT, PHONE, Place};
use e2e::street::{Built, in_sight};
use e2e::{Rng, decode_rgb8, engine, gpu_lock, orbit_view, surface_engine};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

const OUTPUTS: [OutputMode; 4] = [OutputMode::LinearHdr, SDR, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq];
const GLOBE: Features = Features::ALL.with(Features::SUN);
const GROUND: Features = LINES.with(Features::ICE).with(Features::ATMOSPHERE).with(Features::SUN);

/// A scale from the least to the most that is enlarged, and as often as not the most.
fn any_scale(rng: &mut Rng) -> f32 {
    rng.range(0.5, 1.0) as f32
}

/// All that a test draws, for whoever has given the engine its data.
fn fill(frame: &mut Frame, eng: &Engine, view: &View, features: Features, scale: f32, in_motion: bool) {
    let stars = features.contains(Features::STARS).then(|| (few_stars(), DQuat::IDENTITY));
    let names = features.contains(Features::NAMES).then(|| &few_names().chosen);
    let land = features.contains(Features::LAND).then(|| &World::with_lines().land);
    let scene = Scene { land, names, stars, relief: eng.relief(), moon: Some(view.sun_dir * -384_400.0e3), in_motion, ..Scene::default() };
    frame.scale = scale;
    build_frame_with(frame, view, &scene, &Settings { features, tier: 1, output: eng.output() }).expect("a frame");
}

fn frame_of(eng: &Engine, view: &View, features: Features, scale: f32) -> Frame {
    let mut frame = Frame::new();
    fill(&mut frame, eng, view, features, scale, false);
    frame
}

/// An engine that has everything.
fn full(size: (u32, u32), output: OutputMode) -> Engine {
    let mut eng = engine(size.0, size.1, output);
    eng.set_land(Some(&World::with_lines().corners)).unwrap();
    eng.set_names(Some(&few_names().words)).unwrap();
    eng.set_stars(Some(few_stars())).unwrap();
    few_hills().given_to(&mut eng);
    eng
}

/// Pictures that together have every kind of pass and of program.
fn views(size: (u32, u32)) -> [(&'static str, View, Features); 5] {
    let day = norway(0, size);
    let night = View { sun_dir: -day.sun_dir, exposure: NIGHT_EXPOSURE, ..day };
    let globe = orbit_view(20.0, 30.0, 3.0, 45.0, size.0, size.1, DVec3::new(0.3, 0.8, 0.5));
    [
        ("the globe", globe, GLOBE),
        ("the coast of Norway", View { density: 2.6, ..day }, GROUND),
        ("the coast, with hills", View { density: 2.6, ..day }, GROUND.with(Features::RELIEF)),
        ("the coast by night, with stars", night, GROUND.with(Features::STARS).with(Features::AIR_TABLE).with(Features::MOON)),
        ("areas and no lines", above(47.0, 8.0, 900_000.0, -1.3, size), Features::LAND.with(Features::ATMOSPHERE)),
    ]
}

/// The world's picture is the one that another engine draws whose target is that small, in every bit, whatever is in it
/// and whatever the target stores. What it is drawn from is what is built for a target like that, too, but for the tiles of
/// the ground, which have the detail of the picture that people see.
#[test]
fn e2e_the_world_is_what_is_drawn_in_a_picture_of_its_size() {
    let _gpu = gpu_lock();
    let size = (200, 152);
    let mut rng = Rng(0x5ca1_0001);
    let mut worlds = BTreeSet::new();
    for output in OUTPUTS {
        let mut eng = full(size, output);
        let mut small = full((8, 8), output);
        for (what, view, features) in views(size) {
            for scale in [0.9, any_scale(&mut rng), any_scale(&mut rng)] {
                let frame = frame_of(&eng, &view, features, scale);
                let [width, height] = frame.world.expect("a smaller world");
                worlds.insert([width, height]);
                eng.render(&frame).unwrap();
                let drawn = eng.world_pixels([width, height]).unwrap();

                small.resize(width, height).unwrap();
                let mut alone = frame_of(&small, &view.smaller([width, height]), features, 1.0);
                assert_eq!(alone.world, None);
                assert_eq!(alone.packets(), frame.packets(), "{what} for {output:?} at {scale}");
                assert_eq!((alone.land, alone.air, alone.moon_air), (frame.land, frame.air, frame.moon_air));
                if features.contains(Features::LAND) {
                    // The same with the tiles of the other.
                    assert!(!frame.tiles_of(Layer::Land).is_empty(), "{what}: no land in sight");
                    alone = frame_of(&eng, &view, features, scale);
                    alone.target = FrameTarget { width, height, output };
                    alone.world = None;
                }
                small.render(&alone).unwrap();
                assert!(drawn == small.pixels(), "{what} for {output:?} at {scale}, {width} x {height}: another picture");
                let first = &drawn[..eng.pixel_layout().bytes() as usize];
                assert!(drawn.chunks_exact(first.len()).any(|pixel| pixel != first), "{what}: a blank");
            }
        }
    }
    assert!(worlds.len() >= 5, "{worlds:?}");
}

/// The heights that come with the program, and a degree of finer ones in them: from 87 degrees east and 30 north, to the south.
fn mountains() -> &'static (Ground, Surface) {
    static MOUNTAINS: OnceLock<(Ground, Surface)> = OnceLock::new();
    MOUNTAINS.get_or_init(|| {
        let (ship, finer) = (whole_globe(), degree_of_mountains([87.0, 30.0]));
        let mut maker = Maker::new(3);
        for (file, levels) in [(&ship, 3..4), (&finer, 4..9)] {
            let heights = Heights::new(file, file.len() as u64, 1 << 20).expect("a file with nothing wrong in it");
            let mut way = heights.way(file);
            for tile in levels.flat_map(|level| heights.tiles(level)) {
                maker.add(tile, way.to(tile).expect("a tile with nothing wrong in it"));
            }
        }
        maker.finish().expect("some ground")
    })
}

/// The Himalaya from the plain in the south.
fn the_himalaya((width, height): (u32, u32)) -> View {
    let at = Geodetic::from_degrees(26.6, 86.6, 3100.0);
    let (eye, (east, north, up)) = (geodetic_to_ecef(at), enu_basis(at.lat, at.lon));
    let ahead = (north + east * 0.09).normalize();
    let camera = Camera::look_at(eye, eye + ahead, up, 40f64.to_radians());
    View { camera, width, height, sun_dir: (ahead * 0.98 + up * 0.2).normalize(), ..norway(0, (width, height)) }
}

/// What else a world can have: something that stands, on land with and without lines and on none, northern lights out of an image,
/// and a ground with a surface, which has a pass that counts, too.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Other {
    Street(Features),
    /// With air, or alone.
    Lights(Features),
    Mountains {
        counts: bool,
    },
}

const OTHERS: [Other; 7] = [
    Other::Street(Features::ATMOSPHERE),
    Other::Street(Features::ATMOSPHERE.with(Features::LAND)),
    Other::Street(LINES.with(Features::ATMOSPHERE)),
    Other::Lights(Features::ATMOSPHERE.with(Features::AIR_TABLE)),
    Other::Lights(Features::NONE),
    Other::Mountains { counts: false },
    Other::Mountains { counts: true },
];

impl Other {
    fn engine(self, size: (u32, u32), output: OutputMode, street: &Built) -> Engine {
        let mut eng = engine(size.0, size.1, output);
        eng.set_names(Some(&few_names().words)).unwrap();
        match self {
            Self::Mountains { counts } => {
                eng.set_ground(Some(&mountains().1)).unwrap();
                eng.count_behind_ground(counts).unwrap();
            }
            _ => {
                eng.set_land(Some(&World::with_lines().corners)).unwrap();
                eng.set_depth(true).unwrap();
                eng.set_houses(Some(&street.meshes)).unwrap();
            }
        }
        eng
    }

    /// The view of a picture, and what is on.
    fn view(self, size: (u32, u32), street: &View) -> (View, Features) {
        let view = |view: &View| View { width: size.0, height: size.1, ..*view };
        match self {
            Self::Street(features) => (view(street), features.with(Features::BUILDINGS)),
            Self::Lights(air) => {
                let north = from(66.0, 20.0, 900.0, [0.0, 8.0, 35.0], size);
                let lights = air.with(Features::AURORA).with(Features::AURORA_IMAGE);
                (View { sun_dir: -north.camera.pos.normalize(), exposure: 2.0e5, ..north }, lights)
            }
            Self::Mountains { .. } => (the_himalaya(size), Features::ALL.with(Features::GROUND)),
        }
    }

    fn frame(self, view: &View, features: Features, output: OutputMode, street: &Built, scale: f32) -> Frame {
        let mut frame = Frame::new();
        frame.scale = scale;
        let land = features.contains(Features::LAND).then(|| &World::with_lines().land);
        let scene = Scene {
            sky: Sky { kp: 8.0, seconds: 500.0 },
            land,
            names: Some(&few_names().chosen),
            houses: Some(&street.houses),
            ground: Some(&mountains().0),
            ..Scene::default()
        };
        build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output }).expect("a frame");
        let is_right = match self {
            Self::Street(features) => {
                let on_land = features.contains(Features::LAND);
                frame.deep && !frame.drawn_houses().is_empty() && (frame.draws_ground(), frame.pieces().len()) == (on_land, 0)
            }
            Self::Lights(_) => frame.aurora.is_some() && !frame.deep,
            Self::Mountains { .. } => !frame.pieces().is_empty() && !frame.deep,
        };
        assert!(is_right, "{self:?} at {scale}: another picture than it should be");
        frame
    }
}

/// The same of all that has passes of its own, or images as large as the target beside the world's: a smaller world uses a corner
/// of those. How far away things are is read there where a pixel is, so nothing of it is anywhere else.
#[test]
fn e2e_a_street_lights_and_mountains_are_drawn_in_a_picture_of_its_size() {
    let _gpu = gpu_lock();
    let size = (200, 152);
    let (street, look) = in_sight(size);
    let mut rng = Rng(0x5ca1_0006);
    for other in OTHERS {
        // (Which formats there are does not go by what is in the picture.)
        for output in [SDR, OutputMode::LinearHdr] {
            let (mut eng, mut small) = (other.engine(size, output, &street), other.engine((8, 8), output, &street));
            let (view, features) = other.view(size, &look);
            for scale in [0.9, 0.5, any_scale(&mut rng)] {
                let frame = other.frame(&view, features, output, &street, scale);
                let [width, height] = frame.world.expect("a smaller world");
                // (First one with all pixels, of which nothing may be left.)
                eng.render(&other.frame(&view, features, output, &street, 1.0)).unwrap();
                eng.render(&frame).unwrap();
                let drawn = eng.world_pixels([width, height]).unwrap();
                let mut alone = other.frame(&view, features, output, &street, scale);
                (alone.target, alone.world) = (FrameTarget { width, height, output }, None);
                small.resize(width, height).unwrap();
                small.render(&alone).unwrap();
                if matches!(other, Other::Lights(_)) {
                    // (The image of the lights has room for those of the whole picture. Where between two of its texels a pixel looks is a part
                    // of its size, and that is rounded in another way.)
                    let [here, there] = [&drawn[..], small.pixels()].map(|bytes| numbers(eng.pixel_layout(), bytes));
                    let off = here.iter().flatten().zip(there.iter().flatten()).map(|(a, b)| (a.0 - b.0).abs() / a.1.max(b.1));
                    let worst = off.fold(0.0, f64::max);
                    println!("lights for {output:?} at {scale}: {worst:.3} steps");
                    assert!(worst < 1.01, "{other:?} for {output:?} at {scale}, {width} x {height}: {worst} steps off");
                } else {
                    assert!(drawn == small.pixels(), "{other:?} for {output:?} at {scale}, {width} x {height}: another picture");
                }
                let first = &drawn[..eng.pixel_layout().bytes() as usize];
                assert!(drawn.chunks_exact(first.len()).any(|pixel| pixel != first), "{other:?}: a blank");
            }
        }
    }
}

/// A smaller world has the mountains of the picture, not those of a smaller one: piece for piece the same, so none comes or goes
/// because the scale changes. And the program that draws the world learns how wide a pixel of that is, not one of the
/// picture: whatever it leaves out because it would be finer than a pixel is as fine as what is drawn.
#[test]
fn e2e_a_smaller_world_has_the_detail_of_the_picture_and_the_pixels_of_its_own() {
    let mut rng = Rng(0x5ca1_0007);
    let (mut frames, features) = ([Frame::new(), Frame::new()], Features::ALL.with(Features::GROUND));
    let (mut all, mut others, mut of_a_small_one) = (0, 0, 0);
    let fill = |frame: &mut Frame, view: &View, scale: f32| {
        frame.scale = scale;
        let scene = Scene { ground: Some(&mountains().0), ..Scene::default() };
        build_frame_with(frame, view, &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
    };
    for n in 0..400 {
        let size = [(1080, 2400), (1440, 3120), (640, 360)][n % 3];
        // Over the part with five levels, down to cells of 300 m, and from where not all of it is as fine as it gets.
        let (lat, lon, height) = (rng.range(29.0, 30.0), rng.range(87.0, 88.0), rng.range(9.5, 13.0).exp());
        let way = [rng.range(0.0, 360.0), rng.range(-90.0, -20.0), rng.range(20.0, 70.0)];
        let (view, scale) = (from(lat, lon, height, way, size), any_scale(&mut rng));
        let [whole, smaller] = &mut frames;
        fill(whole, &view, 1.0);
        fill(smaller, &view, scale);
        let pieces = |frame: &Frame| -> BTreeSet<u32> { frame.pieces().iter().map(|piece| piece.push[3]).collect() };
        let (seen, drawn) = (pieces(whole), pieces(smaller));
        (all, others) = (all + seen.len(), others + seen.symmetric_difference(&drawn).count());
        let world = smaller.world.expect("a smaller world");
        // As wide as a pixel looks: the picture has so many of them, and the world as many fewer as it is smaller.
        let of_the_picture = 2.0 * (view.camera.fov_y * 0.5).tan() / f64::from(view.height);
        for (frame, right) in [(&*whole, of_the_picture), (&*smaller, of_the_picture / smaller.share())] {
            let push = &frame.packets()[0].push[4 * 11..];
            let told = f64::from(f32::from_ne_bytes([push[0], push[1], push[2], push[3]]));
            assert!((told / right - 1.0).abs() < 1.0e-6, "{size:?} at {scale}: a pixel is {told} wide, not {right}");
        }
        fill(whole, &view.smaller(world), 1.0);
        of_a_small_one += whole.pieces().len();
    }
    println!("{all} pieces, {others} others, {of_a_small_one} for a small picture");
    // (It shows half a pixel more at the edges.)
    assert!(all > 5_000 && others < all / 100 && of_a_small_one < all * 19 / 20);
}

/// Every pixel is the mean of the four of the world around its place, each as much as it is near, to half a step of what
/// the target stores and a 128th of what lies between those four; or as a driver has it that works that out in whole steps
/// ([`Enlarged`]). Nothing is read from beside the world, where the image still has what an earlier and larger one left.
#[test]
fn e2e_enlarging_is_the_mean_of_the_four_around_a_place() {
    let _gpu = gpu_lock();
    let mut rng = Rng(0x5ca1_0002);
    let mut wrong = Vec::new();
    for output in OUTPUTS {
        for size in [(203, 151), (120, 266)] {
            let mut eng = full(size, output);
            let [(_, globe, _), (_, coast, _), ..] = views(size);
            // First a white one as large as they get, of which nothing may be left at the edges of the others.
            let white = View { exposure: 1.0e6, ..globe };
            eng.render(&frame_of(&eng, &white, GLOBE, 0.9)).unwrap();
            let mut contrast = 0.0f64;
            for (view, features) in [(globe, GLOBE), (coast, GROUND), (globe, GLOBE), (coast, GROUND)] {
                let frame = frame_of(&eng, &view, features, rng.range(0.5, 0.85) as f32);
                let world = frame.world.expect("a smaller world");
                eng.render(&frame).unwrap();
                let enlarged = Enlarged::of(&mut eng, [size.0, size.1], world);
                contrast = contrast.max(enlarged.contrast);
                println!("{enlarged}");
                if !(enlarged.is_the_mean() || enlarged.is_so_in_steps()) {
                    wrong.push(format!("{output:?}: {enlarged}"));
                }
            }
            assert!(contrast > 100.0, "a picture that would hide a mistake");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Names are drawn over the enlarged world, as large and as sharp as over one that was not: over a world that is the same all
/// over, bit for bit the same picture. (Over any other the world shines through their edges, and is another one.)
#[test]
fn e2e_names_are_those_of_a_picture_that_is_not_enlarged() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let (mut rng, mut inked) = (Rng(0x5ca1_0003), 0);
    let down = View { density: 2.0, ..above(62.0, 8.0, 1_500_000.0, -std::f64::consts::FRAC_PI_2, size) };
    let black = View { sun_dir: -down.sun_dir, ..down };
    let white = View { exposure: 1.0e7, ..down };
    for output in OUTPUTS {
        let mut eng = full(size, output);
        // (A float target has no white.)
        for (view, what) in [(black, "black"), (white, "white")].into_iter().take(if output == OutputMode::LinearHdr { 1 } else { 2 }) {
            let mut draw = |features: Features, scale: f32| {
                let frame = frame_of(&eng, &view, features, scale);
                assert_eq!((frame.world.is_some(), frame.drawn_names().is_empty()), (scale < 1.0, !features.contains(Features::NAMES)));
                eng.render(&frame).unwrap();
                eng.pixels().to_vec()
            };
            let bare = draw(Features::NONE, 1.0);
            assert!(bare.chunks_exact(8).all(|pixels| pixels == &bare[..8]), "{output:?}: not {what} all over");
            let right = draw(Features::NAMES, 1.0);
            inked += right.chunks_exact(4).zip(bare.chunks_exact(4)).filter(|(a, b)| a != b).count();
            for scale in [0.5, 0.9, any_scale(&mut rng), any_scale(&mut rng)] {
                assert!(draw(Features::NAMES, scale) == right, "{output:?}, over {what}, at {scale}: other names");
            }
        }
    }
    assert!(inked > 2_000, "only {inked} pixels of names");
}

/// What people see is the same picture, a little less sharp: means of 8 x 8 pixels are those of a picture that is not
/// enlarged. And it is where it was, to a small part of a pixel: how far off it is follows from how much worse it fits when it is
/// moved by a whole one, to this side and to that, for near the best place the square of what lies between them is a parabola.
///
/// A picture that is less sharp seems to have moved, too, where an edge is brighter on one side: that turns with what is in it.
/// So each is drawn upside down as well. A mistake in the place is the same in both, and their mean has nothing else.
#[test]
fn e2e_an_enlarged_picture_is_where_it_was() {
    let _gpu = gpu_lock();
    let size = (320u32, 240u32);
    let mut eng = full(size, SDR);
    for (what, view, features) in views(size) {
        // (Patterns that follow the pixels are others in a smaller picture, a star is never narrower than some of them, and the
        // graticule's lines are one of them wide, whatever a pixel is.)
        let apart = [Features::DITHER, Features::AURORA, Features::STARS, Features::GRATICULE];
        let features = apart.iter().fold(features, |features, part| features.without(*part));
        let half_a_turn = DQuat::from_axis_angle(DVec3::Z, std::f64::consts::PI);
        let turned = View { camera: Camera { orient: view.camera.orient.mul(half_a_turn), ..view.camera }, ..view };
        let mut draw = |view: &View, scale: f32| {
            let frame = frame_of(&eng, view, features, scale);
            eng.render(&frame).unwrap();
            decode_rgb8(eng.pixel_layout(), eng.pixels())
        };
        let whole = [view, turned].map(|view| draw(&view, 1.0));
        for scale in [0.9, 0.7, 0.5] {
            let [upright, turned] = [0, 1].map(|way| {
                let (found, whole) = (draw(&[view, turned][way], scale), &whole[way]);
                // The mean square of what lies between the means, for the picture moved like that.
                let apart = |[right, down]: [i32; 2]| {
                    let mean = |of: &[[u8; 3]], x: i32, y: i32, c: usize| {
                        (0..64).map(|k| f64::from(of[((y + k / 8) * size.0 as i32 + x + k % 8) as usize][c])).sum::<f64>() / 64.0
                    };
                    let places = (1..size.1 as i32 / 8 - 1).flat_map(|y| (1..size.0 as i32 / 8 - 1).map(move |x| (8 * x, 8 * y)));
                    let squares: Vec<f64> = places
                        .flat_map(|(x, y)| [0, 1, 2].map(|c| (mean(&found, x + right, y + down, c) - mean(whole, x, y, c)).powi(2)))
                        .collect();
                    squares.iter().sum::<f64>() / squares.len() as f64
                };
                let here = apart([0, 0]);
                let beside = [[1, 0], [0, 1]].map(|[right, down]| {
                    let [there, back] = [apart([right, down]), apart([-right, -down])];
                    (back - there) / (2.0 * (there + back - 2.0 * here))
                });
                (here.sqrt(), apart([1, 1]).sqrt(), beside)
            });
            let beside = [0, 1].map(|axis| (upright.2[axis] + turned.2[axis]) / 2.0);
            println!("{what} at {scale}: {beside:.3?} pixels beside its place, {upright:.3?}, {turned:.3?}");
            assert!(beside.iter().all(|beside| beside.abs() < 0.05), "{what} at {scale}: not in its place");
            // (Moved by a pixel to the right and down it is 1.6 to 4.6 steps apart.)
            for (here, moved, _) in [upright, turned] {
                assert!(here < 0.5 * moved, "{what} at {scale}: {here} steps apart");
            }
        }
    }
}

/// A surface that is as large as this says.
static SIDES: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

fn set_window((width, height): (u32, u32)) {
    SIDES[0].store(width, Ordering::Relaxed);
    SIDES[1].store(height, Ordering::Relaxed);
}

fn window() -> impl Sized {
    change_surface_capabilities(|c| {
        let [width, height] = [0, 1].map(|side| SIDES[side].load(Ordering::Relaxed));
        c.currentExtent = VkExtent2D { width, height };
    })
}

/// Northern lights of a smaller world come out of the image that the whole picture has. That is as large as the picture needs one,
/// so that another scale makes no other; how much of it is drawn on goes by the world. And whether they come out of it at all goes by the
/// picture, for a scale should not change the program: from close by they do, and from afar on PowerVR's GPUs alone, which draw them
/// wrongly where every pixel works out its own (docs/DRIVERS.md). There they do so at any scale.
#[test]
fn e2e_a_smaller_world_has_its_northern_lights_out_of_the_same_image() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let near = Place { height: 400.0e3, colat: 40.0, aside: 0.0, above: 0.02 }.view(size, PHONE);
    let afar = Place { height: 40.0e6, colat: 60.0, aside: 0.0, above: -0.05 }.view(size, PHONE);
    for (vendor, is_always) in [(0x1010, true), (0x13b5, false)] {
        let _driver = change_reports(move |report| {
            if let Report::Device(device) = report {
                device.vendorID = vendor;
            }
        });
        let (mut eng, mut small) = (engine(size.0, size.1, SDR), engine(8, 8, SDR));
        for (lights, is_near) in [NIGHT, AIRLESS].into_iter().flat_map(|lights| [(lights, true), (lights, false)]) {
            let (view, features) = (if is_near { &near } else { &afar }, eng.parts(lights, true));
            let mut frame = Frame::new();
            for scale in [1.0, 0.9, 0.5, 0.7, 0.5] {
                let what = format!("{lights:?}, near: {is_near}, at {scale}, maker {vendor:#x}");
                let scene = Scene { sky: Sky { kp: 6.0, seconds: 300.0 }, moon: Some(view.sun_dir * -384_400.0e3), ..Scene::default() };
                frame.scale = scale;
                build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
                let world = frame.world_size();
                assert_eq!(world == [size.0, size.1], scale == 1.0, "{what}");
                let has_image = atlas_globe::reads_aurora(&frame.packets()[0].key);
                assert_eq!([has_image, frame.aurora.is_some()], [is_near || is_always; 2], "{what}");
                if let Some(aurora) = &frame.aurora {
                    assert_eq!(atlas_globe::aurora::check(aurora, world), Ok(()), "{what}: more texels than such a world needs");
                }
                let made = calls(|| assert!(eng.render(&frame).unwrap().draw_calls > 0));
                let made = made.iter().filter(|(name, _)| *name == "vkCreateImage").count();
                assert!(made == 0 || [1.0, 0.9].contains(&scale), "{what}: another image");
                if scale < 1.0 {
                    let drawn = eng.world_pixels(world).unwrap();
                    (frame.target, frame.world) = (FrameTarget { width: world[0], height: world[1], output: SDR }, None);
                    small.resize(world[0], world[1]).unwrap();
                    small.render(&frame).unwrap();
                    let most = drawn.iter().zip(small.pixels()).map(|(a, b)| a.abs_diff(*b)).max();
                    assert!(most <= Some(1), "{what}: up to {most:?} steps from the picture of that size");
                }
            }
        }
    }
}

/// Whatever the scale, and however it changes from one picture to the next: once everything has been drawn once, hundreds of
/// pictures make no Vulkan object, destroy none, write no descriptor and allocate nothing.
#[test]
fn e2e_another_scale_makes_nothing() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let _window = window();
    let size = (128, 96);
    set_window(size);
    let mut eng = surface_engine(size.0, size.1, SDR);
    eng.set_land(Some(&World::with_lines().corners)).unwrap();
    eng.set_names(Some(&few_names().words)).unwrap();
    eng.set_depth(true).unwrap();
    let mut frame = Frame::new();
    let kinds = [Features::ATMOSPHERE, LINES.with(Features::NAMES), Features::LAND];
    for (features, deep) in kinds.into_iter().flat_map(|features| [(features, false), (features, true)]) {
        for scale in [1.0, 0.9] {
            fill(&mut frame, &eng, &norway(0, size), features, scale, true);
            frame.deep = deep;
            assert_eq!(eng.render(&frame).unwrap().presents, 1);
        }
    }
    let there = live(&eng);
    let (mut rng, mut worlds) = (Rng(0x5ca1_0004), BTreeSet::new());
    let told = calls(|| {
        for n in 0..500 {
            // Slowly, as a controller does it, at once, and back to all pixels.
            let scale = if n % 10 == 9 { 1.0 } else { [any_scale(&mut rng), 1.0 - n as f32 / 1_000.0][n as usize % 2] };
            let scope = AllocScope::begin();
            fill(&mut frame, &eng, &norway(n % 7, size), kinds[n as usize % 3], scale, true);
            frame.deep = n % 4 > 1; // something stands there
            let stats = eng.render(&frame).unwrap();
            assert_eq!((stats.presents, stats.pipelines_created, stats.heap_allocs, scope.allocs()), (1, 0, 0, 0), "picture {n}");
            worlds.insert(frame.world);
        }
    });
    assert_eq!(live(&eng), there);
    assert!(worlds.len() >= 4 && worlds.contains(&None), "{worlds:?}");
    let made = ["vkCreate", "vkDestroy", "vkAllocate", "vkFree", "vkUpdate", "vkBind"];
    let made: Vec<_> = told.iter().filter(|(name, _)| made.iter().any(|begin| name.starts_with(begin))).collect();
    assert!(made.is_empty(), "{made:?}");
}

/// A smaller world is drawn to its own image together with those of the land, of depth or of the ground's surface. What binds them goes
/// when one of them does. A picture need not show it if something stays, for memory that nobody has any more often holds what it held.
/// So this counts, in a fixed order: as many framebuffers go as were made since that came. (`e2e_an_enlarged_world_lives_through_everything`
/// has the pictures, in every order.)
#[test]
fn e2e_what_draws_a_smaller_world_goes_with_what_it_draws_to() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let (land, (ground, surface)) = (&World::with_lines().corners, mountains());
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_depth(true).unwrap();
    // Every way to draw with these parts on the ground, first with all pixels, so that whatever the engine itself needs for it is there.
    // Then with fewer, for each of which there is one framebuffer more.
    let draws = |eng: &mut Engine, parts: &[Features], deep: &[bool]| {
        for scale in [1.0, 0.6] {
            let told = calls(|| {
                for (parts, deep) in parts.iter().flat_map(|parts| deep.iter().map(move |deep| (*parts, *deep))) {
                    let mut frame = frame_of(eng, &norway(0, size), parts, scale);
                    frame.deep = deep;
                    eng.render(&frame).unwrap();
                }
            });
            let made = told.iter().find(|(name, _)| *name == "vkCreateFramebuffer").map_or(0, |(_, count)| *count);
            assert!(scale == 1.0 || made == (parts.len() * deep.len()) as u64, "{made} for a smaller world");
        }
    };
    let on_land = [Features::LAND, LINES];
    // (What a world without anything has stays: it draws to nothing else.)
    draws(&mut eng, &[Features::ATMOSPHERE], &[false]);
    let mut goes = |what: &str, happens: &mut dyn FnMut(&mut Engine)| {
        let told = calls(|| happens(&mut eng));
        let count = |command: &str| told.iter().find(|(name, _)| *name == command).map_or(0, |(_, count)| *count);
        let (made, gone) = (count("vkCreateFramebuffer"), count("vkDestroyFramebuffer"));
        assert!(made > 0 && made == gone, "{what}: {made} framebuffers were made, and {gone} have gone with it");
    };
    goes("the land", &mut |eng| {
        eng.set_land(Some(land)).unwrap();
        draws(eng, &on_land, &[false]);
        eng.set_land(None).unwrap();
    });
    goes("depth, that is switched off", &mut |eng| {
        draws(eng, &[Features::ATMOSPHERE], &[true]);
        eng.set_depth(false).unwrap();
        eng.set_depth(true).unwrap();
    });
    goes("the land, and then depth", &mut |eng| {
        eng.set_land(Some(land)).unwrap();
        draws(eng, &on_land, &[false, true]);
        eng.set_land(None).unwrap();
        eng.set_depth(false).unwrap();
        eng.set_depth(true).unwrap();
    });
    goes("depth, and then the land", &mut |eng| {
        eng.set_land(Some(land)).unwrap();
        draws(eng, &on_land, &[false, true]);
        eng.set_depth(false).unwrap();
        eng.set_land(None).unwrap();
        eng.set_depth(true).unwrap();
    });
    goes("depth that nobody has needed for long", &mut |eng| {
        draws(eng, &[Features::ATMOSPHERE], &[true]);
        for _ in 0..70 {
            eng.render(&frame_of(eng, &norway(0, size), Features::ATMOSPHERE, 0.6)).unwrap();
        }
    });
    goes("the ground's surface, counted and not", &mut |eng| {
        eng.set_ground(Some(surface)).unwrap();
        for counts in [false, true, false] {
            eng.count_behind_ground(counts).unwrap();
            for scale in [1.0, 0.6] {
                let mut frame = Frame::new();
                frame.scale = scale;
                let features = Features::ATMOSPHERE.with(Features::GROUND);
                let scene = Scene { ground: Some(ground), ..Scene::default() };
                build_frame_with(&mut frame, &the_himalaya(size), &scene, &Settings { features, tier: 1, output: SDR }).unwrap();
                assert!(!frame.pieces().is_empty() && frame.world.is_some() == (scale < 1.0));
                eng.render(&frame).unwrap();
            }
        }
        eng.set_ground(None).unwrap();
    });
}

/// What it takes: an image as large as the picture, once and for all, and for each picture a pass more, with one
/// triangle and 16 bytes. The world itself costs its own pixels, and no program is made for it that was there.
#[test]
fn e2e_an_enlarged_world_costs_what_it_says() {
    let _gpu = gpu_lock();
    let size = (640, 360);
    let mut eng = full(size, SDR);
    let features = GROUND.with(Features::NAMES);
    // The same frame as large as the picture, so that both have the same tiles.
    let mut whole = frame_of(&eng, &norway(0, size), features, 0.7);
    whole.world = None;
    let plain = |stats: &FrameStats| [stats.passes, stats.draw_calls, stats.vertices, stats.pipeline_binds, stats.push_constant_bytes];
    eng.render(&whole).unwrap();
    let (before, there) = (eng.render(&whole).unwrap(), live(&eng));

    // The program that enlarges, and the one that draws names in a pass without land.
    let frame = frame_of(&eng, &norway(0, size), features, 0.7);
    assert_eq!(frame.world, Some([464, 256]));
    assert_eq!(eng.render(&frame).unwrap().pipelines_created, 2);
    let (stats, with) = (eng.render(&frame).unwrap(), live(&eng));
    // As large as the picture, for the depth and the samples that a world is drawn with as well are as large.
    let bytes = with.live_bytes - there.live_bytes;
    let image = 4 * u64::from(size.0) * u64::from(size.1);
    assert!((image..image + 128 * 1024).contains(&bytes), "{bytes} bytes for an image of {image}");
    assert_eq!(with.live_allocations - there.live_allocations, 1);
    // The image and how it is looked at; how it is read: a sampler, a kind of set, a pool of them and a layout; a pass with what it
    // draws to; and two programs.
    assert_eq!(with.live_objects - there.live_objects, 2 + 4 + 2 + 2);
    // Every other kind of frame has a pass of its own, once: here without lines, and with nothing on the ground.
    for (n, features) in [(1, Features::LAND), (2, Features::NONE), (2, Features::LAND), (2, features)] {
        let frame = frame_of(&eng, &norway(0, size), features, 0.5);
        eng.render(&frame).unwrap();
        assert_eq!(live(&eng).live_allocations, with.live_allocations);
        let programs = eng.render(&frame).unwrap().pipelines_created;
        assert_eq!(programs, 0);
        // (And the program for the ground, which it would have without a smaller world, too.)
        assert_eq!(live(&eng).live_objects - with.live_objects, 3 * n, "{features:?}");
    }

    let more = [0, 1, 2, 3, 4].map(|k| plain(&stats)[k] as i64 - plain(&before)[k] as i64);
    assert_eq!(more, [1, 1, 3, 1, 16]);
    assert_eq!(stats.push_constant_bytes, frame.push_bytes());
    let pixels = |[width, height]: [u32; 2]| u64::from(width) * u64::from(height);
    let layers = before.shaded_pixels / pixels([640, 360]);
    assert_eq!(stats.shaded_pixels, layers * pixels([464, 256]) + pixels([640, 360]));
    assert_eq!((stats.upload_bytes, stats.heap_allocs), (0, 0));
}

/// The image is as large as the picture, and nobody needs it where all pixels are drawn. So it goes after 600 frames of those, and what
/// draws to it. The program that enlarges stays, for that takes the longest to make. The next smaller world makes the image anew, and is the same.
#[test]
fn e2e_the_image_of_the_world_goes_when_nobody_enlarges() {
    let _gpu = gpu_lock();
    let size = (64, 48);
    let mut eng = full(size, SDR);
    // (The many pictures have nothing in them but the Earth, so that nobody waits long for them.)
    let [small, plain] = [(LINES, 0.6), (Features::NONE, 1.0)].map(|(features, scale)| frame_of(&eng, &norway(0, size), features, scale));
    for features in [LINES, Features::NONE] {
        eng.render(&frame_of(&eng, &norway(0, size), features, 1.0)).unwrap();
    }
    let never = live(&eng);
    eng.render(&small).unwrap();
    let (right, with) = (eng.pixels().to_vec(), live(&eng));
    for _ in 0..600 {
        eng.render(&plain).unwrap();
    }
    assert_eq!(live(&eng), with, "gone too soon");
    eng.render(&plain).unwrap();
    // What stays: how the image is read, a sampler, a kind of set, a pool of them and a layout; and the program.
    let left = live(&eng);
    assert_eq!((left.live_bytes, left.live_allocations), (never.live_bytes, never.live_allocations));
    assert_eq!(left.live_objects - never.live_objects, 5);
    assert_eq!(eng.render(&small).unwrap().pipelines_created, 0);
    assert!(eng.pixels() == right && live(&eng) == with, "another picture out of another image");
}

/// All that the driver is told about a picture, but for how much time is left to wait.
fn told(eng: &mut Engine, frame: &Frame) -> Vec<String> {
    let journal = journal::record();
    eng.render(frame).unwrap();
    let without_time = |line: String| match command(&line) {
        "vkWaitForFences" => line.rsplit_once(", ").expect("a time").0.to_string(),
        _ => line,
    };
    journal.take().into_iter().map(without_time).collect()
}

/// Who draws the world as large as the picture has nothing of all this: no object, no byte and no word more to the driver, be it
/// that nobody has asked for less yet, or that somebody did before.
#[test]
fn e2e_a_world_that_is_not_enlarged_costs_nothing() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    for (what, view, features) in views(size) {
        let features = features.with(Features::NAMES);
        let mut eng = full(size, SDR);
        let frames = [1.0, 1.5, f32::NAN].map(|scale| frame_of(&eng, &view, features, scale));
        for frame in &frames {
            assert_eq!((frame.world, frame.packets()), (None, frames[0].packets()), "{what}");
        }
        eng.render(&frames[0]).unwrap();
        let (never, there) = (told(&mut eng, &frames[0]), live(&eng));
        assert_eq!(never.iter().filter(|line| command(line) == "vkCmdBeginRenderPass").count(), 1, "{what}");
        assert_eq!(told(&mut eng, &frames[1]), never, "{what}");
        assert_eq!(live(&eng), there, "{what}");
        let right = eng.pixels().to_vec();

        // The first that is enlarged makes all of it, so none of it was there. (This looked for its names in what the driver had
        // been told until then. No name is in that, so it could not fail.)
        let smaller = frame_of(&eng, &view, features, 0.6);
        let made = told(&mut eng, &smaller);
        for command_of_it in ["vkCreateImage", "vkCreateSampler", "vkCreateDescriptorPool", "vkCreateFramebuffer"] {
            assert_eq!(made.iter().filter(|line| command(line) == command_of_it).count(), 1, "{what}: {command_of_it}");
        }
        assert!(live(&eng).live_objects > there.live_objects, "{what}");
        assert_eq!(told(&mut eng, &frames[0]), never, "{what}, after one that was enlarged");
        assert!(eng.pixels() == right, "{what}, after one that was enlarged");
    }
}

/// Whatever of it cannot be made, that picture is refused and nothing is left of the attempt; one that is not enlarged is drawn,
/// and the next attempt works.
#[test]
fn e2e_whoever_cannot_enlarge_draws_as_before() {
    let _gpu = gpu_lock();
    let size = (96, 64);
    let world = World::with_lines();
    let picture = |eng: &Engine, scale: f32| frame_of(eng, &norway(0, size), LINES, scale);
    let start = || {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_land(Some(&world.corners)).unwrap();
        eng.render(&picture(&eng, 1.0)).unwrap();
        eng
    };
    let mut eng = start();
    let whole = eng.pixels().to_vec();
    eng.render(&picture(&eng, 0.6)).unwrap();
    let right = eng.pixels().to_vec();
    assert!(whole != right);
    drop(eng);
    let refused = Cell::new(0);
    let failed = fail_each_call("an enlarged world", |journal, failing| {
        let mut eng = start();
        let (before, there) = (journal.take(), live(&eng));
        let result = eng.render(&picture(&eng, 0.6));
        let calls = [before, journal.take()];
        let Some(line) = failing else {
            result.expect("an enlarged world");
            return calls;
        };
        if !["vkCreate", "vkAllocate", "vkBind", "vkGet"].iter().any(|begin| line.starts_with(begin)) {
            // Not of what this is about: any frame ends an engine like that.
            assert!(result.is_err(), "went on without {line}");
            return calls;
        }
        assert_eq!(result.err(), Some(GpuError::NoSmallerWorld), "{line}");
        // (What was there as a whole could once stay for the next one, up to the image with its 4 bytes a pixel. But a GPU
        // that has just refused something has no memory to give to what nobody draws with.)
        let left = (live(&eng).live_allocations - there.live_allocations, live(&eng).live_objects - there.live_objects);
        assert_eq!(left, (0, 0), "{line}: a part is left");
        eng.render(&picture(&eng, 1.0)).unwrap_or_else(|e| panic!("{e} as large as the picture, after {line}"));
        assert!(eng.pixels() == whole, "another picture after {line}");
        eng.render(&picture(&eng, 0.6)).unwrap_or_else(|e| panic!("{e} after {line}"));
        assert!(eng.pixels() == right, "another enlarged picture after {line}");
        refused.set(refused.get() + 1);
        calls
    });
    assert!(refused.get() >= 18 && failed > refused.get(), "{failed} calls were made to fail, {} of them for this", refused.get());
}

/// A device that cannot read this format between two pixels draws everything as large as the picture, and says so each time that
/// it is asked for something else. (Of the formats of this engine Vulkan leaves that open for one.)
#[test]
fn e2e_a_format_that_cannot_be_read_between_pixels_is_not_enlarged() {
    let _gpu = gpu_lock();
    let _reports = change_reports(|report| {
        if let Report::Format(_, props) = report {
            props.optimalTilingFeatures &= !VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT;
        }
    });
    let size = (96, 64);
    let mut eng = engine(size.0, size.1, SDR);
    let mut there = live(&eng);
    for _ in 0..2 {
        assert_eq!(eng.render(&frame_of(&eng, &norway(0, size), GLOBE, 0.6)).err(), Some(GpuError::NoSmallerWorld));
        assert_eq!(live(&eng), there);
        eng.render(&frame_of(&eng, &norway(0, size), Features::NONE, 1.0)).unwrap();
        // (What draws the globe is there now.)
        eng.resize(size.0, size.1).unwrap();
        there = live(&eng);
    }
}

/// A world that whoever builds frames by hand has made up is refused, if it is not one for which there is room: nothing is drawn
/// beside an image, and nothing divided by nothing.
#[test]
fn e2e_a_world_without_room_is_refused() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut eng = full(size, SDR);
    let mut frame = frame_of(&eng, &norway(0, size), GROUND, 0.7);
    let room = scale::room([160, 120]);
    for world in [[0, 50], [50, 0], [0, 0], [room[0] + 1, 10], [10, room[1] + 1], [160, 120], [u32::MAX; 2]] {
        frame.world = Some(world);
        assert!(matches!(eng.render(&frame).err(), Some(GpuError::InvalidArgument(_))), "{world:?}");
    }
    // Any other is drawn, whoever thought of it.
    for world in [room, [1, 1], [1, room[1]], [33, 57]] {
        frame.world = Some(world);
        eng.render(&frame).unwrap_or_else(|e| panic!("{e} for {world:?}"));
    }
}

/// It goes with everything that has a size, and comes back with the next picture that asks for it: in a window that gets
/// another size, without its surface, on one with another format; with land or mountains that come and go while pictures are in
/// flight; with depth that is taken away, or that rests because nothing has stood for a while; and with mountains behind
/// which something is counted. Whatever has been before, each picture is that of an engine that has just begun.
#[test]
fn e2e_an_enlarged_world_lives_through_everything() {
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
    enum On {
        Nothing,
        Land,
        Mountains,
    }
    static FORMAT: AtomicU32 = AtomicU32::new(0);
    let _gpu = gpu_lock();
    let _window = window();
    FORMAT.store(VK_FORMAT_B8G8R8A8_UNORM, Ordering::Relaxed);
    let _formats = change_reports(|report| {
        if let Report::SurfaceFormats(formats) = report {
            *formats = vec![VkSurfaceFormatKHR { format: FORMAT.load(Ordering::Relaxed), colorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR }];
        }
    });
    let (world, (ground, surface)) = (World::with_lines(), mountains());
    let features = LINES.with(Features::NAMES);
    let picture = |eng: &Engine, on: On, scale: f32, deep: bool| {
        let mut frame = match on {
            On::Nothing => frame_of(eng, &norway(0, eng.size()), GLOBE, scale),
            On::Land => frame_of(eng, &norway(0, eng.size()), features, scale),
            On::Mountains => {
                let mut frame = Frame::new();
                frame.scale = scale;
                let scene = Scene { ground: Some(ground), names: Some(&few_names().chosen), ..Scene::default() };
                let features = GLOBE.with(Features::GROUND).with(Features::NAMES);
                build_frame_with(&mut frame, &the_himalaya(eng.size()), &scene, &Settings { features, tier: 1, output: SDR }).unwrap();
                frame
            }
        };
        assert_eq!((frame.world.is_some(), frame.pieces().is_empty()), (scale < 1.0, on != On::Mountains));
        frame.deep = deep;
        frame
    };
    let give = |eng: &mut Engine, on: On| {
        // (Never both at once.)
        eng.set_land(None).unwrap();
        eng.set_ground((on == On::Mountains).then_some(surface)).unwrap();
        eng.set_land((on == On::Land).then_some(&world.corners)).unwrap();
    };
    // All kinds of pictures, and which of them an engine can draw that has this, and depth or none.
    let kinds = [On::Nothing, On::Land, On::Mountains].into_iter().flat_map(|on| [(on, 0.6, false), (on, 1.0, false), (on, 0.8, true)]);
    let kinds: Vec<(On, f32, bool)> = kinds.filter(|(on, _, deep)| !(*deep && *on == On::Mountains)).collect();
    let draws = |on: On, has_depth: bool, kind: &(On, f32, bool)| (kind.0 == on || kind.0 == On::Nothing) && (has_depth || !kind.2);
    let right = |size: (u32, u32), kind: &(On, f32, bool)| {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_names(Some(&few_names().words)).unwrap();
        eng.set_depth(true).unwrap();
        give(&mut eng, kind.0);
        eng.render(&picture(&eng, kind.0, kind.1, kind.2)).unwrap();
        decode_rgb8(eng.pixel_layout(), eng.pixels())
    };
    let [first, second] = [(160, 120), (120, 176)];
    let expected = [first, second].map(|size| kinds.iter().map(|kind| right(size, kind)).collect::<Vec<_>>());
    set_window(first);
    let mut eng = surface_engine(first.0, first.1, SDR);
    eng.set_names(Some(&few_names().words)).unwrap();
    let mut rng = Rng(0x5ca1_0005);
    let (mut on, mut has_depth, mut counts) = (On::Nothing, false, false);
    let mut seen = BTreeSet::new();
    for step in 0..60 {
        let event = rng.next_u64() % 9;
        match event {
            0 => {
                set_window(if eng.size() == first { second } else { first });
                eng.resize(1, 1).unwrap();
            }
            1 | 2 => {
                // (Frames in flight draw with what is there now. They are waited for, or it is not touched.)
                on = [On::Nothing, On::Land, On::Mountains][(on as usize + event as usize) % 3];
                give(&mut eng, on);
                counts = false;
            }
            3 => {
                eng.detach_surface().unwrap();
                eng.attach_surface(SurfaceSource::HEADLESS).unwrap();
            }
            4 => {
                let other = if FORMAT.load(Ordering::Relaxed) == VK_FORMAT_B8G8R8A8_UNORM {
                    VK_FORMAT_R8G8B8A8_UNORM
                } else {
                    VK_FORMAT_B8G8R8A8_UNORM
                };
                FORMAT.store(other, Ordering::Relaxed);
                eng.attach_surface(SurfaceSource::HEADLESS).unwrap();
            }
            5 | 6 => {
                has_depth = !has_depth;
                eng.set_depth(has_depth).unwrap();
            }
            7 => {
                // (Without mountains nobody hears of it.)
                counts = !counts;
                eng.count_behind_ground(counts).unwrap();
            }
            _ => {
                let before = live(&eng).live_allocations;
                for _ in 0..70 {
                    assert_eq!(eng.render(&picture(&eng, On::Nothing, 0.5, false)).unwrap().presents, 1);
                }
                let after = live(&eng).live_allocations;
                assert!(after <= before + 1, "step {step}: {after} images and buffers after {before}, and nothing stands there");
            }
        }
        seen.insert((event, on, has_depth));
        let expected = &expected[usize::from(eng.size() != first)];
        // (Beginning with another one each time.)
        for n in 0..kinds.len() {
            let n = (n + step) % kinds.len();
            let kind = &kinds[n];
            if draws(on, has_depth, kind) {
                let shown = shown_as(&mut eng, |eng| picture(eng, kind.0, kind.1, kind.2));
                assert!(shown == expected[n], "step {step}, after {event}: {kind:?}");
            }
        }
        // Some that nobody waits for.
        for kind in kinds.iter().filter(|kind| draws(on, has_depth, kind)).take(rng.next_u64() as usize % 4) {
            assert_eq!(eng.render(&picture(&eng, kind.0, kind.1, kind.2)).unwrap().presents, 1, "step {step}");
        }
    }
    assert!(seen.len() >= 25, "{seen:?}");
}
