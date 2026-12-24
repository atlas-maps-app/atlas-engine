//! The planets in the program: on by themselves, off by an option or a key, and where they are at the
//! time that is shown.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::{Geodetic, moon::moon_ecef, planets::planets, sun::sun_direction_ecef};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::PathBuf;
use std::process::Command;

const HAS_WINDOWS: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));
/// The night from 2024-11-27 to 28, without a Moon, on the coast of Spain.
const TIME: f64 = 1_732_752_000.0;
/// There, and to where Jupiter stands: right ascension 76.579 and declination 22.172 degrees, says
/// the almanac (`crates/atlas_geo/tests/planets.rs`).
const PLACE: [(&str, f64); 6] =
    [("--lat", 40.0), ("--lon", 0.0), ("--alt", 100.0), ("--heading", 153.64), ("--pitch", 70.54), ("--fov", 10.0)];
/// By which it is about as bright as white.
const EXPOSURE: f32 = 5000.0;
const SIZE: (u32, u32) = (160, 100);
/// What the program has switched on by itself, but for the land, which there is none of in this
/// picture, and the aurora.
const PARTS: Features = Features::ALL.with(Features::SUN).with(Features::MOON).with(Features::PLANETS).with(Features::DITHER);

/// The program with this place, time and exposure.
fn atlas() -> Command {
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    // (Stars came later than this, and are what `stars.rs` is about. Then came light and shadow on the ground, and
    // `relief.rs`.)
    atlas.args(["--size", "160x100", "--tier", "1", "--no-land", "--no-names", "--no-stars", "--no-relief", "--no-aurora"]);
    atlas.args(["--time", &TIME.to_string()]);
    atlas.args(["--exposure", &EXPOSURE.to_string()]);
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
    e2e::source::artefacts("planets").join(name)
}

/// Its pixels.
fn pixels(time: f64, features: Features) -> Vec<[u8; 3]> {
    let [lat, lon, alt, heading, pitch, fov] = PLACE.map(|(_, value)| value);
    let at = Geodetic::from_degrees(lat, lon, alt);
    let camera = Camera::from_geodetic(at, heading.to_radians(), pitch.to_radians(), 0.0, fov.to_radians());
    let sun_dir = sun_direction_ecef(time);
    let view = View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: EXPOSURE };
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let mut frame = Frame::new();
    let scene = Scene { moon: Some(moon_ecef(time)), planets: &planets(time), ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: OutputMode::SdrSrgb }).expect("frame");
    eng.render(&frame).expect("offscreen");
    decode_rgb8(eng.pixel_layout(), eng.pixels())
}

/// The picture file that the program should write.
fn picture(time: f64, features: Features) -> Vec<u8> {
    atlas_png::encode_rgb8(SIZE.0, SIZE.1, &pixels(time, features).concat())
}

#[test]
fn e2e_planets_have_their_switch_on_the_command_line() {
    let _gpu = gpu_lock();
    let out = file("picture.png");
    let look = |options: &[&str]| {
        let mut atlas = atlas();
        atlas.args(options).args(["--measure", "--out"]).arg(&out);
        let (ended_well, said, complaint) = run(atlas);
        assert!(ended_well && complaint.is_empty(), "{options:?}: {said}{complaint}");
        (std::fs::read(&out).expect("the picture"), said)
    };
    let (with, without) = (look(&[]), look(&["--no-planets"]));
    assert!(with.0 == picture(TIME, PARTS), "not the picture with the planets");
    assert!(without.0 == picture(TIME, PARTS.without(Features::PLANETS)), "not the picture without them");
    assert!(with.1.contains(", planets on") && without.1.contains(", planets off"), "{}{}", with.1, without.1);

    // The brightest there is stands in the middle, within a tenth of a degree.
    let brightest =
        pixels(TIME, PARTS).iter().enumerate().max_by_key(|(_, rgb)| rgb[1]).map(|(i, rgb)| (i as u32 % SIZE.0, i as u32 / SIZE.0, *rgb));
    let (x, y, rgb) = brightest.expect("a pixel");
    assert!((79..=80).contains(&x) && (49..=50).contains(&y) && rgb[1] > 100, "{rgb:?} at {x} {y}");
}

/// The key that switches them, and the one that turns time: they go round with the sky, not with the
/// clock on the wall, nor do they stay where they were when the window opened.
#[test]
fn e2e_window_switches_the_planets_and_moves_them_with_the_time() {
    let _gpu = gpu_lock();
    let shots = ["there", "gone", "back", "later"].map(|name| file(&format!("{name}.png")));
    let [there, gone, back, later] = shots.each_ref().map(|path| path.display());
    let press = "press o\nrelease o\n";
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
    assert!(ended_well && said.contains("the order of Vulkan calls was watched"), "{said}{complaint}");
    // Four frames of a sixtieth of a second, in each of which an hour goes by per second.
    let moved = (0..4).fold(TIME, |time, _| time + 3600.0 / 60.0);
    let expected = [picture(TIME, PARTS), picture(TIME, PARTS.without(Features::PLANETS)), picture(TIME, PARTS), picture(moved, PARTS)];
    for (path, expected) in shots.iter().zip(&expected) {
        let shown = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(shown == *expected, "not the picture that should be on show: {}", path.display());
    }
    assert!(expected[0] != expected[1] && expected[0] != expected[3], "pictures that prove nothing");
}
