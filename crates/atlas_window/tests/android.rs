//! The Android side, driven by a stand-in for Android (`src/android/stand_in.rs`): what the system
//! calls, in the usual orders and in random ones, and what a program sees of it.
//!
//! The program here draws nothing. It keeps to what `Window` asks of a program, and says what it
//! does. The real one, with Vulkan, is in `crates/atlas_android/tests`.
#![forbid(unsafe_code)]

use atlas_measure::{AllocScope, CountingAlloc, heap_tracking_active};
use atlas_sys::Path;
use atlas_window::android::stand_in::{
    Activity, Do, Fingers, Input, KEYCODE_BACK, Life, Model, Packed, Phone, SOURCE_JOYSTICK, Shape, code_from_key,
};
use atlas_window::ndk::{AKEY_EVENT_ACTION_DOWN, AKEY_EVENT_ACTION_UP, AMOTION_EVENT_ACTION_MOVE, AWINDOW_FLAG_KEEP_SCREEN_ON};
use atlas_window::{Event, Key, Phase, Shipped, Touch, Window, WindowConfig, WindowError};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const CONFIG: WindowConfig = WindowConfig { title: "", width: 0, height: 0, high_density: true, take_focus: true };
const UPRIGHT: Shape = Shape { width: 1080, height: 2400, turns: 0 };
/// Long enough for whatever has to happen, on a machine that others use too: so many looks, and for so
/// long each time. (If all of this has to stand still for a while then only one of them is over.)
const LOOKS: u32 = 200;
const LOOK: Duration = Duration::from_millis(100);
/// Long enough for something that must not happen to happen.
const A_MOMENT: Duration = Duration::from_millis(100);

/// What the program has seen and done.
#[derive(Clone, Debug, Default)]
struct Seen {
    options: String,
    events: Vec<Event>,
    /// How often it has looked, and how many pictures it has begun.
    rounds: u64,
    begun: u64,
    /// Whether it has a surface, and how many it has had.
    attached: bool,
    surfaces: u32,
    /// Size and density of each picture.
    pictures: Vec<((u32, u32), f64)>,
    refresh_rate: f64,
    refresh: Option<Duration>,
    visible: bool,
    /// What it has found that somebody before it had kept, and the last round that it has kept itself.
    found: Option<Vec<u8>>,
    kept: u64,
    /// It is to stop between looking for its surface and beginning a picture, and has. Once more
    /// it may go on, as far as there.
    stop: bool,
    stopped: bool,
    once_more: bool,
    /// Why it has ended.
    ended: Option<String>,
}

#[derive(Default)]
struct Inside {
    seen: Mutex<Seen>,
    news: Condvar,
    /// Whoever holds one of these stops the program there: before its first round, while it draws a
    /// picture, and when it has nothing more to do than to end.
    starting: Mutex<()>,
    drawing: Mutex<()>,
    ending: Mutex<()>,
    /// How many of the next surfaces cannot be made, and how many of the next pictures lose theirs.
    failures: AtomicU32,
    losses: AtomicU32,
    /// While it has none it sleeps for an hour, unless something happens, and not for a moment.
    patient: AtomicBool,
    /// It wants the screen to stay on.
    awake: AtomicBool,
    /// It ends of its own accord, or breaks down.
    enough: AtomicBool,
    breaks: AtomicBool,
}

#[derive(Clone, Default)]
struct Program(Arc<Inside>);

fn hold<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits until it is so.
fn within(what: &str, done: impl Fn() -> bool) {
    let mut looks = 0;
    while !done() {
        looks += 1;
        assert!(looks < 100 * LOOKS, "it does not come to this: {what}");
        std::thread::sleep(LOOK / 100);
    }
}

impl Program {
    fn note(&self, change: impl FnOnce(&mut Seen)) {
        change(&mut hold(&self.0.seen));
        self.0.news.notify_all();
    }

    fn seen(&self) -> Seen {
        hold(&self.0.seen).clone()
    }

    /// Waits until the program has seen or done this.
    fn until(&self, what: &str, done: impl Fn(&Seen) -> bool) -> Seen {
        let (mut seen, mut looks) = (hold(&self.0.seen), 0);
        while !done(&seen) {
            looks += 1;
            assert!(looks <= LOOKS, "it does not come to this: {what}\n{seen:#?}");
            seen = self.0.news.wait_timeout_while(seen, LOOK, |seen| !done(seen)).unwrap_or_else(PoisonError::into_inner).0;
        }
        seen.clone()
    }

    /// What it has seen when the system has its picture, which is `right`. The system waits for that
    /// for a second. Where others keep the machine busy that may be too short: then the log says
    /// so, and the picture has to come all the same.
    fn shown(&self, phone: &Phone, right: impl Fn(&Seen) -> bool) -> Seen {
        let seen = self.seen();
        assert!(right(&seen) || late(phone) > 0, "the system has waited, and people see {:?}", seen.pictures.last());
        self.until("the right picture", right)
    }

    /// Has it stop between two looks at what the system has said, however long that takes. Returns
    /// what it has seen until then.
    fn interrupt(&self) -> Seen {
        self.note(|seen| seen.stop = true);
        self.until("it has stopped", |seen| seen.stopped)
    }

    fn go_on(&self) {
        self.note(|seen| seen.stop = false);
    }

    /// Stops here for as long as it is to.
    fn stop(&self) {
        let mut seen = hold(&self.0.seen);
        while seen.stop && !seen.once_more {
            seen.stopped = true;
            self.0.news.notify_all();
            seen = self.0.news.wait(seen).unwrap_or_else(PoisonError::into_inner);
        }
        (seen.stopped, seen.once_more) = (false, false);
    }

    fn start<'a>(&self, phone: &'a Phone) -> Activity<'a> {
        self.start_again(phone, &[])
    }

    /// In the place of an activity that has left this.
    fn start_again<'a>(&self, phone: &'a Phone, left: &[u8]) -> Activity<'a> {
        let program = self.clone();
        phone.run_again(left, move |options| program.run(options))
    }

    fn run(&self, options: &str) {
        self.note(|seen| seen.options = options.into());
        let why = self.live().err().unwrap_or("asked to".into());
        drop(hold(&self.0.ending));
        self.note(|seen| (seen.attached, seen.ended) = (false, Some(why)));
    }

    fn live(&self) -> Result<(), String> {
        let mut window = Window::open(&CONFIG).map_err(|why| why.to_string())?;
        let _ = window.surface(); // from here on it has one
        if self.0.awake.load(Ordering::Relaxed) {
            window.keep_screen_on();
        }
        self.note(|seen| (seen.attached, seen.surfaces, seen.found) = (true, 1, window.kept()));
        drop(hold(&self.0.starting));
        loop {
            let mut quit = self.0.enough.load(Ordering::Relaxed);
            window.poll(|event| {
                quit |= event == Event::CloseRequested;
                self.note(|seen| seen.events.push(event));
            });
            assert!(!self.0.breaks.load(Ordering::Relaxed), "as asked");
            if quit {
                return Ok(());
            }
            // Every round has something new to keep: its number.
            let round = hold(&self.0.seen).rounds + 1;
            window.keep(&round.to_le_bytes());
            self.note(|seen| seen.kept = round);
            let is_one_of = |next: &AtomicU32| next.load(Ordering::Relaxed) > 0 && next.fetch_sub(1, Ordering::Relaxed) > 0;
            let there = window.follow_surface(|surface| {
                let fails = surface.is_some() && is_one_of(&self.0.failures);
                self.note(|seen| {
                    assert!(seen.attached != surface.is_some(), "the same twice");
                    seen.attached = surface.is_some() && !fails;
                    seen.surfaces += u32::from(surface.is_some());
                });
                if fails { Err("no surface") } else { Ok(()) }
            })?;
            self.note(|seen| {
                seen.rounds += 1;
                (seen.refresh_rate, seen.visible) = (window.refresh_rate(), window.is_visible());
                seen.refresh = window.refresh();
            });
            self.stop();
            if !there {
                let patient = self.0.patient.load(Ordering::Relaxed);
                window.wait(Duration::from_millis(if patient { 3_600_000 } else { 20 }));
            } else if window.wants_picture() {
                self.note(|seen| seen.begun += 1);
                drop(hold(&self.0.drawing));
                if is_one_of(&self.0.losses) {
                    self.note(|seen| seen.attached = false);
                    if !window.surface_lost(format_args!("as asked")) {
                        return Err("lost".into());
                    }
                    continue;
                }
                self.note(|seen| seen.pictures.push((window.size(), window.density())));
                window.picture_shown();
            } else {
                window.wait(Duration::from_millis(200));
            }
        }
    }
}

