//! The order in which Vulkan objects are used: semaphores, fences, command
//! buffers, and objects destroyed while the GPU may be using them.
//!
//! A validation layer is not at hand everywhere (`xtask validate`), and a CPU
//! driver forgives every mistake of this kind, so the tests watch the calls
//! themselves (`atlas_vk::trace::order`). Every test that holds the GPU lock
//! is checked this way. The first test here drives the engine through the
//! sequences in which frame slots, swapchain images and evicted objects drift
//! apart; the others make sure that the watch notices what it is there for,
//! and nothing else.

#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::order::{self, Semaphore, Watch};
use atlas_engine::{Engine, FRAMES_IN_FLIGHT, MAX_PIPELINES, Settings};
use atlas_frame::{Features, Frame, OutputMode};
use atlas_math::DVec3;
use e2e::land::{World, land_frame};
use e2e::{decode_rgb8, engine, globe_frame, gpu_lock, orbit_view, stepped_frame, surface_engine, window_with_a_size_of_its_own};

const SDR: OutputMode = OutputMode::SdrSrgb;

#[test]
fn e2e_presented_frames_follow_the_order_rules() {
    let _gpu = gpu_lock();
    let _window = window_with_a_size_of_its_own();
    // With a display that keeps the image it shows, the images take turns.
    let _display = order::hold_shown_images();
    let mut eng = surface_engine(640, 360, SDR);
    order::take_images_acquired();
    let (w, h) = eng.size();
    let v = orbit_view(20.0, 10.0, 2.0, 45.0, w, h, DVec3::new(1.0, 0.2, 0.3));
    let good = globe_frame(&v, Features::NONE, 0, SDR);
    let mut other_size = globe_frame(&v, Features::NONE, 0, SDR);
    other_size.target.width += 1;

    let mut presents = 0;
    let mut show = |eng: &mut Engine, frame: &Frame, expected: u32, what: &str| {
        let stats = eng.render(frame).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(stats.presents, expected, "{what}");
        assert_eq!(order::take_violations(), Vec::<String>::new(), "{what}, after {presents} presents");
        presents += stats.presents;
    };
    for round in 0..4u32 {
        for _ in 0..FRAMES_IN_FLIGHT as u32 + 1 + round {
            show(&mut eng, &good, 1, "a steady frame");
        }
        // A frame that is skipped uses up a frame slot but no image, so the
        // frames after it pair slots and images the other way round.
        show(&mut eng, &other_size, 0, "a frame built for another size");
        for _ in 0..3 {
            show(&mut eng, &good, 1, "a frame after a skipped one");
        }
        assert!(eng.capture_next_frame());
        show(&mut eng, &good, 1, "a captured frame");
        show(&mut eng, &good, 1, "a frame after a capture");
        // Evict every program while frames are in flight.
        for k in 0..MAX_PIPELINES as u32 + 2 {
            show(&mut eng, &stepped_frame(&v, Features::NONE, 100 * (round + 1) + k, SDR), 1, "a frame with a new program");
        }
        eng.resize(640 + round, 360).expect("resize");
        show(&mut eng, &good, 1, "a frame after a rebuild");
    }
    let images = order::take_images_acquired();
    assert!(images.count_ones() >= 2, "only one swapchain image was ever used ({images:#b}): nothing can drift apart");
    drop(eng);
    assert_eq!(order::take_violations(), Vec::<String>::new(), "tearing down with frames in flight");
}

/// A driver that shows every frame at once uses one swapchain image for ever.
/// Here the images take turns, and each must carry the picture that was drawn,
/// not the one before it and not another image's.
#[test]
fn e2e_every_swapchain_image_carries_its_own_frame() {
    let _gpu = gpu_lock();
    let _display = order::hold_shown_images();
    let eng = surface_engine(640, 360, SDR);
    let (w, h) = eng.size();
    let sun = DVec3::new(1.0, 0.2, 0.3);
    // Three pictures in turn on two or more images: every image gets each.
    let frames = [20.0, 35.0, 50.0].map(|fov| globe_frame(&orbit_view(20.0, 10.0, 2.0, fov, w, h, sun), Features::GRATICULE, 0, SDR));
    images_take_turns(eng, engine(w, h, SDR), &frames);
}

