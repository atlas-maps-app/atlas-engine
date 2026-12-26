//! Views of the northern lights through a phone's narrow pixels, and pictures of them out of an
//! image (`atlas_globe::aurora`) and without one. (Most other tests draw small pictures with a wide
//! lens, in which every pixel works out its own.)

use crate::aurora_reference::magnetic_pole;
use crate::reference::{srgb_oetf, tonemap_aces};
use crate::{SUN, light_of};
use atlas_camera::Camera;
use atlas_engine::{Engine, Settings, build_frame_under};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::{Geodetic, WGS84_A, ecef_to_geodetic, geodetic_to_ecef, ray_ellipsoid};
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_math::DVec3;
use std::f64::consts::FRAC_PI_2;

/// Air out of a table, and an aurora out of an image where that is fine enough.
pub const NIGHT: Features = Features::ATMOSPHERE.with(Features::AIR_TABLE).with(Features::AURORA).with(Features::AURORA_IMAGE);
/// The same without any air: then there is no table, and the image all the same.
pub const AIRLESS: Features = NIGHT.without(Features::ATMOSPHERE);
/// The angle that a pixel is wide, of a display 3,120 pixels high with a lens of a radian.
pub const PHONE: f64 = 3.2e-4;

/// Under a sun that leaves the whole northern oval in the dark.
pub struct Place {
    /// Metres above the ground.
    pub height: f64,
    /// Degrees from the magnetic pole, at magnetic midnight.
    pub colat: f64,
    /// The viewer looks so far to the right of the pole, and so far above the edge of the Earth. In
    /// radians.
    pub aside: f64,
    pub above: f64,
}

impl Place {
    /// What somebody sees from there, if a pixel is so wide.
    pub fn view(&self, size: (u32, u32), pixel: f64) -> View {
        let m = magnetic_pole();
        let sideways = m.cross(DVec3::X).normalize();
        let sun_dir = (sideways - m * 0.7).normalize();
        let night = (m * sun_dir.dot(m) - sun_dir).normalize();
        let colat = self.colat.to_radians();
        let up = m * colat.cos() + night * colat.sin();
        let from = geodetic_to_ecef(Geodetic { height: self.height, ..ecef_to_geodetic(up * WGS84_A) });
        let north = (m - up * up.dot(m)).normalize();
        let ahead = north * self.aside.cos() + north.cross(up) * self.aside.sin();
        let down = |angle: f64| ahead * angle.cos() - up * angle.sin();
        // Half of what is left, again and again, until the edge is found.
        let (mut sky, mut ground) = (-0.1, FRAC_PI_2);
        for _ in 0..50 {
            let middle = 0.5 * (sky + ground);
            let is_ground = ray_ellipsoid(from, down(middle)).is_some_and(|(near, _)| near > 0.0);
            *(if is_ground { &mut ground } else { &mut sky }) = middle;
        }
        let lens = 2.0 * (0.5 * pixel * f64::from(size.1)).atan();
        let camera = Camera::look_at(from, from + down(sky - self.above) * 1.0e6, up, lens);
        View { camera, width: size.0, height: size.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: NIGHT_EXPOSURE }
    }
}

/// As the engine draws it.
pub fn as_it_is(view: &View, sky: Sky, features: Features, tier: u8, output: OutputMode) -> Frame {
    let mut frame = Frame::new();
    build_frame_under(&mut frame, view, &sky, &Settings { features, tier, output }).expect("a frame");
    frame
}

/// The same picture with so many samples in every pixel, and no image of the aurora.
pub fn in_every_pixel(view: &View, sky: Sky, samples: u32, output: OutputMode) -> Frame {
    worked_out(as_it_is(view, sky, NIGHT, 3, output), sky, samples)
}

/// A picture of nothing but the globe, or of that and the ground's surface, with so many samples in every pixel, and no image of the
/// aurora.
pub fn worked_out(mut frame: Frame, sky: Sky, samples: u32) -> Frame {
    let mut packet = frame.packets()[0];
    (packet.key.spec[5], packet.key.spec[6], packet.key.spec[22]) = (1, samples, 0);
    packet.push[60..64].copy_from_slice(&atlas_globe::pack_sky(&sky).to_ne_bytes());
    let (air, target, ground, pieces) = (frame.air, frame.target, frame.ground, frame.pieces().to_vec());
    frame.reset();
    (frame.air, frame.target, frame.ground) = (air, target, ground);
    for piece in pieces {
        frame.push_piece(piece).expect("room");
    }
    frame.push(packet).expect("room");
    frame
}

/// The light of a picture that has just been drawn for [`OutputMode::LinearHdr`].
pub fn light(eng: &Engine) -> Vec<[f64; 3]> {
    let half = |b: &[u8]| f64::from(light_of([b[0], b[1]]));
    eng.pixels().chunks_exact(8).map(|p| [half(&p[0..2]), half(&p[2..4]), half(&p[4..6])]).collect()
}

/// What a display with 8 bits shows of light, in its steps, but not rounded to whole ones.
pub fn in_steps(light: &[f64; 3]) -> [f64; 3] {
    light.map(|c| 255.0 * srgb_oetf(tonemap_aces(c.max(0.0))))
}

/// The means of all blocks of `k` x `k` pixels of a picture that is so wide.
pub fn blocks(pixels: &[[f64; 3]], width: usize, k: usize) -> Vec<[f64; 3]> {
    let height = pixels.len() / width;
    let block = |x: usize, y: usize| {
        let inside = (0..k * k).map(|i| pixels[(y * k + i / k) * width + x * k + i % k]);
        inside.fold([0.0; 3], |sum: [f64; 3], p| [0, 1, 2].map(|c| sum[c] + p[c] / (k * k) as f64))
    };
    (0..height / k).flat_map(|y| (0..width / k).map(move |x| (x, y))).map(|(x, y)| block(x, y)).collect()
}

/// By how much the channel is off that is off the most.
pub fn off(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f64::max)
}
