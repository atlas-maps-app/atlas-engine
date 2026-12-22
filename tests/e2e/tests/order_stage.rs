//! The order watch between the engine and the driver.
//!
//! `order.rs` tests the watch's rules by telling it about calls. Here the calls
//! are made: through the functions that stand in front of the driver, which have
//! to notice every one of them, read the right argument, and believe the right
//! results. A correct engine cannot show that, so the calls are made on a stage
//! (`atlas_vk::trace::stage`), with a driver that does nothing.
//!
//! In a file of its own because a process can only have one driver.

#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, answer};
use atlas_engine::vulkan_trace::order;
use atlas_engine::vulkan_trace::stage::Stage;
use atlas_vk::*;
use e2e::gpu_lock;

const POOL: u64 = 2;
const COMMANDS: u64 = 3;
const VIEW: u64 = 4;
const FRAMEBUFFER: u64 = 5;
const PASS: u64 = 6;
const PIPELINE: u64 = 7;
const IMAGE: u64 = 8;
const BUFFER: u64 = 9;
const ACQUIRED: u64 = 10;
const RENDERED: u64 = 11;
const FENCE: u64 = 12;
const SWAPCHAIN: u64 = 13;
const OTHER_FENCE: u64 = 14;

/// How the engine records: for one submission.
const ONCE: VkFlags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;

/// Records a command buffer that uses one object of every kind.
fn record(s: &Stage, flags: VkFlags) {
    s.begin(COMMANDS, flags);
    s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
    s.bind_pipeline(COMMANDS, PIPELINE);
    s.copy(COMMANDS, IMAGE, BUFFER);
    s.end(COMMANDS);
}

/// A frame drawn into image 0 and handed to the queue; it is in flight now.
fn frame_in_flight(s: &Stage) {
    s.allocate(POOL, COMMANDS);
    s.create_framebuffer(FRAMEBUFFER, VIEW);
    s.acquire(SWAPCHAIN, 0, ACQUIRED);
    record(s, ONCE);
    s.submit(COMMANDS, Some(ACQUIRED), Some(RENDERED), FENCE);
}

/// Everything that frame uses, and what is said if it is destroyed too early.
type Destroy = fn(&Stage);
const DESTROYED: [(Destroy, &str); 11] = [
    (|s| s.destroy_pipeline(PIPELINE), "a pipeline is destroyed while a frame in flight uses it"),
    (|s| s.destroy_render_pass(PASS), "a render pass is destroyed while a frame in flight uses it"),
    // (The view first: without its framebuffer nobody could tell what it was for.)
    (|s| s.destroy_image_view(VIEW), "an image view is destroyed while a frame in flight draws to it"),
    (|s| s.destroy_framebuffer(FRAMEBUFFER), "a framebuffer is destroyed while a frame in flight uses it"),
    (|s| s.destroy_image(IMAGE), "a image is destroyed while a frame in flight uses it"),
    (|s| s.destroy_buffer(BUFFER), "a buffer is destroyed while a frame in flight uses it"),
    (|s| s.destroy_command_pool(POOL), "a command pool is destroyed while its commands are in flight"),
    (|s| s.destroy_fence(FENCE), "a fence is destroyed while in use"),
    (|s| s.destroy_swapchain(SWAPCHAIN), "a swapchain is destroyed while a frame in flight draws to it"),
    (|s| s.destroy_semaphore(ACQUIRED), "a semaphore is destroyed while in use: AwaitedBySubmit"),
    (|s| s.destroy_semaphore(RENDERED), "a semaphore is destroyed while in use: SignalledBySubmit"),
];

/// What the watch has to say about the calls `f` makes.
fn said(f: impl FnOnce(&Stage)) -> Vec<String> {
    f(&Stage::new());
    order::take_violations()
}

const NOTHING: [&str; 0] = [];

fn driver_says(command: &'static str, result: VkResult) -> Answer {
    Answer { command, after: 0, times: 1, result, done: true }
}

#[test]
fn e2e_every_object_destroyed_in_flight_is_noticed() {
    let _gpu = gpu_lock();
    for (destroy, complaint) in DESTROYED {
        // Too early; and in time, whichever way the end of the frame is learnt.
        let early = said(|s| {
            frame_in_flight(s);
            destroy(s);
        });
        assert_eq!(early, [complaint]);
        let waited = said(|s| {
            frame_in_flight(s);
            s.wait(&[FENCE], true);
            destroy(s);
        });
        assert_eq!(waited, NOTHING, "after a wait for the fence, not: {complaint}");
        let idle = said(|s| {
            frame_in_flight(s);
            s.wait_idle();
            destroy(s);
        });
        assert_eq!(idle, NOTHING, "with the device idle, not: {complaint}");
    }
}

