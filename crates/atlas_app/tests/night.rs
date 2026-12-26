//! The window by night: the exposure follows the light as eyes do, and the
//! northern lights move over a camera at rest, in the real program. And in the
//! morning the sun is where it is, whether the program was awake or not.
//!
//! As in window.rs the program is started with a script, and what it must show
//! is worked out here and drawn offscreen.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::{Geodetic, moon::moon_ecef, planets::planets, sun::sun_direction_ecef};
use atlas_globe::look::{DAY_EXPOSURE, Eyes, NIGHT_EXPOSURE, brightest, exposure_for, light_in_view};
use atlas_math::DVec3;
use e2e::land::{World, shipped_file};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::PathBuf;
use std::process::Command;

const HAS_WINDOWS: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));
/// 2023-11-14, 22:13 UTC: midnight in northern Norway.
const TIME: f64 = 1_700_000_000.0;
const SIZE: (u32, u32) = (320, 200);
const KP: f32 = 4.0;
/// What the program has switched on by itself, but for the aurora.
const PARTS: Features = Features::ALL
    .with(Features::AIR_TABLE)
    .with(Features::AURORA_IMAGE)
    .with(Features::SUN)
    .with(Features::MOON)
    .with(Features::PLANETS)
    .with(Features::DITHER)
    .with(Features::LAND);

/// Tromso, looking north and up.
fn camera() -> Camera {
    let place = Geodetic::from_degrees(69.6, 19.0, 400.0);
    Camera::from_geodetic(place, 0.0, 25.0f64.to_radians(), 0.0, 60.0f64.to_radians())
}

fn view(exposure: f32) -> View {
    let (width, height) = SIZE;
    View { camera: camera(), width, height, density: 1.0, sun_dir: sun_direction_ecef(TIME), sun_illuminance: SUN, exposure }
}

fn file(name: &str) -> PathBuf {
    e2e::source::artefacts("night").join(name)
}

/// Runs the program there with a script and returns what it printed. Its
/// exposure is that of the day until the script lets it go.
fn watch(name: &str, script: &str) -> Option<String> {
    run(name, &["--exposure", "1", "--tier", "1", "--time", &TIME.to_string(), "--aurora", &KP.to_string()], &TROMSO, script)
}

const TROMSO: [&str; 10] = ["--lat", "69.6", "--lon", "19", "--alt", "400", "--pitch", "25", "--fov", "60"];

/// Runs the program in a window with these options and a script.
fn run(name: &str, options: &[&str], place: &[&str], script: &str) -> Option<String> {
    let path = file(&format!("{name}.txt"));
    std::fs::write(&path, script).expect("write the script");
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    // (Names came later than all of this, and lie over it: they are what `names.rs` is about. Then stars came,
    // which `stars.rs` is about, and light and shadow on the ground, which `relief.rs` is about.)
    let later = ["--no-names", "--no-stars", "--no-relief"];
    atlas.arg("--window").args(later).args(["--size", "320x200"]).args(options).args(place).arg("--script").arg(&path);
    atlas.arg("--land").arg(shipped_file());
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
    assert!(e2e::watched(&out), "{out}");
    Some(out)
}

/// The picture file the program should have written.
fn picture(exposure: f32, seconds: f64, features: Features) -> Vec<u8> {
    picture_of(&view(exposure), seconds, features)
}

fn picture_of(view: &View, seconds: f64, features: Features) -> Vec<u8> {
    picture_at(TIME, view, seconds, features)
}

