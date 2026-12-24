//! Stars in the picture (docs/parts/stars.md): that each stands where a sky turned in `f64` has it, with
//! all of its light, what hides them, when they come out, and what they cost. The stars are made up,
//! but for one that the Moon went over at published times.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, MAX_DENSITY, OutputMode, Sky, View};
use atlas_geo::stars::{MAX_STARS, Stars, to_ecef};
use atlas_geo::{Geodetic, geodetic_to_ecef, moon::moon_ecef, planets::planets, sun::sun_direction_ecef};
use atlas_globe::look::{DAY_EXPOSURE, NIGHT_EXPOSURE};
use atlas_globe::points::Light;
use atlas_math::{DQuat, DVec3};
use atlas_measure::{AllocScope, heap_tracking_active};
use e2e::land::World;
use e2e::reference::{pixel_ray, project, ray_dips_below_ellipsoid, screen_ray};
use e2e::sky::{
    Fate, Heaven, Point, from, in_space, light_for_white, light_of, lights_at_every_limit, pixel_size, pixels, pixels_for_lights, stars_of,
    unseen, view,
};
use e2e::{Rng, SUN, Shot, engine, gpu_lock};
use std::f64::consts::PI;

const LINEAR: OutputMode = OutputMode::LinearHdr;
const SDR: OutputMode = OutputMode::SdrSrgb;
const OUTPUTS: [OutputMode; 4] = [LINEAR, SDR, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq];
const SIZE: (u32, u32) = (240, 160);
/// The part alone, and all that a picture without data can have.
const ALONE: Features = Features::STARS;
const ALL: Features = Features::ALL.with(Features::SUN).with(Features::MOON).with(Features::PLANETS).with(Features::AURORA);
/// A tenth of the light that nobody sees any more, where white is 1.
const LITTLE: f64 = 2.0e-6;
/// 2000 January 1, 12h, and a year, in seconds.
const J2000: f64 = 946_728_000.0;
const YEAR: f64 = 365.25 * 86_400.0;

fn frame(view: &View, stars: Option<(&Stars, DQuat)>, planets: &[Light], features: Features, output: OutputMode) -> Frame {
    let mut frame = Frame::new();
    let scene = Scene { stars, planets, sky: Sky { kp: 5.0, seconds: 0.0 }, ..Scene::default() };
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output }).expect("frame");
    frame
}

/// A picture as numbers.
fn shoot(engine: &mut Engine, frame: &Frame) -> Shot {
    let stats = engine.render(frame).expect("render");
    let (width, height) = engine.size();
    let half = |p: &[u8], c: usize| e2e::light_of([p[2 * c], p[2 * c + 1]]);
    let rgba = engine.pixels().chunks_exact(8).map(|p| [half(p, 0), half(p, 1), half(p, 2), half(p, 3)]).collect();
    Shot { width, height, rgba, stats }
}

/// The same as it goes to a display.
fn shoot_encoded(engine: &mut Engine, frame: &Frame) -> Vec<u8> {
    engine.render(frame).expect("render");
    engine.pixels().to_vec()
}

/// Lights at any place of this part of the picture, from such that nobody sees to those with so much in
/// their middle. Their directions are in ECEF.
fn lights_in(rng: &mut Rng, view: &View, (from, to): ((f64, f64), (f64, f64)), most: f64, count: usize) -> Vec<Light> {
    let light = |_| {
        let place = (rng.range(from.0, to.0), rng.range(from.1, to.1));
        let color = [0; 3].map(|_| rng.range(20.0, 255.9) as u8);
        Point::with(view, place, 10f64.powf(rng.range(-4.5, most.log10())), color).light
    };
    (0..count).map(light).collect()
}

/// Lights anywhere in the sky, as bright as stars are.
fn lights_anywhere(rng: &mut Rng, count: usize) -> Vec<Light> {
    let light = |_| Light {
        direction: rng.direction(),
        // (Four times as many of each magnitude more, and none fainter than the seventh.)
        light: light_of(7.0 + 1.66 * rng.range(1.0e-5, 1.0).log10()),
        color: [0; 3].map(|_| rng.range(50.0, 200.0) as u8),
    };
    (0..count).map(light).collect()
}

/// What the engine is given of these, by the sky of that time.
fn by_the_sky(lights: &[Light], heaven: &Heaven) -> Stars {
    stars_of(&lights.iter().map(|light| Light { direction: heaven.from_ecef(light.direction), ..*light }).collect::<Vec<_>>())
}

