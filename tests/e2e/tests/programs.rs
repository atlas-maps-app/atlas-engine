//! What the driver is given to compile: the parts that are on, and nothing of
//! the others (`atlas_spirv`, `docs/parts/spirv.md`). The programs are looked at
//! on their way into the driver.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::vulkan_trace::answers::change_programs;
use atlas_engine::{Engine, Settings, build_frame_under};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::Geodetic;
use atlas_globe::MAX_TIER;
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_globe::shaders_gen::{GLOBE_FRAG, GLOBE_VERT};
use atlas_math::DVec3;
use e2e::spirv::{Module, op};
use e2e::{SUN, engine, gpu_lock};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// The parts, and the specialization constant that switches each of them.
const PARTS: [(Features, u32); 5] =
    [(Features::ATMOSPHERE, 0), (Features::GRATICULE, 1), (Features::AURORA, 5), (Features::DITHER, 7), (Features::SUN, 8)];
const OUTPUT_MODE: u32 = 4;
const OUTPUTS: [OutputMode; 4] = [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::Hdr10Pq, OutputMode::SdrSrgb10];
const SIZE: (u32, u32) = (192, 128);

/// Every set of parts.
fn sets() -> impl Iterator<Item = Features> {
    (0..1 << PARTS.len()).map(|set| {
        let on = PARTS.iter().enumerate().filter(|(n, _)| set >> n & 1 == 1);
        on.fold(Features::NONE, |features, (_, (part, _))| features.with(*part))
    })
}

/// Northern Norway from 300 km up: at night, when an aurora shows, or by day,
/// when all else does, the sun over the horizon included.
fn frame(night: bool, features: Features, tier: u8, output: OutputMode) -> Frame {
    let camera = Camera::from_geodetic(Geodetic::from_degrees(69.6, 19.0, 300_000.0), 0.3, -0.35, 0.0, 1.2);
    let up = camera.pos.normalize();
    let east = DVec3::Z.cross(up).normalize();
    let ahead = camera.forward() + camera.up() * 0.5 + camera.right() * 0.6;
    let (sun_dir, exposure) = if night { (east - up * 0.5, NIGHT_EXPOSURE) } else { (ahead, 1.0) };
    let view = View { camera, width: SIZE.0, height: SIZE.1, sun_dir: sun_dir.normalize(), sun_illuminance: SUN, exposure };
    let mut frame = Frame::new();
    build_frame_under(&mut frame, &view, &Sky { kp: 5.0, seconds: 40.0 }, &Settings { features, tier, output }).unwrap();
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
        let mut eng = engine(SIZE.0, SIZE.1, output);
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
    let mut engines = OUTPUTS.map(|output| (engine(SIZE.0, SIZE.1, output), engine(SIZE.0, SIZE.1, output)));
    // Each set with one of the first three outputs. The fourth differs from the
    // second in the steps of its dithering only.
    let usual = sets().enumerate().map(|(n, features)| (n, features, n % 3));
    let finer = sets().enumerate().filter(|(n, features)| n % 3 == 0 && features.contains(Features::DITHER));
    for (n, features, output) in usual.chain(finer.map(|(n, features)| (n, features, 3))) {
        let (cut, whole) = &mut engines[output];
        let output = cut.output();
        let what = format!("{features:?}, {output:?}");
        let frame = frame(features.contains(Features::AURORA), features, n as u8 / 3 % (MAX_TIER + 1), output);
        cut.render(&frame).unwrap();

        let settings = frame.packets()[0].key.spec;
        let replaced = Arc::new(Mutex::new(0));
        let count = replaced.clone();
        let _watching = change_programs(move |program| {
            (program[..] != GLOBE_VERT[..]).then(|| {
                *count.lock().unwrap() += 1;
                with_defaults(&GLOBE_FRAG, &settings)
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
            eng.render(&frame(part == Features::AURORA, features, 0, OutputMode::SdrSrgb)).unwrap();
            numbers(eng)
        };
        let (with, without) = (picture(all), picture(all.without(part)));
        let differ = with.iter().zip(&without).filter(|(a, b)| a != b).count();
        // The sun is a few pixels, and all there is of it.
        let least = if part == Features::SUN { 9 } else { with.len() / 100 };
        assert!(differ > least, "{part:?} shows in {differ} of {} numbers", with.len());
    }
}
