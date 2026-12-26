//! Plays the part of Vulkan that is Android's own (`trace` feature, tests only): surfaces on
//! native windows.
//!
//! On Android the loader makes surfaces and swapchains itself, and a driver only draws into the
//! buffers that it is given. This does what that loader does, as its sources say
//! (docs/parts/android.md has the links, and says where the two could differ), on top of a
//! driver's surface without a window:
//!
//! - A window has one surface, and a surface one swapchain that is not retired.
//! - A surface knows the size of its window and how far the display is turned from when it was
//!   connected (made, or given a swapchain) or was given a picture last, not from now.
//! - The size is the one that people see, and how far the display is turned is said beside it.
//!   A present is "suboptimal" when the display is turned another way than the pictures are, and
//!   says nothing about another size.
//! - What is done with a window that is not there any more is written down as a broken rule, like
//!   those of the [`order`](super::order). On a phone it might crash, or might not.
//!
//! [`look`] keeps what is presented, turned back as the display does it: what people see.

use super::super::*;
use super::answers::hand_over;
use super::order;
use alloc::{borrow::ToOwned, format, vec, vec::Vec};
use core::ffi::CStr;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use core::time::Duration;
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError};
use std::thread::sleep;
use std::time::Instant;

/// A native window as it is at this moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// Pixels as people see them.
    pub width: u32,
    pub height: u32,
    /// How many quarter turns the display is turned, as `currentTransform` says it.
    pub turns: u32,
}

/// Says what the window at an address is like. `None`: there is none, or not any more.
pub type Ask = fn(usize) -> Option<Window>;

/// A picture as people see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The address of its window.
    pub window: usize,
    pub width: u32,
    pub height: u32,
    /// Four bytes for each pixel, row by row: red, green, blue, alpha.
    pub pixels: Vec<u8>,
    /// The display had to turn it, because it came turned another way.
    pub was_turned: bool,
    /// It had another size than the window, and was stretched.
    pub was_stretched: bool,
}

/// `VK_FORMAT_R5G6B5_UNORM_PACK16`.
const RGB565: u32 = 4;

/// With this a display tells of its pictures.
const DISPLAY_TIMING: &CStr = c"VK_GOOGLE_display_timing";

/// What Android offers. (The numbers are those of Android 13 with a window that has its usual
/// number of buffers.)
const MIN_IMAGES: u32 = 3;
const MAX_IMAGES: u32 = 64;
const LARGEST: u32 = 4096;
const FORMATS: [VkSurfaceFormatKHR; 5] = {
    const fn srgb(format: u32) -> VkSurfaceFormatKHR {
        VkSurfaceFormatKHR { format, colorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR }
    }
    [
        srgb(VK_FORMAT_R8G8B8A8_UNORM),
        srgb(VK_FORMAT_R8G8B8A8_SRGB),
        srgb(RGB565),
        srgb(VK_FORMAT_R16G16B16A16_SFLOAT),
        srgb(VK_FORMAT_A2B10G10R10_UNORM_PACK32),
    ]
};
const MODES: [u32; 2] = [VK_PRESENT_MODE_MAILBOX_KHR, VK_PRESENT_MODE_FIFO_KHR];
/// All but `INHERIT`.
const TRANSFORMS: VkFlags = 0xff;
const USAGE: VkFlags =
    VK_IMAGE_USAGE_TRANSFER_SRC_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT;

struct Surface {
    handle: VkSurfaceKHR,
    window: usize,
    /// The window as it was when this was last connected, or given a picture.
    known: Window,
    /// The one that is not retired, or null.
    swapchain: VkSwapchainKHR,
}

struct Swapchain {
    handle: VkSwapchainKHR,
    /// The address that is the handle of its device.
    device: usize,
    surface: VkSurfaceKHR,
    extent: VkExtent2D,
    /// Quarter turns of its pictures.
    turns: u32,
    images: usize,
}

struct State {
    /// Set by [`enter`]: how to ask about windows, and the driver below.
    there: Option<(Ask, &'static str)>,
    surfaces: Vec<Surface>,
    swapchains: Vec<Swapchain>,
    /// The devices that were made to ask what a display tells.
    asking: Vec<usize>,
    looking: bool,
    shown: Vec<Shown>,
}

static STATE: Mutex<State> =
    Mutex::new(State { there: None, surfaces: Vec::new(), swapchains: Vec::new(), asking: Vec::new(), looking: false, shown: Vec::new() });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// From now on this process is on Android as far as Vulkan is concerned: whoever opens it without
/// naming a library gets this, on top of the driver `library`. For good, and before anything else
/// has opened one: commands are remembered by their names ([`super::install`]).
pub fn enter(ask: Ask, library: &str) {
    state().there.get_or_insert_with(|| (ask, library.to_owned().leak()));
}

/// The driver to open, if this is Android.
pub fn library() -> Option<&'static str> {
    state().there.map(|(_, library)| library)
}

/// What Vulkan is entered by: `driver` itself, or on Android what stands before it.
pub fn entry(driver: GetInstanceProcAddr) -> GetInstanceProcAddr {
    if state().there.is_none() {
        return driver;
    }
    DRIVER.get_or_init(|| driver);
    get_instance_proc_addr
}

/// Whether to keep the pictures that are shown from now on (see [`shown`]).
pub fn look(on: bool) {
    let mut state = state();
    state.looking = on;
    state.shown.clear();
}

/// What people see in the window at this address: the last picture since [`look`].
pub fn shown(window: usize) -> Option<Shown> {
    state().shown.iter().find(|shown| shown.window == window).cloned()
}

/// How many surfaces there are for the window at this address.
pub fn surfaces(window: usize) -> usize {
    state().surfaces.iter().filter(|surface| surface.window == window).count()
}

/// The display, while somebody else has it.
static DISPLAY: Mutex<()> = Mutex::new(());
static WAITING: AtomicBool = AtomicBool::new(false);
/// How many images it has to spare. (The largest number there is does not get smaller.)
static SPARE: AtomicU64 = AtomicU64::new(u64::MAX);

