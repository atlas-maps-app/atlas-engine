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
use core::ffi::c_void;
use core::ptr::null;
use core::sync::atomic::{AtomicU64, Ordering};

/// Handles a stage can use: it numbers them from 1.
const HANDLES: u64 = 1000;

/// What the next command that returns a handle or an image index returns.
static NEXT: AtomicU64 = AtomicU64::new(0);
/// Handles used up by the stages so far. (No handle is null.)
static USED: AtomicU64 = AtomicU64::new(HANDLES);

/// See the module documentation.
pub struct Stage {
    d: DeviceFns,
    w: SwapchainFns,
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
        let (d, w) = unsafe {
            let d = DeviceFns::load(|_| not_played as *const c_void).expect("all there");
            let w = SwapchainFns::load(|_| not_played as *const c_void).expect("all there");
            let d = DeviceFns {
                vkGetDeviceQueue: get_device_queue,
                vkDeviceWaitIdle: device_wait_idle,
                vkAllocateCommandBuffers: allocate_command_buffers,
                vkCreateFramebuffer: create_framebuffer,
                vkBeginCommandBuffer: begin_command_buffer,
                vkEndCommandBuffer: end_command_buffer,
                vkCmdBeginRenderPass: cmd_begin_render_pass,
                vkCmdBindPipeline: cmd_bind_pipeline,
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
                ..d
            };
            let w = SwapchainFns {
                vkAcquireNextImageKHR: acquire_next_image,
                vkQueuePresentKHR: queue_present,
                vkDestroySwapchainKHR: destroy,
                ..w
            };
            (order::device(d.traced()), order::swapchain(w.traced()))
        };
        let stage = Self { d, w, base: USED.fetch_add(HANDLES, Ordering::Relaxed) };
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

    pub fn create_framebuffer(&self, framebuffer: u64, view: u64) -> VkResult {
        NEXT.store(self.number(framebuffer), Ordering::Relaxed);
        let view = VkImageView(self.number(view));
        let info = VkFramebufferCreateInfo { attachmentCount: 1, pAttachments: &view, ..VkFramebufferCreateInfo::new() };
        let mut out = VkFramebuffer::NULL;
        unsafe { (self.d.vkCreateFramebuffer)(self.device(), &info, null(), &mut out) }
    }

    pub fn begin(&self, command: u64, flags: VkFlags) -> VkResult {
        let info = VkCommandBufferBeginInfo { flags, ..VkCommandBufferBeginInfo::new() };
        unsafe { (self.d.vkBeginCommandBuffer)(VkCommandBuffer(self.pointer(command)), &info) }
    }

    pub fn end(&self, command: u64) -> VkResult {
        unsafe { (self.d.vkEndCommandBuffer)(VkCommandBuffer(self.pointer(command))) }
    }

    pub fn begin_render_pass(&self, command: u64, render_pass: u64, framebuffer: u64) {
        let info = VkRenderPassBeginInfo {
            renderPass: VkRenderPass(self.number(render_pass)),
            framebuffer: VkFramebuffer(self.number(framebuffer)),
            ..VkRenderPassBeginInfo::new()
        };
        unsafe { (self.d.vkCmdBeginRenderPass)(VkCommandBuffer(self.pointer(command)), &info, VK_SUBPASS_CONTENTS_INLINE) }
    }

    pub fn bind_pipeline(&self, command: u64, pipeline: u64) {
        let (command, pipeline) = (VkCommandBuffer(self.pointer(command)), VkPipeline(self.number(pipeline)));
        unsafe { (self.d.vkCmdBindPipeline)(command, VK_PIPELINE_BIND_POINT_GRAPHICS, pipeline) }
    }

    pub fn copy(&self, command: u64, image: u64, buffer: u64) {
        let (image, buffer) = (VkImage(self.number(image)), VkBuffer(self.number(buffer)));
        let command = VkCommandBuffer(self.pointer(command));
        unsafe { (self.d.vkCmdCopyImageToBuffer)(command, image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, buffer, 0, null()) }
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
    pub fn destroy_image_view(&self, view: u64) {
        unsafe { (self.d.vkDestroyImageView)(self.device(), VkImageView(self.number(view)), null()) }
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
unsafe extern "system" fn create_framebuffer(
    _: VkDevice,
    _: *const VkFramebufferCreateInfo,
    _: *const c_void,
    out: *mut VkFramebuffer,
) -> VkResult {
    unsafe { *out = VkFramebuffer(NEXT.load(Ordering::Relaxed)) };
    VK_SUCCESS
}
unsafe extern "system" fn begin_command_buffer(_: VkCommandBuffer, _: *const VkCommandBufferBeginInfo) -> VkResult {
    VK_SUCCESS
}
unsafe extern "system" fn end_command_buffer(_: VkCommandBuffer) -> VkResult {
    VK_SUCCESS
}
unsafe extern "system" fn cmd_begin_render_pass(_: VkCommandBuffer, _: *const VkRenderPassBeginInfo, _: u32) {}
unsafe extern "system" fn cmd_bind_pipeline(_: VkCommandBuffer, _: u32, _: VkPipeline) {}
unsafe extern "system" fn cmd_copy_image_to_buffer(
    _: VkCommandBuffer,
    _: VkImage,
    _: u32,
    _: VkBuffer,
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
