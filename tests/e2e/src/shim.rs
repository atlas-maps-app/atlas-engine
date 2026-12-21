//! Stand-ins for Vulkan libraries that are not on the development machine: a
//! loader, old and new kinds of driver, one that refuses. Each is a tiny
//! library, compiled when a test asks for it, that behaves in the one respect
//! under test like the thing it stands for and passes everything else on to
//! the driver the tests run on.

use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shim {
    /// Exports the loader's entry point and nothing else.
    Loader,
    /// Exports the negotiation, wants it to be the first call, and knows the
    /// interface up to version 5.
    Driver5,
    /// Knows version 7: the negotiation is found through the driver's own
    /// function only, as that version allows. Wants it to be the first call.
    Driver7,
    /// From before there was a negotiation.
    OldDriver,
    /// Does not work with any version offered.
    Refusing,
    /// Not a Vulkan library.
    Unrelated,
}

const SOURCE: &str = r#"
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}
type Get = unsafe extern "C" fn(*mut c_void, *const c_char) -> *const c_void;
static AGREED: AtomicBool = AtomicBool::new(cfg!(any(old, loader)));

#[allow(dead_code)]
unsafe fn real(instance: *mut c_void, name: *const c_char) -> *const c_void {
    unsafe {
        let driver = dlopen(concat!(env!("REAL_DRIVER"), "\0").as_ptr().cast(), 2);
        assert!(!driver.is_null(), "the real driver is gone");
        let mut get = dlsym(driver, c"vk_icdGetInstanceProcAddr".as_ptr());
        if get.is_null() {
            get = dlsym(driver, c"vkGetInstanceProcAddr".as_ptr());
        }
        // The real driver wants to be asked as well: SwiftShader creates no
        // instance for a caller that has not negotiated.
        static ASKED: std::sync::Once = std::sync::Once::new();
        ASKED.call_once(|| {
            let ask = dlsym(driver, c"vk_icdNegotiateLoaderICDInterfaceVersion".as_ptr());
            if !ask.is_null() {
                let ask = std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut u32) -> i32>(ask);
                assert_eq!(ask(&mut 7), 0, "the real driver refuses");
            }
        });
        std::mem::transmute::<*mut c_void, Get>(get)(instance, name)
    }
}

#[allow(dead_code)]
unsafe extern "C" fn negotiate(version: *mut u32) -> i32 {
    if cfg!(refusing) {
        return -9; // VK_ERROR_INCOMPATIBLE_DRIVER
    }
    let mine = if cfg!(five) { 5 } else { 7 };
    unsafe { *version = (*version).min(mine) };
    AGREED.store(true, Ordering::Relaxed);
    0
}

#[cfg(loader)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vkGetInstanceProcAddr(instance: *mut c_void, name: *const c_char) -> *const c_void {
    unsafe { real(instance, name) }
}

#[cfg(any(five, seven, old, refusing))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vk_icdGetInstanceProcAddr(instance: *mut c_void, name: *const c_char) -> *const c_void {
    unsafe {
        if CStr::from_ptr(name) == c"vk_icdNegotiateLoaderICDInterfaceVersion" {
            if cfg!(seven) {
                return negotiate as unsafe extern "C" fn(*mut u32) -> i32 as *const c_void;
            }
            return std::ptr::null(); // exported, or not there at all
        }
        // Without the agreement there is no Vulkan here.
        if AGREED.load(Ordering::Relaxed) { real(instance, name) } else { std::ptr::null() }
    }
}

#[cfg(any(five, refusing))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vk_icdNegotiateLoaderICDInterfaceVersion(version: *mut u32) -> i32 {
    unsafe { negotiate(version) }
}
"#;

/// Compiles the stand-in in front of the driver at `real` and returns where it
/// is. Every call makes a new file: a library is opened once per process.
pub fn build(shim: Shim, real: &str, directory: &str) -> PathBuf {
    let dir = PathBuf::from(directory).join(format!("shims-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("make a directory for the stand-ins");
    let source = dir.join(format!("{shim:?}.rs"));
    std::fs::write(&source, SOURCE).expect("write the stand-in");
    let out = dir.join(format!("lib{shim:?}.{}", if cfg!(target_os = "macos") { "dylib" } else { "so" }));
    let kind = match shim {
        Shim::Loader => "loader",
        Shim::Driver5 => "five",
        Shim::Driver7 => "seven",
        Shim::OldDriver => "old",
        Shim::Refusing => "refusing",
        Shim::Unrelated => "unrelated",
    };
    let made = Command::new("rustc")
        .args(["--edition=2024", "--crate-type=cdylib", "--crate-name=shim", "-Awarnings", "--cfg", kind, "-o"])
        .arg(&out)
        .arg(&source)
        .env("REAL_DRIVER", real)
        .output()
        .expect("start rustc");
    assert!(made.status.success(), "{shim:?}: {}", String::from_utf8_lossy(&made.stderr));
    out
}
