//! What covers the ground in the program: there if somebody names a file with it, and as if nobody had ever thought of it if not. What
//! it has to look like is drawn here by an engine that is given the same tiles.

#![forbid(unsafe_code)]

use atlas_assembler::{ClassMap, Sheet};
use atlas_camera::Camera;
use atlas_cover::{Choice, What};
use atlas_engine::{CoverSize, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_gate::{Cover, CoverWay, Covered};
use atlas_geo::{Geodetic, Place, cover::WATER, sun::sun_direction_ecef};
use e2e::land::{World, shipped_file};
use e2e::street::{file_of, village};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::{Path, PathBuf};
use std::process::Command;

const SIZE: (u32, u32) = (320, 200);
/// 2023-11-15, late morning over Europe.
const TIME: f64 = 1_700_045_000.0;
const LAND: Features = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER).with(Features::LAND);
const COVERED: Features = LAND.with(Features::COVER);
const NOTICE: &str = "© whoever made this up";

/// A file of the whole Earth with three levels: stripes at a slant, and water in the far south.
fn stripes(wide: usize) -> Vec<u8> {
    let sheets: Vec<Sheet> = (0..72).map(|n| Sheet { place: [n % 12, n / 12] }).collect();
    let part = |sheet: usize, _: usize| {
        let [west, north] = sheets[sheet].place.map(|n| n as usize * 120);
        let class = |cell: usize| match (west + cell % 120, north + cell / 120) {
            (_, 600..) => WATER,
            (x, y) => 1 + ((x + 2 * y) / wide % 5) as u8,
        };
        Ok((0..120 * 120).map(class).collect())
    };
    let map = ClassMap { per_degree: 4, cells: 120, side: 120, sheets: &sheets, beyond: 0, part: &part, threads: 4 };
    atlas_assembler::cover(&map, 3, NOTICE).expect("a file").0
}

/// The program over Europe, with land and nothing on it, and without what shines in the sky.
fn atlas(land: bool) -> Command {
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    atlas.args(["--no-names", "--no-moon", "--no-planets", "--no-stars", "--no-relief"]);
    atlas.args(["--no-lakes", "--no-ice", "--no-rivers", "--no-borders"]);
    atlas.args(["--size", "320x200", "--time", &TIME.to_string(), "--exposure", "1", "--tier", "1"]);
    atlas.args(["--lat", "47", "--lon", "9", "--alt", "2500000", "--pitch", "-90"]);
    if land {
        atlas.arg("--land").arg(shipped_file());
    } else {
        atlas.arg("--no-land");
    }
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    atlas
}

/// The picture file that it should write, with what this file says about the ground, if there is one.
fn picture(features: Features, file: Option<&[u8]>) -> Vec<u8> {
    let camera = Camera::from_geodetic(Geodetic::from_degrees(47.0, 9.0, 2.5e6), 0.0, (-90f64).to_radians(), 0.0, 45f64.to_radians());
    let (width, height) = SIZE;
    let view = View { camera, width, height, density: 1.0, sun_dir: sun_direction_ecef(TIME), sun_illuminance: SUN, exposure: 1.0 };
    let mut eng = engine(width, height, OutputMode::SdrSrgb);
    if let Some(file) = file {
        eng.set_cover(Some(CoverSize { places: 112, at_once: 112 })).expect("room for cover");
        let cover = Cover::whole(file).expect("a file");
        let mut choice = Choice::new(112, cover.levels());
        choice.look(&view);
        loop {
            let Some(tile) = choice.missing().next() else { break };
            match CoverWay::new(&cover, file).to(tile).expect("a tile") {
                Covered::All(class) => assert_eq!(choice.put(tile, What::All(class)), None),
                Covered::Coarser(_) => assert_eq!(choice.put(tile, What::Nothing), None),
                Covered::Cells(cells) => {
                    let place = choice.put(tile, What::Cells).expect("a place");
                    eng.give_cover(place as u32, cells).expect("room");
                }
            }
        }
        eng.tell_cover(choice.table()).expect("a table");
    }
    let mut frame = Frame::new();
    let scene = Scene { land: World::given(&mut eng, features), cover: eng.cover(), ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: OutputMode::SdrSrgb }).expect("a frame");
    assert_eq!(frame.cover, file.is_some());
    eng.render(&frame).expect("a picture");
    let png = atlas_png::encode_rgb8(width, height, &decode_rgb8(eng.pixel_layout(), eng.pixels()).concat());
    // Whose data these are is told inside the picture, too.
    if file.is_some() { atlas_png::with_copyright(png, NOTICE) } else { png }
}

