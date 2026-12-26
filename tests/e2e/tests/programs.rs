//! What the driver is given to compile: the parts that are on, and nothing of
//! the others (`atlas_spirv`, `docs/parts/spirv.md`). The programs are looked at
//! on their way into the driver.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::shaders_gen::{ENLARGE_FRAG, ENLARGE_VERT};
use atlas_engine::vulkan_trace::answers::change_programs;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::Geodetic;
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_globe::points::{Light, Stars};
use atlas_globe::shaders_gen::{AIR_TABLE_FRAG, AIR_TABLE_VERT, GLOBE_FRAG, GLOBE_VERT};
use atlas_globe::{MAX_TIER, pipeline_key};
use atlas_ground::shaders_gen::{GROUND_FRAG, GROUND_VERT};
use atlas_houses::shaders_gen::{HOUSE_FRAG, HOUSE_VERT};
use atlas_land::paint;
use atlas_land::shaders_gen::{COVER_FRAG, COVER_VERT, LAND_VERT, LINE_FRAG, LINE_VERT};
use atlas_math::{DQuat, DVec3};
use atlas_names::shaders_gen::{NAME_FRAG, NAME_TURNED_FRAG, NAME_TURNED_VERT, NAME_VERT};
use e2e::ground::{degree_of_mountains, with_a_degree};
use e2e::land::{World, turned};
use e2e::life::{covered, few_hills, few_names, few_patches, norway};
use e2e::northern_lights::{AIRLESS, NIGHT, PHONE, Place};
use e2e::panel_gen::{PANEL_FRAG, PANEL_VERT};
use e2e::photos::Photos;
use e2e::sky::stars_of;
use e2e::spirv::{Module, op};
use e2e::{Rng, SUN, gpu_lock};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

/// The parts, and the specialization constant that switches each of them. (Lakes have none: they
/// take away from the land before the globe looks at it. And stars have one in the vertex shader only,
/// [`F_STARS`]: to a pixel they are what planets are. Roads have one too, [`F_ROADS`], and what covers the ground has, [`F_COVER`]:
/// each of these has a test of its own.)
const PARTS: [(Features, u32); 12] = [
    (Features::ATMOSPHERE, 0),
    (Features::GRATICULE, 1),
    (Features::AURORA, 5),
    (Features::DITHER, 7),
    (Features::SUN, 8),
    (Features::LAND, 10),
    (Features::ICE, 11),
    (Features::RIVERS, 12),
    (Features::BORDERS, 13),
    (Features::MOON, 14),
    (Features::PLANETS, 15),
    (Features::RELIEF, 18),
];
const F_STARS: u32 = 17;
/// The atmosphere has one more: whether it comes out of a table.
const F_AIR_TABLE: u32 = 21;
/// And the aurora: whether a pixel reads it out of an image, or a program fills that. 0 where every
/// pixel works out its own.
const AURORA_IMAGE: u32 = 22;
/// Whether the ground has a surface. The pictures here have none, but for one test at the end.
const F_GROUND: u32 = 23;
const LINES: Features = Features::RIVERS.with(Features::BORDERS);
const POINTS_AND_MOON: Features = Features::MOON.with(Features::PLANETS);
const F_ROADS: u32 = 20;
const F_COVER: u32 = 24;
/// And whether that has the colours of photos.
const F_PHOTOS: u32 = 25;
/// Those that are on the land, and nothing without it.
const ON_LAND: [Features; 3] = [Features::ICE, Features::RIVERS, Features::BORDERS];
const SUN_STEPS: u32 = 3;
const OUTPUT_MODE: u32 = 4;
/// Where a program keeps what it is connected with, but for buffers, and where it keeps those (storage
/// classes).
const UNIFORM_CONSTANT: u32 = 0;
const UNIFORM: u32 = 2;
const STORAGE_BUFFER: u32 = 12;
const OUTPUTS: [OutputMode; 4] = [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::Hdr10Pq, OutputMode::SdrSrgb10];
const SIZE: (u32, u32) = (192, 128);

/// Every set of parts, but for ice, rivers and borders without the land that they would be on: that
/// is the set without them (`e2e_lakes_or_ice_that_are_off_are_not_there`, and the same for lines).
fn sets() -> impl Iterator<Item = Features> {
    let all = (0..1 << PARTS.len()).map(|set| {
        let on = PARTS.iter().enumerate().filter(|(n, _)| set >> n & 1 == 1);
        on.fold(Features::NONE, |features, (_, (part, _))| features.with(*part))
    });
    all.filter(|features| features.contains(Features::LAND) || !ON_LAND.iter().any(|part| features.contains(*part)))
}

/// One that has everything a frame may ask for, whatever is on.
fn engine(output: OutputMode) -> Engine {
    let mut engine = e2e::engine(SIZE.0, SIZE.1, output);
    engine.set_land(Some(&World::with_lines().corners)).unwrap();
    engine.set_stars(Some(stars())).unwrap();
    few_hills().given_to(&mut engine);
    engine
}

/// Some all around, by the axes of the Earth. By day nobody would see them if they were not as bright as a
/// thousandth of the sun.
fn stars() -> &'static Stars {
    static STARS: OnceLock<Stars> = OnceLock::new();
    STARS.get_or_init(|| {
        let mut rng = Rng(1922);
        stars_of(&(0..88).map(|_| Light { direction: rng.direction(), light: 0.001, color: [100, 90, 80] }).collect::<Vec<_>>())
    })
}

/// Northern Norway from 300 km up, or Alaska if there are to be lines: at night, when an
/// aurora shows, or by day, when all else does, the sun over the horizon included.
fn frame(night: bool, features: Features, tier: u8, output: OutputMode) -> Frame {
    frame_over(if has_lines(features) { ALASKA } else { NORWAY }, night, features, tier, output)
}

fn has_lines(features: Features) -> bool {
    features.contains(Features::RIVERS) || features.contains(Features::BORDERS)
}

/// Where a picture is taken from: there is little ice in that of Norway, and much in the others.
/// Alaska has rivers too, and the border with Canada.
const NORWAY: [f64; 2] = [69.6, 19.0];
const SVALBARD: [f64; 2] = [75.0, 14.0];
const ALASKA: [f64; 2] = [59.0, -142.5];

fn frame_over(place: [f64; 2], night: bool, features: Features, tier: u8, output: OutputMode) -> Frame {
    frame_with(World::with_lines(), place, night, features, tier, output)
}

fn frame_with(world: &World, [lat, lon]: [f64; 2], night: bool, features: Features, tier: u8, output: OutputMode) -> Frame {
    let camera = Camera::from_geodetic(Geodetic::from_degrees(lat, lon, 300_000.0), 0.3, -0.35, 0.0, 1.2);
    let up = camera.pos.normalize();
    let east = DVec3::Z.cross(up).normalize();
    let over_the_horizon = camera.forward() + camera.up() * 0.5;
    let ahead = over_the_horizon + camera.right() * 0.6;
    // (To the left of the sun, so that both show.)
    let moon = Some(camera.pos + (over_the_horizon - camera.right() * 0.3).normalize() * 384_400.0e3);
    // (Between them. It is as bright as a hundredth of the sun, or nobody would see it by day.)
    let planets = [Light { direction: (over_the_horizon + camera.right() * 0.2).normalize(), light: 0.01, color: [146, 92, 42] }];
    let (sun_dir, exposure) = if night { (east - up * 0.5, NIGHT_EXPOSURE) } else { (ahead, 1.0) };
    let view = View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir: sun_dir.normalize(), sun_illuminance: SUN, exposure };
    let mut frame = Frame::new();
    let (sky, land) = (Sky { kp: 5.0, seconds: 40.0 }, Some(&world.land));
    let stars = Some((stars(), DQuat::IDENTITY));
    let relief = atlas_relief::side(few_hills().levels());
    let scene = Scene { sky, land, moon, planets: &planets, stars, relief, ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier, output }).unwrap();
    frame
}

/// The programs the driver gets while `f` runs.
fn handed_over(f: impl FnOnce()) -> Vec<Vec<u32>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let programs = seen.clone();
    let _watching = change_programs(move |program| {
        programs.lock().unwrap().push(program.to_vec());
        None
    });
    f();
    let mut seen = seen.lock().unwrap();
    std::mem::take(&mut *seen)
}

