//! Points of light in the sky, as they should look: where in a picture one stands, over which pixels
//! its light is spread, and how the sky is turned at a time. All in `f64`, and all of it another way
//! than the engine's.

use crate::reference::{project, screen_ray};
use crate::{Rng, SUN, source};
use atlas_camera::Camera;
use atlas_frame::{OutputMode, View};
use atlas_geo::Geodetic;
use atlas_geo::planets::Light;
use atlas_geo::stars::Stars;
use atlas_math::DVec3;
use std::f64::consts::PI;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The light of so many magnitudes, in units of the sun's, whose magnitude is -26.74 (Allen,
/// *Astrophysical Quantities*).
pub fn light_of(magnitude: f64) -> f64 {
    10f64.powf(-0.4 * (magnitude + 26.74))
}

pub fn view(camera: Camera, size: (u32, u32), sun_dir: DVec3) -> View {
    View { camera, width: size.0, height: size.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 }
}

/// A camera on the meridian of Greenwich, so many metres up, that looks north and so many degrees
/// up. (Degrees all, the field of view too.)
pub fn from(lat: f64, alt: f64, up: f64, fov: f64) -> Camera {
    Camera::from_geodetic(Geodetic::from_degrees(lat, 0.0, alt), 0.0, up.to_radians(), 0.0, fov.to_radians())
}

/// Far out, with the Earth behind it and the sun too, turned any way.
pub fn in_space(rng: &mut Rng, size: (u32, u32), fov: f64) -> View {
    let out = rng.direction();
    let camera = Camera::look_at(out * 2.0e7, out * 4.0e7 + rng.direction() * 5.0e6, rng.direction(), fov.to_radians());
    view(camera, size, -camera.forward())
}

/// How large a pixel is in the middle of the picture, in radians.
pub fn pixel_size(view: &View) -> f64 {
    2.0 * (view.camera.fov_y * 0.5).tan() / view.height as f64
}

/// The light that nobody sees any more, for a white of 1 (docs/parts/planets.md): half a step of 8 and of 10
/// bits where they are finest, and 0.004 cd/m^2 where white has 203. (It was 3e-4 for every output: in HDR
/// a faint point lost more of its light than there is to see.)
pub fn unseen(output: OutputMode) -> f64 {
    match output {
        OutputMode::SdrSrgb => 3.06e-4,
        OutputMode::SdrSrgb10 => 7.64e-5,
        _ => 1.97e-5,
    }
}

/// Red, green and blue of a pixel, in the smallest steps that it has.
pub fn codes(output: OutputMode, pixel: &[u8]) -> [f64; 3] {
    let word = || u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
    core::array::from_fn(|c| match output {
        // (Two halves that follow each other are one apart, and so are their bits.)
        OutputMode::LinearHdr => u16::from_le_bytes([pixel[2 * c], pixel[2 * c + 1]]) as f64,
        OutputMode::SdrSrgb => pixel[c] as f64,
        _ => (word() >> (10 * c) & 1023) as f64,
    })
}

/// How much light has to come from there, in units of the sun's, so that the brightest pixel is white.
pub fn light_for_white(view: &View, direction: DVec3) -> f64 {
    // (About a thousandth of it: far from the most that a screen has.)
    let light = 1.0e-3 * pixel_size(view).powi(2) / (view.sun_illuminance * view.exposure) as f64;
    light / Point::of(view, Light { direction, light, color: [100; 3] }).most
}

/// The glare that the eye has around a light: so many candela per square metre for every lux that comes
/// from there, at so many degrees from it. That is the part of what the International Commission on
/// Illumination published (CIE 135/1, 1999, by J. Vos and T. van den Berg) that is larger than all others
/// between about a minute of arc and a degree.
fn glare_at(degrees: f64) -> f64 {
    1.5e5 / (1.0 + (degrees / 0.045).powi(2)).powf(1.5)
}

/// How wide the pixel of an ordinary screen is for who sits in front of it, in degrees
/// (<https://www.w3.org/TR/css-values-3/#reference-pixel>).
const ORDINARY_PIXEL: f64 = 0.0213;

/// How much of a pixel the place of a light may be off, for what 32 bits leave out. (Of its direction they leave out
/// a thousandth of a pixel through a lens of half a degree.)
const LOST: f64 = 0.002;
/// A GPU puts the corners of its triangle on a grid of 1/16 of a pixel, or a finer one (`subPixelPrecisionBits`).
const CORNERS: f64 = 0.5 / 16.0;

