//! Where a place is on the planes in which surveys of the ground are made, in metres.
//!
//! **Switzerland, LV95** (EPSG 2056): an oblique Mercator projection of Bessel's ellipsoid, after the formulas and the numbers in
//! swisstopo's ["Formulas and constants"](https://www.swisstopo.admin.ch/dam/en/sd-web/c46Fz-MHIc3u/refsys-EN.pdf), chapters 1.4, 2 and 3. The
//! ellipsoid goes on a sphere, the sphere is turned so that Bern is on its equator, and that is unrolled. Bessel's ellipsoid is not where that of
//! WGS84 is: from the centre of the one to that of the other it is 787 m. So a place goes from one to the other as a point in space, and
//! its height has a part in where it comes down: some 2.5 cm for each thousand metres.
//!
//! **The Arctic** (EPSG 3413): the plane that touches a cone of 70 degrees north, seen from the South Pole, with 45 degrees west downwards. It
//! is a polar stereographic projection, variant B, after [EPSG guidance note 7-2](https://epsg.io/9829-method), on the ellipsoid of WGS84
//! itself.
//!
//! Both formulas are exact, and here they are worked out to less than a hundredth of a millimetre.

use atlas_gate::tiff::Plane;
use atlas_geo::{Geodetic, WGS84_A, WGS84_E2, ecef_to_geodetic, geodetic_to_ecef};
use atlas_math::DVec3;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

/// Bessel's ellipsoid of 1841: from its centre to the equator, and its first eccentricity squared.
const BESSEL_A: f64 = 6_377_397.155;
const BESSEL_E2: f64 = 0.006_674_372_230_614;
/// From the centre of Bessel's ellipsoid in CH1903+ to that of WGS84's.
const SHIFT: DVec3 = DVec3 { x: 674.374, y: 15.056, z: 405.346 };
/// The old observatory of Bern, in degrees on Bessel's ellipsoid, and where it is on the plane.
const BERN: [f64; 2] = [46.0 + 57.0 / 60.0 + 8.66 / 3600.0, 7.0 + 26.0 / 60.0 + 22.5 / 3600.0];
const BERN_AT: [f64; 2] = [2_600_000.0, 1_200_000.0];

/// Where the plane over the North Pole has the scale of the ground, and which way is down, in degrees.
const TRUE_AT: f64 = 70.0;
const DOWN: f64 = -45.0;

/// Where a place is on a plane: metres to the east (or to the right) and to the north (or up).
pub fn to_plane(plane: Plane, place: Geodetic) -> [f64; 2] {
    match plane {
        Plane::Swiss => {
            let place = over_bessel(geodetic_to_ecef(place) - SHIFT);
            Oblique::new().forth(place)
        }
        Plane::Arctic => {
            let (sin, cos) = (place.lon - DOWN.to_radians()).sin_cos();
            let far = from_the_pole() * (-isometric(place.lat, WGS84_E2)).exp();
            [far * sin, -far * cos]
        }
    }
}

/// The place at so many metres over the ellipsoid of WGS84 that is there on a plane.
pub fn from_plane(plane: Plane, at: [f64; 2], height: f64) -> Geodetic {
    match plane {
        Plane::Swiss => {
            let [lat, lon] = Oblique::new().back(at);
            // How far one ellipsoid is above the other is nearly the same at any height.
            let mut place = Geodetic { lat, lon, height };
            let mut found = place;
            for _ in 0..4 {
                found = ecef_to_geodetic(from_bessel(place) + SHIFT);
                place.height += height - found.height;
            }
            Geodetic { height, ..found }
        }
        Plane::Arctic => {
            let [right, up] = at;
            let far = right.hypot(up);
            let lat = if far == 0.0 { FRAC_PI_2 } else { latitude(-(far / from_the_pole()).ln(), WGS84_E2) };
            // Behind the pole it goes on at the other side.
            let lon = right.atan2(-up) + DOWN.to_radians();
            Geodetic { lat, lon: if lon < -std::f64::consts::PI { lon + std::f64::consts::TAU } else { lon }, height }
        }
    }
}

/// How far from the pole a place would be on the plane if its isometric latitude were 0.
fn from_the_pole() -> f64 {
    let (sin, cos) = TRUE_AT.to_radians().sin_cos();
    WGS84_A * cos / (1.0 - WGS84_E2 * sin * sin).sqrt() * isometric(TRUE_AT.to_radians(), WGS84_E2).exp()
}