/// How often the system did not wait until there was a picture.
fn late(phone: &Phone) -> usize {
    phone.log().iter().filter(|line| line.contains("later than the system would like")).count()
}

fn size(shape: Shape) -> (u32, u32) {
    (shape.width as u32, shape.height as u32)
}

/// The last picture is of this size.
fn is_of(shape: Shape) -> impl Fn(&Seen) -> bool {
    move |seen| seen.pictures.last().is_some_and(|(s, _)| *s == size(shape))
}

#[test]
fn e2e_activity_starts_shows_a_picture_and_ends() {
    let phone = Phone::new(&Model { options: "--measure --tier 2".into(), dots: 420, ..Model::default() });
    let program = Program::default();
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    // The system asked for a picture, and `open` returned: people see it.
    let seen = program.shown(&phone, |seen| !seen.pictures.is_empty());
    assert_eq!(seen.options, "--measure --tier 2");
    assert_eq!(seen.pictures.last(), Some(&((1080, 2400), 2.625)), "420 dots per inch are 2.625 pixels to a point");
    assert_eq!(seen.surfaces, 1, "`surfaceChanged` says nothing new after `surfaceCreated`");
    assert!(program.until("it is seen", |seen| seen.visible).ended.is_none());
    activity.does_all(&[Do::Focus(false), Do::Pause, Do::Stop]);
    let ending = hold(&program.0.ending);
    let ends = activity.begin(Do::Destroy);
    assert!(!ends.returns_within(A_MOMENT), "the program has not ended, and nothing that it uses may go");
    drop(ending);
    ends.wait();
    let seen = program.seen();
    assert_eq!(seen.events.last(), Some(&Event::CloseRequested));
    assert_eq!(seen.ended.as_deref(), Some("asked to"));
    assert!(!activity.life().finishing, "there was no need to ask");
    assert_eq!(phone.windows(), 0, "all is given back");
    let log = phone.log().join("\n");
    for line in
        ["starts on API level 34, 2.625 pixels to a point, options \"--measure --tier 2\"", "has a window of 1080 x 2400", "is gone"]
    {
        assert!(log.contains(line), "{line} is not in\n{log}");
    }
}

/// The heart of the matter: nothing may be drawn into a window once the call that takes it away
/// has returned.
#[test]
fn e2e_activity_waits_until_the_program_has_let_go() {
    let phone = Phone::new(&Model::default());
    let program = Program::default();
    let activity = program.start(&phone);
    // Before its first round, as while the engine is being built.
    let starting = hold(&program.0.starting);
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveQueue, Do::GiveWindow(UPRIGHT)]);
    program.until("it has the window", |seen| seen.attached);
    let taken = activity.begin(Do::TakeWindow);
    assert!(!taken.returns_within(A_MOMENT), "the program has the window still");
    assert!(program.seen().attached);
    drop(starting);
    taken.wait();
    assert!(!program.seen().attached);
    // In the middle of a picture.
    let drawing = hold(&program.0.drawing);
    activity.does(Do::GiveWindow(UPRIGHT));
    program.until("it has the next one", |seen| seen.surfaces == 2);
    let taken = activity.begin(Do::TakeWindow);
    assert!(!taken.returns_within(A_MOMENT), "a picture is being drawn into it");
    drop(drawing);
    taken.wait();
    assert!(!program.seen().attached);
    // At rest, and when it is replaced by another within one call.
    activity.does(Do::GiveWindow(UPRIGHT));
    program.until("it has a picture", |seen| seen.surfaces == 3 && seen.pictures.len() == 2);
    activity.does(Do::ReplaceWindow(UPRIGHT));
    program.until("it has the last one", |seen| seen.surfaces == 4 && seen.pictures.len() == 3);
    activity.does(Do::TakeWindow);
    assert!(!program.seen().attached);
}

#[test]
fn e2e_activity_ends_before_there_was_a_window() {
    let phone = Phone::new(&Model::default());
    let program = Program::default();
    let activity = program.start(&phone);
    activity.does(Do::Start);
    assert!(program.seen().ended.is_none());
    activity.end();
    let why = program.seen().ended.expect("it has ended");
    assert!(why.contains("the activity ended before it had one"), "{why}");
}

/// What the system waits for is a picture that was begun after it asked, in the window as it is
/// then. But it does not wait for ever.
#[test]
fn e2e_activity_has_a_picture_when_the_system_asks_for_one() {
    let phone = Phone::new(&Model::default());
    let program = Program::default();
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    let before = program.shown(&phone, is_of(UPRIGHT)).pictures.len();
    for n in 1..=5 {
        activity.does(Do::Redraw);
        let seen = program.shown(&phone, |seen| seen.pictures.len() >= before + n);
        assert_eq!(seen.pictures.len(), before + n, "one for each time, also when nothing has changed");
    }
    // The phone was turned, and nobody has said so yet.
    let turned = UPRIGHT.turned();
    activity.does(Do::Shape(turned));
    activity.does(Do::Redraw);
    program.shown(&phone, is_of(turned));
    // Now it is turned back while the program is about to draw. What it draws then still has the
    // old size, and that is not what the system waits for.
    let (says, before) = (|what: &str| phone.log().iter().any(|line| line.contains(what)), late(&phone));
    program.interrupt();
    activity.does(Do::Shape(UPRIGHT));
    let asked = activity.begin(Do::Redraw);
    within("somebody has looked at its size", || says("has a window of 1080 x 2400 now"));
    program.note(|seen| seen.once_more = true);
    program.until("it has gone on, and has the new one", |seen| seen.stopped && !seen.once_more && seen.surfaces == 3);
    assert!(!asked.returns_within(A_MOMENT) || late(&phone) > before, "nothing was drawn into the window as it is now");
    program.go_on();
    asked.wait();
    program.until("it has", is_of(UPRIGHT));
    // One that was begun before does not count.
    let drawing = hold(&program.0.drawing);
    let first = activity.begin(Do::Redraw);
    assert!(!first.returns_within(A_MOMENT));
    drop(drawing);
    first.wait();
    // A program that hangs does not take the system with it.
    let (drawing, before) = (hold(&program.0.drawing), late(&phone));
    let begin = Instant::now();
    activity.does(Do::Redraw);
    let waited = begin.elapsed();
    assert!(waited >= Duration::from_millis(990), "{waited:?}");
    assert_eq!(late(&phone), before + 1);
    drop(drawing);
    activity.does(Do::Redraw);
    assert_eq!(program.seen().surfaces, 3);
}

