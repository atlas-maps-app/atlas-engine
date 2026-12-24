//! When somebody is asked, by a clock that the tests set: years go by in seconds.
#![forbid(unsafe_code)]

mod common;

use atlas_live::Rounds;
use common::{CHRISTMAS, DAY, Folder, HOUR, Random, Server, answer, gfz, thirds};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const KP: atlas_ask::Source = atlas_ask::Source::Kp;
const MINUTE: i64 = 60;

/// A clock, and a list of all times at which the server was asked.
#[derive(Clone, Default)]
struct World {
    now: Arc<AtomicI64>,
    asked: Arc<Mutex<Vec<i64>>>,
}

impl World {
    fn at(now: i64) -> Self {
        let world = Self::default();
        world.set(now);
        world
    }
    fn now(&self) -> i64 {
        self.now.load(Ordering::Relaxed)
    }
    fn set(&self, now: i64) {
        self.now.store(now, Ordering::Relaxed);
    }
    fn asked(&self) -> Vec<i64> {
        self.asked.lock().unwrap().clone()
    }

    /// The program, just started, with a server that answers like this.
    fn start<F: FnMut(atlas_ask::Ask, i64) -> Result<Vec<u8>, &'static str> + Send + 'static>(
        &self,
        folder: &Folder,
        mut server: F,
    ) -> Rounds<impl atlas_live::Wire + use<F>> {
        let world = self.clone();
        let server = Server(move |ask, _: &dyn Fn() -> bool| {
            world.asked.lock().unwrap().push(world.now());
            server(ask, world.now())
        });
        Rounds::new(KP, &folder.path(), server)
    }
}

/// A server that has what is asked for.
fn well(ask: atlas_ask::Ask, now: i64) -> Result<Vec<u8>, &'static str> {
    Ok(gfz(ask, now))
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

/// Nobody is asked more than once an hour, and what is shown is what the server has.
#[test]
fn e2e_a_year_has_at_most_24_questions_a_day() {
    let (folder, world, mut r) = (Folder::new(), World::at(CHRISTMAS), Random(4));
    let mut rounds = world.start(&folder, well);
    while world.now() < CHRISTMAS + 366 * DAY {
        let wait = rounds.round(world.now(), r.next() as u32, &|| true).expect("there is always a next time");
        // Between two rounds, what is shown is an interval that is over, and not long.
        for _ in 0..3 {
            let moment = world.now() + r.below(u64::from(wait)) as i64;
            let kp = rounds.told().kp(moment).expect("a number is there all the time");
            assert_eq!(kp.thirds, thirds(kp.begins));
            let age = moment - kp.begins;
            assert!((3 * HOUR + 10 * MINUTE..7 * HOUR + 30 * MINUTE).contains(&age), "{age} s old");
        }
        world.set(world.now() + i64::from(wait));
    }
    let asked = world.asked();
    assert!(by_day(&asked).values().all(|n| (20..=24).contains(n)), "{:?}", by_day(&asked));
    assert!(gaps(&asked).iter().all(|gap| (HOUR..=HOUR + 12 * MINUTE).contains(gap)));
    // Chance spreads them over all twelve minutes.
    let mut late = [0; 12];
    gaps(&asked).iter().for_each(|gap| late[((gap - HOUR) / MINUTE).min(11) as usize] += 1);
    assert!(late.iter().all(|n| *n > 400), "{late:?}");
    let told = rounds.told();
    assert_eq!((told.asked, told.answers, told.failed, told.refused), (asked.len() as u32, asked.len() as u32, 0, 0));
    assert_eq!((told.sent, &told.wrong), (told.asked as u64 * atlas_ask::Ask::kp(CHRISTMAS).unwrap().text().len() as u64, &None));
}

/// Whoever starts the program again and again asks no more often than somebody who leaves it on, whatever
/// the server says, and also if it ends each time in the middle of asking.
#[test]
fn e2e_starting_again_and_again_asks_nobody_again() {
    type Answers = fn(atlas_ask::Ask, i64) -> Result<Vec<u8>, &'static str>;
    let cases: [(&str, Answers, bool, &[i64]); 5] = [
        ("all is well", well, true, &[0, 60]),
        ("it ends while it asks", well, false, &[0, 15, 45, 105]),
        ("nobody is there", |_, _| Err("nobody is there"), true, &[0, 15, 45, 105]),
        ("nothing that can be read", |_, _| Ok(answer(200, "<html>")), true, &[0]),
        ("nothing at all", |_, _| Ok(vec![]), true, &[0, 15, 45, 105]),
    ];
    for (name, server, wanted, right) in cases {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 5 * HOUR));
        // Every 36 seconds, for two hours.
        for _ in 0..200 {
            world.start(&folder, server).round(world.now(), 0, &|| wanted);
            world.set(world.now() + 36);
        }
        let minutes: Vec<i64> = world.asked().iter().map(|time| (time - CHRISTMAS - 5 * HOUR) / MINUTE).collect();
        assert_eq!(minutes, right, "{name}");
    }
}

