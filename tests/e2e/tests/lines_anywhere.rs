//! Rivers and borders in the views that `lines.rs` has none of: from close by, along the ground to the
//! horizon, through any lens, on the finest screens; the finest lines there can be; and in the colours
//! that screens show.
//!
//! Reviews found them wrong there, or found no test that would have noticed if they were. The judge
//! is the same: 64 rays through every pixel ask the lines themselves (`e2e::lines::Courses`). What
//! each test says about "before" is what it finds in the pictures of the first drawing that was
//! reviewed.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Settings};
use atlas_frame::{Features, Frame, Line, MAX_DENSITY, OutputMode, View};
use atlas_geo::{ecef_to_geodetic, enu_basis};
use atlas_globe::{ALBEDO, BORDER_COLOR, LAND_ALBEDO};
use atlas_math::DVec3;
use e2e::land::{Pixels, World, engine_with, land_frame, lit, shoot_land};
use e2e::lines::{
    Courses, Found, LINES, Limits, along, crossings, draw, finest, in_one_edge_and_in_many, in_short_pieces, long_and_short, low_over,
    shipped_on_all_land, stairs, toward, woven,
};
use e2e::reference::{bt709_to_bt2020, pq_oetf, srgb_oetf, tonemap_aces};
use e2e::{Rng, decode_rgb8, engine, gpu_lock, light_of};
use std::cell::OnceCell;
use std::f64::consts::FRAC_PI_4;

const SIZES: [Pixels; 2] = [(320, 240), (240, 520)];

/// From 1.6 m to 1 km. A pixel shows a few millimetres there, and an edge goes from under the viewer's
/// feet as far as anything can be seen. (Before: 0.40 apart, for such an edge was drawn where it is
/// straight in space, under the ground.)
#[test]
fn e2e_lines_are_right_from_close_by() {
    let _gpu = gpu_lock();
    let woven = woven();
    let (mut rng, mut found) = (Rng(0xc105e), Found::default());
    for size in SIZES {
        let mut eng = engine_with(&woven.0, size);
        for n in 0..100 {
            let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(0.2, 3.0)));
            let fov = rng.range(0.4, 1.5);
            let view = if n % 4 < 2 { toward(&mut rng, place, height, size) } else { low_over(&mut rng, place, height, fov, size) };
            found.add(&mut eng, &view, woven, None, |_| true);
        }
    }
    found.within(Limits { stray: 200_000, usual: 0.02, share: 0.002, beside: 0.001, lost: (0.0002, 0.1) }, 80_000);
}

/// Standing on a line, 1.6 to 4 m over it, and looking along it through a lens of 100 to 170 degrees: it
/// comes out from under one's feet, where edges that are straight in space are as deep under the ground
/// as they get, and goes to the horizon. (Before: 0.12 apart.) Other lines pass far to one's side, and are cut
/// where they get behind the viewer. (When the ends of an edge were moved after that, one that was cut 28 cm before
/// the plane of the eyes went behind it, and all 209 pixels of the edge were gone.)
#[test]
fn e2e_a_line_goes_on_under_ones_feet() {
    let _gpu = gpu_lock();
    let woven = woven();
    let (mut rng, mut found) = (Rng(0xfee7), Found::default());
    let size = (640, 480);
    let mut eng = engine_with(&woven.0, size);
    for n in 0..60 {
        let (there, height) = (woven.1[n % 2].somewhere_along(&mut rng), rng.range(1.6, 4.0));
        let (down, fov) = (rng.range(0.2, 2.0), rng.range(100.0, 170.0).to_radians());
        found.add(&mut eng, &along(&mut rng, there, height, down, fov, size), woven, None, |_| true);
    }
    found.within(Limits { stray: 200_000, usual: 0.01, share: 0.002, beside: 0.001, lost: (0.0002, 0.1) }, 40_000);
}

/// A line is drawn from its first corner to its last one, and nobody may see which is which. The other
/// tests look along a line as it goes. This one looks back to where it comes from, with the horizon in
/// the picture: from two metres up, and from 10 to 20 cm, where the middle of a long edge is farther
/// under the ground than the viewer is above it. (Before: 0.41 apart from down there, where a quarter
/// of all that should be seen was gone, for an edge was behind the horizon as soon as the straight way
/// between its ends was. From two metres it was 0.02, but 0.10 later on, when all other lines were as
/// wide as they have to be, and nothing had noticed: no pixel on the ground was taken for smaller than
/// a thousandth of one in the picture.)
///
/// From 10 to 20 cm up a line was less exact, and by how much was chance. An edge may be 5 km long, and
/// 32 bits say to a fifth of a millimetre where its ends are. A pixel before one's feet may be no larger
/// than that: here 0.26 mm is the least. So what was seen of a line there could be up to a pixel beside
/// its place. What is allowed was taken from what 40 pictures happened to show: 0.0275 apart, and in no
/// pixel more than 0.16 of a line that should be seen and is not. It was 0.03 and 0.2. A driver that rounds
/// elsewhere had 0.0312 and 0.23 in the same ones. Now there are 160 of them, the first 40 are the same,
/// and what is allowed held for others, too: with 32 seeds, which are 5,120 pictures, 160 were at most
/// 0.0341 apart, and no pixel missed more than 0.41 of a line. So it is 0.04, and half a pixel. (All else is
/// as it was: 0.5% of the pixels may miss one, and what all of them together cover has to be right to 0.5%.
/// With these 32 it held.) Since then an edge is told from the place where it is nearest to the viewer.
/// That one is exact, and the next test asks for as much from down there as from two metres up.
#[test]
fn e2e_a_line_is_as_right_where_it_comes_from() {
    let _gpu = gpu_lock();
    let woven = woven();
    let size = (640, 360);
    let mut eng = engine_with(&woven.0, size);
    let standing = Limits { stray: 1_000_000, usual: 0.008, share: 0.001, beside: 0.0001, lost: (0.0001, 0.1) };
    let lying = Limits { usual: 0.04, share: 0.005, lost: (0.005, 0.5), ..standing };
    let sets = [
        (40, [1.6, 2.5], [50.0, 100.0], 1.0, standing),
        (40, [1.6, 2.5], [50.0, 100.0], 3.0, standing),
        (40, [1.6, 2.5], [120.0, 165.0], 1.0, standing),
        (160, [0.1, 0.2], [50.0, 100.0], 1.0, lying),
    ];
    for (pictures, height, lens, density, limits) in sets {
        let (mut rng, mut found) = (Rng(0xbac4), Found::default());
        for n in 0..pictures {
            let (place, way) = woven.1[n % 2].somewhere_along(&mut rng);
            let (height, down) = (rng.range(height[0], height[1]), rng.range(5.0f64, 30.0).to_radians().tan());
            let fov = rng.range(lens[0], lens[1]).to_radians();
            let view = View { density, ..along(&mut rng, (place, way * -1.0), height, down, fov, size) };
            found.add(&mut eng, &view, woven, None, |_| true);
        }
        found.within(limits, 10_000);
    }
}

