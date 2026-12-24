//! The functions of numbers give what std's give, to the last bit. (This is a program with std. So
//! `x.sin()` is std's here, and `Float::sin(x)` ours.)
#![forbid(unsafe_code)]

use atlas_sys::Float;
use std::f64::consts::PI;

/// Values at which such functions do something of their own.
fn odd() -> Vec<f64> {
    let mut out = vec![0.0, f64::MIN_POSITIVE, f64::from_bits(1), f64::from_bits((1 << 52) - 1), f64::MAX, f64::INFINITY, f64::NAN];
    // Halves, which are rounded, and what is beside them; where numbers stop having halves.
    out.extend([0.5, 0.499_999_999_999_999_94, 0.500_000_000_000_000_1, 1.0, 1.5, 2.5, 3.5, 1e3 + 0.5, 1e9 + 0.5]);
    out.extend([51, 52, 53, 63, 64].iter().flat_map(|n| [2f64.powi(*n) - 0.5, 2f64.powi(*n), 2f64.powi(*n) + 0.5]));
    // Beside 1, where angles end; what is lost beside it.
    out.extend([1.0 - f64::EPSILON / 2.0, 1.0 + f64::EPSILON, f64::EPSILON, 1e-8, 1e-160, 1e-310]);
    // Quarters of a turn, as near as they can be, and far away from the first.
    out.extend([1.0, 2.0, 3.0, 4.0, 5.0, 1e5, 1e15, 1e22].iter().flat_map(|n| [n * PI / 4.0, n * PI / 2.0, n * PI]));
    // Where powers become too large and too small.
    out.extend([709.78, 709.79, 744.4, 745.14, 746.0, 1023.0, 1024.0, 1074.0, 1075.0, 1e300]);
    let negative: Vec<f64> = out.iter().map(|x| -x).collect();
    out.extend(negative);
    out
}

/// Random ones: of all sizes there are, and such as a map has.
fn random(count: usize) -> impl Iterator<Item = f64> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    (0..count).map(move |n| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        match n % 3 {
            0 => f64::from_bits(state),
            1 => (state >> 11) as f64 / (1u64 << 53) as f64 * 20.0 - 10.0,
            _ => ((state >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 2f64.powi((state % 64) as i32 - 20),
        }
    })
}

/// The same bits, or neither is a number.
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

#[test]
fn functions_of_one_number_are_stds_to_the_last_bit() {
    macro_rules! compare {
        ($($name:ident)*) => {[$((stringify!($name), (|x: f64| Float::$name(x)) as fn(f64) -> f64, (|x: f64| x.$name()) as fn(f64) -> f64)),*]};
    }
    let functions = compare!(sqrt floor ceil round sin cos tan asin acos atan exp exp2 exp_m1 ln log2);
    for (name, ours, std) in functions {
        for x in odd().into_iter().chain(random(300_000)) {
            assert!(same(ours(x), std(x)), "{name}({x:e}): {:e} is not {:e}", ours(x), std(x));
        }
    }
    for x in odd().into_iter().chain(random(300_000)) {
        let ((s, c), (sin, cos)) = (Float::sin_cos(x), x.sin_cos());
        assert!(same(s, sin) && same(c, cos), "sin_cos({x:e}): {s:e} {c:e} is not {sin:e} {cos:e}");
    }
}

/// Whoever asks std for the sine and the cosine of the same number gets both from one call. So whoever wants to
/// have the same without std has to say `sin_cos`. (Asked for by itself, one of them may be one step beside that.)
#[test]
fn a_sine_and_its_cosine_are_stds_pair() {
    for x in odd().into_iter().chain(random(1_000_000)) {
        let (pair, sin, cos) = ((x.sin(), x.cos()), Float::sin(x), Float::cos(x));
        let ours = Float::sin_cos(x);
        assert!(same(ours.0, pair.0) && same(ours.1, pair.1), "sin_cos({x:e}): {ours:?} is not {pair:?}");
        for (alone, both) in [(sin, pair.0), (cos, pair.1)] {
            assert!(same(alone, both) || alone.to_bits().abs_diff(both.to_bits()) == 1, "of {x:e}: {alone:e} is not {both:e}");
        }
    }
}

