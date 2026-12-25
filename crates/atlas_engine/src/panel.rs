//! What the engine draws a panel with ([`atlas_frame::panel`]): its letters and the characters of the frames in flight in the
//! GPU's memory, and a program for each kind of pass that a frame can have. All of it exists only while the engine has a
//! panel ([`Engine::set_panel`]), and a program only once a frame has needed it. The program for everybody has none of
//! this file: it is there with the feature `panel` alone (docs/parts/panel.md).
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

mod font;
pub mod shaders_gen;

use super::*;
use crate::names::{KINDS, TURNS, place};
use atlas_frame::panel::{CELL, COLORS, Color, MAX_CELLS, PANEL_WORDS, Panel};
use atlas_gpu::{Bindings, MaskImages};
// (Called by its name: where tests bring the standard library along the methods would be those.)
use atlas_sys::Float;

pub use font::FONT;

/// What a frame has of its own in the words: its colours, and behind them its characters.
const OF_A_FRAME: usize = COLORS + MAX_CELLS;

/// What they look like, as sRGB stores it: `0xrrggbb`, by [`Color`].
pub const SRGB: [u32; COLORS] = {
    let mut all = [0; COLORS];
    all[Color::Ground as usize] = 0x0b1118;
    all[Color::Button as usize] = 0x22303f;
    all[Color::ButtonOn as usize] = 0x1c5c8c;
    all[Color::Pressed as usize] = 0x3f87c2;
    all[Color::Danger as usize] = 0x7c2a24;
    all[Color::Ink as usize] = 0xf2f6fa;
    all[Color::Dim as usize] = 0x9db0c3;
    all[Color::Good as usize] = 0x74d391;
    all[Color::Late as usize] = 0xffb84d;
    all[Color::Bad as usize] = 0xff8272;
    all[Color::Line as usize] = 0x3b4d61;
    all[Color::Title as usize] = 0x86c8ff;
    all
};

/// One of them as an output stores it, ten bits a channel. White is as bright as the brightest paper: 1 where light is linear, and 203
/// candela per square metre where that can be said (docs/parts/output.md).
pub fn stored(srgb: u32, output: OutputMode) -> u32 {
    let said = [16, 8, 0].map(|shift| f64::from(srgb >> shift & 0xff) / 255.0);
    let channels = match output {
        OutputMode::SdrSrgb | OutputMode::SdrSrgb10 => said,
        OutputMode::LinearHdr => said.map(linear),
        OutputMode::Hdr10Pq => {
            let [r, g, b] = said.map(linear);
            // To the primaries of BT.2020 (ITU-R BT.2087), and through the curve of SMPTE ST 2084.
            [[0.6274, 0.3293, 0.0433], [0.0691, 0.9195, 0.0114], [0.0164, 0.0880, 0.8956]].map(|[x, y, z]| pq(x * r + y * g + z * b))
        }
    };
    channels.iter().rev().fold(0, |word, channel| word << 10 | (channel * 1023.0 + 0.5) as u32)
}

fn linear(srgb: f64) -> f64 {
    if srgb <= 0.04045 { srgb / 12.92 } else { Float::powf((srgb + 0.055) / 1.055, 2.4) }
}

fn pq(light: f64) -> f64 {
    let y = Float::powf(light.max(0.0) * 203.0 / 10_000.0, 2610.0 / 16_384.0);
    Float::powf((3424.0 / 4096.0 + 2413.0 / 128.0 * y) / (1.0 + 2392.0 / 128.0 * y), 2523.0 / 32.0)
}

pub(crate) struct PanelLayer {
    l: LayerFns,
    /// The letters, and what is each frame's own, for so many frames as may be in flight.
    words: HostBuffer,
    bindings: Bindings,
    /// As those of names.
    programs: [[VkPipeline; 2 * KINDS]; TURNS],
    /// Where what the frame has that is recorded now begins.
    first: usize,
}

impl PanelLayer {
    pub fn new(gpu: &mut Gpu) -> Result<Self, GpuError> {
        let bindings = gpu.create_word_bindings(4 * PANEL_WORDS as u32)?;
        let mut layer = Self {
            l: *gpu.loaded_layer_fns().expect("the bindings were made with them"),
            words: HostBuffer::NULL,
            bindings,
            programs: [[VkPipeline::NULL; 2 * KINDS]; TURNS],
            first: 0,
        };
        let made = gpu.create_word_room(FONT.len() + FRAMES_IN_FLIGHT * OF_A_FRAME).and_then(|buffer| {
            layer.words = buffer;
            // SAFETY: it was just made, and no command buffer knows of it.
            unsafe { gpu.write_words(&layer.words, 0, &FONT) }
        });
        if let Err(e) = made {
            layer.destroy(gpu);
            return Err(e);
        }
        // SAFETY: the layer's own live objects, which nobody knows of yet; the bindings
        // have room for the words alone, and no more is given to them.
        unsafe { gpu.bind(&layer.bindings, &layer.words, &MaskImages::NULL) };
        Ok(layer)
    }

