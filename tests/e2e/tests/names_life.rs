//! What names cost an engine, that nothing of them is there without them, and that they come through
//! whatever happens to an engine. (What they look like is what `names.rs` is about, and which ones a
//! picture has, `names_chosen.rs`.)
#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, Report, answer, change_reports, change_surface_capabilities};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{
    DEFAULT_FRAME_TIMEOUT, Engine, EngineConfig, FRAMES_IN_FLIGHT, GpuError, Scene, Settings, SurfaceSource, build_frame_with,
};
use atlas_frame::{Features, Frame, Layer, MAX_NAMES, MAX_PACKETS, NAME_WORDS, NAMES_WORDS, NameDraw, OutputMode, TileDraw, View};
use atlas_geo::names::Kind;
use atlas_land::Land;
use atlas_measure::{AllocScope, FrameStats, HeldScope, heap_tracking_active};
use atlas_vk::*;
use e2e::failing::{FAILURE, command, fail_each_call};
use e2e::land::World;
use e2e::life::{SDR, Simple, above, calls, fails_anywhere, fails_in_a_window, few_names, live, moves_to_another_format, norway, shown_as};
use e2e::lines::LINES;
use e2e::names::{Named, made_up};
use e2e::{Rng, engine, gpu_lock, surface_engine};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const NAMES: Features = Features::NAMES;

/// The three kinds of passes that names are drawn in, by what else is in the picture.
fn passes() -> [(&'static str, Option<&'static World>, Features); 3] {
    let land = Features::ALL.with(Features::LAND);
    let all = land.with(Features::LAKES).with(Features::ICE).with(LINES);
    [("no land", None, Features::ALL), ("land", Some(World::with_lines()), land), ("lines", Some(World::with_lines()), all)]
}

/// Puts all that there is into a frame, as far as `features` say so.
fn fill(frame: &mut Frame, view: &View, land: Option<&Land>, named: Option<&Named>, features: Features) {
    let scene = Scene { land, names: named.map(|named| &named.chosen), ..Scene::default() };
    build_frame_with(frame, view, &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
}

fn frame_of(view: &View, world: Option<&World>, named: Option<&Named>, features: Features) -> Frame {
    let mut frame = Frame::new();
    fill(&mut frame, view, world.map(|world| &world.land), named, features);
    frame
}

/// On the way through Europe.
fn europe(step: u32, size: (u32, u32)) -> View {
    above(44.0 + 0.1 * f64::from(step), 6.0 + 0.2 * f64::from(step), 600_000.0, -0.9, size)
}

/// In the south of the Pacific, with no name in sight.
fn nowhere(size: (u32, u32)) -> View {
    above(-55.0, -140.0, 100_000.0, -0.9, size)
}

/// What a frame costs, but for names, and what it costs with them: one draw for each, of two triangles
/// for every letter and two more, what all of them have in common, and what each is drawn with. Letters
/// are in the GPU's memory once and for all. And a program for each kind of pass is made when the first
/// name is to be seen in one.
#[test]
fn e2e_names_cost_what_they_say() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let size = (640, 360);
    let named = Named::shipped();
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&World::with_lines().corners)).unwrap();
    let without = live(&eng);
    eng.set_names(Some(&named.words)).unwrap();
    let with = live(&eng);
    // What the document says, and a user pays: another number is another decision.
    let bytes = 4 * named.words.words().len() as u64;
    assert_eq!(bytes, 531_200);
    // Drivers may round it up.
    let more = with.live_bytes - without.live_bytes;
    assert!((bytes..bytes + 64 * 1024).contains(&more), "{more} bytes instead of {bytes}");
    assert_eq!(with.live_allocations - without.live_allocations, 1);
    // The buffer; a set that leads to it, in its pool, and of which kind the set is; and what else
    // programs find.
    assert_eq!(with.live_objects - without.live_objects, 1 + 2 + 1);
    // On the CPU a list of places is all that stays.
    let held = HeldScope::begin();
    let (list, words) = atlas_names::Names::new(&named.names, &named.letters).unwrap();
    drop(words);
    assert_eq!((list.len(), held.bytes()), (7_895, 315_800));

    let counts = |s: &FrameStats| [s.passes, s.draw_calls, s.pipeline_binds, s.push_constant_bytes, s.vertices, s.upload_bytes as u32];
    let mut frame = Frame::new();
    for (what, world, features) in passes() {
        let land = world.map(|world| &world.land);
        let (mut programs, mut least, mut most) = (0, u32::MAX, 0);
        for step in 0..40 {
            let view = if step % 8 == 7 { nowhere(size) } else { europe(step, size) };
            fill(&mut frame, &view, land, Some(named), features);
            let plain = eng.render(&frame).unwrap();
            let settled = live(&eng);
            let scope = AllocScope::begin();
            fill(&mut frame, &view, land, Some(named), features.with(NAMES));
            let stats = eng.render(&frame).unwrap();
            let allocations = (stats.heap_allocs, scope.allocs());
            let names = frame.drawn_names();
            let count = names.len() as u32;
            let letters: u32 = names.iter().map(|name| name.count).sum();
            let shared = if count > 0 { 4 * NAMES_WORDS as u32 } else { 0 };
            let expected = [0, count, u32::from(count > 0), shared + count * 4 * NAME_WORDS as u32, 6 * (letters + count), 0];
            let more: Vec<u32> = counts(&stats).iter().zip(counts(&plain)).map(|(with, without)| with - without).collect();
            assert_eq!(more, expected, "{what}, step {step}");
            assert_eq!(frame.push_bytes(), stats.push_constant_bytes, "the frame says so itself");
            // (How many pixels names are drawn to, only the GPU knows.)
            assert_eq!(stats.shaded_pixels, plain.shaded_pixels);
            if stats.pipelines_created == 0 {
                assert_eq!(allocations, (0, 0), "{what}, step {step} allocated");
                assert_eq!(live(&eng), settled, "{what}, step {step} made something that stayed");
            }
            programs += stats.pipelines_created;
            (least, most) = (least.min(count), most.max(count));
        }
        assert_eq!(programs, 1, "{what}: programs for names");
        assert!(least == 0 && (12..=60).contains(&most), "{what}: {least} to {most} names");
    }
}

