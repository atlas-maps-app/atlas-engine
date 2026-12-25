//! What the log says of a crash. The system calls [`on_crash`] on the thread that has crashed, wherever that was: another one
//! may be in the middle of writing a line then, and this one in the middle of asking for memory. So nothing in this file takes
//! a lock or asks for memory once that has happened, and it calls nothing that might, `core::fmt` included. A test has the list
//! of all that it calls.

use super::super::*;
use super::kept::{Kept, kept};
use crate::ndk::debug::*;
use atlas_sys::{File, Growing, unix_time};
use core::cell::UnsafeCell;
use core::ptr::null;
use core::sync::atomic::{AtomicBool, Ordering};

/// What ends a program: it has touched memory that is not there or not there for that, has come to something that is no
/// instruction or stands for a mistake, has given itself up, or asked the system for what it may not have.
const SIGNALS: [(c_int, &[u8]); 7] = [
    (SIGSEGV, b"SIGSEGV"),
    (SIGBUS, b"SIGBUS"),
    (SIGILL, b"SIGILL"),
    (SIGFPE, b"SIGFPE"),
    (SIGABRT, b"SIGABRT"),
    (SIGTRAP, b"SIGTRAP"),
    (SIGSYS, b"SIGSYS"),
];

/// Whoever looks for a crash in a log looks for this.
pub(super) const CRASHED: &[u8] = b"== The program has crashed";

/// How many bytes are put together, or read, at a time.
const ROOM: usize = 4 << 10;
/// Of a line of the system's list this much is enough: where something is, and its file.
const LONGEST: usize = 500;

/// All that is needed when a thread has crashed is there before.
pub(super) struct Crash {
    /// What is where in memory, as the system tells it, if it does.
    maps: Option<File>,
    /// Who was called for each of [`SIGNALS`] until now: those who make Android's own report.
    before: [Action; SIGNALS.len()],
    /// A thread has crashed; and what there is to say of that is in the file.
    begun: AtomicBool,
    said: AtomicBool,
    /// For the thread that has set `begun`.
    room: UnsafeCell<[u8; ROOM]>,
}

/// Where the system says what is where in the memory of the process.
fn maps() -> atlas_sys::Path {
    #[cfg(feature = "stand-in")]
    return stand_in::maps();
    #[cfg(not(feature = "stand-in"))]
    "/proc/self/maps".into()
}

impl Crash {
    /// Gets everything ready, but does not change anything yet.
    pub fn new() -> Self {
        let nobody = || Action { sa_flags: 0, sa_sigaction: None, sa_mask: sigset_t { sig: [0] }, sa_restorer: None };
        let before = SIGNALS.map(|(signal, _)| {
            let mut before = nobody();
            // SAFETY: this only asks, and there is room for the answer.
            unsafe { sigaction(signal, null(), &mut before) };
            before
        });
        let (begun, said) = (AtomicBool::new(false), AtomicBool::new(false));
        Self { maps: File::open(&maps()).ok(), before, begun, said, room: UnsafeCell::new([0; ROOM]) }
    }

    /// From here on the file says so if the program crashes. For all threads, whoever has begun them.
    pub fn watch() {
        // (What a thread had in its registers is known only of these processors. There is no package for others.)
        if cfg!(any(target_arch = "aarch64", feature = "stand-in")) {
            // (An address may have a tag in its upper bits, which says to which piece of memory it belongs. Whoever does not ask for
            // that gets it without, and could not hand it on.)
            let flags = SA_SIGINFO | SA_ONSTACK | SA_EXPOSE_TAGBITS;
            let ours = Action { sa_flags: flags, sa_sigaction: Some(on_crash), sa_mask: sigset_t { sig: [0] }, sa_restorer: None };
            for (signal, _) in SIGNALS {
                // SAFETY: a function of this kind, which is there as long as the process.
                unsafe { sigaction(signal, &ours, null_mut()) };
            }
        }
    }
}

/// The system calls this on the thread that has crashed. It is on the second stack then that Bionic gives to every thread
/// (docs/parts/debug.md), as the first one may be full. Until it returns the same signal does not come to this thread again.
///
/// # Safety
/// For the system, with what it knows of the signal and of the thread.
unsafe extern "C" fn on_crash(signal: c_int, info: *mut siginfo_t, thread: *mut c_void) {
    let Some(kept) = kept() else { return };
    let crash = &kept.crash;
    if !crash.begun.swap(true, Ordering::AcqRel) {
        // SAFETY: the system hands over both, and only one thread ever gets here.
        unsafe { say(kept, signal, info.cast(), thread, &mut *crash.room.get()) };
        crash.said.store(true, Ordering::Release);
    }
    // Another thread that has crashed meanwhile would end the program while the first one still writes. So it waits, but not
    // for ever: that one may have come to a place that nobody comes back from, or this may even be the same one, which has
    // come to another mistake while it was writing.
    for _ in 0..100 {
        if crash.said.load(Ordering::Acquire) {
            break;
        }
        // SAFETY: a length of time, and nobody asks what is left of it.
        unsafe { nanosleep(&Pause { tv_sec: 0, tv_nsec: 1_000_000 }, null_mut()) };
    }
    // Now for those who were called before. If this only returned, the processor would come to the same mistake again, but a
    // signal that somebody has sent (as `abort` does), or that says what the system has refused, would be lost. So each is sent
    // on, with all that is known of it. It comes when this returns, before the thread does anything else.
    for ((signal, _), before) in SIGNALS.iter().zip(&crash.before) {
        // SAFETY: as it was when the program began.
        unsafe { sigaction(*signal, before, null_mut()) };
    }
    // SAFETY: what this call takes, in its order.
    unsafe { syscall(SYS_rt_tgsigqueueinfo, getpid(), gettid(), signal, info) };
}

