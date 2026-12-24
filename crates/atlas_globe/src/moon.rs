//! The Moon as the globe's program gets it: in which direction it is, how large, how bright, and
//! how much light it throws on the Earth. What is behind the numbers: docs/parts/moon.md.

use crate::look::unseen;
use atlas_frame::{OutputMode, View};
use atlas_geo::moon::MOON_RADIUS;
use atlas_geo::planets::Light;
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// The Moon, seen from the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moon {
    /// The direction to its middle (ECEF), a unit vector.
    pub towards: DVec3,
    /// The sine of its angular radius.
    pub radius: f64,
    /// Its radiance in scene units where viewer and sun stand equally high above its ground: at
    /// full Moon everywhere, at other times in a line down the middle of what is lit.
    pub radiance: f64,
    /// All of its light, as if it came from one place: from the middle of what is lit.
    pub light: Light,
}

/// How bright the full Moon is where the sun stands overhead, if a white surface there is 1: its
/// geometric albedo.
const ALBEDO: f64 = 0.1218;

/// How much of the light of the full Moon the whole Moon has, for the cosine of its phase angle:
/// 0.026 magnitudes less for a degree, and 4e-9 times its fourth power (Allen).
#[inline(never)]
fn light_at(full: f64) -> f64 {
    let phase = full.acos();
    (-1.372_05 * phase - 0.039_703_3 * phase.powi(4)).exp()
}

/// The light that a Moon at `place` (ECEF metres) throws on the Earth: where it comes from, a unit
/// vector, and how much of the sun's illuminance it has. Both as on the ground below the viewer: the
/// Moon is so near that on the other side of the Earth it is two degrees beside that.
#[inline(never)]
pub fn moonlight(view: &View, place: DVec3) -> (DVec3, f64) {
    let way = place - view.camera.pos.normalize() * WGS84_A;
    let distance = way.length();
    let from = way * (1.0 / distance);
    let full = -from.dot(view.sun_dir).clamp(-1.0, 1.0);
    (from, ALBEDO * light_at(full) * (MOON_RADIUS / distance).min(1.0).powi(2))
}

/// The same for the shader's push-constant block, narrowed to `f32`: the direction in unit space, and
/// the share. If nobody would see that light at this exposure, there is none, and it comes from
/// where the sun is: then the shader finds it behind the Earth wherever it looks, and goes on.
pub fn pack_moonlight(view: &View, place: DVec3, output: OutputMode) -> [f32; 4] {
    let (from, share) = moonlight(view, place);
    // How bright a white surface is in it.
    let white = share * view.sun_illuminance as f64 / core::f64::consts::PI * view.exposure as f64;
    let (from, share) = if white > unseen(output) { (from, share) } else { (view.sun_dir, 0.0) };
    let v = from.mul_elem(DVec3::new(1.0, 1.0, WGS84_A / WGS84_B)).normalize();
    [v.x as f32, v.y as f32, v.z as f32, share as f32]
}

impl Moon {
    /// The Moon as it looks from this view if its middle is at `place` (ECEF metres). `None` from
    /// inside it, and if the place is none.
    pub fn seen(view: &View, place: DVec3) -> Option<Self> {
        let way = place - view.camera.pos;
        let distance = way.length();
        // (Nor if the distance is no number.)
        if distance > MOON_RADIUS && distance < f64::INFINITY {
            let towards = way * (1.0 / distance);
            // The cosine of the phase angle, 1 at full Moon. The sun is so far away that from the Moon
            // it is in the same direction as from here, to a sixth of a degree.
            let full = -towards.dot(view.sun_dir).clamp(-1.0, 1.0);
            // By how much the light of the whole Moon has gone down since then.
            let light = light_at(full);
            // How much that of a ball of the same dust has (Lommel and Seeliger).
            let (sin, cos) = ((0.5 - 0.5 * full).sqrt().max(1.0e-9), (0.5 + 0.5 * full).sqrt().max(1.0e-9));
            let of_a_ball = 1.0 - sin * sin / cos * ((1.0 + cos) / sin).ln();
            // Shortly before new Moon the first is more than the thin crescent would have if it were as
            // bright as the full Moon.
            let brightness = if light < of_a_ball { light / of_a_ball } else { 1.0 };
            let radiance = ALBEDO * brightness * view.sun_illuminance as f64 / core::f64::consts::PI;
            let radius = MOON_RADIUS / distance;
            // 0.8 of its radius beside its own middle for a thin crescent, 0.57 at half Moon, and always within
            // 0.05 of where it is. (So this is as good as a unit vector.)
            let direction = towards + (view.sun_dir + towards * full) * (0.4 * radius / cos);
            let light = Light { direction, light: ALBEDO * light * radius * radius, color: [100; 3] };
            return Some(Self { towards, radius, radiance, light });
        }
        None
    }