/// All that the driver is told about a frame, word for word, but for how much time is left to wait.
fn told(eng: &mut Engine, frame: &Frame) -> Vec<String> {
    let journal = journal::record();
    assert_eq!(eng.render(frame).unwrap().upload_bytes, 0);
    let without_time = |line: String| match command(&line) {
        "vkWaitForFences" => line.rsplit_once(", ").expect("a time").0.to_string(),
        _ => line,
    };
    journal.take().into_iter().map(without_time).collect()
}

/// Rule 6 for names: if they are off, or none is in sight, it is as if there had never been any, in what a
/// frame consists of, in every word that the driver is told, and in the picture.
#[test]
fn e2e_names_that_are_off_are_not_there() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let named = Named::shipped();
    let [mut eng, mut innocent] = [0; 2].map(|_| engine(size.0, size.1, SDR));
    for eng in [&mut eng, &mut innocent] {
        eng.set_land(Some(&World::with_lines().corners)).unwrap();
    }
    eng.set_names(Some(&named.words)).unwrap();
    for (what, world, features) in passes() {
        for (place, view, on) in [("Europe", europe(0, size), false), ("nowhere", nowhere(size), true), ("nowhere", nowhere(size), false)] {
            // Without any data, and with them.
            let never = frame_of(&view, world, None, features.with(NAMES));
            let off = frame_of(&view, world, Some(named), if on { features.with(NAMES) } else { features });
            assert!(off.drawn_names().is_empty() && off.names == never.names, "{what}, {place}");
            assert_eq!((off.packets(), off.push_bytes()), (never.packets(), never.push_bytes()), "{what}, {place}");
            // (The first time a program is made.)
            innocent.render(&never).unwrap();
            eng.render(&off).unwrap();
            assert_eq!(told(&mut innocent, &never), told(&mut eng, &off), "{what}, {place}");
            assert!(innocent.pixels() == eng.pixels(), "{what}, {place}: another picture");
        }
        // And what they are when they are there.
        let without = innocent.render(&frame_of(&europe(0, size), world, None, features)).map(|_| innocent.pixels().to_vec()).unwrap();
        eng.render(&frame_of(&europe(0, size), world, Some(named), features.with(NAMES))).unwrap();
        let differ = eng.pixels().chunks_exact(4).zip(without.chunks_exact(4)).filter(|(a, b)| a != b).count();
        assert!(differ > 2000, "{what}: names show in {differ} pixels");
    }
    // Taken away, nothing is left of them: not the programs for the three kinds of passes either.
    eng.set_names(None).unwrap();
    assert_eq!(live(&eng), live(&innocent));
}

