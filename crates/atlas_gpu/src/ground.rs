//! What the ground is drawn with where it has a surface: a pass whose first part draws how far away that is
//! and nothing else, and whose second part draws the picture and reads that, for the pixel it is at.
//!
//! The depth buffer is of the same kind as the one for what stands (`depth.rs`): 32 bits of float, reversed. It has one
//! sample for each pixel. What is in it is worth nothing outside a pass.

use super::layer::FORGOTTEN;
use super::*;

const FORMAT: u32 = depth::FORMAT;

impl Gpu {
    /// How far away the ground is, for a target of this size, on a device with such a depth buffer
    /// ([`check_depth`](Self::check_depth)).
    pub fn create_ground_image(&mut self, width: u32, height: u32) -> Result<Image, GpuError> {
        self.check_target_size(width, height)?;
        let kind = ImageKind {
            format: FORMAT,
            usage: VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT
                | VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT
                | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT,
            aspect: VK_IMAGE_ASPECT_DEPTH_BIT,
            ..COLOR_IMAGE
        };
        self.check_combination(width, height, &kind)?;
        self.make_image(width, height, &kind, &FORGOTTEN)
    }

    /// A pass in two parts. The first one draws the ground's depth
    /// ([`create_ground_pipeline`](Self::create_ground_pipeline)). The second one draws to a target as the pass of
    /// [`create_color_render_pass`](Self::create_color_render_pass) does, and reads it. Attachments: the target, then
    /// that depth. Both are cleared.
    pub fn create_ground_render_pass(&mut self, format: u32, end: PassEnd) -> Result<VkRenderPass, GpuError> {
        const DRAWN: u32 = VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
        const READ: u32 = VK_IMAGE_LAYOUT_DEPTH_STENCIL_READ_ONLY_OPTIMAL;
        let target = self.target_attachment(format, end, false)?;
        let depth = VkAttachmentDescription { samples: VK_SAMPLE_COUNT_1_BIT, finalLayout: READ, ..depth::attachments(format)[1] };
        let attachments = [target, depth];
        let used = |attachment, layout| VkAttachmentReference { attachment, layout };
        let (color, drawn, read) = (used(0, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL), used(1, DRAWN), used(1, READ));
        let subpasses = [
            VkSubpassDescription {
                pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS,
                pDepthStencilAttachment: &drawn,
                ..VkSubpassDescription::zeroed()
            },
            VkSubpassDescription {
                pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS,
                inputAttachmentCount: 1,
                pInputAttachments: &read,
                colorAttachmentCount: 1,
                pColorAttachments: &color,
                ..VkSubpassDescription::zeroed()
            },
        ];
        const TESTS: u32 = VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT | VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT;
        let [after_the_copy, before_the_copy] = target_dependencies(1, false);
        let dependencies = [
            // Every frame draws to the same depth buffer: the one before must be done with it, that is with drawing
            // and (an earlier stage than the last tests, so it needs no naming) with reading it.
            VkSubpassDependency {
                srcSubpass: VK_SUBPASS_EXTERNAL,
                dstSubpass: 0,
                srcStageMask: TESTS,
                dstStageMask: TESTS,
                srcAccessMask: VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT,
                dstAccessMask: VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_READ_BIT | VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT,
                dependencyFlags: 0,
            },
            // The ground in a pixel is drawn before that pixel is, and before it is given up at the end of the pass, which
            // counts as a write.
            VkSubpassDependency {
                srcSubpass: 0,
                dstSubpass: 1,
                srcStageMask: TESTS,
                dstStageMask: VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT | TESTS,
                srcAccessMask: VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT,
                dstAccessMask: VK_ACCESS_INPUT_ATTACHMENT_READ_BIT | VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT,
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
        // SAFETY: all pointers reference live locals, as many as stated; the target's format was found to be one that
        // can be drawn to, and the other one is asked for by `check_depth`.
        unsafe { self.make_render_pass(&ci) }
    }

    /// # Safety
    /// As for [`create_framebuffer`](Self::create_framebuffer), with a pass of
    /// [`create_ground_render_pass`](Self::create_ground_render_pass) and a live image of
    /// [`create_ground_image`](Self::create_ground_image) made for this size.
    pub unsafe fn create_ground_framebuffer(
        &mut self,
        pass: VkRenderPass,
        target: VkImageView,
        depth: &Image,
        width: u32,
        height: u32,
    ) -> Result<VkFramebuffer, GpuError> {
        // SAFETY: per the contract above.
        unsafe { self.make_framebuffer(pass, &[target, depth.view], width, height) }
    }

    /// Draws how far away the triangles are that `vert` makes, the closest one of each pixel. It shades nothing. Of each
    /// triangle only the side is seen from which its corners go against the clock.
    ///
    /// # Safety
    /// `vert` is a valid program as for [`create_screen_pipeline`](Self::create_screen_pipeline), a vertex shader.
    /// Pass and layout are live objects of this `Gpu`, the pass made by
    /// [`create_ground_render_pass`](Self::create_ground_render_pass).
    pub unsafe fn create_ground_pipeline(
        &mut self,
        vert: &[u32],
        layout: VkPipelineLayout,
        pass: VkRenderPass,
    ) -> Result<VkPipeline, GpuError> {
        let desc = ScreenPipelineDesc { what: &"the ground", vert, frag: &[], layout, render_pass: pass, subpass: 0, deep: false };
        // SAFETY: per the contract above; that part of the pass has depth and no colour.
        unsafe { self.make_pipeline(&desc, Paints::Depth) }
    }

    /// Lets the programs find the heights, and how far away the ground is.
    ///
    /// # Safety
    /// As for [`bind`](Self::bind), with bindings that have room for one image, words of
    /// [`create_mesh_buffer`](Self::create_mesh_buffer) and an image of [`create_ground_image`](Self::create_ground_image).
    pub unsafe fn bind_ground(&self, bindings: &Bindings, words: &HostBuffer, depth: &Image) {
        // SAFETY: per the contract above.
        unsafe { self.bind_images(bindings, words, [depth.view, VkImageView::NULL], VK_IMAGE_LAYOUT_DEPTH_STENCIL_READ_ONLY_OPTIMAL) };
    }
}