/// The least and the most of each colour that every pixel may have of these lights. Of all that shine on
/// it the brightest remains. Their places are known to so many pixels. `earth` is where the camera is, if
/// the Earth may be in the way: it hides a light pixel by pixel, and its glare when the light has set.
fn expected(view: &View, lights: &[Light], output: OutputMode, off: f64, earth: Option<DVec3>) -> Vec<[(f64, f64); 3]> {
    let sets = |ray: DVec3| earth.is_some_and(|pos| ray_dips_below_ellipsoid(pos, ray));
    let ground: Vec<bool> = pixels((view.width, view.height)).map(|(x, y)| sets(pixel_ray(view, x, y))).collect();
    let mut all = vec![[(0.0f64, 0.0f64); 3]; ground.len()];
    for light in lights.iter().filter(|light| light.direction.dot(view.camera.forward()) > 0.05) {
        let point = Point::of(view, *light).on(output);
        let reach = point.reach() + off + 1.0;
        if reach.is_nan() {
            continue;
        }
        let range = |at: f64, end: u32| (at - reach).max(0.0) as u32..((at + reach).max(0.0) as u32 + 1).min(end);
        let [across, down] = [range(point.at.0, view.width), range(point.at.1, view.height)];
        if across.is_empty() || down.is_empty() {
            continue;
        }
        // (Within a twentieth of a pixel from the edge of the Earth the glare may be there or not.)
        let around = (0..9).map(|n| (point.at.0 + (n % 3 - 1) as f64 * 0.05, point.at.1 + (n / 3 - 1) as f64 * 0.05));
        let set = around.filter(|(x, y)| sets(screen_ray(view, *x, *y))).count();
        let (surely, perhaps) = (f64::from(set == 0), f64::from(set < 9));
        for y in down {
            for x in across.clone() {
                let pixel = (y * view.width + x) as usize;
                let bell = if ground[pixel] { (0.0, 0.0) } else { point.bell_within(x, y, off) };
                let glare = point.glare_within(x, y, off, 1.0);
                for (there, share) in all[pixel].iter_mut().zip(point.color) {
                    *there = (there.0.max(share * (bell.0 + surely * glare.0)), there.1.max(share * (bell.1 + perhaps * glare.1)));
                }
            }
        }
    }
    all
}

/// Through any lens, on any display, in any year between 1950 and 2050, and however bright the sun is said to be of
/// whose light theirs is a part, every pixel has the light of the stars that are there by the reference's own sky, and
/// nothing else.
#[test]
fn e2e_stars_stand_in_their_places_with_all_their_light() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(2000);
    let looks = [
        (0.5, 1.0, 25.0),
        (3.0, 3.25, -50.0),
        (10.0, 1.0, 50.0),
        (45.0, 1.0, 0.0),
        (45.0, 1.5, 26.0),
        (70.0, MAX_DENSITY, -25.0),
        (110.0, 1.0, 40.0),
        (110.0, 2.0, 10.0),
    ];
    for (n, (fov, density, years)) in looks.into_iter().enumerate() {
        let what = format!("{fov} degrees, density {density}, {years} years");
        let mut v = in_space(&mut rng, SIZE, fov);
        (v.density, v.exposure, v.sun_illuminance) = (density, NIGHT_EXPOSURE, (0.5 + 0.25 * n as f32) * SUN);
        let unix = J2000 + years * YEAR + rng.range(0.0, 86_400.0);
        let beside = 12.0 * density as f64;
        let whole = ((-beside, -beside), (SIZE.0 as f64 + beside, SIZE.1 as f64 + beside));
        let mut lights = lights_in(&mut rng, &v, whole, 1000.0, 400);
        lights.extend(lights_anywhere(&mut rng, 2000));
        // (Through the longest of these lenses one sees fainter ones than a list may have.)
        lights.iter_mut().for_each(|light| light.light = light.light.max(1.0e-17));
        let stars = by_the_sky(&lights, &Heaven::at(unix));
        eng.set_stars(Some(&stars)).unwrap();
        let shot = shoot(&mut eng, &frame(&v, Some((&stars, to_ecef(unix))), &[], ALONE, LINEAR));

        // (The turn is known to 0.12 seconds of arc, and `f32` does the rest: docs/parts/stars.md.)
        let off = (0.25f64 / 3600.0).to_radians() / pixel_size(&v);
        let mut lit = 0;
        for ((x, y), there) in pixels(SIZE).zip(expected(&v, &lights, LINEAR, off, None)) {
            for (c, (least, most)) in there.into_iter().enumerate() {
                let light = shot.at(x, y)[c] as f64;
                let right = light > 0.998 * least - LITTLE && light < 1.002 * most + LITTLE;
                assert!(right, "{what}: {light} instead of {least} to {most} at {x} {y}");
                lit += u32::from(light > 0.0);
            }
        }
        assert!(lit > 5000, "{what}: {lit} numbers of the picture have light");

        // One draw for the globe and one for all that are bright enough: no less than are in the picture, and
        // few that are not worth it.
        let there = |light: &&Light| light.direction.dot(v.camera.forward()) > 0.05;
        let shown = lights.iter().filter(there).map(|light| Point::of(&v, *light).most).filter(|most| *most > unseen(LINEAR)).count();
        let drawn = (shot.stats.vertices as usize - 3) / 3;
        assert_eq!((shot.stats.draw_calls, shot.stats.vertices % 3, shot.stats.pipeline_binds), (2, 0, 1), "{what}");
        assert!((shown.min(200)..=stars.count()).contains(&drawn), "{what}: {drawn} are drawn");
    }
}

