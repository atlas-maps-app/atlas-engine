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
use atlas_engine::vulkan_trace::stage::{Part, Stage};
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
const DESCRIPTORS: u64 = 15;
const SET: u64 = 16;
const READ_BUFFER: u64 = 17;
const READ_VIEW: u64 = 18;
const OTHER_BUFFER: u64 = 19;
const OTHER_VIEW: u64 = 20;
const OTHER_SET: u64 = 21;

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

/// A frame in flight whose shaders read a buffer and an image through a
/// descriptor set.
fn frame_with_a_set_in_flight(s: &Stage) {
    s.allocate_set(DESCRIPTORS, SET);
    s.describe(SET, READ_BUFFER, READ_VIEW);
    s.begin(COMMANDS, ONCE);
    s.bind_set(COMMANDS, SET);
    s.end(COMMANDS);
    s.submit(COMMANDS, None, None, FENCE);
}

/// What shaders read is not named by the commands, only by the set that is
/// bound: it has to stay all the same, and the set may not be written.
#[test]
fn e2e_what_a_descriptor_set_leads_to_is_watched() {
    let _gpu = gpu_lock();
    let cases: [(Destroy, &[&str]); 6] = [
        (|s| s.destroy_buffer(READ_BUFFER), &["a buffer is destroyed while a frame in flight uses it"]),
        (|s| s.destroy_image_view(READ_VIEW), &["an image view is destroyed while a frame in flight reads it"]),
        (|s| s.destroy_descriptor_pool(DESCRIPTORS), &["a descriptor pool is destroyed while a frame in flight uses a set of it"]),
        (
            |s| s.describe(SET, OTHER_BUFFER, OTHER_VIEW),
            // Once for each of the two bindings.
            &["a descriptor set is written while a frame in flight uses it"; 2],
        ),
        // Nothing leads there.
        (|s| s.destroy_buffer(OTHER_BUFFER), &[]),
        (|s| s.destroy_image_view(OTHER_VIEW), &[]),
    ];
    for (n, (call, complaints)) in cases.into_iter().enumerate() {
        let early = said(|s| {
            frame_with_a_set_in_flight(s);
            call(s);
        });
        assert_eq!(early, complaints, "case {n}");
        let waited = said(|s| {
            frame_with_a_set_in_flight(s);
            s.wait(&[FENCE], true);
            call(s);
        });
        assert_eq!(waited, NOTHING, "case {n}, after a wait for the fence");
    }
    // Written anew, a set leads to the new objects and no longer to the old
    // ones, and it is watched like before.
    let written_anew = |call: Destroy| {
        said(|s| {
            frame_with_a_set_in_flight(s);
            s.wait(&[FENCE], true);
            s.reset(FENCE);
            s.describe(SET, OTHER_BUFFER, OTHER_VIEW);
            s.begin(COMMANDS, ONCE);
            s.bind_set(COMMANDS, SET);
            s.end(COMMANDS);
            s.submit(COMMANDS, None, None, FENCE);
            call(s);
        })
    };
    assert_eq!(written_anew(|s| s.destroy_buffer(READ_BUFFER)), NOTHING);
    assert_eq!(written_anew(|s| s.destroy_image_view(READ_VIEW)), NOTHING);
    let early = "a buffer is destroyed while a frame in flight uses it";
    assert_eq!(written_anew(|s| s.destroy_buffer(OTHER_BUFFER)), [early]);
    let early = "an image view is destroyed while a frame in flight reads it";
    assert_eq!(written_anew(|s| s.destroy_image_view(OTHER_VIEW)), [early]);

    // Bound and not used by the frame in flight: another pool's sets are free.
    let other = said(|s| {
        frame_with_a_set_in_flight(s);
        s.allocate_set(DESCRIPTORS + 100, SET + 100);
        s.describe(SET + 100, READ_BUFFER, READ_VIEW);
        s.destroy_descriptor_pool(DESCRIPTORS + 100);
    });
    assert_eq!(other, NOTHING);

    // No set was allocated where the driver refused to.
    let refused = said(|s| {
        let _answer = answer(&[driver_says("vkAllocateDescriptorSets", VK_ERROR_OUT_OF_DEVICE_MEMORY)]);
        assert_eq!(s.allocate_set(DESCRIPTORS, SET), VK_ERROR_OUT_OF_DEVICE_MEMORY);
        s.begin(COMMANDS, ONCE);
        s.bind_set(COMMANDS, SET);
        s.end(COMMANDS);
        s.submit(COMMANDS, None, None, FENCE);
        s.destroy_descriptor_pool(DESCRIPTORS);
    });
    assert_eq!(refused, NOTHING);
}

/// Vulkan hears nothing of what the CPU writes to memory that shaders read. The watch does: it may be any words but
/// those that a frame in flight draws with, and the one behind them.
#[test]
fn e2e_nobody_writes_what_a_frame_in_flight_reads() {
    let _gpu = gpu_lock();
    const EARLY: [&str; 1] = ["words of a buffer are written while a frame in flight reads them"];
    /// Draws as many edges as ten corners have, from word `first` on, with the sets that are bound.
    fn draw(s: &Stage, first: u32) {
        s.draw_from(COMMANDS, 3 * first, 27);
    }
    fn begin(s: &Stage) {
        s.begin(COMMANDS, ONCE);
        s.bind_pipeline(COMMANDS, PIPELINE);
    }
    fn finish(s: &Stage) {
        s.end(COMMANDS);
        s.submit(COMMANDS, None, None, FENCE);
    }
    fn sets(s: &Stage) {
        s.allocate_set(DESCRIPTORS, SET);
        s.describe(SET, READ_BUFFER, READ_VIEW);
        s.allocate_set(DESCRIPTORS, OTHER_SET);
        s.describe(OTHER_SET, OTHER_BUFFER, OTHER_VIEW);
    }
    fn frame(s: &Stage) {
        sets(s);
        begin(s);
        s.bind_set(COMMANDS, SET);
        draw(s, 100);
        draw(s, 500);
        finish(s);
    }
    for (from, count, is_read) in [
        (0, 100, false),
        (0, 101, true),
        (104, 2, true),
        (109, 1, true),
        (110, 390, false),
        (0, 1000, true),
        (509, 1, true),
        (510, 9000, false),
        // Nothing is written.
        (105, 0, false),
    ] {
        let early = said(|s| {
            frame(s);
            s.write(READ_BUFFER, from, count);
        });
        assert_eq!(early, &EARLY[..usize::from(is_read)], "{count} words behind {from} others");
        let waited = said(|s| {
            frame(s);
            s.wait(&[FENCE], true);
            s.write(READ_BUFFER, from, count);
        });
        assert_eq!(waited, NOTHING, "{count} words behind {from} others, after a wait for the fence");
    }
    let cases: [(Destroy, &[&str]); 7] = [
        // Another buffer.
        (
            |s| {
                frame(s);
                s.write(OTHER_BUFFER, 100, 10);
            },
            &[],
        ),
        // What is not submitted yet reads what is there then.
        (
            |s| {
                sets(s);
                begin(s);
                s.bind_set(COMMANDS, SET);
                draw(s, 100);
                s.write(READ_BUFFER, 100, 10);
                finish(s);
            },
            &[],
        ),
        // One set takes the place of the other. Each draw reads what was bound when it came.
        (
            |s| {
                sets(s);
                begin(s);
                s.bind_set(COMMANDS, SET);
                draw(s, 100);
                s.bind_set(COMMANDS, OTHER_SET);
                draw(s, 500);
                finish(s);
                s.write(READ_BUFFER, 500, 10);
                s.write(OTHER_BUFFER, 100, 10);
            },
            &[],
        ),
        (
            |s| {
                sets(s);
                begin(s);
                s.bind_set(COMMANDS, SET);
                draw(s, 100);
                s.bind_set(COMMANDS, OTHER_SET);
                draw(s, 500);
                finish(s);
                s.write(READ_BUFFER, 100, 10);
                s.write(OTHER_BUFFER, 500, 10);
            },
            &[EARLY[0]; 2],
        ),
        // And both are there under numbers of their own.
        (
            |s| {
                sets(s);
                begin(s);
                s.bind_sets(COMMANDS, 0, &[SET, OTHER_SET]);
                draw(s, 100);
                finish(s);
                s.write(READ_BUFFER, 100, 10);
                s.write(OTHER_BUFFER, 100, 10);
            },
            &[EARLY[0]; 2],
        ),
        (
            |s| {
                sets(s);
                begin(s);
                s.bind_set(COMMANDS, SET);
                s.bind_sets(COMMANDS, 1, &[OTHER_SET]);
                draw(s, 100);
                finish(s);
                s.write(READ_BUFFER, 100, 10);
                s.write(OTHER_BUFFER, 100, 10);
            },
            &[EARLY[0]; 2],
        ),
        // The next frame draws something else, with nothing that was bound for the last one.
        (
            |s| {
                frame(s);
                s.wait(&[FENCE], true);
                s.reset(FENCE);
                begin(s);
                draw(s, 700);
                s.bind_set(COMMANDS, SET);
                draw(s, 300);
                finish(s);
                s.write(READ_BUFFER, 100, 10);
                s.write(READ_BUFFER, 700, 10);
                s.write(READ_BUFFER, 300, 1);
            },
            &EARLY,
        ),
    ];
    for (n, (call, complaints)) in cases.into_iter().enumerate() {
        assert_eq!(said(call), complaints, "case {n}");
    }
}