/// As long as somebody has what this returns the display has no image to spare: whoever asks for
/// one is held up in the middle of a frame, for as long as they said that they would wait.
pub fn busy() -> MutexGuard<'static, ()> {
    DISPLAY.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// As long as somebody has this, the display has no more images to spare than they let it have. So
/// whoever draws can be taken from one picture to the next.
pub struct Rationed(());

/// So many, to begin with.
pub fn ration(images: u64) -> Rationed {
    SPARE.store(images, Ordering::Relaxed);
    Rationed(())
}

impl Rationed {
    pub fn more(&self, images: u64) {
        SPARE.fetch_add(images, Ordering::Relaxed);
    }
}

impl Drop for Rationed {
    fn drop(&mut self) {
        SPARE.store(u64::MAX, Ordering::Relaxed);
    }
}

/// Whether somebody is held up by that.
pub fn somebody_waits() -> bool {
    WAITING.load(Ordering::Relaxed)
}

/// What the GPU was given since somebody has it.
static HELD: Mutex<Option<Vec<VkFence>>> = Mutex::new(None);
static FOR_THE_GPU: AtomicBool = AtomicBool::new(false);

fn held() -> MutexGuard<'static, Option<Vec<VkFence>>> {
    HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// As long as somebody has this the GPU is done with nothing that it is given, as far as those can tell who wait for
/// it: they do so until then. (Vulkan allows that a wait takes longer than it was meant to.)
pub struct Held(());

pub fn hold_the_gpu() -> Held {
    *held() = Some(Vec::new());
    Held(())
}

impl Held {
    /// Whether somebody waits for it.
    pub fn somebody_waits(&self) -> bool {
        FOR_THE_GPU.load(Ordering::Relaxed)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        *held() = None;
    }
}

/// How long it takes a program to hand something over to the GPU, in nanoseconds: a driver's own work.
static HANDING_OVER: AtomicU64 = AtomicU64::new(0);

/// As long as somebody has this a program needs at least so long for each picture itself.
pub struct Slow(());

pub fn slow_to_hand_over(time: Duration) -> Slow {
    HANDING_OVER.store(time.as_nanos() as u64, Ordering::Relaxed);
    Slow(())
}

impl Drop for Slow {
    fn drop(&mut self) {
        HANDING_OVER.store(0, Ordering::Relaxed);
    }
}

/// Whether displays say 0 for every time. Android does that of a picture whose times it has lost.
static WITHOUT_TIMES: AtomicBool = AtomicBool::new(false);

/// As long as somebody has this a display tells of its pictures, and says 0 for when it was.
pub struct WithoutTimes(());

pub fn displays_without_times() -> WithoutTimes {
    WITHOUT_TIMES.store(true, Ordering::Relaxed);
    WithoutTimes(())
}

impl Drop for WithoutTimes {
    fn drop(&mut self) {
        WITHOUT_TIMES.store(false, Ordering::Relaxed);
    }
}

/// A picture that the display was given. Times are nanoseconds.
#[derive(Clone, Copy, Debug)]
pub struct Given {
    /// Its number, if it has one.
    pub number: Option<u32>,
    /// When there was an image for it, when it was finished, when the display takes it, and when it is seen.
    pub begun: u64,
    pub done: u64,
    pub taken: u64,
    pub seen: u64,
    /// How many finished ones waited for the display when it came, with this one.
    pub waited: usize,
}

/// So many refreshes after it was taken a picture is seen. (The system puts it together with what else is on the display.)
const SEEN_AFTER: u64 = 2;
/// A display tells of a picture when so many others have come after it, and forgets it when there are so many.
const TOLD_AFTER: usize = 4;
const FORGOTTEN_AFTER: usize = 10;

/// A display that takes a picture at a refresh, if one is finished, in the order in which they came. It gives an image back when
/// it takes the picture after the one in it.
struct Clock {
    /// What time it is, by the clock of the program.
    now: fn() -> u64,
    every: u64,
    begin: u64,
    /// When there was an image for the picture that comes next.
    begun: u64,
    given: Vec<Given>,
    /// How many of them were for swapchains that there are no more, how many it has told of or forgotten, and how many it
    /// can tell of since somebody has asked for their number.
    before: usize,
    told: usize,
    known: usize,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);

fn clock() -> MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// As long as somebody has this the display has refreshes. Else it takes every picture at once, and tells of none.
pub struct Refreshing(());

/// One so often, by a clock that says nanoseconds: the one of the program. This is for one window, and for swapchains that are
/// made from now on.
pub fn refreshing(every: Duration, now: fn() -> u64) -> Refreshing {
    let every = every.as_nanos() as u64;
    *clock() = Some(Clock { now, every, begin: now(), begun: 0, given: Vec::new(), before: 0, told: 0, known: 0 });
    Refreshing(())
}

impl Refreshing {
    /// The pictures that the display was given.
    pub fn given(&self) -> Vec<Given> {
        clock().as_ref().map(|clock| clock.given.clone()).unwrap_or_default()
    }
}

impl Drop for Refreshing {
    fn drop(&mut self) {
        *clock() = None;
    }
}

impl Clock {
    fn is_given(&mut self, number: Option<u32>) {
        let done = (self.now)();
        let next = done + self.every - (done - self.begin) % self.every;
        let taken = self.given.last().map_or(0, |last| last.taken + self.every).max(next);
        let waited = 1 + self.given.iter().filter(|before| before.taken > done).count();
        self.given.push(Given { number, begun: self.begun, done, taken, seen: taken + SEEN_AFTER * self.every, waited });
        self.told = self.told.max(self.given.len().saturating_sub(FORGOTTEN_AFTER));
    }

    /// How long it takes until one of so many images is free.
    fn gives_one_back_in(&self, images: usize) -> Duration {
        let given = &self.given[self.before..];
        let taken = (given.len() + 1).checked_sub(images).map_or(0, |after| given[after].taken);
        Duration::from_nanos(taken.saturating_sub((self.now)()))
    }

