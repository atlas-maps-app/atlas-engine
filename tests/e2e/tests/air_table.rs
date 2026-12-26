//! The air of a picture out of a table (`atlas_globe::air`; docs/parts/atmosphere.md, "The table"): that it is the air
//! that a pixel finds on its own way through it, and when the table is filled. How near both are to the truth:
//! `atmosphere_reference.rs`. What a table costs, and what becomes of it when something fails: `air_life.rs`.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::moon::moon_ecef;
use atlas_geo::sun::sun_direction_ecef;
use atlas_geo::{Geodetic, WGS84_A, enu_basis, geodetic_to_ecef};
use atlas_globe::look::{DAY_EXPOSURE, NIGHT_EXPOSURE, aurora_in_sight, exposure_for, light_in_view_with};
use atlas_math::DVec3;
use e2e::reference::{srgb_oetf, tonemap_aces};
use e2e::{Rng, SUN, engine, globe_frame, gpu_lock, light_of};

const SIZE: (u32, u32) = (96, 64);
const TABLE: Features = Features::ATMOSPHERE.with(Features::AIR_TABLE);
const SDR: OutputMode = OutputMode::SdrSrgb;

/// The direction to a sun that stands so high, in this direction (clockwise from north), over a place. Degrees.
fn sun_over([lat, lon]: [f64; 2], height: f64, azimuth: f64) -> DVec3 {
    let (east, north, up) = enu_basis(lat.to_radians(), lon.to_radians());
    let ((sin, cos), (aside, ahead)) = (height.to_radians().sin_cos(), azimuth.to_radians().sin_cos());
    (up * sin + (north * ahead + east * aside) * cos).normalize()
}

/// From `height` metres above a place, looking in this direction and so much upwards, through a lens that shows so much
/// from bottom to top. Degrees.
fn from(at: [f64; 2], height: f64, [heading, pitch, lens]: [f64; 3], sun_dir: DVec3) -> View {
    let place = Geodetic::from_degrees(at[0], at[1], height);
    let camera = Camera::from_geodetic(place, heading.to_radians(), pitch.to_radians(), 0.0, lens.to_radians());
    View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 }
}

/// Red, green and blue.
type Light = [f64; 3];

/// The light of each pixel, as the exposure has made it.
fn light(eng: &Engine) -> Vec<Light> {
    eng.pixels().chunks_exact(8).map(|pixel| [0, 2, 4].map(|c| f64::from(light_of([pixel[c], pixel[c + 1]])))).collect()
}

/// Which step of an ordinary display shows this much.
fn step(light: f64) -> f64 {
    255.0 * srgb_oetf(tonemap_aces(light))
}

/// How many such steps are between the two, in the colour where that is most.
fn apart(a: &Light, b: &Light) -> f64 {
    a.iter().zip(b).map(|(a, b)| (step(*a) - step(*b)).abs()).fold(0.0, f64::max)
}

/// So many of these steps apart is a pixel that is far off.
const FAR: f64 = 2.5;

/// How many steps are between the pixels of two pictures: at most, on average, and at how many pixels more than `FAR`.
fn compared(picture: &[Light], truth: &[Light]) -> (f64, f64, usize) {
    let all: Vec<f64> = picture.iter().zip(truth).map(|(a, b)| apart(a, b)).collect();
    let mean = all.iter().sum::<f64>() / all.len() as f64;
    (all.iter().copied().fold(0.0, f64::max), mean, all.iter().filter(|steps| **steps > FAR).count())
}

/// The view as eyes see it that are used to its light.
fn for_eyes(view: View) -> View {
    let light = light_in_view_with(&view, Features::ATMOSPHERE.with(Features::SUN), None);
    View { exposure: exposure_for(light), ..view }
}

/// What eyes see that are used to it, from so high, with the sun so high in the west (or below the horizon), looking so far
/// away from it and so much over the horizon, through this lens. Metres and degrees.
fn evening(height: f64, lat: f64, [sun, away, over, lens]: [f64; 4]) -> View {
    let (at, dip) = ([lat, 8.0], (1.0 / (1.0 + height / WGS84_A)).acos().to_degrees());
    for_eyes(from(at, height, [270.0 - away, over - dip, lens], sun_over(at, sun, 270.0)))
}

/// The light of a picture with the air out of a table, or in so many steps along each ray.
fn drawn(eng: &mut Engine, view: &View, features: Features, steps: Option<u32>) -> Vec<Light> {
    let mut frame = Frame::new();
    let scene = Scene { sky: Sky { kp: 5.0, seconds: 40.0 }, ..Scene::default() };
    // (And northern lights, if there are any, out of their image, as the program draws them.)
    let features = if steps.is_none() { features.with(Features::AIR_TABLE).with(Features::AURORA_IMAGE) } else { features };
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output: OutputMode::LinearHdr }).unwrap();
    assert_eq!(frame.air.is_some(), steps.is_none());
    if let Some(steps) = steps {
        let mut packet = frame.packets()[0];
        packet.key.spec[2] = steps;
        frame.push(packet).unwrap();
    }
    eng.render(&frame).unwrap();
    light(eng)
}

