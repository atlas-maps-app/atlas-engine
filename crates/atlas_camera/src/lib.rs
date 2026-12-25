//! Free-fly camera: six degrees of freedom, no gimbal lock, no preferred
//! "up". Position is ECEF `f64` metres; orientation is a unit quaternion.
//!
//! Camera-local axes: +X right, +Y up, -Z forward (right-handed).
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod controls;
pub mod touch;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
pub use controls::{EASING, FAST, FlyControls, Motion, SLOW, TURN_RATE, level_roll};

use atlas_geo::{Geodetic, ecef_to_geodetic, enu_basis, geodetic_to_ecef};
use atlas_math::{DQuat, DVec3};

/// So many metres over the ground a camera is at least, wherever fingers or keys take it.
pub const LOWEST: f64 = 2.0;

/// Ground that is higher than the ellipsoid here and there: what keys and fingers have to know of it. All heights are metres over the ellipsoid.
pub trait Ground {
    /// How high the ground is that this camera sees in a direction, which is a unit vector. 0 if it sees none but the ellipsoid.
    fn seen(&self, camera: &Camera, direction: DVec3) -> f64;
    /// How high it is under the camera and so close beside it that this has to stay above that as well. `None`: there is no other ground than
    /// the ellipsoid anywhere, and nothing goes by it.
    fn under(&self, camera: &Camera) -> Option<f64>;
}

/// There is only the ellipsoid.
pub struct Flat;

impl Ground for Flat {
    fn seen(&self, _: &Camera, _: DVec3) -> f64 {
        0.0
    }

    fn under(&self, _: &Camera) -> Option<f64> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// ECEF position, metres.
    pub pos: DVec3,
    /// Camera-local to ECEF rotation.
    pub orient: DQuat,
    /// Vertical field of view, radians.
    pub fov_y: f64,
}

/// One step of user intent. Translation axes are fractions of the cruising
/// speed (see [`FlyConfig`]); rotations are radians to apply this step, about
/// the camera's own axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlyInput {
    pub right: f64,
    pub up: f64,
    pub forward: f64,
    /// Turn left (+) / right (-), about the camera's up axis.
    pub yaw: f64,
    /// Nose up (+) / down (-), about the camera's right axis.
    pub pitch: f64,
    /// Bank clockwise as seen from behind (+), about the forward axis.
    pub roll: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlyConfig {
    /// Speed as a fraction of the current altitude per second, so motion feels
    /// the same from orbit down to street level.
    pub speed_per_altitude: f64,
    /// Lower bound on speed, metres per second.
    pub min_speed: f64,
    /// When set, the camera is kept at least this high above the ellipsoid.
    pub min_altitude: Option<f64>,
    /// Fly around the Earth instead of past it: moving along the ground keeps
    /// the height, and the view turns with the ground, so what was level
    /// stays level. Off: straight lines through space.
    pub follow_ground: bool,
}

impl Default for FlyConfig {
    fn default() -> Self {
        Self { speed_per_altitude: 1.0, min_speed: 5.0, min_altitude: Some(2.0), follow_ground: false }
    }
}

impl Camera {
    /// Camera at `pos` looking at `target`. `up_hint` must not be parallel to
    /// the view direction.
    pub fn look_at(pos: DVec3, target: DVec3, up_hint: DVec3, fov_y: f64) -> Self {
        let f = (target - pos).normalize();
        let r = f.cross(up_hint).normalize();
        let u = r.cross(f);
        Self { pos, orient: DQuat::from_axes(r, u, -f), fov_y }
    }

    /// Camera at a geodetic position. `heading` is clockwise from north,
    /// `pitch` is up from the local horizon (-π/2 looks straight down),
    /// `roll` banks clockwise.
    pub fn from_geodetic(g: Geodetic, heading: f64, pitch: f64, roll: f64, fov_y: f64) -> Self {
        let (east, north, up) = enu_basis(g.lat, g.lon);
        let (sh, ch) = heading.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let level_fwd = north * ch + east * sh;
        let r = east * ch - north * sh;
        let f = level_fwd * cp + up * sp;
        let u = r.cross(f);
        let orient = DQuat::from_axes(r, u, -f).mul(DQuat::from_axis_angle(DVec3::Z, -roll));
        Self { pos: geodetic_to_ecef(g), orient, fov_y }
    }

