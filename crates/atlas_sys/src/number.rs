//! The functions of numbers that Rust's core lacks.

use crate::c;

/// What std adds to `f64`, under the same names and with the same results to the last bit: std
/// takes them from the same places. In a program that has std, std's own come first.
///
/// There are three exceptions, where the compiler knows what std's functions are, and not what these are. Each
/// may be one step off:
/// - `x.sin()` and `x.cos()` of the same number. Of std's two it makes one call, which gives both. Here that is
///   `sin_cos`: say it if you want both. By itself a Mac's `sin` is sometimes one step beside that.
/// - `x.powf(0.5)` and `x.powf(2.0)`, with the number in the code. For std's it takes the square root and `x * x`.
pub trait Float: Copy {
    fn sqrt(self) -> Self;
    fn floor(self) -> Self;
    fn ceil(self) -> Self;
    fn round(self) -> Self;
    fn sin(self) -> Self;
    fn cos(self) -> Self;
    fn sin_cos(self) -> (Self, Self);
    fn tan(self) -> Self;
    fn asin(self) -> Self;
    fn acos(self) -> Self;
    fn atan(self) -> Self;
    fn atan2(self, x: Self) -> Self;
    fn hypot(self, other: Self) -> Self;
    fn exp(self) -> Self;
    fn exp2(self) -> Self;
    fn exp_m1(self) -> Self;
    fn ln(self) -> Self;
    fn log2(self) -> Self;
    fn powf(self, exponent: Self) -> Self;
    fn powi(self, exponent: i32) -> Self;
    fn rem_euclid(self, divisor: Self) -> Self;
}

/// Functions of the system's maths library that take numbers and give one.
macro_rules! from_the_library {
    ($($name:ident($($argument:ident),*) = $function:ident;)*) => {$(
        #[inline]
        fn $name(self, $($argument: f64),*) -> f64 {
            // SAFETY: a function of numbers. It takes any, and touches nothing.
            unsafe { c::$function(self, $($argument),*) }
        }
    )*};
}

impl Float for f64 {
    // The compiler knows these three by their names, and has one instruction for each where the
    // processor has it.
    from_the_library! {
        floor() = floor;
        ceil() = ceil;
        round() = round;
        sin() = sin;
        cos() = cos;
        tan() = tan;
        asin() = asin;
        acos() = acos;
        atan() = atan;
        atan2(x) = atan2;
        hypot(other) = hypot;
        exp() = exp;
        exp2() = exp2;
        exp_m1() = expm1;
        ln() = log;
        log2() = log2;
        powf(exponent) = pow;
    }

    /// The library's function also notes when the root of a negative number was asked for. So the
    /// compiler puts a call beside the instruction. That is why it is asked for by itself here.
    #[inline(always)]
    #[allow(unused_unsafe)] // from Rust 1.87 on they are safe
    fn sqrt(self) -> f64 {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: every such processor has these instructions, which only calculate.
        return unsafe {
            use core::arch::aarch64::{vdup_n_f64, vget_lane_f64, vsqrt_f64};
            vget_lane_f64::<0>(vsqrt_f64(vdup_n_f64(self)))
        };
        #[cfg(target_arch = "x86_64")]
        // SAFETY: as above.
        return unsafe {
            use core::arch::x86_64::{_mm_cvtsd_f64, _mm_set_sd, _mm_sqrt_pd};
            _mm_cvtsd_f64(_mm_sqrt_pd(_mm_set_sd(self)))
        };
        #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
        // SAFETY: a function of numbers.
        return unsafe { c::sqrt(self) };
    }

    /// One call for both, as the compiler makes of std's two.
    #[inline]
    fn sin_cos(self) -> (f64, f64) {
        #[cfg(target_vendor = "apple")]
        {
            // SAFETY: a function of numbers.
            let c::SinCos { sin, cos } = unsafe { c::__sincos_stret(self) };
            (sin, cos)
        }
        #[cfg(not(target_vendor = "apple"))]
        {
            let (mut sin, mut cos) = (0.0, 0.0);
            // SAFETY: a function of numbers that writes to the two places it is given.
            unsafe { c::sincos(self, &mut sin, &mut cos) };
            (sin, cos)
        }
    }

    #[inline]
    fn powi(self, exponent: i32) -> f64 {
        let (mut power, mut left, mut result) = (self, exponent.unsigned_abs(), 1.0);
        loop {
            if left & 1 == 1 {
                result *= power;
            }
            left >>= 1;
            if left == 0 {
                break;
            }
            power *= power;
        }
        if exponent < 0 { 1.0 / result } else { result }
    }

    #[inline]
    fn rem_euclid(self, divisor: f64) -> f64 {
        let rest = self % divisor;
        if rest < 0.0 { rest + divisor.abs() } else { rest }
    }
}
