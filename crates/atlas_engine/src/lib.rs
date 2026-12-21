//! Executes frames on the GPU and reports exactly what they cost.
//!
//! Current scope: one headless colour target that is rendered and read back
//! each frame. Steady-state rendering performs no heap allocation, creates no
//! Vulkan objects and uploads nothing but push constants; the tests assert it.

use atlas_frame::{Features, Frame, FrameFull, MAX_PACKETS, MAX_PUSH_BYTES, OutputMode, PipelineKey, View};
use atlas_gpu::{Gpu, HostBuffer, Image, ScreenPipelineDesc};
use atlas_measure::{AllocScope, FrameStats};
use atlas_vk::*;
use core::ffi::c_void;

use std::time::Instant;

pub use atlas_gpu::{DeviceInfo, GpuError, GpuMemStats};

/// Distinct pipelines kept alive. At least `MAX_PACKETS`, so one frame can
/// never evict a pipeline it is itself using.
pub const MAX_PIPELINES: usize = 32;
const _: () = assert!(MAX_PIPELINES >= MAX_PACKETS);

/// How long to wait for the GPU before reporting [`GpuError::Timeout`].
const FRAME_TIMEOUT_NS: u64 = 30_000_000_000;

/// What to draw and how well. The frame builder turns this plus a [`View`]
/// into packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub features: Features,
    /// Quality tier, 0 = cheapest (see `atlas_globe::ATMOSPHERE_TIERS`).
    pub tier: u8,
    pub output: OutputMode,
}

/// Builds the frame: asks every enabled part for its packets. Never
/// allocates, never touches the GPU.
pub fn build_frame(frame: &mut Frame, view: &View, settings: &Settings) -> Result<(), FrameFull> {
    frame.reset();
    atlas_globe::emit(frame, view, settings.features, settings.tier, settings.output)
}

#[derive(Clone, Copy, Debug)]
pub struct EngineConfig<'a> {
    pub width: u32,
    pub height: u32,
    pub output: OutputMode,
    /// Vulkan library to open instead of the default search.
    pub vulkan_library: Option<&'a str>,
}

/// `VkFormat` and bytes per pixel of the target for an output mode.
pub const fn target_format(output: OutputMode) -> (u32, u32) {
    match output {
        OutputMode::LinearHdr => (VK_FORMAT_R16G16B16A16_SFLOAT, 8),
        OutputMode::SdrSrgb => (VK_FORMAT_R8G8B8A8_UNORM, 4),
        OutputMode::Hdr10Pq => (VK_FORMAT_A2B10G10R10_UNORM_PACK32, 4),
    }
}

#[derive(Clone, Copy)]
struct CachedPipeline {
    key: PipelineKey,
    pipeline: VkPipeline,
    last_used: u64,
}

pub struct Engine {
    width: u32,
    height: u32,
    output: OutputMode,
    render_pass: VkRenderPass,
    target: Image,
    framebuffer: VkFramebuffer,
    readback: HostBuffer,
    globe_vert: VkShaderModule,
    globe_frag: VkShaderModule,
    layout: VkPipelineLayout,
    pool: VkCommandPool,
    cmd: VkCommandBuffer,
    fence: VkFence,
    pipelines: [Option<CachedPipeline>; MAX_PIPELINES],
    frame_index: u64,
    // Declared last: dropped after `Drop::drop` destroyed everything above.
    gpu: Gpu,
}

impl Engine {
    pub fn new(cfg: &EngineConfig<'_>) -> Result<Self, GpuError> {
        assert!(cfg.width > 0 && cfg.height > 0, "target must not be empty");
        let gpu = Gpu::new(cfg.vulkan_library)?;
        // Start with null handles so that `Drop` cleans up a partial init.
        let mut e = Self {
            width: cfg.width,
            height: cfg.height,
            output: cfg.output,
            render_pass: VkRenderPass::NULL,
            target: Image::NULL,
            framebuffer: VkFramebuffer::NULL,
            readback: HostBuffer::NULL,
            globe_vert: VkShaderModule::NULL,
            globe_frag: VkShaderModule::NULL,
            layout: VkPipelineLayout::NULL,
            pool: VkCommandPool::NULL,
            cmd: VkCommandBuffer::NULL,
            fence: VkFence::NULL,
            pipelines: [None; MAX_PIPELINES],
            frame_index: 0,
            gpu,
        };
        let (format, bpp) = target_format(cfg.output);
        if !e.gpu.can_render_to(format) {
            return Err(GpuError::UnsupportedFormat(format));
        }
        e.render_pass = e.gpu.create_color_render_pass(format, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, true)?;
        e.target =
            e.gpu.create_image(cfg.width, cfg.height, format, VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT)?;
        e.framebuffer = e.gpu.create_framebuffer(e.render_pass, e.target.view, cfg.width, cfg.height)?;
        e.readback = e.gpu.create_host_buffer(cfg.width as u64 * cfg.height as u64 * bpp as u64, VK_BUFFER_USAGE_TRANSFER_DST_BIT)?;
        e.globe_vert = e.gpu.create_shader_module(&atlas_globe::shaders_gen::GLOBE_VERT)?;
        e.globe_frag = e.gpu.create_shader_module(&atlas_globe::shaders_gen::GLOBE_FRAG)?;
        // One layout for every push-constant-only pipeline: the full
        // guaranteed block, visible to both stages.
        e.layout = e.gpu.create_push_layout(VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT, MAX_PUSH_BYTES as u32)?;
        (e.pool, e.cmd) = e.gpu.create_command_pool()?;
        e.fence = e.gpu.create_fence()?;
        Ok(e)
    }

