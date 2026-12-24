//! What the driver is given to compile: the parts that are on, and nothing of
//! the others (`atlas_spirv`, `docs/parts/spirv.md`). The programs are looked at
//! on their way into the driver.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::vulkan_trace::answers::change_programs;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::Geodetic;
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_globe::shaders_gen::{GLOBE_FRAG, GLOBE_VERT};
use atlas_globe::{MAX_TIER, pipeline_key};
use atlas_land::paint;
use atlas_land::shaders_gen::{COVER_FRAG, COVER_VERT, LAND_VERT, LINE_FRAG, LINE_VERT};
use atlas_math::DVec3;
use atlas_names::shaders_gen::{NAME_FRAG, NAME_VERT};
use e2e::land::World;
use e2e::life::{few_hills, few_names, norway};
use e2e::spirv::{Module, op};
use e2e::{SUN, gpu_lock};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// The parts, and the specialization constant that switches each of them. (Lakes have none: they
/// take away from the land before the globe looks at it.)
const PARTS: [(Features, u32); 10] = [
    (Features::ATMOSPHERE, 0),
    (Features::GRATICULE, 1),
    (Features::AURORA, 5),
    (Features::DITHER, 7),
    (Features::SUN, 8),
    (Features::LAND, 10),
    (Features::ICE, 11),
    (Features::RIVERS, 12),
    (Features::BORDERS, 13),
    (Features::RELIEF, 14),
];
/// Those that are on the land, and nothing without it.
const ON_LAND: [Features; 3] = [Features::ICE, Features::RIVERS, Features::BORDERS];
const OUTPUT_MODE: u32 = 4;
/// Where a program keeps what it is connected with, but for buffers (a storage class).
const UNIFORM_CONSTANT: u32 = 0;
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
    few_hills().given_to(&mut engine);
    engine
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

fn frame_over([lat, lon]: [f64; 2], night: bool, features: Features, tier: u8, output: OutputMode) -> Frame {
    let camera = Camera::from_geodetic(Geodetic::from_degrees(lat, lon, 300_000.0), 0.3, -0.35, 0.0, 1.2);
    let up = camera.pos.normalize();
    let east = DVec3::Z.cross(up).normalize();
    let ahead = camera.forward() + camera.up() * 0.5 + camera.right() * 0.6;
    let (sun_dir, exposure) = if night { (east - up * 0.5, NIGHT_EXPOSURE) } else { (ahead, 1.0) };
    let view = View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir: sun_dir.normalize(), sun_illuminance: SUN, exposure };
    let mut frame = Frame::new();
    let (sky, land) = (Sky { kp: 5.0, seconds: 40.0 }, Some(&World::with_lines().land));
    let scene = Scene { sky, land, relief: atlas_relief::side(few_hills().levels()), ..Scene::default() };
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
    for (nth, output) in OUTPUTS.into_iter().enumerate() {
        let mut eng = engine(output);
        // (The sets with lines are twice as many as all others. Each of them has its turn with one
        // output, and the others with all. With relief there are as many again, of which 106 have a
        // turn: with each output any two parts but the land are in all four ways there. The same set
        // with and without dithering has the same turn, for the reason below.)
        let turn = |(n, features): &(usize, Features)| match features.contains(Features::RELIEF) {
            true => (n / 16 * 8 + n % 8) % 11 == nth,
            false => !has_lines(*features) || n % OUTPUTS.len() == nth,
        };
        for (n, features) in sets().enumerate().filter(turn) {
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
            let (_, images, looks) = of_images(frag);
            assert_eq!((images, looks), images_of(features), "{what}: images that nobody has given it");
        }
    }
}

/// How many images a program with these parts asks for, and in how many places it looks at them:
/// the mask of the land, one image for both kinds of lines, and the slopes of the ground.
fn images_of(features: Features) -> (usize, usize) {
    let on = |part| usize::from(features.contains(part));
    let (land, lines, relief) = (on(Features::LAND), on(Features::RIVERS) + on(Features::BORDERS), on(Features::RELIEF));
    (land + lines.min(1) + relief, land + lines + relief)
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
    assert_eq!(programs, 576 * OUTPUTS.len() * (usize::from(MAX_TIER) + 1), "every set of parts with every output and tier");
}