/// The same view through a lens that shows nothing but this pixel, as high as the picture and in its middle.
fn through_a_lens(view: &View, [x, y]: [usize; 2]) -> View {
    let (camera, [wide, high]) = (&view.camera, [view.width, view.height].map(f64::from));
    let half = (0.5 * camera.fov_y).tan();
    let aside = ((x as f64 + 0.5) / wide * 2.0 - 1.0) * half * wide / high;
    let above = (1.0 - (y as f64 + 0.5) / high * 2.0) * half;
    let there = camera.forward() + camera.right() * aside + camera.up() * above;
    let lens = 2.0 * (half / high / there.length()).atan();
    View { camera: Camera::look_at(camera.pos, camera.pos + there * WGS84_A, camera.up(), lens), ..*view }
}

/// In these views the table says at every pixel, those at the horizon included, what a thousand steps along its own ray say:
/// by day no more than half a step of a display is between them, and at dusk, for eyes that have got used to it, no more
/// than one and a half. They are from the ground to far away, towards the sun and away from it, with what is seen through
/// the air: the ground, the sun and northern lights. (This says nothing about other views. Those where the table is at its
/// worst, and those that nobody chose, have the two tests after this one.)
///
/// From orbit there are a few pixels, ten at most, where that says little. A pixel at the horizon is 8 to 40 km high there, and
/// from the ground up to 30 km the air lets nothing through at first and then nearly everything. So what the ray through its
/// middle meets is chance, and another one a hundred metres higher shows something else. A pixel is what people see, and what
/// is right for it is the mean of all the light within it. So that is compared where one ray is too far off.
#[test]
fn e2e_air_out_of_a_table_is_what_a_ray_goes_through() {
    const MEAN: f64 = 0.4;
    /// So many pixels at the horizon there may be whose middle says little.
    const FEW: usize = 20;
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    let here = [47.0, 8.0];
    let night = |view: View| View { exposure: NIGHT_EXPOSURE, ..view };
    let sun = |height, azimuth| sun_over(here, height, azimuth);
    let all = Features::ATMOSPHERE.with(Features::SUN);
    // How many steps a pixel may be off, and what is seen.
    let views = [
        (0.5, "noon, on the ground", all, from(here, 2.0, [180.0, 10.0, 60.0], sun(60.0, 180.0))),
        (0.5, "noon, the horizon from a hill", all, from(here, 700.0, [90.0, -1.0, 8.0], sun(60.0, 180.0))),
        (0.5, "towards a low sun", all, from(here, 2.0, [240.0, 5.0, 50.0], sun(6.0, 245.0))),
        (0.5, "the sun sets", all, from(here, 2.0, [240.0, 3.0, 30.0], sun(0.3, 240.0))),
        (1.0, "away from it", all, for_eyes(from(here, 2.0, [60.0, 8.0, 60.0], sun(0.3, 240.0)))),
        (1.5, "dusk", all, for_eyes(from(here, 2.0, [240.0, 8.0, 60.0], sun(-4.0, 240.0)))),
        (1.5, "late dusk", all, for_eyes(from(here, 2.0, [240.0, 8.0, 60.0], sun(-9.0, 240.0)))),
        // Here only the highest air is lit, far behind the horizon. (The first tables had no columns for a sun that low, but
        // for those who are high up themselves: light came to an end there, by two steps in one second.)
        (1.5, "the last light", all, for_eyes(from(here, 2.0, [240.0, 8.0, 50.0], sun(-13.0, 240.0)))),
        (1.5, "the last light, from a hill", all, for_eyes(from(here, 800.0, [240.0, 8.0, 50.0], sun(-14.5, 240.0)))),
        (1.5, "the last light, from an aircraft", all, for_eyes(from(here, 1.0e4, [240.0, 2.0, 40.0], sun(-16.0, 240.0)))),
        (1.5, "the shadow of the Earth from an aircraft", all, for_eyes(from(here, 1.1e4, [60.0, 0.0, 40.0], sun(-1.5, 240.0)))),
        (0.5, "an aircraft over the day", all, from(here, 1.1e4, [150.0, -12.0, 60.0], sun(35.0, 180.0))),
        (0.5, "straight down", all, from(here, 5.0e5, [0.0, -90.0, 50.0], sun(20.0, 120.0))),
        (0.5, "the horizon from orbit", all, from(here, 4.0e5, [90.0, -19.0, 12.0], sun(30.0, 90.0))),
        // (Two pixels show the sun itself, through the air over the horizon. How much blue comes through there falls so fast from
        // one row to the next that a line between the two is too high: by 3.7 to 4.1 steps. 40 steps along the ray are 1 off.)
        (4.5, "sunrise from orbit", all, from(here, 4.0e5, [90.0, -19.0, 14.0], sun(-19.5, 90.0))),
        (0.5, "half in the light", all, from(here, 1.5e7, [0.0, -90.0, 60.0], sun(0.0, 100.0))),
        (0.5, "far away", all, from(here, 3.8e8, [0.0, -90.0, 2.2], sun(40.0, 100.0))),
        (
            0.5,
            "northern lights",
            all.with(Features::AURORA),
            night(from([69.6, 19.0], 400.0, [0.0, 20.0, 60.0], sun_over([69.6, 19.0], -30.0, 0.0))),
        ),
        (
            3.0,
            "and from above",
            all.with(Features::AURORA),
            night(from([69.6, 19.0], 6.0e5, [0.0, -23.0, 50.0], sun_over([69.6, 19.0], -30.0, 0.0))),
        ),
    ];
    let (across, mut failures) = (SIZE.0 as usize, Vec::new());
    for (most, what, features, view) in views {
        if features.contains(Features::AURORA) {
            assert!(aurora_in_sight(&view, 5.0, OutputMode::LinearHdr), "{what}: there are none");
        }
        let [table, ray] = [None, Some(1024)].map(|steps| drawn(&mut eng, &view, features, steps));
        let mut far: Vec<(f64, usize)> = table.iter().zip(&ray).map(|(a, b)| apart(a, b)).zip(0..).collect();
        let mean = far.iter().map(|(d, _)| d).sum::<f64>() / far.len() as f64;
        far.sort_by(|a, b| b.0.total_cmp(&a.0));
        let brightest = ray.iter().flatten().map(|light| step(*light)).fold(0.0, f64::max);
        let place = |pixel: usize| [pixel % across, pixel / across];
        println!(
            "table and ray, {what:42} up to step {brightest:5.1}: at most {:.2} apart at {:?}, {mean:.3} on average",
            far[0].0,
            place(far[0].1)
        );
        assert!(brightest > 40.0, "{what}: there is nothing to see");
        if mean > MEAN {
            failures.push(format!("{what}: {mean:.3} steps apart on average"));
        }
        far.retain(|(d, _)| *d > most);
        if far.len() > FEW {
            failures.push(format!("{what}: {:.2} steps apart at {:?}, and too far at {} pixels", far[0].0, place(far[0].1), far.len()));
            continue;
        }
        for (_, pixel) in far {
            let lens = through_a_lens(&view, place(pixel));
            let [table, rays] = [None, Some(1024)].map(|steps| {
                let within = drawn(&mut eng, &lens, features, steps);
                // (The pixel is as wide as it is high.)
                let (high, edge) = (SIZE.1 as usize, (SIZE.0 - SIZE.1) as usize / 2);
                let lights = (0..high).flat_map(|row| &within[row * across + edge..][..high]);
                lights.fold([0.0; 3], |sum, light| [0, 1, 2].map(|c| sum[c] + light[c] / (high * high) as f64))
            });
            let off = apart(&table, &rays);
            let [a, b] = [table, rays].map(|light| light.map(step));
            println!("    {:?}: all light within that pixel is {off:.2} apart, {a:.1?} and {b:.1?}", place(pixel));
            if off > most {
                failures.push(format!("{what}: all light within the pixel at {:?} is {off:.2} steps apart", place(pixel)));
            }
        }
    }
    assert!(failures.is_empty(), "the table shows other air:\n  {}", failures.join("\n  "));
}

