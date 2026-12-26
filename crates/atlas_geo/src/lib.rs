//! WGS84 geodesy. All angles are radians, all lengths metres, all positions
//! Earth-centred Earth-fixed (ECEF): +X through (0°N, 0°E), +Z through the
//! north pole. The exception is map data: a [`Place`] is a latitude and a
//! longitude in whole steps.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cover;
pub mod cube;
pub mod heights;
pub mod moon;
pub mod mosaic;
pub mod names;
pub mod photo;
mod places;
mod plane;
pub mod planets;
pub mod stars;
pub mod strokes;
pub mod sun;

#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
pub use places::{Areas, Lines, Place};
pub use plane::Plane;

use atlas_math::DVec3;

/// WGS84 semi-major axis (equatorial radius), metres. Defining constant.
pub const WGS84_A: f64 = 6_378_137.0;
/// WGS84 inverse flattening. Defining constant.
pub const WGS84_INV_F: f64 = 298.257_223_563;
/// Flattening.
pub const WGS84_F: f64 = 1.0 / WGS84_INV_F;
/// Semi-minor axis (polar radius), metres: 6 356 752.314 245…
pub const WGS84_B: f64 = WGS84_A * (1.0 - WGS84_F);
/// First eccentricity squared.
pub const WGS84_E2: f64 = WGS84_F * (2.0 - WGS84_F);

/// An ellipsoid around the axis of the Earth: that of WGS84, which is the default, or one with longer axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipsoid {
    /// From the centre to the equator and to the poles, metres.
    pub a: f64,
    pub b: f64,
    /// First eccentricity squared.
    e2: f64,
}

pub const WGS84: Ellipsoid = Ellipsoid { a: WGS84_A, b: WGS84_B, e2: WGS84_E2 };

impl Default for Ellipsoid {
    fn default() -> Self {
        WGS84
    }
}

/// Geodetic coordinates on the WGS84 ellipsoid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geodetic {
    /// Geodetic latitude, radians, north positive.
    pub lat: f64,
    /// Longitude, radians, east positive.
    pub lon: f64,
    /// Height above the ellipsoid, metres.
    pub height: f64,
}

impl Geodetic {
    #[inline]
    pub fn from_degrees(lat_deg: f64, lon_deg: f64, height: f64) -> Self {
        Self { lat: lat_deg.to_radians(), lon: lon_deg.to_radians(), height }
    }
}

/// Outward unit normal of the ellipsoid at a geodetic latitude/longitude.
#[inline]
pub fn surface_normal(lat: f64, lon: f64) -> DVec3 {
    let (sl, cl) = lat.sin_cos();
    let (so, co) = lon.sin_cos();
    DVec3::new(cl * co, cl * so, sl)
}

/// Local east/north/up unit vectors at a geodetic latitude/longitude.
pub fn enu_basis(lat: f64, lon: f64) -> (DVec3, DVec3, DVec3) {
    let (sl, cl) = lat.sin_cos();
    let (so, co) = lon.sin_cos();
    let east = DVec3::new(-so, co, 0.0);
    let north = DVec3::new(-sl * co, -sl * so, cl);
    let up = DVec3::new(cl * co, cl * so, sl);
    (east, north, up)
}

pub fn geodetic_to_ecef(g: Geodetic) -> DVec3 {
    let (sl, cl) = g.lat.sin_cos();
    let (so, co) = g.lon.sin_cos();
    let n = WGS84_A / (1.0 - WGS84_E2 * sl * sl).sqrt();
    DVec3::new((n + g.height) * cl * co, (n + g.height) * cl * so, (n * (1.0 - WGS84_E2) + g.height) * sl)
}

/// Inverse of [`geodetic_to_ecef`].
pub fn ecef_to_geodetic(p: DVec3) -> Geodetic {
    WGS84.geodetic(p)
}

/// Intersects the ray `origin + t * dir` with the WGS84 ellipsoid, as [`Ellipsoid::ray`] says.
pub fn ray_ellipsoid(origin: DVec3, dir: DVec3) -> Option<(f64, f64)> {
    WGS84.ray(origin, dir)
}