/// The Earth covers them, pixel by pixel, seen from the ground and from space, and none of those that are
/// half behind it is missing. Their glare is in the eye: it lies over the ground too, until they set.
#[test]
fn e2e_stars_set_behind_the_edge_of_the_earth() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(11);
    for (lat, alt) in [(0.0, 2.0), (52.0, 3_000.0), (-35.0, 400_000.0), (80.0, 2.0e7)] {
        for (fov, density) in [(3.0, 1.0), (60.0, 1.0), (60.0, 4.0)] {
            let looking = |up: f64| from(lat, alt, up, fov);
            let pos = looking(0.0).pos;
            // The horizon: how far a ray may go down without meeting the ground.
            let (mut above, mut below) = (0.0f64, -90.0f64);
            while above - below > 1.0e-6 {
                let middle = 0.5 * (above + below);
                let ground = ray_dips_below_ellipsoid(pos, looking(middle).forward());
                (above, below) = if ground { (above, middle) } else { (middle, below) };
            }
            let camera = looking(above);
            let v = View { density, ..view(camera, SIZE, -camera.forward()) };
            // (Seen from space the Earth is round, and there is sky beside it.)
            let mut lights = lights_in(&mut rng, &v, ((0.0, 60.0), (240.0, 100.0)), 30.0, 500);
            lights.extend(lights_in(&mut rng, &v, ((0.0, 0.0), (240.0, 160.0)), 1000.0, 10));
            let unix = J2000 + rng.range(0.0, 26.0) * YEAR;
            let stars = by_the_sky(&lights, &Heaven::at(unix));
            eng.set_stars(Some(&stars)).unwrap();
            let without = shoot(&mut eng, &frame(&v, None, &[], Features::NONE, LINEAR));
            let shot = shoot(&mut eng, &frame(&v, Some((&stars, to_ecef(unix))), &[], ALONE, LINEAR));
            let off = (0.25f64 / 3600.0).to_radians() / pixel_size(&v);
            let (mut shine, mut hidden, mut glares) = (0, 0, 0);
            let [there, everywhere] = [Some(pos), None].map(|earth| expected(&v, &lights, LINEAR, off, earth));
            for (((x, y), there), without_earth) in pixels(SIZE).zip(there).zip(everywhere) {
                let ground = ray_dips_below_ellipsoid(pos, pixel_ray(&v, x, y));
                let (least, most) = there[1];
                let light = (shot.at(x, y)[1] - without.at(x, y)[1]) as f64;
                // (What is on a lit ground loses its last bits.)
                let right = light > 0.998 * least - 1.0e-3 && light < 1.002 * most + 1.0e-3;
                assert!(right, "{lat} {alt} {fov}: {light} instead of {least} to {most} at {x} {y}, ground: {ground}");
                shine += u32::from(!ground && least > 0.01);
                glares += u32::from(ground && least > 0.01);
                hidden += u32::from(ground && without_earth[1].0 > 2.0 * most + 0.01);
            }
            let what = format!("{lat} {alt} {fov}: {shine} pixels with a star, {hidden} without the one behind, {glares} with glare");
            assert!(shine > 300 && hidden > 300 && glares > 30, "{what}");
        }
    }
}

/// On 2017 March 5 the Moon went over Aldebaran. Four towns, and when the star went and came back
/// there, in minutes after midnight (UT), from <https://earthsky.org/sky-archive/waxing-moon-near-the-bright-star-aldebaran/>.
const COVERED: [(&str, [f64; 3], [f64; 2]); 4] = [
    ("New York", [40.7128, -74.0060, 10.0], [250.0, 271.0]),
    ("St. Louis", [38.6270, -90.1994, 140.0], [232.0, 282.0]),
    ("Denver", [39.7392, -104.9903, 1609.0], [213.0, 273.0]),
    ("Seattle", [47.6062, -122.3321, 50.0], [201.0, 230.0]),
];

