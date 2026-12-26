//! What the engine has of the air: the table that the globe's program reads it from (`atlas_globe::air`), another one for the
//! light of the Moon, and the program that fills them. There is one of each, however many frames are in flight: each frame
//! finds them as the one before left them, or fills them again when that is done with them. They exist from the first frame on
//! that reads them, and as long as the engine: that of the Moon from the first moonlit one.
//!
//! And from the first frame on that has an aurora to read there is an image for that
//! (`atlas_globe::aurora`), with its own program. Every such frame fills it. It is half as wide and
//! high as the target, and goes when that gets another size. It needs no table: without air, and where the
//! ground has a surface, there is none.
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

use super::*;
use crate::surface::IMAGINATION;
use atlas_frame::{AIR_WORDS, AuroraDraw};
use atlas_gpu::{Bindings, Cube, Tables};
use relief::takes;

/// What each table is filled from in a frame: that of the sun's light, and that of the Moon's.
type Numbers = [Option<[f32; AIR_WORDS]>; 2];

pub(crate) struct AirLayer {
    l: LayerFns,
    /// There is no second one until there is moonlight.
    tables: Tables,
    /// Fills them.
    pipeline: VkPipeline,
    /// Fills the image of the aurora. Null until there is one.
    aurora: VkPipeline,
    /// The numbers that each is full of, by a frame that was submitted. (As bits: what is no number is equal to itself.)
    filled: [Option<[u32; AIR_WORDS]>; 2],
    /// How the globe's program finds the tables, which are in descriptor set 3. In set 0 is the land, in set 1 are the
    /// stars, and in set 2 are light and shadow on the ground. The place in this list says which of them the program
    /// reads as well ([`takes`]). Null until it is needed.
    layouts: [VkPipelineLayout; 8],
}

/// What the tables of this frame are filled from.
pub(crate) fn numbers(frame: &Frame) -> Numbers {
    [frame.air, frame.moon_air]
}

/// See [`Engine::parts`].
pub(crate) const fn parts_for_driver(features: Features, vendor: u32, has_tables: bool) -> Features {
    let is_wrong = vendor == IMAGINATION;
    if has_tables {
        return if is_wrong { features.with(Features::AURORA_IMAGE_ALWAYS) } else { features };
    }
    let features = features.without(Features::AIR_TABLE).without(Features::AURORA_IMAGE);
    if is_wrong { features.without(Features::AURORA) } else { features }
}

impl AirLayer {
    /// For a frame that reads any of it, and with all that it reads. Returns how many programs were made as well.
    /// `layout` is live, and has room for the numbers in push constants. `target` is the size of the picture.
    pub fn new(gpu: &mut Gpu, layout: VkPipelineLayout, frame: &Frame, target: (u32, u32)) -> Result<(Self, u32), GpuError> {
        let [width, height] = atlas_globe::air::SIZE;
        let mut layer = Self {
            tables: gpu.create_tables(width, height)?,
            l: *gpu.loaded_layer_fns().expect("the room for tables was made with them"),
            pipeline: VkPipeline::NULL,
            aurora: VkPipeline::NULL,
            filled: [None; 2],
            layouts: [VkPipelineLayout::NULL; 8],
        };
        match layer.add(gpu, layout, frame, target) {
            Ok(made) => Ok((layer, made)),
            Err(e) => {
                layer.destroy(gpu);
                Err(e)
            }
        }
    }

    /// Makes sure that there is all that a frame reads, and returns how many programs were made for that.
    /// `layout` and `target` are as for [`new`](Self::new).
    pub fn add(&mut self, gpu: &mut Gpu, layout: VkPipelineLayout, frame: &Frame, target: (u32, u32)) -> Result<u32, GpuError> {
        let mut made = 0;
        if frame.air.is_some() {
            made += u32::from(self.add_sun(gpu, layout)?);
        }
        if frame.moon_air.is_some() {
            // SAFETY: the layer's own live tables, of this `Gpu`. There is moonlight only where there is air.
            unsafe { gpu.add_table(&mut self.tables, 1)? };
        }
        if frame.aurora.is_some() {
            made += u32::from(self.add_aurora(gpu, layout, target, frame.air.is_none())?);
        }
        Ok(made)
    }

