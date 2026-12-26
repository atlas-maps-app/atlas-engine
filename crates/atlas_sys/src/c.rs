//! The system's own functions, as the headers of macOS, Linux and Android declare them, and the
//! numbers they are called with where these differ. Only this crate calls them.
//!
//! (`docs/parts/sys.md` says how the declarations were compared with the headers.)

use core::cell::UnsafeCell;
use core::ffi::{c_char, c_double, c_int, c_long, c_uint, c_void};
use core::time::Duration;

/// A place in a file. Files may have more than 4 GB, where addresses have 32 bits as well.
pub type Offset = i64;

/// `struct timespec`.
#[repr(C)]
pub struct Moment {
    pub seconds: c_long,
    pub nanoseconds: c_long,
}

impl From<Duration> for Moment {
    fn from(time: Duration) -> Self {
        Self { seconds: time.as_secs() as c_long, nanoseconds: time.subsec_nanos() as c_long }
    }
}

/// `struct stat`, what the system knows of a file: here no more than what kind of file it is. The
/// room behind that is larger than what any of the systems fills.
#[repr(C)]
pub struct About {
    before: [u8; MODE_AT],
    pub mode: Mode,
    after: [u64; 18],
}

impl About {
    pub const NOTHING: Self = Self { before: [0; MODE_AT], mode: 0, after: [0; 18] };
}

/// Room for one of the things that the system makes threads and locks of, which only its own functions look
/// into. On none of the systems one of them is larger.
#[repr(C)]
pub struct Object(UnsafeCell<[u64; 8]>);

impl Object {
    pub const fn new() -> Self {
        Self(UnsafeCell::new([0; 8]))
    }
    pub const fn get(&self) -> *mut Self {
        self.0.get().cast()
    }
}

/// `pthread_mutex_t`, `pthread_cond_t`, and how each of them and a thread are wanted.
pub type Lock = Object;
pub type HowLock = Object;
pub type Condition = Object;
pub type HowCondition = Object;
pub type HowThread = Object;
/// `pthread_t`: an address or a number, but always as large as an address.
pub type ThreadId = usize;
/// The address of a function that a signal calls, or a number instead.
pub type Handler = usize;

#[cfg(target_vendor = "apple")]
mod own {
    use super::*;

    pub type Mode = u16;
    /// The same for something that is made.
    pub type NewMode = u16;
    /// Where it is in `struct stat`.
    pub const MODE_AT: usize = 4;
    pub type Clock = c_uint;
    pub type ThreadKey = core::ffi::c_ulong;

    pub const O_APPEND: c_int = 0x8;
    pub const O_CREAT: c_int = 0x200;
    pub const O_TRUNC: c_int = 0x400;
    pub const O_EXCL: c_int = 0x800;
    pub const O_CLOEXEC: c_int = 0x100_0000;
    pub const EWOULDBLOCK: c_int = 35;
    pub const ETIMEDOUT: c_int = 60;
    pub const PTHREAD_MUTEX_ERRORCHECK: c_int = 1;
    pub const CLOCK_UPTIME_RAW: Clock = 8;
    /// Counts on while the clock on the wall is set, and stands still while the machine sleeps.
    pub const CLOCK_STEADY: Clock = CLOCK_UPTIME_RAW;

    /// Both of `__sincos_stret`'s results, which it returns in two registers.
    #[repr(C)]
    pub struct SinCos {
        pub sin: c_double,
        pub cos: c_double,
    }