/// The Moon covers a star when it was published to, seen from where it was published for: its place, the
/// viewer's, the turn of the sky and that of the Earth all have to fit for that.
#[test]
fn e2e_the_moon_covers_a_star_when_it_did() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let midnight = 1_488_672_000.0;
    // Aldebaran in the year 2000, and its motion (<https://en.wikipedia.org/wiki/Aldebaran>).
    let years = (midnight - J2000) / YEAR;
    let north = 16.0 + 30.0 / 60.0 + (33.4885 - 0.188_94 * years) / 3600.0;
    let east = 15.0 * (4.0 + 35.0 / 60.0 + 55.239_07 / 3600.0) + 0.063_45 * years / 3600.0 / north.to_radians().cos();
    let [(sin_a, cos_a), (sin_d, cos_d)] = [east, north].map(|degrees| degrees.to_radians().sin_cos());
    let direction = DVec3::new(cos_d * cos_a, cos_d * sin_a, sin_d);
    let stars = stars_of(&[Light { direction, light: light_of(0.86), color: [146, 92, 42] }]);
    eng.set_stars(Some(&stars)).unwrap();
    for (town, [lat, lon, height], [goes, comes]) in COVERED {
        let mut seen = |minutes: f64| {
            let unix = midnight + 60.0 * minutes;
            let pos = geodetic_to_ecef(Geodetic::from_degrees(lat, lon, height));
            // (Some light of a star is still seen beside the Moon while it is up to four pixels behind its edge. Three
            // minutes after it went in Seattle it is 18 seconds of arc behind it, and a pixel has 2.25 here.)
            let camera = Camera::look_at(pos, pos + to_ecef(unix).rotate(direction) * 1.0e9, pos.normalize(), 0.1f64.to_radians());
            let v = View { exposure: 3000.0, ..view(camera, SIZE, sun_direction_ecef(unix)) };
            let mut shot = |stars| {
                let mut frame = Frame::new();
                let features = Features::MOON.with(ALONE);
                let scene = Scene { moon: Some(moon_ecef(unix)), stars, ..Scene::default() };
                build_frame_with(&mut frame, &v, &scene, &Settings { features, tier: 0, output: LINEAR }).unwrap();
                shoot(&mut eng, &frame).rgba
            };
            // (Without it: half a day later in the sky, where it is behind the viewer. With stars on the Moon has a glare, and
            // that is no light of the star.)
            let (with, without) = (shot(Some((&stars, to_ecef(unix)))), shot(Some((&stars, to_ecef(unix + 43_200.0)))));
            // (But for so little that nobody sees it. A star is up to 2,000 times white here, and in 32 bits the parts of
            // a pixel that the Moon covers add up to 6e-8 less than all of it.)
            let changed = |(a, b): &(&[f32; 4], &[f32; 4])| (0..3).any(|c| (a[c] - b[c]).abs() > 1.0e-3 * b[c].abs() + 1.0e-4);
            with.iter().zip(&without).filter(changed).count()
        };
        // Two minutes and more before and after it. (They are published to the minute, and at New York the star
        // only just goes behind.)
        for (minutes, visible) in
            [(goes - 2.0, true), (goes + 3.0, false), (0.5 * (goes + comes), false), (comes - 2.0, false), (comes + 3.0, true)]
        {
            let pixels = seen(minutes);
            assert_eq!(pixels > 5, visible, "{town}, {minutes} minutes after midnight: {pixels} pixels show it");
        }
    }
}

/// By day nobody sees a star, and none is drawn: the picture is the one without, bit for bit. At night
/// they are there, and the more light the eye gathers the more of them.
#[test]
fn e2e_stars_come_out_at_night() {
    let _gpu = gpu_lock();
    let mut rng = Rng(1572);
    let lights = lights_anywhere(&mut rng, 3000);
    let stars = stars_of(&lights);
    let turn = to_ecef(1_737_828_000.0);
    for output in OUTPUTS {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        eng.set_stars(Some(&stars)).unwrap();
        for alt in [100.0, 400_000.0, 3.0e7] {
            let day = View { exposure: DAY_EXPOSURE, ..view(from(40.0, alt, 20.0, 45.0), SIZE, from(20.0, 0.0, 90.0, 1.0).forward()) };
            let mut drawn = Vec::new();
            for exposure in [DAY_EXPOSURE, 30.0, 1.0e3, 3.0e4, NIGHT_EXPOSURE] {
                let v = View { exposure, ..day };
                let with = frame(&v, Some((&stars, turn)), &[], ALL.with(ALONE), output);
                drawn.push(with.packets().get(1).map_or(0, |packet| packet.vertex_count / 3));
                if drawn == [0] {
                    let without = shoot_encoded(&mut eng, &frame(&v, None, &[], ALL, output));
                    assert!(shoot_encoded(&mut eng, &with) == without, "{output:?}: another picture by day");
                }
            }
            assert!(drawn[0] == 0 && drawn.is_sorted() && drawn[4] == 3000, "{output:?}, {alt} m: {drawn:?} stars are drawn");
            assert!(drawn[2] > 0 && drawn[2] < 1000, "{output:?}, {alt} m: {drawn:?} stars are drawn");
            // At night there are some in the picture.
            let night = View { exposure: NIGHT_EXPOSURE, sun_dir: -day.sun_dir, ..day };
            let dark = shoot_encoded(&mut eng, &frame(&night, None, &[], ALONE, output));
            let lit = shoot_encoded(&mut eng, &frame(&night, Some((&stars, turn)), &[], ALONE, output));
            let size = dark.len() / (SIZE.0 * SIZE.1) as usize;
            let changed = dark.chunks_exact(size).zip(lit.chunks_exact(size)).filter(|(a, b)| a != b).count();
            assert!((100..10_000).contains(&changed), "{output:?}, {alt} m: {changed} pixels show stars");
        }
    }
}

