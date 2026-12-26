//! What the debug package does when a start has not gone well (docs/parts/debug.md): the next one knows, and can say so in a page
//! that is painted by hand, without the GPU. The phone is the stand-in that `android.rs` has, too.
#![forbid(unsafe_code)]

use atlas_measure::{AllocScope, CountingAlloc, heap_tracking_active};
use atlas_window::android::stand_in::{Activity, Crash, Do, Exit, Fingers, Model, Phone, Reader, Shape, Sheet, window_at};
use atlas_window::debug::{Export, LONG_ENOUGH, last_start_failed};
use atlas_window::{Event, Window, WindowConfig, log, log_error};
use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// Longer than anything here takes on a busy machine.
const TOO_LONG: Duration = Duration::from_secs(30);
const NEVER: Option<Duration> = Some(Duration::MAX);
const AT_ONCE: Option<Duration> = Some(Duration::ZERO);

const UPRIGHT: Shape = Shape { width: 720, height: 1280, turns: 0 };

/// The folder of a phone, which goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("atlas-start-{}-{name}", std::process::id()));
        for part in ["own", "shared"] {
            fs::create_dir_all(folder.join(part)).expect("a folder");
        }
        Self(folder)
    }

    fn model(&self, long_enough: Option<Duration>) -> Model {
        let folder = |name| Some(self.0.join(name));
        Model { folder: folder("own"), shared: folder("shared"), long_enough, ..Model::default() }
    }

    /// What is there if the process is gone from one moment to the next.
    fn as_it_is(&self) -> Self {
        static COPIES: AtomicUsize = AtomicUsize::new(0);
        let copy = Self(self.0.with_extension(COPIES.fetch_add(1, Ordering::Relaxed).to_string()));
        fs::create_dir_all(copy.0.join("own")).expect("a folder");
        for file in fs::read_dir(self.0.join("own")).expect("a folder") {
            let file = file.expect("a file");
            fs::copy(file.path(), copy.0.join("own").join(file.file_name())).expect("a file");
        }
        copy
    }

    /// What the next start in another process knows of the last one here, and the one after that.
    fn next_two(&self) -> [Option<String>; 2] {
        [(); 2].map(|()| {
            let phone = Phone::new(&self.model(NEVER));
            let (activity, says) = start(&phone, |_| ());
            activity.end();
            says
        })
    }

    /// The file by which a start says how it goes.
    fn says(&self) -> String {
        fs::read_to_string(self.0.join("own/starting")).expect("it is there from the beginning")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Starts a program. What it knows of the last start comes first, and then it does this.
fn start(phone: &Phone, program: impl FnOnce(&str) + Send + 'static) -> (Activity<'_>, Option<String>) {
    let (tell, told) = channel();
    let activity = phone.run(move |options| {
        tell.send(last_start_failed()).expect("somebody wants to know");
        program(options);
    });
    (activity, told.recv_timeout(TOO_LONG).expect("the program begins"))
}

fn window() -> Window {
    Window::open(&WindowConfig { title: "", width: 0, height: 0, high_density: false, take_focus: true }).expect("a window")
}

/// Waits until it is so.
fn until(what: &str, is_so: impl Fn() -> bool) {
    let end = Instant::now() + TOO_LONG;
    while !is_so() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Whether the system wants the program to end.
fn is_over(window: &mut Window) -> bool {
    let mut is_over = false;
    window.poll(|event| is_over |= event == Event::CloseRequested);
    is_over
}

/// Shows so many pictures, says when it has, and sleeps until its end.
fn shows(pictures: usize) -> (impl FnOnce(&str) + Send + 'static, Receiver<()>) {
    let (tell, told) = channel();
    let program = move |_: &str| {
        let mut window = window();
        (0..pictures).for_each(|_| window.picture_shown());
        tell.send(()).expect("somebody wants to know");
        while !is_over(&mut window) {
            window.follow_surface(|_| Ok::<(), String>(())).expect("nothing can go wrong");
            window.wait(TOO_LONG);
        }
    };
    (program, told)
}

/// A driver that crashes, or a phone on which nothing goes on, ends the program before it can say anything. The next start knows
/// that, and what was said last. The one after that is one like any other.
#[test]
fn e2e_debug_a_start_that_was_cut_off_is_known_to_the_next_one() {
    let mistake = "It has crashed: signal 11 (SIGSEGV), code 1, address 0x0000000000000008, in thread ";
    // How many pictures there were, whether it has crashed then, how long it takes until a start has gone well, and what is known.
    for (pictures, crashes, long_enough, known) in [
        (0, true, AT_ONCE, Some(mistake)),
        (0, false, AT_ONCE, Some("The last that it has said: has a window of 720 x 1280")),
        (9, true, NEVER, Some(mistake)),
        (1, false, NEVER, Some("The last that it has said: has a window of 720 x 1280")),
        (1, true, AT_ONCE, None),
        (1, false, AT_ONCE, None),
    ] {
        let folder = Folder::new("cut off");
        let phone = Phone::new(&folder.model(long_enough));
        let (program, is_there) = shows(pictures);
        let (activity, before) = start(&phone, program);
        assert_eq!(before, None, "the very first one");
        activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
        is_there.recv_timeout(TOO_LONG).expect("it has begun");
        if crashes {
            phone.crash(&Crash::on_purpose());
        }
        let left = folder.as_it_is();
        activity.end();
        drop(phone);
        let [next, after_that] = left.next_two();
        assert_eq!((next.is_some(), after_that), (known.is_some(), None), "{pictures} {crashes} {long_enough:?}");
        let (next, known) = (next.unwrap_or_default(), known.unwrap_or_default());
        assert!(next.starts_with(known), "{next}");
        // Here it has come to its end as it should.
        assert_eq!(folder.next_two(), [None, None], "{pictures} {crashes} {long_enough:?}");
    }
}

/// Whoever leaves the program does not want to read the next time that it has failed, nor does whoever had it do something that it
/// has done. But if there was nothing to see when they left nobody knows why they did: then it depends on whether the program is
/// told to end. (What it has said to be wrong until then was not what has ended it.)
#[test]
fn e2e_debug_a_start_that_ends_in_good_order_has_not_failed() {
    let folder = Folder::new("good order");
    for (pictures, leaves, if_cut_off) in [
        (0, true, Some("The last that it has said: cannot be seen")),
        (1, true, None),
        (0, false, Some("The last that it has said: has a window of 720 x 1280")),
    ] {
        let phone = Phone::new(&folder.model(NEVER));
        let (program, is_there) = shows(pictures);
        let (activity, _) = start(&phone, move |options| {
            log_error(format_args!("no table of the air"));
            program(options);
        });
        activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
        is_there.recv_timeout(TOO_LONG).expect("it has begun");
        assert_eq!(folder.says(), "", "nobody can know yet");
        if leaves {
            activity.does_all(&[Do::Pause, Do::TakeWindow, Do::Stop]);
        }
        let cut_off = folder.as_it_is();
        activity.end();
        assert_eq!(folder.says(), "This start has gone well.\n", "{pictures} {leaves}");
        let (next, before) = start(&phone, |_| ());
        next.end();
        assert_eq!(before, None, "{pictures} {leaves}");
        drop(phone);
        assert_eq!(cut_off.next_two(), [if_cut_off.map(String::from), None], "{pictures} {leaves}");
    }
}

/// A program that ends by itself has done what it was to do, unless it has said that something is wrong, whether there was a picture
/// before that or not. The next start says what that was, also if it is in the same process.
#[test]
fn e2e_debug_what_a_start_has_ended_with_is_known_to_the_next_one() {
    for pictures in [0, 1] {
        let folder = Folder::new("by itself");
        let phone = Phone::new(&folder.model(NEVER));
        let ends = |says: &'static [&str]| {
            let (go, goes) = channel();
            let (activity, before) = start(&phone, move |_| {
                let mut window = window();
                goes.recv().expect("not before all of the activity is there");
                (0..pictures).for_each(|_| window.picture_shown());
                says.iter().for_each(|line| match line.strip_prefix("wrong: ") {
                    Some(line) => assert!(log_error(format_args!("{line}"))),
                    None => assert!(log(format_args!("{line}"))),
                });
            });
            activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
            go.send(()).expect("it waits");
            until("the program ends", || activity.life().finishing);
            let cut_off = folder.as_it_is();
            activity.end();
            (before, cut_off)
        };
        let (before, _) = ends(&["this is all"]);
        assert_eq!(before, None);
        let (before, cut_off) =
            ends(&["wrong: something that is over", "goes on", "wrong: error: no GPU here\nthat could do it \u{1b}[2J"]);
        assert_eq!(before, None);
        let known = "The last that it has said: error: no GPU here that could do it ?[2J".to_string();
        let (before, _) = ends(&["wrong: error: nor here"]);
        assert_eq!(before, Some(known.clone()));
        assert!(phone.log().contains(&format!("the last start has not gone well. {known}")));
        let (before, _) = ends(&[]);
        assert_eq!(before, None, "that one was there to say so, whatever has become of it");
        drop(phone);
        assert_eq!(cut_off.next_two(), [Some(known), None]);
    }
}

/// Android keeps a process, so there may be several starts in one log, and all of them but the last have said that they have ended.
/// If that one is cut off, what is said of it is not what the one before it has said, whether that was over by then or on its way out.
#[test]
fn e2e_debug_a_start_that_was_cut_off_is_not_taken_for_the_one_before_it() {
    for is_over_by_then in [true, false] {
        let folder = Folder::new("one log");
        let phone = Phone::new(&folder.model(NEVER));
        let begins = |words: &'static str| {
            let ((go, goes), (program, is_there)) = (channel(), shows(1));
            let (activity, before) = start(&phone, move |options| {
                goes.recv().expect("not before all of the activity is there");
                log(format_args!("{words}"));
                program(options);
            });
            assert_eq!(before, None);
            activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
            go.send(()).expect("it waits");
            is_there.recv_timeout(TOO_LONG).expect("it has begun");
            activity
        };
        let first = begins("this is the first start");
        first.does_all(&[Do::Pause, Do::TakeWindow, Do::Stop]);
        let second = if is_over_by_then {
            first.end();
            begins("this is the second start")
        } else {
            let second = begins("this is the second start");
            first.end();
            second
        };
        let cut_off = folder.as_it_is();
        second.end();
        drop(phone);
        assert_eq!(cut_off.next_two(), [Some("The last that it has said: this is the second start".to_string()), None]);
    }
}

