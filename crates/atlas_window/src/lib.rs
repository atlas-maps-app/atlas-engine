//! A window to fly in: opens it, reports input, and hands its surface to the
//! engine. Nothing here knows what is drawn.
//!
//! One module per platform, all with the same [`Window`]. Only macOS on Apple
//! silicon exists so far (`macos`, through the Objective-C runtime, without
//! any library that does not come with the system); elsewhere
//! [`Window::open`] says so.
//!
//! The interface is safe. What makes that true, on macOS:
//! - A [`Window`] can be created on the main thread only and cannot leave it.
//! - [`Window::surface`] keeps the native layer alive for good, so the engine
//!   may outlive the window.
//! - In debug builds every message sent to a system object is first compared
//!   with the type the system declares for it (`macos/objc.rs`).
#![cfg_attr(not(test), no_std)]

extern crate alloc;

use core::fmt;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod macos;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use macos::Window;

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
mod unsupported;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub use unsupported::Window;

/// How to open a [`Window`].
#[derive(Clone, Copy, Debug)]
pub struct WindowConfig<'a> {
    pub title: &'a str,
    /// Size of the content in points (a point is one or more pixels).
    pub width: u32,
    pub height: u32,
    /// Draw every pixel of a high-density display, not one per point.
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
    /// The keyboard went to another window: no key counts as held any more.
    FocusLost,
    /// The drawable size changed, in pixels. Zero while there is nothing to
    /// draw on.
    Resized { width: u32, height: u32 },
    /// The user wants the window gone (its close button, or Command-W or -Q).
    CloseRequested,
}
