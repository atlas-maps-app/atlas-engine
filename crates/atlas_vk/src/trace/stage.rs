//! A driver that does nothing, for calls that no engine should make (`trace`
//! feature, tests only).
//!
//! The order watch ([`order`]) is fed by functions that stand between the
//! engine and the driver. A correct engine never gives them anything to
//! complain about, so it cannot show that they would. On a [`Stage`] the calls
//! are made one by one, in whatever order a test wants: they go through the
//! same functions, and end in commands that report success and touch nothing.
//!
//! That is also why every method is safe although it takes any number for a
//! handle: nobody looks behind it.

use super::super::*;
use super::order;
use alloc::{vec, vec::Vec};
use core::ffi::c_void;
use core::ptr::null;
use core::sync::atomic::{AtomicU64, Ordering};

/// Handles a stage can use: it numbers them from 1.
const HANDLES: u64 = 1000;

/// What the next command that returns a handle or an image index returns.
static NEXT: AtomicU64 = AtomicU64::new(0);
/// Handles used up by the stages so far. (No handle is null.)
static USED: AtomicU64 = AtomicU64::new(HANDLES);

/// One part of a pass: which of its images it reads, draws to, puts samples together in (as many as it
/// draws to, or none), tests against, and keeps.
#[derive(Clone, Default)]
pub struct Part {
    pub reads: Vec<u32>,
    pub draws: Vec<u32>,
    pub together: Vec<u32>,
    pub depth: Option<u32>,
    pub keeps: Vec<u32>,
    pub flags: u32,
}

/// See the module documentation.
pub struct Stage {
    d: DeviceFns,
    w: SwapchainFns,
    l: LayerFns,
    r: SamplerFns,
    /// Added to the handles given, so that no two stages share one.
    base: u64,
}

impl Default for Stage {
    fn default() -> Self {
        Self::new()
    }
}

impl Stage {
    /// Sets the stage, with one queue (1) on one device (1).
    ///
    /// # Panics
    /// If an engine has been running in this process: the watch would pass the
    /// calls on to its driver. (Nor can one be started afterwards.)
    pub fn new() -> Self {
        // SAFETY: every entry is replaced below or `not_played`, which never
        // returns, whatever it is called with. `traced` panics if the process
        // has another driver.
        let (d, w, l, r) = unsafe {
            let d = DeviceFns::load(|_| not_played as *const c_void).expect("all there");
            let l = LayerFns::load(|_| not_played as *const c_void).expect("all there");
            let d = DeviceFns {
                vkGetDeviceQueue: get_device_queue,
                vkDeviceWaitIdle: device_wait_idle,
                vkAllocateCommandBuffers: allocate_command_buffers,
                vkCreateFramebuffer: create_framebuffer,
                vkCreateImage: create_image,
                vkCreateImageView: create_image_view,
                vkCreateBuffer: create_buffer,
                vkCreateRenderPass: create_render_pass,
                vkCreateGraphicsPipelines: create_graphics_pipelines,
                vkAllocateMemory: allocate_memory,
                vkBindImageMemory: bind_image_memory,
                vkBindBufferMemory: bind_buffer_memory,
                vkBeginCommandBuffer: begin_command_buffer,
                vkEndCommandBuffer: end_command_buffer,
                vkCmdBeginRenderPass: cmd_begin_render_pass,
                vkCmdBindPipeline: cmd_bind_pipeline,
                vkCmdDraw: cmd_draw,
                vkCmdCopyImageToBuffer: cmd_copy_image_to_buffer,
                vkQueueSubmit: queue_submit,
                vkWaitForFences: wait_for_fences,
                vkResetFences: reset_fences,
                vkDestroyFence: destroy,
                vkDestroySemaphore: destroy,
                vkDestroyPipeline: destroy,
                vkDestroyFramebuffer: destroy,
                vkDestroyRenderPass: destroy,
                vkDestroyBuffer: destroy,
                vkDestroyImage: destroy,
                vkDestroyImageView: destroy,
                vkDestroyCommandPool: destroy,
                vkFreeMemory: destroy,
                ..d
            };
            let w = SwapchainFns {
                vkAcquireNextImageKHR: acquire_next_image,
                vkQueuePresentKHR: queue_present,
                vkCreateSwapchainKHR: create_swapchain,
                vkGetSwapchainImagesKHR: get_swapchain_images,
                vkDestroySwapchainKHR: destroy,
            };
            let l = LayerFns {
                vkCreateDescriptorPool: create_descriptor_pool,
                vkAllocateDescriptorSets: allocate_descriptor_sets,
                vkUpdateDescriptorSets: update_descriptor_sets,
                vkCmdBindDescriptorSets: cmd_bind_descriptor_sets,
                vkCmdNextSubpass: cmd_next_subpass,
                vkCmdBindIndexBuffer: cmd_bind_index_buffer,
                vkCmdDrawIndexed: cmd_draw_indexed,
                vkDestroyDescriptorPool: destroy,
                ..l
            };
            let r =
                SamplerFns { vkCreateSampler: create_sampler, vkDestroySampler: destroy, vkCmdCopyBufferToImage: cmd_copy_buffer_to_image };
            (order::device(d.traced()), order::swapchain(w.traced()), order::layers(l.traced()), order::samplers(r.traced()))
        };
        let stage = Self { d, w, l, r, base: USED.fetch_add(HANDLES, Ordering::Relaxed) };
        NEXT.store(stage.number(1), Ordering::Relaxed);
        let mut queue = VkQueue::NULL;
        // SAFETY (this block and all below): the commands are those above, which
        // look at no handle; pointers are to locals, as many as stated.
        unsafe { (stage.d.vkGetDeviceQueue)(stage.device(), 0, 0, &mut queue) };
        stage
    }

