//! What the engine draws land with, and what is on it (`atlas_land`): the corners of
//! all outlines and lines, a pass with a mask, and the programs that make the mask and
//! draw the lines. All of it exists only while the engine has land
//! ([`Engine::set_land`]), and what is for lines only if that has some. Then there are two
//! passes, and a frame that shows no line is drawn as if there were none anywhere.
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all
//! of these objects. What it has to see to is said at each of them.

use super::*;
use alloc::{vec, vec::Vec};
use atlas_frame::{LAND_WORDS, TILE_WORDS, TileDraw};
use atlas_gpu::{Bindings, DepthImages, LineImage, MaskImages, Sheets};
use atlas_land::shaders_gen::{COVER_FRAG, LINE_FRAG, LINE_VERT};
use atlas_land::{Corners, lines, paint};

pub(crate) struct LandLayer {
    l: LayerFns,
    /// Which land it is: [`Corners::id`].
    id: u64,
    /// How many corners there always are, and whether some are of ice.
    count: u32,
    has_ice: bool,
    /// What the image for lines has for every pixel, if some are of lines: how much of it rivers and borders
    /// cover, and with roads how much motorways and others do.
    lines: LineImage,
    corners: HostBuffer,
    /// Behind those that are always there: see [`Corners::slots`].
    slots: Vec<Slot>,
    pub bindings: Bindings,
    /// With what covers it: behind how many bytes the programs of the next frame find what they are told of that.
    pub told: Option<u32>,
    /// What the passes were made for. Undefined while there are none.
    format: u32,
    /// For frames without lines, and for those with some: null if there are none.
    passes: [MaskPass; 2],
    /// The same for frames in which something stands. Null until there is one.
    deep: [MaskPass; 2],
    /// As large as the target. Null while that has no size.
    images: MaskImages,
}

/// Room for corners that come and go.
#[derive(Clone, Copy)]
struct Slot {
    /// How many there are.
    count: u32,
    /// The last frame that was drawn with some of them, or 0.
    drawn: u64,
}

/// A pass with a mask, with a part for lines or without, and what is made for it.
struct MaskPass {
    pass: VkRenderPass,
    counting: VkPipeline,
    /// Paints land where some was counted, if that is all.
    covering: VkPipeline,
    /// Paint land before ice is counted, and then ice over it. Null without any.
    covering_first: VkPipeline,
    icing: VkPipeline,
    /// Draws lines. Null in the pass without.
    lining: VkPipeline,
    /// One for each image of the target.
    framebuffers: [VkFramebuffer; MAX_SWAPCHAIN_IMAGES],
}

impl MaskPass {
    const NULL: Self = Self {
        pass: VkRenderPass::NULL,
        counting: VkPipeline::NULL,
        covering: VkPipeline::NULL,
        covering_first: VkPipeline::NULL,
        icing: VkPipeline::NULL,
        lining: VkPipeline::NULL,
        framebuffers: [VkFramebuffer::NULL; MAX_SWAPCHAIN_IMAGES],
    };
}

/// What a pass with a mask is made for.
#[derive(Clone, Copy)]
struct Made {
    format: u32,
    end: PassEnd,
    lines: LineImage,
    /// Its last part has depth.
    deep: bool,
    ice: bool,
}

