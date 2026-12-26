//! The page on which somebody turns the internet on (docs/parts/internet.md), on a phone that is played, as `program.rs` plays it: what
//! people read there is read out of the picture that they see, and what they do is done with fingers where they see the buttons.
//!
//! Only with the feature: `cargo test -p atlas_android --features internet,e2e/internet --test internet_page`.

mod person;

use atlas_engine::vulkan_trace::{counts, since};
use atlas_frame::panel::Panel;
use atlas_sys::Instant;
use atlas_window::android::stand_in::{Fingers, Shape};
use person::{Display, Person, on, on_android, phone, server};
use std::time::Duration;

/// Hardly anything in the picture but the globe, always in the same light, and so drawn quickly. The northern lights are on: by day nobody
/// sees them. (Android takes 91 characters.)
const PLAIN: &str = "--time 1.75e9 --exposure 1 --tier 0 --no-dither --no-atmosphere --no-stars";

/// Turned in every way, with one to four pixels to a point. The page is as high as its words, and may be anywhere in what is said here: its
/// rows are counted from the lower edge of the picture if that is higher than wide, and its columns from the left one.
const DISPLAYS: [Display; 6] = [
    on((360, 800, 0), 1, ([24, 24], 8, 4, 1), ([0, 384], 45, 26, 1)),
    on((800, 360, 1), 1, ([48, 24], 8, 4, 1), ([0, 0], 64, 23, 1)),
    on((720, 1600, 2), 2, ([48, 48], 8, 4, 2), ([0, 768], 45, 26, 2)),
    on((1600, 720, 3), 2, ([96, 48], 8, 4, 2), ([0, 0], 64, 23, 2)),
    on((720, 1600, 2), 3, ([72, 72], 9, 5, 2), ([0, 576], 45, 32, 2)),
    on((720, 1600, 0), 4, ([96, 96], 8, 4, 3), ([0, 576], 45, 32, 2)),
];

/// What the button in the corner says while nobody is asked, and what the page begins with.
const OFF: [&str; 2] = ["usual", "It is off. Nobody is asked."];

/// What people do with it.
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

    /// The part of the picture that no page has ever covered, whatever is on it.
    fn map(&self) -> Vec<[u8; 3]> {
        let Shape { width, height, .. } = self.display.shape;
        let (across, pixels) = self.picture().expect("a picture");
        let is_map =
            |at: usize| if width > height { at % across as usize >= 520 * across as usize / 800 } else { at < pixels.len() * 45 / 100 };
        // (The button in the corner is no map.)
        let Panel { at, columns, rows, scale, .. } = person::grid(self.display.closed);
        let is_button = |at_pixel: usize| {
            let (x, y) = (at_pixel as u32 % across, at_pixel as u32 / across);
            (at[0]..at[0] + 8 * columns * scale).contains(&x) && (at[1]..at[1] + 16 * rows * scale).contains(&y)
        };
        (0..pixels.len()).filter(|at| is_map(*at) && !is_button(*at)).map(|at| pixels[at]).collect()
    }
}