/// How many are drawn is what the faintest that shows says: with one a little brighter than that there is
/// one more, and with one a little fainter there is not.
#[test]
fn e2e_no_more_stars_are_drawn_than_can_be_seen() {
    let _gpu = gpu_lock();
    let mut rng = Rng(77);
    for (fov, density, exposure) in [(45.0, 1.0, NIGHT_EXPOSURE), (100.0, 2.0, 3000.0), (5.0, 1.0, 40.0), (20.0, MAX_DENSITY, 1.0e5)] {
        let v = View { density, exposure, ..in_space(&mut rng, SIZE, fov) };
        // As much as nobody sees any more, right in the corner of the picture.
        let corner = screen_ray(&v, 0.0, 0.0).normalize();
        let least = unseen(LINEAR) * light_for_white(&v, corner);
        let lights: Vec<Light> =
            [100.0, 10.0, 1.1, 0.95, 0.1].map(|part| Light { direction: rng.direction(), light: part * least, color: [100; 3] }).into();
        let stars = stars_of(&lights);
        let frame = frame(&v, Some((&stars, DQuat::IDENTITY)), &[], ALONE, LINEAR);
        assert_eq!(frame.packets().len(), 2, "{fov} degrees");
        let drawn = frame.packets()[1].vertex_count / 3;
        assert!((3..=4).contains(&drawn), "{fov} degrees: {drawn} of 5");
        let faint = stars_of(&lights[4..]);
        let without = self::frame(&v, Some((&faint, DQuat::IDENTITY)), &[], ALONE, LINEAR);
        assert_eq!(without.packets().len(), 1, "{fov} degrees: a draw for nothing");
    }
}

/// But for the pixels around them they change nothing, whatever else is in the picture.
#[test]
fn e2e_stars_change_only_the_pixels_around_them() {
    let _gpu = gpu_lock();
    let world = World::with_lines();
    let ground = Features::LAND.with(Features::ICE).with(Features::RIVERS).with(Features::BORDERS);
    let mut rng = Rng(29);
    for output in OUTPUTS {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        eng.set_land(Some(&world.corners)).unwrap();
        for (n, features) in [Features::NONE, ALL, ALL.with(ground), ALL.with(ground).with(Features::DITHER)].into_iter().enumerate() {
            for (alt, up) in [(9_000.0, 8.0), (300_000.0, -8.0), (2.0e7, -55.0)] {
                let camera = Camera::from_geodetic(Geodetic::from_degrees(59.0, -142.5, alt), 0.3, f64::to_radians(up), 0.0, 0.8);
                let above = camera.pos.normalize();
                // (Deep below the horizon: at dusk the sky is brighter than any star.)
                let sun_dir = (camera.right() - above * 0.6).normalize();
                let v = View { exposure: [1.0, 300.0, 3.0e4, NIGHT_EXPOSURE][n], ..view(camera, SIZE, sun_dir) };
                let moon = camera.pos + (camera.forward() + camera.up() * 0.2).normalize() * 384_400.0e3;
                let mut lights = lights_in(&mut rng, &v, ((0.0, 0.0), (240.0, 95.0)), 1.0, 120);
                lights.push(Point::with(&v, (rng.range(180.0, 230.0), rng.range(8.0, 40.0)), 100.0, [100; 3]).light);
                let unix = 1_737_828_000.0 + rng.range(0.0, YEAR);
                let stars = by_the_sky(&lights, &Heaven::at(unix));
                eng.set_stars(Some(&stars)).unwrap();
                let mut shot = |stars, features| {
                    let mut frame = Frame::new();
                    let scene =
                        Scene { sky: Sky { kp: 5.0, seconds: 0.0 }, land: Some(&world.land), moon: Some(moon), stars, ..Scene::default() };
                    build_frame_with(&mut frame, &v, &scene, &Settings { features, tier: 1, output }).unwrap();
                    (shoot_encoded(&mut eng, &frame), frame.has_ground())
                };
                let (with, has_ground) = shot(Some((&stars, to_ecef(unix))), features.with(ALONE));
                // The same with all of them behind the viewer. (So it is the same program, and the last bits are the same.
                // That the picture without the part is this one but for those, the test for planets says.)
                let turned = DQuat::from_axis_angle(camera.up(), PI).mul(to_ecef(unix));
                let (without, _) = shot(Some((&stars, turned)), features.with(ALONE));
                let what = format!("{output:?}, {features:?}, {alt} m");
                assert_eq!(has_ground, features.contains(Features::LAND), "{what}");
                let size = with.len() / (SIZE.0 * SIZE.1) as usize;
                let (mut changed, mut elsewhere) = (0, 0);
                for (i, there) in expected(&v, &lights, output, 0.05, None).into_iter().enumerate() {
                    let [a, b] = [&with, &without].map(|shot| &shot[size * i..][..size]);
                    if there.iter().any(|(_, most)| *most > 0.0) {
                        changed += u32::from(a != b);
                    } else {
                        // (To the last bit, also where the wide triangle of a glare has the edge of the Earth in it.)
                        assert_eq!(a, b, "{what}: pixel {} {} is another one", i as u32 % SIZE.0, i as u32 / SIZE.0);
                        elsewhere += 1;
                    }
                }
                // (The glare of the brightest one alone reaches 33 pixels far.)
                assert!(changed >= 40 && elsewhere > 25_000, "{what}: {changed} pixels show them, and {elsewhere} must not");
            }
        }
    }
}