/// Of some buffers a set has a part, whose place is said when it is bound. All of that part is read, and nothing else: so a
/// frame may have the first half of a buffer, and the next one is told something in the other.
#[test]
fn e2e_nobody_writes_the_part_that_a_frame_in_flight_has() {
    let _gpu = gpu_lock();
    const EARLY: [&str; 1] = ["words of a buffer are written while a frame in flight reads them"];
    /// 50 words, from word 100 on.
    fn frame(s: &Stage) {
        s.allocate_set(DESCRIPTORS, SET);
        s.describe_a_part(SET, READ_BUFFER, 200);
        s.begin(COMMANDS, ONCE);
        s.bind_pipeline(COMMANDS, PIPELINE);
        s.bind_set_at(COMMANDS, SET, 400);
        s.draw_from(COMMANDS, 0, 3);
        s.end(COMMANDS);
        s.submit(COMMANDS, None, None, FENCE);
    }
    for (from, count, is_read) in
        [(0, 100, false), (0, 101, true), (120, 1, true), (149, 1, true), (150, 50, false), (0, 1000, true), (120, 0, false)]
    {
        let early = said(|s| {
            frame(s);
            s.write(READ_BUFFER, from, count);
        });
        assert_eq!(early, &EARLY[..usize::from(is_read)], "{count} words behind {from} others");
        let waited = said(|s| {
            frame(s);
            s.wait(&[FENCE], true);
            s.write(READ_BUFFER, from, count);
        });
        assert_eq!(waited, NOTHING, "{count} words behind {from} others, after a wait for the fence");
    }
    // The next frame has another part, and nothing of the one before.
    let next = said(|s| {
        frame(s);
        s.wait(&[FENCE], true);
        s.reset(FENCE);
        s.begin(COMMANDS, ONCE);
        s.bind_pipeline(COMMANDS, PIPELINE);
        s.bind_set_at(COMMANDS, SET, 0);
        s.end(COMMANDS);
        s.submit(COMMANDS, None, None, FENCE);
        s.write(READ_BUFFER, 100, 50);
        s.write(READ_BUFFER, 49, 1);
    });
    assert_eq!(next, EARLY);
}

const MEMORY: u64 = 26;
const READ_IMAGE: u64 = 27;
const READ_MEMORY: u64 = 28;
const BUFFER_MEMORY: u64 = 29;

/// All that a frame needs, from the memory up: what it draws to, and what it reads through
/// a descriptor set.
fn make_everything(s: &Stage) {
    for (image, view, memory) in [(IMAGE, VIEW, MEMORY), (READ_IMAGE, READ_VIEW, READ_MEMORY)] {
        s.create_image(image, [64, 48]);
        s.allocate_memory(memory);
        s.bind_image(image, memory);
        s.create_image_view(view, image);
    }
    s.create_render_pass(PASS);
    s.create_framebuffer_of(FRAMEBUFFER, &[VIEW], [64, 48]);
    s.create_pipeline(PIPELINE);
    s.create_buffer(READ_BUFFER);
    s.allocate_memory(BUFFER_MEMORY);
    s.bind_buffer(READ_BUFFER, BUFFER_MEMORY);
    s.create_descriptor_pool(DESCRIPTORS);
    s.allocate_set(DESCRIPTORS, SET);
    s.describe(SET, READ_BUFFER, READ_VIEW);
}

/// Records commands that name four objects. The other seven are behind those.
fn record_with_everything(s: &Stage) {
    s.begin(COMMANDS, ONCE);
    s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
    s.bind_pipeline(COMMANDS, PIPELINE);
    s.bind_set(COMMANDS, SET);
    s.end(COMMANDS);
}

fn submit(s: &Stage) {
    s.submit(COMMANDS, None, None, FENCE);
}

fn gone(kind: &str) -> String {
    format!("vkQueueSubmit is given commands that need something that is gone or was changed: {kind}")
}