/// Rule 6 at the driver's door. The tests' own reader of SPIR-V says which code
/// of the shipped program can run with these parts; the driver gets that code,
/// all of it, and no other. Nor does it hear that there are switches.
#[test]
fn e2e_the_driver_gets_the_parts_that_are_on_and_nothing_else() {
    let _gpu = gpu_lock();
    let whole = Module::parse(&GLOBE_FRAG).expect("the shipped fragment shader");
    assert!(whole.settings().len() >= PARTS.len(), "the shipped program has all the switches");
    // The vertex shader had no parts until there were points of light. For these it has to know what may be in
    // their way, and it is told where they end, which is a number for each output. For relief it says where light
    // comes from.
    let whole_vert = Module::parse(&GLOBE_VERT).expect("the shipped vertex shader");
    let of_vert = [0, 4, 9, 10, 11].map(|n| PARTS[n]);
    let their_parts = [Features::ATMOSPHERE, Features::SUN, Features::MOON, Features::PLANETS, Features::RELIEF];
    assert_eq!(of_vert.map(|part| part.0), their_parts);
    assert_eq!(whole_vert.settings(), of_vert.map(|part| part.1).into_iter().chain([16, F_STARS, F_AIR_TABLE, AURORA_IMAGE]).collect());
    assert!(!whole.settings().contains(&16) && !whole.settings().contains(&F_STARS));
    let mut kinds = BTreeMap::new();
    let (mut tables, mut fillers) = (0, 0);
    for (nth, output) in OUTPUTS.into_iter().enumerate() {
        let mut eng = engine(output);
        // (The sets with lines are twice as many as all others, and those with the Moon as many as
        // without it. Each of them has its turn with one output, and the others with all. With planets
        // there are as many again, of which one in four has a turn: with each output every part is on
        // and off there, and any two parts but the land are in all four ways. The same set with and
        // without dithering has the same turn, for the reason below. A third of those has stars as well, and
        // another one stars instead. And with relief there are as many again as of all these. One in five of them
        // has a turn, and the same is true of these.)
        let seldom = |features: &Features| has_lines(*features) || features.contains(Features::MOON);
        let turn = |(n, features): &(usize, Features)| {
            let turn = n / 16 * 8 + n % 8;
            if features.contains(Features::RELIEF) {
                turn % 19 == nth
            } else if features.contains(Features::PLANETS) {
                turn % 15 == nth
            } else {
                !seldom(features) || (n + n / 288) % OUTPUTS.len() == nth
            }
        };
        for (n, features) in sets().enumerate().filter(turn) {
            // (To a pixel these are the same, so the switch of planets says whether there are points.)
            let points = features.contains(Features::PLANETS);
            let features = match n / 16 * 8 + n % 8 {
                turn if points && turn / 15 % 3 == 1 => features.with(Features::STARS),
                turn if points && turn / 15 % 3 == 2 => features.with(Features::STARS).without(Features::PLANETS),
                _ => features,
            };
            let stars = u32::from(features.contains(Features::STARS));
            // Once with the air along each ray, and once, if there is any, with that out of a table.
            // (Through so wide a lens no image of an aurora is of use, however much one is wanted.)
            for features in [features, features.with(Features::AIR_TABLE).with(Features::AURORA_IMAGE)] {
                let what = format!("{features:?}, {output:?}");
                let frame = frame(true, features, n as u8 % (MAX_TIER + 1), output);
                let table = frame.air.is_some();
                if table != features.contains(Features::AIR_TABLE) {
                    continue;
                }
                let mut programs = handed_over(|| {
                    eng.render(&frame).unwrap();
                    eng.render(&frame).unwrap();
                });
                if table && programs.len() == 4 {
                    let filler: Vec<_> = programs.drain(..2).collect();
                    assert!(filler[0][..] == AIR_TABLE_VERT[..] && filler[1][..] == AIR_TABLE_FRAG[..], "{what}: what fills the table");
                    fillers += 1;
                }
                if features.contains(Features::DITHER) && output == OutputMode::LinearHdr {
                    assert_eq!(programs.len(), 0, "{what}: this output is never dithered, so the program is there already");
                    continue;
                }
                let [vert, frag] = &programs[..] else { panic!("{what}: {} programs instead of one for each stage", programs.len()) };
                let is_on = |(part, _): &(Features, u32)| if *part == Features::PLANETS { points } else { features.contains(*part) };
                let mut fixed: Vec<(u32, u32)> = PARTS.iter().map(|part| (part.1, u32::from(is_on(part)))).collect();
                // (In every tier a formula says how deep the air is on the way to the sun: one step.)
                fixed.extend([
                    (OUTPUT_MODE, output.encoding()),
                    (SUN_STEPS, 1),
                    (F_ROADS, 0),
                    (F_AIR_TABLE, u32::from(table)),
                    (F_GROUND, 0),
                    (F_COVER, 0),
                    (F_PHOTOS, 0),
                ]);
                // (Through this wide lens no aurora comes out of an image. The test after the next
                // is about that.)
                assert_eq!((frame.aurora, frame.packets()[0].key.spec[AURORA_IMAGE as usize]), (None, 0), "{what}");
                fixed.push((AURORA_IMAGE, 0));
                let mut fixed_vert: Vec<(u32, u32)> = of_vert.iter().map(|part| (part.1, u32::from(is_on(part)))).collect();
                fixed_vert.extend([(F_STARS, stars), (F_AIR_TABLE, u32::from(table)), (AURORA_IMAGE, 0)]);
                *kinds.entry(fixed_vert.clone()).or_insert(0) += 1;
                tables += u32::from(table);
                for (program, whole, fixed) in [(vert, &whole_vert, &fixed_vert), (frag, &whole, &fixed)] {
                    let given = Module::parse(program).unwrap_or_else(|e| panic!("{what}: {e}"));
                    assert_eq!(given.settings(), [].into(), "{what}: settings that are left to the driver");
                    let runs = given.reachable(&[]).unwrap_or_else(|e| panic!("{what}: {e}"));
                    assert_eq!(given.blocks(), *runs.blocks(), "{what}: code that can never run");

                    let expected = whole.reachable(fixed).unwrap_or_else(|e| panic!("{what}: {e}"));
                    assert_eq!(runs.blocks(), expected.blocks(), "{what}: not the code of the parts that are on");
                    assert_eq!((runs.instructions(), runs.loops()), (expected.instructions(), expected.loops()), "{what}");
                }
                let (_, images, looks) = of_images(frag);
                assert_eq!((images, looks), images_of(features), "{what}: images that nobody has given it");
                assert_eq!((buffers_of(vert), buffers_of(frag)), (stars as usize, 0), "{what}: stars that nobody has given it");
            }
        }
    }
    assert_eq!(fillers, OUTPUTS.len(), "what fills the table comes once for each engine");
    assert!(tables > 200, "only {tables} sets with a table");
    // Atmosphere, sun and Moon in all eight ways, with planets, with stars, with both, and with neither. And with a
    // table in the four ways that have an atmosphere. And all of these without relief and with it.
    assert_eq!(kinds.len(), (8 * 3 + 4 * 3) * 2, "{kinds:?}");
}

/// The same with roads, where there are some: over land with every set of the other parts that are on it, and with
/// all else that can be in a picture or without. They are read out of the image that rivers and borders are in, and
/// with borders at once.
#[test]
fn e2e_the_driver_gets_roads_only_where_there_are_some() {
    let _gpu = gpu_lock();
    let whole = Module::parse(&GLOBE_FRAG).expect("the shipped fragment shader");
    let mut eng = e2e::engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    eng.set_land(Some(&World::with_some_roads().corners)).unwrap();
    let mut work = |features: Features| {
        let frame = frame_with(World::with_some_roads(), ALASKA, false, features, 0, OutputMode::SdrSrgb);
        let roads = u32::from(features.contains(Features::ROADS));
        assert_eq!(frame.packets()[0].key.spec[F_ROADS as usize], roads, "{features:?}: roads are not in sight");
        let programs = handed_over(|| {
            eng.render(&frame).unwrap();
        });
        let [_, frag] = &programs[..] else { panic!("{features:?}: {} programs instead of one for each stage", programs.len()) };
        let given = Module::parse(frag).unwrap();
        assert_eq!(given.settings(), [].into(), "{features:?}: settings that are left to the driver");
        let mut fixed: Vec<(u32, u32)> = PARTS.iter().map(|(part, switch)| (*switch, u32::from(features.contains(*part)))).collect();
        fixed.extend([
            (OUTPUT_MODE, OutputMode::SdrSrgb.encoding()),
            (SUN_STEPS, 1),
            (F_ROADS, roads),
            (F_AIR_TABLE, 0),
            (AURORA_IMAGE, 0),
            (F_GROUND, 0),
            (F_COVER, 0),
            (F_PHOTOS, 0),
        ]);
        let (runs, expected) = (given.reachable(&[]).unwrap(), whole.reachable(&fixed).unwrap());
        assert_eq!(given.blocks(), *runs.blocks(), "{features:?}: code that can never run");
        assert_eq!(runs.blocks(), expected.blocks(), "{features:?}: not the code of the parts that are on");
        assert_eq!((runs.instructions(), runs.loops()), (expected.instructions(), expected.loops()), "{features:?}");
        let (_, images, looks) = of_images(frag);
        assert_eq!((images, looks), images_of(features), "{features:?}: images that nobody has given it");
        runs.instructions()
    };
    let all = Features::ALL.with(Features::SUN).with(Features::DITHER).with(Features::MOON).with(Features::PLANETS);
    for (set, others) in (0..1 << ON_LAND.len()).flat_map(|set| [Features::NONE, all].map(|others| (set, others))) {
        let on_land = ON_LAND.iter().enumerate().filter(|(n, _)| set >> n & 1 == 1).map(|(_, part)| *part);
        let features = on_land.fold(others.with(Features::LAND), Features::with);
        // Two colours are mixed in where there are roads. Without them there is nothing of that.
        let (without, with) = (work(features), work(features.with(Features::ROADS)));
        assert!(with > without && with <= without + 9, "{features:?}: {with} with roads, {without} without");
    }
}

