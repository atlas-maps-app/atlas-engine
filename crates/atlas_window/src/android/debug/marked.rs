//! What stands before all else in a log that is handed on: what somebody has marked, and then what went wrong and which programs the
//! GPU was to make. A long log is there with its beginning and its end only, and a mark is set in the middle of it, where
//! something moves.
//!
//! It is all in the files of the starts already, and is looked for there when somebody asks for the log. So nothing is kept twice, and
//! the marks of older starts are found as well, also if another package has written them. That is why they are told by
//! their words, as they are in `atlas_app`, and not by a sign of their own.

use super::crash::CRASHED;
use super::export::pieces;
use super::kept::{ONE, STARTS, file_of};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use atlas_gate::plain;
use atlas_sys::Path;

/// So many bytes of marks are handed on, and as many are kept free for them in a file that is full. A mark has some 800.
pub(super) const MARKS: usize = 16 << 10;
/// And so many of the rest. They have room of their own: something that goes wrong again and again takes none from the marks.
pub(super) const MATTERS: usize = 16 << 10;

/// Somebody has marked this moment (the debug panel's `mark 1: ...` and `mark 1 again: ...`), or switched something with it.
pub(super) fn is_mark(words: &[u8]) -> bool {
    words.starts_with(b"mark ") || words.starts_with(b"switched: ")
}

/// Something is wrong, or the GPU's driver gets a program, or is done with one: the last before a crash is what it was at.
pub(super) fn matters(words: &[u8]) -> bool {
    [b"E ", CRASHED, b"has lost its surface", b"makes a program: ", b"made in "].iter().any(|begin| words.starts_with(begin))
}

/// The newest of these lines in the logs of all starts, so many bytes at most. They are in the order in which they were said, below
/// how long ago their start was, and its first line, which says when that was and which program it is. The last start is the first.
/// Nothing if there are none.
pub(super) fn newest(folder: &Path, is_one: fn(&[u8]) -> bool, mut room: usize) -> String {
    let mut all = String::new();
    for start in 0..STARTS {
        // (There may be fewer starts, and all of a file fits.)
        let Ok((text, ..)) = pieces(&file_of(folder, start), 2 * ONE, 0) else { continue };
        let (mut lines, mut is_full) = (Vec::new(), false);
        for line in text.split(|byte| *byte == b'\n').rev() {
            let words = line.iter().position(|byte| *byte == b' ').map_or(&[][..], |at| &line[at + 1..]);
            if !is_one(words) {
                continue;
            }
            is_full = line.len() >= room;
            if is_full {
                break;
            }
            room -= line.len() + 1;
            lines.push(line);
        }
        if !lines.is_empty() {
            let first = text.split(|byte| *byte == b'\n').next().unwrap_or_default();
            all += &match start {
                0 => format!("-- this start: {}\n", plain(first)),
                _ => format!("-- {start} before this one: {}\n", plain(first)),
            };
            lines.iter().rev().for_each(|line| all += &format!("{}\n", plain(line)));
        }
        if is_full {
            all += "-- What is older has no room here.\n";
            break;
        }
    }
    all
}