    #[inline]
    pub fn right(&self) -> DVec3 {
        self.orient.rotate(DVec3::X)
    }
    #[inline]
    pub fn up(&self) -> DVec3 {
        self.orient.rotate(DVec3::Y)
    }
    #[inline]
    pub fn forward(&self) -> DVec3 {
        self.orient.rotate(-DVec3::Z)
    }

    /// Height above the WGS84 ellipsoid, metres.
    #[inline]
    pub fn altitude(&self) -> f64 {
        ecef_to_geodetic(self.pos).height
    }

    /// Whoever is in the ground, or less than [`LOWEST`] over it, is so high over it now. They go straight up, so a mountain stops nobody:
    /// it lifts them.
    pub fn lift(&mut self, ground: &dyn Ground) {
        let Some(under) = ground.under(self) else { return };
        let at = ecef_to_geodetic(self.pos);
        let least = under + LOWEST;
        // (Whoever has been lifted is there, whatever the last bits say. Else nobody would ever be at rest there.)
        if at.height < least - 1.0e-6 {
            self.pos = geodetic_to_ecef(Geodetic { height: least, ..at });
        }
    }

    /// Advances the camera by `dt` seconds of `input`.
    pub fn fly(&mut self, input: &FlyInput, cfg: &FlyConfig, dt: f64) {
        self.fly_over(&Flat, input, cfg, dt);
    }

