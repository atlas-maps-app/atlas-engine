//! The switch in the package that can use the internet, on the phone that is played (docs/parts/ask.md): nobody is asked until
//! somebody has turned it on, nor while the lights are off or the program is not on show, and what somebody has chosen stays until they
//! choose again. (The switch as people see it and its page have tests of their own.)
#![forbid(unsafe_code)]

use atlas_app::internet::State;
use atlas_app::{Lights, lights};
use atlas_gate::ask::Ask;
use atlas_gate::{Kept, kept};
use atlas_measure::{AllocScope, CountingAlloc, heap_tracking_active};
use atlas_window::android::stand_in::{Activity, Do, Model, Phone, Place, Server, Shape, Shows, Talk, Then};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const SHAPE: Shape = Shape { width: 90, height: 160, turns: 0 };
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// What they are as strong as if nobody has measured it.
const USUAL: f32 = 3.0;
const TOO_EARLY: &str = "there is no number for this moment, and it is too early to ask again";
/// Long enough for something that must not happen to happen. A question goes out a second after it was turned on, or after the start. But it is
/// said at once that somebody is about to be asked, so this is enough where that is looked at (`waits`).
const A_MOMENT: Duration = Duration::from_millis(100);
/// Long enough for that question to go out.
const A_QUESTION: Duration = Duration::from_millis(1500);

fn now() -> i64 {
    atlas_sys::unix_time() as i64
}

