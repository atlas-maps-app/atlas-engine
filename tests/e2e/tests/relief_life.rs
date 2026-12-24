//! What light and shadow on the ground cost an engine, that nothing of them is there without them, and that
//! they come through whatever happens to an engine. (What they look like is what `relief.rs` is about.)
#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, answer, change_surface_capabilities};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{
    DEFAULT_FRAME_TIMEOUT, Engine, FRAMES_IN_FLIGHT, GpuError, MAX_RELIEF_LEVELS, ReliefSize, Scene, Settings, build_frame_with,
};
use atlas_frame::{DrawPacket, Features, Frame, OutputMode, View};
use atlas_land::Land;
use atlas_math::DQuat;
use atlas_measure::{AllocScope, FrameStats, heap_tracking_active};
use atlas_relief::{SMALLER, TILE, tile, tiles};
use atlas_vk::*;
use e2e::failing::{FAILURE, command, fail_each_call};
use e2e::land::World;
use e2e::life::{
    SDR, Simple, above, calls, fails_anywhere, fails_in_a_window, few_hills, few_stars, live, moves_to_another_format, norway, shown_as,
};
use e2e::lines::LINES;
use e2e::relief::{Hills, Relief};
use e2e::{Rng, decode_rgb8, engine, gpu_lock, surface_engine};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::OnceLock;
use std::time::Duration;

const RELIEF: Features = Features::RELIEF;

/// The three kinds of pictures that relief is seen in, by what else is in them.
fn pictures() -> [(&'static str, Option<&'static World>, Features); 3] {
    let land = Features::ALL.with(Features::LAND);
    let all = land.with(Features::LAKES).with(Features::ICE).with(LINES);
    [("no land", None, Features::ALL), ("land", Some(World::with_lines()), land), ("lines", Some(World::with_lines()), all)]
}

/// Other hills than the few of the harness, and one level more of them.
fn other_hills() -> &'static Relief {
    static OTHER: OnceLock<Relief> = OnceLock::new();
    OTHER.get_or_init(|| {
        let hills = Hills::new(0x6f74);
        Relief::new(2, |_, at| hills.height(at))
    })
}

