//! Fingers on the picture, judged by where things are seen: every place is projected here, by the
//! rules of a pinhole and with nothing of the crate's own but the camera itself.
#![forbid(unsafe_code)]

use atlas_camera::touch::{Finger, GLIDE, HIGHEST, Hand, LOWEST, View};
use atlas_camera::{Camera, Ground, level_roll};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, ecef_to_geodetic, enu_basis, geodetic_to_ecef};
use atlas_math::DVec3;
use core::f64::consts::{FRAC_PI_2, PI, TAU};

/// A phone, held upright and on its side, in points.
const UPRIGHT: View = (400.0, 880.0);
const ASIDE: View = (880.0, 400.0);

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    /// Between `from` and `to`.
    fn real(&mut self, from: f64, to: f64) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        from + (to - from) * ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Points along the tangent of an angle of 45 degrees.
fn focal(camera: &Camera, view: View) -> f64 {
    view.1 * 0.5 / (camera.fov_y * 0.5).tan()
}

/// Where a direction is seen: points to the right and down from the upper left corner.
fn seen_towards(camera: &Camera, view: View, direction: DVec3) -> (f64, f64) {
    let depth = direction.dot(camera.forward());
    assert!(depth > 0.0, "behind the camera");
    let k = focal(camera, view) / depth;
    (view.0 * 0.5 + direction.dot(camera.right()) * k, view.1 * 0.5 - direction.dot(camera.up()) * k)
}

fn seen(camera: &Camera, view: View, ground: DVec3) -> (f64, f64) {
    seen_towards(camera, view, ground - camera.pos)
}

/// The ray through a place of the picture, as a unit vector.
fn ray(camera: &Camera, view: View, (x, y): (f64, f64)) -> DVec3 {
    let f = focal(camera, view);
    (camera.forward() * f + camera.right() * (x - view.0 * 0.5) - camera.up() * (y - view.1 * 0.5)).normalize()
}

/// The ground at a place of the picture, found by going along the ray, and the sine of the angle
/// under which it is seen there.
fn ground(camera: &Camera, view: View, place: (f64, f64)) -> Option<(DVec3, f64)> {
    let ray = ray(camera, view, place);
    let axes = DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B);
    let (o, d) = (camera.pos.mul_elem(axes), ray.mul_elem(axes));
    let (a, b, c) = (d.dot(d), o.dot(d), o.dot(o) - 1.0);
    let root = b * b - a * c;
    if root < 0.0 || b > 0.0 {
        return None;
    }
    let hit = camera.pos + ray * (c / (root.sqrt() - b));
    let g = ecef_to_geodetic(hit);
    Some((hit, -ray.dot(enu_basis(g.lat, g.lon).2)))
}

/// What a drag must not change: height, how far the nose is up, and the bank; and north, as an
/// angle to the right.
fn stand(camera: &Camera) -> (f64, f64, f64, f64) {
    let g = ecef_to_geodetic(camera.pos);
    let (east, north, up) = enu_basis(g.lat, g.lon);
    let right = camera.right();
    let heading = (-right.dot(north)).atan2(right.dot(east));
    let bank = if camera.forward().dot(up) < -0.999_999 { 0.0 } else { level_roll(camera).unwrap_or(0.0) };
    (g.height, camera.forward().dot(up).clamp(-1.0, 1.0).asin(), bank, heading)
}

fn wrapped(angle: f64) -> f64 {
    angle - TAU * (angle / TAU).round()
}

fn camera(lat: f64, lon: f64, height: f64, heading: f64, pitch: f64, fov: f64) -> Camera {
    let place = Geodetic::from_degrees(lat, lon, height);
    Camera::from_geodetic(place, heading.to_radians(), pitch.to_radians(), 0.0, fov.to_radians())
}

fn finger(id: u32, (x, y): (f64, f64), time: f64) -> Finger {
    Finger { id, x, y, time }
}

const TICK: f64 = 1.0 / 60.0;

/// Fingers down, moved in a straight line to where they are wanted in this many frames, and there
/// they stay. Nothing is let go.
fn gesture(hand: &mut Hand, camera: &mut Camera, view: View, ways: &[[(f64, f64); 2]], frames: u32) {
    for (id, [from, _]) in ways.iter().enumerate() {
        hand.down(camera, view, finger(id as u32, *from, 0.0));
    }
    for k in 1..=frames {
        let t = f64::from(k) / f64::from(frames);
        for (id, [from, to]) in ways.iter().enumerate() {
            let place = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            hand.moved(finger(id as u32, place, f64::from(k) * TICK));
        }
        hand.step(camera, view, TICK);
    }
}

fn off((ax, ay): (f64, f64), (bx, by): (f64, f64)) -> f64 {
    (ax - bx).hypot(ay - by)
}

/// The rule itself, from ten metres up to where the Earth is a small ball, everywhere on it, for
/// every direction of view that has ground in it.
#[test]
fn e2e_touch_the_ground_stays_under_the_finger() {
    let mut random = Random(1);
    let (mut held, mut kept_north) = (0, 0);
    for _ in 0..4000 {
        let view = if random.real(0.0, 1.0) < 0.5 { UPRIGHT } else { ASIDE };
        let height = 10.0 * 10.0f64.powf(random.real(0.0, 6.4));
        let lat = random.real(-90.0, 90.0);
        let mut camera =
            camera(lat, random.real(-180.0, 180.0), height, random.real(0.0, 360.0), random.real(-90.0, 0.0), random.real(30.0, 75.0));
        let mut place = (random.real(0.0, view.0), random.real(0.0, view.1));
        // Where the ground is seen from too low, it is far away, and the finger has the sky.
        let Some((ground_held, _)) = ground(&camera, view, place).filter(|(_, sine)| *sine > 0.2) else { continue };
        let before = stand(&camera);
        let mut hand = Hand::default();
        hand.down(&mut camera, view, finger(7, place, 0.0));
        for k in 1..=10 {
            place = (place.0 + random.real(-60.0, 60.0), place.1 + random.real(-60.0, 60.0));
            hand.moved(finger(7, place, f64::from(k) * TICK));
            hand.step(&mut camera, view, TICK);
            let after = stand(&camera);
            assert!((after.0 / before.0 - 1.0).abs() < 1.0e-9, "{} m became {} m", before.0, after.0);
            assert!((after.1 - before.1).abs() < 1.0e-6 && after.2.abs() < 1.0e-6, "the horizon: {before:?} became {after:?}");
            // (The finger may be where there is no ground by now.)
            if ground(&camera, view, place).is_some_and(|(_, sine)| sine > 0.2) {
                let at = seen(&camera, view, ground_held);
                assert!(off(at, place) < 1.0e-3, "{height} m, {lat} degrees: the ground is at {at:?}, the finger at {place:?}");
                held += 1;
            }
            // Away from the poles north stays north.
            let far_from_poles = lat.abs() + (height / 111_000.0) < 60.0;
            if far_from_poles && height < 3.0e6 {
                assert!(wrapped(after.3 - before.3).abs() < 1.0e-6, "{height} m, {lat} degrees: north turned: {before:?}, {after:?}");
                kept_north += 1;
            }
        }
    }
    assert!(held > 15_000 && kept_north > 3000, "{held} places, {kept_north} with north");
}