/// From 2 to 20 cm over the ground, looking along a line both ways. A pixel shows a twentieth of a
/// millimetre there and more, and an edge goes on for up to 5 km, where 32 bits know a place to a fifth of
/// one. (Before, when an edge was told from its two ends, four such sets of pictures had rivers 0.034 to
/// 0.052 apart and borders 0.042 to 0.075, and pixels in which up to 0.45 of a line was missing. Now none
/// is missing in any of 16 sets.)
#[test]
fn e2e_lines_are_right_from_a_fingers_width_up() {
    let _gpu = gpu_lock();
    let woven = woven();
    let size = (640, 360);
    let (mut rng, mut found) = (Rng(0xf1_96e5), Found::default());
    let mut eng = engine_with(&woven.0, size);
    for n in 0..80 {
        let (place, way) = woven.1[n % 2].somewhere_along(&mut rng);
        let way = if n % 4 < 2 { way } else { way * -1.0 };
        let (height, down) = (10f64.powf(rng.range(-1.7, -0.7)), rng.range(5.0f64, 30.0).to_radians().tan());
        let fov = rng.range(50.0, 100.0f64).to_radians();
        found.add(&mut eng, &along(&mut rng, (place, way), height, down, fov, size), woven, None, |_| true);
    }
    found.within(Limits { stray: 1_000_000, usual: 0.008, share: 0.001, beside: 0.0001, lost: (0.0001, 0.1) }, 10_000);
}

/// From 10 m to 300 km over the ground, and up to where the horizon hides it. (Before: 0.15 apart.)
#[test]
fn e2e_lines_are_right_up_to_the_horizon() {
    let _gpu = gpu_lock();
    let woven = woven();
    let (mut rng, mut found) = (Rng(0x4012), Found::default());
    for size in SIZES {
        let mut eng = engine_with(&woven.0, size);
        for n in 0..100 {
            let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(1.0, 5.5)));
            let fov = rng.range(0.3, 1.2);
            let view = low_over(&mut rng, place, height, fov, size);
            found.add(&mut eng, &view, woven, None, |_| true);
        }
    }
    found.within(Limits { stray: 60_000, usual: 0.031, share: 0.006, beside: 0.002, lost: (0.0003, 0.2) }, 90_000);
}

/// Through lenses of 100 to 170 degrees, which enlarge what is at a side of the picture up to a hundred
/// times, and in a picture that is 25 times as wide as it is high. (Before: 0.25 apart, and lines went
/// on for hundreds of pixels where there are none.)
#[test]
fn e2e_lines_are_right_through_any_lens() {
    let _gpu = gpu_lock();
    let woven = woven();
    let mut rng = Rng(0x1e45);
    for (size, lens, pictures, pixels) in
        [((1280, 960), [100.0, 170.0], 30, 40_000), ((640, 480), [100.0, 140.0], 40, 15_000), ((2560, 100), [30.0, 90.0], 40, 9_000)]
    {
        let mut found = Found::default();
        let mut eng = engine_with(&woven.0, size);
        for n in 0..pictures {
            let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(1.0, 7.0)));
            let mut view = toward(&mut rng, place, height, size);
            view.camera.fov_y = rng.range(lens[0], lens[1]).to_radians();
            found.add(&mut eng, &view, woven, None, |_| true);
        }
        found.within(Limits { stray: 200_000, usual: 0.034, share: 0.004, beside: 0.0015, lost: (0.001, 0.6) }, pixels);
    }
}

/// The lens through which a line in a corner of the picture reaches so far to its side. (1 is to where
/// one would have to look back to see it. No picture shows all of such a line: `docs/parts/lines.md`,
/// "Known flaws".)
fn lens(size: Pixels, density: f64, reach: f64) -> f64 {
    let [width, height] = [size.0, size.1].map(f64::from);
    let up = (reach * height / (3.0 * density * (width / height).hypot(1.0))).sqrt();
    (2.0 * up.atan()).min(170f64.to_radians())
}