/// Waits until this is so. It is no measure of time: a machine that has much to do gets what it needs. (But less than the 300 s after
/// which the thread would look by itself.)
fn within(what: &str, done: impl Fn() -> bool) {
    for _ in 0..20_000 {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("it does not come to this: {what}");
}

/// What a phone keeps, in a folder that is gone when this is.
struct Disk(PathBuf);

impl Disk {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("atlas-switch-{}-{next}", std::process::id()));
        std::fs::create_dir(&path).expect("make a folder");
        Self(path)
    }

    /// Where the program keeps what this phone alone should know.
    fn own(&self) -> PathBuf {
        self.0.join("no_backup")
    }

    fn file(&self, end: &str) -> PathBuf {
        self.own().join(format!("kp.{end}"))
    }

    /// All that is there, and who may do what with it.
    fn all(&self) -> Vec<(String, u32)> {
        let mode = |path: PathBuf| path.metadata().expect("it is there").permissions().mode() & 0o777;
        let Ok(all) = std::fs::read_dir(&self.0) else { return Vec::new() };
        let mut all: Vec<_> = all.map(|entry| entry.expect("an entry").path()).collect();
        all.extend(std::fs::read_dir(self.own()).into_iter().flatten().map(|entry| entry.expect("an entry").path()));
        let name = |path: &PathBuf| path.strip_prefix(&self.0).expect("in there").display().to_string();
        let mut all: Vec<_> = all.into_iter().map(|path| (name(&path), mode(path))).collect();
        all.sort();
        all
    }

    /// Somebody has turned it on some time ago.
    fn is_on(&self, agreed: &[u8]) {
        std::fs::create_dir_all(self.own()).expect("a folder");
        std::fs::write(self.file("on"), agreed).expect("write");
    }

    /// This is known of it that somebody was asked.
    fn was_asked(&self, known: Kept<'_>) {
        std::fs::create_dir_all(self.own()).expect("a folder");
        std::fs::write(self.file("kept"), known.bytes("kp")).expect("write");
        std::fs::write(self.file("lock"), "").expect("write");
    }

    /// Nobody can write anything there from now on. Whether that can be: there are users who may write everywhere.
    fn takes_nothing(&self) -> bool {
        std::fs::set_permissions(self.own(), std::fs::Permissions::from_mode(0o500)).expect("allowed");
        let is_so = std::fs::write(self.own().join("anything"), "").is_err();
        if !is_so {
            println!("NOT LOOKED AT: this user may write everywhere");
        }
        is_so
    }

    fn takes_it_again(&self) {
        std::fs::set_permissions(self.own(), std::fs::Permissions::from_mode(0o700)).expect("allowed");
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(self.own(), std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What is kept of it that somebody has turned it on, word for word. **Whoever changes this changes what people have agreed to.** So
/// nobody has to be asked again only because this looks better in another way.
const AGREED: &[u8] = b"kp.gfz.de may be asked, at most 24 times in 24 hours:\n\
    GET /app/json/?start=2026-12-23T00:00:00Z&end=2026-12-24T23:59:59Z&index=Kp HTTP/1.1\r\n\
    Host: kp.gfz.de\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n";

/// What a server says that has measured a Kp of 5 all the time.
fn five(question: &[u8]) -> (Vec<u8>, Then) {
    let question = std::str::from_utf8(question).expect("a question");
    let day = |name: &str| question.split_once(name).expect("a day").1[..10].to_string();
    let times: Vec<String> = [day("?start="), day("&end=")]
        .iter()
        .flat_map(|day| (0..24).step_by(3).map(move |hour| format!("\"{day}T{hour:02}:00:00Z\"")))
        .collect();
    let content = format!(r#"{{"meta":{{"source":"a test"}},"datetime":[{}],"Kp":[{}]}}"#, times.join(","), vec!["5.000"; 16].join(","));
    (format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{content}", content.len()).into_bytes(), Then::Ends)
}

/// A server that answers, once `holds` is no more.
fn server(holds: &Arc<AtomicBool>) -> Server {
    Server {
        places: vec![Place::Answers],
        search: Arc::default(),
        shows: Shows::Right,
        holds: holds.clone(),
        says: Arc::new(five),
        piece: 1000,
    }
}

fn phone(disk: &Disk, server: Server) -> Phone {
    Phone::new(&Model { folder: Some(disk.0.join("files")), server: Some(server), ..Model::default() })
}

/// [`State`] for another thread.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    on: bool,
    lights: bool,
    waits: bool,
    kp: Option<f32>,
    last: Option<i64>,
    wrong: Option<String>,
}

impl From<State<'_>> for Seen {
    fn from(state: State<'_>) -> Self {
        let State { on, lights, waits, kp, last, wrong } = state;
        Self { on, lights, waits, kp: kp.map(|kp| kp.value()), last, wrong: wrong.map(str::to_string) }
    }
}

type Order = Box<dyn FnOnce(&mut Lights) + Send>;

/// A program of which there is nothing but the lights, and which does what a test says.
struct Program<'a> {
    orders: Option<Sender<Order>>,
    activity: Activity<'a>,
}

impl<'a> Program<'a> {
    /// It has begun. Nobody can see it yet.
    fn hidden(phone: &'a Phone, options: &'static str) -> Self {
        let (orders, taken) = channel::<Order>();
        let activity = phone.run(move |_| {
            let mut lights = lights(options).expect("options that are right");
            taken.into_iter().for_each(|order| order(&mut lights));
        });
        Self { orders: Some(orders), activity }
    }

    /// It is on show.
    fn new(phone: &'a Phone, options: &'static str) -> Self {
        let program = Self::hidden(phone, options);
        program.activity.does_all(&[Do::Start, Do::GiveWindow(SHAPE)]);
        program
    }

    /// Has the program do this, by its own thread.
    fn with<T: Send + 'static>(&self, work: impl FnOnce(&mut Lights) -> T + Send + 'static) -> T {
        let (tell, told) = channel();
        let order: Order = Box::new(move |lights| tell.send(work(lights)).expect("somebody wants to know"));
        self.orders.as_ref().expect("until it ends").send(order).expect("the program goes on");
        told.recv().expect("the program goes on")
    }

    /// How strong they are in the next picture, if somebody wants to see them.
    fn draws(&self, wanted: bool) -> f32 {
        self.with(move |lights| lights.look(wanted, now() as f64, 0.0))
    }

    fn turn(&self, on: bool) {
        self.with(move |lights| lights.turn(on));
    }

    /// What there is to see of it after another picture.
    fn seen(&self) -> Seen {
        self.draws(true);
        self.state()
    }

    fn state(&self) -> Seen {
        self.with(|lights| lights.state().into())
    }

    /// Draws for so long, and says what there is to see then.
    fn seen_after(&self, time: Duration) -> Seen {
        for _ in 0..10 {
            self.draws(true);
            std::thread::sleep(time / 10);
        }
        self.seen()
    }

    fn ends(mut self) {
        drop(self.orders.take());
        self.activity.end();
    }
}

