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
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::{Geodetic, ecef_to_geodetic, sun::sun_direction_ecef};
use atlas_math::{DQuat, DVec3};
use e2e::land::{World, shipped_file, shipped_files};
use e2e::lines::{shipped_line_files, some_roads};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::PathBuf;
use std::process::Command;

const HAS_WINDOWS: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));
/// 2023-11-15, late morning over Europe.
const TIME: f64 = 1_700_045_000.0;
/// What the program has switched on by itself, but for the aurora, which does
/// not show by day.
const PARTS: Features = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER).with(Features::LAND);

/// How the program flies, as documented: 0.8 altitudes per second, following
/// the ground.
const RULES: FlyConfig = FlyConfig { speed_per_altitude: 0.8, min_speed: 5.0, min_altitude: Some(2.0), follow_ground: true };

/// Runs the program with a script and returns what it printed.
fn fly(name: &str, size: &str, script: &str) -> Option<String> {
    fly_with_a_driver_that_says(name, size, script, "").map(|(out, _)| out)
}

/// The same, with an answer that the driver does not give by itself (`ATLAS_ANSWERS`).
/// Returns what the program complained about as well.
fn fly_with_a_driver_that_says(name: &str, size: &str, script: &str, answer: &str) -> Option<(String, String)> {
    fly_over(&[("--land", shipped_file())], name, size, script, answer)
}

