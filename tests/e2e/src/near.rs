//! Servers on this machine for whoever asks somebody by HTTPS, and a fence around them, so that nothing gets any
//! further. (Only a Mac has all of this, as only a Mac has a connection.)
//!
//! * **The server** is the system's own way to answer by HTTPS (Network.framework), with a certificate that is made anew in
//!   each run, by an authority that is made anew as well. It listens at 127.0.0.1, where nobody but this machine gets to,
//!   and each time it is looked at whether that is so ([`doors`]). It takes its key out of a file of the test's, and
//!   into no keychain: it is behind a fence without a way to any. In front of it is a [`Server`] of ours, which hands every byte on and keeps it: what a
//!   test looks at is what has really left the program.
//! * **The fence** is `sandbox-exec`: whoever is behind it reaches this machine and nobody else, and gets no name turned
//!   into an address.
//! * **In between** is a small library that the loader puts into the program (`DYLD_INSERT_LIBRARIES`). It leads the one
//!   who wants to talk to `kp.gfz.de` to the server here, and lets the certificate be judged as if our authority were a
//!   known one, in this process only: the system's list of authorities stays as it is. It writes down what it did,
//!   whether the system may ask others about the certificate at that moment, and which threads the program starts. So the
//!   program can be the one that ships, without a word in it that is for tests.
//!
//! On a phone it is Java that has the connection. A program that is built for that can ask by the Java of this machine
//! ([`Fenced::by_java`]), behind the same fence. Java is told of our authority and of the server's address by options that every Java
//! has, and the library in between leads it to the right port.

use crate::source::artefacts;
use atlas_gate::ask::Ask;
use atlas_live::{Https, Nothing, Wire};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, ExitCode, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{JoinHandle, sleep, spawn};
use std::time::{Duration, Instant};

/// Who is asked.
pub const HOST: &str = "kp.gfz.de";

/// A moment for which there is a question: noon on 25 December 2026.
pub const MOMENT: i64 = 20_812 * 86_400 + 12 * 3600;

/// What is behind the fence, and what is not.
const FENCE: &str = r#"(version 1)
(allow default)
(deny network*)
(allow network-outbound (remote ip "localhost:*"))
(allow network-bind (local ip "localhost:*"))
(allow network-inbound (local ip "localhost:*"))
(deny mach-lookup (global-name "com.apple.dnssd.service"))
"#;

/// What is put in between.
const BETWEEN: &str = r#"
use std::ffi::{CStr, CString, c_char, c_void};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, Ordering::SeqCst};
type Any = *mut c_void;
#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> Any;
    fn nw_connection_receive(connection: Any, least: u32, most: u32, then: Then);
    fn nw_connection_set_state_changed_handler(connection: Any, news: *mut News);
    fn nw_connection_cancel(connection: Any);
    fn nw_connection_start(connection: Any);
}
#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTrustEvaluateWithError(trust: Any, why: *mut Any) -> bool;
    fn SecTrustSetAnchorCertificates(trust: Any, all: Any) -> i32;
    fn SecTrustGetNetworkFetchAllowed(trust: Any, allowed: *mut u8) -> i32;
    fn SecCertificateCreateWithData(memory: Any, data: Any) -> Any;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: [Any; 5];
    fn CFDataCreate(memory: Any, bytes: *const u8, count: isize) -> Any;
    fn CFArrayCreate(memory: Any, all: *const Any, count: isize, how: *const c_void) -> Any;
}
/// A closure that wants to know what has come: what it is, two numbers, and what is called.
#[repr(C)]
struct Closure(Any, i32, i32, unsafe extern "C" fn(Then, Any, Any, bool, Any));
type Then = *mut Closure;
/// One that wants to know how far a connection is.
#[repr(C)]
struct News(Any, i32, i32, unsafe extern "C" fn(*mut News, i32, Any));
/// With NEAR_WAVERS the system says "waiting" (1), and that the server is there (3) right after it, before anybody can have looked.
unsafe extern "C" fn tells(connection: Any, news: *mut News) {
    unsafe {
        nw_connection_set_state_changed_handler(connection, news);
        if std::env::var_os("NEAR_WAVERS").is_some() {
            [1, 3].map(|state| ((*news).3)(news, state, std::ptr::null_mut()));
        }
    }
}
/// With NEAR_DOZES whoever asks is held up for two seconds when the connection has just begun, as if the machine had slept. When he looks
/// for the first time the server is there already.
unsafe extern "C" fn starts(connection: Any) {
    unsafe { nw_connection_start(connection) };
    if std::env::var_os("NEAR_DOZES").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}
