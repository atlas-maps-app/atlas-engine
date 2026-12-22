//! Ordinary calls, one after the other, in an order that is not the usual one:
//! a frame times out and the target is resized, a capture is asked for while
//! another is under way, a frame comes too late for the size it was built for.

#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, answer};
use atlas_engine::vulkan_trace::{journal, order};
use atlas_engine::{Engine, GpuError};
use atlas_frame::{Features, Frame, OutputMode};
use atlas_math::DVec3;
use atlas_vk::*;
use e2e::{engine, globe_frame, gpu_lock, orbit_view, surface_engine};

const SDR: OutputMode = OutputMode::SdrSrgb;

fn frame_of(width: u32, height: u32) -> Frame {
    globe_frame(&orbit_view(20.0, 10.0, 2.0, 45.0, width, height, DVec3::new(1.0, 0.2, 0.3)), Features::GRATICULE, 0, SDR)
}

fn frame(eng: &Engine) -> Frame {
    frame_of(eng.size().0, eng.size().1)
}

/// The driver never hears of the call that gets this answer.
fn instead(command: &'static str, after: u64, result: VkResult) -> Answer {
    Answer { command, after, times: 1, result, done: false }
}

#[test]
fn e2e_a_resize_waits_for_a_frame_that_timed_out() {
    let _gpu = gpu_lock();
    let mut eng = engine(96, 64, SDR);
    let f = frame(&eng);
    {
        let _slow = answer(&[instead("vkWaitForFences", 0, VK_TIMEOUT)]);
        assert_eq!(eng.render(&f).err(), Some(GpuError::Timeout));
    }
    // The frame may still be drawing: into the target that goes away now.
    eng.resize(64, 96).unwrap();
    assert_eq!(order::take_violations(), [""; 0]);
    // If it does not finish in time the target stays, and the next try works.
    let f = frame(&eng);
    {
        let _slow = answer(&[Answer { times: 2, ..instead("vkWaitForFences", 0, VK_TIMEOUT) }]);
        assert_eq!(eng.render(&f).err(), Some(GpuError::Timeout));
        assert_eq!(eng.resize(32, 32), Err(GpuError::Timeout));
    }
    assert_eq!(eng.size(), (64, 96));
    eng.render(&f).unwrap();
    assert_eq!(eng.pixels().len(), 64 * 96 * 4);
}

#[test]
fn e2e_after_a_resize_there_are_no_pixels_until_the_next_frame() {
    let _gpu = gpu_lock();
    let mut eng = engine(96, 64, SDR);
    assert!(eng.pixels().is_empty());
    for (width, height) in [(64, 96), (96, 64)] {
        eng.render(&frame(&eng)).unwrap();
        assert!(!eng.pixels().is_empty());
        eng.resize(width, height).unwrap();
        // What the new buffer holds is no picture.
        assert!(eng.pixels().is_empty(), "{} bytes that nobody has written", eng.pixels().len());
    }
}

/// Number of the line in which `command` is called with `argument`, after `from`.
fn find(lines: &[String], from: usize, command: &str, argument: &str) -> usize {
    let hit = |l: &String| l.starts_with(&format!("{command}(")) && l.contains(argument);
    from + lines[from..].iter().position(hit).unwrap_or_else(|| panic!("no {command} with {argument} after line {from}: {lines:#?}"))
}

/// There is one buffer for captures. A second frame may not be copied into it
/// while the first still might be, although it has a frame slot of its own.
#[test]
fn e2e_a_capture_waits_for_the_one_before() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, SDR);
    let f = frame(&eng);
    for _ in 0..3 {
        assert!(eng.capture_next_frame());
        eng.render(&f).unwrap();
    }
    let picture = eng.pixels().to_vec();
    let journal = journal::record();
    assert!(eng.capture_next_frame());
    // Both frame slots are free now, so the first wait is for the capture.
    let slow = answer(&[instead("vkWaitForFences", 0, VK_TIMEOUT)]);
    assert_eq!(eng.render(&f).err(), Some(GpuError::Timeout));
    assert_eq!(slow.given(), 1);
    drop(slow);
    assert!(eng.pixels().is_empty(), "the GPU may still be writing them");
    let lines = journal.take();
    find(&lines, 0, "vkCmdCopyImageToBuffer", "VkBuffer#1");
    let submitted = &lines[find(&lines, 0, "vkQueueSubmit", "")];
    let fence = submitted[submitted.rfind("VkFence#").unwrap()..].trim_end_matches(')').to_string();

    assert!(eng.capture_next_frame());
    assert_eq!(eng.render(&f).unwrap().presents, 1);
    let lines = journal.take();
    let waited = find(&lines, 0, "vkWaitForFences", &format!("[{fence}]"));
    let copied = find(&lines, 0, "vkCmdCopyImageToBuffer", "VkBuffer#1");
    let next = find(&lines, 0, "vkQueueSubmit", "");
    assert!(!lines[next].contains(&fence), "the other slot: {}", lines[next]);
    assert!(waited < copied && waited < next, "copied into while the frame before may be: {lines:#?}");
    assert_eq!(eng.pixels(), picture);
}

/// No image is free yet, or the swapchain has to be made anew first: the frame
/// is not shown, and the capture is of the next one that is.
#[test]
fn e2e_a_capture_is_of_the_next_frame_that_is_shown() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, SDR);
    let f = frame(&eng);
    assert!(eng.capture_next_frame());
    let bytes = eng.render(&f).unwrap().readback_bytes;
    assert_ne!(bytes, 0);
    // "Not ready" is what a time limit of zero gets instead of "timeout".
    for (answered, expected) in
        [(VK_TIMEOUT, Err(GpuError::Timeout)), (VK_NOT_READY, Err(GpuError::Timeout)), (VK_ERROR_OUT_OF_DATE_KHR, Ok(0))]
    {
        assert_eq!(eng.render(&f).unwrap().readback_bytes, 0);
        assert!(eng.capture_next_frame());
        {
            let _busy = answer(&[instead("vkAcquireNextImageKHR", 0, answered)]);
            assert_eq!(eng.render(&f).map(|s| s.presents), expected, "{answered}");
        }
        let next = eng.render(&f).unwrap_or_else(|e| panic!("{e} after {answered}"));
        assert_eq!((next.presents, next.readback_bytes), (1, bytes), "after {answered}");
        assert_eq!(eng.pixels().len() as u64, bytes);
        // Once asked, once captured.
        assert_eq!(eng.render(&f).unwrap().readback_bytes, 0);
    }
}

#[test]
fn e2e_a_frame_for_another_size_in_either_direction_is_not_drawn() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, SDR);
    let (w, h) = eng.size();
    let mut off = engine(96, 64, SDR);
    for (dw, dh) in [(0, 1), (1, 0), (1, 1)] {
        for (late, small) in
            [(frame_of(w - dw, h - dh), frame_of(96 - dw, 64 - dh)), (frame_of(w + dw, h + dh), frame_of(96 + dw, 64 + dh))]
        {
            let journal = journal::record();
            assert_eq!(eng.render(&late).unwrap().presents, 0);
            // No image is taken for it either: nobody would give it back.
            let lines = journal.take();
            assert!(!lines.iter().any(|l| l.starts_with("vkAcquire") || l.starts_with("vkCmd") || l.starts_with("vkQueue")), "{lines:#?}");
            assert_eq!(off.render(&small).err(), Some(GpuError::FrameMismatch));
            assert_eq!(journal.take(), [""; 0]);
        }
    }
    let f = frame(&eng);
    assert_eq!(eng.render(&f).unwrap().presents, 1);
}
