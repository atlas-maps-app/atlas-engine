//! Test builds have two kinds of window: that of this machine, and Android's on the thread of a
//! program that runs in an activity (`android/stand_in.rs`). A program sees no difference.

use crate::{Event, Key, WindowConfig, WindowError, android, desktop, stays};
use alloc::vec::Vec;
use atlas_gpu::SurfaceSource;
use core::fmt;
use core::time::Duration;

/// How many touch screens a window has at most.
pub const TOUCH_SCREENS: usize = stays::TOUCH_SCREENS + android::TOUCH_SCREENS;

/// See the crate documentation.
#[allow(clippy::large_enum_variant)] // there is one of them
pub enum Window {
    Desktop(desktop::Window),
    Android(android::Window),
}

/// Writes lines to the system's log, where programs have no other place to write to. Returns
/// whether it did.
pub fn log(what: fmt::Arguments<'_>) -> bool {
    android::log(what) || stays::log(what)
}

/// The same of what went wrong.
pub fn log_error(what: fmt::Arguments<'_>) -> bool {
    android::log_error(what) || stays::log_error(what)
}

macro_rules! either {
    ($window:expr, $w:ident => $what:expr) => {
        match $window {
            Window::Desktop($w) => $what,
            Window::Android($w) => $what,
        }
    };
}

impl Window {
    pub fn open(config: &WindowConfig) -> Result<Self, WindowError> {
        if android::is_here() {
            return android::Window::open(config).map(Self::Android);
        }
        desktop::Window::open(config).map(Self::Desktop)
    }
    pub fn poll(&mut self, sink: impl FnMut(Event)) {
        either!(self, w => w.poll(sink));
    }
    pub fn wait(&mut self, at_most: Duration) -> bool {
        either!(self, w => w.wait(at_most))
    }
    pub fn follow_surface<E: fmt::Display>(&mut self, change: impl FnMut(Option<SurfaceSource>) -> Result<(), E>) -> Result<bool, E> {
        either!(self, w => w.follow_surface(change))
    }
    pub fn surface_lost(&mut self, why: fmt::Arguments<'_>) -> bool {
        either!(self, w => w.surface_lost(why))
    }
    pub fn is_handheld(&self) -> bool {
        either!(self, w => w.is_handheld())
    }
    pub fn waits_without_a_limit(&self) -> bool {
        either!(self, w => w.waits_without_a_limit())
    }
    pub fn wants_picture(&mut self) -> bool {
        either!(self, w => w.wants_picture())
    }
    pub fn picture_shown(&mut self) {
        either!(self, w => w.picture_shown());
    }
    pub fn keep_screen_on(&self) {
        either!(self, w => w.keep_screen_on());
    }
    pub fn kept(&self) -> Option<Vec<u8>> {
        either!(self, w => w.kept())
    }
    pub fn keep<const SIZE: usize>(&self, what: &[u8; SIZE]) {
        either!(self, w => w.keep(what));
    }
    pub fn refresh_rate(&self) -> f64 {
        either!(self, w => w.refresh_rate())
    }
    pub fn refresh(&self) -> Option<Duration> {
        either!(self, w => w.refresh())
    }
    pub fn pause(&self, time: Duration) {
        either!(self, w => w.pause(time));
    }
    pub fn size(&self) -> (u32, u32) {
        either!(self, w => w.size())
    }
    pub fn density(&self) -> f64 {
        either!(self, w => w.density())
    }
    pub fn size_in_points(&self) -> (f64, f64) {
        either!(self, w => w.size_in_points())
    }
    pub fn is_visible(&self) -> bool {
        either!(self, w => w.is_visible())
    }
    pub fn surface(&self) -> SurfaceSource {
        either!(self, w => w.surface())
    }
    pub fn set_title(&mut self, title: &str) {
        either!(self, w => w.set_title(title));
    }
    pub fn set_size(&mut self, width: u32, height: u32) {
        either!(self, w => w.set_size(width, height));
    }
    pub fn post_key(&self, key: Key, down: bool) {
        either!(self, w => w.post_key(key, down));
    }
    pub fn post_drag(&self, dx: f64, dy: f64) {
        either!(self, w => w.post_drag(dx, dy));
    }
    pub fn post_close(&self) {
        either!(self, w => w.post_close());
    }
}

#[cfg(feature = "debug")]
impl Window {
    pub fn export(&self, how: crate::debug::Export, about: &str) -> Result<alloc::string::String, alloc::string::String> {
        either!(self, w => w.export(how, about))
    }
    pub fn heat(&self) -> Option<&'static str> {
        either!(self, w => w.heat())
    }
    pub fn let_screen_go_dark(&self) {
        either!(self, w => w.let_screen_go_dark());
    }
    pub fn paint(&mut self, is_new: bool, painter: &mut crate::debug::Painter<'_>) -> Result<bool, alloc::string::String> {
        either!(self, w => w.paint(is_new, painter))
    }
}
