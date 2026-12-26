//! Hands out what was collected, when somebody asks for it: one file of text in the folder of downloads, where the people whose
//! phone it is find it, and from where it can be given to somebody. No permission is needed for that from Android 10 on
//! (https://developer.android.com/training/data-storage/shared/media).

use super::super::*;
use super::ended::ends;
use super::java::Java;
use super::kept::{self, STARTS, at, calendar, file_of};
use super::marked::{MARKS, MATTERS, is_mark, matters, newest};
use super::system_log;
use crate::debug::{COMMIT, Export};
use crate::ndk::java::*;
use alloc::{format, vec};
use atlas_gate::plain;
use atlas_sys::java::{Member, jvalue, number, thing};
use atlas_sys::{File, Path, remove_file, unix_time, write_to};

/// The file has so many bytes at most. It is to fit into a mail.
const MOST: usize = 1 << 20;
/// So many of them are for what is said here, between the pieces that are put together.
const FOR_WORDS: usize = 8 << 10;
/// What the program says of itself may be so long.
const ABOUT: usize = 16 << 10;

/// What is in it, and what not. Whoever hands it on is to know that.
const WHAT: &str = "\
This is the log of Atlas, a map engine, from its package for debugging. It was written because somebody has asked for it
with a finger. The program sends it nowhere, and neither does it send anything else. Look at it before you hand it on.
In it are:
- the maker, the name and the chip of this phone, its version of Android, and what its GPU can do;
- when the program was used, in which time zone, and which places of the map it has shown. It knows no more of where the
  phone is;
- what the program and the driver of the GPU have said, and why the program has ended before, as Android tells that.
The program puts no names of people in it, no accounts, and no files, and Android gives it no lines of other programs.
What somebody has marked stands first. Where something was too long there is a line that says how much is left out.
";

/// What the middle of a long start is, so that nobody looks for a mark there.
const OF_A_START: &str = ": where the camera was, how quick the pictures were, and what else was said. What was marked and what went wrong is \
    at the beginning of all this";

/// One text, piece by piece.
struct Paper(Vec<u8>);

impl fmt::Write for Paper {
    fn write_str(&mut self, words: &str) -> fmt::Result {
        self.0.extend_from_slice(words.as_bytes());
        Ok(())
    }
}

impl Paper {
    /// Something of our own, or that has been through the gate.
    fn say(&mut self, words: fmt::Arguments<'_>) {
        let _ = fmt::Write::write_fmt(self, words);
    }

    /// A file: all of it, or so many bytes of its beginning and of its end, in whole lines, and as long as there is room. If
    /// something is left out the line that says so says this of it, too.
    fn add(&mut self, file: &Path, first: usize, last: usize, of_it: &str) {
        let room = (MOST - FOR_WORDS).saturating_sub(self.0.len());
        let last = last.min(room);
        match pieces(file, first.min(room - last), last) {
            Ok((begin, left_out, end)) => {
                self.0.extend(plain(&begin).as_bytes());
                if left_out > 0 {
                    self.say(format_args!("-- {left_out} bytes are left out here{of_it}.\n"));
                }
                self.0.extend(plain(&end).as_bytes());
            }
            Err(why) => self.say(format_args!("({why})\n")),
        }
    }
}

/// The beginning of a file, how many bytes come after it that are left out, and the end.
pub(super) fn pieces(file: &Path, first: usize, last: usize) -> Result<(Vec<u8>, u64, Vec<u8>), atlas_sys::Error> {
    let file = File::open(file)?;
    let long = file.size()?;
    let read = |from: u64, most: usize| {
        let mut bytes = vec![0; most];
        let there = file.read_at(from, &mut bytes)?;
        bytes.truncate(there);
        Ok(bytes)
    };
    if long <= (first + last) as u64 {
        return Ok((read(0, long as usize)?, 0, Vec::new()));
    }
    let mut begin = read(0, first)?;
    begin.truncate(begin.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1));
    let mut end = read(long - last as u64, last)?;
    let cut = end.iter().position(|byte| *byte == b'\n').map_or(end.len(), |at| at + 1);
    end.drain(..cut);
    let left_out = long - (begin.len() + end.len()) as u64;
    Ok((begin, left_out, end))
}

