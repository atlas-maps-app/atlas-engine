//! What the driver is told, word for word.
//!
//! A wrong access mask, a layout that does not match, a barrier recorded before
//! the copy it belongs to: a CPU driver ignores all of it, draws the right
//! picture, and counts the same commands. A phone's GPU does not. So the lists
//! below say what a steady frame of each kind consists of, command by command
//! with every argument, and why each has to be what it is. They are built from
//! the constants of `atlas_vk` (whose values `xtask abi` compares with the C
//! header), so that they can be read next to the Vulkan specification.
//!
//! Handles are numbered in the order in which they appear in a list. What
//! depends on the driver (formats, sizes, image counts) is not written down
//! here but compared with what the driver offers.

#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Report, change_reports};
use atlas_engine::vulkan_trace::{journal, order};
use atlas_engine::{Engine, EngineConfig, FRAMES_IN_FLIGHT, PixelLayout, Settings, SurfaceSource, build_frame, target_format};
use atlas_frame::{Features, Frame, MAX_PUSH_BYTES, OutputMode};
use atlas_gpu::Gpu;
use atlas_math::DVec3;
use atlas_vk::*;
use e2e::{engine, globe_frame, gpu_lock, orbit_view, surface_engine, vulkan_library};

const SDR: OutputMode = OutputMode::SdrSrgb;

fn frame(eng: &Engine) -> Frame {
    let (w, h) = eng.size();
    globe_frame(&orbit_view(20.0, 10.0, 2.0, 45.0, w, h, DVec3::new(1.0, 0.2, 0.3)), Features::ALL, 0, eng.output())
}

/// A line without its time limit (the last number), which is never the same.
/// It has to be there and to be finite.
fn without_time_limit(line: &str) -> String {
    let (at, end) = match line.split_once('(').map(|(name, _)| name) {
        Some("vkWaitForFences") => (line.rfind(", ").unwrap() + 2, line.len() - 1),
        Some("vkAcquireNextImageKHR") => {
            let at = line.match_indices(", ").nth(1).unwrap().0 + 2;
            (at, at + line[at..].find(',').unwrap())
        }
        _ => return line.to_string(),
    };
    let limit: u64 = line[at..end].parse().unwrap_or_else(|_| panic!("no time limit: {line}"));
    assert!(limit < u64::MAX, "waits for ever: {line}");
    format!("{}TIME{}", &line[..at], &line[end..])
}

/// What `f` tells the driver.
fn told(f: impl FnOnce()) -> Vec<String> {
    let journal = journal::record();
    f();
    journal.take().iter().map(|l| without_time_limit(l)).collect()
}

/// The one line in which `command` is called.
fn line<'a>(lines: &'a [String], command: &str) -> &'a str {
    let calls: Vec<&String> = lines.iter().filter(|l| l.starts_with(&format!("{command}("))).collect();
    assert_eq!(calls.len(), 1, "{command}: {calls:#?}");
    calls[0]
}

#[track_caller]
fn assert_lines(got: &[String], expected: &[String], what: &str) {
    for (n, (g, e)) in got.iter().zip(expected).enumerate() {
        assert_eq!(g, e, "{what}, command {n}");
    }
    assert_eq!(got.len(), expected.len(), "{what}: {got:#?}");
}

/// One layer and one level of colour: all there is of a target.
fn whole_image() -> String {
    format!(
        "VkImageSubresourceRange {{ aspectMask: {VK_IMAGE_ASPECT_COLOR_BIT}, baseMipLevel: 0, levelCount: 1, baseArrayLayer: 0, layerCount: 1 }}"
    )
}

/// From `begin` to the end of the render pass: the same for every target.
fn drawing(cmd: &str, size: (u32, u32), push_bytes: usize) -> Vec<String> {
    let (w, h) = size;
    let area = format!("VkRect2D {{ offset: VkOffset2D {{ x: 0, y: 0 }}, extent: VkExtent2D {{ width: {w}, height: {h} }} }}");
    // Must be the stages the layout names for these bytes: all of them, for a
    // range is only defined for the stages it was pushed to.
    let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
    vec![
        // Recorded anew for every frame.
        format!(
            "vkBeginCommandBuffer({cmd}, VkCommandBufferBeginInfo {{ flags: {VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT}, pInheritanceInfo: null }})"
        ),
        // All of the target; black and opaque where no part draws.
        format!(
            "vkCmdBeginRenderPass({cmd}, VkRenderPassBeginInfo {{ renderPass: VkRenderPass#1, framebuffer: FRAMEBUFFER, \
             renderArea: {area}, clearValueCount: 1, pClearValues: [[0, 0, 0, 1]] }}, {VK_SUBPASS_CONTENTS_INLINE})"
        ),
        // Both are dynamic state: undefined until set in this command buffer.
        format!("vkCmdSetViewport({cmd}, 0, 1, [VkViewport {{ x: 0, y: 0, width: {w}, height: {h}, minDepth: 0, maxDepth: 1 }}])"),
        format!("vkCmdSetScissor({cmd}, 0, 1, [{area}])"),
        format!("vkCmdBindPipeline({cmd}, {VK_PIPELINE_BIND_POINT_GRAPHICS}, PIPELINE)"),
        format!("vkCmdPushConstants({cmd}, VkPipelineLayout#1, {stages}, 0, {push_bytes}, data)"),
        // One triangle that covers the screen, without a vertex buffer.
        format!("vkCmdDraw({cmd}, 3, 1, 0, 0)"),
        format!("vkCmdEndRenderPass({cmd})"),
    ]
}

