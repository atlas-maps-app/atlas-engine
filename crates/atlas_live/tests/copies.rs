//! Several copies of the program on one disk, which does what it likes: all of them together ask no more often than one of them may.
//!
//! This is a model of a machine. The copies are the real [`Rounds`], and each has a thread of its own, but only one moves at a time:
//! before each thing that it does with the disk it is drawn who goes on, as the system could do it. The disk is in memory, as are the
//! clock and the server, and all of it goes by a seed: what was found once is found again. (How the real disk does what this one does is
//! looked at in `atlas_sys`: `tests/files.rs` and `tests/alone.rs`.)
//!
//! Beside them an account is kept of what was really asked. No copy knows of it. In it, as in the program, every question takes two hours
//! of a day, and there must never be more taken than a day has.
//!
//! Some things are left out, since nobody could know better then, and `docs/parts/ask.md` says so: somebody sets the clock, takes away
//! all that there is on the disk, puts back an older state of it just before a copy starts, or takes away the file that is locked in the
//! moment between this and the question.
#![forbid(unsafe_code)]

mod common;

use atlas_gate::ask::{Ask, Source};
use atlas_gate::{Kept, kept};
use atlas_live::{Around, Nothing, Rounds, Told, Wire};
use atlas_sys::{Error, Path};
use common::{CHRISTMAS, DAY, HOUR, Random, answer, gfz, most_in_24_hours};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

/// As many as run at most.
const COPIES: usize = 4;
/// What a question takes of a day.
const SHARE: i64 = 2 * HOUR;
/// For so many seconds at most a question is on its way, there and back. When it began is what the program writes down. So by the
/// account here a day may be used up a little more than it has seen.
const ON_ITS_WAY: i64 = 30;
const KEPT: &str = "kp.kept";
const LOCK: &str = "kp.lock";
/// What the system says: no more files, a disk that fails, not for you, one is there already, no room, nothing may be changed. (Tests may
/// not ask `atlas_sys` for them. They are the same on all systems that the program is for.)
const EMFILE: i32 = 24;
const EIO: i32 = 5;
const EACCES: i32 = 13;
const EEXIST: i32 = 17;
const ENOSPC: i32 = 28;
const EROFS: i32 = 30;

/// What happens besides copies that start and end.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// One thing that somebody wants of the disk fails, and the next one does not.
    OneFails,
    /// For a while the disk is full, or nothing on it can be changed, or read.
    AllFail,
    /// What is kept is gone, or it is half of it.
    Gone,
    Damaged,
    /// An older one is put back. (Not while a copy runs that has not seen the newer one.)
    Old,
    /// The file that is locked is gone. (Not both, and not while somebody is about to ask.)
    NoLock,
    /// Nobody moves for up to three hours.
    Pause,
}

#[derive(Default)]
struct Disk {
    names: BTreeMap<String, usize>,
    files: Vec<Vec<u8>>,
    locked: BTreeSet<usize>,
    full: bool,
    fixed: bool,
    secret: bool,
    /// Somebody has put an old file back, and nobody has written a new one since.
    is_old: bool,
}

impl Disk {
    fn find(&self, name: &str) -> Result<usize, Error> {
        self.names.get(name).copied().ok_or(Error::NOT_THERE)
    }
    fn make(&mut self, name: &str, bytes: &[u8]) -> usize {
        self.files.push(bytes.to_vec());
        self.names.insert(name.to_string(), self.files.len() - 1);
        self.files.len() - 1
    }
    fn get(&self, name: &str) -> Option<&[u8]> {
        self.names.get(name).map(|file| &self.files[*file][..])
    }
    fn may_change(&self) -> Result<(), Error> {
        if self.fixed { Err(Error::System(EROFS)) } else { Ok(()) }
    }
    fn has_room(&self) -> Result<(), Error> {
        if self.full { Err(Error::System(ENOSPC)) } else { Ok(()) }
    }
}