    /// Makes sure that there is a table for the light of the sun, and what fills that and the other one. Returns whether
    /// the program that does is a new one.
    fn add_sun(&mut self, gpu: &mut Gpu, layout: VkPipelineLayout) -> Result<bool, GpuError> {
        // SAFETY: the layer's own live tables, of this `Gpu`.
        unsafe { gpu.add_table(&mut self.tables, 0)? };
        if !self.pipeline.is_null() {
            return Ok(false);
        }
        let (vert, frag) = (packed::whole(&packed::AIR_TABLE_VERT)?, packed::whole(&packed::AIR_TABLE_FRAG)?);
        let what = &"what fills the table of the air";
        let desc = ScreenPipelineDesc { what, vert: &vert, frag: &frag, layout, render_pass: self.tables.pass, subpass: 0, deep: false };
        // SAFETY: the tables' own live pass, and a live layout. The programs are what `glslc` produced from
        // this repository's shaders for Vulkan 1.1. They use only the push constants, and write to each of the
        // table's images.
        self.pipeline = unsafe { gpu.create_table_pipeline(&desc)? };
        Ok(true)
    }

    /// Makes sure that there is an image for an aurora in a target of this size, and what fills it.
    /// Returns whether the program that does is a new one. `alone`: whether the frame reads it and no table.
    fn add_aurora(&mut self, gpu: &mut Gpu, layout: VkPipelineLayout, target: (u32, u32), alone: bool) -> Result<bool, GpuError> {
        let [width, height] = atlas_globe::aurora::image_for(target.0, target.1);
        // SAFETY: the layer's own live tables, of this `Gpu`. Without an image there is no frame in
        // flight that reads one: `release` was called for the one before.
        unsafe { gpu.add_beside(&mut self.tables, width, height, alone)? };
        if !self.aurora.is_null() {
            return Ok(false);
        }
        let mut room = [0; GLOBE_VERT.len() + GLOBE_FRAG.len()];
        let (vert, frag) = programs(&atlas_globe::aurora::FILLER, &mut room)?;
        let what = &"what fills the image of the aurora";
        let desc = ScreenPipelineDesc { what, vert, frag, layout, render_pass: self.tables.beside_pass, subpass: 0, deep: false };
        // SAFETY: that image's own live pass, and a live layout. The programs are what `glslc`
        // produced from this repository's shaders for Vulkan 1.1, cut as `xtask shaders` has had it
        // checked. They use only the push constants, and write one color.
        self.aurora = unsafe { gpu.create_screen_pipeline(&desc)? };
        Ok(true)
    }

    /// Destroys what has the size of the target. No frame is in flight.
    pub fn release(&mut self, gpu: &mut Gpu) {
        // SAFETY: the layer's own live tables, and nothing uses them, per the contract above.
        unsafe { gpu.drop_beside(&mut self.tables) };
    }

    /// Makes sure that there is a [`layout`](Self::layout) for a program that reads the tables and these: land and
    /// stars, and light and shadow on the ground. They are live.
    pub fn join(&mut self, gpu: &mut Gpu, others: [Option<&Bindings>; 2], relief: Option<&Cube>) -> Result<(), GpuError> {
        let layout = &mut self.layouts[place([others[0].is_some(), others[1].is_some(), relief.is_some()])];
        if layout.is_null() {
            // SAFETY: live objects of this `Gpu`, made with as many push constants.
            *layout = unsafe { gpu.create_table_layout(MAX_PUSH_BYTES as u32, &self.tables, others, relief)? };
        }
        Ok(())
    }

