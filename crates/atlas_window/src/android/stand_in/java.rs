//! Plays Java for whoever asks it for something: the few classes that somebody does ask, behind the table of functions that Java
//! hands out. (What a connection does is in `server.rs`.) It is as strict as Android is when it looks for such mistakes
//! (`adb shell setprop debug.checkjni 1`), and stricter: a reference belongs to the thread and the frame that got it, and a frame
//! has no more of them than were asked for; a method has exactly one signature; nothing is called while something has been thrown
//! that nobody has looked at; and whatever is got is given back. Every mistake is a fault.

use super::server::{Demands, Line, Servers, Talk, cause, is_as_well};
use super::*;
use crate::ndk::java::FLAG_ACTIVITY_NEW_TASK;
use atlas_sys::java::{JNIEnv, JavaVM, jobject, *};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::sync::Weak;
use std::thread::{self, ThreadId};

/// Why a program has ended, as Android remembers it.
#[derive(Clone, Debug)]
pub struct Exit {
    pub reason: i32,
    pub status: i32,
    pub pid: i32,
    /// Milliseconds since the beginning of 1970.
    pub moment: i64,
    pub description: Option<String>,
}

/// A file in the folders that all programs may see, if they are let.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedFile {
    pub folder: String,
    pub name: String,
    pub kind: String,
    /// Nobody else sees it yet.
    pub pending: bool,
    /// Where it is on this machine.
    pub path: PathBuf,
}

/// What a program wants others to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Intent {
    pub action: String,
    pub kind: Option<String>,
    /// By name; what is handed on is a shared file, here with its number.
    pub extras: BTreeMap<String, usize>,
    pub flags: i32,
    /// People choose who does this, below this title.
    pub choose: Option<(Box<Intent>, String)>,
}

/// How Java refuses something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It throws something.
    Throws,
    /// The same, and once more after so many steps: when it is asked what that was.
    ThrowsTwice(usize),
    /// It gives nothing, where there is something at other times.
    GivesNothing,
}