    #[inline]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    #[inline]
    pub fn output(&self) -> OutputMode {
        self.output
    }
    #[inline]
    pub fn device(&self) -> &DeviceInfo {
        &self.gpu.info
    }
    #[inline]
    pub fn gpu_stats(&self) -> GpuMemStats {
        self.gpu.stats()
    }
    /// Pipelines currently cached.
    pub fn pipeline_count(&self) -> usize {
        self.pipelines.iter().flatten().count()
    }

    /// The pixels of the last rendered frame, tightly packed rows, in the
    /// target's format (see [`target_format`]).
    pub fn pixels(&self) -> &[u8] {
        // SAFETY: `mapped` points to `size` bytes that stay mapped while the
        // buffer lives; the GPU only writes during `render` (`&mut self`).
        unsafe { core::slice::from_raw_parts(self.readback.mapped, self.readback.size as usize) }
    }

    /// Returns the pipeline for `key`, creating it on first use.
    fn pipeline_for(&mut self, key: &PipelineKey) -> Result<(VkPipeline, bool), GpuError> {
        let now = self.frame_index;
        if let Some(c) = self.pipelines.iter_mut().flatten().find(|c| c.key == *key) {
            c.last_used = now;
            return Ok((c.pipeline, false));
        }
        let (vert, frag) = match key.shader {
            atlas_globe::SHADER_ID => (self.globe_vert, self.globe_frag),
            other => panic!("unknown shader id {other}"),
        };
        // A free slot, else the least recently used pipeline that the current
        // frame is not using (one always exists: MAX_PIPELINES >= MAX_PACKETS).
        let slot = match self.pipelines.iter().position(Option::is_none) {
            Some(free) => free,
            None => {
                let (victim, old) = self
                    .pipelines
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, c)| c.map(|c| (idx, c)))
                    .filter(|(_, c)| c.last_used != now)
                    .min_by_key(|(_, c)| c.last_used)
                    .expect("pipeline cache full of pipelines used by this frame");
                // Headless frames are synchronous: nothing on the GPU still uses it.
                self.gpu.destroy_pipeline(old.pipeline);
                self.pipelines[victim] = None;
                victim
            }
        };
        let pipeline = self.gpu.create_screen_pipeline(&ScreenPipelineDesc {
            vert,
            frag,
            layout: self.layout,
            render_pass: self.render_pass,
            spec: &key.spec[..key.spec_len as usize],
        })?;
        self.pipelines[slot] = Some(CachedPipeline { key: *key, pipeline, last_used: now });
        Ok((pipeline, true))
    }

    /// Renders `frame` into the target, waits for the GPU and makes the
    /// pixels available through [`pixels`](Self::pixels).
    pub fn render(&mut self, frame: &Frame) -> Result<FrameStats, GpuError> {
        let scope = AllocScope::begin();
        let start = Instant::now();
        self.frame_index += 1;
        let mut stats = FrameStats::default();

        let packets = frame.packets();
        let mut resolved = [VkPipeline::NULL; MAX_PACKETS];
        for (slot, packet) in resolved.iter_mut().zip(packets) {
            let (pipeline, created) = self.pipeline_for(&packet.key)?;
            *slot = pipeline;
            stats.pipelines_created += created as u32;
        }

        let d = &self.gpu.d;
        let cmd = self.cmd;
        let extent = VkExtent2D { width: self.width, height: self.height };
        let submit_error;
        // SAFETY: all handles are live objects of this device; every pointer
        // references a local that outlives the call; the command buffer is
        // not pending (the previous frame was waited for).
        unsafe {
            let begin = VkCommandBufferBeginInfo { flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..VkCommandBufferBeginInfo::new() };
            vk("vkBeginCommandBuffer", (d.vkBeginCommandBuffer)(cmd, &begin))?;
            let clear = VkClearValue { color: frame.clear_color };
            let pass = VkRenderPassBeginInfo {
                renderPass: self.render_pass,
                framebuffer: self.framebuffer,
                renderArea: VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent },
                clearValueCount: 1,
                pClearValues: &clear,
                ..VkRenderPassBeginInfo::new()
            };
            (d.vkCmdBeginRenderPass)(cmd, &pass, VK_SUBPASS_CONTENTS_INLINE);
            let viewport =
                VkViewport { x: 0.0, y: 0.0, width: self.width as f32, height: self.height as f32, minDepth: 0.0, maxDepth: 1.0 };
            (d.vkCmdSetViewport)(cmd, 0, 1, &viewport);
            let scissor = VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent };
            (d.vkCmdSetScissor)(cmd, 0, 1, &scissor);

            let mut bound = VkPipeline::NULL;
            for (packet, &pipeline) in packets.iter().zip(&resolved) {
                if pipeline != bound {
                    (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pipeline);
                    bound = pipeline;
                    stats.pipeline_binds += 1;
                }
                if packet.push_len > 0 {
                    (d.vkCmdPushConstants)(
                        cmd,
                        self.layout,
                        VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT,
                        0,
                        packet.push_len as u32,
                        packet.push.as_ptr() as *const c_void,
                    );
                    stats.push_constant_bytes += packet.push_len as u32;
                }
                (d.vkCmdDraw)(cmd, packet.vertex_count, 1, 0, 0);
                stats.draw_calls += 1;
                stats.vertices += packet.vertex_count;
            }
            (d.vkCmdEndRenderPass)(cmd);

            let region = VkBufferImageCopy {
                bufferOffset: 0,
                bufferRowLength: 0,
                bufferImageHeight: 0,
                imageSubresource: VkImageSubresourceLayers {
                    aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                    mipLevel: 0,
                    baseArrayLayer: 0,
                    layerCount: 1,
                },
                imageOffset: VkOffset3D { x: 0, y: 0, z: 0 },
                imageExtent: VkExtent3D { width: self.width, height: self.height, depth: 1 },
            };
            (d.vkCmdCopyImageToBuffer)(cmd, self.target.image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, self.readback.buffer, 1, &region);
            vk("vkEndCommandBuffer", (d.vkEndCommandBuffer)(cmd))?;

            let submit = VkSubmitInfo { commandBufferCount: 1, pCommandBuffers: &cmd, ..VkSubmitInfo::new() };
            submit_error = vk("vkQueueSubmit", (d.vkQueueSubmit)(self.gpu.queue, 1, &submit, self.fence));
        }
        submit_error?;
        let submitted = Instant::now();
        // SAFETY: the fence belongs to this device and was just submitted.
        let waited = unsafe { (d.vkWaitForFences)(self.gpu.device, 1, &self.fence, VK_TRUE, FRAME_TIMEOUT_NS) };
        let done = Instant::now();
        match waited {
            VK_SUCCESS => {}
            VK_TIMEOUT => return Err(GpuError::Timeout),
            result => return Err(GpuError::Vk { call: "vkWaitForFences", result }),
        }
        // SAFETY: the fence is signalled and no longer in use by the queue.
        vk("vkResetFences", unsafe { (d.vkResetFences)(self.gpu.device, 1, &self.fence) })?;

        stats.passes = 1;
        stats.shaded_pixels = self.width as u64 * self.height as u64;
        stats.cpu_record_ns = (submitted - start).as_nanos() as u64;
        stats.gpu_wait_ns = (done - submitted).as_nanos() as u64;
        stats.gpu_mem_bytes = self.gpu.stats().live_bytes;
        stats.heap_allocs = scope.allocs();
        Ok(stats)
    }
}

#[inline]
fn vk(call: &'static str, result: VkResult) -> Result<(), GpuError> {
    if result == VK_SUCCESS { Ok(()) } else { Err(GpuError::Vk { call, result }) }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.gpu.wait_idle();
        for slot in &mut self.pipelines {
            if let Some(c) = slot.take() {
                self.gpu.destroy_pipeline(c.pipeline);
            }
        }
        self.gpu.destroy_fence(self.fence);
        self.gpu.destroy_command_pool(self.pool);
        self.gpu.destroy_pipeline_layout(self.layout);
        self.gpu.destroy_shader_module(self.globe_frag);
        self.gpu.destroy_shader_module(self.globe_vert);
        self.gpu.destroy_host_buffer(self.readback);
        self.gpu.destroy_framebuffer(self.framebuffer);
        self.gpu.destroy_image(self.target);
        self.gpu.destroy_render_pass(self.render_pass);
    }
}