struct State {
    now: i64,
    end: i64,
    r: Random,
    what: &'static [What],
    /// The server has every number in time, and always answers.
    is_good: bool,
    /// Whose turn it is. Nobody's if a test says itself who does what.
    turn: Option<usize>,
    runs: [bool; COPIES],
    /// It has seen what is kept, and remembers it.
    knows: [bool; COPIES],
    /// Up to when each one sleeps.
    until: [i64; COPIES],
    /// When each one was started.
    begun: [i64; COPIES],
    /// It ends at its next step, whatever that is.
    ends: [bool; COPIES],
    /// Its user does not want to know any more.
    off: [bool; COPIES],
    fails: [Option<i32>; COPIES],
    /// Between the moment when it wants the lock and the one when it asks, or does not.
    about_to: [bool; COPIES],
    asks: [bool; COPIES],
    /// Its thread is done.
    left: [bool; COPIES],
    over: bool,
    disk: Disk,
    older: Vec<Vec<u8>>,
    /// The account: all questions, up to when they have taken of the day, and the most that this was too much.
    asked: Vec<i64>,
    used: i64,
    too_much: i64,
    at_once: usize,
    wrong: bool,
    /// The last things that happened, for whoever has to find out why.
    story: VecDeque<String>,
}

impl State {
    fn say(&mut self, what: String) {
        // (It ends where the first thing went wrong.)
        if self.wrong {
            return;
        }
        if self.story.len() == 40 {
            self.story.pop_front();
        }
        let time = self.now - CHRISTMAS;
        self.story.push_back(format!("day {} {:02}:{:02}:{:02} {what}", time / DAY, time % DAY / HOUR, time % HOUR / 60, time % 60));
    }

    /// Something else happens, or nothing. (It is likelier while somebody is in the middle of something.)
    fn happen(&mut self) {
        let busy = !self.disk.locked.is_empty();
        if self.r.below(if busy { 60 } else { 150 }) == 0 {
            let n = self.r.below(COPIES as u64) as usize;
            if self.r.below(3) == 0 {
                self.off[n] = true;
                self.say(format!("copy {n} is switched off"));
            } else {
                (self.ends[n], self.until[n]) = (true, self.now);
                self.say(format!("copy {n} is ended"));
            }
        }
        if self.what.is_empty() || self.r.below(if busy { 40 } else { 150 }) > 0 {
            return;
        }
        let what = self.what[self.r.below(self.what.len() as u64) as usize];
        // (These cost a day without questions. If they were not seldom, there would never be a day that is used up.)
        if [What::Gone, What::Damaged, What::Old].contains(&what) && self.r.below(12) > 0 {
            return;
        }
        match what {
            What::OneFails => {
                let n = self.r.below(COPIES as u64) as usize;
                self.fails[n] = Some([EMFILE, EIO, EACCES][self.r.below(3) as usize]);
                return;
            }
            What::AllFail => {
                (self.disk.full, self.disk.fixed, self.disk.secret) = (self.r.below(3) == 0, self.r.below(4) == 0, self.r.below(4) == 0);
            }
            What::Gone if self.disk.get(LOCK).is_some() => drop(self.disk.names.remove(KEPT)),
            What::Damaged => {
                let Some(half) = self.disk.get(KEPT).map(|file| file[..file.len() / 2].to_vec()) else { return };
                self.disk.make(KEPT, &half);
            }
            What::Old if !self.older.is_empty() && (0..COPIES).all(|n| self.knows[n] || !self.runs[n]) => {
                let old = self.older[self.r.below(self.older.len() as u64) as usize].clone();
                self.disk.make(KEPT, &old);
                self.disk.is_old = true;
            }
            What::NoLock if self.disk.get(KEPT).is_some() && !self.about_to.contains(&true) => {
                self.disk.names.remove(LOCK);
            }
            What::Pause => self.now += self.r.below(3 * HOUR as u64) as i64,
            _ => return,
        }
        self.say(format!("{what:?}"));
    }

    /// Who goes on. If all sleep, time goes by.
    fn next(&mut self) -> usize {
        loop {
            let able: Vec<usize> = (0..COPIES).filter(|n| !self.left[*n] && (self.over || self.until[*n] <= self.now)).collect();
            if !able.is_empty() {
                return able[self.r.below(able.len() as u64) as usize];
            }
            self.now = (0..COPIES).filter(|n| !self.left[*n]).map(|n| self.until[n]).min().expect("somebody is there");
            self.over |= self.now >= self.end;
        }
    }
}