fn fill(frame: &mut Frame, view: &View, land: Option<&Land>, relief: u32, features: Features) {
    let scene = Scene { land, relief, ..Scene::default() };
    build_frame_with(frame, view, &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
}

fn frame_of(view: &View, world: Option<&World>, relief: u32, features: Features) -> Frame {
    let mut frame = Frame::new();
    fill(&mut frame, view, world.map(|world| &world.land), relief, features);
    frame
}

/// On the way through Europe.
fn europe(step: u32, size: (u32, u32)) -> View {
    above(44.0 + 0.1 * f64::from(step), 6.0 + 0.2 * f64::from(step), 600_000.0, -0.9, size)
}

/// All that is counted of a frame, but for what is asked about by itself. (What a clock says is left out as well.)
fn counted(stats: &FrameStats) -> FrameStats {
    let &FrameStats { passes, draw_calls, vertices, pipeline_binds, push_constant_bytes, .. } = stats;
    let &FrameStats { shaded_pixels, readback_bytes, presents, swapchain_recreations, .. } = stats;
    let work = FrameStats { passes, draw_calls, vertices, pipeline_binds, push_constant_bytes, ..FrameStats::default() };
    FrameStats { shaded_pixels, readback_bytes, presents, swapchain_recreations, ..work }
}

/// An image, and a buffer until that is full; so many tiles with each frame until then; and afterwards one
/// command in a frame, and one program for each kind of picture.
#[test]
fn e2e_relief_costs_what_it_says() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let (size, relief) = ((320, 200), Relief::shipped());
    let (_, world, features) = pictures()[1];
    let (view, land) = (europe(0, size), world.map(|world| &world.land));
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(world.map(|world| &world.corners)).unwrap();
    let mut frame = Frame::new();
    fill(&mut frame, &view, land, 0, features);
    let plain = eng.render(&frame).unwrap();
    let bare = live(&eng);
    eng.set_relief(Some(ReliefSize { levels: relief.levels(), at_once: 4 })).unwrap();
    let with = live(&eng);
    // What the document says, and a user pays: another number is another decision.
    let (image, buffer) = (16_777_212, 174_768);
    let bytes = with.live_bytes - bare.live_bytes;
    // Drivers may round it up.
    assert!((image + buffer..image + buffer + 256 * 1024).contains(&bytes), "{bytes} bytes instead of {}", image + buffer);
    assert_eq!(with.live_allocations - bare.live_allocations, 2);
    // The image and how it is seen, four samplers, of which kind the sets are that lead to it, and a pool of them; the
    // buffer; and what programs find, without land and with it.
    assert_eq!(with.live_objects - bare.live_objects, 2 + 4 + 1 + 1 + 1 + 2);

    let (mut frames, mut sent) = (0, 0);
    while eng.wanted_slopes().is_some() {
        let some = (tiles(relief.levels()) - 4 * frames).min(4);
        assert_eq!(relief.feed(&mut eng), some);
        // (The six whole faces come with their smaller copies.)
        let faces = 6u32.saturating_sub(4 * frames).min(4);
        let scope = AllocScope::begin();
        fill(&mut frame, &view, land, eng.relief(), features.with(RELIEF));
        let stats = eng.render(&frame).unwrap();
        let allocations = (stats.heap_allocs, scope.allocs());
        assert_eq!(stats.upload_bytes, (some as usize * TILE + faces as usize * SMALLER) as u64, "frame {frames}");
        assert_eq!(counted(&stats), counted(&plain), "frame {frames}");
        // From the second frame on there is a level that can be read. The first time a program is made for that.
        assert_eq!((frame.relief, stats.pipelines_created), (if frames > 0 { 1024 } else { 0 }, u32::from(frames == 1)));
        assert!(frames == 1 || allocations == (0, 0), "frame {frames} allocated: {allocations:?}");
        frames += 1;
        sent += stats.upload_bytes;
    }
    assert_eq!((frames, sent, relief.bytes()), (128, 16_777_224, 16_777_224));
    // Then the buffer is gone. (And there is that program.)
    let full = live(&eng);
    assert_eq!((full.live_allocations - bare.live_allocations, full.live_objects), (1, with.live_objects - 1 + 1));
    let bytes = full.live_bytes - bare.live_bytes;
    assert!((image..image + 256 * 1024).contains(&bytes), "{bytes} bytes instead of {image}");

    // And all that a frame has more than without relief is that its program finds the image.
    for (what, world, features) in pictures() {
        let land = world.map(|world| &world.land);
        let mut programs = 0;
        for step in 0..12 {
            let view = europe(step, size);
            fill(&mut frame, &view, land, eng.relief(), features);
            let plain = eng.render(&frame).unwrap();
            let settled = live(&eng);
            let scope = AllocScope::begin();
            fill(&mut frame, &view, land, eng.relief(), features.with(RELIEF));
            let stats = eng.render(&frame).unwrap();
            let allocations = (stats.heap_allocs, scope.allocs());
            assert_eq!((counted(&stats), stats.upload_bytes), (counted(&plain), 0), "{what}, step {step}");
            if stats.pipelines_created == 0 {
                assert_eq!(allocations, (0, 0), "{what}, step {step} allocated");
                assert_eq!(live(&eng), settled, "{what}, step {step} made something that stayed");
            }
            programs += stats.pipelines_created;
        }
        // (The one for land was made while the image was filled.)
        assert_eq!(programs, u32::from(what != "land"), "{what}: programs for relief");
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

/// Rule 6 for relief: if it is off, or there are no data for it, it is as if there had never been any, in what
/// a frame consists of, in every word that the driver is told, and in the picture.
#[test]
fn e2e_relief_that_is_off_is_not_there() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let [mut eng, mut innocent] = [0; 2].map(|_| engine(size.0, size.1, SDR));
    for eng in [&mut eng, &mut innocent] {
        eng.set_land(Some(&World::with_lines().corners)).unwrap();
    }
    Relief::shipped().given_to(&mut eng);
    let view = europe(0, size);
    // (With this one it is filled.)
    eng.render(&frame_of(&view, None, eng.relief(), RELIEF)).unwrap();
    for (what, world, features) in pictures() {
        let never = frame_of(&view, world, 0, features);
        for (why, relief, features) in [("off", eng.relief(), features), ("without data", 0, features.with(RELIEF))] {
            let off = frame_of(&view, world, relief, features);
            assert_eq!((off.packets(), off.relief, off.push_bytes()), (never.packets(), 0, never.push_bytes()), "{what}, {why}");
            // (The first time a program is made.)
            innocent.render(&never).unwrap();
            eng.render(&off).unwrap();
            assert_eq!(told(&mut innocent, &never), told(&mut eng, &off), "{what}, {why}");
            assert!(innocent.pixels() == eng.pixels(), "{what}, {why}: another picture");
        }
        // And what it is when it is there.
        eng.render(&frame_of(&view, world, eng.relief(), features.with(RELIEF))).unwrap();
        let differ = eng.pixels().chunks_exact(4).zip(innocent.pixels().chunks_exact(4)).filter(|(a, b)| a != b).count();
        assert!(differ > 20_000, "{what}: relief shows in {differ} pixels");
    }
    // Taken away, nothing is left of it: not the programs for the three kinds of pictures either.
    eng.set_relief(None).unwrap();
    assert_eq!(live(&eng), live(&innocent));
}

/// Whatever safe code can write into a frame about relief, and give to an engine: what does not fit is refused before
/// the driver hears of it, and the engine goes on.
#[test]
fn e2e_a_frame_with_relief_that_does_not_fit_is_refused() {
    let _gpu = gpu_lock();
    let (size, hills) = ((160, 120), few_hills());
    let view = norway(0, size);
    let [plain, good] = [0, 128].map(|cells| frame_of(&view, None, cells, RELIEF));
    let mut eng = engine(size.0, size.1, SDR);
    let refused = |eng: &mut Engine, frame: &Frame, expected: fn(&GpuError) -> bool, what: &str| {
        let mut error = None;
        let sent = calls(|| error = eng.render(frame).err());
        assert!(sent.is_empty() && error.as_ref().is_some_and(expected), "{what}: {error:?}, {sent:?}");
    };
    let mismatch: fn(&GpuError) -> bool = |e| *e == GpuError::FrameMismatch;
    let invalid: fn(&GpuError) -> bool = |e| matches!(e, GpuError::InvalidArgument(_));

    // An engine without it, with half of its first level, and with another image.
    let slopes = |n: u32| hills.slopes(tile(n));
    assert_eq!((eng.relief(), eng.wanted_slopes()), (0, None));
    assert!(eng.give_slopes(slopes(0)).is_err_and(|e| invalid(&e)));
    refused(&mut eng, &good, mismatch, "an engine without relief");
    for size in [
        ReliefSize { levels: 0, at_once: 1 },
        ReliefSize { levels: MAX_RELIEF_LEVELS + 1, at_once: 1 },
        ReliefSize { levels: u8::MAX, at_once: 1 },
        ReliefSize { levels: 1, at_once: 0 },
    ] {
        let mut set = Ok(());
        let sent = calls(|| set = eng.set_relief(Some(size)));
        assert!(sent.is_empty() && set.is_err_and(|e| invalid(&e)), "{size:?}");
        assert_eq!((eng.relief(), eng.wanted_slopes()), (0, None));
    }
    eng.set_relief(Some(ReliefSize { levels: 1, at_once: 4 })).unwrap();
    for given in 0..6 {
        assert_eq!((eng.relief(), eng.wanted_slopes()), (0, Some(tile(given))));
        // Those of another tile, and of one that it has.
        for other in (0..6).filter(|other| *other != given) {
            assert!(eng.give_slopes(slopes(other)).is_err_and(|e| invalid(&e)), "tile {other} instead of {given}");
        }
        refused(&mut eng, &good, mismatch, "an engine with half of a level");
        eng.give_slopes(slopes(given)).unwrap();
        if given == 3 {
            // So many go with a frame, and no more.
            assert_eq!(eng.wanted_slopes(), None);
            assert!(eng.give_slopes(slopes(4)).is_err_and(|e| invalid(&e)));
            eng.render(&plain).unwrap();
        }
    }
    assert_eq!((eng.relief(), eng.wanted_slopes()), (128, None));
    assert!(eng.give_slopes(slopes(0)).is_err_and(|e| invalid(&e)));
    eng.render(&good).unwrap();
    let (right, settled) = (eng.pixels().to_vec(), eng.gpu_stats());
    refused(&mut eng, &frame_of(&view, None, 256, RELIEF), mismatch, "a frame for a larger image");
    refused(&mut eng, &frame_of(&view, None, 64, RELIEF), mismatch, "a frame for a smaller image");

    // What a program is told and what the frame says have to be the same.
    let with = |cells: u32, packet: DrawPacket| {
        let mut frame = Frame::new();
        (frame.target, frame.relief) = (good.target, cells);
        frame.push(packet).unwrap();
        frame
    };
    let packet = good.packets()[0];
    let told = |word: usize, value: u32| {
        let mut packet = packet;
        packet.key.spec[word] = value;
        packet
    };
    assert_eq!((packet.key.spec[18], packet.key.spec[19]), (1, 64f32.to_bits()));
    eng.render(&with(128, packet)).unwrap();
    for (what, frame) in [
        ("a program without relief in a frame with it", with(128, plain.packets()[0])),
        ("a program with relief in a frame without", with(0, packet)),
        ("a program that thinks of an image twice as wide", with(128, told(19, 128f32.to_bits()))),
        ("a program that thinks of an image without a texel", with(128, told(19, 0))),
        ("a program that thinks of an image of no size", with(128, told(19, f32::NAN.to_bits()))),
        ("a program without relief that is told of an image", with(128, told(18, 0))),
        ("a switch that is neither on nor off", with(128, told(18, 2))),
    ] {
        refused(&mut eng, &frame, invalid, what);
    }
    eng.render(&good).unwrap();
    assert!(eng.pixels() == &right[..], "another picture after frames that were refused");
    assert_eq!(eng.gpu_stats(), settled);
}

/// Every call that relief consists of fails once: when it comes, when another one takes its place, and in the
/// first picture with it.
#[test]
fn e2e_relief_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let (size, hills, world) = ((160, 120), few_hills(), World::coarse());
    let view = norway(0, size);
    let of_the_world = |cells: u32| frame_of(&view, Some(world), cells, RELIEF.with(Features::LAND));
    let (plain, frame) = (of_the_world(0), of_the_world(128));
    let all_at_once = |relief: &Relief| Some(ReliefSize { levels: relief.levels(), at_once: u32::MAX });
    let fresh = || {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_land(Some(&world.corners)).unwrap();
        eng
    };
    let mut eng = fresh();
    let bare = live(&eng);
    hills.given_to(&mut eng);
    eng.render(&frame).unwrap();
    let right = eng.pixels().to_vec();
    drop(eng);
    let draws = |eng: &mut Engine, line: &str| {
        assert_eq!(hills.feed(eng), 6, "after {line}");
        eng.render(&frame).unwrap_or_else(|e| panic!("{e} after {line}"));
        assert!(eng.pixels() == &right[..], "another picture after {line}");
    };

    for (what, before) in [("relief", None), ("another relief", Some(other_hills()))] {
        let failed = fail_each_call(what, |journal, failing| {
            let mut eng = fresh();
            if let Some(before) = before {
                before.given_to(&mut eng);
                eng.render(&of_the_world(256)).unwrap();
            }
            let had = live(&eng);
            let begin = journal.take();
            let set = eng.set_relief(all_at_once(hills));
            let calls = [begin, journal.take()];
            let Some(line) = failing else {
                set.expect("relief");
                draws(&mut eng, "nothing");
                return calls;
            };
            let expected = match command(line) {
                "vkGetDeviceProcAddr" => format!("MissingCommand({})", line.split(", ").nth(1).unwrap().trim_end_matches(')')),
                name => format!("Vk {{ call: {name:?}, result: {FAILURE} }}"),
            };
            assert_eq!(format!("{:?}", set.unwrap_err()), expected, "{line}");
            // A wait that failed proves nothing about frames in flight: what they may read stays, and is shown.
            if command(line) == "vkDeviceWaitIdle" {
                assert_eq!((live(&eng), eng.relief()), (had, 256), "{line}: what was there has changed");
                eng.render(&of_the_world(256)).unwrap_or_else(|e| panic!("{e} with what was there, after {line}"));
                return calls;
            }
            // There is none: neither the one that came nor the one that was there.
            assert_eq!(live(&eng), bare, "{line}: what was made before it is still there");
            assert_eq!((eng.relief(), eng.wanted_slopes()), (0, None), "{line}");
            assert_eq!(eng.render(&frame).err(), Some(GpuError::FrameMismatch), "{line}");
            eng.render(&plain).unwrap_or_else(|e| panic!("{e} without relief, after {line}"));
            eng.set_relief(all_at_once(hills)).unwrap_or_else(|e| panic!("{e} after {line}"));
            draws(&mut eng, line);
            calls
        });
        assert!(failed >= 15, "only {failed} calls were made to fail");
    }

    let failed = fail_each_call("the first picture with relief", |journal, failing| {
        let mut eng = fresh();
        hills.given_to(&mut eng);
        let begin = journal.take();
        let drawn = eng.render(&frame);
        let calls = [begin, journal.take()];
        let Some(line) = failing else {
            assert_eq!(drawn.map(|stats| (stats.pipelines_created, stats.upload_bytes)), Ok((1, hills.bytes())));
            return calls;
        };
        assert!(drawn.is_err(), "went on without {line}");
        // It is the end if a program cannot be made, as it is with those of all other parts, or if the commands cannot be
        // handed over. Then nothing of the engine's is touched any more, for nobody knows who still uses it.
        assert_eq!(eng.render(&plain).err(), Some(GpuError::Failed), "{line}");
        for size in [None, all_at_once(hills)] {
            assert_eq!(eng.set_relief(size), Err(GpuError::Failed), "{line}");
        }
        calls
    });
    assert!(failed >= 6, "only {failed} calls were made to fail");
}

