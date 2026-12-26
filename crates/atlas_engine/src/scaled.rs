//! What the engine enlarges the world with when a frame has it drawn smaller than the target
//! ([`Frame::world`], `docs/parts/pace.md`): an image for the world, passes that draw to it, and the program that
//! draws it to the target. Nothing of it exists before the first such frame, and of the passes only those that some
//! frame has needed: with land, with lines on it, with something that stands, with a ground that has a surface.
//!
//! The image is as large as the target, and each world is drawn in its upper left corner. So a frame may
//! have another size than the last at no cost. The passes are like the ones that draw to the target, but for what
//! becomes of the image, and Vulkan says that then the same programs draw in them: none is made twice.
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

use super::*;
use atlas_gpu::{LineImage, MaskImages, Picture};

/// A pass that draws to the world's image, and what it needs for that.
type Place = (VkRenderPass, VkFramebuffer);
pub(crate) const NOWHERE: Place = (VkRenderPass::NULL, VkFramebuffer::NULL);

/// How many kinds of passes there are: with nothing on the ground, with land, and with lines on that; the same three
/// for frames in which something stands ([`Frame::deep`]); and one for a ground with a surface.
const PLACES: usize = 7;
/// Those that have to go before the land and its mask do, the images of depth, or those of the ground's surface.
pub(crate) const ON_LAND: [usize; 4] = [1, 2, 4, 5];
pub(crate) const DEEP: [usize; 3] = [3, 4, 5];
pub(crate) const ON_GROUND: [usize; 1] = [6];

/// Which of them draws the world of `frame`.
fn kind(frame: &Frame) -> usize {
    if !frame.pieces().is_empty() {
        return ON_GROUND[0];
    }
    let on_land = if frame.draws_ground() { 1 + usize::from(frame.draws_lines()) } else { 0 };
    on_land + if frame.deep { DEEP[0] } else { 0 }
}

/// So many frames whose world is as large as the picture, and the image goes: some ten seconds of flight. That is ten times as long as
/// [those of depth](super::depth::REST) stay, for what chooses the scale may want it again at any time, and just when there is no time.
const REST: u64 = 600;
// No frame in flight uses it then.
const _: () = assert!(REST > FRAMES_IN_FLIGHT as u64);

pub(crate) struct WorldLayer {
    l: LayerFns,
    picture: Picture,
    /// Enlarges it, in the engine's own pass to the target.
    pipeline: VkPipeline,
    /// How large the image is: as large as the target, and all else that a pass draws to. 0: there is none.
    size: [u32; 2],
    /// Null until a frame of that kind comes.
    places: [Place; PLACES],
    /// The number of the last frame that wanted it.
    last_used: u64,
}

impl WorldLayer {
    /// Everything but what has a size. `to_target` is the engine's live pass, for a target of `format`.
    fn new(gpu: &mut Gpu, format: u32, to_target: VkRenderPass) -> Result<Self, GpuError> {
        const { assert!(4 * scale::WORDS as u32 == Picture::PUSH_BYTES) };
        let picture = gpu.create_picture(format)?;
        let mut layer = Self {
            l: *gpu.loaded_layer_fns().expect("the picture was made with them"),
            picture,
            pipeline: VkPipeline::NULL,
            size: [0; 2],
            places: [NOWHERE; PLACES],
            last_used: 0,
        };
        match layer.make(gpu, to_target) {
            Ok(()) => Ok(layer),
            Err(e) => {
                layer.destroy(gpu);
                Err(e)
            }
        }
    }

    fn make(&mut self, gpu: &mut Gpu, to_target: VkRenderPass) -> Result<(), GpuError> {
        let (vert, frag) = (packed::whole(&packed::ENLARGE_VERT)?, packed::whole(&packed::ENLARGE_FRAG)?);
        let desc = ScreenPipelineDesc {
            what: &"what enlarges the world",
            vert: &vert,
            frag: &frag,
            layout: self.picture.layout,
            render_pass: to_target,
            subpass: 0,
            deep: false,
        };
        // SAFETY: a live pass, per the contract above, and the picture's own layout. The programs are what `glslc`
        // produced from this repository's shaders for Vulkan 1.1. They use the push constants in the vertex stage and
        // the image at binding 0 in the other, and write one colour.
        self.pipeline = unsafe { gpu.create_screen_pipeline(&desc)? };
        Ok(())
    }

    /// Makes the image, this large, unless it is there. It is there until the target gets another size, or nobody has wanted it for
    /// long ([`release`](Self::release)).
    fn fit(&mut self, gpu: &mut Gpu, size: [u32; 2]) -> Result<(), GpuError> {
        if self.size == [0; 2] {
            // SAFETY: the layer's own picture, which has no image, and no frame in flight uses the one that it had, for that
            // is when it is released.
            unsafe { gpu.give_image(&mut self.picture, size[0], size[1])? };
            self.size = size;
        }
        Ok(())
    }