/// And then it closes nothing at once, so that a question that was given to it has the time to get out.
unsafe extern "C" fn closes(connection: Any) {
    if std::env::var_os("NEAR_WAVERS").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    unsafe { nw_connection_cancel(connection) }
}
/// With NEAR_POURS there is one byte and the end at once, and more comes later: what the system does after a reset, if it still has
/// something. It comes when it does most harm, and not by chance: each time that whoever asks has let go of the lock that this
/// byte was noted under, there is one more before he goes on.
unsafe extern "C" fn receives(connection: Any, least: u32, most: u32, then: Then) {
    if std::env::var_os("NEAR_POURS").is_none() {
        return unsafe { nw_connection_receive(connection, least, most, then) };
    }
    NOTED.store(std::ptr::null_mut(), SeqCst);
    let before = POURS.swap(unsafe { _Block_copy(then.cast()) }, SeqCst);
    if !before.is_null() {
        unsafe { _Block_release(before) };
    }
    pours();
}
/// Who gets what comes, the lock that he notes it under, and whether he is just doing so.
static POURS: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static NOTED: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static NOTES: AtomicBool = AtomicBool::new(false);
fn pours() {
    let (then, none) = (POURS.load(SeqCst) as Then, std::ptr::null_mut());
    NOTES.store(true, SeqCst);
    unsafe {
        let byte = dispatch_data_create(b"a".as_ptr(), 1, none, none);
        ((*then).3)(then, byte, none, true, none);
        dispatch_release(byte);
    }
    NOTES.store(false, SeqCst);
}
/// (Only the first thread asks here, and all of this happens in it.)
unsafe extern "C" fn lets_go(lock: Any) -> i32 {
    let ours = !POURS.load(SeqCst).is_null() && unsafe { pthread_main_np() } == 1;
    let notes = ours && NOTES.load(SeqCst);
    if notes {
        NOTED.store(lock, SeqCst);
    }
    let done = unsafe { pthread_mutex_unlock(lock) };
    if ours && !notes && NOTED.load(SeqCst) == lock {
        pours();
    }
    done
}
unsafe extern "C" {
    fn pthread_mutex_unlock(lock: Any) -> i32;
    fn pthread_main_np() -> i32;
}
unsafe extern "C" {
    fn _Block_copy(closure: Any) -> Any;
    fn _Block_release(closure: Any);
    fn dispatch_data_create(bytes: *const u8, count: usize, queue: Any, free: Any) -> Any;
    fn dispatch_release(it: Any);
}
unsafe extern "C" {
    fn sendmsg(file: i32, message: Any, how: i32) -> isize;
    fn recvmsg(file: i32, message: Any, how: i32) -> isize;
    fn __error() -> *mut i32;
}
/// Where the question has gone out.
static OUT: AtomicI32 = AtomicI32::new(-1);
/// 151 bytes in a record of their own, and what makes them secret: 17 bytes, or 16 or 24 in the older version.
unsafe extern "C" fn sends(file: i32, message: Any, how: i32) -> isize {
    let sent = unsafe { sendmsg(file, message, how) };
    if [151 + 17, 151 + 16, 151 + 24].contains(&(sent - 5)) {
        OUT.store(file, SeqCst);
    }
    sent
}
/// NEAR_FAILS is what goes wrong instead of the answer, by its number.
unsafe extern "C" fn hears(file: i32, message: Any, how: i32) -> isize {
    if OUT.load(SeqCst) == file {
        if let Some(why) = std::env::var("NEAR_FAILS").ok().and_then(|why| why.parse().ok()) {
            unsafe { *__error() = why };
            return -1;
        }
    }
    unsafe { recvmsg(file, message, how) }
}
/// With NEAR_OPEN the fence has a hole, or is none. Then nobody gets out all the same: whoever begins a connection comes to a port of this
/// machine. With NEAR_JAVA whoever wants to talk to the one for HTTPS here, and nowhere else, comes to that port as well.
unsafe extern "C" fn begins(file: i32, to: *const u8, length: u32) -> i32 {
    // (How long an address is, and its kind: 2 for the internet, 30 for the newer one. Others are of this machine.)
    let kind = unsafe { *to.add(1) };
    let there = if [2, 30].contains(&kind) { unsafe { std::slice::from_raw_parts(to, 8) } } else { &[] };
    let of_java = kind == 2 && there[2..] == [1, 187, 127, 0, 0, 1] && std::env::var_os("NEAR_JAVA").is_some();
    if there.is_empty() || !of_java && std::env::var_os("NEAR_OPEN").is_none() {
        return unsafe { connect(file, to, length) };
    }
    let what = if of_java { "led from" } else { "kept from" };
    said(format!("{what} {:?} {}", &there[4..], u16::from_be_bytes([there[2], there[3]])));
    let port = std::env::var("NEAR_PORT").expect("NEAR_PORT").parse::<u16>().expect("a port").to_be_bytes();
    let here = [16, 2, port[0], port[1], 127, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0u8];
    unsafe { connect(file, here.as_ptr(), 16) }
}
unsafe extern "C" {
    fn connect(file: i32, to: *const u8, length: u32) -> i32;
}
unsafe extern "C" {
    fn pthread_setname_np(name: *const c_char) -> i32;
    fn atexit(then: extern "C" fn()) -> i32;
}
/// With NEAR_JAVA it is said if the program ends as usual: it should not (`atlas_sys::java::leave`).
extern "C" fn looks_how_it_ends() {
    extern "C" fn as_usual() {
        said("ends as usual".to_string());
    }
    if std::env::var_os("NEAR_JAVA").is_some() {
        unsafe { atexit(as_usual) };
    }
}
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static FIRST: extern "C" fn() = looks_how_it_ends;
fn said(what: String) {
    let file = std::env::var_os("NEAR_SAID").expect("NEAR_SAID");
    let mut file = std::fs::OpenOptions::new().append(true).create(true).open(file).expect("open NEAR_SAID");
    file.write_all(format!("{what}\n").as_bytes()).expect("write NEAR_SAID");
}
unsafe extern "C" fn led(host: *const c_char, port: *const c_char) -> Any {
    let named = unsafe { [host, port].map(|text| CStr::from_ptr(text).to_str().expect("a name")) };
    said(format!("to {} {}", named[0], named[1]));
    let [host, port] = ["NEAR_HOST", "NEAR_PORT"].map(|to| CString::new(std::env::var(to).expect(to)).expect(to));
    unsafe { nw_endpoint_create_host(host.as_ptr(), port.as_ptr()) }
}
unsafe extern "C" fn judged(trust: Any, why: *mut Any) -> bool {
    let none = std::ptr::null_mut();
    if let Some(root) = std::env::var_os("NEAR_ROOT") {
        let root = std::fs::read(root).expect("read NEAR_ROOT");
        unsafe {
            let root = SecCertificateCreateWithData(none, CFDataCreate(none, root.as_ptr(), root.len() as isize));
            assert!(!root.is_null(), "NEAR_ROOT is no certificate");
            let how = (&raw const kCFTypeArrayCallBacks).cast();
            assert_eq!(SecTrustSetAnchorCertificates(trust, CFArrayCreate(none, &root, 1, how)), 0);
        }
    }
    let mut allowed = 1;
    if unsafe { SecTrustGetNetworkFetchAllowed(trust, &mut allowed) } != 0 || allowed != 0 {
        said("others may be asked about it".to_string());
    }
    let good = unsafe { SecTrustEvaluateWithError(trust, why) };
    said(format!("judged {good}"));
    good
}
unsafe extern "C" fn named(name: *const c_char) -> i32 {
    let text = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    if text.starts_with("atlas-") {
        said(format!("thread {text}"));
    }
    unsafe { pthread_setname_np(name) }
}
#[repr(C)]
struct Instead(*const c_void, *const c_void);
unsafe impl Sync for Instead {}
#[used]
#[unsafe(link_section = "__DATA,__interpose")]
static INSTEAD: [Instead; 11] = [
    Instead(lets_go as *const c_void, pthread_mutex_unlock as *const c_void),
    Instead(begins as *const c_void, connect as *const c_void),
    Instead(closes as *const c_void, nw_connection_cancel as *const c_void),
    Instead(starts as *const c_void, nw_connection_start as *const c_void),
    Instead(sends as *const c_void, sendmsg as *const c_void),
    Instead(hears as *const c_void, recvmsg as *const c_void),
    Instead(tells as *const c_void, nw_connection_set_state_changed_handler as *const c_void),
    Instead(receives as *const c_void, nw_connection_receive as *const c_void),
    Instead(named as *const c_void, pthread_setname_np as *const c_void),
    Instead(led as *const c_void, nw_endpoint_create_host as *const c_void),
    Instead(judged as *const c_void, SecTrustEvaluateWithError as *const c_void),
];
"#;

/// What is behind this fence is reached by nobody but this machine, reaches nobody, and does not get to any keychain. (That alone would
/// not keep others out. For this fence "localhost" is each address that this machine has, also the one in its network.)
const FENCE_OF_THE_SERVER: &str = r#"(version 1)
(allow default)
(deny network*)
(allow network-bind (local ip "localhost:*"))
(allow network-inbound (local ip "localhost:*"))
(deny mach-lookup (global-name "com.apple.dnssd.service") (global-name "com.apple.SecurityServer")
    (global-name "com.apple.securityd") (global-name "com.apple.securityd.xpc") (global-name "com.apple.secd"))