/// Whatever safe code can write into a frame with names: what does not fit is refused before the driver
/// hears of it, and the engine goes on.
#[test]
fn e2e_a_frame_with_names_that_do_not_fit_is_refused() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let named = few_names();
    let world = World::with_lines();
    let good = &frame_of(&norway(0, size), None, Some(named), Features::ALL.with(NAMES));
    assert_eq!(good.drawn_names().len(), 3);
    let with = |names: &[NameDraw], edit: &dyn Fn(&mut Frame)| {
        let mut frame = Frame::new();
        (frame.target, frame.names) = (good.target, good.names);
        good.packets().iter().for_each(|packet| frame.push(*packet).unwrap());
        names.iter().for_each(|name| frame.push_name(*name).unwrap());
        edit(&mut frame);
        frame
    };
    let with_name = |edit: &dyn Fn(&mut NameDraw)| {
        let mut names = good.drawn_names().to_vec();
        edit(&mut names[1]);
        with(&names, &|_| ())
    };
    let (begin, end) = (named.words.begin(), named.words.words().len() as u32);
    let mut eng = engine(size.0, size.1, SDR);
    // This engine has no names yet, and the next moment others.
    let mismatched = |eng: &mut Engine, what: &str| {
        let mut error = None;
        let sent = calls(|| error = eng.render(good).err());
        assert_eq!((sent, error), (vec![], Some(GpuError::FrameMismatch)), "{what}");
    };
    mismatched(&mut eng, "an engine without names");
    let others = made_up(&[(Kind::Country, 12, [61.0, 9.5], "Other"), (Kind::Town, 14, [59.5, 5.5], "ones")]);
    eng.set_names(Some(&others.words)).unwrap();
    mismatched(&mut eng, "an engine with other names");
    eng.set_names(Some(&named.words)).unwrap();
    // This much is allowed: as they are, one letter of a name, all that there are, up to 64 of them, and
    // the same name again and again.
    let one = good.drawn_names()[0];
    for frame in [
        with(good.drawn_names(), &|_| ()),
        with_name(&|name| name.count = 1),
        with_name(&|name| (name.first, name.count) = (begin + 1, end - begin - 2)),
        with(&[one; MAX_NAMES], &|_| ()),
    ] {
        eng.render(&frame).unwrap();
    }
    eng.render(good).unwrap();
    let (right, settled) = (eng.pixels().to_vec(), eng.gpu_stats());
    let refused = |frame: &Frame, eng: &mut Engine, what: &str| {
        let mut error = None;
        let sent = calls(|| error = eng.render(frame).err());
        assert_eq!(sent, [], "{what} reached the driver: {error:?}");
        assert!(matches!(error, Some(GpuError::InvalidArgument(_))), "{what}: {error:?}");
    };
    for (what, frame) in [
        ("a name that begins before all of them", with_name(&|name| name.first = begin)),
        ("a name out of the images of letters", with_name(&|name| name.first = 1)),
        ("a name that ends behind all of them", with_name(&|name| name.count = end - name.first)),
        ("a name that begins there", with_name(&|name| (name.first, name.count) = (end - 1, 1))),
        ("a name that begins at the end of all numbers", with_name(&|name| name.first = u32::MAX)),
        ("a name that goes beyond all numbers", with_name(&|name| name.count = u32::MAX)),
        ("a name without a letter", with_name(&|name| name.count = 0)),
    ] {
        refused(&frame, &mut eng, what);
    }
    for wrong in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for word in 0..NAME_WORDS {
            refused(&with_name(&|name| name.push[word] = wrong.to_bits()), &mut eng, "a name with what is no number");
        }
        // (A name has one number more than all of them share, since it says how far it leans.)
        for word in 0..NAMES_WORDS {
            let shared = with(good.drawn_names(), &|frame| frame.names.push[word] = wrong.to_bits());
            refused(&shared, &mut eng, "names with what is no number");
        }
    }
    // Numbers with which the programs would come to infinite ones: the first is the size, the sixth and seventh are where
    // it is. (All others are colours.) A million pixels away is far enough for any picture.
    let far = 1_048_576.0f32;
    for (word, wrong) in [(0, 0.0), (0, -16.0), (0, 1e-30), (0, 1e30), (5, 1e30), (5, -1e30), (6, 1e30), (6, -1.1 * far)] {
        refused(&with_name(&|name| name.push[word] = wrong.to_bits()), &mut eng, "a name that is in no picture");
    }
    for (word, allowed) in [(0, 1.0 / 1024.0), (0, far), (5, far), (5, -far), (6, far), (6, -far), (1, 1e30), (4, -1e30)] {
        eng.render(&with_name(&|name| name.push[word] = allowed.to_bits())).unwrap();
    }
    // Behind them is how far it leans, for as much up: as far as that at the most.
    for wrong in [1.01, -1.01, 1e30, -1e30] {
        refused(&with_name(&|name| name.push[7] = f32::to_bits(wrong)), &mut eng, "a name that lies down");
    }
    for allowed in [1.0, -1.0, 0.2, -0.0] {
        eng.render(&with_name(&|name| name.push[7] = f32::to_bits(allowed))).unwrap();
    }
    eng.render(good).unwrap();
    assert!(eng.pixels() == &right[..], "another picture after frames that were refused");
    assert_eq!(eng.gpu_stats(), settled);

    // More letters than a name can have.
    let long = made_up(&[(Kind::Town, 0, [60.0, 6.0], &"l".repeat(63)), (Kind::Town, 0, [60.0, 6.0], "l")]);
    let mut frame = frame_of(&norway(0, size), None, Some(&long), Features::ALL.with(NAMES));
    let name = frame.drawn_names()[0];
    assert_eq!(name.count, 64);
    eng.set_names(Some(&long.words)).unwrap();
    eng.render(&frame).unwrap();
    frame.push_name(NameDraw { count: 65, ..name }).unwrap();
    refused(&frame, &mut eng, "a name of 65 letters");

    // All vertices of a frame have to be numbers of 32 bits. The most that names have counts with those of
    // tiles, and it is only for that that this one is refused.
    eng.set_land(Some(&world.corners)).unwrap();
    let areas = passes()[2].2.without(Features::RIVERS).without(Features::BORDERS);
    let ground = frame_of(&norway(0, size), Some(world), None, areas);
    let corners = world.corners.words().len() as u32;
    let tiles = |mut left: u64| {
        let mut frame = Frame::new();
        (frame.target, frame.land) = (ground.target, ground.land);
        let push = ground.tiles()[0].push;
        let mut tile = || {
            let count = left.min(u64::from(corners)) as u32;
            // (None has a single corner.)
            let count = if left - u64::from(count) == 1 { count - 1 } else { count };
            left -= u64::from(count);
            (count > 0).then_some(TileDraw { first: 0, count, push })
        };
        let layers = [Layer::Land, Layer::Lakes, Layer::Ice].into_iter().flat_map(|layer| [layer; 128]);
        layers.for_each(|layer| tile().into_iter().for_each(|tile| frame.push_tile_of(layer, tile).unwrap()));
        assert_eq!(left, 0, "so many corners do not fit");
        ground.packets().iter().for_each(|packet| frame.push(*packet).unwrap());
        frame
    };
    let names = 6 * 65 * MAX_NAMES as u64;
    // (A triangle covers land, one ice, and one is for no line, which a frame in motion has where none is in sight.)
    let most = (u64::from(u32::MAX) - names) / 3 - 3 - MAX_PACKETS as u64;
    refused(&tiles(most + 1), &mut eng, "more vertices than can be counted");
    // One corner less is let through. (The driver never hears of it: it would draw for hours.)
    let _answer = answer(&[Answer { command: "vkBeginCommandBuffer", after: 0, times: 1, result: FAILURE, done: false }]);
    let error = eng.render(&tiles(most)).err();
    assert_eq!(error, Some(GpuError::Vk { call: "vkBeginCommandBuffer", result: FAILURE }));
}

