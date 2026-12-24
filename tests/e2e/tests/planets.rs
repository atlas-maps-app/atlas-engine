//! Planets in the picture (docs/parts/planets.md): where such a point of light stands, over which
//! pixels its light is spread, that none of it gets lost, its glare, what dims and hides both, and
//! what it costs. Judged by the same bell in `f64`, by sums that have to come out, by the glare that
//! was published for the eye, and by published places and magnitudes.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::vulkan_trace::{
    answers::{Report, change_reports},
    journal,
};
use atlas_engine::{Engine, EngineConfig, GpuError, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, FrameFull, MAX_DENSITY, MAX_PACKETS, OutputMode, Sky, View};
use atlas_geo::{Geodetic, geodetic_to_ecef, planets::planets, sun::sun_direction_ecef};
use atlas_globe::look::{DAY_EXPOSURE, NIGHT_EXPOSURE};
use atlas_globe::points::Light;
use atlas_globe::{MAX_TIER, draws_points};
use atlas_math::DVec3;
use atlas_measure::{AllocScope, heap_tracking_active};
use atlas_vk::*;
use e2e::atmosphere_reference::{EARTH, Quadrature, sun_transmittance};
use e2e::land::World;
use e2e::reference::{bt709_to_bt2020, pixel_ray, pq_oetf, project, ray_dips_below_ellipsoid, screen_ray, srgb_oetf, tonemap_aces};
use e2e::sky::{
    Fate, Point, codes, from, glare_between, in_space, light_for_white, light_of, lights_at_every_limit, pixel_size, pixels,
    pixels_for_lights, unseen, view, without_the_moons_glare,
};
use e2e::{Rng, SUN, Shot, engine, gpu_lock, step_of_ten_bits};
use std::f64::consts::PI;

const LINEAR: OutputMode = OutputMode::LinearHdr;
const SDR: OutputMode = OutputMode::SdrSrgb;
const OUTPUTS: [OutputMode; 4] = [LINEAR, SDR, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq];
const SIZE: (u32, u32) = (240, 160);
const WHITE: [u8; 3] = [100; 3];
/// The part alone, and all that a picture without data can have.
const ALONE: Features = Features::PLANETS;
const ALL: Features = Features::ALL.with(Features::SUN).with(Features::MOON).with(Features::AURORA);

fn frame(view: &View, planets: &[Light], features: Features, tier: u8, output: OutputMode) -> Frame {
    let mut frame = Frame::new();
    let scene = Scene { planets, sky: Sky { kp: 5.0, seconds: 0.0 }, ..Scene::default() };
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier, output }).expect("frame");
    frame
}

/// A picture with these lights, as numbers.
fn shoot(engine: &mut Engine, view: &View, planets: &[Light], features: Features, tier: u8) -> Shot {
    let stats = engine.render(&frame(view, planets, features, tier, LINEAR)).expect("render");
    let (width, height) = engine.size();
    let half = |p: &[u8], c: usize| e2e::light_of([p[2 * c], p[2 * c + 1]]);
    let rgba = engine.pixels().chunks_exact(8).map(|p| [half(p, 0), half(p, 1), half(p, 2), half(p, 3)]).collect();
    Shot { width, height, rgba, stats }
}

/// The same as it goes to a display.
fn shoot_encoded(engine: &mut Engine, view: &View, planets: &[Light], features: Features, tier: u8) -> Vec<u8> {
    engine.render(&frame(view, planets, features, tier, engine.output())).expect("render");
    engine.pixels().to_vec()
}

/// How many degrees up somebody looks along the ground: where the Earth ends. (`from` with that is a camera whose
/// middle is there.)
fn horizon(lat: f64, alt: f64) -> f64 {
    let looking = |up: f64| from(lat, alt, up, 3.0);
    let (mut above, mut below) = (0.0f64, -90.0f64);
    while above - below > 1.0e-6 {
        let middle = 0.5 * (above + below);
        let ground = ray_dips_below_ellipsoid(looking(0.0).pos, looking(middle).forward());
        (above, below) = if ground { (above, middle) } else { (middle, below) };
    }
    above
}

/// Anywhere in the picture, at any place inside of a pixel, through any lens, on any display and of
/// any colour: a light stands where its direction leads, is round, and all pixels together have as
/// much light as arrives from there. Around it is the glare of what is over white. No other pixel has
/// any light.
#[test]
fn e2e_a_point_of_light_stands_in_its_place_with_all_its_light() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(7);
    let mut worst = [0.0f64; 3];
    for (fov, density) in [(0.5, 1.0), (10.0, 1.0), (45.0, 1.0), (110.0, 1.0), (45.0, 1.5), (110.0, 2.0), (3.0, 3.25), (70.0, MAX_DENSITY)]
    {
        for n in 0..12 {
            let mut v = in_space(&mut rng, SIZE, fov);
            (v.density, v.exposure) = (density, 10f64.powf(rng.range(-2.0, 6.0)) as f32);
            let reach = 5.0 * density.max(1.4) as f64;
            let place = (rng.range(reach, SIZE.0 as f64 - reach), rng.range(reach, SIZE.1 as f64 - reach));
            let color = [0; 3].map(|_| rng.range(20.0, 255.9) as u8);
            let point = Point::with(&v, place, 10f64.powf(rng.range(0.0, 3.5)), color);
            let shot = shoot(&mut eng, &v, &[point.light], ALONE, 0);
            assert_eq!(shot.stats.draw_calls, 2);
            let what = format!("{fov} degrees, density {density}, light {n} at {place:?}, {:.1} times white", point.most);

            // (That what nobody sees is taken from all of it, so that it ends without an edge, shows as well.)
            let little = 0.1 * point.unseen;
            // All of it, where its middle is, and how wide it is along rows and columns.
            let (mut sum, mut middle, mut spread) = (0.0, (0.0, 0.0), [0.0; 3]);
            for (x, y) in pixels(SIZE) {
                let (rgba, (least, most)) = (shot.at(x, y), point.in_pixel(x, y));
                for c in 0..3 {
                    let light = rgba[c] as f64 / point.color[c];
                    let right = light > 0.998 * least - little && light < 1.002 * most + little;
                    assert!(right, "{what}: {light} instead of {least} to {most} at {x} {y}");
                }
                let (dx, dy) = (x as f64 + 0.5 - place.0, y as f64 + 0.5 - place.1);
                let light = rgba[1] as f64 / point.color[1] - point.glare(dx.hypot(dy), 1.0);
                sum += light;
                middle = (middle.0 + light * dx, middle.1 + light * dy);
                spread = [spread[0] + light * dx * dx, spread[1] + light * dy * dy, spread[2] + light * dx * dy];
            }
            let all = 2.0 * PI * point.wide.powi(2) * point.most;
            // (What is too faint to be seen is up to a thousandth of a faint light. While the narrowest bell was
            // half a pixel wide it was up to 2.9% more or less than itself, too, when it was cut into pixels. Now
            // that is 0.03%.)
            let faint = point.unseen * (1.0 + (point.most / point.unseen).ln()) * all / point.most;
            let more = (sum + faint - all).abs() / all;
            assert!(more < 0.0125, "{what}: {:.4} of its light", sum / all);
            let off = (middle.0 / sum).hypot(middle.1 / sum);
            assert!(off < 0.08, "{what}: its middle is {off:.3} pixels off");
            let square = point.wide * point.wide;
            let [wide, high, oblique] = spread.map(|s| s / sum / square);
            let slim = (wide - 1.0).abs().max((high - 1.0).abs()).max(oblique.abs());
            assert!(slim < 0.03, "{what}: {wide:.3} as wide as it should be, {high:.3} as high, {oblique:.3} on the slant");
            worst = [worst[0].max(more), worst[1].max(off), worst[2].max(slim)];
        }
    }
    println!("at worst: light {:.5}, place {:.5}, form {:.5}", worst[0], worst[1], worst[2]);
}