/// What becomes of the land, whatever call of its fails, is no harm to relief: it is in the next picture that there is, with
/// land in it and without.
#[test]
fn e2e_relief_comes_through_a_land_that_fails_anywhere() {
    fails_anywhere(Simple::with_relief());
}

#[test]
fn e2e_relief_comes_through_a_window_that_fails_anywhere() {
    fails_in_a_window(Simple::with_relief());
}

#[test]
fn e2e_relief_moves_to_a_surface_of_another_format() {
    moves_to_another_format(Simple::with_relief());
}

/// Land comes and goes, relief does, all at once or little by little, and the picture gets another size, in any order:
/// every picture is the one that an engine draws that has never had anything else. And when the land is gone, there
/// is no more than in such an engine: the programs that drew relief on it are gone, too.
#[test]
fn e2e_relief_and_land_come_and_go_in_any_order() {
    let _gpu = gpu_lock();
    let lands = [None, Some(World::coarse()), Some(Simple::with_lines().world)];
    let reliefs = [None, Some(few_hills()), Some(other_hills())];
    let sizes = [(160, 120), (200, 90)];
    let picture = |eng: &mut Engine, [land, _, size]: [usize; 3]| {
        let frame = frame_of(&norway(0, sizes[size]), lands[land], eng.relief(), LINES.with(RELIEF));
        eng.render(&frame).unwrap();
        eng.pixels().to_vec()
    };
    let give = |eng: &mut Engine, part: usize, now: [usize; 3], at_once: u32| match part {
        0 => eng.set_land(lands[now[0]].map(|world| &world.corners)).unwrap(),
        1 => {
            eng.set_relief(reliefs[now[1]].map(|relief| ReliefSize { levels: relief.levels(), at_once })).unwrap();
            while let Some(relief) = reliefs[now[1]].filter(|_| eng.wanted_slopes().is_some()) {
                relief.feed(eng);
                picture(eng, now);
            }
        }
        _ => eng.resize(sizes[now[2]].0, sizes[now[2]].1).unwrap(),
    };
    let mut right = BTreeMap::new();
    let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
    picture(&mut eng, [0; 3]);
    let (settled, mut now, mut rng) = (live(&eng), [0; 3], Rng(0x7265));
    for step in 0..150 {
        let part = (rng.next_u64() % 3) as usize;
        now[part] = (rng.next_u64() % [3, 3, 2][part]) as usize;
        give(&mut eng, part, now, [1, 7, 100][step % 3]);
        let expected = right.entry(now).or_insert_with(|| {
            let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
            // (The other one has drawn without anything, too. That program stays.)
            picture(&mut eng, [0; 3]);
            [0, 2, 1].into_iter().for_each(|part| give(&mut eng, part, now, u32::MAX));
            (picture(&mut eng, now), live(&eng))
        });
        // (Now and then two changes follow each other without a picture in between.)
        if step % 5 != 0 {
            assert!(picture(&mut eng, now) == expected.0, "step {step}: another picture of {now:?}");
            assert!(now[0] > 0 || live(&eng) == expected.1, "step {step}: {:?} instead of {:?} for {now:?}", live(&eng), expected.1);
        }
    }
    assert_eq!(right.len(), 18, "not all of them have been there");
    let pictures: BTreeSet<&Vec<u8>> = right.values().map(|(picture, _)| picture).collect();
    assert_eq!(pictures.len(), 18, "some of them look alike");
    (0..3).for_each(|part| give(&mut eng, part, [0; 3], 1));
    assert_eq!(live(&eng), settled, "something is left of what came and went");
}