/// Every call that names consist of fails once: when they come, when others take their place, and in the
/// first picture with them.
#[test]
fn e2e_names_that_fail_anywhere_leave_nothing_behind() {
    let _gpu = gpu_lock();
    let (size, named) = ((160, 120), few_names());
    let others = made_up(&[(Kind::Town, 14, [59.5, 5.5], "Others")]);
    let [frame, plain] = [NAMES, Features::NONE].map(|features| frame_of(&norway(0, size), None, Some(named), features));
    let fresh = |words| {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_names(words).unwrap();
        eng
    };
    let mut eng = fresh(Some(&named.words));
    eng.render(&frame).unwrap();
    let right = eng.pixels().to_vec();
    drop(eng);
    let bare = live(&fresh(None));
    let draws = |eng: &mut Engine, line: &str| {
        eng.render(&frame).unwrap_or_else(|e| panic!("{e} after {line}"));
        assert!(eng.pixels() == &right[..], "another picture after {line}");
    };

    for (what, before) in [("names", None), ("other names", Some(&others.words))] {
        let failed = fail_each_call(what, |journal, failing| {
            let mut eng = fresh(before);
            let begin = journal.take();
            let set = eng.set_names(Some(&named.words));
            let calls = [begin, journal.take()];
            let Some(line) = failing else {
                set.expect("names");
                draws(&mut eng, "nothing");
                return calls;
            };
            let expected = match command(line) {
                "vkGetDeviceProcAddr" => format!("MissingCommand({})", line.split(", ").nth(1).unwrap().trim_end_matches(')')),
                name => format!("Vk {{ call: {name:?}, result: {FAILURE} }}"),
            };
            assert_eq!(format!("{:?}", set.unwrap_err()), expected, "{line}");
            // A wait that failed proves nothing about frames in flight: that is the end.
            if command(line) == "vkDeviceWaitIdle" {
                return calls;
            }
            // There are none: neither those that came nor those that were there.
            assert_eq!(live(&eng), bare, "{line}: what was made before it is still there");
            assert_eq!(eng.render(&frame).err(), Some(GpuError::FrameMismatch), "{line}");
            eng.render(&plain).unwrap_or_else(|e| panic!("{e} without names, after {line}"));
            eng.set_names(Some(&named.words)).unwrap_or_else(|e| panic!("{e} after {line}"));
            draws(&mut eng, line);
            calls
        });
        assert!(failed >= 8, "only {failed} calls were made to fail");
    }

    let failed = fail_each_call("the first picture with names", |journal, failing| {
        let mut eng = fresh(Some(&named.words));
        eng.render(&plain).unwrap();
        let begin = journal.take();
        let drawn = eng.render(&frame);
        let calls = [begin, journal.take()];
        let Some(line) = failing else {
            assert_eq!(drawn.map(|stats| stats.pipelines_created), Ok(1));
            draws(&mut eng, "nothing");
            return calls;
        };
        assert!(drawn.is_err(), "went on without {line}");
        // It is the end if a program cannot be made, as it is with those of all other parts.
        assert_eq!(eng.render(&plain).err(), Some(GpuError::Failed), "{line}");
        // Then nothing of the engine's is touched any more, for nobody knows who still uses it.
        for words in [None, Some(&others.words)] {
            assert_eq!(eng.set_names(words), Err(GpuError::Failed), "{line}");
        }
        calls
    });
    assert!(failed >= 6, "only {failed} calls were made to fail");
}