struct World {
    state: Mutex<State>,
    turns: [Condvar; COPIES],
}

/// What a copy ends with that is ended from outside.
struct Ended;

impl World {
    fn new(seed: u64, days: i64, what: &'static [What]) -> Arc<Self> {
        let state = State {
            now: CHRISTMAS,
            end: CHRISTMAS + days * DAY,
            r: Random(seed),
            what,
            is_good: false,
            turn: None,
            runs: [false; COPIES],
            knows: [false; COPIES],
            until: [CHRISTMAS; COPIES],
            begun: [CHRISTMAS; COPIES],
            ends: [false; COPIES],
            off: [false; COPIES],
            fails: [None; COPIES],
            about_to: [false; COPIES],
            asks: [false; COPIES],
            left: [false; COPIES],
            over: false,
            disk: Disk::default(),
            older: Vec::new(),
            asked: Vec::new(),
            used: 0,
            too_much: 0,
            at_once: 0,
            wrong: false,
            story: VecDeque::new(),
        };
        Arc::new(Self { state: Mutex::new(state), turns: Default::default() })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn give(&self, state: &mut State, next: usize) {
        state.turn = Some(next);
        self.turns[next].notify_one();
    }

    /// Lets the copies run by turns until the time is over.
    fn play(self: &Arc<Self>) {
        self.lock().turn = Some(0);
        std::thread::scope(|scope| {
            for id in 0..COPIES {
                let one = One { id, world: self.clone() };
                scope.spawn(move || one.live());
            }
        });
    }
}

/// A copy of the program. It is what [`Rounds`] has of the world, and the server as well.
#[derive(Clone)]
struct One {
    id: usize,
    world: Arc<World>,
}

/// What only one has at a time. It is given back when this goes, also if that is because the copy is ended.
struct Held(Arc<World>, usize);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.lock().disk.locked.remove(&self.1);
    }
}

impl One {
    /// Starts and ends, again and again.
    fn live(&self) {
        drop(self.my_turn(self.world.lock()));
        loop {
            let ran = catch_unwind(AssertUnwindSafe(|| self.run()));
            let mut state = self.world.lock();
            (state.about_to[self.id], state.asks[self.id], state.ends[self.id], state.runs[self.id]) = (false, false, false, false);
            let broken = ran.err().filter(|why| !why.is::<Ended>());
            state.over |= broken.is_some();
            if state.over {
                state.left[self.id] = true;
                if let Some(next) = (0..COPIES).find(|n| !state.left[*n]) {
                    self.world.give(&mut state, next);
                }
                drop(state);
                return broken.map_or((), |why| resume_unwind(why));
            }
        }
    }

    /// From one start to the end after it.
    fn run(&self) {
        let id = self.id;
        let mut later = self.world.lock().r.below(4 * HOUR as u64) as i64;
        loop {
            let state = self.world.lock();
            let until = state.now + later;
            let mut state = self.rest(state, until);
            // (Whoever starts with an old file cannot know better.)
            if !state.disk.is_old {
                (state.begun[id], state.off[id], state.fails[id]) = (state.now, false, None);
                (state.runs[id], state.knows[id]) = (true, false);
                state.say(format!("copy {id} starts"));
                break;
            }
            later = 300;
        }
        let mut rounds = self.start();
        while let Some(wait) = rounds.round(self) {
            let mut state = self.world.lock();
            state.about_to[id] = false;
            // It looks again after five minutes at the latest, or just when another one does.
            let wait = i64::from(wait.clamp(1, 300));
            let other = state.r.below(COPIES as u64) as usize;
            let other = state.until[other];
            let until = if (0..wait).contains(&(other - state.now)) && state.r.below(2) == 0 { other } else { state.now + wait };
            if self.rest(state, until).off[id] {
                break;
            }
        }
    }

    fn start(&self) -> Rounds<Self> {
        Rounds::new(Source::Kp, &Path::from("/a folder"), self.clone())
    }

