//! Java, for whoever needs something of Android that only Java has there. There is none in this program: all goes through the
//! functions that Java offers to programs without any, each at its place in a table that it hands out, and whatever a class has
//! is asked for by its name. Nothing of this is in the package without internet that everybody gets.
//!
//! `cargo run -p xtask -- abi` compares the places and types with the NDK's `jni.h`, and each class, name and signature that
//! somebody asks for with the `android.jar` of the SDK, which also says since which Android it is there.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

#[cfg(feature = "abi-table")]
use alloc::{format, string::String};
use alloc::{vec, vec::Vec};
use core::ffi::{CStr, c_char, c_void};
use core::marker::PhantomData;
use core::ptr::null_mut;

#[cfg(feature = "abi-table")]
mod begin;
#[cfg(feature = "internet")]
mod connection;
/// What the connection asks for by its name. (Whoever compares it with what Android has sees it from outside, and nobody else.)
#[cfg(feature = "abi-table")]
pub mod names;
#[cfg(all(feature = "internet", not(feature = "abi-table")))]
mod names;

#[cfg(feature = "abi-table")]
pub use begin::{JavaVMInitArgs, JavaVMOption, begin, leave};
#[cfg(feature = "internet")]
pub use connection::https;

macro_rules! opaque {
    ($($name:ident),*) => {$(
        #[repr(C)]
        pub struct $name {
            _opaque: [u8; 0],
        }
    )*};
}
// Only ever pointed at.
opaque!(JavaVM, JNIEnv, _jmethodID, _jfieldID);
pub type jobject = *mut c_void;
pub type jclass = jobject;
pub type jstring = jobject;
pub type jthrowable = jobject;
pub type jarray = jobject;
pub type jobjectArray = jarray;
pub type jbyteArray = jarray;
pub type jmethodID = *mut _jmethodID;
pub type jfieldID = *mut _jfieldID;

/// One argument of a call, or what it gives back.
#[repr(C)]
#[derive(Clone, Copy)]
pub union jvalue {
    /// Yes or no: 1 or 0.
    pub z: u8,
    pub i: i32,
    pub j: i64,
    pub l: jobject,
}

/// What a thread says of itself that comes to Java and was not started by it. If it has no name to say it gets one from Java,
/// and is called that from then on, wherever it is seen.
#[repr(C)]
pub struct JavaVMAttachArgs {
    pub version: i32,
    pub name: *const c_char,
    pub group: jobject,
}

/// Which of its versions we ask for. Every Android has it.
pub const JNI_VERSION_1_6: i32 = 0x0001_0006;

/// A function in a table of functions, and which one it is there.
pub struct Entry<F> {
    number: usize,
    kind: PhantomData<F>,
}

impl<F: Copy> Entry<F> {
    const fn at(number: usize) -> Self {
        Self { number, kind: PhantomData }
    }

    /// # Safety
    /// `of` is what Java calls a `JNIEnv *` or a `JavaVM *`, whichever has this function.
    unsafe fn get<T>(&self, of: *mut T) -> F {
        // SAFETY: per the contract above it points to a pointer to such a table, whose function there has this type, as the
        // compiler of the NDK has said.
        unsafe { (*of.cast::<*const F>()).add(self.number).read() }
    }

    /// Puts a function there, for a test that plays Java.
    #[cfg(feature = "abi-table")]
    pub fn put(&self, table: &mut [usize], function: F) {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: the address of a function, which is what `get` takes out again.
        table[self.number] = unsafe { core::mem::transmute_copy(&function) };
    }
}

