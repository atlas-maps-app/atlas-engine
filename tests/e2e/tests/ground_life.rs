//! The ground with a surface comes and goes with all that it needs (docs/parts/ground.md): it comes through whatever happens to an engine,
//! alone and beside everything else that an engine can have. (What it looks like is what `ground.rs` is about.)
#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, answer, change_surface_capabilities};
use atlas_engine::{DEFAULT_FRAME_TIMEOUT, Engine, GpuError, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_gate::Heights;
use atlas_geo::Place;
use atlas_ground::{Ground, Maker, Surface};
use atlas_math::DQuat;
use atlas_vk::{VK_TIMEOUT, VkExtent2D};
use e2e::failing::{FAILURE, command, fail_each_call};
use e2e::ground::{rough_degree, whole_globe};
use e2e::land::from;
use e2e::life::{SDR, calls, few_hills, few_names, few_stars, live, shown_as};
use e2e::street::{Built, build, village};
use e2e::{Rng, engine, gpu_lock, surface_engine};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

type One = (Ground, Surface);

const GROUND: Features = Features::ALL.with(Features::GROUND);
/// On the coast of Norway.
const HERE: (f64, f64) = (60.4, 5.3);

/// Two grounds: what ships, and the same with a rough degree in Norway.
fn grounds() -> &'static [One; 2] {
    static BOTH: OnceLock<[One; 2]> = OnceLock::new();
    BOTH.get_or_init(|| {
        let (ship, part) = (whole_globe(), rough_degree([7.0, 61.5]));
        [&[(&ship, 3..4)][..], &[(&ship, 3..4), (&part, 4..6)]].map(|files| {
            let mut maker = Maker::new(3);
            for (file, levels) in files {
                let heights = Heights::new(file, file.len() as u64, 1 << 20).expect("a file with nothing wrong in it");
                let mut way = heights.way(file);
                for tile in levels.clone().flat_map(|level| heights.tiles(level)) {
                    maker.add(tile, way.to(tile).expect("a tile with nothing wrong in it"));
                }
            }
            maker.finish().expect("some ground")
        })
    })
}

fn houses() -> &'static Built {
    static THERE: OnceLock<Built> = OnceLock::new();
    THERE.get_or_init(|| build(&village(Place::from_degrees(HERE.0, HERE.1).unwrap(), 3)))
}

/// From the sea towards the mountains.
fn view(size: (u32, u32)) -> View {
    from(HERE.0, HERE.1, 6000.0, [60.0, -8.0, 60.0], (size.0.max(1), size.1.max(1)))
}

fn frame_of(eng: &Engine, size: (u32, u32), ground: Option<&One>, features: Features, output: OutputMode) -> Frame {
    let mut frame = Frame::new();
    let scene = Scene {
        ground: ground.map(|one| &one.0),
        names: features.contains(Features::NAMES).then_some(&few_names().chosen),
        stars: features.contains(Features::STARS).then_some((few_stars(), DQuat::IDENTITY)),
        relief: if features.contains(Features::RELIEF) { eng.relief() } else { 0 },
        houses: features.contains(Features::BUILDINGS).then(|| &houses().houses),
        ..Scene::default()
    };
    build_frame_with(&mut frame, &view(size), &scene, &Settings { features, tier: 1, output }).expect("a frame");
    assert_eq!(frame.pieces().is_empty(), ground.is_none() || !features.contains(Features::GROUND));
    frame
}

