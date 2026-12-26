//! What only the debug package asks of Android (docs/parts/debug.md). It is compared with the headers like all the rest, and
//! the program for everybody has none of it.

use super::{ANativeWindow, ARect};
#[cfg(feature = "abi-table")]
use super::{plain, signature};
#[cfg(feature = "abi-table")]
use alloc::{format, string::String, vec::Vec};
use core::ffi::{c_char, c_int, c_long, c_ulong, c_void};
use core::marker::PhantomData;

structs! {
    /// `struct tm`: a date and a time of day. Month 0 is January, year 0 is 1900, and `tm_gmtoff` says by how many seconds this
    /// is ahead of UTC.
    struct Calendar {
        tm_sec: c_int,
        tm_min: c_int,
        tm_hour: c_int,
        tm_mday: c_int,
        tm_mon: c_int,
        tm_year: c_int,
        tm_wday: c_int,
        tm_yday: c_int,
        tm_isdst: c_int,
        tm_gmtoff: c_long,
        tm_zone: *const c_char,
    }

    /// `struct timespec`: a length of time.
    struct Pause {
        tv_sec: c_long,
        tv_nsec: c_long,
    }

    /// `struct sigaction`: whom the system calls when a signal comes, and how.
    struct Action {
        sa_flags: c_int,
        sa_sigaction: Option<unsafe extern "C" fn(c_int, *mut siginfo_t, *mut c_void)>,
        sa_mask: sigset_t,
        sa_restorer: Option<unsafe extern "C" fn()>,
    }

    /// Those that have to wait until the call is over, a bit each.
    struct sigset_t {
        sig: [c_ulong; 1],
    }

    /// A picture in memory: its size in pixels, how many of them a row takes there, of which kind they are, and where the first is.
    struct ANativeWindow_Buffer {
        width: i32,
        height: i32,
        stride: i32,
        format: i32,
        bits: *mut c_void,
        reserved: [u32; 6],
    }
}

functions! { android: unsafe extern "C" {
    /// How large the pictures are that are painted by hand for this window, and of which kind their pixels: 0 and 0 for the size of
    /// the window. Not 0, but below, is what was wrong, as with the next two.
    fn ANativeWindow_setBuffersGeometry(window: *mut ANativeWindow, width: i32, height: i32, format: i32) -> i32;
    /// Gives the memory for the next one. From the first time on the window belongs to the processor, and Vulkan cannot have it.
    fn ANativeWindow_lock(window: *mut ANativeWindow, picture: *mut ANativeWindow_Buffer, changed: *mut ARect) -> i32;
    /// Shows it.
    fn ANativeWindow_unlockAndPost(window: *mut ANativeWindow) -> i32;
} }

functions! { libc: unsafe extern "C" {
    /// What the clocks of this place say at a moment, in seconds since the beginning of 1970.
    fn localtime_r(moment: *const c_long, into: *mut Calendar) -> *mut Calendar;
    fn nanosleep(how_long: *const Pause, rest: *mut Pause) -> c_int;
    /// The number of this process, and that of this thread.
    fn getpid() -> c_int;
    fn gettid() -> c_int;
    /// Whom to call for a signal from now on, if that is not null, and who it was until now.
    fn sigaction(signal: c_int, action: *const Action, before: *mut Action) -> c_int;
    /// Starts another program. Returns what was wrong, or 0, and then `child` is the number of its process.
    fn posix_spawn(
        child: *mut c_int,
        file: *const c_char,
        files: *const posix_spawn_file_actions_t,
        how: *const posix_spawnattr_t,
        arguments: *const *mut c_char,
        surroundings: *const *mut c_char,
    ) -> c_int;
    fn posix_spawn_file_actions_init(files: *mut posix_spawn_file_actions_t) -> c_int;
    fn posix_spawn_file_actions_addopen(files: *mut posix_spawn_file_actions_t, number: c_int, file: *const c_char, how: c_int, who: u32) -> c_int;
    fn posix_spawn_file_actions_adddup2(files: *mut posix_spawn_file_actions_t, number: c_int, as_well: c_int) -> c_int;
    fn posix_spawn_file_actions_destroy(files: *mut posix_spawn_file_actions_t) -> c_int;
    /// The number of a process that this one has started and that has ended, and how. 0 if it is still there.
    fn waitpid(child: c_int, status: *mut c_int, how: c_int) -> c_int;
    fn kill(child: c_int, signal: c_int) -> c_int;
} }

#[cfg(not(feature = "stand-in"))]
unsafe extern "C" {
    /// Asks the system for what has this number. What follows is up to that.
    pub fn syscall(number: c_long, ...) -> c_long;
}
#[cfg(feature = "stand-in")]
pub use crate::android::stand_in::system::syscall;

opaque!(siginfo_t, posix_spawnattr_t, AThermalManager);

/// What a program that is started is to do first with its open files. (Only the library knows what this leads to.)
pub type posix_spawn_file_actions_t = *mut c_void;

function_types! { callback:
    /// Called on a thread of the system's, soon after somebody has asked for it, and with every change.
    type AThermal_StatusCallback = unsafe extern "C" fn(*mut c_void, c_int);
}

function_types! { later:
    /// Whom to ask how hot the phone is; null if there is nobody.
    type AThermal_acquireManager from 30 = unsafe extern "C" fn() -> *mut AThermalManager;
    /// Not 0 if it does not do so.
    type AThermal_registerThermalStatusListener from 30 =
        unsafe extern "C" fn(*mut AThermalManager, Option<AThermal_StatusCallback>, *mut c_void) -> c_int;
}

