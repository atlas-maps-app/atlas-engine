//! Surfaces as Android has them: they say how far the display is turned, and leave it to the
//! engine to turn its pictures.
//!
//! Nothing here runs on Android. `atlas_vk::trace::android` stands before the driver and does what
//! Android's own part of Vulkan does with a window; `docs/parts/android.md` says where the two
//! could differ. What people see is judged by what it hands to them: the picture as the display
//! turns it, next to the same picture drawn on no display at all.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::surface::Turn;
use atlas_engine::vulkan_trace::android::{self, Shown, Window};
use atlas_engine::vulkan_trace::answers::{Answer, Report, answer, change_programs, change_reports, change_surface_capabilities, hold};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::vulkan_trace::order::take_violations;
use atlas_engine::{Engine, EngineConfig, GpuError, Scene, Settings, SurfaceSource, build_frame_turned, size_at_most};
use atlas_frame::{Features, Frame, Layer, Line, Sky, View};
use atlas_geo::{Geodetic, stars::to_ecef, sun::sun_direction_ecef};
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_globe::points::Light;
use atlas_math::DVec3;
use atlas_measure::{AllocScope, FrameStats, heap_tracking_active};
use atlas_names::shaders_gen::{NAME_FRAG, NAME_TURNED_FRAG, NAME_TURNED_VERT, NAME_VERT};
use atlas_sys::Instant;
use atlas_vk::{
    VK_ERROR_OUT_OF_DEVICE_MEMORY, VK_ERROR_SURFACE_LOST_KHR, VK_FORMAT_A2B10G10R10_UNORM_PACK32, VK_FORMAT_R8G8B8A8_UNORM,
    VK_PRESENT_MODE_FIFO_KHR, VK_PRESENT_MODE_MAILBOX_KHR, VK_TIMEOUT,
};
use e2e::enlarging::Enlarged;
use e2e::land::World;
use e2e::life::{SDR, above, calls, few_names, live, norway};
use e2e::middle::pixels_by_their_middle;
use e2e::names::Named;
use e2e::reference::screen_ray;
use e2e::relief::{Hills, Relief};
use e2e::sky::{Heaven, Point, from, in_space, stars_of};
use e2e::spirv::Module;
use e2e::{GpuLock, Rng, decode_rgb8, engine, gpu_lock, orbit_view, street, vulkan_library};
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Windows by their addresses, which count from 1: nobody looks for anything there. On the last two
/// of them something is left behind, on purpose.
type Windows = [Option<Window>; 5];
static WINDOWS: Mutex<Windows> = Mutex::new([None; 5]);

fn windows() -> MutexGuard<'static, Windows> {
    WINDOWS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// This process is on Android from now on, where there are no windows yet. Every test begins with
/// this, and holds what it returns.
fn on_android() -> GpuLock {
    let lock = gpu_lock();
    android::enter(|address| windows()[address - 1], &vulkan_library().expect("a Vulkan driver"));
    android::look(false);
    *windows() = [None; 5];
    lock
}

/// From now on the window at this address is like that, or there is none.
fn place(address: usize, window: Option<Window>) {
    windows()[address - 1] = window;
}

fn window((width, height): (u32, u32), turns: u32) -> Option<Window> {
    Some(Window { width, height, turns })
}

/// An engine for the window at this address, which knows best how large it is.
fn engine_on(address: usize) -> Engine {
    let surface = Some(SurfaceSource::played(address));
    Engine::new(&EngineConfig { width: 0, height: 0, output: SDR, vulkan_library: None, surface, vsync: true }).expect("an engine")
}

/// The ways in which a display can be turned.
const TURNS: [Turn; 4] = [Turn::None, Turn::Quarter, Turn::Half, Turn::ThreeQuarters];

const GLOBE: Features = Features::ALL.with(Features::SUN);
/// Two of them, a country and a town, are in a picture of Norway that is this small ([`few_names`]).
const NAMED: Features = GLOBE.with(Features::NAMES);
/// Everything there is but what follows the pixels of the image: a pattern that hides steps of
/// colour lies otherwise in a picture that is turned, and may.
const ALL: Features = NAMED.with(Features::LAND).with(Features::LAKES).with(Features::ICE).with(Features::RIVERS).with(Features::BORDERS);

/// Of a view as people see it, for a display that is turned like this.
fn frame_of(view: &View, turn: Turn, features: Features) -> Frame {
    scaled(view, turn, features, 1.0)
}

/// The same with the world drawn smaller, and enlarged.
fn scaled(view: &View, turn: Turn, features: Features, scale: f32) -> Frame {
    let mut frame = Frame::new();
    frame.scale = scale;
    let land = features.contains(Features::LAND).then(|| &World::with_lines().land);
    let scene = Scene { land, names: Some(&few_names().chosen), ..Scene::default() };
    build_frame_turned(&mut frame, view, turn, &scene, &Settings { features, tier: 1, output: SDR }).expect("frame");
    frame
}

/// What is north is not south, and what is left is not right.
fn globe((width, height): (u32, u32)) -> View {
    orbit_view(20.0, 30.0, 3.0, 45.0, width, height, DVec3::new(0.3, 0.8, 0.5))
}

/// A picture as it is on no display. `off` draws all of these.
fn upright(off: &mut Engine, view: &View, features: Features) -> Vec<[u8; 3]> {
    if off.size() != (view.width, view.height) {
        off.resize(view.width, view.height).unwrap();
    }
    off.render(&frame_of(view, Turn::None, features)).unwrap();
    decode_rgb8(off.pixel_layout(), off.pixels())
}

fn rgb(shown: &Shown) -> Vec<[u8; 3]> {
    shown.pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect()
}

/// The largest difference between two pictures, in steps of 255, and what share of their pixels
/// differs at all.
fn apart(a: &[[u8; 3]], b: &[[u8; 3]]) -> (u8, f64) {
    assert_eq!(a.len(), b.len());
    let each = || a.iter().zip(b).map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap());
    (each().max().unwrap(), each().filter(|d| *d != 0).count() as f64 / a.len() as f64)
}

/// Which pixel of a turned image has the pixel (x, y) of a picture of this size. In Vulkan's
/// words "image content is rotated 90 degrees clockwise", and so on.
fn turned((x, y): (u32, u32), (w, h): (u32, u32), turns: u32) -> (u32, u32) {
    match turns {
        0 => (x, y),
        1 => (h - 1 - y, x),
        2 => (w - 1 - x, h - 1 - y),
        3 => (y, w - 1 - x),
        _ => unreachable!(),
    }
}

/// The direction that a pixel looks into.
fn ray(view: &View, (x, y): (u32, u32)) -> DVec3 {
    let Camera { fov_y, .. } = view.camera;
    let per_pixel = 2.0 * (fov_y * 0.5).tan() / f64::from(view.height);
    let right = (f64::from(x) + 0.5 - 0.5 * f64::from(view.width)) * per_pixel;
    let up = (0.5 * f64::from(view.height) - f64::from(y) - 0.5) * per_pixel;
    (view.camera.forward() + view.camera.right() * right + view.camera.up() * up).normalize()
}

/// Every pixel of a turned image looks where the one looks whose place it takes, to the last few
/// bits of a number.
#[test]
fn e2e_a_turned_view_looks_at_the_same_places() {
    let mut rng = Rng(0x7a12_0001);
    for _ in 0..200 {
        let size = (1 + rng.next_u64() as u32 % 3000, 1 + rng.next_u64() as u32 % 3000);
        let (up, eye) = (rng.direction(), rng.direction() * rng.range(6.4e6, 5.0e7));
        let camera = Camera::look_at(eye, rng.direction() * 6.0e6, up, rng.range(0.1, 2.0));
        let view = View { camera, ..globe(size) };
        for turns in 0..4 {
            let image = view.turned(turns);
            assert_eq!((image.width, image.height), if turns % 2 == 0 { size } else { (size.1, size.0) });
            for _ in 0..20 {
                let pixel = (rng.next_u64() as u32 % size.0, rng.next_u64() as u32 % size.1);
                let off = ray(&image, turned(pixel, size, turns)) - ray(&view, pixel);
                assert!(off.length() < 1e-14, "{turns} quarters: {:e} beside its place", off.length());
            }
            // And a full turn is none.
            assert_eq!(view.turned(turns + 4), image);
        }
        assert_eq!(view.turned(0).camera.pos, camera.pos);
    }
}

/// The picture is drawn turned, handed over as that, and people see it as it is on a display that
/// is not turned. Two values may be rounded otherwise where they are added in another order; and an
/// outline that goes right through one of a pixel's four samples may go by its other side.
#[test]
fn e2e_a_turned_display_shows_the_same_picture() {
    let _gpu = on_android();
    let size = (192, 120);
    place(1, window(size, 0));
    let (corners, words) = (Some(&World::with_lines().corners), Some(&few_names().words));
    let mut off = engine(size.0, size.1, SDR);
    off.set_land(corners).unwrap();
    off.set_names(words).unwrap();
    // The middle of Europe, with 2.6 pixels to a point. It is another picture with one.
    let on_a_phone = View { density: 2.6, ..above(47.0, 8.0, 900_000.0, -1.3, size) };
    let thin = upright(&mut off, &View { density: 1.0, ..on_a_phone }, ALL);
    let how_much = apart(&thin, &upright(&mut off, &on_a_phone, ALL));
    assert!(how_much.1 > 0.1, "a view that would hide a mistake: {how_much:?}");
    for turns in 0..4 {
        place(1, window(size, turns));
        android::look(true);
        let mut eng = engine_on(1);
        eng.set_land(corners).unwrap();
        eng.set_names(words).unwrap();
        for (what, view, features, limits) in [
            ("the globe", globe(size), GLOBE, (1, 0.01)),
            ("names over the globe", norway(0, size), NAMED, (1, 0.02)),
            ("the globe with land", globe(size), ALL, (64, 0.02)),
            ("Norway", norway(0, size), ALL, (64, 0.02)),
            ("lines on a phone's display", on_a_phone, ALL, (64, 0.02)),
        ] {
            assert_eq!(eng.size(), size, "the size that people see");
            assert!(eng.capture_next_frame());
            let frame = frame_of(&view, eng.turn(), features);
            assert_eq!(frame.drawn_names().len(), if view == norway(0, size) { 2 } else { 0 }, "{what}");
            // (The first time the images are not yet such as can be copied from.)
            assert_eq!(eng.render(&frame).unwrap().presents, 1);
            let right = upright(&mut off, &view, features);

            let shown = android::shown(1).expect("a picture");
            assert_eq!((shown.width, shown.height, shown.was_turned, shown.was_stretched), (size.0, size.1, false, false));
            let found = apart(&rgb(&shown), &right);
            assert!(found.0 <= limits.0 && found.1 <= limits.1, "{what}, {turns} quarters: {found:?}");
            // It is no blank, nor the same from all sides.
            let upside_down: Vec<_> = right.iter().rev().copied().collect();
            assert!(apart(&upside_down, &right).1 > 0.3, "{what} would hide a mistake");

            // What a program reads back is the image as it was drawn.
            let image = decode_rgb8(eng.pixel_layout(), eng.pixels());
            let across = if turns % 2 == 0 { size.0 } else { size.1 };
            let seen = rgb(&shown);
            for (k, pixel) in seen.iter().enumerate() {
                let at = turned((k as u32 % size.0, k as u32 / size.0), size, turns);
                assert_eq!(image[(at.1 * across + at.0) as usize], *pixel, "{what}, {turns} quarters");
            }
        }
        drop(eng);
        assert_eq!(android::surfaces(1), 0);
    }
}