/// Around a pole every direction is south. A picture that kept to it would spin about the finger.
#[test]
fn e2e_touch_the_picture_does_not_spin_at_the_poles() {
    for (height, pole) in [(1.0e3, 90.0), (1.0e5, 90.0), (3.0e6, 90.0), (1.5e7, 90.0), (1.0e4, -90.0), (1.5e7, -90.0)] {
        for heading in [0.0, 45.0, 90.0, 200.0] {
            let start = camera(pole, 30.0, height, heading, -90.0, 45.0);
            // Beside the pole, and over it by two pictures.
            let mut camera = start;
            for stroke in 0..6 {
                let mut hand = Hand::default();
                let mut place = (120.0, 200.0);
                hand.down(&mut camera, UPRIGHT, finger(0, place, 0.0));
                for k in 1..=80 {
                    let mark = ground(&camera, UPRIGHT, (place.0 + 40.0, place.1)).expect("ground beside the finger").0;
                    place = (120.0 + 2.0 * f64::from(k), 200.0 + 5.0 * f64::from(k));
                    hand.moved(finger(0, place, f64::from(k) * TICK));
                    hand.step(&mut camera, UPRIGHT, TICK);
                    let at = seen(&camera, UPRIGHT, mark);
                    let spun = (at.1 - place.1).atan2(at.0 - place.0).to_degrees();
                    assert!(spun.abs() < 4.0, "{height} m, stroke {stroke}, frame {k}: spun by {spun} degrees in one frame");
                }
            }
        }
    }
}

#[test]
fn e2e_touch_the_sky_stays_under_the_finger_and_the_camera_where_it_is() {
    let mut random = Random(2);
    let mut looks = 0;
    for _ in 0..3000 {
        let mut camera = camera(random.real(-80.0, 80.0), 10.0, 3000.0, random.real(0.0, 360.0), random.real(-20.0, 40.0), 70.0);
        let bank = random.real(-0.5, 0.5) * f64::from(random.real(0.0, 1.0) < 0.3);
        camera = Camera { orient: camera.orient.mul(atlas_math::DQuat::from_axis_angle(DVec3::Z, -bank)), ..camera };
        let place = (random.real(0.0, 400.0), random.real(0.0, 880.0));
        if ground(&camera, UPRIGHT, place).is_some() {
            continue;
        }
        let start = camera;
        let star = ray(&camera, UPRIGHT, place);
        let mut hand = Hand::default();
        hand.down(&mut camera, UPRIGHT, finger(0, place, 0.0));
        let to = (place.0 + random.real(-80.0, 80.0), place.1 + random.real(-80.0, 80.0));
        hand.moved(finger(0, to, TICK));
        hand.step(&mut camera, UPRIGHT, TICK);
        assert_eq!(camera.pos, start.pos, "it looks around, and stays where it is");
        let (_, nose, now, _) = stand(&camera);
        assert!((now + bank).abs() < 1.0e-9, "banked by {bank}, and now by {now}");
        if nose < 78.0f64.to_radians() {
            let at = seen_towards(&camera, UPRIGHT, star);
            assert!(off(at, to) < 1.0e-6, "the star is at {at:?}, the finger at {to:?}");
            looks += 1;
        }
    }
    assert!(looks > 500, "{looks}");
}

/// A finger can leave the Earth, or go up into the sky with the ground in its hand. The ground
/// follows as far as it can, and is there when the finger comes back.
#[test]
fn e2e_touch_a_finger_may_leave_the_ground() {
    let starts = [camera(30.0, 5.0, 2.0e7, 0.0, -90.0, 45.0), camera(-50.0, 100.0, 500.0, 60.0, -30.0, 60.0)];
    for (start, place) in starts.into_iter().zip([(150.0, 440.0), (200.0, 500.0)]) {
        let mut camera = start;
        let mut hand = Hand::default();
        let held = ground(&camera, UPRIGHT, place).expect("ground").0;
        hand.down(&mut camera, UPRIGHT, finger(0, place, 0.0));
        let (mut last, mut away) = (camera, 0);
        for k in 1..=2000 {
            let up = 880.0 * (f64::from(k) / 2000.0 * TAU).sin().abs();
            let at = (place.0 + 0.05 * f64::from(k), place.1 - up);
            hand.moved(finger(0, at, f64::from(k) * TICK));
            hand.step(&mut camera, UPRIGHT, TICK);
            assert!(camera.pos.is_finite() && (ecef_to_geodetic(camera.pos).height / stand(&start).0 - 1.0).abs() < 1.0e-9);
            assert!(camera.forward().dot(last.forward()) > 0.99, "frame {k}: a leap");
            last = camera;
            if ground(&camera, UPRIGHT, at).is_none() {
                // The ground is where the finger points to, on the way there that is still ground.
                let g = ecef_to_geodetic(camera.pos);
                let up = enu_basis(g.lat, g.lon).2;
                let along = |v: DVec3| (v - up * v.dot(up)).normalize();
                let (held, pointed) = ((held - camera.pos).normalize(), ray(&camera, UPRIGHT, at));
                assert!(along(held).cross(along(pointed)).length() < 1.0e-6, "frame {k}: the ground does not follow");
                away += 1;
            }
        }
        assert!(away > 100, "it was on the ground all the time but {away}");
        hand.moved(finger(0, place, 50.0));
        hand.step(&mut camera, UPRIGHT, TICK);
        assert!(off(seen(&camera, UPRIGHT, held), place) < 1.0e-3, "back under the finger");
        if stand(&start).0 < 1000.0 {
            assert!(
                (camera.pos - start.pos).length() < 1.0e-3 && camera.forward().dot(start.forward()) > 1.0 - 1.0e-12,
                "all is as it was"
            );
        }
    }
}

/// From far away a finger beside the Earth turns it as well: a view that looks around there loses
/// it, and nobody finds it again.
#[test]
fn e2e_touch_from_far_away_the_earth_stays_in_the_picture() {
    let start = camera(20.0, 10.0, 2.5e7, 0.0, -90.0, 45.0);
    let mut camera = start;
    let place = (200.0, 60.0);
    assert!(ground(&camera, UPRIGHT, place).is_none(), "the finger is on the sky");
    let middle = ground(&camera, UPRIGHT, (200.0, 440.0)).expect("the Earth is in the middle").0;
    gesture(&mut Hand::default(), &mut camera, UPRIGHT, &[[place, (230.0, 100.0)]], 10);
    assert!(off(seen(&camera, UPRIGHT, middle), (230.0, 480.0)) < 1.0e-3, "as if the finger had been in the middle");
    assert!(camera.forward().dot(-camera.pos.normalize()) > 0.999, "and the Earth is where it was");
}

/// Parted to twice as far, half as high; and the ground between the fingers stays there.
#[test]
fn e2e_touch_two_fingers_divide_the_height() {
    let mut random = Random(3);
    let mut pinches = 0;
    for _ in 0..2000 {
        let height = 10.0f64.powf(random.real(2.0, 7.2));
        let start = camera(random.real(-80.0, 80.0), 40.0, height, random.real(0.0, 360.0), random.real(-90.0, -20.0), 60.0);
        let (x, y) = (random.real(120.0, 280.0), random.real(200.0, 700.0));
        let Some((held, _)) = ground(&start, UPRIGHT, (x, y)).filter(|(_, sine)| *sine > 0.3) else { continue };
        let (ends, factor) = (random.real(20.0, 110.0), random.real(1.0, 2.0));
        let mut camera = start;
        let mut hand = Hand::default();
        let pair = |half: f64| [(x - half, y), (x + half, y)];
        let spread = |to: f64| [0, 1].map(|k| [pair(50.0)[k], pair(to)[k]]);
        gesture(&mut hand, &mut camera, UPRIGHT, &spread(ends), 30);
        // What it takes to be sure of the gesture does not count: eight points of each finger. (Until 2026-12-24 it
        // was all that they had gone by the end of the frame in which they went so far. A slow device lost more of
        // every gesture by that than a quick one, and all of a short one.)
        if (ends - 50.0).abs() < 8.0 {
            assert_eq!(camera, start, "a tremble is no gesture");
            continue;
        }
        let want = height * (50.0 + 8.0f64.copysign(ends - 50.0)) / ends;
        let (now, nose, bank, _) = stand(&camera);
        assert!((now / want - 1.0).abs() < 1.0e-6, "{height} m, parted from 100 to {}: {now} m, not {want} m", 2.0 * ends);
        assert!(bank.abs() < 1.0e-6);
        if ends > 58.0 {
            assert!((nose - stand(&start).1).abs() < 1.0e-6, "going down, the horizon stays");
        }
        let at = seen(&camera, UPRIGHT, held);
        let still_there = ground(&camera, UPRIGHT, (x, y)).is_some_and(|(_, sine)| sine > 0.2);
        assert!(!still_there || off(at, (x, y)) < 0.01, "{height} m: the ground is at {at:?}, not at {:?}", (x, y));
        // And both fingers go on, together and apart.
        let to = (x + 15.0, y - 20.0);
        for k in 0..2 {
            let side = if k == 0 { -1.0 } else { 1.0 };
            hand.moved(finger(k, (to.0 + side * ends * factor, to.1), 1.0));
        }
        hand.step(&mut camera, UPRIGHT, TICK);
        assert!((stand(&camera).0 / (want / factor) - 1.0).abs() < 1.0e-6);
        if ground(&camera, UPRIGHT, to).is_some_and(|(_, sine)| sine > 0.2) {
            assert!(off(seen(&camera, UPRIGHT, held), to) < 0.01, "the ground goes where the fingers go");
        }
        pinches += 1;
    }
    assert!(pinches > 800, "{pinches}");
}

