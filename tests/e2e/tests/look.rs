//! Looking around on the CPU (`atlas_globe::look`), held against what the
//! engine then draws: the exposure must fit the picture, and an aurora that is
//! in the picture must have been noticed.
//!
//! The frame builder leaves out an aurora that it finds would not show. So the
//! pictures here come from the globe's own packet, which draws what it is told:
//! whether the builder is right is what they are to tell.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Settings, build_frame_under};
use atlas_frame::{Features, Frame, FrameTarget, OutputMode, Sky, View};
use atlas_geo::{Geodetic, WGS84_A, ecef_to_geodetic, ray_ellipsoid};
use atlas_globe::look::{DAY_EXPOSURE, NIGHT_EXPOSURE, aurora_in_sight, aurora_shows, brightest, exposure_for, oval_in_view};
use atlas_math::{DVec3, f16_to_f32};
use e2e::aurora_reference::Aurora;
use e2e::reference::{pq_oetf, srgb_oetf, tonemap_aces};
use e2e::{Rng, SUN, engine, gpu_lock};

const SIZE: (u32, u32) = (64, 40);

/// What the globe's packet draws, with or without `samples` of its own for the
/// aurora.
fn drawn<'a>(eng: &'a mut Engine, view: &View, sky: Sky, features: Features, tier: u8, samples: Option<u32>) -> &'a [u8] {
    let mut frame = Frame::new();
    atlas_globe::emit_under(&mut frame, view, &sky, features, tier, eng.output()).expect("frame");
    let mut packet = frame.packets()[0];
    packet.key.spec[6] = samples.unwrap_or(packet.key.spec[6]);
    frame.reset();
    frame.target = FrameTarget { width: view.width, height: view.height, output: eng.output() };
    frame.push(packet).expect("room");
    eng.render(&frame).expect("render");
    eng.pixels()
}

/// The linear pixels of a float target.
fn linear(pixels: &[u8]) -> impl Iterator<Item = [f64; 3]> {
    let half = |b: &[u8]| f16_to_f32(u16::from_le_bytes([b[0], b[1]])) as f64;
    pixels.chunks_exact(8).map(move |p| [half(&p[0..2]), half(&p[2..4]), half(&p[4..6])])
}

/// Luminance of every pixel, brightest first.
fn luminances(eng: &mut Engine, view: &View, sky: Sky, features: Features) -> Vec<f64> {
    let pixels = linear(drawn(eng, view, sky, features, 1, None));
    let mut out: Vec<f64> = pixels.map(|[r, g, b]| 0.2126 * r + 0.7152 * g + 0.0722 * b).collect();
    out.sort_by(|a, b| b.total_cmp(a));
    out
}

fn somewhere(rng: &mut Rng) -> View {
    let mut between = |lo: f64, hi: f64| rng.range(lo, hi);
    let place = Geodetic::from_degrees(between(-90.0, 90.0), between(-180.0, 180.0), 10f64.powf(between(0.5, 7.4)));
    let camera =
        Camera::from_geodetic(place, between(0.0, core::f64::consts::TAU), between(-1.57, 0.6), between(-0.5, 0.5), between(0.5, 1.6));
    let sun = DVec3::new(between(-1.0, 1.0), between(-1.0, 1.0), between(-0.4, 0.4) * 1.2).normalize();
    View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir: sun, sun_illuminance: SUN, exposure: 1.0 }
}

#[test]
fn e2e_the_exposure_fits_the_picture() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    let mut rng = Rng(20_261_221);
    let (mut day, mut dusk, mut night) = (0, 0, 0);
    for n in 0..160 {
        let v = somewhere(&mut rng);
        let exposure = exposure_for(brightest(&v)) as f64;
        // A fiftieth of the picture may be brighter: a glint, a thin limb.
        let bright = luminances(&mut eng, &v, Sky::default(), Features::ATMOSPHERE)[(SIZE.0 * SIZE.1 / 50) as usize];
        if bright == 0.0 {
            night += 1;
            continue;
        }
        // Between a deep shadow and white: never a black picture of something
        // bright, never a white one of anything. (Up to 30 times white was
        // allowed here before the estimate knew where the Earth's shadow ends.)
        let shown = bright * exposure;
        assert!(shown < 1.0, "view {n}: {bright:.2e} at exposure {exposure:.1} gives {shown:.1}, blinding");
        if exposure == DAY_EXPOSURE as f64 {
            day += 1;
            assert!(shown > 0.002, "view {n}: {bright:.2e} at the exposure of the day is all but black");
        } else {
            dusk += 1;
        }
    }
    assert!(day > 30 && dusk > 5 && night > 10, "{day} by day, {dusk} at dusk, {night} at night");
}

/// Between day and night the light goes down to a millionth, and there the
/// estimate has most to do: hundreds of views with the sun around the horizon.
#[test]
fn e2e_at_dusk_the_picture_is_neither_white_nor_black() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    let mut rng = Rng(4242);
    // For every factor of ten in brightness, what is shown.
    let mut shown: [Vec<f64>; 7] = Default::default();
    for n in 0..2000 {
        let mut v = somewhere(&mut rng);
        let up = v.camera.pos.normalize();
        let aside = up.cross(v.sun_dir).normalize();
        let elevation = rng.range(-20.0, 8.0).to_radians();
        v.sun_dir = up * elevation.sin() + aside * elevation.cos();
        let exposure = exposure_for(brightest(&v));
        // Half floats: bright enough that the last glow is not lost in them.
        let scale = 1.0e4;
        v.exposure = scale as f32;
        let bright = luminances(&mut eng, &v, Sky::default(), Features::ATMOSPHERE)[(SIZE.0 * SIZE.1 / 50) as usize] / scale;
        let picture = bright * exposure as f64;
        assert!(picture < 1.5, "view {n}: {bright:.2e} at exposure {exposure:.1} gives {picture:.1}, blinding ({v:?})");
        // What lies at the ends of the range is not the estimate's doing.
        let decade = -bright.max(1.0e-300).log10();
        if (0.0..7.0).contains(&decade) && (DAY_EXPOSURE * 1.1..NIGHT_EXPOSURE).contains(&exposure) {
            shown[decade as usize].push(picture);
        }
    }
    for (decade, all) in shown.iter_mut().enumerate().skip(1) {
        all.sort_by(f64::total_cmp);
        assert!(all.len() > 20, "1e-{decade}: only {} views", all.len());
        let middle = all[all.len() / 2];
        println!("1e-{decade} and less: {} views, the middle one shows {middle:.3}", all.len());
        assert!((0.012..0.12).contains(&middle), "views as bright as 1e-{decade} show {middle:.4}");
    }
}