/// The same over any ground: which files are on it, by option.
fn fly_over(ground: &[(&str, PathBuf)], name: &str, size: &str, script: &str, answer: &str) -> Option<(String, String)> {
    let path = file(&format!("{name}.txt"));
    std::fs::write(&path, script).expect("write the script");
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    // (Names came later than all of this, and lie over it: they are what `names.rs` is about. Then stars came,
    // which `stars.rs` is about, and light and shadow on the ground, which `relief.rs` is about.)
    atlas.args(["--window", "--no-names", "--no-stars", "--no-relief"]);
    atlas.args(["--size", size, "--tier", "1", "--time", &TIME.to_string()]);
    atlas.args(["--lat", "45", "--lon", "5", "--alt", "4000000", "--pitch", "-60", "--script"]).arg(&path);
    for (option, file) in ground {
        atlas.arg(option);
        // (An option that takes nothing has none.)
        if !file.as_os_str().is_empty() {
            atlas.arg(file);
        }
    }
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    if !answer.is_empty() {
        atlas.env("ATLAS_ANSWERS", answer);
    }
    let run = atlas.output().expect("start the program");
    let (out, err) = (String::from_utf8_lossy(&run.stdout).to_string(), String::from_utf8_lossy(&run.stderr).to_string());
    if !HAS_WINDOWS {
        assert!(!run.status.success() && err.contains("windows are not supported on this platform yet"), "{out}{err}");
        return None;
    }
    assert!(run.status.success(), "{name}: the program failed\n{out}{err}");
    // The program checks this itself at the end, in builds that can.
    assert!(e2e::watched(&out), "{out}");
    Some((out, err))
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
fn picture(camera: Camera, features: Features, size: (u32, u32)) -> Vec<u8> {
    picture_on_a_display(camera, features, size, 1.0)
}

/// The same on a display that has so many pixels where others have one.
fn picture_on_a_display(camera: Camera, features: Features, size: (u32, u32), density: f32) -> Vec<u8> {
    enlarged(camera, features, size, density, 1.0)
}

/// The same with the world drawn at such a scale.
fn enlarged(camera: Camera, features: Features, (width, height): (u32, u32), density: f32, scale: f32) -> Vec<u8> {
    let view = View { camera, width, height, density, sun_dir: sun_direction_ecef(TIME), sun_illuminance: SUN, exposure: 1.0 };
    let mut eng = engine(width, height, OutputMode::SdrSrgb);
    let mut frame = Frame::new();
    frame.scale = scale;
    let scene = Scene { land: World::given(&mut eng, features), ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: OutputMode::SdrSrgb }).expect("frame");
    eng.render(&frame).expect("offscreen");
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

/// At rest the program draws one frame as in flight, a moment later one at the best tier, and then it
/// sleeps. (Here the tier is given. So both would be the same, and there is one.) In motion it draws, and
/// when the keys are let go it comes to rest again.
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
    // Graticule and atmosphere off (the land stays); then the user closes the window.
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

/// The key that switches the land. Off, the picture is that of a program without
/// it, and of the land nothing is left on the GPU; on again, that of the beginning.
#[test]
fn e2e_window_switches_the_land() {
    let _gpu = gpu_lock();
    let shots: Vec<PathBuf> = ["there", "gone", "back"].iter().map(|n| file(&format!("land_{n}.png"))).collect();
    let script = format!(
        "capture {}\nmemory\npress c\nrelease c\ncapture {}\nframes 3\nmemory\npress c\nrelease c\ncapture {}\nmemory\npress c\nrelease c\nframes 3\nmemory\n",
        shots[0].display(),
        shots[1].display(),
        shots[2].display()
    );
    let Some(out) = fly("land", "400x260", &script) else { return };
    let shown: Vec<Vec<u8>> = shots.iter().map(|p| std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).collect();
    assert!(shown[0] == picture(start(), PARTS, (400, 260)), "the first picture");
    assert!(shown[1] == picture(start(), PARTS.without(Features::LAND), (400, 260)), "the picture without land");
    assert!(shown[2] == shown[0] && shown[1] != shown[0], "the land is not back");
    // Bytes, allocations and objects, each time. What land takes is the business of
    // `land_life.rs`; here, that a key gives all of it back.
    let memory = |line: &str| -> Vec<u64> { line.split_whitespace().filter_map(|word| word.parse().ok()).collect() };
    let there: Vec<Vec<u64>> = out.lines().filter_map(|line| line.strip_prefix("memory: ")).map(memory).collect();
    let [with, without, again, gone] = &there[..] else { panic!("{out}") };
    let corners = 4 * World::shipped().corners.words().len() as u64;
    assert!(with[0] - without[0] > corners && with[1] - without[1] == 4, "{there:?}");
    // The program for the globe without land was not there at the beginning. It stays, and so does the layout that it was
    // made for: with a table of the air there is one for each set of parts that a program reads.
    assert_eq!(again, &[with[0], with[1], with[2] + 2], "{there:?}");
    assert_eq!(gone, without, "{there:?}");
    // At least 13 objects of its own, a framebuffer, and the program for a globe with land.
    assert!(again[2] - without[2] >= 15, "{there:?}");
}

/// The keys for what is on the land, each by itself, and while the land is off. What a key takes
/// away is gone from the GPU too, and comes back as it was.
#[test]
fn e2e_window_switches_lakes_and_ice() {
    let _gpu = gpu_lock();
    let all = PARTS.with(Features::LAKES).with(Features::ICE);
    // The key that is pressed, and what is on show then.
    let steps = [
        ("", all),
        ("k", all.without(Features::LAKES)),
        ("i", PARTS),
        ("k", all.without(Features::ICE)),
        ("i", all),
        ("c", PARTS.without(Features::LAND)),
        // Off is off, but this one is not forgotten.
        ("k", PARTS.without(Features::LAND)),
        ("c", all.without(Features::LAKES)),
        ("k", all),
    ];
    let shots: Vec<PathBuf> = (0..steps.len()).map(|n| file(&format!("ground_{n}.png"))).collect();
    let mut script = String::new();
    for ((key, _), shot) in steps.iter().zip(&shots) {
        if !key.is_empty() {
            script += &format!("press {key}\nrelease {key}\n");
        }
        script += &format!("capture {}\nframes 3\nmemory\n", shot.display());
    }
    let ground: Vec<_> = ["--land", "--lakes", "--ice"].into_iter().zip(shipped_files()).collect();
    let Some((out, complaint)) = fly_over(&ground, "ground", "400x260", &script, "") else { return };
    assert!(complaint.is_empty(), "{complaint}");
    let mut pictures = Vec::new();
    for ((key, features), shot) in steps.iter().zip(&shots) {
        let shown = std::fs::read(shot).unwrap_or_else(|e| panic!("{}: {e}", shot.display()));
        assert!(shown == picture(start(), *features, (400, 260)), "after {key:?}: {}", shot.display());
        pictures.push(shown);
    }
    for (a, b) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3), (2, 5)] {
        assert!(pictures[a] != pictures[b], "{:?} and {:?} are the same", steps[a], steps[b]);
    }
    // Bytes and allocations.
    let memory = |line: &str| -> Vec<u64> { line.split_whitespace().filter_map(|word| word.parse().ok()).take(2).collect() };
    let there: Vec<Vec<u64>> = out.lines().filter_map(|line| line.strip_prefix("memory: ")).map(memory).collect();
    let [with_all, no_lakes, land, no_ice, again, none, still_none, no_lakes_again, at_last] = &there[..] else { panic!("{out}") };
    assert_eq!((with_all, no_lakes, none), (again, no_lakes_again, still_none), "{there:?}");
    assert_eq!(with_all, at_last, "{there:?}");
    // Each layer's own corners, to the size in which this driver counts.
    let words = |world: &World| 4 * world.corners.words().len() as u64;
    let both = words(World::everything()) - words(World::shipped());
    let (lakes, ice) = (with_all[0] - no_lakes[0], with_all[0] - no_ice[0]);
    assert!(lakes > 1_000_000 && ice > 1_000_000 && (lakes + ice).abs_diff(both) < 3 * 4096, "{lakes} + {ice}, {both}");
    assert!(no_lakes[0] - land[0] == ice && land[0] > none[0], "{there:?}");
}

