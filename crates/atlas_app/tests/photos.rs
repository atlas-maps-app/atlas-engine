//! Photos of the ground in the program: there if somebody names a file with them, and as if nobody had ever thought of them if not. What
//! they have to look like is drawn here by an engine that is given the same tiles.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_cover::{Choice, What};
use atlas_engine::{CoverSize, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_gate::{Heights, PhotoWay, Photos};
use atlas_geo::cover::Cells;
use atlas_geo::cube::Tile;
use atlas_geo::{Geodetic, sun::sun_direction_ecef};
use atlas_ground::{Ground, Maker, Surface};
use e2e::photos::{ABOUT, file as made};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A morning in October, not far above the mountains around the Matterhorn. So it matters for which tiles are read that these are no plain by the sea, and
/// with so few pixels one of them is larger than a cell of the photos.
const TIME: f64 = 1_791_628_200.0;
const PLACE: [(&str, f64); 6] =
    [("--lat", 45.95), ("--lon", 7.7), ("--alt", 6_000.0), ("--heading", 10.0), ("--pitch", -90.0), ("--fov", 60.0)];
const SIZE: (u32, u32) = (96, 60);

fn atlas() -> Command {
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    atlas.args(["--size", "96x60", "--tier", "1", "--no-names", "--no-stars", "--no-relief", "--no-aurora", "--no-moon", "--no-planets"]);
    atlas.args(["--time", &TIME.to_string(), "--exposure", "1"]).arg("--heights").arg(shipped());
    for (option, value) in PLACE {
        atlas.args([option, &value.to_string()]);
    }
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    atlas
}

fn shipped() -> PathBuf {
    e2e::source::root().join("assets/ground.heights")
}

fn surface() -> (Ground, Surface) {
    let file = std::fs::read(shipped()).expect("a file that ships");
    let heights = Heights::new(&file, file.len() as u64, 4 << 20).expect("heights");
    let (mut way, mut maker) = (heights.way(&file), Maker::new(3));
    heights.tiles(3).for_each(|tile| maker.add(tile, way.to(tile).expect("a tile")));
    maker.finish().expect("some ground")
}

/// The picture file that the program should write, with these photos, if there are any.
fn picture(file: Option<&[u8]>) -> Vec<u8> {
    let [lat, lon, alt, heading, pitch, fov] = PLACE.map(|(_, value)| value);
    let at = Geodetic::from_degrees(lat, lon, alt);
    let camera = Camera::from_geodetic(at, heading.to_radians(), pitch.to_radians(), 0.0, fov.to_radians());
    let view = View {
        camera,
        width: SIZE.0,
        height: SIZE.1,
        density: 1.0,
        sun_dir: sun_direction_ecef(TIME),
        sun_illuminance: SUN,
        exposure: 1.0,
    };
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let (ground, surface) = surface();
    if let Some(file) = file {
        eng.set_photos(Some(CoverSize { places: 112, at_once: 112 })).expect("room for photos");
        let photos = Photos::new(file, file.len() as u64).expect("a file");
        let mut way = PhotoWay::new(&photos, file);
        let (mut choice, mut brought) = (Choice::of_some_places(112, photos.levels()), 0);
        choice.lie_on(ground.highest_within(Some(photos.frame())));
        choice.look(&view);
        loop {
            choice.look_again();
            let Some(tile) = choice.missing().next() else { break };
            let what = way.to(tile).expect("a tile").map_or(What::Nothing, |there| {
                let quarters = there.quarters().iter().zip(0..).fold(0, |all, (is_there, i)| all | u8::from(*is_there) << i);
                What::Some { cells: there.cells().is_some_and(|cells| cells.is_some()), quarters }
            });
            if let Some(place) = choice.put(tile, what) {
                let mut cells = vec![0; 4 * Cells::BYTES];
                way.to(tile).unwrap().unwrap().cells().unwrap().write(1, &mut cells);
                eng.give_photo(place as u32, &cells).expect("room");
                brought += 1;
            }
        }
        assert!(brought > 5 && choice.coarser() == 0.0, "{brought} tiles");
        eng.tell_photos(choice.table()).expect("a table");
    }
    eng.set_ground(Some(&surface)).expect("a ground");
    let features = Features::ALL.with(Features::SUN).with(Features::DITHER).with(Features::GROUND).with(Features::PHOTOS);
    let mut frame = Frame::new();
    let scene = Scene { ground: Some(&ground), photos: eng.photos(), ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: OutputMode::SdrSrgb }).expect("a frame");
    assert!(!frame.pieces().is_empty() && frame.photos == file.is_some());
    eng.render(&frame).expect("a picture");
    let png = atlas_png::encode_rgb8(SIZE.0, SIZE.1, &decode_rgb8(eng.pixel_layout(), eng.pixels()).concat());
    // Whose photos these are is told inside the picture, too.
    if file.is_some() { atlas_png::with_copyright(png, ABOUT.notice) } else { png }
}

