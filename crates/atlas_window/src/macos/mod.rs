//! macOS: a Cocoa window with a `CAMetalLayer`, through the Objective-C
//! runtime.
//!
//! The application drives the loop: [`Window::poll`] takes what has happened
//! since the last call and returns. There is no delegate and no callback;
//! what a delegate would report (closing, focus, size) is read from the
//! window after its events have been handled.

pub(crate) mod objc;

use crate::{Event, Key, WindowConfig, WindowError};
use alloc::ffi::CString;
use atlas_gpu::SurfaceSource;
use atlas_sys::Float;
use core::ffi::{c_char, c_int, c_void};
use core::marker::PhantomData;
use core::time::Duration;
use objc::{Encode, Id, Owned, Pool, class, msg};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Size {
    width: f64,
    height: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    origin: Point,
    size: Size,
}
impl Encode for Point {
    const CODE: &'static str = "{CGPoint=dd}";
}
impl Encode for Size {
    const CODE: &'static str = "{CGSize=dd}";
}
impl Encode for Rect {
    const CODE: &'static str = "{CGRect={CGPoint=dd}{CGSize=dd}}";
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    /// The mode in which a run loop handles ordinary events.
    static NSDefaultRunLoopMode: Id;
}
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}
unsafe extern "C" {
    fn pthread_main_np() -> c_int;
}

// NSWindow style: title bar, close button, minimise button, resizable.
const STYLE: u64 = 1 | 2 | 4 | 8;
const BACKING_BUFFERED: u64 = 2;
/// An ordinary application: Dock icon, menu bar, keyboard.
const POLICY_REGULAR: i64 = 0;
/// No Dock icon, does not become active by itself.
const POLICY_ACCESSORY: i64 = 1;

// NSEventType
const LEFT_DOWN: u64 = 1;
const LEFT_UP: u64 = 2;
const RIGHT_DOWN: u64 = 3;
const RIGHT_UP: u64 = 4;
const LEFT_DRAGGED: u64 = 6;
const RIGHT_DRAGGED: u64 = 7;
const KEY_DOWN: u64 = 10;
const KEY_UP: u64 = 11;
const FLAGS_CHANGED: u64 = 12;
const SCROLL_WHEEL: u64 = 22;
const MAGNIFY: u64 = 30;

// NSEventModifierFlags
const FLAG_SHIFT: u64 = 1 << 17;
const FLAG_CONTROL: u64 = 1 << 18;
const FLAG_OPTION: u64 = 1 << 19;
const FLAG_COMMAND: u64 = 1 << 20;

/// See the crate documentation.
pub struct Window {
    app: Id,
    window: Owned,
    layer: Owned,
    high_density: bool,
    /// Drawable size in pixels, as last reported.
    size: (u32, u32),
    /// Its pixels along a point.
    density: f64,
    had_focus: bool,
    close_reported: bool,
    /// Where the pointer was when a drag was last reported, while one lasts.
    drag: Option<Point>,
    /// Cocoa windows belong to the main thread.
    _main_thread: PhantomData<*mut c_void>,
}

fn on_main_thread() -> bool {
    // SAFETY: no preconditions.
    unsafe { pthread_main_np() != 0 }
}

/// An `NSString`, released with the innermost pool.
fn string(text: &str) -> Id {
    // Text with a NUL inside cannot come from anywhere here; cut it off.
    let text = CString::new(text.split('\0').next().unwrap_or("")).expect("no NUL is left");
    // SAFETY: the class method exists with these types and copies the text,
    // which is NUL-terminated UTF-8.
    unsafe { msg![class(c"NSString"), "stringWithUTF8String:", text.as_ptr() => *const c_char; Id] }
}