/// **It is off at the first start, and one tap on the page turns it on, and one more off again.** Opening the page or closing it does neither.
/// All buttons are where a finger finds them, whichever way a display is turned and however many pixels it has to a point, and a finger that
/// leaves one on the side presses nothing. Nor does one that Android takes for a gesture of its own, as it does with one that goes home.
#[test]
fn e2e_on_android_the_internet_is_off_until_somebody_turns_it_on() {
    let _gpu = on_android();
    for display in DISPLAYS {
        let phone = phone(display, PLAIN);
        let mut person = Person::new(&phone, display);
        for _ in 0..2 {
            person.waits_for("Kp 3.0");
            person.waits_for(OFF[0]);
            person.opens();
            person.waits_for(OFF[1]);
            person.waits_for("kp.gfz.de");
            person.closes();
        }
        person.opens();
        for (label, before, after) in [("TURN ON", OFF[1], "It is on"), ("TURN OFF", "It is on", OFF[1])] {
            let at = person.waits_for(label);
            let at = person.middle(at, label);
            person.down(0, at);
            person.waits(&format!("{label} looks pressed"), |person| person.is_pressed(at));
            // Off it, on the map.
            person.moves(0, person.on_the_map());
            person.up(0);
            person.waits(&format!("{label} is let go"), |person| !person.is_pressed(at));
            // (If there is more on it than there is room for, that finger has moved it.)
            person.brings_back(before);
            // On it, until Android takes it away.
            person.down(0, at);
            person.waits(&format!("{label} looks pressed once more"), |person| person.is_pressed(at));
            let taken = person.fingers.after(0.1).cancelled();
            person.activity.input(taken);
            person.waits(&format!("{label} is let go once more"), |person| !person.is_pressed(at));
            person.waits_for(label);
            person.waits_for(before);
            person.taps(label);
            person.waits_for(after);
            // Closed, the button in the corner says so too, and nothing of that turns it on or off.
            person.closes();
            assert_eq!(person.finds(OFF[0]).is_some(), after == OFF[1], "{label}: {:#?}", person.reads());
            person.opens();
            person.waits_for(after);
        }
        person.ends();
    }
}

/// A finger that went down on the page moves no globe, wherever it goes, and one that went down on the map presses nothing on the page.
#[test]
fn e2e_on_android_a_finger_on_the_page_moves_no_globe() {
    let _gpu = on_android();
    for display in [DISPLAYS[0], DISPLAYS[3]] {
        let phone = phone(display, PLAIN);
        let mut person = Person::new(&phone, display);
        person.opens();
        person.rests();
        let begins = person.map();
        let words = person.waits_for("Nobody is asked");
        let words = person.middle(words, "Nobody is asked");
        let turn = person.waits_for("TURN ON");
        let turn = person.middle(turn, "TURN ON");
        let map = person.on_the_map();
        for from in [words, turn] {
            person.strokes(0, &[from, map, (map.0 + 40.0, map.1 + 30.0), words]);
            assert!(person.map() == begins, "a finger on the page moves the globe at {display:?}");
        }
        person.strokes(0, &[map, (map.0 + 30.0, map.1 + 40.0), turn]);
        assert!(person.map() != begins, "a finger on the map does not move it at {display:?}");
        assert!(person.finds(OFF[1]).is_some(), "it presses a button at {display:?}: {:#?}", person.reads());
        person.ends();
    }
}

/// At rest nothing is drawn for it, open or closed, on or off. And one tap that is over at once is enough for each of its buttons.
#[test]
fn e2e_on_android_the_page_rests_with_the_picture() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, PLAIN);
    let mut person = Person::new(&phone, display);
    person.is_quick = true;
    let rests = |person: &Person<'_>, what: &str| {
        person.rests();
        let before = counts();
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(since(&before).iter().find(|(name, _)| *name == "vkQueuePresentKHR"), None, "{what}");
    };
    person.waits_for("Kp 3.0");
    rests(&person, "closed and off");
    person.opens();
    rests(&person, "open and off");
    person.taps("TURN ON");
    person.waits_for("It is on");
    rests(&person, "open and on");
    person.closes();
    rests(&person, "closed and on");
    person.ends();
}

/// The phone is turned while the page is open, and a finger on its button: it is on the other side then, and that finger presses nothing.
#[test]
fn e2e_on_android_the_page_goes_with_the_display() {
    let _gpu = on_android();
    let phone = phone(DISPLAYS[0], PLAIN);
    let mut person = Person::new(&phone, DISPLAYS[0]);
    person.opens();
    for display in [DISPLAYS[1], DISPLAYS[0]] {
        let at = person.waits_for("TURN ON");
        let at = person.middle(at, "TURN ON");
        person.down(0, at);
        person.waits("it looks pressed", |person| person.is_pressed(at));
        person.activity.reshape(display.shape);
        person.display = display;
        person.waits_for("TURN ON");
        person.up(0);
        person.rests();
        assert!(person.finds(OFF[1]).is_some(), "{:#?}", person.reads());
    }
    person.ends();
}