impl MaskPass {
    /// Makes the pass and its programs. Whatever is made is in here, also after an error.
    fn make(&mut self, gpu: &mut Gpu, made: Made, layout: VkPipelineLayout) -> Result<(), GpuError> {
        let Made { format, end, lines, deep, ice } = made;
        let land_vert = packed::whole(&packed::LAND_VERT)?;
        let (cover_vert, cover_frag) = (packed::whole(&packed::COVER_VERT)?, packed::whole(&packed::COVER_FRAG)?);
        let mut room = [0; COVER_FRAG.len()];
        self.pass =
            if deep { gpu.create_deep_masked_render_pass(format, end, lines)? } else { gpu.create_masked_render_pass(format, end, lines)? };
        let pass = self.pass;
        // SAFETY: the pass was just made, and the layout is the land's own. The
        // programs are what `glslc` produced from this repository's shaders for
        // Vulkan 1.1, and the device is no older; with any paint they are valid
        // (`xtask shaders` asks `spirv-val`). They have an entry point `main` and
        // use of the layout the push constants and the buffer at binding 0. What
        // covers writes one number, and what draws lines four, in a pass with lines,
        // whose image has the first two or all of them.
        unsafe {
            self.counting = gpu.create_count_pipeline(&land_vert, layout, pass)?;
            let mut cover = |paint: f32, again| {
                let frag = atlas_spirv::cut(&cover_frag, &[paint.to_bits()], &mut room).map_err(GpuError::InvalidArgument)?;
                gpu.create_cover_pipeline(&cover_vert, frag, layout, pass, again)
            };
            self.covering = cover(paint::LAND_ALONE, false)?;
            if ice {
                self.covering_first = cover(paint::LAND, true)?;
                self.icing = cover(paint::ICE, false)?;
            }
            if lines != LineImage::None {
                let has_roads = lines == LineImage::Four;
                let (line_vert, line_frag) = (packed::whole(&packed::LINE_VERT)?, packed::whole(&packed::LINE_FRAG)?);
                let (mut one, mut other) = ([0; LINE_VERT.len()], [0; LINE_FRAG.len()]);
                let vert = atlas_spirv::cut(&line_vert, &[has_roads as u32], &mut one).map_err(GpuError::InvalidArgument)?;
                let frag = atlas_spirv::cut(&line_frag, &[has_roads as u32], &mut other).map_err(GpuError::InvalidArgument)?;
                self.lining = gpu.create_line_pipeline(vert, frag, layout, pass, lines)?;
            }
        }
        Ok(())
    }

    fn programs(&self) -> [VkPipeline; 5] {
        [self.counting, self.covering, self.covering_first, self.icing, self.lining]
    }

    /// Destroys all of it. No frame in flight uses any of it, and no pipeline of the engine's that was
    /// made for the pass is left.
    fn destroy(&mut self, gpu: &mut Gpu) {
        let it = core::mem::replace(self, Self::NULL);
        // SAFETY: the land's own objects (or null), which nobody knows of any more, users before what
        // they use; nothing uses them, per the contract above.
        unsafe {
            it.framebuffers.into_iter().for_each(|framebuffer| gpu.destroy_framebuffer(framebuffer));
            it.programs().into_iter().for_each(|program| gpu.destroy_pipeline(program));
            gpu.destroy_render_pass(it.pass);
        }
    }
}

impl LandLayer {
    /// Everything but what depends on the target's size ([`fit`](Self::fit)). `cover` is what covers it, if there is any, and outlives
    /// the layer.
    pub fn new(gpu: &mut Gpu, corners: &Corners, format: u32, end: PassEnd, cover: Option<&Sheets>) -> Result<Self, GpuError> {
        let lines = match corners.has_lines() {
            true if corners.has_line(Line::Roads) => LineImage::Four,
            true => LineImage::Two,
            false => LineImage::None,
        };
        let bindings = gpu.create_bindings(MAX_PUSH_BYTES as u32, lines, [cover.is_some(), false])?;
        if let Some(sheets) = cover {
            // SAFETY: both were made by this `Gpu`, and nobody knows of the set yet.
            unsafe { gpu.bind_sheets(&bindings, 0, sheets) };
        }
        let mut layer = Self {
            l: *gpu.loaded_layer_fns().expect("the bindings were made with them"),
            id: corners.id(),
            count: corners.words().len() as u32,
            has_ice: corners.has_ice(),
            lines,
            corners: HostBuffer::NULL,
            slots: vec![Slot { count: 0, drawn: 0 }; corners.slots()],
            bindings,
            told: cover.map(|_| 0),
            format: VK_FORMAT_UNDEFINED,
            passes: [MaskPass::NULL; 2],
            deep: [MaskPass::NULL; 2],
            images: MaskImages::NULL,
        };
        let words = corners.words();
        let room = corners.slots().saturating_mul(Corners::SLOT_WORDS).saturating_add(words.len());
        let mut made = gpu.create_word_room(room).map(|buffer| layer.corners = buffer);
        // SAFETY: the buffer was just made, and no command buffer knows of it.
        made = made.and_then(|()| unsafe { gpu.write_words(&layer.corners, 0, words) });
        made = made.and_then(|()| layer.paint_on(gpu, format, end));
        match made {
            Ok(()) => Ok(layer),
            Err(e) => {
                layer.destroy(gpu);
                Err(e)
            }
        }
    }

