//! Starting on a device that is not as good as this one: a command fails, or
//! is missing; a limit is lower, a queue sits elsewhere, a surface cannot be
//! presented to. What the driver says is changed (`atlas_vk::trace::answers`);
//! the engine has to refuse in time and leave nothing behind.

#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, Report, answer, change_reports, change_surface_capabilities};
use atlas_engine::vulkan_trace::journal::{self, Recording};
use atlas_engine::vulkan_trace::order;
use atlas_engine::{Engine, EngineConfig, GpuError, SurfaceSource};
use atlas_frame::{Features, OutputMode};
use atlas_math::DVec3;
use atlas_vk::*;
use e2e::{engine, globe_frame, gpu_lock, orbit_view, surface_engine, vulkan_library};
use std::collections::BTreeMap;

const SDR: OutputMode = OutputMode::SdrSrgb;

fn start(presenting: bool, width: u32, height: u32) -> Result<Engine, GpuError> {
    let lib = vulkan_library();
    let surface = presenting.then_some(SurfaceSource::HEADLESS);
    Engine::new(&EngineConfig { surface, ..EngineConfig::offscreen(width, height, SDR, lib.as_deref()) })
}

/// Why it does not start.
fn refused(presenting: bool, width: u32, height: u32) -> GpuError {
    start(presenting, width, height).err().expect("this must not start")
}

/// What `f` tells the driver.
fn told(f: impl FnOnce()) -> Vec<String> {
    let journal = journal::record();
    f();
    journal.take()
}

fn command(line: &str) -> &str {
    line.split_once('(').expect("a call").0
}

/// Whether the command returns something that says so when it fails.
fn can_fail(command: &str) -> bool {
    let silent = [
        "vkGetPhysicalDeviceProperties",
        "vkGetPhysicalDeviceQueueFamilyProperties",
        "vkGetPhysicalDeviceMemoryProperties",
        "vkGetPhysicalDeviceFormatProperties",
        "vkGetDeviceQueue",
        "vkGetBufferMemoryRequirements",
        "vkGetImageMemoryRequirements",
        "vkFreeMemory",
    ];
    !silent.contains(&command) && !command.starts_with("vkDestroy") && !command.starts_with("vkCmd")
}

const FAILURE: VkResult = VK_ERROR_OUT_OF_HOST_MEMORY;

/// Requires that `lines`, the whole life of an engine, destroy all that they
/// create, once, children before parents. `failed` is a call that did nothing.
fn assert_nothing_left(lines: &[String], failed: Option<usize>, what: &str) {
    // What was created and not destroyed, by the name of the command that does.
    let mut left: BTreeMap<String, i64> = BTreeMap::new();
    let mut gone: Vec<&str> = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let name = command(line);
        let destroyer = match name {
            "vkAllocateMemory" => "vkFreeMemory".to_string(),
            "vkCreateGraphicsPipelines" => "vkDestroyPipeline".to_string(),
            "vkCreateHeadlessSurfaceEXT" => "vkDestroySurfaceKHR".to_string(),
            // (Command buffers go with their pool.)
            _ if name.starts_with("vkCreate") => name.replace("vkCreate", "vkDestroy"),
            "vkFreeMemory" => name.to_string(),
            _ if name.starts_with("vkDestroy") => name.to_string(),
            _ => continue,
        };
        if destroyer == name {
            *left.entry(destroyer).or_default() -= 1;
            gone.push(name);
        } else if Some(n) != failed {
            *left.entry(destroyer).or_default() += 1;
        }
    }
    left.retain(|_, n| *n != 0);
    assert!(left.is_empty(), "{what}: created and not destroyed (or destroyed twice, if negative): {left:?}");
    // Whatever belongs to a device before the device, a swapchain before its
    // surface, and the instance after everything.
    let at = |name: &str| gone.iter().position(|g| *g == name);
    let last_of = |name: &str| gone.iter().rposition(|g| *g == name);
    if let Some(device) = at("vkDestroyDevice") {
        let after: Vec<&&str> = gone[device + 1..].iter().filter(|g| !["vkDestroySurfaceKHR", "vkDestroyInstance"].contains(g)).collect();
        assert!(after.is_empty(), "{what}: destroyed after their device: {after:?}");
    }
    assert!(last_of("vkDestroySwapchainKHR") < at("vkDestroySurfaceKHR").or(Some(gone.len())), "{what}: {gone:?}");
    if let Some(instance) = at("vkDestroyInstance") {
        assert_eq!(instance + 1, gone.len(), "{what}: destroyed after their instance: {:?}", &gone[instance + 1..]);
    }
}

