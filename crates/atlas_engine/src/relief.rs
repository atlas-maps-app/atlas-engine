//! What the engine has for light and shadow on the ground (`atlas_relief`): an image on the faces of
//! a cube, which the globe's program reads, and until that is full a buffer through which it is
//! filled, some tiles with each frame. All of it exists only while the engine has relief
//! ([`Engine::set_relief`]).
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

use super::*;
use alloc::vec::Vec;
use atlas_geo::cube::Tile;
use atlas_gpu::{Bindings, Cube, Square};
use atlas_relief::{SMALLER, Slopes, TILE, side, squares, tile, tiles};

/// How much an engine is to have of light and shadow on the ground, and how fast it gets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReliefSize {
    /// So many levels of the ground go into the image, the coarsest first: 1 to [`MAX_RELIEF_LEVELS`].
    /// Four of them take 16.8 MB, and one more or less four times as much or as little.
    pub levels: u8,
    /// So many tiles a frame may bring along. Each is 32 KB, and the first six have 11 KB more.
    pub at_once: u32,
}

/// With so many the faces of the image are 4096 texels wide, which every device has to allow.
pub const MAX_RELIEF_LEVELS: u8 = 6;

/// So many frames of a surface may have tiles in the buffer at the same time: those in flight, and
/// the one that comes next. (Offscreen a frame is over before the next one begins.)
const PLACES: usize = FRAMES_IN_FLIGHT + 1;

pub(crate) struct ReliefLayer {
    l: LayerFns,
    size: ReliefSize,
    cube: Cube,
    /// How the globe's program finds the image, which is in descriptor set 2. In set 0 is the land, and
    /// in set 1 are the stars. The first of these is for programs that read neither, the second for
    /// those that read the land, the third for stars, and the last for both. Null while there is not all
    /// that it takes.
    layouts: [VkPipelineLayout; 4],
    /// `places` times `place` bytes. Null once the image is full.
    buffer: HostBuffer,
    places: usize,
    place: usize,
    /// The slot of the frame in flight that copies out of each place, if one does.
    readers: [Option<usize>; PLACES],
    /// The place for the next frame, how many of its bytes are taken, and what is in them.
    next: usize,
    filled: usize,
    squares: Vec<Square>,
    waiting: u32,
    /// How many tiles are in the image, or in frames that were handed over.
    there: u32,
}

impl ReliefLayer {
    /// The image and the buffer, with nothing in them. No program finds them yet ([`join`](Self::join)).
    pub fn new(gpu: &mut Gpu, size: ReliefSize, places: usize) -> Result<Self, GpuError> {
        if !(1..=MAX_RELIEF_LEVELS).contains(&size.levels) || size.at_once == 0 {
            return Err(GpuError::InvalidArgument("relief without a level, with too many of them, or without tiles"));
        }
        let size = ReliefSize { at_once: size.at_once.min(tiles(size.levels)), ..size };
        // Only the whole faces come with smaller copies, of which there are seven each.
        let faces = size.at_once.min(tiles(1)) as usize;
        let cube = gpu.create_cube(side(size.levels), VK_FORMAT_R8G8_SNORM, size.levels.into())?;
        let mut layer = Self {
            l: *gpu.loaded_layer_fns().expect("the cube was made with them"),
            size,
            cube,
            layouts: [VkPipelineLayout::NULL; 4],
            buffer: HostBuffer::NULL,
            // (The first frame may bring all tiles along.)
            places: places.min(tiles(size.levels).div_ceil(size.at_once) as usize),
            place: size.at_once as usize * TILE + faces * SMALLER,
            readers: [None; PLACES],
            next: 0,
            filled: 0,
            squares: Vec::with_capacity(size.at_once as usize + 7 * faces),
            waiting: 0,
            there: 0,
        };
        match gpu.create_host_buffer((layer.places * layer.place) as u64, VK_BUFFER_USAGE_TRANSFER_SRC_BIT) {
            Ok(buffer) => Ok(Self { buffer, ..layer }),
            Err(e) => {
                layer.destroy(gpu);
                Err(e)
            }
        }
    }

    /// Makes what the globe's program finds the image with, by itself and together with what else there is:
    /// `others` are the land and the stars, and live. What was made before stays, so this is for when
    /// one of them has come.
    pub fn join(&mut self, gpu: &mut Gpu, others: [Option<&Bindings>; 2]) -> Result<(), GpuError> {
        for (n, layout) in self.layouts.iter_mut().enumerate().filter(|(_, layout)| layout.is_null()) {
            let with = [0, 1].map(|set| others[set].filter(|_| takes(n, set)));
            if (0..2).all(|set| with[set].is_some() || !takes(n, set)) {
                // SAFETY: the layer's own live cube, and live bindings, made with as many push constants.
                *layout = unsafe { gpu.create_cube_layout(MAX_PUSH_BYTES as u32, &self.cube, with)? };
            }
        }
        Ok(())
    }

    /// Destroys what of that takes the land (set 0) or the stars (1), before these go. No frame in
    /// flight uses it, and no pipeline is left that was made for it.
    pub fn part(&mut self, gpu: &mut Gpu, set: usize) {
        for (_, layout) in self.layouts.iter_mut().enumerate().filter(|(n, _)| takes(*n, set)) {
            // SAFETY: the layer's own object (or null), replaced by null; nothing uses it, per the
            // contract above.
            unsafe { gpu.destroy_pipeline_layout(core::mem::replace(layout, VkPipelineLayout::NULL)) };
        }
    }