/// The same with land, which goes to the image through a pass and a framebuffer of its own.
#[test]
fn e2e_every_swapchain_image_carries_its_own_land() {
    let _gpu = gpu_lock();
    let _display = order::hold_shown_images();
    let mut eng = surface_engine(320, 200, SDR);
    let (w, h) = eng.size();
    let mut offscreen = engine(w, h, SDR);
    let world = World::shipped();
    for engine in [&mut eng, &mut offscreen] {
        engine.set_land(Some(&world.corners)).expect("land");
    }
    let sun = DVec3::new(0.5, 0.2, 1.0);
    let settings = Settings { features: Features::GRATICULE.with(Features::LAND), tier: 0, output: SDR };
    let frames = [20.0, 35.0, 50.0].map(|fov| land_frame(&orbit_view(60.0, 10.0, 2.0, fov, w, h, sun), Some(world), settings));
    assert!(frames.iter().all(|frame| !frame.tiles().is_empty()), "no land in the pictures");
    images_take_turns(eng, offscreen, &frames);
}

fn images_take_turns(mut eng: Engine, mut offscreen: Engine, frames: &[Frame; 3]) {
    let expected = frames.each_ref().map(|f| {
        offscreen.render(f).expect("offscreen");
        decode_rgb8(offscreen.pixel_layout(), offscreen.pixels())
    });
    assert!(expected[0] != expected[1] && expected[1] != expected[2], "the pictures must differ");
    order::take_images_acquired();
    let mut seen = 0;
    for n in 0..9 {
        assert!(eng.capture_next_frame());
        assert_eq!(eng.render(&frames[n % 3]).expect("render").presents, 1);
        let image = order::take_images_acquired();
        seen |= image;
        let shown = decode_rgb8(eng.pixel_layout(), eng.pixels());
        assert!(shown == expected[n % 3], "frame {n}, swapchain image mask {image:#b}: not the picture that was drawn");
    }
    assert!(seen.count_ones() >= 2, "only one swapchain image was ever used ({seen:#b})");
}

// Handles of an imaginary application with two frame slots and one swapchain.
const DEVICE: u64 = 1;
const QUEUE: u64 = 2;
const CHAIN: u64 = 3;
const PIPELINE: u64 = 4;
const COMMANDS: [u64; 2] = [10, 11];
const FENCES: [u64; 2] = [20, 21];
const ACQUIRED: [u64; 2] = [30, 31];
const RENDERED: [u64; 3] = [40, 41, 42];

fn app() -> Watch {
    let mut w = Watch::default();
    w.queue_of(DEVICE, QUEUE);
    w
}

fn wait_for_slot(w: &mut Watch, slot: usize) {
    w.wait(FENCES[slot]);
    w.passed(FENCES[slot]);
    w.reset(FENCES[slot]);
}

fn acquire(w: &mut Watch, slot: usize, image: u32) {
    w.acquire(ACQUIRED[slot]);
    w.acquired(CHAIN, image, ACQUIRED[slot]);
}

fn draw(w: &mut Watch, slot: usize, rendered: u64) {
    w.begin(COMMANDS[slot]);
    w.uses(COMMANDS[slot], "pipeline", PIPELINE);
    w.end(COMMANDS[slot]);
    w.submit(&[COMMANDS[slot]], &[ACQUIRED[slot]], &[rendered], FENCES[slot]);
    w.submitted(QUEUE, &[COMMANDS[slot]], &[ACQUIRED[slot]], &[rendered], FENCES[slot]);
}

fn present(w: &mut Watch, image: u32, rendered: u64) {
    w.present(CHAIN, image, &[rendered]);
    w.presented(QUEUE, CHAIN, image, &[rendered]);
}

/// A correct frame, with the semaphore that goes with the image.
fn frame(w: &mut Watch, slot: usize, image: u32) {
    acquire(w, slot, image);
    draw(w, slot, RENDERED[image as usize]);
    present(w, image, RENDERED[image as usize]);
}

#[test]
fn e2e_order_watch_accepts_correct_use() {
    let mut w = app();
    // Three images for two slots, images coming back in changing order.
    for (n, image) in [0u32, 1, 2, 0, 2, 1, 0, 1, 2, 2, 0].into_iter().enumerate() {
        let slot = n % 2;
        if n >= 2 {
            wait_for_slot(&mut w, slot);
        }
        frame(&mut w, slot, image);
        assert_eq!(w.semaphore(RENDERED[image as usize]), Semaphore::AwaitedByPresent);
    }
    // A timed-out wait changes nothing; the one that succeeds frees the slot.
    w.wait(FENCES[1]);
    assert_eq!(w.semaphore(ACQUIRED[1]), Semaphore::AwaitedBySubmit);
    w.passed(FENCES[1]);
    assert_eq!(w.semaphore(ACQUIRED[1]), Semaphore::Free);
    // Then everything is torn down, after waiting for the device.
    w.idle(DEVICE);
    w.destroy("pipeline", PIPELINE);
    w.destroy_swapchain(CHAIN);
    for s in ACQUIRED.into_iter().chain(RENDERED) {
        assert_eq!(w.semaphore(s), Semaphore::Free);
        w.destroy_semaphore(s);
    }
    for f in FENCES {
        w.destroy_fence(f);
    }
    assert_eq!(w.take_violations(), Vec::<String>::new());
}

