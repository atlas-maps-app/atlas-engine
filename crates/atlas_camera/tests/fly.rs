//! What each input of `Camera::fly` does, from a place where every answer is
//! an axis of the coordinate system: above 0° N 0° E, level, facing north.
//! There "right" is east (+Y), "up" is away from the Earth (+X) and "forward"
//! is north (+Z). Expected attitudes are worked out by turning those three
//! vectors in their own planes, without quaternions.
#![forbid(unsafe_code)]

use atlas_camera::{Camera, FlyConfig, FlyInput, Ground};
use atlas_geo::{Geodetic, WGS84_A, geodetic_to_ecef};
use atlas_math::DVec3;
use core::f64::consts::FRAC_PI_2;

const NORTH: DVec3 = DVec3::Z;
const EAST: DVec3 = DVec3::Y;
const VERTICAL: DVec3 = DVec3::X;

/// Straight lines, no floor, and a speed of one altitude per second.
const FREE: FlyConfig = FlyConfig { speed_per_altitude: 1.0, min_speed: 5.0, min_altitude: None, follow_ground: false };
const STILL: FlyInput = FlyInput { right: 0.0, up: 0.0, forward: 0.0, yaw: 0.0, pitch: 0.0, roll: 0.0 };

fn facing_north(height: f64) -> Camera {
    Camera::from_geodetic(Geodetic::from_degrees(0.0, 0.0, height), 0.0, 0.0, 0.0, 1.0)
}

fn assert_axes(c: &Camera, right: DVec3, up: DVec3, forward: DVec3, what: &str) {
    for (axis, is, should) in [("right", c.right(), right), ("up", c.up(), up), ("forward", c.forward(), forward)] {
        let off = (is - should).length();
        assert!(off < 1e-12, "{what}: `{axis}` is {is:.4?}, not {should:.4?} ({off:.2e} off)");
    }
}

#[test]
fn the_starting_attitude_is_the_coordinate_axes() {
    let c = facing_north(1.0e6);
    assert_axes(&c, EAST, VERTICAL, NORTH, "level, facing north");
    assert!((c.pos - DVec3::X * (WGS84_A + 1.0e6)).length() < 1e-6);
}

#[test]
fn each_translation_input_moves_along_its_own_axis() {
    // 1000 km up at one altitude per second: 10 km in 10 ms.
    let moved = |input: FlyInput| {
        let mut c = facing_north(1.0e6);
        let from = c.pos;
        c.fly(&input, &FREE, 0.01);
        assert_axes(&c, EAST, VERTICAL, NORTH, "after moving without turning");
        c.pos - from
    };
    for (name, input, way) in [
        ("right", FlyInput { right: 1.0, ..STILL }, EAST),
        ("left", FlyInput { right: -1.0, ..STILL }, -EAST),
        ("up", FlyInput { up: 1.0, ..STILL }, VERTICAL),
        ("down", FlyInput { up: -1.0, ..STILL }, -VERTICAL),
        ("forward", FlyInput { forward: 1.0, ..STILL }, NORTH),
        ("back", FlyInput { forward: -1.0, ..STILL }, -NORTH),
    ] {
        let step = moved(input);
        assert!((step - way * 1.0e4).length() < 1e-3, "{name}: moved by {step:.1?} m, not by 10 km along {way:?}");
    }
    // Together they add up, each with its own share.
    let step = moved(FlyInput { right: 0.5, up: -0.25, forward: 0.125, ..STILL });
    let expected = EAST * 5000.0 - VERTICAL * 2500.0 + NORTH * 1250.0;
    assert!((step - expected).length() < 1e-3, "all three: moved by {step:.1?} m, not {expected:.1?}");
}

#[test]
fn each_rotation_input_turns_the_documented_way() {
    let turned = |input: FlyInput| {
        let mut c = facing_north(1.0e6);
        let from = c.pos;
        c.fly(&input, &FREE, 0.01);
        assert_eq!(c.pos, from, "turning moves nothing");
        c
    };
    let (s, k) = 0.3f64.sin_cos();
    // Yaw: the nose goes left (west), the right wing forward (north).
    assert_axes(&turned(FlyInput { yaw: 0.3, ..STILL }), EAST * k + NORTH * s, VERTICAL, NORTH * k - EAST * s, "yaw 0.3");
    // Pitch: the nose goes up, the top of the camera back (south).
    assert_axes(&turned(FlyInput { pitch: 0.3, ..STILL }), EAST, VERTICAL * k - NORTH * s, NORTH * k + VERTICAL * s, "pitch 0.3");
    // Roll, clockwise as seen from behind: the right wing dips, the top of
    // the camera goes right (east), the nose stays where it is.
    let rolled = turned(FlyInput { roll: 0.3, ..STILL });
    assert_axes(&rolled, EAST * k - VERTICAL * s, VERTICAL * k + EAST * s, NORTH, "roll 0.3");
    // The same bank as a camera that was placed with it.
    let placed = Camera::from_geodetic(Geodetic::from_degrees(0.0, 0.0, 1.0e6), 0.0, 0.0, 0.3, 1.0);
    assert_axes(&rolled, placed.right(), placed.up(), placed.forward(), "`fly` and `from_geodetic` bank the same way");
}