/// A world that is drawn smaller is so by the picture that people see, however the display is turned: as many pixels, only that
/// the image has them the other way round. And enlarged it is the same picture. (A pixel is made of four of the world. So four
/// times as many may be others as in a picture that is not enlarged, above.)
#[test]
fn e2e_a_turned_display_enlarges_the_same_world() {
    let _gpu = on_android();
    let size = (192, 120);
    place(1, window(size, 0));
    let (corners, words) = (Some(&World::with_lines().corners), Some(&few_names().words));
    let mut off = engine(size.0, size.1, SDR);
    off.set_land(corners).unwrap();
    off.set_names(words).unwrap();
    // Where a driver has the mean of the four in whole steps, it is another one for a picture on its side: another two of them come
    // first. That is a step in 12 of 100 pixels of this globe, with Mesa's driver as with a program that reckons like that, and in 15 on ARM, where
    // it takes the lesser step each time and not the nearer one.
    let once = scaled(&globe(size), Turn::None, GLOBE, 0.9);
    off.render(&once).unwrap();
    let in_steps = Enlarged::of(&mut off, [size.0, size.1], once.world.expect("a smaller world")).is_so_in_steps();
    let mut wrong = Vec::new();
    for turns in 0..4 {
        place(1, window(size, turns));
        android::look(true);
        let mut eng = engine_on(1);
        eng.set_land(corners).unwrap();
        eng.set_names(words).unwrap();
        for (what, view, features, limits) in [("the globe", globe(size), GLOBE, (1, 0.04)), ("Norway", norway(0, size), ALL, (64, 0.08))] {
            for scale in [0.9, 0.6] {
                let frame = scaled(&view, eng.turn(), features, scale);
                let [w, h] = atlas_frame::scale::world([size.0, size.1], scale).expect("a smaller world");
                assert_eq!(frame.world, Some(if turns % 2 == 0 { [w, h] } else { [h, w] }), "{what}, {turns} quarters");
                assert!(eng.capture_next_frame());
                assert_eq!(eng.render(&frame).unwrap().presents, 1);
                off.render(&scaled(&view, Turn::None, features, scale)).unwrap();
                let right = decode_rgb8(off.pixel_layout(), off.pixels());
                let limits = (limits.0, limits.1 + if in_steps && turns % 2 == 1 { 0.12 } else { 0.0 });
                let shown = android::shown(1).expect("a picture");
                assert_eq!((shown.width, shown.height, shown.was_turned, shown.was_stretched), (size.0, size.1, false, false));
                let found = apart(&rgb(&shown), &right);
                if found.0 > limits.0 || found.1 > limits.1 {
                    wrong.push(format!("{what} at {scale}, {turns} quarters: {found:?}, not {limits:?}"));
                }
                let whole = upright(&mut off, &view, features);
                assert!(apart(&whole, &right).1 > 0.1, "{what} at {scale} would hide a mistake");
            }
        }
        drop(eng);
        assert_eq!(android::surfaces(1), 0);
    }
    assert!(wrong.is_empty(), "in whole steps: {in_steps}, {wrong:#?}");
}

/// The means of squares of 8 x 8 pixels in a picture that is this wide, of each colour, in steps.
fn means(picture: &[[u8; 3]], width: usize) -> Vec<f64> {
    let mean = |x: usize, y: usize, c: usize| (0..64).map(|k| f64::from(picture[(y + k / 8) * width + x + k % 8][c])).sum::<f64>() / 64.0;
    let places = (0..picture.len() / width).step_by(8).flat_map(|y| (0..width).step_by(8).map(move |x| (x, y)));
    places.flat_map(|(x, y)| [0, 1, 2].map(|c| mean(x, y, c))).collect()
}

/// The root of the mean square of what lies between them.
fn between(a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len());
    (a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>() / a.len() as f64).sqrt()
}

/// The aurora is drawn with few samples, and what lies between two steps of colour with a pattern: the
/// grain of both stays with the pixels of the image. So single pixels are others when a display is turned. A
/// few of them together are not, which is what people see. How far they may be off is what the grain itself
/// leaves open: as far as the same picture is from itself, upright, with its grain moved to the side.
#[test]
fn e2e_a_turned_display_shows_the_same_through_its_grain() {
    let _gpu = on_android();
    let size = (192, 120);
    let mut off = engine(size.0, size.1, SDR);
    android::look(true);
    let from = |(lat, lon, height): (f64, f64, f64), heading: f64, pitch: f64, fov_y: f64, time: f64, exposure: f32| {
        let camera = Camera::from_geodetic(Geodetic::from_degrees(lat, lon, height), heading, pitch, 0.0, fov_y);
        View { camera, sun_dir: sun_direction_ecef(time), exposure, ..globe(size) }
    };
    let frame = |view: &View, turn: Turn, features: Features| {
        let (mut frame, scene) = (Frame::new(), Scene { sky: Sky { kp: 6.0, seconds: 100.0 }, ..Scene::default() });
        build_frame_turned(&mut frame, view, turn, &scene, &Settings { features, tier: 0, output: SDR }).unwrap();
        frame
    };
    // In the morning over Quito, away from the sun, a part of the sky as small as it is on a large screen:
    // one step of blue is many pixels wide.
    let morning = from((0.0, -78.5, 3_000.0), 1.5 * PI, PI / 3.0, 0.105, 1_700_000_000.0 - 36_000.0, 1.5);
    let night = from((60.0, 20.0, 400_000.0), 0.3, -0.26, 0.9, 1_766_100_000.0, NIGHT_EXPOSURE);
    for (what, view, features, part) in
        [("northern lights", night, Features::ALL, Features::AURORA), ("a blue sky", morning, Features::ATMOSPHERE, Features::DITHER)]
    {
        let mut upright = |features: Features, beside: usize| {
            // The same rays, so many pixels farther to the right.
            let wide = View { width: size.0 + 2 * beside as u32, ..view };
            off.resize(wide.width, wide.height).unwrap();
            off.render(&frame(&wide, Turn::None, features)).unwrap();
            let picture = decode_rgb8(off.pixel_layout(), off.pixels());
            let rows = picture.chunks_exact(wide.width as usize);
            means(&rows.flat_map(|row| &row[beside..beside + size.0 as usize]).copied().collect::<Vec<_>>(), size.0 as usize)
        };
        let with = features.with(part);
        let right = upright(with, 0);
        let moved = [1, 3, 8, 21].map(|beside| between(&upright(with, beside), &right));
        let allowed = 1.25 * moved.iter().copied().fold(0.0, f64::max);
        let missing = between(&upright(features.without(part), 0), &right);
        println!("{what}: moved {moved:.3?}, without {missing:.3}");
        assert!(missing > 2.0 * allowed, "{what} would hide that it is not there: {missing} steps, {allowed} allowed");
        for turns in 0..4 {
            place(1, window(size, turns));
            let mut eng = engine_on(1);
            assert_eq!(eng.render(&frame(&view, eng.turn(), with)).unwrap().presents, 1);
            let found = between(&means(&rgb(&android::shown(1).expect("a picture")), size.0 as usize), &right);
            println!("{what}, {turns} quarters: {found:.3}");
            assert!(found <= allowed, "{what}, {turns} quarters: {found} steps, {allowed} allowed");
        }
    }
}