/// The copy into the readback buffer, and then what makes it visible to the CPU.
fn readback(cmd: &str, size: (u32, u32)) -> [String; 2] {
    let (w, h) = size;
    [
        // Rows without gaps, from the layout the image is in at this point.
        format!(
            "vkCmdCopyImageToBuffer({cmd}, IMAGE, {VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL}, VkBuffer#1, 1, \
             [VkBufferImageCopy {{ bufferOffset: 0, bufferRowLength: 0, bufferImageHeight: 0, \
             imageSubresource: VkImageSubresourceLayers {{ aspectMask: {VK_IMAGE_ASPECT_COLOR_BIT}, mipLevel: 0, baseArrayLayer: 0, layerCount: 1 }}, \
             imageOffset: VkOffset3D {{ x: 0, y: 0, z: 0 }}, imageExtent: VkExtent3D {{ width: {w}, height: {h}, depth: 1 }} }}])"
        ),
        // After the copy, or it orders nothing: from the transfer's write to
        // what the CPU reads. A fence alone does not make memory visible.
        format!(
            "vkCmdPipelineBarrier({cmd}, {VK_PIPELINE_STAGE_TRANSFER_BIT}, {VK_PIPELINE_STAGE_HOST_BIT}, 0, 0, null, 1, \
             [VkBufferMemoryBarrier {{ srcAccessMask: {VK_ACCESS_TRANSFER_WRITE_BIT}, dstAccessMask: {VK_ACCESS_HOST_READ_BIT}, \
             srcQueueFamilyIndex: {VK_QUEUE_FAMILY_IGNORED}, dstQueueFamilyIndex: {VK_QUEUE_FAMILY_IGNORED}, \
             buffer: VkBuffer#1, offset: 0, size: {VK_WHOLE_SIZE} }}], 0, null)"
        ),
    ]
}

/// A change of layout between two transfers, or the first after the pass.
fn layout_change(cmd: &str, before: u32, access: u32, old: u32, new: u32) -> String {
    format!(
        "vkCmdPipelineBarrier({cmd}, {VK_PIPELINE_STAGE_TRANSFER_BIT}, {before}, 0, 0, null, 0, null, 1, \
         [VkImageMemoryBarrier {{ srcAccessMask: 0, dstAccessMask: {access}, oldLayout: {old}, newLayout: {new}, \
         srcQueueFamilyIndex: {VK_QUEUE_FAMILY_IGNORED}, dstQueueFamilyIndex: {VK_QUEUE_FAMILY_IGNORED}, image: IMAGE, \
         subresourceRange: {} }}])",
        whole_image()
    )
}

fn wait_and_reset(fence: &str) -> [String; 2] {
    // For all of one fence; then unsignalled again, for the next submission.
    [format!("vkWaitForFences(VkDevice#1, 1, [{fence}], {VK_TRUE}, TIME)"), format!("vkResetFences(VkDevice#1, 1, [{fence}])")]
}

fn with(lines: Vec<String>, names: &[(&str, &str)]) -> Vec<String> {
    lines.into_iter().map(|l| names.iter().fold(l, |l, (from, to)| l.replace(from, to))).collect()
}

#[test]
fn e2e_an_offscreen_frame_is_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let mut eng = engine(96, 64, SDR);
    let f = frame(&eng);
    eng.render(&f).unwrap();
    let got = told(|| {
        eng.render(&f).unwrap();
    });
    let cmd = "VkCommandBuffer#1";
    let mut expected = drawing(cmd, (96, 64), f.packets()[0].push_len as usize);
    // The pass itself leaves the image ready to be copied from.
    expected.extend(readback(cmd, (96, 64)));
    expected.push(format!("vkEndCommandBuffer({cmd})"));
    // Nothing to wait for and nobody to tell, except through the fence.
    expected.push(format!(
        "vkQueueSubmit(VkQueue#1, 1, [VkSubmitInfo {{ waitSemaphoreCount: 0, pWaitSemaphores: null, pWaitDstStageMask: null, \
         commandBufferCount: 1, pCommandBuffers: [{cmd}], signalSemaphoreCount: 0, pSignalSemaphores: null }}], VkFence#1)"
    ));
    expected.extend(wait_and_reset("VkFence#1"));
    let names = [("FRAMEBUFFER", "VkFramebuffer#1"), ("PIPELINE", "VkPipeline#1"), ("IMAGE", "VkImage#1")];
    assert_lines(&got, &with(expected, &names), "offscreen");
}