/// With the Moon and the planets where they are at this time.
fn picture_at(time: f64, view: &View, seconds: f64, features: Features) -> Vec<u8> {
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let mut frame = Frame::new();
    let settings = Settings { features, tier: 1, output: OutputMode::SdrSrgb };
    let (moon, planets) = (Some(moon_ecef(time)), planets(time));
    let (sky, land) = (Sky { kp: KP, seconds }, World::given(&mut eng, features));
    let scene = Scene { sky, land, moon, planets: &planets, ..Scene::default() };
    build_frame_with(&mut frame, view, &scene, &settings).expect("frame");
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

    let goal = exposure_for(brightest(&view(1.0)));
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
    // (On a busy machine half a second was not enough for a program that draws too much to show it.)
    let script = "live 2\npress x\nrelease x\nframes 200\nlive 3\npress n\nrelease n\nlive 2\n";
    let Some(out) = watch("pace", script) else { return };
    let frames: Vec<u32> = out.lines().filter_map(|l| l.strip_prefix("live: ")?.split(' ').next()?.parse().ok()).collect();
    assert_eq!(frames.len(), 3, "{out}");
    assert_eq!(frames[0], 1, "at the exposure of the day there is no aurora to move:\n{out}");
    // 45, or fewer on a busy machine; every frame of the screen would be 180.
    assert!((10..=47).contains(&frames[1]), "in three seconds:\n{out}");
    assert_eq!(frames[2], 1, "switched off:\n{out}");
}

/// What the program says about a `live` line of its script.
#[derive(Clone, Copy, Debug)]
struct Live {
    frames: u32,
    /// Of the first and of the last picture.
    first_tier: u32,
    tier: u32,
    /// Rounds of its loop that it began by itself.
    rounds: u32,
    /// And because of what happened outside. Somebody at the machine who moves
    /// the pointer over the window wakes it a hundred times a second (found when
    /// a run failed), and that is nothing the program could help.
    woken: u32,
    exposure: f32,
}

fn live(out: &str) -> Vec<Live> {
    let after = |line: &str, word: &str| {
        let rest = line.split_once(word).unwrap_or_else(|| panic!("no `{word}` in {line}")).1;
        rest.trim_start().split([' ', ',', ')']).next().and_then(|n| n.parse::<f32>().ok()).unwrap_or_else(|| panic!("{word}: {line}"))
    };
    let lines = out.lines().filter(|l| l.starts_with("live:"));
    let lives: Vec<Live> = lines
        .map(|l| Live {
            frames: after(l, "live:") as u32,
            first_tier: after(l, "first tier") as u32,
            tier: after(l, "last tier") as u32,
            rounds: after(l, "rounds") as u32,
            woken: after(l, "woken") as u32,
            exposure: after(l, "exposure"),
        })
        .collect();
    // An event that is never taken out of the queue would keep it awake for
    // good: tens of thousands of rounds.
    assert!(lives.iter().all(|l| l.woken < 3000), "something wakes it all the time:\n{out}");
    lives
}

/// Nobody has given an exposure: it is that of the night from the first
/// picture on, minus and equals change it, X lets it go and holds it again.
#[test]
fn e2e_window_exposure_follows_the_light_and_the_keys() {
    let _gpu = gpu_lock();
    let names = ["start", "halved", "doubled", "returning", "held"];
    let shots: Vec<PathBuf> = names.iter().map(|n| file(&format!("keys_{n}.png"))).collect();
    let press = |key: &str| format!("press {key}\nrelease {key}\n");
    let capture = |n: usize| format!("capture {}\n", shots[n].display());
    let script = [
        capture(0),
        press("-") + &capture(1),
        press("=") + &press("=") + &capture(2),
        press("x") + "frames 10\n" + &capture(3),
        press("x") + "frames 30\n" + &capture(4),
    ];
    let options = ["--tier", "1", "--time", &TIME.to_string(), "--aurora", &KP.to_string()];
    let Some(_) = run("keys", &options, &TROMSO, &script.concat()) else { return };

    let night = NIGHT_EXPOSURE;
    let mut eyes = Eyes::used_to(2.0 * night);
    let mut seconds = TIME;
    for _ in 0..10 {
        eyes.adapt(night, 1.0 / 60.0);
        seconds += 1.0 / 60.0;
    }
    let returning = eyes.exposure();
    assert!((1.1 * night..1.9 * night).contains(&returning), "{returning} is not in the middle of the way");
    let after_10 = seconds;
    (0..30).for_each(|_| seconds += 1.0 / 60.0);
    let expected = [(night, TIME), (0.5 * night, TIME), (2.0 * night, TIME), (returning, after_10), (returning, seconds)];
    for (n, (exposure, seconds)) in expected.into_iter().enumerate() {
        let shown = std::fs::read(&shots[n]).unwrap_or_else(|e| panic!("{}: {e}", shots[n].display()));
        assert!(shown == picture(exposure, seconds, PARTS.with(Features::AURORA)), "{}: not the picture at {exposure}", names[n]);
    }
}

