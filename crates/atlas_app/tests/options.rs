//! The options of the command line that switch the parts, seen in the picture
//! the program writes and in what it says about it.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{PixelLayout, Settings, build_frame_under};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::{Geodetic, sun::sun_direction_ecef};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::process::Command;

const SIZE: (u32, u32) = (160, 100);

/// A place to look from, as options and as numbers.
struct Place {
    time: f64,
    lat: f64,
    lon: f64,
    alt: f64,
    pitch: f64,
    exposure: f32,
}

/// Africa by day, from high above.
const DAY: Place = Place { time: 1_700_045_000.0, lat: 20.0, lon: 10.0, alt: 12_000_000.0, pitch: -90.0, exposure: 1.0 };
/// South of Africa on the same day, looking up at the sun.
const SUNNY: Place = Place { lat: -60.0, lon: 15.0, alt: 1000.0, pitch: 45.0, ..DAY };
/// Northern Norway at midnight, looking up.
const NIGHT: Place = Place { time: 1_700_000_000.0, lat: 69.6, lon: 19.0, alt: 400.0, pitch: 25.0, exposure: 1.0e6 };

/// The picture file the program writes with these options, and what it prints.
fn run(place: &Place, options: &[&str]) -> (Vec<u8>, String) {
    let path = e2e::source::artefacts("options").join("picture.png");
    let mut atlas = Command::new(env!("CARGO_BIN_EXE_atlas"));
    atlas.args(["--size", "160x100", "--measure", "--time", &place.time.to_string(), "--exposure", &place.exposure.to_string()]);
    atlas.args(["--lat", &place.lat.to_string(), "--lon", &place.lon.to_string(), "--alt", &place.alt.to_string()]);
    atlas.args(["--pitch", &place.pitch.to_string()]).args(options).arg("--out").arg(&path);
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    let run = atlas.output().expect("start the program");
    let (out, err) = (String::from_utf8_lossy(&run.stdout).to_string(), String::from_utf8_lossy(&run.stderr).to_string());
    assert!(run.status.success(), "{options:?}: the program failed\n{out}{err}");
    (std::fs::read(&path).expect("the picture"), out)
}

/// The picture file it should write.
fn picture(place: &Place, features: Features, kp: f32) -> Vec<u8> {
    let (layout, pixels) = rendered(place, features, kp, OutputMode::SdrSrgb);
    atlas_png::encode_rgb8(SIZE.0, SIZE.1, &decode_rgb8(layout, &pixels).concat())
}

/// What the engine makes of the same view.
fn rendered(place: &Place, features: Features, kp: f32, output: OutputMode) -> (PixelLayout, Vec<u8>) {
    let at = Geodetic::from_degrees(place.lat, place.lon, place.alt);
    let camera = Camera::from_geodetic(at, 0.0, place.pitch.to_radians(), 0.0, 45.0f64.to_radians());
    let sun_dir = sun_direction_ecef(place.time);
    let view = View { camera, width: SIZE.0, height: SIZE.1, sun_dir, sun_illuminance: SUN, exposure: place.exposure };
    let mut eng = engine(SIZE.0, SIZE.1, output);
    let mut frame = Frame::new();
    let settings = Settings { features, tier: 2, output };
    build_frame_under(&mut frame, &view, &Sky { kp, seconds: place.time }, &settings).expect("frame");
    eng.render(&frame).expect("offscreen");
    (eng.pixel_layout(), eng.pixels().to_vec())
}