/// People leave a program and start it again at once: Android may begin the new activity before the old one has ended, in the same
/// process. Nothing was wrong then, and what becomes of the old one says nothing about the new one.
#[test]
fn e2e_debug_a_start_that_is_on_its_way_out_has_not_failed() {
    let folder = Folder::new("successor");
    let phone = Phone::new(&folder.model(NEVER));
    let begins = |pictures| {
        let (program, is_there) = shows(pictures);
        let (activity, before) = start(&phone, program);
        assert_eq!(before, None);
        activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
        is_there.recv_timeout(TOO_LONG).expect("it has begun");
        activity
    };
    let first = begins(1);
    first.does(Do::Pause);
    let second = begins(0);
    first.end();
    assert_eq!(folder.says(), "", "nobody can know yet how the new one goes");
    second.end();
    assert_eq!(folder.says(), "This start has gone well.\n");
}

/// A crash comes first, for what was said before it may be long. All of it is so short that it fits on a page.
#[test]
fn e2e_debug_the_last_words_of_a_start_are_few() {
    for (words, end) in [("makes a program: the sky", "the sky"), (&*"\u{e4}".repeat(400), "\u{e4}\u{e4}")] {
        let folder = Folder::new("words");
        let phone = Phone::new(&folder.model(NEVER));
        let ((go, goes), words) = (channel(), words.to_string());
        let (activity, _) = start(&phone, move |_| {
            log(format_args!("{words}"));
            atlas_window::debug::crash();
            goes.recv().expect("not before the test has looked");
        });
        until("it crashes", || phone.crashes() == 1);
        let cut_off = folder.as_it_is();
        go.send(()).expect("it still waits");
        until("the program ends", || activity.life().finishing);
        activity.end();
        drop(phone);
        let known = cut_off.next_two()[0].clone().expect("it has failed");
        let begin = "It has crashed: signal 11 (SIGSEGV), code 1, address 0x0000000000000008, in thread ";
        assert!(known.starts_with(begin) && known.contains(". Before that it has said: ") && known.ends_with(end), "{known}");
        assert!(known.len() <= 300, "{known}");
    }
}