#[test]
fn e2e_touch_the_height_has_an_end_both_ways() {
    let mut low = camera(48.0, 8.0, 10.0, 0.0, -90.0, 45.0);
    gesture(&mut Hand::default(), &mut low, UPRIGHT, &[[(190.0, 440.0), (0.0, 440.0)], [(210.0, 440.0), (400.0, 440.0)]], 20);
    assert!((stand(&low).0 - LOWEST).abs() < 1.0e-6);
    let mut high = camera(48.0, 8.0, 2.0e7, 0.0, -90.0, 45.0);
    gesture(&mut Hand::default(), &mut high, UPRIGHT, &[[(0.0, 440.0), (190.0, 440.0)], [(400.0, 440.0), (210.0, 440.0)]], 20);
    assert!((stand(&high).0 / HIGHEST - 1.0).abs() < 1.0e-9);
    // On the sky there is nothing to go to. The height is divided all the same.
    let mut sky = camera(48.0, 8.0, 1000.0, 30.0, 20.0, 60.0);
    let start = sky;
    gesture(&mut Hand::default(), &mut sky, UPRIGHT, &[[(150.0, 100.0), (100.0, 100.0)], [(250.0, 100.0), (300.0, 100.0)]], 50);
    assert!((stand(&sky).0 - 1000.0 * 116.0 / 200.0).abs() < 10.0, "{}", stand(&sky).0);
    let (a, b) = (ecef_to_geodetic(start.pos), ecef_to_geodetic(sky.pos));
    assert!((a.lat - b.lat).abs() < 1.0e-12 && (a.lon - b.lon).abs() < 1.0e-12 && sky.forward().dot(start.forward()) > 1.0 - 1.0e-12);
}

/// Turned by hand, a map turns as a sheet of paper does: what was under each finger stays there.
#[test]
fn e2e_touch_two_fingers_turn_the_picture() {
    for (height, degrees) in [(2000.0, 120.0), (2000.0, -300.0), (5.0e5, 90.0)] {
        let start = camera(35.0, -20.0, height, 25.0, -90.0, 45.0);
        let mut camera = start;
        let mut hand = Hand::default();
        let at = |angle: f64| [0.0, PI].map(|side| (200.0 + 90.0 * (angle + side).cos(), 440.0 + 90.0 * (angle + side).sin()));
        for (id, place) in at(0.0).into_iter().enumerate() {
            hand.down(&mut camera, UPRIGHT, finger(id as u32, place, 0.0));
        }
        let steps = 60;
        let mut counted_from: Option<(f64, [DVec3; 2])> = None;
        for k in 1..=steps {
            let angle = f64::to_radians(degrees) * f64::from(k) / f64::from(steps);
            for (id, place) in at(angle).into_iter().enumerate() {
                hand.moved(finger(id as u32, place, f64::from(k) * TICK));
            }
            hand.step(&mut camera, UPRIGHT, TICK);
            match counted_from {
                // A little may go before it counts...
                None if wrapped(stand(&camera).3 - stand(&start).3).abs() < 1.0e-3 => {}
                None => counted_from = Some((angle, at(angle).map(|place| ground(&camera, UPRIGHT, place).expect("ground").0))),
                // ...but from then on the ground is where the fingers are.
                Some((_, held)) => {
                    for (place, held) in at(angle).into_iter().zip(held) {
                        let now = seen(&camera, UPRIGHT, held);
                        assert!(off(now, place) < 0.5, "{height} m, {degrees} degrees, frame {k}: {now:?} is not {place:?}");
                    }
                }
            }
        }
        let (angle, _) = counted_from.expect("it turned");
        assert!(angle.abs() * 90.0 < 45.0, "it took {angle} until it turned");
        let turned = wrapped(stand(&camera).3 - stand(&start).3 + f64::to_radians(degrees));
        // (It takes 20 points and the rest of two frames to be sure.)
        assert!(turned.abs() < 0.4, "clockwise fingers turn the camera to the left: {turned}");
    }
}

/// On the sky there is nothing to hold. Two fingers turn whoever looks there all the same, the same way
/// round as over the ground: on the spot, and with the horizon where it was.
#[test]
fn e2e_touch_two_fingers_turn_the_view_of_the_sky() {
    for degrees in [90.0, -120.0] {
        let start = camera(48.0, 8.0, 1000.0, 30.0, 20.0, 60.0);
        let at = |angle: f64| [0.0, PI].map(|side| (200.0 + 90.0 * (angle + side).cos(), 200.0 + 90.0 * (angle + side).sin()));
        assert!(ground(&start, UPRIGHT, (200.0, 200.0)).is_none(), "between the fingers is the sky");
        let (mut camera, mut hand) = (start, Hand::default());
        for (id, place) in at(0.0).into_iter().enumerate() {
            hand.down(&mut camera, UPRIGHT, finger(id as u32, place, 0.0));
        }
        for k in 1..=60 {
            for (id, place) in at(f64::to_radians(degrees) * f64::from(k) / 60.0).into_iter().enumerate() {
                hand.moved(finger(id as u32, place, f64::from(k) * TICK));
            }
            hand.step(&mut camera, UPRIGHT, TICK);
        }
        let (before, after) = (stand(&start), stand(&camera));
        let turned = wrapped(after.3 - before.3 + f64::to_radians(degrees));
        assert!(turned.abs() < 0.4, "clockwise fingers turn the camera to the left: {turned}");
        assert!((camera.pos - start.pos).length() < 1.0e-3, "it went {} m away", (camera.pos - start.pos).length());
        assert!((after.1 - before.1).abs() < 1.0e-9 && after.2.abs() < 1.0e-9, "the horizon: {before:?} became {after:?}");
    }
}

/// Nobody parts two fingers along a line. That is no reason to lose north.
#[test]
fn e2e_touch_two_fingers_that_part_a_little_askew_do_not_turn_the_picture() {
    let start = camera(35.0, -20.0, 5000.0, 25.0, -60.0, 45.0);
    let mut camera = start;
    let half = |k: f64| (50.0 + 60.0 * k, 10.0 * k);
    let pair = |(x, y): (f64, f64)| [(200.0 - x, 500.0 - y), (200.0 + x, 500.0 + y)];
    let ways = [0, 1].map(|k| [pair(half(0.0))[k], pair(half(1.0))[k]]);
    gesture(&mut Hand::default(), &mut camera, UPRIGHT, &ways, 30);
    assert!(stand(&camera).0 < 3000.0, "they do go down: {}", stand(&camera).0);
    assert!(wrapped(stand(&camera).3 - stand(&start).3).abs() < 1.0e-6, "{} became {}", stand(&start).3, stand(&camera).3);
}

