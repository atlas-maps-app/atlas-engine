//! When somebody is asked, by a clock that the tests set: years go by in seconds.
#![forbid(unsafe_code)]

mod common;

use atlas_gate::ask::{Ask, Source};
use atlas_gate::{Kept, kept};
use atlas_live::{Around, Nothing, Rounds, Told, Wire};
use common::{CHRISTMAS, DAY, Folder, HOUR, Random, Server, answer, first_thirds, gfz, gfz_early, gfz_late, most_in_24_hours, thirds};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex};

const KP: Source = Source::Kp;
const MINUTE: i64 = 60;
const NOBODY: Nothing = Nothing::Unanswered("nobody answers");
const OFFLINE: Nothing = Nothing::Unsent("there is no connection");

/// Clocks, a list of all times at which the server was asked, and one of those at which somebody tried to.
#[derive(Clone, Default)]
struct World {
    now: Arc<AtomicI64>,
    steady: Arc<AtomicU64>,
    chance: Arc<AtomicU32>,
    unwanted: Arc<AtomicBool>,
    asked: Arc<Mutex<Vec<i64>>>,
    tried: Arc<Mutex<Vec<i64>>>,
    told: Arc<Mutex<Vec<Told>>>,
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
        !self.unwanted.load(Ordering::Relaxed)
    }
    fn tell(&self, told: &Told) {
        self.told.lock().unwrap().push(told.clone());
    }
}

type Reply = Result<Vec<u8>, Nothing>;

impl World {
    fn at(now: i64) -> Self {
        let world = Self::default();
        world.set(now);
        world
    }
    fn set(&self, now: i64) {
        self.now.store(now, Ordering::Relaxed);
    }
    fn chance_is(&self, chance: u64) {
        self.chance.store(chance as u32, Ordering::Relaxed);
    }
    /// So many seconds go by.
    fn pass(&self, seconds: i64) {
        self.set(self.now() + seconds);
        self.steady.fetch_add(seconds as u64, Ordering::Relaxed);
    }
    fn asked(&self) -> Vec<i64> {
        self.asked.lock().unwrap().clone()
    }
    fn tried(&self) -> Vec<i64> {
        self.tried.lock().unwrap().clone()
    }

    /// The program, just started, with a server that answers like this.
    fn start<F: FnMut(Ask, i64) -> Reply + Send + 'static>(&self, folder: &Folder, mut server: F) -> Rounds<impl Wire + use<F>> {
        let world = self.clone();
        let server = Server(move |ask, _: &dyn Fn() -> bool| {
            let now = world.now();
            world.tried.lock().unwrap().push(now);
            let reply = server(ask, now);
            if !matches!(reply, Err(Nothing::Unsent(_))) {
                world.asked.lock().unwrap().push(now);
            }
            reply
        });
        Rounds::new(KP, &folder.path(), server)
    }
}

/// A server that has what is asked for.
fn well(ask: Ask, now: i64) -> Reply {
    Ok(gfz(ask, now))
}

/// What is on the disk.
fn on_disk(folder: &Folder) -> (i64, i64, i64, u32, u32) {
    let file = std::fs::read(folder.file()).unwrap();
    let Kept { asked, again, answered, failures, refusals, .. } = kept(&file, "kp").unwrap();
    (asked, again, answered, failures, refusals)
}

/// How often it was asked on each day.
fn by_day(asked: &[i64]) -> BTreeMap<i64, usize> {
    asked.iter().fold(BTreeMap::new(), |mut days, time| {
        *days.entry(time.div_euclid(DAY)).or_default() += 1;
        days
    })
}

fn gaps(asked: &[i64]) -> Vec<i64> {
    asked.windows(2).map(|two| two[1] - two[0]).collect()
}

/// It is asked when there can be a new number, that is eight times a day, and what is shown is what the
/// server has.
#[test]
fn e2e_a_year_has_at_most_24_questions_a_day() {
    let (folder, world, mut r) = (Folder::new(), World::at(CHRISTMAS + 7), Random(4));
    let mut rounds = world.start(&folder, well);
    while world.now() < CHRISTMAS + 366 * DAY {
        world.chance_is(r.next());
        let wait = rounds.round(&world).expect("there is always a next time");
        // Between two rounds, what is shown is an interval that is over, and not long.
        for _ in 0..3 {
            let moment = world.now() + r.below(u64::from(wait)) as i64;
            let kp = rounds.told().kp(moment).expect("a number is there all the time");
            assert_eq!(kp.thirds, thirds(kp.begins));
            let age = moment - kp.begins;
            assert!((3 * HOUR + 10 * MINUTE..7 * HOUR + 15 * MINUTE).contains(&age), "{age} s old");
        }
        world.pass(i64::from(wait));
    }
    let asked = world.asked();
    let days = by_day(&asked);
    assert!(days.values().skip(1).all(|n| *n == 8), "{days:?}");
    // Chance spreads them over 45 minutes, which begin a quarter of an hour after each interval.
    let mut late = [0; 45];
    for time in &asked[2..] {
        let after = time % (3 * HOUR) - 15 * MINUTE;
        assert!((0..45 * MINUTE).contains(&after), "{after} s");
        late[(after / MINUTE) as usize] += 1;
    }
    assert!(late.iter().all(|n| *n > 30), "{late:?}");
    let told = rounds.told();
    let all = asked.len() as u32;
    assert_eq!((told.asked, told.answers, told.failed, told.refused, told.unsent), (all, all, 0, 0, 0));
    assert_eq!((told.sent, &told.wrong), (u64::from(told.asked) * 151, &None));
}

/// The first real answer had a number for three hours that were not over. So a server may always have a first number early, and
/// a better one when the three hours are over; or only sometimes. That makes no difference to how often it is asked:
/// eight times a day, and less often than one that is late.
#[test]
fn e2e_a_number_that_is_early_is_asked_for_again_when_its_hours_are_over() {
    // How long after the beginning of its interval a server has a number, and how old what is shown may be at most, from the
    // beginning of its interval on. The next question comes an hour after an interval is over at the latest. Until then
    // the one before is on show, or, if the server had none for the hours that were running then, the one before that.
    // (Whoever starts just before a number is there waits for an hour, which can make it 7:15: that is in the test above.)
    type Early = fn(i64) -> i64;
    const ON_TIME: i64 = 3 * HOUR + 10 * MINUTE;
    let kinds: [(&str, Early, i64); 5] = [
        ("on time", |_| ON_TIME, 7 * HOUR),
        ("at once", |_| 0, 4 * HOUR),
        ("after ten minutes", |_| 10 * MINUTE, 4 * HOUR),
        ("after two hours", |_| 2 * HOUR, 7 * HOUR),
        ("now and then", |begins| [0, 10 * MINUTE, 40 * MINUTE, 2 * HOUR, ON_TIME][(Random(!begins as u64).below(5)) as usize], 7 * HOUR),
    ];
    // How often it is asked in a year.
    let year = |name: &str, early: Early, oldest: i64| {
        let (folder, world, mut r) = (Folder::new(), World::at(CHRISTMAS + 20 * MINUTE), Random(5));
        let mut rounds = world.start(&folder, move |ask, now| Ok(gfz_early(ask, now, early(now.div_euclid(3 * HOUR) * 3 * HOUR))));
        let (mut seen, mut early) = (0, 0);
        while world.now() < CHRISTMAS + 366 * DAY {
            world.chance_is(r.next());
            let wait = rounds.round(&world).expect("there is always a next time");
            for _ in 0..3 {
                let moment = world.now() + r.below(u64::from(wait)) as i64;
                let kp = rounds.told().kp(moment).expect("a number is there all the time");
                let age = moment - kp.begins;
                assert!((0..oldest).contains(&age), "{name}: {age} s old");
                seen = seen.max(age);
                // What was said first is on show for an hour at most after there is something better.
                if kp.thirds == first_thirds(kp.begins) {
                    early += 1;
                    assert!(age < 4 * HOUR, "{name}: what was said first is {age} s old");
                } else {
                    assert_eq!(kp.thirds, thirds(kp.begins), "{name}");
                }
            }
            world.pass(i64::from(wait));
        }
        // (So these limits are not far from what happens.)
        assert!(seen > oldest - 5 * MINUTE, "{name}: never older than {seen} s");
        assert_eq!(early > 0, !["on time", "after two hours"].contains(&name), "{name}");
        let asked = world.asked();
        assert!(by_day(&asked).values().skip(1).all(|n| *n == 8), "{name}: {:?}", by_day(&asked));
        assert!(asked[2..].iter().all(|time| (15 * MINUTE..HOUR).contains(&(time % (3 * HOUR)))), "{name}");
        assert_eq!((rounds.told().failed, rounds.told().refused), (0, 0), "{name}");
        asked.len()
    };
    let asked = kinds.map(|(name, early, oldest)| year(name, early, oldest));
    assert!(asked.iter().all(|n| *n <= asked[0]), "none is asked more often than the one that is on time: {asked:?}");
    // One that is late is asked for more often, as it was before.
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 20 * MINUTE));
    let mut rounds = world.start(&folder, |ask, now| Ok(gfz_late(ask, now, HOUR)));
    while world.now() < CHRISTMAS + 366 * DAY {
        world.pass(i64::from(rounds.round(&world).unwrap()));
    }
    assert!(world.asked().len() > asked[0], "{} and {asked:?}", world.asked().len());
}

