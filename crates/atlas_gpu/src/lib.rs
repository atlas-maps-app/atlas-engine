//! The only crate that creates or destroys Vulkan objects.
//!
//! Every object and every byte of device memory is counted, so "the engine
//! holds exactly N bytes of GPU memory" and "nothing leaked" are facts the
//! tests can assert. Per-frame command recording is not wrapped: callers use
//! the raw command table [`Gpu::fns`] directly (no overhead, no hidden work).
//!
//! # Safety boundary
//!
//! A function here is safe only if no argument a safe caller can construct
//! makes Vulkan misbehave: such functions take plain numbers and check them
//! (formats, usages and sizes are validated against the device before they
//! reach the driver). Every function that takes a raw Vulkan handle, or data
//! the driver trusts blindly (SPIR-V, specialization constants), is `unsafe`
//! and states what the caller must guarantee. Vulkan does not check handles:
//! a stale, foreign or doubly destroyed one is undefined behaviour.

use atlas_vk::*;
use core::ffi::{CStr, c_char, c_void};
use core::ptr::{null, null_mut};
use std::ffi::CString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuError {
    /// The library is there but is neither a Vulkan loader nor a driver.
    NotVulkan,
    /// The driver does not speak this engine's version of the interface
    /// between loader and driver.
    DriverRefused(VkResult),
    /// The surface no longer exists (the application's window was taken away),
    /// or was detached. Nothing can be shown until another is attached.
    SurfaceLost,
    /// The device allows no further memory allocation.
    TooManyAllocations,
    /// No Vulkan library could be opened.
    NoVulkanLibrary,
    /// The library path contains a NUL byte.
    BadLibraryPath,
    /// The Vulkan library lacks a required command.
    MissingCommand(&'static str),
    /// A Vulkan command failed.
    Vk { call: &'static str, result: VkResult },
    /// No device with a graphics queue.
    NoSuitableDevice,
    /// No memory type satisfies the request.
    NoMemoryType,
    /// The device cannot render to this `VkFormat`.
    UnsupportedFormat(u32),
    /// The GPU did not finish a frame in time.
    Timeout,
    /// Presentation was asked for but the driver lacks this extension.
    MissingExtension(&'static str),
    /// No device can present to the surface.
    NoPresentationDevice,
    /// The surface offers no format the engine can write (see `docs/parts/present.md`).
    UnsupportedSurface,
    /// The swapchain has more images than the engine keeps slots for.
    TooManySwapchainImages(u32),
    /// The render target could not be recreated after a resize.
    NoTarget,
    /// The Vulkan implementation is older than 1.1 (the value is the version
    /// found, as `VK_MAKE_API_VERSION`).
    VulkanTooOld(u32),
    /// A render target larger than the device supports, in either direction.
    TargetTooLarge { max: u32 },
    /// An argument that Vulkan would not accept was refused before the call.
    InvalidArgument(&'static str),
    /// The frame was built for another target size or output than the engine's.
    FrameMismatch,
    /// An earlier error left the engine in a state it cannot continue from.
    Failed,
}

impl core::fmt::Display for GpuError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::SurfaceLost => write!(f, "the surface is gone: attach another one"),
            Self::TooManyAllocations => write!(f, "the device allows no further memory allocation"),
            Self::NotVulkan => write!(f, "the library is neither a Vulkan loader nor a Vulkan driver"),
            Self::DriverRefused(r) => write!(f, "the Vulkan driver refused to work without a newer or older loader (VkResult {r})"),
            Self::NoVulkanLibrary => write!(f, "no Vulkan library found (set ATLAS_VK_LIB or bundle libvulkan)"),
            Self::BadLibraryPath => write!(f, "Vulkan library path contains a NUL byte"),
            Self::MissingCommand(name) => write!(f, "Vulkan library lacks {name}"),
            Self::Vk { call, result } => write!(f, "{call} failed with VkResult {result}"),
            Self::NoSuitableDevice => write!(f, "no Vulkan device with a graphics queue"),
            Self::NoMemoryType => write!(f, "no suitable Vulkan memory type"),
            Self::UnsupportedFormat(fmt) => write!(f, "device cannot render to VkFormat {fmt}"),
            Self::Timeout => write!(f, "GPU did not finish the frame in time"),
            Self::MissingExtension(name) => write!(f, "presentation needs the Vulkan extension {name}"),
            Self::NoPresentationDevice => write!(f, "no Vulkan device can present to the surface"),
            Self::UnsupportedSurface => write!(f, "the surface offers no supported format"),
            Self::TooManySwapchainImages(n) => write!(f, "swapchain has {n} images, more than supported"),
            Self::NoTarget => write!(f, "the render target could not be recreated"),
            Self::VulkanTooOld(v) => write!(f, "Vulkan 1.1 is required, found {}.{}", VK_API_VERSION_MAJOR(*v), VK_API_VERSION_MINOR(*v)),
            Self::TargetTooLarge { max } => write!(f, "render target too large: this device supports at most {max} pixels per side"),
            Self::InvalidArgument(what) => write!(f, "invalid argument: {what}"),
            Self::FrameMismatch => write!(f, "the frame was built for another target size or output"),
            Self::Failed => write!(f, "the engine stopped after an earlier Vulkan error"),
        }
    }
}

impl std::error::Error for GpuError {}

#[inline]
fn check(call: &'static str, result: VkResult) -> Result<(), GpuError> {
    match result {
        VK_SUCCESS => Ok(()),
        VK_ERROR_SURFACE_LOST_KHR => Err(GpuError::SurfaceLost),
        _ => Err(GpuError::Vk { call, result }),
    }
}

/// Exact device-memory and object accounting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuMemStats {
    /// Bytes of `VkDeviceMemory` currently allocated.
    pub live_bytes: u64,
    pub peak_bytes: u64,
    pub live_allocations: u32,
    /// Vulkan objects (images, views, buffers, passes, pipelines, ...) alive.
    pub live_objects: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct DeviceInfo {
    pub name: [u8; 256],
    /// Whether the library is a Vulkan loader or a driver by itself.
    pub entry: Entry,
    pub api_version: u32,
    pub device_type: u32,
    pub max_image_dimension_2d: u32,
    /// Largest width or height of a render target: the smallest of the
    /// image, framebuffer and viewport limits.
    pub max_target_dimension: u32,
    /// `maxPushConstantsSize` (at least 128).
    pub max_push_constants: u32,
    /// How many memory allocations may exist at a time (at least 4096).
    pub max_allocations: u32,
    /// Nanoseconds per tick of a GPU timestamp.
    pub timestamp_period: f32,
    /// How many bits of a timestamp count on the engine's queue; 0 when the
    /// queue has no timestamps.
    pub timestamp_bits: u32,
}

impl DeviceInfo {
    pub fn name(&self) -> &str {
        let len = self.name.iter().position(|&b| b == 0).unwrap_or(self.name.len());
        core::str::from_utf8(&self.name[..len]).unwrap_or("?")
    }
}

/// A 2D colour image with its view and dedicated memory.
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub image: VkImage,
    pub view: VkImageView,
    pub memory: VkDeviceMemory,
    /// Size of the backing allocation.
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub format: u32,
}

impl Image {
    pub const NULL: Self =
        Self { image: VkImage::NULL, view: VkImageView::NULL, memory: VkDeviceMemory::NULL, bytes: 0, width: 0, height: 0, format: 0 };
}

/// A persistently mapped, host-visible buffer.
#[derive(Clone, Copy, Debug)]
pub struct HostBuffer {
    pub buffer: VkBuffer,
    pub memory: VkDeviceMemory,
    /// Size of the backing allocation (>= `size`).
    pub bytes: u64,
    /// Usable size requested at creation.
    pub size: u64,
    pub mapped: *mut u8,
}

impl HostBuffer {
    pub const NULL: Self = Self { buffer: VkBuffer::NULL, memory: VkDeviceMemory::NULL, bytes: 0, size: 0, mapped: null_mut() };
}

/// Where frames are shown.
///
/// A value that names a native window object can only be made by `unsafe`
/// code (a platform crate), which vouches for the pointer; everything that
/// accepts a `SurfaceSource` can therefore be safe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceSource(Native);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Native {
    Headless,
    Metal(*const c_void),
    Android(*mut ANativeWindow),
}

impl SurfaceSource {
    /// The instance extension that makes surfaces of this kind.
    const fn extension(self) -> &'static CStr {
        match self.0 {
            Native::Headless => c"VK_EXT_headless_surface",
            Native::Metal(_) => c"VK_EXT_metal_surface",
            Native::Android(_) => c"VK_KHR_android_surface",
        }
    }

    /// `VK_EXT_headless_surface`: the whole presentation path without a
    /// window (tests, servers).
    pub const HEADLESS: Self = Self(Native::Headless);

    /// `VK_EXT_metal_surface` (macOS, iOS).
    ///
    /// # Safety
    /// `layer` points to a `CAMetalLayer` that stays alive until every
    /// [`Gpu`] created from this value has been dropped.
    pub const unsafe fn metal(layer: *const c_void) -> Self {
        Self(Native::Metal(layer))
    }

    /// `VK_KHR_android_surface`.
    ///
    /// # Safety
    /// `window` points to an `ANativeWindow` that stays alive until every
    /// [`Gpu`] created from this value has been dropped, and no other
    /// graphics API is connected to it.
    pub const unsafe fn android(window: *mut c_void) -> Self {
        Self(Native::Android(window as *mut ANativeWindow))
    }
}