    /// Makes passes and programs for targets of `format`, unless they are. No frame
    /// in flight uses the ones there are, and nothing else that was made for them
    /// is left: no framebuffer, no pipeline of the engine's.
    pub fn paint_on(&mut self, gpu: &mut Gpu, format: u32, end: PassEnd) -> Result<(), GpuError> {
        if self.format == format {
            return Ok(());
        }
        self.release_passes(gpu);
        let has_lines = self.lines != LineImage::None;
        for (it, lines) in self.passes.iter_mut().zip([LineImage::None, self.lines]).take(1 + has_lines as usize) {
            it.make(gpu, Made { format, end, lines, deep: false, ice: self.has_ice }, self.bindings.layout)?;
        }
        self.format = format;
        Ok(())
    }

    /// Makes the pass for frames in which something stands, with `lines` or without, unless it is there. The
    /// land has lines if it is with them. Returns how many programs were made.
    pub fn deepen(&mut self, gpu: &mut Gpu, end: PassEnd, lines: bool) -> Result<u32, GpuError> {
        let it = &mut self.deep[lines as usize];
        if !it.pass.is_null() {
            return Ok(0);
        }
        let lines = if lines { self.lines } else { LineImage::None };
        let made = it.make(gpu, Made { format: self.format, end, lines, deep: true, ice: self.has_ice }, self.bindings.layout);
        // (Half of it is of no use, and no frame has seen it.)
        made.inspect_err(|_| it.destroy(gpu))?;
        Ok(it.programs().into_iter().filter(|program| !program.is_null()).count() as u32)
    }

    /// Connects that pass with the images of the target, those of the mask and `depth`, unless it is. They
    /// are live, and of this size, the mask's too ([`fit`](Self::fit)).
    pub fn connect(
        &mut self,
        gpu: &mut Gpu,
        views: &[VkImageView],
        depth: &DepthImages,
        lines: bool,
        [width, height]: [u32; 2],
    ) -> Result<(), GpuError> {
        let mask = MaskImages { lines: if lines { self.images.lines } else { atlas_gpu::Image::NULL }, ..self.images };
        let it = &mut self.deep[lines as usize];
        for (framebuffer, view) in it.framebuffers.iter_mut().zip(views).filter(|(framebuffer, _)| framebuffer.is_null()) {
            // SAFETY: the layer's own pass and images, and others as the contract above says.
            *framebuffer = unsafe { gpu.create_deep_framebuffer(it.pass, *view, &mask, depth, width, height)? };
        }
        Ok(())
    }

    /// Destroys the framebuffers that consist of images of depth, too, before those are destroyed. No frame
    /// in flight uses them.
    pub fn disconnect(&mut self, gpu: &mut Gpu) {
        for framebuffer in self.deep.iter_mut().flat_map(|it| &mut it.framebuffers) {
            // SAFETY: the layer's own object (or null), replaced by null; nothing uses it, per the contract
            // above.
            unsafe { gpu.destroy_framebuffer(core::mem::replace(framebuffer, VkFramebuffer::NULL)) };
        }
    }

