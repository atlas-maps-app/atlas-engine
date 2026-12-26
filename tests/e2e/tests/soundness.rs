//! The safety boundary, and what really reaches the driver.
//!
//! `FrameStats` is bookkeeping done by the code under test. Here every Vulkan
//! command is counted on its way to the driver (`atlas_vk::trace`, compiled
//! into the tests only), so that "a steady frame creates nothing" and "every
//! object is destroyed once" are judged from outside the engine.
//!
//! The rest of this file is about input that a caller can construct but the
//! device cannot execute. Vulkan checks nothing, so such input must be
//! refused before any of it gets there, and the engine must be unharmed.

#![forbid(unsafe_code)]

use atlas_engine::{DEFAULT_FRAME_TIMEOUT, Engine, EngineConfig, FRAMES_IN_FLIGHT, GpuError, MAX_PIPELINES, Settings, vulkan_trace};
use atlas_frame::{AuroraDraw, DrawPacket, Features, Frame, MAX_PACKETS, OutputMode, View};
use atlas_gpu::{Gpu, LineImage, PassEnd};
use atlas_math::DVec3;
use atlas_vk::{
    VK_BUFFER_USAGE_TRANSFER_DST_BIT, VK_FORMAT_R8G8B8A8_UNORM, VK_FORMAT_UNDEFINED, VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT,
    VK_IMAGE_USAGE_TRANSFER_SRC_BIT, VK_SHADER_STAGE_FRAGMENT_BIT, VK_SHADER_STAGE_VERTEX_BIT, VkSurfaceFormatKHR,
};
use e2e::land::{World, land_frame};
use e2e::northern_lights::{NIGHT, Place};
use e2e::{decode_rgb8, engine, globe_frame, gpu_lock, orbit_view, stepped_frame, surface_engine, vulkan_library};
use std::path::PathBuf;
use std::time::Duration;

const SDR: OutputMode = OutputMode::SdrSrgb;