/// Most logs are longer than what a start reads of the one before. How that has ended is at its end: for whoever wants to know why it
/// has not gone well, and for whoever asks the system what it knows of a crash.
#[test]
fn e2e_debug_the_end_of_a_long_log_is_read() {
    for goes_well in [false, true] {
        let folder = Folder::new("long");
        let phone = Phone::new(&folder.model(AT_ONCE));
        let (go, goes) = channel();
        let (activity, _) = start(&phone, move |_| {
            let mut window = window();
            (0..200).for_each(|n| assert!(log(format_args!("makes the program {n}, and this is a line like all of the others"))));
            (0..usize::from(goes_well)).for_each(|_| window.picture_shown());
            log(format_args!("makes the program for the sky"));
            atlas_window::debug::crash();
            goes.recv().expect("not before the test has looked");
        });
        activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
        until("it crashes", || phone.crashes() == 1);
        let cut_off = folder.as_it_is();
        go.send(()).expect("it still waits");
        until("the program ends", || activity.life().finishing);
        activity.end();
        drop(phone);
        assert!(fs::metadata(cut_off.0.join("own/log.0")).expect("a log").len() > 9 << 10);
        let phone = Phone::new(&cut_off.model(NEVER));
        let (activity, before) = start(&phone, |_| ());
        activity.end();
        // (Whoever asks the system may still be at it.)
        phone.ends();
        let known = before.unwrap_or_default();
        let says_why = known.starts_with("It has crashed: ") && known.ends_with(". Before that it has said: makes the program for the sky");
        assert_eq!((says_why, phone.asked_for_its_log()), (!goes_well, usize::from(goes_well)), "{known}");
    }
}