/// Every call that a ground consists of fails once: when it comes, when another one takes its place, when the picture gets another
/// size, when what is behind it is to be counted, in the first picture with it, and when it goes. Nothing is left behind, the engine goes
/// on without, and the next try works. With names, stars and relief there and without, whose programs find it beside them.
#[test]
fn e2e_a_ground_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let (size, [one, two]) = ((97, 63), grounds());
    let is_a_wait = |line: &str| ["vkDeviceWaitIdle", "vkWaitForFences"].contains(&command(line));
    for others in [false, true] {
        let more = if others { Features::NAMES.with(Features::STARS).with(Features::RELIEF) } else { Features::NONE };
        let [with, without] = [GROUND, Features::ALL].map(|features| features.with(more));
        let fresh = |size: (u32, u32), ground: Option<&One>| {
            let mut eng = engine(size.0, size.1, SDR);
            if others {
                eng.set_names(Some(&few_names().words)).unwrap();
                eng.set_stars(Some(few_stars())).unwrap();
                few_hills().given_to(&mut eng);
            }
            eng.set_ground(ground.map(|ground| &ground.1)).unwrap();
            eng
        };
        let picture = |eng: &Engine, ground: Option<&One>| frame_of(eng, size, ground, if ground.is_some() { with } else { without }, SDR);
        let right = [None, Some(one), Some(two)].map(|ground| {
            let mut eng = fresh(size, ground);
            eng.render(&picture(&eng, ground)).unwrap();
            eng.pixels().to_vec()
        });
        assert!(right[0] != right[1] && right[1] != right[2] && right[0] != right[2]);
        let draws = |eng: &mut Engine, ground: usize, line: Option<&str>| {
            let frame = picture(eng, [None, Some(one), Some(two)][ground]);
            eng.render(&frame).unwrap_or_else(|e| panic!("{e} after {line:?}"));
            assert!(eng.pixels() == &right[ground][..], "another picture after {line:?}");
        };

        let failed = fail_each_call("a ground", |journal, failing| {
            let mut eng = fresh(size, None);
            draws(&mut eng, 0, None);
            let (before, bare) = (journal.take(), live(&eng));
            let set = eng.set_ground(Some(&one.1));
            let calls = [before, journal.take()];
            let Some(line) = failing else {
                set.expect("a ground");
                draws(&mut eng, 1, None);
                return calls;
            };
            let expected = match command(line) {
                "vkGetDeviceProcAddr" => format!("MissingCommand({})", line.split(", ").nth(1).unwrap().trim_end_matches(')')),
                name => format!("Vk {{ call: {name:?}, result: {FAILURE} }}"),
            };
            assert_eq!(format!("{:?}", set.unwrap_err()), expected, "{line}");
            assert_eq!(live(&eng), bare, "{line}: what was made before it is still there");
            assert_eq!(eng.render(&picture(&eng, Some(one))).err(), Some(GpuError::FrameMismatch), "{line}: there is no ground");
            draws(&mut eng, 0, failing);
            eng.set_ground(Some(&one.1)).unwrap_or_else(|e| panic!("{e} after {line}"));
            draws(&mut eng, 1, failing);
            calls
        });
        assert!(failed >= 20, "only {failed} calls were made to fail");

        let failed = fail_each_call("another ground", |journal, failing| {
            let mut eng = fresh(size, None);
            draws(&mut eng, 0, None);
            let bare = live(&eng);
            eng.set_ground(Some(&one.1)).unwrap();
            draws(&mut eng, 1, None);
            let before = journal.take();
            let set = eng.set_ground(Some(&two.1));
            let calls = [before, journal.take()];
            if let Some(line) = failing {
                assert!(set.is_err(), "went on without {line}");
                // A wait that failed proves nothing about frames in flight: that is the end.
                if is_a_wait(line) {
                    return calls;
                }
                assert_eq!(live(&eng), bare, "{line}: neither of the two is there");
                for ground in [one, two] {
                    assert_eq!(eng.render(&picture(&eng, Some(ground))).err(), Some(GpuError::FrameMismatch), "{line}");
                }
                eng.set_ground(Some(&two.1)).unwrap_or_else(|e| panic!("{e} after {line}"));
            }
            assert_eq!(eng.render(&picture(&eng, Some(one))).err(), Some(GpuError::FrameMismatch), "a picture of what is gone");
            draws(&mut eng, 2, failing);
            calls
        });
        assert!(failed >= 20, "only {failed} calls were made to fail");

        let failed = fail_each_call("a ground in another size", |journal, failing| {
            let mut eng = fresh((48, 80), Some(one));
            eng.render(&frame_of(&eng, (48, 80), Some(one), with, SDR)).unwrap();
            let before = journal.take();
            let resized = eng.resize(size.0, size.1);
            let calls = [before, journal.take()];
            if let Some(line) = failing {
                assert!(resized.is_err(), "went on without {line}");
                // (An error that came before all else leaves the size there was.)
                if eng.size() == size {
                    let error = eng.render(&picture(&eng, Some(one))).err();
                    assert!(matches!(error, Some(GpuError::NoTarget | GpuError::Failed)), "{line}: {error:?}");
                }
                eng.resize(size.0, size.1).unwrap_or_else(|e| panic!("{e} after {line}"));
            }
            draws(&mut eng, 1, failing);
            calls
        });
        assert!(failed >= 10, "only {failed} calls were made to fail");

        let failed = fail_each_call("counting behind a ground", |journal, failing| {
            let mut eng = fresh(size, Some(one));
            draws(&mut eng, 1, None);
            let before = journal.take();
            let counts = eng.count_behind_ground(true);
            let calls = [before, journal.take()];
            if let Some(line) = failing {
                assert!(counts.is_err(), "went on without {line}");
                if is_a_wait(line) {
                    return calls;
                }
                // Either all is as it was, or there is no ground, and another one can come.
                if eng.render(&picture(&eng, Some(one))).is_err() {
                    draws(&mut eng, 0, failing);
                    eng.set_ground(Some(&one.1)).unwrap_or_else(|e| panic!("{e} after {line}"));
                }
                eng.count_behind_ground(true).unwrap_or_else(|e| panic!("{e} after {line}"));
            }
            draws(&mut eng, 1, failing);
            calls
        });
        assert!(failed >= 10, "only {failed} calls were made to fail");

        let failed = fail_each_call("the first picture with a ground", |journal, failing| {
            let mut eng = fresh(size, Some(one));
            draws(&mut eng, 0, None);
            let frame = picture(&eng, Some(one));
            let before = journal.take();
            let drawn = eng.render(&frame);
            let calls = [before, journal.take()];
            match failing {
                None => assert!(drawn.is_ok() && eng.pixels() == &right[1][..], "another picture"),
                Some(line) => {
                    assert!(drawn.is_err(), "went on without {line}");
                    // It is the end if a program cannot be made, as it is with those of all other parts.
                    let next = eng.render(&picture(&eng, None)).err();
                    assert!(matches!(next, None | Some(GpuError::Failed)), "{line}: {next:?}");
                }
            }
            calls
        });
        assert!(failed >= 4, "only {failed} calls were made to fail");

        let failed = fail_each_call("a ground that goes", |journal, failing| {
            let mut eng = fresh(size, None);
            draws(&mut eng, 0, None);
            let bare = live(&eng);
            eng.set_ground(Some(&one.1)).unwrap();
            draws(&mut eng, 1, None);
            let before = journal.take();
            let gone = eng.set_ground(None);
            let calls = [before, journal.take()];
            match failing {
                Some(line) => assert!(gone.is_err(), "went on without {line}"),
                None => {
                    gone.unwrap();
                    assert_eq!(live(&eng), bare, "something of it is left");
                    draws(&mut eng, 0, None);
                }
            }
            calls
        });
        assert!(failed >= 1, "only {failed} calls were made to fail");
    }
}