(deny file* (regex #"/Library/Keychains"))
"#;

/// The server: `serves KEY.p12 VERSION`. It says at which port it listens, in a line of its own among what goes wrong, and takes one
/// connection. What it hears it writes to its output, and what it is to say comes from its input, whose end is the end of the
/// connection. With `look` for a version it only looks whether this Mac can do that.
const SERVES: &str = r##"
use std::ffi::{c_char, c_void};
use std::io::{Read, Write};
use std::process::exit;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, AtomicU16, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};

type Any = *mut c_void;
#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    static _nw_parameters_configure_protocol_default_configuration: Any;
    static _nw_content_context_default_message: Any;
    fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> Any;
    fn nw_parameters_create_secure_tcp(tls: Any, tcp: Any) -> Any;
    fn nw_parameters_set_local_endpoint(parameters: Any, endpoint: Any);
    fn nw_tls_copy_sec_protocol_options(options: Any) -> Any;
    fn nw_listener_create(parameters: Any) -> Any;
    fn nw_listener_set_queue(listener: Any, queue: Any);
    fn nw_listener_set_state_changed_handler(listener: Any, handler: Any);
    fn nw_listener_set_new_connection_handler(listener: Any, handler: Any);
    fn nw_listener_get_port(listener: Any) -> u16;
    fn nw_listener_start(listener: Any);
    fn nw_connection_set_queue(connection: Any, queue: Any);
    fn nw_connection_set_state_changed_handler(connection: Any, handler: Any);
    fn nw_connection_start(connection: Any);
    fn nw_connection_cancel(connection: Any);
    fn nw_connection_receive(connection: Any, least: u32, most: u32, then: Any);
    fn nw_connection_send(connection: Any, data: Any, context: Any, complete: bool, then: Any);
    fn nw_retain(it: Any) -> Any;
    fn nw_error_get_error_code(failure: Any) -> i32;
}
#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecImportExportPassphrase: Any;
    static kSecImportItemIdentity: Any;
    fn SecPKCS12Import(data: Any, options: Any, items: *mut Any) -> i32;
    fn sec_identity_create(identity: Any) -> Any;
    fn sec_protocol_options_set_local_identity(options: Any, identity: Any);
    fn sec_protocol_options_set_min_tls_protocol_version(options: Any, version: u16);
    fn sec_protocol_options_set_max_tls_protocol_version(options: Any, version: u16);
    fn sec_protocol_options_set_tls_tickets_enabled(options: Any, on: bool);
    fn sec_protocol_options_set_tls_resumption_enabled(options: Any, on: bool);
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: Any;
    static kCFTypeDictionaryKeyCallBacks: [Any; 6];
    static kCFTypeDictionaryValueCallBacks: [Any; 5];
    fn CFDataCreate(memory: Any, bytes: *const u8, count: isize) -> Any;
    fn CFStringCreateWithCString(memory: Any, text: *const c_char, encoding: u32) -> Any;
    fn CFDictionaryCreate(memory: Any, keys: *const Any, values: *const Any, count: isize, k: *const c_void, v: *const c_void) -> Any;
    fn CFDictionaryGetValue(all: Any, key: Any) -> Any;
    fn CFArrayGetCount(all: Any) -> isize;
    fn CFArrayGetValueAtIndex(all: Any, at: isize) -> Any;
}
unsafe extern "C" {
    static _NSConcreteGlobalBlock: [Any; 32];
    fn dlsym(library: Any, name: *const c_char) -> Any;
    fn dispatch_queue_create(name: *const c_char, how: Any) -> Any;
    fn dispatch_data_create(bytes: *const u8, count: usize, queue: Any, free: Any) -> Any;
    fn dispatch_data_create_map(data: Any, bytes: *mut *const u8, count: *mut usize) -> Any;
    fn dispatch_release(it: Any);
}

// Closures as the system wants them, that know nothing of their own: what they need is below.
#[repr(C)]
struct Size(usize, usize);
#[repr(C)]
struct Block(*const c_void, i32, i32, *const c_void, *const Size);
unsafe impl Sync for Block {}
static SIZE: Size = Size(0, size_of::<Block>());
macro_rules! block {
    ($what:expr) => {{
        static IT: Block = Block((&raw const _NSConcreteGlobalBlock).cast(), 1 << 28, 0, $what as *const c_void, &SIZE);
        (&raw const IT).cast_mut().cast::<c_void>()
    }};
}

static IDENTITY: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static LISTENER: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static CONNECTION: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static VERSION: AtomicU16 = AtomicU16::new(0);
static SENT: OnceLock<(Mutex<Sender<bool>>, Mutex<Receiver<bool>>)> = OnceLock::new();

// What is known of a failure goes to the test, which shows it if it cares.
fn fails(why: &str) -> ! {
    eprintln!("{why}");
    exit(1)
}