    fn number(&self, handle: u64) -> u64 {
        assert!((1..HANDLES).contains(&handle), "a stage numbers its handles from 1 to {}", HANDLES - 1);
        self.base + handle
    }
    fn pointer(&self, handle: u64) -> *mut c_void {
        self.number(handle) as *mut c_void
    }
    fn device(&self) -> VkDevice {
        VkDevice(self.pointer(1))
    }
    fn queue(&self) -> VkQueue {
        VkQueue(self.pointer(1))
    }

    pub fn wait_idle(&self) -> VkResult {
        unsafe { (self.d.vkDeviceWaitIdle)(self.device()) }
    }

    /// One command buffer from `pool`.
    pub fn allocate(&self, pool: u64, command: u64) -> VkResult {
        NEXT.store(self.number(command), Ordering::Relaxed);
        let info = VkCommandBufferAllocateInfo {
            commandPool: VkCommandPool(self.number(pool)),
            commandBufferCount: 1,
            ..VkCommandBufferAllocateInfo::new()
        };
        let mut out = VkCommandBuffer::NULL;
        unsafe { (self.d.vkAllocateCommandBuffers)(self.device(), &info, &mut out) }
    }

    /// Without a size: whatever is behind `view`, it fits.
    pub fn create_framebuffer(&self, framebuffer: u64, view: u64) -> VkResult {
        self.create_framebuffer_of(framebuffer, &[view], [0, 0])
    }

    /// Likewise, and for this pass.
    pub fn create_framebuffer_for(&self, framebuffer: u64, render_pass: u64, view: u64) -> VkResult {
        self.framebuffer(framebuffer, VkRenderPass(self.number(render_pass)), &[view], [0, 0])
    }

    pub fn create_framebuffer_of(&self, framebuffer: u64, views: &[u64], size: [u32; 2]) -> VkResult {
        self.framebuffer(framebuffer, VkRenderPass::NULL, views, size)
    }

    fn framebuffer(&self, framebuffer: u64, renderPass: VkRenderPass, views: &[u64], [width, height]: [u32; 2]) -> VkResult {
        NEXT.store(self.number(framebuffer), Ordering::Relaxed);
        let views: Vec<VkImageView> = views.iter().map(|view| VkImageView(self.number(*view))).collect();
        let (attachmentCount, pAttachments) = (views.len() as u32, views.as_ptr());
        let info = VkFramebufferCreateInfo { renderPass, attachmentCount, pAttachments, width, height, ..VkFramebufferCreateInfo::new() };
        let mut out = VkFramebuffer::NULL;
        unsafe { (self.d.vkCreateFramebuffer)(self.device(), &info, null(), &mut out) }
    }

    pub fn create_image(&self, image: u64, [width, height]: [u32; 2]) -> VkResult {
        NEXT.store(self.number(image), Ordering::Relaxed);
        let info = VkImageCreateInfo { extent: VkExtent3D { width, height, depth: 1 }, ..VkImageCreateInfo::new() };
        let mut out = VkImage::NULL;
        unsafe { (self.d.vkCreateImage)(self.device(), &info, null(), &mut out) }
    }

    pub fn create_image_view(&self, view: u64, image: u64) -> VkResult {
        NEXT.store(self.number(view), Ordering::Relaxed);
        let info = VkImageViewCreateInfo { image: VkImage(self.number(image)), ..VkImageViewCreateInfo::new() };
        let mut out = VkImageView::NULL;
        unsafe { (self.d.vkCreateImageView)(self.device(), &info, null(), &mut out) }
    }

