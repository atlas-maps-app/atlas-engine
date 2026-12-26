//! The connection, as the system makes it: **the one place in the program from which something is sent to somebody.** What
//! that is stands in `crates/atlas_gate/src/ask.rs`, and an [`Ask`] cannot say anything else.

use crate::{Nothing, Wire};
use atlas_gate::ask::Ask;

/// Whether the program has a connection that it can use: on a Mac, and on a phone in the package that may use the internet.
pub const CONNECTS: bool = cfg!(any(target_os = "macos", feature = "internet"));
#[cfg(any(not(target_os = "macos"), feature = "internet"))]
const NONE: Nothing = Nothing::Unsent("this system has no connection yet");

/// A connection by HTTPS, a new one for each question. With the feature `internet` it is Java's, as on a phone, or there is none. (A Mac has
/// one of its own. But the phones that are played in tests run on a Mac, and one that has lost its Java would ask the real server by it.)
#[derive(Default)]
pub struct Https {
    /// The Java of a phone, which is who makes it there.
    #[cfg(feature = "internet")]
    pub java: Option<atlas_sys::java::Machine>,
    /// Whether anybody may be asked now, from whoever knows when that is not so.
    #[cfg(feature = "internet")]
    pub is_open: Option<alloc::boxed::Box<dyn Fn() -> bool + Send>>,
}

#[cfg(any(target_os = "macos", feature = "internet"))]
impl Wire for Https {
    fn carry(&mut self, ask: Ask, room: &mut [u8], seconds: u32, wanted: &dyn Fn() -> bool) -> Result<usize, Nothing> {
        let limit = core::time::Duration::from_secs(seconds.into());
        let nothing = |why| match why {
            atlas_sys::NoAnswer::Unsent(why) => Nothing::Unsent(why),
            atlas_sys::NoAnswer::Unanswered(why) => Nothing::Unanswered(why),
        };
        #[cfg(feature = "internet")]
        if let Some(java) = self.java {
            let me = crate::THREAD;
            return atlas_sys::java::https(java, me, ask.source().about().host, ask.text().as_bytes(), room, limit, wanted)
                .map_err(nothing);
        }
        #[cfg(all(target_os = "macos", not(feature = "internet")))]
        return atlas_sys::https(ask.source().about().host, ask.text().as_bytes(), room, limit, wanted).map_err(nothing);
        #[cfg(any(not(target_os = "macos"), feature = "internet"))]
        Err(NONE)
    }

    #[cfg(feature = "internet")]
    fn is_open(&self) -> bool {
        self.is_open.as_ref().is_none_or(|is_open| is_open())
    }
}

#[cfg(not(any(target_os = "macos", feature = "internet")))]
impl Wire for Https {
    fn carry(&mut self, _: Ask, _: &mut [u8], _: u32, _: &dyn Fn() -> bool) -> Result<usize, Nothing> {
        Err(NONE)
    }
}