/// A number that is not there when it could be is asked for once an hour, until it is, or until the day
/// has no more questions.
#[test]
fn e2e_a_number_that_is_late_is_asked_for_every_hour() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 4 * HOUR));
    let mut rounds = world.start(&folder, |ask, now| Ok(gfz_late(ask, now, 100 * MINUTE)));
    let mut minutes = Vec::new();
    while world.now() < CHRISTMAS + 11 * HOUR {
        let before = world.asked().len();
        let wait = rounds.round(&world).unwrap();
        if world.asked().len() > before {
            minutes.push((world.now() - CHRISTMAS) / MINUTE);
        }
        world.pass(i64::from(wait));
    }
    // The number for 0 to 3 comes at 4:50, and the one for 3 to 6 at 7:50.
    assert_eq!(minutes, [4 * 60, 5 * 60, 6 * 60 + 15, 7 * 60 + 15, 8 * 60 + 15, 9 * 60 + 15, 10 * 60 + 15]);
    // It stands still for ever.
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 4 * HOUR));
    let mut rounds = world.start(&folder, |ask, now| Ok(gfz(ask, now.div_euclid(DAY) * DAY)));
    while world.now() < CHRISTMAS + 10 * DAY {
        world.pass(i64::from(rounds.round(&world).unwrap()));
    }
    let days = by_day(&world.asked());
    assert_eq!(most_in_24_hours(&world.asked()), 23, "{days:?}");
    assert!(days.values().skip(2).all(|n| *n <= 13), "{days:?}");
}

/// Whoever starts the program again and again asks no more often than somebody who leaves it on, whatever
/// the server says, and also if it ends each time in the middle of asking.
#[test]
fn e2e_starting_again_and_again_asks_nobody_again() {
    type Answers = fn(Ask, i64) -> Reply;
    let cases: [(&str, Answers, bool, &[i64]); 6] = [
        ("all is well", well, true, &[0, 75]),
        ("it ends while it asks", well, false, &[0, 15, 45, 105]),
        ("nobody is there", |_, _| Err(NOBODY), true, &[0, 15, 45, 105]),
        ("there is no connection", |_, _| Err(OFFLINE), true, &[0, 60]),
        ("nothing that can be read", |_, _| Ok(answer(200, "<html>")), true, &[0]),
        ("nothing at all", |_, _| Ok(vec![]), true, &[0, 15, 45, 105]),
    ];
    for (name, server, wanted, right) in cases {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 5 * HOUR));
        // (It is the server that ends it. This once was so from the beginning, and somebody was asked all the same: that was wrong. Who is not
        // wanted before the question is written down asks nobody, as the next test says.)
        let unwanted = world.unwanted.clone();
        let server = move |ask, now| {
            unwanted.store(!wanted, Ordering::Relaxed);
            server(ask, now)
        };
        // Every 36 seconds, for two hours.
        for _ in 0..200 {
            world.unwanted.store(false, Ordering::Relaxed);
            world.start(&folder, server.clone()).round(&world);
            world.pass(36);
        }
        let minutes: Vec<i64> = world.tried().iter().map(|time| (time - CHRISTMAS - 5 * HOUR) / MINUTE).collect();
        assert_eq!(minutes, right, "{name}");
    }
}

/// The world, in which nobody wants to know any more once the disk was used so many times: to look at a file, to lock one, or to write one.
struct Leaves<'a>(&'a World, AtomicU32);

impl Leaves<'_> {
    fn after<T>(&self, done: T) -> T {
        if self.1.fetch_sub(1, Ordering::Relaxed) == 1 {
            self.0.unwanted.store(true, Ordering::Relaxed);
        }
        done
    }
}

impl Around for Leaves<'_> {
    fn now(&self) -> i64 {
        self.0.now()
    }
    fn steady(&self) -> u64 {
        self.0.steady()
    }
    fn chance(&self) -> u32 {
        self.0.chance()
    }
    fn wanted(&self) -> bool {
        self.0.wanted()
    }
    fn tell(&self, told: &Told) {
        self.0.tell(told);
    }
    fn read(&self, file: &atlas_sys::Path, most: usize) -> Result<Vec<u8>, atlas_sys::Error> {
        self.after(self.0.read(file, most))
    }
    fn replace(&self, file: &atlas_sys::Path, bytes: &[u8]) -> Result<(), atlas_sys::Error> {
        self.after(self.0.replace(file, bytes))
    }
    fn alone(&self, lock: &atlas_sys::Path) -> Result<Option<(impl Sized, bool)>, atlas_sys::Error> {
        self.after(self.0.alone(lock))
    }
}

/// Somebody switches it off when the thread is about to ask. Then nobody is asked, nothing is written down, and nothing of the day is used
/// up: before it has begun, and after each look at the disk. Only once it is being written down is it too late for that. But the one who carries
/// the question is told that nobody wants to know any more, and so nobody is even looked for (`atlas_sys` has tests for that).
#[test]
fn e2e_who_does_not_want_to_know_any_more_asks_nobody() {
    const LOOKS: [&str; 4] = ["before it begins", "at the first look at the disk", "when it has the lock", "at the second look"];
    for was_asked in [false, true] {
        for uses in 0..=LOOKS.len() as u32 {
            let name = format!("{}, {was_asked}", LOOKS.get(uses as usize).unwrap_or(&"while it is written down"));
            let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
            if was_asked {
                let wait = world.start(&folder, well).round(&world).expect("there is always a next time");
                world.pass(i64::from(wait));
            }
            let there = || std::fs::read(folder.file()).ok();
            let (before, tried) = (there(), world.tried().len());
            // Whoever carries the question asks this first of all.
            let mut rounds = Rounds::new(
                KP,
                &folder.path(),
                Server({
                    let world = world.clone();
                    move |_, wanted: &dyn Fn() -> bool| {
                        assert!(!wanted(), "somebody is looked for");
                        world.tried.lock().unwrap().push(world.now());
                        Err(Nothing::Unsent("nobody wants to know any more"))
                    }
                }),
            );
            world.unwanted.store(uses == 0, Ordering::Relaxed);
            let leaves = Leaves(&world, AtomicU32::new(uses));
            assert_eq!((rounds.round(&leaves), uses == 0 && leaves.1.load(Ordering::Relaxed) != 0), (None, false), "{name}");
            let is_too_late = uses as usize == LOOKS.len();
            assert_eq!((world.tried().len() - tried, there() != before), (usize::from(is_too_late), is_too_late), "{name}");
            if is_too_late {
                let (asked, again, _, failures, _) = on_disk(&folder);
                assert_eq!((asked, again, failures), (world.now(), world.now() + 15 * MINUTE, 1), "{name}");
            } else if was_asked {
                // Switched on again it is as if nothing had been.
                world.unwanted.store(false, Ordering::Relaxed);
                world.start(&folder, well).round(&world);
                assert_eq!(world.tried().len(), tried + 1, "{name}");
            }
        }
    }
}

