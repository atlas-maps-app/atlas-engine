//! What only the debug package has (docs/parts/debug.md): the last lines of the log in memory, for a panel to show,
//! and a way to hand on all of it without a cable (`Window::export`).

use alloc::boxed::Box;
use alloc::string::String;
use atlas_sys::Shared;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};
use core::time::Duration;

/// The commit that this was built from, as `xtask` says it.
pub const COMMIT: &str = match option_env!("ATLAS_COMMIT") {
    Some(commit) => commit,
    None => "built by hand",
};

/// Where the log goes when somebody asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Export {
    /// Into a file on the phone.
    Save,
    /// The same, and then the phone asks whom to give it to.
    Share,
}

/// A start goes well when its first picture has been there for so long. A driver may fail with the second one as well, or when more
/// comes into the picture a moment later, and nobody opens a panel as quickly as that.
pub const LONG_ENOUGH: Duration = Duration::from_secs(10);

/// How the last start has ended, in one line, if it had not gone well by then: it has crashed, or could not go on, or whoever has
/// waited for it has given up. This one is there to say so ([`Window::paint`](crate::Window::paint)), and the next one is one like
/// any other, whatever becomes of this. To be asked before anything else is done.
pub fn last_start_failed() -> Option<String> {
    #[cfg(any(target_os = "android", feature = "stand-in"))]
    return crate::android::last_start_failed();
    #[cfg(not(any(target_os = "android", feature = "stand-in")))]
    None
}

/// Whoever paints a picture by hand: gets its size, how many pixels of memory a row takes, and the pixels row by row, 0xAABBGGRR,
/// with anything in them.
pub type Painter<'a> = dyn FnMut((u32, u32), usize, &mut [u32]) + 'a;

/// So many lines are kept, and so many bytes of them. A line of the log has 999 at the most.
const LINES: usize = 200;
const BYTES: usize = 32 << 10;
const LONGEST: usize = 1000;

/// The last lines. All the memory for them is there from the first one on.
struct Last {
    text: [u8; BYTES],
    /// Where a line begins and how long it is, at its number modulo `LINES`. Places are counted as if the memory went
    /// on for ever; it begins anew every `BYTES`. No line is cut in two: one that has no room at the end begins anew.
    places: [(u64, usize); LINES],
    /// The number of the oldest line that is there, and that of the next one to come. The first of all has number 1.
    oldest: u64,
    next: u64,
}

impl Last {
    fn place(&self, number: u64) -> (u64, usize) {
        self.places[(number % LINES as u64) as usize]
    }

    #[cfg(any(target_os = "android", feature = "stand-in"))]
    fn push(&mut self, line: &[u8]) {
        let line = &line[..line.len().min(LONGEST)];
        let (at, long) = if self.next > 1 { self.place(self.next - 1) } else { (0, 0) };
        let end = at + long as u64;
        let room = BYTES - (end % BYTES as u64) as usize;
        let begin = if line.len() <= room { end } else { end + room as u64 };
        let after = begin + line.len() as u64;
        // What is written over is gone, and so is a line whose number is needed.
        while self.oldest < self.next && (self.place(self.oldest).0 + (BYTES as u64) < after || self.next - self.oldest == LINES as u64) {
            self.oldest += 1;
        }
        self.places[(self.next % LINES as u64) as usize] = (begin, line.len());
        self.text[(begin % BYTES as u64) as usize..][..line.len()].copy_from_slice(line);
        self.next += 1;
    }
}

/// They are there as long as the process, and belong to all activities that it has.
static LAST: AtomicPtr<Shared<Last>> = AtomicPtr::new(null_mut());

fn last() -> &'static Shared<Last> {
    let there = LAST.load(Ordering::Acquire);
    // SAFETY: null, or what this function has put there. That is never given back.
    if let Some(last) = unsafe { there.as_ref() } {
        return last;
    }
    let new = Last { text: [0; BYTES], places: [(0, 0); LINES], oldest: 1, next: 1 };
    let new = Box::into_raw(Box::new(Shared::new(new)));
    match LAST.compare_exchange(null_mut(), new, Ordering::AcqRel, Ordering::Acquire) {
        // SAFETY: made above, and never given back.
        Ok(_) => unsafe { &*new },
        Err(other) => {
            // SAFETY: made above, and nobody else knows it, for another thread was quicker. And `other` is what that
            // one has put there.
            unsafe {
                drop(Box::from_raw(new));
                &*other
            }
        }
    }
}

/// Has the program crash as a mistake in a driver would: it writes where nothing is. For whoever wants to see that the
/// log says so the next time. (A phone that is played for a test counts it and goes on. On a desk nothing happens.)
pub fn crash() {
    #[cfg(any(target_os = "android", feature = "stand-in"))]
    crate::android::crash();
}

/// Keeps a line that goes to the system's log. (On a desk the log is in the terminal, and nothing is kept.)
#[cfg(any(target_os = "android", feature = "stand-in"))]
pub(crate) fn collect(line: &[u8]) {
    last().lock().push(line);
}

/// The last lines of the log, for a panel to show: `sink` gets each with its number, oldest first, from the number
/// `from` on. Lines come from any thread. (`sink` may write to the log itself.)
pub fn lines(from: u64, sink: &mut dyn FnMut(u64, &str)) {
    let mut copy = [0; LONGEST];
    let (mut next, end) = (from.max(1), newest());
    while next <= end {
        let last = last().lock();
        // (It may have become older than the oldest one since.)
        let number = next.max(last.oldest);
        let (begin, long) = last.place(number);
        copy[..long].copy_from_slice(&last.text[(begin % BYTES as u64) as usize..][..long]);
        drop(last);
        sink(number, core::str::from_utf8(&copy[..long]).unwrap_or_default());
        next = number + 1;
    }
}

/// The number of the newest line, 0 if there is none yet. It changes when there is something new to show.
pub fn newest() -> u64 {
    last().lock().next - 1
}
