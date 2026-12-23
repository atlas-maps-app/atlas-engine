//! The options of the command line that switch the parts, seen in the picture
//! the program writes and in what it says about it.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{PixelLayout, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::{Geodetic, sun::sun_direction_ecef};
use e2e::land::{World, shipped_file};
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::Path;
use std::process::{Command, Output};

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
    let land = shipped_file();
    let named = ["--land", land.to_str().expect("a path of letters")];
    let run = start(Path::new(env!("CARGO_BIN_EXE_atlas")), place, &[&named, options].concat(), &path);
    let (out, err) = said(&run);
    assert!(run.status.success(), "{options:?}: the program failed\n{out}{err}");
    (std::fs::read(&path).expect("the picture"), out)
}

fn said(run: &Output) -> (String, String) {
    (String::from_utf8_lossy(&run.stdout).to_string(), String::from_utf8_lossy(&run.stderr).to_string())
}

/// Starts a program with these options, to write its picture into a file.
fn start(program: &Path, place: &Place, options: &[&str], path: &Path) -> Output {
    command(program, place, options, path).output().expect("start the program")
}

fn command(program: &Path, place: &Place, options: &[&str], path: &Path) -> Command {
    let mut atlas = Command::new(program);
    atlas.args(["--size", "160x100", "--measure", "--time", &place.time.to_string(), "--exposure", &place.exposure.to_string()]);
    atlas.args(["--lat", &place.lat.to_string(), "--lon", &place.lon.to_string(), "--alt", &place.alt.to_string()]);
    atlas.args(["--pitch", &place.pitch.to_string()]).args(options).arg("--out").arg(path);
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    atlas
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
    let scene = Scene { sky: Sky { kp, seconds: place.time }, land: World::given(&mut eng, features) };
    build_frame_with(&mut frame, &view, &scene, &settings).expect("frame");
    eng.render(&frame).expect("offscreen");
    (eng.pixel_layout(), eng.pixels().to_vec())
}

