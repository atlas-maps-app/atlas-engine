//! Watches the *order* in which Vulkan objects are used (`trace` feature,
//! tests only): the part of a validation layer that this engine needs most.
//!
//! Vulkan does not check that a semaphore is free before it is signalled
//! again, that a command buffer has finished before it is recorded over, or
//! that nothing in flight uses an object that is destroyed. A CPU driver does
//! not show such a mistake either: it finishes every frame before the next
//! call. So the rules are applied to what the *application may know*: a
//! submission is finished when its fence (or the fence of a later one on the
//! same queue) has been waited for, not when the driver happens to be done.
//!
//! [`Watch`] is the state machine: plain safe code that is told about calls
//! and collects [`violations`](Watch::take_violations). [`device`] and
//! [`swapchain`] put it between the engine and the driver. In a steady state
//! it allocates nothing, so that the budget tests still see the engine alone.
//!
//! A driver that shows every frame at once also hands out the same swapchain
//! image for ever. [`hold_shown_images`] plays a display that behaves like a
//! real one, so that tests see the images take turns.
//!
//! Not watched: image layouts, memory barriers, device memory, query pools,
//! anything on several queues.

use super::super::*;
use core::ffi::c_void;
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};

/// A handle of any kind, as a number.
pub type Handle = u64;

/// What an application may assume about a binary semaphore.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Semaphore {
    /// Unsignalled, with nothing pending on it.
    Free,
    /// Signalled when an acquired image is ready.
    SignalledByAcquire,
    /// Signalled by a submission.
    SignalledBySubmit,
    /// A submission waits for it: free once that submission is known to be
    /// finished.
    AwaitedBySubmit,
    /// A present waits for it. No fence tells when that has happened. What
    /// does is acquiring the same image again: the display is done with it.
    AwaitedByPresent,
}

/// Handles per list of one submission or present; the engine uses one.
const MAX_LIST: usize = 4;
/// Room reserved per table, so that watching a frame allocates nothing.
const ROOM: usize = 1024;

/// A short list of handles.
#[derive(Clone, Copy, Default)]
struct List {
    items: [Handle; MAX_LIST],
    len: usize,
}

impl List {
    fn new(items: &[Handle]) -> Self {
        let mut list = Self::default();
        list.items[..items.len()].copy_from_slice(items);
        list.len = items.len();
        list
    }
    fn has(&self, handle: Handle) -> bool {
        self.iter().any(|h| h == handle)
    }
    fn iter(&self) -> impl Iterator<Item = Handle> + '_ {
        self.items[..self.len].iter().copied()
    }
}

/// Work handed to a queue and not known to be finished.
#[derive(Clone, Copy)]
struct Submission {
    queue: Handle,
    fence: Handle,
    commands: List,
    waits: List,
    signals: List,
}

/// What a command buffer is good for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Recording {
    Open,
    Closed,
    /// Recorded for one submission, which has happened.
    Spent,
}

/// See the module documentation.
pub struct Watch {
    semaphores: Vec<(Handle, Semaphore)>,
    /// Fences that are signalled.
    signalled: Vec<Handle>,
    commands: Vec<(Handle, Recording)>,
    /// Command buffers recorded for one submission only.
    one_time: Vec<Handle>,
    /// `(command pool, command buffer)`.
    pools: Vec<(Handle, Handle)>,
    /// `(framebuffer, image view)`.
    views: Vec<(Handle, Handle)>,
    /// `(semaphore, swapchain)`: whose image it was last signalled for.
    acquired_from: Vec<(Handle, Handle)>,
    /// `(command buffer, kind, object)`: what a recording refers to.
    uses: Vec<(Handle, &'static str, Handle)>,
    /// In submission order.
    in_flight: Vec<Submission>,
    /// `(swapchain, image)`: acquired and not presented yet.
    taken: Vec<(Handle, u32)>,
    /// `(queue, swapchain, image, semaphore)`: a present waits for the
    /// semaphore, and the image has not been acquired since.
    presented: Vec<(Handle, Handle, u32, Handle)>,
    /// `(queue, device)`.
    queues: Vec<(Handle, Handle)>,
    /// Bit `i`: swapchain image `i` was acquired.
    images_acquired: u32,
    violations: Vec<String>,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            semaphores: Vec::with_capacity(ROOM),
            signalled: Vec::with_capacity(ROOM),
            commands: Vec::with_capacity(ROOM),
            one_time: Vec::with_capacity(ROOM),
            pools: Vec::with_capacity(ROOM),
            views: Vec::with_capacity(ROOM),
            acquired_from: Vec::with_capacity(ROOM),
            uses: Vec::with_capacity(4 * ROOM),
            in_flight: Vec::with_capacity(ROOM),
            taken: Vec::with_capacity(ROOM),
            presented: Vec::with_capacity(ROOM),
            queues: Vec::with_capacity(ROOM),
            images_acquired: 0,
            violations: Vec::new(),
        }
    }
}

