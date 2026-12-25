//! Light and shadow on the ground in the program: on by themselves, out of the file that comes with it, with a
//! switch on the command line, and with a key in a window, where they come little by little. What they have to
//! look like is drawn here by an engine that is given the same ground.

#![forbid(unsafe_code)]

use atlas_assembler::{Picture, heights};
use atlas_camera::Camera;
use atlas_engine::{ReliefSize, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_gate::Heights;
use atlas_geo::{Geodetic, sun::sun_direction_ecef};
use atlas_relief::{tile, tiles};
use e2e::land::{World, shipped_file};
use e2e::relief::Relief;
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::process::Command;

const SIZE: (u32, u32) = (320, 200);
/// 2023-11-15, late morning over Europe.
const TIME: f64 = 1_700_045_000.0;
/// What the program has switched on by itself, of what shows here. There is no land but where a test
/// says so.
const BARE: Features = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER);
const RELIEF: Features = BARE.with(Features::RELIEF);

/// The file that comes with the program.
fn shipped_heights() -> PathBuf {
    e2e::source::root().join("assets/ground.heights")
}

/// The program over Europe, without the names that come with it and without what shines in the sky.
fn atlas(program: &Path) -> Command {
    let mut atlas = Command::new(program);
    atlas.args(["--no-names", "--no-moon", "--no-planets", "--no-stars"]);
    atlas.args(["--size", "320x200", "--time", &TIME.to_string(), "--exposure", "1"]);
    atlas.args(["--lat", "47", "--lon", "9", "--alt", "2500000", "--pitch", "-90"]);
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    atlas
}

/// The picture file it should write with `--tier 1`, when the engine has so many levels of this ground.
fn picture(features: Features, ground: &Relief, levels: u8) -> Vec<u8> {
    let camera = Camera::from_geodetic(Geodetic::from_degrees(47.0, 9.0, 2.5e6), 0.0, (-90f64).to_radians(), 0.0, 45f64.to_radians());
    let (width, height) = SIZE;
    let view = View { camera, width, height, density: 1.0, sun_dir: sun_direction_ecef(TIME), sun_illuminance: SUN, exposure: 1.0 };
    let mut eng = engine(width, height, OutputMode::SdrSrgb);
    if levels > 0 {
        eng.set_relief(Some(ReliefSize { levels: ground.levels(), at_once: tiles(levels) })).expect("an image for relief");
        assert_eq!(ground.feed(&mut eng), tiles(levels));
    }
    let mut frame = Frame::new();
    let scene = Scene { land: World::given(&mut eng, features), relief: eng.relief(), ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: OutputMode::SdrSrgb }).expect("a frame");
    assert_eq!(frame.relief > 0, levels > 0 && features.contains(Features::RELIEF));
    eng.render(&frame).expect("a picture");
    atlas_png::encode_rgb8(width, height, &decode_rgb8(eng.pixel_layout(), eng.pixels()).concat())
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a path of letters")
}

