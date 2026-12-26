//! A picture that a pass draws and the next one reads between its pixels: the world, drawn smaller than
//! the target and enlarged (`docs/parts/pace.md`).
//!
//! How it is read, and by whom, is made once. The image has a size, and comes and goes with whatever else has
//! one. A pass draws to a corner of it, as large as it likes: another size needs no other object.

use super::*;

/// See [`Gpu::create_picture`].
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    /// Null while it has no size.
    pub image: Image,
    /// For programs that read it, at binding 0 of descriptor set 0, and that have [`PUSH_BYTES`](Self::PUSH_BYTES)
    /// bytes of push constants in the vertex stage.
    pub layout: VkPipelineLayout,
    /// Leads to the image, while there is one.
    pub set: VkDescriptorSet,
    format: u32,
    pool: VkDescriptorPool,
    set_layout: VkDescriptorSetLayout,
    sampler: VkSampler,
}

impl Picture {
    pub const NULL: Self = Self {
        image: Image::NULL,
        layout: VkPipelineLayout::NULL,
        set: VkDescriptorSet::NULL,
        format: VK_FORMAT_UNDEFINED,
        pool: VkDescriptorPool::NULL,
        set_layout: VkDescriptorSetLayout::NULL,
        sampler: VkSampler::NULL,
    };
    pub const PUSH_BYTES: u32 = 16;
    /// (Tests copy it, to look at what was drawn. No program that ships can.)
    const USAGE: u32 = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT
        | VK_IMAGE_USAGE_SAMPLED_BIT
        | if cfg!(feature = "trace") { VK_IMAGE_USAGE_TRANSFER_SRC_BIT } else { 0 };
}