/// A frame whose world is drawn smaller: first that, as any picture of its size is drawn, and then a pass that reads it.
#[test]
fn e2e_an_enlarged_frame_is_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let (size, cmd) = ((160, 120), "VkCommandBuffer#1");
    let mut eng = engine(size.0, size.1, SDR);
    let mut f = Frame::new();
    f.scale = 0.7;
    let view = orbit_view(20.0, 10.0, 2.0, 45.0, size.0, size.1, DVec3::new(1.0, 0.2, 0.3));
    build_frame(&mut f, &view, &Settings { features: Features::ALL, tier: 0, output: SDR }).unwrap();
    let [width, height] = f.world.expect("a smaller world");
    // What it is made with, but for the programs.
    let made = told(|| {
        eng.render(&f).unwrap();
    });
    let format = target_format(SDR).0;
    // Its pass leaves the image as it was drawn: what comes next is said below.
    assert_eq!(line(&made, "vkCreateRenderPass"), render_pass(format, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL));
    // Between four pixels the mean of them, and at the edge of the image no other colour.
    let edge = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
    let sampler = line(&made, "vkCreateSampler");
    for part in [
        format!("magFilter: {VK_FILTER_LINEAR}, minFilter: {VK_FILTER_LINEAR}, mipmapMode: 0, "),
        format!("addressModeU: {edge}, addressModeV: {edge}, addressModeW: {edge}, mipLodBias: 0, anisotropyEnable: {VK_FALSE}, "),
        format!("unnormalizedCoordinates: {VK_FALSE} }}"),
    ] {
        assert!(sampler.contains(&part), "{part}\nis missing in\n{sampler}");
    }
    // Drawn to and read by programs. (Tests copy it as well.)
    let usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
    let image = line(&made, "vkCreateImage");
    let (across, down) = size;
    for part in [
        format!("format: {format}, extent: VkExtent3D {{ width: {across}, height: {down}, depth: 1 }}, mipLevels: 1, arrayLayers: 1, "),
        format!("tiling: {VK_IMAGE_TILING_OPTIMAL}, usage: {usage}, sharingMode: {VK_SHARING_MODE_EXCLUSIVE}, "),
    ] {
        assert!(image.contains(&part), "{part}\nis missing in\n{image}");
    }
    // It is read as the barrier below leaves it.
    let written = line(&made, "vkUpdateDescriptorSets");
    assert!(written.contains(&format!("imageLayout: {VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL} ")), "{written}");

    let got = told(|| {
        eng.render(&f).unwrap();
    });
    let names = [("FRAMEBUFFER", "VkFramebuffer#1"), ("PIPELINE", "VkPipeline#1")];
    let mut expected = with(drawing(cmd, (width, height), f.packets()[0].push_len as usize), &names);
    // What the pass has drawn is there before a program reads it. Not a stage more: the corners of the next pass need not wait.
    expected.push(format!(
        "vkCmdPipelineBarrier({cmd}, {VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT}, {VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT}, 0, 0, null, 0, null, 1, \
         [VkImageMemoryBarrier {{ srcAccessMask: {VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT}, dstAccessMask: {VK_ACCESS_SHADER_READ_BIT}, \
         oldLayout: {VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL}, newLayout: {VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}, \
         srcQueueFamilyIndex: {VK_QUEUE_FAMILY_IGNORED}, dstQueueFamilyIndex: {VK_QUEUE_FAMILY_IGNORED}, image: VkImage#1, \
         subresourceRange: {} }}])",
        whole_image()
    ));
    // The engine's own pass to the target, with a program that has a layout of its own.
    let second = [
        ("VkRenderPass#1", "VkRenderPass#2"),
        ("FRAMEBUFFER", "VkFramebuffer#2"),
        ("PIPELINE", "VkPipeline#2"),
        ("VkPipelineLayout#1", "VkPipelineLayout#2"),
    ];
    let mut enlarging = with(drawing(cmd, size, 16), &second);
    enlarging.remove(0);
    enlarging[4] = format!("vkCmdPushConstants({cmd}, VkPipelineLayout#2, {VK_SHADER_STAGE_VERTEX_BIT}, 0, 16, data)");
    let graphics = VK_PIPELINE_BIND_POINT_GRAPHICS;
    enlarging.insert(4, format!("vkCmdBindDescriptorSets({cmd}, {graphics}, VkPipelineLayout#2, 0, 1, [VkDescriptorSet#1], 0, null)"));
    expected.extend(enlarging);
    expected.extend(with(readback(cmd, size).to_vec(), &[("IMAGE,", "VkImage#2,")]));
    expected.push(format!("vkEndCommandBuffer({cmd})"));
    let until = expected.len();
    assert_lines(&got[..until], &expected, "enlarged");
    // From there on it is like any other.
    let commands: Vec<&str> = got[until..].iter().map(|line| line.split_once('(').expect("a call").0).collect();
    assert_eq!(commands, ["vkQueueSubmit", "vkWaitForFences", "vkResetFences"]);
}

/// The names of what one presented frame uses.
struct Uses {
    /// The frame slot's own command buffer, fence and semaphore.
    cmd: String,
    fence: String,
    acquired: String,
    /// The image's own semaphore and framebuffer.
    rendered: String,
    framebuffer: String,
}

/// Names for frames that drew into these images: slots take turns, and names
/// are given in the order in which things are mentioned.
fn uses(images: &[u32]) -> Vec<Uses> {
    fn name(seen: &mut Vec<(bool, u32)>, kind: &str, thing: (bool, u32)) -> String {
        let at = seen.iter().position(|s| *s == thing).unwrap_or_else(|| {
            seen.push(thing);
            seen.len() - 1
        });
        format!("{kind}#{}", at + 1)
    }
    let (mut semaphores, mut framebuffers) = (Vec::new(), Vec::new());
    let one = |(n, &image): (usize, &u32)| {
        let slot = (n % FRAMES_IN_FLIGHT) as u32;
        Uses {
            cmd: format!("VkCommandBuffer#{}", slot + 1),
            fence: format!("VkFence#{}", slot + 1),
            acquired: name(&mut semaphores, "VkSemaphore", (false, slot)),
            framebuffer: name(&mut framebuffers, "VkFramebuffer", (true, image)),
            rendered: name(&mut semaphores, "VkSemaphore", (true, image)),
        }
    };
    images.iter().enumerate().map(one).collect()
}

