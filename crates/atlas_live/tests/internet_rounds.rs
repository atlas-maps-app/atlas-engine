//! What a phone's program does besides, whose owner can turn it on and off and look at what it does (docs/parts/ask.md): it knows when
//! somebody was asked last, waits a second before it asks for the first time, and does nothing at all while nobody can see it. By a clock that
//! the tests set, and by the thread.
#![forbid(unsafe_code)]

mod common;

use atlas_gate::ask::{Ask, Source};
use atlas_gate::{Kept, kept};
use atlas_live::{Around, Live, Nothing, Rounds, Told, Wire, last_of};
use atlas_sys::{Error, Path};
use common::{CHRISTMAS, DAY, Folder, HOUR, Random, answer, gfz, most_in_24_hours};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KP: Source = Source::Kp;
const OFFLINE: Nothing = Nothing::Unsent("there is no connection");
const NOBODY: Nothing = Nothing::Unanswered("nobody answers");

/// Clocks, whether anybody may be asked, a disk that fails now and then, how often it was used, and all times at which somebody was asked.
#[derive(Clone, Default)]
struct World {
    now: Arc<AtomicI64>,
    steady: Arc<AtomicU64>,
    chance: Arc<AtomicU32>,
    shut: Arc<AtomicBool>,
    /// So many files are written from now on, and then none, unless it is 0.
    writes: Arc<AtomicU32>,
    uses: Arc<AtomicU32>,
    asked: Arc<Mutex<Vec<i64>>>,
}

impl Around for World {
    fn now(&self) -> i64 {
        self.now.load(Ordering::Relaxed)
    }
    fn steady(&self) -> u64 {
        self.steady.load(Ordering::Relaxed)
    }
    fn chance(&self) -> u32 {
        self.chance.load(Ordering::Relaxed)
    }
    fn wanted(&self) -> bool {
        true
    }
    fn tell(&self, _: &Told) {}
    fn read(&self, file: &Path, most: usize) -> Result<Vec<u8>, Error> {
        self.uses.fetch_add(1, Ordering::Relaxed);
        atlas_sys::read_file(file, most)
    }
    fn replace(&self, file: &Path, bytes: &[u8]) -> Result<(), Error> {
        self.uses.fetch_add(1, Ordering::Relaxed);
        match self.writes.load(Ordering::Relaxed) {
            0 => {}
            1 => return Err(Error::System(28)),
            n => self.writes.store(n - 1, Ordering::Relaxed),
        }
        atlas_sys::replace_file(file, bytes)
    }
}

/// A server that answers like this, for as long as anybody may be asked.
struct Server<F>(World, F);

impl<F: FnMut(Ask, i64) -> Result<Vec<u8>, Nothing> + Send + 'static> Wire for Server<F> {
    fn carry(&mut self, ask: Ask, room: &mut [u8], _: u32, _: &dyn Fn() -> bool) -> Result<usize, Nothing> {
        assert!(!self.0.shut.load(Ordering::Relaxed), "a question began although nobody may be asked");
        self.0.asked.lock().unwrap().push(self.0.now());
        let sent = (self.1)(ask, self.0.now())?;
        room[..sent.len()].copy_from_slice(&sent);
        Ok(sent.len())
    }

    fn is_open(&self) -> bool {
        !self.0.shut.load(Ordering::Relaxed)
    }
}

impl World {
    /// (It was turned on a second ago.)
    fn at(now: i64) -> Self {
        let world = Self::default();
        world.now.store(now, Ordering::Relaxed);
        world.steady.store(1, Ordering::Relaxed);
        world
    }
    fn pass(&self, seconds: i64) {
        self.now.fetch_add(seconds, Ordering::Relaxed);
        self.steady.fetch_add(seconds as u64, Ordering::Relaxed);
    }
    fn asked(&self) -> Vec<i64> {
        self.asked.lock().unwrap().clone()
    }
    /// The program, just turned on.
    fn start<F: FnMut(Ask, i64) -> Result<Vec<u8>, Nothing> + Send + 'static>(&self, folder: &Folder, server: F) -> Rounds<Server<F>> {
        Rounds::new(KP, &folder.path(), Server(self.clone(), server))
    }
}

/// All that there is on the disk.
fn all(folder: &Folder) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let files = std::fs::read_dir(&folder.0).expect("a folder").map(|entry| entry.expect("an entry").path());
    let mut all: Vec<_> = files.map(|path| (path.clone(), std::fs::read(path).expect("read"))).collect();
    all.sort();
    all
}