/// How a colour pass leaves its image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassEnd {
    /// Ready to be copied from (`TRANSFER_SRC_OPTIMAL`).
    CopySource,
    /// Ready to be presented (`PRESENT_SRC_KHR`). Needs a surface.
    Present,
}

/// Formats this crate can create and render to. Any other number is refused
/// before it reaches Vulkan, where an unknown enumerant is undefined.
const fn known_format(format: u32) -> bool {
    matches!(
        format,
        VK_FORMAT_R8G8B8A8_UNORM
            | VK_FORMAT_R8G8B8A8_SRGB
            | VK_FORMAT_B8G8R8A8_UNORM
            | VK_FORMAT_B8G8R8A8_SRGB
            | VK_FORMAT_A2R10G10B10_UNORM_PACK32
            | VK_FORMAT_A2B10G10R10_UNORM_PACK32
            | VK_FORMAT_R16G16B16A16_SFLOAT
            | VK_FORMAT_B10G11R11_UFLOAT_PACK32
    )
}

/// Vulkan 1.1 is the baseline: the shaders are SPIR-V 1.3.
const fn at_least_1_1(version: u32) -> bool {
    let (major, minor) = (VK_API_VERSION_MAJOR(version), VK_API_VERSION_MINOR(version));
    major > 1 || (major == 1 && minor >= 1)
}

/// With the `trace` feature, wraps a freshly loaded command table in call
/// counters (see `atlas_vk::trace`); otherwise the table itself.
macro_rules! traced {
    ($table:expr) => {{
        let table = $table;
        // SAFETY: the table was just loaded from the driver.
        #[cfg(feature = "trace")]
        let table = unsafe { table.traced() };
        table
    }};
}

/// The first memory type among those `type_bits` allows that has every
/// `required` and `preferred` property, else the first with the required ones.
///
/// Types with a property that changes the rules of their use are never
/// chosen: protected memory, and AMD's coherent, uncached and RDMA types,
/// each of which needs a feature to be enabled.
fn choose_memory_type(types: &[VkMemoryType], type_bits: u32, required: u32, preferred: u32) -> Option<u32> {
    const ORDINARY: u32 = VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT
        | VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT
        | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT
        | VK_MEMORY_PROPERTY_HOST_CACHED_BIT
        | VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT;
    let find = |flags: u32| {
        let fits = |(i, t): (usize, &VkMemoryType)| {
            type_bits & (1 << i) != 0 && t.propertyFlags & flags == flags && t.propertyFlags & !ORDINARY == 0
        };
        types.iter().enumerate().position(fits).map(|i| i as u32)
    };
    find(required | preferred).or_else(|| find(required))
}

/// Most swapchain images the engine keeps views and framebuffers for.
pub const MAX_SWAPCHAIN_IMAGES: usize = 8;

/// Everything `vkCreateSwapchainKHR` needs that the caller decides.
#[derive(Clone, Copy)]
pub struct SwapchainDesc {
    pub format: VkSurfaceFormatKHR,
    pub extent: VkExtent2D,
    pub min_image_count: u32,
    pub usage: u32,
    pub pre_transform: u32,
    pub composite_alpha: u32,
    pub present_mode: u32,
}

/// A pipeline that draws without vertex buffers, blending or depth: the
/// shape of every screen-covering pass.
pub struct ScreenPipelineDesc<'a> {
    pub vert: VkShaderModule,
    pub frag: VkShaderModule,
    pub layout: VkPipelineLayout,
    pub render_pass: VkRenderPass,
    /// 32-bit specialization constants for the fragment stage; `spec[i]` is
    /// `constant_id = i`.
    pub spec: &'a [u32],
}

/// A Vulkan device with one graphics queue. Its fields are private: a safe
/// caller must not be able to swap a handle under the safe functions.
pub struct Gpu {
    gipa: GetInstanceProcAddr,
    instance: VkInstance,
    physical: VkPhysicalDevice,
    device: VkDevice,
    queue: VkQueue,
    queue_family: u32,
    /// Instance-level commands.
    i: InstanceFns,
    /// Device-level commands.
    d: DeviceFns,
    info: DeviceInfo,
    /// The surface frames are presented to; null when presentation is off or
    /// the surface was taken away.
    surface: VkSurfaceKHR,
    /// The kind of surface the instance was made for.
    platform: Option<&'static CStr>,
    /// `VK_KHR_surface` commands; `None` when presentation is off.
    s: Option<SurfaceFns>,
    /// `VK_KHR_swapchain` commands; `None` when presentation is off.
    w: Option<SwapchainFns>,
    /// Timestamp query commands; `None` until something is timed.
    t: Option<TimingFns>,
    mem_props: VkPhysicalDeviceMemoryProperties,
    stats: GpuMemStats,
    /// Objects are left behind on purpose (see [`Gpu::abandon`]).
    abandoned: bool,
}

/// Destroys what [`Gpu::new`] created so far when it returns early.
struct Unwind {
    instance: VkInstance,
    destroy_instance: Option<InstanceUnwindFns>,
    surface: VkSurfaceKHR,
    s: Option<SurfaceFns>,
    device: VkDevice,
    destroy_device: Option<DeviceUnwindFns>,
}

impl Drop for Unwind {
    fn drop(&mut self) {
        // SAFETY: each handle is destroyed with the command resolved for it,
        // children before parents; nothing else refers to them yet.
        unsafe {
            if let Some(f) = self.destroy_device {
                (f.vkDestroyDevice)(self.device, null());
            }
            if let Some(s) = self.s {
                if !self.surface.is_null() {
                    (s.vkDestroySurfaceKHR)(self.instance, self.surface, null());
                }
            }
            if let Some(f) = self.destroy_instance {
                (f.vkDestroyInstance)(self.instance, null());
            }
        }
    }
}

/// A short list of extension names to enable.
struct ExtList {
    names: [*const c_char; 6],
    len: u32,
}

impl ExtList {
    fn new() -> Self {
        Self { names: [null(); 6], len: 0 }
    }
    fn push(&mut self, name: &'static CStr) {
        self.names[self.len as usize] = name.as_ptr();
        self.len += 1;
    }
    fn ptr(&self) -> *const *const c_char {
        if self.len == 0 { null() } else { self.names.as_ptr() }
    }
}

/// Makes a surface for `source`.
///
/// # Safety
/// `instance` is live, was made through `gipa` and with the extension
/// `source` needs.
unsafe fn make_surface(gipa: GetInstanceProcAddr, instance: VkInstance, source: SurfaceSource) -> Result<VkSurfaceKHR, GpuError> {
    let mut surface = VkSurfaceKHR::NULL;
    let (call, r) = match source.0 {
        Native::Headless => {
            // SAFETY (all blocks): per the contract above; the names are the
            // tables' own; pointers reference live locals.
            let f = traced!(unsafe { HeadlessSurfaceFns::load(|n| gipa(instance, n)) }.map_err(GpuError::MissingCommand)?);
            let ci = VkHeadlessSurfaceCreateInfoEXT::new();
            ("vkCreateHeadlessSurfaceEXT", unsafe { (f.vkCreateHeadlessSurfaceEXT)(instance, &ci, null(), &mut surface) })
        }
        Native::Metal(layer) => {
            let f = traced!(unsafe { MetalSurfaceFns::load(|n| gipa(instance, n)) }.map_err(GpuError::MissingCommand)?);
            let ci = VkMetalSurfaceCreateInfoEXT { pLayer: layer, ..VkMetalSurfaceCreateInfoEXT::new() };
            // SAFETY: whoever made the `SurfaceSource` vouched that `layer` is a live CAMetalLayer.
            ("vkCreateMetalSurfaceEXT", unsafe { (f.vkCreateMetalSurfaceEXT)(instance, &ci, null(), &mut surface) })
        }
        Native::Android(window) => {
            let f = traced!(unsafe { AndroidSurfaceFns::load(|n| gipa(instance, n)) }.map_err(GpuError::MissingCommand)?);
            let ci = VkAndroidSurfaceCreateInfoKHR { window, ..VkAndroidSurfaceCreateInfoKHR::new() };
            // SAFETY: whoever made the `SurfaceSource` vouched that `window` is a live ANativeWindow.
            ("vkCreateAndroidSurfaceKHR", unsafe { (f.vkCreateAndroidSurfaceKHR)(instance, &ci, null(), &mut surface) })
        }
    };
    check(call, r)?;
    Ok(surface)
}

/// Whether `e` names the extension `name`. Compares inside the fixed array
/// only, so a driver that forgot the terminating NUL cannot cause an
/// out-of-bounds read.
fn ext_is(e: &VkExtensionProperties, name: &CStr) -> bool {
    let name = name.to_bytes_with_nul();
    name.len() <= e.extensionName.len() && name.iter().zip(e.extensionName.iter()).all(|(a, b)| *a == *b as u8)
}