fn presented(uses: &Uses, image: u32, size: (u32, u32), push_bytes: usize, captured: bool) -> Vec<String> {
    let Uses { cmd, fence, acquired, rendered, framebuffer } = uses;
    // The slot's last frame must be over before anything of the slot is used
    // again; and an image is only asked for when all else is ready.
    let mut lines = wait_and_reset(fence).to_vec();
    lines.push(format!("vkAcquireNextImageKHR(VkDevice#1, VkSwapchainKHR#1, TIME, {acquired}, null, out)"));
    lines.extend(drawing(cmd, size, push_bytes));
    if captured {
        // The pass has left the image as the display wants it, and has ordered
        // the transfer stage after it: hence that stage, and no access, here.
        // The old layout is the real one: UNDEFINED would allow the driver to
        // throw the picture away.
        let transfer = VK_PIPELINE_STAGE_TRANSFER_BIT;
        let (shown, copied) = (VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL);
        lines.push(layout_change(cmd, transfer, VK_ACCESS_TRANSFER_READ_BIT, shown, copied));
        lines.extend(readback(cmd, size));
        // Back again: an image may be presented in that layout only. Nothing
        // after it in the queue needs to wait: the present waits for the
        // semaphore, which covers everything.
        lines.push(layout_change(cmd, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, 0, copied, shown));
    }
    lines.push(format!("vkEndCommandBuffer({cmd})"));
    // Drawing waits until the display has let go of the image: at the stage
    // that first writes to it (clearing is part of it), which is also the one
    // the render pass starts its own dependency from. Any later one, and the
    // frame is drawn into an image that is still on show.
    let wait_stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
    lines.push(format!(
        "vkQueueSubmit(VkQueue#1, 1, [VkSubmitInfo {{ waitSemaphoreCount: 1, pWaitSemaphores: [{acquired}], \
         pWaitDstStageMask: [{wait_stage}], commandBufferCount: 1, pCommandBuffers: [{cmd}], \
         signalSemaphoreCount: 1, pSignalSemaphores: [{rendered}] }}], {fence})"
    ));
    // Shown when it is drawn.
    lines.push(format!(
        "vkQueuePresentKHR(VkQueue#1, VkPresentInfoKHR {{ waitSemaphoreCount: 1, pWaitSemaphores: [{rendered}], \
         swapchainCount: 1, pSwapchains: [VkSwapchainKHR#1], pImageIndices: [{image}], pResults: null }})"
    ));
    if captured {
        lines.extend(wait_and_reset(fence)); // the caller reads the pixels next
    }
    with(lines, &[("FRAMEBUFFER", framebuffer), ("PIPELINE", "VkPipeline#1"), ("IMAGE", "VkImage#1")])
}

/// Frames take turns: each waits for the one *two* frames ago, so the CPU
/// prepares a frame while the GPU draws the one before.
#[test]
fn e2e_presented_frames_are_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, SDR);
    let f = frame(&eng);
    let (size, push) = (eng.size(), f.packets()[0].push_len as usize);
    for _ in 0..6 {
        eng.render(&f).unwrap();
    }
    order::take_images_acquired();
    let mut images = Vec::new();
    let got = told(|| {
        for _ in 0..6 {
            assert_eq!(eng.render(&f).unwrap().presents, 1);
            images.push(order::take_images_acquired().trailing_zeros());
        }
    });
    assert_eq!(FRAMES_IN_FLIGHT, 2, "with one the GPU runs dry between frames; each more shows a frame later");
    let names = uses(&images);
    let expected: Vec<String> = names.iter().zip(&images).flat_map(|(uses, image)| presented(uses, *image, size, push, false)).collect();
    assert_lines(&got, &expected, "presented");
}

#[test]
fn e2e_a_captured_frame_borrows_the_image_and_gives_it_back() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(640, 360, SDR);
    let f = frame(&eng);
    let (size, push) = (eng.size(), f.packets()[0].push_len as usize);
    // The first capture has the swapchain rebuilt; then all is steady.
    for _ in 0..4 {
        assert!(eng.capture_next_frame());
        assert_eq!(eng.render(&f).unwrap().readback_bytes, eng.pixels().len() as u64);
    }
    eng.render(&f).unwrap();
    eng.render(&f).unwrap();
    assert!(eng.capture_next_frame());
    order::take_images_acquired();
    let got = told(|| {
        eng.render(&f).unwrap();
    });
    let image = order::take_images_acquired().trailing_zeros();
    assert_lines(&got, &presented(&uses(&[image])[0], image, size, push, true), "captured");
}