macro_rules! entries {
    ($( $(#[$doc:meta])* $table:ident.$name:ident at $number:literal: fn($($t:ty),*) $(-> $ret:ty)?; )*) => {
        $( $(#[$doc])* pub const $name: Entry<unsafe extern "C" fn($($t),*) $(-> $ret)?> = Entry::at($number); )*

        #[cfg(feature = "abi-table")]
        fn entries(out: &mut Vec<String>) {
            $(
                let (table, name) = (stringify!($table), stringify!($name));
                let (takes, gives): (&[&str], _) = (&[$(stringify!($t)),*], concat!("" $(, " -> ", stringify!($ret))?));
                out.push(format!("off {table}.{name} {}", 8 * $number));
                out.push(format!("field {table}.{name} Option<unsafe extern \"C\" fn({}){gives}>", takes.join(", ")));
            )*
        }
    };
}

entries! {
    /// This thread may ask Java for something from now on, with what is put there.
    JNIInvokeInterface.AttachCurrentThread at 4: fn(*mut JavaVM, *mut *mut JNIEnv, *mut c_void) -> i32;
    /// And no more. All that it has got from there is gone.
    JNIInvokeInterface.DetachCurrentThread at 5: fn(*mut JavaVM) -> i32;
    /// What is put there if it may do so already. Not 0 if not.
    JNIInvokeInterface.GetEnv at 6: fn(*mut JavaVM, *mut *mut c_void, i32) -> i32;

    JNINativeInterface.FindClass at 6: fn(*mut JNIEnv, *const c_char) -> jclass;
    /// What was thrown and nobody has looked at yet. Until `ExceptionClear` hardly anything else may be called.
    JNINativeInterface.ExceptionOccurred at 15: fn(*mut JNIEnv) -> jthrowable;
    JNINativeInterface.ExceptionClear at 17: fn(*mut JNIEnv);
    JNINativeInterface.ExceptionCheck at 228: fn(*mut JNIEnv) -> u8;
    /// All references that are got after the first one are given back by the second one.
    JNINativeInterface.PushLocalFrame at 19: fn(*mut JNIEnv, i32) -> i32;
    JNINativeInterface.PopLocalFrame at 20: fn(*mut JNIEnv, jobject) -> jobject;
    /// Another reference to the same thing, for all threads, until the second one gives it back. (0: there is no memory for it.)
    JNINativeInterface.NewGlobalRef at 21: fn(*mut JNIEnv, jobject) -> jobject;
    JNINativeInterface.DeleteGlobalRef at 22: fn(*mut JNIEnv, jobject);
    /// Whether a thing is of this class. (Null is of each.)
    JNINativeInterface.IsInstanceOf at 32: fn(*mut JNIEnv, jobject, jclass) -> u8;

    JNINativeInterface.GetMethodID at 33: fn(*mut JNIEnv, jclass, *const c_char, *const c_char) -> jmethodID;
    JNINativeInterface.GetStaticMethodID at 113: fn(*mut JNIEnv, jclass, *const c_char, *const c_char) -> jmethodID;
    JNINativeInterface.GetStaticFieldID at 144: fn(*mut JNIEnv, jclass, *const c_char, *const c_char) -> jfieldID;
    JNINativeInterface.GetStaticObjectField at 145: fn(*mut JNIEnv, jclass, jfieldID) -> jobject;
    JNINativeInterface.NewObjectA at 30: fn(*mut JNIEnv, jclass, jmethodID, *const jvalue) -> jobject;
    JNINativeInterface.CallObjectMethodA at 36: fn(*mut JNIEnv, jobject, jmethodID, *const jvalue) -> jobject;
    JNINativeInterface.CallIntMethodA at 51: fn(*mut JNIEnv, jobject, jmethodID, *const jvalue) -> i32;
    JNINativeInterface.CallLongMethodA at 54: fn(*mut JNIEnv, jobject, jmethodID, *const jvalue) -> i64;
    JNINativeInterface.CallVoidMethodA at 63: fn(*mut JNIEnv, jobject, jmethodID, *const jvalue);
    JNINativeInterface.CallStaticObjectMethodA at 116: fn(*mut JNIEnv, jclass, jmethodID, *const jvalue) -> jobject;

    JNINativeInterface.NewStringUTF at 167: fn(*mut JNIEnv, *const c_char) -> jstring;
    /// How many units of 16 bits a text has, and some of them in Java's own kind of UTF-8, with a 0 at the end.
    JNINativeInterface.GetStringLength at 164: fn(*mut JNIEnv, jstring) -> i32;
    JNINativeInterface.GetStringUTFRegion at 221: fn(*mut JNIEnv, jstring, i32, i32, *mut c_char);

    /// Rows of things, and of bytes.
    JNINativeInterface.GetArrayLength at 171: fn(*mut JNIEnv, jarray) -> i32;
    JNINativeInterface.NewObjectArray at 172: fn(*mut JNIEnv, i32, jclass, jobject) -> jobjectArray;
    JNINativeInterface.GetObjectArrayElement at 173: fn(*mut JNIEnv, jobjectArray, i32) -> jobject;
    JNINativeInterface.SetObjectArrayElement at 174: fn(*mut JNIEnv, jobjectArray, i32, jobject);
    JNINativeInterface.NewByteArray at 176: fn(*mut JNIEnv, i32) -> jbyteArray;
    JNINativeInterface.GetByteArrayRegion at 200: fn(*mut JNIEnv, jbyteArray, i32, i32, *mut i8);
    JNINativeInterface.SetByteArrayRegion at 208: fn(*mut JNIEnv, jbyteArray, i32, i32, *const i8);
}

/// What something is that a class has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    New,
    Method,
    Static,
    /// With a value that belongs to the class.
    Field,
    /// The class itself.
    Class,
}

/// Something that is asked for by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    pub class: &'static CStr,
    pub kind: Kind,
    pub name: &'static CStr,
    /// What it takes and what it gives, as Java writes that down.
    pub signature: &'static CStr,
    /// The API level of the oldest Android that is asked for it. An older one is not.
    pub from: i32,
}

impl Member {
    /// From which Android on, what it is, the class that has it, its name, and what it takes and gives.
    #[cfg(feature = "abi-table")]
    pub fn line(&self) -> String {
        let [class, name, signature] = [self.class, self.name, self.signature].map(|text| text.to_str().expect("ASCII"));
        format!("{} {:?} {class} {name} {signature}", self.from, self.kind)
    }
}

/// Whatever somebody asks Java for, by class, in one place: a name for each, and `MEMBERS` with all of them, for the comparison
/// with Android's own classes. A wrong text would be found by a phone only.
#[macro_export]
macro_rules! members_of_java {
    ($( $class:literal { $( $constant:ident = $kind:ident $name:literal $signature:literal from $from:literal; )* } )*) => {
        $($( pub const $constant: $crate::java::Member = $crate::java::Member {
            class: $class,
            kind: $crate::java::Kind::$kind,
            name: $name,
            signature: $signature,
            from: $from,
        }; )*)*

        /// All that is asked for here.
        #[cfg(feature = "abi-table")]
        pub const MEMBERS: &[$crate::java::Member] = &[$($($constant,)*)*];
    };
}
pub use crate::members_of_java as members;

/// So many things of Java's are in hand at a time at most: what the calls give, the texts for them, and a class for each.
const ROOM: i32 = 64;

/// The Java of this process, and how old the Android is that it belongs to. Any thread may ask it for something ([`Java`]).
#[derive(Clone, Copy, Debug)]
pub struct Machine {
    vm: *mut JavaVM,
    level: i32,
}

// SAFETY: it belongs to the process, not to a thread of it, and is there as long as that. Every thread may come to it.
unsafe impl Send for Machine {}
// SAFETY: as above.
unsafe impl Sync for Machine {}

impl Machine {
    /// # Safety
    /// `vm` is the `JavaVM *` of this process, as Java has given it out, and stays there until the process ends. `level` is the
    /// API level of this Android.
    pub unsafe fn new(vm: *mut c_void, level: i32) -> Self {
        Self { vm: vm.cast(), level }
    }
}

/// This thread, while it may ask Java for something.
pub struct Java {
    machine: Machine,
    jni: *mut JNIEnv,
    /// It could not do so before.
    ours: bool,
}

/// What a call gives. A thing of Java's belongs to this thread, until the frame ends in which it was got ([`Java::apart`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Nothing,
    Number(i32),
    Long(i64),
    /// Or null.
    Thing(jobject),
}

/// Why Java has not done something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It does not talk to this thread, and says this number instead.
    Unheard(i32),
    /// It has no memory for what it would have to give.
    Full,
    /// This Android is older than what it was asked for.
    TooOld,
    /// It was asked of nothing.
    OfNothing,
    /// It has thrown this, or cannot even say what. That is taken away from there, and Java may be asked for something again.
    Thrown(jthrowable),
}