type Calls = Vec<(&'static str, u64)>;

/// Runs `f` and returns the Vulkan commands issued meanwhile, sorted by name.
fn traced<R>(f: impl FnOnce() -> R) -> (R, Calls) {
    let before = vulkan_trace::counts();
    let result = f();
    (result, vulkan_trace::since(&before))
}

fn count(calls: &Calls, name: &str) -> u64 {
    calls.iter().find(|(n, _)| *n == name).map_or(0, |(_, c)| *c)
}

/// `per_frame`, each command `frames` times, in the order `traced` reports.
fn times(frames: u64, per_frame: &[(&'static str, u64)]) -> Calls {
    let mut all: Calls = per_frame.iter().map(|(n, c)| (*n, c * frames)).collect();
    all.sort_unstable_by_key(|(n, _)| *n);
    all
}

fn view(width: u32, height: u32, lon_deg: f64) -> View {
    orbit_view(25.0, lon_deg, 3.0, 45.0, width, height, DVec3::new(0.3, 0.8, 0.5))
}

/// What one steady offscreen frame sends to the driver: record the pass,
/// copy the target out, hand the copy to the host, submit, wait.
const OFFSCREEN_FRAME: [(&str, u64); 14] = [
    ("vkBeginCommandBuffer", 1),
    ("vkCmdBeginRenderPass", 1),
    ("vkCmdSetViewport", 1),
    ("vkCmdSetScissor", 1),
    ("vkCmdBindPipeline", 1),
    ("vkCmdPushConstants", 1),
    ("vkCmdDraw", 1),
    ("vkCmdEndRenderPass", 1),
    ("vkCmdCopyImageToBuffer", 1),
    ("vkCmdPipelineBarrier", 1),
    ("vkEndCommandBuffer", 1),
    ("vkQueueSubmit", 1),
    ("vkWaitForFences", 1),
    ("vkResetFences", 1),
];

/// One steady presented frame: wait for the frame that used this slot two
/// frames ago, take an image, record the pass, submit, present. No copy.
const PRESENTED_FRAME: [(&str, u64); 14] = [
    ("vkWaitForFences", 1),
    ("vkResetFences", 1),
    ("vkAcquireNextImageKHR", 1),
    ("vkBeginCommandBuffer", 1),
    ("vkCmdBeginRenderPass", 1),
    ("vkCmdSetViewport", 1),
    ("vkCmdSetScissor", 1),
    ("vkCmdBindPipeline", 1),
    ("vkCmdPushConstants", 1),
    ("vkCmdDraw", 1),
    ("vkCmdEndRenderPass", 1),
    ("vkEndCommandBuffer", 1),
    ("vkQueueSubmit", 1),
    ("vkQueuePresentKHR", 1),
];

/// A presented frame that is also captured: the image is borrowed for a copy
/// (two layout changes), the copy is handed to the host (one more
/// dependency), and the frame is waited for before `render` returns.
const CAPTURED_FRAME: [(&str, u64); 16] = [
    ("vkWaitForFences", 2),
    ("vkResetFences", 2),
    ("vkAcquireNextImageKHR", 1),
    ("vkBeginCommandBuffer", 1),
    ("vkCmdBeginRenderPass", 1),
    ("vkCmdSetViewport", 1),
    ("vkCmdSetScissor", 1),
    ("vkCmdBindPipeline", 1),
    ("vkCmdPushConstants", 1),
    ("vkCmdDraw", 1),
    ("vkCmdEndRenderPass", 1),
    ("vkCmdPipelineBarrier", 3),
    ("vkCmdCopyImageToBuffer", 1),
    ("vkEndCommandBuffer", 1),
    ("vkQueueSubmit", 1),
    ("vkQueuePresentKHR", 1),
];

#[test]
fn e2e_steady_frames_send_exactly_these_commands_to_the_driver() {
    let _gpu = gpu_lock();
    const FRAMES: u64 = 6;

    let mut off = engine(96, 64, SDR);
    let frame = globe_frame(&view(96, 64, 10.0), Features::ALL, 1, SDR);
    off.render(&frame).unwrap(); // compiles the program
    let ((), issued) = traced(|| {
        for _ in 0..FRAMES {
            off.render(&frame).unwrap();
        }
    });
    assert_eq!(issued, times(FRAMES, &OFFSCREEN_FRAME), "offscreen");

    let mut surf = surface_engine(320, 200, SDR);
    let (w, h) = surf.size();
    let frame = globe_frame(&view(w, h, 10.0), Features::ALL, 1, surf.output());
    for _ in 0..FRAMES_IN_FLIGHT + 1 {
        surf.render(&frame).unwrap();
    }
    let ((), issued) = traced(|| {
        for _ in 0..FRAMES {
            surf.render(&frame).unwrap();
        }
    });
    assert_eq!(issued, times(FRAMES, &PRESENTED_FRAME), "presented");

    // The first capture creates its buffer; that is not a steady frame. Then
    // one plain frame per slot, so that every slot is in flight again (the
    // capture waited for its own slot early).
    assert!(surf.capture_next_frame());
    surf.render(&frame).unwrap();
    for _ in 0..FRAMES_IN_FLIGHT {
        surf.render(&frame).unwrap();
    }
    assert!(surf.capture_next_frame());
    let (stats, issued) = traced(|| surf.render(&frame).unwrap());
    assert_eq!(issued, times(1, &CAPTURED_FRAME), "captured");
    assert_eq!(stats.presents, 1);
}

/// Each kind of object the engine creates, with the command that destroys it.
const OBJECT_PAIRS: [(&str, &str); 18] = [
    ("vkCreateInstance", "vkDestroyInstance"),
    ("vkCreateDevice", "vkDestroyDevice"),
    ("vkCreateHeadlessSurfaceEXT", "vkDestroySurfaceKHR"),
    ("vkCreateSwapchainKHR", "vkDestroySwapchainKHR"),
    ("vkCreateImage", "vkDestroyImage"),
    ("vkCreateImageView", "vkDestroyImageView"),
    ("vkCreateBuffer", "vkDestroyBuffer"),
    ("vkAllocateMemory", "vkFreeMemory"),
    ("vkCreateRenderPass", "vkDestroyRenderPass"),
    ("vkCreateFramebuffer", "vkDestroyFramebuffer"),
    ("vkCreateShaderModule", "vkDestroyShaderModule"),
    ("vkCreatePipelineLayout", "vkDestroyPipelineLayout"),
    // One pipeline per call.
    ("vkCreateGraphicsPipelines", "vkDestroyPipeline"),
    ("vkCreateCommandPool", "vkDestroyCommandPool"),
    ("vkCreateFence", "vkDestroyFence"),
    ("vkCreateSemaphore", "vkDestroySemaphore"),
    ("vkCreateDescriptorSetLayout", "vkDestroyDescriptorSetLayout"),
    ("vkCreateDescriptorPool", "vkDestroyDescriptorPool"),
];

#[test]
fn e2e_every_vulkan_object_is_destroyed_exactly_once() {
    let _gpu = gpu_lock();
    let ((), issued) = traced(|| {
        // An offscreen engine through everything that creates or replaces
        // objects: pipeline evictions, a resize, a refused resize.
        let mut eng = engine(64, 48, SDR);
        let v = view(64, 48, 0.0);
        for steps in 1..=MAX_PIPELINES as u32 + 8 {
            eng.render(&stepped_frame(&v, Features::GRATICULE, steps, SDR)).unwrap();
        }
        eng.resize(80, 40).unwrap();
        eng.render(&globe_frame(&view(80, 40, 0.0), Features::ALL, 0, SDR)).unwrap();
        assert!(eng.resize(0, 0).is_err());
        // Land comes, is replaced, moves to another size, and is there at the end.
        let settings = Settings { features: Features::LAND, tier: 0, output: SDR };
        let coast = land_frame(&view(80, 40, 0.0), Some(World::coarse()), settings);
        assert!(!coast.tiles().is_empty());
        for _ in 0..2 {
            eng.set_land(Some(&World::coarse().corners)).unwrap();
            eng.render(&coast).unwrap();
        }
        eng.resize(64, 48).unwrap();
        drop(eng);

        // A presenting engine: evictions with frames in flight, captures, a
        // swapchain rebuild; dropped with a frame in flight and an evicted
        // pipeline still waiting for it.
        let mut surf = surface_engine(320, 200, SDR);
        let (w, h) = surf.size();
        let (v, out) = (view(w, h, 0.0), surf.output());
        for steps in 1..=MAX_PIPELINES as u32 + 8 {
            surf.render(&stepped_frame(&v, Features::GRATICULE, steps, out)).unwrap();
        }
        assert!(surf.capture_next_frame());
        surf.render(&globe_frame(&v, Features::ALL, 0, out)).unwrap();
        surf.resize(w, h).unwrap();
        let (w, h) = {
            // The rebuild happens in the next frame; build that one for the size it will have.
            assert_eq!(surf.render(&globe_frame(&v, Features::ALL, 0, out)).unwrap().swapchain_recreations, 1);
            surf.size()
        };
        let v = view(w, h, 0.0);
        assert!(surf.capture_next_frame());
        surf.render(&globe_frame(&v, Features::ALL, 0, out)).unwrap();
        surf.render(&stepped_frame(&v, Features::GRATICULE, 500, out)).unwrap();
        assert_eq!(surf.retired_pipelines(), 1, "the test should drop the engine with an evicted pipeline waiting");
        drop(surf);
    });

    for (create, destroy) in OBJECT_PAIRS {
        assert!(count(&issued, create) > 0, "{create} was never called: this test exercises less than it claims");
        assert_eq!(count(&issued, create), count(&issued, destroy), "{create} / {destroy}");
    }
    // No kind of object escapes the list above. (Command buffers are freed
    // with their pool, and so are descriptor sets.)
    for (name, _) in &issued {
        let creates = name.starts_with("vkCreate") || name.starts_with("vkAllocate");
        let with_their_pool = ["vkAllocateCommandBuffers", "vkAllocateDescriptorSets"].contains(name);
        let followed = with_their_pool || OBJECT_PAIRS.iter().any(|(c, _)| c == name);
        assert!(!creates || followed, "{name} creates something this test does not follow");
    }
}

/// A frame with as many packets as a frame holds, each a different program
/// (atmosphere off, so all of them draw the same picture).
fn crowded_frame(view: &View, first_steps: u32, output: OutputMode) -> Frame {
    let mut frame = stepped_frame(view, Features::GRATICULE, first_steps, output);
    for k in 1..MAX_PACKETS as u32 {
        frame.push(stepped_frame(view, Features::GRATICULE, first_steps + k, output).packets()[0]).unwrap();
    }
    frame
}

#[test]
fn e2e_offscreen_pipeline_cache_evicts_and_recompiles_the_same_program() {
    let _gpu = gpu_lock();
    let mut eng = engine(160, 120, SDR);
    let v = view(160, 120, 40.0);
    let cheap = |steps: u32| stepped_frame(&v, Features::GRATICULE, steps, SDR);

    // An atmosphere program, and its picture before it is ever evicted.
    let sky = stepped_frame(&v, Features::ALL, 5, SDR);
    eng.render(&sky).unwrap();
    let sky_before = eng.pixels().to_vec();
    let one = eng.gpu_stats().live_objects;

    // Fill the cache: one new program per frame, one more object each.
    for steps in 1..MAX_PIPELINES as u32 {
        assert_eq!(eng.render(&cheap(steps)).unwrap().pipelines_created, 1, "program {steps}");
    }
    assert_eq!(eng.pipeline_count(), MAX_PIPELINES);
    let full = eng.gpu_stats().live_objects;
    assert_eq!(full, one + MAX_PIPELINES as u32 - 1);

    // Forty more programs: each replaces the least recently used one, at the
    // driver too. An offscreen frame is waited for, so nothing is deferred.
    let ((), issued) = traced(|| {
        for i in 0..40u32 {
            let s = eng.render(&cheap(1000 + i)).unwrap();
            assert_eq!((s.pipelines_created, s.heap_allocs), (1, 0), "frame {i}");
            assert_eq!((eng.pipeline_count(), eng.retired_pipelines()), (MAX_PIPELINES, 0), "frame {i}");
            assert_eq!(eng.gpu_stats().live_objects, full, "frame {i}: objects grow");
        }
    });
    assert_eq!((count(&issued, "vkCreateGraphicsPipelines"), count(&issued, "vkDestroyPipeline")), (40, 40));

    // The sky program was evicted long ago. Compiled again, it draws the
    // same picture, bit for bit.
    assert_eq!(eng.render(&sky).unwrap().pipelines_created, 1, "the sky program should have been evicted");
    assert!(eng.pixels() == &sky_before[..], "a recompiled pipeline draws a different picture");

    // A frame that uses a whole cache of programs, then another whole cache
    // of different ones: a frame never evicts a program it is using itself,
    // and the picture is the one a single packet draws.
    eng.render(&cheap(1)).unwrap();
    let single = eng.pixels().to_vec();
    for (round, first_steps) in [2000, 3000, 2000, 3000].into_iter().enumerate() {
        let s = eng.render(&crowded_frame(&v, first_steps, SDR)).unwrap();
        assert_eq!((s.draw_calls, s.pipeline_binds, s.pipelines_created), (32, 32, 32), "round {round}");
        assert_eq!(eng.gpu_stats().live_objects, full, "round {round}");
        assert!(eng.pixels() == &single[..], "round {round}: thirty-two programs drew another picture than one");
    }

    // The same with frames in flight: a crowded frame may still be executing
    // while the next one replaces every program it uses.
    let mut surf = surface_engine(320, 200, SDR);
    let (w, h) = surf.size();
    let (v, out) = (view(w, h, 40.0), surf.output());
    assert!(surf.capture_next_frame());
    surf.render(&stepped_frame(&v, Features::GRATICULE, 1, out)).unwrap();
    let single = decode_rgb8(surf.pixel_layout(), surf.pixels());
    let mut most_waiting = 0;
    // (There is room for two programs more than a frame has packets: those of buildings, which these have none of. So two of the
    // frame before the last one are still there. It is three sets in turn now, not two, and no frame has any use for them.)
    for (round, first_steps) in [2000, 3000, 4000, 2000, 3000].into_iter().enumerate() {
        let s = surf.render(&crowded_frame(&v, first_steps, out)).unwrap();
        assert_eq!((s.presents, s.draw_calls, s.pipelines_created), (1, 32, 32), "round {round}");
        // (And the one from before and the first set fit in together.)
        assert_eq!(surf.pipeline_count(), if round == 0 { 1 + MAX_PACKETS } else { MAX_PIPELINES }, "round {round}");
        most_waiting = most_waiting.max(surf.retired_pipelines());
        assert!(surf.retired_pipelines() <= MAX_PACKETS, "round {round}: {} pipelines waiting", surf.retired_pipelines());
    }
    assert_eq!(most_waiting, MAX_PACKETS, "the crowded frames should have evicted a whole cache while it was in flight");
    assert!(surf.capture_next_frame());
    surf.render(&crowded_frame(&v, 3000, out)).unwrap();
    assert!(decode_rgb8(surf.pixel_layout(), surf.pixels()) == single, "thirty-two programs drew another picture than one");
}

#[test]
fn e2e_a_frame_that_times_out_is_waited_for_and_nothing_is_lost() {
    let _gpu = gpu_lock();
    // An expensive frame, so that the GPU is certainly not done when asked
    // without waiting, and a second one to tell frames apart.
    let (w, h) = (512, 512);
    let wanted = globe_frame(&view(w, h, 20.0), Features::ALL, 3, SDR);
    let slow = globe_frame(&view(w, h, 200.0), Features::ALL, 3, SDR);
    let mut fresh = engine(w, h, SDR);
    fresh.render(&wanted).unwrap();
    let want = fresh.pixels().to_vec();
    drop(fresh);

    let mut eng = engine(w, h, SDR);
    eng.render(&wanted).unwrap();
    eng.render(&slow).unwrap();
    assert!(eng.pixels() != &want[..], "the two frames must differ for this test to mean anything");
    let settled = eng.gpu_stats();

    // No patience at all: the frame is handed over, and the wait gives up.
    eng.set_frame_timeout(Duration::ZERO);
    let mut timeouts = 0;
    let mut in_flight = false;
    for attempt in 0..4 {
        let (result, issued) = traced(|| eng.render(&slow));
        match result {
            Err(GpuError::Timeout) => {
                timeouts += 1;
                assert!(eng.pixels().is_empty(), "attempt {attempt}: pixels were handed out while the GPU may be writing them");
                if in_flight {
                    // The frame handed over earlier is still running. Its
                    // command buffer, fence and readback buffer are the
                    // GPU's: asking whether it is done is all that may happen.
                    assert_eq!(issued, times(1, &[("vkWaitForFences", 1)]), "attempt {attempt}: a frame in flight was not left alone");
                } else {
                    // Handed over, then not waited for: a whole frame, minus
                    // the reset of a fence that has not signalled.
                    let handed_over: Calls = times(1, &OFFSCREEN_FRAME).into_iter().filter(|(name, _)| *name != "vkResetFences").collect();
                    assert_eq!(issued, handed_over, "attempt {attempt}");
                }
                in_flight = true;
            }
            // The driver finished before it was asked: no timeout to test.
            Ok(_) => in_flight = false,
            Err(e) => panic!("attempt {attempt}: {e}"),
        }
    }
    assert!(timeouts > 0, "the driver finished four 512x512 frames in no time; this test needs a slower frame");

    // With patience again, the next frame first waits for the one in flight
    // and is then exactly the frame that was asked for.
    eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    let s = eng.render(&wanted).unwrap();
    assert_eq!(s.pipelines_created, 0);
    assert!(eng.pixels() == &want[..], "the frame after a timeout is not the frame that was asked for");
    assert_eq!(eng.gpu_stats(), settled, "a timeout left objects or memory behind");

    // A presenting engine, impatient for a while, with and without captures.
    // Whatever times out and wherever, afterwards it presents and captures
    // the same picture as before.
    let mut surf = surface_engine(320, 200, SDR);
    let (w, h) = surf.size();
    let frame = globe_frame(&view(w, h, 20.0), Features::ALL, 3, surf.output());
    assert!(surf.capture_next_frame());
    surf.render(&frame).unwrap();
    let before = surf.pixels().to_vec();
    let settled = surf.gpu_stats();
    surf.set_frame_timeout(Duration::ZERO);
    for attempt in 0..8 {
        if attempt % 2 == 1 {
            assert!(surf.capture_next_frame());
        }
        match surf.render(&frame) {
            Ok(_) | Err(GpuError::Timeout) => {}
            Err(e) => panic!("attempt {attempt}: {e}"),
        }
    }
    surf.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    assert!(surf.capture_next_frame());
    let s = surf.render(&frame).unwrap();
    assert_eq!((s.presents, s.pipelines_created), (1, 0));
    assert!(surf.pixels() == &before[..], "the captured frame changed after timeouts");
    assert_eq!(surf.gpu_stats(), settled, "timeouts left objects or memory behind");
}

#[test]
fn e2e_a_target_the_device_cannot_provide_is_refused() {
    let _gpu = gpu_lock();
    let lib = vulkan_library();
    let mut eng = engine(64, 48, SDR);
    let max = eng.device().max_target_dimension;
    assert!(max >= 4096, "Vulkan guarantees 4096 pixels per side, the device reports {max}");
    assert!(max <= eng.device().max_image_dimension_2d);
    let frame = globe_frame(&view(64, 48, 0.0), Features::ALL, 1, SDR);
    eng.render(&frame).unwrap();
    let before = eng.pixels().to_vec();
    let settled = eng.gpu_stats();

    // Too large or empty: refused before anything reaches Vulkan, and the
    // target stays as it was.
    for (w, h) in [(max + 1, 48), (64, max + 1), (u32::MAX, u32::MAX), (0, 48), (64, 0)] {
        let (result, issued) = traced(|| eng.resize(w, h));
        match result {
            Err(GpuError::InvalidArgument(_)) if w == 0 || h == 0 => {}
            Err(GpuError::TargetTooLarge { max: reported }) if w != 0 && h != 0 => assert_eq!(reported, max),
            other => panic!("resize({w}, {h}) = {other:?}"),
        }
        assert!(issued.is_empty(), "resize({w}, {h}) reached Vulkan: {issued:?}");
        assert_eq!((eng.size(), eng.gpu_stats()), ((64, 48), settled), "resize({w}, {h})");
        eng.render(&frame).unwrap();
        assert!(eng.pixels() == &before[..], "resize({w}, {h}): the picture changed");
    }

    // The same when an engine starts.
    for (w, h) in [(max + 1, 1), (1, max + 1), (0, 0)] {
        match Engine::new(&EngineConfig::offscreen(w, h, SDR, lib.as_deref())) {
            Err(GpuError::InvalidArgument(_)) if w == 0 => {}
            Err(GpuError::TargetTooLarge { max: reported }) if w != 0 => assert_eq!(reported, max),
            Ok(_) => panic!("an engine with a {w}x{h} target was created"),
            Err(e) => panic!("{w}x{h}: {e}"),
        }
    }

    // The largest target the device names is accepted, and it works.
    let mut strip = Engine::new(&EngineConfig::offscreen(max, 1, SDR, lib.as_deref())).expect("the device's own limit");
    strip.render(&globe_frame(&view(max, 1, 0.0), Features::GRATICULE, 0, SDR)).unwrap();
    assert_eq!(strip.pixels().len(), max as usize * 4);
}

#[test]
fn e2e_a_frame_built_for_another_target_is_not_executed() {
    let _gpu = gpu_lock();
    let mut eng = engine(96, 64, SDR);
    let good = globe_frame(&view(96, 64, 0.0), Features::ALL, 1, SDR);
    eng.render(&good).unwrap();
    let before = eng.pixels().to_vec();
    let settled = eng.gpu_stats();

    let wrong = [
        ("a wider target", globe_frame(&view(128, 64, 0.0), Features::ALL, 1, SDR)),
        ("a taller target", globe_frame(&view(96, 65, 0.0), Features::ALL, 1, SDR)),
        ("a linear target", globe_frame(&view(96, 64, 0.0), Features::ALL, 1, OutputMode::LinearHdr)),
        ("an HDR10 target", globe_frame(&view(96, 64, 0.0), Features::ALL, 1, OutputMode::Hdr10Pq)),
        ("a target of ten bits", globe_frame(&view(96, 64, 0.0), Features::ALL, 1, OutputMode::SdrSrgb10)),
        ("no target at all", Frame::new()),
    ];
    for (what, frame) in &wrong {
        let (result, issued) = traced(|| eng.render(frame));
        assert_eq!(result, Err(GpuError::FrameMismatch), "a frame built for {what}");
        assert!(issued.is_empty(), "a frame built for {what} reached Vulkan: {issued:?}");
    }
    eng.render(&good).unwrap();
    assert!(eng.pixels() == &before[..], "the picture changed after refused frames");
    assert_eq!(eng.gpu_stats(), settled);

    // A surface can change size between the building of a frame and its
    // rendering, so there a frame of another size is skipped, not an error:
    // the slot is waited for, nothing is drawn, nothing is presented.
    let mut surf = surface_engine(320, 200, SDR);
    let (w, h) = surf.size();
    let good = globe_frame(&view(w, h, 0.0), Features::ALL, 1, surf.output());
    for _ in 0..FRAMES_IN_FLIGHT + 1 {
        assert_eq!(surf.render(&good).unwrap().presents, 1);
    }
    let stale = globe_frame(&view(w / 2, h, 0.0), Features::ALL, 1, surf.output());
    let (stats, issued) = traced(|| surf.render(&stale).unwrap());
    assert_eq!((stats.presents, stats.draw_calls, stats.passes), (0, 0, 0));
    assert_eq!(issued, times(1, &[("vkWaitForFences", 1), ("vkResetFences", 1)]), "a skipped frame");
    // Another output is an error on a surface too.
    let linear = globe_frame(&view(w, h, 0.0), Features::ALL, 1, OutputMode::LinearHdr);
    assert_eq!(surf.render(&linear), Err(GpuError::FrameMismatch));
    assert_eq!(surf.render(&good).unwrap().presents, 1);
}

#[test]
fn e2e_packets_are_checked_before_anything_reaches_the_driver() {
    let _gpu = gpu_lock();
    let mut eng = engine(96, 64, SDR);
    let v = view(96, 64, 0.0);
    let good = stepped_frame(&v, Features::ALL, 5, SDR);
    eng.render(&good).unwrap();
    let before = eng.pixels().to_vec();
    let settled = eng.gpu_stats();
    let base = good.packets()[0];
    let with = |edit: fn(&mut DrawPacket)| {
        let mut p = base;
        edit(&mut p);
        p
    };

    /// Where the light of a point ends: at so much of white.
    const END: u32 = 3.0e-4f32.to_bits();
    // Everything here is a value safe code can write into a packet and that
    // Vulkan would misbehave on (or, for the sample counts, never finish).
    let broken: [(&str, DrawPacket); 50] = [
        ("a boolean constant that is 2", with(|p| p.key.spec[0] = 2)),
        ("a boolean constant that is all ones", with(|p| p.key.spec[1] = u32::MAX)),
        ("no view samples", with(|p| p.key.spec[2] = 0)),
        ("view samples beyond the bound", with(|p| p.key.spec[2] = atlas_globe::MAX_VIEW_STEPS + 1)),
        ("a negative number of view samples", with(|p| p.key.spec[2] = u32::MAX)),
        ("no sun samples", with(|p| p.key.spec[3] = 0)),
        ("sun samples beyond the bound", with(|p| p.key.spec[3] = atlas_globe::MAX_SUN_STEPS + 1)),
        ("an output mode that does not exist", with(|p| p.key.spec[4] = 3)),
        ("land that is 2", with(|p| p.key.spec[10] = 2)),
        ("ice that is 2", with(|p| p.key.spec[11] = 2)),
        ("a Moon that is 2", with(|p| (p.key.spec[14], p.push_len) = (2, 112))),
        ("a program with the Moon, and no word of where it is", with(|p| p.key.spec[14] = 1)),
        ("a Moon that gives no word of its light", with(|p| (p.key.spec[14], p.push_len) = (1, 96))),
        ("a Moon for a program without one", with(|p| p.push_len = 112)),
        ("planets that are 2", with(|p| (p.key.spec[15], p.key.spec[16], p.push_len) = (2, END, 128))),
        ("a program with planets, and no word of where they are", with(|p| (p.key.spec[15], p.key.spec[16]) = (1, END))),
        ("one that is told of the Moon only", with(|p| (p.key.spec[14], p.key.spec[15], p.key.spec[16], p.push_len) = (1, 1, END, 112))),
        ("a planet whose light never ends", with(|p| (p.key.spec[15], p.push_len) = (1, 128))),
        ("one whose light ends at no number", with(|p| (p.key.spec[15], p.key.spec[16], p.push_len) = (1, f32::NAN.to_bits(), 128))),
        ("one whose light ends before it begins", with(|p| (p.key.spec[15], p.key.spec[16], p.push_len) = (1, 1f32.to_bits(), 128))),
        ("stars that are 2", with(|p| (p.key.spec[15], p.key.spec[16], p.key.spec[17], p.push_len) = (1, END, 2, 128))),
        ("stars that are no points of light", with(|p| p.key.spec[17] = 1)),
        ("a table of the air that is 2", with(|p| p.key.spec[21] = 2)),
        ("a table of the air without any air", with(|p| (p.key.spec[0], p.key.spec[21]) = (0, 1))),
        ("a program that reads a table, in a frame without one", with(|p| p.key.spec[21] = 1)),
        // (This was "without a table of the air" until 2026-12-25. Since then an image needs none.)
        ("an aurora out of an image, in a frame without one", with(|p| (p.key.spec[5], p.key.spec[22]) = (0, 1))),
        ("one out of an image and another one", with(|p| (p.key.spec[5], p.key.spec[6], p.key.spec[22]) = (1, 4, 1))),
        ("both with a table", with(|p| (p.key.spec[5], p.key.spec[6], p.key.spec[21], p.key.spec[22]) = (1, 4, 1, 1))),
        ("the program that fills that image", with(|p| p.key = atlas_globe::aurora::FILLER)),
        ("something else to do with that image", with(|p| p.key.spec[22] = 3)),
        ("a surface of the ground that is 2", with(|p| p.key.spec[23] = 2)),
        ("a surface with land on it", with(|p| (p.key.spec[10], p.key.spec[23]) = (1, 1))),
        ("a surface with its air out of a table", with(|p| (p.key.spec[21], p.key.spec[23]) = (1, 1))),
        ("a program that reads a surface, in a frame without one", with(|p| p.key.spec[23] = 1)),
        ("what covers the ground that is 2", with(|p| p.key.spec[24] = 2)),
        ("a program that reads what covers the ground, in a frame without", with(|p| (p.key.spec[10], p.key.spec[24]) = (1, 1))),
        ("too few constants", with(|p| p.key.spec_len = 4)),
        ("too many constants", with(|p| p.key.spec_len = 6)),
        ("more constants than a key holds", with(|p| p.key.spec_len = 200)),
        ("program 0, which does not exist", with(|p| p.key.shader = 0)),
        ("program 999, which does not exist", with(|p| p.key.shader = 999)),
        ("no push constants", with(|p| p.push_len = 0)),
        ("a short push-constant block", with(|p| p.push_len = 76)),
        ("push constants that are not whole words", with(|p| p.push_len = 81)),
        ("a push-constant block larger than the program's", with(|p| p.push_len = 128)),
        ("a push-constant block beyond the packet", with(|p| p.push_len = 255)),
        ("six vertices", with(|p| p.vertex_count = 6)),
        ("no vertices", with(|p| p.vertex_count = 0)),
        ("a globe that begins where stars do", with(|p| p.first_vertex = 3)),
        ("two stars of a program without any", with(|p| (p.first_vertex, p.vertex_count) = (3, 6))),
    ];
    let mut refused = |what: &str, packet: DrawPacket| {
        // Alone, and behind a valid packet: nothing of such a frame may run.
        for behind_a_valid_one in [false, true] {
            let mut frame = Frame::new();
            frame.target = good.target;
            if behind_a_valid_one {
                frame.push(base).unwrap();
            }
            frame.push(packet).unwrap();
            let (result, issued) = traced(|| eng.render(&frame));
            assert!(matches!(result, Err(GpuError::InvalidArgument(_))), "{what}: {result:?}");
            assert!(issued.is_empty(), "{what} reached Vulkan: {issued:?}");
        }
    };
    for (what, packet) in broken {
        refused(what, packet);
    }
    // Every constant is a switch but for these, and a switch that is not off or on is refused
    // whatever else the packet says: with as many words as any program reads, and with points of
    // light or without. (The 24th, what covers the ground, is one: off and on are all that it can be, and on is refused in a frame
    // without, or without land. So is the 25th, photos of the ground, which is refused without a surface under them. The 19th says how wide the image of the ground's slopes is. An engine
    // takes none but that of its own: `relief_life.rs`. The 22nd is above.)
    let samples_and_the_output = [2, 3, 4, 6, 9, 16, 19, 22];
    assert_eq!(base.key.spec_len, 26, "is the new constant a switch?");
    for word in (0..26).filter(|word| !samples_and_the_output.contains(word)) {
        for (bytes, points) in [(80, 0), (112, 0), (128, 0), (80, 1), (112, 1), (128, 1)] {
            for value in [2, u32::MAX] {
                let mut packet = base;
                (packet.push_len, packet.key.spec[15], packet.key.spec[16]) = (bytes, points, END);
                packet.key.spec[word] = value;
                refused(&format!("constant {word} that is {value}, in a packet of {bytes} bytes"), packet);
            }
        }
    }

    // Nor may a frame have a table that nobody reads: something is wrong with its key then.
    let mut frame = stepped_frame(&v, Features::ALL, 5, SDR);
    frame.air = Some(atlas_globe::air::pack(v.camera.pos, v.sun_dir));
    let (result, issued) = traced(|| eng.render(&frame));
    assert!(matches!(result, Err(GpuError::InvalidArgument(_))) && issued.is_empty(), "{result:?}, {issued:?}");
    // Nor one for the light of the Moon and none for that of the sun.
    let mut frame = stepped_frame(&v, Features::ALL, 5, SDR);
    frame.moon_air = Some(atlas_globe::air::pack(v.camera.pos, v.sun_dir));
    let (result, issued) = traced(|| eng.render(&frame));
    assert!(matches!(result, Err(GpuError::InvalidArgument(_))) && issued.is_empty(), "{result:?}, {issued:?}");
    // And where there is one, no packet may want it and have no air to show.
    let mut frame = globe_frame(&v, Features::ALL.with(Features::AIR_TABLE), 1, SDR);
    let mut packet = frame.packets()[0];
    packet.key.spec[0] = 0;
    frame.push(packet).unwrap();
    let (result, issued) = traced(|| eng.render(&frame));
    assert!(matches!(result, Err(GpuError::InvalidArgument(_))) && issued.is_empty(), "{result:?}, {issued:?}");

    // Nor an image of an aurora that is not as large as it says, that takes no samples or more than
    // there may be, or that nobody reads.
    let lens = Place { height: 400.0e3, colat: 45.0, aside: 0.0, above: 0.0 }.view((v.width, v.height), 1.0e-3);
    let frame = globe_frame(&lens, NIGHT, 1, SDR);
    let aurora = frame.aurora.expect("a picture through such a lens has an image for its aurora");
    let [width, height] = atlas_globe::aurora::image_for(v.width, v.height);
    let samples = |samples: f32| {
        let mut other = aurora;
        other.push[7] = samples;
        Some(other)
    };
    let sized = |size: [u32; 2]| Some(AuroraDraw { size, ..aurora });
    let mut refused_with = |what: &str, change: &dyn Fn(&mut Frame)| {
        let mut frame = globe_frame(&lens, NIGHT, 1, SDR);
        change(&mut frame);
        let (result, issued) = traced(|| eng.render(&frame));
        assert!(matches!(result, Err(GpuError::InvalidArgument(_))), "{what}: {result:?}");
        assert!(issued.is_empty(), "{what} reached Vulkan: {issued:?}");
    };
    for (what, aurora) in [
        ("no image that it reads", None),
        ("an image without columns", sized([0, 1])),
        ("one without rows", sized([1, 0])),
        ("one that is too wide", sized([width + 1, 1])),
        ("one that is too high", sized([1, height + 1])),
        ("one that is as wide as a number can say", sized([u32::MAX; 2])),
        ("an aurora without samples", samples(0.0)),
        ("one with less than none", samples(-20.0)),
        ("one with more than there may be", samples(atlas_globe::MAX_AURORA_STEPS as f32 + 1.0)),
        ("one that never ends", samples(f32::INFINITY)),
        ("one with samples that are no number", samples(f32::NAN)),
    ] {
        refused_with(what, &|frame| frame.aurora = aurora);
    }
    refused_with("an image that nobody reads", &|frame| {
        let mut packet = frame.packets()[0];
        packet.key.spec[22] = 0;
        let (air, target) = (frame.air, frame.target);
        frame.reset();
        (frame.air, frame.aurora, frame.target) = (air, Some(aurora), target);
        frame.push(packet).unwrap();
    });
    refused_with("an image, and an aurora that a pixel works out besides", &|frame| {
        let mut packet = frame.packets()[0];
        (packet.key.spec[5], packet.key.spec[6]) = (1, 4);
        frame.push(packet).unwrap();
    });
    // (Until 2026-12-25 this was "an image and no table", and refused for want of one. An image needs none any more, but somebody to read it.)
    refused_with("an image and nothing else", &|frame| {
        let target = frame.target;
        frame.reset();
        (frame.aurora, frame.target) = (Some(aurora), target);
    });

    // The engine is unharmed: same frame, same picture, nothing created.
    let s = eng.render(&good).unwrap();
    assert_eq!(s.pipelines_created, 0);
    assert!(eng.pixels() == &before[..], "the picture changed after refused packets");
    assert_eq!(eng.gpu_stats(), settled);

    // What the part's own builder produces is accepted, for every setting.
    let table = Features::ALL.with(Features::AIR_TABLE);
    for features in [Features::NONE, Features::ATMOSPHERE, Features::GRATICULE, Features::ALL, table, Features::AIR_TABLE] {
        for tier in 0..=atlas_globe::MAX_TIER + 2 {
            for output in [OutputMode::LinearHdr, SDR, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
                let frame = globe_frame(&v, features, tier, output);
                assert_eq!(atlas_globe::check_packet(&frame.packets()[0]), Ok(()), "{features:?}, tier {tier}, {output:?}");
            }
        }
    }
}

#[test]
fn e2e_the_gpu_crate_refuses_what_vulkan_would_not_check() {
    let _gpu = gpu_lock();
    let lib = vulkan_library();
    let ((), issued) = traced(|| {
        let mut gpu = Gpu::new(lib.as_deref(), None).expect("Vulkan");
        let settled = gpu.stats();
        let (max, max_push) = (gpu.info().max_target_dimension, gpu.info().max_push_constants);
        let rgba = VK_FORMAT_R8G8B8A8_UNORM;
        let target = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
        let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;

        // Everything in this block is refused without a single Vulkan call:
        // these are the checks that need no driver.
        let ((), reached) = traced(|| {
            for not_a_format in [VK_FORMAT_UNDEFINED, 185, 999_999, u32::MAX] {
                assert!(!gpu.can_render_to(not_a_format), "format {not_a_format}");
                assert_eq!(gpu.check_image(16, 16, not_a_format, target), Err(atlas_gpu::GpuError::UnsupportedFormat(not_a_format)));
                assert!(gpu.create_image(16, 16, not_a_format, target).is_err(), "an image of format {not_a_format}");
                assert!(gpu.create_color_render_pass(not_a_format, PassEnd::CopySource).is_err(), "a pass of format {not_a_format}");
            }
            for (w, h) in [(0, 16), (16, 0), (max + 1, 16), (16, max + 1), (u32::MAX, u32::MAX)] {
                assert!(gpu.check_target_size(w, h).is_err(), "{w}x{h}");
                assert!(gpu.check_image(w, h, rgba, target).is_err(), "{w}x{h}");
                assert!(gpu.create_image(w, h, rgba, target).is_err(), "a {w}x{h} image");
            }
            for usage in [0, 0x8000_0000, target | 0x100, u32::MAX] {
                assert!(gpu.create_image(16, 16, rgba, usage).is_err(), "image usage {usage:#x}");
            }
            for (size, usage) in [(0, VK_BUFFER_USAGE_TRANSFER_DST_BIT), (16, 0), (16, 0x100), (16, u32::MAX)] {
                assert!(gpu.create_host_buffer(size, usage).is_err(), "a buffer of {size} bytes, usage {usage:#x}");
            }
            for (in_stages, bytes) in [(0, 80), (0x20, 80), (u32::MAX, 80), (stages, 0), (stages, 3), (stages, 81), (stages, max_push + 4)]
            {
                assert!(gpu.create_push_layout(in_stages, bytes).is_err(), "a layout for stages {in_stages:#x} with {bytes} bytes");
            }
            // What layers are drawn with.
            for not_a_format in [VK_FORMAT_UNDEFINED, 185, 999_999, u32::MAX] {
                for lines in [LineImage::None, LineImage::Two, LineImage::Four] {
                    let pass = gpu.create_masked_render_pass(not_a_format, PassEnd::CopySource, lines);
                    assert!(pass.is_err(), "a pass of format {not_a_format}, lines: {lines:?}");
                    let pass = gpu.create_deep_masked_render_pass(not_a_format, PassEnd::CopySource, lines);
                    assert!(pass.is_err(), "a pass with depth, of format {not_a_format}, lines: {lines:?}");
                }
                assert!(gpu.create_deep_render_pass(not_a_format, PassEnd::CopySource).is_err(), "one of format {not_a_format}");
                assert!(gpu.create_depth_images(16, 16, not_a_format).is_err(), "samples of format {not_a_format}");
            }
            for (w, h) in [(0, 16), (16, 0), (max + 1, 16), (16, max + 1), (u32::MAX, u32::MAX)] {
                for lines in [LineImage::None, LineImage::Two, LineImage::Four] {
                    assert!(gpu.create_mask_images(w, h, lines).is_err(), "a mask of {w}x{h}, lines: {lines:?}");
                }
                assert!(gpu.create_depth_images(w, h, rgba).is_err(), "samples of {w}x{h}");
                assert!(gpu.create_tables(w, h).is_err(), "tables of {w}x{h}");
            }
            for bytes in [0, 3, 81, max_push + 4] {
                for lines in [LineImage::None, LineImage::Two, LineImage::Four] {
                    assert!(gpu.create_bindings(bytes, lines, [false; 2]).is_err(), "bindings with {bytes} bytes, lines: {lines:?}");
                }
                assert!(gpu.create_word_bindings(bytes).is_err(), "bindings for words with {bytes} bytes");
            }
            assert!(gpu.create_word_buffer(&[]).is_err(), "no words");
            // (Zeros that nobody looks at take no memory.)
            let too_many = vec![0; gpu.info().max_storage_buffer as usize / 4 + 1];
            assert!(gpu.create_word_buffer(&too_many).is_err(), "{} words", too_many.len());
            assert!(gpu.loaded_layer_fns().is_none(), "commands that nobody has needed yet");
            // Presentation, on a device that was opened without a surface.
            assert!(gpu.surface_capabilities().is_err());
            assert!(gpu.surface_formats(&mut [VkSurfaceFormatKHR { format: 0, colorSpace: 0 }; 4]).is_err());
            assert!(gpu.surface_present_modes(&mut [0; 4]).is_err());
            assert!(gpu.swapchain_fns().is_none());
        });
        assert!(reached.is_empty(), "refused arguments reached Vulkan: {reached:?}");

        // These need the device's answer: a query, then a refusal. Nothing is created.
        let ((), reached) = traced(|| {
            assert!(gpu.create_color_render_pass(rgba, PassEnd::Present).is_err(), "a presenting pass without a surface");
            assert!(gpu.create_deep_render_pass(rgba, PassEnd::Present).is_err(), "one with depth");
            for lines in [LineImage::None, LineImage::Two, LineImage::Four] {
                let pass = gpu.create_masked_render_pass(rgba, PassEnd::Present, lines);
                assert!(pass.is_err(), "a presenting pass without a surface, lines: {lines:?}");
                let pass = gpu.create_deep_masked_render_pass(rgba, PassEnd::Present, lines);
                assert!(pass.is_err(), "one with depth, lines: {lines:?}");
            }
        });
        assert!(reached.iter().all(|(name, _)| name.starts_with("vkGetPhysicalDevice")), "{reached:?}");
        assert_eq!(gpu.stats(), settled, "a refused request left something behind");
    });
    // The device itself came and went, with nothing in between.
    for (create, destroy) in [("vkCreateInstance", "vkDestroyInstance"), ("vkCreateDevice", "vkDestroyDevice")] {
        assert_eq!((count(&issued, create), count(&issued, destroy)), (1, 1), "{create} / {destroy}");
    }
    for (name, _) in &issued {
        let creates = name.starts_with("vkCreate") || name.starts_with("vkAllocate");
        assert!(!creates || *name == "vkCreateInstance" || *name == "vkCreateDevice", "{name}: a refused request created something");
    }
}

fn root() -> PathBuf {
    e2e::source::root()
}

/// A source file without its `//` comments. (None of the files read here has
/// `//` inside a string literal.)
fn code_of(path: &str) -> String {
    let text = std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    text.lines().map(|line| line.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n")
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c| !is_ident(c)).any(|token| token == word)
}

struct PublicFn {
    name: String,
    is_unsafe: bool,
    params: String,
}

/// Every `pub fn` of `code`, with its parameter list.
fn public_fns(code: &str) -> Vec<PublicFn> {
    let mut out = Vec::new();
    let mut rest = code;
    while let Some(at) = rest.find("pub ") {
        rest = &rest[at + 4..];
        let mut head = rest.trim_start();
        let mut is_unsafe = false;
        loop {
            if let Some(r) = head.strip_prefix("const ") {
                head = r.trim_start();
            } else if let Some(r) = head.strip_prefix("unsafe ") {
                is_unsafe = true;
                head = r.trim_start();
            } else {
                break;
            }
        }
        let Some(signature) = head.strip_prefix("fn ") else { continue };
        let open = signature.find('(').expect("a parameter list");
        let name: String = signature[..open].chars().take_while(|c| is_ident(*c)).collect();
        let mut depth = 0;
        let mut close = open;
        for (i, c) in signature[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = open + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        out.push(PublicFn { name, is_unsafe, params: signature[open + 1..close].to_string() });
    }
    out
}

/// Every `pub struct Name { .. }` of `code`, with its body.
fn public_structs(code: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = code;
    while let Some(at) = rest.find("pub struct ") {
        rest = &rest[at + "pub struct ".len()..];
        let name: String = rest.chars().take_while(|c| is_ident(*c)).collect();
        let end_of_item = rest.find([';', '{']).expect("a struct body");
        if rest[end_of_item..].starts_with('{') {
            let close = end_of_item + rest[end_of_item..].find('}').expect("end of struct");
            out.push((name, rest[end_of_item + 1..close].to_string()));
        }
    }
    out
}

/// The Vulkan handle types, from the two macro invocations that declare them.
fn handle_types(vk: &str) -> Vec<String> {
    let mut out = Vec::new();
    for invocation in ["\ndispatchable!(", "\nnon_dispatchable!("] {
        let start = vk.find(invocation).expect("the handle declarations of atlas_vk") + invocation.len();
        let end = start + vk[start..].find(')').expect("end of the handle list");
        out.extend(vk[start..end].split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from));
    }
    out
}

/// Safe functions of `atlas_gpu` whose data the driver trusts blindly even
/// though no handle or pointer is involved (SPIR-V is not validated).
/// It goes into the driver with the pipeline that is made of it, and by no
/// other way.
const TRUSTS_ITS_DATA: [&str; 5] =
    ["create_screen_pipeline", "create_count_pipeline", "create_cover_pipeline", "create_line_pipeline", "create_over_pipeline"];

/// The functions that take words which are no program: they copy them. (Whoever draws with the meshes of buildings has to see
/// to it that the numbers in there are such as there are corners for, and to draw is `unsafe`.)
const TAKES_WORDS: [&str; 2] = ["create_word_buffer", "create_mesh_buffer"];

#[test]
fn e2e_raw_handles_enter_the_gpu_crate_only_through_unsafe_functions() {
    let handles = handle_types(&code_of("crates/atlas_vk/src/lib.rs"));
    assert!(handles.len() >= 15 && handles.iter().any(|h| h == "VkImage"), "handle discovery is broken: {handles:?}");
    let files = e2e::source::files(&root(), &|file| file.starts_with("crates/atlas_gpu/src/") && file.ends_with(".rs"));
    assert!(files.len() >= 2, "file discovery is broken: {files:?}");
    let gpu = files.iter().map(|file| code_of(file)).collect::<Vec<_>>().join("\n");

    // Whatever carries a raw handle or pointer: the handle types, and this
    // crate's structures with one in a public field, or with another such structure.
    let structs = public_structs(&gpu);
    let mut carriers = handles.clone();
    loop {
        let is_raw = |text: &str| text.contains("*const") || text.contains("*mut") || carriers.iter().any(|c| has_word(text, c));
        let carries = |body: &str| body.lines().any(|field| field.trim_start().starts_with("pub ") && is_raw(field));
        let more: Vec<String> =
            structs.iter().filter(|(name, body)| !carriers.contains(name) && carries(body)).map(|(name, _)| name.clone()).collect();
        if more.is_empty() {
            break;
        }
        carriers.extend(more);
    }
    for expected in ["Image", "HostBuffer", "ScreenPipelineDesc", "MaskImages", "DepthImages", "Bindings"] {
        assert!(carriers.iter().any(|c| c == expected), "structure discovery is broken: {expected} is not seen as carrying handles");
    }

    let fns = public_fns(&gpu);
    assert!(fns.len() >= 40, "function discovery is broken: {} public functions", fns.len());
    for f in &fns {
        let trusts_the_caller = f.params.contains("*const")
            || f.params.contains("*mut")
            || carriers.iter().any(|c| has_word(&f.params, c))
            || TRUSTS_ITS_DATA.contains(&f.name.as_str())
            || (f.params.contains("&[u32]") && !TAKES_WORDS.contains(&f.name.as_str()));
        assert!(
            !trusts_the_caller || f.is_unsafe,
            "atlas_gpu::{}({}) is a safe function, but Vulkan trusts what it is given: a stale, foreign or doubly \
             destroyed handle is undefined behaviour that safe code could then reach. Make it `unsafe` with a \
             `# Safety` section, or take validated plain data.",
            f.name,
            f.params.split_whitespace().collect::<Vec<_>>().join(" ")
        );
    }
    // The scan sees the functions this is about.
    for name in ["destroy_image", "destroy_host_buffer", "destroy_pipeline", "create_framebuffer"] {
        assert!(fns.iter().any(|f| f.name == name && f.is_unsafe), "{name} should be found, and unsafe");
    }
    assert!(!fns.iter().any(|f| f.params.contains("spirv")), "a second way for SPIR-V into the driver");
    for name in TRUSTS_ITS_DATA.iter().chain(&["bind", "destroy_bindings", "destroy_mask_images", "create_masked_framebuffer"]) {
        assert!(fns.iter().any(|f| f.name == *name && f.is_unsafe), "{name} should be found, and unsafe");
    }
    for name in ["destroy_depth_images", "create_deep_framebuffer", "create_standing_pipeline"] {
        assert!(fns.iter().any(|f| f.name == name && f.is_unsafe), "{name} should be found, and unsafe");
    }
    for name in ["check_depth", "create_depth_images", "create_deep_render_pass", "create_deep_masked_render_pass"] {
        assert!(fns.iter().any(|f| f.name == name && !f.is_unsafe), "{name} should be found, and safe");
    }
    for name in ["create_screen_pipeline", "create_swapchain", "swapchain_images", "metal", "android"] {
        assert!(fns.iter().any(|f| f.name == name && f.is_unsafe), "{name} should be found, and unsafe");
    }
    let [words, meshes] = TAKES_WORDS;
    for name in [words, meshes, "create_mask_images", "create_masked_render_pass", "create_bindings", "create_word_bindings"] {
        assert!(fns.iter().any(|f| f.name == name && !f.is_unsafe), "{name} should be found, and safe");
    }
    for name in ["create_image", "check_image", "create_host_buffer", "create_push_layout", "wait_idle", "stats"] {
        assert!(fns.iter().any(|f| f.name == name && !f.is_unsafe), "{name} should be found, and safe");
    }

    // And nobody can swap a handle under the safe functions: `Gpu` has no
    // public field.
    let (_, body) = structs.iter().find(|(name, _)| name == "Gpu").expect("struct Gpu");
    assert!(body.lines().count() >= 10, "struct discovery is broken");
    let public: Vec<&str> = body.lines().map(str::trim).filter(|field| field.starts_with("pub ")).collect();
    assert!(public.is_empty(), "Gpu has public fields: {public:?}");
}

#[test]
fn e2e_call_tracing_is_asked_for_by_the_tests_only() {
    let mut manifests = vec!["Cargo.toml".to_string(), "xtask/Cargo.toml".to_string()];
    for dir in ["crates", "tests"] {
        for entry in std::fs::read_dir(root().join(dir)).expect(dir).filter_map(Result::ok) {
            if entry.path().join("Cargo.toml").exists() {
                manifests.push(format!("{dir}/{}/Cargo.toml", entry.file_name().to_string_lossy()));
            }
        }
    }
    manifests.sort();
    assert!(manifests.len() >= 12, "manifest discovery is broken: {manifests:?}");

    let mut asked_for_by = Vec::new();
    for manifest in &manifests {
        let text = std::fs::read_to_string(root().join(manifest)).expect(manifest);
        let mut section = String::new();
        for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
            if line.starts_with('[') {
                section = line.to_string();
            } else if line.contains("trace") {
                if section == "[features]" {
                    // A crate may offer the feature; it may not switch it on.
                    assert!(line.starts_with("trace"), "{manifest}: `{line}` switches call tracing on");
                } else {
                    asked_for_by.push(manifest.as_str());
                }
            }
        }
    }
    asked_for_by.dedup();
    assert_eq!(asked_for_by, ["tests/e2e/Cargo.toml"], "only the edge-to-edge tests may be built with call tracing");
    // This test binary is such a build, or the tests above measured nothing.
    const { assert!(atlas_engine::CALL_TRACING) };
}
