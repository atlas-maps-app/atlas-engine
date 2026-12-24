//! How the program begins and ends, and what it is told at the start.

use crate::c;
use crate::file::{Path, text};
use crate::{eprintln, not_printed};
use alloc::{format, string::String, vec::Vec};
use core::ffi::{CStr, c_char, c_int};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::Relaxed};

/// The words that the program was started with.
static WORDS: AtomicPtr<*const c_char> = AtomicPtr::new(core::ptr::null_mut());
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Runs the program: what C's `main` has to call, with what it was given, before anything else.
/// Returns what `main` has to return.
///
/// # Safety
/// `words` are `count` addresses of texts that end with a 0. All of them stay as they are until the
/// program ends.
pub unsafe fn start(count: c_int, words: *const *const c_char, program: fn() -> ExitCode) -> c_int {
    // Whoever starts a program may have closed the files that it reads from and prints on. The
    // next one that is opened gets the lowest free number, and so a picture could have become the
    // place where errors are printed.
    for file in 0..=2 {
        // SAFETY: numbers and a text that ends with a 0. Nothing else in the program runs yet.
        unsafe {
            if c::fcntl(file, c::F_GETFD) == -1 && c::last_error() == c::EBADF && c::open(c"/dev/null".as_ptr(), c::O_RDWR) != file {
                c::abort();
            }
        }
    }
    // Who prints into a pipe that nobody reads any more shall hear of it, not be ended by it.
    // SAFETY: to ignore a signal calls nothing of ours.
    unsafe { c::signal(c::SIGPIPE, c::SIG_IGN) };
    WORDS.store(words.cast_mut(), Relaxed);
    COUNT.store(usize::try_from(count).unwrap_or(0), Relaxed);
    let mut code = program();
    if let Some(why) = not_printed() {
        eprintln!("error: standard output: {why}");
        code = ExitCode::FAILURE;
    }
    code.0.into()
}

/// What the program says to whoever started it, as std's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitCode(u8);

impl ExitCode {
    pub const SUCCESS: Self = Self(0);
    pub const FAILURE: Self = Self(1);
}

impl From<u8> for ExitCode {
    fn from(code: u8) -> Self {
        Self(code)
    }
}

/// The words that the program was started with, its own name first. Each of them has to be text: the
/// name of a file that is none would otherwise become another one.
pub fn args() -> Result<Vec<String>, String> {
    let words = WORDS.load(Relaxed);
    let word = |i: usize| {
        // SAFETY: `start` was given as many, and says what they are.
        let word = unsafe { CStr::from_ptr(*words.add(i)) };
        text(word).ok_or_else(|| format!("argument {i} is no text (UTF-8)"))
    };
    (0..COUNT.load(Relaxed)).map(word).collect()
}

/// What the environment says under this name, if it is there and text.
pub fn variable(name: &CStr) -> Option<String> {
    // SAFETY: a text that ends with a 0. What is returned is one too, and stays until somebody
    // changes the environment, which nobody does.
    let value = unsafe { c::getenv(name.as_ptr()) };
    if value.is_null() {
        return None;
    }
    // SAFETY: as above.
    text(unsafe { CStr::from_ptr(value) })
}

/// The file that this program is.
pub fn program_file() -> Option<Path> {
    let mut path = Vec::new();
    #[cfg(target_vendor = "apple")]
    {
        let mut room = 0;
        // SAFETY: there is no room, so it only says how much it needs.
        unsafe { c::_NSGetExecutablePath(core::ptr::null_mut(), &mut room) };
        path.resize(room as usize, 0u8);
        // SAFETY: there is room for so many bytes.
        if unsafe { c::_NSGetExecutablePath(path.as_mut_ptr().cast(), &mut room) } != 0 {
            return None;
        }
        path.truncate(path.iter().position(|c| *c == 0)?);
    }
    #[cfg(not(target_vendor = "apple"))]
    loop {
        // It does not say whether all of it fitted, unless there is room left.
        path.resize(path.len() + 512, 0u8);
        // SAFETY: a text that ends with a 0, and room for so many bytes.
        let count = unsafe { c::readlink(c"/proc/self/exe".as_ptr(), path.as_mut_ptr().cast(), path.len()) };
        let count = usize::try_from(count).ok()?;
        if count < path.len() {
            path.truncate(count);
            break;
        }
    }
    Some(Path(path))
}

/// Ends the program because something in it is wrong: says what and where, and ends as std does, by
/// the signal SIGABRT. This is what a program without std has to call from its `#[panic_handler]`.
pub fn fail(info: &PanicInfo<'_>) -> ! {
    /// How many times. To say it may fail as well, which must not go on for ever. But another thread
    /// may fail at the same time, and has something of its own to say.
    static FAILED: AtomicUsize = AtomicUsize::new(0);
    if FAILED.fetch_add(1, Relaxed) < 2 {
        match info.location() {
            Some(at) => eprintln!("failed at {at}: {}", info.message()),
            None => eprintln!("failed: {}", info.message()),
        }
    }
    // SAFETY: may be called at any time.
    unsafe { c::abort() }
}
