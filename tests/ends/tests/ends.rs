//! How a program begins and ends that has no standard library: what it is told, what it prints, and what is
//! left to see when it fails. The program is `src/main.rs`.
//!
//! `cargo test` builds it with the standard library, which unwinds when something fails. As `atlas` ships
//! it is only in a release build: ci names one by `ATLAS_PROGRAMS` (docs/parts/sys.md).
#![forbid(unsafe_code)]

use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

/// The one that cargo built for these tests, or that of the same name in the folder that is named.
fn program() -> PathBuf {
    let built = Path::new(env!("CARGO_BIN_EXE_ends"));
    std::env::var_os("ATLAS_PROGRAMS").map_or(built.into(), |folder| Path::new(&folder).join(built.file_name().expect("a name")))
}

/// Whether that one is as it ships.
fn ships() -> bool {
    std::env::var_os("ATLAS_PROGRAMS").is_some()
}

fn run(words: &[&str]) -> Output {
    Command::new(program()).args(words).output().expect("start the program")
}

/// What a shell makes of it, which can close files. `$0` is the program.
fn by_a_shell(line: &str, words: &[&str]) -> Command {
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", line]).arg(program()).args(words);
    shell
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).expect("text")
}

/// A folder for the files of a test.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ends-{name}-{}", if ships() { "ships" } else { "test" }));
    fs::create_dir_all(&folder).expect("a folder");
    folder
}

const SIGABRT: i32 = 6;

/// What unwinds a program comes with the standard library, or by it. A Mac's system has it too, so that
/// nobody would miss it there, but on Linux and Android a program that asks for it cannot be linked.
#[test]
fn e2e_what_ships_has_nobody_to_unwind_it() {
    let bytes = fs::read(program()).expect("the program");
    let name = b"_Unwind_"; // so begin the names of all that it might ask for
    assert_eq!(bytes.windows(name.len()).any(|at| at == name), !ships());
}

#[test]
fn e2e_what_the_program_is_told_arrives() {
    let long = "ä".repeat(60_000); // Linux takes no word of 128 KB or more.
    let words = ["words", "", "two words", "Tromsø 東京 🌍", "--option=\"x\"\n", &long];
    let expected: String = words[1..].iter().map(|word| format!("{word:?}\n")).collect();
    let told = run(&words);
    assert!(told.status.success() && text(&told.stdout) == expected, "{}", text(&told.stderr));

    // A word that is no text is not taken for another one.
    let told = Command::new(program()).args(["words", "text"]).arg(OsStr::from_bytes(b"\xff.png")).output().expect("start");
    assert_eq!((told.status.code(), text(&told.stderr)), (Some(2), "error: argument 3 is no text (UTF-8)\n"));

    for (value, expected) in
        [(None, "None\n"), (Some(&b""[..]), "Some(\"\")\n"), (Some("Tromsø".as_bytes()), "Some(\"Tromsø\")\n"), (Some(b"\xff"), "None\n")]
    {
        let mut asked = Command::new(program());
        asked.env_remove("ATLAS_SAYS");
        value.map(|value| asked.env("ATLAS_SAYS", OsStr::from_bytes(value)));
        assert_eq!(text(&asked.arg("variable").output().expect("start").stdout), expected);
    }
}

/// Files that ship with it are looked for beside it, wherever it was started from and by whatever name.
#[test]
fn e2e_the_program_knows_where_it_is() {
    let (place, program) = (folder("where"), program());
    let link = place.join("a link");
    let _ = fs::remove_file(&link);
    std::os::unix::fs::symlink(&program, &link).expect("a link");
    let (beside, name) = (program.parent().expect("a folder"), program.file_name().expect("a name"));
    let same = |mut start: Command, how: &str| {
        let said = start.arg("file").output().expect("start").stdout;
        let path = Path::new(text(&said).trim_end_matches('\n'));
        assert!(path.is_absolute(), "{how}: {path:?}");
        assert_eq!(path.canonicalize().expect("a file"), program.canonicalize().expect("the program"), "{how}");
    };
    same(Command::new(&program), "by its whole path");
    same(Command::new(&link), "by a link");
    let mut start = Command::new("/bin/sh");
    start.current_dir(beside).args(["-c", "exec ./\"$0\" \"$@\""]).arg(name);
    same(start, "from its folder");
    let mut start = Command::new("/bin/sh");
    start.current_dir(&place).env("PATH", beside).args(["-c", "exec \"$0\" \"$@\""]).arg(name);
    same(start, "by the path that is looked through");
}

