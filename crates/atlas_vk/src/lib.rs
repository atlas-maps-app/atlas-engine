//! Raw Vulkan ABI: only what the engine uses, written by hand.
//!
//! Names are the verbatim C names so every line can be checked against the
//! specification. Layouts and constant values are not trusted to memory: the
//! `abi-table` feature exports them and a test compares them with numbers a C
//! compiler produced from the real `vulkan_core.h` (see `abi/expected.txt`).
#![cfg_attr(not(test), no_std)]
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

// Tests look at the tables and watch the calls. What ships does neither, and needs no memory here.
#[cfg(any(feature = "abi-table", feature = "trace"))]
extern crate alloc;
#[cfg(feature = "trace")]
extern crate std;
#[cfg(feature = "abi-table")]
use alloc::string::{String, ToString};
#[cfg(feature = "abi-table")]
use alloc::{format, vec, vec::Vec};

mod loader;
#[cfg(feature = "trace")]
pub mod trace;
pub use loader::{Entry, Library, OpenError, default_library_candidates, in_bundle};

use core::ffi::{c_char, c_void};

pub type VkFlags = u32;
pub type VkBool32 = u32;
pub type VkDeviceSize = u64;
pub type VkResult = i32;
/// Enumerations are `u32` here. The ones that sit behind a pointer in a
/// structure keep their C name, so that the field check can name the pointee.
pub type VkDynamicState = u32;
pub type VkPresentModeKHR = u32;
macro_rules! opaque {
    ($($(#[$doc:meta])* $n:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[repr(C)]
        pub struct $n {
            _opaque: [u8; 0],
        }
    )*};
}
// Types the engine only ever points at (always with a null pointer so far).
// Named so that a field's pointee is the C one.
opaque!(
    /// `ANativeWindow` of the Android NDK.
    ANativeWindow,
    VkPhysicalDeviceFeatures,
    /// (A program reaches the driver without settings: `atlas_spirv`.)
    VkSpecializationInfo,
    VkVertexInputBindingDescription,
    VkVertexInputAttributeDescription,
    VkPipelineTessellationStateCreateInfo,
    VkCommandBufferInheritanceInfo,
    VkCopyDescriptorSet,
);

macro_rules! dispatchable {
    ($($n:ident),* $(,)?) => {$(
        #[repr(transparent)]
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub struct $n(pub *mut c_void);
        impl $n {
            pub const NULL: Self = Self(core::ptr::null_mut());
            #[inline] pub fn is_null(self) -> bool { self.0.is_null() }
        }
    )*};
}
macro_rules! non_dispatchable {
    ($($n:ident),* $(,)?) => {$(
        #[repr(transparent)]
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
        pub struct $n(pub u64);
        impl $n {
            pub const NULL: Self = Self(0);
            #[inline] pub fn is_null(self) -> bool { self.0 == 0 }
        }
    )*};
}

dispatchable!(VkInstance, VkPhysicalDevice, VkDevice, VkQueue, VkCommandBuffer);
non_dispatchable!(
    VkDeviceMemory,
    VkImage,
    VkImageView,
    VkBuffer,
    VkRenderPass,
    VkFramebuffer,
    VkShaderModule,
    VkPipelineLayout,
    VkPipeline,
    VkPipelineCache,
    VkCommandPool,
    VkFence,
    VkSemaphore,
    VkDescriptorSetLayout,
    VkDescriptorPool,
    VkDescriptorSet,
    VkSampler,
    VkBufferView,
    VkSurfaceKHR,
    VkSwapchainKHR,
    VkQueryPool,
);

/// The C name of a field: `type` is a word of Rust.
#[cfg(any(feature = "abi-table", feature = "trace"))]
fn c_name(field: &str) -> &str {
    field.strip_prefix("r#").unwrap_or(field)
}

macro_rules! vk_consts {
    ($( $name:ident : $t:ty = $v:expr; )*) => {
        $( pub const $name: $t = $v; )*
        #[cfg(feature = "abi-table")]
        fn abi_consts(out: &mut Vec<(String, u64)>) {
            $( out.push((format!("const {}", stringify!($name)), $name as i64 as u64)); )*
        }
    };
}

macro_rules! vk_structs {
    ($( struct $name:ident $(= $st:ident)? { $( $f:ident : $t:ty ),* $(,)? } )*) => {
        $(
            #[repr(C)]
            #[derive(Clone, Copy)]
            pub struct $name { $( pub $f: $t ),* }
            impl $name {
                /// All-zero value. Valid for every struct here: fields are
                /// integers, floats, raw pointers, handles or arrays of them.
                #[inline]
                pub const fn zeroed() -> Self { unsafe { core::mem::zeroed() } }
            }
            vk_structs!(@new $name $($st)?);
            #[cfg(feature = "trace")]
            impl $crate::trace::journal::Describe for $name {
                unsafe fn describe(&self, j: &mut $crate::trace::journal::Journal) {
                    let mut count = 0;
                    j.open(stringify!($name));
                    // SAFETY: the caller vouches for the structure, and so for
                    // what its fields point to.
                    $( unsafe { j.field(c_name(stringify!($f)), &self.$f, &mut count) }; )*
                    let _ = count;
                    j.close();
                }
            }
        )*
        #[cfg(feature = "abi-table")]
        fn abi_structs(out: &mut Vec<(String, u64)>) {
            $(
                out.push((format!("size {}", stringify!($name)), core::mem::size_of::<$name>() as u64));
                out.push((format!("align {}", stringify!($name)), core::mem::align_of::<$name>() as u64));
                $( out.push((format!("off {}.{}", stringify!($name), c_name(stringify!($f))), core::mem::offset_of!($name, $f) as u64)); )*
            )*
        }
        #[cfg(feature = "abi-table")]
        fn abi_struct_fields(out: &mut Vec<(String, String)>) {
            $( $( out.push((format!("{}.{}", stringify!($name), c_name(stringify!($f))), stringify!($t).to_string())); )* )*
        }
    };
    (@new $name:ident $st:ident) => {
        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }
        impl $name {
            /// Zeroed, with `sType` filled in.
            #[inline]
            pub const fn new() -> Self { let mut s = Self::zeroed(); s.sType = $st; s }
        }
    };
    (@new $name:ident) => {};
}

/// Every layout and constant of this crate as `("size VkFoo", 24)`,
/// `("off VkFoo.bar", 8)`, `("const VK_X", 1)`. Fields starting with `_` are
/// opaque padding and are omitted.
#[cfg(feature = "abi-table")]
pub fn abi_table() -> Vec<(String, u64)> {
    let mut out = Vec::new();
    abi_consts(&mut out);
    abi_structs(&mut out);
    out.push(("size VkClearValue".to_string(), core::mem::size_of::<VkClearValue>() as u64));
    out.push(("align VkClearValue".to_string(), core::mem::align_of::<VkClearValue>() as u64));
    out.push((
        "size VkPipelineExecutableStatisticValueKHR".to_string(),
        core::mem::size_of::<VkPipelineExecutableStatisticValueKHR>() as u64,
    ));
    out.push((
        "align VkPipelineExecutableStatisticValueKHR".to_string(),
        core::mem::align_of::<VkPipelineExecutableStatisticValueKHR>() as u64,
    ));
    out.retain(|(k, _)| !k.contains("._"));
    out
}

/// The type of every structure field as `("VkFoo.bar", "*const f32")`, exactly
/// as declared here with whitespace normalised. Sizes and offsets do not tell
/// a `float` from a `uint32_t` or a handle from a pointer; `xtask abi` has a
/// C compiler confirm each type against the header.
#[cfg(feature = "abi-table")]
pub fn abi_field_types() -> Vec<(String, String)> {
    let mut out = Vec::new();
    abi_struct_fields(&mut out);
    out.extend(
        [("b32", "VkBool32"), ("i64", "i64"), ("u64", "u64"), ("f64", "f64")]
            .map(|(form, ty)| (format!("VkPipelineExecutableStatisticValueKHR.{form}"), ty.to_string())),
    );
    out.retain(|(k, _)| !k.contains("._"));
    for (_, ty) in &mut out {
        *ty = ty.split_whitespace().collect::<Vec<_>>().join(" ").replace("* const", "*const").replace("* mut", "*mut");
    }
    out
}