    /// Destroys the layouts of programs that read what is in this descriptor set as well, before that goes. No frame
    /// in flight uses them, and no pipeline is left that was made for them.
    pub fn part(&mut self, gpu: &mut Gpu, set: usize) {
        for (_, layout) in self.layouts.iter_mut().enumerate().filter(|(n, _)| takes(*n, set)) {
            // SAFETY: the layer's own object (or null), replaced by null; nothing uses it, per the
            // contract above.
            unsafe { gpu.destroy_pipeline_layout(core::mem::replace(layout, VkPipelineLayout::NULL)) };
        }
    }

    /// What the globe's program is made for, and drawn with, that reads the tables, and maybe land, stars, and light
    /// and shadow on the ground. [`join`](Self::join) has made it.
    pub fn layout(&self, others: [bool; 3]) -> VkPipelineLayout {
        self.layouts[place(others)]
    }

    /// Records a pass for each table that is not full of just these numbers, and fills it from them.
    ///
    /// # Safety
    /// `cmd` is recording outside of a pass, and `layout` is what [`new`](Self::new) was given. For whatever there are numbers,
    /// there is a table ([`add`](Self::add)).
    pub unsafe fn record(&self, d: &DeviceFns, cmd: VkCommandBuffer, layout: VkPipelineLayout, numbers: &Numbers, stats: &mut FrameStats) {
        for ((table, filled), numbers) in self.tables.framebuffers.iter().zip(&self.filled).zip(numbers) {
            if let Some(numbers) = numbers.as_ref().filter(|numbers| *filled != Some(numbers.map(f32::to_bits))) {
                let to = (self.tables.pass, *table, self.pipeline);
                // SAFETY: per the contract above; these are the layer's own, and made for each
                // other.
                unsafe { fill(d, cmd, layout, to, atlas_globe::air::SIZE, (numbers.as_ptr().cast(), size_of_val(numbers)), stats) };
            }
        }
    }

    /// Records the pass that fills the image of the aurora.
    ///
    /// # Safety
    /// As for [`record`](Self::record), and [`add`](Self::add) was called for this frame.
    pub unsafe fn record_aurora(
        &self,
        d: &DeviceFns,
        cmd: VkCommandBuffer,
        layout: VkPipelineLayout,
        aurora: &AuroraDraw,
        stats: &mut FrameStats,
    ) {
        let to = (self.tables.beside_pass, self.tables.beside_framebuffer, self.aurora);
        // SAFETY: per the contract above; these are the layer's own, and made for each other.
        unsafe { fill(d, cmd, layout, to, aurora.size, (aurora.push.as_ptr().cast(), size_of_val(&aurora.push)), stats) };
    }

    /// A frame for which [`record`](Self::record) was called with these numbers was submitted.
    pub fn is_filled(&mut self, numbers: &Numbers) {
        for (filled, numbers) in self.filled.iter_mut().zip(numbers) {
            *filled = numbers.map(|numbers| numbers.map(f32::to_bits)).or(*filled);
        }
    }

    /// Lets the programs that are drawn from now on find the tables of a frame with these numbers,
    /// and the image of the aurora if it has filled that. Without moonlight they find that of the
    /// sun in the place of the Moon's, and do not look at it. Without any numbers they find the image, and no table.
    ///
    /// # Safety
    /// `cmd` is recording, and [`record`](Self::record) was called for it with these numbers. `layout` is the one that the
    /// programs were made for.
    pub unsafe fn bind(&self, cmd: VkCommandBuffer, layout: VkPipelineLayout, numbers: &Numbers, with_aurora: bool) {
        let [sun, moon] = numbers.map(|numbers| numbers.is_some());
        let set = self.tables.sets[if sun { usize::from(moon) + 2 * usize::from(with_aurora) } else { 4 }];
        // SAFETY: per the contract above; the pointer references a live set, which `layout` has room for in
        // this place.
        unsafe { (self.l.vkCmdBindDescriptorSets)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, layout, 3, 1, &set, 0, null()) };
    }

    /// Destroys all of it. No frame in flight uses any of it, and no pipeline is left that was made
    /// for it.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        // SAFETY: the layer's own objects (or null), replaced by null; nothing uses them, per the
        // contract above. What was made for something goes before it.
        unsafe {
            for layout in &mut self.layouts {
                gpu.destroy_pipeline_layout(core::mem::replace(layout, VkPipelineLayout::NULL));
            }
            for pipeline in [&mut self.pipeline, &mut self.aurora] {
                gpu.destroy_pipeline(core::mem::replace(pipeline, VkPipeline::NULL));
            }
            gpu.destroy_tables(core::mem::replace(&mut self.tables, Tables::NULL));
        }
    }
}