#[test]
fn e2e_the_program_says_how_it_went() {
    for code in [0, 1, 2, 77, 255] {
        assert_eq!(run(&["ends", &code.to_string()]).status.code(), Some(code));
    }
}

/// Nothing is kept back that would be missing if the program ends early, and nothing is lost if whoever
/// reads is slow.
#[test]
fn e2e_all_that_is_printed_arrives() {
    let expected = (0..30_000).map(|n| format!("line {n}\n")).collect::<String>() + "end";
    let slow = |words: &[&str]| {
        let mut started = Command::new(program()).args(words).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start");
        let (mut out, mut there, mut piece) = (started.stdout.take().expect("a pipe"), Vec::new(), [0; 9973]);
        loop {
            match out.read(&mut piece).expect("read") {
                0 => break,
                count => there.extend_from_slice(&piece[..count]),
            }
            std::thread::sleep(Duration::from_micros(500));
        }
        (there, started.wait().expect("its end"))
    };
    let (there, ended) = slow(&["prints", "30000"]);
    assert!(ended.success() && text(&there) == expected);
    let (there, ended) = slow(&["prints", "30000", "and fails"]);
    assert!(ended.signal() == Some(SIGABRT) && text(&there) == expected, "{ended}");

    let file = folder("printed").join("lines.txt");
    let ended = Command::new(program()).args(["prints", "30000"]).stdout(fs::File::create(&file).expect("a file")).status();
    assert!(ended.expect("start").success() && fs::read_to_string(&file).expect("the file") == expected);
}

/// Who has read enough goes away. That is no mistake, and nothing that ends the program. That a disk is
/// full is one.
#[test]
fn e2e_nobody_has_to_listen() {
    // It waits for a line, and by then nobody reads the pipe any more.
    let unheard = |words: &[&str], out: bool| {
        let mut start = by_a_shell("read go; exec \"$0\" \"$@\"", words);
        start.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut started = start.spawn().expect("start");
        if out {
            drop(started.stdout.take())
        } else {
            drop(started.stderr.take())
        }
        started.stdin.take().expect("a pipe").write_all(b"go\n").expect("it waits for this");
        started.wait_with_output().expect("its end")
    };
    let ended = unheard(&["prints", "30000"], true);
    assert_eq!((ended.status.code(), text(&ended.stderr)), (Some(0), ""));
    assert_eq!(unheard(&["complains", "5"], false).status.code(), Some(5));

    // What cannot be written to.
    let ended = by_a_shell("exec \"$0\" \"$@\" 1</dev/null", &["prints", "3"]).output().expect("start");
    assert_eq!((ended.status.code(), text(&ended.stderr)), (Some(1), "error: standard output: Bad file descriptor (os error 9)\n"));
    let ended = by_a_shell("exec \"$0\" \"$@\" 2</dev/null", &["complains", "5"]).output().expect("start");
    assert_eq!(ended.status.code(), Some(5));
    if Path::new("/dev/full").exists() {
        let ended = by_a_shell("exec \"$0\" \"$@\" >/dev/full", &["prints", "3"]).output().expect("start");
        assert_eq!(
            (ended.status.code(), text(&ended.stderr)),
            (Some(1), "error: standard output: No space left on device (os error 28)\n")
        );
    }
}

