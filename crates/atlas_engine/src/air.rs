//! What the engine has of the air: the table that the globe's program reads it from (`atlas_globe::air`), another one for the
//! light of the Moon, and the program that fills them. There is one of each, however many frames are in flight: each frame
//! finds them as the one before left them, or fills them again when that is done with them. They exist from the first frame on
//! that reads them, and as long as the engine: that of the Moon from the first moonlit one.
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

use super::*;
use atlas_frame::AIR_WORDS;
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

impl AirLayer {
    /// `layout` is live, and has room for the numbers in push constants.
    pub fn new(gpu: &mut Gpu, layout: VkPipelineLayout) -> Result<Self, GpuError> {
        let [width, height] = atlas_globe::air::SIZE;
        let mut layer = Self {
            tables: gpu.create_tables(width, height)?,
            l: *gpu.loaded_layer_fns().expect("the table was made with them"),
            pipeline: VkPipeline::NULL,
            filled: [None; 2],
            layouts: [VkPipelineLayout::NULL; 8],
        };
        match layer.make(gpu, layout) {
            Ok(()) => Ok(layer),
            Err(e) => {
                layer.destroy(gpu);
                Err(e)
            }
        }
    }

    fn make(&mut self, gpu: &mut Gpu, layout: VkPipelineLayout) -> Result<(), GpuError> {
        let (vert, frag) = (packed::whole(&packed::AIR_TABLE_VERT)?, packed::whole(&packed::AIR_TABLE_FRAG)?);
        let what = &"what fills the table of the air";
        let desc = ScreenPipelineDesc { what, vert: &vert, frag: &frag, layout, render_pass: self.tables.pass, subpass: 0, deep: false };
        // SAFETY: the tables' own live pass, and a live layout. The programs are what `glslc` produced from
        // this repository's shaders for Vulkan 1.1. They use only the push constants, and write to each of the
        // table's images.
        self.pipeline = unsafe { gpu.create_table_pipeline(&desc)? };
        Ok(())
    }

    /// Makes sure that there is a table for the light of the Moon.
    pub fn add_moon(&mut self, gpu: &mut Gpu) -> Result<(), GpuError> {
        // SAFETY: the layer's own live tables, of this `Gpu`.
        unsafe { gpu.add_table(&mut self.tables) }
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
    /// `cmd` is recording outside of a pass, and `layout` is what [`new`](Self::new) was given. If there are numbers for the
    /// second table, there is one ([`add_moon`](Self::add_moon)).
    pub unsafe fn record(&self, d: &DeviceFns, cmd: VkCommandBuffer, layout: VkPipelineLayout, numbers: &Numbers, stats: &mut FrameStats) {
        for ((table, filled), numbers) in self.tables.framebuffers.iter().zip(&self.filled).zip(numbers) {
            if let Some(numbers) = numbers.as_ref().filter(|numbers| *filled != Some(numbers.map(f32::to_bits))) {
                // SAFETY: per the contract above.
                unsafe { self.record_one(d, cmd, layout, *table, numbers, stats) };
            }
        }
    }

    /// # Safety
    /// As for [`record`](Self::record), and `table` is what one of the layer's is filled in, and live.
    unsafe fn record_one(
        &self,
        d: &DeviceFns,
        cmd: VkCommandBuffer,
        layout: VkPipelineLayout,
        table: VkFramebuffer,
        numbers: &[f32; AIR_WORDS],
        stats: &mut FrameStats,
    ) {
        let [width, height] = atlas_globe::air::SIZE;
        let area = VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent: VkExtent2D { width, height } };
        let pass =
            VkRenderPassBeginInfo { renderPass: self.tables.pass, framebuffer: table, renderArea: area, ..VkRenderPassBeginInfo::new() };
        let viewport = VkViewport { x: 0.0, y: 0.0, width: width as f32, height: height as f32, minDepth: 0.0, maxDepth: 1.0 };
        let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
        // SAFETY: per the contract above; the layer's own live objects, made for each other; pointers reference live
        // locals. The numbers lie inside of the layout's range.
        unsafe {
            (d.vkCmdBeginRenderPass)(cmd, &pass, VK_SUBPASS_CONTENTS_INLINE);
            (d.vkCmdSetViewport)(cmd, 0, 1, &viewport);
            (d.vkCmdSetScissor)(cmd, 0, 1, &area);
            (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, self.pipeline);
            (d.vkCmdPushConstants)(cmd, layout, stages, 0, size_of_val(numbers) as u32, numbers.as_ptr().cast());
            (d.vkCmdDraw)(cmd, 3, 1, 0, 0);
            (d.vkCmdEndRenderPass)(cmd);
        }
        stats.passes += 1;
        stats.pipeline_binds += 1;
        stats.push_constant_bytes += size_of_val(numbers) as u32;
        stats.draw_calls += 1;
        stats.vertices += 3;
        stats.shaded_pixels += u64::from(width) * u64::from(height);
    }

    /// A frame for which [`record`](Self::record) was called with these numbers was submitted.
    pub fn is_filled(&mut self, numbers: &Numbers) {
        for (filled, numbers) in self.filled.iter_mut().zip(numbers) {
            *filled = numbers.map(|numbers| numbers.map(f32::to_bits)).or(*filled);
        }
    }

    /// Lets the programs that are drawn from now on find the tables of a frame with these numbers. Without moonlight they find
    /// that of the sun in the place of the Moon's, and do not look at it.
    ///
    /// # Safety
    /// `cmd` is recording, and [`record`](Self::record) was called for it with these numbers. `layout` is the one that the
    /// programs were made for.
    pub unsafe fn bind(&self, cmd: VkCommandBuffer, layout: VkPipelineLayout, numbers: &Numbers) {
        let set = self.tables.sets[usize::from(numbers[1].is_some())];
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
            gpu.destroy_pipeline(core::mem::replace(&mut self.pipeline, VkPipeline::NULL));
            gpu.destroy_tables(core::mem::replace(&mut self.tables, Tables::NULL));
        }
    }
}

/// Where in the list of layouts that one is whose programs read what is in these of the descriptor sets 0 to 2.
fn place(others: [bool; 3]) -> usize {
    others.iter().enumerate().map(|(set, is_read)| usize::from(*is_read) << set).sum()
}