/// The large button can be pressed down to its last pixel, for it ends above the bar that Android may lay over the lowest 48 points. And what
/// is below it is no button.
#[test]
fn e2e_on_android_the_page_ends_above_the_bar() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, PLAIN);
    let mut person = Person::new(&phone, display);
    person.opens();
    for (y, says) in [(800.0 - 24.0, OFF[1]), (800.0 - 49.0, "It is on")] {
        person.down(0, (180.0, y));
        person.up(0);
        person.rests();
        assert!(person.finds(says).is_some(), "{y}: {:#?}", person.reads());
    }
    person.ends();
}

/// While the program measures itself nothing of it is there, not even what draws it.
#[test]
fn e2e_on_android_the_page_is_not_measured() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    const DRAWS_IT: &str = "what draws the panel";
    let options = "--time 1.75e9 --exposure 1 --tier 0 --no-dither --no-atmosphere --frames 2";
    for (options, is_there) in [(options.to_string(), true), (format!("{options} --measure"), false)] {
        let phone = phone(display, &options);
        let person = Person::new(&phone, display);
        if is_there {
            person.waits_for("Kp 3.0");
        } else {
            person.waits("it has measured", |person| person.said("measured everything").is_some());
        }
        assert_eq!(person.said(DRAWS_IT).is_some(), is_there, "{:#?}", phone.log());
        person.ends();
    }
}

/// For what comes of it one display is enough.
const DISPLAY: Display = DISPLAYS[0];

/// **Whoever taps twice on TURN OFF has turned it off.** With the next picture TURN ON stands in the same place. The second tap may be there with
/// the first one, or before that picture, or after it. Or the program hears of it much later, for it had to wait for something: it is a finger's own
/// time that counts. And whoever has read the page can turn it on again.
#[test]
fn e2e_on_android_two_taps_on_off_are_off() {
    let _gpu = on_android();
    let phone = phone(DISPLAY, PLAIN);
    let mut person = Person::new(&phone, DISPLAY);
    let turned = |what: &str| phone.log().iter().filter(|line| line.contains(&format!("turned {what}"))).count();
    let seconds = || Instant::now().nanoseconds() as f64 * 1.0e-9;
    person.opens();
    for (nth, second) in (1..).zip(["at once", "before the picture", "after it", "made right after it, and heard of much later"]) {
        person.has_read_it();
        person.taps("TURN ON");
        person.waits_for("It is on");
        let at = person.waits_for("TURN OFF");
        let (x, y) = person.middle(at, "TURN OFF");
        let tap = |fingers: &mut Fingers| [fingers.after(0.05).down(0, x, y), fingers.after(0.05).up(0)];
        if second == "at once" {
            let both = [tap(&mut person.fingers), tap(&mut person.fingers)].concat();
            person.activity.inputs(both);
        } else {
            let before = turned("off");
            person.activity.inputs(tap(&mut person.fingers).into());
            if second == "before the picture" {
                person.waits("it is turned off", |_| turned("off") > before);
            } else {
                person.waits_for("TURN ON");
            }
            if second.starts_with("made") {
                let made = seconds();
                std::thread::sleep(Duration::from_millis(1100));
                // (These have the time of the clock that the program goes by. The others have one of their own, which it does not believe.)
                person.activity.inputs(tap(Fingers::default().after(made)).into());
            } else {
                person.activity.inputs(tap(&mut person.fingers).into());
            }
        }
        person.rests();
        assert!(person.finds(OFF[1]).is_some() && person.finds("TURN ON").is_some(), "{second}: {:#?}", person.reads());
        assert_eq!(turned("on"), nth, "{second}: {:#?}", phone.log());
    }
    // With the time of now that finger is one that means it.
    let at = person.waits_for("TURN ON");
    let (x, y) = person.middle(at, "TURN ON");
    let fingers = &mut Fingers::default();
    person.activity.inputs(vec![fingers.after(seconds()).down(0, x, y), fingers.after(0.001).up(0)]);
    person.waits_for("It is on");
    person.ends();
}