/// The render pass for a target of `format` that is left in `final_layout`.
fn render_pass(format: u32, final_layout: u32) -> String {
    let (color, transfer) = (VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT);
    let (write, read) = (VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_TRANSFER_READ_BIT);
    let attachment = format!(
        // Cleared, so nothing of the last frame is loaded (a tile-based GPU
        // would fetch it from memory) and its layout does not matter; stored,
        // because the picture is what it is all for. There is no stencil.
        "VkAttachmentDescription {{ flags: 0, format: {format}, samples: {VK_SAMPLE_COUNT_1_BIT}, \
         loadOp: {VK_ATTACHMENT_LOAD_OP_CLEAR}, storeOp: {VK_ATTACHMENT_STORE_OP_STORE}, \
         stencilLoadOp: {VK_ATTACHMENT_LOAD_OP_DONT_CARE}, stencilStoreOp: {VK_ATTACHMENT_STORE_OP_DONT_CARE}, \
         initialLayout: {VK_IMAGE_LAYOUT_UNDEFINED}, finalLayout: {final_layout} }}"
    );
    let subpass = format!(
        "VkSubpassDescription {{ flags: 0, pipelineBindPoint: {VK_PIPELINE_BIND_POINT_GRAPHICS}, inputAttachmentCount: 0, \
         pInputAttachments: null, colorAttachmentCount: 1, pColorAttachments: [VkAttachmentReference {{ attachment: 0, \
         layout: {VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL} }}], pResolveAttachments: null, pDepthStencilAttachment: null, \
         preserveAttachmentCount: 0, pPreserveAttachments: null }}"
    );
    // Before: the change to the attachment's layout and the clear come after
    // the last frame's copy out of the image (TRANSFER), and after the wait for
    // the display (COLOR_ATTACHMENT_OUTPUT: the stage at which the submission
    // waits for the semaphore; without it the layout could change before the
    // image has been handed over).
    let before = format!(
        "VkSubpassDependency {{ srcSubpass: {VK_SUBPASS_EXTERNAL}, dstSubpass: 0, srcStageMask: {}, dstStageMask: {color}, \
         srcAccessMask: {read}, dstAccessMask: {write}, dependencyFlags: 0 }}",
        transfer | color
    );
    // After: what was drawn is written back and visible to a copy.
    let after = format!(
        "VkSubpassDependency {{ srcSubpass: 0, dstSubpass: {VK_SUBPASS_EXTERNAL}, srcStageMask: {color}, dstStageMask: {transfer}, \
         srcAccessMask: {write}, dstAccessMask: {read}, dependencyFlags: 0 }}"
    );
    format!(
        "vkCreateRenderPass(VkDevice#1, VkRenderPassCreateInfo {{ flags: 0, attachmentCount: 1, pAttachments: [{attachment}], \
         subpassCount: 1, pSubpasses: [{subpass}], dependencyCount: 2, pDependencies: [{before}, {after}] }}, null, out)"
    )
}

#[test]
fn e2e_render_passes_say_what_comes_before_and_after() {
    let _gpu = gpu_lock();
    for output in [OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::LinearHdr, OutputMode::Hdr10Pq] {
        let lines = told(|| drop(engine(32, 32, output)));
        // Copied from next.
        assert_eq!(line(&lines, "vkCreateRenderPass"), render_pass(target_format(output).0, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL));
    }
    let mut format = 0;
    let lines = told(|| format = surface_engine(640, 360, SDR).swapchain().unwrap().format);
    // Shown next.
    assert_eq!(line(&lines, "vkCreateRenderPass"), render_pass(format, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR));
}

/// What the engine makes once and uses for every frame.
#[test]
fn e2e_what_every_frame_is_recorded_with() {
    let _gpu = gpu_lock();
    for presenting in [false, true] {
        let lines = told(|| {
            let mut eng = if presenting { surface_engine(640, 360, SDR) } else { engine(96, 64, SDR) };
            let f = frame(&eng);
            eng.render(&f).unwrap();
        });
        // A command buffer is recorded over once its frame is done: only a pool
        // with this flag allows it. The family is the one of the only queue.
        let family = line(&lines, "vkGetDeviceQueue").split(", ").nth(1).unwrap().to_string();
        assert_eq!(
            line(&lines, "vkCreateCommandPool"),
            format!(
                "vkCreateCommandPool(VkDevice#1, VkCommandPoolCreateInfo {{ flags: {VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT}, \
                 queueFamilyIndex: {family} }}, null, out)"
            )
        );
        // The same stages as in `vkCmdPushConstants`, and every byte a device
        // guarantees.
        assert_eq!(
            line(&lines, "vkCreatePipelineLayout"),
            format!(
                "vkCreatePipelineLayout(VkDevice#1, VkPipelineLayoutCreateInfo {{ flags: 0, setLayoutCount: 0, pSetLayouts: null, \
                 pushConstantRangeCount: 1, pPushConstantRanges: [VkPushConstantRange {{ stageFlags: {}, offset: 0, size: {MAX_PUSH_BYTES} }}] }}, \
                 null, out)",
                VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT
            )
        );
        // A fence that starts out signalled would end the first wait early.
        for l in lines.iter().filter(|l| l.starts_with("vkCreateFence(")) {
            assert_eq!(l, "vkCreateFence(VkDevice#1, VkFenceCreateInfo { flags: 0 }, null, out)");
        }
        assert_pipeline(line(&lines, "vkCreateGraphicsPipelines"));
    }
}

/// The state of a pass that covers the screen.
fn assert_pipeline(line: &str) {
    let all = VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT;
    for part in [
        "vkCreateGraphicsPipelines(VkDevice#1, null, 1, [VkGraphicsPipelineCreateInfo { flags: 0, stageCount: 2, pStages: [".to_string(),
        format!(
            "VkPipelineShaderStageCreateInfo {{ flags: 0, stage: {VK_SHADER_STAGE_VERTEX_BIT}, module: VkShaderModule#1, pName: \"main\", "
        ),
        format!(
            "VkPipelineShaderStageCreateInfo {{ flags: 0, stage: {VK_SHADER_STAGE_FRAGMENT_BIT}, module: VkShaderModule#2, pName: \"main\", "
        ),
        // The vertices are made up by the shader.
        "vertexBindingDescriptionCount: 0, pVertexBindingDescriptions: null, vertexAttributeDescriptionCount: 0, ".to_string(),
        format!("topology: {VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST}, primitiveRestartEnable: {VK_FALSE} }}"),
        "pTessellationState: null".to_string(),
        // Set while recording: a new size needs no new pipeline.
        "viewportCount: 1, pViewports: null, scissorCount: 1, pScissors: null".to_string(),
        format!("dynamicStateCount: 2, pDynamicStates: [{VK_DYNAMIC_STATE_VIEWPORT}, {VK_DYNAMIC_STATE_SCISSOR}]"),
        // Nothing may be cut away or turned its back on: there is one triangle.
        format!(
            "depthClampEnable: {VK_FALSE}, rasterizerDiscardEnable: {VK_FALSE}, polygonMode: {VK_POLYGON_MODE_FILL}, cullMode: {VK_CULL_MODE_NONE}, "
        ),
        // As many samples as the attachment has.
        format!("rasterizationSamples: {VK_SAMPLE_COUNT_1_BIT}, sampleShadingEnable: {VK_FALSE}, "),
        // The shader's value as it is, all four channels.
        format!("blendEnable: {VK_FALSE}, "),
        format!("colorWriteMask: {all} }}"),
        "layout: VkPipelineLayout#1, renderPass: VkRenderPass#1, subpass: 0, ".to_string(),
    ] {
        assert!(line.contains(&part), "{part}\nis missing in\n{line}");
    }
}