/// The driver's answer decides whether a frame is over.
#[test]
fn e2e_only_a_wait_that_succeeded_ends_a_frame() {
    let _gpu = gpu_lock();
    let all: Vec<&str> = DESTROYED.iter().map(|(_, complaint)| *complaint).collect();
    let destroy_all = |s: &Stage| DESTROYED.iter().for_each(|(destroy, _)| destroy(s));
    for (result, over) in [
        (VK_SUCCESS, true),
        // A lost device works on nothing any more.
        (VK_ERROR_DEVICE_LOST, true),
        (VK_TIMEOUT, false),
        (VK_ERROR_OUT_OF_HOST_MEMORY, false),
    ] {
        let expected = if over { &[][..] } else { &all[..] };
        let waited = said(|s| {
            frame_in_flight(s);
            let _answer = answer(&[driver_says("vkWaitForFences", result)]);
            assert_eq!(s.wait(&[FENCE], true), result);
            destroy_all(s);
        });
        assert_eq!(waited, expected, "vkWaitForFences: {result}");
        let idle = said(|s| {
            frame_in_flight(s);
            let _answer = answer(&[driver_says("vkDeviceWaitIdle", result)]);
            assert_eq!(s.wait_idle(), result);
            destroy_all(s);
        });
        assert_eq!(idle, expected, "vkDeviceWaitIdle: {result}");
    }
    // One of two fences was signalled: nobody knows which.
    let any = |all| {
        said(|s| {
            record(s, 0);
            s.submit(COMMANDS, None, None, FENCE);
            s.begin(COMMANDS + 100, 0);
            s.end(COMMANDS + 100);
            s.submit(COMMANDS + 100, None, None, OTHER_FENCE);
            s.wait(&[FENCE, OTHER_FENCE], all);
            s.destroy_pipeline(PIPELINE);
        })
    };
    assert_eq!(any(true), NOTHING);
    assert_eq!(any(false), ["a pipeline is destroyed while a frame in flight uses it"]);
}

/// Work the driver refused is not in flight, and signals nothing.
#[test]
fn e2e_calls_that_failed_did_not_happen() {
    let _gpu = gpu_lock();
    let refused = said(|s| {
        let _answer = answer(&[driver_says("vkQueueSubmit", VK_ERROR_OUT_OF_DEVICE_MEMORY)]);
        frame_in_flight(s);
        // The semaphore of the image is still signalled, nothing else is used.
        DESTROYED.iter().for_each(|(destroy, _)| destroy(s));
    });
    assert_eq!(refused, NOTHING);
    let not_recorded = said(|s| {
        let _answer = answer(&[driver_says("vkEndCommandBuffer", VK_ERROR_OUT_OF_HOST_MEMORY)]);
        record(s, 0);
        s.submit(COMMANDS, None, None, FENCE);
    });
    assert_eq!(not_recorded, ["vkQueueSubmit is given a command buffer that is not recorded"]);

    let not_reset = |result| {
        said(|s| {
            record(s, 0);
            s.submit(COMMANDS, None, None, FENCE);
            s.wait(&[FENCE], true);
            let _answer = answer(&[driver_says("vkResetFences", result)]);
            s.reset(FENCE);
            s.wait(&[FENCE], true);
        })
    };
    assert_eq!(not_reset(VK_ERROR_OUT_OF_DEVICE_MEMORY), NOTHING, "still signalled");
    assert_eq!(not_reset(VK_SUCCESS), ["vkWaitForFences waits for a fence that nothing signals"]);

    // An image was acquired if the driver says so, "suboptimal" or not.
    for (result, acquired) in [
        (VK_SUCCESS, true),
        (VK_SUBOPTIMAL_KHR, true),
        (VK_TIMEOUT, false),
        (VK_NOT_READY, false),
        (VK_ERROR_OUT_OF_DATE_KHR, false),
        (VK_ERROR_SURFACE_LOST_KHR, false),
    ] {
        let drawn = said(|s| {
            let _answer = answer(&[driver_says("vkAcquireNextImageKHR", result)]);
            assert_eq!(s.acquire(SWAPCHAIN, 0, ACQUIRED), result);
            record(s, 0);
            s.submit(COMMANDS, Some(ACQUIRED), None, FENCE);
        });
        let expected = if acquired { &[][..] } else { &["vkQueueSubmit waits for a semaphore that nothing signals: Free"][..] };
        assert_eq!(drawn, expected, "vkAcquireNextImageKHR: {result}");
    }
    assert_eq!(order::take_images_acquired(), 1, "image 0 and no other");

    // A present waits for its semaphore even if the image is not shown, unless
    // it was refused altogether.
    for (result, queued) in [
        (VK_SUCCESS, true),
        (VK_SUBOPTIMAL_KHR, true),
        (VK_ERROR_OUT_OF_DATE_KHR, true),
        (VK_ERROR_SURFACE_LOST_KHR, true),
        (VK_ERROR_OUT_OF_HOST_MEMORY, false),
    ] {
        let shown = said(|s| {
            let _answer = answer(&[driver_says("vkQueuePresentKHR", result)]);
            frame_in_flight(s);
            assert_eq!(s.present(SWAPCHAIN, 0, RENDERED), result);
            s.wait(&[FENCE], true);
            s.destroy_semaphore(RENDERED);
        });
        let expected = if queued { &["a semaphore is destroyed while in use: AwaitedByPresent"][..] } else { &[][..] };
        assert_eq!(shown, expected, "vkQueuePresentKHR: {result}");
    }
}

