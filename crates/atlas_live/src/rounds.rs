//! What is done when, without a thread and without a clock: whoever calls says what time it is.

use crate::{LOOKS, Wire};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use atlas_ask::{Ask, Source};
use atlas_gate::{HTTP_HEAD, KEPT, Kept, Kp, KpIndex, Why, http, kept, kp_index};
use atlas_sys::{Path, read_file, write_file};
use core::ops::Range;

const HOUR: u32 = 3600;
const DAY: u32 = 24 * HOUR;
/// The longest that it takes until somebody who does not answer is asked again, and what it takes until
/// somebody is whose answer cannot be read: that will not change in minutes.
const LONG: u32 = 6 * HOUR;
/// How often in a row an answer may be one that cannot be read. After that nobody is asked before the
/// program starts again.
const TRIES: u32 = 2;

/// All that can be said of somebody who is asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    /// The last answer.
    index: Option<KpIndex>,
    /// When it came: seconds since the beginning of 1970, in UTC. 0 if there is none.
    pub answered: i64,
    /// Since the program started: how often it asked, and what became of that.
    pub asked: u32,
    pub answers: u32,
    pub failed: u32,
    pub refused: u32,
    /// Bytes that were sent and that came, without those that keep them secret.
    pub sent: u64,
    pub came: u64,
    /// Why there is nothing newer, if something is wrong.
    pub wrong: Option<String>,
}

impl Told {
    /// The number for a moment, with the time from which on it holds. None if all are too old for it.
    pub fn kp(&self, moment: i64) -> Option<Kp> {
        self.index?.at(moment)
    }

    /// One line, for `--measure`.
    pub fn line(&self, source: Source, now: i64) -> String {
        let Self { asked, answers, failed, refused, sent, came, .. } = self;
        let mut out = format!("asked {asked}, answered {answers}, failed {failed}, refused {refused}, {sent} bytes out, {came} in");
        if self.answered != 0 {
            // (A `usize`, since the program can print that already.)
            let minutes = (now.abs_diff(self.answered) / 60) as usize;
            out += &format!("; the last answer came {}:{:02} h ago", minutes / 60, minutes % 60);
        }
        if let Some(wrong) = &self.wrong {
            out += &format!("; {}: {wrong}", source.about().host);
        }
        out
    }
}

/// What came of a request.
enum Outcome {
    /// So many bytes at the beginning of the room, and what they say.
    Answer(usize, KpIndex),
    /// Nobody is there, or has no time, and wants to have so many seconds.
    Failed(String, u32),
    /// There is an answer, and it is not one to what was asked.
    Refused(String),
}

/// Asks somebody, again and again, each time that [`round`](Self::round) is called and it is time to.
pub struct Rounds<W> {
    source: Source,
    file: Path,
    wire: W,
    /// For all that comes back. It is there before anybody is asked.
    room: Vec<u8>,
    /// From when to when nothing is to be done, as far as is known.
    quiet: Range<i64>,
    /// How often in a row an answer could not be read.
    unread: u32,
    told: Told,
}

impl<W: Wire> Rounds<W> {
    pub fn new(source: Source, folder: &Path, wire: W) -> Self {
        let about = source.about();
        let file = folder.join(&format!("{}.kept", about.name));
        Self { source, file, wire, room: alloc::vec![0; HTTP_HEAD + about.most], quiet: 0..0, unread: 0, told: Told::default() }
    }

    pub fn told(&self) -> &Told {
        &self.told
    }

    /// Seconds that there are between two requests, at least.
    pub fn pause(&self) -> u32 {
        self.source.about().pause
    }