/// The keys for rivers and borders do the same for them, and take the image that lines are drawn in
/// with the last of them.
#[test]
fn e2e_window_switches_rivers_and_borders() {
    let _gpu = gpu_lock();
    let all = PARTS.with(Features::RIVERS).with(Features::BORDERS);
    let bare = PARTS.without(Features::LAND);
    let steps = [
        ("", all),
        ("v", all.without(Features::RIVERS)),
        ("b", PARTS),
        ("v", all.without(Features::BORDERS)),
        ("b", all),
        ("c", bare),
        ("v", bare),
        ("c", all.without(Features::RIVERS)),
        ("v", all),
    ];
    let shots: Vec<PathBuf> = (0..steps.len()).map(|n| file(&format!("lines_{n}.png"))).collect();
    let mut script = String::new();
    for ((key, _), shot) in steps.iter().zip(&shots) {
        if !key.is_empty() {
            script += &format!("press {key}\nrelease {key}\n");
        }
        script += &format!("capture {}\nframes 3\nmemory\n", shot.display());
    }
    let [rivers, borders] = shipped_line_files();
    let ground = [("--land", shipped_file()), ("--rivers", rivers), ("--borders", borders)];
    let Some((out, complaint)) = fly_over(&ground, "lines", "400x260", &script, "") else { return };
    assert!(complaint.is_empty(), "{complaint}");
    let mut pictures = Vec::new();
    for ((key, features), shot) in steps.iter().zip(&shots) {
        let shown = std::fs::read(shot).unwrap_or_else(|e| panic!("{}: {e}", shot.display()));
        assert!(shown == picture(start(), *features, (400, 260)), "after {key:?}: {}", shot.display());
        pictures.push(shown);
    }
    for (a, b) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3), (2, 5)] {
        assert!(pictures[a] != pictures[b], "{:?} and {:?} are the same", steps[a], steps[b]);
    }
    // Bytes, allocations and objects.
    let memory = |line: &str| -> Vec<u64> { line.split_whitespace().filter_map(|word| word.parse().ok()).collect() };
    let there: Vec<Vec<u64>> = out.lines().filter_map(|line| line.strip_prefix("memory: ")).map(memory).collect();
    let [with_all, no_rivers, land, no_borders, again, none, still_none, no_rivers_again, at_last] = &there[..] else { panic!("{out}") };
    let taken = |memory: &[u64]| [memory[0], memory[1]];
    assert_eq!([with_all, no_rivers, none].map(|m| taken(m)), [again, no_rivers_again, still_none].map(|m| taken(m)), "{there:?}");
    assert_eq!(taken(with_all), taken(at_last), "{there:?}");
    // Each kind's own corners, to the size in which this driver counts.
    let words = |world: &World| 4 * world.corners.words().len() as u64;
    let both = words(World::with_lines()) - words(World::everything());
    let (rivers, borders) = (with_all[0] - no_rivers[0], with_all[0] - no_borders[0]);
    assert!(rivers > 2_000_000 && borders > 700_000 && (rivers + borders).abs_diff(both) < 3 * 4096, "{rivers} + {borders}, {both}");
    // The first of them, whichever it is, brings the image: two bytes for each pixel of the window.
    for (first, corners) in [(no_rivers, borders), (no_borders, rivers)] {
        let image = first[0] - land[0] - corners;
        assert!((2 * 400 * 260..3 * 400 * 260).contains(&image) && first[1] == land[1] + 1, "{image} bytes in {there:?}");
    }
}

