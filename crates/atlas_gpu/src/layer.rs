//! What layers of the map are drawn with: a buffer of numbers that vertex
//! shaders read, and a pass with a mask.
//!
//! The first part of such a pass counts, for four samples of every pixel, how
//! often areas go around them, and paints the ones that are inside; then other
//! areas can be counted, and painted over them. The mean of a pixel's samples is
//! its mask. The second part draws to the target and reads the mask of the pixel
//! it is at. All of this happens inside one pass, so that a GPU that draws in
//! tiles can keep it on the chip.

use super::*;

/// Vulkan promises four for every image of a mask.
pub(super) const SAMPLES: u32 = VK_SAMPLE_COUNT_4_BIT;

/// A sample that nothing goes around has this count, to which a pass with a mask has to
/// clear it. In eight bits the first one that is more has the highest bit, and none that
/// is less.
pub const NOTHING: u32 = 0x7f;

/// The memory to wish for, for what is worth nothing outside a pass. A GPU that
/// draws in tiles never needs to fill it, and offers some that costs nothing
/// until it is.
pub(super) const FORGOTTEN: [u32; 2] =
    [VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT | VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT];

/// The images of a mask: as large as the target. What is in them is worth
/// nothing outside a pass.
#[derive(Clone, Copy, Debug)]
pub struct MaskImages {
    /// What is painted on each sample.
    pub samples: Image,
    /// How often areas go around them.
    pub counts: Image,
    /// The mean of each pixel's samples.
    pub mask: Image,
}

impl MaskImages {
    pub const NULL: Self = Self { samples: Image::NULL, counts: Image::NULL, mask: Image::NULL };
}

/// How the programs of a pass with a mask get at their data: descriptor set 0
/// with a buffer of numbers for vertex shaders (binding 0) and the mask for
/// fragment shaders (binding 1, input attachment 0), and push constants for
/// both.
#[derive(Clone, Copy, Debug)]
pub struct Bindings {
    pub layout: VkPipelineLayout,
    pub set: VkDescriptorSet,
    pool: VkDescriptorPool,
    set_layout: VkDescriptorSetLayout,
}

impl Bindings {
    pub const NULL: Self = Self {
        layout: VkPipelineLayout::NULL,
        set: VkDescriptorSet::NULL,
        pool: VkDescriptorPool::NULL,
        set_layout: VkDescriptorSetLayout::NULL,
    };
}

/// What a pipeline does with the count of a sample.
pub(super) fn stencil_state(paints: Paints) -> Option<VkPipelineDepthStencilStateCreateInfo> {
    let counts = |op| VkStencilOpState {
        failOp: VK_STENCIL_OP_KEEP,
        passOp: op,
        depthFailOp: VK_STENCIL_OP_KEEP,
        compareOp: VK_COMPARE_OP_ALWAYS,
        compareMask: 0xff,
        writeMask: 0xff,
        reference: 0,
    };
    // Those pass that have the highest bit, which the reference has not. Whether they pass
    // or not, the reference can take the place of what has been counted.
    let more = |op, write| VkStencilOpState {
        failOp: op,
        passOp: op,
        depthFailOp: VK_STENCIL_OP_KEEP,
        compareOp: VK_COMPARE_OP_NOT_EQUAL,
        compareMask: 0x80,
        writeMask: write,
        reference: NOTHING,
    };
    let (front, back) = match paints {
        Paints::Color => return None,
        Paints::Counts => (counts(VK_STENCIL_OP_INCREMENT_AND_WRAP), counts(VK_STENCIL_OP_DECREMENT_AND_WRAP)),
        Paints::Counted { again: false } => (more(VK_STENCIL_OP_KEEP, 0), more(VK_STENCIL_OP_KEEP, 0)),
        Paints::Counted { again: true } => (more(VK_STENCIL_OP_REPLACE, 0xff), more(VK_STENCIL_OP_REPLACE, 0xff)),
    };
    Some(VkPipelineDepthStencilStateCreateInfo {
        depthCompareOp: VK_COMPARE_OP_ALWAYS,
        stencilTestEnable: VK_TRUE,
        front,
        back,
        ..VkPipelineDepthStencilStateCreateInfo::new()
    })
}

