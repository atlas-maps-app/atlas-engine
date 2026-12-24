//! A program that starts as `atlas` does and is linked as it is, and then does what `atlas` cannot be made
//! to do: it fails, wants more memory than there is, uses up its stack. The tests beside it start it, and
//! look at what comes out and how it ends.
#![no_std]
#![no_main]

extern crate alloc;
#[cfg(panic = "unwind")]
extern crate std;

use alloc::{format, vec::Vec};
use atlas_sys::{ExitCode, File, Path, Thread, args, eprintln, print, println, program_file, variable, write_file};
use core::fmt;
use core::hint::black_box;

// As in `crates/atlas_app/src/bin/atlas.rs`, from here to `global_asm!`.
#[global_allocator]
static ALLOC: atlas_sys::System = atlas_sys::System;

// SAFETY: C's `main`, with its type. There is no other.
#[unsafe(no_mangle)]
extern "C" fn main(count: core::ffi::c_int, words: *const *const core::ffi::c_char) -> core::ffi::c_int {
    // SAFETY: that is how the system hands them over, and nothing changes them.
    unsafe { atlas_sys::start(count, words, program) }
}

#[cfg(not(panic = "unwind"))]
#[panic_handler]
fn failed(info: &core::panic::PanicInfo<'_>) -> ! {
    atlas_sys::fail(info)
}

// SAFETY: std has it, and std is not there.
#[cfg(not(panic = "unwind"))]
#[unsafe(no_mangle)]
extern "C" fn rust_eh_personality() {}

// SAFETY: std brings it along, and std is not there.
#[cfg(not(panic = "unwind"))]
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
extern "C" fn _Unwind_Resume() -> ! {
    panic!("nothing unwinds in this program")
}

#[cfg(not(any(panic = "unwind", target_vendor = "apple")))]
core::arch::global_asm!(".hidden _Unwind_Resume");

/// Cannot be printed.
struct Fails;

impl fmt::Display for Fails {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        panic!("and that failed too")
    }
}

/// Needs a kilobyte of the stack for each step.
#[inline(never)]
fn deeper(steps: u64) -> u64 {
    let room = black_box([steps; 128]);
    if steps == 0 { room[0] } else { deeper(steps - 1) + room[127] }
}

fn program() -> ExitCode {
    let words = match args() {
        Ok(words) => words,
        Err(why) => {
            eprintln!("error: {why}");
            return ExitCode::from(2);
        }
    };
    let words: Vec<&str> = words.iter().map(|word| word.as_str()).collect();
    let number = |word: &str| word.parse::<u32>().expect("a number");
    let in_a_thread = |work: fn()| Thread::start(c"another", 1 << 18, work).expect("a thread").wait();
    match words[1..] {
        ["words", ref words @ ..] => words.iter().for_each(|word| println!("{word:?}")),
        ["variable"] => println!("{:?}", variable(c"ATLAS_SAYS")),
        ["file"] => println!("{}", program_file().expect("this program")),
        ["ends", code] => return ExitCode::from(number(code) as u8),
        ["prints", lines, ref then @ ..] => {
            (0..number(lines)).for_each(|n| println!("line {n}"));
            print!("end"); // Short, and no whole line: it does not wait for more.
            assert!(then.is_empty(), "at the end");
        }
        ["complains", code] => {
            eprintln!("a complaint");
            return ExitCode::from(number(code) as u8);
        }
        // Which of the system's numbers a file has that is opened now.
        ["opens", file, into] => {
            let opened = File::open(&Path::from(file)).expect("a file");
            println!("on standard output");
            write_file(&Path::from(into), format!("{opened:?}").as_bytes()).expect("written");
        }
        ["fails"] => panic!("this is wrong: {}", 7),
        ["fails", "in a thread"] => in_a_thread(|| panic!("this is wrong: {}", 7)),
        ["fails", "twice"] => panic!("this is wrong: {Fails}"),
        ["fails", "for memory"] => drop(black_box(Vec::<u8>::with_capacity(isize::MAX as usize))),
        // More than any system gives to the stack of a program, or was asked for above.
        ["stack"] => println!("{}", deeper(1 << 24)),
        ["stack", "in a thread"] => in_a_thread(|| println!("{}", deeper(1 << 24))),
        _ => return ExitCode::from(3),
    }
    ExitCode::SUCCESS
}