/// Names are drawn in the passes that land and lines have. What becomes of these, whatever call of theirs
/// fails, is no harm to names: they are in the next picture that there is.
#[test]
fn e2e_names_come_through_a_land_that_fails_anywhere() {
    fails_anywhere(Simple::with_names());
}

#[test]
fn e2e_names_come_through_a_window_that_fails_anywhere() {
    fails_in_a_window(Simple::with_names());
}

#[test]
fn e2e_names_move_to_a_surface_of_another_format() {
    moves_to_another_format(Simple::with_names());
}

/// Land comes and goes, names do, and the picture gets another size, in any order: every picture is the
/// one that an engine draws that has never had anything else. And when the land is gone, there is no more
/// than in such an engine: the programs that drew names in its passes are gone, too.
#[test]
fn e2e_names_and_land_come_and_go_in_any_order() {
    let _gpu = gpu_lock();
    let lands = [None, Some(World::coarse()), Some(Simple::with_lines().world)];
    let others = made_up(&[(Kind::Town, 14, [61.5, 5.5], "Others"), (Kind::Town, 14, [59.5, 5.5], "Two")]);
    let names = [None, Some(few_names()), Some(&others)];
    let sizes = [(160, 120), (200, 90)];
    let give = |eng: &mut Engine, part: usize, to: usize| match part {
        0 => eng.set_land(lands[to].map(|world| &world.corners)).unwrap(),
        1 => eng.set_names(names[to].map(|named| &named.words)).unwrap(),
        _ => eng.resize(sizes[to].0, sizes[to].1).unwrap(),
    };
    let picture = |eng: &mut Engine, [land, named, size]: [usize; 3]| {
        let frame = frame_of(&norway(0, sizes[size]), lands[land], names[named], LINES.with(NAMES));
        assert_eq!(frame.drawn_names().is_empty(), named == 0);
        eng.render(&frame).unwrap();
        eng.pixels().to_vec()
    };
    let mut right = BTreeMap::new();
    let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
    picture(&mut eng, [0; 3]);
    let (settled, mut now, mut rng) = (live(&eng), [0; 3], Rng(0x676f));
    for step in 0..150 {
        let part = (rng.next_u64() % 3) as usize;
        now[part] = (rng.next_u64() % [3, 3, 2][part]) as usize;
        give(&mut eng, part, now[part]);
        let expected = right.entry(now).or_insert_with(|| {
            let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
            (0..3).for_each(|part| give(&mut eng, part, now[part]));
            (picture(&mut eng, now), live(&eng))
        });
        // (Now and then two changes follow each other without a picture in between.)
        if step % 5 != 0 {
            assert!(picture(&mut eng, now) == expected.0, "step {step}: another picture of {now:?}");
            assert!(now[0] > 0 || live(&eng) == expected.1, "step {step}: {:?} instead of {:?} for {now:?}", live(&eng), expected.1);
        }
    }
    assert_eq!(right.len(), 18, "not all of them have been there");
    (0..3).for_each(|part| give(&mut eng, part, 0));
    assert_eq!(live(&eng), settled, "something is left of what came and went");
}

/// While the GPU is busy for too long names stay, and so does everything that a frame in flight draws with.
#[test]
fn e2e_names_stay_until_the_gpu_is_done_with_them() {
    let _gpu = gpu_lock();
    let (size, named) = ((160, 120), few_names());
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_names(Some(&named.words)).unwrap();
    let frame = frame_of(&norway(0, size), None, Some(named), NAMES);
    eng.render(&frame).unwrap();
    let (right, settled) = (eng.pixels().to_vec(), eng.gpu_stats());
    let others = made_up(&[(Kind::Town, 14, [59.5, 5.5], "Others")]);
    {
        // The frame is handed over, and nobody hears that it is done.
        let _answers = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 3, result: VK_TIMEOUT, done: false }]);
        eng.set_frame_timeout(Duration::from_millis(5));
        assert_eq!(eng.render(&frame).err(), Some(GpuError::Timeout));
        let sent = calls(|| {
            assert_eq!(eng.set_names(None), Err(GpuError::Timeout));
            assert_eq!(eng.set_names(Some(&others.words)), Err(GpuError::Timeout));
        });
        assert_eq!(sent, [("vkWaitForFences", 2)], "asking is all that may happen");
    }
    eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    assert_eq!(eng.gpu_stats(), settled);
    eng.render(&frame).expect("the names that were there");
    assert!(eng.pixels() == &right[..], "another picture");
}