/// The same for a window that gets another size, call by call, and then for one that has none for a while.
#[test]
fn e2e_a_ground_comes_through_a_window_that_fails_anywhere() {
    let _gpu = gpu_lock();
    static WIDTH: AtomicU32 = AtomicU32::new(161);
    let _changed = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: WIDTH.load(Ordering::Relaxed), height: 99 });
    let one = &grounds()[1];
    let picture = |width: u32| move |eng: &Engine| frame_of(eng, (width, 99), Some(one), GROUND, SDR);
    let right = [161, 240].map(|width| {
        let mut eng = engine(width, 99, SDR);
        eng.set_ground(Some(&one.1)).unwrap();
        eng.render(&picture(width)(&eng)).unwrap();
        e2e::decode_rgb8(eng.pixel_layout(), eng.pixels())
    });
    let without = Cell::new(0);
    let failed = fail_each_call("a ground in a window of another size", |journal, failing| {
        WIDTH.store(161, Ordering::Relaxed);
        let mut eng = surface_engine(161, 99, SDR);
        eng.set_ground(Some(&one.1)).unwrap();
        assert!(shown_as(&mut eng, picture(161)) == right[0], "another picture in a window");
        let before = journal.take();
        // Built for the size before, so that it makes a new swapchain and draws nothing.
        WIDTH.store(240, Ordering::Relaxed);
        let stale = picture(161)(&eng);
        let rebuilt = eng.resize(240, 99).and_then(|()| eng.render(&stale));
        let calls = [before, journal.take()];
        let Some(line) = failing else {
            rebuilt.expect("another size");
            assert!(shown_as(&mut eng, picture(240)) == right[1], "another picture in another size");
            // A ground that comes while the window has no size is there when it has one again.
            eng.resize(0, 0).unwrap();
            for ground in [None, Some(&one.1)] {
                eng.set_ground(ground).unwrap();
            }
            eng.resize(240, 99).unwrap();
            let _ = eng.render(&picture(240)(&eng));
            assert!(shown_as(&mut eng, picture(240)) == right[1], "another picture after a window without a size");
            return calls;
        };
        // What fails of the window itself is the end, as it is without a ground.
        if rebuilt.is_err() {
            return calls;
        }
        // Without memory for its images there is no picture with the ground, but there are all others, until the window has another size.
        for _ in 0..2 {
            assert_eq!(eng.render(&picture(240)(&eng)).err(), Some(GpuError::NoTarget), "{line}");
            let plain = frame_of(&eng, (240, 99), None, Features::ALL, SDR);
            assert_eq!(eng.render(&plain).map(|stats| stats.presents), Ok(1), "without a ground, after {line}");
        }
        WIDTH.store(161, Ordering::Relaxed);
        eng.resize(161, 99).unwrap();
        assert!(shown_as(&mut eng, picture(161)) == right[0], "{line}: another picture in the next size");
        without.set(without.get() + 1);
        calls
    });
    assert!(failed >= 25 && without.get() >= 8, "only {failed} calls were made to fail, and {} of the ground", without.get());
}