impl Watch {
    /// The rules broken so far, in order, and forgets them.
    pub fn take_violations(&mut self) -> Vec<String> {
        core::mem::take(&mut self.violations)
    }

    /// Which swapchain images were acquired since the last call: bit `i`
    /// stands for image `i`.
    pub fn take_images_acquired(&mut self) -> u32 {
        core::mem::take(&mut self.images_acquired)
    }

    fn broken(&mut self, rule: String) {
        self.violations.push(rule);
    }

    /// What is known about a semaphore; one never seen is free.
    pub fn semaphore(&self, handle: Handle) -> Semaphore {
        self.semaphores.iter().find(|(h, _)| *h == handle).map_or(Semaphore::Free, |(_, s)| *s)
    }

    fn set(&mut self, handle: Handle, state: Semaphore) {
        match self.semaphores.iter_mut().find(|(h, _)| *h == handle) {
            Some((_, s)) => *s = state,
            None => self.semaphores.push((handle, state)),
        }
    }

    fn is_in_flight(&self, command: Handle) -> bool {
        self.in_flight.iter().any(|s| s.commands.has(command))
    }

    fn fence_in_use(&self, fence: Handle) -> bool {
        self.in_flight.iter().any(|s| s.fence == fence)
    }

    /// A queue was fetched from `device`.
    pub fn queue_of(&mut self, device: Handle, queue: Handle) {
        self.queues.retain(|(q, _)| *q != queue);
        self.queues.push((queue, device));
    }

    /// Before `vkDestroyDevice`. Its handle, and its queues', may be given to
    /// the next device.
    pub fn device_destroyed(&mut self, device: Handle) {
        let queues = &self.queues;
        let mine = |q: Handle| queues.contains(&(q, device));
        if self.in_flight.iter().any(|s| mine(s.queue)) {
            self.violations.push("a device is destroyed while it is working".into());
        }
        self.in_flight.retain(|s| !mine(s.queue));
        self.presented.retain(|(q, ..)| !mine(*q));
        self.queues.retain(|(_, d)| *d != device);
    }

    /// Before `vkAcquireNextImageKHR`.
    pub fn acquire(&mut self, semaphore: Handle) {
        let state = self.semaphore(semaphore);
        if state != Semaphore::Free {
            self.broken(format!("vkAcquireNextImageKHR signals a semaphore that is not free: {state:?}"));
        }
    }

    /// An image was acquired.
    pub fn acquired(&mut self, swapchain: Handle, image: u32, semaphore: Handle) {
        self.images_acquired |= 1 << image.min(31);
        self.set(semaphore, Semaphore::SignalledByAcquire);
        self.acquired_from.retain(|(s, _)| *s != semaphore);
        self.acquired_from.push((semaphore, swapchain));
        // The display has given the image back, so the present that showed it
        // is over, and with it the wait for that present's semaphore.
        let mut i = 0;
        while i < self.presented.len() {
            let (_, sc, im, waited) = self.presented[i];
            if (sc, im) == (swapchain, image) {
                self.presented.swap_remove(i);
                self.set(waited, Semaphore::Free);
            } else {
                i += 1;
            }
        }
        if self.taken.contains(&(swapchain, image)) {
            self.broken(format!("image {image} was acquired again before it was presented"));
        } else {
            self.taken.push((swapchain, image));
        }
    }

    /// `vkBeginCommandBuffer`.
    pub fn begin(&mut self, command: Handle) {
        if self.is_in_flight(command) {
            self.broken("vkBeginCommandBuffer records over a command buffer in flight".into());
        }
        if self.commands.contains(&(command, Recording::Open)) {
            self.broken("vkBeginCommandBuffer is called twice without vkEndCommandBuffer".into());
        }
        self.uses.retain(|(c, ..)| *c != command);
        self.one_time.retain(|c| *c != command);
        self.set_recording(command, Recording::Open);
    }

    /// `vkBeginCommandBuffer` with `ONE_TIME_SUBMIT`.
    pub fn begin_once(&mut self, command: Handle) {
        self.begin(command);
        self.one_time.push(command);
    }