#[test]
fn e2e_every_part_has_its_switch_on_the_command_line() {
    let _gpu = gpu_lock();
    let usual = Features::ALL.with(Features::SUN).with(Features::DITHER).with(Features::LAND);
    let lit = usual.with(Features::AURORA);
    let cases: [(&Place, &[&str], Features, f32); 10] = [
        (&DAY, &[], usual, 3.0),
        (&DAY, &["--no-atmosphere"], usual.without(Features::ATMOSPHERE), 3.0),
        (&DAY, &["--no-graticule"], usual.without(Features::GRATICULE), 3.0),
        (&DAY, &["--no-dither"], usual.without(Features::DITHER), 3.0),
        (&DAY, &["--no-land"], usual.without(Features::LAND), 3.0),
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
            state("land", Features::LAND),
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
    let features = Features::ALL.with(Features::SUN).with(Features::DITHER).with(Features::LAND);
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

/// The land comes with the program, as a file next to it. Without that the
/// program draws a globe without land and says so. A file that somebody names is
/// taken instead; if there is something wrong with it, that is an error.
#[test]
fn e2e_the_land_comes_from_the_programs_own_file_or_the_one_that_is_named() {
    let _gpu = gpu_lock();
    let usual = Features::ALL.with(Features::SUN).with(Features::DITHER).with(Features::LAND);
    // A place of its own, where nothing else is.
    let home = e2e::source::artefacts("options_land").join("a program alone");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("a folder");
    let (program, out) = (home.join("atlas"), home.join("picture.png"));
    std::fs::copy(env!("CARGO_BIN_EXE_atlas"), &program).expect("a copy of the program");
    let shipped = std::fs::read(shipped_file()).expect("the land");

    let look = |program: &Path, options: &[&str]| {
        let _ = std::fs::remove_file(&out);
        let run = start(program, &DAY, options, &out);
        (run.status.success(), std::fs::read(&out).ok(), said(&run))
    };
    let (ended_well, seen, (said, complaint)) = look(&program, &[]);
    assert!(ended_well && said.contains("land off") && complaint.contains("no land: land.mosaic is not where"), "{said}{complaint}");
    assert!(seen == Some(picture(&DAY, usual.without(Features::LAND), 3.0)), "not the picture without land");

    std::fs::write(home.join("land.mosaic"), &shipped).expect("write");
    let (ended_well, seen, (said, complaint)) = look(&program, &[]);
    assert!(ended_well && said.contains("land on") && complaint.is_empty(), "{said}{complaint}");
    let (shown, with_its_own) = (seen.expect("a picture"), picture(&DAY, usual, 3.0));
    assert!(shown == with_its_own, "not the land next to the program");

    // One that `cargo` has just built finds it where the repository has it.
    let checkout = e2e::source::artefacts("options_land").join("a checkout");
    let _ = std::fs::remove_dir_all(&checkout);
    let (assets, built) = (checkout.join("assets"), checkout.join("target/release"));
    for folder in [&assets, &built] {
        std::fs::create_dir_all(folder).expect("a folder");
    }
    std::fs::write(assets.join("land.mosaic"), &shipped).expect("write");
    std::fs::copy(&program, built.join("atlas")).expect("a copy of the program");
    let (ended_well, seen, (said, complaint)) = look(&built.join("atlas"), &[]);
    assert!(ended_well && seen.as_ref() == Some(&with_its_own), "{said}{complaint}");

    // Another land, of the same Earth: seen from here no picture of the two is alike.
    let other = home.join("coarse.mosaic");
    std::fs::write(&other, atlas_assembler::write(&World::coarse().mosaic)).expect("write");
    let named = other.to_str().expect("a path of letters");
    let (ended_well, seen, (said, complaint)) = look(&program, &["--land", named]);
    assert!(ended_well && said.contains("land on") && complaint.is_empty(), "{said}{complaint}");
    let coarse = seen.expect("a picture");
    assert!(coarse != with_its_own, "the file that was named makes no difference");
    // With both, the one next to the program is the program's.
    std::fs::copy(&other, built.join("land.mosaic")).expect("a copy of the land");
    let (ended_well, seen, (said, complaint)) = look(&built.join("atlas"), &[]);
    assert!(ended_well && seen == Some(coarse), "{said}{complaint}");
    std::fs::remove_dir_all(&checkout).expect("clean up");

    // Not even looked at if land is off.
    let (ended_well, _, (said, complaint)) = look(&program, &["--no-land", "--land", "/no/such/file"]);
    assert!(ended_well && said.contains("land off") && complaint.is_empty(), "{said}{complaint}");

    // What is wrong with a file: that it is not there, or what the gate says.
    let damaged = |name: &str, bytes: &[u8]| {
        let path = home.join(name);
        std::fs::write(&path, bytes).expect("write");
        path.to_str().expect("a path of letters").to_string()
    };
    let mut flipped = shipped.clone();
    flipped[shipped.len() / 2] ^= 4;
    // A file that says it has twenty million corners, which would take 80 MB: nobody reserves
    // that. And one that is larger than any the program reads, though there is nothing in it.
    let greedy = [&b"MOSAIC\0\x01\x07"[..], &6u32.to_le_bytes(), &1u32.to_le_bytes(), &20_000_000u32.to_le_bytes()].concat();
    let huge = home.join("huge");
    std::fs::File::create(&huge).and_then(|file| file.set_len((64 << 20) + 1)).expect("a file with nothing in it");
    let wrong = [
        (damaged("greedy", &greedy), "greedy: larger than allowed"),
        (huge.to_str().expect("a path of letters").to_string(), "huge: too large"),
        // What is no file may never end, or never begin.
        ("/dev/null".to_string(), "/dev/null: not a file"),
        (home.to_str().expect("a path of letters").to_string(), "a program alone: not a file"),
        ("/no/such/file".to_string(), "/no/such/file"),
        (damaged("empty", &[]), "empty: "),
        (damaged("cut", &shipped[..shipped.len() - 1]), "cut: "),
        (damaged("flipped", &flipped), "flipped: "),
        (damaged("something else", b"MOSAIC? Not this one."), "something else than a mosaic"),
    ];
    for (path, why) in &wrong {
        let (ended_well, seen, (_, complaint)) = look(&program, &["--land", path]);
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{path}: {complaint}");
    }
    // Its name cannot command the terminal that it is shown in, nor make its line read as
    // another by turning the direction of writing around. What is written from right to left
    // by itself stays as it is.
    for (name, shown) in [
        ("/no/such/\u{1b}[2J\nfile", "/no/such/\u{fffd}[2J\u{fffd}file"),
        ("/no/such/\u{202e}cisom.dnal", "/no/such/\u{fffd}cisom.dnal"),
        ("/no/such/\u{2066}a\u{2069}\u{200f}\u{61c}", "/no/such/\u{fffd}a\u{fffd}\u{fffd}\u{fffd}"),
        ("/no/such/\u{5d0}\u{5e8}\u{5e5}", "/no/such/\u{5d0}\u{5e8}\u{5e5}"),
    ] {
        let (ended_well, _, (_, complaint)) = look(&program, &["--land", name]);
        assert!(!ended_well && complaint.starts_with(&format!("error: {shown}: ")), "{complaint:?}");
    }
    // The same in the program's own place is no reason not to show the globe.
    std::fs::write(home.join("land.mosaic"), &flipped).expect("write");
    let (ended_well, seen, (said, complaint)) = look(&program, &[]);
    assert!(ended_well && said.contains("land off") && complaint.contains("no land: "), "{said}{complaint}");
    assert!(seen == Some(picture(&DAY, usual.without(Features::LAND), 3.0)), "not the picture without land");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// The GPU has no memory for the corners. It is the same as with anything else that is wrong:
/// an error for a land that somebody named, and a globe without land for the program's own.
#[test]
fn e2e_no_memory_for_the_land_is_said() {
    let _gpu = gpu_lock();
    let place = e2e::source::artefacts("options_land_memory");
    let (program, out) = (place.join("atlas"), place.join("picture.png"));
    std::fs::copy(env!("CARGO_BIN_EXE_atlas"), &program).expect("a copy of the program");
    std::fs::copy(shipped_file(), place.join("land.mosaic")).expect("a copy of the land");
    // Without a window memory is asked for twice before that: for the picture, and to read it.
    let look = |options: &[&str]| {
        let _ = std::fs::remove_file(&out);
        let run = command(&program, &DAY, options, &out).env("ATLAS_ANSWERS", "vkAllocateMemory 2 1 -2").output().expect("start");
        (run.status.success(), std::fs::read(&out).ok(), said(&run))
    };
    let file = shipped_file();
    let (ended_well, seen, (said, complaint)) = look(&["--land", file.to_str().expect("a path of letters")]);
    assert!(!ended_well && seen.is_none() && complaint.contains("vkAllocateMemory"), "{said}{complaint}");
    let (ended_well, seen, (said, complaint)) = look(&[]);
    assert!(ended_well && said.contains("land off") && complaint.contains("no land: vkAllocateMemory"), "{said}{complaint}");
    let bare = Features::ALL.with(Features::SUN).with(Features::DITHER);
    assert!(seen == Some(picture(&DAY, bare, 3.0)), "not the picture without land");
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