/// While the camera turns a light moves over the pixels, and is spread over them in another way every time.
/// What a display gives off for it stays the same, but for so much: a pixel cannot be brighter than white, or
/// than 10,000 cd/m^2, and what a bell has more is lost. (With half a pixel instead of 0.7 a light got up to 1.29
/// times as bright, and 1.36 times in HDR, and so it pulsated.)
#[test]
fn e2e_a_light_is_as_bright_wherever_between_the_pixels_it_is() {
    let _gpu = gpu_lock();
    let size = (48, 32);
    for (output, allowed) in [(SDR, 1.09), (OutputMode::Hdr10Pq, 1.17)] {
        let mut eng = engine(size.0, size.1, output);
        let v = View { exposure: NIGHT_EXPOSURE, ..in_space(&mut Rng(2), size, 45.0) };
        let mut worst = 1.0f64;
        for most in [0.3, 1.0, 3.0, 10.0, 60.0, 100.0, 300.0, 1000.0] {
            let given = (0..36).map(|n| {
                let place = (24.0 + (n % 6) as f64 / 6.0, 16.0 + (n / 6) as f64 / 6.0);
                let point = Point::with(&v, place, most, WHITE);
                let shown = shoot_encoded(&mut eng, &v, &[point.light], ALONE, 0);
                shown.chunks_exact(4).map(|pixel| light_in(output, pixel, 1)).sum::<f64>()
            });
            let (least, greatest) = given.fold((f64::MAX, 0.0f64), |(least, greatest), light| (least.min(light), greatest.max(light)));
            println!("{output:?}, {most} times white: {least:.3} to {greatest:.3}, {:.3} times", greatest / least);
            assert!(least > 0.0, "{output:?}, {most} times white: it goes out");
            worst = worst.max(greatest / least);
        }
        assert!(worst < allowed, "{output:?}: {worst:.3} times as bright in one place as in another");
    }
}

/// The same planets as seen from 40 degrees north on the meridian of Greenwich, 100 m up, every 146
/// days from 2024-03-26, 12:00, on: azimuth, elevation (degrees, without refraction) and magnitude.
/// From the [Jet Propulsion Laboratory](https://ssd.jpl.nasa.gov/horizons/). (Those below the
/// horizon are left out.)
const ALMANAC: [(usize, usize, [f64; 3]); 25] = [
    (0, 0, [146.306_273, 58.089_821, 0.102]),
    (0, 1, [182.606_162, 58.559_986, 5.395]),
    (0, 2, [195.930_002, 24.600_371, -0.424]),
    (0, 3, [146.141_652, 72.668_306, -1.367]),
    (0, 4, [160.682_305, 24.127_478, -0.082]),
    (0, 5, [208.365_974, 37.639_765, 0.609]),
    (1, 0, [200.069_887, 41.986_358, -3.876]),
    (1, 1, [145.530_541, 51.272_102, -3.882]),
    (1, 2, [125.145_588, 23.709_109, -4.545]),
    (1, 3, [246.373_884, 39.124_629, -4.344]),
    (1, 4, [205.063_683, 39.602_434, -3.917]),
    (1, 5, [145.696_551, 54.550_814, -3.899]),
    (2, 0, [214.268_031, 31.660_212, 1.162]),
    (2, 1, [275.778_763, 29.815_471, 0.790]),
    (2, 3, [90.465_122, 23.655_201, 1.296]),
    (2, 4, [164.250_671, 28.561_786, 1.489]),
    (2, 5, [198.926_579, 42.845_138, 1.276]),
    (3, 0, [113.562_978, 48.075_743, -2.079]),
    (3, 1, [276.759_040, 27.525_976, -2.191]),
    (3, 3, [142.214_621, 69.861_860, -1.904]),
    (3, 4, [294.492_975, 4.031_900, -2.315]),
    (3, 5, [64.405_221, 5.331_131, -2.242]),
    (4, 0, [204.953_208, 38.526_995, 1.047]),
    (4, 2, [119.714_781, 20.468_060, 1.085]),
    (4, 5, [177.893_048, 49.961_464, 0.906]),
];

/// Whoever looks where the almanac says that a planet is has it in the middle of the picture, and as
/// bright as it says.
#[test]
fn e2e_planets_look_as_the_almanac_says() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    // How far off each may be, in arc seconds: what the approximate elements leave
    // (docs/parts/planets.md).
    let most = [31.0, 54.0, 94.0, 460.0, 600.0];
    for (planet, n, [azimuth, elevation, magnitude]) in ALMANAC {
        let time = 1_711_454_400.0 + n as f64 * 146.0 * 86_400.0;
        let at = Geodetic::from_degrees(40.0, 0.0, 100.0);
        let camera = Camera::from_geodetic(at, azimuth.to_radians(), elevation.to_radians(), 0.0, 1f64.to_radians());
        let all = planets(time);
        // (No more than white anywhere, so that there is no glare, which is not what arrives from there.)
        let day = view(camera, SIZE, sun_direction_ecef(time));
        let exposure = 0.8 * light_for_white(&day, camera.forward()) / all[planet].light;
        let v = View { exposure: exposure as f32, ..day };
        let shot = shoot(&mut eng, &v, &all[planet..=planet], ALONE, 0);
        let (mut sum, mut middle) = (0.0, (0.0, 0.0));
        for (x, y) in pixels(SIZE) {
            let light = shot.luminance(x, y) as f64;
            sum += light;
            middle = (middle.0 + light * (x as f64 + 0.5 - 120.0), middle.1 + light * (y as f64 + 0.5 - 80.0));
        }
        assert!(sum > 0.0, "planet {planet}, day {n}: not in the picture");
        let seconds = (middle.0 / sum).hypot(middle.1 / sum) * pixel_size(&v).to_degrees() * 3600.0;
        assert!(seconds < most[planet], "planet {planet}, day {n}: {seconds:.1}\" off");
        let shown = sum * pixel_size(&v).powi(2) / (SUN * v.exposure) as f64;
        let off = -2.5 * (shown / light_of(magnitude)).log10();
        assert!(off.abs() < 0.13, "planet {planet}, day {n}: {off:.3} magnitudes too faint");
    }
}

/// Two of them in the same pixels: the brighter one remains, and neither cuts a piece out of the
/// other.
#[test]
fn e2e_lights_beside_each_other_do_not_cut_each_other() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(3);
    for n in 0..24 {
        let v = View { density: [1.0, 2.0][n % 2], ..in_space(&mut rng, SIZE, 45.0) };
        let place = (rng.range(40.0, 200.0), rng.range(40.0, 120.0));
        let (apart, way) = (rng.range(0.2, 5.0), rng.range(0.0, 2.0 * PI));
        let there = (place.0 + apart * way.cos(), place.1 + apart * way.sin());
        let one = Point::with(&v, place, 10f64.powf(rng.range(0.0, 3.0)), [146, 92, 42]);
        let other = Point::with(&v, there, 10f64.powf(rng.range(0.0, 3.0)), [80, 100, 140]);
        let [both, turned] = [[one.light, other.light], [other.light, one.light]].map(|lights| shoot(&mut eng, &v, &lights, ALONE, 0));
        let [one, other] = [one, other].map(|point| shoot(&mut eng, &v, &[point.light], ALONE, 0));
        for (x, y) in pixels(SIZE) {
            let brighter: [f32; 3] = core::array::from_fn(|c| one.at(x, y)[c].max(other.at(x, y)[c]));
            for shot in [&both, &turned] {
                assert_eq!(shot.at(x, y)[..3], brighter, "pair {n}, {apart:.1} pixels apart, at {x} {y}");
            }
        }
    }
}

