//! What a CPU driver without a window never says: that a swapchain is
//! suboptimal or out of date, that the surface is gone, that waiting failed.
//! On a phone these are everyday life. The driver's answers are given in its
//! place (`atlas_vk::trace::answers`); everything else is the real thing.
//!
//! Every test here also ends with the order watch: whatever the driver says,
//! no object may be used or destroyed out of turn (`gpu_lock`).

#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, answer, change_surface_capabilities};
use atlas_engine::vulkan_trace::{self, journal};
use atlas_engine::{Engine, FRAMES_IN_FLIGHT, GpuError, OnTheWay, SurfaceSource};
use atlas_frame::{Features, Frame, OutputMode};
use atlas_math::DVec3;
use atlas_vk::*;
use e2e::{OWN_SIZE, Rng, decode_rgb8, engine, globe_frame, gpu_lock, orbit_view, surface_engine};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const SDR: OutputMode = OutputMode::SdrSrgb;

/// The frame an application builds: for the size the engine has now.
fn frame(eng: &Engine) -> Frame {
    let (w, h) = eng.size();
    globe_frame(&orbit_view(20.0, 10.0, 2.0, 45.0, w.max(1), h.max(1), DVec3::new(1.0, 0.2, 0.3)), Features::GRATICULE, 0, SDR)
}

fn says(command: &'static str, times: u64, result: VkResult, done: bool) -> Answer {
    Answer { command, after: 0, times, result, done }
}

/// How often `name` was called while `f` ran.
fn calls(name: &str, f: impl FnOnce()) -> u64 {
    let before = vulkan_trace::counts();
    f();
    vulkan_trace::since(&before).iter().find(|(n, _)| *n == name).map_or(0, |(_, c)| *c)
}

fn shows(eng: &mut Engine) -> u32 {
    let f = frame(eng);
    eng.render(&f).expect("render").presents
}

#[test]
fn e2e_a_driver_that_always_says_suboptimal_costs_no_rebuild() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, SDR);
    assert_eq!(shows(&mut eng), 1);
    // A phone held sideways: true for every frame, and no new swapchain would
    // change it.
    for command in ["vkQueuePresentKHR", "vkAcquireNextImageKHR"] {
        let _answers = answer(&[says(command, 1000, VK_SUBOPTIMAL_KHR, true)]);
        let idle = calls("vkDeviceWaitIdle", || {
            let built = calls("vkCreateSwapchainKHR", || (0..40).for_each(|n| assert_eq!(shows(&mut eng), 1, "{command}, frame {n}")));
            assert_eq!(built, 0, "{command}: a swapchain was built for nothing");
        });
        assert_eq!(idle, 0, "{command}");
    }
}

#[test]
fn e2e_suboptimal_means_a_rebuild_when_the_surface_has_changed() {
    let _gpu = gpu_lock();
    static CHANGE: AtomicU32 = AtomicU32::new(0);
    CHANGE.store(0, Ordering::Relaxed);
    let _changed = change_surface_capabilities(|c| match CHANGE.load(Ordering::Relaxed) {
        1 => c.currentExtent = VkExtent2D { width: 400, height: 240 },
        2 => c.currentTransform = VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR << 1, // turned by 90 degrees
        _ => {}
    });
    let mut eng = surface_engine(640, 360, SDR);
    assert_eq!(shows(&mut eng), 1);
    for change in [1, 2, 0] {
        CHANGE.store(change, Ordering::Relaxed);
        let _answers = answer(&[says("vkQueuePresentKHR", 1000, VK_SUBOPTIMAL_KHR, true)]);
        // The first frame is told, the next is on a new swapchain (one may be
        // skipped when it was built for the old size), then all is quiet.
        let built = calls("vkCreateSwapchainKHR", || {
            for _ in 0..3 {
                shows(&mut eng);
            }
        });
        assert_eq!(built, 1, "change {change}");
        assert_eq!(eng.size() == (400, 240), change == 1);
        assert_eq!(calls("vkCreateSwapchainKHR", || (0..10).for_each(|_| assert_eq!(shows(&mut eng), 1))), 0, "change {change}");
    }
}