/// What the last start has brought is there at once, and it says how old it is.
#[test]
fn e2e_what_was_kept_is_shown_without_asking() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 5 * HOUR));
    world.start(&folder, well).round(&world);
    let kept = std::fs::read(folder.file()).unwrap();
    for (minutes, right) in [(30, Some(CHRISTMAS)), (4 * 60 - 1, Some(CHRISTMAS)), (7 * 60, None)] {
        world.set(CHRISTMAS + 5 * HOUR + minutes * MINUTE);
        std::fs::write(folder.file(), &kept).unwrap();
        world.told.lock().unwrap().clear();
        let mut rounds = world.start(&folder, |_, _| Err(NOBODY));
        rounds.round(&world);
        assert_eq!(rounds.told().kp(world.now()).map(|kp| kp.begins), right, "after {minutes} minutes");
        // It was told before anybody was asked, for that may take a while.
        let told = world.told.lock().unwrap().clone();
        let line = rounds.told().line(KP, world.now());
        if minutes == 30 {
            assert_eq!(line, "asked 0, answered 0, failed 0, refused 0, not sent 0, 0 bytes out, 0 in; the last answer is of 0:30 h ago");
            assert_eq!((world.asked().len(), told.len()), (1, 0));
        } else {
            assert_eq!(told.len(), 1);
            assert_eq!(told[0].kp(world.now()).map(|kp| kp.begins), right);
            let begin = "asked 1, answered 0, failed 0, refused 0, not sent 0, 0 bytes out, 0 in; the last answer is of ";
            let hours = format!("{}:{:02} h ago", minutes / 60, minutes % 60);
            assert_eq!(told[0].line(KP, world.now()), format!("{begin}{hours}; kp.gfz.de: it has not answered yet"));
            let begin = "asked 1, answered 0, failed 1, refused 0, not sent 0, 151 bytes out, 0 in; the last answer is of ";
            assert_eq!(line, format!("{begin}{hours}; kp.gfz.de: nobody answers"));
        }
    }
}

/// How long it waits after each kind of answer, minutes after the first question.
#[test]
fn e2e_who_does_not_answer_is_asked_less_and_less() {
    let no_time = |status: u16, seconds: &str| format!("HTTP/1.1 {status} Later\r\nRetry-After: {seconds}\r\n\r\n").into_bytes();
    let six = 6 * 60;
    let day = 24 * 60;
    let date = "Thu, 24 Dec 2026 00:01:00 GMT";
    let refused: &[i64] = &[six, 2 * six, day, 2 * day, 4 * day, 8 * day, 16 * day, 30 * day, 30 * day, 30 * day];
    // Its pieces have a byte each, so that all that there is room for looks like an answer that was cut.
    let pieces = [b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(), b"1\r\n \r\n".repeat(4000), b"0\r\n\r\n".to_vec()];
    let cases: [(&str, Vec<u8>, &[i64]); 14] = [
        ("cut", b"HTTP/1.1 200 OK\r\nContent-Length: 700\r\n\r\n{".to_vec(), &[15, 30, 60, 120, 240, six, six, six]),
        ("broken", answer(500, "oh"), &[15, 30, 60, 120, 240, six, six]),
        ("no time", answer(503, ""), &[15, 30, 60, 120, 240, six, six]),
        ("no time for two hours", no_time(503, "7200"), &[120, 120, 120, 120, 240, six]),
        ("no time for a moment", no_time(429, "1"), &[15, 30, 60, 120, 240, six]),
        ("no time for a year", no_time(429, "31536000"), &[day, day]),
        ("no time for ever", no_time(429, "99999999999999999999999999"), &[day, day]),
        ("no time until a date", no_time(429, date), &[day, day]),
        // These will be the same in a minute.
        ("somewhere else", b"HTTP/1.1 301 Moved\r\nLocation: https://a.test/\r\nRetry-After: 60\r\n\r\n".to_vec(), refused),
        ("nowhere", answer(404, ""), refused),
        ("another language", answer(200, "<html>"), refused),
        ("too much", answer(200, &" ".repeat(5000)), refused),
        ("much too much", answer(200, &" ".repeat(50_000)), refused),
        ("too much for what is in it", pieces.concat(), refused),
    ];
    for (name, sent, right) in cases {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
        // Each time it is started anew: how long it waits is on the disk.
        while world.asked().len() <= right.len() {
            let sent = sent.clone();
            let mut rounds = world.start(&folder, move |_, _| Ok(sent.clone()));
            let before = world.asked().len();
            let wait = i64::from(rounds.round(&world).expect("it goes on"));
            if world.asked().len() > before {
                assert!(rounds.told().wrong.is_some() && rounds.told().answers == 0, "{name}");
            }
            // Not even a second before the time is over.
            if wait > 0 {
                world.pass(wait - 1);
                let asked = world.asked().len();
                world.start(&folder, |_, _| panic!("asked too early")).round(&world);
                assert_eq!(world.asked().len(), asked, "{name}");
                world.pass(1);
            }
        }
        let minutes: Vec<i64> = gaps(&world.asked()).iter().map(|gap| gap / MINUTE).collect();
        assert_eq!(minutes, right, "{name}");
    }
}

/// One good answer, and all is forgotten that was wrong before.
#[test]
fn e2e_after_a_good_answer_the_waits_begin_anew() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    let sent = Arc::new(Mutex::new(0));
    let mut rounds = world.start(&folder, {
        let sent = sent.clone();
        move |ask, now| match &*sent.lock().unwrap() {
            0 => Ok(gfz(ask, now)),
            500 => Err(NOBODY),
            status => Ok(answer(*status, "")),
        }
    });
    let mut say = |status: u16| {
        *sent.lock().unwrap() = status;
        let before = world.asked().len();
        while world.asked().len() == before {
            world.pass(i64::from(rounds.round(&world).unwrap()));
        }
        let (asked, again, _, failures, refusals) = on_disk(&folder);
        ((again - asked) / MINUTE, failures, refusals)
    };
    assert_eq!([say(404), say(404), say(500), say(500)], [(360, 0, 1), (720, 0, 2), (15, 1, 2), (30, 2, 2)]);
    // Whoever refuses has answered.
    assert_eq!([say(404), say(500)], [(1440, 0, 3), (15, 1, 3)]);
    let (_, failures, refusals) = say(0);
    assert_eq!((failures, refusals), (0, 0));
    assert_eq!([say(500), say(404), say(404)], [(15, 1, 0), (360, 0, 1), (720, 0, 2)]);
}

