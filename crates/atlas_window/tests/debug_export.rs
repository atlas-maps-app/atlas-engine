//! What becomes of the log when somebody asks for it (docs/parts/debug.md), and what the program learns of its phone for that:
//! why it has ended before, and how hot the phone is. The phone is the stand-in that `android.rs` has, too, with as much of Java
//! as is asked for something.
#![forbid(unsafe_code)]

use atlas_window::android::stand_in::{Do, Exit, Intent, Model, Phone, Reader, Refusal, Shape, SharedFile};
use atlas_window::debug::{COMMIT, Export, crash};
use atlas_window::{Window, WindowConfig, log};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::channel;

/// The folders of a phone, which go with the test: the one of the program alone, and the one where others see files.
struct Folders(PathBuf);

impl Folders {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("atlas-export-{}-{name}", std::process::id()));
        fs::create_dir_all(folder.join("own")).expect("a folder");
        fs::create_dir_all(folder.join("shared")).expect("a folder");
        Self(folder)
    }

    fn model(&self) -> Model {
        let folder = |name| Some(self.0.join(name));
        Model { folder: folder("own"), shared: folder("shared"), ahead: 3600, reader: says("the driver is content\n"), ..Model::default() }
    }

    /// What there is in the program's own folder.
    fn own(&self) -> Vec<String> {
        let files = fs::read_dir(self.0.join("own")).expect("the folder");
        let mut names: Vec<String> = files.map(|file| file.expect("a file").file_name().into_string().expect("a name")).collect();
        names.sort();
        names
    }

    fn has(&self, name: &str, text: impl AsRef<[u8]>) {
        fs::write(self.0.join("own").join(name), text).expect("a file");
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn says(lines: &str) -> Reader {
    Reader::Says { lines: lines.into(), looks: 0, status: 0 }
}

/// Runs a program in a window, from the start of its activity to the end, and returns what it does.
fn run<T: Send + 'static>(phone: &Phone, program: impl FnOnce(&mut Window) -> T + Send + 'static) -> T {
    let (tell, told) = channel();
    let activity = phone.run(move |_| {
        let config = WindowConfig { title: "", width: 0, height: 0, high_density: true, take_focus: true };
        let done = program(&mut Window::open(&config).expect("a window"));
        tell.send(done).expect("somebody wants to know");
    });
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(Shape::new(1080, 2400, 0))]);
    let done = told.recv();
    activity.end();
    phone.ends();
    done.unwrap_or_else(|_| panic!("it has failed: {:#?}", phone.errors()))
}

fn text_of(file: &SharedFile) -> String {
    String::from_utf8(fs::read(&file.path).expect("the file")).expect("a text")
}

/// What stands above all marks, and above what went wrong.
const MARKED: &str = "What was marked";
const WRONG: &str = "What went wrong, and which programs the GPU was to make";

/// The parts of the text, by what stands above each.
fn parts(text: &str) -> Vec<(&str, Vec<&str>)> {
    let mut parts = vec![("", Vec::new())];
    for line in text.lines() {
        match line.strip_prefix("== ").filter(|line| !line.starts_with("The program has crashed")) {
            Some(title) => parts.push((title, Vec::new())),
            None => parts.last_mut().expect("there is one").1.push(line),
        }
    }
    for (_, lines) in &mut parts {
        while lines.last() == Some(&"") {
            lines.pop();
        }
    }
    parts
}

/// Without the time in front of each line.
fn said<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    lines.iter().map(|line| line.split_once(' ').expect("the time of day").1).collect()
}

fn exit(reason: i32, status: i32, description: Option<&str>) -> Exit {
    // 2025-12-25 at 13:05:59 UTC, and a bit.
    Exit { reason, status, pid: 4711, moment: 1_766_667_959_071, description: description.map(str::to_string) }
}