impl Gpu {
    /// All of a picture of this format but its image ([`give_image`](Self::give_image)).
    pub fn create_picture(&mut self, format: u32) -> Result<Picture, GpuError> {
        if !known_format(format) {
            return Err(GpuError::UnsupportedFormat(format));
        }
        let mut props = VkFormatProperties::zeroed();
        // SAFETY: valid physical device, a valid format and an out-pointer.
        unsafe { (self.i.vkGetPhysicalDeviceFormatProperties)(self.physical, format, &mut props) };
        // (Vulkan promises it for all formats of this engine but one, as in `can_render_to`.)
        const READ: u32 = VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT | VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT;
        if props.optimalTilingFeatures & READ != READ {
            return Err(GpuError::UnsupportedFormat(format));
        }
        let l = self.layer_fns()?;
        let r = self.sampler_fns()?;
        let mut out = Picture { format, ..Picture::NULL };
        let made = (|| {
            const KIND: u32 = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER;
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
            let binding = VkDescriptorSetLayoutBinding {
                binding: 0,
                descriptorType: KIND,
                descriptorCount: 1,
                stageFlags: VK_SHADER_STAGE_FRAGMENT_BIT,
                pImmutableSamplers: null(),
            };
            let ci = VkDescriptorSetLayoutCreateInfo { bindingCount: 1, pBindings: &binding, ..VkDescriptorSetLayoutCreateInfo::new() };
            check("vkCreateDescriptorSetLayout", unsafe {
                (l.vkCreateDescriptorSetLayout)(self.device, &ci, null(), &mut out.set_layout)
            })?;
            self.stats.live_objects += 1;
            let size = VkDescriptorPoolSize { r#type: KIND, descriptorCount: 1 };
            let ci = VkDescriptorPoolCreateInfo { maxSets: 1, poolSizeCount: 1, pPoolSizes: &size, ..VkDescriptorPoolCreateInfo::new() };
            check("vkCreateDescriptorPool", unsafe { (l.vkCreateDescriptorPool)(self.device, &ci, null(), &mut out.pool) })?;
            self.stats.live_objects += 1;
            let ai = VkDescriptorSetAllocateInfo {
                descriptorPool: out.pool,
                descriptorSetCount: 1,
                pSetLayouts: &out.set_layout,
                ..VkDescriptorSetAllocateInfo::new()
            };
            check("vkAllocateDescriptorSets", unsafe { (l.vkAllocateDescriptorSets)(self.device, &ai, &mut out.set) })?;
            out.layout = unsafe { self.make_layout(VK_SHADER_STAGE_VERTEX_BIT, Picture::PUSH_BYTES, &[out.set_layout])? };
            Ok(())
        })();
        if let Err(e) = made {
            // SAFETY: made above, and nobody knows of them.
            unsafe { self.destroy_picture(out) };
            return Err(e);
        }
        Ok(out)
    }

    /// Gives `picture` an image of this size. After an error it has none.
    ///
    /// # Safety
    /// It came from [`create_picture`](Self::create_picture) of this `Gpu` and has not been destroyed. It has no
    /// image, and no pending command buffer uses its set.
    pub unsafe fn give_image(&mut self, picture: &mut Picture, width: u32, height: u32) -> Result<(), GpuError> {
        let l = self.layer_fns()?;
        picture.image = self.create_image(width, height, picture.format, Picture::USAGE)?;
        let image = VkDescriptorImageInfo {
            sampler: picture.sampler,
            imageView: picture.image.view,
            imageLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
        };
        let write = VkWriteDescriptorSet {
            dstSet: picture.set,
            dstBinding: 0,
            descriptorCount: 1,
            descriptorType: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER,
            pImageInfo: &image,
            ..VkWriteDescriptorSet::new()
        };
        // SAFETY: valid device; the pointers reference live locals, and those a view and a sampler that are live. Nobody
        // uses the set, per the contract above.
        unsafe { (l.vkUpdateDescriptorSets)(self.device, 1, &write, 0, null()) };
        Ok(())
    }

    /// Hands a picture from the pass that has drawn it, and left it as [`PassEnd::Drawn`], to a program that reads it.
    ///
    /// The next frame draws over it. It waits for this one's reading without any more being said: its pass begins
    /// after the last stage of the one before, and reading is an earlier stage.
    ///
    /// # Safety
    /// `cmd` is recording outside of a pass, and `picture` has an image.
    pub unsafe fn record_drawn(&self, cmd: VkCommandBuffer, picture: &Picture) {
        let barrier = VkImageMemoryBarrier {
            srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
            dstAccessMask: VK_ACCESS_SHADER_READ_BIT,
            oldLayout: VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
            newLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
            srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
            dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
            image: picture.image.image,
            subresourceRange: VkImageSubresourceRange {
                aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                baseMipLevel: 0,
                levelCount: 1,
                baseArrayLayer: 0,
                layerCount: 1,
            },
            ..VkImageMemoryBarrier::new()
        };
        let (drawn, read) = (VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT);
        // SAFETY: per the contract above; the pointer references a live local.
        unsafe { (self.d.vkCmdPipelineBarrier)(cmd, drawn, read, 0, 0, null(), 0, null(), 1, &barrier) };
    }

    /// # Safety
    /// `picture` came from [`create_picture`](Self::create_picture) of this `Gpu` (or is [`Picture::NULL`]), has not
    /// been destroyed, and no pending command buffer or pipeline uses any of it.
    pub unsafe fn destroy_picture(&mut self, picture: Picture) {
        // SAFETY: per the contract above. What leads to something goes before it; the set goes with its pool.
        unsafe {
            self.destroy_pipeline_layout(picture.layout);
            if let Some(l) = self.l {
                if !picture.pool.is_null() {
                    (l.vkDestroyDescriptorPool)(self.device, picture.pool, null());
                    self.stats.live_objects -= 1;
                }
                if !picture.set_layout.is_null() {
                    (l.vkDestroyDescriptorSetLayout)(self.device, picture.set_layout, null());
                    self.stats.live_objects -= 1;
                }
            }
            if let Some(r) = self.r.filter(|_| !picture.sampler.is_null()) {
                (r.vkDestroySampler)(self.device, picture.sampler, null());
                self.stats.live_objects -= 1;
            }
            self.destroy_image(picture.image);
        }
    }
}
