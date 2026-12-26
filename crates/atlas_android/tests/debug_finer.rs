//! What people see of the finer ground in a debug package (docs/parts/debug.md) if they have nothing but a finger: they open the panel, and
//! one tap leads to the mountains. What becomes of that ground without a panel is in `debug_ground.rs`, and what else the panel does in
//! `debug_panel.rs`.
//!
//! Only with the feature: `cargo test -p atlas_android --features debug,e2e/debug --test debug_finer`.

use atlas_android::ANativeActivity_onCreate;
use atlas_engine::vulkan_trace::android as vulkan;
use atlas_engine::vulkan_trace::{counts, since};
use atlas_frame::panel::Panel;
use atlas_window::android::stand_in::{Activity, Fingers, Model, Packed, Phone, Shape, window_at};
use e2e::panel::read;
use e2e::{gpu_lock, vulkan_library};
use std::time::Duration;

/// With one pixel to a point the panel is in the lower half of this display once it is open, and the map is above it.
const SHAPE: Shape = Shape { width: 360, height: 800, turns: 0 };
const OPEN: Panel = Panel { at: [0, 400], columns: 45, rows: 25, scale: 1, ..Panel::NONE };
/// And this is the button that opens it.
const CLOSED: Panel = Panel { at: [24, 24], columns: 8, rows: 4, scale: 1, ..Panel::NONE };
/// Long enough for whatever has to happen, on a machine that others use too: so many looks, two milliseconds or more apart.
const LOOKS: u32 = 30_000;

/// The driver for as long as a test runs, with windows of the phone that is played.
fn a_driver() -> impl Drop {
    let gpu = gpu_lock();
    let look = |address| {
        let Shape { width, height, turns } = window_at(address)?;
        Some(vulkan::Window { width: width as u32, height: height as u32, turns })
    };
    vulkan::enter(look, &vulkan_library().expect("a Vulkan driver"));
    vulkan::look(true);
    gpu
}

/// Somebody with a phone whose package has this file of finer ground in it, if any. The panel is open, at what it can do.
struct Person<'a> {
    phone: &'a Phone,
    activity: Activity<'a>,
    fingers: Fingers,
}

fn phone(finer: Option<&[u8]>) -> Phone {
    let ships = |name| (name, std::fs::read(e2e::source::root().join("assets").join(name)).expect("it is there"));
    let finer = finer.map(|bytes| ("finer", bytes.to_vec()));
    let files = [ships("ground.heights"), ships("land.mosaic")].into_iter().chain(finer);
    Phone::new(&Model {
        // (Always the same light, and nothing that comes little by little.)
        options: "--time 1.75e9 --exposure 1 --tier 0 --no-dither --no-relief --no-aurora --no-stars".into(),
        files: files.map(|(name, bytes)| Packed { name, bytes: bytes.into(), breaks_after: None }).collect(),
        dots: 160,
        ..Model::default()
    })
}

impl<'a> Person<'a> {
    fn new(phone: &'a Phone) -> Self {
        // SAFETY: it is the function of that name.
        let activity = unsafe { phone.launch_again(&[], ANativeActivity_onCreate) };
        activity.open(SHAPE);
        let mut person = Self { phone, activity, fingers: Fingers::default() };
        person.opens();
        person.taps("DO");
        person.waits_for("Everest");
        person
    }

    /// Red, green and blue of what they see, row by row.
    fn picture(&self) -> Vec<[u8; 3]> {
        let seen = self.activity.life().window.and_then(vulkan::shown);
        seen.map_or(vec![], |seen| seen.pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect())
    }

    /// The upper half of that once it is at rest, which has the map whether the panel is open or not, and the lower one.
    fn halves(&self) -> (Vec<[u8; 3]>, Vec<[u8; 3]>) {
        self.rests();
        let mut upper = self.picture();
        let lower = upper.split_off(upper.len() / 2);
        (upper, lower)
    }

    fn opens(&mut self) {
        self.waits_until_it_is_closed();
        self.taps_at(56.0, 48.0);
    }

    fn closes(&mut self) {
        self.taps("×");
        self.waits_until_it_is_closed();
    }

    fn waits_until_it_is_closed(&self) {
        self.waits("the button that opens the panel", |person| {
            let button = person.reads(&CLOSED).concat();
            // (It says how many pictures a second there were, once something has moved.)
            button.contains("debug") || button.contains("/s")
        });
    }

    /// Waits until nothing is drawn any more, 0.7 s long.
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

