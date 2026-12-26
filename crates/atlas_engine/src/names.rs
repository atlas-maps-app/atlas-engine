//! What the engine draws names with (`atlas_names`): letters and names in the GPU's memory, and a
//! program for each kind of pass that a frame can have. All of it exists only while the engine has
//! names ([`Engine::set_names`]), and a program only once a frame has needed it.
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

use super::*;
use atlas_frame::{MAX_NAMES, NAME_WORDS, NAMES_WORDS};
use atlas_gpu::{Bindings, MaskImages};
use atlas_names::shaders_gen::{NAME_TURNED_FRAG, NAME_TURNED_VERT};
use atlas_names::{MAX_LETTERS, Words};
use core::ops::RangeInclusive;

/// The part of a pass that draws what is seen, and how that is turned for the display.
#[derive(Clone, Copy)]
pub(crate) struct LastPart {
    pub pass: VkRenderPass,
    pub subpass: u32,
    /// It has depth.
    pub deep: bool,
    pub turn: Turn,
}

/// Kinds of passes: one without land, one with, and one with lines, too. In all passes of a kind the
/// part that draws what is seen has the same number, so that tells them apart. There are as many again in
/// which something stands.
pub(crate) const KINDS: usize = 3;

/// The ways in which a display can be turned. Names stand upright in what people see, so for each of
/// them there are other programs. All else is drawn for a view that is turned.
pub(crate) const TURNS: usize = if surface::TURNS { 4 } else { 1 };

/// How large the type of a name may be, and at the most how far from the picture's corner its first letter,
/// in pixels: whoever makes a frame by hand can say anything. (With such numbers the programs never come to
/// an infinite one or to what is no number. A GPU need not tell that from others, and could read anywhere.)
const PIXELS: RangeInclusive<f32> = 1.0 / 1024.0..=1_048_576.0;

/// The most vertices that the names of a frame have.
pub(crate) const MAX_VERTICES: u64 = 6 * (MAX_LETTERS as u64 + 1) * MAX_NAMES as u64;

pub(crate) struct NameLayer {
    l: LayerFns,
    /// Which names they are: [`Words::id`].
    id: u64,
    /// The words that names consist of: from here on, and up to there.
    begin: u32,
    end: u32,
    words: HostBuffer,
    bindings: Bindings,
    /// One for each kind of pass, and for each with depth, and that for each way that the display is
    /// turned. Null until a frame needs it.
    programs: [[VkPipeline; 2 * KINDS]; TURNS],
}

/// Which of the programs of a layer draws there.
pub(crate) fn place(to: LastPart) -> (usize, usize) {
    (if surface::TURNS { to.turn as usize } else { 0 }, to.subpass as usize + if to.deep { KINDS } else { 0 })
}

impl NameLayer {
    pub fn new(gpu: &mut Gpu, words: &Words) -> Result<Self, GpuError> {
        let bindings = gpu.create_word_bindings(4 * (NAMES_WORDS + NAME_WORDS) as u32)?;
        let mut layer = Self {
            l: *gpu.loaded_layer_fns().expect("the bindings were made with them"),
            id: words.id(),
            begin: words.begin(),
            end: words.words().len() as u32,
            words: HostBuffer::NULL,
            bindings,
            programs: [[VkPipeline::NULL; 2 * KINDS]; TURNS],
        };
        match gpu.create_word_buffer(words.words()) {
            Ok(buffer) => layer.words = buffer,
            Err(e) => {
                layer.destroy(gpu);
                return Err(e);
            }
        }
        // SAFETY: the layer's own live objects, which nobody knows of yet; the bindings
        // have room for the words alone, and no more is given to them.
        unsafe { gpu.bind(&layer.bindings, &layer.words, &MaskImages::NULL) };
        Ok(layer)
    }

    /// Checks that the names of `frame` are some of those that the engine has.
    pub fn check(&self, frame: &Frame) -> Result<(), GpuError> {
        if frame.names.id != self.id {
            return Err(GpuError::FrameMismatch);
        }
        for name in frame.drawn_names() {
            // What is drawn of it is told by its words, and by the ones before and behind them.
            let known = name.first > self.begin && name.first.checked_add(name.count).is_some_and(|behind| behind < self.end);
            if !known || name.count == 0 || name.count > MAX_LETTERS {
                return Err(GpuError::InvalidArgument("a name of letters that do not exist"));
            }
            let [size, .., across, up, lean] = name.push.map(f32::from_bits);
            if !PIXELS.contains(&size) || across.abs().max(up.abs()) > *PIXELS.end() || lean.abs() > 1.0 {
                return Err(GpuError::InvalidArgument("a name that is not where a picture is"));
            }
        }
        let numbers = frame.drawn_names().iter().flat_map(|name| &name.push).chain(&frame.names.push);
        if numbers.into_iter().any(|word| !f32::from_bits(*word).is_finite()) {
            return Err(GpuError::InvalidArgument("a name whose place or colour is no number"));
        }
        Ok(())
    }

