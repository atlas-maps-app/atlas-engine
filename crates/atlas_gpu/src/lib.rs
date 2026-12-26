//! The only crate that creates or destroys Vulkan objects.
//!
//! Every object and every byte of device memory is counted, so "the engine
//! holds exactly N bytes of GPU memory" and "nothing leaked" are facts the
//! tests can assert. Per-frame command recording is not wrapped: callers use
//! the raw command table [`Gpu::fns`] directly (no overhead, no hidden work).
//! One thing is, [`Gpu::record_squares`]: what may be copied into an image that
//! is in use, and what has to wait for that, belongs to how the image was made.
//!
//! # Safety boundary
//!
//! A function here is safe only if no argument a safe caller can construct
//! makes Vulkan misbehave: such functions take plain numbers and check them
//! (formats, usages and sizes are validated against the device before they
//! reach the driver). Every function that takes a raw Vulkan handle, or data
//! the driver trusts blindly (SPIR-V), is `unsafe` and states what the caller
//! must guarantee. Vulkan does not check handles:
//! a stale, foreign or doubly destroyed one is undefined behaviour.
#![cfg_attr(not(test), no_std)]

extern crate alloc;
// Tests only.
#[cfg(feature = "trace")]
extern crate std;

use alloc::ffi::CString;
use alloc::{vec, vec::Vec};
use atlas_sys::Instant;
use atlas_vk::*;
use core::ffi::{CStr, c_char, c_void};
use core::fmt;
use core::ptr::{null, null_mut};
use core::time::Duration;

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
    /// The device cannot render to this `VkFormat`, or cannot read it as it was asked to.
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
    /// The render target, or something else that has its size and that the frame
    /// needs, could not be made after a resize.
    NoTarget,
    /// The images with four samples for a pixel and with depth, for a frame in which something
    /// stands, could not be made. One in which nothing stands needs none of them.
    NoDepth,
    /// What draws the world smaller than the picture and enlarges it could not be made: there is no memory for that, or
    /// this device cannot read the format between pixels. A world as large as the picture needs none of it.
    NoSmallerWorld,
    /// The Vulkan implementation is older than 1.1 (the value is the version
    /// found, as `VK_MAKE_API_VERSION`).
    VulkanTooOld(u32),
    /// A render target, or another image, larger than the device supports, in either direction.
    TargetTooLarge { max: u32 },
    /// An argument that Vulkan would not accept was refused before the call.
    InvalidArgument(&'static str),
    /// The frame was built for another target size or output than the engine's,
    /// or with another land, another relief or other names.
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
            Self::UnsupportedFormat(fmt) => write!(f, "device cannot use VkFormat {fmt} for this"),
            Self::Timeout => write!(f, "GPU did not finish the frame in time"),
            Self::MissingExtension(name) => write!(f, "presentation needs the Vulkan extension {name}"),
            Self::NoPresentationDevice => write!(f, "no Vulkan device can present to the surface"),
            Self::UnsupportedSurface => write!(f, "the surface offers no supported format"),
            Self::TooManySwapchainImages(n) => write!(f, "swapchain has {n} images, more than supported"),
            Self::NoTarget => write!(f, "the render target could not be recreated"),
            Self::NoDepth => write!(f, "there is no room for images with depth, which what stands is drawn to"),
            Self::NoSmallerWorld => write!(f, "the world cannot be drawn smaller and enlarged"),
            Self::VulkanTooOld(v) => write!(f, "Vulkan 1.1 is required, found {}.{}", VK_API_VERSION_MAJOR(*v), VK_API_VERSION_MINOR(*v)),
            Self::TargetTooLarge { max } => write!(f, "image too large: this device supports at most {max} pixels per side"),
            Self::InvalidArgument(what) => write!(f, "invalid argument: {what}"),
            Self::FrameMismatch => {
                write!(f, "the frame was built for another target size or output, or with another land, another relief or other names")
            }
            Self::Failed => write!(f, "the engine stopped after an earlier Vulkan error"),
        }
    }
}

impl core::error::Error for GpuError {}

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
    /// Who made the device, by the number that PCI has for them, and the version of its driver, which
    /// each of them writes in its own way.
    pub vendor: u32,
    pub driver_version: u32,
    pub device_type: u32,
    pub max_image_dimension_2d: u32,
    /// Largest width or height of a render target: the smallest of the
    /// image, framebuffer and viewport limits.
    pub max_target_dimension: u32,
    /// `maxPushConstantsSize` (at least 128).
    pub max_push_constants: u32,
    /// Largest buffer a shader can read, in bytes (at least 128 MiB).
    pub max_storage_buffer: u32,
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

/// A 2D image with its view and dedicated memory.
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
    /// And [`SurfaceSource::most_across`], and whether its display may be asked ([`SurfaceSource::not_asked`]).
    Android(*mut ANativeWindow, u32, bool),
}

impl SurfaceSource {
    /// The instance extension that makes surfaces of this kind.
    const fn extension(self) -> &'static CStr {
        match self.0 {
            Native::Headless => c"VK_EXT_headless_surface",
            Native::Metal(_) => c"VK_EXT_metal_surface",
            Native::Android(..) => c"VK_KHR_android_surface",
        }
    }

    /// Whether such a surface says how far the display is turned, and leaves it to whoever draws
    /// a picture to turn it. (If nobody does, the system does it for every picture.)
    pub const fn turns(self) -> bool {
        matches!(self.0, Native::Android(..))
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
        Self(Native::Android(window as *mut ANativeWindow, u32::MAX, true))
    }

    /// The same window of a phone with pictures that have no more than so many pixels across, along their shorter
    /// side ([`size_at_most`]). The system makes them as large as the window. For all else this changes nothing.
    pub const fn at_most(self, across: u32) -> Self {
        match self.0 {
            Native::Android(window, _, asked) => Self(Native::Android(window, across, asked)),
            other => Self(other),
        }
    }

    /// The same window of a phone whose display nobody asks when it has shown a picture. This is for Android 10. That would
    /// tell, too. But from then on it calls a window through a null pointer when a swapchain goes that another one has
    /// replaced ([its
    /// source](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/android10-release/vulkan/libvulkan/swapchain.cpp),
    /// `DestroySwapchainKHR`), and that is the end of the program. Android 11 looks first whether there is one.
    pub const fn not_asked(self) -> Self {
        match self.0 {
            Native::Android(window, across, _) => Self(Native::Android(window, across, false)),
            other => Self(other),
        }
    }

    /// Whether it has a display that may be asked when it has shown a picture.
    const fn may_be_asked(self) -> bool {
        matches!(self.0, Native::Android(.., true))
    }

    /// How many pixels across its pictures have at the most. `u32::MAX`: as many as the window.
    pub const fn most_across(self) -> u32 {
        match self.0 {
            Native::Android(_, across, _) => across,
            _ => u32::MAX,
        }
    }

    /// A window of the Android that `atlas_vk::trace::android` plays (tests only), which knows it
    /// by this address.
    #[cfg(feature = "trace")]
    pub fn played(address: usize) -> Self {
        // To a real one the address would be a pointer.
        assert!(atlas_vk::trace::android::library().is_some(), "nobody plays Android");
        Self(Native::Android(address as *mut ANativeWindow, u32::MAX, true))
    }
}

/// The size of a picture for a window of this size, if its shorter side may have so many pixels at the most: the
/// longer one gets less in the same proportion, to the nearest pixel.
pub fn size_at_most((width, height): (u32, u32), across: u32) -> (u32, u32) {
    let shorter = if width < height { width } else { height };
    if shorter <= across {
        return (width, height);
    }
    let less = |side: u32| ((side as u64 * across as u64 + shorter as u64 / 2) / shorter as u64) as u32;
    (less(width), less(height))
}

/// How a colour pass leaves its image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassEnd {
    /// Ready to be copied from (`TRANSFER_SRC_OPTIMAL`).
    CopySource,
    /// Ready to be presented (`PRESENT_SRC_KHR`). Needs a surface.
    Present,
    /// As it was drawn (`COLOR_ATTACHMENT_OPTIMAL`), for whoever goes on with it ([`Picture`]).
    Drawn,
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