/// Android tells of a new size by one call or by another, and sometimes only by a third.
#[test]
fn e2e_activity_follows_the_size_of_its_window() {
    let phone = Phone::new(&Model::default());
    let program = Program::default();
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    let turned = UPRIGHT.turned();
    let is = |shape: Shape, surfaces: u32| {
        let seen = program.until("a picture of that size", is_of(shape));
        assert_eq!(seen.surfaces, surfaces, "one for each size, and none for the same again");
    };
    is(UPRIGHT, 1);
    activity.does(Do::Shape(turned));
    activity.does(Do::Changed);
    is(turned, 2);
    activity.does_all(&[Do::Changed, Do::Layout, Do::Redraw]);
    is(turned, 2);
    // Another window comes in the place of this one. From now on Android compares with its size,
    // and with no other...
    activity.does(Do::ReplaceWindow(UPRIGHT));
    is(UPRIGHT, 3);
    activity.does(Do::Shape(turned));
    activity.does(Do::Changed);
    is(turned, 4);
    // ...so when it is as it was, `onNativeWindowResized` does not come.
    activity.does(Do::Shape(UPRIGHT));
    activity.does(Do::Changed);
    assert!(is_of(turned)(&program.seen()), "Android has no such gap any more");
    activity.does(Do::Layout);
    is(UPRIGHT, 5);
    // The other way round the display has the same size: only the engine can see that
    // (docs/parts/present.md).
    activity.does(Do::Shape(Shape { turns: 2, ..UPRIGHT }));
    activity.does_all(&[Do::Changed, Do::Layout, Do::Redraw]);
    is(UPRIGHT, 5);
}

/// What a program finds that is started with what another one has left.
fn found(phone: &Phone, left: &[u8]) -> Option<Vec<u8>> {
    let program = Program::default();
    let activity = program.start_again(phone, left);
    activity.does_all(&[Do::Start, Do::GiveWindow(UPRIGHT)]);
    let seen = program.until("it has a window", |seen| seen.attached);
    activity.end();
    seen.found
}

/// Android ends an activity whenever it likes, and may make another one in its place: with what the
/// program had kept last when the system asked, whatever it was doing then.
#[test]
fn e2e_activity_leaves_what_the_program_has_kept() {
    let model = Model { options: "--tier 2".into(), ..Model::default() };
    // (Asked before somebody else is started: every activity hears of the refresh rate then, and wakes.)
    let kept = |program: &Program| Some(program.seen().kept.to_le_bytes().to_vec());
    let phone = Phone::new(&model);
    let program = Program::default();
    let activity = program.start(&phone);
    // There is nothing yet, and nothing was left before.
    activity.does(Do::SaveState);
    assert_eq!(activity.left(), []);
    let starting = hold(&program.0.starting);
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveQueue, Do::GiveWindow(UPRIGHT), Do::Pause, Do::SaveState]);
    assert_eq!(activity.left(), []);
    assert_eq!(program.until("it has a window", |seen| seen.attached).found, None);
    // In the middle of a picture. The system does not wait for it. (Or it would wait here for ever.)
    // Once it has begun one it can only be interrupted in a later round, for which it has kept something
    // new. (Until 2026-12-24 this waited for its first round alone, at whose end it may still be on its
    // way to the picture. Held up there for long enough it was interrupted in that same round.)
    let drawing = hold(&program.0.drawing);
    drop(starting);
    program.until("it draws", |seen| seen.begun == 1);
    activity.does(Do::SaveState);
    let first = activity.left();
    assert_eq!((found(&phone, &first), program.seen().kept), (Some(1_u64.to_le_bytes().to_vec()), 1));
    drop(drawing);
    // At rest: with and without a window, before it is stopped and after that.
    program.interrupt();
    activity.does(Do::SaveState);
    let before = activity.left();
    assert_eq!(kept(&program), found(&phone, &before));
    program.go_on();
    activity.does(Do::Stop);
    program.until("it is not seen, and sleeps", |seen| !seen.visible);
    activity.does(Do::TakeWindow); // for which it wakes once more
    activity.does(Do::SaveState);
    let (last, round) = (activity.left(), kept(&program));
    assert_eq!(round, found(&phone, &last));
    assert!(before != last && first != before, "each time what was the last then");
    // Once it has ended.
    program.0.enough.store(true, Ordering::Relaxed);
    activity.does(Do::Start);
    program.until("it has ended", |seen| seen.ended.is_some());
    activity.does_all(&[Do::Stop, Do::SaveState]);
    assert_eq!(kept(&program), found(&phone, &activity.left()));
    activity.end();
    // Whoever gets it and does not come to anything leaves the same again.
    let next = Program::default();
    let starting = hold(&next.0.starting);
    let activity = next.start_again(&phone, &last);
    activity.does(Do::SaveState);
    assert_eq!(activity.left(), last);
    activity.does_all(&[Do::Start, Do::GiveWindow(UPRIGHT)]);
    assert_eq!(next.until("it has a window", |seen| seen.attached).found, round);
    activity.does(Do::SaveState);
    assert_eq!(activity.left(), last, "it has looked at it, no more");
    drop(starting);
    activity.end();
    drop(phone);

    // The system may have ended the process too, and that may have been long ago. But whoever is to do
    // something else than before begins at its start.
    let again = |options: &str| found(&Phone::new(&Model { options: options.into(), ..model.clone() }), &last);
    assert!(again("--tier 2").is_some());
    for options in ["", "--tier 1", "--tier 2 --no-names", "--tier", " --tier 2"] {
        assert_eq!(again(options), None, "with \"{options}\"");
    }
    // Without memory nothing can be left, and the system is not told that there is something.
    let phone = Phone::new(&Model { no_memory: true, ..model.clone() });
    let program = Program::default();
    let activity = program.start(&phone);
    activity.does_all(&[Do::Start, Do::GiveWindow(UPRIGHT)]);
    program.until("it has kept something", |seen| seen.kept > 0);
    activity.does(Do::SaveState);
    assert_eq!((activity.left(), phone.faults()), (Vec::new(), Vec::new()));
    activity.end();
}

