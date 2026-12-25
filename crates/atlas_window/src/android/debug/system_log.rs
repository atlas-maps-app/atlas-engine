//! What the log of the system has of this program. Lines of others are not in there: a program without a permission gets its own
//! (https://source.android.com/docs/core/tests/debug/understanding-logging).

use super::super::*;
use super::kept::kept;
use crate::ndk::debug::*;
use alloc::format;
use atlas_sys::{Error, Path};
use core::ptr::null;

/// The program that is asked, and for what: the newest lines of the three parts that a program writes to, with the time, the
/// process, and the thread of each. Then it ends.
const READER: &CStr = c"/system/bin/logcat";
const ARGUMENTS: [&CStr; 7] = [c"logcat", c"-b", c"main,system,crash", c"-v", c"threadtime", c"-t", c"1500"];

/// How long that may take. Whoever has tapped is waiting.
const AT_MOST: Duration = Duration::from_secs(2);

/// What the file is called that is made after a crash. It stays until there is another crash.
pub(super) const AFTERWARDS: &str = "system.1";

/// Has the newest lines written into a file, in the place of what was there. If something goes wrong, that has what there was by
/// then.
pub(super) fn ask(into: &Path) -> Result<(), String> {
    let mut into = into.as_bytes().to_vec();
    into.push(0);
    let mut list = [null_mut::<c_char>(); ARGUMENTS.len() + 1];
    for (place, argument) in list.iter_mut().zip(ARGUMENTS) {
        *place = argument.as_ptr().cast_mut();
    }
    let (mut child, mut files) = (0, null_mut());
    // (There are other threads, in the middle of something. This is the one way to start a program that leaves them alone.)
    // SAFETY: the list of what is to be done with files is made, filled, used, and given back here. All texts end, and so does
    // the list of them. For what the reader is told of its surroundings there is none, and it gets those of this program.
    let refused = unsafe {
        posix_spawn_file_actions_init(&mut files);
        // Whatever it says goes into the file, also what is wrong. (So there is no pipe, and nobody has to read along.)
        posix_spawn_file_actions_addopen(&mut files, 1, into.as_ptr().cast(), O_WRONLY | O_CREAT | O_TRUNC, 0o600);
        posix_spawn_file_actions_adddup2(&mut files, 1, 2);
        let refused = posix_spawn(&mut child, READER.as_ptr(), &files, null(), list.as_ptr(), null());
        posix_spawn_file_actions_destroy(&mut files);
        refused
    };
    if refused != 0 {
        return Err(format!("it cannot be asked: {}", Error::System(refused)));
    }
    let begun = Instant::now();
    let mut status = 0;
    loop {
        // SAFETY: the process that was started here, and room for the answer.
        let ended = unsafe { waitpid(child, &mut status, WNOHANG) };
        if ended == child {
            break;
        }
        if ended != 0 {
            return Err("nobody knows how it has ended".into());
        }
        if begun.elapsed() > AT_MOST {
            // SAFETY: as above, and it is still there: what has ended keeps its number until somebody has asked for it.
            unsafe {
                kill(child, SIGKILL);
                waitpid(child, &mut status, 0);
            }
            return Err(format!("it was not done after {} seconds", AT_MOST.as_secs()));
        }
        // SAFETY: a length of time, and nobody asks what is left of it.
        unsafe { nanosleep(&Pause { tv_sec: 0, tv_nsec: 5_000_000 }, null_mut()) };
    }
    match status {
        0 => Ok(()),
        // (What the library's own code says between the two programs, if the second one cannot begin.)
        0x7f00 => Err("there is nobody to ask".into()),
        other => Err(format!("it has ended with {other:#x}")),
    }
}

/// What is asked after something has gone wrong: once in a process.
#[derive(Default)]
pub(super) struct Asked {
    has_begun: bool,
    /// Who asks, as long as nobody has waited for it.
    by: Option<Thread>,
}

/// If the program has crashed the last time, the system may still know something of that. A thread of its own asks, so that
/// nothing waits for it.
pub(in super::super) fn look_back() {
    let Some(kept) = kept() else { return };
    let mut asked = kept.asked.lock();
    if core::mem::replace(&mut asked.has_begun, true) {
        return;
    }
    let into = kept.folder.join(AFTERWARDS);
    let ask = move || match ask(&into) {
        Ok(()) => note(format_args!("what the system's log has of the crash is kept")),
        Err(why) => note(format_args!("what the system's log has of the crash is not known: {why}")),
    };
    match Thread::start(c"atlas log", 128 << 10, ask) {
        Ok(thread) => asked.by = Some(thread),
        Err(why) => note(format_args!("nobody asks the system for its log: {why}")),
    }
}

/// Waits until that is done, which it is after [`AT_MOST`].
pub(super) fn wait() {
    if let Some(thread) = kept().and_then(|kept| kept.asked.lock().by.take()) {
        thread.wait();
    }
}