// (Below the macro, so that it can use it.)
mod cube;
mod depth;
mod ground;
mod layer;
mod picture;
mod sheets;
mod table;
pub use cube::{Cube, MAX_CUBE_SETS, Square};
pub use depth::DepthImages;
pub use layer::{Bindings, LineImage, MaskImages, NOTHING};
pub use picture::Picture;
pub use sheets::{CellKind, Sheets};
pub use table::{PAGES, Tables};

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

/// The memory type for the first of `wishes` that can be had, else for none.
fn choose_by_wishes(types: &[VkMemoryType], type_bits: u32, required: u32, wishes: &[u32]) -> Option<u32> {
    let granted = |wish: &u32| choose_memory_type(types, type_bits, required | wish, 0);
    wishes.iter().find_map(granted).or_else(|| choose_memory_type(types, type_bits, required, 0))
}

/// How a frame's drawing to its target in part `subpass` of a pass is ordered
/// after the use of the target before, and before the copy out of it.
const fn target_dependencies(subpass: u32, deep: bool) -> [VkSubpassDependency; 2] {
    // Every frame draws to the same images of samples: the one before must be done with them. (All
    // that it writes there counts, also that they are given up at the end of its pass.)
    const SAMPLES: [u32; 3] = [
        VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT | VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT,
        VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT | VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT,
        VK_ACCESS_COLOR_ATTACHMENT_READ_BIT | VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_READ_BIT | VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT,
    ];
    let [stages, written, used] = if deep { SAMPLES } else { [0; 3] };
    [
        // The previous frame's copy must finish before this frame clears. (What
        // is drawn over a picture reads that, too, but only what the pass itself
        // has cleared and drawn before, which it keeps in order.)
        VkSubpassDependency {
            srcSubpass: VK_SUBPASS_EXTERNAL,
            dstSubpass: subpass,
            srcStageMask: VK_PIPELINE_STAGE_TRANSFER_BIT | VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT | stages,
            dstStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT | stages,
            srcAccessMask: VK_ACCESS_TRANSFER_READ_BIT | written,
            dstAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT | used,
            dependencyFlags: 0,
        },
        // Rendering must finish before the copy reads the image.
        VkSubpassDependency {
            srcSubpass: subpass,
            dstSubpass: VK_SUBPASS_EXTERNAL,
            srcStageMask: VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
            dstStageMask: VK_PIPELINE_STAGE_TRANSFER_BIT,
            srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
            dstAccessMask: VK_ACCESS_TRANSFER_READ_BIT,
            dependencyFlags: 0,
        },
    ]
}

/// A flat image without smaller copies, one sample per pixel, of colour; the rest is up to whoever
/// makes it.
const COLOR_IMAGE: ImageKind = ImageKind {
    format: VK_FORMAT_UNDEFINED,
    usage: 0,
    samples: VK_SAMPLE_COUNT_1_BIT,
    aspect: VK_IMAGE_ASPECT_COLOR_BIT,
    mips: 1,
    cube: false,
    places: 0,
};

/// What an image is made for.
struct ImageKind {
    format: u32,
    usage: u32,
    samples: u32,
    aspect: u32,
    /// The image and its smaller copies.
    mips: u32,
    /// Six layers, the faces of a cube.
    cube: bool,
    /// So many layers, each by itself. 0: it is one image.
    places: u32,
}

impl ImageKind {
    const fn layers(&self) -> u32 {
        if self.cube {
            6
        } else if self.places > 0 {
            self.places
        } else {
            1
        }
    }
    const fn view(&self) -> u32 {
        if self.cube {
            VK_IMAGE_VIEW_TYPE_CUBE
        } else if self.places > 0 {
            VK_IMAGE_VIEW_TYPE_2D_ARRAY
        } else {
            VK_IMAGE_VIEW_TYPE_2D
        }
    }
    const fn flags(&self) -> VkFlags {
        if self.cube { VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT } else { 0 }
    }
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

/// A pipeline that draws without vertex buffers or depth: the shape of every
/// screen-covering pass, and of what is drawn over one
/// ([`Gpu::create_over_pipeline`]).
pub struct ScreenPipelineDesc<'a> {
    /// What it is, for whoever [hears of it](Gpu::tell_of_programs).
    pub what: &'a dyn fmt::Display,
    /// The programs of the two stages, in SPIR-V.
    pub vert: &'a [u32],
    pub frag: &'a [u32],
    pub layout: VkPipelineLayout,
    pub render_pass: VkRenderPass,
    /// The part of the pass it draws in: 0, or the last one in a pass with a mask.
    pub subpass: u32,
    /// Whether that part has depth ([`Gpu::create_deep_render_pass`]).
    pub deep: bool,
}

/// Whether anybody can hear of programs. Whoever has a phone at hand can only send its log, and whoever sits at a
/// desk can look for themselves: a program for desks has nothing of this. (Test builds have.)
pub const TELLS: bool = cfg!(any(target_os = "android", feature = "trace"));

/// Hears of every program that the driver makes for the GPU: what it is, and nothing else yet, and once it
/// is there how long that took. A driver may take a second for one, or never come back.
pub type HearsOfPrograms = fn(what: &dyn fmt::Display, took: Option<Duration>);

/// What a pipeline does with the pixels its triangles cover.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Paints {
    /// Its fragment shader writes their colour.
    Color,
    /// Nothing is shaded. For each sample it is counted how often a triangle
    /// covers it: up for one side, down for the other.
    Counts,
    /// Its fragment shader writes the samples whose count is more than nothing. If
    /// other areas are to be counted after that, all counts begin `again`.
    Counted { again: bool },
    /// Its fragment shader writes two numbers, or four. Of all that is written to a pixel the
    /// most remains, of each of them.
    Most(LineImage),
    /// Its fragment shader writes their colour, and of that the most remains.
    Brightest,
    /// Its fragment shader writes a colour that hides what is there to a part, which is its
    /// fourth number. The colour is multiplied with that part already.
    Over,
    /// Its fragment shader writes four numbers to each image of a table.
    Pages,
    /// Its fragment shader writes their colour where nothing is closer, and what is farther away
    /// is hidden from then on. Triangles that go with the clock are not seen.
    Stands,
    /// The same for the ground, of which not a colour is written but which way it goes.
    Ground,
    /// Nothing is shaded or hidden. It is counted how many triangles are farther away than what is there: up for
    /// one side, down for the other.
    CountsBehind,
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
    /// `VK_GOOGLE_display_timing` commands; `None` but on a phone whose display tells.
    tells: Option<DisplayTimingFns>,
    /// Timestamp query commands; `None` until something is timed.
    t: Option<TimingFns>,
    /// What layers of the map need; `None` until there is one.
    l: Option<LayerFns>,
    /// What images need that are read with a sampler; `None` until there is one.
    r: Option<SamplerFns>,
    mem_props: VkPhysicalDeviceMemoryProperties,
    stats: GpuMemStats,
    /// Who hears of programs, if somebody does. And of how many, and how long they took together.
    hears: Option<HearsOfPrograms>,
    heard: (u32, Duration),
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
        Native::Android(window, ..) => {
            let f = traced!(unsafe { AndroidSurfaceFns::load(|n| gipa(instance, n)) }.map_err(GpuError::MissingCommand)?);
            let ci = VkAndroidSurfaceCreateInfoKHR { window, ..VkAndroidSurfaceCreateInfoKHR::new() };
            // SAFETY: whoever made the `SurfaceSource` vouched that `window` is a live ANativeWindow.
            ("vkCreateAndroidSurfaceKHR", unsafe { (f.vkCreateAndroidSurfaceKHR)(instance, &ci, null(), &mut surface) })
        }
    };
    check(call, r)?;
    Ok(surface)
}

/// Whether the extension `name` is among the `offered` ones.
fn has(offered: &[VkExtensionProperties], name: &CStr) -> bool {
    offered.iter().any(|e| ext_is(e, name))
}