/// One file with all of it is where people find it, under the time at which it was asked for, and is said to be done only when
/// it is. What was last comes first. The program keeps nothing of it, and nobody is asked for anything.
#[test]
fn e2e_debug_an_export_has_all_that_is_known() {
    let folders = Folders::new("all");
    {
        let phone = Phone::new(&folders.model());
        run(&phone, |_| {
            log(format_args!("something of long ago"));
            crash();
        });
    }
    let exits = vec![exit(5, 11, Some("crash\nhere")), exit(10, 0, None), exit(77, 3, Some(""))];
    let phone = Phone::new(&Model { exits, ..folders.model() });
    let name = run(&phone, |window| {
        log(format_args!("something of now"));
        window.export(Export::Save, "It is version 7.\nThe GPU is one of paper.")
    });
    let name = name.expect("a file");
    let files = phone.shared_files();
    let [file] = &files[..] else { panic!("{files:?}") };
    let digits = name.strip_prefix("atlas-log-").and_then(|name| name.strip_suffix(".txt")).expect("a name").as_bytes();
    assert!(digits.len() == 15 && digits.iter().enumerate().all(|(at, c)| if at == 8 { *c == b'-' } else { c.is_ascii_digit() }), "{name}");
    let expected = SharedFile {
        folder: "Download/Atlas".into(),
        name: name.clone(),
        kind: "text/plain".into(),
        pending: false,
        path: file.path.clone(),
    };
    assert_eq!(file, &expected);

    let text = text_of(file);
    let parts = parts(&text);
    let titles: Vec<&str> = parts.iter().map(|(title, _)| *title).collect();
    let expected = [
        "",
        "What the program says of itself",
        MARKED,
        WRONG,
        "How it has ended before",
        "This start",
        "What the system's log has of it now",
        "What the system's log had at the first start after the last time that something went wrong",
        "1 before this one",
    ];
    assert_eq!(titles, expected);
    let written = parts[0].1.last().expect("a line");
    let (_, time) = written.split_once("Written on ").expect("when");
    let digits: String = time.chars().take(19).filter(char::is_ascii_digit).collect();
    assert_eq!(format!("atlas-log-{}-{}.txt", &digits[..8], &digits[8..]), name);
    assert!(written.ends_with(&format!(", by version {} of the program, commit {COMMIT}.", env!("CARGO_PKG_VERSION"))), "{written}");
    assert_eq!(parts[1].1, ["It is version 7.", "The GPU is one of paper."]);
    let ended = [
        "process 4711 ended on 2025-12-25 14:05:59: it has crashed (reason 5, status 11): crash here",
        "process 4711 ended on 2025-12-25 14:05:59: somebody has ended it, or it was installed anew (reason 10, status 0)",
        "process 4711 ended on 2025-12-25 14:05:59: for a reason that is new (reason 77, status 3)",
    ];
    assert_eq!(parts[2].1, ["(Nobody has marked or switched anything.)"]);
    let [then, crash] = &parts[3].1[..] else { panic!("{parts:#?}") };
    let first = text.lines().rfind(|line| line.contains(" Atlas ")).expect("the first line of the last start");
    assert_eq!(*then, format!("-- 1 before this one: {first}"));
    assert!(crash.contains(" == The program has crashed: signal 11 (SIGSEGV)"), "{crash}");
    assert_eq!(parts[4].1, ended);
    let this = said(&parts[5].1);
    assert!(this[0].starts_with("Atlas ") && this.contains(&"something of now") && !this.contains(&"something of long ago"), "{this:#?}");
    assert!(this.contains(&format!("the last time, {}", ended[0]).as_str()), "{this:#?}");
    assert_eq!((&parts[6].1[..], &parts[7].1[..]), (&["the driver is content"][..], &["the driver is content"][..]));
    assert!(parts[8].1.iter().any(|line| line.ends_with("something of long ago")));
    assert!(text.contains("== The program has crashed: signal 11 (SIGSEGV)"));

    assert_eq!((phone.started(), phone.asked_for_its_log()), (vec![], 2));
    assert_eq!(phone.log().iter().filter(|line| line.contains(&name)).count(), 1, "the log says where it is");
    assert_eq!(folders.own(), ["log.0", "log.1", "starting", "system.1"]);
}