/// The Earth covers them, pixel by pixel, seen from the ground and from space, where the sun lights it and at
/// night, when it is as black as the sky.
#[test]
fn e2e_lights_set_behind_the_edge_of_the_earth() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    for (lat, alt) in [(0.0, 2.0), (52.0, 3_000.0), (-35.0, 400_000.0), (80.0, 2.0e7)] {
        let camera = from(lat, alt, horizon(lat, alt), 3.0);
        let pos = camera.pos;
        for (time, sun_dir) in [("day", -camera.forward()), ("night", camera.forward())] {
            let v = view(camera, SIZE, sun_dir);
            let without = shoot(&mut eng, &v, &[], Features::NONE, 0);
            let brightest = without.rgba.iter().map(|pixel| pixel[1]).fold(0.0, f32::max);
            assert_eq!(brightest > 0.0, time == "day", "{lat} {alt}, {time}: the ground has up to {brightest}");
            let (mut cut, mut gone) = (0, 0);
            for part in [-9.0, -1.2, -0.4, 0.0, 0.4, 1.2, 9.0] {
                let point = Point::with(&v, (120.3, 80.0 + part), 100.0, WHITE);
                // The glare belongs to the eye: it lies over the ground as well, and goes when the light has
                // set. (Right on the edge it may be there or not.)
                let set = |off: f64| ray_dips_below_ellipsoid(pos, screen_ray(&v, 120.3, 80.0 + part + off));
                let (surely, perhaps) = (f64::from(!set(0.05)), f64::from(!set(-0.05)));
                let shot = shoot(&mut eng, &v, &[point.light], ALONE, 0);
                let mut shown = 0.0;
                for (x, y) in pixels(SIZE) {
                    let light = (shot.at(x, y)[1] - without.at(x, y)[1]) as f64;
                    let ground = ray_dips_below_ellipsoid(pos, pixel_ray(&v, x, y));
                    let glare = point.glare_within(x, y, 0.0, 1.0);
                    let bell = if ground { (0.0, 0.0) } else { point.bell_within(x, y, 0.0) };
                    let (least, most) = (bell.0 + surely * glare.0, bell.1 + perhaps * glare.1);
                    let right = light > 0.998 * least - 1.0e-4 && light < 1.002 * most + 1.0e-4;
                    assert!(right, "{lat} {alt} {part}, {time}: {light} instead of {least} to {most} at {x} {y}, ground: {ground}");
                    shown += light - surely * glare.0;
                }
                let all = 2.0 * PI * point.wide.powi(2) * point.most;
                (cut, gone) = (cut + u32::from((0.02..0.95).contains(&(shown / all))), gone + u32::from(shown.abs() < 1.0e-3 * all));
            }
            assert!(cut >= 2 && gone >= 1, "{lat} {alt}, {time}: {cut} are cut by the horizon, {gone} are gone");
        }
    }
}

/// How large the sun is for who is on the Earth, and the Moon 384,400 km away: as angles from the middle to the edge.
const SUN_RADIUS: f64 = 0.004_650_47;
const MOON_RADIUS: f64 = 1737.4 / 384_400.0;

/// The Moon covers a planet, its dark side as well as the other, and so does the sun. With its middle its glare goes,
/// all at once, and right beside them it has all of it.
#[test]
fn e2e_lights_go_behind_sun_and_moon() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(5);
    for features in [Features::MOON, Features::SUN] {
        let mut v = in_space(&mut rng, SIZE, 1.2);
        let away = v.camera.forward();
        // A half Moon, lit from the left. Both are 35 pixels in radius here.
        v.sun_dir = if features == Features::MOON { -v.camera.right() } else { away };
        let moon = Some(v.camera.pos + away * 384_400.0e3);
        let mut shot = |planets: &[Light], features| {
            let mut frame = Frame::new();
            let scene = Scene { moon, planets, ..Scene::default() };
            build_frame_with(&mut frame, &v, &scene, &Settings { features, tier: 0, output: LINEAR }).unwrap();
            eng.render(&frame).unwrap();
            eng.pixels().chunks_exact(2).map(|c| e2e::light_of([c[0], c[1]])).collect::<Vec<f32>>()
        };
        // (The same program in both, so that the last bits are the same: this light is behind the viewer.)
        let nowhere = Light { direction: -away, light: 1.0, color: WHITE };
        let empty = shot(&[nowhere], features.with(ALONE));
        for (x, y, behind) in [(100.0, 80.0, true), (140.4, 80.0, true), (112.0, 107.0, true), (164.0, 80.3, false), (112.0, 35.0, false)] {
            let point = Point::with(&v, (x, y), 10.0, WHITE);
            let with = shot(&[point.light], features.with(ALONE));
            // To the last bit, in the corners of its triangle too, which reach over the edge of the disc. (They showed
            // that once more, up to a thirtieth of a pixel beside itself, while a pixel had its ray from the corners of
            // the triangle that it was in: a GPU puts those on a grid.)
            let changed = with.iter().zip(&empty).filter(|(a, b)| a != b).count();
            assert_eq!(changed == 0, behind, "{features:?}, a light at {x} {y}: {changed} numbers are others");
        }
        // Around the edge. (Of a light that is just behind it the pixels next to it still have some.)
        let radius = if features == Features::MOON { MOON_RADIUS.asin() } else { SUN_RADIUS }.tan() / pixel_size(&v);
        let mut seen = 0;
        for n in 0..8 {
            let (sin, cos) = (0.3 + 0.25 * PI * n as f64).sin_cos();
            for (beside, comes) in [(1.0, 1.0), (-1.0, 0.0)] {
                // (It was 100 times as bright as white. With that the glare was over as many pixels as long as it was as
                // strong as it was published: e2e::sky::looks says why it is not.)
                let point = Point::with(&v, (120.0 + (radius + beside) * cos, 80.0 + (radius + beside) * sin), 1000.0, WHITE);
                let with = shot(&[point.light], features.with(ALONE));
                for (x, y) in pixels(SIZE) {
                    // (The edge itself is soft.)
                    if (x as f64 + 0.5 - 120.0).hypot(y as f64 + 0.5 - 80.0) < radius + 1.5 {
                        continue;
                    }
                    let (bell, glare) = (point.bell_within(x, y, 0.0), point.glare_within(x, y, 0.0, 1.0));
                    let (least, most) = (bell.0 + comes * glare.0, bell.1 + comes * glare.1);
                    let light = with[4 * (y * SIZE.0 + x) as usize + 1] as f64;
                    let right = light > 0.998 * least - 2.0e-6 && light < 1.002 * most + 2.0e-6;
                    assert!(right, "{features:?}, {beside} pixels beside the edge: {light} instead of {least} to {most} at {x} {y}");
                    seen += u32::from(glare.0 > 0.01);
                }
            }
        }
        assert!(seen > 5000, "{features:?}: the glare is over {seen} pixels");
    }
}