/// The instance extensions to enable, and the instance's flags. `platform` is
/// the extension that makes the kind of surface wanted; `None`: no
/// presentation, and nothing of it is asked for.
fn instance_extensions(offered: &[VkExtensionProperties], platform: Option<&'static CStr>) -> Result<(Vec<&'static CStr>, u32), GpuError> {
    let mut enable = Vec::new();
    let mut flags = 0;
    // Non-conformant "portability" drivers (MoltenVK) are hidden by the
    // loader unless asked for. Conformant ones (KosmicKrisp) need nothing.
    if has(offered, c"VK_KHR_portability_enumeration") {
        enable.push(c"VK_KHR_portability_enumeration");
        flags |= VK_INSTANCE_CREATE_ENUMERATE_PORTABILITY_BIT_KHR;
    }
    if let Some(platform) = platform {
        for required in [c"VK_KHR_surface", platform] {
            if !has(offered, required) {
                return Err(GpuError::MissingExtension(required.to_str().unwrap_or("?")));
            }
            enable.push(required);
        }
        // Lets the surface list HDR colour spaces. Optional.
        if has(offered, c"VK_EXT_swapchain_colorspace") {
            enable.push(c"VK_EXT_swapchain_colorspace");
        }
    }
    Ok((enable, flags))
}

/// The device extensions to enable; `None` if the device lacks one that is
/// needed.
fn device_extensions(offered: &[VkExtensionProperties], presenting: bool) -> Option<Vec<&'static CStr>> {
    let mut enable = Vec::new();
    // The specification requires enabling this one when a device offers it.
    if has(offered, c"VK_KHR_portability_subset") {
        enable.push(c"VK_KHR_portability_subset");
    }
    if presenting {
        if !has(offered, c"VK_KHR_swapchain") {
            return None;
        }
        enable.push(c"VK_KHR_swapchain");
    }
    Some(enable)
}

/// The names as Vulkan wants them. The pointers stay valid: the names are static.
fn pointers(names: &[&'static CStr]) -> Vec<*const c_char> {
    names.iter().map(|n| n.as_ptr()).collect()
}

/// `null` for an empty list: a `Vec` has no memory then.
fn list_or_null<T>(items: &[T]) -> *const T {
    if items.is_empty() { null() } else { items.as_ptr() }
}

/// What a physical device says about itself when it is asked.
trait Reports {
    fn properties(&self) -> VkPhysicalDeviceProperties;
    fn queue_families(&self) -> Vec<VkQueueFamilyProperties>;
    /// Whether a queue of this family can present to the surface.
    fn presents(&self, family: u32) -> bool;
    fn extensions(&self) -> Result<Vec<VkExtensionProperties>, VkResult>;
}

/// The device to use, and how.
struct Chosen {
    /// Its place in the list.
    index: usize,
    /// The queue family that draws, and presents.
    family: u32,
    timestamp_bits: u32,
    props: VkPhysicalDeviceProperties,
    /// The extensions to enable.
    extensions: Vec<&'static CStr>,
    /// It has [`DISPLAY_TIMING`]. (Nobody asks on a desk.)
    display_tells: bool,
}

/// With this a display tells when it has shown a picture. Only the pictures on a phone ask for it.
const DISPLAY_TIMING: &CStr = c"VK_GOOGLE_display_timing";

/// Picks the best device that can do what is needed: Vulkan 1.1, one queue
/// that draws (and presents, if there is a surface), the extensions. A real GPU
/// comes before software, the first before others like it. A device is asked no
/// more than it takes to rule it out.
fn choose_device(devices: &[impl Reports], presenting: bool) -> Result<Chosen, GpuError> {
    let mut best: Option<(u32, Chosen)> = None;
    let mut saw_graphics_device = false;
    let mut missing_swapchain = false;
    // The answer of a device that failed to list its extensions.
    let mut broken = None;
    // The newest version among devices that are too old, if any.
    let mut too_old: Option<u32> = None;
    for (index, device) in devices.iter().enumerate() {
        let props = device.properties();
        if !at_least_1_1(props.apiVersion) {
            // A 1.0 driver behind a 1.1 loader: it cannot take SPIR-V 1.3.
            too_old = Some(too_old.map_or(props.apiVersion, |v| v.max(props.apiVersion)));
            continue;
        }
        let families = device.queue_families();
        let mut family = None;
        for (idx, f) in families.iter().enumerate() {
            if f.queueCount == 0 || f.queueFlags & VK_QUEUE_GRAPHICS_BIT == 0 {
                continue;
            }
            saw_graphics_device = true;
            // One queue both renders and presents: no cross-queue hand-over.
            if presenting && !device.presents(idx as u32) {
                continue;
            }
            family = Some((idx as u32, f.timestampValidBits.min(64)));
            break;
        }
        let Some((family, timestamp_bits)) = family else { continue };
        // A device that cannot even say what it supports is not used; the
        // others are unharmed.
        let offered = match device.extensions() {
            Ok(offered) => offered,
            Err(result) => {
                broken = Some(result);
                continue;
            }
        };
        let Some(extensions) = device_extensions(&offered, presenting) else {
            missing_swapchain = true;
            continue;
        };
        let score = match props.deviceType {
            VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU => 4,
            VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU => 3,
            VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU => 2,
            VK_PHYSICAL_DEVICE_TYPE_CPU => 1,
            _ => 0,
        };
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            let display_tells = TELLS && has(&offered, DISPLAY_TIMING);
            best = Some((score, Chosen { index, family, timestamp_bits, props, extensions, display_tells }));
        }
    }
    if let Some((_, chosen)) = best {
        return Ok(chosen);
    }
    Err(if let Some(result) = broken {
        GpuError::Vk { call: "vkEnumerateDeviceExtensionProperties", result }
    } else if missing_swapchain {
        GpuError::MissingExtension("VK_KHR_swapchain")
    } else if let (Some(version), false) = (too_old, saw_graphics_device) {
        GpuError::VulkanTooOld(version)
    } else if presenting && saw_graphics_device {
        GpuError::NoPresentationDevice
    } else {
        GpuError::NoSuitableDevice
    })
}

/// A device of a live instance, asked through the driver.
struct Physical<'a> {
    i: &'a InstanceFns,
    /// The surface to present to, if there is one.
    s: Option<(&'a SurfaceFns, VkSurfaceKHR)>,
    device: VkPhysicalDevice,
}

