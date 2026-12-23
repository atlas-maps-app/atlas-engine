//! What the engine draws land with (`atlas_land`): the corners of all outlines,
//! a pass with a mask, and the two programs that make the mask. All of it exists
//! only while the engine has land ([`Engine::set_land`]).
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all
//! of these objects. What it has to see to is said at each of them.

use super::*;
use atlas_frame::{LAND_WORDS, LandDraw, MAX_TILES, TILE_WORDS, TileDraw};
use atlas_gpu::{Bindings, MaskImages};
use atlas_land::shaders_gen::{COVER_FRAG, COVER_VERT, LAND_VERT};
use atlas_land::{Corners, MAX_CORNERS};

/// The part of the pass that draws what is seen. The mask is made before it.
pub(crate) const SEEN: u32 = 1;

pub(crate) struct LandLayer {
    l: LayerFns,
    /// Which land it is: [`Corners::id`].
    id: u64,
    /// How many corners there are.
    count: u32,
    corners: HostBuffer,
    pub bindings: Bindings,
    /// What pass and programs were made for. Undefined while there are none.
    format: u32,
    pub pass: VkRenderPass,
    counting: VkPipeline,
    covering: VkPipeline,
    /// As large as the target. Null while that has no size.
    images: MaskImages,
    /// One for each image of the target.
    framebuffers: [VkFramebuffer; MAX_SWAPCHAIN_IMAGES],
}

impl LandLayer {
    /// Everything but what depends on the target's size ([`fit`](Self::fit)).
    pub fn new(gpu: &mut Gpu, corners: &Corners, format: u32, end: PassEnd) -> Result<Self, GpuError> {
        let bindings = gpu.create_bindings(MAX_PUSH_BYTES as u32)?;
        let mut layer = Self {
            l: *gpu.loaded_layer_fns().expect("the bindings were made with them"),
            id: corners.id(),
            count: corners.words().len() as u32,
            corners: HostBuffer::NULL,
            bindings,
            format: VK_FORMAT_UNDEFINED,
            pass: VkRenderPass::NULL,
            counting: VkPipeline::NULL,
            covering: VkPipeline::NULL,
            images: MaskImages::NULL,
            framebuffers: [VkFramebuffer::NULL; MAX_SWAPCHAIN_IMAGES],
        };
        let mut made = gpu.create_word_buffer(corners.words()).map(|buffer| layer.corners = buffer);
        made = made.and_then(|()| layer.paint_on(gpu, format, end));
        match made {
            Ok(()) => Ok(layer),
            Err(e) => {
                layer.destroy(gpu);
                Err(e)
            }
        }
    }

    /// Makes pass and programs for targets of `format`, unless they are. No frame
    /// in flight uses the ones there are, and nothing else that was made for them
    /// is left: no framebuffer, no pipeline of the engine's.
    pub fn paint_on(&mut self, gpu: &mut Gpu, format: u32, end: PassEnd) -> Result<(), GpuError> {
        if self.format == format {
            return Ok(());
        }
        self.release_pass(gpu);
        self.pass = gpu.create_masked_render_pass(format, end)?;
        // SAFETY: the pass was just made, the layout is this layer's own. The
        // programs are what `glslc` produced from this repository's shaders for
        // Vulkan 1.1, and the device is no older. They have an entry point `main`
        // and use of the layout the push constants and the buffer at binding 0,
        // the last one writes one number.
        unsafe {
            self.counting = gpu.create_count_pipeline(&LAND_VERT, self.bindings.layout, self.pass)?;
            self.covering = gpu.create_cover_pipeline(&COVER_VERT, &COVER_FRAG, self.bindings.layout, self.pass)?;
        }
        self.format = format;
        Ok(())
    }

    /// Makes the images of the mask, and connects them with the target's: all, or
    /// after an error none. `views` are live, of images of this size and of the format
    /// the pass was made for. There was no size before ([`release`](Self::release)).
    pub fn fit(&mut self, gpu: &mut Gpu, views: &[VkImageView], width: u32, height: u32) -> Result<(), GpuError> {
        let made = self.make_images(gpu, views, width, height);
        if made.is_err() {
            // (No frame has seen any of them.)
            self.release(gpu);
        }
        made
    }

    fn make_images(&mut self, gpu: &mut Gpu, views: &[VkImageView], width: u32, height: u32) -> Result<(), GpuError> {
        self.images = gpu.create_mask_images(width, height)?;
        for (framebuffer, view) in self.framebuffers.iter_mut().zip(views) {
            // SAFETY: the layer's own pass, a view as the contract above says, and
            // the images just made for this size.
            *framebuffer = unsafe { gpu.create_masked_framebuffer(self.pass, *view, &self.images, width, height)? };
        }
        // SAFETY: the layer's own live objects. No command buffer in flight uses
        // the set: those that did had framebuffers, and there were none.
        unsafe { gpu.bind(&self.bindings, &self.corners, &self.images) };
        Ok(())
    }