/// Where the Earth's shadow ends on a dark sky, or on the ground seen from space, light falls by powers of ten within a
/// few texels, and between two of them the table knows no more than the square of a straight line. There it is the
/// weakest: in views away from the sun, a while after it has set. These five are from an independent review of the first
/// table, which held light and not its root, and was up to 31 steps off in them. Beside what the table is off there stands
/// what there is without it: 6 steps along each ray, as in tier 0, and 40, as in tier 3.
#[test]
fn e2e_a_table_is_weakest_where_the_shadow_of_the_earth_ends() {
    // How many steps of a display are between a pixel and a thousand steps along its ray: at most, on average, and at how
    // many of 6,144 pixels more than 2.5. First out of the table, then in 6 steps, then in 40. (Measured with a driver that
    // cuts light to half floats and with one that rounds it, whichever is more. So are the limits of the next two tests.)
    let views = [
        (evening(149.0e3, -45.0, [-6.71, 155.0, 2.5, 4.5]), [(5.7, 2.06, 2116), (149.4, 52.4, 4365), (25.6, 7.95, 2990)]),
        (evening(226.0e3, 19.7, [-5.43, 162.0, 4.9, 25.0]), [(6.3, 0.65, 728), (67.1, 6.79, 1641), (4.5, 0.12, 15)]),
        (evening(242.0e3, -58.0, [-0.48, 166.0, 0.0, 3.2]), [(1.4, 0.88, 0), (70.7, 30.9, 6144), (4.4, 0.57, 237)]),
        (evening(400.0e3, 47.0, [-2.0, 180.0, 0.0, 45.0]), [(1.3, 0.21, 0), (23.4, 2.79, 1879), (0.9, 0.06, 0)]),
        (evening(859.0, -45.0, [-1.21, 163.0, 1.2, 2.0]), [(16.0, 1.26, 947), (29.8, 1.18, 520), (5.1, 0.16, 140)]),
    ];
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    let (parts, mut failures) = (Features::ATMOSPHERE.with(Features::SUN), Vec::new());
    for (n, (view, measured)) in views.iter().enumerate() {
        let truth = drawn(&mut eng, view, parts, Some(1024));
        for (steps, limits) in [None, Some(6), Some(40)].into_iter().zip(measured) {
            let (most, mean, many) = compared(&drawn(&mut eng, view, parts, steps), &truth);
            let what = format!("view {n} in {}", steps.map_or("a table".into(), |steps| format!("{steps} steps")));
            println!("{what}: {most:.1} steps of a display at most, {mean:.2} on average, {many} pixels are far off");
            if most > 1.1 * limits.0 || mean > 1.1 * limits.1 || many as f64 > 1.1 * limits.2 as f64 {
                failures.push(format!("{what}: {most:.2}, {mean:.3}, {many}, and it was {limits:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Views that nobody chose, for eyes that are used to each of them: how far the table is off by day, at dusk, and where it
/// is the weakest. And so that this says something, how far off 6 and 40 steps along each ray are.
#[test]
fn e2e_air_out_of_a_table_in_views_that_nobody_chose() {
    const VIEWS: usize = 24;
    const SMALL: (u32, u32) = (48, 32);
    // From how high; how high the sun stands; how far away from it people look; through what lenses. (Heights and lenses
    // are spread evenly by how many times one is another.) Then how many steps of a display are between a pixel and a
    // thousand steps along its ray: on average, at 99 of 100 pixels, and at most.
    let kinds = [
        ("by day", [2.0, 4.0e5], [5.0, 80.0], [-180.0, 180.0], [3.0, 70.0], (0.091, 0.37, 0.9)),
        ("at dusk", [2.0, 2.0e4], [-18.0, 0.0], [-180.0, 180.0], [5.0, 70.0], (0.150, 1.38, 1.9)),
        ("at dusk, away from the sun", [2.0, 1.2e4], [-6.0, 0.5], [120.0, 240.0], [10.0, 60.0], (0.178, 0.82, 1.62)),
        ("the same through long lenses", [2.0, 3.0e3], [-4.0, 1.0], [150.0, 210.0], [1.0, 15.0], (0.108, 1.25, 9.3)),
        ("away from the sun, from orbit", [1.1e5, 6.0e5], [-8.0, 3.0], [120.0, 240.0], [3.0, 45.0], (0.279, 5.57, 12.2)),
        ("the night side, from orbit", [2.0e5, 2.0e6], [-40.0, 0.0], [-180.0, 180.0], [0.5, 10.0], (0.113, 2.72, 6.3)),
    ];
    let _gpu = gpu_lock();
    let mut eng = engine(SMALL.0, SMALL.1, OutputMode::LinearHdr);
    let (parts, mut failures) = (Features::ATMOSPHERE.with(Features::SUN), Vec::new());
    let mut rng = Rng(0x6e6f_626f_6479);
    for (what, heights, suns, aways, lenses, measured) in kinds {
        let mut far: [(Vec<f64>, usize); 3] = Default::default();
        for _ in 0..VIEWS {
            let mut by_factors = |[low, high]: [f64; 2]| low * (high / low).powf(rng.range(0.0, 1.0));
            let (height, lens) = (by_factors(heights), by_factors(lenses));
            let (sun, away) = (rng.range(suns[0], suns[1]), rng.range(aways[0], aways[1]));
            let view = evening(height, rng.range(-85.0, 85.0), [sun, away, rng.range(-0.4, 0.9) * lens, lens]);
            let view = View { width: SMALL.0, height: SMALL.1, ..view };
            let truth = drawn(&mut eng, &view, parts, Some(1024));
            for (steps, (all, views)) in [None, Some(6), Some(40)].into_iter().zip(&mut far) {
                let picture = drawn(&mut eng, &view, parts, steps);
                *views += usize::from(compared(&picture, &truth).2 > 0);
                all.extend(picture.iter().zip(&truth).map(|(a, b)| apart(a, b)));
            }
        }
        let numbers = far.map(|(mut all, views)| {
            all.sort_by(|a, b| b.total_cmp(a));
            (all.iter().sum::<f64>() / all.len() as f64, all[all.len() / 100], all[0], views)
        });
        for (name, (mean, most, worst, views)) in ["table", "6 steps", "40 steps"].iter().zip(numbers) {
            println!(
                "{what:30} {name:8}: {mean:.3} on average, 99 of 100 within {most:.2}, {worst:.1} at most, far off in {views} of {VIEWS}"
            );
        }
        let (table, limits) = (numbers[0], [measured.0, measured.1, measured.2].map(|limit| 1.1 * limit));
        if table.0 > limits[0] || table.1 > limits[1] || table.2 > limits[2] {
            failures.push(format!("{what}: {table:.3?}, and it was {measured:?}"));
        }
        if table.0 > numbers[1].0 {
            failures.push(format!("{what}: farther off than 6 steps are"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A table is filled when it would be another one than the last, and only then: when the viewer is somewhere else or the
/// sun has moved. Not when somebody looks around, nor for another lens, exposure, size, tier or part of the picture, nor
/// after pictures without a table.
#[test]
fn e2e_a_table_is_filled_when_the_viewer_or_the_sun_has_moved() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    let sun = sun_over([47.0, 8.0], 20.0, 200.0);
    let base = from([47.0, 8.0], 500.0, [150.0, 5.0, 60.0], sun);
    // (Whatever else is drawn: the pass for the picture is one, and so is that for a table.)
    let fills = |eng: &mut Engine, view: &View, features: Features, tier: u8| {
        let passes = eng.render(&globe_frame(view, features, tier, SDR)).unwrap().passes;
        assert!((1..=2).contains(&passes));
        passes == 2
    };
    assert!(fills(&mut eng, &base, TABLE, 0), "the first one");
    assert!(!fills(&mut eng, &base, TABLE, 0), "the same again");

    let turned = |heading, pitch, lens| View { camera: from([47.0, 8.0], 500.0, [heading, pitch, lens], sun).camera, ..base };
    for (what, view) in [
        ("another heading", turned(20.0, 5.0, 60.0)),
        ("down", turned(150.0, -80.0, 60.0)),
        ("another lens", turned(150.0, 5.0, 3.0)),
        ("another exposure", View { exposure: 30.0, ..base }),
        ("a brighter sun", View { sun_illuminance: 2.0 * SUN, ..base }),
        ("a finer screen", View { density: 3.0, ..base }),
    ] {
        assert!(!fills(&mut eng, &view, TABLE, 0), "{what}");
    }
    let parts = TABLE.with(Features::GRATICULE).with(Features::SUN).with(Features::DITHER);
    for (features, tier) in [(TABLE, 3), (parts, 1), (Features::ALL, 1), (Features::NONE, 1), (TABLE, 1)] {
        assert!(!fills(&mut eng, &base, features, tier), "{features:?}, tier {tier}");
    }
    eng.resize(SIZE.0 / 2, SIZE.1).unwrap();
    assert!(!fills(&mut eng, &View { width: SIZE.0 / 2, ..base }, TABLE, 0), "another size");
    eng.resize(SIZE.0, SIZE.1).unwrap();

    // Less than half of one of its 16384 steps is no other sun, and more than one is.
    let turn = |angle: f64| {
        let aside = sun.cross(DVec3::Z).normalize();
        View { sun_dir: (sun * angle.cos() + aside * angle.sin()).normalize(), ..base }
    };
    let steps = (0..100).filter(|n| fills(&mut eng, &turn(f64::from(*n) * 1.0e-5), TABLE, 0)).count();
    // In 0.001 radians each of the three numbers goes over 16 of them at most, and over none if it does not change.
    assert!((10..=30).contains(&steps), "{steps} tables for 100 suns");
    for (what, height) in [("a metre up", 501.0), ("a kilometre", 1500.0), ("far", 1.0e8), ("back", 500.0)] {
        let view = from([47.0, 8.0], height, [150.0, 5.0, 60.0], sun);
        assert!(fills(&mut eng, &view, TABLE, 0), "{what}");
        assert!(!fills(&mut eng, &view, TABLE, 0), "{what}, again");
    }
}

/// A picture is the same whatever was drawn before it: a table that was filled for another direction of the camera is the
/// one that would be filled for this one, and it does not depend on the way by which the sun came to where it is.
#[test]
fn e2e_a_picture_with_a_table_does_not_depend_on_those_before() {
    let _gpu = gpu_lock();
    let fresh = |view: &View| {
        let mut eng = engine(SIZE.0, SIZE.1, SDR);
        eng.render(&globe_frame(view, TABLE, 1, SDR)).unwrap();
        eng.pixels().to_vec()
    };
    let mut rng = Rng(0x7461_626c);
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    let mut draw = |view: &View| {
        eng.render(&globe_frame(view, TABLE, 1, SDR)).unwrap();
        eng.pixels().to_vec()
    };
    for height in [2.0, 9.0e3, 4.0e5, 2.0e7] {
        let sun = sun_over([-20.0, 130.0], rng.range(-3.0, 30.0), rng.range(0.0, 360.0));
        // A hair's breadth beside it: where one sun ends and the next one begins, no other picture may have a say in which it is.
        let beside = (sun + rng.direction() * 4.0e-5).normalize();
        let pitch = -(1.0 / (1.0 + height / WGS84_A)).acos().to_degrees();
        let views: Vec<View> = (0..3).map(|n| from([-20.0, 130.0], height, [120.0 * f64::from(n), pitch, 50.0], sun)).collect();
        let right: Vec<_> = views.iter().map(&fresh).collect();
        assert!(right[0] != right[1] && right[1] != right[2], "{height} m: three pictures of the same");
        for _ in 0..2 {
            for (view, right) in views.iter().zip(&right) {
                assert!(draw(view) == *right, "{height} m: another picture than without those before");
            }
            draw(&View { sun_dir: beside, ..views[0] });
            assert!(draw(&views[1]) == right[1], "{height} m: another picture after another sun");
            draw(&from([10.0, 10.0], 100.0, [0.0, 0.0, 60.0], sun));
        }
    }
}

/// While somebody watches the sun set in real time the table is filled about once a second. In these three views that does
/// not show: from one picture to the next no pixel changes by more than one step of the display. (That is what a pixel does
/// now and then anyway, when its light is just between two steps. How far light leaps that is not rounded, and where it
/// does show: the next test.)
#[test]
fn e2e_a_setting_sun_moves_no_pixel_by_more_than_a_step() {
    let _gpu = gpu_lock();
    let here = [47.0, 8.0];
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    for (height, pitch, sun) in [(2.0, 5.0, -1.0), (1.1e4, 0.0, -4.0), (4.0e5, -19.5, -18.0)] {
        // As the Earth turns, 15 degrees in an hour.
        let (first, axis) = (sun_over(here, sun, 250.0), DVec3::Z);
        let turned = |angle: f64| first * angle.cos() + axis.cross(first) * angle.sin() + axis * (axis.dot(first) * (1.0 - angle.cos()));
        let (mut before, mut filled, mut moved): (Option<Vec<u8>>, u32, u32) = (None, 0, 0);
        const SECONDS: u32 = 8;
        for n in 0..SECONDS * 60 {
            let sun_dir = turned(-f64::from(n) / 60.0 * 15.0f64.to_radians() / 3600.0).normalize();
            let view = View { exposure: 10.0, ..from(here, height, [250.0, pitch, 40.0], sun_dir) };
            filled += eng.render(&globe_frame(&view, TABLE.with(Features::SUN), 1, SDR)).unwrap().passes - 1;
            let now = eng.pixels().to_vec();
            if let Some(before) = &before {
                let most = before.iter().zip(&now).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                assert!(most <= 1, "{height} m, picture {n}: a pixel moves by {most} steps");
                moved += u32::from(most == 1);
            }
            before = Some(now);
        }
        println!("a setting sun from {height} m: {filled} tables in {SECONDS} s, {moved} pictures are not the one before");
        assert!((4..=2 * SECONDS + 1).contains(&filled), "{height} m: {filled} tables in {SECONDS} s");
        assert!(moved > 5, "{height} m: the sun does not set");
    }
}

/// The sun moves on with every picture, and the table's sun once in a while, when the table is filled anew. So the light of
/// a pixel waits and then leaps, by what it has changed meanwhile. With the sun as it moves in the sky that is less than a
/// step of a display in seven of these eight views. The eighth is the exception: through a lens of 2 degrees, where the
/// shadow of the Earth ends, it is 1.9, for so fast does light itself change there.
#[test]
fn e2e_when_a_table_is_filled_anew_light_leaps_by_what_it_has_changed() {
    const SECONDS: u32 = 6;
    let here = [47.0, 8.0];
    let set = |height, pitch, sun| View { exposure: 10.0, ..from(here, height, [250.0, pitch, 40.0], sun_over(here, sun, 250.0)) };
    // How many steps a pixel leaps at most.
    let views = [
        (0.30, "the sun has set", set(2.0, 5.0, -1.0)),
        (0.21, "dusk from an aircraft", set(1.1e4, 0.0, -4.0)),
        (0.64, "the last of the sun from orbit", set(4.0e5, -19.5, -18.0)),
        (0.82, "the shadow from 149 km, lens 4.5", evening(149.0e3, -45.0, [-6.71, 155.0, 2.5, 4.5])),
        (0.48, "from 226 km, lens 25", evening(226.0e3, 19.7, [-5.43, 162.0, 4.9, 25.0])),
        (0.24, "from 242 km, lens 3.2", evening(242.0e3, -58.0, [-0.48, 166.0, 0.0, 3.2])),
        (0.14, "from 400 km, lens 45", evening(400.0e3, 47.0, [-2.0, 180.0, 0.0, 45.0])),
        (1.88, "from 859 m, lens 2", evening(859.0, -45.0, [-1.21, 163.0, 1.2, 2.0])),
    ];
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    let (parts, mut failures) = (Features::ATMOSPHERE.with(Features::SUN), Vec::new());
    for (measured, what, view) in views {
        // As the Earth turns, 15 degrees in an hour, 60 pictures a second.
        let at = |n: u32| {
            let (sin, cos) = (-f64::from(n) / 60.0 * 15.0f64.to_radians() / 3600.0).sin_cos();
            let DVec3 { x, y, z } = view.sun_dir;
            View { sun_dir: DVec3::new(x * cos - y * sin, x * sin + y * cos, z).normalize(), ..view }
        };
        let numbers = |n: u32| atlas_globe::air::pack(view.camera.pos, at(n).sun_dir);
        let filled: Vec<u32> = (1..SECONDS * 60).filter(|n| numbers(*n) != numbers(n - 1)).collect();
        assert!((4..=2 * SECONDS as usize).contains(&filled.len()), "{what}: {} tables in {SECONDS} s", filled.len());
        let farthest = |a: &[Light], b: &[Light]| compared(a, b).0;
        let (mut leap, mut meanwhile, mut before) = (0.0f64, 0.0f64, None);
        for &n in &filled {
            let [old, new] = [n - 1, n].map(|n| drawn(&mut eng, &at(n), parts, None));
            leap = leap.max(farthest(&old, &new));
            let rays = drawn(&mut eng, &at(n), parts, Some(64));
            if let Some(before) = before.replace(rays.clone()) {
                meanwhile = meanwhile.max(farthest(&before, &rays));
            }
        }
        println!(
            "{what:32}: {:2} tables in {SECONDS} s, a pixel leaps by {leap:.2} steps at most, and its ray changes by {meanwhile:.2} in between",
            filled.len()
        );
        if leap > 1.1 * measured || leap > meanwhile + 0.25 {
            failures.push(format!("{what}: a pixel leaps by {leap:.2} steps, it was {measured}, and its ray changes by {meanwhile:.2}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// How many steps there are along a ray is of no account when there are none: every tier has the same program and draws the
/// same picture. Where there are northern lights a tier still says how many samples these get.
#[test]
fn e2e_a_tier_is_of_no_account_to_a_table() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    let view = from([69.6, 19.0], 400.0, [0.0, 10.0, 60.0], sun_over([69.6, 19.0], 3.0, 20.0));
    let mut right = Vec::new();
    for tier in 0..=atlas_globe::MAX_TIER {
        let stats = eng.render(&globe_frame(&view, TABLE.with(Features::GRATICULE), tier, SDR)).unwrap();
        if tier == 0 {
            right = eng.pixels().to_vec();
        } else {
            assert_eq!(stats.pipelines_created, 0, "tier {tier}");
            assert!(eng.pixels() == &right[..], "tier {tier}: another picture");
        }
    }
    let keys = [0, 3].map(|tier| atlas_globe::pipeline_key(TABLE.with(Features::AURORA), tier, SDR));
    assert_ne!(keys[0], keys[1]);
}

/// The air that the Moon lights is within a quarter of a step of a display of the truth on average, out of a table, and no farther
/// from it than without one: the sky by night, away from the Moon and around it, also where it stands low and its table has other
/// columns than the sun's, and at dusk, when both have their part in it. And by day, when nobody sees what the Moon does, there is
/// a table all the same.
#[test]
fn e2e_the_moon_lights_the_air_with_a_table_too() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    let here = [47.0, 8.0];
    let place = geodetic_to_ecef(Geodetic::from_degrees(here[0], here[1], 0.0));
    let mut picture = |[up, heading, sun]: [f64; 3], exposure: f32, features: Features, steps: Option<u32>| {
        let moon = Some(place + sun_over(here, up, 180.0) * 384_400.0e3);
        let view = View { exposure, ..from(here, 2.0, [heading, 20.0, 60.0], sun_over(here, sun, 0.0)) };
        let mut frame = Frame::new();
        let settings = Settings { features: features.with(Features::MOON), tier: 1, output: OutputMode::LinearHdr };
        build_frame_with(&mut frame, &view, &Scene { moon, ..Scene::default() }, &settings).unwrap();
        if let Some(steps) = steps {
            let mut packet = frame.packets()[0];
            packet.key.spec[2] = steps;
            frame.push(packet).unwrap();
        }
        eng.render(&frame).unwrap();
        ((frame.air.is_some(), frame.moon_air.is_some()), light(&eng))
    };
    for (what, looking, exposure) in [
        ("away from the Moon", [40.0, 0.0, -40.0], NIGHT_EXPOSURE),
        ("around it", [40.0, 180.0, -40.0], NIGHT_EXPOSURE),
        ("around a low one", [4.0, 180.0, -40.0], NIGHT_EXPOSURE),
        ("at dusk", [40.0, 0.0, -12.0], 3e5),
    ] {
        let truth = picture(looking, exposure, Features::ATMOSPHERE, Some(1024)).1;
        assert!(truth.iter().any(|light| step(light[2]) > 40.0), "{what}: the Moon does not light the sky");
        let [with, without] = [TABLE, Features::ATMOSPHERE].map(|features| {
            let (tables, light) = picture(looking, exposure, features, None);
            let table = features.contains(Features::AIR_TABLE);
            assert_eq!(tables, (table, table), "{what}: one for each of the two lights");
            light.iter().zip(&truth).map(|(a, b)| apart(a, b)).sum::<f64>() / truth.len() as f64
        });
        println!("moonlight {what}: {with:.3} steps from the truth on average with a table, {without:.3} without");
        assert!(with <= without.min(0.25), "{what}");
    }
    let [without, with] = [Features::ATMOSPHERE, TABLE].map(|features| picture([40.0, 0.0, 30.0], DAY_EXPOSURE, features, None).0);
    assert_eq!((without, with), ((false, false), (true, false)), "by day");
}

/// A picture under a Moon that stands there.
fn under(view: &View, moon: DVec3, features: Features) -> Frame {
    let mut frame = Frame::new();
    let settings = Settings { features: features.with(Features::MOON), tier: 0, output: SDR };
    build_frame_with(&mut frame, view, &Scene { moon: Some(moon), ..Scene::default() }, &settings).unwrap();
    frame
}

/// The table of the Moon's light is there from the first picture on in which anybody sees that light. It is filled when the Moon
/// has moved, or the viewer, and not when the sun has. And that of the sun's light is not filled when the Moon has moved. Whatever
/// came before, each picture is the one that an engine draws that has never drawn another.
#[test]
fn e2e_the_moon_has_a_table_of_its_own() {
    let _gpu = gpu_lock();
    let here = [47.0, 8.0];
    let night =
        |height: f64, sun: f64| View { exposure: NIGHT_EXPOSURE, ..from(here, height, [170.0, 25.0, 60.0], sun_over(here, sun, 0.0)) };
    let moon = |up: f64| sun_over(here, up, 180.0) * 384_400.0e3;
    let unseen = |view: View| View { exposure: DAY_EXPOSURE, ..view };
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    // How many tables are filled for each of these pictures, one after the other.
    for (what, view, moon, expected) in [
        ("a day", unseen(night(500.0, 20.0)), moon(40.0), 1),
        ("night falls", night(500.0, -40.0), moon(40.0), 2),
        ("nothing moves", night(500.0, -40.0), moon(40.0), 0),
        ("the Moon moves", night(500.0, -40.0), moon(41.0), 1),
        ("the sun moves", night(500.0, -41.0), moon(41.0), 1),
        ("the viewer moves", night(600.0, -41.0), moon(41.0), 2),
        ("in too bright a light", unseen(night(600.0, -41.0)), moon(41.0), 0),
        ("while nobody sees the Moon", unseen(night(700.0, -41.0)), moon(42.0), 1),
        ("back in the dark", night(700.0, -41.0), moon(42.0), 1),
        ("and back where all was before", night(500.0, -40.0), moon(40.0), 2),
    ] {
        let frame = || under(&view, moon, TABLE);
        assert_eq!(eng.render(&frame()).unwrap().passes - 1, expected, "{what}: so many tables are filled");
        let mut fresh = engine(SIZE.0, SIZE.1, SDR);
        fresh.render(&frame()).unwrap();
        assert!(eng.pixels() == fresh.pixels(), "{what}: another picture than without those before");
    }
}

/// While night falls under a Moon, the light in the air goes over from the sun's to the Moon's, and eyes get used to that. At no
/// moment does it leap, whatever is drawn in another way from then on: from one second to the next no pixel changes by more than one
/// step of the display. (That is what it does now and then anyway, when its light is just between two.)
#[test]
fn e2e_night_falls_under_the_moon_without_a_leap() {
    let _gpu = gpu_lock();
    let here = [47.0, 8.0];
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    // An evening three days before full Moon, from a quarter of an hour after sunset on.
    const BEGINS: f64 = 1_711_130_400.0;
    const SECONDS: usize = 4_500;
    const PARTS: Features = TABLE.with(Features::SUN).with(Features::MOON);
    for (what, look) in [("the last light", [285.0, 8.0, 50.0]), ("away from it", [20.0, 20.0, 60.0]), ("the ground", [200.0, -30.0, 60.0])]
    {
        let picture = |second: usize| {
            let time = BEGINS + second as f64;
            let (view, moon) = (from(here, 800.0, look, sun_direction_ecef(time)), moon_ecef(time));
            under(&View { exposure: exposure_for(light_in_view_with(&view, PARTS, Some(moon))), ..view }, moon, PARTS)
        };
        // Which program draws each picture, and with which tables.
        let kinds: Vec<_> = (0..SECONDS).map(picture).map(|f| (f.packets()[0].key, f.air.is_some(), f.moon_air.is_some())).collect();
        let changes: Vec<usize> = (1..SECONDS).filter(|&second| kinds[second] != kinds[second - 1]).collect();
        // Every tenth second and the one after it, and all of them around a change.
        let is_drawn = |second: &usize| second % 10 < 2 || changes.iter().any(|change| change.abs_diff(*second) < 5);
        let (mut before, mut most, mut pairs): (Option<(usize, Vec<u8>)>, u8, u32) = (None, 0, 0);
        for second in (0..SECONDS).filter(is_drawn) {
            eng.render(&picture(second)).unwrap();
            let now = eng.pixels().to_vec();
            if let Some((_, before)) = before.filter(|(at, _)| at + 1 == second) {
                let leap = before.iter().zip(&now).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                assert!(leap <= 1, "{what}, second {second}: a pixel leaps by {leap} steps");
                (most, pairs) = (most.max(leap), pairs + 1);
            }
            before = Some((second, now));
        }
        let lit = kinds.iter().filter(|kind| kind.2).count();
        println!(
            "night falls, {what}: {most} step at most in {pairs} pairs, {lit} of {SECONDS} seconds by moonlight, changes at {changes:?}"
        );
        assert!(most == 1 && !changes.is_empty(), "{what}: nothing happens");
        // (Away from the last light that begins after eight minutes.)
        assert!((SECONDS / 20..19 * SECONDS / 20).contains(&lit), "{what}: {lit} seconds by moonlight");
    }
}
