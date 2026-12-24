//! When the program asks somebody for something new, what it keeps of the answer, and the thread that
//! does it, so that no picture waits for a server (`docs/parts/ask.md`).
//!
//! **There is no connection in here.** Whoever starts this brings a [`Wire`]. So far only tests have
//! one, and the program does not know this crate.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod rounds;

use alloc::string::{String, ToString};
use alloc::sync::Arc;
use atlas_ask::{Ask, Source};
use atlas_sys::{Instant, Path, Shared, Thread, unix_time};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use core::time::Duration;
pub use rounds::{Rounds, Told};

/// Whatever carries a request to a server, and back what it answers.
pub trait Wire: Send + 'static {
    /// Sends what `ask` says to the server that it names, and nothing else, and puts what comes back
    /// into `room`, up to the end of the connection. Says how many bytes that are, or why there are
    /// none.
    ///
    /// This may take seconds, but not for ever. `wanted` has to be asked now and then: once it says no,
    /// the answer is not wanted any more.
    fn carry(&mut self, ask: Ask, room: &mut [u8], wanted: &dyn Fn() -> bool) -> Result<usize, &'static str>;
}

/// Seconds after which the thread looks at the clock again. The machine may have slept meanwhile, and
/// the clock by which it waits with it.
const LOOKS: u32 = 300;

/// Somebody who is asked, for as long as this is there. Who drops it need not wait for anything: an
/// answer that is still on its way is thrown away, and the thread ends by itself.
pub struct Live(Arc<Between>);

/// What the thread and the others share.
struct Between {
    told: Shared<Told>,
    /// Goes up with everything that is new.
    news: AtomicU32,
    /// Nobody wants to know any more.
    off: AtomicBool,
}

impl Live {
    /// Starts the thread, which asks at once if it is time to. What it has to remember is kept in
    /// `folder`, which has to be there.
    pub fn start(source: Source, folder: &Path, wire: impl Wire) -> Result<Self, String> {
        let between = Arc::new(Between { told: Shared::new(Told::default()), news: AtomicU32::new(0), off: AtomicBool::new(false) });
        let (theirs, rounds) = (between.clone(), Rounds::new(source, folder, wire));
        Thread::start(c"atlas-live", 256 << 10, move || theirs.work(rounds)).map_err(|e| e.to_string())?;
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

    /// The thread, up to its end.
    fn work<W: Wire>(&self, mut rounds: Rounds<W>) {
        loop {
            let asked = rounds.told().asked;
            let wait = rounds.round(unix_time() as i64, chance(), &|| !self.off());
            let mut told = self.told.lock();
            if self.off() {
                return;
            }
            if *told != *rounds.told() {
                *told = rounds.told().clone();
                self.news.fetch_add(1, Ordering::Release);
            }
            let Some(wait) = wait else { return };
            let wait = nap(rounds.told().asked != asked, wait, rounds.pause());
            let (begin, wait) = (Instant::now(), Duration::from_secs(wait.into()));
            while !self.off() && begin.elapsed() < wait {
                told.wait_for(wait.saturating_sub(begin.elapsed()));
            }
            if self.off() {
                return;
            }
        }
    }
}

/// Seconds that the thread sleeps if there is nothing to be done for `wait`. Somebody may set the clock
/// forward. Who was `asked` just now has a `pause` even so, by the clock that nobody can set.
fn nap(asked: bool, wait: u32, pause: u32) -> u32 {
    if asked { pause } else { wait.min(LOOKS) }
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
        assert_eq!([nap(false, 3600, 900), nap(false, 20, 900), nap(true, 3600, 900), nap(true, 900, 900)], [300, 20, 900, 900]);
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
