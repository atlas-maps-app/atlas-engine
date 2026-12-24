//! Stars, in the engine's own file format. `assembler/src/file.rs` writes it.
//!
//! ```text
//! file    "STARS", 0, 0, 1 (the version)    8 bytes
//!         how many                          u32
//!         every star, the brightest first   u64 each
//!         CRC-32 of all bytes before        u32
//! star    from the lowest bit on
//!         22 bits   right ascension by the Earth's equator of the year 2000, in 2^22ths of a turn
//!         21 bits   declination, from the south pole on, in 2^21ths of half a turn
//!         10 bits   magnitude, from -2 on, in hundredths
//!          5 bits   red, in 6 hundredths of what is in as much sunlight, from 52 hundredths on
//!          6 bits   blue, in 4 hundredths
//! ```
//!
//! Numbers have their lowest byte first. There is as much green as makes a star as bright as its
//! magnitude says. So whatever the bits are, they are a star. Whether all of them are a sky is looked
//! at: how much light they have together, and how many are in one place.

use crate::reader::Reader;
use crate::{Refused, Why, sums};
use atlas_geo::planets::{Light, light_of};
use atlas_geo::stars::{Stars, toward};

/// How many bytes a star takes here, and in memory.
const STAR: usize = 8;
const IN_MEMORY: usize = 16;
/// All together have no more light than this, as a part of the sun's: twice as much as those that eyes can see. And in
/// one place, a tenth in each direction if the sky is a ball of radius 1, there are no more than three times as many as
/// anywhere among those. What is brighter than white has a glare around it, and a file could ask for so many of these in
/// one place that they fill the picture thousands of times (docs/parts/stars.md).
const ALL_LIGHT: f64 = 3.52e-9;
const IN_ONE_PLACE: u8 = 64;

/// Reads stars.
///
/// `limit` is the most memory that they may take. Not more is reserved.
pub fn stars(file: &[u8], limit: usize) -> Result<Stars, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let mut r = Reader { input: file, at: 0, short: Why::Truncated };
    if r.bytes(7)? != b"STARS\0\0" {
        return refuse(0, Why::Malformed("something else than stars"));
    }
    if r.bytes(1)? != [1] {
        return refuse(7, Why::Unsupported("another version than 1"));
    }
    let count = r.u32()? as usize;
    if count > limit / IN_MEMORY {
        return refuse(8, Why::TooLarge);
    }
    let begin = r.at;
    let lights = r.bytes(STAR * count)?.chunks_exact(STAR).map(|star| light(star.try_into().unwrap_or_default()));
    let stars = Stars::new(lights).map_err(|(n, why)| Refused { at: begin + STAR * n, why: Why::Malformed(why) })?;
    let end = r.at;
    if r.u32()? != sums::crc32(&file[..end]) {
        return refuse(end, Why::Damaged);
    }
    if r.at != file.len() {
        return refuse(r.at, Why::Malformed("more after the end"));
    }
    let (mut all, mut places) = (0.0, [0u8; 21 * 21 * 21]);
    for n in 0..stars.count() {
        let Light { direction, light, .. } = stars.light(n);
        let [x, y, z] = [direction.x, direction.y, direction.z].map(|at| (10.0 * at + 10.0) as usize);
        let there = &mut places[x + 21 * (y + 21 * z)];
        *there += 1;
        all += light;
        if all > ALL_LIGHT || *there > IN_ONE_PLACE {
            return refuse(begin + STAR * n, Why::Malformed("more light, or more stars in one place, than a sky has"));
        }
    }
    Ok(stars)
}

fn light(star: [u8; STAR]) -> Light {
    let mut rest = u64::from_le_bytes(star);
    let mut next = |bits: u32| {
        let number = rest & ((1 << bits) - 1);
        rest >>= bits;
        number as u32
    };
    let (ascension, declination, magnitude) = (next(22), next(21), next(10));
    let (red, blue) = (52 + 6 * next(5), 4 * next(6));
    // By how bright each of the three is to eyes. (No red and no blue there may be leave less than 40.)
    let green = (1_000_000 - 2126 * red - 722 * blue) / 7152;
    Light {
        direction: toward([f64::from(ascension) * (360.0 / 4_194_304.0), f64::from(declination) * (180.0 / 2_097_152.0) - 90.0]),
        light: light_of(0.01 * f64::from(magnitude) - 2.0),
        color: [red as u8, green as u8, blue as u8],
    }
}
