//! What the program prints.

use crate::c;
use crate::file::{Error, write_all};
use core::ffi::c_int;
use core::fmt::{Arguments, Write};
use core::sync::atomic::{AtomicI32, Ordering::Relaxed};

/// Collects text and writes it when it is full, and at the end. It needs no memory, of which there
/// may be none left when a failure is printed.
struct Collected {
    file: c_int,
    text: [u8; 1024],
    used: usize,
    wrong: Option<Error>,
}

impl Collected {
    fn write(&mut self) {
        if let Err(why) = write_all(self.file, &self.text[..self.used]) {
            self.wrong.get_or_insert(why);
        }
        self.used = 0;
    }
}

impl Write for Collected {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for part in text.as_bytes().chunks(self.text.len()) {
            if part.len() > self.text.len() - self.used {
                self.write();
            }
            self.text[self.used..][..part.len()].copy_from_slice(part);
            self.used += part.len();
        }
        Ok(())
    }
}

/// Why nothing can be printed on standard output, as the system's number. 0: it can.
static WRONG: AtomicI32 = AtomicI32::new(0);

/// Prints on standard output (file 1) or standard error (2). It is all written when this returns,
/// so that nothing is left if the program ends early.
fn print_on(file: c_int, what: Arguments<'_>) -> Option<Error> {
    let mut to = Collected { file, text: [0; 1024], used: 0, wrong: None };
    // (If something says that it cannot be shown the text ends there. std fails then. Nothing of ours says so.)
    let _ = to.write_fmt(what);
    to.write();
    to.wrong
}

/// What [`print!`] and [`println!`] call.
#[inline(never)]
pub fn print_output(what: Arguments<'_>) {
    match print_on(1, what) {
        // Whoever read it has had enough. That is no mistake.
        Some(Error::System(why)) if why != c::EPIPE => WRONG.store(why, Relaxed),
        _ => {}
    }
}

/// What [`eprint!`] and [`eprintln!`] call. If it does not work there is nowhere to say so.
#[inline(never)]
pub fn print_error(what: Arguments<'_>) {
    print_on(2, what);
}

/// Why something that was printed did not reach standard output, if so. (Not if it is a pipe that
/// nobody reads any more.)
pub fn not_printed() -> Option<Error> {
    match WRONG.load(Relaxed) {
        0 => None,
        why => Some(Error::System(why)),
    }
}

/// As std's, but a failure does not end the program: see [`not_printed`].
#[macro_export]
macro_rules! print {
    ($($what:tt)*) => { $crate::print_output(::core::format_args!($($what)*)) };
}

/// As std's, but a failure does not end the program: see [`not_printed`].
#[macro_export]
macro_rules! println {
    () => { $crate::print!("\n") };
    ($($what:tt)*) => { $crate::print!("{}\n", ::core::format_args!($($what)*)) };
}

/// As std's.
#[macro_export]
macro_rules! eprint {
    ($($what:tt)*) => { $crate::print_error(::core::format_args!($($what)*)) };
}

/// As std's.
#[macro_export]
macro_rules! eprintln {
    () => { $crate::eprint!("\n") };
    ($($what:tt)*) => { $crate::eprint!("{}\n", ::core::format_args!($($what)*)) };
}