/// A server that has what is asked for.
fn well(ask: Ask, now: i64) -> Result<Vec<u8>, Nothing> {
    Ok(gfz(ask, now))
}

/// Somebody taps, looks at something else and comes back, all day long, with a server that is there at one time and not at another. In no
/// 24 hours there are more than 24 questions, none while nobody may be asked, and when the last one was is right all the time: by
/// whoever asks, and by the disk for whoever does not.
#[test]
fn e2e_internet_whatever_somebody_taps_24_a_day_and_the_last_is_known() {
    let mut most = 0;
    for seed in 0..12 {
        let (folder, world, mut r) = (Folder::new(), World::at(CHRISTMAS + 7), Random(seed));
        // (Some have a day on which nothing works, and those are the ones that ask most often.)
        let works = seed % 4;
        let server = move |ask, now| match works {
            0 => well(ask, now),
            1 => Err(OFFLINE),
            2 => Err(NOBODY),
            _ => [well(ask, now), Err(OFFLINE), Err(NOBODY), Ok(answer(503, ""))][(Random(now as u64).below(4)) as usize].clone(),
        };
        let mut on = Some(world.start(&folder, server));
        while world.now() < CHRISTMAS + 20 * DAY {
            world.chance.store(r.next() as u32, Ordering::Relaxed);
            match r.below(20) {
                0 => on = None,
                1..=4 => on = Some(world.start(&folder, server)),
                5 => world.shut.store(true, Ordering::Relaxed),
                6..=9 => world.shut.store(false, Ordering::Relaxed),
                _ => {}
            }
            if let Some(rounds) = &mut on {
                rounds.round(&world).expect("there is always a next time");
                // (Whoever begins while nobody may be asked has not looked at the disk yet.)
                if !rounds.rests() {
                    assert_eq!(rounds.told().last, world.asked().last().copied(), "seed {seed}");
                }
            }
            assert_eq!(last_of(KP, &folder.path()), world.asked().last().copied(), "seed {seed}, on the disk");
            world.pass(r.below(20 * 60) as i64);
        }
        let asked = world.asked();
        assert!(asked.len() > 50, "seed {seed}: {}", asked.len());
        most = most.max(most_in_24_hours(&asked));
    }
    assert!((20..=24).contains(&most), "{most}");
}

/// Somebody has tapped, and did not mean to. For a second nobody is asked and nothing is written, and it says that it is about to ask. So
/// whoever turns it off by then has asked nobody, and whoever turns it on again is as good as the first one. If it is too early for a question
/// nothing of that is said.
#[test]
fn e2e_internet_who_has_just_turned_it_on_can_take_it_back() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 7));
    let just_now = || world.steady.store(0, Ordering::Relaxed);
    for _ in 0..3 {
        just_now();
        let mut rounds = world.start(&folder, well);
        assert_eq!((rounds.round(&world), rounds.told().is_asking(), rounds.told().last), (Some(1), true, None));
        assert_eq!((world.asked(), all(&folder)), (vec![], vec![]));
        world.pass(HOUR);
    }
    // (If the lock had been there by then, somebody might have been asked, and a day would have to go by.)
    just_now();
    let mut rounds = world.start(&folder, well);
    rounds.round(&world);
    world.pass(1);
    let first = world.now();
    let wait = rounds.round(&world).expect("there is always a next time");
    assert_eq!((world.asked(), rounds.told().answers, rounds.told().is_asking()), (vec![first], 1, false));

    // It is too early for the next one.
    just_now();
    let mut rounds = world.start(&folder, well);
    assert_eq!((rounds.round(&world), rounds.told().is_asking(), rounds.told().last), (Some(wait), false, Some(first)));
    // And now it is time. But in that second another one asks, and then nobody says any more that somebody is about to.
    world.pass(i64::from(wait));
    just_now();
    let mut rounds = world.start(&folder, well);
    assert_eq!((rounds.round(&world), rounds.told().is_asking(), rounds.told().last), (Some(1), true, Some(first)));
    world.pass(1);
    world.start(&folder, well).round(&world);
    let second = world.now();
    assert_eq!(world.asked(), [first, second]);
    let wait = rounds.round(&world).expect("there is always a next time");
    assert!(wait > HOUR as u32);
    assert_eq!((world.asked().len(), rounds.told().is_asking(), rounds.told().last), (2, false, Some(second)));
    // The same if nobody answers that other one, and so there is nothing new to show.
    world.pass(i64::from(wait));
    just_now();
    let mut rounds = world.start(&folder, well);
    assert_eq!((rounds.round(&world), rounds.told().is_asking(), rounds.told().last), (Some(1), true, Some(second)));
    world.pass(1);
    world.start(&folder, |_, _| Err(NOBODY)).round(&world);
    let third = world.now();
    assert!(rounds.round(&world) > Some(1));
    assert_eq!((world.asked().len(), rounds.told().is_asking(), rounds.told().last), (3, false, Some(third)));

    // Nobody can say when somebody was asked: the file is damaged, or it is of a time that is still to come. So there will be no question for a
    // day, and it is not said that there will be one.
    let file = std::fs::read(folder.file()).expect("it is there");
    let damaged = [&file[..30], &[file[30] ^ 1], &file[31..]].concat();
    let tomorrow = Kept { asked: third + DAY, again: third + DAY, used: third + DAY, ..Kept::default() }.bytes("kp");
    for there in [damaged, tomorrow] {
        std::fs::write(folder.file(), there).expect("write");
        world.pass(HOUR);
        just_now();
        let mut rounds = world.start(&folder, well);
        assert!(rounds.round(&world) >= Some(900));
        assert_eq!((world.asked().len(), rounds.told().is_asking(), rounds.told().last), (3, false, None));
    }
}