/// Every command of this crate as `("vkFoo", "fn(*const A, u32) -> VkResult")`,
/// exactly as declared here with whitespace normalised. `xtask abi` has a C
/// compiler confirm each one against the header's `PFN_vkFoo` type.
#[cfg(feature = "abi-table")]
pub fn abi_signatures() -> Vec<(String, String)> {
    let mut raw = Vec::new();
    raw.extend(LoaderFns::signatures());
    raw.extend(DriverFns::signatures());
    raw.extend(NegotiateFns::signatures());
    raw.extend(GlobalFns::signatures());
    raw.extend(VersionFns::signatures());
    raw.extend(InstanceUnwindFns::signatures());
    raw.extend(DeviceUnwindFns::signatures());
    raw.extend(InstanceFns::signatures());
    raw.extend(DeviceFns::signatures());
    raw.extend(SurfaceFns::signatures());
    raw.extend(HeadlessSurfaceFns::signatures());
    raw.extend(MetalSurfaceFns::signatures());
    raw.extend(AndroidSurfaceFns::signatures());
    raw.extend(SwapchainFns::signatures());
    raw.extend(DisplayTimingFns::signatures());
    raw.extend(TimingFns::signatures());
    raw.extend(LayerFns::signatures());
    raw.extend(SamplerFns::signatures());
    raw.extend(CostFns::signatures());
    let norm = |s: &str| {
        s.split_whitespace().collect::<Vec<_>>().join(" ").replace("* const", "*const").replace("* mut", "*mut").replace(" ,", ",")
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, args, ret) in raw {
        let (args, ret) = (norm(args), norm(ret));
        let sig = if ret.is_empty() { format!("fn({args})") } else { format!("fn({args}) -> {ret}") };
        // A command may sit in two tables; its declarations must then agree.
        match out.iter().find(|(n, _)| n == name) {
            Some((_, first)) => assert_eq!(*first, sig, "{name} is declared twice with different signatures"),
            None => out.push((name.to_string(), sig)),
        }
    }
    out
}

pub const fn VK_MAKE_API_VERSION(variant: u32, major: u32, minor: u32, patch: u32) -> u32 {
    (variant << 29) | (major << 22) | (minor << 12) | patch
}
pub const fn VK_API_VERSION_MAJOR(v: u32) -> u32 {
    (v >> 22) & 0x7f
}
pub const fn VK_API_VERSION_MINOR(v: u32) -> u32 {
    (v >> 12) & 0x3ff
}
pub const fn VK_API_VERSION_PATCH(v: u32) -> u32 {
    v & 0xfff
}