/// Whatever is destroyed, a frame in flight may need it, itself or through others; and
/// commands that need it are good for nothing afterwards. A driver need not say so: memory
/// that was freed is often still there, so that even the picture is right.
#[test]
fn e2e_nothing_that_a_frame_needs_is_gone() {
    let _gpu = gpu_lock();
    const FREED: &str = "a piece of memory is destroyed while a frame in flight uses it";
    // Each with what is said of it under a frame in flight, and what it is called when it is
    // missing.
    let cases: [(Destroy, &str, &str); 12] = [
        (|s| s.free(MEMORY), FREED, "piece of memory"),
        (|s| s.free(READ_MEMORY), FREED, "piece of memory"),
        (|s| s.free(BUFFER_MEMORY), FREED, "piece of memory"),
        (|s| s.destroy_image(IMAGE), "a image is destroyed while a frame in flight uses it", "image"),
        (|s| s.destroy_image(READ_IMAGE), "a image is destroyed while a frame in flight uses it", "image"),
        (|s| s.destroy_image_view(VIEW), "an image view is destroyed while a frame in flight draws to it", "image view"),
        (|s| s.destroy_image_view(READ_VIEW), "an image view is destroyed while a frame in flight reads it", "image view"),
        (|s| s.destroy_buffer(READ_BUFFER), "a buffer is destroyed while a frame in flight uses it", "buffer"),
        (|s| s.destroy_framebuffer(FRAMEBUFFER), "a framebuffer is destroyed while a frame in flight uses it", "framebuffer"),
        (|s| s.destroy_render_pass(PASS), "a render pass is destroyed while a frame in flight uses it", "render pass"),
        (|s| s.destroy_pipeline(PIPELINE), "a pipeline is destroyed while a frame in flight uses it", "pipeline"),
        (
            |s| s.destroy_descriptor_pool(DESCRIPTORS),
            "a descriptor pool is destroyed while a frame in flight uses a set of it",
            "descriptor set",
        ),
    ];
    for (destroy, under_a_frame, kind) in cases {
        let in_flight = said(|s| {
            make_everything(s);
            record_with_everything(s);
            submit(s);
            destroy(s);
        });
        assert_eq!(in_flight, [under_a_frame]);
        let waited = said(|s| {
            make_everything(s);
            record_with_everything(s);
            submit(s);
            s.wait(&[FENCE], true);
            destroy(s);
        });
        assert_eq!(waited, NOTHING, "{kind}, after a wait");
        let recorded = said(|s| {
            make_everything(s);
            record_with_everything(s);
            destroy(s);
            submit(s);
        });
        assert_eq!(recorded, [gone(kind)], "between recording and submission");
        let before = said(|s| {
            make_everything(s);
            destroy(s);
            record_with_everything(s);
            submit(s);
        });
        assert_eq!(before, [gone(kind)], "before anything is recorded");
        // Recorded anew with all that there was, made again under the same numbers.
        let again = said(|s| {
            make_everything(s);
            record_with_everything(s);
            submit(s);
            s.wait(&[FENCE], true);
            s.reset(FENCE);
            destroy(s);
            s.destroy_framebuffer(FRAMEBUFFER);
            s.destroy_descriptor_pool(DESCRIPTORS);
            for (view, image) in [(VIEW, IMAGE), (READ_VIEW, READ_IMAGE)] {
                s.destroy_image_view(view);
                s.destroy_image(image);
            }
            s.destroy_buffer(READ_BUFFER);
            make_everything(s);
            record_with_everything(s);
            submit(s);
        });
        assert_eq!(again, NOTHING, "{kind}, with everything made again");
    }

    // A new object does not take the place of the old one in what was made with that, even
    // if it gets the same handle.
    let with_a_new_buffer = |described_anew: bool| {
        said(|s| {
            make_everything(s);
            s.destroy_buffer(READ_BUFFER);
            s.create_buffer(READ_BUFFER);
            s.bind_buffer(READ_BUFFER, MEMORY + 100);
            if described_anew {
                s.describe(SET, READ_BUFFER, READ_VIEW);
            }
            record_with_everything(s);
            submit(s);
        })
    };
    assert_eq!(with_a_new_buffer(false), [gone("buffer")]);
    assert_eq!(with_a_new_buffer(true), NOTHING);
    // A set may not even be written with the same again.
    let written = said(|s| {
        make_everything(s);
        record_with_everything(s);
        s.describe(SET, READ_BUFFER, READ_VIEW);
        submit(s);
    });
    assert_eq!(written, [gone("descriptor set")]);
    // Memory that the driver refused is nobody's.
    for command in ["vkBindImageMemory", "vkBindBufferMemory"] {
        let refused = said(|s| {
            let _answer = answer(&[driver_says(command, VK_ERROR_OUT_OF_DEVICE_MEMORY)]);
            make_everything(s);
            s.free(if command == "vkBindImageMemory" { MEMORY } else { BUFFER_MEMORY });
            record_with_everything(s);
            submit(s);
        });
        assert_eq!(refused, NOTHING, "{command}");
    }
}

/// What is drawn to, made again from the image on.
fn draw_to(s: &Stage, image: u64) {
    s.create_image_view(VIEW, image);
    s.create_framebuffer_of(FRAMEBUFFER, &[VIEW], [64, 48]);
}

/// (Nothing gets the handle of something that is still there.)
fn draw_to_nothing(s: &Stage) {
    s.destroy_framebuffer(FRAMEBUFFER);
    s.destroy_image_view(VIEW);
    s.destroy_image(IMAGE);
}

/// It may even be gone before anything is made from it. Its handle still looks like one, and
/// is one again as soon as something new gets it.
#[test]
fn e2e_nothing_is_made_from_what_is_gone() {
    let _gpu = gpu_lock();
    let used = |from_what_is_gone: &dyn Fn(&Stage)| {
        said(|s| {
            make_everything(s);
            from_what_is_gone(s);
            record_with_everything(s);
            submit(s);
        })
    };
    let image = used(&|s| {
        draw_to_nothing(s);
        draw_to(s, IMAGE);
    });
    assert_eq!(image, [gone("image")]);
    let of_a_swapchain = used(&|s| {
        draw_to_nothing(s);
        s.create_swapchain(SWAPCHAIN, [64, 48]);
        s.swapchain_images(SWAPCHAIN, 23);
        s.destroy_swapchain(SWAPCHAIN);
        draw_to(s, 24);
    });
    assert_eq!(of_a_swapchain, [gone("image")]);
    let view = used(&|s| {
        s.destroy_framebuffer(FRAMEBUFFER);
        s.destroy_image_view(VIEW);
        s.create_framebuffer_of(FRAMEBUFFER, &[VIEW], [64, 48]);
    });
    assert_eq!(view, [gone("image view")]);
    let view_to_read = used(&|s| {
        s.destroy_image_view(READ_VIEW);
        s.describe(SET, READ_BUFFER, READ_VIEW);
    });
    assert_eq!(view_to_read, [gone("image view")]);

    // Everything else: when there is no other one, when the driver refused to make one, and
    // when there is another one with the same handle.
    let bind_anew: Destroy = |s| {
        draw_to_nothing(s);
        s.create_image(IMAGE, [64, 48]);
        s.bind_image(IMAGE, MEMORY);
        draw_to(s, IMAGE);
        s.destroy_buffer(READ_BUFFER);
        s.create_buffer(READ_BUFFER);
        s.bind_buffer(READ_BUFFER, BUFFER_MEMORY);
        s.describe(SET, READ_BUFFER, READ_VIEW);
    };
    let allocate_anew: Destroy = |s| {
        s.allocate_set(DESCRIPTORS, SET);
        s.describe(SET, READ_BUFFER, READ_VIEW);
    };
    type Make = fn(&Stage) -> VkResult;
    let cases: [(&str, Destroy, Make, Destroy, &str); 6] = [
        ("vkAllocateMemory", |s| s.free(MEMORY), |s| s.allocate_memory(MEMORY), bind_anew, "piece of memory"),
        ("vkAllocateMemory", |s| s.free(BUFFER_MEMORY), |s| s.allocate_memory(BUFFER_MEMORY), bind_anew, "piece of memory"),
        (
            "vkCreateBuffer",
            |s| s.destroy_buffer(READ_BUFFER),
            |s| s.create_buffer(READ_BUFFER),
            |s| s.describe(SET, READ_BUFFER, READ_VIEW),
            "buffer",
        ),
        ("vkCreateRenderPass", |s| s.destroy_render_pass(PASS), |s| s.create_render_pass(PASS), |_| {}, "render pass"),
        ("vkCreateGraphicsPipelines", |s| s.destroy_pipeline(PIPELINE), |s| s.create_pipeline(PIPELINE), |_| {}, "pipeline"),
        (
            "vkCreateDescriptorPool",
            |s| s.destroy_descriptor_pool(DESCRIPTORS),
            |s| s.create_descriptor_pool(DESCRIPTORS),
            allocate_anew,
            "descriptor pool",
        ),
    ];
    for (command, destroy, make, and_from_it, kind) in cases {
        let no_other = used(&|s| {
            destroy(s);
            and_from_it(s);
        });
        assert_eq!(no_other, [gone(kind)], "without {command}");
        let refused = used(&|s| {
            destroy(s);
            let _answer = answer(&[driver_says(command, VK_ERROR_OUT_OF_DEVICE_MEMORY)]);
            assert_eq!(make(s), VK_ERROR_OUT_OF_DEVICE_MEMORY);
            and_from_it(s);
        });
        assert_eq!(refused, [gone(kind)], "{command} failed");
        let anew = used(&|s| {
            destroy(s);
            assert_eq!(make(s), VK_SUCCESS);
            and_from_it(s);
        });
        assert_eq!(anew, NOTHING, "after {command}");
    }
}

