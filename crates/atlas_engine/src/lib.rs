//! Executes frames on the GPU and reports exactly what they cost.
//!
//! Two kinds of target:
//!
//! * **offscreen**: one colour image, rendered and read back every frame
//!   (tests, screenshots, servers). Synchronous.
//! * **surface**: the swapchain of a window or of a headless surface, with
//!   [`FRAMES_IN_FLIGHT`] frames in flight. A frame is read back only when
//!   asked for ([`Engine::capture_next_frame`]).
//!
//! Steady-state rendering performs no heap allocation, creates no Vulkan
//! objects and uploads nothing but push constants; the tests assert it.

pub mod surface;

use atlas_frame::{Features, Frame, FrameFull, MAX_PACKETS, MAX_PUSH_BYTES, OutputMode, PipelineKey, View};
use atlas_gpu::{Gpu, HostBuffer, Image, MAX_SWAPCHAIN_IMAGES, ScreenPipelineDesc, SwapchainDesc};
use atlas_measure::{AllocScope, FrameStats};
use atlas_vk::*;
use core::ffi::c_void;
use core::ptr::null;
use std::time::Instant;

pub use atlas_gpu::{DeviceInfo, GpuError, GpuMemStats, SurfaceSource};

/// Distinct pipelines kept alive. At least `MAX_PACKETS`, so one frame can
/// never evict a pipeline it is itself using.
pub const MAX_PIPELINES: usize = 32;
const _: () = assert!(MAX_PIPELINES >= MAX_PACKETS);

/// Surface targets: frames the CPU may hand over while the GPU still works
/// on earlier ones. Offscreen frames are synchronous.
pub const FRAMES_IN_FLIGHT: usize = 2;

/// Evicted pipelines waiting for the frames that may still use them. One
/// frame evicts at most `MAX_PACKETS`, and every frame start releases the
/// ones from before, so this is never reached.
const MAX_RETIRED: usize = MAX_PACKETS * FRAMES_IN_FLIGHT;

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
    /// Target size in pixels. A surface that has its own size (a window)
    /// overrides it.
    pub width: u32,
    pub height: u32,
    /// Offscreen: the output that is written. Surface: the output that is
    /// wanted; the engine falls back to SDR when the surface cannot show it
    /// (ask [`Engine::output`]).
    pub output: OutputMode,
    /// Vulkan library to open instead of the default search.
    pub vulkan_library: Option<&'a str>,
    /// Present to this surface instead of rendering offscreen.
    pub surface: Option<SurfaceSource>,
    /// Surface only: wait for the display's refresh.
    pub vsync: bool,
    /// Surface only: prefer 10 bits per channel for SDR when offered.
    pub deep_color: bool,
}

impl<'a> EngineConfig<'a> {
    /// An offscreen target that is read back every frame.
    pub const fn offscreen(width: u32, height: u32, output: OutputMode, vulkan_library: Option<&'a str>) -> Self {
        Self { width, height, output, vulkan_library, surface: None, vsync: true, deep_color: false }
    }
}

/// `VkFormat` and bytes per pixel of an offscreen target for an output mode.
pub const fn target_format(output: OutputMode) -> (u32, u32) {
    match output {
        OutputMode::LinearHdr => (VK_FORMAT_R16G16B16A16_SFLOAT, 8),
        OutputMode::SdrSrgb => (VK_FORMAT_R8G8B8A8_UNORM, 4),
        OutputMode::Hdr10Pq => (VK_FORMAT_A2B10G10R10_UNORM_PACK32, 4),
    }
}

/// How the bytes of one pixel are laid out in [`Engine::pixels`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelLayout {
    /// Four bytes: red, green, blue, alpha.
    Rgba8,
    /// Four bytes: blue, green, red, alpha.
    Bgra8,
    /// One little-endian `u32`: red in bits 0-9, green 10-19, blue 20-29, alpha 30-31.
    Rgb10A2,
    /// One little-endian `u32`: blue in bits 0-9, green 10-19, red 20-29, alpha 30-31.
    Bgr10A2,
    /// Four little-endian IEEE half floats: red, green, blue, alpha.
    RgbaF16,
}

impl PixelLayout {
    /// Bytes per pixel.
    pub const fn bytes(self) -> u32 {
        match self {
            Self::RgbaF16 => 8,
            _ => 4,
        }
    }

