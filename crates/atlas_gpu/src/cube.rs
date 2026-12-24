//! An image on the six faces of a cube, which fragment shaders read in the direction they look in.
//!
//! It comes with smaller copies of itself, its mips: mip 0 is the image, mip 1 is half as wide,
//! and so on down to a single texel on each face. A shader says how large its pixel is, and gets a
//! mean of the texels around the place in the two mips whose texels are nearest to that. Over the
//! edges of the faces it is read as if there were none.
//!
//! It is filled while it is in use, a few squares of texels for each frame, small mips first. So
//! there are several descriptor sets for the one image. Each reads mips from another one on,
//! however small a pixel is, and a frame binds the one for what is there.

use super::*;

/// So many descriptor sets a [`Cube`] has at most.
pub const MAX_CUBE_SETS: usize = 8;

/// See the module documentation.
#[derive(Clone, Copy, Debug)]
pub struct Cube {
    pub image: Image,
    sets: [VkDescriptorSet; MAX_CUBE_SETS],
    /// One for each set.
    samplers: [VkSampler; MAX_CUBE_SETS],
    pool: VkDescriptorPool,
    pub(super) set_layout: VkDescriptorSetLayout,
    /// For programs that have nothing in a set before.
    nothing: VkDescriptorSetLayout,
}

impl Cube {
    pub const NULL: Self = Self {
        image: Image::NULL,
        sets: [VkDescriptorSet::NULL; MAX_CUBE_SETS],
        samplers: [VkSampler::NULL; MAX_CUBE_SETS],
        pool: VkDescriptorPool::NULL,
        set_layout: VkDescriptorSetLayout::NULL,
        nothing: VkDescriptorSetLayout::NULL,
    };

    /// Descriptor set 2 of programs that read mip `finest` and smaller ones, and no larger one: at
    /// binding 0 the image with its sampler. Null if there is none for that mip. Mip 0 comes last,
    /// so its set is for a cube in which everything is there (`last` in
    /// [`record_squares`](Gpu::record_squares)), and the others are for one that is being filled.
    pub fn set(&self, finest: u32) -> VkDescriptorSet {
        self.sets.get(finest as usize).copied().unwrap_or(VkDescriptorSet::NULL)
    }
}

/// A square of texels on its way into a [`Cube`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Square {
    /// Where it begins in the buffer, a multiple of four. It lies there row by row, without gaps.
    pub offset: u64,
    /// Where it goes. The faces are Vulkan's: +X, -X, +Y, -Y, +Z, -Z.
    pub mip: u32,
    pub face: u32,
    pub x: u32,
    pub y: u32,
    /// Its rows, and the texels of a row.
    pub side: u32,
}

/// Bytes of a texel, in the formats that a cube can have here. The specification asks every device to
/// read each of them between its texels.
const fn texel_bytes(format: u32) -> Option<u32> {
    match format {
        VK_FORMAT_R8G8_SNORM => Some(2),
        _ => None,
    }
}

/// How it lies in memory while it is filled: some of its mips are copied to and others are read.
const FILLING: u32 = VK_IMAGE_LAYOUT_GENERAL;
/// And when everything is there.
const FILLED: u32 = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;

/// How many mips an image has that is as wide as a power of two.
const fn mips(side: u32) -> u32 {
    side.trailing_zeros() + 1
}

impl Square {
    /// Whether it lies within `size` bytes of a buffer, and within its mip of an image of this side.
    fn fits(&self, size: u64, image_side: u32, texel: u32) -> bool {
        // (Behind the last mip, which is one texel wide, there is no room for anything.)
        let room = image_side.checked_shr(self.mip).unwrap_or(0);
        let within = |from: u32| from.checked_add(self.side).is_some_and(|end| end <= room);
        if self.side == 0 || self.face >= 6 || !within(self.x) || !within(self.y) {
            return false;
        }
        // (Only now is it known that this is no larger than an image can be.)
        let bytes = u64::from(self.side) * u64::from(self.side) * u64::from(texel);
        self.offset % 4 == 0 && self.offset.checked_add(bytes).is_some_and(|end| end <= size)
    }