    pub fn create_buffer(&self, buffer: u64) -> VkResult {
        NEXT.store(self.number(buffer), Ordering::Relaxed);
        let (info, mut out) = (VkBufferCreateInfo::new(), VkBuffer::NULL);
        unsafe { (self.d.vkCreateBuffer)(self.device(), &info, null(), &mut out) }
    }

    /// Of nothing.
    pub fn create_render_pass(&self, render_pass: u64) -> VkResult {
        self.create_render_pass_of(render_pass, &[], &[], &[])
    }

    pub fn create_render_pass_of(
        &self,
        render_pass: u64,
        images: &[VkAttachmentDescription],
        parts: &[Part],
        order: &[VkSubpassDependency],
    ) -> VkResult {
        NEXT.store(self.number(render_pass), Ordering::Relaxed);
        let some = |images: &[u32]| images.iter().map(|&attachment| VkAttachmentReference { attachment, layout: 0 }).collect::<Vec<_>>();
        let all: Vec<_> = parts.iter().map(|p| [some(&p.reads), some(&p.draws), some(&p.together), some(p.depth.as_slice())]).collect();
        let behind = |images: &Vec<VkAttachmentReference>| if images.is_empty() { null() } else { images.as_ptr() };
        let of = |(part, [reads, draws, together, depth]): (&Part, &[Vec<VkAttachmentReference>; 4])| VkSubpassDescription {
            flags: part.flags,
            inputAttachmentCount: reads.len() as u32,
            pInputAttachments: behind(reads),
            colorAttachmentCount: draws.len() as u32,
            pColorAttachments: behind(draws),
            pResolveAttachments: behind(together),
            pDepthStencilAttachment: behind(depth),
            preserveAttachmentCount: part.keeps.len() as u32,
            pPreserveAttachments: part.keeps.as_ptr(),
            ..VkSubpassDescription::zeroed()
        };
        assert!(parts.iter().all(|part| [0, part.draws.len()].contains(&part.together.len())), "as many, or none");
        let parts: Vec<VkSubpassDescription> = parts.iter().zip(&all).map(of).collect();
        let info = VkRenderPassCreateInfo {
            attachmentCount: images.len() as u32,
            pAttachments: images.as_ptr(),
            subpassCount: parts.len() as u32,
            pSubpasses: parts.as_ptr(),
            dependencyCount: order.len() as u32,
            pDependencies: order.as_ptr(),
            ..VkRenderPassCreateInfo::new()
        };
        let mut out = VkRenderPass::NULL;
        unsafe { (self.d.vkCreateRenderPass)(self.device(), &info, null(), &mut out) }
    }

    /// For no pass that anybody has made.
    pub fn create_pipeline(&self, pipeline: u64) -> VkResult {
        self.create_pipelines(pipeline, &[(VkRenderPass::NULL, 0)])
    }

    /// As many as there are parts of passes to make them for, `first` and the next ones.
    pub fn create_pipelines_for(&self, first: u64, parts: &[(u64, u32)]) -> VkResult {
        let parts: Vec<_> = parts.iter().map(|(pass, part)| (VkRenderPass(self.number(*pass)), *part)).collect();
        self.create_pipelines(first, &parts)
    }

    fn create_pipelines(&self, first: u64, parts: &[(VkRenderPass, u32)]) -> VkResult {
        NEXT.store(self.number(first), Ordering::Relaxed);
        let of = |&(renderPass, subpass)| VkGraphicsPipelineCreateInfo { renderPass, subpass, ..VkGraphicsPipelineCreateInfo::new() };
        let infos: Vec<VkGraphicsPipelineCreateInfo> = parts.iter().map(of).collect();
        let mut out = vec![VkPipeline::NULL; infos.len()];
        let (count, infos) = (infos.len() as u32, infos.as_ptr());
        unsafe { (self.d.vkCreateGraphicsPipelines)(self.device(), VkPipelineCache::NULL, count, infos, null(), out.as_mut_ptr()) }
    }

    pub fn create_descriptor_pool(&self, pool: u64) -> VkResult {
        NEXT.store(self.number(pool), Ordering::Relaxed);
        let (info, mut out) = (VkDescriptorPoolCreateInfo::new(), VkDescriptorPool::NULL);
        unsafe { (self.l.vkCreateDescriptorPool)(self.device(), &info, null(), &mut out) }
    }

    pub fn allocate_memory(&self, memory: u64) -> VkResult {
        NEXT.store(self.number(memory), Ordering::Relaxed);
        let (info, mut out) = (VkMemoryAllocateInfo::new(), VkDeviceMemory::NULL);
        unsafe { (self.d.vkAllocateMemory)(self.device(), &info, null(), &mut out) }
    }

