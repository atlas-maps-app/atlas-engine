//! The connection, as the system makes it: **the one place in the program from which something is sent to somebody.** What
//! that is stands in `crates/atlas_gate/src/ask.rs`, and an [`Ask`] cannot say anything else.

use crate::{Nothing, Wire};
use atlas_gate::ask::Ask;

/// Whether this system has a connection that the program can use. So far only a Mac has.
pub const CONNECTS: bool = cfg!(target_os = "macos");

/// A connection by HTTPS, a new one for each question.
pub struct Https;

#[cfg(target_os = "macos")]
impl Wire for Https {
    fn carry(&mut self, ask: Ask, room: &mut [u8], seconds: u32, wanted: &dyn Fn() -> bool) -> Result<usize, Nothing> {
        let limit = core::time::Duration::from_secs(seconds.into());
        atlas_sys::https(ask.source().about().host, ask.text().as_bytes(), room, limit, wanted).map_err(|why| match why {
            atlas_sys::NoAnswer::Unsent(why) => Nothing::Unsent(why),
            atlas_sys::NoAnswer::Unanswered(why) => Nothing::Unanswered(why),
        })
    }
}

#[cfg(not(target_os = "macos"))]
impl Wire for Https {
    fn carry(&mut self, _: Ask, _: &mut [u8], _: u32, _: &dyn Fn() -> bool) -> Result<usize, Nothing> {
        Err(Nothing::Unsent("this system has no connection yet"))
    }
}
