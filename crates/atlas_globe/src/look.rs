//! What there is to see from here, found out with a few rays on the CPU:
//! how bright it is, so that the exposure can follow as an eye does, and
//! whether the aurora's oval is in view, so that a still picture is drawn again
//! only when something in it moves. Nothing is read back from the GPU.

use atlas_frame::View;
use atlas_geo::{WGS84_A, ray_ellipsoid};
use atlas_math::DVec3;

/// Rays across and down.
const RAYS: (u32, u32) = (16, 10);
/// The exposure of a sunlit scene.
pub const DAY_EXPOSURE: f32 = 1.0;
/// The most that eyes adapt to the dark. The middle of a curtain is then a
/// sixth as bright as a white surface by day on an ordinary night (Kp 3), and
/// as bright as that in a storm (Kp 6).
pub const NIGHT_EXPOSURE: f32 = 1.0e6;
/// Geomagnetic north (docs/parts/aurora.md), as in shaders/globe.frag.
const DIPOLE: DVec3 = DVec3::new(0.047278, -0.152731, 0.987136);

/// See [`look`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Estimate of the brightest radiance in view, scene units, sun or sunlit
    /// air and ground; 0 when all of it is in the dark.
    pub brightest: f64,
    /// The aurora's oval may be in view.
    pub aurora: bool,
}

/// Radiance to expect over a place where the sun stands `sin_elevation` high.
/// By day ground and haze; at dusk what is left of the haze, which fades by
/// four orders of magnitude until the sun is ten degrees down.
fn brightness(sin_elevation: f64) -> f64 {
    const DUSK: f64 = -0.174; // sin(-10 degrees): the whole atmosphere is in the Earth's shadow
    if sin_elevation <= DUSK {
        0.0
    } else if sin_elevation < 0.1 {
        0.1 * 10f64.powf(4.0 * (sin_elevation - 0.1) / (0.1 - DUSK))
    } else {
        0.1 + 0.2 * (sin_elevation - 0.1)
    }
}

/// Looks around in `view`. `kp` is the activity of the aurora.
pub fn look(view: &View, kp: f32) -> Look {
    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height.max(1) as f64;
    let (right, up, forward) = (cam.right() * tan_x, cam.up() * tan_y, cam.forward());
    let mut out = Look { brightest: 0.0, aurora: false };
    // How far apart the rays are where they meet the Earth, at most, degrees.
    let apart = (2.0 * tan_y.max(tan_x) / RAYS.1 as f64 * cam.pos.length() / WGS84_A).min(0.5).to_degrees();
    let reach = 23.5 + 2.04 * kp.clamp(0.0, 9.0) as f64;
    for y in 0..RAYS.1 {
        for x in 0..RAYS.0 {
            let sx = (x as f64 + 0.5) / RAYS.0 as f64 * 2.0 - 1.0;
            let sy = 1.0 - (y as f64 + 0.5) / RAYS.1 as f64 * 2.0;
            let dir = (forward + right * sx + up * sy).normalize();
            // Where the ray meets the ground, or where it comes closest to it.
            let along = match ray_ellipsoid(cam.pos, dir) {
                Some((near, _)) if near > 0.0 => near,
                _ => (-cam.pos.dot(dir)).max(0.0),
            };
            let p = cam.pos + dir * along;
            let height = p.length() - WGS84_A;
            let place = p.normalize();
            if height < 100.0e3 {
                out.brightest = out.brightest.max(brightness(place.dot(view.sun_dir)));
            }
            // From below, the oval is seen up to 20 degrees away.
            let slack = apart + if cam.pos.length() < WGS84_A + 400.0e3 { 20.0 } else { 3.0 };
            let colat = place.dot(DIPOLE).abs().min(1.0).acos().to_degrees();
            out.aurora |= height < 330.0e3 && colat < reach + slack && colat > 14.0 - slack;
        }
    }
    out
}