#[test]
fn e2e_an_aurora_in_the_picture_is_always_noticed() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    let mut rng = Rng(7);
    let (mut seen, mut noticed, mut views) = (0, 0, 0);
    while views < 250 {
        let mut v = somewhere(&mut rng);
        v.exposure = NIGHT_EXPOSURE;
        let sky = Sky { kp: (views % 10) as f32, seconds: views as f64 };
        let found = oval_in_view(&v, sky.kp);
        // Without atmosphere and by itself, any light but the ground's is its.
        v.sun_dir = -v.camera.pos.normalize();
        let found_by_night = oval_in_view(&v, sky.kp);
        assert_eq!(found, found_by_night, "where the oval is does not depend on the sun");
        let there = luminances(&mut eng, &v, sky, Features::AURORA)[0] > 0.0 && {
            let without = luminances(&mut eng, &v, sky, Features::NONE)[0];
            without == 0.0
        };
        assert!(found || !there, "view {views}: an aurora nobody noticed ({:?})", v.camera);
        views += 1;
        seen += there as u32;
        noticed += found as u32;
    }
    // It may be suspected where there is none, but not everywhere.
    assert!(seen > 40 && noticed < 220, "{seen} with an aurora, {noticed} suspected, of {views}");
}

/// Where the rule says that an aurora is too faint to be seen, and it is not
/// drawn, drawing it would not have changed a single pixel.
#[test]
fn e2e_an_aurora_left_out_as_too_faint_would_not_have_shown() {
    let _gpu = gpu_lock();
    const SDR: OutputMode = OutputMode::SdrSrgb;
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    let mut rng = Rng(11);
    let mut shot = |view: &View, sky: Sky, features: Features| drawn(&mut eng, view, sky, features, 3, None).to_vec();
    let (mut judged, mut would_show) = (0, 0);
    for n in 0..200 {
        let mut v = somewhere(&mut rng);
        let sky = Sky { kp: (n % 10) as f32, seconds: n as f64 * 3.0 };
        if !oval_in_view(&v, sky.kp) {
            continue;
        }
        v.sun_dir = -v.camera.pos.normalize();
        // The highest exposure at which it is left out.
        let (mut hidden, mut shows) = (0.01f32, NIGHT_EXPOSURE);
        assert!(aurora_shows(sky.kp, shows, SDR) && !aurora_shows(sky.kp, hidden, SDR));
        while shows / hidden > 1.001 {
            let middle = (hidden * shows).sqrt();
            if aurora_shows(sky.kp, middle, SDR) { shows = middle } else { hidden = middle }
        }
        v.exposure = hidden;
        assert!(shot(&v, sky, Features::NONE) == shot(&v, sky, Features::AURORA), "view {n}: it shows at exposure {hidden}");
        judged += 1;
        // Not over-cautious either: with more light, many can be seen. (This
        // was thirty times the threshold when that was three times as high.
        // The brightest points that there are showed below it; see
        // `e2e_no_point_of_an_aurora_is_brighter_than_the_threshold_expects`.
        // The exposure at which many must show is the same as before.)
        v.exposure = hidden * 90.0;
        would_show += (shot(&v, sky, Features::NONE) != shot(&v, sky, Features::AURORA)) as u32;
    }
    assert!(judged > 60 && would_show > 15, "{judged} judged, {would_show} would show with more light");
}

