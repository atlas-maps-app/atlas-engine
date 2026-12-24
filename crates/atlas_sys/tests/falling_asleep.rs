//! No call to wake up is lost while a thread falls asleep. It has looked, and gives the lock back and sleeps in
//! one step. If these were two, a call between them would reach nobody, and the thread would sleep for ever.
//!
//! That moment is too short to be met by chance: threads that took turns 100,000 times never did. So it
//! lasts here. This program has functions with the names of the system's, which are found first when it is
//! linked, and take their time before they call the system's.

use atlas_sys::{Guard, Shared, Thread};
use std::cell::Cell;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::mem::transmute;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

unsafe extern "C" {
    #[cfg(not(all(target_env = "gnu", target_arch = "x86_64")))]
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    /// On x86 GNU's library has two of each: programs that are older than 2003 get theirs. This says which.
    #[cfg(all(target_env = "gnu", target_arch = "x86_64"))]
    fn dlvsym(library: *mut c_void, name: *const c_char, version: *const c_char) -> *mut c_void;
}

/// How often this program's own functions were called.
static CALLS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// What is wrong with the next wait of this thread, which is none then. 0: nothing.
    static WRONG: Cell<c_int> = const { Cell::new(0) };
}

/// The system's function of this name, but not at once.
fn after_a_while(name: &CStr) -> *mut c_void {
    CALLS.fetch_add(1, SeqCst);
    std::thread::sleep(Duration::from_millis(5));
    let next = if cfg!(all(target_os = "android", target_pointer_width = "32")) { -2 } else { -1 };
    let next = next as *mut c_void; // `RTLD_NEXT`: the one that comes after that in this program
    // SAFETY: texts that end with a 0, and a library that is always there.
    #[cfg(not(all(target_env = "gnu", target_arch = "x86_64")))]
    let found = unsafe { dlsym(next, name.as_ptr()) };
    // SAFETY: as above.
    #[cfg(all(target_env = "gnu", target_arch = "x86_64"))]
    let found = unsafe { dlvsym(next, name.as_ptr(), c"GLIBC_2.3.2".as_ptr()) };
    assert!(!found.is_null(), "{name:?}");
    found
}

// SAFETY: it has the type of the system's, and does the same in the end.
#[unsafe(no_mangle)]
unsafe extern "C" fn pthread_cond_wait(changed: *mut c_void, lock: *mut c_void) -> c_int {
    type Same = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
    if WRONG.get() != 0 {
        return WRONG.take();
    }
    // SAFETY: that is its type, and it gets what the caller gave.
    unsafe { transmute::<*mut c_void, Same>(after_a_while(c"pthread_cond_wait"))(changed, lock) }
}

/// (The one that `wait_for` calls: on a Mac it is told how long, elsewhere until when.)
// SAFETY: as above.
#[cfg_attr(target_vendor = "apple", unsafe(export_name = "pthread_cond_timedwait_relative_np"))]
#[cfg_attr(not(target_vendor = "apple"), unsafe(no_mangle))]
unsafe extern "C" fn pthread_cond_timedwait(changed: *mut c_void, lock: *mut c_void, time: *const c_void) -> c_int {
    type Same = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void) -> c_int;
    if WRONG.get() != 0 {
        return WRONG.take();
    }
    let name = if cfg!(target_vendor = "apple") { c"pthread_cond_timedwait_relative_np" } else { c"pthread_cond_timedwait" };
    // SAFETY: as above.
    unsafe { transmute::<*mut c_void, Same>(after_a_while(name))(changed, lock, time) }
}

/// One thread looks and falls asleep. The other one changes what it looks for and calls, as soon as it can.
fn call_who_falls_asleep(sleep: fn(&mut Guard<'_, bool>)) {
    let (there, looks) = (Shared::new(false), Arc::new(AtomicBool::new(false)));
    let (others, seen) = (there.clone(), looks.clone());
    let caller = Thread::start(c"calls", 0, move || {
        while !seen.load(SeqCst) {
            std::hint::spin_loop();
        }
        *others.lock() = true;
        others.wake();
    });
    let mut own = there.lock();
    looks.store(true, SeqCst);
    while !*own {
        sleep(&mut own);
    }
    drop(own);
    caller.expect("a thread").wait();
}

#[test]
fn a_call_reaches_who_is_falling_asleep() {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for _ in 0..20 {
            call_who_falls_asleep(|own| own.wait());
            call_who_falls_asleep(|own| own.wait_for(Duration::from_secs(600)));
        }
        let _ = tell.send(());
    });
    // (An idle machine takes a quarter of a second.)
    assert!(told.recv_timeout(Duration::from_secs(30)).is_ok(), "somebody sleeps, and was called before");
    assert!(CALLS.load(SeqCst) >= 40, "the system's own functions were called, and so this has shown nothing");
}

/// Who went on after a wait that was none would go round and round, or not know whether it has the lock.
#[test]
fn a_wait_that_goes_wrong_is_a_failure() {
    const EINVAL: c_int = 22;
    let waits: [fn(&mut Guard<'_, ()>); 2] = [|own| own.wait(), |own| own.wait_for(Duration::from_secs(600))];
    for wait in waits {
        let shared = Shared::new(());
        let mut own = shared.lock();
        WRONG.set(EINVAL);
        let failed = catch_unwind(AssertUnwindSafe(|| wait(&mut own))).expect_err("it did not wait");
        let why = std::io::Error::from_raw_os_error(EINVAL);
        assert_eq!(failed.downcast_ref::<String>(), Some(&format!("to wait: {why}")));
    }
}