/// What nobody sees takes no pixel, and what is seen takes those around it, as for planets (planets.rs has each
/// light alone): behind the Earth, in thick air, beside the picture and behind the viewer.
#[test]
fn e2e_stars_that_nobody_sees_take_no_pixel() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    let mut rng = Rng(8);
    let heaven = Heaven::at(J2000);
    for (alt, up) in [(2.0, 1.0), (9_000.0, -3.0), (300_000.0, -18.0), (300_000.0, -90.0), (2.0e7, -80.0)] {
        let v = view(from(35.0, alt, up, 40.0), SIZE, DVec3::X);
        let points = lights_at_every_limit(&mut rng, &v, SDR, 200);
        let mut takes = |lights: &[Light]| {
            let stars = by_the_sky(lights, &heaven);
            eng.set_stars(Some(&stars)).unwrap();
            let frame = frame(&v, Some((&stars, to_ecef(J2000))), &[], ALL.with(ALONE), SDR);
            assert_eq!(frame.packets().len(), 2, "one draw for all of them");
            pixels_for_lights(&mut eng, &frame)
        };
        let nobody = |point: &&Point| matches!(point.fate(&v, true), Fate::Faint | Fate::Beside | Fate::Dimmed | Fate::Set);
        let mut unseen: Vec<Light> = points.iter().filter(nobody).map(|point| point.light).collect();
        let count = unseen.len();
        // As many where nobody looks: right beside the viewer, behind him, and straight behind him, where one would be
        // in the middle of the picture if somebody took behind for ahead.
        for n in 0..count {
            let (behind, aside) = [(0.0, 1.0), (rng.range(0.5, 1.0), 1.0), (1.0, 2.0e-4)][n % 3];
            let beside = v.camera.right() * rng.range(-aside, aside) + v.camera.up() * rng.range(-aside, aside);
            unseen.push(Light { direction: (beside - v.camera.forward() * behind).normalize(), ..unseen[n] });
        }
        let what = format!("{alt} m, {up} degrees up");
        assert!(count > 40, "{what}: {count} that nobody sees");
        assert_eq!(takes(&unseen), 0, "{what}: pixels for {count} that nobody sees, and as many beside the viewer and behind him");
        let all: Vec<Light> = points.iter().map(|point| point.light).collect();
        let (all, most) = (takes(&all), points.iter().map(Point::pixels_around).sum::<f64>());
        println!("{what}: {all} pixels, {most:.0} are around them");
        // (Straight down there is the Earth and no sky.)
        assert_eq!(all > 0, up > -90.0, "{what}: {all} pixels");
        assert!(all as f64 <= most, "{what}: {all} pixels, but {most:.0} are around them");
    }
}

/// Stars and planets in one picture: of each pixel the brighter remains, and there is one draw more for
/// all the stars.
#[test]
fn e2e_stars_and_planets_do_not_cut_each_other() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(1604);
    for density in [1.0, 2.0] {
        let v = View { density, exposure: NIGHT_EXPOSURE, ..in_space(&mut rng, SIZE, 45.0) };
        let lights = lights_in(&mut rng, &v, ((100.0, 60.0), (140.0, 100.0)), 1000.0, 60);
        let planets = lights_in(&mut rng, &v, ((100.0, 60.0), (140.0, 100.0)), 1000.0, 9);
        let stars = by_the_sky(&lights, &Heaven::at(J2000));
        eng.set_stars(Some(&stars)).unwrap();
        let turn = to_ecef(J2000);
        let features = ALONE.with(Features::PLANETS);
        let without = frame(&v, None, &planets, features, LINEAR).packets().len() as u32;
        // (With the same program for all three, so that the last bits are the same: once the stars are behind the viewer.
        // A sky without any has another program for the corners of triangles.)
        let behind = DQuat::from_axis_angle(v.camera.up(), PI).mul(turn);
        let mut shot = |turn, planets: &[Light]| shoot(&mut eng, &frame(&v, Some((&stars, turn)), planets, features, LINEAR));
        let [both, stars, planets] = [shot(turn, &planets), shot(turn, &[]), shot(behind, &planets)];
        let mut mixed = 0;
        for (x, y) in pixels(SIZE) {
            let (a, b) = (stars.at(x, y), planets.at(x, y));
            let brighter: [f32; 3] = core::array::from_fn(|c| a[c].max(b[c]));
            assert_eq!(both.at(x, y)[..3], brighter, "at {x} {y}");
            mixed += u32::from(a[1] > 0.0 && b[1] > 0.0);
        }
        assert!(mixed > 20, "{mixed} pixels have both");
        let shown = both.stats.draw_calls - 1;
        assert_eq!((stars.stats.draw_calls, planets.stats.draw_calls, without), (2, shown + 1, shown), "{shown} draws for lights");
        assert_eq!(both.stats.vertices, stars.stats.vertices + 3 * (shown - 1));
    }
}