/// The exposure follows the light without leaps: at sunset, and when the view
/// goes from the sunlit Earth past the horizon into black space.
#[test]
fn e2e_the_exposure_goes_from_day_to_night_without_a_leap() {
    let at = |lat: f64, height: f64, heading: f64, pitch: f64, sun_dir: DVec3| {
        let place = Geodetic::from_degrees(lat, 10.0, height);
        let camera = Camera::from_geodetic(place, heading.to_radians(), pitch.to_radians(), 0.0, 1.0);
        View { camera, width: 960, height: 600, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 }
    };
    let exposure = |v: &View| exposure_for(brightest(v)) as f64;

    // Evenings, looking anywhere, from the ground up to an airliner's height. As
    // the Earth's shadow passes the camera the light may go within a minute.
    let mut rng = Rng(3);
    let mut steepest = Vec::new();
    for evening in 0..300 {
        let (lat, height) = (rng.range(-90.0, 90.0), 10f64.powf(rng.range(0.3, 4.1)));
        let (heading, pitch) = (rng.range(0.0, 360.0), rng.range(-90.0, 90.0));
        let up = at(lat, height, heading, pitch, DVec3::X).camera.pos.normalize();
        let aside = up.cross(DVec3::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0))).normalize();
        let (mut last, mut steep) = (DAY_EXPOSURE as f64, 1.0f64);
        for step in 0..600 {
            // A twentieth of a degree each, from 10 degrees above to 20 below:
            // 12 seconds at the equator.
            let elevation = (10.0 - step as f64 * 0.05).to_radians();
            let now = exposure(&at(lat, height, heading, pitch, up * elevation.sin() + aside * elevation.cos()));
            assert!((0.98 * last..4.0 * last).contains(&now), "evening {evening}, sun at {:.2}: {last} to {now}", elevation.to_degrees());
            (last, steep) = (now, steep.max(now / last));
        }
        steepest.push(steep);
        assert!(last == NIGHT_EXPOSURE as f64, "evening {evening}: {last} by night");
    }

    steepest.sort_by(f64::total_cmp);
    assert!(steepest[270] < 1.3, "in one evening out of ten there is a step of {}", steepest[270]);

    // From low orbit by day: bright below, and black where only space is. In
    // between eyes have ten degrees of the way for every factor of ten; only the
    // thin air of the limb itself fades faster.
    let above = at(20.0, 400.0e3, 0.0, 0.0, DVec3::X).camera.pos.normalize();
    let from_orbit = |pitch: f64| exposure(&at(20.0, 400.0e3, 0.0, pitch, above));
    assert_eq!((from_orbit(-90.0), from_orbit(-20.0)), (1.0, 1.0));
    assert_eq!(from_orbit(90.0), NIGHT_EXPOSURE as f64, "nothing is in view");
    let mut last = 1.0;
    for tenth in -900..=900 {
        let now = from_orbit(tenth as f64 * 0.1);
        assert!((last..1.5 * last).contains(&now), "looking up at {}: {last} to {now}", tenth as f64 * 0.1);
        last = now;
    }
    let mut telescope = [at(20.0, 400.0e3, 0.0, 0.0, above), at(20.0, 400.0e3, 0.0, 10.0, above)];
    telescope.iter_mut().for_each(|v| v.camera.fov_y = 0.02);
    let tenfold = exposure(&telescope[1]) / exposure(&telescope[0]);
    assert!((9.0..11.0).contains(&tenfold), "ten degrees further up the exposure is {tenfold} times higher");
    // From the ground the sky is bright all over.
    assert_eq!(exposure(&at(20.0, 2.0, 0.0, 90.0, above)), DAY_EXPOSURE as f64);
}

/// A view of the edge of the Earth at dusk: from this height, with the sun this
/// many degrees under the edge. The camera looks `tilt` degrees over the edge and
/// `pan` degrees past the sun.
fn at_the_edge(height: f64, sun_under: f64, tilt: f64, pan: f64, roll: f64, fov: f64) -> View {
    let (up, north, east) = (DVec3::X, DVec3::Z, DVec3::Y);
    let from = up * (WGS84_A + height);
    let edge = (WGS84_A / (WGS84_A + height)).acos();
    let towards = |level: DVec3, angle: f64| level * angle.cos() + up * angle.sin();
    let (sin, cos) = pan.to_radians().sin_cos();
    let camera = Camera::look_at(from, from + towards(east * cos + north * sin, tilt.to_radians() - edge) * 1.0e6, up, fov);
    let camera = turned(&camera, camera.forward(), roll);
    let sun_dir = towards(east, -edge - sun_under.to_radians());
    View { camera, width: 128, height: 80, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 }
}

/// The camera, turned by this many degrees about an axis through it.
fn turned(camera: &Camera, axis: DVec3, degrees: f64) -> Camera {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let turn = |v: DVec3| v * cos + axis.cross(v) * sin + axis * (axis.dot(v) * (1.0 - cos));
    Camera::look_at(camera.pos, camera.pos + turn(camera.forward()) * 1.0e6, turn(camera.up()), camera.fov_y)
}

/// From space the last glow of the day is a line along the edge of the Earth. The
/// exposure must not depend on which rays happen to meet it: the third review tilted
/// a camera by three degrees with the glow in the picture all the time, and the
/// exposure went from 87 to 98 923 and back.
#[test]
fn e2e_a_turn_of_the_camera_never_makes_the_exposure_leap() {
    let exposure = |v: &View| exposure_for(brightest(v)) as f64;
    let ratio = |a: f64, b: f64| (a / b).max(b / a);
    for height in [100.0e3, 420.0e3, 800.0e3, 2.0e6, 2.0e7, 4.0e8] {
        for sun_under in [1.0, 3.0, 6.0, 9.0, 12.0] {
            // Up and down by six degrees; from the Moon, where the Earth is two
            // degrees wide, by less.
            let (reach, fov) = if height > 1.0e8 { (0.5, 0.1) } else { (3.0, 1.0) };
            for (pan, allowed) in [(0.0, 1.01), (25.0, 1.4)] {
                let tilts = (-30..=30).map(|n| exposure(&at_the_edge(height, sun_under, n as f64 / 30.0 * reach, pan, 0.0, fov)));
                let (least, most) = tilts.fold((f64::MAX, 0.0f64), |(a, b), e| (a.min(e), b.max(e)));
                assert!(
                    most < allowed * least,
                    "{height} m, sun {sun_under} degrees under the edge and {pan} aside: from {least} to {most} within {reach} degrees"
                );
            }
            // All around the edge it goes from the glow into the night and back.
            let mut last = exposure(&at_the_edge(height, sun_under, 0.0, 0.0, 0.0, fov));
            // A wide picture has the glow in it at its side as well.
            let at_the_side = exposure(&at_the_edge(height, sun_under, 0.0, 35.0, 0.0, fov));
            assert!(
                ratio(at_the_side, last) < 1.15,
                "{height} m, sun {sun_under} degrees under the edge: {last}, at the side {at_the_side}"
            );
            for step in 1..=720 {
                let now = exposure(&at_the_edge(height, sun_under, 0.0, step as f64 * 0.5, 0.0, fov));
                assert!(
                    ratio(now, last) < 1.25,
                    "{height} m, sun {sun_under} degrees under the edge, {step} halves aside: {last} to {now}"
                );
                last = now;
            }
        }
    }

    // Straight down at the night side, with the glow all around it.
    let night = at_the_edge(2.0e7, 6.0, 0.0, 0.0, 0.0, 1.0);
    let looking_at = |aside: f64| exposure(&View { camera: Camera::look_at(night.camera.pos, DVec3::Y * aside, DVec3::Z, 1.0), ..night });
    let straight_down = looking_at(0.0);
    assert!((100.0..1000.0).contains(&straight_down), "looking straight down: {straight_down}");
    for metres in [1.0e-3, 1.0, 1.0e3] {
        assert!(ratio(looking_at(metres), straight_down) < 1.01, "{metres} m aside: {straight_down} to {}", looking_at(metres));
    }

    // From anywhere, looking anywhere, at any time around dusk: a turn by a
    // twentieth of a degree about any axis.
    let mut rng = Rng(8);
    let mut leaps: Vec<f64> = Vec::new();
    for _ in 0..20_000 {
        let height = 10f64.powf(rng.range(0.5, 8.0));
        let edge = (WGS84_A / (WGS84_A + height)).acos().to_degrees();
        let fov = 10f64.powf(rng.range(-1.0, 0.3));
        // Two of three look at the edge of the Earth, or past it a little.
        let tilt = if rng.unit() < 0.67 { rng.range(-40.0, 40.0) * fov } else { rng.range(-90.0, 90.0) + edge };
        let v = at_the_edge(height, rng.range(-5.0, 15.0), tilt, rng.range(-180.0, 180.0), rng.range(-180.0, 180.0), fov);
        let after = View { camera: turned(&v.camera, rng.direction(), 0.05), ..v };
        leaps.push(ratio(exposure(&v), exposure(&after)));
    }
    leaps.sort_by(|a, b| b.total_cmp(a));
    println!("a twentieth of a degree: 1 in 100 {:.3}, 1 in 1000 {:.3}, the worst {:.2} times", leaps[200], leaps[20], leaps[0]);
    assert!(leaps[200] < 1.04 && leaps[20] < 1.2 && leaps[0] < 2.0, "{} {} {}", leaps[200], leaps[20], leaps[0]);
}