vk_consts! {
    VK_API_VERSION_1_0: u32 = VK_MAKE_API_VERSION(0, 1, 0, 0);
    VK_API_VERSION_1_1: u32 = VK_MAKE_API_VERSION(0, 1, 1, 0);

    VK_SUCCESS: VkResult = 0;
    VK_NOT_READY: VkResult = 1;
    VK_TIMEOUT: VkResult = 2;
    VK_INCOMPLETE: VkResult = 5;
    VK_ERROR_OUT_OF_HOST_MEMORY: VkResult = -1;
    VK_ERROR_OUT_OF_DEVICE_MEMORY: VkResult = -2;
    VK_ERROR_INITIALIZATION_FAILED: VkResult = -3;
    VK_ERROR_DEVICE_LOST: VkResult = -4;
    VK_ERROR_EXTENSION_NOT_PRESENT: VkResult = -7;
    VK_ERROR_INCOMPATIBLE_DRIVER: VkResult = -9;
    VK_ERROR_FORMAT_NOT_SUPPORTED: VkResult = -11;
    VK_ERROR_SURFACE_LOST_KHR: VkResult = -1000000000;
    VK_ERROR_NATIVE_WINDOW_IN_USE_KHR: VkResult = -1000000001;
    VK_SUBOPTIMAL_KHR: VkResult = 1000001003;
    VK_ERROR_OUT_OF_DATE_KHR: VkResult = -1000001004;

    VK_STRUCTURE_TYPE_APPLICATION_INFO: u32 = 0;
    VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: u32 = 1;
    VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO: u32 = 2;
    VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO: u32 = 3;
    VK_STRUCTURE_TYPE_SUBMIT_INFO: u32 = 4;
    VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO: u32 = 5;
    VK_STRUCTURE_TYPE_FENCE_CREATE_INFO: u32 = 8;
    VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO: u32 = 11;
    VK_QUERY_TYPE_TIMESTAMP: u32 = 2;
    VK_QUERY_RESULT_64_BIT: u32 = 0x1;
    VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO: u32 = 9;
    VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO: u32 = 12;
    VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO: u32 = 14;
    VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO: u32 = 15;
    VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO: u32 = 16;
    VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO: u32 = 18;
    VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO: u32 = 19;
    VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO: u32 = 20;
    VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO: u32 = 22;
    VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO: u32 = 23;
    VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO: u32 = 24;
    VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO: u32 = 25;
    VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO: u32 = 26;
    VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO: u32 = 27;
    VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO: u32 = 28;
    VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO: u32 = 30;
    VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO: u32 = 31;
    VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO: u32 = 32;
    VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO: u32 = 33;
    VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO: u32 = 34;
    VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET: u32 = 35;
    VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO: u32 = 37;
    VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO: u32 = 38;
    VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO: u32 = 39;
    VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO: u32 = 40;
    VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO: u32 = 42;
    VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO: u32 = 43;
    VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER: u32 = 44;
    VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER: u32 = 45;
    VK_STRUCTURE_TYPE_MEMORY_BARRIER: u32 = 46;
    VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR: u32 = 1000001000;
    VK_STRUCTURE_TYPE_PRESENT_INFO_KHR: u32 = 1000001001;
    VK_STRUCTURE_TYPE_ANDROID_SURFACE_CREATE_INFO_KHR: u32 = 1000008000;
    VK_STRUCTURE_TYPE_PRESENT_TIMES_INFO_GOOGLE: u32 = 1000092000;
    VK_STRUCTURE_TYPE_METAL_SURFACE_CREATE_INFO_EXT: u32 = 1000217000;
    VK_STRUCTURE_TYPE_HEADLESS_SURFACE_CREATE_INFO_EXT: u32 = 1000256000;
    VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PIPELINE_EXECUTABLE_PROPERTIES_FEATURES_KHR: u32 = 1000269000;
    VK_STRUCTURE_TYPE_PIPELINE_INFO_KHR: u32 = 1000269001;
    VK_STRUCTURE_TYPE_PIPELINE_EXECUTABLE_PROPERTIES_KHR: u32 = 1000269002;
    VK_STRUCTURE_TYPE_PIPELINE_EXECUTABLE_INFO_KHR: u32 = 1000269003;
    VK_STRUCTURE_TYPE_PIPELINE_EXECUTABLE_STATISTIC_KHR: u32 = 1000269004;

    VK_INSTANCE_CREATE_ENUMERATE_PORTABILITY_BIT_KHR: u32 = 0x1;

    VK_PHYSICAL_DEVICE_TYPE_OTHER: u32 = 0;
    VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU: u32 = 1;
    VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU: u32 = 2;
    VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU: u32 = 3;
    VK_PHYSICAL_DEVICE_TYPE_CPU: u32 = 4;

    VK_QUEUE_GRAPHICS_BIT: u32 = 0x1;

    VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT: u32 = 0x1;
    VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT: u32 = 0x2;
    VK_MEMORY_PROPERTY_HOST_COHERENT_BIT: u32 = 0x4;
    VK_MEMORY_PROPERTY_HOST_CACHED_BIT: u32 = 0x8;
    VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT: u32 = 0x10;

    VK_FORMAT_UNDEFINED: u32 = 0;
    VK_FORMAT_R8_UNORM: u32 = 9;
    VK_FORMAT_R8G8_UNORM: u32 = 16;
    VK_FORMAT_R8G8_SNORM: u32 = 17;
    VK_FORMAT_R8G8B8A8_UNORM: u32 = 37;
    VK_FORMAT_R8G8B8A8_SRGB: u32 = 43;
    VK_FORMAT_B8G8R8A8_UNORM: u32 = 44;
    VK_FORMAT_B8G8R8A8_SRGB: u32 = 50;
    VK_FORMAT_A2R10G10B10_UNORM_PACK32: u32 = 58;
    VK_FORMAT_A2B10G10R10_UNORM_PACK32: u32 = 64;
    VK_FORMAT_R16G16_SFLOAT: u32 = 83;
    VK_FORMAT_R16G16B16A16_SFLOAT: u32 = 97;
    VK_FORMAT_B10G11R11_UFLOAT_PACK32: u32 = 122;
    VK_FORMAT_D32_SFLOAT: u32 = 126;
    VK_FORMAT_S8_UINT: u32 = 127;
    VK_FORMAT_D24_UNORM_S8_UINT: u32 = 129;
    VK_FORMAT_D32_SFLOAT_S8_UINT: u32 = 130;

    VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT: u32 = 0x1;
    VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT: u32 = 0x80;
    VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BLEND_BIT: u32 = 0x100;
    VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT: u32 = 0x200;
    VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT: u32 = 0x1000;
    VK_FORMAT_FEATURE_TRANSFER_DST_BIT: u32 = 0x8000;

    VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT: u32 = 0x10;
    VK_IMAGE_TYPE_2D: u32 = 1;
    VK_IMAGE_VIEW_TYPE_2D: u32 = 1;
    VK_IMAGE_VIEW_TYPE_CUBE: u32 = 3;
    VK_IMAGE_VIEW_TYPE_2D_ARRAY: u32 = 5;
    VK_SAMPLE_COUNT_1_BIT: u32 = 0x1;
    VK_SAMPLE_COUNT_4_BIT: u32 = 0x4;
    VK_IMAGE_TILING_OPTIMAL: u32 = 0;
    VK_SHARING_MODE_EXCLUSIVE: u32 = 0;

    VK_IMAGE_USAGE_TRANSFER_SRC_BIT: u32 = 0x1;
    VK_IMAGE_USAGE_TRANSFER_DST_BIT: u32 = 0x2;
    VK_IMAGE_USAGE_SAMPLED_BIT: u32 = 0x4;
    VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT: u32 = 0x10;
    VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT: u32 = 0x20;
    VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT: u32 = 0x40;
    VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT: u32 = 0x80;

    VK_IMAGE_LAYOUT_UNDEFINED: u32 = 0;
    VK_IMAGE_LAYOUT_GENERAL: u32 = 1;
    VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL: u32 = 2;
    VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL: u32 = 3;
    VK_IMAGE_LAYOUT_DEPTH_STENCIL_READ_ONLY_OPTIMAL: u32 = 4;
    VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL: u32 = 5;
    VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL: u32 = 6;
    VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL: u32 = 7;
    VK_IMAGE_LAYOUT_PRESENT_SRC_KHR: u32 = 1000001002;

    VK_COLOR_SPACE_SRGB_NONLINEAR_KHR: u32 = 0;
    VK_COLOR_SPACE_EXTENDED_SRGB_LINEAR_EXT: u32 = 1000104002;
    VK_COLOR_SPACE_HDR10_ST2084_EXT: u32 = 1000104008;

    VK_PRESENT_MODE_IMMEDIATE_KHR: u32 = 0;
    VK_PRESENT_MODE_MAILBOX_KHR: u32 = 1;
    VK_PRESENT_MODE_FIFO_KHR: u32 = 2;
    VK_PRESENT_MODE_FIFO_RELAXED_KHR: u32 = 3;

    VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR: u32 = 0x1;
    VK_SURFACE_TRANSFORM_ROTATE_90_BIT_KHR: u32 = 0x2;
    VK_SURFACE_TRANSFORM_ROTATE_180_BIT_KHR: u32 = 0x4;
    VK_SURFACE_TRANSFORM_ROTATE_270_BIT_KHR: u32 = 0x8;
    VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR: u32 = 0x1;
    VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR: u32 = 0x2;
    VK_COMPOSITE_ALPHA_POST_MULTIPLIED_BIT_KHR: u32 = 0x4;
    VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR: u32 = 0x8;

    VK_IMAGE_ASPECT_COLOR_BIT: u32 = 0x1;
    VK_IMAGE_ASPECT_DEPTH_BIT: u32 = 0x2;
    VK_IMAGE_ASPECT_STENCIL_BIT: u32 = 0x4;

    VK_ATTACHMENT_LOAD_OP_LOAD: u32 = 0;
    VK_ATTACHMENT_LOAD_OP_CLEAR: u32 = 1;
    VK_ATTACHMENT_LOAD_OP_DONT_CARE: u32 = 2;
    VK_ATTACHMENT_STORE_OP_STORE: u32 = 0;
    VK_ATTACHMENT_STORE_OP_DONT_CARE: u32 = 1;

    VK_PIPELINE_BIND_POINT_GRAPHICS: u32 = 0;
    VK_SUBPASS_CONTENTS_INLINE: u32 = 0;
    VK_SUBPASS_EXTERNAL: u32 = !0;
    VK_ATTACHMENT_UNUSED: u32 = !0;
    VK_DEPENDENCY_BY_REGION_BIT: u32 = 0x1;

    VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT: u32 = 0x1;
    VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT: u32 = 0x80;
    VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT: u32 = 0x100;
    VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT: u32 = 0x200;
    VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT: u32 = 0x400;
    VK_PIPELINE_STAGE_TRANSFER_BIT: u32 = 0x1000;
    VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT: u32 = 0x2000;
    VK_PIPELINE_STAGE_HOST_BIT: u32 = 0x4000;

    VK_ACCESS_INPUT_ATTACHMENT_READ_BIT: u32 = 0x10;
    VK_ACCESS_SHADER_READ_BIT: u32 = 0x20;
    VK_ACCESS_COLOR_ATTACHMENT_READ_BIT: u32 = 0x80;
    VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT: u32 = 0x100;
    VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_READ_BIT: u32 = 0x200;
    VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT: u32 = 0x400;
    VK_ACCESS_TRANSFER_READ_BIT: u32 = 0x800;
    VK_ACCESS_TRANSFER_WRITE_BIT: u32 = 0x1000;
    VK_ACCESS_HOST_READ_BIT: u32 = 0x2000;
    VK_ACCESS_MEMORY_READ_BIT: u32 = 0x8000;
    VK_QUEUE_FAMILY_IGNORED: u32 = !0;

    VK_SHADER_STAGE_VERTEX_BIT: u32 = 0x1;
    VK_SHADER_STAGE_FRAGMENT_BIT: u32 = 0x10;

    VK_PIPELINE_CREATE_CAPTURE_STATISTICS_BIT_KHR: u32 = 0x40;
    VK_PIPELINE_EXECUTABLE_STATISTIC_FORMAT_BOOL32_KHR: u32 = 0;
    VK_PIPELINE_EXECUTABLE_STATISTIC_FORMAT_INT64_KHR: u32 = 1;
    VK_PIPELINE_EXECUTABLE_STATISTIC_FORMAT_UINT64_KHR: u32 = 2;
    VK_PIPELINE_EXECUTABLE_STATISTIC_FORMAT_FLOAT64_KHR: u32 = 3;

    VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST: u32 = 3;
    VK_POLYGON_MODE_FILL: u32 = 0;
    VK_CULL_MODE_NONE: u32 = 0;
    VK_CULL_MODE_BACK_BIT: u32 = 0x2;
    VK_FRONT_FACE_COUNTER_CLOCKWISE: u32 = 0;
    VK_FRONT_FACE_CLOCKWISE: u32 = 1;
    VK_INDEX_TYPE_UINT16: u32 = 0;

    VK_COMPARE_OP_GREATER: u32 = 4;
    VK_COMPARE_OP_NOT_EQUAL: u32 = 5;
    VK_COMPARE_OP_GREATER_OR_EQUAL: u32 = 6;
    VK_COMPARE_OP_ALWAYS: u32 = 7;
    VK_STENCIL_OP_KEEP: u32 = 0;
    VK_STENCIL_OP_REPLACE: u32 = 2;
    VK_STENCIL_OP_INCREMENT_AND_WRAP: u32 = 6;
    VK_STENCIL_OP_DECREMENT_AND_WRAP: u32 = 7;

    VK_BLEND_FACTOR_ONE: u32 = 1;
    VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA: u32 = 7;
    VK_BLEND_OP_ADD: u32 = 0;
    VK_BLEND_OP_MAX: u32 = 4;

    VK_COLOR_COMPONENT_R_BIT: u32 = 0x1;
    VK_COLOR_COMPONENT_G_BIT: u32 = 0x2;
    VK_COLOR_COMPONENT_B_BIT: u32 = 0x4;
    VK_COLOR_COMPONENT_A_BIT: u32 = 0x8;

    VK_DYNAMIC_STATE_VIEWPORT: u32 = 0;
    VK_DYNAMIC_STATE_SCISSOR: u32 = 1;

    VK_BUFFER_USAGE_TRANSFER_SRC_BIT: u32 = 0x1;
    VK_BUFFER_USAGE_TRANSFER_DST_BIT: u32 = 0x2;
    VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT: u32 = 0x10;
    VK_BUFFER_USAGE_STORAGE_BUFFER_BIT: u32 = 0x20;
    VK_BUFFER_USAGE_INDEX_BUFFER_BIT: u32 = 0x40;
    VK_BUFFER_USAGE_VERTEX_BUFFER_BIT: u32 = 0x80;

    VK_FILTER_NEAREST: u32 = 0;
    VK_FILTER_LINEAR: u32 = 1;
    VK_SAMPLER_MIPMAP_MODE_LINEAR: u32 = 1;
    VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE: u32 = 2;

    VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER: u32 = 1;
    VK_DESCRIPTOR_TYPE_STORAGE_BUFFER: u32 = 7;
    VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC: u32 = 8;
    VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT: u32 = 10;

    VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT: u32 = 0x2;
    VK_COMMAND_BUFFER_LEVEL_PRIMARY: u32 = 0;
    VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT: u32 = 0x1;

    VK_MAX_PHYSICAL_DEVICE_NAME_SIZE: u32 = 256;
    VK_MAX_EXTENSION_NAME_SIZE: u32 = 256;
    VK_UUID_SIZE: u32 = 16;
    VK_MAX_MEMORY_TYPES: u32 = 32;
    VK_MAX_MEMORY_HEAPS: u32 = 16;
    VK_WHOLE_SIZE: u64 = !0;
    VK_TRUE: u32 = 1;
    VK_FALSE: u32 = 0;
}