/// Lines of up to 24 pixels, on every screen through the widest lenses that show all of them. They
/// are many degrees wide there, and one side of a line may be several times as far away as the other.
/// (Before: 0.15 apart. And still 0.11 for as long as a pixel took the width from how far away the
/// line is where it is nearest in the picture, not on the ground.)
#[test]
fn e2e_wide_lines_are_right_through_wide_lenses() {
    let _gpu = gpu_lock();
    let woven = woven();
    let (mut rng, mut found) = (Rng(0x3a1d), Found::default());
    for size in [(1280, 720), (320, 240), (240, 520), (2560, 100), (8192, 16)] {
        let mut eng = engine_with(&woven.0, size);
        for n in 0..40 {
            let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(1.0, 7.0)));
            let mut view = toward(&mut rng, place, height, size);
            let density = f64::powf(f64::from(MAX_DENSITY), rng.unit());
            view.density = density as f32;
            view.camera.fov_y = lens(size, density, rng.range(0.1, 0.9));
            found.add(&mut eng, &view, woven, None, |_| true);
        }
    }
    found.within(Limits { stray: 300_000, usual: 0.028, share: 0.001, beside: 0.001, lost: (0.0005, 0.2) }, 200_000);
}

/// From right over a line, but looking so far to its side that it is not in the picture, and nothing but
/// the edge of its band is. `toward`: the place in the picture that is nearest to the line, to the right
/// and down from the middle, 1 for its sides. `far`: how far beside the line the ground is that is seen
/// there, in metres from a metre up.
fn beside((place, way): (DVec3, DVec3), height: f64, toward: [f64; 2], far: f64, fov: f64, size: Pixels) -> View {
    let there = ecef_to_geodetic(place);
    let (_, _, up) = enu_basis(there.lat, there.lon);
    let aside = way.cross(up).normalize();
    // To that ground, and from there upwards and away from the line.
    let (down, away) = ((aside * far - up).normalize(), (aside + up * far).normalize());
    let tan = (0.5 * fov).tan();
    let [x, y] = [toward[0] * tan * f64::from(size.0) / f64::from(size.1), toward[1] * tan];
    let far_out = x.hypot(y);
    let ahead = (down + away * far_out).normalize();
    // In the picture from its middle to that place, and what is down there.
    let out = (down * far_out - away).normalize();
    let lower = (out * y + ahead.cross(out) * x).normalize();
    let eye = place + up * height;
    lit(Camera::look_at(eye, eye + ahead * height, -lower, fov), size)
}

/// Lines beside a corner of the picture, or beside one of its sides, by four to nine tenths of half their
/// width: from 10 m to 10 km up, through an ordinary lens and through the widest that show all of such a
/// line. There it is far out, and the more so, the wider it is: up to twenty times as far from the middle
/// of the picture as the side that its band comes in from. (Before: 0.1 to 0.3 apart through the wide
/// ones, for of many lines there was nothing. And still 0.006 to 0.03 for as long as a pixel took both
/// sides of a band for parallel and did not know how far it reaches along the line, with one in 60,000
/// that showed a line where there is none.)
#[test]
fn e2e_a_line_beside_the_picture_reaches_into_it() {
    let _gpu = gpu_lock();
    let (lines, _) = crossings();
    let mut rng = Rng(0xbe51de);
    for size in [(640, 480), (240, 520), (2560, 100), (8192, 16)] {
        let mut eng = engine_with(&lines.0, size);
        for reach in [0.01, 0.7, 0.95] {
            let mut found = Found::default();
            for n in 0..36 {
                let density = [1.0, 3.0, 8.0][n / 2 % 3];
                let fov = lens(size, density, reach);
                let half_a_line = [1.5, 0.9][n % 2] * density * 2.0 * (0.5 * fov).tan() / f64::from(size.1);
                let toward = [[1.0, 1.0], [1.0, 0.0], [0.0, 1.0]][n / 6 % 3].map(|side| if rng.unit() < 0.5 { side } else { -side });
                let (there, height) = (lines.1[n % 2].somewhere_along(&mut rng), 10f64.powf(rng.range(1.0, 4.0)));
                let view = beside(there, height, toward, rng.range(0.4, 0.9) * half_a_line, fov, size);
                found.add(&mut eng, &View { density: density as f32, ..view }, lines, None, |_| true);
            }
            found.within(Limits { stray: 1_000_000, usual: 0.004, share: 0.0015, beside: 0.00001, lost: (0.00005, 0.1) }, 10_000);
            assert!(found.apart.iter().all(|apart| apart.worst < 0.3), "{:?}", found.apart);
        }
    }
}