impl Window {
    /// Opens a window in the middle of the screen.
    pub fn open(config: &WindowConfig) -> Result<Self, WindowError> {
        if !on_main_thread() {
            return Err(WindowError::NotMainThread);
        }
        let _pool = Pool::new();
        // SAFETY (every message below): AppKit is linked, so its classes
        // exist; this is the main thread; each receiver was just made or
        // checked; argument and return types are those AppKit declares
        // (compared at run time in debug builds).
        unsafe {
            let app = msg![class(c"NSApplication"), "sharedApplication"; Id];
            if app.is_null() {
                return Err(WindowError::System("no application object"));
            }
            let policy = if config.take_focus { POLICY_REGULAR } else { POLICY_ACCESSORY };
            msg![app, "setActivationPolicy:", policy => i64; bool];
            if !msg![app, "isRunning"; bool] {
                msg![app, "finishLaunching"; ()];
            }

            let content =
                Rect { origin: Point { x: 0.0, y: 0.0 }, size: Size { width: config.width as f64, height: config.height as f64 } };
            let window = msg![class(c"NSWindow"), "alloc"; Id];
            let window = msg![window, "initWithContentRect:styleMask:backing:defer:",
                content => Rect, STYLE => u64, BACKING_BUFFERED => u64, false => bool; Id];
            if window.is_null() {
                return Err(WindowError::System("no window"));
            }
            let window = Owned::from_new(window);
            // The window is released by `Owned`, not by its close button.
            msg![window.id(), "setReleasedWhenClosed:", false => bool; ()];
            msg![window.id(), "setTitle:", string(config.title) => Id; ()];

            let layer = msg![class(c"CAMetalLayer"), "layer"; Id];
            if layer.is_null() {
                return Err(WindowError::System("no Metal layer"));
            }
            let layer = Owned::retain(layer);
            let view = msg![window.id(), "contentView"; Id];
            // The layer first: that makes it the view's own, which AppKit
            // resizes with the view but never draws into.
            msg![view, "setLayer:", layer.id() => Id; ()];
            msg![view, "setWantsLayer:", true => bool; ()];

            msg![window.id(), "center"; ()];
            if config.take_focus {
                msg![window.id(), "makeKeyAndOrderFront:", Id::NULL => Id; ()];
                msg![app, "activateIgnoringOtherApps:", true => bool; ()];
            } else {
                msg![window.id(), "orderFrontRegardless"; ()];
            }
            let mut w = Self {
                app,
                window,
                layer,
                high_density: config.high_density,
                size: (0, 0),
                density: 1.0,
                had_focus: false,
                close_reported: false,
                drag: None,
                _main_thread: PhantomData,
            };
            w.size = w.fit_layer();
            Ok(w)
        }
    }

    /// Hands everything that happened since the last call to `sink`, in
    /// order. Does not wait. While the user drags the window's edge or moves
    /// it, the system keeps this call until the button is released.
    pub fn poll(&mut self, mut sink: impl FnMut(Event)) {
        let _pool = Pool::new();
        // SAFETY: as in `open`; `NSDefaultRunLoopMode` is a constant string
        // object that AppKit initialises before `main`.
        unsafe {
            let past = msg![class(c"NSDate"), "distantPast"; Id];
            loop {
                let event = msg![self.app, "nextEventMatchingMask:untilDate:inMode:dequeue:",
                    u64::MAX => u64, past => Id, NSDefaultRunLoopMode => Id, true => bool; Id];
                if event.is_null() {
                    break;
                }
                self.handle(event, &mut sink);
            }
            msg![self.app, "updateWindows"; ()];

            let focus = msg![self.window.id(), "isKeyWindow"; bool];
            if self.had_focus && !focus {
                self.drag = None;
                sink(Event::FocusLost);
            }
            self.had_focus = focus;

            // The close button hides the window; so do minimising it and
            // hiding the application, which are not the end of it.
            let gone = !msg![self.window.id(), "isVisible"; bool]
                && !msg![self.window.id(), "isMiniaturized"; bool]
                && !msg![self.app, "isHidden"; bool];
            if gone && !self.close_reported {
                self.close_reported = true;
                sink(Event::CloseRequested);
            }
        }
        let size = self.fit_layer();
        if size != self.size {
            self.size = size;
            sink(Event::Resized { width: size.0, height: size.1 });
        }
    }

