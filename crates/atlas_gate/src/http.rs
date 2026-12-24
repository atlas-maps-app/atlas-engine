//! What a server sends back: HTTP/1.1 ([RFC 9112](https://www.rfc-editor.org/rfc/rfc9112.html)), as far as
//! somebody needs it who asks one question over a connection and wants all of the answer.
//!
//! The RFC tells how to be lenient. Here nothing is mended: two programs that mend differently see
//! different answers. What is behind the answer, or missing from it, is an error.

use crate::{Refused, Why};
use core::ops::Range;

/// The most bytes that may come before the content, with all that a server says before it answers.
pub const HTTP_HEAD: usize = 8192;

/// What a server has answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    /// 200 if it is what was asked for, and nothing else is as good: 301 is that it is somewhere else,
    /// 404 that it is nowhere, 429 that somebody asks too often.
    pub status: u16,
    /// For how many seconds the server does not want to be asked again, if it says so. The most that there
    /// are if it says that in another way: a date would need two clocks that are right.
    pub pause: Option<u32>,
    /// How many bytes of content there are. (None are looked at but for 200.)
    pub length: usize,
}

/// Reads all that has come over a connection until the server closed it. The content of a 200 is put
/// together at the beginning of `received`, `length` bytes of it, and no more than `most`.
///
/// It is content as it is: whoever wants it packed has to ask for that, and nobody does.
pub fn http(received: &mut [u8], most: usize) -> Result<Answer, Refused> {
    let mut at = 0;
    // A server may say something before it answers: that it goes on, or what will be needed later. Whoever
    // reads has to know that (RFC 9110, 15.2). 101 is no such thing, but the end of HTTP.
    loop {
        let head = head(received, &mut at)?;
        if !matches!(head.status, 100 | 102..200) {
            return content(received, at, most, head);
        }
    }
}

/// What stands before the content.
struct Head {
    status: u16,
    length: Option<usize>,
    in_pieces: bool,
    pause: Option<u32>,
}

/// Reads the lines up to the empty one.
fn head(received: &[u8], at: &mut usize) -> Result<Head, Refused> {
    let begin = *at;
    let first = line(received, at)?;
    let status = status(&received[first]).ok_or(Refused { at: begin, why: Why::Malformed("something else than an answer of a server") })?;
    let mut head = Head { status, length: None, in_pieces: false, pause: None };
    loop {
        let begin = *at;
        let this = line(received, at)?;
        if this.is_empty() {
            return Ok(head);
        }
        let refuse = |why: Why| Err(Refused { at: begin, why });
        let this = &received[this];
        let colon = this.iter().position(|byte| *byte == b':').unwrap_or(0);
        let (name, value) = (&this[..colon], this[colon..].get(1..).unwrap_or_default().trim_ascii());
        // (Nor may there be a space before the colon, or before the name: that was once a line that goes on.)
        if name.is_empty() || !name.iter().all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(byte)) {
            return refuse(Why::Malformed("a line without a name"));
        }
        let is = |known: &str| same(name, known.as_bytes());
        if is("content-length") {
            if head.length.is_some() {
                return refuse(Why::Malformed("a length that is there twice"));
            }
            head.length = Some(number(value, 10).ok_or(Refused { at: begin, why: Why::Malformed("a length that is none") })?);
        } else if is("transfer-encoding") {
            if head.in_pieces || !same(value, b"chunked") {
                return refuse(Why::Unsupported("sent in another way than in pieces"));
            }
            head.in_pieces = true;
        } else if is("content-encoding") && !same(value, b"identity") {
            return refuse(Why::Unsupported("packed, which nobody has asked for"));
        } else if is("retry-after") {
            // (Of several the longest counts.)
            head.pause = head.pause.max(Some(number(value, 10).and_then(|seconds| u32::try_from(seconds).ok()).unwrap_or(u32::MAX)));
        }
    }
}

/// Puts the content together, if there is any that is wanted.
fn content(received: &mut [u8], at: usize, most: usize, head: Head) -> Result<Answer, Refused> {
    let Head { status, length, in_pieces, pause } = head;
    let answer = |length: usize| Ok(Answer { status, pause, length });
    if status != 200 {
        return answer(0);
    }
    match length {
        Some(_) if in_pieces => Err(Refused { at, why: Why::Malformed("two lengths") }),
        Some(length) => whole(received, at, length, most).and_then(answer),
        None if in_pieces => pieces(received, at, most).and_then(answer),
        // The RFC takes everything up to the end of the connection then. But a connection that was cut
        // ends as well.
        None => Err(Refused { at, why: Why::Unsupported("content without a length") }),
    }
}