/// The image that is drawn to, how it is looked at, and where it is copied.
#[test]
fn e2e_targets_are_made_for_what_is_done_with_them() {
    let _gpu = gpu_lock();
    let view = |image: &str, format: u32| {
        // All of it, with the channels where they are.
        format!(
            "vkCreateImageView(VkDevice#1, VkImageViewCreateInfo {{ flags: 0, image: {image}, viewType: {VK_IMAGE_VIEW_TYPE_2D}, \
             format: {format}, components: VkComponentMapping {{ r: 0, g: 0, b: 0, a: 0 }}, subresourceRange: {} }}, null, out)",
            whole_image()
        )
    };
    let framebuffer = |view: &str, (w, h): (u32, u32)| {
        format!(
            "vkCreateFramebuffer(VkDevice#1, VkFramebufferCreateInfo {{ flags: 0, renderPass: VkRenderPass#1, attachmentCount: 1, \
             pAttachments: [{view}], width: {w}, height: {h}, layers: 1 }}, null, out)"
        )
    };
    let (format, bytes) = target_format(SDR);
    let lines = told(|| drop(engine(96, 64, SDR)));
    // Drawn to and copied from, by one queue, laid out as the GPU likes it.
    let usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
    assert_eq!(
        line(&lines, "vkCreateImage"),
        format!(
            "vkCreateImage(VkDevice#1, VkImageCreateInfo {{ flags: 0, imageType: {VK_IMAGE_TYPE_2D}, format: {format}, \
             extent: VkExtent3D {{ width: 96, height: 64, depth: 1 }}, mipLevels: 1, arrayLayers: 1, samples: {VK_SAMPLE_COUNT_1_BIT}, \
             tiling: {VK_IMAGE_TILING_OPTIMAL}, usage: {usage}, sharingMode: {VK_SHARING_MODE_EXCLUSIVE}, queueFamilyIndexCount: 0, \
             pQueueFamilyIndices: null, initialLayout: {VK_IMAGE_LAYOUT_UNDEFINED} }}, null, out)"
        )
    );
    assert_eq!(line(&lines, "vkCreateImageView"), view("VkImage#1", format));
    assert_eq!(line(&lines, "vkCreateFramebuffer"), framebuffer("VkImageView#1", (96, 64)));
    // One frame of tightly packed pixels.
    assert_eq!(
        line(&lines, "vkCreateBuffer"),
        format!(
            "vkCreateBuffer(VkDevice#1, VkBufferCreateInfo {{ flags: 0, size: {}, usage: {VK_BUFFER_USAGE_TRANSFER_DST_BIT}, \
             sharingMode: {VK_SHARING_MODE_EXCLUSIVE}, queueFamilyIndexCount: 0, pQueueFamilyIndices: null }}, null, out)",
            96 * 64 * bytes
        )
    );
    // A swapchain's images: one view and one framebuffer for each.
    let (mut info, mut size) = (None, (0, 0));
    let lines = told(|| {
        let eng = surface_engine(640, 360, SDR);
        (info, size) = (eng.swapchain(), eng.size());
    });
    let (images, format) = (info.unwrap().images, info.unwrap().format);
    let made = |command: &str| lines.iter().filter(|l| l.starts_with(&format!("{command}("))).cloned().collect::<Vec<_>>();
    let expected = |one: &dyn Fn(u32) -> String| (1..=images).map(one).collect::<Vec<_>>();
    assert_eq!(made("vkCreateImageView"), expected(&|k| view(&format!("VkImage#{k}"), format)));
    assert_eq!(made("vkCreateFramebuffer"), expected(&|k| framebuffer(&format!("VkImageView#{k}"), size)));
}

/// What the surface offers, asked for by somebody else than the engine.
fn offered() -> (VkSurfaceCapabilitiesKHR, Vec<(u32, u32)>, Vec<u32>) {
    let gpu = Gpu::new(vulkan_library().as_deref(), Some(SurfaceSource::HEADLESS)).expect("a surface");
    let (mut formats, mut modes) = ([VkSurfaceFormatKHR::zeroed(); 64], [0; 16]);
    let (f, m) = (gpu.surface_formats(&mut formats).unwrap(), gpu.surface_present_modes(&mut modes).unwrap());
    (gpu.surface_capabilities().unwrap(), formats[..f].iter().map(|f| (f.format, f.colorSpace)).collect(), modes[..m].to_vec())
}

/// The value of a field that occurs once in `line`.
fn field(line: &str, name: &str) -> u32 {
    let parts: Vec<&str> = line.split(&format!("{name}: ")).collect();
    assert_eq!(parts.len(), 2, "{name} in {line}");
    let digits: String = parts[1].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or_else(|_| panic!("{name} in {line}"))
}