unsafe extern "C" fn configure(_: Any, options: Any) {
    unsafe {
        let options = nw_tls_copy_sec_protocol_options(options);
        sec_protocol_options_set_local_identity(options, IDENTITY.load(SeqCst));
        sec_protocol_options_set_min_tls_protocol_version(options, VERSION.load(SeqCst));
        sec_protocol_options_set_max_tls_protocol_version(options, VERSION.load(SeqCst));
        sec_protocol_options_set_tls_tickets_enabled(options, true);
        sec_protocol_options_set_tls_resumption_enabled(options, true);
    }
}
fn number(failure: Any) -> i32 {
    if failure.is_null() { 0 } else { unsafe { nw_error_get_error_code(failure) } }
}
unsafe extern "C" fn listens(_: Any, state: i32, failure: Any) {
    match state {
        2 => eprintln!("{}", unsafe { nw_listener_get_port(LISTENER.load(SeqCst)) }),
        1 | 3 => fails(&format!("the listener: state {state}, {}", number(failure))),
        _ => {}
    }
}
unsafe extern "C" fn comes(_: Any, connection: Any) {
    unsafe {
        if !CONNECTION.load(SeqCst).is_null() {
            return nw_connection_cancel(connection);
        }
        CONNECTION.store(nw_retain(connection), SeqCst);
        nw_connection_set_queue(connection, dispatch_queue_create(c"line".as_ptr(), null_mut()));
        nw_connection_set_state_changed_handler(connection, block!(changed));
        nw_connection_start(connection);
        nw_connection_receive(connection, 1, 65536, block!(heard));
    }
}
unsafe extern "C" fn changed(_: Any, state: i32, failure: Any) {
    match state {
        1 | 4 => fails(&format!("the line: state {state}, {}", number(failure))),
        5 => exit(0),
        _ => {}
    }
}
unsafe extern "C" fn heard(_: Any, data: Any, _: Any, complete: bool, failure: Any) {
    unsafe {
        if !data.is_null() {
            let (mut bytes, mut count) = (std::ptr::null(), 0);
            let map = dispatch_data_create_map(data, &mut bytes, &mut count);
            if count > 0 {
                let mut out = std::io::stdout().lock();
                if out.write_all(std::slice::from_raw_parts(bytes, count)).and_then(|()| out.flush()).is_err() {
                    exit(0);
                }
            }
            dispatch_release(map);
        }
        if complete || !failure.is_null() {
            exit(0);
        }
        nw_connection_receive(CONNECTION.load(SeqCst), 1, 65536, block!(heard));
    }
}
unsafe extern "C" fn sent(_: Any, failure: Any) {
    let _ = SENT.get().unwrap().0.lock().unwrap().send(failure.is_null());
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [key, version] = &arguments[..] else { fails("KEY.p12 VERSION") };
    VERSION.store(match version.as_str() { "1.3" => 0x304, "1.2" => 0x303, "look" => 0, _ => fails("a version") }, SeqCst);
    let key = std::fs::read(key).unwrap_or_else(|why| fails(&why.to_string()));
    let (one, other) = channel();
    let _ = SENT.set((Mutex::new(one), Mutex::new(other)));
    unsafe {
        // (-2: wherever it is. It has been there since macOS 15, and is where the text is.) Without it the key would go to
        // a keychain.
        let in_memory = dlsym(-2isize as Any, c"kSecImportToMemoryOnly".as_ptr()).cast::<Any>();
        if in_memory.is_null() {
            eprintln!("this Mac cannot take a key into memory only");
            exit(3);
        }
        let none = null_mut();
        let word = CFStringCreateWithCString(none, c"test".as_ptr(), 0x0800_0100);
        let (names, values) = ([kSecImportExportPassphrase, *in_memory], [word, kCFBooleanTrue]);
        let how = [(&raw const kCFTypeDictionaryKeyCallBacks).cast(), (&raw const kCFTypeDictionaryValueCallBacks).cast()];
        let options = CFDictionaryCreate(none, names.as_ptr(), values.as_ptr(), 2, how[0], how[1]);
        let mut items = none;
        let status = SecPKCS12Import(CFDataCreate(none, key.as_ptr(), key.len() as isize), options, &mut items);
        if status != 0 || CFArrayGetCount(items) != 1 {
            fails(&format!("the key: {status}"));
        }
        let identity = CFDictionaryGetValue(CFArrayGetValueAtIndex(items, 0), kSecImportItemIdentity);
        IDENTITY.store(sec_identity_create(identity), SeqCst);
        if version == "look" {
            exit(0);
        }

        let parameters = nw_parameters_create_secure_tcp(block!(configure), _nw_parameters_configure_protocol_default_configuration);
        // Nobody but this machine gets to this address. (0: any port that is free.)
        nw_parameters_set_local_endpoint(parameters, nw_endpoint_create_host(c"127.0.0.1".as_ptr(), c"0".as_ptr()));
        let listener = nw_listener_create(parameters);
        if listener.is_null() {
            fails("no listener");
        }
        LISTENER.store(listener, SeqCst);
        nw_listener_set_queue(listener, dispatch_queue_create(c"door".as_ptr(), null_mut()));
        nw_listener_set_state_changed_handler(listener, block!(listens));
        nw_listener_set_new_connection_handler(listener, block!(comes));
        nw_listener_start(listener);

        let mut some = [0; 4096];
        // What it is told to say, one piece after the other.
        loop {
            let count = std::io::stdin().read(&mut some).unwrap_or(0);
            let connection = CONNECTION.load(SeqCst);
            if connection.is_null() {
                exit(0);
            }
            if count == 0 {
                // All of it is out: that was waited for. (A last message, as the system calls it, would not close the line.) It
                // is over when the system says so: above.
                nw_connection_cancel(connection);
                loop {
                    std::thread::park();
                }
            }
            let data = dispatch_data_create(some.as_ptr(), count, null_mut(), null_mut());
            nw_connection_send(connection, data, _nw_content_context_default_message, true, block!(sent));
            if !SENT.get().unwrap().1.lock().unwrap().recv().unwrap_or(false) {
                exit(0);
            }
        }
    }
}
"##;

/// Whose certificate a server shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    /// Its own.
    Right,
    /// One for another name.
    OtherName,
    /// One that is over.
    Old,
    /// Its own, which names an address at which somebody can be asked whether it was taken back.
    AskMe,
    /// Its own, by an authority that it does not show. It only says where to get that.
    NotAll,
}

/// The one version that a server speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaks {
    Tls13,
    Tls12,
    /// It greets as one does that knows nothing newer than this. The system's server does not do so any more. So this one is of ours,
    /// and gets no further than to its greeting. Up to there nothing is secret.
    Tls11,
}

/// The files of this run: certificates, the server, the library, and what tests write.
pub struct Near {
    pub folder: PathBuf,
    between: PathBuf,
    /// Whether this Mac can have a server that keeps its key out of every keychain. That takes macOS 15.
    pub serves: bool,
    /// Where somebody waits to be asked about certificates, and how often that was.
    asked_about: Arc<AtomicU32>,
    /// The Java of this machine, if somebody has looked for it: the library that has all of it.
    java: OnceLock<Option<PathBuf>>,
}

fn openssl(folder: &Path, arguments: &str) {
    let mut run = Command::new("/usr/bin/openssl");
    // (`|` stands for a space inside of an argument.)
    run.current_dir(folder).args(arguments.split_whitespace().map(|a| a.replace('|', " ")));
    let out = run.output().expect("start openssl");
    assert!(out.status.success(), "openssl {arguments}: {}", String::from_utf8_lossy(&out.stderr));
}

fn rustc(folder: &Path, kind: &str, name: &str, text: &str, to: &str) -> PathBuf {
    let (from, to) = (folder.join(format!("{name}.rs")), folder.join(to));
    std::fs::write(&from, text).expect("write a file");
    let mut rustc = Command::new("rustc");
    rustc.args(["--edition=2024", "-Awarnings", "--crate-type", kind, "--crate-name", name, "-o"]).args([&to, &from]);
    let made = rustc.output().expect("start rustc");
    assert!(made.status.success(), "{name}.rs: {}", String::from_utf8_lossy(&made.stderr));
    to
}

/// Whether this Mac can have the servers that are needed to see something. If not, that is said, and what nobody has looked at:
/// nothing else takes their place.
pub fn serves(what: &str) -> bool {
    if !near().serves {
        // (By hand, for what a test prints is not shown if it passes.)
        let _ = writeln!(std::io::stderr(), "NOT LOOKED AT, for that takes macOS 15: {what}");
    }
    near().serves
}

/// Where a process listens, as the system knows it: `127.0.0.1:52719`, or `*:52719` for all of the world.
pub fn doors(process: u32) -> Vec<String> {
    let mut lsof = Command::new("/usr/sbin/lsof");
    let out = lsof.args(["-nP", "-a", "-p", &process.to_string(), "-iTCP", "-sTCP:LISTEN", "-Fn"]).output().expect("start lsof");
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|line| line.strip_prefix('n')).map(str::to_string).collect()
}

/// Whether all of them, and there have to be some, are reached from this machine only.
pub fn only_from_here(doors: &[String]) -> bool {
    !doors.is_empty() && doors.iter().all(|door| door.starts_with("127.0.0.1:"))
}

/// Made once for each process that asks for it.
pub fn near() -> &'static Near {
    static NEAR: OnceLock<Near> = OnceLock::new();
    NEAR.get_or_init(Near::new)
}

impl Near {
    fn new() -> Self {
        let folder = artefacts(&format!("near-{}", std::process::id()));
        let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).expect("write a file");
        // Whoever comes here wants to know something about a certificate.
        let asked_about = Arc::new(AtomicU32::new(0));
        let desk = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = desk.local_addr().expect("a port").port();
        spawn({
            let asked_about = asked_about.clone();
            move || {
                for _ in desk.incoming() {
                    asked_about.fetch_add(1, Ordering::SeqCst);
                }
            }
        });

