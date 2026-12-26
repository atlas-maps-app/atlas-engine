//! What layers of the map are drawn with: a buffer of numbers that shaders
//! read, and a pass with a mask.
//!
//! The first part of such a pass counts, for four samples of every pixel, how
//! often areas go around them, and paints the ones that are inside; then other
//! areas can be counted, and painted over them. The mean of a pixel's samples is
//! its mask. If there are lines, too, the second part draws them, to an image of their
//! own with one sample. The last part draws to the target and reads the mask of the
//! pixel it is at, and its lines. All of this happens inside one pass, so that a GPU
//! that draws in tiles can keep it on the chip.

use super::sheets::SHEETS;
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
    /// Two numbers for each pixel, or four, for lines. [`Image::NULL`] if there are none.
    pub lines: Image,
}

/// How many numbers for each pixel the image for lines has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineImage {
    /// There is no such image.
    None,
    Two,
    Four,
}

impl LineImage {
    fn is_there(self) -> bool {
        self != Self::None
    }

    fn format(self) -> u32 {
        if self == Self::Four { VK_FORMAT_R8G8B8A8_UNORM } else { VK_FORMAT_R8G8_UNORM }
    }

    /// Which of them a program writes that draws lines.
    pub(super) fn written(self) -> u32 {
        const TWO: u32 = VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT;
        if self == Self::Four { TWO | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT } else { TWO }
    }
}

impl MaskImages {
    pub const NULL: Self = Self { samples: Image::NULL, counts: Image::NULL, mask: Image::NULL, lines: Image::NULL };
}

