//! The package that can use the internet, as a whole (docs/parts/ask.md): it starts like every other one and asks nobody, until somebody has
//! turned that on. The whole program, on the phone that is played in `program.rs`, too, and Java with a server is played there as well.
//! (What fingers find on its page, and where, is in `internet_page.rs`.)
//!
//! Only with the feature: `cargo test -p atlas_android --features internet,e2e/internet --test internet_lights`.

mod person;

use atlas_android::ANativeActivity_onCreate;
use atlas_engine::vulkan_trace::android as vulkan;
use atlas_gate::ask::Ask;
use atlas_window::android::stand_in::{Model, Phone, Place, Server, Shape, Shows, Then};
use person::{Display, Person, on, on_android};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Small, because everything is drawn by the processor.
const SHAPE: Shape = Shape { width: 90, height: 160, turns: 0 };
/// And one that has room for letters, where the page is as in `internet_page.rs`.
const DISPLAY: Display = on((360, 800, 0), 1, ([24, 24], 8, 4, 1), ([0, 384], 45, 26, 1));
/// Long enough for whatever has to happen, on a machine that others use too: so many looks, a millisecond or more apart.
const LOOKS: u32 = 60_000;
/// Long enough for something that must not happen to happen. (The program looks again after a second, though nothing moves, and a question goes
/// out a second after it was turned on, or after the start.)
const A_MOMENT: Duration = Duration::from_millis(2000);

