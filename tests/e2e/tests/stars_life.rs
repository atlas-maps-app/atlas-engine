//! What stars cost an engine, that nothing of them is there without them, and that they come through
//! whatever happens to an engine. (What they look like is what `stars.rs` is about.)
#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, answer, change_surface_capabilities};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{DEFAULT_FRAME_TIMEOUT, Engine, FRAMES_IN_FLIGHT, GpuError, MAX_PIPELINES, Scene, Settings, build_frame_with};
use atlas_frame::{DrawPacket, Features, Frame, Layer, MAX_NAMES, MAX_PACKETS, TileDraw, View};
use atlas_geo::stars::{MAX_STARS, Stars, to_ecef};
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_globe::points::Light;
use atlas_math::{DQuat, DVec3};
use atlas_measure::{AllocScope, FrameStats, HeldScope, heap_tracking_active};
use atlas_vk::*;
use e2e::failing::{FAILURE, command, fail_each_call};
use e2e::land::World;
use e2e::life::{SDR, Simple, calls, fails_anywhere, fails_in_a_window, few_stars, live, moves_to_another_format, norway};
use e2e::lines::LINES;
use e2e::sky::{shipped_star_file, stars_of};
use e2e::{Rng, engine, gpu_lock, surface_engine};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const STARS: Features = Features::STARS;
const BOTH: VkFlags = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;

/// The three kinds of passes that the sky is drawn in, by what else is in the picture.
fn passes() -> [(&'static str, Option<&'static World>, Features); 3] {
    let land = Features::ALL.with(Features::LAND);
    let all = land.with(Features::LAKES).with(Features::ICE).with(LINES);
    [("no land", None, Features::ALL), ("land", Some(World::with_lines()), land), ("lines", Some(World::with_lines()), all)]
}