/// Runs `life`, which starts an engine, does something with it and drops it,
/// once for every call that something consists of, with that call failing.
/// Returns how many there were.
///
/// `life` gets the journal, and the call that is going to fail; it returns the
/// lines from before the calls in question, and theirs.
fn fail_each_call(what: &str, life: impl Fn(&Recording, Option<&str>) -> [Vec<String>; 2]) -> usize {
    let whole_life = |failing: Option<&str>| {
        let journal = journal::record();
        let [before, during] = life(&journal, failing);
        let tried = before.len()..before.len() + during.len();
        ([before, during, journal.take()].concat(), tried)
    };
    // Once without a failure: which calls are there?
    let (lines, tried) = whole_life(None);
    assert_nothing_left(&lines, None, what);
    let mut failed = 0;
    for n in tried.filter(|n| can_fail(command(&lines[*n]))) {
        let name: &'static str = String::leak(command(&lines[n]).to_string());
        let nth = lines[..n].iter().filter(|l| command(l) == name).count();
        // The driver never hears of the call.
        let _answer = answer(&[Answer { command: name, after: nth as u64, times: 1, result: FAILURE, done: false }]);
        let what = format!("{what}, {} failing", lines[n]);
        let (after, _) = whole_life(Some(&lines[n]));
        assert_eq!(command(&after[n]), name, "{what}: another course of events");
        // Without `vkDestroyDevice` neither the device nor the instance below
        // it can be destroyed; that alone is left behind, on purpose.
        if name == "vkGetDeviceProcAddr" && nth == 0 {
            assert!(after[n + 1..].is_empty(), "{what}: {after:#?}");
        } else {
            assert_nothing_left(&after, Some(n), &what);
        }
        assert_eq!(order::take_violations(), [""; 0], "{what}");
        failed += 1;
    }
    failed
}

#[test]
fn e2e_a_start_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    for (presenting, at_least) in [(false, 70), (true, 85)] {
        let failed = fail_each_call(if presenting { "presenting" } else { "offscreen" }, |journal, failing| {
            let engine = start(presenting, 640, 360);
            let calls = [vec![], journal.take()];
            let Some(line) = failing else {
                engine.expect("a start");
                return calls;
            };
            let error = engine.err().unwrap_or_else(|| panic!("started all the same, without {line}"));
            let name = command(line);
            let expected = match name {
                "vkGetDeviceProcAddr" => format!("MissingCommand({})", line.split(", ").nth(1).unwrap().trim_end_matches(')')),
                "vkGetPhysicalDeviceSurfaceSupportKHR" => "NoPresentationDevice".to_string(),
                _ => format!("Vk {{ call: {name:?}, result: {FAILURE} }}"),
            };
            assert_eq!(format!("{error:?}"), expected, "{line}");
            calls
        });
        assert!(failed >= at_least, "only {failed} calls were made to fail");
    }
}

#[test]
fn e2e_a_rebuild_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let picture = |eng: &Engine| {
        let (w, h) = eng.size();
        globe_frame(&orbit_view(20.0, 10.0, 2.0, 45.0, w, h, DVec3::new(1.0, 0.2, 0.3)), Features::NONE, 0, SDR)
    };
    // A swapchain, with a frame in flight. The error is final.
    let failed = fail_each_call("a new swapchain", |journal, failing| {
        let mut eng = surface_engine(640, 360, SDR);
        let f = picture(&eng);
        eng.render(&f).unwrap();
        let before = journal.take();
        let rebuilt = eng.resize(640, 360).and_then(|()| eng.render(&f));
        match failing {
            None => assert_eq!(rebuilt.map(|s| s.swapchain_recreations), Ok(1)),
            Some(line) => assert!(rebuilt.is_err(), "went on without {line}"),
        }
        [before, journal.take()]
    });
    assert!(failed >= 10, "only {failed} calls were made to fail");
    // An offscreen target. The engine has none afterwards, and can get one.
    let failed = fail_each_call("another size", |journal, failing| {
        let mut eng = engine(96, 64, SDR);
        let small = picture(&eng);
        eng.render(&small).unwrap();
        let before = journal.take();
        let resized = eng.resize(48, 80);
        let calls = [before, journal.take()];
        let Some(line) = failing else {
            resized.expect("another size");
            return calls;
        };
        assert!(resized.is_err(), "went on without {line}");
        if eng.render(&small).is_err() {
            assert!(eng.pixels().is_empty(), "{line}");
            eng.resize(96, 64).unwrap_or_else(|e| panic!("{e} after {line}"));
            eng.render(&small).unwrap_or_else(|e| panic!("{e} after {line}"));
        }
        assert_eq!(eng.pixels().len(), 96 * 64 * 4);
        calls
    });
    assert!(failed >= 8, "only {failed} calls were made to fail");
}

