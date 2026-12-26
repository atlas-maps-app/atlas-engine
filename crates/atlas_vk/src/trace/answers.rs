//! Makes the driver answer what it never answers by itself (`trace` feature,
//! tests only).
//!
//! A CPU driver without a window never runs out of memory, never finds a
//! swapchain out of date and never loses a surface. What an engine does then
//! is code like any other and has to be tested; this puts the words into the
//! driver's mouth.
//!
//! [`answer`] replaces results, [`change_reports`] what the driver reports about
//! the device and the surface. A report is changed after the driver has given
//! it, so nothing that was made up ever reaches the driver by this way; what the
//! engine makes of it does.
//!
//! [`change_programs`] goes the other way: it shows the programs the engine hands
//! over, and can hand over others.
//!
//! [`hold`] has the driver take longer for a command: what comes of a wait can be asked then without a guess
//! how fast a machine is.
//!
//! [`misread`] puts a wrong pixel into pictures that are copied out of an image, as if the GPU had drawn them wrong.
//!
//! A test cannot call [`answer`] in a program that it starts. It says so in the
//! environment instead: `ATLAS_ANSWERS="vkAllocateMemory 5 1 -2"` are the command,
//! `after`, `times` and `result` of one [`Answer`] that is not `done`. And `ATLAS_VENDOR=4112` is who has made the GPU
//! ([`Report::Device`]).