    const fn of(format: u32) -> Option<Self> {
        Some(match format {
            VK_FORMAT_R8G8B8A8_UNORM => Self::Rgba8,
            VK_FORMAT_B8G8R8A8_UNORM => Self::Bgra8,
            VK_FORMAT_A2B10G10R10_UNORM_PACK32 => Self::Rgb10A2,
            VK_FORMAT_A2R10G10B10_UNORM_PACK32 => Self::Bgr10A2,
            VK_FORMAT_R16G16B16A16_SFLOAT => Self::RgbaF16,
            _ => return None,
        })
    }
}

/// What the surface target currently consists of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwapchainInfo {
    /// 0 while the surface has no area (a minimised window).
    pub images: u32,
    pub format: u32,
    pub color_space: u32,
    pub present_mode: u32,
    /// Memory of all images. They belong to the window system, so this is an
    /// estimate (`images * width * height * bytes per pixel`) and is not part
    /// of [`GpuMemStats`].
    pub bytes: u64,
    /// Whether frames can be read back (the surface allows copying).
    pub can_capture: bool,
}

#[derive(Clone, Copy)]
struct CachedPipeline {
    key: PipelineKey,
    pipeline: VkPipeline,
    last_used: u64,
}

/// What one frame in flight owns.
#[derive(Clone, Copy)]
struct FrameSlot {
    cmd: VkCommandBuffer,
    /// Signalled when the frame's commands have finished.
    fence: VkFence,
    /// Surface only: signalled when the swapchain image may be rendered to.
    acquired: VkSemaphore,
    /// Surface only: signalled when rendering is done, awaited by the present.
    rendered: VkSemaphore,
    /// The fence was handed to a submission and not waited for since.
    pending: bool,
}

impl FrameSlot {
    const NULL: Self =
        Self { cmd: VkCommandBuffer::NULL, fence: VkFence::NULL, acquired: VkSemaphore::NULL, rendered: VkSemaphore::NULL, pending: false };
}

struct PresentState {
    w: SwapchainFns,
    surface_format: VkSurfaceFormatKHR,
    present_mode: u32,
    /// Null while the surface has no area.
    swapchain: VkSwapchainKHR,
    image_count: usize,
    images: [VkImage; MAX_SWAPCHAIN_IMAGES],
    views: [VkImageView; MAX_SWAPCHAIN_IMAGES],
    framebuffers: [VkFramebuffer; MAX_SWAPCHAIN_IMAGES],
    can_capture: bool,
    capture_next: bool,
    /// Rebuild the swapchain before the next frame.
    stale: bool,
    /// Size to use when the surface does not dictate one.
    requested: (u32, u32),
}

// One `Target` exists per engine, inline: boxing the larger variant would
// buy nothing and put a pointer chase into every frame.
#[allow(clippy::large_enum_variant)]
enum Target {
    Offscreen { image: Image, framebuffer: VkFramebuffer },
    Present(PresentState),
}

pub struct Engine {
    width: u32,
    height: u32,
    output: OutputMode,
    format: u32,
    bytes_per_pixel: u32,
    render_pass: VkRenderPass,
    target: Target,
    /// Offscreen: always there. Surface: created by the first capture.
    readback: HostBuffer,
    globe_vert: VkShaderModule,
    globe_frag: VkShaderModule,
    layout: VkPipelineLayout,
    pool: VkCommandPool,
    slots: [FrameSlot; FRAMES_IN_FLIGHT],
    pipelines: [Option<CachedPipeline>; MAX_PIPELINES],
    /// Evicted pipelines and the frame that evicted them.
    retired: [(VkPipeline, u64); MAX_RETIRED],
    retired_len: usize,
    frame_index: u64,
    // Declared last: dropped after `Drop::drop` destroyed everything above.
    gpu: Gpu,
}