/// Two fingers count, the ones that came first. And one that comes a second time, because its going
/// went unsaid, is still one.
#[test]
fn e2e_touch_a_third_finger_and_a_forgotten_one_change_nothing() {
    let start = camera(35.0, -20.0, 5000.0, 25.0, -60.0, 45.0);
    let mut camera = start;
    let mut hand = Hand::default();
    gesture(&mut hand, &mut camera, UPRIGHT, &[[(150.0, 500.0), (100.0, 500.0)], [(250.0, 500.0), (300.0, 500.0)]], 10);
    let there = camera;
    assert_ne!(there, start);
    hand.down(&mut camera, UPRIGHT, finger(2, (200.0, 800.0), 1.0));
    for k in 1..=20 {
        hand.moved(finger(2, (200.0, 800.0 - 30.0 * f64::from(k)), 1.0 + 0.01 * f64::from(k)));
        hand.step(&mut camera, UPRIGHT, TICK);
    }
    assert_eq!(camera, there);
    // The first of the three goes, and the other two go on: they part, and it goes down.
    hand.up(&mut camera, UPRIGHT, finger(0, (100.0, 500.0), 1.3));
    for k in 1..=20 {
        hand.moved(finger(2, (200.0, 200.0 - 10.0 * f64::from(k)), 1.3 + 0.01 * f64::from(k)));
        hand.step(&mut camera, UPRIGHT, TICK);
    }
    assert!(stand(&camera).0 < 0.9 * stand(&there).0, "{} {}", stand(&camera).0, stand(&there).0);

    let mut camera = start;
    let mut hand = Hand::default();
    hand.down(&mut camera, UPRIGHT, finger(5, (100.0, 600.0), 0.0));
    hand.down(&mut camera, UPRIGHT, finger(5, (300.0, 700.0), 0.1));
    let held = ground(&camera, UPRIGHT, (300.0, 700.0)).expect("ground").0;
    hand.moved(finger(5, (250.0, 750.0), 0.2));
    hand.step(&mut camera, UPRIGHT, TICK);
    assert!(off(seen(&camera, UPRIGHT, held), (250.0, 750.0)) < 1.0e-3, "it is alone, and holds the ground");
    hand.up(&mut camera, UPRIGHT, finger(5, (250.0, 750.0), 0.5));
    hand.down(&mut camera, UPRIGHT, finger(6, (100.0, 600.0), 1.0));
    let held = ground(&camera, UPRIGHT, (100.0, 600.0)).expect("ground").0;
    hand.moved(finger(6, (120.0, 640.0), 1.1));
    hand.step(&mut camera, UPRIGHT, TICK);
    assert!(off(seen(&camera, UPRIGHT, held), (120.0, 640.0)) < 1.0e-3, "and nothing of it is left behind");
}

/// A quick device looks at the fingers after each point of their way, and a slow one now and then. What they do is the
/// same on both, also if it is all over when the slow one looks for the first time.
#[test]
fn e2e_touch_two_fingers_do_the_same_however_often_somebody_looks() {
    let start = camera(35.0, -20.0, 5000.0, 25.0, -60.0, 45.0);
    let looked = |ways: &[[(f64, f64); 2]], frames: u32| {
        let mut camera = start;
        gesture(&mut Hand::default(), &mut camera, UPRIGHT, ways, frames);
        camera
    };
    // How far one is from the other: heights over the ground, and radians.
    let apart = |a: &Camera, b: &Camera| {
        let turned = a.forward().cross(b.forward()).length() + a.up().cross(b.up()).length();
        ((a.pos - b.pos).length() / stand(b).0, turned)
    };
    let sideways = |from: f64, to: f64| [[(200.0 - from, 500.0), (200.0 - to, 500.0)], [(200.0 + from, 500.0), (200.0 + to, 500.0)]];
    let up = |by: f64| [[(120.0, 500.0), (120.0, 500.0 - by)], [(280.0, 520.0), (280.0, 520.0 - by)]];
    // (At a steady pace, for in between nobody has seen them.)
    for (what, ways) in [("part", sideways(50.0, 140.0)), ("close", sideways(140.0, 50.0)), ("raise the view", up(100.0))] {
        let often = looked(&ways, 240);
        assert!(apart(&often, &start).0 > 0.2, "to {what} is to move");
        for frames in [1, 2, 3, 7, 30] {
            let (far, turned) = apart(&looked(&ways, frames), &often);
            assert!(
                far < 1.0e-3 && turned < 1.0e-3,
                "{what}, in {frames} looks: {far} heights and {turned} radians from where it should be"
            );
        }
    }
    // What they turn, less what it takes to be sure of that: twelve points along a circle of 90, and eight before.
    let around = |angle: f64| [0.0, PI].map(|side| (200.0 + 90.0 * (angle + side).cos(), 440.0 + 90.0 * (angle + side).sin()));
    for looks in [1, 2, 3, 7, 30, 240] {
        let (mut camera, mut hand) = (start, Hand::default());
        for (id, place) in around(0.0).into_iter().enumerate() {
            hand.down(&mut camera, UPRIGHT, finger(id as u32, place, 0.0));
        }
        for k in 1..=looks {
            for (id, place) in around(1.2 * f64::from(k) / f64::from(looks)).into_iter().enumerate() {
                hand.moved(finger(id as u32, place, f64::from(k) * TICK));
            }
            hand.step(&mut camera, UPRIGHT, TICK);
        }
        let turned = wrapped(stand(&start).3 - stand(&camera).3);
        assert!((turned - (1.2 - 20.0 / 90.0)).abs() < 0.06, "in {looks} looks: turned by {turned}");
        let height = stand(&camera).0 / stand(&start).0;
        assert!((height - 1.0).abs() < 1.0e-6, "in {looks} looks: they were always as far apart, and it is {height} times as high");
    }
}

/// Two fingers side by side go up: the horizon comes into view, and the middle of the picture stays
/// where and as far away as it is.
#[test]
fn e2e_touch_two_fingers_raise_the_view() {
    let ways = |by: f64| [[(120.0, 500.0), (120.0, 500.0 - by)], [(280.0, 520.0), (280.0, 520.0 - by)]];
    let middle = (200.0, 440.0);
    for (height, raise) in [(300.0, 200.0), (3.0e4, 200.0), (8.0e5, 100.0)] {
        let start = camera(-20.0, 60.0, height, 110.0, -90.0, 45.0);
        let held = ground(&start, UPRIGHT, middle).expect("ground").0;
        let far = |camera: &Camera| (held - camera.pos).length();
        let mut camera = start;
        gesture(&mut Hand::default(), &mut camera, UPRIGHT, &ways(raise), 40);
        let (_, nose, bank, heading) = stand(&camera);
        // 0.3 degrees a point, less the eight that it takes to be sure (and what is left of a step).
        let raised = (nose + FRAC_PI_2).to_degrees();
        let (most, least) = (0.3 * (raise - 8.0), 0.3 * (raise - 8.0 - raise / 40.0));
        assert!(raised < most + 1.0e-6 && raised > least - 1.0e-6, "{height} m: raised by {raised} degrees, not {least} to {most}");
        assert!(bank.abs() < 1.0e-6 && wrapped(heading - stand(&start).3).abs() < 1.0e-2, "{height} m: {bank} {heading}");
        assert!(off(seen(&camera, UPRIGHT, held), middle) < 1.0e-3);
        assert!((far(&camera) / far(&start) - 1.0).abs() < 2.0e-3, "{height} m: {} became {}", far(&start), far(&camera));
        // And down again, as far as it goes: straight down.
        gesture(&mut Hand::default(), &mut camera, UPRIGHT, &ways(-raise - 60.0), 40);
        assert!((stand(&camera).1 + FRAC_PI_2).abs() < 1.0e-6, "{height} m: {}", stand(&camera).1);
        assert!((stand(&camera).0 / height - 1.0).abs() < 4.0e-3, "{height} m became {}", stand(&camera).0);
        assert!(off(seen(&camera, UPRIGHT, held), middle) < 1.0e-3);
    }
    // Near the horizon it ends: the ground in the middle has to be seen.
    let mut low = camera(-20.0, 60.0, 1000.0, 110.0, -45.0, 45.0);
    gesture(&mut Hand::default(), &mut low, UPRIGHT, &ways(400.0), 40);
    let nose = stand(&low).1.to_degrees();
    assert!((-12.0..-7.0).contains(&nose), "{nose}");
    // From where the Earth is a ball it is seen from the front.
    let start = camera(-20.0, 60.0, 1.2e7, 110.0, -90.0, 45.0);
    let mut high = start;
    gesture(&mut Hand::default(), &mut high, UPRIGHT, &ways(200.0), 40);
    let (way, turn) = ((high.pos - start.pos).length(), high.forward().cross(start.forward()).length());
    assert!(way < 1.0 && turn < 1.0e-6, "{way} m, {turn}");
    // With nothing but sky in the middle the view goes up and down where it is, until there is ground.
    let start = camera(-20.0, 60.0, 1000.0, 110.0, 10.0, 45.0);
    let mut sky = start;
    gesture(&mut Hand::default(), &mut sky, UPRIGHT, &ways(58.0), 50);
    assert_eq!(sky.pos, start.pos);
    assert!((stand(&sky).1.to_degrees() - 25.0).abs() < 0.5, "{}", stand(&sky).1.to_degrees());
    gesture(&mut Hand::default(), &mut sky, UPRIGHT, &ways(-300.0), 50);
    assert!((stand(&sky).1.to_degrees() + 63.0).abs() < 3.0, "{}", stand(&sky).1.to_degrees());
    assert!(stand(&sky).0 > 3000.0, "around the ground that it saw first, some kilometres away");
}