vk_structs! {
    struct VkExtent2D { width: u32, height: u32 }
    struct VkExtent3D { width: u32, height: u32, depth: u32 }
    struct VkOffset2D { x: i32, y: i32 }
    struct VkOffset3D { x: i32, y: i32, z: i32 }
    struct VkRect2D { offset: VkOffset2D, extent: VkExtent2D }
    struct VkViewport { x: f32, y: f32, width: f32, height: f32, minDepth: f32, maxDepth: f32 }

    struct VkApplicationInfo = VK_STRUCTURE_TYPE_APPLICATION_INFO {
        sType: u32, pNext: *const c_void, pApplicationName: *const c_char, applicationVersion: u32,
        pEngineName: *const c_char, engineVersion: u32, apiVersion: u32,
    }
    struct VkInstanceCreateInfo = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, pApplicationInfo: *const VkApplicationInfo,
        enabledLayerCount: u32, ppEnabledLayerNames: *const *const c_char,
        enabledExtensionCount: u32, ppEnabledExtensionNames: *const *const c_char,
    }
    struct VkExtensionProperties { extensionName: [c_char; 256], specVersion: u32 }

    // Only the limits the engine asks for are named; the remainder is opaque padding of
    // the exact C size (checked by the ABI test through the enclosing struct).
    struct VkPhysicalDeviceLimits {
        maxImageDimension1D: u32,
        maxImageDimension2D: u32,
        _a: [u32; 5],
        maxStorageBufferRange: u32,
        maxPushConstantsSize: u32,
        maxMemoryAllocationCount: u32,
        _b: [u32; 60],
        maxViewportDimensions: [u32; 2],
        _c: [u32; 19],
        maxFramebufferWidth: u32,
        maxFramebufferHeight: u32,
        _d: [u32; 12],
        timestampComputeAndGraphics: VkBool32,
        timestampPeriod: f32,
        _e: [u32; 12],
        // u64: the structure holds VkDeviceSize fields, so it is 8-aligned.
        _f: [u64; 3],
    }
    struct VkPhysicalDeviceSparseProperties {
        residencyStandard2DBlockShape: VkBool32, residencyStandard2DMultisampleBlockShape: VkBool32,
        residencyStandard3DBlockShape: VkBool32, residencyAlignedMipSize: VkBool32,
        residencyNonResidentStrict: VkBool32,
    }
    struct VkPhysicalDeviceProperties {
        apiVersion: u32, driverVersion: u32, vendorID: u32, deviceID: u32, deviceType: u32,
        deviceName: [c_char; 256], pipelineCacheUUID: [u8; 16],
        limits: VkPhysicalDeviceLimits, sparseProperties: VkPhysicalDeviceSparseProperties,
    }
    struct VkQueueFamilyProperties {
        queueFlags: VkFlags, queueCount: u32, timestampValidBits: u32, minImageTransferGranularity: VkExtent3D,
    }
    struct VkMemoryType { propertyFlags: VkFlags, heapIndex: u32 }
    struct VkMemoryHeap { size: VkDeviceSize, flags: VkFlags }
    struct VkPhysicalDeviceMemoryProperties {
        memoryTypeCount: u32, memoryTypes: [VkMemoryType; 32], memoryHeapCount: u32, memoryHeaps: [VkMemoryHeap; 16],
    }
    struct VkFormatProperties { linearTilingFeatures: VkFlags, optimalTilingFeatures: VkFlags, bufferFeatures: VkFlags }
    struct VkImageFormatProperties {
        maxExtent: VkExtent3D, maxMipLevels: u32, maxArrayLayers: u32, sampleCounts: VkFlags, maxResourceSize: VkDeviceSize,
    }

    struct VkDeviceQueueCreateInfo = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, queueFamilyIndex: u32, queueCount: u32,
        pQueuePriorities: *const f32,
    }
    struct VkDeviceCreateInfo = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags,
        queueCreateInfoCount: u32, pQueueCreateInfos: *const VkDeviceQueueCreateInfo,
        enabledLayerCount: u32, ppEnabledLayerNames: *const *const c_char,
        enabledExtensionCount: u32, ppEnabledExtensionNames: *const *const c_char,
        pEnabledFeatures: *const VkPhysicalDeviceFeatures,
    }

    struct VkMemoryRequirements { size: VkDeviceSize, alignment: VkDeviceSize, memoryTypeBits: u32 }
    struct VkMemoryAllocateInfo = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO {
        sType: u32, pNext: *const c_void, allocationSize: VkDeviceSize, memoryTypeIndex: u32,
    }

    struct VkImageCreateInfo = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, imageType: u32, format: u32, extent: VkExtent3D,
        mipLevels: u32, arrayLayers: u32, samples: u32, tiling: u32, usage: VkFlags, sharingMode: u32,
        queueFamilyIndexCount: u32, pQueueFamilyIndices: *const u32, initialLayout: u32,
    }
    struct VkComponentMapping { r: u32, g: u32, b: u32, a: u32 }
    struct VkImageSubresourceRange {
        aspectMask: VkFlags, baseMipLevel: u32, levelCount: u32, baseArrayLayer: u32, layerCount: u32,
    }
    struct VkImageViewCreateInfo = VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, image: VkImage, viewType: u32, format: u32,
        components: VkComponentMapping, subresourceRange: VkImageSubresourceRange,
    }
    struct VkSamplerCreateInfo = VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, magFilter: u32, minFilter: u32, mipmapMode: u32,
        addressModeU: u32, addressModeV: u32, addressModeW: u32, mipLodBias: f32, anisotropyEnable: VkBool32,
        maxAnisotropy: f32, compareEnable: VkBool32, compareOp: u32, minLod: f32, maxLod: f32, borderColor: u32,
        unnormalizedCoordinates: VkBool32,
    }
    struct VkBufferCreateInfo = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, size: VkDeviceSize, usage: VkFlags, sharingMode: u32,
        queueFamilyIndexCount: u32, pQueueFamilyIndices: *const u32,
    }

    struct VkAttachmentDescription {
        flags: VkFlags, format: u32, samples: u32, loadOp: u32, storeOp: u32, stencilLoadOp: u32,
        stencilStoreOp: u32, initialLayout: u32, finalLayout: u32,
    }
    struct VkAttachmentReference { attachment: u32, layout: u32 }
    struct VkSubpassDescription {
        flags: VkFlags, pipelineBindPoint: u32,
        inputAttachmentCount: u32, pInputAttachments: *const VkAttachmentReference,
        colorAttachmentCount: u32, pColorAttachments: *const VkAttachmentReference,
        pResolveAttachments: *const VkAttachmentReference,
        pDepthStencilAttachment: *const VkAttachmentReference,
        preserveAttachmentCount: u32, pPreserveAttachments: *const u32,
    }
    struct VkSubpassDependency {
        srcSubpass: u32, dstSubpass: u32, srcStageMask: VkFlags, dstStageMask: VkFlags,
        srcAccessMask: VkFlags, dstAccessMask: VkFlags, dependencyFlags: VkFlags,
    }
    struct VkRenderPassCreateInfo = VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags,
        attachmentCount: u32, pAttachments: *const VkAttachmentDescription,
        subpassCount: u32, pSubpasses: *const VkSubpassDescription,
        dependencyCount: u32, pDependencies: *const VkSubpassDependency,
    }
    struct VkFramebufferCreateInfo = VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, renderPass: VkRenderPass,
        attachmentCount: u32, pAttachments: *const VkImageView, width: u32, height: u32, layers: u32,
    }

    struct VkShaderModuleCreateInfo = VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, codeSize: usize, pCode: *const u32,
    }
    struct VkDescriptorSetLayoutBinding {
        binding: u32, descriptorType: u32, descriptorCount: u32, stageFlags: VkFlags, pImmutableSamplers: *const VkSampler,
    }
    struct VkDescriptorSetLayoutCreateInfo = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags,
        bindingCount: u32, pBindings: *const VkDescriptorSetLayoutBinding,
    }
    struct VkDescriptorPoolSize { r#type: u32, descriptorCount: u32 }
    struct VkDescriptorPoolCreateInfo = VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, maxSets: u32,
        poolSizeCount: u32, pPoolSizes: *const VkDescriptorPoolSize,
    }
    struct VkDescriptorSetAllocateInfo = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO {
        sType: u32, pNext: *const c_void, descriptorPool: VkDescriptorPool,
        descriptorSetCount: u32, pSetLayouts: *const VkDescriptorSetLayout,
    }
    struct VkDescriptorImageInfo { sampler: VkSampler, imageView: VkImageView, imageLayout: u32 }
    struct VkDescriptorBufferInfo { buffer: VkBuffer, offset: VkDeviceSize, range: VkDeviceSize }
    struct VkWriteDescriptorSet = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET {
        sType: u32, pNext: *const c_void, dstSet: VkDescriptorSet, dstBinding: u32, dstArrayElement: u32,
        descriptorCount: u32, descriptorType: u32, pImageInfo: *const VkDescriptorImageInfo,
        pBufferInfo: *const VkDescriptorBufferInfo, pTexelBufferView: *const VkBufferView,
    }

    struct VkPushConstantRange { stageFlags: VkFlags, offset: u32, size: u32 }
    struct VkPipelineLayoutCreateInfo = VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags,
        setLayoutCount: u32, pSetLayouts: *const VkDescriptorSetLayout,
        pushConstantRangeCount: u32, pPushConstantRanges: *const VkPushConstantRange,
    }
    struct VkPipelineShaderStageCreateInfo = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, stage: u32, module: VkShaderModule,
        pName: *const c_char, pSpecializationInfo: *const VkSpecializationInfo,
    }
    struct VkPipelineVertexInputStateCreateInfo = VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags,
        vertexBindingDescriptionCount: u32, pVertexBindingDescriptions: *const VkVertexInputBindingDescription,
        vertexAttributeDescriptionCount: u32, pVertexAttributeDescriptions: *const VkVertexInputAttributeDescription,
    }
    struct VkPipelineInputAssemblyStateCreateInfo = VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, topology: u32, primitiveRestartEnable: VkBool32,
    }
    struct VkPipelineViewportStateCreateInfo = VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags,
        viewportCount: u32, pViewports: *const VkViewport, scissorCount: u32, pScissors: *const VkRect2D,
    }
    struct VkPipelineRasterizationStateCreateInfo = VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, depthClampEnable: VkBool32,
        rasterizerDiscardEnable: VkBool32, polygonMode: u32, cullMode: VkFlags, frontFace: u32,
        depthBiasEnable: VkBool32, depthBiasConstantFactor: f32, depthBiasClamp: f32,
        depthBiasSlopeFactor: f32, lineWidth: f32,
    }
    struct VkPipelineMultisampleStateCreateInfo = VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, rasterizationSamples: u32,
        sampleShadingEnable: VkBool32, minSampleShading: f32, pSampleMask: *const u32,
        alphaToCoverageEnable: VkBool32, alphaToOneEnable: VkBool32,
    }
    struct VkStencilOpState {
        failOp: u32, passOp: u32, depthFailOp: u32, compareOp: u32, compareMask: u32, writeMask: u32, reference: u32,
    }
    struct VkPipelineDepthStencilStateCreateInfo = VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, depthTestEnable: VkBool32, depthWriteEnable: VkBool32,
        depthCompareOp: u32, depthBoundsTestEnable: VkBool32, stencilTestEnable: VkBool32,
        front: VkStencilOpState, back: VkStencilOpState, minDepthBounds: f32, maxDepthBounds: f32,
    }
    struct VkPipelineColorBlendAttachmentState {
        blendEnable: VkBool32, srcColorBlendFactor: u32, dstColorBlendFactor: u32, colorBlendOp: u32,
        srcAlphaBlendFactor: u32, dstAlphaBlendFactor: u32, alphaBlendOp: u32, colorWriteMask: VkFlags,
    }
    struct VkPipelineColorBlendStateCreateInfo = VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, logicOpEnable: VkBool32, logicOp: u32,
        attachmentCount: u32, pAttachments: *const VkPipelineColorBlendAttachmentState, blendConstants: [f32; 4],
    }
    struct VkPipelineDynamicStateCreateInfo = VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, dynamicStateCount: u32, pDynamicStates: *const VkDynamicState,
    }
    struct VkGraphicsPipelineCreateInfo = VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags,
        stageCount: u32, pStages: *const VkPipelineShaderStageCreateInfo,
        pVertexInputState: *const VkPipelineVertexInputStateCreateInfo,
        pInputAssemblyState: *const VkPipelineInputAssemblyStateCreateInfo,
        pTessellationState: *const VkPipelineTessellationStateCreateInfo,
        pViewportState: *const VkPipelineViewportStateCreateInfo,
        pRasterizationState: *const VkPipelineRasterizationStateCreateInfo,
        pMultisampleState: *const VkPipelineMultisampleStateCreateInfo,
        pDepthStencilState: *const VkPipelineDepthStencilStateCreateInfo,
        pColorBlendState: *const VkPipelineColorBlendStateCreateInfo,
        pDynamicState: *const VkPipelineDynamicStateCreateInfo,
        layout: VkPipelineLayout, renderPass: VkRenderPass, subpass: u32,
        basePipelineHandle: VkPipeline, basePipelineIndex: i32,
    }

    struct VkCommandPoolCreateInfo = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, queueFamilyIndex: u32,
    }
    struct VkCommandBufferAllocateInfo = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO {
        sType: u32, pNext: *const c_void, commandPool: VkCommandPool, level: u32, commandBufferCount: u32,
    }
    struct VkCommandBufferBeginInfo = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, pInheritanceInfo: *const VkCommandBufferInheritanceInfo,
    }
    struct VkClearDepthStencilValue { depth: f32, stencil: u32 }
    struct VkRenderPassBeginInfo = VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO {
        sType: u32, pNext: *const c_void, renderPass: VkRenderPass, framebuffer: VkFramebuffer,
        renderArea: VkRect2D, clearValueCount: u32, pClearValues: *const VkClearValue,
    }
    struct VkImageSubresourceLayers { aspectMask: VkFlags, mipLevel: u32, baseArrayLayer: u32, layerCount: u32 }
    struct VkBufferImageCopy {
        bufferOffset: VkDeviceSize, bufferRowLength: u32, bufferImageHeight: u32,
        imageSubresource: VkImageSubresourceLayers, imageOffset: VkOffset3D, imageExtent: VkExtent3D,
    }
    struct VkSubmitInfo = VK_STRUCTURE_TYPE_SUBMIT_INFO {
        sType: u32, pNext: *const c_void, waitSemaphoreCount: u32, pWaitSemaphores: *const VkSemaphore,
        pWaitDstStageMask: *const VkFlags, commandBufferCount: u32, pCommandBuffers: *const VkCommandBuffer,
        signalSemaphoreCount: u32, pSignalSemaphores: *const VkSemaphore,
    }
    struct VkFenceCreateInfo = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags,
    }
    struct VkQueryPoolCreateInfo = VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags, queryType: u32, queryCount: u32, pipelineStatistics: VkFlags,
    }
    struct VkSemaphoreCreateInfo = VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO {
        sType: u32, pNext: *const c_void, flags: VkFlags,
    }
    struct VkMemoryBarrier = VK_STRUCTURE_TYPE_MEMORY_BARRIER {
        sType: u32, pNext: *const c_void, srcAccessMask: VkFlags, dstAccessMask: VkFlags,
    }
    struct VkBufferMemoryBarrier = VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER {
        sType: u32, pNext: *const c_void, srcAccessMask: VkFlags, dstAccessMask: VkFlags,
        srcQueueFamilyIndex: u32, dstQueueFamilyIndex: u32, buffer: VkBuffer, offset: VkDeviceSize, size: VkDeviceSize,
    }
    struct VkImageMemoryBarrier = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER {
        sType: u32, pNext: *const c_void, srcAccessMask: VkFlags, dstAccessMask: VkFlags, oldLayout: u32, newLayout: u32,
        srcQueueFamilyIndex: u32, dstQueueFamilyIndex: u32, image: VkImage, subresourceRange: VkImageSubresourceRange,
    }

    // --- VK_KHR_surface, VK_KHR_swapchain and the platform surfaces ---
    struct VkSurfaceCapabilitiesKHR {
        minImageCount: u32, maxImageCount: u32, currentExtent: VkExtent2D, minImageExtent: VkExtent2D,
        maxImageExtent: VkExtent2D, maxImageArrayLayers: u32, supportedTransforms: VkFlags, currentTransform: u32,
        supportedCompositeAlpha: VkFlags, supportedUsageFlags: VkFlags,
    }
    struct VkSurfaceFormatKHR { format: u32, colorSpace: u32 }
    struct VkSwapchainCreateInfoKHR = VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR {
        sType: u32, pNext: *const c_void, flags: VkFlags, surface: VkSurfaceKHR, minImageCount: u32, imageFormat: u32,
        imageColorSpace: u32, imageExtent: VkExtent2D, imageArrayLayers: u32, imageUsage: VkFlags, imageSharingMode: u32,
        queueFamilyIndexCount: u32, pQueueFamilyIndices: *const u32, preTransform: u32, compositeAlpha: u32,
        presentMode: u32, clipped: VkBool32, oldSwapchain: VkSwapchainKHR,
    }
    struct VkPresentInfoKHR = VK_STRUCTURE_TYPE_PRESENT_INFO_KHR {
        sType: u32, pNext: *const c_void, waitSemaphoreCount: u32, pWaitSemaphores: *const VkSemaphore,
        swapchainCount: u32, pSwapchains: *const VkSwapchainKHR, pImageIndices: *const u32, pResults: *mut VkResult,
    }
    struct VkHeadlessSurfaceCreateInfoEXT = VK_STRUCTURE_TYPE_HEADLESS_SURFACE_CREATE_INFO_EXT {
        sType: u32, pNext: *const c_void, flags: VkFlags,
    }
    // `pLayer` is a `CAMetalLayer*`, `window` an `ANativeWindow*`.
    struct VkMetalSurfaceCreateInfoEXT = VK_STRUCTURE_TYPE_METAL_SURFACE_CREATE_INFO_EXT {
        sType: u32, pNext: *const c_void, flags: VkFlags, pLayer: *const c_void,
    }
    struct VkAndroidSurfaceCreateInfoKHR = VK_STRUCTURE_TYPE_ANDROID_SURFACE_CREATE_INFO_KHR {
        sType: u32, pNext: *const c_void, flags: VkFlags, window: *mut ANativeWindow,
    }

    // --- VK_GOOGLE_display_timing ---
    struct VkPresentTimeGOOGLE { presentID: u32, desiredPresentTime: u64 }
    struct VkPresentTimesInfoGOOGLE = VK_STRUCTURE_TYPE_PRESENT_TIMES_INFO_GOOGLE {
        sType: u32, pNext: *const c_void, swapchainCount: u32, pTimes: *const VkPresentTimeGOOGLE,
    }
    struct VkPastPresentationTimingGOOGLE {
        presentID: u32, desiredPresentTime: u64, actualPresentTime: u64, earliestPresentTime: u64, presentMargin: u64,
    }

    // --- VK_KHR_pipeline_executable_properties: only the tests' tools ask for it (`trace::costs`) ---
    struct VkPhysicalDevicePipelineExecutablePropertiesFeaturesKHR
        = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PIPELINE_EXECUTABLE_PROPERTIES_FEATURES_KHR {
        sType: u32, pNext: *mut c_void, pipelineExecutableInfo: VkBool32,
    }
    struct VkPipelineInfoKHR = VK_STRUCTURE_TYPE_PIPELINE_INFO_KHR {
        sType: u32, pNext: *const c_void, pipeline: VkPipeline,
    }
    struct VkPipelineExecutablePropertiesKHR = VK_STRUCTURE_TYPE_PIPELINE_EXECUTABLE_PROPERTIES_KHR {
        sType: u32, pNext: *mut c_void, stages: VkFlags, name: [c_char; 256], description: [c_char; 256], subgroupSize: u32,
    }
    struct VkPipelineExecutableInfoKHR = VK_STRUCTURE_TYPE_PIPELINE_EXECUTABLE_INFO_KHR {
        sType: u32, pNext: *const c_void, pipeline: VkPipeline, executableIndex: u32,
    }
    struct VkPipelineExecutableStatisticKHR = VK_STRUCTURE_TYPE_PIPELINE_EXECUTABLE_STATISTIC_KHR {
        sType: u32, pNext: *mut c_void, name: [c_char; 256], description: [c_char; 256], format: u32,
        value: VkPipelineExecutableStatisticValueKHR,
    }
}

