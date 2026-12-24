//! The glare of the Moon (docs/parts/moon.md): what of its light is more than white scatters in the eye, and lies over
//! all that is in the picture. Judged by the glare that was published for the eye, from every place that the sun lights,
//! in `f64`. And by what it is there for: the Moon keeps its phase, and no planet outshines it.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::planets::{Light, planets};
use atlas_geo::{Geodetic, moon::moon_ecef, sun::sun_direction_ecef};
use atlas_globe::draws_points;
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_math::DVec3;
use e2e::atmosphere_reference::{EARTH, Quadrature, sun_transmittance};
use e2e::reference::{project, ray_dips_below_ellipsoid, screen_ray, tonemap_aces};
use e2e::sky::{Point, bell_width, from, glare_between, glare_of, light_of, looks, pixel_size, pixels, view, without_the_moons_glare};
use e2e::{Rng, engine, gpu_lock};
use std::f64::consts::PI;

const LINEAR: OutputMode = OutputMode::LinearHdr;
const SDR: OutputMode = OutputMode::SdrSrgb;
const SIZE: (u32, u32) = (240, 160);
/// Mean radius of the Moon, and how far away it is in the mean, metres.
const RADIUS: f64 = 1_737_400.0;
const FAR: f64 = 384_400.0e3;
/// The glare comes with the points of light in the sky.
const PARTS: Features = Features::MOON.with(Features::PLANETS);

/// The Moon in a picture, as far as its glare goes.
struct Glare {
    /// The places on its lit side (in pixels), and how much light each has over white (in pixels of white).
    places: Vec<((f64, f64), f64)>,
    /// How many times as bright as white it is where sun and viewer stand equally high.
    bright: f64,
    /// All of its light in one place (likewise), without what is less than white, and how far from there its glare is as
    /// bright as it gets.
    middle: (f64, f64),
    all: f64,
    flat: f64,
    /// How wide the bell of a point is.
    wide: f64,
}

/// Any two directions across this one, and across each other.
fn across(axis: DVec3) -> [DVec3; 2] {
    let one = axis.cross(if axis.x.abs() < 0.8 { DVec3::X } else { DVec3::Z }).normalize();
    [one, axis.cross(one)]
}

impl Glare {
    fn of(view: &View, moon: DVec3) -> Self {
        Self::with_shown(view, moon, 60, |_| true)
    }

    /// Only of the places that somebody sees from there: what is in the way hides the others. So many of them are side by side.
    fn with_shown(view: &View, moon: DVec3, side: u32, seen: impl Fn(DVec3) -> bool) -> Self {
        let way = moon - view.camera.pos;
        let (towards, sine) = (way.normalize(), RADIUS / way.length());
        let full = -towards.dot(view.sun_dir);
        let phase = full.clamp(-1.0, 1.0).acos().to_degrees();
        // Magnitudes (Allen, *Astrophysical Quantities*).
        let light = light_of(-12.73 + 0.026 * phase + 4.0e-9 * phase.powi(4)) * (FAR / way.length()).powi(2);
        // Its ground is as bright as 2 s / (s + v) says for the heights of sun and viewer over it (Lommel and Seeliger).
        let [right, up] = across(towards);
        let (mut ground, mut sum) = (Vec::new(), 0.0);
        for (i, j) in pixels((side, side)) {
            let [x, y] = [i, j].map(|n| (n as f64 + 0.5) / side as f64 * 2.0 - 1.0);
            let eye = (1.0 - x * x - y * y).max(0.0).sqrt();
            let sun = (right * x + up * y - towards * eye).dot(view.sun_dir);
            if eye > 0.0 && sun > 0.0 {
                let share = 2.0 * sun / (sun + eye);
                ground.push((towards + (right * x + up * y) * sine, share));
                sum += share;
            }
        }
        // So much light is one pixel of white, looked at so far from the middle of the picture.
        let ahead = |direction: DVec3| direction.normalize().dot(view.camera.forward());
        let white = |direction: DVec3| pixel_size(view).powi(2) * ahead(direction).powi(3) / (view.sun_illuminance * view.exposure) as f64;
        let place = |direction: DVec3| project(view, view.camera.pos + direction * 1.0e12).expect("ahead");
        let cell = (2.0 * sine / side as f64).powi(2);
        let level = cell / (view.sun_illuminance * view.exposure) as f64; // the light of white there
        let over = |share: f64| (share / sum * light - level).max(0.0);
        let shown = ground.iter().filter(|(direction, _)| seen(*direction));
        let places = shown.map(|(direction, share)| (place(*direction), over(*share) / white(*direction))).collect();
        // What the document says: 0.8 times the sine of half the phase angle, in radii, is the middle of the light beside that
        // of the disc.
        let of_a_ball = sum * 4.0 / (PI * (side * side) as f64);
        let bright = light / (PI * sine * sine * of_a_ball) * (view.sun_illuminance * view.exposure) as f64;
        let middle = towards + (view.sun_dir + towards * full) * (0.4 * sine / (0.5 * phase).to_radians().cos());
        Self {
            places,
            bright,
            middle: place(middle),
            all: light * (1.0 - 1.0 / bright).max(0.0) / white(middle),
            flat: 0.5 * sine / pixel_size(view),
            wide: bell_width(view),
        }
    }

