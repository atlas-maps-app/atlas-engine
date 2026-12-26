//! The log of each start is in a file of its own, in the folder that Android gives to the program alone. A line is in there as
//! soon as it is said, so that a crash takes none away.

use super::super::*;
use super::crash::{CRASHED, Crash};
use super::marked::{MARKS, is_mark};
use super::starts::{self, Start};
use super::system_log::Asked;
use crate::debug::COMMIT;
use crate::ndk::debug::{Calendar, getpid, localtime_r};
use atlas_sys::{File, Growing, Path, remove_file, rename_file, unix_time};
use core::sync::atomic::{AtomicPtr, Ordering};

/// So many starts are kept, the one that is on now among them, and so many bytes of all together.
pub(super) const STARTS: usize = 8;
const ALL: u64 = (4 << 20) + MARKS as u64;
/// Of these so many are for one start. The last of them are only for what is said of a crash, and those before it for what somebody
/// marks. What is said again and again ends earlier than all else: then the rest is for what happens.
pub(super) const ONE: usize = (1 << 20) + MARKS;
const FOR_A_CRASH: usize = 8 << 10;
const FOR_NEWS: usize = 256 << 10;

/// The file of this start. It is there as long as the process, whatever becomes of its activities.
pub(super) struct Kept {
    pub file: Growing,
    /// By how many seconds the clocks of this place are ahead of UTC.
    pub ahead: i64,
    state: atlas_sys::Shared<State>,
    pub crash: Crash,
    /// Where all of it is.
    pub folder: Path,
    pub asked: atlas_sys::Shared<Asked>,
    pub start: atlas_sys::Shared<Start>,
}

struct State {
    /// How many bytes the file has.
    long: usize,
    /// No more comes: of what is said again and again, of what happens, and of marks. The file says so.
    ended: [bool; 3],
}

const NEARLY_FULL: &[u8] = b"-- This file is nearly full. What is said again and again while something moves is left out from here on.";
const FULL: &[u8] = b"-- This file is full. Nothing more is in here but marks, unless the program crashes.";
const NO_MORE_MARKS: &[u8] = b"-- There is no room for another mark in this file.";

static KEPT: AtomicPtr<Kept> = AtomicPtr::new(null_mut());

pub(super) fn kept() -> Option<&'static Kept> {
    // SAFETY: null, or what `begin` has put there. That is not given back as long as the process runs.
    unsafe { KEPT.load(Ordering::Acquire).as_ref() }
}

/// The file of a start: 0 is the one that is on now, 1 the one before it.
pub(super) fn file_of(folder: &Path, start: usize) -> Path {
    folder.join(&alloc::format!("log.{start}"))
}

/// What the clocks of this place say at a moment, which is in seconds since the beginning of 1970.
pub(super) fn calendar(moment: i64) -> Calendar {
    let mut out = Calendar {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 1,
        tm_mon: 0,
        tm_year: 70,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: core::ptr::null(),
    };
    // SAFETY: a moment, and room for what it is called. (If that cannot be said the room stays as it is.)
    unsafe { localtime_r(&moment, &mut out) };
    out
}

/// The same in one line.
pub(super) fn at(moment: i64) -> String {
    let time = calendar(moment);
    let (day, month, year) = (time.tm_mday, time.tm_mon + 1, time.tm_year + 1900);
    alloc::format!("{year}-{month:02}-{day:02} {:02}:{:02}:{:02}", time.tm_hour, time.tm_min, time.tm_sec)
}