    /// Destroys what has the target's size. No frame in flight uses it.
    pub fn release(&mut self, gpu: &mut Gpu) {
        // SAFETY: the layer's own objects (or null), replaced by null, the
        // framebuffers before the images that they consist of; nothing uses them,
        // per the contract above.
        unsafe {
            for framebuffer in &mut self.framebuffers {
                gpu.destroy_framebuffer(core::mem::replace(framebuffer, VkFramebuffer::NULL));
            }
            gpu.destroy_mask_images(core::mem::replace(&mut self.images, MaskImages::NULL));
        }
    }

    fn release_pass(&mut self, gpu: &mut Gpu) {
        self.format = VK_FORMAT_UNDEFINED;
        // SAFETY: as in `release`, the programs before their pass.
        unsafe {
            gpu.destroy_pipeline(core::mem::replace(&mut self.counting, VkPipeline::NULL));
            gpu.destroy_pipeline(core::mem::replace(&mut self.covering, VkPipeline::NULL));
            gpu.destroy_render_pass(core::mem::replace(&mut self.pass, VkRenderPass::NULL));
        }
    }

    /// Destroys all of it. No frame in flight uses any of it, and no pipeline that
    /// was made for its pass is left.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        self.release(gpu);
        self.release_pass(gpu);
        // SAFETY: as in `release`; the set in the bindings, which leads to the
        // buffer, goes first.
        unsafe {
            gpu.destroy_bindings(core::mem::replace(&mut self.bindings, Bindings::NULL));
            gpu.destroy_host_buffer(core::mem::replace(&mut self.corners, HostBuffer::NULL));
        }
    }

    /// Checks that `tiles` of `land` are such as can be drawn to a target of
    /// `images` images.
    pub fn check(&self, land: &LandDraw, tiles: &[TileDraw], images: usize) -> Result<(), GpuError> {
        if land.id != self.id {
            return Err(GpuError::FrameMismatch);
        }
        // An edge has two corners.
        let inside = |tile: &TileDraw| tile.count >= 2 && tile.first.checked_add(tile.count).is_some_and(|end| end <= self.count);
        if !tiles.iter().all(inside) {
            return Err(GpuError::InvalidArgument("a tile of land names corners that do not exist"));
        }
        if self.framebuffers[..images].iter().any(|framebuffer| framebuffer.is_null()) {
            return Err(GpuError::NoTarget);
        }
        Ok(())
    }

    pub fn framebuffer(&self, image: usize) -> VkFramebuffer {
        self.framebuffers[image]
    }

    /// Records the making of the mask, and goes on to the part of the pass that
    /// draws what is seen.
    ///
    /// # Safety
    /// `cmd` is recording in the first part of a pass begun with this layer's pass
    /// and one of its framebuffers, with viewport and scissor set; [`check`](Self::check)
    /// accepted `land` and `tiles`; `d` are the commands of the device that all of
    /// this belongs to.
    pub unsafe fn record(&self, d: &DeviceFns, cmd: VkCommandBuffer, land: &LandDraw, tiles: &[TileDraw], stats: &mut FrameStats) {
        let layout = self.bindings.layout;
        let mut push = |from: usize, words: &[u32]| {
            let (from, bytes) = (4 * from as u32, size_of_val(words) as u32);
            stats.push_constant_bytes += bytes;
            // SAFETY: per the contract above; the words are live, and they end inside
            // of the layout's range (see below).
            unsafe {
                let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
                (d.vkCmdPushConstants)(cmd, layout, stages, from, bytes, words.as_ptr().cast());
            }
        };
        const { assert!(4 * (LAND_WORDS + TILE_WORDS) <= MAX_PUSH_BYTES) };
        // All vertices of a frame can be counted, whatever its tiles are.
        const { assert!(3 * MAX_CORNERS * (MAX_TILES + 1) <= u32::MAX as usize) };
        // SAFETY: per the contract above; the pointers reference live objects; the
        // corners of a tile are inside the buffer.
        unsafe {
            (self.l.vkCmdBindDescriptorSets)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, layout, 0, 1, &self.bindings.set, 0, null());
            (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, self.counting);
            push(0, &land.push);
            for tile in tiles {
                push(LAND_WORDS, &tile.push);
                // A triangle for every edge, that is from every corner to the next.
                let vertices = 3 * (tile.count - 1);
                (d.vkCmdDraw)(cmd, vertices, 1, 3 * tile.first, 0);
                stats.vertices += vertices;
            }
            (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, self.covering);
            (d.vkCmdDraw)(cmd, 3, 1, 0, 0);
            (self.l.vkCmdNextSubpass)(cmd, VK_SUBPASS_CONTENTS_INLINE);
        }
        stats.pipeline_binds += 2;
        stats.draw_calls += tiles.len() as u32 + 1;
        stats.vertices += 3;
    }
}
