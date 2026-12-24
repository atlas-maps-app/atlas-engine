//! Presentation: the swapchain path from frame to display.
//!
//! Driven on a headless surface (`VK_EXT_headless_surface`), so the whole
//! path runs without a window: acquire, render with frames in flight,
//! present, rebuild. What reaches the swapchain image is read back and
//! judged like every other frame.
//!
//! A headless surface may dictate its own size (SwiftShader: 1280 x 720), like
//! a window does, so these tests take the size from the engine. Those that ask for
//! others play such a window, for drivers whose surfaces do not (Mesa's).
#![forbid(unsafe_code)]

use atlas_engine::{Engine, FRAMES_IN_FLIGHT, MAX_PIPELINES, Settings, build_frame};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_math::DVec3;
use atlas_measure::{AllocScope, heap_tracking_active};
use e2e::{Rng, decode_rgb8, engine, globe_frame, gpu_lock, orbit_view, stepped_frame, surface_engine, window_with_a_size_of_its_own};

fn view_for(eng: &Engine, lon_deg: f64) -> View {
    let (w, h) = eng.size();
    orbit_view(20.0, lon_deg, 3.0, 45.0, w, h, DVec3::new(0.3, 0.8, 0.5))
}

/// What the engine holds right now: device bytes, allocations, objects.
/// (Not the peak, which a capture raises for good.)
fn live(eng: &Engine) -> (u64, u32, u32) {
    let s = eng.gpu_stats();
    (s.live_bytes, s.live_allocations, s.live_objects)
}

/// Renders `frame` with a capture and returns the frame as 8-bit RGB.
fn capture(eng: &mut Engine, frame: &Frame) -> Vec<[u8; 3]> {
    assert!(eng.capture_next_frame(), "the surface cannot be read back");
    let stats = eng.render(frame).expect("render");
    let (w, h) = eng.size();
    let layout = eng.pixel_layout();
    assert_eq!(stats.readback_bytes, w as u64 * h as u64 * layout.bytes() as u64, "a captured frame is read back whole");
    decode_rgb8(layout, eng.pixels())
}

#[test]
fn e2e_presented_frame_is_the_offscreen_frame() {
    let _gpu = gpu_lock();
    let mut surf = surface_engine(640, 360, OutputMode::SdrSrgb);
    assert_eq!(surf.output(), OutputMode::SdrSrgb);
    let (w, h) = surf.size();
    let mut off = engine(w, h, OutputMode::SdrSrgb);

    let mut previous: Option<Vec<[u8; 3]>> = None;
    for (round, lon) in [10.0, 150.0].into_iter().enumerate() {
        let frame = globe_frame(&view_for(&surf, lon), Features::ALL, 2, OutputMode::SdrSrgb);
        // Uncaptured frames first, so the captured one reuses a frame slot
        // and a swapchain image that were used before.
        for _ in 0..FRAMES_IN_FLIGHT + 1 {
            assert_eq!(surf.render(&frame).unwrap().presents, 1);
        }
        let presented = capture(&mut surf, &frame);
        off.render(&frame).unwrap();
        let offscreen = decode_rgb8(off.pixel_layout(), off.pixels());

        assert_eq!(presented.len(), (w * h) as usize);
        let differing = presented.iter().zip(&offscreen).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "round {round}: {differing} pixels of the swapchain image differ from the offscreen frame");
        // A picture of the lit globe, not two equal blanks.
        let lit = presented.iter().filter(|p| p.iter().any(|&c| c > 40)).count();
        assert!(lit > presented.len() / 10, "round {round}: only {lit} lit pixels");
        // And the capture is of *this* frame: the other view looks different.
        if let Some(prev) = &previous {
            let changed = presented.iter().zip(prev).filter(|(a, b)| a != b).count();
            assert!(changed > presented.len() / 10, "the capture did not change with the view ({changed} pixels)");
        }
        previous = Some(presented);
    }
}