/// What shines in the sky is as well where it is, all of it and nothing else: the Moon, the planets and the
/// stars, each of which has a way of its own into the picture. And it costs what it does upright.
#[test]
fn e2e_a_turned_display_shows_the_same_sky() {
    /// When the sky was turned like that. Any time would do.
    const TIME: f64 = 1_766_100_000.0;
    let _gpu = on_android();
    let size = (192, 120);
    let mut off = engine(size.0, size.1, SDR);
    android::look(true);
    // So many pixels are of them at least.
    let parts = [("Moon", Features::MOON, 2.0), ("planets", Features::PLANETS, 20.0), ("stars", Features::STARS, 100.0)];
    let all = parts.iter().fold(GLOBE, |all, (_, part, _)| all.with(*part));
    let cost = |s: &FrameStats| (s.draw_calls, s.vertices, s.pipeline_binds, s.push_constant_bytes);
    let mut rng = Rng(0x7a12_0002);
    // Far out through a long lens, where a third of the Moon is in the dark. And by night from as high as
    // a space station flies, where the edge of the Earth goes through the picture and hides some.
    let far_out = in_space(&mut rng, size, 5.0);
    let aside = far_out.camera.right() * 0.8 + far_out.camera.up() * 0.3 - far_out.camera.forward();
    let night = View { camera: from(20.0, 4.0e5, -17.0, 40.0), sun_dir: DVec3::new(-1.0, 0.1, 0.0), exposure: NIGHT_EXPOSURE, ..far_out };
    for (what, view) in [("far out", View { sun_dir: aside.normalize(), ..far_out }), ("the edge of the Earth", night)] {
        let moon = view.camera.pos + screen_ray(&view, 47.3, 28.8).normalize() * 3.8e8;
        // One beside each edge, so that none is missing because the picture was taken for higher than wide.
        let planets = [(3.2, 61.4), (188.9, 40.7), (120.6, 2.3), (71.8, 117.1), (101.5, 55.0)]
            .map(|place| Point::with(&view, place, rng.range(0.2, 5.0), [120, 100, 80]).light);
        let heaven = Heaven::at(TIME);
        let stars: Vec<_> = (0..60)
            .map(|_| {
                let place = (rng.range(0.0, size.0 as f64), rng.range(0.0, size.1 as f64));
                let light = Point::with(&view, place, 10f64.powf(rng.range(-1.5, 0.5)), [90, 100, 120]).light;
                Light { direction: heaven.from_ecef(light.direction), ..light }
            })
            .collect();
        let stars = stars_of(&stars);
        let frame = |turn: Turn, features: Features| {
            let mut frame = Frame::new();
            let scene = Scene { moon: Some(moon), planets: &planets, stars: Some((&stars, to_ecef(TIME))), ..Scene::default() };
            build_frame_turned(&mut frame, &view, turn, &scene, &Settings { features, tier: 1, output: SDR }).expect("frame");
            frame
        };
        off.set_stars(Some(&stars)).unwrap();
        let mut upright = |features: Features| {
            let stats = off.render(&frame(Turn::None, features)).unwrap();
            (decode_rgb8(off.pixel_layout(), off.pixels()), cost(&stats))
        };
        let (right, costs) = upright(all);
        for (name, part, at_least) in parts {
            let missed = apart(&upright(all.without(part)).0, &right);
            println!("{what}, without the {name}: {missed:?}");
            assert!(missed.0 >= 64 && missed.1 * right.len() as f64 >= at_least, "{what}, nobody would miss the {name}: {missed:?}");
        }
        for turns in 0..4 {
            place(1, window(size, turns));
            let mut eng = engine_on(1);
            eng.set_stars(Some(&stars)).unwrap();
            let stats = eng.render(&frame(eng.turn(), all)).unwrap();
            assert_eq!((stats.presents, cost(&stats)), (1, costs), "{what}, {turns} quarters");
            let found = apart(&rgb(&android::shown(1).expect("a picture")), &right);
            println!("{what}, {turns} quarters: {found:?}");
            assert!(found.0 <= 2 && found.1 <= 0.02, "{what}, {turns} quarters: {found:?}");
        }
    }
}

/// Light on the ground comes from the upper left of what people see, and not of the image that is drawn: a mountain is a
/// mountain on a phone that lies on its side, too, and no valley. One program does that for all the ways to turn, and none of
/// them costs more than another.
#[test]
fn e2e_a_turned_display_has_light_from_the_same_side() {
    let _gpu = on_android();
    let (size, shaded) = ((192, 120), GLOBE.with(Features::RELIEF));
    let cost = |s: &FrameStats| (s.presents, s.draw_calls, s.vertices, s.pipeline_binds, s.push_constant_bytes);
    let draw = |engine: &mut Engine, view: &View, features: Features| {
        let (mut frame, scene) = (Frame::new(), Scene { relief: engine.relief(), ..Scene::default() });
        build_frame_turned(&mut frame, view, engine.turn(), &scene, &Settings { features, tier: 1, output: SDR }).expect("frame");
        engine.render(&frame).expect("a picture")
    };
    android::look(true);
    place(1, window(size, 0));
    let (mut off, mut eng) = (engine(size.0, size.1, SDR), engine_on(1));
    // A picture that is drawn turned may be 2 steps off in a fiftieth of its pixels, and what is wrong has to be ten times
    // that. So the hills are not the few ones of other tests, which rise by some hundredths and make a difference of 4 steps:
    // these waves are a third as long, and higher.
    let steep = Hills::in_waves(0x7475, 3, 1.0e6);
    let steep = Relief::new(1, |_, at| steep.height(at));
    steep.given_to(&mut off);
    steep.given_to(&mut eng);
    let view = globe(size);
    let mut upright = |view: &View, features: Features| {
        off.resize(view.width, view.height).unwrap();
        draw(&mut off, view, features);
        decode_rgb8(off.pixel_layout(), off.pixels())
    };
    let right = upright(&view, shaded);
    let missed = apart(&upright(&view, GLOBE), &right);
    assert!(missed.0 > 20 && missed.1 > 0.2, "nobody would miss it: {missed:?}");
    let mut costs = None;
    for turns in 0..4 {
        eng.detach_surface().unwrap();
        place(1, window(size, turns));
        eng.attach_surface(SurfaceSource::played(1)).unwrap();
        let stats = draw(&mut eng, &view, shaded);
        assert_eq!(stats.pipelines_created, u32::from(turns == 0), "{turns} quarters");
        assert_eq!(cost(&stats), *costs.get_or_insert(cost(&stats)), "{turns} quarters");
        let found = apart(&rgb(&android::shown(1).expect("a picture")), &right);
        println!("{turns} quarters: {found:?}");
        assert!(found.0 <= 2 && found.1 <= 0.02, "{turns} quarters: {found:?}");
        // Light from the upper left of the image would be another one, and be seen as such.
        if turns > 0 {
            let image = upright(&view.turned(turns), shaded);
            let across = if turns == 2 { size.0 } else { size.1 };
            let back = |k: usize| {
                let (x, y) = turned((k as u32 % size.0, k as u32 / size.0), size, turns);
                image[(y * across + x) as usize]
            };
            let other = apart(&(0..right.len()).map(back).collect::<Vec<_>>(), &right);
            assert!(other.0 > 20 && other.1 > 0.2, "{turns} quarters would hide a mistake: {other:?}");
        }
    }
}

/// Land and what is on it come in tiles, finer ones where they are seen larger, and lines are left out where
/// they would be too many. Which of them there are in a picture does not depend on how the display is
/// turned.
#[test]
fn e2e_a_turned_display_has_the_same_land() {
    let (land, mut rng, mut count) = (&World::with_lines().land, Rng(0x7a12_0003), 0);
    let mut frame = Frame::new();
    for _ in 0..500 {
        let height = 10.0f64.powf(rng.range(3.0, 7.4));
        let place = Geodetic::from_degrees(rng.range(-70.0, 75.0), rng.range(-180.0, 180.0), height);
        let camera = Camera::from_geodetic(place, rng.range(0.0, 6.2), rng.range(-FRAC_PI_2, 0.1), 0.0, rng.range(0.3, 1.4));
        let size = (200 + rng.next_u64() as u32 % 2300, 200 + rng.next_u64() as u32 % 2300);
        let view = View { camera, density: rng.range(1.0, 4.0) as f32, ..globe(size) };
        let mut tiles_in = |turn: Turn| {
            let scene = Scene { land: Some(land), ..Scene::default() };
            let settings = Settings { features: ALL.without(Features::NAMES), tier: 0, output: SDR };
            build_frame_turned(&mut frame, &view, turn, &scene, &settings).unwrap();
            let layers = Layer::ALL.iter().map(|layer| frame.tiles_of(*layer));
            let mut tiles = Vec::new();
            for (what, some) in layers.chain(Line::ALL.iter().map(|line| frame.lines_of(*line))).enumerate() {
                tiles.extend(some.iter().map(|tile| (what, tile.first, tile.count)));
            }
            tiles.sort_unstable();
            tiles
        };
        let upright = tiles_in(Turn::None);
        assert!(TURNS.iter().all(|turn| tiles_in(*turn) == upright), "{view:?}");
        count += upright.len();
    }
    assert!(count > 3000, "only {count} tiles");
}

/// Whichever way a display is turned while frames go on, the wrong way round is never seen: one more
/// picture comes as it was, which the display turns by itself, and the next that comes is right. An
/// engine finds out about it between two frames. A frame that was built before that shows
/// nothing, also where its size would do.
#[test]
fn e2e_the_display_turns_while_frames_go_on() {
    let _gpu = on_android();
    let sizes = [(96, 60), (60, 96)];
    place(1, window(sizes[0], 0));
    let mut off = engine(1, 1, SDR);
    off.set_names(Some(&few_names().words)).unwrap();
    let right = sizes.map(|size| upright(&mut off, &norway(0, size), NAMED));
    android::look(true);
    let mut eng = engine_on(1);
    eng.set_names(Some(&few_names().words)).unwrap();
    for (from, to) in (0..4).flat_map(|from| (0..4).map(move |to| (from, to))) {
        let mut shown_since = |turns: u32, frames: usize| {
            place(1, window(sizes[turns as usize % 2], turns));
            android::look(true);
            let mut pictures = Vec::new();
            for _ in 0..frames {
                let frame = frame_of(&norway(0, eng.size()), eng.turn(), NAMED);
                assert!(!frame.drawn_names().is_empty());
                let stats = eng.render(&frame).unwrap();
                if stats.presents == 0 {
                    pictures.push((stats.swapchain_recreations, None));
                    continue;
                }
                let shown = android::shown(1).unwrap();
                let which = usize::from((shown.width, shown.height) != sizes[0]);
                let found = apart(&rgb(&shown), &right[which]);
                assert!(found.0 <= 1 && found.1 < 0.02, "{from} to {to}: the wrong way round, {found:?}");
                pictures.push((stats.swapchain_recreations, Some((shown.was_turned, shown.was_stretched))));
            }
            assert_eq!(eng.size(), sizes[turns as usize % 2]);
            assert_eq!(eng.swapchain().unwrap().turn as u32, turns);
            pictures
        };
        shown_since(from, 4);
        let as_it_is = (0, Some((false, false)));
        let expected = match (from + 4 - to) % 4 {
            0 => [as_it_is; 4],
            half_or_quarter => [(0, Some((true, half_or_quarter != 2))), (1, None), as_it_is, as_it_is],
        };
        assert_eq!(shown_since(to, 4), expected, "{from} to {to}");
    }
}

