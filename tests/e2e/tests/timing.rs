//! GPU time per frame, from the GPU's own timestamps: absent until asked for,
//! the right frame's, and the size of the work.

#![forbid(unsafe_code)]

use std::time::Instant;

use atlas_engine::vulkan_trace::answers::{Answer, Report, answer, change_reports};
use atlas_engine::{Engine, FRAMES_IN_FLIGHT, vulkan_trace};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_math::DVec3;
use atlas_vk::VK_SUCCESS;
use e2e::{engine, globe_frame, gpu_lock, orbit_view, surface_engine};

const SDR: OutputMode = OutputMode::SdrSrgb;

fn view(w: u32, h: u32) -> View {
    orbit_view(20.0, 10.0, 1.7, 45.0, w, h, DVec3::new(0.7, 0.6, 0.3))
}

/// How often each timing command was issued while `f` ran.
fn timing_calls(f: impl FnOnce()) -> [u64; 5] {
    let before = vulkan_trace::counts();
    f();
    let after = vulkan_trace::since(&before);
    ["vkCreateQueryPool", "vkDestroyQueryPool", "vkCmdResetQueryPool", "vkCmdWriteTimestamp", "vkGetQueryPoolResults"]
        .map(|name| after.iter().find(|(n, _)| *n == name).map_or(0, |(_, c)| *c))
}

fn render(eng: &mut Engine, frame: &Frame) -> Option<u64> {
    let stats = eng.render(frame).expect("render");
    assert_eq!(stats.pipelines_created, 0, "a frame that compiles is not a measurement");
    stats.gpu_ns
}

#[test]
fn e2e_gpu_timing_is_absent_until_asked_for() {
    let _gpu = gpu_lock();
    let engines: [fn() -> Engine; 2] = [|| engine(96, 64, SDR), || surface_engine(320, 200, SDR)];
    for make in engines {
        let mut eng = make();
        let (w, h) = eng.size();
        let frame = globe_frame(&view(w, h), Features::ALL, 0, SDR);
        eng.render(&frame).unwrap();
        let objects = eng.gpu_stats().live_objects;

        let off = timing_calls(|| {
            for _ in 0..6 {
                assert_eq!(render(&mut eng, &frame), None);
            }
        });
        assert_eq!(off, [0; 5], "timing is off");

        let switched_on = timing_calls(|| assert_eq!(eng.set_gpu_timing(true), Ok(true)));
        assert_eq!(switched_on, [1, 0, 0, 0, 0]);
        assert_eq!(eng.gpu_stats().live_objects, objects + 1);
        for _ in 0..FRAMES_IN_FLIGHT {
            render(&mut eng, &frame);
        }
        let on = timing_calls(|| {
            for _ in 0..6 {
                assert!(render(&mut eng, &frame).is_some_and(|ns| ns > 0));
            }
        });
        assert_eq!(on, [0, 0, 6, 12, 6], "a steady timed frame: one reset, two timestamps, one read");
        // Asking twice changes nothing.
        assert_eq!(timing_calls(|| assert_eq!(eng.set_gpu_timing(true), Ok(true))), [0; 5]);

        let switched_off = timing_calls(|| {
            assert_eq!(eng.set_gpu_timing(false), Ok(false));
            for _ in 0..6 {
                assert_eq!(render(&mut eng, &frame), None);
            }
        });
        assert_eq!(switched_off, [0, 1, 0, 0, 0]);
        assert_eq!(eng.gpu_stats().live_objects, objects);
    }
}