/// The same with what covers the ground, where somebody has said what that is: with every set of the other parts that are on the
/// land, and with all else that can be in a picture or without. It brings one image, read in one place, and one block of numbers.
#[test]
fn e2e_the_driver_gets_what_covers_the_ground_only_where_it_is_known() {
    let _gpu = gpu_lock();
    let whole = Module::parse(&GLOBE_FRAG).expect("the shipped fragment shader");
    let mut eng = e2e::engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    covered(&mut eng, few_patches());
    eng.set_land(Some(&World::with_some_roads().corners)).unwrap();
    let mut work = |features: Features, cover: bool| {
        let mut frame = Frame::new();
        let view = norway(0, SIZE);
        let scene = Scene { land: Some(&World::with_some_roads().land), cover, ..Scene::default() };
        build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 0, output: OutputMode::SdrSrgb }).unwrap();
        let spec = frame.packets()[0].key.spec;
        assert_eq!((spec[F_COVER as usize], frame.cover), (u32::from(cover), cover), "{features:?}");
        let programs = handed_over(|| {
            eng.render(&frame).unwrap();
        });
        let [_, frag] = &programs[..] else { panic!("{features:?}: {} programs instead of one for each stage", programs.len()) };
        let given = Module::parse(frag).unwrap();
        assert_eq!(given.settings(), [].into(), "{features:?}: settings that are left to the driver");
        let fixed: Vec<_> = whole.settings().into_iter().map(|setting| (setting, spec[setting as usize])).collect();
        let (runs, expected) = (given.reachable(&[]).unwrap(), whole.reachable(&fixed).unwrap());
        assert_eq!(given.blocks(), *runs.blocks(), "{features:?}: code that can never run");
        assert_eq!(runs.blocks(), expected.blocks(), "{features:?}: not the code of the parts that are on");
        assert_eq!((runs.instructions(), runs.loops()), (expected.instructions(), expected.loops()), "{features:?}");
        let blocks = instructions(frag).iter().filter(|i| i[0] as u16 == op::VARIABLE && i[3] == UNIFORM).count();
        let (_, images, looks) = of_images(frag);
        (runs.instructions(), images, looks, blocks)
    };
    let all = Features::ALL.with(Features::SUN).with(Features::DITHER).with(Features::MOON).with(Features::PLANETS);
    for (set, others) in (0..1 << ON_LAND.len()).flat_map(|set| [Features::NONE, all].map(|others| (set, others))) {
        let on_land = ON_LAND.iter().enumerate().filter(|(n, _)| set >> n & 1 == 1).map(|(_, part)| *part);
        let features = on_land.fold(others.with(Features::LAND).with(Features::COVER), Features::with);
        let ((less, images, looks, none), (more, with_one, with_looks, one)) = (work(features, false), work(features, true));
        assert_eq!((with_one, with_looks, none, one), (images + 1, looks + 1, 0, 1), "{features:?}");
        // What the document says that it takes, whatever else is there.
        assert!((COVER_TAKES..COVER_TAKES + 9).contains(&(more - less)), "{features:?}: {more} with it, {less} without");
    }
}

/// So many instructions that do work it takes in the program (`docs/parts/cover.md`).
const COVER_TAKES: usize = 310;

/// The same with photos of the ground, where somebody has said which tiles there are: with the graticule and without, and with all else that can be in a
/// picture of a ground or without. They bring one image, read in one place, and one block of numbers.
#[test]
fn e2e_the_driver_gets_photos_only_where_there_are_some() {
    let _gpu = gpu_lock();
    let whole = Module::parse(&GLOBE_FRAG).expect("the shipped fragment shader");
    let mut eng = e2e::engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let mut photos = Photos::new(&mut eng, 112, 0..12, None, |_, _| ([0.3; 3], 1.0));
    let (ground, surface, _) = with_a_degree(&degree_of_mountains([7.0, 46.5]));
    eng.set_ground(Some(&surface)).unwrap();
    let view = turned(45.9, 7.4, 15_000.0, [40.0, -50.0, 0.0, 45.0], SIZE);
    photos.bring(&mut eng, &view);
    let mut work = |features: Features, photos: bool| {
        let mut frame = Frame::new();
        let scene = Scene { ground: Some(&ground), photos, ..Scene::default() };
        build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 0, output: OutputMode::SdrSrgb }).unwrap();
        let spec = frame.packets()[0].key.spec;
        assert_eq!((spec[F_PHOTOS as usize], frame.photos), (u32::from(photos), photos), "{features:?}");
        let programs = handed_over(|| {
            eng.render(&frame).unwrap();
        });
        // (The first is always the vertex program.)
        let [_, frag] = &programs[..] else { panic!("{features:?}: {} programs instead of one for each stage", programs.len()) };
        let given = Module::parse(frag).unwrap();
        assert_eq!(given.settings(), [].into(), "{features:?}: settings that are left to the driver");
        let fixed: Vec<_> = whole.settings().into_iter().map(|setting| (setting, spec[setting as usize])).collect();
        let (runs, expected) = (given.reachable(&[]).unwrap(), whole.reachable(&fixed).unwrap());
        assert_eq!(given.blocks(), *runs.blocks(), "{features:?}: code that can never run");
        assert_eq!(runs.blocks(), expected.blocks(), "{features:?}: not the code of the parts that are on");
        assert_eq!((runs.instructions(), runs.loops()), (expected.instructions(), expected.loops()), "{features:?}");
        let blocks = instructions(frag).iter().filter(|i| i[0] as u16 == op::VARIABLE && i[3] == UNIFORM).count();
        let (_, images, looks) = of_images(frag);
        (runs.instructions(), images, looks, blocks)
    };
    let all = Features::ATMOSPHERE.with(Features::SUN).with(Features::DITHER).with(Features::MOON).with(Features::PLANETS);
    let kinds = [Features::NONE, Features::GRATICULE].into_iter().flat_map(|lines| [Features::NONE, all].map(|others| lines.with(others)));
    for features in kinds.map(|others| others.with(Features::GROUND).with(Features::PHOTOS)) {
        let ((less, images, looks, none), (more, with_one, with_looks, one)) = (work(features, false), work(features, true));
        assert_eq!((with_one, with_looks, none, one), (images + 1, looks + 1, 0, 1), "{features:?}");
        println!("{features:?}: {} with them, {less} without", more);
        // What the document says that they take, whatever else is there.
        assert!((PHOTOS_TAKE..PHOTOS_TAKE + 9).contains(&(more - less)), "{features:?}: {more} with them, {less} without");
    }
}

/// So many instructions that do work they take in the program (`docs/parts/photos.md`).
const PHOTOS_TAKE: usize = 183;

/// The same with an aurora out of an image, through a phone's narrow pixels, with air out of a table, without, and in steps. The first such picture
/// brings the program that fills the image, which has the code for an aurora and not that of any
/// other part, and its own, which has none of the code for an aurora but for what adds its light.
/// Both draw what the whole program draws with their settings. (Without a table there are no others.)
#[test]
fn e2e_the_driver_gets_an_aurora_out_of_an_image_and_nothing_else() {
    let _gpu = gpu_lock();
    let whole = [&GLOBE_VERT[..], &GLOBE_FRAG].map(|program| Module::parse(program).expect("a shipped program"));
    let view = Place { height: 400.0e3, colat: 45.0, aside: 0.0, above: 0.02 }.view(SIZE, PHONE);
    let world = World::with_lines();
    let on_land = Features::LAND.with(LINES);
    let filler = atlas_globe::aurora::FILLER;
    let kinds = OUTPUTS.into_iter().zip([Features::NONE, Features::GRATICULE, on_land, on_land.with(Features::RELIEF)]);
    let in_steps = kinds.clone().next_back().map(|kind| (NIGHT.without(Features::AIR_TABLE), kind));
    for (lights, (output, features)) in
        [NIGHT, AIRLESS].into_iter().flat_map(|lights| kinds.clone().map(move |kind| (lights, kind))).chain(in_steps)
    {
        let what = format!("{:?}, {output:?}", features.with(lights));
        // What fills the table comes first, if there is one.
        let tables = 2 * usize::from(lights == NIGHT);
        let mut frame = Frame::new();
        let scene = Scene {
            sky: Sky { kp: 5.0, seconds: 40.0 },
            land: Some(&world.land),
            relief: atlas_relief::side(few_hills().levels()),
            ..Scene::default()
        };
        build_frame_with(&mut frame, &view, &scene, &Settings { features: features.with(lights), tier: 0, output }).unwrap();
        assert_eq!((frame.aurora.is_some(), frame.air.is_some()), (true, tables > 0), "{what}");
        let reader = frame.packets()[0].key;
        let mut eng = engine(output);
        let programs = handed_over(|| {
            eng.render(&frame).unwrap();
            eng.render(&frame).unwrap();
        });
        assert_eq!(programs.len(), tables + 4, "{what}: what fills the table, what fills the image, and what draws the picture");
        assert!(
            tables == 0 || programs[0][..] == AIR_TABLE_VERT[..] && programs[1][..] == AIR_TABLE_FRAG[..],
            "{what}: what fills the table"
        );
        for (pair, key) in programs[tables..].chunks(2).zip([filler, reader]) {
            for (program, whole) in pair.iter().zip(&whole) {
                let given = Module::parse(program).unwrap_or_else(|e| panic!("{what}: {e}"));
                assert_eq!(given.settings(), [].into(), "{what}: settings that are left to the driver");
                let runs = given.reachable(&[]).unwrap();
                assert_eq!(given.blocks(), *runs.blocks(), "{what}: code that can never run");
                let fixed: Vec<_> = whole.settings().into_iter().map(|setting| (setting, key.spec[setting as usize])).collect();
                let expected = whole.reachable(&fixed).unwrap();
                assert_eq!(runs.blocks(), expected.blocks(), "{what}: not the code that these settings ask for");
                assert_eq!((runs.instructions(), runs.loops()), (expected.instructions(), expected.loops()), "{what}");
            }
        }
        let images = [1, 3].map(|nth| of_images(&programs[tables + nth])).map(|(_, images, looks)| (images, looks));
        // (There are lines where some are in sight.)
        let in_sight = PARTS
            .iter()
            .filter(|part| reader.spec[part.1 as usize] == 1)
            .fold(lights.without(Features::AURORA), |all, part| all.with(part.0));
        let (others, looks) = images_of(in_sight);
        assert_eq!(images, [(0, 0), (others + 1, looks + 1)], "{what}: images that nobody has given it");

        // The whole program instead, whose settings the driver works out.
        let on_land = if features == Features::NONE || features == Features::GRATICULE { 1 } else { 3 };
        let frag = without_images(&GLOBE_FRAG, on_land, features.contains(Features::RELIEF), true);
        let vert = without_stars(&GLOBE_VERT);
        let fills = without_images(&GLOBE_FRAG, 1, false, false);
        let instead =
            [(&vert, filler), (&fills, filler), (&vert, reader), (&frag, reader)].map(|(program, key)| with_defaults(program, &key.spec));
        let given = Arc::new(Mutex::new(0));
        let count = given.clone();
        let mut other = engine(output);
        {
            let _watching = change_programs(move |_| {
                let mut count = count.lock().unwrap();
                *count += 1;
                // (The first two fill the table, if there is one.)
                usize::checked_sub(*count, tables + 1).map(|nth: usize| instead[nth].clone())
            });
            other.render(&frame).unwrap();
        }
        assert_eq!(*given.lock().unwrap(), tables + 4, "{what}");
        let (cut, whole) = (numbers(&eng), numbers(&other));
        let apart: Vec<u32> = cut.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b)).filter(|d| *d > 0).collect();
        let most = if output == OutputMode::LinearHdr { 8 } else { 1 };
        assert!(apart.iter().all(|d| *d <= most), "{what}: up to {:?} steps apart", apart.iter().max());
        assert!(apart.len() <= cut.len() / 200, "{what}: {} of {} numbers differ", apart.len(), cut.len());
    }
}

