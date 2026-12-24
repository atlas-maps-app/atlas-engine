//! What the engine has of stars (`atlas_geo::stars`): a copy of them in the GPU's memory, which the
//! globe's program reads to draw some (`atlas_globe::points::emit_stars`). All of it exists only while
//! the engine has stars ([`Engine::set_stars`]).
//!
//! The functions here are for the engine, which owns the one `Gpu` that made all of these objects.
//! What it has to see to is said at each of them.

use super::*;
use atlas_gpu::{Bindings, MaskImages};

pub(crate) struct StarLayer {
    l: LayerFns,
    count: u32,
    words: HostBuffer,
    bindings: Bindings,
    /// How the globe's program finds them, which is in descriptor set 1. In set 0 is the land; without
    /// one the first of these has something there that the program does not ask for. The second is null
    /// while there is no land.
    layouts: [VkPipelineLayout; 2],
}

impl StarLayer {
    /// `land` is live, if there is one.
    pub fn new(gpu: &mut Gpu, stars: &Stars, land: Option<&Bindings>) -> Result<Self, GpuError> {
        let bindings = gpu.create_word_bindings(MAX_PUSH_BYTES as u32)?;
        let mut layer = Self {
            l: *gpu.loaded_layer_fns().expect("the bindings were made with them"),
            count: stars.count() as u32,
            words: HostBuffer::NULL,
            bindings,
            layouts: [VkPipelineLayout::NULL; 2],
        };
        match layer.make(gpu, stars, land) {
            Ok(()) => Ok(layer),
            Err(e) => {
                layer.destroy(gpu);
                Err(e)
            }
        }
    }

    fn make(&mut self, gpu: &mut Gpu, stars: &Stars, land: Option<&Bindings>) -> Result<(), GpuError> {
        self.words = gpu.create_word_buffer(stars.words().as_flattened())?;
        // SAFETY: the layer's own live objects, which nobody knows of yet; the bindings
        // have room for the words alone, and no more is given to them.
        unsafe {
            gpu.bind(&self.bindings, &self.words, &MaskImages::NULL);
            self.layouts[0] = gpu.create_joint_layout(MAX_PUSH_BYTES as u32, &self.bindings, &self.bindings)?;
        }
        land.map_or(Ok(()), |land| self.join(gpu, land))
    }

    /// Makes what the globe's program finds them with when it reads the land, too. There was no land
    /// before ([`part`](Self::part)), and `land` is live.
    pub fn join(&mut self, gpu: &mut Gpu, land: &Bindings) -> Result<(), GpuError> {
        // SAFETY: live objects of this `Gpu`, made with as many push constants.
        self.layouts[1] = unsafe { gpu.create_joint_layout(MAX_PUSH_BYTES as u32, land, &self.bindings)? };
        Ok(())
    }

    /// Destroys that, before the land goes. No frame in flight uses it, and no pipeline is left that
    /// was made for it.
    pub fn part(&mut self, gpu: &mut Gpu) {
        // SAFETY: the layer's own object (or null), replaced by null; nothing uses it, per the
        // contract above.
        unsafe { gpu.destroy_pipeline_layout(core::mem::replace(&mut self.layouts[1], VkPipelineLayout::NULL)) };
    }

    /// What the globe's program is made for, and drawn with, that reads stars and maybe land. With
    /// land there is one.
    pub fn layout(&self, land: bool) -> VkPipelineLayout {
        self.layouts[usize::from(land)]
    }

    /// What the globe's program finds them with, for others that it reads in the same pass.
    pub fn bindings(&self) -> &Bindings {
        &self.bindings
    }

    /// Checks that `packet`, which reads stars, draws no more than there are.
    pub fn check(&self, packet: &DrawPacket) -> Result<(), GpuError> {
        // (The globe has three vertices too, and there is one star at least.)
        if packet.vertex_count > 3 * self.count {
            return Err(GpuError::InvalidArgument("more stars than there are"));
        }
        Ok(())
    }

    /// Lets the programs that are drawn from now on find them.
    ///
    /// # Safety
    /// `cmd` is recording, and `layout` is the one that they were made for.
    pub unsafe fn bind(&self, cmd: VkCommandBuffer, layout: VkPipelineLayout) {
        // SAFETY: per the contract above; the pointer references a live set, which `layout` has
        // room for in this place.
        unsafe { (self.l.vkCmdBindDescriptorSets)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, layout, 1, 1, &self.bindings.set, 0, null()) };
    }

    /// Destroys all of it. No frame in flight uses any of it, and no pipeline is left that was made
    /// for it.
    pub fn destroy(&mut self, gpu: &mut Gpu) {
        self.part(gpu);
        // SAFETY: the layer's own objects (or null), replaced by null; nothing uses them, per the
        // contract above. The set in the bindings, which leads to the buffer, goes first.
        unsafe {
            gpu.destroy_pipeline_layout(core::mem::replace(&mut self.layouts[0], VkPipelineLayout::NULL));
            gpu.destroy_bindings(core::mem::replace(&mut self.bindings, Bindings::NULL));
            gpu.destroy_host_buffer(core::mem::replace(&mut self.words, HostBuffer::NULL));
        }
    }
}