const PAGE: u64 = 30;
const PAGE_VIEW: u64 = 31;
const PAGE_FRAMEBUFFER: u64 = 32;
const BY_LOOKING: u64 = 33;

/// Memory that nobody has written may well hold a picture that looks right: the one that was
/// drawn there before, in another program. So what programs sample has to have been drawn to or copied
/// to, by commands that come before.
#[test]
fn e2e_what_programs_sample_has_been_written_before() {
    let _gpu = gpu_lock();
    let page = |s: &Stage| {
        s.create_image(PAGE, [64, 48]);
        s.create_image_view(PAGE_VIEW, PAGE);
        s.create_framebuffer_of(PAGE_FRAMEBUFFER, &[PAGE_VIEW], [64, 48]);
        s.create_descriptor_pool(DESCRIPTORS);
        s.allocate_set(DESCRIPTORS, SET);
        s.describe_with_a_sampler(SET, PAGE_VIEW, BY_LOOKING);
    };
    let record = |s: &Stage, draws: bool, reads: bool| {
        s.begin(COMMANDS, ONCE);
        if draws {
            s.begin_render_pass(COMMANDS, PASS, PAGE_FRAMEBUFFER);
        }
        if reads {
            s.bind_set(COMMANDS, SET);
        }
        s.end(COMMANDS);
    };
    let submit_and_wait = |s: &Stage| {
        submit(s);
        s.wait(&[FENCE], true);
        s.reset(FENCE);
    };
    const EMPTY: &str = "vkCmdBindDescriptorSets leads to an image that programs sample and nobody has written to";
    // By nobody; by the same commands; by those of a frame before, whether it is over or not.
    let nobody = said(|s| {
        page(s);
        record(s, false, true);
        submit(s);
    });
    assert_eq!(nobody, [EMPTY]);
    let same = said(|s| {
        page(s);
        record(s, true, true);
        submit(s);
    });
    assert_eq!(same, NOTHING);
    let before = said(|s| {
        page(s);
        record(s, true, false);
        submit_and_wait(s);
        for _ in 0..3 {
            record(s, false, true);
            submit_and_wait(s);
        }
    });
    assert_eq!(before, NOTHING);
    // Recorded, and then never handed to a queue, or not taken by it: nothing was drawn.
    let recorded = said(|s| {
        page(s);
        record(s, true, false);
        record(s, false, true);
        submit(s);
    });
    assert_eq!(recorded, [EMPTY]);
    let refused = said(|s| {
        page(s);
        record(s, true, false);
        let answer = answer(&[driver_says("vkQueueSubmit", VK_ERROR_OUT_OF_DEVICE_MEMORY)]);
        assert_eq!(s.submit(COMMANDS, None, None, FENCE), VK_ERROR_OUT_OF_DEVICE_MEMORY);
        drop(answer);
        record(s, false, true);
        submit(s);
    });
    assert_eq!(refused, [EMPTY]);
    // Another image is empty, even if it has the handle of one that was drawn to.
    let another = said(|s| {
        page(s);
        record(s, true, false);
        submit_and_wait(s);
        s.destroy_framebuffer(PAGE_FRAMEBUFFER);
        s.destroy_descriptor_pool(DESCRIPTORS);
        s.destroy_image_view(PAGE_VIEW);
        s.destroy_image(PAGE);
        page(s);
        record(s, false, true);
        submit(s);
    });
    assert_eq!(another, [EMPTY]);
    // What comes from the CPU is copied.
    let copied = said(|s| {
        page(s);
        s.create_buffer(BUFFER);
        s.begin(COMMANDS, ONCE);
        s.copy_to_image(COMMANDS, BUFFER, PAGE, &[(0, [0, 0], [64, 48])]);
        s.bind_set(COMMANDS, SET);
        s.end(COMMANDS);
        submit(s);
    });
    assert_eq!(copied, NOTHING);
    // What a pass reads of itself, without a sampler, it has drawn to in the part before.
    let of_the_pass = said(|s| {
        page(s);
        s.describe(SET + 100, READ_BUFFER, READ_VIEW);
        s.create_image_view(READ_VIEW, PAGE);
        s.begin(COMMANDS, ONCE);
        s.bind_set(COMMANDS, SET + 100);
        s.end(COMMANDS);
        submit(s);
    });
    assert_eq!(of_the_pass, NOTHING);
}

/// The images of a swapchain are gone with it, whoever has views of them. (That a frame
/// draws to one is known from its framebuffer, and from the semaphore it waits for: here
/// there is none.)
#[test]
fn e2e_the_images_of_a_swapchain_go_with_it() {
    let _gpu = gpu_lock();
    const FIRST_OF_CHAIN: u64 = 23;
    let chain = |s: &Stage| {
        s.create_swapchain(SWAPCHAIN, [40, 50]);
        s.swapchain_images(SWAPCHAIN, FIRST_OF_CHAIN);
    };
    let drawing_to_it = |s: &Stage| {
        chain(s);
        s.create_image_view(VIEW, FIRST_OF_CHAIN + 1);
        s.create_framebuffer_of(FRAMEBUFFER, &[VIEW], [40, 50]);
        record(s, ONCE);
    };
    let in_flight = said(|s| {
        drawing_to_it(s);
        submit(s);
        s.destroy_swapchain(SWAPCHAIN);
    });
    assert_eq!(in_flight, ["a swapchain is destroyed while a frame in flight draws to it"]);
    let recorded = |another: bool| {
        said(|s| {
            drawing_to_it(s);
            s.destroy_swapchain(SWAPCHAIN);
            if another {
                // Its images may get the same handles. They are others.
                chain(s);
            }
            submit(s);
        })
    };
    assert_eq!(recorded(false), [gone("image")]);
    assert_eq!(recorded(true), [gone("image")]);
    let waited = said(|s| {
        drawing_to_it(s);
        submit(s);
        s.wait(&[FENCE], true);
        s.destroy_swapchain(SWAPCHAIN);
    });
    assert_eq!(waited, NOTHING);
}