    #[link(name = "System")]
    unsafe extern "C" {
        #[link_name = "__error"]
        pub fn errno() -> *mut c_int;
        // (The name without it fills the `struct stat` of 32 bits, long ago.)
        #[cfg_attr(target_arch = "x86_64", link_name = "stat$INODE64")]
        pub fn stat(path: *const c_char, about: *mut About) -> c_int;
        pub fn open(path: *const c_char, flags: c_int, ...) -> c_int;
        pub fn lseek(file: c_int, offset: Offset, from: c_int) -> Offset;
        pub fn pread(file: c_int, into: *mut c_void, most: usize, at: Offset) -> isize;
        pub fn strerror_r(error: c_int, text: *mut c_char, room: usize) -> c_int;
        pub fn _NSGetExecutablePath(path: *mut c_char, room: *mut u32) -> c_int;
        pub fn pthread_setname_np(name: *const c_char) -> c_int;
        /// This one is told how long, and not until when.
        #[link_name = "pthread_cond_timedwait_relative_np"]
        pub fn pthread_cond_timedwait(changed: *mut Condition, lock: *mut Lock, at_most: *const Moment) -> c_int;
        pub fn __sincos_stret(x: c_double) -> SinCos;
    }
}

#[cfg(not(target_vendor = "apple"))]
mod own {
    use super::*;

    pub type Mode = c_uint;
    /// The same for something that is made.
    #[cfg(all(target_os = "android", target_pointer_width = "32"))]
    pub type NewMode = u16;
    #[cfg(not(all(target_os = "android", target_pointer_width = "32")))]
    pub type NewMode = c_uint;
    /// Where it is in `struct stat`.
    #[cfg(any(target_arch = "aarch64", target_arch = "arm", target_arch = "x86", target_arch = "riscv64"))]
    pub const MODE_AT: usize = 16;
    #[cfg(target_arch = "x86_64")]
    pub const MODE_AT: usize = 24;
    pub type Clock = c_int;
    #[cfg(target_os = "android")]
    pub type ThreadKey = c_int;
    #[cfg(not(target_os = "android"))]
    pub type ThreadKey = c_uint;

    pub const O_CREAT: c_int = 0x40;
    pub const O_EXCL: c_int = 0x80;
    pub const O_TRUNC: c_int = 0x200;
    pub const O_APPEND: c_int = 0x400;
    pub const O_CLOEXEC: c_int = 0x8_0000;
    pub const EWOULDBLOCK: c_int = 11;
    pub const ETIMEDOUT: c_int = 110;
    pub const PTHREAD_MUTEX_ERRORCHECK: c_int = 2;
    pub const CLOCK_MONOTONIC: Clock = 1;
    /// Counts on while the clock on the wall is set, and stands still while the machine sleeps.
    pub const CLOCK_STEADY: Clock = CLOCK_MONOTONIC;

    #[link(name = "c")]
    #[link(name = "m")]
    // (Before its version 2.34 GNU's library had these functions in another file. It still is there, and empty.)
    #[cfg_attr(target_env = "gnu", link(name = "pthread"))]
    unsafe extern "C" {
        #[cfg_attr(target_os = "android", link_name = "__errno")]
        #[cfg_attr(not(target_os = "android"), link_name = "__errno_location")]
        pub fn errno() -> *mut c_int;
        // The names that take 64 bits for a place in a file, whatever the processor has. (In musl all do.)
        #[cfg_attr(all(target_pointer_width = "32", not(target_env = "musl")), link_name = "stat64")]
        pub fn stat(path: *const c_char, about: *mut About) -> c_int;
        #[cfg_attr(all(target_pointer_width = "32", not(target_env = "musl")), link_name = "open64")]
        pub fn open(path: *const c_char, flags: c_int, ...) -> c_int;
        #[cfg_attr(all(target_pointer_width = "32", not(target_env = "musl")), link_name = "lseek64")]
        pub fn lseek(file: c_int, offset: Offset, from: c_int) -> Offset;
        #[cfg_attr(all(target_pointer_width = "32", not(target_env = "musl")), link_name = "pread64")]
        pub fn pread(file: c_int, into: *mut c_void, most: usize, at: Offset) -> isize;
        // (GNU's own function of this name returns the text instead.)
        #[cfg_attr(target_env = "gnu", link_name = "__xpg_strerror_r")]
        pub fn strerror_r(error: c_int, text: *mut c_char, room: usize) -> c_int;
        pub fn readlink(path: *const c_char, into: *mut c_char, room: usize) -> isize;
        pub fn pthread_self() -> ThreadId;
        pub fn pthread_setname_np(thread: ThreadId, name: *const c_char) -> c_int;
        pub fn pthread_condattr_init(how: *mut HowCondition) -> c_int;
        pub fn pthread_condattr_setclock(how: *mut HowCondition, clock: Clock) -> c_int;
        pub fn pthread_condattr_destroy(how: *mut HowCondition) -> c_int;
        pub fn pthread_cond_timedwait(changed: *mut Condition, lock: *mut Lock, until: *const Moment) -> c_int;
        pub fn sincos(x: c_double, sin: *mut c_double, cos: *mut c_double);
    }
}