    fn my_turn<'a>(&self, mut state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        while state.turn != Some(self.id) {
            state = self.world.turns[self.id].wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        state
    }

    /// Lets others go first, until then at least.
    fn rest<'a>(&'a self, mut state: MutexGuard<'a, State>, until: i64) -> MutexGuard<'a, State> {
        if state.turn.is_none() {
            return state;
        }
        state.until[self.id] = until;
        state.happen();
        let next = state.next();
        if next != self.id {
            self.world.give(&mut state, next);
            state = self.my_turn(state);
        }
        if state.over || state.ends[self.id] {
            drop(state);
            // (As a panic that nobody hears of: all that the copy has is given back on the way.)
            resume_unwind(Box::new(Ended));
        }
        state
    }

    /// Before each thing that the system is asked for.
    fn step(&self) -> Result<MutexGuard<'_, State>, Error> {
        let state = self.world.lock();
        let now = state.now;
        let mut state = self.rest(state, now);
        match state.fails[self.id].take() {
            Some(why) => {
                state.say(format!("copy {}: the disk fails with {why}", self.id));
                Err(Error::System(why))
            }
            None => Ok(state),
        }
    }
}

/// The name of a file in the folder.
fn name(path: &Path) -> String {
    path.to_string().rsplit('/').next().expect("a name").to_string()
}

impl Around for One {
    fn now(&self) -> i64 {
        self.world.lock().now
    }
    fn steady(&self) -> u64 {
        let state = self.world.lock();
        (state.now - state.begun[self.id]) as u64
    }
    fn chance(&self) -> u32 {
        // (Mostly as early as can be.)
        let mut state = self.world.lock();
        if state.turn.is_some() && state.r.below(4) == 0 { state.r.next() as u32 } else { 0 }
    }
    fn wanted(&self) -> bool {
        !self.world.lock().off[self.id]
    }
    fn tell(&self, _: &Told) {}

    fn read(&self, file: &Path, most: usize) -> Result<Vec<u8>, Error> {
        let name = name(file);
        // Is it a file?
        self.step()?.disk.find(&name)?;
        let file = {
            let state = self.step()?;
            let file = state.disk.find(&name)?;
            if state.disk.secret {
                return Err(Error::System(EACCES));
            }
            file
        };
        let mut state = self.step()?;
        let bytes = state.disk.files[file].clone();
        state.knows[self.id] |= kept(&bytes, "kp").is_ok();
        if bytes.len() > most { Err(Error::TooLarge) } else { Ok(bytes) }
    }

    fn replace(&self, file: &Path, bytes: &[u8]) -> Result<(), Error> {
        let name = name(file);
        let beside = format!("{name}.new");
        {
            let mut state = self.step()?;
            state.disk.may_change()?;
            state.disk.names.remove(&beside);
        }
        let file = {
            let mut state = self.step()?;
            state.disk.may_change()?;
            if state.disk.find(&beside).is_ok() {
                return Err(Error::System(EEXIST));
            }
            state.disk.make(&beside, b"")
        };
        let written = || {
            let (one, other) = bytes.split_at(bytes.len() / 2);
            for half in [one, other] {
                let mut state = self.step()?;
                state.disk.has_room()?;
                state.disk.files[file].extend_from_slice(half);
            }
            // It is waited for the disk, and then it gets its name.
            drop(self.step()?);
            let mut state = self.step()?;
            state.disk.may_change()?;
            let file = state.disk.names.remove(&beside).ok_or(Error::NOT_THERE)?;
            state.disk.names.insert(name.clone(), file);
            state.disk.is_old = false;
            if state.r.below(4) == 0 {
                state.older.push(bytes.to_vec());
            }
            Ok(())
        };
        let written = written();
        if written.is_err() {
            self.world.lock().disk.names.remove(&beside);
        }
        written
    }

