//! The pass in which things stand (docs/parts/depth.md): it changes nothing where nothing stands, costs
//! what it says, is not there while it is off, and comes through whatever happens to an engine.
//! And what is prepared before it is needed does not have to be made when it is.
#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, Report, answer, change_reports, change_surface_capabilities};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{
    DEFAULT_FRAME_TIMEOUT, Engine, FRAMES_IN_FLIGHT, GpuError, MAX_PIPELINES, Scene, Settings, SurfaceSource, build_frame_with,
    target_format,
};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::moon::moon_ecef;
use atlas_geo::planets::{Light, planets};
use atlas_geo::stars::to_ecef;
use atlas_geo::sun::sun_direction_ecef;
use atlas_measure::{AllocScope, heap_tracking_active};
use atlas_vk::*;
use e2e::failing::{FAILURE, command, fail_each_call};
use e2e::land::{World, from};
use e2e::life::{SDR, Simple, above, calls, few_hills, few_names, live, norway, shown_as};
use e2e::lines::LINES;
use e2e::middle::{by_the_middle, pixels_by_their_middle};
use e2e::names::Named;
use e2e::reference::srgb_eotf;
use e2e::{Rng, engine, gpu_lock, light_of, sky, surface_engine};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const OUTPUTS: [OutputMode; 4] = [SDR, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq, OutputMode::LinearHdr];
const GROUND: Features = LINES.with(Features::LAKES).with(Features::ICE);
const SKY: Features = Features::MOON.with(Features::PLANETS).with(Features::STARS).with(Features::SUN);

/// A frame in which something stands, as whoever draws that will say.
fn deep(mut frame: Frame) -> Frame {
    frame.deep = true;
    frame
}

/// The same frame twice: nothing stands in the first, and something in the second.
fn both(frame: impl Fn() -> Frame) -> [Frame; 2] {
    [frame(), deep(frame())]
}

/// Pictures of all kinds: what is in them, the view, what is on, and how active the aurora is.
fn pictures(size: (u32, u32)) -> Vec<(&'static str, View, Features, f32)> {
    let all = Features::ALL.with(GROUND).with(SKY).with(Features::NAMES).with(Features::RELIEF);
    // The evening of 26 March 2024: the Moon is full, and Venus and Jupiter are up.
    let by_night = |view: View, exposure| View { sun_dir: sun_direction_ecef(NIGHT), exposure, ..view };
    let fjord = |height, pitch| from(60.4, 5.3, height, [70.0, pitch, 60.0], size);
    // Every tenth pixel or so has a star in it, and one is a hundredth of a degree wide.
    let moon = by_night(from(35.0, 0.0, 50.0, [0.0, 0.0, 2.0], size), 3.0e3);
    let up = moon.camera.pos.normalize();
    let is_up = |planet: &&Light| planet.direction.dot(up) > 0.2;
    let brightest = planets(NIGHT).iter().filter(is_up).max_by(|a, b| a.light.total_cmp(&b.light)).expect("a planet").direction;
    let towards = |view: &View, direction: atlas_math::DVec3| {
        let place = view.camera.pos;
        let camera = atlas_camera::Camera::look_at(place, place + direction * 1.0e6, place.normalize(), view.camera.fov_y);
        View { camera, ..*view }
    };
    let low_sun = {
        let view = from(20.0, 140.0, 300.0, [0.0, 0.0, 50.0], size);
        // Just above the horizon.
        let up = view.camera.pos.normalize();
        let sun = (view.camera.forward() + up * 0.06).normalize();
        View { sun_dir: sun, ..view }
    };
    vec![
        ("the coast from 2 m", fjord(2.0, -1.0), all, 3.0),
        ("the coast from 400 m", fjord(400.0, -12.0), all, 3.0),
        ("nothing but the ground from 400 m", fjord(400.0, -12.0), Features::NONE, 3.0),
        ("Norway with its names", norway(0, size), all, 3.0),
        ("all of the Earth", above(40.0, 10.0, 2.0e7, -1.5, size), all, 3.0),
        ("the sun over the sea", low_sun, all, 3.0),
        ("northern lights", by_night(from(66.0, 20.0, 900.0, [0.0, 8.0, 70.0], size), 2.0e5), all, 8.0),
        ("stars by night, and the Milky Way", by_night(from(50.0, 10.0, 200.0, [180.0, 25.0, 40.0], size), 1.0e6), all, 0.0),
        ("the Moon", towards(&moon, moon_ecef(NIGHT) - moon.camera.pos), all, 0.0),
        ("a planet with its glare", View { exposure: 1.0e6, ..towards(&moon, brightest) }, all, 0.0),
    ]
}

/// Seconds since 1970.
const NIGHT: f64 = 1_711_483_200.0;

fn frame_of(view: &View, features: Features, tier: u8, kp: f32, output: OutputMode) -> Frame {
    frame_with(0, view, features, tier, kp, output)
}

/// The same for an engine that has so much of light and shadow on the ground.
fn frame_with(relief: u32, view: &View, features: Features, tier: u8, kp: f32, output: OutputMode) -> Frame {
    let lights = planets(NIGHT);
    let scene = Scene {
        sky: Sky { kp, seconds: 500.0 },
        land: Some(&World::with_lines().land),
        names: Some(&Named::shipped().chosen),
        houses: None,
        moon: features.contains(Features::MOON).then(|| moon_ecef(NIGHT)),
        planets: if features.contains(Features::PLANETS) { &lights } else { &[] },
        stars: Some((sky::shipped(), to_ecef(NIGHT))),
        relief,
        in_motion: false,
    };
    let mut frame = Frame::new();
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier, output }).expect("a frame");
    frame
}

/// Gives an engine all that there is.
fn full(mut eng: Engine) -> Engine {
    eng.set_land(Some(&World::with_lines().corners)).unwrap();
    eng.set_names(Some(&Named::shipped().words)).unwrap();
    eng.set_stars(Some(sky::shipped())).unwrap();
    few_hills().given_to(&mut eng);
    // The first frame brings light and shadow into their image, and when it is over, what it did that with goes.
    // (No picture here has the program that these are drawn with.)
    let others = frame_of(&norway(0, eng.size()), Features::GRATICULE, 0, 0.0, eng.output());
    for _ in 0..=FRAMES_IN_FLIGHT {
        eng.render(&others).unwrap();
    }
    eng
}

