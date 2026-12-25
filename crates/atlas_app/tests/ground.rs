//! The ground as a surface in the program (`--ground`): out of the file of heights that ships, or of one that somebody names. What it
//! has to look like is drawn here by an engine that is given the same file.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_gate::Heights;
use atlas_geo::cube::Tile;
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

/// The surface out of the last level of a file of heights.
fn surface(file: &[u8]) -> (Ground, Surface) {
    let heights = Heights::new(file, file.len() as u64, 1 << 20).expect("heights");
    let level = heights.levels() - 1;
    let (mut way, mut maker) = (heights.way(file), Maker::new(level));
    for n in 0..6u32 << (2 * level) {
        let (face, n) = ((n >> (2 * level)) as u8, n & ((1 << (2 * level)) - 1));
        let tile = Tile { level, face, x: n & ((1 << level) - 1), y: n >> level };
        maker.add(tile, way.to(tile).expect("a tile"));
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
    assert!(seen == Some(picture(&surface(&file))), "another picture");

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