/// How bright a thin thing may be shown is a matter of how much of the picture it
/// fills. The glow at the edge of the Earth keeps its colours, and is not lost.
#[test]
fn e2e_a_thin_glow_is_neither_lost_nor_white() {
    let _gpu = gpu_lock();
    let mut eng = engine(128, 80, OutputMode::LinearHdr);
    let mut rng = Rng(90);
    let (mut whole, mut most) = (Vec::new(), Vec::new());
    for _ in 0..300 {
        let height = 10f64.powf(rng.range(5.0, 7.7));
        let fov = rng.range(0.5, 1.4);
        let mut v =
            at_the_edge(height, rng.range(0.5, 13.0), rng.range(-15.0, 15.0) * fov, rng.range(-40.0, 40.0), rng.range(-180.0, 180.0), fov);
        v.exposure = exposure_for(brightest(&v));
        let shown = luminances(&mut eng, &v, Sky::default(), Features::ATMOSPHERE);
        whole.push((shown.iter().map(|l| l * l).sum::<f64>() / shown.len() as f64).sqrt());
        most.push(shown[0]);
    }
    for (name, all) in [("root mean square", &mut whole), ("brightest pixel", &mut most)] {
        all.sort_by(f64::total_cmp);
        println!("{name}: {:.3}, {:.3}, {:.3}, {:.3}, {:.3} of white", all[0], all[30], all[150], all[270], all[299]);
    }
    assert!(whole[299] < 0.1, "a whole picture at {} of white", whole[299]);
    // At the edge of the picture, or from afar, the glow may be faint in it.
    assert!(most[0] > 0.03 && most[30] > 0.25 && (0.5..1.2).contains(&most[150]) && most[299] < 3.5, "from {} to {}", most[0], most[299]);
}

/// Everything is as bright as the sun makes it: twice the sun, half the exposure.
#[test]
fn e2e_the_exposure_follows_the_light_of_the_sun() {
    for (height, sun_under) in [(100.0, 5.0), (10.0e3, 8.0), (420.0e3, 6.0), (2.0e7, 9.0)] {
        for tilt in [-20.0, 0.0, 10.0] {
            let v = at_the_edge(height, sun_under, tilt, 10.0, 0.0, 1.0);
            let bright = View { sun_illuminance: 2.0 * v.sun_illuminance, ..v };
            let (one, two) = (exposure_for(brightest(&v)), exposure_for(brightest(&bright)));
            assert!(one > 4.0 && one < NIGHT_EXPOSURE, "{height} m, tilt {tilt}: exposure {one} is at an end");
            assert!((one / two - 2.0).abs() < 1.0e-3, "{height} m, tilt {tilt}: {one} and {two}");
        }
    }
}

/// The direction of the north magnetic pole, and two at right angles to it.
fn magnetic() -> (DVec3, DVec3, DVec3) {
    let (lat, lon) = (80.8f64.to_radians(), (-72.8f64).to_radians());
    let pole = DVec3::new(lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin());
    let side = pole.cross(DVec3::X).normalize();
    (pole, side, pole.cross(side))
}

/// Whether the aurora changes a single bit of the picture, seen with many
/// samples.
fn visible(eng: &mut Engine, view: &View, sky: Sky) -> bool {
    let without = drawn(eng, view, sky, Features::NONE, 3, None).to_vec();
    drawn(eng, view, sky, Features::AURORA, 3, Some(64)) != without
}

