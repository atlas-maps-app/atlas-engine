//! The debug package's panel on a phone that is played, as `program.rs` plays it (docs/parts/panel.md): what people read on it
//! is read out of the picture that they see, and what they do is done with fingers where they see the buttons. So nobody here
//! knows of the program more than people do, but where on the display the panel is, which was worked out by hand.
//!
//! Only with the feature: `cargo test -p atlas_android --features debug,e2e/debug --test debug_panel`.

mod person;

use atlas_engine::vulkan_trace::answers::{Report, change_reports, change_surface_capabilities, misread};
use atlas_engine::vulkan_trace::{counts, journal, since};
use atlas_frame::panel::Panel;
use atlas_vk::{
    VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT, VK_FORMAT_R8G8B8A8_UNORM, VK_IMAGE_USAGE_TRANSFER_SRC_BIT,
};
use atlas_window::android::stand_in::{Do, Fingers, Model, Packed, Phone, Reader, Shape};
use atlas_window::{Key, ndk};
use e2e::panel::read;
use person::{Display, Person, Where, grid, on, on_android, phone};
use std::time::Duration;

/// Hardly anything in the picture but the globe, always in the same light, and so drawn quickly. (Android takes 91 characters.)
const PLAIN: &str = "--time 1.75e9 --exposure 1 --tier 0 --no-aurora --no-dither --no-atmosphere --no-stars";
/// Turned in every way, with one to four pixels to a point. (With three and with four a picture as large as a phone's would take
/// too long here. So these are smaller than any phone, and there is more to a page than there is room for.)
const DISPLAYS: [Display; 10] = [
    on((360, 800, 0), 1, ([24, 24], 8, 4, 1), ([0, 384], 45, 26, 1)),
    on((800, 360, 1), 1, ([48, 24], 8, 4, 1), ([0, 0], 53, 23, 1)),
    on((360, 800, 2), 1, ([24, 24], 8, 4, 1), ([0, 384], 45, 26, 1)),
    on((800, 360, 3), 1, ([48, 24], 8, 4, 1), ([0, 0], 53, 23, 1)),
    on((720, 1600, 0), 2, ([48, 48], 8, 4, 2), ([0, 768], 45, 26, 2)),
    on((1600, 720, 3), 2, ([96, 48], 8, 4, 2), ([0, 0], 53, 23, 2)),
    on((540, 1200, 2), 3, ([72, 72], 9, 5, 2), ([0, 528], 34, 21, 2)),
    on((1240, 560, 1), 3, ([144, 72], 9, 5, 2), ([0, 0], 42, 18, 2)),
    on((720, 1600, 2), 4, ([96, 96], 12, 6, 2), ([0, 704], 45, 28, 2)),
    on((1600, 720, 1), 4, ([192, 96], 12, 6, 2), ([0, 0], 56, 23, 2)),
];

/// What people do on the panel.
impl Person<'_> {
    fn opens(&mut self) {
        // (It may say how many pictures a second there were by now.)
        self.waits("the button that opens it", |person| person.finds("debug").or(person.finds("/s")).is_some());
        let at = self.middle((2, 1), "xxxx");
        self.down(0, at);
        self.up(0);
        self.is_open = true;
        self.waits_for("PARTS");
    }

    fn page(&mut self, name: &str) {
        self.taps(name);
        // It begins there again.
        self.rests();
    }

    /// Where the camera is, to all digits: a mark says so.
    fn camera(&mut self, nth: usize) -> String {
        self.page("DO");
        self.taps("MARK THIS");
        self.waits("a mark", |person| person.said(&format!("mark {nth} again:")).is_some());
        let line = self.said(&format!("mark {nth}: ")).expect("a mark");
        line.split_once(", camera ").expect("a camera").1.to_string()
    }
}

/// In the order in which they are on the page, for it is moved down from one to the next.
const PARTS: [&str; 26] = [
    "land", "lakes", "ice", "relief", "rivers", "borders", "roads", "houses", "names", "grid", "surface", "photos", "aurora", "air",
    "fast air", "fast sky", "sun", "Moon", "planets", "stars", "full res", "auto", " 1 ", " 2 ", " 3 ", " 4 ",
];
const TO_DO: [&str; 12] = [
    "MARK THIS",
    "save the log",
    "share the log",
    "measure",
    "globe",
    "Europe",
    "Finland",
    "aurora",
    "Everest",
    "home",
    // (With "auto" behind it, but for where there is no room for that.)
    "exposure",
    "crash on purpose",
];

/// Whichever way a display is turned, and however many pixels it has to a point: every button is where a finger finds it. It
/// looks different while one is on it, and nothing happens if that leaves it on the side.
#[test]
fn e2e_on_android_a_finger_finds_every_button() {
    let _gpu = on_android();
    for display in DISPLAYS {
        let phone = phone(display, PLAIN);
        let mut person = Person::new(&phone, display);
        person.opens();
        for (page, buttons) in [("PARTS", &PARTS[..]), ("DO", &TO_DO[..])] {
            person.page(page);
            for label in buttons {
                let there = person.brings(label);
                let at = person.middle(there, label);
                assert!(!person.is_pressed(at), "{label} at {display:?}");
                person.down(0, at);
                person.waits(&format!("{label} looks pressed"), |person| person.is_pressed(at));
                // Off it, on the map.
                person.moves(0, person.on_the_map());
                person.up(0);
                person.waits(&format!("{label} is let go"), |person| !person.is_pressed(at));
                if person.finds(label) != Some(there) {
                    // (On its way to the map it has moved a page that is longer than its half of the display. So once more from the top.)
                    person.page(page);
                }
            }
        }
        assert_eq!((person.said("mark "), phone.crashes()), (None, 0));
        person.ends();
    }
}

/// The files of the package that these parts are in.
fn shipped() -> Vec<Packed> {
    let names = ["land.mosaic", "lakes.mosaic", "ice.mosaic", "rivers.strokes", "borders.strokes", "ground.heights", "places.names"];
    let file = |name| Packed {
        name,
        bytes: std::fs::read(e2e::source::root().join("assets").join(name)).expect("it is there").into(),
        breaks_after: None,
    };
    names.into_iter().chain(["open_sans.letters", "stars.lights"]).map(file).collect()
}

/// A switch does what its key does: the same map comes of it, and the switch says the same, in the same picture. What is not there stays away, and
/// the panel says why, in the words of the log.
#[test]
fn e2e_on_android_a_switch_does_what_its_key_does() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = Phone::new(&Model {
        options: "--time 1.75e9 --exposure 1 --tier 1 --no-dither --no-relief --lat 47 --lon 8 --alt 6000000".into(),
        dots: 160,
        files: shipped(),
        ..Model::default()
    });
    let mut person = Person::new(&phone, display);
    person.opens();
    person.page("PARTS");
    // (All signs in one picture, for the next one may have another. The sentence above them may have the same words in it.)
    let signs = |person: &Person<'_>, name: &str| {
        let rows = person.reads();
        ['●', '○', '–'].into_iter().find(|sign| rows.iter().any(|row| row.contains(&format!("{sign}{name} "))))
    };
    let sign = |person: &Person<'_>, name: &str| {
        let there = std::cell::Cell::new(None);
        person.waits(&format!("a switch for {name}"), |person| {
            there.set(signs(person, name));
            there.get().is_some()
        });
        there.get().expect("a sign")
    };
    // The map is above the panel.
    let map = |person: &Person<'_>| person.picture().expect("a picture").1[..360 * 384].to_vec();
    for (name, key, shows) in [
        ("land", Key::C, true),
        ("lakes", Key::K, true),
        ("ice", Key::I, true),
        ("relief", Key::J, true),
        ("rivers", Key::V, true),
        ("borders", Key::B, true),
        ("names", Key::P, true),
        ("grid", Key::G, true),
        ("air", Key::T, true),
        // By day over Europe there is nothing to be seen of these.
        ("aurora", Key::N, false),
        ("sun", Key::U, false),
        ("Moon", Key::M, false),
        ("planets", Key::O, false),
        ("stars", Key::H, false),
        // At rest there are all pixels in any case.
        ("full res", Key::Digit5, false),
    ] {
        let (first, before) = (sign(&person, name), map(&person));
        // (All is on at first, but for what the options leave out, or fix.)
        assert_eq!(first, if ["relief", "full res"].contains(&name) { '○' } else { '●' }, "{name}");
        person.key(key);
        person.waits(&format!("the key for {name}"), |person| sign(person, name) != first);
        let (second, by_key) = (sign(&person, name), map(&person));
        assert!("●○".contains(second), "{name}: {second}");
        // (Light and shadow come little by little, so that no two pictures need to be the same until all are there.)
        let is_slow = name == "relief";
        if is_slow {
            person.waits("light and shadow", |person| map(person) != before);
        } else {
            assert_eq!(by_key != before, shows, "{name}: whether anything has changed on the map");
        }
        person.key(key);
        person.waits(&format!("the key for {name} once more"), |person| sign(person, name) == first);
        person.waits(&format!("{name}: the same map once it is back"), |person| map(person) == before);
        person.taps(&format!("{first}{name} "));
        person.waits(&format!("a finger on {name}"), |person| sign(person, name) == second);
        person.waits(&format!("{name}: the map that the key makes, by finger"), |person| is_slow || map(person) == by_key);
        person.taps(&format!("{second}{name} "));
        person.waits(&format!("a finger on {name} once more"), |person| sign(person, name) == first && map(person) == before);
    }
    // Quality: fixed, and by itself again.
    for (button, key) in [(" 3 ", Key::Digit3), (" 1 ", Key::Digit1)] {
        person.taps(button);
        person.page("NOW");
        person.waits_for(&format!("{} of 4, fixed", button.trim()));
        person.page("PARTS");
        person.key(Key::Digit0);
        person.page("NOW");
        person.waits_for("by itself");
        person.key(key);
        person.waits_for(&format!("{} of 4, fixed", button.trim()));
        person.page("PARTS");
        person.taps("auto");
        person.page("NOW");
        person.waits_for("by itself");
        person.page("PARTS");
    }
    // What is switched is in the log, whichever way. And the light is on the other page: the options have fixed it here.
    person.taps("○full res ");
    person.waits_for("●full res ");
    assert_eq!(person.said("switched: "), Some("switched: full res on".into()));
    person.taps("●full res ");
    person.waits_for("○full res ");
    assert_eq!(person.said("switched: "), Some("switched: full res off".into()));
    person.page("DO");
    person.taps("○exposure auto ");
    person.waits_for("●exposure auto ");
    assert_eq!(person.said("switched: "), Some("switched: exposure by itself".into()));
    person.key(Key::X);
    person.waits_for("○exposure auto ");
    person.key(Key::X);
    person.waits_for("●exposure auto ");
    person.taps("●exposure auto ");
    person.waits_for("○exposure auto ");
    assert_eq!(person.said("switched: "), Some("switched: exposure fixed".into()));
    person.page("PARTS");
    // The surface of the ground takes the place of the land, and gives it back.
    let before = map(&person);
    person.taps("○surface ");
    person.waits("the surface", |person| sign(person, "surface") == '●');
    assert_eq!(sign(&person, "land"), '–');
    // (Quality goes by itself now, and over the surface the air gets better by that. It is compared with a later picture.)
    person.rests();
    let surface = map(&person);
    assert!(surface != before, "it looks like the land");
    person.taps("–land ");
    person.waits_for("no land: ");
    assert_eq!((sign(&person, "surface"), sign(&person, "land"), map(&person) == surface), ('●', '–', true), "nobody can have both");
    person.taps("●surface ");
    person.waits("the land", |person| (sign(person, "surface"), sign(person, "land")) == ('○', '●'));
    // (Names come down a thousandth of a pixel beside where they were: `Names::stand_on` does not know their first place any more.)
    let others = |person: &Person<'_>| {
        let far = |(a, b): (&[u8; 3], &[u8; 3])| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
        map(person).iter().zip(&before).map(far).fold((0, 0), |(count, most), far| (count + u32::from(far > 0), far.max(most)))
    };
    person.waits("the same land as before", |person| others(person).1 <= 1);
    // None of these come with the program.
    for (name, says) in [
        ("roads", "roads: this package has no "),
        ("houses", "the buildings stay as they are: "),
        ("photos", "photos: there are none here."),
    ] {
        person.taps(&format!("{name} "));
        person.waits(&format!("why there is no {name}"), |person| sign(person, name) == '–' && person.finds(says).is_some());
    }
    person.ends();
}

