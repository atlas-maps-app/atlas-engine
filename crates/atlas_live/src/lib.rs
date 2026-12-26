//! When the program asks somebody for something new, what it keeps of the answer, and the thread that
//! does it, so that no picture waits for a server (`docs/parts/ask.md`).
//!
//! Whoever starts this brings a [`Wire`]: tests bring servers that are functions, and [`Https`] is the connection that a Mac has, or a
//! phone, if it has the package that may use the internet. The program knows one place that starts it, and does so only if somebody has
//! said `--live`, or has turned it on by hand on such a phone.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod rounds;
mod wire;

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use atlas_gate::ask::{Ask, Source};
use atlas_sys::{Instant, Path, Shared, Thread, unix_time};
use core::ffi::CStr;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use core::time::Duration;
#[cfg(feature = "internet")]
pub use rounds::last_of;
pub use rounds::{Around, Rounds, Told};
pub use wire::{CONNECTS, Https};

/// Whatever carries a request to a server, and back what it answers.
pub trait Wire: Send + 'static {
    /// Sends the bytes of [`Ask::text`] to the server that `ask` names, by HTTPS at port 443, and puts what
    /// comes back into `room`, up to the end of the connection. Says how many bytes that are. If there are
    /// more than there is room for, `room` is full, and the rest is not waited for.
    ///
    /// Nobody may learn more than that somebody has this program, so each of these is part of it:
    ///
    /// - Every question has a connection of its own, which is closed after it.
    /// - None goes on from an earlier one: no ticket and no session of TLS is kept or shown, and nothing is
    ///   sent before the server has said who it is (no early data).
    /// - The server's certificate is checked, for this name. If it is not right nothing is sent.
    /// - Nothing is added to the text, not one line, and nothing is taken away.
    /// - No answer leads anywhere else: a redirect is an answer like others.
    /// - Nothing is kept, no cookie and no answer, and nothing that was kept is sent.
    /// - There is no proxy, unless the user has told the system of one.
    ///
    /// It ends after so many `seconds`, wherever it is then. (An answer that comes later is not looked at.)
    /// `wanted` has to be asked first of all, before anybody is looked for, then now and then, and always right before the text is
    /// sent: once it says no, it ends as well, and what was not sent yet is not sent any more.
    fn carry(&mut self, ask: Ask, room: &mut [u8], seconds: u32, wanted: &dyn Fn() -> bool) -> Result<usize, Nothing>;

    /// Whether anybody may be asked now. A phone's program may only while it is on show. This is looked at first of all, each time that the
    /// thread wakes: if it is not so, nothing is read, and nothing written. A question that has begun goes to its end.
    #[cfg(feature = "internet")]
    fn is_open(&self) -> bool {
        true
    }
}

