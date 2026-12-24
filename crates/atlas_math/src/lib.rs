//! Minimal double-precision math.
//!
//! World-space math is always `f64`: the Earth is ~6.4e6 m across and `f32`
//! resolves only ~0.5 m at that magnitude. Values are narrowed to `f32` at
//! exactly one place per engine part: where its GPU packet is packed.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// `sqrt`, `sin_cos` and the like, which Rust's core lacks.
pub use atlas_sys::Float;
use core::ops::{Add, AddAssign, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct DVec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl DVec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const X: Self = Self::new(1.0, 0.0, 0.0);
    pub const Y: Self = Self::new(0.0, 1.0, 0.0);
    pub const Z: Self = Self::new(0.0, 0.0, 1.0);

    #[inline]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
    #[inline]
    pub fn dot(self, o: Self) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline]
    pub fn cross(self, o: Self) -> Self {
        Self::new(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    #[inline]
    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }
    #[inline]
    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }
    /// Unit vector. The caller guarantees a non-zero length.
    #[inline]
    pub fn normalize(self) -> Self {
        self * (1.0 / self.length())
    }
    /// Component-wise product.
    #[inline]
    pub fn mul_elem(self, o: Self) -> Self {
        Self::new(self.x * o.x, self.y * o.y, self.z * o.z)
    }
    #[inline]
    pub fn to_f32(self) -> [f32; 3] {
        [self.x as f32, self.y as f32, self.z as f32]
    }
    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

impl Add for DVec3 {
    type Output = Self;
    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl AddAssign for DVec3 {
    #[inline]
    fn add_assign(&mut self, o: Self) {
        *self = *self + o;
    }
}
impl Sub for DVec3 {
    type Output = Self;
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Neg for DVec3 {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}
impl Mul<f64> for DVec3 {
    type Output = Self;
    #[inline]
    fn mul(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
}

/// Unit quaternion (rotation). `a.mul(b)` applies `b` first, then `a`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DQuat {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

impl DQuat {
    pub const IDENTITY: Self = Self { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };

    /// Rotation of `angle` radians about the unit vector `axis` (right-handed).
    #[inline]
    pub fn from_axis_angle(axis: DVec3, angle: f64) -> Self {
        let (s, c) = (angle * 0.5).sin_cos();
        Self { x: axis.x * s, y: axis.y * s, z: axis.z * s, w: c }
    }

    /// Rotation that maps the canonical axes X, Y, Z onto the given
    /// right-handed orthonormal axes.
    pub fn from_axes(x: DVec3, y: DVec3, z: DVec3) -> Self {
        // Rotation matrix with columns x, y, z; m[r][c].
        let (m00, m10, m20) = (x.x, x.y, x.z);
        let (m01, m11, m21) = (y.x, y.y, y.z);
        let (m02, m12, m22) = (z.x, z.y, z.z);
        let trace = m00 + m11 + m22;
        let q = if trace > 0.0 {
            let s = (trace + 1.0).sqrt() * 2.0;
            Self { w: 0.25 * s, x: (m21 - m12) / s, y: (m02 - m20) / s, z: (m10 - m01) / s }
        } else if m00 > m11 && m00 > m22 {
            let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
            Self { w: (m21 - m12) / s, x: 0.25 * s, y: (m01 + m10) / s, z: (m02 + m20) / s }
        } else if m11 > m22 {
            let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
            Self { w: (m02 - m20) / s, x: (m01 + m10) / s, y: 0.25 * s, z: (m12 + m21) / s }
        } else {
            let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
            Self { w: (m10 - m01) / s, x: (m02 + m20) / s, y: (m12 + m21) / s, z: 0.25 * s }
        };
        q.normalize()
    }

    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, o: Self) -> Self {
        Self {
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
        }
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let n = (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        let k = 1.0 / n;
        Self { x: self.x * k, y: self.y * k, z: self.z * k, w: self.w * k }
    }

    /// Rotates `v` by this (unit) quaternion.
    #[inline]
    pub fn rotate(self, v: DVec3) -> DVec3 {
        let q = DVec3::new(self.x, self.y, self.z);
        let t = q.cross(v) * 2.0;
        v + t * self.w + q.cross(t)
    }
}

/// Decodes an IEEE 754 binary16 value (used for RGBA16F readback).
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h >> 15) & 1) as u32;
    let exp = ((h >> 10) & 0x1f) as u32;
    let frac = (h & 0x3ff) as u32;
    let bits = if exp == 0 {
        if frac == 0 {
            sign << 31
        } else {
            // Subnormal: renormalise.
            let shift = frac.leading_zeros() - 21; // frac has 10 significant bits
            let frac = (frac << shift) & 0x3ff;
            let exp = 1 - shift as i32; // unbiased exponent + 15
            (sign << 31) | (((exp + 127 - 15) as u32) << 23) | (frac << 13)
        }
    } else if exp == 0x1f {
        (sign << 31) | (0xff << 23) | (frac << 13)
    } else {
        (sign << 31) | ((exp + 127 - 15) << 23) | (frac << 13)
    };
    f32::from_bits(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: DVec3, b: DVec3, eps: f64) -> bool {
        (a - b).length() <= eps
    }