    /// `vkEndCommandBuffer`.
    pub fn end(&mut self, command: Handle) {
        if !self.commands.contains(&(command, Recording::Open)) {
            self.broken("vkEndCommandBuffer without vkBeginCommandBuffer".into());
        }
        self.set_recording(command, Recording::Closed);
    }

    /// `command` was allocated from `pool`.
    pub fn allocated(&mut self, pool: Handle, command: Handle) {
        self.pools.retain(|(_, c)| *c != command);
        self.pools.push((pool, command));
    }

    /// `framebuffer` was made for `view`.
    pub fn framebuffer_of(&mut self, framebuffer: Handle, view: Handle) {
        self.views.push((framebuffer, view));
    }

    fn set_recording(&mut self, command: Handle, state: Recording) {
        match self.commands.iter_mut().find(|(c, _)| *c == command) {
            Some((_, s)) => *s = state,
            None => self.commands.push((command, state)),
        }
    }

    /// A command recorded into `command` refers to an object.
    pub fn uses(&mut self, command: Handle, kind: &'static str, object: Handle) {
        if !self.uses.contains(&(command, kind, object)) {
            self.uses.push((command, kind, object));
        }
    }

    /// Before `vkQueueSubmit`, for each batch. `fence` is 0 without one.
    pub fn submit(&mut self, commands: &[Handle], waits: &[Handle], signals: &[Handle], fence: Handle) {
        for &c in commands {
            if self.is_in_flight(c) {
                self.broken("vkQueueSubmit is given a command buffer that is in flight".into());
            }
            if !self.commands.contains(&(c, Recording::Closed)) {
                self.broken("vkQueueSubmit is given a command buffer that is not recorded".into());
            }
        }
        for &s in waits {
            let state = self.semaphore(s);
            if !matches!(state, Semaphore::SignalledByAcquire | Semaphore::SignalledBySubmit) {
                self.broken(format!("vkQueueSubmit waits for a semaphore that nothing signals: {state:?}"));
            }
        }
        for &s in signals {
            let state = self.semaphore(s);
            if state != Semaphore::Free {
                self.broken(format!("vkQueueSubmit signals a semaphore that is not free: {state:?}"));
            }
        }
        if fence != 0 && self.fence_in_use(fence) {
            self.broken("vkQueueSubmit is given a fence that is in use".into());
        }
        if fence != 0 && self.signalled.contains(&fence) {
            self.broken("vkQueueSubmit is given a fence that was not reset".into());
        }
    }

    /// A batch was accepted by the queue.
    pub fn submitted(&mut self, queue: Handle, commands: &[Handle], waits: &[Handle], signals: &[Handle], fence: Handle) {
        for &s in waits {
            self.set(s, Semaphore::AwaitedBySubmit);
        }
        for &s in signals {
            self.set(s, Semaphore::SignalledBySubmit);
        }
        for &c in commands {
            if self.one_time.contains(&c) {
                self.set_recording(c, Recording::Spent);
            }
        }
        self.in_flight.push(Submission {
            queue,
            fence,
            commands: List::new(commands),
            waits: List::new(waits),
            signals: List::new(signals),
        });
    }

    /// Before `vkWaitForFences`.
    pub fn wait(&mut self, fence: Handle) {
        if !self.signalled.contains(&fence) && !self.fence_in_use(fence) {
            self.broken("vkWaitForFences waits for a fence that nothing signals".into());
        }
    }

    /// A wait for `fence` succeeded. A fence covers everything submitted to
    /// its queue before it as well.
    pub fn passed(&mut self, fence: Handle) {
        if let Some(last) = self.in_flight.iter().rposition(|s| s.fence == fence) {
            let queue = self.in_flight[last].queue;
            self.finish(|i, s| i <= last && s.queue == queue);
        }
    }

    /// `vkDeviceWaitIdle` succeeded, or the device was found to be lost: a lost
    /// device works on nothing any more.
    ///
    /// Vulkan 1.1 has no way to learn that a present's semaphore wait is over
    /// other than acquiring the image again. Waiting for the device is what
    /// applications rely on when they replace a swapchain, and what the
    /// validation layers accept; so it counts here too.
    pub fn idle(&mut self, device: Handle) {
        // One queue per device is all this engine has; `queue_of` keeps the last.
        let queue_of_device = self.queues.iter().rfind(|(_, d)| *d == device).map(|(q, _)| *q);
        self.finish(|_, s| Some(s.queue) == queue_of_device);
        let mut i = 0;
        while i < self.presented.len() {
            let (queue, _, _, waited) = self.presented[i];
            if Some(queue) == queue_of_device {
                self.presented.swap_remove(i);
                self.set(waited, Semaphore::Free);
            } else {
                i += 1;
            }
        }
    }