/// Through lenses wider than those that show all of such lines. A line that is behind the viewer and
/// reaches into the picture all the same is left out then (a known flaw), but no line is where none is:
/// in a ribbon up to 60 degrees, where all lines are right that are not behind the viewer, around one's
/// feet up to 170 degrees, and on a screen with three pixels for one. (When triangles went on beyond the
/// picture, and an edge took its direction from its first end even if that was a million pixels away,
/// one pixel in 140 showed a line that is not there.)
#[test]
fn e2e_a_lens_too_wide_for_lines_shows_none_where_there_are_none() {
    let _gpu = gpu_lock();
    let woven = woven();
    let (size, mut rng, mut ribbon) = ((8192, 16), Rng(0x51bb), Found::default());
    let mut eng = engine_with(&woven.0, size);
    for n in 0..150 {
        let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(0.2, 6.0)));
        let fov = rng.range(20.0, 60.0f64).to_radians();
        let mut view = if n % 4 < 2 { toward(&mut rng, place, height, size) } else { low_over(&mut rng, place, height, fov, size) };
        view.camera.fov_y = fov;
        ribbon.add(&mut eng, &view, woven, None, |_| true);
    }
    ribbon.within(Limits { stray: 1_000_000, usual: 0.03, share: 0.004, beside: 0.001, lost: (0.0001, 0.1) }, 10_000);

    let (size, mut rng, mut feet) = ((2560, 100), Rng(0xfee75), Found::default());
    let mut eng = engine_with(&woven.0, size);
    for n in 0..80 {
        let ((place, way), height) = (woven.1[n % 2].somewhere_along(&mut rng), rng.range(1.6, 4.0));
        let up = place.normalize();
        let side = way.cross(up);
        let eye = place + (up + side * rng.range(-2.0, 2.0) + way * rng.range(-2.0, 2.0)) * height;
        let (turn, pitch) = (rng.range(0.0, std::f64::consts::TAU), rng.range(-90.0, 45.0f64).to_radians());
        let ahead = (way * turn.cos() + side * turn.sin()) * pitch.cos() + up * pitch.sin();
        let mut view = toward(&mut rng, place, height, size);
        view.camera = Camera::look_at(eye, eye + ahead, rng.direction(), rng.range(100.0, 170.0f64).to_radians());
        feet.add(&mut eng, &view, woven, None, |_| true);
    }

    let (size, mut rng, mut dense) = ((640, 360), Rng(0x1e45), Found::default());
    let mut eng = engine_with(&woven.0, size);
    for n in 0..60 {
        let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(1.0, 7.0)));
        let mut view = View { density: 3.0, ..toward(&mut rng, place, height, size) };
        view.camera.fov_y = rng.range(160.0, 170.0f64).to_radians();
        dense.add(&mut eng, &view, woven, None, |_| true);
    }

    for found in [&feet, &dense] {
        println!("{found:?}");
        assert!(found.stray.0 * 500_000 < found.clear && found.stray.1 < 0.33, "{found:?}");
        assert!(found.apart.iter().all(|apart| apart.covered[0] < 1.001 * apart.covered[1]), "{found:?}");
    }
}

/// The same from right over it, where a line turns sharply again and again: on the outside of a bend
/// it ends in a round corner, as far from its middle as everywhere else. (Before: 0.17 apart, and
/// still 0.15 with the width from there.)
#[test]
fn e2e_wide_lines_turn_in_round_corners() {
    let _gpu = gpu_lock();
    let woven = woven();
    let (mut rng, mut found) = (Rng(0xbe4d), Found::default());
    let size = (320, 240);
    let mut eng = engine_with(&woven.0, size);
    for n in 0..80 {
        let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(3.0, 4.0)));
        let density = rng.range(4.0, f64::from(MAX_DENSITY));
        let (eye, target) = (place + place.normalize() * height, place + rng.direction() * (0.2 * height));
        let camera = Camera::look_at(eye, target, rng.direction(), lens(size, density, rng.range(0.3, 0.9)));
        let view = View { camera, density: density as f32, ..toward(&mut rng, place, height, size) };
        found.add(&mut eng, &view, woven, None, |_| true);
    }
    found.within(Limits { stray: 1_000_000, usual: 0.011, share: 0.001, beside: 0.0001, lost: (0.0001, 0.35) }, 200_000);
}

/// From 1.6 to 4 m over the ground and at most twice as far beside a line, in any direction, up, down
/// and with the head at any angle: there may be a line on both sides of one's feet, and before and
/// behind them. (Before: 0.54 apart, and still 0.07 with the width from there. And an edge may end
/// behind the viewer only when it is raised to the ground: nothing had noticed when it was not cut
/// there, which is 0.26 apart.)
#[test]
fn e2e_lines_around_ones_feet_are_right_in_any_direction() {
    let _gpu = gpu_lock();
    let woven = woven();
    let (mut rng, mut found) = (Rng(0xfee75), Found::default());
    for size in [(640, 480), (2560, 100)] {
        let mut eng = engine_with(&woven.0, size);
        for n in 0..80 {
            let ((place, way), height) = (woven.1[n % 2].somewhere_along(&mut rng), rng.range(1.6, 4.0));
            let up = place.normalize();
            let side = way.cross(up);
            let eye = place + (up + side * rng.range(-2.0, 2.0) + way * rng.range(-2.0, 2.0)) * height;
            let (turn, pitch) = (rng.range(0.0, std::f64::consts::TAU), rng.range(-90.0, 45.0f64).to_radians());
            let ahead = (way * turn.cos() + side * turn.sin()) * pitch.cos() + up * pitch.sin();
            let mut view = toward(&mut rng, place, height, size);
            view.camera = Camera::look_at(eye, eye + ahead, rng.direction(), lens(size, 1.0, rng.range(0.01, 0.9)));
            found.add(&mut eng, &view, woven, None, |_| true);
        }
    }
    found.within(Limits { stray: 1_000_000, usual: 0.012, share: 0.001, beside: 0.0001, lost: (0.0003, 0.25) }, 150_000);
}