/// What comes from outside may be anything. Whatever it is, the program finds nothing in it, or
/// something that is no longer than what can be kept.
#[test]
fn e2e_activity_finds_nothing_in_what_nobody_has_left() {
    let phone = Phone::new(&Model { options: "--tier 2".into(), ..Model::default() });
    let program = Program::default();
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    program.shown(&phone, is_of(UPRIGHT));
    let left = activity.make_way();
    assert!(found(&phone, &left).is_some());
    let mut others: Vec<Vec<u8>> = (0..left.len()).map(|end| left[..end].to_vec()).collect();
    others.extend((0..=u8::MAX).step_by(5).map(|count| [&[count], &left[1..]].concat()));
    others.extend([[&left[..], b" "].concat(), [&left[..], &left[..]].concat(), vec![0; 1], vec![u8::MAX; 256], vec![0; 100_000]]);
    // (What was there to keep was empty.)
    others.push(b"\0--tier 2".to_vec());
    for other in others.iter().filter(|other| **other != left) {
        assert_eq!(found(&phone, other), None, "{other:?}");
    }
    // As much as there is room for.
    let most = [&[u8::MAX][..], &[7; 255], b"--tier 2"].concat();
    assert_eq!(found(&phone, &most), Some(vec![7; 255]));
}

/// Nothing runs, and nothing is drawn, while nobody can see it.
#[test]
fn e2e_activity_sleeps_while_it_cannot_be_seen() {
    let phone = Phone::new(&Model::default());
    let program = Program::default();
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    activity.leave();
    assert!(program.until("it is not seen", |seen| !seen.visible).events.contains(&Event::FocusLost), "no key counts as held");
    std::thread::sleep(A_MOMENT); // it let go of the window in the middle of a round
    let before = program.seen();
    std::thread::sleep(Duration::from_millis(500));
    let after = program.seen();
    assert_eq!((after.rounds, after.pictures.len()), (before.rounds, before.pictures.len()), "it asked for 20 ms, and slept");
    activity.come_back(UPRIGHT);
    let seen = program.until("it is seen again", |seen| seen.visible);
    assert_eq!((seen.surfaces, seen.attached), (2, true));
    program.shown(&phone, |seen| seen.pictures.len() > before.pictures.len());
    // At rest in front of people it looks up as often as it wants to.
    program.until("some rounds", |now| now.rounds >= seen.rounds + 3);
    // Whoever holds a key down now lets go of it elsewhere, and nobody has to say so.
    let events = program.seen().events.len();
    activity.does_all(&[Do::Pause, Do::Stop]);
    let seen = program.until("it is not seen", |seen| !seen.visible);
    assert_eq!(seen.events[events..], [Event::FocusLost]);
}

/// Whatever happens after it has looked, and before it lies down, wakes it at once: nothing is left lying there until
/// something else happens.
#[test]
fn e2e_activity_does_not_sleep_over_what_it_has_not_seen() {
    let phone = Phone::new(&Model::default());
    let program = Program::default();
    program.0.patient.store(true, Ordering::Relaxed); // without a window it sleeps for an hour
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    program.until("a picture", |seen| !seen.pictures.is_empty());
    activity.does(Do::TakeWindow);
    let mut hand = Fingers::default();
    for k in 0..20 {
        // It stops right before it would lie down. (To get there it has to be woken up once.)
        program.note(|seen| seen.stop = true);
        activity.does_all(&[Do::Focus(false), Do::Focus(true)]);
        let seen = program.until("it has stopped", |seen| seen.stopped);
        activity.input(if k == 0 { hand.down(0, 10.0, 10.0) } else { hand.moved(&[(0, 10.0 + k as f32, 10.0)]) });
        program.go_on();
        program.until("it has seen the finger", |now| now.events.len() > seen.events.len());
    }
}

/// Android 10 does not tell of the refresh rate. Later ones do, also when it changes.
#[test]
fn e2e_activity_knows_the_refresh_rate() {
    for (level, first, second) in [(29, 60.0, 60.0), (30, 120.0, 90.0), (36, 120.0, 90.0)] {
        let phone = Phone::new(&Model { level, refresh_rate: 120.0, ..Model::default() });
        let program = Program::default();
        let activity = program.start(&phone);
        activity.open(UPRIGHT);
        let close = |rate: f64| program.until("the refresh rate", |seen| (seen.refresh_rate - rate).abs() < 1.0e-3);
        close(first);
        phone.set_refresh_rate(90.0);
        close(second);
        activity.end();
    }
    // Somewhere nobody may be there to say it.
    let phone = Phone::new(&Model { refresh_rate: 120.0, no_choreographer: true, ..Model::default() });
    let program = Program::default();
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    assert_eq!(program.shown(&phone, is_of(UPRIGHT)).refresh_rate, 60.0);
    activity.end();
}

/// Who begins a picture for each refresh has to know how long one takes. What is taken for it while nobody has said it would
/// keep a quicker display from half of its pictures.
#[test]
fn e2e_activity_does_not_guess_how_long_a_picture_is_shown() {
    for (level, no_choreographer, says) in [(29, false, None), (34, true, None), (34, false, Some(Duration::from_nanos(8_333_333)))] {
        let phone = Phone::new(&Model { level, refresh_rate: 120.0, no_choreographer, ..Model::default() });
        let program = Program::default();
        let activity = program.start(&phone);
        activity.open(UPRIGHT);
        if says.is_some() {
            program.until("the refresh of the display", |seen| seen.refresh.is_some());
        }
        assert_eq!(program.shown(&phone, is_of(UPRIGHT)).refresh, says, "API level {level}");
        activity.end();
    }
}

/// The screen of a phone goes dark after a while if nobody touches it, unless a window asks for
/// something else. A program has to say so, and others are not affected.
#[test]
fn e2e_activity_keeps_the_screen_on_if_asked() {
    let phone = Phone::new(&Model::default());
    let (usual, awake) = (Program::default(), Program::default());
    awake.0.awake.store(true, Ordering::Relaxed);
    let activities = [&usual, &awake].map(|program| program.start(&phone));
    for (activity, flags) in activities.iter().zip([0, AWINDOW_FLAG_KEEP_SCREEN_ON]) {
        activity.open(UPRIGHT);
        assert_eq!(activity.life().flags, flags);
    }
    activities.iter().for_each(Activity::end);
}

/// A surface that cannot be made is tried again after a while, also if nothing else happens. One
/// that never can be ends the program: people see that, and not a picture that stands still.
#[test]
fn e2e_activity_tries_a_surface_again() {
    let phone = Phone::new(&Model::default());
    let program = Program::default();
    program.0.patient.store(true, Ordering::Relaxed);
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    program.0.failures.store(3, Ordering::Relaxed);
    let begin = Instant::now();
    activity.does(Do::ReplaceWindow(UPRIGHT));
    let seen = program.until("it has a surface again", |seen| seen.surfaces == 5 && seen.attached);
    assert!(begin.elapsed() >= Duration::from_millis(50 + 100 + 200), "not at once, and not as often as it can");
    assert!(seen.ended.is_none());
    // A window that is taken away meanwhile is nothing to wait for.
    program.0.failures.store(1, Ordering::Relaxed);
    activity.does_all(&[Do::ReplaceWindow(UPRIGHT), Do::TakeWindow, Do::GiveWindow(UPRIGHT), Do::Redraw]);
    program.shown(&phone, |seen| seen.attached);

    program.0.failures.store(u32::MAX, Ordering::Relaxed);
    activity.does(Do::ReplaceWindow(UPRIGHT));
    let seen = program.until("it gives up", |seen| seen.ended.is_some());
    assert_eq!(seen.ended.as_deref(), Some("no surface"));
    program.until("that is all", |_| activity.life().finishing);
}