pub use own::*;

/// What a question by HTTPS takes (`connection.rs`): Network.framework makes the connection and keeps it secret,
/// Security judges the certificate, and the system's queues call what is said to them.
#[cfg(target_os = "macos")]
#[allow(non_upper_case_globals)] // they have the names that the headers give them
mod connection {
    use super::*;
    use crate::connection::Closure;

    // Things that the system counts: whoever has made or copied one gives it back once.
    pub type Endpoint = *mut c_void;
    pub type Parameters = *mut c_void;
    pub type Privacy = *mut c_void;
    pub type Connection = *mut c_void;
    pub type Context = *mut c_void;
    pub type Failure = *mut c_void;
    pub type ProtocolOptions = *mut c_void;
    pub type SecretOptions = *mut c_void;
    pub type Metadata = *mut c_void;
    pub type Shown = *mut c_void;
    pub type Trust = *mut c_void;
    pub type Reason = *mut c_void;
    pub type Queue = *mut c_void;
    pub type HowQueue = *mut c_void;
    pub type Data = *mut c_void;
    pub type Dispatched = *mut c_void;

    // Closures of C, which it calls blocks: what the system calls gets the closure itself first, and then what the headers
    // say. (How one lies in memory is in `connection.rs`. That is a promise of the compiler's, and in no header.)
    pub type Itself = *const c_void;
    pub type ToConfigure = unsafe extern "C" fn(Itself, ProtocolOptions);
    pub type ToJudge = unsafe extern "C" fn(Itself, Metadata, Shown, *const Closure<ToSay>);
    pub type ToSay = unsafe extern "C" fn(Itself, bool);
    pub type WhenChanged = unsafe extern "C" fn(Itself, State, Failure);
    pub type WhenSent = unsafe extern "C" fn(Itself, Failure);
    pub type WhenReceived = unsafe extern "C" fn(Itself, Data, Context, bool, Failure);
    pub type ToFree = unsafe extern "C" fn(Itself);

    pub type State = c_uint;
    pub type Domain = c_uint;
    pub type Version = u16;
    pub const nw_connection_state_waiting: State = 1;
    pub const nw_connection_state_ready: State = 3;
    pub const nw_connection_state_failed: State = 4;
    pub const nw_error_domain_posix: Domain = 1;
    pub const nw_error_domain_dns: Domain = 2;
    pub const nw_error_domain_tls: Domain = 3;
    pub const tls_protocol_version_TLSv12: Version = 0x303;
    pub const EPERM: c_int = 1;
    pub const EADDRNOTAVAIL: c_int = 49;
    pub const ENETDOWN: c_int = 50;
    pub const ENETUNREACH: c_int = 51;
    pub const EHOSTDOWN: c_int = 64;
    pub const EHOSTUNREACH: c_int = 65;