#[test]
fn e2e_out_of_date_is_not_shown_and_the_next_frame_is() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, SDR);
    for command in ["vkAcquireNextImageKHR", "vkQueuePresentKHR"] {
        assert_eq!(shows(&mut eng), 1);
        let f = frame(&eng);
        {
            let _answers = answer(&[says(command, 1, VK_ERROR_OUT_OF_DATE_KHR, command == "vkQueuePresentKHR")]);
            assert_eq!(eng.render(&f).expect(command).presents, 0, "{command}");
        }
        let next = eng.render(&f).expect("the frame after");
        assert_eq!((next.presents, next.swapchain_recreations), (1, 1), "{command}");
        assert_eq!(eng.render(&f).unwrap().swapchain_recreations, 0);
    }
}

/// The size changes with every frame while a window is dragged larger. Each
/// frame is built for the size the engine reports, and each is shown.
#[test]
fn e2e_every_frame_is_shown_while_the_window_changes_size() {
    let _gpu = gpu_lock();
    static STEP: AtomicU32 = AtomicU32::new(0);
    STEP.store(0, Ordering::Relaxed);
    let _changed = change_surface_capabilities(|c| {
        let n = STEP.load(Ordering::Relaxed);
        c.currentExtent = VkExtent2D { width: 400 + 8 * n, height: 300 + 4 * n };
    });
    let mut eng = surface_engine(400, 300, SDR);
    for n in 1..=30 {
        STEP.store(n, Ordering::Relaxed);
        // The window system reports it; the numbers are the surface's own.
        eng.resize(1, 1).expect("resize");
        assert_eq!(eng.size(), (400 + 8 * n, 300 + 4 * n), "known before the frame is built");
        assert_eq!(shows(&mut eng), 1, "step {n}");
    }
}

/// The time of a frame comes with a later one, and whoever wants to know of which has a note of it back. In four hundred frames the window changes
/// its size now and then, the driver says that all is out of date before or after a frame, and a frame has another size than the window: then
/// a slot is used for nothing, or two times are read at once. What comes back is always what was noted of the frame whose time was read
/// last, or nothing. And it is nothing for no more than the first two frames that are shown after each of these, and at the beginning.
#[test]
fn e2e_a_time_comes_back_with_what_was_noted_of_its_frame() {
    let _gpu = gpu_lock();
    static WIDER: AtomicU32 = AtomicU32::new(0);
    WIDER.store(0, Ordering::Relaxed);
    let _changed = change_surface_capabilities(|c| {
        c.currentExtent = VkExtent2D { width: 160 + WIDER.load(Ordering::Relaxed), height: 100 };
    });
    let mut eng = surface_engine(160, 100, SDR);
    assert_eq!(eng.set_gpu_timing(true), Ok(true));
    let journal = journal::record();
    let argument = |call: &str, command: &str, n: usize| -> Option<usize> {
        call.strip_prefix(command)?.strip_prefix('(')?.strip_suffix(')')?.split(", ").nth(n)?.parse().ok()
    };
    let (mut rng, mut on_the_way) = (Rng(0x0711_e5ca_1e00), OnTheWay::default());
    // Which frame has written each pair of times last, and of which one was read last.
    let (mut written, mut read) = ([None; FRAMES_IN_FLIGHT], None);
    let (mut known, mut unknown, mut since) = (0, [0; 5], 0);
    for number in 0..400u32 {
        let what = (rng.unit() * 24.0) as usize;
        let mut f = frame(&eng);
        let _answers = match what {
            1 => Some(answer(&[says("vkAcquireNextImageKHR", 1, VK_ERROR_OUT_OF_DATE_KHR, false)])),
            2 => Some(answer(&[says("vkQueuePresentKHR", 1, VK_ERROR_OUT_OF_DATE_KHR, true)])),
            3 => {
                WIDER.store(rng.next_u64() as u32 % 40, Ordering::Relaxed);
                eng.resize(1, 1).expect("resize");
                f = frame(&eng);
                None
            }
            4 => {
                f = globe_frame(&orbit_view(20.0, 10.0, 2.0, 45.0, 90, 70, DVec3::X), Features::GRATICULE, 0, SDR);
                None
            }
            _ => None,
        };
        let stats = eng.render(&f).expect("render");
        for call in journal.take() {
            if let Some(first) = argument(&call, "vkGetQueryPoolResults", 2) {
                read = written[first / 2];
            }
            if let Some(query) = argument(&call, "vkCmdWriteTimestamp", 3) {
                written[query / 2] = Some(number);
            }
        }
        since = if stats.presents == 0 {
            0
        } else if stats.swapchain_recreations > 0 {
            1
        } else {
            since + 1
        };
        match on_the_way.drawn(&stats, number) {
            Some(of) => {
                assert_eq!(read, Some(of), "frame {number}");
                known += 1;
            }
            None => {
                assert!(
                    since <= FRAMES_IN_FLIGHT,
                    "frame {number}: nothing comes back, and {since} were shown since anything has happened"
                );
                unknown[what.min(4)] += 1;
            }
        }
    }
    println!("{known} are known, not known: {unknown:?}");
    assert!(known > 150 && unknown.iter().all(|times| *times > 0), "{known}, {unknown:?}");
}