/// What a server wants counts from when it said so, and what comes too late is no answer.
#[test]
fn e2e_an_answer_takes_time_and_not_too_much() {
    let slowly = |seconds: i64, status: u16| {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
        let clock = world.clone();
        let mut rounds = world.start(&folder, move |ask, now| {
            clock.pass(seconds);
            if status == 200 { Ok(gfz(ask, now)) } else { Ok(b"HTTP/1.1 503 No\r\nRetry-After: 7200\r\n\r\n".to_vec()) }
        });
        rounds.round(&world);
        let (asked, again, answered, failures, _) = on_disk(&folder);
        assert_eq!(asked, CHRISTMAS);
        ((again - asked), answered, failures, rounds.told().wrong.clone())
    };
    let late = Some("it took too long".to_string());
    assert_eq!(slowly(20, 503), (7220, 0, 1, Some("the answer is 503".to_string())));
    // (At midnight there is no number yet for the three hours before it, so it is asked for an hour later.)
    assert_eq!(slowly(30, 200), (3630, CHRISTMAS, 0, None));
    // Whatever it brought: whoever carries it had to end before.
    assert_eq!(slowly(31, 200), (930, 0, 1, late.clone()));
    assert_eq!(slowly(100_000, 200), (930, 0, 1, late));
    // Somebody set the clock meanwhile, and nobody waits for days because of it.
    for set in [CHRISTMAS - DAY, CHRISTMAS + 400 * DAY] {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
        let clock = world.clone();
        let mut rounds = world.start(&folder, move |_, _| {
            clock.set(set);
            Ok(answer(503, ""))
        });
        rounds.round(&world);
        let (asked, again, ..) = on_disk(&folder);
        assert!(asked == CHRISTMAS && (900..=930).contains(&(again - asked)), "{asked} {again}");
    }
}

/// Without a connection it tries again after an hour, not later and later: the server knows nothing of it, and it is not counted as if
/// the server had failed. But each time counts for the day, as if somebody had been asked.
///
/// (This once demanded that nothing of it counts, and that it is tried every quarter of an hour. That was a promise which did not hold: a
/// connection said that nobody was reached when the server had the question, and then there was no end to how often it was asked. And
/// whoever tries looks up the server's name each time.)
#[test]
fn e2e_a_machine_without_a_connection_is_no_server_that_fails() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    let on = Arc::new(AtomicU32::new(0));
    let mut rounds = world.start(&folder, {
        let on = on.clone();
        move |ask, now| match on.load(Ordering::Relaxed) {
            0 => Err(OFFLINE),
            1 => Err(NOBODY),
            _ => Ok(gfz(ask, now)),
        }
    });
    while world.now() < CHRISTMAS + 3 * DAY {
        world.pass(i64::from(rounds.round(&world).unwrap()));
    }
    // Every hour for 22 hours. Then the day is used up, and what comes back of it is enough for once every two hours.
    let tried = world.tried();
    let between = gaps(&tried);
    assert!(between[..22].iter().all(|gap| *gap == HOUR) && between[22..].iter().all(|gap| *gap == 2 * HOUR), "{between:?}");
    assert!(most_in_24_hours(&tried) == 23 && world.asked().is_empty(), "{}", most_in_24_hours(&tried));
    let (told, times) = (rounds.told(), tried.len() as u32);
    assert_eq!((told.unsent, told.asked, told.failed, told.sent), (times, times, 0, 0));
    assert_eq!(told.wrong.as_deref(), Some("there is no connection"));
    world.pass(CHRISTMAS + 5 * DAY - world.now());
    // The first time that the server fails is the first one, however often there was no connection before.
    on.store(1, Ordering::Relaxed);
    assert_eq!(rounds.round(&world), Some(900));
    world.pass(900);
    on.store(2, Ordering::Relaxed);
    assert_eq!(rounds.round(&world), Some(3 * 3600));
    assert!(rounds.told().kp(world.now()).is_some());
}

