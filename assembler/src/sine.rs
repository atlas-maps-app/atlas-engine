//! Sine and cosine of nothing but +, -, x and :, which every computer rounds in the same way. The
//! functions of a system's library do not promise their last bit, and two systems need not agree
//! about it. Then a file that is made here is not the file that is made there.

use atlas_geo::Place;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2};

/// A quarter of a turn, in steps of the map.
const QUARTER: f64 = 90.0 * Place::DEGREE as f64;

/// 1 / 3!, 1 / 5! and so on, every second one less than nothing: what an odd power counts in the
/// sine. The next one after them would change it by less than a hundredth of its last bit.
const ODD: [f64; 8] = series(3);
/// 1 / 2!, 1 / 4! and so on: what an even power counts in the cosine.
const EVEN: [f64; 8] = series(2);

const fn series(first: u32) -> [f64; 8] {
    let mut all = [0.0; 8];
    // (Up to 18! a factorial is a number of 53 bits.)
    let (mut factorial, mut n, mut i) = (1.0, 1, 0);
    while i < 8 {
        while n < first + 2 * i {
            n += 1;
            factorial *= n as f64;
        }
        all[i as usize] = if i % 2 == 0 { -1.0 } else { 1.0 } / factorial;
        i += 1;
    }
    all
}

/// Sine and cosine of an angle in steps of the map. What is 0 or 1 is so to the last bit, at every
/// quarter of a turn. And half way between two of these both have the same size to the last bit. There
/// two faces of the cube meet: what goes along such a meridian is on their very edge, for whoever asks.
pub fn sine_and_cosine(steps: f64) -> [f64; 2] {
    // How far it is from the nearest quarter of a turn. (Nothing is rounded there.)
    let quarters = (steps / QUARTER).round();
    let rest = steps - quarters * QUARTER;
    let x = rest / QUARTER * FRAC_PI_2;
    let square = x * x;
    let sum = |series: &[f64; 8]| series.iter().rev().fold(0.0, |sum, part| sum * square + part) * square;
    let (mut sine, mut cosine) = (x + x * sum(&ODD), 1.0 + sum(&EVEN));
    if rest.abs() == 0.5 * QUARTER {
        (sine, cosine) = (FRAC_1_SQRT_2.copysign(rest), FRAC_1_SQRT_2);
    }
    match quarters.rem_euclid(4.0) as u32 {
        0 => [sine, cosine],
        1 => [cosine, -sine],
        2 => [-sine, -cosine],
        _ => [-cosine, sine],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers with 120 bits after the point, more than twice as many as the functions above have.
    const BITS: u32 = 120;
    const PI: i128 = 0x0324_3f6a_8885_a308_d313_198a_2e03_7073;
    /// Half a turn, in steps.
    const HALF_TURN: i128 = 180 * Place::DEGREE as i128;

    /// The product of two such numbers, but for its last bits.
    fn times(a: i128, b: i128) -> i128 {
        let low = |n: i128| n & ((1 << 60) - 1);
        (a >> 60) * (b >> 60) + (((a >> 60) * low(b) + low(a) * (b >> 60)) >> 60)
    }

    /// Sine and cosine of so many steps and so many parts of 1024, by their series and nothing else.
    fn reference(steps: i128, parts: i128) -> [i128; 2] {
        let x = PI / HALF_TURN * steps + PI % HALF_TURN * steps / HALF_TURN + PI / HALF_TURN * parts / 1024;
        [(x, 1), (1 << BITS, 0)].map(|(first, power)| {
            let (mut sum, mut next, mut n) = (0, first, power);
            while next != 0 {
                sum += next;
                next = -times(times(next, x), x) / ((n + 1) * (n + 2));
                n += 2;
            }
            sum
        })
    }

    #[test]
    fn sine_and_cosine_are_right_to_their_last_bits_but_one() {
        let mut worst: f64 = 0.0;
        for i in 0..100_000i64 {
            // All round, and close to where one of them is nothing, whose bits are not lost then.
            let steps = if i % 4 == 0 { i / 4 - 12_500 + 450_000_000 * (i % 9 - 4) } else { i * 7_919_993 % 3_600_000_001 - 1_800_000_000 };
            let parts = i * 31 % 1024;
            let asked = sine_and_cosine(steps as f64 + parts as f64 / 1024.0);
            for (is, should) in asked.into_iter().zip(reference(steps.into(), parts.into())) {
                let whole = (is * (1i128 << BITS) as f64) as i128;
                let last_bit = 2f64.powi(is.abs().log2().floor() as i32 - 52) * (1i128 << BITS) as f64;
                worst = worst.max((whole - should).abs() as f64 / last_bit);
            }
        }
        assert!(worst < 3.0, "{worst} times the last bit");
    }

    /// Where the borders of tiles are, and where maps end.
    #[test]
    fn at_a_quarter_of_a_turn_nothing_is_nearly_nothing() {
        for quarters in -8..=8i32 {
            let is = sine_and_cosine(f64::from(quarters) * QUARTER);
            let should = [[0.0, 1.0], [1.0, 0.0], [0.0, -1.0], [-1.0, 0.0]][quarters.rem_euclid(4) as usize];
            assert_eq!(is, should);
            // Half a degree beside that they are not.
            assert!(sine_and_cosine(f64::from(quarters) * QUARTER + 5_000_000.0).iter().all(|part| part.abs() > 0.008));
        }
    }

    /// On the edges between four of the cube's faces. (The numbers of a system's library are one bit
    /// from each other there. So a line along such an edge was on one of the faces by chance.)
    #[test]
    fn half_way_between_two_quarters_both_have_the_same_size() {
        for i in -8..8i32 {
            let is = sine_and_cosine((f64::from(i) + 0.5) * QUARTER);
            let should = [[1.0, 1.0], [1.0, -1.0], [-1.0, -1.0], [-1.0, 1.0]][i.rem_euclid(4) as usize];
            assert_eq!(is, should.map(|sign: f64| sign * 0.5f64.sqrt()));
        }
    }

    /// Every bit of 200,000 numbers, in one number that has to be the same on every machine. (The
    /// functions of macOS give others for half of them.)
    #[test]
    fn every_machine_works_out_the_same_bits() {
        let mut all = 0u64;
        for i in 0..100_000u32 {
            for part in sine_and_cosine(f64::from(i) * 35_999.64 - 1.8e9) {
                all = (all ^ part.to_bits()).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
            }
        }
        assert_eq!(all, 0x0c8e_7e1a_faef_1a7f, "{all:#x}");
    }
}