/// The same with stars, which the globe's program reads, too: for what it finds without the land and them, with one of the two and
/// with both there is a layout each. They come and go with the land, the stars and relief, in any order.
#[test]
fn e2e_relief_land_and_stars_come_and_go_in_any_order() {
    let _gpu = gpu_lock();
    let (size, world) = ((160, 120), World::coarse());
    let give = |eng: &mut Engine, part: usize, there: bool| match part {
        0 => eng.set_land(there.then_some(&world.corners)).unwrap(),
        1 => eng.set_stars(there.then_some(few_stars())).unwrap(),
        _ if there => few_hills().given_to(eng),
        _ => eng.set_relief(None).unwrap(),
    };
    let picture = |eng: &mut Engine, [land, stars, _]: [bool; 3]| {
        let (land, stars) = (land.then_some(&world.land), stars.then_some((few_stars(), DQuat::IDENTITY)));
        let (mut frame, scene) = (Frame::new(), Scene { land, stars, relief: eng.relief(), ..Scene::default() });
        let features = LINES.with(Features::STARS).with(RELIEF);
        build_frame_with(&mut frame, &norway(0, size), &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
        eng.render(&frame).unwrap();
        eng.pixels().to_vec()
    };
    // One of them draws. The other one never does, so that what it has comes of what it was given, and of nothing else.
    let engines = || [0; 2].map(|_| engine(size.0, size.1, SDR));
    let (mut right, [mut eng, mut idle]) = (BTreeMap::new(), engines());
    let (mut now, mut rng) = ([false; 3], Rng(0x7268));
    for step in 0..80 {
        let part = (rng.next_u64() % 3) as usize;
        now[part] = !now[part];
        [&mut eng, &mut idle].into_iter().for_each(|eng| give(eng, part, now[part]));
        let expected = right.entry(now).or_insert_with(|| {
            let [mut eng, mut idle] = engines();
            [&mut eng, &mut idle].into_iter().for_each(|eng| (0..3).for_each(|part| give(eng, part, now[part])));
            (picture(&mut eng, now), live(&idle))
        });
        assert_eq!(live(&idle), expected.1, "step {step}: {now:?}");
        assert!(picture(&mut eng, now) == expected.0, "step {step}: another picture of {now:?}");
    }
    let pictures: BTreeSet<&Vec<u8>> = right.values().map(|(picture, _)| picture).collect();
    assert_eq!((right.len(), pictures.len()), (8, 8), "not all of them have been there, or some look alike");
}

/// While the GPU is busy for too long relief stays, with all that a frame in flight reads or copies, and no tile is written
/// to where one is copied from.
#[test]
fn e2e_relief_stays_until_the_gpu_is_done_with_it() {
    let _gpu = gpu_lock();
    let (size, hills) = ((160, 120), other_hills());
    let [mut eng, mut right] = [0; 2].map(|_| engine(size.0, size.1, SDR));
    let frame = frame_of(&norway(0, size), None, 256, RELIEF);
    hills.given_to(&mut right);
    right.render(&frame).unwrap();
    eng.set_relief(Some(ReliefSize { levels: 2, at_once: 16 })).unwrap();
    let settled = live(&eng);
    for (some, next) in [(16, Some(tile(16))), (14, None)] {
        assert_eq!(hills.feed(&mut eng), some);
        {
            // The frame is handed over, and nobody hears that it is done.
            let _answers = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 3, result: VK_TIMEOUT, done: false }]);
            eng.set_frame_timeout(Duration::from_millis(5));
            assert_eq!(eng.render(&frame).err(), Some(GpuError::Timeout));
            assert_eq!((eng.relief(), eng.wanted_slopes()), (256, None), "{some} tiles are just copied");
            let sent = calls(|| {
                assert_eq!(eng.set_relief(None), Err(GpuError::Timeout));
                assert_eq!(eng.set_relief(Some(ReliefSize { levels: 1, at_once: 1 })), Err(GpuError::Timeout));
            });
            assert_eq!(sent, [("vkWaitForFences", 2)], "asking is all that may happen");
            assert_eq!(live(&eng).live_allocations, settled.live_allocations);
        }
        eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
        // They are there now, and are not brought a second time.
        assert_eq!(eng.render(&frame).map(|stats| stats.upload_bytes), Ok(0));
        assert_eq!((eng.relief(), eng.wanted_slopes()), (256, next));
    }
    assert!(eng.pixels() == right.pixels(), "another picture");
    assert_eq!(live(&eng), live(&right));
}