/// Through the air a light is as much dimmer and redder as the model of the atmosphere says, held
/// against the reference's own way through it.
#[test]
fn e2e_lights_are_dimmed_and_reddened_by_the_air() {
    let _gpu = gpu_lock();
    let mut eng = engine(60, 40, LINEAR);
    let places = [(2.0, 70.0), (2.0, 10.0), (2.0, 1.0), (3_000.0, -1.4), (400_000.0, -18.7), (400_000.0, -19.6)];
    let most = [0.33, 0.13, 0.06, 0.02];
    // The sun is far below the horizon, behind the viewer.
    let sun_dir = -from(45.0, 0.0, 30.0, 1.0).forward();
    for (alt, up) in places {
        let camera = from(45.0, alt, up, 0.8);
        let v = View { exposure: 1000.0, ..view(camera, (60, 40), sun_dir) };
        let exact = sun_transmittance(&EARTH, camera.pos, pixel_ray(&v, 30, 20).normalize(), Quadrature::DEFAULT);
        // (So much that less than white arrives, and there is no glare. Of red, of which the most does: since that says how
        // strong a glare is, one that sends 0.4 of white in green alone has some where red has twice as much.)
        let point = Point::with(&v, (30.5, 20.5), 0.4 / exact[0], [146, 92, 42]);
        assert!(exact[0] > exact[1] && exact[1] > exact[2], "{alt} m, {up} degrees: {exact:?}");
        for tier in 0..=MAX_TIER {
            let mut shot = |lights: &[Light]| shoot(&mut eng, &v, lights, Features::ATMOSPHERE.with(ALONE), tier).at(30, 20);
            let (with, without) = (shot(&[point.light]), shot(&[]));
            for c in 0..3 {
                let arrives = (with[c] - without[c]) as f64 / (point.color[c] * point.most);
                let close = (arrives / exact[c] - 1.0).abs() < most[tier as usize];
                assert!(close, "{alt} m, {up} degrees, tier {tier}: {arrives:.2e} of the light, not {:.2e}", exact[c]);
            }
        }
        // One that is so faint that the red of it alone is more than nothing. (Near the horizon that is so.)
        let faint = Point::with(&v, (30.5, 20.5), 8.0 * unseen(LINEAR) / exact[0], WHITE);
        let [with, without] = [&[faint.light][..], &[]]
            .map(|lights| shoot(&mut eng, &v, lights, Features::ATMOSPHERE.with(ALONE), MAX_TIER).at(30, 20)[0] as f64);
        let expected = exact[0] * faint.bell(faint.at);
        assert!(((with - without) / expected - 1.0).abs() < 0.05, "{alt} m, {up} degrees: {} and not {expected}", with - without);
    }
}

/// The glare comes from what arrives. Through the air it is as much dimmer and redder as the light, below the
/// horizon there is none, and none if no more than white comes through. (The vertex program has a short formula
/// for the air. docs/parts/planets.md says how far that is off, and where it is wrong.)
///
/// How strong it is red says, of which the most comes through. (It was green while the glare was as strong as it was
/// published. Now it looks as bright as the logarithm of that, e2e::sky::looks, and with every colour by itself a red
/// light would have had a paler glare than itself. So one of them has to decide for all, and if green did, a light
/// that is more than white in red alone would have none.)
#[test]
fn e2e_the_glare_of_a_light_comes_through_the_air_as_well() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let sun_dir = -from(45.0, 0.0, 30.0, 1.0).forward();
    let most = [0.08, 0.13, 0.33];
    // From the ground, below the horizon too, and past the Earth: 42 km over its edge and behind it, from a low orbit,
    // from a high one and from as far away as the Moon.
    let past = [(400_000.0, -18.7), (400_000.0, -21.0), (2.0e7, -75.8955), (2.0e7, -76.1), (3.78e8, -89.0413), (3.78e8, -89.1)];
    for (alt, up) in [(2.0, 45.0), (2.0, 10.0), (2.0, 3.0), (2.0, -1.0)].into_iter().chain(past) {
        let camera = from(45.0, alt, up, 0.8);
        let v = View { exposure: 1000.0, ..view(camera, SIZE, sun_dir) };
        let mut shot = |lights: &[Light]| shoot(&mut eng, &v, lights, Features::ATMOSPHERE.with(ALONE), MAX_TIER);
        let dark = shot(&[]);
        let set = ray_dips_below_ellipsoid(camera.pos, camera.forward());
        let exact = if set { [0.0; 3] } else { sun_transmittance(&EARTH, camera.pos, camera.forward(), Quadrature::DEFAULT) };
        // One that is far more than white here too, one that is three times as bright as white is when it arrives, and one
        // of which less than white does.
        for bright in [1000.0, 3.0 / exact[0].max(3.0e-3), 0.8 / exact[0].max(1.0e-3)] {
            let point = Point::with(&v, (120.0, 80.0), bright, [146, 92, 42]);
            let shown = shot(&[point.light]);
            let mut seen = 0;
            for (x, y) in pixels(SIZE) {
                // (Where nothing of the light itself is left.)
                let away = (x as f64 + 0.5 - 120.0).hypot(y as f64 + 0.5 - 80.0);
                if away < 6.0 {
                    continue;
                }
                for c in 0..3 {
                    let light = (shown.at(x, y)[c] - dark.at(x, y)[c]) as f64;
                    // What it is if so much less comes through the air, or so much more. (Every colour ends where red
                    // does, and it is the glare of what is over white: of a light that is little more than that
                    // a tenth more is a larger part.)
                    let glare = |red: f64, share: f64| if set { 0.0 } else { point.color[c] * share * point.glare(away, red) };
                    let (least, greatest) = glare_between(exact, most, c, glare);
                    assert!(
                        light > least - 2.0e-5 && light < greatest + 2.0e-5,
                        "{alt} m, {up} degrees, {bright:.1} times white: {light:.5}, not {least:.5} to {greatest:.5}, at {x} {y}"
                    );
                }
                seen += u32::from(point.glare(away, exact[0]) > 0.02);
            }
            assert_eq!(seen > 100, !set && bright == 1000.0, "{alt} m, {up} degrees, {bright:.1} times white: {seen} pixels");
        }
    }
}

/// With the middle of a light its glare sets: nothing of it is over the ground any more, not in the last bit, however
/// bright the light is and wherever it is seen from. (What is said in short of the air lets some light through where
/// the way is through the ground for a short part. So a deep red spot lay on the black ground until Venus
/// was 0.8 degrees below the horizon, for minutes after it had set.)
#[test]
fn e2e_the_glare_of_a_light_sets_with_it() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let sun_dir = -from(45.0, 0.0, 30.0, 1.0).forward();
    for alt in [2.0, 100.0, 3_000.0, 400_000.0] {
        let edge = horizon(45.0, alt);
        for features in [ALONE, Features::ATMOSPHERE.with(ALONE)] {
            for below in [-0.1, 0.1, 0.2, 0.3, 0.5, 0.8] {
                let camera = from(45.0, alt, edge - below, 5.0);
                let v = View { exposure: 1000.0, ..view(camera, SIZE, sun_dir) };
                let mut shot = |light: Light| shoot(&mut eng, &v, &[light], features, 1);
                // (The same program, and the light behind the viewer.)
                let without = shot(Light { direction: -camera.forward(), light: 1.0, color: WHITE });
                for bright in [155.0, 2000.0] {
                    let with = shot(Point::with(&v, (120.0, 80.0), bright, [146, 92, 42]).light);
                    // (Of a pixel right at the edge of the Earth nobody can say on which side it is.)
                    let ground = |x: u32, y: u32| {
                        [-0.02, 0.02]
                            .iter()
                            .all(|off| ray_dips_below_ellipsoid(camera.pos, screen_ray(&v, x as f64 + 0.5, y as f64 + 0.5 + off)))
                    };
                    let over = pixels(SIZE).filter(|(x, y)| with.at(*x, *y) != without.at(*x, *y) && ground(*x, *y)).count();
                    let what = format!("{alt} m, {features:?}, {below} degrees below the horizon, {bright} times white");
                    // Above the horizon it does lie over the ground: without air, and with it if there is little of it in the way.
                    match below > 0.0 {
                        true => assert_eq!(over, 0, "{what}: pixels of the ground"),
                        false => assert!(over > 20 || (features != ALONE && alt > 2.0), "{what}: {over} pixels of the ground"),
                    }
                }
            }
        }
    }
}