/// The status in the first line.
fn status(line: &[u8]) -> Option<u16> {
    let [a @ b'1'..=b'5', b, c, b' ', ..] = line.strip_prefix(b"HTTP/1.1 ")? else { return None };
    let digit = |byte: &u8| byte.is_ascii_digit().then(|| u16::from(byte - b'0'));
    Some(100 * digit(a)? + 10 * digit(b)? + digit(c)?)
}

/// Whether this is a word that is known in small letters, whatever letters it has. (The library's own
/// function for that has 2 KB, to be fast with long texts.)
#[inline(never)]
fn same(word: &[u8], known: &[u8]) -> bool {
    word.len() == known.len() && word.iter().zip(known).all(|(byte, known)| byte.to_ascii_lowercase() == *known)
}

/// The next line without its end, which is CR and LF and nothing else. All of them together may take
/// [`HTTP_HEAD`] bytes.
fn line(received: &[u8], at: &mut usize) -> Result<Range<usize>, Refused> {
    let begin = *at;
    let within = &received[..received.len().min(HTTP_HEAD)];
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let Some(end) = (begin..within.len()).find(|at| within[*at] < b' ' && within[*at] != b'\t' || within[*at] == 127) else {
        return refuse(within.len(), if within.len() < received.len() { Why::TooLarge } else { Why::Truncated });
    };
    match received[end..] {
        [b'\r', b'\n', ..] => {
            *at = end + 2;
            if *at > HTTP_HEAD { refuse(end, Why::TooLarge) } else { Ok(begin..end) }
        }
        [b'\r'] => refuse(end + 1, Why::Truncated),
        _ => refuse(end, Why::Malformed("a sign that has no place in a line")),
    }
}

/// A number of nothing but digits. One that is too large for the type is the largest that there is.
fn number(digits: &[u8], base: u32) -> Option<usize> {
    let add = |n: usize, byte: &u8| {
        let digit = char::from(*byte).to_digit(base)?;
        Some(n.saturating_mul(base as usize).saturating_add(digit as usize))
    };
    if digits.is_empty() { None } else { digits.iter().try_fold(0, add) }
}

/// Content whose length was said beforehand.
fn whole(received: &mut [u8], at: usize, length: usize, most: usize) -> Result<usize, Refused> {
    if length > most {
        return Err(Refused { at, why: Why::TooLarge });
    }
    let there = received.len() - at;
    if there < length {
        return Err(Refused { at: received.len(), why: Why::Truncated });
    }
    if there > length {
        return Err(Refused { at: at + length, why: Why::Malformed("more after the end") });
    }
    received.copy_within(at.., 0);
    Ok(length)
}

/// Content in pieces, each with its length in front of it.
fn pieces(received: &mut [u8], mut at: usize, most: usize) -> Result<usize, Refused> {
    let end = received.len();
    let mut length = 0;
    loop {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let begin = at;
        // (Something may be said about a piece, and lines may follow the last one. Neither is let in, though
        // the RFC wants it to be passed over: nobody needs it, and two programs could take it differently.)
        while received.get(at).is_some_and(u8::is_ascii_hexdigit) {
            at += 1;
        }
        let piece = number(&received[begin..at], 16);
        ended(received, &mut at)?;
        let Some(piece) = piece else { return refuse(begin, Why::Malformed("a piece without a length")) };
        if piece > most - length {
            return refuse(begin, Why::TooLarge);
        }
        if piece > end - at {
            return refuse(end, Why::Truncated);
        }
        received.copy_within(at..at + piece, length);
        (at, length) = (at + piece, length + piece);
        ended(received, &mut at)?;
        if piece == 0 {
            return if at == end { Ok(length) } else { refuse(at, Why::Malformed("more after the end")) };
        }
    }
}

/// CR and LF have to be next.
fn ended(received: &[u8], at: &mut usize) -> Result<(), Refused> {
    for byte in *b"\r\n" {
        match received.get(*at) {
            None => return Err(Refused { at: *at, why: Why::Truncated }),
            Some(there) if *there == byte => *at += 1,
            Some(_) => return Err(Refused { at: *at, why: Why::Malformed("a piece that does not end where it should") }),
        }
    }
    Ok(())
}