    fn alone(&self, lock: &Path) -> Result<Option<(impl Sized, bool)>, Error> {
        let name = name(lock);
        self.world.lock().about_to[self.id] = true;
        let made = {
            let mut state = self.step()?;
            match state.disk.find(&name) {
                Ok(_) => None,
                Err(_) => {
                    state.disk.may_change()?;
                    Some(state.disk.make(&name, b""))
                }
            }
        };
        let file = match made {
            Some(file) => file,
            None => self.step()?.disk.find(&name)?,
        };
        let is_free = self.step()?.disk.locked.insert(file);
        Ok(is_free.then(|| (Held(self.world.clone(), file), made.is_some())))
    }
}

impl Wire for One {
    fn carry(&mut self, ask: Ask, room: &mut [u8], _: u32, wanted: &dyn Fn() -> bool) -> Result<usize, Nothing> {
        let begin = self.world.lock().now;
        // First the server has to be found, and hands are shaken. Meanwhile anything may happen, and the machine may sleep.
        for _ in 0..2 {
            let mut state = self.world.lock();
            let until = state.now + state.r.below(12) as i64;
            drop(self.rest(state, until));
        }
        if !wanted() {
            return Err(Nothing::Unsent("nobody wants to know"));
        }
        let mut state = self.world.lock();
        let now = state.now;
        state.asked.push(now);
        state.used = state.used.max(now) + SHARE;
        state.too_much = state.too_much.max(state.used - now - DAY);
        (state.about_to[self.id], state.asks[self.id]) = (false, true);
        state.at_once = state.at_once.max(state.asks.iter().filter(|asks| **asks).count());
        let shares = (state.used - now + SHARE - 1) / SHARE;
        let (id, times) = (self.id, state.asked.len());
        state.say(format!("copy {id} asks, question {times}: {shares} of 12 shares are used"));
        state.wrong = state.too_much > ON_ITS_WAY;
        // (All of it takes 30 seconds at most.)
        let until = now + state.r.below((begin + ON_ITS_WAY - now).max(0) as u64 + 1) as i64;
        let mut state = self.rest(state, until);
        state.asks[id] = false;
        // What is asked for again soon: a number that is too old, nothing at all, that nobody was there. Seldom something else.
        let answered = match state.r.below(20) {
            _ if state.is_good => Ok(gfz(ask, state.now)),
            0..=9 => Ok(gfz(ask, ask.begins() + DAY + 1)),
            10..=17 => Err(Nothing::Unanswered("nobody answers")),
            18 => Err(Nothing::Unsent("there is no connection")),
            _ => Ok(answer(if state.r.below(4) == 0 { 404 } else { 503 }, "")),
        };
        drop(state);
        if !wanted() {
            return Err(Nothing::Unanswered("nobody wants to know"));
        }
        let sent = answered?;
        room[..sent.len()].copy_from_slice(&sent);
        Ok(sent.len())
    }
}

/// Lets so many worlds go by, each for so many days, and looks at the accounts. Says how many questions there were on a day.
fn play(what: &'static [What], is_good: bool, seeds: u64, days: i64) -> f64 {
    let mut worst = (0, i64::MIN);
    let mut questions = 0;
    for seed in 0..seeds {
        let world = World::new(seed, days, what);
        world.lock().is_good = is_good;
        world.play();
        let state = world.lock();
        let most = most_in_24_hours(&state.asked);
        let story = || state.story.iter().map(|line| format!("  {line}\n")).collect::<String>();
        assert!(most <= 24, "{what:?}, seed {seed}: {most} questions in 24 hours\n{}", story());
        assert!(state.too_much <= ON_ITS_WAY, "{what:?}, seed {seed}: {} s more than a day has\n{}", state.too_much, story());
        // (Without its lock file nobody knows of the other one who waits for an answer, if that takes hours.)
        assert!(state.at_once <= 1 || what.contains(&What::NoLock), "{what:?}, seed {seed}: {} at once\n{}", state.at_once, story());
        worst = (worst.0.max(most), worst.1.max(state.too_much));
        questions += state.asked.len();
    }
    let a_day = questions as f64 / (seeds as i64 * days) as f64;
    println!("{what:?}: {a_day:.1} questions a day, {} in 24 hours at most, and never {} s more than a day has", worst.0, worst.1 + 1);
    // (Or it would say nothing: there have to be days on which all is used up.)
    assert!(is_good || worst.1 > -SHARE, "{what:?}: never was a day used up");
    a_day
}