/// Lines that are exactly upright in the picture, or exactly level, through the middle of pixels or
/// between them: seen from right above a place where two of them cross, north up, or looking along
/// one. From one pixel to the next nothing changes there but to one side, and a pixel can be on the
/// line and nowhere beside it. (Nobody may divide by that. Before: 0.011 apart.)
#[test]
fn e2e_lines_along_the_rows_and_columns_of_a_picture_are_right() {
    let _gpu = gpu_lock();
    let (made, places) = crossings();
    let (mut rng, mut found) = (Rng(0xc055), Found::default());
    for size in [(641, 361), (640, 360)] {
        let mut eng = engine_with(&made.0, size);
        for n in 0..60 {
            let (place, height) = (places[n % 2], 10f64.powf(rng.range(0.3, 7.0)));
            let up = place.normalize();
            let down = up * -rng.range(0.1, 3.0);
            let (ahead, over) = match n / 2 % 3 {
                0 => (-up, DVec3::Z),
                1 => (DVec3::Z + down, up),
                _ => (DVec3::Z.cross(up) + down, up),
            };
            let camera = Camera::look_at(place + up * height, place + up * height + ahead, over, rng.range(0.5, 2.0));
            let view = View { camera, density: rng.range(1.0, 3.0) as f32, ..toward(&mut rng, place, height, size) };
            found.add(&mut eng, &view, made, None, |_| true);
        }
    }
    found.within(Limits { stray: 1_000_000, usual: 0.008, share: 0.001, beside: 0.0001, lost: (0.0001, 0.1) }, 200_000);
}

/// In a picture that is as wide as any and only 16 pixels high: from side to side it shows 149 to 176
/// degrees, and what is on the ground is drawn up to 700 times as large there as in the middle.
/// (Before: 0.24 apart.)
#[test]
fn e2e_lines_are_right_in_a_picture_like_a_ribbon() {
    let _gpu = gpu_lock();
    let woven = woven();
    let (mut rng, mut found) = (Rng(0x51bb), Found::default());
    let size = (8192, 16);
    let mut eng = engine_with(&woven.0, size);
    for n in 0..150 {
        let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(0.2, 6.0)));
        let fov = rng.range(0.8, 6.0f64).to_radians();
        let mut view = if n % 4 < 2 { toward(&mut rng, place, height, size) } else { low_over(&mut rng, place, height, fov, size) };
        view.camera.fov_y = fov;
        found.add(&mut eng, &view, woven, None, |_| true);
    }
    found.within(Limits { stray: 200_000, usual: 0.03, share: 0.004, beside: 0.003, lost: (0.001, 0.2) }, 10_000);
}

/// On screens with one to eight pixels where an ordinary one has one, lines have as many times as many.
/// (Before: 0.037 apart.)
#[test]
fn e2e_lines_are_as_wide_as_a_screen_is_dense() {
    let _gpu = gpu_lock();
    let woven = woven();
    let (mut rng, mut found) = (Rng(0xde45e), Found::default());
    for size in SIZES {
        let mut eng = engine_with(&woven.0, size);
        for n in 0..60 {
            let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(3.0, 7.5)));
            let density = rng.range(1.0, f64::from(MAX_DENSITY)) as f32;
            let view = View { density, ..toward(&mut rng, place, height, size) };
            found.add(&mut eng, &view, woven, None, |_| true);
        }
    }
    found.within(Limits { stray: 1_000_000, usual: 0.032, share: 0.002, beside: 0.002, lost: (0.0005, 0.2) }, 75_000);
}

/// The finest lines, from as far away as they begin to be seen and up to ten times closer: they grow
/// from nothing to all of their width within one edge. (Before: 0.07 apart, and 3 % too little.)
#[test]
fn e2e_the_finest_lines_grow_along_their_edges() {
    let _gpu = gpu_lock();
    let finest = finest();
    let (mut rng, mut found) = (Rng(0xf14e57), Found::default());
    for size in SIZES {
        let mut eng = engine_with(&finest.0, size);
        for n in 0..100 {
            let (place, begins) = finest.1[n % 2].somewhere_ranked(&mut rng);
            // (From as high a pixel shows about so much. It depends on the lens.)
            let height = begins * f64::from(size.1) * f64::powf(10.0, -rng.unit());
            found.add(&mut eng, &toward(&mut rng, place, height, size), finest, None, |_| true);
        }
    }
    found.within(Limits { stray: 200_000, usual: 0.018, share: 0.002, beside: 0.0003, lost: (0.0002, 0.1) }, 60_000);
}

/// Along lines that go straight for a thousand kilometres in pieces of 3 or of 12 steps. In a pixel far
/// away there are the ends of several, and none of them may show: it is a string, not beads. (Before:
/// 0.04 apart.)
#[test]
fn e2e_a_line_in_short_pieces_is_one_line() {
    let _gpu = gpu_lock();
    let pieces = in_short_pieces();
    let (mut rng, mut found) = (Rng(0xbead5), Found::default());
    let size = (320, 240);
    let mut eng = engine_with(&pieces.0, size);
    for n in 0..80 {
        let (there, height) = (pieces.1[n % 2].somewhere_along(&mut rng), 10f64.powf(rng.range(0.5, 5.0)));
        // (With the horizon in the picture.)
        let (down, fov) = (rng.range(0.0, 0.3), rng.range(0.4, 1.2));
        found.add(&mut eng, &along(&mut rng, there, height, down, fov, size), pieces, None, |_| true);
    }
    // (Every edge alone would cover 0.08 % too much where the next one is a good deal farther away.)
    found.within(Limits { stray: 1_000_000, usual: 0.008, share: 0.0005, beside: 0.0002, lost: (0.0001, 0.1) }, 15_000);
    // (Where a tile ends the next one goes on with the line. When a line was taken to end at the upper side
    // of one, a review found, it was 0.4 off there, and this test did not notice.)
    assert!(found.apart.iter().all(|apart| apart.worst < 0.3), "{:?}", found.apart);
}

