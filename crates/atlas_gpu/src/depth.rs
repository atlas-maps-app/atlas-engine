//! What things are drawn with that stand, and hide what is behind them: a pass whose last part has a
//! depth buffer.
//!
//! In that part every pixel has four samples of colour and of depth, and the target gets the mean of
//! the colours. Nothing of the samples is worth anything once the pass is over, so a GPU that draws
//! in tiles never needs memory for them. Depth is reversed: 1 is close to the viewer, and 0 is
//! infinitely far away. So the fine steps that a float has near 0 are where distances are large.
//! What is drawn without a depth of its own (the globe, which covers the screen) lies at 0, behind
//! everything that stands.

use super::layer::{FORGOTTEN, SAMPLES};
use super::*;

/// The one format that is asked for. Vulkan promises it or one of 24 bits, whose steps are all
/// alike. Reversed, and where a picture begins 10 cm before the viewer (`atlas_frame::NEAR`), those would be
/// 15 m at 5 km.
pub(super) const FORMAT: u32 = VK_FORMAT_D32_SFLOAT;

/// The images of the part with depth: as large as the target, with four samples. What is in them is
/// worth nothing outside a pass.
#[derive(Clone, Copy, Debug)]
pub struct DepthImages {
    /// What is drawn on each sample, in the target's format.
    pub color: Image,
    /// How far away that is.
    pub depth: Image,
}

impl DepthImages {
    pub const NULL: Self = Self { color: Image::NULL, depth: Image::NULL };
}

/// What the last part of a pass draws to: the target, which is the pass's first image, or two images
/// of samples, of which the target gets the mean.
pub(super) struct Drawn {
    target: VkAttachmentReference,
    /// Colour and depth.
    samples: Option<[VkAttachmentReference; 2]>,
}

impl Drawn {
    /// `samples`: the number of the first of the two in the pass, if it has some.
    pub fn new(samples: Option<u32>) -> Self {
        const COLOR: u32 = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
        const DEPTH: u32 = VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
        let used = |attachment, layout| VkAttachmentReference { attachment, layout };
        Self { target: used(0, COLOR), samples: samples.map(|first| [used(first, COLOR), used(first + 1, DEPTH)]) }
    }

    /// A part of a pass that draws there. It points to what is in here.
    pub fn part(&self) -> VkSubpassDescription {
        let flat = VkSubpassDescription {
            pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS,
            colorAttachmentCount: 1,
            pColorAttachments: &self.target,
            ..VkSubpassDescription::zeroed()
        };
        match &self.samples {
            None => flat,
            Some([color, depth]) => {
                VkSubpassDescription { pColorAttachments: color, pResolveAttachments: &self.target, pDepthStencilAttachment: depth, ..flat }
            }
        }
    }
}

/// The images of samples as a pass sees them: cleared before the last part, and forgotten after it.
pub(super) fn attachments(format: u32) -> [VkAttachmentDescription; 2] {
    let passing = |format, layout| VkAttachmentDescription {
        flags: 0,
        format,
        samples: SAMPLES,
        loadOp: VK_ATTACHMENT_LOAD_OP_CLEAR,
        storeOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
        stencilLoadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
        stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
        initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
        finalLayout: layout,
    };
    [passing(format, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL), passing(FORMAT, VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL)]
}

/// What a pipeline does with depth. What stands is drawn where nothing is closer. All that has no depth of
/// its own is infinitely far away, and drawn where nothing stands; but names are written over everything.
pub(super) fn state(paints: Paints) -> VkPipelineDepthStencilStateCreateInfo {
    let is_behind = paints != Paints::Over;
    let hides = matches!(paints, Paints::Stands | Paints::Ground);
    if paints == Paints::CountsBehind {
        // What is closer than the ground leaves the count alone. What is as close as it counts: so the ground's own triangles do in
        // each pixel when they are drawn once more, and that is as much as counting can cost there.
        let counts = |op| VkStencilOpState {
            failOp: VK_STENCIL_OP_KEEP,
            passOp: VK_STENCIL_OP_KEEP,
            depthFailOp: op,
            compareOp: VK_COMPARE_OP_ALWAYS,
            compareMask: 0xff,
            writeMask: 0xff,
            reference: 0,
        };
        return VkPipelineDepthStencilStateCreateInfo {
            depthTestEnable: VK_TRUE,
            depthWriteEnable: 0,
            depthCompareOp: VK_COMPARE_OP_GREATER,
            stencilTestEnable: VK_TRUE,
            front: counts(VK_STENCIL_OP_INCREMENT_AND_WRAP),
            back: counts(VK_STENCIL_OP_DECREMENT_AND_WRAP),
            ..VkPipelineDepthStencilStateCreateInfo::new()
        };
    }
    VkPipelineDepthStencilStateCreateInfo {
        depthTestEnable: is_behind as VkBool32,
        depthWriteEnable: hides as VkBool32,
        depthCompareOp: if is_behind { VK_COMPARE_OP_GREATER_OR_EQUAL } else { VK_COMPARE_OP_ALWAYS },
        ..VkPipelineDepthStencilStateCreateInfo::new()
    }
}