/// A folder of its own with nothing in it.
fn folder(name: &str) -> PathBuf {
    let folder = e2e::source::artefacts("relief").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

/// The file with one bit of it turned over, as another one.
fn damaged(file: &[u8], at: usize, path: &Path) -> String {
    let mut file = file.to_vec();
    file[at] ^= 4;
    std::fs::write(path, file).expect("write");
    text(path).to_string()
}

/// Ground that goes up and down by 3 km, every 20 degrees, in a file.
fn other_ground() -> Vec<u8> {
    let wave = |cell: usize| (cell as f64 * 18f64.to_radians()).sin();
    let mut waves = |_| Ok((0..180 * 360).map(|cell| (3000.0 * wave(cell / 360) * wave(cell % 360)) as f32).collect());
    heights(Picture { per_degree: 1, side: 360, kept: 0, part: &mut waves }, 1, 20.0).expect("a file").0
}

/// Has the program draw Europe without land into `home`, with an answer that the driver does not give by itself, if any
/// (`ATLAS_ANSWERS`). Whether it ended well, the picture, and what it said and complained about.
fn look(program: &Path, home: &Path, options: &[&str], answers: &str) -> (bool, Option<Vec<u8>>, [String; 2]) {
    let out = home.join("picture.png");
    let _ = std::fs::remove_file(&out);
    let mut atlas = atlas(program);
    atlas.args(["--tier", "1", "--no-land", "--frames", "3", "--measure"]).args(options).arg("--out").arg(&out);
    if !answers.is_empty() {
        atlas.env("ATLAS_ANSWERS", answers);
    }
    let run = atlas.output().expect("start the program");
    let said = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    (run.status.success(), std::fs::read(&out).ok(), said)
}

/// The program in a folder of its own, with nothing beside it.
fn alone(home: &Path) -> PathBuf {
    let program = home.join("atlas");
    e2e::second_name(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program);
    program
}

/// They come with the program, as a file next to it. If that is missing, or is not what it should be, there is
/// a globe without them, and the program says why. A file that somebody names is taken instead, and if
/// something is wrong with that one, it is an error.
#[test]
fn e2e_relief_has_its_switch_and_its_file() {
    let _gpu = gpu_lock();
    let home = folder("a program alone");
    let program = alone(&home);
    let other_file = other_ground();
    let (shipped, others) = (Relief::shipped(), Relief::of_file(&other_file));
    // Each with the bytes that go to the GPU for it, all of them with the first picture.
    let none = (picture(BARE, shipped, 0), 0);
    let [its_own, another] = [shipped, &others].map(|ground| (picture(RELIEF, ground, ground.levels()), ground.bytes()));
    assert!(its_own.0 != none.0 && its_own.0 != another.0 && another.0 != none.0);
    // That the options give this picture, and what the program says to it.
    let gives = |options: &[&str], (expected, bytes): &(Vec<u8>, u64), complains: &str| {
        let (ended_well, seen, [said, complaint]) = look(&program, &home, options, "");
        let state = if *bytes == 0 { "stars off, relief off" } else { "stars off, relief on" };
        let uploads = format!("first frame {bytes}, last frame 0 bytes");
        assert!(
            ended_well && said.contains(state) && said.contains(&uploads),
            "{options:?}: {state}, {uploads} expected in\n{said}{complaint}"
        );
        assert!(seen.as_ref() == Some(expected), "{options:?}: another picture\n{complaint}");
        assert!(complaint.contains(complains) && complaint.is_empty() == complains.is_empty(), "{options:?}: {complaint}");
    };

    gives(&[], &none, "no relief: ground.heights is not where it should be; --heights FILE says where it is");
    let own = home.join("ground.heights");
    std::fs::copy(shipped_heights(), &own).expect("a copy of the file");
    gives(&[], &its_own, "");
    gives(&["--no-relief"], &none, "");
    // What is off is not even looked at.
    gives(&["--no-relief", "--heights", "/no/such/file"], &none, "");
    let named = home.join("other ground");
    std::fs::write(&named, &other_file).expect("write");
    gives(&["--heights", text(&named)], &another, "");
    // One that `cargo` has just built finds them where the repository has them.
    let checkout = folder("a checkout");
    let (assets, built) = (checkout.join("assets"), checkout.join("target/release"));
    for folder in [&assets, &built] {
        std::fs::create_dir_all(folder).expect("a folder");
    }
    std::fs::copy(shipped_heights(), assets.join("ground.heights")).expect("a copy of the file");
    e2e::second_name(&program, &built.join("atlas"));
    let (ended_well, seen, [said, complaint]) = look(&built.join("atlas"), &home, &[], "");
    assert!(ended_well && seen.as_ref() == Some(&its_own.0), "{said}{complaint}");
    std::fs::remove_dir_all(&checkout).expect("clean up");

    // What is wrong with a file: that it is not there, or what the gate says, at once or of one of its tiles.
    let file = std::fs::read(shipped_heights()).expect("the file that ships");
    let bad_begin = damaged(&file, 100, &home.join("bad begin"));
    let bad_tile = damaged(&file, file.len() - 1, &home.join("bad tile"));
    for (path, why) in [
        ("/no/such/file", "/no/such/file: "),
        (&bad_begin, "bad begin: "),
        (&bad_tile, "bad tile: "),
        (text(&shipped_file()), "something else than heights"),
        (text(&home), "a program alone: not a file"),
    ] {
        let (ended_well, seen, [_, complaint]) = look(&program, &home, &["--heights", path], "");
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{path}: {complaint}");
    }
    for bad in [&bad_begin, &bad_tile] {
        std::fs::copy(bad, &own).expect("a copy of the file");
        gives(&[], &none, "ground.heights: ");
    }
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// A GPU without memory for them, be it for the image or for what it is filled through, is an error if somebody named
/// their file. If they only come with the program, it is no reason not to show the globe.
#[test]
fn e2e_no_memory_for_the_relief_is_said() {
    let _gpu = gpu_lock();
    let home = folder("a program on a small GPU");
    let program = alone(&home);
    std::fs::copy(shipped_heights(), home.join("ground.heights")).expect("a copy of the file");
    let named = home.join("other ground");
    std::fs::write(&named, other_ground()).expect("write");
    let without = picture(BARE, Relief::shipped(), 0);
    // Memory is asked for twice before that: for the picture, and to read it.
    for no_memory in ["vkAllocateMemory 2 1 -2", "vkAllocateMemory 3 1 -1"] {
        let (ended_well, seen, [_, complaint]) = look(&program, &home, &["--heights", text(&named)], no_memory);
        assert!(!ended_well && seen.is_none() && complaint.contains("vkAllocateMemory"), "{complaint}");
        let (ended_well, seen, [said, complaint]) = look(&program, &home, &[], no_memory);
        assert!(ended_well && said.contains("relief off") && complaint.starts_with("no relief: vkAllocateMemory"), "{said}{complaint}");
        assert!(seen.as_ref() == Some(&without), "not the picture without them");
    }
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// Runs the program in a window with a script, and returns what it printed, and complained about. It is
/// told where its heights are, for what `cargo` builds does not have to be where the repository is.
fn fly(name: &str, heights: &Path, options: &[&str], script: &str, answers: &str) -> Option<(String, String)> {
    let mut atlas = atlas(&e2e::program(env!("CARGO_BIN_EXE_atlas")));
    atlas.arg("--heights").arg(heights);
    fly_with(atlas, name, options, script, answers)
}

fn fly_with(mut atlas: Command, name: &str, options: &[&str], script: &str, answers: &str) -> Option<(String, String)> {
    let path = e2e::source::artefacts("relief").join(format!("{name}.txt"));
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

/// Presses this key in a script.
fn press(key: char) -> String {
    format!("press {key}\nrelease {key}\n")
}

/// A script that does something and stores the next picture, again and again. And the files of the pictures.
fn captures<'a>(name: &str, before: impl Iterator<Item = &'a String>) -> (String, Vec<PathBuf>) {
    let file = |n: usize| e2e::source::artefacts("relief").join(format!("{name}_{n}.png"));
    before.enumerate().map(|(n, before)| (format!("{before}capture {}\n", file(n).display()), file(n))).unzip()
}

/// The picture in a file is this one.
fn shows(file: &Path, right: &[u8], what: &str) {
    let shown = std::fs::read(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    assert!(shown == right, "{}: not the picture {what}", file.display());
}

/// In a window they come with the first pictures, six tiles with each: finer from level to level, and all
/// alike in between. The key takes them away, and brings them back in the same way. Nothing of them is left on the
/// GPU then. Land may come and go in the middle of it.
#[test]
fn e2e_window_switches_the_relief() {
    let _gpu = gpu_lock();
    let (land, all) = (BARE.with(Features::LAND), RELIEF.with(Features::LAND));
    let frames = |count: u32| format!("frames {count}\n");
    let nothing = String::new;
    // What is done before a picture is stored, what is on then, and how many levels are there. Of the tiles 6, 30,
    // 126 and 510 make a level more, with the pictures 1, 5, 21 and 85.
    let steps = [
        (nothing(), all, 1),
        (frames(2), all, 1),
        (nothing(), all, 2),
        (frames(14), all, 2),
        (nothing(), all, 3),
        (frames(62), all, 3),
        (nothing(), all, 4),
        (frames(3) + "memory\n" + &press('j'), land, 0),
        (frames(3) + "memory\n" + &press('j'), all, 1),
        (press('c'), RELIEF, 1),
        (press('c'), all, 1),
        (frames(80), all, 3),
        (nothing(), all, 4),
        (frames(3) + "memory\n" + &press('c'), RELIEF, 4),
        (press('j'), BARE, 0),
        (press('c') + &press('j'), all, 1),
        // Before all of them are there.
        (press('j'), land, 0),
    ];
    let (script, shots) = captures("window", steps.iter().map(|(before, ..)| before));
    let (own, land_file) = (shipped_heights(), shipped_file());
    let options = ["--tier", "1", "--land", text(&land_file)];
    let Some((out, complaint)) = fly("window", &own, &options, &(script + "frames 3\nmemory\n"), "") else { return };
    assert!(complaint.is_empty(), "{complaint}");
    let mut expected: Vec<((Features, u8), Vec<u8>)> = Vec::new();
    for ((_, features, levels), shot) in steps.iter().zip(&shots) {
        let what = (*features, *levels);
        if expected.iter().all(|(one, _)| *one != what) {
            let new = picture(*features, Relief::shipped(), *levels);
            assert!(expected.iter().all(|(_, other)| *other != new), "{what:?}: a picture that proves nothing");
            expected.push((what, new));
        }
        shows(shot, &expected.iter().find(|(one, _)| *one == what).expect("it is there now").1, &format!("of {what:?}"));
    }

    // Bytes, allocations and objects, with all of them and without. What they take is the business of
    // `relief_life.rs`; here, that a key gives all of it back: the program that draws them, too.
    let memory = |out: &str| -> Vec<Vec<u64>> {
        let numbers = |line: &str| line.split_whitespace().filter_map(|word| word.parse().ok()).collect();
        out.lines().filter_map(|line| line.strip_prefix("memory: ")).map(numbers).collect()
    };
    let never = [&options[..], &["--no-relief"]].concat();
    let (script, _) = captures("never", [nothing()].iter());
    let without = memory(&fly("never", &own, &never, &(script + "frames 3\nmemory\n"), "").expect("windows").0).remove(0);
    let there = memory(&out);
    assert_eq!((there.len(), &there[1]), (4, &without), "{there:?}");
    // (In the end there are programs that draw the globe without land, besides.)
    assert_eq!(there[3][..2], without[..2], "{there:?}");
    // They are on show from the first picture on. So there is one program that draws the globe here, as without them, and
    // what is more is the image and what belongs to it. (That was 11 objects as long as a layout with nothing in it was one.)
    let more: Vec<u64> = there[0].iter().zip(&without).map(|(with, without)| with - without).collect();
    assert!((16_777_212..17 << 20).contains(&more[0]) && more[1..] == [1, 10], "{more:?} in {there:?}");
    // The key brings as much. (And there is a program for a globe without land, and the layout that it was made for: with a
    // table of the air there is one for each set of parts that a program reads.)
    assert_eq!(there[2], [there[0][0], there[0][1], there[0][2] + 2], "{there:?}");
}

/// Presses these keys, each one while the window is at rest.
fn pressed(keys: &[&str]) -> String {
    keys.iter().map(|key| format!("press {key} at rest\n")).collect()
}

/// Of each time that the window came to rest, had a key pressed, and came to rest again: how many pictures it took, and
/// how good the first and the last one were.
fn rests(out: &str) -> Vec<[u32; 3]> {
    let number = |line: &str, after: &str| -> Option<u32> {
        let rest = line.split(after).nth(1)?;
        rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
    };
    let lines = out.lines().filter(|line| line.starts_with("live: "));
    lines.map(|line| ["live: ", "first tier ", "last tier "].map(|after| number(line, after).expect("a number"))).collect()
}

/// With so many pictures all of them have come: six tiles with each, or fewer if the machine is so slow, or has so much
/// else to do, that these would take it longer than 2 ms, but one at least, and six with the first. And one or two
/// pictures more are those without them, before they come or after the key has taken them away.
///
/// (For a while there was one more: the best picture, which followed when nothing had moved for 0.3 seconds. Now that the air
/// comes out of a table that is the picture on show, and nobody draws it again.)
const ALL_HAVE_COME: RangeInclusive<u32> = 86..=507;

/// As long as there is more of them to come a window draws, as in flight, and then no more. What the key does is
/// seen at once.
#[test]
fn e2e_window_at_rest_has_all_of_the_relief() {
    let _gpu = gpu_lock();
    // (No tier is given: the program chooses. It begins with 2, and a picture at rest has 3. The first one is as in motion, for
    // it is there sooner. That of a rest would be the same, for out of a table the air is, and is not drawn: each time the
    // second picture is what the key does.)
    //
    // The last picture of tiles that the key has brought is as in motion, too, and as good as the program has found out by
    // then that it can be: 3 as a rule, and still 2 on a machine that is busy. It was 3 for certain as long as the best one
    // followed, and this went on asking for that until a whole check in which much else was going on.
    let Some((out, complaint)) = fly("rest", &shipped_heights(), &["--no-land"], &pressed(&["j", "j", "g", "j"]), "") else { return };
    assert!(complaint.is_empty(), "{complaint}");
    // All of them and then none; none and then all of them; and twice the one that is on show, and another.
    let [come, come_again, still @ ..] = &rests(&out)[..] else { panic!("{out}") };
    assert!([come, come_again].iter().all(|times| ALL_HAVE_COME.contains(&times[0])), "{out}");
    assert_eq!((&come[1..], come_again[1]), (&[2, 3][..], 2), "{out}");
    assert!([2, 3].contains(&come_again[2]), "{out}");
    assert_eq!(still, [[2, 2, 3]; 2], "{out}");
}

/// Switched on, but there was no memory for them at the start: the key brings them.
#[test]
fn e2e_window_at_rest_shows_relief_that_comes_late() {
    let _gpu = gpu_lock();
    let home = folder("a program with its heights");
    let program = alone(&home);
    std::fs::copy(shipped_heights(), home.join("ground.heights")).expect("a copy of the file");
    let flown = fly_with(atlas(&program), "rest_late", &["--no-land"], &pressed(&["j", "j"]), "vkAllocateMemory 0 1 -2");
    let Some((out, complaint)) = flown else { return };
    assert!(complaint.starts_with("no relief: vkAllocateMemory") && complaint.lines().count() == 1, "{complaint}");
    let [come, still] = rests(&out)[..] else { panic!("{out}") };
    // (The last one is 2 or 3 for the reason given above.)
    let all_come = ALL_HAVE_COME.contains(&come[0]) && come[1] == 2 && [2, 3].contains(&come[2]);
    assert!(all_come && still == [2, 2, 3], "begun without memory for them: {out}");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// There is no memory when the key asks for them: they stay away until it is pressed once more, the program says why, and
/// all else stays on show.
#[test]
fn e2e_window_goes_on_when_there_is_no_memory_for_the_relief() {
    let _gpu = gpu_lock();
    // Off, on, and on again. Memory is asked for twice for them, three times for the table of the air, once for the first
    // capture, and then for them again.
    let (script, shots) = captures("no_memory", [press('j'), press('j'), press('j')].iter());
    let flown = fly("no_memory", &shipped_heights(), &["--tier", "1", "--no-land"], &script, "vkAllocateMemory 6 1 -2");
    let Some((_, complaint)) = flown else { return };
    assert!(complaint.starts_with("light and shadow stay as they are: vkAllocateMemory") && complaint.lines().count() == 1, "{complaint}");
    let (without, with) = (picture(BARE, Relief::shipped(), 0), picture(RELIEF, Relief::shipped(), 1));
    for (shot, right) in shots.iter().zip([&without, &without, &with]) {
        shows(shot, right, "when there was no memory");
    }
}

/// Whatever is wrong with the file when the key asks for them, or later, when a tile has its turn that has gone bad: they
/// stay away, the program says why, and all else stays on show.
#[test]
fn e2e_window_goes_on_when_the_relief_cannot_come() {
    let _gpu = gpu_lock();
    let (without, with) = (picture(BARE, Relief::shipped(), 0), |levels| picture(RELIEF, Relief::shipped(), levels));
    // The program began without them, and the file that somebody named is not there. It asks for that every time.
    let options = ["--tier", "1", "--no-land", "--no-relief"];
    let (script, shots) = captures("no_file", [press('j'), press('j'), press('j')].iter());
    let Some((_, complaint)) = fly("no_file", Path::new("/no/such/file"), &options, &script, "") else { return };
    let complaints: Vec<&str> = complaint.lines().collect();
    let begins = "light and shadow stay as they are: /no/such/file: ";
    assert!(complaints.len() == 3 && complaints.iter().all(|one| one.starts_with(begins)), "{complaints:?}");
    shots.iter().for_each(|shot| shows(shot, &without, "without a file"));

    // The 101st tile is not what it should be. It would come with picture 17. (Nobody has looked at it before.)
    let file = std::fs::read(shipped_heights()).expect("the file that ships");
    let place = Heights::new(&file, file.len() as u64, 1 << 20).and_then(|heights| heights.range(tile(100))).expect("a tile").start;
    let bad = folder("a bad tile").join("ground.heights");
    damaged(&file, place as usize, &bad);
    let (script, shots) = captures("bad_tile", ["frames 15\n".into(), String::new(), press('j')].iter());
    let (out, complaint) = fly("bad_tile", &bad, &["--tier", "1", "--no-land"], &(script + "press g at rest\n"), "").expect("windows");
    let complaints: Vec<&str> = complaint.lines().collect();
    let begins = format!("no relief: {}: ", bad.display());
    assert!(complaints.len() == 2 && complaints.iter().all(|one| one.starts_with(&begins)), "{complaints:?}");
    for (shot, right) in shots.iter().zip([&with(2), &without, &with(1)]) {
        shows(shot, right, "around a tile that has gone bad");
    }
    // With the key they came once more. One picture was there with 6 tiles, 94 more came with six in each, or fewer,
    // until that one had its turn, and then a picture without them, and one without lines.
    let [[pictures, ..]] = rests(&out)[..] else { panic!("{out}") };
    assert!((94 / 6 + 2..=94 + 2).contains(&pictures), "{out}");
}