/// And the one for roads for them, with or without other lines. The image of the lines has two bytes more for each
/// pixel with them than without.
#[test]
fn e2e_window_switches_roads() {
    let _gpu = gpu_lock();
    let all = PARTS.with(Features::BORDERS).with(Features::ROADS);
    let steps = [("", all), ("y", PARTS.with(Features::BORDERS)), ("b", PARTS), ("y", PARTS.with(Features::ROADS)), ("b", all)];
    let shots: Vec<PathBuf> = (0..steps.len()).map(|n| file(&format!("roads_{n}.png"))).collect();
    let mut script = String::new();
    for ((key, _), shot) in steps.iter().zip(&shots) {
        if !key.is_empty() {
            script += &format!("press {key}\nrelease {key}\n");
        }
        script += &format!("capture {}\nframes 3\nmemory\n", shot.display());
    }
    let roads = file("some.strokes");
    std::fs::write(&roads, atlas_assembler::write_strokes(&some_roads())).expect("write");
    let [_, borders] = shipped_line_files();
    let ground = [("--land", shipped_file()), ("--borders", borders), ("--roads", roads)];
    let Some((out, complaint)) = fly_over(&ground, "roads", "400x260", &script, "") else { return };
    assert!(complaint.is_empty(), "{complaint}");
    let mut pictures = Vec::new();
    for ((key, features), shot) in steps.iter().zip(&shots) {
        let shown = std::fs::read(shot).unwrap_or_else(|e| panic!("{}: {e}", shot.display()));
        assert!(shown == picture(start(), *features, (400, 260)), "after {key:?}: {}", shot.display());
        pictures.push(shown);
    }
    assert!(pictures[0] != pictures[1] && pictures[2] != pictures[3], "roads that nobody sees");
    // Bytes, allocations and objects.
    let memory = |line: &str| -> Vec<u64> { line.split_whitespace().filter_map(|word| word.parse().ok()).collect() };
    let there: Vec<Vec<u64>> = out.lines().filter_map(|line| line.strip_prefix("memory: ")).map(memory).collect();
    let [with_all, borders, land, roads, again] = &there[..] else { panic!("{out}") };
    assert_eq!(with_all[..2], again[..2], "{there:?}");
    // The corners of a few roads are less than what this driver counts in. What is left is the image.
    let pixels = 400 * 260;
    let (more, alone) = (with_all[0] - borders[0], roads[0] - land[0]);
    assert!((2 * pixels..3 * pixels).contains(&more) && (4 * pixels..5 * pixels).contains(&alone), "{more}, {alone} in {there:?}");
}