    /// Makes a pass of this kind and its framebuffer, unless they are there: both, or after an error none. They are there until
    /// what else they draw to goes ([`part`](Self::part)).
    fn join(&mut self, gpu: &mut Gpu, format: u32, kind: usize, with: With<'_>) -> Result<(), GpuError> {
        if !self.places[kind].1.is_null() {
            return Ok(());
        }
        let made = self.make_place(gpu, format, kind, with);
        if made.is_err() {
            // (No frame has seen any of it.)
            self.part(gpu, &[kind]);
        }
        made
    }

    fn make_place(&mut self, gpu: &mut Gpu, format: u32, kind: usize, with: With<'_>) -> Result<(), GpuError> {
        let (view, [width, height], end) = (self.picture.image.view, self.size, PassEnd::Drawn);
        let (pass, framebuffer) = &mut self.places[kind];
        let (lines, mask) = with.land.unwrap_or((LineImage::None, MaskImages::NULL));
        // For each of them: the pass was just made, for images like these. All of them are live, of this format or the one that
        // such an image always has, and as large as the target.
        match with {
            With { ground: Some(ground), .. } => {
                *pass = gpu.create_ground_render_pass(format, end, ground.counts())?;
                // SAFETY: see above; the ground's pass and its images count both, or neither.
                *framebuffer = unsafe { gpu.create_ground_framebuffer(*pass, view, ground.images(), width, height)? };
            }
            With { land, depth: Some(depth), .. } => {
                *pass = match land {
                    Some(_) => gpu.create_deep_masked_render_pass(format, end, lines)?,
                    None => gpu.create_deep_render_pass(format, end)?,
                };
                // SAFETY: see above; the samples of depth and colour are the engine's, and the mask the land's.
                *framebuffer = unsafe { gpu.create_deep_framebuffer(*pass, view, &mask, &depth.images, width, height)? };
            }
            With { land: Some(_), .. } => {
                *pass = gpu.create_masked_render_pass(format, end, lines)?;
                // SAFETY: see above; the mask is the land's.
                *framebuffer = unsafe { gpu.create_masked_framebuffer(*pass, view, &mask, width, height)? };
            }
            _ => {
                *pass = gpu.create_color_render_pass(format, end)?;
                // SAFETY: see above.
                *framebuffer = unsafe { gpu.create_framebuffer(*pass, view, width, height)? };
            }
        }
        Ok(())
    }

    /// Destroys the passes of these kinds. No frame in flight uses them.
    pub fn part(&mut self, gpu: &mut Gpu, kinds: &[usize]) {
        for kind in kinds {
            let (pass, framebuffer) = core::mem::replace(&mut self.places[*kind], NOWHERE);
            // SAFETY: the layer's own objects (or null), which nobody knows of any more; nothing uses them, per the
            // contract above.
            unsafe {
                gpu.destroy_framebuffer(framebuffer);
                gpu.destroy_render_pass(pass);
            }
        }
    }

    /// Destroys what has a size, and the passes to it. No frame in flight uses it.
    pub fn release(&mut self, gpu: &mut Gpu) {
        self.part(gpu, &core::array::from_fn::<_, PLACES, _>(|kind| kind));
        self.size = [0; 2];
        // SAFETY: as in `part`. What was made for something goes before it.
        unsafe { gpu.destroy_image(core::mem::replace(&mut self.picture.image, Image::NULL)) };
    }

    /// Destroys all of it. No frame in flight uses any of it.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        self.release(gpu);
        // SAFETY: as in `release`.
        unsafe {
            gpu.destroy_pipeline(core::mem::replace(&mut self.pipeline, VkPipeline::NULL));
            gpu.destroy_picture(core::mem::replace(&mut self.picture, Picture::NULL));
        }
    }

    /// Where the world of `frame` is drawn.
    pub fn place(&self, frame: &Frame) -> Place {
        self.places[kind(frame)]
    }
}

/// What a pass draws to besides the world's image. All of it is as large as the target, and so is that: a framebuffer may be
/// smaller than what it consists of, but where samples are resolved some drivers (SwiftShader's) take no notice of that.
struct With<'a> {
    land: Option<(LineImage, MaskImages)>,
    depth: Option<&'a DepthLayer>,
    ground: Option<&'a GroundLayer>,
}

impl Engine {
    /// Makes sure that there is what every frame with a world of this size needs, and says how many programs that took.
    /// If the GPU refuses any of it nothing of it stays, and frames at the scale of 1 are drawn.
    pub(crate) fn prepare_world(&mut self, world: [u32; 2]) -> Result<u32, GpuError> {
        // (As people see it, for a picture that is turned has the same.)
        let room = <[u32; 2]>::from(self.turn.size(scale::room(self.size().into()).into()));
        if world.contains(&0) || world[0] > room[0] || world[1] > room[1] {
            return Err(GpuError::InvalidArgument("a world for which there is no room in the picture"));
        }
        let made = self.make_world();
        if made.is_err() {
            // (It had no image yet, or none any more. So no frame in flight uses any of it.)
            self.drop_world();
        }
        made.map_err(refused)
    }