        let settings = "[req]\ndistinguished_name=dn\nprompt=no\nx509_extensions=v3\n[dn]\nCN=an authority of a test\n\
            [v3]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\nsubjectKeyIdentifier=hash\n\
            [ca]\ndefault_ca=own\n[own]\ndatabase=index\nnew_certs_dir=.\nserial=serial\ndefault_md=sha256\npolicy=any\nunique_subject=no\n\
            [any]\ncommonName=supplied\n";
        for (name, text) in [("ca.cnf", settings), ("index", ""), ("serial", "01"), ("index.attr", "unique_subject = no")] {
            write(name, text);
        }
        openssl(&folder, "ecparam -name prime256v1 -genkey -noout -out ca.key");
        openssl(&folder, "req -x509 -new -sha256 -config ca.cnf -key ca.key -out ca.pem -days 2");
        openssl(&folder, "x509 -in ca.pem -outform der -out ca.der");
        let certificate = |file: &str, name: &str, by: &str, says: &str, when: &str| {
            write(&format!("{file}.ext"), says);
            openssl(&folder, &format!("ecparam -name prime256v1 -genkey -noout -out {file}.key"));
            openssl(&folder, &format!("req -new -sha256 -key {file}.key -subj /CN={name} -out {file}.csr"));
            openssl(
                &folder,
                &format!(
                    "ca -batch -notext -config ca.cnf -cert {by}.pem -keyfile {by}.key -in {file}.csr -out {file}.pem -extfile {file}.ext {when}"
                ),
            );
        };
        let of = |name: &str| format!("subjectAltName=DNS:{name}\nextendedKeyUsage=serverAuth\nbasicConstraints=CA:FALSE\n");
        let asks = |of: String| {
            let at = format!("http://localhost:{port}");
            format!("{of}authorityInfoAccess=OCSP;URI:{at}/ocsp,caIssuers;URI:{at}/between.der\ncrlDistributionPoints=URI:{at}/crl\n")
        };
        let authority = "basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\nsubjectKeyIdentifier=hash\n";
        certificate("Right", HOST, "ca", &of(HOST), "-days 2");
        certificate("OtherName", "elsewhere.test", "ca", &of("elsewhere.test"), "-days 2");
        certificate("Old", HOST, "ca", &of(HOST), "-startdate 20250101000000Z -enddate 20250301000000Z");
        certificate("AskMe", HOST, "ca", &asks(of(HOST)), "-days 2");
        certificate("between", "one|in|between", "ca", authority, "-days 2");
        certificate("NotAll", HOST, "between", &asks(of(HOST)), "-days 2");
        for file in ["Right", "OtherName", "Old", "AskMe", "NotAll"] {
            openssl(&folder, &format!("pkcs12 -export -in {file}.pem -inkey {file}.key -passout pass:test -out {file}.p12"));
        }

        let between = rustc(&folder, "cdylib", "between", BETWEEN, "libbetween.dylib");
        rustc(&folder, "bin", "serves", SERVES, "serves");
        let look = server(&folder, Shows::Right, "look").output().expect("start the server");
        let serves = look.status.success();
        assert!(serves || look.status.code() == Some(3), "the server: {}", text(&look));
        Self { folder, between, serves, asked_about, java: OnceLock::new() }
    }

    /// How often somebody was asked about a certificate until now.
    pub fn asked_about(&self) -> u32 {
        self.asked_about.load(Ordering::SeqCst)
    }

    /// Lets a program run behind the fence, with its connections led to a port of this machine.
    pub fn fenced(&self, port: u16) -> Fenced<'_> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let said = self.folder.join(format!("said-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        Fenced { near: self, fence: FENCE, port, to: "127.0.0.1", known: true, alone: false, java: None, variables: Vec::new(), said }
    }

    /// The library with the Java of this machine, whose place the Java itself knows, and a list of its kind that has our authority in it.
    fn java(&self) -> Option<&Path> {
        let look = || {
            let of_java = |name: &str| {
                let folder = std::env::var_os("JAVA_HOME").map(|home| Path::new(&home).join("bin"));
                Command::new(folder.map_or(name.into(), |folder| folder.join(name)))
            };
            let says =
                of_java("java").args(["-XshowSettings:properties", "-version"]).output().ok().filter(|says| says.status.success())?;
            let home = String::from_utf8_lossy(&says.stderr)
                .lines()
                .find_map(|line| Some(line.trim().strip_prefix("java.home = ")?.to_string()))?;
            let mut list = of_java("keytool");
            list.current_dir(&self.folder)
                .args("-importcert -noprompt -alias ca -file ca.pem -keystore trusted -storepass testtest".split(' '));
            let made = list.output().expect("start keytool");
            assert!(made.status.success(), "keytool: {}", text(&made));
            Some(Path::new(&home).join("lib/server/libjvm.dylib"))
        };
        self.java.get_or_init(look).as_deref()
    }
}

/// Whether there is a Java here that can ask the servers of a test, and a Mac, which has those and the fence around them. If not, that
/// is said, as by [`serves`].
pub fn has_java(what: &str) -> bool {
    let is_a_mac = cfg!(target_os = "macos");
    let there = is_a_mac && near().java().is_some();
    if !there {
        let lacks = if is_a_mac { "a Java (JAVA_HOME)" } else { "a Mac" };
        let _ = writeln!(std::io::stderr(), "NOT LOOKED AT, for that takes {lacks}: {what}");
    }
    there && serves(what)
}

/// A Java in this process, if there is to be one: for a program that asks by it, as it does on a phone. [`Fenced::by_java`] says which
/// one, and what it is to know.
#[cfg(feature = "internet")]
pub fn java() -> Option<atlas_sys::java::Machine> {
    let text = |name: &str| std::env::var(name).ok().map(|text| std::ffi::CString::new(text).expect("a text"));
    let (library, options) = (text("NEAR_JAVA")?, std::env::var("NEAR_OPTIONS").expect("NEAR_OPTIONS"));
    let options: Vec<_> = options.lines().map(|option| std::ffi::CString::new(option).expect("an option")).collect();
    let options: Vec<_> = options.iter().map(|option| option.as_c_str()).collect();
    Some(atlas_sys::java::begin(&library, &options).unwrap_or_else(|why| panic!("Java does not begin: {why}")))
}

/// A program behind the fence.
pub struct Fenced<'a> {
    near: &'a Near,
    fence: &'static str,
    port: u16,
    to: &'static str,
    known: bool,
    alone: bool,
    /// The options for a Java, if it is to ask by one.
    java: Option<Vec<String>>,
    variables: Vec<(&'static str, String)>,
    said: PathBuf,
}

