//! What the driver is given to compile: the parts that are on, and nothing of
//! the others (`atlas_spirv`, `docs/parts/spirv.md`). The programs are looked at
//! on their way into the driver.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::vulkan_trace::answers::change_programs;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::Geodetic;
use atlas_globe::MAX_TIER;
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_globe::shaders_gen::{GLOBE_FRAG, GLOBE_VERT};
use atlas_math::DVec3;
use e2e::land::World;
use e2e::spirv::{Module, op};
use e2e::{SUN, gpu_lock};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// The parts, and the specialization constant that switches each of them. (Lakes have none: they
/// take away from the land before the globe looks at it.)
const PARTS: [(Features, u32); 7] = [
    (Features::ATMOSPHERE, 0),
    (Features::GRATICULE, 1),
    (Features::AURORA, 5),
    (Features::DITHER, 7),
    (Features::SUN, 8),
    (Features::LAND, 10),
    (Features::ICE, 11),
];
const OUTPUT_MODE: u32 = 4;
/// Where a program keeps what it is connected with, but for buffers (a storage class).
const UNIFORM_CONSTANT: u32 = 0;
const OUTPUTS: [OutputMode; 4] = [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::Hdr10Pq, OutputMode::SdrSrgb10];
const SIZE: (u32, u32) = (192, 128);

/// Every set of parts, but for ice without the land that it would be on: that is the set
/// without ice (`e2e_lakes_or_ice_that_are_off_are_not_there`).
fn sets() -> impl Iterator<Item = Features> {
    let all = (0..1 << PARTS.len()).map(|set| {
        let on = PARTS.iter().enumerate().filter(|(n, _)| set >> n & 1 == 1);
        on.fold(Features::NONE, |features, (_, (part, _))| features.with(*part))
    });
    all.filter(|features| features.contains(Features::LAND) || !features.contains(Features::ICE))
}

/// One that has everything a frame may ask for, whatever is on.
fn engine(output: OutputMode) -> Engine {
    let mut engine = e2e::engine(SIZE.0, SIZE.1, output);
    engine.set_land(Some(&World::everything().corners)).unwrap();
    engine
}

/// Northern Norway from 300 km up: at night, when an aurora shows, or by day,
/// when all else does, the sun over the horizon included.
fn frame(night: bool, features: Features, tier: u8, output: OutputMode) -> Frame {
    frame_over(NORWAY, night, features, tier, output)
}

/// Where a picture is taken from: there is little ice in that of Norway, and much in the other.
const NORWAY: [f64; 2] = [69.6, 19.0];
const SVALBARD: [f64; 2] = [75.0, 14.0];

fn frame_over([lat, lon]: [f64; 2], night: bool, features: Features, tier: u8, output: OutputMode) -> Frame {
    let camera = Camera::from_geodetic(Geodetic::from_degrees(lat, lon, 300_000.0), 0.3, -0.35, 0.0, 1.2);
    let up = camera.pos.normalize();
    let east = DVec3::Z.cross(up).normalize();
    let ahead = camera.forward() + camera.up() * 0.5 + camera.right() * 0.6;
    let (sun_dir, exposure) = if night { (east - up * 0.5, NIGHT_EXPOSURE) } else { (ahead, 1.0) };
    let view = View { camera, width: SIZE.0, height: SIZE.1, sun_dir: sun_dir.normalize(), sun_illuminance: SUN, exposure };
    let mut frame = Frame::new();
    let scene = Scene { sky: Sky { kp: 5.0, seconds: 40.0 }, land: Some(&World::everything().land) };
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
    for output in OUTPUTS {
        let mut eng = engine(output);
        for (n, features) in sets().enumerate() {
            let what = format!("{features:?}, {output:?}");
            let frame = frame(true, features, n as u8 % (MAX_TIER + 1), output);
            let programs = handed_over(|| {
                eng.render(&frame).unwrap();
                eng.render(&frame).unwrap();
            });
            if features.contains(Features::DITHER) && output == OutputMode::LinearHdr {
                assert_eq!(programs.len(), 0, "{what}: this output is never dithered, so the program is there already");
                continue;
            }
            let [vert, frag] = &programs[..] else { panic!("{what}: {} programs instead of one for each stage", programs.len()) };
            assert!(vert[..] == GLOBE_VERT[..], "{what}: the vertex shader has no parts");

            let given = Module::parse(frag).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(given.settings(), [].into(), "{what}: settings that are left to the driver");
            let runs = given.reachable(&[]).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(given.blocks(), *runs.blocks(), "{what}: code that can never run");

            let mut fixed: Vec<(u32, u32)> = PARTS.iter().map(|(part, switch)| (*switch, u32::from(features.contains(*part)))).collect();
            fixed.push((OUTPUT_MODE, output.encoding()));
            let expected = whole.reachable(&fixed).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(runs.blocks(), expected.blocks(), "{what}: not the code of the parts that are on");
            assert_eq!((runs.instructions(), runs.loops()), (expected.instructions(), expected.loops()), "{what}");
        }
    }
}