/// Steady frames for a display that is turned cost what they do for one that is not, call by call.
/// Nobody asks the surface anything.
#[test]
fn e2e_turned_frames_cost_what_others_do() {
    let _gpu = on_android();
    assert!(heap_tracking_active());
    let world = World::with_lines();
    let mut costs = Vec::new();
    for turns in 0..4 {
        place(1, window((192, 120), turns));
        let mut eng = engine_on(1);
        eng.set_land(Some(&world.corners)).unwrap();
        eng.set_names(Some(&few_names().words)).unwrap();
        let mut frame = Frame::new();
        let mut round = |eng: &mut Engine| {
            let (view, turn) = (norway(0, eng.size()), eng.turn());
            let scene = Scene { land: Some(&world.land), names: Some(&few_names().chosen), ..Scene::default() };
            build_frame_turned(&mut frame, &view, turn, &scene, &Settings { features: ALL, tier: 1, output: SDR }).unwrap();
            assert_eq!((turn as u32, frame.drawn_names().len()), (turns, 2));
            eng.render(&frame).unwrap()
        };
        (0..4).for_each(|_| assert_eq!(round(&mut eng).presents, 1));
        let before = eng.gpu_stats();
        let mut stats = Vec::with_capacity(8);
        let calls = calls(|| {
            let scope = AllocScope::begin();
            for _ in 0..8 {
                let s = round(&mut eng);
                stats.push((s.presents, s.swapchain_recreations, s.pipelines_created, s.heap_allocs, s.draw_calls, s.push_constant_bytes));
            }
            assert_eq!(scope.allocs(), 0, "{turns} quarters");
        });
        assert_eq!(eng.gpu_stats(), before, "{turns} quarters: something was made");
        assert!(stats.iter().all(|s| *s == stats[0] && (s.0, s.1, s.2, s.3) == (1, 0, 0, 0)), "{turns} quarters: {stats:?}");
        assert!(!calls.iter().any(|(name, _)| name.contains("Surface")), "{calls:?}");
        costs.push((stats[0], calls));
    }
    assert!(costs.iter().all(|cost| *cost == costs[0]), "{costs:?}");
}

/// Which names there are in a picture, where, how large and how clear: all of that is about what people
/// see, and the same to the last bit however the display is turned. The frame says how far that is, also when
/// it was built for another way before.
#[test]
fn e2e_a_turned_display_has_the_same_names() {
    let (named, mut rng, mut count) = (Named::shipped(), Rng(0x7a12_0002), 0);
    for _ in 0..400 {
        let town = named.at(rng.next_u64() as usize % named.names.len()).place;
        let above = town.geodetic(10.0f64.powf(rng.range(4.0, 7.2)));
        let camera = Camera::from_geodetic(above, rng.range(0.0, 6.0), rng.range(-1.6, -0.2), 0.0, rng.range(0.3, 1.2));
        let size = (300 + rng.next_u64() as u32 % 2000, 300 + rng.next_u64() as u32 % 2000);
        let view = View { camera, density: rng.range(1.0, 3.0) as f32, ..globe(size) };
        let mut frame = Frame::new();
        let mut names_in = |turn: Turn| {
            let scene = Scene { names: Some(&named.chosen), ..Scene::default() };
            build_frame_turned(&mut frame, &view, turn, &scene, &Settings { features: NAMED, tier: 0, output: SDR }).unwrap();
            let image = if turn as u32 % 2 == 0 { size } else { (size.1, size.0) };
            assert_eq!((frame.target.width, frame.target.height, frame.turned), (image.0, image.1, turn as u32));
            (frame.names, frame.drawn_names().to_vec())
        };
        let upright = names_in(Turn::None);
        assert!(TURNS.into_iter().chain([Turn::None]).all(|turn| names_in(turn) == upright), "{view:?}");
        count += upright.1.len();
    }
    assert!(count > 1000, "only {count} names");
}

/// And they look the same, pixel for pixel and to the last bit, once the display has turned the picture
/// back. (What is behind them has one colour from edge to edge, so that nothing else can make a pixel
/// differ: the ground by night, on which the ink is seen, and much too bright, on which the halo is.
/// Some of the names are those of seas, which lean. And the picture is one of those whose size does not
/// come out of what the shaders are told without rounding it.)
#[test]
fn e2e_a_turned_display_shows_the_same_names_pixel_for_pixel() {
    let _gpu = on_android();
    let (named, size, only) = (Named::shipped(), (760, 476), Features::NONE.with(Features::NAMES));
    for side in [size.0, size.1] {
        let told = 2.0 / side as f32;
        assert!(2.0 / told != side as f32 && (2.0 / told).round() == side as f32);
    }
    let mut off = engine(size.0, size.1, SDR);
    off.set_names(Some(&named.words)).unwrap();
    android::look(true);
    for turns in 0..4 {
        place(1, window(size, turns));
        let mut eng = engine_on(1);
        eng.set_names(Some(&named.words)).unwrap();
        let mut leaning = 0;
        for (lat, lon, km, density) in [(50.0, 12.0, 3000.0, 1.0), (46.0, 9.0, 900.0, 2.0), (12.0, 20.0, 3500.0, 1.5)] {
            let camera = Camera::from_geodetic(Geodetic::from_degrees(lat, lon, km * 1.0e3), 0.4, -FRAC_PI_2, 0.0, 0.7);
            let up = camera.pos.normalize();
            for (sun_dir, exposure, behind) in [(-up, 1.0, [0; 3]), (up, 1.0e6, [255; 3])] {
                let view = View { camera, density, sun_dir, exposure, ..globe(size) };
                let picture = |engine: &mut Engine| {
                    let (mut frame, turn) = (Frame::new(), engine.turn());
                    let scene = Scene { names: Some(&named.chosen), ..Scene::default() };
                    build_frame_turned(&mut frame, &view, turn, &scene, &Settings { features: only, tier: 1, output: SDR }).unwrap();
                    engine.render(&frame).unwrap();
                    let leans = frame.drawn_names().iter().filter(|name| f32::from_bits(name.push[7]) != 0.0);
                    (frame.drawn_names().len(), leans.count())
                };
                let (count, lean) = picture(&mut off);
                leaning += lean;
                let right = decode_rgb8(off.pixel_layout(), off.pixels());
                let of_names = right.iter().filter(|p| **p != behind).count();
                assert!(count > 5 && (5_000..50_000).contains(&of_names), "{count} names, {of_names} pixels of them");
                assert_eq!(picture(&mut eng), (count, lean));
                let found = apart(&rgb(&android::shown(1).expect("a picture")), &right);
                assert_eq!(found, (0, 0.0), "{turns} quarters, {km} km, over {behind:?}: steps, and share of the pixels");
            }
        }
        assert!(leaning > 5, "only {leaning} names of seas");
    }
}

/// Names have a program for each way in which the display is turned. The driver hears of it when the
/// first name is to be seen there, with that way written in, and never again. It gives way to no other,
/// and goes with the names. (And the document says how large the two are that all but one are cut from.)
#[test]
fn e2e_names_have_a_program_for_each_way_a_display_is_turned() {
    let _gpu = on_android();
    let (sizes, named) = ([(96, 60), (60, 96)], few_names());
    place(1, window(sizes[0], 0));
    let mut eng = engine_on(1);
    let mut before = None;
    let mut there = [false; 4];
    for turns in [0, 1, 2, 3, 2, 1, 0] {
        eng.detach_surface().unwrap();
        place(1, window(sizes[turns as usize % 2], turns));
        eng.attach_surface(SurfaceSource::played(1)).unwrap();
        let round = |eng: &mut Engine, features| {
            let stats = eng.render(&frame_of(&norway(0, eng.size()), eng.turn(), features)).unwrap();
            assert_eq!(stats.presents, 1);
            stats.pipelines_created
        };
        round(&mut eng, GLOBE);
        if before.is_none() {
            before = Some(live(&eng));
            eng.set_names(Some(&named.words)).unwrap();
        }
        let given = Arc::new(Mutex::new(Vec::new()));
        let programs = given.clone();
        let watching = change_programs(move |program| {
            programs.lock().unwrap().push(program.to_vec());
            None
        });
        let made = [round(&mut eng, NAMED), round(&mut eng, NAMED)];
        drop(watching);
        let given = given.lock().unwrap();
        let is_new = !std::mem::replace(&mut there[turns as usize], true);
        assert_eq!((made, given.len()), ([u32::from(is_new), 0], if is_new { 2 } else { 0 }), "{turns} quarters");
        for (stage, program) in given.iter().enumerate() {
            let [upright, turned]: [&[u32]; 2] = [[&NAME_VERT[..], &NAME_TURNED_VERT], [&NAME_FRAG, &NAME_TURNED_FRAG]][stage];
            let mut room = vec![0; turned.len()];
            let right = if turns == 0 { upright } else { atlas_spirv::cut(turned, &[turns], &mut room).unwrap() };
            assert!(program[..] == *right, "stage {stage}, {turns} quarters: another program");
            assert!(Module::parse(program).unwrap().settings().is_empty(), "the driver hears that there is something to choose");
        }
    }
    eng.set_names(None).unwrap();
    assert_eq!(Some(live(&eng)), before, "something of them is left");

    let both: [&[u32]; 2] = [&NAME_TURNED_VERT, &NAME_TURNED_FRAG];
    let bytes: usize = both.iter().map(|program| 4 * program.len()).sum();
    let packed: usize = both.iter().map(|program| atlas_spirv::packed_len(program)).sum();
    let commas = |n: usize| format!("{},{:03}", n / 1000, n % 1000);
    let right = format!("names on a display that is turned: {} bytes, packed {} ", commas(bytes), commas(packed));
    let said = include_str!("../../../docs/parts/spirv.md").split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(said.contains(&right), "docs/parts/spirv.md does not say \"{right}\"");
}

/// A frame for a display that is turned another way is not shown, whatever its size. And an engine
/// without a display takes none that is turned.
#[test]
fn e2e_a_frame_for_another_way_to_turn_is_not_shown() {
    let _gpu = on_android();
    let size = (64, 64);
    let mut off = engine(size.0, size.1, SDR);
    place(1, window(size, 0));
    let mut eng = engine_on(1);
    for shown in TURNS {
        eng.detach_surface().unwrap();
        place(1, window(size, shown as u32));
        eng.attach_surface(SurfaceSource::played(1)).unwrap();
        assert_eq!(eng.turn(), shown);
        for built in TURNS.into_iter().chain([shown]) {
            let stats = eng.render(&frame_of(&globe(size), built, GLOBE)).unwrap();
            assert_eq!(stats.presents, u32::from(built == shown), "{built:?} where it should be {shown:?}");
        }
        let refused = (shown != Turn::None).then_some(GpuError::FrameMismatch);
        assert_eq!((off.turn(), off.render(&frame_of(&globe(size), shown, GLOBE)).err()), (Turn::None, refused));
    }
}