/// A server that has no number at all, or that answers for another day, does not take away the ones that
/// are there.
#[test]
fn e2e_an_answer_to_something_else_changes_nothing() {
    let begin = CHRISTMAS + 3 * DAY;
    let (folder, world) = (Folder::new(), World::at(begin + 5 * HOUR));
    let wrong: [fn(Ask, i64) -> Reply; 3] = [
        |ask, now| Ok(gfz_late(ask, now, 10 * DAY)),
        |_, now| Ok(gfz(Ask::kp(now - DAY).unwrap(), now - DAY)),
        |_, _| Ok(answer(200, r#"{"datetime":["2026-12-23T03:00:00Z"],"Kp":[1]}"#)),
    ];
    world.start(&folder, well).round(&world);
    let shown = Some(begin);
    for (n, server) in wrong.into_iter().enumerate() {
        world.pass(i64::from(world.start(&folder, |_, _| panic!("asked too early")).round(&world).unwrap()));
        let mut rounds = world.start(&folder, server);
        rounds.round(&world);
        let told = rounds.told();
        assert_eq!((told.answers, told.failed + told.refused), (0, 1), "{n}: {:?}", told.wrong);
        assert_eq!(told.kp(world.now()).map(|kp| kp.begins), shown, "{n}");
        // Nor on the disk.
        let (_, _, answered, ..) = on_disk(&folder);
        assert_eq!(answered, begin + 5 * HOUR, "{n}");
        assert_eq!(world.start(&folder, |_, _| panic!("asked too early")).told(), &Told::default());
        assert!(told.wrong.as_deref().is_some_and(|wrong| wrong.contains("day") || wrong.contains("number")), "{n}: {:?}", told.wrong);
    }
}

/// A server that does whatever it likes, a program that ends and starts at any time, and that runs twice:
/// never is somebody asked more than 24 times in 24 hours, nor sooner than after a quarter of an hour, and
/// what is shown is what somebody has sent.
#[test]
fn e2e_whatever_happens_nobody_is_asked_too_often() {
    let (folder, world, mut r) = (Folder::new(), World::at(CHRISTMAS), Random(24));
    let server = |seed: u64| {
        let mut r = Random(seed);
        move |ask, now| {
            let mut good = gfz_late(ask, now, r.below(3) as i64 * HOUR);
            match r.below(12) {
                0 => Err(NOBODY),
                1 => Ok(answer(500 + r.below(99) as u16, "")),
                2 => Ok(format!("HTTP/1.1 429 No\r\nRetry-After: {}\r\n\r\n", r.below(40_000)).into_bytes()),
                3 => {
                    good.truncate(r.below(good.len() as u64) as usize);
                    Ok(good)
                }
                4 if r.below(8) == 0 => Ok(vec![b'x'; 100_000]),
                5 => Err(OFFLINE),
                _ => Ok(good),
            }
        }
    };
    let mut both = [world.start(&folder, server(1)), world.start(&folder, server(2))];
    let mut next = [world.now(); 2];
    let mut shown = 0;
    while world.now() < CHRISTMAS + 100 * DAY {
        let which = usize::from(next[1] < next[0]);
        world.pass((next[which] - world.now()).max(0));
        world.chance_is(r.next());
        let wait = both[which].round(&world).expect("it goes on");
        if let Some(kp) = both[which].told().kp(world.now()) {
            assert_eq!(kp.thirds, thirds(kp.begins));
            shown += 1;
        }
        // It looks at the clock every five minutes. (And it ends now and then.)
        next[which] = world.now() + i64::from(wait.clamp(1, 300));
        if r.below(2000) == 0 {
            both[which] = world.start(&folder, server(r.next()));
        }
    }
    let asked = world.asked();
    let most = most_in_24_hours(&asked);
    assert!(most <= 24 && most_in_24_hours(&world.tried()) <= 24, "{most} in 24 hours");
    let tried = gaps(&world.tried());
    assert!(tried.iter().all(|gap| *gap >= 15 * MINUTE), "{:?}", tried.iter().min());
    println!("{} questions in 100 days, {most} in 24 hours at most, and {shown} times there was a number to show", asked.len());
    assert!(asked.len() > 700 && shown > 30_000, "{} {shown}", asked.len());
}

/// What a server says to one question after the other, again and again: L is an answer that is too old, so that it is asked again after
/// an hour, B none, R that this is not the place, and with O nobody was reached.
fn in_turn(what: &'static str) -> impl FnMut(Ask, i64) -> Reply + Send + 'static {
    let mut next = what.bytes().cycle();
    move |ask, now| match next.next() {
        Some(b'L') => Ok(gfz(ask, now.div_euclid(DAY) * DAY)),
        Some(b'B') => Err(NOBODY),
        Some(b'R') => Ok(answer(404, "")),
        _ => Err(OFFLINE),
    }
}

/// Whatever is said of an attempt, it counts: also that nobody was reached. Whoever says so can be wrong, and it makes no difference.
#[test]
fn e2e_nobody_tries_more_than_24_times_a_day() {
    // (With the third one an attempt that did not count would make it 32: there are 15 minutes after B, and an hour after the others.)
    for what in ["O", "LOO", "LBO", "OOOOOOOOOOOOOOOOOOOOLLLLLLLLLLLLLLLLLLLL"] {
        let (folder, world, mut r) = (Folder::new(), World::at(CHRISTMAS), Random(9));
        let mut rounds = world.start(&folder, in_turn(what));
        while world.now() < CHRISTMAS + 20 * DAY {
            // (Late by a minute at most, or it would be fewer because of that.)
            world.chance_is(r.next() >> 38);
            world.pass(i64::from(rounds.round(&world).unwrap()));
        }
        let most = most_in_24_hours(&world.tried());
        assert!((23..=24).contains(&most), "{what}: {most} times in 24 hours");
        assert_eq!(rounds.told().sent, world.asked().len() as u64 * 151, "{what}");
    }
}

/// Each attempt takes two hours of the day, whatever comes of it: this is what all limits rest on.
#[test]
fn e2e_whatever_comes_of_it_an_attempt_takes_its_part_of_the_day() {
    for what in ["L", "B", "R", "O"] {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
        let mut rounds = world.start(&folder, in_turn(what));
        for times in 1..4 {
            while world.tried().len() < times {
                world.pass(i64::from(rounds.round(&world).unwrap()));
            }
            let file = std::fs::read(folder.file()).unwrap();
            let there = kept(&file, "kp").unwrap();
            // (What comes back as time goes by is less than what was taken, or all of it.)
            let asked = world.tried();
            let used = asked.iter().fold(0, |used: i64, time| used.max(*time) + 2 * HOUR);
            assert_eq!((there.asked, there.used), (asked[times - 1], used), "{what}, {times}");
        }
    }
}

/// A connection that comes and goes does not make a server that fails a new one: it is asked as seldom as without the gaps.
#[test]
fn e2e_a_gap_in_the_connection_is_no_good_answer() {
    let on_the_fifth_day = |what: &'static str| {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
        let mut rounds = world.start(&folder, in_turn(what));
        while world.now() < CHRISTMAS + 5 * DAY {
            world.pass(i64::from(rounds.round(&world).unwrap()));
        }
        by_day(&world.asked())[&((CHRISTMAS + 4 * DAY) / DAY)]
    };
    assert_eq!(on_the_fifth_day("B"), 4);
    assert!(on_the_fifth_day("BO") <= 4, "{}", on_the_fifth_day("BO"));
}

/// While somebody is asked, another copy of the program looks, and by then the clock was set forward by an hour. By what is written down it
/// could ask now. But one at a time does.
#[test]
fn e2e_one_at_a_time_asks_also_if_the_clock_is_set_meanwhile() {
    let (folder, world, later) = (Folder::new(), World::at(CHRISTMAS), World::at(CHRISTMAS + HOUR));
    let mut other = later.start(&folder, |_, _| Err(NOBODY));
    let theirs = later.clone();
    let waits = Arc::new(Mutex::new(None));
    let mut one = world.start(&folder, {
        let waits = waits.clone();
        move |_, _| {
            *waits.lock().unwrap() = Some(other.round(&theirs));
            Err(NOBODY)
        }
    });
    one.round(&world);
    // The other one looks again in five minutes.
    assert_eq!((world.asked().len(), later.asked().len(), *waits.lock().unwrap()), (1, 0, Some(Some(300))));
}

/// Every second time the program ends while it asks, and is started again. What was asked then counts for the day as well, so it has to be
/// written down before: nobody is there to do it after.
#[test]
fn e2e_who_ends_while_it_asks_has_used_up_a_part_of_the_day() {
    let (folder, world, times) = (Folder::new(), World::at(CHRISTMAS), Arc::new(AtomicU32::new(0)));
    let server = {
        let (world, times) = (world.clone(), times.clone());
        move |ask, now: i64| {
            world.unwanted.store(times.fetch_add(1, Ordering::Relaxed) % 2 == 0, Ordering::Relaxed);
            // (The other one hears what is too old, and asks again after an hour.)
            Ok(gfz(ask, now.div_euclid(DAY) * DAY))
        }
    };
    let mut rounds = world.start(&folder, server.clone());
    let mut ended = 0;
    while world.now() < CHRISTMAS + 5 * DAY {
        if let Some(wait) = rounds.round(&world) {
            world.pass(i64::from(wait));
        } else {
            ended += 1;
            world.unwanted.store(false, Ordering::Relaxed);
            rounds = world.start(&folder, server.clone());
        }
    }
    let most = most_in_24_hours(&world.asked());
    assert!((23..=24).contains(&most) && ended > 30, "{most} in 24 hours, and it ended {ended} times");
}

/// Somebody takes away what is on the disk, or spoils it, or puts an old one back, after each time that it was looked at. A program that
/// runs sees it. Then a day has to go by without a question, for others may have asked since.
///
/// (This once demanded that what the program remembers is put back, and that it goes on by that. But if two copies run, one of them
/// may remember less than the other one had written down, and so a question was forgotten: `copies.rs`.)
#[test]
fn e2e_what_happens_to_the_file_brings_no_more_questions() {
    type Spoil = fn(&std::path::Path, &[u8]);
    let spoil: [(&str, Spoil); 4] = [
        ("it is gone", |file, _| std::fs::remove_file(file).unwrap()),
        ("half of it", |file, old| std::fs::write(file, &old[..old.len() / 2]).unwrap()),
        ("much too much", |file, _| std::fs::write(file, [0; 9000]).unwrap()),
        ("an old one", |file, old| std::fs::write(file, old).unwrap()),
    ];
    for (name, spoil) in spoil {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
        let mut rounds = world.start(&folder, |ask, now: i64| Ok(gfz(ask, now.div_euclid(DAY) * DAY)));
        rounds.round(&world);
        let old = std::fs::read(folder.file()).unwrap();
        // The thread looks every five minutes.
        while world.now() < CHRISTMAS + 3 * DAY {
            spoil(&folder.file(), &old);
            world.pass(300);
            rounds.round(&world);
        }
        // (The old one is no old one until somebody was asked again.)
        let times = if name == "an old one" { 2 } else { 1 };
        let wrong = Some("the disk does not keep when somebody was asked");
        assert_eq!((world.asked().len(), rounds.told().wrong.as_deref()), (times, wrong), "{name}");
        // Once it is left alone it goes on, a day later.
        world.pass(DAY - 300);
        rounds.round(&world);
        assert_eq!(world.asked().len(), times, "{name}");
        world.pass(300);
        rounds.round(&world);
        assert_eq!((world.asked().len(), &rounds.told().wrong), (times + 1, &None), "{name}");
    }
}

/// If every second answer fails, nothing else would keep it from asking every quarter of an hour. Midnight
/// is a time like others for the limit.
#[test]
fn e2e_a_day_has_a_limit_of_its_own() {
    for begin in [0, 21 * HOUR] {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS + begin));
        let mut n = 0;
        // Always too old, so that it is asked again after an hour.
        let mut rounds = world.start(&folder, move |ask, now| {
            n += 1;
            if n % 2 == 1 { Err(NOBODY) } else { Ok(gfz(ask, now.div_euclid(DAY) * DAY)) }
        });
        while world.now() < CHRISTMAS + begin + 10 * DAY {
            world.pass(i64::from(rounds.round(&world).unwrap()));
        }
        let asked = world.asked();
        let most = most_in_24_hours(&asked);
        assert!((20..=24).contains(&most), "{most}");
        // And over many days twelve a day.
        assert!((120..=132).contains(&asked.len()), "{}", asked.len());
    }
}