#[test]
fn functions_of_two_numbers_are_stds_to_the_last_bit() {
    macro_rules! compare {
        ($($name:ident)*) => {[$((stringify!($name), (|x: f64, y| Float::$name(x, y)) as fn(f64, f64) -> f64, (|x: f64, y| x.$name(y)) as fn(f64, f64) -> f64)),*]};
    }
    let functions = compare!(atan2 hypot powf rem_euclid);
    let odd = odd();
    let pairs = odd.iter().flat_map(|x| odd.iter().map(move |y| (*x, *y)));
    let values: Vec<f64> = random(400_000).collect();
    let pairs: Vec<(f64, f64)> = pairs.chain(values.chunks_exact(2).map(|two| (two[0], two[1]))).collect();
    for (name, ours, std) in functions {
        for &(x, y) in &pairs {
            assert!(same(ours(x, y), std(x, y)), "{name}({x:e}, {y:e}): {:e} is not {:e}", ours(x, y), std(x, y));
        }
    }
    let exponents = [0, 1, 2, 3, 4, 5, 7, 8, 10, 31, 52, 53, 1023, 1024, 1074, 1075, i32::MAX];
    for n in exponents.into_iter().flat_map(|n| [n, -n]).chain([i32::MIN]) {
        for x in odd.iter().copied().chain(random(20_000)) {
            assert!(same(Float::powi(x, n), x.powi(n)), "powi({x:e}, {n}): {:e} is not {:e}", Float::powi(x, n), x.powi(n));
        }
    }
}

/// Where a number stands in the code the compiler may take another function: `exp10(x)` for `10.0.powf(x)`,
/// `ldexp(1.0, n)` for `f64::from(n).exp2()`, `x * x` for `x.powi(2)`. It has to be the same one in both.
#[test]
fn numbers_in_the_code_make_no_difference() {
    macro_rules! compare {
        ($($name:literal: |$x:ident| $ours:expr, $std:expr;)*) => {[$(($name, (|$x| $ours) as fn(f64) -> f64, (|$x| $std) as fn(f64) -> f64)),*]};
    }
    macro_rules! base {
        ($($base:literal)*) => {compare!($($base: |x| Float::powf($base, x), f64::powf($base, x);)*)};
    }
    macro_rules! exponent {
        ($($exponent:literal)*) => {compare!($($exponent: |x| Float::powf(x, $exponent), f64::powf(x, $exponent);)*)};
    }
    macro_rules! times {
        ($($n:literal)*) => {compare!($($n: |x| Float::powi(x, $n), f64::powi(x, $n);)*)};
    }
    let check = |what: &str, name: &dyn std::fmt::Display, ours: fn(f64) -> f64, std: fn(f64) -> f64| {
        for x in odd().into_iter().chain(random(100_000)) {
            assert!(same(ours(x), std(x)), "{what} {name}, {x:e}: {:e} is not {:e}", ours(x), std(x));
        }
    };
    for (n, ours, std) in base!(0.0 0.25 0.5 1.0 1.5 2.0 2.75 8.0 10.0 100.0 1000.0) {
        check("the power of", &n, ours, std);
    }
    for (n, ours, std) in exponent!(-2.0 -1.0 -0.5 0.0 0.25 0.4166666666666667 0.75 1.0 1.5 2.4 3.0 4.0) {
        check("to the power", &n, ours, std);
    }
    // Two that `Float` names, with how far off they may be.
    for (n, ours, std) in exponent!(0.5 2.0) {
        for (a, b) in odd().into_iter().chain(random(100_000)).map(|x| (ours(x), std(x))) {
            assert!(same(a, b) || a.to_bits().abs_diff(b.to_bits()) == 1, "to the power {n}: {a:e} is not {b:e}");
        }
    }
    for (n, ours, std) in times!(-3 -2 -1 0 1 2 3 4 5 6 7 8 10 16) {
        check("times itself", &n, ours, std);
    }
    for n in -1100..1100 {
        let x = f64::from(n);
        let ours = [Float::exp2(x), Float::powf(2.0, x), Float::exp2(0.5 * x), Float::exp2(-0.25 * x)];
        let std = [x.exp2(), 2f64.powf(x), (0.5 * x).exp2(), (-0.25 * x).exp2()];
        assert!(ours.iter().zip(&std).all(|(a, b)| same(*a, *b)), "2 to the power {n}: {ours:?} is not {std:?}");
    }
}