    /// Sleeps until something happens or `at_most` has passed. Returns whether
    /// something has; what it was is left for [`poll`](Self::poll), and may be
    /// of no interest (the pointer moves over the window).
    pub fn wait(&mut self, at_most: Duration) -> bool {
        let _pool = Pool::new();
        // SAFETY: as in `open` and `poll`; not dequeued, so not returned as
        // an object that is ours.
        unsafe {
            let until = msg![class(c"NSDate"), "dateWithTimeIntervalSinceNow:", at_most.as_secs_f64() => f64; Id];
            let event = msg![self.app, "nextEventMatchingMask:untilDate:inMode:dequeue:",
                u64::MAX => u64, until => Id, NSDefaultRunLoopMode => Id, false => bool; Id];
            !event.is_null()
        }
    }

    /// # Safety
    /// Main thread; `event` is a live `NSEvent`.
    unsafe fn handle(&mut self, event: Id, sink: &mut impl FnMut(Event)) {
        // SAFETY: as in `open`; each accessor below is valid for the kinds of
        // event it is asked of.
        unsafe {
            let kind = msg![event, "type"; u64];
            let flags = msg![event, "modifierFlags"; u64];
            match kind {
                KEY_DOWN | KEY_UP => {
                    let down = kind == KEY_DOWN;
                    let key = key_from_code(msg![event, "keyCode"; u16]);
                    if flags & FLAG_COMMAND != 0 {
                        if down && matches!(key, Some(Key::Q | Key::W)) {
                            sink(Event::CloseRequested);
                            return;
                        }
                        // Other shortcuts belong to the system.
                    } else {
                        if !(down && msg![event, "isARepeat"; bool]) {
                            if let Some(key) = key {
                                sink(Event::Key { key, down });
                            }
                        }
                        // Not passed on: a window that handles no text beeps
                        // at every key.
                        return;
                    }
                }
                FLAGS_CHANGED => {
                    let (key, mask) = match msg![event, "keyCode"; u16] {
                        56 | 60 => (Key::Shift, FLAG_SHIFT),
                        59 | 62 => (Key::Control, FLAG_CONTROL),
                        58 | 61 => (Key::Option, FLAG_OPTION),
                        _ => return,
                    };
                    sink(Event::Key { key, down: flags & mask != 0 });
                }
                LEFT_DOWN | RIGHT_DOWN if msg![event, "window"; Id] == self.window.id() => {
                    let at = msg![event, "locationInWindow"; Point];
                    let size = self.size_in_points();
                    let inside = at.x >= 0.0 && at.y >= 0.0 && at.x < size.0 && at.y < size.1;
                    self.drag = inside.then_some(at);
                }
                LEFT_UP | RIGHT_UP => self.drag = None,
                LEFT_DRAGGED | RIGHT_DRAGGED => {
                    if let Some(from) = self.drag {
                        let at = msg![event, "locationInWindow"; Point];
                        self.drag = Some(at);
                        // Cocoa's y axis points up.
                        let (dx, dy) = (at.x - from.x, from.y - at.y);
                        if (dx, dy) != (0.0, 0.0) {
                            sink(Event::Drag { dx, dy });
                        }
                    }
                }
                SCROLL_WHEEL => {
                    let mut dy = msg![event, "scrollingDeltaY"; f64];
                    if !msg![event, "hasPreciseScrollingDeltas"; bool] {
                        dy *= 10.0; // a wheel counts lines
                    }
                    if dy != 0.0 {
                        sink(Event::Scroll { dy });
                    }
                }
                MAGNIFY => sink(Event::Pinch { scale: msg![event, "magnification"; f64] }),
                _ => {}
            }
            // Moving or resizing the window happens inside this call, which
            // then also swallows the release of the button. That leaves
            // `drag` set, which does no harm: the next drag starts with
            // another press, and that sets or clears it.
            msg![self.app, "sendEvent:", event => Id; ()];
        }
    }