/// Photos of the ground go and come back with a finger, and lie on the surface: whoever switches them on without that is told so, and has them
/// with it. If their file is not there any more the panel says so, and the ground stays as it is without them.
#[test]
fn e2e_on_android_photos_have_a_switch() {
    let _gpu = on_android();
    // (Android has room for 91 characters, and a folder for files that nobody needs for long has a long name.)
    let folder = std::env::temp_dir().join(format!("atlas-photos-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let (here, file) = (std::env::current_dir().expect("a folder"), folder.join("some"));
    std::fs::write(&file, e2e::photos::file(1500.0)).expect("write");
    std::env::set_current_dir(&folder).expect("go there");
    let phone = Phone::new(&Model {
        options: "--time 1.75e9 --exposure 1 --tier 0 --no-dither --lat 46 --lon 7.7 --alt 4e4 --photos some".into(),
        dots: 160,
        files: shipped().into_iter().filter(|file| ["land.mosaic", "ground.heights"].contains(&file.name)).collect(),
        ..Model::default()
    });
    let mut person = Person::new(&phone, DISPLAYS[0]);
    person.opens();
    person.page("PARTS");
    let map = |person: &Person<'_>| {
        person.rests();
        person.picture().expect("a picture").1[..360 * 384].to_vec()
    };
    let others = |a: &[[u8; 3]], b: &[[u8; 3]]| a.iter().zip(b).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 8)).count();
    person.waits_for("●surface ");
    person.waits_for("●photos ");
    let with = map(&person);
    let images = || {
        let calls = counts();
        let of = |name| calls.iter().find(|(is, _)| *is == name).map_or(0, |(_, count)| *count);
        of("vkCreateImage") - of("vkDestroyImage")
    };
    let there = images();
    assert!(phone.log().iter().any(|line| line.contains(e2e::photos::ABOUT.notice)), "{:#?}", phone.log());
    person.taps("●photos ");
    person.waits_for("○photos ");
    let without = map(&person);
    assert_eq!(images(), there - 1, "nobody sees them, and their image is still in memory");
    let seen = others(&with, &without);
    assert!(seen > with.len() / 20, "{seen} pixels show photos");
    person.taps("○photos ");
    person.waits_for("●photos ");
    assert!(map(&person) == with, "other photos than before");
    assert_eq!(images(), there);
    // Without the surface nothing of them is seen, and with the next one they are there again.
    person.taps("●photos ");
    person.waits_for("○photos ");
    person.taps("●surface ");
    person.waits_for("○surface ");
    person.taps("○photos ");
    person.waits_for("They lie on the surface, and that is off.");
    person.waits_for("●photos ");
    person.taps("○surface ");
    person.waits_for("●surface ");
    assert!(map(&person) == with, "a surface without its photos, or with others");
    // And without their file.
    person.taps("●photos ");
    person.waits_for("○photos ");
    std::fs::remove_file(&file).expect("take it away");
    person.taps("○photos ");
    person.waits_for("photos: some: ");
    person.waits_for("–photos ");
    person.waits_for("●surface ");
    assert!(map(&person) == without, "another ground than without photos");
    person.ends();
    std::env::set_current_dir(here).expect("go back");
    std::fs::remove_dir_all(&folder).expect("clean up");
}

/// With the surface of the ground on, every other switch does what it always does: on and off, and back. None of them brings the land back, which
/// nobody can have as well, or takes the surface away. And once that is off every one says what it said before.
#[test]
fn e2e_on_android_every_switch_works_over_the_surface() {
    let _gpu = on_android();
    let phone = Phone::new(&Model {
        options: "--time 1.75e9 --exposure 1 --tier 0 --no-dither --no-relief --lat 47 --lon 8 --alt 6000000".into(),
        dots: 160,
        files: shipped(),
        ..Model::default()
    });
    let mut person = Person::new(&phone, DISPLAYS[0]);
    person.opens();
    person.page("PARTS");
    // One sign for each switch, in the order of `PARTS`, below the row that says what the signs mean.
    let signs = |person: &Person<'_>| -> Vec<char> {
        let rows = person.reads();
        rows.iter().skip(5).flat_map(|row| row.chars()).filter(|c| "●○–".contains(*c)).collect()
    };
    let place = |name: &str| PARTS.iter().position(|part| *part == name).expect("a switch");
    let (land, surface, count) = (place("land"), place("surface"), place("full res") + 1);
    person.waits("all switches", |person| signs(person).len() == count);
    let first = signs(&person);
    let mut with_it = first.clone();
    (with_it[land], with_it[surface]) = ('–', '●');
    person.taps("○surface ");
    person.waits("the surface", |person| signs(person) == with_it);
    let errors = phone.errors();
    // (There are no files for roads and houses, and none with photos.)
    for (nth, name) in
        PARTS[..count].iter().enumerate().filter(|(_, name)| !["land", "surface", "roads", "houses", "photos"].contains(name))
    {
        let before = with_it[nth];
        assert!("●○".contains(before), "{name}: {before}");
        let after = if before == '●' { '○' } else { '●' };
        for (from, to) in [(before, after), (after, before)] {
            person.taps(&format!("{from}{name} "));
            let mut says = with_it.clone();
            says[nth] = to;
            person.waits(&format!("{name}, from {from} to {to}, and nothing else"), |person| signs(person) == says);
        }
    }
    assert_eq!(phone.errors(), errors);
    person.taps("●surface ");
    person.waits("all as it was", |person| signs(person) == first);
    person.ends();
}

/// Whoever draws a marked picture again has to know with how many pixels the world was drawn in it: only the options say so.
#[test]
fn e2e_on_android_a_mark_knows_how_large_the_world_was() {
    let _gpu = on_android();
    let phone = phone(DISPLAYS[0], "--time 1.75e9 --exposure 1 --tier 0 --no-dither --no-atmosphere --scale 0.7");
    let mut person = Person::new(&phone, DISPLAYS[0]);
    person.opens();
    let mut mark = |nth: usize| {
        person.page("DO");
        person.taps("MARK THIS");
        person.waits("a mark", |person| person.said(&format!("mark {nth} again: ")).is_some());
        let lines = ["mark {nth}: ", "mark {nth} again: "].map(|line| person.said(&line.replace("{nth}", &nth.to_string())).unwrap());
        // It has all pixels, by itself, after this.
        person.page("PARTS");
        person.taps("○full res ");
        person.rests();
        lines
    };
    let [line, again] = mark(1);
    assert!(line.contains(", world at 0.7") && line.contains(" fixed, no northern") && again.contains(" --scale 0.7 "), "{line}\n{again}");
    let [line, again] = mark(2);
    assert!(line.contains(", world at 1.00 by itself, ") && !again.contains("--scale"), "{line}\n{again}");
    person.ends();
}

/// Whether two cameras are the same but for so much of it, in radians or in times of how far it is to the middle of the Earth.
fn is_like(one: &str, other: &str, but_for: f64) -> bool {
    let [one, other] = [one, other].map(|camera| camera.split(' ').map(|n| n.parse::<f64>().unwrap()).collect::<Vec<_>>());
    assert_eq!([one.len(), other.len()], [7; 2]);
    let far = other[..3].iter().map(|side| side * side).sum::<f64>().sqrt();
    let is_near = |nth: usize| (one[nth] - other[nth]).abs() <= but_for * if nth < 3 { far } else { 1.0 };
    (0..7).all(is_near)
}