    pub fn bind_image(&self, image: u64, memory: u64) -> VkResult {
        let (image, memory) = (VkImage(self.number(image)), VkDeviceMemory(self.number(memory)));
        unsafe { (self.d.vkBindImageMemory)(self.device(), image, memory, 0) }
    }

    pub fn bind_buffer(&self, buffer: u64, memory: u64) -> VkResult {
        let (buffer, memory) = (VkBuffer(self.number(buffer)), VkDeviceMemory(self.number(memory)));
        unsafe { (self.d.vkBindBufferMemory)(self.device(), buffer, memory, 0) }
    }

    pub fn create_swapchain(&self, swapchain: u64, [width, height]: [u32; 2]) -> VkResult {
        NEXT.store(self.number(swapchain), Ordering::Relaxed);
        let info = VkSwapchainCreateInfoKHR { imageExtent: VkExtent2D { width, height }, ..VkSwapchainCreateInfoKHR::new() };
        let mut out = VkSwapchainKHR::NULL;
        unsafe { (self.w.vkCreateSwapchainKHR)(self.device(), &info, null(), &mut out) }
    }

    /// Asks for the images of a swapchain; this driver has two, `first` and the next.
    pub fn swapchain_images(&self, swapchain: u64, first: u64) -> VkResult {
        NEXT.store(self.number(first), Ordering::Relaxed);
        let (mut count, mut images) = (2, [VkImage::NULL; 2]);
        let swapchain = VkSwapchainKHR(self.number(swapchain));
        unsafe { (self.w.vkGetSwapchainImagesKHR)(self.device(), swapchain, &mut count, images.as_mut_ptr()) }
    }

    /// One descriptor set from `pool`.
    pub fn allocate_set(&self, pool: u64, set: u64) -> VkResult {
        NEXT.store(self.number(set), Ordering::Relaxed);
        let layout = VkDescriptorSetLayout::NULL;
        let info = VkDescriptorSetAllocateInfo {
            descriptorPool: VkDescriptorPool(self.number(pool)),
            descriptorSetCount: 1,
            pSetLayouts: &layout,
            ..VkDescriptorSetAllocateInfo::new()
        };
        let mut out = VkDescriptorSet::NULL;
        unsafe { (self.l.vkAllocateDescriptorSets)(self.device(), &info, &mut out) }
    }

    /// Binding 0 of `set` leads to `buffer`, binding 1 to `view`.
    pub fn describe(&self, set: u64, buffer: u64, view: u64) {
        let buffer = VkDescriptorBufferInfo { buffer: VkBuffer(self.number(buffer)), offset: 0, range: VK_WHOLE_SIZE };
        let view = VkDescriptorImageInfo {
            sampler: VkSampler::NULL,
            imageView: VkImageView(self.number(view)),
            imageLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
        };
        let write = VkWriteDescriptorSet { dstSet: VkDescriptorSet(self.number(set)), descriptorCount: 1, ..VkWriteDescriptorSet::new() };
        let writes = [
            VkWriteDescriptorSet { descriptorType: VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, pBufferInfo: &buffer, ..write },
            VkWriteDescriptorSet { dstBinding: 1, descriptorType: VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, pImageInfo: &view, ..write },
        ];
        unsafe { (self.l.vkUpdateDescriptorSets)(self.device(), 2, writes.as_ptr(), 0, null()) }
    }

    /// Binding 4 of `set` leads to so many bytes of `buffer`, from a place on that is said when the set is bound.
    pub fn describe_a_part(&self, set: u64, buffer: u64, bytes: u64) {
        let buffer = VkDescriptorBufferInfo { buffer: VkBuffer(self.number(buffer)), offset: 0, range: bytes };
        let write = VkWriteDescriptorSet {
            dstSet: VkDescriptorSet(self.number(set)),
            dstBinding: 4,
            descriptorCount: 1,
            descriptorType: VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC,
            pBufferInfo: &buffer,
            ..VkWriteDescriptorSet::new()
        };
        unsafe { (self.l.vkUpdateDescriptorSets)(self.device(), 1, &write, 0, null()) }
    }

    /// Binds such a set, whose part of the buffer is behind so many bytes.
    pub fn bind_set_at(&self, command: u64, set: u64, bytes: u32) {
        let (command, set) = (VkCommandBuffer(self.pointer(command)), VkDescriptorSet(self.number(set)));
        let (point, layout) = (VK_PIPELINE_BIND_POINT_GRAPHICS, VkPipelineLayout::NULL);
        unsafe { (self.l.vkCmdBindDescriptorSets)(command, point, layout, 0, 1, &set, 1, &bytes) }
    }

    pub fn create_sampler(&self, sampler: u64) -> VkResult {
        NEXT.store(self.number(sampler), Ordering::Relaxed);
        let (info, mut out) = (VkSamplerCreateInfo::new(), VkSampler::NULL);
        unsafe { (self.r.vkCreateSampler)(self.device(), &info, null(), &mut out) }
    }