    /// Destroys the passes for frames in which something stands. No frame in flight uses them, and no pipeline
    /// of the engine's that was made for them is left.
    pub fn flatten(&mut self, gpu: &mut Gpu) {
        self.deep.iter_mut().for_each(|it| it.destroy(gpu));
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
        self.images = gpu.create_mask_images(width, height, self.lines)?;
        // The pass without lines never hears of their image.
        let without = MaskImages { lines: atlas_gpu::Image::NULL, ..self.images };
        for (it, images) in self.passes.iter_mut().zip([&without, &self.images]).take(1 + (self.lines != LineImage::None) as usize) {
            for (framebuffer, view) in it.framebuffers.iter_mut().zip(views) {
                // SAFETY: the layer's own pass, a view as the contract above says, and
                // the images just made for this size.
                *framebuffer = unsafe { gpu.create_masked_framebuffer(it.pass, *view, images, width, height)? };
            }
        }
        // SAFETY: the layer's own live objects. No command buffer in flight uses
        // the set: those that did had framebuffers, and there were none.
        unsafe { gpu.bind(&self.bindings, &self.corners, &self.images) };
        Ok(())
    }

    /// Destroys what has the target's size. No frame in flight uses it.
    pub fn release(&mut self, gpu: &mut Gpu) {
        self.disconnect(gpu);
        // SAFETY: the layer's own objects (or null), replaced by null, the
        // framebuffers before the images that they consist of; nothing uses them,
        // per the contract above.
        unsafe {
            for framebuffer in self.passes.iter_mut().flat_map(|it| &mut it.framebuffers) {
                gpu.destroy_framebuffer(core::mem::replace(framebuffer, VkFramebuffer::NULL));
            }
            gpu.destroy_mask_images(core::mem::replace(&mut self.images, MaskImages::NULL));
        }
    }

    /// The framebuffers are gone ([`release`](Self::release)).
    fn release_passes(&mut self, gpu: &mut Gpu) {
        self.format = VK_FORMAT_UNDEFINED;
        self.passes.iter_mut().for_each(|it| it.destroy(gpu));
        self.flatten(gpu);
    }