/// Puts all that there is into a frame, as far as `features` say so.
fn fill(frame: &mut Frame, view: &View, world: Option<&World>, stars: Option<(&Stars, DQuat)>, features: Features) {
    let scene = Scene { land: world.map(|world| &world.land), stars, ..Scene::default() };
    build_frame_with(frame, view, &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
}

/// With stars whose directions are in ECEF, as those of [`few_stars`].
fn frame_of(view: &View, world: Option<&World>, stars: Option<&Stars>, features: Features) -> Frame {
    let mut frame = Frame::new();
    fill(&mut frame, view, world, stars.map(|stars| (stars, DQuat::IDENTITY)), features);
    frame
}

/// Two stars in other places than those of [`few_stars`].
fn others() -> Stars {
    let few = few_stars().words();
    let place = |n: usize| DVec3::new(f32::from_bits(few[n][0]) as f64, f32::from_bits(few[n][1]) as f64, f32::from_bits(few[n][2]) as f64);
    let light = place(0).length();
    let between = (place(0) * 0.6 + place(1) * 0.4).normalize();
    let beside = (place(0) * 0.8 + place(1) * 0.2).normalize();
    stars_of(&[between, beside].map(|direction| Light { direction, light, color: [100; 3] }))
}

/// What the stars that ship cost: memory once and for all, and at night one draw for all of them, with 16
/// bytes that say how the sky is turned. By day, when nobody sees one, there is no draw. The globe is told
/// that there is no star in its own triangle, and one program draws all of that, for each kind of pass.
#[test]
fn e2e_stars_cost_what_they_say() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    // In the program they have as much room as on the GPU, 16 bytes each, and in the file 8.
    let file = std::fs::read(shipped_star_file()).unwrap();
    let held = HeldScope::begin();
    let stars = atlas_gate::stars(&file, 1 << 20).unwrap();
    assert_eq!((stars.count(), held.bytes(), file.len()), (5_945, 95_120, 47_576));

    let size = (640, 360);
    let mut eng = engine(size.0, size.1, SDR);
    for (land, objects) in [(None, 5), (Some(&World::with_lines().corners), 6)] {
        eng.set_land(land).unwrap();
        let without = live(&eng);
        eng.set_stars(Some(&stars)).unwrap();
        let with = live(&eng);
        // Drivers may round it up.
        let more = with.live_bytes - without.live_bytes;
        assert!((95_120..95_120 + 64 * 1024).contains(&more), "{more} bytes");
        assert_eq!(with.live_allocations - without.live_allocations, 1);
        // The buffer; a set that leads to it, in its pool, and of which kind the set is; and where the
        // globe's program finds that set, without land and with it.
        assert_eq!(with.live_objects - without.live_objects, objects);
        eng.set_stars(None).unwrap();
        assert_eq!(live(&eng), without);
    }

    eng.set_stars(Some(&stars)).unwrap();
    let counts = |s: &FrameStats| [s.passes, s.draw_calls, s.pipeline_binds, s.push_constant_bytes, s.vertices, s.upload_bytes as u32];
    let mut frame = Frame::new();
    for (what, world, features) in passes() {
        let mut programs = 0;
        for step in 0..12 {
            let day = norway(step, size);
            let night = View { exposure: NIGHT_EXPOSURE, sun_dir: -day.sun_dir, ..day };
            for (time, view) in [("day", day), ("night", night)] {
                let sky = Some((&stars, to_ecef(1.8e9 + 3600.0 * f64::from(step))));
                fill(&mut frame, &view, world, sky, features);
                let plain = eng.render(&frame).unwrap();
                let settled = live(&eng);
                let scope = AllocScope::begin();
                fill(&mut frame, &view, world, sky, features.with(STARS));
                let stats = eng.render(&frame).unwrap();
                let allocations = (stats.heap_allocs, scope.allocs());
                let more: Vec<u32> = counts(&stats).iter().zip(counts(&plain)).map(|(with, without)| with - without).collect();
                let drawn = frame.packets().get(1).map_or(0, |packet| packet.vertex_count);
                let what = format!("{what}, {time} {step}");
                match time {
                    "day" => assert_eq!((more, drawn), (vec![0, 0, 0, 48, 0, 0], 0), "{what}"),
                    _ => assert_eq!((more, drawn > 3 * 5000), (vec![0, 1, 0, 48 + 128, drawn, 0], true), "{what}: {drawn}"),
                }
                assert_eq!(frame.push_bytes(), stats.push_constant_bytes, "{what}: the frame says so itself");
                // (How many pixels stars are drawn to, only the GPU knows.)
                assert_eq!(stats.shaded_pixels, plain.shaded_pixels, "{what}");
                if stats.pipelines_created == 0 {
                    assert_eq!(allocations, (0, 0), "{what} allocated");
                    assert_eq!(live(&eng), settled, "{what} made something that stayed");
                }
                programs += stats.pipelines_created;
            }
        }
        assert_eq!(programs, 1, "{what}: programs for stars");
    }
}

/// All that the driver is told about a frame, word for word, but for how much time is left to wait.
fn told(eng: &mut Engine, frame: &Frame) -> Vec<String> {
    told_to(&journal::record(), eng, frame)
}

/// The same in a journal that goes on. It numbers what it meets, so in one of them a number is the same object.
fn told_to(journal: &journal::Recording, eng: &mut Engine, frame: &Frame) -> Vec<String> {
    assert_eq!(eng.render(frame).unwrap().upload_bytes, 0);
    let without_time = |line: String| match command(&line) {
        "vkWaitForFences" => line.rsplit_once(", ").expect("a time").0.to_string(),
        _ => line,
    };
    journal.take().into_iter().map(without_time).collect()
}