/// A folder of its own with nothing in it.
fn folder(name: &str) -> PathBuf {
    let folder = e2e::source::artefacts("photos").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a path of letters")
}

/// Whether it ended well, the picture, and what it said and complained about.
fn look(home: &Path, options: &[&str]) -> (bool, Option<Vec<u8>>, [String; 2]) {
    let out = home.join("picture.png");
    let _ = std::fs::remove_file(&out);
    let run = atlas().args(["--frames", "2", "--measure"]).args(options).arg("--out").arg(&out).output().expect("start the program");
    let said = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    (run.status.success(), std::fs::read(&out).ok(), said)
}

/// Without the option there is nothing of them. With it the program says what they are of, from when and whose, and draws what is in the file, all of
/// it with the first picture. A file that is wrong is an error, whatever is wrong with it.
#[test]
fn e2e_photos_have_their_option() {
    let _gpu = gpu_lock();
    let home = folder("option");
    let (file, other) = (made(700.0), made(1100.0));
    let [named, others] = [("photos", &file), ("others", &other)].map(|(name, file)| {
        std::fs::write(home.join(name), file).expect("write");
        home.join(name)
    });
    let without = picture(None);
    let [its_own, another] = [&file, &other].map(|file| picture(Some(file)));
    assert!(without != its_own && its_own != another);
    let says_so = "photos of the ground: Nowhere, summer of 2023, © whoever took them\n";
    for (options, right, is_on) in [
        (vec!["--ground"], &without, false),
        (vec!["--photos", text(&named)], &its_own, true),
        (vec!["--ground", "--photos", text(&others)], &another, true),
    ] {
        let (ended_well, seen, [said, complaint]) = look(&home, &options);
        assert!(ended_well && complaint.is_empty(), "{options:?}: {said}{complaint}");
        assert!(seen.as_ref() == Some(right), "{options:?}: another picture");
        assert_eq!((said.contains(says_so), said.contains("photos on")), (is_on, is_on), "{options:?}: {said}");
        assert!(said.contains(", last frame 0 bytes"), "{options:?}: {said}");
    }

    // One bit in each of these is another one: at the beginning, and in the first block that there is.
    let damaged = |name: &str, at: usize| {
        let mut file = file.clone();
        file[at] ^= 4;
        std::fs::write(home.join(name), file).expect("write");
        home.join(name)
    };
    let begin = damaged("bad begin", 9);
    let photos = Photos::new(&file, file.len() as u64).unwrap();
    let first = (0..6).find_map(|face| photos.place(Tile::whole(face), None).unwrap()).expect("a block").range().start as usize;
    let tile = damaged("bad tile", first + 6);
    for (path, why) in [
        ("/no/such/file", "/no/such/file: "),
        (text(&begin), "bad begin: "),
        (text(&tile), "bad tile: the tile "),
        (text(&shipped()), "ground.heights: "),
        (text(&home), "option: "),
    ] {
        let (ended_well, seen, [_, complaint]) = look(&home, &["--photos", path]);
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{path}: {complaint}");
    }
    // They lie on the ground's surface, and with that goes no land.
    let (ended_well, seen, [_, complaint]) = look(&home, &["--photos", text(&named), "--land", "any.land"]);
    assert!(!ended_well && seen.is_none() && complaint.contains("--ground has no land"), "{complaint}");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// In a window the tiles come one after the other, a few with each picture, and when it is at rest all of them are there: it shows
/// what a picture shows that has waited for them.
#[test]
fn e2e_window_gets_photos_of_the_ground() {
    let _gpu = gpu_lock();
    let home = folder("window");
    let (file, named, steps) = (made(700.0), home.join("photos"), home.join("script.txt"));
    let shots = ["first.png", "shot.png"].map(|name| home.join(name));
    std::fs::write(&named, &file).expect("write");
    // (Also a picture that is stored before any other was drawn has all of it, though one frame cannot take all along.)
    let script = format!("capture {}\nframes 60\ncapture {}\nframes 2\n", shots[0].display(), shots[1].display());
    std::fs::write(&steps, script).expect("write");
    let run = atlas().args(["--window", "--photos", text(&named), "--script"]).arg(&steps).output().expect("start the program");
    let [said, complaint] = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert!(!run.status.success() && complaint.contains("windows are not supported on this platform yet"), "{said}{complaint}");
        return;
    }
    assert!(run.status.success() && e2e::watched(&said) && complaint.is_empty(), "{said}{complaint}");
    assert!(said.contains(ABOUT.notice), "{said}");
    let right = picture(Some(&file));
    for shot in shots {
        assert!(std::fs::read(&shot).expect("a picture") == right, "{}: another picture than with all of it", shot.display());
    }
    std::fs::remove_dir_all(&home).expect("clean up");
}