/// If it is to be handed on, the phone asks whom to: whoever they choose may read this one file.
#[test]
fn e2e_debug_an_export_is_handed_on_by_the_phone() {
    let folders = Folders::new("share");
    let phone = Phone::new(&folders.model());
    let names = run(&phone, |window| [window.export(Export::Save, ""), window.export(Export::Share, "")]);
    assert!(names.iter().all(Result::is_ok), "{names:?}");
    assert_eq!(phone.shared_files().len(), 2);
    let send = Intent {
        action: "android.intent.action.SEND".into(),
        kind: Some("text/plain".into()),
        // (The second file.)
        extras: BTreeMap::from([("android.intent.extra.STREAM".into(), 1)]),
        flags: 1,
        choose: None,
    };
    let choose = Intent {
        action: "CHOOSER".into(),
        flags: 0x1000_0000,
        choose: Some((Box::new(send), "The log of Atlas".into())),
        ..Intent::default()
    };
    assert_eq!(phone.started(), [choose]);
}

/// Java may refuse anything, or give nothing where it gives something at other times. Then there is a sentence that says so, or
/// the file is there, whole; and no half of one. (Whatever the program gets wrong while something is refused ends the test.)
#[test]
fn e2e_debug_java_may_refuse_every_step() {
    let folders = Folders::new("refused");
    let exits = vec![exit(5, 11, Some("crash")), exit(13, 0, None)];
    let phone = Phone::new(&Model { exits, ..folders.model() });
    let steps = {
        let before = phone.asked();
        run(&phone, |window| window.export(Export::Share, "")).expect("a file");
        // (Looking back at the start before this one was for the first activity alone.)
        phone.asked() - before
    };
    assert!(steps > 150, "{steps}: it is not asked for much, or nobody counts it");
    let (mut there, mut not_there, mut not_handed_on) = (0, 0, 0);
    for how in [Refusal::Throws, Refusal::GivesNothing] {
        for step in 1..=steps {
            let (files, handed_on) = (phone.shared_files().len(), phone.started().len());
            phone.refuse(step, how);
            let result = run(&phone, |window| window.export(Export::Share, "it is asked again"));
            let files = phone.shared_files()[files..].to_vec();
            let whole = match &files[..] {
                [] => false,
                [file] if !file.pending => {
                    let text = text_of(file);
                    assert!(text.contains("\n== This start\n") && text.contains("it is asked again") && text.ends_with('\n'));
                    true
                }
                // It could not even take it away again. Android does so by itself after a week.
                _ => panic!("step {step} {how:?}: {files:?} {result:?}"),
            };
            let handed_on = phone.started().len() - handed_on;
            match result {
                Ok(name) => {
                    assert!(whole && handed_on == 1 && files[0].name == name, "step {step} {how:?}: {files:?} {handed_on}");
                    there += 1;
                }
                Err(why) if whole => {
                    assert!(handed_on == 0 && why.starts_with(&files[0].name) && why.contains("nobody can be asked"), "{why}");
                    not_handed_on += 1;
                }
                Err(why) => {
                    assert!(handed_on == 0 && why.len() > 20, "step {step} {how:?}: {why}");
                    not_there += 1;
                }
            }
        }
    }
    println!("{steps} steps: {there} files there, {not_there} not, {not_handed_on} not handed on");
    assert!(there > 40 && not_there > 60 && not_handed_on > 40, "{there} {not_there} {not_handed_on}");
}

/// To say what was thrown Java is asked for something once more, and that may throw something, too. Then nobody knows why, and all that
/// comes after it is as ever.
#[test]
fn e2e_debug_java_may_refuse_to_say_why() {
    let folders = Folders::new("no words");
    let phone = Phone::new(&folders.model());
    run(&phone, |_| ());
    // That was asked for at the start. An export first asks for the thread, a frame, and the name of a service, and then calls the first
    // method. What asks for the words is a call, too, and each of these has three steps.
    let start = phone.asked();
    for after in 0..3 {
        phone.refuse(start + 4, Refusal::ThrowsTwice(after));
        run(&phone, |window| window.export(Export::Save, "")).expect("a file");
        let text = text_of(phone.shared_files().last().expect("a file"));
        assert_eq!(parts(&text)[4].1, ["(Android does not say: getSystemService: Java does not say why)"], "{after}");
    }
}

