//! The list of stars that Sky Map (Stardroid) is made with: a line of text for each star, and in it six
//! things with commas between them.

use crate::{Refused, Why};
use alloc::vec::Vec;
use atlas_geo::stars::Star;

const HEAD: &[u8] = b"id,ra_deg,dec_deg,magnitude,names,bv\n";
/// No line of a star is longer than that and its end (in the list as it is they have up to 114), and none
/// is shorter than this one.
const LONGEST: usize = 200;
const SHORTEST: usize = "star/a,0.0,0.0,0.0,,\n".len();

/// Reads the stars of the list, in its order.
///
/// Places have five digits after the point there, or two, or one that stands for two: these are known
/// to a hundredth of an hour in right ascension only, which is 9 minutes of arc, and to a hundredth of
/// a degree in declination. What a star is called is checked to be text, and not looked at else.
///
/// Memory is reserved once, less than 2.4 times the size of `file`.
pub fn star_list(file: &[u8]) -> Result<Vec<Star>, Refused> {
    if !file.starts_with(HEAD) {
        return Err(Refused { at: 0, why: Why::Malformed("something else than this list of stars") });
    }
    let mut stars = Vec::with_capacity((file.len() - HEAD.len()) / SHORTEST);
    let mut start = HEAD.len();
    for line in file[HEAD.len()..].split_inclusive(|byte| *byte == b'\n') {
        let refuse = |at: usize, what| Refused { at: start + at, why: Why::Malformed(what) };
        let Some(text) = line.strip_suffix(b"\n") else {
            return Err(Refused { at: file.len(), why: Why::Truncated });
        };
        if text.len() > LONGEST {
            return Err(refuse(LONGEST, "a line that is too long"));
        }
        if let Some(at) = text.iter().position(|byte| !matches!(byte, b' '..=b'~') || *byte == b'"') {
            return Err(refuse(at, "something else than plain text"));
        }
        // Where each of the six begins, and what it is.
        let mut fields = [(0, &text[..0]); 6];
        let mut count = 0;
        let mut at = 0;
        for field in text.split(|byte| *byte == b',') {
            *fields.get_mut(count).ok_or(refuse(at, "more than six things about a star"))? = (at, field);
            count += 1;
            at += field.len() + 1;
        }
        if count < fields.len() {
            return Err(refuse(text.len(), "less than six things about a star"));
        }
        let [(_, id), ascension, declination, magnitude, _, index] = fields;
        if !id.strip_prefix(b"star/").is_some_and(|name| !name.is_empty()) {
            return Err(refuse(0, "something else than a star"));
        }
        // A number between two others, and how many digits it has after its point.
        let number = |(at, text): (usize, &[u8]), least: f64, most: f64| {
            let known = decimal(text).filter(|(number, _)| (least..=most).contains(number));
            known.ok_or(refuse(at, "a number that is none, or that no star has"))
        };
        let (right, _) = number(ascension, 0.0, 360.0)?;
        let (up, digits) = number(declination, -90.0, 90.0)?;
        if !matches!(digits, 1 | 2 | 5) {
            return Err(refuse(declination.0, "a place that is neither known well nor roughly"));
        }
        stars.push(Star {
            place: [right, up],
            rough: digits < 5,
            magnitude: number(magnitude, -2.0, 8.0)?.0,
            index: if index.1.is_empty() { None } else { Some(number(index, -1.0, 9.0)?.0) },
        });
        start += line.len();
    }
    Ok(stars)
}

/// A decimal number: maybe a minus, up to three digits, a point and up to six digits. Then how many these
/// are.
fn decimal(text: &[u8]) -> Option<(f64, usize)> {
    let digits = text.strip_prefix(b"-").unwrap_or(text);
    let point = digits.iter().position(|byte| *byte == b'.')?;
    let (before, after) = (&digits[..point], &digits[point + 1..]);
    let is_number = (1..=3).contains(&before.len()) && (1..=6).contains(&after.len()) && before.iter().chain(after).all(u8::is_ascii_digit);
    let number = core::str::from_utf8(text).ok()?.parse().ok()?;
    is_number.then_some((number, after.len()))
}