impl Gpu {
    /// Fails unless this device can draw to the depth buffer that all of this takes. (With four samples it
    /// can then: Vulkan promises that.)
    pub fn check_depth(&self) -> Result<(), GpuError> {
        self.check_depth_format(FORMAT)
    }

    /// The same for one format or another.
    pub(super) fn check_depth_format(&self, format: u32) -> Result<(), GpuError> {
        let mut props = VkFormatProperties::zeroed();
        // SAFETY: valid physical device, a valid format and an out-pointer.
        unsafe { (self.i.vkGetPhysicalDeviceFormatProperties)(self.physical, format, &mut props) };
        let able = props.optimalTilingFeatures & VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT != 0;
        if able { Ok(()) } else { Err(GpuError::UnsupportedFormat(format)) }
    }

    /// The images of samples for a target of this size and format, on a device with such a depth buffer
    /// ([`check_depth`](Self::check_depth)).
    pub fn create_depth_images(&mut self, width: u32, height: u32, format: u32) -> Result<DepthImages, GpuError> {
        self.check_target_size(width, height)?;
        if !self.can_render_to(format) {
            return Err(GpuError::UnsupportedFormat(format));
        }
        let color = ImageKind {
            format,
            usage: VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT,
            samples: SAMPLES,
            ..COLOR_IMAGE
        };
        let depth = ImageKind {
            format: FORMAT,
            usage: VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT,
            aspect: VK_IMAGE_ASPECT_DEPTH_BIT,
            ..color
        };
        for kind in [&color, &depth] {
            self.check_combination(width, height, kind)?;
        }
        let color = self.make_image(width, height, &color, &FORGOTTEN)?;
        match self.make_image(width, height, &depth, &FORGOTTEN) {
            Ok(depth) => Ok(DepthImages { color, depth }),
            Err(e) => {
                // SAFETY: made above, and nobody knows of it.
                unsafe { self.destroy_image(color) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// As for [`destroy_image`](Self::destroy_image), for each of them.
    pub unsafe fn destroy_depth_images(&mut self, images: DepthImages) {
        for image in [images.color, images.depth] {
            // SAFETY: per the contract above.
            unsafe { self.destroy_image(image) };
        }
    }

    /// The pass of [`create_color_render_pass`](Self::create_color_render_pass) with depth. Its images:
    /// the target, then those of [`DepthImages`] in the order of its fields. They are cleared, and the
    /// target is not.
    pub fn create_deep_render_pass(&mut self, format: u32, end: PassEnd) -> Result<VkRenderPass, GpuError> {
        self.make_color_pass(format, end, true)
    }

    /// The same for the pass of [`create_masked_render_pass`](Self::create_masked_render_pass): its last
    /// part has depth, and those images come after the others.
    pub fn create_deep_masked_render_pass(&mut self, format: u32, end: PassEnd, lines: LineImage) -> Result<VkRenderPass, GpuError> {
        self.make_masked_pass(format, end, lines, true)
    }

    /// # Safety
    /// As for [`create_framebuffer`](Self::create_framebuffer), with live images of samples made for this
    /// size and the pass's format. The pass is one of
    /// [`create_deep_render_pass`](Self::create_deep_render_pass), and `mask` is [`MaskImages::NULL`]; or one
    /// of [`create_deep_masked_render_pass`](Self::create_deep_masked_render_pass), and `mask` is as for
    /// [`create_masked_framebuffer`](Self::create_masked_framebuffer).
    pub unsafe fn create_deep_framebuffer(
        &mut self,
        pass: VkRenderPass,
        target: VkImageView,
        mask: &MaskImages,
        images: &DepthImages,
        width: u32,
        height: u32,
    ) -> Result<VkFramebuffer, GpuError> {
        let all = [target, mask.samples.view, mask.counts.view, mask.mask.view, mask.lines.view, images.color.view, images.depth.view];
        let mut views = [VkImageView::NULL; 7];
        let mut count = 0;
        for view in all.into_iter().filter(|view| !view.is_null()) {
            views[count] = view;
            count += 1;
        }
        // SAFETY: per the contract above.
        unsafe { self.make_framebuffer(pass, &views[..count], width, height) }
    }

    /// Draws the triangles that the vertex shader makes where nothing is closer, and hides what is
    /// farther away. Of each only the side is seen from which its corners go against the clock.
    ///
    /// # Safety
    /// As for [`create_screen_pipeline`](Self::create_screen_pipeline).
    pub unsafe fn create_standing_pipeline(&mut self, desc: &ScreenPipelineDesc<'_>) -> Result<VkPipeline, GpuError> {
        if !desc.deep {
            return Err(GpuError::InvalidArgument("nothing can stand in a pass without depth"));
        }
        // SAFETY: per the contract above.
        unsafe { self.make_pipeline(desc, Paints::Stands) }
    }
}
