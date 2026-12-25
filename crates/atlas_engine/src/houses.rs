//! What the engine draws buildings with (`atlas_houses`): their meshes, in the GPU's memory. The programs are in the
//! engine's cache, as the globe's are. All of it exists only while the engine has houses
//! ([`Engine::set_houses`]), and a program only once a frame has needed it.
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

use super::*;
use atlas_frame::{HOUSE_WORDS, HOUSES_WORDS, MAX_HOUSES};
use atlas_gpu::{Bindings, MaskImages};
use atlas_houses::{MAX_NUMBERS, Meshes, Piece};
use core::fmt;

/// The most vertices that the houses of a frame have.
pub(crate) const MAX_VERTICES: u64 = (MAX_HOUSES * MAX_NUMBERS) as u64;

/// One program for flat faces, one for curved ones. The second one is null if no house has any.
pub(crate) type Programs = [VkPipeline; 2];

pub(crate) struct HouseLayer {
    l: LayerFns,
    /// Which houses they are: [`Meshes::id`].
    id: u64,
    pieces: Vec<Piece>,
    /// Whether some of them have curved faces.
    has_curved: bool,
    meshes: HostBuffer,
    /// Where in there the numbers of corners begin, in bytes.
    numbers: u64,
    pub bindings: Bindings,
}

/// What a program in the engine's cache is, for whoever reads the log of a phone.
pub(crate) struct InWords<'a> {
    pub key: &'a PipelineKey,
    pub deep: bool,
}

impl fmt::Display for InWords<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.key.shader == atlas_houses::SHADER_ID {
            let is_curved = atlas_houses::curved(*self.key) == *self.key;
            return f.write_str(if is_curved { "what draws curved roofs" } else { "what draws buildings" });
        }
        fmt::Display::fmt(&atlas_globe::InWords(self.key), f)?;
        if self.deep { f.write_str(", behind buildings") } else { Ok(()) }
    }
}

impl HouseLayer {
    pub fn new(gpu: &mut Gpu, meshes: &Meshes) -> Result<Self, GpuError> {
        const { assert!(4 * (HOUSES_WORDS + HOUSE_WORDS) == MAX_PUSH_BYTES) };
        let bindings = gpu.create_word_bindings(MAX_PUSH_BYTES as u32)?;
        let mut layer = Self {
            l: *gpu.loaded_layer_fns().expect("the bindings were made with them"),
            id: meshes.id(),
            pieces: meshes.pieces().to_vec(),
            has_curved: meshes.pieces().iter().any(|piece| piece.curved > 0),
            meshes: HostBuffer::NULL,
            numbers: 8 * u64::from(meshes.corners()),
            bindings,
        };
        match gpu.create_mesh_buffer(meshes.words()) {
            Ok(buffer) => layer.meshes = buffer,
            Err(e) => {
                layer.destroy(gpu);
                return Err(e);
            }
        }
        // SAFETY: the layer's own live objects, which nobody knows of yet; the bindings
        // have room for the words alone, and no more is given to them.
        unsafe { gpu.bind(&layer.bindings, &layer.meshes, &MaskImages::NULL) };
        Ok(layer)
    }

    /// Checks that the houses of `frame` are some of those that the engine has.
    pub fn check(&self, frame: &Frame) -> Result<(), GpuError> {
        if frame.houses.id != self.id {
            return Err(GpuError::FrameMismatch);
        }
        if !frame.deep {
            return Err(GpuError::InvalidArgument("houses in a frame in which nothing stands"));
        }
        for house in frame.drawn_houses() {
            let piece = self.pieces.get(house.piece as usize).ok_or(GpuError::InvalidArgument("houses that do not exist"))?;
            if house.curved != (piece.curved > 0) {
                return Err(GpuError::InvalidArgument("houses and the frame disagree about whether a roof is curved"));
            }
        }
        atlas_houses::check(&frame.houses, frame.drawn_houses()).map_err(GpuError::InvalidArgument)
    }

    /// The programs that the houses of `frame` are drawn with. If any house there is has a curved roof there is one for
    /// those, whether this frame shows one or not: so it is there before the first one comes in sight.
    pub fn keys(&self, frame: &Frame) -> [Option<PipelineKey>; 2] {
        let flat = frame.houses.key;
        [Some(flat), self.has_curved.then_some(atlas_houses::curved(flat))]
    }

    /// Destroys all of it. No frame in flight uses any of it, and no pipeline is left that was made for it.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        // SAFETY: the layer's own objects (or null), replaced by null; nothing uses them, per the
        // contract above. The set in the bindings, which leads to the buffer, goes first.
        unsafe {
            gpu.destroy_bindings(core::mem::replace(&mut self.bindings, Bindings::NULL));
            gpu.destroy_host_buffer(core::mem::replace(&mut self.meshes, HostBuffer::NULL));
        }
    }

    /// Records the houses of `frame`, of which there are some.
    ///
    /// # Safety
    /// `cmd` is recording in the part of a pass that `programs` were made for, those of [`keys`](Self::keys), with
    /// viewport and scissor set; [`check`](Self::check) accepted `frame`; `d` are the commands of the device that
    /// all of this belongs to.
    pub unsafe fn record(&self, d: &DeviceFns, cmd: VkCommandBuffer, programs: &Programs, frame: &Frame, stats: &mut FrameStats) {
        let layout = self.bindings.layout;
        let push = |from: usize, words: &[u32], stats: &mut FrameStats| {
            let (from, bytes) = (4 * from as u32, size_of_val(words) as u32);
            stats.push_constant_bytes += bytes;
            // SAFETY: per the contract above; the words are live, and they end where the layout's
            // range does.
            unsafe {
                let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
                (d.vkCmdPushConstants)(cmd, layout, stages, from, bytes, words.as_ptr().cast());
            }
        };
        // SAFETY: per the contract above; the pointers reference live objects; the numbers of a piece are inside
        // the buffer, and so are the corners that they lead to (`Meshes` promises both).
        unsafe {
            (self.l.vkCmdBindDescriptorSets)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, layout, 0, 1, &self.bindings.set, 0, null());
            (self.l.vkCmdBindIndexBuffer)(cmd, self.meshes.buffer, self.numbers, VK_INDEX_TYPE_UINT16);
            push(0, &frame.houses.push, stats);
            // All flat faces first, and then what is curved, so that programs change once.
            for (curved, &program) in [false, true].into_iter().zip(programs) {
                let mut is_bound = false;
                for house in frame.drawn_houses().iter().filter(|house| house.curved || !curved) {
                    if !core::mem::replace(&mut is_bound, true) {
                        (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, program);
                        stats.pipeline_binds += 1;
                    }
                    push(HOUSES_WORDS, &house.push, stats);
                    let Piece { corner, first, flat, curved: round, .. } = self.pieces[house.piece as usize];
                    let (first, numbers) = if curved { (first + flat, round) } else { (first, flat) };
                    (self.l.vkCmdDrawIndexed)(cmd, numbers, 1, first, corner as i32, 0);
                    stats.vertices += numbers;
                    stats.draw_calls += 1;
                }
            }
        }
    }
}