/// What the server has heard, and that no connection is open any more.
fn heard(phone: &Phone) -> Vec<Vec<u8>> {
    within("no connection is open", || !phone.asks_java());
    let all = phone.talks();
    assert!(all.iter().all(|talk| talk.is_closed), "{all:?}");
    all.into_iter().map(|talk: Talk| talk.heard).collect()
}

fn question(moment: i64) -> Vec<u8> {
    Ask::kp(moment).expect("a day of the list").text().into_bytes()
}

const OFF: Seen = Seen { on: false, lights: true, waits: false, kp: None, last: None, wrong: None };

/// From the first start on: nobody is asked, and nothing is written, until somebody turns it on. Then somebody is asked, for the 151 bytes,
/// and the number is on show. All starts after that know it, until somebody turns it off, and that they know as well.
#[test]
fn e2e_internet_nobody_is_asked_until_somebody_turns_it_on() {
    let disk = Disk::new();
    let phone = phone(&disk, server(&Arc::default()));
    let program = Program::new(&phone, "");
    assert_eq!((program.draws(true), program.seen_after(A_QUESTION)), (USUAL, OFF));
    assert_eq!((phone.asked(), phone.talks(), disk.all()), (0, vec![], vec![]), "somebody was asked");

    let before = now();
    program.turn(true);
    assert_eq!(phone.asked(), 0, "a tap waits for Java");
    within("a number", || program.seen().kp.is_some());
    let seen = program.seen();
    let last = seen.last.expect("a time");
    assert!((before..=now()).contains(&last), "{last}");
    assert_eq!(seen, Seen { on: true, kp: Some(5.0), last: Some(last), ..OFF });
    assert_eq!(program.draws(true), 5.0, "the first number is there at once");
    let questions = heard(&phone);
    assert!(questions == [question(before)] || questions == [question(now())], "{questions:?}");
    let kept = |ends: &[&str]| {
        let files = ends.iter().map(|end| (format!("no_backup/kp.{end}"), 0o600));
        [("no_backup".to_string(), 0o700)].into_iter().chain(files).collect::<Vec<_>>()
    };
    assert_eq!(disk.all(), kept(&["kept", "lock", "on"]));
    assert_eq!(std::fs::read(disk.file("on")).expect("read"), AGREED);
    program.ends();

    // It is on, and nobody has to be asked, for the number is there.
    let program = Program::new(&phone, "");
    assert_eq!(program.state(), Seen { on: true, lights: false, last: Some(last), ..OFF });
    within("a number", || program.seen().kp.is_some());
    assert_eq!(program.seen_after(A_MOMENT), seen);
    program.turn(false);
    let off = Seen { last: Some(last), ..OFF };
    assert_eq!((program.state(), program.draws(true), program.seen_after(A_MOMENT)), (off.clone(), USUAL, off.clone()));
    assert_eq!(disk.all(), kept(&["kept", "lock"]));
    program.ends();

    // And now it is off.
    let program = Program::new(&phone, "");
    assert_eq!((program.draws(true), program.seen_after(A_QUESTION)), (USUAL, off));
    assert_eq!(phone.talks().len(), 1);
}

/// Somebody has tapped, and did not mean to. Who turns it off again within a second has asked nobody, and nothing is left of it.
#[test]
fn e2e_internet_a_tap_by_mistake_can_be_taken_back() {
    // (On a machine with much to do that second may be over before it is off. So it is tried until there was time enough.)
    for _ in 0..100 {
        let disk = Disk::new();
        let phone = phone(&disk, server(&Arc::default()));
        let program = Program::new(&phone, "");
        let begin = Instant::now();
        program.turn(true);
        within("it says that somebody is about to be asked", || program.seen().waits);
        let last = program.seen().last;
        program.turn(false);
        if Instant::now().duration_since(begin) >= Duration::from_secs(1) {
            continue;
        }
        assert_eq!((last, program.seen(), program.seen_after(A_QUESTION)), (None, OFF, OFF));
        assert_eq!((phone.asked(), phone.talks(), disk.all()), (0, vec![], vec![("no_backup".to_string(), 0o700)]));
        return;
    }
    panic!("this machine is too slow for that");
}