/// `VkClearValue`: a union of a colour (as four floats) and depth/stencil.
#[repr(C)]
#[derive(Clone, Copy)]
pub union VkClearValue {
    pub color: [f32; 4],
    pub depthStencil: VkClearDepthStencilValue,
}

/// `VkPipelineExecutableStatisticValueKHR`: one number, of the kind that `format` beside it says.
#[repr(C)]
#[derive(Clone, Copy)]
pub union VkPipelineExecutableStatisticValueKHR {
    pub b32: VkBool32,
    pub i64: i64,
    pub u64: u64,
    pub f64: f64,
}

/// `PFN_vkVoidFunction`: an untyped command pointer, kept as a data pointer
/// until it is transmuted to its real type.
pub type PFN_vkVoidFunction = *const c_void;

/// `PFN_vkGetInstanceProcAddr`.
pub type GetInstanceProcAddr = unsafe extern "system" fn(VkInstance, *const c_char) -> PFN_vkVoidFunction;

macro_rules! vk_fns {
    (@tramp $T:ident, $i:tt, $a:ty) => { $crate::trace::t1::<$T, $i, _, _> };
    (@tramp $T:ident, $i:tt, $a:ty, $b:ty) => { $crate::trace::t2::<$T, $i, _, _, _> };
    (@tramp $T:ident, $i:tt, $a:ty, $b:ty, $c:ty) => { $crate::trace::t3::<$T, $i, _, _, _, _> };
    (@tramp $T:ident, $i:tt, $a:ty, $b:ty, $c:ty, $d:ty) => { $crate::trace::t4::<$T, $i, _, _, _, _, _> };
    (@tramp $T:ident, $i:tt, $a:ty, $b:ty, $c:ty, $d:ty, $e:ty) => { $crate::trace::t5::<$T, $i, _, _, _, _, _, _> };
    (@tramp $T:ident, $i:tt, $a:ty, $b:ty, $c:ty, $d:ty, $e:ty, $f:ty) => { $crate::trace::t6::<$T, $i, _, _, _, _, _, _, _> };
    (@tramp $T:ident, $i:tt, $a:ty, $b:ty, $c:ty, $d:ty, $e:ty, $f:ty, $g:ty) => { $crate::trace::t7::<$T, $i, _, _, _, _, _, _, _, _> };
    (@tramp $T:ident, $i:tt, $a:ty, $b:ty, $c:ty, $d:ty, $e:ty, $f:ty, $g:ty, $h:ty) => {
        $crate::trace::t8::<$T, $i, _, _, _, _, _, _, _, _, _>
    };
    (@tramp $T:ident, $i:tt, $a:ty, $b:ty, $c:ty, $d:ty, $e:ty, $f:ty, $g:ty, $h:ty, $j:ty) => {
        $crate::trace::t9::<$T, $i, _, _, _, _, _, _, _, _, _, _>
    };
    (@tramp $T:ident, $i:tt, $a:ty, $b:ty, $c:ty, $d:ty, $e:ty, $f:ty, $g:ty, $h:ty, $j:ty, $k:ty) => {
        $crate::trace::t10::<$T, $i, _, _, _, _, _, _, _, _, _, _, _>
    };
    ($(#[$doc:meta])* $table:ident { $( $sym:ident : fn( $($arg:ty),* $(,)? ) $(-> $ret:ty)? ; )* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy)]
        pub struct $table { $( pub $sym: unsafe extern "system" fn($($arg),*) $(-> $ret)? ,)* }
        impl $table {
            /// Resolves every entry through `get`; fails with the name of the
            /// first missing symbol.
            ///
            /// # Safety
            /// `get` must return, for each name, either null or a pointer to
            /// the Vulkan command of that name.
            pub unsafe fn load(mut get: impl FnMut(*const c_char) -> *const c_void) -> Result<Self, &'static str> {
                Ok(Self { $( $sym: {
                    let p = get(concat!(stringify!($sym), "\0").as_ptr() as *const c_char);
                    if p.is_null() { return Err(stringify!($sym)); }
                    // SAFETY: per the contract above `p` is this command.
                    unsafe { core::mem::transmute::<*const c_void, unsafe extern "system" fn($($arg),*) $(-> $ret)?>(p) }
                }, )* })
            }
            /// `(name, arguments, return type)` of every entry, as written here.
            #[cfg(feature = "abi-table")]
            pub fn signatures() -> Vec<(&'static str, &'static str, &'static str)> {
                vec![ $( (stringify!($sym), stringify!($($arg),*), stringify!($($ret)?)), )* ]
            }
            /// The same table with every command wrapped in a call counter
            /// (see [`trace`](crate::trace)). Call it once per loaded table.
            ///
            /// # Safety
            /// Every entry is the driver's command of that name.
            #[cfg(feature = "trace")]
            #[must_use]
            pub unsafe fn traced(self) -> Self {
                #[allow(dead_code, clippy::enum_variant_names)]
                #[repr(usize)]
                enum Index { $($sym),* }
                // SAFETY: per the contract above; the index is the entry's.
                $( unsafe { $crate::trace::install::<$table>(Index::$sym as usize, self.$sym as *mut c_void) }; )*
                Self { $( $sym: vk_fns!(@tramp $table, { Index::$sym as usize }, $($arg),*), )* }
            }
        }
        #[cfg(feature = "trace")]
        impl $crate::trace::Table for $table {
            const NAMES: &'static [&'static str] = &[$(stringify!($sym)),*];
            fn slots() -> (
                &'static [core::sync::atomic::AtomicPtr<c_void>],
                &'static [core::sync::atomic::AtomicU64],
            ) {
                use core::sync::atomic::{AtomicPtr, AtomicU64};
                const N: usize = [$(stringify!($sym)),*].len();
                static REAL: [AtomicPtr<c_void>; N] = [const { AtomicPtr::new(core::ptr::null_mut()) }; N];
                static HITS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
                (&REAL, &HITS)
            }
        }
    };
}