/// Nor is one of any use that can be made and is lost with every picture. Whoever finds that out, it
/// is counted, up to a picture that people see.
#[test]
fn e2e_activity_gives_up_a_surface_that_shows_nothing() {
    let phone = Phone::new(&Model::default());
    let program = Program::default();
    program.0.patient.store(true, Ordering::Relaxed);
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    let lost = |phone: &Phone| phone.log().into_iter().filter(|line| line.contains("has lost its surface")).collect::<Vec<_>>();
    // Five times, and five times again: with a picture in between that is no reason to end.
    for _ in 0..2 {
        let pictures = program.shown(&phone, |seen| seen.attached).pictures.len();
        program.0.losses.store(5, Ordering::Relaxed);
        activity.does(Do::ReplaceWindow(UPRIGHT));
        program.until("it has a picture again", |seen| seen.attached && seen.pictures.len() > pictures);
    }
    let before = lost(&phone).len();
    assert!((1..=10).contains(&before), "{before} lines for ten losses in a second and a half");
    // Three that cannot be made and four that are lost are seven.
    let surfaces = program.seen().surfaces;
    program.0.failures.store(3, Ordering::Relaxed);
    program.0.losses.store(u32::MAX, Ordering::Relaxed);
    let begin = Instant::now();
    activity.does(Do::ReplaceWindow(UPRIGHT));
    let seen = program.until("it gives up", |seen| seen.ended.is_some());
    assert_eq!((seen.ended.as_deref(), seen.surfaces - surfaces), (Some("lost"), 7));
    program.until("that is all", |_| activity.life().finishing);
    // The log says why, and not more often than once in a second.
    let lines = &lost(&phone)[before..];
    let most = 1 + begin.elapsed().as_secs() as usize;
    assert!((2..=most).contains(&lines.len()), "{lines:#?} in {:?}", begin.elapsed());
    assert!(lines.last().is_some_and(|line| line.contains("(7 in a row): as asked")), "{lines:#?}");
}

#[test]
fn e2e_activity_ends_when_the_program_does() {
    for breaks in [false, true] {
        let phone = Phone::new(&Model::default());
        let program = Program::default();
        let activity = program.start(&phone);
        activity.open(UPRIGHT);
        if breaks { &program.0.breaks } else { &program.0.enough }.store(true, Ordering::Relaxed);
        within("it asks for its end", || activity.life().finishing);
        // Until the system comes to it, anything may happen. Nobody is there to wait for.
        let shape = UPRIGHT.turned();
        activity.does_all(&[Do::Shape(shape), Do::Changed, Do::Redraw, Do::ReplaceWindow(UPRIGHT)]);
        activity.does_all(&[Do::Configure, Do::LowMemory, Do::TakeWindow]);
        activity.inputs(vec![Fingers::default().down(0, 1.0, 1.0)]);
        activity.does(Do::GiveWindow(UPRIGHT));
        activity.does(Do::Redraw);
        activity.end();
        assert_eq!(phone.windows(), 0);
        // Whoever looks for the reason finds it.
        let log = phone.log().join("\n");
        assert_eq!(log.contains("panicked at") && log.contains("as asked"), breaks, "{log}");
        // So does whoever looks for errors alone, and finds nothing else among them.
        let errors = phone.errors().join("\n");
        assert_eq!(errors.contains("panicked at") && errors.contains("as asked"), breaks, "{errors}");
        assert_eq!(errors.is_empty(), !breaks, "{errors}");
    }
}

/// People leave a program and start it again: Android may make the new activity before it ends the
/// old one, in the same process.
#[test]
fn e2e_activity_may_have_a_successor_before_it_is_gone() {
    let phone = Phone::new(&Model::default());
    let (old, new) = (Program::default(), Program::default());
    let first = old.start(&phone);
    first.open(UPRIGHT);
    first.does(Do::Focus(false));
    first.does(Do::Pause);
    let second = new.start(&phone);
    second.open(UPRIGHT.turned());
    old.shown(&phone, is_of(UPRIGHT));
    new.shown(&phone, is_of(UPRIGHT.turned()));
    first.end();
    assert!(old.seen().ended.is_some() && new.seen().ended.is_none());
    second.does(Do::Redraw);
    assert!(new.seen().attached);
    second.end();
}

fn touches(events: &[Event]) -> Vec<Touch> {
    events.iter().filter_map(|event| if let Event::Touch(touched) = event { Some(touched.touch()) } else { None }).collect()
}

#[test]
fn e2e_activity_hands_fingers_over() {
    let phone = Phone::new(&Model { dots: 480, ..Model::default() });
    let program = Program::default();
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    let mut hand = Fingers::default();
    let before = program.seen().events.len();
    // Finger 1 comes after 2 and has the lower index then, as Android sorts them.
    activity.input(hand.after(1.0).down(2, 300.0, 600.0));
    activity.input(hand.after(0.5).down(1, 30.0, 60.0));
    activity.input(hand.after(0.25).up(2));
    activity.input(hand.after(0.25).down(0, 3.0, 6.0));
    activity.input(hand.after(1.0).cancelled());
    let want = [
        (2, Phase::Down, 100.0, 200.0, 1.0),
        (1, Phase::Down, 10.0, 20.0, 1.5),
        (2, Phase::Up, 100.0, 200.0, 1.75),
        (0, Phase::Down, 1.0, 2.0, 2.0),
        (0, Phase::Cancelled, 1.0, 2.0, 3.0),
        (1, Phase::Cancelled, 10.0, 20.0, 3.0),
    ]
    .map(|(finger, phase, x, y, time)| Touch { finger, phase, x, y, time });
    let seen = program.until("all of them", |seen| touches(&seen.events).len() == want.len());
    assert_eq!(touches(&seen.events[before..]), want, "in points, of which 480 dots per inch have three pixels each");

    // While the program is busy only the last place of a finger counts, for each of them; and
    // never does a finger move before it is down, or after it is up.
    let before = program.interrupt().events.len();
    let mut many = vec![hand.down(0, 0.0, 0.0), hand.moved(&[(0, 3.0, 3.0)]), hand.down(1, 90.0, 90.0)];
    for n in 1..=1000 {
        many.push(hand.moved(&[(0, 3.0 * n as f32, 0.0), (1, 90.0, 3.0 * n as f32)]));
    }
    many.push(hand.up(0));
    many.push(hand.moved(&[(1, 9.0, 9.0)]));
    many.push(hand.up(1));
    activity.inputs(many);
    program.go_on();
    let up = |t: &Touch| t.phase == Phase::Up && t.finger == 1;
    let seen = program.until("the last one", |seen| touches(&seen.events[before..]).last().is_some_and(up));
    let got: Vec<_> = touches(&seen.events[before..]).iter().map(|t| (t.finger, t.phase, t.x, t.y)).collect();
    let want = [
        (0, Phase::Down, 0.0, 0.0),
        (0, Phase::Moved, 1.0, 1.0),
        (1, Phase::Down, 30.0, 30.0),
        (0, Phase::Moved, 1000.0, 0.0),
        (1, Phase::Moved, 30.0, 1000.0),
        (0, Phase::Up, 1000.0, 0.0),
        (1, Phase::Moved, 3.0, 3.0),
        (1, Phase::Up, 3.0, 3.0),
    ];
    assert_eq!(got, want);
    assert_eq!(seen.events.len(), before + want.len(), "and nothing else: none was forgotten");

    // Another density, another number of points: for the activity that is made then. This one keeps
    // the density that it was made with, whatever it is told. (Until 2026-12-24 this said that the
    // points of a living activity change with `onConfigurationChanged`. On a phone they do not:
    // whoever has the files of an activity, whom the program asks, has the configuration of the time
    // when it was made, and Java gets another one. So the manifest leaves the change to the system,
    // which makes the activity anew.)
    phone.set_dots(160);
    activity.does(Do::Configure);
    activity.input(hand.down(0, 300.0, 600.0));
    let at = |x: f64, y: f64| move |seen: &Seen| touches(&seen.events).last().is_some_and(|t| (t.x, t.y) == (x, y));
    assert!(program.until("a finger", at(100.0, 200.0)).ended.is_none());
    let next = Program::default();
    let successor = next.start(&phone);
    successor.open(UPRIGHT);
    successor.input(Fingers::default().down(0, 300.0, 600.0));
    next.until("a finger", at(300.0, 600.0));
    successor.end();

    // What a stick does is no touch, and neither is what nobody has heard of.
    let stick = Input::Motion { source: SOURCE_JOYSTICK, action: AMOTION_EVENT_ACTION_MOVE, time: 0, fingers: vec![(0, 0.5, 0.5)] };
    let count = program.seen().events.len();
    activity.inputs(vec![stick, Input::Other(3)]);
    activity.does(Do::Focus(false));
    let seen = program.until("the next event", |seen| seen.events.len() > count);
    assert_eq!(seen.events[count..], [Event::FocusLost]);
}