    /// Makes the layer's drawable size follow the window; returns it.
    fn fit_layer(&mut self) -> (u32, u32) {
        let _pool = Pool::new();
        // SAFETY: as in `open`; `&mut self` is on the main thread.
        unsafe {
            self.density = if self.high_density { msg![self.window.id(), "backingScaleFactor"; f64] } else { 1.0 };
            let (w, h) = self.size_in_points();
            let drawable = Size { width: Float::round(w * self.density).max(0.0), height: Float::round(h * self.density).max(0.0) };
            let size = (drawable.width as u32, drawable.height as u32);
            if size != self.size && size.0 > 0 && size.1 > 0 {
                msg![self.layer.id(), "setContentsScale:", self.density => f64; ()];
                msg![self.layer.id(), "setDrawableSize:", drawable => Size; ()];
            }
            size
        }
    }

    /// Size of the drawable in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// How many of those pixels there are along a point: 1, or more on a display of high
    /// density, if all of its pixels are drawn ([`WindowConfig::high_density`]).
    pub fn density(&self) -> f64 {
        self.density
    }

    /// Size of the content in points, the unit of [`Event::Drag`].
    pub fn size_in_points(&self) -> (f64, f64) {
        let _pool = Pool::new();
        // SAFETY: as in `open`; `&self` cannot be on another thread.
        let frame = unsafe {
            let view = msg![self.window.id(), "contentView"; Id];
            msg![view, "bounds"; Rect]
        };
        (frame.size.width, frame.size.height)
    }

    /// Whether any of the window can be seen on a screen right now.
    pub fn is_visible(&self) -> bool {
        const VISIBLE: u64 = 1 << 1;
        // SAFETY: as in `size_in_points`.
        unsafe { msg![self.window.id(), "occlusionState"; u64] & VISIBLE != 0 }
    }

    /// How often the screen the window is on can show a new frame, per
    /// second. 60 when it does not say.
    pub fn refresh_rate(&self) -> f64 {
        let _pool = Pool::new();
        // SAFETY: as in `size_in_points`. The screen is null while the window
        // is on none; a message to null returns 0.
        let hz = unsafe {
            let screen = msg![self.window.id(), "screen"; Id];
            msg![screen, "maximumFramesPerSecond"; i64]
        };
        if hz > 0 { hz as f64 } else { 60.0 }
    }

    /// Where the engine presents its frames.
    ///
    /// The layer behind it is kept alive for good (a few hundred bytes per
    /// call), so an engine may outlive the window.
    pub fn surface(&self) -> SurfaceSource {
        let layer = self.layer.leak_reference();
        // SAFETY: `layer` is a `CAMetalLayer` with a reference that is never
        // given back, so it is alive for as long as the process.
        unsafe { SurfaceSource::metal(layer.0) }
    }

    pub fn set_title(&mut self, title: &str) {
        let _pool = Pool::new();
        // SAFETY: as in `size_in_points`.
        unsafe { msg![self.window.id(), "setTitle:", string(title) => Id; ()] }
    }

    /// Resizes the content, in points.
    pub fn set_size(&mut self, width: u32, height: u32) {
        let _pool = Pool::new();
        let size = Size { width: width as f64, height: height as f64 };
        // SAFETY: as in `size_in_points`.
        unsafe { msg![self.window.id(), "setContentSize:", size => Size; ()] }
    }

    // --- Input as if from the user, for tests. It goes through the system's
    // event queue and comes back through `poll`.

    pub fn post_key(&self, key: Key, down: bool) {
        let _pool = Pool::new();
        let kind = if down { KEY_DOWN } else { KEY_UP };
        // SAFETY: as in `size_in_points`; the class method makes an event
        // that belongs to this window.
        unsafe {
            let event = msg![class(c"NSEvent"),
                "keyEventWithType:location:modifierFlags:timestamp:windowNumber:context:characters:charactersIgnoringModifiers:isARepeat:keyCode:",
                kind => u64, Point { x: 0.0, y: 0.0 } => Point, 0 => u64, 0.0 => f64, self.number() => i64, Id::NULL => Id,
                string("") => Id, string("") => Id, false => bool, code_from_key(key) => u16; Id];
            msg![self.app, "postEvent:atStart:", event => Id, false => bool; ()];
        }
    }