/// Up from a view of the horizon to one of the whole Earth, which is in the middle of the picture then.
#[test]
fn e2e_touch_from_a_valley_to_the_whole_earth() {
    let mut camera = camera(46.0, 8.0, 800.0, 200.0, -20.0, 60.0);
    let mut last = camera;
    for stroke in 0..30 {
        let mut hand = Hand::default();
        let half = |k: i32| 180.0 - 140.0 * f64::from(k) / 40.0;
        for (id, side) in [(0, -1.0), (1, 1.0)] {
            hand.down(&mut camera, UPRIGHT, finger(id, (200.0 + side * half(0), 600.0), 0.0));
        }
        for k in 1..=40 {
            for (id, side) in [(0, -1.0), (1, 1.0)] {
                hand.moved(finger(id, (200.0 + side * half(k), 600.0), f64::from(k) * TICK));
            }
            hand.step(&mut camera, UPRIGHT, TICK);
            let (was, is) = (stand(&last), stand(&camera));
            assert!(is.2.abs() < 1.0e-6, "stroke {stroke}: the horizon is not level");
            assert!((is.1 - was.1).abs() < 0.12, "stroke {stroke}, frame {k}: the view leaps from {} to {}", was.1, is.1);
            assert!(camera.pos.is_finite());
            last = camera;
        }
    }
    let (height, nose, ..) = stand(&camera);
    assert!((height / HIGHEST - 1.0).abs() < 1.0e-9 && (nose + FRAC_PI_2).abs() < 1.0e-6, "{height} m, {nose}");
}

/// Let go in motion, the Earth turns on: as far as the finger would have gone with its speed in the
/// time constant, at any frame rate, and then nothing moves any more.
#[test]
fn e2e_touch_let_go_in_motion_the_earth_turns_on() {
    let speed = (900.0, -600.0);
    let fling = |height: f64, fps: u32, rest: f64| {
        let mut camera = camera(-10.0, 100.0, height, 0.0, -90.0, 45.0);
        let mut hand = Hand::default();
        let place = |t: f64| (100.0 + speed.0 * t, 700.0 + speed.1 * t);
        hand.down(&mut camera, UPRIGHT, finger(0, place(0.0), 0.0));
        for k in 1..=10 {
            let t = f64::from(k) * 0.01;
            hand.moved(finger(0, place(t), t));
        }
        hand.step(&mut camera, UPRIGHT, 0.0);
        let held = ground(&camera, UPRIGHT, place(0.1)).expect("ground").0;
        hand.up(&mut camera, UPRIGHT, finger(0, place(0.1), 0.1 + rest));
        let gone_by = |camera: &Camera| {
            let at = seen(camera, UPRIGHT, held);
            (at.0 - place(0.1).0, at.1 - place(0.1).1)
        };
        let (mut frames, mut soon) = (0, (0.0, 0.0));
        while !hand.is_still() {
            hand.step(&mut camera, UPRIGHT, 1.0 / f64::from(fps));
            frames += 1;
            assert!(frames < 10 * fps, "it does not come to rest");
            if frames * 5 == fps {
                soon = gone_by(&camera); // a fifth of a second later
            }
        }
        let end = camera;
        (0..10).for_each(|_| hand.step(&mut camera, UPRIGHT, 1.0));
        assert_eq!(camera, end, "at rest nothing changes");
        (soon, gone_by(&camera), f64::from(frames) / f64::from(fps), camera)
    };
    let mut ends = Vec::new();
    for fps in [30, 60, 120] {
        let (soon, (x, y), seconds, end) = fling(1.0e4, fps, 0.01);
        assert!((x - speed.0 * GLIDE).abs() < 1.0 && (y - speed.1 * GLIDE).abs() < 1.0, "{fps} fps: it went on by ({x}, {y}) points");
        let share = GLIDE * (1.0 - (-0.2 / GLIDE).exp());
        assert!(off(soon, (speed.0 * share, speed.1 * share)) < 1.0, "{fps} fps: after a fifth of a second it was {soon:?} on");
        assert!((1.0..3.0).contains(&seconds), "{seconds}");
        ends.push(end);
    }
    assert!(ends.iter().all(|end| (end.pos - ends[2].pos).length() < 5.0), "10 km up a point is ten metres");
    // A finger that has come to rest before it lets go means to stay.
    for rest in [0.07, 0.2] {
        let (_, (x, y), seconds, _) = fling(1.0e4, 60, rest);
        assert!(seconds == 0.0 && x.abs() < 1.0e-6 && y.abs() < 1.0e-6, "after {rest} s of rest it went on by ({x}, {y}) points");
    }
    // Around the whole Earth it goes at the same height, with north where it is.
    let (.., end) = fling(1.5e7, 60, 0.01);
    let (height, nose, _, heading) = stand(&end);
    assert!(
        (height / 1.5e7 - 1.0).abs() < 1.0e-9 && (nose + FRAC_PI_2).abs() < 1.0e-6 && heading.abs() < 1.0e-6,
        "{height} {nose} {heading}"
    );
}

/// However fast the finger was: what flies past still has to be seen, and one stroke is not three
/// times around the world.
#[test]
fn e2e_touch_the_earth_does_not_turn_on_too_fast() {
    for (height, seconds_to_a_turn) in [(1.0e4, None), (1.5e7, Some(TAU / 3.0))] {
        let mut camera = camera(-10.0, 100.0, height, 0.0, -90.0, 45.0);
        let mut hand = Hand::default();
        hand.down(&mut camera, UPRIGHT, finger(0, (0.0, 440.0), 0.0));
        for k in 1..=5 {
            let t = f64::from(k) * 0.004;
            hand.moved(finger(0, (20_000.0 * t, 440.0), t));
        }
        hand.up(&mut camera, UPRIGHT, finger(0, (400.0, 440.0), 0.02));
        let up = |camera: &Camera| camera.pos.normalize();
        let from = up(&camera);
        while !hand.is_still() {
            hand.step(&mut camera, UPRIGHT, TICK);
        }
        let turned = from.cross(up(&camera)).length().atan2(from.dot(up(&camera)));
        // Eight times its height in a second, or 3 radians.
        let fastest = seconds_to_a_turn.map_or(8.0 * height / WGS84_A, |seconds| TAU / seconds);
        assert!((0.97..1.001).contains(&(turned / (fastest * GLIDE))), "{height} m: {turned} radians");
    }
}