/// What fingers do on the panel is no harm to the camera, and what they do on the map is no button, wherever they go. Each of two does
/// what it began.
#[test]
fn e2e_on_android_a_finger_belongs_to_where_it_went_down() {
    let _gpu = on_android();
    for display in [DISPLAYS[0], DISPLAYS[3]] {
        let phone = phone(display, PLAIN);
        let mut person = Person::new(&phone, display);
        person.opens();
        let begins = person.camera(1);
        // Over the whole panel, out of it over the map, and back.
        let Panel { at, columns, rows, scale, .. } = person.grid();
        let inside = |across: f32, down: f32| {
            (at[0] as f32 + across * (columns * 8 * scale) as f32, at[1] as f32 + down * (rows * 16 * scale) as f32)
        };
        let map = person.on_the_map();
        for page in ["NOW", "PARTS", "LOG", "DO"] {
            person.page(page);
            person.down(0, inside(0.5, 0.95));
            for place in [inside(0.1, 0.3), map, (map.0 + 40.0, map.1 + 30.0), inside(0.9, 0.5)] {
                person.moves(0, place);
            }
            person.up(0);
        }
        assert_eq!(person.camera(2), begins, "a finger on the panel moves the camera");

        // From the map over the buttons, and there it goes up.
        person.page("DO");
        let (crash, mark) = (person.waits_for("crash on"), person.waits_for("MARK THIS"));
        let marks = person.said("mark ");
        let beside = (map.0 + 30.0, map.1 + 40.0);
        let stroke = [map, beside, person.middle(mark, "MARK THIS"), person.middle(crash, "crash on"), beside];
        person.strokes(0, &stroke);
        assert_eq!((person.said("mark "), phone.crashes(), person.finds("Tap it again")), (marks, 0, None));
        let moved = person.camera(3);
        assert!(!is_like(&moved, &begins, 1.0e-2), "a finger on the map moves nothing: {moved}");
        person.taps("home");
        assert_eq!(person.camera(4), begins);

        // From one button to the one beside it, and there it goes up: that is neither of them.
        person.page("DO");
        let (one, other) = (person.waits_for("globe"), person.waits_for("Europe"));
        assert_eq!(one.1, other.1, "they are not beside each other");
        let (one, other) = (person.middle(one, "globe"), person.middle(other, "Europe"));
        person.down(0, one);
        person.moves(0, other);
        person.up(0);
        assert_eq!(person.camera(5), begins, "a finger presses what it did not go down on");

        // From the map onto a button at the edge of the panel, and there it goes up: the globe has followed it to there, as it does where
        // no panel is.
        let Shape { width, height, .. } = display.shape;
        let end = if width > height { (0.49 * width as f32, map.1) } else { (map.0, 0.51 * height as f32) };
        let there = [0.0, 0.3, 0.6, 1.0].map(|share| (map.0 + share * (end.0 - map.0), map.1 + share * (end.1 - map.1)));
        person.strokes(0, &there);
        assert!(person.said("mark 6: ").is_none() && person.finds("MARK THIS").is_some(), "a finger of the map presses a button");
        let over_it = person.camera(6);
        person.taps("home");
        assert_eq!(person.camera(7), begins);
        person.taps("×");
        person.is_open = false;
        person.waits("it is closed", |person| person.finds("debug").or(person.finds("/s")).is_some());
        person.strokes(0, &there);
        person.opens();
        let without = person.camera(8);
        assert!(is_like(&over_it, &without, 1.0e-9), "{over_it} over the panel, and {without} without it");
        assert!(!is_like(&over_it, &begins, 1.0e-2), "the globe has not moved: {over_it}");
        person.taps("home");
        assert_eq!(person.camera(9), begins);

        // The same while another finger lies on the panel, which then leaves: that one presses what it is on.
        person.page("DO");
        let place = person.waits_for("MARK THIS");
        let place = person.middle(place, "MARK THIS");
        person.down(0, place);
        person.strokes(1, &stroke);
        assert!(person.said("mark 10: ").is_none());
        person.up(0);
        person.waits("the button that it lay on", |person| person.said("mark 10: ").is_some());
        let line = person.said("mark 10: ").unwrap();
        let now = line.split_once(", camera ").unwrap().1;
        assert!(is_like(now, &moved, 1.0e-9), "another finger on the panel is in its way: {line}, and not {moved}");
        person.ends();
    }
}

/// Android takes a finger away if it makes a gesture of its own of it, as it does with a stroke that goes home. Such a finger presses nothing, and
/// the globe is where it was. Nor is anything stuck if the window loses the focus with fingers on it, of whose end nobody hears.
#[test]
fn e2e_on_android_a_finger_that_android_takes_does_nothing() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, PLAIN);
    let mut person = Person::new(&phone, display);
    person.opens();
    let begins = person.camera(1);
    let (map, mark) = (person.on_the_map(), person.waits_for("MARK THIS"));
    let mark = person.middle(mark, "MARK THIS");
    let stroke = [map, (map.0 + 10.0, map.1 + 20.0), (map.0 + 30.0, map.1 + 40.0)];
    person.strokes(0, &stroke);
    let moved = person.camera(2);
    assert!(!is_like(&moved, &begins, 1.0e-2), "a finger on the map moves nothing: {moved}");
    person.taps("home");
    // One alone on a button.
    person.down(0, mark);
    person.waits("it looks pressed", |person| person.is_pressed(mark));
    let taken = person.fingers.after(0.1).cancelled();
    person.activity.input(taken);
    person.waits("it is let go", |person| !person.is_pressed(mark));
    // One on the map, and with it one on a button.
    person.down(0, map);
    person.down(1, mark);
    let taken = person.fingers.after(0.1).cancelled();
    person.activity.input(taken);
    person.rests();
    assert_eq!(person.said("mark 3: "), None, "a finger that was taken away has pressed");
    assert_eq!(person.camera(3), begins);
    // Both once more, and then the window is not the one that people touch.
    person.down(0, map);
    person.down(1, mark);
    person.activity.does(Do::Focus(false));
    person.activity.does(Do::Focus(true));
    person.fingers = Fingers::default();
    person.fingers.after(100.0);
    person.rests();
    assert_eq!(person.camera(4), begins);
    // And the next stroke does what it does without all that.
    person.strokes(0, &stroke);
    let after = person.camera(5);
    assert!(is_like(&after, &moved, 1.0e-9), "{after}, and not {moved}");
    person.ends();
}

/// The lowest button can be pressed down to its last pixel, for it ends above the bar that Android may lay over the lowest 48 points. And
/// what is below it is no button.
#[test]
fn e2e_on_android_the_lowest_button_is_above_the_bar() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, PLAIN);
    let mut person = Person::new(&phone, display);
    person.opens();
    person.page("PARTS");
    let at = person.waits_for(" 4 ");
    let (x, _) = person.middle(at, " 4 ");
    for (y, quality) in [(800.0 - 24.0, "1 of 4, fixed"), (800.0 - 49.0, "4 of 4, fixed")] {
        person.down(0, (x, y));
        person.up(0);
        person.page("NOW");
        person.waits_for(quality);
        person.page("PARTS");
    }
    person.ends();
}

/// At rest nothing is drawn, whatever page is open. While something moves the page about numbers says how fast, and when it
/// is over it goes on saying what that was. Closed it is the button that does.
#[test]
fn e2e_on_android_the_panel_rests_with_the_picture() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, PLAIN);
    let mut person = Person::new(&phone, display);
    person.waits_for("debug");
    person.opens();
    person.waits_for("Nothing moved yet");
    for (what, says) in [
        ("picture   ", "360 × 800, 60 a second"),
        ("quality ", "1 of 4, fixed"),
        ("place ", "20.0000° 10.0000°"),
        ("height ", "17000.0 km"),
        ("looks ", "to 0°, 90° down"),
    ] {
        let (_, row) = person.waits_for(what);
        let line = person.reads()[row as usize].clone();
        assert!(line.contains(says), "{line:?}");
    }
    for page in ["PARTS", "LOG", "DO", "NOW"] {
        person.page(page);
        let before = counts();
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(since(&before).iter().find(|(name, _)| *name == "vkQueuePresentKHR"), None, "{page}");
    }
    let moves = |person: &mut Person<'_>, done: &dyn Fn(&Person<'_>) -> bool| {
        let (x, y) = person.on_the_map();
        for _ in 0..200 {
            person.down(0, (x, y));
            person.moves(0, (x + 25.0, y));
            person.up(0);
            for _ in 0..50 {
                if done(person) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        panic!("it says nothing of the movement: {:#?}", person.reads());
    };
    let rate = |person: &Person<'_>| -> f64 {
        let line = person.reads().into_iter().find(|line| line.contains("/s   GPU ")).unwrap_or_default();
        line.split('/').next().and_then(|number| number.trim().parse().ok()).unwrap_or(0.0)
    };
    person.page("PARTS");
    moves(&mut person, &|person| rate(person) > 0.0);
    person.rests();
    let says = rate(&person);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(rate(&person), says, "at rest it says what the movement was like");
    // (Behind the row with the names of the pages, which has three, and that with the large letters, which has two.)
    person.page("NOW");
    let line = person.reads()[5].clone();
    assert!(["As fast", "Slow", "Uneven"].iter().any(|word| line.contains(word)), "{line:?}");
    person.taps("×");
    person.is_open = false;
    person.waits_for("/s");
    person.rests();
    person.ends();
}

/// Where a finger has moved the map to and lies still there is a picture, and soon after what the panel says of the movement. Then nothing is drawn any
/// more, whatever page is open, or none, though the finger is still there. (As long as it is there is no better one: it may go on at any time.)
#[test]
fn e2e_on_android_a_finger_that_lies_still_draws_nothing() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, "--time 1.75e9 --exposure 1 --no-aurora --no-dither --no-atmosphere --no-stars");
    let mut person = Person::new(&phone, display);
    person.waits_for("debug");
    let shown = |before: &_| since(before).iter().find(|(name, _)| *name == "vkQueuePresentKHR").map_or(0, |(_, count)| *count);
    for page in ["", "NOW", "PARTS", "LOG", "DO"] {
        if page == "NOW" {
            person.opens();
        }
        if !page.is_empty() {
            person.page(page);
        }
        let (x, y) = person.on_the_map();
        person.down(3, (x, y));
        let x = person.drags(3, (x, y), 1.0);
        // (It counts before the last movement. The picture with that may be there at once.)
        let before = counts();
        person.moves(3, (x + 2.0, y));
        person.rests();
        // (One was on its way, one has the last movement, and one says that it is over. There may be one more.)
        let after = shown(&before);
        assert!((1..=4).contains(&after), "{page:?}: {after} pictures after the last movement");
        let before = counts();
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(shown(&before), 0, "{page:?}: pictures while a finger lies there");
        person.fingers.after(3.0);
        person.up(3);
        person.rests();
    }
    person.ends();
}

/// Northern lights over a globe that nobody moves are drawn less often than the display could show them. That is no movement, and not
/// slow. And a mark leads to the picture on show, which at rest is the best one.
#[test]
fn e2e_on_android_northern_lights_are_not_slow() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, "--time 1.75e9 --no-dither --no-atmosphere --no-stars");
    let mut person = Person::new(&phone, display);
    // (Or the picture of a finger on the button would be between, and nobody would see whether the one before it was the best.)
    person.is_quick = true;
    person.opens();
    // (The first pictures are quick ones, and so is whatever comes within 0.3 s of one. Here the best one would look the same, and then it
    // is not drawn. So the page with the mark has to come later than that, or what is on show stays a quick one.)
    person.rests();
    person.camera(1);
    let again = person.said("mark 1 again: ").expect("options");
    assert!(again.contains(" --tier 3 "), "{again}");
    person.taps("aurora");
    person.waits_for("There: aurora");
    person.taps("NOW");
    person.waits_for("Nothing moved yet");
    let before = counts();
    person.waits("lights that move", |_| since(&before).iter().any(|(name, count)| *name == "vkQueuePresentKHR" && *count > 5));
    std::thread::sleep(Duration::from_secs(1));
    person.waits_for("Nothing moved yet");
    person.ends();
}

