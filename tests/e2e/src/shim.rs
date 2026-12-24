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
    /// Not one either. It does not wait to be called: its code runs as soon as somebody opens it, and
    /// says so ([`STRANGER`]).
    Stranger,
    /// Has no clock for the GPU, and a name that would clear a terminal and turn a line around.
    Clockless,
    /// Says what programs cost, as Mesa's drivers for phones do, with numbers of its own
    /// ([`numbers_of`], [`TELLING`]).
    Telling,
}

/// What [`Shim::Stranger`] says.
pub const STRANGER: &str = "a stranger's code runs here";

/// The numbers that [`Shim::Telling`] gives for a program follow from its words, so that whoever knows
/// these knows those. This is where they begin.
pub fn numbers_of(program: &[u32]) -> u64 {
    let hash = program.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, word| (hash ^ u64::from(*word)).wrapping_mul(0x100_0000_01b3));
    1_000_000 + hash % 900_000 * 1_000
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

/// What some of them do that others do not.
const OTHERS: &str = r#"
/// The system calls this when the library is opened, before `dlopen` returns.
#[cfg(stranger)]
#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(not(target_vendor = "apple"), unsafe(link_section = ".init_array"))]
static AT_ONCE: extern "C" fn() = {
    extern "C" fn says_so() {
        eprintln!("{}", env!("STRANGER"));
    }
    says_so
};

#[cfg(clockless)]
mod clockless {
    use super::*;
    use std::sync::atomic::AtomicPtr;

    static INSTANCE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    unsafe fn driver(name: &CStr) -> *const c_void {
        unsafe { real(INSTANCE.load(Ordering::Relaxed), name.as_ptr()) }
    }

    unsafe extern "C" fn properties(physical: *mut c_void, out: *mut u8) {
        const NAME: &str = "\u{1b}[2JGPU\u{202e}made up\0";
        unsafe {
            std::mem::transmute::<_, unsafe extern "C" fn(*mut c_void, *mut u8)>(driver(c"vkGetPhysicalDeviceProperties"))(physical, out);
            out.add(20).copy_from_nonoverlapping(NAME.as_ptr(), NAME.len());
        }
    }