impl Gpu {
    /// The commands that only layers need, loaded when the first one is made.
    fn layer_fns(&mut self) -> Result<LayerFns, GpuError> {
        if let Some(l) = self.l {
            return Ok(l);
        }
        // SAFETY: a live device; the names are those of the table.
        let l = traced!(unsafe { LayerFns::load(|n| (self.i.vkGetDeviceProcAddr)(self.device, n)) }.map_err(GpuError::MissingCommand)?);
        #[cfg(feature = "trace")]
        // SAFETY: the driver's own commands, just loaded.
        let l = unsafe { atlas_vk::trace::order::layers(l) };
        Ok(*self.l.insert(l))
    }

    /// `VkDescriptorSet` and `vkCmdNextSubpass` commands; `None` until
    /// [`create_bindings`](Self::create_bindings) was called.
    #[inline]
    pub fn loaded_layer_fns(&self) -> Option<&LayerFns> {
        self.l.as_ref()
    }

    /// A buffer with a copy of `words`, for vertex shaders to read. In the
    /// GPU's own memory where the CPU can write to that.
    pub fn create_word_buffer(&mut self, words: &[u32]) -> Result<HostBuffer, GpuError> {
        let size = size_of_val(words) as u64;
        if size == 0 {
            return Err(GpuError::InvalidArgument("a buffer must not be empty"));
        }
        if size > self.info.max_storage_buffer as u64 {
            return Err(GpuError::InvalidArgument("a buffer larger than shaders can read"));
        }
        let buffer = self.make_buffer(size, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)?;
        // SAFETY: `mapped` points to `size` writable bytes that nobody else
        // knows of yet, aligned for any use; a submission makes what the host
        // wrote before it visible to the GPU.
        unsafe { core::ptr::copy_nonoverlapping(words.as_ptr(), buffer.mapped.cast::<u32>(), words.len()) };
        Ok(buffer)
    }

    /// The smallest format with a stencil that can be drawn to. Vulkan
    /// promises one of the last two.
    fn stencil_format(&self) -> Result<u32, GpuError> {
        let usable = |format: &u32| {
            let mut props = VkFormatProperties::zeroed();
            // SAFETY: valid physical device, a valid format and an out-pointer.
            unsafe { (self.i.vkGetPhysicalDeviceFormatProperties)(self.physical, *format, &mut props) };
            props.optimalTilingFeatures & VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT != 0
        };
        [VK_FORMAT_S8_UINT, VK_FORMAT_D24_UNORM_S8_UINT, VK_FORMAT_D32_SFLOAT_S8_UINT]
            .into_iter()
            .find(usable)
            .ok_or(GpuError::UnsupportedFormat(VK_FORMAT_S8_UINT))
    }

    /// The images of a mask for a target of this size.
    pub fn create_mask_images(&mut self, width: u32, height: u32) -> Result<MaskImages, GpuError> {
        self.check_target_size(width, height)?;
        const COLOR: u32 = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT;
        let stencil = self.stencil_format()?;
        let depth = if stencil == VK_FORMAT_S8_UINT { 0 } else { VK_IMAGE_ASPECT_DEPTH_BIT };
        let samples = ImageKind { format: VK_FORMAT_R8_UNORM, usage: COLOR, samples: SAMPLES, ..COLOR_IMAGE };
        let counts = ImageKind {
            format: stencil,
            usage: VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT,
            samples: SAMPLES,
            aspect: VK_IMAGE_ASPECT_STENCIL_BIT | depth,
        };
        let mask = ImageKind { format: VK_FORMAT_R8_UNORM, usage: COLOR | VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT, ..COLOR_IMAGE };
        let mut out = MaskImages::NULL;
        let made = (|| {
            for kind in [&samples, &counts, &mask] {
                self.check_combination(width, height, kind)?;
            }
            out.samples = self.make_image(width, height, &samples, &FORGOTTEN)?;
            out.counts = self.make_image(width, height, &counts, &FORGOTTEN)?;
            out.mask = self.make_image(width, height, &mask, &FORGOTTEN)?;
            Ok(())
        })();
        if let Err(e) = made {
            // SAFETY: made above, and nobody knows of them.
            unsafe { self.destroy_mask_images(out) };
            return Err(e);
        }
        Ok(out)
    }

