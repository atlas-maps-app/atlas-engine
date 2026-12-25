//! What Android's libraries offer to a program without Java, as far as a window needs it: the
//! activity, the loop of its main thread, input, the window, the files of the package, the
//! configuration, the log. Written by hand, under the names that the NDK's headers have.
//!
//! Nothing here is trusted to memory. `cargo run -p xtask -- abi` has the NDK's own C compiler
//! compare each function, field, callback and constant with the headers, for [`OLDEST`], and
//! writes down what it accepted (`abi/ndk.txt`). A test compares this file with that.
//!
//! Test builds put a stand-in for the system in the place of its functions (`android/stand_in.rs`).
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

#[cfg(feature = "abi-table")]
use alloc::{format, string::String, vec::Vec};
use core::ffi::{c_char, c_int, c_void};

/// The oldest Android that the program runs on, as an API level: 29 is Android 10. All that is
/// declared here as a function is there since then.
#[cfg(feature = "abi-table")]
pub const OLDEST: u32 = 29;

macro_rules! opaque {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[repr(C)]
        pub struct $name {
            _opaque: [u8; 0],
        }
    )*};
}
// Only ever pointed at.
opaque!(JavaVM, JNIEnv, ARect, ALooper, ANativeWindow, AInputQueue, AInputEvent, AAssetManager, AAsset, AConfiguration, AChoreographer);
pub type jobject = *mut c_void;