/// The number that stands behind these words in what the driver was told.
fn number(told: &str, words: &str) -> u32 {
    let behind = told.split_once(words).unwrap_or_else(|| panic!("no {words} in {told}")).1;
    behind.chars().take_while(char::is_ascii_digit).collect::<String>().parse().expect("a number")
}

/// Which squares of texels a frame has copied, by mip, face, column and row, and out of which bytes of the buffer.
fn copied(lines: &[String]) -> Vec<([u32; 4], Range<u32>)> {
    let copies = lines.iter().filter(|line| command(line) == "vkCmdCopyBufferToImage");
    let square = |region: &str| {
        let number = |name: &str| number(region, &format!("{name}: "));
        let from = number("bufferOffset");
        let to = ["mipLevel", "baseArrayLayer", "VkOffset3D { x", " y"].map(number);
        (to, from..from + 2 * number("width") * number("height"))
    };
    copies.flat_map(|line| line.split("VkBufferImageCopy {").skip(1)).map(square).collect()
}

/// In a window one picture is drawn while the one before is on its way. Relief is filled as fast as offscreen, no tile is
/// written to where a picture on its way copies from, and each goes to the GPU once, whatever becomes of the picture that it
/// was to go with: if the commands for that are not handed over, it goes with the next one.
#[test]
fn e2e_tiles_go_to_the_gpu_once() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let (size, hills) = ((160, 120), other_hills());
    let right = {
        let mut eng = engine(size.0, size.1, SDR);
        hills.given_to(&mut eng);
        eng.render(&frame_of(&norway(0, size), None, 256, RELIEF)).unwrap();
        decode_rgb8(eng.pixel_layout(), eng.pixels())
    };
    let says = |command, result, done| Some(Answer { command, after: 0, times: 1, result, done });
    // What happens to a picture, what becomes of it, and whether its commands were handed over.
    let fates = [
        ("nothing", None, Ok(1), true),
        ("the one two before is not done", says("vkWaitForFences", VK_TIMEOUT, false), Err(GpuError::Timeout), false),
        ("no image is free", says("vkAcquireNextImageKHR", VK_NOT_READY, false), Err(GpuError::Timeout), false),
        ("the window has changed", says("vkAcquireNextImageKHR", VK_ERROR_OUT_OF_DATE_KHR, false), Ok(0), false),
        ("the window has changed since", says("vkQueuePresentKHR", VK_ERROR_OUT_OF_DATE_KHR, true), Ok(0), true),
    ];
    for (what, fate, becomes, handed_over) in fates {
        let mut eng = surface_engine(size.0, size.1, SDR);
        let bare = live(&eng);
        let draw = |eng: &mut Engine| {
            let frame = frame_of(&norway(0, eng.size()), None, eng.relief(), RELIEF);
            eng.render(&frame).map(|stats| (stats.presents, stats.upload_bytes))
        };
        // (Two are on their way.)
        (0..FRAMES_IN_FLIGHT).for_each(|_| assert_eq!(draw(&mut eng), Ok((1, 0))));
        eng.set_relief(Some(ReliefSize { levels: 2, at_once: 4 })).unwrap();
        let (mut there, mut before) = (BTreeSet::new(), Vec::new());
        for n in 0..8 {
            assert_eq!(hills.feed(&mut eng), if n < 7 { 4 } else { 2 }, "{what}: picture {n}");
            let relief = eng.relief();
            // (It happens to one in the middle.)
            let mut fate = fate.filter(|_| n == 4);
            let lines = loop {
                let journal = journal::record();
                let drawn = {
                    let _answers = fate.map(|fate| answer(&[fate]));
                    draw(&mut eng)
                };
                let lines = journal.take();
                let there = fate.is_none() || handed_over;
                assert_eq!(drawn.map(|drawn| drawn.0), if fate.is_some() { becomes } else { Ok(1) }, "{what}: picture {n}");
                assert_eq!(copied(&lines).is_empty(), !there, "{what}: picture {n}");
                assert_eq!((eng.relief(), eng.wanted_slopes().is_some()), (relief, there && n < 7), "{what}: picture {n}");
                if there {
                    break lines;
                }
                fate = None;
            };
            let copies = copied(&lines);
            for (to, from) in &copies {
                assert!(there.insert(*to), "{what}: {to:?} comes twice");
                let apart = |other: &Range<u32>| from.end <= other.start || other.end <= from.start;
                assert!(before.iter().rev().take(FRAMES_IN_FLIGHT).flatten().all(apart), "{what}: written while it may be copied");
            }
            before.push(copies.into_iter().map(|(_, from)| from).collect::<Vec<_>>());
        }
        // (The six whole faces have seven smaller copies each.)
        assert_eq!((there.len(), eng.relief(), eng.wanted_slopes()), (30 + 6 * 7, 256, None), "{what}");
        // The buffer goes when the last picture is done that copies out of it. The next one only waits for the one before that.
        for buffers in [1, 0] {
            assert_eq!(draw(&mut eng), Ok((1, 0)), "{what}");
            assert_eq!(live(&eng).live_allocations, bare.live_allocations + 1 + buffers, "{what}: an image, and as long as that a buffer");
        }
        assert!(shown_as(&mut eng, |eng| frame_of(&norway(0, eng.size()), None, eng.relief(), RELIEF)) == right, "{what}: another picture");
        // (A buffer is there now that this was read back to.)
        eng.set_relief(None).unwrap();
        assert_eq!(live(&eng).live_allocations, bare.live_allocations + 1, "{what}");
    }
}