    #[link(name = "Network", kind = "framework")]
    unsafe extern "C" {
        pub static _nw_parameters_configure_protocol_default_configuration: *const Closure<ToConfigure>;
        pub static _nw_content_context_default_message: Context;
        pub fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> Endpoint;
        pub fn nw_parameters_create_secure_tcp(tls: *const Closure<ToConfigure>, tcp: *const Closure<ToConfigure>) -> Parameters;
        pub fn nw_parameters_set_privacy_context(parameters: Parameters, privacy: Privacy);
        pub fn nw_privacy_context_create(name: *const c_char) -> Privacy;
        pub fn nw_privacy_context_disable_logging(privacy: Privacy);
        pub fn nw_privacy_context_flush_cache(privacy: Privacy);
        pub fn nw_tls_copy_sec_protocol_options(options: ProtocolOptions) -> SecretOptions;
        pub fn nw_connection_create(endpoint: Endpoint, parameters: Parameters) -> Connection;
        pub fn nw_connection_set_queue(connection: Connection, queue: Queue);
        pub fn nw_connection_set_state_changed_handler(connection: Connection, call: *const Closure<WhenChanged>);
        pub fn nw_connection_start(connection: Connection);
        pub fn nw_connection_send(connection: Connection, data: Data, context: Context, whole: bool, call: *const Closure<WhenSent>);
        pub fn nw_connection_receive(connection: Connection, least: u32, most: u32, call: *const Closure<WhenReceived>);
        pub fn nw_connection_cancel(connection: Connection);
        pub fn nw_error_get_error_domain(failure: Failure) -> Domain;
        pub fn nw_error_get_error_code(failure: Failure) -> c_int;
        pub fn nw_release(object: *mut c_void);
    }

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        pub fn sec_protocol_options_set_tls_server_name(options: SecretOptions, name: *const c_char);
        pub fn sec_protocol_options_set_min_tls_protocol_version(options: SecretOptions, version: Version);
        pub fn sec_protocol_options_set_tls_tickets_enabled(options: SecretOptions, yes: bool);
        pub fn sec_protocol_options_set_tls_resumption_enabled(options: SecretOptions, yes: bool);
        pub fn sec_protocol_options_set_verify_block(options: SecretOptions, call: *const Closure<ToJudge>, queue: Queue);
        pub fn sec_release(object: *mut c_void);
        pub fn sec_trust_copy_ref(shown: Shown) -> Trust;
        pub fn SecTrustSetNetworkFetchAllowed(trust: Trust, yes: u8) -> i32;
        pub fn SecTrustEvaluateWithError(trust: Trust, why: *mut Reason) -> bool;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        pub fn CFRelease(object: *const c_void);
    }

    #[link(name = "System")]
    unsafe extern "C" {
        /// What a block that is on the stack begins with.
        pub static _NSConcreteStackBlock: [*mut c_void; 32];
        pub fn dispatch_queue_create(name: *const c_char, how: HowQueue) -> Queue;
        pub fn dispatch_data_create(bytes: *const c_void, count: usize, queue: Queue, free: *const Closure<ToFree>) -> Data;
        pub fn dispatch_data_create_map(data: Data, bytes: *mut *const c_void, count: *mut usize) -> Data;
        pub fn dispatch_release(object: Dispatched);
    }
}

#[cfg(target_os = "macos")]
pub use connection::*;

pub const O_RDONLY: c_int = 0;
pub const O_WRONLY: c_int = 1;
pub const O_RDWR: c_int = 2;
pub const F_GETFD: c_int = 1;
pub const LOCK_EX: c_int = 2;
pub const LOCK_NB: c_int = 4;
pub const SEEK_END: c_int = 2;
/// The bits of a mode that say what kind of file it is, and how an ordinary one has them.
pub const S_IFMT: Mode = 0o170000;
pub const S_IFREG: Mode = 0o100000;
pub const CLOCK_REALTIME: Clock = 0;
pub const SIGPIPE: c_int = 13;
pub const SIG_IGN: Handler = 1;

pub const ENOENT: c_int = 2;
pub const EEXIST: c_int = 17;
pub const EINTR: c_int = 4;
pub const EIO: c_int = 5;
pub const EBADF: c_int = 9;
pub const EINVAL: c_int = 22;
pub const ENOSPC: c_int = 28;
pub const EPIPE: c_int = 32;