    /// Destroys all of it. No frame in flight uses any of it, and no pipeline that
    /// was made for its passes is left.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        self.release(gpu);
        self.release_passes(gpu);
        // SAFETY: as in `release`; the set in the bindings, which leads to the
        // buffer, goes first.
        unsafe {
            gpu.destroy_bindings(core::mem::replace(&mut self.bindings, Bindings::NULL));
            gpu.destroy_host_buffer(core::mem::replace(&mut self.corners, HostBuffer::NULL));
        }
    }

    /// Copies corners into a slot, in place of those that were there. Whether it could: not if frame
    /// `last` was drawn with some of those. All frames before that one are complete.
    pub fn put(&mut self, gpu: &mut Gpu, slot: u32, words: &[u32], last: u64) -> Result<bool, GpuError> {
        let Some(it) = self.slots.get_mut(slot as usize) else {
            return Err(GpuError::InvalidArgument("a slot that does not exist"));
        };
        // (The shader for lines looks at the word behind each of their corners, too.)
        if words.len() >= Corners::SLOT_WORDS {
            return Err(GpuError::InvalidArgument("more corners than a slot has room for"));
        }
        if it.drawn != 0 && it.drawn >= last {
            return Ok(false);
        }
        let first = self.count as usize + slot as usize * Corners::SLOT_WORDS;
        // SAFETY: the layer's own live buffer. Frames before `last` are complete, per the contract above, that one
        // read nothing of this slot, and `check` lets none read beyond what is in one.
        unsafe {
            gpu.write_words(&self.corners, first, words)?;
            gpu.write_words(&self.corners, first + words.len(), &[lines::word(lines::BEGINS, [0, 0])])?;
        }
        it.count = words.len() as u32;
        Ok(true)
    }

    /// Checks that the tiles of `frame` are such as can be drawn to a target of
    /// `images` images. It is to be frame `number`.
    pub fn check(&mut self, frame: &Frame, images: usize, number: u64) -> Result<(), GpuError> {
        if frame.land.id != self.id {
            return Err(GpuError::FrameMismatch);
        }
        let mut corners = 0;
        let lines = Line::ALL.into_iter().flat_map(|line| frame.lines_of(line));
        for tile in Layer::ALL.into_iter().flat_map(|layer| frame.tiles_of(layer)).chain(lines) {
            let mut there = (0, self.count);
            if let Some(behind) = tile.first.checked_sub(self.count) {
                let slot = behind / Corners::SLOT_WORDS as u32;
                if let Some(it) = self.slots.get_mut(slot as usize) {
                    it.drawn = number;
                    there = (self.count + slot * Corners::SLOT_WORDS as u32, it.count);
                }
            }
            // An edge has two corners.
            if tile.count < 2 || (tile.first - there.0).checked_add(tile.count).is_none_or(|end| end > there.1) {
                return Err(GpuError::InvalidArgument("a tile names corners that do not exist"));
            }
            corners += u64::from(tile.count);
        }
        // (Only the same ones again and again are as many.) The other vertices of a frame
        // are three to cover land, three to cover ice, three for no line, three for each packet or as many
        // as it has stars, those of names, and those of houses if it has some.
        let packets: u64 = frame.packets().iter().map(|packet| u64::from(packet.vertex_count)).sum();
        let houses = if frame.drawn_houses().is_empty() { 0 } else { houses::MAX_VERTICES };
        if 3 * (corners + 3) + packets.max(3 * MAX_PACKETS as u64) + names::MAX_VERTICES + houses > u64::from(u32::MAX) {
            return Err(GpuError::InvalidArgument("tiles with more corners than can be counted"));
        }
        if !self.has_ice && frame.draws_ice() {
            return Err(GpuError::InvalidArgument("ice, of a land without any"));
        }
        let has_roads = frame.draws_lines_of(Line::Roads);
        if self.lines == LineImage::None && frame.draws_lines() || self.lines != LineImage::Four && has_roads {
            return Err(GpuError::InvalidArgument("lines, of a land without any"));
        }
        if self.passes[0].framebuffers[..images].iter().any(|framebuffer| framebuffer.is_null()) {
            return Err(GpuError::NoTarget);
        }
        Ok(())
    }

    fn passes(&self, deep: bool) -> &[MaskPass; 2] {
        if deep { &self.deep } else { &self.passes }
    }

    /// The pass for frames with `lines`, of a land with some, or for those without any; `deep`: in which
    /// something stands ([`deepen`](Self::deepen)). And which part of it draws what is seen: the mask is made
    /// before it, and the lines are drawn.
    pub fn pass(&self, lines: bool, deep: bool) -> (VkRenderPass, u32) {
        (self.passes(deep)[lines as usize].pass, 1 + lines as u32)
    }

    pub fn framebuffer(&self, lines: bool, deep: bool, image: usize) -> VkFramebuffer {
        self.passes(deep)[lines as usize].framebuffers[image]
    }

    /// Lets the programs that are drawn from now on find the corners, the mask and the lines.
    ///
    /// # Safety
    /// `cmd` is recording.
    pub unsafe fn bind(&self, cmd: VkCommandBuffer) {
        // SAFETY: per the contract above; the pointers reference a live set, for which the layout was made, and one number if the
        // set takes one.
        unsafe {
            (self.l.vkCmdBindDescriptorSets)(
                cmd,
                VK_PIPELINE_BIND_POINT_GRAPHICS,
                self.bindings.layout,
                0,
                1,
                &self.bindings.set,
                self.told.is_some() as u32,
                self.told.as_ref().map_or(null(), |told| told),
            )
        };
    }

    /// What a frame with `lines`, or one without, makes its mask in, and which kind of line image that has. A pass that
    /// draws somewhere else ([`WorldLayer`]) is made for the same.
    pub fn mask(&self, lines: bool) -> (LineImage, MaskImages) {
        if lines { (self.lines, self.images) } else { (LineImage::None, MaskImages { lines: atlas_gpu::Image::NULL, ..self.images }) }
    }

    /// Records the making of the mask and the drawing of the lines, and goes on to the
    /// part of the pass that draws what is seen. `shared`: what all tiles of areas share, for the
    /// viewport that is set. `to_the_picture` sets the one that lines and all else are drawn to.
    ///
    /// # Safety
    /// `cmd` is recording in the first part of a pass begun with this layer's
    /// [`pass`](Self::pass) for such a frame and one of its framebuffers, with viewport and
    /// scissor set; [`check`](Self::check) accepted `frame`; `d` are the commands of the
    /// device that all of this belongs to.
    pub unsafe fn record(
        &self,
        d: &DeviceFns,
        cmd: VkCommandBuffer,
        frame: &Frame,
        shared: &[u32; LAND_WORDS],
        to_the_picture: impl FnOnce(),
        stats: &mut FrameStats,
    ) {
        let layout = self.bindings.layout;
        let draws_lines = frame.draws_lines();
        let it = &self.passes(frame.deep)[draws_lines as usize];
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
        // SAFETY: per the contract above; the pointers reference live objects; the
        // corners of a tile are inside the buffer.
        unsafe {
            self.bind(cmd);
            // Lakes are counted together with the land, the other way round.
            let [land, lakes, ice] = Layer::ALL.map(|layer| frame.tiles_of(layer));
            let covering = if frame.draws_ice() { it.covering_first } else { it.covering };
            // Once, after the first program: all of them have the same layout.
            let mut once = Some(shared);
            // With no area in sight, what paints the land runs all the same, and paints nothing.
            // If nothing were drawn, this part of the pass might not hand on its samples, and the globe would
            // take anything for land: Adreno's drivers are known for that with a pass in which nothing is drawn
            // (`vulkan_add_work_to_empty_resolve_pass` in Dawn's list). Whether they do the same to a part that
            // only clears its image, as the one for lines, nobody has said, nor that they do not.
            let nothing = frame.tile_count() == 0;
            for (areas, program, is_needed) in [([land, lakes], covering, nothing), ([ice, &[]], it.icing, false)] {
                let is_empty = areas.iter().all(|tiles| tiles.is_empty());
                if is_empty && !is_needed {
                    continue;
                }
                if !is_empty {
                    (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, it.counting);
                    stats.pipeline_binds += 1;
                    if let Some(shared) = once.take() {
                        push(0, shared);
                    }
                }
                for tile in areas.into_iter().flatten() {
                    push(LAND_WORDS, &tile.push);
                    // A triangle for every edge, that is from every corner to the next.
                    let vertices = 3 * (tile.count - 1);
                    (d.vkCmdDraw)(cmd, vertices, 1, 3 * tile.first, 0);
                    stats.vertices += vertices;
                    stats.draw_calls += 1;
                }
                (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, program);
                (d.vkCmdDraw)(cmd, 3, 1, 0, 0);
                stats.vertices += 3;
                stats.draw_calls += 1;
                stats.pipeline_binds += 1;
                stats.shaded_pixels += frame.world_size().map(u64::from).iter().product::<u64>();
            }
            to_the_picture();
            (self.l.vkCmdNextSubpass)(cmd, VK_SUBPASS_CONTENTS_INLINE);
            if draws_lines {
                (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, it.lining);
                // (What `line.vert` draws of an edge depends on how large the picture is. Its triangles end
                // close behind the picture's sides: where they are cut off there they are off by nothing.)
                push(0, &frame.land.push);
                stats.pipeline_binds += 1;
                // In motion lines may come, and none be in sight yet. Then this is drawn: from the last corner of all
                // to the word after it, where a line would begin. That is no edge, and nothing is painted.
                let none = [TileDraw { first: self.count - 2, count: 2, push: [0; TILE_WORDS] }];
                let instead = none.iter().filter(|_| frame.line_count() == 0);
                for tile in Line::ALL.into_iter().flat_map(|line| frame.lines_of(line)).chain(instead) {
                    push(LAND_WORDS, &tile.push);
                    let vertices = 3 * (tile.count - 1);
                    (d.vkCmdDraw)(cmd, vertices, 1, 3 * tile.first, 0);
                    stats.vertices += vertices;
                    stats.draw_calls += 1;
                }
                (self.l.vkCmdNextSubpass)(cmd, VK_SUBPASS_CONTENTS_INLINE);
            }
        }
    }
}