/// Rule 6 for stars: if they are off, or there are none, it is as if there had never been any, in what a frame
/// consists of, in every word that the driver is told, and in the picture.
#[test]
fn e2e_stars_that_are_off_are_not_there() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let [mut eng, mut innocent] = [0; 2].map(|_| engine(size.0, size.1, SDR));
    for eng in [&mut eng, &mut innocent] {
        eng.set_land(Some(&World::with_lines().corners)).unwrap();
    }
    eng.set_stars(Some(few_stars())).unwrap();
    let view = norway(0, size);
    for (what, world, features) in passes() {
        // Without any data, and with them.
        let never = frame_of(&view, world, None, features.with(STARS));
        let off = frame_of(&view, world, Some(few_stars()), features);
        assert_eq!((off.packets(), off.push_bytes()), (never.packets(), never.push_bytes()), "{what}");
        // (The first time a program is made.)
        innocent.render(&never).unwrap();
        eng.render(&off).unwrap();
        assert_eq!(told(&mut innocent, &never), told(&mut eng, &off), "{what}");
        assert!(innocent.pixels() == eng.pixels(), "{what}: another picture");
        // And what they are when they are there.
        eng.render(&frame_of(&view, world, Some(few_stars()), features.with(STARS))).unwrap();
        let differ = eng.pixels().chunks_exact(4).zip(innocent.pixels().chunks_exact(4)).filter(|(a, b)| a != b).count();
        assert!((30..5000).contains(&differ), "{what}: stars show in {differ} pixels");
    }
    // Taken away, nothing is left of them: not the programs for the three kinds of passes either.
    eng.set_stars(None).unwrap();
    assert_eq!(live(&eng), live(&innocent));
}

/// Whatever safe code can write into a frame with stars: what does not fit is refused before the driver hears
/// of it, and the engine goes on.
#[test]
fn e2e_a_frame_with_stars_that_do_not_fit_is_refused() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let world = World::with_lines();
    let good = &frame_of(&norway(0, size), None, Some(few_stars()), Features::ALL.with(STARS));
    let [globe, star] = good.packets() else { panic!("{} draws", good.packets().len()) };
    let with = |globe: DrawPacket, stars: &[DrawPacket]| {
        let mut frame = Frame::new();
        frame.target = good.target;
        frame.push(globe).unwrap();
        stars.iter().for_each(|star| frame.push(*star).unwrap());
        frame
    };
    let refused = |eng: &mut Engine, frame: &Frame, what: &str| {
        let mut error = None;
        let sent = calls(|| error = eng.render(frame).err());
        assert_eq!(sent, [], "{what} reached the driver: {error:?}");
        assert!(matches!(error, Some(GpuError::InvalidArgument(_))), "{what}: {error:?}");
    };
    // This engine has no stars yet, and the next moment too few.
    let mut eng = engine(size.0, size.1, SDR);
    let mut error = None;
    let sent = calls(|| error = eng.render(good).err());
    assert_eq!((sent, error), (vec![], Some(GpuError::FrameMismatch)), "an engine without stars");
    eng.set_stars(Some(&others())).unwrap();
    refused(&mut eng, good, "more stars than this engine has");
    eng.set_stars(Some(few_stars())).unwrap();
    // This much is allowed: as they are, one of them, and all of them as often as there is room.
    let all = 3 * few_stars().count() as u32;
    assert_eq!((star.first_vertex, star.vertex_count), (3, all));
    let some = |first_vertex, vertex_count| DrawPacket { first_vertex, vertex_count, ..*star };
    for frame in [with(*globe, &[some(3, 3)]), with(*globe, &[*star; MAX_PACKETS - 1])] {
        eng.render(&frame).unwrap();
    }
    eng.render(good).unwrap();
    let (right, settled) = (eng.pixels().to_vec(), eng.gpu_stats());
    for (first, count) in [(3, all + 3), (3, 0), (3, 2), (3, 4), (3, u32::MAX), (0, all), (6, 3), (4, 3), (u32::MAX, 3), (0, 6)] {
        refused(&mut eng, &with(*globe, &[some(first, count)]), &format!("{count} corners from {first} on"));
        refused(&mut eng, &with(some(first, count), &[]), &format!("{count} corners from {first} on, and no globe"));
    }
    eng.render(good).unwrap();
    assert!(eng.pixels() == &right[..], "another picture after frames that were refused");
    assert_eq!(eng.gpu_stats(), settled);

    // All vertices of a frame have to be numbers of 32 bits, and with many stars there are many of them.
    eng.set_land(Some(&world.corners)).unwrap();
    let mut rng = Rng(8);
    // (So bright that they are drawn by day.)
    let anywhere = |_| Light { direction: rng.direction(), light: 1.0e-7, color: [100; 3] };
    let many = stars_of(&(0..MAX_STARS).map(anywhere).collect::<Vec<_>>());
    eng.set_stars(Some(&many)).unwrap();
    let features = Features::ALL.with(Features::LAND).with(Features::LAKES).with(Features::ICE).with(STARS);
    let ground = frame_of(&norway(0, size), Some(world), Some(&many), features);
    let [globe, star] = ground.packets() else { panic!("{} draws", ground.packets().len()) };
    assert_eq!(star.vertex_count as usize, 3 * MAX_STARS);
    let corners = world.corners.words().len() as u32;
    let tiles = |mut left: u64| {
        let mut frame = Frame::new();
        (frame.target, frame.land) = (ground.target, ground.land);
        let push = ground.tiles()[0].push;
        for layer in [Layer::Land, Layer::Lakes, Layer::Ice] {
            for _ in 0..128 {
                let count = left.min(u64::from(corners)) as u32;
                // (None has a single corner.)
                let count = if left - u64::from(count) == 1 { count - 1 } else { count };
                left -= u64::from(count);
                if count > 0 {
                    frame.push_tile_of(layer, TileDraw { first: 0, count, push }).unwrap();
                }
            }
        }
        assert_eq!(left, 0, "so many corners do not fit");
        frame.push(*globe).unwrap();
        (1..MAX_PACKETS).for_each(|_| frame.push(*star).unwrap());
        frame
    };
    // Three for the globe, three each to cover land and ice, three more for no line (which a frame in motion has where
    // none is in sight), and as many as names could have.
    let others = 3 + 9 + 6 * 65 * MAX_NAMES as u64 + (MAX_PACKETS as u64 - 1) * u64::from(star.vertex_count);
    let most = (u64::from(u32::MAX) - others) / 3;
    refused(&mut eng, &tiles(most + 1), "more vertices than can be counted");
    // One corner less is let through. (The driver never hears of it: it would draw for hours.)
    let _answer = answer(&[Answer { command: "vkBeginCommandBuffer", after: 0, times: 1, result: FAILURE, done: false }]);
    let error = eng.render(&tiles(most)).err();
    assert_eq!(error, Some(GpuError::Vk { call: "vkBeginCommandBuffer", result: FAILURE }));
}

