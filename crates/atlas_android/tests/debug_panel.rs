//! The debug package's panel on a phone that is played, as `program.rs` plays it (docs/parts/panel.md): what people read on it
//! is read out of the picture that they see, and what they do is done with fingers where they see the buttons. So nobody here
//! knows of the program more than people do, but where on the display the panel is, which was worked out by hand.
//!
//! Only with the feature: `cargo test -p atlas_android --features debug,e2e/debug --test debug_panel`.

use atlas_android::ANativeActivity_onCreate;
use atlas_engine::vulkan_trace::android as vulkan;
use atlas_engine::vulkan_trace::{counts, since};
use atlas_frame::panel::{Color, Panel};
use atlas_window::android::stand_in::{Activity, Fingers, Input, Model, Packed, Phone, Reader, Shape, code_from_key, window_at};
use atlas_window::{Key, ndk};
use e2e::panel::read;
use e2e::{GpuLock, gpu_lock, vulkan_library};
use std::time::Duration;

/// Hardly anything in the picture but the globe, always in the same light, and so drawn quickly. (Android takes 91 characters.)
const PLAIN: &str = "--time 1.75e9 --exposure 1 --tier 0 --no-aurora --no-dither --no-atmosphere --no-stars";
/// Whatever has to happen has done so long before: that is a minute, and more on a machine that has much to do.
const LOOKS: u32 = 30_000;

/// This process is on Android from now on, as far as Vulkan is concerned.
fn on_android() -> GpuLock {
    let lock = gpu_lock();
    let look = |address| {
        let Shape { width, height, turns } = window_at(address)?;
        Some(vulkan::Window { width: width as u32, height: height as u32, turns })
    };
    vulkan::enter(look, &vulkan_library().expect("a Vulkan driver"));
    vulkan::look(true);
    lock
}

/// A display, how many pixels it has to a point, and where the panel is on it, closed and open: its upper left corner, columns and rows,
/// and how many pixels a dot of a letter has.
#[derive(Clone, Copy, Debug)]
struct Display {
    shape: Shape,
    density: i32,
    closed: ([u32; 2], u32, u32, u32),
    open: ([u32; 2], u32, u32, u32),
}

/// Turned in every way, with one to four pixels to a point. (With three and with four a picture as large as a phone's would take
/// too long here. So these are smaller than any phone, and there is more to a page than there is room for.)
const DISPLAYS: [Display; 10] = [
    on((360, 800, 0), 1, ([24, 24], 8, 4, 1), ([0, 400], 45, 25, 1)),
    on((800, 360, 1), 1, ([24, 24], 8, 4, 1), ([0, 0], 50, 23, 1)),
    on((360, 800, 2), 1, ([24, 24], 8, 4, 1), ([0, 400], 45, 25, 1)),
    on((800, 360, 3), 1, ([24, 24], 8, 4, 1), ([0, 0], 50, 23, 1)),
    on((720, 1600, 0), 2, ([48, 48], 8, 4, 2), ([0, 800], 45, 25, 2)),
    on((1600, 720, 3), 2, ([48, 48], 8, 4, 2), ([0, 0], 50, 23, 2)),
    on((540, 1200, 2), 3, ([72, 72], 9, 5, 2), ([0, 624], 34, 18, 2)),
    on((1240, 560, 1), 3, ([72, 72], 9, 5, 2), ([0, 0], 38, 18, 2)),
    on((720, 1600, 2), 4, ([96, 96], 12, 6, 2), ([0, 800], 45, 25, 2)),
    on((1600, 720, 1), 4, ([96, 96], 12, 6, 2), ([0, 0], 50, 23, 2)),
];

type Where = ([u32; 2], u32, u32, u32);

const fn on((width, height, turns): (i32, i32, u32), density: i32, closed: Where, open: Where) -> Display {
    Display { shape: Shape { width, height, turns }, density, closed, open }
}

fn grid((at, columns, rows, scale): Where) -> Panel {
    Panel { at, columns, rows, scale, ..Panel::NONE }
}

/// A phone with the program on it, and somebody who looks at it and touches it.
struct Person<'a> {
    phone: &'a Phone,
    activity: Activity<'a>,
    display: Display,
    is_open: bool,
    fingers: Fingers,
}

fn phone(display: Display, options: &str) -> Phone {
    Phone::new(&Model { options: options.into(), dots: 160 * display.density, ..Model::default() })
}

impl<'a> Person<'a> {
    fn new(phone: &'a Phone, display: Display) -> Self {
        Self::goes_on(phone, display, &[])
    }

