//! The files that the debug package keeps its log in (docs/parts/debug.md): a file for each start of the program, with every
//! line that it has said. The phone is the stand-in that `android.rs` has, too, and its folder is a real one.
#![forbid(unsafe_code)]

use atlas_measure::{AllocScope, CountingAlloc, heap_tracking_active};
use atlas_window::android::stand_in::{Activity, Do, Model, Phone, Shape};
use atlas_window::debug::COMMIT;
use atlas_window::{Window, WindowConfig, log, log_error};
use std::fs;
use std::path::PathBuf;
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
        Model { folder: Some(self.0.clone()), options: "--tier 2".into(), ..Model::default() }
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
    const FULL: &str = "-- This file is full. Nothing more is in here, unless the program crashes.";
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