    fn region(&self) -> VkBufferImageCopy {
        VkBufferImageCopy {
            // (Zero for a row, or for the rows of an image, means that there are no gaps.)
            bufferOffset: self.offset,
            imageSubresource: VkImageSubresourceLayers {
                aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                mipLevel: self.mip,
                baseArrayLayer: self.face,
                layerCount: 1,
            },
            imageOffset: VkOffset3D { x: self.x as i32, y: self.y as i32, z: 0 },
            imageExtent: VkExtent3D { width: self.side, height: self.side, depth: 1 },
            ..VkBufferImageCopy::zeroed()
        }
    }
}

impl Gpu {
    /// The commands that only images with a sampler need, loaded when the first one is made.
    pub(super) fn sampler_fns(&mut self) -> Result<SamplerFns, GpuError> {
        if let Some(r) = self.r {
            return Ok(r);
        }
        // SAFETY: a live device; the names are those of the table.
        let r = traced!(unsafe { SamplerFns::load(|n| (self.i.vkGetDeviceProcAddr)(self.device, n)) }.map_err(GpuError::MissingCommand)?);
        #[cfg(feature = "trace")]
        // SAFETY: the driver's own commands, just loaded.
        let r = unsafe { atlas_vk::trace::order::samplers(r) };
        Ok(*self.r.insert(r))
    }

    fn cube_kind(side: u32, format: u32) -> ImageKind {
        let usage = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT;
        ImageKind { format, usage, mips: mips(side), cube: true, ..COLOR_IMAGE }
    }

    /// Whether [`create_cube`](Self::create_cube) would accept these arguments.
    pub fn check_cube(&self, side: u32, format: u32, sets: usize) -> Result<(), GpuError> {
        // Of a power of two every mip is exactly half of the one before.
        if !side.is_power_of_two() {
            return Err(GpuError::InvalidArgument("the side of a cube"));
        }
        if sets == 0 || sets > MAX_CUBE_SETS || sets > mips(side) as usize {
            return Err(GpuError::InvalidArgument("the sets of a cube"));
        }
        if texel_bytes(format).is_none() {
            return Err(GpuError::UnsupportedFormat(format));
        }
        let mut props = VkFormatProperties::zeroed();
        // SAFETY: valid physical device, a valid format and an out-pointer.
        unsafe { (self.i.vkGetPhysicalDeviceFormatProperties)(self.physical, format, &mut props) };
        const READ: u32 =
            VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT | VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT | VK_FORMAT_FEATURE_TRANSFER_DST_BIT;
        if props.optimalTilingFeatures & READ != READ {
            return Err(GpuError::UnsupportedFormat(format));
        }
        self.check_combination(side, side, &Self::cube_kind(side, format))
    }