#[test]
fn e2e_touch_what_ends_a_gesture_ends_its_motion() {
    let start = camera(10.0, 10.0, 1.0e4, 0.0, -90.0, 45.0);
    let drag = |hand: &mut Hand, camera: &mut Camera, id: u32| {
        hand.down(camera, UPRIGHT, finger(id, (100.0, 100.0), 0.0));
        for k in 1..=10 {
            hand.moved(finger(id, (100.0 + 20.0 * f64::from(k), 100.0), 0.01 * f64::from(k)));
        }
        hand.step(camera, UPRIGHT, TICK);
    };
    // The system takes the finger away: that is no way to throw.
    let (mut hand, mut camera) = (Hand::default(), start);
    assert!(!hand.holds());
    drag(&mut hand, &mut camera, 0);
    let there = camera;
    assert!(hand.holds());
    hand.release();
    assert!(hand.is_still() && !hand.holds());
    hand.step(&mut camera, UPRIGHT, 1.0);
    assert_eq!(camera, there);
    // Another finger stops the Earth where it is.
    drag(&mut hand, &mut camera, 0);
    hand.up(&mut camera, UPRIGHT, finger(0, (300.0, 100.0), 0.105));
    assert!(!hand.is_still() && !hand.holds(), "it goes on by itself");
    hand.step(&mut camera, UPRIGHT, TICK);
    let there = camera;
    hand.down(&mut camera, UPRIGHT, finger(1, (50.0, 600.0), 0.2));
    hand.step(&mut camera, UPRIGHT, TICK);
    assert_eq!(camera, there);
    assert!(hand.is_still(), "a finger that rests is no motion");
    assert!(hand.holds(), "but it is there");
    hand.up(&mut camera, UPRIGHT, finger(1, (50.0, 600.0), 0.3));
    assert!(hand.is_still());
    // Of two fingers one is always the last. It does not throw what both have put there.
    hand.down(&mut camera, UPRIGHT, finger(0, (100.0, 400.0), 1.0));
    hand.down(&mut camera, UPRIGHT, finger(1, (300.0, 400.0), 1.0));
    for k in 1..=10 {
        let t = 0.01 * f64::from(k);
        hand.moved(finger(0, (100.0 - 500.0 * t, 400.0), 1.0 + t));
        hand.moved(finger(1, (300.0 + 500.0 * t, 400.0), 1.0 + t));
        hand.step(&mut camera, UPRIGHT, 0.01);
    }
    hand.up(&mut camera, UPRIGHT, finger(0, (50.0, 400.0), 1.1));
    for k in 1..=3 {
        hand.moved(finger(1, (350.0 + 10.0 * f64::from(k), 400.0), 1.1 + 0.01 * f64::from(k)));
        hand.step(&mut camera, UPRIGHT, 0.01);
    }
    hand.up(&mut camera, UPRIGHT, finger(1, (380.0, 400.0), 1.135));
    assert!(hand.is_still());
}

/// Whatever comes, in whatever order: nothing breaks, and the camera is somewhere over the Earth.
#[test]
fn e2e_touch_survives_every_order_of_fingers() {
    let mut random = Random(4);
    for _ in 0..300 {
        let view = if random.real(0.0, 1.0) < 0.5 { UPRIGHT } else { ASIDE };
        let height = 10.0f64.powf(random.real(0.4, 7.6));
        let mut camera = camera(random.real(-90.0, 90.0), 0.0, height, random.real(0.0, 360.0), random.real(-90.0, 90.0), 60.0);
        if random.real(0.0, 1.0) < 0.3 {
            let bank = random.real(-PI, PI);
            camera.orient = camera.orient.mul(atlas_math::DQuat::from_axis_angle(DVec3::Z, bank));
        }
        let mut hand = Hand::default();
        let mut time = 0.0;
        for _ in 0..200 {
            time += random.real(0.0, 0.05);
            let place = match random.real(0.0, 60.0) as u32 {
                0 => (f64::NAN, 10.0),
                1 => (10.0, f64::INFINITY),
                2 => (-1.0e9, 1.0e9),
                _ => (random.real(-20.0, view.0 + 20.0), random.real(-20.0, view.1 + 20.0)),
            };
            let finger = finger(random.real(0.0, 8.0) as u32, place, time);
            let there = camera;
            match random.real(0.0, 10.0) as u32 {
                0 => hand.down(&mut camera, view, finger),
                1 => hand.up(&mut camera, view, finger),
                2 if random.real(0.0, 1.0) < 0.1 => hand.release(),
                _ => hand.moved(finger),
            }
            assert_eq!(camera, there, "to come and to go moves nothing");
            hand.step(&mut camera, view, random.real(0.0, 0.1));
            let q = camera.orient;
            let one = q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w;
            let now = stand(&camera).0;
            assert!((one - 1.0).abs() < 1.0e-9 && camera.pos.is_finite(), "{camera:?}");
            assert!(now > LOWEST - 1.0e-3 && now < HIGHEST * 1.000_001, "{now} m");
        }
        hand.release();
        assert!(hand.is_still());
    }
}

/// The reference that this file judges by is right about the one thing that everybody knows.
#[test]
fn e2e_touch_the_reference_sees_the_ground_below_in_the_middle() {
    let camera = camera(12.0, 34.0, 5000.0, 77.0, -90.0, 50.0);
    let below = geodetic_to_ecef(Geodetic::from_degrees(12.0, 34.0, 0.0));
    let (found, sine) = ground(&camera, UPRIGHT, (200.0, 440.0)).expect("ground");
    assert!((found - below).length() < 1.0e-6 && (sine - 1.0).abs() < 1.0e-12);
    assert!(off(seen(&camera, UPRIGHT, below), (200.0, 440.0)) < 1.0e-6);
}

/// Ground that is as high everywhere, but for a mountain with straight sides around one place.
struct High {
    plain: f64,
    mountain: f64,
    /// Where it is from the centre of the Earth, and the cosine of how wide it is from there.
    top: DVec3,
    wide: f64,
}

impl Ground for High {
    /// (The mountain is asked for with `under` alone.)
    fn seen(&self, camera: &Camera, direction: DVec3) -> f64 {
        if along_the_ray(camera, direction, self.plain).is_some() { self.plain } else { 0.0 }
    }

    fn under(&self, camera: &Camera) -> Option<f64> {
        Some(if camera.pos.normalize().dot(self.top) > self.wide { self.mountain } else { self.plain })
    }
}

/// Where a ray first is no higher than this over the ellipsoid: halved until it is found, from where it is closest to the Earth.
fn along_the_ray(camera: &Camera, ray: DVec3, height: f64) -> Option<DVec3> {
    let over = |far: f64| ecef_to_geodetic(camera.pos + ray * far).height - height;
    let (mut above, mut below) = (0.0, -camera.pos.dot(ray));
    if below <= 0.0 || over(below) > 0.0 || over(0.0) < 0.0 {
        return None;
    }
    for _ in 0..80 {
        let half = 0.5 * (above + below);
        if over(half) > 0.0 { above = half } else { below = half }
    }
    Some(camera.pos + ray * below)
}