#[test]
fn e2e_a_swapchain_is_made_of_what_the_surface_offers() {
    let _gpu = gpu_lock();
    let (caps, formats, modes) = offered();
    let mut eng = None;
    let lines = told(|| eng = Some(surface_engine(640, 360, SDR)));
    let mut eng = eng.unwrap();
    let made = line(&lines, "vkCreateSwapchainKHR").to_string();
    let get = |name| field(&made, name);
    assert!(formats.contains(&(get("imageFormat"), get("imageColorSpace"))), "{made}");
    assert_eq!(get("imageColorSpace"), VK_COLOR_SPACE_SRGB_NONLINEAR_KHR, "the engine writes sRGB values");
    assert!(modes.contains(&get("presentMode")), "{made}");
    // One image can be drawn to while the display holds on to the others, if
    // the surface allows as many (0: any number).
    let most = if caps.maxImageCount == 0 { u32::MAX } else { caps.maxImageCount };
    assert_eq!(get("minImageCount"), (caps.minImageCount + 1).min(most));
    // A surface that has a size of its own wants that one.
    let own = (caps.currentExtent.width, caps.currentExtent.height);
    assert_eq!((get("width"), get("height")), if own == (u32::MAX, u32::MAX) { (640, 360) } else { own });
    assert_eq!(eng.size(), (get("width"), get("height")));
    for (one, supported) in [("preTransform", caps.supportedTransforms), ("compositeAlpha", caps.supportedCompositeAlpha)] {
        assert!(get(one).is_power_of_two() && get(one) & supported != 0, "{one}: {made}");
    }
    assert_eq!(get("imageArrayLayers"), 1);
    assert_eq!(get("imageSharingMode"), VK_SHARING_MODE_EXCLUSIVE, "one queue does it all");
    assert_eq!(get("clipped"), VK_TRUE, "what is covered by another window need not be drawn");
    assert!(made.contains("oldSwapchain: null"), "{made}");
    // Drawn to; copied from only once somebody has asked for it.
    assert_eq!(get("imageUsage"), VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT);
    assert!(eng.capture_next_frame());
    let f = frame(&eng);
    let lines = told(|| {
        eng.render(&f).unwrap();
    });
    let made = line(&lines, "vkCreateSwapchainKHR");
    assert_eq!(field(made, "imageUsage"), VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT);
    assert!(made.contains("oldSwapchain: VkSwapchainKHR#1"), "the driver can take over what it had: {made}");
}

/// Colour space, output and format of a surface that can show more than SDR
/// belong together, and reach the driver.
#[test]
fn e2e_a_surface_gets_the_colour_space_it_was_chosen_for() {
    let _gpu = gpu_lock();
    // An HDR screen, as phones have them: each pair is one it offers.
    const SDR_8: (u32, u32) = (VK_FORMAT_B8G8R8A8_UNORM, VK_COLOR_SPACE_SRGB_NONLINEAR_KHR);
    const PQ_10: (u32, u32) = (VK_FORMAT_A2B10G10R10_UNORM_PACK32, VK_COLOR_SPACE_HDR10_ST2084_EXT);
    const PQ_FLOAT: (u32, u32) = (VK_FORMAT_R16G16B16A16_SFLOAT, VK_COLOR_SPACE_HDR10_ST2084_EXT);
    const LINEAR: (u32, u32) = (VK_FORMAT_R16G16B16A16_SFLOAT, VK_COLOR_SPACE_EXTENDED_SRGB_LINEAR_EXT);
    let every = [SDR_8, PQ_10, PQ_FLOAT, LINEAR];
    // Apple's layer shows more than SDR for float formats only.
    let pq = if cfg!(target_vendor = "apple") { PQ_FLOAT } else { PQ_10 };
    let (hdr10, linear) = (OutputMode::Hdr10Pq, OutputMode::LinearHdr);
    for (offered, wanted, chosen, output) in [
        (&every[..], hdr10, pq, hdr10),
        (&every[..], linear, LINEAR, linear),
        (&every[..], SDR, SDR_8, SDR),
        (&[SDR_8, PQ_10], hdr10, PQ_10, hdr10),
        (&[SDR_8, PQ_FLOAT], hdr10, PQ_FLOAT, hdr10),
        // Not offered: SDR, and the engine says so.
        (&[SDR_8, PQ_10], linear, SDR_8, SDR),
        (&[SDR_8, LINEAR], hdr10, SDR_8, SDR),
        (&[SDR_8], hdr10, SDR_8, SDR),
    ] {
        let list = offered.to_vec();
        let _changed = change_reports(move |report| {
            if let Report::SurfaceFormats(formats) = report {
                *formats = list.iter().map(|&(format, space)| VkSurfaceFormatKHR { format, colorSpace: space }).collect();
            }
        });
        let mut eng = None;
        let lines = told(|| eng = Some(surface_engine(640, 360, wanted)));
        let mut eng = eng.unwrap();
        let made = line(&lines, "vkCreateSwapchainKHR");
        assert_eq!((field(made, "imageFormat"), field(made, "imageColorSpace")), chosen, "{wanted:?} from {offered:?}");
        let info = eng.swapchain().unwrap();
        assert_eq!((info.format, info.color_space, eng.output()), (chosen.0, chosen.1, output), "{wanted:?} from {offered:?}");
        // A frame for the output it reports is what the engine shows.
        let f = frame(&eng);
        assert_eq!(eng.render(&f).unwrap().presents, 1, "{wanted:?} from {offered:?}");
    }
}