    /// # Safety
    /// As for [`destroy_image`](Self::destroy_image), for each of the three.
    pub unsafe fn destroy_mask_images(&mut self, images: MaskImages) {
        for image in [images.samples, images.counts, images.mask] {
            // SAFETY: per the contract above.
            unsafe { self.destroy_image(image) };
        }
    }

    /// A pass in two parts. The first, subpass 0, counts and covers (see
    /// [`create_count_pipeline`](Self::create_count_pipeline) and
    /// [`create_cover_pipeline`](Self::create_cover_pipeline)); the second,
    /// subpass 1, draws to a target as the pass of
    /// [`create_color_render_pass`](Self::create_color_render_pass) does, and
    /// reads the mask. Attachments: the target, then the images of a
    /// [`MaskImages`] in the order of its fields.
    pub fn create_masked_render_pass(&mut self, format: u32, end: PassEnd) -> Result<VkRenderPass, GpuError> {
        let target = self.target_attachment(format, end)?;
        // Cleared, and forgotten at the end of the pass.
        let passing = |format, samples, layout| VkAttachmentDescription {
            format,
            samples,
            loadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            storeOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
            stencilLoadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            finalLayout: layout,
            flags: 0,
        };
        const PAINTED: u32 = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
        const COUNTED: u32 = VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
        const READ: u32 = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
        let attachments = [
            target,
            VkAttachmentDescription { loadOp: VK_ATTACHMENT_LOAD_OP_CLEAR, ..passing(VK_FORMAT_R8_UNORM, SAMPLES, PAINTED) },
            VkAttachmentDescription { stencilLoadOp: VK_ATTACHMENT_LOAD_OP_CLEAR, ..passing(self.stencil_format()?, SAMPLES, COUNTED) },
            passing(VK_FORMAT_R8_UNORM, VK_SAMPLE_COUNT_1_BIT, READ),
        ];
        let used = |attachment, layout| VkAttachmentReference { attachment, layout };
        let (drawn, samples, counts) = (used(0, PAINTED), used(1, PAINTED), used(2, COUNTED));
        let (mask, read) = (used(3, PAINTED), used(3, READ));
        let subpasses = [
            VkSubpassDescription {
                pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS,
                colorAttachmentCount: 1,
                pColorAttachments: &samples,
                pResolveAttachments: &mask,
                pDepthStencilAttachment: &counts,
                ..VkSubpassDescription::zeroed()
            },
            VkSubpassDescription {
                pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS,
                inputAttachmentCount: 1,
                pInputAttachments: &read,
                colorAttachmentCount: 1,
                pColorAttachments: &drawn,
                ..VkSubpassDescription::zeroed()
            },
        ];
        let [after_the_copy, before_the_copy] = target_dependencies(1);
        const COUNTING: u32 = VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT | VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT;
        const COUNTS: u32 = VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_READ_BIT | VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT;
        let dependencies = [
            // Every frame uses the same images: the frame before must be done
            // with them, that is with painting and (an earlier stage, so it
            // needs no naming) with reading the mask. The stages that write
            // have to be named, all of them: what an earlier one has written
            // is not made visible by naming a later one.
            VkSubpassDependency {
                srcSubpass: VK_SUBPASS_EXTERNAL,
                dstSubpass: 0,
                srcStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT | COUNTING,
                dstStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT | COUNTING,
                srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT | VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT,
                dstAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT | COUNTS,
                dependencyFlags: 0,
            },
            // The mask of a pixel is painted before that pixel is drawn, and before it
            // is given up at the end of the pass, which counts as a write.
            VkSubpassDependency {
                srcSubpass: 0,
                dstSubpass: 1,
                srcStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                dstStageMask: VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT | VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dstAccessMask: VK_ACCESS_INPUT_ATTACHMENT_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dependencyFlags: VK_DEPENDENCY_BY_REGION_BIT,
            },
            after_the_copy,
            before_the_copy,
        ];
        let ci = VkRenderPassCreateInfo {
            attachmentCount: attachments.len() as u32,
            pAttachments: attachments.as_ptr(),
            subpassCount: subpasses.len() as u32,
            pSubpasses: subpasses.as_ptr(),
            dependencyCount: dependencies.len() as u32,
            pDependencies: dependencies.as_ptr(),
            ..VkRenderPassCreateInfo::new()
        };
        // SAFETY: all pointers reference live locals, as many as stated; the
        // formats were found to be ones that can be drawn to.
        unsafe { self.make_render_pass(&ci) }
    }