    /// Does what is to be done at this time, by a clock that counts seconds since the beginning of 1970,
    /// in UTC, and says for how many seconds there is nothing to be done then. `None` is for good: it
    /// has no use to go on, or `wanted` says that nobody wants to know.
    ///
    /// `chance` is any number. It spreads the requests of all who have the program.
    pub fn round(&mut self, now: i64, chance: u32, wanted: &dyn Fn() -> bool) -> Option<u32> {
        let about = self.source.about();
        if self.quiet.contains(&now) {
            return Some(self.left(now));
        }
        let ask = match self.source {
            Source::Kp => Ask::kp(now),
        };
        let Some(ask) = ask else {
            self.told.wrong = Some("the clock cannot be right".to_string());
            return Some(LOOKS);
        };
        // (What was wrong the last time may be over.)
        self.told.wrong = None;
        // The disk knows best: the program may have been started anew, or twice. What cannot be read is
        // as good as nothing.
        let file = read_file(&self.file, KEPT + about.most).unwrap_or_default();
        let mut known = kept(&file, about.name).unwrap_or_default();
        if known.asked > now {
            // The clock was wrong then, or is now. It counts as if somebody had been asked right now.
            known = Kept { asked: now, again: now + later(about.period, chance), answered: known.answered.min(now), ..known };
            self.told.answered = self.told.answered.min(now);
            if !self.keep(&known) {
                return Some(self.left(now));
            }
        }
        if known.answered > self.told.answered {
            if let Ok(index) = kp_index(known.answer) {
                (self.told.index, self.told.answered) = (Some(index), known.answered);
            }
        }
        // Whatever else goes wrong, nobody is asked more often in a day than if all went well.
        let same_day = known.asked.div_euclid(DAY.into()) == now.div_euclid(DAY.into());
        let today = if same_day { known.today } else { 0 };
        if now >= known.again && today >= DAY / about.period {
            known.again = (now.div_euclid(DAY.into()) + 1) * i64::from(DAY) + later(about.pause, chance);
        }
        self.quiet = known.asked..known.again;
        if self.quiet.contains(&now) {
            return Some(self.left(now));
        }

        // First it is written down, as if it had failed already. If the program ends in the middle of it,
        // again and again, it asks no more often than somebody who does not answer is asked.
        let failures = known.failures.saturating_add(1);
        let wait = (about.pause << (failures - 1).min(8)).min(LONG);
        known = Kept { asked: now, again: now + later(wait, chance), today: today + 1, failures, ..known };
        if !self.keep(&known) {
            return Some(self.left(now));
        }
        self.told.asked += 1;
        self.told.sent += ask.text().len() as u64;
        let came = self.wire.carry(ask, &mut self.room, wanted);
        if !wanted() {
            return None;
        }
        let outcome = self.read(came);
        match outcome {
            Outcome::Answer(length, index) => {
                self.told.answers += 1;
                self.unread = 0;
                (self.told.index, self.told.answered) = (Some(index), now);
                let answer = self.room[..length].to_vec();
                self.keep(&Kept { again: now + later(about.period, chance), answered: now, failures: 0, answer: &answer, ..known });
            }
            Outcome::Failed(why, pause) => {
                self.told.failed += 1;
                if pause > wait {
                    self.keep(&Kept { again: now + later(pause.min(DAY), chance), ..known });
                }
                self.told.wrong = Some(why);
            }
            Outcome::Refused(why) => {
                self.told.refused += 1;
                self.unread += 1;
                self.keep(&Kept { again: now + later(LONG, chance), ..known });
                self.told.wrong = Some(why);
            }
        }
        if self.unread < TRIES { Some(self.left(now)) } else { None }
    }

    /// Seconds up to the end of the quiet time.
    fn left(&self, now: i64) -> u32 {
        u32::try_from(self.quiet.end - now).unwrap_or(LOOKS)
    }

    /// Writes down what has to be known later, and looks whether it is there. From then on it is quiet
    /// for as long as that says.
    fn keep(&mut self, known: &Kept) -> bool {
        self.quiet = known.asked..known.again;
        let bytes = known.bytes(self.source.about().name);
        let there = write_file(&self.file, &bytes).and_then(|()| read_file(&self.file, bytes.len()));
        let good = there.is_ok_and(|there| there == bytes);
        if !good {
            self.told.wrong = Some("the disk does not keep when somebody was asked".to_string());
        }
        good
    }

    /// Looks at what has come.
    fn read(&mut self, came: Result<usize, &'static str>) -> Outcome {
        let length = match came {
            Ok(length) => length.min(self.room.len()),
            Err(why) => return Outcome::Failed(why.to_string(), 0),
        };
        self.told.came += length as u64;
        let answer = match http(&mut self.room[..length], self.source.about().most) {
            Ok(answer) => answer,
            // The connection was cut.
            Err(refused) if refused.why == Why::Truncated => return Outcome::Failed(refused.to_string(), 0),
            Err(refused) => return Outcome::Refused(refused.to_string()),
        };
        match answer.status {
            200 => match kp_index(&self.room[..answer.length]) {
                Ok(index) => Outcome::Answer(answer.length, index),
                Err(refused) => Outcome::Refused(refused.to_string()),
            },
            status => {
                let why = format!("the answer is {}", usize::from(status));
                match status {
                    429 | 503 => Outcome::Failed(why, answer.pause.unwrap_or(0)),
                    500.. => Outcome::Failed(why, 0),
                    _ => Outcome::Refused(why),
                }
            }
        }
    }
}

/// So many seconds, and up to a fifth more.
fn later(seconds: u32, chance: u32) -> i64 {
    i64::from(seconds) + ((u64::from(seconds) / 5 * u64::from(chance)) >> 32) as i64
}