fn key(code: i32, down: bool, repeats: i32) -> Input {
    let action = if down { AKEY_EVENT_ACTION_DOWN } else { AKEY_EVENT_ACTION_UP };
    Input::Key { code, action, repeats, keyboard_first: false }
}

/// The keys, and the numbers that they have in the NDK's `keycodes.h`, written out: a table that was
/// taken from the program would have its mistakes.
#[rustfmt::skip]
const KEYS: [(Key, i32); 56] = [
    (Key::A, 29), (Key::B, 30), (Key::C, 31), (Key::D, 32), (Key::E, 33), (Key::F, 34), (Key::G, 35),
    (Key::H, 36), (Key::I, 37), (Key::J, 38), (Key::K, 39), (Key::L, 40), (Key::M, 41), (Key::N, 42),
    (Key::O, 43), (Key::P, 44), (Key::Q, 45), (Key::R, 46), (Key::S, 47), (Key::T, 48), (Key::U, 49),
    (Key::V, 50), (Key::W, 51), (Key::X, 52), (Key::Y, 53), (Key::Z, 54),
    (Key::Digit0, 7), (Key::Digit1, 8), (Key::Digit2, 9), (Key::Digit3, 10), (Key::Digit4, 11),
    (Key::Digit5, 12), (Key::Digit6, 13), (Key::Digit7, 14), (Key::Digit8, 15), (Key::Digit9, 16),
    (Key::Left, 21), (Key::Right, 22), (Key::Up, 19), (Key::Down, 20),
    (Key::PageUp, 92), (Key::PageDown, 93), (Key::Home, 122), (Key::End, 123),
    (Key::Space, 62), (Key::Return, 66), (Key::Tab, 61), (Key::Backspace, 67), (Key::Escape, 111),
    (Key::Shift, 59), (Key::Control, 113), (Key::Option, 57),
    (Key::Comma, 55), (Key::Period, 56), (Key::Minus, 69), (Key::Equal, 70),
];

/// A keyboard at the phone has all keys. The key that leaves a program stays the system's, and so
/// do the ones for the volume.
#[test]
fn e2e_activity_hands_keys_over_and_leaves_the_rest() {
    let phone = Phone::new(&Model::default());
    let program = Program::default();
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    let before = program.seen().events.len();
    for (k, code) in KEYS {
        assert_eq!(code_from_key(k), code, "{k:?}, for the other tests");
        activity.inputs(vec![key(code, true, 0), key(code, true, 1), key(code, true, 2), key(code, false, 0)]);
    }
    let seen = program.until("all keys", |seen| seen.events.len() >= before + 2 * KEYS.len());
    let want: Vec<Event> = KEYS.iter().flat_map(|(k, _)| [true, false].map(|down| Event::Key { key: *k, down })).collect();
    assert_eq!(seen.events[before..], want, "down once, however long it is held, and up");
    assert_eq!(phone.left_keys(), []);

    let volume_up = 24;
    activity.inputs(vec![key(KEYCODE_BACK, true, 0), key(KEYCODE_BACK, false, 0), key(volume_up, true, 0)]);
    assert_eq!(phone.left_keys(), [KEYCODE_BACK, KEYCODE_BACK, volume_up]);
    // A keyboard on the screen may want a key first. It comes back, and counts then.
    let first = Input::Key { code: code_from_key(Key::G), action: AKEY_EVENT_ACTION_DOWN, repeats: 0, keyboard_first: true };
    activity.input(first);
    let seen = program.until("the key", |seen| seen.events.len() > want.len() + before);
    assert_eq!(seen.events[want.len() + before..], [Event::Key { key: Key::G, down: true }]);
}

/// A program that does not look is not drowned: input is forgotten then, and nothing counts as held.
#[test]
fn e2e_activity_keeps_no_more_input_than_it_has_room_for() {
    let phone = Phone::new(&Model::default());
    let program = Program::default();
    let activity = program.start(&phone);
    activity.open(UPRIGHT);
    let before = program.interrupt();
    let code = code_from_key(Key::W);
    let many: Vec<Input> = (0..10_000).map(|n| key(code, n % 2 == 0, 0)).collect();
    activity.inputs(many);
    program.go_on();
    // (It is told of one after the other. At the end of the round it knows all of them.)
    let seen = program.until("the input", |seen| seen.rounds > before.rounds);
    let got = &seen.events[before.events.len()..];
    assert!(got.len() <= 256, "{} events", got.len());
    assert_eq!(got[0], Event::FocusLost, "what came before is forgotten");
    assert_eq!(got.last(), Some(&Event::Key { key: Key::W, down: false }), "and the last is there");
}

