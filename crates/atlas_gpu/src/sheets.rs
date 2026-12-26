//! Sheets: an image with many places of one size, each for cells with one number or with a colour, and a few words about what is
//! where. Fragment shaders read four cells that lie side by side at once.
//!
//! Places are filled while frames in flight read others, and what is in one can be replaced. The words are another matter: each
//! frame has its own copy, or one that is on its way would read what the next one is told.

use super::*;

/// Vulkan promises that every device can have what is read at places that are multiples of this.
const STEP: usize = 256;
/// And that a shader can read so many bytes of words.
const MOST: usize = 16384;

/// What there is in each cell, and what a program gets of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellKind {
    /// A number from 0 to 1 in a byte. A program gets each of four as it is.
    Number,
    /// Red, green and blue as sRGB, and how much of it there is, a byte each. A program gets linear light, mixed of the four cells
    /// around a place.
    Colour,
}

impl CellKind {
    pub const fn bytes(self) -> usize {
        if matches!(self, Self::Number) { 1 } else { 4 }
    }

    fn format(self) -> u32 {
        if self == Self::Number { VK_FORMAT_R8_UNORM } else { VK_FORMAT_R8G8B8A8_SRGB }
    }
}

/// See [`Gpu::create_sheets`].
#[derive(Clone, Copy, Debug)]
pub struct Sheets {
    pub image: Image,
    kind: CellKind,
    places: u32,
    pub(super) sampler: VkSampler,
    /// The copies of the words, each [`Sheets::copy`] words behind the one before.
    pub words: HostBuffer,
    pub(super) bytes: u64,
    copy: usize,
}

impl Sheets {
    pub const NULL: Self = Self {
        image: Image::NULL,
        kind: CellKind::Number,
        places: 0,
        sampler: VkSampler::NULL,
        words: HostBuffer::NULL,
        bytes: 0,
        copy: 0,
    };

    /// Behind so many words the copy with this number begins.
    pub fn copy(&self, number: usize) -> usize {
        number * self.copy
    }

    fn image_kind(cells: CellKind, places: u32) -> ImageKind {
        let usage = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT;
        ImageKind { format: cells.format(), usage, places, ..COLOR_IMAGE }
    }
}

impl Gpu {
    /// An image with so many `places` for `side` x `side` cells each, with nothing in them yet, and room for `copies` of `words`
    /// words.
    pub fn create_sheets(&mut self, kind: CellKind, side: u32, places: u32, words: usize, copies: usize) -> Result<Sheets, GpuError> {
        let bytes = words.saturating_mul(4);
        if places == 0 || copies == 0 || words == 0 || bytes > MOST {
            return Err(GpuError::InvalidArgument("sheets without a place, or with words that are none or too many"));
        }
        self.check_target_size(side, side)?;
        self.check_combination(side, side, &Sheets::image_kind(kind, places))?;
        let r = self.sampler_fns()?;
        let copy = bytes.next_multiple_of(STEP) / 4;
        let mut out = Sheets { kind, places, bytes: bytes as u64, copy, ..Sheets::NULL };
        let made = (|| {
            out.image = self.make_image(side, side, &Sheets::image_kind(kind, places), &[VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT])?;
            // (It takes none from the other side at an edge.)
            let filter = if kind == CellKind::Number { VK_FILTER_NEAREST } else { VK_FILTER_LINEAR };
            let ci = VkSamplerCreateInfo {
                magFilter: filter,
                minFilter: filter,
                addressModeU: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                addressModeV: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                addressModeW: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                ..VkSamplerCreateInfo::new()
            };
            // SAFETY: valid device; pointers reference locals.
            check("vkCreateSampler", unsafe { (r.vkCreateSampler)(self.device, &ci, null(), &mut out.sampler) })?;
            self.stats.live_objects += 1;
            let size = (4 * copy * copies) as u64;
            out.words = self.make_buffer(size, VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)?;
            Ok(())
        })();
        if let Err(e) = made {
            // SAFETY: made above, and nobody knows of them.
            unsafe { self.destroy_sheets(out) };
            return Err(e);
        }
        Ok(out)
    }

    /// # Safety
    /// `sheets` came from [`create_sheets`](Self::create_sheets) of this `Gpu` (or is [`Sheets::NULL`]), has not been destroyed, and
    /// no pending command buffer uses it, nor a descriptor set that anybody still binds.
    pub unsafe fn destroy_sheets(&mut self, sheets: Sheets) {
        // SAFETY: per the contract above.
        unsafe {
            self.destroy_host_buffer(sheets.words);
            if let Some(r) = self.r.filter(|_| !sheets.sampler.is_null()) {
                (r.vkDestroySampler)(self.device, sheets.sampler, null());
                self.stats.live_objects -= 1;
            }
            self.destroy_image(sheets.image);
        }
    }

    /// Lets the programs find the first (0) or the second (1) sheets, at binding 3 or 5, and their words, at 4 or 6. Which copy of these,
    /// whoever binds the set says.
    ///
    /// # Safety
    /// `bindings` have room for them. Both are live objects of this `Gpu`, no pending command buffer uses the set, and the
    /// sheets outlive its use.
    pub unsafe fn bind_sheets(&self, bindings: &Bindings, number: u32, sheets: &Sheets) {
        let Some(l) = &self.l else { return };
        let read = VkDescriptorImageInfo {
            sampler: sheets.sampler,
            imageView: sheets.image.view,
            imageLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
        };
        let words = VkDescriptorBufferInfo { buffer: sheets.words.buffer, offset: 0, range: sheets.bytes };
        let write = VkWriteDescriptorSet { dstSet: bindings.set, descriptorCount: 1, ..VkWriteDescriptorSet::new() };
        let writes = [
            VkWriteDescriptorSet { dstBinding: 3 + 2 * number, descriptorType: SHEETS[0], pImageInfo: &read, ..write },
            VkWriteDescriptorSet { dstBinding: 4 + 2 * number, descriptorType: SHEETS[1], pBufferInfo: &words, ..write },
        ];
        // SAFETY: per the contract above; pointers reference live locals.
        unsafe { (l.vkUpdateDescriptorSets)(self.device, 2, writes.as_ptr(), 0, null()) };
    }