/// What a pixel gives off, for a white of 1, by the number of its 10 bits (SMPTE ST 2084, and BT.2408 for
/// white).
fn light_of_pq(code: f64) -> f64 {
    let p = (code.clamp(0.0, 1023.0) / 1023.0).powf(1.0 / 78.84375);
    ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.1593017578125) * 10_000.0 / 203.0
}

/// Whether two pixels differ by no more than a point of light may lose at the edge of its triangle, and by a step
/// of the output.
///
/// That triangle touches the circle in which there is light. There a pixel can have its middle inside, and some of
/// its samples outside: one of four that is 0.4 pixels away.
///
/// - The light of a point is a bell. Where so little of it is left that nobody sees it, it ends. For one of white
///   that is after 3.4 pixels, and 0.4 pixels further in it has e^(2 x 3.4 x 0.4) = 15 times as much. All but what
///   nobody sees is drawn: 14 times that. A quarter of it is 3.5 times.
/// - What is brighter than white has a glare too, which is g ((d + 8.927)^(-3/2) - 0.002 / g) at a place whose
///   distance, squared and in units of the bell, is d, for a g that says how much brighter (`globe.vert`). It ends
///   where that is nothing. And 0.4 pixels further in, for the g for which that is the most, it has 4.5e-4 of
///   white. A quarter of it is 1.1e-4.
///
/// Both can end at the same place, for a light a little brighter than white.
fn nearly(output: OutputMode, one: &[u8], other: &[u8]) -> bool {
    let most = 3.5 * sky::unseen(output) + 1.1e-4;
    let light = |code: f64| match output {
        SDR => srgb_eotf(code.min(255.0) / 255.0),
        OutputMode::SdrSrgb10 => srgb_eotf(code.min(1023.0) / 1023.0),
        OutputMode::Hdr10Pq => light_of_pq(code),
        // (Two halves that follow each other are one apart as numbers, too. Those below nothing count down.)
        OutputMode::LinearHdr => f64::from(light_of((code as u16).to_le_bytes())),
    };
    let [one, other] = [one, other].map(|pixel| sky::codes(output, pixel));
    one.into_iter().zip(other).all(|(a, b)| (light(a) - light(b)).abs() <= most + (light(a + 1.0) - light(a)).abs())
}