/// A line that is too long goes on in the next one, wherever it is cut: each has as many letters as there
/// is room for, all of them whole.
#[test]
fn e2e_activity_a_long_line_goes_on_in_the_next() {
    /// So many bytes has a line of the program's at most, and then a zero ends it.
    const ROOM: usize = 999;
    let phone = Phone::new(&Model::default());
    // Letters of one byte to four, and none to three before them: so a line would be full at each of
    // their bytes.
    let letters = ["a", "\u{e9}", "\u{6d77}", "\u{1d11e}"];
    let texts = letters.map(|letter| [0, 1, 2, 3].map(|before| "-".repeat(before) + &letter.repeat(2500 / letter.len()))).concat();
    let told = texts.clone();
    let activity = phone.run(move |_| {
        for text in told.iter().flat_map(|text| [text, "an end"]) {
            assert!(atlas_window::log(format_args!("{text}")));
        }
    });
    activity.end(); // which waits for the program
    let mut left = phone.log().into_iter().skip_while(|line| !line.starts_with("aaaa"));
    for text in texts {
        let lines: Vec<String> = left.by_ref().take_while(|line| line != "an end").collect();
        assert_eq!((lines.concat() == text, lines.len()), (true, 3), "{lines:#?}");
        let next = text.chars().last().map_or(0, char::len_utf8);
        for line in &lines[..2] {
            assert!((ROOM - next + 1..=ROOM).contains(&line.len()), "{} bytes, of which a letter has {next}", line.len());
        }
    }
}

/// The system may say that it has no density, or any, or none in particular. Then a pixel is a point.
#[test]
fn e2e_activity_has_a_density_whatever_the_system_says() {
    for (dots, density) in [(0, 1.0), (0xfffe, 1.0), (0xffff, 1.0), (120, 0.75), (560, 3.5)] {
        let phone = Phone::new(&Model { dots, ..Model::default() });
        let program = Program::default();
        let activity = program.start(&phone);
        activity.open(UPRIGHT);
        let seen = program.shown(&phone, |seen| !seen.pictures.is_empty());
        assert_eq!(seen.pictures.last(), Some(&(size(UPRIGHT), density)), "{dots:#x} dots per inch");
        activity.end();
    }
}

/// Only the thread that an activity runs its program on can have its window, and once.
#[test]
fn e2e_activity_has_one_window_for_one_thread() {
    let phone = Phone::new(&Model::default());
    let results = Arc::new(Mutex::new(Vec::new()));
    let told = results.clone();
    let activity = phone.run(move |_| {
        let first = Window::open(&CONFIG);
        let second = Window::open(&CONFIG);
        hold(&told).extend([first.err(), second.err()]);
    });
    activity.open(UPRIGHT);
    activity.end();
    assert_eq!(*hold(&results), [None, Some(WindowError::NotMainThread)]);
}

/// What is in the package comes out whole, in however many pieces the system hands it over, and is
/// closed again (the phone looks at the end). What is not in there is not there. And what cannot be
/// read is a mistake, not the end of the file.
#[test]
fn e2e_activity_reads_the_files_of_its_package() {
    fn read(name: &str) -> Option<Result<Vec<u8>, &'static str>> {
        Some(Shipped::open(&Path::from(name))?.read(usize::MAX))
    }
    let bytes: Arc<[u8]> = (0..200_000u32).map(|i| (i.wrapping_mul(i) >> 9) as u8).collect();
    let packed = |name, length: usize, breaks_after| Packed { name, bytes: bytes[..length].into(), breaks_after };
    let files = vec![packed("whole", 200_000, None), packed("empty", 0, None), packed("broken", 200_000, Some(70_000))];
    let phone = Phone::new(&Model { files, ..Model::default() });
    let results = Arc::new(Mutex::new(Vec::new()));
    let told = results.clone();
    let activity = phone.run(move |_| {
        // Before there is a window: a program may have to read long until it can draw.
        hold(&told).extend(["whole", "empty", "broken", "missing", "whole\0", "/whole", ""].map(read));
        // Whoever has the files of the package is the activity's, and so is this thread, but no other.
        hold(&told).push(std::thread::spawn(|| read("whole")).join().expect("it does not break down"));
    });
    activity.end();
    let results = core::mem::take(&mut *hold(&results));
    assert_eq!(results.len(), 8);
    assert!(results[0].as_ref().is_some_and(|all| all.as_ref().is_ok_and(|all| all[..] == bytes[..])), "the whole file");
    assert!(results[1].as_ref().is_some_and(|all| all.as_ref().is_ok_and(Vec::is_empty)), "an empty file");
    assert!(results[2].as_ref().is_some_and(Result::is_err), "a file that breaks off");
    assert!(results[3..].iter().all(Option::is_none), "files that are not there: {:?}", &results[3..]);
    assert!(read("whole").is_none(), "there is no package here");
}

/// A program looks for news before every picture. Whatever there is, the memory for it is there.
#[test]
fn e2e_activity_allocates_nothing_once_it_runs() {
    let phone = Phone::new(&Model::default());
    let results = Arc::new(Mutex::new((0, 0, 0)));
    let told = results.clone();
    let activity = phone.run(move |_| {
        assert!(heap_tracking_active());
        let mut window = Window::open(&CONFIG).expect("a window");
        let (mut events, mut surfaces, mut quit) = (0, 0, false);
        let scope = AllocScope::begin();
        loop {
            window.poll(|event| {
                events += 1;
                quit |= event == Event::CloseRequested;
            });
            if quit {
                break;
            }
            let there = window.follow_surface(|surface| {
                surfaces += u32::from(surface.is_some());
                Ok::<(), WindowError>(())
            });
            if there == Ok(true) && window.wants_picture() {
                window.picture_shown();
            }
            window.keep(&[events as u8; 255]);
            window.wait(Duration::from_millis(10));
        }
        *hold(&told) = (scope.allocs(), events, surfaces);
    });
    activity.open(UPRIGHT);
    let mut hand = Fingers::default();
    for turn in 0..10 {
        activity.input(hand.after(0.1).down(0, 300.0, 600.0));
        for step in 0..20 {
            activity.input(hand.after(0.008).moved(&[(0, 300.0 + step as f32, 600.0)]));
        }
        activity.input(hand.up(0));
        activity.reshape(if turn % 2 == 0 { UPRIGHT.turned() } else { UPRIGHT });
        if turn % 4 < 2 {
            activity.leave()
        } else {
            activity.leave_backwards()
        }
        activity.come_back(if turn % 2 == 0 { UPRIGHT.turned() } else { UPRIGHT });
    }
    activity.end();
    let (allocations, events, surfaces) = *hold(&results);
    assert!(events >= 40 && surfaces >= 20, "{events} events and {surfaces} surfaces");
    assert_eq!(allocations, 0, "for {events} events and {surfaces} surfaces");
}

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n
    }

    fn shape(&mut self) -> Shape {
        let shape = Shape::new(200 + 100 * self.below(3) as i32, 700, 0);
        (0..self.below(4)).fold(shape, |shape, _| shape.turned())
    }

    /// Something that the system does, more often what it does often.
    fn what(&mut self) -> Do {
        let shape = self.shape();
        match self.below(28) {
            0 | 1 => Do::Start,
            2 | 3 => Do::Resume,
            4 => Do::SaveState,
            5 | 6 => Do::Pause,
            7 | 8 => Do::Stop,
            9 => Do::Focus(true),
            10 => Do::Focus(false),
            11 => Do::GiveQueue,
            12 => Do::TakeQueue,
            13..=16 => Do::GiveWindow(shape),
            17 | 18 => Do::Shape(shape),
            19 => Do::Changed,
            20 => Do::ReplaceWindow(shape),
            21 => Do::Layout,
            22 | 23 => Do::Redraw,
            24 | 25 => Do::TakeWindow,
            26 => Do::Configure,
            _ => Do::LowMemory,
        }
    }
}