    /// The same over ground: the speed goes by the height over that, and the camera stays above it.
    pub fn fly_over(&mut self, ground: &dyn Ground, input: &FlyInput, cfg: &FlyConfig, dt: f64) {
        // Rotations compose in the camera's own frame (post-multiplication),
        // so there is no gimbal lock and every attitude is reachable.
        let dq = DQuat::from_axis_angle(DVec3::Y, input.yaw)
            .mul(DQuat::from_axis_angle(DVec3::X, input.pitch))
            .mul(DQuat::from_axis_angle(DVec3::Z, -input.roll));
        self.orient = self.orient.mul(dq).normalize();

        let from = ecef_to_geodetic(self.pos);
        let height = from.height - ground.under(self).unwrap_or(0.0);
        let speed = (height.abs() * cfg.speed_per_altitude).max(cfg.min_speed);
        let step = (self.right() * input.right + self.up() * input.up + self.forward() * input.forward) * (speed * dt);
        self.pos += step;

        if cfg.follow_ground && step != DVec3::ZERO {
            let (_, _, old_vertical) = enu_basis(from.lat, from.lon);
            // The height changes by what the step climbs, not by the ground
            // curving away under a straight line.
            let to = Geodetic { height: from.height + step.dot(old_vertical), ..ecef_to_geodetic(self.pos) };
            self.pos = geodetic_to_ecef(to);
            // Turn the view as the vertical turned, the shortest way.
            let (_, _, vertical) = enu_basis(to.lat, to.lon);
            let axis = old_vertical.cross(vertical);
            let sin = axis.length();
            if sin > 0.0 {
                let turn = DQuat::from_axis_angle(axis * (1.0 / sin), sin.atan2(old_vertical.dot(vertical)));
                self.orient = turn.mul(self.orient).normalize();
            }
        }

        if let Some(min_alt) = cfg.min_altitude {
            let g = ecef_to_geodetic(self.pos);
            if g.height < min_alt {
                self.pos = geodetic_to_ecef(Geodetic { height: min_alt, ..g });
            }
        }
        self.lift(ground);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f64::consts::{FRAC_PI_2, PI};

    fn close(a: DVec3, b: DVec3, eps: f64) -> bool {
        (a - b).length() <= eps
    }

    #[test]
    fn look_at_builds_orthonormal_right_handed_basis() {
        let c = Camera::look_at(DVec3::new(2.0e7, 1.0e6, -3.0e6), DVec3::ZERO, DVec3::Z, 1.0);
        let (r, u, f) = (c.right(), c.up(), c.forward());
        assert!(close(f, (DVec3::ZERO - c.pos).normalize(), 1e-12));
        assert!(r.dot(u).abs() < 1e-12 && r.dot(f).abs() < 1e-12 && u.dot(f).abs() < 1e-12);
        assert!(close(r.cross(u), -f, 1e-12));
        assert!(u.dot(DVec3::Z) > 0.0);
    }

    #[test]
    fn from_geodetic_heading_pitch_roll() {
        let g = Geodetic::from_degrees(48.0, 11.0, 1000.0);
        let (east, north, up) = enu_basis(g.lat, g.lon);
        let c = Camera::from_geodetic(g, 0.0, 0.0, 0.0, 1.0);
        assert!(close(c.forward(), north, 1e-12) && close(c.right(), east, 1e-12) && close(c.up(), up, 1e-12));
        let c = Camera::from_geodetic(g, FRAC_PI_2, 0.0, 0.0, 1.0);
        assert!(close(c.forward(), east, 1e-12) && close(c.right(), -north, 1e-12));
        let c = Camera::from_geodetic(g, 0.0, -FRAC_PI_2, 0.0, 1.0);
        assert!(close(c.forward(), -up, 1e-12) && close(c.up(), north, 1e-12));
        // Positive roll banks clockwise: the right wing dips below the horizon.
        let c = Camera::from_geodetic(g, 0.0, 0.0, 0.3, 1.0);
        assert!(close(c.forward(), north, 1e-12));
        assert!(c.right().dot(up) < -0.29 && c.up().dot(east) > 0.29);
    }

    #[test]
    fn fly_rotations_are_local_and_reach_every_attitude() {
        let cfg = FlyConfig::default();
        let mut c = Camera::from_geodetic(Geodetic::from_degrees(0.0, 0.0, 1.0e6), 0.0, 0.0, 0.0, 1.0);
        let (r0, u0, f0) = (c.right(), c.up(), c.forward());
        // Yaw left 90°: forward becomes old -right.
        c.fly(&FlyInput { yaw: FRAC_PI_2, ..Default::default() }, &cfg, 0.0);
        assert!(close(c.forward(), -r0, 1e-12) && close(c.up(), u0, 1e-12));
        // Pitch up 90° in the *new* frame: forward becomes old up.
        c.fly(&FlyInput { pitch: FRAC_PI_2, ..Default::default() }, &cfg, 0.0);
        assert!(close(c.forward(), u0, 1e-12));
        // Roll a full turn in 1000 small steps returns to the same attitude
        // and stays unit length (no drift).
        let before = c;
        for _ in 0..1000 {
            c.fly(&FlyInput { roll: 2.0 * PI / 1000.0, ..Default::default() }, &cfg, 0.0);
        }
        assert!(close(c.forward(), before.forward(), 1e-10) && close(c.up(), before.up(), 1e-10));
        let q = c.orient;
        assert!(((q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w) - 1.0).abs() < 1e-14);
        let _ = f0;
    }

    #[test]
    fn fly_speed_scales_with_altitude_and_respects_floor() {
        let cfg = FlyConfig::default();
        let mut hi = Camera::from_geodetic(Geodetic::from_degrees(10.0, 20.0, 1.0e6), 0.0, 0.0, 0.0, 1.0);
        let mut lo = Camera::from_geodetic(Geodetic::from_degrees(10.0, 20.0, 100.0), 0.0, 0.0, 0.0, 1.0);
        let (p_hi, p_lo) = (hi.pos, lo.pos);
        let fwd = FlyInput { forward: 1.0, ..Default::default() };
        hi.fly(&fwd, &cfg, 0.01);
        lo.fly(&fwd, &cfg, 0.01);
        assert!(((hi.pos - p_hi).length() - 1.0e4).abs() < 1.0);
        assert!(((lo.pos - p_lo).length() - 1.0).abs() < 1e-3);
        // Diving at the ground stops at the floor.
        let mut c = Camera::from_geodetic(Geodetic::from_degrees(-33.0, 151.0, 50.0), 0.0, -FRAC_PI_2, 0.0, 1.0);
        for _ in 0..200 {
            c.fly(&fwd, &cfg, 0.1);
        }
        assert!((c.altitude() - 2.0).abs() < 1e-6, "{}", c.altitude());
        // With the floor off the camera may pass below the surface.
        let free = FlyConfig { min_altitude: None, ..cfg };
        for _ in 0..200 {
            c.fly(&fwd, &free, 0.1);
        }
        assert!(c.altitude() < 0.0);
    }
}
