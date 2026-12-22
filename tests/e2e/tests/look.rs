//! Looking around on the CPU (`atlas_globe::look`), held against what the
//! engine then draws: the exposure must fit the picture, and an aurora that is
//! in the picture must have been noticed.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Settings, build_frame_under};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::Geodetic;
use atlas_globe::look::{DAY_EXPOSURE, NIGHT_EXPOSURE, aurora_shows, exposure_for, look};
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
        let exposure = exposure_for(look(&v, 0.0).brightest) as f64;
        // A fiftieth of the picture may be brighter: a glint, a thin limb.
        let bright = luminances(&mut eng, &v, Sky::default(), Features::ATMOSPHERE)[(SIZE.0 * SIZE.1 / 50) as usize];
        if bright == 0.0 {
            night += 1;
            continue;
        }
        // Between a deep shadow and well above white: never a black picture
        // of something bright, never a white one of anything.
        let shown = bright * exposure;
        assert!(shown < 30.0, "view {n}: {bright:.2e} at exposure {exposure:.1} gives {shown:.1}, blinding");
        if exposure == DAY_EXPOSURE as f64 {
            day += 1;
            assert!(shown > 0.002, "view {n}: {bright:.2e} at the exposure of the day is all but black");
        } else {
            dusk += 1;
        }
    }
    assert!(day > 30 && dusk > 5 && night > 10, "{day} by day, {dusk} at dusk, {night} at night");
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
        let found = look(&v, sky.kp).aurora;
        // Without atmosphere and by itself, any light but the ground's is its.
        v.sun_dir = -v.camera.pos.normalize();
        let found_by_night = look(&v, sky.kp).aurora;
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
        if !look(&v, sky.kp).aurora {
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