    /// Destroys all of it. No frame in flight uses any of it, and no pipeline is left that was made
    /// for it.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        // SAFETY: the layer's own objects (or null), replaced by null; nothing uses them, per the
        // contract above.
        unsafe {
            for layout in &mut self.layouts {
                gpu.destroy_pipeline_layout(core::mem::replace(layout, VkPipelineLayout::NULL));
            }
            gpu.destroy_host_buffer(core::mem::replace(&mut self.buffer, HostBuffer::NULL));
            gpu.destroy_cube(core::mem::replace(&mut self.cube, Cube::NULL));
        }
    }

    /// The image, for programs that read something else as well.
    pub fn cube(&self) -> &Cube {
        &self.cube
    }

    /// How many levels a frame that comes now can read: all of whose tiles are there, or go with it.
    fn levels(&self) -> u8 {
        let there = self.there + self.waiting;
        (1..=self.size.levels).rev().find(|levels| tiles(*levels) <= there).unwrap_or(0)
    }

    /// How many cells the image has along a face, for a frame that comes now ([`Frame::relief`]). 0
    /// as long as there is no level that it could read.
    pub fn cells(&self) -> u32 {
        if self.levels() == 0 { 0 } else { side(self.size.levels) }
    }

    /// The tile that comes next. `None`: all of them are there, or so many wait as go with a frame,
    /// or the frames in flight have not made room yet.
    pub fn wants(&self) -> Option<Tile> {
        let number = self.there + self.waiting;
        let room = self.waiting < self.size.at_once && self.readers[self.next].is_none();
        (number < tiles(self.size.levels) && room).then(|| tile(number))
    }

    /// Takes the slopes of that tile, for the next frame.
    pub fn take(&mut self, slopes: &Slopes) -> Result<(), GpuError> {
        if self.wants() != Some(slopes.tile()) {
            return Err(GpuError::InvalidArgument("slopes of a tile that is not wanted now"));
        }
        let (bytes, face) = (slopes.bytes(), slopes.tile().face.into());
        let from = self.next * self.place + self.filled;
        assert!(self.filled + bytes.len() <= self.place, "a place has room for as many tiles as go with a frame");
        // SAFETY: the bytes are within the place, and that is within the buffer. This is mapped and
        // live: it goes only once all tiles are there. No frame in flight copies out of the place
        // (see `wants`), and `slopes` have memory of their own.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), self.buffer.mapped.add(from), bytes.len()) };
        self.squares.extend(squares(slopes.tile(), self.size.levels).map(|square| {
            let atlas_relief::Square { offset, mip, x, y, side } = square;
            Square { offset: (from + offset) as u64, mip, face, x, y, side }
        }));
        self.filled += bytes.len();
        self.waiting += 1;
        Ok(())
    }

    /// Records the copies of the tiles that wait into the image.
    ///
    /// # Safety
    /// `cmd` is recording, outside of a pass. Its commands are the next that are handed over, and
    /// then [`sent`](Self::sent) is told. `gpu` is the one that made this layer.
    pub unsafe fn record(&self, gpu: &Gpu, cmd: VkCommandBuffer, stats: &mut FrameStats) {
        if self.waiting == 0 {
            return;
        }
        let first_and_last = [self.there == 0, self.there + self.waiting == tiles(self.size.levels)];
        // SAFETY: per the contract above; cube and buffer are live, and `take` has written the texels.
        // Frames before this one read levels that were complete before it, and these tiles are of
        // others.
        let recorded = unsafe { gpu.record_squares(cmd, &self.cube, &self.buffer, &self.squares, first_and_last) };
        assert!(recorded.is_ok(), "the squares lie where `take` has put them, in an image of this many levels");
        stats.upload_bytes += self.filled as u64;
    }

    /// The commands with these copies were handed over, and belong to the frame in this slot.
    pub fn sent(&mut self, slot: usize) {
        if self.waiting > 0 {
            self.readers[self.next] = Some(slot);
            self.next = (self.next + 1) % self.places;
            self.there += self.waiting;
            (self.waiting, self.filled) = (0, 0);
            self.squares.clear();
        }
    }

    /// The frame in this slot is over. After the last one with tiles the buffer goes.
    pub fn over(&mut self, gpu: &mut Gpu, slot: usize) {
        for reader in &mut self.readers {
            reader.take_if(|reader| *reader == slot);
        }
        if self.there == tiles(self.size.levels) && self.readers.iter().all(Option::is_none) {
            self.squares = Vec::new();
            // SAFETY: the layer's own buffer (or null), replaced by null; no frame in flight copies out
            // of it, and `wants` asks for no tile any more that would be written into it.
            unsafe { gpu.destroy_host_buffer(core::mem::replace(&mut self.buffer, HostBuffer::NULL)) };
        }
    }

    /// What the globe's program is made for, and drawn with, that reads the image, and maybe the land and
    /// stars. What it reads is there.
    pub fn layout(&self, [land, stars]: [bool; 2]) -> VkPipelineLayout {
        self.layouts[usize::from(land) + 2 * usize::from(stars)]
    }

    /// Lets the programs that are drawn from now on find the image, as much of it as is there.
    ///
    /// # Safety
    /// `cmd` is recording, after the copies ([`record`](Self::record)) of a frame that reads it.
    /// (Then there is a level to read, see [`cells`](Self::cells).) `layout` is the one that the
    /// programs were made for.
    pub unsafe fn bind(&self, cmd: VkCommandBuffer, layout: VkPipelineLayout) {
        let set = self.cube.set(u32::from(self.size.levels - self.levels()));
        // SAFETY: per the contract above; the pointer references a live set, which `layout` has room
        // for in this place.
        unsafe { (self.l.vkCmdBindDescriptorSets)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, layout, 2, 1, &set, 0, null()) };
    }
}

/// Whether the layout with this number is for programs that read what is in this descriptor set.
pub(crate) fn takes(layout: usize, set: usize) -> bool {
    layout >> set & 1 == 1
}
