//! The tools the other tests lean on: the journal of what the driver is told,
//! and answers given in its place (`atlas_vk::trace`).

#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::{answers, journal, since};
use atlas_engine::{Engine, GpuError, vulkan_trace};
use atlas_frame::{Features, Frame, OutputMode};
use atlas_math::DVec3;
use atlas_vk::{VK_ERROR_DEVICE_LOST, VK_ERROR_OUT_OF_DEVICE_MEMORY, VK_TIMEOUT};
use e2e::{engine, globe_frame, gpu_lock, orbit_view, surface_engine};

const SDR: OutputMode = OutputMode::SdrSrgb;

fn frame(eng: &Engine) -> Frame {
    let (w, h) = eng.size();
    globe_frame(&orbit_view(20.0, 10.0, 2.0, 45.0, w, h, DVec3::new(1.0, 0.2, 0.3)), Features::NONE, 0, SDR)
}

#[test]
fn e2e_the_journal_holds_every_call_with_its_arguments() {
    let _gpu = gpu_lock();
    let mut eng = engine(96, 64, SDR);
    let f = frame(&eng);
    eng.render(&f).unwrap();
    let before = vulkan_trace::counts();
    let journal = journal::record();
    eng.render(&f).unwrap();
    let lines = journal.take();
    // As many lines as calls, in the order in which a frame is made.
    let calls = since(&before);
    assert_eq!(lines.len() as u64, calls.iter().map(|(_, n)| n).sum::<u64>());
    for (name, n) in calls {
        assert_eq!(lines.iter().filter(|l| l.starts_with(&format!("{name}("))).count() as u64, n, "{name}");
    }
    let at = |name: &str| lines.iter().position(|l| l.starts_with(&format!("{name}("))).unwrap_or_else(|| panic!("no {name}: {lines:#?}"));
    assert!(at("vkBeginCommandBuffer") < at("vkCmdDraw") && at("vkCmdDraw") < at("vkEndCommandBuffer"));
    // Numbers, structures with what they point to, handles by role.
    assert!(lines[at("vkCmdDraw")].starts_with("vkCmdDraw(VkCommandBuffer#1, 3, 1, 0, 0)"), "{}", lines[at("vkCmdDraw")]);
    let pass = &lines[at("vkCmdBeginRenderPass")];
    assert!(pass.contains("extent: VkExtent2D { width: 96, height: 64 }"), "{pass}");
    let submit = &lines[at("vkQueueSubmit")];
    assert!(submit.contains("pCommandBuffers: [VkCommandBuffer#1]") && submit.ends_with("VkFence#1)"), "{submit}");
    assert!(lines[at("vkWaitForFences")].contains("1, [VkFence#1], 1, "), "{}", lines[at("vkWaitForFences")]);
    // Nothing is written once nobody listens any more, or again.
    drop(journal);
    eng.render(&f).unwrap();
    let journal = journal::record();
    assert_eq!(journal.take(), [""; 0]);
}

#[test]
fn e2e_the_driver_says_what_it_is_told_to_say() {
    let _gpu = gpu_lock();
    let mut eng = engine(96, 64, SDR);
    let f = frame(&eng);
    eng.render(&f).unwrap();
    let wait = |after, times| answers::Answer { command: "vkWaitForFences", after, times, result: VK_TIMEOUT, done: false };
    {
        // The second and third wait time out; the first and fourth do not.
        let answers = answers::answer(&[wait(1, 2)]);
        let got: Vec<bool> = (0..4).map(|_| eng.render(&f).is_ok()).collect();
        assert_eq!((got, answers.given()), (vec![true, false, false, true], 2));
    }
    // Dropped: the driver speaks for itself, also where an answer was left over.
    {
        let answers = answers::answer(&[wait(0, 100)]);
        assert_eq!(eng.render(&f).err(), Some(GpuError::Timeout));
        assert_eq!(answers.given(), 1);
    }
    eng.render(&f).unwrap();
    // `done`: the driver has done its work, only its word is changed.
    let submit = |done| answers::Answer { command: "vkQueueSubmit", after: 0, times: 1, result: VK_ERROR_DEVICE_LOST, done };
    for done in [false, true] {
        let mut eng = engine(96, 64, SDR);
        let journal = journal::record();
        let _answers = answers::answer(&[submit(done)]);
        assert_eq!(eng.render(&f).err(), Some(GpuError::Vk { call: "vkQueueSubmit", result: VK_ERROR_DEVICE_LOST }));
        assert_eq!(journal.take().iter().filter(|l| l.starts_with("vkQueueSubmit(")).count(), 1);
    }
    // Start-up can fail as well.
    let _answers = answers::answer(&[answers::Answer {
        command: "vkAllocateMemory",
        after: 1,
        times: 1,
        result: VK_ERROR_OUT_OF_DEVICE_MEMORY,
        done: false,
    }]);
    let lib = e2e::vulkan_library();
    let refused = Engine::new(&atlas_engine::EngineConfig::offscreen(96, 64, SDR, lib.as_deref()));
    assert_eq!(refused.err(), Some(GpuError::Vk { call: "vkAllocateMemory", result: VK_ERROR_OUT_OF_DEVICE_MEMORY }));
}

#[test]
fn e2e_the_surface_is_what_it_is_told_to_be() {
    let _gpu = gpu_lock();
    let plain = surface_engine(640, 360, SDR).size();
    {
        let _changed = answers::change_surface_capabilities(|caps| (caps.currentExtent.width, caps.currentExtent.height) = (320, 200));
        let mut eng = surface_engine(640, 360, SDR);
        assert_eq!(eng.size(), (320, 200));
        assert_eq!(eng.render(&frame(&eng)).unwrap().presents, 1);
    }
    assert_eq!(surface_engine(640, 360, SDR).size(), plain);
}