    /// Makes the program for such a pass, unless it is there. Whether it was made.
    ///
    /// # Safety
    /// The pass is a live object of `gpu`, and the last one of its parts has this number, and depth if it says so.
    pub unsafe fn prepare(&mut self, gpu: &mut Gpu, to: LastPart) -> Result<bool, GpuError> {
        let (way, kind) = place(to);
        if !self.programs[way][kind].is_null() {
            return Ok(false);
        }
        let quarters = [if surface::TURNS { to.turn as u32 } else { 0 }];
        let (vert, frag) = (packed::whole(&packed::PANEL_VERT)?, packed::whole(&packed::PANEL_FRAG)?);
        let (mut room, mut other_room) = ([0; shaders_gen::PANEL_VERT.len()], [0; shaders_gen::PANEL_FRAG.len()]);
        let desc = ScreenPipelineDesc {
            what: &"what draws the panel",
            vert: atlas_spirv::cut(&vert, &quarters, &mut room).map_err(GpuError::InvalidArgument)?,
            frag: atlas_spirv::cut(&frag, &quarters, &mut other_room).map_err(GpuError::InvalidArgument)?,
            layout: self.bindings.layout,
            render_pass: to.pass,
            subpass: to.subpass,
            deep: to.deep,
        };
        // SAFETY: the layout is this layer's own, and the pass is as the contract above says. The programs are what `glslc`
        // produced from this repository's shaders for Vulkan 1.1, and the device is no older. They have an entry point
        // `main`, use of the layout the push constants and the buffer at binding 0, both stages, and write one colour. Cut
        // for a display that is turned in any way they are valid (`xtask shaders` asks `spirv-val`).
        self.programs[way][kind] = unsafe { gpu.create_over_pipeline(&desc)? };
        Ok(true)
    }

    /// Copies what the panel of a frame says to where that frame looks for it.
    ///
    /// # Safety
    /// The frame that used this slot last has been waited for, and `panel` was [checked](Panel::check).
    pub unsafe fn fill(
        &mut self,
        gpu: &mut Gpu,
        slot: usize,
        panel: &Panel,
        output: OutputMode,
        stats: &mut FrameStats,
    ) -> Result<(), GpuError> {
        self.first = FONT.len() + slot % FRAMES_IN_FLIGHT * OF_A_FRAME;
        let (colors, cells) = (SRGB.map(|color| stored(color, output)), panel.drawn());
        // SAFETY: the layer's own live buffer. What is each slot's own is read by the frames in that slot alone, and none
        // of those is in flight, per the contract above.
        unsafe {
            gpu.write_words(&self.words, self.first, &colors)?;
            gpu.write_words(&self.words, self.first + COLORS, cells)?;
        }
        stats.upload_bytes += 4 * (COLORS + cells.len()) as u64;
        Ok(())
    }

    /// Destroys the programs for all passes whose last part has this number, or a higher one: before
    /// the passes are. No frame in flight uses them.
    pub fn forget(&mut self, gpu: &mut Gpu, from: usize) {
        self.forget_kinds(gpu, |kind| kind % KINDS >= from);
    }

    /// The same for those of all passes with depth.
    pub fn flatten(&mut self, gpu: &mut Gpu) {
        self.forget_kinds(gpu, |kind| kind >= KINDS);
    }

    fn forget_kinds(&mut self, gpu: &mut Gpu, these: impl Fn(usize) -> bool) {
        for programs in &mut self.programs {
            for (_, program) in programs.iter_mut().enumerate().filter(|(kind, _)| these(*kind)) {
                // SAFETY: the layer's own program (or null), replaced by null; nothing uses it, per the
                // contract above.
                unsafe { gpu.destroy_pipeline(core::mem::replace(program, VkPipeline::NULL)) };
            }
        }
    }