/// Somebody sets the clock: nobody is asked at once because of it, and nobody never again.
#[test]
fn e2e_a_clock_that_goes_back_counts_as_just_asked() {
    // For a moment, as when it is set right: all stays as it was.
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS + DAY));
    world.start(&folder, well).round(&world);
    let (asked, again, ..) = on_disk(&folder);
    for seconds in [-MINUTE, 0, 1] {
        world.set(CHRISTMAS + DAY + seconds);
        assert_eq!(world.start(&folder, well).round(&world), Some((again - world.now()) as u32), "{seconds}");
    }
    assert_eq!((on_disk(&folder).0, on_disk(&folder).1, world.asked().len()), (asked, again, 1));
    world.set(again);
    world.start(&folder, well).round(&world);
    assert_eq!(world.asked().len(), 2);

    // Back and forth, for 100 days by the clock that nobody sets: no more than if nobody had done it.
    let (folder, world, mut r) = (Folder::new(), World::at(CHRISTMAS), Random(40));
    let (mut steady, mut real) = (0, vec![]);
    while steady < 100 * DAY {
        let set = [0, -HOUR, -12 * HOUR, -3 * DAY, 2 * HOUR, 5 * DAY][r.below(6) as usize];
        world.set((CHRISTMAS + 10 * DAY + steady + set).max(CHRISTMAS));
        let before = world.asked().len();
        world.start(&folder, |_, _| Err(NOBODY)).round(&world);
        real.extend((before..world.asked().len()).map(|_| steady));
        steady += 1 + r.below(2 * HOUR as u64) as i64;
    }
    assert!(most_in_24_hours(&real) <= 24 && real.len() > 100, "{} {}", most_in_24_hours(&real), real.len());

    // It was wrong by 40 years, or by three days, when somebody was asked. For a day nobody can say which time
    // is the right one.
    for wrong in [40 * 365 * DAY, 3 * DAY] {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS + DAY + wrong));
        let mut rounds = world.start(&folder, well);
        rounds.round(&world);
        // (Nobody looks at anything for a quarter of an hour after a question.)
        world.pass(900);
        world.set(CHRISTMAS + DAY);
        for again in [false, true] {
            // Also for a program that was started after it.
            if again {
                rounds = world.start(&folder, well);
            }
            let wait = rounds.round(&world);
            assert_eq!(wait, Some((DAY - i64::from(again) * HOUR) as u32), "{again}");
            assert_eq!(rounds.told().kp(world.now()), None);
            world.pass(HOUR);
        }
        world.pass(22 * HOUR);
        // Then it counts as just asked,
        assert_eq!((rounds.round(&world), world.asked().len()), (Some(3600), 1));
        world.pass(HOUR - 1);
        assert_eq!((rounds.round(&world), world.asked().len()), (Some(1), 1));
        assert!(rounds.told().answered <= world.now());
        // and goes on.
        world.pass(1);
        assert!(rounds.round(&world).is_some_and(|wait| wait > 3600));
        assert_eq!((world.asked().len(), rounds.told().answered), (2, CHRISTMAS + 2 * DAY + HOUR));
        assert!(rounds.told().kp(world.now()).is_some_and(|kp| kp.thirds == thirds(kp.begins)));
    }

    // One that stands in 1970, or after the last request there is: nobody is asked, and it looks again.
    let (folder, world) = (Folder::new(), World::at(0));
    let mut rounds = world.start(&folder, well);
    world.chance_is(u64::MAX);
    for now in [i64::MIN, -1, 0, CHRISTMAS - 1, CHRISTMAS + 100 * 366 * DAY, i64::MAX] {
        world.set(now);
        assert_eq!(rounds.round(&world), Some(300), "{now}");
        assert_eq!(rounds.told().wrong.as_deref(), Some("the clock cannot be right"));
    }
    assert!(world.asked().is_empty() && !folder.file().exists());
    world.set(CHRISTMAS);
    rounds.round(&world);
    assert_eq!((world.asked().len(), &rounds.told().wrong), (1, &None));
    // It is wrong once more, and right again before anybody has to be asked.
    world.set(0);
    rounds.round(&world);
    assert_eq!(rounds.told().wrong.as_deref(), Some("the clock cannot be right"));
    world.set(CHRISTMAS + 1);
    rounds.round(&world);
    assert_eq!((world.asked().len(), &rounds.told().wrong), (1, &None));
}

/// Somebody sets the clock forward by a year, again and again. Each time what the disk says is over, and there
/// is a quarter of an hour between two questions even so, by the clock that nobody can set.
#[test]
fn e2e_a_clock_that_goes_forward_makes_nobody_ask_twice() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    let steady = world.clone();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let mut rounds = world.start(&folder, {
        let asked = asked.clone();
        move |ask, now| {
            asked.lock().unwrap().push(steady.steady() as i64 / MINUTE);
            if now % 2 == 0 { Ok(gfz(ask, now)) } else { Err(NOBODY) }
        }
    });
    while world.steady() < 3600 {
        // The thread looks every five minutes, or earlier if it is told to.
        let wait = rounds.round(&world).unwrap().min(300);
        world.pass(i64::from(wait));
        world.set(world.now() + 366 * DAY + 1);
    }
    assert_eq!(*asked.lock().unwrap(), [0, 15, 30, 45]);
}

/// The program runs twice. What one of them has brought the other one shows, and does not ask for it.
#[test]
fn e2e_two_copies_of_the_program_share_what_they_know() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    let mut unlucky = world.start(&folder, |_, _| Err(NOBODY));
    let mut lucky = world.start(&folder, well);
    assert_eq!(unlucky.round(&world), Some(900));
    assert_eq!(unlucky.told().wrong.as_deref(), Some("nobody answers"));
    // The other one waits as well: that nobody answered is on the disk.
    world.set(CHRISTMAS + MINUTE);
    assert_eq!(lucky.round(&world), Some(14 * 60));
    world.set(CHRISTMAS + 15 * MINUTE);
    assert_eq!(lucky.round(&world), Some(3 * 3600));
    world.set(CHRISTMAS + 16 * MINUTE);
    assert_eq!(unlucky.round(&world), Some(3 * 3600 - 60));
    assert_eq!(world.asked().len(), 2);
    let (one, other) = (unlucky.told(), lucky.told());
    assert!(one.kp(world.now()).is_some() && one.kp(world.now()) == other.kp(world.now()));
    assert_eq!((one.answered, &one.wrong, one.asked, one.answers), (other.answered, &None, 1, 0));
}