/// From everywhere between the ground and the Moon, around the ovals and with
/// their edges in the picture: whatever shows must have been noticed. The
/// second review found views where it was not.
#[test]
fn e2e_no_aurora_is_overlooked_from_anywhere() {
    let _gpu = gpu_lock();
    const TURN: f64 = core::f64::consts::TAU;
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    let mut rng = Rng(77);
    let (pole, side, other) = magnetic();
    let from_pole = |angle: f64, around: f64| pole * angle.cos() + (side * around.cos() + other * around.sin()) * angle.sin();
    // Heights, and fields of view, in radians.
    let places = [
        ("the ground", (2.0, 12.0e3), (0.05, 1.8)),
        ("below the layer", (12.0e3, 80.0e3), (0.05, 1.8)),
        ("inside it", (80.0e3, 330.0e3), (0.05, 1.8)),
        ("low orbit", (330.0e3, 2.0e6), (0.02, 1.8)),
        ("high up", (2.0e6, 60.0e6), (0.02, 1.5)),
        ("the Moon", (1.0e8, 4.0e8), (0.002, 0.1)),
    ];
    let (mut seen, mut suspected) = (0, 0);
    for (name, heights, fields) in places {
        let (mut here, mut views) = (0, 0);
        while views < 300 {
            let south = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
            let up = from_pole(rng.range(0.0, 75.0).to_radians(), rng.range(0.0, TURN)) * south;
            let evenly = |rng: &mut Rng, (from, to): (f64, f64)| (from.ln() + (to / from).ln() * rng.unit()).exp();
            let place = Geodetic { height: evenly(&mut rng, heights), ..ecef_to_geodetic(up * WGS84_A) };
            let fov = evenly(&mut rng, fields);
            let mut camera = Camera::from_geodetic(place, rng.range(0.0, TURN), rng.range(-1.57, 1.57), rng.range(-3.1, 3.1), fov);
            // Two out of three look at the oval, or past it.
            if views % 3 != 0 {
                let aim = from_pole(rng.range(0.0, 48.0).to_radians(), rng.range(0.0, TURN)) * south;
                let level = DVec3::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)).normalize();
                camera = Camera::look_at(camera.pos, aim * (WGS84_A + rng.range(0.0, 400.0e3)), level, fov);
            }
            let sun_dir = DVec3::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-0.4, 0.4)).normalize();
            let v = View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0e7 };
            let sky = Sky { kp: (views % 91) as f32 * 0.1, seconds: views as f64 };
            let (found, there) = (oval_in_view(&v, sky.kp), visible(&mut eng, &v, sky));
            assert!(found || !there, "from {name}, view {views}: an aurora of Kp {} nobody noticed ({camera:?})", sky.kp);
            (here, suspected, views) = (here + there as u32, suspected + found as u32, views + 1);
        }
        println!("from {name}: an aurora in {here} of {views} views");
        assert!(here > 50, "from {name}: only {here} views with an aurora");
        seen += here;
    }
    // And hardly more is suspected than there is.
    println!("{seen} seen, {suspected} suspected");
    assert!(suspected < seen * 3 / 2, "{suspected} suspected, {seen} there");
}

/// "No" is certain, wherever in the layer the light is and from wherever one
/// looks. Pictures as small as a tenth of a degree, each with one place in it
/// that has an aurora: half of these places are the outermost there are, high up,
/// where the field lines have carried the light away from the pole. Half of those
/// are seen from outside of the oval over the very edge of the Earth, the last
/// place from which they can be seen.
#[test]
fn e2e_no_place_with_an_aurora_is_overlooked() {
    const TURN: f64 = core::f64::consts::TAU;
    let mut rng = Rng(330);
    let (pole, side, other) = magnetic();
    let evenly = |rng: &mut Rng, from: f64, to: f64| (from.ln() + (to / from).ln() * rng.unit()).exp();
    let (mut judged, mut outermost) = (0, 0.0f64);
    while judged < 100_000 {
        let kp = (rng.range(0.0, 9.0) * 10.0).round() / 10.0;
        let sun_dir = DVec3::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-0.4, 0.4)).normalize();
        let aurora = Aurora::new(Sky { kp: kp as f32, seconds: 0.0 }, sun_dir);
        // One place in the layer, over the north or the south.
        let height = if rng.unit() < 0.3 { 329.0e3 } else { rng.range(81.0e3, 329.0e3) };
        let (around, south) = (rng.range(0.0, TURN), if rng.unit() < 0.5 { -1.0 } else { 1.0 });
        let place = |colat: f64| {
            let (sin, cos) = colat.to_radians().sin_cos();
            let up = pole * (cos * south) + (side * around.cos() + other * around.sin()) * sin;
            let at = Geodetic { height, ..ecef_to_geodetic(up * WGS84_A) };
            Camera::from_geodetic(at, 0.0, 0.0, 0.0, 1.0).pos
        };
        let lit = |colat: f64| aurora.band(&aurora.place(place(colat))) > 0.0;
        let mut colat = rng.range(8.0, 43.0);
        if !lit(colat) {
            continue;
        }
        if judged % 2 == 0 {
            // From there away from the pole, as far as there is any light.
            let mut dark = 60.0;
            while dark - colat > 1.0e-3 {
                let middle = 0.5 * (colat + dark);
                if lit(middle) { colat = middle } else { dark = middle }
            }
        }
        let there = place(colat);
        outermost = outermost.max(colat - (23.5 + 2.04 * kp));
        // Someone who can see it.
        let far = evenly(&mut rng, 1.0e3, 4.0e8);
        let mut from = there + rng.direction() * far;
        if judged % 4 == 0 {
            // Away from the pole, or up to a right angle beside that, and down
            // until the ground is in the way.
            let up = there.normalize();
            let away = (up * up.dot(pole) - pole).normalize() * south;
            let turn = rng.range(-1.5, 1.5);
            let level = away * turn.cos() + up.cross(away) * turn.sin();
            let ground = |down: f64| ray_ellipsoid(there, level * down.cos() - up * down.sin()).is_some_and(|(near, _)| near > 0.0);
            let (mut free, mut blocked) = (0.0, 1.0);
            assert!(ground(blocked) && !ground(free));
            while blocked - free > 1.0e-7 {
                let middle = 0.5 * (free + blocked);
                if ground(middle) { blocked = middle } else { free = middle }
            }
            from = there + (level * free.cos() - up * free.sin()) * (far + 1.0e6);
        }
        let gaze = (there - from).normalize();
        let hidden = ray_ellipsoid(from, gaze).is_some_and(|(near, _)| near > 0.0 && near < (there - from).length());
        if ecef_to_geodetic(from).height < 2.0 || hidden {
            continue;
        }
        // It is anywhere in the picture.
        let fov = evenly(&mut rng, 0.002, 1.5);
        let across = gaze.cross(rng.direction()).normalize();
        let aim = gaze + across * (0.98 * (0.5 * fov).tan() * rng.unit());
        let camera = Camera::look_at(from, from + aim * 1.0e6, rng.direction(), fov);
        let v = View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 };
        assert!(
            oval_in_view(&v, kp as f32),
            "Kp {kp}: nobody noticed the aurora {height:.0} m up, {colat:.2} degrees from the pole: {camera:?}"
        );
        judged += 1;
    }
    println!("up to {outermost:.2} degrees further out than the curtains stand");
    assert!((0.7..0.9).contains(&outermost), "field lines carry it out by up to {outermost} degrees");
}