/// How many buffers a program asks for. There is one: that of the stars.
fn buffers_of(program: &[u32]) -> usize {
    instructions(program).iter().filter(|i| i[0] as u16 == op::VARIABLE && i[3] == STORAGE_BUFFER).count()
}

/// How many images a program with these parts asks for, and in how many places it looks at them:
/// the mask of the land, one image for all kinds of lines, and the slopes of the ground. (Roads and borders are looked up
/// at once. The slopes it reads once, or from close by four times. That is five places.) And the three of the table of the
/// air, and with the Moon the two of its light. In the place of the land's mask it has how far away the ground's surface is,
/// and which way is up there in the place of the lines.
fn images_of(features: Features) -> (usize, usize) {
    let on = |part| usize::from(features.contains(part));
    let (land, lines) = (on(Features::LAND), on(Features::RIVERS) + on(Features::BORDERS).max(on(Features::ROADS)));
    let relief = on(Features::RELIEF);
    let air = (3 + 2 * on(Features::MOON)) * on(Features::ATMOSPHERE.with(Features::AIR_TABLE));
    let ground = land + 2 * on(Features::GROUND);
    (ground + lines.min(1) + relief + air, ground + lines + 5 * relief + air)
}

/// Whatever is on, and with every output and tier: no program asks for an image that it does not
/// look at. Nobody has one for it then. (That goes wrong easily: `atlas_spirv` once took the number
/// of a function of GLSL for the id of the mask, and every picture without land that had dithering
/// or an aurora in it asked for that.)
#[test]
fn e2e_no_program_asks_for_an_image_that_it_does_not_look_at() {
    let mut room = vec![0; GLOBE_FRAG.len()];
    let mut programs = 0;
    for features in sets() {
        for (output, tier) in OUTPUTS.into_iter().flat_map(|output| (0..=MAX_TIER).map(move |tier| (output, tier))) {
            let key = pipeline_key(features, tier, output);
            let program = atlas_spirv::cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize], &mut room).unwrap();
            let (_, images, looks) = of_images(program);
            assert_eq!((images, looks), images_of(features), "{features:?}, {output:?}, tier {tier}");
            programs += 1;
        }
    }
    assert_eq!(programs, 2304 * OUTPUTS.len() * (usize::from(MAX_TIER) + 1), "every set of parts with every output and tier");
    // The same with the air out of a table, where a tier is no other program but for the aurora's steps.
    let mut tables = 0;
    for features in sets().filter(|features| features.contains(Features::ATMOSPHERE)).map(|set| set.with(Features::AIR_TABLE)) {
        for output in OUTPUTS {
            let key = pipeline_key(features, 0, output);
            let program = atlas_spirv::cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize], &mut room).unwrap();
            let (_, images, looks) = of_images(program);
            assert_eq!((images, looks), images_of(features), "{features:?}, {output:?}");
            tables += 1;
            // And with the aurora out of an image, which is read once.
            if features.contains(Features::AURORA) {
                let key = atlas_globe::aurora::out_of_an_image(key);
                let program = atlas_spirv::cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize], &mut room).unwrap();
                let ((_, images, looks), (others, other_looks)) = (of_images(program), images_of(features));
                assert_eq!((images, looks), (others + 1, other_looks + 1), "{features:?}, {output:?}, with an image of the aurora");
            }
        }
    }
    assert_eq!(tables, 2304 / 2 * OUTPUTS.len());
    // The image needs none: without air, or with air in steps, it is the only thing of that kind.
    let mut alone = 0;
    for features in sets().filter(|features| features.contains(Features::AURORA)) {
        let key = atlas_globe::aurora::out_of_an_image(pipeline_key(features, 0, OutputMode::SdrSrgb));
        let program = atlas_spirv::cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize], &mut room).unwrap();
        let ((_, images, looks), (others, other_looks)) = (of_images(program), images_of(features));
        assert_eq!((images, looks), (others + 1, other_looks + 1), "{features:?}, with an image of the aurora and no table");
        alone += 1;
    }
    assert_eq!(alone, 2304 / 2);
    // And on a surface of the ground, which has no land and no table.
    let mut surfaces = 0;
    for features in sets().filter(|features| !features.contains(Features::LAND)).map(|set| set.with(Features::GROUND)) {
        for output in OUTPUTS {
            let key = pipeline_key(features, 0, output);
            let program = atlas_spirv::cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize], &mut room).unwrap();
            let (_, images, looks) = of_images(program);
            assert_eq!((images, looks), images_of(features), "{features:?}, {output:?}");
            surfaces += 1;
            if features.contains(Features::AURORA) {
                let key = atlas_globe::aurora::out_of_an_image(key);
                let program = atlas_spirv::cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize], &mut room).unwrap();
                let ((_, images, looks), (others, other_looks)) = (of_images(program), images_of(features));
                assert_eq!((images, looks), (others + 1, other_looks + 1), "{features:?}, {output:?}, with an image of the aurora");
            }
        }
    }
    assert_eq!(surfaces, 256 * OUTPUTS.len());
}

/// The documents say how large the programs are, what is left of the globe's two when parts are off, and how much those of
/// buildings have to do. Whoever changes a shader does not see that this is no longer true.
#[test]
fn e2e_the_document_says_how_large_the_programs_are() {
    let said = include_str!("../../../docs/parts/spirv.md").split_whitespace().collect::<Vec<_>>().join(" ");
    let commas = |n: usize| if n < 1000 { n.to_string() } else { format!("{},{:03}", n / 1000, n % 1000) };
    let globe: [&[u32]; 4] = [&GLOBE_VERT, &GLOBE_FRAG, &AIR_TABLE_VERT, &AIR_TABLE_FRAG];
    let others: [&[u32]; 7] = [&LAND_VERT, &COVER_VERT, &COVER_FRAG, &LINE_VERT, &LINE_FRAG, &NAME_VERT, &NAME_FRAG];
    let programs = [&globe[..], &others, &[&HOUSE_VERT, &HOUSE_FRAG, &GROUND_VERT, &GROUND_FRAG]].concat();
    let bytes = programs.iter().map(|program| 4 * program.len()).sum();
    let packed = programs.iter().map(|program| atlas_spirv::packed_len(program)).sum();
    let mut right = vec![
        format!("The fifteen programs have {} bytes. In the application they take {} ", commas(bytes), commas(packed)),
        format!("| the whole shader | {} | |", commas(GLOBE_FRAG.len())),
        format!(
            "which is drawn smaller: {} bytes, packed {}. ",
            commas(4 * (ENLARGE_VERT.len() + ENLARGE_FRAG.len())),
            commas(atlas_spirv::packed_len(&ENLARGE_VERT) + atlas_spirv::packed_len(&ENLARGE_FRAG))
        ),
    ];
    let (all, land) = (Features::ALL.with(Features::AURORA).with(Features::SUN), Features::LAND);
    let on_land = all.with(land).with(Features::ICE);
    let mut room = vec![0; GLOBE_FRAG.len()];
    // What is left of one of them, in words and in instructions that do work.
    let mut left = |whole: &[u32], features| {
        let key = pipeline_key(features, MAX_TIER, OutputMode::LinearHdr);
        let program = atlas_spirv::cut(whole, &key.spec[..key.spec_len as usize], &mut room).unwrap();
        (program.len(), Module::parse(program).unwrap().reachable(&[]).unwrap().instructions())
    };
    for (parts, features) in [
        ("all", on_land.with(LINES).with(Features::ROADS).with(POINTS_AND_MOON).with(Features::RELIEF)),
        // (This was all, until there were roads.)
        ("all but the roads", on_land.with(LINES).with(POINTS_AND_MOON).with(Features::RELIEF)),
        // (And this, until there was relief.)
        ("nor relief", on_land.with(LINES).with(POINTS_AND_MOON)),
        ("nor the planets", on_land.with(LINES).with(Features::MOON)),
        ("nor the Moon", on_land.with(LINES)),
        ("nor rivers and borders", on_land),
        ("nor ice", all.with(land)),
        ("nor any land", all),
        ("nor the sun", all.without(Features::SUN)),
        ("aurora", Features::AURORA),
        ("atmosphere and graticule", Features::ALL),
        ("atmosphere", Features::ATMOSPHERE),
        ("relief", Features::RELIEF),
        ("atmosphere out of a table", Features::ATMOSPHERE.with(Features::AIR_TABLE)),
        ("Moon", Features::MOON),
        ("planets", Features::PLANETS),
        ("sun", Features::SUN),
        ("graticule", Features::GRATICULE),
        ("land, rivers, borders and roads", land.with(Features::RIVERS).with(Features::BORDERS).with(Features::ROADS)),
        ("land, rivers and borders", land.with(Features::RIVERS).with(Features::BORDERS)),
        ("land and ice", land.with(Features::ICE)),
        ("land", land),
        // (Nothing of it ships: so "all" has none.)
        ("land and what covers it", land.with(Features::COVER)),
        ("none", Features::NONE),
    ] {
        let (words, work) = left(&GLOBE_FRAG, features);
        right.push(format!("| {parts} | {} | {} |", commas(words), commas(work)));
    }
    // And the one for corners, in words of its own.
    let points = Features::PLANETS.with(Features::STARS);
    let everything = on_land.with(LINES).with(Features::MOON).with(points);
    let [none, planets, stars, most] = [Features::NONE, Features::PLANETS, Features::STARS, everything].map(|on| left(&GLOBE_VERT, on));
    assert_eq!(left(&GLOBE_VERT, points), stars, "with stars it is the same with planets or without");
    let relief = [Features::NONE, Features::PLANETS, Features::STARS, everything].map(|on| {
        let (with, without) = (left(&GLOBE_VERT, on.with(Features::RELIEF)), left(&GLOBE_VERT, on));
        (with.0 - without.0, with.1 - without.1)
    });
    assert_eq!(relief, [relief[0]; 4], "relief takes as much wherever it comes in");
    let table = left(&GLOBE_VERT, everything.with(Features::AIR_TABLE));
    right.extend([
        format!("it has {} words and {} instructions that do work without points of light, ", commas(none.0), commas(none.1)),
        format!("{} and {} with planets, and {} and {} with stars", commas(planets.0), planets.1, commas(stars.0), stars.1),
        format!("With everything but relief on it has {} and {}: ", commas(most.0), most.1),
        format!("Relief takes {} and {} more there.", relief[0].0, relief[0].1),
        format!("The table of the air takes {} and {} more", commas(table.0 - most.0), table.1 - most.1),
    ]);
    right.retain(|line| !said.contains(line));
    assert!(right.is_empty(), "docs/parts/spirv.md does not say:\n{}", right.join("\n"));
    // Those of buildings with air, on the output that takes the most.
    let flat = atlas_houses::pipeline_key(Features::ATMOSPHERE.with(Features::DITHER), OutputMode::Hdr10Pq);
    let right = [("corner", &HOUSE_VERT[..]), ("pixel", &HOUSE_FRAG)].map(|(name, program)| {
        let [flat, curved] = [flat, atlas_houses::curved(flat)].map(|key| {
            let program = atlas_spirv::cut(program, &key.spec[..key.spec_len as usize], &mut room).unwrap();
            Module::parse(program).unwrap().reachable(&[]).unwrap().instructions()
        });
        format!("| instructions for a {name} | {flat} | {curved} |")
    });
    let said = include_str!("../../../docs/parts/houses.md");
    assert!(right.iter().all(|line| said.contains(line)), "docs/parts/houses.md does not say:\n{}", right.join("\n"));
}