/// The programs for the globe, for lights in the sky and for names are the same in both passes, and where nothing
/// stands all four samples of a pixel show what one did: the picture is the same to the last bit, on every output
/// and whatever is in it. But for a pixel here and there at the edge of a star's light, where nobody sees it.
///
/// Vulkan does not promise that last bit: how a driver takes the mean of samples is left to it, and four numbers that
/// are the same could come back as the one beside them. The drivers that this has seen give back the same one. One
/// that does not needs a measure of its own here.
#[test]
fn e2e_nothing_changes_where_nothing_stands() {
    let _gpu = gpu_lock();
    let _middle = pixels_by_their_middle();
    let size = (200, 130);
    let points = Features::PLANETS.with(Features::STARS);
    let mut wrong = Vec::new();
    for output in OUTPUTS {
        let mut eng = full(engine(size.0, size.1, output));
        eng.set_depth(true).unwrap();
        let mut at_the_edge = 0;
        for (n, (what, view, features, kp)) in pictures(size).into_iter().enumerate() {
            for features in [features, features.without(points)] {
                let [flat, frame] = both(|| frame_with(eng.relief(), &view, features, (n % 3) as u8, kp, output));
                let first = eng.render(&flat).unwrap();
                let expected = eng.pixels().to_vec();
                let bytes = expected.len() / (size.0 * size.1) as usize;
                let colors: BTreeSet<&[u8]> = expected.chunks_exact(bytes).collect();
                assert!(colors.len() > 15 || features == Features::NONE, "{what}: {} colours in {output:?}", colors.len());
                let stats = eng.render(&frame).unwrap();
                let pairs = expected.chunks_exact(bytes).zip(eng.pixels().chunks_exact(bytes));
                let differ: Vec<(&[u8], &[u8])> = pairs.filter(|(a, b)| a != b).collect();
                // Without points of light no pixel may differ, and with them those at the edge of one.
                at_the_edge += if features.contains(points) { differ.len() } else { 0 };
                let more: Vec<_> = differ.iter().filter(|(a, b)| !features.contains(points) || !nearly(output, a, b)).collect();
                if let Some((a, b)) = more.first() {
                    let codes = [a, b].map(|pixel| sky::codes(output, pixel));
                    wrong.push(format!("{what} on {output:?}, {features:?}: {} pixels, the first {codes:?}", more.len()));
                }
                assert_eq!(
                    (stats.draw_calls, stats.vertices, stats.push_constant_bytes, stats.pipeline_binds, stats.passes),
                    (first.draw_calls, first.vertices, first.push_constant_bytes, first.pipeline_binds, first.passes),
                    "{what}"
                );
                // It was drawn with other programs, or this shows nothing.
                assert_eq!(stats.pipelines_created > 0, first.pipelines_created > 0, "{what}");
            }
        }
        // Of 260,000. (A step of 10 bits is a quarter of one of 8, so what is so little shows there four times as
        // often. Halves show the last bit of it.)
        let few = match output {
            SDR => 100,
            OutputMode::LinearHdr => 2_600,
            _ => 400,
        };
        if at_the_edge >= few {
            wrong.push(format!("{at_the_edge} pixels are different at the edges of lights on {output:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The image for lines is twice as wide in a land that has roads, so its passes are others, with depth too. They show the
/// same all the same, the roads among it.
#[test]
fn e2e_roads_do_not_change_where_nothing_stands() {
    let _gpu = gpu_lock();
    let _middle = pixels_by_their_middle();
    let drawn = [Simple::with_roads(), Simple::with_lines()].map(|land| {
        let mut eng = engine(200, 130, SDR);
        eng.set_land(Some(&land.world.corners)).unwrap();
        eng.set_depth(true).unwrap();
        let [flat, frame] = both(|| land.picture(&eng));
        eng.render(&flat).unwrap();
        let expected = eng.pixels().to_vec();
        assert!(eng.render(&frame).unwrap().pipelines_created > 1, "nothing was made for a pass with depth");
        assert!(eng.pixels() == expected, "another picture");
        expected
    });
    assert!(drawn[0] != drawn[1], "no road is to be seen");
}

/// What a driver gets that tells programs of samples, and not of pixels, is the same program for one that does as
/// Vulkan says: it draws the same picture, and it is whole.
#[test]
fn e2e_a_program_that_takes_the_middle_of_its_pixel_draws_the_same() {
    let _gpu = gpu_lock();
    let size = (200, 130);
    let of = |program: &[u32]| {
        let module = e2e::spirv::Module::parse(program).unwrap();
        module.reachable(&[]).unwrap().count_glsl(e2e::spirv::glsl::FLOOR)
    };
    let changed = by_the_middle(&atlas_globe::shaders_gen::GLOBE_FRAG).expect("it asks for its place");
    assert_eq!(of(&changed), of(&atlas_globe::shaders_gen::GLOBE_FRAG) + 1);
    assert_eq!(by_the_middle(&atlas_globe::shaders_gen::GLOBE_VERT), None);
    // (Without depth no driver has several samples to tell of.)
    let draw = || {
        let mut eng = full(engine(size.0, size.1, SDR));
        let draw = |(_, view, features, kp): (&str, View, Features, f32)| {
            eng.render(&frame_with(eng.relief(), &view, features, 1, kp, SDR)).unwrap();
            eng.pixels().to_vec()
        };
        pictures(size).into_iter().map(draw).collect::<Vec<_>>()
    };
    let right = draw();
    let _changed = atlas_engine::vulkan_trace::answers::change_programs(by_the_middle);
    assert!(draw() == right, "another picture");
}

/// Without a frame that needs it depth is a word in the engine. With one it is a pass, two images as large as the
/// target with four samples for a pixel, what connects them with the target, and a second program for each that
/// draws what is seen. From then on a frame makes nothing and asks nobody for memory.
#[test]
fn e2e_depth_costs_what_it_says() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let size = (200, 130);
    for output in OUTPUTS {
        let mut eng = engine(size.0, size.1, output);
        let features = Features::ALL.with(Features::GRATICULE);
        let [flat, frame] = both(|| frame_of(&norway(0, size), features, 1, 0.0, output));
        eng.render(&flat).unwrap();
        let without = live(&eng);
        eng.set_depth(true).unwrap();
        eng.render(&flat).unwrap();
        assert_eq!(live(&eng), without, "nothing stands yet");
        assert_eq!(eng.render(&frame).unwrap().pipelines_created, 1);
        let with = live(&eng);
        // Four samples of colour and of depth.
        let pixels = u64::from(size.0 * size.1);
        let bytes = 4 * pixels * (u64::from(target_format(output).1) + 4);
        let more = with.live_bytes - without.live_bytes;
        // (Drivers may round it up.)
        assert!((bytes..bytes + 128 * 1024).contains(&more), "{output:?}: {more} bytes instead of {bytes}");
        assert_eq!(with.live_allocations - without.live_allocations, 2, "{output:?}");
        // Two images with a view each, the pass, a framebuffer and a program.
        assert_eq!(with.live_objects - without.live_objects, 2 * 2 + 3, "{output:?}");
        for _ in 0..5 {
            for frame in [&frame, &flat] {
                let scope = AllocScope::begin();
                let stats = eng.render(frame).unwrap();
                assert_eq!((stats.pipelines_created, stats.heap_allocs, scope.allocs(), stats.upload_bytes), (0, 0, 0, 0));
            }
        }
        assert_eq!(live(&eng), with, "a frame made something that stayed");
        eng.set_depth(false).unwrap();
        assert_eq!(live(&eng), without, "{output:?}: something is left of depth");
        assert_eq!(eng.render(&frame).err(), Some(GpuError::FrameMismatch));
        eng.render(&flat).unwrap();
    }
}

/// All that the driver is told about a frame, word for word, but for how much time is left to wait.
fn told(eng: &mut Engine, frame: &Frame) -> Vec<String> {
    let journal = journal::record();
    eng.render(frame).unwrap();
    let without_time = |line: String| match command(&line) {
        "vkWaitForFences" => line.rsplit_once(", ").expect("a time").0.to_string(),
        _ => line,
    };
    journal.take().into_iter().map(without_time).collect()
}

/// Rule 6 for depth: a frame in which nothing stands is drawn as if there were no such thing, in every word that the
/// driver is told, also right after one in which something does.
#[test]
fn e2e_depth_that_is_off_is_not_there() {
    let _gpu = gpu_lock();
    let size = (200, 130);
    let [mut eng, mut innocent] = [0; 2].map(|_| full(engine(size.0, size.1, SDR)));
    let sent = calls(|| eng.set_depth(true).unwrap());
    // It asks whether the device has such a depth buffer, and that is all.
    assert_eq!(sent, [("vkGetPhysicalDeviceFormatProperties", 1)]);
    for (what, view, features, kp) in pictures(size) {
        let [flat, frame] = both(|| frame_with(eng.relief(), &view, features, 1, kp, SDR));
        // (The first time programs are made.)
        innocent.render(&flat).unwrap();
        eng.render(&frame).unwrap();
        eng.render(&flat).unwrap();
        assert_eq!(told(&mut innocent, &flat), told(&mut eng, &flat), "{what}");
        assert!(innocent.pixels() == eng.pixels(), "{what}: another picture");
    }
    eng.set_depth(false).unwrap();
    assert_eq!(live(&eng), live(&innocent));
}

/// The images are the largest that there are, so nobody keeps them who does not need them: they go when nothing has
/// stood in 60 frames, and not before. Pictures on their way never lose what they are drawn with. (Every test
/// here is under the rules of order that Vulkan has, and they would say so.)
#[test]
fn e2e_the_images_of_depth_go_when_nothing_stands_for_long() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let size = (160, 120);
    let world = Simple::with_lines();
    for (in_a_window, land) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut eng = if in_a_window { surface_engine(size.0, size.1, SDR) } else { engine(size.0, size.1, SDR) };
        if land {
            eng.set_land(Some(&world.world.corners)).unwrap();
        }
        eng.set_depth(true).unwrap();
        let what = format!("in a window: {in_a_window}, land: {land}");
        let [flat, frame] = both(|| if land { world.picture(&eng) } else { frame_of(&norway(0, size), Features::NONE, 0, 0.0, SDR) });
        eng.render(&flat).unwrap();
        eng.render(&frame).unwrap();
        let with = live(&eng);
        for round in 0..2 {
            for n in 1..=60 {
                eng.render(&flat).unwrap();
                assert_eq!(live(&eng), with, "{what}: frame {n} without anything that stands, round {round}");
            }
            eng.render(&flat).unwrap();
            let rested = live(&eng);
            let bytes = 4 * u64::from(size.0 * size.1) * 8;
            assert!(with.live_bytes - rested.live_bytes >= bytes, "{what}: they are still there");
            // The images and their views, and a framebuffer for each image of the target.
            let targets = eng.swapchain().map_or(1, |swapchain| swapchain.images);
            assert_eq!(with.live_objects - rested.live_objects, 4 + targets, "{what}");
            // They come back without any program that has to be made again.
            assert_eq!(eng.render(&frame).unwrap().pipelines_created, 0, "{what}");
            assert_eq!(live(&eng), with, "{what}");
        }
        // As long as something stands in one of 60 nothing goes.
        for n in 0..130 {
            eng.render(if n % 60 == 59 { &frame } else { &flat }).unwrap();
            assert_eq!(live(&eng), with, "{what}: frame {n}");
        }
    }
}

/// A picture in which something stands, with land and names and without, on no display and in a window: every call that
/// its first drawing consists of fails once. What takes memory of the target's size is no harm to others: those are
/// drawn, and whoever takes depth away and gives it back can have it. Without a program it is the end, as it is for
/// every other part.
#[test]
fn e2e_depth_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let _middle = pixels_by_their_middle();
    let size = (96, 64);
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 96, height: 64 });
    for (land, in_a_window) in [(true, false), (false, false), (true, true), (false, true)] {
        let what = format!("depth, with land and names: {land}, in a window: {in_a_window}");
        let simple = if land { Simple::with_names() } else { Simple::land() };
        let fresh = || {
            let mut eng = if in_a_window { surface_engine(size.0, size.1, SDR) } else { engine(size.0, size.1, SDR) };
            if land {
                eng.set_names(Some(&few_names().words)).unwrap();
                eng.set_land(Some(&simple.world.corners)).unwrap();
            }
            eng.set_depth(true).unwrap();
            eng
        };
        let mut eng = fresh();
        let [flat, frame] = both(|| if land { simple.picture(&eng) } else { frame_of(&norway(0, size), Features::NONE, 0, 0.0, SDR) });
        let shows = |eng: &mut Engine, frame: &Frame| {
            assert!(eng.capture_next_frame());
            eng.render(frame).map(|_| eng.pixels().to_vec())
        };
        let right = shows(&mut eng, &flat).unwrap();
        let targets = eng.swapchain().map_or(1, |swapchain| swapchain.images);
        drop(eng);
        let (mut ends, mut refused) = (0, 0);
        let mut drawn = BTreeSet::new();
        let drawn = std::cell::RefCell::new(&mut drawn);
        let counts = std::cell::RefCell::new((&mut ends, &mut refused));
        fail_each_call(&what, |journal, failing| {
            let mut eng = fresh();
            eng.render(&flat).unwrap();
            let before = journal.take();
            let first = eng.render(&frame);
            let calls = [before, journal.take()];
            let Some(line) = failing else {
                first.expect("the first picture");
                assert!(shows(&mut eng, &frame).unwrap() == right, "{what}: another picture");
                return calls;
            };
            let mut counts = counts.borrow_mut();
            match first.unwrap_err() {
                GpuError::NoDepth => {
                    *counts.1 += 1;
                    if drawn.borrow_mut().insert(command(line).to_string()) {
                        assert_eq!(eng.render(&frame).err(), Some(GpuError::NoDepth), "{line}");
                        assert!(shows(&mut eng, &flat).unwrap() == right, "another picture after {line}");
                        eng.set_depth(false).unwrap();
                        eng.set_depth(true).unwrap();
                        assert!(shows(&mut eng, &frame).unwrap() == right, "another picture after {line}");
                    }
                }
                e => {
                    *counts.0 += 1;
                    let name = command(line);
                    assert_eq!(format!("{e:?}"), format!("Vk {{ call: {name:?}, result: {FAILURE} }}"), "{line}");
                    assert_eq!(eng.render(&flat).err(), Some(GpuError::Failed), "{line}");
                    assert_eq!(eng.set_depth(false).err(), Some(GpuError::Failed), "{line}");
                }
            }
            calls
        });
        // The land has five programs of its own in such a pass, and there are the globe's and that for names. For
        // each of them one call, one or two for its texts, and one for the pass.
        assert!(ends >= if land { 14 } else { 4 }, "{what}: {ends} calls were the end");
        // What the device can do, two images with their memory and their views, and a framebuffer for each image of
        // the target.
        assert_eq!(refused, 2 + 2 * 4 + targets, "{what}");
    }
}