/// Everything that there is. What was last comes first.
///
/// # Safety
/// As [`export`].
unsafe fn text(activity: *mut ANativeActivity, level: i32, now: i64, about: &str) -> Vec<u8> {
    let mut paper = Paper(Vec::with_capacity(MOST));
    let version = env!("CARGO_PKG_VERSION");
    paper.say(format_args!("{WHAT}\nWritten on {}, by version {version} of the program, commit {COMMIT}.\n", at(now)));
    paper.say(format_args!("\n== What the program says of itself\n{}\n", plain(&about.as_bytes()[..about.len().min(ABOUT)])));

    // (Without a file there are only the last lines, which are below.)
    if let Some(kept) = kept::kept() {
        let or = |text: String, none: &str| if text.is_empty() { none.into() } else { text };
        let marks = or(newest(&kept.folder, is_mark, MARKS), "(Nobody has marked or switched anything.)\n");
        paper.say(format_args!("\n== What was marked\n{marks}"));
        let wrong = or(newest(&kept.folder, matters, MATTERS), "(There is nothing.)\n");
        paper.say(format_args!("\n== What went wrong, and which programs the GPU was to make\n{wrong}"));
    }

    paper.say(format_args!("\n== How it has ended before\n"));
    if level < EXIT_REASONS.from {
        paper.say(format_args!("(Android remembers that from version 11 on.)\n"));
    } else {
        // SAFETY: per the contract above.
        let ended = unsafe { Java::new((*activity).vm, level).and_then(|java| ends(&java, (*activity).clazz, STARTS as i32)) };
        match ended {
            Ok(ends) if ends.is_empty() => paper.say(format_args!("(Android remembers nothing.)\n")),
            Ok(ends) => ends.iter().for_each(|end| paper.say(format_args!("{end}\n"))),
            Err(why) => paper.say(format_args!("(Android does not say: {why})\n")),
        }
    }

    let Some(kept) = kept::kept() else {
        paper.say(format_args!("\n== What it has said last (nothing is kept in files, and the log says why)\n"));
        crate::debug::lines(0, &mut |_, line| paper.say(format_args!("{}\n", plain(line.as_bytes()))));
        return paper.0;
    };
    paper.say(format_args!("\n== This start\n"));
    paper.add(&file_of(&kept.folder, 0), 48 << 10, 336 << 10, OF_A_START);

    paper.say(format_args!("\n== What the system's log has of it now\n"));
    let now = kept.folder.join("system.0");
    if let Err(why) = system_log::ask(&now) {
        paper.say(format_args!("({why})\n"));
    }
    if now.is_file() {
        paper.add(&now, 0, 192 << 10, "");
        let _ = remove_file(&now);
    }

    let then = kept.folder.join(system_log::AFTERWARDS);
    if then.is_file() {
        paper.say(format_args!("\n== What the system's log had at the first start after the last time that something went wrong\n"));
        paper.add(&then, 0, 192 << 10, "");
    }
    for start in 1..STARTS {
        let file = file_of(&kept.folder, start);
        if file.is_file() {
            paper.say(format_args!("\n== {start} before this one\n"));
            paper.add(&file, 16 << 10, 80 << 10, OF_A_START);
        }
    }
    paper.0
}

/// Writes all of it into a file in Download/Atlas, and with `Share` asks whom to give it to. Its name, or why not.
///
/// # Safety
/// `activity` is there for as long as this, and `level` is the API level of this Android.
pub(in super::super) unsafe fn export(activity: *mut ANativeActivity, level: i32, how: Export, about: &str) -> Result<String, String> {
    let now = unix_time() as i64;
    // (Whoever taps as soon as there is something to tap would get half of what was asked for when the program began.)
    system_log::wait();
    // SAFETY: per the contract above.
    let (text, vm, context) = unsafe { (text(activity, level, now, about), (*activity).vm, (*activity).clazz) };
    let time = calendar(now);
    let (day, month, year) = (time.tm_mday, time.tm_mon + 1, time.tm_year + 1900);
    let mut name = format!("atlas-log-{year}{month:02}{day:02}-{:02}{:02}{:02}.txt\0", time.tm_hour, time.tm_min, time.tm_sec);
    // SAFETY: as above.
    let java = unsafe { Java::new(vm, level) }?;
    let file = save(&java, context, CStr::from_bytes_until_nul(name.as_bytes()).unwrap_or_default(), &text);
    let file = file.map_err(|why| format!("the log cannot be saved: {why}"))?;
    name.pop();
    if how == Export::Share {
        share(&java, context, file)
            .map_err(|why| format!("{name} is in Download/Atlas, but nobody can be asked whom to give it to: {why}"))?;
    }
    Ok(name)
}