#[test]
fn e2e_presenting_allocates_nothing_and_owns_no_device_memory() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active());
    let mut eng = surface_engine(640, 360, OutputMode::SdrSrgb);
    let (w, h) = eng.size();
    let settings = Settings { features: Features::ALL, tier: 0, output: eng.output() };
    let mut v = view_for(&eng, 40.0);
    let mut frame = Frame::new();
    // Warm-up: the pipeline, and every frame slot used once.
    for _ in 0..FRAMES_IN_FLIGHT + 1 {
        build_frame(&mut frame, &v, &settings).unwrap();
        eng.render(&frame).unwrap();
    }
    let before = eng.gpu_stats();
    let info = eng.swapchain().expect("a surface engine has a swapchain");
    assert!(info.images >= 2);
    assert_eq!(info.bytes, info.images as u64 * w as u64 * h as u64 * eng.pixel_layout().bytes() as u64);

    let scope = AllocScope::begin();
    for i in 0..40 {
        v.camera.pos += DVec3::new(1000.0 * i as f64, 0.0, 0.0);
        build_frame(&mut frame, &v, &settings).unwrap();
        let s = eng.render(&frame).unwrap();
        assert_eq!(s.heap_allocs, 0, "frame {i} allocated");
        assert_eq!((s.presents, s.swapchain_recreations, s.pipelines_created), (1, 0, 0), "frame {i}");
        assert_eq!((s.passes, s.draw_calls, s.pipeline_binds, s.push_constant_bytes), (1, 1, 1, 80), "frame {i}");
        assert_eq!((s.readback_bytes, s.upload_bytes, s.gpu_mem_bytes), (0, 0, 0), "frame {i}");
        assert_eq!(s.shaded_pixels, (w * h) as u64);
    }
    assert_eq!(scope.allocs(), 0, "presenting allocated on the heap");
    // The images belong to the swapchain: the engine itself holds no device
    // memory at all, and created nothing while presenting.
    assert_eq!(eng.gpu_stats(), before);
    assert_eq!((before.live_bytes, before.peak_bytes, before.live_allocations), (0, 0, 0));
    assert_eq!(eng.retired_pipelines(), 0);
}

#[test]
fn e2e_capture_costs_only_the_frames_that_ask_for_it() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, OutputMode::SdrSrgb);
    let (w, h) = eng.size();
    let frame_bytes = w as u64 * h as u64 * eng.pixel_layout().bytes() as u64;
    let frame = globe_frame(&view_for(&eng, 40.0), Features::GRATICULE, 0, eng.output());

    assert!(eng.pixels().is_empty(), "nothing was captured yet");
    for _ in 0..3 {
        let s = eng.render(&frame).unwrap();
        assert_eq!((s.readback_bytes, s.gpu_mem_bytes), (0, 0));
    }
    assert!(eng.pixels().is_empty());

    // The first capture creates the buffer: one allocation of one frame.
    let first = capture(&mut eng, &frame);
    let mem = eng.gpu_stats();
    assert_eq!(mem.live_allocations, 1);
    assert!(
        mem.live_bytes >= frame_bytes && mem.live_bytes < frame_bytes + 65536,
        "{} bytes for a {frame_bytes}-byte frame",
        mem.live_bytes
    );
    assert_eq!(eng.pixels().len() as u64, frame_bytes);

    // Frames that do not ask pay nothing; the last capture stays readable.
    let s = eng.render(&frame).unwrap();
    assert_eq!(s.readback_bytes, 0);
    assert_eq!(decode_rgb8(eng.pixel_layout(), eng.pixels()), first);

    // A second capture reuses the buffer and allocates nothing anywhere.
    assert!(eng.capture_next_frame());
    let s = eng.render(&frame).unwrap();
    assert_eq!((s.heap_allocs, s.readback_bytes), (0, frame_bytes));
    assert_eq!(eng.gpu_stats(), mem);
    assert_eq!(decode_rgb8(eng.pixel_layout(), eng.pixels()), first, "the same frame captured twice differs");

    // A rebuild releases the buffer (it was sized for the old swapchain).
    eng.resize(w, h).unwrap();
    let s = eng.render(&frame).unwrap();
    assert_eq!(s.swapchain_recreations, 1);
    assert_eq!((eng.gpu_stats().live_bytes, eng.gpu_stats().live_allocations), (0, 0));
    assert!(eng.pixels().is_empty());
}

