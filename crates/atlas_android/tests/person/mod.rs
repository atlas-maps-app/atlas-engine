//! Somebody who has a phone in the hand that is played, as `program.rs` plays it, and sees and touches what lies over the picture there: for
//! the tests of the debug package's panel and of the page about the internet. What they read is read out of the picture that people see,
//! and what they do is done with fingers where they see the buttons.
#![allow(dead_code)] // nobody needs all of it

#[cfg(feature = "internet")]
pub mod server;

use atlas_android::ANativeActivity_onCreate;
use atlas_engine::vulkan_trace::android as vulkan;
use atlas_engine::vulkan_trace::{counts, is_at_work, since};
use atlas_frame::panel::{Color, Panel};
use atlas_window::android::stand_in::{Activity, Fingers, Input, Model, Phone, Shape, code_from_key, window_at};
use atlas_window::{Key, ndk};
use e2e::panel::read;
use e2e::{GpuLock, gpu_lock, vulkan_library};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Whatever has to happen has done so long before: that is three minutes, and more on a machine that has much to do.
pub const LOOKS: u32 = 18_000;

/// A test has failed, and its program goes on behind all that come after it.
static GOES_ON: AtomicBool = AtomicBool::new(false);

/// This process is on Android from now on, as far as Vulkan is concerned.
pub fn on_android() -> GpuLock {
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
pub struct Display {
    pub shape: Shape,
    pub density: i32,
    pub closed: ([u32; 2], u32, u32, u32),
    pub open: ([u32; 2], u32, u32, u32),
}

pub type Where = ([u32; 2], u32, u32, u32);

pub const fn on((width, height, turns): (i32, i32, u32), density: i32, closed: Where, open: Where) -> Display {
    Display { shape: Shape { width, height, turns }, density, closed, open }
}

pub fn grid((at, columns, rows, scale): Where) -> Panel {
    Panel { at, columns, rows, scale, ..Panel::NONE }
}

/// A phone with the program on it, and somebody who looks at it and touches it.
pub struct Person<'a> {
    pub phone: &'a Phone,
    pub activity: Activity<'a>,
    pub display: Display,
    pub is_open: bool,
    /// Where a page is that has all of the display to itself, painted by hand.
    pub by_hand: Option<Where>,
    pub fingers: Fingers,
    /// It taps so quickly that a finger is gone again when the program looks. A machine that has much to do makes that of any tap.
    pub is_quick: bool,
}

impl Drop for Person<'_> {
    fn drop(&mut self) {
        GOES_ON.fetch_or(std::thread::panicking(), Ordering::Relaxed);
    }
}

pub fn phone(display: Display, options: &str) -> Phone {
    Phone::new(&Model { options: options.into(), dots: 160 * display.density, ..Model::default() })
}

impl<'a> Person<'a> {
    pub fn new(phone: &'a Phone, display: Display) -> Self {
        Self::goes_on(phone, display, &[])
    }

    /// With what another one has left.
    pub fn goes_on(phone: &'a Phone, display: Display, left: &[u8]) -> Self {
        // SAFETY: it is the function of that name.
        let activity = unsafe { phone.launch_again(left, ANativeActivity_onCreate) };
        activity.open(display.shape);
        Self { phone, activity, display, is_open: false, by_hand: None, fingers: Fingers::default(), is_quick: false }
    }