#[test]
fn e2e_every_call_out_of_turn_is_noticed() {
    let _gpu = gpu_lock();
    type Calls = fn(&Stage);
    let cases: [(Calls, &[&str]); 15] = [
        (
            // Two whole frames, one after the other, and the end: all in order.
            |s| {
                frame_in_flight(s);
                s.present(SWAPCHAIN, 0, RENDERED);
                s.wait(&[FENCE], true);
                s.reset(FENCE);
                s.acquire(SWAPCHAIN, 0, ACQUIRED);
                record(s, ONCE);
                s.submit(COMMANDS, Some(ACQUIRED), Some(RENDERED), FENCE);
                s.present(SWAPCHAIN, 0, RENDERED);
                s.wait_idle();
                DESTROYED.iter().for_each(|(destroy, _)| destroy(s));
            },
            &[],
        ),
        (
            |s| {
                frame_in_flight(s);
                s.begin(COMMANDS, ONCE);
            },
            &["vkBeginCommandBuffer records over a command buffer in flight"],
        ),
        (
            |s| {
                s.begin(COMMANDS, 0);
                s.begin(COMMANDS, 0);
            },
            &["vkBeginCommandBuffer is called twice without vkEndCommandBuffer"],
        ),
        (
            |s| {
                s.end(COMMANDS);
            },
            &["vkEndCommandBuffer without vkBeginCommandBuffer"],
        ),
        (
            // Recorded for one submission only, and submitted twice.
            |s| {
                record(s, ONCE);
                s.submit(COMMANDS, None, None, FENCE);
                s.wait(&[FENCE], true);
                s.submit(COMMANDS, None, None, OTHER_FENCE);
            },
            &["vkQueueSubmit is given a command buffer that is not recorded"],
        ),
        (
            |s| {
                record(s, 0);
                s.submit(COMMANDS, None, None, FENCE);
                s.wait(&[FENCE], true);
                s.submit(COMMANDS, None, None, OTHER_FENCE);
            },
            &[],
        ),
        (
            |s| {
                record(s, 0);
                s.submit(COMMANDS, None, None, FENCE);
                s.wait(&[FENCE], true);
                s.submit(COMMANDS, None, None, FENCE);
            },
            &["vkQueueSubmit is given a fence that was not reset"],
        ),
        (
            |s| {
                record(s, 0);
                s.submit(COMMANDS, None, None, FENCE);
                s.reset(FENCE);
            },
            &["vkResetFences resets a fence that is in use"],
        ),
        (
            |s| {
                s.wait(&[FENCE], true);
            },
            &["vkWaitForFences waits for a fence that nothing signals"],
        ),
        (
            |s| {
                record(s, 0);
                s.submit(COMMANDS, None, Some(RENDERED), FENCE);
                s.wait(&[FENCE], true);
                s.reset(FENCE);
                s.submit(COMMANDS, None, Some(RENDERED), FENCE);
            },
            &["vkQueueSubmit signals a semaphore that is not free: SignalledBySubmit"],
        ),
        (
            |s| {
                s.acquire(SWAPCHAIN, 0, ACQUIRED);
                s.acquire(SWAPCHAIN, 1, ACQUIRED);
            },
            &["vkAcquireNextImageKHR signals a semaphore that is not free: SignalledByAcquire"],
        ),
        (
            |s| {
                s.acquire(SWAPCHAIN, 2, ACQUIRED);
                s.acquire(SWAPCHAIN, 2, RENDERED);
            },
            &["image 2 was acquired again before it was presented"],
        ),
        (
            |s| {
                frame_in_flight(s);
                s.present(SWAPCHAIN, 1, RENDERED);
            },
            &["vkQueuePresentKHR presents image 1, which was not acquired"],
        ),
        (
            |s| {
                frame_in_flight(s);
                s.present(SWAPCHAIN, 0, ACQUIRED);
            },
            &["vkQueuePresentKHR waits for a semaphore that no submission signals: AwaitedBySubmit"],
        ),
        (
            // Shown, and thrown away while the display may still read it.
            |s| {
                frame_in_flight(s);
                s.present(SWAPCHAIN, 0, RENDERED);
                s.wait(&[FENCE], true);
                s.destroy_swapchain(SWAPCHAIN);
            },
            &["a swapchain is destroyed while an image of it may still be on its way to the display"],
        ),
    ];
    for (n, (calls, complaints)) in cases.into_iter().enumerate() {
        assert_eq!(said(calls), complaints, "case {n}");
    }
}