/// The same by the thread and the clock that goes on: nobody is asked before that second is over, and whoever waits for what comes of it
/// waits for the answer.
#[test]
fn e2e_internet_the_thread_waits_for_a_second_too() {
    let (folder, world) = (Folder::new(), today());
    let (tell, told) = std::sync::mpsc::channel();
    let begin = Instant::now();
    let server = move |ask, now| {
        tell.send(Instant::now()).expect("somebody wants to know");
        well(ask, now)
    };
    let live = Live::start(KP, &folder.path(), Server(world, server)).expect("a thread");
    assert!(live.settle(Duration::from_secs(100)));
    assert_eq!((live.told().asked, live.told().answers), (1, 1), "it was said to be clear before anybody was asked");
    // (Never less than that, however busy this machine is. So this may run beside others.)
    let after = told.recv().expect("a question").duration_since(begin);
    assert!(after >= Duration::from_secs(1), "somebody was asked after {after:?}");
}

/// Nobody may be asked for a whole day, in which it would be time to all along. So nobody is, and nothing is looked at on the disk nor
/// written there, not even that there is somebody who asks: whoever found that and nothing else would have to believe that somebody was
/// asked, and wait for a day. Once somebody may be asked he is, at once.
#[test]
fn e2e_internet_nothing_begins_while_nobody_may_be_asked() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 7));
    let mut rounds = world.start(&folder, well);
    let rests = |rounds: &mut Rounds<_>, asked: usize| {
        world.shut.store(true, Ordering::Relaxed);
        let uses = world.uses.load(Ordering::Relaxed);
        let (told, there) = (rounds.told().clone(), all(&folder));
        for _ in 0..DAY / 300 {
            assert_eq!((rounds.round(&world), rounds.rests()), (Some(300), true));
            world.pass(300);
        }
        assert_eq!((world.asked().len(), rounds.told(), all(&folder)), (asked, &told, there));
        assert_eq!(world.uses.load(Ordering::Relaxed), uses, "the disk was used");
        world.shut.store(false, Ordering::Relaxed);
        rounds.round(&world);
        assert_eq!((world.asked().len(), rounds.told().asked as usize, rounds.rests()), (asked + 1, asked + 1, false));
    };
    // Nobody was ever asked, and then somebody was, and the next number has been there for hours.
    rests(&mut rounds, 0);
    assert_eq!(rounds.told().answers, 1);
    rests(&mut rounds, 1);
}