/// The next file that is opened must not get the number that is printed on.
#[test]
fn e2e_files_that_are_closed_at_the_start_are_there() {
    let place = folder("closed");
    let (file, into) = (place.join("file"), place.join("into"));
    fs::write(&file, b"x").expect("write");
    let words = ["opens", file.to_str().expect("letters"), into.to_str().expect("letters")];
    for closed in ["", "0<&-", "1>&-", "2>&-", "0<&- 1>&-", "1>&- 2>&-", "0<&- 2>&-", "0<&- 1>&- 2>&-"] {
        let _ = fs::remove_file(&into);
        let ended = by_a_shell(&format!("exec \"$0\" \"$@\" {closed}"), &words).output().expect("start");
        assert_eq!((ended.status.code(), text(&ended.stderr)), (Some(0), ""), "{closed}");
        assert_eq!(text(&ended.stdout), if closed.contains('1') { "" } else { "on standard output\n" }, "{closed}");
        let number = fs::read_to_string(&into).expect("what it wrote");
        let number = number.strip_prefix("File(").and_then(|n| n.strip_suffix(")")).expect("a file");
        assert!(number.parse::<i32>().expect("a number") > 2, "{closed}: it opened file {number}");
    }
}

/// One line says what and where, whatever else is wrong, and whoever started the program sees that it did
/// not end by itself.
#[test]
fn e2e_a_failure_says_what_and_where() {
    let source = include_str!("../src/main.rs");
    // Where a text stands in the program: `line:column`.
    let place = |what: &str| {
        let at = source.find(what).expect("in the program");
        let line = source[..at].lines().count();
        format!("{line}:{}", at - source[..at].rfind('\n').expect("a line"))
    };
    let fails = |how: &[&str]| {
        let ended = run(&[&["fails"], how].concat());
        assert_eq!((ended.status.signal(), text(&ended.stdout)), (Some(SIGABRT), ""), "{how:?}");
        text(&ended.stderr).to_string()
    };
    let (once, thread) = (place("panic!(\"this is wrong: {}\", 7),"), place("panic!(\"this is wrong: {}\", 7)),"));
    // This one comes while the program says what else is wrong. It is the one that has to be looked for.
    let twice = place("panic!(\"and that failed too\")");
    let source = "tests/ends/src/main.rs";
    if ships() {
        assert_eq!(fails(&[]), format!("failed at {source}:{once}: this is wrong: 7\n"));
        assert_eq!(fails(&["in a thread"]), format!("failed at {source}:{thread}: this is wrong: 7\n"));
        assert_eq!(fails(&["twice"]), format!("failed at {source}:{twice}: and that failed too\n"));
        let memory = fails(&["for memory"]);
        assert!(memory.starts_with("failed at ") && memory.ends_with(&format!(": memory allocation of {} bytes failed\n", isize::MAX)));
        assert_eq!(memory.lines().count(), 1, "{memory}");
    } else {
        // The standard library says it in its own way.
        for (how, at, what) in [("", once, "this is wrong: 7"), ("in a thread", thread, "this is wrong: 7"), ("twice", twice, "failed too")]
        {
            let said = fails(if how.is_empty() { &[] } else { std::slice::from_ref(&how) });
            assert!(said.contains(what) && said.contains(&format!("{source}:{at}")), "{how}: {said}");
        }
        assert!(fails(&["for memory"]).contains(&format!("memory allocation of {} bytes failed", isize::MAX)));
    }
}

/// What lies behind the end of a stack is nobody's, so that the system ends the program there.
#[test]
fn e2e_a_stack_that_is_used_up_ends_the_program() {
    for how in [&["stack"][..], &["stack", "in a thread"]] {
        let ended = run(how);
        // SIGBUS and SIGSEGV
        assert!(matches!(ended.status.signal(), Some(7 | 10 | 11)), "{how:?}: {} {}", ended.status, text(&ended.stdout));
    }
}