/// The window is taken away and another one comes, of another size and on a display that was turned
/// meanwhile. The engine keeps nothing of the one that is gone, and keeps all that is not of it.
#[test]
fn e2e_a_window_goes_and_another_comes() {
    let _gpu = on_android();
    let sizes = [(96, 60), (60, 96), (70, 50), (50, 70), (1, 1), (41, 3)];
    place(1, window(sizes[0], 0));
    let mut off = engine(1, 1, SDR);
    android::look(true);
    let mut eng = engine_on(1);
    let mut there = 1;
    for (round, size) in sizes.into_iter().cycle().take(18).enumerate() {
        let next = 1 + round % 3;
        eng.detach_surface().unwrap();
        assert_eq!((eng.size(), android::surfaces(there)), ((0, 0), 0), "round {round}: something is left of the window");
        assert_eq!(eng.render(&frame_of(&globe((1, 1)), eng.turn(), GLOBE)).err(), Some(GpuError::SurfaceLost));
        place(there, None);
        place(next, window(size, round as u32 % 4));
        eng.attach_surface(SurfaceSource::played(next)).unwrap();
        assert_eq!((eng.size(), android::surfaces(next)), (size, 1), "round {round}");
        let view = globe(size);
        let stats = eng.render(&frame_of(&view, eng.turn(), GLOBE)).unwrap();
        let made = u32::from(round == 0);
        assert_eq!((stats.presents, stats.swapchain_recreations, stats.pipelines_created), (1, 1, made), "round {round}");
        let shown = android::shown(next).unwrap();
        assert_eq!((shown.was_turned, shown.was_stretched), (false, false), "round {round}");
        let found = apart(&rgb(&shown), &upright(&mut off, &view, GLOBE));
        assert!(found.0 <= 1, "round {round}: {found:?}");
        there = next;
    }
}

/// A window that an engine could not take is not held by it any more, whatever it was that did not
/// work. (While there is a surface for it nobody else can draw into it, and it may be gone by the
/// time when the engine is asked again.)
#[test]
fn e2e_a_window_that_was_refused_is_let_go() {
    let _gpu = on_android();
    let size = (40, 30);
    place(1, window(size, 0));
    place(2, window(size, 1));
    let mut eng = engine_on(1);
    let picture = |eng: &mut Engine| eng.render(&frame_of(&globe(size), eng.turn(), GLOBE)).map(|stats| stats.presents);
    assert_eq!(picture(&mut eng), Ok(1));
    let lost = (VK_ERROR_SURFACE_LOST_KHR, GpuError::SurfaceLost);
    let no_memory = VK_ERROR_OUT_OF_DEVICE_MEMORY;
    let no_pass = (no_memory, GpuError::Vk { call: "vkCreateRenderPass", result: no_memory });
    for (command, after, (result, why)) in [
        ("vkCreateAndroidSurfaceKHR", 0, lost),
        ("vkGetPhysicalDeviceSurfaceSupportKHR", 0, lost),
        // (Of a list the length is asked for first.)
        ("vkGetPhysicalDeviceSurfaceFormatsKHR", 0, lost),
        ("vkGetPhysicalDeviceSurfaceFormatsKHR", 1, lost),
        ("vkGetPhysicalDeviceSurfacePresentModesKHR", 0, lost),
        ("vkGetPhysicalDeviceSurfacePresentModesKHR", 1, lost),
        ("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", 0, lost),
        ("vkCreateRenderPass", 0, no_pass),
    ] {
        let answers = answer(&[Answer { command, after, times: 1, result, done: false }]);
        // (Another pass is made only for pixels that are stored in another way.)
        let other = change_reports(move |report| {
            if let (Report::SurfaceFormats(formats), "vkCreateRenderPass") = (report, command) {
                formats.retain(|format| format.format == VK_FORMAT_A2B10G10R10_UNORM_PACK32);
            }
        });
        assert_eq!(eng.attach_surface(SurfaceSource::played(2)), Err(why), "{command}, call {after}");
        assert_eq!(answers.given(), 1, "{command}, call {after}");
        assert_eq!([1, 2].map(android::surfaces), [0, 0], "{command}, call {after}: a surface is left");
        assert_eq!(picture(&mut eng), Err(GpuError::SurfaceLost));
        drop((answers, other));
        // It takes the next one, and this one too.
        for there in [1, 2] {
            eng.attach_surface(SurfaceSource::played(there)).unwrap();
            assert_eq!((android::surfaces(there), picture(&mut eng)), (1, Ok(1)), "{command}, call {after}");
        }
    }
}

/// Drivers for PowerVR's GPUs before 1.386.1368 show garbage if an image is not so many times 32 pixels
/// wide. There it is as wide as it can be, whichever way the display is turned, and lower in the same
/// proportion, and the display stretches the picture. That is so from the first frame on, and with no
/// other driver.
///
/// (At first this wanted images that are as high as the display. That was a mistake: the display
/// stretched them in one direction only, and the Earth was wider than high.)
#[test]
fn e2e_an_old_driver_gets_images_that_it_can_show() {
    const IMAGINATION: u32 = 0x1010;
    const ARM: u32 = 0x13b5;
    let _gpu = on_android();
    android::look(true);
    let version = |major: u32, minor: u32, patch: u32| major << 22 | minor << 12 | patch;
    let mut off = engine(1, 1, SDR);
    for (vendor, driver, is_old) in [
        (IMAGINATION, version(1, 386, 1367), true),
        (IMAGINATION, version(1, 300, 4000), true),
        (IMAGINATION, version(1, 386, 1368), false),
        (IMAGINATION, version(23, 2, 0), false),
        (ARM, version(1, 386, 1367), false),
    ] {
        let _driver = change_reports(move |report| {
            if let Report::Device(device) = report {
                (device.vendorID, device.driverVersion) = (vendor, driver);
            }
        });
        place(1, window((90, 160), 0));
        let mut eng = engine_on(1);
        assert_eq!(eng.size(), if is_old { (64, 114) } else { (90, 160) });
        // This many pixels has the display across and along, in the way that it was built, and so many
        // an image for the old ones.
        let displays = [((90, 160), (64, 114)), ((127, 70), (96, 53)), ((64, 50), (64, 50)), ((20, 33), (20, 33))];
        for (display, for_old) in displays {
            for turn in TURNS {
                let what = format!("{display:?}, {turn:?}, driver {driver:#x} of {vendor:#x}");
                eng.detach_surface().unwrap();
                place(1, window(turn.size(display), turn as u32));
                eng.attach_surface(SurfaceSource::played(1)).unwrap();
                let size = if is_old { for_old } else { display };
                assert_eq!((eng.size(), eng.turn()), (turn.size(size), turn), "{what}");
                let view = globe(eng.size());
                for frame in 0..4 {
                    let stats = eng.render(&frame_of(&view, eng.turn(), GLOBE)).unwrap();
                    assert_eq!((stats.presents, stats.swapchain_recreations), (1, u32::from(frame == 0)), "{what}, frame {frame}");
                }
                let shown = android::shown(1).expect("a picture");
                assert_eq!((shown.width, shown.height), eng.size(), "{what}");
                assert_eq!((shown.was_turned, shown.was_stretched), (false, size != display), "{what}");
                let found = apart(&rgb(&shown), &upright(&mut off, &view, GLOBE));
                assert!(found.0 <= 1, "{what}: {found:?}");
            }
        }
    }
}

/// The display stretches such a picture in each direction by itself. So what is round stays round if
/// the picture has the proportions of its window, and with whole pixels nothing is nearer to that than
/// half of one. Here are the windows of phones: all of the display, or what a camera or the system's
/// bars leave of it; with displays that were built upright, and lying as those of tablets are; and
/// held in all four ways.
#[test]
fn e2e_what_is_round_stays_round_with_an_old_driver() {
    let _gpu = on_android();
    let _old = change_reports(|report| {
        if let Report::Device(device) = report {
            (device.vendorID, device.driverVersion) = (0x1010, 1 << 22);
        }
    });
    place(1, window((720, 1600), 0));
    let mut eng = engine_on(1);
    #[rustfmt::skip]
    let phones = [
        (480, 854), (480, 960), (540, 960), (720, 1280), (720, 1440), (720, 1520), (720, 1560), (720, 1600), (720, 1612),
        (1080, 1920), (1080, 2160), (1080, 2280), (1080, 2340), (1080, 2400), (1440, 2560), (1440, 2960), (1440, 3200),
    ];
    for (short, long) in phones {
        for taken in [0, 48, 59, 143] {
            for (across, along) in [(short, long - taken), (long - taken, short)] {
                for turn in TURNS {
                    let what = format!("{across} x {along}, {turn:?}");
                    eng.detach_surface().unwrap();
                    place(1, window(turn.size((across, along)), turn as u32));
                    eng.attach_surface(SurfaceSource::played(1)).unwrap();
                    let (width, height) = turn.size(eng.size());
                    assert_eq!((width, eng.turn()), (across - across % 32, turn), "{what}");
                    // How far is width : height from across : along, in shares of a pixel of the height?
                    let off = i64::from(height) * i64::from(across) - i64::from(width) * i64::from(along);
                    assert!(2 * off.abs() <= i64::from(across), "{what}: {width} x {height}");
                }
            }
        }
    }
}

