//! The window by night: the exposure follows the light as eyes do, and the
//! northern lights move over a camera at rest, in the real program.
//!
//! As in window.rs the program is started with a script, and what it must show
//! is worked out here and drawn offscreen.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Settings, build_frame_under};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::{Geodetic, sun::sun_direction_ecef};
use atlas_globe::look::{DAY_EXPOSURE, Eyes, NIGHT_EXPOSURE, exposure_for, look};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::PathBuf;
use std::process::Command;

const HAS_WINDOWS: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));
/// 2023-11-14, 22:13 UTC: midnight in northern Norway.
const TIME: f64 = 1_700_000_000.0;
const SIZE: (u32, u32) = (320, 200);
const KP: f32 = 4.0;
/// What the program has switched on by itself, but for the aurora.
const PARTS: Features = Features::ALL.with(Features::DITHER);

/// Tromso, looking north and up.
fn camera() -> Camera {
    let place = Geodetic::from_degrees(69.6, 19.0, 400.0);
    Camera::from_geodetic(place, 0.0, 25.0f64.to_radians(), 0.0, 60.0f64.to_radians())
}

fn view(exposure: f32) -> View {
    let (width, height) = SIZE;
    View { camera: camera(), width, height, sun_dir: sun_direction_ecef(TIME), sun_illuminance: SUN, exposure }
}

fn file(name: &str) -> PathBuf {
    e2e::source::artefacts("night").join(name)
}

/// Runs the program there with a script and returns what it printed.
fn watch(name: &str, script: &str) -> Option<String> {
    let path = file(&format!("{name}.txt"));
    std::fs::write(&path, script).expect("write the script");
    let mut atlas = Command::new(env!("CARGO_BIN_EXE_atlas"));
    atlas.args(["--window", "--size", "320x200", "--tier", "1", "--time", &TIME.to_string(), "--aurora", &KP.to_string()]);
    atlas.args(["--lat", "69.6", "--lon", "19", "--alt", "400", "--pitch", "25", "--fov", "60", "--script"]).arg(&path);
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    let run = atlas.output().expect("start the program");
    let (out, err) = (String::from_utf8_lossy(&run.stdout).to_string(), String::from_utf8_lossy(&run.stderr).to_string());
    if !HAS_WINDOWS {
        assert!(!run.status.success() && err.contains("windows are not supported on this platform yet"), "{out}{err}");
        return None;
    }
    assert!(run.status.success(), "{name}: the program failed\n{out}{err}");
    assert!(out.contains("the order of Vulkan calls was watched"), "{out}");
    Some(out)
}

/// The picture file the program should have written.
fn picture(exposure: f32, seconds: f64, features: Features) -> Vec<u8> {
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let mut frame = Frame::new();
    let settings = Settings { features, tier: 1, output: OutputMode::SdrSrgb };
    build_frame_under(&mut frame, &view(exposure), &Sky { kp: KP, seconds }, &settings).expect("frame");
    eng.render(&frame).expect("offscreen");
    let rgb: Vec<u8> = decode_rgb8(eng.pixel_layout(), eng.pixels()).concat();
    atlas_png::encode_rgb8(SIZE.0, SIZE.1, &rgb)
}

#[test]
fn e2e_window_eyes_adapt_until_the_aurora_shows() {
    let _gpu = gpu_lock();
    let shots: Vec<PathBuf> = ["day", "opening", "adapted", "off", "darker"].iter().map(|n| file(&format!("{n}.png"))).collect();
    // A script starts with the exposure of the day; X lets it follow the light.
    let script = format!(
        "capture {}\npress x\nrelease x\nframes 40\ncapture {}\nframes 160\ncapture {}\npress n\nrelease n\ncapture {}\npress n\npress -\ncapture {}\n",
        shots[0].display(),
        shots[1].display(),
        shots[2].display(),
        shots[3].display(),
        shots[4].display()
    );
    let Some(_) = watch("eyes", &script) else { return };

    let goal = exposure_for(look(&view(1.0), KP).brightest);
    assert_eq!(goal, NIGHT_EXPOSURE, "it is as dark as it gets there");
    let (mut eyes, mut seconds) = (Eyes::used_to(DAY_EXPOSURE), TIME);
    let mut frames = |n: usize| {
        for _ in 0..n {
            eyes.adapt(goal, 1.0 / 60.0);
            seconds += 1.0 / 60.0;
        }
        (eyes.exposure(), seconds)
    };
    let lit = PARTS.with(Features::AURORA);
    let (opening, after_40) = frames(40);
    let (adapted, after_200) = frames(160);
    assert!((100.0..NIGHT_EXPOSURE / 2.0).contains(&opening) && adapted == NIGHT_EXPOSURE, "{opening} then {adapted}");
    let expected = [
        // By day's exposure it is far too faint, and not even drawn.
        picture(DAY_EXPOSURE, TIME, PARTS),
        picture(opening, after_40, lit),
        picture(adapted, after_200, lit),
        picture(adapted, after_200, PARTS),
        picture(adapted * 0.5, after_200, lit),
    ];
    for (path, expected) in shots.iter().zip(&expected) {
        let shown = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(shown == *expected, "not the picture that should be on show: {}", path.display());
    }
    assert!(expected[0] == expected[3] && expected[1] != expected[2] && expected[2] != expected[4], "pictures that prove nothing");
}

/// The camera rests, the time of day stands still, and yet there is something
/// to draw: fifteen times a second, until the lights go out.
#[test]
fn e2e_window_draws_a_still_aurora_at_its_own_pace() {
    let _gpu = gpu_lock();
    let script = "live 0.5\npress x\nrelease x\nframes 200\nlive 3\npress n\nrelease n\nlive 0.5\n";
    let Some(out) = watch("pace", script) else { return };
    let frames: Vec<u32> = out.lines().filter_map(|l| l.strip_prefix("live: ")?.split(' ').next()?.parse().ok()).collect();
    assert_eq!(frames.len(), 3, "{out}");
    assert_eq!(frames[0], 1, "at the exposure of the day there is no aurora to move:\n{out}");
    // 45, or fewer on a busy machine; every frame of the screen would be 180.
    assert!((10..=47).contains(&frames[1]), "in three seconds:\n{out}");
    assert_eq!(frames[2], 1, "switched off:\n{out}");
}