/// How many calls of this command there are among these.
fn count_of(sent: &[(&'static str, u64)], command: &str) -> u64 {
    sent.iter().find(|(name, _)| *name == command).map_or(0, |(_, count)| *count)
}

/// Where there is no room for its images depth is not tried again with every frame: each of them would be late. Who
/// needs them is refused at once, and by a name of its own, so that nobody takes the land away instead. All others are
/// drawn. It is tried again when the target has another size, or when depth was taken away and given back.
#[test]
fn e2e_depth_without_room_is_not_tried_with_every_frame() {
    let _gpu = gpu_lock();
    let _middle = pixels_by_their_middle();
    let (size, other) = ((160, 120), (120, 160));
    let no_room = |after: u64| {
        let result = VK_ERROR_OUT_OF_DEVICE_MEMORY;
        answer(&[Answer { command: "vkAllocateMemory", after, times: u64::MAX, result, done: false }])
    };
    let simple = Simple::with_lines();
    for land in [false, true] {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_land(land.then_some(&simple.world.corners)).unwrap();
        eng.set_depth(true).unwrap();
        let of = |eng: &Engine, land: bool| match land {
            true => simple.picture(eng),
            false => frame_of(&norway(0, eng.size()), Features::ALL, 1, 0.0, SDR),
        };
        let right = |eng: &mut Engine| {
            eng.render(&of(eng, land)).unwrap();
            let right = eng.pixels().to_vec();
            eng.render(&deep(of(eng, land))).unwrap();
            assert!(eng.pixels() == &right[..], "another picture, land: {land}");
        };
        let none = no_room(0);
        let refuses = |eng: &mut Engine, tries: u64| {
            let frame = deep(of(eng, land));
            let sent = calls(|| assert_eq!(eng.render(&frame).err(), Some(GpuError::NoDepth), "land: {land}"));
            assert_eq!(count_of(&sent, "vkAllocateMemory"), tries, "land: {land}, {sent:?}");
            sent
        };
        refuses(&mut eng, 1);
        for _ in 0..3 {
            assert_eq!(refuses(&mut eng, 0), [], "land: {land}: nobody has to be asked");
            eng.render(&of(&eng, land)).unwrap();
        }
        // There is room again, and nobody has said so.
        drop(none);
        assert_eq!(refuses(&mut eng, 0), []);
        eng.set_depth(false).unwrap();
        eng.set_depth(true).unwrap();
        right(&mut eng);

        // Another size, for whose target there is room, and no more. (The land's images are made with it, and that
        // is what a frame with land hears of then.)
        let none = no_room(2);
        assert_eq!(eng.resize(other.0, other.1).is_err(), land);
        if land {
            for frame in [of(&eng, true), deep(of(&eng, true))] {
                assert_eq!(eng.render(&frame).err(), Some(GpuError::NoTarget));
            }
            assert_eq!(eng.render(&deep(of(&eng, false))).err(), Some(GpuError::NoDepth));
        } else {
            refuses(&mut eng, 1);
        }
        drop(none);
        eng.resize(size.0, size.1).unwrap();
        right(&mut eng);
    }
}

/// In a window pictures are on their way when depth or the land is taken away. What those are drawn with stays until
/// they are done. (A picture is on its way until somebody has waited for it, and the rules of Vulkan about that are
/// watched here.)
#[test]
fn e2e_depth_goes_when_the_pictures_on_their_way_are_done() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let simple = Simple::with_lines();
    let mut eng = surface_engine(160, 120, SDR);
    let mut settled = BTreeSet::new();
    for round in 0..3 {
        for land in [false, true, false] {
            eng.set_land(land.then_some(&simple.world.corners)).unwrap();
            eng.set_depth(true).unwrap();
            let [flat, frame] =
                both(|| if land { simple.picture(&eng) } else { frame_of(&norway(0, (160, 120)), Features::ALL, 1, 0.0, SDR) });
            // (One more than there are on their way at once: so some have been waited for.)
            for frame in [&frame, &flat, &frame].into_iter().cycle().take(FRAMES_IN_FLIGHT + 1 + round) {
                assert_eq!(eng.render(frame).unwrap().presents, 1);
            }
            eng.set_depth(false).unwrap();
            assert_eq!(eng.render(&flat).unwrap().presents, 1);
        }
        eng.set_land(None).unwrap();
        settled.insert(live(&eng).live_objects);
    }
    assert_eq!(settled.len(), 1, "something stays with every round: {settled:?}");
}

/// Land comes and goes, names do, depth does, light and shadow on the ground do, and the picture gets another size,
/// in any order: every picture is the one that an engine draws that has never had anything else, and nothing is
/// left at the end.
#[test]
fn e2e_depth_land_and_names_come_and_go_in_any_order() {
    let _gpu = gpu_lock();
    let _middle = pixels_by_their_middle();
    let sizes = [(160, 120), (200, 90)];
    let world = Simple::with_lines().world;
    let give = |eng: &mut Engine, part: usize, to: bool| match part {
        0 => eng.set_land(to.then_some(&world.corners)).unwrap(),
        1 => eng.set_names(to.then_some(&few_names().words)).unwrap(),
        2 => eng.set_depth(to).unwrap(),
        3 => eng.resize(sizes[to as usize].0, sizes[to as usize].1).unwrap(),
        _ if to => few_hills().given_to(eng),
        _ => eng.set_relief(None).unwrap(),
    };
    let picture = |eng: &mut Engine, now: [bool; 5], stands: bool| {
        let (land, names) = (now[0].then_some(&world.land), now[1].then_some(&few_names().chosen));
        let settings = Settings { features: LINES.with(Features::NAMES).with(Features::RELIEF), tier: 1, output: SDR };
        let mut frame = Frame::new();
        let scene = Scene { land, names, relief: eng.relief(), ..Scene::default() };
        build_frame_with(&mut frame, &norway(0, sizes[now[3] as usize]), &scene, &settings).unwrap();
        frame.deep = stands;
        eng.render(&frame).unwrap();
        eng.pixels().to_vec()
    };
    let mut right = BTreeMap::new();
    let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
    picture(&mut eng, [false; 5], false);
    let (settled, mut now, mut rng, mut stood) = (live(&eng), [false; 5], Rng(0x6465), 0);
    for step in 0..300 {
        let part = (rng.next_u64() % 5) as usize;
        now[part] = !now[part];
        give(&mut eng, part, now[part]);
        let expected = right.entry([now[0], now[1], now[3], now[4]]).or_insert_with(|| {
            let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
            [0, 1, 3, 4].into_iter().filter(|part| now[*part]).for_each(|part| give(&mut eng, part, true));
            picture(&mut eng, now, false)
        });
        // (Now and then two changes follow each other without a picture in between.)
        let stands = now[2] && step % 3 != 0;
        if step % 5 != 0 {
            assert!(&picture(&mut eng, now, stands) == expected, "step {step}: another picture of {now:?}");
            stood += u32::from(stands);
        }
    }
    let others: BTreeSet<&Vec<u8>> = right.values().collect();
    assert!((right.len(), others.len()) == (16, 16) && stood > 50, "not all of them have been there: {}, {stood}", right.len());
    (0..5).for_each(|part| give(&mut eng, part, false));
    assert_eq!(live(&eng), settled, "something is left of what came and went");
}

/// In a window that changes its size, and on a surface that stores its pixels differently, nothing is used that was
/// made for the one before.
#[test]
fn e2e_depth_moves_to_other_sizes_and_formats() {
    let _gpu = gpu_lock();
    let _middle = pixels_by_their_middle();
    static FORMAT: AtomicU32 = AtomicU32::new(VK_FORMAT_B8G8R8A8_UNORM);
    static WIDTH: AtomicU32 = AtomicU32::new(160);
    let _formats = change_reports(|report| {
        if let Report::SurfaceFormats(formats) = report {
            *formats = vec![VkSurfaceFormatKHR { format: FORMAT.load(Ordering::Relaxed), colorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR }];
        }
    });
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: WIDTH.load(Ordering::Relaxed), height: 120 });
    let simple = Simple::with_names();
    for land in [true, false] {
        let mut eng = surface_engine(160, 120, SDR);
        if land {
            eng.set_land(Some(&simple.world.corners)).unwrap();
            eng.set_names(Some(&few_names().words)).unwrap();
        }
        eng.set_depth(true).unwrap();
        let picture = |eng: &Engine| match land {
            true => simple.picture(eng),
            false => frame_of(&norway(0, (eng.size().0.max(1), eng.size().1.max(1))), Features::ALL, 1, 0.0, SDR),
        };
        let mut settled = BTreeMap::new();
        for (n, (width, format)) in [
            (160, VK_FORMAT_B8G8R8A8_UNORM),
            (240, VK_FORMAT_B8G8R8A8_UNORM),
            (240, VK_FORMAT_R8G8B8A8_UNORM),
            (160, VK_FORMAT_R8G8B8A8_UNORM),
            (160, VK_FORMAT_B8G8R8A8_UNORM),
        ]
        .into_iter()
        .enumerate()
        {
            WIDTH.store(width, Ordering::Relaxed);
            if FORMAT.swap(format, Ordering::Relaxed) != format {
                eng.attach_surface(SurfaceSource::HEADLESS).unwrap();
            } else {
                eng.resize(width, 120).unwrap();
            }
            let expected = shown_as(&mut eng, picture);
            assert_eq!((eng.size().0, eng.swapchain().unwrap().format), (width, format));
            for _ in 0..FRAMES_IN_FLIGHT + 1 {
                assert!(shown_as(&mut eng, |eng| deep(picture(eng))) == expected, "land: {land}, step {n}: another picture");
            }
            let there = live(&eng);
            assert_eq!(*settled.entry(width).or_insert(there), there, "land: {land}, step {n}: something of the one before is left");
        }
    }
}