    /// How bright the glare looks at a place of the picture: that of all places together.
    fn exact(&self, (x, y): (f64, f64)) -> f64 {
        looks(self.places.iter().map(|((at, down), light)| glare_of(*light, self.wide, (x - at).hypot(y - down))).sum())
    }

    /// The same as the engine has it, from one place, if so much of its light comes through the air.
    fn expected(&self, place: (f64, f64), comes: f64) -> f64 {
        looks(self.strong(place, comes))
    }

    /// How strong that is, whatever it looks like.
    fn strong(&self, (x, y): (f64, f64), comes: f64) -> f64 {
        let whole = self.all / (1.0 - 1.0 / self.bright);
        let light = if self.all > 0.0 { whole * (comes - 1.0 / self.bright) } else { 0.0 };
        glare_of(light, self.wide, (x - self.middle.0).hypot(y - self.middle.1).max(self.flat))
    }
}

/// Far out, with the Earth behind the viewer: the Moon at a place of the picture (in pixels), as if it stood in the middle so
/// many pixels in radius, and lit at this phase angle (degrees) from any side.
fn in_space(rng: &mut Rng, (x, y): (f64, f64), radius: f64, phase: f64) -> (View, DVec3) {
    let out = rng.direction();
    let fov = 2.0 * (0.5 * SIZE.1 as f64 * RADIUS / FAR / radius).atan();
    let camera = Camera::look_at(out * 2.0e7, out * 4.0e7 + rng.direction() * 5.0e6, across(out)[0], fov);
    let mut view = view(camera, SIZE, DVec3::X);
    let towards = screen_ray(&view, x, y).normalize();
    let ([one, other], side) = (across(towards), rng.range(-PI, PI));
    let (sin, cos) = phase.to_radians().sin_cos();
    view.sun_dir = towards * -cos + (one * side.cos() + other * side.sin()) * sin;
    (view, camera.pos + towards * FAR)
}

fn frame(view: &View, moon: DVec3, planets: &[Light], features: Features, output: OutputMode) -> Frame {
    // (Somewhere there has to be a point of light. This one is behind the viewer.)
    let nowhere = [Light { direction: -view.camera.forward(), light: 1.0, color: [100; 3] }];
    let planets = if planets.is_empty() { &nowhere } else { planets };
    let mut frame = Frame::new();
    let scene = Scene { moon: Some(moon), planets, ..Scene::default() };
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output }).expect("frame");
    frame
}

/// Red, green and blue of every pixel, as numbers.
fn numbers(engine: &mut Engine, frame: &Frame) -> Vec<[f64; 3]> {
    engine.render(frame).expect("render");
    let half = |p: &[u8], c: usize| e2e::light_of([p[2 * c], p[2 * c + 1]]) as f64;
    engine.pixels().chunks_exact(8).map(|p| [half(p, 0), half(p, 1), half(p, 2)]).collect()
}

/// What the glare adds to every pixel of a picture, and what there is without it.
fn glare_in(engine: &mut Engine, view: &View, moon: DVec3, features: Features) -> (Vec<[f64; 3]>, Vec<[f64; 3]>) {
    let with = frame(view, moon, &[], features, LINEAR);
    let without = numbers(engine, &without_the_moons_glare(&with));
    let with = numbers(engine, &with);
    (with.iter().zip(&without).map(|(a, b)| [0, 1, 2].map(|c| a[c] - b[c])).collect(), without)
}

fn at((x, y): (f64, f64)) -> Option<usize> {
    let inside = x >= 0.0 && y >= 0.0 && x < SIZE.0 as f64 && y < SIZE.1 as f64;
    inside.then_some(y as usize * SIZE.0 as usize + x as usize)
}