/// Android remembers more ends than there are starts here, and what it has to say of one may be as long as it likes. The last eight are
/// in the file, the very last one first, each with as much as somebody would read.
#[test]
fn e2e_debug_an_export_has_the_last_eight_ends() {
    let folders = Folders::new("ends");
    let exits = (0..10).map(|n| exit(5, n, Some(&"why ".repeat(5000)))).collect();
    let phone = Phone::new(&Model { exits, ..folders.model() });
    run(&phone, |window| window.export(Export::Save, "")).expect("a file");
    let text = text_of(&phone.shared_files()[0]);
    let ended = |n| format!("process 4711 ended on 2025-12-25 14:05:59: it has crashed (reason 5, status {n}): {}", "why ".repeat(500));
    assert_eq!(parts(&text)[4].1, (0..8).map(ended).collect::<Vec<_>>());
}

/// If the phone is full there is a sentence that says so. What was begun is taken away again: half a file would look like a log.
#[test]
fn e2e_debug_an_export_that_cannot_be_written_leaves_nothing() {
    let folders = Folders::new("full");
    let phone = Phone::new(&folders.model());
    let why = "the log cannot be saved: Bad file descriptor (os error 9)".to_string();
    phone.is_full(true);
    for how in [Export::Save, Export::Share] {
        assert_eq!(run(&phone, move |window| window.export(how, "")), Err(why.clone()));
    }
    assert_eq!((phone.shared_files(), phone.started()), (vec![], vec![]));
    assert_eq!(phone.log().iter().filter(|line| **line == why).count(), 2);
    phone.is_full(false);
    run(&phone, |window| window.export(Export::Save, "")).expect("a file");
    assert_eq!(phone.shared_files().len(), 1);
}

/// If the file can then not even be closed that comes of it, and is not what somebody has to know.
#[test]
fn e2e_debug_an_export_says_what_has_gone_wrong_first() {
    let folders = Folders::new("first");
    let phone = Phone::new(&folders.model());
    run(&phone, |_| ());
    phone.is_full(true);
    let before = phone.asked();
    let _ = run(&phone, |window| window.export(Export::Save, ""));
    let steps = phone.asked() - before;
    // The last twelve steps open the file, ask for its number, close it, and take it away.
    let why = |is_full: bool, step: usize| {
        phone.is_full(is_full);
        phone.refuse(step, Refusal::Throws);
        run(&phone, |window| window.export(Export::Save, "")).expect_err("no file")
    };
    for step in steps - 5..=steps {
        assert_eq!(why(true, step), "the log cannot be saved: Bad file descriptor (os error 9)");
    }
    for step in steps - 5..steps - 2 {
        let why = why(false, step);
        assert!(why.starts_with("the log cannot be saved: close: "), "{why}");
    }
}

/// All starts that are kept are in it, the last one first, and the oldest one, too: what went wrong may have done so long ago.
#[test]
fn e2e_debug_an_export_has_every_start_that_is_kept() {
    let folders = Folders::new("starts");
    // (The oldest one makes room for this one.)
    for start in 1..=8 {
        folders.has(&format!("log.{}", start - 1), format!("14:05:59.071 this is start {start}\n"));
    }
    let phone = Phone::new(&folders.model());
    run(&phone, |window| window.export(Export::Save, "")).expect("a file");
    let text = text_of(&phone.shared_files()[0]);
    let mut starts = parts(&text);
    starts.retain(|(title, _)| title.ends_with(" before this one"));
    let expected: Vec<_> = (1..=7).map(|n| (format!("{n} before this one"), format!("14:05:59.071 this is start {n}"))).collect();
    let expected: Vec<_> = expected.iter().map(|(title, line)| (title.as_str(), vec![line.as_str()])).collect();
    assert_eq!(starts, expected);
}