// SAFETY (all blocks): the device and the surface are live, both of the
// instance the commands were loaded for (`Gpu::new` makes no other `Physical`);
// pointers are to locals with as much room as stated.
impl Reports for Physical<'_> {
    fn properties(&self) -> VkPhysicalDeviceProperties {
        let mut props = VkPhysicalDeviceProperties::zeroed();
        unsafe { (self.i.vkGetPhysicalDeviceProperties)(self.device, &mut props) };
        props
    }

    fn queue_families(&self) -> Vec<VkQueueFamilyProperties> {
        let mut families = vec![VkQueueFamilyProperties::zeroed(); 16];
        let mut count = families.len() as u32;
        unsafe { (self.i.vkGetPhysicalDeviceQueueFamilyProperties)(self.device, &mut count, families.as_mut_ptr()) };
        families.truncate(count as usize);
        families
    }

    fn presents(&self, family: u32) -> bool {
        let Some((s, surface)) = self.s else { return false };
        let mut supported: VkBool32 = VK_FALSE;
        let r = unsafe { (s.vkGetPhysicalDeviceSurfaceSupportKHR)(self.device, family, surface, &mut supported) };
        r == VK_SUCCESS && supported != VK_FALSE
    }

    fn extensions(&self) -> Result<Vec<VkExtensionProperties>, VkResult> {
        let ask = self.i.vkEnumerateDeviceExtensionProperties;
        let mut count = 0u32;
        let r = unsafe { ask(self.device, null(), &mut count, null_mut()) };
        if r != VK_SUCCESS {
            return Err(r);
        }
        let mut offered = vec![VkExtensionProperties::zeroed(); count as usize];
        let r = unsafe { ask(self.device, null(), &mut count, offered.as_mut_ptr()) };
        if r != VK_SUCCESS && r != VK_INCOMPLETE {
            return Err(r);
        }
        offered.truncate(count as usize);
        Ok(offered)
    }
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
        #[cfg(feature = "trace")]
        let library_path = library_path.or(atlas_vk::trace::android::library());
        let lib = match library_path {
            Some(p) => {
                let c = CString::new(p).map_err(|_| GpuError::BadLibraryPath)?;
                Library::open(&c)
            }
            None => {
                let bundled = atlas_sys::program_file().is_some_and(|program| in_bundle(program.as_bytes()));
                Library::open_first(default_library_candidates(bundled))
            }
        };
        let lib = lib.map_err(|e| match e {
            OpenError::NotLoaded => GpuError::NoVulkanLibrary,
            OpenError::NotVulkan => GpuError::NotVulkan,
            OpenError::Refused(r) => GpuError::DriverRefused(r),
        })?;
        let gipa = lib.get_instance_proc_addr;
        #[cfg(feature = "trace")]
        let gipa = atlas_vk::trace::android::entry(gipa);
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
        let (names, flags) = instance_extensions(&exts, surface.map(SurfaceSource::extension))?;
        let names = pointers(&names);

        let app = VkApplicationInfo {
            pApplicationName: c"atlas".as_ptr(),
            pEngineName: c"atlas".as_ptr(),
            apiVersion: VK_API_VERSION_1_1,
            ..VkApplicationInfo::new()
        };
        let ci = VkInstanceCreateInfo {
            flags,
            pApplicationInfo: &app,
            enabledExtensionCount: names.len() as u32,
            ppEnabledExtensionNames: list_or_null(&names),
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
        #[cfg(feature = "trace")]
        // SAFETY: the driver's own commands, just loaded.
        let i = unsafe { atlas_vk::trace::answers::instance(atlas_vk::trace::costs::instance(i)) };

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
        let presenting = s.as_ref().map(|fns| (fns, surface_handle));
        let devices = devices[..n as usize].iter().map(|&device| Physical { i: &i, s: presenting, device }).collect::<Vec<_>>();
        let Chosen { index, family: queue_family, timestamp_bits, props, mut extensions, display_tells } =
            choose_device(&devices, presenting.is_some())?;
        let physical = devices[index].device;
        let display_tells = display_tells && surface.is_some_and(SurfaceSource::may_be_asked);
        if display_tells {
            extensions.push(DISPLAY_TIMING);
        }

        // --- device ---
        let names = pointers(&extensions);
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
            enabledExtensionCount: names.len() as u32,
            ppEnabledExtensionNames: list_or_null(&names),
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
        let d = unsafe {
            use atlas_vk::trace::{answers, costs, order};
            order::device(answers::device(costs::device(d)))
        };
        let w = match surface {
            Some(_) => {
                let w = traced!(unsafe { SwapchainFns::load(|n| (i.vkGetDeviceProcAddr)(device, n)) }.map_err(GpuError::MissingCommand)?);
                #[cfg(feature = "trace")]
                // SAFETY: the driver's own commands, just loaded.
                let w = unsafe { atlas_vk::trace::answers::swapchain(atlas_vk::trace::order::swapchain(w)) };
                Some(w)
            }
            None => None,
        };
        // (Without its command nobody asks the display, and all goes on.)
        let tells = match display_tells {
            true => match unsafe { DisplayTimingFns::load(|n| (i.vkGetDeviceProcAddr)(device, n)) } {
                Ok(fns) => Some(traced!(fns)),
                Err(_) => None,
            },
            false => None,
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
            vendor: props.vendorID,
            driver_version: props.driverVersion,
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
            max_storage_buffer: props.limits.maxStorageBufferRange,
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
            tells,
            t: None,
            l: None,
            r: None,
            mem_props,
            stats: GpuMemStats::default(),
            hears: None,
            heard: (0, Duration::ZERO),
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
    /// `VK_GOOGLE_display_timing` commands, if there is a display that tells when it has shown a picture: on a phone, and
    /// not on all of them. With them presents may say the number of their picture.
    #[inline]
    pub fn display_timing_fns(&self) -> Option<&DisplayTimingFns> {
        if TELLS { self.tells.as_ref() } else { None }
    }

    /// Whether `format` can be a colour attachment (optimal tiling), and be drawn over with
    /// something that lets what is there shine through. `false` for a number that is not a format
    /// this crate knows. (Vulkan promises both for all formats of this engine but one, whose ten
    /// bits of blue come first.)
    pub fn can_render_to(&self, format: u32) -> bool {
        if !known_format(format) {
            return false;
        }
        let mut props = VkFormatProperties::zeroed();
        // SAFETY: valid physical device, a valid format and an out-pointer.
        unsafe { (self.i.vkGetPhysicalDeviceFormatProperties)(self.physical, format, &mut props) };
        const BOTH: u32 = VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT | VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BLEND_BIT;
        props.optimalTilingFeatures & BOTH == BOTH
    }

    /// Fails unless a `width` x `height` render target fits the device.
    pub fn check_target_size(&self, width: u32, height: u32) -> Result<(), GpuError> {
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidArgument("a render target must not be empty"));
        }
        let max = self.info.max_target_dimension;
        if width > max || height > max { Err(GpuError::TargetTooLarge { max }) } else { Ok(()) }
    }

    /// Memory with all of `required` and the first of `wishes` that can be had.
    fn allocate(&mut self, req: &VkMemoryRequirements, required: u32, wishes: &[u32]) -> Result<VkDeviceMemory, GpuError> {
        let types = &self.mem_props.memoryTypes[..self.mem_props.memoryTypeCount.min(VK_MAX_MEMORY_TYPES) as usize];
        let memory_type = choose_by_wishes(types, req.memoryTypeBits, required, wishes).ok_or(GpuError::NoMemoryType)?;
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
        self.check_combination(width, height, &ImageKind { format, usage, ..COLOR_IMAGE })
    }

    /// What the device supports for exactly this combination, whose values
    /// are all known to be Vulkan's.
    fn check_combination(&self, width: u32, height: u32, kind: &ImageKind) -> Result<(), GpuError> {
        let &ImageKind { format, usage, samples, .. } = kind;
        let mut limits = VkImageFormatProperties::zeroed();
        // SAFETY: valid physical device; format and usage are values Vulkan
        // defines, per the contract above; out-pointer to a local.
        let supported = unsafe {
            (self.i.vkGetPhysicalDeviceImageFormatProperties)(
                self.physical,
                format,
                VK_IMAGE_TYPE_2D,
                VK_IMAGE_TILING_OPTIMAL,
                usage,
                kind.flags(),
                &mut limits,
            )
        };
        match supported {
            VK_SUCCESS => {}
            VK_ERROR_FORMAT_NOT_SUPPORTED => return Err(GpuError::UnsupportedFormat(format)),
            result => return Err(GpuError::Vk { call: "vkGetPhysicalDeviceImageFormatProperties", result }),
        }
        if limits.sampleCounts & samples == 0 {
            return Err(GpuError::UnsupportedFormat(format));
        }
        if width > limits.maxExtent.width || height > limits.maxExtent.height {
            return Err(GpuError::TargetTooLarge { max: limits.maxExtent.width.min(limits.maxExtent.height) });
        }
        if kind.mips > limits.maxMipLevels || kind.layers() > limits.maxArrayLayers {
            return Err(GpuError::UnsupportedFormat(format));
        }
        Ok(())
    }

    /// Creates a single-mip 2D colour image, its memory and a view. Format,
    /// usage and size are checked against the device first
    /// ([`check_image`](Self::check_image)).
    pub fn create_image(&mut self, width: u32, height: u32, format: u32, usage: u32) -> Result<Image, GpuError> {
        self.check_image(width, height, format, usage)?;
        self.make_image(width, height, &ImageKind { format, usage, ..COLOR_IMAGE }, &[VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT])
    }

    /// An image whose size and kind [`check_combination`](Self::check_combination)
    /// has accepted, with a view of all of it.
    fn make_image(&mut self, width: u32, height: u32, kind: &ImageKind, memory: &[u32]) -> Result<Image, GpuError> {
        let &ImageKind { format, usage, samples, aspect, mips, .. } = kind;
        let ci = VkImageCreateInfo {
            flags: kind.flags(),
            imageType: VK_IMAGE_TYPE_2D,
            format,
            extent: VkExtent3D { width, height, depth: 1 },
            mipLevels: mips,
            arrayLayers: kind.layers(),
            samples,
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
            out.memory = self.allocate(&req, 0, memory)?;
            out.bytes = req.size;
            check("vkBindImageMemory", unsafe { (self.d.vkBindImageMemory)(self.device, out.image, out.memory, 0) })?;
            let vi = VkImageViewCreateInfo {
                image: out.image,
                viewType: kind.view(),
                format,
                subresourceRange: VkImageSubresourceRange {
                    aspectMask: aspect,
                    baseMipLevel: 0,
                    levelCount: mips,
                    baseArrayLayer: 0,
                    layerCount: kind.layers(),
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
        self.make_buffer(size, usage, VK_MEMORY_PROPERTY_HOST_CACHED_BIT)
    }

    /// A mapped buffer of a size other than 0, for a usage Vulkan knows, in
    /// host-visible memory that has the property `wish` if there is such.
    fn make_buffer(&mut self, size: u64, usage: u32, wish: u32) -> Result<HostBuffer, GpuError> {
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
            out.memory = self.allocate(&req, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT, &[wish])?;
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
    /// `buf` came from [`create_host_buffer`](Self::create_host_buffer) or
    /// [`create_word_buffer`](Self::create_word_buffer) of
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
        self.make_color_pass(format, end, false)
    }

    fn make_color_pass(&mut self, format: u32, end: PassEnd, deep: bool) -> Result<VkRenderPass, GpuError> {
        let target = self.target_attachment(format, end, deep)?;
        let [color, depth] = depth::attachments(format);
        let attachments = [target, color, depth];
        let drawn = depth::Drawn::new(deep.then_some(1));
        let subpass = drawn.part();
        let deps = target_dependencies(0, deep);
        let ci = VkRenderPassCreateInfo {
            attachmentCount: if deep { 3 } else { 1 },
            pAttachments: attachments.as_ptr(),
            subpassCount: 1,
            pSubpasses: &subpass,
            dependencyCount: deps.len() as u32,
            pDependencies: deps.as_ptr(),
            ..VkRenderPassCreateInfo::new()
        };
        // SAFETY: all pointers reference live locals.
        unsafe { self.make_render_pass(&ci) }
    }

    /// # Safety
    /// `ci` describes a pass this device can do, and points to what it says.
    unsafe fn make_render_pass(&mut self, ci: &VkRenderPassCreateInfo) -> Result<VkRenderPass, GpuError> {
        let mut pass = VkRenderPass::NULL;
        // SAFETY: valid device and out-pointer; per the contract above.
        check("vkCreateRenderPass", unsafe { (self.d.vkCreateRenderPass)(self.device, ci, null(), &mut pass) })?;
        self.stats.live_objects += 1;
        Ok(pass)
    }

    /// The target of a pass: cleared, drawn to, and left as `end` says. (In a `deep` pass it is
    /// written once, with the mean of samples, and what was there before does not matter.)
    fn target_attachment(&self, format: u32, end: PassEnd, deep: bool) -> Result<VkAttachmentDescription, GpuError> {
        if !self.can_render_to(format) {
            return Err(GpuError::UnsupportedFormat(format));
        }
        let final_layout = match end {
            PassEnd::CopySource => VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
            // The layout exists only with the swapchain extension enabled.
            PassEnd::Present if self.w.is_some() => VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
            PassEnd::Present => return Err(GpuError::InvalidArgument("a presenting pass needs a surface")),
            PassEnd::Drawn => VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
        };
        Ok(VkAttachmentDescription {
            flags: 0,
            format,
            samples: VK_SAMPLE_COUNT_1_BIT,
            loadOp: if deep { VK_ATTACHMENT_LOAD_OP_DONT_CARE } else { VK_ATTACHMENT_LOAD_OP_CLEAR },
            storeOp: VK_ATTACHMENT_STORE_OP_STORE,
            stencilLoadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            finalLayout: final_layout,
        })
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
    /// `pass` and `view` are live objects of this `Gpu` and outlive the
    /// framebuffer. `view` shows an image with colour attachment usage, in the
    /// pass's format and at least `width` x `height` large, a size that
    /// [`check_target_size`](Self::check_target_size) accepts.
    pub unsafe fn create_framebuffer(
        &mut self,
        pass: VkRenderPass,
        view: VkImageView,
        width: u32,
        height: u32,
    ) -> Result<VkFramebuffer, GpuError> {
        // SAFETY: per the contract above.
        unsafe { self.make_framebuffer(pass, &[view], width, height) }
    }

    /// # Safety
    /// As for [`create_framebuffer`](Self::create_framebuffer), with a view for
    /// every attachment of the pass.
    unsafe fn make_framebuffer(
        &mut self,
        pass: VkRenderPass,
        views: &[VkImageView],
        width: u32,
        height: u32,
    ) -> Result<VkFramebuffer, GpuError> {
        let ci = VkFramebufferCreateInfo {
            renderPass: pass,
            attachmentCount: views.len() as u32,
            pAttachments: views.as_ptr(),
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
    unsafe fn create_shader_module(&mut self, spirv: &[u32]) -> Result<VkShaderModule, GpuError> {
        let ci =
            VkShaderModuleCreateInfo { codeSize: core::mem::size_of_val(spirv), pCode: spirv.as_ptr(), ..VkShaderModuleCreateInfo::new() };
        let mut module = VkShaderModule::NULL;
        // SAFETY: `spirv` is a u32-aligned slice that outlives the call.
        check("vkCreateShaderModule", unsafe { (self.d.vkCreateShaderModule)(self.device, &ci, null(), &mut module) })?;
        self.stats.live_objects += 1;
        Ok(module)
    }

    /// # Safety
    /// `module` was created by this `Gpu` and has not been destroyed.
    unsafe fn destroy_shader_module(&mut self, module: VkShaderModule) {
        // SAFETY: created from this device. Pipelines made with it do not need
        // it any more.
        unsafe { (self.d.vkDestroyShaderModule)(self.device, module, null()) };
        self.stats.live_objects -= 1;
    }

    /// A layout with no descriptor sets and one push-constant range of
    /// `bytes` bytes for the vertex and/or fragment stage.
    pub fn create_push_layout(&mut self, stages: u32, bytes: u32) -> Result<VkPipelineLayout, GpuError> {
        // SAFETY: no handles.
        unsafe { self.make_layout(stages, bytes, &[]) }
    }

    fn check_push_range(&self, stages: u32, bytes: u32) -> Result<(), GpuError> {
        if stages == 0 || stages & !(VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT) != 0 {
            return Err(GpuError::InvalidArgument("push-constant stages"));
        }
        if bytes == 0 || bytes % 4 != 0 || bytes > self.info.max_push_constants {
            return Err(GpuError::InvalidArgument("push-constant size"));
        }
        Ok(())
    }

    /// # Safety
    /// `sets` are live descriptor set layouts of this `Gpu`.
    unsafe fn make_layout(&mut self, stages: u32, bytes: u32, sets: &[VkDescriptorSetLayout]) -> Result<VkPipelineLayout, GpuError> {
        self.check_push_range(stages, bytes)?;
        let range = VkPushConstantRange { stageFlags: stages, offset: 0, size: bytes };
        let ci = VkPipelineLayoutCreateInfo {
            setLayoutCount: sets.len() as u32,
            pSetLayouts: list_or_null(sets),
            pushConstantRangeCount: 1,
            pPushConstantRanges: &range,
            ..VkPipelineLayoutCreateInfo::new()
        };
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
    /// The handles in `desc` are live objects of this `Gpu`; the programs are
    /// valid SPIR-V for Vulkan 1.1 (drivers do not validate it: anything else is
    /// undefined behaviour), a vertex and a fragment shader with an entry point
    /// `main` whose interfaces match each other, the layout and the pass.
    pub unsafe fn create_screen_pipeline(&mut self, desc: &ScreenPipelineDesc<'_>) -> Result<VkPipeline, GpuError> {
        // SAFETY: per the contract above.
        unsafe { self.make_pipeline(desc, Paints::Color) }
    }

    /// The same, but of all that it draws on a pixel the brightest remains, of each colour.
    ///
    /// # Safety
    /// As for [`create_screen_pipeline`](Self::create_screen_pipeline).
    pub unsafe fn create_brightest_pipeline(&mut self, desc: &ScreenPipelineDesc<'_>) -> Result<VkPipeline, GpuError> {
        // SAFETY: per the contract above.
        unsafe { self.make_pipeline(desc, Paints::Brightest) }
    }

    /// # Safety
    /// As for [`create_screen_pipeline`](Self::create_screen_pipeline), except
    /// that where nothing is shaded there is no fragment shader: `frag` is
    /// empty then. The part of the pass it is for has the images that `paints`
    /// asks for.
    unsafe fn make_pipeline(&mut self, desc: &ScreenPipelineDesc<'_>, paints: Paints) -> Result<VkPipeline, GpuError> {
        // SAFETY: the caller vouches for the programs and the handles; each module
        // is destroyed once, after its only use.
        unsafe {
            let vert = self.create_shader_module(desc.vert)?;
            let pipeline = if matches!(paints, Paints::Counts | Paints::CountsBehind) {
                self.create_pipeline(vert, None, desc, paints)
            } else {
                self.create_shader_module(desc.frag).and_then(|frag| {
                    let pipeline = self.create_pipeline(vert, Some(frag), desc, paints);
                    self.destroy_shader_module(frag);
                    pipeline
                })
            };
            self.destroy_shader_module(vert);
            pipeline
        }
    }

    /// # Safety
    /// As for [`make_pipeline`](Self::make_pipeline), with its programs as live
    /// modules of this `Gpu`.
    unsafe fn create_pipeline(
        &mut self,
        vert: VkShaderModule,
        frag: Option<VkShaderModule>,
        desc: &ScreenPipelineDesc<'_>,
        paints: Paints,
    ) -> Result<VkPipeline, GpuError> {
        let stage = |stage, module| VkPipelineShaderStageCreateInfo {
            stage,
            module,
            pName: c"main".as_ptr(),
            ..VkPipelineShaderStageCreateInfo::new()
        };
        let stages = [stage(VK_SHADER_STAGE_VERTEX_BIT, vert), stage(VK_SHADER_STAGE_FRAGMENT_BIT, frag.unwrap_or(VkShaderModule::NULL))];
        let stage_count = 1 + frag.is_some() as u32;
        let vertex_input = VkPipelineVertexInputStateCreateInfo::new();
        let input_assembly = VkPipelineInputAssemblyStateCreateInfo {
            topology: VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
            ..VkPipelineInputAssemblyStateCreateInfo::new()
        };
        // Viewport and scissor are dynamic: resizing never recompiles pipelines.
        let viewport = VkPipelineViewportStateCreateInfo { viewportCount: 1, scissorCount: 1, ..VkPipelineViewportStateCreateInfo::new() };
        let raster = VkPipelineRasterizationStateCreateInfo {
            polygonMode: VK_POLYGON_MODE_FILL,
            cullMode: if matches!(paints, Paints::Stands | Paints::Ground) { VK_CULL_MODE_BACK_BIT } else { VK_CULL_MODE_NONE },
            frontFace: VK_FRONT_FACE_COUNTER_CLOCKWISE,
            lineWidth: 1.0,
            ..VkPipelineRasterizationStateCreateInfo::new()
        };
        let (samples, writes) = match paints {
            Paints::Color | Paints::Brightest | Paints::Over | Paints::Stands | Paints::Ground | Paints::Pages => (
                VK_SAMPLE_COUNT_1_BIT,
                VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT,
            ),
            Paints::Counts => (layer::SAMPLES, 0),
            Paints::CountsBehind => (VK_SAMPLE_COUNT_1_BIT, 0),
            Paints::Counted { .. } => (layer::SAMPLES, VK_COLOR_COMPONENT_R_BIT),
            Paints::Most(lines) => (VK_SAMPLE_COUNT_1_BIT, lines.written()),
        };
        let samples = if desc.deep { layer::SAMPLES } else { samples };
        let multisample =
            VkPipelineMultisampleStateCreateInfo { rasterizationSamples: samples, ..VkPipelineMultisampleStateCreateInfo::new() };
        let tests = if desc.deep || matches!(paints, Paints::Ground | Paints::CountsBehind) {
            Some(depth::state(paints))
        } else {
            layer::stencil_state(paints)
        };
        // All of what is written, and with it so much of what is there.
        let mixed = |there, op| VkPipelineColorBlendAttachmentState {
            blendEnable: VK_TRUE,
            srcColorBlendFactor: VK_BLEND_FACTOR_ONE,
            dstColorBlendFactor: there,
            colorBlendOp: op,
            srcAlphaBlendFactor: VK_BLEND_FACTOR_ONE,
            dstAlphaBlendFactor: there,
            alphaBlendOp: op,
            colorWriteMask: writes,
        };
        let blend_attachment = match paints {
            // (The factors are of no meaning then.)
            Paints::Most(_) | Paints::Brightest => mixed(VK_BLEND_FACTOR_ONE, VK_BLEND_OP_MAX),
            Paints::Over => mixed(VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD),
            Paints::Color
            | Paints::Counts
            | Paints::Counted { .. }
            | Paints::Stands
            | Paints::Ground
            | Paints::CountsBehind
            | Paints::Pages => {
                VkPipelineColorBlendAttachmentState { colorWriteMask: writes, ..VkPipelineColorBlendAttachmentState::zeroed() }
            }
        };
        // (The same for all the images that it draws to.)
        let blend_attachments = [blend_attachment; PAGES];
        let blend = VkPipelineColorBlendStateCreateInfo {
            attachmentCount: match paints {
                Paints::Pages => PAGES as u32,
                _ => 1,
            },
            pAttachments: blend_attachments.as_ptr(),
            ..VkPipelineColorBlendStateCreateInfo::new()
        };
        let dynamic_states = [VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR];
        let dynamic = VkPipelineDynamicStateCreateInfo {
            dynamicStateCount: dynamic_states.len() as u32,
            pDynamicStates: dynamic_states.as_ptr(),
            ..VkPipelineDynamicStateCreateInfo::new()
        };
        let ci = VkGraphicsPipelineCreateInfo {
            stageCount: stage_count,
            pStages: stages.as_ptr(),
            pVertexInputState: &vertex_input,
            pInputAssemblyState: &input_assembly,
            pViewportState: &viewport,
            pRasterizationState: &raster,
            pMultisampleState: &multisample,
            pDepthStencilState: tests.as_ref().map_or(null(), |s| s as *const _),
            pColorBlendState: &blend,
            pDynamicState: &dynamic,
            layout: desc.layout,
            renderPass: desc.render_pass,
            subpass: desc.subpass,
            basePipelineIndex: -1,
            ..VkGraphicsPipelineCreateInfo::new()
        };
        let hears = if TELLS { self.hears } else { None };
        let begin = hears.map(|hears| {
            hears(desc.what, None);
            Instant::now()
        });
        let mut pipeline = VkPipeline::NULL;
        // SAFETY: valid device; every pointer references a live local.
        check("vkCreateGraphicsPipelines", unsafe {
            (self.d.vkCreateGraphicsPipelines)(self.device, VkPipelineCache::NULL, 1, &ci, null(), &mut pipeline)
        })?;
        if let (Some(hears), Some(begin)) = (hears, begin) {
            let took = begin.elapsed();
            self.heard = (self.heard.0 + 1, self.heard.1 + took);
            hears(desc.what, Some(took));
        }
        self.stats.live_objects += 1;
        Ok(pipeline)
    }

    /// From now on `who` hears of every program that is made, where [anybody can](TELLS). (If nobody does, no
    /// clock is asked.)
    pub fn tell_of_programs(&mut self, who: HearsOfPrograms) {
        self.hears = Some(who);
    }

    /// Of how many programs somebody has heard, and how long it took to make them all.
    #[inline]
    pub fn programs_heard_of(&self) -> (u32, Duration) {
        self.heard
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
                #[cfg(feature = "trace")]
                // SAFETY: the driver's own commands, just loaded.
                let t = unsafe { atlas_vk::trace::answers::timing(t) };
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
    /// `image` is a live 2D colour image of this device with format `format`
    /// that outlives the view. It was made for more than copying: colour
    /// attachment usage is one that views are for.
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
        if r != VK_INCOMPLETE {
            check("vkGetPhysicalDeviceSurfaceFormatsKHR", r)?;
        }
        Ok(count as usize)
    }

    /// Fills `out` with the surface's present modes; returns how many.
    pub fn surface_present_modes(&self, out: &mut [u32]) -> Result<usize, GpuError> {
        let get = self.surface_fns()?.vkGetPhysicalDeviceSurfacePresentModesKHR;
        let mut count = out.len() as u32;
        // SAFETY: `out` has room for `count` entries.
        let r = unsafe { get(self.physical, self.surface, &mut count, out.as_mut_ptr()) };
        if r != VK_INCOMPLETE {
            check("vkGetPhysicalDeviceSurfacePresentModesKHR", r)?;
        }
        Ok(count as usize)
    }

    /// Creates a swapchain. `old` (may be null) is retired by Vulkan and must
    /// still be destroyed by the caller.
    ///
    /// # Safety
    /// Every value in `desc` is one the surface reported as supported (format
    /// and colour space as a pair, present mode, usage, one transform, one
    /// alpha mode), the image count and the extent are within its capabilities,
    /// and the device can make images of that format, usage and extent
    /// ([`check_image`](Self::check_image)). `old` is null or a live swapchain
    /// of this `Gpu` for the same surface that has not been passed here before:
    /// the call retires it, even if it fails.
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

/// Whether a failure is on its way already, which a second one would only hide. Tests have to know. What
/// ships ends at the first one, and a debug build of `atlas` cannot tell: it says the second as well, and ends then.
fn panicking() -> bool {
    #[cfg(any(test, feature = "trace"))]
    return std::thread::panicking();
    #[cfg(not(any(test, feature = "trace")))]
    false
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if self.stats.live_objects != 0 || self.stats.live_allocations != 0 {
            // Destroying a device that still has children is undefined
            // behaviour; leaking the device is merely a bug. Loud in debug
            // builds, unless a panic is already on its way.
            if !panicking() && !self.abandoned {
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
    fn what_a_pass_forgets_gets_memory_that_costs_nothing() {
        const LOCAL: u32 = VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT;
        const LAZY: u32 = VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT;
        const SEEN: u32 = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
        let types = |flags: &[u32]| flags.iter().map(|f| VkMemoryType { propertyFlags: *f, heapIndex: 0 }).collect::<Vec<_>>();
        let any = u32::MAX;
        let phone = types(&[LOCAL, LOCAL | SEEN, LOCAL | LAZY]);
        assert_eq!(choose_by_wishes(&phone, any, 0, &layer::FORGOTTEN), Some(2), "a phone has some that is filled only if it must be");
        assert_eq!(choose_by_wishes(&phone, 0b011, 0, &layer::FORGOTTEN), Some(0), "but not for this image");
        let desktop = types(&[SEEN, LOCAL]);
        assert_eq!(choose_by_wishes(&desktop, any, 0, &layer::FORGOTTEN), Some(1), "the second wish");
        assert_eq!(choose_by_wishes(&desktop, 0b01, 0, &layer::FORGOTTEN), Some(0), "none is granted: they are wishes");
        assert_eq!(choose_by_wishes(&desktop, 0b01, LOCAL, &layer::FORGOTTEN), None, "what is required is not");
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

    /// Extensions as a driver lists them.
    fn offers(names: &[&str]) -> Vec<VkExtensionProperties> {
        let entry = |name: &&str| {
            let mut e = VkExtensionProperties::zeroed();
            e.extensionName.iter_mut().zip(name.bytes()).for_each(|(dst, src)| *dst = src as _);
            e
        };
        names.iter().map(entry).collect()
    }

    const PORTABILITY: &str = "VK_KHR_portability_enumeration";
    const SUBSET: &str = "VK_KHR_portability_subset";
    const SURFACE: &str = "VK_KHR_surface";
    const METAL: &str = "VK_EXT_metal_surface";
    const COLORS: &str = "VK_EXT_swapchain_colorspace";
    const SWAPCHAIN: &str = "VK_KHR_swapchain";

    #[test]
    fn the_instance_enables_what_is_needed_and_offered() {
        let show = VK_INSTANCE_CREATE_ENUMERATE_PORTABILITY_BIT_KHR;
        let metal = Some(c"VK_EXT_metal_surface");
        type Case<'a> = (&'a [&'a str], Option<&'static CStr>, Result<(&'a [&'a str], u32), &'a str>);
        let cases: [Case<'_>; 9] = [
            // Offscreen: nothing of presentation, whatever is offered.
            (&[], None, Ok((&[], 0))),
            (&[SURFACE, METAL, COLORS, "VK_KHR_other"], None, Ok((&[], 0))),
            // A portability driver is only listed if extension and flag are both there.
            (&[SURFACE, PORTABILITY], None, Ok((&[PORTABILITY], show))),
            (&[COLORS, METAL, PORTABILITY, SURFACE], metal, Ok((&[PORTABILITY, SURFACE, METAL, COLORS], show))),
            (&[METAL, SURFACE], metal, Ok((&[SURFACE, METAL], 0))),
            (&[METAL, SURFACE, COLORS], metal, Ok((&[SURFACE, METAL, COLORS], 0))),
            // What a surface cannot do without.
            (&[METAL, COLORS], metal, Err(SURFACE)),
            (&[SURFACE, "VK_KHR_android_surface"], metal, Err(METAL)),
            (&[], metal, Err(SURFACE)),
        ];
        for (offered, platform, expected) in cases {
            let got = instance_extensions(&offers(offered), platform)
                .map(|(names, flags)| (names.iter().map(|n| n.to_str().unwrap()).collect::<Vec<_>>(), flags));
            let expected = expected.map(|(names, flags)| (names.to_vec(), flags)).map_err(GpuError::MissingExtension);
            assert_eq!(got, expected, "{offered:?} for {platform:?}");
        }
    }

    #[test]
    fn the_device_enables_what_is_needed_and_what_it_insists_on() {
        let enabled = |offered: &[&str], presenting| {
            let names = device_extensions(&offers(offered), presenting)?;
            Some(names.iter().map(|n| n.to_str().unwrap()).collect::<Vec<_>>())
        };
        assert_eq!(enabled(&["VK_KHR_maintenance1", SWAPCHAIN], false), Some(vec![]));
        assert_eq!(enabled(&["VK_KHR_maintenance1", SWAPCHAIN], true), Some(vec![SWAPCHAIN]));
        // Whoever offers the subset wants it enabled, with or without a surface.
        assert_eq!(enabled(&[SWAPCHAIN, SUBSET], false), Some(vec![SUBSET]));
        assert_eq!(enabled(&[SWAPCHAIN, SUBSET], true), Some(vec![SUBSET, SWAPCHAIN]));
        assert_eq!(enabled(&[SUBSET], true), None, "nothing to present with");
        assert_eq!(enabled(&[], true), None);
    }

    /// An empty list is a null pointer, and the pointers of one that is not
    /// are its names in order.
    #[test]
    fn extension_lists_are_handed_over_whole() {
        assert!(list_or_null(&pointers(&[])).is_null());
        let names = [c"VK_KHR_surface", c"VK_KHR_swapchain"];
        let list = pointers(&names);
        assert_eq!(list_or_null(&list), list.as_ptr());
        assert_eq!(list, names.map(|n| n.as_ptr()));
    }

    /// A physical device in a table.
    #[derive(Clone)]
    struct Paper {
        version: u32,
        kind: u32,
        /// Queues, flags, valid timestamp bits; and whether it can present.
        families: Vec<(u32, u32, u32, bool)>,
        extensions: Result<Vec<&'static str>, VkResult>,
    }

    impl Reports for Paper {
        fn properties(&self) -> VkPhysicalDeviceProperties {
            let mut props = VkPhysicalDeviceProperties::zeroed();
            (props.apiVersion, props.deviceType) = (self.version, self.kind);
            props
        }
        fn queue_families(&self) -> Vec<VkQueueFamilyProperties> {
            let family = |&(queues, flags, bits, _): &(u32, u32, u32, bool)| VkQueueFamilyProperties {
                queueCount: queues,
                queueFlags: flags,
                timestampValidBits: bits,
                ..VkQueueFamilyProperties::zeroed()
            };
            self.families.iter().map(family).collect()
        }
        fn presents(&self, family: u32) -> bool {
            self.families[family as usize].3
        }
        fn extensions(&self) -> Result<Vec<VkExtensionProperties>, VkResult> {
            self.extensions.as_ref().map(|names| offers(names)).map_err(|r| *r)
        }
    }

    const DRAWS: u32 = VK_QUEUE_GRAPHICS_BIT;
    /// Compute and transfer, as many cards have in a family of its own.
    const COMPUTES: u32 = 0x2 | 0x4;

    /// A device of this kind that can do everything.
    fn able(kind: u32) -> Paper {
        Paper { version: VK_API_VERSION_1_1, kind, families: vec![(1, DRAWS | COMPUTES, 36, true)], extensions: Ok(vec![SWAPCHAIN]) }
    }

    /// Which device and which queue family of it.
    fn chosen(devices: &[Paper], presenting: bool) -> Result<(usize, u32), GpuError> {
        choose_device(devices, presenting).map(|c| (c.index, c.family))
    }

    const DISCRETE: u32 = VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU;
    const INTEGRATED: u32 = VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU;
    const VIRTUAL: u32 = VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU;
    const CPU: u32 = VK_PHYSICAL_DEVICE_TYPE_CPU;

    #[test]
    fn a_real_gpu_comes_before_software() {
        // Best first; every pair, in both orders.
        let ranking = [DISCRETE, INTEGRATED, VIRTUAL, CPU, 0];
        for (rank, better) in ranking.iter().enumerate() {
            for worse in &ranking[rank + 1..] {
                assert_eq!(chosen(&[able(*better), able(*worse)], true), Ok((0, 0)), "{better} before {worse}");
                assert_eq!(chosen(&[able(*worse), able(*better)], true), Ok((1, 0)), "{better} before {worse}");
            }
            // Among equals the driver's order counts.
            assert_eq!(chosen(&[able(*better), able(*better)], false), Ok((0, 0)));
        }
        // Whatever it is, it is better than nothing.
        assert_eq!(chosen(&[able(CPU)], true), Ok((0, 0)));
        assert_eq!(chosen(&[able(0)], true), Ok((0, 0)));
    }

    #[test]
    fn one_queue_family_draws_and_presents() {
        let card = |families: &[(u32, u32, u32, bool)]| Paper { families: families.to_vec(), ..able(DISCRETE) };
        // Presents without drawing; draws without a queue; draws without
        // presenting; does both; does both as well.
        let mixed =
            card(&[(2, COMPUTES, 64, true), (0, DRAWS, 64, true), (1, DRAWS, 36, false), (1, DRAWS, 48, true), (1, DRAWS, 64, true)]);
        assert_eq!(chosen(std::slice::from_ref(&mixed), true), Ok((0, 3)));
        assert_eq!(chosen(std::slice::from_ref(&mixed), false), Ok((0, 2)), "presenting is not asked for");
        // The timestamps are those of the family that is used.
        assert_eq!(choose_device(std::slice::from_ref(&mixed), true).unwrap().timestamp_bits, 48);
        assert_eq!(choose_device(&[mixed], false).unwrap().timestamp_bits, 36);
        // A better device that cannot present loses against one that can.
        let blind = card(&[(1, DRAWS, 64, false)]);
        assert_eq!(chosen(&[blind.clone(), able(CPU)], true), Ok((1, 0)));
        assert_eq!(chosen(&[blind.clone(), able(CPU)], false), Ok((0, 0)));
        assert_eq!(chosen(&[blind], true), Err(GpuError::NoPresentationDevice));
        assert_eq!(chosen(&[card(&[(1, COMPUTES, 64, true)])], true), Err(GpuError::NoSuitableDevice));
        assert_eq!(chosen(&[card(&[(1, COMPUTES, 64, true)])], false), Err(GpuError::NoSuitableDevice));
    }

    #[test]
    fn a_device_that_cannot_do_it_is_passed_over() {
        let old = |version| Paper { version, ..able(DISCRETE) };
        let without_swapchain = Paper { extensions: Ok(vec![]), ..able(DISCRETE) };
        let broken = Paper { extensions: Err(VK_ERROR_OUT_OF_HOST_MEMORY), ..able(DISCRETE) };
        for unfit in [old(VK_API_VERSION_1_0), without_swapchain.clone(), broken.clone()] {
            assert_eq!(chosen(&[unfit.clone(), able(CPU)], true), Ok((1, 0)));
            assert_eq!(chosen(&[able(CPU), unfit], true), Ok((0, 0)));
        }
        assert_eq!(chosen(std::slice::from_ref(&without_swapchain), false), Ok((0, 0)), "needed for a surface only");
        // What to say when there is no other: the reason that helps most.
        let call = "vkEnumerateDeviceExtensionProperties";
        let failed = Err(GpuError::Vk { call, result: VK_ERROR_OUT_OF_HOST_MEMORY });
        let missing = Err(GpuError::MissingExtension(SWAPCHAIN));
        let (v1_0, v1_0_300) = (old(VK_API_VERSION_1_0), old(VK_MAKE_API_VERSION(0, 1, 0, 300)));
        assert_eq!(chosen(&[], true), Err(GpuError::NoSuitableDevice));
        assert_eq!(chosen(std::slice::from_ref(&broken), true), failed);
        assert_eq!(chosen(std::slice::from_ref(&without_swapchain), true), missing);
        assert_eq!(chosen(&[without_swapchain.clone(), broken], true), failed);
        assert_eq!(chosen(&[v1_0.clone(), without_swapchain], true), missing);
        assert_eq!(chosen(std::slice::from_ref(&v1_0), true), Err(GpuError::VulkanTooOld(VK_API_VERSION_1_0)));
        // The newest of the old ones: that is how far away it is.
        let newest = Err(GpuError::VulkanTooOld(v1_0_300.version));
        assert_eq!(chosen(&[v1_0.clone(), v1_0_300.clone()], false), newest);
        assert_eq!(chosen(&[v1_0_300, v1_0.clone()], false), newest);
        // One that is new enough but cannot present says more than its version.
        let blind = Paper { families: vec![(1, DRAWS, 64, false)], ..able(CPU) };
        assert_eq!(chosen(&[v1_0, blind], true), Err(GpuError::NoPresentationDevice));
    }

    #[test]
    fn the_chosen_device_brings_its_own_extensions() {
        let mac = Paper { extensions: Ok(vec![SUBSET, SWAPCHAIN]), ..able(INTEGRATED) };
        let best = choose_device(&[able(CPU), mac], true).unwrap();
        assert_eq!((best.index, best.props.deviceType), (1, INTEGRATED));
        assert_eq!(best.extensions, [c"VK_KHR_portability_subset", c"VK_KHR_swapchain"]);
    }
}