/// Every place that the sun lights has its glare. The engine has all of it from one place, the middle of the light, and as bright
/// as half a radius from there wherever it is closer: held against the sum over 2,800 places. For a Moon of 1.5 to 60 pixels in
/// radius, at any phase, wherever it is in the picture or beside it, on any screen.
#[test]
fn e2e_the_moon_has_the_glare_of_all_its_light() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(11);
    for (radius, most, mean) in [(1.5, 0.001, 0.0002), (6.0, 0.004, 0.0005), (20.0, 0.017, 0.0025), (60.0, 0.042, 0.007)] {
        let (mut worst, mut squares, mut judged, mut brightest) = (0.0f64, 0.0, 0, 0.0f64);
        for (n, phase) in [0.5, 35.0, 60.0, 90.0, 115.0, 140.0, 155.0].into_iter().cycle().take(21).enumerate() {
            let place = (rng.range(-15.0, 255.0), rng.range(-15.0, 175.0));
            let (mut v, moon) = in_space(&mut rng, place, radius, phase);
            (v.density, v.exposure) = ([1.0, 2.0, 3.25][n / 7], 10f64.powf(rng.range(2.5, 6.0)) as f32);
            let glare = Glare::of(&v, moon);
            let (shown, without) = glare_in(&mut eng, &v, moon, PARTS);
            let what = format!("{radius} pixels, {phase} degrees, density {}, exposure {}, at {place:?}", v.density, v.exposure);
            for _ in 0..80 {
                let (x, y) = (rng.range(0.0, SIZE.0 as f64).floor() + 0.5, rng.range(0.0, SIZE.1 as f64).floor() + 0.5);
                let i = at((x, y)).expect("inside");
                // (On its lit side it is lost in what a half float leaves out.)
                if without[i][1] > 0.1 {
                    continue;
                }
                let light = shown[i][1];
                assert!(shown[i].iter().all(|c| (c - light).abs() < 3.0e-4), "{what}: coloured {:?} at {x} {y}", shown[i]);
                let expected = glare.expected((x, y), 1.0);
                assert!((light - expected).abs() < 4.0e-4, "{what}: {light:.4}, not {expected:.4}, at {x} {y}");
                let off = (light - glare.exact((x, y))).abs();
                (worst, squares, judged, brightest) = (worst.max(off), squares + off * off, judged + 1, brightest.max(light));
            }
        }
        let rms = (squares / judged as f64).sqrt();
        println!("{radius} pixels: {judged} pixels up to {brightest:.3}, off by {worst:.4} at most, {rms:.4} rms");
        assert!(worst < most && rms < mean, "{radius} pixels: off by {worst:.4} at most, {rms:.4} rms");
        assert!(judged > 1000 && brightest > 0.05, "{radius} pixels: {judged} judged, up to {brightest:.3}");
    }
}

/// A Moon that fills the picture, or is larger than it. In an eye its glare is brightest right beside the edge that the sun lights, and
/// goes along with that. The engine's comes from one place, and there it is furthest from what it should be, always too dark,
/// and the more so the larger the Moon is and the thinner its crescent. This is a known flaw (docs/parts/moon.md), and this says how large
/// it is: around the edge, from the sun's side a third of the way around, and from one pixel outside of it on.
#[test]
fn e2e_the_glare_beside_a_large_moon_is_too_dark_by_no_more_than_is_said() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(23);
    for (radius, most) in
        [(6.0, [0.006, 0.0085, 0.0085]), (60.0, [0.029, 0.038, 0.046]), (280.0, [0.045, 0.057, 0.071]), (560.0, [0.053, 0.066, 0.081])]
    {
        for (phase, most) in [0.5, 90.0, 150.0].into_iter().zip(most) {
            let mut worst = (0.0f64, 0.0);
            for around in [0.0f64, 30.0, 60.0, 75.0, 90.0, 120.0] {
                // The edge is in the middle of the picture there. The sun is to the right of the Moon, so its place is found by
                // turning that around the axis of view.
                let (sin, cos) = around.to_radians().sin_cos();
                let (mut v, moon) = in_space(&mut rng, (120.5 - (radius + 1.0) * cos, 80.5 + (radius + 1.0) * sin), radius, phase);
                let towards = (moon - v.camera.pos).normalize();
                let right = (v.camera.right() - towards * v.camera.right().dot(towards)).normalize();
                v.sun_dir = towards * -phase.to_radians().cos() + right * phase.to_radians().sin();
                v.exposure = NIGHT_EXPOSURE;
                let exact = Glare::with_shown(&v, moon, (1.4 * radius) as u32 / 2 * 2 + 60, |_| true);
                let (shown, without) = glare_in(&mut eng, &v, moon, PARTS);
                for off in [0.0, 0.02 * radius, 0.05 * radius, 0.1 * radius] {
                    let place = ((120.5 + off * cos).floor() + 0.5, (80.5 - off * sin).floor() + 0.5);
                    let Some(i) = at(place) else { continue };
                    if without[i][1] > 0.1 {
                        continue; // (that is still the disc)
                    }
                    let (light, exact) = (shown[i][1], exact.exact(place));
                    if (light - exact).abs() > worst.0.abs() {
                        worst = (light - exact, around);
                    }
                }
            }
            println!("{radius} pixels, {phase} degrees: {:+.4} of white, {} degrees around the edge", worst.0, worst.1);
            assert!(worst.0.abs() < most, "{radius} pixels, {phase} degrees: off by {:.4}, and not {most}", worst.0);
            assert!(worst.0.abs() > 0.5 * most, "{radius} pixels, {phase} degrees: off by {:.4} only, and the document says more", worst.0);
        }
    }
}