/// 80 pictures along the lines of a world, toward places that `somewhere` says, with the way a line goes there. They are
/// taken from so many degrees over the ground and from so far away, in metres, as a power of ten.
fn low_along(
    world: &(World, [Courses; 2]),
    rng: &mut Rng,
    [low, far]: [[f64; 2]; 2],
    somewhere: impl Fn(&Courses, &mut Rng) -> (DVec3, DVec3),
) -> Found {
    let (size, mut found) = ((320, 240), Found::default());
    let mut eng = engine_with(&world.0, size);
    for n in 0..80 {
        let (place, way) = somewhere(&world.1[n % 2], rng);
        let there = ecef_to_geodetic(place);
        let (_, _, up) = enu_basis(there.lat, there.lon);
        // (Which way it goes on the ground there.)
        let way = (way - up * way.dot(up)).normalize();
        let (low, aside) = (rng.range(low[0], low[1]).to_radians(), rng.range(-0.1, 0.1));
        let back = (way + way.cross(up) * aside).normalize() * low.cos() + up * low.sin();
        let eye = place + back * 10f64.powf(rng.range(far[0], far[1]));
        found.add(&mut eng, &lit(Camera::look_at(eye, place, up, FRAC_PI_4), size), world, None, |_| true);
    }
    found
}

/// Where edges as long as there are any take turns with some of two steps, seen from 200 to 3,200 km away, along the
/// line and one to five degrees over the ground. There a pixel is far longer on the ground than two steps, and one in
/// which a long edge ends and the next one begins shows the line only if one of the two knows that it goes on. (An
/// edge that is raised from afar ends before its corner. When the next corners were counted from there, those of the
/// short edge lay behind the end, and the line was taken to be over: some pixels that it covers all of showed 0.6 of
/// it.)
#[test]
fn e2e_a_long_edge_goes_on_in_a_short_one() {
    let _gpu = gpu_lock();
    let found = low_along(long_and_short(), &mut Rng(0x10_f02), [[1.0, 5.0], [5.3, 6.5]], Courses::somewhere_along);
    found.within(Limits { stray: 1_000_000, usual: 0.02, share: 0.002, beside: 0.0002, lost: (0.0002, 0.1) }, 5_000);
    for (pixels, lacking) in found.apart.map(|apart| apart.full) {
        println!("Of {pixels} pixels that a line covers all of none lacks more than {lacking:.3} of it");
        assert!(pixels > 1_000 && lacking < 0.1, "{lacking} of a line is missing, in {pixels} pixels that it covers all of");
    }
}

/// Where a line turns right after such a short edge, 1,000 to 3,200 km away and 5 to 15 degrees over the ground: a pixel
/// that has the turn in it shows what is there of the line. (When an edge looked at one more corner only, it took the
/// line to go straight on from there, and such a pixel showed all of it.)
#[test]
fn e2e_a_long_edge_ends_where_the_line_turns_after_a_short_one() {
    let _gpu = gpu_lock();
    let found = low_along(stairs(), &mut Rng(0x57a125), [[5.0, 15.0], [6.0, 6.5]], Courses::around_a_turn);
    for [pixels, wrong] in found.apart.map(|apart| apart.seem_full) {
        println!("Of {pixels} pixels that show all of a line {wrong} have less than 0.9 of it");
        assert!(pixels > 300 && wrong * 100 < pixels, "{wrong} of {pixels} pixels that show all of a line have less than 0.9 of it");
    }
}

/// The judge says the same of a line whether it has corners on its way or none. (It did not: up to 4.9 km over a
/// pole it knew nothing of a line from corner to corner of the face there. So whoever looked at one from there would
/// have found too much in a picture that was right.)
#[test]
fn e2e_the_judge_of_lines_does_not_ask_for_their_corners() {
    let ([one, many], pole) = in_one_edge_and_in_many();
    let mut rng = Rng(0x1_0a11);
    for height in [2.0, 100.0, 4.0e3, 6.0e3, 1.0e5, 1.0e6] {
        for _ in 0..4 {
            let view = toward(&mut rng, pole, height, (96, 64));
            let [one, many] = [&one, &many].map(|courses| courses.covered(&view));
            let (mut all, mut other) = (0.0, 0.0);
            for (x, y) in (0..64).flat_map(|y| (0..96).map(move |x| (x, y))) {
                let (one, many) = (one.at(x, y), many.at(x, y));
                assert!((one - many).abs() < 0.07, "{one} and {many} at {x}, {y}: {view:?}");
                (all, other) = (all + one, other + many);
            }
            assert!(all > 50.0 && (all / other - 1.0).abs() < 0.002, "{all} and {other} pixels from {height} m");
        }
    }
}

/// The rivers and borders that ship, all of them, from where a pixel shows 10 to 20 m. Here the long
/// edges, which `lines.rs` leaves out, have to be where they are: they are cut where a whole step, of
/// which each is 49 m long, is as good as on them. (Before: 0.11 to 0.12 apart, for they were cut at the
/// step that is nearest to the middle.)
#[test]
fn e2e_long_edges_stay_where_they_are_when_they_are_cut() {
    let _gpu = gpu_lock();
    let shipped = shipped_on_all_land();
    let (mut rng, mut found, mut pictures) = (Rng(0xc07), Found::default(), 0);
    let is_last = |frame: &Frame| Line::ALL.iter().flat_map(|line| frame.lines_of(*line)).all(|tile| tile.push[3] >> 4 & 15 == 0);
    for size in SIZES {
        let mut eng = engine_with(&shipped.0, size);
        for n in 0..150 {
            let (place, fov) = (shipped.1[n % 2].somewhere(&mut rng), rng.range(0.4, 1.5));
            let height = rng.range(10.0, 20.0) * f64::from(size.1) / (2.0 * (0.5 * fov).tan());
            let mut view = toward(&mut rng, place, height, size);
            view.camera.fov_y = fov;
            found.add(&mut eng, &view, shipped, None, |frame| {
                pictures += u32::from(is_last(frame));
                is_last(frame)
            });
        }
    }
    assert!(pictures > 150, "{pictures} pictures with nothing but the last level");
    found.within(Limits { stray: 1_000_000, usual: 0.05, share: 0.003, beside: 0.001, lost: (0.003, 1.0) }, 80_000);
}