/// The document says how large the programs are, and what is left of the globe's when parts are off.
/// Whoever changes a shader does not see that this is no longer true.
#[test]
fn e2e_the_document_says_how_large_the_programs_are() {
    let said = include_str!("../../../docs/parts/spirv.md").split_whitespace().collect::<Vec<_>>().join(" ");
    let commas = |n: usize| if n < 1000 { n.to_string() } else { format!("{},{:03}", n / 1000, n % 1000) };
    let programs: [&[u32]; 9] =
        [&GLOBE_VERT, &GLOBE_FRAG, &LAND_VERT, &COVER_VERT, &COVER_FRAG, &LINE_VERT, &LINE_FRAG, &NAME_VERT, &NAME_FRAG];
    let bytes = programs.iter().map(|program| 4 * program.len()).sum();
    let packed = programs.iter().map(|program| atlas_spirv::packed_len(program)).sum();
    let mut right = vec![
        format!("The nine programs have {} bytes. In the application they take {} ", commas(bytes), commas(packed)),
        format!("| the whole shader | {} | |", commas(GLOBE_FRAG.len())),
    ];
    let (all, land) = (Features::ALL.with(Features::AURORA).with(Features::SUN), Features::LAND);
    let on_land = all.with(land).with(Features::ICE);
    let mut room = vec![0; GLOBE_FRAG.len()];
    for (parts, features) in [
        ("all", on_land.with(Features::RIVERS).with(Features::BORDERS).with(Features::RELIEF)),
        ("all but relief", on_land.with(Features::RIVERS).with(Features::BORDERS)),
        ("nor rivers and borders", on_land),
        ("nor ice", all.with(land)),
        ("nor any land", all),
        ("nor the sun", all.without(Features::SUN)),
        ("aurora", Features::AURORA),
        ("atmosphere and graticule", Features::ALL),
        ("atmosphere", Features::ATMOSPHERE),
        ("relief", Features::RELIEF),
        ("sun", Features::SUN),
        ("graticule", Features::GRATICULE),
        ("land, rivers and borders", land.with(Features::RIVERS).with(Features::BORDERS)),
        ("land and ice", land.with(Features::ICE)),
        ("land", land),
        ("none", Features::NONE),
    ] {
        let key = pipeline_key(features, MAX_TIER, OutputMode::LinearHdr);
        let program = atlas_spirv::cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize], &mut room).unwrap();
        let work = Module::parse(program).unwrap().reachable(&[]).unwrap().instructions();
        right.push(format!("| {parts} | {} | {} |", commas(program.len()), commas(work)));
    }
    right.retain(|line| !said.contains(line));
    assert!(right.is_empty(), "docs/parts/spirv.md does not say:\n{}", right.join("\n"));
}

/// What a program has to do with pictures that others have drawn: the types of such
/// pictures, the variables that are one, and the places where it looks at one.
fn of_images(program: &[u32]) -> (usize, usize, usize) {
    let instructions = instructions(program);
    let count = |what: &dyn Fn(&[u32]) -> bool| instructions.iter().filter(|i| what(i)).count();
    let variable = |i: &[u32]| i[0] as u16 == op::VARIABLE && i[3] == UNIFORM_CONSTANT;
    let look = |i: &[u32]| [op::IMAGE_READ, op::IMAGE_SAMPLE_EXPLICIT_LOD].contains(&(i[0] as u16));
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

/// No program asks whether an unsigned number is 0. Samsung's drivers for Xclipse before version 25 get
/// that wrong now and then, says [the list of what Dawn goes round in
/// drivers](https://raw.githubusercontent.com/google/dawn/main/src/dawn/native/Toggles.cpp)
/// (`vulkan_rewrite_unsigned_compare_zero`). Whether it is less than 1 is the same question.
#[test]
fn e2e_no_program_asks_whether_an_unsigned_number_is_nothing() {
    let programs: [(&str, &[u32]); 9] = [
        ("globe.vert", &GLOBE_VERT),
        ("globe.frag", &GLOBE_FRAG),
        ("land.vert", &LAND_VERT),
        ("cover.vert", &COVER_VERT),
        ("cover.frag", &COVER_FRAG),
        ("line.vert", &LINE_VERT),
        ("line.frag", &LINE_FRAG),
        ("name.vert", &NAME_VERT),
        ("name.frag", &NAME_FRAG),
    ];
    let mut questions = 0;
    for (name, program) in programs {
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

/// Rule 6 for what a program is connected with: without land no driver hears that
/// there could be an image of it. (One that did would look for it where nothing is.)
/// And with land, but without lines, it does not hear that there could be one of those.
#[test]
fn e2e_the_driver_hears_of_the_land_only_where_there_is_some() {
    let _gpu = gpu_lock();
    // This was one image, looked at once, until there were lines. They are in another one, at
    // which the program looks in two places: for rivers before ice covers them, for borders after.
    // And there were two of one type until there was relief: its image is on the faces of a cube.
    assert_eq!(of_images(&GLOBE_FRAG), (2, 3, 4), "the shipped program looks at three images");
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
        ] {
            let frame = frame(false, features, 1, output);
            assert_eq!(frame.tiles().is_empty(), !features.contains(Features::LAND), "{features:?}");
            let programs = handed_over(|| {
                eng.render(&frame).unwrap();
            });
            let (_, variables, reads) = of_images(&programs[1]);
            assert_eq!((variables, reads), images_of(features), "{features:?}, {output:?}");
        }
    }
}

/// The programs that make the mask and draw the lines have no parts, but for what covers, which
/// is cut to what it paints. They are kept packed, and come out as they were.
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
    let expected = [mask(), mask(), vec![LINE_VERT.to_vec(), LINE_FRAG.to_vec()]].concat();
    assert_eq!(programs.len(), expected.len());
    for (n, (given, shipped)) in programs.iter().zip(&expected).enumerate() {
        assert!(given == shipped, "program {n} is another one than the shipped one");
    }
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
    assert!(globe.len() == 2 && globe[0][..] == GLOBE_VERT[..], "{} programs for the globe alone", globe.len());
    let programs = handed_over(|| {
        eng.render(&frame(Features::NAMES)).unwrap();
        eng.render(&frame(Features::NAMES)).unwrap();
    });
    assert_eq!(programs.len(), 2, "one for each stage, once");
    assert!(programs[0][..] == NAME_VERT[..] && programs[1][..] == NAME_FRAG[..], "other programs than the shipped ones");
}