/// A framebuffer larger than an image it draws to, or a pass that draws beyond its
/// framebuffer, writes to memory that is not theirs. Every size is taken from the call
/// that made the object.
#[test]
fn e2e_nothing_is_drawn_beyond_an_image() {
    let _gpu = gpu_lock();
    const SMALL_VIEW: u64 = 21;
    const SMALL_IMAGE: u64 = 22;
    const FIRST_OF_CHAIN: u64 = 23;
    const CHAIN_VIEW: u64 = 25;
    let area = |x: i32, y: i32, width: u32, height: u32| VkRect2D { offset: VkOffset2D { x, y }, extent: VkExtent2D { width, height } };
    // An image of 64 x 48, one of 32 x 100, and a swapchain with two of 40 x 50.
    let images = |s: &Stage| {
        s.create_image(IMAGE, [64, 48]);
        s.create_image_view(VIEW, IMAGE);
        s.create_image(SMALL_IMAGE, [32, 100]);
        s.create_image_view(SMALL_VIEW, SMALL_IMAGE);
        s.create_swapchain(SWAPCHAIN, [40, 50]);
        s.swapchain_images(SWAPCHAIN, FIRST_OF_CHAIN);
        s.create_image_view(CHAIN_VIEW, FIRST_OF_CHAIN + 1);
    };
    let framebuffer = |views: &[u64], size: [u32; 2]| {
        said(|s| {
            images(s);
            s.create_framebuffer_of(FRAMEBUFFER, views, size);
        })
    };
    let too_large =
        |size: [u32; 2], room: [u32; 2]| format!("a framebuffer of {size:?} pixels does not fit into its image view of {room:?}");
    for (views, size, rooms) in [
        (&[VIEW][..], [64, 48], &[][..]),
        (&[VIEW], [1, 1], &[]),
        (&[VIEW], [65, 48], &[[64, 48]]),
        (&[VIEW], [64, 49], &[[64, 48]]),
        // Into every one of them.
        (&[VIEW, SMALL_VIEW], [32, 48], &[]),
        (&[VIEW, SMALL_VIEW], [33, 48], &[[32, 100]]),
        (&[SMALL_VIEW, VIEW], [33, 49], &[[32, 100], [64, 48]]),
        (&[CHAIN_VIEW], [40, 50], &[]),
        (&[CHAIN_VIEW], [40, 51], &[[40, 50]]),
        // Nobody has said how large this one is.
        (&[OTHER_VIEW], [9999, 9999], &[]),
    ] {
        let expected: Vec<String> = rooms.iter().map(|room| too_large(size, *room)).collect();
        assert_eq!(framebuffer(views, size), expected, "{views:?}, {size:?}");
    }

    let drawing_to = |area: VkRect2D| {
        said(|s| {
            images(s);
            s.create_framebuffer_of(FRAMEBUFFER, &[VIEW], [60, 40]);
            s.begin(COMMANDS, ONCE);
            s.begin_render_pass_on(COMMANDS, PASS, FRAMEBUFFER, area);
        })
    };
    assert_eq!(drawing_to(area(0, 0, 60, 40)), NOTHING);
    assert_eq!(drawing_to(area(20, 30, 40, 10)), NOTHING);
    for (area, end) in [
        (area(0, 0, 61, 40), "[61, 40]"),
        (area(0, 0, 60, 41), "[60, 41]"),
        (area(21, 0, 40, 40), "[61, 40]"),
        (area(0, 31, 60, 10), "[60, 41]"),
        // Nothing begins left of an image or above it.
        (area(-1, 0, 10, 10), "[4294967295, 10]"),
        (area(0, -1, 10, 10), "[10, 4294967295]"),
    ] {
        assert_eq!(drawing_to(area), [format!("a render area of {end} pixels does not fit into its framebuffer of [60, 40]")]);
    }

    // What was destroyed has no size, nor has what was never made; the same handle can
    // stand for something else afterwards.
    let again = said(|s| {
        images(s);
        s.destroy_image_view(VIEW);
        s.destroy_image(IMAGE);
        s.create_framebuffer_of(FRAMEBUFFER, &[VIEW], [65, 48]);
        s.create_image(IMAGE, [100, 100]);
        s.create_image_view(VIEW, IMAGE);
        s.create_framebuffer_of(FRAMEBUFFER, &[VIEW], [100, 100]);
        s.destroy_framebuffer(FRAMEBUFFER);
        s.destroy_swapchain(SWAPCHAIN);
        s.create_swapchain(SWAPCHAIN, [80, 80]);
        s.swapchain_images(SWAPCHAIN, FIRST_OF_CHAIN);
        s.create_image_view(CHAIN_VIEW, FIRST_OF_CHAIN);
        s.create_framebuffer_of(FRAMEBUFFER, &[CHAIN_VIEW], [80, 80]);
    });
    assert_eq!(again, NOTHING);
    for command in ["vkCreateImage", "vkCreateImageView", "vkCreateSwapchainKHR", "vkGetSwapchainImagesKHR", "vkCreateFramebuffer"] {
        let refused = said(|s| {
            let _answer = answer(&[driver_says(command, VK_ERROR_OUT_OF_DEVICE_MEMORY)]);
            images(s);
            let of_the_chain = ["vkCreateSwapchainKHR", "vkGetSwapchainImagesKHR"].contains(&command);
            s.create_framebuffer_of(FRAMEBUFFER, &[if of_the_chain { CHAIN_VIEW } else { VIEW }], [65, 65]);
        });
        assert_eq!(refused, NOTHING, "{command} failed: there is no such size");
    }
}

/// A pass as the engine has one for the ground: the first part draws into images of four samples and puts
/// them together, the second one reads what came of it and draws again. The last image is as good as the
/// one that it draws to.
#[derive(Clone)]
struct Pass {
    images: Vec<VkAttachmentDescription>,
    parts: Vec<Part>,
    order: Vec<VkSubpassDependency>,
}

impl Pass {
    fn of_the_ground() -> Self {
        let image = |format, samples| VkAttachmentDescription { format, samples, ..VkAttachmentDescription::zeroed() };
        let first = Part { draws: vec![0, 1], together: vec![3, 4], depth: Some(2), ..Part::default() };
        let second = Part { reads: vec![4], draws: vec![3], keeps: vec![0], ..Part::default() };
        let between = |from, to| VkSubpassDependency {
            srcSubpass: from,
            dstSubpass: to,
            srcStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
            dstStageMask: VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT,
            srcAccessMask: 0x100,
            dstAccessMask: 0x10,
            dependencyFlags: 1,
        };
        let images = vec![image(43, 4), image(9, 4), image(127, 4), image(43, 1), image(9, 1), image(43, 1)];
        Self { images, parts: vec![first, second], order: vec![between(!0, 0), between(0, 1)] }
    }

    fn make(&self, s: &Stage, pass: u64) -> VkResult {
        s.create_render_pass_of(pass, &self.images, &self.parts, &self.order)
    }
}