/// Somebody who flies low over the ground and turns their head by a tenth of a pixel sees the same
/// lines: none that flashes in one picture and is gone in the next. And from a thousandth of a pixel
/// beside the picture is the same. (Before: 40 pixels jumped by more than a half, up to 0.91.)
///
/// Only where nothing of any line is may something come and go. Seen from so low a line's sharp bend or its end goes on
/// for some pixels, as far as the triangle of its edge does (`docs/parts/lines.md`, "Known flaws"). The corners of that
/// are rounded to a sixteenth of a pixel. Where one lies just between two such places, the triangle's side moves over
/// the middle of a pixel, or off it, when the viewer moves by next to nothing.
///
/// The 0.012 were measured with files that had no such scene. Those that were made after them have one: `n` = 93, 520 m
/// up, pixel 343, 180, which shows -0.0003 of a river or 0.0628. This test found it with SwiftShader on an Intel
/// processor, where it changed by 0.0630. On an ARM it changes by just as much for other moves that are as small, and it
/// did before `goes_on` in `line.vert` counted the next corners from where an end was, too. The judge says that no line
/// is there. So it is asked about each pixel that changes by more, before and after: if any of a line is in it, that is
/// as wrong as ever.
#[test]
fn e2e_lines_do_not_flash_when_the_viewer_moves() {
    let _gpu = gpu_lock();
    let (world, courses) = shipped_on_all_land();
    let size = (640, 360);
    let mut eng = engine_with(world, size);
    let mut rng = Rng(0xf1a5);
    // How many pixels were compared, and by how much one of them changed at most.
    let (mut pixels, mut most) = ([0u32; 2], [0.0f64; 2]);
    // How many changed by more though nothing is there, and by how much one of these did at most.
    let mut come_and_go = (0, 0.0f64);
    for n in 0..160 {
        let (place, height) = (courses[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(1.0, 4.0)));
        let fov = rng.range(0.5, 1.2);
        let view = low_over(&mut rng, place, height, fov, size);
        let camera = view.camera;
        let pixel = 2.0 * (0.5 * fov).tan() / f64::from(size.1);
        let ahead = camera.forward() + (camera.up() * 0.8 + camera.right() * 0.6) * (0.1 * pixel);
        let turned = Camera::look_at(camera.pos, camera.pos + ahead * 1000.0, camera.up(), fov);
        let moved = Camera { pos: camera.pos + rng.direction() * (0.001 * pixel * height), ..camera };
        let (before, there) = draw(&mut eng, &view, world, LINES);
        for (k, camera) in [turned, moved].into_iter().enumerate() {
            let next = View { camera, ..view };
            let (after, here) = draw(&mut eng, &next, world, LINES);
            // (Another level has other corners. How it comes is in `lines.rs`.)
            let tiles =
                |frame: &Frame| Line::ALL.map(|line| frame.lines_of(line).iter().map(|tile| (tile.first, tile.count)).collect::<Vec<_>>());
            if tiles(&there) != tiles(&here) {
                continue;
            }
            // (The judge draws all of both pictures, so it is asked for hardly any.)
            let judged = OnceCell::new();
            let is_nothing_there = |i: usize| {
                let right = judged.get_or_init(|| [&view, &next].map(|view| courses.each_ref().map(|courses| courses.covered(view))));
                right.iter().flatten().all(|right| right.at(i % size.0 as usize, i / size.0 as usize) == 0.0)
            };
            for (i, (a, b)) in before.iter().zip(&after).enumerate().filter_map(|(i, (a, b))| Some((i, a.zip(*b)?))) {
                // What is under a border nobody sees.
                let river = if a[1].max(b[1]) > 0.5 { 0.0 } else { (a[0] - b[0]).abs() };
                let change = river.max((a[1] - b[1]).abs());
                pixels[k] += 1;
                if k == 1 && change >= 0.012 && is_nothing_there(i) {
                    come_and_go = (come_and_go.0 + 1, change.max(come_and_go.1));
                } else {
                    most[k] = most[k].max(change);
                }
            }
        }
    }
    println!("turned and moved: {pixels:?} pixels, one changed by {most:.4?} at most; where nothing is {come_and_go:?}");
    assert!(pixels.iter().all(|pixels| *pixels > 20_000_000), "{pixels:?}");
    assert!(most[0] < 0.5 && most[1] < 0.012, "{most:?}");
    assert!(come_and_go.0 <= 4 && come_and_go.1 < 0.33, "{come_and_go:?}");
}

/// What a picture says: light, or the steps of a screen.
fn numbers(eng: &Engine) -> Vec<[f64; 3]> {
    let of = |bytes: &[u8]| match eng.output() {
        OutputMode::LinearHdr => [0, 2, 4].map(|at| f64::from(light_of([bytes[at], bytes[at + 1]]))),
        OutputMode::SdrSrgb => decode_rgb8(eng.pixel_layout(), bytes)[0].map(f64::from),
        OutputMode::SdrSrgb10 | OutputMode::Hdr10Pq => {
            let packed = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            [0, 10, 20].map(|at| f64::from(packed >> at & 1023))
        }
    };
    eng.pixels().chunks_exact(eng.pixels().len() / (eng.size().0 * eng.size().1) as usize).map(of).collect()
}

