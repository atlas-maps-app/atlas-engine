//! The stars in the program: on by themselves, out of the file that comes with it, off by an option or a
//! key, and where they are at the time that is shown. What they have to look like is drawn here by an engine
//! that is given the same file.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::stars::{Stars, to_ecef};
use atlas_geo::{Geodetic, moon::moon_ecef, planets::planets, sun::sun_direction_ecef};
use e2e::sky::{light_of, shipped, shipped_star_file};
use e2e::{Rng, SUN, decode_rgb8, engine, gpu_lock};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The night from 2024-11-27 to 28, without a Moon, on the coast of Spain.
const TIME: f64 = 1_732_752_000.0;
/// There, and to where Sirius stands: right ascension 101.565 and declination -16.744 degrees by then (in the
/// year 2000 it was 101.287 and -16.716).
const PLACE: [(&str, f64); 6] =
    [("--lat", 40.0), ("--lon", 0.0), ("--alt", 100.0), ("--heading", 143.61), ("--pitch", 24.942), ("--fov", 10.0)];
/// By which it is about as bright as white.
const EXPOSURE: f32 = 25_000.0;
const SIZE: (u32, u32) = (160, 100);
/// What the program has switched on by itself, but for the land and the names, which there are none of in this
/// picture, and the aurora. And the same without stars.
const WITH: Features = WITHOUT.with(Features::STARS);
const WITHOUT: Features =
    Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::MOON).with(Features::PLANETS).with(Features::DITHER);

/// A program with this place, time and exposure.
fn atlas(program: &Path) -> Command {
    let mut atlas = Command::new(program);
    atlas.args(["--size", "160x100", "--tier", "1", "--no-land", "--no-names", "--no-aurora", "--time", &TIME.to_string()]);
    // (Light and shadow on the ground came later than this, and are what `relief.rs` is about.)
    atlas.args(["--no-relief", "--exposure", &EXPOSURE.to_string()]);
    for (option, value) in PLACE {
        atlas.args([option, &value.to_string()]);
    }
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    atlas
}

/// The program as `cargo` has built it. It is told where its file is, for what `cargo` builds does not
/// have to be where the repository is.
fn built() -> Command {
    let mut atlas = atlas(&e2e::program(env!("CARGO_BIN_EXE_atlas")));
    atlas.arg("--stars").arg(shipped_star_file());
    atlas
}

/// Its pixels, with these stars if `features` have stars.
fn pixels(time: f64, features: Features, stars: &Stars) -> Vec<[u8; 3]> {
    let [lat, lon, alt, heading, pitch, fov] = PLACE.map(|(_, value)| value);
    let at = Geodetic::from_degrees(lat, lon, alt);
    let camera = Camera::from_geodetic(at, heading.to_radians(), pitch.to_radians(), 0.0, fov.to_radians());
    let sun_dir = sun_direction_ecef(time);
    let view = View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: EXPOSURE };
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    eng.set_stars(Some(stars)).expect("stars");
    let mut frame = Frame::new();
    let stars = Some((stars, to_ecef(time)));
    let scene = Scene { moon: Some(moon_ecef(time)), planets: &planets(time), stars, ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: OutputMode::SdrSrgb }).expect("frame");
    eng.render(&frame).expect("offscreen");
    decode_rgb8(eng.pixel_layout(), eng.pixels())
}

/// The picture file that the program should write.
fn picture(time: f64, features: Features, stars: &Stars) -> Vec<u8> {
    atlas_png::encode_rgb8(SIZE.0, SIZE.1, &pixels(time, features, stars).concat())
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a path of letters")
}