const OTHER_PASS: u64 = 40;
const PROGRAMS: u64 = 41;

/// A program is made for one part of a pass, and for all passes that are like that one. Used in another part
/// or in another pass it may do anything, and most drivers do what one hopes for.
#[test]
fn e2e_a_program_draws_only_in_the_pass_it_was_made_for() {
    let _gpu = gpu_lock();
    const UNLIKE: &str = "vkCmdDraw draws in a pass unlike the one that its program was made for";
    let ground = Pass::of_the_ground();
    // The first program is for the first part of a pass, the next one for the second. What is drawn is drawn
    // in a pass that may be another one.
    let drawing = |other: &Pass, draw: &dyn Fn(&Stage)| {
        said(|s| {
            ground.make(s, PASS);
            other.make(s, OTHER_PASS);
            s.create_pipelines_for(PROGRAMS, &[(PASS, 0), (PASS, 1)]);
            s.begin(COMMANDS, ONCE);
            s.begin_render_pass(COMMANDS, OTHER_PASS, FRAMEBUFFER);
            draw(s);
        })
    };
    let bind = |s: &Stage, which: u64| s.bind_pipeline(COMMANDS, PROGRAMS + which);
    let both = |s: &Stage| {
        bind(s, 0);
        s.draw(COMMANDS);
        s.draw(COMMANDS);
        s.next_part(COMMANDS);
        bind(s, 1);
        s.draw(COMMANDS);
    };
    assert_eq!(drawing(&ground, &both), NOTHING);

    // Each in the part of the other one, also if it was bound before that began.
    let second_first = |s: &Stage| {
        bind(s, 1);
        s.draw(COMMANDS);
    };
    assert_eq!(drawing(&ground, &second_first), ["vkCmdDraw draws in part 0 and not in part 1 that its program was made for"]);
    let still_bound = |s: &Stage| {
        bind(s, 0);
        s.next_part(COMMANDS);
        s.draw(COMMANDS);
    };
    assert_eq!(drawing(&ground, &still_bound), ["vkCmdDraw draws in part 1 and not in part 0 that its program was made for"]);
    // It is where it draws that counts: here nothing is drawn, and there not before the right one is bound.
    let in_time = |s: &Stage| {
        bind(s, 1);
        bind(s, 0);
        s.draw(COMMANDS);
        bind(s, 1);
    };
    assert_eq!(drawing(&ground, &in_time), NOTHING);

    // What becomes of an image does not matter, nor how it lies in memory, nor which of two it is that differ
    // in nothing else. And what is said not to be there is not there.
    type Change = fn(&mut Pass);
    let alike: [Change; 8] = [
        |p| p.images[0].loadOp = 1,
        |p| p.images[3].storeOp = 1,
        |p| (p.images[2].stencilLoadOp, p.images[2].stencilStoreOp) = (1, 1),
        |p| (p.images[3].initialLayout, p.images[3].finalLayout) = (2, 5),
        |p| p.parts[1].draws[0] = 5,
        |p| p.parts[0].reads = vec![VK_ATTACHMENT_UNUSED; 2],
        |p| p.parts[1].together = vec![VK_ATTACHMENT_UNUSED],
        |p| p.parts[1].depth = Some(VK_ATTACHMENT_UNUSED),
    ];
    for (i, change) in alike.iter().enumerate() {
        let mut other = ground.clone();
        change(&mut other);
        assert_eq!(drawing(&other, &both), NOTHING, "change {i}");
    }
    // Everything else does.
    let unlike: [Change; 25] = [
        |p| p.images[1].flags = 1,
        |p| p.images[1].format = 10,
        |p| p.images[4].samples = 2,
        |p| p.images.push(p.images[0]),
        |p| p.images.truncate(5),
        |p| p.parts[0].reads.push(4),
        |p| p.parts[0].draws[1] = 0,
        |p| p.parts[0].draws[1] = 4,
        |p| p.parts[1].draws.insert(0, VK_ATTACHMENT_UNUSED),
        |p| p.parts[0].draws.swap(0, 1),
        |p| p.parts[0].together.swap(0, 1),
        |p| p.parts[0].together.clear(),
        |p| p.parts[0].depth = None,
        |p| p.parts[0].depth = Some(1),
        |p| p.parts[1].reads[0] = 3,
        |p| p.parts[1].keeps.clear(),
        |p| p.parts[1].keeps[0] = 1,
        |p| p.parts[1].flags = 1,
        |p| p.parts.push(p.parts[1].clone()),
        |p| p.order.truncate(1),
        |p| p.order[1].srcSubpass = !0,
        |p| p.order[0].dstSubpass = 1,
        |p| (p.order[1].srcStageMask, p.order[1].dstStageMask) = (p.order[1].dstStageMask, p.order[1].srcStageMask),
        |p| (p.order[1].srcAccessMask, p.order[1].dstAccessMask) = (0x10, 0x100),
        |p| p.order[1].dependencyFlags = 0,
    ];
    for (i, change) in unlike.iter().enumerate() {
        let mut other = ground.clone();
        change(&mut other);
        assert_eq!(drawing(&other, &both), [UNLIKE; 3], "change {i}");
    }
    // An image that is drawn to is something else than one that is read.
    let mut turned = ground.clone();
    turned.parts[1] = Part { reads: vec![3], draws: vec![4], ..turned.parts[1].clone() };
    assert_eq!(drawing(&turned, &both), [UNLIKE; 3]);
    // With a single part there is nothing that could read what was put together: it does not matter then.
    let made_for_one_drawn_in_the_other = |one: &Pass, other: &Pass| {
        said(|s| {
            one.make(s, PASS);
            other.make(s, OTHER_PASS);
            s.create_pipelines_for(PROGRAMS, &[(PASS, 0)]);
            s.begin(COMMANDS, ONCE);
            s.begin_render_pass(COMMANDS, OTHER_PASS, FRAMEBUFFER);
            bind(s, 0);
            s.draw(COMMANDS);
        })
    };
    for (parts, expected) in [(1, &NOTHING[..]), (2, &[UNLIKE][..])] {
        let [mut with, mut without] = [ground.clone(), ground.clone()];
        without.parts[0].together.clear();
        for pass in [&mut with, &mut without] {
            pass.parts.truncate(parts);
        }
        assert_eq!(made_for_one_drawn_in_the_other(&with, &without), expected, "{parts} parts");
    }
    // Which one of three images is not there does.
    let [first, second] = [[VK_ATTACHMENT_UNUSED, 3, 5], [3, VK_ATTACHMENT_UNUSED, 5]].map(|draws| {
        let mut pass = ground.clone();
        pass.parts[1].draws = draws.into();
        pass
    });
    assert_eq!(made_for_one_drawn_in_the_other(&first, &first.clone()), NOTHING);
    assert_eq!(made_for_one_drawn_in_the_other(&first, &second), [UNLIKE]);

    // A pass is gone, and another one has its handle: what was made for the first is still made for that.
    let again = |other: &Pass| {
        said(|s| {
            ground.make(s, PASS);
            s.create_pipelines_for(PROGRAMS, &[(PASS, 0), (PASS, 1)]);
            s.destroy_render_pass(PASS);
            other.make(s, PASS);
            s.begin(COMMANDS, ONCE);
            s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
            both(s);
        })
    };
    assert_eq!(again(&ground), NOTHING);
    assert_eq!(again(&turned), [UNLIKE; 3]);
    // So it is with a program.
    let made_again = said(|s| {
        ground.make(s, PASS);
        s.create_pipelines_for(PROGRAMS, &[(PASS, 0), (PASS, 1)]);
        s.destroy_pipeline(PROGRAMS);
        s.create_pipelines_for(PROGRAMS, &[(PASS, 1)]);
        s.begin(COMMANDS, ONCE);
        s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
        bind(s, 0);
        s.draw(COMMANDS);
    });
    assert_eq!(made_again, ["vkCmdDraw draws in part 0 and not in part 1 that its program was made for"]);

    // The next pass begins with its first part, in the same commands, too. What was bound before still is.
    let one_after_the_other = said(|s| {
        ground.make(s, PASS);
        s.create_pipelines_for(PROGRAMS, &[(PASS, 0), (PASS, 1)]);
        s.begin(COMMANDS, ONCE);
        for _ in 0..2 {
            s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
            both(s);
        }
        s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
        s.draw(COMMANDS);
    });
    assert_eq!(one_after_the_other, ["vkCmdDraw draws in part 0 and not in part 1 that its program was made for"]);

    // One command buffer knows nothing of another one, nor of what was recorded into it before.
    let anew = said(|s| {
        ground.make(s, PASS);
        s.create_pipelines_for(PROGRAMS, &[(PASS, 0), (PASS, 1)]);
        s.begin(COMMANDS, ONCE);
        s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
        both(s);
        s.begin(COMMANDS + 100, ONCE);
        s.begin_render_pass(COMMANDS + 100, PASS, FRAMEBUFFER);
        s.draw(COMMANDS + 100);
        s.bind_pipeline(COMMANDS + 100, PROGRAMS);
        s.draw(COMMANDS + 100);
        s.end(COMMANDS);
        s.begin(COMMANDS, ONCE);
        s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
        s.draw(COMMANDS);
    });
    assert_eq!(anew, ["vkCmdDraw without a program"; 2]);
    // Of what the driver refused to make nothing is known.
    for command in ["vkCreateRenderPass", "vkCreateGraphicsPipelines"] {
        let refused = said(|s| {
            let _answer = answer(&[driver_says(command, VK_ERROR_OUT_OF_DEVICE_MEMORY)]);
            turned.make(s, PASS);
            s.create_pipelines_for(PROGRAMS, &[(PASS, 1)]);
            s.begin(COMMANDS, ONCE);
            s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
            bind(s, 0);
            s.draw(COMMANDS);
        });
        assert_eq!(refused, NOTHING, "{command}");
    }
}