    fn finish(&mut self, done: impl Fn(usize, &Submission) -> bool) {
        let (mut index, mut kept) = (0, 0);
        while index < self.in_flight.len() {
            let s = self.in_flight[index];
            if done(index, &s) {
                for w in s.waits.iter() {
                    self.set(w, Semaphore::Free);
                }
                if s.fence != 0 {
                    self.signalled.push(s.fence);
                }
            } else {
                self.in_flight[kept] = s;
                kept += 1;
            }
            index += 1;
        }
        self.in_flight.truncate(kept);
    }

    /// `vkResetFences`.
    pub fn reset(&mut self, fence: Handle) {
        if self.fence_in_use(fence) {
            self.broken("vkResetFences resets a fence that is in use".into());
        }
        self.signalled.retain(|f| *f != fence);
    }

    /// Before `vkQueuePresentKHR`.
    pub fn present(&mut self, swapchain: Handle, image: u32, waits: &[Handle]) {
        if !self.taken.contains(&(swapchain, image)) {
            self.broken(format!("vkQueuePresentKHR presents image {image}, which was not acquired"));
        }
        for &s in waits {
            let state = self.semaphore(s);
            if state != Semaphore::SignalledBySubmit {
                self.broken(format!("vkQueuePresentKHR waits for a semaphore that no submission signals: {state:?}"));
            }
        }
    }

    /// The present was queued (also when the surface turned out to be out of
    /// date: its semaphore waits still happen).
    pub fn presented(&mut self, queue: Handle, swapchain: Handle, image: u32, waits: &[Handle]) {
        self.taken.retain(|t| *t != (swapchain, image));
        for &s in waits {
            self.set(s, Semaphore::AwaitedByPresent);
            self.presented.push((queue, swapchain, image, s));
        }
    }

    /// Before an object that commands can refer to is destroyed.
    pub fn destroy(&mut self, kind: &'static str, object: Handle) {
        let used = self.uses.iter().any(|&(c, k, o)| (k, o) == (kind, object) && self.is_in_flight(c));
        if object != 0 && used {
            self.broken(format!("a {kind} is destroyed while a frame in flight uses it"));
        }
        self.uses.retain(|(_, k, o)| (*k, *o) != (kind, object));
        if kind == "framebuffer" {
            self.views.retain(|(f, _)| *f != object);
        }
    }

    /// Before `vkDestroyImageView`.
    pub fn destroy_view(&mut self, view: Handle) {
        let drawn_to = |f: Handle| self.uses.iter().any(|&(c, k, o)| (k, o) == ("framebuffer", f) && self.is_in_flight(c));
        if self.views.iter().any(|(f, v)| *v == view && drawn_to(*f)) {
            self.broken("an image view is destroyed while a frame in flight draws to it".into());
        }
        self.views.retain(|(_, v)| *v != view);
    }

    /// Before `vkDestroyCommandPool`.
    pub fn destroy_pool(&mut self, pool: Handle) {
        if self.pools.iter().any(|&(p, c)| p == pool && self.is_in_flight(c)) {
            self.broken("a command pool is destroyed while its commands are in flight".into());
        }
        let gone: Vec<Handle> = self.pools.iter().filter(|(p, _)| *p == pool).map(|(_, c)| *c).collect();
        self.pools.retain(|(p, _)| *p != pool);
        self.commands.retain(|(c, _)| !gone.contains(c));
    }

    /// Before `vkDestroySemaphore`.
    pub fn destroy_semaphore(&mut self, semaphore: Handle) {
        let state = self.semaphore(semaphore);
        let signal_pending = self.in_flight.iter().any(|s| s.signals.has(semaphore));
        if signal_pending || matches!(state, Semaphore::AwaitedBySubmit | Semaphore::AwaitedByPresent) {
            self.broken(format!("a semaphore is destroyed while in use: {state:?}"));
        }
        self.semaphores.retain(|(h, _)| *h != semaphore);
        self.presented.retain(|(.., s)| *s != semaphore);
    }

    /// Before `vkDestroyFence`.
    pub fn destroy_fence(&mut self, fence: Handle) {
        if fence != 0 && self.fence_in_use(fence) {
            self.broken("a fence is destroyed while in use".into());
        }
        self.signalled.retain(|f| *f != fence);
    }