macro_rules! consts {
    ($( $(#[$doc:meta])* $name:ident: $t:ty = $value:expr; )*) => {
        $( $(#[$doc])* pub const $name: $t = $value; )*
        #[cfg(feature = "abi-table")]
        fn values(out: &mut Vec<String>) {
            $( out.push(format!("const {} {}", stringify!($name), $name as i64)); )*
        }
    };
}

macro_rules! structs {
    ($( $(#[$doc:meta])* struct $name:ident { $( $field:ident: $t:ty, )* } )*) => {
        $(
            $(#[$doc])*
            #[repr(C)]
            pub struct $name { $( pub $field: $t, )* }
        )*
        #[cfg(feature = "abi-table")]
        fn layouts(out: &mut Vec<String>) {
            use core::mem::{align_of, offset_of, size_of};
            $(
                out.push(format!("size {} {}", stringify!($name), size_of::<$name>()));
                out.push(format!("align {} {}", stringify!($name), align_of::<$name>()));
                $(
                    out.push(format!("off {}.{} {}", stringify!($name), stringify!($field), offset_of!($name, $field)));
                    out.push(format!("field {}.{} {}", stringify!($name), stringify!($field), plain(stringify!($t))));
                )*
            )*
        }
    };
}

/// Functions of the system. In a test build that has the stand-in, its functions of the same
/// names and types.
macro_rules! functions {
    ($library:ident: unsafe extern $abi:literal { $( $(#[$doc:meta])* fn $name:ident($($arg:ident: $t:ty),* $(,)?) $(-> $ret:ty)?; )* }) => {
        #[cfg(not(feature = "stand-in"))]
        unsafe extern $abi {
            $( $(#[$doc])* pub fn $name($($arg: $t),*) $(-> $ret)?; )*
        }
        #[cfg(feature = "stand-in")]
        pub use crate::android::stand_in::system::{$($name),*};
        #[cfg(feature = "stand-in")]
        const _: () = { $( let _: unsafe extern $abi fn($($t),*) $(-> $ret)? = $name; )* };

        #[cfg(feature = "abi-table")]
        fn $library(out: &mut Vec<String>) {
            $( out.push(signature("sig", stringify!($name), &[$(stringify!($t)),*], stringify!($($ret)?))); )*
        }
    };
}

/// Types of functions: of callbacks, and of functions that there are only `from` a later Android
/// on. Those are looked for when the program runs, under the name that their type has here.
macro_rules! function_types {
    ($kind:ident: $(
        $(#[$doc:meta])*
        type $name:ident $(from $level:literal)? = unsafe extern $abi:literal fn($($t:ty),* $(,)?) $(-> $ret:ty)?;
    )*) => {
        $( $(#[$doc])* pub type $name = unsafe extern $abi fn($($t),*) $(-> $ret)?; )*
        #[cfg(feature = "abi-table")]
        fn $kind(out: &mut Vec<String>) {
            $(
                let name = concat!(stringify!($name) $(, " ", $level)?);
                out.push(signature(stringify!($kind), name, &[$(stringify!($t)),*], stringify!($($ret)?)));
            )*
        }
    };
}

// --- native_activity.h

structs! {
    /// Made by the system for each activity, and gone when `onDestroy` has returned.
    struct ANativeActivity {
        callbacks: *mut ANativeActivityCallbacks,
        vm: *mut JavaVM,
        env: *mut JNIEnv,
        clazz: jobject,
        internalDataPath: *const c_char,
        externalDataPath: *const c_char,
        sdkVersion: i32,
        instance: *mut c_void,
        assetManager: *mut AAssetManager,
        obbPath: *const c_char,
    }

    /// What the system calls when something becomes of the activity, always on the main thread
    /// of the process. It leaves out what is null.
    struct ANativeActivityCallbacks {
        onStart: Option<unsafe extern "C" fn(*mut ANativeActivity)>,
        onResume: Option<unsafe extern "C" fn(*mut ANativeActivity)>,
        onSaveInstanceState: Option<unsafe extern "C" fn(*mut ANativeActivity, *mut usize) -> *mut c_void>,
        onPause: Option<unsafe extern "C" fn(*mut ANativeActivity)>,
        onStop: Option<unsafe extern "C" fn(*mut ANativeActivity)>,
        onDestroy: Option<unsafe extern "C" fn(*mut ANativeActivity)>,
        onWindowFocusChanged: Option<unsafe extern "C" fn(*mut ANativeActivity, c_int)>,
        onNativeWindowCreated: Option<unsafe extern "C" fn(*mut ANativeActivity, *mut ANativeWindow)>,
        onNativeWindowResized: Option<unsafe extern "C" fn(*mut ANativeActivity, *mut ANativeWindow)>,
        onNativeWindowRedrawNeeded: Option<unsafe extern "C" fn(*mut ANativeActivity, *mut ANativeWindow)>,
        onNativeWindowDestroyed: Option<unsafe extern "C" fn(*mut ANativeActivity, *mut ANativeWindow)>,
        onInputQueueCreated: Option<unsafe extern "C" fn(*mut ANativeActivity, *mut AInputQueue)>,
        onInputQueueDestroyed: Option<unsafe extern "C" fn(*mut ANativeActivity, *mut AInputQueue)>,
        onContentRectChanged: Option<unsafe extern "C" fn(*mut ANativeActivity, *const ARect)>,
        onConfigurationChanged: Option<unsafe extern "C" fn(*mut ANativeActivity)>,
        onLowMemory: Option<unsafe extern "C" fn(*mut ANativeActivity)>,
    }
}

function_types! { callback:
    /// Called on the thread of the looper; to go on being called it returns 1.
    type ALooper_callbackFunc = unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int;
    type AChoreographer_refreshRateCallback = unsafe extern "C" fn(i64, *mut c_void);
}

function_types! { later:
    /// The callback is called soon, and with every change, on the thread that the choreographer
    /// belongs to.
    type AChoreographer_registerRefreshRateCallback from 30 =
        unsafe extern "C" fn(*mut AChoreographer, Option<AChoreographer_refreshRateCallback>, *mut c_void);
    type AChoreographer_unregisterRefreshRateCallback from 30 =
        unsafe extern "C" fn(*mut AChoreographer, Option<AChoreographer_refreshRateCallback>, *mut c_void);
}

functions! { android: unsafe extern "C" {
    /// From any thread, as the next one: it leaves word for the main one.
    fn ANativeActivity_finish(activity: *mut ANativeActivity);
    fn ANativeActivity_setWindowFlags(activity: *mut ANativeActivity, add: u32, remove: u32);

    /// The looper of the thread that asks; null if it has none.
    fn ALooper_forThread() -> *mut ALooper;

    fn AInputQueue_attachLooper(
        queue: *mut AInputQueue,
        looper: *mut ALooper,
        ident: c_int,
        callback: Option<ALooper_callbackFunc>,
        data: *mut c_void,
    );
    fn AInputQueue_detachLooper(queue: *mut AInputQueue);
    /// Negative if there is none.
    fn AInputQueue_getEvent(queue: *mut AInputQueue, event: *mut *mut AInputEvent) -> i32;
    /// Not 0 if the event went to the keyboard on the screen first. It comes back later, and is
    /// not to be touched until then.
    fn AInputQueue_preDispatchEvent(queue: *mut AInputQueue, event: *mut AInputEvent) -> i32;
    /// For every event, once. The system makes something of the ones that are not `handled`.
    fn AInputQueue_finishEvent(queue: *mut AInputQueue, event: *mut AInputEvent, handled: c_int);
    fn AInputEvent_getType(event: *const AInputEvent) -> i32;
    fn AInputEvent_getSource(event: *const AInputEvent) -> i32;
    fn AKeyEvent_getAction(event: *const AInputEvent) -> i32;
    fn AKeyEvent_getKeyCode(event: *const AInputEvent) -> i32;
    fn AKeyEvent_getRepeatCount(event: *const AInputEvent) -> i32;
    fn AMotionEvent_getAction(event: *const AInputEvent) -> i32;
    /// Nanoseconds, of the clock that stops while the device sleeps.
    fn AMotionEvent_getEventTime(event: *const AInputEvent) -> i64;
    fn AMotionEvent_getPointerCount(event: *const AInputEvent) -> usize;
    fn AMotionEvent_getPointerId(event: *const AInputEvent, index: usize) -> i32;
    /// Pixels from the left edge of the window.
    fn AMotionEvent_getX(event: *const AInputEvent, index: usize) -> f32;
    fn AMotionEvent_getY(event: *const AInputEvent, index: usize) -> f32;

    fn ANativeWindow_acquire(window: *mut ANativeWindow);
    fn ANativeWindow_release(window: *mut ANativeWindow);
    fn ANativeWindow_getWidth(window: *mut ANativeWindow) -> i32;
    fn ANativeWindow_getHeight(window: *mut ANativeWindow) -> i32;

    /// The manager may be used from any thread, and what it opens from one at a time. Null if
    /// there is no such file below `assets/` in the package.
    fn AAssetManager_open(files: *mut AAssetManager, name: *const c_char, mode: c_int) -> *mut AAsset;
    /// How much it has read: nothing at the end, less than nothing if it cannot.
    fn AAsset_read(file: *mut AAsset, into: *mut c_void, most: usize) -> c_int;
    fn AAsset_close(file: *mut AAsset);

    fn AConfiguration_new() -> *mut AConfiguration;
    fn AConfiguration_delete(configuration: *mut AConfiguration);
    fn AConfiguration_fromAssetManager(out: *mut AConfiguration, files: *mut AAssetManager);
    /// Pixels per inch.
    fn AConfiguration_getDensity(configuration: *mut AConfiguration) -> i32;

    /// For the thread that asks, which has to have a looper.
    fn AChoreographer_getInstance() -> *mut AChoreographer;
} }

functions! { log: unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
} }

functions! { libc: unsafe extern "C" {
    /// Memory that somebody else gives back, with `free`. Null if there is none.
    fn malloc(size: usize) -> *mut c_void;
    /// The value goes to `value`, which has room for `PROP_VALUE_MAX` bytes. Its length, or 0 if
    /// there is no such property.
    fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
    /// With null (`RTLD_DEFAULT`) for `library` it looks in all that the process has loaded.
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
} }

consts! {
    ANDROID_LOG_INFO: c_int = 4;
    ANDROID_LOG_ERROR: c_int = 6;
    PROP_VALUE_MAX: usize = 92;

    ALOOPER_POLL_CALLBACK: c_int = -2;

    /// As long as people can see the window.
    AWINDOW_FLAG_KEEP_SCREEN_ON: u32 = 0x80;

    /// From the beginning to the end.
    AASSET_MODE_STREAMING: c_int = 2;

    AINPUT_EVENT_TYPE_KEY: i32 = 1;
    AINPUT_EVENT_TYPE_MOTION: i32 = 2;
    AINPUT_SOURCE_CLASS_POINTER: i32 = 2;
    AKEY_EVENT_ACTION_DOWN: i32 = 0;
    AKEY_EVENT_ACTION_UP: i32 = 1;
    AMOTION_EVENT_ACTION_MASK: i32 = 0xff;
    AMOTION_EVENT_ACTION_POINTER_INDEX_SHIFT: i32 = 8;
    AMOTION_EVENT_ACTION_DOWN: i32 = 0;
    AMOTION_EVENT_ACTION_UP: i32 = 1;
    AMOTION_EVENT_ACTION_MOVE: i32 = 2;
    AMOTION_EVENT_ACTION_CANCEL: i32 = 3;
    AMOTION_EVENT_ACTION_POINTER_DOWN: i32 = 5;
    AMOTION_EVENT_ACTION_POINTER_UP: i32 = 6;

    ACONFIGURATION_DENSITY_DEFAULT: i32 = 0;
    ACONFIGURATION_DENSITY_MEDIUM: i32 = 160;
    ACONFIGURATION_DENSITY_ANY: i32 = 0xfffe;
    ACONFIGURATION_DENSITY_NONE: i32 = 0xffff;

    AKEYCODE_0: i32 = 7;
    AKEYCODE_1: i32 = 8;
    AKEYCODE_2: i32 = 9;
    AKEYCODE_3: i32 = 10;
    AKEYCODE_4: i32 = 11;
    AKEYCODE_5: i32 = 12;
    AKEYCODE_6: i32 = 13;
    AKEYCODE_7: i32 = 14;
    AKEYCODE_8: i32 = 15;
    AKEYCODE_9: i32 = 16;
    AKEYCODE_DPAD_UP: i32 = 19;
    AKEYCODE_DPAD_DOWN: i32 = 20;
    AKEYCODE_DPAD_LEFT: i32 = 21;
    AKEYCODE_DPAD_RIGHT: i32 = 22;
    AKEYCODE_A: i32 = 29;
    AKEYCODE_B: i32 = 30;
    AKEYCODE_C: i32 = 31;
    AKEYCODE_D: i32 = 32;
    AKEYCODE_E: i32 = 33;
    AKEYCODE_F: i32 = 34;
    AKEYCODE_G: i32 = 35;
    AKEYCODE_H: i32 = 36;
    AKEYCODE_I: i32 = 37;
    AKEYCODE_J: i32 = 38;
    AKEYCODE_K: i32 = 39;
    AKEYCODE_L: i32 = 40;
    AKEYCODE_M: i32 = 41;
    AKEYCODE_N: i32 = 42;
    AKEYCODE_O: i32 = 43;
    AKEYCODE_P: i32 = 44;
    AKEYCODE_Q: i32 = 45;
    AKEYCODE_R: i32 = 46;
    AKEYCODE_S: i32 = 47;
    AKEYCODE_T: i32 = 48;
    AKEYCODE_U: i32 = 49;
    AKEYCODE_V: i32 = 50;
    AKEYCODE_W: i32 = 51;
    AKEYCODE_X: i32 = 52;
    AKEYCODE_Y: i32 = 53;
    AKEYCODE_Z: i32 = 54;
    AKEYCODE_COMMA: i32 = 55;
    AKEYCODE_PERIOD: i32 = 56;
    AKEYCODE_ALT_LEFT: i32 = 57;
    AKEYCODE_SHIFT_LEFT: i32 = 59;
    AKEYCODE_TAB: i32 = 61;
    AKEYCODE_SPACE: i32 = 62;
    AKEYCODE_ENTER: i32 = 66;
    AKEYCODE_DEL: i32 = 67;
    AKEYCODE_MINUS: i32 = 69;
    AKEYCODE_EQUALS: i32 = 70;
    AKEYCODE_PAGE_UP: i32 = 92;
    AKEYCODE_PAGE_DOWN: i32 = 93;
    AKEYCODE_ESCAPE: i32 = 111;
    AKEYCODE_CTRL_LEFT: i32 = 113;
    AKEYCODE_MOVE_HOME: i32 = 122;
    AKEYCODE_MOVE_END: i32 = 123;
}

/// A type or a signature as it is written here, with single spaces.
#[cfg(feature = "abi-table")]
fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace("* const", "*const").replace("* mut", "*mut")
}

#[cfg(feature = "abi-table")]
fn signature(kind: &str, name: &str, args: &[&str], ret: &str) -> String {
    let args = args.iter().map(|a| plain(a)).collect::<Vec<_>>().join(", ");
    let ret = if ret.is_empty() { String::new() } else { format!(" -> {}", plain(ret)) };
    format!("{kind} {name} fn({args}){ret}")
}

#[cfg(any(feature = "debug", feature = "abi-table"))]
pub mod debug;
#[cfg(any(feature = "debug", feature = "abi-table"))]
pub mod java;

/// Everything that is declared here, a line each: what kind it is, its name, and its type, place
/// or value. `sig` is a function, `later` one that is looked for at run time, `callback` one that
/// the system calls.
#[cfg(feature = "abi-table")]
pub fn table() -> Vec<String> {
    let mut out = Vec::new();
    for part in [android, log, libc, later, callback, layouts, values] {
        part(&mut out);
    }
    debug::table(&mut out);
    java::table(&mut out);
    out
}