/// Only what somebody agreed to who has turned it on is a reason to ask. Whatever else is in the place of it: it is off.
#[test]
fn e2e_internet_whatever_else_is_in_the_file_it_is_off() {
    let first = Ask::every().next().expect("a first day").text();
    assert_eq!(AGREED, [&b"kp.gfz.de may be asked, at most 24 times in 24 hours:\n"[..], first.as_bytes()].concat());
    let mut other = AGREED.to_vec();
    other[20] ^= 1;
    let often = String::from_utf8(AGREED.to_vec()).expect("text").replace("most 24", "most 96");
    let odd: [(&str, &[u8]); 8] = [
        ("nothing", b""),
        ("a yes", b"1"),
        ("half of it", &AGREED[..100]),
        ("all but the last byte", &AGREED[..AGREED.len() - 1]),
        ("a byte more", &[AGREED, b"\n"].concat()),
        ("a bit is another one", &other),
        ("zeros", &[0; 205]),
        ("more questions than now", often.as_bytes()),
    ];
    let looks = |disk: &Disk, name: &str| {
        let phone = phone(disk, server(&Arc::default()));
        let program = Program::new(&phone, "");
        assert_eq!((program.draws(true), program.seen()), (USUAL, OFF), "{name}");
        std::thread::sleep(A_MOMENT);
        assert_eq!((program.seen(), phone.asked()), (OFF, 0), "{name}");
    };
    for (name, file) in odd {
        let disk = Disk::new();
        disk.is_on(file);
        looks(&disk, name);
    }
    for (name, make) in [
        ("a folder", (|path| std::fs::create_dir(path)) as fn(PathBuf) -> std::io::Result<()>),
        ("a link to nowhere", |path| std::os::unix::fs::symlink("nowhere", path)),
        ("a link to all that there ever is", |path| std::os::unix::fs::symlink("/dev/zero", path)),
    ] {
        let disk = Disk::new();
        std::fs::create_dir(disk.own()).expect("a folder");
        make(disk.file("on")).expect("make it");
        looks(&disk, name);
    }
    // And this is a reason.
    let disk = Disk::new();
    disk.is_on(AGREED);
    let phone = phone(&disk, server(&Arc::default()));
    let program = Program::new(&phone, "");
    within("a number", || program.seen().kp.is_some());
}

/// As long as nobody can see the program no question begins: before it has a window, after it has stopped, or in between. Nothing is written
/// down either. When it is on show again somebody is asked at once.
#[test]
fn e2e_internet_nobody_is_asked_while_it_is_not_on_show() {
    let ways: [(&str, &[Do], &[Do]); 5] = [
        ("it has just begun", &[], &[Do::Start, Do::GiveWindow(SHAPE)]),
        ("it has no window yet", &[Do::Start], &[Do::GiveWindow(SHAPE)]),
        ("it has a window and is not to be seen", &[Do::GiveWindow(SHAPE)], &[Do::Start]),
        ("it has stopped", &[Do::Start, Do::GiveWindow(SHAPE), Do::Stop], &[Do::Start]),
        ("its window is gone", &[Do::Start, Do::GiveWindow(SHAPE), Do::TakeWindow], &[Do::GiveWindow(SHAPE)]),
    ];
    for was_asked in [false, true] {
        for (name, hides, shows) in ways {
            let disk = Disk::new();
            disk.is_on(AGREED);
            let long_ago = now() - 2 * DAY;
            if was_asked {
                disk.was_asked(Kept { asked: long_ago, again: long_ago + HOUR, used: long_ago, ..Kept::default() });
            }
            let before = disk.all();
            let phone = phone(&disk, server(&Arc::default()));
            let program = Program::hidden(&phone, "");
            program.activity.does_all(hides);
            // (A program that is not on show may draw all the same, for a moment.)
            let nothing = Seen { on: true, last: was_asked.then_some(long_ago), ..OFF };
            assert_eq!((program.seen_after(A_MOMENT), phone.asked()), (nothing, 0), "{name}");
            assert_eq!(disk.all(), before, "{name}: something was written down");
            program.activity.does_all(shows);
            within(name, || program.seen().kp.is_some());
            assert_eq!((program.seen().last > Some(long_ago), heard(&phone).len()), (true, 1), "{name}");
        }
    }
}