    /// Before `vkDestroySwapchainKHR`.
    pub fn destroy_swapchain(&mut self, swapchain: Handle) {
        let drawn_to = |s: &Submission| s.waits.iter().any(|w| self.acquired_from.contains(&(w, swapchain)));
        if self.in_flight.iter().any(drawn_to) {
            self.broken("a swapchain is destroyed while a frame in flight draws to it".into());
        }
        if self.presented.iter().any(|(_, sc, ..)| *sc == swapchain) {
            self.broken("a swapchain is destroyed while an image of it may still be on its way to the display".into());
        }
        self.taken.retain(|(sc, _)| *sc != swapchain);
        self.presented.retain(|(_, sc, ..)| *sc != swapchain);
        self.acquired_from.retain(|(_, sc)| *sc != swapchain);
    }
}

// ---------------------------------------------------------------------------
// Between the engine and the driver
// ---------------------------------------------------------------------------

static DEVICE: OnceLock<DeviceFns> = OnceLock::new();
static SWAPCHAIN: OnceLock<SwapchainFns> = OnceLock::new();
static WATCH: LazyLock<Mutex<Watch>> = LazyLock::new(Default::default);

fn watch() -> MutexGuard<'static, Watch> {
    WATCH.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The rules broken since the last call, by any engine in the process.
pub fn take_violations() -> Vec<String> {
    watch().take_violations()
}

/// See [`Watch::device_destroyed`].
pub fn device_destroyed(device: VkDevice) {
    watch().device_destroyed(device.0 as Handle);
}

/// See [`Watch::take_images_acquired`].
pub fn take_images_acquired() -> u32 {
    watch().take_images_acquired()
}

/// The display played by [`hold_shown_images`].
struct Display {
    on: bool,
    /// `(queue, swapchain, image)` on show: presented by the engine, not yet
    /// passed on to the driver.
    shown: Option<(Handle, Handle, u32)>,
}

static DISPLAY: Mutex<Display> = Mutex::new(Display { on: false, shown: None });

fn display() -> MutexGuard<'static, Display> {
    DISPLAY.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Until the returned value is dropped, a presented image stays with the
/// display until the next one replaces it, as on a real screen. (It is passed
/// on to the driver one present late, so the driver cannot hand it out again.)
/// Create engines after this and drop them before.
pub fn hold_shown_images() -> ShownImagesHeld {
    display().on = true;
    ShownImagesHeld(())
}

/// See [`hold_shown_images`].
pub struct ShownImagesHeld(());

impl Drop for ShownImagesHeld {
    fn drop(&mut self) {
        let mut d = display();
        d.on = false;
        // The device that owned it is gone.
        d.shown = None;
    }
}

/// Passes the image on show on to the driver.
///
/// # Safety
/// The queue and the swapchain it was presented with are live.
unsafe fn show_next(shown: Option<(Handle, Handle, u32)>) -> VkResult {
    let Some((queue, swapchain, image)) = shown else { return VK_SUCCESS };
    let swapchain = VkSwapchainKHR(swapchain);
    let info = VkPresentInfoKHR { swapchainCount: 1, pSwapchains: &swapchain, pImageIndices: &image, ..VkPresentInfoKHR::new() };
    // SAFETY: per the contract above; the image was acquired and rendered, and
    // its semaphore wait has been submitted (`queue_present`).
    unsafe { (next_swapchain().vkQueuePresentKHR)(VkQueue(queue as *mut c_void), &info) }
}

fn next() -> &'static DeviceFns {
    DEVICE.get().expect("a watched command was called, so `device` was too")
}

fn next_swapchain() -> &'static SwapchainFns {
    SWAPCHAIN.get().expect("a watched command was called, so `swapchain` was too")
}

/// A device's command table with the watched commands put in front.
///
/// Like the call counters, this supports one Vulkan driver per process: the
/// commands of the first table are the ones called.
///
/// # Safety
/// `table` holds the driver's commands.
#[must_use]
pub unsafe fn device(table: DeviceFns) -> DeviceFns {
    drop(watch());
    DEVICE.get_or_init(|| table);
    DeviceFns {
        vkGetDeviceQueue: get_device_queue,
        vkDeviceWaitIdle: device_wait_idle,
        vkBeginCommandBuffer: begin_command_buffer,
        vkEndCommandBuffer: end_command_buffer,
        vkCmdBeginRenderPass: cmd_begin_render_pass,
        vkCmdBindPipeline: cmd_bind_pipeline,
        vkCmdCopyImageToBuffer: cmd_copy_image_to_buffer,
        vkQueueSubmit: queue_submit,
        vkWaitForFences: wait_for_fences,
        vkResetFences: reset_fences,
        vkDestroyFence: destroy_fence,
        vkDestroySemaphore: destroy_semaphore,
        vkDestroyPipeline: destroy_pipeline,
        vkDestroyFramebuffer: destroy_framebuffer,
        vkDestroyRenderPass: destroy_render_pass,
        vkDestroyBuffer: destroy_buffer,
        vkDestroyImage: destroy_image,
        vkDestroyImageView: destroy_image_view,
        vkDestroyCommandPool: destroy_command_pool,
        vkAllocateCommandBuffers: allocate_command_buffers,
        vkCreateFramebuffer: create_framebuffer,
        ..table
    }
}