/// Whoever turns around at night waits for no program, and nobody asks for memory. All that the CPU
/// sends for the stars are 128 bytes, of which 16 are how the sky is turned.
#[test]
fn e2e_stars_turn_without_a_hitch() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    let stars = stars_of(&lights_anywhere(&mut Rng(9110), 9000));
    eng.set_stars(Some(&stars)).unwrap();
    let mut memory = eng.gpu_stats();
    let mut frame = Frame::new();
    // (An aurora that comes into view is another program, with stars or without.)
    let settings = Settings { features: ALL.without(Features::AURORA).with(ALONE), tier: 1, output: SDR };
    for n in 0..40 {
        let time = 1_737_828_000.0 + 40.0 * n as f64;
        let camera = Camera::from_geodetic(Geodetic::from_degrees(40.0, 0.0, 100.0), n as f64 * 0.157, 0.5, 0.0, 1.0);
        // (From dusk on.)
        let v = View { exposure: NIGHT_EXPOSURE * n as f32 / 39.0, ..view(camera, SIZE, sun_direction_ecef(time)) };
        let scope = AllocScope::begin();
        let all = planets(time);
        let scene = Scene { planets: &all, stars: Some((&stars, to_ecef(time))), ..Scene::default() };
        build_frame_with(&mut frame, &v, &scene, &settings).unwrap();
        let s = eng.render(&frame).unwrap();
        let [draws, count] = [frame.packets().len() as u32, frame.packets().last().unwrap().vertex_count / 3];
        let with_stars = u32::from(n > 0);
        assert_eq!((s.passes, s.draw_calls, s.pipeline_binds, s.upload_bytes), (1, draws, 1, 0), "frame {n}");
        assert_eq!(s.vertices, 3 * (draws - with_stars) + with_stars * 3 * count, "frame {n}");
        assert_eq!(s.push_constant_bytes, 128 * draws, "frame {n}");
        assert_eq!(count > 1, n > 0, "frame {n}: {count} stars");
        if n > 0 {
            assert_eq!((s.pipelines_created, s.heap_allocs, scope.allocs()), (0, 0, 0), "frame {n}");
        } else {
            // The first picture has none, and makes the program for all that follow.
            assert_eq!(s.pipelines_created, 1);
            memory.live_objects += 1;
        }
        assert_eq!(eng.gpu_stats(), memory, "frame {n}");
    }
}

/// As many as there may be, all of them in one picture, and none is missing or in another one's place.
#[test]
fn e2e_a_picture_has_as_many_stars_as_there_may_be() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(65_536);
    let v = View { exposure: NIGHT_EXPOSURE, ..in_space(&mut rng, SIZE, 60.0) };
    // The faintest is the only one in the right half of the picture, so that nothing outshines it. (And
    // none is more than white: the glare of so many would take this driver minutes. No file may have
    // so much light in one place.)
    let mut lights: Vec<Light> = lights_in(&mut rng, &v, ((-10.0, 0.0), (110.0, 160.0)), 1.0, MAX_STARS - 1);
    lights.iter_mut().for_each(|light| light.light = light.light.max(2.0 * light_of(7.0)));
    lights.push(Light { light: light_of(7.0), ..Point::with(&v, (180.3, 77.7), 1.0, [100; 3]).light });
    let stars = by_the_sky(&lights, &Heaven::at(J2000));
    eng.set_stars(Some(&stars)).unwrap();
    let shot = shoot(&mut eng, &frame(&v, Some((&stars, to_ecef(J2000))), &[], ALONE, LINEAR));
    assert_eq!((shot.stats.draw_calls, shot.stats.vertices as usize), (2, 3 + 3 * MAX_STARS));
    let right_half = |(x, _): &(u32, u32)| *x >= 120;
    let last = Point::of(&v, lights[MAX_STARS - 1]);
    for (x, y) in pixels(SIZE).filter(right_half) {
        let (least, most) = last.in_pixel(x, y);
        let light = shot.at(x, y)[1] as f64;
        assert!(light > 0.998 * least - LITTLE && light < 1.002 * most + LITTLE, "{light} instead of {least} to {most} at {x} {y}");
    }
    let full = pixels(SIZE).filter(|(x, _)| *x < 100).all(|(x, y)| shot.at(x, y)[1] > 0.0);
    assert!(full, "each covers a dozen pixels, there is nearly one for every pixel, and some have none");
}

