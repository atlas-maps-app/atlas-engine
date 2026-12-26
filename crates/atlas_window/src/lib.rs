//! A window to fly in: opens it, reports input, and hands its surface to the
//! engine. Nothing here knows what is drawn.
//!
//! One module per platform, all with the same [`Window`]: `macos` for Apple silicon, through the
//! Objective-C runtime, and `android` for a `NativeActivity`, through the NDK; both without any
//! library that does not come with the system. Elsewhere [`Window::open`] says that there is
//! none.
//!
//! The interface is safe. What makes that true, on macOS:
//! - A [`Window`] can be created on the main thread only and cannot leave it.
//! - [`Window::surface`] keeps the native layer alive for good, so the engine
//!   may outlive the window.
//! - In debug builds every message sent to a system object is first compared
//!   with the type the system declares for it (`macos/objc.rs`).
//!
//! And on Android:
//! - A [`Window`] can be created on the thread that the activity's program runs on only
//!   (`android::start`), once, and cannot leave it.
//! - What it draws into may be taken away at any time. The system is kept waiting until the
//!   program has let go of it ([`Window::follow_surface`]), and the native window stays in memory
//!   until the program's thread has ended.
//! - Every function, structure and constant of the NDK has been compared with the C headers
//!   (`ndk.rs`).
#![cfg_attr(not(test), no_std)]

extern crate alloc;
// Tests only.
#[cfg(feature = "stand-in")]
extern crate std;

use core::fmt;

#[cfg(all(target_os = "android", not(feature = "abi-table")))]
mod ndk;
#[cfg(feature = "abi-table")]
pub mod ndk;

#[cfg(any(target_os = "android", feature = "stand-in"))]
pub mod android;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod macos;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use macos as desktop;

#[cfg(not(any(target_os = "android", all(target_os = "macos", target_arch = "aarch64"))))]
mod unsupported;
#[cfg(not(any(target_os = "android", all(target_os = "macos", target_arch = "aarch64"))))]
use unsupported as desktop;

#[cfg(not(any(target_os = "android", feature = "stand-in")))]
mod files;
/// What a window on a desk has no need of.
#[cfg(not(target_os = "android"))]
mod stays;

#[cfg(not(any(target_os = "android", feature = "stand-in")))]
pub use desktop::Window;
#[cfg(not(any(target_os = "android", feature = "stand-in")))]
pub use files::Shipped;
#[cfg(not(any(target_os = "android", feature = "stand-in")))]
pub use stays::{TOUCH_SCREENS, log, log_error};

#[cfg(target_os = "android")]
pub use android::{Shipped, TOUCH_SCREENS, Window, log, log_error};

#[cfg(all(feature = "internet", any(target_os = "android", feature = "stand-in")))]
pub use android::{OnShow, folder, java, on_show};
#[cfg(all(feature = "internet", not(any(target_os = "android", feature = "stand-in"))))]
pub use stays::{OnShow, folder, java, on_show};

#[cfg(feature = "debug")]
pub mod debug;

/// Test builds have both.
#[cfg(feature = "stand-in")]
mod either;
#[cfg(feature = "stand-in")]
pub use android::Shipped;
#[cfg(feature = "stand-in")]
pub use either::{TOUCH_SCREENS, Window, log, log_error};

/// How to open a [`Window`].
#[derive(Clone, Copy, Debug)]
pub struct WindowConfig<'a> {
    pub title: &'a str,
    /// Size of the content in points (a point is one or more pixels).
    pub width: u32,
    pub height: u32,
    /// Draw every pixel of a high-density display, and not one per point. (On a desk. On a phone every pixel is drawn in any case.)
    pub high_density: bool,
    /// Come to the front and take the keyboard. Off for tests, which should
    /// not interrupt whoever is using the machine.
    pub take_focus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowError {
    /// There is no window code for this platform yet.
    Unsupported,
    /// Windows can only be used on the main thread.
    NotMainThread,
    /// The system refused, for example because nobody is logged in at the
    /// screen. Names the step.
    System(&'static str),
}

impl fmt::Display for WindowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => write!(f, "windows are not supported on this platform yet"),
            Self::NotMainThread => write!(f, "a window can only be opened on the main thread"),
            Self::System(step) => write!(f, "the system refused to open a window ({step})"),
        }
    }
}

impl core::error::Error for WindowError {}

/// A physical key, named after what a US keyboard prints on it. Its place
/// matters, not its letter: `W` is above `S` on every layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[rustfmt::skip]
pub enum Key {
    A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    Left, Right, Up, Down, PageUp, PageDown, Home, End,
    Space, Return, Tab, Backspace, Escape, Shift, Control, Option, Comma, Period, Minus, Equal,
}

/// A finger on a touch screen, at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// Which one. It keeps its number for as long as it is down.
    pub finger: u32,
    pub phase: Phase,
    /// Where: points to the right and down from the upper left corner of the window.
    pub x: f64,
    pub y: f64,
    /// When: seconds, on a clock that has nothing to do with the time of day.
    pub time: f64,
}

/// What a finger does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// It touches the screen from now on.
    Down,
    /// It is somewhere else than it was.
    Moved,
    /// It has left the screen.
    Up,
    /// The system has taken it for something of its own. What it did last was not meant.
    Cancelled,
}

/// A [`Touch`], where there are touch screens. Elsewhere there is no value of this type, and so
/// what deals with it is not in the program there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touched(Here);

#[cfg(any(target_os = "android", feature = "stand-in"))]
type Here = Touch;
#[cfg(not(any(target_os = "android", feature = "stand-in")))]
type Here = core::convert::Infallible;

impl Touched {
    #[inline]
    pub fn touch(self) -> Touch {
        #[cfg(any(target_os = "android", feature = "stand-in"))]
        return self.0;
        #[cfg(not(any(target_os = "android", feature = "stand-in")))]
        match self.0 {}
    }
}

/// What happened to a window since it was last polled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A key went down or up. Holding it does not repeat.
    Key { key: Key, down: bool },
    /// The pointer moved while a button was held down inside the window:
    /// points to the right and downwards.
    Drag { dx: f64, dy: f64 },
    /// Wheel or two fingers, in points: positive scrolls towards what is above.
    Scroll { dy: f64 },
    /// Two fingers moved apart (+) or together (-), as a fraction.
    Pinch { scale: f64 },
    /// A finger on the screen itself.
    Touch(Touched),
    /// The keyboard went to another window: no key counts as held any more.
    FocusLost,
    /// The drawable size changed, in pixels. Zero while there is nothing to
    /// draw on.
    Resized { width: u32, height: u32 },
    /// The user wants the window gone (its close button, or Command-W or -Q).
    CloseRequested,
}