/// A folder of its own with nothing in it.
fn folder(name: &str) -> PathBuf {
    let folder = e2e::source::artefacts("cover").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a path of letters")
}

/// Whether it ended well, the picture, and what it said and complained about.
fn look(home: &Path, land: bool, options: &[&str]) -> (bool, Option<Vec<u8>>, [String; 2]) {
    let out = home.join("picture.png");
    let _ = std::fs::remove_file(&out);
    let run = atlas(land).args(["--frames", "2", "--measure"]).args(options).arg("--out").arg(&out).output().expect("start the program");
    let said = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    (run.status.success(), std::fs::read(&out).ok(), said)
}

/// Has the program do in a window what a script says. What it said, or `None` where there are no windows.
fn fly(home: &Path, options: &[&str], script: &str) -> Option<String> {
    let steps = home.join("script.txt");
    std::fs::write(&steps, script).expect("write");
    let run = atlas(true).arg("--window").args(options).arg("--script").arg(&steps).output().expect("start the program");
    let [said, complaint] = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert!(!run.status.success() && complaint.contains("windows are not supported on this platform yet"), "{said}{complaint}");
        return None;
    }
    assert!(run.status.success() && e2e::watched(&said) && complaint.is_empty(), "{said}{complaint}");
    Some(said)
}