impl Fenced<'_> {
    /// Leads it somewhere else than to this machine, where the fence is.
    pub fn to(self, to: &'static str) -> Self {
        Self { to, ..self }
    }
    /// Puts another fence there, which is not good enough. (The library sees to it that nothing gets out even so.)
    pub fn behind(self, fence: &'static str) -> Self {
        Self { fence, ..self }.env("NEAR_OPEN", "1")
    }
    /// Our authority is a stranger.
    pub fn stranger(self) -> Self {
        Self { known: false, ..self }
    }
    /// Nothing is put in between. Whoever asks somebody then does not get any further than to the fence.
    pub fn alone(self) -> Self {
        Self { alone: true, ..self }
    }
    /// It asks by the Java of this machine, with these options as well. Java is told to be strict with whoever calls it, and where the
    /// server is: at the address that this one is led [`to`](Self::to), or nowhere if there is none.
    pub fn by_java(self, options: &[String]) -> Self {
        Self { java: Some(options.to_vec()), ..self }
    }
    pub fn env(mut self, name: &'static str, value: &str) -> Self {
        self.variables.push((name, value.to_string()));
        self
    }

    /// The command that starts a program there. (`sandbox-exec` and `env` are the system's, which takes such a variable from
    /// all of its own. So it has to be `env` that sets it.)
    pub fn command(&self, program: &str) -> Command {
        let mut run = Command::new("/usr/bin/sandbox-exec");
        run.args(["-p", self.fence, "/usr/bin/env"]);
        let mut set = |name: &str, value: &dyn AsRef<std::ffi::OsStr>| {
            let mut pair = std::ffi::OsString::from(format!("{name}="));
            pair.push(value);
            run.arg(pair);
        };
        if !self.alone {
            set("DYLD_INSERT_LIBRARIES", &self.near.between);
        }
        set("NEAR_SAID", &self.said);
        set("NEAR_HOST", &self.to);
        set("NEAR_PORT", &self.port.to_string());
        if self.known {
            set("NEAR_ROOT", &self.near.folder.join("ca.der"));
        }
        if let Some(options) = &self.java {
            let place = self.said.with_extension("hosts");
            std::fs::write(&place, if self.to.is_empty() { String::new() } else { format!("{} {HOST}\n", self.to) }).expect("write a file");
            let folder = self.near.folder.display();
            let mut all = vec![
                "-Xcheck:jni".to_string(),
                // (What it says by itself is not mixed up with what the program says.)
                "-XX:+DisplayVMOutputToStderr".to_string(),
                // (It begins sooner so, and leaves no files elsewhere.)
                "-XX:TieredStopAtLevel=1".to_string(),
                "-XX:-UsePerfData".to_string(),
                format!("-XX:ErrorFile={folder}/failed-%p"),
                "-Djava.net.preferIPv4Stack=true".to_string(),
                format!("-Djdk.net.hosts.file={}", place.display()),
            ];
            if self.known {
                all.extend([
                    format!("-Djavax.net.ssl.trustStore={folder}/trusted"),
                    "-Djavax.net.ssl.trustStorePassword=testtest".to_string(),
                ]);
            }
            all.extend_from_slice(options);
            set("NEAR_JAVA", &self.near.java().expect("a Java"));
            set("NEAR_OPTIONS", &all.join("\n"));
        }
        self.variables.iter().for_each(|(name, value)| set(name, value));
        run.arg(program);
        run
    }

    /// What was in between has done, line by line.
    pub fn said(&self) -> Vec<String> {
        let said = std::fs::read_to_string(&self.said).unwrap_or_default();
        said.lines().map(str::to_string).collect()
    }
}

/// Whether nothing gets out of here: for a program that asks, before it does. What counts is that the system refuses to begin a connection
/// with the port that would be asked, and nothing else that it may refuse. The address belongs to nobody (RFC 5737).
///
/// **Without a fence that would be the beginning of a connection to somewhere.** So who has not been started by [`Fenced::command`] is not
/// behind it, without a try. And where that puts another fence, the library leads the try to a closed port of this machine.
pub fn is_fenced() -> bool {
    let there = std::net::SocketAddr::from(([192, 0, 2, 1], 443));
    std::env::var_os("NEAR_SAID").is_some()
        && TcpStream::connect_timeout(&there, Duration::from_secs(2)).is_err_and(|why| why.kind() == ErrorKind::PermissionDenied)
}

/// Waits for something, but not for ever. (It counts how often it looked. On a machine with much to do that takes longer.)
fn until<T>(why_not: &str, mut there: impl FnMut() -> Option<T>) -> T {
    for _ in 0..10_000 {
        if let Some(there) = there() {
            return there;
        }
        sleep(Duration::from_millis(2));
    }
    panic!("{why_not}");
}

/// How a server ends what it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// It says that this was all, as it should.
    Ends,
    /// The line is cut.
    Cut,
    /// It says nothing more, and waits until the other one goes.
    Waits,
}

/// What it says to the question that it has heard. (Nobody may be there any more to hear it.)
pub type Says = Arc<dyn Fn(&[u8], &mut ChildStdin) -> Then + Send + Sync>;

/// What a server says that says all of this at once, and then ends.
pub fn says(answer: &[u8]) -> Says {
    let answer = answer.to_vec();
    Arc::new(move |_, to| {
        let _ = to.write_all(&answer).and_then(|()| to.flush());
        Then::Ends
    })
}

/// A connection, as the server saw it.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// Every byte that the program sent, and every one that was sent to it: this is what a line has.
    pub from: Vec<u8>,
    pub to: Vec<u8>,
    /// What was in there for the server.
    pub question: Vec<u8>,
    /// What the server said about it.
    pub complaint: String,
    /// Where it listened.
    pub doors: Vec<String>,
    /// The one who asked has hung up.
    pub gone: bool,
    /// And the server has ended as well: nothing is added here any more.
    pub over: bool,
    /// Nobody else was connected when this one came.
    pub alone: bool,
}

/// Whoever connects to its port talks to a server of their own.
pub struct Server {
    pub port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn new(shows: Shows, speaks: Speaks, says: Says) -> Self {
        let folder = near().folder.clone();
        let version = match speaks {
            Speaks::Tls13 => "1.3",
            Speaks::Tls12 => "1.2",
            Speaks::Tls11 => return Self::with(greets_as_one_too_old),
        };
        Self::with(move |line, seen| talk(server(&folder, shows, version), &says, line, seen))
    }

    /// One that takes connections, and never says anything.
    pub fn silent() -> Self {
        Self::with(|mut line, seen| {
            let mut some = [0; 4096];
            while let Ok(count @ 1..) = line.read(&mut some) {
                seen(&|seen| seen.from.extend_from_slice(&some[..count]));
            }
        })
    }

    /// One whose greeting never ends: there is always one more byte of it.
    pub fn slow() -> Self {
        Self::with(|line, seen| {
            let gone = AtomicBool::new(false);
            std::thread::scope(|all| {
                all.spawn(|| {
                    // (It says that the first thing is as long as such a thing can be.)
                    for byte in [22, 3, 3, 0x40, 0, 2, 0, 0x3f, 0xfc, 3, 3].into_iter().chain(std::iter::repeat(7)) {
                        if gone.load(Ordering::SeqCst) || (&line).write_all(&[byte]).is_err() {
                            break;
                        }
                        seen(&|seen| seen.to.push(byte));
                        sleep(Duration::from_millis(50));
                    }
                });
                let mut some = [0; 4096];
                while let Ok(count @ 1..) = (&line).read(&mut some) {
                    seen(&|seen| seen.from.extend_from_slice(&some[..count]));
                }
                gone.store(true, Ordering::SeqCst);
            });
        })
    }