impl Gpu {
    /// Opens Vulkan and creates a device with one graphics queue.
    /// `library_path` overrides the default search (see `atlas_vk`).
    ///
    /// The library is trusted like the program itself: it is loaded into the
    /// process and called. Choosing it is the operator's decision (a bundled
    /// driver, the system's, or `ATLAS_VK_LIB`), never one made from data.
    ///
    /// With `surface`, the presentation extensions are enabled, the surface
    /// is created and the device is chosen among those that can present to
    /// it. Without, none of that is loaded.
    pub fn new(library_path: Option<&str>, surface: Option<SurfaceSource>) -> Result<Self, GpuError> {
        let lib = match library_path {
            Some(p) => {
                let c = CString::new(p).map_err(|_| GpuError::BadLibraryPath)?;
                Library::open(&c)
            }
            None => {
                let bundled = std::env::current_exe().is_ok_and(|exe| in_bundle(&exe));
                Library::open_first(default_library_candidates(bundled))
            }
        };
        let lib = lib.map_err(|e| match e {
            OpenError::NotLoaded => GpuError::NoVulkanLibrary,
            OpenError::NotVulkan => GpuError::NotVulkan,
            OpenError::Refused(r) => GpuError::DriverRefused(r),
        })?;
        let gipa = lib.get_instance_proc_addr;
        // SAFETY (all blocks below): arguments follow the Vulkan specification
        // for each command; pointers reference live locals for the call.
        let global = traced!(unsafe { GlobalFns::load(|n| gipa(VkInstance::NULL, n)) }.map_err(GpuError::MissingCommand)?);

        // Vulkan 1.1 is the baseline. A 1.0 implementation lacks the command
        // that reports the version, and would reject the 1.1 instance below
        // with an error that says nothing useful.
        let version = unsafe { VersionFns::load(|n| gipa(VkInstance::NULL, n)) }.map_err(|_| GpuError::VulkanTooOld(VK_API_VERSION_1_0))?;
        let mut instance_version = 0u32;
        check("vkEnumerateInstanceVersion", unsafe { (version.vkEnumerateInstanceVersion)(&mut instance_version) })?;
        if !at_least_1_1(instance_version) {
            return Err(GpuError::VulkanTooOld(instance_version));
        }

        // --- instance ---
        let mut count = 0u32;
        check("vkEnumerateInstanceExtensionProperties", unsafe {
            (global.vkEnumerateInstanceExtensionProperties)(null(), &mut count, null_mut())
        })?;
        let mut exts = vec![VkExtensionProperties::zeroed(); count as usize];
        let r = unsafe { (global.vkEnumerateInstanceExtensionProperties)(null(), &mut count, exts.as_mut_ptr()) };
        if r != VK_SUCCESS && r != VK_INCOMPLETE {
            return Err(GpuError::Vk { call: "vkEnumerateInstanceExtensionProperties", result: r });
        }
        exts.truncate(count as usize);
        let offered = |name: &CStr| exts.iter().any(|e| ext_is(e, name));
        let mut instance_exts = ExtList::new();
        // Non-conformant "portability" drivers (MoltenVK) are hidden by the
        // loader unless asked for. Conformant ones (KosmicKrisp) need nothing.
        let portability = offered(c"VK_KHR_portability_enumeration");
        if portability {
            instance_exts.push(c"VK_KHR_portability_enumeration");
        }
        if let Some(source) = surface {
            for required in [c"VK_KHR_surface", source.extension()] {
                if !offered(required) {
                    return Err(GpuError::MissingExtension(required.to_str().unwrap_or("?")));
                }
                instance_exts.push(required);
            }
            // Lets the surface list HDR colour spaces. Optional.
            if offered(c"VK_EXT_swapchain_colorspace") {
                instance_exts.push(c"VK_EXT_swapchain_colorspace");
            }
        }

        let app = VkApplicationInfo {
            pApplicationName: c"atlas".as_ptr(),
            pEngineName: c"atlas".as_ptr(),
            apiVersion: VK_API_VERSION_1_1,
            ..VkApplicationInfo::new()
        };
        let ci = VkInstanceCreateInfo {
            flags: if portability { VK_INSTANCE_CREATE_ENUMERATE_PORTABILITY_BIT_KHR } else { 0 },
            pApplicationInfo: &app,
            enabledExtensionCount: instance_exts.len,
            ppEnabledExtensionNames: instance_exts.ptr(),
            ..VkInstanceCreateInfo::new()
        };
        let mut instance = VkInstance::NULL;
        check("vkCreateInstance", unsafe { (global.vkCreateInstance)(&ci, null(), &mut instance) })?;
        // Without vkDestroyInstance the instance cannot be released at all.
        let destroy_instance = traced!(unsafe { InstanceUnwindFns::load(|n| gipa(instance, n)) }.map_err(GpuError::MissingCommand)?);
        // From here on, an early return destroys what exists (see `Unwind`).
        let mut unwind = Unwind {
            instance,
            destroy_instance: Some(destroy_instance),
            surface: VkSurfaceKHR::NULL,
            s: None,
            device: VkDevice::NULL,
            destroy_device: None,
        };
        let i = traced!(unsafe { InstanceFns::load(|n| gipa(instance, n)) }.map_err(GpuError::MissingCommand)?);

        // --- surface ---
        let mut s = None;
        let mut surface_handle = VkSurfaceKHR::NULL;
        if let Some(source) = surface {
            let fns = traced!(unsafe { SurfaceFns::load(|n| gipa(instance, n)) }.map_err(GpuError::MissingCommand)?);
            // SAFETY: the driver's own commands, just loaded.
            #[cfg(feature = "trace")]
            let fns = unsafe { atlas_vk::trace::answers::surface(fns) };
            unwind.s = Some(fns);
            s = Some(fns);
            // SAFETY: the instance is live and has the source's extension.
            surface_handle = unsafe { make_surface(gipa, instance, source)? };
            unwind.surface = surface_handle;
        }

        // --- physical device: prefer real GPUs over software ---
        let mut devices = [VkPhysicalDevice::NULL; 8];
        let mut n = devices.len() as u32;
        let r = unsafe { (i.vkEnumeratePhysicalDevices)(instance, &mut n, devices.as_mut_ptr()) };
        if r != VK_SUCCESS && r != VK_INCOMPLETE {
            return Err(GpuError::Vk { call: "vkEnumeratePhysicalDevices", result: r });
        }
        struct Candidate {
            score: u32,
            physical: VkPhysicalDevice,
            family: u32,
            timestamp_bits: u32,
            props: VkPhysicalDeviceProperties,
            subset: bool,
        }
        let mut best: Option<Candidate> = None;
        let mut saw_graphics_device = false;
        let mut missing_swapchain = false;
        // The answer of a device that failed to list its extensions.
        let mut broken = None;
        // The newest version among devices that are too old, if any.
        let mut too_old: Option<u32> = None;
        for &pd in &devices[..n as usize] {
            let mut props = VkPhysicalDeviceProperties::zeroed();
            unsafe { (i.vkGetPhysicalDeviceProperties)(pd, &mut props) };
            if !at_least_1_1(props.apiVersion) {
                // A 1.0 driver behind a 1.1 loader: it cannot take SPIR-V 1.3.
                too_old = Some(too_old.map_or(props.apiVersion, |v| v.max(props.apiVersion)));
                continue;
            }
            let mut families = [VkQueueFamilyProperties::zeroed(); 16];
            let mut fam_count = families.len() as u32;
            unsafe { (i.vkGetPhysicalDeviceQueueFamilyProperties)(pd, &mut fam_count, families.as_mut_ptr()) };
            let graphics = |f: &VkQueueFamilyProperties| f.queueCount > 0 && f.queueFlags & VK_QUEUE_GRAPHICS_BIT != 0;
            let mut family = None;
            for (idx, f) in families[..fam_count as usize].iter().enumerate() {
                if !graphics(f) {
                    continue;
                }
                saw_graphics_device = true;
                // One queue both renders and presents: no cross-queue hand-over.
                if let Some(s) = &s {
                    let mut supported: VkBool32 = VK_FALSE;
                    let r = unsafe { (s.vkGetPhysicalDeviceSurfaceSupportKHR)(pd, idx as u32, surface_handle, &mut supported) };
                    if r != VK_SUCCESS || supported == VK_FALSE {
                        continue;
                    }
                }
                family = Some(idx as u32);
                break;
            }
            let Some(family) = family else { continue };

            let mut count = 0u32;
            // A device that cannot even say what it supports is not used; the
            // others are unharmed.
            let r = unsafe { (i.vkEnumerateDeviceExtensionProperties)(pd, null(), &mut count, null_mut()) };
            if r != VK_SUCCESS {
                broken = Some(r);
                continue;
            }
            let mut dev_exts = vec![VkExtensionProperties::zeroed(); count as usize];
            let r = unsafe { (i.vkEnumerateDeviceExtensionProperties)(pd, null(), &mut count, dev_exts.as_mut_ptr()) };
            if r != VK_SUCCESS && r != VK_INCOMPLETE {
                broken = Some(r);
                continue;
            }
            dev_exts.truncate(count as usize);
            let has = |name: &CStr| dev_exts.iter().any(|e| ext_is(e, name));
            if surface.is_some() && !has(c"VK_KHR_swapchain") {
                missing_swapchain = true;
                continue;
            }
            let score = match props.deviceType {
                VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU => 4,
                VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU => 3,
                VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU => 2,
                VK_PHYSICAL_DEVICE_TYPE_CPU => 1,
                _ => 0,
            };
            if best.as_ref().is_none_or(|b| score > b.score) {
                // The specification requires enabling this extension when a device offers it.
                best = Some(Candidate {
                    score,
                    physical: pd,
                    family,
                    timestamp_bits: families[family as usize].timestampValidBits.min(64),
                    props,
                    subset: has(c"VK_KHR_portability_subset"),
                });
            }
        }
        let Some(Candidate { physical, family: queue_family, timestamp_bits, props, subset, .. }) = best else {
            return Err(if let Some(result) = broken {
                GpuError::Vk { call: "vkEnumerateDeviceExtensionProperties", result }
            } else if missing_swapchain {
                GpuError::MissingExtension("VK_KHR_swapchain")
            } else if let (Some(version), false) = (too_old, saw_graphics_device) {
                GpuError::VulkanTooOld(version)
            } else if surface.is_some() && saw_graphics_device {
                GpuError::NoPresentationDevice
            } else {
                GpuError::NoSuitableDevice
            });
        };

        // --- device ---
        let mut device_exts = ExtList::new();
        if subset {
            device_exts.push(c"VK_KHR_portability_subset");
        }
        if surface.is_some() {
            device_exts.push(c"VK_KHR_swapchain");
        }
        let priority = 1.0f32;
        let qci = VkDeviceQueueCreateInfo {
            queueFamilyIndex: queue_family,
            queueCount: 1,
            pQueuePriorities: &priority,
            ..VkDeviceQueueCreateInfo::new()
        };
        let dci = VkDeviceCreateInfo {
            queueCreateInfoCount: 1,
            pQueueCreateInfos: &qci,
            enabledExtensionCount: device_exts.len,
            ppEnabledExtensionNames: device_exts.ptr(),
            ..VkDeviceCreateInfo::new()
        };
        let mut device = VkDevice::NULL;
        check("vkCreateDevice", unsafe { (i.vkCreateDevice)(physical, &dci, null(), &mut device) })?;
        let destroy_device = match unsafe { DeviceUnwindFns::load(|n| (i.vkGetDeviceProcAddr)(device, n)) } {
            Ok(f) => traced!(f),
            Err(name) => {
                // A device without vkDestroyDevice cannot be released, and an
                // instance must not be destroyed before its devices: leak both.
                core::mem::forget(unwind);
                return Err(GpuError::MissingCommand(name));
            }
        };
        unwind.device = device;
        unwind.destroy_device = Some(destroy_device);
        let d = traced!(unsafe { DeviceFns::load(|n| (i.vkGetDeviceProcAddr)(device, n)) }.map_err(GpuError::MissingCommand)?);
        #[cfg(feature = "trace")]
        // SAFETY: the driver's own commands, just loaded.
        let d = unsafe { atlas_vk::trace::order::device(d) };
        let w = match surface {
            Some(_) => {
                let w = traced!(unsafe { SwapchainFns::load(|n| (i.vkGetDeviceProcAddr)(device, n)) }.map_err(GpuError::MissingCommand)?);
                #[cfg(feature = "trace")]
                // SAFETY: the driver's own commands, just loaded.
                let w = unsafe { atlas_vk::trace::order::swapchain(w) };
                Some(w)
            }
            None => None,
        };
        let mut queue = VkQueue::NULL;
        unsafe { (d.vkGetDeviceQueue)(device, queue_family, 0, &mut queue) };
        let mut mem_props = VkPhysicalDeviceMemoryProperties::zeroed();
        unsafe { (i.vkGetPhysicalDeviceMemoryProperties)(physical, &mut mem_props) };

        let mut name = [0u8; 256];
        for (dst, src) in name.iter_mut().zip(props.deviceName.iter()) {
            *dst = *src as u8;
        }
        let info = DeviceInfo {
            name,
            entry: lib.entry,
            api_version: props.apiVersion,
            device_type: props.deviceType,
            max_image_dimension_2d: props.limits.maxImageDimension2D,
            max_target_dimension: props
                .limits
                .maxImageDimension2D
                .min(props.limits.maxFramebufferWidth)
                .min(props.limits.maxFramebufferHeight)
                .min(props.limits.maxViewportDimensions[0])
                .min(props.limits.maxViewportDimensions[1]),
            max_push_constants: props.limits.maxPushConstantsSize,
            max_allocations: props.limits.maxMemoryAllocationCount,
            timestamp_period: props.limits.timestampPeriod,
            timestamp_bits,
        };
        // Everything exists: ownership passes to the `Gpu` (see its `Drop`).
        core::mem::forget(unwind);
        Ok(Self {
            gipa,
            instance,
            physical,
            device,
            queue,
            queue_family,
            i,
            d,
            info,
            surface: surface_handle,
            platform: surface.map(SurfaceSource::extension),
            s,
            w,
            t: None,
            mem_props,
            stats: GpuMemStats::default(),
            abandoned: false,
        })
    }