/// Why nothing has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nothing {
    /// Nothing of it was sent: this machine has no connection, nobody tells it where the server is or answers there,
    /// or that one is not who it should be.
    Unsent(&'static str),
    /// It went out, or that cannot be said, and there is no answer.
    Unanswered(&'static str),
}

/// Seconds after which the thread looks at the clock again. The machine may have slept meanwhile, and
/// the clock by which it waits with it.
const LOOKS: u32 = 300;

/// What the thread is called.
const THREAD: &CStr = c"atlas-live";
/// Its stack. (Java wants as much of whoever asks it for something as its own threads have.)
const STACK: usize = if cfg!(feature = "internet") { 1 << 20 } else { 256 << 10 };

/// Somebody who is asked, for as long as this is there. Who drops it need not wait for anything: an
/// answer that is still on its way is thrown away, and the thread ends by itself.
pub struct Live(Arc<Between>);

/// What the thread and the others share.
struct Between {
    /// When this began.
    begin: Instant,
    told: Shared<Told>,
    /// Goes up with everything that is new.
    news: AtomicU32,
    /// It is clear whether somebody had to be asked, and what came of it.
    settled: AtomicBool,
    /// Nobody wants to know any more.
    off: AtomicBool,
    /// Nobody may be asked now. The thread sleeps until somebody takes this back.
    #[cfg(feature = "internet")]
    rests: AtomicBool,
}

impl Live {
    /// Starts the thread, which asks at once if it is time to. What it has to remember is kept in
    /// `folder`, which has to be there.
    pub fn start(source: Source, folder: &Path, wire: impl Wire) -> Result<Self, String> {
        let between = Arc::new(Between {
            begin: Instant::now(),
            told: Shared::new(Told::default()),
            news: AtomicU32::new(0),
            settled: AtomicBool::new(false),
            off: AtomicBool::new(false),
            #[cfg(feature = "internet")]
            rests: AtomicBool::new(false),
        });
        let (theirs, rounds) = (between.clone(), Rounds::new(source, folder, wire));
        Thread::start(THREAD, STACK, move || theirs.work(rounds)).map_err(|e| e.to_string())?;
        Ok(Self(between))
    }

    /// Goes up when there is something new to be [`told`](Self::told). This is for whoever draws
    /// pictures: it waits for nobody.
    pub fn news(&self) -> u32 {
        self.0.news.load(Ordering::Acquire)
    }

    /// All that is known.
    pub fn told(&self) -> Told {
        self.0.told.lock().clone()
    }

    /// Waits until there is an answer, or it is clear that there is none or that nobody has to be asked, but no longer than
    /// `at_most`. Says whether it is. This is for whoever makes a single picture. Whoever makes many looks at
    /// [`news`](Self::news).
    pub fn settle(&self, at_most: Duration) -> bool {
        let begin = Instant::now();
        let mut told = self.0.told.lock();
        while !self.0.settled.load(Ordering::Acquire) && begin.elapsed() < at_most {
            told.wait_for(at_most.saturating_sub(begin.elapsed()));
        }
        self.0.settled.load(Ordering::Acquire)
    }
}

/// For a phone, where the program is on show at one time and not at another, and somebody may look at what it does.
#[cfg(feature = "internet")]
impl Live {
    /// Whether nothing is looked at, since nobody may be asked ([`Wire::is_open`]). It waits for nobody.
    pub fn rests(&self) -> bool {
        self.0.rests.load(Ordering::Acquire)
    }

    /// Somebody may be asked again. So it looks at once whether it is time to.
    pub fn go_on(&self) {
        // Under the lock, for the same reason as below.
        let told = self.0.told.lock();
        self.0.rests.store(false, Ordering::Release);
        drop(told);
        self.0.told.wake();
    }

    /// Whether it is clear if somebody has to be asked, and what came of it. It waits for nobody.
    pub fn is_settled(&self) -> bool {
        self.0.settled.load(Ordering::Acquire)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        // Under the lock, or the thread could look before this and fall asleep after it.
        let told = self.0.told.lock();
        self.0.off.store(true, Ordering::Release);
        drop(told);
        self.0.told.wake();
    }
}

impl Between {
    fn off(&self) -> bool {
        self.off.load(Ordering::Acquire)
    }

    /// Whoever waits for the first round need not any more.
    fn settle(&self) {
        // Under the lock, for the same reason as above.
        let told = self.told.lock();
        self.settled.store(true, Ordering::Release);
        drop(told);
        self.told.wake();
    }

    /// The thread, up to its end. (It stands alone. As a part of what starts it, it would not be compiled to be small.)
    #[inline(never)]
    fn work<W: Wire>(&self, mut rounds: Rounds<W>) {
        loop {
            let Some(wait) = rounds.round(self) else { return };
            #[cfg(feature = "internet")]
            let (rests, asks_soon) = (rounds.rests(), rounds.told().is_asking());
            #[cfg(not(feature = "internet"))]
            let (rests, asks_soon) = (false, false);
            if rests {
                // (Nothing was looked at. So nothing is clear any more, until somebody may be asked again.)
                self.settled.store(false, Ordering::Release);
            } else {
                self.tell(rounds.told());
                if !asks_soon {
                    self.settle();
                }
            }
            #[cfg(feature = "internet")]
            self.rests.store(rests, Ordering::Release);
            let (begin, wait) = (Instant::now(), Duration::from_secs(nap(wait).into()));
            let mut told = self.told.lock();
            while !self.off() && begin.elapsed() < wait {
                #[cfg(feature = "internet")]
                if rests && !self.rests.load(Ordering::Acquire) {
                    break;
                }
                told.wait_for(wait.saturating_sub(begin.elapsed()));
            }
        }
    }
}

impl Around for Between {
    fn now(&self) -> i64 {
        unix_time() as i64
    }

    fn steady(&self) -> u64 {
        self.begin.elapsed().as_secs()
    }

    fn chance(&self) -> u32 {
        chance()
    }

    fn wanted(&self) -> bool {
        !self.off()
    }

    fn tell(&self, told: &Told) {
        let mut known = self.told.lock();
        if *known != *told {
            *known = told.clone();
            self.news.fetch_add(1, Ordering::Release);
        }
    }
}

/// Seconds that the thread sleeps if there is nothing to be done for `wait`.
fn nap(wait: u32) -> u32 {
    wait.min(LOOKS)
}

/// Another number each time, from what the clock says below a second. It only has to be another one than
/// on other machines.
fn chance() -> u32 {
    (unix_time().to_bits().wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_on_the_wall_is_looked_at_but_not_after_a_question() {
        assert_eq!([nap(3600), nap(20)], [300, 20]);
        // (After a question `Rounds` goes by the other clock: `tests/rounds.rs`, with a clock that goes forward.)
    }

    /// Two copies that start in the same second do not ask in the same second an hour later.
    #[test]
    fn chance_is_another_one_each_time() {
        let mut all: Vec<u32> = (0..1000)
            .map(|_| {
                std::thread::sleep(Duration::from_micros(2));
                chance()
            })
            .collect();
        let in_the_upper_half = all.iter().filter(|chance| **chance > u32::MAX / 2).count();
        assert!((350..650).contains(&in_the_upper_half), "{in_the_upper_half}");
        all.sort_unstable();
        all.dedup();
        assert!(all.len() > 900, "{}", all.len());
    }
}