/// An argument that is a thing of Java's, or null.
pub fn thing(thing: jobject) -> jvalue {
    jvalue { l: thing }
}

/// One that is a number.
pub fn number(number: i32) -> jvalue {
    jvalue { i: number }
}

/// One that is yes.
pub fn yes() -> jvalue {
    jvalue { z: 1 }
}

impl Java {
    /// Whoever looks at this thread sees it under `name` afterwards, and so that has to be what it is called.
    pub fn new(machine: Machine, name: &CStr) -> Result<Self, Refused> {
        let vm = machine.vm;
        let (mut there, mut jni) = (null_mut(), null_mut());
        // SAFETY: whoever has made `machine` says so, and there is room for the answer. (It is an error if this thread may not
        // ask yet.)
        let ours = unsafe { GetEnv.get(vm)(vm, &mut there, JNI_VERSION_1_6) } != 0;
        if ours {
            // (It stays what it is called. Else Java would give it a name of its own, and Android's report of a crash that one.)
            let mut called = JavaVMAttachArgs { version: JNI_VERSION_1_6, name: name.as_ptr(), group: null_mut() };
            // SAFETY: as above, and what is handed over is there until this is done.
            let answer = unsafe { AttachCurrentThread.get(vm)(vm, &mut jni, (&raw mut called).cast()) };
            if answer != 0 {
                return Err(Refused::Unheard(answer));
            }
        } else {
            jni = there.cast();
        }
        // SAFETY: Java has just given it to this thread. (If there is no memory for this, something is thrown as well.)
        unsafe {
            if PushLocalFrame.get(jni)(jni, ROOM) != 0 {
                ExceptionClear.get(jni)(jni);
                if ours {
                    DetachCurrentThread.get(vm)(vm);
                }
                return Err(Refused::Full);
            }
        }
        Ok(Self { machine, jni, ours })
    }