/// An image is in one layout at a time. Whoever copies into it, reads it or changes that has to name the one that it is in, from
/// the first tile to the last and afterwards. (Drivers that draw with the CPU have no use for layouts, and do not notice.)
#[test]
fn e2e_relief_is_in_the_layout_that_is_named() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let new_engines: [fn(u32, u32, OutputMode) -> Engine; 2] = [engine, surface_engine];
    for new_engine in new_engines {
        let journal = journal::record();
        let mut eng = new_engine(160, 120, SDR);
        eng.set_relief(Some(ReliefSize { levels: 2, at_once: 4 })).unwrap();
        // The 30 tiles come with 8 frames, and two more have nothing to bring.
        for _ in 0..10 {
            other_hills().feed(&mut eng);
            eng.render(&frame_of(&norway(0, eng.size()), None, eng.relief(), RELIEF)).unwrap();
        }
        let lines = journal.take();
        let cube = format!("viewType: {VK_IMAGE_VIEW_TYPE_CUBE},");
        let view = lines.iter().find(|line| command(line) == "vkCreateImageView" && line.contains(&cube)).expect("a cube");
        let image = format!("VkImage#{},", number(view, "image: VkImage#"));
        // The layout that it is in, the one that each set names, and how often it was changed, copied to and read.
        let (mut layout, mut named, mut counts) = (VK_IMAGE_LAYOUT_UNDEFINED, BTreeMap::new(), [0; 3]);
        for line in &lines {
            match command(line) {
                "vkUpdateDescriptorSets" => {
                    named.insert(number(line, "dstSet: VkDescriptorSet#"), number(line, "imageLayout: "));
                }
                "vkCmdPipelineBarrier" if line.contains(&image) => {
                    assert_eq!(number(line, "oldLayout: "), layout, "{line}");
                    layout = number(line, "newLayout: ");
                    counts[0] += 1;
                }
                "vkCmdCopyBufferToImage" => {
                    assert_eq!(number(line, &format!("{image} ")), layout, "{line}");
                    counts[1] += 1;
                }
                "vkCmdBindDescriptorSets" => {
                    assert_eq!(named[&number(line, "[VkDescriptorSet#")], layout, "{line}");
                    counts[2] += 1;
                }
                _ => {}
            }
        }
        // (Before the first copy it changes, and behind those of each frame. Up to 16 squares are one command: the first two frames
        // need two, for the smaller copies of the whole faces. The first one reads nothing yet.)
        assert_eq!((layout, counts), (VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, [1 + 8, 8 + 2, 9]));
    }
}