/// Whether an aurora of this activity can be seen at this exposure at all:
/// whether the brightest one gets to half of the first step that an 8-bit
/// display shows above black. By day it does not, and need not be drawn.
pub fn aurora_shows(kp: f32, exposure: f32) -> bool {
    /// Radiance of a kilorayleigh of a curtain in green, the brightest channel.
    const GREEN: f64 = 5.866e-9;
    /// How much brighter than straight up under an average stretch it gets,
    /// seen along a curtain (docs/parts/aurora.md).
    const ALONG_A_CURTAIN: f64 = 80.0;
    const HALF_A_STEP: f64 = 0.5 / 255.0 / 12.92;
    let straight_up = 0.5 * 10f64.powf(0.25 * kp.clamp(0.0, 9.0) as f64) * GREEN;
    straight_up * ALONG_A_CURTAIN * exposure as f64 >= HALF_A_STEP
}

/// The exposure eyes settle at for this brightness: by day that of the day,
/// at dusk more, in the dark the most there is.
pub fn exposure_for(brightest: f64) -> f32 {
    (0.1 * DAY_EXPOSURE as f64 / brightest.max(1.0e-12)).clamp(DAY_EXPOSURE as f64, NIGHT_EXPOSURE as f64) as f32
}

/// Eyes that need a moment: exposure follows the light, quickly into bright
/// light and slowly into the dark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eyes {
    /// Natural logarithm of the exposure.
    log: f64,
}

impl Eyes {
    /// Seconds to cover about two thirds of the way, into light and into dark.
    const ADAPTATION: (f64, f64) = (0.15, 0.5);
    /// Smaller differences are none: 2%, one or two steps of a display.
    const SETTLED: f64 = 0.02;

    /// Eyes used to `exposure`.
    pub fn used_to(exposure: f32) -> Self {
        Self { log: (exposure.max(1.0e-6) as f64).ln() }
    }

    /// Lets `dt` seconds pass in light that calls for `exposure`. Returns
    /// whether the eyes are still adapting.
    pub fn adapt(&mut self, exposure: f32, dt: f64) -> bool {
        let goal = (exposure.max(1.0e-6) as f64).ln();
        let time = if goal < self.log { Self::ADAPTATION.0 } else { Self::ADAPTATION.1 };
        self.log = goal + (self.log - goal) * (-dt / time).exp();
        if (self.log - goal).abs() < Self::SETTLED {
            self.log = goal;
        }
        self.log != goal
    }

    pub fn exposure(&self) -> f32 {
        self.log.exp() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eyes_go_from_day_to_night_and_back_and_come_to_rest() {
        let mut eyes = Eyes::used_to(DAY_EXPOSURE);
        let mut last = eyes.exposure();
        let mut frames = 0;
        while eyes.adapt(NIGHT_EXPOSURE, 1.0 / 60.0) {
            assert!(eyes.exposure() > last, "darkness only opens the eyes further");
            (last, frames) = (eyes.exposure(), frames + 1);
            assert!(frames < 60 * 5, "still adapting after 5 s");
        }
        assert!((eyes.exposure() / NIGHT_EXPOSURE - 1.0).abs() < 1.0e-3 && frames > 60 * 2, "{frames} frames");
        // Into the light it takes less than two seconds, at any frame rate.
        for fps in [10, 144] {
            let mut e = eyes;
            let mut n = 0;
            while e.adapt(DAY_EXPOSURE, 1.0 / fps as f64) {
                n += 1;
            }
            assert!(n < 2 * fps, "{n} frames at {fps} per second");
            assert_eq!(e.exposure(), DAY_EXPOSURE);
        }
    }

    #[test]
    fn exposure_never_leaves_its_range() {
        for b in [0.0, 1.0e-300, 1.0e-6, 0.05, 0.1, 0.3, 1.0e9, f64::INFINITY] {
            let e = exposure_for(b);
            assert!((DAY_EXPOSURE..=NIGHT_EXPOSURE).contains(&e), "{b}: {e}");
        }
        assert_eq!(exposure_for(0.0), NIGHT_EXPOSURE);
        assert_eq!(exposure_for(0.1), DAY_EXPOSURE);
        // The estimate is continuous where its pieces meet.
        assert!((brightness(0.1 - 1e-9) - brightness(0.1)).abs() < 1.0e-6 && brightness(-0.174 + 1.0e-9) < 2.0e-5);
    }
}
