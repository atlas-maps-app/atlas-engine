//! What nobody sees from outside, or not on every system: that a thread is let go, which would keep its stack
//! otherwise, that a file is closed, that it is heard if this fails, as only a rare disk says it, how much is
//! written at once, and how large a stack is asked for.
//!
//! So this program has functions with the names of the system's, which are found first when it is linked. They
//! write down what they were asked for, and ask the system's. (`falling_asleep.rs` does likewise.)

use atlas_sys::{Error, File, Path, Thread, read_file, replace_file, write_file};
use std::cell::Cell;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::mem::transmute;

unsafe extern "C" {
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    #[cfg_attr(target_vendor = "apple", link_name = "__error")]
    #[cfg_attr(target_os = "android", link_name = "__errno")]
    #[cfg_attr(not(any(target_vendor = "apple", target_os = "android")), link_name = "__errno_location")]
    fn errno() -> *mut c_int;
}

// Each test looks at what its own thread has asked for.
thread_local! {
    /// How many files were closed, and the last one of them.
    static CLOSED: Cell<(u32, c_int)> = const { Cell::new((0, -1)) };
    /// What shall be wrong with the next one. 0: nothing.
    static WRONG: Cell<c_int> = const { Cell::new(0) };
    /// The most bytes that were written at once.
    static WRITTEN: Cell<usize> = const { Cell::new(0) };
    /// How many threads were let go.
    static LET_GO: Cell<u32> = const { Cell::new(0) };
    /// The size of the last stack.
    static STACK: Cell<usize> = const { Cell::new(0) };
}

/// What was done with files, a letter for each: `s`, the disk was waited for; `r`, a name was given.
static ORDER: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
/// What shall be wrong when the disk is waited for the next time. 0: nothing.
static NO_DISK: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// The system's own function of this name.
fn the_systems(name: &CStr) -> *mut c_void {
    let next = if cfg!(all(target_os = "android", target_pointer_width = "32")) { -2 } else { -1 };
    // SAFETY: a text that ends with a 0, and `RTLD_NEXT`: the one that comes after that in this program.
    let found = unsafe { dlsym(next as *mut c_void, name.as_ptr()) };
    assert!(!found.is_null(), "{name:?}");
    found
}

// SAFETY: it has the type of the system's, and does the same, whatever it says of it.
#[unsafe(no_mangle)]
unsafe extern "C" fn close(file: c_int) -> c_int {
    type Same = unsafe extern "C" fn(c_int) -> c_int;
    CLOSED.set((CLOSED.get().0 + 1, file));
    // SAFETY: that is its type, and it gets what the caller gave.
    let closed = unsafe { transmute::<*mut c_void, Same>(the_systems(c"close"))(file) };
    match WRONG.take() {
        0 => closed,
        why => {
            // SAFETY: this thread's own number, which is always there.
            unsafe { *errno() = why };
            -1
        }
    }
}

// SAFETY: it has the type of the system's, and does the same.
#[unsafe(no_mangle)]
unsafe extern "C" fn write(file: c_int, bytes: *const c_void, count: usize) -> isize {
    type Same = unsafe extern "C" fn(c_int, *const c_void, usize) -> isize;
    WRITTEN.set(WRITTEN.get().max(count));
    // SAFETY: that is its type, and it gets what the caller gave.
    unsafe { transmute::<*mut c_void, Same>(the_systems(c"write"))(file, bytes, count) }
}

// SAFETY: it has the type of the system's, and does the same, whatever it says of it.
#[unsafe(no_mangle)]
unsafe extern "C" fn fsync(file: c_int) -> c_int {
    type Same = unsafe extern "C" fn(c_int) -> c_int;
    ORDER.lock().expect("the letters").push('s');
    // SAFETY: that is its type, and it gets what the caller gave.
    let synced = unsafe { transmute::<*mut c_void, Same>(the_systems(c"fsync"))(file) };
    match NO_DISK.swap(0, std::sync::atomic::Ordering::SeqCst) {
        0 => synced,
        why => {
            // SAFETY: this thread's own number, which is always there.
            unsafe { *errno() = why };
            -1
        }
    }
}

// SAFETY: it has the type of the system's, and does the same.
#[unsafe(no_mangle)]
unsafe extern "C" fn rename(from: *const c_char, to: *const c_char) -> c_int {
    type Same = unsafe extern "C" fn(*const c_char, *const c_char) -> c_int;
    ORDER.lock().expect("the letters").push('r');
    // SAFETY: that is its type, and it gets what the caller gave.
    unsafe { transmute::<*mut c_void, Same>(the_systems(c"rename"))(from, to) }
}

// SAFETY: as above. (A thread is an address or a number, but always as large as an address.)
#[unsafe(no_mangle)]
unsafe extern "C" fn pthread_detach(thread: usize) -> c_int {
    type Same = unsafe extern "C" fn(usize) -> c_int;
    LET_GO.set(LET_GO.get() + 1);
    // SAFETY: that is its type, and it gets what the caller gave.
    unsafe { transmute::<*mut c_void, Same>(the_systems(c"pthread_detach"))(thread) }
}