/// Every call that stars consist of fails once: when they come, when others take their place, and in the first
/// picture with them. With land there and without.
#[test]
fn e2e_stars_that_fail_anywhere_leave_nothing_behind() {
    let _gpu = gpu_lock();
    let (size, stars, others) = ((160, 120), few_stars(), others());
    let view = norway(0, size);
    for world in [None, Some(World::coarse())] {
        let land = if world.is_some() { Features::LAND } else { Features::NONE };
        let [frame, plain] = [land.with(STARS), land].map(|features| frame_of(&view, world, Some(stars), features));
        let fresh = |stars| {
            let mut eng = engine(size.0, size.1, SDR);
            eng.set_land(world.map(|world| &world.corners)).unwrap();
            eng.set_stars(stars).unwrap();
            eng
        };
        let mut eng = fresh(Some(stars));
        eng.render(&frame).unwrap();
        let right = eng.pixels().to_vec();
        drop(eng);
        let bare = live(&fresh(None));
        let draws = |eng: &mut Engine, line: &str| {
            eng.render(&frame).unwrap_or_else(|e| panic!("{e} after {line}"));
            assert!(eng.pixels() == &right[..], "another picture after {line}");
        };

        for (what, before) in [("stars", None), ("other stars", Some(&others))] {
            let failed = fail_each_call(what, |journal, failing| {
                let mut eng = fresh(before);
                let begin = journal.take();
                let set = eng.set_stars(Some(stars));
                let calls = [begin, journal.take()];
                let Some(line) = failing else {
                    set.expect("stars");
                    draws(&mut eng, "nothing");
                    return calls;
                };
                let expected = match command(line) {
                    "vkGetDeviceProcAddr" => {
                        format!("MissingCommand({})", line.split(", ").nth(1).unwrap().trim_end_matches(')'))
                    }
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
                eng.render(&plain).unwrap_or_else(|e| panic!("{e} without stars, after {line}"));
                eng.set_stars(Some(stars)).unwrap_or_else(|e| panic!("{e} after {line}"));
                draws(&mut eng, line);
                calls
            });
            assert!(failed >= 8, "only {failed} calls were made to fail");
        }

        let failed = fail_each_call("the first picture with stars", |journal, failing| {
            let mut eng = fresh(Some(stars));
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
            for stars in [None, Some(&others)] {
                assert_eq!(eng.set_stars(stars), Err(GpuError::Failed), "{line}");
            }
            calls
        });
        assert!(failed >= 6, "only {failed} calls were made to fail");
    }
}

/// With land there the globe's program finds the stars beside it. What becomes of the land, whatever call of its
/// fails, is no harm to stars: they are in the next picture that there is.
#[test]
fn e2e_stars_come_through_a_land_that_fails_anywhere() {
    fails_anywhere(Simple::with_stars());
}

#[test]
fn e2e_stars_come_through_a_window_that_fails_anywhere() {
    fails_in_a_window(Simple::with_stars());
}

#[test]
fn e2e_stars_move_to_a_surface_of_another_format() {
    moves_to_another_format(Simple::with_stars());
}

/// Land comes and goes, stars do, and the picture gets another size, in any order: every picture is the one that
/// an engine draws that has never had anything else. And when the land is gone, there is no more than in such an
/// engine: what the program found the land and the stars with is gone, too.
#[test]
fn e2e_stars_and_land_come_and_go_in_any_order() {
    let _gpu = gpu_lock();
    let lands = [None, Some(World::coarse()), Some(Simple::with_lines().world)];
    let others = others();
    let stars = [None, Some(few_stars()), Some(&others)];
    let sizes = [(160, 120), (200, 90)];
    let give = |eng: &mut Engine, part: usize, to: usize| match part {
        0 => eng.set_land(lands[to].map(|world| &world.corners)).unwrap(),
        1 => eng.set_stars(stars[to]).unwrap(),
        _ => eng.resize(sizes[to].0, sizes[to].1).unwrap(),
    };
    let picture = |eng: &mut Engine, [land, star, size]: [usize; 3]| {
        let frame = frame_of(&norway(0, sizes[size]), lands[land], stars[star], LINES.with(STARS));
        assert_eq!(frame.packets().len(), 1 + usize::from(star > 0));
        eng.render(&frame).unwrap();
        eng.pixels().to_vec()
    };
    let mut right = BTreeMap::new();
    let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
    picture(&mut eng, [0; 3]);
    let (settled, mut now, mut rng) = (live(&eng), [0; 3], Rng(0x7374));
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
            // (The program without stars stays when they come, and the one with them goes with them.)
            let (is, was) = (live(&eng), expected.1);
            let stays = is.live_objects - was.live_objects;
            assert!(now[0] > 0 || (is.live_allocations, is.live_bytes) == (was.live_allocations, was.live_bytes), "step {step}: {now:?}");
            assert!(now[0] > 0 || stays <= u32::from(now[1] > 0), "step {step}: {stays} objects more than needed for {now:?}");
        }
    }
    assert_eq!(right.len(), 18, "not all of them have been there");
    (0..3).for_each(|part| give(&mut eng, part, 0));
    assert_eq!(live(&eng), settled, "something is left of what came and went");
}

