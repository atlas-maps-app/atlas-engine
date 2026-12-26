//! Whether a start goes well. A driver that crashes before there is anything to see does that each time, and nobody ever gets to a
//! panel. So every start leaves an empty file, and writes into it once it is clear that it goes well, or has ended although it has
//! not. If the next one finds it empty, the start was cut off before that.

use super::super::*;
use super::crash::CRASHED;
use super::kept::{Kept, file_of, kept};
use crate::debug::LONG_ENOUGH;
use alloc::format;
use atlas_gate::plain;
use atlas_sys::{File, Growing, Path, remove_file};

const FILE: &str = "starting";
const WELL: &[u8] = b"This start has gone well.\n";
/// The last words of a log are cut to so many bytes.
const LONGEST: usize = 300;

/// How the start of an activity goes. All of a process have this, one after the other.
#[derive(Default)]
pub(super) struct Start {
    /// Where the activity is. The one before it may still be on its way out, and has nothing to say here any more.
    of: usize,
    /// How the last one has ended, if it had not gone well by then. This one is there to say so.
    failed: Option<String>,
    /// The empty file, as long as this one goes on and nobody knows how.
    file: Option<Growing>,
    /// When its first picture was shown.
    shown: Option<Instant>,
    /// The program has said that something is wrong.
    pub was_wrong: bool,
    /// The program has looked around already, in this process.
    has_looked: bool,
}

fn long_enough() -> Duration {
    #[cfg(feature = "stand-in")]
    if let Some(time) = stand_in::long_enough() {
        return time;
    }
    LONG_ENOUGH
}

/// What the last start has left in its file if it has not gone well: its last words, or nothing if it was cut off. The file is gone
/// after this, whatever becomes of the present one: what it stands for is said once.
pub(super) fn has_failed(folder: &Path) -> Option<String> {
    let file = folder.join(FILE);
    let there = File::open(&file);
    let is_gone = remove_file(&file).is_ok();
    // (If it is still there nobody may go by it: it would be there for ever. And if the last start is still on its way out in this
    // process, nothing was wrong with it.)
    let counts = is_gone && kept().is_none_or(|kept| kept.start.lock().file.is_none());
    let mut words = [0; LONGEST];
    let long = there.ok()?.read_at(0, &mut words).unwrap_or(0);
    (counts && words[..long] != *WELL).then(|| plain(&words[..long]))
}

/// An activity begins, after a start that has failed with these last words, if it has. Whether the program is to look around now:
/// not in a start that is there to say so. What has failed may have been just that.
pub(super) fn begin(activity: *mut ANativeActivity, failed: Option<String>) -> bool {
    let Some(kept) = kept() else { return true };
    // (That one leaves no file: whatever becomes of it, the next one is like any other.)
    let is_usual = failed.is_none();
    let file = if is_usual { Growing::new(&kept.folder.join(FILE)).ok() } else { None };
    if let Some(how) = &failed {
        note(format_args!("the last start has not gone well. {how}"));
    }
    let mut start = kept.start.lock();
    *start = Start { of: activity as usize, failed, file, has_looked: start.has_looked, ..Start::default() };
    drop(start);
    is_usual && may_look_around()
}

/// Nobody has to say anything about the last start, or it cannot be done. Whether the program is to look around now, which it does
/// once in a process.
pub(super) fn may_look_around() -> bool {
    let Some(kept) = kept() else { return true };
    let mut start = kept.start.lock();
    start.failed = None;
    !core::mem::replace(&mut start.has_looked, true)
}

impl Start {
    /// (Asks for no memory: this comes between two pictures. But on a phone that is full nothing can be written.)
    fn goes_well(&mut self, kept: &Kept) {
        if self.file.take().is_some_and(|file| file.add(WELL).is_err()) {
            let _ = remove_file(&kept.folder.join(FILE));
        }
    }
}

