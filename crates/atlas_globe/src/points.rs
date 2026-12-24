//! Points of light in the sky (`docs/parts/planets.md` and `stars.md`): the globe's own triangle once
//! more for each of them, only smaller. What the pixels around it show of sky, sun and Moon they show
//! again, and its light with it.

use crate::{FAINTEST_WORD, POINTS_BYTES};
use atlas_frame::{DrawPacket, Frame, FrameFull, MAX_DENSITY, View};
use atlas_math::DQuat;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

pub use atlas_geo::planets::Light;
pub use atlas_geo::stars::Stars;

/// How far a point's light spreads, as the standard deviation of a bell, in pixels of an ordinary
/// screen.
pub const SPREAD: f64 = 0.5;
/// But no bell is less than 0.7 pixels of this screen wide: while it moved over them, what the screen
/// makes of a narrower one would get brighter and darker again. So a screen counts as one with no
/// fewer pixels than this that look like one.
pub const COARSEST: f32 = 1.4;
/// How far the glare of a light reaches that is as bright as white, in widths of its bell. That grows as
/// the cube root of how bright it is. Follows from `DAZZLES` in shaders/globe.vert.
const GLARE: f64 = 10.4;
/// Who is closer than this to standing beside the viewer, neither ahead nor behind, is taken for as far ahead as this: the
/// shader does so with its place in the picture. (With a wide lens the picture flashed while the Moon passed there.)
const HARDLY_AHEAD: f64 = 1.0e-3;
/// No point is more than so many times as bright as white (likewise).
const BRIGHTEST: f64 = 2000.0;

/// What the points of a picture have in common.
struct Points {
    /// The light that nobody sees any more, for a white of 1. As much is taken from all of a point's
    /// light, so that it ends without an edge.
    faintest: f64,
    /// Pixels of this screen that look like one: a whole number of 15ths, as the shader gets it.
    fine: u8,
    /// Half of the picture's width and of its height, for who is 1 away from its middle.
    half: [f64; 2],
    /// How wide the bell is there.
    wide: f64,
    /// Over how much of the sky, in steradians, the light of a point is spread in the middle of the
    /// picture, as if all of it were as bright as the brightest pixel is.
    around: f64,
}

impl Points {
    fn of(view: &View, globe: &DrawPacket) -> Self {
        let fine = (15.0 * if view.density >= COARSEST { view.density.min(MAX_DENSITY) } else { COARSEST }) as u8;
        let up = (view.camera.fov_y * 0.5).tan();
        let wide = SPREAD * fine as f64 / 15.0 * 2.0 * up / view.height as f64;
        Self {
            faintest: f32::from_bits(globe.key.spec[FAINTEST_WORD]) as f64,
            fine,
            half: [up * view.width as f64 / view.height as f64, up],
            wide,
            around: 2.0 * core::f64::consts::PI * wide * wide,
        }
    }
}

/// A light as the shader gets it, if it can show in this picture or its glare can. That of the Moon has a
/// disc, and no end to how bright it is.
///
/// This is the single place where a light's direction is narrowed to `f32`. There it is exact to
/// 0.02 seconds of arc.
pub(crate) fn pack(view: &View, globe: &DrawPacket, light: &Light, moon: bool) -> Option<[f32; 4]> {
    let Points { faintest, fine, half, wide, around } = Points::of(view, globe);
    let [ahead, right, above] = [view.camera.forward(), view.camera.right(), view.camera.up()].map(|axis| light.direction.dot(axis));
    let depth = ahead.max(HARDLY_AHEAD);
    // Away from the middle a pixel sees less of the sky, and gets more of the light. (No more
    // than there is any use for: the shader squares it. What is no number stays none, and is
    // not drawn.)
    let most = (light.light * view.sun_illuminance as f64 / (around * depth.powi(3))).clamp(0.0, 1.0e9);
    // How far from it somebody sees its light, and the glare of what is more than white. (If nobody
    // does it is no number, and no place is closer than that.)
    let bright = most * view.exposure as f64;
    let end = if moon { bright } else { bright.min(BRIGHTEST) };
    let reach = wide * if bright > 1.0 { GLARE * end.powf(1.0 / 3.0) } else { (2.0 * (bright / faintest).ln()).sqrt() };
    let shows = |aside: f64, half: f64| (aside / depth).abs() < half + reach;
    if ahead > 0.0 && shows(right, half[0]) && shows(above, half[1]) {
        let to = light.direction * most;
        let [red, green, blue] = light.color;
        let look = [red, green, blue, if moon { fine + 128 } else { fine }];
        return Some([to.x as f32, to.y as f32, to.z as f32, f32::from_bits(u32::from_le_bytes(look))]);
    }
    None
}

/// Appends a packet for every light that can show in this picture. The last packet of the frame is
/// the globe's ([`crate::emit_with`]), for which `Features::PLANETS` was on.
pub fn emit(frame: &mut Frame, view: &View, lights: &[Light]) -> Result<(), FrameFull> {
    let Some(mut packet) = frame.packets().last().copied() else { return Ok(()) };
    for light in lights {
        if let Some(numbers) = pack(view, &packet, light, false) {
            packet.push_len = POINTS_BYTES as u8 - 16;
            packet.add_push_f32(&numbers);
            frame.push(packet)?;
        }
    }
    Ok(())
}

/// Appends one packet for all stars that can show in this picture, if any can. The last packet of the
/// frame is the globe's, or that of a planet ([`emit`]), and `Features::STARS` was on for it.
/// `to_ecef` is how the sky is turned (`atlas_geo::stars::to_ecef`).
///
/// This is the single place where that is narrowed to `f32`: to 0.03 seconds of arc. All else is up to
/// the GPU, which leaves out the stars that are not in the picture, or behind the Earth.
pub fn emit_stars(frame: &mut Frame, view: &View, stars: &Stars, to_ecef: DQuat) -> Result<(), FrameFull> {
    let Some(mut packet) = frame.packets().last().copied() else { return Ok(()) };
    let Points { faintest, fine, half: [across, up], around, .. } = Points::of(view, &packet);
    // Where a pixel gets the most of a star's light, in the picture's corner, it would be nothing.
    let corner = 1.0 / (1.0 + across * across + up * up).sqrt();
    let nothing = faintest * around * corner.powi(3) / (view.sun_illuminance as f64 * view.exposure as f64);
    let count = stars.brighter_than(nothing);
    let long = (fine as f64 / 15.0).sqrt();
    let turn = [to_ecef.x, to_ecef.y, to_ecef.z, to_ecef.w].map(|part| (part * long) as f32);
    if count == 0 || turn.iter().any(|part| !part.is_finite()) {
        return Ok(());
    }
    (packet.first_vertex, packet.vertex_count) = (3, 3 * count as u32);
    packet.push_len = POINTS_BYTES as u8 - 16;
    packet.add_push_f32(&turn);
    frame.push(packet)
}
