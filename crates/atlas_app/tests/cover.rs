//! What covers the ground in the program: there if somebody names a file with it, and as if nobody had ever thought of it if not. What
//! it has to look like is drawn here by an engine that is given the same tiles.

#![forbid(unsafe_code)]

use atlas_assembler::{ClassMap, Sheet};
use atlas_camera::Camera;
use atlas_cover::{Choice, What};
use atlas_engine::{CoverSize, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_gate::{Cover, CoverWay, Covered};
use atlas_geo::{Geodetic, cover::WATER, sun::sun_direction_ecef};
use e2e::land::{World, shipped_file};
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
    let (file, named, shot) = (stripes(25), home.join("stripes"), home.join("shot.png"));
    std::fs::write(&named, &file).expect("write");
    let script = home.join("script.txt");
    std::fs::write(&script, format!("frames 60\ncapture {}\nframes 2\n", shot.display())).expect("write");
    let run = atlas(true).arg("--window").args(["--cover", text(&named)]).arg("--script").arg(&script).output().expect("start the program");
    let [said, complaint] = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert!(!run.status.success() && complaint.contains("windows are not supported on this platform yet"), "{said}{complaint}");
        return;
    }
    assert!(run.status.success() && e2e::watched(&said) && complaint.is_empty(), "{said}{complaint}");
    assert!(said.contains(NOTICE), "{said}");
    assert!(std::fs::read(&shot).expect("a picture") == picture(COVERED, Some(&file)), "another picture than with all of it");
    std::fs::remove_dir_all(&home).expect("clean up");
}
