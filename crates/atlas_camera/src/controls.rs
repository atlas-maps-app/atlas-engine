//! From held keys and pointer movement to [`FlyInput`]: pure logic, no
//! device, no clock. The caller says what is held and how much time passed.
//!
//! Movement eases in and out with a fixed time constant and is integrated
//! exactly over each step, so the path does not depend on the frame rate.
//! When everything has come to rest the input is exactly zero, and an
//! application can stop drawing ([`FlyControls::is_still`]).

use crate::{Camera, Flat, FlyConfig, FlyInput, Ground};
use atlas_geo::{ecef_to_geodetic, enu_basis};
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// What a person asks for while flying; each is held or it is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Motion {
    Forward,
    Back,
    Left,
    Right,
    Up,
    Down,
    TurnLeft,
    TurnRight,
    NoseUp,
    NoseDown,
    BankLeft,
    BankRight,
    /// Bring the horizon level.
    Level,
    Fast,
    Slow,
}

/// Turning speed with keys, radians per second.
pub const TURN_RATE: f64 = 0.9;
/// Time constant of easing in and out, seconds.
pub const EASING: f64 = 0.12;
/// Speed factors while [`Motion::Fast`] or [`Motion::Slow`] is held.
pub const FAST: f64 = 4.0;
pub const SLOW: f64 = 0.25;
/// Below this (as a fraction of full speed) a movement that is not held any
/// more has ended.
const REST: f64 = 1.0e-3;

// The six axes, in the order of `FlyControls::speed`.
const RIGHT: usize = 0;
const UP: usize = 1;
const FORWARD: usize = 2;
const YAW: usize = 3;
const PITCH: usize = 4;
const ROLL: usize = 5;

/// See the module documentation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlyControls {
    held: u32,
    /// Yaw and pitch asked for by dragging, not applied yet, radians.
    look: [f64; 2],
    /// Current speed on each axis, 1 = full.
    speed: [f64; 6],
}

impl FlyControls {
    pub fn set(&mut self, motion: Motion, held: bool) {
        let bit = 1 << motion as u32;
        if held { self.held |= bit } else { self.held &= !bit }
    }

    fn is_held(&self, motion: Motion) -> bool {
        self.held & (1 << motion as u32) != 0
    }

    /// Nothing is held any more (the window lost the keyboard).
    pub fn release_all(&mut self) {
        self.held = 0;
    }

    /// The pointer dragged the picture by `dx`, `dy` points (right, down) in
    /// a view `height` points high with the vertical field of view `fov_y`.
    /// What was under the pointer stays under it.
    pub fn drag(&mut self, dx: f64, dy: f64, height: f64, fov_y: f64) {
        let angle_per_point = 2.0 * (fov_y * 0.5).tan() / height.max(1.0);
        self.look[0] += dx * angle_per_point;
        self.look[1] += dy * angle_per_point;
    }

    /// A push forwards (+) or backwards (-) that dies away by itself: a turn
    /// of the wheel or a pinch. `1.0` covers about a tenth of the altitude.
    pub fn push(&mut self, amount: f64) {
        self.speed[FORWARD] += amount * 0.1 / EASING;
    }

    /// Nothing is held, nothing moves and nothing waits to be applied: every
    /// further step would leave the camera where it is.
    pub fn is_still(&self) -> bool {
        const PACE: u32 = 1 << Motion::Fast as u32 | 1 << Motion::Slow as u32;
        self.held & !PACE == 0 && self.look == [0.0; 2] && self.speed == [0.0; 6]
    }

    /// Advances by `dt` seconds and moves `camera`.
    pub fn step(&mut self, camera: &mut Camera, config: &FlyConfig, dt: f64) {
        self.step_over(&Flat, camera, config, dt);
    }

