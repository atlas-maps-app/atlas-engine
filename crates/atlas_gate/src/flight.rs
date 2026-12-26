//! Where a flight has come to: what the program leaves with the system of a phone, which may end it
//! at any time, and gets back from there when it goes on. [`Flight::bytes`] writes it.
//!
//! ```text
//! "FLIGHT\0", 2 (the version)       8 bytes
//! where the camera is               3 f64: metres from the middle of the Earth
//! how it is turned                  4 f64: a unit quaternion
//! how far the time was moved        f64: seconds
//! what the exposure is fixed to     f32: 0 if it follows the light
//! the parts that are on             u32: a bit each
//! the tier that it is fixed to      u32: one more than that, 0 if it chooses by itself
//! the parts that there were         u32: a bit each
//! ```
//!
//! A program with other parts begins at its start. For it may be a newer one that has been installed over the one that
//! wrote this: a part that is new would be off then, and nobody has switched it off. (Version 1 did not say which there were.)

use crate::reader::Reader;
use crate::{Refused, Why};
use atlas_geo::ecef_to_geodetic;
use atlas_math::{DQuat, DVec3};
use core::ops::RangeInclusive;

/// Where a flight has come to, and what was changed on the way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    /// Where the camera is, in metres from the middle of the Earth.
    pub pos: DVec3,
    /// How it is turned.
    pub orient: DQuat,
    /// How far the time was moved from what the clock says, in seconds.
    pub moved: f64,
    /// What the exposure is fixed to. If to nothing, it follows the light.
    pub exposure: Option<f32>,
    /// The parts that are on, a bit each.
    pub parts: u32,
    /// The tier that it is fixed to. If to none, it chooses by itself.
    pub tier: Option<u8>,
}

/// How many bytes a flight takes.
pub const FLIGHT: usize = 88;

const MARK: [u8; 8] = *b"FLIGHT\0\x02";
/// What the options of the program allow, and for the height a metre more: it is worked out here, and
/// not to the last bit.
const HEIGHTS: RangeInclusive<f64> = -10_001.0..=1.000_000_001e9;
const MOVED: RangeInclusive<f64> = -1.0e11..=1.0e11;
const EXPOSURES: RangeInclusive<f32> = 1.0e-6..=1.0e9;
/// The square of the length of a direction. What the camera makes of one is exact to 1e-14. So there is
/// nothing to put right in one that is let in, and it stays what it was to the last bit.
const UNIT: RangeInclusive<f64> = 0.999_999_999_999..=1.000_000_000_001;

impl Flight {
    /// `parts` are those that there are in this program, a bit each.
    pub fn bytes(&self, parts: u32) -> [u8; FLIGHT] {
        let mut out = [0; FLIGHT];
        let (DVec3 { x, y, z }, turn) = (self.pos, self.orient);
        let long = [x, y, z, turn.x, turn.y, turn.z, turn.w, self.moved];
        let short = [self.exposure.map_or(0, f32::to_bits), self.parts, self.tier.map_or(0, |tier| u32::from(tier) + 1), parts];
        out[..8].copy_from_slice(&MARK);
        for (to, number) in out[8..72].chunks_exact_mut(8).zip(long) {
            to.copy_from_slice(&number.to_le_bytes());
        }
        for (to, number) in out[72..].chunks_exact_mut(4).zip(short) {
            to.copy_from_slice(&number.to_le_bytes());
        }
        out
    }
}

/// Reads a flight. `parts` are those that there are, a bit each, and `tiers` is how many.
///
/// What comes out is a view that somebody can have come to, and there is one way only to write each.
pub fn flight(bytes: &[u8], parts: u32, tiers: u8) -> Result<Flight, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let mut r = Reader { input: bytes, at: 0, short: Why::Truncated };
    if r.bytes(7)? != &MARK[..7] {
        return refuse(0, Why::Malformed("something else than a flight"));
    }
    if r.bytes(1)? != &MARK[7..] {
        return refuse(7, Why::Unsupported("another version than 2"));
    }
    let pos = DVec3::new(r.f64()?, r.f64()?, r.f64()?);
    if !(pos.is_finite() && HEIGHTS.contains(&ecef_to_geodetic(pos).height)) {
        return refuse(8, Why::Malformed("a place that nobody flies to"));
    }
    let orient = DQuat { x: r.f64()?, y: r.f64()?, z: r.f64()?, w: r.f64()? };
    let square = orient.x * orient.x + orient.y * orient.y + orient.z * orient.z + orient.w * orient.w;
    if !UNIT.contains(&square) {
        return refuse(32, Why::Malformed("a direction that is none"));
    }
    let moved = r.f64()?;
    if !MOVED.contains(&moved) {
        return refuse(64, Why::Malformed("a time that is too far away"));
    }
    let exposure = r.u32()?;
    let exposure = (exposure != 0).then_some(f32::from_bits(exposure));
    if exposure.is_some_and(|exposure| !EXPOSURES.contains(&exposure)) {
        return refuse(72, Why::Malformed("an exposure that shows nothing"));
    }
    let on = r.u32()?;
    if on & !parts != 0 {
        return refuse(76, Why::Unsupported("a part that there is not"));
    }
    let tier = r.u32()?;
    if tier > u32::from(tiers) {
        return refuse(80, Why::Unsupported("a tier that there is not"));
    }
    if r.u32()? != parts {
        return refuse(84, Why::Unsupported("the parts of another program"));
    }
    if r.at != bytes.len() {
        return refuse(r.at, Why::Malformed("more after the end"));
    }
    Ok(Flight { pos, orient, moved, exposure, parts: on, tier: tier.checked_sub(1).map(|tier| tier as u8) })
}