/// **Nobody is asked before somebody has tapped TURN ON, then somebody is asked once, and after TURN OFF nobody is.** And a program that is
/// started anew is as it was left, whichever that is. (So that one that is on asks at once, and one that is off would if it could, nothing
/// is left each time of when somebody was asked last.)
#[test]
fn e2e_on_android_only_who_turns_it_on_has_somebody_asked() {
    let _gpu = on_android();
    let folder = server::folder("asks");
    let start = || server::phone(DISPLAY, Some(&folder), server::options());
    // Off, as it comes. To open the page and to close it is not to turn it on, nor is the map.
    let phone = start();
    let mut person = Person::new(&phone, DISPLAY);
    person.opens();
    person.closes();
    let map = person.on_the_map();
    person.strokes(0, &[map, (map.0 + 30.0, map.1 + 40.0)]);
    person.opens();
    person.waits_for(OFF[1]);
    person.rests();
    assert_eq!(server::asked(&phone), 0, "nobody has turned it on");
    assert!(!person.reads().iter().any(|line| line.contains("Last asked")), "{:#?}", person.reads());
    // On: one question, and what came is on show at once, with whose it is, and when that was.
    person.taps("TURN ON");
    for what in
        [server::MEASURED, "GFZ Helmholtz Centre", "creativecommons.org/licenses/by/4.0", "Last asked on 20", "It is on. It asks when"]
    {
        person.waits_for(what);
    }
    assert_eq!(server::asked(&phone), 1);
    person.closes();
    person.waits_for("Kp 6.3");
    person.waits_for("now");
    person.ends();
    drop(phone);
    // It was left on: it asks by itself, and nobody has to tap anything for that.
    server::forget(&folder);
    let phone = start();
    let mut person = Person::new(&phone, DISPLAY);
    person.waits_for("Kp 6.3");
    assert_eq!(server::asked(&phone), 1, "it was left on");
    // Off again: the lights are as usual at once.
    person.opens();
    person.taps("TURN OFF");
    person.waits_for(OFF[1]);
    person.waits_for("Kp 3.00, as usual");
    person.closes();
    person.waits_for(OFF[0]);
    person.rests();
    assert_eq!(server::asked(&phone), 1, "it is off");
    person.ends();
    drop(phone);
    // It was left off.
    server::forget(&folder);
    let phone = start();
    let mut person = Person::new(&phone, DISPLAY);
    person.waits_for(OFF[0]);
    person.opens();
    person.waits_for(OFF[1]);
    person.rests();
    assert_eq!(server::asked(&phone), 0, "it was left off");
    person.ends();
}

/// A phone on which nothing can be kept: when somebody was asked last could not be either, and so nobody ever is. The page says that
/// something is wrong, and does not say that somebody is asked.
#[test]
fn e2e_on_android_where_nothing_can_be_kept_nobody_is_asked() {
    let _gpu = on_android();
    let folder = server::folder("nothing").join("is_not_there/files");
    let phone = server::phone(DISPLAY, Some(&folder), server::options());
    let mut person = Person::new(&phone, DISPLAY);
    person.opens();
    person.taps("TURN ON");
    person.waits_for("What is wrong: ");
    let says = person.reads();
    assert!(!says.iter().any(|line| line.contains("It asks") || line.contains("asks just now")), "{says:#?}");
    person.rests();
    assert_eq!(server::asked(&phone), 0);
    person.ends();
}