/// A question that is on its way when the program leaves the display goes to its end, and what comes back is there when it is on show
/// again.
#[test]
fn e2e_internet_a_question_on_its_way_goes_to_its_end() {
    let (disk, holds) = (Disk::new(), Arc::new(AtomicBool::new(true)));
    let phone = phone(&disk, server(&holds));
    let program = Program::new(&phone, "");
    program.turn(true);
    within("a question", || program.seen().waits && phone.waits() > 0);
    program.activity.does_all(&[Do::TakeWindow, Do::Stop]);
    // (Whoever wants to give it up does so within a tenth of a second.)
    std::thread::sleep(5 * A_MOMENT);
    assert_eq!((phone.waits(), phone.talks()[0].is_closed), (1, false), "it was given up");
    holds.store(false, Ordering::SeqCst);
    assert_eq!(heard(&phone).len(), 1);
    let is_kept = || {
        let file = std::fs::read(disk.file("kept")).expect("it is there");
        let known = kept(&file, "kp").expect("what was kept");
        known.answered != 0 && known.answered == known.asked
    };
    within("the answer is kept", is_kept);
    program.activity.does_all(&[Do::Start, Do::GiveWindow(SHAPE)]);
    within("a number", || program.seen().kp.is_some());
    assert_eq!(phone.talks().len(), 1);
}

/// Whoever turns it off while a question is on its way is told so at once, the server hears nothing of it, and the question counts.
/// So nobody is asked more often by tapping.
#[test]
fn e2e_internet_a_question_is_given_up_when_it_is_turned_off() {
    let (disk, holds) = (Disk::new(), Arc::new(AtomicBool::new(true)));
    let phone = phone(&disk, server(&holds));
    let program = Program::new(&phone, "");
    program.turn(true);
    within("a question", || program.seen().waits && phone.waits() > 0);
    let last = program.seen().last;
    assert!(last.is_some(), "it is not said that somebody is being asked");
    program.turn(false);
    assert_eq!(program.state(), Seen { last, ..OFF });
    assert_eq!(heard(&phone), [b""], "something was sent after that");
    for _ in 0..50 {
        program.turn(true);
        let seen = program.seen();
        assert_eq!((seen.on, seen.waits, seen.last), (true, false, last));
        program.turn(false);
        assert_eq!(program.seen(), Seen { last, ..OFF });
    }
    program.turn(true);
    within("it says why there is no number", || program.seen().wrong.as_deref() == Some(TOO_EARLY));
    let seen = program.seen_after(A_MOMENT);
    assert_eq!((seen.last, seen.waits, phone.talks().len()), (last, false, 1));
}

/// Nobody is asked for lights that nobody sees, though it is on.
#[test]
fn e2e_internet_nobody_is_asked_while_the_lights_are_off() {
    let disk = Disk::new();
    disk.is_on(AGREED);
    let phone = phone(&disk, server(&Arc::default()));
    let program = Program::new(&phone, "");
    for _ in 0..10 {
        program.draws(false);
        std::thread::sleep(A_MOMENT / 10);
    }
    assert_eq!((program.state(), phone.asked()), (Seen { on: true, lights: false, ..OFF }, 0));
    within("a number", || program.seen().kp.is_some());
    assert_eq!(phone.talks().len(), 1);
    // When that was stays known when they go off.
    program.draws(false);
    assert_eq!((program.state().last.is_some(), program.state().waits), (true, false));
}