    /// For a new swapchain.
    fn begins_anew(&mut self) {
        self.before = self.given.len();
        (self.told, self.known) = (self.before, self.before);
    }

    /// How many pictures it can tell of now.
    fn looks_for_news(&mut self) -> usize {
        let now = (self.now)();
        let late = self.given.len().saturating_sub(TOLD_AFTER);
        self.known = self.known.max(self.told);
        while self.known < late && self.given[self.known].seen <= now {
            self.known += 1;
        }
        self.known - self.told
    }

    /// What it tells, as Android reckons it: when a picture was seen, when it could have been, whole refreshes earlier, and
    /// how long it would have waited for the display then. That is less than nothing if it was not finished in time.
    fn tells(&self) -> Vec<VkPastPresentationTimingGOOGLE> {
        let of = |picture: &Given| {
            if WITHOUT_TIMES.load(Ordering::Relaxed) {
                return Some(VkPastPresentationTimingGOOGLE { presentID: picture.number?, ..VkPastPresentationTimingGOOGLE::zeroed() });
            }
            let (mut early, mut waited) = (picture.seen, picture.taken as i64 - picture.done as i64);
            while waited > self.every as i64 && early - self.every > picture.taken {
                early -= self.every;
                waited -= self.every as i64;
            }
            Some(VkPastPresentationTimingGOOGLE {
                presentID: picture.number?,
                actualPresentTime: picture.seen,
                earliestPresentTime: early,
                presentMargin: waited as u64,
                ..VkPastPresentationTimingGOOGLE::zeroed()
            })
        };
        self.given[self.told..self.known.max(self.told)].iter().filter_map(of).collect()
    }
}

/// Whether displays tell nothing.
static SILENT: AtomicBool = AtomicBool::new(false);

/// As long as somebody has this, devices are found that cannot say when their display has shown a picture.
pub struct Silent(());

pub fn silent_displays() -> Silent {
    SILENT.store(true, Ordering::Relaxed);
    Silent(())
}

impl Drop for Silent {
    fn drop(&mut self) {
        SILENT.store(false, Ordering::Relaxed);
    }
}

/// Whether surfaces say their old size.
static OLD_SIZES: AtomicBool = AtomicBool::new(false);

/// As long as somebody has this, a surface says at once how the display is turned, but goes on with the size
/// that it had when it was made. There is a phone that does so (docs/parts/android.md).
pub struct OldSizes(());

pub fn old_sizes() -> OldSizes {
    OLD_SIZES.store(true, Ordering::Relaxed);
    OldSizes(())
}

impl Drop for OldSizes {
    fn drop(&mut self) {
        OLD_SIZES.store(false, Ordering::Relaxed);
    }
}

/// What a surface knows of its window once it has asked again.
fn learned(before: Window, now: Window) -> Window {
    if OLD_SIZES.load(Ordering::Relaxed) { Window { turns: now.turns, ..before } } else { now }
}

/// Takes one of the images that there are to spare, if there is one.
fn take_one() -> bool {
    let mut spare = SPARE.load(Ordering::Relaxed);
    while spare != 0 && spare != u64::MAX {
        match SPARE.compare_exchange_weak(spare, spare - 1, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return true,
            Err(changed) => spare = changed,
        }
    }
    spare != 0
}

/// Waits for an image to spare, so many nanoseconds. Returns whether there is one.
fn display_is_ready(timeout: u64) -> bool {
    let begin = Instant::now();
    loop {
        let busy = matches!(DISPLAY.try_lock(), Err(TryLockError::WouldBlock));
        let has_one = !busy && take_one();
        let waits = !has_one && begin.elapsed().as_nanos() < u128::from(timeout);
        WAITING.store(waits, Ordering::Relaxed);
        if !waits {
            return has_one;
        }
        sleep(Duration::from_micros(200));
    }
}

static DRIVER: OnceLock<GetInstanceProcAddr> = OnceLock::new();
static GLOBAL: OnceLock<GlobalFns> = OnceLock::new();
static INSTANCE: OnceLock<InstanceFns> = OnceLock::new();
static HEADLESS: OnceLock<HeadlessSurfaceFns> = OnceLock::new();
static SURFACE: OnceLock<SurfaceFns> = OnceLock::new();
static DEVICE: OnceLock<DeviceFns> = OnceLock::new();
static SWAPCHAIN: OnceLock<SwapchainFns> = OnceLock::new();