/// Of moves that follow each other only the last of each finger counts: which are left depends on
/// how busy the program was.
fn that_count(touches: &[Touch]) -> Vec<Touch> {
    let mut out: Vec<Touch> = Vec::new();
    for touch in touches {
        let since = out.iter().rposition(|t| t.phase != Phase::Moved).map_or(0, |n| n + 1);
        match out[since..].iter_mut().find(|t| t.finger == touch.finger && touch.phase == Phase::Moved) {
            Some(old) => *old = *touch,
            None => out.push(*touch),
        }
    }
    // (Fingers that moved at the same time are in any order.)
    out.chunk_by_mut(|a, b| a.phase == Phase::Moved && b.phase == Phase::Moved).for_each(|run| run.sort_by_key(|t| t.finger));
    out
}

/// Thousands of calls in 1,000 random orders, the same with every run: whatever may come next may come,
/// with fingers on the screen, with programs that end in the middle of it, and often while the program
/// draws a picture. (A phone keeps to far fewer orders.)
#[test]
fn e2e_activity_survives_every_order_of_calls() {
    let (mut calls, mut waited, mut asked, mut in_vain, mut goes_on) = (0, 0, 0, 0, 0);
    for seed in 0..1000 {
        let mut random = Random(seed);
        let phone = Phone::new(&Model { level: 29 + random.below(8) as i32, ..Model::default() });
        let program = Program::default();
        let activity = program.start(&phone);
        let (mut hand, mut sent, density) = (Fingers::default(), Vec::new(), 2.0);
        let mut done = Vec::new();
        // Which rounds the program can have kept when the system asked last.
        let mut left = 0..=0;
        // While this is held, no picture is ever finished.
        let mut drawing = None;
        // One in three ends by itself, at some time.
        let end_at = random.below(300);
        for n in 0..100 {
            if n == end_at {
                program.0.enough.store(true, Ordering::Relaxed);
            }
            if activity.life().finishing && random.below(8) == 0 {
                break;
            }
            let what = random.what();
            if activity.life().queue.is_some() && random.below(2) == 0 {
                let mut input = Vec::new();
                for _ in 0..random.below(6) {
                    let (finger, x, y) = (hand.count() as i32, random.below(200) as f32, random.below(200) as f32);
                    input.push(match random.below(6) {
                        0 if finger < 5 => hand.after(0.01).down(finger, x, y),
                        1 if finger > 0 => hand.after(0.01).up(finger - 1),
                        2 if finger > 0 => hand.cancelled(),
                        _ if finger > 0 => hand.after(0.01).moved(&[(random.below(finger as u64) as i32, x, y)]),
                        _ => continue,
                    });
                }
                for event in &input {
                    sent.extend(expected(event, density));
                }
                activity.inputs(input);
            }
            if what == Do::Configure {
                // It has nothing to do with this activity. (Until 2026-12-24 its density was another one
                // from here on. `e2e_activity_hands_fingers_over` says why that was wrong.)
                phone.set_dots(160 + 80 * random.below(4) as i32);
            }
            if !activity.allows(what) {
                continue;
            }
            calls += 1;
            done.push(what);
            if drawing.is_none() && random.below(4) == 0 {
                drawing = Some(hold(&program.0.drawing));
            }
            let before = if what == Do::Redraw { late(&phone) } else { 0 };
            let kept = program.seen().kept;
            let call = activity.begin(what);
            // A call that waits for the program has to go on waiting until the picture is done.
            if drawing.is_none() {
                call.wait();
            } else if !call.returns_within(Duration::from_millis(1)) {
                waited += 1;
                drawing = None;
                call.wait();
            }
            let (life, seen) = (activity.life(), program.seen());
            if what == Do::SaveState {
                left = kept..=seen.rounds + 1;
            }
            let Life { window, started, .. } = life;
            assert!(window.is_some() || !seen.attached, "seed {seed}: it has a window that is gone\n{done:?}");
            assert!(seen.ended.is_none() || n >= end_at, "seed {seed}: it has ended: {:?}\n{done:?}", seen.ended);
            let shape = activity.shape().map(size);
            if what == Do::Redraw && seen.ended.is_none() {
                let right = |seen: &Seen| seen.pictures.last().copied() == shape.map(|size| (size, density));
                // (A second is not always enough where others keep the machine busy.)
                let in_time = late(&phone) == before;
                (asked, in_vain) = (asked + 1, in_vain + u32::from(!in_time));
                assert!(right(&seen) || !in_time, "seed {seed}: people see {:?}\n{done:?}", seen.pictures.last());
                let rests = |seen: &Seen| (right(seen) && seen.visible == started) || seen.ended.is_some();
                let seen = program.until("the right picture, and the program rests", rests);
                assert!(seen.attached || seen.ended.is_some());
            }
        }
        drop(drawing);
        activity.end();
        let seen = program.seen();
        assert!(!seen.attached && seen.ended.as_deref().is_some_and(|why| why == "asked to" || why.contains("before it had one")));
        if end_at >= 100 {
            // (Unless it never got to look.)
            let got = that_count(&touches(&seen.events));
            assert!(got == that_count(&sent) || seen.surfaces == 0, "seed {seed}: {got:?}\n{sent:?}");
        }
        assert_eq!(phone.windows(), 0, "seed {seed}");
        // Somebody else goes on where this one was.
        if seed % 8 == 0 {
            let round = found(&phone, &activity.left()).map_or(0, |kept| u64::from_le_bytes(kept.try_into().expect("a number")));
            assert!(left.contains(&round), "seed {seed}: {round} is not one of {left:?}\n{done:?}");
            goes_on += u32::from(round > 1);
        }
    }
    assert!(goes_on > 50, "only {goes_on} found something");
    assert!(calls > 25_000 && waited > 1000, "only {calls} calls, and {waited} that had to wait");
    assert!(20 * in_vain < asked, "{in_vain} of {asked} pictures took longer than the system waits");
}

/// What the program should see of an event.
fn expected(event: &Input, density: f64) -> Vec<Touch> {
    let Input::Motion { action, time, fingers, .. } = event else { return Vec::new() };
    let touch = |phase: Phase| {
        move |(finger, x, y): &(i32, f32, f32)| Touch {
            finger: *finger as u32,
            phase,
            x: f64::from(*x) / density,
            y: f64::from(*y) / density,
            time: *time as f64 * 1.0e-9,
        }
    };
    // The numbers are those of the documentation of `MotionEvent`.
    let one = &fingers[(*action >> 8) as usize];
    match *action & 0xff {
        0 | 5 => vec![touch(Phase::Down)(one)],
        1 | 6 => vec![touch(Phase::Up)(one)],
        2 => fingers.iter().map(touch(Phase::Moved)).collect(),
        3 => fingers.iter().map(touch(Phase::Cancelled)).collect(),
        other => panic!("action {other}"),
    }
}
