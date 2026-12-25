//! Tables: a few small images of one size that a program fills in a pass of its own, and that other
//! programs read between their texels, in any number of frames after that.
//!
//! A table is filled again in the same place, by whatever frame needs that. All that has to be waited for is
//! said by the pass itself: filling begins when every frame before has read, and reading when it is filled.
//!
//! There can be two of them, for programs that read both at once. The second may come later, while frames
//! that read the first are in flight.

use super::*;

/// The images of a table. (Vulkan promises that a pass can draw to four at once.)
pub const PAGES: usize = 3;
/// So many tables there can be, and so many descriptor sets there are.
const MOST: usize = 2;
/// What a descriptor set leads to.
const ROOM: usize = MOST * PAGES;

/// Four half floats a texel. Vulkan promises that they can be drawn to, and read between texels.
const TEXEL: ImageKind = ImageKind {
    format: VK_FORMAT_R16G16B16A16_SFLOAT,
    usage: VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_SAMPLED_BIT,
    ..COLOR_IMAGE
};

/// See [`Gpu::create_tables`].
#[derive(Clone, Copy, Debug)]
pub struct Tables {
    /// In it each of them is filled: what was there before is lost.
    pub pass: VkRenderPass,
    /// Where each is filled. Null if it is not there.
    pub framebuffers: [VkFramebuffer; MOST],
    /// Descriptor set 3 of programs that read them: at bindings 0 to 2 the images of the first table, and at
    /// 3 to 5 those of the second. The first of these sets is for programs that do not look at a second one:
    /// it leads to the first in both places. The other is of no use before there is a second one.
    pub sets: [VkDescriptorSet; MOST],
    pages: [[Image; PAGES]; MOST],
    size: [u32; 2],
    set_layout: VkDescriptorSetLayout,
    /// For sets that a program does not have: it says that there could be an image, and nobody binds one. Drivers of
    /// Adreno 5xx crash on a set with nothing in it between two others (`docs/DRIVERS.md`). (Were it `set_layout`,
    /// that would be four times six images for one stage, and not every device allows more than 16.)
    vacant: VkDescriptorSetLayout,
    pool: VkDescriptorPool,
    sampler: VkSampler,
}

impl Tables {
    pub const NULL: Self = Self {
        pass: VkRenderPass::NULL,
        framebuffers: [VkFramebuffer::NULL; MOST],
        sets: [VkDescriptorSet::NULL; MOST],
        pages: [[Image::NULL; PAGES]; MOST],
        size: [0; 2],
        set_layout: VkDescriptorSetLayout::NULL,
        vacant: VkDescriptorSetLayout::NULL,
        pool: VkDescriptorPool::NULL,
        sampler: VkSampler::NULL,
    };
}