    /// Binding 2 of `set` leads to `view`, which is read with `sampler`.
    pub fn describe_with_a_sampler(&self, set: u64, view: u64, sampler: u64) {
        let read = VkDescriptorImageInfo {
            sampler: VkSampler(self.number(sampler)),
            imageView: VkImageView(self.number(view)),
            imageLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
        };
        let write = VkWriteDescriptorSet {
            dstSet: VkDescriptorSet(self.number(set)),
            dstBinding: 2,
            descriptorCount: 1,
            descriptorType: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER,
            pImageInfo: &read,
            ..VkWriteDescriptorSet::new()
        };
        unsafe { (self.l.vkUpdateDescriptorSets)(self.device(), 1, &write, 0, null()) }
    }

    pub fn bind_set(&self, command: u64, set: u64) {
        self.bind_sets(command, 0, &[set]);
    }

    /// The first of them gets this number.
    pub fn bind_sets(&self, command: u64, first: u32, sets: &[u64]) {
        let command = VkCommandBuffer(self.pointer(command));
        let sets: Vec<_> = sets.iter().map(|set| VkDescriptorSet(self.number(*set))).collect();
        let (point, layout) = (VK_PIPELINE_BIND_POINT_GRAPHICS, VkPipelineLayout::NULL);
        unsafe { (self.l.vkCmdBindDescriptorSets)(command, point, layout, first, sets.len() as u32, sets.as_ptr(), 0, null()) }
    }

    /// No call: the CPU writes so many words to a buffer, behind `from` others, and says so.
    pub fn write(&self, buffer: u64, from: usize, count: usize) {
        super::order::written(VkBuffer(self.number(buffer)), from, count);
    }

    pub fn begin(&self, command: u64, flags: VkFlags) -> VkResult {
        let info = VkCommandBufferBeginInfo { flags, ..VkCommandBufferBeginInfo::new() };
        unsafe { (self.d.vkBeginCommandBuffer)(VkCommandBuffer(self.pointer(command)), &info) }
    }

    pub fn end(&self, command: u64) -> VkResult {
        unsafe { (self.d.vkEndCommandBuffer)(VkCommandBuffer(self.pointer(command))) }
    }

    /// With an empty area to draw to. `framebuffer` 0: there is none.
    pub fn begin_render_pass(&self, command: u64, render_pass: u64, framebuffer: u64) {
        self.begin_render_pass_on(command, render_pass, framebuffer, VkRenderPassBeginInfo::new().renderArea);
    }

    pub fn begin_render_pass_on(&self, command: u64, render_pass: u64, framebuffer: u64, renderArea: VkRect2D) {
        let info = VkRenderPassBeginInfo {
            renderPass: VkRenderPass(self.number(render_pass)),
            framebuffer: if framebuffer == 0 { VkFramebuffer::NULL } else { VkFramebuffer(self.number(framebuffer)) },
            renderArea,
            ..VkRenderPassBeginInfo::new()
        };
        unsafe { (self.d.vkCmdBeginRenderPass)(VkCommandBuffer(self.pointer(command)), &info, VK_SUBPASS_CONTENTS_INLINE) }
    }

    pub fn bind_pipeline(&self, command: u64, pipeline: u64) {
        let (command, pipeline) = (VkCommandBuffer(self.pointer(command)), VkPipeline(self.number(pipeline)));
        unsafe { (self.d.vkCmdBindPipeline)(command, VK_PIPELINE_BIND_POINT_GRAPHICS, pipeline) }
    }

    pub fn next_part(&self, command: u64) {
        unsafe { (self.l.vkCmdNextSubpass)(VkCommandBuffer(self.pointer(command)), VK_SUBPASS_CONTENTS_INLINE) }
    }

    pub fn draw(&self, command: u64) {
        self.draw_from(command, 0, 3);
    }

    /// So many vertices, behind `first` others.
    pub fn draw_from(&self, command: u64, first: u32, vertices: u32) {
        unsafe { (self.d.vkCmdDraw)(VkCommandBuffer(self.pointer(command)), vertices, 1, first, 0) }
    }

    /// `buffer` has numbers of corners.
    pub fn bind_numbers(&self, command: u64, buffer: u64) {
        let (command, buffer) = (VkCommandBuffer(self.pointer(command)), VkBuffer(self.number(buffer)));
        unsafe { (self.l.vkCmdBindIndexBuffer)(command, buffer, 0, VK_INDEX_TYPE_UINT16) }
    }