    fn make_world(&mut self) -> Result<u32, GpuError> {
        let mut made = 0;
        if self.world.is_none() {
            self.world = Some(WorldLayer::new(&mut self.gpu, self.format, self.render_pass)?);
            made = 1;
        }
        let layer = self.world.as_mut().expect("made if it was not there");
        layer.fit(&mut self.gpu, [self.width, self.height])?;
        layer.last_used = self.frame_index;
        Ok(made)
    }

    /// Makes the pass that draws the world of `frame`, if that is enlarged. All else that it draws to is there: `frame` is
    /// drawn next. If the GPU refuses it all that enlarges goes, the image first of all: who has no memory for a pass needs that
    /// for something else.
    pub(crate) fn join_world(&mut self, frame: &Frame) -> Result<(), GpuError> {
        let Some(layer) = self.world.as_mut().filter(|_| frame.world.is_some()) else { return Ok(()) };
        let with = With {
            land: self.land.as_ref().filter(|_| frame.draws_ground()).map(|land| land.mask(frame.draws_lines())),
            depth: self.depth.as_ref().filter(|_| frame.deep),
            ground: self.ground.as_ref().filter(|_| !frame.pieces().is_empty()),
        };
        let Err(why) = layer.join(&mut self.gpu, self.format, kind(frame), with) else { return Ok(()) };
        // (The frames before this one may have been enlarged, and the GPU may still be at it.)
        self.wait_for_all(&mut 0)?;
        self.drop_world();
        Err(refused(why))
    }

    /// The image goes when no frame has been enlarged for long, and with it the passes that draw to it. What takes long to make stays: the
    /// program. Every frame up to the one before the last is complete.
    pub(crate) fn let_world_rest(&mut self) {
        let now = self.frame_index;
        if self.world.as_ref().is_some_and(|world| world.size != [0; 2] && now - world.last_used > REST) {
            self.release_world();
        }
    }

    /// Destroys what there is for enlarging that goes by the size of the target. No frame in flight uses it.
    pub(crate) fn release_world(&mut self) {
        if let Some(world) = &mut self.world {
            world.release(&mut self.gpu);
        }
    }

    /// Destroys all that is there for enlarging, before the pass that does it goes. No frame in flight uses it.
    pub(crate) fn drop_world(&mut self) {
        if let Some(mut world) = self.world.take() {
            world.destroy(&mut self.gpu);
        }
    }

    /// Records the beginning of the pass that draws the world of `frame` to the target, as large as that is. What comes
    /// next is drawn over it.
    ///
    /// # Safety
    /// `cmd` is recording outside of a pass, behind the one that has drawn the world; `resolve_pipelines` accepted
    /// `frame`, which has one; the target has an image number `image`, with a framebuffer.
    pub(crate) unsafe fn record_enlarging(&self, cmd: VkCommandBuffer, image: usize, frame: &Frame, stats: &mut FrameStats) {
        let (Some(layer), Some(world)) = (&self.world, frame.world) else { return };
        let d = self.gpu.fns();
        let area = VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent: VkExtent2D { width: self.width, height: self.height } };
        // (All of it is drawn over. But a pass like the engine's others can only clear, which a GPU that draws in tiles does
        // for nothing, and which keeps it from reading what was there.)
        let clear = VkClearValue { color: frame.clear_color };
        let pass = VkRenderPassBeginInfo {
            renderPass: self.render_pass,
            framebuffer: self.target.framebuffer(image),
            renderArea: area,
            clearValueCount: 1,
            pClearValues: &clear,
            ..VkRenderPassBeginInfo::new()
        };
        let viewport = VkViewport { x: 0.0, y: 0.0, width: self.width as f32, height: self.height as f32, minDepth: 0.0, maxDepth: 1.0 };
        let words = scale::words([self.width, self.height], world, layer.size);
        let bytes = size_of_val(&words) as u32;
        let layout = layer.picture.layout;
        // SAFETY: per the contract above; the engine's own live objects, made for each other; pointers reference live
        // locals. The numbers are as many as the layout has room for.
        unsafe {
            self.gpu.record_drawn(cmd, &layer.picture);
            (d.vkCmdBeginRenderPass)(cmd, &pass, VK_SUBPASS_CONTENTS_INLINE);
            (d.vkCmdSetViewport)(cmd, 0, 1, &viewport);
            (d.vkCmdSetScissor)(cmd, 0, 1, &area);
            (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, layer.pipeline);
            (layer.l.vkCmdBindDescriptorSets)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, layout, 0, 1, &layer.picture.set, 0, null());
            (d.vkCmdPushConstants)(cmd, layout, VK_SHADER_STAGE_VERTEX_BIT, 0, bytes, words.as_ptr().cast());
            (d.vkCmdDraw)(cmd, 3, 1, 0, 0);
        }
        stats.passes += 1;
        stats.pipeline_binds += 1;
        stats.push_constant_bytes += bytes;
        stats.draw_calls += 1;
        stats.vertices += 3;
        stats.shaded_pixels += u64::from(self.width) * u64::from(self.height);
    }
}