/// Many copies, at the same moment: one of them asks, and the others do not wait for it.
///
/// (Somebody was asked before. That was not so once. But if all of them start for the first time, one may make the file that is locked
/// and another one lock it, and to that one it looks as if what was kept were gone: that is in the test after this one.)
#[test]
fn e2e_of_copies_that_look_at_once_one_asks() {
    let (at_once, most_at_once) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let mut looked_again = 0;
    for round in 0..100 {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 5 * HOUR));
        world.pass(i64::from(world.start(&folder, well).round(&world).unwrap()));
        let start = Barrier::new(6);
        let waits: Vec<Option<u32>> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..6)
                .map(|_| {
                    let (at_once, most_at_once) = (at_once.clone(), most_at_once.clone());
                    let mut rounds = world.start(&folder, move |ask, now| {
                        most_at_once.fetch_max(at_once.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_micros(300));
                        at_once.fetch_sub(1, Ordering::SeqCst);
                        Ok(gfz(ask, now))
                    });
                    let (start, world) = (&start, &world);
                    scope.spawn(move || {
                        start.wait();
                        rounds.round(world)
                    })
                })
                .collect();
            all.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        assert_eq!(world.asked().len(), 2, "round {round}");
        // Whoever came while it was asked looks again soon, or has read that it was asked just now, and
        // whoever came later knows the answer already.
        assert!(waits.iter().all(|wait| [Some(300), Some(900), Some(3 * 3600)].contains(wait)), "{waits:?}");
        looked_again += waits.iter().filter(|wait| **wait == Some(300)).count();
    }
    assert_eq!(most_at_once.load(Ordering::SeqCst), 1);
    assert!(looked_again > 0, "never did two look at once");
}

/// The first two starts of all, at the same moment: one of them asks, or none does, and then a day goes by. Never both.
#[test]
fn e2e_of_two_first_starts_at_once_at_most_one_asks() {
    for round in 0..100 {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
        let start = Barrier::new(2);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                let mut rounds = world.start(&folder, |_, _| Err(NOBODY));
                let (start, world) = (&start, &world);
                scope.spawn(move || {
                    start.wait();
                    rounds.round(world)
                });
            }
        });
        let asked = world.asked().len();
        assert!(asked <= 1, "round {round}");
        let again = if asked == 1 { 15 * MINUTE } else { DAY };
        world.pass(again - 1);
        world.start(&folder, well).round(&world);
        assert_eq!(world.asked().len(), asked, "round {round}");
        world.pass(1);
        world.start(&folder, well).round(&world);
        assert_eq!(world.asked().len(), asked + 1, "round {round}");
    }
}

/// The world, in which something happens while a copy of the program is about to ask: after it has looked at
/// the disk, and before it has the lock. (It asks this clock in between.)
struct Meanwhile<'a>(&'a World, Mutex<Option<Box<dyn FnOnce() + 'a>>>);

impl Around for Meanwhile<'_> {
    fn now(&self) -> i64 {
        self.0.now()
    }
    fn steady(&self) -> u64 {
        if let Some(something) = self.1.lock().unwrap().take() {
            something();
        }
        self.0.steady()
    }
    fn chance(&self) -> u32 {
        self.0.chance()
    }
    fn wanted(&self) -> bool {
        self.0.wanted()
    }
    fn tell(&self, told: &Told) {
        self.0.tell(told);
    }
}

/// Another copy asks and is done between the moment when this one looks at the disk and the one when it has the
/// lock. So with the lock it looks once more.
#[test]
fn e2e_who_comes_just_after_another_one_does_not_ask() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    let (mut slow, mut quick) = (world.start(&folder, well), world.start(&folder, well));
    world.pass(i64::from(slow.round(&world).unwrap()));
    assert_eq!(world.asked().len(), 1);
    let another = || {
        quick.round(&world);
    };
    let meanwhile = Meanwhile(&world, Mutex::new(Some(Box::new(another))));
    let wait = slow.round(&meanwhile);
    assert!(meanwhile.1.lock().unwrap().is_none(), "nothing happened meanwhile");
    drop(meanwhile);
    assert_eq!((world.asked().len(), slow.told().asked, quick.told().asked), (2, 1, 1));
    // It knows at once what the other one has brought.
    let now = world.now();
    assert_eq!((wait, slow.told().answered, slow.told().kp(now)), (quick.round(&world), now, quick.told().kp(now)));
}

/// What is kept is gone when it looks, and there again when it has the lock. (Another copy may just have written it.) So all is well, and
/// nobody writes that a day has to go by.
#[test]
fn e2e_who_finds_it_gone_looks_once_more() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    let mut rounds = world.start(&folder, well);
    let wait = rounds.round(&world);
    let file = std::fs::read(folder.file()).unwrap();
    std::fs::remove_file(folder.file()).unwrap();
    let comes_back = || {
        assert!(!folder.file().exists(), "somebody has written without having the lock");
        std::fs::write(folder.file(), &file).unwrap();
    };
    let meanwhile = Meanwhile(&world, Mutex::new(Some(Box::new(comes_back))));
    assert_eq!((rounds.round(&meanwhile), &rounds.told().wrong), (wait, &None));
    assert_eq!(std::fs::read(folder.file()).unwrap(), file);
}

/// The same world, but the machine sleeps for so many seconds whenever something was written down. (Only the clock on the wall goes on
/// then.)
struct Sleeps<'a>(&'a World, i64);

impl Around for Sleeps<'_> {
    fn now(&self) -> i64 {
        self.0.now()
    }
    fn steady(&self) -> u64 {
        self.0.steady()
    }
    fn chance(&self) -> u32 {
        self.0.chance()
    }
    fn wanted(&self) -> bool {
        self.0.wanted()
    }
    fn tell(&self, told: &Told) {
        self.0.tell(told);
    }
    fn replace(&self, file: &atlas_sys::Path, bytes: &[u8]) -> Result<(), atlas_sys::Error> {
        atlas_sys::replace_file(file, bytes)?;
        self.0.set(self.0.now() + self.1);
        Ok(())
    }
}

/// It is written down that somebody is asked, and then the machine sleeps, before the server is looked for or while it is. Hours later the
/// question does not go out: what is written down is of a time long ago, and the next one would come too early after it. The same if
/// somebody sets the clock meanwhile.
#[test]
fn e2e_who_slept_before_the_question_does_not_ask() {
    for (before, inside, goes_out) in [
        (0, 0, true),
        (30, 0, true),
        (0, 30, true),
        (10, 20, true),
        (31, 0, false),
        (0, 31, false),
        (10, 21, false),
        (5 * HOUR, 0, false),
        (0, 5 * HOUR, false),
        (0, -HOUR, false),
    ] {
        let name = format!("{before} s before, {inside} s inside");
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
        let (there, mut sleeps) = (world.clone(), inside);
        let mut rounds = Rounds::new(
            KP,
            &folder.path(),
            Server(move |ask, wanted: &dyn Fn() -> bool| {
                there.set(there.now() + std::mem::take(&mut sleeps));
                // As the connection does it, right before it sends.
                if !wanted() {
                    return Err(Nothing::Unsent("nobody wants to know any more"));
                }
                there.asked.lock().unwrap().push(there.now());
                well(ask, there.now())
            }),
        );
        let wait = rounds.round(&Sleeps(&world, before));
        assert!(wait.is_some(), "{name}: it never asks again");
        let told = rounds.told();
        assert_eq!((world.asked().len() as u32, told.asked, told.answers, told.unsent), if goes_out { (1, 1, 1, 0) } else { (0, 1, 0, 1) });
        if goes_out {
            continue;
        }
        assert_eq!((told.sent, told.wrong.as_deref()), (0, Some("there was no whole answer in time")), "{name}");
        // It has used up its part of the day all the same.
        let file = std::fs::read(folder.file()).unwrap();
        let there = kept(&file, "kp").unwrap();
        assert_eq!((there.asked, there.used, there.failures), (CHRISTMAS, CHRISTMAS + 2 * HOUR, 0), "{name}");
        // And once it is awake it asks again soon.
        if before + inside > HOUR {
            world.pass(15 * MINUTE);
            rounds.round(&world);
            assert_eq!(world.asked(), [world.now()], "{name}");
        }
    }
}