/// Through a very wide lens the Moon passes beside the viewer while it is still so near to the picture that its glare might reach it.
/// There is as much as there should be, and no flash. Behind the viewer there is none. (Exactly beside him rounding decides which
/// of the two it is.)
#[test]
fn e2e_the_moon_passes_beside_the_viewer_without_a_flash() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let camera = Camera::look_at(DVec3::X * 2.0e7, DVec3::X * 4.0e7, DVec3::Z, 150f64.to_radians());
    let mut lit = 0;
    for hundredths in (8600..9000).step_by(10).chain(8991..9000).chain([9001, 9002, 9010]) {
        let (sin, cos) = (0.01 * hundredths as f64).to_radians().sin_cos();
        let towards = camera.forward() * cos + camera.right() * sin;
        // A full one, to eyes that are used to its light.
        let v = View { exposure: 2.1e5, ..view(camera, SIZE, -towards) };
        let moon = camera.pos + towards * FAR;
        let (shown, _) = glare_in(&mut eng, &v, moon, PARTS);
        // The place in the picture that is nearest to it.
        let light = shown[at((239.5, 80.5)).expect("inside")][1];
        // (All of its light in one place, as the engine has it: a part of the disc may be beside the viewer already.)
        let expected = if cos > 0.0 { Glare::with_shown(&v, moon, 60, |_| false).expected((239.5, 80.5), 1.0) } else { 0.0 };
        assert!((light - expected).abs() < 1.0e-3, "{hundredths} hundredths of a degree beside the middle: {light:.4}, not {expected:.4}");
        lit += u32::from(light > 0.01);
    }
    assert!(lit > 3, "{lit} times with a glare: this proves nothing");
}

