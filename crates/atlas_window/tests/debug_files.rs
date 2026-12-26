//! The files that the debug package keeps its log in (docs/parts/debug.md): a file for each start of the program, with every
//! line that it has said. The phone is the stand-in that `android.rs` has, too, and its folder is a real one.
#![forbid(unsafe_code)]

use atlas_measure::{AllocScope, CountingAlloc, heap_tracking_active};
use atlas_window::android::stand_in::{Activity, Crash, Do, Model, Phone, Shape};
use atlas_window::debug::{COMMIT, crash};
use atlas_window::{Window, WindowConfig, log, log_error};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::{SystemTime, UNIX_EPOCH};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// The folder of a phone, which goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("atlas-window-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        Self(folder)
    }

    fn model(&self) -> Model {
        model(&self.0)
    }

    /// What is kept of a start: 0 is the last one.
    fn start(&self, start: usize) -> String {
        fs::read_to_string(self.0.join(format!("log.{start}"))).expect("a file of text")
    }

    /// The names of the files in there, and how many bytes each has. (Not of the one that says how a start goes: `debug_start.rs`.)
    fn files(&self) -> Vec<(String, u64)> {
        let files = fs::read_dir(&self.0).expect("the folder").map(|file| {
            let file = file.expect("a file");
            (file.file_name().into_string().expect("a name"), file.metadata().expect("its size").len())
        });
        let mut files: Vec<_> = files.filter(|(name, _)| name != "starting").collect();
        files.sort();
        files
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn model(folder: &Path) -> Model {
    Model { folder: Some(folder.into()), options: "--tier 2".into(), ..Model::default() }
}

/// Starts this test once more, on a phone that has room for so many blocks in each file, and no room for any more. That one gets
/// `Some` folder, where the first one has it, and does what is to be done there.
fn on_a_full_phone(itself: &str, blocks: usize, folder: &Folder) {
    let mut full = std::process::Command::new("/bin/sh");
    let limit = format!("ulimit -f {blocks} && trap '' XFSZ && exec \"$0\" \"$@\"");
    full.args(["-c", &limit]).arg(std::env::current_exe().expect("this program"));
    let full = full.args([itself, "--exact", "--nocapture"]).env(IS_FULL, &folder.0).output().expect("a shell");
    let said = [full.stdout, full.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
    assert!(full.status.success() && said[0].contains("1 passed"), "{}{}", said[0], said[1]);
}

const IS_FULL: &str = "ATLAS_WINDOW_TEST_FULL_PHONE";

fn full_phone() -> Option<PathBuf> {
    std::env::var_os(IS_FULL).map(PathBuf::from)
}

/// Runs a program in a window, from the start of its activity to the end. While the program does something Android does nothing,
/// so that there is one order in which both say what they say.
fn run(phone: &Phone, program: impl FnOnce(&mut Window) + Send + 'static) {
    let ((begins, begun), (ends, ended)) = (channel::<()>(), channel::<()>());
    let activity = begin(phone, move |window| {
        let _ = begun.recv();
        program(window);
        drop(ends);
    });
    drop(begins);
    let _ = ended.recv();
    activity.end();
    assert!(phone.log().contains(&"the program has ended".to_string()), "it has failed: {:#?}", phone.errors());
}

fn begin(phone: &Phone, program: impl FnOnce(&mut Window) + Send + 'static) -> Activity<'_> {
    let activity = phone.run(|_| {
        let config = WindowConfig { title: "", width: 0, height: 0, high_density: true, take_focus: true };
        program(&mut Window::open(&config).expect("a window"));
    });
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(Shape::new(1080, 2400, 0))]);
    activity
}

fn say(what: impl std::fmt::Display) {
    log(format_args!("{what}"));
}

/// Milliseconds since the beginning of 1970, on a clock that is so many seconds ahead of UTC.
fn now(ahead: i64) -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).expect("after 1970").as_millis() as i64 + ahead * 1000
}