/// Two flights on which auroras in plain view went out: a climb through 400 km,
/// and a look up from 27 000 km away.
#[test]
fn e2e_no_aurora_goes_out_on_the_way() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    let mut lit = |lat: f64, lon: f64, height: f64, heading: f64, pitch: f64, fov: f64, kp: f32| {
        let place = Geodetic::from_degrees(lat, lon, height);
        let camera = Camera::from_geodetic(place, heading.to_radians(), pitch.to_radians(), 0.0, fov.to_radians());
        let sun_dir = -camera.pos.normalize();
        let v = View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0e7 };
        let there = visible(&mut eng, &v, Sky { kp, seconds: 0.0 });
        assert!(oval_in_view(&v, kp) || !there, "gone at {height} m, pitch {pitch}");
        there as u32
    };
    // The edge of the Earth in the middle of the picture, all the way up.
    let limb = |height: f64| -(WGS84_A / (WGS84_A + height)).acos().to_degrees();
    let climb: u32 = (0..40).map(|n| 350.0e3 + n as f64 * 4.0e3).map(|h| lit(12.68, -62.44, h, 8.0, limb(h) + 2.0, 20.0, 8.5)).sum();
    let look_up: u32 = (0..40).map(|n| lit(8.06, -97.82, 26_857_012.0, 8.1, -62.0 + n as f64 * 0.2, 57.0, 6.8)).sum();
    assert!(climb == 40 && look_up > 20, "an aurora in {climb} and {look_up} of 40 pictures");
}

/// Where there certainly is none the answer is no, or a frame would pay for it.
#[test]
fn e2e_an_oval_out_of_the_picture_is_known_to_be() {
    let (pole, side, other) = magnetic();
    let view =
        |camera: Camera| View { camera, width: 640, height: 400, density: 1.0, sun_dir: DVec3::X, sun_illuminance: SUN, exposure: 1.0 };
    let at = |lat: f64, lon: f64, height: f64, heading: f64, pitch: f64, fov: f64| {
        let place = Geodetic::from_degrees(lat, lon, height);
        view(Camera::from_geodetic(place, heading.to_radians(), pitch.to_radians(), 0.0, fov.to_radians()))
    };
    for kp in [0.0, 4.0, 9.0] {
        // Inside the oval, straight down at the pole: from 1000 km the picture
        // is 900 km across.
        for end in [1.0, -1.0] {
            let over = view(Camera::look_at(pole * (end * (WGS84_A + 1.0e6)), DVec3::ZERO, side, 0.5));
            assert!(!oval_in_view(&over, kp), "Kp {kp}: over the pole");
            // Turned around, there is nothing but space.
            let away = view(Camera::look_at(pole * (end * (WGS84_A + 1.0e6)), pole * (end * 1.0e8), side, 1.0));
            assert!(!oval_in_view(&away, kp), "Kp {kp}: behind the camera");
            // In a storm the dark middle is wider, to all sides: at some time of
            // the day each of them has noon.
            let inside = (8.1 + 1.03 * kp as f64 - 3.5).to_radians();
            for around in 0..24 {
                let around = around as f64 / 24.0 * core::f64::consts::TAU;
                let up = pole * inside.cos() + (side * around.cos() + other * around.sin()) * inside.sin();
                let below = view(Camera::look_at(up * (end * (WGS84_A + 1.0e6)), DVec3::ZERO, side, 0.02));
                assert!(!oval_in_view(&below, kp), "Kp {kp}: {:.1} degrees from the pole, straight down", inside.to_degrees());
            }
        }
        // In low orbit, 500 km from the oval's edge, with the back to it.
        let place = |angle: f64, height: f64| (pole * angle.cos() + side * angle.sin()) * (WGS84_A + height);
        let edge = (23.5 + 2.04 * kp as f64).to_radians();
        let (from, oval) = (place(edge + 0.075, 420.0e3), place(edge - 0.03, 200.0e3));
        let away = view(Camera::look_at(from, from + (from - oval), pole, 0.5));
        assert!(!oval_in_view(&away, kp), "Kp {kp}: it is behind the camera");
        assert!(oval_in_view(&view(Camera::look_at(from, oval, pole, 0.5)), kp), "Kp {kp}: turned around");
        // Under the oval, but looking at the ground from an airliner.
        assert!(!oval_in_view(&at(69.6, 19.0, 11.0e3, 0.0, -60.0, 50.0), kp), "Kp {kp}: below the camera is only ground");
        assert!(oval_in_view(&at(69.6, 19.0, 11.0e3, 0.0, 10.0, 50.0), kp), "Kp {kp}: over Norway");
        // From the equator the Earth is in the way, from low orbit too.
        assert!(!oval_in_view(&at(0.0, 100.0, 420.0e3, 0.0, -10.0, 60.0), kp), "Kp {kp}: far beyond the horizon");
        // From over China, looking at the edge of the Earth in the north and in
        // the south.
        let far = |heading: f64| at(40.0, 100.0, 5.0e6, heading, -56.0, 20.0);
        assert!(oval_in_view(&far(0.0), kp) && !oval_in_view(&far(180.0), kp), "Kp {kp}: the north only");
    }
}