/// What a display is told where a light is: the output's curve of that much light, in every format.
#[test]
fn e2e_every_output_shows_a_light_as_bright_as_it_is() {
    let _gpu = gpu_lock();
    let mut rng = Rng(9);
    for output in [SDR, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
        let step = |number: f64| if output == SDR { 255.0 * number } else { step_of_ten_bits(number) };
        let mut eng = engine(SIZE.0, SIZE.1, output);
        for most in [0.002, 0.01, 0.1, 0.5, 3.0, 40.0] {
            let v = View { exposure: NIGHT_EXPOSURE, ..in_space(&mut rng, SIZE, 45.0) };
            let place = (rng.range(20.0, 220.0), rng.range(20.0, 140.0));
            let point = Point::with(&v, place, most, [146, 92, 42]).on(output);
            let shown = shoot_encoded(&mut eng, &v, &[point.light], ALONE, 0);
            let mut seen = 0;
            for (i, p) in shown.chunks_exact(4).enumerate() {
                let (least, most) = point.in_pixel(i as u32 % SIZE.0, i as u32 / SIZE.0);
                let codes = |light: f64| {
                    let light = point.color.map(|share| share * light.max(0.0));
                    match output {
                        OutputMode::Hdr10Pq => bt709_to_bt2020(light).map(|c| pq_oetf(203.0 * c / 10_000.0)),
                        _ => light.map(|c| srgb_oetf(tonemap_aces(c))),
                    }
                };
                let (least, most) = (codes(least - 2.0e-6), codes(most + 2.0e-6));
                let word = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                for c in 0..3 {
                    let code = if output == SDR { p[c] as f64 } else { (word >> (10 * c) & 1023) as f64 };
                    let (least, most) = (step(least[c]), step(most[c]));
                    assert!(code > least - 1.0 && code < most + 1.0, "{output:?}, pixel {i}: {code} instead of {least} to {most}");
                    seen += u32::from(code > 0.0);
                }
            }
            assert!(seen > 0, "{output:?}: a light of {most} does not show");
        }
    }
}

/// By day no planet gives a pixel as much as half of the smallest step of 8 bits, in a picture of so few lines:
/// there is no draw for it, and the picture is the one without, bit for bit. By night all five show, on every
/// output, and a light of the twelfth magnitude does not. (The first was said of every picture and output. But the
/// more lines there are, the more a pixel sees of a point and the less of the sky, and in HDR Venus is
/// 0.01 cd/m^2 in the black sky up here: the next test has 720 and 1080 lines, and the limit for each output.)
#[test]
fn e2e_planets_come_out_at_night() {
    let _gpu = gpu_lock();
    let looking = |planet: &Light, pos: DVec3| {
        let up = pos.normalize();
        Camera::look_at(pos, pos + planet.direction * 1.0e9, up, 45f64.to_radians())
    };
    // 2025-01-25, 18:00: four of them stand in the evening sky of Europe, and Mercury is behind the
    // Earth.
    let time = 1_737_828_000.0;
    let sun_dir = sun_direction_ecef(time);
    let all = planets(time);
    for output in OUTPUTS {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        for planet in &all {
            // From high above the place where it is overhead: nothing is in the way, and no air.
            let camera = looking(planet, planet.direction * 7.0e6);
            let day = View { exposure: DAY_EXPOSURE, ..view(camera, SIZE, sun_dir) };
            if output == SDR {
                let with = frame(&day, &all, ALL.with(ALONE), 1, output);
                assert_eq!(with.packets().len(), 1, "{output:?}: a draw for what nobody sees");
                eng.render(&with).unwrap();
                let shown = eng.pixels().to_vec();
                assert!(shown == shoot_encoded(&mut eng, &day, &all, ALL, 1), "{output:?}: another picture by day");
            }

            let night = View { exposure: NIGHT_EXPOSURE, ..day };
            let dark = shoot_encoded(&mut eng, &night, &[], ALONE, 1);
            let lit = shoot_encoded(&mut eng, &night, std::slice::from_ref(planet), ALONE, 1);
            let size = dark.len() / (SIZE.0 * SIZE.1) as usize;
            let changed = dark.chunks_exact(size).zip(lit.chunks_exact(size)).filter(|(a, b)| a != b).count();
            // (Venus has a wide glare.)
            let point = Point::of(&night, *planet).on(output);
            let there = pixels(SIZE).filter(|(x, y)| point.in_pixel(*x, *y).1 > 0.0).count();
            assert!((9..=there).contains(&changed), "{output:?}: {changed} pixels of {there} show {planet:?}");
            let faint = |magnitude| Light { light: light_of(magnitude), ..*planet };
            let draws = |light: Light| frame(&night, &[light], ALONE, 1, output).packets().len() - 1;
            assert_eq!([4.0, 6.0, 12.0].map(|magnitude| draws(faint(magnitude))), [1, 1, 0], "{output:?}");
        }
    }
}

/// By day no eye sees a planet, but a pixel does, as a telescope does: the smaller its piece of the sky is, the
/// more a point stands out in it. In a picture of 720 lines Venus changes a few pixels of a blue sky by a step
/// or two of 255, and through a long lens it is a point in it that nobody can miss. Each pixel has as
/// much as the sky and the bell, dimmed by the air, have together.
#[test]
fn e2e_planets_by_day_are_as_faint_as_they_are() {
    let _gpu = gpu_lock();
    // 2025-02-15, 14:00: over Munich Venus is 49 degrees high, and as bright as ever.
    let time = 1_739_628_000.0;
    let (sun_dir, all) = (sun_direction_ecef(time), planets(time));
    let venus = all[1];
    for size in [(1280, 720), (1920, 1080)] {
        let [mut eng, mut linear] = [SDR, LINEAR].map(|output| engine(size.0, size.1, output));
        let mut shows = 0;
        for (alt, fov) in [(520.0, 45.0), (400_000.0, 45.0), (520.0, 5.0)] {
            let pos = geodetic_to_ecef(Geodetic::from_degrees(48.14, 11.58, alt));
            let camera = Camera::look_at(pos, pos + venus.direction * 1.0e9, pos.normalize(), f64::to_radians(fov));
            let v = view(camera, size, sun_dir);
            let what = format!("{size:?}, {alt} m, {fov} degrees");
            let point = Point::of(&v, venus).on(SDR);
            assert_eq!(frame(&v, &[venus], ALL.with(ALONE), 1, SDR).packets().len(), 2, "{what}");
            let sky = shoot(&mut linear, &v, &[], ALL, 1);
            let without = shoot_encoded(&mut eng, &v, &[], ALL, 1);
            let with = shoot_encoded(&mut eng, &v, &[venus], ALL.with(ALONE), 1);
            let air = sun_transmittance(&EARTH, pos, venus.direction, Quadrature::DEFAULT);
            let (mut changed, mut steps) = (0, 0);
            for (i, (a, b)) in with.chunks_exact(4).zip(without.chunks_exact(4)).enumerate() {
                let (x, y) = (i as u32 % size.0, i as u32 / size.0);
                let (least, most) = point.in_pixel(x, y);
                for c in 0..3 {
                    // (Tier 1 has the air within 13%.)
                    let share = point.color[c] * air[c];
                    let code = |light: f64| 255.0 * srgb_oetf(tonemap_aces(sky.at(x, y)[c] as f64 + light * share));
                    let (least, most) = (code(0.87 * least) - 0.6, code(1.13 * most) + 0.6);
                    assert!((least..=most).contains(&(a[c] as f64)), "{what}: {} instead of {least:.1} to {most:.1} at {x} {y}", a[c]);
                    steps = steps.max(a[c].abs_diff(b[c]));
                }
                changed += u32::from(a != b);
            }
            println!("{what}: {:.4} times white, {changed} pixels by up to {steps} of 255", point.most);
            if fov < 45.0 {
                assert!(steps > 50 && changed < 60, "{what}: {changed} pixels by up to {steps}");
            } else {
                assert!(steps <= 3 && changed < 20, "{what}: {changed} pixels by up to {steps}");
                shows += u32::from(changed > 0);
            }
        }
        // (Beside black, where the steps are finest, so little may round to nothing. In the blue sky it adds to
        // what is there.)
        assert!(shows > 0, "{size:?}: a draw and nothing to be seen of it");
    }
    // The limit is the same for all of them, in pictures of any size, and another one for every output.
    for output in OUTPUTS {
        let mut drawn = 0;
        for lines in [160, 360, 720, 1080, 2160] {
            for planet in &all {
                let pos = planet.direction * 7.0e6;
                let camera = Camera::look_at(pos, pos * 2.0, DVec3::Z, 45f64.to_radians());
                let v = view(camera, (lines / 2 * 3, lines), sun_dir);
                let most = Point::of(&v, *planet).most;
                let draws = frame(&v, std::slice::from_ref(planet), ALL.with(ALONE), 1, output).packets().len() - 1;
                assert_eq!(draws, usize::from(most > unseen(output)), "{output:?}, {lines} lines, {most:.2e} of white");
                drawn += draws;
            }
        }
        println!("{output:?}: {drawn} of 25 are drawn");
        assert!((5..25).contains(&drawn), "{output:?}: {drawn} of 25 are drawn");
    }
}