/// The first frame is when the driver gets the programs. An error is final, as
/// in a rebuild.
#[test]
fn e2e_a_first_frame_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let failed = fail_each_call("a first frame", |journal, failing| {
        let mut eng = engine(96, 64, SDR);
        let f = globe_frame(&orbit_view(20.0, 10.0, 2.0, 45.0, 96, 64, DVec3::new(1.0, 0.2, 0.3)), Features::NONE, 0, SDR);
        let before = journal.take();
        let objects = eng.gpu_stats().live_objects;
        let drawn = eng.render(&f).map(|s| s.pipelines_created);
        let calls = [before, journal.take()];
        let Some(line) = failing else {
            assert_eq!(drawn, Ok(1));
            assert_eq!(eng.gpu_stats().live_objects, objects + 1, "the pipeline is all that stays");
            return calls;
        };
        assert_eq!(drawn, Err(GpuError::Vk { call: String::leak(command(line).to_string()), result: FAILURE }));
        if command(line).starts_with("vkCreate") {
            assert_eq!(eng.gpu_stats().live_objects, objects, "what was made for a pipeline that failed is gone at once: {line}");
        }
        calls
    });
    assert!(failed >= 8, "only {failed} calls were made to fail");
}

/// The queue the device is made with is one that draws, wherever it is.
#[test]
fn e2e_the_device_is_made_with_the_family_that_draws() {
    let _gpu = gpu_lock();
    let _changed = change_reports(|report| {
        if let Report::QueueFamilies(families) = report {
            // As on many cards, one for copies only is listed first.
            let copies = VkQueueFamilyProperties { queueCount: 1, queueFlags: 0x4, ..VkQueueFamilyProperties::zeroed() };
            families.insert(0, copies);
        }
    });
    // (This driver has no such family: it must not hear of it.)
    let _answer = answer(&[Answer { command: "vkCreateDevice", after: 0, times: 1, result: FAILURE, done: false }]);
    let lines = told(|| assert_eq!(refused(false, 64, 64), GpuError::Vk { call: "vkCreateDevice", result: FAILURE }));
    let made: Vec<&String> = lines.iter().filter(|l| command(l) == "vkCreateDevice").collect();
    assert_eq!(made.len(), 1);
    assert!(made[0].contains("queueFamilyIndex: 1, queueCount: 1, pQueuePriorities: [1]"), "{}", made[0]);
}

#[test]
fn e2e_a_device_that_cannot_present_or_is_too_old_is_refused() {
    let _gpu = gpu_lock();
    let ask = "vkGetPhysicalDeviceSurfaceSupportKHR";
    // It says no (the driver does not answer, and "no" is what is there
    // before); it fails, whatever it wrote.
    for (result, done) in [(VK_SUCCESS, false), (VK_ERROR_SURFACE_LOST_KHR, true)] {
        let _answer = answer(&[Answer { command: ask, after: 0, times: 100, result, done }]);
        assert_eq!(refused(true, 640, 360), GpuError::NoPresentationDevice, "{result}");
        assert!(start(false, 64, 64).is_ok(), "nobody asks without a surface");
    }
    let _changed = change_reports(|report| {
        if let Report::Device(device) = report {
            device.apiVersion = VK_API_VERSION_1_0;
        }
    });
    for presenting in [false, true] {
        let lines = told(|| assert_eq!(refused(presenting, 640, 360), GpuError::VulkanTooOld(VK_API_VERSION_1_0)));
        assert!(!lines.iter().any(|l| command(l) == "vkCreateDevice"), "{lines:#?}");
    }
}

/// A target has to fit the image, the framebuffer and the viewport, each of
/// which has limits of its own, and what the format allows.
#[test]
fn e2e_a_target_keeps_to_every_limit() {
    let _gpu = gpu_lock();
    const MAX: u32 = 200;
    type Lower = fn(&mut VkPhysicalDeviceLimits);
    let limits: [(&str, Lower); 5] = [
        ("image", |l| l.maxImageDimension2D = MAX),
        ("framebuffer width", |l| l.maxFramebufferWidth = MAX),
        ("framebuffer height", |l| l.maxFramebufferHeight = MAX),
        ("viewport width", |l| l.maxViewportDimensions[0] = MAX),
        ("viewport height", |l| l.maxViewportDimensions[1] = MAX),
    ];
    let refuses = |width, height, max| {
        let lines = told(|| assert_eq!(refused(false, width, height), GpuError::TargetTooLarge { max }, "{width} x {height}"));
        assert!(!lines.iter().any(|l| command(l) == "vkCreateImage"), "refused only after it was made");
    };
    for (name, lower) in limits {
        let _changed = change_reports(move |report| {
            if let Report::Device(device) = report {
                lower(&mut device.limits);
            }
        });
        assert_eq!(engine(MAX, MAX, SDR).device().max_target_dimension, MAX, "{name}");
        refuses(MAX + 1, 1, MAX);
        refuses(1, MAX + 1, MAX);
    }
    let _changed = change_reports(|report| {
        if let Report::Image(image) = report {
            image.maxExtent = VkExtent3D { width: 300, height: MAX, depth: 1 };
        }
    });
    engine(300, MAX, SDR);
    refuses(301, 1, MAX);
    refuses(1, MAX + 1, MAX);
}