/// And what the one program for a whole flight has to do for a pixel, whatever is in sight, and what those would have
/// that draw only that. (One more sum for the light of the sun made every number of that table wrong, and nobody saw it.)
#[test]
fn e2e_the_document_says_what_a_flight_has_more_to_do() {
    let said = include_str!("../../../docs/parts/gpu.md").split_whitespace().collect::<Vec<_>>().join(" ");
    let [land, ice, rivers, borders] = [Features::LAND, Features::ICE, Features::RIVERS, Features::BORDERS];
    let rows = [
        ("land, lakes, ice, rivers and borders", land.with(ice).with(rivers).with(borders)),
        ("land and ice", land.with(ice)),
        ("land and borders", land.with(borders)),
        ("land", land),
        ("nothing, as over an ocean", Features::NONE),
    ];
    let mut room = vec![0; GLOBE_FRAG.len()];
    for tier in 0..=MAX_TIER {
        let mut runs = |features: Features| {
            let key = pipeline_key(features, tier, OutputMode::SdrSrgb);
            let program = atlas_spirv::cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize], &mut room).unwrap();
            Module::parse(program).unwrap().reachable(&[]).unwrap().instructions()
        };
        // All that the application has by itself, but for the lights in the sky, which are the same in each of them.
        let others = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER).with(Features::RELIEF);
        let counted = rows.map(|(_, ground)| (runs(others.with(ground)), runs(others.with(ground).with(POINTS_AND_MOON))));
        let (flight, with_lights) = counted[0];
        let mut right = vec![format!("the Moon, the planets and the stars take {} more in each", with_lights - flight)];
        for ((in_sight, _), (n, with_lights_too)) in rows.into_iter().zip(counted) {
            assert_eq!(with_lights_too - n, with_lights - flight, "tier {tier}, {in_sight}: what the lights in the sky take");
            right.push(format!("| {in_sight} | {n} | {flight} |"));
        }
        right.retain(|line| !said.contains(line));
        assert!(right.is_empty(), "docs/parts/gpu.md does not say, for tier {tier}:\n{}", right.join("\n"));
    }
}

/// What a program has to do with pictures that others have drawn: the types of such
/// pictures, the variables that are one, and the places where it looks at one.
fn of_images(program: &[u32]) -> (usize, usize, usize) {
    let instructions = instructions(program);
    let count = |what: &dyn Fn(&[u32]) -> bool| instructions.iter().filter(|i| what(i)).count();
    let variable = |i: &[u32]| i[0] as u16 == op::VARIABLE && i[3] == UNIFORM_CONSTANT;
    let look = |i: &[u32]| [op::IMAGE_READ, op::IMAGE_SAMPLE_EXPLICIT_LOD, op::IMAGE_GATHER].contains(&(i[0] as u16));
    (count(&|i| i[0] as u16 == op::TYPE_IMAGE), count(&variable), count(&look))
}

/// The instructions of a program, one after the other.
fn instructions(program: &[u32]) -> Vec<&[u32]> {
    let mut rest = &program[5..];
    let mut out = Vec::new();
    while !rest.is_empty() {
        let (instruction, after) = rest.split_at((rest[0] >> 16) as usize);
        out.push(instruction);
        rest = after;
    }
    out
}

/// A pixel under the debug package's panel reads three words out of the one buffer: what its character is, some of the dots of that, and a colour.
/// It looks at no image, and there is no loop (docs/parts/panel.md).
#[test]
fn e2e_a_pixel_of_a_panel_reads_three_words() {
    assert_eq!((of_images(&PANEL_FRAG), buffers_of(&PANEL_FRAG)), ((0, 0, 0), 1));
    let all = instructions(&PANEL_FRAG);
    let of = |what: u16| all.iter().filter(move |i| i[0] as u16 == what);
    let buffer = of(op::VARIABLE).find(|i| i[3] == STORAGE_BUFFER).expect("a buffer")[2];
    let places: Vec<u32> = of(op::ACCESS_CHAIN).filter(|i| i[3] == buffer).map(|i| i[2]).collect();
    let reads = of(op::LOAD).filter(|i| places.contains(&i[3])).count();
    assert_eq!((places.len(), reads, of(op::LOOP_MERGE).count()), (3, 3, 0));
}

/// Every program that the engine has, by what it is made of.
fn shipped() -> [(&'static str, &'static [u32]); 21] {
    [
        ("globe.vert", &GLOBE_VERT),
        ("globe.frag", &GLOBE_FRAG),
        ("air_table.vert", &AIR_TABLE_VERT),
        ("air_table.frag", &AIR_TABLE_FRAG),
        ("land.vert", &LAND_VERT),
        ("cover.vert", &COVER_VERT),
        ("cover.frag", &COVER_FRAG),
        ("line.vert", &LINE_VERT),
        ("line.frag", &LINE_FRAG),
        ("panel.vert", &PANEL_VERT),
        ("panel.frag", &PANEL_FRAG),
        ("name.vert", &NAME_VERT),
        ("name.frag", &NAME_FRAG),
        ("name.vert, turned", &NAME_TURNED_VERT),
        ("name.frag, turned", &NAME_TURNED_FRAG),
        ("house.vert", &HOUSE_VERT),
        ("ground.vert", &GROUND_VERT),
        ("ground.frag", &GROUND_FRAG),
        ("house.frag", &HOUSE_FRAG),
        ("enlarge.vert", &ENLARGE_VERT),
        ("enlarge.frag", &ENLARGE_FRAG),
    ]
}

/// No program asks whether an unsigned number is 0. Samsung's drivers for Xclipse before version 25 get
/// that wrong now and then, says [the list of what Dawn goes round in
/// drivers](https://raw.githubusercontent.com/google/dawn/main/src/dawn/native/Toggles.cpp)
/// (`vulkan_rewrite_unsigned_compare_zero`). Whether it is less than 1 is the same question.
#[test]
fn e2e_no_program_asks_whether_an_unsigned_number_is_nothing() {
    let mut questions = 0;
    for (name, program) in shipped() {
        // What is one of these unsigned zeros, or a vector of them. (A type says its own number, how many
        // bits it has and if it has a sign; a constant its type, its own number and what it consists of.)
        let (mut unsigned, mut nothing) = (Vec::new(), Vec::new());
        for i in instructions(program) {
            match i[0] as u16 {
                op::TYPE_INT if i[3] == 0 => unsigned.push(i[1]),
                op::CONSTANT if unsigned.contains(&i[1]) && i[3..].iter().all(|word| *word == 0) => nothing.push(i[2]),
                op::CONSTANT_COMPOSITE if i[3..].iter().all(|part| nothing.contains(part)) => nothing.push(i[2]),
                op::CONSTANT_NULL if unsigned.contains(&i[1]) => nothing.push(i[2]),
                op::I_EQUAL => {
                    questions += 1;
                    assert!(!i[3..].iter().any(|side| nothing.contains(side)), "{name} asks whether {i:?} is 0");
                }
                _ => {}
            }
        }
    }
    assert!(questions > 5, "{questions} are asked whether two numbers are the same");
}