/// The program without the images it looks at whose binding is `first` or a later one: 1 is the
/// mask, 2 that of the lines, and 3 leaves both. And without that of the slopes, which is in a set of its own,
/// but for `relief`. What it would find there is anything.
///
/// The whole program names those images, and where there is no land no pipeline has a
/// place for them, nor for the one of the lines where there are none: such a program must
/// not be handed over then, whether the code that looks at the image can run or not (Vulkan's
/// specification, "Descriptor Set Interface"). SwiftShader ends the process. So the comparison
/// below takes the images out where they are off. That changes no number of the picture, since
/// the code cannot run, and hides nothing: that the engine leaves the images out itself is what
/// the test above is for.
fn without_images(program: &[u32], first: u32, relief: bool) -> Vec<u32> {
    const BINDING: u32 = 33;
    const SET: u32 = 34;
    let mut out = Vec::from(&program[..5]);
    let all = instructions(program);
    let is_out = |i: &[u32]| (i[2] == BINDING && i[3] >= first) || (i[2] == SET && i[3] == 1 && !relief);
    let images: Vec<u32> = all.iter().filter(|i| i[0] as u16 == op::DECORATE && is_out(i)).map(|i| i[1]).collect();
    assert_eq!(images.len(), 3 - first as usize + usize::from(!relief), "one is the mask, one that of the lines, one of the slopes");
    let looks: Vec<u32> = all.iter().filter(|i| i[0] as u16 == op::LOAD && images.contains(&i[3])).map(|i| i[2]).collect();
    for i in all {
        match i[0] as u16 {
            op::VARIABLE if images.contains(&i[2]) => {}
            // (That it may be read with 16 bits is said of what is loaded.)
            op::NAME | op::DECORATE if images.contains(&i[1]) || looks.contains(&i[1]) => {}
            op::LOAD if images.contains(&i[3]) => {}
            op::IMAGE_READ | op::IMAGE_SAMPLE_EXPLICIT_LOD if looks.contains(&i[3]) => {
                out.extend([3 << 16 | u32::from(op::UNDEF), i[1], i[2]]);
            }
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
    // Without any, with that of the land, and with that of the lines too; and all three with the slopes.
    let programs = [false, true].map(|relief| [1, 2, 3].map(|first| without_images(&GLOBE_FRAG, first, relief)));
    let images = programs.each_ref().map(|three| three.each_ref().map(|program| of_images(program)));
    assert_eq!(images, [[(2, 0, 0), (2, 1, 1), (2, 2, 3)], [(2, 1, 1), (2, 2, 2), (2, 3, 4)]]);
    // Each set with one of the first three outputs. The fourth differs from the
    // second in the steps of its dithering only.
    let (flat, steep): (Vec<_>, Vec<_>) = sets().enumerate().partition(|(_, features)| !features.contains(Features::RELIEF));
    let (without, with): (Vec<_>, Vec<_>) = flat.into_iter().partition(|(_, features)| !has_lines(*features));
    let usual = without.iter().map(|(n, features)| (*n, *features, n % 3));
    let finer = without.iter().filter(|(n, features)| n % 3 == 0 && features.contains(Features::DITHER));
    // Of those with lines, which are twice as many, every third, and with relief every fifth.
    let with = with.iter().step_by(3).map(|(n, features)| (*n, *features, n / 3 % 3));
    let steep = steep.iter().step_by(5).map(|(n, features)| (*n, *features, n / 5 % 3));
    for (n, features, output) in usual.chain(finer.map(|(n, features)| (*n, *features, 3))).chain(with).chain(steep) {
        let (cut, whole) = &mut engines[output];
        let output = cut.output();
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
        let on_land = usize::from(features.contains(Features::LAND)) + usize::from(has_lines(features));
        let program = &programs[usize::from(features.contains(Features::RELIEF))][on_land];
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
        // The sun is a few pixels, and all there is of it. A line is narrow.
        let least = match part {
            Features::SUN => 9,
            Features::RIVERS | Features::BORDERS => 200,
            _ => with.len() / 100,
        };
        assert!(differ > least, "{part:?} shows in {differ} of {} numbers", with.len());
    }
}