/// A surface may want pictures with no more than so many pixels across, along the shorter side, for the display to enlarge.
/// It gets them however the display is turned, from the first frame on, and with the proportions of its window, to half a
/// pixel. The next surface may want something else.
#[test]
fn e2e_a_picture_has_no_more_pixels_across_than_its_surface_wants() {
    let _gpu = on_android();
    android::look(true);
    let mut off = engine(1, 1, SDR);
    place(1, window((90, 160), 0));
    let source = SurfaceSource::played(1).at_most(64);
    let mut eng = Engine::new(&EngineConfig { surface: Some(source), ..EngineConfig::offscreen(1, 1, SDR, None) }).expect("an engine");
    assert_eq!((eng.size(), source.most_across()), ((64, 114), 64));
    for (display, most, size) in [
        ((90, 160), 64, (64, 114)),
        ((90, 160), 89, (89, 158)),
        ((90, 160), 90, (90, 160)),
        ((90, 160), u32::MAX, (90, 160)),
        ((160, 90), 45, (80, 45)),
        ((64, 64), 48, (48, 48)),
        ((20, 333), 10, (10, 167)),
    ] {
        for turn in TURNS {
            let what = format!("{display:?} with {most} across, {turn:?}");
            eng.detach_surface().unwrap();
            place(1, window(turn.size(display), turn as u32));
            eng.attach_surface(SurfaceSource::played(1).at_most(most)).unwrap();
            assert_eq!((eng.size(), eng.turn()), (turn.size(size), turn), "{what}");
            let view = globe(eng.size());
            for frame in 0..3 {
                let stats = eng.render(&frame_of(&view, eng.turn(), GLOBE)).unwrap();
                assert_eq!((stats.presents, stats.swapchain_recreations), (1, u32::from(frame == 0)), "{what}, frame {frame}");
            }
            let shown = android::shown(1).expect("a picture");
            assert_eq!((shown.width, shown.height), eng.size(), "{what}");
            assert_eq!((shown.was_turned, shown.was_stretched), (false, size != display), "{what}");
            let found = apart(&rgb(&shown), &upright(&mut off, &view, GLOBE));
            assert!(found.0 <= 1, "{what}: {found:?}");
        }
    }
    // The displays that there are, and what is left of them for a window.
    for (short, long) in [(720, 1600), (1080, 2400), (1220, 2712), (1280, 2856), (1344, 2992), (1440, 3120), (1440, 3200), (1600, 2560)] {
        for taken in [0, 59, 143] {
            let (width, height) = size_at_most((short, long - taken), 1080);
            assert_eq!((height, width), size_at_most((long - taken, short), 1080), "it matters how it is held");
            assert_eq!(width, short.min(1080));
            let off = i64::from(height) * i64::from(short) - i64::from(width) * i64::from(long - taken);
            assert!(2 * off.abs() <= i64::from(short), "{short} x {long} less {taken}: {width} x {height}");
        }
    }
    // Elsewhere nobody can want that, for the window has the size that is drawn.
    assert_eq!(SurfaceSource::HEADLESS.at_most(64), SurfaceSource::HEADLESS);
}

/// The limits that were handed to one of these commands, in nanoseconds, by a journal.
fn limits(journal: &[String], command: &str) -> Vec<u64> {
    let of = |line: &String| {
        let arguments = line.strip_prefix(command)?.strip_prefix('(')?.strip_suffix(')')?;
        let limit = if command == "vkWaitForFences" { arguments.rsplit(", ").next() } else { arguments.split(", ").nth(2) };
        Some(limit.and_then(|limit| limit.parse().ok()).unwrap_or_else(|| panic!("no limit: {line}")))
    };
    journal.iter().filter_map(of).collect()
}

/// Android's loader hands on the limit for an image whenever it is another one than before, to another
/// process. So it is one number in every ordinary frame. But it is never longer than what is left of
/// the frame's time, and never nothing while there is something.
#[test]
fn e2e_a_phone_is_asked_for_images_with_one_limit() {
    let _gpu = on_android();
    place(1, window((40, 30), 1));
    let mut eng = engine_on(1);
    let round = |eng: &mut Engine| {
        let journal = journal::record();
        let shown = eng.render(&frame_of(&globe(eng.size()), eng.turn(), GLOBE));
        (journal.take(), shown.map(|stats| stats.presents))
    };
    // (So long that no machine stands still for an eighth of it.)
    let hour = Duration::from_secs(3600);
    eng.set_frame_timeout(8 * hour);
    for frame in 0..10 {
        let (journal, shown) = round(&mut eng);
        let [image, gpu] = ["vkAcquireNextImageKHR", "vkWaitForFences"].map(|command| limits(&journal, command));
        assert_eq!((image, shown), (vec![7 * hour.as_nanos() as u64], Ok(1)), "frame {frame}");
        assert!(gpu.iter().all(|limit| *limit > 7 * hour.as_nanos() as u64), "{gpu:?}");
    }
    // Something in the middle of the frame takes nearly all of its time: here the surface, the first time
    // that it is asked about its new size. (It is asked again when there is a swapchain. Here stood that it
    // takes as long then. That was a mistake: there is never anything left after twice so long.)
    let (all, most) = (Duration::from_millis(800), Duration::from_millis(730));
    eng.set_frame_timeout(all);
    let slow = Arc::new(AtomicBool::new(false));
    let is_slow = slow.clone();
    let _surface = change_surface_capabilities(move |_| {
        if is_slow.swap(false, Ordering::Relaxed) {
            std::thread::sleep(most);
        }
    });
    let mut tries = 0;
    let left = loop {
        place(1, window((40 + tries % 2, 30), 1));
        eng.resize(0, 0).unwrap();
        slow.store(true, Ordering::Relaxed);
        let (journal, _) = round(&mut eng);
        match limits(&journal, "vkAcquireNextImageKHR")[..] {
            // (This machine may stand still for a moment. Then there may be nothing left at all.)
            [0] | [] if tries < 30 => tries += 1,
            [left] => break Duration::from_nanos(left),
            ref other => panic!("{other:?} after {tries} tries"),
        }
    };
    assert!(Duration::ZERO < left && left <= all - most, "{left:?}");
}

/// While the system does not take a picture the program waits, and does nothing. Android lets it wait for the picture before. If that counted
/// as its own work it would begin the next one so much sooner, and what a finger does would be seen as late as before.
#[test]
fn e2e_a_present_that_blocks_is_waiting_and_no_work() {
    const HELD: Duration = Duration::from_secs(1);
    let _gpu = on_android();
    place(1, window((64, 64), 0));
    let mut eng = engine_on(1);
    let mut round = || eng.render(&frame_of(&globe(eng.size()), eng.turn(), GLOBE)).unwrap();
    (0..3).for_each(|_| assert_eq!(round().presents, 1));
    let _slow = hold("vkQueuePresentKHR", HELD);
    let begin = Instant::now();
    let stats = round();
    let (took, waited) = (begin.elapsed(), Duration::from_nanos(stats.gpu_wait_ns));
    assert!(waited >= HELD && took >= waited, "{waited:?} of {took:?}");
    // (That is what is taken for the work of the program: `fly.rs`.)
    assert!(Duration::from_nanos(stats.cpu_record_ns) <= took - HELD, "{stats:?}");
}

/// Android says 0 for the times of a picture that it knows nothing of. That is no time: nobody has seen it then, and nothing is
/// reckoned with it.
#[test]
fn e2e_a_display_that_says_zero_says_nothing() {
    let _gpu = on_android();
    place(1, window((64, 64), 0));
    let mut eng = engine_on(1);
    let refresh = Duration::from_millis(10);
    let _display = android::refreshing(refresh, || Instant::now().nanoseconds());
    let asked = |eng: &mut Engine| {
        let calls = calls(|| {
            for _ in 0..24 {
                let input = Instant::now();
                assert_eq!(eng.render(&frame_of(&globe(eng.size()), eng.turn(), GLOBE)).unwrap().presents, 1);
                std::thread::sleep(eng.catch_up(input, None, Some(refresh)).unwrap());
            }
        });
        calls.iter().filter(|(name, _)| *name == "vkGetPastPresentationTimingGOOGLE").map(|(_, count)| *count).sum::<u64>()
    };
    {
        let _nothing = android::displays_without_times();
        // (Twice for each picture that it has something to tell of, and else once.)
        assert!(asked(&mut eng) > 24, "it was not told of any picture");
        assert_eq!(eng.seen_after(), None);
    }
    asked(&mut eng);
    assert!(eng.seen_after().is_some_and(|after| after > Duration::ZERO), "{:?}", eng.seen_after());
}