    /// For the shader's push-constant block. Here its numbers are narrowed to `f32`.
    pub fn pack(&self) -> [f32; 4] {
        let v = self.towards * self.radius;
        [v.x as f32, v.y as f32, v.z as f32, self.radiance as f32]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_camera::Camera;
    use core::f64::consts::PI;

    /// The Moon at this distance from a camera out in space, so many degrees after full.
    fn moon(distance: f64, phase: f64) -> Option<Moon> {
        let (sin, cos) = phase.to_radians().sin_cos();
        let camera = Camera::look_at(DVec3::new(0.0, 0.0, 9.0e7), DVec3::ZERO, DVec3::X, 0.8);
        let place = camera.pos + DVec3::X * distance;
        let sun_dir = DVec3::new(-cos, sin, 0.0);
        let view = View { camera, width: 64, height: 48, density: 1.0, sun_dir, sun_illuminance: 3.0, exposure: 7.0 };
        Moon::seen(&view, place)
    }

    #[test]
    fn it_is_as_large_as_it_is_near() {
        for distance in [1.738e6, 1.0e7, 384_400.0e3, 1.0e12] {
            let moon = moon(distance, 40.0).unwrap();
            assert_eq!((moon.towards, moon.radius), (DVec3::X, 1_737_400.0 / distance));
            let packed = moon.pack();
            assert_eq!(packed, [moon.radius as f32, 0.0, 0.0, moon.radiance as f32], "its length is its size");
        }
    }

    #[test]
    fn where_there_is_no_moon_to_see_there_is_none() {
        for distance in [0.0, 1.0, 1_737_400.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.0e200] {
            assert_eq!(moon(distance, 40.0), None, "{distance} m");
        }
    }

    #[test]
    fn it_has_a_published_brightness_at_every_phase() {
        let radiance = |phase| moon(384_400.0e3, phase).unwrap().radiance;
        let full = 0.1218 * 3.0 / PI;
        assert!((radiance(0.0) / full - 1.0).abs() < 1.0e-9);
        // A half Moon has 1/11 of the light of the full one (Allen: 0.026 * 90 + 4e-9 * 90^4
        // magnitudes), and a half-lit ball of dust 0.3768 of a full one, 1 - ln(1 + sqrt 2) / sqrt 2.
        let half = 10f64.powf(-0.4 * (0.026 * 90.0 + 4.0e-9 * 90f64.powi(4)));
        let of_a_ball = 1.0 - (1.0 + 2f64.sqrt()).ln() / 2f64.sqrt();
        assert!((radiance(90.0) / full - half / of_a_ball).abs() < 1.0e-5, "{}", radiance(90.0) / full);
        // It fades from full Moon on, and is never brighter, nor nothing nor no number, up to the
        // thinnest crescent and in an eclipse.
        for tenths in 1..=1800 {
            let radiance = radiance(tenths as f64 / 10.0);
            assert!(radiance > 0.0 && radiance <= full, "{tenths}: {radiance}");
        }
        assert!(radiance(30.0) > radiance(60.0) && radiance(60.0) > radiance(90.0));
    }
}