/// Want of memory, or a format that this device cannot read between pixels: whatever it is, a frame that does not enlarge
/// needs none of it.
fn refused(e: GpuError) -> GpuError {
    match e {
        GpuError::Vk { result: VK_ERROR_DEVICE_LOST, .. } => e,
        _ => GpuError::NoSmallerWorld,
    }
}

/// Tests only: what ships cannot copy that image.
#[cfg(feature = "trace")]
impl Engine {
    /// The world as the last frame has drawn it, in rows without gaps, and as large as that one said it was, before it was
    /// enlarged. Nobody but an offscreen engine has it at hand.
    pub fn world_pixels(&mut self, [width, height]: [u32; 2]) -> Result<Vec<u8>, GpuError> {
        self.start_clock();
        self.wait_for_all(&mut 0)?;
        let room = self.world.as_ref().map_or([0; 2], |layer| layer.size);
        if !matches!(self.target, Target::Offscreen { .. }) || width == 0 || height == 0 || width > room[0] || height > room[1] {
            return Err(GpuError::InvalidArgument("no world of this size has been drawn"));
        }
        let image = self.world.as_ref().expect("it has room").picture.image.image;
        let bytes = u64::from(width) * u64::from(height) * u64::from(self.bytes_per_pixel);
        let copied = self.gpu.create_host_buffer(bytes, VK_BUFFER_USAGE_TRANSFER_DST_BIT)?;
        let layers =
            VkImageSubresourceLayers { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, layerCount: 1, ..VkImageSubresourceLayers::zeroed() };
        let region = VkBufferImageCopy {
            imageSubresource: layers,
            imageExtent: VkExtent3D { width, height, depth: 1 },
            ..VkBufferImageCopy::zeroed()
        };
        let barrier = VkImageMemoryBarrier {
            dstAccessMask: VK_ACCESS_TRANSFER_READ_BIT,
            oldLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
            newLayout: VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
            srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
            dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
            image,
            subresourceRange: VkImageSubresourceRange {
                aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                baseMipLevel: 0,
                levelCount: 1,
                baseArrayLayer: 0,
                layerCount: 1,
            },
            ..VkImageMemoryBarrier::new()
        };
        let (d, slot) = (self.gpu.fns(), self.slots[0]);
        let transfer = VK_PIPELINE_STAGE_TRANSFER_BIT;
        // SAFETY: the engine's own live objects, of which none is in use: all frames were waited for, so the fence of the first
        // slot is not signalled, and its command buffer can be recorded. The pointers reference live locals. A frame has
        // left the image as programs read it, and the next one does not ask how it finds it.
        let submitted = unsafe {
            let begin = VkCommandBufferBeginInfo { flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..VkCommandBufferBeginInfo::new() };
            vk("vkBeginCommandBuffer", (d.vkBeginCommandBuffer)(slot.cmd, &begin))?;
            let reading = VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT;
            (d.vkCmdPipelineBarrier)(slot.cmd, reading, transfer, 0, 0, null(), 0, null(), 1, &barrier);
            (d.vkCmdCopyImageToBuffer)(slot.cmd, image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, copied.buffer, 1, &region);
            let (after, before) = READBACK_STAGES;
            (d.vkCmdPipelineBarrier)(slot.cmd, after, before, 0, 0, null(), 1, &readback_to_host(copied.buffer), 0, null());
            vk("vkEndCommandBuffer", (d.vkEndCommandBuffer)(slot.cmd))?;
            let submit = VkSubmitInfo { commandBufferCount: 1, pCommandBuffers: &slot.cmd, ..VkSubmitInfo::new() };
            vk("vkQueueSubmit", (d.vkQueueSubmit)(self.gpu.queue(), 1, &submit, slot.fence))
        };
        submitted?;
        self.slots[0].pending = true;
        self.wait_for_all(&mut 0)?;
        // SAFETY: the buffer has so many bytes, which stay where they are until it is destroyed, and the copy is done.
        let pixels = unsafe { core::slice::from_raw_parts(copied.mapped, bytes as usize) }.to_vec();
        // SAFETY: the buffer made above, which nobody uses any more.
        unsafe { self.gpu.destroy_host_buffer(copied) };
        Ok(pixels)
    }
}
