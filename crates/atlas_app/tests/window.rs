//! The program in a real window, driven through the window system.
//!
//! Each test starts the `atlas` binary with a script. Keys and pointer
//! movements in it are posted to the system's event queue and come back the
//! way a person's would. What the flight must look like is worked out here,
//! from the camera's own rules, and drawn offscreen.
//!
//! A small window appears for a few seconds, without taking the keyboard.
//! These tests need a screen session; where the platform has no window code
//! yet, they require the program to say so.

#![forbid(unsafe_code)]

use atlas_camera::{Camera, FlyConfig, FlyControls, Motion};
use atlas_frame::{Features, OutputMode, View};
use atlas_geo::{Geodetic, ecef_to_geodetic, sun::sun_direction_ecef};
use atlas_math::{DQuat, DVec3};
use e2e::{SUN, decode_rgb8, engine, globe_frame, gpu_lock};
use std::path::PathBuf;
use std::process::Command;

const HAS_WINDOWS: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));
/// 2023-11-15, late morning over Europe.
const TIME: f64 = 1_700_045_000.0;
/// What the program has switched on by itself, but for the aurora, which does
/// not show by day.
const PARTS: Features = Features::ALL.with(Features::SUN).with(Features::DITHER);

/// How the program flies, as documented: 0.8 altitudes per second, following
/// the ground.
const RULES: FlyConfig = FlyConfig { speed_per_altitude: 0.8, min_speed: 5.0, min_altitude: Some(2.0), follow_ground: true };

/// Runs the program with a script and returns what it printed.
fn fly(name: &str, size: &str, script: &str) -> Option<String> {
    let path = file(&format!("{name}.txt"));
    std::fs::write(&path, script).expect("write the script");
    let mut atlas = Command::new(env!("CARGO_BIN_EXE_atlas"));
    atlas.args(["--window", "--size", size, "--tier", "1", "--time", &TIME.to_string()]);
    atlas.args(["--lat", "45", "--lon", "5", "--alt", "4000000", "--pitch", "-60", "--script"]).arg(&path);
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
    // The program checks this itself at the end, in builds that can.
    assert!(out.contains("the order of Vulkan calls was watched"), "{out}");
    Some(out)
}

fn file(name: &str) -> PathBuf {
    e2e::source::artefacts("window").join(name)
}

/// The words after `label` in the line that starts with it.
fn line<'a>(out: &'a str, label: &str) -> Vec<&'a str> {
    let line = out.lines().find_map(|l| l.strip_prefix(label));
    line.unwrap_or_else(|| panic!("no line `{label}` in:\n{out}")).split_whitespace().collect()
}

/// The camera the program ended with.
fn pose(out: &str) -> (DVec3, DQuat) {
    let v: Vec<f64> = line(out, "pose:").iter().map(|w| w.parse().expect("a number")).collect();
    (DVec3::new(v[0], v[1], v[2]), DQuat { x: v[3], y: v[4], z: v[5], w: v[6] })
}

fn start() -> Camera {
    let place = Geodetic::from_degrees(45.0, 5.0, 4.0e6);
    Camera::from_geodetic(place, 0.0, (-60.0f64).to_radians(), 0.0, 45.0f64.to_radians())
}

/// The picture file the program should have written for this camera.
fn picture(camera: Camera, features: Features, (width, height): (u32, u32)) -> Vec<u8> {
    let view = View { camera, width, height, sun_dir: sun_direction_ecef(TIME), sun_illuminance: SUN, exposure: 1.0 };
    let mut eng = engine(width, height, OutputMode::SdrSrgb);
    eng.render(&globe_frame(&view, features, 1, OutputMode::SdrSrgb)).expect("offscreen");
    let rgb: Vec<u8> = decode_rgb8(eng.pixel_layout(), eng.pixels()).concat();
    assert!(rgb.iter().any(|b| *b > 40), "a black picture proves nothing");
    atlas_png::encode_rgb8(width, height, &rgb)
}