    /// The same over ground ([`Camera::fly_over`]).
    pub fn step_over(&mut self, ground: &dyn Ground, camera: &mut Camera, config: &FlyConfig, dt: f64) {
        let axis = |plus, minus| self.is_held(plus) as i32 as f64 - self.is_held(minus) as i32 as f64;
        let wanted = [
            axis(Motion::Right, Motion::Left),
            axis(Motion::Up, Motion::Down),
            axis(Motion::Forward, Motion::Back),
            axis(Motion::TurnLeft, Motion::TurnRight),
            axis(Motion::NoseUp, Motion::NoseDown),
            axis(Motion::BankRight, Motion::BankLeft),
        ];
        // Speed approaches what is wanted exponentially; `mean` is its exact
        // average over the step.
        let fade = (-dt / EASING).exp();
        let mut mean = [0.0; 6];
        for ((speed, wanted), mean) in self.speed.iter_mut().zip(wanted).zip(&mut mean) {
            let gap = *speed - wanted;
            *mean = if dt > 0.0 { wanted + gap * (EASING / dt) * (1.0 - fade) } else { 0.0 };
            *speed = wanted + gap * fade;
            if wanted == 0.0 && speed.abs() < REST {
                *speed = 0.0;
            }
        }
        let pace = match (self.is_held(Motion::Fast), self.is_held(Motion::Slow)) {
            (true, false) => FAST,
            (false, true) => SLOW,
            _ => 1.0,
        };
        let [yaw, pitch] = core::mem::take(&mut self.look);
        let mut roll = mean[ROLL] * TURN_RATE * dt;
        if self.is_held(Motion::Level) {
            if let Some(tilt) = level_roll(camera) {
                // As fast as banking by hand, and no further than level.
                let most = 2.0 * TURN_RATE * dt;
                roll += tilt.clamp(-most, most);
            }
        }
        let input = FlyInput {
            right: mean[RIGHT] * pace,
            up: mean[UP] * pace,
            forward: mean[FORWARD] * pace,
            yaw: yaw + mean[YAW] * TURN_RATE * dt,
            pitch: pitch + mean[PITCH] * TURN_RATE * dt,
            roll,
        };
        camera.fly_over(ground, &input, config, dt);
    }
}

