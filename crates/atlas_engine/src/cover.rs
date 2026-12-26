//! What the engine has for what covers the ground (`atlas_cover`): an image with places for tiles, which the globe's program reads,
//! what that is told about them, and a buffer through which tiles get there, some with each frame. All of it exists only while the
//! engine has cover ([`Engine::set_cover`]).
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

use super::*;
use alloc::vec::Vec;
use atlas_cover::{MOST_PLACES, Table};
use atlas_geo::cover::SIDE;
use atlas_gpu::{CellKind, Sheets};

/// How much an engine is to have of what covers the ground, and how fast it gets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoverSize {
    /// So many tiles have a place, [`MOST_PLACES`] at the most. Each takes 66,564 bytes, and one of photos four times as many.
    pub places: u32,
    /// So many a frame may bring along.
    pub at_once: u32,
}

/// So many frames of a surface may have tiles in the buffer at the same time: those in flight, and the one that comes next.
/// (Offscreen a frame is over before the next one begins.)
const ROOMS: usize = FRAMES_IN_FLIGHT + 1;

pub(crate) struct CoverLayer {
    pub sheets: Sheets,
    /// Bytes of a tile.
    bytes: usize,
    size: CoverSize,
    /// So many rooms, each for as many tiles as go with a frame.
    buffer: HostBuffer,
    rooms: usize,
    /// The slot of the frame in flight that copies out of each room, if one does.
    readers: [Option<usize>; ROOMS],
    /// The room for the next frame, and what is in it: where in the buffer, and where it goes.
    next: usize,
    waiting: Vec<(u64, u32)>,
    /// Nothing was ever copied to the image.
    is_new: bool,
    /// What the next frame tells the program, and the how manieth that is. 0: nobody has said anything.
    table: Option<Table>,
    number: u64,
    /// The one that the copy for the frames of each slot has.
    told: [u64; FRAMES_IN_FLIGHT],
}

impl CoverLayer {
    /// The image and the buffer, with nothing in them.
    pub fn new(gpu: &mut Gpu, kind: CellKind, size: CoverSize, rooms: usize) -> Result<Self, GpuError> {
        if size.places == 0 || size.places as usize > MOST_PLACES || size.at_once == 0 {
            return Err(GpuError::InvalidArgument("cover without places, with too many of them, or without tiles"));
        }
        let size = CoverSize { at_once: size.at_once.min(size.places), ..size };
        let sheets = gpu.create_sheets(kind, SIDE as u32, size.places, Table::WORDS, FRAMES_IN_FLIGHT)?;
        let mut layer = Self {
            sheets,
            bytes: SIDE * SIDE * kind.bytes(),
            size,
            buffer: HostBuffer::NULL,
            rooms,
            readers: [None; ROOMS],
            next: 0,
            waiting: Vec::with_capacity(size.at_once as usize),
            is_new: true,
            table: None,
            number: 0,
            told: [0; FRAMES_IN_FLIGHT],
        };
        match gpu.create_host_buffer((rooms * size.at_once as usize * layer.bytes) as u64, VK_BUFFER_USAGE_TRANSFER_SRC_BIT) {
            Ok(buffer) => Ok(Self { buffer, ..layer }),
            Err(e) => {
                layer.destroy(gpu);
                Err(e)
            }
        }
    }

