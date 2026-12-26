//! What somebody has chosen holds, also if the battery gives out a moment later (`keep_file`, docs/parts/ask.md). From outside nobody
//! sees whether the disk was waited for. So this program has functions with the names of the system's, which are found first when it
//! is linked. They write down what they were asked for, and ask the system's. (`unseen.rs` does likewise.)

use atlas_sys::{Error, Path, keep_file, read_file};
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::mem::{ManuallyDrop, transmute};
use std::os::fd::FromRawFd;

unsafe extern "C" {
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    #[cfg_attr(target_vendor = "apple", link_name = "__error")]
    #[cfg_attr(target_os = "android", link_name = "__errno")]
    #[cfg_attr(not(any(target_vendor = "apple", target_os = "android")), link_name = "__errno_location")]
    fn errno() -> *mut c_int;
}

thread_local! {
    /// What was done, a letter for each: `u`, a name was taken away; `r`, one was given; `f`, the disk was waited for because of what is
    /// in a file; `d`, because of which files are in a folder.
    static ORDER: RefCell<String> = const { RefCell::new(String::new()) };
    /// What shall be wrong with the next folder. 0: nothing.
    static WRONG: Cell<c_int> = const { Cell::new(0) };
}

/// The system's own function of this name.
fn the_systems(name: &CStr) -> *mut c_void {
    let next = if cfg!(all(target_os = "android", target_pointer_width = "32")) { -2 } else { -1 };
    // SAFETY: a text that ends with a 0, and `RTLD_NEXT`: the one that comes after that in this program.
    let found = unsafe { dlsym(next as *mut c_void, name.as_ptr()) };
    assert!(!found.is_null(), "{name:?}");
    found
}

fn note(letter: char) {
    ORDER.with_borrow_mut(|order| order.push(letter));
}

// SAFETY: it has the type of the system's, and does the same.
#[unsafe(no_mangle)]
unsafe extern "C" fn unlink(name: *const c_char) -> c_int {
    type Same = unsafe extern "C" fn(*const c_char) -> c_int;
    note('u');
    // SAFETY: that is its type, and it gets what the caller gave.
    unsafe { transmute::<*mut c_void, Same>(the_systems(c"unlink"))(name) }
}

// SAFETY: it has the type of the system's, and does the same.
#[unsafe(no_mangle)]
unsafe extern "C" fn rename(from: *const c_char, to: *const c_char) -> c_int {
    type Same = unsafe extern "C" fn(*const c_char, *const c_char) -> c_int;
    note('r');
    // SAFETY: that is its type, and it gets what the caller gave.
    unsafe { transmute::<*mut c_void, Same>(the_systems(c"rename"))(from, to) }
}

// SAFETY: it has the type of the system's, and does the same, whatever it says of it.
#[unsafe(no_mangle)]
unsafe extern "C" fn fsync(file: c_int) -> c_int {
    type Same = unsafe extern "C" fn(c_int) -> c_int;
    // SAFETY: it is open, and whoever has opened it closes it.
    let what = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(file) });
    let is_folder = what.metadata().expect("it is open").is_dir();
    note(if is_folder { 'd' } else { 'f' });
    // SAFETY: that is its type, and it gets what the caller gave.
    let synced = unsafe { transmute::<*mut c_void, Same>(the_systems(c"fsync"))(file) };
    match if is_folder { WRONG.take() } else { 0 } {
        0 => synced,
        why => {
            // SAFETY: this thread's own number, which is always there.
            unsafe { *errno() = why };
            -1
        }
    }
}

/// Only when the disk knows that a file has its name, or none, whoever has tapped is told that this holds.
#[test]
fn e2e_internet_the_disk_knows_what_was_chosen_last() {
    let folder = std::env::temp_dir().join(format!("atlas-sys-keeps-{}", std::process::id()));
    let path = Path::from(folder.join("chosen").to_str().expect("a path of letters"));
    let keeps = |bytes: Option<&[u8]>| (keep_file(&path, bytes), ORDER.take());
    let well = |order: &str| (Ok(()), order.to_string());
    // Nothing is there yet, not even a folder.
    assert_eq!(keeps(None), well("u"));
    std::fs::create_dir(&folder).expect("make a folder");
    // (What was left of an earlier one is taken away first.)
    assert_eq!(keeps(Some(b"yes")), well("ufrd"));
    assert_eq!(read_file(&path, 9), Ok(b"yes".to_vec()));
    assert_eq!(keeps(None), well("ud"));
    assert_eq!(read_file(&path, 9), Err(Error::NOT_THERE));
    assert_eq!(keeps(None), well("ud"));
    // If the disk does not do it nobody may believe that it has.
    const EIO: c_int = 5;
    WRONG.set(EIO);
    assert_eq!(keeps(Some(b"yes")).0, Err(Error::System(EIO)));
    WRONG.set(EIO);
    assert_eq!(keeps(None).0, Err(Error::System(EIO)));
    std::fs::remove_dir_all(folder).expect("remove");
}