#[test]
fn e2e_swapchain_rebuilds_on_request_and_leaks_nothing() {
    let _gpu = gpu_lock();
    let _window = window_with_a_size_of_its_own();
    let mut eng = surface_engine(640, 360, OutputMode::SdrSrgb);
    let frame = globe_frame(&view_for(&eng, 40.0), Features::GRATICULE, 0, eng.output());
    for _ in 0..FRAMES_IN_FLIGHT + 1 {
        eng.render(&frame).unwrap();
    }
    let baseline = live(&eng);
    assert_eq!((baseline.0, baseline.1), (0, 0));
    let reference = capture(&mut eng, &frame);
    eng.resize(1, 1).unwrap(); // drops the capture buffer again
    eng.render(&frame).unwrap();
    assert_eq!(live(&eng), baseline);

    let mut rng = Rng(0x5eed_0002);
    for round in 0..24 {
        // A storm of requests between frames, as a window being dragged sends them.
        for _ in 0..1 + rng.next_u64() % 4 {
            eng.resize(1 + (rng.next_u64() % 4000) as u32, 1 + (rng.next_u64() % 4000) as u32).unwrap();
        }
        let s = eng.render(&frame).unwrap();
        assert_eq!(s.swapchain_recreations, 1, "round {round}: one rebuild per frame, however many requests");
        assert_eq!(s.presents, 1, "round {round}");
        assert_eq!(s.pipelines_created, 0, "round {round}: pipelines survive a rebuild");
        assert_eq!(live(&eng), baseline, "round {round}: objects or memory changed across a rebuild");
        // Frames in flight across the rebuild, and a correct picture after it.
        if round % 6 == 5 {
            assert_eq!(capture(&mut eng, &frame), reference, "round {round}: the picture changed after a rebuild");
            eng.resize(1, 1).unwrap();
            eng.render(&frame).unwrap();
        } else {
            assert_eq!(eng.render(&frame).unwrap().swapchain_recreations, 0, "round {round}: rebuilt without a request");
        }
    }
    assert_eq!(live(&eng), baseline);
    // Dropping the engine asserts (in debug builds) that nothing is left.
}

#[test]
fn e2e_evicted_pipelines_wait_for_the_frames_in_flight() {
    let _gpu = gpu_lock();
    let _window = window_with_a_size_of_its_own();
    let mut eng = surface_engine(640, 360, OutputMode::SdrSrgb);
    let out = eng.output();
    let view = view_for(&eng, 40.0);
    let cheap = |steps: u32| stepped_frame(&view, Features::GRATICULE, steps, out);

    // An atmosphere program, captured before it is ever evicted.
    let sky = stepped_frame(&view, Features::ALL, 5, out);
    let sky_before = capture(&mut eng, &sky);
    eng.resize(1, 1).unwrap(); // releases the capture buffer
    eng.render(&sky).unwrap();

    // Fill the cache: one new program per frame.
    for steps in 1..MAX_PIPELINES as u32 {
        let s = eng.render(&cheap(steps)).unwrap();
        assert_eq!(s.pipelines_created, 1, "program {steps}");
        assert_eq!(eng.retired_pipelines(), 0);
    }
    assert_eq!(eng.pipeline_count(), MAX_PIPELINES);
    let full = eng.gpu_stats().live_objects;

    // One more: the least recently used program (the sky) leaves the cache.
    // The previous frame is still in flight, so it must not be destroyed yet.
    let s = eng.render(&cheap(1000)).unwrap();
    assert_eq!(s.pipelines_created, 1);
    assert_eq!(eng.pipeline_count(), MAX_PIPELINES);
    assert_eq!(eng.retired_pipelines(), 1, "the evicted pipeline must wait for the frames in flight");
    assert_eq!(eng.gpu_stats().live_objects, full + 1);
    // The next frame starts by releasing it.
    let s = eng.render(&cheap(1000)).unwrap();
    assert_eq!(s.pipelines_created, 0);
    assert_eq!(eng.retired_pipelines(), 0);
    assert_eq!(eng.gpu_stats().live_objects, full);

    // Churn: more programs than the cache holds, for many frames.
    let mut created = 0;
    for i in 0..40u32 {
        let s = eng.render(&cheap(2000 + (i * 7) % 48)).unwrap();
        created += s.pipelines_created;
        assert_eq!((s.presents, s.heap_allocs), (1, 0), "frame {i}");
        assert_eq!(eng.pipeline_count(), MAX_PIPELINES);
        assert!(eng.retired_pipelines() <= 1, "frame {i}: {} pipelines waiting", eng.retired_pipelines());
        assert!(eng.gpu_stats().live_objects <= full + 1, "frame {i}: objects grow");
    }
    assert!(created >= 32, "the churn did not evict ({created} pipelines created)");

    // The sky program was evicted long ago. Compiled again, it draws the same picture.
    assert!(eng.capture_next_frame());
    let s = eng.render(&sky).unwrap();
    assert_eq!(s.pipelines_created, 1, "the sky program should have been evicted");
    assert_eq!(decode_rgb8(eng.pixel_layout(), eng.pixels()), sky_before, "a recompiled pipeline draws a different picture");
}