/// There are phones whose GPU says that it has drawn a picture in no time at all, for every picture
/// or for some. It does not know then, and that is what a program should hear: with a number it would
/// think that there is time for much more.
#[test]
fn e2e_no_time_at_all_is_no_gpu_time() {
    let _gpu = gpu_lock();
    let frame = globe_frame(&view(96, 64), Features::ALL, 0, SDR);
    let timed = || {
        let mut eng = engine(96, 64, SDR);
        eng.render(&frame).unwrap(); // compiles
        assert_eq!(eng.set_gpu_timing(true), Ok(true));
        eng
    };
    // It says that all is well, and both of its clocks are at 0. What comes after that is judged by
    // the frame alone, and not by how far away a 0 is.
    let mut eng = timed();
    let zeros = answer(&[Answer { command: "vkGetQueryPoolResults", after: 1, times: 2, result: VK_SUCCESS, done: false }]);
    for known in [true, false, false, true, true] {
        let stats = eng.render(&frame).unwrap();
        assert_eq!(stats.gpu_ns.is_some(), known, "{:?}", stats.gpu_ns);
        assert!(stats.gpu_ns.is_none_or(|ns| 0 < ns && ns <= stats.gpu_wait_ns), "{stats:?}");
    }
    assert_eq!(zeros.given(), 2);
    drop(zeros);
    // Or a tick of its clock takes no time.
    let still = change_reports(|report| {
        if let Report::Device(device) = report {
            device.limits.timestampPeriod = 0.0;
        }
    });
    let mut eng = timed();
    drop(still);
    for _ in 0..4 {
        assert_eq!(render(&mut eng, &frame), None);
    }
}

// The tests below compare times, on a CPU driver, on a machine that may be busy
// with something else. That can make a frame slower but never faster, so a
// frame is judged by its fastest run, and frames are large, since on a busy
// machine anything shorter than a scheduler time slice (10 ms) measures the
// wait for a core.

/// The number is the time the frame takes: inside the time of the whole call,
/// most of the time that the caller waited, and larger for more work.
///
/// It was held to be inside the wait at first. That is not promised: the wait is
/// timed from when the frame has been handed over, and a driver with threads of
/// its own may be at work by then. So it was once in 32 runs on other machines:
/// 361,739,567 ns of work, and 361,739,086 ns of waiting.
#[test]
fn e2e_gpu_time_measures_the_work_of_the_frame() {
    let _gpu = gpu_lock();
    let (w, h) = (1280, 720);
    let mut eng = engine(w, h, SDR);
    assert_eq!(eng.set_gpu_timing(true), Ok(true));
    let v = view(w, h);
    let frames = [0, 3].map(|tier| globe_frame(&v, Features::ALL, tier, SDR));
    let mut fastest = [u64::MAX; 2];
    let mut share = [0.0f64; 2];
    for f in &frames {
        eng.render(f).unwrap(); // compiles
    }
    for _ in 0..6 {
        for (k, f) in frames.iter().enumerate() {
            let before = Instant::now();
            let s = eng.render(f).unwrap();
            let call = before.elapsed().as_nanos() as u64;
            let gpu = s.gpu_ns.expect("timed");
            // This holds for every frame, however busy the machine.
            assert!(gpu > 0 && gpu <= call, "{gpu} ns of work in a call of {call} ns");
            assert!(s.gpu_wait_ns <= call, "{} ns of waiting in a call of {call} ns", s.gpu_wait_ns);
            fastest[k] = fastest[k].min(gpu);
            share[k] = share[k].max(gpu as f64 / s.gpu_wait_ns as f64);
        }
    }
    assert!(share.iter().all(|s| *s > 0.5), "at best {share:?} of the wait was work");
    let [cheap, dear] = fastest;
    assert!(dear > 2 * cheap, "tier 3 took {dear} ns, tier 0 {cheap} ns");
}