/// The date of a day, counted from the beginning of 1970 (https://howardhinnant.github.io/date_algorithms.html#civil_from_days).
fn date(day: i64) -> String {
    let day = day + 719_468;
    let (era, day) = (day.div_euclid(146_097), day.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (day, month) = (day - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    format!("{}-{month:02}-{day:02}", year + era * 400 + i64::from(month <= 2))
}

/// The lines without the time that each begins with. That lies between two moments, and no line was said before the one that
/// stands before it.
fn without_time(text: &str, begin: i64, end: i64) -> Vec<String> {
    let mut last = 0;
    let line = |line: &str| {
        let (time, rest) = line.split_at(13);
        let numbers: Vec<i64> = time.trim_end().split([':', '.']).map(|n| n.parse().expect("a number")).collect();
        let [hour, minute, second, thousandth] = numbers[..] else { panic!("no time: {line}") };
        assert_eq!(time, format!("{hour:02}:{minute:02}:{second:02}.{thousandth:03} "));
        let since = (((hour * 60 + minute) * 60 + second) * 1000 + thousandth - begin).rem_euclid(DAY * 1000);
        assert!((last..=end - begin).contains(&since), "{line}: {since} ms after the beginning, of {}", end - begin);
        last = since;
        rest.to_string()
    };
    text.lines().map(line).collect()
}

fn sorted(mut lines: Vec<String>) -> Vec<String> {
    lines.sort();
    lines
}

/// Whatever goes to the system's log is in the file, line by line, with the time that the clocks of this place show, and at
/// once. The first lines say what program it is, on what phone, and what it was asked for.
#[test]
fn e2e_debug_a_start_has_a_file_with_all_that_was_said() {
    for (name, ahead, zone) in [("east", 5 * HOUR + 1800, "UTC+05:30"), ("west", -3 * HOUR - 1800, "UTC-03:30")] {
        let folder = Folder::new(name);
        let before = now(ahead);
        let phone = Phone::new(&Model { ahead, ..folder.model() });
        let file = folder.0.join("log.0");
        run(&phone, move |window| {
            let there = || fs::read_to_string(&file).expect("a file of text");
            log(format_args!("all is well"));
            assert!(there().ends_with(" all is well\n"), "{}", there());
            log_error(format_args!("all is not:\nTroms\u{f8} is gone"));
            assert!(there().ends_with(" E Troms\u{f8} is gone\n"), "{}", there());
            window.set_title("somewhere");
            assert!(there().ends_with(" somewhere\n"), "{}", there());
            log(format_args!("{}", "\u{6d77} ".repeat(1000)));
        });
        let lines = without_time(&folder.start(0), before, now(ahead));
        let errors = phone.errors();
        assert_eq!(errors, ["all is not:", "Troms\u{f8} is gone"]);
        let said: Vec<String> =
            phone.log().into_iter().map(|line| if errors.contains(&line) { format!("E {line}") } else { line }).collect();
        assert_eq!(sorted(lines.clone()), sorted(said));
        let first = |date: String| {
            let version = env!("CARGO_PKG_VERSION");
            format!("Atlas {version}, commit {COMMIT}, starts on {date}, {zone}, as process {}", phone.pid())
        };
        // (It may be midnight.)
        assert!([before, now(ahead)].iter().any(|then| lines[0] == first(date(then / 1000 / DAY))), "{}", lines[0]);
        let next = ["on a Nobody Stand-in (paper) with Android 14", "starts on API level 34, 2 pixels to a point, options \"--tier 2\""];
        assert_eq!(lines[1..3], next);
        assert_eq!(folder.files().len(), 1);
    }
}

/// What two threads say at the same time stays apart: each line is there, whole.
#[test]
fn e2e_debug_lines_of_two_threads_do_not_mix() {
    let folder = Folder::new("threads");
    let phone = Phone::new(&folder.model());
    let activity = begin(&phone, |_| {
        for n in 0..3000 {
            log(format_args!("{n} {}", "a".repeat(n % 200)));
        }
    });
    (0..1000).for_each(|_| activity.does(Do::LowMemory));
    activity.end();
    let there = folder.start(0).lines().map(|line| line[13..].to_string()).collect();
    assert_eq!(sorted(there), sorted(phone.log()));
}

/// The one that is on now and the seven before it, each in the place that says how long ago it was.
#[test]
fn e2e_debug_the_last_eight_starts_are_kept() {
    let folder = Folder::new("starts");
    for start in 0..11 {
        run(&Phone::new(&folder.model()), move |_| say(format!("this is start {start}")));
        let names: Vec<String> = folder.files().into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, (0..=start.min(7)).map(|n| format!("log.{n}")).collect::<Vec<_>>());
        for before in 0..names.len() {
            let text = folder.start(before);
            let said: Vec<&str> = text.lines().filter_map(|line| line.split_once("this is ")).map(|(_, what)| what).collect();
            assert_eq!(said, [format!("start {}", start - before)]);
        }
    }
}

/// Android may end an activity and begin the next one in the same process. That is no other start.
#[test]
fn e2e_debug_another_activity_goes_on_with_the_file() {
    let folder = Folder::new("activities");
    let phone = Phone::new(&folder.model());
    run(&phone, |_| say("the first one"));
    run(&phone, |_| say("the second one"));
    let text = folder.start(0);
    let place = |what: &str| text.find(what).unwrap_or_else(|| panic!("not there: {what}"));
    assert!(place("the first one") < place("the second one"));
    assert_eq!((text.matches("Atlas ").count(), text.matches("on a Nobody").count(), folder.files().len()), (1, 2, 1));
}

/// A start has 1 MB. What is said again and again while something moves ends first, and leaves the rest to what happens. Both
/// ends are said, nothing is lost before them, and there is still room for a crash. The system's log has all.
#[test]
fn e2e_debug_a_file_says_when_it_is_full() {
    const NEARLY: &str = "-- This file is nearly full. What is said again and again while something moves is left out from here on.";
    const FULL: &str = "-- This file is full. Nothing more is in here but marks, unless the program crashes.";
    let folder = Folder::new("full");
    let phone = Phone::new(&folder.model());
    run(&phone, |window| {
        for n in 0..12_000 {
            window.set_title(&format!("title {n} {}", "t".repeat(n % 150)));
            if n % 100 == 0 {
                log(format_args!("news {n}"));
            }
        }
        for n in 12_000..14_000 {
            log(format_args!("news {n} {}", "n".repeat(n % 400)));
        }
        window.set_title("the last title");
    });
    let text = folder.start(0);
    let lines: Vec<&str> = text.lines().map(|line| &line[13..]).collect();
    let place = |what: &str| {
        let places: Vec<usize> = (0..lines.len()).filter(|n| lines[*n] == what).collect();
        assert_eq!(places.len(), 1, "{what}");
        places[0]
    };
    let (nearly, full) = (place(NEARLY), place(FULL));
    assert_eq!(full, lines.len() - 1);
    // Whatever was said until then, and nothing of the one kind but all of the other after it.
    let said = phone.log();
    assert_eq!(lines[..nearly], said[..nearly]);
    let news: Vec<&String> = said[nearly..].iter().filter(|line| !line.starts_with("title ")).collect();
    assert_eq!(lines[nearly + 1..full], news[..full - nearly - 1]);
    let bytes = |lines: &[&str]| lines.iter().map(|line| line.len() + 14).sum::<usize>();
    let (before, after) = (bytes(&lines[..nearly]), bytes(&lines[nearly + 1..full]));
    assert!((750 << 10..768 << 10).contains(&before) && (250 << 10..=256 << 10).contains(&after), "{before} and {after} bytes");
    assert!((1000 << 10..(1 << 20) - (7 << 10)).contains(&text.len()), "{} bytes", text.len());
}

/// What somebody marks is in a file that is full as well: 16 KB more are there for nothing else. And then there is still room for a crash.
#[test]
fn e2e_debug_a_full_file_has_room_for_marks() {
    let folder = Folder::new("marks");
    let phone = Phone::new(&folder.model());
    let long = "m".repeat(470);
    run(&phone, move |_| {
        for n in 0..3000 {
            log(format_args!("news {n} {}", "n".repeat(400)));
        }
        for n in 1..100 {
            log(format_args!("mark {n}: {long}"));
            log(format_args!("news after mark {n}"));
        }
        crash();
    });
    let text = folder.start(0);
    let after: Vec<&str> = text.lines().map(|line| &line[13..]).skip_while(|line| !line.starts_with("-- This file is full.")).collect();
    let marks: Vec<&&str> = after.iter().filter(|line| line.starts_with("mark ")).collect();
    assert!((32..=34).contains(&marks.len()), "{} marks of 500 bytes", marks.len());
    assert!(marks.iter().enumerate().all(|(n, line)| line.starts_with(&format!("mark {}: mmm", n + 1))), "{marks:#?}");
    assert_eq!(after[marks.len() + 1], "-- There is no room for another mark in this file.");
    assert!(after[marks.len() + 2].starts_with("== The program has crashed: signal 11"), "{:#?}", &after[marks.len()..]);
    assert!(text.len() <= (1 << 20) + (16 << 10), "{} bytes", text.len());
}

/// All together have 4 MB, and with one more start the oldest go that are too much. The new one may get as large as any.
#[test]
fn e2e_debug_all_starts_together_have_four_megabytes() {
    let one = 1 << 20;
    #[rustfmt::skip]
    let cases = [
        ("large", [one; 8], 3),
        ("small", [300 << 10; 8], 7),
        // The one that is too much goes, and all that are older, also if there were room for them.
        ("mixed", [one, 10, one, one, 10, 10, 10, 10], 3),
    ];
    for (name, sizes, kept) in cases {
        let folder = Folder::new(name);
        for (start, size) in sizes.iter().enumerate() {
            fs::write(folder.0.join(format!("log.{start}")), vec![b'0' + start as u8; *size]).expect("a file");
        }
        run(&Phone::new(&folder.model()), |_| ());
        let files = folder.files();
        let before: Vec<(String, u64)> = (0..kept).map(|n| (format!("log.{}", n + 1), sizes[n] as u64)).collect();
        assert_eq!(files[1..], before, "{name}");
        assert!((1..=kept).all(|start| folder.start(start).starts_with((b'0' + start as u8 - 1) as char)), "{name}");
    }
}

/// Wherever there is nothing to write to the program says so, and goes on.
#[test]
fn e2e_debug_a_program_goes_on_without_a_file() {
    let folder = Folder::new("nowhere");
    let a_file = folder.0.join("a file");
    fs::write(&a_file, "").expect("a file");
    for (nowhere, why) in [(None, "No such file or directory (os error 2)"), (Some(a_file), "Not a directory (os error 20)")] {
        let phone = Phone::new(&Model { folder: nowhere, ..Model::default() });
        run(&phone, |_| say("here I am"));
        let log = phone.log();
        assert_eq!(log[0], format!("the log cannot be kept: {why}"));
        assert!(log[1].starts_with("Atlas ") && log.contains(&"here I am".to_string()), "{log:#?}");
    }
    assert_eq!(folder.files(), [("a file".to_string(), 0)]);
}

/// On a phone that is full the oldest log makes room for the new one, for it goes at every start in any case. If that is not room enough
/// no other one goes: then this start has none. Nor has the next one if the phone is still full, and it takes no more away either.
#[test]
fn e2e_debug_the_oldest_log_makes_room_for_the_next_one() {
    // (Far more than a start of this test says.)
    const LONG: usize = 10_000;
    let old = |start: usize| start.to_string().repeat(LONG);
    // For how many old ones there is room beside the new one, and how many there are after a start, and after another one.
    for (room, there) in [(8, [8, 8]), (7, [8, 8]), (6, [7, 7]), (0, [7, 7])] {
        let folder = Folder::new("makes room");
        (0..8).for_each(|start| fs::write(folder.0.join(format!("log.{start}")), old(start)).expect("a file"));
        for (starts, there) in (1..).zip(there) {
            let phone = Phone::new(&Model { room: Some((room * LONG + LONG / 2) as u64), ..folder.model() });
            run(&phone, |_| ());
            let is_kept = !phone.log().contains(&"the log cannot be kept: No space left on device (os error 28)".to_string());
            assert_eq!((is_kept, folder.files().len()), (room > 6, there), "{room} beside it, start {starts}");
            // The old ones have moved on by one if there is a new one, and not at all if there is none.
            let moved = if is_kept { starts } else { 0 };
            assert!((0..moved).all(|start| folder.start(start).contains(" Atlas ")), "{room} beside it, start {starts}");
            assert!((moved..there).all(|start| folder.start(start) == old(start - moved)), "{room} beside it, start {starts}");
        }
    }
}

/// If a phone cannot keep a new start for any other reason, all the old ones stay as they are, each in its place: one more file that
/// is empty is not worth any of them. As soon as it can again they move on.
#[test]
fn e2e_debug_a_full_phone_loses_no_log() {
    if let Some(folder) = full_phone() {
        assert!(fs::write(folder.join("file"), "x").is_err(), "there is room");
        fs::remove_file(folder.join("file")).expect("that one is empty");
        for _ in 0..10 {
            let phone = Phone::new(&model(&folder));
            run(&phone, |_| say("here I am"));
            let log = phone.log();
            assert!(log[0] == "the log cannot be kept: File too large (os error 27)" && log[1].starts_with("Atlas "), "{log:#?}");
            assert!(log.contains(&"here I am".to_string()));
        }
        return;
    }
    let folder = Folder::new("no room");
    let old = |start: usize| format!("14:05:59.071 {start} before the next one\n");
    (0..8).for_each(|start| fs::write(folder.0.join(format!("log.{start}")), old(start)).expect("a file"));
    on_a_full_phone("e2e_debug_a_full_phone_loses_no_log", 0, &folder);
    assert_eq!(folder.files(), (0..8).map(|start| (format!("log.{start}"), old(start).len() as u64)).collect::<Vec<_>>());
    assert!((0..8).all(|start| folder.start(start) == old(start)));
    run(&Phone::new(&folder.model()), |_| ());
    assert!((1..8).all(|start| folder.start(start) == old(start - 1)));
}

/// If the phone gets full while the program runs, the log says so once, and the program goes on. What was in the file stays there,
/// Android still hears of a crash, and the next start has a file again.
#[test]
fn e2e_debug_a_phone_gets_full() {
    if let Some(folder) = full_phone() {
        let phone = Phone::new(&model(&folder));
        run(&phone, |_| (0..1000).for_each(|n| say(format!("line {n} of many"))));
        phone.crash(&Crash::on_purpose());
        assert_eq!(phone.crashes(), 1);
        let log = phone.log();
        assert!(log.contains(&"line 999 of many".to_string()));
        let words = "the log is not kept any more: ";
        let why: Vec<&str> = log.iter().filter_map(|line| line.strip_prefix(words)).collect();
        assert_eq!(why, ["File too large (os error 27)"]);
        return;
    }
    let folder = Folder::new("gets full");
    on_a_full_phone("e2e_debug_a_phone_gets_full", 8, &folder);
    let text = folder.start(0);
    // (Of the last one there may be only half.)
    let said: Vec<&str> = text.lines().filter_map(|line| line.get(13..)).filter(|line| line.ends_with(" of many")).collect();
    assert!(said.len() > 50 && said.iter().enumerate().all(|(n, line)| *line == format!("line {n} of many")), "{text}");
    run(&Phone::new(&folder.model()), |_| say("there is room again"));
    assert!(folder.start(0).contains(" there is room again\n") && folder.start(1) == text);
}

/// A start may be cut off before its file has its name. The next one begins all the same.
#[test]
fn e2e_debug_half_a_beginning_holds_up_nobody() {
    let folder = Folder::new("half a beginning");
    run(&Phone::new(&folder.model()), |_| say("this is the first start"));
    fs::write(folder.0.join("log"), "14:05:5").expect("a file");
    run(&Phone::new(&folder.model()), |_| say("this is the second start"));
    assert_eq!(folder.files().iter().map(|(name, _)| name).collect::<Vec<_>>(), ["log.0", "log.1"]);
    let [last, first] = [0, 1].map(|start| folder.start(start));
    assert!(last.contains(" Atlas ") && last.contains(" this is the second start\n") && first.contains(" this is the first start\n"));
}

/// A line goes into the file in one piece. A thread that crashes waits for nobody, and what it says would else be in the middle of a
/// line that another one is writing. (Here somebody writes into the same file all the time.)
#[test]
fn e2e_debug_nothing_gets_into_the_middle_of_a_line() {
    const OTHERS: &str = "== somebody else";
    let mut turns = 0;
    // (If the machine is busy only one of the two may run at a time.)
    while turns < 200 {
        let folder = Folder::new("middle");
        let phone = Phone::new(&folder.model());
        let (before, file) = (now(0), folder.0.join("log.0"));
        run(&phone, move |_| {
            let mut file = fs::OpenOptions::new().append(true).open(file).expect("it is there");
            let goes_on = AtomicBool::new(true);
            std::thread::scope(|threads| {
                threads.spawn(|| {
                    (0..10_000).for_each(|_| file.write_all(format!("{OTHERS}\n").as_bytes()).expect("there is room"));
                    goes_on.store(false, Ordering::SeqCst);
                });
                (0..20_000).take_while(|_| goes_on.load(Ordering::SeqCst)).for_each(|n| say(format!("line {n}")));
            });
        });
        let text = folder.start(0);
        let (others, own): (Vec<&str>, Vec<&str>) = text.lines().partition(|line| *line == OTHERS);
        assert_eq!(others.len(), 10_000);
        assert_eq!(sorted(without_time(&own.join("\n"), before, now(0))), sorted(phone.log()));
        turns += text.lines().zip(text.lines().skip(1)).filter(|(line, next)| *line == OTHERS && *next != OTHERS).count();
    }
}

/// Lines are written while people fly, and a steady picture asks for no memory.
#[test]
fn e2e_debug_a_file_takes_no_memory() {
    let folder = Folder::new("memory");
    let phone = Phone::new(&folder.model());
    run(&phone, |_| {
        assert!(heap_tracking_active());
        log(format_args!("the first one"));
        let scope = AllocScope::begin();
        for n in 0..1000 {
            log(format_args!("line {n}"));
        }
        // (This phone keeps them all, and makes room for each and for its list.)
        assert!((1000..1100).contains(&scope.allocs()), "{}", scope.allocs());
    });
    assert!(folder.start(0).contains(" line 999\n"));
}
