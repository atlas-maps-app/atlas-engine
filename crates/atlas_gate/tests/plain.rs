//! What the gate lets through of a text that the system hands out (docs/parts/gate.md).
#![forbid(unsafe_code)]

use atlas_gate::plain;

#[test]
fn e2e_gate_plain_text_is_only_what_one_can_see() {
    for same in [
        "",
        "\n\n",
        "at 47.0\u{b0} 8.0\u{b0}, \u{b5}s, 4 \u{d7} 4, \u{bf}Troms\u{f8}?\n",
        " !\"#$%&'()*+,-./09:;<=>?@AZ[\\]^_`az{|}~\u{a1}\u{ff}",
    ] {
        assert_eq!(plain(same.as_bytes()), same);
    }
    for (bad, good) in [
        (&b"\tat a.b(c)"[..], " at a.b(c)"),
        (b"a\r\nb\0c\x07\x08\x7f", "a?\nb?c???"),
        // What a terminal would take for an order; a letter that hides, and one that turns the direction.
        (b"\x1b[2Jgone", "?[2Jgone"),
        ("soft\u{ad}, wide\u{a0}, \u{202e}txt.exe, \u{200b}, \u{85}\u{9b}".as_bytes(), "soft?, wide?, ?txt.exe, ?, ??"),
        ("\u{6d77}\u{1f30d}\u{fffd}\u{100}".as_bytes(), "????"),
        // Bytes that are no text: alone, cut off, too long for what they say, and Java's way to write such a sign.
        (b"a\xffb\xe6\xb5", "a?b?"),
        (b"\xc0\x80", "??"),
        (b"\xed\xa0\xbc", "???"),
    ] {
        assert_eq!(plain(bad), good, "{bad:?}");
    }
}

/// Whatever comes, it comes back, no longer than it was, with nothing in it that is not to be there.
#[test]
fn e2e_gate_plain_text_of_anything() {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for round in 0..2000 {
        let long = random() as usize % 300;
        // Any bytes, and in every second round such as are near to being text.
        let bytes: Vec<u8> = (0..long)
            .map(|_| if round % 2 == 0 { random() as u8 } else { [0x20, 0x41, 0x0a, 0xc3, 0xa9, 0xe2, 0x80, 0xae][random() as usize % 8] })
            .collect();
        let text = plain(&bytes);
        assert!(text.len() <= bytes.len(), "{bytes:?}");
        assert!(text.chars().all(|sign| sign == '\n' || (sign as u32) < 0x100 && !sign.is_control() && sign != '\u{ad}'), "{bytes:?}");
        assert_eq!(text.matches('\n').count(), bytes.iter().filter(|byte| **byte == b'\n').count());
        assert_eq!(plain(text.as_bytes()), text);
    }
}
