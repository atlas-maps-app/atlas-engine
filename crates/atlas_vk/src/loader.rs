//! Finds and opens a Vulkan implementation at run time.
//!
//! Nothing links against Vulkan at build time: the engine binary starts on a
//! machine without Vulkan and can report that cleanly.
//!
//! Two kinds of library can be opened:
//!
//! - a **driver** by itself, for example KosmicKrisp shipped inside the
//!   application. It is entered the way a Vulkan loader enters it: first the
//!   two agree on a version of the interface between them. No loader, no
//!   manifest, no search path, no layers;
//! - a **Vulkan loader**, which finds drivers by itself.

use crate::{DriverFns, GetInstanceProcAddr, LoaderFns, NegotiateFns, VK_SUCCESS, VkInstance, VkResult};
use core::ffi::{CStr, c_char, c_int, c_void};

// (A Mac has them where it has everything. Elsewhere they are in a library of their own, which nobody else
// here asks for.)
#[cfg_attr(not(target_vendor = "apple"), link(name = "dl"))]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
const RTLD_FLAGS: c_int = 0x2 | 0x4; // RTLD_NOW | RTLD_LOCAL
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
const RTLD_FLAGS: c_int = 0x2; // RTLD_NOW (RTLD_LOCAL is 0 on Linux/Android)

/// The newest version of the loader-driver interface this crate plays the
/// loader's part of. What each version asks of a loader is met: surfaces are
/// created by the driver (3 and later), no version of Vulkan is promised on
/// the driver's behalf (5), entry points are found through the driver's own
/// function (7).
const INTERFACE: u32 = 7;

/// What kind of library was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A Vulkan loader.
    Loader,
    /// A driver, with the version of the loader-driver interface agreed on
    /// (0: it does not negotiate).
    Driver { interface: u32 },
}

/// Why a library could not be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// No such library, or it cannot be loaded into this program.
    NotLoaded,
    /// It is neither a Vulkan loader nor a driver.
    NotVulkan,
    /// The driver does not work with this version of the interface.
    Refused(VkResult),
}

/// An opened Vulkan library. Never unloaded: drivers register process-wide
/// state and unloading them is a known source of crashes at exit.
#[derive(Clone, Copy)]
pub struct Library {
    pub get_instance_proc_addr: GetInstanceProcAddr,
    pub entry: Entry,
}

impl Library {
    /// Opens the library at `path` (any name `dlopen` accepts).
    pub fn open(path: &CStr) -> Result<Self, OpenError> {
        // SAFETY: `path` is NUL-terminated; dlopen has no other preconditions.
        let handle = unsafe { dlopen(path.as_ptr(), RTLD_FLAGS) };
        if handle.is_null() {
            return Err(OpenError::NotLoaded);
        }
        // SAFETY: `handle` is a live library handle and the names are
        // NUL-terminated. Each table is loaded with the symbols it is named
        // after, whose types were checked against the C headers.
        unsafe {
            let symbol = |name| dlsym(handle, name) as *const c_void;
            // Only a driver exports this one. Some export the loader's entry
            // point too, but that is no reason to skip the negotiation.
            if let Ok(driver) = DriverFns::load(symbol) {
                let gipa = driver.vk_icdGetInstanceProcAddr;
                // Exported up to version 6 of the interface; from version 7
                // on it is enough that the driver's own function finds it.
                let negotiate = NegotiateFns::load(symbol).or_else(|_| NegotiateFns::load(|name| gipa(VkInstance::NULL, name)));
                let interface = match negotiate {
                    Err(_) => 0,
                    Ok(f) => {
                        let mut version = INTERFACE;
                        match (f.vk_icdNegotiateLoaderICDInterfaceVersion)(&mut version) {
                            VK_SUCCESS => version.min(INTERFACE),
                            refused => return Err(OpenError::Refused(refused)),
                        }
                    }
                };
                return Ok(Self { get_instance_proc_addr: gipa, entry: Entry::Driver { interface } });
            }
            match LoaderFns::load(symbol) {
                Ok(f) => Ok(Self { get_instance_proc_addr: f.vkGetInstanceProcAddr, entry: Entry::Loader }),
                Err(_) => Err(OpenError::NotVulkan),
            }
        }
    }

    /// Opens the first candidate that can be used. When none can, says why
    /// the last one that exists could not.
    pub fn open_first(candidates: &[&CStr]) -> Result<Self, OpenError> {
        let mut why = OpenError::NotLoaded;
        for c in candidates {
            match Self::open(c) {
                Ok(library) => return Ok(library),
                Err(OpenError::NotLoaded) => {}
                Err(e) => why = e,
            }
        }
        Err(why)
    }
}

/// Whether the program at `executable`, which is a path, is part of an application bundle.
pub fn in_bundle(executable: &[u8]) -> bool {
    let names = executable.split(|c| *c == b'/').rev().filter(|name| !name.is_empty() && *name != b".");
    let mut folders = names.skip(1).filter(|name| *name != b"..");
    folders.next().is_some_and(|name| name == b"MacOS")
        && folders.next().is_some_and(|name| name == b"Contents")
        && folders.next().is_some_and(|name| name.len() > 4 && name.ends_with(b".app"))
}

/// Libraries inside the application bundle: the driver (`xtask bundle` puts
/// it there), then a loader.
#[cfg(target_os = "macos")]
const BUNDLED: [&CStr; 2] = [c"@executable_path/../Frameworks/libvulkan_driver.dylib", c"@executable_path/../Frameworks/libvulkan.1.dylib"];

/// Where to look when the application did not name a library.
///
/// A program inside an application bundle opens what is in its bundle and
/// nothing else, whatever is installed on the machine. A program outside one
/// (during development) looks for the system's.
///
/// On a Mac each of them is a whole path, in a folder of the system. For a bare name `dlopen` looks
/// in the current folder there, before it looks where the system has its libraries: `atlas`, started
/// in a folder of downloads, ran whatever had this name. And next to a program that somebody has
/// downloaded lie their other downloads, so it does not look there either. Elsewhere a bare name
/// is looked for in the system's folders only (`docs/parts/vk.md` says what can change that).
pub fn default_library_candidates(bundled: bool) -> &'static [&'static CStr] {
    #[cfg(target_os = "macos")]
    {
        if bundled {
            return &BUNDLED;
        }
        &[c"/usr/local/lib/libvulkan.1.dylib", c"/opt/homebrew/lib/libvulkan.1.dylib"]
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = bundled;
        &[c"libvulkan.so.1", c"libvulkan.so"]
    }
}