    /// Destroys all of it. No frame in flight uses any of it, and there is no land that leads there.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        // SAFETY: the layer's own objects (or null), replaced by null; nothing uses them, per the contract above.
        unsafe {
            gpu.destroy_host_buffer(core::mem::replace(&mut self.buffer, HostBuffer::NULL));
            gpu.destroy_sheets(core::mem::replace(&mut self.sheets, Sheets::NULL));
        }
    }

    /// Whether the next frame can bring one more tile along.
    pub fn has_room(&self) -> bool {
        self.waiting.len() < self.size.at_once as usize && self.readers[self.next].is_none()
    }

    /// Takes the cells of a tile, for the next frame.
    pub fn take(&mut self, place: u32, cells: &[u8]) -> Result<(), GpuError> {
        if place >= self.size.places || cells.len() != self.bytes {
            return Err(GpuError::InvalidArgument("cells for a place that is not there, or not as many as it has"));
        }
        // (It may have got others that no frame has brought along yet, and that nobody needs any more.)
        let at = self.waiting.iter().position(|(_, taken)| *taken == place);
        if at.is_none() && !self.has_room() {
            return Err(GpuError::InvalidArgument("more cells than go with a frame"));
        }
        self.put(at.unwrap_or(self.waiting.len()), place, Some(cells));
        Ok(())
    }

    /// Puts them where the room for the next frame has the ones with this number, or behind all others. `None`: nothing but zeros.
    fn put(&mut self, at: usize, place: u32, cells: Option<&[u8]>) {
        let from = (self.next * self.size.at_once as usize + at) * self.bytes;
        assert!(cells.is_none_or(|cells| cells.len() == self.bytes) && (from + self.bytes) as u64 <= self.buffer.size);
        // SAFETY: the bytes are within the buffer, as was just looked at. This is mapped and live. No frame in flight copies out of
        // the room (see `has_room`), and `cells` have memory of their own.
        unsafe {
            let to = self.buffer.mapped.add(from);
            match cells {
                Some(cells) => core::ptr::copy_nonoverlapping(cells.as_ptr(), to, cells.len()),
                None => core::ptr::write_bytes(to, 0, self.bytes),
            }
        }
        if at == self.waiting.len() {
            self.waiting.push((from as u64, place));
        }
    }

    /// What the program is told from the next frame on.
    pub fn tell(&mut self, table: &Table) {
        self.table = Some(*table);
        self.number += 1;
    }

    /// Whether anybody has said what is where.
    pub fn is_told(&self) -> bool {
        self.table.is_some()
    }

    /// Makes everything ready for a frame in this slot, and says behind how many bytes its programs find what they are told. The frame
    /// that had the slot before is over.
    pub fn prepare(&mut self, gpu: &mut Gpu, slot: usize) -> Result<u32, GpuError> {
        // Every place gets the layout in which it is read with the first copy. So there has to be one.
        if self.is_new && self.waiting.is_empty() {
            self.put(0, 0, None);
        }
        let from = self.sheets.copy(slot);
        if let Some(table) = self.table.as_ref().filter(|_| self.told[slot] != self.number) {
            // SAFETY: the layer's own live buffer. Only frames in this slot read this copy, and none is in flight.
            unsafe { gpu.write_words(&self.sheets.words, from, table.words())? };
            self.told[slot] = self.number;
        }
        Ok(4 * from as u32)
    }

    /// Records the copies of the tiles that wait into the image.
    ///
    /// # Safety
    /// `cmd` is recording, outside of a pass, for a frame that was [prepared](Self::prepare). Its commands are the next that are
    /// handed over, and then [`sent`](Self::sent) is told. `gpu` is the one that made this layer.
    pub unsafe fn record(&self, gpu: &Gpu, cmd: VkCommandBuffer, stats: &mut FrameStats) {
        if self.waiting.is_empty() {
            return;
        }
        // SAFETY: per the contract above; sheets and buffer are live, and `put` has written the cells.
        let recorded = unsafe { gpu.record_cells(cmd, &self.sheets, &self.buffer, &self.waiting, self.is_new) };
        assert!(recorded.is_ok(), "the cells lie where `put` has put them, and there are so many places");
        stats.upload_bytes += (self.waiting.len() * self.bytes) as u64;
    }

    /// The commands with these copies were handed over, and belong to the frame in this slot.
    pub fn sent(&mut self, slot: usize) {
        if !self.waiting.is_empty() {
            self.readers[self.next] = Some(slot);
            self.next = (self.next + 1) % self.rooms;
            self.waiting.clear();
            self.is_new = false;
        }
    }

    /// The frame in this slot is over.
    pub fn over(&mut self, slot: usize) {
        for reader in &mut self.readers {
            reader.take_if(|reader| *reader == slot);
        }
    }
}