/// While the GPU is busy for too long stars stay, and so does everything that a frame in flight draws with.
#[test]
fn e2e_stars_stay_until_the_gpu_is_done_with_them() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_stars(Some(few_stars())).unwrap();
    let frame = frame_of(&norway(0, size), None, Some(few_stars()), STARS);
    eng.render(&frame).unwrap();
    let (right, settled) = (eng.pixels().to_vec(), eng.gpu_stats());
    {
        // The frame is handed over, and nobody hears that it is done.
        let _answers = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 3, result: VK_TIMEOUT, done: false }]);
        eng.set_frame_timeout(Duration::from_millis(5));
        assert_eq!(eng.render(&frame).err(), Some(GpuError::Timeout));
        let sent = calls(|| {
            assert_eq!(eng.set_stars(None), Err(GpuError::Timeout));
            assert_eq!(eng.set_stars(Some(&others())), Err(GpuError::Timeout));
        });
        assert_eq!(sent, [("vkWaitForFences", 2)], "asking is all that may happen");
    }
    eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    assert_eq!(eng.gpu_stats(), settled);
    eng.render(&frame).expect("the stars that were there");
    assert!(eng.pixels() == &right[..], "another picture");
}

/// In a window one picture is drawn while the one before is on its way, and stars are in both. They go when both
/// are done, whichever came last, also if others take their place. (Every test here is under the rules of order
/// that Vulkan has: they say so if a picture on its way has lost what it is drawn with.)
#[test]
fn e2e_stars_go_when_no_picture_on_its_way_needs_them() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let (size, others) = ((160, 120), others());
    let mut eng = surface_engine(size.0, size.1, SDR);
    let [plain, frame, other] = [(None, Features::NONE), (Some(few_stars()), STARS), (Some(&others), STARS)]
        .map(|(stars, features)| frame_of(&norway(0, size), None, stars, features));
    let mut without = None;
    // An odd and an even number of pictures, so that each of the two is once the last one.
    for pictures in [FRAMES_IN_FLIGHT as u32 + 1, FRAMES_IN_FLIGHT as u32 + 2] {
        for (next, picture) in [(Some(&others), &other), (None, &plain)] {
            eng.set_stars(Some(few_stars())).unwrap();
            for _ in 0..pictures {
                assert_eq!(eng.render(&frame).unwrap().presents, 1);
            }
            let sent = calls(|| eng.set_stars(next).unwrap());
            let waits = sent.iter().find(|(name, _)| *name == "vkWaitForFences").map_or(0, |(_, times)| *times);
            assert_eq!(waits as usize, FRAMES_IN_FLIGHT, "{sent:?}");
            assert_eq!(eng.render(picture).unwrap().presents, 1);
            eng.set_stars(None).unwrap();
            // (The first time the program without them is made.)
            assert_eq!(eng.render(&plain).unwrap().presents, 1);
            assert_eq!(live(&eng), *without.get_or_insert(live(&eng)), "something of them is left after {pictures} pictures");
        }
    }
}