/// A light at a place of the picture, in pixels from its upper left corner, and as it should look.
/// Everything as on the screen, where white is 1.
pub struct Point {
    pub light: Light,
    /// Where it is, how wide its bell is (one standard deviation), what a pixel right there would have, and
    /// how much of that nobody sees.
    pub at: (f64, f64),
    pub wide: f64,
    pub most: f64,
    pub unseen: f64,
    /// Red, green and blue of it. Nobody sees a colour in what is faint: it has all of it from four
    /// times white on.
    pub color: [f64; 3],
}

impl Point {
    pub fn of(view: &View, light: Light) -> Self {
        let at = project(view, view.camera.pos + light.direction * 1.0e12).expect("in front of the camera");
        // Half of what looks like a pixel. A screen's density is known to it in 15ths. But no less than 0.7
        // of the screen's own. (It was half of one there, and pulsated: planets.rs has a test for that.)
        let wide = (0.5 * (15.0 * view.density as f64).floor() / 15.0).max(0.7);
        // All that arrives, spread over the pixels, of which one at the side sees less of the sky
        // than one in the middle. Nothing is more than 2,000 times as bright as white.
        let sees = pixel_size(view).powi(2) * light.direction.dot(view.camera.forward()).powi(3);
        let most = light.light * (view.sun_illuminance * view.exposure) as f64 / (2.0 * PI * wide * wide * sees);
        let color = light.color.map(|share| 1.0 + (0.01 * share as f64 - 1.0) * (0.25 * most).min(1.0));
        Self { light, at, wide, most: most.min(2000.0), unseen: unseen(OutputMode::LinearHdr), color }
    }

    /// The same on another output than the numbers of a float target.
    pub fn on(self, output: OutputMode) -> Self {
        Self { unseen: unseen(output), ..self }
    }

    /// One that has so much in its middle.
    pub fn with(view: &View, (x, y): (f64, f64), most: f64, color: [u8; 3]) -> Self {
        let light = Light { direction: screen_ray(view, x, y).normalize(), light: 1.0, color };
        Self::of(view, Light { light: most * light_for_white(view, light.direction), ..light })
    }

    /// How much there is of its bell at a place, but for so little that nobody sees it.
    pub fn bell(&self, (x, y): (f64, f64)) -> f64 {
        let (dx, dy) = (x - self.at.0, y - self.at.1);
        (self.most * (-(dx * dx + dy * dy) / (2.0 * self.wide * self.wide)).exp() - self.unseen).max(0.0)
    }

    /// Its glare so many pixels from it, if so much of its light comes through the air: that of all that is
    /// more than white, and so cannot be shown. (But for what nobody sees.)
    pub fn glare(&self, pixels: f64, comes: f64) -> f64 {
        let (ordinary, bell) = (ORDINARY_PIXEL / (2.0 * self.wide), (0.5 * ORDINARY_PIXEL).to_radians());
        let lux = (self.most * comes - 1.0) * 2.0 * PI * bell * bell;
        (lux * glare_at(ordinary * pixels) - 2.0e-3).max(0.0)
    }

    /// How far from its middle somebody sees its light or its glare, in pixels. No number if nobody does.
    pub fn reach(&self) -> f64 {
        let bell = self.wide * (2.0 * (self.most / self.unseen).ln()).sqrt();
        let (mut glare, mut none) = (0.0, 100.0 * 2.0 * self.wide);
        while none - glare > 1.0e-3 {
            let middle = 0.5 * (glare + none);
            (glare, none) = if self.glare(middle, 1.0) > 0.0 { (middle, none) } else { (glare, middle) };
        }
        if glare > 0.0 { bell.max(glare) } else { bell }
    }

    /// The least and the most that the middle of a pixel may have of it, where nothing is in the way. Its place
    /// goes through numbers of 32 bits, and that is all that is lost of it. (It was up to a thirtieth of a pixel
    /// while a pixel had it from the corners of its triangle.) Only where it ends a pixel may be just beside them.
    pub fn in_pixel(&self, x: u32, y: u32) -> (f64, f64) {
        self.in_pixel_within(x, y, 0.0)
    }