#[test]
fn e2e_every_part_has_its_switch_on_the_command_line() {
    let _gpu = gpu_lock();
    let usual = Features::ALL.with(Features::SUN).with(Features::DITHER);
    let lit = usual.with(Features::AURORA);
    let cases: [(&Place, &[&str], Features, f32); 9] = [
        (&DAY, &[], usual, 3.0),
        (&DAY, &["--no-atmosphere"], usual.without(Features::ATMOSPHERE), 3.0),
        (&DAY, &["--no-graticule"], usual.without(Features::GRATICULE), 3.0),
        (&DAY, &["--no-dither"], usual.without(Features::DITHER), 3.0),
        (&SUNNY, &[], usual, 3.0),
        (&SUNNY, &["--no-sun"], usual.without(Features::SUN), 3.0),
        (&NIGHT, &["--aurora", "6"], lit, 6.0),
        (&NIGHT, &["--aurora", "2.5"], lit, 2.5),
        // The one that switches off wins, wherever it stands.
        (&NIGHT, &["--no-aurora", "--aurora", "6"], usual, 6.0),
    ];
    let mut pictures = Vec::new();
    for (place, options, features, kp) in cases {
        let (written, said) = run(place, options);
        assert!(written == picture(place, features, kp), "{options:?}: not the picture of {features:?}");
        let state = |name: &str, part| format!("{name} {}", if features.contains(part) { "on" } else { "off" });
        let parts = [
            state("atmosphere", Features::ATMOSPHERE),
            state("graticule", Features::GRATICULE),
            state("aurora", Features::AURORA),
            state("sun", Features::SUN),
            state("dithering", Features::DITHER),
        ];
        assert!(said.contains(&parts.join(", ")), "{options:?}: {parts:?} expected in\n{said}");
        assert!(!pictures.contains(&written), "{options:?} changes nothing: a case that proves nothing");
        pictures.push(written);
    }
}

/// Ten bits per channel go into a file of 16, dithered in steps of ten bits. A
/// file that says nothing about its colours is sRGB, and HDR10 says what it is.
#[test]
fn e2e_ten_bits_are_written_as_sixteen() {
    let _gpu = gpu_lock();
    let features = Features::ALL.with(Features::SUN).with(Features::DITHER);
    for (option, output) in [("sdr10", OutputMode::SdrSrgb10), ("hdr10", OutputMode::Hdr10Pq)] {
        let (written, said) = run(&DAY, &["--output", option]);
        assert!(said.contains(&format!("160x100 {option}, tier 2")), "{said}");
        let (layout, pixels) = rendered(&DAY, features, 3.0, output);
        assert_eq!(layout, PixelLayout::Rgb10A2);
        let codes: Vec<u16> = pixels
            .chunks_exact(4)
            .flat_map(|p| {
                let word = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                // Ten bits and the first six of them again: 1023 is 65535.
                [0, 10, 20].map(|at| word >> at & 1023).map(|v| (v << 6 | v >> 4) as u16)
            })
            .collect();
        let expected = if output == OutputMode::SdrSrgb10 {
            atlas_png::encode_rgb16(SIZE.0, SIZE.1, &codes)
        } else {
            atlas_png::encode_rgb16_pq(SIZE.0, SIZE.1, &codes)
        };
        assert!(written == expected, "--output {option}: another file");
    }
}

/// Numbers that are none, and numbers that make no sense: the program says so
/// at once. (With an exposure of NaN a window used to draw for ever.)
#[test]
fn e2e_numbers_that_make_no_sense_are_refused() {
    let refused = |option: &str, value: &str| {
        let run = Command::new(env!("CARGO_BIN_EXE_atlas")).args([option, value]).output().expect("start the program");
        let err = String::from_utf8_lossy(&run.stderr).to_string();
        assert!(!run.status.success() && err.contains(option), "{option} {value}: {err}");
    };
    let numbers = ["--lat", "--lon", "--alt", "--heading", "--pitch", "--roll", "--fov", "--time", "--exposure", "--aurora"];
    for option in numbers {
        for value in ["nan", "NaN", "inf", "-inf", "1e999", "1e40", "x", ""] {
            refused(option, value);
        }
    }
    let ends = [
        ("--lat", "90.1"),
        ("--pitch", "-90.1"),
        ("--fov", "0.9"),
        ("--fov", "171"),
        ("--exposure", "0"),
        ("--exposure", "-1"),
        ("--aurora", "9.1"),
        ("--aurora", "-0.1"),
        ("--size", "0x5"),
        ("--size", "16385x5"),
    ];
    for (option, value) in ends {
        refused(option, value);
    }
}