    #[test]
    fn cross_is_right_handed() {
        assert_eq!(DVec3::X.cross(DVec3::Y), DVec3::Z);
        assert_eq!(DVec3::Y.cross(DVec3::Z), DVec3::X);
        assert_eq!(DVec3::Z.cross(DVec3::X), DVec3::Y);
    }

    #[test]
    fn axis_angle_rotates_right_handed() {
        let q = DQuat::from_axis_angle(DVec3::Z, core::f64::consts::FRAC_PI_2);
        assert!(close(q.rotate(DVec3::X), DVec3::Y, 1e-15));
        assert!(close(q.rotate(DVec3::Y), -DVec3::X, 1e-15));
    }

    #[test]
    fn mul_applies_right_operand_first() {
        let a = DQuat::from_axis_angle(DVec3::Z, core::f64::consts::FRAC_PI_2);
        let b = DQuat::from_axis_angle(DVec3::X, core::f64::consts::FRAC_PI_2);
        // b first: Y -> Z, then a (about Z): Z stays Z.
        assert!(close(a.mul(b).rotate(DVec3::Y), DVec3::Z, 1e-15));
        // a first: Y -> -X, then b (about X): -X stays -X.
        assert!(close(b.mul(a).rotate(DVec3::Y), -DVec3::X, 1e-15));
    }

    #[test]
    fn from_axes_round_trips_every_branch() {
        // A deterministic sweep of orientations hits all four branches.
        let mut n = 0;
        for i in 0..24 {
            for j in 0..24 {
                let a = i as f64 * 0.2718 + 0.1;
                let b = j as f64 * 0.5772 - 3.0;
                let q0 = DQuat::from_axis_angle(DVec3::new(a.sin(), a.cos() * b.sin(), a.cos() * b.cos()).normalize(), a * b);
                let (x, y, z) = (q0.rotate(DVec3::X), q0.rotate(DVec3::Y), q0.rotate(DVec3::Z));
                let q = DQuat::from_axes(x, y, z);
                assert!(close(q.rotate(DVec3::X), x, 1e-12));
                assert!(close(q.rotate(DVec3::Y), y, 1e-12));
                assert!(close(q.rotate(DVec3::Z), z, 1e-12));
                n += 1;
            }
        }
        assert_eq!(n, 576);
    }

    #[test]
    fn half_float_decode() {
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xc000), -2.0);
        assert_eq!(f16_to_f32(0x3555), 0.333_251_95);
        assert_eq!(f16_to_f32(0x7bff), 65504.0);
        assert_eq!(f16_to_f32(0x0001), 5.960_464_5e-8); // smallest subnormal = 2^-24
        assert_eq!(f16_to_f32(0x03ff), 6.097_555e-5); // largest subnormal
        assert_eq!(f16_to_f32(0x0400), 6.103_515_6e-5); // smallest normal = 2^-14
        assert!(f16_to_f32(0x7c00).is_infinite());
        assert!(f16_to_f32(0x7e00).is_nan());
    }
}