/// While the eyes adapt every picture is another, and the program is as quick
/// about it as in flight. Afterwards an aurora has time for a good picture, and
/// between two of them the program sleeps.
#[test]
fn e2e_window_hurries_while_eyes_adapt_and_sleeps_afterwards() {
    let _gpu = gpu_lock();
    let time = TIME.to_string();
    // No northern lights: nothing but the eyes keeps the program awake. (The first picture makes the GPU's programs. Since
    // one of them fills a table with the air that may take longer than these 0.4 seconds, so one comes before.)
    let script = "frames 1\npress x\nrelease x\nlive 0.4\nframes 200\nlive 2.5\n";
    let options = ["--exposure", "1", "--time", &time, "--no-aurora"];
    let Some(out) = run("dark", &options, &TROMSO, script) else { return };
    let (adapting, rested) = (live(&out)[0], live(&out)[1]);
    assert!((2.0..0.5 * NIGHT_EXPOSURE).contains(&adapting.exposure) && adapting.frames >= 3, "{out}");
    // It begins with the quality of flight. (Here stood that the last picture has
    // it as well, `tier < 3`. That was true as long as a picture took 10 ms or more.
    // After 30 quick ones the quality may rise, and rightly so: a machine with
    // nothing else to do drew 75 in this time and failed.)
    assert!(adapting.first_tier < 3, "a still picture's quality while everything changes:\n{out}");
    assert!(adapting.tier < 3 || adapting.frames > 30, "better all at once while everything changes:\n{out}");
    // Then nothing moves any more: there is a picture as in flight, and it stays, for out of a table the air is as good in
    // every quality. Where each pixel works it out the best one follows a moment later. (This is what was expected here
    // before there was a table. Until 2026-12-24 the best one came at once. It takes a GPU many times as long, and whoever
    // moves the camera meanwhile has to wait for it.)
    let each_pixel = [&options[..], &["--no-air-table"]].concat();
    let Some(no_table) = run("dark_without_a_table", &each_pixel, &TROMSO, script) else { return };
    for (out, rested, expected) in [(&out, rested, (1, 2, 2)), (&no_table, live(&no_table)[1], (2, 2, 3))] {
        assert_eq!((rested.frames, rested.first_tier, rested.tier), expected, "{out}");
        assert!(rested.exposure == NIGHT_EXPOSURE, "{out}");
        assert!(rested.rounds <= 30, "asleep for a second at a time:\n{out}");
        // It wakes by itself once a second, unless there is always something else.
        assert!(rested.rounds >= 3 || rested.woken >= 20, "who wakes it?\n{out}");
    }

    // A quarter of 1/15 s is plenty only if the picture is small enough for it:
    // the driver of the tests works on the CPU, with whatever else is going on
    // there. 320 x 200 pixels got tier 0 or 1 when the machine had twice as much
    // to do as it has cores, and rightly so.
    let options = ["--size", "160x100", "--time", &time, "--aurora", "4"];
    let Some(out) = run("lit", &options, &TROMSO, "live 2.5\n") else { return };
    assert!(out.contains("size: 160x100"), "{out}");
    let lit = live(&out)[0];
    assert!(lit.frames >= 8 && lit.tier >= 2, "a quarter of 1/15 s is plenty for so small a picture:\n{out}");
    assert!(lit.rounds <= 3 * lit.frames + 30, "{out}");
}