/// Whether an aurora shows is judged by the brightest point there can be in one.
/// A search for it: many views of the edge of the Earth, and from the best of
/// them uphill. It must stay below what `aurora_shows` expects, and not far. With
/// the few samples of the lowest tier single pixels are brighter than anything
/// there is: by less than twice, so that they change by one step at most.
#[test]
fn e2e_no_point_of_an_aurora_is_brighter_than_the_threshold_expects() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    // In green, as the document states it: 0.5 * 10^(Kp / 4) kilorayleighs for
    // an average stretch seen from below, which is the unit here.
    let average = |kp: f64| 0.5 * 10f64.powf(0.25 * kp) * 5.866e-9;

    // What it expects follows from the exposure at which an aurora begins to
    // show, that is, to reach half a step where they are finest. (Here stood half
    // of the first step above black, 1 / 12.92 of 1 / 255. That is sRGB's; but the
    // tone curve comes before it, and what was called half a step was a tenth.)
    let code = |light: f64| 255.0 * srgb_oetf(tonemap_aces(light));
    let steps = |n: u32| (code(n as f64 * 1.0e-5 + 1.0e-7) - code(n as f64 * 1.0e-5)) * 1.0e7;
    let finest = 1.0 / (0..100_000).map(steps).fold(0.0, f64::max);
    let shows = |output: OutputMode| {
        let (mut hidden, mut shows) = (1.0e-2f32, NIGHT_EXPOSURE);
        while shows / hidden > 1.001 {
            let middle = (hidden * shows).sqrt();
            if aurora_shows(5.0, middle, output) { shows = middle } else { hidden = middle }
        }
        shows as f64
    };
    let expected = 0.5 * finest / (average(5.0) * shows(OutputMode::SdrSrgb));
    // In ten bits a step is a quarter as high.
    let sooner = shows(OutputMode::SdrSrgb) / shows(OutputMode::SdrSrgb10);
    assert!((sooner / (1023.0 / 255.0) - 1.0).abs() < 0.003, "in ten bits an aurora shows at {sooner} times less exposure");

    /// Latitude, longitude, height, heading, pitch, field of view, Kp, seconds.
    type Place = [f64; 8];
    let mut brightest_point = |p: &Place, tier: u8, samples: Option<u32>| {
        let place = Geodetic::from_degrees(p[0], p[1], p[2]);
        let camera = Camera::from_geodetic(place, p[3].to_radians(), p[4].to_radians(), 0.0, p[5].to_radians());
        let sun_dir = -camera.pos.normalize();
        let v = View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0e8 };
        let kp = (p[6] * 10.0).round() / 10.0;
        let sky = Sky { kp: kp as f32, seconds: p[7] };
        let most = linear(drawn(&mut eng, &v, sky, Features::AURORA, tier, samples)).flatten().fold(0.0, f64::max);
        most / (average(kp) * 1.0e8)
    };
    for (tier, samples, allowed) in [(3, Some(128), 0.6..1.0), (0, None, 0.6..2.0)] {
        let mut rng = Rng(2);
        let mut found: Vec<(f64, Place)> = (0..1500)
            .map(|_| {
                let height = 10f64.powf(rng.range(4.5, 6.5));
                let limb = -(WGS84_A / (WGS84_A + height)).acos().to_degrees();
                let (lat, lon, heading) = (rng.range(45.0, 85.0), rng.range(-180.0, 180.0), rng.range(0.0, 360.0));
                let p = [
                    lat,
                    lon,
                    height,
                    heading,
                    limb + rng.range(-1.0, 3.0),
                    rng.range(2.0, 40.0),
                    rng.range(0.0, 9.0),
                    rng.range(0.0, 1024.0),
                ];
                (brightest_point(&p, tier, samples), p)
            })
            .collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (best, place) in &mut found[..5] {
            let mut step = 1.0;
            for _ in 0..300 {
                let mut p = *place;
                for (x, reach) in p.iter_mut().zip([2.0, 5.0, 0.0, 10.0, 1.5, 3.0, 0.5, 10.0]) {
                    *x += rng.range(-reach, reach) * step;
                }
                p[2] = (p[2] * (1.0 + rng.range(-0.4, 0.4) * step)).clamp(1.0e3, 1.0e7);
                (p[0], p[4], p[5], p[6]) = (p[0].clamp(40.0, 89.0), p[4].clamp(-90.0, 90.0), p[5].clamp(0.5, 60.0), p[6].clamp(0.0, 9.0));
                let bright = brightest_point(&p, tier, samples);
                if bright > *best { (*best, *place) = (bright, p) } else { step = (step * 0.985f64).max(0.01) }
            }
        }
        let most = found[..5].iter().map(|f| f.0).fold(0.0, f64::max);
        println!("tier {tier}: the brightest point is {most:.1} times an average stretch, {expected:.1} expected at most");
        assert!(allowed.contains(&(most / expected)), "tier {tier}: {most} times an average stretch, {expected} expected at most");
    }
}