/// High ground stays under a finger as low ground does, and two fingers divide the height over it, and not that over the sea.
#[test]
fn e2e_touch_high_ground_is_held_where_it_is() {
    let mut random = Random(17);
    let (mut held, mut halved) = (0, 0);
    for _ in 0..1500 {
        let ground = High { plain: random.real(0.0, 8800.0), mountain: 0.0, top: DVec3::Z, wide: 2.0 };
        let over = 10.0f64.powf(random.real(0.7, 5.5));
        let turned = (random.real(0.0, 360.0), random.real(-90.0, -20.0));
        let start = camera(random.real(-70.0, 70.0), random.real(-180.0, 180.0), ground.plain + over, turned.0, turned.1, 60.0);
        let from = (random.real(100.0, 300.0), random.real(150.0, 750.0));
        let there = |camera: &Camera, place: (f64, f64)| {
            let ray = ray(camera, UPRIGHT, place);
            along_the_ray(camera, ray, ground.plain).filter(|there| -ray.dot(there.normalize()) > 0.3)
        };
        let Some(touched) = there(&start, from) else { continue };
        let (mut camera, mut hand) = (start, Hand::default());
        hand.down_over(&ground, &mut camera, UPRIGHT, finger(1, from, 0.0));
        for k in 1..=5 {
            let to = (from.0 + random.real(-90.0, 90.0), from.1 + random.real(-90.0, 90.0));
            hand.moved(finger(1, to, f64::from(k) * TICK));
            hand.step_over(&ground, &mut camera, UPRIGHT, TICK);
            // (An ellipsoid with longer axes is a centimetre lower halfway to a pole than ground that is so high everywhere.)
            assert!((stand(&camera).0 - ground.plain - over).abs() < 0.03, "{} m high", stand(&camera).0);
            if there(&camera, to).is_some() {
                let drift = off(seen(&camera, UPRIGHT, touched), to);
                assert!(drift < 0.01 + 20.0 / over, "{over} m over ground of {} m: {drift} points off", ground.plain);
                held += 1;
            }
        }
        let (mut camera, mut hand) = (start, Hand::default());
        let ends = random.real(30.0, 180.0);
        let pair = |half: f64| [(from.0 - half, from.1), (from.0 + half, from.1)];
        (0..2).for_each(|id| hand.down_over(&ground, &mut camera, UPRIGHT, finger(id, pair(50.0)[id as usize], 0.0)));
        (0..2).for_each(|id| hand.moved(finger(id, pair(ends)[id as usize], 0.1)));
        hand.step_over(&ground, &mut camera, UPRIGHT, TICK);
        if (ends - 50.0).abs() > 8.0 {
            let want = (over * (50.0 + 8.0f64.copysign(ends - 50.0)) / ends).max(LOWEST);
            let now = stand(&camera).0 - ground.plain;
            assert!((now - want).abs() < 0.03 + 1.0e-6 * want, "{over} m over ground of {} m: {now} m, not {want}", ground.plain);
            halved += 1;
        }
    }
    assert!(held > 3000 && halved > 700, "{held} {halved}");
}

/// A mountain on the way of a glide lifts the camera, and it glides on. A finger that turns the view, and two that go down into it, end above it as well.
#[test]
fn e2e_touch_a_mountain_lifts_and_does_not_stop() {
    let glide = |mountain: f64| {
        let start = camera(10.0, 20.0, 1500.0, 0.0, -90.0, 45.0);
        let top = geodetic_to_ecef(Geodetic::from_degrees(10.0, 20.005, 0.0)).normalize();
        let ground = High { plain: 500.0, mountain, top, wide: 0.0015f64.to_radians().cos() };
        let (mut camera, mut hand) = (start, Hand::default());
        hand.down_over(&ground, &mut camera, UPRIGHT, finger(0, (350.0, 440.0), 0.0));
        for k in 1..=10 {
            hand.moved(finger(0, (350.0 - 20.0 * f64::from(k), 440.0), f64::from(k) * 0.01));
            hand.step_over(&ground, &mut camera, UPRIGHT, 0.01);
        }
        hand.up_over(&ground, &mut camera, UPRIGHT, finger(0, (150.0, 440.0), 0.1));
        let mut ways = Vec::new();
        while !hand.is_still() {
            hand.step_over(&ground, &mut camera, UPRIGHT, TICK);
            assert!(stand(&camera).0 >= ground.under(&camera).unwrap() + LOWEST - 1.0e-5, "in the mountain");
            ways.push((ecef_to_geodetic(camera.pos).lon, stand(&camera).0));
        }
        ways
    };
    let (flat, over) = (glide(500.0), glide(4000.0));
    assert!(flat.iter().all(|(_, height)| (height - 1500.0).abs() < 0.01));
    assert!((over.last().unwrap().1 - 4002.0).abs() < 0.01 && over[0].1 < 1501.0, "{over:?}");
    // It goes as far as over flat ground, on the way around the Earth.
    assert_eq!(flat.len(), over.len());
    assert!(flat.iter().zip(&over).all(|((a, _), (b, _))| (a - b).abs() < 1.0e-9), "stopped");
}

/// While the ground lifts the camera what fingers hold stays under them: one that pulls a plain along until there is a ridge under the camera, two that go down
/// until the ground is in the way, and two that raise the view until it is.
#[test]
fn e2e_touch_what_is_held_stays_while_the_ground_lifts() {
    let start = camera(10.0, 20.0, 1500.0, 0.0, -60.0, 45.0);
    let top = geodetic_to_ecef(Geodetic::from_degrees(10.0, 20.002, 0.0)).normalize();
    let ridge = High { plain: 500.0, mountain: 1700.0, top, wide: 0.0012f64.to_radians().cos() };
    // (High wherever the camera is, and the plain far below in front of it.)
    let edge = High { plain: 500.0, mountain: 1400.0, top, wide: -2.0 };
    let touched = |place| along_the_ray(&start, ray(&start, UPRIGHT, place), 500.0).expect("the plain");

    let (mut camera, mut hand, mut lifted) = (start, Hand::default(), 0);
    let from = (350.0, 440.0);
    hand.down_over(&ridge, &mut camera, UPRIGHT, finger(0, from, 0.0));
    for k in 1..=60 {
        let to = (350.0 - 5.0 * f64::from(k), 440.0);
        hand.moved(finger(0, to, f64::from(k) * TICK));
        hand.step_over(&ridge, &mut camera, UPRIGHT, TICK);
        lifted += u32::from(stand(&camera).0 > 1701.0);
        let drift = off(seen(&camera, UPRIGHT, touched(from)), to);
        assert!(drift < 0.05, "{drift} points from the finger, {} m high", stand(&camera).0);
    }
    assert!(lifted > 20, "{lifted}");

    let middle = (200.0, 440.0);
    for ways in [
        [[(150.0, 440.0), (0.0, 440.0)], [(250.0, 440.0), (400.0, 440.0)]],
        [[(150.0, 640.0), (150.0, 440.0)], [(250.0, 640.0), (250.0, 440.0)]],
    ] {
        let (mut camera, mut hand) = (start, Hand::default());
        (0..2).for_each(|id| hand.down_over(&edge, &mut camera, UPRIGHT, finger(id, ways[id as usize][0], 0.0)));
        for k in 1..=20 {
            let share = f64::from(k) / 20.0;
            let at = |[(a, b), (c, d)]: [(f64, f64); 2]| (a + (c - a) * share, b + (d - b) * share);
            (0..2).for_each(|id| hand.moved(finger(id, at(ways[id as usize]), share)));
            hand.step_over(&edge, &mut camera, UPRIGHT, TICK);
            let drift = off(seen(&camera, UPRIGHT, touched(middle)), middle);
            assert!(drift < 0.05, "{drift} points from the middle, {} m high", stand(&camera).0);
        }
        assert!((stand(&camera).0 - 1402.0).abs() < 0.03, "{} m high: nothing was in the way", stand(&camera).0);
    }
}