    /// What people see: width and height, and red, green and blue of each pixel.
    pub fn picture(&self) -> Option<(u32, Vec<[u8; 3]>)> {
        #[cfg(feature = "debug")]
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

    pub fn grid(&self) -> Panel {
        grid(self.by_hand.unwrap_or(if self.is_open { self.display.open } else { self.display.closed }))
    }

    /// What the panel says, row by row.
    pub fn reads(&self) -> Vec<String> {
        self.picture().map_or(vec![], |(width, pixels)| read(&pixels, width, &self.grid()))
    }

    /// Whether it says this somewhere, and where: column and row.
    pub fn finds(&self, what: &str) -> Option<(u32, u32)> {
        let is_there = |(row, line): (usize, &String)| Some((line[..line.find(what)?].chars().count() as u32, row as u32));
        self.reads().iter().enumerate().find_map(is_there)
    }

    pub fn waits(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..LOOKS {
            if done(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it does not come to this: {what}, at {:?}\n{:#?}\n{:#?}", self.display, self.reads(), self.phone.log());
    }

    pub fn waits_for(&self, what: &str) -> (u32, u32) {
        self.waits(&format!("{what:?} on the panel"), |person| person.finds(what).is_some());
        self.finds(what).expect("it was there a moment ago")
    }

    /// The middle of a word, in pixels of the display.
    pub fn middle(&self, (column, row): (u32, u32), what: &str) -> (f32, f32) {
        let Panel { at, scale, .. } = self.grid();
        let along = |at: u32, cells: f32| at as f32 + cells * scale as f32;
        (along(at[0], 8.0 * (column as f32 + 0.5 * what.trim_end().len() as f32)), along(at[1], 16.0 * (row as f32 + 0.5)))
    }

    pub fn color_at(&self, (x, y): (f32, f32)) -> [u8; 3] {
        self.picture().map_or([0; 3], |(width, pixels)| pixels[(y as u32 * width + x as u32) as usize])
    }

    /// Whether the button under this place looks as if a finger were on it: in the uppermost line of dots of its text, where no letter
    /// has any ink.
    pub fn is_pressed(&self, (x, y): (f32, f32)) -> bool {
        let there = y - 7.5 * self.grid().scale as f32;
        let pressed = atlas_engine::panel::SRGB[Color::Pressed as usize];
        let color = self.color_at((x, there));
        (0..3).all(|c| color[c].abs_diff((pressed >> (16 - 8 * c) & 255) as u8) <= 1)
    }

    pub fn down(&mut self, id: i32, (x, y): (f32, f32)) {
        let input = self.fingers.after(0.05).down(id, x, y);
        self.activity.input(input);
    }

    pub fn moves(&mut self, id: i32, (x, y): (f32, f32)) {
        let input = self.fingers.after(0.05).moved(&[(id, x, y)]);
        self.activity.input(input);
    }

    pub fn up(&mut self, id: i32) {
        let input = self.fingers.after(0.05).up(id);
        self.activity.input(input);
    }

    /// One finger, from one of these places to the next. The globe follows it from picture to picture, and where it is in the end hangs on
    /// where the finger was in each. So there is one for each place, however long that takes here.
    pub fn strokes(&mut self, id: i32, places: &[(f32, f32)]) {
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
    pub fn taps(&mut self, what: &str) {
        let at = self.waits_for(what);
        let (x, y) = self.middle(at, what);
        let tap = [self.fingers.after(0.05).down(0, x, y), self.fingers.after(0.05).up(0)];
        if self.is_quick {
            self.activity.inputs(tap.into());
        } else {
            tap.into_iter().for_each(|input| self.activity.input(input));
        }
    }

    /// Somebody has read what is there now. (Some buttons take a finger only after a second.)
    pub fn has_read_it(&self) {
        self.rests();
        std::thread::sleep(Duration::from_millis(1100));
    }

    /// Moves a finger to and fro, that is down here already: for a second, and for as long as it takes until there were some pictures of
    /// that. Returns where it is then.
    pub fn drags(&mut self, id: i32, (x, y): (f32, f32), step: f32) -> f32 {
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

    /// Some place on the map, in pixels.
    pub fn on_the_map(&self) -> (f32, f32) {
        let Shape { width, height, .. } = self.display.shape;
        if width > height { (0.7 * width as f32, 0.5 * height as f32) } else { (0.5 * width as f32, 0.25 * height as f32) }
    }

    /// Moves the page until this is on it: up with a finger, for what is further down.
    pub fn brings(&mut self, what: &str) -> (u32, u32) {
        self.moves_until(what, -1.0)
    }

    /// And down, for what is further up.
    pub fn brings_back(&mut self, what: &str) -> (u32, u32) {
        self.moves_until(what, 1.0)
    }

    pub fn moves_until(&mut self, what: &str, way: f32) -> (u32, u32) {
        let Panel { at, rows, scale, columns, .. } = self.grid();
        let (x, step) = ((at[0] + 4 * columns * scale) as f32, (16 * scale) as f32);
        let from = at[1] as f32 + step * if way < 0.0 { rows as f32 - 3.0 } else { rows as f32 - 8.0 };
        for _ in 0..40 {
            // (One look for both: what comes between two of them would be on the page, and not be seen, and a page that is all there
            // does not move.)
            let before = self.reads();
            if before.iter().any(|line| line.contains(what)) {
                break;
            }
            // Four rows, more or less. (At once: if there were two pictures of it, the next round would begin with the first of them.)
            self.down(0, (x, from));
            self.moves(0, (x, from + 4.0 * way * step));
            self.up(0);
            self.waits(&format!("the page has moved, for {what:?}"), |person| person.reads() != before);
        }
        self.waits_for(what)
    }

    /// Waits until nothing is drawn any more, and nothing is being drawn: a machine without a GPU may take seconds for a picture. (The best
    /// one comes 0.3 s after all the others.)
    pub fn rests(&self) {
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

    pub fn key(&self, key: Key) {
        [ndk::AKEY_EVENT_ACTION_DOWN, ndk::AKEY_EVENT_ACTION_UP].into_iter().for_each(|action| self.press(key, action));
    }

    pub fn press(&self, key: Key, action: i32) {
        self.activity.input(Input::Key { code: code_from_key(key), action, repeats: 0, keyboard_first: false });
    }

    /// The last line of the log that has this in it.
    pub fn said(&self, what: &str) -> Option<String> {
        self.phone.log().into_iter().rfind(|line| line.contains(what))
    }

    pub fn ends(self) {
        self.activity.end();
        let log = self.phone.log();
        assert!(log.iter().any(|line| line == "the program has ended"), "{log:#?}");
        assert!(!log.iter().any(|line| line.contains("panicked") || line.contains("out of order")), "{log:#?}");
        assert_eq!(self.phone.faults(), [""; 0]);
    }
}