/// More programs than the engine keeps, all of them with stars: one that had to make room still waits for its picture
/// when the stars go. It goes with the others.
#[test]
fn e2e_stars_go_with_all_of_their_programs() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let size = (160, 120);
    let mut eng = surface_engine(size.0, size.1, SDR);
    let good = frame_of(&norway(0, size), None, Some(few_stars()), STARS);
    eng.set_stars(Some(few_stars())).unwrap();
    for steps in 1..=MAX_PIPELINES as u32 + 1 {
        let mut frame = Frame::new();
        frame.target = good.target;
        for packet in good.packets() {
            let mut packet = *packet;
            packet.key.spec[2] = steps;
            frame.push(packet).unwrap();
        }
        assert_eq!(eng.render(&frame).unwrap().pipelines_created, 1, "{steps}");
    }
    assert_eq!(eng.retired_pipelines(), 1, "one waits for a picture on its way");
    eng.set_stars(None).unwrap();
    assert_eq!((eng.retired_pipelines(), eng.pipeline_count()), (0, 0));
}

/// How long stars may take to go counts from when they are told to, for all pictures on their way together, and not
/// from when the last picture was drawn.
#[test]
fn e2e_the_wait_for_stars_to_go_begins_when_they_are_told_to() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let size = (160, 120);
    let mut eng = surface_engine(size.0, size.1, SDR);
    eng.set_stars(Some(few_stars())).unwrap();
    let limit = Duration::from_secs(20);
    eng.set_frame_timeout(limit);
    let frame = frame_of(&norway(0, size), None, Some(few_stars()), STARS);
    for _ in 0..FRAMES_IN_FLIGHT + 1 {
        assert_eq!(eng.render(&frame).unwrap().presents, 1);
    }
    std::thread::sleep(Duration::from_millis(300));
    let journal = journal::record();
    let told = Instant::now();
    eng.set_stars(None).unwrap();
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