/// A phone may get full while a program runs, and then nothing more can be written. A start that goes well takes its file away then:
/// else the next one would say that it has failed. (This test starts itself once more, on a phone that has little room for each file,
/// and none any more for this one.)
#[test]
fn e2e_debug_a_start_goes_well_on_a_phone_that_is_full() {
    const ITSELF: &str = "e2e_debug_a_start_goes_well_on_a_phone_that_is_full";
    const IS_FULL: &str = "ATLAS_WINDOW_TEST_IS_FULL";
    if std::env::var_os(IS_FULL).is_some() {
        let folder = Folder::new("full");
        let phone = Phone::new(&folder.model(NEVER));
        let (go, goes) = channel::<()>();
        let (activity, _) = start(&phone, move |_| goes.recv().expect("not before the phone is full"));
        // (By the number that it has in the program: macOS looks only at what was written through that one.)
        let path = folder.0.join("own/starting");
        let itself = fs::metadata(&path).expect("it is there").ino();
        let open = |number: i32| fs::OpenOptions::new().append(true).open(format!("/dev/fd/{number}")).ok();
        let file = (3..200).filter_map(open).find(|file| file.metadata().is_ok_and(|about| about.ino() == itself));
        let mut file = file.expect("the program has it open");
        assert!((0..2000).any(|_| file.write_all(b"x").is_err()), "there is still room");
        go.send(()).expect("it waits");
        activity.end();
        drop(phone);
        assert!(!path.exists());
        assert_eq!(folder.next_two(), [None, None]);
        return;
    }
    let mut full = std::process::Command::new("/bin/sh");
    full.args(["-c", "ulimit -f 1 && trap '' XFSZ && exec \"$0\" \"$@\""]).arg(std::env::current_exe().expect("this program"));
    let full = full.args([ITSELF, "--exact", "--nocapture"]).env(IS_FULL, "").output().expect("a shell");
    let said = [full.stdout, full.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
    assert!(full.status.success() && said[0].contains("1 passed"), "{}{}", said[0], said[1]);
}

/// What cannot be taken away says nothing: it would say so each time.
#[test]
fn e2e_debug_what_stays_there_for_ever_is_no_failure() {
    let folder = Folder::new("for ever");
    fs::create_dir(folder.0.join("own/starting")).expect("a folder");
    assert_eq!(folder.next_two(), [None, None]);
    assert!(folder.0.join("own/starting").is_dir());
}

/// While nothing moves there are no pictures. It is known all the same how a start goes after a while, and nobody is woken up for
/// that. While something moves it takes no memory. (On a busy machine it is known later, and never earlier.)
#[test]
fn e2e_debug_a_start_goes_well_after_a_while() {
    let long_enough = Duration::from_millis(60);
    for moves in [false, true] {
        let folder = Folder::new(if moves { "moves" } else { "rests" });
        let phone = Phone::new(&folder.model(Some(long_enough)));
        let ((go, goes), (tell, told)) = (channel(), channel());
        let (activity, _) = start(&phone, move |_| {
            let mut window = window();
            goes.recv().expect("all of the window is there");
            window.poll(|_| ());
            let begin = Instant::now();
            window.picture_shown();
            let scope = AllocScope::begin();
            while moves && Instant::now() < begin + long_enough * 3 {
                window.picture_shown();
            }
            let taken = scope.allocs();
            tell.send((begin, taken)).expect("somebody wants to know");
            assert!(window.wait(TOO_LONG), "nobody has woken it up");
            tell.send((Instant::now(), 0)).expect("somebody wants to know");
        });
        activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
        go.send(()).expect("it waits");
        let (begin, taken) = told.recv_timeout(TOO_LONG).expect("a picture");
        until("it goes well", || !folder.says().is_empty());
        assert!(Instant::now() >= begin + long_enough, "nobody could know yet");
        assert!(heap_tracking_active() && taken == 0, "{taken} times memory was asked for");
        assert!(told.try_recv().is_err(), "it was woken up");
        activity.does(Do::Focus(false));
        told.recv_timeout(TOO_LONG).expect("now it is awake");
        activity.end();
    }
    // On a phone that is ten seconds.
    assert_eq!(LONG_ENOUGH, Duration::from_secs(10));
    let folder = Folder::new("as ever");
    let phone = Phone::new(&folder.model(None));
    let begin = Instant::now();
    let (program, is_there) = shows(1);
    let (activity, _) = start(&phone, program);
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
    is_there.recv_timeout(TOO_LONG).expect("a picture");
    assert!(folder.says().is_empty() || Instant::now() >= begin + LONG_ENOUGH);
    activity.end();
}

/// A pixel of a page: another one at each place, and in each page.
fn pixel(page: u32, x: usize, y: usize) -> u32 {
    (0xff00_0000 | (page << 21)) ^ (y as u32 * 1080 + x as u32)
}

/// A page as a program has it: the next one comes with every touch. What it says in the end is what became of it, and until then it
/// counts how often it `looks` whether there is something to paint.
fn shows_a_page(looks: Arc<AtomicUsize>) -> (impl FnOnce(&str) + Send + 'static, Receiver<Result<bool, String>>) {
    let (tell, told) = channel();
    let program = move |_: &str| {
        let mut window = window();
        let (mut page, mut is_new, mut goes_on) = (0, true, true);
        while goes_on {
            let mut paint = |(width, height): (u32, u32), row: usize, pixels: &mut [u32]| {
                for y in 0..height as usize {
                    (0..width as usize).for_each(|x| pixels[row * y + x] = pixel(page, x, y));
                }
            };
            let result = window.paint(is_new, &mut paint);
            if result != Ok(true) {
                return tell.send(result).expect("somebody wants to know");
            }
            looks.fetch_add(1, Ordering::SeqCst);
            is_new = false;
            window.wait(TOO_LONG);
            window.poll(|event| match event {
                Event::Touch(_) => (page, is_new) = (page + 1, true),
                Event::CloseRequested => goes_on = false,
                _ => {}
            });
        }
        tell.send(Ok(true)).expect("somebody wants to know");
    };
    (program, told)
}

/// Waits for this page, and returns how many pictures there have been by then.
fn page(phone: &Phone, page: u32, (width, height): (usize, usize)) -> usize {
    let expected: Vec<u32> = (0..height).flat_map(|y| (0..width).map(move |x| pixel(page, x, y))).collect();
    let is_there = || phone.painted().is_some_and(|there| (there.size, &there.pixels) == ((width, height), &expected));
    until(&format!("page {page} of {width} x {height}"), is_there);
    phone.painted().map_or(0, |there| there.count)
}

/// A page is there without the GPU, in every window that the system gives, and in all of it, or in as many pixels as the program
/// would draw. It is painted only if there is something new. Nobody else can draw into the window then.
#[test]
fn e2e_debug_a_page_is_painted_by_hand() {
    let folder = Folder::new("page");
    let phone = after_a_crash(&folder, folder.model(None));
    let looks = Arc::new(AtomicUsize::new(0));
    let (program, told) = shows_a_page(looks.clone());
    let (activity, _) = start(&phone, program);
    let (mut finger, has_window) = (Fingers::default(), || activity.life().window.and_then(window_at));
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveQueue]);
    // The program hears of something twice, and looks each time whether there is anything to paint. After that it has seen all that
    // was there before. (The first of these looks may have begun earlier, but not the second one.)
    let looks_twice = || {
        for _ in 0..2 {
            let before = looks.load(Ordering::SeqCst);
            activity.does_all(&[Do::Focus(true), Do::Focus(false)]);
            until("it looks", || looks.load(Ordering::SeqCst) > before);
        }
    };
    activity.does_all(&[Do::GiveWindow(UPRIGHT), Do::Layout, Do::Redraw]);
    page(&phone, 0, (720, 1280));
    assert_eq!(has_window(), None, "Vulkan could still have it");
    looks_twice();
    let count = page(&phone, 0, (720, 1280));
    looks_twice();
    activity.input(finger.down(1, 100.0, 200.0));
    assert_eq!(page(&phone, 1, (720, 1280)), count + 1, "nothing was new");
    activity.reshape(UPRIGHT.turned());
    looks_twice();
    let count = page(&phone, 1, (1280, 720));
    activity.does(Do::Redraw);
    looks_twice();
    assert_eq!(page(&phone, 1, (1280, 720)), count + 1, "the system has asked for one more");
    activity.leave();
    activity.come_back(Shape::new(1440, 3120, 0));
    // (1080 x 2340 until 2026-12-25, when a program drew no more pixels across. Now it draws every one, and so does the page.)
    page(&phone, 1, (1440, 3120));
    assert_eq!(has_window(), None);
    activity.end();
    assert_eq!(told.recv_timeout(TOO_LONG), Ok(Ok(true)));
}