/// A mark says what the northern lights of the picture come out of. With a table of the air that is an image, and else every pixel works out
/// its own. Where there are none to be seen it says so, whatever is switched on.
#[test]
fn e2e_on_android_a_mark_says_where_the_lights_come_from() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, "--time 1.75e9 --tier 0 --no-dither --no-stars");
    let mut person = Person::new(&phone, display);
    person.opens();
    // (Lights that are in the picture never let it rest.)
    let mark = |person: &mut Person<'_>, nth: usize| {
        person.taps("MARK THIS");
        person.waits("a mark", |person| person.said(&format!("mark {nth} again: ")).is_some());
        person.said(&format!("mark {nth}: ")).expect("a mark")
    };
    person.page("DO");
    let line = mark(&mut person, 1);
    assert!(line.contains(", no northern lights, "), "{line}");
    person.taps("aurora");
    person.waits_for("There: aurora");
    // (By then the eyes are used to the night.)
    person.waits("lights", |person| person.said("makes a program: what fills the image of the aurora").is_some());
    let line = mark(&mut person, 2);
    let (_, size) = line.split_once(", northern lights out of an image of ").unwrap_or_else(|| panic!("{line}"));
    let (size, _) = size.split_once(" texels, ").expect("a size");
    let of = [display.shape.width, display.shape.height].map(|side| side as f64);
    for (texels, pixels) in size.split(" x ").map(|side| side.parse::<f64>().expect("a number")).zip(of) {
        assert!((1.9..=11.0).contains(&(pixels / texels)), "{texels} texels for {pixels} pixels");
    }
    person.taps("PARTS");
    person.waits_for("● on");
    person.brings("●fast air ");
    person.taps("●fast air ");
    person.waits_for("○fast air ");
    assert_eq!(person.said("switched: "), Some("switched: fast air off".into()));
    person.taps("DO");
    // (That is the table of the air, and until 2026-12-25 there was no image of the lights without one. So this said that every pixel works them
    // out. Now they need none. The next test has them without an image.)
    let line = mark(&mut person, 3);
    assert!(line.contains(", northern lights out of an image of "), "{line}");
    person.ends();
}

/// Without that image every pixel works them out. A mark says so, and how to see them that way again.
#[test]
fn e2e_on_android_a_mark_says_that_every_pixel_works_the_lights_out() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, "--time 1.75e9 --tier 0 --no-dither --no-stars --no-aurora-image");
    let mut person = Person::new(&phone, display);
    person.opens();
    person.page("DO");
    person.taps("aurora");
    person.waits_for("There: aurora");
    person.waits("lights", |person| person.said("makes a program: the globe, air out of a table, aurora, ").is_some());
    person.taps("MARK THIS");
    person.waits("a mark", |person| person.said("mark 1 again: ").is_some());
    let line = person.said("mark 1: ").expect("a mark");
    assert!(line.contains(", northern lights that every pixel works out, "), "{line}");
    let again = person.said("mark 1 again: ").expect("how to see it again");
    assert!(again.contains(" --no-aurora-image"), "{again}");
    assert_eq!(person.said("makes a program: what fills the image of the aurora"), None);
    person.ends();
}

/// The image has a switch on the page about parts, "fast sky", so that somebody can see on a phone what comes out of it and what each pixel works out.
#[test]
fn e2e_on_android_the_image_of_the_lights_has_a_switch() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, "--time 1.75e9 --tier 0 --no-dither --no-stars");
    let mut person = Person::new(&phone, display);
    person.opens();
    person.page("DO");
    person.taps("aurora");
    person.waits_for("There: aurora");
    person.waits("lights", |person| person.said("makes a program: what fills the image of the aurora").is_some());
    // (Lights that are in the picture never let it rest.)
    for (nth, before, after, said, origin) in [
        (1, "●fast sky ", "○fast sky ", "switched: fast sky off", ", northern lights that every pixel works out, "),
        (2, "○fast sky ", "●fast sky ", "switched: fast sky on", ", northern lights out of an image of "),
    ] {
        person.taps("PARTS");
        person.waits_for("● on");
        person.brings(before);
        person.taps(before);
        person.waits_for(after);
        assert_eq!(person.said("switched: "), Some(said.into()));
        person.taps("DO");
        person.taps("MARK THIS");
        person.waits("a mark", |person| person.said(&format!("mark {nth} again: ")).is_some());
        let line = person.said(&format!("mark {nth}: ")).expect("a mark");
        assert!(line.contains(origin), "{line}");
        let again = person.said(&format!("mark {nth} again: ")).expect("how to see it again");
        assert_eq!(again.contains(" --no-aurora-image"), nth == 1, "{again}");
    }
    person.ends();
}

/// While something moves the program says where it is, and that was most of a log. Now the file has a line of that every two seconds,
/// and says where it has come to rest.
#[test]
fn e2e_on_android_the_log_is_not_full_of_where_it_was() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let folder = std::env::temp_dir().join(format!("atlas-panel-places-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let phone = Phone::new(&Model { options: PLAIN.into(), dots: 160, folder: Some(folder.clone()), ..Model::default() });
    let mut person = Person::new(&phone, display);
    person.waits_for("debug");
    let places = || -> Vec<String> {
        let log = std::fs::read_to_string(folder.join("log.0")).expect("a text");
        log.lines().filter(|line| line[13..].starts_with("Atlas  ")).map(String::from).collect()
    };
    let mut at = person.on_the_map();
    person.down(0, at);
    // (To and fro, with a rest after each of them: that is said as well.)
    for _ in 0..100 {
        if places().len() > 4 {
            break;
        }
        at.0 = person.drags(0, at, 1.0);
        std::thread::sleep(Duration::from_millis(400));
    }
    person.fingers.after(1.0);
    person.up(0);
    let rests = |line: &String| !line.contains(" fps");
    person.waits("where it has come to rest", |_| places().last().is_some_and(rests));
    let places = places();
    assert!(places.len() > 4 && !places.iter().all(rests), "{places:#?}");
    // How many pictures came late for no reason that the program knows is said where something moves, and nowhere else.
    assert!(places.iter().all(|line| line.contains(" late for no reason") != rests(line)), "{places:#?}");
    // In milliseconds of the day, which may be the next one by then.
    let time = |line: &String| {
        let numbers: Vec<i64> = line[..12].split([':', '.']).map(|number| number.parse().expect("a number")).collect();
        ((numbers[0] * 60 + numbers[1]) * 60 + numbers[2]) * 1000 + numbers[3]
    };
    for two in places.windows(2) {
        assert!((time(&two[1]) - time(&two[0])).rem_euclid(86_400_000) >= 1990, "{two:#?}");
    }
    person.ends();
    std::fs::remove_dir_all(&folder).expect("nothing is left");
}

/// The log, for others: with what the panel knows in it.
#[test]
fn e2e_on_android_the_log_is_saved_and_shared() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let folder = std::env::temp_dir().join(format!("atlas-panel-{}", std::process::id()));
    let [own, shared] = ["own", "shared"].map(|name| folder.join(name));
    [&own, &shared].into_iter().for_each(|folder| std::fs::create_dir_all(folder).expect("a folder"));
    let phone =
        Phone::new(&Model { options: PLAIN.into(), dots: 160, folder: Some(own), shared: Some(shared.clone()), ..Model::default() });
    let mut person = Person::new(&phone, display);
    person.opens();
    person.camera(1);
    for (button, files, handed_on) in [("save the log", 1, 0), ("share the log", 2, 1)] {
        person.taps(button);
        person.waits("a file", |_| phone.shared_files().len() == files);
        let name = phone.shared_files().pop().unwrap().name;
        person.waits_for(&format!("Saved: {name}"));
        // (As it is now: when it came it was still being written.)
        let file = phone.shared_files().pop().unwrap();
        let text = std::fs::read_to_string(&file.path).expect("a text");
        for what in ["\nnow: nothing has moved yet", "\nagain: --size 360x800", "\non: ", "sun, Moon, planets", "mark 1: "] {
            assert!(!file.pending && text.contains(what), "{what:?} is not in it: {text}");
        }
        // (It is told by its words there, and they are said here.)
        let (_, marked) = text.split_once("\n== What was marked\n-- this start: ").expect("the marks");
        let (marked, _) = marked.split_once("\n\n== ").expect("what comes after them");
        for line in ["mark 1", "mark 1 again"].map(|which| person.said(&format!("{which}: ")).expect("a mark")) {
            assert!(marked.contains(&line) && line.len() < 900, "{} bytes: {line} in {marked}", line.len());
        }
        assert_eq!(phone.started().len(), handed_on);
        person.taps("MARK THIS");
        person.waits_for("is in the log");
    }
    // Why not, if it cannot be, as far as there is room for that.
    std::fs::remove_dir_all(&shared).expect("it is gone");
    person.taps("save the log");
    // (While it is at it the panel says "Saving the log ...".)
    let is_over = |person: &Person<'_>| person.finds(" ...").filter(|_| person.finds("Saving").is_none());
    person.waits("why not", |person| is_over(person).is_some());
    let (column, row) = person.waits_for(" ...");
    assert_eq!((column, row), (40, 4), "{:#?}", person.reads());
    assert!(person.finds("Saved: ").is_none());
    person.ends();
    std::fs::remove_dir_all(&folder).expect("nothing is left");
}

/// A tap that is over before the program has looked, on a page that is moved so far that nobody sees what is said of it: nothing on the
/// panel looks different then. The log is saved all the same.
#[test]
fn e2e_on_android_a_quick_tap_is_enough() {
    let _gpu = on_android();
    let display = DISPLAYS[6];
    let folder = std::env::temp_dir().join(format!("atlas-panel-tap-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let phone = Phone::new(&Model {
        options: PLAIN.into(),
        dots: 160 * display.density,
        folder: Some(folder.clone()),
        shared: Some(folder.clone()),
        ..Model::default()
    });
    let mut person = Person::new(&phone, display);
    person.opens();
    person.page("DO");
    person.brings("measure it");
    person.rests();
    assert!(person.finds("Mark it at once").is_none(), "what is said is in sight: {:#?}", person.reads());
    person.is_quick = true;
    person.taps("save the log");
    person.waits("a file", |_| phone.shared_files().len() == 1);
    person.ends();
    std::fs::remove_dir_all(&folder).expect("nothing is left");
}