/// There is an end to it: a megabyte, whatever is there. Of what is too long the beginning is in it and the end, in whole lines,
/// and a line that says how much is missing.
#[test]
fn e2e_debug_an_export_is_never_too_long() {
    let folders = Folders::new("long");
    let lines = |name: &str, long: usize| -> String {
        let mut text = String::new();
        for n in 0.. {
            if text.len() >= long {
                break;
            }
            text.push_str(&format!("14:05:59.071 {name} says line {n} of many\n"));
        }
        text
    };
    let old: Vec<String> = (0..7).map(|start| lines(&format!("start {start}"), 400_000)).collect();
    for (start, text) in old.iter().enumerate() {
        folders.has(&format!("log.{start}"), text);
    }
    let (now, then) = (lines("the system", 500_000), lines("the system after a crash", 100_000));
    folders.has("system.1", &then);
    let phone = Phone::new(&Model { reader: says(&now), ..folders.model() });
    let about = "x".repeat(100_000);
    let result = run(&phone, move |window| {
        for n in 0..20_000 {
            log(format_args!("this one says line {n} of many"));
        }
        window.export(Export::Save, &about)
    });
    result.expect("a file");
    let text = text_of(&phone.shared_files()[0]);
    assert!((900_000..=1 << 20).contains(&text.len()), "{}", text.len());
    let parts = parts(&text);
    assert_eq!(parts[1].1.concat(), "x".repeat(16 << 10));
    let this = fs::read_to_string(folders.0.join("own/log.0")).expect("a text");
    // (While it was put together this start had something else to say. It is not in it, or not all of it.)
    let mut looked_at = 0;
    for (title, original) in [(5, &this), (6, &now), (7, &then), (8, &old[0]), (9, &old[1]), (10, &old[2]), (11, &old[3])] {
        let (title, lines) = &parts[title];
        let said: Vec<&str> = lines.iter().copied().filter(|line| !line.starts_with("-- ")).collect();
        let kept: usize = said.iter().map(|line| line.len() + 1).sum();
        let whole: BTreeSet<&str> = original.lines().collect();
        assert!(said.iter().all(|line| whole.contains(line)), "{title}: half a line");
        let left_out: Vec<&str> = lines.iter().copied().filter(|line| line.starts_with("-- ")).collect();
        match left_out[..] {
            [] => assert_eq!(kept, original.len(), "{title}"),
            [line] => {
                let number: usize = line.trim_matches(|c: char| !c.is_ascii_digit()).parse().expect("a number");
                assert!(
                    (original.len() - 200..=original.len()).contains(&(kept + number)),
                    "{title}: {kept} and {line} of {}",
                    original.len()
                );
                assert!(
                    original.ends_with(&format!("{}\n", said.last().expect("a line"))) || *title == "This start",
                    "{title}: not its end"
                );
                looked_at += 1;
            }
            _ => panic!("{title}: {left_out:?}"),
        }
    }
    assert!(looked_at >= 4, "{looked_at}: nothing was too long");
}

