//! What the debug package asks Java for by its name (docs/parts/debug.md). How anybody without any Java asks it for something is in
//! `atlas_sys::java`.
//!
//! `cargo run -p xtask -- abi` compares each name, signature and constant with the `android.jar` of the SDK, which also says
//! since which Android it is there.

#[cfg(feature = "abi-table")]
use alloc::{format, string::String, vec::Vec};
#[cfg(feature = "abi-table")]
use atlas_sys::java::Member;
use core::ffi::CStr;

atlas_sys::java::members! {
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

/// As [`super::table`]: how Java is asked at all, which `atlas_sys` has for whoever needs it.
#[cfg(feature = "abi-table")]
pub(super) fn table(out: &mut Vec<String>) {
    out.extend(atlas_sys::java::table().iter().map(|line| super::plain(line)));
}

/// What is asked for by its name, a line each: from which Android on, what it is, the class that has it, its name, and what
/// it takes and gives, or what it is. At the end stands what the connection asks for, in the package that may use the internet.
#[cfg(feature = "abi-table")]
pub fn names() -> Vec<String> {
    let text = |text: &CStr| String::from(text.to_str().expect("ASCII"));
    let constant = |(class, name, value, from): &(&CStr, &str, Constant, i32)| {
        let value = match value {
            Constant::Number(number) => format!("{number}"),
            Constant::Text(words) => format!("\"{}\"", text(words)),
        };
        format!("{from} Constant {} {name} {value}", text(class))
    };
    let connection = atlas_sys::java::names::MEMBERS;
    MEMBERS.iter().map(Member::line).chain(CONSTANTS.iter().map(constant)).chain(connection.iter().map(Member::line)).collect()
}