    /// Copies cells out of `from` into places of `sheets`, before the pass of the same commands, whose fragment shaders can read them
    /// then. `cells`: behind how many bytes they begin in the buffer, row by row without gaps, and which place they go to, each another
    /// one. `first`: nothing was ever copied there. Records nothing if one of them does not fit, or if the first time there is none.
    ///
    /// # Safety
    /// `cmd` is being recorded, outside of a pass. `sheets` and `from` are live objects of this `Gpu`, and `from` is a source of copies
    /// with the cells in it when the commands are submitted, until they are done. All that was recorded for the sheets before was
    /// submitted, or will be, in the same order, and `first` is true for the first time and never again.
    pub unsafe fn record_cells(
        &self,
        cmd: VkCommandBuffer,
        sheets: &Sheets,
        from: &HostBuffer,
        cells: &[(u64, u32)],
        first: bool,
    ) -> Result<(), GpuError> {
        let Some(r) = &self.r else { return Err(GpuError::InvalidArgument("sheets that nobody has made")) };
        let side = sheets.image.width;
        let bytes = u64::from(side) * u64::from(side) * sheets.kind.bytes() as u64;
        let fits =
            |(at, place): &(u64, u32)| *place < sheets.places && at % 4 == 0 && at.checked_add(bytes).is_some_and(|end| end <= from.size);
        if !cells.iter().all(fits) || first && cells.is_empty() {
            return Err(GpuError::InvalidArgument("cells that are not within their buffer and the sheets"));
        }
        const COPIES: u32 = VK_PIPELINE_STAGE_TRANSFER_BIT;
        const READS: u32 = VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT;
        const COPIED: u32 = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;
        let range = |place: u32, count: u32| VkImageSubresourceRange {
            aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
            baseMipLevel: 0,
            levelCount: 1,
            baseArrayLayer: place,
            layerCount: count,
        };
        let change = |(place, count): (u32, u32), [written, used]: [u32; 2], [old, new]: [u32; 2]| VkImageMemoryBarrier {
            srcAccessMask: written,
            dstAccessMask: used,
            oldLayout: old,
            newLayout: new,
            srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
            dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
            image: sheets.image.image,
            subresourceRange: range(place, count),
            ..VkImageMemoryBarrier::new()
        };
        let record = |[before, after]: [u32; 2], changes: &[VkImageMemoryBarrier]| {
            // SAFETY: per the contract above; the pointer is to a live list of as many.
            unsafe { (self.d.vkCmdPipelineBarrier)(cmd, before, after, 0, 0, null(), 0, null(), changes.len() as u32, changes.as_ptr()) };
        };
        const AT_ONCE: usize = 16;
        for (n, some) in cells.chunks(AT_ONCE).enumerate() {
            let mut changes = [VkImageMemoryBarrier::new(); AT_ONCE];
            // What was in a place is worth nothing any more, but frames before this one have to be done with reading it.
            let to_copy = |place| change(place, [0, VK_ACCESS_TRANSFER_WRITE_BIT], [VK_IMAGE_LAYOUT_UNDEFINED, COPIED]);
            let to_read = |place| {
                change(place, [VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT], [COPIED, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL])
            };
            // The first time all places get the layout in which programs find them, also those with nothing in them.
            if first && n == 0 {
                record([READS, COPIES], &[to_copy((0, sheets.places))]);
            } else if !first {
                changes.iter_mut().zip(some).for_each(|(change, (_, place))| *change = to_copy((*place, 1)));
                record([READS, COPIES], &changes[..some.len()]);
            }
            let mut regions = [VkBufferImageCopy::zeroed(); AT_ONCE];
            for (region, (at, place)) in regions.iter_mut().zip(some) {
                *region = VkBufferImageCopy {
                    bufferOffset: *at,
                    imageSubresource: VkImageSubresourceLayers {
                        aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                        mipLevel: 0,
                        baseArrayLayer: *place,
                        layerCount: 1,
                    },
                    imageExtent: VkExtent3D { width: side, height: side, depth: 1 },
                    ..VkBufferImageCopy::zeroed()
                };
            }
            // SAFETY: per the contract above; all of them are within the buffer and the image, whose layout this is.
            unsafe {
                (r.vkCmdCopyBufferToImage)(cmd, from.buffer, sheets.image.image, COPIED, some.len() as u32, regions.as_ptr());
            }
            if !first {
                changes.iter_mut().zip(some).for_each(|(change, (_, place))| *change = to_read((*place, 1)));
                record([COPIES, READS], &changes[..some.len()]);
            } else if (n + 1) * AT_ONCE >= cells.len() {
                record([COPIES, READS], &[to_read((0, sheets.places))]);
            }
        }
        Ok(())
    }
}

/// What the sheets are for a descriptor set: an image with a sampler, and words of which a set says which copy.
pub(super) const SHEETS: [u32; 2] = [VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC];