/// The middle of a long log is left out, and that is where a mark is: it is set while something moves. So all marks of all starts are
/// before all else, each below the first line of its start, and so is what went wrong. The middle says that they are not in it.
#[test]
fn e2e_debug_an_export_has_whatever_was_marked() {
    let folders = Folders::new("marks");
    let long = |name: &str, first: &str, inside: &[&str]| {
        let filler = |half: &str| (0..15_000).map(|n| format!("14:05:59.071 {name}, {half} half, line {n}\n")).collect::<String>();
        let inside: String = inside.iter().map(|line| format!("14:06:01.500 {line}\n")).collect();
        format!("14:03:12.408 {first}\n{}{inside}{}", filler("first"), filler("second"))
    };
    let first = ["Atlas 0.2.0, commit 0123abcd, starts on 2026-12-25", "Atlas 0.1.0, commit 89ef4567, starts on 2026-12-24"];
    // (An older package has written the second one. The one between them has nothing to say.)
    let marks = ["mark 1: slow, camera 1.5 2.5", "mark 1 again: --lat 1 --lon 2", "switched: air off"];
    let wrong = ["E error: the device is lost", "makes a program: the globe", "made in 12 ms"];
    folders.has("log.0", long("the last one", first[0], &[marks[0], marks[1], wrong[0]]));
    folders.has("log.1", "14:05:59.071 Atlas 0.2.0\n14:05:59.071 a remark 7: nobody has marked this\n");
    folders.has("log.2", long("an older one", first[1], &[wrong[1], marks[2], marks[0], wrong[2]]));
    let phone = Phone::new(&folders.model());
    run(&phone, |window| {
        log(format_args!("mark 1: of now"));
        window.export(Export::Save, "")
    })
    .expect("a file");
    let this = fs::read_to_string(folders.0.join("own/log.0")).expect("a text");
    let (this, now) = (this.lines().next().expect("a line"), this.lines().find(|line| line.ends_with("of now")).expect("the mark"));

    let text = text_of(&phone.shared_files()[0]);
    let parts = parts(&text);
    let of = |title: &str| &parts.iter().find(|(name, _)| *name == title).expect("this part").1;
    let at = |line: &str| format!("14:06:01.500 {line}");
    let starts = [
        format!("-- this start: {this}"),
        format!("-- 1 before this one: 14:03:12.408 {}", first[0]),
        format!("-- 3 before this one: 14:03:12.408 {}", first[1]),
    ];
    assert_eq!(*of(MARKED), [&starts[0], now, &starts[1], &at(marks[0]), &at(marks[1]), &starts[2], &at(marks[2]), &at(marks[0])]);
    assert_eq!(*of(WRONG), [&starts[1], &at(wrong[0]), &starts[2], &at(wrong[1]), &at(wrong[2])]);
    assert!(text.find(MARKED) < text.find("How it has ended before"));
    for start in ["1 before this one", "3 before this one"] {
        let left_out: Vec<&&str> = of(start).iter().filter(|line| line.starts_with("-- ")).collect();
        let [line] = left_out[..] else { panic!("{left_out:?}") };
        assert!(line.contains("What was marked and what went wrong is at the beginning"), "{line}");
        assert!(!of(start).iter().any(|line| line.contains("mark 1")), "{start}: it was to be too long");
    }
}

/// There is an end to that as well, and the newest marks are those that matter. Whatever goes wrong again and again takes no room from
/// them.
#[test]
fn e2e_debug_an_export_has_the_newest_marks() {
    let folders = Folders::new("newest");
    let lines = |begin: &str, count: usize| -> Vec<String> {
        (0..count).map(|n| format!("14:05:59.071 {begin} {n}: a line of some length")).collect()
    };
    let (marks, wrong) = (lines("mark", 1000), lines("E error", 5000));
    folders.has("log.0", format!("the first line\n{}\n{}\n", marks.join("\n"), wrong.join("\n")));
    folders.has("log.1", "14:05:59.071 mark 1: of long ago\n");
    let phone = Phone::new(&folders.model());
    run(&phone, |window| window.export(Export::Save, "")).expect("a file");
    let text = text_of(&phone.shared_files()[0]);
    let parts = parts(&text);
    for (title, all) in [(MARKED, &marks), (WRONG, &wrong)] {
        let lines = &parts.iter().find(|(name, _)| *name == title).expect("this part").1;
        let [first, kept @ .., last] = &lines[..] else { panic!("{lines:?}") };
        assert_eq!((*first, *last), ("-- 1 before this one: the first line", "-- What is older has no room here."));
        assert_eq!(kept, &all[all.len() - kept.len()..], "{title}");
        let bytes: usize = kept.iter().map(|line| line.len() + 1).sum();
        assert!((16_000..=16 << 10).contains(&bytes), "{title}: {bytes} bytes");
    }
}