/// What the law is there for (docs/parts/planets.md, "What is too bright for a screen"). At every exposure the part of the
/// Moon that the sun lights gives off at least three times as much light as the rest. And no planet's glare is brighter than the
/// Moon's, as far from the middle of its light as that is from its own, wherever that is not the Moon itself. In `f64` for every
/// third night of a year, and in pictures.
///
/// (With the glare as strong as it was published only the second can be had: a Moon that is lit by 39% is a white ball then, of
/// 57 pixels around its disc of 6. And with none around the Moon Jupiter was the larger and the brighter of the two.)
#[test]
fn e2e_the_moon_keeps_its_phase_and_outshines_every_planet() {
    let _gpu = gpu_lock();
    // From white on, in steps of a third of a power of ten.
    let exposures = |white: f64| (0..19).map(move |n| white * 10f64.powf(n as f64 / 3.0)).filter(|e| *e <= NIGHT_EXPOSURE as f64 * 1.001);

    // The phase. The dark side has the light of the Earth, never more than a twentieth of white, and the glare.
    let mut rng = Rng(3);
    let mut eng = engine(SIZE.0, SIZE.1, SDR);
    let decoded = |code: u8| {
        let c = code as f64 / 255.0;
        if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let mut least = [f64::MAX; 2];
    for (radius, phase) in [(6.0, 60.0), (6.0, 100.0), (40.0, 60.0), (40.0, 100.0), (40.0, 150.0), (70.0, 90.0)] {
        let (mut v, moon) = in_space(&mut rng, (120.0, 80.0), radius, phase);
        let towards = v.camera.forward();
        // Along the line through both sides, from the dark edge to the bright one.
        let side = (v.sun_dir - towards * v.sun_dir.dot(towards)).normalize();
        let places = |from: f64, to: f64| {
            let place = |n: u32| towards + side * (RADIUS / FAR * (from + (to - from) * n as f64 / 7.0));
            (0..8).map(move |n| project(&v, v.camera.pos + place(n) * 1.0e12).expect("ahead")).collect::<Vec<_>>()
        };
        let terminator = -phase.to_radians().cos();
        let soft = 1.5 / radius;
        let (dark, lit) = (places(-1.0 + soft, terminator - soft), places(terminator + 0.4 * (1.0 - terminator), 1.0 - soft));
        // (Fainter than white too: then there is no glare.)
        for exposure in (0..=18).map(|n| 10f64.powf(n as f64 / 3.0)) {
            v.exposure = exposure as f32;
            let glare = Glare::of(&v, moon);
            let what = format!("{radius} pixels, {phase} degrees, exposure {exposure:.0}, {:.2} times white", glare.bright);
            if glare.bright < 0.02 {
                continue; // nobody can tell it from the sky
            }
            let by_the_law = dark.iter().map(|place| tonemap_aces(0.05 + glare.expected(*place, 1.0))).fold(0.0, f64::max);
            // (The least that is bright there: towards the night it fades.)
            let ratio = tonemap_aces(0.7 * glare.bright) / by_the_law;
            least[0] = least[0].min(if glare.bright > 0.2 { ratio } else { f64::MAX });
            eng.render(&frame(&v, moon, &[], PARTS, SDR)).expect("render");
            let light = |place: &(f64, f64)| decoded(eng.pixels()[4 * at(*place).expect("inside") + 1]);
            let mean = |places: &[(f64, f64)]| places.iter().map(light).sum::<f64>() / places.len() as f64;
            let (dark, lit) = (dark.iter().map(light).fold(0.0, f64::max), mean(&lit));
            assert!(lit > 3.0 * dark, "{what}: the lit part gives off {lit:.3}, and the dark one {dark:.3}");
            least[1] = least[1].min(lit / dark.max(1.0e-3));
        }
    }
    println!(
        "the lit part of the Moon has at least {:.2} times the light of the dark one by the law, and {:.2} in pictures",
        least[0], least[1]
    );
    assert!(least[0] > 3.0, "by the law {least:?}");

    // The planets, first by the numbers. The viewer looks straight at each, through lenses from wide to long.
    let mut nights = 0;
    for day in (0..366).step_by(3) {
        let time = 1_767_225_600.0 + 86_400.0 * day as f64;
        let pos = geodetic(-23.84, 96.55, 420_000.0);
        let (moon, sun_dir) = (moon_ecef(time), sun_direction_ecef(time));
        let phase = (moon - pos).normalize().dot(-sun_dir).acos().to_degrees();
        // (Beyond that its crescent has no more light than Venus.)
        if phase > 160.0 {
            continue;
        }
        nights += 1;
        let look = |towards: DVec3, fov: f64, exposure: f64| {
            let up = across(towards)[0];
            let camera = Camera::look_at(pos, pos + towards * 1.0e9, up, fov.to_radians());
            View { exposure: exposure as f32, ..view(camera, (1920, 1080), sun_dir) }
        };
        for fov in [90.0, 45.0, 20.0, 3.0] {
            // (Where it is hardly over white it has hardly a glare, and a planet that is a point may have one.)
            let white = 1.0 / Glare::of(&look((moon - pos).normalize(), fov, 1.0), moon).bright;
            for exposure in exposures(3.0 * white).step_by(3) {
                let v = look((moon - pos).normalize(), fov, exposure);
                let glare = Glare::of(&v, moon);
                let radius = RADIUS / (moon - pos).length() / pixel_size(&v);
                for light in planets(time) {
                    let planet = Point::of(&look(light.direction, fov, exposure), light);
                    for far in [0.0, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0] {
                        // (Closer to the middle is its disc, and no glare is as bright as that.)
                        if far < radius {
                            continue;
                        }
                        let (moon, planet) = (glare.expected((glare.middle.0 + far, glare.middle.1), 1.0), planet.glare(far, 1.0));
                        assert!(
                            planet <= moon + 1.0e-9,
                            "day {day}, {phase:.0} degrees, a lens of {fov}, exposure {exposure:.0}, {far} pixels away: {planet:.4} and the Moon {moon:.4}"
                        );
                    }
                }
            }
        }
    }
    assert!(nights > 100, "{nights} nights");

    // And one evening in pictures: 420 km up, on 2026 November 2 at 18:00 UTC. Jupiter stands 2 degrees beside the Moon.
    let time = 1_793_642_400.0;
    let pos = geodetic(-23.84, 96.55, 420_000.0);
    let jupiter = planets(time)[3];
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut seen = 0;
    for exposure in [1.0e4, 1.0e5, 1.0e6] {
        let towards = (moon_ecef(time) - pos).normalize();
        assert!((1.5..2.5).contains(&towards.dot(jupiter.direction).acos().to_degrees()));
        let camera = Camera::look_at(pos, pos + (towards + jupiter.direction) * 1.0e9, pos.normalize(), 8f64.to_radians());
        let v = View { exposure, ..view(camera, SIZE, sun_direction_ecef(time)) };
        let (of_the_moon, without) = glare_in(&mut eng, &v, moon_ecef(time), PARTS);
        let with_jupiter = numbers(&mut eng, &without_the_moons_glare(&frame(&v, moon_ecef(time), &[jupiter], PARTS, LINEAR)));
        let (middle, planet) = (Glare::of(&v, moon_ecef(time)).middle, Point::of(&v, jupiter));
        // Away from each other, from where the disc of the Moon ends.
        let along = ((planet.at.0 - middle.0).signum(), (planet.at.1 - middle.1).signum());
        for far in 8..40 {
            let step = |(x, y): (f64, f64), way: f64| at((x + way * along.0 * far as f64, y + way * along.1 * far as f64)).expect("inside");
            let (there, here) = (step(middle, -1.0), step(planet.at, 1.0));
            let (moon, planet) = (of_the_moon[there][1], with_jupiter[here][1] - without[here][1]);
            assert!(planet <= moon + 1.0e-4, "exposure {exposure}, {far} steps away: Jupiter {planet:.4} and the Moon {moon:.4}");
            seen += u32::from(planet > 0.002);
        }
    }
    assert!(seen > 10, "Jupiter's glare is in {seen} pixels");
}

fn geodetic(lat: f64, lon: f64, alt: f64) -> DVec3 {
    atlas_geo::geodetic_to_ecef(Geodetic::from_degrees(lat, lon, alt))
}

/// It sets with what the sun lights of the Moon: it is that of as much of its light as stands above the horizon. The engine takes
/// the light to be spread evenly up and down from its middle as far as the disc goes, and for phases of up to 110 degrees that
/// is within 0.11 of it. It lies over the ground until then. And when all that is lit is behind the Earth there is none, not in the last
/// bit, with air and without, at any phase, whatever of the dark part is still there. Far from the edge of the Earth all of
/// it is there, wherever the viewer is.
#[test]
fn e2e_the_glare_of_the_moon_sets_with_it() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut most = 0.0f64;
    for alt in [2.0, 400_000.0, 2.0e7] {
        // Where the Earth ends.
        let (mut above, mut below) = (0.0f64, -90.0f64);
        while above - below > 1.0e-6 {
            let middle = 0.5 * (above + below);
            let ground = ray_dips_below_ellipsoid(from(45.0, alt, 0.0, 3.0).pos, from(45.0, alt, middle, 3.0).forward());
            (above, below) = if ground { (above, middle) } else { (middle, below) };
        }
        // The sun is far below the horizon there: on the other side of the sky, straight down, down and to the side, and below the
        // Moon. So most of what it lights is below.
        let level = from(45.0, alt, above, 3.0);
        for (n, (phase, beside)) in [(30.0f64, 0.0f64), (90.0, 0.0), (90.0, 40.0), (130.0, 0.0)].into_iter().enumerate() {
            let ((sin, cos), (aside, down)) = (phase.to_radians().sin_cos(), beside.to_radians().sin_cos());
            let sun_dir = level.forward() * -cos + (level.right() * aside - level.up() * down) * sin;
            // (From 20,000 km up the picture goes down to where it is dusk, and air is bright there.)
            let parts = [PARTS, PARTS.with(Features::ATMOSPHERE)].into_iter().take(if alt < 1.0e6 { 2 } else { 1 });
            for features in parts {
                let (mut before, mut set, mut seen) = (0.0, 0, 0);
                for tenths in -5..=5 {
                    let up = 0.1 * tenths as f64;
                    let camera = from(45.0, alt, above + up, 5.0);
                    // (The last one is a thin crescent.)
                    let v = View { exposure: [1.0e4, 1.0e5][n / 3], ..view(camera, SIZE, sun_dir) };
                    let moon = camera.pos + camera.forward() * FAR;
                    let (shown, without) = glare_in(&mut eng, &v, moon, features);
                    let what = format!("{alt} m, {features:?}, {phase:.0} degrees of phase, {up:.1} degrees over the horizon");
                    let glare = Glare::with_shown(&v, moon, 60, |direction| !ray_dips_below_ellipsoid(camera.pos, direction));
                    let whole = Glare::of(&v, moon);
                    let sum = |glare: &Glare| glare.places.iter().map(|(_, light)| light).sum::<f64>();
                    let left = sum(&glare) / sum(&whole);
                    if left == 0.0 {
                        assert!(shown.iter().flatten().all(|light| *light == 0.0), "{what}: a glare without a light");
                        set += 1;
                        continue;
                    }
                    // On the ground, and in the sky.
                    for place in [(120.5, 115.5), (85.5, 45.5)] {
                        let i = at(place).expect("inside");
                        let light = shown[i][0];
                        assert!(without[i][0] < 0.05, "{what}: a picture that proves nothing");
                        if features == PARTS && n < 3 {
                            // As much light as makes this glare, of what the whole Moon has.
                            let strong = |looks: f64| ((looks + 0.002) / 0.01).exp_m1();
                            let share = if light > 0.0 { strong(light) / strong(whole.expected(place, 1.0)) } else { 0.0 };
                            assert!(
                                (share - left).abs() < 0.12,
                                "{what}: {share:.3} of its glare at {place:?}, and {left:.3} of its light"
                            );
                            most = most.max((share - left).abs());
                        } else if place.1 < 80.0 {
                            assert!(light >= before - 1.0e-4, "{what}: {light:.4}, before it was {before:.4}");
                            before = light;
                        }
                        seen += u32::from(light > 0.003);
                    }
                }
                assert!(
                    set > 1 && seen > 3,
                    "{alt} m, {features:?}, {phase} degrees: {set} times without a light, {seen} places with a glare"
                );
            }
        }
        for up in [1.0, 20.0, 75.0] {
            let camera = from(45.0, alt, above + up, 5.0);
            // A half Moon, lit from below.
            let v = View { exposure: 1.0e4, ..view(camera, SIZE, -camera.up()) };
            let moon = camera.pos + camera.forward() * FAR;
            let ((shown, _), whole) = (glare_in(&mut eng, &v, moon, PARTS), Glare::of(&v, moon));
            for place in [(120.5, 115.5), (85.5, 45.5)] {
                let (light, expected) = (shown[at(place).expect("inside")][0], whole.expected(place, 1.0));
                assert!(expected > 0.01, "{alt} m, {up} degrees: only {expected}");
                assert!((light - expected).abs() < 4.0e-4, "{alt} m, {up} degrees: {light:.4}, not {expected:.4}");
            }
        }
    }
    println!("a setting Moon has up to {most:.3} more or less of its glare than of its light");
}