/// How the programs of a pass with a mask get at their data: descriptor set 0
/// with a buffer of numbers for vertex shaders (binding 0) and, for fragment
/// shaders, the mask (binding 1, input attachment 0) and lines if there are any
/// (binding 2, input attachment 1), sheets if there are any (bindings 3 and 4, 5 and 6, see [`Sheets`]), and push constants
/// for both. Or, for programs that
/// need no mask, only a buffer, which both of their stages read, and push constants.
#[derive(Clone, Copy, Debug)]
pub struct Bindings {
    pub layout: VkPipelineLayout,
    pub set: VkDescriptorSet,
    pool: VkDescriptorPool,
    pub(super) set_layout: VkDescriptorSetLayout,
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
        Paints::Color | Paints::Most(_) | Paints::Brightest | Paints::Over | Paints::Stands | Paints::Pages => return None,
        // (They have depth, and `depth::state` says what becomes of it.)
        Paints::Ground | Paints::CountsBehind => return None,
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
    pub(super) fn layer_fns(&mut self) -> Result<LayerFns, GpuError> {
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
    /// [`create_bindings`](Self::create_bindings) or
    /// [`create_word_bindings`](Self::create_word_bindings) was called.
    #[inline]
    pub fn loaded_layer_fns(&self) -> Option<&LayerFns> {
        self.l.as_ref()
    }

    /// A buffer with a copy of `words`, for shaders to read.
    pub fn create_word_buffer(&mut self, words: &[u32]) -> Result<HostBuffer, GpuError> {
        let buffer = self.create_word_room(words.len())?;
        // SAFETY: it was just made, and nobody else knows of it yet. They fit.
        unsafe { self.write_words(&buffer, 0, words)? };
        Ok(buffer)
    }

    /// The same for words among which there are numbers of corners that triangles are made of.
    pub fn create_mesh_buffer(&mut self, words: &[u32]) -> Result<HostBuffer, GpuError> {
        let buffer = self.make_word_room(words.len(), VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_INDEX_BUFFER_BIT)?;
        // SAFETY: as above.
        unsafe { self.write_words(&buffer, 0, words)? };
        Ok(buffer)
    }

    /// A buffer with room for so many words that shaders are to read. In the GPU's own memory where the CPU
    /// can write to that. What is in it before somebody writes there is not known.
    pub fn create_word_room(&mut self, count: usize) -> Result<HostBuffer, GpuError> {
        self.make_word_room(count, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT)
    }

    fn make_word_room(&mut self, count: usize, usage: u32) -> Result<HostBuffer, GpuError> {
        let size = (count as u64).saturating_mul(4);
        if size == 0 {
            return Err(GpuError::InvalidArgument("a buffer must not be empty"));
        }
        if size > self.info.max_storage_buffer as u64 {
            return Err(GpuError::InvalidArgument("a buffer larger than shaders can read"));
        }
        self.make_buffer(size, usage, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)
    }

    /// Copies `words` into a buffer, behind `from` others. If there is no room for them it copies none.
    ///
    /// # Safety
    /// The buffer is a live one of [`create_word_room`](Self::create_word_room),
    /// [`create_word_buffer`](Self::create_word_buffer) or [`create_mesh_buffer`](Self::create_mesh_buffer),
    /// and no pending command buffer reads what is there.
    pub unsafe fn write_words(&mut self, buffer: &HostBuffer, from: usize, words: &[u32]) -> Result<(), GpuError> {
        if from.checked_add(words.len()).is_none_or(|end| end as u64 > buffer.size / 4) {
            return Err(GpuError::InvalidArgument("words beyond the end of their buffer"));
        }
        #[cfg(feature = "trace")]
        atlas_vk::trace::order::written(buffer.buffer, from, words.len());
        // SAFETY: `mapped` points to `size` writable bytes, aligned for any use, and these end inside of them.
        // Nobody reads them, per the contract above, and they are not part of `words`: those are the caller's.
        // A submission makes what the host wrote before it visible to the GPU.
        unsafe { core::ptr::copy_nonoverlapping(words.as_ptr(), buffer.mapped.cast::<u32>().add(from), words.len()) };
        Ok(())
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

    /// The images of a mask for a target of this size, with one for `lines` or without.
    pub fn create_mask_images(&mut self, width: u32, height: u32, lines: LineImage) -> Result<MaskImages, GpuError> {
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
            ..COLOR_IMAGE
        };
        let mask = ImageKind { format: VK_FORMAT_R8_UNORM, usage: COLOR | VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT, ..COLOR_IMAGE };
        let line = ImageKind { format: lines.format(), ..mask };
        let mut out = MaskImages::NULL;
        let made = (|| {
            for kind in [&samples, &counts, &mask].into_iter().chain(lines.is_there().then_some(&line)) {
                self.check_combination(width, height, kind)?;
            }
            out.samples = self.make_image(width, height, &samples, &FORGOTTEN)?;
            out.counts = self.make_image(width, height, &counts, &FORGOTTEN)?;
            out.mask = self.make_image(width, height, &mask, &FORGOTTEN)?;
            if lines.is_there() {
                out.lines = self.make_image(width, height, &line, &FORGOTTEN)?;
            }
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
    /// As for [`destroy_image`](Self::destroy_image), for each of them.
    pub unsafe fn destroy_mask_images(&mut self, images: MaskImages) {
        for image in [images.samples, images.counts, images.mask, images.lines] {
            // SAFETY: per the contract above.
            unsafe { self.destroy_image(image) };
        }
    }

    /// A pass in two parts, or with `lines` in three. The first, subpass 0, counts and
    /// covers (see [`create_count_pipeline`](Self::create_count_pipeline) and
    /// [`create_cover_pipeline`](Self::create_cover_pipeline)); then lines are drawn
    /// ([`create_line_pipeline`](Self::create_line_pipeline)); the last one draws to a
    /// target as the pass of [`create_color_render_pass`](Self::create_color_render_pass)
    /// does, and reads the mask and the lines. Attachments: the target, then the images
    /// of a [`MaskImages`] in the order of its fields. All but the mask are cleared.
    pub fn create_masked_render_pass(&mut self, format: u32, end: PassEnd, lines: LineImage) -> Result<VkRenderPass, GpuError> {
        self.make_masked_pass(format, end, lines, false)
    }

    /// `deep`: its last part has depth ([`create_deep_masked_render_pass`](Self::create_deep_masked_render_pass)).
    pub(super) fn make_masked_pass(&mut self, format: u32, end: PassEnd, lines: LineImage, deep: bool) -> Result<VkRenderPass, GpuError> {
        let target = self.target_attachment(format, end, deep)?;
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
        let [color, depth] = depth::attachments(format);
        let mut attachments = [
            target,
            VkAttachmentDescription { loadOp: VK_ATTACHMENT_LOAD_OP_CLEAR, ..passing(VK_FORMAT_R8_UNORM, SAMPLES, PAINTED) },
            VkAttachmentDescription { stencilLoadOp: VK_ATTACHMENT_LOAD_OP_CLEAR, ..passing(self.stencil_format()?, SAMPLES, COUNTED) },
            passing(VK_FORMAT_R8_UNORM, VK_SAMPLE_COUNT_1_BIT, READ),
            VkAttachmentDescription { loadOp: VK_ATTACHMENT_LOAD_OP_CLEAR, ..passing(lines.format(), VK_SAMPLE_COUNT_1_BIT, READ) },
            color,
            depth,
        ];
        let flat = 4 + lines.is_there() as usize;
        attachments[flat..flat + 2].copy_from_slice(&[color, depth]);
        let used = |attachment, layout| VkAttachmentReference { attachment, layout };
        let (samples, counts) = (used(1, PAINTED), used(2, COUNTED));
        let drawn = depth::Drawn::new(deep.then_some(flat as u32));
        let (mask, line, read) = (used(3, PAINTED), used(4, PAINTED), [used(3, READ), used(4, READ)]);
        // The mask is kept while lines are drawn.
        let kept = 3;
        let all = [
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
                colorAttachmentCount: 1,
                pColorAttachments: &line,
                preserveAttachmentCount: 1,
                pPreserveAttachments: &kept,
                ..VkSubpassDescription::zeroed()
            },
            VkSubpassDescription { inputAttachmentCount: 1 + lines.is_there() as u32, pInputAttachments: read.as_ptr(), ..drawn.part() },
        ];
        let without = [all[0], all[2]];
        let subpasses = if lines.is_there() { &all[..] } else { &without };
        let last = subpasses.len() as u32 - 1;
        let [after_the_copy, before_the_copy] = target_dependencies(last, deep);
        const COUNTING: u32 = VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT | VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT;
        const COUNTS: u32 = VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_READ_BIT | VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT;
        let given_to_the_last = |part| VkSubpassDependency {
            srcSubpass: part,
            dstSubpass: last,
            srcStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
            dstStageMask: VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT | VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
            srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
            dstAccessMask: VK_ACCESS_INPUT_ATTACHMENT_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
            dependencyFlags: VK_DEPENDENCY_BY_REGION_BIT,
        };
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
            given_to_the_last(0),
            after_the_copy,
            before_the_copy,
            // The same for the lines: their image is the one of the frame before, too, and
            // theirs are done before they are read.
            VkSubpassDependency {
                srcSubpass: VK_SUBPASS_EXTERNAL,
                dstSubpass: 1,
                srcStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                dstStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dstAccessMask: VK_ACCESS_COLOR_ATTACHMENT_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dependencyFlags: 0,
            },
            given_to_the_last(1),
            // Lines have nothing to do with the mask. But a part may keep an image only if
            // something says that it comes after the one that made it. (Found by the validation
            // layer. Nothing is read or written there, so there is nothing to make visible.)
            VkSubpassDependency {
                srcSubpass: 0,
                dstSubpass: 1,
                srcStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                dstStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                srcAccessMask: 0,
                dstAccessMask: 0,
                dependencyFlags: VK_DEPENDENCY_BY_REGION_BIT,
            },
        ];
        let without_lines = dependencies.len() - 3;
        let ci = VkRenderPassCreateInfo {
            attachmentCount: (flat + if deep { 2 } else { 0 }) as u32,
            pAttachments: attachments.as_ptr(),
            subpassCount: subpasses.len() as u32,
            pSubpasses: subpasses.as_ptr(),
            dependencyCount: if lines.is_there() { dependencies.len() } else { without_lines } as u32,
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
    /// images made for this size, both with lines or both without.
    pub unsafe fn create_masked_framebuffer(
        &mut self,
        pass: VkRenderPass,
        target: VkImageView,
        images: &MaskImages,
        width: u32,
        height: u32,
    ) -> Result<VkFramebuffer, GpuError> {
        let views = [target, images.samples.view, images.counts.view, images.mask.view, images.lines.view];
        let views = if images.lines.view.is_null() { &views[..4] } else { &views };
        // SAFETY: per the contract above.
        unsafe { self.make_framebuffer(pass, views, width, height) }
    }

    /// Room for one buffer and one mask, if wished with `lines` and with `sheets`, and a pipeline layout with
    /// them and a block of `push_bytes` bytes of push constants for both stages.
    pub fn create_bindings(&mut self, push_bytes: u32, lines: LineImage, sheets: [bool; 2]) -> Result<Bindings, GpuError> {
        self.make_bindings(push_bytes, VK_SHADER_STAGE_VERTEX_BIT, 1 + lines.is_there() as u32, sheets)
    }

    /// Room for one buffer that the programs of both stages read, and a pipeline layout with it and
    /// a block of `push_bytes` bytes of push constants for both.
    pub fn create_word_bindings(&mut self, push_bytes: u32) -> Result<Bindings, GpuError> {
        self.make_bindings(push_bytes, VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT, 0, [false; 2])
    }

    /// Room for a buffer that programs of these stages read, for so many images, two at most, and for the first and
    /// the second `sheets` if wished.
    fn make_bindings(&mut self, push_bytes: u32, readers: u32, images: u32, sheets: [bool; 2]) -> Result<Bindings, GpuError> {
        const IMAGE: (u32, u32) = (VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, VK_SHADER_STAGE_FRAGMENT_BIT);
        let sheet = SHEETS.map(|kind| (kind, VK_SHADER_STAGE_FRAGMENT_BIT));
        let kinds = [(VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, readers), IMAGE, IMAGE, sheet[0], sheet[1], sheet[0], sheet[1]];
        let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
        self.check_push_range(stages, push_bytes)?;
        let l = self.layer_fns()?;
        let mut bindings = [0, 1, 2, 3, 4, 5, 6].map(|k| VkDescriptorSetLayoutBinding {
            binding: k as u32,
            descriptorType: kinds[k].0,
            descriptorCount: 1,
            stageFlags: kinds[k].1,
            pImmutableSamplers: null(),
        });
        // The sheets keep their numbers, also where no image is before them.
        let mut count = 1 + images as usize;
        for (number, _) in sheets.iter().enumerate().filter(|(_, is_there)| **is_there) {
            bindings.copy_within(3 + 2 * number..5 + 2 * number, count);
            count += SHEETS.len();
        }
        let of_sheets = sheets.iter().filter(|is_there| **is_there).count() as u32;
        let mut sizes = [(kinds[0].0, 1), (IMAGE.0, images), (SHEETS[0], of_sheets), (SHEETS[1], of_sheets)]
            .map(|(kind, n)| VkDescriptorPoolSize { r#type: kind, descriptorCount: n });
        let of_images = if images == 0 { 1 } else { 2 };
        sizes.copy_within(2.., of_images);
        let kinds_there = of_images + if of_sheets > 0 { SHEETS.len() } else { 0 };
        let mut out = Bindings::NULL;
        let made: Result<(), GpuError> = (|| {
            let ci = VkDescriptorSetLayoutCreateInfo {
                bindingCount: count as u32,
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
                poolSizeCount: kinds_there as u32,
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

    /// A pipeline layout for programs that find what `first` leads to in descriptor set 0 and what
    /// `second` leads to in set 1. What was bound for `first` alone is still bound for them.
    ///
    /// # Safety
    /// Both are live bindings of this `Gpu`, with a block of `push_bytes` bytes of push constants.
    pub unsafe fn create_joint_layout(
        &mut self,
        push_bytes: u32,
        first: &Bindings,
        second: &Bindings,
    ) -> Result<VkPipelineLayout, GpuError> {
        let stages = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
        // SAFETY: per the contract above.
        unsafe { self.make_layout(stages, push_bytes, &[first.set_layout, second.set_layout]) }
    }

    /// Lets the programs find `words` and the mask of `images`, and its lines, as far as there are
    /// any: with [`MaskImages::NULL`] only the words.
    ///
    /// # Safety
    /// All of them are live objects of this `Gpu`, `words` one of
    /// [`create_word_buffer`](Self::create_word_buffer), and no pending command
    /// buffer uses the set. They outlive its use. The bindings have room for a mask, or for
    /// lines, if the images have some.
    pub unsafe fn bind(&self, bindings: &Bindings, words: &HostBuffer, images: &MaskImages) {
        // SAFETY: per the contract above.
        unsafe { self.bind_images(bindings, words, [images.mask.view, images.lines.view], [VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL; 2]) };
    }

    /// # Safety
    /// As for [`bind`](Self::bind), with images that are in `layout` when they are read. The first one that is null, and what
    /// comes after it, is not there.
    pub(super) unsafe fn bind_images(&self, bindings: &Bindings, words: &HostBuffer, images: [VkImageView; 2], layouts: [u32; 2]) {
        let Some(l) = &self.l else { return };
        let buffer = VkDescriptorBufferInfo { buffer: words.buffer, offset: 0, range: VK_WHOLE_SIZE };
        let [first, second] =
            [0, 1].map(|i| VkDescriptorImageInfo { sampler: VkSampler::NULL, imageView: images[i], imageLayout: layouts[i] });
        let write = VkWriteDescriptorSet { dstSet: bindings.set, descriptorCount: 1, ..VkWriteDescriptorSet::new() };
        let writes = [
            VkWriteDescriptorSet { descriptorType: VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, pBufferInfo: &buffer, ..write },
            VkWriteDescriptorSet { dstBinding: 1, descriptorType: VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, pImageInfo: &first, ..write },
            VkWriteDescriptorSet { dstBinding: 2, descriptorType: VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, pImageInfo: &second, ..write },
        ];
        let count = 1 + images.iter().take_while(|view| !view.is_null()).count() as u32;
        // SAFETY: per the contract above; pointers reference live locals.
        unsafe { (l.vkUpdateDescriptorSets)(self.device, count, writes.as_ptr(), 0, null()) };
    }

    /// # Safety
    /// `bindings` came from [`create_bindings`](Self::create_bindings) or
    /// [`create_word_bindings`](Self::create_word_bindings) of this `Gpu` (or is
    /// [`Bindings::NULL`]), has not been destroyed, and no pending command
    /// buffer uses it.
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
        let desc = ScreenPipelineDesc { what: &"what counts areas", vert, frag: &[], layout, render_pass: pass, subpass: 0, deep: false };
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
        let desc = ScreenPipelineDesc { what: &"what paints areas", vert, frag, layout, render_pass: pass, subpass: 0, deep: false };
        // SAFETY: per the contract above; that part of the pass has counts.
        unsafe { self.make_pipeline(&desc, Paints::Counted { again }) }
    }

    /// Draws the triangles that `vert` makes to the image for `lines`, where of the numbers
    /// that `frag` writes for a pixel the most remains, of each.
    ///
    /// # Safety
    /// As for [`create_count_pipeline`](Self::create_count_pipeline), with a pass with
    /// such an image and a fragment shader that writes as many numbers as it has.
    pub unsafe fn create_line_pipeline(
        &mut self,
        vert: &[u32],
        frag: &[u32],
        layout: VkPipelineLayout,
        pass: VkRenderPass,
        lines: LineImage,
    ) -> Result<VkPipeline, GpuError> {
        let desc = ScreenPipelineDesc { what: &"what draws lines", vert, frag, layout, render_pass: pass, subpass: 1, deep: false };
        // SAFETY: per the contract above.
        unsafe { self.make_pipeline(&desc, Paints::Most(lines)) }
    }

    /// Draws the triangles that the vertex shader makes over what is there. The fragment shader
    /// writes a colour, already multiplied with its fourth number, which says how much of what is
    /// there it hides.
    ///
    /// # Safety
    /// As for [`create_screen_pipeline`](Self::create_screen_pipeline).
    pub unsafe fn create_over_pipeline(&mut self, desc: &ScreenPipelineDesc<'_>) -> Result<VkPipeline, GpuError> {
        // SAFETY: per the contract above.
        unsafe { self.make_pipeline(desc, Paints::Over) }
    }
}