#[test]
fn e2e_a_lost_surface_is_replaced_and_nothing_is_compiled_again() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, SDR);
    assert!(eng.capture_next_frame());
    let f = frame(&eng);
    eng.render(&f).unwrap();
    let picture = decode_rgb8(eng.pixel_layout(), eng.pixels());
    let objects = eng.gpu_stats();
    let size = eng.size();
    // It can be noticed at any of these calls. The last two happen in a rebuild.
    for (command, done, rebuild) in [
        ("vkAcquireNextImageKHR", false, false),
        ("vkQueuePresentKHR", true, false),
        ("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", false, true),
        ("vkCreateSwapchainKHR", false, true),
    ] {
        for _ in 0..FRAMES_IN_FLIGHT + 1 {
            assert_eq!(eng.render(&f).unwrap().presents, 1);
        }
        if rebuild {
            eng.resize(size.0, size.1).unwrap();
        }
        {
            let _answers = answer(&[says(command, 1, VK_ERROR_SURFACE_LOST_KHR, done)]);
            assert_eq!(eng.render(&f).err(), Some(GpuError::SurfaceLost), "{command}");
        }
        assert_eq!(eng.size(), (0, 0), "there is nothing to draw on");
        // It stays lost, without bothering the driver.
        let before = vulkan_trace::counts();
        assert_eq!(eng.render(&f).err(), Some(GpuError::SurfaceLost));
        assert_eq!(eng.resize(10, 10).err(), Some(GpuError::SurfaceLost));
        assert!(!eng.capture_next_frame());
        assert_eq!(vulkan_trace::since(&before), [], "{command}");

        eng.attach_surface(SurfaceSource::HEADLESS).expect(command);
        assert_eq!(eng.size(), size);
        assert!(eng.capture_next_frame());
        let stats = eng.render(&f).unwrap();
        assert_eq!((stats.presents, stats.pipelines_created), (1, 0), "{command}: the programs were kept");
        assert!(decode_rgb8(eng.pixel_layout(), eng.pixels()) == picture, "{command}: another picture");
    }
    assert_eq!(eng.gpu_stats().live_objects, objects.live_objects, "nothing was left behind");
    assert_eq!(eng.gpu_stats().live_bytes, objects.live_bytes);
}