    fn reads(&self, there: &Panel) -> Vec<String> {
        let picture = self.picture();
        if picture.is_empty() { vec![] } else { read(&picture, SHAPE.width as u32, there) }
    }

    fn waits(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..LOOKS {
            if done(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("it does not come to this: {what}\n{:#?}\n{:#?}", self.reads(&OPEN), self.phone.log());
    }

    fn waits_for(&self, what: &str) {
        self.waits(&format!("{what:?} on the panel"), |person| person.reads(&OPEN).iter().any(|row| row.contains(what)));
    }

    fn taps_at(&mut self, x: f32, y: f32) {
        let down = self.fingers.after(0.05).down(0, x, y);
        self.activity.input(down);
        let up = self.fingers.after(0.05).up(0);
        self.activity.input(up);
    }

    /// Taps on the middle of this word, once it is there.
    fn taps(&mut self, what: &str) {
        self.waits_for(what);
        let rows = self.reads(&OPEN);
        let (row, line) = rows.iter().enumerate().find(|(_, line)| line.contains(what)).expect("it was there a moment ago");
        let column = line[..line.find(what).unwrap()].chars().count() as f32 + 0.5 * what.chars().count() as f32;
        self.taps_at(8.0 * column, 400.0 + 16.0 * (row as f32 + 0.5));
    }

    /// How often the log has this line, or one that begins with it.
    fn said(&self, what: &str) -> usize {
        self.phone.log().iter().filter(|line| line.starts_with(what)).count()
    }

    fn ends(self) {
        self.activity.end();
        assert_eq!((self.said("the program has ended"), self.phone.faults()), (1, vec![]), "{:#?}", self.phone.log());
    }
}

/// Finer ground for one degree, with the place in it to which that tap leads.
fn finer() -> Vec<u8> {
    e2e::ground::rough_degree([86.0, 28.0])
}

/// One tap, and they are in the mountains, which are as fine as the package has them. Another one, and they are home, where the land is.
#[test]
fn e2e_debug_a_tap_shows_the_finer_ground_of_the_package() {
    let _gpu = a_driver();
    let finer = finer();
    let notice = format!("ground: {}", e2e::ground::NOTICE);
    let [fine, coarse] = [Some(&finer[..]), None].map(|finer| {
        let phone = phone(finer);
        let mut person = Person::new(&phone);
        let home = person.halves().0;
        assert_eq!((person.said("no land: "), person.said(&notice)), (0, 0), "nobody has asked for a surface yet");
        person.taps("Everest");
        person.waits_for("surface is on for it");
        assert_eq!(person.reads(&OPEN).concat().contains("too coarse for a peak"), finer.is_none(), "{:#?}", person.reads(&OPEN));
        assert_eq!(person.said(&notice), usize::from(finer.is_some()), "{:#?}", phone.log());
        // A mark leads to the same surface on a desk, and so has to name both files. (This is what the package calls it.)
        person.taps("MARK THIS");
        person.waits("a mark", |person| person.said("mark 1 again: ") == 1);
        let again = phone.log().into_iter().find(|line| line.starts_with("mark 1 again: ")).expect("a mark");
        assert_eq!([" --ground", " --finer finer"].map(|with| again.contains(with)), [true, finer.is_some()], "{again}");
        // (What is close is where the panel was.)
        person.closes();
        let (_, mountains) = person.halves();
        person.opens();
        person.taps("home");
        person.waits_for("Back at the start");
        assert!(person.halves().0 == home, "the land is not there again");
        person.ends();
        mountains
    });
    let others = fine.iter().zip(&coarse).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 8)).count();
    assert!(others > fine.len() / 2, "nothing of it is to be seen: {others}");
}

/// The file was copied in part only. The panel says what is wrong with it, and the land stays, there and at home.
#[test]
fn e2e_debug_finer_ground_that_is_damaged_costs_nobody_the_land() {
    let _gpu = a_driver();
    let finer = finer();
    let phone = phone(Some(&finer[..finer.len() / 2]));
    let mut person = Person::new(&phone);
    let home = person.halves().0;
    person.taps("Everest");
    person.waits_for("There: Everest, but no surface: finer: ");
    assert!(phone.errors().iter().any(|line| line.starts_with("the surface stays as it is: finer: ")), "{:#?}", phone.errors());
    person.taps("PARTS");
    person.waits_for("surface ");
    let switches = person.reads(&OPEN).concat();
    assert!(switches.contains("●land ") && switches.contains("–surface "), "{switches}");
    person.taps("DO");
    person.taps("home");
    person.waits_for("Back at the start");
    assert!(person.halves().0 == home, "the land is not there any more");
    person.ends();
}