    #[inline]
    pub fn stats(&self) -> GpuMemStats {
        self.stats
    }
    #[inline]
    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }
    /// The device handle, for recording commands through [`fns`](Self::fns).
    #[inline]
    pub fn device(&self) -> VkDevice {
        self.device
    }
    /// The one graphics (and present) queue.
    #[inline]
    pub fn queue(&self) -> VkQueue {
        self.queue
    }
    /// Device-level commands, for direct use on hot paths. Calling one is
    /// `unsafe`: the caller owns the Vulkan rules for it.
    #[inline]
    pub fn fns(&self) -> &DeviceFns {
        &self.d
    }
    /// `VK_KHR_swapchain` commands; `None` when presentation is off.
    #[inline]
    pub fn swapchain_fns(&self) -> Option<&SwapchainFns> {
        self.w.as_ref()
    }

    /// Whether `format` can be a colour attachment (optimal tiling). `false`
    /// for a number that is not a format this crate knows.
    pub fn can_render_to(&self, format: u32) -> bool {
        if !known_format(format) {
            return false;
        }
        let mut props = VkFormatProperties::zeroed();
        // SAFETY: valid physical device, a valid format and an out-pointer.
        unsafe { (self.i.vkGetPhysicalDeviceFormatProperties)(self.physical, format, &mut props) };
        props.optimalTilingFeatures & VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT != 0
    }

    /// Fails unless a `width` x `height` render target fits the device.
    pub fn check_target_size(&self, width: u32, height: u32) -> Result<(), GpuError> {
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidArgument("a render target must not be empty"));
        }
        let max = self.info.max_target_dimension;
        if width > max || height > max { Err(GpuError::TargetTooLarge { max }) } else { Ok(()) }
    }

    fn allocate(&mut self, req: &VkMemoryRequirements, required: u32, preferred: u32) -> Result<VkDeviceMemory, GpuError> {
        let types = &self.mem_props.memoryTypes[..self.mem_props.memoryTypeCount.min(VK_MAX_MEMORY_TYPES) as usize];
        let memory_type = choose_memory_type(types, req.memoryTypeBits, required, preferred).ok_or(GpuError::NoMemoryType)?;
        // Vulkan leaves both of these to the caller.
        let heap = self.mem_props.memoryHeaps.get(types[memory_type as usize].heapIndex as usize);
        if heap.is_none_or(|h| req.size > h.size) {
            return Err(GpuError::Vk { call: "vkAllocateMemory", result: VK_ERROR_OUT_OF_DEVICE_MEMORY });
        }
        if self.stats.live_allocations >= self.info.max_allocations {
            return Err(GpuError::TooManyAllocations);
        }
        let ai = VkMemoryAllocateInfo { allocationSize: req.size, memoryTypeIndex: memory_type, ..VkMemoryAllocateInfo::new() };
        let mut memory = VkDeviceMemory::NULL;
        // SAFETY: valid device, create info and out-pointer.
        check("vkAllocateMemory", unsafe { (self.d.vkAllocateMemory)(self.device, &ai, null(), &mut memory) })?;
        self.stats.live_bytes += req.size;
        self.stats.peak_bytes = self.stats.peak_bytes.max(self.stats.live_bytes);
        self.stats.live_allocations += 1;
        Ok(memory)
    }

    fn free(&mut self, memory: VkDeviceMemory, bytes: u64) {
        if !memory.is_null() {
            // SAFETY: `memory` was allocated from this device and is no longer bound to live objects.
            unsafe { (self.d.vkFreeMemory)(self.device, memory, null()) };
            self.stats.live_bytes -= bytes;
            self.stats.live_allocations -= 1;
        }
    }

    /// Whether [`create_image`](Self::create_image) would accept these
    /// arguments: a known format the device can use this way, at this size.
    pub fn check_image(&self, width: u32, height: u32, format: u32, usage: u32) -> Result<(), GpuError> {
        const KNOWN_USAGE: u32 = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT
            | VK_IMAGE_USAGE_TRANSFER_SRC_BIT
            | VK_IMAGE_USAGE_TRANSFER_DST_BIT
            | VK_IMAGE_USAGE_SAMPLED_BIT;
        // Every image here gets a view, which an image that is only copied
        // from or to cannot have.
        const VIEWED: u32 = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_SAMPLED_BIT;
        if usage & VIEWED == 0 || usage & !KNOWN_USAGE != 0 {
            return Err(GpuError::InvalidArgument("image usage"));
        }
        if !known_format(format) {
            return Err(GpuError::UnsupportedFormat(format));
        }
        // The checks that need no driver come first: a request that fails
        // them causes no Vulkan call at all.
        self.check_target_size(width, height)?;
        if usage & VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT != 0 && !self.can_render_to(format) {
            return Err(GpuError::UnsupportedFormat(format));
        }
        // What the device supports for exactly this combination.
        let mut limits = VkImageFormatProperties::zeroed();
        // SAFETY: valid physical device; format and usage were checked to be
        // values Vulkan defines; out-pointer to a local.
        let supported = unsafe {
            (self.i.vkGetPhysicalDeviceImageFormatProperties)(
                self.physical,
                format,
                VK_IMAGE_TYPE_2D,
                VK_IMAGE_TILING_OPTIMAL,
                usage,
                0,
                &mut limits,
            )
        };
        match supported {
            VK_SUCCESS => {}
            VK_ERROR_FORMAT_NOT_SUPPORTED => return Err(GpuError::UnsupportedFormat(format)),
            result => return Err(GpuError::Vk { call: "vkGetPhysicalDeviceImageFormatProperties", result }),
        }
        if width > limits.maxExtent.width || height > limits.maxExtent.height {
            return Err(GpuError::TargetTooLarge { max: limits.maxExtent.width.min(limits.maxExtent.height) });
        }
        Ok(())
    }

    /// Creates a single-mip 2D colour image, its memory and a view. Format,
    /// usage and size are checked against the device first
    /// ([`check_image`](Self::check_image)).
    pub fn create_image(&mut self, width: u32, height: u32, format: u32, usage: u32) -> Result<Image, GpuError> {
        self.check_image(width, height, format, usage)?;
        let ci = VkImageCreateInfo {
            imageType: VK_IMAGE_TYPE_2D,
            format,
            extent: VkExtent3D { width, height, depth: 1 },
            mipLevels: 1,
            arrayLayers: 1,
            samples: VK_SAMPLE_COUNT_1_BIT,
            tiling: VK_IMAGE_TILING_OPTIMAL,
            usage,
            sharingMode: VK_SHARING_MODE_EXCLUSIVE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            ..VkImageCreateInfo::new()
        };
        let mut out = Image { width, height, format, ..Image::NULL };
        // SAFETY: valid device and create infos; partial results are destroyed on failure.
        check("vkCreateImage", unsafe { (self.d.vkCreateImage)(self.device, &ci, null(), &mut out.image) })?;
        self.stats.live_objects += 1;
        let mut req = VkMemoryRequirements::zeroed();
        unsafe { (self.d.vkGetImageMemoryRequirements)(self.device, out.image, &mut req) };
        let result: Result<(), GpuError> = (|| {
            out.memory = self.allocate(&req, 0, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)?;
            out.bytes = req.size;
            check("vkBindImageMemory", unsafe { (self.d.vkBindImageMemory)(self.device, out.image, out.memory, 0) })?;
            let vi = VkImageViewCreateInfo {
                image: out.image,
                viewType: VK_IMAGE_VIEW_TYPE_2D,
                format,
                subresourceRange: VkImageSubresourceRange {
                    aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                    baseMipLevel: 0,
                    levelCount: 1,
                    baseArrayLayer: 0,
                    layerCount: 1,
                },
                ..VkImageViewCreateInfo::new()
            };
            check("vkCreateImageView", unsafe { (self.d.vkCreateImageView)(self.device, &vi, null(), &mut out.view) })?;
            self.stats.live_objects += 1;
            Ok(())
        })();
        match result {
            Ok(()) => Ok(out),
            Err(e) => {
                // SAFETY: `out` holds what was created above and nothing uses it.
                unsafe { self.destroy_image(out) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// `img` came from [`create_image`](Self::create_image) of this `Gpu`
    /// (or is [`Image::NULL`]), has not been destroyed, and no pending
    /// command buffer, framebuffer or view still uses it.
    pub unsafe fn destroy_image(&mut self, img: Image) {
        // SAFETY: per the contract above.
        unsafe {
            if !img.view.is_null() {
                (self.d.vkDestroyImageView)(self.device, img.view, null());
                self.stats.live_objects -= 1;
            }
            if !img.image.is_null() {
                (self.d.vkDestroyImage)(self.device, img.image, null());
                self.stats.live_objects -= 1;
            }
        }
        self.free(img.memory, img.bytes);
    }

    /// Creates a host-visible buffer and maps it for its whole lifetime.
    /// `usage` is any of the transfer-source and transfer-destination bits.
    pub fn create_host_buffer(&mut self, size: u64, usage: u32) -> Result<HostBuffer, GpuError> {
        if size == 0 {
            return Err(GpuError::InvalidArgument("a buffer must not be empty"));
        }
        if usage == 0 || usage & !(VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT) != 0 {
            return Err(GpuError::InvalidArgument("buffer usage"));
        }
        // Larger than all of the device's memory: refused before the driver
        // rounds the size up.
        let heaps = &self.mem_props.memoryHeaps[..self.mem_props.memoryHeapCount.min(VK_MAX_MEMORY_HEAPS) as usize];
        if heaps.iter().all(|h| size > h.size) {
            return Err(GpuError::InvalidArgument("a buffer larger than the device's memory"));
        }
        let ci = VkBufferCreateInfo { size, usage, sharingMode: VK_SHARING_MODE_EXCLUSIVE, ..VkBufferCreateInfo::new() };
        let mut out = HostBuffer { size, ..HostBuffer::NULL };
        // SAFETY: valid device and create infos; partial results are destroyed on failure.
        check("vkCreateBuffer", unsafe { (self.d.vkCreateBuffer)(self.device, &ci, null(), &mut out.buffer) })?;
        self.stats.live_objects += 1;
        let mut req = VkMemoryRequirements::zeroed();
        unsafe { (self.d.vkGetBufferMemoryRequirements)(self.device, out.buffer, &mut req) };
        let result: Result<(), GpuError> = (|| {
            out.memory = self.allocate(
                &req,
                VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT,
                VK_MEMORY_PROPERTY_HOST_CACHED_BIT,
            )?;
            out.bytes = req.size;
            check("vkBindBufferMemory", unsafe { (self.d.vkBindBufferMemory)(self.device, out.buffer, out.memory, 0) })?;
            let mut p: *mut c_void = null_mut();
            check("vkMapMemory", unsafe { (self.d.vkMapMemory)(self.device, out.memory, 0, VK_WHOLE_SIZE, 0, &mut p) })?;
            out.mapped = p as *mut u8;
            Ok(())
        })();
        match result {
            Ok(()) => Ok(out),
            Err(e) => {
                // SAFETY: `out` holds what was created above and nothing uses it.
                unsafe { self.destroy_host_buffer(out) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// `buf` came from [`create_host_buffer`](Self::create_host_buffer) of
    /// this `Gpu` (or is [`HostBuffer::NULL`]), has not been destroyed, no
    /// pending command buffer uses it, and nothing reads `buf.mapped` after
    /// this call.
    pub unsafe fn destroy_host_buffer(&mut self, buf: HostBuffer) {
        // SAFETY: per the contract above. Freeing memory implicitly unmaps it.
        unsafe {
            if !buf.buffer.is_null() {
                (self.d.vkDestroyBuffer)(self.device, buf.buffer, null());
                self.stats.live_objects -= 1;
            }
        }
        self.free(buf.memory, buf.bytes);
    }

    /// One colour attachment, cleared on load, stored, left as `end` says.
    /// Its two dependencies order a frame after the previous use of the
    /// image (a copy, or the wait for a swapchain image) and before the next
    /// copy out of it.
    pub fn create_color_render_pass(&mut self, format: u32, end: PassEnd) -> Result<VkRenderPass, GpuError> {
        if !self.can_render_to(format) {
            return Err(GpuError::UnsupportedFormat(format));
        }
        let final_layout = match end {
            PassEnd::CopySource => VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
            // The layout exists only with the swapchain extension enabled.
            PassEnd::Present if self.w.is_some() => VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
            PassEnd::Present => return Err(GpuError::InvalidArgument("a presenting pass needs a surface")),
        };
        let attachment = VkAttachmentDescription {
            flags: 0,
            format,
            samples: VK_SAMPLE_COUNT_1_BIT,
            loadOp: VK_ATTACHMENT_LOAD_OP_CLEAR,
            storeOp: VK_ATTACHMENT_STORE_OP_STORE,
            stencilLoadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            finalLayout: final_layout,
        };
        let color_ref = VkAttachmentReference { attachment: 0, layout: VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL };
        let subpass = VkSubpassDescription {
            pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS,
            colorAttachmentCount: 1,
            pColorAttachments: &color_ref,
            ..VkSubpassDescription::zeroed()
        };
        let deps = [
            // The previous frame's copy must finish before this frame clears.
            VkSubpassDependency {
                srcSubpass: VK_SUBPASS_EXTERNAL,
                dstSubpass: 0,
                srcStageMask: VK_PIPELINE_STAGE_TRANSFER_BIT | VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                dstStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                srcAccessMask: VK_ACCESS_TRANSFER_READ_BIT,
                dstAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dependencyFlags: 0,
            },
            // Rendering must finish before the copy reads the image.
            VkSubpassDependency {
                srcSubpass: 0,
                dstSubpass: VK_SUBPASS_EXTERNAL,
                srcStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                dstStageMask: VK_PIPELINE_STAGE_TRANSFER_BIT,
                srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dstAccessMask: VK_ACCESS_TRANSFER_READ_BIT,
                dependencyFlags: 0,
            },
        ];
        let ci = VkRenderPassCreateInfo {
            attachmentCount: 1,
            pAttachments: &attachment,
            subpassCount: 1,
            pSubpasses: &subpass,
            dependencyCount: deps.len() as u32,
            pDependencies: deps.as_ptr(),
            ..VkRenderPassCreateInfo::new()
        };
        let mut pass = VkRenderPass::NULL;
        // SAFETY: valid device; all pointers reference live locals.
        check("vkCreateRenderPass", unsafe { (self.d.vkCreateRenderPass)(self.device, &ci, null(), &mut pass) })?;
        self.stats.live_objects += 1;
        Ok(pass)
    }

    /// # Safety
    /// `pass` was created by this `Gpu` (or is null), has not been destroyed,
    /// and no framebuffer, pipeline or pending command buffer still uses it.
    pub unsafe fn destroy_render_pass(&mut self, pass: VkRenderPass) {
        if !pass.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyRenderPass)(self.device, pass, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// # Safety
    /// `pass` and `view` are live objects of this `Gpu`; `view` has the
    /// pass's format and is at least `width` x `height`, which are within
    /// [`check_target_size`](Self::check_target_size).
    pub unsafe fn create_framebuffer(
        &mut self,
        pass: VkRenderPass,
        view: VkImageView,
        width: u32,
        height: u32,
    ) -> Result<VkFramebuffer, GpuError> {
        let ci = VkFramebufferCreateInfo {
            renderPass: pass,
            attachmentCount: 1,
            pAttachments: &view,
            width,
            height,
            layers: 1,
            ..VkFramebufferCreateInfo::new()
        };
        let mut fb = VkFramebuffer::NULL;
        // SAFETY: valid device; pointers reference live locals.
        check("vkCreateFramebuffer", unsafe { (self.d.vkCreateFramebuffer)(self.device, &ci, null(), &mut fb) })?;
        self.stats.live_objects += 1;
        Ok(fb)
    }

    /// # Safety
    /// `fb` was created by this `Gpu` (or is null), has not been destroyed,
    /// and no pending command buffer uses it.
    pub unsafe fn destroy_framebuffer(&mut self, fb: VkFramebuffer) {
        if !fb.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyFramebuffer)(self.device, fb, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// # Safety
    /// `spirv` is a valid SPIR-V module for Vulkan 1.1. Drivers do not
    /// validate it: anything else is undefined behaviour.
    pub unsafe fn create_shader_module(&mut self, spirv: &[u32]) -> Result<VkShaderModule, GpuError> {
        let ci =
            VkShaderModuleCreateInfo { codeSize: core::mem::size_of_val(spirv), pCode: spirv.as_ptr(), ..VkShaderModuleCreateInfo::new() };
        let mut module = VkShaderModule::NULL;
        // SAFETY: `spirv` is a u32-aligned slice that outlives the call.
        check("vkCreateShaderModule", unsafe { (self.d.vkCreateShaderModule)(self.device, &ci, null(), &mut module) })?;
        self.stats.live_objects += 1;
        Ok(module)
    }

    /// # Safety
    /// `module` was created by this `Gpu` (or is null) and has not been
    /// destroyed.
    pub unsafe fn destroy_shader_module(&mut self, module: VkShaderModule) {
        if !module.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyShaderModule)(self.device, module, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// A layout with no descriptor sets and one push-constant range of
    /// `bytes` bytes for the vertex and/or fragment stage.
    pub fn create_push_layout(&mut self, stages: u32, bytes: u32) -> Result<VkPipelineLayout, GpuError> {
        if stages == 0 || stages & !(VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT) != 0 {
            return Err(GpuError::InvalidArgument("push-constant stages"));
        }
        if bytes == 0 || bytes % 4 != 0 || bytes > self.info.max_push_constants {
            return Err(GpuError::InvalidArgument("push-constant size"));
        }
        let range = VkPushConstantRange { stageFlags: stages, offset: 0, size: bytes };
        let ci = VkPipelineLayoutCreateInfo { pushConstantRangeCount: 1, pPushConstantRanges: &range, ..VkPipelineLayoutCreateInfo::new() };
        let mut layout = VkPipelineLayout::NULL;
        // SAFETY: valid device; pointers reference live locals.
        check("vkCreatePipelineLayout", unsafe { (self.d.vkCreatePipelineLayout)(self.device, &ci, null(), &mut layout) })?;
        self.stats.live_objects += 1;
        Ok(layout)
    }

    /// # Safety
    /// `layout` was created by this `Gpu` (or is null), has not been
    /// destroyed, and no pending command buffer uses it.
    pub unsafe fn destroy_pipeline_layout(&mut self, layout: VkPipelineLayout) {
        if !layout.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyPipelineLayout)(self.device, layout, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// # Safety
    /// The handles in `desc` are live objects of this `Gpu`; the modules are
    /// a vertex and a fragment shader with an entry point `main` whose
    /// interfaces match each other, the layout and the pass; `desc.spec`
    /// holds a valid value for every specialization constant it covers
    /// (0 or 1 for a boolean).
    pub unsafe fn create_screen_pipeline(&mut self, desc: &ScreenPipelineDesc<'_>) -> Result<VkPipeline, GpuError> {
        const MAX_SPEC: usize = 16;
        assert!(desc.spec.len() <= MAX_SPEC, "too many specialization constants");
        let mut entries = [VkSpecializationMapEntry { constantID: 0, offset: 0, size: 4 }; MAX_SPEC];
        for (idx, e) in entries.iter_mut().enumerate() {
            e.constantID = idx as u32;
            e.offset = idx as u32 * 4;
        }
        let spec = VkSpecializationInfo {
            mapEntryCount: desc.spec.len() as u32,
            pMapEntries: entries.as_ptr(),
            dataSize: core::mem::size_of_val(desc.spec),
            pData: desc.spec.as_ptr() as *const c_void,
        };
        let stages = [
            VkPipelineShaderStageCreateInfo {
                stage: VK_SHADER_STAGE_VERTEX_BIT,
                module: desc.vert,
                pName: c"main".as_ptr(),
                ..VkPipelineShaderStageCreateInfo::new()
            },
            VkPipelineShaderStageCreateInfo {
                stage: VK_SHADER_STAGE_FRAGMENT_BIT,
                module: desc.frag,
                pName: c"main".as_ptr(),
                pSpecializationInfo: if desc.spec.is_empty() { null() } else { &spec },
                ..VkPipelineShaderStageCreateInfo::new()
            },
        ];
        let vertex_input = VkPipelineVertexInputStateCreateInfo::new();
        let input_assembly = VkPipelineInputAssemblyStateCreateInfo {
            topology: VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
            ..VkPipelineInputAssemblyStateCreateInfo::new()
        };
        // Viewport and scissor are dynamic: resizing never recompiles pipelines.
        let viewport = VkPipelineViewportStateCreateInfo { viewportCount: 1, scissorCount: 1, ..VkPipelineViewportStateCreateInfo::new() };
        let raster = VkPipelineRasterizationStateCreateInfo {
            polygonMode: VK_POLYGON_MODE_FILL,
            cullMode: VK_CULL_MODE_NONE,
            frontFace: VK_FRONT_FACE_COUNTER_CLOCKWISE,
            lineWidth: 1.0,
            ..VkPipelineRasterizationStateCreateInfo::new()
        };
        let multisample = VkPipelineMultisampleStateCreateInfo {
            rasterizationSamples: VK_SAMPLE_COUNT_1_BIT,
            ..VkPipelineMultisampleStateCreateInfo::new()
        };
        let blend_attachment = VkPipelineColorBlendAttachmentState {
            colorWriteMask: VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT,
            ..VkPipelineColorBlendAttachmentState::zeroed()
        };
        let blend = VkPipelineColorBlendStateCreateInfo {
            attachmentCount: 1,
            pAttachments: &blend_attachment,
            ..VkPipelineColorBlendStateCreateInfo::new()
        };
        let dynamic_states = [VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR];
        let dynamic = VkPipelineDynamicStateCreateInfo {
            dynamicStateCount: dynamic_states.len() as u32,
            pDynamicStates: dynamic_states.as_ptr(),
            ..VkPipelineDynamicStateCreateInfo::new()
        };
        let ci = VkGraphicsPipelineCreateInfo {
            stageCount: stages.len() as u32,
            pStages: stages.as_ptr(),
            pVertexInputState: &vertex_input,
            pInputAssemblyState: &input_assembly,
            pViewportState: &viewport,
            pRasterizationState: &raster,
            pMultisampleState: &multisample,
            pColorBlendState: &blend,
            pDynamicState: &dynamic,
            layout: desc.layout,
            renderPass: desc.render_pass,
            subpass: 0,
            basePipelineIndex: -1,
            ..VkGraphicsPipelineCreateInfo::new()
        };
        let mut pipeline = VkPipeline::NULL;
        // SAFETY: valid device; every pointer references a live local.
        check("vkCreateGraphicsPipelines", unsafe {
            (self.d.vkCreateGraphicsPipelines)(self.device, VkPipelineCache::NULL, 1, &ci, null(), &mut pipeline)
        })?;
        self.stats.live_objects += 1;
        Ok(pipeline)
    }

    /// # Safety
    /// `pipeline` was created by this `Gpu` (or is null), has not been
    /// destroyed, and no pending command buffer uses it.
    pub unsafe fn destroy_pipeline(&mut self, pipeline: VkPipeline) {
        if !pipeline.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyPipeline)(self.device, pipeline, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// A command pool whose buffers are reset individually, plus one primary
    /// command buffer from it (freed with the pool).
    pub fn create_command_pool(&mut self) -> Result<(VkCommandPool, VkCommandBuffer), GpuError> {
        let pool = self.create_empty_command_pool()?;
        // SAFETY: `pool` was just created here and nothing else knows it.
        unsafe {
            match self.allocate_command_buffer(pool) {
                Ok(cmd) => Ok((pool, cmd)),
                Err(e) => {
                    self.destroy_command_pool(pool);
                    Err(e)
                }
            }
        }
    }

    /// One more primary command buffer from `pool` (freed with the pool).
    ///
    /// # Safety
    /// `pool` is a live command pool of this `Gpu`.
    pub unsafe fn allocate_command_buffer(&mut self, pool: VkCommandPool) -> Result<VkCommandBuffer, GpuError> {
        let ai = VkCommandBufferAllocateInfo {
            commandPool: pool,
            level: VK_COMMAND_BUFFER_LEVEL_PRIMARY,
            commandBufferCount: 1,
            ..VkCommandBufferAllocateInfo::new()
        };
        let mut cmd = VkCommandBuffer::NULL;
        // SAFETY: valid device and pool; pointers reference live locals.
        check("vkAllocateCommandBuffers", unsafe { (self.d.vkAllocateCommandBuffers)(self.device, &ai, &mut cmd) })?;
        Ok(cmd)
    }

    fn create_empty_command_pool(&mut self) -> Result<VkCommandPool, GpuError> {
        let ci = VkCommandPoolCreateInfo {
            flags: VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT,
            queueFamilyIndex: self.queue_family,
            ..VkCommandPoolCreateInfo::new()
        };
        let mut pool = VkCommandPool::NULL;
        // SAFETY: valid device; pointers reference live locals.
        check("vkCreateCommandPool", unsafe { (self.d.vkCreateCommandPool)(self.device, &ci, null(), &mut pool) })?;
        self.stats.live_objects += 1;
        Ok(pool)
    }

    /// # Safety
    /// `pool` was created by this `Gpu` (or is null), has not been
    /// destroyed, and none of its command buffers is pending.
    pub unsafe fn destroy_command_pool(&mut self, pool: VkCommandPool) {
        if !pool.is_null() {
            // SAFETY: created from this device; its buffers are not executing.
            unsafe { (self.d.vkDestroyCommandPool)(self.device, pool, null()) };
            self.stats.live_objects -= 1;
        }
    }

    pub fn create_fence(&mut self) -> Result<VkFence, GpuError> {
        let ci = VkFenceCreateInfo::new();
        let mut fence = VkFence::NULL;
        // SAFETY: valid device; pointers reference live locals.
        check("vkCreateFence", unsafe { (self.d.vkCreateFence)(self.device, &ci, null(), &mut fence) })?;
        self.stats.live_objects += 1;
        Ok(fence)
    }

    /// # Safety
    /// `fence` was created by this `Gpu` (or is null), has not been
    /// destroyed, and no pending submission uses it.
    pub unsafe fn destroy_fence(&mut self, fence: VkFence) {
        if !fence.is_null() {
            // SAFETY: created from this device, not in use by a pending submission.
            unsafe { (self.d.vkDestroyFence)(self.device, fence, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// A pool of `count` (1 to 64) timestamp queries, and the commands to use
    /// them. `None` when the device cannot time this queue.
    pub fn create_timestamp_pool(&mut self, count: u32) -> Result<Option<(VkQueryPool, TimingFns)>, GpuError> {
        if !(1..=64).contains(&count) {
            return Err(GpuError::InvalidArgument("timestamp query count"));
        }
        if self.info.timestamp_bits == 0 {
            return Ok(None);
        }
        let t = match self.t {
            Some(t) => t,
            None => {
                // SAFETY: a live device; the names are those of the table.
                let t = traced!(
                    unsafe { TimingFns::load(|n| (self.i.vkGetDeviceProcAddr)(self.device, n)) }.map_err(GpuError::MissingCommand)?
                );
                *self.t.insert(t)
            }
        };
        let ci = VkQueryPoolCreateInfo { queryType: VK_QUERY_TYPE_TIMESTAMP, queryCount: count, ..VkQueryPoolCreateInfo::new() };
        let mut pool = VkQueryPool::NULL;
        // SAFETY: valid device; pointers reference live locals.
        check("vkCreateQueryPool", unsafe { (t.vkCreateQueryPool)(self.device, &ci, null(), &mut pool) })?;
        self.stats.live_objects += 1;
        Ok(Some((pool, t)))
    }

    /// # Safety
    /// `pool` was created by this `Gpu` (or is null), has not been destroyed,
    /// and no pending submission uses it.
    pub unsafe fn destroy_query_pool(&mut self, pool: VkQueryPool) {
        if let (Some(t), false) = (self.t, pool.is_null()) {
            // SAFETY: created from this device, not in use by a pending submission.
            unsafe { (t.vkDestroyQueryPool)(self.device, pool, null()) };
            self.stats.live_objects -= 1;
        }
    }

    pub fn create_semaphore(&mut self) -> Result<VkSemaphore, GpuError> {
        let ci = VkSemaphoreCreateInfo::new();
        let mut semaphore = VkSemaphore::NULL;
        // SAFETY: valid device; pointers reference live locals.
        check("vkCreateSemaphore", unsafe { (self.d.vkCreateSemaphore)(self.device, &ci, null(), &mut semaphore) })?;
        self.stats.live_objects += 1;
        Ok(semaphore)
    }

    /// # Safety
    /// `semaphore` was created by this `Gpu` (or is null), has not been
    /// destroyed, and no pending operation uses it.
    pub unsafe fn destroy_semaphore(&mut self, semaphore: VkSemaphore) {
        if !semaphore.is_null() {
            // SAFETY: created from this device, no pending operation uses it.
            unsafe { (self.d.vkDestroySemaphore)(self.device, semaphore, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// A colour view of an image the engine does not own (a swapchain image).
    ///
    /// # Safety
    /// `image` is a live 2D colour image of this device with format `format`.
    pub unsafe fn create_image_view(&mut self, image: VkImage, format: u32) -> Result<VkImageView, GpuError> {
        let vi = VkImageViewCreateInfo {
            image,
            viewType: VK_IMAGE_VIEW_TYPE_2D,
            format,
            subresourceRange: VkImageSubresourceRange {
                aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
                baseMipLevel: 0,
                levelCount: 1,
                baseArrayLayer: 0,
                layerCount: 1,
            },
            ..VkImageViewCreateInfo::new()
        };
        let mut view = VkImageView::NULL;
        // SAFETY: valid device and image; pointers reference live locals.
        check("vkCreateImageView", unsafe { (self.d.vkCreateImageView)(self.device, &vi, null(), &mut view) })?;
        self.stats.live_objects += 1;
        Ok(view)
    }

    /// # Safety
    /// `view` was created by this `Gpu` (or is null), has not been
    /// destroyed, and no framebuffer or pending command buffer uses it.
    pub unsafe fn destroy_image_view(&mut self, view: VkImageView) {
        if !view.is_null() {
            // SAFETY: created from this device, no longer in use.
            unsafe { (self.d.vkDestroyImageView)(self.device, view, null()) };
            self.stats.live_objects -= 1;
        }
    }

    // --- presentation (all of it requires `Gpu::new` with a surface) ---

    fn surface_fns(&self) -> Result<&SurfaceFns, GpuError> {
        self.s.as_ref().ok_or(GpuError::InvalidArgument("this Gpu was created without a surface"))
    }

    fn swap_fns(&self) -> Result<&SwapchainFns, GpuError> {
        self.w.as_ref().ok_or(GpuError::InvalidArgument("this Gpu was created without a surface"))
    }

    pub fn surface_capabilities(&self) -> Result<VkSurfaceCapabilitiesKHR, GpuError> {
        let get = self.surface_fns()?.vkGetPhysicalDeviceSurfaceCapabilitiesKHR;
        let mut caps = VkSurfaceCapabilitiesKHR::zeroed();
        // SAFETY: valid physical device and surface; out-pointer to a local.
        check("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", unsafe { get(self.physical, self.surface, &mut caps) })?;
        Ok(caps)
    }

    /// Fills `out` with the surface's formats; returns how many were written
    /// (a longer list is cut off at `out.len()`).
    pub fn surface_formats(&self, out: &mut [VkSurfaceFormatKHR]) -> Result<usize, GpuError> {
        let get = self.surface_fns()?.vkGetPhysicalDeviceSurfaceFormatsKHR;
        let mut count = out.len() as u32;
        // SAFETY: `out` has room for `count` entries.
        let r = unsafe { get(self.physical, self.surface, &mut count, out.as_mut_ptr()) };
        if r != VK_SUCCESS && r != VK_INCOMPLETE {
            return Err(GpuError::Vk { call: "vkGetPhysicalDeviceSurfaceFormatsKHR", result: r });
        }
        Ok(count as usize)
    }

    /// Fills `out` with the surface's present modes; returns how many.
    pub fn surface_present_modes(&self, out: &mut [u32]) -> Result<usize, GpuError> {
        let get = self.surface_fns()?.vkGetPhysicalDeviceSurfacePresentModesKHR;
        let mut count = out.len() as u32;
        // SAFETY: `out` has room for `count` entries.
        let r = unsafe { get(self.physical, self.surface, &mut count, out.as_mut_ptr()) };
        if r != VK_SUCCESS && r != VK_INCOMPLETE {
            return Err(GpuError::Vk { call: "vkGetPhysicalDeviceSurfacePresentModesKHR", result: r });
        }
        Ok(count as usize)
    }

    /// Creates a swapchain. `old` (may be null) is retired by Vulkan and must
    /// still be destroyed by the caller.
    ///
    /// # Safety
    /// Every value in `desc` is one the surface reported as supported
    /// (format and colour space, present mode, usage, transform, alpha) and
    /// the extent and image count are within its capabilities; `old` is null
    /// or a live swapchain of this `Gpu` for the same surface.
    pub unsafe fn create_swapchain(&mut self, desc: &SwapchainDesc, old: VkSwapchainKHR) -> Result<VkSwapchainKHR, GpuError> {
        let ci = VkSwapchainCreateInfoKHR {
            surface: self.surface,
            minImageCount: desc.min_image_count,
            imageFormat: desc.format.format,
            imageColorSpace: desc.format.colorSpace,
            imageExtent: desc.extent,
            imageArrayLayers: 1,
            imageUsage: desc.usage,
            imageSharingMode: VK_SHARING_MODE_EXCLUSIVE,
            preTransform: desc.pre_transform,
            compositeAlpha: desc.composite_alpha,
            presentMode: desc.present_mode,
            clipped: VK_TRUE,
            oldSwapchain: old,
            ..VkSwapchainCreateInfoKHR::new()
        };
        let create = self.swap_fns()?.vkCreateSwapchainKHR;
        let mut swapchain = VkSwapchainKHR::NULL;
        // SAFETY: valid device and surface; pointers reference live locals.
        check("vkCreateSwapchainKHR", unsafe { create(self.device, &ci, null(), &mut swapchain) })?;
        self.stats.live_objects += 1;
        Ok(swapchain)
    }

    /// # Safety
    /// `swapchain` was created by this `Gpu` (or is null), has not been
    /// destroyed, and none of its images is in use by a pending command
    /// buffer, a view or a framebuffer.
    pub unsafe fn destroy_swapchain(&mut self, swapchain: VkSwapchainKHR) {
        // A swapchain can only have come from a `Gpu` with these commands.
        if let (false, Ok(fns)) = (swapchain.is_null(), self.swap_fns()) {
            let destroy = fns.vkDestroySwapchainKHR;
            // SAFETY: created from this device; none of its images is in use.
            unsafe { destroy(self.device, swapchain, null()) };
            self.stats.live_objects -= 1;
        }
    }

    /// The swapchain's images (owned by the swapchain). Fails if there are
    /// more than `out.len()`.
    ///
    /// # Safety
    /// `swapchain` is a live swapchain of this `Gpu`.
    pub unsafe fn swapchain_images(&self, swapchain: VkSwapchainKHR, out: &mut [VkImage]) -> Result<usize, GpuError> {
        let get = self.swap_fns()?.vkGetSwapchainImagesKHR;
        let mut count = 0u32;
        // SAFETY: valid device and swapchain; a null array asks for the count.
        check("vkGetSwapchainImagesKHR", unsafe { get(self.device, swapchain, &mut count, null_mut()) })?;
        if count as usize > out.len() {
            return Err(GpuError::TooManySwapchainImages(count));
        }
        // SAFETY: `out` has room for `count` handles.
        check("vkGetSwapchainImagesKHR", unsafe { get(self.device, swapchain, &mut count, out.as_mut_ptr()) })?;
        Ok(count as usize)
    }

    /// Blocks until the device is idle (before destroying in-use objects).
    ///
    /// An error means that work may still be going on, so nothing that it uses
    /// may be destroyed. A lost device is no error here: its work is over.
    pub fn wait_idle(&self) -> Result<(), GpuError> {
        // SAFETY: valid device; `&self` is on the thread that uses its queue.
        match unsafe { (self.d.vkDeviceWaitIdle)(self.device) } {
            VK_SUCCESS | VK_ERROR_DEVICE_LOST => Ok(()),
            result => Err(GpuError::Vk { call: "vkDeviceWaitIdle", result }),
        }
    }

    /// Takes the surface away: the window it belongs to is going away.
    ///
    /// # Safety
    /// No swapchain of the surface is left.
    pub unsafe fn destroy_surface(&mut self) {
        if let (Some(s), false) = (&self.s, self.surface.is_null()) {
            // SAFETY: per the contract above; made from this instance.
            unsafe { (s.vkDestroySurfaceKHR)(self.instance, self.surface, null()) };
        }
        self.surface = VkSurfaceKHR::NULL;
    }

    /// Gives a `Gpu` whose surface was destroyed another one, of the kind it
    /// was created with.
    pub fn create_surface(&mut self, source: SurfaceSource) -> Result<(), GpuError> {
        if !self.surface.is_null() || self.platform != Some(source.extension()) {
            return Err(GpuError::InvalidArgument("another kind of surface, or one too many"));
        }
        let supports = self.surface_fns()?.vkGetPhysicalDeviceSurfaceSupportKHR;
        // SAFETY: the instance is live and was made with this extension.
        self.surface = unsafe { make_surface(self.gipa, self.instance, source)? };
        let mut supported = VK_FALSE;
        // SAFETY: valid physical device, queue family and surface; out-pointer to a local.
        let r = unsafe { supports(self.physical, self.queue_family, self.surface, &mut supported) };
        let usable = check("vkGetPhysicalDeviceSurfaceSupportKHR", r).and(match supported {
            VK_FALSE => Err(GpuError::NoPresentationDevice),
            _ => Ok(()),
        });
        if usable.is_err() {
            // SAFETY: nothing was made from the surface yet.
            unsafe { self.destroy_surface() };
        }
        usable
    }

    /// Gives up on destroying what is left: the GPU may still be using it,
    /// and waiting for it failed. The objects, the device and the instance
    /// stay behind when this `Gpu` is dropped.
    pub fn abandon(&mut self) {
        self.abandoned = true;
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if self.stats.live_objects != 0 || self.stats.live_allocations != 0 {
            // Destroying a device that still has children is undefined
            // behaviour; leaking the device is merely a bug. Loud in debug
            // builds, unless a panic is already on its way.
            if !std::thread::panicking() && !self.abandoned {
                debug_assert!(false, "{} Vulkan objects and {} allocations leaked", self.stats.live_objects, self.stats.live_allocations);
            }
            return;
        }
        // SAFETY: no child object is left (checked above); the handles are
        // this struct's own and are destroyed children first.
        #[cfg(feature = "trace")]
        atlas_vk::trace::order::device_destroyed(self.device);
        unsafe {
            (self.d.vkDestroyDevice)(self.device, null());
            self.destroy_surface();
            (self.i.vkDestroyInstance)(self.instance, null());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_comes_from_an_ordinary_type_that_fits() {
        const LOCAL: u32 = VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT;
        const SEEN: u32 = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
        const CACHED: u32 = VK_MEMORY_PROPERTY_HOST_CACHED_BIT;
        const PROTECTED: u32 = 0x20;
        const AMD_COHERENT: u32 = 0x40;
        let types = |flags: &[u32]| flags.iter().map(|f| VkMemoryType { propertyFlags: *f, heapIndex: 0 }).collect::<Vec<_>>();
        let any = u32::MAX;
        // A phone: everything is device-local; one cached type, one protected.
        let phone = types(&[LOCAL | PROTECTED, LOCAL, LOCAL | SEEN, LOCAL | SEEN | CACHED]);
        assert_eq!(choose_memory_type(&phone, any, 0, LOCAL), Some(1), "protected memory needs a feature");
        assert_eq!(choose_memory_type(&phone, any, SEEN, CACHED), Some(3));
        assert_eq!(choose_memory_type(&phone, 0b0111, SEEN, CACHED), Some(2), "cached is a wish");
        assert_eq!(choose_memory_type(&phone, 0b0011, SEEN, CACHED), None, "visible is not");
        assert_eq!(choose_memory_type(&phone, 0b0001, 0, LOCAL), None);
        // A desktop card with AMD's extra types in front.
        let desktop = types(&[LOCAL | AMD_COHERENT, SEEN | AMD_COHERENT, SEEN, LOCAL, SEEN | CACHED]);
        assert_eq!(choose_memory_type(&desktop, any, 0, LOCAL), Some(3));
        assert_eq!(choose_memory_type(&desktop, any, SEEN, CACHED), Some(4));
        assert_eq!(choose_memory_type(&desktop, any & !(1 << 4), SEEN, CACHED), Some(2));
        assert_eq!(choose_memory_type(&[], any, 0, 0), None);
    }

    #[test]
    fn vulkan_1_1_is_the_baseline() {
        assert!(!at_least_1_1(VK_API_VERSION_1_0));
        assert!(!at_least_1_1(VK_MAKE_API_VERSION(0, 1, 0, 300)));
        assert!(at_least_1_1(VK_API_VERSION_1_1));
        assert!(at_least_1_1(VK_MAKE_API_VERSION(0, 1, 3, 250)));
        assert!(at_least_1_1(VK_MAKE_API_VERSION(0, 2, 0, 0)));
        // The variant bits are not part of the comparison.
        assert!(at_least_1_1(VK_MAKE_API_VERSION(1, 1, 2, 0)));
        assert!(!at_least_1_1(0));
    }

    #[test]
    fn only_known_formats_reach_the_driver() {
        for format in
            [VK_FORMAT_R8G8B8A8_UNORM, VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_A2B10G10R10_UNORM_PACK32, VK_FORMAT_R16G16B16A16_SFLOAT]
        {
            assert!(known_format(format));
        }
        for not_a_format in [VK_FORMAT_UNDEFINED, 185, 1_000_000, u32::MAX] {
            assert!(!known_format(not_a_format));
        }
    }

    #[test]
    fn extension_names_are_compared_inside_the_array() {
        let mut e = VkExtensionProperties::zeroed();
        for (dst, src) in e.extensionName.iter_mut().zip(b"VK_KHR_swapchain\0") {
            *dst = *src as _;
        }
        assert!(ext_is(&e, c"VK_KHR_swapchain"));
        assert!(!ext_is(&e, c"VK_KHR_swapchai"));
        assert!(!ext_is(&e, c"VK_KHR_swapchain2"));
        // A name that fills the array without a terminating NUL matches nothing
        // and reads nothing beyond the array.
        let mut full = VkExtensionProperties::zeroed();
        full.extensionName.iter_mut().for_each(|c| *c = b'x' as _);
        assert!(!ext_is(&full, c"x"));
    }
}