/// In a window one picture is drawn while the one before is on its way, and names are in both. They go when both
/// are done, whichever came last, also if others take their place. (Every test here is under the rules of order
/// that Vulkan has: they say so if a picture on its way has lost what it is drawn with.)
#[test]
fn e2e_names_go_when_no_picture_on_its_way_needs_them() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let (size, named) = ((160, 120), few_names());
    let others = made_up(&[(Kind::Town, 14, [59.5, 5.5], "Others")]);
    let mut eng = surface_engine(size.0, size.1, SDR);
    let [plain, frame, other] = [(None, Features::NONE), (Some(named), NAMES), (Some(&others), NAMES)]
        .map(|(named, features)| frame_of(&norway(0, size), None, named, features));
    let mut without = None;
    // An odd and an even number of pictures, so that each of the two is once the last one.
    for pictures in [FRAMES_IN_FLIGHT as u32 + 1, FRAMES_IN_FLIGHT as u32 + 2] {
        for (next, picture) in [(Some(&others), &other), (None, &plain)] {
            eng.set_names(Some(&named.words)).unwrap();
            for _ in 0..pictures {
                assert_eq!(eng.render(&frame).unwrap().presents, 1);
            }
            let sent = calls(|| eng.set_names(next.map(|named| &named.words)).unwrap());
            let waits = sent.iter().find(|(name, _)| *name == "vkWaitForFences").map_or(0, |(_, times)| *times);
            assert_eq!(waits as usize, FRAMES_IN_FLIGHT, "{sent:?}");
            assert_eq!(eng.render(picture).unwrap().presents, 1);
            eng.set_names(None).unwrap();
            assert_eq!(live(&eng), *without.get_or_insert(live(&eng)), "something of them is left after {pictures} pictures");
        }
    }
}

/// How long names may take to go counts from when they are told to, for all pictures on their way together, and
/// not from when the last picture was drawn.
#[test]
fn e2e_the_wait_for_names_to_go_begins_when_they_are_told_to() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let (size, named) = ((160, 120), few_names());
    let mut eng = surface_engine(size.0, size.1, SDR);
    eng.set_names(Some(&named.words)).unwrap();
    let limit = Duration::from_secs(5);
    eng.set_frame_timeout(limit);
    let frame = frame_of(&norway(0, size), None, Some(named), NAMES);
    for _ in 0..FRAMES_IN_FLIGHT + 1 {
        assert_eq!(eng.render(&frame).unwrap().presents, 1);
    }
    std::thread::sleep(Duration::from_millis(300));
    let journal = journal::record();
    let told = Instant::now();
    eng.set_names(None).unwrap();
    let took = told.elapsed();
    let given = |line: &String| {
        Some(Duration::from_nanos(line.strip_prefix("vkWaitForFences(")?.strip_suffix(')')?.rsplit(", ").next()?.parse().ok()?))
    };
    let given: Vec<Duration> = journal.take().iter().filter_map(given).collect();
    assert_eq!(given.len(), FRAMES_IN_FLIGHT);
    // (However slow the machine is just now: no more than all this took can be missing.)
    assert!(given[0] <= limit && given[0] + took >= limit, "{given:?}, and it took {took:?}");
    assert!(given.windows(2).all(|two| two[1] < two[0]), "each wait gets what is left: {given:?}");
}

/// Where there is no land names are drawn in the engine's own pass. On another screen that is made again if its
/// pixels are stored differently, and so is the program that draws names in it.
#[test]
fn e2e_names_without_land_move_to_a_surface_of_another_format() {
    let _gpu = gpu_lock();
    static FORMAT: AtomicU32 = AtomicU32::new(VK_FORMAT_B8G8R8A8_UNORM);
    let _formats = change_reports(|report| {
        if let Report::SurfaceFormats(formats) = report {
            *formats = vec![VkSurfaceFormatKHR { format: FORMAT.load(Ordering::Relaxed), colorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR }];
        }
    });
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let (size, named) = ((160, 120), few_names());
    let mut eng = surface_engine(size.0, size.1, SDR);
    eng.set_names(Some(&named.words)).unwrap();
    let picture = |_: &Engine| frame_of(&norway(0, size), None, Some(named), NAMES);
    let right = shown_as(&mut eng, picture);
    let settled = live(&eng).live_objects;
    for format in [VK_FORMAT_R8G8B8A8_UNORM, VK_FORMAT_B8G8R8A8_UNORM] {
        FORMAT.store(format, Ordering::Relaxed);
        eng.attach_surface(SurfaceSource::HEADLESS).unwrap();
        let shown = shown_as(&mut eng, picture);
        assert_eq!(eng.swapchain().unwrap().format, format);
        assert!(shown == right, "another picture in format {format}");
        assert_eq!(live(&eng).live_objects, settled, "a program for another format is left");
    }
}

