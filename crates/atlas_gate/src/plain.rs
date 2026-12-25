//! Text that the system hands out: what its log says of the program, and what Java says of a mistake.

use alloc::string::String;

/// What of a text may stand in a log, or on the screen: lines of the signs that one can see, out of ASCII and the rest of
/// Latin-1. A tab is a space. In the place of any other sign, and of bytes that are no text, stands a `?`: signs that turn the
/// direction of what follows, that hide something, or that mean something to a terminal.
///
/// What comes out is not longer than what goes in.
pub fn plain(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.extend(chunk.valid().chars().map(|sign| match sign {
            '\n' | ' '..='~' | '\u{a1}'..='\u{ac}' | '\u{ae}'..='\u{ff}' => sign,
            '\t' => ' ',
            _ => '?',
        }));
        if !chunk.invalid().is_empty() {
            out.push('?');
        }
    }
    out
}