/// A framebuffer is good for all passes that are like the one it was made for, and for no other. A driver may take
/// one that is not, or none at all, and go wrong much later.
#[test]
fn e2e_a_pass_draws_only_to_what_was_made_for_it() {
    let _gpu = gpu_lock();
    const UNLIKE: &str = "vkCmdBeginRenderPass draws to a framebuffer that was made for a pass unlike this one";
    let ground = Pass::of_the_ground();
    let [mut kept, mut deep] = [ground.clone(), ground.clone()];
    kept.images[3].storeOp = 1;
    deep.parts[1].depth = Some(2);
    let drawing = |pass: &Pass, framebuffer: u64| {
        said(|s| {
            ground.make(s, PASS);
            pass.make(s, OTHER_PASS);
            s.create_framebuffer_for(FRAMEBUFFER, PASS, VIEW);
            s.begin(COMMANDS, ONCE);
            s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
            s.begin_render_pass(COMMANDS, OTHER_PASS, framebuffer);
        })
    };
    assert_eq!(drawing(&ground, FRAMEBUFFER), NOTHING);
    assert_eq!(drawing(&kept, FRAMEBUFFER), NOTHING);
    assert_eq!(drawing(&deep, FRAMEBUFFER), [UNLIKE]);
    assert_eq!(drawing(&ground, 0), ["vkCmdBeginRenderPass without a framebuffer"]);
    // It stays what it is when its pass is gone, until there is another one with the same handle.
    let later = |is_new: bool| {
        said(|s| {
            ground.make(s, PASS);
            deep.make(s, OTHER_PASS);
            s.create_framebuffer_for(FRAMEBUFFER, PASS, VIEW);
            s.destroy_render_pass(PASS);
            if is_new {
                s.destroy_framebuffer(FRAMEBUFFER);
                s.create_framebuffer_for(FRAMEBUFFER, OTHER_PASS, VIEW);
            }
            s.begin(COMMANDS, ONCE);
            s.begin_render_pass(COMMANDS, OTHER_PASS, FRAMEBUFFER);
        })
    };
    assert_eq!(later(false), [UNLIKE]);
    assert_eq!(later(true), NOTHING);
}

const SAMPLER: u64 = 60;
const OTHER_SAMPLER: u64 = 61;

/// An image that is read with a sampler: the set that leads there needs both of them.
#[test]
fn e2e_a_sampler_is_watched_like_the_image_that_it_reads() {
    let _gpu = gpu_lock();
    let make = |s: &Stage| {
        s.create_image(READ_IMAGE, [64, 64]);
        s.create_image_view(READ_VIEW, READ_IMAGE);
        s.create_sampler(SAMPLER);
        s.create_descriptor_pool(DESCRIPTORS);
        s.allocate_set(DESCRIPTORS, SET);
        s.describe_with_a_sampler(SET, READ_VIEW, SAMPLER);
        // (There has to be something in it. That came in a frame of its own, which is over.)
        s.create_buffer(BUFFER);
        s.begin(COMMANDS, ONCE);
        s.copy_to_image(COMMANDS, BUFFER, READ_IMAGE, &[(0, [0, 0], [64, 64])]);
        s.end(COMMANDS);
        submit(s);
        s.wait(&[FENCE], true);
        s.reset(FENCE);
    };
    let record = |s: &Stage| {
        s.begin(COMMANDS, ONCE);
        s.bind_set(COMMANDS, SET);
        s.end(COMMANDS);
    };
    let cases: [(Destroy, &str, &str); 4] = [
        (|s| s.destroy_sampler(SAMPLER), "a sampler is destroyed while a frame in flight uses it", "sampler"),
        (|s| s.destroy_image_view(READ_VIEW), "an image view is destroyed while a frame in flight reads it", "image view"),
        (|s| s.destroy_image(READ_IMAGE), "a image is destroyed while a frame in flight uses it", "image"),
        (
            |s| s.destroy_descriptor_pool(DESCRIPTORS),
            "a descriptor pool is destroyed while a frame in flight uses a set of it",
            "descriptor set",
        ),
    ];
    for (destroy, under_a_frame, kind) in cases {
        let in_flight = |waited: bool| {
            said(|s| {
                make(s);
                record(s);
                submit(s);
                if waited {
                    s.wait(&[FENCE], true);
                }
                destroy(s);
            })
        };
        assert_eq!(in_flight(false), [under_a_frame]);
        assert_eq!(in_flight(true), NOTHING, "{kind}, after a wait");
        let too_early = said(|s| {
            make(s);
            record(s);
            destroy(s);
            submit(s);
        });
        assert_eq!(too_early, [gone(kind)], "between recording and submission");
    }

    // Written anew, the set leads to the other sampler and no longer to the first one.
    let written_anew = |destroy: Destroy| {
        said(|s| {
            make(s);
            s.create_sampler(OTHER_SAMPLER);
            s.describe_with_a_sampler(SET, READ_VIEW, OTHER_SAMPLER);
            record(s);
            submit(s);
            destroy(s);
        })
    };
    assert_eq!(written_anew(|s| s.destroy_sampler(SAMPLER)), NOTHING);
    let early = "a sampler is destroyed while a frame in flight uses it";
    assert_eq!(written_anew(|s| s.destroy_sampler(OTHER_SAMPLER)), [early]);

    // One that is gone, one that the driver refused to make, and another one with its handle.
    for (result, expected) in
        [(None, vec![gone("sampler")]), (Some(VK_ERROR_OUT_OF_HOST_MEMORY), vec![gone("sampler")]), (Some(VK_SUCCESS), vec![])]
    {
        let got = said(|s| {
            make(s);
            s.destroy_sampler(SAMPLER);
            if let Some(result) = result {
                let _answer = answer(&[driver_says("vkCreateSampler", result)]);
                assert_eq!(s.create_sampler(SAMPLER), result);
            }
            s.describe_with_a_sampler(SET, READ_VIEW, SAMPLER);
            record(s);
            submit(s);
        });
        assert_eq!(got, expected, "{result:?}");
    }
}