/// What the last start has brought is there at once, and it says how old it is.
#[test]
fn e2e_what_was_kept_is_shown_without_asking() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS + 5 * HOUR));
    world.start(&folder, well).round(world.now(), 0, &|| true);
    let kept = std::fs::read(folder.file()).unwrap();
    for (minutes, right) in [(30, Some(CHRISTMAS)), (7 * 60, None)] {
        world.set(CHRISTMAS + 5 * HOUR + minutes * MINUTE);
        std::fs::write(folder.file(), &kept).unwrap();
        let mut rounds = world.start(&folder, |_, _| Err("nobody is there"));
        rounds.round(world.now(), 0, &|| true);
        assert_eq!(rounds.told().kp(world.now()).map(|kp| kp.begins), right, "after {minutes} minutes");
        let line = rounds.told().line(KP, world.now());
        let (right, asked) = if minutes == 30 {
            ("asked 0, answered 0, failed 0, refused 0, 0 bytes out, 0 in; the last answer came 0:30 h ago", 1)
        } else {
            (
                "asked 1, answered 0, failed 1, refused 0, 179 bytes out, 0 in; the last answer came 7:00 h ago; kp.gfz.de: nobody is there",
                2,
            )
        };
        assert_eq!(line, right);
        assert_eq!(world.asked().len(), asked);
    }
}

/// How long it waits after each kind of answer, minutes after the first question.
#[test]
fn e2e_who_does_not_answer_is_asked_less_and_less() {
    let no_time = |status: u16, seconds: &str| format!("HTTP/1.1 {status} Later\r\nRetry-After: {seconds}\r\n\r\n").into_bytes();
    let six = 6 * 60;
    let cases: [(&str, Vec<u8>, &[i64], bool); 11] = [
        ("cut", b"HTTP/1.1 200 OK\r\nContent-Length: 700\r\n\r\n{".to_vec(), &[15, 30, 60, 120, 240, six, six, six], true),
        ("broken", answer(500, "oh"), &[15, 30, 60, 120, 240, six, six], true),
        ("no time", answer(503, ""), &[15, 30, 60, 120, 240, six, six], true),
        ("no time for two hours", no_time(503, "7200"), &[120, 120, 120, 120, 240, six], true),
        ("no time for a moment", no_time(429, "1"), &[15, 30, 60, 120, 240, six], true),
        ("no time for a year", no_time(429, "31536000"), &[1440, 1440], true),
        ("no time for ever", no_time(429, "99999999999999999999999999"), &[1440, 1440], true),
        // These will be the same in a minute. So they are asked once more, and then not again.
        ("somewhere else", b"HTTP/1.1 301 Moved\r\nLocation: https://a.test/\r\nRetry-After: 60\r\n\r\n".to_vec(), &[six], false),
        ("nowhere", answer(404, ""), &[six], false),
        ("another language", answer(200, "<html>"), &[six], false),
        ("too much", answer(200, &" ".repeat(5000)), &[six], false),
    ];
    for (name, sent, right, goes_on) in cases {
        let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
        let mut rounds = world.start(&folder, move |_, _| Ok(sent.clone()));
        let mut ended = false;
        while world.asked().len() <= right.len() && !ended {
            match rounds.round(world.now(), 0, &|| true) {
                Some(wait) => world.set(world.now() + i64::from(wait)),
                None => ended = true,
            }
        }
        let minutes: Vec<i64> = gaps(&world.asked()).iter().map(|gap| gap / MINUTE).collect();
        assert_eq!((&minutes[..], ended), (right, !goes_on), "{name}");
        assert!(rounds.told().wrong.is_some() && rounds.told().answers == 0, "{name}");
        // Not even a new start asks before the time is over.
        let last = *world.asked().last().unwrap();
        let longest = if goes_on { *right.last().unwrap() } else { six };
        for (minutes, more) in [(longest - 1, 0), (longest, 1)] {
            world.set(last + minutes * MINUTE);
            let before = world.asked().len();
            world.start(&folder, |_, _| Err("nobody is there")).round(world.now(), 0, &|| true);
            assert_eq!(world.asked().len() - before, more, "{name}, a new start after {minutes} minutes");
        }
    }
}

