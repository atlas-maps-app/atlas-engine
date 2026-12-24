//! Names in the program: they are on by themselves, out of the files that come with it, and have a switch
//! on the command line and a key in a window. What they have to look like is drawn here by an engine that
//! is given the same files.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::names::Kind;
use atlas_geo::{Geodetic, sun::sun_direction_ecef};
use e2e::land::{World, shipped_file};
use e2e::names::{Named, made_up, shipped_name_files};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::{Path, PathBuf};
use std::process::Command;

const SIZE: (u32, u32) = (320, 200);
/// 2023-11-15, late morning over Europe.
const TIME: f64 = 1_700_045_000.0;
/// What the program has switched on by itself, of what shows here. There is no land but where a test
/// says so.
const BARE: Features = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER);
const NAMES: Features = BARE.with(Features::NAMES);

/// The program over Europe, without the land that comes with it.
fn atlas(program: &Path) -> Command {
    let mut atlas = Command::new(program);
    // (Stars came later, and are what `stars.rs` is about. By day there are none to be seen. So did light and shadow on
    // the ground, which `relief.rs` is about.)
    atlas.args(["--size", "320x200", "--tier", "1", "--time", &TIME.to_string(), "--exposure", "1", "--no-stars", "--no-relief"]);
    atlas.args(["--lat", "47", "--lon", "9", "--alt", "2500000", "--pitch", "-90"]);
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    atlas
}

/// The picture file it should write, with these names if `features` have names.
fn picture(features: Features, named: &Named, density: f32) -> Vec<u8> {
    let camera = Camera::from_geodetic(Geodetic::from_degrees(47.0, 9.0, 2.5e6), 0.0, (-90f64).to_radians(), 0.0, 45f64.to_radians());
    let (width, height) = SIZE;
    let view = View { camera, width, height, density, sun_dir: sun_direction_ecef(TIME), sun_illuminance: SUN, exposure: 1.0 };
    let mut eng = engine(width, height, OutputMode::SdrSrgb);
    eng.set_names(Some(&named.words)).expect("names");
    let mut frame = Frame::new();
    let scene = Scene { land: World::given(&mut eng, features), names: Some(&named.chosen), ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: OutputMode::SdrSrgb }).expect("a frame");
    assert_eq!(!frame.drawn_names().is_empty(), features.contains(Features::NAMES), "{features:?}");
    eng.render(&frame).expect("a picture");
    atlas_png::encode_rgb8(width, height, &decode_rgb8(eng.pixel_layout(), eng.pixels()).concat())
}

/// Some towns in the same view that are on no map.
fn elsewhere() -> Named {
    let town = |n: i32| (Kind::Town, 8, [42.0 + f64::from(n / 3) * 4.0, 1.0 + f64::from(n % 3) * 7.0], "Atlantis");
    made_up(&(0..9).map(town).collect::<Vec<_>>())
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a path of letters")
}