/// What there is in this Java.
#[derive(Clone)]
pub(super) enum Object {
    Class(&'static str),
    Text(String),
    Integer(i32),
    Activity,
    Application,
    Resolver,
    Values(Arc<Mutex<BTreeMap<String, Object>>>),
    /// The table of all shared files.
    Files,
    /// One of them.
    File(usize),
    /// One of them, open for writing until it is closed. (Java does so by itself when nobody has it any more.)
    Descriptor(Arc<Mutex<Option<File>>>),
    Manager,
    List(Vec<Exit>),
    Exit(Exit),
    Intent(Arc<Mutex<Intent>>),
    Thrown(&'static str, String),
    Bytes(Arc<Mutex<Vec<u8>>>),
    /// A row of things of this class.
    Things(&'static str, Arc<Mutex<Vec<Option<Object>>>>),
    /// No proxy.
    Straight,
    /// One of the addresses of a server, and the same with a port.
    Address(usize),
    Door(usize, i32),
    Socket(Arc<Mutex<Line>>),
    /// The one that is on top of it.
    Secret(Arc<Mutex<Line>>),
    /// Whether it was told to begin.
    Context(Arc<Mutex<bool>>),
    Factory,
    Demands(Arc<Mutex<Demands>>),
    To(Arc<Mutex<Line>>),
    From(Arc<Mutex<Line>>),
}

impl Object {
    /// Whether it may stand where something of this class is asked for.
    fn is_a(&self, class: &str) -> bool {
        let classes: &[&str] = match self {
            Self::Class(_) => &["java/lang/Class"],
            Self::Text(_) => &["java/lang/String", "java/lang/CharSequence"],
            Self::Integer(_) => &["java/lang/Integer"],
            Self::Activity | Self::Application => &["android/content/Context"],
            Self::Resolver => &["android/content/ContentResolver"],
            Self::Values(_) => &["android/content/ContentValues", "android/os/Parcelable"],
            Self::Files | Self::File(_) => &["android/net/Uri", "android/os/Parcelable"],
            Self::Descriptor(_) => &["android/os/ParcelFileDescriptor", "android/os/Parcelable"],
            Self::Manager => &["android/app/ActivityManager"],
            Self::List(_) => &["java/util/List"],
            Self::Exit(_) => &["android/app/ApplicationExitInfo", "android/os/Parcelable"],
            Self::Intent(_) => &["android/content/Intent", "android/os/Parcelable"],
            Self::Thrown(own, _) if *own == class => return true,
            Self::Thrown(own, _) => return class == "java/lang/Throwable" || is_as_well(own).contains(&class),
            Self::Bytes(_) => &["[B"],
            Self::Things(of, _) => return class.strip_prefix("[L") == Some(of),
            Self::Straight => &["java/net/Proxy"],
            Self::Address(_) => &["java/net/InetAddress"],
            Self::Door(..) => &["java/net/InetSocketAddress", "java/net/SocketAddress"],
            Self::Socket(_) => &["java/net/Socket"],
            Self::Secret(_) => &["javax/net/ssl/SSLSocket", "java/net/Socket"],
            Self::Context(_) => &["javax/net/ssl/SSLContext"],
            Self::Factory => &["javax/net/ssl/SSLSocketFactory"],
            Self::Demands(_) => &["javax/net/ssl/SSLParameters"],
            Self::To(_) => &["java/io/OutputStream"],
            Self::From(_) => &["java/io/InputStream"],
        };
        class == "java/lang/Object" || classes.contains(&class)
    }
}

/// An argument, by what the signature says.
pub(super) enum Given {
    YesNo(bool),
    Number(i32),
    Thing(Option<Object>),
}

/// What a method gives.
pub(super) enum Answer {
    Nothing,
    Number(i32),
    Long(i64),
    Thing(Option<Object>),
}

pub(super) type Thrown = (&'static str, String);

/// References of a thread: how many there may be, and what they stand for.
struct Frame {
    room: usize,
    there: HashMap<usize, Object>,
}

/// So many there may be without asking for more.
const AT_LEAST: usize = 16;

/// What Java has for one thread that may ask it.
struct Asking {
    /// What the thread was given for that.
    jni: usize,
    name: String,
    frames: Vec<Frame>,
    thrown: Option<Object>,
}

impl Asking {
    fn new(name: String) -> Self {
        // (It is never given back: whoever has it may look there for as long as the test runs. It is small.)
        let jni = Box::leak(Box::new(table().as_ptr() as usize)) as *mut usize as usize;
        Self { jni, name, frames: vec![Frame { room: AT_LEAST, there: HashMap::new() }], thrown: None }
    }
}

/// A method or a field that somebody has looked for: its class, its name, its signature, and whether the class itself has it.
type Known = (&'static str, &'static str, &'static str, bool);

#[derive(Default)]
pub(super) struct Java {
    vm: usize,
    threads: HashMap<ThreadId, Asking>,
    /// References that all threads may use, and how many of them the program has made.
    global: HashMap<usize, Object>,
    kept: usize,
    /// So many calls wait for something.
    waits: usize,
    pub servers: Servers,
    known: HashMap<usize, Known>,
    pub exits: Vec<Exit>,
    /// Where the shared files are on this machine.
    pub shared: Option<PathBuf>,
    files: Vec<Option<SharedFile>>,
    /// No file takes any more.
    is_full: bool,
    /// Those that somebody has opened.
    opened: Vec<Weak<Mutex<Option<File>>>>,
    started: Vec<Intent>,
    /// Somebody had more references than there was room for.
    too_many: bool,
    /// How often something was asked for that can be refused, and what is to be refused.
    asked: usize,
    refuse: Option<(usize, Refusal)>,
    /// The thread that gets nothing any more.
    deaf_to: Option<String>,
}

/// What this Java has, by class, name and signature: whether the class itself has it, and since which Android it is there.
#[rustfmt::skip]
const HAS: &[(&str, &str, &str, bool, i32)] = &[
    ("android/app/ActivityManager", "getHistoricalProcessExitReasons", "(Ljava/lang/String;II)Ljava/util/List;", false, 30),
    ("android/app/ApplicationExitInfo", "getDescription", "()Ljava/lang/String;", false, 30),
    ("android/app/ApplicationExitInfo", "getPid", "()I", false, 30),
    ("android/app/ApplicationExitInfo", "getReason", "()I", false, 30),
    ("android/app/ApplicationExitInfo", "getStatus", "()I", false, 30),
    ("android/app/ApplicationExitInfo", "getTimestamp", "()J", false, 30),
    ("android/content/ContentResolver", "delete", "(Landroid/net/Uri;Ljava/lang/String;[Ljava/lang/String;)I", false, 1),
    ("android/content/ContentResolver", "insert", "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;", false, 1),
    ("android/content/ContentResolver", "openFileDescriptor", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;", false, 1),
    ("android/content/ContentResolver", "update", "(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I", false, 1),
    ("android/content/ContentValues", "<init>", "()V", false, 1),
    ("android/content/ContentValues", "put", "(Ljava/lang/String;Ljava/lang/Integer;)V", false, 1),
    ("android/content/ContentValues", "put", "(Ljava/lang/String;Ljava/lang/String;)V", false, 1),
    ("android/content/Context", "getApplicationContext", "()Landroid/content/Context;", false, 1),
    ("android/content/Context", "getContentResolver", "()Landroid/content/ContentResolver;", false, 1),
    ("android/content/Context", "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", false, 1),
    ("android/content/Context", "startActivity", "(Landroid/content/Intent;)V", false, 1),
    ("android/content/Intent", "<init>", "(Ljava/lang/String;)V", false, 1),
    ("android/content/Intent", "addFlags", "(I)Landroid/content/Intent;", false, 1),
    ("android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", true, 1),
    ("android/content/Intent", "putExtra", "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;", false, 1),
    ("android/content/Intent", "setType", "(Ljava/lang/String;)Landroid/content/Intent;", false, 1),
    ("android/os/ParcelFileDescriptor", "close", "()V", false, 1),
    ("android/os/ParcelFileDescriptor", "getFd", "()I", false, 12),
    ("android/provider/MediaStore$Downloads", "EXTERNAL_CONTENT_URI", "Landroid/net/Uri;", true, 29),
    ("java/io/IOException", "class", "-", false, 1),
    ("java/io/InputStream", "read", "([BII)I", false, 1),
    ("java/io/OutputStream", "write", "([B)V", false, 1),
    ("java/lang/Integer", "valueOf", "(I)Ljava/lang/Integer;", true, 1),
    ("java/lang/SecurityException", "class", "-", false, 1),
    ("java/lang/String", "class", "-", false, 1),
    ("java/lang/Throwable", "getCause", "()Ljava/lang/Throwable;", false, 1),
    ("java/lang/Throwable", "toString", "()Ljava/lang/String;", false, 1),
    ("java/net/InetAddress", "getAllByName", "(Ljava/lang/String;)[Ljava/net/InetAddress;", true, 1),
    ("java/net/InetSocketAddress", "<init>", "(Ljava/net/InetAddress;I)V", false, 1),
    ("java/net/Proxy", "NO_PROXY", "Ljava/net/Proxy;", true, 1),
    ("java/net/Socket", "<init>", "(Ljava/net/Proxy;)V", false, 1),
    ("java/net/Socket", "close", "()V", false, 1),
    ("java/net/Socket", "connect", "(Ljava/net/SocketAddress;I)V", false, 1),
    ("java/net/Socket", "getInputStream", "()Ljava/io/InputStream;", false, 1),
    ("java/net/Socket", "getOutputStream", "()Ljava/io/OutputStream;", false, 1),
    ("java/net/Socket", "setSoTimeout", "(I)V", false, 1),
    ("java/net/Socket", "shutdownInput", "()V", false, 1),
    ("java/net/UnknownHostException", "class", "-", false, 1),
    ("java/security/cert/CertificateException", "class", "-", false, 1),
    ("java/util/List", "get", "(I)Ljava/lang/Object;", false, 1),
    ("java/util/List", "size", "()I", false, 1),
    ("javax/net/ssl/SSLContext", "getInstance", "(Ljava/lang/String;)Ljavax/net/ssl/SSLContext;", true, 1),
    ("javax/net/ssl/SSLContext", "getSocketFactory", "()Ljavax/net/ssl/SSLSocketFactory;", false, 1),
    ("javax/net/ssl/SSLContext", "init", "([Ljavax/net/ssl/KeyManager;[Ljavax/net/ssl/TrustManager;Ljava/security/SecureRandom;)V", false, 1),
    ("javax/net/ssl/SSLException", "class", "-", false, 1),
    ("javax/net/ssl/SSLParameters", "setEndpointIdentificationAlgorithm", "(Ljava/lang/String;)V", false, 24),
    ("javax/net/ssl/SSLParameters", "setProtocols", "([Ljava/lang/String;)V", false, 9),
    ("javax/net/ssl/SSLSocket", "getSSLParameters", "()Ljavax/net/ssl/SSLParameters;", false, 9),
    ("javax/net/ssl/SSLSocket", "setSSLParameters", "(Ljavax/net/ssl/SSLParameters;)V", false, 9),
    ("javax/net/ssl/SSLSocket", "startHandshake", "()V", false, 1),
    ("javax/net/ssl/SSLSocketFactory", "createSocket", "(Ljava/net/Socket;Ljava/lang/String;IZ)Ljava/net/Socket;", false, 1),
];

impl Java {
    /// With an activity's own `vm`, and a reference to the activity that every thread may use.
    pub(super) fn for_an_activity(&mut self) -> (usize, usize) {
        if self.vm == 0 {
            self.vm = Box::leak(Box::new(invoke_table().as_ptr() as usize)) as *mut usize as usize;
        }
        let activity = new_address();
        self.global.insert(activity, Object::Activity);
        (self.vm, activity)
    }

    /// The activity is gone, and so is that reference.
    pub(super) fn without_an_activity(&mut self, activity: usize) {
        self.global.remove(&activity);
    }

    /// Files and connections that are still open, things that were kept, and threads that have not said that they are done.
    pub(super) fn left(&self) -> usize {
        self.open() + self.servers.open() + self.kept + self.threads.len()
    }

    pub(super) fn has_threads(&self) -> bool {
        !self.threads.is_empty()
    }

    fn open(&self) -> usize {
        let is_open = |file: &Arc<Mutex<Option<File>>>| file.lock().unwrap_or_else(PoisonError::into_inner).is_some();
        self.opened.iter().filter_map(Weak::upgrade).filter(is_open).count()
    }

    /// The main thread has come from Java, and may ask from the beginning on.
    pub(super) fn comes_from_java(&mut self) {
        self.threads.insert(thread::current().id(), Asking::new("main".into()));
    }

    /// It goes back there, and takes all references with it, and what was thrown. What is wrong with that, if something is.
    pub(super) fn goes_back(&mut self) -> Option<&'static str> {
        let mine = self.threads.remove(&thread::current().id())?;
        match mine.thrown {
            Some(_) => Some("something was thrown, and nobody has looked at it before Java does: that ends the program"),
            None if mine.frames.len() != 1 => Some("a frame of references was not given back"),
            None => None,
        }
    }

    fn mine(&mut self) -> Option<&mut Asking> {
        self.threads.get_mut(&thread::current().id())
    }

    /// A new reference for this thread, in its last frame.
    fn give(&mut self, object: Option<Object>) -> jobject {
        let Some(object) = object else { return null_mut() };
        let address = new_address();
        let mut too_many = false;
        if let Some(frame) = self.mine().and_then(|mine| mine.frames.last_mut()) {
            frame.there.insert(address, object);
            too_many = frame.there.len() > frame.room;
        }
        self.too_many |= too_many;
        address as jobject
    }

    fn find(&mut self, reference: jobject) -> Option<Object> {
        let address = reference as usize;
        let own = self.mine().and_then(|mine| mine.frames.iter().find_map(|frame| frame.there.get(&address).cloned()));
        own.or_else(|| self.global.get(&address).cloned())
    }

    fn throw(&mut self, (class, words): Thrown) {
        if let Some(mine) = self.mine() {
            mine.thrown = Some(Object::Thrown(class, words));
        }
    }

    /// Something is asked for that can be refused. Whether it is to be, and how.
    fn refused(&mut self) -> Option<Refusal> {
        self.asked += 1;
        if self.deaf_to.is_some() && self.mine().map(|mine| mine.name.clone()) == self.deaf_to {
            return Some(Refusal::Throws);
        }
        let (_, how) = self.refuse.take_if(|(at, _)| *at == self.asked)?;
        if let Refusal::ThrowsTwice(after) = how {
            self.refuse = Some((self.asked + 1 + after, Refusal::Throws));
        }
        Some(how)
    }

    /// The numbers and things that a method was given, if they are what its signature says.
    fn given(&mut self, signature: &str, arguments: *const jvalue) -> Result<Vec<Given>, String> {
        let takes = signature.split_once('(').and_then(|(_, rest)| rest.split_once(')')).ok_or("no signature")?.0;
        let (mut takes, mut given) = (takes, Vec::new());
        while !takes.is_empty() {
            // SAFETY: per the contract of the real ones there are as many as the signature says.
            let argument = unsafe { arguments.add(given.len()).read() };
            if let Some(rest) = takes.strip_prefix('I') {
                // SAFETY: the signature says that it is a number, and anything is one.
                given.push(Given::Number(unsafe { argument.i }));
                takes = rest;
                continue;
            }
            if let Some(rest) = takes.strip_prefix('Z') {
                // SAFETY: the signature says that it is one of these, which is a byte.
                given.push(Given::YesNo(unsafe { argument.z } != 0));
                takes = rest;
                continue;
            }
            let (class, rest) = match takes.strip_prefix("[B") {
                Some(rest) => ("[B", rest),
                None => takes.split_once(';').ok_or("a kind of argument that nobody uses")?,
            };
            takes = rest;
            // SAFETY: as above, and it is only looked for.
            let reference = unsafe { argument.l };
            if reference.is_null() {
                given.push(Given::Thing(None));
                continue;
            }
            let object = self.find(reference).ok_or(format!("argument {} is no reference (any more)", given.len()))?;
            if !object.is_a(class.strip_prefix('L').unwrap_or(class)) {
                return Err(format!("argument {} is no {class}", given.len()));
            }
            given.push(Given::Thing(Some(object)));
        }
        Ok(given)
    }
}

/// Everything of the phone, for a function that this thread calls with its `jni`. `None` if it may not, which is a fault. Some
/// may be called although something was thrown.
fn enter<T>(who: &str, jni: *mut JNIEnv, after_all: bool, work: impl FnOnce(&mut super::Things) -> T) -> Option<T> {
    let android = android();
    let mut things = android.things();
    let mistake = match things.debug.java.mine() {
        None => "this thread may not ask Java for anything",
        Some(mine) if mine.jni != jni as usize => "with what another thread was given",
        Some(mine) if mine.thrown.is_some() && !after_all => "something was thrown, and nobody has looked at it",
        Some(_) => {
            let result = work(&mut things);
            if core::mem::take(&mut things.debug.java.too_many) {
                things.fault(format!("{who}: there is no room for so many references"));
            }
            return Some(result);
        }
    };
    things.fault(format!("{who}: {mistake}"));
    None
}

/// # Safety
/// The name ends.
unsafe fn name(text: *const c_char) -> String {
    // SAFETY: per the contract above.
    unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
}

/// What this thread is called.
fn called_by_the_system() -> String {
    unsafe extern "C" {
        #[link_name = "pthread_self"]
        fn this_thread() -> usize;
        fn pthread_getname_np(thread: usize, name: *mut c_char, room: usize) -> c_int;
    }
    let mut room = [0; 64];
    // SAFETY: this thread is there, and there is so much room for a name, which ends.
    unsafe {
        pthread_getname_np(this_thread(), room.as_mut_ptr(), room.len());
        name(room.as_ptr())
    }
}

unsafe extern "C" fn attach(vm: *mut JavaVM, jni: *mut *mut JNIEnv, options: *mut c_void) -> i32 {
    // SAFETY: per the contract of the real one these are there, or nothing.
    let options = unsafe { options.cast::<JavaVMAttachArgs>().as_ref() };
    let options = options.filter(|options| options.version == JNI_VERSION_1_6 && options.group.is_null() && !options.name.is_null());
    // SAFETY: as above: it ends.
    let called = options.map(|options| unsafe { name(options.name) });
    let android = android();
    let mut things = android.things();
    let java = &mut things.debug.java;
    if java.refused().is_some() {
        return -1;
    }
    if java.vm != vm as usize {
        things.fault("AttachCurrentThread: that is no Java".into());
        return -1;
    }
    // (Whatever it is called here, it is called that from now on.)
    let before = called_by_the_system();
    if called.as_ref() != Some(&before) {
        things.fault(format!("AttachCurrentThread: this thread was called {before}, and now it is {called:?}"));
        return -1;
    }
    let java = &mut things.debug.java;
    let mine = java.threads.entry(thread::current().id()).or_insert_with(|| Asking::new(before));
    // SAFETY: per the contract of the real one there is room for it.
    unsafe { jni.write(mine.jni as *mut JNIEnv) };
    0
}

unsafe extern "C" fn detach(vm: *mut JavaVM) -> i32 {
    let android = android();
    let mut things = android.things();
    // (It has come from there, and what has called it is still there.)
    if IS_MAIN.get() {
        things.fault("DetachCurrentThread: the main thread is Java's own, and Android ends the program for that".into());
    }
    match things.debug.java.threads.remove(&thread::current().id()) {
        Some(mine) if vm as usize == things.debug.java.vm => {
            if mine.frames.len() != 1 || mine.thrown.is_some() {
                things.fault("DetachCurrentThread: a frame is left, or something that was thrown".into());
            }
            0
        }
        _ => {
            things.fault("DetachCurrentThread: this thread was not attached".into());
            -1
        }
    }
}

unsafe extern "C" fn get_env(_: *mut JavaVM, jni: *mut *mut c_void, version: i32) -> i32 {
    let android = android();
    let mut things = android.things();
    if version != JNI_VERSION_1_6 {
        things.fault(format!("GetEnv: version {version:#x}"));
    }
    let mine = things.debug.java.mine().map(|mine| mine.jni);
    // SAFETY: per the contract of the real one there is room for it.
    unsafe { jni.write(mine.unwrap_or(0) as *mut c_void) };
    if mine.is_some() { 0 } else { -2 }
}

unsafe extern "C" fn find_class(jni: *mut JNIEnv, class: *const c_char) -> jclass {
    // SAFETY: per the contract of the real one.
    let class = unsafe { name(class) };
    let level = android().level;
    let found = enter("FindClass", jni, false, |things| {
        let java = &mut things.debug.java;
        let there = HAS.iter().find(|(has, _, _, _, since)| *has == class && *since <= level);
        match (java.refused(), there) {
            (None, Some((class, ..))) => java.give(Some(Object::Class(class))),
            _ => {
                java.throw(("java/lang/ClassNotFoundException", class));
                null_mut()
            }
        }
    });
    found.unwrap_or(null_mut())
}

fn look_up(who: &str, jni: *mut JNIEnv, class: jclass, name: String, signature: String, of_the_class: bool) -> usize {
    let level = android().level;
    let found = enter(who, jni, false, |things| {
        let Some(Object::Class(class)) = things.debug.java.find(class) else {
            things.fault(format!("{who}: that is no class"));
            return 0;
        };
        let java = &mut things.debug.java;
        let there = HAS.iter().find(|has| (has.0, has.1, has.2, has.3) == (class, &name, &signature, of_the_class) && has.4 <= level);
        match (java.refused(), there) {
            (None, Some((class, name, signature, of_the_class, _))) => {
                let address = new_address();
                java.known.insert(address, (class, name, signature, *of_the_class));
                address
            }
            _ => {
                java.throw(("java/lang/NoSuchMethodError", format!("no such member of {class}: {name}{signature}")));
                0
            }
        }
    });
    found.unwrap_or(0)
}

unsafe extern "C" fn method_id(jni: *mut JNIEnv, class: jclass, called: *const c_char, signature: *const c_char) -> jmethodID {
    // SAFETY: per the contract of the real one.
    let (called, signature) = unsafe { (name(called), name(signature)) };
    look_up("GetMethodID", jni, class, called, signature, false) as jmethodID
}

unsafe extern "C" fn static_method_id(jni: *mut JNIEnv, class: jclass, called: *const c_char, signature: *const c_char) -> jmethodID {
    // SAFETY: per the contract of the real one.
    let (called, signature) = unsafe { (name(called), name(signature)) };
    look_up("GetStaticMethodID", jni, class, called, signature, true) as jmethodID
}

unsafe extern "C" fn static_field_id(jni: *mut JNIEnv, class: jclass, called: *const c_char, signature: *const c_char) -> jfieldID {
    // SAFETY: per the contract of the real one.
    let (called, signature) = unsafe { (name(called), name(signature)) };
    look_up("GetStaticFieldID", jni, class, called, signature, true) as jfieldID
}

/// A call of a method, or a look at a field, by whichever function that `gives` this kind of thing: what stands behind the `)`
/// of a signature, or nothing for a new object.
fn call(who: &str, jni: *mut JNIEnv, on: jobject, method: usize, arguments: *const jvalue, gives: &str) -> Answer {
    let (begin, mut waited) = (std::time::Instant::now(), None);
    loop {
        // (What waits does so without having the phone for itself. A thousandth of a second later it is tried again.)
        match call_now(who, jni, on, method, arguments, gives, waited) {
            Some(answer) => return answer,
            None => thread::sleep(Duration::from_millis(1)),
        }
        waited = Some(begin.elapsed());
    }
}

/// The same, or nothing if it has to wait. `waited`: for so long it has done so.
fn call_now(
    who: &str,
    jni: *mut JNIEnv,
    on: jobject,
    method: usize,
    arguments: *const jvalue,
    gives: &str,
    waited: Option<Duration>,
) -> Option<Answer> {
    let answer = enter(who, jni, false, |things| {
        let java = &mut things.debug.java;
        let (on, known) = (java.find(on), java.known.get(&method).copied());
        let (Some(on), Some((class, name, signature, of_the_class))) = (on, known) else {
            things.fault(format!("{who}: there is no such object, or no such method"));
            return Some(Answer::Nothing);
        };
        let what = format!("{who}: {class}.{name}{signature}");
        let is_new = name == "<init>";
        let fits = match &on {
            Object::Class(on) if of_the_class || is_new => *on == class,
            on => !of_the_class && !is_new && on.is_a(class),
        };
        let kind = signature.rsplit(')').next().unwrap_or_default();
        let kind = if is_new {
            ""
        } else if kind.starts_with(['L', '[']) {
            "L"
        } else {
            kind
        };
        if !fits || kind != gives {
            things.fault(format!("{what}: not of this object, or it gives something else"));
            return Some(Answer::Nothing);
        }
        let arguments = if signature.starts_with('(') { java.given(signature, arguments) } else { Ok(Vec::new()) };
        let arguments = match arguments {
            Ok(arguments) => arguments,
            Err(why) => {
                things.fault(format!("{what}: {why}"));
                return Some(Answer::Nothing);
            }
        };
        match if waited.is_none() { java.refused() } else { None } {
            Some(Refusal::GivesNothing) if gives == "L" => return Some(Answer::Thing(None)),
            // (It has changed nothing.)
            Some(Refusal::GivesNothing) if name == "update" => return Some(Answer::Number(0)),
            Some(_) => {
                java.throw(("java/lang/SecurityException", format!("nobody may call {name}")));
                return Some(Answer::Nothing);
            }
            None => {}
        }
        java.waits -= usize::from(waited.is_some());
        let of_a_connection = java.servers.does(&on, name, &arguments, waited.unwrap_or_default());
        match of_a_connection.unwrap_or_else(|| java.does(on, class, name, &arguments)) {
            Ok(answer) => Some(answer),
            Err(Wrong::NotYet) => {
                java.waits += 1;
                None
            }
            Err(Wrong::Throws(thrown)) => {
                java.throw(thrown);
                Some(Answer::Nothing)
            }
            Err(Wrong::Fault(why)) => {
                things.fault(format!("{what}: {why}"));
                Some(Answer::Nothing)
            }
        }
    });
    answer.unwrap_or(Some(Answer::Nothing))
}

/// Why a method does not do what it is asked.
pub(super) enum Wrong {
    /// It is still waiting for something.
    NotYet,
    /// It says no, as it might on a phone.
    Throws(Thrown),
    /// Nobody should have asked it like this.
    Fault(String),
}

pub(super) fn fault<T>(why: &str) -> Result<T, Wrong> {
    Err(Wrong::Fault(why.into()))
}

impl Java {
    /// What the methods do.
    fn does(&mut self, on: Object, class: &str, name: &str, given: &[Given]) -> Result<Answer, Wrong> {
        use Given::{Number, Thing};
        let intent = |intent: Intent| Ok(Answer::Thing(Some(Object::Intent(Arc::new(Mutex::new(intent))))));
        Ok(match (name, on, given) {
            ("toString", Object::Thrown(class, words), []) => {
                Answer::Thing(Some(Object::Text(format!("{}: {words}", class.replace('/', ".")))))
            }
            ("getCause", Object::Thrown(_, words), []) => Answer::Thing(cause(&words)),
            ("valueOf", _, [Number(number)]) => Answer::Thing(Some(Object::Integer(*number))),
            ("EXTERNAL_CONTENT_URI", ..) => Answer::Thing(Some(Object::Files)),

            ("getApplicationContext", ..) => Answer::Thing(Some(Object::Application)),
            ("getContentResolver", ..) => Answer::Thing(Some(Object::Resolver)),
            ("getSystemService", _, [Thing(Some(Object::Text(service)))]) => {
                Answer::Thing((service == "activity").then_some(Object::Manager))
            }
            ("startActivity", Object::Application, [Thing(Some(Object::Intent(what)))]) => {
                let what = what.lock().unwrap_or_else(PoisonError::into_inner).clone();
                if what.flags & FLAG_ACTIVITY_NEW_TASK == 0 {
                    let words = "Calling startActivity() from outside of an Activity context requires the FLAG_ACTIVITY_NEW_TASK flag.";
                    return Err(Wrong::Throws(("android/util/AndroidRuntimeException", words.into())));
                }
                self.started.push(what);
                Answer::Nothing
            }
            ("startActivity", Object::Activity, _) => return fault("an activity does that on its own thread only"),

            ("<init>", _, []) if class.ends_with("ContentValues") => Answer::Thing(Some(Object::Values(Arc::default()))),
            ("put", Object::Values(values), [Thing(Some(Object::Text(name))), Thing(Some(value))]) => {
                values.lock().unwrap_or_else(PoisonError::into_inner).insert(name.clone(), value.clone());
                Answer::Nothing
            }

            ("insert", _, [Thing(Some(Object::Files)), Thing(Some(Object::Values(values)))]) => {
                let values = values.lock().unwrap_or_else(PoisonError::into_inner);
                let text = |name: &str| match values.get(name) {
                    Some(Object::Text(text)) => Ok(text.clone()),
                    _ => fault(&format!("the new file has no {name}")),
                };
                let (name, kind, folder) = (text("_display_name")?, text("mime_type")?, text("relative_path")?);
                if !(folder == "Download" || folder.starts_with("Download/")) {
                    let words = format!("Primary directory {folder} not allowed");
                    return Err(Wrong::Throws(("java/lang/IllegalArgumentException", words)));
                }
                let pending = matches!(values.get("is_pending"), Some(Object::Integer(1)));
                let shared = self.shared.clone().unwrap_or("/nowhere".into());
                let path = shared.join(format!("{}", self.files.len()));
                self.files.push(Some(SharedFile { folder, name, kind, pending, path }));
                Answer::Thing(Some(Object::File(self.files.len() - 1)))
            }
            ("openFileDescriptor", _, [Thing(Some(Object::File(file))), Thing(Some(Object::Text(mode)))]) if mode == "w" => {
                if self.files[*file].as_ref().is_some_and(|file| !file.pending) {
                    return fault("others can see the file, and there is nothing in it yet");
                }
                let there = self.files[*file].as_ref().map(|file| File::create(&file.path));
                // (What is open for reading takes nothing either.)
                let of_a_full_phone = self.files[*file].as_ref().filter(|_| self.is_full).map(|file| File::open(&file.path));
                match of_a_full_phone.or(there) {
                    Some(Ok(there)) => {
                        let there = Arc::new(Mutex::new(Some(there)));
                        self.opened.push(Arc::downgrade(&there));
                        Answer::Thing(Some(Object::Descriptor(there)))
                    }
                    Some(Err(why)) => return Err(Wrong::Throws(("java/io/FileNotFoundException", format!("{why}")))),
                    None => return Err(Wrong::Throws(("java/io/FileNotFoundException", "No item".into()))),
                }
            }
            ("getFd", Object::Descriptor(file), []) => match &*file.lock().unwrap_or_else(PoisonError::into_inner) {
                Some(file) => Answer::Number(file.as_raw_fd()),
                None => return Err(Wrong::Throws(("java/lang/IllegalStateException", "Already closed".into()))),
            },
            ("close", Object::Descriptor(file), []) => {
                let Some(file) = file.lock().unwrap_or_else(PoisonError::into_inner).take() else { return Ok(Answer::Nothing) };
                // (It belongs to Java. Whoever closes its number closes a file of somebody else the next time.)
                if file.metadata().is_err() {
                    core::mem::forget(file);
                    return fault("somebody else has closed it");
                }
                Answer::Nothing
            }
            ("update", _, [Thing(Some(Object::File(file))), Thing(Some(Object::Values(values))), Thing(None), Thing(None)]) => {
                let values = values.lock().unwrap_or_else(PoisonError::into_inner);
                if values.len() != 1 || !matches!(values.get("is_pending"), Some(Object::Integer(0))) {
                    return fault("something else than that the file is done");
                }
                if self.open() > 0 {
                    return fault("the file is still open");
                }
                let Some(file) = &mut self.files[*file] else { return Ok(Answer::Number(0)) };
                file.pending = false;
                Answer::Number(1)
            }
            ("delete", _, [Thing(Some(Object::File(file))), Thing(None), Thing(None)]) => {
                let file = self.files[*file].take();
                Answer::Number(file.map_or(0, |file| fs::remove_file(file.path).map_or(1, |()| 1)))
            }

            ("<init>", _, [Thing(Some(Object::Text(action)))]) if class.ends_with("Intent") => {
                return intent(Intent { action: action.clone(), ..Intent::default() });
            }
            ("createChooser", _, [Thing(Some(Object::Intent(what))), Thing(title)]) => {
                let what = what.lock().unwrap_or_else(PoisonError::into_inner).clone();
                let title = if let Some(Object::Text(title)) = title { title.clone() } else { String::new() };
                let choose = Some((Box::new(what), title));
                return intent(Intent { action: "CHOOSER".into(), choose, ..Intent::default() });
            }
            (_, Object::Intent(it), given) => {
                let mut changed = it.lock().unwrap_or_else(PoisonError::into_inner);
                match (name, given) {
                    ("setType", [Thing(Some(Object::Text(kind)))]) => changed.kind = Some(kind.clone()),
                    ("addFlags", [Number(flags)]) => changed.flags |= flags,
                    ("putExtra", [Thing(Some(Object::Text(name))), Thing(Some(Object::File(file)))]) => {
                        changed.extras.insert(name.clone(), *file);
                    }
                    _ => return fault("not with these arguments"),
                }
                drop(changed);
                Answer::Thing(Some(Object::Intent(it)))
            }

            ("getHistoricalProcessExitReasons", _, [Thing(None), Number(0), Number(most)]) => {
                Answer::Thing(Some(Object::List(self.exits.iter().take(*most as usize).cloned().collect())))
            }
            ("size", Object::List(all), []) => Answer::Number(all.len() as i32),
            ("get", Object::List(all), [Number(at)]) => match all.get(*at as usize) {
                Some(exit) => Answer::Thing(Some(Object::Exit(exit.clone()))),
                None => return Err(Wrong::Throws(("java/lang/IndexOutOfBoundsException", format!("Index: {at}, Size: {}", all.len())))),
            },
            ("getReason", Object::Exit(exit), []) => Answer::Number(exit.reason),
            ("getStatus", Object::Exit(exit), []) => Answer::Number(exit.status),
            ("getPid", Object::Exit(exit), []) => Answer::Number(exit.pid),
            ("getTimestamp", Object::Exit(exit), []) => Answer::Long(exit.moment),
            ("getDescription", Object::Exit(exit), []) => Answer::Thing(exit.description.map(Object::Text)),
            _ => return fault("not with these arguments"),
        })
    }
}

/// A reference to what a call has given.
fn reference(jni: *mut JNIEnv, answer: Answer) -> jobject {
    let Answer::Thing(thing) = answer else { return null_mut() };
    enter("a call", jni, true, |things| things.debug.java.give(thing)).unwrap_or(null_mut())
}

unsafe extern "C" fn new_object(jni: *mut JNIEnv, class: jclass, method: jmethodID, arguments: *const jvalue) -> jobject {
    reference(jni, call("NewObjectA", jni, class, method as usize, arguments, ""))
}

unsafe extern "C" fn call_object(jni: *mut JNIEnv, on: jobject, method: jmethodID, arguments: *const jvalue) -> jobject {
    reference(jni, call("CallObjectMethodA", jni, on, method as usize, arguments, "L"))
}

unsafe extern "C" fn call_static_object(jni: *mut JNIEnv, class: jclass, method: jmethodID, arguments: *const jvalue) -> jobject {
    reference(jni, call("CallStaticObjectMethodA", jni, class, method as usize, arguments, "L"))
}

unsafe extern "C" fn static_object_field(jni: *mut JNIEnv, class: jclass, field: jfieldID) -> jobject {
    reference(jni, call("GetStaticObjectField", jni, class, field as usize, core::ptr::null(), "L"))
}

unsafe extern "C" fn call_int(jni: *mut JNIEnv, on: jobject, method: jmethodID, arguments: *const jvalue) -> i32 {
    if let Answer::Number(number) = call("CallIntMethodA", jni, on, method as usize, arguments, "I") { number } else { 0 }
}

unsafe extern "C" fn call_long(jni: *mut JNIEnv, on: jobject, method: jmethodID, arguments: *const jvalue) -> i64 {
    if let Answer::Long(number) = call("CallLongMethodA", jni, on, method as usize, arguments, "J") { number } else { 0 }
}

unsafe extern "C" fn call_void(jni: *mut JNIEnv, on: jobject, method: jmethodID, arguments: *const jvalue) {
    call("CallVoidMethodA", jni, on, method as usize, arguments, "V");
}

unsafe extern "C" fn exception_occurred(jni: *mut JNIEnv) -> jthrowable {
    let thrown = enter("ExceptionOccurred", jni, true, |things| {
        let java = &mut things.debug.java;
        let thrown = java.mine().and_then(|mine| mine.thrown.clone());
        java.give(thrown)
    });
    thrown.unwrap_or(null_mut())
}

unsafe extern "C" fn exception_clear(jni: *mut JNIEnv) {
    enter("ExceptionClear", jni, true, |things| things.debug.java.mine().map(|mine| mine.thrown = None));
}

unsafe extern "C" fn exception_check(jni: *mut JNIEnv) -> u8 {
    let thrown = enter("ExceptionCheck", jni, true, |things| things.debug.java.mine().is_some_and(|mine| mine.thrown.is_some()));
    u8::from(thrown == Some(true))
}

unsafe extern "C" fn push_frame(jni: *mut JNIEnv, room: i32) -> i32 {
    let pushed = enter("PushLocalFrame", jni, false, |things| {
        if room <= 0 {
            things.fault("PushLocalFrame: without room for anything".into());
        }
        let java = &mut things.debug.java;
        if java.refused().is_some() {
            java.throw(("java/lang/OutOfMemoryError", "no room for a frame".into()));
            return -1;
        }
        java.mine().map_or(-1, |mine| {
            mine.frames.push(Frame { room: room.max(0) as usize, there: HashMap::new() });
            0
        })
    });
    pushed.unwrap_or(-1)
}

unsafe extern "C" fn pop_frame(jni: *mut JNIEnv, keep: jobject) -> jobject {
    enter("PopLocalFrame", jni, true, |things| {
        let mine = things.debug.java.mine().filter(|mine| mine.frames.len() > 1);
        let popped = mine.and_then(|mine| mine.frames.pop()).is_some();
        if !popped || !keep.is_null() {
            things.fault("PopLocalFrame: there is none, or something is to be kept".into());
        }
    });
    null_mut()
}

unsafe extern "C" fn new_string(jni: *mut JNIEnv, text: *const c_char) -> jstring {
    // SAFETY: per the contract of the real one it ends.
    let text = unsafe { name(text) };
    let made = enter("NewStringUTF", jni, false, |things| {
        let java = &mut things.debug.java;
        if java.refused().is_some() {
            java.throw(("java/lang/OutOfMemoryError", "no room for a text".into()));
            return null_mut();
        }
        java.give(Some(Object::Text(text)))
    });
    made.unwrap_or(null_mut())
}

/// The units of a text of Java's.
fn units(who: &str, jni: *mut JNIEnv, text: jstring) -> Vec<u16> {
    let units = enter(who, jni, false, |things| match things.debug.java.find(text) {
        Some(Object::Text(text)) => text.encode_utf16().collect(),
        _ => {
            things.fault(format!("{who}: that is no text"));
            Vec::new()
        }
    });
    units.unwrap_or_default()
}

unsafe extern "C" fn string_length(jni: *mut JNIEnv, text: jstring) -> i32 {
    units("GetStringLength", jni, text).len() as i32
}

unsafe extern "C" fn string_region(jni: *mut JNIEnv, text: jstring, from: i32, long: i32, into: *mut c_char) {
    let units = units("GetStringUTFRegion", jni, text);
    let Some(units) = units.get(from as usize..from as usize + long as usize) else {
        android().things().fault("GetStringUTFRegion: there is not so much of it".into());
        return;
    };
    let mut bytes = Vec::new();
    for unit in units {
        match *unit {
            unit @ 1..=0x7f => bytes.push(unit as u8),
            unit @ (0 | 0x80..=0x7ff) => bytes.extend([0xc0 | (unit >> 6) as u8, 0x80 | (unit & 0x3f) as u8]),
            unit => bytes.extend([0xe0 | (unit >> 12) as u8, 0x80 | (unit >> 6 & 0x3f) as u8, 0x80 | (unit & 0x3f) as u8]),
        }
    }
    bytes.push(0);
    // SAFETY: per the contract of the real one there is room for that.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), into.cast(), bytes.len()) };
}

unsafe extern "C" fn is_instance(jni: *mut JNIEnv, on: jobject, class: jclass) -> u8 {
    let is_one = enter("IsInstanceOf", jni, false, |things| {
        let java = &mut things.debug.java;
        let (Some(on), Some(Object::Class(class))) = (java.find(on), java.find(class)) else {
            things.fault("IsInstanceOf: there is no such object, or no such class".into());
            return false;
        };
        on.is_a(class)
    });
    u8::from(is_one == Some(true))
}

unsafe extern "C" fn new_global(jni: *mut JNIEnv, of: jobject) -> jobject {
    let kept = enter("NewGlobalRef", jni, false, |things| {
        let java = &mut things.debug.java;
        let refused = java.refused();
        if refused.is_some_and(|how| how != Refusal::GivesNothing) {
            java.throw(("java/lang/OutOfMemoryError", "no room for a reference".into()));
        }
        let Some(object) = java.find(of).filter(|_| refused.is_none()) else { return null_mut() };
        let address = new_address();
        java.global.insert(address, object);
        java.kept += 1;
        address as jobject
    });
    kept.unwrap_or(null_mut())
}

unsafe extern "C" fn delete_global(jni: *mut JNIEnv, of: jobject) {
    // (This one may be called at any time.)
    enter("DeleteGlobalRef", jni, true, |things| {
        let java = &mut things.debug.java;
        match java.global.remove(&(of as usize)) {
            Some(Object::Activity) | None => things.fault("DeleteGlobalRef: that is nobody's any more, or not the program's".into()),
            Some(_) => java.kept -= 1,
        }
    });
}

/// Something that is made of memory, unless there is none.
fn made(who: &str, jni: *mut JNIEnv, what: impl FnOnce(&mut super::Things) -> Option<Object>) -> jobject {
    let made = enter(who, jni, false, |things| {
        match things.debug.java.refused() {
            Some(Refusal::GivesNothing) => return null_mut(),
            Some(_) => {
                things.debug.java.throw(("java/lang/OutOfMemoryError", "no room for it".into()));
                return null_mut();
            }
            None => {}
        }
        let object = what(things);
        things.debug.java.give(object)
    });
    made.unwrap_or(null_mut())
}

unsafe extern "C" fn new_things(jni: *mut JNIEnv, count: i32, class: jclass, first: jobject) -> jobject {
    made("NewObjectArray", jni, |things| {
        let java = &mut things.debug.java;
        let (class, first) = (java.find(class), java.find(first));
        let Some(Object::Class(class)) = class else {
            things.fault("NewObjectArray: that is no class".into());
            return None;
        };
        Some(Object::Things(class, Arc::new(Mutex::new(vec![first; count as usize]))))
    })
}

unsafe extern "C" fn new_bytes(jni: *mut JNIEnv, count: i32) -> jobject {
    made("NewByteArray", jni, |_| Some(Object::Bytes(Arc::new(Mutex::new(vec![0; count as usize])))))
}

/// Looks for a row of something, and does something with it. If it cannot, Java throws something.
fn row<T>(
    who: &str,
    jni: *mut JNIEnv,
    all: jobject,
    may_refuse: bool,
    work: impl FnOnce(&mut super::Things, Object) -> Option<T>,
) -> Option<T> {
    let done = enter(who, jni, false, |things| {
        let Some(all @ (Object::Things(..) | Object::Bytes(_))) = things.debug.java.find(all) else {
            things.fault(format!("{who}: that is no row of anything"));
            return None;
        };
        let refused = may_refuse && things.debug.java.refused().is_some();
        let done = if refused { None } else { work(things, all) };
        if done.is_none() {
            things.debug.java.throw(("java/lang/ArrayIndexOutOfBoundsException", "not so many, or not of this kind".into()));
        }
        done
    });
    done.flatten()
}

fn of<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

unsafe extern "C" fn length(jni: *mut JNIEnv, all: jobject) -> i32 {
    let length = row("GetArrayLength", jni, all, false, |_, all| match all {
        Object::Things(_, all) => Some(of(&all).len()),
        Object::Bytes(all) => Some(of(&all).len()),
        _ => None,
    });
    length.unwrap_or(0) as i32
}

unsafe extern "C" fn thing_at(jni: *mut JNIEnv, all: jobject, at: i32) -> jobject {
    let thing = row("GetObjectArrayElement", jni, all, true, |things, all| {
        let Object::Things(_, all) = all else { return None };
        let thing = of(&all).get(at as usize).cloned()?;
        Some(things.debug.java.give(thing))
    });
    thing.unwrap_or(null_mut())
}

unsafe extern "C" fn put_thing_at(jni: *mut JNIEnv, all: jobject, at: i32, what: jobject) {
    row("SetObjectArrayElement", jni, all, true, |things, all| {
        let Object::Things(class, all) = all else { return None };
        let what = things.debug.java.find(what).filter(|what| what.is_a(class));
        *of(&all).get_mut(at as usize)? = Some(what?);
        Some(())
    });
}

unsafe extern "C" fn put_bytes(jni: *mut JNIEnv, all: jobject, from: i32, count: i32, bytes: *const i8) {
    row("SetByteArrayRegion", jni, all, true, |_, all| {
        let Object::Bytes(all) = all else { return None };
        // SAFETY: per the contract of the real one so many are there.
        let bytes = unsafe { core::slice::from_raw_parts(bytes.cast::<u8>(), count as usize) };
        of(&all).get_mut(from as usize..from as usize + count as usize)?.copy_from_slice(bytes);
        Some(())
    });
}

unsafe extern "C" fn take_bytes(jni: *mut JNIEnv, all: jobject, from: i32, count: i32, into: *mut i8) {
    row("GetByteArrayRegion", jni, all, true, |_, all| {
        let Object::Bytes(all) = all else { return None };
        let all = of(&all);
        let bytes = all.get(from as usize..from as usize + count as usize)?;
        // SAFETY: per the contract of the real one there is room for so many.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), into.cast(), bytes.len()) };
        Some(())
    });
}

/// Whatever else is in the tables.
unsafe extern "C" fn nothing_of_this() {
    android().things().fault("something of Java was called that nobody has declared".into());
}

fn table() -> &'static [usize] {
    let mut table = vec![nothing_of_this as *const () as usize; 233];
    FindClass.put(&mut table, find_class);
    ExceptionOccurred.put(&mut table, exception_occurred);
    ExceptionClear.put(&mut table, exception_clear);
    ExceptionCheck.put(&mut table, exception_check);
    PushLocalFrame.put(&mut table, push_frame);
    PopLocalFrame.put(&mut table, pop_frame);
    GetMethodID.put(&mut table, method_id);
    GetStaticMethodID.put(&mut table, static_method_id);
    GetStaticFieldID.put(&mut table, static_field_id);
    GetStaticObjectField.put(&mut table, static_object_field);
    NewObjectA.put(&mut table, new_object);
    CallObjectMethodA.put(&mut table, call_object);
    CallIntMethodA.put(&mut table, call_int);
    CallLongMethodA.put(&mut table, call_long);
    CallVoidMethodA.put(&mut table, call_void);
    CallStaticObjectMethodA.put(&mut table, call_static_object);
    NewStringUTF.put(&mut table, new_string);
    GetStringLength.put(&mut table, string_length);
    GetStringUTFRegion.put(&mut table, string_region);
    IsInstanceOf.put(&mut table, is_instance);
    NewGlobalRef.put(&mut table, new_global);
    DeleteGlobalRef.put(&mut table, delete_global);
    GetArrayLength.put(&mut table, length);
    NewObjectArray.put(&mut table, new_things);
    GetObjectArrayElement.put(&mut table, thing_at);
    SetObjectArrayElement.put(&mut table, put_thing_at);
    NewByteArray.put(&mut table, new_bytes);
    GetByteArrayRegion.put(&mut table, take_bytes);
    SetByteArrayRegion.put(&mut table, put_bytes);
    Box::leak(table.into_boxed_slice())
}

fn invoke_table() -> &'static [usize] {
    let mut table = vec![nothing_of_this as *const () as usize; 8];
    AttachCurrentThread.put(&mut table, attach);
    DetachCurrentThread.put(&mut table, detach);
    GetEnv.put(&mut table, get_env);
    Box::leak(table.into_boxed_slice())
}

impl Phone {
    /// The files that the program has put where others may see them, or is about to.
    pub fn shared_files(&self) -> Vec<SharedFile> {
        self.android.things().debug.java.files.iter().flatten().cloned().collect()
    }

    /// What the program wants others to do.
    pub fn started(&self) -> Vec<Intent> {
        self.android.things().debug.java.started.clone()
    }

    /// Nobody can write anything more into those files, although there may still be new ones; or that is over.
    pub fn is_full(&self, is_full: bool) {
        self.android.things().debug.java.is_full = is_full;
    }

    /// Refuses what Java is asked for next but so many times: 1 is the very next.
    pub fn refuse(&self, next: usize, how: Refusal) {
        let mut things = self.android.things();
        let java = &mut things.debug.java;
        java.refuse = Some((java.asked + next, how));
    }

    /// Refuses whatever the thread of this name asks Java for from now on.
    pub fn refuses_all_to(&self, thread: &str) {
        self.android.things().debug.java.deaf_to = Some(thread.into());
    }

    /// The connections that the program has begun, each as far as it got.
    pub fn talks(&self) -> Vec<Talk> {
        self.android.things().debug.java.servers.talks()
    }

    /// Java closes the connections that nobody has any more, as it does sooner or later. (Whoever needs that has not closed one.)
    pub fn tidies_up(&self) {
        self.android.things().debug.java.servers.tidy_up();
    }

    /// How many calls into Java wait for something, right now.
    pub fn waits(&self) -> usize {
        self.android.things().debug.java.waits
    }

    /// Whether some thread of the program still asks Java for something, or is about to.
    pub fn asks_java(&self) -> bool {
        self.android.things().debug.java.has_threads()
    }

    /// How often Java was asked for something that it might have refused.
    pub fn asked(&self) -> usize {
        self.android.things().debug.java.asked
    }
}