/// Eight bits per channel, unless somebody asks for ten and the surface has them,
/// or it has no others. The engine says which: the program dithers between their
/// steps. (Ten bits used to be asked for with a flag beside the output. The engine
/// then took them and reported `SdrSrgb`, and frames were dithered in the steps of
/// eight bits, four times too coarse, with black that was not black.)
#[test]
fn e2e_ten_bits_for_sdr_only_where_asked_for() {
    let _gpu = gpu_lock();
    const SDR_10: OutputMode = OutputMode::SdrSrgb10;
    let (eight, ten) = ((VK_FORMAT_B8G8R8A8_UNORM, SDR), (VK_FORMAT_A2B10G10R10_UNORM_PACK32, SDR_10));
    for (offered, wanted, chosen) in [
        (&[ten.0, eight.0][..], SDR, eight),
        (&[ten.0, eight.0], SDR_10, ten),
        (&[eight.0], SDR_10, eight),
        (&[ten.0], SDR, ten),
        // Something else than SDR was wanted.
        (&[ten.0, eight.0], OutputMode::Hdr10Pq, eight),
        (&[ten.0], OutputMode::LinearHdr, ten),
    ] {
        let list = offered.to_vec();
        let _changed = change_reports(move |report| {
            if let Report::SurfaceFormats(formats) = report {
                let sdr = |&format: &u32| VkSurfaceFormatKHR { format, colorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR };
                *formats = list.iter().map(sdr).collect();
            }
        });
        let mut eng = surface_engine(640, 360, wanted);
        assert_eq!((eng.swapchain().unwrap().format, eng.output()), chosen, "{wanted:?} from {offered:?}");
        let f = frame(&eng);
        assert_eq!(eng.render(&f).unwrap().presents, 1, "{wanted:?} from {offered:?}");
    }
}

#[test]
fn e2e_vsync_decides_how_images_are_shown() {
    let _gpu = gpu_lock();
    let (_, _, modes) = offered();
    let lib = vulkan_library();
    let shown = |vsync| {
        let cfg = EngineConfig { surface: Some(SurfaceSource::HEADLESS), vsync, ..EngineConfig::offscreen(640, 360, SDR, lib.as_deref()) };
        let mut mode = 0;
        let lines = told(|| mode = Engine::new(&cfg).expect("a surface").swapchain().unwrap().present_mode);
        assert_eq!(field(line(&lines, "vkCreateSwapchainKHR"), "presentMode"), mode);
        mode
    };
    // One after the other, each for at least one refresh.
    assert_eq!(shown(true), VK_PRESENT_MODE_FIFO_KHR);
    // The newest at once, without tearing if the surface can do that.
    let at_once = [VK_PRESENT_MODE_MAILBOX_KHR, VK_PRESENT_MODE_IMMEDIATE_KHR].into_iter().find(|m| modes.contains(m));
    let at_once = at_once.unwrap_or_else(|| panic!("this driver can only wait for the display ({modes:?}): it cannot show the difference"));
    assert_eq!(shown(false), at_once);
}

/// One frame, captured from surfaces that store it differently: read as the
/// engine says, it is the same picture.
#[test]
fn e2e_pixels_are_described_as_they_are_stored() {
    let _gpu = gpu_lock();
    /// As the documentation of [`PixelLayout`] has it: red, green, blue, in
    /// steps of 1/255.
    fn read(layout: PixelLayout, pixel: &[u8]) -> [f32; 3] {
        let word = u32::from_le_bytes(pixel.try_into().unwrap());
        let bits = |from: [u32; 3], count: u32| from.map(|b| (word >> b & ((1 << count) - 1)) as f32 * 255.0 / ((1 << count) - 1) as f32);
        match layout {
            PixelLayout::Rgba8 => bits([0, 8, 16], 8),
            PixelLayout::Bgra8 => bits([16, 8, 0], 8),
            PixelLayout::Rgb10A2 => bits([0, 10, 20], 10),
            PixelLayout::Bgr10A2 => bits([20, 10, 0], 10),
            PixelLayout::RgbaF16 => panic!("not an SDR format"),
        }
    }
    let mut pictures: Vec<Vec<[f32; 3]>> = Vec::new();
    for (format, layout) in [
        (VK_FORMAT_R8G8B8A8_UNORM, PixelLayout::Rgba8),
        (VK_FORMAT_B8G8R8A8_UNORM, PixelLayout::Bgra8),
        (VK_FORMAT_A2B10G10R10_UNORM_PACK32, PixelLayout::Rgb10A2),
        (VK_FORMAT_A2R10G10B10_UNORM_PACK32, PixelLayout::Bgr10A2),
    ] {
        let _changed = change_reports(move |report| {
            if let Report::SurfaceFormats(formats) = report {
                *formats = vec![VkSurfaceFormatKHR { format, colorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR }];
            }
        });
        let mut eng = surface_engine(640, 360, SDR);
        assert_eq!((eng.swapchain().unwrap().format, eng.pixel_layout()), (format, layout));
        assert!(eng.capture_next_frame());
        let f = frame(&eng);
        eng.render(&f).unwrap();
        pictures.push(eng.pixels().chunks_exact(4).map(|p| read(layout, p)).collect());
    }
    let colourful = pictures[0].iter().filter(|p| (p[0] - p[2]).abs() > 20.0).count();
    assert!(colourful > 1000, "a picture in which red and blue can be told apart: {colourful}");
    for picture in &pictures[1..] {
        assert_eq!(picture.len(), pictures[0].len());
        let worst = picture.iter().flatten().zip(pictures[0].iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        // Half a step of the coarser format each, and the dithering, if any.
        assert!(worst <= 1.5, "{worst} steps of 1/255 apart");
    }
}