/// A folder of its own with nothing in it.
fn folder(name: &str) -> PathBuf {
    let folder = e2e::source::artefacts("stars").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

/// Has the program draw the evening into `home`, with an answer that the driver does not give by itself, if any
/// (`ATLAS_ANSWERS`). Whether it ended well, the picture, and what it said and complained about.
fn draw(program: &Path, home: &Path, options: &[&str], answers: &str) -> (bool, Option<Vec<u8>>, [String; 2]) {
    let out = home.join("picture.png");
    let _ = std::fs::remove_file(&out);
    let mut atlas = atlas(program);
    atlas.arg("--measure").args(options).arg("--out").arg(&out);
    if !answers.is_empty() {
        atlas.env("ATLAS_ANSWERS", answers);
    }
    let run = atlas.output().expect("start the program");
    let said = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    (run.status.success(), std::fs::read(&out).ok(), said)
}

/// Stars that are where the real ones are not, and the file that they are in.
fn others() -> (Vec<u8>, Stars) {
    let mut rng = Rng(25);
    let many = (0..3000).map(|_| atlas_geo::planets::Light { direction: rng.direction(), light: light_of(3.2), color: [100; 3] });
    let many: Vec<_> = many.collect();
    let file = atlas_assembler::write_stars(&many).expect("a file of stars");
    let stars = atlas_gate::stars(&file, 1 << 20).expect("other stars");
    (file, stars)
}

/// They come with the program, as a file next to it. If that is missing, or is not what it should be, there is
/// a sky without stars, and the program says why. A file that somebody names is taken instead, and if
/// something is wrong with that one, it is an error.
#[test]
fn e2e_stars_have_their_switch_and_their_file() {
    let _gpu = gpu_lock();
    let home = folder("a program alone");
    let (program, own) = (home.join("atlas"), home.join("stars.lights"));
    e2e::second_name(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program);
    let (file_of_others, others) = others();
    let [with, without, with_others] =
        [(WITH, shipped()), (WITHOUT, shipped()), (WITH, &others)].map(|(features, stars)| picture(TIME, features, stars));
    assert!(with != without && with != with_others && with_others != without);
    // That the options give this picture, and what the program says to it.
    let gives = |options: &[&str], expected: &[u8], complains: &str| {
        let (ended_well, seen, [said, complaint]) = draw(&program, &home, options, "");
        let state = if expected == without { ", planets on, stars off" } else { ", planets on, stars on" };
        assert!(ended_well && said.contains(state), "{options:?}: {state} expected in\n{said}{complaint}");
        assert!(seen.as_deref() == Some(expected), "{options:?}: another picture\n{complaint}");
        assert!(complaint.contains(complains) && complaint.is_empty() == complains.is_empty(), "{options:?}: {complaint}");
    };
    gives(&[], &without, "no stars: stars.lights is not where it should be; --stars FILE says where it is");
    std::fs::copy(shipped_star_file(), &own).expect("a copy of the stars");
    gives(&[], &with, "");
    gives(&["--no-stars"], &without, "");
    // What is off is not even looked at.
    gives(&["--no-stars", "--stars", "/no/such/file"], &without, "");
    let written = |name: &str, bytes: &[u8]| {
        let path = home.join(name);
        std::fs::write(&path, bytes).expect("write");
        text(&path).to_string()
    };
    let other = written("other stars", &file_of_others);
    gives(&["--stars", &other], &with_others, "");
    // One that `cargo` has just built finds them where the repository has them.
    let checkout = folder("a checkout");
    let (assets, target) = (checkout.join("assets"), checkout.join("target/release"));
    for folder in [&assets, &target] {
        std::fs::create_dir_all(folder).expect("a folder");
    }
    std::fs::copy(&own, assets.join("stars.lights")).expect("a copy of the stars");
    e2e::second_name(&program, &target.join("atlas"));
    let (ended_well, seen, [said, complaint]) = draw(&target.join("atlas"), &home, &[], "");
    assert!(ended_well && seen.as_ref() == Some(&with) && complaint.is_empty(), "{said}{complaint}");
    std::fs::remove_dir_all(&checkout).expect("clean up");

    // What is wrong with a file: that it is not there, or what the gate says.
    let mut flipped = std::fs::read(&own).expect("the stars");
    let middle = flipped.len() / 2;
    flipped[middle] ^= 4;
    for (file, why) in [
        ("/no/such/file", "/no/such/file: "),
        (&written("damaged stars", &flipped), "damaged stars: "),
        (&written("something else", b"STARS? Not these."), "something else than stars"),
        (text(&home), "a program alone: not a file"),
    ] {
        let (ended_well, seen, [_, complaint]) = draw(&program, &home, &["--stars", file], "");
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{file}: {complaint}");
    }
    std::fs::write(&own, &flipped).expect("write");
    gives(&[], &without, "no stars: ");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// A GPU without memory for the stars that somebody asked for is an error. If they only come with the program, it is no
/// reason not to show the globe.
#[test]
fn e2e_no_memory_for_the_stars_is_said() {
    let _gpu = gpu_lock();
    let home = folder("a program on a small GPU");
    let program = home.join("atlas");
    e2e::second_name(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program);
    std::fs::copy(shipped_star_file(), home.join("stars.lights")).expect("a copy of the stars");
    let other = home.join("other stars");
    std::fs::write(&other, others().0).expect("write");
    // Memory is asked for twice before that: for the picture, and to read it.
    let no_memory = "vkAllocateMemory 2 1 -2";
    let (ended_well, seen, [_, complaint]) = draw(&program, &home, &["--stars", text(&other)], no_memory);
    assert!(!ended_well && seen.is_none() && complaint.contains("vkAllocateMemory"), "{complaint}");
    // The same in the program's own place is no reason not to show the globe.
    let (ended_well, seen, [said, complaint]) = draw(&program, &home, &[], no_memory);
    assert!(ended_well && said.contains("stars off") && complaint.starts_with("no stars: vkAllocateMemory"), "{said}{complaint}");
    assert!(seen == Some(picture(TIME, WITHOUT, shipped())), "not the picture without stars");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// Who looks where Sirius is by then has it in the middle of the picture, brighter than all around it.
#[test]
fn e2e_sirius_stands_where_it_is_at_that_time() {
    let _gpu = gpu_lock();
    let out = e2e::source::artefacts("stars").join("sirius.png");
    let run = built().arg("--out").arg(&out).output().expect("start the program");
    assert!(run.status.success() && run.stderr.is_empty(), "{}", String::from_utf8_lossy(&run.stderr));
    let rgb = pixels(TIME, WITH, shipped());
    let expected = atlas_png::encode_rgb8(SIZE.0, SIZE.1, &rgb.concat());
    assert!(std::fs::read(&out).expect("the picture") == expected, "not the picture with the stars");
    let (at, brightest) = rgb.iter().enumerate().max_by_key(|(_, rgb)| rgb[1]).expect("a pixel");
    let (x, y) = (at as u32 % SIZE.0, at as u32 / SIZE.0);
    // (A pixel is a tenth of a degree, and it has moved by a hundredth since the year 2000.)
    assert!((79..=80).contains(&x) && (49..=50).contains(&y) && brightest[1] > 100, "{brightest:?} at {x} {y}");
}

/// Runs the program in a window with a script, and returns what it printed, and complained about.
fn fly(name: &str, options: &[&str], script: &str, answers: &str) -> Option<(String, String)> {
    let path = e2e::source::artefacts("stars").join(format!("{name}.txt"));
    std::fs::write(&path, script).expect("write the script");
    let mut atlas = built();
    atlas.arg("--window").args(options).arg("--script").arg(&path);
    if !answers.is_empty() {
        atlas.env("ATLAS_ANSWERS", answers);
    }
    let run = atlas.output().expect("start the program");
    let [out, err] = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert!(!run.status.success() && err.contains("windows are not supported on this platform yet"), "{out}{err}");
        return None;
    }
    assert!(run.status.success() && e2e::watched(&out), "{name}: {out}{err}");
    Some((out, err))
}

/// Presses the key, writes what is on show then into a file, and says how much of the GPU's memory is taken.
fn press(shot: &Path) -> String {
    format!("press h\nrelease h\n{}", look(shot))
}

fn look(shot: &Path) -> String {
    format!("capture {}\nframes 3\nmemory\n", shot.display())
}

fn shots<const N: usize>(name: &str) -> [PathBuf; N] {
    std::array::from_fn(|n| e2e::source::artefacts("stars").join(format!("{name}_{n}.png")))
}

/// The key that switches them. What it takes away is gone from the GPU too, and comes back as it was. And they go
/// round with the time that is shown, not with the clock on the wall, nor do they stay where they were when the
/// window opened.
#[test]
fn e2e_window_switches_the_stars_and_moves_them_with_the_time() {
    let _gpu = gpu_lock();
    let shots: [PathBuf; 4] = shots("window");
    let later = format!("press .\nframes 4\nrelease .\ncapture {}\n", shots[3].display());
    let script = [look(&shots[0]), press(&shots[1]), press(&shots[2]), later].concat();
    let Some((out, complaint)) = fly("window", &[], &script, "") else { return };
    assert!(complaint.is_empty(), "{complaint}");
    // Four frames of a sixtieth of a second, in each of which an hour goes by per second.
    let moved = (0..4).fold(TIME, |time, _| time + 3600.0 / 60.0);
    let expected = [(TIME, WITH), (TIME, WITHOUT), (TIME, WITH), (moved, WITH)].map(|(time, on)| picture(time, on, shipped()));
    assert!(expected[0] != expected[1] && expected[0] != expected[3], "pictures that prove nothing");
    for (shot, right) in shots.iter().zip(&expected) {
        assert!(std::fs::read(shot).expect("a picture") == *right, "not the picture that should be on show: {}", shot.display());
    }
    // Bytes, allocations and objects: 16 bytes for each star, and what goes with their buffer. (What that is
    // is the business of `stars_life.rs`.)
    let memory = |line: &str| -> Vec<u64> { line.split_whitespace().filter_map(|word| word.parse().ok()).collect() };
    let there: Vec<Vec<u64>> = out.lines().filter_map(|line| line.strip_prefix("memory: ")).map(memory).collect();
    let more: Vec<u64> = there[0].iter().zip(&there[1]).map(|(with, without)| with - without).collect();
    let bytes = 16 * shipped().count() as u64;
    assert!((bytes..bytes + 64 * 1024).contains(&more[0]) && more[1..] == [1, 5], "{more:?} in {there:?}");
    // The second time there are two objects more: the program that draws the globe without them stays, for the next time
    // that they are switched off, and the layout that it was made for. (That was one as long as each pixel went through the
    // air itself: such a layout belongs to the land or to the engine then, and was there from the beginning. With a
    // table of the air there is one for each set of parts that a program reads, from the first such program on.)
    let again = vec![there[0][0], there[0][1], there[0][2] + 2];
    assert_eq!((there.len(), &there[2]), (3, &again), "{there:?}");
}

/// A window at rest draws nothing. But when the key switches the stars that is to be seen at once, on or off:
/// one picture more than the one that there was.
#[test]
fn e2e_window_at_rest_shows_stars_that_come_and_go() {
    let _gpu = gpu_lock();
    let frames = |out: &str| -> Vec<u32> {
        let count = |line: &str| line.strip_prefix("live: ")?.split(' ').next()?.parse().ok();
        out.lines().filter_map(count).collect()
    };
    let script = "press h at rest\n".repeat(3);
    let Some((out, complaint)) = fly("rest", &[], &script, "") else { return };
    assert!(complaint.is_empty() && frames(&out) == [2; 3], "{out}{complaint}");
    let (out, _) = fly("rest_without", &["--no-stars"], &script, "").expect("windows");
    assert_eq!(frames(&out), [2; 3], "begun without stars: {out}");
}

/// Whatever is wrong when the key asks for them: they stay away until it is pressed once more, the program
/// says why, and all else stays on show.
#[test]
fn e2e_window_goes_on_when_the_stars_cannot_come() {
    let _gpu = gpu_lock();
    let pictures = [WITHOUT, WITHOUT, WITH].map(|features| picture(TIME, features, shipped()));
    // Off, on, and on again.
    let shots: [PathBuf; 3] = shots("no_stars");
    let script: String = shots.iter().map(|shot| press(shot)).collect();
    // Memory is asked for once for the stars, three times for the table of the air and three times for that of the Moon's light,
    // once for the first capture, and then for stars again.
    let Some((_, complaint)) = fly("no_memory", &[], &script, "vkAllocateMemory 8 1 -2") else { return };
    assert!(complaint.starts_with("the stars stay as they are: vkAllocateMemory") && complaint.lines().count() == 1, "{complaint}");
    for (shot, right) in shots.iter().zip(&pictures) {
        assert!(std::fs::read(shot).expect("a picture") == *right, "{}: another picture", shot.display());
    }
    // The program began without them, for want of a file: it asks for that every time.
    let (_, complaint) = fly("no_file", &["--no-stars", "--stars", "/no/such/file"], &script, "").expect("windows");
    let complaints: Vec<&str> = complaint.lines().collect();
    assert!(
        complaints.len() == 3 && complaints.iter().all(|one| one.starts_with("the stars stay as they are: /no/such/file: ")),
        "{complaints:?}"
    );
    for shot in &shots {
        assert!(std::fs::read(shot).expect("a picture") == pictures[0], "{}: another picture", shot.display());
    }
}