/// No program asks an image how large it is. It is one more thing that a driver can get wrong, and the engine knows
/// how large each image is that it has made. (Nor could the comparisons below take such an image out: what
/// is left of the question is no program. SwiftShader takes it all the same, and Mesa's driver does not.)
#[test]
fn e2e_no_program_asks_how_large_an_image_is() {
    // OpImage, which takes the image out of what it is read with, and the questions about one: its format, the order of its
    // colours, its sides, how sharp it is read, its sharpnesses and its samples.
    const QUESTIONS: std::ops::RangeInclusive<u16> = 100..=107;
    let mut looks = 0;
    for (name, program) in shipped() {
        let asks = instructions(program).iter().filter(|i| QUESTIONS.contains(&(i[0] as u16))).count();
        assert_eq!(asks, 0, "{name}");
        looks += of_images(program).2;
    }
    assert!(looks > 10, "they look at images in {looks} places");
}

/// No program for corners has a way out before its end. glslc puts all of one that has into a `switch`
/// with nothing but a default case, and if a loop comes after the way out Mesa's compiler for Mali goes
/// down with it (docs/PHONES.md, "What compilers say").
#[test]
fn e2e_no_program_for_corners_is_left_before_its_end() {
    let programs: [(&str, &[u32]); 8] = [
        ("globe.vert", &GLOBE_VERT),
        ("land.vert", &LAND_VERT),
        ("cover.vert", &COVER_VERT),
        ("line.vert", &LINE_VERT),
        ("name.vert", &NAME_VERT),
        ("name.vert, turned", &NAME_TURNED_VERT),
        ("house.vert", &HOUSE_VERT),
        ("ground.vert", &GROUND_VERT),
    ];
    let mut loops = 0;
    for (name, program) in programs {
        let count = |what| instructions(program).iter().filter(|i| i[0] as u16 == what).count();
        assert_eq!(count(op::SWITCH), 0, "{name}");
        loops += count(op::LOOP_MERGE);
    }
    assert!(loops > 0, "none of them has a loop, and so none could go wrong");
}

/// No program of all has a `switch`, and none goes on with a value that nobody has set on one of the ways to there. glslc makes
/// both without being asked: a `switch` with nothing but a default case out of a function, or a program, that is left before its
/// end, and the other out of what has no value at first. Neither is wrong. But the list of what Dawn goes round in drivers (see
/// above) says that PowerVR's get a `switch` wrong (`vulkan_polyfill_switch_with_if`). The northern lights had one of each in
/// their loop, and a phone with such a GPU drew blocks of 16 x 8 pixels in one colour in their place. This was looked at first. It was not
/// the reason, as the phone said when it was asked again (docs/DRIVERS.md), and it costs nothing.
#[test]
fn e2e_no_program_has_a_switch_or_a_value_that_nobody_has_set() {
    let mut ways = 0;
    for (name, program) in shipped() {
        let instructions = instructions(program);
        let all = |what: u16| instructions.iter().filter(move |i| i[0] as u16 == what);
        assert_eq!(all(op::SWITCH).count(), 0, "{name} is left before its end, or a function in it");
        // (A vector of which nobody needs all numbers begins as one of these, too, and gets those that somebody does need. That
        // is no way that comes from somewhere.)
        let unset: Vec<u32> = all(op::UNDEF).map(|i| i[2]).collect();
        for i in all(op::PHI) {
            assert!(!i[3..].chunks_exact(2).any(|way| unset.contains(&way[0])), "{name}: number {} has no value on one of its ways", i[2]);
            ways += 1;
        }
    }
    assert!(ways > 200, "{ways} values that come from more than one way");
}

/// Rule 6 for what a program is connected with: without land no driver hears that
/// there could be an image of it. (One that did would look for it where nothing is.)
/// And with land, but without lines, it does not hear that there could be one of those.
#[test]
fn e2e_the_driver_hears_of_the_land_only_where_there_is_some() {
    let _gpu = gpu_lock();
    // This was one image, looked at once, until there were lines. They are in another one, at
    // which the program looks in two places: for rivers before ice covers them, for borders after.
    // And there were two of one type until there was relief: its image is on the faces of a cube. And there are five
    // more with the air in them, and one with an aurora, at each of which it looks once. Where the ground has a surface,
    // how far away that is takes the place of the land, and which way is up there that of the lines: two more looks. What covers the
    // ground is in one more image, of another kind, read in one place, to which a loop comes up to four times. And its photos are in one
    // of the kind that the lines and the air have, read in one place by a loop as well.
    assert_eq!(
        of_images(&GLOBE_FRAG),
        (4, 5 + 5 + 1, 12 + 5 + 1),
        "the shipped program looks at five images, at five of the air, and at one of an aurora"
    );
    for output in [OutputMode::SdrSrgb, OutputMode::LinearHdr] {
        let mut eng = engine(output);
        let (land, all) = (Features::LAND, Features::ALL.with(Features::LAND));
        for features in [
            Features::NONE,
            Features::ALL.with(Features::SUN),
            land,
            all,
            all.with(Features::RIVERS),
            land.with(Features::BORDERS),
            all.with(Features::RIVERS).with(Features::BORDERS),
            Features::RELIEF,
            Features::ALL.with(Features::RELIEF),
            land.with(Features::RELIEF),
            all.with(Features::RIVERS).with(Features::BORDERS).with(Features::RELIEF),
            Features::ATMOSPHERE.with(Features::AIR_TABLE),
            all.with(Features::RIVERS).with(Features::BORDERS).with(Features::AIR_TABLE),
        ] {
            let frame = frame(false, features, 1, output);
            assert_eq!(frame.air.is_some(), features.contains(Features::AIR_TABLE), "{features:?}");
            assert_eq!(frame.tiles().is_empty(), !features.contains(Features::LAND), "{features:?}");
            let programs = handed_over(|| {
                eng.render(&frame).unwrap();
            });
            // (The first time that there is a table, what fills it comes first.)
            let (_, variables, reads) = of_images(programs.last().unwrap());
            assert_eq!((variables, reads), images_of(features), "{features:?}, {output:?}");
        }
    }
}

/// The programs that make the mask have no parts, but for what covers, which is cut to what it paints. Those
/// that draw the lines had none until there were roads: for a land that has none, all that is about them is cut
/// out. They are kept packed, and come out as they were.
#[test]
fn e2e_the_driver_gets_the_programs_of_the_land_as_they_are() {
    let _gpu = gpu_lock();
    let mut eng = e2e::engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let programs = handed_over(|| eng.set_land(Some(&World::with_lines().corners)).unwrap());
    let cover = |paint: f32| {
        let mut room = [0; COVER_FRAG.len()];
        atlas_spirv::cut(&COVER_FRAG, &[paint.to_bits()], &mut room).expect("a program that covers").to_vec()
    };
    // For frames without lines, and once more for those with some: what counts, and what covers land
    // alone, land with ice to come, and ice.
    let mask = || {
        let covers = [paint::LAND_ALONE, paint::LAND, paint::ICE].map(cover);
        covers.into_iter().fold(vec![LAND_VERT.to_vec()], |all, frag| [all, vec![COVER_VERT.to_vec(), frag]].concat())
    };
    let lines = |has_roads: u32| {
        [&LINE_VERT[..], &LINE_FRAG].map(|program| {
            let mut room = vec![0; program.len()];
            atlas_spirv::cut(program, &[has_roads], &mut room).expect("a program that draws lines").to_vec()
        })
    };
    let expected = [mask(), mask(), lines(0).to_vec()].concat();
    assert_eq!(programs.len(), expected.len());
    for (n, (given, shipped)) in programs.iter().zip(&expected).enumerate() {
        assert!(given == shipped, "program {n} is another one than the shipped one");
    }
    // With roads it is the same with other programs for lines.
    let programs = handed_over(|| eng.set_land(Some(&World::with_some_roads().corners)).unwrap());
    assert!(programs == [mask(), mask(), lines(1).to_vec()].concat(), "another program than the shipped ones, for roads");
    let sizes = [0, 1].map(|roads| lines(roads).map(|program| program.len()));
    assert!((0..2).all(|stage| sizes[0][stage] < sizes[1][stage]), "nothing of roads is cut out: {sizes:?} words");
}

/// Nor have those that names are drawn with. The driver hears of them when the first name is to be seen.
#[test]
fn e2e_the_driver_gets_the_programs_of_names_as_they_are() {
    let _gpu = gpu_lock();
    let mut eng = e2e::engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let named = few_names();
    let frame = |features| {
        let mut frame = Frame::new();
        let scene = Scene { names: Some(&named.chosen), ..Scene::default() };
        build_frame_with(&mut frame, &norway(0, SIZE), &scene, &Settings { features, tier: 0, output: OutputMode::SdrSrgb }).unwrap();
        frame
    };
    let globe = handed_over(|| {
        eng.set_names(Some(&named.words)).unwrap();
        eng.render(&frame(Features::NONE)).unwrap();
    });
    // (The globe's came as it ships until it had a part to be cut out: points of light.)
    let key = pipeline_key(Features::NONE, 0, OutputMode::SdrSrgb);
    let mut room = vec![0; GLOBE_VERT.len()];
    let vert = atlas_spirv::cut(&GLOBE_VERT, &key.spec[..key.spec_len as usize], &mut room).unwrap();
    assert!(globe.len() == 2 && globe[0][..] == *vert, "{} programs for the globe alone", globe.len());
    let programs = handed_over(|| {
        eng.render(&frame(Features::NAMES)).unwrap();
        eng.render(&frame(Features::NAMES)).unwrap();
    });
    assert_eq!(programs.len(), 2, "one for each stage, once");
    assert!(programs[0][..] == NAME_VERT[..] && programs[1][..] == NAME_FRAG[..], "other programs than the shipped ones");
}

