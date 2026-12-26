//! What is done when, without a thread and without a clock: both are somebody else's ([`Around`]).

use crate::{LOOKS, Nothing, Wire};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use atlas_gate::ask::{Ask, Source};
use atlas_gate::{HTTP_HEAD, KEPT, Kept, Kp, KpIndex, Refused, Why, http, kept, kp_index};
use atlas_sys::{Alone, Error, Path, read_file, replace_file};

const HOUR: u32 = 3600;
const DAY: u32 = 24 * HOUR;
/// The longest that it takes until somebody who does not answer is asked again, and the shortest until
/// somebody is whose answer is of no use: that will not change in minutes.
const LONG: u32 = 6 * HOUR;
/// The longest until somebody is asked again whose answers were of no use all the time.
const LONGEST: u32 = 30 * DAY;
/// Seconds that an answer may take.
const LIMIT: u32 = 30;
/// Seconds from the moment when a number can be there to the one when it is asked for, at least. Up to
/// three times as many come on top by chance, so that not all who have the program ask at once.
const LATER: u32 = 900;

/// Somebody was asked, and that is all that is known of it.
const NOT_YET: &str = "it has not answered yet";
/// What is wrong with this machine, and may be over whenever somebody looks.
const NO_CLOCK: &str = "the clock cannot be right";
const NO_DISK: &str = "the disk does not keep when somebody was asked";
/// (The connection says it in the same words.)
const TOO_LATE: &str = "there was no whole answer in time";
/// Seconds until somebody who finds that another one asks looks again. On a phone that is whoever was switched off a moment ago, and
/// he is gone at once.
const TAKEN: u32 = if cfg!(feature = "internet") { 1 } else { LOOKS };
/// Seconds from the beginning until somebody is asked for the first time, at least. On a phone that is when it was turned on.
#[cfg(feature = "internet")]
const TAKES_BACK: u64 = 1;

/// What [`Rounds`] has to know of the world, and whom it tells what it knows.
pub trait Around {
    /// Seconds since the beginning of 1970, in UTC, by the clock on the wall, which somebody may set.
    fn now(&self) -> i64;
    /// Seconds since any moment, by a clock that nobody can set.
    fn steady(&self) -> u64;
    /// Any number. It spreads the requests of all who have the program.
    fn chance(&self) -> u32;
    /// Whether there is still somebody who wants to know.
    fn wanted(&self) -> bool;
    /// This is what is known now. It is also called just before somebody is asked, for that may take a while.
    fn tell(&self, told: &Told);

    // The disk, which is the system's. (A test has one of its own, which fails when it wants it to.)

    /// [`read_file`].
    fn read(&self, file: &Path, most: usize) -> Result<Vec<u8>, Error> {
        read_file(file, most)
    }
    /// [`replace_file`].
    fn replace(&self, file: &Path, bytes: &[u8]) -> Result<(), Error> {
        replace_file(file, bytes)
    }
    /// [`Alone::at`], and [`Alone::is_first`].
    fn alone(&self, lock: &Path) -> Result<Option<(impl Sized, bool)>, Error> {
        let alone = Alone::at(lock)?;
        Ok(alone.map(|alone| {
            let first = alone.is_first();
            (alone, first)
        }))
    }
}

/// All that can be said of somebody who is asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    /// The last answer.
    index: Option<KpIndex>,
    /// When it was asked for: seconds since the beginning of 1970, in UTC. 0 if there is none.
    pub answered: i64,
    /// Since the program started: how often it asked or tried to, and what became of that.
    pub asked: u32,
    pub answers: u32,
    pub failed: u32,
    pub refused: u32,
    /// How often nothing was sent, since nobody was reached, or not the one who should be.
    pub unsent: u32,
    /// Bytes that were sent and that came, without those that keep them secret.
    pub sent: u64,
    pub came: u64,
    /// Why there is nothing newer, if something is wrong.
    pub wrong: Option<String>,
    /// When somebody was asked last, or the program tried to, also before it was started: seconds since the beginning of 1970, in UTC.
    /// `None` if nobody ever was, or if nobody can say when.
    #[cfg(feature = "internet")]
    pub last: Option<i64>,
}