type Alloc = *const c_void; // VkAllocationCallbacks*: always null here.

vk_fns! {
    /// The one symbol looked up by name in the library itself.
    LoaderFns {
        vkGetInstanceProcAddr: fn(VkInstance, *const c_char) -> PFN_vkVoidFunction;
    }
}

vk_fns! {
    /// What a driver exports instead (`vk_icd.h`).
    DriverFns {
        vk_icdGetInstanceProcAddr: fn(VkInstance, *const c_char) -> PFN_vkVoidFunction;
    }
}

vk_fns! {
    /// The first call into a driver: agrees on a version of the interface
    /// between loader and driver. Old drivers lack it.
    NegotiateFns {
        vk_icdNegotiateLoaderICDInterfaceVersion: fn(*mut u32) -> VkResult;
    }
}

vk_fns! {
    /// Commands resolved with a null instance.
    GlobalFns {
        vkCreateInstance: fn(*const VkInstanceCreateInfo, Alloc, *mut VkInstance) -> VkResult;
        vkEnumerateInstanceExtensionProperties: fn(*const c_char, *mut u32, *mut VkExtensionProperties) -> VkResult;
    }
}

vk_fns! {
    /// Vulkan 1.1 and later. A 1.0 implementation lacks it.
    VersionFns {
        vkEnumerateInstanceVersion: fn(*mut u32) -> VkResult;
    }
}

