//! Points of light in the sky (`docs/parts/planets.md`): the globe's own triangle once more for each
//! of them, only smaller. What the pixels around it show of sky, sun and Moon they show again, and
//! its light with it.

use crate::{FAINTEST_WORD, POINTS_BYTES};
use atlas_frame::{Frame, FrameFull, MAX_DENSITY, View};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;

pub use atlas_geo::planets::Light;

/// How far a point's light spreads, as the standard deviation of a bell, in pixels of an ordinary
/// screen.
pub const SPREAD: f64 = 0.5;
/// But no bell is less than 0.7 pixels of this screen wide: while it moved over them, what the screen
/// makes of a narrower one would get brighter and darker again. So a screen counts as one with no
/// fewer pixels than this that look like one.
pub const COARSEST: f32 = 1.4;

/// Appends a packet for every light that can show in this picture. The last packet of the frame is
/// the globe's ([`crate::emit_with`]), for which `Features::PLANETS` was on.
///
/// This is the single place where a light's direction is narrowed to `f32`. There it is exact to
/// 0.02 seconds of arc.
pub fn emit(frame: &mut Frame, view: &View, lights: &[Light]) -> Result<(), FrameFull> {
    let Some(mut packet) = frame.packets().last().copied() else { return Ok(()) };
    // The light that nobody sees any more, for a white of 1. As much is taken from all of a point's
    // light, so that it ends without an edge.
    let faintest = f32::from_bits(packet.key.spec[FAINTEST_WORD]) as f64;
    // Pixels of this screen that look like one: a whole number of 15ths, as the shader gets it.
    let fine = (15.0 * if view.density >= COARSEST { view.density.min(MAX_DENSITY) } else { COARSEST }) as u8;
    let up = (view.camera.fov_y * 0.5).tan();
    let across = up * view.width as f64 / view.height as f64;
    // How wide the bell is, where a picture from which the eye is 1 away is `up` high above its middle.
    let wide = SPREAD * fine as f64 / 15.0 * 2.0 * up / view.height as f64;
    let around = 2.0 * core::f64::consts::PI * wide * wide;
    for light in lights {
        let axes = [view.camera.forward(), view.camera.right(), view.camera.up()];
        let [ahead, right, above] = axes.map(|axis| light.direction.dot(axis));
        // Away from the middle a pixel sees less of the sky, and gets more of the light. (No more
        // than there is any use for: the shader squares it. What is no number stays none, and is
        // not drawn.)
        let most = (light.light * view.sun_illuminance as f64 / (around * ahead.powi(3))).clamp(0.0, 1.0e9);
        // How far from it somebody sees its light. (If nobody does it is no number, and no place is
        // closer than that.)
        let reach = wide * (2.0 * (most * view.exposure as f64 / faintest).ln()).sqrt();
        let shows = |aside: f64, side: f64| (aside / ahead).abs() < side + reach;
        if ahead > 0.0 && shows(right, across) && shows(above, up) {
            let to = light.direction.mul_elem(DVec3::new(1.0, 1.0, WGS84_A / WGS84_B)).normalize() * most;
            let [red, green, blue] = light.color;
            packet.push_len = POINTS_BYTES as u8 - 16;
            packet.add_push_f32(&[to.x as f32, to.y as f32, to.z as f32, f32::from_bits(u32::from_le_bytes([red, green, blue, fine]))]);
            frame.push(packet)?;
        }
    }
    Ok(())
}