/// While the GPU is busy for too long depth stays, and so does everything that a frame in flight draws with.
#[test]
fn e2e_depth_stays_until_the_gpu_is_done_with_it() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_depth(true).unwrap();
    let frame = deep(frame_of(&norway(0, size), Features::ALL, 1, 0.0, SDR));
    eng.render(&frame).unwrap();
    let (right, settled) = (eng.pixels().to_vec(), eng.gpu_stats());
    {
        // The frame is handed over, and nobody hears that it is done.
        let _answers = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 3, result: VK_TIMEOUT, done: false }]);
        eng.set_frame_timeout(Duration::from_millis(5));
        assert_eq!(eng.render(&frame).err(), Some(GpuError::Timeout));
        let sent = calls(|| {
            assert_eq!(eng.set_depth(false), Err(GpuError::Timeout));
            assert_eq!(eng.prepare(&frame), Err(GpuError::Timeout));
        });
        assert_eq!(sent, [("vkWaitForFences", 2)], "asking is all that may happen");
    }
    eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    assert_eq!(eng.gpu_stats(), settled);
    eng.render(&frame).expect("the depth that was there");
    assert!(eng.pixels() == &right[..], "another picture");
}

/// A device without such a depth buffer says so when it is asked for, and draws everything else.
#[test]
fn e2e_a_device_without_such_a_depth_buffer_says_so() {
    let _gpu = gpu_lock();
    let _reports = change_reports(|report| {
        if let Report::Format(VK_FORMAT_D32_SFLOAT, about) = report {
            about.optimalTilingFeatures &= !VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT;
        }
    });
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, SDR);
    let before = live(&eng);
    assert_eq!(eng.set_depth(true), Err(GpuError::UnsupportedFormat(VK_FORMAT_D32_SFLOAT)));
    assert_eq!(live(&eng), before);
    let [flat, frame] = both(|| frame_of(&norway(0, size), Features::ALL, 1, 0.0, SDR));
    eng.render(&flat).unwrap();
    assert_eq!(eng.render(&frame).err(), Some(GpuError::FrameMismatch));
    eng.render(&flat).unwrap();
}