/// Records a pass in which a program covers so many texels of images that others read later. `to`
/// is the pass, where in it is drawn, and the program. It gets so many bytes from there.
///
/// # Safety
/// `cmd` is recording outside of a pass. All of these are live and made for each other,
/// and the bytes lie inside of the layout's range.
unsafe fn fill(
    d: &DeviceFns,
    cmd: VkCommandBuffer,
    layout: VkPipelineLayout,
    to: (VkRenderPass, VkFramebuffer, VkPipeline),
    [width, height]: [u32; 2],
    push: (*const c_void, usize),
    stats: &mut FrameStats,
) {
    let area = VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent: VkExtent2D { width, height } };
    let pass = VkRenderPassBeginInfo { renderPass: to.0, framebuffer: to.1, renderArea: area, ..VkRenderPassBeginInfo::new() };
    let viewport = VkViewport { x: 0.0, y: 0.0, width: width as f32, height: height as f32, minDepth: 0.0, maxDepth: 1.0 };
    // SAFETY: per the contract above; pointers reference live locals.
    unsafe {
        (d.vkCmdBeginRenderPass)(cmd, &pass, VK_SUBPASS_CONTENTS_INLINE);
        (d.vkCmdSetViewport)(cmd, 0, 1, &viewport);
        (d.vkCmdSetScissor)(cmd, 0, 1, &area);
        (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, to.2);
        (d.vkCmdPushConstants)(cmd, layout, VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT, 0, push.1 as u32, push.0);
        (d.vkCmdDraw)(cmd, 3, 1, 0, 0);
        (d.vkCmdEndRenderPass)(cmd);
    }
    stats.passes += 1;
    stats.pipeline_binds += 1;
    stats.push_constant_bytes += push.1 as u32;
    stats.draw_calls += 1;
    stats.vertices += 3;
    stats.shaded_pixels += u64::from(width) * u64::from(height);
}

/// Where in the list of layouts that one is whose programs read what is in these of the descriptor sets 0 to 2.
fn place(others: [bool; 3]) -> usize {
    others.iter().enumerate().map(|(set, is_read)| usize::from(*is_read) << set).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every other maker's GPU draws what somebody wants. PowerVR's have the image from everywhere, whatever the driver. And
    /// where nothing can be made that the lights could come out of, every pixel works them out, but for those that do so wrongly.
    #[test]
    fn powervr_never_has_northern_lights_that_every_pixel_works_out() {
        let (tables, lights) = (Features::AIR_TABLE.with(Features::AURORA_IMAGE), Features::ALL.with(Features::AURORA));
        let all = tables.with(lights);
        for vendor in [0x13b5, 0x5143, 0x106b, 0x10005, 0x1ae0, 0] {
            assert_eq!([true, false].map(|has| parts_for_driver(all, vendor, has)), [all, lights], "{vendor:#x}");
        }
        assert_eq!(parts_for_driver(all, 0x1010, true), all.with(Features::AURORA_IMAGE_ALWAYS));
        assert_eq!(parts_for_driver(all, 0x1010, false), Features::ALL);
        // (Nobody gets an image who does not want one.)
        assert!(!parts_for_driver(lights, 0x1010, true).contains(Features::AURORA_IMAGE));
    }
}
