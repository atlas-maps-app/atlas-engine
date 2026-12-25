//! The ground as a surface in the program (`--ground`): out of the file of heights that ships, or of one that somebody names. What it
//! has to look like is drawn here by an engine that is given the same file.
#![forbid(unsafe_code)]

use atlas_assembler::{Cutout, heights_of_a_part};
use atlas_camera::Camera;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_gate::Heights;
use atlas_geo::{Geodetic, sun::sun_direction_ecef};
use atlas_ground::{Ground, Maker, Surface};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::Path;
use std::process::Command;

/// A morning in October, in front of the Himalaya.
const TIME: f64 = 1_792_809_300.0;
const PLACE: [(&str, f64); 6] =
    [("--lat", 27.3), ("--lon", 88.6), ("--alt", 12_000.0), ("--heading", 300.0), ("--pitch", -3.0), ("--fov", 40.0)];
const SIZE: (u32, u32) = (160, 100);

/// Has the program draw a picture. Whether it ended well, the picture, and what it said and complained about.
fn draw(home: &Path, options: &[&str]) -> (bool, Option<Vec<u8>>, [String; 2]) {
    let out = home.join("picture.png");
    let _ = std::fs::remove_file(&out);
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    atlas.args(["--size", "160x100", "--tier", "1", "--no-names", "--no-stars", "--no-relief", "--no-aurora", "--no-moon", "--no-planets"]);
    atlas.args(["--time", &TIME.to_string(), "--measure"]);
    for (option, value) in PLACE {
        atlas.args([option, &value.to_string()]);
    }
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    let run = atlas.args(options).arg("--out").arg(&out).output().expect("start the program");
    let said = [&run.stdout, &run.stderr].map(|text| String::from_utf8_lossy(text).to_string());
    (run.status.success(), std::fs::read(&out).ok(), said)
}

/// The surface out of the last level of a file of heights, and all of another one that has finer ones.
fn surface(file: &[u8], finer: Option<&[u8]>) -> (Ground, Surface) {
    let mut maker = Maker::new(3);
    let mut add = |file: &[u8], from: u8| {
        let heights = Heights::new(file, file.len() as u64, 4 << 20).expect("heights");
        let mut way = heights.way(file);
        for tile in (from..heights.levels()).flat_map(|level| heights.tiles(level)) {
            maker.add(tile, way.to(tile).expect("a tile"));
        }
    };
    add(file, 3);
    if let Some(finer) = finer {
        add(finer, 4);
    }
    maker.finish().expect("some ground")
}

/// The picture file that the program should write.
fn picture((ground, surface): &(Ground, Surface)) -> Vec<u8> {
    let [lat, lon, alt, heading, pitch, fov] = PLACE.map(|(_, value)| value);
    let at = Geodetic::from_degrees(lat, lon, alt);
    let camera = Camera::from_geodetic(at, heading.to_radians(), pitch.to_radians(), 0.0, fov.to_radians());
    let sun_dir = sun_direction_ecef(TIME);
    let view = View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 };
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    eng.set_ground(Some(surface)).expect("a ground");
    let features = Features::ALL.with(Features::SUN).with(Features::DITHER).with(Features::GROUND);
    let settings = Settings { features, tier: 1, output: OutputMode::SdrSrgb };
    let mut frame = Frame::new();
    build_frame_with(&mut frame, &view, &Scene { ground: Some(ground), ..Scene::default() }, &settings).expect("frame");
    assert!(!frame.pieces().is_empty());
    eng.render(&frame).expect("offscreen");
    atlas_png::encode_rgb8(SIZE.0, SIZE.1, &decode_rgb8(eng.pixel_layout(), eng.pixels()).concat())
}