/// The window was held up for five seconds. The eyes and the flight go on from
/// where they were, not with a leap.
#[test]
fn e2e_window_goes_on_after_a_pause_without_a_leap() {
    let _gpu = gpu_lock();
    let options = ["--exposure", "1", "--tier", "0", "--time", &TIME.to_string(), "--no-aurora"];
    let Some(out) = run("pause", &options, &TROMSO, "press x\nrelease x\npress w\nlive 0.05 5\n") else { return };
    let after = live(&out)[0];
    // Five seconds would open them all the way; a tenth, twelvefold.
    assert!((5.0..10_000.0).contains(&after.exposure), "{out}");
    let pose = out.lines().find_map(|l| l.strip_prefix("pose:")).expect("a pose");
    let v: Vec<f64> = pose.split_whitespace().map(|w| w.parse().expect("a number")).collect();
    let flown = (DVec3::new(v[0], v[1], v[2]) - camera().pos).length();
    // At most 320 m a second.
    assert!((0.5..300.0).contains(&flown), "{flown} m:\n{out}");
}

/// An evening, now: the sun has set six degrees below the horizon and goes on
/// sinking. The picture changes all the time, but so slowly that a new one every
/// few seconds is enough. (It used to be drawn again as fast as possible, for as
/// long as the dusk lasted.)
#[test]
fn e2e_window_rests_at_dusk_while_the_sun_goes_down() {
    let _gpu = gpu_lock();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("a time after 1970").as_secs_f64();
    let sun = sun_direction_ecef(now);
    // On the equator, as far east of the sun as it takes.
    let east = ((-6.0f64).to_radians().sin() / sun.x.hypot(sun.y)).acos();
    let lon = (sun.y.atan2(sun.x) + east + core::f64::consts::PI).rem_euclid(core::f64::consts::TAU) - core::f64::consts::PI;
    let camera = Camera::from_geodetic(Geodetic::from_degrees(0.0, lon.to_degrees(), 1000.0), 0.0, 0.0, 0.0, 1.0);
    assert!((camera.pos.normalize().dot(sun).asin().to_degrees() + 6.0).abs() < 0.1, "that is not where the sun has just set");

    let lon = format!("{:.4}", lon.to_degrees());
    let place = ["--lat", "0", "--lon", &lon, "--alt", "1000", "--heading", "270", "--pitch", "5"];
    let Some(out) = run("dusk", &["--tier", "1"], &place, "live 7\n") else { return };
    let dusk = live(&out)[0];
    assert!((10.0..0.5 * NIGHT_EXPOSURE).contains(&dusk.exposure), "that is not dusk:\n{out}");
    // The first, one for every hundredth of a degree the sun sinks (2.4 s), and
    // one for every fiftieth of the light that goes.
    assert!((2..=9).contains(&dusk.frames), "{out}");
    assert!(dusk.rounds <= 60, "{out}");
}