/// On a display that has several small pixels where others have one all of them are drawn if that
/// is asked for, and lines are as many of them wide. Whoever says how many is believed. (Of a display
/// that has one for each point the second picture says nothing that the first one does not. The third
/// one does.)
#[test]
fn e2e_window_draws_lines_as_wide_as_its_display_is_dense() {
    let _gpu = gpu_lock();
    let features = PARTS.with(Features::BORDERS);
    let [_, borders] = shipped_line_files();
    let ground = [("--land", shipped_file()), ("--borders", borders)];
    let script = |shot: &PathBuf| format!("capture {}\nframes 1\n", shot.display());
    let [plain, dense, told] = ["plain", "dense", "told"].map(|name| file(&format!("density_{name}.png")));
    // One pixel for each point, whatever the display has.
    let Some((out, _)) = fly_over(&ground, "density_plain", "300x200", &script(&plain), "") else { return };
    assert_eq!(line(&out, "frames:")[2], "300x200", "{out}");
    assert!(std::fs::read(&plain).expect("a picture") == picture(start(), features, (300, 200)), "one pixel for each point");
    // All that it has.
    let [land, borders] = ground.clone();
    let all_pixels = [land.clone(), borders.clone(), ("--high-density", PathBuf::new())];
    let (out, _) = fly_over(&all_pixels, "density_dense", "300x200", &script(&dense), "").expect("windows");
    let size: Vec<u32> = line(&out, "frames:")[2].split('x').map(|side| side.parse().expect("a number")).collect();
    let density = size[0] as f32 / 300.0;
    assert!(density >= 1.0 && size[1] as f32 == 200.0 * density, "{out}");
    let expected = picture_on_a_display(start(), features, (size[0], size[1]), density);
    assert!(std::fs::read(&dense).expect("a picture") == expected, "all pixels, {density} for each point");
    // More than it has, in a window of as many pixels as points.
    let more = [land, borders, ("--density", PathBuf::from("2.5"))];
    fly_over(&more, "density_told", "300x200", &script(&told), "").expect("windows");
    let expected = picture_on_a_display(start(), features, (300, 200), 2.5);
    assert!(std::fs::read(&told).expect("a picture") == expected, "2.5 because somebody says so");
}

/// The world is drawn as much smaller as somebody says, also when the window has got another size. If the GPU has no memory for
/// that the window says so, and goes on with a world as large as the picture.
#[test]
fn e2e_window_enlarges_a_smaller_world() {
    let _gpu = gpu_lock();
    let shots = ["first", "grown", "refused", "after"].map(|name| file(&format!("scale_{name}.png")));
    let options = [("--land", shipped_file()), ("--scale", PathBuf::from("0.6"))];
    let script = |[before, after]: [&PathBuf; 2]| {
        format!("frames 2\ncapture {}\nresize 400 260\nframes 2\ncapture {}\n", before.display(), after.display())
    };
    let [first, grown, refused, after] = &shots;
    let Some((_, complaint)) = fly_over(&options, "scale", "320x200", &script([first, grown]), "") else { return };
    assert_eq!(complaint, "");
    let answer = "vkCreateSampler 0 1 -2";
    let (_, complaint) = fly_over(&options, "scale_refused", "320x200", &script([refused, after]), answer).expect("windows");
    assert_eq!(complaint, "the world is not enlarged: the GPU could not make what it needs\n");
    for (path, size, scale) in [(first, (320, 200), 0.6), (grown, (400, 260), 0.6), (refused, (320, 200), 1.0), (after, (400, 260), 1.0)] {
        let shown = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(shown == enlarged(start(), PARTS, size, 1.0, scale), "not the picture that should be on show: {}", path.display());
    }
}

/// If it is the land that there is no memory for, a window with a smaller world says that, and not that the world cannot be
/// enlarged. It goes on without the land, and enlarges.
#[test]
fn e2e_window_with_a_smaller_world_says_that_it_is_the_land() {
    let _gpu = gpu_lock();
    let shots = ["before", "without"].map(|name| file(&format!("scale_land_{name}.png")));
    let options = [("--land", shipped_file()), ("--scale", PathBuf::from("0.6"))];
    let script = format!("capture {}\nresize 400 260\nframes 2\ncapture {}\n", shots[0].display(), shots[1].display());
    // As in the next test, and twice more for the world: when the window opens, and when the first capture takes another swapchain.
    let Some((_, complaint)) = fly_over(&options, "scale_land", "320x200", &script, "vkAllocateMemory 13 1 -2") else { return };
    assert_eq!(complaint, "no land: the GPU could not make what it needs in a window of this size\n");
    for (path, features, size) in [(&shots[0], PARTS, (320, 200)), (&shots[1], PARTS.without(Features::LAND), (400, 260))] {
        let shown = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(shown == enlarged(start(), features, size, 1.0, 0.6), "not the picture that should be on show: {}", path.display());
    }
}

