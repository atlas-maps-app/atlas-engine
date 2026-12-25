//! Java, as far as the debug package asks it for something (docs/parts/debug.md): the functions with which a program without
//! any Java talks to it, each at its place in the table that Java hands out, and whatever is called by its name there.
//!
//! `cargo run -p xtask -- abi` compares the places and types with the NDK's `jni.h`, and each name, signature and constant with
//! the `android.jar` of the SDK, which also says since which Android it is there.

#[cfg(feature = "abi-table")]
use super::plain;
use super::{JNIEnv, JavaVM, jobject};
#[cfg(feature = "abi-table")]
use alloc::{format, string::String, vec::Vec};
use core::ffi::{CStr, c_char, c_void};
use core::marker::PhantomData;

pub type jclass = jobject;
pub type jstring = jobject;
pub type jthrowable = jobject;
opaque!(_jmethodID, _jfieldID);
pub type jmethodID = *mut _jmethodID;
pub type jfieldID = *mut _jfieldID;

/// One argument of a call, or what it gives back.
#[repr(C)]
#[derive(Clone, Copy)]
pub union jvalue {
    pub i: i32,
    pub j: i64,
    pub l: jobject,
}

structs! {
    /// What a thread says of itself that comes to Java and was not started by it. If it has no name to say it gets one from Java,
    /// and is called that from then on, wherever it is seen.
    struct JavaVMAttachArgs {
        version: i32,
        name: *const c_char,
        group: jobject,
    }
}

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
    pub unsafe fn get<T>(&self, of: *mut T) -> F {
        // SAFETY: per the contract above it points to a pointer to such a table, whose function there has this type, as the
        // compiler of the NDK has said.
        unsafe { (*of.cast::<*const F>()).add(self.number).read() }
    }

    /// Puts a function there.
    #[cfg(feature = "stand-in")]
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
                let signature = super::signature("", "", &[$(stringify!($t)),*], stringify!($($ret)?));
                out.push(format!("off {table}.{name} {}", 8 * $number));
                out.push(format!("field {table}.{name} Option<unsafe extern \"C\" {}>", signature.trim_start()));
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
}

consts! {
    /// Which of its versions we ask for. Every Android has it.
    JNI_VERSION_1_6: i32 = 0x0001_0006;
}

/// What something is that a class has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    New,
    Method,
    Static,
    /// With a value that belongs to the class.
    Field,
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

macro_rules! members {
    ($( $class:literal { $( $constant:ident = $kind:ident $name:literal $signature:literal from $from:literal; )* } )*) => {
        $($( pub const $constant: Member = Member { class: $class, kind: Kind::$kind, name: $name, signature: $signature, from: $from }; )*)*

        /// All that is asked for, a line each: from which Android on, in which class, what it is, its name, and what it takes and gives.
        #[cfg(feature = "abi-table")]
        pub const MEMBERS: &[Member] = &[$($($constant,)*)*];
    };
}

members! {
    c"android/app/ActivityManager" {
        EXIT_REASONS = Method c"getHistoricalProcessExitReasons" c"(Ljava/lang/String;II)Ljava/util/List;" from 30;
    }
    c"android/app/ApplicationExitInfo" {
        REASON = Method c"getReason" c"()I" from 30;
        STATUS = Method c"getStatus" c"()I" from 30;
        PROCESS = Method c"getPid" c"()I" from 30;
        MOMENT = Method c"getTimestamp" c"()J" from 30;
        DESCRIPTION = Method c"getDescription" c"()Ljava/lang/String;" from 30;
    }
    c"android/content/ContentResolver" {
        INSERT = Method c"insert" c"(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;" from 29;
        OPEN = Method c"openFileDescriptor" c"(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;" from 29;
        UPDATE = Method c"update" c"(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I" from 29;
        DELETE = Method c"delete" c"(Landroid/net/Uri;Ljava/lang/String;[Ljava/lang/String;)I" from 29;
    }
    c"android/content/ContentValues" {
        NEW_VALUES = New c"<init>" c"()V" from 29;
        PUT_TEXT = Method c"put" c"(Ljava/lang/String;Ljava/lang/String;)V" from 29;
        PUT_NUMBER = Method c"put" c"(Ljava/lang/String;Ljava/lang/Integer;)V" from 29;
    }
    c"android/content/Context" {
        APPLICATION = Method c"getApplicationContext" c"()Landroid/content/Context;" from 29;
        RESOLVER = Method c"getContentResolver" c"()Landroid/content/ContentResolver;" from 29;
        SERVICE = Method c"getSystemService" c"(Ljava/lang/String;)Ljava/lang/Object;" from 29;
        START_ACTIVITY = Method c"startActivity" c"(Landroid/content/Intent;)V" from 29;
    }
    c"android/content/Intent" {
        NEW_INTENT = New c"<init>" c"(Ljava/lang/String;)V" from 29;
        SET_TYPE = Method c"setType" c"(Ljava/lang/String;)Landroid/content/Intent;" from 29;
        PUT_EXTRA = Method c"putExtra" c"(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;" from 29;
        ADD_FLAGS = Method c"addFlags" c"(I)Landroid/content/Intent;" from 29;
        CHOOSER = Static c"createChooser" c"(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;" from 29;
    }
    c"android/os/ParcelFileDescriptor" {
        NUMBER = Method c"getFd" c"()I" from 29;
        CLOSE = Method c"close" c"()V" from 29;
    }
    c"android/provider/MediaStore$Downloads" {
        DOWNLOADS = Field c"EXTERNAL_CONTENT_URI" c"Landroid/net/Uri;" from 29;
    }
    c"java/lang/Integer" {
        INTEGER = Static c"valueOf" c"(I)Ljava/lang/Integer;" from 29;
    }
    c"java/lang/Throwable" {
        IN_WORDS = Method c"toString" c"()Ljava/lang/String;" from 29;
    }
    c"java/util/List" {
        SIZE = Method c"size" c"()I" from 29;
        GET = Method c"get" c"(I)Ljava/lang/Object;" from 29;
    }
}