/// The isometric latitude, on an ellipsoid: by as much as it grows the map grows that keeps all angles.
fn isometric(lat: f64, e2: f64) -> f64 {
    let e = e2.sqrt();
    lat.tan().asinh() - e * (e * lat.sin()).atanh()
}

/// The latitude whose isometric one this is.
fn latitude(isometric: f64, e2: f64) -> f64 {
    let e = e2.sqrt();
    // Each step leaves less than a hundredth of what is wrong.
    let mut sin = isometric.tanh();
    for _ in 0..10 {
        sin = (isometric + e * (e * sin).atanh()).tanh();
    }
    // (Near the pole the sine says little about the latitude, but its tangent does.)
    (isometric + e * (e * sin).atanh()).sinh().atan()
}

/// Longitude, latitude and height of a point in space over Bessel's ellipsoid.
fn over_bessel(p: DVec3) -> Geodetic {
    let out = p.x.hypot(p.y);
    let mut lat = p.z.atan2(out * (1.0 - BESSEL_E2));
    let across = |lat: f64| BESSEL_A / (1.0 - BESSEL_E2 * lat.sin() * lat.sin()).sqrt();
    // As with the latitude above.
    for _ in 0..10 {
        lat = (p.z + BESSEL_E2 * across(lat) * lat.sin()).atan2(out);
    }
    Geodetic { lat, lon: p.y.atan2(p.x), height: out * lat.cos() + p.z * lat.sin() - BESSEL_A * BESSEL_A / across(lat) }
}

/// The point in space of a place over Bessel's ellipsoid.
fn from_bessel(place: Geodetic) -> DVec3 {
    let (sin, cos) = place.lat.sin_cos();
    let across = BESSEL_A / (1.0 - BESSEL_E2 * sin * sin).sqrt();
    let out = (across + place.height) * cos;
    DVec3::new(out * place.lon.cos(), out * place.lon.sin(), (across * (1.0 - BESSEL_E2) + place.height) * sin)
}

/// From Bessel's ellipsoid to the plane, in the letters of the document.
struct Oblique {
    /// How much faster the longitude grows on the sphere.
    alpha: f64,
    /// The radius of the sphere.
    radius: f64,
    /// The latitude of Bern on the sphere.
    bern: f64,
    /// Between the isometric latitudes of both.
    k: f64,
}

impl Oblique {
    fn new() -> Self {
        let lat = BERN[0].to_radians();
        let (sin, cos) = lat.sin_cos();
        let alpha = (1.0 + BESSEL_E2 / (1.0 - BESSEL_E2) * cos.powi(4)).sqrt();
        let bern = (sin / alpha).asin();
        let radius = BESSEL_A * (1.0 - BESSEL_E2).sqrt() / (1.0 - BESSEL_E2 * sin * sin);
        Self { alpha, radius, bern, k: bern.tan().asinh() - alpha * isometric(lat, BESSEL_E2) }
    }

    fn forth(&self, place: Geodetic) -> [f64; 2] {
        let up = 2.0 * ((self.alpha * isometric(place.lat, BESSEL_E2) + self.k).exp().atan() - FRAC_PI_4);
        let (sin, cos) = (self.alpha * (place.lon - BERN[1].to_radians())).sin_cos();
        let along = sin.atan2(self.bern.sin() * up.tan() + self.bern.cos() * cos);
        let off = self.bern.cos() * up.sin() - self.bern.sin() * up.cos() * cos;
        [BERN_AT[0] + self.radius * along, BERN_AT[1] + self.radius * off.atanh()]
    }

    /// Latitude and longitude on the ellipsoid.
    fn back(&self, at: [f64; 2]) -> [f64; 2] {
        let (along, off) = ((at[0] - BERN_AT[0]) / self.radius, ((at[1] - BERN_AT[1]) / self.radius).tanh());
        // The cosine of the latitude that has this sine.
        let level = (1.0 - off * off).sqrt();
        let up = (self.bern.cos() * off + self.bern.sin() * level * along.cos()).asin();
        let turned = along.sin().atan2(self.bern.cos() * along.cos() - self.bern.sin() * off / level);
        [latitude((up.tan().asinh() - self.k) / self.alpha, BESSEL_E2), BERN[1].to_radians() + turned / self.alpha]
    }
}