/// A phone after a start that has crashed before there was anything to see.
fn after_a_crash(folder: &Folder, model: Model) -> Phone {
    let phone = Phone::new(&folder.model(None));
    let (program, is_there) = shows(0);
    let (activity, _) = start(&phone, program);
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
    is_there.recv_timeout(TOO_LONG).expect("it has begun");
    phone.crash(&Crash::on_purpose());
    let cut_off = folder.as_it_is();
    activity.end();
    drop(phone);
    for file in fs::read_dir(cut_off.0.join("own")).expect("a folder") {
        let file = file.expect("a file");
        fs::copy(file.path(), folder.0.join("own").join(file.file_name())).expect("a file");
    }
    // (An empty file is copied like any other.)
    assert_eq!(folder.says(), "");
    Phone::new(&Model { long_enough: None, ..model })
}

/// What has failed may be anything that a start does before its first picture. So the page is there before the system is asked for
/// something, and then only for its log. Whoever wants to hand that on gets all of it, on the page or later. It is asked for once.
#[test]
fn e2e_debug_a_page_comes_before_everything_else() {
    for on_the_page in [true, false] {
        let folder = Folder::new("before");
        let lines: String = (0..100).map(|n| format!("the driver says {n}\n")).collect();
        let reader = Reader::Says { lines: lines.clone(), looks: 30, status: 0 };
        let exits = vec![Exit { reason: 5, status: 11, pid: 4711, moment: 1_766_667_959_071, description: None }];
        let phone = after_a_crash(&folder, Model { reader, exits, ..folder.model(None) });
        let ((go, goes), (tell, told)) = (channel(), channel());
        let (activity, before) = start(&phone, move |_| {
            let mut window = window();
            tell.send(window.heat()).expect("somebody wants to know");
            goes.recv().expect("not before the test has looked");
            assert_eq!(window.paint(true, &mut |_, _, pixels| pixels.fill(!0)), Ok(true));
            if on_the_page {
                window.export(Export::Save, "this is a page").expect("a file");
            }
        });
        assert!(before.is_some_and(|before| before.starts_with("It has crashed: signal 11 ")));
        activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
        assert_eq!(told.recv_timeout(TOO_LONG), Ok(None));
        assert_eq!((phone.asked(), phone.asked_for_its_log(), phone.painted()), (0, 0, None));
        go.send(()).expect("it waits");
        until("the page is over", || activity.life().finishing);
        assert_eq!(phone.shared_files().len(), usize::from(on_the_page), "{:#?}", phone.errors());
        activity.end();
        // The next one is like any other, also in the same process: it looks around.
        let asked = phone.asked();
        let (activity, before) = start(&phone, move |_| {
            if !on_the_page {
                window().export(Export::Save, "this is no page").expect("a file");
            }
        });
        assert!(before.is_none() && phone.asked() > asked);
        activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
        until("the program ends", || activity.life().finishing);
        activity.end();
        // And the one after that has nothing to look for any more: only an activity is new.
        let asked = phone.asked();
        let (activity, before) = start(&phone, |_| ());
        until("the program ends", || activity.life().finishing);
        activity.end();
        assert_eq!((before, phone.asked()), (None, asked));
        assert_eq!(phone.asked_for_its_log(), 2, "once because of the crash, and once for the file");
        let text = fs::read_to_string(&phone.shared_files()[0].path).expect("a text");
        let title = "== What the system's log had at the first start after the last time that something went wrong\n";
        assert!(text.contains(&format!("{title}{lines}")), "{text}");
        assert!(text.contains(": it has crashed (reason 5, status 11)"), "{text}");
    }
}