    pub fn draw_numbered(&self, command: u64) {
        unsafe { (self.l.vkCmdDrawIndexed)(VkCommandBuffer(self.pointer(command)), 3, 1, 0, 0, 0) }
    }

    pub fn copy(&self, command: u64, image: u64, buffer: u64) {
        let (image, buffer) = (VkImage(self.number(image)), VkBuffer(self.number(buffer)));
        let command = VkCommandBuffer(self.pointer(command));
        unsafe { (self.d.vkCmdCopyImageToBuffer)(command, image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, buffer, 0, null()) }
    }

    /// Into each of these places of `image`: a mip, a corner and a size.
    pub fn copy_to_image(&self, command: u64, buffer: u64, image: u64, places: &[(u32, [i32; 2], [u32; 2])]) {
        let of = |&(mipLevel, [x, y], [width, height]): &(u32, [i32; 2], [u32; 2])| VkBufferImageCopy {
            imageSubresource: VkImageSubresourceLayers { mipLevel, ..VkImageSubresourceLayers::zeroed() },
            imageOffset: VkOffset3D { x, y, z: 0 },
            imageExtent: VkExtent3D { width, height, depth: 1 },
            ..VkBufferImageCopy::zeroed()
        };
        let regions: Vec<VkBufferImageCopy> = places.iter().map(of).collect();
        let (command, layout) = (VkCommandBuffer(self.pointer(command)), VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL);
        let (buffer, image) = (VkBuffer(self.number(buffer)), VkImage(self.number(image)));
        unsafe { (self.r.vkCmdCopyBufferToImage)(command, buffer, image, layout, regions.len() as u32, regions.as_ptr()) }
    }

    /// One command buffer that waits for the semaphore `wait` and signals
    /// `signal`, if there are any.
    pub fn submit(&self, command: u64, wait: Option<u64>, signal: Option<u64>, fence: u64) -> VkResult {
        let semaphore = |s: Option<u64>| s.map_or(VkSemaphore::NULL, |s| VkSemaphore(self.number(s)));
        let (command, waits, signals) = (VkCommandBuffer(self.pointer(command)), semaphore(wait), semaphore(signal));
        let stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
        let info = VkSubmitInfo {
            waitSemaphoreCount: wait.is_some() as u32,
            pWaitSemaphores: &waits,
            pWaitDstStageMask: &stage,
            commandBufferCount: 1,
            pCommandBuffers: &command,
            signalSemaphoreCount: signal.is_some() as u32,
            pSignalSemaphores: &signals,
            ..VkSubmitInfo::new()
        };
        unsafe { (self.d.vkQueueSubmit)(self.queue(), 1, &info, VkFence(self.number(fence))) }
    }

    /// Waits for all of `fences`, or for any of them.
    pub fn wait(&self, fences: &[u64], all: bool) -> VkResult {
        let fences: Vec<VkFence> = fences.iter().map(|f| VkFence(self.number(*f))).collect();
        unsafe { (self.d.vkWaitForFences)(self.device(), fences.len() as u32, fences.as_ptr(), all as VkBool32, 0) }
    }

    pub fn reset(&self, fence: u64) -> VkResult {
        unsafe { (self.d.vkResetFences)(self.device(), 1, &VkFence(self.number(fence))) }
    }

    pub fn acquire(&self, swapchain: u64, image: u32, semaphore: u64) -> VkResult {
        NEXT.store(image as u64, Ordering::Relaxed);
        let (swapchain, semaphore) = (VkSwapchainKHR(self.number(swapchain)), VkSemaphore(self.number(semaphore)));
        let mut index = 0;
        unsafe { (self.w.vkAcquireNextImageKHR)(self.device(), swapchain, 0, semaphore, VkFence::NULL, &mut index) }
    }

    pub fn present(&self, swapchain: u64, image: u32, wait: u64) -> VkResult {
        let (swapchain, semaphore) = (VkSwapchainKHR(self.number(swapchain)), VkSemaphore(self.number(wait)));
        let info = VkPresentInfoKHR {
            waitSemaphoreCount: 1,
            pWaitSemaphores: &semaphore,
            swapchainCount: 1,
            pSwapchains: &swapchain,
            pImageIndices: &image,
            ..VkPresentInfoKHR::new()
        };
        unsafe { (self.w.vkQueuePresentKHR)(self.queue(), &info) }
    }