/// Stars are drawn where the sky is, by the globe's own program, which finds them in its second set. All else is
/// as it is without them.
#[test]
fn e2e_a_frame_with_stars_is_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_stars(Some(few_stars())).unwrap();
    let cmd = "VkCommandBuffer#1";
    for (what, world, features) in passes() {
        eng.set_land(world.map(|world| &world.corners)).unwrap();
        let view = norway(0, size);
        let frames = [features, features.with(STARS)].map(|features| frame_of(&view, world, Some(few_stars()), features));
        // (The first time their programs are made.)
        for frame in &frames {
            eng.render(frame).unwrap();
        }
        // As many pictures lie between the two as there are command buffers, so that both are in the same one.
        let journal = journal::record();
        let plain = told_to(&journal, &mut eng, &frames[0]);
        (1..FRAMES_IN_FLIGHT).for_each(|_| drop(told_to(&journal, &mut eng, &frames[0])));
        let with = told_to(&journal, &mut eng, &frames[1]);
        drop(journal);
        // The last program that is bound is the globe's.
        let at = |lines: &[String]| lines.iter().rposition(|line| command(line) == "vkCmdBindPipeline").expect("a program");
        let (before, begin) = (at(&plain), at(&with));
        // Of all that is drawn on a pixel the brightest remains, so the picture begins with the least that a half
        // float holds, and not with the frame's colour. (Nobody ever sees either: the globe covers all of it.)
        let least = |line: &String| line.replacen("pClearValues: [[0, 0, 0, 1]", "pClearValues: [[-65504, -65504, -65504, -65504]", 1);
        let begins: Vec<String> = plain[..before].iter().map(least).collect();
        assert_ne!(begins, plain[..before], "{what}");
        assert_eq!(with[..begin], begins, "{what}: before the globe");
        assert_eq!(with[begin + 6..], plain[before + 3..], "{what}: behind it");
        let (ours, bare) = (&with[begin..begin + 6], &plain[before..before + 3]);
        let number = |line: &str, kind: &str| {
            let behind = line.split_once(&format!("{kind}#")).unwrap_or_else(|| panic!("no {kind} in {line}")).1;
            behind.chars().take_while(char::is_ascii_digit).collect::<String>()
        };
        let [program, layout, set] =
            [(0, "VkPipeline"), (1, "VkPipelineLayout"), (1, "VkDescriptorSet")].map(|(line, kind)| number(&ours[line], kind));
        for (mine, kind) in [(&program, "VkPipeline"), (&layout, "VkPipelineLayout"), (&set, "VkDescriptorSet")] {
            let mut others = plain.iter().filter(|line| line.contains(&format!("{kind}#"))).map(|line| number(line, kind));
            assert!(others.all(|other| other != *mine), "{what}: a {kind} that others have");
        }
        let bind = |program: &str| format!("vkCmdBindPipeline({cmd}, {VK_PIPELINE_BIND_POINT_GRAPHICS}, VkPipeline#{program})");
        let push = |layout: &str, bytes: u32| format!("vkCmdPushConstants({cmd}, VkPipelineLayout#{layout}, {BOTH}, 0, {bytes}, data)");
        let find = format!(
            "vkCmdBindDescriptorSets({cmd}, {VK_PIPELINE_BIND_POINT_GRAPHICS}, VkPipelineLayout#{layout}, 1, 1, \
             [VkDescriptorSet#{set}], 0, null)"
        );
        let globe = format!("vkCmdDraw({cmd}, 3, 1, 0, 0)");
        let stars = format!("vkCmdDraw({cmd}, {}, 1, 3, 0)", 3 * few_stars().count());
        let expected = [bind(&program), find, push(&layout, 128), globe.clone(), push(&layout, 128), stars];
        assert_eq!(ours, expected, "{what}");
        let without = [bind(&number(&bare[0], "VkPipeline")), push(&number(&bare[1], "VkPipelineLayout"), 80), globe];
        assert_eq!(bare, without, "{what}");
    }
}