/// A light is drawn when some of it is in the picture, and one that has none there is not: beside every side of
/// it and beyond its corners, through long lenses and wide ones. (The question was once whether it is
/// within a circle around the picture. Through a long lens planets had draws for nothing up to 8 degrees away.)
/// What is more than white has a glare, and counts as if all of its light were more than that. (They counted as if every
/// glare were the widest that there is. Now one of a tenth of the light ends at less than half of that.)
#[test]
fn e2e_a_light_is_drawn_just_when_some_of_it_is_in_the_picture() {
    let mut rng = Rng(41);
    let (mut drawn, mut left_out) = (0, 0);
    for (n, output) in OUTPUTS.into_iter().cycle().take(4000).enumerate() {
        let mut v = in_space(&mut rng, SIZE, [0.5, 12.0, 45.0, 100.0][n / 4 % 4]);
        v.density = [1.0, 2.0, 3.3][n % 3];
        let (width, height) = (SIZE.0 as f64, SIZE.1 as f64);
        let most = 10f64.powf(rng.range(-3.0, 3.0));
        let widest = 5.2 * most.cbrt() * v.density.max(1.4) as f64;
        // Around one of the four sides, and further than the corners.
        let (along, beside) = (rng.range(-0.1, 1.1), rng.range(-1.0, 1.0) * if most > 1.0 { 1.3 * widest } else { 25.0 });
        let place = [(along * width, beside), (along * width, height + beside), (beside, along * height), (width + beside, along * height)];
        let point = Point::with(&v, place[n % 7 % 4], most, WHITE).on(output);
        let outside = |at: f64, size: f64| (-at).max(at - size).max(0.0);
        let (dx, dy, reach) = (outside(point.at.0, width), outside(point.at.1, height), point.reach());
        let furthest = if most > 1.0 { widest } else { reach };
        let draws = frame(&v, &[point.light], ALONE, 0, output).packets().len() - 1;
        let what = format!("{output:?}, {:?}, {dx:.2} and {dy:.2} pixels outside, seen for {reach:.2}", point.at);
        if dx.hypot(dy) < reach - 0.01 {
            assert_eq!(draws, 1, "{what}: it is missing");
            drawn += 1;
        } else if dx.max(dy) > furthest + 0.01 {
            assert_eq!(draws, 0, "{what}: a draw for nothing");
            left_out += 1;
        }
    }
    assert!(drawn > 1000 && left_out > 1000, "{drawn} are drawn, {left_out} are not");
}

/// What nobody sees takes no pixel, and what is seen takes those around it: a light behind the Earth, one of which the air
/// leaves too little, one beside the picture and one that is too faint, and others close to each of these limits, on
/// either side. (Behind the Earth and in thick air each drew the whole globe once more. Of all that is drawn the
/// brightest remains, so no picture showed that: straight down from 300 km up, by full Moon, one with five planets
/// on the other side of the Earth took five times as long.)
#[test]
fn e2e_a_light_that_nobody_sees_takes_no_pixel() {
    let _gpu = gpu_lock();
    let mut rng = Rng(5);
    let everything = ALL.with(ALONE);
    for (output, features) in [(LINEAR, ALONE), (LINEAR, everything), (SDR, everything), (OutputMode::Hdr10Pq, everything)] {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        let air = features.contains(Features::ATMOSPHERE);
        let mut fates = [0; 6];
        for (lat, alt, up) in
            [(0.0, 2.0, 1.0), (52.0, 9_000.0, -3.0), (-35.0, 300_000.0, -18.0), (10.0, 300_000.0, -90.0), (80.0, 2.0e7, -80.0)]
        {
            let v = view(from(lat, alt, up, 40.0), SIZE, DVec3::X);
            for point in lights_at_every_limit(&mut rng, &v, output, 144) {
                let fate = point.fate(&v, air);
                let takes = pixels_for_lights(&mut eng, &frame(&v, &[point.light], features, 1, output));
                let (at, most) = (point.at, point.most);
                let what = format!("{output:?}, {features:?}, {lat} {alt}: {takes} pixels for {most:.5} of white at {at:?}, {fate:?}");
                match fate {
                    Fate::Seen => assert!(takes > 0, "{what}"),
                    Fate::Hardly => {}
                    Fate::Faint | Fate::Beside | Fate::Dimmed | Fate::Set => assert_eq!(takes, 0, "{what}"),
                }
                assert!(takes as f64 <= point.pixels_around(), "{what}, but {:.0} are around it", point.pixels_around());
                fates[fate as usize] += 1;
            }
        }
        println!("{output:?}, {features:?}: {fates:?} are seen, faint, beside the picture, dimmed, behind the Earth, and close to that");
        // (Without air nothing is dimmed, and the pixels find out what the Earth covers.)
        assert!(fates[..3].iter().all(|n| *n > 50) && (!air || fates[3] > 3 && fates[4] > 100), "{output:?}: {fates:?}");
    }
}

/// A density below one, or that is no number, counts as one, and no density as more than the largest that
/// there may be (`View::density`). Nor is a bell ever less than 0.7 pixels of the screen wide.
#[test]
fn e2e_lights_on_a_screen_of_no_real_density_look_like_any() {
    let v = in_space(&mut Rng(15), SIZE, 40.0);
    let light = Point::with(&v, (100.0, 70.0), 10.0, WHITE).light;
    let sent = |density: f32| frame(&View { density, ..v }, &[light], ALONE, 0, LINEAR).packets()[1];
    let (none, endless) = (f32::NAN, f32::INFINITY);
    for (wrong, right) in [
        (0.99, 1.0),
        (0.0, 1.0),
        (-3.0, 1.0),
        (none, 1.0),
        (-endless, 1.0),
        (1.4, 1.0),
        (2.0 * MAX_DENSITY, MAX_DENSITY),
        (endless, MAX_DENSITY),
    ] {
        assert_eq!(sent(wrong), sent(right), "a density of {wrong}");
    }
    assert!(sent(1.0) != sent(1.5) && sent(1.5) != sent(MAX_DENSITY));
}