use super::super::*;
use alloc::{boxed::Box, vec, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use core::time::Duration;
use std::sync::{Mutex, MutexGuard, Once, OnceLock};

/// What to answer, to which call.
#[derive(Clone, Copy, Debug)]
pub struct Answer {
    /// The command, by its Vulkan name. One that returns nothing cannot be
    /// answered for. For `vkGetDeviceProcAddr`, which returns a pointer, every
    /// answer is null: the driver does not have the command asked for.
    pub command: &'static str,
    /// Calls to let through first.
    pub after: u64,
    /// How many calls get the answer.
    pub times: u64,
    pub result: VkResult,
    /// Whether the driver does its work first and only its answer is replaced
    /// (a present that is "suboptimal"), or never hears of the call (one that
    /// failed).
    pub done: bool,
}

type Change = Box<dyn FnMut(&mut VkSurfaceCapabilitiesKHR) + Send>;

static ANY: AtomicBool = AtomicBool::new(false);
static GIVEN: AtomicU64 = AtomicU64::new(0);
static ANSWERS: Mutex<Vec<Answer>> = Mutex::new(Vec::new());
static CAPABILITIES: Mutex<Option<Change>> = Mutex::new(None);

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Changes the driver's answers until the returned value is dropped.
#[must_use]
pub fn answer(answers: &[Answer]) -> Answering {
    lock(&ANSWERS).extend_from_slice(answers);
    ANY.store(true, Ordering::Release);
    Answering { before: GIVEN.load(Ordering::Relaxed) }
}

/// See [`answer`]. Dropping it, the driver speaks for itself again.
pub struct Answering {
    before: u64,
}

impl Answering {
    /// How many answers have been given in the driver's place.
    pub fn given(&self) -> u64 {
        GIVEN.load(Ordering::Relaxed) - self.before
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        ANY.store(false, Ordering::Release);
        lock(&ANSWERS).clear();
    }
}

/// The answer that the environment asks for. See the module documentation.
fn answer_from_outside() {
    let Ok(text) = std::env::var("ATLAS_ANSWERS") else { return };
    let words: Vec<&'static str> = text.leak().split_whitespace().collect();
    let [command, after, times, result] = words[..] else { panic!("ATLAS_ANSWERS takes four words, not {words:?}") };
    let number = |word: &str| word.parse::<i64>().unwrap_or_else(|_| panic!("ATLAS_ANSWERS: {word} is no number"));
    let (after, times, result) = (number(after) as u64, number(times) as u64, number(result) as VkResult);
    lock(&ANSWERS).push(Answer { command, after, times, result, done: false });
    ANY.store(true, Ordering::Release);
}

/// Who has made the GPU, if the environment says so.
fn vendor_from_outside() -> Option<u32> {
    let number = std::env::var("ATLAS_VENDOR").ok()?;
    Some(number.parse().unwrap_or_else(|_| panic!("ATLAS_VENDOR: {number} is no number")))
}

static HELD: Mutex<Option<(&'static str, Duration)>> = Mutex::new(None);

/// Every call of this command takes so much longer, until the returned value is dropped: as if the GPU had
/// so much more to do, for a wait.
#[must_use]
pub fn hold(command: &'static str, time: Duration) -> Holding {
    *lock(&HELD) = Some((command, time));
    Holding(())
}

/// See [`hold`].
pub struct Holding(());

impl Drop for Holding {
    fn drop(&mut self) {
        *lock(&HELD) = None;
    }
}

/// The answer for this call of `command`, if one is due.
pub(super) fn due(command: &str) -> Option<Answer> {
    static ASKED: Once = Once::new();
    ASKED.call_once(answer_from_outside);
    let held = *lock(&HELD);
    if let Some((_, time)) = held.filter(|(held, _)| *held == command) {
        std::thread::sleep(time);
    }
    if !ANY.load(Ordering::Acquire) {
        return None;
    }
    let mut answers = lock(&ANSWERS);
    let a = answers.iter_mut().find(|a| a.command == command && a.times > 0)?;
    if a.after > 0 {
        a.after -= 1;
        return None;
    }
    a.times -= 1;
    GIVEN.fetch_add(1, Ordering::Relaxed);
    Some(*a)
}

/// A return type of a Vulkan command.
pub trait Returned: Sized {
    fn from_result(_: VkResult) -> Option<Self> {
        None
    }
}
impl Returned for () {}
impl Returned for *const c_void {
    fn from_result(_: VkResult) -> Option<Self> {
        Some(core::ptr::null())
    }
}
impl Returned for VkResult {
    fn from_result(result: VkResult) -> Option<Self> {
        Some(result)
    }
}

/// Changes what the driver says about a surface (its size, its transform, what
/// it can be used for) until the returned value is dropped.
#[must_use]
pub fn change_surface_capabilities(change: impl FnMut(&mut VkSurfaceCapabilitiesKHR) + Send + 'static) -> CapabilitiesChanged {
    *lock(&CAPABILITIES) = Some(Box::new(change));
    CapabilitiesChanged(())
}

/// See [`change_surface_capabilities`].
pub struct CapabilitiesChanged(());

impl Drop for CapabilitiesChanged {
    fn drop(&mut self) {
        *lock(&CAPABILITIES) = None;
    }
}

/// Something the driver has reported, for [`change_reports`].
pub enum Report<'a> {
    Device(&'a mut VkPhysicalDeviceProperties),
    QueueFamilies(&'a mut Vec<VkQueueFamilyProperties>),
    Memory(&'a mut VkPhysicalDeviceMemoryProperties),
    /// What can be done with a format.
    Format(u32, &'a mut VkFormatProperties),
    /// What an image of a certain format and usage may be.
    Image(&'a mut VkImageFormatProperties),
    SurfaceFormats(&'a mut Vec<VkSurfaceFormatKHR>),
    PresentModes(&'a mut Vec<u32>),
    /// How many images a swapchain has. Whatever is said here, no more handles
    /// are written than the driver really has.
    SwapchainImages(&'a mut u32),
    /// What the clock of the GPU said, in its ticks, whenever that is read: here
    /// first when it began with a frame, and then when it was done with it.
    Times(&'a mut [u64]),
}

type ChangeReport = Box<dyn FnMut(Report<'_>) + Send>;

static REPORTS: Mutex<Option<ChangeReport>> = Mutex::new(None);

/// Changes what the driver reports until the returned value is dropped.
#[must_use]
pub fn change_reports(change: impl FnMut(Report<'_>) + Send + 'static) -> ReportsChanged {
    *lock(&REPORTS) = Some(Box::new(change));
    ReportsChanged(())
}

/// See [`change_reports`].
pub struct ReportsChanged(());

impl Drop for ReportsChanged {
    fn drop(&mut self) {
        *lock(&REPORTS) = None;
    }
}

fn change(report: Report<'_>) {
    if let Some(change) = lock(&REPORTS).as_mut() {
        change(report);
    }
}

type ChangeProgram = Box<dyn FnMut(&[u32]) -> Option<Vec<u32>> + Send>;

static PROGRAMS: Mutex<Option<ChangeProgram>> = Mutex::new(None);

/// Shows every program (SPIR-V) on its way into the driver to `change`, until
/// the returned value is dropped. If `change` returns another one, the driver
/// gets that. (No driver validates it. Like an [`answer`] that is not true, a
/// program that is not valid can bring the process down; only tests can do this.)
#[must_use]
pub fn change_programs(change: impl FnMut(&[u32]) -> Option<Vec<u32>> + Send + 'static) -> ProgramsChanged {
    *lock(&PROGRAMS) = Some(Box::new(change));
    ProgramsChanged(())
}

/// See [`change_programs`].
pub struct ProgramsChanged(());

impl Drop for ProgramsChanged {
    fn drop(&mut self) {
        *lock(&PROGRAMS) = None;
    }
}

/// Every how manieth picture, and how many there were already.
static MISREAD: Mutex<Option<(u64, u64)>> = Mutex::new(None);

/// Every so manieth picture that is copied out of an image into a buffer is wrong in one pixel, until the returned value is dropped: the
/// one in its middle looks like the one in its first corner. (For images with four bytes to a pixel.)
#[must_use]
pub fn misread(every: u64) -> Misreading {
    *lock(&MISREAD) = Some((every, 0));
    Misreading(())
}

/// See [`misread`].
pub struct Misreading(());

impl Drop for Misreading {
    fn drop(&mut self) {
        *lock(&MISREAD) = None;
    }
}

static DEVICE: OnceLock<DeviceFns> = OnceLock::new();
static INSTANCE: OnceLock<InstanceFns> = OnceLock::new();
static SURFACE: OnceLock<SurfaceFns> = OnceLock::new();
static SWAPCHAIN: OnceLock<SwapchainFns> = OnceLock::new();
static TIMING: OnceLock<TimingFns> = OnceLock::new();

/// The instance's commands with [`change_reports`] put in between.
///
/// # Safety
/// `table` holds the driver's commands. One driver per process.
#[must_use]
pub unsafe fn instance(table: InstanceFns) -> InstanceFns {
    INSTANCE.get_or_init(|| table);
    InstanceFns {
        vkGetPhysicalDeviceProperties: device_properties,
        vkGetPhysicalDeviceQueueFamilyProperties: queue_families,
        vkGetPhysicalDeviceMemoryProperties: memory_properties,
        vkGetPhysicalDeviceFormatProperties: format_properties,
        vkGetPhysicalDeviceImageFormatProperties: image_format_properties,
        ..table
    }
}

/// The device's commands with [`change_programs`] and [`misread`] put in between.
///
/// # Safety
/// `table` holds the driver's commands. One driver per process.
#[must_use]
pub unsafe fn device(table: DeviceFns) -> DeviceFns {
    DEVICE.get_or_init(|| table);
    DeviceFns { vkCreateShaderModule: create_shader_module, vkCmdCopyImageToBuffer: copy_image_to_buffer, ..table }
}

/// The surface commands with [`change_surface_capabilities`] and
/// [`change_reports`] put in between.
///
/// # Safety
/// `table` holds the driver's commands. One driver per process.
#[must_use]
pub unsafe fn surface(table: SurfaceFns) -> SurfaceFns {
    SURFACE.get_or_init(|| table);
    SurfaceFns {
        vkGetPhysicalDeviceSurfaceCapabilitiesKHR: capabilities,
        vkGetPhysicalDeviceSurfaceFormatsKHR: surface_formats,
        vkGetPhysicalDeviceSurfacePresentModesKHR: present_modes,
        ..table
    }
}

/// The swapchain commands with [`change_reports`] put in between.
///
/// # Safety
/// `table` holds the driver's commands. One driver per process.
#[must_use]
pub unsafe fn swapchain(table: SwapchainFns) -> SwapchainFns {
    SWAPCHAIN.get_or_init(|| table);
    SwapchainFns { vkGetSwapchainImagesKHR: swapchain_images, ..table }
}

/// The commands for timing the GPU with [`change_reports`] put in between.
///
/// # Safety
/// `table` holds the driver's commands. One driver per process.
#[must_use]
pub unsafe fn timing(table: TimingFns) -> TimingFns {
    TIMING.get_or_init(|| table);
    TimingFns { vkGetQueryPoolResults: query_results, ..table }
}

fn next() -> &'static InstanceFns {
    INSTANCE.get().expect("called through a table made by `instance`")
}

// Every function below stands for the Vulkan command it is named after. Its
// caller upholds that command's contract, so an out-pointer is valid for
// writes, and it is written when the driver has returned (successfully).

unsafe extern "system" fn capabilities(device: VkPhysicalDevice, surface: VkSurfaceKHR, out: *mut VkSurfaceCapabilitiesKHR) -> VkResult {
    let next = SURFACE.get().expect("called through a table made by `surface`");
    // SAFETY: see above.
    unsafe {
        let result = (next.vkGetPhysicalDeviceSurfaceCapabilitiesKHR)(device, surface, out);
        if result == VK_SUCCESS {
            if let Some(change) = lock(&CAPABILITIES).as_mut() {
                change(&mut *out);
            }
        }
        result
    }
}

unsafe extern "system" fn create_shader_module(
    device: VkDevice,
    info: *const VkShaderModuleCreateInfo,
    alloc: *const c_void,
    out: *mut VkShaderModule,
) -> VkResult {
    let next = DEVICE.get().expect("called through a table made by `device`").vkCreateShaderModule;
    // SAFETY: see above; the code is `codeSize` bytes in whole words. Another
    // program lives until the driver has returned.
    unsafe {
        let program = core::slice::from_raw_parts((*info).pCode, (*info).codeSize / 4);
        let other = lock(&PROGRAMS).as_mut().and_then(|change| change(program));
        let program = other.as_deref().unwrap_or(program);
        let info = VkShaderModuleCreateInfo { codeSize: size_of_val(program), pCode: program.as_ptr(), ..*info };
        next(device, &info, alloc, out)
    }
}

unsafe extern "system" fn copy_image_to_buffer(
    cmd: VkCommandBuffer,
    image: VkImage,
    layout: u32,
    buffer: VkBuffer,
    count: u32,
    regions: *const VkBufferImageCopy,
) {
    let next = DEVICE.get().expect("called through a table made by `device`");
    // SAFETY: see above.
    unsafe { (next.vkCmdCopyImageToBuffer)(cmd, image, layout, buffer, count, regions) };
    let is_wrong = lock(&MISREAD).as_mut().is_some_and(|(every, already)| {
        *already += 1;
        *already % *every == 0
    });
    if is_wrong {
        // SAFETY: see above; there is one region at least, and the buffer has room for all of it.
        let all = unsafe { *regions };
        let VkExtent3D { width, height, .. } = all.imageExtent;
        let middle = u64::from(height / 2) * u64::from(width) + u64::from(width / 2);
        let one = VkBufferImageCopy {
            bufferOffset: all.bufferOffset + 4 * middle,
            imageExtent: VkExtent3D { width: 1, height: 1, depth: 1 },
            ..all
        };
        let again = VkMemoryBarrier {
            srcAccessMask: VK_ACCESS_TRANSFER_WRITE_BIT,
            dstAccessMask: VK_ACCESS_TRANSFER_WRITE_BIT,
            ..VkMemoryBarrier::new()
        };
        let (stage, none) = (VK_PIPELINE_STAGE_TRANSFER_BIT, core::ptr::null());
        // SAFETY: the same image, layout and buffer as the caller's, with one pixel that is in both. It is written after the others.
        unsafe {
            (next.vkCmdPipelineBarrier)(cmd, stage, stage, 0, 1, &again, 0, none, 0, core::ptr::null());
            (next.vkCmdCopyImageToBuffer)(cmd, image, layout, buffer, 1, &one);
        }
    }
}

unsafe extern "system" fn device_properties(device: VkPhysicalDevice, out: *mut VkPhysicalDeviceProperties) {
    // SAFETY: see above.
    unsafe {
        (next().vkGetPhysicalDeviceProperties)(device, out);
        if let Some(vendor) = vendor_from_outside() {
            (*out).vendorID = vendor;
        }
        change(Report::Device(&mut *out));
    }
}

unsafe extern "system" fn memory_properties(device: VkPhysicalDevice, out: *mut VkPhysicalDeviceMemoryProperties) {
    // SAFETY: see above.
    unsafe {
        (next().vkGetPhysicalDeviceMemoryProperties)(device, out);
        change(Report::Memory(&mut *out));
    }
}

unsafe extern "system" fn format_properties(device: VkPhysicalDevice, format: u32, out: *mut VkFormatProperties) {
    // SAFETY: see above.
    unsafe {
        (next().vkGetPhysicalDeviceFormatProperties)(device, format, out);
        change(Report::Format(format, &mut *out));
    }
}

unsafe extern "system" fn image_format_properties(
    device: VkPhysicalDevice,
    format: u32,
    kind: u32,
    tiling: u32,
    usage: VkFlags,
    flags: VkFlags,
    out: *mut VkImageFormatProperties,
) -> VkResult {
    // SAFETY: see above.
    unsafe {
        let result = (next().vkGetPhysicalDeviceImageFormatProperties)(device, format, kind, tiling, usage, flags, out);
        if result == VK_SUCCESS {
            change(Report::Image(&mut *out));
        }
        result
    }
}

/// Hands a list over the way Vulkan does: its length if `out` is null, else as
/// much as there is room for. Returns whether that was all of it.
///
/// # Safety
/// `count` can be read and written; `out` is null or has room for `*count`.
pub(super) unsafe fn hand_over<T: Copy>(list: &[T], count: *mut u32, out: *mut T) -> bool {
    // SAFETY: per the contract above; never more than there is room for.
    unsafe {
        if out.is_null() {
            *count = list.len() as u32;
            return true;
        }
        let n = list.len().min(*count as usize);
        core::ptr::copy_nonoverlapping(list.as_ptr(), out, n);
        *count = n as u32;
        n == list.len()
    }
}

unsafe extern "system" fn queue_families(device: VkPhysicalDevice, count: *mut u32, out: *mut VkQueueFamilyProperties) {
    let ask = next().vkGetPhysicalDeviceQueueFamilyProperties;
    let mut n = 0;
    // SAFETY: see above; the list has the length the driver asked for.
    unsafe {
        ask(device, &mut n, core::ptr::null_mut());
        let mut list = vec![VkQueueFamilyProperties::zeroed(); n as usize];
        ask(device, &mut n, list.as_mut_ptr());
        change(Report::QueueFamilies(&mut list));
        hand_over(&list, count, out);
    }
}

unsafe extern "system" fn surface_formats(
    device: VkPhysicalDevice,
    surface: VkSurfaceKHR,
    count: *mut u32,
    out: *mut VkSurfaceFormatKHR,
) -> VkResult {
    let ask = SURFACE.get().expect("called through a table made by `surface`").vkGetPhysicalDeviceSurfaceFormatsKHR;
    let mut n = 0;
    // SAFETY: see above; the list has the length the driver asked for.
    unsafe {
        let mut result = ask(device, surface, &mut n, core::ptr::null_mut());
        let mut list = vec![VkSurfaceFormatKHR::zeroed(); n as usize];
        if result == VK_SUCCESS {
            result = ask(device, surface, &mut n, list.as_mut_ptr());
        }
        if result != VK_SUCCESS {
            return result;
        }
        change(Report::SurfaceFormats(&mut list));
        if hand_over(&list, count, out) { VK_SUCCESS } else { VK_INCOMPLETE }
    }
}

unsafe extern "system" fn present_modes(device: VkPhysicalDevice, surface: VkSurfaceKHR, count: *mut u32, out: *mut u32) -> VkResult {
    let ask = SURFACE.get().expect("called through a table made by `surface`").vkGetPhysicalDeviceSurfacePresentModesKHR;
    let mut n = 0;
    // SAFETY: see above; the list has the length the driver asked for.
    unsafe {
        let mut result = ask(device, surface, &mut n, core::ptr::null_mut());
        let mut list = vec![0; n as usize];
        if result == VK_SUCCESS {
            result = ask(device, surface, &mut n, list.as_mut_ptr());
        }
        if result != VK_SUCCESS {
            return result;
        }
        change(Report::PresentModes(&mut list));
        if hand_over(&list, count, out) { VK_SUCCESS } else { VK_INCOMPLETE }
    }
}

unsafe extern "system" fn swapchain_images(device: VkDevice, swapchain: VkSwapchainKHR, count: *mut u32, out: *mut VkImage) -> VkResult {
    let ask = SWAPCHAIN.get().expect("called through a table made by `swapchain`").vkGetSwapchainImagesKHR;
    // SAFETY: see above. The driver writes as many handles as it has, whatever
    // number the engine was told: a caller that believes the number and brings
    // too short an array comes to no harm here.
    unsafe {
        let mut real = 0;
        let mut result = ask(device, swapchain, &mut real, core::ptr::null_mut());
        if result == VK_SUCCESS && !out.is_null() {
            real = real.min(*count);
            result = ask(device, swapchain, &mut real, out);
        }
        if matches!(result, VK_SUCCESS | VK_INCOMPLETE) {
            *count = real;
            change(Report::SwapchainImages(&mut *count));
        }
        result
    }
}

#[allow(clippy::too_many_arguments)] // so many has Vulkan's
unsafe extern "system" fn query_results(
    device: VkDevice,
    pool: VkQueryPool,
    first: u32,
    count: u32,
    size: usize,
    out: *mut c_void,
    stride: VkDeviceSize,
    flags: VkFlags,
) -> VkResult {
    let ask = TIMING.get().expect("called through a table made by `timing`").vkGetQueryPoolResults;
    // SAFETY: see above. Asked for in this way, and there, they are `count`
    // numbers of 64 bits, one after the other.
    unsafe {
        let result = ask(device, pool, first, count, size, out, stride, flags);
        if (result, stride, flags) == (VK_SUCCESS, size_of::<u64>() as VkDeviceSize, VK_QUERY_RESULT_64_BIT) {
            change(Report::Times(core::slice::from_raw_parts_mut(out.cast(), count as usize)));
        }
        result
    }
}