unsafe extern "C" {
    pub fn malloc(size: usize) -> *mut c_void;
    pub fn calloc(count: usize, size: usize) -> *mut c_void;
    pub fn realloc(block: *mut c_void, size: usize) -> *mut c_void;
    pub fn free(block: *mut c_void);
    pub fn posix_memalign(block: *mut *mut c_void, align: usize, size: usize) -> c_int;

    pub fn close(file: c_int) -> c_int;
    pub fn write(file: c_int, bytes: *const c_void, count: usize) -> isize;
    pub fn fcntl(file: c_int, what: c_int, ...) -> c_int;
    pub fn fsync(file: c_int) -> c_int;
    pub fn flock(file: c_int, how: c_int) -> c_int;
    pub fn mkdir(path: *const c_char, mode: NewMode) -> c_int;
    pub fn rename(from: *const c_char, to: *const c_char) -> c_int;
    pub fn unlink(path: *const c_char) -> c_int;

    pub fn clock_gettime(clock: Clock, into: *mut Moment) -> c_int;
    pub fn getenv(name: *const c_char) -> *mut c_char;
    pub fn signal(number: c_int, handler: Handler) -> Handler;
    pub fn abort() -> !;

    pub fn pthread_key_create(key: *mut ThreadKey, end: Option<unsafe extern "C" fn(*mut c_void)>) -> c_int;
    pub fn pthread_key_delete(key: ThreadKey) -> c_int;
    pub fn pthread_getspecific(key: ThreadKey) -> *mut c_void;
    pub fn pthread_setspecific(key: ThreadKey, value: *const c_void) -> c_int;

    pub fn pthread_attr_init(how: *mut HowThread) -> c_int;
    pub fn pthread_attr_setstacksize(how: *mut HowThread, size: usize) -> c_int;
    pub fn pthread_attr_destroy(how: *mut HowThread) -> c_int;
    pub fn pthread_create(
        thread: *mut ThreadId,
        how: *const HowThread,
        work: extern "C" fn(*mut c_void) -> *mut c_void,
        with: *mut c_void,
    ) -> c_int;
    pub fn pthread_join(thread: ThreadId, result: *mut *mut c_void) -> c_int;
    pub fn pthread_detach(thread: ThreadId) -> c_int;
    pub fn pthread_mutexattr_init(how: *mut HowLock) -> c_int;
    pub fn pthread_mutexattr_settype(how: *mut HowLock, kind: c_int) -> c_int;
    pub fn pthread_mutexattr_destroy(how: *mut HowLock) -> c_int;
    pub fn pthread_mutex_init(lock: *mut Lock, how: *const HowLock) -> c_int;
    pub fn pthread_mutex_lock(lock: *mut Lock) -> c_int;
    pub fn pthread_mutex_unlock(lock: *mut Lock) -> c_int;
    pub fn pthread_mutex_destroy(lock: *mut Lock) -> c_int;
    pub fn pthread_cond_init(changed: *mut Condition, how: *const HowCondition) -> c_int;
    pub fn pthread_cond_wait(changed: *mut Condition, lock: *mut Lock) -> c_int;
    pub fn pthread_cond_broadcast(changed: *mut Condition) -> c_int;
    pub fn pthread_cond_destroy(changed: *mut Condition) -> c_int;

    // The system's maths library.
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    pub fn sqrt(x: c_double) -> c_double;
    pub fn floor(x: c_double) -> c_double;
    pub fn ceil(x: c_double) -> c_double;
    pub fn round(x: c_double) -> c_double;
    pub fn sin(x: c_double) -> c_double;
    pub fn cos(x: c_double) -> c_double;
    pub fn tan(x: c_double) -> c_double;
    pub fn asin(x: c_double) -> c_double;
    pub fn acos(x: c_double) -> c_double;
    pub fn atan(x: c_double) -> c_double;
    pub fn atan2(y: c_double, x: c_double) -> c_double;
    pub fn hypot(x: c_double, y: c_double) -> c_double;
    pub fn exp(x: c_double) -> c_double;
    pub fn exp2(x: c_double) -> c_double;
    pub fn expm1(x: c_double) -> c_double;
    pub fn log(x: c_double) -> c_double;
    pub fn log2(x: c_double) -> c_double;
    pub fn pow(x: c_double, y: c_double) -> c_double;
}

/// What the last function that failed on this thread says why.
pub fn last_error() -> c_int {
    // SAFETY: the system gives the address of this thread's own number, which is always there.
    unsafe { *errno() }
}