/// Android ends the program while it is at something that takes long. It ends, for nobody can do anything with the phone until it
/// has, and the next one goes on where people were.
#[test]
fn e2e_on_android_whatever_takes_long_ends_with_the_program() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let folder = std::env::temp_dir().join(format!("atlas-panel-ends-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    // (Whoever is started with other options begins anew.)
    let options = "--time 1.75e9 --exposure 1 --tier 0 --no-dither --no-atmosphere --frames 500";
    for (button, begun) in [("measure it", "with the display"), ("save the log", "mark 1 again: ")] {
        let model = Model {
            options: options.into(),
            dots: 160,
            folder: Some(folder.clone()),
            shared: Some(folder.clone()),
            // (The system's log is waited for as long as it can be.)
            reader: Reader::Hangs { lines: String::new() },
            ..Model::default()
        };
        let phone = Phone::new(&model);
        let mut person = Person::new(&phone, display);
        person.opens();
        let (x, y) = person.on_the_map();
        person.down(3, (x, y));
        person.moves(3, (x + 40.0, y + 30.0));
        person.fingers.after(1.0);
        person.up(3);
        person.rests();
        let there = person.camera(1);
        person.taps(button);
        person.waits("it has begun", |person| person.said(begun).is_some());
        std::thread::sleep(Duration::from_millis(300));
        // (The phone that is played waits for a program as long as it has to, but not for ever.)
        let left = person.activity.make_way();
        assert!(person.said("the program has ended").is_some() && person.said("measured everything").is_none(), "{button}");
        drop(person);
        drop(phone);

        let phone = self::phone(display, options);
        let mut person = Person::goes_on(&phone, display, &left);
        person.opens();
        assert_eq!(person.camera(1), there, "{button}");
        person.ends();
    }
    std::fs::remove_dir_all(&folder).expect("nothing is left");
}

/// People drag the map until it lags, and look at the panel. The finger lies there meanwhile, and rolls a little when it goes. What
/// lagged is still to be read, and in a mark.
#[test]
fn e2e_on_android_a_finger_that_rolls_off_takes_nothing_away() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, PLAIN);
    let mut person = Person::new(&phone, display);
    person.opens();
    let (x, y) = person.on_the_map();
    person.down(3, (x, y));
    let x = person.drags(3, (x, y), 2.0);
    person.waits_for("at rest");
    // (It is compared with what is there at rest.)
    person.rests();
    let says = |person: &Person<'_>| {
        person.reads()[2..].iter().filter(|row| !row.contains("height") && !row.contains("place")).cloned().collect::<Vec<_>>()
    };
    let before = says(&person);
    assert!(before.iter().any(|row| row.contains(" ms, at worst ")) && person.finds("Too short").is_none(), "{before:#?}");
    let input = person.fingers.after(0.4).moved(&[(3, x + 0.6, y + 0.4)]);
    person.activity.input(input);
    std::thread::sleep(Duration::from_millis(8));
    person.up(3);
    person.rests();
    assert_eq!(says(&person), before);
    person.camera(1);
    let line = person.said("mark 1: ").unwrap();
    assert!(line.contains(" pictures a second of 60, ") && !line.contains(": 0.0 pictures") && line.contains(", GPU "), "{line}");
    person.ends();
}

/// Many displays show more pictures in a second while somebody touches them than when nobody does. What is said of a movement stays as
/// it was then.
#[test]
fn e2e_on_android_a_display_that_slows_down_is_no_news() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    // (With all pixels: beside a smaller world the page has other words for how many the display shows.)
    let options = "--time 1.75e9 --exposure 1 --tier 0 --no-aurora --no-dither --no-atmosphere --scale 1".into();
    let phone = Phone::new(&Model { options, dots: 160, refresh_rate: 120.0, ..Model::default() });
    let mut person = Person::new(&phone, display);
    person.opens();
    let (x, y) = person.on_the_map();
    person.down(3, (x, y));
    person.drags(3, (x, y), 1.0);
    person.fingers.after(1.0);
    person.up(3);
    person.waits_for("at rest");
    person.waits_for("120 a second");
    person.rests();
    let says = |person: &Person<'_>| person.reads().into_iter().filter(|row| !row.contains(" a second")).collect::<Vec<_>>();
    let before = says(&person);
    person.waits_for("8.3 ms are in time");
    phone.set_refresh_rate(60.0);
    person.waits_for("60 a second");
    assert_eq!(says(&person), before);
    person.camera(1);
    let line = person.said("mark 1: ").unwrap();
    assert!(line.contains(" pictures a second of 120, "), "{line}");
    person.ends();
}

/// The page with the log has its last lines, and goes back to older ones with a finger. What comes meanwhile does not move them.
#[test]
fn e2e_on_android_the_log_can_be_read() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, PLAIN);
    let mut person = Person::new(&phone, display);
    person.opens();
    let last = person.camera(1);
    person.page("LOG");
    // As it goes over the end of a row: without the spaces at which it was cut.
    let whole = |person: &Person<'_>| person.reads()[3..].concat().replace(['\u{fffd}', ' '], "");
    assert!(whole(&person).contains(&last.replace(' ', "")), "{:#?}", person.reads());
    person.brings_back("Atlas on ");
    let there = person.reads();
    // A line that comes now is behind all that can be seen.
    person.key(Key::C);
    person.waits("a line", |person| person.said("the ground stays as it is").is_some());
    person.rests();
    assert_eq!(person.reads(), there);
    person.page("LOG");
    person.waits_for("the ground stays as it is");
    person.ends();
}

/// What can be done: a mark, another place and back, and a crash, which takes two taps in a row.
#[test]
fn e2e_on_android_what_can_be_done_is_done() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, PLAIN);
    let mut person = Person::new(&phone, display);
    person.opens();
    let begins = person.camera(1);
    let again = person.said("mark 1 again: ").expect("options");
    for option in [
        "--size 360x800",
        "--density 1 ",
        "--lat 20",
        "--lon 10",
        "--alt 17000000",
        "--time 1750000000",
        "--exposure 1 ",
        "--tier 0",
        "--no-stars",
    ] {
        assert!(again.contains(option), "{option} is not in {again}");
    }
    person.taps("Everest");
    person.waits_for("There: Everest");
    let everest = person.camera(2);
    assert_ne!(everest, begins);
    let again = person.said("mark 2 again: ").expect("options");
    let number = |option: &str| -> f64 { again.split_once(option).unwrap().1.split_whitespace().next().unwrap().parse().unwrap() };
    let there = ["--lat ", "--lon ", "--alt ", "--heading ", "--pitch ", "--time "].map(number);
    // (The panel covers the lower 416 rows, and so what is 2 degrees above the horizon is in the middle of the others: 208 rows higher than
    // the middle of the picture. From there to the side it is 180 pixels, and 17.5 degrees.)
    let down = (17.5f64.to_radians().tan() * 208.0 / 180.0).atan().to_degrees();
    for (found, right) in there.into_iter().zip([27.85, 86.8, 6500.0, 34.0, 2.0 - down, 1.792_809_3e9]) {
        assert!((found - right).abs() < 1.0e-5, "{again}");
    }
    // A key moves the time as well, while it is down. Home is the present, whatever has moved it.
    person.press(Key::Period, ndk::AKEY_EVENT_ACTION_DOWN);
    person.taps("MARK THIS");
    person.waits("a mark", |person| person.said("mark 3 again: ").is_some());
    person.press(Key::Period, ndk::AKEY_EVENT_ACTION_UP);
    let later = person.said("mark 3 again: ").expect("options");
    assert!(!later.contains(&format!("--time {} ", number("--time "))), "the time stands still: {later}");
    person.taps("home");
    person.waits_for("Back at the start");
    assert_eq!(person.camera(4), begins);
    assert!(person.said("mark 4 again: ").expect("options").contains("--time 1750000000 "));
    // One tap is not enough, nor are two with another one between them.
    for _ in 0..2 {
        person.taps("crash on purpose");
        person.waits_for("Tap it again");
        person.taps("MARK THIS");
        person.waits_for("is in the log");
    }
    assert_eq!(phone.crashes(), 0);
    person.taps("crash on purpose");
    person.taps("CRASH NOW");
    person.waits("a crash", |_| phone.crashes() == 1);
    person.ends();
}

/// One tap leads to the mountains: the surface of the ground comes along, and the time of day at which they were chosen. Whoever goes
/// home finds the land again, and the present. And a program that is started again there has neither: they were lent.
#[test]
fn e2e_on_android_a_tap_shows_the_mountains() {
    const MORNING: f64 = 1.792_809_3e9;
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let options = "--exposure 1 --tier 0 --no-dither --no-names --no-relief --no-stars --no-planets";
    let phone = || Phone::new(&Model { options: options.into(), dots: 160, files: shipped(), ..Model::default() });
    // What a mark says: the camera, how far the time is from this one, and whether there are a surface and a land.
    let marked = |person: &mut Person<'_>, nth: usize, from: Option<f64>| {
        let camera = person.camera(nth);
        let again = person.said(&format!("mark {nth} again: ")).expect("options");
        let time: f64 = again.split_once("--time ").unwrap().1.split_whitespace().next().unwrap().parse().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
        assert!((time - from.unwrap_or(now)).abs() < 300.0, "{again}");
        (camera, again.contains(" --ground"), !again.contains(" --no-land"))
    };
    let first = phone();
    let mut person = Person::new(&first, display);
    person.opens();
    let (begins, has_surface, has_land) = marked(&mut person, 1, None);
    assert_eq!((has_surface, has_land), (false, true));
    person.taps("Everest");
    person.waits_for("surface is on for it");
    assert!(person.finds("too coarse for a peak").is_some(), "{:#?}", person.reads());
    let (everest, has_surface, has_land) = marked(&mut person, 2, Some(MORNING));
    assert_eq!((has_surface, has_land), (true, false));
    // Another place, which has a land and its own time.
    person.taps("Europe");
    person.waits_for("There: Europe");
    let (europe, has_surface, has_land) = marked(&mut person, 3, Some(1.75e9));
    assert_eq!((has_surface, has_land), (false, true));
    assert!(begins != everest && everest != europe);
    person.taps("Everest");
    person.waits_for("surface is on for it");
    let left = person.activity.make_way();
    drop(person);
    drop(first);

    let second = phone();
    let mut person = Person::goes_on(&second, display, &left);
    person.opens();
    assert!(person.said("goes on where it was").is_some());
    assert_eq!(marked(&mut person, 1, None), (everest.clone(), false, true), "another start with what was lent");
    person.taps("Everest");
    person.waits_for("surface is on for it");
    assert_eq!(marked(&mut person, 2, Some(MORNING)), (everest, true, false));
    person.taps("home");
    person.waits_for("Back at the start");
    assert_eq!(marked(&mut person, 3, None), (begins, false, true));
    // What a finger has switched on is no loan, and stays.
    person.page("PARTS");
    person.taps("surface ");
    person.waits_for("Nothing lies on it");
    person.page("DO");
    person.taps("Everest");
    person.waits_for("There: Everest");
    person.taps("home");
    person.waits_for("Back at the start");
    let (_, has_surface, has_land) = marked(&mut person, 4, None);
    assert_eq!((has_surface, has_land), (true, false));
    person.ends();
}