/// Where a window cannot be painted by hand the program does what it always does, and Vulkan has the window as it was given. If
/// that fails, because it has gone to the processor all the same, the next start does not try that again.
#[test]
fn e2e_debug_without_a_page_a_start_is_like_any_other() {
    let folder = Folder::new("without");
    let phone = after_a_crash(&folder, folder.model(None));
    let (tries, told) = shows_a_page(Arc::default());
    phone.has_no_canvas(1);
    let (go, goes) = channel();
    let (activity, before) = start(&phone, move |options| {
        tries(options);
        goes.recv().expect("not before the test has looked");
        log_error(format_args!("ERROR_NATIVE_WINDOW_IN_USE_KHR"));
    });
    assert!(before.is_some());
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
    assert_eq!(told.recv_timeout(TOO_LONG), Ok(Ok(false)));
    assert_eq!(activity.life().window.and_then(window_at), Some(UPRIGHT));
    let why = "nothing is painted by hand: the window has no memory for a picture: Cannot allocate memory (os error 12)";
    assert!(phone.log().contains(&why.to_string()), "{:#?}", phone.log());
    until("it looks around", || phone.asked() > 0 && phone.asked_for_its_log() == 1);
    go.send(()).expect("it waits");
    until("the program ends", || activity.life().finishing);
    activity.end();
    drop(phone);
    assert_eq!(folder.next_two(), [None, None]);
}