/// Whatever this machine had time for in flight, at rest the world has all its pixels, and with the key it has them in flight, too. (That it is
/// drawn smaller where the GPU is late is held where a GPU can be told how long it takes:
/// `e2e_on_android_a_world_that_moves_has_the_pixels_that_the_gpu_does_in_time`.)
#[test]
fn e2e_window_draws_every_pixel_at_rest_and_with_the_key() {
    let _gpu = gpu_lock();
    // (The key for names is one that changes nothing here, for there are none. Each of the two goes on until all is at rest.)
    let flight = "press w\nlive 1.5\nrelease w\npress p at rest\n";
    let script = format!("live 0.5\n{flight}press 5\nrelease 5\n{flight}");
    let options = [("--land", shipped_file()), ("--no-air-table", PathBuf::new())];
    let Some((out, complaint)) = fly_over(&options, "scale_by_itself", "960x600", &script, "") else { return };
    assert_eq!(complaint, "");
    let live: Vec<&str> = out.lines().filter_map(|line| line.strip_prefix("live: ")).collect();
    let number = |n: usize, after: &str| -> f64 {
        let rest = live[n].split_once(after).unwrap_or_else(|| panic!("no `{after}` in:\n{out}")).1;
        rest.split([',', ')']).next().and_then(|number| number.trim().parse().ok()).expect("a number")
    };
    assert_eq!([0, 2, 4].map(|n| number(n, "last scale")), [1.0; 3], "at rest:\n{out}");
    assert_eq!([3, 4].map(|n| number(n, "smallest scale")), [1.0; 2], "with the key:\n{out}");
    // (A world of 960 x 600 at the least scale has whole steps of 16 pixels: 304 of 600.)
    assert!([1, 2].iter().all(|n| (0.5..=1.0).contains(&number(*n, "smallest scale"))), "in flight:\n{out}");
    assert!(pose(&out).0 != start().pos, "it did not fly");
}

/// The window grows, and there is no memory for what the land is drawn with in that size:
/// the globe goes on without it, and the program says so. The key brings the land back.
#[test]
fn e2e_window_goes_on_when_there_is_no_memory_for_the_land() {
    let _gpu = gpu_lock();
    let shots: Vec<PathBuf> = ["before", "without", "again"].iter().map(|n| file(&format!("memory_{n}.png"))).collect();
    let script = format!(
        "capture {}\nresize 400 260\ncapture {}\nframes 3\npress c\nrelease c\ncapture {}\n",
        shots[0].display(),
        shots[1].display(),
        shots[2].display()
    );
    // Until the window grows memory is asked for eleven times: for the corners, for three
    // images, for the three of the table of the air, for three others when the first capture needs a swapchain that can be
    // copied from, and for that copy.
    let Some((_, complaint)) = fly_with_a_driver_that_says("memory", "320x200", &script, "vkAllocateMemory 11 1 -2") else { return };
    assert_eq!(complaint, "no land: the GPU could not make what it needs in a window of this size\n");
    let bare = PARTS.without(Features::LAND);
    for (path, features, size) in [(&shots[0], PARTS, (320, 200)), (&shots[1], bare, (400, 260)), (&shots[2], PARTS, (400, 260))] {
        let shown = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(shown == picture(start(), features, size), "not the picture that should be on show: {}", path.display());
    }
}