/// A sky that is turned by what is no number has no stars, and nobody comes to harm. No view does any,
/// either.
#[test]
fn e2e_a_sky_of_nonsense_does_no_harm() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(31);
    let v = View { exposure: NIGHT_EXPOSURE, ..in_space(&mut rng, SIZE, 60.0) };
    let stars = stars_of(&lights_anywhere(&mut rng, 500));
    eng.set_stars(Some(&stars)).unwrap();
    let dark = shoot(&mut eng, &frame(&v, None, &[], ALONE, LINEAR)).rgba;
    for wrong in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for turn in [DQuat { x: wrong, ..DQuat::IDENTITY }, DQuat { y: wrong, ..DQuat::IDENTITY }, DQuat { z: wrong, ..DQuat::IDENTITY }] {
            assert_eq!(frame(&v, Some((&stars, turn)), &[], ALONE, LINEAR).packets().len(), 1);
        }
        assert_eq!(frame(&v, Some((&stars, to_ecef(wrong))), &[], ALONE, LINEAR).packets().len(), 1, "at {wrong}");
    }
    let turns = [DQuat::IDENTITY, DQuat { w: 0.0, ..DQuat::IDENTITY }, DQuat { x: 1.0e30, ..DQuat::IDENTITY }, to_ecef(1.0e18)];
    for (n, turn) in turns.into_iter().enumerate() {
        for exposure in [f32::NAN, f32::INFINITY, 0.0, 1.0, f32::MAX] {
            for fov_y in [v.camera.fov_y, 0.0, f64::NAN, 1.0e-9, PI] {
                for density in [1.0, 0.0, f32::NAN, f32::INFINITY] {
                    let mut other = View { exposure, density, ..v };
                    other.camera.fov_y = fov_y;
                    let mut frame = Frame::new();
                    let scene = Scene { stars: Some((&stars, turn)), ..Scene::default() };
                    let settings = Settings { features: ALONE, tier: 0, output: LINEAR };
                    let _ = build_frame_with(&mut frame, &other, &scene, &settings);
                    eng.render(&frame).unwrap_or_else(|e| panic!("{e}: a picture of nonsense, {n} {exposure} {fov_y} {density}"));
                }
            }
        }
    }
    let shot = shoot(&mut eng, &frame(&v, Some((&stars, DQuat::IDENTITY)), &[], ALONE, LINEAR)).rgba;
    assert!(shot != dark && shot.iter().flatten().all(|c| c.is_finite()), "after all that");
}

/// The place of the picture in which a star is, by its own way through the camera.
#[test]
fn e2e_a_star_moves_over_the_picture_as_the_sky_does() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    // Over a day, from one place on the ground that looks to the pole: it goes round once, and four minutes
    // before the day is over it is back.
    let v = View { exposure: NIGHT_EXPOSURE, ..view(from(50.0, 100.0, 50.0, 30.0), SIZE, -DVec3::Z) };
    let [(sin, cos)] = [80f64.to_radians()].map(f64::sin_cos);
    let star = Light { direction: DVec3::new(cos, 0.0, sin), light: light_of(1.0), color: [100; 3] };
    let stars = stars_of(&[star]);
    eng.set_stars(Some(&stars)).unwrap();
    let mut middle = |unix: f64| {
        let shot = shoot(&mut eng, &frame(&v, Some((&stars, to_ecef(unix))), &[], ALONE, LINEAR));
        let mut sum = [0.0; 3];
        for (x, y) in pixels(SIZE) {
            let light = shot.at(x, y)[1] as f64;
            sum = [sum[0] + light, sum[1] + light * (x as f64 + 0.5), sum[2] + light * (y as f64 + 0.5)];
        }
        assert!(sum[0] > 0.0, "not in the picture");
        (sum[1] / sum[0], sum[2] / sum[0])
    };
    let begin = J2000 + 25.0 * YEAR;
    let pole = project(&v, v.camera.pos + DVec3::Z * 1.0e12).unwrap();
    let first = middle(begin);
    let mut turned = 0.0;
    let mut before = first;
    for hour in 1..=24 {
        let now = middle(begin + hour as f64 / 24.0 * 86_164.090_5);
        let [a, b] = [before, now].map(|(x, y)| (x - pole.0, y - pole.1));
        // To the left above the pole: against the clock.
        let angle = (a.0 * b.1 - a.1 * b.0).atan2(a.0 * b.0 + a.1 * b.1);
        assert!((-0.31..-0.22).contains(&angle), "{angle} in hour {hour}");
        (turned, before) = (turned + angle, now);
    }
    assert!((turned + 2.0 * PI).abs() < 0.02 && (first.0 - before.0).hypot(first.1 - before.1) < 0.15, "{turned}, {first:?}, {before:?}");
}