/// There are 24 questions in 24 hours at most, however often somebody taps, and all of them count, also those from other starts.
#[test]
fn e2e_internet_a_day_that_is_used_up_stays_so() {
    let disk = Disk::new();
    let last = now() - 60;
    disk.was_asked(Kept { asked: last, again: last + 1, used: last + DAY, ..Kept::default() });
    let phone = phone(&disk, server(&Arc::default()));
    for _ in 0..3 {
        let program = Program::new(&phone, "");
        let off = Seen { last: Some(last), ..OFF };
        assert_eq!(program.seen(), off);
        for _ in 0..20 {
            program.turn(true);
            assert_eq!((program.seen().last, program.seen().waits), (Some(last), false));
            program.turn(false);
            assert_eq!(program.seen(), off);
        }
        program.ends();
    }
    // It is turned off before whoever asks has even looked at the disk, for nobody can see the program. What was known stays known.
    let program = Program::hidden(&phone, "");
    program.turn(true);
    assert_eq!(program.seen_after(A_MOMENT), Seen { on: true, last: Some(last), ..OFF });
    program.turn(false);
    assert_eq!(program.seen(), Seen { last: Some(last), ..OFF });
    // And if it stays on nobody is asked either.
    program.turn(true);
    program.activity.does_all(&[Do::Start, Do::GiveWindow(SHAPE)]);
    let seen = program.seen_after(A_QUESTION);
    assert_eq!((seen.last, seen.waits), (Some(last), false));
    assert_eq!((phone.talks(), phone.asked()), (vec![], 0));
}

/// The clock was wrong when somebody was asked, or it is now. Then nobody says when that was, and nobody is asked.
#[test]
fn e2e_internet_a_time_that_is_still_to_come_is_not_said() {
    let disk = Disk::new();
    let tomorrow = now() + DAY;
    disk.was_asked(Kept { asked: tomorrow, again: tomorrow, used: tomorrow, ..Kept::default() });
    let phone = phone(&disk, server(&Arc::default()));
    let program = Program::new(&phone, "");
    assert_eq!(program.seen(), OFF);
    program.turn(true);
    let seen = program.seen_after(A_MOMENT);
    assert_eq!((seen.last, seen.waits, phone.asked()), (None, false, 0));
}

/// What somebody chooses holds, also if the phone cannot keep it. And it says so, with the reason.
#[test]
fn e2e_internet_what_cannot_be_kept_holds_for_this_start() {
    let disk = Disk::new();
    std::fs::create_dir(disk.own()).expect("a folder");
    if !disk.takes_nothing() {
        return;
    }
    let phone = phone(&disk, server(&Arc::default()));
    let program = Program::new(&phone, "");
    program.turn(true);
    let seen = program.seen_after(A_QUESTION);
    let why = "Permission denied (os error 13)";
    assert_eq!((seen.on, seen.wrong), (true, Some(format!("this is not kept for the next start: {why}"))));
    // (And whoever cannot remember that somebody was asked does not ask.)
    assert_eq!((phone.asked(), disk.all().len()), (0, 1));
    program.turn(false);
    assert_eq!(program.seen(), OFF, "there was nothing to take back");
    // It was on, and can be turned off, but not for good. (Whoever shows that has words of his own for it.)
    disk.takes_it_again();
    disk.is_on(AGREED);
    assert!(disk.takes_nothing());
    program.turn(false);
    assert_eq!(program.seen(), Seen { wrong: Some(why.into()), ..OFF });
    assert_eq!(phone.asked(), 0);
    program.ends();

    // So it is on in the next start, although somebody has said no. As long as that could not be kept nobody is asked all the same: that
    // somebody was could not be either. And it says so.
    let program = Program::new(&phone, "");
    let cannot = "the disk does not keep when somebody was asked";
    within("it says why nobody is asked", || program.seen().wrong.as_deref() == Some(cannot));
    assert_eq!((program.seen_after(A_MOMENT), phone.asked()), (Seen { on: true, wrong: Some(cannot.into()), ..OFF }, 0));
    // Now it can be kept.
    disk.takes_it_again();
    program.turn(false);
    assert_eq!((program.seen(), disk.file("on").exists()), (OFF, false));
    program.ends();
    assert_eq!((Program::new(&phone, "").seen(), phone.asked()), (OFF, 0));
}