/// An application that leaves the screen lets go of the surface first and
/// brings another when it is back.
#[test]
fn e2e_a_surface_can_be_let_go_and_another_attached() {
    let _gpu = gpu_lock();
    let created = |name| vulkan_trace::counts().iter().find(|(n, _)| *n == name).map_or(0, |(_, c)| *c);
    let mut eng = surface_engine(640, 360, SDR);
    let balance = created("vkCreateHeadlessSurfaceEXT") - created("vkDestroySurfaceKHR");
    for round in 0..3 {
        for _ in 0..3 {
            assert_eq!(shows(&mut eng), 1, "round {round}");
        }
        // Frames are in flight here.
        eng.detach_surface().expect("detach");
        assert_eq!(created("vkCreateHeadlessSurfaceEXT") - created("vkDestroySurfaceKHR"), balance - 1);
        assert_eq!(eng.render(&frame(&eng)).err(), Some(GpuError::SurfaceLost));
        eng.detach_surface().expect("letting go twice is no mistake");
        eng.attach_surface(SurfaceSource::HEADLESS).expect("attach");
        assert_eq!(created("vkCreateHeadlessSurfaceEXT") - created("vkDestroySurfaceKHR"), balance);
    }
    // A new surface that fails leaves the engine without one, not broken.
    {
        let _answers = answer(&[says("vkCreateHeadlessSurfaceEXT", 1, VK_ERROR_OUT_OF_HOST_MEMORY, false)]);
        assert!(eng.attach_surface(SurfaceSource::HEADLESS).is_err());
        assert_eq!(eng.render(&frame(&eng)).err(), Some(GpuError::SurfaceLost));
    }
    eng.attach_surface(SurfaceSource::HEADLESS).expect("attach");
    assert_eq!(shows(&mut eng), 1);
    // An offscreen engine has none.
    let mut offscreen = e2e::engine(64, 48, SDR);
    assert_eq!(offscreen.detach_surface().err(), Some(GpuError::NoTarget));
    assert_eq!(offscreen.attach_surface(SurfaceSource::HEADLESS).err(), Some(GpuError::NoTarget));
}

/// After a wait that has failed nobody knows what the GPU still uses. So it is the end, also if it was not a picture that waited:
/// whoever copies corners to where a frame may read them waits for that frame, too.
#[test]
fn e2e_a_failed_wait_is_the_end_whoever_waits() {
    let _gpu = gpu_lock();
    for copies in [false, true] {
        let wait = |eng: &mut Engine| if copies { eng.put_corners(0, &[]).map(|_| ()) } else { eng.wait_for_frames() };
        let mut eng = surface_engine(640, 360, SDR);
        for _ in 0..3 {
            shows(&mut eng);
        }
        let f = frame(&eng);
        let _answers = answer(&[says("vkWaitForFences", 1, VK_ERROR_OUT_OF_HOST_MEMORY, false)]);
        let refused = GpuError::Vk { call: "vkWaitForFences", result: VK_ERROR_OUT_OF_HOST_MEMORY };
        assert_eq!(wait(&mut eng), Err(refused));
        assert_eq!((eng.render(&f).err(), wait(&mut eng)), (Some(GpuError::Failed), Err(GpuError::Failed)));
    }
}

/// A wait that fails (out of memory, say) proves nothing about the frames in
/// flight: what they use must stay.
#[test]
fn e2e_a_failed_wait_destroys_nothing() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, SDR);
    for _ in 0..3 {
        shows(&mut eng);
    }
    eng.resize(640, 360).unwrap();
    let f = frame(&eng);
    let _answers = answer(&[says("vkDeviceWaitIdle", 1000, VK_ERROR_OUT_OF_HOST_MEMORY, false)]);
    let before = vulkan_trace::counts();
    let refused = Some(GpuError::Vk { call: "vkDeviceWaitIdle", result: VK_ERROR_OUT_OF_HOST_MEMORY });
    assert_eq!(eng.render(&f).err(), refused);
    assert_eq!(eng.render(&f).err(), Some(GpuError::Failed));
    drop(eng);
    let destroyed: Vec<_> =
        vulkan_trace::since(&before).into_iter().filter(|(n, _)| n.starts_with("vkDestroy") || n.starts_with("vkFree")).collect();
    assert_eq!(destroyed, [], "destroyed while the GPU may be using it");
}

