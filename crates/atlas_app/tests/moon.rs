//! The Moon in the program: on by itself, off by an option or a key, where it is at the time that is
//! shown, and eyes that get used to its light.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::{Geodetic, moon::moon_ecef, planets::planets, sun::sun_direction_ecef};
use atlas_globe::look::{Eyes, NIGHT_EXPOSURE, exposure_for, light_in_view_with};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::PathBuf;
use std::process::Command;

const HAS_WINDOWS: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));
/// The night from 2024-03-25 to 26, a day after full Moon, on the coast of Spain.
const TIME: f64 = 1_711_411_200.0;
/// There, and to where the Moon stands according to the almanac (`tests/e2e/tests/moon.rs`).
const PLACE: [(&str, f64); 6] =
    [("--lat", 40.0), ("--lon", 0.0), ("--alt", 100.0), ("--heading", 168.0), ("--pitch", 43.5), ("--fov", 10.0)];
const EXPOSURE: f32 = 5.0;
const SIZE: (u32, u32) = (160, 100);
/// What the program has switched on by itself, but for the land, which there is none of in this
/// picture, and the aurora.
const PARTS: Features =
    Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::MOON).with(Features::PLANETS).with(Features::DITHER);

/// The program with this place, time and exposure.
fn atlas() -> Command {
    let mut atlas = atlas_by_itself();
    atlas.args(["--exposure", &EXPOSURE.to_string()]);
    atlas
}

/// The same, with the exposure that it finds.
fn atlas_by_itself() -> Command {
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    // (Stars came later than this, and are what `stars.rs` is about. Then came light and shadow on the ground, and
    // `relief.rs`.)
    atlas.args(["--size", "160x100", "--tier", "1", "--no-land", "--no-names", "--no-stars", "--no-relief", "--no-aurora"]);
    atlas.args(["--time", &TIME.to_string()]);
    for (option, value) in PLACE {
        atlas.args([option, &value.to_string()]);
    }
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    atlas
}

/// What it prints, and what it complains about, and whether it ended well.
fn run(mut atlas: Command) -> (bool, String, String) {
    let run = atlas.output().expect("start the program");
    (run.status.success(), String::from_utf8_lossy(&run.stdout).to_string(), String::from_utf8_lossy(&run.stderr).to_string())
}

fn file(name: &str) -> PathBuf {
    e2e::source::artefacts("moon").join(name)
}

fn view(time: f64, exposure: f32) -> View {
    let [lat, lon, alt, heading, pitch, fov] = PLACE.map(|(_, value)| value);
    let at = Geodetic::from_degrees(lat, lon, alt);
    let camera = Camera::from_geodetic(at, heading.to_radians(), pitch.to_radians(), 0.0, fov.to_radians());
    let sun_dir = sun_direction_ecef(time);
    View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure }
}

/// The picture file that it should write.
fn picture(time: f64, features: Features) -> Vec<u8> {
    picture_at(EXPOSURE, time, features)
}

fn picture_at(exposure: f32, time: f64, features: Features) -> Vec<u8> {
    let view = view(time, exposure);
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let mut frame = Frame::new();
    let scene = Scene { moon: Some(moon_ecef(time)), planets: &planets(time), ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: OutputMode::SdrSrgb }).expect("frame");
    eng.render(&frame).expect("offscreen");
    atlas_png::encode_rgb8(SIZE.0, SIZE.1, &decode_rgb8(eng.pixel_layout(), eng.pixels()).concat())
}

#[test]
fn e2e_the_moon_has_its_switch_on_the_command_line() {
    let _gpu = gpu_lock();
    let out = file("picture.png");
    let look = |options: &[&str]| {
        let mut atlas = atlas();
        atlas.args(options).args(["--measure", "--out"]).arg(&out);
        let (ended_well, said, complaint) = run(atlas);
        assert!(ended_well && complaint.is_empty(), "{options:?}: {said}{complaint}");
        (std::fs::read(&out).expect("the picture"), said)
    };
    let (with, without) = (look(&[]), look(&["--no-moon"]));
    assert!(with.0 == picture(TIME, PARTS), "not the picture with the Moon");
    assert!(without.0 == picture(TIME, PARTS.without(Features::MOON)), "not the picture without it");
    assert!(with.0 != without.0, "the Moon is not in the picture");
    assert!(with.1.contains(", moon on") && without.1.contains(", moon off"), "{}{}", with.1, without.1);
}