    /// An image of `side` x `side` texels on each face, a power of two, with nothing in it yet and
    /// with descriptor sets for its first `sets` mips ([`Cube::set`]).
    pub fn create_cube(&mut self, side: u32, format: u32, sets: usize) -> Result<Cube, GpuError> {
        self.check_cube(side, format, sets)?;
        let l = self.layer_fns()?;
        let r = self.sampler_fns()?;
        let mut out = Cube::NULL;
        let made = (|| {
            out.image = self.make_image(side, side, &Self::cube_kind(side, format), &[VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT])?;
            for (finest, sampler) in out.samplers[..sets].iter_mut().enumerate() {
                let ci = VkSamplerCreateInfo {
                    magFilter: VK_FILTER_LINEAR,
                    minFilter: VK_FILTER_LINEAR,
                    mipmapMode: VK_SAMPLER_MIPMAP_MODE_LINEAR,
                    // (Over the edges of a cube's faces the next face is read, whatever is said here.)
                    addressModeU: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                    addressModeV: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                    addressModeW: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                    minLod: finest as f32,
                    maxLod: (mips(side) - 1) as f32,
                    ..VkSamplerCreateInfo::new()
                };
                // SAFETY (all blocks): valid device; pointers reference live locals, as many as
                // stated; the handles were just made.
                check("vkCreateSampler", unsafe { (r.vkCreateSampler)(self.device, &ci, null(), sampler) })?;
                self.stats.live_objects += 1;
            }
            let binding = VkDescriptorSetLayoutBinding {
                binding: 0,
                descriptorType: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER,
                descriptorCount: 1,
                stageFlags: VK_SHADER_STAGE_FRAGMENT_BIT,
                pImmutableSamplers: null(),
            };
            for (bindings, layout) in [(1, &mut out.set_layout), (0, &mut out.nothing)] {
                let ci = VkDescriptorSetLayoutCreateInfo {
                    bindingCount: bindings,
                    pBindings: if bindings == 0 { null() } else { &binding },
                    ..VkDescriptorSetLayoutCreateInfo::new()
                };
                check("vkCreateDescriptorSetLayout", unsafe { (l.vkCreateDescriptorSetLayout)(self.device, &ci, null(), layout) })?;
                self.stats.live_objects += 1;
            }
            let size = VkDescriptorPoolSize { r#type: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, descriptorCount: sets as u32 };
            let ci = VkDescriptorPoolCreateInfo {
                maxSets: sets as u32,
                poolSizeCount: 1,
                pPoolSizes: &size,
                ..VkDescriptorPoolCreateInfo::new()
            };
            check("vkCreateDescriptorPool", unsafe { (l.vkCreateDescriptorPool)(self.device, &ci, null(), &mut out.pool) })?;
            self.stats.live_objects += 1;
            let layouts = [out.set_layout; MAX_CUBE_SETS];
            let ai = VkDescriptorSetAllocateInfo {
                descriptorPool: out.pool,
                descriptorSetCount: sets as u32,
                pSetLayouts: layouts.as_ptr(),
                ..VkDescriptorSetAllocateInfo::new()
            };
            check("vkAllocateDescriptorSets", unsafe { (l.vkAllocateDescriptorSets)(self.device, &ai, out.sets.as_mut_ptr()) })?;
            for (finest, (set, sampler)) in out.sets.iter().zip(&out.samplers).enumerate().take(sets) {
                let read = VkDescriptorImageInfo {
                    sampler: *sampler,
                    imageView: out.image.view,
                    imageLayout: if finest == 0 { FILLED } else { FILLING },
                };
                let write = VkWriteDescriptorSet {
                    dstSet: *set,
                    dstBinding: 0,
                    descriptorCount: 1,
                    descriptorType: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER,
                    pImageInfo: &read,
                    ..VkWriteDescriptorSet::new()
                };
                unsafe { (l.vkUpdateDescriptorSets)(self.device, 1, &write, 0, null()) };
            }
            Ok(())
        })();
        if let Err(e) = made {
            // SAFETY: made above, and nobody knows of them.
            unsafe { self.destroy_cube(out) };
            return Err(e);
        }
        Ok(out)
    }

    /// # Safety
    /// `cube` came from [`create_cube`](Self::create_cube) of this `Gpu` (or is [`Cube::NULL`]), has
    /// not been destroyed, and no pending command buffer uses it. No pipeline layout of
    /// [`create_cube_layout`](Self::create_cube_layout) is used to make anything any more.
    pub unsafe fn destroy_cube(&mut self, cube: Cube) {
        // SAFETY: per the contract above. The sets go with their pool.
        unsafe {
            if let Some(l) = self.l {
                if !cube.pool.is_null() {
                    (l.vkDestroyDescriptorPool)(self.device, cube.pool, null());
                    self.stats.live_objects -= 1;
                }
                for layout in [cube.set_layout, cube.nothing].into_iter().filter(|layout| !layout.is_null()) {
                    (l.vkDestroyDescriptorSetLayout)(self.device, layout, null());
                    self.stats.live_objects -= 1;
                }
            }
            if let Some(r) = self.r {
                for sampler in cube.samplers.into_iter().filter(|sampler| !sampler.is_null()) {
                    (r.vkDestroySampler)(self.device, sampler, null());
                    self.stats.live_objects -= 1;
                }
            }
            self.destroy_image(cube.image);
        }
    }

    /// A layout for programs that read a cube, with a block of `push_bytes` bytes of push constants for
    /// both stages. `others` are what they have as sets 0 and 1, if anything.
    ///
    /// # Safety
    /// All of these are live objects of this `Gpu`.
    pub unsafe fn create_cube_layout(
        &mut self,
        push_bytes: u32,
        cube: &Cube,
        others: [Option<&Bindings>; 2],
    ) -> Result<VkPipelineLayout, GpuError> {
        let [first, second] = others.map(|other| other.map_or(cube.nothing, |other| other.set_layout));
        let sets = [first, second, cube.set_layout];
        // SAFETY: per the contract above.
        unsafe { self.make_layout(VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT, push_bytes, &sets) }
    }

    /// Copies `squares` out of `from` into `cube`, before the pass of the same commands. From then on
    /// fragment shaders of this frame and of later ones can read them. With the `first` ones the
    /// cube is made ready, and with the `last` ones it gets the layout in which it stays:
    /// [`Cube::set`] says which sets are for before and after that. Records nothing if one of them
    /// does not fit.
    ///
    /// # Safety
    /// `cmd` is being recorded, outside of a pass. `cube` and `from` are live objects of this `Gpu`,
    /// and `from` is a source of copies with the texels in it when the commands are submitted, until
    /// they are done. All that was recorded for the cube before was submitted, or will be, in the
    /// same order; `first` is true for the first time and never again, `last` for the last time. No
    /// frame before this one reads the mips that these go to, or the others of the same mips.
    pub unsafe fn record_squares(
        &self,
        cmd: VkCommandBuffer,
        cube: &Cube,
        from: &HostBuffer,
        squares: &[Square],
        [first, last]: [bool; 2],
    ) -> Result<(), GpuError> {
        let Some(r) = &self.r else { return Err(GpuError::InvalidArgument("a cube that nobody has made")) };
        let texel = texel_bytes(cube.image.format).ok_or(GpuError::UnsupportedFormat(cube.image.format))?;
        if !squares.iter().all(|square| square.fits(from.size, cube.image.width, texel)) {
            return Err(GpuError::InvalidArgument("a square that is not within its buffer and its image"));
        }
        const COPIES: u32 = VK_PIPELINE_STAGE_TRANSFER_BIT;
        const READS: u32 = VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT;
        let change = |[before, after]: [u32; 2], [written, used]: [u32; 2], layouts: [u32; 2]| {
            let barrier = VkImageMemoryBarrier {
                srcAccessMask: written,
                dstAccessMask: used,
                oldLayout: layouts[0],
                newLayout: layouts[1],
                srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                image: cube.image.image,
                subresourceRange: VkImageSubresourceRange {
                    aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                    baseMipLevel: 0,
                    levelCount: mips(cube.image.width),
                    baseArrayLayer: 0,
                    layerCount: 6,
                },
                ..VkImageMemoryBarrier::new()
            };
            // SAFETY: per the contract above; the pointer is to a local.
            unsafe { (self.d.vkCmdPipelineBarrier)(cmd, before, after, 0, 0, null(), 0, null(), 1, &barrier) };
        };
        if first {
            // Nobody has used it before, so there is nothing to wait for.
            let stages = [VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, COPIES];
            change(stages, [0, VK_ACCESS_TRANSFER_WRITE_BIT], [VK_IMAGE_LAYOUT_UNDEFINED, FILLING]);
        }
        let mut regions = [VkBufferImageCopy::zeroed(); 16];
        for some in squares.chunks(regions.len()) {
            for (region, square) in regions.iter_mut().zip(some) {
                *region = square.region();
            }
            let (image, count) = (cube.image.image, some.len() as u32);
            // SAFETY: per the contract above; all of them are within the buffer and the image, whose
            // layout this is, and as many as stated are there.
            unsafe { (r.vkCmdCopyBufferToImage)(cmd, from.buffer, image, FILLING, count, regions.as_ptr()) };
        }
        // What was copied is there before it is read. A change of layout also has to wait until the
        // frame before has read what it reads: it goes over the whole image.
        let (before, then) = if last { (COPIES | READS, FILLED) } else { (COPIES, FILLING) };
        change([before, READS], [VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT], [FILLING, then]);
        Ok(())
    }
}