/// If it cannot be written down that somebody was asked, nobody is.
#[test]
fn e2e_without_a_disk_nobody_is_asked() {
    let folder = Folder::new();
    let missing = Folder(folder.0.join("missing"));
    // What is in the place of the file is a folder, or in that of the one beside it, or of the lock.
    let taken = ["kp.kept", "kp.kept.new", "kp.lock"].map(|name| {
        let folder = Folder::new();
        std::fs::create_dir(folder.0.join(name)).unwrap();
        folder
    });
    for folder in taken.iter().chain([&missing]) {
        let world = World::at(CHRISTMAS);
        let mut rounds = world.start(folder, well);
        for _ in 0..50 {
            assert_eq!(rounds.round(&world), Some(900));
            world.pass(900);
        }
        assert_eq!(world.asked(), [], "{:?}", folder.0);
        assert_eq!(rounds.told().wrong.as_deref(), Some("the disk does not keep when somebody was asked"));
    }
    // Once there is one, it goes on.
    let world = World::at(CHRISTMAS);
    let mut rounds = world.start(&missing, well);
    let wait = rounds.round(&world).unwrap();
    std::fs::create_dir(&missing.0).unwrap();
    world.pass(i64::from(wait));
    rounds.round(&world);
    assert_eq!((world.asked().len(), &rounds.told().wrong), (1, &None));
    // Somebody has put something there that leads elsewhere, or that waits for a reader. It is replaced. (And nobody knows what was
    // there before, so nobody is asked for a day. This once demanded that somebody is asked at once.)
    let hole = Folder::new();
    std::os::unix::fs::symlink("/dev/null", hole.file()).unwrap();
    let world = World::at(CHRISTMAS);
    assert_eq!(world.start(&hole, well).round(&world), Some(900));
    assert!(std::fs::symlink_metadata(hole.file()).unwrap().is_file() && world.asked().is_empty());
    world.pass(DAY);
    world.start(&hole, well).round(&world);
    assert_eq!(world.asked().len(), 1);
}

/// The answer cannot be kept. It is shown all the same, and it is no reason to ask again at once: that
/// somebody was asked is on the disk.
#[test]
fn e2e_what_cannot_be_kept_is_shown_and_not_asked_for_again() {
    let begin = CHRISTMAS + 5 * HOUR;
    let (folder, world) = (Folder::new(), World::at(begin));
    let beside = folder.0.join("kp.kept.new");
    let mut rounds = world.start(&folder, move |ask, now| {
        // From now on nothing can be written.
        let _ = std::fs::create_dir(&beside);
        Ok(gfz(ask, now))
    });
    assert_eq!(rounds.round(&world), Some(900));
    assert!(rounds.told().kp(world.now()).is_some());
    assert_eq!(rounds.told().wrong.as_deref(), Some("the disk does not keep when somebody was asked"));
    assert_eq!(on_disk(&folder), (begin, begin + 900, 0, 1, 0));
    for _ in 0..200 {
        world.pass(MINUTE);
        world.start(&folder, well).round(&world);
        rounds.round(&world);
    }
    assert_eq!(world.asked().len(), 1);
    assert!(rounds.told().kp(world.now()).is_some());
}

/// Half a file, one with a wrong bit, one of somebody else: what is in it is as good as nothing. But it says that somebody was asked, and
/// not when. So a day has to go by, which is written down, and then it goes on.
///
/// (This once demanded that such a file is as good as none at all, and that somebody is asked at once. Whoever damaged it each time had it
/// ask as often as they liked.)
#[test]
fn e2e_a_file_that_is_damaged_is_as_good_as_none() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    world.start(&folder, well).round(&world);
    let good = std::fs::read(folder.file()).unwrap();
    let other = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut file = good.clone();
        change(&mut file);
        file
    };
    let files = [vec![], other(&|file| file.truncate(60)), other(&|file| file[70] ^= 1), other(&|file| file.extend([0; 5000]))];
    for (n, file) in files.iter().enumerate() {
        std::fs::write(folder.file(), file).unwrap();
        let before = world.asked().len();
        let damaged = world.now();
        let mut rounds = world.start(&folder, well);
        assert_eq!((rounds.round(&world), rounds.told().kp(world.now())), (Some(900), None), "file {n}");
        assert_eq!(rounds.told().wrong.as_deref(), Some("the disk does not keep when somebody was asked"));
        // Whoever is started again and again waits no longer because of it.
        for hours in 1..24 {
            world.set(damaged + hours * HOUR);
            assert_eq!(world.start(&folder, well).round(&world), Some(((24 - hours) * HOUR) as u32), "file {n} after {hours}");
        }
        assert_eq!(world.asked().len(), before);
        world.set(damaged + DAY);
        let mut rounds = world.start(&folder, well);
        rounds.round(&world);
        assert!(rounds.told().kp(world.now()).is_some());
        assert_eq!(world.asked().len(), before + 1, "file {n}");
    }
    // A good file with an answer that cannot be read any more, say from an older version: nothing to show,
    // and nobody is asked earlier because of it.
    world.set(CHRISTMAS);
    let (asked, again) = (CHRISTMAS, CHRISTMAS + HOUR);
    let kept = Kept { asked, again, answered: asked, used: asked, answer: b"old", ..Kept::default() };
    std::fs::write(folder.file(), kept.bytes("kp")).unwrap();
    let before = world.asked().len();
    let mut rounds = world.start(&folder, well);
    world.set(CHRISTMAS + MINUTE);
    assert_eq!(rounds.round(&world), Some(59 * 60));
    assert_eq!((world.asked().len(), rounds.told().kp(CHRISTMAS), rounds.told().answered), (before, None, 0));
}

/// The names of the files are made from the names of those who are asked, and only their user may read them.
#[test]
fn e2e_everybody_has_a_file_of_their_own() {
    let mut names: Vec<&str> = Source::ALL.iter().map(|source| source.about().name).collect();
    assert!(names.iter().all(|name| (1..=8).contains(&name.len()) && name.bytes().all(|byte| byte.is_ascii_lowercase())), "{names:?}");
    let all = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), all);
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    world.start(&folder, well).round(&world);
    let mut files: Vec<(String, u32)> = std::fs::read_dir(&folder.0)
        .unwrap()
        .map(|file| file.unwrap())
        .map(|file| {
            let mode = std::os::unix::fs::PermissionsExt::mode(&file.metadata().unwrap().permissions());
            (file.file_name().into_string().unwrap(), mode & 0o777)
        })
        .collect();
    files.sort();
    assert_eq!(files, [("kp.kept".to_string(), 0o600), ("kp.lock".to_string(), 0o600)]);
}

/// What is kept can be read before there is the lock, and not any more once there is. Nobody is asked, and nothing is written over
/// it: the file is whole, and no day has to go by. As soon as it can be read again it goes on.
#[test]
fn e2e_what_cannot_be_read_under_the_lock_stays_as_it_is() {
    use std::os::unix::fs::PermissionsExt;
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    let mut rounds = world.start(&folder, well);
    world.pass(i64::from(rounds.round(&world).unwrap()));
    let mode = |mode: u32| std::fs::set_permissions(folder.file(), std::fs::Permissions::from_mode(mode)).unwrap();
    let whole = std::fs::read(folder.file()).unwrap();
    let meanwhile = Meanwhile(&world, Mutex::new(Some(Box::new(|| mode(0)))));
    let wait = rounds.round(&meanwhile);
    assert!(meanwhile.1.lock().unwrap().is_none(), "nothing happened meanwhile");
    drop(meanwhile);
    mode(0o600);
    assert_eq!((wait, world.asked().len()), (Some(900), 1));
    assert_eq!(std::fs::read(folder.file()).unwrap(), whole, "somebody has written over a file that is whole");
    rounds.round(&world);
    assert_eq!(world.asked().len(), 2);
}