/// Names let a part of what is there shine through. A picture for which a device cannot do that is as good as
/// one that it cannot draw into at all.
#[test]
fn e2e_a_picture_that_nothing_can_be_drawn_over_is_refused() {
    let _gpu = gpu_lock();
    let lib = e2e::vulkan_library();
    let start = |output| Engine::new(&EngineConfig::offscreen(64, 64, output, lib.as_deref())).err();
    assert_eq!([start(SDR), start(OutputMode::LinearHdr)], [None, None]);
    let _reports = change_reports(|report| {
        if let Report::Format(VK_FORMAT_R16G16B16A16_SFLOAT, about) = report {
            about.optimalTilingFeatures &= !VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BLEND_BIT;
        }
    });
    assert_eq!([start(SDR), start(OutputMode::LinearHdr)], [None, Some(GpuError::UnsupportedFormat(VK_FORMAT_R16G16B16A16_SFLOAT))]);
}

/// Names come last, over all else, in the part of a pass that draws what is seen. They have a buffer and
/// programs of their own, and all of a frame are drawn by one of those.
#[test]
fn e2e_a_frame_with_names_is_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let (size, named) = ((320, 200), few_names());
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_names(Some(&named.words)).unwrap();
    let cmd = "VkCommandBuffer#1";
    for (what, world, features) in passes() {
        eng.set_land(world.map(|world| &world.corners)).unwrap();
        let view = norway(0, size);
        let [plain, frame] = [features, features.with(NAMES)].map(|features| frame_of(&view, world, Some(named), features));
        // (The first time their programs are made.)
        let [plain, with] = [&plain, &frame].map(|frame| {
            eng.render(frame).unwrap();
            told(&mut eng, frame)
        });
        let at = with.iter().position(|line| command(line) == "vkCmdEndRenderPass").expect("the end of the pass");
        let count = with.len() - plain.len();
        // All else is as it is without them: but for which numbers the journal has given to what comes
        // later, and what comes behind them has none of those.
        assert_eq!(with[..at - count], plain[..at - count], "{what}: before the names");
        assert_eq!(with[at..], plain[at - count..], "{what}: behind the names");
        let ours = &with[at - count..at];
        // (The journal numbers what it meets, the first layout and set are those of the land.)
        let number = |line: &str, kind: &str| {
            let behind = line.split_once(&format!("{kind}#")).unwrap_or_else(|| panic!("no {kind} in {line}")).1;
            behind.chars().take_while(char::is_ascii_digit).collect::<String>()
        };
        let [program, layout, set] =
            [(0, "VkPipeline"), (1, "VkPipelineLayout"), (1, "VkDescriptorSet")].map(|(line, kind)| number(&ours[line], kind));
        for (mine, kind) in [(&program, "VkPipeline"), (&layout, "VkPipelineLayout"), (&set, "VkDescriptorSet")] {
            assert!(!plain.iter().any(|line| line.contains(&format!("{kind}#{mine},"))), "{what}: a {kind} that others have");
        }
        const BOTH: VkFlags = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
        let push = |from: u32, bytes: u32| format!("vkCmdPushConstants({cmd}, VkPipelineLayout#{layout}, {BOTH}, {from}, {bytes}, data)");
        let mut expected = vec![
            format!("vkCmdBindPipeline({cmd}, {VK_PIPELINE_BIND_POINT_GRAPHICS}, VkPipeline#{program})"),
            format!(
                "vkCmdBindDescriptorSets({cmd}, {VK_PIPELINE_BIND_POINT_GRAPHICS}, VkPipelineLayout#{layout}, 0, 1, \
                 [VkDescriptorSet#{set}], 0, null)"
            ),
            push(0, 28),
        ];
        // "Here" has four letters, "There" five and a dot, and "O, too" five, a comma's among them, and
        // a dot. Each begins behind a word that says so. (For each go 32 bytes to the GPU. They were 28 until
        // there were names that lean: how far one does is a number of its own.)
        let begin = named.words.begin() + 1;
        for (first, letters) in [(begin, 4), (begin + 5, 6), (begin + 12, 6)] {
            expected.extend([push(28, 32), format!("vkCmdDraw({cmd}, {}, 1, {}, 0)", 6 * (letters + 1), 6 * first)]);
        }
        assert_eq!(ours, expected, "{what}");
    }
}