impl Engine {
    pub fn new(cfg: &EngineConfig<'_>) -> Result<Self, GpuError> {
        let gpu = Gpu::new(cfg.vulkan_library, cfg.surface)?;
        // Start with null handles so that `Drop` cleans up a partial init.
        let mut e = Self {
            width: cfg.width,
            height: cfg.height,
            output: cfg.output,
            format: VK_FORMAT_UNDEFINED,
            bytes_per_pixel: 0,
            render_pass: VkRenderPass::NULL,
            target: Target::Offscreen { image: Image::NULL, framebuffer: VkFramebuffer::NULL },
            readback: HostBuffer::NULL,
            globe_vert: VkShaderModule::NULL,
            globe_frag: VkShaderModule::NULL,
            layout: VkPipelineLayout::NULL,
            pool: VkCommandPool::NULL,
            slots: [FrameSlot::NULL; FRAMES_IN_FLIGHT],
            pipelines: [None; MAX_PIPELINES],
            retired: [(VkPipeline::NULL, 0); MAX_RETIRED],
            retired_len: 0,
            frame_index: 0,
            gpu,
        };

        // What the target stores.
        let present = match cfg.surface {
            None => {
                assert!(cfg.width > 0 && cfg.height > 0, "target must not be empty");
                (e.format, e.bytes_per_pixel) = target_format(cfg.output);
                if !e.gpu.can_render_to(e.format) {
                    return Err(GpuError::UnsupportedFormat(e.format));
                }
                None
            }
            Some(_) => {
                let mut formats = [VkSurfaceFormatKHR::zeroed(); 64];
                let n = e.gpu.surface_formats(&mut formats)?;
                let choice = surface::choose_surface_format(&formats[..n], cfg.output, cfg.deep_color, cfg!(target_vendor = "apple"))
                    .filter(|c| e.gpu.can_render_to(c.format.format))
                    .ok_or(GpuError::UnsupportedSurface)?;
                let mut modes = [0u32; 16];
                let m = e.gpu.surface_present_modes(&mut modes)?;
                e.output = choice.output;
                e.format = choice.format.format;
                e.bytes_per_pixel = choice.bytes_per_pixel;
                Some(PresentState {
                    w: e.gpu.w.expect("a Gpu with a surface has the swapchain commands"),
                    surface_format: choice.format,
                    present_mode: surface::choose_present_mode(&modes[..m], cfg.vsync),
                    swapchain: VkSwapchainKHR::NULL,
                    image_count: 0,
                    images: [VkImage::NULL; MAX_SWAPCHAIN_IMAGES],
                    views: [VkImageView::NULL; MAX_SWAPCHAIN_IMAGES],
                    framebuffers: [VkFramebuffer::NULL; MAX_SWAPCHAIN_IMAGES],
                    can_capture: false,
                    capture_next: false,
                    stale: true,
                    requested: (cfg.width, cfg.height),
                })
            }
        };

        // One render pass for the engine's lifetime: pipelines depend on it,
        // not on the target's size. Its dependencies order each frame after
        // the previous use of the image (a copy, or the wait for the
        // swapchain image at the colour output stage).
        let final_layout = if present.is_some() { VK_IMAGE_LAYOUT_PRESENT_SRC_KHR } else { VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL };
        e.render_pass = e.gpu.create_color_render_pass(e.format, final_layout, true)?;
        e.globe_vert = e.gpu.create_shader_module(&atlas_globe::shaders_gen::GLOBE_VERT)?;
        e.globe_frag = e.gpu.create_shader_module(&atlas_globe::shaders_gen::GLOBE_FRAG)?;
        // One layout for every push-constant-only pipeline: the full
        // guaranteed block, visible to both stages.
        e.layout = e.gpu.create_push_layout(VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT, MAX_PUSH_BYTES as u32)?;
        (e.pool, e.slots[0].cmd) = e.gpu.create_command_pool()?;
        e.slots[0].fence = e.gpu.create_fence()?;

        match present {
            None => {
                let usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
                let image = e.gpu.create_image(cfg.width, cfg.height, e.format, usage)?;
                e.target = Target::Offscreen { image, framebuffer: VkFramebuffer::NULL };
                let fb = e.gpu.create_framebuffer(e.render_pass, image.view, cfg.width, cfg.height)?;
                e.target = Target::Offscreen { image, framebuffer: fb };
                e.readback = e.gpu.create_host_buffer(e.frame_bytes(), VK_BUFFER_USAGE_TRANSFER_DST_BIT)?;
            }
            Some(p) => {
                e.target = Target::Present(p);
                for k in 0..FRAMES_IN_FLIGHT {
                    if k > 0 {
                        e.slots[k].cmd = e.gpu.allocate_command_buffer(e.pool)?;
                        e.slots[k].fence = e.gpu.create_fence()?;
                    }
                    e.slots[k].acquired = e.gpu.create_semaphore()?;
                    e.slots[k].rendered = e.gpu.create_semaphore()?;
                }
                // Now rather than in the first frame, so that a surface that
                // cannot be presented to fails here.
                e.update_swapchain()?;
            }
        }
        Ok(e)
    }