/// What a server says that has measured a Kp of 7 all the time.
fn seven(question: &[u8]) -> (Vec<u8>, Then) {
    let question = std::str::from_utf8(question).expect("a question");
    let day = |name: &str| question.split_once(name).expect("a day").1[..10].to_string();
    let times: Vec<String> = [day("?start="), day("&end=")]
        .iter()
        .flat_map(|day| (0..24).step_by(3).map(move |hour| format!("\"{day}T{hour:02}:00:00Z\"")))
        .collect();
    let content = format!(r#"{{"meta":{{"source":"a test"}},"datetime":[{}],"Kp":[{}]}}"#, times.join(","), vec!["7.000"; 16].join(","));
    (format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{content}", content.len()).into_bytes(), Then::Ends)
}

/// A folder that is gone when this is.
struct Disk(PathBuf);

impl Disk {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("atlas-lights-{name}-{}", std::process::id()));
        std::fs::create_dir(&path).expect("make a folder");
        Self(path)
    }

    fn phone(&self) -> Phone {
        let server = Server {
            places: vec![Place::Answers],
            search: Arc::default(),
            shows: Shows::Right,
            holds: Arc::default(),
            says: Arc::new(seven),
            piece: 1000,
        };
        let options = "--tier 0 --exposure 1 --no-relief --no-dither".to_string();
        Phone::new(&Model { options, dots: 160, folder: Some(self.0.join("files")), server: Some(server), ..Model::default() })
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Starts it, waits until this is so and there is a picture, and ends it as Android does. All that the log says.
fn start(phone: &Phone, what: &str, done: impl Fn(&[String]) -> bool) -> Vec<String> {
    // SAFETY: it is the function of that name.
    let activity = unsafe { phone.launch_again(&[], ANativeActivity_onCreate) };
    activity.open(SHAPE);
    let window = activity.life().window.expect("a window");
    let mut looks = 0;
    while vulkan::shown(window).is_none() || !done(&phone.log()) {
        assert!(!activity.life().finishing && looks < LOOKS, "it does not come to this: {what}: {:#?}", phone.log());
        looks += 1;
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(A_MOMENT);
    activity.end();
    let log = phone.log();
    assert_eq!(phone.faults(), [""; 0]);
    assert!(!log.iter().any(|line| line.contains("error") || line.contains("panicked")), "{log:#?}");
    log
}

/// Whoever has taken this package has turned nothing on by that. It draws like every other one, and neither asks Java for anything nor
/// writes anything down.
#[test]
fn e2e_internet_a_program_that_nobody_has_turned_it_on_in_asks_nobody() {
    let _gpu = on_android();
    let disk = Disk::new("off");
    let phone = disk.phone();
    let log = start(&phone, "a picture", |_| true);
    assert_eq!((phone.talks(), phone.asked()), (vec![], 0), "{log:#?}");
    assert_eq!(std::fs::read_dir(&disk.0).expect("a folder").count(), 0, "something was written");
    assert!(!log.iter().any(|line| line.contains("kp ")), "{log:#?}");
}

/// Somebody has turned it on in an earlier start. So the server hears one question of 151 bytes, the lights are as strong as its answer says, and the
/// log says whose that is. The next start has it from the disk: from the folder of this program that Android copies nowhere.
#[test]
fn e2e_internet_a_program_that_somebody_has_turned_it_on_in_asks_once() {
    let _gpu = on_android();
    let disk = Disk::new("on");
    let first = Ask::every().next().expect("a first day").text();
    std::fs::create_dir(disk.0.join("no_backup")).expect("a folder");
    let agreed = format!("kp.gfz.de may be asked, at most 24 times in 24 hours:\n{first}");
    std::fs::write(disk.0.join("no_backup/kp.on"), agreed).expect("write");
    let phone = disk.phone();
    let today = || Ask::kp(atlas_sys::unix_time() as i64).expect("a day of the list").text();
    let before = today();
    let is_told = |log: &[String]| log.iter().filter(|line| line.starts_with("kp  ") && line.contains(" 7.00, ")).count();
    for starts in 1..=2 {
        let log = start(&phone, "a number", |log| is_told(log) == starts);
        let said = log.iter().rfind(|line| line.starts_with("kp  ")).expect("the number");
        assert!(said.contains("GFZ"), "{said}");
        let heard: Vec<String> = phone.talks().into_iter().map(|talk| String::from_utf8(talk.heard).expect("text")).collect();
        assert!(heard == [before.clone()] || heard == [today()], "start {starts}: {heard:?}");
        assert_eq!(heard[0].len(), 151);
    }
    let names = |folder: PathBuf| -> Vec<_> {
        let mut names: Vec<_> = std::fs::read_dir(folder).expect("a folder").map(|file| file.expect("a file").file_name()).collect();
        names.sort();
        names
    };
    assert_eq!(
        (names(disk.0.clone()), names(disk.0.join("no_backup"))),
        (vec!["no_backup".into()], ["kp.kept", "kp.lock", "kp.on"].map(Into::into).into())
    );
}

impl Person<'_> {
    fn opens(&mut self) {
        self.taps("Kp ");
        self.is_open = true;
        self.waits_for("TURN O");
    }

    fn closes(&mut self) {
        self.taps("×");
        self.is_open = false;
        self.waits_for("Kp ");
    }
}

/// **All of it, with one finger.** Until it taps the switch nobody is asked. Then somebody is, once, and the number is there with those who have
/// measured it. Off, the lights are as strong as usual, and on once more the number is there again, and nobody is asked for it. And as it
/// was at the end it is in the next start, on or off.
#[test]
fn e2e_internet_one_tap_and_the_lights_are_as_strong_as_they_are_now() {
    let _gpu = on_android();
    let disk = Disk::new("tap");
    let phone = disk.phone();
    let today = || Ask::kp(atlas_sys::unix_time() as i64).expect("a day of the list").text().into_bytes();
    let before = today();
    let mut person = Person::new(&phone, DISPLAY);
    person.waits_for("usual");
    person.opens();
    person.waits_for("It is off. Nobody is asked.");
    person.rests();
    assert_eq!((phone.talks(), phone.asked()), (vec![], 0), "somebody was asked before anybody has tapped");
    let is_known = |person: &Person<'_>| {
        person.waits_for("It is on. It asks when a new number is due.");
        person.waits_for("Kp 7.00, measured from");
        person.waits_for("by GFZ");
        person.waits_for("Last asked on 20");
    };
    let asked_once = || {
        let heard: Vec<_> = phone.talks().into_iter().map(|talk| (talk.heard, talk.is_closed)).collect();
        assert!(heard == [(before.clone(), true)] || heard == [(today(), true)], "{heard:?}");
    };
    for _ in 0..3 {
        person.has_read_it();
        person.taps("TURN ON");
        is_known(&person);
        person.taps("TURN OFF");
        person.waits_for("It is off. Nobody is asked.");
        person.waits_for("Last asked on 20");
        asked_once();
    }
    person.has_read_it();
    person.taps("TURN ON");
    is_known(&person);
    person.closes();
    person.waits_for("Kp 7.0");
    person.waits_for("now");
    person.ends();

    let mut person = Person::new(&phone, DISPLAY);
    person.waits_for("Kp 7.0");
    person.waits_for("now");
    person.opens();
    is_known(&person);
    person.taps("TURN OFF");
    person.waits_for("It is off. Nobody is asked.");
    person.ends();

    let person = Person::new(&phone, DISPLAY);
    person.waits_for("usual");
    person.rests();
    asked_once();
    person.ends();
}