/// The same for the swapchain commands.
///
/// # Safety
/// `table` holds the driver's commands.
#[must_use]
pub unsafe fn swapchain(table: SwapchainFns) -> SwapchainFns {
    drop(watch());
    SWAPCHAIN.get_or_init(|| table);
    SwapchainFns {
        vkAcquireNextImageKHR: acquire_next_image,
        vkQueuePresentKHR: queue_present,
        vkDestroySwapchainKHR: destroy_swapchain,
        ..table
    }
}

/// `count` handles behind `items`, as numbers.
///
/// # Safety
/// `items` points to `count` readable values, or `count` is 0.
unsafe fn list<T: Copy>(items: *const T, count: u32, number: impl Fn(T) -> Handle) -> List {
    assert!(count as usize <= MAX_LIST, "atlas_vk::trace::order watches at most {MAX_LIST} handles per list");
    let mut out = List::default();
    for (i, slot) in out.items.iter_mut().enumerate().take(count as usize) {
        // SAFETY: `i < count`, per the contract above.
        *slot = number(unsafe { *items.add(i) });
    }
    out.len = count as usize;
    out
}

fn command(c: VkCommandBuffer) -> Handle {
    c.0 as Handle
}

// Every function below stands for the Vulkan command it is named after. Its
// caller upholds that command's contract; the function reads what the command
// itself may read, tells the watch, and passes the arguments on unchanged.

unsafe extern "system" fn get_device_queue(device: VkDevice, family: u32, index: u32, queue: *mut VkQueue) {
    // SAFETY: see above; the driver has written `*queue` when it returns.
    unsafe {
        (next().vkGetDeviceQueue)(device, family, index, queue);
        watch().queue_of(device.0 as Handle, (*queue).0 as Handle);
    }
}

unsafe extern "system" fn device_wait_idle(device: VkDevice) -> VkResult {
    // The engine waits before it replaces or destroys a swapchain, so the
    // image on show still has one here.
    let shown = display().shown.take();
    // SAFETY: see above.
    let result = unsafe {
        show_next(shown);
        (next().vkDeviceWaitIdle)(device)
    };
    if matches!(result, VK_SUCCESS | VK_ERROR_DEVICE_LOST) {
        watch().idle(device.0 as Handle);
    }
    result
}

unsafe extern "system" fn allocate_command_buffers(
    device: VkDevice,
    info: *const VkCommandBufferAllocateInfo,
    out: *mut VkCommandBuffer,
) -> VkResult {
    // SAFETY: see above; `info` is readable, and the driver has written as many
    // handles as it asks for when it reports success.
    unsafe {
        let result = (next().vkAllocateCommandBuffers)(device, info, out);
        if result == VK_SUCCESS {
            for i in 0..(*info).commandBufferCount as usize {
                watch().allocated((*info).commandPool.0, command(*out.add(i)));
            }
        }
        result
    }
}

unsafe extern "system" fn create_framebuffer(
    device: VkDevice,
    info: *const VkFramebufferCreateInfo,
    alloc: *const c_void,
    out: *mut VkFramebuffer,
) -> VkResult {
    // SAFETY: see above; `info` is readable with as many views as it states,
    // and the driver has written `*out` when it reports success.
    unsafe {
        let result = (next().vkCreateFramebuffer)(device, info, alloc, out);
        if result == VK_SUCCESS {
            let views = list((*info).pAttachments, (*info).attachmentCount, |v| v.0);
            for view in views.iter() {
                watch().framebuffer_of((*out).0, view);
            }
        }
        result
    }
}

unsafe extern "system" fn destroy_image_view(device: VkDevice, view: VkImageView, alloc: *const c_void) {
    watch().destroy_view(view.0);
    // SAFETY: see above.
    unsafe { (next().vkDestroyImageView)(device, view, alloc) }
}

