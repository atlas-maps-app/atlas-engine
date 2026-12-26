//! Buildings in the program: out of a file that somebody names, on and off by a key, and with the name of the map that they
//! are out of. What they have to look like is drawn here by an engine that is given the same file.

#![forbid(unsafe_code)]

use atlas_assembler::buildings::{Building, Id, Roof, Solid, write};
use atlas_camera::Camera;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::{Geodetic, Place, geodetic_to_ecef, moon::moon_ecef, planets::planets, sun::sun_direction_ecef};
use e2e::buildings::NOTICE;
use e2e::street::{Built, build, file_of, village};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Noon in June, on the coast of Norway.
const TIME: f64 = 1_719_054_000.0;
const HERE: [f64; 2] = [60.4, 5.3];
/// From 200 m to the south of the village, 60 m above the sea.
const PLACE: [(&str, f64); 6] =
    [("--lat", 60.3978), ("--lon", 5.3), ("--alt", 60.0), ("--heading", 0.0), ("--pitch", -12.0), ("--fov", 60.0)];
const SIZE: (u32, u32) = (160, 100);
/// What the program has switched on by itself, but for the land, the names, the stars, and light and shadow on the ground,
/// which there are none of in this picture.
const WITHOUT: Features = {
    let sky = Features::SUN.with(Features::MOON).with(Features::PLANETS);
    Features::ALL.with(Features::AIR_TABLE).with(sky).with(Features::DITHER)
};

fn atlas() -> Command {
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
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

/// The picture file that the program should write, with these buildings or with none.
fn picture(built: Option<&Built>) -> Vec<u8> {
    let [lat, lon, alt, heading, pitch, fov] = PLACE.map(|(_, value)| value);
    let at = Geodetic::from_degrees(lat, lon, alt);
    let camera = Camera::from_geodetic(at, heading.to_radians(), pitch.to_radians(), 0.0, fov.to_radians());
    let sun_dir = sun_direction_ecef(TIME);
    let view = View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 };
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    eng.set_depth(built.is_some()).expect("depth");
    eng.set_houses(built.map(|built| &built.meshes)).expect("buildings");
    let houses = built.map(|built| &built.houses);
    let scene = Scene { moon: Some(moon_ecef(TIME)), planets: &planets(TIME), houses, ..Scene::default() };
    let settings = Settings { features: WITHOUT.with(Features::BUILDINGS), tier: 1, output: OutputMode::SdrSrgb };
    let mut frame = Frame::new();
    build_frame_with(&mut frame, &view, &scene, &settings).expect("frame");
    eng.render(&frame).expect("offscreen");
    atlas_png::encode_rgb8(SIZE.0, SIZE.1, &decode_rgb8(eng.pixel_layout(), eng.pixels()).concat())
}