/// Whatever the system, a driver or the program says: in the file is only what one can see. Nothing in it means something to a
/// terminal, or turns the direction of what follows.
#[test]
fn e2e_debug_an_export_is_text_that_one_can_see() {
    let folders = Folders::new("plain");
    let bad = "\u{1b}[2J \u{202e}txt.exe \u{0}\t\u{7}Troms\u{f8}";
    let good = "?[2J ?txt.exe ? ?Troms\u{f8}";
    folders.has("log.0", format!("14:05:59.071 file {bad}\n"));
    folders.has("system.1", format!("then {bad}\n"));
    let exits = vec![exit(5, 11, Some(bad))];
    let phone = Phone::new(&Model { exits, reader: says(&format!("now {bad}\r\n")), ..folders.model() });
    // (What it says while it starts is in the system's log as Android gives it, which has seen to that itself.)
    let result = run(&phone, move |window| window.export(Export::Save, &format!("about {bad}")));
    result.expect("a file");
    let text = text_of(&phone.shared_files()[0]);
    // (Java hands out a 0 as two bytes, which are no letter.)
    let ended = format!("status 11): {}\n", good.replace(" ? ?", " ?? ?"));
    for line in [format!("14:05:59.071 file {good}\n"), format!("now {good}?\n"), format!("about {good}\n"), ended] {
        assert!(text.contains(&line), "{line:?} in {text}");
    }
    assert!(text.chars().all(|c| c == '\n' || !c.is_control() && (c as u32) < 0x100 && c != '\u{ad}'), "{text:?}");
}

/// Where the program has no place for files the last lines are still in memory, and where Android does not remember it says so.
#[test]
fn e2e_debug_an_export_without_a_folder_has_the_last_lines() {
    let folders = Folders::new("none");
    let phone = Phone::new(&Model { folder: None, level: 29, reader: Reader::Missing(13), ..folders.model() });
    let result = run(&phone, |window| {
        log(format_args!("here I am"));
        window.export(Export::Save, "")
    });
    result.expect("a file");
    let text = text_of(&phone.shared_files()[0]);
    let parts = parts(&text);
    let [_, _, (_, ended), (title, said)] = &parts[..] else { panic!("{parts:#?}") };
    assert_eq!(ended, &["(Android remembers that from version 11 on.)"]);
    assert_eq!(*title, "What it has said last (nothing is kept in files, and the log says why)");
    assert!(said.contains(&"here I am") && said.iter().any(|line| line.starts_with("the log cannot be kept: ")), "{said:#?}");

    drop(phone);

    // One that has a place for files, but does not let a program start the reader of the system's log.
    let folders = Folders::new("nobody");
    let phone = Phone::new(&Model { reader: Reader::Missing(13), ..folders.model() });
    run(&phone, |window| window.export(Export::Save, "")).expect("a file");
    let text = text_of(&phone.shared_files()[0]);
    assert!(text.contains("\n== How it has ended before\n(Android remembers nothing.)\n"), "{text}");
    let end = "\n== What the system's log has of it now\n(it cannot be asked: Permission denied (os error 13))\n";
    assert!(text.ends_with(end), "{text}");
}