#[test]
fn e2e_a_surface_that_can_no_longer_be_copied_ends_the_capture() {
    let _gpu = gpu_lock();
    static COPYABLE: AtomicU32 = AtomicU32::new(1);
    COPYABLE.store(1, Ordering::Relaxed);
    let _changed = change_surface_capabilities(|c| {
        if COPYABLE.load(Ordering::Relaxed) == 0 {
            c.supportedUsageFlags &= !VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
        }
    });
    let mut eng = surface_engine(640, 360, SDR);
    assert!(eng.capture_next_frame());
    COPYABLE.store(0, Ordering::Relaxed);
    let copies = calls("vkCmdCopyImageToBuffer", || {
        let stats = eng.render(&frame(&eng)).unwrap();
        assert_eq!((stats.presents, stats.readback_bytes), (1, 0));
    });
    assert_eq!(copies, 0, "an image that cannot be copied from was copied");
    assert!(eng.pixels().is_empty() && !eng.capture_next_frame());
    // And once it can be again.
    COPYABLE.store(1, Ordering::Relaxed);
    eng.resize(640, 360).unwrap();
    shows(&mut eng);
    assert!(eng.capture_next_frame());
    assert!(eng.render(&frame(&eng)).unwrap().readback_bytes > 0);
}

#[test]
fn e2e_swapchain_images_are_made_for_copying_only_once_somebody_captures() {
    let _gpu = gpu_lock();
    let journal = journal::record();
    let usage = |journal: &journal::Recording| -> Vec<bool> {
        let lines = journal.take();
        let made = lines.iter().filter(|l| l.starts_with("vkCreateSwapchainKHR("));
        made.map(|l| {
            let copied = format!("imageUsage: {},", VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT);
            let drawn = format!("imageUsage: {VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT},");
            assert!(l.contains(&copied) || l.contains(&drawn), "{l}");
            l.contains(&copied)
        })
        .collect()
    };
    let mut eng = surface_engine(640, 360, SDR);
    shows(&mut eng);
    eng.resize(640, 360).unwrap();
    shows(&mut eng);
    assert_eq!(usage(&journal), [false, false]);
    assert!(eng.capture_next_frame());
    shows(&mut eng);
    shows(&mut eng);
    assert!(eng.capture_next_frame());
    shows(&mut eng);
    assert_eq!(usage(&journal), [true], "one new swapchain for the first capture, none for the second");
}

#[test]
fn e2e_a_surface_beyond_the_devices_limits_is_refused_until_it_fits() {
    let _gpu = gpu_lock();
    static WIDTH: AtomicU32 = AtomicU32::new(320);
    WIDTH.store(320, Ordering::Relaxed);
    let _changed = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: WIDTH.load(Ordering::Relaxed), height: 16 });
    let mut eng = surface_engine(320, 16, SDR);
    assert_eq!(shows(&mut eng), 1);
    let max = eng.device().max_target_dimension;
    WIDTH.store(max + 1, Ordering::Relaxed);
    eng.resize(1, 1).unwrap();
    let made = calls("vkCreateSwapchainKHR", || {
        for _ in 0..3 {
            assert_eq!(eng.render(&frame(&eng)).err(), Some(GpuError::TargetTooLarge { max }));
        }
    });
    assert_eq!(made, 0);
    WIDTH.store(320, Ordering::Relaxed);
    eng.resize(1, 1).unwrap();
    assert_eq!(shows(&mut eng), 1);
}