    /// Everything that `work` gets from Java is given back afterwards, so that none of it may be in its result.
    pub fn apart<T>(&self, work: impl FnOnce() -> T) -> Result<T, Refused> {
        let jni = self.jni;
        // SAFETY: it belongs to this thread, for as long as `self` is there.
        if unsafe { PushLocalFrame.get(jni)(jni, ROOM) } != 0 {
            return Err(self.thrown());
        }
        let result = work();
        // SAFETY: as above, and nobody has any of that any more.
        unsafe { PopLocalFrame.get(jni)(jni, null_mut()) };
        Ok(result)
    }

    /// Calls a method of `on`, or whatever else `member` is, with these arguments.
    ///
    /// # Safety
    /// Android has the member as it is written there, and `on` and the arguments are what its class and signature say: things that
    /// this thread may use, since it has got them from Java or somebody keeps them for every thread, and that are still there, or null
    /// where null may be.
    pub unsafe fn ask(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Result<Answer, Refused> {
        if self.machine.level < member.from {
            return Err(Refused::TooOld);
        }
        if member.kind == Kind::Method && on.is_null() {
            return Err(Refused::OfNothing);
        }
        // SAFETY: per the contract above, and this Android has it.
        unsafe { self.attempt(member, on, arguments) }.ok_or_else(|| self.thrown())
    }

    /// The same. If something is thrown it is not looked at: `None`.
    ///
    /// # Safety
    /// As above, and this Android is no older than what it is asked for.
    unsafe fn attempt(&self, member: &Member, on: jobject, arguments: &[jvalue]) -> Option<Answer> {
        let (jni, arguments) = (self.jni, arguments.as_ptr());
        let (name, signature) = (member.name.as_ptr(), member.signature.as_ptr());
        // SAFETY: `jni` belongs to this thread, the names end, and all else is per the contract above. After each call it is asked
        // whether something was thrown, and nothing else is called then.
        unsafe {
            let class = FindClass.get(jni)(jni, member.class.as_ptr());
            self.is_well()?;
            if member.kind == Kind::Class {
                return Some(Answer::Thing(class));
            }
            if member.kind == Kind::Field {
                let field = GetStaticFieldID.get(jni)(jni, class, name, signature);
                self.is_well()?;
                let value = GetStaticObjectField.get(jni)(jni, class, field);
                return self.is_well().map(|()| Answer::Thing(value));
            }
            let find = if member.kind == Kind::Static { GetStaticMethodID.get(jni) } else { GetMethodID.get(jni) };
            let method = find(jni, class, name, signature);
            self.is_well()?;
            let gives = member.signature.to_bytes().rsplit(|byte| *byte == b')').next().and_then(|gives| gives.first());
            let answer = match (member.kind, gives) {
                (Kind::New, _) => Answer::Thing(NewObjectA.get(jni)(jni, class, method, arguments)),
                (Kind::Static, _) => Answer::Thing(CallStaticObjectMethodA.get(jni)(jni, class, method, arguments)),
                (_, Some(b'V')) => {
                    CallVoidMethodA.get(jni)(jni, on, method, arguments);
                    Answer::Nothing
                }
                (_, Some(b'I')) => Answer::Number(CallIntMethodA.get(jni)(jni, on, method, arguments)),
                (_, Some(b'J')) => Answer::Long(CallLongMethodA.get(jni)(jni, on, method, arguments)),
                _ => Answer::Thing(CallObjectMethodA.get(jni)(jni, on, method, arguments)),
            };
            self.is_well().map(|()| answer)
        }
    }

    /// `None` if something was thrown that nobody has looked at yet.
    fn is_well(&self) -> Option<()> {
        // SAFETY: it belongs to this thread. This may be asked at any time.
        (unsafe { ExceptionCheck.get(self.jni)(self.jni) } == 0).then_some(())
    }

    /// What was thrown. Java has it no more, and may be asked for something again.
    fn thrown(&self) -> Refused {
        let jni = self.jni;
        // SAFETY: it belongs to this thread, and these two may be called then.
        unsafe {
            let thrown = ExceptionOccurred.get(jni)(jni);
            ExceptionClear.get(jni)(jni);
            Refused::Thrown(thrown)
        }
    }

    /// What a text of Java's has in it, in Java's own kind of UTF-8, or as much of that as is in its first `most` units of 16 bits.
    ///
    /// # Safety
    /// `text` is a text that this thread has got from Java, and that is still there.
    pub unsafe fn words(&self, text: jstring, most: i32) -> Vec<u8> {
        let jni = self.jni;
        // SAFETY: `jni` belongs to this thread, and the rest is per the contract above.
        let long = unsafe { GetStringLength.get(jni)(jni, text) }.clamp(0, most.max(0));
        let mut bytes = vec![0u8; 3 * long as usize + 1];
        // SAFETY: as above. So many units are there, each of them is three bytes at most, and a 0 comes after them.
        unsafe { GetStringUTFRegion.get(jni)(jni, text, 0, long, bytes.as_mut_ptr().cast()) };
        let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
        bytes.truncate(end);
        bytes
    }

    /// A text for Java. It has to be ASCII: of what is not, Java has a kind of its own.
    pub fn say(&self, words: &CStr) -> Result<jstring, Refused> {
        assert!(words.to_bytes().is_ascii(), "a text for Java");
        let jni = self.jni;
        // SAFETY: it belongs to this thread, and the text ends.
        let text = unsafe { NewStringUTF.get(jni)(jni, words.as_ptr()) };
        self.is_well().map(|()| text).ok_or_else(|| self.thrown())
    }
}

impl Drop for Java {
    fn drop(&mut self) {
        // SAFETY: they belong to this thread, and nobody has anything any more that has come from there.
        unsafe {
            PopLocalFrame.get(self.jni)(self.jni, null_mut());
            if self.ours {
                DetachCurrentThread.get(self.machine.vm)(self.machine.vm);
            }
        }
    }
}

/// What is declared here, a line each, for the comparison with the NDK's headers: as `ndk::table` of `atlas_window`, but that a
/// type is written as the compiler writes it, with a space more or less.
#[cfg(feature = "abi-table")]
pub fn table() -> Vec<String> {
    let mut out = Vec::new();
    entries(&mut out);
    out.push(format!("const JNI_VERSION_1_6 {JNI_VERSION_1_6}"));
    macro_rules! layout {
        ($name:ident { $($field:ident: $t:ty),* }) => {
            let name = stringify!($name);
            out.push(format!("size {name} {}", size_of::<$name>()));
            out.push(format!("align {name} {}", align_of::<$name>()));
            $(
                // (A field that has another type here than there does not compile.)
                let _ = |it: &$name| -> $t { it.$field };
                out.push(format!("off {name}.{} {}", stringify!($field), core::mem::offset_of!($name, $field)));
                out.push(format!("field {name}.{} {}", stringify!($field), stringify!($t)));
            )*
        };
    }
    layout!(JavaVMAttachArgs { version: i32, name: *const c_char, group: jobject });
    layout!(JavaVMOption { optionString: *const c_char, extraInfo: *mut c_void });
    layout!(JavaVMInitArgs { version: i32, nOptions: i32, options: *mut JavaVMOption, ignoreUnrecognized: u8 });
    out.push(format!("size jvalue {}", size_of::<jvalue>()));
    for (field, kind) in [("z", "u8"), ("i", "i32"), ("j", "i64"), ("l", "jobject")] {
        out.push(format!("off jvalue.{field} 0"));
        out.push(format!("field jvalue.{field} {kind}"));
    }
    out
}