unsafe extern "system" fn destroy_command_pool(device: VkDevice, pool: VkCommandPool, alloc: *const c_void) {
    watch().destroy_pool(pool.0);
    // SAFETY: see above.
    unsafe { (next().vkDestroyCommandPool)(device, pool, alloc) }
}

unsafe extern "system" fn begin_command_buffer(cmd: VkCommandBuffer, info: *const VkCommandBufferBeginInfo) -> VkResult {
    // SAFETY: see above; `info` is readable.
    unsafe {
        if (*info).flags & VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT != 0 {
            watch().begin_once(command(cmd));
        } else {
            watch().begin(command(cmd));
        }
        (next().vkBeginCommandBuffer)(cmd, info)
    }
}

unsafe extern "system" fn end_command_buffer(cmd: VkCommandBuffer) -> VkResult {
    // SAFETY: see above.
    let result = unsafe { (next().vkEndCommandBuffer)(cmd) };
    if result == VK_SUCCESS {
        watch().end(command(cmd));
    }
    result
}

unsafe extern "system" fn cmd_begin_render_pass(cmd: VkCommandBuffer, info: *const VkRenderPassBeginInfo, contents: u32) {
    // SAFETY: see above; `info` is readable.
    unsafe {
        let (pass, framebuffer) = ((*info).renderPass, (*info).framebuffer);
        let mut w = watch();
        w.uses(command(cmd), "render pass", pass.0);
        w.uses(command(cmd), "framebuffer", framebuffer.0);
        drop(w);
        (next().vkCmdBeginRenderPass)(cmd, info, contents);
    }
}

unsafe extern "system" fn cmd_bind_pipeline(cmd: VkCommandBuffer, bind_point: u32, pipeline: VkPipeline) {
    watch().uses(command(cmd), "pipeline", pipeline.0);
    // SAFETY: see above.
    unsafe { (next().vkCmdBindPipeline)(cmd, bind_point, pipeline) }
}

unsafe extern "system" fn cmd_copy_image_to_buffer(
    cmd: VkCommandBuffer,
    image: VkImage,
    layout: u32,
    buffer: VkBuffer,
    count: u32,
    regions: *const VkBufferImageCopy,
) {
    let mut w = watch();
    w.uses(command(cmd), "image", image.0);
    w.uses(command(cmd), "buffer", buffer.0);
    drop(w);
    // SAFETY: see above.
    unsafe { (next().vkCmdCopyImageToBuffer)(cmd, image, layout, buffer, count, regions) }
}

unsafe extern "system" fn queue_submit(queue: VkQueue, count: u32, infos: *const VkSubmitInfo, fence: VkFence) -> VkResult {
    assert!(count == 1, "atlas_vk::trace::order watches one batch per submission");
    // SAFETY: see above; `infos` points to one readable structure whose lists
    // have the lengths it states.
    let (commands, waits, signals) = unsafe {
        let info = &*infos;
        (
            list(info.pCommandBuffers, info.commandBufferCount, command),
            list(info.pWaitSemaphores, info.waitSemaphoreCount, |s| s.0),
            list(info.pSignalSemaphores, info.signalSemaphoreCount, |s| s.0),
        )
    };
    let lists = (&commands.items[..commands.len], &waits.items[..waits.len], &signals.items[..signals.len]);
    watch().submit(lists.0, lists.1, lists.2, fence.0);
    // SAFETY: see above.
    let result = unsafe { (next().vkQueueSubmit)(queue, count, infos, fence) };
    if result == VK_SUCCESS {
        watch().submitted(queue.0 as Handle, lists.0, lists.1, lists.2, fence.0);
    }
    result
}

unsafe extern "system" fn wait_for_fences(device: VkDevice, count: u32, fences: *const VkFence, all: VkBool32, timeout: u64) -> VkResult {
    // SAFETY: see above; `fences` points to `count` handles.
    let waited = unsafe { list(fences, count, |f| f.0) };
    for f in waited.iter() {
        watch().wait(f);
    }
    // SAFETY: see above.
    let result = unsafe { (next().vkWaitForFences)(device, count, fences, all, timeout) };
    if result == VK_SUCCESS && (all != 0 || count == 1) {
        for f in waited.iter() {
            watch().passed(f);
        }
    }
    if result == VK_ERROR_DEVICE_LOST {
        watch().idle(device.0 as Handle);
    }
    result
}

unsafe extern "system" fn reset_fences(device: VkDevice, count: u32, fences: *const VkFence) -> VkResult {
    // SAFETY: see above; `fences` points to `count` handles.
    let reset = unsafe { list(fences, count, |f| f.0) };
    // SAFETY: see above.
    let result = unsafe { (next().vkResetFences)(device, count, fences) };
    // After a failure the fence is what it was, and may be waited for again.
    if result == VK_SUCCESS {
        for f in reset.iter() {
            watch().reset(f);
        }
    }
    result
}