    pub fn destroy_fence(&self, fence: u64) {
        unsafe { (self.d.vkDestroyFence)(self.device(), VkFence(self.number(fence)), null()) }
    }
    pub fn destroy_semaphore(&self, semaphore: u64) {
        unsafe { (self.d.vkDestroySemaphore)(self.device(), VkSemaphore(self.number(semaphore)), null()) }
    }
    pub fn destroy_pipeline(&self, pipeline: u64) {
        unsafe { (self.d.vkDestroyPipeline)(self.device(), VkPipeline(self.number(pipeline)), null()) }
    }
    pub fn destroy_framebuffer(&self, framebuffer: u64) {
        unsafe { (self.d.vkDestroyFramebuffer)(self.device(), VkFramebuffer(self.number(framebuffer)), null()) }
    }
    pub fn destroy_render_pass(&self, render_pass: u64) {
        unsafe { (self.d.vkDestroyRenderPass)(self.device(), VkRenderPass(self.number(render_pass)), null()) }
    }
    pub fn destroy_buffer(&self, buffer: u64) {
        unsafe { (self.d.vkDestroyBuffer)(self.device(), VkBuffer(self.number(buffer)), null()) }
    }
    pub fn destroy_image(&self, image: u64) {
        unsafe { (self.d.vkDestroyImage)(self.device(), VkImage(self.number(image)), null()) }
    }
    pub fn free(&self, memory: u64) {
        unsafe { (self.d.vkFreeMemory)(self.device(), VkDeviceMemory(self.number(memory)), null()) }
    }
    pub fn destroy_image_view(&self, view: u64) {
        unsafe { (self.d.vkDestroyImageView)(self.device(), VkImageView(self.number(view)), null()) }
    }
    pub fn destroy_sampler(&self, sampler: u64) {
        unsafe { (self.r.vkDestroySampler)(self.device(), VkSampler(self.number(sampler)), null()) }
    }
    pub fn destroy_descriptor_pool(&self, pool: u64) {
        unsafe { (self.l.vkDestroyDescriptorPool)(self.device(), VkDescriptorPool(self.number(pool)), null()) }
    }
    pub fn destroy_command_pool(&self, pool: u64) {
        unsafe { (self.d.vkDestroyCommandPool)(self.device(), VkCommandPool(self.number(pool)), null()) }
    }
    pub fn destroy_swapchain(&self, swapchain: u64) {
        unsafe { (self.w.vkDestroySwapchainKHR)(self.device(), VkSwapchainKHR(self.number(swapchain)), null()) }
    }
}

// ---------------------------------------------------------------------------
// The driver
// ---------------------------------------------------------------------------

/// Stands for every command a [`Stage`] does not call. (A panic may not leave
/// a function with this calling convention: the process ends.)
unsafe extern "system" fn not_played() {
    panic!("a command that atlas_vk::trace::stage does not play");
}

fn next_handle() -> *mut c_void {
    NEXT.load(Ordering::Relaxed) as *mut c_void
}

// SAFETY of all commands below: an out-pointer is valid for one value, and is
// the only pointer looked at.

unsafe extern "system" fn get_device_queue(_: VkDevice, _: u32, _: u32, out: *mut VkQueue) {
    unsafe { *out = VkQueue(next_handle()) };
}
unsafe extern "system" fn device_wait_idle(_: VkDevice) -> VkResult {
    VK_SUCCESS
}
unsafe extern "system" fn allocate_command_buffers(
    _: VkDevice,
    _: *const VkCommandBufferAllocateInfo,
    out: *mut VkCommandBuffer,
) -> VkResult {
    unsafe { *out = VkCommandBuffer(next_handle()) };
    VK_SUCCESS
}

macro_rules! creators {
    ($( $name:ident($info:ty) -> $handle:ident; )*) => {$(
        unsafe extern "system" fn $name(_: VkDevice, _: *const $info, _: *const c_void, out: *mut $handle) -> VkResult {
            unsafe { *out = $handle(NEXT.load(Ordering::Relaxed)) };
            VK_SUCCESS
        }
    )*};
}

creators! {
    create_framebuffer(VkFramebufferCreateInfo) -> VkFramebuffer;
    create_image(VkImageCreateInfo) -> VkImage;
    create_image_view(VkImageViewCreateInfo) -> VkImageView;
    create_buffer(VkBufferCreateInfo) -> VkBuffer;
    create_render_pass(VkRenderPassCreateInfo) -> VkRenderPass;
    create_descriptor_pool(VkDescriptorPoolCreateInfo) -> VkDescriptorPool;
    create_swapchain(VkSwapchainCreateInfoKHR) -> VkSwapchainKHR;
    allocate_memory(VkMemoryAllocateInfo) -> VkDeviceMemory;
    create_sampler(VkSamplerCreateInfo) -> VkSampler;
}