#[test]
fn e2e_order_watch_notices_each_misuse() {
    type Misuse = fn(&mut Watch);
    let cases: [(&str, Misuse, &str); 17] = [
        (
            // The mistake this watch was written for: with one semaphore per
            // frame slot, the slot comes round while the display may still be
            // waiting for the present that used it.
            "a present's semaphore signalled again before its image came back",
            |w| {
                acquire(w, 0, 0);
                draw(w, 0, RENDERED[0]);
                present(w, 0, RENDERED[0]);
                wait_for_slot(w, 0);
                acquire(w, 0, 1);
                draw(w, 0, RENDERED[0]);
            },
            "vkQueueSubmit signals a semaphore that is not free: AwaitedByPresent",
        ),
        (
            "an acquire semaphore reused before its frame was waited for",
            |w| {
                frame(w, 0, 0);
                acquire(w, 0, 1);
            },
            "vkAcquireNextImageKHR signals a semaphore that is not free: AwaitedBySubmit",
        ),
        (
            "a command buffer recorded over in flight",
            |w| {
                frame(w, 0, 0);
                w.begin(COMMANDS[0]);
            },
            "vkBeginCommandBuffer records over a command buffer in flight",
        ),
        (
            "a command buffer submitted twice",
            |w| {
                frame(w, 0, 0);
                w.submit(&[COMMANDS[0]], &[], &[], 0);
            },
            "vkQueueSubmit is given a command buffer that is in flight",
        ),
        (
            "a command buffer submitted while it is being recorded",
            |w| {
                w.begin(COMMANDS[0]);
                w.submit(&[COMMANDS[0]], &[], &[], FENCES[0]);
            },
            "vkQueueSubmit is given a command buffer that is not recorded",
        ),
        (
            "a submission that waits for nothing's signal",
            |w| {
                w.begin(COMMANDS[0]);
                w.end(COMMANDS[0]);
                w.submit(&[COMMANDS[0]], &[ACQUIRED[0]], &[], FENCES[0]);
            },
            "vkQueueSubmit waits for a semaphore that nothing signals: Free",
        ),
        (
            "a fence handed over twice",
            |w| {
                frame(w, 0, 0);
                w.submit(&[], &[], &[], FENCES[0]);
            },
            "vkQueueSubmit is given a fence that is in use",
        ),
        (
            "a fence handed over without a reset",
            |w| {
                frame(w, 0, 0);
                w.passed(FENCES[0]);
                w.submit(&[], &[], &[], FENCES[0]);
            },
            "vkQueueSubmit is given a fence that was not reset",
        ),
        (
            "a fence reset while in use",
            |w| {
                frame(w, 0, 0);
                w.reset(FENCES[0]);
            },
            "vkResetFences resets a fence that is in use",
        ),
        ("a wait that can never end", |w| w.wait(FENCES[0]), "vkWaitForFences waits for a fence that nothing signals"),
        (
            "a present whose semaphore no submission signals",
            |w| {
                acquire(w, 0, 0);
                w.present(CHAIN, 0, &[RENDERED[0]]);
            },
            "vkQueuePresentKHR waits for a semaphore that no submission signals: Free",
        ),
        (
            "an image presented twice",
            |w| {
                frame(w, 0, 0);
                w.present(CHAIN, 0, &[]);
            },
            "vkQueuePresentKHR presents image 0, which was not acquired",
        ),
        (
            "a pipeline destroyed in flight",
            |w| {
                frame(w, 0, 0);
                w.destroy("pipeline", PIPELINE);
            },
            "a pipeline is destroyed while a frame in flight uses it",
        ),
        (
            "a semaphore destroyed while the display may wait for it",
            |w| {
                frame(w, 0, 0);
                w.passed(FENCES[0]);
                w.destroy_semaphore(RENDERED[0]);
            },
            "a semaphore is destroyed while in use: AwaitedByPresent",
        ),
        (
            "a semaphore destroyed before its submission has finished",
            |w| {
                acquire(w, 0, 0);
                draw(w, 0, RENDERED[0]);
                w.destroy_semaphore(RENDERED[0]);
            },
            "a semaphore is destroyed while in use: SignalledBySubmit",
        ),
        (
            "a fence destroyed while in use",
            |w| {
                frame(w, 0, 0);
                w.destroy_fence(FENCES[0]);
            },
            "a fence is destroyed while in use",
        ),
        (
            // Waiting for one device says nothing about another.
            "the wrong device waited for",
            |w| {
                frame(w, 0, 0);
                w.idle(DEVICE + 100);
                w.begin(COMMANDS[0]);
            },
            "vkBeginCommandBuffer records over a command buffer in flight",
        ),
    ];
    for (what, misuse, expected) in cases {
        let mut w = app();
        misuse(&mut w);
        assert_eq!(w.take_violations(), [expected], "{what}");
    }
}