    fn with(talk: impl Fn(TcpStream, &Note) + Send + Sync + 'static) -> Self {
        let door = TcpListener::bind("127.0.0.1:0").expect("a port");
        door.set_nonblocking(true).expect("look without waiting");
        let port = door.local_addr().expect("a port").port();
        let (seen, stop) = (Arc::<Mutex<Vec<Seen>>>::default(), Arc::<AtomicBool>::default());
        let thread = spawn({
            let (seen, stop, talk) = (seen.clone(), stop.clone(), Arc::new(talk));
            move || {
                while !stop.load(Ordering::SeqCst) {
                    let Ok((line, _)) = door.accept() else {
                        sleep(Duration::from_millis(2));
                        continue;
                    };
                    line.set_nonblocking(false).expect("wait for bytes");
                    // (Whoever was here before may have hung up a moment ago, and the thread that hears that gets to it only now.)
                    let others = || seen.lock().unwrap().iter().any(|seen: &Seen| !seen.gone);
                    (0..50).take_while(|_| others()).for_each(|_| sleep(Duration::from_millis(2)));
                    let number = {
                        let mut seen = seen.lock().unwrap();
                        let alone = seen.iter().all(|seen: &Seen| seen.gone);
                        seen.push(Seen { alone, ..Seen::default() });
                        seen.len() - 1
                    };
                    let (seen, talk) = (seen.clone(), talk.clone());
                    spawn(move || {
                        let note = |what: &dyn Fn(&mut Seen)| what(&mut seen.lock().unwrap()[number]);
                        talk(line, &note);
                        note(&|seen| (seen.gone, seen.over) = (true, true));
                    });
                }
            }
        });
        Self { port, seen, stop, thread: Some(thread) }
    }

    /// All connections until now, once those who asked have gone. Nobody else could have come.
    pub fn seen(&self) -> Vec<Seen> {
        let all = until("somebody is still connected", || Some(self.seen_now()).filter(|all| all.iter().all(|seen| seen.over)));
        for seen in all.iter().filter(|seen| !seen.doors.is_empty()) {
            assert!(only_from_here(&seen.doors), "others can reach a server of a test: {:?}", seen.doors);
        }
        all
    }