unsafe extern "system" fn destroy_fence(device: VkDevice, fence: VkFence, alloc: *const c_void) {
    watch().destroy_fence(fence.0);
    // SAFETY: see above.
    unsafe { (next().vkDestroyFence)(device, fence, alloc) }
}

unsafe extern "system" fn destroy_semaphore(device: VkDevice, semaphore: VkSemaphore, alloc: *const c_void) {
    watch().destroy_semaphore(semaphore.0);
    // SAFETY: see above.
    unsafe { (next().vkDestroySemaphore)(device, semaphore, alloc) }
}

macro_rules! destroyers {
    ($( $name:ident: $command:ident($handle:ty), $kind:literal; )*) => {$(
        unsafe extern "system" fn $name(device: VkDevice, object: $handle, alloc: *const c_void) {
            watch().destroy($kind, object.0);
            // SAFETY: see above.
            unsafe { (next().$command)(device, object, alloc) }
        }
    )*};
}

destroyers! {
    destroy_pipeline: vkDestroyPipeline(VkPipeline), "pipeline";
    destroy_framebuffer: vkDestroyFramebuffer(VkFramebuffer), "framebuffer";
    destroy_render_pass: vkDestroyRenderPass(VkRenderPass), "render pass";
    destroy_buffer: vkDestroyBuffer(VkBuffer), "buffer";
    destroy_image: vkDestroyImage(VkImage), "image";
}

unsafe extern "system" fn acquire_next_image(
    device: VkDevice,
    swapchain: VkSwapchainKHR,
    timeout: u64,
    semaphore: VkSemaphore,
    fence: VkFence,
    index: *mut u32,
) -> VkResult {
    watch().acquire(semaphore.0);
    // SAFETY: see above; the driver has written `*index` on success.
    unsafe {
        let result = (next_swapchain().vkAcquireNextImageKHR)(device, swapchain, timeout, semaphore, fence, index);
        if matches!(result, VK_SUCCESS | VK_SUBOPTIMAL_KHR) {
            watch().acquired(swapchain.0, *index, semaphore.0);
        }
        result
    }
}

unsafe extern "system" fn queue_present(queue: VkQueue, info: *const VkPresentInfoKHR) -> VkResult {
    // SAFETY: see above; `info` is readable and its lists have the lengths it
    // states.
    let (swapchain, image, waits) = unsafe {
        let info = &*info;
        assert!(info.swapchainCount == 1, "atlas_vk::trace::order watches one swapchain per present");
        ((*info.pSwapchains).0, *info.pImageIndices, list(info.pWaitSemaphores, info.waitSemaphoreCount, |s| s.0))
    };
    let waits = &waits.items[..waits.len];
    watch().present(swapchain, image, waits);
    let result = if display().on {
        let before = display().shown.replace((queue.0 as Handle, swapchain, image));
        // SAFETY: see above; an empty submission does the semaphore wait that
        // the late present will no longer do. `stages` is as long as the list.
        unsafe {
            let stages = [VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT; MAX_LIST];
            let wait = VkSubmitInfo {
                waitSemaphoreCount: (*info).waitSemaphoreCount,
                pWaitSemaphores: (*info).pWaitSemaphores,
                pWaitDstStageMask: stages.as_ptr(),
                ..VkSubmitInfo::new()
            };
            match (next().vkQueueSubmit)(queue, 1, &wait, VkFence::NULL) {
                VK_SUCCESS => show_next(before),
                error => error,
            }
        }
    } else {
        // SAFETY: see above.
        unsafe { (next_swapchain().vkQueuePresentKHR)(queue, info) }
    };
    if matches!(result, VK_SUCCESS | VK_SUBOPTIMAL_KHR | VK_ERROR_OUT_OF_DATE_KHR | VK_ERROR_SURFACE_LOST_KHR) {
        watch().presented(queue.0 as Handle, swapchain, image, waits);
    }
    result
}

unsafe extern "system" fn destroy_swapchain(device: VkDevice, swapchain: VkSwapchainKHR, alloc: *const c_void) {
    watch().destroy_swapchain(swapchain.0);
    display().shown.take_if(|(_, shown_from, _)| *shown_from == swapchain.0);
    // SAFETY: see above.
    unsafe { (next_swapchain().vkDestroySwapchainKHR)(device, swapchain, alloc) }
}