/// A display takes one picture at each refresh, and the engine says how much longer it needs for the one before the last. That is
/// never too long. Here the display is slower than anybody has said, by 2 ms at each refresh. But it tells of the pictures that it
/// has shown, so no more is missing than what a few of them come to. And the engine knows how old the input of a picture was
/// when it was seen, to the nanosecond. With a display that tells nothing all goes on as well.
#[test]
fn e2e_a_display_tells_when_it_has_shown_a_picture() {
    let _gpu = on_android();
    let _ = take_violations();
    let _images = change_surface_capabilities(|caps| caps.minImageCount = 6);
    let now = || Instant::now().nanoseconds();
    const MS: u64 = 1_000_000;
    const FRAMES: usize = 32;
    let (refresh, said) = (40 * MS, Some(Duration::from_millis(38)));
    for tells in [true, false] {
        place(1, window((64, 64), 0));
        let silent = (!tells).then(android::silent_displays);
        let mut eng = engine_on(1);
        eng.set_frame_timeout(Duration::from_secs(80));
        let display = android::refreshing(Duration::from_nanos(refresh), now);
        let (mut inputs, mut begun, mut missing) = (Vec::new(), Vec::new(), Vec::new());
        for frame in 0..FRAMES {
            let input = Instant::now();
            inputs.push(input);
            std::thread::sleep(Duration::from_millis(1));
            begun.push(now());
            assert_eq!(eng.render(&frame_of(&globe(eng.size()), eng.turn(), GLOBE)).unwrap().presents, 1);
            let before = now();
            let rest = eng.catch_up(input, None, said).unwrap();
            let after = now();
            let given = display.given();
            assert_eq!(given.len(), frame + 1);
            if let Some(one) = frame.checked_sub(1).map(|one| given[one]) {
                let (at_least, at_most) = (before + rest.as_nanos() as u64, after + rest.as_nanos() as u64);
                assert!(rest.is_zero() || at_least <= one.taken, "frame {frame}, it tells: {tells}: {rest:?} are too long");
                missing.push(one.taken.saturating_sub(at_most) / 1_000);
            }
            // The first ones come one right after the other, and some later, and have to wait. All others are begun when it is
            // time to.
            if frame > 4 && !(16..20).contains(&frame) {
                std::thread::sleep(rest);
            }
        }
        let given = display.given();
        let numbers: Vec<Option<u32>> = given.iter().map(|picture| picture.number).collect();
        // (The first ones wait for their programs.)
        let longest = given.iter().zip(&begun).skip(8).map(|(picture, begun)| picture.done - begun).max().unwrap() / 1_000;
        println!("it tells: {tells}; missing: {missing:?}; a picture takes up to {longest} us");
        if tells {
            assert_eq!(numbers, (1..=FRAMES as u32).map(Some).collect::<Vec<_>>());
            for (one, missing) in missing.iter().enumerate().skip(14) {
                // (If nothing waited when a picture came, nobody knows how long it is until the next refresh. That is only heard some
                // pictures later.)
                let at_once = given[one - 8..=one].iter().any(|picture| picture.taken - picture.done < refresh);
                let most = longest + 20_000 + if at_once { refresh / 1_000 } else { 0 };
                assert!(*missing < most, "picture {one}: {missing} us are missing, and {most} may be");
            }
        } else {
            assert_eq!((numbers, eng.seen_after()), (vec![None; FRAMES], None));
        }
        // Once all have been seen it tells of all but the last four.
        std::thread::sleep(Duration::from_nanos(6 * refresh));
        assert_eq!(eng.catch_up(inputs[FRAMES - 1], None, None), Ok(Duration::ZERO), "nobody has said how long a refresh is");
        let of_the_newest = Duration::from_nanos(given[FRAMES - 5].seen - inputs[FRAMES - 5].nanoseconds());
        assert_eq!(eng.seen_after(), tells.then_some(of_the_newest));
        drop((eng, display, silent));
    }
    assert_eq!(take_violations(), Vec::<String>::new());
    // Without a display nobody has to wait for one.
    let mut eng = engine(64, 64, SDR);
    for _ in 0..8 {
        eng.render(&frame_of(&globe((64, 64)), Turn::None, GLOBE)).unwrap();
        assert_eq!(eng.catch_up(Instant::now(), None, said), Ok(Duration::ZERO));
    }
    assert_eq!(eng.seen_after(), None);
}

/// If the GPU hangs, whoever ends the engine of a phone waits no longer than for a frame, and not for
/// what has just been waited for in vain: its system waits too. Nothing that the GPU may be using is
/// destroyed. Elsewhere there is time.
#[test]
fn e2e_an_engine_on_a_phone_ends_soon_if_the_gpu_hangs() {
    let _gpu = on_android();
    let (size, limit) = ((40, 30), Duration::from_secs(2));
    let hangs = || answer(&[Answer { command: "vkWaitForFences", after: 0, times: u64::MAX, result: VK_TIMEOUT, done: false }]);
    // Ends it. Returns what the waits of that were given.
    let ends = |eng: Engine| {
        let journal = journal::record();
        drop(eng);
        let journal = journal.take();
        let destroyed = |line: &&String| ["vkDestroy", "vkFree"].iter().any(|word| line.starts_with(word));
        assert_eq!(journal.iter().find(destroyed), None);
        limits(&journal, "vkWaitForFences").into_iter().map(Duration::from_nanos).collect::<Vec<_>>()
    };
    let timed_out = Err(GpuError::Timeout);
    // It hangs in a frame, and the window is taken away.
    place(4, window(size, 0));
    let mut eng = engine_on(4);
    eng.set_frame_timeout(limit);
    let frame = frame_of(&globe(size), eng.turn(), GLOBE);
    (0..3).for_each(|_| assert_eq!(eng.render(&frame).map(|stats| stats.presents), Ok(1)));
    let hanging = hangs();
    assert_eq!(eng.render(&frame).map(drop), timed_out);
    assert_eq!(eng.detach_surface(), timed_out);
    assert_eq!(ends(eng), [], "it waits again");
    drop(hanging);
    // It hangs after a frame. Nobody has waited for that yet.
    place(5, window(size, 0));
    let mut eng = engine_on(5);
    eng.set_frame_timeout(limit);
    assert_eq!(eng.render(&frame).map(|stats| stats.presents), Ok(1));
    let hanging = hangs();
    let waited = ends(eng);
    assert!(matches!(waited[..], [once] if once <= limit), "{waited:?}");
    drop(hanging);
    // On no phone.
    let mut off = engine(size.0, size.1, SDR);
    off.set_frame_timeout(limit);
    let hanging = hangs();
    assert_eq!(off.render(&frame).map(drop), timed_out);
    let waited = ends(off);
    assert!(matches!(waited[..], [once] if once > 10 * limit), "{waited:?}");
    drop(hanging);
}

/// A window gets another size and nobody makes another surface: the surface goes on to say the old
/// one until it was connected anew, or has a picture. The engine asks again when that is so.
#[test]
fn e2e_a_size_that_the_surface_learns_late() {
    let _gpu = on_android();
    let (before, after) = ((96, 60), (120, 50));
    place(1, window(before, 1));
    android::look(true);
    let mut eng = engine_on(1);
    let round = |eng: &mut Engine| {
        let stats = eng.render(&frame_of(&globe(eng.size()), eng.turn(), GLOBE)).unwrap();
        (stats.presents, stats.swapchain_recreations)
    };
    assert_eq!([round(&mut eng), round(&mut eng)], [(1, 0); 2]);
    place(1, window(after, 1));
    eng.resize(after.0, after.1).unwrap();
    assert_eq!(eng.size(), before, "this is no surface of Android");
    // With the next swapchain the surface knows. That one still has the old size, and so has the
    // frame.
    assert_eq!(round(&mut eng), (1, 1));
    assert!(android::shown(1).unwrap().was_stretched);
    assert_eq!(round(&mut eng), (0, 1));
    assert_eq!((eng.size(), round(&mut eng)), (after, (1, 0)));
    let shown = android::shown(1).unwrap();
    assert_eq!((shown.width, shown.height, shown.was_turned, shown.was_stretched), (after.0, after.1, false, false));
    // And that was it.
    assert_eq!([round(&mut eng), round(&mut eng)], [(1, 0); 2]);
}

/// The land's images are as large as the target, and a picture is drawn to a swapchain that is old as soon as it
/// is made. So they are made for that one, too, and once more for the next. (Whoever hears that they are not there
/// takes the land away for good.) A new surface learns it late if its window changes before the first picture.
#[test]
fn e2e_land_fits_a_size_that_is_learned_late() {
    let _gpu = on_android();
    let (before, after) = ((96, 60), (120, 50));
    android::look(true);
    let land = &World::with_lines().corners;
    let mut off = engine(before.0, before.1, SDR);
    off.set_land(Some(land)).unwrap();
    let features = GLOBE.with(Features::LAND).with(Features::RIVERS);
    let mut differs = |shown: &Shown, view: &View, features: Features| apart(&rgb(shown), &upright(&mut off, view, features)).1;
    for is_new in [false, true] {
        place(1, window(before, 1));
        let mut eng = engine_on(1);
        eng.set_land(Some(land)).unwrap();
        let round = |eng: &mut Engine| {
            let stats = eng.render(&frame_of(&globe(eng.size()), eng.turn(), features));
            let stats = stats.unwrap_or_else(|e| panic!("a new surface: {is_new}: {e}"));
            (stats.presents, stats.swapchain_recreations)
        };
        assert_eq!([round(&mut eng), round(&mut eng)], [(1, 0); 2]);
        if is_new {
            eng.attach_surface(SurfaceSource::played(1)).unwrap();
        }
        place(1, window(after, 1));
        eng.resize(after.0, after.1).unwrap();
        // The next swapchain still has the old size, and so has the picture.
        assert_eq!((round(&mut eng), eng.size()), ((1, 1), before), "a new surface: {is_new}");
        let old = android::shown(1).unwrap();
        assert_eq!(round(&mut eng), (0, 1), "a new surface: {is_new}");
        assert_eq!((eng.size(), round(&mut eng)), (after, (1, 0)), "a new surface: {is_new}");
        let new = android::shown(1).unwrap();
        for (shown, size, is_old) in [(old, before, true), (new, after, false)] {
            assert_eq!((shown.width, shown.height, shown.was_turned, shown.was_stretched), (size.0, size.1, false, is_old));
            // (At a coast, and at the edge of the Earth, a picture that is turned has other samples.)
            let [with_land, without] = [features, GLOBE].map(|features| differs(&shown, &globe(size), features));
            assert!(with_land < 0.03 && without > 0.1, "a new surface: {is_new}, {size:?}: {with_land}, without land {without}");
        }
        drop(eng);
        assert_eq!(android::surfaces(1), 0);
    }
}

/// So are the images that a picture takes in which something stands, with land in it and without.
#[test]
fn e2e_depth_fits_a_size_that_is_learned_late() {
    let _gpu = on_android();
    let _middle = pixels_by_their_middle();
    let (before, after) = ((96, 60), (120, 50));
    android::look(true);
    let mut off = engine(before.0, before.1, SDR);
    off.set_land(Some(&World::with_lines().corners)).unwrap();
    for land in [false, true] {
        let what = format!("land: {land}");
        place(1, window(before, 1));
        let mut eng = engine_on(1);
        eng.set_land(land.then_some(&World::with_lines().corners)).unwrap();
        eng.set_depth(true).unwrap();
        let features = if land { GLOBE.with(Features::LAND).with(Features::RIVERS) } else { GLOBE };
        let round = |eng: &mut Engine| {
            let mut frame = frame_of(&globe(eng.size()), eng.turn(), features);
            frame.deep = true;
            let stats = eng.render(&frame).unwrap_or_else(|e| panic!("{what}: {e}"));
            (stats.presents, stats.swapchain_recreations)
        };
        assert_eq!([round(&mut eng), round(&mut eng)], [(1, 0); 2], "{what}");
        place(1, window(after, 1));
        eng.resize(after.0, after.1).unwrap();
        // The next swapchain still has the old size, and so has the frame that is drawn to it.
        assert_eq!((round(&mut eng), eng.size()), ((1, 1), before), "{what}");
        assert!(android::shown(1).unwrap().was_stretched, "{what}");
        assert_eq!(round(&mut eng), (0, 1), "{what}");
        assert_eq!((eng.size(), round(&mut eng)), (after, (1, 0)), "{what}");
        let shown = android::shown(1).unwrap();
        assert_eq!((shown.width, shown.height, shown.was_turned, shown.was_stretched), (after.0, after.1, false, false), "{what}");
        let found = apart(&rgb(&shown), &upright(&mut off, &globe(after), features));
        // (At the coast, and at the edge of the Earth, a picture that is turned has other samples.)
        assert!(found.1 < 0.03, "{what}: {found:?}");
        drop(eng);
        assert_eq!(android::surfaces(1), 0);
    }
}

