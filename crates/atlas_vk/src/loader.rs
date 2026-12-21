//! Finds and opens a Vulkan implementation at run time.
//!
//! Nothing links against Vulkan at build time: the engine binary starts on a
//! machine without Vulkan and can report that cleanly.

use crate::{GetInstanceProcAddr, LoaderFns};
use core::ffi::{CStr, c_char, c_int, c_void};

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
const RTLD_FLAGS: c_int = 0x2 | 0x4; // RTLD_NOW | RTLD_LOCAL
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
const RTLD_FLAGS: c_int = 0x2; // RTLD_NOW (RTLD_LOCAL is 0 on Linux/Android)

/// An opened Vulkan library. Never unloaded: drivers register process-wide
/// state and unloading them is a known source of crashes at exit.
#[derive(Clone, Copy)]
pub struct Library {
    pub get_instance_proc_addr: GetInstanceProcAddr,
}

impl Library {
    /// Opens the library at `path` (any name `dlopen` accepts).
    ///
    /// Accepts both a Vulkan loader (`vkGetInstanceProcAddr`) and a bare
    /// driver (`vk_icdGetInstanceProcAddr`), so a driver bundled with the
    /// application works without a loader.
    pub fn open(path: &CStr) -> Option<Self> {
        // SAFETY: `path` is NUL-terminated; dlopen has no other preconditions.
        let handle = unsafe { dlopen(path.as_ptr(), RTLD_FLAGS) };
        if handle.is_null() {
            return None;
        }
        // SAFETY: `handle` is a live library handle and both names are
        // NUL-terminated. A loader exports `vkGetInstanceProcAddr`, a bare
        // driver `vk_icdGetInstanceProcAddr`; both have the same signature,
        // the one `LoaderFns` declares (checked against the C header).
        let fns = unsafe {
            LoaderFns::load(|name| {
                let sym = dlsym(handle, name);
                if sym.is_null() { dlsym(handle, c"vk_icdGetInstanceProcAddr".as_ptr()) as *const c_void } else { sym as *const c_void }
            })
        };
        fns.ok().map(|f| Self { get_instance_proc_addr: f.vkGetInstanceProcAddr })
    }

    /// Opens the first candidate that loads.
    pub fn open_first(candidates: &[&CStr]) -> Option<Self> {
        candidates.iter().find_map(|c| Self::open(c))
    }
}

/// Where to look when the application did not name a library: a copy bundled
/// with the application first, then the system's.
pub fn default_library_candidates() -> &'static [&'static CStr] {
    #[cfg(target_os = "macos")]
    {
        &[
            c"@executable_path/../Frameworks/libvulkan.1.dylib",
            c"@executable_path/libvulkan.1.dylib",
            c"libvulkan.1.dylib",
            c"libvulkan.dylib",
            c"/usr/local/lib/libvulkan.1.dylib",
            c"/opt/homebrew/lib/libvulkan.1.dylib",
        ]
    }
    #[cfg(not(target_os = "macos"))]
    {
        &[c"libvulkan.so.1", c"libvulkan.so"]
    }
}
