//! What the engine draws the ground with where it has a surface (`atlas_ground`): the heights of its pieces, in the GPU's
//! memory, a pass whose first part draws how far away it is and which way it goes, and the programs for that. All of it exists only
//! while the engine has such a ground ([`Engine::set_ground`]). A frame without pieces of it is drawn as if there were none.
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

use super::*;
use atlas_frame::{FACE_WORDS, PIECE_WORDS};
use atlas_gpu::{Bindings, LineImage, Sheets};
use atlas_ground::{NUMBERS, Surface, WALLS};

pub(crate) struct GroundLayer {
    l: LayerFns,
    /// Which ground it is: [`Surface::id`].
    id: u64,
    /// The heights of all pieces, and behind them the numbers of the corners that the triangles of each consist of.
    words: HostBuffer,
    heights: usize,
    /// They take the place that those of the land have for the globe's program.
    pub bindings: Bindings,
    /// With photos: behind how many bytes the programs of the next frame find what they are told of them.
    pub told: Option<u32>,
    /// What the pass was made for. Undefined while there is none.
    format: u32,
    pub pass: VkRenderPass,
    program: VkPipeline,
    /// Whether all pieces are drawn once more, to count what is behind the ground, and the program for that. Else that is null.
    counts: bool,
    counting: VkPipeline,
    /// How far away it is, and which way it goes. As large as the target, and null while that has no size.
    depth: Image,
    ways: Image,
    /// One for each image of the target.
    pub framebuffers: [VkFramebuffer; MAX_SWAPCHAIN_IMAGES],
}

impl GroundLayer {
    /// Everything but what depends on the target's size ([`fit`](Self::fit)). `photos` are those of the ground, if there are any, and outlive
    /// the layer.
    pub fn new(gpu: &mut Gpu, surface: &Surface, format: u32, end: PassEnd, photos: Option<&Sheets>) -> Result<Self, GpuError> {
        const { assert!(4 * (FACE_WORDS + PIECE_WORDS) <= MAX_PUSH_BYTES) };
        gpu.check_depth()?;
        let bindings = gpu.create_bindings(MAX_PUSH_BYTES as u32, LineImage::Two, [false, photos.is_some()])?;
        if let Some(sheets) = photos {
            // SAFETY: both were made by this `Gpu`, and nobody knows of the set yet.
            unsafe { gpu.bind_sheets(&bindings, 1, sheets) };
        }
        let mut layer = Self {
            l: *gpu.loaded_layer_fns().expect("the bindings were made with them"),
            id: surface.id(),
            words: HostBuffer::NULL,
            heights: surface.words().len(),
            bindings,
            told: photos.map(|_| 0),
            format: VK_FORMAT_UNDEFINED,
            pass: VkRenderPass::NULL,
            program: VkPipeline::NULL,
            counts: false,
            counting: VkPipeline::NULL,
            depth: Image::NULL,
            ways: Image::NULL,
            framebuffers: [VkFramebuffer::NULL; MAX_SWAPCHAIN_IMAGES],
        };
        let mut words = surface.words().to_vec();
        let mut numbers = atlas_ground::numbers().map(u32::from);
        while let (Some(one), Some(other)) = (numbers.next(), numbers.next()) {
            words.push(one | other << 16);
        }
        let made = gpu.create_mesh_buffer(&words).map(|buffer| layer.words = buffer);
        match made.and_then(|()| layer.paint_on(gpu, format, end)) {
            Ok(()) => Ok(layer),
            Err(e) => {
                layer.destroy(gpu);
                Err(e)
            }
        }
    }

