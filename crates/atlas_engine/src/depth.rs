//! What the engine draws frames with in which something stands ([`Frame::deep`]): the images of samples
//! of a pass with depth, and that pass for frames without land (those with land are the land's, `land.rs`).
//! Nothing of it exists before a frame needs it, and the images, which are the largest there are, go when
//! no frame has needed them for a while.
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

use super::*;
use atlas_gpu::{DepthImages, MaskImages};

/// So many frames without anything that stands, and the images go: about a second. (Whoever looks
/// around comes back to it, and making them takes longer than drawing with them.)
pub(crate) const REST: u64 = 60;
// No frame in flight uses them then.
const _: () = assert!(REST > FRAMES_IN_FLIGHT as u64);

pub(crate) struct DepthLayer {
    /// As large as the target, and in its format.
    pub images: DepthImages,
    /// For frames without land.
    pub pass: VkRenderPass,
    /// One for each image of the target.
    pub framebuffers: [VkFramebuffer; MAX_SWAPCHAIN_IMAGES],
    /// The last frame that needed the images.
    pub last_used: u64,
    /// There was no room for what depth needs of the target's size. Nobody tries that again in every frame.
    pub has_no_room: bool,
}

impl DepthLayer {
    pub const NEW: Self = Self {
        images: DepthImages::NULL,
        pass: VkRenderPass::NULL,
        framebuffers: [VkFramebuffer::NULL; MAX_SWAPCHAIN_IMAGES],
        last_used: 0,
        has_no_room: false,
    };

    /// Makes the images, unless they are there, for a target of this size and format.
    pub fn fit(&mut self, gpu: &mut Gpu, format: u32, width: u32, height: u32) -> Result<(), GpuError> {
        if self.images.color.view.is_null() {
            self.images = gpu.create_depth_images(width, height, format)?;
        }
        Ok(())
    }

    /// Makes the pass for frames without land, unless it is there.
    pub fn make_pass(&mut self, gpu: &mut Gpu, format: u32, end: PassEnd) -> Result<(), GpuError> {
        if self.pass.is_null() {
            self.pass = gpu.create_deep_render_pass(format, end)?;
        }
        Ok(())
    }

    /// Connects its images with those of the target, unless they are. There are images and a pass.
    /// `views` are live, of images of the size and the format that those were made for.
    pub fn connect(&mut self, gpu: &mut Gpu, views: &[VkImageView], width: u32, height: u32) -> Result<(), GpuError> {
        for (framebuffer, view) in self.framebuffers.iter_mut().zip(views).filter(|(framebuffer, _)| framebuffer.is_null()) {
            // SAFETY: the layer's own live pass and images, of the views' size and format, per the
            // contract above.
            *framebuffer = unsafe { gpu.create_deep_framebuffer(self.pass, *view, &MaskImages::NULL, &self.images, width, height)? };
        }
        Ok(())
    }

    /// Destroys what has the target's size. No frame in flight uses it, and nothing else that was made of
    /// the images is left: no framebuffer of the land's.
    pub fn release(&mut self, gpu: &mut Gpu) {
        // SAFETY: the layer's own objects (or null), replaced by null, the framebuffers before the images
        // that they consist of; nothing uses them, per the contract above.
        unsafe {
            for framebuffer in &mut self.framebuffers {
                gpu.destroy_framebuffer(core::mem::replace(framebuffer, VkFramebuffer::NULL));
            }
            gpu.destroy_depth_images(core::mem::replace(&mut self.images, DepthImages::NULL));
        }
    }

    /// Destroys all of it. No frame in flight uses any of it, and no pipeline is left that was made for
    /// the pass.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        self.release(gpu);
        // SAFETY: as in `release`.
        unsafe { gpu.destroy_render_pass(core::mem::replace(&mut self.pass, VkRenderPass::NULL)) };
    }
}