/// The globe's program finds the image, where all others find what they did before: that is all of it. And while it is filled,
/// copies come before the pass: in the middle of one a GPU that draws in tiles would have to store them and begin anew.
#[test]
fn e2e_a_frame_with_relief_is_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let (size, hills) = ((320, 200), few_hills());
    let view = norway(0, size);
    let at = |lines: &[String], name: &str| lines.iter().position(|line| command(line) == name).unwrap_or_else(|| panic!("no {name}"));
    for (what, world, features) in pictures() {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_land(world.map(|world| &world.corners)).unwrap();
        // With tiles, though none can be read yet.
        let plain = frame_of(&view, world, 0, features);
        eng.render(&plain).unwrap();
        let without = told(&mut eng, &plain);
        eng.set_relief(Some(ReliefSize { levels: 1, at_once: 2 })).unwrap();
        for some in 0..3 {
            assert_eq!(hills.feed(&mut eng), 2);
            let with = told(&mut eng, &plain);
            let begins = at(&without, "vkBeginCommandBuffer") + 1;
            let more = at(&with, "vkCmdBeginRenderPass") - at(&without, "vkCmdBeginRenderPass");
            let copies: Vec<&str> = with[begins..begins + more].iter().map(|line| command(line)).collect();
            // (Two whole faces, each with seven smaller copies, are one command. The first time the image is made ready.)
            let expected = ["vkCmdPipelineBarrier", "vkCmdCopyBufferToImage", "vkCmdPipelineBarrier"];
            assert_eq!(copies, expected[usize::from(some > 0)..], "{what}");
            // (The journal numbers what it meets, and with the copies come another image and a buffer. The last time the buffer goes.)
            let names = |lines: &[String]| lines.iter().map(|line| command(line).to_string()).collect::<Vec<_>>();
            let behind = names(&with[begins + more..]);
            let gone: &[&str] = if some == 2 { &["vkDestroyBuffer", "vkFreeMemory"] } else { &[] };
            assert_eq!(names(&with[..begins]), names(&without[..begins]), "{what}");
            assert_eq!(
                behind.iter().filter(|name| !gone.contains(&name.as_str())).collect::<Vec<_>>(),
                names(&without[begins..]).iter().collect::<Vec<_>>()
            );
        }

        let frame = frame_of(&view, world, eng.relief(), features.with(RELIEF));
        eng.render(&frame).unwrap();
        let with = told(&mut eng, &frame);
        assert_eq!(with.len(), without.len() + 1, "{what}");
        // The program that draws what is seen of the globe is the last one.
        let last = without.iter().rposition(|line| command(line) == "vkCmdBindPipeline").expect("a program");
        assert_eq!(with[..=last], without[..=last], "{what}: before it");
        let number = |line: &str| {
            let behind = line.split_once("VkPipelineLayout#").unwrap_or_else(|| panic!("no layout in {line}")).1;
            behind.chars().take_while(char::is_ascii_digit).collect::<String>()
        };
        let [ours, theirs] = [&with[last + 1], &without[last + 1]].map(|line| number(line));
        let set = 1 + usize::from(world.is_some());
        assert_eq!(
            with[last + 1],
            format!(
                "vkCmdBindDescriptorSets(VkCommandBuffer#1, {VK_PIPELINE_BIND_POINT_GRAPHICS}, VkPipelineLayout#{ours}, 2, 1, [VkDescriptorSet#{set}], 0, null)"
            ),
            "{what}"
        );
        // With the same push constants, which go to the program's own layout.
        let push = |line: &str, layout: &str| line.replace(&format!("VkPipelineLayout#{layout},"), "VkPipelineLayout#its own,");
        assert_eq!(command(&with[last + 2]), "vkCmdPushConstants");
        assert_eq!(push(&with[last + 2], &ours), push(&without[last + 1], &theirs), "{what}");
        assert_eq!(with[last + 3..], without[last + 2..], "{what}: behind it");
        assert_eq!(ours == theirs, world.is_none(), "{what}: with land in set 0 it is another layout than the land's");
    }
}