    /// Size of the target in pixels. For a surface this is the size the
    /// swapchain was last built with.
    #[inline]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    /// The output actually written (a surface may not support the one asked for).
    #[inline]
    pub fn output(&self) -> OutputMode {
        self.output
    }
    /// How to read [`pixels`](Self::pixels).
    #[inline]
    pub fn pixel_layout(&self) -> PixelLayout {
        PixelLayout::of(self.format).expect("the engine only renders to formats it can describe")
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
    /// Evicted pipelines that a frame in flight may still use; they are
    /// destroyed at the start of a later frame.
    #[inline]
    pub fn retired_pipelines(&self) -> usize {
        self.retired_len
    }
    /// The swapchain, for a surface target.
    pub fn swapchain(&self) -> Option<SwapchainInfo> {
        match &self.target {
            Target::Offscreen { .. } => None,
            Target::Present(p) => Some(SwapchainInfo {
                images: p.image_count as u32,
                format: p.surface_format.format,
                color_space: p.surface_format.colorSpace,
                present_mode: p.present_mode,
                bytes: p.image_count as u64 * self.frame_bytes(),
                can_capture: p.can_capture,
            }),
        }
    }

    #[inline]
    fn frame_bytes(&self) -> u64 {
        self.width as u64 * self.height as u64 * self.bytes_per_pixel as u64
    }

    /// The pixels of the last frame that was read back: tightly packed rows
    /// in the target's layout (see [`pixel_layout`](Self::pixel_layout)).
    /// Offscreen: every frame. Surface: frames asked for with
    /// [`capture_next_frame`](Self::capture_next_frame); empty before the
    /// first one and after a resize.
    pub fn pixels(&self) -> &[u8] {
        if self.readback.mapped.is_null() {
            return &[];
        }
        // SAFETY: `mapped` points to `size` bytes that stay mapped while the
        // buffer lives; the GPU writes to it only inside `render`
        // (`&mut self`), which waits for that write before returning.
        unsafe { core::slice::from_raw_parts(self.readback.mapped, self.readback.size as usize) }
    }

    /// Surface target: also copies the next rendered frame to memory, where
    /// [`pixels`](Self::pixels) finds it (that frame waits for the GPU).
    /// Returns `false` if the target cannot do that; an offscreen target
    /// reads back every frame anyway and returns `true`.
    pub fn capture_next_frame(&mut self) -> bool {
        match &mut self.target {
            Target::Offscreen { .. } => true,
            Target::Present(p) => {
                p.capture_next = p.can_capture;
                p.can_capture
            }
        }
    }

    /// Changes the target size. Offscreen: now. Surface: the swapchain is
    /// rebuilt before the next frame, with the surface's own size if it has
    /// one (a window) and with this size otherwise.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), GpuError> {
        match &mut self.target {
            Target::Present(p) => {
                p.requested = (width, height);
                p.stale = true;
                Ok(())
            }
            Target::Offscreen { image, framebuffer } => {
                assert!(width > 0 && height > 0, "target must not be empty");
                // Offscreen frames are synchronous: nothing is in flight.
                self.gpu.destroy_framebuffer(core::mem::replace(framebuffer, VkFramebuffer::NULL));
                self.gpu.destroy_image(core::mem::replace(image, Image::NULL));
                self.gpu.destroy_host_buffer(core::mem::replace(&mut self.readback, HostBuffer::NULL));
                let usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
                *image = self.gpu.create_image(width, height, self.format, usage)?;
                *framebuffer = self.gpu.create_framebuffer(self.render_pass, image.view, width, height)?;
                self.width = width;
                self.height = height;
                let bytes = width as u64 * height as u64 * self.bytes_per_pixel as u64;
                self.readback = self.gpu.create_host_buffer(bytes, VK_BUFFER_USAGE_TRANSFER_DST_BIT)?;
                Ok(())
            }
        }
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
                self.pipelines[victim] = None;
                self.retire(old.pipeline);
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

    fn resolve_pipelines(&mut self, frame: &Frame, out: &mut [VkPipeline; MAX_PACKETS], stats: &mut FrameStats) -> Result<(), GpuError> {
        for (slot, packet) in out.iter_mut().zip(frame.packets()) {
            let (pipeline, created) = self.pipeline_for(&packet.key)?;
            *slot = pipeline;
            stats.pipelines_created += created as u32;
        }
        Ok(())
    }

    /// Destroys an evicted pipeline, now if nothing can be using it, else
    /// once the frames in flight are done.
    fn retire(&mut self, pipeline: VkPipeline) {
        if matches!(self.target, Target::Offscreen { .. }) {
            // Offscreen frames are synchronous: nothing on the GPU uses it.
            self.gpu.destroy_pipeline(pipeline);
            return;
        }
        if self.retired_len == MAX_RETIRED {
            // Not reachable (see MAX_RETIRED), but never leak or overflow.
            self.gpu.wait_idle();
            self.destroy_retired(u64::MAX);
        }
        self.retired[self.retired_len] = (pipeline, self.frame_index);
        self.retired_len += 1;
    }

    /// Destroys the retired pipelines that were evicted in frame `up_to` or
    /// earlier.
    fn destroy_retired(&mut self, up_to: u64) {
        let mut kept = 0;
        for k in 0..self.retired_len {
            let (pipeline, frame) = self.retired[k];
            if frame <= up_to {
                self.gpu.destroy_pipeline(pipeline);
            } else {
                self.retired[kept] = (pipeline, frame);
                kept += 1;
            }
        }
        self.retired_len = kept;
    }

    /// Waits until the frame that last used slot `index` has finished.
    fn wait_slot(&mut self, index: usize, blocked_ns: &mut u64) -> Result<(), GpuError> {
        if !self.slots[index].pending {
            return Ok(());
        }
        let fence = self.slots[index].fence;
        let before = Instant::now();
        // SAFETY: the fence belongs to this device and was given to a submission.
        let waited = unsafe { (self.gpu.d.vkWaitForFences)(self.gpu.device, 1, &fence, VK_TRUE, FRAME_TIMEOUT_NS) };
        *blocked_ns += before.elapsed().as_nanos() as u64;
        match waited {
            VK_SUCCESS => {}
            VK_TIMEOUT => return Err(GpuError::Timeout),
            result => return Err(GpuError::Vk { call: "vkWaitForFences", result }),
        }
        // SAFETY: the fence is signalled and no longer in use by the queue.
        vk("vkResetFences", unsafe { (self.gpu.d.vkResetFences)(self.gpu.device, 1, &fence) })?;
        self.slots[index].pending = false;
        Ok(())
    }

    /// Rebuilds the swapchain for the surface's current size. Returns
    /// whether a swapchain exists afterwards.
    fn update_swapchain(&mut self) -> Result<bool, GpuError> {
        let Target::Present(p) = &mut self.target else { return Ok(false) };
        let extent = rebuild_swapchain(&mut self.gpu, p, self.render_pass, self.format)?;
        // That waited for the device: no frame is in flight any more, so the
        // retired pipelines are free, and the capture buffer (sized for the
        // old extent) is not being written.
        self.destroy_retired(u64::MAX);
        self.gpu.destroy_host_buffer(core::mem::replace(&mut self.readback, HostBuffer::NULL));
        if let Some(extent) = extent {
            self.width = extent.width;
            self.height = extent.height;
        }
        Ok(extent.is_some())
    }

    /// Renders `frame`.
    ///
    /// Offscreen: waits for the GPU; the pixels are then in
    /// [`pixels`](Self::pixels). Surface: hands the frame to the display and
    /// returns while the GPU may still be working on it; `presents` in the
    /// result is 0 when there was nothing to present to (no area, or the
    /// surface changed: the next frame adapts).
    ///
    /// After an error other than [`GpuError::Timeout`] the engine must not
    /// be used for further frames.
    pub fn render(&mut self, frame: &Frame) -> Result<FrameStats, GpuError> {
        let scope = AllocScope::begin();
        let start = Instant::now();
        self.frame_index += 1;
        let mut stats = FrameStats::default();
        let mut blocked_ns = 0u64;
        match self.target {
            Target::Offscreen { .. } => self.render_offscreen(frame, &mut stats, &mut blocked_ns)?,
            Target::Present(_) => self.render_surface(frame, &mut stats, &mut blocked_ns)?,
        }
        stats.gpu_wait_ns = blocked_ns;
        stats.cpu_record_ns = (start.elapsed().as_nanos() as u64).saturating_sub(blocked_ns);
        stats.gpu_mem_bytes = self.gpu.stats().live_bytes;
        stats.heap_allocs = scope.allocs();
        Ok(stats)
    }

    fn render_offscreen(&mut self, frame: &Frame, stats: &mut FrameStats, blocked_ns: &mut u64) -> Result<(), GpuError> {
        let Target::Offscreen { image, framebuffer } = &self.target else { unreachable!() };
        let (image, framebuffer) = (image.image, *framebuffer);
        if framebuffer.is_null() {
            return Err(GpuError::NoTarget);
        }
        let mut resolved = [VkPipeline::NULL; MAX_PACKETS];
        self.resolve_pipelines(frame, &mut resolved, stats)?;

        let d = &self.gpu.d;
        let cmd = self.slots[0].cmd;
        let submitted;
        // SAFETY: all handles are live objects of this device; every pointer
        // references a local that outlives the call; the command buffer is
        // not pending (the previous frame was waited for).
        unsafe {
            let begin = VkCommandBufferBeginInfo { flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..VkCommandBufferBeginInfo::new() };
            vk("vkBeginCommandBuffer", (d.vkBeginCommandBuffer)(cmd, &begin))?;
            self.record_pass(cmd, framebuffer, frame, &resolved, stats);
            // The render pass left the image in TRANSFER_SRC_OPTIMAL.
            self.record_readback(cmd, image);
            vk("vkEndCommandBuffer", (d.vkEndCommandBuffer)(cmd))?;
            let submit = VkSubmitInfo { commandBufferCount: 1, pCommandBuffers: &cmd, ..VkSubmitInfo::new() };
            submitted = vk("vkQueueSubmit", (d.vkQueueSubmit)(self.gpu.queue, 1, &submit, self.slots[0].fence));
        }
        submitted?;
        self.slots[0].pending = true;
        self.wait_slot(0, blocked_ns)?;
        stats.readback_bytes = self.frame_bytes();
        Ok(())
    }

    fn render_surface(&mut self, frame: &Frame, stats: &mut FrameStats, blocked_ns: &mut u64) -> Result<(), GpuError> {
        let slot_index = (self.frame_index % FRAMES_IN_FLIGHT as u64) as usize;
        // The frame that used this slot, FRAMES_IN_FLIGHT frames ago, must be
        // done before its command buffer, fence and semaphores are reused.
        self.wait_slot(slot_index, blocked_ns)?;
        // That proves every frame up to `frame_index - FRAMES_IN_FLIGHT`
        // complete. A pipeline evicted during frame f was last used before
        // f, so it is free once frame f - 1 is complete.
        self.destroy_retired((self.frame_index + 1).saturating_sub(FRAMES_IN_FLIGHT as u64));

        if matches!(&self.target, Target::Present(p) if p.stale) && self.update_swapchain()? {
            stats.swapchain_recreations = 1;
        }
        let Target::Present(p) = &mut self.target else { unreachable!() };
        if p.swapchain.is_null() {
            return Ok(()); // a surface without area: nothing to draw on
        }
        let capture = core::mem::take(&mut p.capture_next);
        let (w, swapchain) = (p.w, p.swapchain);

        // Everything that can fail on its own happens before an image is taken.
        let mut resolved = [VkPipeline::NULL; MAX_PACKETS];
        self.resolve_pipelines(frame, &mut resolved, stats)?;
        if capture && self.readback.buffer.is_null() {
            self.readback = self.gpu.create_host_buffer(self.frame_bytes(), VK_BUFFER_USAGE_TRANSFER_DST_BIT)?;
        }

        let slot = self.slots[slot_index];
        let mut image_index = 0u32;
        let before = Instant::now();
        // SAFETY: live swapchain of this device; the semaphore has no pending
        // operation (its last wait finished with the slot's fence).
        let acquired = unsafe {
            (w.vkAcquireNextImageKHR)(self.gpu.device, swapchain, FRAME_TIMEOUT_NS, slot.acquired, VkFence::NULL, &mut image_index)
        };
        *blocked_ns += before.elapsed().as_nanos() as u64;
        let Target::Present(p) = &mut self.target else { unreachable!() };
        match acquired {
            VK_SUCCESS => {}
            // Still usable; rebuild before the next frame.
            VK_SUBOPTIMAL_KHR => p.stale = true,
            VK_ERROR_OUT_OF_DATE_KHR => {
                // Nothing was acquired. The next frame rebuilds and captures.
                p.stale = true;
                p.capture_next = capture;
                return Ok(());
            }
            VK_TIMEOUT | VK_NOT_READY => return Err(GpuError::Timeout),
            result => return Err(GpuError::Vk { call: "vkAcquireNextImageKHR", result }),
        }
        let (image, framebuffer) = (p.images[image_index as usize], p.framebuffers[image_index as usize]);

        let d = &self.gpu.d;
        let cmd = slot.cmd;
        let submitted;
        // SAFETY: all handles are live objects of this device; every pointer
        // references a local that outlives the call; the command buffer is
        // not pending (its slot was waited for above).
        unsafe {
            let begin = VkCommandBufferBeginInfo { flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..VkCommandBufferBeginInfo::new() };
            vk("vkBeginCommandBuffer", (d.vkBeginCommandBuffer)(cmd, &begin))?;
            self.record_pass(cmd, framebuffer, frame, &resolved, stats);
            if capture {
                // The render pass left the image ready to present, and its
                // dependency made that visible to the transfer stage. Borrow
                // it for a copy, then put it back.
                let range = VkImageSubresourceRange {
                    aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                    baseMipLevel: 0,
                    levelCount: 1,
                    baseArrayLayer: 0,
                    layerCount: 1,
                };
                let barrier = |src_access, dst_access, old, new| VkImageMemoryBarrier {
                    srcAccessMask: src_access,
                    dstAccessMask: dst_access,
                    oldLayout: old,
                    newLayout: new,
                    srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                    dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                    image,
                    subresourceRange: range,
                    ..VkImageMemoryBarrier::new()
                };
                let to_copy =
                    barrier(0, VK_ACCESS_TRANSFER_READ_BIT, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL);
                (d.vkCmdPipelineBarrier)(
                    cmd,
                    VK_PIPELINE_STAGE_TRANSFER_BIT,
                    VK_PIPELINE_STAGE_TRANSFER_BIT,
                    0,
                    0,
                    null(),
                    0,
                    null(),
                    1,
                    &to_copy,
                );
                self.record_readback(cmd, image);
                let to_present = barrier(0, 0, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR);
                (d.vkCmdPipelineBarrier)(
                    cmd,
                    VK_PIPELINE_STAGE_TRANSFER_BIT,
                    VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,
                    0,
                    0,
                    null(),
                    0,
                    null(),
                    1,
                    &to_present,
                );
            }
            vk("vkEndCommandBuffer", (d.vkEndCommandBuffer)(cmd))?;
            // Rendering waits for the image at the stage that first writes it.
            let wait_stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
            let submit = VkSubmitInfo {
                waitSemaphoreCount: 1,
                pWaitSemaphores: &slot.acquired,
                pWaitDstStageMask: &wait_stage,
                commandBufferCount: 1,
                pCommandBuffers: &cmd,
                signalSemaphoreCount: 1,
                pSignalSemaphores: &slot.rendered,
                ..VkSubmitInfo::new()
            };
            submitted = vk("vkQueueSubmit", (d.vkQueueSubmit)(self.gpu.queue, 1, &submit, slot.fence));
        }
        submitted?;
        self.slots[slot_index].pending = true;

        let info = VkPresentInfoKHR {
            waitSemaphoreCount: 1,
            pWaitSemaphores: &slot.rendered,
            swapchainCount: 1,
            pSwapchains: &swapchain,
            pImageIndices: &image_index,
            ..VkPresentInfoKHR::new()
        };
        // A present may block (on the display's queue, or, with a CPU driver,
        // until the frame is rendered): that is waiting, not CPU work.
        let before = Instant::now();
        // SAFETY: live queue and swapchain; `image_index` was acquired above;
        // the semaphore is signalled by the submission just made.
        let presented = unsafe { (w.vkQueuePresentKHR)(self.gpu.queue, &info) };
        *blocked_ns += before.elapsed().as_nanos() as u64;
        let Target::Present(p) = &mut self.target else { unreachable!() };
        match presented {
            VK_SUCCESS => stats.presents = 1,
            VK_SUBOPTIMAL_KHR => {
                stats.presents = 1;
                p.stale = true;
            }
            // The frame was rendered but not shown; the semaphore wait still
            // happens, so the slot stays consistent.
            VK_ERROR_OUT_OF_DATE_KHR => p.stale = true,
            result => return Err(GpuError::Vk { call: "vkQueuePresentKHR", result }),
        }
        if capture {
            // The caller reads the pixels as soon as this returns.
            self.wait_slot(slot_index, blocked_ns)?;
            stats.readback_bytes = self.frame_bytes();
        }
        Ok(())
    }

    /// Records the render pass with every packet of `frame`.
    ///
    /// # Safety
    /// `cmd` is recording; `framebuffer` belongs to this engine's render
    /// pass and has its current size; `resolved[i]` is the live pipeline of
    /// packet `i`.
    unsafe fn record_pass(
        &self,
        cmd: VkCommandBuffer,
        framebuffer: VkFramebuffer,
        frame: &Frame,
        resolved: &[VkPipeline; MAX_PACKETS],
        stats: &mut FrameStats,
    ) {
        let d = &self.gpu.d;
        let extent = VkExtent2D { width: self.width, height: self.height };
        // SAFETY: per the contract above; pointers reference live locals.
        unsafe {
            let clear = VkClearValue { color: frame.clear_color };
            let pass = VkRenderPassBeginInfo {
                renderPass: self.render_pass,
                framebuffer,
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
            for (packet, &pipeline) in frame.packets().iter().zip(resolved) {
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
        }
        stats.passes += 1;
        stats.shaded_pixels += self.width as u64 * self.height as u64;
    }

    /// Records the copy of the whole target into the readback buffer.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass; `image` is the target that
    /// was just rendered, in `TRANSFER_SRC_OPTIMAL`; the readback buffer
    /// exists and holds a full frame.
    unsafe fn record_readback(&self, cmd: VkCommandBuffer, image: VkImage) {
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
        // SAFETY: per the contract above.
        unsafe {
            (self.gpu.d.vkCmdCopyImageToBuffer)(cmd, image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, self.readback.buffer, 1, &region);
        }
    }
}

/// Replaces the swapchain by one that fits the surface now. Waits for the
/// device first. Returns the new extent, or `None` when the surface has no
/// area: then no swapchain exists and `stale` stays set, so every frame
/// tries again.
fn rebuild_swapchain(gpu: &mut Gpu, p: &mut PresentState, render_pass: VkRenderPass, format: u32) -> Result<Option<VkExtent2D>, GpuError> {
    // No frame may still be rendering into the images that go away.
    gpu.wait_idle();
    for k in 0..p.image_count {
        gpu.destroy_framebuffer(core::mem::replace(&mut p.framebuffers[k], VkFramebuffer::NULL));
        gpu.destroy_image_view(core::mem::replace(&mut p.views[k], VkImageView::NULL));
    }
    p.image_count = 0;

    let caps = gpu.surface_capabilities()?;
    let extent = surface::choose_extent(&caps, p.requested);
    let old = core::mem::replace(&mut p.swapchain, VkSwapchainKHR::NULL);
    if extent.width == 0 || extent.height == 0 {
        gpu.destroy_swapchain(old);
        return Ok(None);
    }
    // Copying out of the images (capture) is optional for a surface.
    let copy = caps.supportedUsageFlags & VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
    p.can_capture = copy != 0;
    let desc = SwapchainDesc {
        format: p.surface_format,
        extent,
        min_image_count: surface::choose_image_count(&caps),
        usage: VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | copy,
        pre_transform: surface::choose_pre_transform(&caps),
        composite_alpha: surface::choose_composite_alpha(caps.supportedCompositeAlpha),
        present_mode: p.present_mode,
    };
    let created = gpu.create_swapchain(&desc, old);
    // Vulkan retires `old` whether or not the creation succeeded.
    gpu.destroy_swapchain(old);
    p.swapchain = created?;

    let count = gpu.swapchain_images(p.swapchain, &mut p.images)?;
    for k in 0..count {
        p.views[k] = gpu.create_image_view(p.images[k], format)?;
        // Counted as soon as the view exists, so a failure below is cleaned
        // up by the next rebuild or by `Drop`.
        p.image_count = k + 1;
        p.framebuffers[k] = gpu.create_framebuffer(render_pass, p.views[k], extent.width, extent.height)?;
    }
    p.stale = false;
    Ok(Some(extent))
}

#[inline]
fn vk(call: &'static str, result: VkResult) -> Result<(), GpuError> {
    if result == VK_SUCCESS { Ok(()) } else { Err(GpuError::Vk { call, result }) }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.gpu.wait_idle();
        self.destroy_retired(u64::MAX);
        for slot in &mut self.pipelines {
            if let Some(c) = slot.take() {
                self.gpu.destroy_pipeline(c.pipeline);
            }
        }
        for slot in self.slots {
            self.gpu.destroy_semaphore(slot.rendered);
            self.gpu.destroy_semaphore(slot.acquired);
            self.gpu.destroy_fence(slot.fence);
        }
        self.gpu.destroy_command_pool(self.pool);
        self.gpu.destroy_pipeline_layout(self.layout);
        self.gpu.destroy_shader_module(self.globe_frag);
        self.gpu.destroy_shader_module(self.globe_vert);
        self.gpu.destroy_host_buffer(self.readback);
        match &self.target {
            Target::Offscreen { image, framebuffer } => {
                self.gpu.destroy_framebuffer(*framebuffer);
                self.gpu.destroy_image(*image);
            }
            Target::Present(p) => {
                for k in 0..p.image_count {
                    self.gpu.destroy_framebuffer(p.framebuffers[k]);
                    self.gpu.destroy_image_view(p.views[k]);
                }
                self.gpu.destroy_swapchain(p.swapchain);
            }
        }
        self.gpu.destroy_render_pass(self.render_pass);
    }
}