/// It comes through the air as the light does: dimmed, and redder the lower the Moon stands. (In the vertex program's short
/// formula: docs/parts/planets.md says how far that is off.)
#[test]
fn e2e_the_glare_of_the_moon_comes_through_the_air() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let sun_dir = -from(45.0, 0.0, 30.0, 1.0).forward();
    let most = [0.08, 0.13, 0.33];
    for (alt, up) in [(2.0, 45.0), (2.0, 10.0), (2.0, 3.0), (400_000.0, -18.7)] {
        let camera = from(45.0, alt, up, 5.0);
        let v = View { exposure: 1000.0, ..view(camera, SIZE, sun_dir) };
        let moon = camera.pos + camera.forward() * FAR;
        let (shown, _) = glare_in(&mut eng, &v, moon, PARTS.with(Features::ATMOSPHERE));
        let exact = sun_transmittance(&EARTH, camera.pos, camera.forward(), Quadrature::DEFAULT);
        let glare = Glare::of(&v, moon);
        let mut seen = 0;
        for (x, y) in pixels(SIZE).filter(|(x, y)| x % 9 == 4 && y % 9 == 4) {
            let place = (x as f64 + 0.5, y as f64 + 0.5);
            // (Beside the disc, where what the air makes of its light is little.)
            if (place.0 - 120.0).hypot(place.1 - 80.0) < 15.0 {
                continue;
            }
            for (c, light) in shown[at(place).expect("inside")].into_iter().enumerate() {
                // All colours are as bright as red is, by their shares of what comes.
                let (least, greatest) = glare_between(exact, most, c, glare.bright, glare.strong(place, exact[0]));
                let right = light > least - 5.0e-5 && light < greatest + 5.0e-5;
                assert!(right, "{alt} m, {up} degrees: {light:.5}, not {least:.5} to {greatest:.5}, at {place:?}, colour {c}");
            }
            seen += u32::from(glare.expected(place, exact[0]) > 0.01);
        }
        assert!(seen > 30, "{alt} m, {up} degrees: {seen} pixels show it");
    }
}