/// A folder of its own with nothing in it.
fn folder(name: &str) -> PathBuf {
    let folder = e2e::source::artefacts("names").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

/// Has the program draw Europe without land into `home`, with an answer that the driver does not give by itself, if any
/// (`ATLAS_ANSWERS`). Whether it ended well, the picture, and what it said and complained about.
fn look(program: &Path, home: &Path, options: &[&str], answers: &str) -> (bool, Option<Vec<u8>>, [String; 2]) {
    let out = home.join("picture.png");
    let _ = std::fs::remove_file(&out);
    let mut atlas = atlas(program);
    atlas.args(["--no-land", "--measure"]).args(options).arg("--out").arg(&out);
    if !answers.is_empty() {
        atlas.env("ATLAS_ANSWERS", answers);
    }
    let run = atlas.output().expect("start the program");
    let said = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    (run.status.success(), std::fs::read(&out).ok(), said)
}

/// They come with the program, as two files next to it. If one is missing, or is not what it should be,
/// there is a globe without names, and the program says why. Files that somebody names are taken instead,
/// and if something is wrong with those, that is an error.
#[test]
fn e2e_names_have_their_switch_and_their_files() {
    let _gpu = gpu_lock();
    let home = folder("a program alone");
    let program = home.join("atlas");
    std::fs::copy(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program).expect("a copy of the program");
    let (shipped, others) = (Named::shipped(), elsewhere());
    let (with, without, with_others) = (picture(NAMES, shipped, 1.0), picture(BARE, shipped, 1.0), picture(NAMES, &others, 1.0));
    assert!(with != without && with != with_others && with_others != without);
    // That the options give this picture, and what the program says to it.
    let gives = |options: &[&str], expected: &[u8], complains: &str| {
        let (ended_well, seen, [said, complaint]) = look(&program, &home, options, "");
        let state = if expected == without { "borders off, names off" } else { "borders off, names on" };
        assert!(ended_well && said.contains(state), "{options:?}: {state} expected in\n{said}{complaint}");
        assert!(seen.as_deref() == Some(expected), "{options:?}: another picture\n{complaint}");
        assert!(complaint.contains(complains) && complaint.is_empty() == complains.is_empty(), "{options:?}: {complaint}");
    };
    let [names, letters] = shipped_name_files();
    let [own_names, own_letters] = ["places.names", "open_sans.letters"].map(|file| home.join(file));

    gives(&[], &without, "no names: open_sans.letters is not where it should be; --letters FILE says where it is");
    std::fs::copy(&letters, &own_letters).expect("a copy of the letters");
    gives(&[], &without, "no names: places.names is not where it should be; --names FILE says where it is");
    std::fs::copy(&names, &own_names).expect("a copy of the names");
    gives(&[], &with, "");
    gives(&["--no-names"], &without, "");
    // What is off is not even looked at.
    gives(&["--no-names", "--names", "/no/such/file"], &without, "");
    // Another one of both, or of one of them.
    let written = |name: &str, bytes: &[u8]| {
        let path = home.join(name);
        std::fs::write(&path, bytes).expect("write");
        text(&path).to_string()
    };
    let other = written("other names", &atlas_assembler::write_names(&others.names));
    gives(&["--names", &other], &with_others, "");
    gives(&["--names", &other, "--letters", text(&letters)], &with_others, "");
    gives(&["--letters", text(&letters)], &with, "");
    // One that `cargo` has just built finds them where the repository has them.
    let checkout = folder("a checkout");
    let (assets, built) = (checkout.join("assets"), checkout.join("target/release"));
    for folder in [&assets, &built] {
        std::fs::create_dir_all(folder).expect("a folder");
    }
    std::fs::copy(&names, assets.join("places.names")).expect("a copy of the names");
    std::fs::copy(&letters, assets.join("open_sans.letters")).expect("a copy of the letters");
    std::fs::copy(&program, built.join("atlas")).expect("a copy of the program");
    let (ended_well, seen, [said, complaint]) = look(&built.join("atlas"), &home, &[], "");
    assert!(ended_well && seen.as_ref() == Some(&with), "{said}{complaint}");
    std::fs::remove_dir_all(&checkout).expect("clean up");

    // What is wrong with a file: that it is not there, or what the gate says, or that a name is written
    // with letters that are not in the other one.
    let flipped = |file: &Path| {
        let mut bytes = std::fs::read(file).expect("a file");
        let middle = bytes.len() / 2;
        bytes[middle] ^= 4;
        bytes
    };
    let (bad_names, bad_letters) = (flipped(&names), flipped(&letters));
    let mut few = atlas_text::Letters::with_room(4, 400);
    for letter in ['A', 'a', 't', '•'].map(|character| shipped.letters.at(shipped.letters.find(character).expect("a letter"))) {
        few.push(letter).expect("a letter");
    }
    let few = written("few letters", &atlas_assembler::write_letters(&few));
    let both = format!("places.names with {few}: names with a letter that there is no image of");
    for (options, why) in [
        (["--names", "/no/such/file"], "/no/such/file: "),
        (["--letters", "/no/such/file"], "/no/such/file: "),
        (["--names", &written("damaged names", &bad_names)], "damaged names: "),
        (["--letters", &written("damaged letters", &bad_letters)], "damaged letters: "),
        (["--names", text(&letters)], "something else than names"),
        (["--letters", text(&names)], "something else than letters"),
        (["--letters", &few], &both),
        (["--names", text(&home)], "a program alone: not a file"),
    ] {
        let (ended_well, seen, [_, complaint]) = look(&program, &home, &options, "");
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{options:?}: {complaint}");
    }
    std::fs::write(&own_letters, &bad_letters).expect("write");
    gives(&[], &without, "no names: ");
    std::fs::copy(&letters, &own_letters).expect("a copy of the letters");
    std::fs::write(&own_names, &bad_names).expect("write");
    gives(&[], &without, "places.names: ");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// A GPU without memory for the names that somebody asked for is an error. If they only come with the program, it is no
/// reason not to show the globe.
#[test]
fn e2e_no_memory_for_the_names_is_said() {
    let _gpu = gpu_lock();
    let home = folder("a program on a small GPU");
    let program = home.join("atlas");
    std::fs::copy(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program).expect("a copy of the program");
    let [names, letters] = shipped_name_files();
    std::fs::copy(&names, home.join("places.names")).expect("a copy of the names");
    std::fs::copy(&letters, home.join("open_sans.letters")).expect("a copy of the letters");
    let other = home.join("other names");
    std::fs::write(&other, atlas_assembler::write_names(&elsewhere().names)).expect("write");
    // Memory is asked for twice before that: for the picture, and to read it.
    let no_memory = "vkAllocateMemory 2 1 -2";
    let (ended_well, seen, [_, complaint]) = look(&program, &home, &["--names", text(&other)], no_memory);
    assert!(!ended_well && seen.is_none() && complaint.contains("vkAllocateMemory"), "{complaint}");
    let (ended_well, seen, [said, complaint]) = look(&program, &home, &[], no_memory);
    assert!(ended_well && said.contains("names off") && complaint.starts_with("no names: vkAllocateMemory"), "{said}{complaint}");
    assert!(seen == Some(picture(BARE, Named::shipped(), 1.0)), "not the picture without names");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// The program as `cargo` has built it. It is told where its files are, for what `cargo` builds does not
/// have to be where the repository is.
fn built() -> Command {
    let mut atlas = atlas(&e2e::program(env!("CARGO_BIN_EXE_atlas")));
    let [names, letters] = shipped_name_files();
    atlas.arg("--names").arg(names).arg("--letters").arg(letters);
    atlas
}

/// Where a screen has several small pixels in place of one, names are as many times as large.
#[test]
fn e2e_names_are_as_large_as_a_screen_is_dense() {
    let _gpu = gpu_lock();
    let out = e2e::source::artefacts("names").join("dense.png");
    let mut pictures = Vec::new();
    for density in ["1", "1.3", "1.7", "2"] {
        let run = built().args(["--no-land", "--density", density, "--out"]).arg(&out).output().expect("start the program");
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let written = std::fs::read(&out).expect("a picture");
        assert!(written == picture(NAMES, Named::shipped(), density.parse().expect("a number")), "not the picture at density {density}");
        assert!(!pictures.contains(&written), "density {density} changes nothing");
        pictures.push(written);
    }
}

/// Runs the program in a window with a script, and returns what it printed, and complained about.
fn fly(name: &str, options: &[&str], script: &str, answers: &str) -> Option<(String, String)> {
    fly_with(built(), name, options, script, answers)
}

fn fly_with(mut atlas: Command, name: &str, options: &[&str], script: &str, answers: &str) -> Option<(String, String)> {
    let path = e2e::source::artefacts("names").join(format!("{name}.txt"));
    std::fs::write(&path, script).expect("write the script");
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

/// Presses a key, writes what is on show then into a file, and says how much of the GPU's memory is
/// taken. `None`: no key.
fn step(key: Option<char>, shot: &Path) -> String {
    let press = key.map_or(String::new(), |key| format!("press {key}\nrelease {key}\n"));
    format!("{press}capture {}\nframes 3\nmemory\n", shot.display())
}

fn shots<const N: usize>(name: &str) -> [PathBuf; N] {
    std::array::from_fn(|n| e2e::source::artefacts("names").join(format!("{name}_{n}.png")))
}

/// The key that switches them, whether there is land or not. What it takes away is gone from the GPU too,
/// and comes back as it was.
#[test]
fn e2e_window_switches_the_names() {
    let _gpu = gpu_lock();
    let (land, all) = (BARE.with(Features::LAND), NAMES.with(Features::LAND));
    // The key that is pressed, and what is on show then.
    let steps = [
        (None, all),
        (Some('p'), land),
        (Some('p'), all),
        (Some('c'), NAMES),
        (Some('p'), BARE),
        (Some('p'), NAMES),
        (Some('p'), BARE),
        (Some('c'), land),
        (Some('p'), all),
    ];
    let shots: [PathBuf; 9] = shots("window");
    let script: String = steps.iter().zip(&shots).map(|((key, _), shot)| step(*key, shot)).collect();
    let file = shipped_file();
    let Some((out, complaint)) = fly("window", &["--land", text(&file)], &script, "") else { return };
    assert!(complaint.is_empty(), "{complaint}");
    let expected = [BARE, land, NAMES, all].map(|features| (features, picture(features, Named::shipped(), 1.0)));
    assert!((0..4).all(|a| (0..a).all(|b| expected[a].1 != expected[b].1)), "pictures that are the same prove nothing");
    for ((key, features), shot) in steps.iter().zip(&shots) {
        let shown = std::fs::read(shot).unwrap_or_else(|e| panic!("{}: {e}", shot.display()));
        let right = &expected.iter().find(|one| one.0 == *features).expect("one of the pictures").1;
        assert!(shown == *right, "after {key:?}: {} is not {features:?}", shot.display());
    }
    // Bytes, allocations and objects. What names take is the business of `names_life.rs`; here, that a
    // key gives all of it back: the program that draws them, too.
    let memory = |line: &str| -> Vec<u64> { line.split_whitespace().filter_map(|word| word.parse().ok()).collect() };
    let there: Vec<Vec<u64>> = out.lines().filter_map(|line| line.strip_prefix("memory: ")).map(memory).collect();
    let words = 4 * Named::shipped().words.words().len() as u64;
    let takes = |with: usize, without: usize| {
        let more: Vec<u64> = there[with].iter().zip(&there[without]).map(|(with, without)| with - without).collect();
        assert!((words..words + 64 * 1024).contains(&more[0]) && more[1..] == [1, 5], "{more:?} in {there:?}");
    };
    assert_eq!((there.len(), &there[0], &there[3], &there[4]), (9, &there[2], &there[5], &there[6]), "{there:?}");
    [(0, 1), (3, 4), (5, 4), (8, 7)].into_iter().for_each(|(with, without)| takes(with, without));
}

/// Presses these keys, each one while the window is at rest.
fn pressed(keys: &[&str]) -> String {
    keys.iter().map(|key| format!("press {key} at rest\n")).collect()
}

/// How many frames were drawn after each of them.
fn frames(out: &str) -> Vec<u32> {
    let count = |line: &str| line.strip_prefix("live: ")?.split(' ').next()?.parse().ok();
    out.lines().filter_map(count).collect()
}

/// A window at rest draws nothing. But whatever a key switches is to be seen at once, on or off: that is one
/// picture more than the one that there was.
#[test]
fn e2e_window_at_rest_shows_what_a_key_switches() {
    let _gpu = gpu_lock();
    let file = shipped_file();
    // (The names in between: with and without land, and with everything else as it was.)
    let keys = ["p", "p", "c", "p", "p", "c", "g", "g", "t", "p", "t", "p", "-", "="];
    let Some((out, complaint)) = fly("rest", &["--land", text(&file)], &pressed(&keys), "") else { return };
    assert!(complaint.is_empty(), "{complaint}");
    assert_eq!(frames(&out), [2; 14], "{keys:?}: {out}");
    let (out, _) = fly("rest_without", &["--no-land", "--no-names"], &pressed(&["p", "p"]), "").expect("windows");
    assert_eq!(frames(&out), [2; 2], "begun without names: {out}");
}

/// Switched on, but there was no memory for them at the start: the key brings them, and they are to be seen at once.
#[test]
fn e2e_window_at_rest_shows_names_that_come_late() {
    let _gpu = gpu_lock();
    let home = folder("a program with its names");
    let program = home.join("atlas");
    std::fs::copy(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program).expect("a copy of the program");
    for (file, own) in shipped_name_files().iter().zip(["places.names", "open_sans.letters"]) {
        std::fs::copy(file, home.join(own)).expect("a copy of a file");
    }
    let flown = fly_with(atlas(&program), "rest_late", &["--no-land"], &pressed(&["p", "p"]), "vkAllocateMemory 0 1 -2");
    let Some((out, complaint)) = flown else { return };
    assert!(complaint.starts_with("no names: vkAllocateMemory") && complaint.lines().count() == 1, "{complaint}");
    assert_eq!(frames(&out), [2; 2], "begun without memory for names: {out}");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// Whatever is wrong when the key asks for them: they stay away until it is pressed once more, the program
/// says why, and all else stays on show.
#[test]
fn e2e_window_goes_on_when_the_names_cannot_come() {
    let _gpu = gpu_lock();
    let pictures = [BARE, BARE, NAMES].map(|features| picture(features, Named::shipped(), 1.0));
    // Off, on, and on again.
    let shots: [PathBuf; 3] = shots("no_names");
    let script: String = shots.iter().map(|shot| step(Some('p'), shot)).collect();
    // Memory is asked for once for the names, once for the first capture, and then for names again.
    let Some((_, complaint)) = fly("no_memory", &["--no-land"], &script, "vkAllocateMemory 2 1 -2") else { return };
    assert!(complaint.starts_with("the names stay as they are: vkAllocateMemory") && complaint.lines().count() == 1, "{complaint}");
    for (shot, right) in shots.iter().zip(&pictures) {
        assert!(std::fs::read(shot).expect("a picture") == *right, "{}: another picture", shot.display());
    }
    // The program began without them, for want of a file: it asks for that every time.
    let options = ["--no-land", "--no-names", "--names", "/no/such/file"];
    let (_, complaint) = fly("no_file", &options, &script, "").expect("windows");
    let complaints: Vec<&str> = complaint.lines().collect();
    assert!(
        complaints.len() == 3 && complaints.iter().all(|one| one.starts_with("the names stay as they are: /no/such/file: ")),
        "{complaints:?}"
    );
    for shot in &shots {
        assert!(std::fs::read(shot).expect("a picture") == pictures[0], "{}: another picture", shot.display());
    }
}