    /// # Safety
    /// As for [`create_framebuffer`](Self::create_framebuffer), with a pass of
    /// [`create_masked_render_pass`](Self::create_masked_render_pass) and live
    /// images made for this size.
    pub unsafe fn create_masked_framebuffer(
        &mut self,
        pass: VkRenderPass,
        target: VkImageView,
        images: &MaskImages,
        width: u32,
        height: u32,
    ) -> Result<VkFramebuffer, GpuError> {
        let views = [target, images.samples.view, images.counts.view, images.mask.view];
        // SAFETY: per the contract above.
        unsafe { self.make_framebuffer(pass, &views, width, height) }
    }

    /// Room for one buffer and one mask, and a pipeline layout with them and a
    /// block of `push_bytes` bytes of push constants for both stages.
    pub fn create_bindings(&mut self, push_bytes: u32) -> Result<Bindings, GpuError> {
        const KINDS: [(u32, u32); 2] = [
            (VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, VK_SHADER_STAGE_VERTEX_BIT),
            (VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, VK_SHADER_STAGE_FRAGMENT_BIT),
        ];
        let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
        self.check_push_range(stages, push_bytes)?;
        let l = self.layer_fns()?;
        let bindings = [0, 1].map(|k| VkDescriptorSetLayoutBinding {
            binding: k as u32,
            descriptorType: KINDS[k].0,
            descriptorCount: 1,
            stageFlags: KINDS[k].1,
            pImmutableSamplers: null(),
        });
        let sizes = KINDS.map(|(kind, _)| VkDescriptorPoolSize { r#type: kind, descriptorCount: 1 });
        let mut out = Bindings::NULL;
        let made: Result<(), GpuError> = (|| {
            let ci = VkDescriptorSetLayoutCreateInfo {
                bindingCount: bindings.len() as u32,
                pBindings: bindings.as_ptr(),
                ..VkDescriptorSetLayoutCreateInfo::new()
            };
            // SAFETY (all blocks): valid device; pointers reference live
            // locals, as many as stated; the handles were just made.
            check("vkCreateDescriptorSetLayout", unsafe {
                (l.vkCreateDescriptorSetLayout)(self.device, &ci, null(), &mut out.set_layout)
            })?;
            self.stats.live_objects += 1;
            let ci = VkDescriptorPoolCreateInfo {
                maxSets: 1,
                poolSizeCount: sizes.len() as u32,
                pPoolSizes: sizes.as_ptr(),
                ..VkDescriptorPoolCreateInfo::new()
            };
            check("vkCreateDescriptorPool", unsafe { (l.vkCreateDescriptorPool)(self.device, &ci, null(), &mut out.pool) })?;
            self.stats.live_objects += 1;
            let ai = VkDescriptorSetAllocateInfo {
                descriptorPool: out.pool,
                descriptorSetCount: 1,
                pSetLayouts: &out.set_layout,
                ..VkDescriptorSetAllocateInfo::new()
            };
            check("vkAllocateDescriptorSets", unsafe { (l.vkAllocateDescriptorSets)(self.device, &ai, &mut out.set) })?;
            out.layout = unsafe { self.make_layout(stages, push_bytes, &[out.set_layout])? };
            Ok(())
        })();
        if let Err(e) = made {
            // SAFETY: made above, and nobody knows of them.
            unsafe { self.destroy_bindings(out) };
            return Err(e);
        }
        Ok(out)
    }

    /// Lets the programs find `words` and the mask of `images`.
    ///
    /// # Safety
    /// All of them are live objects of this `Gpu`, `words` one of
    /// [`create_word_buffer`](Self::create_word_buffer), and no pending command
    /// buffer uses the set. They outlive its use.
    pub unsafe fn bind(&self, bindings: &Bindings, words: &HostBuffer, images: &MaskImages) {
        let Some(l) = &self.l else { return };
        let buffer = VkDescriptorBufferInfo { buffer: words.buffer, offset: 0, range: VK_WHOLE_SIZE };
        let mask = VkDescriptorImageInfo {
            sampler: VkSampler::NULL,
            imageView: images.mask.view,
            imageLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
        };
        let write = VkWriteDescriptorSet { dstSet: bindings.set, descriptorCount: 1, ..VkWriteDescriptorSet::new() };
        let writes = [
            VkWriteDescriptorSet { descriptorType: VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, pBufferInfo: &buffer, ..write },
            VkWriteDescriptorSet { dstBinding: 1, descriptorType: VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, pImageInfo: &mask, ..write },
        ];
        // SAFETY: per the contract above; pointers reference live locals.
        unsafe { (l.vkUpdateDescriptorSets)(self.device, writes.len() as u32, writes.as_ptr(), 0, null()) };
    }

    /// # Safety
    /// `bindings` came from [`create_bindings`](Self::create_bindings) of this
    /// `Gpu` (or is [`Bindings::NULL`]), has not been destroyed, and no pending
    /// command buffer uses it.
    pub unsafe fn destroy_bindings(&mut self, bindings: Bindings) {
        // SAFETY: per the contract above. The set goes with its pool.
        unsafe {
            self.destroy_pipeline_layout(bindings.layout);
            let Some(l) = self.l else { return };
            if !bindings.pool.is_null() {
                (l.vkDestroyDescriptorPool)(self.device, bindings.pool, null());
                self.stats.live_objects -= 1;
            }
            if !bindings.set_layout.is_null() {
                (l.vkDestroyDescriptorSetLayout)(self.device, bindings.set_layout, null());
                self.stats.live_objects -= 1;
            }
        }
    }

    /// Counts, for each sample of a mask, the triangles that `vert` makes
    /// around it: up for one side of a triangle and down for the other. It
    /// shades nothing.
    ///
    /// # Safety
    /// `vert` is a valid program as for
    /// [`create_screen_pipeline`](Self::create_screen_pipeline), a vertex
    /// shader. Pass and layout are live objects of this `Gpu`, the pass made by
    /// [`create_masked_render_pass`](Self::create_masked_render_pass).
    pub unsafe fn create_count_pipeline(
        &mut self,
        vert: &[u32],
        layout: VkPipelineLayout,
        pass: VkRenderPass,
    ) -> Result<VkPipeline, GpuError> {
        let desc = ScreenPipelineDesc { vert, frag: &[], layout, render_pass: pass, subpass: 0 };
        // SAFETY: per the contract above; that part of the pass has counts.
        unsafe { self.make_pipeline(&desc, Paints::Counts) }
    }

    /// Paints what `frag` says on the samples of a mask that something goes
    /// around. (What goes around one the other way takes away from its count: where
    /// there is nothing or less, nothing is painted.) `again`: other areas are
    /// counted after it, so it sets all counts back to [`NOTHING`].
    ///
    /// # Safety
    /// As for [`create_count_pipeline`](Self::create_count_pipeline), with a
    /// fragment shader that writes one number.
    pub unsafe fn create_cover_pipeline(
        &mut self,
        vert: &[u32],
        frag: &[u32],
        layout: VkPipelineLayout,
        pass: VkRenderPass,
        again: bool,
    ) -> Result<VkPipeline, GpuError> {
        let desc = ScreenPipelineDesc { vert, frag, layout, render_pass: pass, subpass: 0 };
        // SAFETY: per the contract above; that part of the pass has counts.
        unsafe { self.make_pipeline(&desc, Paints::Counted { again }) }
    }
}
