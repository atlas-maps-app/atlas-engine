//! Makes the driver answer what it never answers by itself (`trace` feature,
//! tests only).
//!
//! A CPU driver without a window never runs out of memory, never finds a
//! swapchain out of date and never loses a surface. What an engine does then
//! is code like any other and has to be tested; this puts the words into the
//! driver's mouth.

use super::super::*;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

/// What to answer, to which call.
#[derive(Clone, Copy, Debug)]
pub struct Answer {
    /// The command, by its Vulkan name. One that returns no `VkResult` cannot
    /// be answered for.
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

/// The answer for this call of `command`, if one is due.
pub(super) fn due(command: &str) -> Option<Answer> {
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
impl Returned for *const c_void {}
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

static SURFACE: std::sync::OnceLock<SurfaceFns> = std::sync::OnceLock::new();

/// The surface commands with [`change_surface_capabilities`] put in between.
///
/// # Safety
/// `table` holds the driver's commands. One driver per process.
#[must_use]
pub unsafe fn surface(table: SurfaceFns) -> SurfaceFns {
    SURFACE.get_or_init(|| table);
    SurfaceFns { vkGetPhysicalDeviceSurfaceCapabilitiesKHR: capabilities, ..table }
}

unsafe extern "system" fn capabilities(device: VkPhysicalDevice, surface: VkSurfaceKHR, out: *mut VkSurfaceCapabilitiesKHR) -> VkResult {
    let next = SURFACE.get().expect("called through a table made by `surface`");
    // SAFETY: the caller upholds the command's contract, so `out` is valid for
    // writes, and written when the driver reports success.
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