/// While a machine sleeps, what tells a program how much time has passed stands still, and the Earth does
/// not. Whoever wakes it finds the sun where it is, and so does whoever sets the clock.
#[test]
fn e2e_window_has_the_sun_where_the_clock_says() {
    let _gpu = gpu_lock();
    let clock = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("a time after 1970").as_secs_f64();
    // A night forward, and later three hours back. The camera is where it is day both times.
    let leaps = [12.0 * 3600.0, -3.0 * 3600.0];
    let begin = clock();
    let sun = sun_direction_ecef(begin + leaps[0] + 0.5 * leaps[1]);
    let lon = sun.y.atan2(sun.x).to_degrees().round();
    let camera = Camera::from_geodetic(Geodetic::from_degrees(10.0, lon, 3.0e6), 0.0, (-60.0f64).to_radians(), 0.0, 60.0f64.to_radians());

    let shots = ["slept", "set"].map(|name| file(&format!("clock_{name}.png")));
    let step = |leap: f64, shot: &PathBuf| format!("clock {leap}\nlive 0.3\ncapture {}\n", shot.display());
    let script = format!("live 0.3\n{}{}", step(leaps[0], &shots[0]), step(leaps[1], &shots[1]));
    let place = ["--lat", "10", "--lon", &lon.to_string(), "--alt", "3000000", "--pitch", "-60", "--fov", "60"];
    let Some(out) = run("clock", &["--exposure", "1", "--tier", "1"], &place, &script) else { return };
    let end = clock();

    // The program says which time each picture shows.
    let times: Vec<f64> = out.lines().filter_map(|l| l.strip_prefix("time: ")).map(|t| t.parse().expect("a number")).collect();
    assert_eq!(times.len(), 2, "{out}");
    for (n, ahead) in [leaps[0], leaps[0] + leaps[1]].into_iter().enumerate() {
        assert!((begin + ahead..=end + ahead).contains(&times[n]), "picture {n} shows {} s, begun at {begin}:\n{out}", times[n]);
        let shown = std::fs::read(&shots[n]).unwrap_or_else(|e| panic!("{}: {e}", shots[n].display()));
        let there = View { camera, sun_dir: sun_direction_ecef(times[n]), ..view(DAY_EXPOSURE) };
        let expected = picture_at(times[n], &there, 0.0, PARTS);
        assert!(shown == expected, "not the picture that should be on show: {}", shots[n].display());
    }
    assert!(std::fs::read(&shots[0]).unwrap() != std::fs::read(&shots[1]).unwrap(), "three hours are to be seen");
}

/// From orbit past the Earth, into the sun: it is there, and it blinds. Without
/// it the eyes get used to the dark.
#[test]
fn e2e_window_is_blinded_by_the_sun_until_it_is_switched_off() {
    let _gpu = gpu_lock();
    let sun = sun_direction_ecef(TIME);
    // On the equator, where it still stands 8 degrees high, a little south of west.
    let east = (8.0f64.to_radians().sin() / sun.x.hypot(sun.y)).acos();
    let lon = ((sun.y.atan2(sun.x) + east).to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
    let (heading, pitch) = (251.0f64, 25.0f64);
    let place = Geodetic::from_degrees(0.0, lon, 400_000.0);
    let camera = Camera::from_geodetic(place, heading.to_radians(), pitch.to_radians(), 0.0, 40.0f64.to_radians());
    let view = |exposure| View { camera, ..view(exposure) };
    let dark = exposure_for(brightest(&view(1.0)));
    assert!(dark > 20.0 && exposure_for(light_in_view(&view(1.0), PARTS)) == DAY_EXPOSURE, "{dark}");

    let shots = ["with", "without", "adapted"].map(|name| file(&format!("sun_{name}.png")));
    let [with, without, adapted] = shots.each_ref().map(|path| path.display());
    let script = format!("capture {with}\npress u\nrelease u\ncapture {without}\nframes 300\ncapture {adapted}\n");
    let options = ["--tier", "1", "--time", &TIME.to_string(), "--no-aurora"];
    let place = ["--lat", "0", "--lon", &lon.to_string(), "--alt", "400000", "--heading", "251", "--pitch", "25", "--fov", "40"];
    let Some(_) = run("sun", &options, &place, &script) else { return };
    let off = PARTS.without(Features::SUN);
    let expected = [(DAY_EXPOSURE, PARTS), (DAY_EXPOSURE, off), (dark, off)];
    for (path, (exposure, features)) in shots.iter().zip(expected) {
        let shown = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(shown == picture_of(&view(exposure), TIME, features), "not the picture that should be on show: {}", path.display());
    }
    let pictures = shots.map(|path| std::fs::read(path).expect("read above"));
    assert!(pictures[0] != pictures[1], "the sun is not in the picture");
}