/// Grounds, names, stars, relief, buildings and sizes come and go, and what is behind a ground is counted or not: every picture is
/// that of an engine which never had anything else, a frame for a ground that is gone is refused whatever came in its place, and
/// nothing is left in the end.
#[test]
fn e2e_a_ground_and_all_else_come_and_go_in_any_order() {
    let _gpu = gpu_lock();
    const SIZES: [(u32, u32); 4] = [(161, 99), (200, 90), (33, 121), (7, 5)];
    // How many there are of each: grounds, names, stars, relief, buildings, sizes, whether anybody asks for the ground, whether it counts.
    const KINDS: [usize; 8] = [3, 2, 2, 2, 2, 4, 2, 2];
    const COUNTED: usize = 7;
    type Now = [usize; 8];
    let ground = |now: &Now| [None, Some(&grounds()[0]), Some(&grounds()[1])][now[0]];
    let features = |now: &Now| {
        let parts = [(1, Features::NAMES), (2, Features::STARS), (3, Features::RELIEF), (4, Features::BUILDINGS)];
        let here = parts.into_iter().filter(|(part, _)| now[*part] == 1).fold(Features::ALL, |all, (_, more)| all.with(more));
        if now[0] > 0 && now[6] == 1 { here.with(Features::GROUND) } else { here }
    };
    let give = |eng: &mut Engine, part: usize, now: &Now| match part {
        0 => eng.set_ground(ground(now).map(|one| &one.1)).unwrap(),
        1 => eng.set_names((now[1] == 1).then_some(&few_names().words)).unwrap(),
        2 => eng.set_stars((now[2] == 1).then_some(few_stars())).unwrap(),
        3 if now[3] == 1 => few_hills().given_to(eng),
        3 => eng.set_relief(None).unwrap(),
        4 => {
            eng.set_depth(now[4] == 1).unwrap();
            eng.set_houses((now[4] == 1).then_some(&houses().meshes)).unwrap();
        }
        5 => eng.resize(SIZES[now[5]].0, SIZES[now[5]].1).unwrap(),
        COUNTED => eng.count_behind_ground(now[COUNTED] == 1).unwrap(),
        _ => {}
    };
    let frame = |eng: &Engine, now: &Now| frame_of(eng, SIZES[now[5]], ground(now), features(now), SDR);
    let picture = |eng: &mut Engine, now: &Now| {
        eng.render(&frame(eng, now)).unwrap_or_else(|e| panic!("{e}: {now:?}"));
        eng.pixels().to_vec()
    };
    let (mut eng, mut now, mut rng) = (engine(SIZES[0].0, SIZES[0].1, SDR), [0; 8], Rng(0x7265));
    picture(&mut eng, &now);
    let settled = live(&eng);
    let (mut right, mut gone, mut counted) = (BTreeMap::new(), Vec::<(usize, Frame)>::new(), 0);
    for step in 0..200 {
        let part = (rng.next_u64() % 8) as usize;
        now[part] = (now[part] + 1 + usize::from(part == 0 && rng.unit() < 0.5)) % KINDS[part];
        give(&mut eng, part, &now);
        if part == 0 {
            now[COUNTED] = 0; // (A ground starts without.)
        }
        for (of, frame) in gone.iter().filter(|(of, _)| *of != now[0]) {
            assert_eq!(eng.render(frame).err(), Some(GpuError::FrameMismatch), "{now:?}: a picture of ground {of}");
        }
        // (Now and then two things change between two pictures.)
        if step % 5 == 0 {
            continue;
        }
        // A count changes no picture.
        let plain = Now::from([now[0], now[1], now[2], now[3], now[4], now[5], now[6], 0]);
        let expected = right.entry(plain).or_insert_with(|| {
            let mut fresh = engine(SIZES[now[5]].0, SIZES[now[5]].1, SDR);
            (0..5).filter(|part| now[*part] > 0).for_each(|part| give(&mut fresh, part, &now));
            picture(&mut fresh, &now)
        });
        assert!(picture(&mut eng, &now) == *expected, "{now:?}: another picture at step {step}");
        let shows = features(&now).contains(Features::GROUND);
        counted += u32::from(shows && now[COUNTED] == 1);
        if shows && gone.len() < 6 {
            gone.push((now[0], frame(&eng, &now)));
        }
    }
    println!("{} different pictures, {counted} steps with a count", right.len());
    assert!(right.len() > 60 && counted > 5 && gone.len() == 6, "{} pictures, {counted}, {}", right.len(), gone.len());
    (0..6).for_each(|part| give(&mut eng, part, &[0; 8]));
    picture(&mut eng, &[0; 8]);
    assert_eq!(live(&eng), settled, "something is left of what came and went");
}