    /// Makes pass and program for targets of `format`, unless they are. No frame in flight uses the ones there are,
    /// and nothing else that was made for them is left: no framebuffer, no pipeline of the engine's.
    pub fn paint_on(&mut self, gpu: &mut Gpu, format: u32, end: PassEnd) -> Result<(), GpuError> {
        if self.format == format {
            return Ok(());
        }
        self.release_pass(gpu);
        let (vert, frag) = (packed::whole(&packed::GROUND_VERT)?, packed::whole(&packed::GROUND_FRAG)?);
        self.pass = gpu.create_ground_render_pass(format, end, self.counts)?;
        // SAFETY: the pass was just made, and the layout is the layer's own. The programs are what `glslc` produced from
        // this repository's shaders for Vulkan 1.1, and the device is no older. They have an entry point `main` and use of the
        // layout the push constants and the buffer at binding 0.
        self.program = unsafe { gpu.create_ground_pipeline([&vert, &frag], self.bindings.layout, self.pass)? };
        if self.counts {
            // SAFETY: the same.
            self.counting = unsafe { gpu.create_counting_pipeline(&vert, self.bindings.layout, self.pass)? };
        }
        self.format = format;
        Ok(())
    }

    /// The same for a pass that counts, or for one that does not. The device can count then.
    pub fn count(&mut self, gpu: &mut Gpu, counts: bool, end: PassEnd) -> Result<(), GpuError> {
        let format = self.format;
        self.release(gpu);
        self.release_pass(gpu);
        self.counts = counts;
        self.paint_on(gpu, format, end)
    }

    pub fn counts(&self) -> bool {
        self.counts
    }

    /// The two images, for a pass that draws somewhere else ([`WorldLayer`]).
    pub fn images(&self) -> [&Image; 2] {
        [&self.depth, &self.ways]
    }

    /// Makes the two images, and connects them with those of the target: all, or after an error none. `views` are live,
    /// of images of this size and of the format the pass was made for. There was no size before
    /// ([`release`](Self::release)).
    pub fn fit(&mut self, gpu: &mut Gpu, views: &[VkImageView], width: u32, height: u32) -> Result<(), GpuError> {
        let made = self.make_images(gpu, views, width, height);
        if made.is_err() {
            // (No frame has seen any of them.)
            self.release(gpu);
        }
        made
    }

    fn make_images(&mut self, gpu: &mut Gpu, views: &[VkImageView], width: u32, height: u32) -> Result<(), GpuError> {
        self.depth = gpu.create_ground_image(width, height, self.counts)?;
        self.ways = gpu.create_ways_image(width, height)?;
        for (framebuffer, view) in self.framebuffers.iter_mut().zip(views) {
            // SAFETY: the layer's own pass, a view as the contract above says, and the images just made for this size.
            *framebuffer = unsafe { gpu.create_ground_framebuffer(self.pass, *view, [&self.depth, &self.ways], width, height)? };
        }
        // SAFETY: the layer's own live objects. No command buffer in flight uses the set: those that did had
        // framebuffers, and there were none.
        unsafe { gpu.bind_ground(&self.bindings, &self.words, [&self.depth, &self.ways]) };
        Ok(())
    }

    /// Destroys what has the target's size. No frame in flight uses it.
    pub fn release(&mut self, gpu: &mut Gpu) {
        // SAFETY: the layer's own objects (or null), replaced by null, the framebuffers before the images that they
        // consist of; nothing uses them, per the contract above.
        unsafe {
            for framebuffer in &mut self.framebuffers {
                gpu.destroy_framebuffer(core::mem::replace(framebuffer, VkFramebuffer::NULL));
            }
            for image in [&mut self.depth, &mut self.ways] {
                gpu.destroy_image(core::mem::replace(image, Image::NULL));
            }
        }
    }

    /// The framebuffers are gone ([`release`](Self::release)).
    fn release_pass(&mut self, gpu: &mut Gpu) {
        self.format = VK_FORMAT_UNDEFINED;
        // SAFETY: as in `release`; the program before the pass that it was made for.
        unsafe {
            gpu.destroy_pipeline(core::mem::replace(&mut self.program, VkPipeline::NULL));
            gpu.destroy_pipeline(core::mem::replace(&mut self.counting, VkPipeline::NULL));
            gpu.destroy_render_pass(core::mem::replace(&mut self.pass, VkRenderPass::NULL));
        }
    }