/// Those of buildings have parts, and come as they are cut: without air nothing of it is in them, a flat face has a
/// colour and a curved one has colours, and one that is not dithered hears of no steps. The driver hears of them when
/// the first building is to be seen, and of no curved one where there is none.
#[test]
fn e2e_the_driver_gets_the_programs_of_buildings_without_what_is_off() {
    let _gpu = gpu_lock();
    let (built, view) = e2e::street::in_sight(SIZE);
    for output in [OutputMode::SdrSrgb, OutputMode::LinearHdr] {
        let mut eng = engine(output);
        eng.set_depth(true).unwrap();
        for features in [Features::BUILDINGS, Features::ALL.with(Features::BUILDINGS).with(Features::DITHER)] {
            let nothing = handed_over(|| eng.set_houses(Some(&built.meshes)).unwrap());
            assert!(nothing.is_empty(), "{} programs before there is anything to draw", nothing.len());
            let mut frame = Frame::new();
            let scene = Scene { houses: Some(&built.houses), ..Scene::default() };
            build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 0, output }).unwrap();
            let programs = handed_over(|| {
                eng.render(&frame).unwrap();
                eng.render(&frame).unwrap();
            });
            // (The globe's come first.)
            let flat = atlas_houses::pipeline_key(features, output);
            let expected = [flat, atlas_houses::curved(flat)].map(|key| {
                [&HOUSE_VERT[..], &HOUSE_FRAG].map(|program| {
                    let mut room = vec![0; program.len()];
                    let cut = atlas_spirv::cut(program, &key.spec[..key.spec_len as usize], &mut room).unwrap();
                    assert!(cut.len() < program.len(), "nothing is off, and nothing says so");
                    cut.to_vec()
                })
            });
            assert!(programs[2..] == expected.concat()[..], "{features:?}, {output:?}: {} programs", programs.len());
        }
    }
}

/// Nor has the one that draws how far away the ground is, which comes with the ground's surface. It has none for pixels. And the
/// globe's comes when there is a picture with some of it, with what looks at that, which no other picture has.
#[test]
fn e2e_the_driver_gets_the_program_of_the_ground_as_it_is() {
    let _gpu = gpu_lock();
    // (No land: with a ground there is none.)
    let mut eng = e2e::engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let mut maker = atlas_ground::Maker::new(0);
    let mut hills = atlas_gate::Unpacked::default();
    let file = std::fs::read(e2e::source::root().join("assets/ground.heights")).unwrap();
    let heights = atlas_gate::Heights::new(&file, file.len() as u64, 1 << 20).unwrap();
    for face in 0..6 {
        let tile = atlas_geo::cube::Tile::whole(face);
        let range = heights.range(tile).unwrap();
        maker.add(
            tile,
            heights.read(tile, &file[range.start as usize..range.end as usize], None, &mut Default::default(), &mut hills).unwrap(),
        );
    }
    let (ground, surface) = maker.finish().unwrap();
    let programs = handed_over(|| eng.set_ground(Some(&surface)).unwrap());
    assert!(programs == [GROUND_VERT.to_vec(), GROUND_FRAG.to_vec()], "{} programs, or another one than the shipped one", programs.len());

    let features = Features::ALL.with(Features::GROUND);
    let picture = |ground| {
        let mut frame = Frame::new();
        let (scene, settings) = (Scene { ground, ..Scene::default() }, Settings { features, tier: 0, output: OutputMode::SdrSrgb });
        build_frame_with(&mut frame, &norway(0, SIZE), &scene, &settings).unwrap();
        frame
    };
    for (ground, asked) in [(None, Features::ALL), (Some(&ground), features)] {
        let frame = picture(ground);
        assert_eq!(frame.pieces().is_empty(), ground.is_none());
        let programs = handed_over(|| {
            eng.render(&frame).unwrap();
        });
        let key = pipeline_key(asked, 0, OutputMode::SdrSrgb);
        let mut room = vec![0; GLOBE_FRAG.len()];
        let expected = atlas_spirv::cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize], &mut room).unwrap();
        assert!(programs.len() == 2 && programs[1] == expected, "{asked:?}");
        let (_, images, _) = of_images(&programs[1]);
        assert_eq!(
            images,
            2 * usize::from(ground.is_some()),
            "{asked:?}: how far away the ground is and which way is up, for a picture with none"
        );
    }
}

/// Nor have those that enlarge a world which is drawn smaller. The driver hears of them with the first frame that has one, and
/// of no other: the globe is drawn into that world by the program that drew it into the picture.
#[test]
fn e2e_the_driver_gets_the_programs_that_enlarge_as_they_are() {
    let _gpu = gpu_lock();
    let mut eng = e2e::engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let mut frame = Frame::new();
    let mut draw = |scale: f32| {
        frame.scale = scale;
        let settings = Settings { features: Features::NONE, tier: 0, output: OutputMode::SdrSrgb };
        build_frame_with(&mut frame, &norway(0, SIZE), &Scene::default(), &settings).unwrap();
        assert_eq!(frame.world.is_some(), scale < 1.0);
        handed_over(|| {
            eng.render(&frame).unwrap();
        })
    };
    assert_eq!(draw(1.0).len(), 2, "those of the globe");
    let programs = draw(0.6);
    assert_eq!(programs.len(), 2, "one for each stage");
    assert!(programs[0][..] == ENLARGE_VERT[..] && programs[1][..] == ENLARGE_FRAG[..], "other programs than the shipped ones");
    assert!(draw(0.8).is_empty() && draw(1.0).is_empty(), "once");
}

/// The program without the images it looks at whose binding is `first` or a later one: 1 is the
/// mask, 2 that of the lines, and 3 leaves both. (What covers the ground and its photos come after these.) And without that of the slopes, which is in a set
/// of its own, but for `relief`, and without the five of the air and that of the aurora, unless
/// there is a `table`. (With one there is a place for all six.) What it would find there is
/// anything.
///
/// The whole program names those images, and where there is no land no pipeline has a
/// place for them, nor for the one of the lines where there are none: such a program must
/// not be handed over then, whether the code that looks at the image can run or not (Vulkan's
/// specification, "Descriptor Set Interface"). SwiftShader ends the process. So the comparison
/// below takes the images out where they are off. That changes no number of the picture, since
/// the code cannot run, and hides nothing: that the engine leaves the images out itself is what
/// the test above is for.
fn without_images(program: &[u32], first: u32, relief: bool, table: bool) -> Vec<u32> {
    const BINDING: u32 = 33;
    const SET: u32 = 34;
    let mut out = Vec::from(&program[..5]);
    let all = instructions(program);
    let said = |what: u32| all.iter().filter(move |i| i[0] as u16 == op::DECORATE && i[2] == what).map(|i| (i[1], i[3]));
    let bindings: BTreeMap<u32, u32> = said(BINDING).collect();
    let is_out = |(image, set): &(u32, u32)| match set {
        2 => !relief,
        3 => !table,
        _ => bindings[image] >= first,
    };
    let images: Vec<u32> = said(SET).filter(is_out).map(|(image, _)| image).collect();
    let count = 3 - first as usize + 2 + 2 + usize::from(!relief) + 6 * usize::from(!table);
    assert_eq!(
        images.len(),
        count,
        "one is the mask, one that of the lines, two are of what covers the ground, two of its photos, one of the slopes, five of the air, and one of the aurora"
    );
    let looks: Vec<u32> = all.iter().filter(|i| i[0] as u16 == op::LOAD && images.contains(&i[3])).map(|i| i[2]).collect();
    // (What covers the ground has numbers in a block, too, which are loaded one by one, and so have its photos.)
    let places: Vec<u32> = all.iter().filter(|i| i[0] as u16 == op::ACCESS_CHAIN && images.contains(&i[3])).map(|i| i[2]).collect();
    for i in all {
        match i[0] as u16 {
            op::VARIABLE if images.contains(&i[2]) => {}
            // (That it may be read with 16 bits is said of what is loaded.)
            op::NAME | op::DECORATE if images.contains(&i[1]) || looks.contains(&i[1]) || places.contains(&i[1]) => {}
            op::LOAD | op::ACCESS_CHAIN if images.contains(&i[3]) => {}
            op::LOAD if places.contains(&i[3]) => out.extend([3 << 16 | u32::from(op::UNDEF), i[1], i[2]]),
            op::IMAGE_READ | op::IMAGE_SAMPLE_EXPLICIT_LOD | op::IMAGE_GATHER if looks.contains(&i[3]) => {
                out.extend([3 << 16 | u32::from(op::UNDEF), i[1], i[2]]);
            }
            _ => out.extend(i),
        }
    }
    out
}

/// The vertex program without the stars, likewise: where there are none no pipeline has a place for them.
fn without_stars(program: &[u32]) -> Vec<u32> {
    let mut out = Vec::from(&program[..5]);
    let all = instructions(program);
    let bound: Vec<u32> = all.iter().filter(|i| i[0] as u16 == op::VARIABLE && i[3] == STORAGE_BUFFER).map(|i| i[2]).collect();
    let [buffer] = bound[..] else { panic!("{} buffers", bound.len()) };
    let parts: Vec<u32> = all.iter().filter(|i| i[0] as u16 == op::ACCESS_CHAIN && i[3] == buffer).map(|i| i[2]).collect();
    for i in all {
        match i[0] as u16 {
            op::VARIABLE if i[2] == buffer => {}
            op::NAME | op::DECORATE if i[1] == buffer => {}
            op::ACCESS_CHAIN if i[3] == buffer => {}
            op::LOAD if parts.contains(&i[3]) => out.extend([3 << 16 | u32::from(op::UNDEF), i[1], i[2]]),
            _ => out.extend(i),
        }
    }
    out
}