/// The surface says what it can show, the device what images it can make. A
/// swapchain is both.
#[test]
fn e2e_a_swapchain_is_only_what_the_device_can_make() {
    let _gpu = gpu_lock();
    let ask = "vkGetPhysicalDeviceImageFormatProperties";
    let make = "vkCreateSwapchainKHR";
    {
        // Images of this format are smaller here than the largest target.
        let _changed = change_reports(|report| {
            if let Report::Image(image) = report {
                image.maxExtent = VkExtent3D { width: 200, height: 100, depth: 1 };
            }
        });
        let _large = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 201, height: 100 });
        let lines = told(|| assert_eq!(refused(true, 201, 100), GpuError::TargetTooLarge { max: 100 }));
        assert!(!lines.iter().any(|l| command(l) == make), "refused only after it was made");
        let _fits = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 200, height: 100 });
        assert!(surface_engine(200, 100, SDR).swapchain().unwrap().can_capture);
    }
    // It can draw to such images and not copy from them: then no picture can be
    // captured, and that is all.
    let cannot = answer(&[Answer { command: ask, after: 1, times: 1000, result: VK_ERROR_FORMAT_NOT_SUPPORTED, done: false }]);
    let mut started = None;
    let lines = told(|| started = Some(surface_engine(640, 360, SDR)));
    let usages: Vec<&str> = lines.iter().filter(|l| command(l) == ask).map(|l| l.split(", ").nth(4).unwrap()).collect();
    let draw = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT;
    assert_eq!(usages, [draw.to_string(), (draw | VK_IMAGE_USAGE_TRANSFER_SRC_BIT).to_string()]);
    assert_eq!(cannot.given(), 1);
    let mut eng = started.unwrap();
    assert!(!eng.swapchain().unwrap().can_capture && !eng.capture_next_frame());
    let (w, h) = eng.size();
    let f = globe_frame(&orbit_view(20.0, 10.0, 2.0, 45.0, w, h, DVec3::new(1.0, 0.2, 0.3)), Features::NONE, 0, SDR);
    let stats = eng.render(&f).unwrap();
    assert_eq!((stats.presents, stats.readback_bytes), (1, 0));
}

/// The CPU reads the pixels without telling the driver first, which takes
/// memory that is coherent. If there is none, there is no engine.
#[test]
fn e2e_pixels_are_read_from_coherent_memory_only() {
    let _gpu = gpu_lock();
    for lost in [VK_MEMORY_PROPERTY_HOST_COHERENT_BIT, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT] {
        let _changed = change_reports(move |report| {
            if let Report::Memory(memory) = report {
                memory.memoryTypes.iter_mut().for_each(|t| t.propertyFlags &= !lost);
            }
        });
        assert_eq!(refused(false, 64, 64), GpuError::NoMemoryType, "without {lost}");
    }
    // Cached is only a wish: reading is faster then.
    let _changed = change_reports(|report| {
        if let Report::Memory(memory) = report {
            memory.memoryTypes.iter_mut().for_each(|t| t.propertyFlags &= !VK_MEMORY_PROPERTY_HOST_CACHED_BIT);
        }
    });
    engine(64, 64, SDR);
}

/// A driver may make more images than it was asked for. The engine has room
/// for eight.
#[test]
fn e2e_no_more_swapchain_images_than_there_is_room_for() {
    let _gpu = gpu_lock();
    let room = atlas_gpu::MAX_SWAPCHAIN_IMAGES as u32;
    // The engine asks for one more than the surface needs: as many as fit.
    let _needed = change_surface_capabilities(move |caps| caps.minImageCount = room - 1);
    {
        // Really made, drawn to and shown.
        let mut eng = surface_engine(640, 360, SDR);
        assert_eq!(eng.swapchain().unwrap().images, room);
        let (w, h) = eng.size();
        let f = globe_frame(&orbit_view(20.0, 10.0, 2.0, 45.0, w, h, DVec3::new(1.0, 0.2, 0.3)), Features::NONE, 0, SDR);
        assert_eq!(eng.render(&f).unwrap().presents, 1);
    }
    // More, or so it is said: the driver has eight, and never writes more.
    for claimed in [room + 1, room + 2, u32::MAX] {
        let _changed = change_reports(move |report| {
            if let Report::SwapchainImages(count) = report {
                *count = claimed;
            }
        });
        assert_eq!(refused(true, 640, 360), GpuError::TooManySwapchainImages(claimed));
    }
}