    /// The same, but whoever is connected may still be.
    pub fn seen_now(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

type Note<'a> = dyn Fn(&dyn Fn(&mut Seen)) + Sync + 'a;

/// The command that starts the one of the system.
fn server(folder: &Path, shows: Shows, version: &str) -> Command {
    let mut server = Command::new("/usr/bin/sandbox-exec");
    server.current_dir(folder).args(["-p", FENCE_OF_THE_SERVER, "./serves", &format!("{shows:?}.p12"), version]);
    server
}

/// Hears what somebody says first, and answers in the version before the oldest one that is secret enough (RFC 4346, 7.4.1.3). What
/// comes after that is kept, whatever it is.
fn greets_as_one_too_old(mut line: TcpStream, note: &Note) {
    let mut hello = vec![0; 5];
    if line.read_exact(&mut hello).is_err() {
        return;
    }
    hello.resize(5 + usize::from(hello[3]) * 256 + usize::from(hello[4]), 0);
    let whole = line.read_exact(&mut hello[5..]).is_ok();
    note(&|seen| seen.from = hello.clone());
    // The version, 32 bytes by chance, no session, a cipher of that time, and nothing is packed.
    let greeting = [&[3, 2][..], &[7; 32], &[0], &[0xc0, 0x09], &[0]].concat();
    let length = greeting.len() as u8;
    let record = [&[22, 3, 2, 0, length + 4, 2, 0, 0, length][..], &greeting].concat();
    if !whole || line.write_all(&record).is_err() {
        return;
    }
    note(&|seen| seen.to = record.clone());
    let mut some = [0; 4096];
    while let Ok(count @ 1..) = line.read(&mut some) {
        note(&|seen| seen.from.extend_from_slice(&some[..count]));
    }
}

/// Starts a server for one connection, and hands on what both say.
fn talk(mut server: Command, says: &Says, line: TcpStream, note: &Note) {
    let mut server = server.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("start the server");
    let (mut hears, mut stdout) = (server.stdin.take().expect("a pipe"), server.stdout.take().expect("a pipe"));
    let (mut complains, mut first) = (BufReader::new(server.stderr.take().expect("a pipe")), String::new());
    let _ = complains.read_line(&mut first);
    let doors = doors(server.id());
    note(&|seen| seen.doors = doors.clone());
    let port = first.trim().parse::<u16>().map_err(|_| ErrorKind::InvalidData.into());
    let behind = match port.and_then(|port| TcpStream::connect(("127.0.0.1", port))) {
        Ok(behind) => behind,
        Err(why) => {
            let _ = server.kill();
            let _ = complains.read_to_string(&mut first);
            // (This is shown if the test fails.)
            eprintln!("a server did not begin: {why}; it said: {first}");
            note(&|seen| seen.complaint = format!("nobody is there: {why}; {first}"));
            let _ = server.wait();
            return;
        }
    };
    let hand_on = |mut from: &TcpStream, mut to: &TcpStream, keep: &(dyn Fn(&[u8]) + Sync)| {
        let mut some = [0; 4096];
        while let Ok(count @ 1..) = from.read(&mut some) {
            keep(&some[..count]);
            if to.write_all(&some[..count]).is_err() {
                break;
            }
        }
        let _ = to.shutdown(Shutdown::Write);
    };
    let gone = AtomicBool::new(false);
    std::thread::scope(|all| {
        let to = all.spawn(|| hand_on(&behind, &line, &|some| note(&|seen| seen.to.extend_from_slice(some))));
        all.spawn(|| {
            let (mut question, mut some) = (Vec::new(), [0; 4096]);
            while let Ok(count @ 1..) = stdout.read(&mut some) {
                question.extend_from_slice(&some[..count]);
                note(&|seen| seen.question = question.clone());
                if question.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let then = if question.is_empty() { Then::Waits } else { says(&question, &mut hears) };
            if then == Then::Cut {
                // (What it has said is on its way for a moment.)
                sleep(Duration::from_millis(100));
                let _ = line.shutdown(Shutdown::Both);
            }
            // (That it cannot hear anything more is the end of what it says.)
            while then != Then::Ends && !gone.load(Ordering::SeqCst) {
                sleep(Duration::from_millis(2));
            }
            drop(hears);
            // Whatever comes after the question is seen as well.
            while let Ok(count @ 1..) = stdout.read(&mut some) {
                question.extend_from_slice(&some[..count]);
                note(&|seen| seen.question = question.clone());
            }
        });
        // Until the one who asked goes. Then the server has a moment to say why it did not like that.
        let keep = |some: &[u8]| note(&|seen| seen.from.extend_from_slice(some));
        hand_on(&line, &behind, &keep);
        // (If it was the server that went first, the other one may still be there.)
        let mut some = [0; 4096];
        while let Ok(count @ 1..) = (&line).read(&mut some) {
            keep(&some[..count]);
        }
        note(&|seen| seen.gone = true);
        gone.store(true, Ordering::SeqCst);
        for _ in 0..200 {
            if to.is_finished() {
                break;
            }
            sleep(Duration::from_millis(2));
        }
        let _ = server.kill();
    });
    server.wait().expect("the end of the server");
    let mut complaint = String::new();
    let _ = complains.read_to_string(&mut complaint);
    if !complaint.is_empty() {
        eprintln!("a server says: {}", complaint.trim_end());
    }
    note(&|seen| seen.complaint = complaint.clone());
}

/// What came of a question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Came {
    Bytes(Vec<u8>),
    Unsent(String),
    Unanswered(String),
}

/// What `asks` and `asks_by_java` do (`src/bin`), by this connection: they ask so many times in a row (TIMES), take so many SECONDS for each, and
/// say what came. WANTED is for how many milliseconds somebody wants to know, and ROOM how many bytes there is room for. Without the fence
/// nobody is asked.
pub fn asks(mut wire: Https) -> ExitCode {
    if !is_fenced() {
        eprintln!("asks: this is not behind the fence, so nobody is asked");
        return ExitCode::FAILURE;
    }
    let mut numbers = std::env::args().skip(1).map(|a| a.parse::<u64>().expect("a number"));
    let mut next = || numbers.next().expect("TIMES SECONDS WANTED ROOM");
    let (times, seconds, wanted, room) = (next(), next(), next(), next());
    for n in 0..times {
        // (So that what is left of the one before could be gone.)
        sleep(Duration::from_millis(if n == 0 { 0 } else { 300 }));
        // (Tests that look at how long it took run alone: `xtask/src/beside.rs`.)
        let (begin, mut room) = (Instant::now(), vec![0xAA; room as usize]);
        let since = || Instant::now().duration_since(begin).as_millis();
        let ask = Ask::kp(MOMENT).expect("a day of the list");
        let came = wire.carry(ask, &mut room, seconds as u32, &|| since() < u128::from(wanted));
        let took = since();
        match came {
            Ok(length) => {
                assert!(room[length..].iter().all(|byte| *byte == 0xAA), "it wrote behind the end of what came");
                let bytes: String = room[..length].iter().map(|byte| format!("{byte:02x}")).collect();
                println!("{took} came {bytes}");
            }
            Err(Nothing::Unsent(why)) => println!("{took} unsent {why}"),
            Err(Nothing::Unanswered(why)) => println!("{took} unanswered {why}"),
        }
    }
    ExitCode::SUCCESS
}

impl Fenced<'_> {
    /// Asks so many times in a row, with `asks` or `asks_by_java` ([`asks`]), whose place cargo tells tests only. Says what came of it, and after
    /// how many milliseconds. A Java that is strict goes on after most of what it complains about, so here it may say nothing at all.
    pub fn ask(&self, asks: &str, times: u32, seconds: u32, wanted: u32, room: usize) -> Vec<(u64, Came)> {
        let mut run = self.command(asks);
        let run = run.args([times.to_string(), seconds.to_string(), wanted.to_string(), room.to_string()]).output().expect("start `asks`");
        let all = text(&run);
        assert!(run.status.success(), "{all}");
        assert!(self.java.is_none() || run.stderr.is_empty(), "Java says something by itself: {all}");
        let out = String::from_utf8(run.stdout).expect("text");
        let came = out.lines().map(|line| {
            let words: Vec<&str> = line.splitn(3, ' ').collect();
            let [took, kind, what] = words[..] else { panic!("{line:?} is not what it says: {all}") };
            let byte = |two: &[u8]| u8::from_str_radix(std::str::from_utf8(two).unwrap(), 16).unwrap();
            let came = match kind {
                "came" => Came::Bytes(what.as_bytes().chunks(2).map(byte).collect()),
                "unsent" => Came::Unsent(what.to_string()),
                "unanswered" => Came::Unanswered(what.to_string()),
                _ => panic!("{line:?} is not what it says: {all}"),
            };
            (took.parse().unwrap(), came)
        });
        let came: Vec<_> = came.collect();
        assert_eq!(came.len(), times as usize);
        came
    }
}

/// The first thing that a client says, before anything is secret (RFC 8446, 4.1.2).
#[derive(Debug, PartialEq, Eq)]
pub struct Hello {
    /// By which a connection from before would go on, in older versions.
    pub session: Vec<u8>,
    /// Numbers of extensions, and what is in them, without those that mean nothing (RFC 8701).
    pub extensions: Vec<(u16, Vec<u8>)>,
}

impl Hello {
    /// Reads it from the first bytes of a connection. Everything has to be where it should be.
    pub fn read(sent: &[u8]) -> Self {
        fn take<'a>(from: &mut &'a [u8], count: usize) -> &'a [u8] {
            let (taken, rest) = from.split_at(count);
            *from = rest;
            taken
        }
        /// What comes after its own length, which has so many bytes.
        fn long<'a>(from: &mut &'a [u8], bytes: usize) -> &'a [u8] {
            let length = take(from, bytes).iter().fold(0, |n, byte| n << 8 | usize::from(*byte));
            take(from, length)
        }
        // (It may be in more than one record.)
        let (mut sent, mut said) = (sent, Vec::new());
        while said.len() < 4 || said.len() < 4 + usize::from(said[2]) * 256 + usize::from(said[3]) {
            assert_eq!(take(&mut sent, 1), [22], "this is no greeting");
            take(&mut sent, 2);
            said.extend_from_slice(long(&mut sent, 2));
        }
        let mut said = &said[..];
        assert_eq!(take(&mut said, 1), [1], "this is no greeting");
        let mut hello = long(&mut said, 3);
        take(&mut hello, 2 + 32);
        let session = long(&mut hello, 1).to_vec();
        let (_ciphers, _packed) = (long(&mut hello, 2), long(&mut hello, 1));
        let (mut all, mut extensions) = (long(&mut hello, 2), Vec::new());
        while !all.is_empty() {
            let number = take(&mut all, 2);
            let number = u16::from_be_bytes([number[0], number[1]]);
            let inside = long(&mut all, 2).to_vec();
            if number & 0x0f0f != 0x0a0a {
                extensions.push((number, inside));
            }
        }
        Self { session, extensions }
    }

    /// The lengths of all that is said after it and is secret, or looks so: records of data (RFC 8446, 5.1).
    pub fn records(sent: &[u8]) -> Vec<usize> {
        let (mut rest, mut out) = (sent, Vec::new());
        while let [kind, _, _, high, low, after @ ..] = rest {
            let length = usize::from(*high) << 8 | usize::from(*low);
            if *kind == 23 {
                out.push(length);
            }
            rest = after.get(length..).expect("a whole record");
        }
        assert!(rest.is_empty(), "something is there that is no record: {rest:?}");
        out
    }

    pub fn extension(&self, number: u16) -> Option<&[u8]> {
        self.extensions.iter().find(|(n, _)| *n == number).map(|(_, inside)| &inside[..])
    }
}

/// How it ended, and what it said.
pub fn text(run: &Output) -> String {
    format!("{}\n{}{}", run.status, String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr))
}
