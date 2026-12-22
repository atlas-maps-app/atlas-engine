//! Looking around on the CPU (`atlas_globe::look`), held against what the
//! engine then draws: the exposure must fit the picture, and an aurora that is
//! in the picture must have been noticed.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Settings, build_frame_under};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::Geodetic;
use atlas_globe::look::{DAY_EXPOSURE, NIGHT_EXPOSURE, aurora_shows, brightest, exposure_for, oval_in_view};
use atlas_math::{DVec3, f16_to_f32};
use e2e::{Rng, SUN, engine, gpu_lock};

const SIZE: (u32, u32) = (64, 40);

/// Luminance of every pixel, brightest first.
fn luminances(eng: &mut Engine, view: &View, sky: Sky, features: Features) -> Vec<f64> {
    let mut frame = Frame::new();
    build_frame_under(&mut frame, view, &sky, &Settings { features, tier: 1, output: OutputMode::LinearHdr }).expect("frame");
    eng.render(&frame).expect("render");
    let half = |b: &[u8]| f16_to_f32(u16::from_le_bytes([b[0], b[1]])) as f64;
    let pixels = eng.pixels().chunks_exact(8);
    let mut out: Vec<f64> = pixels.map(|p| 0.2126 * half(&p[0..2]) + 0.7152 * half(&p[2..4]) + 0.0722 * half(&p[4..6])).collect();
    out.sort_by(|a, b| b.total_cmp(a));
    out
}

fn somewhere(rng: &mut Rng) -> View {
    let mut between = |lo: f64, hi: f64| rng.range(lo, hi);
    let place = Geodetic::from_degrees(between(-90.0, 90.0), between(-180.0, 180.0), 10f64.powf(between(0.5, 7.4)));
    let camera =
        Camera::from_geodetic(place, between(0.0, core::f64::consts::TAU), between(-1.57, 0.6), between(-0.5, 0.5), between(0.5, 1.6));
    let sun = DVec3::new(between(-1.0, 1.0), between(-1.0, 1.0), between(-0.4, 0.4) * 1.2).normalize();
    View { camera, width: SIZE.0, height: SIZE.1, sun_dir: sun, sun_illuminance: SUN, exposure: 1.0 }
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
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let mut rng = Rng(11);
    let mut shot = |view: &View, sky: Sky, features: Features| {
        let mut frame = Frame::new();
        build_frame_under(&mut frame, view, &sky, &Settings { features, tier: 3, output: OutputMode::SdrSrgb }).expect("frame");
        eng.render(&frame).expect("render");
        eng.pixels().to_vec()
    };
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
        assert!(aurora_shows(sky.kp, shows) && !aurora_shows(sky.kp, hidden));
        while shows / hidden > 1.001 {
            let middle = (hidden * shows).sqrt();
            if aurora_shows(sky.kp, middle) { shows = middle } else { hidden = middle }
        }
        v.exposure = hidden;
        assert!(shot(&v, sky, Features::NONE) == shot(&v, sky, Features::AURORA), "view {n}: it shows at exposure {hidden}");
        judged += 1;
        // Not over-cautious either: thirty times brighter, many can be seen.
        v.exposure = hidden * 30.0;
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
        View { camera, width: 960, height: 600, sun_dir, sun_illuminance: SUN, exposure: 1.0 }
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