/// How a start has ended, by the end of its log: whether it has crashed, and what it has said last.
pub(super) fn last_words(folder: &Path, start: usize) -> String {
    let mut end = [0; 8 << 10];
    let long = File::open(&file_of(folder, start)).and_then(|file| {
        let place = file.size()?.saturating_sub(end.len() as u64);
        file.read_at(place, &mut end)
    });
    let text = plain(&end[..long.unwrap_or(0)]);
    let mut lines: Vec<&str> = text.lines().filter_map(|line| line.split_once(' ')).map(|(_time, words)| words).collect();
    // (Android keeps a process, and the starts before this one are in the same log. That they have ended is not what this one says.)
    lines.retain(|line| !["the program has ended", "is gone"].contains(line));
    // (What comes after that is about the crash.)
    let crashed = core::str::from_utf8(CRASHED).unwrap_or_default();
    let end = lines.iter().rposition(|line| line.starts_with(crashed)).unwrap_or(lines.len());
    let crash = lines.get(end).and_then(|line| line.strip_prefix(crashed));
    lines.truncate(end);
    // (What is wrong may take more than one line. An `E` is in front of each.)
    let wrong = lines.iter().rev().take_while(|line| line.starts_with("E ")).count();
    let last = &lines[lines.len().saturating_sub(wrong.max(1))..];
    let last = last.iter().map(|line| line.strip_prefix("E ").unwrap_or(line)).collect::<Vec<_>>().join(" ");
    let mut words = match crash {
        Some(crash) => format!("It has crashed{crash}. Before that it has said: {last}"),
        None => format!("The last that it has said: {last}"),
    };
    while words.len() > LONGEST {
        words.pop();
    }
    words
}

/// Does something with the start of this activity, if there is no newer one.
fn of<T>(activity: *mut ANativeActivity, work: impl FnOnce(&Kept, &mut Start) -> T) -> Option<T> {
    let kept = kept()?;
    let mut start = kept.start.lock();
    (start.of == activity as usize).then(|| work(kept, &mut start))
}

/// How the last start has ended, if it had not gone well by then.
pub(crate) fn last_start_failed() -> Option<String> {
    here(|shared| of(shared.activity, |_, start| start.failed.clone()))??
}

/// A picture is there.
pub(in super::super) fn shown(activity: *mut ANativeActivity) {
    look_at_the_clock(activity, true);
}

/// How much of a time to sleep there is until this has to be asked again, or all of it.
pub(in super::super) fn sleeps(activity: *mut ANativeActivity, rest: Duration) -> Duration {
    look_at_the_clock(activity, false).map_or(rest, |more| more.min(rest))
}

/// How long it takes until it is clear that this start goes well, if there was a picture and it is not clear yet.
fn look_at_the_clock(activity: *mut ANativeActivity, is_shown: bool) -> Option<Duration> {
    let look = |kept: &Kept, start: &mut Start| {
        if start.file.is_none() || start.shown.is_none() && !is_shown {
            return None;
        }
        let shown = *start.shown.get_or_insert_with(Instant::now);
        let more = long_enough().checked_sub(shown.elapsed()).filter(|more| !more.is_zero());
        if more.is_none() {
            start.goes_well(kept);
        }
        more
    };
    of(activity, look).flatten()
}

/// Nobody sees the program any more. If there was something to see that is no failure: they have left it.
pub(in super::super) fn left(activity: *mut ANativeActivity) {
    of(activity, |kept, start| {
        if start.shown.is_some() {
            start.goes_well(kept);
        }
    });
}

/// The program has ended: in good order if it was told to, or if it had nothing more to do. If something was wrong the file says what
/// was last, also if Android says afterwards that nobody sees the program any more. (The log goes on, and nobody could tell later
/// where this start has ended in it.)
pub(in super::super) fn ended(activity: *mut ANativeActivity, was_told: bool) {
    of(activity, |kept, start| {
        if was_told || !start.was_wrong {
            start.goes_well(kept);
        }
        if let Some(file) = start.file.take() {
            let _ = file.add(last_words(&kept.folder, 0).as_bytes());
        }
    });
}