impl Ellipsoid {
    /// Both axes longer by so many metres. That is the surface of an Earth that is so much higher everywhere, but for a centimetre: of
    /// 8,848 m this is how much less it is halfway to a pole.
    pub fn raised(self, by: f64) -> Self {
        if by == 0.0 {
            return self; // to the bit
        }
        let (a, b) = (self.a + by, self.b + by);
        Self { a, b, e2: 1.0 - (b / a) * (b / a) }
    }

    /// Latitude, longitude and height of a place over this ellipsoid.
    ///
    /// Fixed-point iteration on the latitude; the error shrinks by ~e² (0.0067)
    /// per step, so the 12-step cap is far past f64 resolution for any point more
    /// than ~50 km from the Earth's centre. Known flaw: not valid near the centre
    /// (see docs/parts/geo.md).
    pub fn geodetic(&self, p: DVec3) -> Geodetic {
        let rho = (p.x * p.x + p.y * p.y).sqrt();
        if rho < 1e-9 {
            let lat = if p.z >= 0.0 { core::f64::consts::FRAC_PI_2 } else { -core::f64::consts::FRAC_PI_2 };
            return Geodetic { lat, lon: 0.0, height: p.z.abs() - self.b };
        }
        let lon = p.y.atan2(p.x);
        // Use whichever of the two height formulas is well conditioned.
        let height_at = |lat: f64| {
            let (sl, cl) = lat.sin_cos();
            let n = self.a / (1.0 - self.e2 * sl * sl).sqrt();
            (if cl.abs() > 0.5 { rho / cl - n } else { p.z / sl - n * (1.0 - self.e2) }, n)
        };
        let mut lat = p.z.atan2(rho * (1.0 - self.e2));
        for _ in 0..12 {
            let (height, n) = height_at(lat);
            let next = p.z.atan2(rho * (1.0 - self.e2 * n / (n + height)));
            let done = (next - lat).abs() < 1e-15;
            lat = next;
            if done {
                break;
            }
        }
        let (height, _) = height_at(lat);
        Geodetic { lat, lon, height }
    }