/// A key takes the camera below a mountain that a finger holds. The finger then turns the view, and nobody is thrown past the mountain. And if it lets go
/// there instead, nothing glides.
#[test]
fn e2e_touch_a_key_goes_below_what_is_held() {
    /// Whoever is in this valley sees nothing but mountains.
    struct Valley;
    impl Ground for Valley {
        fn seen(&self, _: &Camera, _: DVec3) -> f64 {
            3000.0
        }
        fn under(&self, _: &Camera) -> Option<f64> {
            Some(500.0)
        }
    }
    let start = camera(10.0, 20.0, 3300.0, 0.0, -20.0, 45.0);
    let place = |k: i32| (100.0 + 10.0 * f64::from(k), 440.0);
    for goes_on in [true, false] {
        let (mut camera, mut hand) = (start, Hand::default());
        hand.down_over(&Valley, &mut camera, UPRIGHT, finger(0, place(0), 0.0));
        for k in 1..=5 {
            hand.moved(finger(0, place(k), f64::from(k) * 0.01));
            hand.step_over(&Valley, &mut camera, UPRIGHT, 0.01);
        }
        assert!((camera.pos - start.pos).length() > 20.0, "it holds nothing");
        camera.pos = camera.pos - camera.pos.normalize() * 500.0;
        let (below, held) = (camera.pos, ray(&camera, UPRIGHT, place(5)));
        if !goes_on {
            hand.up_over(&Valley, &mut camera, UPRIGHT, finger(0, place(5), 0.05));
            assert!(hand.is_still() && camera.pos == below, "it glides");
            continue;
        }
        // (The first movement goes into taking hold, as when a finger comes.)
        hand.moved(finger(0, place(5), 0.06));
        hand.step_over(&Valley, &mut camera, UPRIGHT, 0.01);
        for k in 6..=20 {
            hand.moved(finger(0, place(k), f64::from(k + 1) * 0.01));
            hand.step_over(&Valley, &mut camera, UPRIGHT, 0.01);
            assert!((camera.pos - below).length() < 1.0e-6, "thrown {} m far", (camera.pos - below).length());
            assert!(off(seen_towards(&camera, UPRIGHT, held), place(k)) < 0.01, "against the finger");
        }
    }
}

/// Right behind the camera the ground is steeper than the way to what a finger holds. Whoever pushes that away goes back, where the ground is higher, and from
/// higher up it takes to be farther back. That must not go on for kilometres within one picture: the view turns instead, and the finger keeps what it holds.
#[test]
fn e2e_touch_a_slope_behind_the_camera_throws_nobody() {
    /// A plain that ends at a slope, 3,000 m high: how steep that is, and where it begins.
    struct Foot(f64, DVec3);
    impl Ground for Foot {
        fn seen(&self, _: &Camera, _: DVec3) -> f64 {
            3000.0
        }
        fn under(&self, camera: &Camera) -> Option<f64> {
            // (The camera looks to the north.)
            Some(3000.0 + ((self.1 - camera.pos).z / 20f64.to_radians().cos()).clamp(0.0, 5000.0) * self.0)
        }
    }
    let (mut most, mut worst, mut turned) = (0f64, 0f64, 0);
    for steep in [0.0, 30.0, 50.0, 60.0, 70.0, 80.0, 88.0f64] {
        for (above, pitch) in [(2.2, -49.0), (3.2, -35.0), (20.0, -60.0), (300.0, -40.0)] {
            let start = camera(20.0, 87.0, 3000.0 + above, 0.0, pitch, 68.0);
            let ground = Foot(steep.to_radians().tan(), start.pos);
            let from = (200.0, 440.0);
            let touched = along_the_ray(&start, ray(&start, UPRIGHT, from), 3000.0).expect("the plain");
            let (mut camera, mut hand) = (start, Hand::default());
            hand.down_over(&ground, &mut camera, UPRIGHT, finger(0, from, 0.0));
            for k in 1..=15 {
                let to = (200.0, 440.0 - 10.0 * f64::from(k));
                let before = camera;
                hand.moved(finger(0, to, f64::from(k) * TICK));
                hand.step_over(&ground, &mut camera, UPRIGHT, TICK);
                let far = (camera.pos - before.pos).length();
                most = most.max(far / above);
                assert!(far < above, "{steep} degrees, {above} m high: step {k} went {far} m");
                assert!(stand(&camera).0 >= ground.under(&camera).unwrap() + LOWEST - 1.0e-5, "in the ground");
                let drift = off(seen(&camera, UPRIGHT, touched), to);
                turned += u32::from(far < 1.0e-6);
                // A slope half as steep as the way to the place is no reason to stay: the camera comes to rest on it.
                let gentle = steep.to_radians().tan() < 0.6 * f64::to_radians(-pitch).tan();
                assert!(!gentle || k == 1 || far > 0.01 * above, "{steep} degrees, {above} m high: step {k} went {far} m");
                worst = worst.max(drift);
            }
        }
    }
    // And two fingers that close go up as far as they ask for, wherever that takes them.
    for steep in [0.0, 30.0, 50.0, 60.0, 70.0, 80.0, 88.0f64] {
        for (above, pitch) in [(2.2, -49.0), (3.2, -35.0), (20.0, -60.0), (300.0, -40.0)] {
            let start = camera(20.0, 87.0, 3000.0 + above, 0.0, pitch, 68.0);
            let ground = Foot(steep.to_radians().tan(), start.pos);
            let middle = (200.0, 440.0);
            let touched = along_the_ray(&start, ray(&start, UPRIGHT, middle), 3000.0).expect("the plain");
            let (mut camera, mut hand) = (start, Hand::default());
            let places = |k: i32| [-1.0, 1.0].map(|side| (200.0 + side * (150.0 - 5.0 * f64::from(k)), 440.0));
            (0..2).for_each(|id| hand.down_over(&ground, &mut camera, UPRIGHT, finger(id, places(0)[id as usize], 0.0)));
            for k in 1..=20 {
                let before = camera;
                (0..2).for_each(|id| hand.moved(finger(id, places(k)[id as usize], f64::from(k) * TICK)));
                hand.step_over(&ground, &mut camera, UPRIGHT, TICK);
                let (far, away) = ((camera.pos - before.pos).length(), (touched - before.pos).length());
                assert!(far < 0.2 * away, "{steep} degrees, {above} m high: step {k} of two fingers went {far} m");
                worst = worst.max(off(seen(&camera, UPRIGHT, touched), middle));
            }
            // From 300 points apart to 100: three times as high, less what it takes to find out what they want.
            let times = (stand(&camera).0 - 3000.0) / above;
            assert!((2.7..3.0).contains(&times), "{steep} degrees, {above} m high: {times} times as high");
        }
    }
    println!("{worst} points off, {most} times as far as it is high, {turned} steps that turn");
    assert!(worst < 0.1 && turned > 100, "{worst} points off, {turned} steps that turn");
}

/// Ground that is as high as the ellipsoid changes nothing, to the last bit, for whoever stays 2 m above it.
#[test]
fn e2e_touch_flat_ground_is_none() {
    let mut random = Random(23);
    for _ in 0..300 {
        let ground = High { plain: 0.0, mountain: 0.0, top: DVec3::Z, wide: 2.0 };
        let height = 10.0f64.powf(random.real(1.0, 7.0));
        let start = camera(random.real(-89.0, 89.0), random.real(-180.0, 180.0), height, 40.0, random.real(-90.0, 20.0), 60.0);
        let (mut cameras, mut hands) = ([start; 2], [Hand::default(); 2]);
        for k in 0..12 {
            let place = (random.real(0.0, 400.0), random.real(0.0, 880.0));
            let (what, id, time) = (random.real(0.0, 6.0) as u32, random.real(0.0, 2.0) as u32, f64::from(k) * TICK);
            let ([hand, other], [camera, same]) = (&mut hands, &mut cameras);
            match what {
                0 | 1 => {
                    hand.down(camera, UPRIGHT, finger(id, place, time));
                    other.down_over(&ground, same, UPRIGHT, finger(id, place, time));
                }
                2 => {
                    hand.up(camera, UPRIGHT, finger(id, place, time));
                    other.up_over(&ground, same, UPRIGHT, finger(id, place, time));
                }
                _ => {
                    hand.moved(finger(id, place, time));
                    other.moved(finger(id, place, time));
                }
            }
            hand.step(camera, UPRIGHT, TICK);
            other.step_over(&ground, same, UPRIGHT, TICK);
            assert_eq!((cameras[0], hands[0]), (cameras[1], hands[1]));
        }
    }
}