/// Without the option there is nothing of it. With it the program says whose data these are, and draws what is in the file, all of it
/// with the first picture. A file that is wrong is an error, whatever is wrong with it.
#[test]
fn e2e_cover_has_its_option() {
    let _gpu = gpu_lock();
    let home = folder("option");
    let (file, other) = (stripes(25), stripes(40));
    let [named, others] = [("stripes", &file), ("others", &other)].map(|(name, file)| {
        std::fs::write(home.join(name), file).expect("write");
        home.join(name)
    });
    let without = picture(LAND, None);
    let [its_own, another] = [&file, &other].map(|file| picture(COVERED, Some(file)));
    assert!(without != its_own && its_own != another);
    let says_so = format!("what covers the ground: {NOTICE}\n");
    for (options, right, is_on) in
        [(vec![], &without, false), (vec!["--cover", text(&named)], &its_own, true), (vec!["--cover", text(&others)], &another, true)]
    {
        let (ended_well, seen, [said, complaint]) = look(&home, true, &options);
        assert!(ended_well && complaint.is_empty(), "{options:?}: {said}{complaint}");
        assert!(seen.as_ref() == Some(right), "{options:?}: another picture");
        assert_eq!((said.contains(&says_so), said.contains("cover on")), (is_on, is_on), "{options:?}: {said}");
        assert!(said.contains(", last frame 0 bytes"), "{options:?}: {said}");
    }
    // What is off is not even looked at: without land there is nothing that it could be on.
    let (ended_well, seen, [said, complaint]) = look(&home, false, &["--cover", "/no/such/file"]);
    assert!(ended_well && seen.is_some() && complaint.is_empty() && said.contains("cover off"), "{said}{complaint}");

    // One bit in each of these is another one: at the beginning, at the end, and in the first block that there is.
    let damaged = |name: &str, at: usize| {
        let mut file = file.clone();
        file[at] ^= 4;
        std::fs::write(home.join(name), file).expect("write");
        home.join(name)
    };
    let (begin, end) = (damaged("bad begin", 9), damaged("bad end", file.len() - 3));
    let mut first = None;
    let cover = Cover::whole(&file).unwrap();
    for face in 0..6 {
        if let Ok(Some(atlas_gate::Ground::Block(place))) = cover.ground(atlas_geo::cube::Tile::whole(face), None) {
            // (The picture is of the face at the north pole and the one at the Gulf of Guinea.)
            first = first.or((face == 0).then_some(place.range().start as usize));
        }
    }
    let tile = damaged("bad tile", first.expect("a block") + 20);
    for (path, why) in [
        ("/no/such/file", "/no/such/file: "),
        (text(&begin), "bad begin: "),
        (text(&end), "bad end: "),
        (text(&tile), "bad tile: the tile "),
        (text(&shipped_file()), "land.mosaic: "),
        (text(&home), "option: "),
    ] {
        let (ended_well, seen, [_, complaint]) = look(&home, true, &["--cover", path]);
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{path}: {complaint}");
    }
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// In a window the tiles come one after the other, a few with each picture, and when it is at rest all of them are there: it shows
/// what a picture shows that has waited for them.
#[test]
fn e2e_window_gets_what_covers_the_ground() {
    let _gpu = gpu_lock();
    let home = folder("window");
    let (file, named) = (stripes(25), home.join("stripes"));
    let shots = ["first.png", "shot.png"].map(|name| home.join(name));
    std::fs::write(&named, &file).expect("write");
    // (Also a picture that is stored before any other was drawn has all of it, though one frame cannot take all along.)
    let script = format!("capture {}\nframes 60\ncapture {}\nframes 2\n", shots[0].display(), shots[1].display());
    let Some(said) = fly(&home, &["--cover", text(&named)], &script) else { return };
    assert!(said.contains(NOTICE), "{said}");
    let right = picture(COVERED, Some(&file));
    for shot in shots {
        assert!(std::fs::read(&shot).expect("a picture") == right, "{}: another picture than with all of it", shot.display());
    }
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// Land goes while tiles are on their way to it. Nobody takes them then, and the window comes to rest all the same. With the land
/// all of it comes back.
#[test]
fn e2e_window_rests_without_the_land_that_is_covered() {
    let _gpu = gpu_lock();
    let home = folder("rest");
    let (file, named, shot) = (stripes(25), home.join("stripes"), home.join("shot.png"));
    std::fs::write(&named, &file).expect("write");
    // One picture, and more tiles than it could take are on their way. (A script goes on after a key at rest when nobody waits for
    // anything any more. So two of them: one that takes the graticule away while there is no land, and one that brings the land back.)
    let script = format!("frames 1\npress c\nrelease c\npress g at rest\npress c at rest\ncapture {}\n", shot.display());
    let Some(_) = fly(&home, &["--cover", text(&named)], &script) else { return };
    let right = picture(COVERED.without(Features::GRATICULE), Some(&file));
    assert!(std::fs::read(&shot).expect("a picture") == right, "another picture than with all of it");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// Buildings stand on covered ground: a window with both shows what a picture with both shows.
#[test]
fn e2e_window_has_buildings_on_covered_ground() {
    let _gpu = gpu_lock();
    let home = folder("buildings");
    let (named, houses, shot) = (home.join("stripes"), home.join("village"), home.join("shot.png"));
    std::fs::write(&named, stripes(25)).expect("write");
    std::fs::write(&houses, file_of(&village(Place::from_degrees(47.0, 9.0).expect("a place"), 3))).expect("write");
    let low = ["--alt", "600"];
    let both = [&["--cover", text(&named), "--buildings", text(&houses)][..], &low].concat();
    let script = format!("frames 1\ncapture {}\n", shot.display());
    let Some(_) = fly(&home, &both, &script) else { return };
    let [with_both, ground_alone, houses_alone] = [&both[..], &[&both[..2], &low].concat(), &both[2..]].map(|options| {
        let (ended_well, seen, [said, complaint]) = look(&home, true, options);
        assert!(ended_well && complaint.is_empty(), "{options:?}: {said}{complaint}");
        seen.expect("a picture")
    });
    assert!(with_both != ground_alone && with_both != houses_alone);
    assert!(std::fs::read(&shot).expect("a picture") == with_both, "another picture than without a window");
    std::fs::remove_dir_all(&home).expect("clean up");
}