    /// Intersects the ray `origin + t * dir` with it.
    ///
    /// Returns the two parameters `(t_near, t_far)` (in units of `dir`), which may
    /// be negative; `None` when the line misses the ellipsoid.
    pub fn ray(&self, origin: DVec3, dir: DVec3) -> Option<(f64, f64)> {
        // Scale space so the ellipsoid becomes the unit sphere.
        let s = DVec3::new(1.0 / self.a, 1.0 / self.a, 1.0 / self.b);
        let o = origin.mul_elem(s);
        let d = dir.mul_elem(s);
        let a = d.dot(d);
        let b = o.dot(d);
        let c = o.dot(o) - 1.0;
        let disc = b * b - a * c;
        if disc < 0.0 {
            return None;
        }
        let sq = disc.sqrt();
        // Numerically stable roots (avoid cancellation in -b ± sq).
        let q = -(b + sq.copysign(b));
        let (t0, t1) = if q == 0.0 { (0.0, 0.0) } else { (q / a, c / q) };
        Some(if t0 <= t1 { (t0, t1) } else { (t1, t0) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defining_constants() {
        assert!((WGS84_B - 6_356_752.314_245_179).abs() < 1e-6);
        assert!((WGS84_E2 - 0.006_694_379_990_141_32).abs() < 1e-17);
    }

    #[test]
    fn known_points() {
        let p = geodetic_to_ecef(Geodetic::from_degrees(0.0, 0.0, 0.0));
        assert!((p - DVec3::new(WGS84_A, 0.0, 0.0)).length() < 1e-9);
        let p = geodetic_to_ecef(Geodetic::from_degrees(90.0, 0.0, 0.0));
        assert!((p - DVec3::new(0.0, 0.0, WGS84_B)).length() < 1e-6);
        let p = geodetic_to_ecef(Geodetic::from_degrees(0.0, 90.0, 1000.0));
        assert!((p - DVec3::new(0.0, WGS84_A + 1000.0, 0.0)).length() < 1e-6);
        // Published ECEF of 45°N 0°E on WGS84: X = Z-ish asymmetry from flattening.
        let p = geodetic_to_ecef(Geodetic::from_degrees(45.0, 0.0, 0.0));
        assert!((p.x - 4_517_590.878_85).abs() < 1e-3, "{}", p.x);
        assert!((p.z - 4_487_348.408_87).abs() < 1e-3, "{}", p.z);
    }

    #[test]
    fn round_trip_everywhere() {
        let heights = [-10_000.0, 0.0, 1.5, 8_848.0, 400_000.0, 35_786_000.0, 4.0e8];
        let mut worst = 0.0f64;
        for la in -18..=18 {
            for lo in -36..=36 {
                for &h in &heights {
                    let g = Geodetic::from_degrees(la as f64 * 5.0, lo as f64 * 5.0, h);
                    let p = geodetic_to_ecef(g);
                    let back = geodetic_to_ecef(ecef_to_geodetic(p));
                    worst = worst.max((p - back).length() / (1.0 + p.length() * 1e-7));
                }
            }
        }
        // Sub-micrometre near the surface, scaling with distance beyond.
        assert!(worst < 1e-6, "worst round-trip error {worst}");
    }

    #[test]
    fn geodetic_latitude_is_not_geocentric() {
        // At 45° geodetic, geocentric latitude is ~0.1924° smaller.
        let p = geodetic_to_ecef(Geodetic::from_degrees(45.0, 10.0, 0.0));
        let geocentric = p.z.atan2((p.x * p.x + p.y * p.y).sqrt()).to_degrees();
        assert!((45.0 - geocentric - 0.1924).abs() < 1e-3, "{geocentric}");
        let g = ecef_to_geodetic(p);
        assert!((g.lat.to_degrees() - 45.0).abs() < 1e-12);
        assert!((g.lon.to_degrees() - 10.0).abs() < 1e-12);
        assert!(g.height.abs() < 1e-8);
    }

    #[test]
    fn normal_is_perpendicular_to_surface() {
        for la in [-80.0f64, -30.0, 0.0, 12.5, 67.0] {
            for lo in [-170.0f64, -45.0, 0.0, 99.0] {
                let n = surface_normal(la.to_radians(), lo.to_radians());
                let d = 1e-6;
                let p = geodetic_to_ecef(Geodetic::from_degrees(la, lo, 0.0));
                let pe = geodetic_to_ecef(Geodetic::from_degrees(la, lo + d, 0.0));
                let pn = geodetic_to_ecef(Geodetic::from_degrees(la + d, lo, 0.0));
                assert!(n.dot((pe - p).normalize()).abs() < 1e-6);
                assert!(n.dot((pn - p).normalize()).abs() < 1e-6);
                let (e, nn, u) = enu_basis(la.to_radians(), lo.to_radians());
                assert!((e.cross(nn) - u).length() < 1e-14);
                assert!((u - n).length() < 1e-15);
            }
        }
    }

    #[test]
    fn ray_hits_equator_and_pole_at_exact_radii() {
        let (t0, t1) = ray_ellipsoid(DVec3::new(3.0 * WGS84_A, 0.0, 0.0), DVec3::new(-1.0, 0.0, 0.0)).unwrap();
        assert!((t0 - 2.0 * WGS84_A).abs() < 1e-6 && (t1 - 4.0 * WGS84_A).abs() < 1e-6);
        let (t0, _) = ray_ellipsoid(DVec3::new(0.0, 0.0, 2.0e7), DVec3::new(0.0, 0.0, -1.0)).unwrap();
        assert!((t0 - (2.0e7 - WGS84_B)).abs() < 1e-6);
        // Grazing just above the pole misses; just below hits.
        let dir = DVec3::new(1.0, 0.0, 0.0);
        assert!(ray_ellipsoid(DVec3::new(-1.0e7, 0.0, WGS84_B + 0.01), dir).is_none());
        assert!(ray_ellipsoid(DVec3::new(-1.0e7, 0.0, WGS84_B - 0.01), dir).is_some());
    }

    #[test]
    fn ray_near_root_is_stable_from_low_altitude() {
        // 2 m above the surface looking straight down: t must be 2 m to ~nm.
        let g = Geodetic::from_degrees(37.0, -122.0, 2.0);
        let p = geodetic_to_ecef(g);
        let down = -surface_normal(g.lat, g.lon);
        let (t0, _) = ray_ellipsoid(p, down).unwrap();
        assert!((t0 - 2.0).abs() < 1e-7, "{t0}");
    }
}