/// What a program has to do with pictures that others have drawn: the types of such
/// pictures, the variables that are one, and the places where it looks at one.
fn of_images(program: &[u32]) -> (usize, usize, usize) {
    let instructions = instructions(program);
    let count = |what: &dyn Fn(&[u32]) -> bool| instructions.iter().filter(|i| what(i)).count();
    let variable = |i: &[u32]| i[0] as u16 == op::VARIABLE && i[3] == UNIFORM_CONSTANT;
    (count(&|i| i[0] as u16 == op::TYPE_IMAGE), count(&variable), count(&|i| i[0] as u16 == op::IMAGE_READ))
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

/// Rule 6 for what a program is connected with: without land no driver hears that
/// there could be an image of it. (One that did would look for it where nothing is.)
#[test]
fn e2e_the_driver_hears_of_the_land_only_where_there_is_some() {
    let _gpu = gpu_lock();
    assert_eq!(of_images(&GLOBE_FRAG), (1, 1, 1), "the shipped program looks at one image");
    for output in [OutputMode::SdrSrgb, OutputMode::LinearHdr] {
        let mut eng = engine(output);
        for features in [Features::NONE, Features::ALL.with(Features::SUN), Features::LAND, Features::ALL.with(Features::LAND)] {
            let frame = frame(false, features, 1, output);
            assert_eq!(frame.tiles().is_empty(), !features.contains(Features::LAND), "{features:?}");
            let programs = handed_over(|| {
                eng.render(&frame).unwrap();
            });
            let (_, variables, reads) = of_images(&programs[1]);
            let land = usize::from(features.contains(Features::LAND));
            assert_eq!((variables, reads), (land, land), "{features:?}, {output:?}");
        }
    }
}

/// The program without the image it looks at. What it would find there is anything.
///
/// The whole program names that image, and where there is no land no pipeline has a
/// place for it: such a program must not be handed over then, whether the code that
/// looks at the image can run or not (Vulkan's specification, "Descriptor Set Interface").
/// SwiftShader ends the process. So the comparison below takes the image out where
/// land is off. That changes no number of the picture, since the code cannot run, and
/// hides nothing: that the engine leaves the image out itself is what the test above
/// is for.
fn without_its_image(program: &[u32]) -> Vec<u32> {
    let mut out = Vec::from(&program[..5]);
    let all = instructions(program);
    let image = all.iter().find(|i| i[0] as u16 == op::VARIABLE && i[3] == UNIFORM_CONSTANT).expect("the image")[2];
    let looks: Vec<u32> = all.iter().filter(|i| i[0] as u16 == op::LOAD && i[3] == image).map(|i| i[2]).collect();
    for i in all {
        match i[0] as u16 {
            op::VARIABLE if i[2] == image => {}
            op::NAME | op::DECORATE if i[1] == image => {}
            op::LOAD if i[3] == image => {}
            op::IMAGE_READ if looks.contains(&i[3]) => out.extend([3 << 16 | u32::from(op::UNDEF), i[1], i[2]]),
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
    let no_image = without_its_image(&GLOBE_FRAG);
    assert_eq!(of_images(&no_image), (1, 0, 0));
    // Each set with one of the first three outputs. The fourth differs from the
    // second in the steps of its dithering only.
    let usual = sets().enumerate().map(|(n, features)| (n, features, n % 3));
    let finer = sets().enumerate().filter(|(n, features)| n % 3 == 0 && features.contains(Features::DITHER));
    for (n, features, output) in usual.chain(finer.map(|(n, features)| (n, features, 3))) {
        let (cut, whole) = &mut engines[output];
        let output = cut.output();
        let what = format!("{features:?}, {output:?}");
        let place = if features.contains(Features::ICE) { SVALBARD } else { NORWAY };
        let frame = frame_over(place, features.contains(Features::AURORA), features, n as u8 / 3 % (MAX_TIER + 1), output);
        cut.render(&frame).unwrap();

        let settings = frame.packets()[0].key.spec;
        let replaced = Arc::new(Mutex::new(0));
        let count = replaced.clone();
        let program = if features.contains(Features::LAND) { &GLOBE_FRAG[..] } else { &no_image };
        let program = with_defaults(program, &settings);
        let _watching = change_programs(move |given| {
            (given[..] != GLOBE_VERT[..]).then(|| {
                *count.lock().unwrap() += 1;
                program.clone()
            })
        });
        whole.render(&frame).unwrap();
        assert_eq!(*replaced.lock().unwrap(), 1, "{what}");

        let (cut, whole) = (numbers(cut), numbers(whole));
        let apart: Vec<u32> = cut.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b)).filter(|d| *d > 0).collect();
        let most = if output == OutputMode::LinearHdr { 8 } else { 1 };
        assert!(apart.iter().all(|d| *d <= most), "{what}: up to {:?} steps apart", apart.iter().max());
        assert!(apart.len() <= cut.len() / 200, "{what}: {} of {} numbers differ", apart.len(), cut.len());
    }
    // Every part shows in the view it is judged in, or this would prove less
    // than it says.
    let all = PARTS.iter().fold(Features::NONE, |all, (part, _)| all.with(*part));
    let (eng, _) = &mut engines[1];
    for (part, _) in PARTS {
        let mut picture = |features| {
            let place = if part == Features::ICE { SVALBARD } else { NORWAY };
            eng.render(&frame_over(place, part == Features::AURORA, features, 0, OutputMode::SdrSrgb)).unwrap();
            numbers(eng)
        };
        let (with, without) = (picture(all), picture(all.without(part)));
        let differ = with.iter().zip(&without).filter(|(a, b)| a != b).count();
        // The sun is a few pixels, and all there is of it.
        let least = if part == Features::SUN { 9 } else { with.len() / 100 };
        assert!(differ > least, "{part:?} shows in {differ} of {} numbers", with.len());
    }
}