/// The programs that a frame needs are made before it comes, and nothing else is, and nothing is drawn. Then it makes
/// none itself. That holds for every kind of frame. And whoever makes programs says how many, to the last one: with the
/// first of a pass with land come the five of the land.
#[test]
fn e2e_what_is_prepared_need_not_be_made() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    for (in_a_window, prepared) in [(false, true), (true, true), (false, false)] {
        let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
        let mut eng = full(if in_a_window { surface_engine(size.0, size.1, SDR) } else { engine(size.0, size.1, SDR) });
        eng.set_depth(true).unwrap();
        let mut most = 0;
        for (what, view, features, kp) in pictures(size) {
            for frame in both(|| frame_with(eng.relief(), &view, features, 1, kp, SDR)) {
                let what = format!("{what}, deep: {}, in a window: {in_a_window}", frame.deep);
                let mut made = 0;
                if prepared {
                    let sent = calls(|| made = eng.prepare(&frame).unwrap());
                    let count = |names: &[&str]| names.iter().map(|name| count_of(&sent, name)).sum::<u64>();
                    assert_eq!(count(&["vkCreateGraphicsPipelines"]), u64::from(made), "{what}: {sent:?}");
                    assert_eq!(count(&["vkQueueSubmit", "vkAcquireNextImageKHR", "vkBeginCommandBuffer"]), 0, "{what}: {sent:?}");
                    assert_eq!(count(&["vkCreateImage", "vkCreateFramebuffer", "vkAllocateMemory"]), 0, "{what}: {sent:?}");
                    let again = calls(|| assert_eq!(eng.prepare(&frame), Ok(0)));
                    assert_eq!(again, [], "{what}: all of it is there");
                    let scope = AllocScope::begin();
                    let stats = eng.render(&frame).unwrap();
                    assert_eq!((stats.pipelines_created, stats.heap_allocs, scope.allocs()), (0, 0, 0), "{what}");
                } else {
                    let sent = calls(|| made = eng.render(&frame).unwrap().pipelines_created);
                    assert_eq!(count_of(&sent, "vkCreateGraphicsPipelines"), u64::from(made), "{what}: {sent:?}");
                }
                most = most.max(made);
                // The first one that needs the images of depth has made them. From then on nothing is made.
                let there = live(&eng);
                eng.render(&frame).unwrap();
                assert_eq!(live(&eng), there, "{what}");
            }
        }
        // All five of the land come with the first picture in which something stands and lines are in sight, and the globe's.
        assert_eq!(most, 5 + 1, "in a window: {in_a_window}, prepared: {prepared}");
    }
}