/// Names stand on the surface when a finger has switched it on, as after a start with `--ground`, and are down on the smooth globe when it is
/// off again, whichever of both the program has begun with. A plain that is 4 km high, seen along it: there a name is somewhere else then.
#[test]
fn e2e_on_android_names_go_up_and_down_with_the_surface() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let options = "--time 1.75e9 --exposure 1 --tier 0 --lat -17 --lon -68.15 --alt 9000 --pitch -20";
    // The map above the panel, as it is after a start and after so many taps on the switch.
    let maps = |more: &str, first: char, taps: usize| {
        let phone = Phone::new(&Model { options: format!("{options}{more}"), dots: 160, files: shipped(), ..Model::default() });
        let mut person = Person::new(&phone, display);
        person.opens();
        // (Light and shadow would come little by little.)
        person.key(Key::J);
        person.page("PARTS");
        let map = |person: &Person<'_>| person.picture().expect("a picture").1[..360 * 384].to_vec();
        let sign = |person: &Person<'_>| ['●', '○'].into_iter().find(|sign| person.finds(&format!("{sign}surface ")).is_some());
        let (mut now, mut maps) = (first, vec![]);
        for nth in 0..=taps {
            person.waits("the surface, or none", |person| sign(person) == Some(now) && person.finds("○relief ").is_some());
            person.rests();
            maps.push(map(&person));
            if nth < taps {
                person.taps(&format!("{now}surface "));
                now = if now == '●' { '○' } else { '●' };
            }
        }
        // (There is a name in it, or all of this would say nothing.)
        person.taps("●names ");
        person.waits("a map without names", |person| person.finds("○names ").is_some() && map(person) != maps[taps]);
        person.ends();
        maps
    };
    // (Whoever has stood on high ground comes down some metres beside where it was: `Names::stand_on` does not know its first place any more.)
    let is_like = |a: &[[u8; 3]], b: &[[u8; 3]]| a.iter().zip(b).all(|(a, b)| (0..3).all(|c| a[c].abs_diff(b[c]) <= 8));
    let [high, low] = maps(" --ground", '●', 1).try_into().expect("two maps");
    let others = maps("", '○', 2);
    assert!(!is_like(&high, &low), "one looks like the other");
    assert!(is_like(&others[0], &low), "names hang in the air where the surface was there from the start");
    assert!(is_like(&others[1], &high), "names stay down under a surface that a finger has switched on");
    assert!(is_like(&others[2], &low), "names hang in the air once a finger has switched it off");
}

/// Whoever is low over the smooth globe where a mountain is would be inside of it once the surface is there. They are above it.
#[test]
fn e2e_on_android_nobody_is_inside_of_a_mountain() {
    let _gpu = on_android();
    let options = "--time 1.75e9 --exposure 1 --tier 0 --lat 27.99 --lon 86.93 --alt 2000 --no-relief".into();
    let phone = Phone::new(&Model { options, dots: 160, files: shipped(), ..Model::default() });
    let mut person = Person::new(&phone, DISPLAYS[0]);
    person.opens();
    let height = |person: &mut Person<'_>, nth: usize| {
        person.camera(nth);
        let again = person.said(&format!("mark {nth} again:")).expect("a mark");
        again.split_once("--alt ").expect("a height").1.split(' ').next().unwrap().parse::<f64>().expect("a number")
    };
    assert!((height(&mut person, 1) - 2000.0).abs() < 1.0);
    person.page("PARTS");
    person.taps("○surface ");
    person.waits_for("●surface ");
    person.rests();
    let above = height(&mut person, 2);
    assert!(above > 5000.0, "{above} m");
    person.ends();
}

/// The folders of a phone, with what a start has left there that was cut off before there was anything to see: an empty file that says so,
/// and the last lines of its log.
fn after_a_failed_start(name: &str, log: &str) -> (std::path::PathBuf, [std::path::PathBuf; 2]) {
    let folder = std::env::temp_dir().join(format!("atlas-panel-{name}-{}", std::process::id()));
    let folders = ["own", "shared"].map(|name| folder.join(name));
    folders.iter().for_each(|folder| std::fs::create_dir_all(folder).expect("a folder"));
    std::fs::write(folders[0].join("starting"), "").expect("a file");
    std::fs::write(folders[0].join("log.0"), log).expect("a file");
    (folder, folders)
}

/// How many seconds the processors have worked for this process.
fn worked() -> f64 {
    if let Ok(stat) = std::fs::read_to_string("/proc/self/stat") {
        // (Behind the name, which may have anything in it: the 14th and the 15th, a hundred to a second.)
        let numbers = stat.rsplit_once(") ").expect("a name").1.split(' ');
        return numbers.skip(11).take(2).map(|ticks| ticks.parse::<f64>().expect("a number")).sum::<f64>() / 100.0;
    }
    let ps = std::process::Command::new("ps").args(["-o", "time=", "-p", &std::process::id().to_string()]).output().expect("ps");
    let time = String::from_utf8(ps.stdout).expect("a time");
    time.trim().split(':').fold(0.0, |sum, part| 60.0 * sum + part.parse::<f64>().expect("a number"))
}

/// Whatever has ended a start before there was anything to see may do so again. So the next one asks nothing of the GPU: a page that is
/// painted by hand says how the last one has ended, and saves the log if somebody wants that. Then it ends, and the one after it is
/// like any other.
#[test]
fn e2e_on_android_after_a_failed_start_there_is_a_page() {
    let _gpu = on_android();
    // Where it is, worked out by hand.
    let displays = [(DISPLAYS[0], ([24, 144], 39, 32, 1)), (DISPLAYS[1], ([144, 28], 64, 19, 1))];
    for (nth, saves) in [true, false].into_iter().enumerate() {
        let (folder, [own, shared]) = after_a_failed_start(&format!("page-{nth}"), "14:05:59.071 makes a program: land\n");
        let (display, place) = displays[nth];
        let phone = Phone::new(&Model { options: PLAIN.into(), dots: 160, folder: Some(own), shared: Some(shared), ..Model::default() });
        let before = counts();
        let mut person = Person::new(&phone, display);
        person.by_hand = Some(place);
        person.waits_for("NOT NOW");
        // (It takes more than one row upright.)
        person.waits("how the last one ended", |person| {
            let words = person.reads().join(" ");
            words.split_whitespace().collect::<Vec<_>>().join(" ").contains("The last that it has said: makes a program: land")
        });
        // Nobody works for it while nothing happens.
        let before_that = worked();
        std::thread::sleep(Duration::from_secs(2));
        let took = worked() - before_that;
        assert!(took < 0.1, "a page at rest takes {took} s of 2");
        // When the phone is turned it is painted for the new window.
        let (display, place) = displays[1 - nth];
        person.activity.reshape(display.shape);
        (person.display, person.by_hand) = (display, Some(place));
        let button = if saves { "SAVE AND SHARE THE LOG" } else { "NOT NOW" };
        let at = person.waits_for(button);
        let at = person.middle(at, button);
        person.down(0, at);
        person.waits("it looks pressed", |person| person.is_pressed(at));
        person.up(0);
        if saves {
            person.waits_for("Saved: ");
            let file = phone.shared_files().pop().expect("a file");
            let text = std::fs::read_to_string(&file.path).expect("a text");
            assert!(
                !file.pending && text.contains("This start has drawn nothing. The last that it has said: makes a program: land"),
                "{text}"
            );
            assert_eq!(phone.started().len(), 1, "nobody was asked whom to give it to");
            person.waits_for("The next start will be an");
            person.taps("CLOSE");
        }
        person.waits("it ends", |person| person.activity.life().finishing);
        assert_eq!(phone.shared_files().len(), usize::from(saves));
        assert!(since(&before).is_empty(), "the driver was asked for something");
        person.ends();
        // And now as ever.
        let mut person = Person::new(&phone, display);
        person.opens();
        person.ends();
        drop(phone);
        std::fs::remove_dir_all(&folder).expect("nothing is left");
    }
}

/// The page says why the log cannot be saved, and ends all the same. And where a phone has no memory for a picture that is painted by
/// hand, the program comes as ever.
#[test]
fn e2e_on_android_a_page_that_can_do_nothing_is_in_nobodys_way() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    for has_a_page in [true, false] {
        let (folder, [own, shared]) = after_a_failed_start("nothing", "14:05:59.071 has a window of 360 x 800\n");
        std::fs::remove_dir_all(&shared).expect("it is gone");
        let phone = Phone::new(&Model { options: PLAIN.into(), dots: 160, folder: Some(own), shared: Some(shared), ..Model::default() });
        phone.has_no_canvas(usize::from(!has_a_page));
        let mut person = Person::new(&phone, display);
        if has_a_page {
            person.by_hand = Some(([24, 144], 39, 32, 1));
            person.taps("SAVE AND SHARE THE LOG");
            person.waits_for("CLOSE");
            assert!(person.finds("Saved").is_none() && phone.started().is_empty(), "{:#?}", person.reads());
            // (And nobody has to tap on that: Android may end it at any time.)
        } else {
            person.opens();
        }
        person.ends();
        drop(phone);
        std::fs::remove_dir_all(&folder).expect("nothing is left");
    }
}

/// Getting the log ready takes seconds if the system does not hand over its own. Whoever taps once more meanwhile does not press the
/// button that is in this place afterwards: what has become of the log is to be read first. And whoever goes away meanwhile has left.
#[test]
fn e2e_on_android_a_second_tap_does_not_close_the_page() {
    let _gpu = on_android();
    // Its buttons are side by side, and then one takes all of the row.
    let (display, place) = (DISPLAYS[1], ([144, 28], 64, 19, 1));
    for goes_away in [false, true] {
        let (folder, [own, shared]) = after_a_failed_start("twice", "14:05:59.071 makes a program: land\n");
        let reader = Reader::Hangs { lines: String::new() };
        let model = Model { options: PLAIN.into(), dots: 160, folder: Some(own), shared: Some(shared), reader, ..Model::default() };
        let phone = Phone::new(&model);
        let mut person = Person::new(&phone, display);
        person.by_hand = Some(place);
        let at = person.waits_for("SAVE AND SHARE");
        let at = person.middle(at, "SAVE AND SHARE");
        // Somebody goes to another program with a finger on it, and comes back: that finger has pressed nothing, and it looks so.
        person.down(0, at);
        person.waits("it looks pressed", |person| person.is_pressed(at));
        person.activity.does(Do::Focus(false));
        person.waits("it does not look pressed any more", |person| !person.is_pressed(at));
        person.up(0);
        person.activity.does(Do::Focus(true));
        person.down(0, at);
        person.up(0);
        person.waits_for("Getting the log ready");
        if goes_away {
            person.activity.make_way();
            assert!(person.said("the program has ended").is_some());
            drop(person);
        } else {
            person.down(0, at);
            person.up(0);
            person.waits_for("Saved: ");
            std::thread::sleep(Duration::from_millis(500));
            assert!(person.finds("Saved: ").is_some() && !person.activity.life().finishing, "nobody can have read it");
            person.taps("CLOSE");
            person.waits("it ends", |person| person.activity.life().finishing);
            person.ends();
        }
        drop(phone);
        std::fs::remove_dir_all(&folder).expect("nothing is left");
    }
}

