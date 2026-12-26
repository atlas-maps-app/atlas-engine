//! Texts that somebody else wrote and that people are shown: whose data something is, what a place is called, from when it is.

/// Whether whoever is shown a text sees it, and sees it as it is: something besides spaces is in it, and no sign that is not to be seen, or that
/// does something to those beside it.
///
/// It is one rule for all of the engine's own files, and for what makes them. (What a font has no picture for is not known here. And two
/// signs may look alike: that a text is seen does not say that it is true.)
pub fn is_seen(text: &str) -> bool {
    !text.contains(is_hidden) && text.contains(|sign: char| !sign.is_whitespace())
}

/// Signs that nobody sees, or that steer (Unicode's kinds Cc, Cf, Zl and Zp), and those that stand for nothing by what they look like.
///
/// Those of Cf that are to be seen are none of them: they are drawn around numbers in Arabic, Syriac and Kaithi.
fn is_hidden(sign: char) -> bool {
    // What commands a terminal, and ends a line there.
    sign.is_control()
        || matches!(sign,
            // Where a word may be cut or must not be, how letters hang together, in which direction they go and the ends of lines and paragraphs.
            '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
            // The same for shorthand, notes of music and the pictures of old Egypt.
            | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{13430}'..='\u{1343f}'
            // Which form the sign before it has, and what holds accents apart; and a second alphabet for machines, that nothing shows.
            | '\u{34f}' | '\u{180b}'..='\u{180f}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0000}'..='\u{e0fff}'
            // Letters without a picture, in Korean and Khmer, and Braille without a dot.
            | '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' | '\u{17b4}' | '\u{17b5}' | '\u{2800}')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unicode 16.0, `DerivedGeneralCategory.txt`: all of Cc, Cf, Zl and Zp. Those that are seen stand by themselves.
    const HIDDEN: [(u32, u32); 21] = [
        (0, 0x1f),
        (0x7f, 0x9f),
        (0xad, 0xad),
        (0x61c, 0x61c),
        (0x180e, 0x180e),
        (0x200b, 0x200f),
        (0x2028, 0x2028),
        (0x2029, 0x2029),
        (0x202a, 0x202e),
        (0x2060, 0x2064),
        (0x2066, 0x206f),
        (0xfeff, 0xfeff),
        (0xfff9, 0xfffb),
        (0x13430, 0x1343f),
        (0x1bca0, 0x1bca3),
        (0x1d173, 0x1d17a),
        (0xe0001, 0xe0001),
        (0xe0020, 0xe007f),
        // And beyond these what `DerivedCoreProperties.txt` says that programs should not show, as far as it has a number that is given away.
        (0xfe00, 0xfe0f),
        (0x180b, 0x180f),
        (0xe0100, 0xe01ef),
    ];
    const DRAWN: [(u32, u32); 7] =
        [(0x600, 0x605), (0x6dd, 0x6dd), (0x70f, 0x70f), (0x890, 0x891), (0x8e2, 0x8e2), (0x110bd, 0x110bd), (0x110cd, 0x110cd)];
    const NOTHING: [u32; 9] = [0x34f, 0x115f, 0x1160, 0x17b4, 0x17b5, 0x2800, 0x3164, 0xffa0, 0x206a];

    fn signs(ranges: &[(u32, u32)]) -> impl Iterator<Item = char> + '_ {
        ranges.iter().flat_map(|(from, to)| *from..=*to).filter_map(char::from_u32)
    }

    #[test]
    fn a_text_with_a_sign_that_nobody_sees_is_none() {
        for sign in signs(&HIDDEN).chain(NOTHING.into_iter().filter_map(char::from_u32)) {
            for text in [format!("{sign}"), format!("©{sign}somebody"), format!("somebody{sign}"), format!("{sign}somebody")] {
                assert!(!is_seen(&text), "{text:?}");
            }
        }
    }

    #[test]
    fn a_text_of_nothing_but_spaces_is_none() {
        for text in ["", " ", "   ", "\u{a0}", "\u{2003}\u{3000} "] {
            assert!(!is_seen(text), "{text:?}");
        }
        // With one sign that is seen it is one, whatever language it is in and whichever spaces are between.
        let whole = [
            "©swisstopo",
            "© 3DBAG by tudelft3d and 3DGI",
            "Zürich",
            "Česko",
            "Εύβοια",
            "Казань",
            "東京\u{3000}都",
            "القاهرة",
            "दिल्ली",
            "서울",
        ];
        for text in whole.into_iter().chain([".", " a", "a\u{a0}b", "Cote\u{301}", "2023–2025", "\u{1f3d4}"]) {
            assert!(is_seen(text), "{text:?}");
        }
        assert!(signs(&DRAWN).all(|sign| is_seen(&format!("{sign}12"))));
    }
}