/// Whoever knows of the last start and shows no page all the same has a start like any other from the moment on in which the window
/// goes to Vulkan. Until then a page may still come, and nothing is asked.
#[test]
fn e2e_debug_a_start_that_shows_no_page_is_like_any_other() {
    let folder = Folder::new("none");
    let phone = after_a_crash(&folder, folder.model(None));
    let ((go, goes), (tell, told)) = (channel(), channel());
    let (activity, before) = start(&phone, move |_| {
        let window = window();
        tell.send(last_start_failed()).expect("somebody wants to know");
        goes.recv().expect("not before the test has looked");
        window.surface();
        tell.send(last_start_failed()).expect("somebody wants to know");
        window.surface();
    });
    assert!(before.is_some());
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
    assert_eq!(told.recv_timeout(TOO_LONG), Ok(before));
    assert_eq!((phone.asked(), phone.asked_for_its_log()), (0, 0));
    go.send(()).expect("it waits");
    assert_eq!(told.recv_timeout(TOO_LONG), Ok(None));
    until("the program ends", || activity.life().finishing);
    activity.end();
    phone.ends();
    assert!(phone.asked() > 0);
    assert_eq!(phone.asked_for_its_log(), 1);
}

/// A page that was there comes back as soon as the window has memory for it again. If that does not happen the program ends.
#[test]
fn e2e_debug_a_page_that_was_there_is_tried_again() {
    let folder = Folder::new("again");
    let phone = after_a_crash(&folder, folder.model(None));
    let (program, told) = shows_a_page(Arc::default());
    let (activity, _) = start(&phone, program);
    let mut finger = Fingers::default();
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveQueue, Do::GiveWindow(UPRIGHT)]);
    page(&phone, 0, (720, 1280));
    phone.has_no_canvas(2);
    activity.input(finger.down(1, 100.0, 200.0));
    page(&phone, 1, (720, 1280));
    phone.has_no_canvas(usize::MAX);
    activity.input(finger.up(1));
    let why = "the window has no memory for a picture: Cannot allocate memory (os error 12)";
    assert_eq!(told.recv_timeout(TOO_LONG), Ok(Err(why.to_string())));
    activity.end();
}

/// A window is the processor's or Vulkan's. So nothing is painted in a start that has gone its usual way already, however often somebody
/// tries, nor in one that is not there to say anything of the last one.
#[test]
fn e2e_debug_a_page_comes_first_or_not_at_all() {
    for (has_failed, goes_to_vulkan, no_canvas) in [(false, false, 0), (true, true, 0), (true, false, 1)] {
        let folder = Folder::new("first");
        let phone = if has_failed { after_a_crash(&folder, folder.model(None)) } else { Phone::new(&folder.model(None)) };
        phone.has_no_canvas(no_canvas);
        let ((go, goes), (tell, told)) = (channel(), channel());
        let (activity, before) = start(&phone, move |_| {
            let mut window = window();
            if goes_to_vulkan {
                window.surface();
            }
            tell.send([(); 3].map(|()| window.paint(true, &mut |_, _, pixels| pixels.fill(!0)))).expect("somebody wants to know");
            goes.recv().expect("not before the test has looked");
        });
        assert_eq!(before.is_some(), has_failed);
        activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
        assert_eq!(told.recv_timeout(TOO_LONG), Ok([(); 3].map(|()| Ok(false))), "{has_failed} {goes_to_vulkan}");
        assert_eq!((activity.life().window.and_then(window_at), phone.painted()), (Some(UPRIGHT), None), "Vulkan cannot have it");
        go.send(()).expect("it waits");
        until("the program ends", || activity.life().finishing);
        activity.end();
    }
}