// SAFETY: it has the type of the system's, and does the same.
#[unsafe(no_mangle)]
unsafe extern "C" fn pthread_attr_setstacksize(how: *mut c_void, size: usize) -> c_int {
    type Same = unsafe extern "C" fn(*mut c_void, usize) -> c_int;
    STACK.set(size);
    // SAFETY: that is its type, and it gets what the caller gave.
    unsafe { transmute::<*mut c_void, Same>(the_systems(c"pthread_attr_setstacksize"))(how, size) }
}

/// A file of a test's own.
fn at(name: &str) -> (std::path::PathBuf, Path) {
    let path = std::env::temp_dir().join(format!("atlas-sys-{}-{name}", std::process::id()));
    (path.clone(), Path::from(path.to_str().expect("a path of letters")))
}

#[test]
fn a_file_is_closed_when_nobody_needs_it() {
    let (std_path, path) = at("closed");
    CLOSED.take();
    assert_eq!(write_file(&path, b"x"), Ok(()));
    assert_eq!(CLOSED.take().0, 1, "after it was written");
    assert_eq!(read_file(&path, 1), Ok(b"x".to_vec()));
    assert_eq!(CLOSED.take().0, 1, "after it was read as a whole");
    let file = File::open(&path).expect("a file");
    let number = format!("{file:?}");
    assert_eq!(file.read_at(0, &mut [0; 2]), Ok(1));
    assert_eq!(CLOSED.take().0, 0, "while somebody has it");
    drop(file);
    let (times, last) = CLOSED.take();
    assert_eq!((times, format!("File({last})")), (1, number));
    std::fs::remove_file(std_path).expect("remove");
}

/// (Interrupted, it is closed all the same, and must not be closed again: another file may have its number by then.)
#[test]
fn what_goes_wrong_when_a_file_is_closed_is_said() {
    const EINTR: c_int = 4;
    const EIO: c_int = 5;
    let (std_path, path) = at("wrong");
    for (wrong, said) in [(EIO, Err(Error::System(EIO))), (EINTR, Ok(())), (0, Ok(()))] {
        CLOSED.take();
        WRONG.set(wrong);
        assert_eq!(write_file(&path, b"x"), said);
        assert_eq!((CLOSED.take().0, WRONG.take()), (1, 0), "{wrong}");
    }
    std::fs::remove_file(std_path).expect("remove");
}

/// A name leads to the new file only when the disk has all of it. If the disk does not take it the old one stays.
#[test]
fn the_disk_has_a_file_before_it_takes_the_place_of_another_one() {
    const EIO: c_int = 5;
    let (std_path, path) = at("replaced");
    let order = || std::mem::take(&mut *ORDER.lock().expect("the letters"));
    order();
    CLOSED.take();
    assert_eq!(replace_file(&path, b"old"), Ok(()));
    assert_eq!((order().as_str(), CLOSED.take().0), ("sr", 1));
    NO_DISK.store(EIO, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(replace_file(&path, b"new"), Err(Error::System(EIO)));
    // Or it is said when it is closed.
    WRONG.set(EIO);
    assert_eq!(replace_file(&path, b"new"), Err(Error::System(EIO)));
    assert_eq!((order().as_str(), CLOSED.take().0), ("ss", 2));
    assert_eq!(read_file(&path, 9), Ok(b"old".to_vec()));
    assert!(!at("replaced.new").0.exists());
    std::fs::remove_file(std_path).expect("remove");
}

/// A Mac refuses more than 2 GB at once. (Nobody looks at what is written there, and so these bytes take no memory.
/// With 32 bits nobody has as many.)
#[test]
fn no_system_is_asked_for_more_than_it_does_at_once() {
    let much = if usize::BITS == 64 { 3 << 30 } else { 1 << 20 };
    WRITTEN.take();
    assert_eq!(write_file(&Path::from("/dev/null"), &vec![0; much]), Ok(()));
    assert_eq!(WRITTEN.take(), much.min(1 << 30));
}

#[test]
fn a_thread_is_let_go_or_waited_for() {
    let start = || Thread::start(c"short", 0, || {}).expect("a thread");
    LET_GO.take();
    drop(start());
    assert_eq!(LET_GO.take(), 1, "dropped");
    start().wait();
    assert_eq!(LET_GO.take(), 0, "waited for");
}

/// A Mac refuses a stack that is not made of whole pages, which have 16 KB there and 64 KB on some Linux. And GNU's
/// library refuses less than 128 KB on ARM.
#[test]
fn every_system_gives_a_stack_of_such_a_size() {
    for size in [0, 1, 131_071, 131_072, 131_073, 1_000_000, 5 << 20] {
        Thread::start(c"any size", size, || {}).expect("a thread").wait();
        let asked = STACK.take();
        assert!(asked >= size.max(131_072) && asked < size + 200_000 && asked % 65_536 == 0, "{size}: {asked}");
    }
}