/// What names are drawn with, call by call.
#[test]
fn e2e_names_are_made_of_these_objects() {
    let _gpu = gpu_lock();
    let named = few_names();
    let world = Simple::with_lines().world;
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&world.corners)).unwrap();
    let journal = journal::record();
    eng.set_names(Some(&named.words)).unwrap();
    const BOTH: VkFlags = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
    const NUMBERS: u32 = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER;
    let bytes = 4 * named.words.words().len();
    let made = journal.take();
    for expected in [
        // Letters and names are numbers that both programs read, and nothing else is there to be read.
        format!(
            "vkCreateDescriptorSetLayout(VkDevice#1, VkDescriptorSetLayoutCreateInfo {{ flags: 0, bindingCount: 1, pBindings: \
             [VkDescriptorSetLayoutBinding {{ binding: 0, descriptorType: {NUMBERS}, descriptorCount: 1, stageFlags: {BOTH}, \
             pImmutableSamplers: null }}] }}, null, out)"
        ),
        format!(
            "vkCreateDescriptorPool(VkDevice#1, VkDescriptorPoolCreateInfo {{ flags: 0, maxSets: 1, poolSizeCount: 1, \
             pPoolSizes: [VkDescriptorPoolSize {{ type: {NUMBERS}, descriptorCount: 1 }}] }}, null, out)"
        ),
        // (All that both programs are told: 60 bytes, and 56 until there were names that lean.)
        format!(
            "vkCreatePipelineLayout(VkDevice#1, VkPipelineLayoutCreateInfo {{ flags: 0, setLayoutCount: 1, pSetLayouts: \
             [VkDescriptorSetLayout#1], pushConstantRangeCount: 1, pPushConstantRanges: [VkPushConstantRange {{ stageFlags: {BOTH}, \
             offset: 0, size: 60 }}] }}, null, out)"
        ),
        format!(
            "vkCreateBuffer(VkDevice#1, VkBufferCreateInfo {{ flags: 0, size: {bytes}, usage: {VK_BUFFER_USAGE_STORAGE_BUFFER_BIT}, \
             sharingMode: {VK_SHARING_MODE_EXCLUSIVE}, queueFamilyIndexCount: 0, pQueueFamilyIndices: null }}, null, out)"
        ),
        format!(
            "vkUpdateDescriptorSets(VkDevice#1, 1, [VkWriteDescriptorSet {{ dstSet: VkDescriptorSet#1, dstBinding: 0, \
             dstArrayElement: 0, descriptorCount: 1, descriptorType: {NUMBERS}, pImageInfo: null, pBufferInfo: \
             [VkDescriptorBufferInfo {{ buffer: VkBuffer#1, offset: 0, range: {VK_WHOLE_SIZE} }}], pTexelBufferView: null }}], 0, null)"
        ),
    ] {
        let name = command(&expected);
        let found: Vec<&String> = made.iter().filter(|line| command(line) == name).collect();
        assert_eq!(found, [&expected]);
    }

    // A program that draws triangles, whichever way round, over what is there: all of what it writes, and
    // of what is there as much as that does not hide.
    let frame = frame_of(&norway(0, size), Some(world), Some(named), LINES.with(NAMES));
    eng.render(&frame).unwrap();
    let made = journal.take();
    let programs: Vec<&String> = made.iter().filter(|line| command(line) == "vkCreateGraphicsPipelines").collect();
    assert_eq!(programs.len(), 2, "one for names, and one for the globe");
    let (all, rest) = (VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA);
    let colors = VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT;
    for part in [
        "stageCount: 2, pStages: [".to_string(),
        "vertexBindingDescriptionCount: 0, ".to_string(),
        format!("topology: {VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST}, "),
        format!("cullMode: {VK_CULL_MODE_NONE}, "),
        format!("rasterizationSamples: {VK_SAMPLE_COUNT_1_BIT}, sampleShadingEnable: {VK_FALSE}, "),
        "pDepthStencilState: null, ".to_string(),
        format!(
            "attachmentCount: 1, pAttachments: [VkPipelineColorBlendAttachmentState {{ blendEnable: {VK_TRUE}, \
             srcColorBlendFactor: {all}, dstColorBlendFactor: {rest}, colorBlendOp: {VK_BLEND_OP_ADD}, \
             srcAlphaBlendFactor: {all}, dstAlphaBlendFactor: {rest}, alphaBlendOp: {VK_BLEND_OP_ADD}, colorWriteMask: {colors} }}]"
        ),
        // The last of three parts.
        "layout: VkPipelineLayout#1, ".to_string(),
        "subpass: 2, ".to_string(),
    ] {
        assert!(programs[0].contains(&part), "{part}\nis missing in\n{}", programs[0]);
    }
}