#[test]
fn e2e_the_ground_has_a_surface_if_somebody_asks_for_it() {
    let _gpu = gpu_lock();
    let home = e2e::source::artefacts("ground");
    std::fs::create_dir_all(&home).expect("a folder");
    let ships = e2e::source::root().join("assets/ground.heights");
    let file = std::fs::read(&ships).expect("a file that ships");
    let ships = ships.to_str().expect("a path of letters");
    let (ended_well, seen, [said, complaint]) = draw(&home, &["--ground", "--heights", ships]);
    assert!(ended_well && complaint.is_empty(), "{said}{complaint}");
    assert!(said.contains(", land off, ") && said.contains(", ground on, buildings off, air table off, "), "{said}");
    assert!(seen == Some(picture(&surface(&file, None))), "another picture");

    // Nobody has it who does not ask, and from too far away there is none of it.
    let (ended_well, plain, [said, complaint]) = draw(&home, &["--no-land"]);
    assert!(ended_well && complaint.is_empty() && said.contains(", ground off, buildings off, air table on, "), "{said}{complaint}");
    assert!(plain != seen, "no mountains");
    let (ended_well, _, [said, complaint]) = draw(&home, &["--ground", "--heights", ships, "--alt", "2100000", "--pitch", "-90"]);
    assert!(ended_well && complaint.is_empty() && said.contains(", ground off, buildings off, air table on, "), "{said}{complaint}");

    // What it does not go with is said, and what is wrong with its file.
    let damaged = home.join("damaged.heights");
    std::fs::write(&damaged, &file[..file.len() / 2]).expect("write");
    let damaged = damaged.to_str().expect("a path of letters");
    for (options, why) in [
        (&["--ground", "--land", "any.land"][..], "--ground has no land"),
        (&["--ground", "--buildings", "any.houses"], "--ground has no land"),
        (&["--ground", "--heights", "/no/such/file"], "/no/such/file"),
        (&["--ground", "--heights", damaged], "damaged.heights"),
    ] {
        let (ended_well, seen, [_, complaint]) = draw(&home, options);
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{options:?}: {complaint}");
    }
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// Finer ground for a part of the Earth comes out of a file that somebody names, and whoever sees it is told whose it is: by the program,
/// and by the picture.
#[test]
fn e2e_finer_ground_comes_out_of_a_file_that_somebody_names() {
    let _gpu = gpu_lock();
    let home = e2e::source::artefacts("finer ground");
    std::fs::create_dir_all(&home).expect("a folder");
    let ships = e2e::source::root().join("assets/ground.heights");
    let file = std::fs::read(&ships).expect("a file that ships");
    let ships = ships.to_str().expect("a path of letters");
    // A degree and a half in front of the viewer, with peaks that are not there.
    let height = |i: usize| 4000.0 + 3000.0 * ((i % 91) as f32 * 0.35).sin() * ((i / 91) as f32 * 0.31).cos();
    let part = Cutout { first: [86.6, 28.9], per_degree: [60, 60], columns: 91, heights: (0..91 * 91).map(height).collect() };
    let notice = "© somebody who measured it";
    let (finer, _) = heights_of_a_part(&part, &mut |_| Ok(4000.0), [4, 6], 1.0, notice).expect("a part");
    let named = home.join("a part.heights");
    std::fs::write(&named, &finer).expect("write");
    let named = named.to_str().expect("a path of letters");

    let (ended_well, seen, [said, complaint]) = draw(&home, &["--finer", named, "--heights", ships]);
    assert!(ended_well && complaint.is_empty(), "{said}{complaint}");
    assert!(said.starts_with(&format!("ground: {notice}\n")) && said.contains(", ground on, "), "{said}");
    let with = picture(&surface(&file, Some(&finer)));
    assert!(with != picture(&surface(&file, None)), "nothing of it is in the picture");
    assert!(seen == Some(atlas_png::with_copyright(with, notice)), "another picture");

    for (options, why) in [
        (&["--ground", "--heights", named][..], "a part.heights: heights of a part of the Earth: --finer takes them"),
        (&["--heights", ships, "--finer", ships], "ground.heights: not the heights of a part of the Earth"),
        (&["--heights", ships, "--finer", "/no/such/file"], "/no/such/file"),
    ] {
        let (ended_well, seen, [_, complaint]) = draw(&home, options);
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{options:?}: {complaint}");
    }
    std::fs::remove_dir_all(&home).expect("clean up");
}
