//! Targets and limits: exactly what a frame sends to the CPU heap, across to
//! the GPU, and holds in GPU memory. These are equalities, not estimates.
#![forbid(unsafe_code)]

use atlas_engine::{MAX_PIPELINES, Settings, build_frame, target_format};
use atlas_frame::{Features, Frame, OutputMode};
use atlas_math::DVec3;
use atlas_measure::{AllocScope, Budget, heap_tracking_active};
use e2e::{engine, gpu_lock, orbit_view, shoot};

const W: u32 = 128;
const H: u32 = 96;

fn view() -> atlas_frame::View {
    orbit_view(30.0, 45.0, 3.0, 50.0, W, H, DVec3::new(0.6, 0.6, 0.5))
}

#[test]
fn e2e_steady_state_frames_allocate_nothing() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let mut frame = Frame::new();
    let settings = Settings { features: Features::ALL, tier: 1, output: OutputMode::LinearHdr };
    let mut v = view();
    // First frame may compile a pipeline.
    build_frame(&mut frame, &v, &settings).unwrap();
    eng.render(&frame).unwrap();

    let scope = AllocScope::begin();
    for i in 0..200 {
        // A moving camera: new push constants every frame, same pipeline.
        v.camera.pos += DVec3::new(1000.0 * i as f64, 0.0, 0.0);
        build_frame(&mut frame, &v, &settings).unwrap();
        let stats = eng.render(&frame).unwrap();
        assert_eq!(stats.heap_allocs, 0, "frame {i} allocated");
        assert_eq!(stats.pipelines_created, 0);
    }
    assert_eq!(scope.allocs(), 0, "200 steady-state frames performed heap allocations");
    assert_eq!(scope.bytes(), 0);
}

#[test]
fn e2e_frame_traffic_is_one_draw_and_80_bytes() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let first = shoot(&mut eng, &view(), Features::ALL, 2).stats;
    assert_eq!(first.pipelines_created, 1, "first use compiles exactly one pipeline");
    let s = shoot(&mut eng, &view(), Features::ALL, 2).stats;
    assert_eq!(s.passes, 1);
    assert_eq!(s.draw_calls, 1);
    assert_eq!(s.vertices, 3);
    assert_eq!(s.pipeline_binds, 1);
    assert_eq!(s.pipelines_created, 0);
    assert_eq!(s.push_constant_bytes, 80);
    assert_eq!(s.upload_bytes, 0);
    assert_eq!(s.shaded_pixels, (W * H) as u64);
    assert_eq!(s.heap_allocs, 0);

    // The same numbers as a budget: this is the contract for the globe pass.
    let budget = Budget {
        max_draw_calls: 1,
        max_pipeline_binds: 1,
        max_push_constant_bytes: 80,
        max_upload_bytes: 0,
        max_heap_allocs: 0,
        max_pipelines_created: 0,
        max_gpu_mem_bytes: 2 * (W * H * 8) as u64 + 64 * 1024,
    };
    assert_eq!(budget.check(&s), Ok(()));
}

#[test]
fn e2e_gpu_memory_is_target_plus_readback() {
    let _gpu = gpu_lock();
    for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::Hdr10Pq] {
        let (w, h) = (640u32, 360u32);
        let eng = engine(w, h, output);
        let (_, bpp) = target_format(output);
        let pixels = (w * h * bpp) as u64;
        let g = eng.gpu_stats();
        // One allocation for the colour target, one for the readback buffer;
        // nothing else. Drivers may round each up to their page/alignment.
        assert_eq!(g.live_allocations, 2, "{output:?}");
        assert!(g.live_bytes >= 2 * pixels, "{output:?}: {} < {}", g.live_bytes, 2 * pixels);
        assert!(g.live_bytes <= 2 * pixels + 128 * 1024, "{output:?}: {} bytes for {} of pixels", g.live_bytes, 2 * pixels);
        assert_eq!(g.peak_bytes, g.live_bytes, "no transient allocations during start-up");
        // target image + view, readback buffer, render pass, framebuffer,
        // 2 shader modules, layout, command pool, fence.
        assert_eq!(g.live_objects, 10, "{output:?}");
    }
}