impl Told {
    /// Nothing but when somebody was asked last.
    #[cfg(feature = "internet")]
    pub fn only(last: Option<i64>) -> Self {
        Self { last, ..Self::default() }
    }

    /// The number for a moment, with the time from which on it holds. None if all are too old for it.
    pub fn kp(&self, moment: i64) -> Option<Kp> {
        self.index?.at(moment)
    }

    /// Whether an answer may be on its way, or somebody will be asked in a moment.
    pub fn is_asking(&self) -> bool {
        self.wrong.as_deref() == Some(NOT_YET)
    }

    /// One line, for `--measure`.
    pub fn line(&self, source: Source, now: i64) -> String {
        let Self { asked, answers, failed, refused, unsent, sent, came, .. } = self;
        let mut out = format!(
            "asked {asked}, answered {answers}, failed {failed}, refused {refused}, not sent {unsent}, {sent} bytes out, {came} in"
        );
        if self.answered != 0 {
            // (A `usize`, since the program can print that already.)
            let minutes = (now.abs_diff(self.answered) / 60) as usize;
            out += &format!("; the last answer is of {}:{:02} h ago", minutes / 60, minutes % 60);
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
    /// Nothing was sent.
    Unsent(&'static str),
    /// There is no answer, or not a whole one, or the server has no time and wants to have so many seconds.
    Failed(String, u32),
    /// There is an answer, and it is not one to what was asked.
    Refused(String),
}

/// What there is on the disk of what is kept.
#[derive(PartialEq)]
enum Found {
    /// The last question that somebody has written down. It is remembered now.
    Last,
    /// There is no file.
    Nothing,
    /// It is damaged, or none of ours, or whoever wrote it did not know what is remembered.
    Wrong,
    /// It cannot be read now. It may be a good one.
    Unreadable,
}

/// Asks somebody, again and again, each time that [`round`](Self::round) is called and it is time to.
///
/// What it goes by is on the disk, and looked at each time: the program may have been started anew, or
/// twice. Whoever runs remembers it as well, and sees by that if the disk has forgotten something.
pub struct Rounds<W> {
    source: Source,
    file: Path,
    /// Whoever asks has this one alone.
    lock: Path,
    wire: W,
    /// For all that comes back, and one byte more: if that is used there was too much. It is there before
    /// anybody is asked.
    room: Vec<u8>,
    /// What is known of the last question, as it was on the disk. Empty if nothing is.
    kept: Vec<u8>,
    /// When somebody was asked last, by the clock that nobody can set.
    last: Option<u64>,
    told: Told,
    /// Nobody may be asked now, so nothing was looked at.
    #[cfg(feature = "internet")]
    rests: bool,
}

impl<W: Wire> Rounds<W> {
    pub fn new(source: Source, folder: &Path, wire: W) -> Self {
        let about = source.about();
        let [file, lock] = ["kept", "lock"].map(|end| folder.join(&format!("{}.{end}", about.name)));
        Self {
            source,
            file,
            lock,
            wire,
            room: alloc::vec![0; HTTP_HEAD + about.most + 1],
            kept: Vec::new(),
            last: None,
            told: Told::default(),
            #[cfg(feature = "internet")]
            rests: false,
        }
    }

    pub fn told(&self) -> &Told {
        &self.told
    }

    /// Whether there was nothing to be done in the last round but to see that nobody may be asked.
    #[cfg(feature = "internet")]
    pub fn rests(&self) -> bool {
        self.rests
    }

    /// Does what is to be done now, and says for how many seconds there is nothing to be done then. `None`
    /// if nobody wants to know any more.
    pub fn round(&mut self, around: &impl Around) -> Option<u32> {
        // (The thread may have slept, or not even have begun when nobody wanted to know any more.)
        if !around.wanted() {
            return None;
        }
        let (now, chance, about) = (around.now(), around.chance(), self.source.about());
        // (Before all else: then there is nothing to look for, and above all nothing to write down.)
        #[cfg(feature = "internet")]
        {
            self.rests = !self.wire.is_open();
            if self.rests {
                return Some(LOOKS);
            }
        }
        let ask = match self.source {
            Source::Kp => Ask::kp(now),
        };
        // What was wrong with this machine the last time may be over. (And whoever was about to be asked may not have to be any more.)
        if self.told.wrong.as_deref().is_some_and(|wrong| [NO_CLOCK, NO_DISK, NOT_YET].contains(&wrong)) {
            self.told.wrong = None;
        }
        let Some(ask) = ask else {
            self.told.wrong = Some(NO_CLOCK.to_string());
            return Some(LOOKS);
        };
        let found = self.look(around, now);
        if found == Found::Unreadable {
            return self.no_disk();
        }
        // Somebody may have set the clock forward. By the other one it may be too early.
        let since = self.last.map_or(u64::MAX, |last| around.steady().saturating_sub(last));
        let early = u64::from(about.pause).saturating_sub(since) as u32;
        let quiet = self.quiet(&known(&self.kept, self.source), now).max(early);
        if found == Found::Last && quiet > 0 {
            return Some(quiet);
        }
        // Whoever has just turned it on may have done so by mistake, and has a moment to take that back: nobody was asked then. (This has to
        // be before the lock, for whoever finds that and nothing else has to believe that somebody was. If nobody can say when somebody was,
        // there will be no question today, and nobody says that there will.)
        #[cfg(feature = "internet")]
        if around.steady() < TAKES_BACK && found != Found::Wrong && known(&self.kept, self.source).asked <= now {
            self.told.wrong = Some(NOT_YET.to_string());
            return Some(TAKES_BACK as u32);
        }

        // There is something to be done, and one at a time does it. Another one may have done it by now.
        let lock = self.lock.clone();
        let alone = match around.alone(&lock) {
            Ok(Some(alone)) => alone,
            Ok(None) => return Some(TAKEN),
            Err(_) => return self.no_disk(),
        };
        match self.look(around, now) {
            Found::Last => {}
            // Nobody was ever asked: whoever is needs the file that is locked, and there was none.
            Found::Nothing if self.kept.is_empty() && alone.1 => {}
            // Somebody was, and nobody can say when, and how often. What is remembered here is no help: others may have asked since.
            // So a day has to go by. That is written down at once, for all others. (All of the day is used up in it, so that nobody
            // finds that it lacks something, and writes the next one.)
            Found::Nothing | Found::Wrong => {
                let tomorrow = now + i64::from(DAY);
                self.keep(around, &Kept { asked: now, again: tomorrow, used: tomorrow, doubted: now, ..Kept::default() });
                return self.no_disk();
            }
            Found::Unreadable => return self.no_disk(),
        }
        let there = self.kept.clone();
        let before = known(&there, self.source);
        let quiet = self.quiet(&before, now).max(early);
        if quiet > 0 {
            return Some(quiet);
        }
        if before.asked > now {
            // The clock was wrong when somebody was asked, or it is now. Which of the two nobody can say, so
            // for a day nobody is asked. After that the time from then on counts as if it were now, and what was
            // used up of a day has come back.
            let doubted = Kept { doubted: now, ..before };
            let given_up = Kept {
                asked: now,
                again: now + later(about.period, chance),
                answered: before.answered.min(now),
                used: now,
                doubted: now,
                ..before
            };
            let known = if (1..=now).contains(&before.doubted) { given_up } else { doubted };
            return if self.keep(around, &known) { Some(self.quiet(&known, now)) } else { self.no_disk() };
        }

        // First it is written down, as if it had failed already. If the program ends in the middle of it,
        // again and again, it asks no more often than somebody who does not answer is asked.
        let failures = before.failures.saturating_add(1);
        let wait = longer(about.pause, failures, LONG);
        let used = before.used.max(now) + self.share();
        let asked = Kept { asked: now, again: now + later(wait, chance), used, doubted: 0, failures, ..before };
        // (Up to here it was the disk that had to be waited for, and what nobody wants to know any more takes nothing of the day.)
        if !around.wanted() {
            return None;
        }
        if !self.keep(around, &asked) {
            return self.no_disk();
        }
        self.told.asked += 1;
        self.told.wrong = Some(NOT_YET.to_string());
        around.tell(&self.told);
        let begin = around.steady();
        self.last = Some(begin);
        // The machine may go to sleep at any moment, also while the server is looked for. If the question went out hours later, what is
        // written down would be of a time long ago, and say too little of what is used up. So after its time nobody wants it any more.
        let in_time = || (now..=now + i64::from(LIMIT)).contains(&around.now());
        let came = self.wire.carry(ask, &mut self.room, LIMIT, &|| around.wanted() && in_time());
        let came = came.map_err(|nothing| match nothing {
            _ if in_time() => nothing,
            Nothing::Unsent(_) => Nothing::Unsent(TOO_LATE),
            Nothing::Unanswered(_) => Nothing::Unanswered(TOO_LATE),
        });
        let took = around.steady().saturating_sub(begin);
        if !around.wanted() {
            return None;
        }
        // What a server wants counts from its answer. (Unless the clock was set meanwhile.)
        // (`clamp` would bring half a KB along, to say what is wrong with its limits.)
        let then = around.now().max(now).min(now + i64::from(LIMIT));
        let after = |seconds: u32| then + later(seconds, chance);
        self.told.wrong = None;
        let outcome = match self.read(ask, came) {
            Outcome::Unsent(why) => Outcome::Unsent(why),
            _ if took > LIMIT.into() => Outcome::Failed("it took too long".to_string(), 0),
            outcome => outcome,
        };
        let answer;
        let known = match outcome {
            Outcome::Answer(length, index) => {
                self.told.answers += 1;
                (self.told.index, self.told.answered) = (Some(index), now);
                answer = self.room[..length].to_vec();
                // It is asked for the next number when that can be there. If it could be there already, and
                // was not, it is late.
                let next = index.next(now).filter(|next| *next > now);
                let again = next.map_or_else(|| after(about.period), |next| next + i64::from(LATER) + part(3 * LATER, chance));
                Kept { again, answered: now, failures: 0, refusals: 0, answer: &answer, ..asked }
            }
            // The server has got nothing, so this says nothing of how it is. But what it took of the day is gone, as with all
            // others: so there is one end to how often somebody tries, and nobody's word can break it.
            Outcome::Unsent(why) => {
                self.told.unsent += 1;
                self.told.wrong = Some(why.to_string());
                Kept { again: after(about.period), failures: before.failures, ..asked }
            }
            Outcome::Failed(why, pause) => {
                self.told.failed += 1;
                self.told.wrong = Some(why);
                Kept { again: after(wait.max(pause.min(DAY))), ..asked }
            }
            Outcome::Refused(why) => {
                self.told.refused += 1;
                self.told.wrong = Some(why);
                let refusals = before.refusals.saturating_add(1);
                Kept { again: after(longer(LONG, refusals, LONGEST)), failures: 0, refusals, ..asked }
            }
        };
        // If this cannot be kept, what was written before still is: that somebody was asked.
        if !self.keep(around, &known) {
            return self.no_disk();
        }
        drop(alone);
        Some(self.quiet(&known, now))
    }

    /// Looks at what is on the disk, and remembers it. If there is an answer that is newer than the one that is shown, it is shown.
    /// Nothing on the disk is changed.
    fn look(&mut self, around: &impl Around, now: i64) -> Found {
        let about = self.source.about();
        let file = match around.read(&self.file, KEPT + about.most) {
            Ok(file) => file,
            Err(Error::NOT_THERE) => return Found::Nothing,
            Err(Error::System(_)) => return Found::Unreadable,
            // It is too large, or no file at all.
            Err(_) => return Found::Wrong,
        };
        let Ok(there) = kept(&file, about.name) else { return Found::Wrong };
        // Every question is written down over the one before, and takes its part of the day on top of what was taken by then. So an
        // older one is wrong, and a later one that has less. (Nothing can be said if nothing is remembered, or if that is from a time
        // that is not yet.)
        let mine = known(&self.kept, self.source);
        let least = (mine.used.max(there.asked) + self.share()).min(there.asked + i64::from(DAY));
        let lacks = there.asked < mine.asked || there.asked > mine.asked && there.used < least;
        if lacks && (1..=now).contains(&mine.asked) {
            return Found::Wrong;
        }
        // (Or if the one that is shown is from a time that is not yet.)
        if there.answered > self.told.answered || self.told.answered > now {
            if let Ok(index) = kp_index(there.answer) {
                (self.told.index, self.told.answered, self.told.wrong) = (Some(index), there.answered, None);
            }
        }
        #[cfg(feature = "internet")]
        (self.told.last = there.last());
        self.kept = file;
        Found::Last
    }

    /// Every attempt to ask takes this part of a day, whatever comes of it, and only what is left of a day can be
    /// taken. So there are twelve at once at the most, and in any 24 hours twelve more: `a_day` of them.
    fn share(&self) -> i64 {
        i64::from(2 * DAY / self.source.about().a_day)
    }

    /// Seconds for which nothing is to be done.
    fn quiet(&self, known: &Kept, now: i64) -> u32 {
        let mut until = known.again.max(known.used + self.share() - i64::from(DAY));
        if known.asked > now {
            // The clock contradicts what is known. That is written down, and a day later it is over.
            let over = if (1..=now).contains(&known.doubted) { known.doubted + i64::from(DAY) } else { now };
            until = until.min(over);
        }
        u32::try_from((until - now).max(0)).unwrap_or(LOOKS)
    }

    /// Writes down what has to be known later.
    fn keep(&mut self, around: &impl Around, known: &Kept) -> bool {
        let bytes = known.bytes(self.source.about().name);
        let kept = around.replace(&self.file, &bytes).is_ok();
        if kept {
            #[cfg(feature = "internet")]
            (self.told.last = known.last());
            self.kept = bytes;
        }
        kept
    }

    /// Without a disk nobody is asked: the next start would not know of it.
    fn no_disk(&mut self) -> Option<u32> {
        self.told.wrong = Some(NO_DISK.to_string());
        Some(self.source.about().pause)
    }

    /// Looks at what has come.
    fn read(&mut self, ask: Ask, came: Result<usize, Nothing>) -> Outcome {
        let length = match came {
            Ok(length) => length,
            Err(Nothing::Unsent(why)) => return Outcome::Unsent(why),
            Err(Nothing::Unanswered(why)) => {
                self.told.sent += ask.text().len() as u64;
                return Outcome::Failed(why.to_string(), 0);
            }
        };
        self.told.sent += ask.text().len() as u64;
        self.told.came += length as u64;
        if length >= self.room.len() {
            return Outcome::Refused(Refused { at: length, why: Why::TooLarge }.to_string());
        }
        let answer = match http(&mut self.room[..length], self.source.about().most) {
            Ok(answer) => answer,
            // The connection was cut.
            Err(refused) if refused.why == Why::Truncated => return Outcome::Failed(refused.to_string(), 0),
            Err(refused) => return Outcome::Refused(refused.to_string()),
        };
        match answer.status {
            200 => match kp_index(&self.room[..answer.length]) {
                // It is right, and does not say what was asked. What is known already is better.
                Ok(index) if index.begins() != ask.begins() => Outcome::Failed("the answer is for another day".to_string(), 0),
                Ok(index) if index.last().is_none() => Outcome::Failed("there is no number in the answer".to_string(), 0),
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

/// When somebody was asked last, by what is on the disk: for whoever wants to see it and asks nobody now.
#[cfg(feature = "internet")]
pub fn last_of(source: Source, folder: &Path) -> Option<i64> {
    let about = source.about();
    let file = read_file(&folder.join(&format!("{}.kept", about.name)), KEPT + about.most).ok()?;
    kept(&file, about.name).ok()?.last()
}

/// What is kept, or that nobody was ever asked.
fn known(file: &[u8], source: Source) -> Kept<'_> {
    kept(file, source.about().name).unwrap_or_default()
}

/// Twice as many seconds each time, up to the longest.
fn longer(seconds: u32, times: u32, longest: u32) -> u32 {
    (seconds << (times - 1).min(8)).min(longest)
}

/// So many seconds, and up to a fifth more.
fn later(seconds: u32, chance: u32) -> i64 {
    i64::from(seconds) + part(seconds / 5, chance)
}

/// A part of so many seconds.
fn part(seconds: u32, chance: u32) -> i64 {
    ((u64::from(seconds) * u64::from(chance)) >> 32) as i64
}