/// A display with many pixels has all of them drawn. The page is as large as anywhere, and a finger finds its buttons: also once the
/// window has become smaller. (Until 2026-12-25 a picture had no more than 1080 pixels across, and the display enlarged it.)
#[test]
fn e2e_on_android_a_page_is_as_large_on_a_display_with_more_pixels() {
    let _gpu = on_android();
    for becomes_smaller in [false, true] {
        let (folder, [own, shared]) = after_a_failed_start("large", "14:05:59.071 has a window of 1440 x 3120\n");
        // (Such a display has 3.5 pixels to a point.)
        let phone = Phone::new(&Model { options: PLAIN.into(), dots: 560, folder: Some(own), shared: Some(shared), ..Model::default() });
        let mut person = Person::new(&phone, on((1440, 3120, 0), 1, DISPLAYS[0].closed, DISPLAYS[0].open));
        // Where "NOT NOW" is, once it can be read in a picture of this size, with the page at this place in it: worked out by hand.
        let finds = |person: &Person<'_>, size: (usize, usize), place: Where| {
            let color = |p: &u32| [*p as u8, (*p >> 8) as u8, (*p >> 16) as u8];
            let page = || phone.painted().filter(|page| page.size == size);
            let reads =
                || page().map_or(vec![], |page| read(&page.pixels.iter().map(color).collect::<Vec<_>>(), size.0 as u32, &grid(place)));
            let row = || reads().iter().position(|row| row.contains("NOT NOW"));
            person.waits(&format!("a picture of {size:?}"), |_| page().is_some());
            // (One that is painted once more is there at once.)
            for _ in 0..1000 {
                if row().is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(row().is_some(), "the page is somewhere else in a picture of {size:?}: {:#?}", reads());
            let (at, columns, _, scale) = place;
            let along = |at: u32, dots: f32| at as f32 + dots * scale as f32;
            (along(at[0], 4.0 * columns as f32), along(at[1], 16.0 * (row().unwrap() as f32 + 0.5)))
        };
        // A picture of 1440 x 3120 with 3.5 pixels to a point.
        let mut at = finds(&person, (1440, 3120), ([96, 536], 39, 32, 4));
        if becomes_smaller {
            // (The system asks for a picture then, too. It may have done so before the program has looked, and then this is all.)
            let smaller = Shape::new(900, 2000, 0);
            person.activity.does_all(&[Do::Configure, Do::Shape(smaller), Do::Changed, Do::Layout]);
            at = finds(&person, (900, 2000), ([90, 488], 45, 32, 2));
        }
        person.down(0, at);
        person.up(0);
        person.waits("it ends", |person| person.activity.life().finishing);
        person.ends();
        drop(phone);
        std::fs::remove_dir_all(&folder).expect("nothing is left");
    }
}

/// A crash is told by the page of the next start only if there was nothing to see for long enough before it.
#[test]
fn e2e_on_android_a_crash_later_on_brings_no_page() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    for (long_enough, has_a_page) in [(Duration::MAX, true), (Duration::ZERO, false)] {
        let (folder, [own, shared]) = after_a_failed_start("later", "");
        std::fs::remove_file(own.join("starting")).expect("it was there");
        let model = |own: &std::path::Path, long_enough| {
            let (folder, shared) = (Some(own.to_path_buf()), Some(shared.clone()));
            Model { options: PLAIN.into(), dots: 160, folder, shared, long_enough: Some(long_enough), ..Model::default() }
        };
        let phone = Phone::new(&model(&own, long_enough));
        let mut person = Person::new(&phone, display);
        person.opens();
        person.page("DO");
        person.brings("crash on purpose");
        person.taps("crash on purpose");
        person.taps("CRASH NOW");
        person.waits("it crashes", |_| phone.crashes() == 1);
        // What is there if all of it is gone at this moment.
        let left = folder.join("left");
        std::fs::create_dir_all(&left).expect("a folder");
        for file in std::fs::read_dir(&own).expect("a folder").map(|file| file.expect("a file")).filter(|file| file.path().is_file()) {
            std::fs::copy(file.path(), left.join(file.file_name())).expect("a file");
        }
        person.ends();
        drop(phone);
        let phone = Phone::new(&model(&left, Duration::ZERO));
        let mut person = Person::new(&phone, display);
        if has_a_page {
            person.by_hand = Some(([24, 144], 39, 32, 1));
            person.waits_for("It has crashed: signal ");
            person.taps("NOT NOW");
            person.waits("it ends", |person| person.activity.life().finishing);
        } else {
            person.opens();
        }
        person.ends();
        drop(phone);
        std::fs::remove_dir_all(&folder).expect("nothing is left");
    }
}

/// While the program measures itself nothing of the panel is there, neither with `--measure` nor when somebody has tapped on it. Then
/// it goes back to where it was.
#[test]
fn e2e_on_android_the_panel_is_not_measured() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    const DRAWS_IT: &str = "what draws the panel";
    let options = "--time 1.75e9 --exposure 1 --tier 0 --no-dither --no-atmosphere --frames 2";
    {
        let phone = phone(display, &format!("{options} --measure"));
        let person = Person::new(&phone, display);
        person.waits("it has measured", |person| person.said("measured everything").is_some());
        assert_eq!(person.said(DRAWS_IT), None, "it was drawn");
        person.ends();
    }
    let phone = phone(display, options);
    let mut person = Person::new(&phone, display);
    person.opens();
    assert!(person.said(DRAWS_IT).is_some(), "the log says something else of it, and nobody would notice above");
    let begins = person.camera(1);
    person.taps("measure it");
    person.waits("it is gone", |person| person.said("with the display").is_some() && person.finds("PARTS").is_none());
    assert_ne!(person.activity.life().flags, 0, "the screen may go dark before it has measured");
    person.waits("it has measured", |person| person.said("measured everything").is_some());
    person.waits_for("Measured, in ");
    assert_eq!(person.activity.life().flags, 0, "the screen stays on for ever");
    assert_eq!(person.camera(2), begins);
    person.ends();
}

/// What somebody has switched and fixed is as it was once the program has measured itself, and so are the camera and all switches. And pictures wait for the display
/// again: while it measures they do not, for they could not be quicker than the display then.
#[test]
fn e2e_on_android_measuring_leaves_all_as_it_was() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let told = journal::record();
    // How pictures are handed over, and what their images can be used for, each time that this was said to the driver. (It hears much in some
    // minutes, so this looks again and again.)
    let modes = std::cell::RefCell::new(Vec::<String>::new());
    let hears = || {
        let lines = told.take();
        let new = lines.iter().filter(|line| line.starts_with("vkCreateSwapchainKHR("));
        let word = |line: &String, name: &str| line.split_once(name).expect("a word").1.split([',', ' ']).next().unwrap().to_string();
        let mode = |line: &String| ["presentMode: ", "imageUsage: "].map(|name| word(line, name)).join(" for ");
        modes.borrow_mut().extend(new.map(mode));
    };
    let phone = phone(display, "--time 1.75e9 --no-dither --no-atmosphere --frames 2 --tier 1 --lat 45 --lon 9 --no-relief");
    let mut person = Person::new(&phone, display);
    person.opens();
    person.page("PARTS");
    for (page, switch, after) in [("PARTS", "●sun ", "○sun "), ("DO", "●exposure auto ", "○exposure auto "), ("PARTS", "●grid ", "○grid ")]
    {
        person.page(page);
        person.taps(switch);
        person.waits_for(after);
    }
    person.taps(" 3 ");
    let map = person.on_the_map();
    person.strokes(0, &[map, (map.0 + 31.0, map.1 - 17.0)]);
    let is = |person: &mut Person<'_>, nth: usize| {
        let camera = person.camera(nth);
        let again = person.said(&format!("mark {nth} again: ")).expect("options");
        // (The switch for the light is on the other page. No option says whether it goes by itself.)
        person.page("DO");
        let (_, row) = person.waits_for("exposure auto ");
        let light = person.reads()[row as usize].clone();
        person.page("PARTS");
        person.rests();
        let map = person.picture().expect("a picture").1[..360 * 384].to_vec();
        ((camera, again.split_once("again: ").unwrap().1.to_string(), person.reads()[5..].to_vec(), light), map)
    };
    let (before, map) = is(&mut person, 1);
    assert!([" --no-sun", " --no-graticule", " --tier 2"].iter().all(|option| before.1.contains(option)), "{}", before.1);
    assert!(before.3.contains("○exposure auto "), "{}", before.3);
    hears();
    let begins = modes.borrow().last().expect("a swapchain").clone();
    person.page("DO");
    person.taps("measure it");
    person.waits("it has measured", |person| {
        hears();
        person.said("measured everything").is_some()
    });
    person.waits_for("Measured, in ");
    person.rests();
    hears();
    let is_other = |nth: usize| modes.borrow().iter().any(|mode| mode.split(" for ").nth(nth) != begins.split(" for ").nth(nth));
    assert!(is_other(0), "it waits for the display while it measures: {modes:?}");
    assert!(is_other(1), "it has read no picture: {modes:?}");
    assert_eq!(modes.borrow().last(), Some(&begins), "it goes on without the display, or with images to be copied: {modes:?}");
    drop(told);
    let after = is(&mut person, 2);
    assert_eq!(after.0, before);
    // (With as many pixels, too: the last picture of a measurement is of a smaller world.)
    assert!(after.1 == map, "the map is another one");
    person.ends();
}

/// What measuring draws twice, in its order, with all files that ship and without the ground's surface. The last one is Europe in a smaller world.
fn drawn_twice() -> Vec<String> {
    const WITHOUT: [(&str, &[&str]); 5] = [
        ("globe", &[]),
        ("Europe", &["no names", "no lines", "no land", "no relief"]),
        ("Finland", &[]),
        ("aurora", &["no aurora", "no lights image", "no stars"]),
        ("northern lights from afar", &[]),
    ];
    WITHOUT
        .iter()
        .flat_map(|(place, parts)| {
            ["", " no air table", " no air"]
                .iter()
                .map(move |what| format!("{place}{what}"))
                .chain(parts.iter().map(move |what| format!("{place} {what}")))
        })
        .chain(["Europe world at 0.7".into()])
        .collect()
}

