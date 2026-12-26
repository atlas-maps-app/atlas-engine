//! The debug package's panel on a phone that is played, as `program.rs` plays it (docs/parts/panel.md): what people read on it
//! is read out of the picture that they see, and what they do is done with fingers where they see the buttons. So nobody here
//! knows of the program more than people do, but where on the display the panel is, which was worked out by hand.
//!
//! Only with the feature: `cargo test -p atlas_android --features debug,e2e/debug --test debug_panel`.

use atlas_android::ANativeActivity_onCreate;
use atlas_engine::vulkan_trace::android as vulkan;
use atlas_engine::vulkan_trace::{counts, is_at_work, since};
use atlas_frame::panel::{Color, Panel};
use atlas_window::android::stand_in::{Activity, Do, Fingers, Input, Model, Packed, Phone, Reader, Shape, code_from_key, window_at};
use atlas_window::{Key, ndk};
use e2e::panel::read;
use e2e::{GpuLock, gpu_lock, vulkan_library};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Hardly anything in the picture but the globe, always in the same light, and so drawn quickly. (Android takes 91 characters.)
const PLAIN: &str = "--time 1.75e9 --exposure 1 --tier 0 --no-aurora --no-dither --no-atmosphere --no-stars";
/// Whatever has to happen has done so long before: that is three minutes, and more on a machine that has much to do.
const LOOKS: u32 = 18_000;

/// A test has failed, and its program goes on behind all that come after it.
static GOES_ON: AtomicBool = AtomicBool::new(false);

/// This process is on Android from now on, as far as Vulkan is concerned.
fn on_android() -> GpuLock {
    let lock = gpu_lock();
    if GOES_ON.load(Ordering::Relaxed) {
        println!("A test before this one has failed. What this one says may come from the program that is left of that.");
    }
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
    /// Where a page is that has all of the display to itself, painted by hand.
    by_hand: Option<Where>,
    fingers: Fingers,
    /// It taps so quickly that a finger is gone again when the program looks. A machine that has much to do makes that of any tap.
    is_quick: bool,
}

impl Drop for Person<'_> {
    fn drop(&mut self) {
        GOES_ON.fetch_or(std::thread::panicking(), Ordering::Relaxed);
    }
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
        Self { phone, activity, display, is_open: false, by_hand: None, fingers: Fingers::default(), is_quick: false }
    }

    /// What people see: width and height, and red, green and blue of each pixel.
    fn picture(&self) -> Option<(u32, Vec<[u8; 3]>)> {
        if self.by_hand.is_some() {
            let seen = self.phone.painted()?;
            let color = |p: &u32| [*p as u8, (*p >> 8) as u8, (*p >> 16) as u8];
            return (seen.size.0 == self.display.shape.width as usize)
                .then(|| (seen.size.0 as u32, seen.pixels.iter().map(color).collect()));
        }
        let seen = self.activity.life().window.and_then(vulkan::shown)?;
        assert!(!seen.was_turned && !seen.was_stretched);
        (seen.width == self.display.shape.width as u32)
            .then(|| (seen.width, seen.pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect()))
    }

    fn grid(&self) -> Panel {
        grid(self.by_hand.unwrap_or(if self.is_open { self.display.open } else { self.display.closed }))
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
            std::thread::sleep(Duration::from_millis(10));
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
        let there = y - 7.5 * self.grid().scale as f32;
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

    /// One finger, from one of these places to the next. The globe follows it from picture to picture, and where it is in the end hangs on
    /// where the finger was in each. So there is one for each place, however long that takes here.
    fn strokes(&mut self, id: i32, places: &[(f32, f32)]) {
        for (nth, place) in places.iter().enumerate() {
            if nth == 0 {
                self.down(id, *place)
            } else {
                self.moves(id, *place)
            }
            self.rests();
        }
        // (It has come to rest before it goes, and so does the globe.)
        self.fingers.after(1.0);
        self.up(id);
        self.rests();
    }

    /// Taps on the middle of this word, once it is there.
    fn taps(&mut self, what: &str) {
        let at = self.waits_for(what);
        let (x, y) = self.middle(at, what);
        let tap = [self.fingers.after(0.05).down(0, x, y), self.fingers.after(0.05).up(0)];
        if self.is_quick {
            self.activity.inputs(tap.into());
        } else {
            tap.into_iter().for_each(|input| self.activity.input(input));
        }
    }

    /// Moves a finger to and fro, that is down here already: for a second, and for as long as it takes until there were some pictures of
    /// that. Returns where it is then.
    fn drags(&mut self, id: i32, (x, y): (f32, f32), step: f32) -> f32 {
        let (before, mut at) = (counts(), x);
        for nth in 1..=LOOKS {
            std::thread::sleep(Duration::from_millis(16));
            let turns = nth % 120;
            at = x + step * turns.min(120 - turns) as f32;
            let input = self.fingers.after(0.016).moved(&[(id, at, y)]);
            self.activity.input(input);
            if nth >= 60 && since(&before).iter().any(|(name, count)| *name == "vkQueuePresentKHR" && *count > 5) {
                break;
            }
        }
        at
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

    /// Waits until nothing is drawn any more, and nothing is being drawn: a machine without a GPU may take seconds for a picture. (The best
    /// one comes 0.3 s after all the others.)
    fn rests(&self) {
        let (mut before, mut quiet) = (counts(), 0);
        for _ in 0..LOOKS {
            std::thread::sleep(Duration::from_millis(10));
            quiet += 1;
            if is_at_work() || since(&before).iter().any(|(name, _)| *name == "vkQueuePresentKHR") {
                (before, quiet) = (counts(), 0);
            }
            if quiet == 70 {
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
    for (name, says) in [("roads", "roads: this package has no "), ("houses", "the buildings stay as they are: ")] {
        person.taps(&format!("{name} "));
        person.waits(&format!("why there is no {name}"), |person| sign(person, name) == '–' && person.finds(says).is_some());
    }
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
    let phone = Phone::new(&Model { options: PLAIN.into(), dots: 160, refresh_rate: 120.0, ..Model::default() });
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

/// A display with more than 1080 pixels across enlarges its pictures. The page is as large as anywhere, and a finger finds its buttons:
/// also once the window has become so small that a pixel of the picture is one of the display.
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
        // A picture of 1080 x 2340 with 2.625 pixels to a point, and the display has 1440 for 1080 of them.
        let (x, y) = finds(&person, (1080, 2340), ([72, 402], 39, 32, 3));
        let mut at = (x * 1440.0 / 1080.0, y * 1440.0 / 1080.0);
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