/// Where something is in what only the system makes, and of which nothing else is looked at.
pub struct Place<T> {
    at: usize,
    kind: PhantomData<T>,
}

impl<T: Copy> Place<T> {
    const fn at(at: usize) -> Self {
        Self { at, kind: PhantomData }
    }

    /// # Safety
    /// `from` is what this is a place in.
    pub unsafe fn read(&self, from: *const c_void) -> T {
        // SAFETY: per the contract above. The compiler of the NDK has said that something of this size is there.
        unsafe { from.cast::<u8>().add(self.at).cast::<T>().read() }
    }

    /// # Safety
    /// As above, and it is the caller's own.
    #[cfg(feature = "stand-in")]
    pub unsafe fn write(&self, into: *mut c_void, value: T) {
        // SAFETY: per the contract above.
        unsafe { into.cast::<u8>().add(self.at).cast::<T>().write(value) };
    }
}

macro_rules! places {
    ($( $(#[$doc:meta])* $name:ident: $t:ty = $of:ident.$($field:ident).+ at $at:literal; )*) => {
        $( $(#[$doc])* pub const $name: Place<$t> = Place::at($at); )*
        #[cfg(feature = "abi-table")]
        fn places(out: &mut Vec<String>) {
            $(
                let (of, field) = (stringify!($of), concat!($(".", stringify!($field)),+));
                out.push(format!("off {of}{field} {}", $at));
                out.push(format!("size (({of}*)0)->{} {}", &field[1..], size_of::<$t>()));
            )*
        }
    };
}

places! {
    /// What was wrong. It is above 0 if the processor or the system has said so, and somebody has sent the signal if not.
    SI_CODE: c_int = siginfo_t.si_code at 8;
    /// Which address was asked for, or where the instruction is.
    SI_ADDR: u64 = siginfo_t.si_addr at 16;
    /// Which process has sent it.
    SI_PID: c_int = siginfo_t.si_pid at 16;
    /// What a thread had in the registers of an ARM processor with 64 bits: x0 to x30, where its stack was, and the address of
    /// the instruction.
    REGISTERS: [u64; 31] = ucontext_t.uc_mcontext.regs at 184;
    STACK_POINTER: u64 = ucontext_t.uc_mcontext.sp at 432;
    INSTRUCTION: u64 = ucontext_t.uc_mcontext.pc at 440;
}

consts! {
    SIGILL: c_int = 4;
    SIGTRAP: c_int = 5;
    SIGABRT: c_int = 6;
    SIGBUS: c_int = 7;
    SIGFPE: c_int = 8;
    SIGSEGV: c_int = 11;
    SIGSYS: c_int = 31;

    /// Who is called hears what the system knows of it...
    SA_SIGINFO: c_int = 4;
    /// ...on the other stack of the thread, if it has one...
    SA_ONSTACK: c_int = 0x0800_0000;
    /// ...and of an address all bits, also those that say to which piece of memory it belongs.
    SA_EXPOSE_TAGBITS: c_int = 0x800;

    /// Sends a signal to a thread of this process, with all that is known of it. (ARM's processors with 64 bits have this number
    /// for it.)
    SYS_rt_tgsigqueueinfo: c_long = 240;

    SIGKILL: c_int = 9;
    /// Not to wait, but only to look.
    WNOHANG: c_int = 1;
    O_WRONLY: c_int = 1;
    O_CREAT: c_int = 0x40;
    O_TRUNC: c_int = 0x200;

    /// Red, green, blue, and how much it covers: a byte each.
    WINDOW_FORMAT_RGBA_8888: i32 = 1;

    ATHERMAL_STATUS_NONE: c_int = 0;
    ATHERMAL_STATUS_LIGHT: c_int = 1;
    ATHERMAL_STATUS_MODERATE: c_int = 2;
    ATHERMAL_STATUS_SEVERE: c_int = 3;
    ATHERMAL_STATUS_CRITICAL: c_int = 4;
    ATHERMAL_STATUS_EMERGENCY: c_int = 5;
    ATHERMAL_STATUS_SHUTDOWN: c_int = 6;
}

/// Where the library with the program is in memory.
#[cfg(all(target_os = "android", not(feature = "stand-in")))]
pub fn library() -> core::ops::Range<usize> {
    unsafe extern "C" {
        /// The linker says where its first byte is, and the first one behind it.
        static __ehdr_start: u8;
        static _end: u8;
    }
    (&raw const __ehdr_start) as usize..(&raw const _end) as usize
}
#[cfg(feature = "stand-in")]
pub use crate::android::stand_in::system::{library, without_signature};

/// The address where a function goes back to, as it is without what a newer processor of ARM's puts into its upper bits, so that
/// nobody can put another one in its place on the stack. How many bits these are only the system knows, and the processor.
#[cfg(all(target_os = "android", not(feature = "stand-in")))]
pub fn without_signature(address: u64) -> u64 {
    #[cfg(target_arch = "aarch64")]
    {
        let plain;
        // SAFETY: this is `xpaclri`, which changes x30 and nothing else. An older processor takes it for nothing to do.
        unsafe { core::arch::asm!("hint #7", inout("x30") address => plain, options(pure, nomem, nostack, preserves_flags)) };
        plain
    }
    #[cfg(not(target_arch = "aarch64"))]
    address
}

/// As [`super::table`].
#[cfg(feature = "abi-table")]
pub(super) fn table(out: &mut Vec<String>) {
    for part in [android, libc, callback, later, layouts, places, values] {
        part(out);
    }
    out.push("sig syscall fn(c_long, ...) -> c_long".into());
}