/// A server that does whatever it likes, a program that ends and starts at any time, and that runs twice:
/// never is somebody asked more than 24 times a day, nor sooner than after a quarter of an hour, and what
/// is shown is what somebody has sent.
#[test]
fn e2e_whatever_happens_nobody_is_asked_too_often() {
    let (folder, world, mut r) = (Folder::new(), World::at(CHRISTMAS), Random(24));
    let server = |seed: u64| {
        let mut r = Random(seed);
        move |ask, now| {
            let mut good = gfz(ask, now);
            match r.below(12) {
                0 => Err("nobody is there"),
                1 => Ok(answer(500 + r.below(99) as u16, "")),
                2 => Ok(format!("HTTP/1.1 429 No\r\nRetry-After: {}\r\n\r\n", r.below(40_000)).into_bytes()),
                3 => {
                    good.truncate(r.below(good.len() as u64) as usize);
                    Ok(good)
                }
                4 if r.below(8) == 0 => Ok(vec![b'x'; 100_000]),
                _ => Ok(good),
            }
        }
    };
    let mut both = [world.start(&folder, server(1)), world.start(&folder, server(2))];
    let mut next = [world.now(); 2];
    let mut shown = 0;
    while world.now() < CHRISTMAS + 300 * DAY {
        let which = usize::from(next[1] < next[0]);
        world.set(next[which].max(world.now()));
        let wait = both[which].round(world.now(), r.next() as u32, &|| true);
        if let Some(kp) = both[which].told().kp(world.now()) {
            assert_eq!(kp.thirds, thirds(kp.begins));
            shown += 1;
        }
        // It looks at the clock every five minutes. (And it ends now and then, or was told that it has no
        // use to go on.)
        next[which] = world.now() + i64::from(wait.unwrap_or(0).clamp(1, 300));
        if wait.is_none() || r.below(2000) == 0 {
            both[which] = world.start(&folder, server(r.next()));
        }
    }
    let asked = world.asked();
    let most = by_day(&asked).into_values().max().unwrap();
    assert!(most <= 24, "{most} in a day");
    assert!(gaps(&asked).iter().all(|gap| *gap >= 15 * MINUTE), "{:?}", gaps(&asked).iter().min());
    println!("{} questions in 300 days, {most} in a day at most, and {shown} times there was a number to show", asked.len());
    assert!(asked.len() > 4000 && shown > 100_000, "{} {shown}", asked.len());
}

/// If every second answer fails, and none waits for an hour, the day has its limit.
#[test]
fn e2e_a_day_has_a_limit_of_its_own() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    let mut n = 0;
    let mut rounds = world.start(&folder, move |ask, now| {
        n += 1;
        if n % 2 == 1 { Err("nobody is there") } else { Ok(gfz(ask, now)) }
    });
    while world.now() < CHRISTMAS + 10 * DAY {
        let wait = rounds.round(world.now(), 0, &|| true).unwrap();
        world.set(world.now() + i64::from(wait));
    }
    let days: Vec<usize> = by_day(&world.asked()).into_values().collect();
    assert_eq!(days, [24; 10]);
}

/// Somebody sets the clock: nobody is asked at once because of it, and nobody never again.
#[test]
fn e2e_a_clock_that_goes_back_counts_as_just_asked() {
    for (from, to) in [(CHRISTMAS + 40 * 365 * DAY, CHRISTMAS + DAY), (CHRISTMAS + DAY, CHRISTMAS + DAY - MINUTE)] {
        let (folder, world) = (Folder::new(), World::at(from));
        let mut rounds = world.start(&folder, well);
        assert_eq!(rounds.round(from, 0, &|| true), Some(3600));
        for again in [false, true] {
            // Also for a program that was started after it.
            if again {
                rounds = world.start(&folder, well);
            }
            world.set(to);
            assert_eq!(rounds.round(to, 0, &|| true), Some(3600), "{again}");
            assert_eq!(world.asked().len(), 1);
            assert!(rounds.told().answered <= to);
        }
        world.set(to + HOUR);
        assert_eq!(rounds.round(to + HOUR, 0, &|| true), Some(3600));
        assert_eq!((world.asked().len(), rounds.told().answered), (2, to + HOUR));
        assert!(rounds.told().kp(to + HOUR).is_some_and(|kp| kp.thirds == thirds(kp.begins)));
    }
    // One that stands in 1970, or after the last request there is: nobody is asked, and it looks again.
    let (folder, world) = (Folder::new(), World::at(0));
    let mut rounds = world.start(&folder, well);
    for now in [i64::MIN, -1, 0, CHRISTMAS - 1, CHRISTMAS + 100 * 366 * DAY, i64::MAX] {
        assert_eq!(rounds.round(now, u32::MAX, &|| true), Some(300), "{now}");
        assert_eq!(rounds.told().wrong.as_deref(), Some("the clock cannot be right"));
    }
    assert!(world.asked().is_empty() && !folder.file().exists());
    world.set(CHRISTMAS);
    rounds.round(CHRISTMAS, 0, &|| true);
    assert_eq!((world.asked().len(), &rounds.told().wrong), (1, &None));
}