vk_fns! {
    /// Resolved before everything else of an instance, so that an instance
    /// whose other commands turn out to be missing can still be destroyed.
    InstanceUnwindFns {
        vkDestroyInstance: fn(VkInstance, Alloc);
    }
}

vk_fns! {
    /// The same for a device.
    DeviceUnwindFns {
        vkDestroyDevice: fn(VkDevice, Alloc);
    }
}

vk_fns! {
    /// Instance-level commands.
    InstanceFns {
        vkDestroyInstance: fn(VkInstance, Alloc);
        vkEnumeratePhysicalDevices: fn(VkInstance, *mut u32, *mut VkPhysicalDevice) -> VkResult;
        vkGetPhysicalDeviceProperties: fn(VkPhysicalDevice, *mut VkPhysicalDeviceProperties);
        vkGetPhysicalDeviceQueueFamilyProperties: fn(VkPhysicalDevice, *mut u32, *mut VkQueueFamilyProperties);
        vkGetPhysicalDeviceMemoryProperties: fn(VkPhysicalDevice, *mut VkPhysicalDeviceMemoryProperties);
        vkGetPhysicalDeviceFormatProperties: fn(VkPhysicalDevice, u32, *mut VkFormatProperties);
        vkGetPhysicalDeviceImageFormatProperties: fn(VkPhysicalDevice, u32, u32, u32, VkFlags, VkFlags, *mut VkImageFormatProperties) -> VkResult;
        vkEnumerateDeviceExtensionProperties: fn(VkPhysicalDevice, *const c_char, *mut u32, *mut VkExtensionProperties) -> VkResult;
        vkCreateDevice: fn(VkPhysicalDevice, *const VkDeviceCreateInfo, Alloc, *mut VkDevice) -> VkResult;
        vkGetDeviceProcAddr: fn(VkDevice, *const c_char) -> PFN_vkVoidFunction;
    }
}

vk_fns! {
    /// Timestamp queries (device-level). Loaded only when GPU timing is on.
    TimingFns {
        vkCreateQueryPool: fn(VkDevice, *const VkQueryPoolCreateInfo, Alloc, *mut VkQueryPool) -> VkResult;
        vkDestroyQueryPool: fn(VkDevice, VkQueryPool, Alloc);
        vkCmdResetQueryPool: fn(VkCommandBuffer, VkQueryPool, u32, u32);
        vkCmdWriteTimestamp: fn(VkCommandBuffer, u32, VkQueryPool, u32);
        vkGetQueryPoolResults: fn(VkDevice, VkQueryPool, u32, u32, usize, *mut c_void, VkDeviceSize, VkFlags) -> VkResult;
    }
}

vk_fns! {
    /// What the layers of the map need and the globe alone does not
    /// (device-level). Loaded only while a layer is on.
    LayerFns {
        vkCreateDescriptorSetLayout: fn(VkDevice, *const VkDescriptorSetLayoutCreateInfo, Alloc, *mut VkDescriptorSetLayout) -> VkResult;
        vkDestroyDescriptorSetLayout: fn(VkDevice, VkDescriptorSetLayout, Alloc);
        vkCreateDescriptorPool: fn(VkDevice, *const VkDescriptorPoolCreateInfo, Alloc, *mut VkDescriptorPool) -> VkResult;
        vkDestroyDescriptorPool: fn(VkDevice, VkDescriptorPool, Alloc);
        vkAllocateDescriptorSets: fn(VkDevice, *const VkDescriptorSetAllocateInfo, *mut VkDescriptorSet) -> VkResult;
        vkUpdateDescriptorSets: fn(VkDevice, u32, *const VkWriteDescriptorSet, u32, *const VkCopyDescriptorSet);
        vkCmdBindDescriptorSets: fn(VkCommandBuffer, u32, VkPipelineLayout, u32, u32, *const VkDescriptorSet, u32, *const u32);
        vkCmdNextSubpass: fn(VkCommandBuffer, u32);
        vkCmdBindIndexBuffer: fn(VkCommandBuffer, VkBuffer, VkDeviceSize, u32);
        vkCmdDrawIndexed: fn(VkCommandBuffer, u32, u32, u32, i32, u32);
    }
}

vk_fns! {
    /// What images need that shaders read between their texels (device-level). Loaded with the
    /// first one.
    SamplerFns {
        vkCreateSampler: fn(VkDevice, *const VkSamplerCreateInfo, Alloc, *mut VkSampler) -> VkResult;
        vkDestroySampler: fn(VkDevice, VkSampler, Alloc);
        vkCmdCopyBufferToImage: fn(VkCommandBuffer, VkBuffer, VkImage, u32, u32, *const VkBufferImageCopy);
    }
}

vk_fns! {
    /// `VK_KHR_pipeline_executable_properties` (device-level): what the driver's compiler
    /// says about the programs it made. The engine never asks. The tests' tools do
    /// (`trace::costs`).
    CostFns {
        vkGetPipelineExecutablePropertiesKHR: fn(VkDevice, *const VkPipelineInfoKHR, *mut u32, *mut VkPipelineExecutablePropertiesKHR) -> VkResult;
        vkGetPipelineExecutableStatisticsKHR: fn(VkDevice, *const VkPipelineExecutableInfoKHR, *mut u32, *mut VkPipelineExecutableStatisticKHR) -> VkResult;
    }
}