/// Says what has happened, where, and what the thread had in its registers.
///
/// # Safety
/// `info` and `thread` are the system's.
unsafe fn say(kept: &Kept, signal: c_int, info: *const c_void, thread: *const c_void, room: &mut [u8; ROOM]) {
    // SAFETY: per the contract above; and a number.
    let (code, address, by, number, registers, stack, instruction) = unsafe {
        let (code, address, by) = (SI_CODE.read(info), SI_ADDR.read(info), SI_PID.read(info));
        (code, address, by, gettid(), REGISTERS.read(thread), STACK_POINTER.read(thread), INSTRUCTION.read(thread))
    };
    let mut text = Text { room, long: 0 };
    text.time(kept.ahead);
    text.say(CRASHED);
    text.say(b": signal ");
    text.decimal(signal);
    if let Some((_, name)) = SIGNALS.iter().find(|(number, _)| *number == signal) {
        text.say(b" (");
        text.say(name);
        text.say(b")");
    }
    text.say(b", code ");
    text.decimal(code);
    if code > 0 {
        text.say(b", address ");
        text.address(address);
    } else {
        text.say(b", sent by process ");
        text.decimal(by);
    }
    text.say(b", in thread ");
    text.decimal(number);
    text.say(b"\n");
    let (library, back) = (library(), without_signature(registers[30]));
    for (name, address) in [(b"pc  ", instruction), (b"lr  ", back), (b"sp  ", stack)] {
        text.say(name);
        text.address(address);
        if library.contains(&(address as usize)) {
            text.say(b" is library + ");
            text.address(address - library.start as u64);
        }
        text.say(b"\n");
    }
    for (n, value) in registers.iter().enumerate() {
        text.say(b"x");
        text.decimal(n as c_int);
        text.say(if n < 10 { b"  " } else { b" " });
        text.address(*value);
        text.say(if n % 4 == 3 || n == 30 { b"\n" } else { b"  " });
    }
    let _ = kept.file.add(&text.room[..text.long]);
    if let Some(maps) = &kept.crash.maps {
        copy_lines_of([instruction, back], maps, room, &kept.file);
    }
}

/// Copies the lines with these places from the system's list. Each of its lines says from where to where something is in memory,
/// and from which file: whose code it was.
fn copy_lines_of(places: [u64; 2], list: &File, room: &mut [u8; ROOM], to: &Growing) {
    let (mut read, mut there) = (0, 0);
    while let Ok(more) = list.read_at(read, &mut room[there..]) {
        if more == 0 {
            break;
        }
        (read, there) = (read + more as u64, there + more);
        let mut begin = 0;
        while let Some(long) = room[begin..there].iter().position(|byte| *byte == b'\n') {
            let line = &mut room[begin..=begin + long];
            let (from, after) = number(line);
            let (until, _) = number(line.get(after + 1..).unwrap_or_default());
            if places.iter().any(|place| (from..until).contains(place)) {
                let long = line.len().min(LONGEST);
                line[long - 1] = b'\n';
                let _ = to.add(&line[..long]);
            }
            begin += long + 1;
        }
        // What is left is the beginning of a line. (If it fills all of the room it is none of the system's.)
        begin = if there - begin == ROOM { there } else { begin };
        room.copy_within(begin..there, 0);
        there -= begin;
    }
}

/// The number that a text begins with, in digits up to `f`, and how many these are.
fn number(text: &[u8]) -> (u64, usize) {
    let mut number = 0u64;
    for (at, byte) in text.iter().enumerate() {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            _ => return (number, at),
        };
        number = number << 4 | u64::from(digit);
    }
    (number, text.len())
}

/// Some lines, put together byte by byte. What there is no room for is left out.
struct Text<'a> {
    room: &'a mut [u8; ROOM],
    long: usize,
}

impl Text<'_> {
    fn say(&mut self, words: &[u8]) {
        for byte in words {
            if let Some(room) = self.room.get_mut(self.long) {
                (*room, self.long) = (*byte, self.long + 1);
            }
        }
    }

    /// A number, with so many digits at least.
    fn digits(&mut self, mut number: u64, base: u64, least: usize) {
        let (mut digits, mut at) = ([0; 20], 20);
        while at > 0 && (number > 0 || 20 - at < least) {
            at -= 1;
            digits[at] = b"0123456789abcdef"[(number % base) as usize];
            number /= base;
        }
        self.say(&digits[at..]);
    }

    fn decimal(&mut self, number: c_int) {
        self.say(if number < 0 { b"-" } else { b"" });
        self.digits(number.unsigned_abs().into(), 10, 1);
    }

    fn address(&mut self, address: u64) {
        self.say(b"0x");
        self.digits(address, 16, 16);
    }

    /// The time of day, as it stands in front of each line.
    fn time(&mut self, ahead: i64) {
        // (`ahead` is below 0 west of Greenwich.)
        let now = (unix_time() * 1.0e3) as i64 + ahead * 1000;
        for (one, of, least, after) in [(3_600_000, 24, 2, b":"), (60_000, 60, 2, b":"), (1000, 60, 2, b"."), (1, 1000, 3, b" ")] {
            self.digits(now.div_euclid(one).rem_euclid(of) as u64, 10, least);
            self.say(after);
        }
    }
}