/// Set 0, in which the land's masks are, was bound before, for the programs that draw them. It stays bound for the globe's only if
/// what that finds begins as it does for them: with the same kind of set, and the same push constants. That is so whatever came
/// first of land, stars and relief. The stars are in set 1, as in a program without relief. (No driver has to notice if any of it is
/// otherwise.)
#[test]
fn e2e_what_programs_with_relief_find_begins_as_without() {
    let _gpu = gpu_lock();
    let journal = journal::record();
    let mut eng = engine(160, 120, SDR);
    // For each layout that was made since the last time, which sets go there and how many push constants.
    let made = || -> Vec<(Vec<String>, String)> {
        let lines = journal.take().into_iter().filter(|line| command(line) == "vkCreatePipelineLayout");
        let says = |line: String| {
            let (_, sets) = line.split_once("pSetLayouts: [").unwrap_or_else(|| panic!("no sets in {line}"));
            let (sets, constants) = sets.split_once("], ").unwrap_or_else(|| panic!("no end of the sets in {line}"));
            (sets.split(", ").map(str::to_string).collect(), constants.to_string())
        };
        lines.map(says).collect()
    };
    journal.take();
    for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        // Those that came with each of the three.
        let mut came: [Vec<(Vec<String>, String)>; 3] = Default::default();
        for part in order {
            match part {
                0 => eng.set_land(Some(&World::with_lines().corners)).unwrap(),
                1 => eng.set_stars(Some(few_stars())).unwrap(),
                _ => eng.set_relief(Some(ReliefSize { levels: 1, at_once: 6 })).unwrap(),
            }
            came[part] = made();
        }
        // With one set there is one each for the land and the stars by themselves, and with three there are those of relief. Where one of
        // these has no land or no stars, its own kind of set stands in their place. (That was one with nothing in it, and this test asked
        // for it. Drivers of Adreno 5xx crash on such a one: docs/DRIVERS.md.)
        let only = |part: usize| {
            let alone: Vec<&String> = came[part].iter().filter(|(sets, _)| sets.len() == 1).map(|(sets, _)| &sets[0]).collect();
            let [one] = alone[..] else { panic!("{alone:?} instead of one layout with one set, in the order {order:?}") };
            one
        };
        let (land, stars) = (only(0), only(1));
        let all: Vec<&(Vec<String>, String)> = came.iter().flatten().collect();
        let mut ours: Vec<&[String]> = all.iter().filter(|(sets, _)| sets.len() == 3).map(|(sets, _)| &sets[..]).collect();
        let bare = ours.iter().find(|sets| sets[0] == sets[1]).unwrap_or_else(|| panic!("none without land and stars in {ours:?}"));
        let cube = &bare[2];
        let mut expected = [[cube, cube, cube], [land, cube, cube], [cube, stars, cube], [land, stars, cube]];
        ours.sort_unstable();
        expected.sort_unstable();
        assert!(ours.iter().zip(&expected).all(|(ours, expected)| ours.iter().eq(expected.iter().copied())), "{ours:?}, {expected:?}");
        assert_eq!((ours.len(), BTreeSet::from([land, stars, cube]).len()), (4, 3), "in the order {order:?}");
        assert!(all[0].1.contains("size: 128") && all.iter().all(|(_, constants)| *constants == all[0].1), "{all:?}");
        eng.set_land(None).unwrap();
        eng.set_stars(None).unwrap();
        eng.set_relief(None).unwrap();
        journal.take();
    }
}