/// At each start the log says why the one before it has ended, in words, from Android 11 on. If something has gone wrong then,
/// the system is asked for its log as well, although the program itself knows of no crash. (Java is asked on the main thread, which
/// comes from there and has to go back.)
#[test]
fn e2e_debug_a_start_says_why_the_last_one_has_ended() {
    let reasons = [
        (0, 0, false, "Android does not know why"),
        (1, 9, false, "it has ended itself"),
        (2, 11, true, "a signal has ended it"),
        // (That is how a phone says that it needed the memory if it cannot say so. The program has made no mistake then, and what
        // the system's log had of a crash before that stays: it is what somebody still looks for.)
        (2, 9, false, "a signal has ended it"),
        (3, 9, false, "Android needed the memory"),
        (4, 0, true, "it has crashed in Java"),
        (5, 9, true, "it has crashed"),
        (6, 0, true, "it did not answer any more"),
        (7, 0, true, "it could not begin"),
        (8, 0, false, "a permission was changed"),
        (9, 0, false, "it took too much of something"),
        (10, 0, false, "somebody has ended it, or it was installed anew"),
        (11, 0, false, "whoever used the phone has gone"),
        (12, 0, false, "something that it needs has ended"),
        (13, 0, false, "Android has ended it for another reason"),
        (14, 0, false, "it was asked for something while it was frozen"),
        (15, 0, false, "its package was changed"),
        (16, 0, false, "its package was replaced by another one"),
        (17, 0, false, "for a reason that is new"),
    ];
    for (level, remembers) in [(29, false), (30, true)] {
        for (reason, status, is_bad, words) in reasons {
            let folders = Folders::new(&format!("why-{level}-{reason}-{status}"));
            // Only the last one is looked at.
            let phone = Phone::new(&Model { level, exits: vec![exit(reason, status, None), exit(5, 9, None)], ..folders.model() });
            run(&phone, |_| ());
            let why = format!("the last time, process 4711 ended on 2025-12-25 14:05:59: {words} (reason {reason}, status {status})");
            assert_eq!(phone.log().iter().filter(|line| **line == why).count(), usize::from(remembers), "{why}: {:#?}", phone.log());
            assert_eq!(phone.asked_for_its_log(), usize::from(is_bad && remembers), "{words}");
            assert_eq!(phone.asked() > 0, remembers, "Android {level} has nothing of that kind");
        }
    }
    // The first start of all has none before it, and Java may refuse to say.
    let mut refused = Vec::new();
    for step in 1..=20 {
        let folders = Folders::new(&format!("why-first-{step}"));
        let phone = Phone::new(&folders.model());
        phone.refuse(step, Refusal::Throws);
        run(&phone, |_| ());
        let words = "Android does not say why the program has ended the last time: ";
        refused.extend(phone.log().into_iter().find_map(|line| Some(line.strip_prefix(words)?.to_string())));
    }
    let expected = "getHistoricalProcessExitReasons: java.lang.SecurityException: nobody may call getHistoricalProcessExitReasons";
    assert!(refused.len() > 8 && refused.iter().any(|why| why == expected), "{refused:#?}");
}

/// How much the phone slows things down is one word for whoever draws a panel, and a line of the log when it changes: what
/// is slow because of that is no fault of the program.
#[test]
fn e2e_debug_the_phone_says_how_hot_it_is() {
    let says = |phone: &Phone| phone.log().into_iter().filter(|line| line.contains(" hot")).collect::<Vec<_>>();
    let folders = Folders::new("heat");
    let phone = Phone::new(&folders.model());
    let (heats, hot) = channel();
    let (asks, asked) = channel::<()>();
    let activity = phone.run(move |_| {
        let config = WindowConfig { title: "", width: 0, height: 0, high_density: true, take_focus: true };
        let window = Window::open(&config).expect("a window");
        while asked.recv().is_ok() {
            heats.send(window.heat()).expect("somebody wants to know");
        }
    });
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(Shape::new(1080, 2400, 0))]);
    let heat = || {
        asks.send(()).expect("it still runs");
        hot.recv().expect("it still runs")
    };
    assert_eq!((heat(), says(&phone)), (Some("none"), vec![]), "that a phone is not hot is no news");
    let words = ["light", "moderate", "severe", "critical", "emergency", "shutdown", "none"];
    for (step, word) in [1, 2, 3, 4, 5, 6, 0].into_iter().zip(words) {
        phone.set_heat(Some(step));
        phone.set_heat(Some(step));
        assert_eq!(heat(), Some(word));
    }
    assert_eq!(says(&phone), words.map(|word| format!("how much the phone slows things down because it is hot: {word}")));
    phone.set_heat(Some(-1));
    assert_eq!(heat(), None);
    drop(asks);
    activity.end();
    drop(phone);

    // Android 10 cannot say it, and another phone may not know.
    for (level, knows) in [(29, Some(3)), (34, None)] {
        let phone = Phone::new(&Model { level, ..folders.model() });
        phone.set_heat(knows);
        assert_eq!(run(&phone, |window| window.heat()), None);
        let expected = if level == 29 { vec![] } else { vec!["the phone does not say how hot it is (-1)".to_string()] };
        assert_eq!(says(&phone), expected);
    }
}