    /// With what another one has left.
    fn goes_on(phone: &'a Phone, display: Display, left: &[u8]) -> Self {
        // SAFETY: it is the function of that name.
        let activity = unsafe { phone.launch_again(left, ANativeActivity_onCreate) };
        activity.open(display.shape);
        Self { phone, activity, display, is_open: false, fingers: Fingers::default() }
    }

    /// What people see: width and height, and red, green and blue of each pixel.
    fn picture(&self) -> Option<(u32, Vec<[u8; 3]>)> {
        let seen = self.activity.life().window.and_then(vulkan::shown)?;
        assert!(!seen.was_turned && !seen.was_stretched);
        (seen.width == self.display.shape.width as u32)
            .then(|| (seen.width, seen.pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect()))
    }

    fn grid(&self) -> Panel {
        grid(if self.is_open { self.display.open } else { self.display.closed })
    }

    /// What the panel says, row by row.
    fn reads(&self) -> Vec<String> {
        self.picture().map_or(vec![], |(width, pixels)| read(&pixels, width, &self.grid()))
    }

    /// Whether it says this somewhere, and where: column and row.
    fn finds(&self, what: &str) -> Option<(u32, u32)> {
        let is_there = |(row, line): (usize, &String)| Some((line[..line.find(what)?].chars().count() as u32, row as u32));
        self.reads().iter().enumerate().find_map(is_there)
    }