/// Nobody will be asked though it is on: then something is wrong, and it is said what. A phone that names no folder of the program's has none:
/// whatever `HOME` says there is no place for it. (That is what a Mac goes by. In a test on a Mac it would be the folder of whoever
/// runs it.)
#[test]
fn e2e_internet_nobody_will_be_asked_and_it_says_why() {
    const ONE: &str = "e2e_internet_nobody_will_be_asked_and_it_says_why";
    const HOME: &str = "ATLAS_TEST_HOME";
    if std::env::var_os(HOME).is_none() {
        let home = Disk::new();
        let mut same = std::process::Command::new(std::env::current_exe().expect("this program"));
        let done = same.args([ONE, "--exact", "--nocapture"]).env("HOME", &home.0).env(HOME, "1").output().expect("start it");
        assert!(done.status.success(), "{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr));
        assert!(String::from_utf8_lossy(&done.stdout).contains("1 passed"), "it ran something else");
        assert_eq!(home.all(), [], "something was written where people have their files");
        return;
    }
    let (no_folder, not_there) = ("there is no folder for it", "No such file or directory (os error 2)");
    let far = "nobody has a number for a moment that is so far away (--time)";
    for (folder, options, why, unkept) in [
        (Some(PathBuf::new()), "--live kp", no_folder.to_string(), no_folder),
        // (It is named, and there is nothing of all that.)
        (None, "--live kp", format!("/data/user/0/program/no_backup: {not_there}"), not_there),
        (Some(PathBuf::new()), "--live kp --time 1.75e9", far.to_string(), no_folder),
    ] {
        let phone = Phone::new(&Model { folder, server: Some(server(&Arc::default())), ..Model::default() });
        let program = Program::new(&phone, options);
        let is_wrong = Seen { on: true, wrong: Some(format!("nobody is asked: {why}")), ..OFF };
        assert_eq!((program.draws(true), program.seen()), (USUAL, is_wrong.clone()));
        // To turn it off is no wrong: there was nothing that could have been kept.
        program.turn(false);
        assert_eq!(program.seen(), OFF, "{why}");
        // And on again: that cannot be kept, and after that nobody can be asked.
        program.turn(true);
        assert_eq!(program.state().wrong, Some(format!("this is not kept for the next start: {unkept}")));
        assert_eq!(program.seen(), is_wrong);
        program.ends();
        assert_eq!((phone.talks(), phone.asked()), (vec![], 0), "{why}");
    }
}

/// Somebody has turned it on, and now it measures itself. Then there is no page that says whose a number is, and two measurements would
/// not be of the same picture. So nobody is asked, unless whoever measures has said so as well.
#[test]
fn e2e_internet_who_measures_goes_by_what_was_typed() {
    let disk = Disk::new();
    disk.is_on(AGREED);
    let phone = phone(&disk, server(&Arc::default()));
    let program = Program::new(&phone, "--measure");
    assert_eq!((program.draws(true), program.seen_after(A_MOMENT), phone.asked()), (USUAL, OFF, 0));
    program.ends();
    assert_eq!(std::fs::read(disk.file("on")).expect("it is still there"), AGREED);
    let program = Program::new(&phone, "--measure --live kp");
    within("a number", || program.seen().kp.is_some());
    program.ends();
}

/// Who gives a phone options turns it on for that start, as on a desk: the program does not remember it. (Android does. It hands over what was
/// typed to every start, until somebody types something else or the phone is started anew.)
#[test]
fn e2e_internet_an_option_is_for_one_start() {
    let disk = Disk::new();
    let phone = phone(&disk, server(&Arc::default()));
    let program = Program::new(&phone, "--live kp");
    assert!(program.state().on);
    within("a number", || program.seen().kp.is_some());
    assert!(!disk.file("on").exists());
    program.ends();
    let program = Program::new(&phone, "");
    let seen = program.seen();
    assert_eq!((seen.last.is_some(), Seen { last: None, ..seen }), (true, OFF));
}

/// Its page is drawn with every picture. It may cost no memory, and nobody may have to wait for it.
#[test]
fn e2e_internet_to_look_at_it_costs_no_memory() {
    let disk = Disk::new();
    let phone = phone(&disk, server(&Arc::default()));
    let program = Program::new(&phone, "");
    let costs = |program: &Program| {
        program.with(|lights| {
            let scope = AllocScope::begin();
            for _ in 0..100 {
                let _ = core::hint::black_box(lights.state());
                lights.look(true, now() as f64, 1.0);
            }
            (scope.allocs(), heap_tracking_active())
        })
    };
    assert_eq!(costs(&program), (0, true), "off");
    program.turn(true);
    within("a number", || program.seen().kp.is_some());
    assert_eq!(costs(&program), (0, true), "on");
}