/// A folder of its own with nothing in it.
fn folder(name: &str) -> PathBuf {
    let folder = e2e::source::artefacts("buildings").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

fn written(home: &Path, name: &str, bytes: &[u8]) -> String {
    let path = home.join(name);
    std::fs::write(&path, bytes).expect("write");
    path.to_str().expect("a path of letters").to_string()
}

/// Has the program draw a picture into `home`. Whether it ended well, the picture, and what it said and complained about.
fn draw(home: &Path, options: &[&str], answers: &str) -> (bool, Option<Vec<u8>>, [String; 2]) {
    let out = home.join("picture.png");
    let _ = std::fs::remove_file(&out);
    let mut atlas = atlas();
    atlas.arg("--measure").args(options).arg("--out").arg(&out);
    if !answers.is_empty() {
        atlas.env("ATLAS_ANSWERS", answers);
    }
    let run = atlas.output().expect("start the program");
    let said = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    (run.status.success(), std::fs::read(&out).ok(), said)
}

/// None come with the program. A file that somebody names is shown, and its map is named. If something is wrong with it,
/// that is an error.
#[test]
fn e2e_buildings_come_out_of_a_file_that_somebody_names() {
    let _gpu = gpu_lock();
    let home = folder("a village");
    let map = village(Place::from_degrees(HERE[0], HERE[1]).expect("a place"), 3);
    let (file, there) = (file_of(&map), build(&map));
    let [with, without] = [Some(&there), None].map(picture);
    assert!(with != without);
    let named = written(&home, "village.houses", &file);
    let (ended_well, seen, [said, complaint]) = draw(&home, &["--buildings", &named], "");
    assert!(ended_well && complaint.is_empty() && said.contains(", buildings on, "), "{said}{complaint}");
    assert!(said.starts_with(&format!("buildings: {NOTICE}\n")), "{said}");
    assert!(seen == Some(with), "another picture");
    let (ended_well, seen, [said, complaint]) = draw(&home, &[], "");
    assert!(ended_well && complaint.is_empty() && said.contains(", buildings off, ") && !said.contains("buildings:"), "{said}{complaint}");
    assert!(seen == Some(without), "another picture without them");

    let mut flipped = file.clone();
    flipped[file.len() / 2] ^= 4;
    for (file, why) in [
        ("/no/such/file", "/no/such/file: "),
        (&written(&home, "damaged.houses", &flipped), "damaged.houses: "),
        (&written(&home, "none.houses", b"HOUSES? Not these."), "none.houses: "),
    ] {
        let (ended_well, seen, [_, complaint]) = draw(&home, &["--buildings", file], "");
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{file}: {complaint}");
    }
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// A file can be small and right, and still ask for more than anybody waits for: what goes round something is cut into
/// triangles in a time that grows with the square of its corners. So neither one building nor all of them may be more
/// than so much work, and what is more is refused before it is cut.
#[test]
fn e2e_buildings_that_keep_everybody_waiting_are_refused() {
    let home = folder("combs");
    // A comb with as many corners as there may be, and a roof with so many faces that go round all of it.
    let teeth = 2499;
    let tooth = |i: i16| [[4 * i + 4, 0], [4 * i + 2, 0], [4 * i + 2, 90], [4 * i, 90]];
    let corners: Vec<[i16; 2]> = [[0, -50], [4 * teeth, -50]].into_iter().chain((0..teeth).rev().flat_map(tooth)).collect();
    let n = corners.len() as u16;
    let comb = |faces: u16| {
        let ways = (0..faces).flat_map(|_| 0..n).collect();
        let roof = Roof { ways, ends: (1..=faces).map(|i| i * n).collect(), faces: (1..=faces).collect(), ..Roof::default() };
        Solid { corners: corners.clone(), ends: vec![n], bottom: 0, top: 100, guessed: false, roof }
    };
    let here = Place::from_degrees(HERE[0], HERE[1]).expect("a place");
    let tile = Tile::seen(to_unit(geodetic_to_ecef(here.geodetic(0.0))), 14).0;
    let file = |solids: Vec<Solid>| {
        let all = solids.into_iter().enumerate().map(|(i, solid)| Building { id: Id::Way(i as i64), solids: vec![solid] });
        write(&[(tile, all.collect())].into(), NOTICE).expect("a file").file
    };
    // One with six such faces, and six of them with flat roofs.
    for (name, solids, why) in [
        ("faces.houses", vec![comb(6)], "more to cut into triangles than anything has"),
        ("combs.houses", vec![comb(0); 6], "buildings with so many corners that it would take too long to show them"),
    ] {
        let file = file(solids);
        assert!(file.len() < 60_000, "{name}: {} bytes", file.len());
        let (ended_well, seen, [_, complaint]) = draw(&home, &["--buildings", &written(&home, name, &file)], "");
        assert!(!ended_well && seen.is_none() && complaint.contains(name) && complaint.contains(why), "{complaint}");
    }
    // One of them is let in.
    let _gpu = gpu_lock();
    let (ended_well, seen, [_, complaint]) = draw(&home, &["--buildings", &written(&home, "comb.houses", &file(vec![comb(0)]))], "");
    assert!(ended_well && seen.is_some(), "{complaint}");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// Whoever names a file wants to see what is in it. So it is an error if there is no memory for it.
#[test]
fn e2e_no_memory_for_the_buildings_is_said() {
    let _gpu = gpu_lock();
    let home = folder("no memory");
    let map = village(Place::from_degrees(HERE[0], HERE[1]).expect("a place"), 3);
    let named = written(&home, "village.houses", &file_of(&map));
    // Memory is asked for twice before that: for the picture, and to read it.
    let (ended_well, seen, [_, complaint]) = draw(&home, &["--buildings", &named], "vkAllocateMemory 2 1 -2");
    assert!(!ended_well && seen.is_none() && complaint.contains("vkAllocateMemory"), "{complaint}");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// The program gets ready for the buildings before it draws anything. If the GPU has no memory to enlarge a smaller world with, it
/// finds that out there: it says so once, and shows them in a world as large as the picture.
#[test]
fn e2e_window_shows_the_buildings_when_it_cannot_enlarge() {
    let _gpu = gpu_lock();
    let home = folder("not enlarged");
    let map = village(Place::from_degrees(HERE[0], HERE[1]).expect("a place"), 3);
    let (named, shot) = (written(&home, "village.houses", &file_of(&map)), home.join("seen.png"));
    let script = written(&home, "script.txt", format!("capture {}\n", shot.display()).as_bytes());
    let mut atlas = atlas();
    atlas.args(["--window", "--script", &script, "--buildings", &named, "--scale", "0.6"]).env("ATLAS_ANSWERS", "vkCreateSampler 0 1 -2");
    let run = atlas.output().expect("start the program");
    let [out, complaint] = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert!(!run.status.success() && complaint.contains("windows are not supported on this platform yet"), "{out}{complaint}");
        return;
    }
    assert!(run.status.success() && e2e::watched(&out), "{out}{complaint}");
    assert_eq!(complaint, "the world is not enlarged: the GPU could not make what it needs\n");
    assert!(std::fs::read(&shot).expect("a picture") == picture(Some(&build(&map))), "not the picture that should be on show");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// The key that switches them. What it takes away is gone from the GPU too, and comes back as it was. A file that has gone
/// meanwhile is no reason to end the program: it says so and goes on without them.
#[test]
fn e2e_window_switches_the_buildings() {
    let _gpu = gpu_lock();
    let home = folder("a window");
    let map = village(Place::from_degrees(HERE[0], HERE[1]).expect("a place"), 3);
    let named = written(&home, "village.houses", &file_of(&map));
    let [with, without] = [Some(&build(&map)), None].map(picture);
    let shots: Vec<PathBuf> = (0..3).map(|n| home.join(format!("{n}.png"))).collect();
    let look = |shot: &PathBuf| format!("capture {}\nframes 3\nmemory\n", shot.display());
    let script = [look(&shots[0]), format!("press z\nrelease z\n{}", look(&shots[1])), format!("press z\nrelease z\n{}", look(&shots[2]))];
    let fly = |options: &[&str], script: &str| {
        let script = written(&home, "script.txt", script.as_bytes());
        let run = atlas().args(["--window", "--script", &script]).args(options).output().expect("start the program");
        let [out, err] = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert!(!run.status.success() && err.contains("windows are not supported on this platform yet"), "{out}{err}");
            return None;
        }
        assert!(run.status.success() && e2e::watched(&out), "{out}{err}");
        Some((out, err))
    };
    let Some((out, complaint)) = fly(&["--buildings", &named], &script.concat()) else { return };
    assert!(complaint.is_empty(), "{complaint}");
    for (shot, right) in shots.iter().zip([&with, &without, &with]) {
        assert!(std::fs::read(shot).expect("a picture") == *right, "not the picture that should be on show: {}", shot.display());
    }
    // How many bytes there are on the GPU each time, in how many allocations, and how many objects.
    let numbers = |line: &str| -> Vec<u64> { line.split_whitespace().filter_map(|word| word.parse().ok()).collect() };
    let memory = |out: &str| -> Vec<Vec<u64>> { out.lines().filter_map(|line| line.strip_prefix("memory: ")).map(numbers).collect() };
    let there = memory(&out);
    assert!(there[0][0] > there[1][0] + 100_000, "they take no memory: {there:?}");
    // The second time there is one object more: the program that draws the globe where nothing stands stays, for the next time
    // that they are switched off.
    let again = vec![there[0][0], there[0][1], there[0][2] + 1];
    assert_eq!((there.len(), &there[2]), (3, &again), "{there:?}");

    let script = format!("press z\nrelease z\n{}", look(&shots[0]));
    let (out, complaint) = fly(&[], &script).expect("windows");
    let why = "the buildings stay as they are: none come with the program; --buildings FILE says where some are";
    assert!(complaint.trim_end() == why && std::fs::read(&shots[0]).expect("a picture") == without, "{complaint}");
    // Whoever switches them off has as much memory as somebody who never had any.
    assert_eq!(there[1][..2], memory(&out)[0][..2], "something of them is still there");
    std::fs::remove_dir_all(&home).expect("clean up");
}