#[test]
fn e2e_window_shows_the_flight_that_was_flown() {
    let _gpu = gpu_lock();
    let (first, last) = (file("flight_first.png"), file("flight_last.png"));
    let script = format!(
        "capture {}\npress w\nframes 20\npress e\nframes 15\nrelease w\nrelease e\nframes 4\ndrag 40 -25\npress left\nframes 12\nrelease left\nframes 3\ncapture {}\n",
        first.display(),
        last.display()
    );
    let Some(out) = fly("flight", "480x300", &script) else { return };

    // The same flight, by the camera's rules alone.
    let (mut camera, mut controls) = (start(), FlyControls::default());
    let mut frames = |controls: &mut FlyControls, n: usize| {
        for _ in 0..n {
            controls.step(&mut camera, &RULES, 1.0 / 60.0);
        }
    };
    controls.set(Motion::Forward, true);
    frames(&mut controls, 20);
    controls.set(Motion::BankRight, true);
    frames(&mut controls, 15);
    controls.release_all();
    frames(&mut controls, 4);
    controls.drag(40.0, -25.0, 300.0, 45.0f64.to_radians());
    controls.set(Motion::TurnLeft, true);
    frames(&mut controls, 12);
    controls.release_all();
    frames(&mut controls, 3);

    assert_eq!(pose(&out), (camera.pos, camera.orient), "the camera is elsewhere");
    assert!(ecef_to_geodetic(camera.pos).height < 3.2e6, "the flight went nowhere");
    for (path, camera, what) in [(first, start(), "the first picture"), (last, camera, "the last picture")] {
        let shown = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(shown == picture(camera, PARTS, (480, 300)), "{what} is not the one that should be on show ({})", path.display());
    }
}

/// At rest the program draws one frame, at the best tier, and then sleeps. In
/// motion it draws, and when the keys are let go it comes to rest again.
#[test]
fn e2e_window_draws_only_when_something_changes() {
    let _gpu = gpu_lock();
    let script = "live 1.5\npress w\nlive 1.5\nrelease w\nlive 3\nlive 0.5\n";
    let Some(out) = fly("rest", "320x200", script) else { return };
    let live: Vec<Vec<&str>> = out.lines().filter_map(|l| l.strip_prefix("live: ")).map(|l| l.split_whitespace().collect()).collect();
    let frames = |n: usize| live[n][0].parse::<u32>().expect("a count");
    let tier = |n: usize| live[n][4].trim_end_matches(',');
    // A tier given on the command line is kept; see the script's `--tier`.
    assert_eq!((frames(0), tier(0), live[0][6]), (1, "1", "true"), "at rest from the start:\n{out}");
    assert!(frames(1) >= 10, "in motion:\n{out}");
    assert_eq!((tier(2), live[2][6]), ("1", "true"), "coasting to rest:\n{out}");
    assert_eq!(frames(3), 1, "at rest again:\n{out}");
}

#[test]
fn e2e_window_keeps_up_with_resizing_switches_and_closing() {
    let _gpu = gpu_lock();
    let shots: Vec<PathBuf> = (0..4).map(|n| file(&format!("storm_{n}.png"))).collect();
    let mut script = String::new();
    for (n, (w, h)) in [(400, 260), (260, 400), (500, 200)].into_iter().enumerate() {
        script += &format!("resize {w} {h}\nframes 2\ncapture {}\n", shots[n].display());
    }
    // Graticule and atmosphere off; then the user closes the window.
    script += &format!("press g\nrelease g\npress t\nrelease t\ncapture {}\nclose\n", shots[3].display());
    let Some(out) = fly("storm", "320x200", &script) else { return };
    let sizes = [(400, 260), (260, 400), (500, 200), (500, 200)];
    for (n, (path, size)) in shots.iter().zip(sizes).enumerate() {
        let features = if n == 3 { PARTS.without(Features::ALL) } else { PARTS };
        let shown = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(shown == picture(start(), features, size), "picture {n} at {size:?}: {}", path.display());
    }
    assert_eq!(line(&out, "frames:")[1..], ["size:", "500x200", "quit:", "true"], "{out}");
}