/// The bank (as [`FlyInput::roll`]) that would bring the camera's horizon
/// level, or `None` when it looks straight up or down and has none.
pub fn level_roll(camera: &Camera) -> Option<f64> {
    let g = ecef_to_geodetic(camera.pos);
    let (_, _, vertical) = enu_basis(g.lat, g.lon);
    let (r, u) = (camera.right().dot(vertical), camera.up().dot(vertical));
    (r * r + u * u > 1.0e-6).then(|| r.atan2(u))
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_geo::Geodetic;
    use atlas_math::DVec3;
    use core::f64::consts::PI;

    const FOLLOW: FlyConfig = FlyConfig { speed_per_altitude: 1.0, min_speed: 5.0, min_altitude: Some(2.0), follow_ground: true };

    fn start(height: f64, pitch: f64) -> Camera {
        Camera::from_geodetic(Geodetic::from_degrees(12.0, 34.0, height), 0.7, pitch, 0.0, 0.8)
    }

    /// Heading-independent attitude: the forward and up axes' share of the
    /// vertical.
    fn attitude(c: &Camera) -> (f64, f64) {
        let g = ecef_to_geodetic(c.pos);
        let (_, _, vertical) = enu_basis(g.lat, g.lon);
        (c.forward().dot(vertical), c.right().dot(vertical))
    }

    #[test]
    fn the_path_does_not_depend_on_the_frame_rate() {
        // Forwards and turning for a second, a push, then coasting to rest.
        let fly = |fps: u32| {
            let (mut cam, mut ctl) = (start(5.0e5, -0.4), FlyControls::default());
            for frame in 0..fps * 3 {
                ctl.set(Motion::Forward, frame < fps);
                ctl.set(Motion::TurnLeft, frame < fps);
                if frame == fps {
                    ctl.push(1.0);
                }
                ctl.step(&mut cam, &FOLLOW, 1.0 / fps as f64);
            }
            assert!(ctl.is_still(), "{fps} fps: still moving two seconds after the last input");
            cam
        };
        let reference = fly(960);
        let travelled = (reference.pos - start(5.0e5, -0.4).pos).length();
        assert!(travelled > 3.0e5, "{travelled}");
        for (fps, most) in [(30, 0.02), (60, 0.01), (144, 0.005)] {
            let c = fly(fps);
            let off = (c.pos - reference.pos).length() / travelled;
            assert!(off < most, "{fps} fps: {:.2}% of the way off", off * 100.0);
            assert!((c.forward() - reference.forward()).length() < 0.02, "{fps} fps: looks elsewhere");
        }
    }

    /// Easing is integrated, not sampled: without the altitude's influence on
    /// the speed nothing is left that could depend on the frame rate.
    #[test]
    fn a_straight_flight_is_exact_at_any_frame_rate() {
        let straight = FlyConfig { speed_per_altitude: 0.0, min_speed: 1000.0, min_altitude: None, follow_ground: false };
        let from = start(5.0e5, 0.3).pos;
        for fps in [10, 30, 60, 144, 960] {
            let (mut cam, mut ctl) = (start(5.0e5, 0.3), FlyControls::default());
            ctl.set(Motion::Forward, true);
            for _ in 0..fps {
                ctl.step(&mut cam, &straight, 1.0 / fps as f64);
            }
            // Speed 1 - exp(-t/EASING) integrated over one second. (Only here
            // does sampling show: by the time the camera has come to rest,
            // what easing in lost has been made up by easing out.)
            let held = 1000.0 * (1.0 - EASING * (1.0 - (-1.0 / EASING).exp()));
            let flown = (cam.pos - from).length();
            assert!((flown - held).abs() < 1.0e-6, "{fps} fps: {flown} m after one second, not {held} m");
            ctl.release_all();
            for _ in 0..fps {
                ctl.step(&mut cam, &straight, 1.0 / fps as f64);
            }
            // The tail below `REST` is cut off.
            let flown = (cam.pos - from).length();
            assert!((flown - 1000.0).abs() < 2.0 * 1000.0 * REST * EASING, "{fps} fps: {flown} m in all");
        }
    }

    #[test]
    fn letting_go_ends_in_exact_rest() {
        let (mut cam, mut ctl) = (start(1.0e6, -0.5), FlyControls::default());
        assert!(ctl.is_still());
        for motion in [Motion::Forward, Motion::Up, Motion::Right, Motion::NoseUp, Motion::BankLeft, Motion::Fast] {
            ctl.set(motion, true);
        }
        assert!(!ctl.is_still());
        for _ in 0..30 {
            ctl.step(&mut cam, &FOLLOW, 1.0 / 60.0);
        }
        ctl.release_all();
        for _ in 0..120 {
            ctl.step(&mut cam, &FOLLOW, 1.0 / 60.0);
        }
        assert!(ctl.is_still());
        // From here on nothing moves, not by a rounding error either.
        let rest = cam;
        for _ in 0..100 {
            ctl.step(&mut cam, &FOLLOW, 1.0 / 60.0);
        }
        assert_eq!(cam, rest);
        // Opposite keys cancel; a pace key alone moves nothing.
        ctl.set(Motion::Left, true);
        ctl.set(Motion::Right, true);
        ctl.set(Motion::Slow, true);
        ctl.step(&mut cam, &FOLLOW, 0.5);
        assert_eq!(cam, rest);
    }

    #[test]
    fn following_the_ground_circles_the_earth_at_one_height_and_attitude() {
        for (height, pitch) in [(400.0, 0.0), (4.0e5, -0.3), (1.0e7, -1.2)] {
            let mut cam = start(height, pitch);
            let before = attitude(&cam);
            let up = FlyInput { right: 1.0, ..Default::default() };
            // Enough steps to go most of the way round (from low down: far).
            let mut turned = 0.0;
            for _ in 0..2000 {
                let from = cam.pos.normalize();
                cam.fly(&up, &FlyConfig { speed_per_altitude: 0.0, min_speed: 1.0e4, ..FOLLOW }, 1.0);
                turned += from.cross(cam.pos.normalize()).length().asin();
            }
            assert!(turned > 1.0, "{turned} radians");
            let h = ecef_to_geodetic(cam.pos).height;
            assert!((h - height).abs() < 1.0e-3 + 1.0e-9 * height, "height {height} became {h}");
            let after = attitude(&cam);
            assert!((after.0 - before.0).abs() < 1.0e-6 && (after.1 - before.1).abs() < 1.0e-6, "{before:?} became {after:?}");
        }
        // Without it, the same flight leaves the Earth along a straight line.
        let mut cam = start(400.0, 0.0);
        cam.fly(&FlyInput { right: 1.0, ..Default::default() }, &FlyConfig { min_speed: 1.0e6, follow_ground: false, ..FOLLOW }, 1.0);
        assert!(ecef_to_geodetic(cam.pos).height > 7.0e4);
    }

    #[test]
    fn climbing_is_climbing_when_following_the_ground() {
        let mut cam = start(1000.0, 0.5);
        let forward = FlyInput { forward: 1.0, ..Default::default() };
        cam.fly(&forward, &FlyConfig { speed_per_altitude: 0.0, min_speed: 100.0, ..FOLLOW }, 1.0);
        let h = ecef_to_geodetic(cam.pos).height;
        assert!((h - (1000.0 + 100.0 * 0.5f64.sin())).abs() < 1.0e-3, "{h}");
    }

    #[test]
    fn the_horizon_comes_level_and_the_view_stays() {
        for degrees in [-170.0, -90.0, -20.0, 5.0, 90.0, 179.0f64] {
            let mut cam = Camera::from_geodetic(Geodetic::from_degrees(-30.0, 140.0, 5000.0), 2.0, -0.4, degrees.to_radians(), 0.8);
            let forward = cam.forward();
            assert!((level_roll(&cam).unwrap() + degrees.to_radians()).abs() < 1.0e-9);
            let mut ctl = FlyControls::default();
            ctl.set(Motion::Level, true);
            for _ in 0..240 {
                ctl.step(&mut cam, &FOLLOW, 1.0 / 60.0);
            }
            let (_, bank) = attitude(&cam);
            assert!(bank.abs() < 1.0e-9, "{degrees} degrees of bank left {bank}");
            assert!((cam.forward() - forward).length() < 1.0e-9, "the view moved");
            let g = ecef_to_geodetic(cam.pos);
            assert!(cam.up().dot(enu_basis(g.lat, g.lon).2) > 0.0, "upside down");
        }
        // Straight down there is no horizon to level.
        assert_eq!(level_roll(&start(1000.0, -PI / 2.0)), None);
    }

    #[test]
    fn what_was_under_the_pointer_stays_under_it() {
        let (height, fov) = (600.0, 0.8);
        let mut cam = start(1.0e6, -0.8);
        let mut ctl = FlyControls::default();
        let grabbed: DVec3 = cam.forward();
        ctl.drag(24.0, -15.0, height, fov);
        ctl.step(&mut cam, &FOLLOW, 1.0 / 60.0);
        // Where the direction that was in the middle is seen now, in points
        // from the middle, right and down.
        let depth = grabbed.dot(cam.forward());
        let per_point = 2.0 * (fov * 0.5).tan() / height;
        let (x, y) = (grabbed.dot(cam.right()) / depth / per_point, -grabbed.dot(cam.up()) / depth / per_point);
        assert!((x - 24.0).abs() < 0.05 && (y + 15.0).abs() < 0.05, "dragged by (24, -15), moved by ({x}, {y})");
    }
}