#[test]
fn e2e_a_window_without_area_costs_nothing_and_comes_back() {
    let _gpu = gpu_lock();
    static AREA: AtomicU32 = AtomicU32::new(1);
    AREA.store(1, Ordering::Relaxed);
    // (A window with a size of its own, on every driver: see `window_with_a_size_of_its_own`.)
    let _changed = change_surface_capabilities(|c| {
        let has_area = AREA.load(Ordering::Relaxed) != 0;
        c.currentExtent = if has_area { OWN_SIZE } else { VkExtent2D { width: 0, height: 0 } };
    });
    let mut eng = surface_engine(640, 360, SDR);
    let size = eng.size();
    shows(&mut eng);
    AREA.store(0, Ordering::Relaxed);
    eng.resize(0, 0).unwrap();
    assert_eq!(eng.size(), (0, 0));
    assert_eq!(shows(&mut eng), 0);
    // Minimised: the surface is asked for its size, and that is all.
    let before = vulkan_trace::counts();
    for _ in 0..5 {
        assert_eq!(shows(&mut eng), 0);
    }
    assert_eq!(vulkan_trace::since(&before), [("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", 5)]);
    AREA.store(1, Ordering::Relaxed);
    assert_eq!(shows(&mut eng), 0, "built for nothing; from now on the size is known again");
    assert_eq!(eng.size(), size);
    assert_eq!(shows(&mut eng), 1);
}

/// Some windows have no size of their own but that of what is drawn (Wayland's, and Mesa's surface
/// without one): they get what the application asks for, no more than they can take, and no less.
#[test]
fn e2e_a_surface_may_leave_its_size_to_the_engine() {
    let _gpu = gpu_lock();
    let _changed = change_surface_capabilities(|c| {
        c.currentExtent = VkExtent2D { width: u32::MAX, height: u32::MAX };
        c.minImageExtent = VkExtent2D { width: 16, height: 8 };
        c.maxImageExtent = VkExtent2D { width: 700, height: 500 };
    });
    let mut eng = surface_engine(320, 200, SDR);
    assert_eq!((eng.size(), shows(&mut eng)), ((320, 200), 1));
    for (asked, given) in [((400, 100), (400, 100)), ((5000, 90), (700, 90)), ((1, 1), (16, 8)), ((64, 4000), (64, 500))] {
        eng.resize(asked.0, asked.1).unwrap();
        assert_eq!(eng.size(), given, "{asked:?}");
        let built = calls("vkCreateSwapchainKHR", || (0..4).for_each(|_| assert_eq!(shows(&mut eng), 1, "{asked:?}")));
        assert_eq!(built, 1, "{asked:?}");
        // What is shown is the picture that an engine without a surface draws in that size.
        let f = frame(&eng);
        assert!(eng.capture_next_frame());
        eng.render(&f).unwrap();
        let mut offscreen = engine(given.0, given.1, SDR);
        offscreen.render(&f).unwrap();
        let shown = decode_rgb8(eng.pixel_layout(), eng.pixels());
        assert!(shown == decode_rgb8(offscreen.pixel_layout(), offscreen.pixels()), "{asked:?}: another picture");
    }
}

/// The time limit is for the whole call, not for each wait in it.
#[test]
fn e2e_all_waits_of_a_frame_share_one_deadline() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, SDR);
    for _ in 0..FRAMES_IN_FLIGHT + 1 {
        shows(&mut eng);
    }
    let limit = Duration::from_millis(700);
    eng.set_frame_timeout(limit);
    assert!(eng.capture_next_frame());
    eng.resize(640, 360).unwrap();
    let journal = journal::record();
    shows(&mut eng);
    // The timeouts handed to Vulkan, in order: both slots, the next image, the
    // capture.
    let given: Vec<u64> = journal
        .take()
        .iter()
        .filter_map(|l| {
            if let Some(rest) = l.strip_prefix("vkWaitForFences(") {
                return rest.trim_end_matches(')').rsplit(", ").next()?.parse().ok();
            }
            l.strip_prefix("vkAcquireNextImageKHR(")?.split(", ").nth(2)?.parse().ok()
        })
        .collect();
    assert!(given.len() >= 3, "{given:?}");
    assert!(given[0] as u128 <= limit.as_nanos(), "{given:?}");
    assert!(given.windows(2).all(|w| w[1] < w[0]), "each wait gets what is left: {given:?}");
}