#[test]
fn e2e_order_watch_follows_command_buffers_pools_and_swapchains() {
    type Misuse = fn(&mut Watch);
    let cases: [(&str, Misuse, &str); 9] = [
        (
            "a command buffer recorded for one submission, submitted again",
            |w| {
                w.begin_once(COMMANDS[0]);
                w.end(COMMANDS[0]);
                w.submit(&[COMMANDS[0]], &[], &[], FENCES[0]);
                w.submitted(QUEUE, &[COMMANDS[0]], &[], &[], FENCES[0]);
                wait_for_slot(w, 0);
                w.submit(&[COMMANDS[0]], &[], &[], FENCES[0]);
            },
            "vkQueueSubmit is given a command buffer that is not recorded",
        ),
        (
            "recording begun twice",
            |w| {
                w.begin(COMMANDS[0]);
                w.begin(COMMANDS[0]);
            },
            "vkBeginCommandBuffer is called twice without vkEndCommandBuffer",
        ),
        ("recording ended that never began", |w| w.end(COMMANDS[0]), "vkEndCommandBuffer without vkBeginCommandBuffer"),
        (
            "a pool destroyed with its commands in flight",
            |w| {
                w.allocated(50, COMMANDS[0]);
                frame(w, 0, 0);
                w.destroy_pool(50);
            },
            "a command pool is destroyed while its commands are in flight",
        ),
        (
            "an image view destroyed under a frame",
            |w| {
                w.framebuffer_of(60, 61);
                w.begin(COMMANDS[0]);
                w.uses(COMMANDS[0], "framebuffer", 60);
                w.end(COMMANDS[0]);
                w.submit(&[COMMANDS[0]], &[], &[], FENCES[0]);
                w.submitted(QUEUE, &[COMMANDS[0]], &[], &[], FENCES[0]);
                w.destroy_view(61);
            },
            "an image view is destroyed while a frame in flight draws to it",
        ),
        (
            "a swapchain destroyed under a frame",
            |w| {
                acquire(w, 0, 0);
                draw(w, 0, RENDERED[0]);
                w.destroy_swapchain(CHAIN);
            },
            "a swapchain is destroyed while a frame in flight draws to it",
        ),
        (
            "a swapchain destroyed with a present on its way",
            |w| {
                frame(w, 0, 0);
                w.passed(FENCES[0]);
                w.destroy_swapchain(CHAIN);
            },
            "a swapchain is destroyed while an image of it may still be on its way to the display",
        ),
        (
            "a device destroyed at work",
            |w| {
                frame(w, 0, 0);
                w.device_destroyed(DEVICE);
            },
            "a device is destroyed while it is working",
        ),
        (
            // The next device may get the same handles and must start clean.
            "a queue taken over by another device",
            |w| {
                w.device_destroyed(DEVICE);
                for device in 100..120 {
                    w.queue_of(device, QUEUE);
                    frame(w, 0, 0);
                    w.idle(device);
                    w.reset(FENCES[0]);
                    w.device_destroyed(device);
                }
                w.reset(FENCES[1]);
                w.wait(FENCES[1]);
            },
            "vkWaitForFences waits for a fence that nothing signals",
        ),
    ];
    for (what, misuse, expected) in cases {
        let mut w = app();
        misuse(&mut w);
        assert_eq!(w.take_violations(), [expected], "{what}");
    }
}