/// (`out` is valid for `count` values.)
unsafe extern "system" fn create_graphics_pipelines(
    _: VkDevice,
    _: VkPipelineCache,
    count: u32,
    _: *const VkGraphicsPipelineCreateInfo,
    _: *const c_void,
    out: *mut VkPipeline,
) -> VkResult {
    for i in 0..count as usize {
        unsafe { *out.add(i) = VkPipeline(NEXT.load(Ordering::Relaxed) + i as u64) };
    }
    VK_SUCCESS
}
unsafe extern "system" fn bind_image_memory(_: VkDevice, _: VkImage, _: VkDeviceMemory, _: VkDeviceSize) -> VkResult {
    VK_SUCCESS
}
unsafe extern "system" fn bind_buffer_memory(_: VkDevice, _: VkBuffer, _: VkDeviceMemory, _: VkDeviceSize) -> VkResult {
    VK_SUCCESS
}
/// (`out` may be null: then the number is all that is asked for.)
unsafe extern "system" fn get_swapchain_images(_: VkDevice, _: VkSwapchainKHR, count: *mut u32, out: *mut VkImage) -> VkResult {
    unsafe {
        if !out.is_null() {
            for i in 0..2 {
                *out.add(i) = VkImage(NEXT.load(Ordering::Relaxed) + i as u64);
            }
        }
        *count = 2;
    }
    VK_SUCCESS
}
unsafe extern "system" fn allocate_descriptor_sets(
    _: VkDevice,
    _: *const VkDescriptorSetAllocateInfo,
    out: *mut VkDescriptorSet,
) -> VkResult {
    unsafe { *out = VkDescriptorSet(NEXT.load(Ordering::Relaxed)) };
    VK_SUCCESS
}
unsafe extern "system" fn update_descriptor_sets(
    _: VkDevice,
    _: u32,
    _: *const VkWriteDescriptorSet,
    _: u32,
    _: *const VkCopyDescriptorSet,
) {
}
unsafe extern "system" fn cmd_bind_descriptor_sets(
    _: VkCommandBuffer,
    _: u32,
    _: VkPipelineLayout,
    _: u32,
    _: u32,
    _: *const VkDescriptorSet,
    _: u32,
    _: *const u32,
) {
}
unsafe extern "system" fn begin_command_buffer(_: VkCommandBuffer, _: *const VkCommandBufferBeginInfo) -> VkResult {
    VK_SUCCESS
}
unsafe extern "system" fn end_command_buffer(_: VkCommandBuffer) -> VkResult {
    VK_SUCCESS
}
unsafe extern "system" fn cmd_begin_render_pass(_: VkCommandBuffer, _: *const VkRenderPassBeginInfo, _: u32) {}
unsafe extern "system" fn cmd_bind_pipeline(_: VkCommandBuffer, _: u32, _: VkPipeline) {}
unsafe extern "system" fn cmd_draw(_: VkCommandBuffer, _: u32, _: u32, _: u32, _: u32) {}
unsafe extern "system" fn cmd_next_subpass(_: VkCommandBuffer, _: u32) {}
unsafe extern "system" fn cmd_bind_index_buffer(_: VkCommandBuffer, _: VkBuffer, _: VkDeviceSize, _: u32) {}
unsafe extern "system" fn cmd_draw_indexed(_: VkCommandBuffer, _: u32, _: u32, _: u32, _: i32, _: u32) {}
unsafe extern "system" fn cmd_copy_image_to_buffer(
    _: VkCommandBuffer,
    _: VkImage,
    _: u32,
    _: VkBuffer,
    _: u32,
    _: *const VkBufferImageCopy,
) {
}
unsafe extern "system" fn cmd_copy_buffer_to_image(
    _: VkCommandBuffer,
    _: VkBuffer,
    _: VkImage,
    _: u32,
    _: u32,
    _: *const VkBufferImageCopy,
) {
}
unsafe extern "system" fn queue_submit(_: VkQueue, _: u32, _: *const VkSubmitInfo, _: VkFence) -> VkResult {
    VK_SUCCESS
}
unsafe extern "system" fn wait_for_fences(_: VkDevice, _: u32, _: *const VkFence, _: VkBool32, _: u64) -> VkResult {
    VK_SUCCESS
}
unsafe extern "system" fn reset_fences(_: VkDevice, _: u32, _: *const VkFence) -> VkResult {
    VK_SUCCESS
}
unsafe extern "system" fn acquire_next_image(
    _: VkDevice,
    _: VkSwapchainKHR,
    _: u64,
    _: VkSemaphore,
    _: VkFence,
    index: *mut u32,
) -> VkResult {
    unsafe { *index = NEXT.load(Ordering::Relaxed) as u32 };
    VK_SUCCESS
}
unsafe extern "system" fn queue_present(_: VkQueue, _: *const VkPresentInfoKHR) -> VkResult {
    VK_SUCCESS
}
/// `vkDestroy...`, for every kind of object.
unsafe extern "system" fn destroy<T>(_: VkDevice, _: T, _: *const c_void) {}