/// Whoever prepares more than there is room for loses nothing: the programs of the last frame stay, and those that
/// were prepared since, and for more of them there is no answer but that none was made.
#[test]
fn e2e_nobody_prepares_more_than_there_is_room_for() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 64, height: 64 });
    for in_a_window in [false, true] {
        let mut eng = if in_a_window { surface_engine(64, 64, SDR) } else { engine(64, 64, SDR) };
        let frame = |steps| e2e::stepped_frame(&norway(0, (64, 64)), Features::ATMOSPHERE, steps, SDR);
        eng.render(&frame(1)).unwrap();
        let made: Vec<u32> = (2..MAX_PIPELINES as u32 + 9).map(|steps| eng.prepare(&frame(steps)).unwrap()).collect();
        assert_eq!(made.iter().sum::<u32>(), MAX_PIPELINES as u32 - 1, "{made:?}");
        assert_eq!((eng.pipeline_count(), eng.retired_pipelines()), (MAX_PIPELINES, 0));
        assert_eq!(eng.render(&frame(1)).unwrap().pipelines_created, 0, "that of the last frame stays");
        // From the next frame on there is room again: for one as for all, in place of what was used longest ago.
        assert_eq!(eng.prepare(&frame(100)), Ok(1));
        assert_eq!(eng.render(&frame(100)).unwrap().pipelines_created, 0);
        assert_eq!(eng.render(&frame(1)).unwrap().pipelines_created, 0);
    }
}

/// What an engine would not draw it does not prepare, and says so in the same words.
#[test]
fn e2e_a_frame_that_cannot_be_drawn_is_not_prepared() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let (mut eng, world) = (engine(size.0, size.1, SDR), Simple::with_lines());
    let [flat, stands] = both(|| frame_of(&norway(0, size), Features::ALL, 1, 0.0, SDR));
    let other_output = frame_of(&norway(0, size), Features::ALL, 1, 0.0, OutputMode::Hdr10Pq);
    let [with_land, named] = [LINES, Features::NAMES].map(|features| frame_of(&norway(0, size), features, 1, 0.0, SDR));
    for (what, frame) in [("depth", stands), ("another output", other_output), ("land", with_land), ("names", deep(named))] {
        let sent = calls(|| assert_eq!(eng.prepare(&frame).err(), Some(GpuError::FrameMismatch), "{what}"));
        assert_eq!(sent, [], "{what}");
        assert_eq!(eng.render(&frame).err(), Some(GpuError::FrameMismatch), "{what}");
    }
    // Names that do not fit, on an engine with depth: nothing is made for them either.
    eng.set_depth(true).unwrap();
    eng.set_names(Some(&few_names().words)).unwrap();
    let mut wrong = deep(Frame::new());
    (wrong.target, wrong.names) = (flat.target, few_frame(size).names);
    wrong.push(flat.packets()[0]).unwrap();
    wrong.push_name(atlas_frame::NameDraw { count: 0, ..few_frame(size).drawn_names()[0] }).unwrap();
    let sent = calls(|| assert!(matches!(eng.prepare(&wrong), Err(GpuError::InvalidArgument(_)))));
    assert_eq!(sent, []);
    // A window that is gone: nobody knows what the next one is like.
    let mut away = surface_engine(size.0, size.1, SDR);
    away.set_depth(true).unwrap();
    away.detach_surface().unwrap();
    for frame in both(|| frame_of(&norway(0, size), Features::ALL, 1, 0.0, SDR)) {
        let sent = calls(|| assert_eq!(away.prepare(&frame).err(), Some(GpuError::SurfaceLost)));
        assert_eq!((sent, away.render(&frame).err()), (vec![], Some(GpuError::SurfaceLost)));
    }
    // The size does not matter: whoever turns a phone can prepare for that.
    eng.set_land(Some(&world.world.corners)).unwrap();
    assert_eq!(eng.prepare(&frame_of(&norway(0, (120, 160)), Features::ALL, 1, 0.0, SDR)), Ok(1));
    assert_eq!(eng.render(&flat).unwrap().pipelines_created, 0);
}

fn few_frame(size: (u32, u32)) -> Frame {
    let scene = Scene { names: Some(&few_names().chosen), ..Scene::default() };
    let mut frame = Frame::new();
    build_frame_with(&mut frame, &norway(0, size), &scene, &Settings { features: Features::NAMES, tier: 1, output: SDR }).unwrap();
    frame
}

/// Preparing can fail as drawing can, with the same end, and leaves nothing behind either.
#[test]
fn e2e_preparing_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let (size, simple) = ((96, 64), Simple::with_lines());
    let failed = fail_each_call("preparing", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_land(Some(&simple.world.corners)).unwrap();
        eng.set_depth(true).unwrap();
        let [flat, frame] = both(|| simple.picture(&eng));
        eng.render(&flat).unwrap();
        let before = journal.take();
        let prepared = eng.prepare(&frame);
        let calls = [before, journal.take()];
        match (failing, prepared) {
            // What counts the land, what paints it, what draws the lines, and the globe.
            (None, prepared) => assert_eq!(prepared, Ok(4)),
            (Some(line), Err(_)) => assert_eq!(eng.render(&flat).err(), Some(GpuError::Failed), "{line}"),
            (Some(line), Ok(_)) => panic!("went on without {line}"),
        }
        calls
    });
    // The pass, four programs, and what they are made of: two each, and one for what only counts.
    assert_eq!(failed, 1 + 4 + 7);
}