/// Copies that start and end at any moment, and nothing else happens. So nothing is lost either: they ask as often as one that runs all
/// the time, which has twelve questions a day in the long run, and with a good server eight, and one more now and then for whoever starts
/// at the wrong moment.
#[test]
fn e2e_all_copies_together_ask_no_more_often_than_one() {
    let (often, good) = (play(&[], false, 8, 20), play(&[], true, 8, 20));
    assert!((12.0..12.6).contains(&often) && (8.0..9.0).contains(&good), "{often} {good}");
}

/// The same with a disk that does what it likes, and with a machine that sleeps.
#[test]
fn e2e_whatever_the_disk_does_no_question_is_forgotten() {
    std::thread::scope(|scope| {
        for what in ALL.chunks(1).chain([ALL]) {
            scope.spawn(|| play(what, false, 8, 20));
        }
    });
}

const ALL: &[What] = &[What::OneFails, What::AllFail, What::Gone, What::Damaged, What::Old, What::NoLock, What::Pause];

/// (The program does not believe a clock that says it is earlier than the first of all days here.)
const TODAY: i64 = CHRISTMAS + DAY;

/// A world in which the tests below say who does what, and so many shares of the day are used up. It is time for the
/// next question.
fn used_up(shares: i64) -> (Arc<World>, [One; 2]) {
    let world = World::new(1, 9, &[]);
    let file = Kept { asked: TODAY - HOUR, again: TODAY, used: TODAY + shares * SHARE, ..Kept::default() }.bytes("kp");
    let mut state = world.lock();
    state.now = TODAY;
    state.used = TODAY + shares * SHARE;
    state.disk.make(KEPT, &file);
    state.disk.make(LOCK, b"");
    drop(state);
    let copies = [0, 1].map(|id| One { id, world: world.clone() });
    (world, copies)
}

/// Lets time go by for so long, with both of them looking every five minutes. Then there must not have been too many questions. Says
/// when somebody was asked.
fn goes_on(world: &World, copies: &[One; 2], rounds: &mut [Rounds<One>; 2], long: i64) -> Vec<i64> {
    let begin = world.lock().now;
    let before = world.lock().asked.len();
    for n in 0..long / 300 {
        world.lock().now = begin + n * 300;
        let _ = [0, 1].map(|n| rounds[n].round(&copies[n]));
    }
    let state = world.lock();
    assert!(state.too_much <= 0, "{} s more than a day has", state.too_much);
    state.asked[before..].to_vec()
}

/// What is on the disk.
fn on_disk(world: &World) -> (i64, i64, i64) {
    let state = world.lock();
    let there = kept(state.disk.get(KEPT).expect("a file"), "kp").expect("a good one");
    (there.asked, there.again, there.used)
}

/// One copy asks, and just then another one cannot read what that has written down, once. It knows only of the time before. So it says
/// nothing, and writes nothing: this once put what it knew in the place of what it could not read, and there was a 13th question.
#[test]
fn e2e_who_cannot_read_what_is_kept_leaves_it_alone() {
    for why in [EMFILE, EIO, EACCES] {
        let (world, copies) = used_up(11);
        let mut rounds = [0, 1].map(|n| copies[n].start());
        world.lock().now = TODAY - 60;
        assert_eq!(rounds[0].round(&copies[0]), Some(60));
        world.lock().now = TODAY;
        rounds[1].round(&copies[1]);
        assert_eq!(world.lock().asked, [TODAY]);
        let there = on_disk(&world);
        assert_eq!(there.2, TODAY + DAY);
        world.lock().fails[0] = Some(why);
        assert_eq!(rounds[0].round(&copies[0]), Some(900));
        assert_eq!(rounds[0].told().wrong.as_deref(), Some("the disk does not keep when somebody was asked"));
        assert_eq!(on_disk(&world), there, "{why}");
        // And it goes on as if nothing had happened: once two hours are there again.
        assert_eq!(goes_on(&world, &copies, &mut rounds, 2 * HOUR + 300), [TODAY + 2 * HOUR], "{why}");
    }
}