/// Buildings are drawn the way that a display is turned, and with no more pixels than its surface wants, as all else is. What
/// they take for that, samples of colour and of depth, is as large as the picture, and not as the window. (On a display that
/// is turned the edge of a wall goes through other samples of a pixel.)
#[test]
fn e2e_a_turned_display_has_the_same_buildings() {
    let _gpu = on_android();
    let _middle = pixels_by_their_middle();
    android::look(true);
    let (built, view) = street::in_sight((1, 1));
    let give = |eng: &mut Engine| {
        eng.set_depth(true).unwrap();
        eng.set_houses(Some(&built.meshes)).unwrap();
    };
    let frame = |view: &View, turn, features| {
        let mut frame = Frame::new();
        let scene = Scene { houses: Some(&built.houses), ..Scene::default() };
        build_frame_turned(&mut frame, view, turn, &scene, &Settings { features, tier: 1, output: SDR }).expect("frame");
        frame
    };
    let bare = GLOBE.with(Features::AIR_TABLE);
    let features = bare.with(Features::BUILDINGS);
    let mut off = engine(1, 1, SDR);
    give(&mut off);
    for turn in TURNS {
        place(1, window(turn.size((90, 160)), turn as u32));
        let surface = Some(SurfaceSource::played(1).at_most(64));
        let mut eng = Engine::new(&EngineConfig { surface, ..EngineConfig::offscreen(1, 1, SDR, None) }).expect("an engine");
        let size = turn.size((64, 114));
        assert_eq!((eng.size(), eng.turn()), (size, turn));
        give(&mut eng);
        let view = View { width: size.0, height: size.1, ..view };
        for _ in 0..2 {
            assert_eq!(eng.render(&frame(&view, turn, features)).unwrap().presents, 1, "{turn:?}");
        }
        let shown = android::shown(1).expect("a picture");
        assert_eq!((shown.width, shown.height, shown.was_turned, shown.was_stretched), (size.0, size.1, false, true), "{turn:?}");
        off.resize(size.0, size.1).unwrap();
        let [without, right] = [bare, features].map(|features| {
            off.render(&frame(&view, Turn::None, features)).unwrap();
            decode_rgb8(off.pixel_layout(), off.pixels())
        });
        let others = |a: &[[u8; 3]]| a.iter().zip(&right).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 2)).count();
        let (covered, wrong) = (others(&without), others(&rgb(&shown)));
        assert!(covered > 1_000, "{turn:?}: {covered} pixels show buildings");
        assert!(wrong <= if turn == Turn::None { 0 } else { covered / 10 }, "{turn:?}: {wrong} pixels are others, of {covered}");
    }
}

/// Programs for names belong to one way in which a display can be turned. A frame that was built for another one is
/// not drawn, and nothing is prepared for it either.
#[test]
fn e2e_nothing_is_prepared_for_a_display_that_was_turned_since() {
    let _gpu = on_android();
    let size = (160, 100);
    place(1, window(size, 1));
    let mut eng = engine_on(1);
    eng.set_names(Some(&few_names().words)).unwrap();
    let [now, before] = [eng.turn(), Turn::None].map(|turn| frame_of(&norway(0, size), turn, NAMED));
    assert_ne!(now.turned, before.turned);
    let sent = calls(|| assert_eq!(eng.prepare(&before), Ok(0)));
    assert_eq!(sent, [], "for a display that is not turned like that");
    // The globe and the names.
    assert_eq!(eng.prepare(&now), Ok(2));
    let stats = eng.render(&now).unwrap();
    assert_eq!((stats.presents, stats.pipelines_created), (1, 0));
    // On no display nothing is turned.
    let mut off = engine(size.0, size.1, SDR);
    assert_eq!(off.prepare(&now).err(), Some(GpuError::FrameMismatch));
    assert_eq!(off.render(&now).err(), Some(GpuError::FrameMismatch));
}

/// Everything asked for is on Android's list. (The rest of it is watched: whoever breaks a rule of
/// Vulkan there, or of Android's, fails when the lock is given back.)
#[test]
fn e2e_a_swapchain_for_a_phone() {
    let _gpu = on_android();
    place(1, window((60, 96), 0));
    let mut eng = engine_on(1);
    eng.render(&frame_of(&globe(eng.size()), eng.turn(), GLOBE)).unwrap();
    let made = eng.swapchain().unwrap();
    assert_eq!((made.format, made.present_mode, made.images), (VK_FORMAT_R8G8B8A8_UNORM, VK_PRESENT_MODE_FIFO_KHR, 3));
    assert_eq!((made.bytes, eng.output()), (3 * 60 * 96 * 4, SDR));
}

/// Whether pictures wait for the display may change at any time. That takes one other swapchain,
/// and none if they do already what is asked for. It holds for every surface from then on, also for
/// one that cannot do without waiting, which says so.
#[test]
fn e2e_pictures_wait_for_the_display_or_do_not() {
    const WAIT: u32 = VK_PRESENT_MODE_FIFO_KHR;
    const LAST: u32 = VK_PRESENT_MODE_MAILBOX_KHR;
    let _gpu = on_android();
    place(1, window((60, 96), 0));
    let mut eng = engine_on(1);
    let round = |eng: &mut Engine| {
        let stats = eng.render(&frame_of(&globe(eng.size()), eng.turn(), GLOBE)).unwrap();
        (stats.presents, stats.swapchain_recreations, eng.swapchain().unwrap().present_mode)
    };
    assert_eq!([round(&mut eng), round(&mut eng)], [(1, 0, WAIT); 2]);
    for (vsync, before, after) in [(true, WAIT, WAIT), (false, WAIT, LAST), (false, LAST, LAST), (true, LAST, WAIT), (false, WAIT, LAST)] {
        assert_eq!(eng.set_vsync(vsync), Ok(vsync));
        let made = u32::from(before != after);
        assert_eq!([round(&mut eng), round(&mut eng)], [(1, made, after), (1, 0, after)], "{before} to {after}");
    }

    // Another window, and what somebody wishes for while there is none.
    for (address, vsync, mode) in [(2, None, LAST), (3, Some(true), WAIT), (1, Some(false), LAST)] {
        eng.detach_surface().unwrap();
        assert!(vsync.is_none_or(|vsync| eng.set_vsync(vsync) == Ok(vsync)));
        place(address, window((60, 96), address as u32));
        eng.attach_surface(SurfaceSource::played(address)).unwrap();
        assert_eq!([round(&mut eng), round(&mut eng)], [(1, 1, mode), (1, 0, mode)], "window {address}");
    }

    // The surface is lost and has not said so yet.
    {
        let (command, result) = ("vkGetPhysicalDeviceSurfacePresentModesKHR", VK_ERROR_SURFACE_LOST_KHR);
        let _lost = answer(&[Answer { command, after: 0, times: 1, result, done: false }]);
        assert_eq!(eng.set_vsync(true), Ok(true));
    }
    assert_eq!(eng.render(&frame_of(&globe(eng.size()), eng.turn(), GLOBE)).err(), Some(GpuError::SurfaceLost));
    eng.detach_surface().unwrap();
    eng.attach_surface(SurfaceSource::played(1)).unwrap();
    assert_eq!(round(&mut eng), (1, 1, WAIT));

    // A display for which every picture waits.
    let _only = change_reports(|report| {
        if let Report::PresentModes(modes) = report {
            modes.retain(|mode| *mode == WAIT);
        }
    });
    assert_eq!(eng.set_vsync(false), Ok(true));
    assert_eq!(round(&mut eng), (1, 0, WAIT));
    // And no display at all.
    assert_eq!(engine(8, 8, SDR).set_vsync(true), Err(GpuError::NoTarget));
}

/// What stands in for Android would say so if somebody drew into a window that is gone, kept a
/// surface of it, or made two for one. If it did not, the tests with it would prove nothing.
#[test]
fn e2e_the_played_android_notices() {
    let _gpu = on_android();
    let picture = |eng: &mut Engine| eng.render(&frame_of(&globe(eng.size()), eng.turn(), GLOBE));
    let noticed = |what: &str| {
        let found = take_violations();
        assert!(found.iter().any(|line| line.contains(what)), "nobody noticed: {what}\n{found:?}");
    };
    place(1, window((60, 40), 0));
    let mut eng = engine_on(1);
    assert_eq!(picture(&mut eng).unwrap().presents, 1);
    assert_eq!(take_violations(), [""; 0]);

    // A window has one surface.
    let surface = Some(SurfaceSource::played(1));
    let second = EngineConfig { width: 0, height: 0, output: SDR, vulkan_library: None, surface, vsync: true };
    assert!(Engine::new(&second).is_err());
    noticed("vkCreateAndroidSurfaceKHR: the window has a surface");

    // It is taken away while the engine goes on.
    place(1, None);
    assert_eq!(picture(&mut eng).err(), Some(GpuError::SurfaceLost));
    noticed("vkAcquireNextImageKHR: its window is not there");
    drop(eng);
    noticed("vkDestroySwapchainKHR: its window is not there");

    // There never was one.
    let surface = Some(SurfaceSource::played(2));
    assert!(Engine::new(&EngineConfig { surface, ..second }).is_err());
    noticed("vkCreateAndroidSurfaceKHR: its window is not there");

    // Nobody turns the picture: people see it right, but it was the display that turned it.
    place(1, window((60, 40), 0));
    android::look(true);
    let mut eng = engine_on(1);
    assert_eq!(picture(&mut eng).unwrap().presents, 1);
    place(1, window((60, 40), 2));
    assert_eq!(picture(&mut eng).unwrap().presents, 1);
    assert!(android::shown(1).unwrap().was_turned);
}