/// What a constant is, as it is written in `android.jar`.
#[cfg(feature = "abi-table")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Constant {
    Number(i32),
    Text(&'static CStr),
}

macro_rules! constants {
    ($( $class:literal { $( $name:ident: $kind:ident $value:literal from $from:literal; )* } )*) => {
        $($( pub const $name: constants!(@type $kind) = $value; )*)*

        /// All constants: the class that has it, its name, what it is, and from which Android on it is used.
        #[cfg(feature = "abi-table")]
        pub const CONSTANTS: &[(&CStr, &str, Constant, i32)] = &[$($( ($class, stringify!($name), Constant::$kind($value), $from), )*)*];
    };
    (@type Number) => { i32 };
    (@type Text) => { &CStr };
}

constants! {
    c"android/app/ApplicationExitInfo" {
        REASON_UNKNOWN: Number 0 from 30;
        REASON_EXIT_SELF: Number 1 from 30;
        REASON_SIGNALED: Number 2 from 30;
        REASON_LOW_MEMORY: Number 3 from 30;
        REASON_CRASH: Number 4 from 30;
        REASON_CRASH_NATIVE: Number 5 from 30;
        REASON_ANR: Number 6 from 30;
        REASON_INITIALIZATION_FAILURE: Number 7 from 30;
        REASON_PERMISSION_CHANGE: Number 8 from 30;
        REASON_EXCESSIVE_RESOURCE_USAGE: Number 9 from 30;
        REASON_USER_REQUESTED: Number 10 from 30;
        REASON_USER_STOPPED: Number 11 from 30;
        REASON_DEPENDENCY_DIED: Number 12 from 30;
        REASON_OTHER: Number 13 from 30;
        REASON_FREEZER: Number 14 from 33;
        REASON_PACKAGE_STATE_CHANGE: Number 15 from 34;
        REASON_PACKAGE_UPDATED: Number 16 from 34;
    }
    c"android/content/Context" {
        ACTIVITY_SERVICE: Text c"activity" from 29;
    }
    c"android/content/Intent" {
        ACTION_SEND: Text c"android.intent.action.SEND" from 29;
        EXTRA_STREAM: Text c"android.intent.extra.STREAM" from 29;
        FLAG_GRANT_READ_URI_PERMISSION: Number 1 from 29;
        FLAG_ACTIVITY_NEW_TASK: Number 0x1000_0000 from 29;
    }
    c"android/provider/MediaStore$MediaColumns" {
        DISPLAY_NAME: Text c"_display_name" from 29;
        MIME_TYPE: Text c"mime_type" from 29;
        RELATIVE_PATH: Text c"relative_path" from 29;
        IS_PENDING: Text c"is_pending" from 29;
    }
}

/// As [`super::table`].
#[cfg(feature = "abi-table")]
pub(super) fn table(out: &mut Vec<String>) {
    entries(out);
    values(out);
    layouts(out);
    out.push(format!("size jvalue {}", size_of::<jvalue>()));
    for (field, kind) in [("i", "i32"), ("j", "i64"), ("l", "jobject")] {
        out.push(format!("off jvalue.{field} 0"));
        out.push(format!("field jvalue.{field} {kind}"));
    }
}

/// What is asked for by its name, a line each: from which Android on, what it is, the class that has it, its name, and what
/// it takes and gives, or what it is.
#[cfg(feature = "abi-table")]
pub fn names() -> Vec<String> {
    let text = |text: &CStr| String::from(text.to_str().expect("ASCII"));
    let member = |m: &Member| format!("{} {:?} {} {} {}", m.from, m.kind, text(m.class), text(m.name), text(m.signature));
    let constant = |(class, name, value, from): &(&CStr, &str, Constant, i32)| {
        let value = match value {
            Constant::Number(number) => format!("{number}"),
            Constant::Text(words) => format!("\"{}\"", text(words)),
        };
        format!("{from} Constant {} {name} {value}", text(class))
    };
    MEMBERS.iter().map(member).chain(CONSTANTS.iter().map(constant)).collect()
}