    /// The same if its place is known to so many pixels only.
    pub fn in_pixel_within(&self, x: u32, y: u32, off: f64) -> (f64, f64) {
        let within = |off: f64| {
            let (bell, glare) = (self.bell_within(x, y, off), self.glare_within(x, y, off, 1.0));
            (bell.0 + glare.0, bell.1 + glare.1)
        };
        let ((least, most), at_its_end) = (within(off), within(off + CORNERS).0 == 0.0);
        (if at_its_end { 0.0 } else { least }, most)
    }

    /// The same of the bell alone.
    pub fn bell_within(&self, x: u32, y: u32, off: f64) -> (f64, f64) {
        let off = off + LOST;
        let shifts = (0..9).map(|n| (x as f64 + 0.5 + (n % 3 - 1) as f64 * off, y as f64 + 0.5 + (n / 3 - 1) as f64 * off));
        shifts.map(|place| self.bell(place)).fold((f64::MAX, 0.0), |(least, most), bell| (least.min(bell), most.max(bell)))
    }

    /// And of the glare, if so much of the light comes through the air.
    pub fn glare_within(&self, x: u32, y: u32, off: f64, comes: f64) -> (f64, f64) {
        let away = (x as f64 + 0.5 - self.at.0).hypot(y as f64 + 0.5 - self.at.1);
        let off = 1.5 * (off + LOST);
        (self.glare(away + off, comes), self.glare((away - off).max(0.0), comes))
    }
}

pub fn pixels((width, height): (u32, u32)) -> impl Iterator<Item = (u32, u32)> {
    (0..height).flat_map(move |y| (0..width).map(move |x| (x, y)))
}

/// Where the axes of the sky point in ECEF at a time: to where the sun was when spring began in the year
/// 2000, a quarter further along the equator of that year, and to its pole.
pub struct Heaven([DVec3; 3]);

impl Heaven {
    /// With every term of how the Earth's axis goes round that J. Lieske and others found (1977), by the
    /// formulas of J. Meeus (*Astronomical Algorithms*, chapter 21), and by the sidereal time that the
    /// International Astronomical Union had from 1982 on.
    pub fn at(unix: f64) -> Self {
        let days = unix / 86_400.0 - 10_957.5; // since 2000 January 1, 12h
        let t = days / 36_525.0;
        let turn = |[once, twice, thrice]: [f64; 3]| (t * (once + t * (twice + t * thrice)) / 3600.0).to_radians();
        let [zeta, z, theta] =
            [[2306.2181, 0.301_88, 0.017_998], [2306.2181, 1.094_68, 0.018_203], [2004.3109, -0.426_65, -0.041_833]].map(turn);
        let clock = (280.460_618_37 + 360.985_647_366_29 * days + 0.000_387_933 * t * t).rem_euclid(360.0).to_radians();
        let there = |ascension: f64, declination: f64| {
            let [(sin_a, cos_a), (sin_d, cos_d), (sin, cos)] = [ascension + zeta, declination, theta].map(f64::sin_cos);
            let (a, b, c) = (cos_d * sin_a, cos * cos_d * cos_a - sin * sin_d, sin * cos_d * cos_a + cos * sin_d);
            let (east, across) = (a.atan2(b) + z - clock, a.hypot(b));
            DVec3::new(across * east.cos(), across * east.sin(), c)
        };
        Self([there(0.0, 0.0), there(0.5 * PI, 0.0), there(0.0, 0.5 * PI)])
    }

    pub fn to_ecef(&self, direction: DVec3) -> DVec3 {
        self.0[0] * direction.x + self.0[1] * direction.y + self.0[2] * direction.z
    }

    pub fn from_ecef(&self, direction: DVec3) -> DVec3 {
        DVec3::new(self.0[0].dot(direction), self.0[1].dot(direction), self.0[2].dot(direction))
    }
}

/// The stars that ship, read as an application reads them.
pub fn shipped() -> &'static Stars {
    static STARS: OnceLock<Stars> = OnceLock::new();
    STARS.get_or_init(|| {
        let file = shipped_star_file();
        let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        atlas_gate::stars(&bytes, 1 << 20).expect("stars")
    })
}

pub fn shipped_star_file() -> PathBuf {
    source::root().join("assets/stars.lights")
}

/// What an engine is given of lights whose directions are by the equator of the year 2000.
pub fn stars_of(lights: &[Light]) -> Stars {
    let mut lights = lights.to_vec();
    lights.sort_by(|a, b| b.light.total_cmp(&a.light));
    Stars::new(lights.into_iter()).expect("stars")
}