vk_fns! {
    /// `VK_KHR_surface` (instance-level). Loaded only when presentation is on.
    SurfaceFns {
        vkDestroySurfaceKHR: fn(VkInstance, VkSurfaceKHR, Alloc);
        vkGetPhysicalDeviceSurfaceSupportKHR: fn(VkPhysicalDevice, u32, VkSurfaceKHR, *mut VkBool32) -> VkResult;
        vkGetPhysicalDeviceSurfaceCapabilitiesKHR: fn(VkPhysicalDevice, VkSurfaceKHR, *mut VkSurfaceCapabilitiesKHR) -> VkResult;
        vkGetPhysicalDeviceSurfaceFormatsKHR: fn(VkPhysicalDevice, VkSurfaceKHR, *mut u32, *mut VkSurfaceFormatKHR) -> VkResult;
        vkGetPhysicalDeviceSurfacePresentModesKHR: fn(VkPhysicalDevice, VkSurfaceKHR, *mut u32, *mut u32) -> VkResult;
    }
}

vk_fns! {
    /// `VK_EXT_headless_surface`: a surface without a window (tests, servers).
    HeadlessSurfaceFns {
        vkCreateHeadlessSurfaceEXT: fn(VkInstance, *const VkHeadlessSurfaceCreateInfoEXT, Alloc, *mut VkSurfaceKHR) -> VkResult;
    }
}

vk_fns! {
    /// `VK_EXT_metal_surface`: macOS and iOS.
    MetalSurfaceFns {
        vkCreateMetalSurfaceEXT: fn(VkInstance, *const VkMetalSurfaceCreateInfoEXT, Alloc, *mut VkSurfaceKHR) -> VkResult;
    }
}

vk_fns! {
    /// `VK_KHR_android_surface`.
    AndroidSurfaceFns {
        vkCreateAndroidSurfaceKHR: fn(VkInstance, *const VkAndroidSurfaceCreateInfoKHR, Alloc, *mut VkSurfaceKHR) -> VkResult;
    }
}

vk_fns! {
    /// `VK_KHR_swapchain` (device-level). Loaded only when presentation is on.
    SwapchainFns {
        vkCreateSwapchainKHR: fn(VkDevice, *const VkSwapchainCreateInfoKHR, Alloc, *mut VkSwapchainKHR) -> VkResult;
        vkDestroySwapchainKHR: fn(VkDevice, VkSwapchainKHR, Alloc);
        vkGetSwapchainImagesKHR: fn(VkDevice, VkSwapchainKHR, *mut u32, *mut VkImage) -> VkResult;
        vkAcquireNextImageKHR: fn(VkDevice, VkSwapchainKHR, u64, VkSemaphore, VkFence, *mut u32) -> VkResult;
        vkQueuePresentKHR: fn(VkQueue, *const VkPresentInfoKHR) -> VkResult;
    }
}

vk_fns! {
    /// `VK_GOOGLE_display_timing`: what a display tells of pictures that it has shown.
    DisplayTimingFns {
        vkGetPastPresentationTimingGOOGLE: fn(VkDevice, VkSwapchainKHR, *mut u32, *mut VkPastPresentationTimingGOOGLE) -> VkResult;
    }
}

vk_fns! {
    /// Device-level commands (resolved per device: no loader trampoline).
    DeviceFns {
        vkDestroyDevice: fn(VkDevice, Alloc);
        vkGetDeviceQueue: fn(VkDevice, u32, u32, *mut VkQueue);
        vkDeviceWaitIdle: fn(VkDevice) -> VkResult;
        vkAllocateMemory: fn(VkDevice, *const VkMemoryAllocateInfo, Alloc, *mut VkDeviceMemory) -> VkResult;
        vkFreeMemory: fn(VkDevice, VkDeviceMemory, Alloc);
        vkMapMemory: fn(VkDevice, VkDeviceMemory, VkDeviceSize, VkDeviceSize, VkFlags, *mut *mut c_void) -> VkResult;
        vkUnmapMemory: fn(VkDevice, VkDeviceMemory);
        vkCreateImage: fn(VkDevice, *const VkImageCreateInfo, Alloc, *mut VkImage) -> VkResult;
        vkDestroyImage: fn(VkDevice, VkImage, Alloc);
        vkGetImageMemoryRequirements: fn(VkDevice, VkImage, *mut VkMemoryRequirements);
        vkBindImageMemory: fn(VkDevice, VkImage, VkDeviceMemory, VkDeviceSize) -> VkResult;
        vkCreateImageView: fn(VkDevice, *const VkImageViewCreateInfo, Alloc, *mut VkImageView) -> VkResult;
        vkDestroyImageView: fn(VkDevice, VkImageView, Alloc);
        vkCreateBuffer: fn(VkDevice, *const VkBufferCreateInfo, Alloc, *mut VkBuffer) -> VkResult;
        vkDestroyBuffer: fn(VkDevice, VkBuffer, Alloc);
        vkGetBufferMemoryRequirements: fn(VkDevice, VkBuffer, *mut VkMemoryRequirements);
        vkBindBufferMemory: fn(VkDevice, VkBuffer, VkDeviceMemory, VkDeviceSize) -> VkResult;
        vkCreateRenderPass: fn(VkDevice, *const VkRenderPassCreateInfo, Alloc, *mut VkRenderPass) -> VkResult;
        vkDestroyRenderPass: fn(VkDevice, VkRenderPass, Alloc);
        vkCreateFramebuffer: fn(VkDevice, *const VkFramebufferCreateInfo, Alloc, *mut VkFramebuffer) -> VkResult;
        vkDestroyFramebuffer: fn(VkDevice, VkFramebuffer, Alloc);
        vkCreateShaderModule: fn(VkDevice, *const VkShaderModuleCreateInfo, Alloc, *mut VkShaderModule) -> VkResult;
        vkDestroyShaderModule: fn(VkDevice, VkShaderModule, Alloc);
        vkCreatePipelineLayout: fn(VkDevice, *const VkPipelineLayoutCreateInfo, Alloc, *mut VkPipelineLayout) -> VkResult;
        vkDestroyPipelineLayout: fn(VkDevice, VkPipelineLayout, Alloc);
        vkCreateGraphicsPipelines: fn(VkDevice, VkPipelineCache, u32, *const VkGraphicsPipelineCreateInfo, Alloc, *mut VkPipeline) -> VkResult;
        vkDestroyPipeline: fn(VkDevice, VkPipeline, Alloc);
        vkCreateCommandPool: fn(VkDevice, *const VkCommandPoolCreateInfo, Alloc, *mut VkCommandPool) -> VkResult;
        vkDestroyCommandPool: fn(VkDevice, VkCommandPool, Alloc);
        vkAllocateCommandBuffers: fn(VkDevice, *const VkCommandBufferAllocateInfo, *mut VkCommandBuffer) -> VkResult;
        vkBeginCommandBuffer: fn(VkCommandBuffer, *const VkCommandBufferBeginInfo) -> VkResult;
        vkEndCommandBuffer: fn(VkCommandBuffer) -> VkResult;
        vkCmdBeginRenderPass: fn(VkCommandBuffer, *const VkRenderPassBeginInfo, u32);
        vkCmdEndRenderPass: fn(VkCommandBuffer);
        vkCmdBindPipeline: fn(VkCommandBuffer, u32, VkPipeline);
        vkCmdSetViewport: fn(VkCommandBuffer, u32, u32, *const VkViewport);
        vkCmdSetScissor: fn(VkCommandBuffer, u32, u32, *const VkRect2D);
        vkCmdPushConstants: fn(VkCommandBuffer, VkPipelineLayout, VkFlags, u32, u32, *const c_void);
        vkCmdDraw: fn(VkCommandBuffer, u32, u32, u32, u32);
        vkCmdCopyImageToBuffer: fn(VkCommandBuffer, VkImage, u32, VkBuffer, u32, *const VkBufferImageCopy);
        vkCreateFence: fn(VkDevice, *const VkFenceCreateInfo, Alloc, *mut VkFence) -> VkResult;
        vkDestroyFence: fn(VkDevice, VkFence, Alloc);
        vkWaitForFences: fn(VkDevice, u32, *const VkFence, VkBool32, u64) -> VkResult;
        vkResetFences: fn(VkDevice, u32, *const VkFence) -> VkResult;
        vkQueueSubmit: fn(VkQueue, u32, *const VkSubmitInfo, VkFence) -> VkResult;
        vkCreateSemaphore: fn(VkDevice, *const VkSemaphoreCreateInfo, Alloc, *mut VkSemaphore) -> VkResult;
        vkDestroySemaphore: fn(VkDevice, VkSemaphore, Alloc);
        vkCmdPipelineBarrier: fn(
            VkCommandBuffer, VkFlags, VkFlags, VkFlags,
            u32, *const VkMemoryBarrier, u32, *const VkBufferMemoryBarrier, u32, *const VkImageMemoryBarrier,
        );
    }
}