/// The light that a display gives off for a pixel, 1 = white.
fn light_in(output: OutputMode, pixel: &[u8], c: usize) -> f64 {
    let ten_bits = || (u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]) >> (10 * c) & 1023) as f64 / 1023.0;
    let of_srgb = |code: f64| if code <= 0.04045 { code / 12.92 } else { ((code + 0.055) / 1.055).powf(2.4) };
    match output {
        LINEAR => e2e::light_of([pixel[2 * c], pixel[2 * c + 1]]) as f64,
        SDR => of_srgb(pixel[c] as f64 / 255.0),
        OutputMode::SdrSrgb10 => of_srgb(ten_bits()),
        OutputMode::Hdr10Pq => {
            let e = ten_bits().powf(1.0 / 78.84375);
            ((e - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * e)).powf(1.0 / 0.1593017578125) * 10_000.0 / 203.0
        }
    }
}

/// But for its few pixels it changes nothing, whatever else is on, and colours that no display has
/// stay what they are in the numbers of a float target. (With points of light in the sky the Moon has a glare as well,
/// since a planet beside it that had one and it not looked the brighter of the two. That is over all of the picture. So
/// what is held against the picture of the program without the part is the one without that glare. And the light is looked
/// for in both: of two that are drawn on a pixel the brighter one remains, so the glare hides what else a light has changed.)
#[test]
fn e2e_a_light_changes_only_the_pixels_around_it() {
    let _gpu = gpu_lock();
    let world = World::with_lines();
    let ground = Features::LAND.with(Features::ICE).with(Features::RIVERS).with(Features::BORDERS);
    let mut rng = Rng(23);
    for output in OUTPUTS {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        eng.set_land(Some(&world.corners)).unwrap();
        for (n, features) in [Features::NONE, ALL, ALL.with(ground), ALL.with(ground).with(Features::DITHER)].into_iter().enumerate() {
            for (alt, up) in [(9_000.0, 8.0), (300_000.0, -8.0), (2.0e7, -55.0)] {
                let camera = Camera::from_geodetic(Geodetic::from_degrees(59.0, -142.5, alt), 0.3, f64::to_radians(up), 0.0, 0.8);
                let above = camera.pos.normalize();
                // (Deep below the horizon: at dusk the sky is brighter than any planet.)
                let sun_dir = (camera.right() - above * 0.6).normalize();
                let v = View { exposure: [1.0, 300.0, 3.0e4, NIGHT_EXPOSURE][n], ..view(camera, SIZE, sun_dir) };
                let place = (rng.range(20.0, 220.0), rng.range(8.0, 40.0));
                let point = Point::with(&v, place, 0.7, WHITE).on(output);
                let mut shot = |planets: &[Light], features, glare: bool| {
                    let mut frame = Frame::new();
                    let moon = Some(camera.pos + (camera.forward() + camera.up() * 0.2).normalize() * 384_400.0e3);
                    let scene = Scene { sky: Sky { kp: 5.0, seconds: 0.0 }, land: Some(&world.land), moon, planets, ..Scene::default() };
                    build_frame_with(&mut frame, &v, &scene, &Settings { features, tier: 1, output }).unwrap();
                    let has_ground = frame.has_ground();
                    let frame = if glare { frame } else { without_the_moons_glare(&frame) };
                    eng.render(&frame).unwrap();
                    (eng.pixels().to_vec(), has_ground)
                };
                let (without, has_ground) = shot(&[], features, true);
                let [(with, _), (dark, _)] = [true, false].map(|glare| shot(&[point.light], features.with(ALONE), glare));
                // The same program with a light that is behind the viewer, and that without the Moon's glare too.
                let behind = Light { direction: -camera.forward(), ..point.light };
                let [(empty, _), (bare, _)] = [true, false].map(|glare| shot(&[behind], features.with(ALONE), glare));
                let what = format!("{output:?}, {features:?}, {alt} m");
                assert_eq!(has_ground, features.contains(Features::LAND), "{what}");
                let size = with.len() / (SIZE.0 * SIZE.1) as usize;
                let (mut changed, mut rounded) = (0, 0);
                for (x, y) in pixels(SIZE) {
                    let [a, b, same, bare, dark] =
                        [&with, &without, &empty, &bare, &dark].map(|shot| &shot[size * (y * SIZE.0 + x) as usize..][..size]);
                    if point.in_pixel(x, y).1 > 0.0 {
                        changed += u32::from(a != same);
                        continue;
                    }
                    // To the last bit. (A step was allowed here while a pixel had its ray from the corners of the triangle
                    // that it was in, and so a slightly different one in that of a light.)
                    assert_eq!(a, same, "{what}: pixel {x} {y} is another one");
                    assert_eq!(dark, bare, "{what}: pixel {x} {y} is another one without the glare of the Moon");
                    // (The program without the part is another one, and whoever compiles it may round in another way.
                    // This said that no pixel gives off 5e-5 more, which is less than a step where it is bright.)
                    let steps = codes(output, bare).into_iter().zip(codes(output, b)).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
                    assert!(steps <= 1.0, "{what}: pixel {x} {y} is another one, by {steps} steps");
                    rounded += u32::from(bare != b);
                }
                println!("{what}: {changed} pixels show it, {rounded} are rounded in another way");
                assert!((4..=60).contains(&changed), "{what}: {changed} pixels show it");
            }
        }
    }
}

/// What the driver hears of a frame with planets: of one program for the globe and for all of them,
/// in which of all that is drawn on a pixel the brightest remains. Without them it hears of no
/// blending.
#[test]
fn e2e_planets_that_are_off_or_nowhere_are_not_there() {
    let _gpu = gpu_lock();
    let v = View { exposure: NIGHT_EXPOSURE, ..view(from(40.0, 100.0, 30.0, 40.0), SIZE, -DVec3::Z) };
    let ahead = Light { direction: v.camera.forward(), light: light_of(-2.0), color: WHITE };
    let most = format!("blendEnable: {VK_TRUE}, srcColorBlendFactor: {VK_BLEND_FACTOR_ONE}, ");
    let (max, whole) = (format!("colorBlendOp: {VK_BLEND_OP_MAX}, "), "colorWriteMask: 15 }");
    for output in OUTPUTS {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        for features in [Features::NONE, ALL.with(Features::DITHER)] {
            let what = format!("{features:?}, {output:?}");
            let sent = |frame: &Frame| {
                let packet = frame.packets()[0];
                (packet.key, packet.push[..packet.push_len as usize].to_vec())
            };
            let without = frame(&v, &[], features, 2, output);
            assert_eq!(sent(&without).1.len(), 80);
            assert!(!draws_points(&without.packets()[0].key));
            for (lights, features) in [(&[ahead][..], features), (&[], features.with(ALONE))] {
                let frame = frame(&v, lights, features, 2, output);
                assert_eq!((frame.packets().len(), sent(&frame)), (1, sent(&without)), "{what}: {lights:?}");
            }
            let with = frame(&v, &[ahead, ahead], features.with(ALONE), 2, output);
            let [globe, one, other] = with.packets() else { panic!("{what}: {} draws", with.packets().len()) };
            assert!(globe.key == one.key && one.key == other.key && draws_points(&globe.key), "{what}: another program");
            assert_eq!((&globe.push[..80], &globe.push[80..128]), (&sent(&without).1[..], &[0; 48][..]), "{what}");
            assert_eq!([globe, one, other].map(|p| (p.push_len, p.vertex_count)), [(128, 3); 3], "{what}");
            assert_eq!(globe.push[..112], one.push[..112], "{what}: the light has a globe of its own");

            let mut told = |frame: &Frame| {
                let journal = journal::record();
                let stats = eng.render(frame).unwrap();
                let lines = journal.take();
                let made: Vec<String> = lines.into_iter().filter(|line| line.contains("vkCreateGraphicsPipelines")).collect();
                assert_eq!((stats.pipelines_created as usize, made.len()), (1, 1), "{what}");
                (stats, made.concat())
            };
            let ((plain, one), (stats, other)) = (told(&without), told(&with));
            assert!(one.contains(&format!("blendEnable: {VK_FALSE}, ")) && !one.contains(&most), "{what}: {one}");
            assert!(other.contains(&most) && other.contains(&max) && other.contains(whole), "{what}: {other}");
            assert_eq!((plain.draw_calls, plain.vertices, plain.push_constant_bytes, plain.pipeline_binds), (1, 3, 80, 1), "{what}");
            assert_eq!((stats.draw_calls, stats.vertices, stats.push_constant_bytes, stats.pipeline_binds), (3, 9, 384, 1), "{what}");
        }
    }
}