/// The program runs twice. What one of them has brought the other one shows, and does not ask for it.
#[test]
fn e2e_two_copies_of_the_program_share_what_they_know() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    let mut unlucky = world.start(&folder, |_, _| Err("nobody is there"));
    let mut lucky = world.start(&folder, well);
    assert_eq!(unlucky.round(world.now(), 0, &|| true), Some(900));
    assert_eq!(unlucky.told().wrong.as_deref(), Some("nobody is there"));
    // The other one waits as well: that nobody answered is on the disk.
    assert_eq!(lucky.round(world.now() + MINUTE, 0, &|| true), Some(14 * 60));
    world.set(CHRISTMAS + 15 * MINUTE);
    assert_eq!(lucky.round(world.now(), 0, &|| true), Some(3600));
    world.set(CHRISTMAS + 16 * MINUTE);
    assert_eq!(unlucky.round(world.now(), 0, &|| true), Some(59 * 60));
    assert_eq!(world.asked().len(), 2);
    let (one, other) = (unlucky.told(), lucky.told());
    assert!(one.kp(world.now()).is_some() && one.kp(world.now()) == other.kp(world.now()));
    assert_eq!((one.answered, &one.wrong, one.asked, one.answers), (other.answered, &None, 1, 0));
}

/// If it cannot be written down that somebody was asked, nobody is.
#[test]
fn e2e_without_a_disk_nobody_is_asked() {
    let folder = Folder::new();
    let missing = Folder(folder.0.join("missing"));
    // What is in the place of the file is a folder.
    let taken = Folder::new();
    std::fs::create_dir(taken.file()).unwrap();
    // Everything that is written there is gone.
    let hole = Folder::new();
    std::os::unix::fs::symlink("/dev/null", hole.file()).unwrap();
    for folder in [&missing, &taken, &hole] {
        let world = World::at(CHRISTMAS);
        let mut rounds = world.start(folder, well);
        for _ in 0..50 {
            let wait = rounds.round(world.now(), 0, &|| true).unwrap();
            assert!(wait >= 900, "{wait}");
            world.set(world.now() + i64::from(wait));
        }
        assert_eq!(world.asked(), [], "{:?}", folder.0);
        assert_eq!(rounds.told().wrong.as_deref(), Some("the disk does not keep when somebody was asked"));
    }
    // Once there is one, it goes on.
    let world = World::at(CHRISTMAS);
    let mut rounds = world.start(&missing, well);
    let wait = rounds.round(world.now(), 0, &|| true).unwrap();
    std::fs::create_dir(&missing.0).unwrap();
    world.set(CHRISTMAS + i64::from(wait));
    rounds.round(world.now(), 0, &|| true);
    assert_eq!((world.asked().len(), &rounds.told().wrong), (1, &None));
}

/// Half a file, one with a wrong bit, one of somebody else: as good as none. Somebody is asked once, and
/// then there is a good one.
#[test]
fn e2e_a_file_that_is_damaged_is_as_good_as_none() {
    let (folder, world) = (Folder::new(), World::at(CHRISTMAS));
    world.start(&folder, well).round(CHRISTMAS, 0, &|| true);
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
        for minutes in [1, 2] {
            world.set(CHRISTMAS + minutes * MINUTE);
            let mut rounds = world.start(&folder, well);
            rounds.round(world.now(), 0, &|| true);
            assert!(rounds.told().kp(world.now()).is_some());
            assert_eq!(world.asked().len(), before + 1, "file {n} after {minutes}");
        }
    }
    // A good file with an answer that cannot be read any more, say from an older version: nothing to show,
    // and nobody is asked earlier because of it.
    let kept = atlas_gate::Kept { asked: CHRISTMAS, again: CHRISTMAS + HOUR, answered: CHRISTMAS, today: 1, failures: 0, answer: b"old" };
    std::fs::write(folder.file(), kept.bytes("kp")).unwrap();
    let before = world.asked().len();
    let mut rounds = world.start(&folder, well);
    assert_eq!(rounds.round(CHRISTMAS + MINUTE, 0, &|| true), Some(59 * 60));
    assert_eq!((world.asked().len(), rounds.told().kp(CHRISTMAS), rounds.told().answered), (before, None, 0));
}

/// The names of the files are made from the names of those who are asked.
#[test]
fn e2e_everybody_has_a_file_of_their_own() {
    let mut names: Vec<&str> = atlas_ask::Source::ALL.iter().map(|source| source.about().name).collect();
    assert!(names.iter().all(|name| (1..=8).contains(&name.len()) && name.bytes().all(|byte| byte.is_ascii_lowercase())), "{names:?}");
    let all = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), all);
}