    /// Makes the program for such a pass, unless it is there. Whether it was made.
    ///
    /// # Safety
    /// The pass is a live object of `gpu`, and the last one of its parts has this number, and depth if it says so.
    pub unsafe fn prepare(&mut self, gpu: &mut Gpu, to: LastPart) -> Result<bool, GpuError> {
        let (way, kind) = place(to);
        let program = &mut self.programs[way][kind];
        if !program.is_null() {
            return Ok(false);
        }
        let layout = self.bindings.layout;
        let mut made_of = |vert: &[u32], frag: &[u32]| {
            let desc = ScreenPipelineDesc {
                what: &"what draws names",
                vert,
                frag,
                layout,
                render_pass: to.pass,
                subpass: to.subpass,
                deep: to.deep,
            };
            // SAFETY: the layout is this layer's own, and the pass is as the contract above says. The
            // programs are what `glslc` produced from this repository's shaders for Vulkan 1.1, and the
            // device is no older. They have an entry point `main`, use of the layout the push constants
            // and the buffer at binding 0, both stages, and write one colour. Cut for a display that is
            // turned in any way they are valid (`xtask shaders` asks `spirv-val`).
            unsafe { gpu.create_over_pipeline(&desc) }
        };
        *program = if surface::TURNS && to.turn != Turn::None {
            let (vert, frag) = (packed::whole(&packed::NAME_TURNED_VERT)?, packed::whole(&packed::NAME_TURNED_FRAG)?);
            let (mut room, mut other_room) = ([0; NAME_TURNED_VERT.len()], [0; NAME_TURNED_FRAG.len()]);
            let quarters = [to.turn as u32];
            let vert = atlas_spirv::cut(&vert, &quarters, &mut room).map_err(GpuError::InvalidArgument)?;
            let frag = atlas_spirv::cut(&frag, &quarters, &mut other_room).map_err(GpuError::InvalidArgument)?;
            made_of(vert, frag)?
        } else {
            made_of(&packed::whole(&packed::NAME_VERT)?, &packed::whole(&packed::NAME_FRAG)?)?
        };
        Ok(true)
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

    /// Records the names of `frame`, of which there are some.
    ///
    /// # Safety
    /// `cmd` is recording in such a part of a pass that [`prepare`](Self::prepare) was called for,
    /// with viewport and scissor set; [`check`](Self::check) accepted `frame`; `d` are the commands of
    /// the device that all of this belongs to.
    pub unsafe fn record(&self, d: &DeviceFns, cmd: VkCommandBuffer, to: LastPart, frame: &Frame, stats: &mut FrameStats) {
        let (layout, (way, kind)) = (self.bindings.layout, place(to));
        let mut push = |from: usize, words: &[u32]| {
            let (from, bytes) = (4 * from as u32, size_of_val(words) as u32);
            stats.push_constant_bytes += bytes;
            // SAFETY: per the contract above; the words are live, and they end where the layout's
            // range does.
            unsafe {
                let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
                (d.vkCmdPushConstants)(cmd, layout, stages, from, bytes, words.as_ptr().cast());
            }
        };
        // SAFETY: per the contract above; the pointers reference live objects; the words of a name,
        // and those before and behind it, are inside the buffer.
        unsafe {
            (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, self.programs[way][kind]);
            (self.l.vkCmdBindDescriptorSets)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, layout, 0, 1, &self.bindings.set, 0, null());
            push(0, &frame.names.push);
            for name in frame.drawn_names() {
                push(NAMES_WORDS, &name.push);
                // Two triangles for every piece, that is one more than there are letters.
                let vertices = 6 * (name.count + 1);
                (d.vkCmdDraw)(cmd, vertices, 1, 6 * name.first, 0);
                stats.vertices += vertices;
                stats.draw_calls += 1;
            }
        }
        stats.pipeline_binds += 1;
    }
}