/// Whether a smaller world was drawn in each of the pictures that were copied out of the window, in their order: at 0.7 of what an upright
/// display has. `told` is what the driver heard, and `all` every size of a viewport in the picture that it is at.
fn are_smaller(told: Vec<String>, all: &mut Vec<[u32; 2]>) -> Vec<bool> {
    let small = atlas_frame::scale::world([360, 800], 0.7).expect("it is smaller");
    let side = |line: &str, name: &str| {
        let number = line.split_once(name).expect("a viewport").1.split([',', ' ', '}']).next().expect("a number");
        number.parse::<f32>().expect("a number") as u32
    };
    let mut found = vec![];
    for line in told {
        if line.starts_with("vkBeginCommandBuffer(") {
            all.clear();
        } else if line.starts_with("vkCmdSetViewport(") {
            all.push(["width: ", "height: "].map(|name| side(&line, name)));
        } else if line.starts_with("vkCmdCopyImageToBuffer(") {
            assert!(all.contains(&[360, 800]), "{all:?}");
            found.push(all.contains(&small));
        }
    }
    found
}

/// The last thing that measuring does is to draw pictures twice and to compare them, all places with everything and without this and that. A GPU
/// that does as it is told draws the same. For another one the log says which pictures and where in them, also on a display that is
/// turned, and the panel says it as well. And if no picture can be read back that is all that is said.
#[test]
fn e2e_on_android_the_same_picture_is_the_same_twice() {
    let _gpu = on_android();
    let all = drawn_twice();
    let options = "--measure --frames 2 --tier 2";
    let measured = |display: Display, last: &str| {
        let phone = Phone::new(&Model { options: options.into(), dots: 160, files: shipped(), ..Model::default() });
        let person = Person::new(&phone, display);
        person.waits("the last line", |person| person.said(last).is_some());
        let log = phone.log();
        person.ends();
        let begins = log.iter().position(|line| line.contains("draws each of 23 pictures twice")).expect("a first line");
        let tells = [" in tier ", "without their image", last];
        log[begins + 1..].iter().filter(|line| tells.iter().any(|part| line.contains(part))).cloned().collect::<Vec<_>>()
    };

    let lines = measured(DISPLAYS[0], "every picture came out the same twice");
    assert_eq!(lines.len(), all.len() + 1, "{lines:#?}");
    for (line, name) in lines.iter().zip(&all) {
        assert!(line.ends_with(&format!("{name} in tier 3: the same twice")), "{line}, not {name}");
    }

    // Each sixth picture has a pixel in its middle that is not what was drawn, the second time. (Of the last three nobody would see
    // it: the middle of a dark Earth looks like the corner of the picture.)
    let wrong = misread(12);
    let lines = measured(DISPLAYS[1], "did not come out the same twice");
    drop(wrong);
    let [lines @ .., lights, last] = &lines[..] else { panic!("{lines:#?}") };
    assert_eq!(lines.len(), all.len(), "{lines:#?}");
    for (nth, (line, name)) in (1..).zip(lines.iter().zip(&all)) {
        // (The image is as the display has it, which is on its side: 360 across and 800 down.)
        let right = if nth % 6 == 0 { "1 of 288000 pixels differ, first at 180, 400" } else { "the same twice" };
        assert!(line.ends_with(&format!("{name} in tier 3: {right}")), "{line}, not {name}: {right}");
    }
    // (The last of the three was "aurora no lights image". Nobody sees that, so it is no picture of the others and has a line of its own.)
    let right = "without their image the lights come out wrong on this GPU: from far away Atlas draws them like that";
    assert_eq!(lights, right);
    let right =
        "2 of 22 pictures did not come out the same twice, first Europe no air in tier 3: this GPU or its driver draws them wrongly";
    assert!(last.ends_with(right), "{last}");

    // Who measures from the panel sees it there, and has not to look for it in the log. (On its side a phone has one row for that.) If
    // nobody has fixed the quality it is the least and the best.
    let options = "--time 1.75e9 --exposure 1 --no-dither --no-atmosphere --frames 2";
    for (is_readable, tier) in [(true, ""), (false, " --tier 0")] {
        let _none =
            (!is_readable).then(|| change_surface_capabilities(|caps| caps.supportedUsageFlags &= !VK_IMAGE_USAGE_TRANSFER_SRC_BIT));
        let _wrong = misread(6);
        let phone = self::phone(DISPLAYS[3], &format!("{options}{tier}"));
        let mut person = Person::new(&phone, DISPLAYS[3]);
        person.opens();
        person.page("DO");
        person.taps("measure it");
        let (_, row) = person.waits_for(if is_readable { "Wrong on this GPU: " } else { "Measured, in " });
        assert!(!is_readable || person.reads()[row as usize].contains(" pictures."), "{:#?}", person.reads());
        assert_eq!(person.said("no picture can be read back from this window").is_some(), !is_readable);
        let compared = [1, 2, 3, 4].map(|tier| person.said(&format!(" in tier {tier}: ")).is_some());
        assert_eq!(compared, [is_readable, false, false, is_readable]);
        person.ends();
    }
}

/// One of the pictures has a smaller world that is enlarged, the last one. All others have as many pixels as the display, whatever `--scale` says.
/// A GPU that cannot enlarge it draws one as large as the picture instead: then the log does not say that a smaller one came out right.
#[test]
fn e2e_on_android_one_of_them_has_a_smaller_world() {
    let _gpu = on_android();
    for is_possible in [true, false] {
        let _reads = change_reports(move |report| {
            // (What a window has, in either order.)
            if let Report::Format(VK_FORMAT_R8G8B8A8_UNORM | VK_FORMAT_B8G8R8A8_UNORM, can) = report {
                can.optimalTilingFeatures &= if is_possible { !0 } else { !VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT };
            }
        });
        let told = journal::record();
        let (viewports, smaller) = (std::cell::RefCell::new(vec![]), std::cell::RefCell::new(vec![]));
        let phone = phone(DISPLAYS[0], "--measure --frames 2 --tier 0 --scale 0.7");
        let person = Person::new(&phone, DISPLAYS[0]);
        person.waits("the last line", |person| {
            // (It hears much in this time, so this looks again and again.)
            smaller.borrow_mut().extend(are_smaller(told.take(), &mut viewports.borrow_mut()));
            person.said("every picture came out the same twice").is_some()
        });
        drop(told);
        let log = phone.log();
        person.ends();
        assert_eq!(log.iter().any(|line| line.contains("the world is not enlarged: ")), !is_possible, "{log:#?}");
        let (begins, count) = (0..)
            .zip(&log)
            .find_map(|(nth, line)| {
                Some((nth, line.split_once("draws each of ")?.1.split_once(" pictures twice")?.0.parse::<usize>().ok()?))
            })
            .expect("a first line");
        let lines: Vec<_> = log[begins + 1..].iter().filter(|line| line.contains(" in tier 1: the same twice")).collect();
        let is_last = lines.last().is_some_and(|line| line.contains("Europe world at 0.7 in"));
        assert_eq!((lines.len(), is_last), (count - usize::from(!is_possible), is_possible), "{lines:#?}");
        // (Of the one that cannot be the first picture shows it, and there is no second one.)
        let right = |nth: usize| is_possible && nth / 2 + 1 == count;
        let all = 2 * count - usize::from(!is_possible);
        assert_eq!(smaller.take(), (0..all).map(right).collect::<Vec<_>>(), "which have a smaller world");
    }
}

/// A PowerVR draws noise where each pixel works out northern lights, and nobody sees that there: they always come out of their image. If
/// that is all that differs the log says so in one line, and neither the log nor the panel calls the GPU wrong.
#[test]
fn e2e_on_android_lights_without_their_image_are_told_apart() {
    let _gpu = on_android();
    let _maker = change_reports(|report| {
        if let Report::Device(device) = report {
            // (Its driver is not one of the old ones, which get narrower pictures.)
            (device.vendorID, device.driverVersion) = (0x1010, 23 << 22);
        }
    });
    let all = drawn_twice();
    let nth = 1 + all.iter().position(|name| name == "aurora no lights image").expect("it is drawn");
    // The second time that this one is drawn, and there are not as many pictures again.
    assert!(4 * nth > 2 * all.len());
    let _wrong = misread(2 * nth as u64);
    let options = "--time 1.75e9 --no-dither --frames 2 --tier 2";
    let phone = Phone::new(&Model { options: options.into(), dots: 160, files: shipped(), ..Model::default() });
    let mut person = Person::new(&phone, DISPLAYS[3]);
    person.opens();
    person.page("DO");
    person.taps("measure it");
    person.waits_for("Measured, in ");
    let log = phone.log();
    let begins = log.iter().position(|line| line.contains("draws each of 23 pictures twice")).expect("a first line");
    let tells = [" differ, ", "without their image", "the same twice"];
    let told = log[begins + 1..].iter().filter(|line| tells.iter().any(|part| line.contains(part)) && !line.ends_with(": the same twice"));
    let lines: Vec<&str> = told.map(String::as_str).collect();
    let [differs, lights, last] = lines[..] else { panic!("{lines:#?}") };
    assert!(differs.contains("aurora no lights image in tier 3: 1 of 288000 pixels differ"), "{lines:#?}");
    assert_eq!(lights, "without their image the lights come out wrong on this GPU: Atlas always takes them out of it");
    // (What goes to the system's log as an error stands at the beginning of one that is handed on.)
    assert!(phone.errors().iter().any(|line| line == lights), "{:#?}", phone.errors());
    assert_eq!(last, "every other picture came out the same twice");
    person.ends();
}

/// The phone is turned while it is open, and a finger on it: it is on the other side then, and that finger presses nothing.
#[test]
fn e2e_on_android_the_panel_goes_with_the_display() {
    let _gpu = on_android();
    let phone = phone(DISPLAYS[0], PLAIN);
    let mut person = Person::new(&phone, DISPLAYS[0]);
    person.opens();
    person.page("DO");
    for display in [DISPLAYS[1], DISPLAYS[2], DISPLAYS[3], DISPLAYS[0]] {
        let at = person.waits_for("MARK THIS");
        let at = person.middle(at, "MARK THIS");
        person.down(0, at);
        person.waits("it looks pressed", |person| person.is_pressed(at));
        person.activity.reshape(display.shape);
        person.display = display;
        person.waits_for("MARK THIS");
        person.up(0);
        person.rests();
    }
    assert_eq!(person.said("mark "), None);
    person.camera(1);
    person.ends();
}