/// What became of a picture, and what its painter was given: the size, how many pixels are from one row to the next, and how many there
/// are in all.
type Told = (Result<bool, String>, Option<((u32, u32), usize, usize)>);

/// Paints each time that the test says so, and fills all that it is given.
fn paints_when_told() -> (impl FnOnce(&str) + Send + 'static, impl Fn() -> Told) {
    let ((go, goes), (tell, told)) = (channel(), channel());
    let program = move |_: &str| {
        let mut window = window();
        while let Ok(()) = goes.recv() {
            let mut given = None;
            let result = window.paint(true, &mut |size, row, pixels| {
                given = Some((size, row, pixels.len()));
                pixels.fill(0xff12_3456);
            });
            tell.send((result, given)).expect("somebody wants to know");
        }
    };
    let paint = move || {
        go.send(()).expect("it waits");
        told.recv_timeout(TOO_LONG).expect("it paints, or says why not")
    };
    (program, paint)
}

/// Starts a program that has a window.
fn begins(phone: &Phone, program: impl FnOnce(&str) + Send + 'static) -> Activity<'_> {
    let (activity, _) = start(phone, program);
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
    activity
}

/// What a window has to say of a picture is what counts, and not what was asked for: it may have turned meanwhile. All of it is painted
/// then, up to its last pixel and no further. Where that cannot be nothing is painted at all.
#[test]
fn e2e_debug_a_page_is_what_the_window_has_room_for() {
    let sheet = |width, height, row, kind, has_memory| Some(Sheet { size: (width, height), row, kind, has_memory });
    let folder = Folder::new("room");
    let phone = after_a_crash(&folder, folder.model(None));
    let (program, paint) = paints_when_told();
    let activity = begins(&phone, program);
    // Turned, larger, smaller, with nothing between the rows, and as small as there is anything.
    for (width, height, row) in
        [(1280, 720, 1408), (1440, 3120, 1472), (100, 50, 128), (720, 1280, 720), (4096, 1, 4096), (1, 1, 64), (1, 1, 1)]
    {
        phone.gives(sheet(width, height, row, 1, true));
        let size @ (across, down) = (width as usize, height as usize);
        let given = ((width as u32, height as u32), row as usize, row as usize * (down - 1) + across);
        assert_eq!(paint(), (Ok(true), Some(given)), "{width} x {height}, {row}");
        let painted = phone.painted().expect("a picture");
        assert!(painted.size == size && painted.pixels == vec![0xff12_3456; across * down], "{width} x {height}, {row}");
    }
    // Where there was a page once it comes back as soon as it can.
    phone.gives(sheet(720, 1280, 768, 4, true));
    assert_eq!(paint(), (Ok(true), None));
    phone.gives(None);
    until("a page", || paint().1.is_some());
    drop(paint);
    until("the program ends", || activity.life().finishing);
    activity.end();
    assert_eq!(phone.faults(), [""; 0]);
    drop(phone);

    for (width, height, row, kind, has_memory) in [
        // Rows that are shorter than what one sees of them.
        (720, 1280, 719, 1, true),
        (720, 1280, 0, 1, true),
        (720, 1280, -720, 1, true),
        // 16 bits for a pixel, 24, 32 without alpha, 64, and nobody knows what.
        (720, 1280, 768, 4, true),
        (720, 1280, 768, 3, true),
        (720, 1280, 768, 2, true),
        (720, 1280, 768, 0x16, true),
        (720, 1280, 768, 0x7fa3_0c04, true),
        // Nothing.
        (0, 1280, 768, 1, true),
        (720, 0, 768, 1, true),
        (-720, 1280, 768, 1, true),
        (720, -1, 768, 1, true),
        (720, 1280, 768, 1, false),
    ] {
        let what = format!("{width} x {height} pixels of kind {kind}, {row} in a row");
        let folder = Folder::new("no room");
        let phone = after_a_crash(&folder, folder.model(None));
        let (program, paint) = paints_when_told();
        phone.gives(sheet(width, height, row, kind, has_memory));
        let activity = begins(&phone, program);
        assert_eq!(paint(), (Ok(false), None), "{what}");
        drop(paint);
        until("the program ends", || activity.life().finishing);
        activity.end();
        assert!(phone.log().contains(&format!("nothing is painted by hand: the window wants {what}")), "{what}: {:#?}", phone.log());
        assert_eq!(phone.faults(), [""; 0], "{what}");
    }
}
