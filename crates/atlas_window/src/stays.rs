//! What a window answers that is there until the program closes it, as on a desk. All of this is
//! known when the program is built, so nothing of it is left in there.

use crate::desktop::Window;
use alloc::vec::Vec;
use atlas_gpu::SurfaceSource;
use core::fmt;
use core::time::Duration;

/// How many touch screens a window has at most.
pub const TOUCH_SCREENS: usize = 0;

/// Writes a line to the system's log, where programs have no other place to write to. Returns
/// whether it did.
#[inline(always)]
pub fn log(_: fmt::Arguments<'_>) -> bool {
    false
}

/// The same of what went wrong.
#[inline(always)]
pub fn log_error(_: fmt::Arguments<'_>) -> bool {
    false
}

/// The Java of this process, where there is one before the program. Here there is none.
#[cfg(all(feature = "internet", not(feature = "stand-in")))]
#[inline(always)]
pub fn java() -> Option<atlas_sys::java::Machine> {
    None
}

/// The folder for what the program knows of this phone alone. This is none.
#[cfg(all(feature = "internet", not(feature = "stand-in")))]
#[inline(always)]
pub fn folder() -> Option<atlas_sys::Path> {
    None
}

/// Whether the program is on show, where the system ends one that is not.
#[cfg(all(feature = "internet", not(feature = "stand-in")))]
pub struct OnShow(core::convert::Infallible);

#[cfg(all(feature = "internet", not(feature = "stand-in")))]
impl OnShow {
    pub fn is(&self) -> bool {
        match self.0 {}
    }
}

/// Nobody has to know that here.
#[cfg(all(feature = "internet", not(feature = "stand-in")))]
#[inline(always)]
pub fn on_show() -> Option<OnShow> {
    None
}

impl Window {
    /// Has `change` follow what there is to draw into: `None`, let go of it; `Some`, take this.
    /// Returns whether there is anything. Here it never changes.
    #[inline(always)]
    pub fn follow_surface<E: fmt::Display>(&mut self, _change: impl FnMut(Option<SurfaceSource>) -> Result<(), E>) -> Result<bool, E> {
        Ok(true)
    }

    /// The surface was lost while it was drawn into, and has been given up. Returns whether there will
    /// be another one.
    #[inline(always)]
    pub fn surface_lost(&mut self, _why: fmt::Arguments<'_>) -> bool {
        false
    }

    /// Whether this is a device that people hold in their hands, and turn around.
    #[inline(always)]
    pub fn is_handheld(&self) -> bool {
        false
    }

    /// Whether the system waits for an image of the display as long as it takes, whatever it was told, and
    /// complains.
    #[inline(always)]
    pub fn waits_without_a_limit(&self) -> bool {
        false
    }

    /// How long the display shows a picture at the least, if the system tells of every change. It does not.
    #[inline(always)]
    pub fn refresh(&self) -> Option<Duration> {
        None
    }

    /// Does nothing for so long. Nobody asks for it here.
    #[inline(always)]
    pub fn pause(&self, _: Duration) {}

    /// Whether the system waits for a picture, also for one that it has had already.
    #[inline(always)]
    pub fn wants_picture(&mut self) -> bool {
        false
    }

    /// The picture that was begun after the last [`wants_picture`](Self::wants_picture) is on show.
    #[inline(always)]
    pub fn picture_shown(&mut self) {}

    /// Has the screen stay on although nobody does anything. Nothing here asks for that.
    #[inline(always)]
    pub fn keep_screen_on(&self) {}

    /// What the program has [kept](Self::keep) when the system ended it. Here nobody but people do.
    #[inline(always)]
    pub fn kept(&self) -> Option<Vec<u8>> {
        None
    }

    /// Keeps this for the next time.
    #[inline(always)]
    pub fn keep<const SIZE: usize>(&self, _what: &[u8; SIZE]) {}
}

#[cfg(feature = "debug")]
impl Window {
    /// All that was collected, in a file. Here nothing is: a program on a desk writes to its terminal.
    pub fn export(&self, _: crate::debug::Export, _: &str) -> Result<alloc::string::String, alloc::string::String> {
        Err("the log is in the terminal".into())
    }

    /// How hot the machine says it is. It is not asked.
    pub fn heat(&self) -> Option<&'static str> {
        None
    }

    /// Takes [`keep_screen_on`](Self::keep_screen_on) back.
    pub fn let_screen_go_dark(&self) {}

    /// A picture that is painted by hand. Nobody needs one here.
    pub fn paint(&mut self, _: bool, _: &mut crate::debug::Painter<'_>) -> Result<bool, alloc::string::String> {
        Ok(false)
    }
}