/// On the night side the planet blocks every sun ray low down, and a blocked
/// ray is not marched: it brings no light. Most of the work of a tier was
/// marching towards the sun, so a frame at night cost well under a day's.
///
/// No tier marches that way any more. How deep the air is there a formula says at once
/// (`docs/parts/atmosphere.md`), so what this test said of the tiers is no longer true: their day has come
/// down to the night. In processor time these two pictures took 785 and 266 ms at tier 3, and now
/// take 267 and 266. The march is still in the program, for the formula to be held against it, behind the
/// same question whether the planet is in the way. So that is asked with it now, with the 8 steps that tier 3 had
/// and the limit that there was. With the formula it would not show here: with SwiftShader a picture takes as long
/// whether the formula is asked for a blocked path or not.
#[test]
fn e2e_a_night_frame_costs_far_less_than_a_day_frame() {
    let _gpu = gpu_lock();
    let (w, h) = (1280, 720);
    let mut eng = engine(w, h, SDR);
    assert_eq!(eng.set_gpu_timing(true), Ok(true));
    let over = DVec3::new(1.0, 0.2, 0.1);
    let from = |sun: DVec3| {
        let mut v = view(w, h);
        (v.camera, v.sun_dir) = (orbit_view(5.0, 11.0, 2.2, 50.0, w, h, sun).camera, sun.normalize());
        globe_frame(&v, Features::ATMOSPHERE, 3, SDR)
    };
    let marched = |shipped: &Frame| {
        let mut packet = shipped.packets()[0];
        assert_eq!(packet.key.spec[3], 1, "a tier goes to the sun in steps again");
        packet.key.spec[3] = 8;
        let mut frame = Frame::new();
        frame.target = shipped.target;
        frame.push(packet).expect("frame");
        frame
    };
    let [day, night] = [from(over), from(-over)];
    let frames = [marched(&day), marched(&night), day, night];
    let mut fastest = [u64::MAX; 4];
    for f in [&frames[0], &frames[2]] {
        eng.render(f).unwrap(); // compiles
    }
    for _ in 0..5 {
        for (ns, f) in fastest.iter_mut().zip(&frames) {
            *ns = (*ns).min(eng.render(f).unwrap().gpu_ns.expect("timed"));
        }
    }
    let [day, night, shipped_day, shipped_night] = fastest;
    // Measured: 0.34 of the day's.
    assert!(10 * night < 6 * day, "day {day} ns, night {night} ns");
    // Measured: a tier's day is 0.34 of that, too, and its night as long as its day. (Up to 0.6 and 1.2 may
    // be: machines have other things to do.)
    assert!(10 * shipped_day < 6 * day, "day {shipped_day} ns, and in steps {day} ns");
    assert!(10 * shipped_night < 12 * shipped_day, "day {shipped_day} ns, night {shipped_night} ns");
}

/// On a surface the engine does not wait for the frame it has just handed
/// over, so what it reports is the frame that used the same slot before.
#[test]
fn e2e_gpu_time_of_a_presented_frame_arrives_two_frames_later() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(1280, 720, SDR);
    let (w, h) = eng.size();
    assert!(w >= 1280 && h >= 720, "frames of {w} x {h} are too short to time");
    let v = view(w, h);
    let light = globe_frame(&v, Features::NONE, 0, SDR);
    let heavy = globe_frame(&v, Features::ALL, 3, SDR);
    for f in [&light, &heavy] {
        eng.render(f).unwrap(); // compiles
    }
    assert_eq!(eng.set_gpu_timing(true), Ok(true));
    // Frames in flight when timing was switched on have no timestamps.
    for n in 0..FRAMES_IN_FLIGHT {
        assert_eq!(render(&mut eng, &light), None, "frame {n}");
    }
    // Every neighbourhood of light and heavy occurs, so that a report off by
    // one frame in either direction shows.
    const HEAVY: [bool; 7] = [true, false, false, true, true, false, false];
    let mut fastest = [u64::MAX; HEAVY.len()];
    for n in 0..5 * HEAVY.len() {
        let ns = render(&mut eng, if HEAVY[n % HEAVY.len()] { &heavy } else { &light }).expect("timed");
        if let Some(drawn) = n.checked_sub(FRAMES_IN_FLIGHT) {
            let at = &mut fastest[drawn % HEAVY.len()];
            *at = (*at).min(ns);
        }
    }
    // Reported one frame early or late, some light place would show a heavy
    // frame's time.
    let of = |heavy: bool| fastest.iter().zip(HEAVY).filter(move |(_, h)| *h == heavy).map(|(ns, _)| *ns);
    let (heavy_ns, light_ns) = (of(true).min().unwrap(), of(false).max().unwrap());
    assert!(heavy_ns > 3 * light_ns, "heavy frames take {heavy_ns} ns or more, light ones up to {light_ns} ns: {fastest:?}");
}