/// The key that switches it, and the ones that turn time: it goes with the sun, not with the clock on
/// the wall, nor does it stay where it was when the window opened.
#[test]
fn e2e_window_switches_the_moon_and_moves_it_with_the_time() {
    let _gpu = gpu_lock();
    let shots = ["there", "gone", "back", "later"].map(|name| file(&format!("{name}.png")));
    let [there, gone, back, later] = shots.each_ref().map(|path| path.display());
    let press = "press m\nrelease m\n";
    let script = format!("capture {there}\n{press}capture {gone}\n{press}capture {back}\npress .\nframes 4\nrelease .\ncapture {later}\n",);
    let path = file("script.txt");
    std::fs::write(&path, script).expect("write the script");
    let mut atlas = atlas();
    atlas.args(["--window", "--script"]).arg(&path);
    let (ended_well, said, complaint) = run(atlas);
    if !HAS_WINDOWS {
        assert!(!ended_well && complaint.contains("windows are not supported on this platform yet"), "{said}{complaint}");
        return;
    }
    assert!(ended_well && e2e::watched(&said), "{said}{complaint}");
    // Four frames of a sixtieth of a second, in each of which an hour goes by per second.
    let moved = (0..4).fold(TIME, |time, _| time + 3600.0 / 60.0);
    let expected = [picture(TIME, PARTS), picture(TIME, PARTS.without(Features::MOON)), picture(TIME, PARTS), picture(moved, PARTS)];
    for (path, expected) in shots.iter().zip(&expected) {
        let shown = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        // (Where the camera was in the end is there too: a wheel that somebody turns over the window moves it.)
        assert!(shown == *expected, "not the picture that should be on show: {}\n{said}", path.display());
    }
    assert!(expected[0] != expected[1] && expected[0] != expected[3], "pictures that prove nothing");
}

/// Nobody has given an exposure. When the window opens in a night by full Moon, eyes are used to its
/// light. Without the Moon they open as far as they can, and with it they close again.
#[test]
fn e2e_window_eyes_get_used_to_moonlight() {
    let _gpu = gpu_lock();
    let shots = ["opened", "without", "again"].map(|name| file(&format!("eyes_{name}.png")));
    let [opened, without, again] = shots.each_ref().map(|path| path.display());
    let press = "press m\nrelease m\nframes 300\n";
    let script = format!("capture {opened}\n{press}capture {without}\n{press}capture {again}\n");
    let path = file("eyes.txt");
    std::fs::write(&path, script).expect("write the script");
    let mut atlas = atlas_by_itself();
    atlas.args(["--window", "--script"]).arg(&path);
    let (ended_well, said, complaint) = run(atlas);
    if !HAS_WINDOWS {
        assert!(!ended_well && complaint.contains("windows are not supported on this platform yet"), "{said}{complaint}");
        return;
    }
    assert!(ended_well && e2e::watched(&said), "{said}{complaint}");

    let moonlit = exposure_for(light_in_view_with(&view(TIME, 1.0), PARTS, Some(moon_ecef(TIME))));
    assert!((2.0e5..3.0e5).contains(&moonlit), "no night by full Moon: {moonlit}");
    let mut eyes = Eyes::used_to(moonlit);
    let mut after = |goal: Option<f32>| {
        (0..300).for_each(|_| _ = goal.map(|goal| eyes.adapt(goal, 1.0 / 60.0)));
        eyes.exposure()
    };
    let expected = [
        picture_at(after(None), TIME, PARTS),
        picture_at(after(Some(NIGHT_EXPOSURE)), TIME, PARTS.without(Features::MOON)),
        picture_at(after(Some(moonlit)), TIME, PARTS),
    ];
    for (path, expected) in shots.iter().zip(&expected) {
        let shown = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(shown == *expected, "not the picture that should be on show: {}\n{said}", path.display());
    }
    assert!(expected[0] != expected[1] && expected[0] == expected[2], "pictures that prove nothing");
}