/// It takes no draw and no other program. Where nobody could see it nobody is told of it: when the Moon is behind the
/// viewer, or so far beside the picture that nothing of it gets there, and by day. And if there are no points of light in the sky
/// the Moon has none, and the program and its bytes are those of the Moon alone.
#[test]
fn e2e_a_glare_that_nobody_sees_is_not_there() {
    let _gpu = gpu_lock();
    let sent = |frame: &Frame| frame.packets()[0].push[112..128].iter().any(|byte| *byte != 0);
    let mut rng = Rng(19);
    let (mut told, mut left_out) = (0, 0);
    for n in 0..2000 {
        let radius = [1.5, 5.0, 30.0][n % 3];
        let along = (rng.range(-0.2, 1.2) * SIZE.0 as f64, rng.range(-0.2, 1.2) * SIZE.1 as f64);
        let beside = 10f64.powf(rng.range(0.0, 3.0));
        let place =
            [(along.0, -beside), (along.0, SIZE.1 as f64 + beside), (-beside, along.1), (SIZE.0 as f64 + beside, along.1)][n / 3 % 4];
        let (mut v, moon) = in_space(&mut rng, place, radius, [20.0, 90.0, 140.0][n / 12 % 3]);
        v.exposure = 10f64.powf(rng.range(0.0, 5.0)) as f32;
        let glare = Glare::of(&v, moon);
        let frame = frame(&v, moon, &[], PARTS, SDR);
        let what = format!("{radius} pixels at {:?}, {:.2} times white", glare.middle, glare.bright);
        let packet = frame.packets()[0];
        assert_eq!((frame.packets().len(), packet.push_len, packet.vertex_count), (1, 128, 3), "{what}");
        let nearest = (glare.middle.0.clamp(0.0, SIZE.0 as f64), glare.middle.1.clamp(0.0, SIZE.1 as f64));
        // What it would be if all of its light were more than white, and that a little nearer.
        let all = glare.all / (1.0 - 1.0 / glare.bright).max(1.0e-9);
        let far = (nearest.0 - glare.middle.0).abs().max((nearest.1 - glare.middle.1).abs());
        if glare.expected(nearest, 1.0) > 0.0 {
            assert!(sent(&frame), "{what}: its glare is missing");
            told += 1;
        } else if glare.all > 0.0 && looks(glare_of(all, glare.wide, 0.88 * far)) == 0.0 {
            assert!(!sent(&frame), "{what}: nobody would see it");
            left_out += 1;
        }
    }
    assert!(told > 500 && left_out > 200, "{told} with a glare, {left_out} without one");

    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let (v, moon) = in_space(&mut rng, (120.0, 80.0), 30.0, 90.0);
    // By day it is darker than white, and there is no light that would be too much for a screen.
    let bright = Glare::of(&v, moon).bright as f32;
    assert!(bright < 0.1);
    for (exposure, glares) in [(1.0, false), (0.95 / bright, false), (2.0 / bright, true)] {
        let v = View { exposure, ..v };
        let (shown, _) = glare_in(&mut eng, &v, moon, PARTS);
        assert_eq!(shown.iter().flatten().any(|light| *light != 0.0), glares, "exposure {exposure}");
    }
    let night = View { exposure: NIGHT_EXPOSURE, ..v };
    let behind = night.camera.pos * 2.0 - moon;
    assert!(!sent(&frame(&night, behind, &[], PARTS, SDR)), "a Moon behind the viewer");
    // The key of its program is that of any frame with points of light, and without them it is that of the Moon alone.
    let (with, away) = (frame(&night, moon, &[], PARTS, SDR), frame(&night, behind, &[], PARTS, SDR));
    assert!(sent(&with) && with.packets()[0].key == away.packets()[0].key && draws_points(&with.packets()[0].key));
    let alone = frame(&night, moon, &[], Features::MOON, SDR);
    assert!(alone.packets()[0].push_len == 112 && !draws_points(&alone.packets()[0].key), "the Moon alone");
}
