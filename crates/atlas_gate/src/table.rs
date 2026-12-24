//! Columns out of a dBASE table (the `.dbf` that comes with a shapefile), which says what each
//! of its shapes is.

use crate::reader::Reader;
use crate::{Refused, Why};
use alloc::vec::Vec;

/// What a row has in the columns that were asked for, in the order in which they were.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row<'a, const T: usize, const N: usize> {
    /// Without what fills them up.
    pub texts: [&'a str; T],
    /// `None` if there is nothing, or if the number was too long for its column.
    pub numbers: [Option<f64>; N],
}

// How many bytes they take up.
const HEADER: usize = 32;
const FIELD: usize = 32;

/// Reads columns of a table by their names: `texts` that are UTF-8 without any control
/// characters, and `numbers` in decimals. There is one row for each shape, in the same order.
///
/// Of the other columns only the names and widths are looked at.
///
/// Memory is reserved once, for as many rows as there are: less than 16 times the size of `file`,
/// which takes columns of a single character.
pub fn table<'a, const T: usize, const N: usize>(
    file: &'a [u8],
    texts: [&str; T],
    numbers: [&str; N],
) -> Result<Vec<Row<'a, T, N>>, Refused> {
    rows(file, texts, numbers, false).map(|(rows, _)| rows)
}

/// The same of a table in which somebody has typed a line break behind a text. It is left out, one for
/// a text, with the spaces before it. The second result is how often that was.
pub fn table_without_breaks<'a, const T: usize, const N: usize>(
    file: &'a [u8],
    texts: [&str; T],
    numbers: [&str; N],
) -> Result<(Vec<Row<'a, T, N>>, usize), Refused> {
    rows(file, texts, numbers, true)
}

/// With how many line breaks were left out.
type Rows<'a, const T: usize, const N: usize> = (Vec<Row<'a, T, N>>, usize);

fn rows<'a, const T: usize, const N: usize>(
    file: &'a [u8],
    texts: [&str; T],
    numbers: [&str; N],
    without_breaks: bool,
) -> Result<Rows<'a, T, N>, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let mut r = Reader { input: file, at: 0, short: Why::Truncated };
    if r.bytes(1)? != [3] {
        return refuse(0, Why::Unsupported("another table than one of dBASE III without notes"));
    }
    // The day of its last change.
    r.bytes(3)?;
    let (rows, begin, length) = (r.u32()?, usize::from(r.u16()?), usize::from(r.u16()?));
    if r.bytes(HEADER - 12)?.iter().any(|byte| *byte != 0) {
        return refuse(12, Why::Unsupported("a table that says more about itself"));
    }
    if begin < HEADER + FIELD + 1 || (begin - HEADER) % FIELD != 1 {
        return refuse(8, Why::Malformed("a beginning of a size that it cannot have"));
    }
    // Where in a row each column begins, and how long it is.
    let (mut text_at, mut number_at) = ([None; T], [None; N]);
    let mut at = 1;
    while r.at + 1 < begin {
        let start = r.at;
        let name = r.bytes(11)?;
        let kind = r.bytes(1)?[0];
        // Where the program that wrote it had it in its memory.
        r.bytes(4)?;
        let long = usize::from(r.bytes(1)?[0]);
        // How many decimals, and what only databases need.
        r.bytes(15)?;
        let end = name.iter().position(|byte| *byte == 0).unwrap_or(name.len());
        let (name, rest) = name.split_at(end);
        if name.is_empty() || name.iter().any(|byte| !byte.is_ascii_graphic()) || rest.iter().any(|byte| *byte != 0) {
            return refuse(start, Why::Malformed("a column without a proper name"));
        }
        if long == 0 {
            return refuse(start + 16, Why::Malformed("a column without a width"));
        }
        let place = Some((at, long));
        let put = |wanted: &[&str], places: &mut [Option<(usize, usize)>], right: bool| {
            for (_, there) in wanted.iter().zip(places).filter(|(wanted, _)| wanted.as_bytes() == name) {
                if !right {
                    return Err(Refused { at: start + 11, why: Why::Unsupported("a column of another kind than it should be") });
                }
                if there.is_some() {
                    return Err(Refused { at: start, why: Why::Malformed("a column that is there twice") });
                }
                *there = place;
            }
            Ok(())
        };
        put(&texts, &mut text_at, kind == b'C')?;
        put(&numbers, &mut number_at, kind == b'N')?;
        at += long;
    }
    if r.bytes(1)? != [13] {
        return refuse(begin - 1, Why::Malformed("columns without an end"));
    }
    if at != length {
        return refuse(10, Why::Malformed("a size that contradicts itself"));
    }
    if text_at.contains(&None) || number_at.contains(&None) {
        return refuse(begin, Why::Missing);
    }
    let end = begin as u64 + u64::from(rows) * length as u64;
    if end > file.len() as u64 {
        return refuse(file.len(), Why::Truncated);
    }
    // One byte more marks the end, if whoever wrote it cared.
    if !matches!(&file[end as usize..], [] | [26]) {
        return refuse(end as usize, Why::Malformed("more after the end"));
    }
    let mut out = Vec::with_capacity(rows as usize);
    let mut breaks = 0;
    for row in file[begin..end as usize].chunks_exact(length) {
        let start = begin + out.len() * length;
        match row[0] {
            b' ' => {}
            b'*' => return refuse(start, Why::Unsupported("a row that was deleted")),
            _ => return refuse(start, Why::Malformed("a row that is neither there nor deleted")),
        }
        let mut found = Row { texts: [""; T], numbers: [None; N] };
        let text = |(at, long): (usize, usize), without_break: bool| {
            let text = core::str::from_utf8(&row[at..at + long]).ok()?.trim_end_matches([' ', '\0']).trim_start_matches(' ');
            let text = if without_break { text.strip_suffix('\n').map_or(text, |text| text.trim_end_matches(' ')) } else { text };
            (!text.contains(char::is_control)).then_some(text)
        };
        for (to, place) in found.texts.iter_mut().zip(text_at.into_iter().flatten()) {
            *to = text(place, without_breaks).ok_or(Refused { at: start + place.0, why: Why::Malformed("a text that is none") })?;
            breaks += usize::from(row[place.0..place.0 + place.1].contains(&b'\n'));
        }
        for (to, place) in found.numbers.iter_mut().zip(number_at.into_iter().flatten()) {
            let number = text(place, false).and_then(number);
            *to = number.ok_or(Refused { at: start + place.0, why: Why::Malformed("a number that is none") })?;
        }
        out.push(found);
    }
    Ok((out, breaks))
}

/// `Some(None)` for no number, `None` for something else.
fn number(text: &str) -> Option<Option<f64>> {
    // A number that was too long is written like this.
    if text.bytes().all(|byte| byte == b'*') {
        return Some(None);
    }
    // (And not infinite, nor with an exponent.)
    let decimal = text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'.' | b'-'));
    if decimal { text.parse().ok().map(Some) } else { None }
}