/// What a CPU driver does not need and so no picture here can show: that every part of a pass waits for what it
/// needs. This holds the pass against the numbers of the Vulkan specification.
#[test]
fn e2e_the_pass_with_depth_is_made_of_this() {
    let _gpu = gpu_lock();
    let (size, simple) = ((160, 120), Simple::with_names());
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_names(Some(&few_names().words)).unwrap();
    eng.set_depth(true).unwrap();
    let world = simple.world;
    // (Without land, with land, and with lines on it: how many images come before those of depth.)
    for (parts, images) in [(1, 1), (2, 4), (3, 5)] {
        eng.set_land((parts > 1).then_some(&world.corners)).unwrap();
        let land = (parts > 1).then_some(&world.land);
        let features = [Features::NONE, Features::LAND, LINES][parts - 1].with(Features::NAMES);
        let scene = Scene { land, names: Some(&few_names().chosen), ..Scene::default() };
        let mut frame = deep(Frame::new());
        build_frame_with(&mut frame, &norway(0, size), &scene, &Settings { features, tier: 1, output: SDR }).unwrap();
        frame.deep = true;
        let journal = journal::record();
        eng.render(&frame).unwrap();
        let made = journal.take();
        let only = |name: &str, part: &str| {
            let found: Vec<&String> = made.iter().filter(|line| command(line) == name && line.contains(part)).collect();
            assert_eq!(found.len(), 1, "{parts} parts: {name} with {part}");
            found[0].clone()
        };
        let pass = only("vkCreateRenderPass", "");
        // The target is written once, at the end, and four samples of colour and of depth are cleared before and
        // forgotten after. (1: one sample, 4: four. Load: 1 clears, 2 does not care. Store: 0 keeps, 1 does not
        // care. Layouts: 0 undefined, 2 for colour, 3 for depth, 6 to copy from. 126: `VK_FORMAT_D32_SFLOAT`.)
        let image = |format: u32, samples: u32, [load, store]: [u32; 2], layout: u32| {
            format!(
                "VkAttachmentDescription {{ flags: 0, format: {format}, samples: {samples}, loadOp: {load}, storeOp: {store}, \
                 stencilLoadOp: 2, stencilStoreOp: 1, initialLayout: 0, finalLayout: {layout} }}"
            )
        };
        let (_, ours) = pass.split_once("pAttachments: [").expect("images");
        assert!(ours.starts_with(&image(VK_FORMAT_R8G8B8A8_UNORM, 1, [2, 0], 6)), "{parts} parts: {ours}");
        let last = format!("{}, {}], subpassCount: {parts}, ", image(VK_FORMAT_R8G8B8A8_UNORM, 4, [1, 1], 2), image(126, 4, [1, 1], 3));
        assert!(ours.contains(&last), "{parts} parts: {last}\nis missing in\n{ours}");
        assert!(pass.contains(&format!("attachmentCount: {}, ", images + 2)), "{pass}");
        let used = |n: u32, layout: u32| format!("VkAttachmentReference {{ attachment: {n}, layout: {layout} }}");
        let drawn = format!(
            "colorAttachmentCount: 1, pColorAttachments: [{}], pResolveAttachments: {}, pDepthStencilAttachment: {}, ",
            used(images, 2),
            used(0, 2),
            used(images + 1, 3)
        );
        assert_eq!(pass.matches(&drawn).count(), 1, "{parts} parts: {drawn}\nis missing in\n{pass}");
        // What the frame before did with all of them is done before this one begins (stages 0x100 and 0x200, the
        // tests of depth, 0x400, colour, and 0x1000, the copy; access 0x80 and 0x100, reading and writing colour,
        // 0x200 and 0x400, depth, 0x800, copying). And the copy waits for the mean.
        let depends = |[from, to]: [u32; 2], stages: [u32; 2], access: [u32; 2]| {
            format!(
                "VkSubpassDependency {{ srcSubpass: {from}, dstSubpass: {to}, srcStageMask: {}, dstStageMask: {}, srcAccessMask: {}, \
                 dstAccessMask: {}, dependencyFlags: 0 }}",
                stages[0], stages[1], access[0], access[1]
            )
        };
        let (outside, last) = (u32::MAX, parts as u32 - 1);
        for expected in [
            depends([outside, last], [0x1000 | 0x400 | 0x300, 0x400 | 0x300], [0x800 | 0x100 | 0x400, 0x180 | 0x600]),
            depends([last, outside], [0x400, 0x1000], [0x100, 0x800]),
        ] {
            assert_eq!(pass.matches(&expected).count(), 1, "{parts} parts: {expected}\nis missing in\n{pass}");
        }

        // The images need no memory where a GPU can do without: 0x40 says that they are never more than passing.
        // (They are the same for all passes.)
        for (format, usage) in [(VK_FORMAT_R8G8B8A8_UNORM, 0x50), (126, 0x60)].into_iter().filter(|_| parts == 1) {
            only(
                "vkCreateImage",
                &format!(
                    "format: {format}, extent: VkExtent3D {{ width: 160, height: 120, depth: 1 }}, mipLevels: 1, arrayLayers: 1, samples: 4, tiling: 0, usage: {usage}, "
                ),
            );
        }

        // The globe is drawn where nothing is closer than infinitely far away, and hides nothing itself (6: greater or
        // equal). Names are written over everything (7: always).
        let state = |tests: u32, compares: u32| {
            format!(
                "depthTestEnable: {tests}, depthWriteEnable: 0, depthCompareOp: {compares}, depthBoundsTestEnable: 0, stencilTestEnable: 0, "
            )
        };
        for (blended, tests) in [(0, state(1, 6)), (1, state(0, 7))] {
            let program = only("vkCreateGraphicsPipelines", &format!("{tests}front"));
            for part in [
                "rasterizationSamples: 4, sampleShadingEnable: 0, ".into(),
                format!("blendEnable: {blended}, "),
                format!("subpass: {last}, "),
            ] {
                assert!(program.contains(&part), "{parts} parts: {part} is missing in\n{program}");
            }
        }

        // Everything in it begins at nothing: samples of colour as the target does without them, and of depth
        // infinitely far away.
        let begins = only("vkCmdBeginRenderPass", "");
        assert!(begins.contains(&format!("clearValueCount: {}, ", images + 2)), "{begins}");
        let (_, values) = begins.split_once("pClearValues: ").expect("numbers to begin with");
        assert_eq!(values.split("], [").count() as u32, images + 2, "{begins}");
        assert!(values.contains("], [0, 0, 0, 1], [0, 0, 0, 0]] }"), "{begins}");
    }
}