    unsafe extern "C" fn families(physical: *mut c_void, count: *mut u32, out: *mut [u32; 6]) {
        type Ask = unsafe extern "C" fn(*mut c_void, *mut u32, *mut [u32; 6]);
        unsafe {
            std::mem::transmute::<_, Ask>(driver(c"vkGetPhysicalDeviceQueueFamilyProperties"))(physical, count, out);
            for n in (0..*count as usize).filter(|_| !out.is_null()) {
                (*out.add(n))[2] = 0; // so many bits of a time count
            }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn vk_icdGetInstanceProcAddr(instance: *mut c_void, name: *const c_char) -> *const c_void {
        if !instance.is_null() {
            INSTANCE.store(instance, Ordering::Relaxed);
        }
        match unsafe { CStr::from_ptr(name) }.to_bytes() {
            b"vkGetPhysicalDeviceProperties" => properties as *const c_void,
            b"vkGetPhysicalDeviceQueueFamilyProperties" => families as *const c_void,
            _ => unsafe { real(instance, name) },
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn vk_icdNegotiateLoaderICDInterfaceVersion(version: *mut u32) -> i32 {
        unsafe { negotiate(version) }
    }
}
"#;

/// The rest of a driver that says what programs cost. It has an extension more than the real driver, holds
/// callers to its rules, and hears of every program and pipeline. What the real driver would not understand
/// stays here. It is told in the environment how to behave:
///
/// - `PLAYS`: `bifrost`, `valhall` (both Mali) or `adreno`: whose names it has for its numbers. Without this it
///   has none, and no extension for them.
/// - `BIFROST_MESA_DEBUG=noidvs`: it makes one part of a vertex program, and not two (as Mesa's does).
/// - `GOES_DOWN_AT`: it aborts when it is to make a pipeline of a program that has one of these numbers, if it
///   is to make two parts of vertex programs.
/// - `REFUSES`: it answers that it cannot make one of a program with one of these, in either way.
const TELLING: &str = r#"
#[cfg(telling)]
mod telling {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicPtr;

    const EXTENSION: &CStr = c"VK_KHR_pipeline_executable_properties";

    /// Whoever breaks a rule of the extension would not hear of it from most drivers.
    fn expect(rule: bool, what: &str) {
        if !rule {
            eprintln!("the made-up driver: {what}");
            std::process::abort();
        }
    }

    static INSTANCE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    /// Whether the device was made with the extension.
    static TELLS: AtomicBool = AtomicBool::new(false);
    /// Modules, and the number of each one's program.
    static MODULES: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
    /// Pipelines that were made with the flag, and the stage and number of each of their programs.
    static PIPELINES: Mutex<Vec<(u64, Vec<(u32, u64)>)>> = Mutex::new(Vec::new());

    unsafe fn driver(name: &CStr) -> *const c_void {
        unsafe { real(INSTANCE.load(Ordering::Relaxed), name.as_ptr()) }
    }

    pub unsafe fn command(instance: *mut c_void, name: &CStr) -> *const c_void {
        if !instance.is_null() {
            INSTANCE.store(instance, Ordering::Relaxed);
        }
        match name.to_bytes() {
            b"vkGetPhysicalDeviceProperties" => properties as *const c_void,
            b"vkEnumerateDeviceExtensionProperties" => extensions as *const c_void,
            b"vkCreateDevice" => create_device as *const c_void,
            b"vkGetDeviceProcAddr" => device_command as *const c_void,
            _ => std::ptr::null(),
        }
    }

    unsafe extern "C" fn device_command(device: *mut c_void, name: *const c_char) -> *const c_void {
        let tells = TELLS.load(Ordering::Relaxed);
        unsafe {
            match CStr::from_ptr(name).to_bytes() {
                b"vkCreateShaderModule" => create_module as *const c_void,
                b"vkCreateGraphicsPipelines" => create_pipelines as *const c_void,
                b"vkGetPipelineExecutablePropertiesKHR" if tells => executables as *const c_void,
                b"vkGetPipelineExecutableStatisticsKHR" if tells => statistics as *const c_void,
                _ => std::mem::transmute::<_, Get>(driver(c"vkGetDeviceProcAddr"))(device, name),
            }
        }
    }

    unsafe extern "C" fn properties(physical: *mut c_void, out: *mut u8) {
        // Drivers do that, and so does the validation layer.
        println!("the made-up driver: a word that nobody has asked for");
        unsafe {
            std::mem::transmute::<_, unsafe extern "C" fn(*mut c_void, *mut u8)>(driver(c"vkGetPhysicalDeviceProperties"))(physical, out);
            out.add(4).cast::<u32>().write(25 << 22 | 2 << 12 | 8);
            text(out.add(20), "Made-up GPU");
        }
    }

    /// Writes 256 characters.
    unsafe fn text(to: *mut u8, text: &str) {
        unsafe {
            to.write_bytes(0, 256);
            to.copy_from_nonoverlapping(text.as_ptr(), text.len());
        }
    }

    /// Hands over a list as Vulkan does.
    unsafe fn hand_over<T: Copy>(list: &[T], count: *mut u32, out: *mut T) -> i32 {
        unsafe {
            if !out.is_null() {
                expect(*count as usize >= list.len(), "no room for a list");
                out.copy_from_nonoverlapping(list.as_ptr(), list.len());
            }
            *count = list.len() as u32;
        }
        0
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Extension([u8; 256], u32);

    unsafe extern "C" fn extensions(physical: *mut c_void, layer: *const c_char, count: *mut u32, out: *mut Extension) -> i32 {
        type Ask = unsafe extern "C" fn(*mut c_void, *const c_char, *mut u32, *mut Extension) -> i32;
        unsafe {
            let ask = std::mem::transmute::<_, Ask>(driver(c"vkEnumerateDeviceExtensionProperties"));
            let mut n = 0;
            expect(ask(physical, layer, &mut n, std::ptr::null_mut()) == 0, "the real driver has no extensions");
            let mut all = vec![Extension([0; 256], 1); n as usize + 1];
            text(all[n as usize].0.as_mut_ptr(), EXTENSION.to_str().unwrap());
            expect(ask(physical, layer, &mut n, all.as_mut_ptr()) == 0, "the real driver has no extensions");
            hand_over(if plays().is_empty() { &all[..n as usize] } else { &all }, count, out)
        }
    }

    #[repr(C)]
    struct Feature {
        kind: u32,
        next: *const Feature,
        on: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Device {
        kind: u32,
        next: *const Feature,
        flags: u32,
        queues: u32,
        of_queues: *const c_void,
        layers: u32,
        of_layers: *const c_void,
        extensions: u32,
        names: *const *const c_char,
        features: *const c_void,
    }

    unsafe extern "C" fn create_device(physical: *mut c_void, info: *const Device, alloc: *const c_void, out: *mut *mut c_void) -> i32 {
        type Create = unsafe extern "C" fn(*mut c_void, *const Device, *const c_void, *mut *mut c_void) -> i32;
        unsafe {
            let mut info = *info;
            let mut names: Vec<_> = (0..info.extensions as usize).map(|i| *info.names.add(i)).collect();
            names.retain(|name| CStr::from_ptr(*name) != EXTENSION);
            let asked = names.len() != info.extensions as usize;
            let feature = info.next.as_ref().filter(|first| first.kind == 1000269000);
            expect(asked == feature.is_some_and(|feature| feature.on == 1), "the extension and its feature belong together");
            if let Some(feature) = feature {
                info.next = feature.next;
            }
            (info.extensions, info.names) = (names.len() as u32, names.as_ptr());
            TELLS.store(asked, Ordering::Relaxed);
            std::mem::transmute::<_, Create>(driver(c"vkCreateDevice"))(physical, &info, alloc, out)
        }
    }

    #[repr(C)]
    struct Module {
        kind: u32,
        next: *const c_void,
        flags: u32,
        bytes: usize,
        code: *const u32,
    }

    unsafe extern "C" fn create_module(device: *mut c_void, info: *const Module, alloc: *const c_void, out: *mut u64) -> i32 {
        type Create = unsafe extern "C" fn(*mut c_void, *const Module, *const c_void, *mut u64) -> i32;
        unsafe {
            let create = std::mem::transmute::<_, Create>(device_real(device, c"vkCreateShaderModule"));
            let result = create(device, info, alloc, out);
            let words = std::slice::from_raw_parts((*info).code, (*info).bytes / 4);
            let hash = words.iter().fold(0xcbf29ce484222325u64, |hash, word| (hash ^ *word as u64).wrapping_mul(0x100000001b3));
            let modules = &mut *MODULES.lock().unwrap();
            modules.retain(|(module, _)| *module != *out);
            modules.push((*out, 1_000_000 + hash % 900_000 * 1_000));
            result
        }
    }

    unsafe fn device_real(device: *mut c_void, name: &CStr) -> *const c_void {
        unsafe { std::mem::transmute::<_, Get>(driver(c"vkGetDeviceProcAddr"))(device, name.as_ptr()) }
    }

    #[repr(C)]
    struct Stage {
        kind: u32,
        next: *const c_void,
        flags: u32,
        stage: u32,
        module: u64,
        name: *const c_char,
        settings: *const c_void,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Pipeline {
        kind: u32,
        next: *const c_void,
        flags: u32,
        stages: u32,
        programs: *const Stage,
        rest: [u64; 14],
    }
    /// `VK_PIPELINE_CREATE_CAPTURE_STATISTICS_BIT_KHR`
    const CAPTURE: u32 = 0x40;

    /// Whether a vertex program stays whole.
    fn whole() -> bool {
        std::env::var("BIFROST_MESA_DEBUG").is_ok_and(|v| v == "noidvs")
    }

    unsafe extern "C" fn create_pipelines(
        device: *mut c_void,
        cache: u64,
        count: u32,
        infos: *const Pipeline,
        alloc: *const c_void,
        out: *mut u64,
    ) -> i32 {
        type Create = unsafe extern "C" fn(*mut c_void, u64, u32, *const Pipeline, *const c_void, *mut u64) -> i32;
        let is = |what: &str, number: u64| std::env::var(what).is_ok_and(|all| all.split(',').any(|one| one.parse() == Ok(number)));
        unsafe {
            for i in 0..count as usize {
                let mut info = *infos.add(i);
                let capture = info.flags & CAPTURE != 0;
                expect(!capture || TELLS.load(Ordering::Relaxed), "the flag belongs to an extension that nobody asked for");
                info.flags &= !CAPTURE;
                let number = |module: u64| MODULES.lock().unwrap().iter().find(|known| known.0 == module).unwrap().1;
                let stages = std::slice::from_raw_parts(info.programs, info.stages as usize);
                let programs: Vec<(u32, u64)> = stages.iter().map(|stage| (stage.stage, number(stage.module))).collect();
                if !whole() && programs.iter().any(|(_, number)| is("GOES_DOWN_AT", *number)) {
                    std::process::abort();
                }
                if programs.iter().any(|(_, number)| is("REFUSES", *number)) {
                    return -13; // VK_ERROR_UNKNOWN
                }
                let create = std::mem::transmute::<_, Create>(device_real(device, c"vkCreateGraphicsPipelines"));
                let result = create(device, cache, 1, &info, alloc, out.add(i));
                if result != 0 {
                    return result;
                }
                let pipelines = &mut *PIPELINES.lock().unwrap();
                pipelines.retain(|(pipeline, _)| *pipeline != *out.add(i));
                if capture {
                    pipelines.push((*out.add(i), programs));
                }
            }
        }
        0
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Of {
        kind: u32,
        next: *const c_void,
        pipeline: u64,
        index: u32,
    }

    /// What there is of a pipeline: the stage, a name, and where the numbers of it begin. These GPUs have two
    /// programs for a vertex program, one of them for places only.
    fn parts(of: &Of) -> Vec<(u32, &'static str, u64)> {
        let pipelines = PIPELINES.lock().unwrap();
        let known = pipelines.iter().find(|(pipeline, _)| *pipeline == of.pipeline);
        expect(known.is_some(), "a pipeline of which nothing was kept");
        let names = |stage| match (stage, plays() == "adreno") {
            (1, false) if whole() => &["vertex"][..],
            (1, false) => &["vertex", "varying"],
            (1, true) => &["VS", "Binning VS"],
            (_, false) => &["fragment"],
            (_, true) => &["FS"],
        };
        let mut parts = Vec::new();
        for (stage, number) in &known.unwrap().1 {
            parts.extend(names(*stage).iter().zip(0..).map(|(name, i)| (*stage, *name, number + 100 * i)));
        }
        // Where a pipeline has no program for pixels, Adreno's driver makes one of its own.
        if plays() == "adreno" && parts.iter().all(|(stage, ..)| *stage == 1) {
            parts.push((16, "FS", known.unwrap().1[0].1 + 200));
        }
        parts
    }

    fn plays() -> String {
        std::env::var("PLAYS").unwrap_or_default()
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Executable {
        kind: u32,
        next: *mut c_void,
        stages: u32,
        name: [u8; 256],
        description: [u8; 256],
        subgroup: u32,
    }

    unsafe extern "C" fn executables(_: *mut c_void, of: *const Of, count: *mut u32, out: *mut Executable) -> i32 {
        unsafe {
            expect((*of).kind == 1000269001, "a question without its type");
            let parts = parts(&*of);
            for (i, (stages, name, _)) in parts.iter().enumerate().filter(|_| !out.is_null()) {
                let to = &mut *out.add(i);
                expect(to.kind == 1000269002 && to.next.is_null(), "room without its type");
                (to.stages, to.subgroup) = (*stages, 16);
                text(to.name.as_mut_ptr(), name);
                text(to.description.as_mut_ptr(), &format!("{name} shader"));
            }
            *count = parts.len() as u32;
        }
        0
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Statistic {
        kind: u32,
        next: *mut c_void,
        name: [u8; 256],
        description: [u8; 256],
        format: u32,
        value: u64,
    }

    const BIFROST: &[&str] = &[
        "Instructions", "Tuples", "Clauses", "~Cycles", "~Arithmetic", "~Texture", "~Load/store", "~Varying", "Preloads", "Threads",
        "Code size", "Loops", "Spills", "Fills",
    ];
    const VALHALL: &[&str] = &[
        "Instructions", "~Cycles", "~FMA", "~CVT", "~SFU", "~Varying", "~Texture", "~Load/store", "Code size", "Threads", "Loops", "Spills",
        "Fills",
    ];
    const ADRENO: &[&str] = &[
        "Max Waves Per Core", "Instruction Count", "Code size", "NOPs Count", "MOV Count", "COV Count", "Registers used",
        "Half-registers used", "Last interpolation instruction", "Last helper instruction", "Instructions with SS sync bit",
        "Instructions with SY sync bit", "Estimated cycles stalled on SS", "Estimated cycles stalled on SY", "cat0 instructions",
        "cat1 instructions", "cat2 instructions", "cat3 instructions", "cat4 instructions", "cat5 instructions", "cat6 instructions",
        "cat7 instructions", "STP Count", "LDP Count", "Preamble Instruction Count", "?Early preamble",
    ];

    /// Every number is another one: where those of the part begin, and which one it is. `~`: with a fraction,
    /// a quarter. `?`: yes or no.
    unsafe extern "C" fn statistics(_: *mut c_void, of: *const Of, count: *mut u32, out: *mut Statistic) -> i32 {
        unsafe {
            expect((*of).kind == 1000269003, "a question without its type");
            let (_, _, first) = parts(&*of)[(*of).index as usize];
            let names = match plays().as_str() {
                "adreno" => ADRENO,
                "valhall" => VALHALL,
                _ => BIFROST,
            };
            for (i, name) in names.iter().enumerate().filter(|_| !out.is_null()) {
                let to = &mut *out.add(i);
                expect(to.kind == 1000269004 && to.next.is_null(), "room without its type");
                let number = first + i as u64;
                (to.format, to.value) = match name.as_bytes()[0] {
                    b'~' => (3, (number as f64 + 0.25).to_bits()),
                    b'?' => (0, 1),
                    _ => (2, number),
                };
                let name = name.trim_start_matches(['~', '?']);
                text(to.name.as_mut_ptr(), name);
                let words = names == ADRENO && name == "Code size";
                let what = if words { "Total number of dwords in the final generated shader executable." } else { name };
                text(to.description.as_mut_ptr(), what);
            }
            *count = names.len() as u32;
        }
        0
    }
}

#[cfg(telling)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vk_icdNegotiateLoaderICDInterfaceVersion(version: *mut u32) -> i32 {
    unsafe { negotiate(version) }
}

#[cfg(telling)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vk_icdGetInstanceProcAddr(instance: *mut c_void, name: *const c_char) -> *const c_void {
    unsafe {
        let mine = telling::command(instance, CStr::from_ptr(name));
        if mine.is_null() { real(instance, name) } else { mine }
    }
}
"#;

/// Compiles the stand-in in front of the driver at `real` and returns where it
/// is. Every call makes a new file: a library is opened once per process.
pub fn build(shim: Shim, real: &str) -> PathBuf {
    let dir = crate::source::artefacts(&format!("shims-{}", std::process::id()));
    let source = dir.join(format!("{shim:?}.rs"));
    std::fs::write(&source, format!("{SOURCE}{OTHERS}{TELLING}")).expect("write the stand-in");
    let out = dir.join(format!("lib{shim:?}.{}", if cfg!(target_os = "macos") { "dylib" } else { "so" }));
    let kind = match shim {
        Shim::Loader => "loader",
        Shim::Driver5 => "five",
        Shim::Driver7 => "seven",
        Shim::OldDriver => "old",
        Shim::Refusing => "refusing",
        Shim::Unrelated => "unrelated",
        Shim::Stranger => "stranger",
        Shim::Clockless => "clockless",
        Shim::Telling => "telling",
    };
    let made = Command::new("rustc")
        .args(["--edition=2024", "--crate-type=cdylib", "--crate-name=shim", "-Awarnings", "--cfg", kind, "-o"])
        .arg(&out)
        .arg(&source)
        .env("REAL_DRIVER", real)
        .env("STRANGER", STRANGER)
        .output()
        .expect("start rustc");
    assert!(made.status.success(), "{shim:?}: {}", String::from_utf8_lossy(&made.stderr));
    out
}