/// Puts a file with this text into the folder Download/Atlas. Returns where it is, as Java says that.
fn save(java: &Java, context: jobject, name: &CStr, text: &[u8]) -> Result<jobject, String> {
    let set = |values: jobject, name: &CStr, value: jvalue, how: &Member| java.call(how, values, &[java.say(name)?, value]);
    // Nobody else sees the file as long as it is pending.
    let pending =
        |values: jobject, yes: i32| set(values, IS_PENDING, thing(java.object(&INTEGER, null_mut(), &[number(yes)])?), &PUT_NUMBER);
    let nothing = thing(null_mut());
    let resolver = java.object(&RESOLVER, context, &[])?;
    let values = java.object(&NEW_VALUES, null_mut(), &[])?;
    set(values, DISPLAY_NAME, java.say(name)?, &PUT_TEXT)?;
    set(values, MIME_TYPE, java.say(c"text/plain")?, &PUT_TEXT)?;
    set(values, RELATIVE_PATH, java.say(c"Download/Atlas")?, &PUT_TEXT)?;
    pending(values, 1)?;
    let file = java.object(&INSERT, resolver, &[thing(java.object(&DOWNLOADS, null_mut(), &[])?), thing(values)])?;
    let write = || {
        let open = java.object(&OPEN, resolver, &[thing(file), java.say(c"w")?])?;
        // (`detachFd` would take one call less, but then whoever keeps the files would not hear when this is done.)
        let written = java.number(&NUMBER, open, &[]).and_then(|number| {
            // SAFETY: Java has just said that this is its number. It stays open until it is told to close it.
            unsafe { write_to(number, text) }.map_err(|why| format!("{why}"))
        });
        // (It is closed either way. If both go wrong, what has gone wrong first is what matters.)
        let closed = java.call(&CLOSE, open, &[]);
        written.and(closed)?;
        let done = java.object(&NEW_VALUES, null_mut(), &[])?;
        pending(done, 0)?;
        match java.number(&UPDATE, resolver, &[thing(file), thing(done), nothing, nothing])? {
            1 => Ok(()),
            _ => Err("Android does not show it to anybody".into()),
        }
    };
    if let Err(why) = write() {
        // Half a file is of no use to anybody.
        let _ = java.call(&DELETE, resolver, &[thing(file), nothing, nothing]);
        return Err(why);
    }
    Ok(file)
}

/// Asks the people whom to give a file to. Whoever they choose may read it, and nothing else.
fn share(java: &Java, context: jobject, file: jobject) -> Result<(), String> {
    let send = java.object(&NEW_INTENT, null_mut(), &[java.say(ACTION_SEND)?])?;
    java.call(&SET_TYPE, send, &[java.say(c"text/plain")?])?;
    java.call(&PUT_EXTRA, send, &[java.say(EXTRA_STREAM)?, thing(file)])?;
    java.call(&ADD_FLAGS, send, &[number(FLAG_GRANT_READ_URI_PERMISSION)])?;
    let choose = java.object(&CHOOSER, null_mut(), &[thing(send), java.say(c"The log of Atlas")?])?;
    // This is not the thread of the activity, which is the only one on which that may begin another one. The application may do so
    // from any, and then it has to be said that what begins stands for itself.
    java.call(&ADD_FLAGS, choose, &[number(FLAG_ACTIVITY_NEW_TASK)])?;
    let application = java.object(&APPLICATION, context, &[])?;
    java.call(&START_ACTIVITY, application, &[thing(choose)])
}