/// Now and then nobody can say when somebody was asked last. Then nobody says anything of it: not whoever asks, and not the disk. And
/// nobody is asked for a day, although nothing says why it is so. After that somebody is, and that is said.
#[test]
fn e2e_internet_when_nobody_was_asked_nobody_says_so() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 90 * DAY + 7));
    let mut rounds = world.start(&folder, well);
    let said = |rounds: &Rounds<_>| (rounds.told().last, last_of(KP, &folder.path()));
    // What cannot be written down is no question.
    world.writes.store(1, Ordering::Relaxed);
    rounds.round(&world);
    assert_eq!((world.asked().len(), said(&rounds)), (0, (None, None)));
    let waits_for_a_day = |rounds: &mut Rounds<_>, what: &str| {
        let (since, asked) = (world.now(), world.asked().len());
        loop {
            rounds.round(&world);
            if world.asked().len() > asked {
                break;
            }
            assert_eq!(said(rounds), (None, None), "{what}");
            assert!(world.now() < since + 2 * DAY, "{what}: nobody is ever asked again");
            world.pass(HOUR);
        }
        let now = Some(world.now());
        assert_eq!((said(rounds), world.now() >= since + DAY), ((now, now), true), "{what}");
    };
    world.writes.store(0, Ordering::Relaxed);
    waits_for_a_day(&mut rounds, "there is a lock and nothing else");
    // The file is damaged.
    let mut file = std::fs::read(folder.file()).expect("it is there");
    file[30] ^= 1;
    std::fs::write(folder.file(), &file).expect("write");
    let mut rounds = world.start(&folder, well);
    waits_for_a_day(&mut rounds, "a bit of a time is another one");
    // By the clock that there is now somebody was asked in a month. (Whoever has just asked looks at that a little later. Until then who shows
    // it has to see that it cannot be: `atlas_app::live`.)
    world.now.fetch_sub(30 * DAY, Ordering::Relaxed);
    world.pass(HOUR);
    waits_for_a_day(&mut rounds, "the clock was set back");
}

fn within(what: &str, done: impl Fn() -> bool) {
    for _ in 0..20_000 {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("it does not come to this: {what}");
}

/// The clock that everybody has.
fn today() -> World {
    World::at(atlas_sys::unix_time() as i64)
}

/// The thread sleeps for minutes when nobody may be asked, and whoever knows better wakes it.
#[test]
fn e2e_internet_the_thread_goes_on_when_it_is_told_to() {
    let (folder, world) = (Folder::new(), today());
    world.shut.store(true, Ordering::Relaxed);
    let live = Live::start(KP, &folder.path(), Server(world.clone(), well)).expect("a thread");
    within("it rests", || live.rests());
    assert!(!live.is_settled(), "nobody has looked, and so nothing is clear");
    // It may not be asked yet. So it finds that once more.
    live.go_on();
    within("it rests again", || live.rests());
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!((world.asked().len(), live.news()), (0, 0));
    world.shut.store(false, Ordering::Relaxed);
    live.go_on();
    within("an answer", || live.told().answers == 1 && live.is_settled());
    assert_eq!((world.asked().len(), live.rests()), (1, false));
    // (The thread goes by the clock that everybody has, and that has gone on meanwhile.)
    let last = live.told().last.expect("a time");
    assert!((world.now()..=today().now()).contains(&last), "{last} is not since {}", world.now());
}

/// It is turned off while a question is on its way, and on again. Whoever asked before may still be busy with that. The next one does not
/// wait for minutes until he looks again: what is known by then is on show.
#[test]
fn e2e_internet_whoever_comes_next_does_not_sleep_for_long() {
    let (folder, world) = (Folder::new(), today());
    let (holds, asks) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(false)));
    let (held, asking) = (holds.clone(), asks.clone());
    let first = Live::start(
        KP,
        &folder.path(),
        Server(world.clone(), move |ask, now| {
            asking.store(true, Ordering::SeqCst);
            while held.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            well(ask, now)
        }),
    );
    within("a question", || asks.load(Ordering::SeqCst));
    // As if this one had been written down long ago. So the second one finds that it is time to ask, and somebody else who does.
    let file = std::fs::read(folder.file()).expect("it is there");
    let known = kept(&file, "kp").expect("what is kept");
    std::fs::write(folder.file(), Kept { again: known.asked, used: known.asked, ..known }.bytes("kp")).expect("write");
    let second = Live::start(KP, &folder.path(), Server(world.clone(), well)).expect("a thread");
    within("it has looked", || second.is_settled());
    assert_eq!(world.asked().len(), 1, "two of them ask at once");
    drop(first.expect("a thread"));
    holds.store(false, Ordering::SeqCst);
    within("an answer", || second.told().answers == 1);
}