    /// Destroys all of it. No frame in flight uses any of it, and no pipeline that was made for its pass is left.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        self.release(gpu);
        self.release_pass(gpu);
        // SAFETY: as in `release`; the set in the bindings, which leads to the buffer, goes first.
        unsafe {
            gpu.destroy_bindings(core::mem::replace(&mut self.bindings, Bindings::NULL));
            gpu.destroy_host_buffer(core::mem::replace(&mut self.words, HostBuffer::NULL));
        }
    }

    /// Checks that the pieces of `frame` are some of those that the engine has, and can be drawn to a target of `images`
    /// images.
    pub fn check(&self, frame: &Frame, images: usize) -> Result<(), GpuError> {
        if frame.ground.id != self.id {
            return Err(GpuError::FrameMismatch);
        }
        if frame.draws_ground() || frame.deep {
            return Err(GpuError::InvalidArgument("a ground with a surface has no land and no buildings on it yet"));
        }
        atlas_ground::check(&frame.ground, frame.pieces(), self.heights).map_err(GpuError::InvalidArgument)?;
        if self.framebuffers[..images].iter().any(|framebuffer| framebuffer.is_null()) {
            return Err(GpuError::NoTarget);
        }
        Ok(())
    }

    /// Records the pieces of `frame`, of which there are some, and goes on to the part of the pass that draws the picture.
    ///
    /// # Safety
    /// `cmd` is recording in the first part of a pass begun with this layer's `pass` and one of its framebuffers, with
    /// viewport and scissor set; [`check`](Self::check) accepted `frame`; `d` are the commands of the device that all of
    /// this belongs to.
    pub unsafe fn record(&self, d: &DeviceFns, cmd: VkCommandBuffer, frame: &Frame, stats: &mut FrameStats) {
        let layout = self.bindings.layout;
        let push = |from: usize, words: &[u32], stats: &mut FrameStats| {
            let (from, bytes) = (4 * from as u32, size_of_val(words) as u32);
            stats.push_constant_bytes += bytes;
            // SAFETY: per the contract above; the words are live, and they end inside of the layout's range (see `new`).
            unsafe {
                let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
                (d.vkCmdPushConstants)(cmd, layout, stages, from, bytes, words.as_ptr().cast());
            }
        };
        // SAFETY: per the contract above; the pointers reference live objects; the numbers of corners are inside of the
        // buffer, and so are the heights that they lead to in a piece that `check` accepted.
        unsafe {
            let (set, told) = (&self.bindings.set, self.told.as_ref());
            let bind = self.l.vkCmdBindDescriptorSets;
            bind(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, layout, 0, 1, set, told.is_some() as u32, told.map_or(null(), |told| told));
            (self.l.vkCmdBindIndexBuffer)(cmd, self.words.buffer, 4 * self.heights as u64, VK_INDEX_TYPE_UINT16);
            for program in [self.program, self.counting].into_iter().filter(|program| !program.is_null()) {
                (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, program);
                stats.pipeline_binds += 1;
                let mut face = None;
                for piece in frame.pieces() {
                    if face.replace(piece.face) != Some(piece.face) {
                        push(0, &frame.ground.push[piece.face as usize], stats);
                    }
                    push(FACE_WORDS, &piece.push, stats);
                    // (Those of the walls come last.)
                    let numbers = if piece.has_walls { NUMBERS + WALLS } else { NUMBERS } as u32;
                    (self.l.vkCmdDrawIndexed)(cmd, numbers, 1, 0, 0, 0);
                    stats.vertices += numbers;
                    stats.draw_calls += 1;
                }
            }
            (self.l.vkCmdNextSubpass)(cmd, VK_SUBPASS_CONTENTS_INLINE);
        }
    }
}