/// A copy into an image needs it and the buffer, and writes to memory that is not the image's if it
/// goes beyond the end of a mip.
#[test]
fn e2e_copies_into_an_image_are_watched() {
    let _gpu = gpu_lock();
    let copy = |s: &Stage, places: &[(u32, [i32; 2], [u32; 2])]| {
        s.create_image(IMAGE, [64, 48]);
        s.create_buffer(BUFFER);
        s.begin(COMMANDS, ONCE);
        s.copy_to_image(COMMANDS, BUFFER, IMAGE, places);
        s.end(COMMANDS);
    };
    let cases: [(Destroy, &str, &str); 2] = [
        (|s| s.destroy_image(IMAGE), "a image is destroyed while a frame in flight uses it", "image"),
        (|s| s.destroy_buffer(BUFFER), "a buffer is destroyed while a frame in flight uses it", "buffer"),
    ];
    for (destroy, under_a_frame, kind) in cases {
        let in_flight = said(|s| {
            copy(s, &[(0, [0, 0], [64, 48])]);
            submit(s);
            destroy(s);
        });
        assert_eq!(in_flight, [under_a_frame]);
        let recorded = said(|s| {
            copy(s, &[(0, [0, 0], [64, 48])]);
            destroy(s);
            submit(s);
        });
        assert_eq!(recorded, [gone(kind)]);
    }

    let beyond = |end: [u32; 2], mip: u32, room: [u32; 2]| {
        format!("vkCmdCopyBufferToImage writes up to {end:?} in mip {mip} of an image, which has {room:?} pixels")
    };
    const LEFT_OF_IT: u32 = u32::MAX;
    for (places, expected) in [
        // Up to the end of each mip: 64 x 48, 32 x 24, 4 x 3, 2 x 1 (half of 3 is one), 1 x 1.
        (&[(0, [32, 40], [32, 8]), (1, [0, 0], [32, 24]), (4, [3, 2], [1, 1]), (5, [0, 0], [2, 1]), (6, [0, 0], [1, 1])][..], vec![]),
        (&[(0, [33, 0], [32, 1])], vec![beyond([65, 1], 0, [64, 48])]),
        (&[(0, [0, 40], [1, 9])], vec![beyond([1, 49], 0, [64, 48])]),
        (&[(1, [0, 0], [33, 24])], vec![beyond([33, 24], 1, [32, 24])]),
        (&[(5, [0, 0], [2, 2])], vec![beyond([2, 2], 5, [2, 1])]),
        (&[(40, [0, 1], [1, 1])], vec![beyond([1, 2], 40, [1, 1])]),
        (&[(0, [-1, 0], [8, 8])], vec![beyond([LEFT_OF_IT, 8], 0, [64, 48])]),
        // Every one of them is looked at.
        (
            &[(2, [0, 0], [16, 12]), (2, [16, 0], [16, 12]), (3, [0, 0], [8, 7])],
            vec![beyond([32, 12], 2, [16, 12]), beyond([8, 7], 3, [8, 6])],
        ),
    ] {
        assert_eq!(said(|s| copy(s, places)), expected, "{places:?}");
    }
    // Nobody has said how large this one is.
    let unknown = said(|s| {
        s.begin(COMMANDS, ONCE);
        s.copy_to_image(COMMANDS, BUFFER, IMAGE, &[(0, [0, 0], [9999, 9999])]);
    });
    assert_eq!(unknown, NOTHING);
}

/// What is drawn by the numbers of its corners needs some, in every recording anew, and they have to stay until it is
/// drawn. Programs are asked for as in any other draw.
#[test]
fn e2e_corners_are_numbered_before_they_are_drawn() {
    let _gpu = gpu_lock();
    let recording = |draw: &dyn Fn(&Stage)| {
        said(|s| {
            s.create_buffer(BUFFER);
            s.begin(COMMANDS, ONCE);
            s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
            draw(s);
        })
    };
    const NONE: &str = "vkCmdDrawIndexed without numbers of corners";
    let bind = |s: &Stage| {
        s.bind_pipeline(COMMANDS, PIPELINE);
        s.bind_numbers(COMMANDS, BUFFER);
    };
    assert_eq!(
        recording(&|s| {
            bind(s);
            s.draw_numbered(COMMANDS);
            s.draw(COMMANDS);
            s.draw_numbered(COMMANDS);
        }),
        NOTHING
    );
    assert_eq!(
        recording(&|s| {
            s.bind_pipeline(COMMANDS, PIPELINE);
            s.draw_numbered(COMMANDS);
        }),
        [NONE]
    );
    assert_eq!(
        recording(&|s| {
            s.bind_numbers(COMMANDS, BUFFER);
            s.draw_numbered(COMMANDS);
        }),
        ["vkCmdDrawIndexed without a program"]
    );
    // What was bound in the last recording is not bound in this one.
    assert_eq!(
        recording(&|s| {
            bind(s);
            s.end(COMMANDS);
            s.begin(COMMANDS, ONCE);
            s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
            s.bind_pipeline(COMMANDS, PIPELINE);
            s.draw_numbered(COMMANDS);
        }),
        [NONE]
    );
    assert_eq!(
        said(|s| {
            s.allocate(POOL, COMMANDS);
            s.create_buffer(BUFFER);
            s.begin(COMMANDS, ONCE);
            s.begin_render_pass(COMMANDS, PASS, FRAMEBUFFER);
            bind(s);
            s.draw_numbered(COMMANDS);
            s.end(COMMANDS);
            s.submit(COMMANDS, None, None, FENCE);
            s.destroy_buffer(BUFFER);
        }),
        ["a buffer is destroyed while a frame in flight uses it"]
    );
}