/// Before the first picture of a flight the program makes what enlarges a smaller world, and that needs all that the picture needs as
/// well. Here there is no memory for one of those things, the table of the air. The program does without that and says so. It
/// does not end, and nothing is wrong with the enlarging.
#[test]
fn e2e_window_knows_what_there_is_no_memory_for() {
    let _gpu = gpu_lock();
    // Memory is asked for four times for the land. The first of the table's images comes, and the second does not. (Once: it was refused
    // twice here at first, for the program asked again with the picture. Now it goes by the first answer, and the second would be about
    // something else.)
    let driver = "vkAllocateMemory 5 1 -2";
    let Some((out, complaint)) = fly_with_a_driver_that_says("first_memory", "320x200", "press left at rest\n", driver) else { return };
    assert_eq!(complaint, "no table of the air and no image of northern lights: vkAllocateMemory failed with VkResult -2\n", "{out}");
}

/// There is no memory for the table that the air comes out of: the program says so, and every pixel goes through the air
/// itself, as if somebody had left the table out, until the key that switches the air has brought it anew, or the picture has another
/// size. (Before 2026-12-25 only the key did.)
#[test]
fn e2e_window_goes_on_when_there_is_no_memory_for_the_air() {
    let _gpu = gpu_lock();
    let shots = ["without", "bare", "again"].map(|name| file(&format!("air_memory_{name}.png")));
    let looks = shots.each_ref().map(|shot| format!("capture {}\n", shot.display()));
    let script = looks.join("press t\nrelease t\n");
    // Memory is asked for four times for the land, and three times more when the first capture needs a swapchain that can be
    // copied from. The first of the table's images comes, and the second does not.
    let driver = "vkAllocateMemory 8 1 -2";
    let Some((_, complaint)) = fly_with_a_driver_that_says("air_memory", "320x200", &script, driver) else { return };
    // (Until 2026-12-25 it spoke of the table alone. But the image of northern lights comes and goes with it.)
    assert_eq!(complaint, "no table of the air and no image of northern lights: vkAllocateMemory failed with VkResult -2\n");
    let pictures = [Features::AIR_TABLE, Features::ATMOSPHERE, Features::NONE].map(|off| picture(start(), PARTS.without(off), (320, 200)));
    assert!(pictures[0] != pictures[2] && pictures[1] != pictures[2], "pictures that prove nothing");
    for (shot, right) in shots.iter().zip(&pictures) {
        assert!(std::fs::read(shot).expect("a picture") == *right, "not the picture that should be on show: {}", shot.display());
    }
    let shots = ["small", "large"].map(|name| file(&format!("air_memory_{name}.png")));
    let script = format!("capture {}\nresize 400 260\ncapture {}\n", shots[0].display(), shots[1].display());
    let Some((_, complaint)) = fly_with_a_driver_that_says("air_memory_sizes", "320x200", &script, driver) else { return };
    assert_eq!(complaint.lines().count(), 1, "{complaint}");
    let [bare, right] = [Features::AIR_TABLE, Features::NONE].map(|off| picture(start(), PARTS.without(off), (400, 260)));
    assert!(bare != right, "pictures that prove nothing");
    for (shot, right) in shots.iter().zip([&pictures[0], &right]) {
        assert!(std::fs::read(shot).expect("a picture") == *right, "not the picture that should be on show: {}", shot.display());
    }
}