/// The driver's own commands, which are known by now.
fn below<T>(commands: &'static OnceLock<T>) -> &'static T {
    commands.get().expect("nothing is called before what it is made with")
}

impl State {
    /// What the window is like. If it is not there, `who` should not have asked.
    fn window(&self, address: usize, who: &str) -> Option<Window> {
        let (ask, _) = self.there?;
        let window = ask(address);
        if window.is_none() {
            order::broken(format!("{who}: its window is not there (any more)"));
        }
        window
    }

    fn surface(&mut self, handle: VkSurfaceKHR, who: &str) -> Option<&mut Surface> {
        let found = self.surfaces.iter_mut().find(|surface| surface.handle == handle);
        if found.is_none() {
            order::broken(format!("{who}: there is no such surface"));
        }
        found
    }
}

/// Writes down that a rule was broken if it was.
fn rule(kept: bool, what: &str) {
    if !kept {
        order::broken(what.into());
    }
}

// Every function below stands for the Vulkan command it is named after, and its caller upholds
// that command's contract. What is passed on to the driver is what came, or a structure like it
// that lives until the driver has returned.

unsafe extern "system" fn get_instance_proc_addr(instance: VkInstance, name: *const c_char) -> PFN_vkVoidFunction {
    // SAFETY: see above; the name ends.
    let (real, name) = unsafe { (below(&DRIVER)(instance, name), CStr::from_ptr(name)) };
    match name.to_bytes() {
        b"vkGetInstanceProcAddr" => get_instance_proc_addr as *const c_void,
        b"vkEnumerateInstanceExtensionProperties" => {
            // SAFETY: the driver's commands, by their names. (So it is for all of these tables.)
            let _ = GLOBAL.get_or_init(|| unsafe { GlobalFns::load(|n| below(&DRIVER)(VkInstance::NULL, n)) }.expect("a driver"));
            instance_extensions as *const c_void
        }
        b"vkCreateInstance" => create_instance as *const c_void,
        b"vkCreateAndroidSurfaceKHR" => create_surface as *const c_void,
        // Android has no other kinds of surface.
        b"vkCreateHeadlessSurfaceEXT" | b"vkCreateMetalSurfaceEXT" => core::ptr::null(),
        b"vkDestroySurfaceKHR" => destroy_surface as *const c_void,
        b"vkGetPhysicalDeviceSurfaceCapabilitiesKHR" => capabilities as *const c_void,
        b"vkGetPhysicalDeviceSurfaceFormatsKHR" => formats as *const c_void,
        b"vkGetPhysicalDeviceSurfacePresentModesKHR" => present_modes as *const c_void,
        b"vkEnumerateDeviceExtensionProperties" => device_extensions as *const c_void,
        b"vkCreateDevice" => create_device as *const c_void,
        b"vkGetDeviceProcAddr" => get_device_proc_addr as *const c_void,
        _ => real,
    }
}

unsafe extern "system" fn get_device_proc_addr(device: VkDevice, name: *const c_char) -> PFN_vkVoidFunction {
    let driver = below(&INSTANCE).vkGetDeviceProcAddr;
    // SAFETY: see above; the name ends.
    let (real, name) = unsafe { (driver(device, name), CStr::from_ptr(name)) };
    // SAFETY: the driver's commands, by their names. The swapchain's are there only if a device
    // was made to present with.
    unsafe {
        DEVICE.get_or_init(|| DeviceFns::load(|n| driver(device, n)).expect("a driver"));
        if let (None, Ok(commands)) = (SWAPCHAIN.get(), SwapchainFns::load(|n| driver(device, n))) {
            let _ = SWAPCHAIN.set(commands);
        }
    }
    match name.to_bytes() {
        b"vkCreateSwapchainKHR" => create_swapchain as *const c_void,
        b"vkDestroySwapchainKHR" => destroy_swapchain as *const c_void,
        b"vkAcquireNextImageKHR" => acquire as *const c_void,
        b"vkQueuePresentKHR" => present as *const c_void,
        b"vkGetPastPresentationTimingGOOGLE" if state().asking.contains(&(device.0 as usize)) => past_timing as *const c_void,
        b"vkQueueSubmit" => submit as *const c_void,
        b"vkWaitForFences" => wait_for_fences as *const c_void,
        _ => real,
    }
}

const ANDROID_SURFACE: &CStr = c"VK_KHR_android_surface";

unsafe extern "system" fn instance_extensions(layer: *const c_char, count: *mut u32, out: *mut VkExtensionProperties) -> VkResult {
    let ask = below(&GLOBAL).vkEnumerateInstanceExtensionProperties;
    let mut n = 0;
    // SAFETY: see above; the list has the length the driver asked for, and names end.
    unsafe {
        let mut result = ask(layer, &mut n, core::ptr::null_mut());
        let mut list = vec![VkExtensionProperties::zeroed(); n as usize];
        if result == VK_SUCCESS {
            result = ask(layer, &mut n, list.as_mut_ptr());
        }
        if result != VK_SUCCESS {
            return result;
        }
        list.retain(|e| {
            let name = CStr::from_ptr(e.extensionName.as_ptr()).to_bytes();
            !name.ends_with(b"_surface") || name == b"VK_KHR_surface"
        });
        list.push(extension(ANDROID_SURFACE, 6));
        if hand_over(&list, count, out) { VK_SUCCESS } else { VK_INCOMPLETE }
    }
}

fn extension(name: &CStr, version: u32) -> VkExtensionProperties {
    let mut properties = VkExtensionProperties { specVersion: version, ..VkExtensionProperties::zeroed() };
    for (to, from) in properties.extensionName.iter_mut().zip(name.to_bytes()) {
        *to = *from as c_char;
    }
    properties
}

unsafe extern "system" fn device_extensions(
    physical: VkPhysicalDevice,
    layer: *const c_char,
    count: *mut u32,
    out: *mut VkExtensionProperties,
) -> VkResult {
    let ask = below(&INSTANCE).vkEnumerateDeviceExtensionProperties;
    let mut n = 0;
    // SAFETY: see above; the list has the length the driver asked for, and names end.
    unsafe {
        let mut result = ask(physical, layer, &mut n, core::ptr::null_mut());
        let mut list = vec![VkExtensionProperties::zeroed(); n as usize];
        if result == VK_SUCCESS {
            result = ask(physical, layer, &mut n, list.as_mut_ptr());
        }
        if result != VK_SUCCESS {
            return result;
        }
        // (It is the loader that has this one, whatever the driver says.)
        list.retain(|e| CStr::from_ptr(e.extensionName.as_ptr()) != DISPLAY_TIMING);
        if !SILENT.load(Ordering::Relaxed) {
            list.push(extension(DISPLAY_TIMING, 1));
        }
        if hand_over(&list, count, out) { VK_SUCCESS } else { VK_INCOMPLETE }
    }
}

unsafe extern "system" fn create_device(
    physical: VkPhysicalDevice,
    info: *const VkDeviceCreateInfo,
    alloc: *const c_void,
    out: *mut VkDevice,
) -> VkResult {
    // SAFETY: see above; there are as many names as it says, and they end.
    unsafe {
        let info = &*info;
        let mut names: Vec<_> = (0..info.enabledExtensionCount as usize).map(|k| *info.ppEnabledExtensionNames.add(k)).collect();
        names.retain(|name| CStr::from_ptr(*name) != DISPLAY_TIMING);
        let asks = names.len() != info.enabledExtensionCount as usize;
        rule(!(asks && SILENT.load(Ordering::Relaxed)), "vkCreateDevice: an extension that the device has not");
        let ours = VkDeviceCreateInfo { enabledExtensionCount: names.len() as u32, ppEnabledExtensionNames: names.as_ptr(), ..*info };
        let result = (below(&INSTANCE).vkCreateDevice)(physical, &ours, alloc, out);
        if result == VK_SUCCESS {
            // (It may have the address of one that is gone.)
            let (mut state, made) = (state(), (*out).0 as usize);
            state.asking.retain(|device| *device != made);
            if asks {
                state.asking.push(made);
            }
        }
        result
    }
}

unsafe extern "system" fn create_instance(info: *const VkInstanceCreateInfo, alloc: *const c_void, out: *mut VkInstance) -> VkResult {
    // SAFETY: see above; there are as many names as it says, and they end. The driver has written
    // `*out` when it reports success, and is asked for its own commands then.
    unsafe {
        let info = &*info;
        let names = (0..info.enabledExtensionCount as usize).map(|k| *info.ppEnabledExtensionNames.add(k));
        // The driver has another kind of surface under ours.
        let names: Vec<_> =
            names.map(|name| if CStr::from_ptr(name) == ANDROID_SURFACE { c"VK_EXT_headless_surface".as_ptr() } else { name }).collect();
        let ours = VkInstanceCreateInfo { ppEnabledExtensionNames: names.as_ptr(), ..*info };
        let create = below(&GLOBAL).vkCreateInstance;
        let result = create(&ours, alloc, out);
        if result == VK_SUCCESS {
            let find = |name| below(&DRIVER)(*out, name);
            INSTANCE.get_or_init(|| InstanceFns::load(find).expect("a driver"));
            // (Only there if surfaces were asked for.)
            if let (None, Ok(commands)) = (SURFACE.get(), SurfaceFns::load(find)) {
                let _ = SURFACE.set(commands);
            }
            if let (None, Ok(commands)) = (HEADLESS.get(), HeadlessSurfaceFns::load(find)) {
                let _ = HEADLESS.set(commands);
            }
        }
        result
    }
}

unsafe extern "system" fn create_surface(
    instance: VkInstance,
    info: *const VkAndroidSurfaceCreateInfoKHR,
    alloc: *const c_void,
    out: *mut VkSurfaceKHR,
) -> VkResult {
    let who = "vkCreateAndroidSurfaceKHR";
    // SAFETY: see above.
    let window = unsafe { (*info).window } as usize;
    let mut state = state();
    let Some(known) = state.window(window, who) else { return VK_ERROR_NATIVE_WINDOW_IN_USE_KHR };
    if state.surfaces.iter().any(|surface| surface.window == window) {
        order::broken(format!("{who}: the window has a surface"));
        return VK_ERROR_NATIVE_WINDOW_IN_USE_KHR;
    }
    // SAFETY: see above; the driver has written `*out` when it reports success.
    unsafe {
        let result = (below(&HEADLESS).vkCreateHeadlessSurfaceEXT)(instance, &VkHeadlessSurfaceCreateInfoEXT::new(), alloc, out);
        if result == VK_SUCCESS {
            state.surfaces.push(Surface { handle: *out, window, known, swapchain: VkSwapchainKHR::NULL });
        }
        result
    }
}

unsafe extern "system" fn destroy_surface(instance: VkInstance, surface: VkSurfaceKHR, alloc: *const c_void) {
    let who = "vkDestroySurfaceKHR";
    let mut state = state();
    if let Some(Surface { window, .. }) = state.surface(surface, who) {
        let window = *window;
        state.window(window, who);
    }
    rule(!state.swapchains.iter().any(|swapchain| swapchain.surface == surface), "vkDestroySurfaceKHR: it has a swapchain");
    state.surfaces.retain(|there| there.handle != surface);
    // SAFETY: see above.
    unsafe { (below(&SURFACE).vkDestroySurfaceKHR)(instance, surface, alloc) }
}

unsafe extern "system" fn capabilities(_: VkPhysicalDevice, surface: VkSurfaceKHR, out: *mut VkSurfaceCapabilitiesKHR) -> VkResult {
    let who = "vkGetPhysicalDeviceSurfaceCapabilitiesKHR";
    let mut state = state();
    let Some(&mut Surface { window, known, .. }) = state.surface(surface, who) else { return VK_ERROR_SURFACE_LOST_KHR };
    if state.window(window, who).is_none() {
        return VK_ERROR_SURFACE_LOST_KHR;
    }
    let caps = VkSurfaceCapabilitiesKHR {
        minImageCount: MIN_IMAGES,
        maxImageCount: MAX_IMAGES,
        currentExtent: VkExtent2D { width: known.width, height: known.height },
        minImageExtent: VkExtent2D { width: 1, height: 1 },
        maxImageExtent: VkExtent2D { width: LARGEST, height: LARGEST },
        maxImageArrayLayers: 1,
        supportedTransforms: TRANSFORMS,
        currentTransform: 1 << (known.turns % 4),
        supportedCompositeAlpha: VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR,
        supportedUsageFlags: USAGE,
    };
    // SAFETY: see above.
    unsafe { *out = caps };
    VK_SUCCESS
}

unsafe extern "system" fn formats(_: VkPhysicalDevice, _: VkSurfaceKHR, count: *mut u32, out: *mut VkSurfaceFormatKHR) -> VkResult {
    // SAFETY: see above.
    if unsafe { hand_over(&FORMATS, count, out) } { VK_SUCCESS } else { VK_INCOMPLETE }
}

unsafe extern "system" fn present_modes(_: VkPhysicalDevice, _: VkSurfaceKHR, count: *mut u32, out: *mut u32) -> VkResult {
    // SAFETY: see above.
    if unsafe { hand_over(&MODES, count, out) } { VK_SUCCESS } else { VK_INCOMPLETE }
}

unsafe extern "system" fn create_swapchain(
    device: VkDevice,
    info: *const VkSwapchainCreateInfoKHR,
    alloc: *const c_void,
    out: *mut VkSwapchainKHR,
) -> VkResult {
    let who = "vkCreateSwapchainKHR";
    // SAFETY: see above.
    let info = unsafe { &*info };
    let mut state = state();
    let Some(&mut Surface { window, swapchain, .. }) = state.surface(info.surface, who) else { return VK_ERROR_SURFACE_LOST_KHR };
    let Some(known) = state.window(window, who) else { return VK_ERROR_SURFACE_LOST_KHR };
    if swapchain != info.oldSwapchain {
        order::broken(format!("{who}: the surface has another swapchain than the one that is to be replaced"));
        return VK_ERROR_NATIVE_WINDOW_IN_USE_KHR;
    }
    // What an application has to keep to. Android does not say so if it does not.
    let VkExtent2D { width, height } = info.imageExtent;
    rule((MIN_IMAGES..=MAX_IMAGES).contains(&info.minImageCount), "vkCreateSwapchainKHR: number of images");
    rule((1..=LARGEST).contains(&width) && (1..=LARGEST).contains(&height), "vkCreateSwapchainKHR: size");
    rule(info.preTransform.is_power_of_two() && info.preTransform & TRANSFORMS != 0, "vkCreateSwapchainKHR: transform");
    rule(info.compositeAlpha == VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR, "vkCreateSwapchainKHR: composite alpha");
    rule(info.imageUsage & !USAGE == 0 && info.imageArrayLayers == 1, "vkCreateSwapchainKHR: usage or layers");
    let offered = FORMATS.iter().any(|f| (f.format, f.colorSpace) == (info.imageFormat, info.imageColorSpace));
    rule(offered && MODES.contains(&info.presentMode), "vkCreateSwapchainKHR: format or present mode");
    // The one there was is retired whatever comes of this, and the window connected anew.
    if let Some(surface) = state.surface(info.surface, who) {
        (surface.known, surface.swapchain) = (learned(surface.known, known), VkSwapchainKHR::NULL);
    }
    let copied = if state.looking { VK_IMAGE_USAGE_TRANSFER_SRC_BIT } else { 0 };
    let ours = VkSwapchainCreateInfoKHR {
        preTransform: VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
        compositeAlpha: VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR,
        imageUsage: info.imageUsage | copied,
        ..*info
    };
    // SAFETY: see above; the driver has written `*out` when it reports success.
    unsafe {
        let result = (below(&SWAPCHAIN).vkCreateSwapchainKHR)(device, &ours, alloc, out);
        if result == VK_SUCCESS {
            if let Some(surface) = state.surface(info.surface, who) {
                surface.swapchain = *out;
            }
            // (Mirrors are none of what is played here.)
            let turns = info.preTransform.trailing_zeros() % 4;
            let device = device.0 as usize;
            let images = info.minImageCount as usize;
            state.swapchains.push(Swapchain { handle: *out, device, surface: info.surface, extent: info.imageExtent, turns, images });
            if let Some(clock) = clock().as_mut() {
                clock.begins_anew();
            }
        }
        result
    }
}

unsafe extern "system" fn destroy_swapchain(device: VkDevice, swapchain: VkSwapchainKHR, alloc: *const c_void) {
    let who = "vkDestroySwapchainKHR";
    if !swapchain.is_null() {
        let mut state = state();
        let of = state.swapchains.iter().find(|there| there.handle == swapchain).map(|there| there.surface);
        if let Some(surface) = of.and_then(|surface| state.surface(surface, who)) {
            if surface.swapchain == swapchain {
                surface.swapchain = VkSwapchainKHR::NULL;
            }
            let window = surface.window;
            state.window(window, who);
        }
        state.swapchains.retain(|there| there.handle != swapchain);
    }
    // SAFETY: see above.
    unsafe { (below(&SWAPCHAIN).vkDestroySwapchainKHR)(device, swapchain, alloc) }
}

impl State {
    /// The place of a swapchain's surface, and its window as it is now.
    fn behind(&mut self, swapchain: VkSwapchainKHR, who: &str) -> Option<(usize, Window)> {
        let Some(of) = self.swapchains.iter().find(|there| there.handle == swapchain).map(|there| there.surface) else {
            order::broken(format!("{who}: there is no such swapchain"));
            return None;
        };
        let place = self.surfaces.iter().position(|surface| surface.handle == of)?;
        rule(self.surfaces[place].swapchain == swapchain, "a swapchain that was replaced is used");
        Some((place, self.window(self.surfaces[place].window, who)?))
    }
}

unsafe extern "system" fn acquire(
    device: VkDevice,
    swapchain: VkSwapchainKHR,
    timeout: u64,
    semaphore: VkSemaphore,
    fence: VkFence,
    index: *mut u32,
) -> VkResult {
    let images = {
        let mut state = state();
        if state.behind(swapchain, "vkAcquireNextImageKHR").is_none() {
            return VK_ERROR_SURFACE_LOST_KHR;
        }
        state.swapchains.iter().find(|there| there.handle == swapchain).map_or(1, |there| there.images)
    };
    if !display_is_ready(timeout) {
        return VK_TIMEOUT;
    }
    let needs = clock().as_ref().map_or(Duration::ZERO, |clock| clock.gives_one_back_in(images));
    if needs > Duration::from_nanos(timeout) {
        sleep(Duration::from_nanos(timeout));
        return VK_TIMEOUT;
    }
    sleep(needs);
    if let Some(clock) = clock().as_mut() {
        clock.begun = (clock.now)();
    }
    // SAFETY: see above.
    unsafe { (below(&SWAPCHAIN).vkAcquireNextImageKHR)(device, swapchain, timeout, semaphore, fence, index) }
}

unsafe extern "system" fn present(queue: VkQueue, info: *const VkPresentInfoKHR) -> VkResult {
    let who = "vkQueuePresentKHR";
    // SAFETY: see above; there is one swapchain, and its image, at least.
    let (info, swapchain, image) = unsafe { (&*info, *(*info).pSwapchains, *(*info).pImageIndices) };
    rule(info.swapchainCount == 1, "vkQueuePresentKHR: this knows of one swapchain at a time");
    let mut state = state();
    let Some((place, now)) = state.behind(swapchain, who) else { return VK_ERROR_SURFACE_LOST_KHR };
    let device = state.swapchains.iter().find(|there| there.handle == swapchain).map(|there| there.device);
    let asks = device.is_some_and(|device| state.asking.contains(&device));
    // SAFETY: see above.
    let number = unsafe { number(info, asks) };
    let mut ours = VkPresentInfoKHR { pNext: core::ptr::null(), ..*info };
    if state.looking {
        // SAFETY: see above; what the present would wait for has been waited for when this returns.
        unsafe { state.keep(queue, info, swapchain, image, now) };
        ours.waitSemaphoreCount = 0;
    }
    // SAFETY: see above.
    let result = unsafe { (below(&SWAPCHAIN).vkQueuePresentKHR)(queue, &ours) };
    if result != VK_SUCCESS {
        return result;
    }
    if let Some(clock) = clock().as_mut() {
        clock.is_given(number); // (A driver on the CPU is done with it when it has been given it.)
    }
    // The window has a picture more, and says how it is.
    state.surfaces[place].known = learned(state.surfaces[place].known, now);
    let turns = state.swapchains.iter().find(|there| there.handle == swapchain).map(|there| there.turns);
    if turns == Some(now.turns % 4) { VK_SUCCESS } else { VK_SUBOPTIMAL_KHR }
}

/// The number of the picture that is presented, for the display to tell of it later.
///
/// # Safety
/// `info` is one that Vulkan allows: what follows it is a structure, or nothing.
unsafe fn number(info: &VkPresentInfoKHR, asks: bool) -> Option<u32> {
    // SAFETY: per the contract above. Every structure begins with what it is.
    unsafe {
        let times = info.pNext.cast::<VkPresentTimesInfoGOOGLE>();
        if times.is_null() || (*times).sType != VK_STRUCTURE_TYPE_PRESENT_TIMES_INFO_GOOGLE {
            return None;
        }
        rule(asks, "vkQueuePresentKHR: the picture has a number, and the device was not made for that");
        rule((*times).swapchainCount == 1, "vkQueuePresentKHR: as many numbers as swapchains");
        let VkPresentTimeGOOGLE { presentID, desiredPresentTime } = *(*times).pTimes;
        rule(desiredPresentTime == 0, "vkQueuePresentKHR: a picture that is to be shown later");
        Some(presentID)
    }
}

/// What the display tells of the pictures that it has shown.
unsafe extern "system" fn past_timing(
    _: VkDevice,
    swapchain: VkSwapchainKHR,
    count: *mut u32,
    out: *mut VkPastPresentationTimingGOOGLE,
) -> VkResult {
    if state().behind(swapchain, "vkGetPastPresentationTimingGOOGLE").is_none() {
        return VK_ERROR_SURFACE_LOST_KHR;
    }
    let mut clock = clock();
    let list = clock.as_mut().map_or(Vec::new(), |clock| {
        // It looks for news only when somebody asks how many there are. (Android's does so since a few years either way.)
        if out.is_null() {
            clock.looks_for_news();
        }
        clock.tells()
    });
    // SAFETY: see above.
    let all = unsafe { hand_over(&list, count, out) };
    if let (Some(clock), false) = (clock.as_mut(), out.is_null()) {
        // SAFETY: it was just written.
        clock.told += unsafe { *count } as usize;
    }
    if all { VK_SUCCESS } else { VK_INCOMPLETE }
}

unsafe extern "system" fn submit(queue: VkQueue, count: u32, infos: *const VkSubmitInfo, fence: VkFence) -> VkResult {
    let takes = HANDING_OVER.load(Ordering::Relaxed);
    if takes > 0 {
        sleep(Duration::from_nanos(takes));
    }
    if let Some(fences) = held().as_mut() {
        fences.push(fence);
    }
    // SAFETY: see above.
    unsafe { (below(&DEVICE).vkQueueSubmit)(queue, count, infos, fence) }
}

unsafe extern "system" fn wait_for_fences(device: VkDevice, count: u32, fences: *const VkFence, all: VkBool32, timeout: u64) -> VkResult {
    // SAFETY: see above; there are as many as it says.
    let waits_for = unsafe { core::slice::from_raw_parts(fences, count as usize) };
    let is_held = || held().as_ref().is_some_and(|held| waits_for.iter().any(|fence| held.contains(fence)));
    while is_held() {
        FOR_THE_GPU.store(true, Ordering::Relaxed);
        sleep(Duration::from_micros(200));
    }
    FOR_THE_GPU.store(false, Ordering::Relaxed);
    // SAFETY: see above.
    unsafe { (below(&DEVICE).vkWaitForFences)(device, count, fences, all, timeout) }
}

/// Where the pixel of a picture is after so many quarter turns clockwise.
fn turned((x, y): (usize, usize), (width, height): (usize, usize), turns: u32) -> (usize, usize) {
    match turns % 4 {
        0 => (x, y),
        1 => (height - 1 - y, x),
        2 => (width - 1 - x, height - 1 - y),
        _ => (y, width - 1 - x),
    }
}

impl State {
    /// Copies an image that is about to be presented, and turns it back.
    ///
    /// # Safety
    /// As for the present itself. The image can be copied from.
    unsafe fn keep(&mut self, queue: VkQueue, info: &VkPresentInfoKHR, swapchain: VkSwapchainKHR, image: u32, now: Window) {
        let Some(from) = self.swapchains.iter().find(|there| there.handle == swapchain) else { return };
        let (VkExtent2D { width, height }, turns, surface) = (from.extent, from.turns, from.surface);
        let device = VkDevice(from.device as *mut c_void);
        // SAFETY: per the contract above. The handles that the driver writes have room.
        let bytes = unsafe {
            let mut images = [VkImage::NULL; 16];
            let mut count = images.len() as u32;
            (below(&SWAPCHAIN).vkGetSwapchainImagesKHR)(device, swapchain, &mut count, images.as_mut_ptr());
            copy(below(&DEVICE), device, queue, images[image as usize], from.extent, info)
        };
        let (iw, ih) = (width as usize, height as usize);
        let (w, h) = if turns % 2 == 0 { (iw, ih) } else { (ih, iw) };
        let mut pixels = Vec::with_capacity(4 * w * h);
        for y in 0..h {
            for x in 0..w {
                let (ix, iy) = turned((x, y), (w, h), turns);
                pixels.extend_from_slice(&bytes[4 * (iy * iw + ix)..][..4]);
            }
        }
        let Some(window) = self.surfaces.iter().find(|there| there.handle == surface).map(|there| there.window) else { return };
        let was_stretched = (now.width as usize, now.height as usize) != (w, h);
        let shown = Shown { window, width: w as u32, height: h as u32, pixels, was_turned: turns != now.turns % 4, was_stretched };
        self.shown.retain(|there| there.window != window);
        self.shown.push(shown);
    }
}

/// The bytes of a swapchain image with four of them to a pixel. Waits for all that its present
/// would have waited for, and until it is done.
///
/// (A driver on the CPU has one kind of queue and one of memory: the first ones.)
///
/// # Safety
/// The image is of this device and size, was drawn and is ready to be presented, and can be copied
/// from. The queue is the device's.
unsafe fn copy(d: &DeviceFns, device: VkDevice, queue: VkQueue, image: VkImage, extent: VkExtent2D, info: &VkPresentInfoKHR) -> Vec<u8> {
    let size = 4 * u64::from(extent.width) * u64::from(extent.height);
    let null = core::ptr::null();
    let done = |result: VkResult| assert_eq!(result, VK_SUCCESS, "a picture cannot be looked at");
    // SAFETY: per the contract above. Everything made here is destroyed here, when the queue is
    // done with it; pointers are to locals.
    unsafe {
        let mut buffer = VkBuffer::NULL;
        let bi = VkBufferCreateInfo { size, usage: VK_BUFFER_USAGE_TRANSFER_DST_BIT, ..VkBufferCreateInfo::new() };
        done((d.vkCreateBuffer)(device, &bi, null, &mut buffer));
        let mut needs = VkMemoryRequirements::zeroed();
        (d.vkGetBufferMemoryRequirements)(device, buffer, &mut needs);
        let mut memory = VkDeviceMemory::NULL;
        let mi = VkMemoryAllocateInfo { allocationSize: needs.size, memoryTypeIndex: 0, ..VkMemoryAllocateInfo::new() };
        done((d.vkAllocateMemory)(device, &mi, null, &mut memory));
        done((d.vkBindBufferMemory)(device, buffer, memory, 0));
        let mut pool = VkCommandPool::NULL;
        done((d.vkCreateCommandPool)(device, &VkCommandPoolCreateInfo::new(), null, &mut pool));
        let mut cmd = VkCommandBuffer::NULL;
        let ci = VkCommandBufferAllocateInfo { commandPool: pool, commandBufferCount: 1, ..VkCommandBufferAllocateInfo::new() };
        done((d.vkAllocateCommandBuffers)(device, &ci, &mut cmd));
        done((d.vkBeginCommandBuffer)(cmd, &VkCommandBufferBeginInfo::new()));
        let all = VkImageSubresourceRange {
            aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
            baseMipLevel: 0,
            levelCount: 1,
            baseArrayLayer: 0,
            layerCount: 1,
        };
        let layout = |old, new, reads| {
            let to = VkImageMemoryBarrier {
                dstAccessMask: reads,
                oldLayout: old,
                newLayout: new,
                srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                image,
                subresourceRange: all,
                ..VkImageMemoryBarrier::new()
            };
            let stage = VK_PIPELINE_STAGE_TRANSFER_BIT;
            (d.vkCmdPipelineBarrier)(cmd, stage, stage, 0, 0, core::ptr::null(), 0, core::ptr::null(), 1, &to);
        };
        layout(VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_ACCESS_TRANSFER_READ_BIT);
        let region = VkBufferImageCopy {
            imageSubresource: VkImageSubresourceLayers {
                aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                mipLevel: 0,
                baseArrayLayer: 0,
                layerCount: 1,
            },
            imageExtent: VkExtent3D { width: extent.width, height: extent.height, depth: 1 },
            ..VkBufferImageCopy::zeroed()
        };
        (d.vkCmdCopyImageToBuffer)(cmd, image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, buffer, 1, &region);
        layout(VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, 0);
        let written = VkMemoryBarrier {
            srcAccessMask: VK_ACCESS_TRANSFER_WRITE_BIT,
            dstAccessMask: VK_ACCESS_HOST_READ_BIT,
            ..VkMemoryBarrier::new()
        };
        let (from, to) = (VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT);
        (d.vkCmdPipelineBarrier)(cmd, from, to, 0, 1, &written, 0, core::ptr::null(), 0, core::ptr::null());
        done((d.vkEndCommandBuffer)(cmd));
        let stages = vec![VK_PIPELINE_STAGE_TRANSFER_BIT; info.waitSemaphoreCount as usize];
        let submit = VkSubmitInfo {
            waitSemaphoreCount: info.waitSemaphoreCount,
            pWaitSemaphores: info.pWaitSemaphores,
            pWaitDstStageMask: stages.as_ptr(),
            commandBufferCount: 1,
            pCommandBuffers: &cmd,
            ..VkSubmitInfo::new()
        };
        let mut fence = VkFence::NULL;
        done((d.vkCreateFence)(device, &VkFenceCreateInfo::new(), null, &mut fence));
        done((d.vkQueueSubmit)(queue, 1, &submit, fence));
        done((d.vkWaitForFences)(device, 1, &fence, VK_TRUE, u64::MAX));
        let mut mapped = core::ptr::null_mut();
        done((d.vkMapMemory)(device, memory, 0, VK_WHOLE_SIZE, 0, &mut mapped));
        let bytes = core::slice::from_raw_parts(mapped as *const u8, size as usize).to_vec();
        (d.vkUnmapMemory)(device, memory);
        (d.vkDestroyFence)(device, fence, null);
        (d.vkDestroyCommandPool)(device, pool, null);
        (d.vkDestroyBuffer)(device, buffer, null);
        (d.vkFreeMemory)(device, memory, null);
        bytes
    }
}
