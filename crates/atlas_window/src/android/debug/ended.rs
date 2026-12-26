//! Why the program has ended before: what Android remembers of it, from version 11 on.

use super::super::*;
use super::java::Java;
use super::kept::at;
use crate::ndk::debug::SIGKILL;
use crate::ndk::java::*;
use atlas_sys::java::{number, thing};

/// Android's reasons, in words. Its own for them are in its documentation
/// (https://developer.android.com/reference/android/app/ApplicationExitInfo).
const REASONS: [(i32, &str); 17] = [
    (REASON_UNKNOWN, "Android does not know why"),
    (REASON_EXIT_SELF, "it has ended itself"),
    (REASON_SIGNALED, "a signal has ended it"),
    (REASON_LOW_MEMORY, "Android needed the memory"),
    (REASON_CRASH, "it has crashed in Java"),
    (REASON_CRASH_NATIVE, "it has crashed"),
    (REASON_ANR, "it did not answer any more"),
    (REASON_INITIALIZATION_FAILURE, "it could not begin"),
    (REASON_PERMISSION_CHANGE, "a permission was changed"),
    (REASON_EXCESSIVE_RESOURCE_USAGE, "it took too much of something"),
    (REASON_USER_REQUESTED, "somebody has ended it, or it was installed anew"),
    (REASON_USER_STOPPED, "whoever used the phone has gone"),
    (REASON_DEPENDENCY_DIED, "something that it needs has ended"),
    (REASON_OTHER, "Android has ended it for another reason"),
    (REASON_FREEZER, "it was asked for something while it was frozen"),
    (REASON_PACKAGE_STATE_CHANGE, "its package was changed"),
    (REASON_PACKAGE_UPDATED, "its package was replaced by another one"),
];

/// How the program has ended once.
pub(super) struct End {
    reason: i32,
    /// With what it has ended itself, or which signal it was.
    status: i32,
    pid: i32,
    /// Milliseconds since the beginning of 1970.
    moment: i64,
    /// What Android has to say to that, for people.
    description: Option<String>,
}

impl End {
    /// Something has gone wrong, so that it is worth asking what the system's log has of it.
    pub fn is_bad(&self) -> bool {
        match self.reason {
            // (Signal 9 is no mistake of the program: some phones cannot say in another way that they needed the memory.)
            REASON_SIGNALED => self.status != SIGKILL,
            REASON_CRASH | REASON_CRASH_NATIVE | REASON_ANR | REASON_INITIALIZATION_FAILURE => true,
            _ => false,
        }
    }
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = REASONS.iter().find(|(number, _)| *number == self.reason).map_or("for a reason that is new", |(_, words)| words);
        write!(f, "process {} ended on {}: {why} (reason {}, status {})", self.pid, at(self.moment / 1000), self.reason, self.status)?;
        match self.description.as_deref() {
            None | Some("") => Ok(()),
            Some(words) => write!(f, ": {}", words.replace('\n', " ")),
        }
    }
}

/// The last times that the program has ended, the very last one first, and not more than `most`.
///
/// # Safety
/// `context` is an activity's `clazz`, which is there for as long as this.
pub(super) unsafe fn ends(java: &Java, context: jobject, most: i32) -> Result<Vec<End>, String> {
    let manager = java.object(&SERVICE, context, &[java.say(ACTIVITY_SERVICE)?])?;
    // (Of this package, and of all its processes.)
    let list = java.object(&EXIT_REASONS, manager, &[thing(null_mut()), number(0), number(most)])?;
    let one = |n| {
        java.apart(|| {
            let it = java.object(&GET, list, &[number(n)])?;
            Ok(End {
                reason: java.number(&REASON, it, &[])?,
                status: java.number(&STATUS, it, &[])?,
                pid: java.number(&PROCESS, it, &[])?,
                moment: java.long(&MOMENT, it, &[])?,
                description: java.words(java.object_or_null(&DESCRIPTION, it, &[])?),
            })
        })
    };
    (0..java.number(&SIZE, list, &[])?.clamp(0, most)).map(one).collect()
}

/// Has the log say why the start before this one has ended, if this Android remembers that. Whether something went wrong then.
///
/// # Safety
/// `activity` is there, as the system has made it, and `level` is the API level of this Android.
pub(super) unsafe fn look_back(activity: *mut ANativeActivity, level: i32) -> bool {
    if level < EXIT_REASONS.from {
        return false;
    }
    // SAFETY: per the contract above.
    let last = unsafe { Java::new((*activity).vm, level).and_then(|java| ends(&java, (*activity).clazz, 1)) };
    match last {
        Ok(last) => {
            last.iter().for_each(|end| note(format_args!("the last time, {end}")));
            last.iter().any(End::is_bad)
        }
        Err(why) => {
            note(format_args!("Android does not say why the program has ended the last time: {why}"));
            false
        }
    }
}