/// What is kept is taken away while a copy runs, and another one starts before the first has looked again. It finds nothing, and
/// remembers nothing, but there is the file that is locked, so somebody was asked before. This once was as if nobody ever had been.
#[test]
fn e2e_who_starts_when_the_file_is_gone_knows_that_there_was_one() {
    let (world, copies) = used_up(11);
    let mut rounds = [0, 1].map(|n| copies[n].start());
    rounds[0].round(&copies[0]);
    assert_eq!(world.lock().asked, [TODAY]);
    world.lock().disk.names.remove(KEPT);
    let now = TODAY + 60;
    world.lock().now = now;
    assert_eq!(rounds[1].round(&copies[1]), Some(900));
    assert_eq!(on_disk(&world), (now, now + DAY, now + DAY));
    assert_eq!(goes_on(&world, &copies, &mut rounds, DAY + 300), [now + DAY]);
}

/// Does something to what is on the disk, and may use what was there earlier.
type Spoils = fn(&mut Disk, &[u8]);

/// Whoever remembers something sees that the file is gone, damaged or an older one, and writes at once that a day has to go by, long before
/// it would be its turn to ask. So a copy that is started just after that knows of it as well. One that remembers the same takes it as it is:
/// if it missed something in it, it would write that another day has to go by, and then the first one would.
#[test]
fn e2e_who_sees_that_the_disk_has_forgotten_tells_all_others() {
    let spoil: [(&str, Spoils); 4] = [
        ("gone", |disk, _| _ = disk.names.remove(KEPT)),
        ("damaged", |disk, _| _ = disk.make(KEPT, b"KEPT")),
        ("an older one", |disk, older| _ = disk.make(KEPT, older)),
        // (Then it makes the file that is locked itself, as in the first start of all.)
        ("all of it gone", |disk, _| disk.names.clear()),
    ];
    for (name, spoil) in spoil {
        let (world, copies) = used_up(5);
        let older = world.lock().disk.get(KEPT).unwrap().to_vec();
        let mut rounds = [0, 1].map(|n| copies[n].start());
        let _ = [0, 1].map(|n| rounds[n].round(&copies[n]));
        assert_eq!(world.lock().asked, [TODAY], "{name}");
        let now = TODAY + 300;
        world.lock().now = now;
        spoil(&mut world.lock().disk, &older);
        assert_eq!(rounds[0].round(&copies[0]), Some(900), "{name}");
        let day = (now, now + DAY, now + DAY);
        assert_eq!(on_disk(&world), day, "{name}");
        assert_eq!(copies[1].start().round(&copies[1]), Some(DAY as u32), "{name}");
        assert_eq!(rounds[1].round(&copies[1]), Some(DAY as u32), "{name}");
        assert_eq!(rounds[0].round(&copies[0]), Some(DAY as u32), "{name}");
        assert_eq!(on_disk(&world), day, "{name}");
        assert_eq!(goes_on(&world, &copies, &mut rounds, DAY + 300), [now + DAY], "{name}");
    }
}

/// Somebody takes away all that there is while a copy runs, and another one is started before the first has looked again. That one cannot
/// know, and asks. But what it writes is a record in which the questions of the first one are missing, and this one sees that: so it was
/// one question too many, and not as many as a day has.
#[test]
fn e2e_who_misses_its_own_questions_in_a_later_record_says_so() {
    for shares in [0, 5, 11] {
        let (world, copies) = used_up(shares);
        let mut rounds = [0, 1].map(|n| copies[n].start());
        rounds[0].round(&copies[0]);
        world.lock().disk.names.clear();
        world.lock().now = TODAY + 60;
        rounds[1].round(&copies[1]);
        assert_eq!(world.lock().asked, [TODAY, TODAY + 60], "{shares}");
        let now = TODAY + 300;
        world.lock().now = now;
        assert_eq!(rounds[0].round(&copies[0]), Some(900), "{shares}");
        assert_eq!(on_disk(&world), (now, now + DAY, now + DAY), "{shares}");
        world.lock().too_much = 0;
        assert_eq!(goes_on(&world, &copies, &mut rounds, DAY + 300), [now + DAY], "{shares}");
    }
}