    /// Presses the button in the middle, moves the pointer, lets go.
    pub fn post_drag(&self, dx: f64, dy: f64) {
        let _pool = Pool::new();
        let (w, h) = self.size_in_points();
        let from = Point { x: w * 0.5, y: h * 0.5 };
        let to = Point { x: from.x + dx, y: from.y - dy };
        for (kind, at) in [(LEFT_DOWN, from), (LEFT_DRAGGED, to), (LEFT_UP, to)] {
            // SAFETY: as in `post_key`.
            unsafe {
                let event = msg![class(c"NSEvent"),
                    "mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:",
                    kind => u64, at => Point, 0 => u64, 0.0 => f64, self.number() => i64, Id::NULL => Id, 0 => i64, 1 => i64, 1.0 => f32; Id];
                msg![self.app, "postEvent:atStart:", event => Id, false => bool; ()];
            }
        }
    }

    /// As if the close button had been clicked.
    pub fn post_close(&self) {
        let _pool = Pool::new();
        // SAFETY: as in `size_in_points`.
        unsafe { msg![self.window.id(), "performClose:", Id::NULL => Id; ()] }
    }

    fn number(&self) -> i64 {
        // SAFETY: as in `size_in_points`.
        unsafe { msg![self.window.id(), "windowNumber"; i64] }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _pool = Pool::new();
        // SAFETY: as in `size_in_points`. Closing only hides the window
        // (`setReleasedWhenClosed:NO`); `Owned` releases it afterwards.
        unsafe { msg![self.window.id(), "close"; ()] };
    }
}

impl Encode for f32 {
    const CODE: &'static str = "f";
}

/// Virtual key codes (`kVK_*` in Carbon's `Events.h`): the same place on
/// every keyboard, whatever is printed on it.
#[rustfmt::skip]
const KEY_CODES: [(u16, Key); 56] = [
    (0, Key::A), (11, Key::B), (8, Key::C), (2, Key::D), (14, Key::E), (3, Key::F), (5, Key::G), (4, Key::H), (34, Key::I),
    (38, Key::J), (40, Key::K), (37, Key::L), (46, Key::M), (45, Key::N), (31, Key::O), (35, Key::P), (12, Key::Q),
    (15, Key::R), (1, Key::S), (17, Key::T), (32, Key::U), (9, Key::V), (13, Key::W), (7, Key::X), (16, Key::Y), (6, Key::Z),
    (29, Key::Digit0), (18, Key::Digit1), (19, Key::Digit2), (20, Key::Digit3), (21, Key::Digit4), (23, Key::Digit5),
    (22, Key::Digit6), (26, Key::Digit7), (28, Key::Digit8), (25, Key::Digit9),
    (123, Key::Left), (124, Key::Right), (126, Key::Up), (125, Key::Down), (116, Key::PageUp), (121, Key::PageDown),
    (115, Key::Home), (119, Key::End),
    (49, Key::Space), (36, Key::Return), (48, Key::Tab), (51, Key::Backspace), (53, Key::Escape),
    (56, Key::Shift), (59, Key::Control), (58, Key::Option), (43, Key::Comma), (47, Key::Period), (27, Key::Minus), (24, Key::Equal),
];

fn key_from_code(code: u16) -> Option<Key> {
    KEY_CODES.iter().find(|(c, _)| *c == code).map(|(_, k)| *k)
}

fn code_from_key(key: Key) -> u16 {
    KEY_CODES.iter().find(|(_, k)| *k == key).map(|(c, _)| *c).expect("every key has a code")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_stay_on_the_main_thread() {
        // Tests run on other threads, which is what is needed here.
        let config = WindowConfig { title: "test", width: 100, height: 100, high_density: false, take_focus: false };
        assert_eq!(Window::open(&config).err(), Some(WindowError::NotMainThread));
    }

    #[test]
    fn every_key_has_its_own_code() {
        for (i, (code, key)) in KEY_CODES.iter().enumerate() {
            assert_eq!(key_from_code(*code), Some(*key));
            assert_eq!(code_from_key(*key), *code);
            assert!(!KEY_CODES[..i].iter().any(|(c, k)| c == code || k == key), "{key:?} or code {code} is listed twice");
        }
        assert_eq!(key_from_code(200), None);
    }
}