/// Whoever turns around, and has planets in the picture or not, waits for no program and makes
/// nobody ask for memory. There is a draw for each that is in it.
#[test]
fn e2e_planets_come_into_the_picture_without_a_hitch() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    let mut frame = Frame::new();
    // (An aurora that comes into view is another program, with planets or without.)
    let settings = Settings { features: ALL.without(Features::AURORA).with(ALONE), tier: 1, output: SDR };
    // All of them, and Venus alone. On that evening Mars stands opposite to the sun, with Mercury beside it: so
    // whoever turns around never has all of them behind him, and with Venus alone he has.
    for given in [0..5, 1..2] {
        let (mut draws, mut behind) = ([0; 6], 0);
        for n in 0..60 {
            let time = 1_737_828_000.0 + n as f64;
            let camera = Camera::from_geodetic(Geodetic::from_degrees(40.0, 0.0, 100.0), n as f64 * 0.105, 0.5, 0.0, 1.0);
            let v = View { exposure: NIGHT_EXPOSURE, ..view(camera, SIZE, sun_direction_ecef(time)) };
            let scope = AllocScope::begin();
            let all = &planets(time)[given.clone()];
            build_frame_with(&mut frame, &v, &Scene { planets: all, ..Scene::default() }, &settings).unwrap();
            let s = eng.render(&frame).unwrap();
            // (Without the Moon there are 80 bytes for the globe. All of them have the same 128.)
            let seen = frame.packets().len() as u32 - 1;
            assert_eq!((s.passes, s.draw_calls, s.vertices, s.pipeline_binds), (1, 1 + seen, 3 + 3 * seen, 1), "frame {n}");
            assert_eq!((s.push_constant_bytes, s.upload_bytes), (128 * (1 + seen), 0), "frame {n}");
            if n > 0 || given.len() == 1 {
                assert_eq!((s.pipelines_created, s.heap_allocs, scope.allocs()), (0, 0, 0), "frame {n}");
            }
            // What is in the picture is drawn, and what is beside it no further than its light reaches, which is
            // less than 6 pixels, and with the widest glare 66 of an ordinary screen. What is further away than
            // that is not.
            let within = |far: f64| {
                let inside = |light: &&Light| {
                    let place = project(&v, camera.pos + light.direction * 1.0e12);
                    place.is_some_and(|(x, y)| x > -far && y > -far && x < SIZE.0 as f64 + far && y < SIZE.1 as f64 + far)
                };
                all.iter().filter(inside).count() as u32
            };
            let (least, most) = (within(0.0), within(1.4 * 66.0 + 0.1));
            assert!((least..=most).contains(&seen), "frame {n}: {least} to {most} in the picture, {seen} drawn");
            draws[seen as usize] += 1;
            behind += u32::from(all.iter().all(|light| light.direction.dot(camera.forward()) < 0.0));
        }
        assert!(draws[0] > 5 && draws[1] > 5, "{draws:?} frames with so many of them");
        assert_eq!(behind > 10, given.len() == 1, "{behind} frames with all of them behind the viewer");
    }
}

/// There is room for some, and whoever gives more hears so. What is no light at all is none.
#[test]
fn e2e_too_many_lights_or_no_real_ones_do_no_harm() {
    let _gpu = gpu_lock();
    let mut rng = Rng(31);
    let v = View { exposure: NIGHT_EXPOSURE, ..in_space(&mut rng, SIZE, 60.0) };
    let ahead = v.camera.forward();
    let light = Light { direction: ahead, light: light_of(0.0), color: WHITE };
    let many = [light; MAX_PACKETS];
    let mut frame = Frame::new();
    let settings = Settings { features: ALONE, tier: 0, output: LINEAR };
    let build = |frame: &mut Frame, planets: &[Light]| build_frame_with(frame, &v, &Scene { planets, ..Scene::default() }, &settings);
    assert_eq!(build(&mut frame, &many[1..]), Ok(()));
    assert_eq!(frame.packets().len(), MAX_PACKETS);
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    eng.render(&frame).unwrap();
    assert_eq!(build(&mut frame, &many), Err(FrameFull));

    let dark = shoot(&mut eng, &v, &[], ALONE, 0).rgba;
    let sizes = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, f64::MIN_POSITIVE, -1.0, 0.0];
    for (n, size) in sizes.into_iter().enumerate() {
        for light in [Light { light: size, ..light }, Light { direction: ahead * size, ..light }] {
            for exposure in [f32::NAN, f32::INFINITY, 0.0, 1.0, f32::MAX] {
                for fov_y in [v.camera.fov_y, 0.0, f64::NAN, 1.0e-9, PI] {
                    let mut other = View { exposure, ..v };
                    other.camera.fov_y = fov_y;
                    let _ = build_frame_with(&mut frame, &other, &Scene { planets: &[light], ..Scene::default() }, &settings);
                    eng.render(&frame).expect("a picture of nonsense");
                }
            }
            let shot = shoot(&mut eng, &v, &[light], ALONE, 0);
            // Endlessly much light is as much as there can be, and it is where it should be.
            let endless = light.light == f64::INFINITY || light.light == f64::MAX;
            assert!(shot.rgba.iter().flatten().all(|c| c.is_finite()), "nonsense {n}");
            assert_eq!(shot.rgba != dark, endless, "nonsense {n}: {light:?}");
        }
    }
}

/// Where a device cannot blend there can be no planets, and nothing else that shines through. A
/// picture of such a format is as good as one that it cannot draw into at all.
#[test]
fn e2e_a_format_in_which_the_brightest_cannot_remain_is_refused() {
    let _gpu = gpu_lock();
    let lib = e2e::vulkan_library();
    let start = |output| Engine::new(&EngineConfig::offscreen(64, 64, output, lib.as_deref())).err();
    assert_eq!([start(SDR), start(LINEAR)], [None, None]);
    let _reports = change_reports(|report| {
        if let Report::Format(VK_FORMAT_R16G16B16A16_SFLOAT, about) = report {
            about.optimalTilingFeatures &= !VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BLEND_BIT;
        }
    });
    assert_eq!([start(SDR), start(LINEAR)], [None, Some(GpuError::UnsupportedFormat(VK_FORMAT_R16G16B16A16_SFLOAT))]);
}
