//! Numbers as somebody types them, or as another program writes them.

/// The last power of ten that a number of 64 bits has exactly.
const LAST_EXACT: u32 = 22;

/// A number: digits, and if there is a need for them a sign, a point and an exponent. `None` if it
/// is anything else, "nan" and "inf" among them.
///
/// With up to 15 digits, the last of them no more than 22 places away from the point, it is the
/// nearest number that there is, as with Rust's own `parse`, which has tables of 13 KB for all
/// others. Those may be a few numbers further here, that is by less than one in 10^15.
pub fn real(text: &str) -> Option<f64> {
    let (text, sign) = match text.strip_prefix('-') {
        Some(text) => (text, -1.0),
        None => (text.strip_prefix('+').unwrap_or(text), 1.0),
    };
    let (digits, exponent) = match text.split_once(['e', 'E']) {
        Some((digits, exponent)) => (digits, exponent.parse::<i16>().ok()?),
        None => (text, 0),
    };
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty() && part.is_empty() {
        return None;
    }
    // All digits as one number. What does not fit any more is only counted.
    let (mut number, mut places) = (0u64, i32::from(exponent));
    for (byte, behind) in whole.bytes().map(|byte| (byte, 0)).chain(part.bytes().map(|byte| (byte, 1))) {
        let digit = byte.checked_sub(b'0').filter(|digit| *digit < 10)?;
        match number.checked_mul(10).and_then(|number| number.checked_add(digit.into())) {
            Some(more) => (number, places) = (more, places - behind),
            None => places += 1 - behind,
        }
    }
    let (mut number, mut far) = (sign * number as f64, places.unsigned_abs());
    while far > 0 {
        let step = far.min(LAST_EXACT);
        let power = (0..step).fold(1.0, |power, _| power * 10.0);
        number = if places < 0 { number / power } else { number * power };
        far -= step;
    }
    Some(number)
}

#[cfg(test)]
mod tests {
    use super::real;

    /// SplitMix64.
    fn next(state: &mut u64) -> u64 {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[test]
    fn numbers_are_the_nearest_ones_that_there_are() {
        let mut state = 5;
        for _ in 0..200_000 {
            // Up to 15 digits, a point somewhere among them, or an exponent, or both.
            let digits = next(&mut state) % 10u64.pow(1 + (next(&mut state) % 15) as u32);
            let places = (next(&mut state) % 18) as usize;
            let text = format!("{digits:0>wide$}", wide = places + 1);
            let (whole, part) = text.split_at(text.len() - places);
            let sign = ["", "-", "+"][(next(&mut state) % 3) as usize];
            let exponent = (next(&mut state) % 8) as i32 - 4;
            let written =
                [format!("{sign}{whole}.{part}"), format!("{sign}{whole}.{part}e{exponent}"), format!("{sign}{digits}E{exponent}")];
            for text in &written {
                let right: f64 = text.parse().unwrap();
                assert_eq!(real(text).map(f64::to_bits), Some(right.to_bits()), "{text}");
            }
            // As a number is written by programs: 17 digits.
            let number = (next(&mut state) >> 11) as f64 / 2f64.powi((next(&mut state) % 50) as i32 + 10);
            let text = format!("{number:.*}", 17usize.saturating_sub(format!("{number:.0}").len()));
            let (found, right) = (real(&text).unwrap(), text.parse::<f64>().unwrap());
            assert!(found.to_bits().abs_diff(right.to_bits()) <= 2, "{text}: {found:?}, {right:?}");
        }
    }

    #[test]
    fn what_is_no_number_is_none() {
        for text in [
            "",
            "-",
            "+",
            ".",
            "-.",
            "e5",
            ".e5",
            "1e",
            "1e+",
            "1ee5",
            "1e5.0",
            "--1",
            "+-1",
            "1-",
            "1,5",
            "1:5",
            "1 ",
            " 1",
            "1.2.3",
            "0x10",
            "1_000",
            "nan",
            "NaN",
            "inf",
            "-infinity",
            "one",
            "\u{661}",
            "1e99999",
        ] {
            assert_eq!(real(text), None, "{text:?}");
        }
        for (text, right) in [
            ("1.", 1.0),
            (".5", 0.5),
            ("-0", -0.0),
            ("007", 7.0),
            ("1e22", 1e22),
            ("0.0e300", 0.0),
            ("0e-400", 0.0),
            ("1e-22", 1e-22),
            ("18446744073709551615", 18446744073709551615.0),
            ("18446744073709551616", 18446744073709551616.0),
            ("48.858370099999999999999999", 48.8583701),
            ("-1e400", f64::NEG_INFINITY),
            ("1e-400", 0.0),
        ] {
            assert_eq!(real(text).map(f64::to_bits), Some(f64::to_bits(right)), "{text}");
        }
        // The sine of half a turn, as programs write it, and others that are far from the point.
        for text in [
            "1.2246467991473532e-16",
            "0.00000000000000000000001",
            "6.02214076e23",
            "123456789012345678901234567890",
            "1e300",
            "-1000000e-310",
        ] {
            let (found, right) = (real(text).unwrap(), text.parse::<f64>().unwrap());
            assert!((found / right - 1.0).abs() < 1e-15, "{text}: {found:?}");
        }
    }
}