/// What it has to say for this light.
fn encoded(light: [f64; 3], output: OutputMode) -> [f64; 3] {
    match output {
        OutputMode::LinearHdr => light,
        OutputMode::SdrSrgb => light.map(|light| 255.0 * srgb_oetf(tonemap_aces(light))),
        OutputMode::SdrSrgb10 => light.map(|light| 1023.0 * srgb_oetf(tonemap_aces(light))),
        OutputMode::Hdr10Pq => bt709_to_bt2020(light).map(|light| 1023.0 * pq_oetf(light * 203.0 / 10_000.0)),
    }
}

/// On every screen a line has the light and the air of the ground that it is on. Rivers are under the
/// graticule and borders over it.
///
/// What a pixel has to show follows from two pictures that have no lines in them, one of a globe that
/// is all land and one of a globe that is all sea. Whatever light and air do, they do it to every
/// colour of the ground alike: what is seen goes in a straight line with it, and two places on that
/// line give the third. (Before this test nothing would have noticed borders of half their strength on
/// ordinary screens, or none at all in HDR10.)
#[test]
fn e2e_lines_have_the_light_of_the_ground_on_every_screen() {
    let _gpu = gpu_lock();
    let (world, courses) = woven();
    let size = (320, 200);
    let mut linear = engine_with(world, size);
    // And how far a number may be from what it has to be: steps of a screen, or a part of the light.
    let outputs = [(OutputMode::SdrSrgb, 1.0), (OutputMode::SdrSrgb10, 1.6), (OutputMode::Hdr10Pq, 1.0), (OutputMode::LinearHdr, 0.004)];
    let mut screens = outputs.map(|(output, most)| {
        let mut eng = engine(size.0, size.1, output);
        eng.set_land(Some(&world.corners)).expect("lines");
        (eng, most, 0.0f64)
    });
    let mut rng = Rng(0xc0104);
    // Pixels that a river covers, and a border: anywhere, and where the graticule is.
    let (mut covered_by, mut crossed) = ([0u32; 2], [0u32; 2]);
    let air = Features::ATMOSPHERE.with(Features::SUN);
    for n in 0..24 {
        let (place, height) = (courses[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(5.0, 7.5)));
        let mut view = toward(&mut rng, place, height, size);
        // At any time of the day, in dim and in bright pictures.
        view.sun_dir = (place.normalize() + rng.direction() * 0.9).normalize();
        view.exposure = rng.range(1.0, 5.0) as f32;
        let (covered, _) = draw(&mut linear, &view, world, LINES);
        let mut without = |features: Features| shoot_land(&mut linear, &view, world, features, 0).0.rgba;
        let [land, sea] = [air.with(Features::LAND), air].map(&mut without);
        let [land_with, sea_with] = [Features::LAND, Features::NONE].map(|ground| without(air.with(Features::GRATICULE).with(ground)));
        // What the light has to be. (Not where there is as good as no line, nor where there are both: how
        // much of a river is under a border nobody knows.)
        let right = |i: usize| {
            let [river, border] = covered[i].filter(|[river, border]| river.max(*border) > 0.02 && river.min(*border) < 0.01)?;
            Some([0, 1, 2].map(|rgb| {
                let [land, sea, land_with, sea_with] = [&land, &sea, &land_with, &sea_with].map(|picture| f64::from(picture[i][rgb]));
                let slope = (land - sea) / (LAND_ALBEDO[rgb] - ALBEDO[rgb]);
                let of_border = land + (BORDER_COLOR[rgb] - LAND_ALBEDO[rgb]) * slope;
                let ground = land_with + river * (sea_with - land_with);
                ground + border * (of_border - ground)
            }))
        };
        let right: Vec<_> = (0..covered.len()).map(right).collect();
        for (i, light) in right.iter().enumerate().filter_map(|(i, light)| light.map(|light| (i, light))) {
            let is_crossed = (land_with[i][0] - land[i][0]).abs() > 0.02 * land[i][0];
            for (k, covered) in covered[i].expect("a pixel with a line").into_iter().enumerate().filter(|(_, covered)| *covered > 0.5) {
                assert!(covered < 1.01 && light.iter().all(|light| light.is_finite()));
                covered_by[k] += 1;
                crossed[k] += u32::from(is_crossed);
            }
        }
        for (eng, most, worst) in &mut screens {
            let output = eng.output();
            let features = air.with(LINES).with(Features::GRATICULE);
            eng.render(&land_frame(&view, Some(world), Settings { features, tier: 0, output })).expect("render");
            for (shown, light) in numbers(eng).iter().zip(&right).filter_map(|(shown, light)| light.map(|light| (shown, light))) {
                let whole = if output == OutputMode::LinearHdr { light.iter().fold(0.0, |a: f64, b| a.max(*b)) } else { 1.0 };
                let expected = encoded(light, output);
                let off = (0..3).map(|rgb| (shown[rgb] - expected[rgb]).abs() / whole).fold(0.0, f64::max);
                assert!(off < *most, "{output:?}: {shown:?} instead of {expected:?}");
                *worst = worst.max(off);
            }
        }
    }
    let worst = screens.each_ref().map(|(eng, _, worst)| (eng.output(), *worst));
    println!("{covered_by:?} pixels of lines, {crossed:?} of them on the graticule; at most {worst:.3?} from what they have to be");
    assert!(covered_by.iter().all(|pixels| *pixels > 500) && crossed.iter().all(|pixels| *pixels > 50), "{covered_by:?}, {crossed:?}");
}
