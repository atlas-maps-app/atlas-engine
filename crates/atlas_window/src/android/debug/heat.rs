//! How hot the phone says it is, from Android 11 on. What it does about that makes a program slower that has done nothing
//! wrong, so the log says when it changes.

use super::super::*;
use crate::ndk::debug::*;
use core::sync::atomic::{AtomicI32, Ordering};

/// The steps, under the names that Android's documentation has for them
/// (https://developer.android.com/ndk/reference/group/thermal).
const STEPS: [(c_int, &str); 7] = [
    (ATHERMAL_STATUS_NONE, "none"),
    (ATHERMAL_STATUS_LIGHT, "light"),
    (ATHERMAL_STATUS_MODERATE, "moderate"),
    (ATHERMAL_STATUS_SEVERE, "severe"),
    (ATHERMAL_STATUS_CRITICAL, "critical"),
    (ATHERMAL_STATUS_EMERGENCY, "emergency"),
    (ATHERMAL_STATUS_SHUTDOWN, "shutdown"),
];

const NOBODY_HAS_SAID: c_int = -1;

/// The step that the phone is on, as it has said last.
static STEP: AtomicI32 = AtomicI32::new(NOBODY_HAS_SAID);

/// How much the phone slows down what runs on it because it is hot, in one word, if it says so.
pub(in super::super) fn heat() -> Option<&'static str> {
    let now = STEP.load(Ordering::Relaxed);
    STEPS.iter().find(|(step, _)| *step == now).map(|(_, word)| *word)
}

/// Another process begins, where nobody has said anything.
#[cfg(feature = "stand-in")]
pub(super) fn forget() {
    STEP.store(NOBODY_HAS_SAID, Ordering::Relaxed);
}

/// Asks to be told of each change from now on, once for the process. The first word comes soon.
pub(super) fn listen() {
    // SAFETY: names that end; null looks through what the process has loaded.
    let (acquire, listen) = unsafe {
        let find = |name: &CStr| dlsym(null_mut(), name.as_ptr());
        (find(c"AThermal_acquireManager"), find(c"AThermal_registerThermalStatusListener"))
    };
    if acquire.is_null() || listen.is_null() {
        return;
    }
    // SAFETY: the functions of these names have these types, compared with the headers. The manager is there as long as the
    // process is, and so is the function that is to be called, which needs nothing else.
    let refused = unsafe {
        let acquire = core::mem::transmute::<*mut c_void, AThermal_acquireManager>(acquire);
        let listen = core::mem::transmute::<*mut c_void, AThermal_registerThermalStatusListener>(listen);
        let manager = acquire();
        if manager.is_null() { -1 } else { listen(manager, Some(on_heat), null_mut()) }
    };
    if refused != 0 {
        note(format_args!("the phone does not say how hot it is ({refused})"));
    }
}

/// The system calls this, on a thread of its own.
unsafe extern "C" fn on_heat(_: *mut c_void, step: c_int) {
    let before = STEP.swap(step, Ordering::Relaxed);
    // (That a phone is not hot when the program begins is no news.)
    if before != step && (before, step) != (NOBODY_HAS_SAID, ATHERMAL_STATUS_NONE) {
        note(format_args!("how much the phone slows things down because it is hot: {}", heat().unwrap_or("it does not say")));
    }
}
