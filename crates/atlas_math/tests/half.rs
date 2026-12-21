//! Every half float there is, against the arithmetic definition of the format.
//! All pixels the edge-to-edge tests judge pass through this function.
#![forbid(unsafe_code)]

use atlas_math::f16_to_f32;

/// IEEE 754-2019, 3.4: a binary16 value with sign bit `s`, exponent field `e`
/// and fraction field `f` is (-1)^s · 2^(e - 15) · (1 + f / 1024), or
/// (-1)^s · 2^-14 · (f / 1024) when `e` is 0. Worked out as a number, with no
/// bit put in place by hand; every one is exact in `f32`.
fn by_definition(sign: u16, exponent: u16, fraction: u16) -> f32 {
    let significand = f32::from(fraction) / 1024.0;
    let magnitude = match exponent {
        0 => 2.0f32.powi(-14) * significand,
        e => 2.0f32.powi(i32::from(e) - 15) * (1.0 + significand),
    };
    if sign == 1 { -magnitude } else { magnitude }
}

#[test]
fn all_65536_half_floats_decode_to_their_definition() {
    let (mut finite, mut subnormal, mut nan) = (0, 0, 0);
    let mut wrong = Vec::new();
    for h in 0..=u16::MAX {
        let (sign, exponent, fraction) = (h >> 15, h >> 10 & 31, h & 1023);
        let decoded = f16_to_f32(h);
        let right = match (exponent, fraction) {
            (31, 0) => decoded == if sign == 1 { f32::NEG_INFINITY } else { f32::INFINITY },
            (31, _) => {
                nan += 1;
                decoded.is_nan()
            }
            _ => {
                finite += 1;
                subnormal += u32::from(exponent == 0 && fraction != 0);
                // Bits, so that -0.0 is not taken for 0.0.
                decoded.to_bits() == by_definition(sign, exponent, fraction).to_bits()
            }
        };
        if !right {
            wrong.push(format!("0x{h:04x} decodes to {decoded:e}, not {:e}", by_definition(sign, exponent, fraction)));
        }
    }
    assert_eq!((finite, subnormal, nan), (63_488, 2_046, 2_046));
    assert!(wrong.is_empty(), "{} of 65536 half floats are wrong, first: {}", wrong.len(), wrong[0]);
}