/// The brightest point grows with the activity as everything in an aurora does,
/// by a factor of ten for four of Kp, also between whole numbers. So one that is
/// twice as bright shows at half the exposure.
#[test]
fn e2e_a_brighter_aurora_shows_that_much_earlier() {
    for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
        let first = |kp: f32| {
            let (mut hidden, mut shows) = (1.0e-2f32, NIGHT_EXPOSURE);
            assert!(aurora_shows(kp, shows, output) && !aurora_shows(kp, hidden, output));
            while shows / hidden > 1.0001 {
                let middle = (hidden * shows).sqrt();
                if aurora_shows(kp, middle, output) { shows = middle } else { hidden = middle }
            }
            shows as f64
        };
        let quiet = first(0.0);
        for tenth in 0..=90 {
            let kp = tenth as f64 * 0.1;
            let of_expected = first(kp as f32) * 10f64.powf(0.25 * kp) / quiet;
            assert!((0.999..1.001).contains(&of_expected), "{output:?}, Kp {kp:.1}: shows at {of_expected} times the exposure expected");
        }
        // What is no activity is a quiet sky, and more than 9 there is not.
        for (odd, taken_for) in [(f32::NAN, 0.0), (-3.0, 0.0), (f32::INFINITY, 0.0), (12.0, 9.0)] {
            assert_eq!(first(odd), first(taken_for), "{output:?}: Kp {odd}");
        }
    }
}

/// What an HDR10 picture leaves out is darker than 0.004 cd/m^2 everywhere, and
/// nearly everywhere than what the best displays show as black.
#[test]
fn e2e_an_aurora_left_out_in_hdr_is_as_dark_as_black() {
    let _gpu = gpu_lock();
    const HDR: OutputMode = OutputMode::Hdr10Pq;
    let mut eng = engine(SIZE.0, SIZE.1, HDR);
    let mut rng = Rng(12);
    let code = |nits: f64| (pq_oetf(nits / 10_000.0) * 1023.0).round() as u32;
    let (mut judged, mut brighter, mut pixels) = (0, 0, 0);
    for n in 0..300 {
        let mut v = somewhere(&mut rng);
        v.sun_dir = -v.camera.pos.normalize();
        let sky = Sky { kp: (n % 10) as f32, seconds: n as f64 * 3.0 };
        let (mut hidden, mut shows) = (1.0e-3f32, NIGHT_EXPOSURE);
        assert!(aurora_shows(sky.kp, shows, HDR) && !aurora_shows(sky.kp, hidden, HDR));
        while shows / hidden > 1.001 {
            let middle = (hidden * shows).sqrt();
            if aurora_shows(sky.kp, middle, HDR) { shows = middle } else { hidden = middle }
        }
        v.exposure = hidden;
        assert!(!aurora_in_sight(&v, sky.kp, HDR));
        // An SDR picture has given it up long before.
        assert!(!aurora_shows(sky.kp, hidden * 5.0, OutputMode::SdrSrgb));
        if !oval_in_view(&v, sky.kp) {
            continue;
        }
        judged += 1;
        for p in drawn(&mut eng, &v, sky, Features::AURORA, 3, None).chunks_exact(4) {
            let word = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            let most = (word & 1023).max(word >> 10 & 1023).max(word >> 20 & 1023);
            assert!(most <= code(0.004), "view {n}: code {most} at exposure {hidden}, {} allowed", code(0.004));
            brighter += (most > code(0.0005)) as u32;
            pixels += 1;
        }
    }
    println!("{judged} views, {brighter} of {pixels} pixels brighter than black, codes {} and {}", code(0.0005), code(0.004));
    assert!(judged > 100 && brighter * 200 < pixels, "{judged} views, {brighter} of {pixels} pixels brighter than black");
}

/// The frame builder leaves out what would not show, and nothing else.
#[test]
fn e2e_the_frame_builder_leaves_out_an_aurora_that_would_not_show() {
    let tromso = |heading: f64, pitch: f64, exposure: f32| {
        let place = Geodetic::from_degrees(69.6, 19.0, 400.0);
        let camera = Camera::from_geodetic(place, f64::to_radians(heading), f64::to_radians(pitch), 0.0, 1.0);
        View {
            camera,
            width: 320,
            height: 200,
            density: 1.0,
            sun_dir: DVec3::new(1.0, 0.0, -0.4).normalize(),
            sun_illuminance: SUN,
            exposure,
        }
    };
    let built = |v: &View, kp: f32, features: Features, output: OutputMode| {
        let mut frame = Frame::new();
        build_frame_under(&mut frame, v, &Sky { kp, seconds: 5.0 }, &Settings { features, tier: 2, output }).expect("frame");
        assert_eq!(frame.packets().len(), 1);
        frame.packets()[0]
    };
    let lit = Features::ALL.with(Features::AURORA);
    let (sky, ground) = (tromso(0.0, 20.0, NIGHT_EXPOSURE), tromso(0.0, -60.0, NIGHT_EXPOSURE));
    for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
        for kp in [0.0, 5.0, 9.0] {
            let (with, without) = (built(&sky, kp, lit, output), built(&sky, kp, Features::ALL, output));
            assert_eq!((with.key.spec[5], without.key.spec[5]), (1, 0), "{output:?}, Kp {kp}: it is there to see");
            // Byte for byte the packet of a frame without the part.
            assert!(built(&ground, kp, lit, output) == built(&ground, kp, Features::ALL, output), "{output:?}, Kp {kp}: only ground");
        }
        // By day none has it. (Here stood that a float target still does. It had
        // no threshold at all, and so the aurora was drawn all day, for light of 4
        // millionths of white, 15 times a second over a camera at rest. But linear
        // light ends up on a display as well.)
        let day = tromso(0.0, 20.0, DAY_EXPOSURE);
        assert_eq!(built(&day, 5.0, lit, output).key.spec[5], 0, "{output:?} by day");
    }
    // The light of the sun counts as the exposure does.
    let mut dim = sky;
    dim.sun_illuminance = SUN * 1.0e-6;
    assert_eq!(built(&dim, 5.0, lit, OutputMode::SdrSrgb).key.spec[5], 0);
}