/// Whatever is wrong with what a key should bring: it does not come, the program says why, and
/// all else stays on show. Here the file of the ice goes bad while the program runs, and later that
/// of the land. There is none of lakes.
#[test]
fn e2e_window_keeps_the_land_when_a_file_goes_bad() {
    let _gpu = gpu_lock();
    if !HAS_WINDOWS {
        assert!(fly_over(&[("--land", shipped_file())], "bad", "400x260", "", "").is_none(), "(it looks at what the program says)");
        return;
    }
    let [shipped_land, _, shipped_ice] = shipped_files();
    let [land, ice, pipe] = ["bad_land.mosaic", "bad_ice.mosaic", "bad.pipe"].map(file);
    std::fs::copy(shipped_land, &land).expect("a copy of the land");
    std::fs::copy(shipped_ice, &ice).expect("a copy of the ice");
    let _ = std::fs::remove_file(&pipe);
    assert!(Command::new("mkfifo").arg(&pipe).status().expect("mkfifo").success());

    // The keys that are pressed, and then what is on show.
    let (with_ice, bare) = (PARTS.with(Features::ICE), PARTS.without(Features::LAND));
    let steps = [("", with_ice), ("i", PARTS), ("i", PARTS), ("k", PARTS), ("cc", PARTS), ("", PARTS), ("i", PARTS), ("cc", bare)];
    let shots: Vec<PathBuf> = (0..steps.len()).map(|n| file(&format!("bad_{n}.png"))).collect();
    let mut script = String::new();
    for ((keys, _), shot) in steps.iter().zip(&shots) {
        script.extend(keys.chars().map(|key| format!("press {key}\nrelease {key}\n")));
        script += &format!("capture {}\n", shot.display());
        if keys.is_empty() {
            // Whoever writes to a pipe waits until somebody reads. After the first of two pictures
            // the program is known to be here, and until the second is read it stays here.
            script += &format!("capture {0}\ncapture {0}\n", pipe.display());
        }
    }
    let flown = std::thread::scope(|scope| {
        let flight = scope.spawn(|| {
            let flown = fly_over(&[("--land", land.clone()), ("--ice", ice.clone())], "bad", "400x260", &script, "");
            // If the program has ended too early, nobody else opens the pipe. (Opened both ways it
            // waits for no one.)
            for _ in 0..4 {
                drop(std::fs::OpenOptions::new().read(true).write(true).open(&pipe));
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            flown
        });
        for goes_bad in [&ice, &land] {
            let _here = std::fs::read(&pipe).expect("a picture");
            let mut bytes = std::fs::read(goes_bad).expect("a file");
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            std::fs::write(goes_bad, bytes).expect("write");
            let _go_on = std::fs::read(&pipe).expect("a picture");
        }
        flight.join().expect("a flight that ends")
    });
    let (_, complaints) = flown.expect("windows");
    let says = |complaint: &str, what: &str, file: &str| complaint.starts_with(what) && complaint.contains(file);
    let complaints: Vec<&str> = complaints.lines().collect();
    let [no_ice, no_lakes, as_it_was, bare_still] = complaints[..] else { panic!("{complaints:?}") };
    assert!(says(no_ice, "no ice: ", "bad_ice.mosaic: "), "{no_ice}");
    assert_eq!(no_lakes, "no lakes: there is no lakes.mosaic for this land");
    for complaint in [as_it_was, bare_still] {
        assert!(says(complaint, "the ground stays as it is: ", "bad_land.mosaic: "), "{complaint}");
    }
    for ((keys, features), shot) in steps.iter().zip(&shots) {
        let shown = std::fs::read(shot).unwrap_or_else(|e| panic!("{}: {e}", shot.display()));
        assert!(shown == picture(start(), *features, (400, 260)), "after {keys:?}: {}", shot.display());
    }
}

/// There is no memory for the ice when its key asks for it: the land comes back as it was before,
/// and the ice when there is some.
#[test]
fn e2e_window_keeps_the_land_when_there_is_no_memory_for_the_ice() {
    let _gpu = gpu_lock();
    let shots = ["without", "refused", "again"].map(|name| file(&format!("ice_memory_{name}.png")));
    let script: String = shots.iter().map(|shot| format!("press i\nrelease i\ncapture {}\n", shot.display())).collect();
    let [land, _, ice] = shipped_files();
    // Memory is asked for four times for the ground, three times for the table of the air, four times again when the ice
    // goes, and four times more for the first capture (`e2e_window_goes_on_when_there_is_no_memory_for_the_land`).
    let driver = "vkAllocateMemory 15 1 -2";
    let Some((_, complaint)) = fly_over(&[("--land", land), ("--ice", ice)], "ice_memory", "400x260", &script, driver) else { return };
    assert!(complaint.starts_with("no ice: vkAllocateMemory") && complaint.lines().count() == 1, "{complaint}");
    for (shot, features) in shots.iter().zip([PARTS, PARTS, PARTS.with(Features::ICE)]) {
        assert!(std::fs::read(shot).expect("a picture") == picture(start(), features, (400, 260)), "{}: not {features:?}", shot.display());
    }
}