/// The whole program with other defaults for its specialization constants. A
/// driver that is told nothing else takes those.
fn with_defaults(program: &[u32], values: &[u32]) -> Vec<u32> {
    let mut out = program.to_vec();
    let mut value_of = BTreeMap::new();
    let mut at = 5;
    while at < out.len() {
        let (len, op) = (out[at] >> 16, out[at] as u16);
        match op {
            op::DECORATE if out[at + 2] == 1 => {
                value_of.insert(out[at + 1], values[out[at + 3] as usize]);
            }
            op::SPEC_CONSTANT_TRUE | op::SPEC_CONSTANT_FALSE => {
                let op = if value_of[&out[at + 2]] != 0 { op::SPEC_CONSTANT_TRUE } else { op::SPEC_CONSTANT_FALSE };
                out[at] = len << 16 | op as u32;
            }
            op::SPEC_CONSTANT => out[at + 3] = value_of[&out[at + 2]],
            _ => {}
        }
        at += len as usize;
    }
    out
}

/// The numbers a picture consists of, as it stores them.
fn numbers(eng: &Engine) -> Vec<u32> {
    let bytes = eng.pixels();
    match eng.output() {
        OutputMode::LinearHdr => bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32).collect(),
        OutputMode::SdrSrgb => bytes.iter().map(|b| *b as u32).collect(),
        OutputMode::Hdr10Pq | OutputMode::SdrSrgb10 => {
            let pixels = bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            pixels.flat_map(|p| [p & 1023, p >> 10 & 1023, p >> 20 & 1023]).collect()
        }
    }
}

/// The same picture as from the whole program, whose settings the driver works
/// out by itself: nothing that shows was cut away, and every number of steps
/// arrived.
///
/// The same but for rounding: a driver may calculate with constants in another
/// order. SwiftShader does. Over all sets of parts, outputs and tiers at most
/// 0.14% of a picture's numbers differed: encoded ones by 1, half floats by up to
/// 5 of their steps (0.5%), and by more than 2 at two in 98 304.
#[test]
fn e2e_a_cut_program_draws_what_the_whole_one_draws() {
    let _gpu = gpu_lock();
    let mut engines = OUTPUTS.map(|output| (engine(output), engine(output)));
    // Without any, with that of the land, and with that of the lines too; all three with the slopes; and all of these
    // with a table of the air. (The kinds of images are still named.)
    let programs = [false, true].map(|table| {
        let of = |relief| [1, 2, 3].map(|first| without_images(&GLOBE_FRAG, first, relief, table));
        [false, true].map(of)
    });
    let images = programs.each_ref().map(|six| six.each_ref().map(|three| three.each_ref().map(|program| of_images(program))));
    // (How far away the ground is comes out of the place of the land's mask, and which way is up there out of that of the lines: a look more for
    // each, and no image more.)
    let plain = [[(4, 0, 0), (4, 1, 2), (4, 2, 5)], [(4, 1, 5), (4, 2, 7), (4, 3, 10)]];
    assert_eq!(images, [plain, plain.map(|three| three.map(|(kinds, images, looks)| (kinds, images + 6, looks + 6)))]);
    let no_stars = without_stars(&GLOBE_VERT);
    assert_eq!((buffers_of(&GLOBE_VERT), buffers_of(&no_stars)), (1, 0));
    // Each set with one of the first three outputs. The fourth differs from the
    // second in the steps of its dithering only.
    let (flat, steep): (Vec<_>, Vec<_>) = sets().enumerate().partition(|(_, features)| !features.contains(Features::RELIEF));
    let (moonless, moonlit): (Vec<_>, Vec<_>) = flat.into_iter().partition(|(_, features)| !features.contains(Features::MOON));
    let (without, with): (Vec<_>, Vec<_>) = moonless.into_iter().partition(|(_, features)| !has_lines(*features));
    let usual = without.iter().map(|(n, features)| (*n, *features, n % 3));
    let finer = without.iter().filter(|(n, features)| n % 3 == 0 && features.contains(Features::DITHER));
    // Of those with lines, which are twice as many, every third, with the Moon every fifth, and with relief,
    // which are as many as all others, every eleventh.
    let with = with.iter().step_by(3).map(|(n, features)| (*n, *features, n / 3 % 3));
    let moonlit = moonlit.iter().step_by(5).map(|(n, features)| (*n, *features, n / 5 % 3));
    let steep = steep.iter().step_by(11).map(|(n, features)| (*n, *features, n / 11 % 3));
    // And every eleventh of those with air once more, with that out of a table.
    let airy = sets().enumerate().filter(|(_, features)| features.contains(Features::ATMOSPHERE)).step_by(11);
    let tables = airy.map(|(n, features)| (n, features.with(Features::AIR_TABLE).with(Features::AURORA_IMAGE), n / 11 % 3));
    let (mut worst, mut starry, mut with_a_table) = (0.0f64, 0, 0);
    for (n, features, output) in
        usual.chain(finer.map(|(n, features)| (*n, *features, 3))).chain(with).chain(moonlit).chain(steep).chain(tables)
    {
        let (cut, whole) = &mut engines[output];
        let output = cut.output();
        // (Every second time that there are planets there are stars, too.)
        let has_stars = features.contains(Features::PLANETS) && n / 5 % 2 == 0;
        let features = if has_stars { features.with(Features::STARS) } else { features };
        starry += u32::from(has_stars);
        let what = format!("{features:?}, {output:?}");
        let place = match features.contains(Features::ICE) {
            _ if has_lines(features) => ALASKA,
            true => SVALBARD,
            false => NORWAY,
        };
        let frame = frame_over(place, features.contains(Features::AURORA), features, n as u8 / 3 % (MAX_TIER + 1), output);
        cut.render(&frame).unwrap();

        let settings = frame.packets()[0].key.spec;
        let replaced = Arc::new(Mutex::new(0));
        let count = replaced.clone();
        for (part, switch) in PARTS {
            let is_told = part != Features::DITHER || output != OutputMode::LinearHdr;
            assert!(!is_told || settings[switch as usize] == u32::from(features.contains(part)), "{what}: {part:?} is not in sight");
        }
        let table = frame.air.is_some();
        with_a_table += u32::from(table);
        let on_land = usize::from(features.contains(Features::LAND)) + usize::from(has_lines(features));
        let program = &programs[usize::from(table)][usize::from(features.contains(Features::RELIEF))][on_land];
        let vert = if has_stars { &GLOBE_VERT[..] } else { &no_stars };
        let uncut = [with_defaults(vert, &settings), with_defaults(program, &settings)];
        // Only the two programs that draw the picture are changed. What fills a table of the air for the
        // first such picture stays as it is.
        let mut room = vec![0; GLOBE_FRAG.len()];
        let mut cut_down = |program| atlas_spirv::cut(program, &settings[..atlas_globe::SPEC_WORDS], &mut room).unwrap().to_vec();
        let own = [cut_down(&GLOBE_VERT), cut_down(&GLOBE_FRAG)];
        let _watching = change_programs(move |given| {
            let which = own.iter().position(|program| program[..] == *given)?;
            *count.lock().unwrap() += 1;
            Some(uncut[which].clone())
        });
        whole.render(&frame).unwrap();
        assert_eq!(*replaced.lock().unwrap(), 2, "{what}: one for each stage");

        let (cut, whole) = (numbers(cut), numbers(whole));
        let apart: Vec<u32> = cut.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b)).filter(|d| *d > 0).collect();
        let most = if output == OutputMode::LinearHdr { 8 } else { 1 };
        assert!(apart.iter().all(|d| *d <= most), "{what}: up to {:?} steps apart", apart.iter().max());
        assert!(apart.len() <= cut.len() / 200, "{what}: {} of {} numbers differ", apart.len(), cut.len());
        worst = worst.max(apart.len() as f64 / cut.len() as f64);
    }
    println!("{:.2}% of the numbers of a picture differ at most, {starry} of them with stars, {with_a_table} with a table", 100.0 * worst);
    assert!(starry > 20 && with_a_table > 80, "{starry} with stars, {with_a_table} with a table");
    // Every part shows in the view it is judged in, or this would prove less
    // than it says.
    let all = PARTS.iter().fold(Features::STARS, |all, (part, _)| all.with(*part));
    let (eng, _) = &mut engines[1];
    for part in PARTS.map(|(part, _)| part).into_iter().chain([Features::STARS]) {
        let mut picture = |features| {
            let place = match part {
                Features::ICE => SVALBARD,
                Features::RIVERS | Features::BORDERS => ALASKA,
                _ => NORWAY,
            };
            eng.render(&frame_over(place, part == Features::AURORA, features, 0, OutputMode::SdrSrgb)).unwrap();
            numbers(eng)
        };
        let (with, without) = (picture(all), picture(all.without(part)));
        let differ = with.iter().zip(&without).filter(|(a, b)| a != b).count();
        // The sun is a few pixels, and all there is of it. The Moon is a thin crescent beside it, in
        // more than one. A planet is no larger than the sun. A line is narrow.
        let least = match part {
            Features::SUN | Features::PLANETS | Features::STARS => 9,
            Features::MOON => 3,
            Features::RIVERS | Features::BORDERS => 200,
            _ => with.len() / 100,
        };
        assert!(differ > least, "{part:?} shows in {differ} of {} numbers", with.len());
    }
}