    /// Destroys all of it. No frame in flight uses any of it.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        self.forget(gpu, 0);
        // SAFETY: the layer's own objects (or null), replaced by null; nothing uses them, per the
        // contract above. The set in the bindings, which leads to the buffer, goes first.
        unsafe {
            gpu.destroy_bindings(core::mem::replace(&mut self.bindings, Bindings::NULL));
            gpu.destroy_host_buffer(core::mem::replace(&mut self.words, HostBuffer::NULL));
        }
    }

    /// Records the panel, which has some characters, for a picture of this size as people see it.
    ///
    /// # Safety
    /// `cmd` is recording in such a part of a pass that [`prepare`](Self::prepare) was called for, with viewport and scissor
    /// set; [`fill`](Self::fill) was called for this frame; `d` are the commands of the device that all of this belongs to.
    pub unsafe fn record(
        &self,
        d: &DeviceFns,
        cmd: VkCommandBuffer,
        to: LastPart,
        size: (u32, u32),
        panel: &Panel,
        stats: &mut FrameStats,
    ) {
        let (layout, (way, kind)) = (self.bindings.layout, place(to));
        let [x, y] = [size.0, size.1].map(|side| (2.0 / side as f32).to_bits());
        let push: [u32; PANEL_WORDS] = [x, y, panel.at[0], panel.at[1], panel.columns, panel.rows, panel.scale, self.first as u32];
        // SAFETY: per the contract above; the pointers reference live objects, and the words end where the layout's range does.
        unsafe {
            let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
            (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, self.programs[way][kind]);
            (self.l.vkCmdBindDescriptorSets)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, layout, 0, 1, &self.bindings.set, 0, null());
            (d.vkCmdPushConstants)(cmd, layout, stages, 0, size_of_val(&push) as u32, push.as_ptr().cast());
            // The numbers of the vertices say where what they read begins, a word for every three, as those of all others do
            // (`atlas_vk::trace::order` goes by that). Six of them are a rectangle wherever they begin, at an even word.
            (d.vkCmdDraw)(cmd, 6, 1, 3 * self.first as u32, 0);
        }
        stats.push_constant_bytes += size_of_val(&push) as u32;
        stats.pipeline_binds += 1;
        stats.draw_calls += 1;
        stats.vertices += 6;
    }
}

const _: () = assert!(CELL[0] == 8 && CELL[1] == 16 && COLORS == 16, "the program for its pixels counts on this");
const _: () = assert!(FONT.len() % 2 == 0 && OF_A_FRAME % 2 == 0, "and that for its corners on that");

impl Engine {
    /// Lets frames have a panel ([`Frame::panel`]), or takes away all that this needs. Without (as an engine starts) nothing
    /// of it exists: no buffer, no program.
    ///
    /// To take it away the frames in flight are waited for. If they cannot be waited for ([`GpuError::Timeout`], or worse) it stays.
    pub fn set_panel(&mut self, on: bool) -> Result<(), GpuError> {
        if self.failed {
            return Err(GpuError::Failed);
        }
        if on == self.panel.is_some() {
            return Ok(());
        }
        if on {
            self.panel = Some(PanelLayer::new(&mut self.gpu)?);
            return Ok(());
        }
        self.start_clock();
        self.wait_for_all(&mut 0)?;
        self.drop_panel();
        Ok(())
    }

    /// Destroys the panel. No frame in flight uses any of it.
    pub(crate) fn drop_panel(&mut self) {
        if let Some(mut panel) = self.panel.take() {
            panel.destroy(&mut self.gpu);
        }
    }

    /// Checks the panel of a frame, if it has one, and makes its program for this pass. Returns how many were made.
    pub(crate) fn prepare_panel(&mut self, frame: &Frame, to: LastPart) -> Result<u32, GpuError> {
        if frame.panel.drawn().is_empty() {
            return Ok(0);
        }
        frame.panel.check().map_err(GpuError::InvalidArgument)?;
        let panel = self.panel.as_mut().ok_or(GpuError::FrameMismatch)?;
        // SAFETY: the engine's own live pass, or one of the land's.
        unsafe { panel.prepare(&mut self.gpu, to) }.map(u32::from)
    }

    /// Copies its characters to where the frame in this slot looks for them. The slot was waited for, and the frame accepted.
    pub(crate) fn fill_panel(&mut self, frame: &Frame, slot: usize, stats: &mut FrameStats) -> Result<(), GpuError> {
        match self.panel.as_mut().filter(|_| !frame.panel.drawn().is_empty()) {
            // SAFETY: as said above.
            Some(panel) => unsafe { panel.fill(&mut self.gpu, slot, &frame.panel, self.output, stats) },
            None => Ok(()),
        }
    }
}