/// Begins to keep the log: all that is said from now on. The first activity of a process begins it, and the others go on with it.
/// Whether the program is to [look around](super::look_around) now.
///
/// # Safety
/// `activity` is there, as the system has made it.
pub(crate) unsafe fn begin(activity: *mut ANativeActivity) -> bool {
    // SAFETY: per the contract above.
    let folder = unsafe { super::super::folder_of(activity) };
    // (First of all: whatever goes wrong from here on, it does not go wrong the next time because of this.)
    let failed = starts::has_failed(&folder);
    // (Android keeps a process for a while after its activity has ended. Then the last start is in the same file.)
    let is_first = kept().is_none();
    if is_first {
        begin_a_file(&folder);
    }
    // (What was cut off has left no words. Then the end of its log has to do.)
    let words = |left: String| if left.is_empty() { starts::last_words(&folder, usize::from(is_first)) } else { left };
    starts::begin(activity, failed.map(words))
}

/// A process begins, and with it a file.
fn begin_a_file(folder: &Path) {
    let now = calendar(unix_time() as i64);
    let (year, month, day) = (now.tm_year + 1900, now.tm_mon + 1, now.tm_mday);
    let (sign, ahead) = (if now.tm_gmtoff < 0 { '-' } else { '+' }, now.tm_gmtoff.unsigned_abs() / 60);
    // SAFETY: it only says a number.
    let number = unsafe { getpid() };
    let first = alloc::format!(
        "Atlas {}, commit {COMMIT}, starts on {year}-{month:02}-{day:02}, UTC{sign}{:02}:{:02}, as process {number}",
        env!("CARGO_PKG_VERSION"),
        ahead / 60,
        ahead % 60
    );
    let made = make_a_file(folder, now.tm_gmtoff as i64, &first);
    if let Err(why) = &made {
        note(format_args!("the log cannot be kept: {why}"));
    }
    // (The file has this line already, if there is one, and nobody keeps anything yet.)
    note(format_args!("{first}"));
    if let Ok(kept) = made {
        KEPT.store(Box::into_raw(kept), Ordering::Release);
        Crash::watch();
    }
}

/// The file, with its first line in it. Only then do the old ones make room for it: on a phone that is full one more start would push
/// out an old one each time, and leave nothing in its place.
fn make_a_file(folder: &Path, ahead: i64, first: &str) -> Result<Box<Kept>, atlas_sys::Error> {
    // (It gets its number later.)
    let new = folder.join("log");
    let mut made = begun(folder, &new, ahead, first);
    if matches!(made, Err(atlas_sys::Error::NO_ROOM)) {
        // The oldest one would go now in any case. If that is not room enough no other one goes, neither now nor at the next start:
        // each of them is worth more than a file with nothing in it.
        let _ = remove_file(&file_of(folder, STARTS - 1));
        made = begun(folder, &new, ahead, first);
    }
    let kept = made?;
    make_room(folder);
    rename_file(&new, &file_of(folder, 0)).map(|()| kept)
}

/// That file as `new`, with its first line in it, or nothing of that name.
fn begun(folder: &Path, new: &Path, ahead: i64, first: &str) -> Result<Box<Kept>, atlas_sys::Error> {
    // (It is there if a start was cut off just here.)
    let _ = remove_file(new);
    let file = Growing::new(new)?;
    let state = atlas_sys::Shared::new(State { long: 0, ended: [false; 3] });
    let (asked, start) = (atlas_sys::Shared::new(Asked::default()), atlas_sys::Shared::new(Start::default()));
    let kept = Box::new(Kept { file, ahead, state, crash: Crash::new(), folder: folder.clone(), asked, start });
    let line = kept.text(false, first.as_bytes());
    let added = kept.file.add(&line.bytes[..line.long]);
    #[cfg(feature = "stand-in")]
    let added = added.and_then(|()| stand_in::has_room());
    if let Err(why) = added {
        let _ = remove_file(new);
        return Err(why);
    }
    kept.state.lock().long = line.long;
    Ok(kept)
}