#[test]
fn e2e_parts_that_are_off_cost_nothing() {
    let _gpu = gpu_lock();
    let mut eng = engine(256, 192, OutputMode::LinearHdr);
    let v = orbit_view(30.0, 45.0, 1.6, 60.0, 256, 192, DVec3::new(0.6, 0.6, 0.5));

    // With the atmosphere off, its quality tier must not exist as far as the
    // GPU is concerned: same pipeline, same pixels, bit for bit.
    let off_low = shoot(&mut eng, &v, Features::GRATICULE, 0);
    let pipelines = eng.pipeline_count();
    let off_high = shoot(&mut eng, &v, Features::GRATICULE, 3);
    assert_eq!(off_high.stats.pipelines_created, 0, "a disabled part's setting created a pipeline");
    assert_eq!(eng.pipeline_count(), pipelines);
    assert!(off_low.rgba == off_high.rgba, "a disabled part's setting changed the image");

    // And its code is gone from the GPU program: the frame is several times
    // cheaper than with the part on at its highest tier.
    //
    // Whatever else runs on the machine can only make a frame slower, so each
    // side is judged by its fastest frame, and the two take turns. The frame
    // is a large one: on a busy machine a CPU driver's threads wait a whole
    // scheduler time slice (10 ms) for a core, and a frame shorter than that
    // measures the wait. (With 256 x 192 pixels, as this was first written,
    // the test failed on a busy machine with nothing wrong. The ratio asked
    // for is the same.)
    let (w, h) = (1280, 720);
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let v = orbit_view(30.0, 45.0, 1.6, 60.0, w, h, DVec3::new(0.6, 0.6, 0.5));
    let mut fastest = [u64::MAX; 2];
    for _ in 0..6 {
        for (ns, features) in fastest.iter_mut().zip([Features::ALL, Features::GRATICULE]) {
            *ns = (*ns).min(shoot(&mut eng, &v, features, 3).stats.gpu_wait_ns);
        }
    }
    let [on, off] = fastest;
    assert!(on > 3 * off, "atmosphere on: {on} ns, off: {off} ns - is the disabled part still executing?");
}

#[test]
fn e2e_pipeline_cache_reuses_and_stays_bounded() {
    let _gpu = gpu_lock();
    let mut eng = engine(32, 24, OutputMode::LinearHdr);
    let v = orbit_view(0.0, 0.0, 3.0, 50.0, 32, 24, DVec3::new(1.0, 0.0, 0.0));
    let feature_sets = [Features::NONE, Features::ATMOSPHERE, Features::GRATICULE, Features::ALL];
    // Distinct programs: atmosphere off -> 2 (graticule on/off, tier ignored);
    // atmosphere on -> 2 x 4 tiers. Ten in total.
    let mut created = 0;
    for &f in &feature_sets {
        for tier in 0..=atlas_globe::MAX_TIER {
            created += shoot(&mut eng, &v, f, tier).stats.pipelines_created;
        }
    }
    assert_eq!(created, 10);
    assert_eq!(eng.pipeline_count(), 10);
    assert!(eng.pipeline_count() <= MAX_PIPELINES);
    // Every configuration is now cached: a second sweep compiles nothing.
    for &f in &feature_sets {
        for tier in 0..=atlas_globe::MAX_TIER {
            assert_eq!(shoot(&mut eng, &v, f, tier).stats.pipelines_created, 0);
        }
    }
}

#[test]
fn e2e_engines_start_and_stop_cleanly() {
    let _gpu = gpu_lock();
    // Teardown asserts (debug) that no Vulkan object or allocation is left;
    // a leak panics here. Sizes include odd, tiny and non-square targets.
    for (i, &(w, h)) in [(1u32, 1u32), (3, 7), (64, 64), (333, 111), (17, 512)].iter().enumerate() {
        for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::Hdr10Pq] {
            let mut eng = engine(w, h, output);
            let v = orbit_view(10.0 * i as f64, 20.0, 2.5, 50.0, w, h, DVec3::new(0.3, 0.9, 0.1));
            let mut frame = Frame::new();
            for tier in 0..2 {
                build_frame(&mut frame, &v, &Settings { features: Features::ALL, tier, output }).unwrap();
                eng.render(&frame).unwrap();
            }
            assert_eq!(eng.pixels().len(), (w * h * target_format(output).1) as usize);
            assert_eq!(eng.gpu_stats().live_objects, 12, "10 fixed objects + 2 pipelines");
        }
    }
}