/// While the GPU is busy for too long the ground stays, and so does everything that a frame in flight draws with.
#[test]
fn e2e_a_ground_stays_until_the_gpu_is_done_with_it() {
    let _gpu = gpu_lock();
    let (size, [one, two]) = ((160, 120), grounds());
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_ground(Some(&one.1)).unwrap();
    let frame = frame_of(&eng, size, Some(one), GROUND, SDR);
    eng.render(&frame).unwrap();
    let (right, settled) = (eng.pixels().to_vec(), eng.gpu_stats());
    {
        // The frame is handed over, and nobody hears that it is done.
        let _answers = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 4, result: VK_TIMEOUT, done: false }]);
        eng.set_frame_timeout(Duration::from_millis(5));
        assert_eq!(eng.render(&frame).err(), Some(GpuError::Timeout));
        let sent = calls(|| {
            assert_eq!(eng.set_ground(None), Err(GpuError::Timeout));
            assert_eq!(eng.set_ground(Some(&two.1)), Err(GpuError::Timeout));
            assert_eq!(eng.count_behind_ground(true), Err(GpuError::Timeout));
        });
        let asked = [("vkGetPhysicalDeviceFormatProperties", 1), ("vkWaitForFences", 3)];
        assert_eq!(sent, asked, "asking is all that may happen");
    }
    eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    assert_eq!(eng.gpu_stats(), settled);
    eng.render(&frame).expect("the ground that was there");
    assert!(eng.pixels() == &right[..], "another picture");
}

/// However small a picture is, and whatever kind of pixels it has.
#[test]
fn e2e_a_ground_is_in_pictures_of_every_kind() {
    let _gpu = gpu_lock();
    let one = &grounds()[1];
    for output in [SDR, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq, OutputMode::LinearHdr] {
        for size in [(1, 1), (2, 1), (1, 2), (3, 3), (17, 1), (64, 65)] {
            let mut eng = engine(size.0, size.1, output);
            let pictures = [None, Some(one)].map(|ground| {
                eng.set_ground(ground.map(|ground| &ground.1)).unwrap();
                let frame = frame_of(&eng, size, ground, if ground.is_some() { GROUND } else { Features::ALL }, output);
                eng.render(&frame).unwrap_or_else(|e| panic!("{e}: {output:?} {size:?}"));
                eng.pixels().to_vec()
            });
            assert!(size != (64, 65) || pictures[0] != pictures[1], "{output:?}: no ground in the picture");
        }
    }
}