/// Each file is the one before the next from now on, and the oldest goes, and what is too much. (Most of them are not there at first.)
fn make_room(folder: &Path) {
    let _ = remove_file(&file_of(folder, STARTS - 1));
    for start in (1..STARTS).rev() {
        let _ = rename_file(&file_of(folder, start - 1), &file_of(folder, start));
    }
    let mut all = ONE as u64;
    for start in 1..STARTS {
        let file = file_of(folder, start);
        all += File::open(&file).and_then(|file| file.size()).unwrap_or(0);
        if all > ALL {
            let _ = remove_file(&file);
        }
    }
}

/// A line as it is in the file.
struct Text {
    bytes: [u8; 1100],
    long: usize,
}

impl Text {
    fn push(&mut self, bytes: &[u8]) {
        let room = &mut self.bytes[self.long..];
        let long = bytes.len().min(room.len());
        room[..long].copy_from_slice(&bytes[..long]);
        self.long += long;
    }
}

impl fmt::Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push(text.as_bytes());
        Ok(())
    }
}

impl Kept {
    /// Whether the start before this one has ended with a crash: the end of its file says so.
    pub fn has_crashed(&self) -> bool {
        let mut end = [0; FOR_A_CRASH];
        let there = File::open(&file_of(&self.folder, 1)).and_then(|file| {
            let place = file.size()?.saturating_sub(end.len() as u64);
            file.read_at(place, &mut end)
        });
        there.is_ok_and(|there| end[..there].windows(CRASHED.len()).any(|words| words == CRASHED))
    }

    /// With the time of day in front, which goes on to the next one without a word at midnight.
    fn text(&self, wrong: bool, line: &[u8]) -> Text {
        let now = (unix_time() * 1.0e3) as i64 + self.ahead * 1000;
        let [hour, minute, second] = [3_600_000, 60_000, 1000].map(|one| now / one);
        let mut text = Text { bytes: [0; 1100], long: 0 };
        let time = format_args!("{:02}:{:02}:{:02}.{:03} ", hour % 24, minute % 60, second % 60, now % 1000);
        let _ = fmt::Write::write_fmt(&mut text, time);
        text.push(if wrong { b"E " } else { b"" });
        text.push(line);
        text.push(b"\n");
        text
    }
}

/// Adds a line of the log to the file of this start: `wrong` if it says that something is, `in_passing` if it is said again and
/// again. Asks for no memory.
pub(crate) fn keep(line: &[u8], wrong: bool, in_passing: bool) {
    let Some(kept) = kept() else { return };
    if wrong {
        kept.start.lock().was_wrong = true;
    }
    let mut state = kept.state.lock();
    // What ends, what is kept free for others then, and what is said of that.
    let (kind, free, words) = if in_passing {
        (0, FOR_NEWS + MARKS, NEARLY_FULL)
    } else if is_mark(line) {
        (2, 0, NO_MORE_MARKS)
    } else {
        (1, MARKS, FULL)
    };
    if state.ended[kind] {
        return;
    }
    let mut text = kept.text(wrong, line);
    if state.long + text.long > ONE - FOR_A_CRASH - free {
        state.ended[kind] = true;
        text = kept.text(false, words);
    }
    state.long += text.long;
    let Err(why) = kept.file.add(&text.bytes[..text.long]) else { return };
    state.ended = [true; 3];
    drop(state);
    note(format_args!("the log is not kept any more: {why}"));
}

/// The process of the phone that is played ends, and all of its threads have.
#[cfg(feature = "stand-in")]
pub(crate) fn end() {
    super::system_log::wait();
    let kept = KEPT.swap(null_mut(), Ordering::AcqRel);
    if !kept.is_null() {
        // SAFETY: `begin` has made it from a box, and nobody is left who could have it.
        drop(unsafe { Box::from_raw(kept) });
    }
}

/// The process of another phone begins. After a test that has failed some threads of the last one may still be there: what they
/// have stays where it is, but nobody finds it any more.
#[cfg(feature = "stand-in")]
pub(crate) fn forget() {
    KEPT.store(null_mut(), Ordering::Release);
    super::heat::forget();
}