/// What stars are drawn with, call by call.
#[test]
fn e2e_stars_are_made_of_these_objects() {
    let _gpu = gpu_lock();
    let world = Simple::with_lines().world;
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&world.corners)).unwrap();
    let journal = journal::record();
    eng.set_stars(Some(few_stars())).unwrap();
    const NUMBERS: u32 = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER;
    let made = journal.take();
    let layout = |sets: &str, count: u32| {
        format!(
            "vkCreatePipelineLayout(VkDevice#1, VkPipelineLayoutCreateInfo {{ flags: 0, setLayoutCount: {count}, pSetLayouts: \
             [{sets}], pushConstantRangeCount: 1, pPushConstantRanges: [VkPushConstantRange {{ stageFlags: {BOTH}, \
             offset: 0, size: 128 }}] }}, null, out)"
        )
    };
    // (The journal numbers what it meets: the first set layout is that of the stars, the second that of the land.)
    let [own, land] = ["VkDescriptorSetLayout#1", "VkDescriptorSetLayout#2"];
    for expected in [
        // They are numbers, and nothing else is there to be read.
        vec![format!(
            "vkCreateDescriptorSetLayout(VkDevice#1, VkDescriptorSetLayoutCreateInfo {{ flags: 0, bindingCount: 1, pBindings: \
             [VkDescriptorSetLayoutBinding {{ binding: 0, descriptorType: {NUMBERS}, descriptorCount: 1, stageFlags: {BOTH}, \
             pImmutableSamplers: null }}] }}, null, out)"
        )],
        vec![format!(
            "vkCreateDescriptorPool(VkDevice#1, VkDescriptorPoolCreateInfo {{ flags: 0, maxSets: 1, poolSizeCount: 1, \
             pPoolSizes: [VkDescriptorPoolSize {{ type: {NUMBERS}, descriptorCount: 1 }}] }}, null, out)"
        )],
        // In the program's second set. In its first is the land, or, without one, what it does not ask for.
        vec![layout(own, 1), layout(&format!("{own}, {own}"), 2), layout(&format!("{land}, {own}"), 2)],
        vec![format!(
            "vkCreateBuffer(VkDevice#1, VkBufferCreateInfo {{ flags: 0, size: {}, usage: {VK_BUFFER_USAGE_STORAGE_BUFFER_BIT}, \
             sharingMode: {VK_SHARING_MODE_EXCLUSIVE}, queueFamilyIndexCount: 0, pQueueFamilyIndices: null }}, null, out)",
            16 * few_stars().count()
        )],
        vec![format!(
            "vkUpdateDescriptorSets(VkDevice#1, 1, [VkWriteDescriptorSet {{ dstSet: VkDescriptorSet#1, dstBinding: 0, \
             dstArrayElement: 0, descriptorCount: 1, descriptorType: {NUMBERS}, pImageInfo: null, pBufferInfo: \
             [VkDescriptorBufferInfo {{ buffer: VkBuffer#1, offset: 0, range: {VK_WHOLE_SIZE} }}], pTexelBufferView: null }}], 0, null)"
        )],
    ] {
        let name = command(&expected[0]);
        let found: Vec<&String> = made.iter().filter(|line| command(line) == name).collect();
        assert_eq!(found, expected.iter().collect::<Vec<_>>());
    }
}