    fn waits(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..LOOKS {
            if done(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("it does not come to this: {what}, at {:?}\n{:#?}\n{:#?}", self.display, self.reads(), self.phone.log());
    }

    fn waits_for(&self, what: &str) -> (u32, u32) {
        self.waits(&format!("{what:?} on the panel"), |person| person.finds(what).is_some());
        self.finds(what).expect("it was there a moment ago")
    }

    /// The middle of a word, in pixels of the display.
    fn middle(&self, (column, row): (u32, u32), what: &str) -> (f32, f32) {
        let Panel { at, scale, .. } = self.grid();
        let along = |at: u32, cells: f32| at as f32 + cells * scale as f32;
        (along(at[0], 8.0 * (column as f32 + 0.5 * what.trim_end().len() as f32)), along(at[1], 16.0 * (row as f32 + 0.5)))
    }

    fn color_at(&self, (x, y): (f32, f32)) -> [u8; 3] {
        self.picture().map_or([0; 3], |(width, pixels)| pixels[(y as u32 * width + x as u32) as usize])
    }

    /// Whether the button under this place looks as if a finger were on it: in the uppermost line of dots of its text, where no letter
    /// has any ink.
    fn is_pressed(&self, (x, y): (f32, f32)) -> bool {
        let there = y - 7.5 * self.display.open.3 as f32;
        let pressed = atlas_engine::panel::SRGB[Color::Pressed as usize];
        let color = self.color_at((x, there));
        (0..3).all(|c| color[c].abs_diff((pressed >> (16 - 8 * c) & 255) as u8) <= 1)
    }

    fn down(&mut self, id: i32, (x, y): (f32, f32)) {
        let input = self.fingers.after(0.05).down(id, x, y);
        self.activity.input(input);
    }

    fn moves(&mut self, id: i32, (x, y): (f32, f32)) {
        let input = self.fingers.after(0.05).moved(&[(id, x, y)]);
        self.activity.input(input);
    }

    fn up(&mut self, id: i32) {
        let input = self.fingers.after(0.05).up(id);
        self.activity.input(input);
    }

    /// Taps on the middle of this word, once it is there.
    fn taps(&mut self, what: &str) {
        let at = self.waits_for(what);
        let at = self.middle(at, what);
        self.down(0, at);
        self.up(0);
    }

    fn opens(&mut self) {
        // (It may say how many pictures a second there were by now.)
        self.waits("the button that opens it", |person| person.finds("debug").or(person.finds("/s")).is_some());
        let at = self.middle((2, 1), "xxxx");
        self.down(0, at);
        self.up(0);
        self.is_open = true;
        self.waits_for("PARTS");
    }

    /// Some place on the map, in pixels.
    fn on_the_map(&self) -> (f32, f32) {
        let Shape { width, height, .. } = self.display.shape;
        if width > height { (0.7 * width as f32, 0.5 * height as f32) } else { (0.5 * width as f32, 0.25 * height as f32) }
    }

    /// Moves the page until this is on it: up with a finger, for what is further down.
    fn brings(&mut self, what: &str) -> (u32, u32) {
        self.moves_until(what, -1.0)
    }

    /// And down, for what is further up.
    fn brings_back(&mut self, what: &str) -> (u32, u32) {
        self.moves_until(what, 1.0)
    }

    fn moves_until(&mut self, what: &str, way: f32) -> (u32, u32) {
        let Panel { at, rows, scale, columns, .. } = self.grid();
        let (x, step) = ((at[0] + 4 * columns * scale) as f32, (16 * scale) as f32);
        let from = at[1] as f32 + step * if way < 0.0 { rows as f32 - 3.0 } else { rows as f32 - 8.0 };
        for _ in 0..40 {
            if self.finds(what).is_some() {
                break;
            }
            let before = self.reads();
            // Four rows, more or less. (At once: if there were two pictures of it, the next round would begin with the first of them.)
            self.down(0, (x, from));
            self.moves(0, (x, from + 4.0 * way * step));
            self.up(0);
            self.waits(&format!("the page has moved, for {what:?}"), |person| person.reads() != before);
        }
        self.waits_for(what)
    }

    fn page(&mut self, name: &str) {
        self.taps(name);
        // It begins there again.
        self.rests();
    }

    /// Waits until nothing is drawn any more.
    fn rests(&self) {
        for _ in 0..100 {
            let before = counts();
            (0..70).for_each(|_| std::thread::sleep(Duration::from_millis(10)));
            if since(&before).iter().all(|(name, _)| *name != "vkQueuePresentKHR") {
                return;
            }
        }
        panic!("it goes on drawing: {:#?}", self.phone.log());
    }

    fn key(&self, key: Key) {
        [ndk::AKEY_EVENT_ACTION_DOWN, ndk::AKEY_EVENT_ACTION_UP].into_iter().for_each(|action| self.press(key, action));
    }

    fn press(&self, key: Key, action: i32) {
        self.activity.input(Input::Key { code: code_from_key(key), action, repeats: 0, keyboard_first: false });
    }

    /// The last line of the log that has this in it.
    fn said(&self, what: &str) -> Option<String> {
        self.phone.log().into_iter().rfind(|line| line.contains(what))
    }

    /// Where the camera is, to all digits: a mark says so.
    fn camera(&mut self, nth: usize) -> String {
        self.page("DO");
        self.taps("MARK THIS");
        self.waits("a mark", |person| person.said(&format!("mark {nth} again:")).is_some());
        let line = self.said(&format!("mark {nth}: ")).expect("a mark");
        line.split_once(", camera ").expect("a camera").1.to_string()
    }

    fn ends(self) {
        self.activity.end();
        let log = self.phone.log();
        assert!(log.iter().any(|line| line == "the program has ended"), "{log:#?}");
        assert!(!log.iter().any(|line| line.contains("panicked") || line.contains("out of order")), "{log:#?}");
        assert_eq!(self.phone.faults(), [""; 0]);
    }
}

/// In the order in which they are on the page, for it is moved down from one to the next.
const PARTS: [&str; 24] = [
    "land", "lakes", "ice", "relief", "rivers", "borders", "roads", "houses", "names", "grid", "surface", "aurora", "air", "fast air",
    "sun", "Moon", "planets", "stars", "exposure", "auto", " 1 ", " 2 ", " 3 ", " 4 ",
];
const TO_DO: [&str; 11] = [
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
    let map = |person: &Person<'_>| person.picture().expect("a picture").1[..360 * 400].to_vec();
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
        ("exposure", Key::X, false),
    ] {
        let (first, before) = (sign(&person, name), map(&person));
        assert!("●○".contains(first), "{name}: {first}");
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
    // The surface of the ground takes the place of the land, and gives it back.
    let before = map(&person);
    person.taps("○surface ");
    person.waits("the surface", |person| sign(person, "surface") == '●');
    assert_eq!(sign(&person, "land"), '–');
    let surface = map(&person);
    assert!(surface != before, "it looks like the land");
    person.taps("–land ");
    person.waits_for("no land: ");
    assert_eq!((sign(&person, "surface"), sign(&person, "land"), map(&person) == surface), ('●', '–', true), "nobody can have both");
    person.taps("●surface ");
    person.waits("the land", |person| (sign(person, "surface"), sign(person, "land")) == ('○', '●'));
    person.waits("the same land as before", |person| map(person) == before);
    // None of these come with the program.
    for (name, says) in [("roads", "roads: this package has no "), ("houses", "the buildings stay as they are: ")] {
        person.taps(&format!("{name} "));
        person.waits(&format!("why there is no {name}"), |person| sign(person, name) == '–' && person.finds(says).is_some());
    }
    person.ends();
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
        let stroke = |person: &mut Person<'_>, id: i32| {
            person.down(id, map);
            person.moves(id, (map.0 + 30.0, map.1 + 40.0));
            for (place, what) in [(mark, "MARK THIS"), (crash, "crash on")] {
                let place = person.middle(place, what);
                person.moves(id, place);
            }
            person.moves(id, (map.0 + 30.0, map.1 + 40.0));
            // (It has come to rest before it goes, and so does the globe.)
            person.fingers.after(1.0);
            person.up(id);
        };
        stroke(&mut person, 0);
        person.rests();
        assert_eq!((person.said("mark "), phone.crashes(), person.finds("Tap it again")), (marks, 0, None));
        let moved = person.camera(3);
        assert_ne!(moved, begins, "a finger on the map moves nothing");
        person.taps("home");
        assert_eq!(person.camera(4), begins);
        // The same while another finger lies on the panel, which then leaves: that one presses what it is on.
        person.page("DO");
        let place = person.waits_for("MARK THIS");
        let place = person.middle(place, "MARK THIS");
        person.down(0, place);
        stroke(&mut person, 1);
        person.rests();
        assert!(person.said("mark 5: ").is_none());
        person.up(0);
        person.waits("the button that it lay on", |person| person.said("mark 5: ").is_some());
        // (On its way there it was in other places when a picture was drawn: so it comes to that but for the last digits.)
        let line = person.said("mark 5: ").unwrap();
        let [now, then] = [line.split_once(", camera ").unwrap().1, &moved]
            .map(|camera| camera.split(' ').map(|number| number.parse::<f64>().unwrap()).collect::<Vec<_>>());
        let is_like = |(a, b): (&f64, &f64)| (a - b).abs() <= 1.0e-9 * b.abs().max(1.0);
        assert!(now.len() == 7 && now.iter().zip(&then).all(is_like), "another finger on the panel is in its way: {line}, and not {moved}");
        person.ends();
    }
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

/// Northern lights over a globe that nobody moves are drawn less often than the display could show them. That is no movement, and not
/// slow. And a mark leads to the picture on show, which at rest is the best one.
#[test]
fn e2e_on_android_northern_lights_are_not_slow() {
    let _gpu = on_android();
    let display = DISPLAYS[0];
    let phone = phone(display, "--time 1.75e9 --no-dither --no-atmosphere --no-stars");
    let mut person = Person::new(&phone, display);
    person.opens();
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
        let file = phone.shared_files().pop().unwrap();
        person.waits_for(&format!("Saved: {}", file.name));
        let text = std::fs::read_to_string(&file.path).expect("a text");
        for what in ["\nnow: nothing has moved yet", "\nagain: --size 360x800", "\non: ", "sun, Moon, planets", "mark 1: "] {
            assert!(!file.pending && text.contains(what), "{what:?} is not in it: {text}");
        }
        assert_eq!(phone.started().len(), handed_on);
        person.taps("MARK THIS");
        person.waits_for("is in the log");
    }
    // Why not, if it cannot be, as far as there is room for that.
    std::fs::remove_dir_all(&shared).expect("it is gone");
    person.taps("save the log");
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
    let at = person.waits_for("save the log");
    let (x, y) = person.middle(at, "save the log");
    let tap = vec![person.fingers.after(0.05).down(0, x, y), person.fingers.after(0.05).up(0)];
    person.activity.inputs(tap);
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
    for step in 1..=60 {
        std::thread::sleep(Duration::from_millis(16));
        let input = person.fingers.after(0.016).moved(&[(3, x + 2.0 * step as f32, y)]);
        person.activity.input(input);
    }
    person.waits_for("at rest");
    let says = |person: &Person<'_>| {
        person.reads()[2..].iter().filter(|row| !row.contains("height") && !row.contains("place")).cloned().collect::<Vec<_>>()
    };
    let before = says(&person);
    assert!(before.iter().any(|row| row.contains(" ms, at worst ")) && person.finds("Too short").is_none(), "{before:#?}");
    let input = person.fingers.after(0.4).moved(&[(3, x + 120.6, y + 0.4)]);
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
    let phone = Phone::new(&Model { options: PLAIN.into(), dots: 160, refresh_rate: 120.0, ..Model::default() });
    let mut person = Person::new(&phone, display);
    person.opens();
    let (x, y) = person.on_the_map();
    person.down(3, (x, y));
    for step in 1..=60 {
        std::thread::sleep(Duration::from_millis(10));
        let input = person.fingers.after(0.01).moved(&[(3, x + step as f32, y)]);
        person.activity.input(input);
    }
    person.fingers.after(1.0);
    person.up(3);
    person.waits_for("at rest");
    person.waits_for("120 a second");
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
    for (found, right) in there.into_iter().zip([27.85, 86.8, 6500.0, 34.0, 2.0, 1.792_809_3e9]) {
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
        let map = |person: &Person<'_>| person.picture().expect("a picture").1[..360 * 400].to_vec();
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