#[test]
fn one_step_yaws_then_pitches_then_rolls() {
    let (yaw, pitch, roll) = (0.5, 0.4, 0.3);
    let mut together = facing_north(1.0e6);
    together.fly(&FlyInput { yaw, pitch, roll, ..STILL }, &FREE, 0.01);

    // Each rotation is about an axis the one before has already turned.
    let turn = |a: DVec3, b: DVec3, angle: f64| (a * angle.cos() + b * angle.sin(), b * angle.cos() - a * angle.sin());
    let (right, up, forward) = (EAST, VERTICAL, NORTH);
    let (right, forward) = turn(right, forward, yaw); // the right wing towards the nose
    let (forward, up) = turn(forward, up, pitch); // the nose towards the top
    let (up, right) = turn(up, right, roll); // the top towards the right wing
    assert_axes(&together, right, up, forward, "yaw, pitch and roll in one step");

    // So one step is the same as three.
    let mut one_by_one = facing_north(1.0e6);
    for input in [FlyInput { yaw, ..STILL }, FlyInput { pitch, ..STILL }, FlyInput { roll, ..STILL }] {
        one_by_one.fly(&input, &FREE, 0.01);
    }
    assert_axes(&one_by_one, right, up, forward, "yaw, pitch and roll one after the other");

    // At right angles, to make the order plain: left, then up, is looking up
    // with the top of the camera pointing back east. The other way round
    // would be looking west.
    let mut c = facing_north(1.0e6);
    c.fly(&FlyInput { yaw: FRAC_PI_2, pitch: FRAC_PI_2, ..STILL }, &FREE, 0.01);
    assert_axes(&c, NORTH, EAST, VERTICAL, "a quarter turn left and a quarter turn up");
}

#[test]
fn a_step_that_turns_and_moves_flies_where_it_then_looks() {
    let mut c = facing_north(1.0e6);
    let from = c.pos;
    c.fly(&FlyInput { yaw: FRAC_PI_2, forward: 1.0, ..STILL }, &FREE, 0.01);
    let step = c.pos - from;
    assert!((step + EAST * 1.0e4).length() < 1e-3, "turned left and flew {step:.1?} m, not 10 km west");
}

#[test]
fn speed_below_the_surface_is_that_of_the_same_height_above() {
    // One altitude per second, whichever side of the surface: 1000 km deep
    // the camera makes 10 km in 10 ms, not the 5 cm of the lowest speed.
    for height in [1.0e6, -1.0e6, 2.0e3, -2.0e3] {
        let mut c = facing_north(height);
        let from = c.pos;
        c.fly(&FlyInput { forward: 1.0, ..STILL }, &FREE, 0.01);
        let step = c.pos - from;
        let expected = NORTH * (height.abs() * 0.01);
        assert!((step - expected).length() < 1e-3, "at height {height} m: moved by {step:.3?} m, not {expected:.3?}");
    }
}

/// Over ground the speed goes by the height over that, and nobody gets into it or closer than 2 m: neither whoever dives, nor whoever starts there.
#[test]
fn over_ground_the_height_counts_from_there() {
    struct High(f64);
    impl Ground for High {
        fn seen(&self, _: &Camera, _: DVec3) -> f64 {
            self.0
        }
        fn under(&self, _: &Camera) -> Option<f64> {
            Some(self.0)
        }
    }
    let gone = |height: f64, ground: f64| {
        let mut c = facing_north(height);
        let from = c.pos;
        c.fly_over(&High(ground), &FlyInput { forward: 1.0, ..STILL }, &FREE, 0.01);
        (c.pos - from).length()
    };
    assert!((gone(5000.0, 4000.0) - 10.0).abs() < 1e-6 && (gone(5000.0, 0.0) - 50.0).abs() < 1e-6);
    assert!((gone(4002.0, 4000.0) - 0.05).abs() < 1e-6, "5 m a second at least");
    let mut c = facing_north(5000.0);
    for _ in 0..100 {
        c.fly_over(&High(4000.0), &FlyInput { up: -1.0, ..STILL }, &FREE, 0.1);
        assert!(c.altitude() > 4002.0 - 1e-5);
    }
    assert!((c.altitude() - 4002.0).abs() < 1e-5, "{}", c.altitude());
    // Down in it, on it, and well over it: only the first two are lifted, and just once.
    for (height, wanted) in [(-300.0, 4002.0), (4001.0, 4002.0), (4003.0, 4003.0)] {
        let mut c = facing_north(height);
        c.lift(&High(4000.0));
        let lifted = c;
        c.lift(&High(4000.0));
        assert!((c.altitude() - wanted).abs() < 1e-6 && c == lifted && c.orient == facing_north(height).orient);
    }
    // And so it is anywhere, though the last bit of a height comes out in one way here and in another one there.
    for n in 0..500 {
        let n = f64::from(n);
        let mut c = Camera { pos: geodetic_to_ecef(Geodetic::from_degrees(0.35 * n - 88.0, 0.71 * n, 3000.0)), ..facing_north(0.0) };
        c.lift(&High(4000.0));
        let lifted = c;
        c.lift(&High(4000.0));
        assert_eq!(c, lifted, "it is never at rest");
    }
}