impl Gpu {
    /// A table of `width` x `height` texels, with nothing in it yet: the first pass that reads it comes after one
    /// that fills it. There is room for another one ([`add_table`](Self::add_table)).
    pub fn create_tables(&mut self, width: u32, height: u32) -> Result<Tables, GpuError> {
        self.check_target_size(width, height)?;
        self.check_combination(width, height, &TEXEL)?;
        let l = self.layer_fns()?;
        let r = self.sampler_fns()?;
        let mut out = Tables { size: [width, height], ..Tables::NULL };
        let made = (|| {
            out.pass = self.create_table_pass()?;
            let ci = VkSamplerCreateInfo {
                magFilter: VK_FILTER_LINEAR,
                minFilter: VK_FILTER_LINEAR,
                addressModeU: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                addressModeV: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                addressModeW: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                ..VkSamplerCreateInfo::new()
            };
            // SAFETY (all blocks): valid device; pointers reference live locals, as many as stated; the handles were
            // just made.
            check("vkCreateSampler", unsafe { (r.vkCreateSampler)(self.device, &ci, null(), &mut out.sampler) })?;
            self.stats.live_objects += 1;
            let bindings: [_; ROOM] = core::array::from_fn(|k| VkDescriptorSetLayoutBinding {
                binding: k as u32,
                descriptorType: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER,
                descriptorCount: 1,
                stageFlags: VK_SHADER_STAGE_FRAGMENT_BIT,
                pImmutableSamplers: null(),
            });
            for (count, layout) in [(ROOM, &mut out.set_layout), (1, &mut out.vacant)] {
                let ci = VkDescriptorSetLayoutCreateInfo {
                    bindingCount: count as u32,
                    pBindings: bindings.as_ptr(),
                    ..VkDescriptorSetLayoutCreateInfo::new()
                };
                check("vkCreateDescriptorSetLayout", unsafe { (l.vkCreateDescriptorSetLayout)(self.device, &ci, null(), layout) })?;
                self.stats.live_objects += 1;
            }
            let room = VkDescriptorPoolSize { r#type: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, descriptorCount: (MOST * ROOM) as u32 };
            let ci = VkDescriptorPoolCreateInfo {
                maxSets: MOST as u32,
                poolSizeCount: 1,
                pPoolSizes: &room,
                ..VkDescriptorPoolCreateInfo::new()
            };
            check("vkCreateDescriptorPool", unsafe { (l.vkCreateDescriptorPool)(self.device, &ci, null(), &mut out.pool) })?;
            self.stats.live_objects += 1;
            let layouts = [out.set_layout; MOST];
            let ai = VkDescriptorSetAllocateInfo {
                descriptorPool: out.pool,
                descriptorSetCount: MOST as u32,
                pSetLayouts: layouts.as_ptr(),
                ..VkDescriptorSetAllocateInfo::new()
            };
            check("vkAllocateDescriptorSets", unsafe { (l.vkAllocateDescriptorSets)(self.device, &ai, out.sets.as_mut_ptr()) })?;
            self.make_table(&l, &mut out, 0)
        })();
        if let Err(e) = made {
            // SAFETY: made above, and nobody knows of them.
            unsafe { self.destroy_tables(out) };
            return Err(e);
        }
        Ok(out)
    }

    /// Makes the second of `tables`, with nothing in it either, if there is none yet. After an error they are as they were.
    ///
    /// # Safety
    /// They came from [`create_tables`](Self::create_tables) of this `Gpu`, and have not been destroyed.
    pub unsafe fn add_table(&mut self, tables: &mut Tables) -> Result<(), GpuError> {
        if !tables.framebuffers[1].is_null() {
            return Ok(());
        }
        let l = self.layer_fns()?;
        let made = self.make_table(&l, tables, 1);
        if made.is_err() {
            for page in core::mem::replace(&mut tables.pages[1], [Image::NULL; PAGES]) {
                // SAFETY: made above (or null). Nobody knows of it: what would lead to it comes last.
                unsafe { self.destroy_image(page) };
            }
        }
        made
    }

    /// The images of table `n` of live ones, and what leads to them. No pass and no set has used any of that.
    fn make_table(&mut self, l: &LayerFns, tables: &mut Tables, n: usize) -> Result<(), GpuError> {
        let [width, height] = tables.size;
        for page in &mut tables.pages[n] {
            *page = self.make_image(width, height, &TEXEL, &[VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT])?;
        }
        let views = tables.pages[n].map(|page| page.view);
        // SAFETY (both blocks): valid device; pointers reference live locals, as many as stated. The views were just
        // made, of the pass's format, and as large as is said here. The set is allocated, and nobody has bound it.
        tables.framebuffers[n] = unsafe { self.make_framebuffer(tables.pass, &views, width, height)? };
        // (The first table is found in both places by the first set.)
        let images: [_; ROOM] = core::array::from_fn(|k| VkDescriptorImageInfo {
            sampler: tables.sampler,
            imageView: tables.pages[n * (k / PAGES)][k % PAGES].view,
            imageLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
        });
        let writes: [_; ROOM] = core::array::from_fn(|k| VkWriteDescriptorSet {
            dstSet: tables.sets[n],
            dstBinding: k as u32,
            descriptorCount: 1,
            descriptorType: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER,
            pImageInfo: &images[k],
            ..VkWriteDescriptorSet::new()
        });
        unsafe { (l.vkUpdateDescriptorSets)(self.device, ROOM as u32, writes.as_ptr(), 0, null()) };
        Ok(())
    }

    fn create_table_pass(&mut self) -> Result<VkRenderPass, GpuError> {
        let page = VkAttachmentDescription {
            flags: 0,
            format: TEXEL.format,
            samples: VK_SAMPLE_COUNT_1_BIT,
            loadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            storeOp: VK_ATTACHMENT_STORE_OP_STORE,
            stencilLoadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            finalLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
        };
        let pages = [page; PAGES];
        let drawn: [_; PAGES] =
            core::array::from_fn(|k| VkAttachmentReference { attachment: k as u32, layout: VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL });
        let subpass = VkSubpassDescription {
            pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS,
            colorAttachmentCount: PAGES as u32,
            pColorAttachments: drawn.as_ptr(),
            ..VkSubpassDescription::zeroed()
        };
        let dependencies = [
            // The frames before have read the table, and one of them has filled it. (That one may not have been read by any
            // since, so what it wrote is named as well.)
            VkSubpassDependency {
                srcSubpass: VK_SUBPASS_EXTERNAL,
                dstSubpass: 0,
                srcStageMask: VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT | VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                dstStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dstAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dependencyFlags: 0,
            },
            // It is read when it is filled.
            VkSubpassDependency {
                srcSubpass: 0,
                dstSubpass: VK_SUBPASS_EXTERNAL,
                srcStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                dstStageMask: VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT,
                srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dstAccessMask: VK_ACCESS_SHADER_READ_BIT,
                dependencyFlags: 0,
            },
        ];
        let ci = VkRenderPassCreateInfo {
            attachmentCount: PAGES as u32,
            pAttachments: pages.as_ptr(),
            subpassCount: 1,
            pSubpasses: &subpass,
            dependencyCount: dependencies.len() as u32,
            pDependencies: dependencies.as_ptr(),
            ..VkRenderPassCreateInfo::new()
        };
        // SAFETY: all pointers reference live locals, as many as stated; every device can draw to that format.
        unsafe { self.make_render_pass(&ci) }
    }

    /// Fills a table: `frag` writes four numbers to each of its images.
    ///
    /// # Safety
    /// As for [`create_screen_pipeline`](Self::create_screen_pipeline), with the pass of [`Tables`].
    pub unsafe fn create_table_pipeline(&mut self, desc: &ScreenPipelineDesc<'_>) -> Result<VkPipeline, GpuError> {
        // SAFETY: per the contract above.
        unsafe { self.make_pipeline(desc, Paints::Pages) }
    }

    /// A layout for programs that read `tables`, with a block of `push_bytes` bytes of push constants for both
    /// stages. `others` are what they have as sets 0 and 1, and `cube` as set 2, if anything.
    ///
    /// # Safety
    /// All of these are live objects of this `Gpu`.
    pub unsafe fn create_table_layout(
        &mut self,
        push_bytes: u32,
        tables: &Tables,
        others: [Option<&Bindings>; 2],
        cube: Option<&Cube>,
    ) -> Result<VkPipelineLayout, GpuError> {
        let [first, second] = others.map(|other| other.map_or(tables.vacant, |other| other.set_layout));
        let sets = [first, second, cube.map_or(tables.vacant, |cube| cube.set_layout), tables.set_layout];
        // SAFETY: per the contract above.
        unsafe { self.make_layout(VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT, push_bytes, &sets) }
    }

    /// # Safety
    /// `tables` came from [`create_tables`](Self::create_tables) of this `Gpu` (or are [`Tables::NULL`]), have not
    /// been destroyed, and no pending command buffer, pipeline or layout uses any of them.
    pub unsafe fn destroy_tables(&mut self, tables: Tables) {
        // SAFETY: per the contract above. What leads to something goes before it; the sets go with their pool.
        unsafe {
            for framebuffer in tables.framebuffers {
                self.destroy_framebuffer(framebuffer);
            }
            self.destroy_render_pass(tables.pass);
            if let Some(l) = self.l {
                if !tables.pool.is_null() {
                    (l.vkDestroyDescriptorPool)(self.device, tables.pool, null());
                    self.stats.live_objects -= 1;
                }
                for layout in [tables.set_layout, tables.vacant].into_iter().filter(|layout| !layout.is_null()) {
                    (l.vkDestroyDescriptorSetLayout)(self.device, layout, null());
                    self.stats.live_objects -= 1;
                }
            }
            if let Some(r) = self.r.filter(|_| !tables.sampler.is_null()) {
                (r.vkDestroySampler)(self.device, tables.sampler, null());
                self.stats.live_objects -= 1;
            }
            for page in tables.pages.into_iter().flatten() {
                self.destroy_image(page);
            }
        }
    }
}
