//! What the system's log has of a crash, which the debug package asks for (docs/parts/debug.md). The phone is the stand-in that
//! `android.rs` has, too, and what reads its log is played as well.
#![forbid(unsafe_code)]

use atlas_window::android::stand_in::{Do, Model, Phone, Reader};
use atlas_window::log;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

/// Longer than anything here takes on a busy machine.
const TOO_LONG: Duration = Duration::from_secs(30);

const LINES: &str = "\
--------- beginning of crash
12-25 14:05:59.071 12345 12367 F libc    : Fatal signal 11 (SIGSEGV), code 1 (SEGV_MAPERR), fault addr 0x8 in tid 12367 (atlas)
12-25 14:05:59.112 12399 12399 F DEBUG   : backtrace:
12-25 14:05:59.112 12399 12399 F DEBUG   :       #00 pc 000000000009abcd  /vendor/lib64/hw/vulkan.of-a-phone.so
";

fn say_so() {
    assert!(log(format_args!("here I am")), "there is a phone");
}

/// The folder of a phone, which goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("atlas-system-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        Self(folder)
    }

    fn phone(&self, reader: Reader) -> Phone {
        Phone::new(&Model { folder: Some(self.0.clone()), reader, ..Model::default() })
    }

    /// A start of the program that ends as it should, or crashes, but not at once: its first activity has come to its end by then.
    /// What Android's log has of it, and how often it was asked for that.
    fn start(&self, reader: Reader, crashes: bool) -> (Vec<String>, usize) {
        let phone = self.phone(reader);
        for crashes in [false, crashes] {
            let activity = phone.run(move |_| {
                say_so();
                if crashes {
                    atlas_window::debug::crash();
                }
            });
            activity.does(Do::Start);
            activity.end();
        }
        // (Whoever asks may still be at it.)
        phone.ends();
        (phone.log(), phone.asked_for_its_log())
    }

    fn kept(&self) -> Option<String> {
        fs::read_to_string(self.0.join("system.1")).ok()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn says(lines: &str) -> Reader {
    Reader::Says { lines: lines.into(), looks: 3, status: 0 }
}

/// The start after a crash asks, and that is kept until there is another one. No other start asks.
#[test]
fn e2e_debug_after_a_crash_the_system_is_asked_for_its_log() {
    let folder = Folder::new("after");
    let done = "what the system's log has of the crash is kept".to_string();
    for (crashes, has_crashed, kept) in [
        (false, false, None),
        (true, false, None),
        (false, true, Some("one")),
        (true, false, Some("one")),
        (true, true, Some("two")),
        (false, true, Some("three")),
    ] {
        let lines = kept.map(|which| format!("{which}\n{LINES}"));
        let (log, asked) = folder.start(says(lines.as_deref().unwrap_or("nobody has asked for this")), crashes);
        assert_eq!((asked, log.contains(&done)), (usize::from(has_crashed), has_crashed), "{log:#?}");
        assert_eq!(folder.kept(), lines, "{crashes} {has_crashed} {kept:?}");
    }
}

/// Nothing waits for the one that is asked, and if it does not end it is ended.
#[test]
fn e2e_debug_nothing_waits_for_the_systems_log() {
    let folder = Folder::new("hangs");
    folder.start(says(""), true);
    let phone = folder.phone(Reader::Hangs { lines: "half a line".into() });
    let (goes_on, may_go_on) = channel();
    // The first look at how far it is waits until the program has come and gone.
    phone.in_the_next("waitpid", move || may_go_on.recv_timeout(TOO_LONG).expect("the program waits for it"));
    let activity = phone.run(|_| say_so());
    activity.does(Do::Start);
    activity.end();
    assert!(phone.log().contains(&"here I am".to_string()));
    goes_on.send(()).expect("it still waits");
    phone.ends();
    let said = "what the system's log has of the crash is not known: it was not done after 2 seconds".to_string();
    assert_eq!((phone.log().last(), folder.kept()), (Some(&said), Some("half a line".to_string())));
}

/// Nobody has seen every phone. Where the log cannot be read the program says why, and goes on.
#[test]
fn e2e_debug_a_phone_need_not_have_a_reader_of_its_log() {
    let folder = Folder::new("missing");
    folder.start(says(""), true);
    let of_another_kind = Reader::Says { lines: "logcat: unknown option\n".into(), looks: 0, status: 1 << 8 };
    for (reader, why) in [
        (Reader::Missing(13), "it cannot be asked: Permission denied (os error 13)"),
        (Reader::Says { lines: String::new(), looks: 1, status: 127 << 8 }, "there is nobody to ask"),
        (of_another_kind, "it has ended with 0x100"),
    ] {
        let (log, _) = folder.start(reader, true);
        assert!(log.contains(&format!("what the system's log has of the crash is not known: {why}")), "{log:#?}");
        assert!(log.contains(&"here I am".to_string()));
    }
}

/// If the system has forgotten how the reader has ended, the log does not say that all is well. What there is stays.
#[test]
fn e2e_debug_nobody_may_know_how_the_reader_has_ended() {
    let folder = Folder::new("lost");
    folder.start(says(""), true);
    let (log, _) = folder.start(Reader::Lost { lines: "all of it, or half".into() }, true);
    let said = "what the system's log has of the crash is not known: nobody knows how it has ended".to_string();
    assert!(log.contains(&said) && !log.contains(&"what the system's log has of the crash is kept".to_string()), "{log:#?}");
    assert_eq!(folder.kept().as_deref(), Some("all of it, or half"));
}
