//! The options of the command line that switch the parts, seen in the picture
//! the program writes and in what it says about it.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{PixelLayout, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::{Geodetic, moon::moon_ecef, planets::planets, sun::sun_direction_ecef};
use e2e::land::{World, shipped_file, shipped_files};
use e2e::lines::{shipped_line_files, shipped_strokes, some_roads};
use e2e::names::shipped_name_files;
use e2e::shim::{STRANGER, Shim, build};
use e2e::sky::shipped_star_file;
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::path::Path;
use std::process::{Command, Output};
use std::time::Instant;

const SIZE: (u32, u32) = (160, 100);

/// A place to look from, as options and as numbers.
struct Place {
    time: f64,
    lat: f64,
    lon: f64,
    alt: f64,
    pitch: f64,
    exposure: f32,
    /// How many degrees of the view the picture is high. (45, unless an option says so.)
    lens: f64,
}

/// Africa by day, from high above.
const DAY: Place = Place { time: 1_700_045_000.0, lat: 20.0, lon: 10.0, alt: 12_000_000.0, pitch: -90.0, exposure: 1.0, lens: 45.0 };
/// South of Africa on the same day, looking up at the sun.
const SUNNY: Place = Place { lat: -60.0, lon: 15.0, alt: 1000.0, pitch: 45.0, ..DAY };
/// Northern Norway at midnight, looking up.
const NIGHT: Place = Place { time: 1_700_000_000.0, lat: 69.6, lon: 19.0, alt: 400.0, pitch: 25.0, exposure: 1.0e6, lens: 45.0 };
/// The same with a longer lens. (Through the other a pixel of so small a picture is too wide for an image of northern lights.)
const CLOSER: Place = Place { lens: 30.0, ..NIGHT };

/// Baffin Island and Greenland on an afternoon in June: land, lakes and ice.
const NORTH: Place = Place { time: 1_719_000_000.0, lat: 66.0, lon: -72.0, alt: 3_000_000.0, pitch: -90.0, exposure: 1.0, lens: 45.0 };

/// Europe from the north of Africa to Norway: rivers and borders.
const EUROPE: Place = Place { lat: 48.0, lon: 12.0, alt: 3_000_000.0, ..DAY };

/// The picture file the program writes with these options, and what it prints.
fn run(place: &Place, options: &[&str]) -> (Vec<u8>, String) {
    let path = e2e::source::artefacts("options").join("picture.png");
    let land = shipped_file();
    let named = ["--land", land.to_str().expect("a path of letters")];
    let run = start(&e2e::program(env!("CARGO_BIN_EXE_atlas")), place, &[&named, options].concat(), &path);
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
    // All that is tested here lies under the names, which the program shows by itself since there are
    // some. They came later, and `names.rs` has what is to be said of their switch and their files. So it is
    // with stars, and `stars.rs`, and with light and shadow on the ground, and `relief.rs`.
    atlas.args(["--no-names", "--no-stars", "--no-relief"]);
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
    drawn(place, features, kp, output, 1.0)
}

/// The same on a screen of any density.
fn drawn(place: &Place, features: Features, kp: f32, output: OutputMode, density: f32) -> (PixelLayout, Vec<u8>) {
    enlarged(place, features, kp, output, (density, 1.0))
}

/// The same with the world drawn at any scale.
fn enlarged(place: &Place, features: Features, kp: f32, output: OutputMode, (density, scale): (f32, f32)) -> (PixelLayout, Vec<u8>) {
    let at = Geodetic::from_degrees(place.lat, place.lon, place.alt);
    let camera = Camera::from_geodetic(at, 0.0, place.pitch.to_radians(), 0.0, place.lens.to_radians());
    let sun_dir = sun_direction_ecef(place.time);
    let view = View { camera, width: SIZE.0, height: SIZE.1, density, sun_dir, sun_illuminance: SUN, exposure: place.exposure };
    let mut eng = engine(SIZE.0, SIZE.1, output);
    let mut frame = Frame::new();
    frame.scale = scale;
    let settings = Settings { features, tier: 2, output };
    let (sky, land) = (Sky { kp, seconds: place.time }, World::given(&mut eng, features));
    let moon = Some(moon_ecef(place.time));
    let scene = Scene { sky, land, moon, planets: &planets(place.time), ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &settings).expect("frame");
    eng.render(&frame).expect("offscreen");
    (eng.pixel_layout(), eng.pixels().to_vec())
}

/// What it says of programs for the GPU: how many had to be made, how long that took, and how long the
/// longest picture did. Here it is one, for the first picture, and the others are so small that they take
/// next to no time.
#[test]
fn e2e_measuring_says_what_programs_cost() {
    let _gpu = gpu_lock();
    let since = Instant::now();
    let (_, said) = run(&DAY, &["--no-land", "--no-atmosphere", "--tier", "0", "--size", "32x20", "--frames", "5"]);
    let whole = since.elapsed().as_nanos() as u64;
    let numbers = |what: &str| -> Vec<u64> {
        let line = said.lines().find_map(|line| line.strip_prefix(what)).unwrap_or_else(|| panic!("no {what:?} in {said}"));
        line.split([' ', ',']).filter_map(|word| word.parse().ok()).collect()
    };
    let [programs, making, longest] = numbers("programs made ")[..] else { panic!("{said}") };
    assert_eq!((programs, numbers("pipelines built ")), (1, vec![1, 0]));
    let median = numbers("frame interval ")[0];
    assert!(0 < making && making.max(median) <= longest && longest <= whole, "{making} and {median} ns of {longest}, in {whole}");
}

#[test]
fn e2e_every_part_has_its_switch_on_the_command_line() {
    let _gpu = gpu_lock();
    let usual = Features::ALL
        .with(Features::AIR_TABLE)
        .with(Features::AURORA_IMAGE)
        .with(Features::SUN)
        .with(Features::MOON)
        .with(Features::PLANETS)
        .with(Features::DITHER)
        .with(Features::LAND);
    let lit = usual.with(Features::AURORA);
    let cases: [(&Place, &[&str], Features, f32); 14] = [
        (&DAY, &[], usual, 3.0),
        (&DAY, &["--no-atmosphere"], usual.without(Features::ATMOSPHERE), 3.0),
        (&DAY, &["--no-air-table"], usual.without(Features::AIR_TABLE), 3.0),
        (&DAY, &["--no-graticule"], usual.without(Features::GRATICULE), 3.0),
        (&DAY, &["--no-dither"], usual.without(Features::DITHER), 3.0),
        (&DAY, &["--no-land"], usual.without(Features::LAND), 3.0),
        (&SUNNY, &[], usual, 3.0),
        (&SUNNY, &["--no-sun"], usual.without(Features::SUN), 3.0),
        (&NIGHT, &["--aurora", "6"], lit, 6.0),
        (&NIGHT, &["--aurora", "2.5"], lit, 2.5),
        // Air and northern lights have a switch each for where they come from.
        (&CLOSER, &["--fov", "30", "--aurora", "6"], lit, 6.0),
        (&CLOSER, &["--fov", "30", "--aurora", "6", "--no-aurora-image"], lit.without(Features::AURORA_IMAGE), 6.0),
        (&CLOSER, &["--fov", "30", "--aurora", "6", "--no-air-table"], lit.without(Features::AIR_TABLE), 6.0),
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
        // (Without air there is no table of it.)
        let table = state("air table", Features::ATMOSPHERE.with(Features::AIR_TABLE));
        assert!(said.contains(&table), "{options:?}: {table} expected in\n{said}");
        // (And without northern lights no image of them.)
        let image = state("aurora image", Features::AURORA.with(Features::AURORA_IMAGE));
        assert!(said.contains(&image), "{options:?}: {image} expected in\n{said}");
        assert!(!pictures.contains(&written), "{options:?} changes nothing: a case that proves nothing");
        pictures.push(written);
    }
}

/// Ten bits per channel go into a file of 16, dithered in steps of ten bits. A
/// file that says nothing about its colours is sRGB, and HDR10 says what it is.
#[test]
fn e2e_ten_bits_are_written_as_sixteen() {
    let _gpu = gpu_lock();
    let features = Features::ALL
        .with(Features::AIR_TABLE)
        .with(Features::SUN)
        .with(Features::MOON)
        .with(Features::PLANETS)
        .with(Features::DITHER)
        .with(Features::LAND);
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
    let usual = Features::ALL
        .with(Features::AIR_TABLE)
        .with(Features::SUN)
        .with(Features::MOON)
        .with(Features::PLANETS)
        .with(Features::DITHER)
        .with(Features::LAND);
    // A place of its own, where nothing else is.
    let home = e2e::source::artefacts("options_land").join("a program alone");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("a folder");
    let (program, out) = (home.join("atlas"), home.join("picture.png"));
    e2e::second_name(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program);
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
    e2e::second_name(&program, &built.join("atlas"));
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

/// What is on the land has its switches and its files, as the land has. Lakes and ice that come
/// with the program are for the land that does; on a land that somebody names is what they name.
#[test]
fn e2e_lakes_and_ice_have_their_switches_and_their_files() {
    let _gpu = gpu_lock();
    let home = e2e::source::artefacts("options_ground").join("a program alone");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("a folder");
    let (program, out) = (home.join("atlas"), home.join("picture.png"));
    e2e::second_name(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program);
    let files = shipped_files().map(|file| file.to_str().expect("a path of letters").to_string());
    let [land, lakes, ice] = files.each_ref().map(String::as_str);
    let own = |name: &str| home.join(format!("{name}.mosaic"));
    for (name, file) in [("land", land), ("lakes", lakes), ("ice", ice)] {
        std::fs::copy(file, own(name)).expect("a copy of the file");
    }
    let look = |options: &[&str]| {
        let _ = std::fs::remove_file(&out);
        let run = start(&program, &NORTH, options, &out);
        (run.status.success(), std::fs::read(&out).ok(), said(&run))
    };
    let bare = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER);
    let only_land = bare.with(Features::LAND);
    let (with_lakes, with_ice) = (only_land.with(Features::LAKES), only_land.with(Features::ICE));
    let all = with_lakes.with(Features::ICE);
    let sets = [bare, only_land, with_lakes, with_ice, all].map(|features| (features, picture(&NORTH, features, 3.0)));
    for (n, (features, one)) in sets.iter().enumerate() {
        assert!(sets[..n].iter().all(|(_, other)| other != one), "{features:?}: a set that proves nothing");
    }
    // That the options give the picture of these features, and what the program says to it.
    let gives = |options: &[&str], features: Features, complains: &str| {
        let (ended_well, seen, (said, complaint)) = look(options);
        let state = |name: &str, part| format!("{name} {}", if features.contains(part) { "on" } else { "off" });
        let parts = [("land", Features::LAND), ("lakes", Features::LAKES), ("ice", Features::ICE)].map(|(name, part)| state(name, part));
        assert!(ended_well && said.contains(&parts.join(", ")), "{options:?}: {parts:?} expected in\n{said}{complaint}");
        let expected = sets.iter().find(|(set, _)| *set == features).expect("one of the sets");
        assert!(seen.as_ref() == Some(&expected.1), "{options:?}: not the picture of {features:?}");
        assert!(complaint.contains(complains) && complaint.is_empty() == complains.is_empty(), "{options:?}: {complaint}");
    };
    gives(&[], all, "");
    gives(&["--no-lakes"], with_ice, "");
    gives(&["--no-ice"], with_lakes, "");
    gives(&["--no-lakes", "--no-ice"], only_land, "");
    gives(&["--no-land"], bare, "");
    gives(&["--land", land], only_land, "");
    gives(&["--land", land, "--lakes", lakes], with_lakes, "");
    gives(&["--ice", ice, "--land", land], with_ice, "");
    gives(&["--ice", ice], all, "");
    // What is off is not even looked at.
    gives(&["--no-ice", "--ice", "/no/such/file"], with_lakes, "");
    gives(&["--no-land", "--lakes", "/no/such/file"], bare, "");

    // Something wrong with a file that somebody names is an error.
    let other_levels = home.join("five levels");
    std::fs::write(&other_levels, atlas_assembler::write(&World::without_sea(5).mosaic)).expect("write");
    let mut damaged = std::fs::read(lakes).expect("the lakes");
    let middle = damaged.len() / 2;
    damaged[middle] ^= 4;
    std::fs::write(own("damaged"), &damaged).expect("write");
    for (options, why) in [
        (["--lakes", "/no/such/file"], "/no/such/file"),
        (["--ice", own("damaged").to_str().expect("a path of letters")], "damaged.mosaic: "),
        (["--ice", other_levels.to_str().expect("a path of letters")], "do not have the same levels"),
    ] {
        let (ended_well, seen, (_, complaint)) = look(&options);
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{options:?}: {complaint}");
    }
    // The same in the program's own place takes away what is in the file, and nothing else.
    std::fs::write(own("lakes"), &damaged).expect("write");
    gives(&[], with_ice, "no lakes: ");
    gives(&["--no-lakes"], with_ice, "");
    // So does one that does not go with the land.
    std::fs::copy(&other_levels, own("lakes")).expect("a copy of the file");
    gives(&[], with_ice, "no lakes: ");
    std::fs::remove_file(own("lakes")).expect("take the lakes away");
    gives(&[], with_ice, "");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// Rivers and borders have theirs just so: on the program's own land there are its own, on one that
/// somebody names there is what they name.
#[test]
fn e2e_rivers_and_borders_have_their_switches_and_their_files() {
    let _gpu = gpu_lock();
    let home = e2e::source::artefacts("options_lines").join("a program alone");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("a folder");
    let (program, out) = (home.join("atlas"), home.join("picture.png"));
    e2e::second_name(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program);
    let files: Vec<_> = shipped_files().into_iter().chain(shipped_line_files()).collect();
    for file in &files {
        std::fs::copy(file, home.join(file.file_name().expect("a name"))).expect("a copy of the file");
    }
    let names: Vec<&str> = files.iter().map(|file| file.to_str().expect("a path of letters")).collect();
    let [land, lakes, _, rivers, borders] = names[..] else { panic!("{names:?}") };
    let look = |options: &[&str]| {
        let _ = std::fs::remove_file(&out);
        let run = start(&program, &EUROPE, options, &out);
        (run.status.success(), std::fs::read(&out).ok(), said(&run))
    };
    let bare = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER);
    let only_land = bare.with(Features::LAND);
    let ground = only_land.with(Features::LAKES).with(Features::ICE);
    let (with_rivers, with_borders) = (ground.with(Features::RIVERS), ground.with(Features::BORDERS));
    let all = with_rivers.with(Features::BORDERS);
    let land_and_lines = only_land.with(Features::RIVERS).with(Features::BORDERS);
    let sets = [bare, only_land, only_land.with(Features::RIVERS), land_and_lines, ground, with_rivers, with_borders, all]
        .map(|features| (features, picture(&EUROPE, features, 3.0)));
    for (n, (features, one)) in sets.iter().enumerate() {
        assert!(sets[..n].iter().all(|(_, other)| other != one), "{features:?}: a set that proves nothing");
    }
    // That the options give the picture of these features, and what the program says to it.
    let gives = |options: &[&str], features: Features, complains: &str| {
        let (ended_well, seen, (said, complaint)) = look(options);
        let parts = [("ice", Features::ICE), ("rivers", Features::RIVERS), ("borders", Features::BORDERS)];
        let parts = parts.map(|(name, part)| format!("{name} {}", if features.contains(part) { "on" } else { "off" }));
        assert!(ended_well && said.contains(&parts.join(", ")), "{options:?}: {parts:?} expected in\n{said}{complaint}");
        let expected = sets.iter().find(|(set, _)| *set == features).expect("one of the sets");
        assert!(seen.as_ref() == Some(&expected.1), "{options:?}: not the picture of {features:?}");
        assert!(complaint.contains(complains) && complaint.is_empty() == complains.is_empty(), "{options:?}: {complaint}");
    };
    gives(&[], all, "");
    gives(&["--no-rivers"], with_borders, "");
    gives(&["--no-borders"], with_rivers, "");
    gives(&["--no-rivers", "--no-borders"], ground, "");
    gives(&["--no-land"], bare, "");
    gives(&["--land", land], only_land, "");
    gives(&["--land", land, "--rivers", rivers], only_land.with(Features::RIVERS), "");
    gives(&["--borders", borders, "--land", land, "--rivers", rivers], land_and_lines, "");
    gives(&["--borders", borders], all, "");
    // What is off is not even looked at.
    gives(&["--no-rivers", "--rivers", "/no/such/file"], with_borders, "");
    gives(&["--no-land", "--borders", "/no/such/file"], bare, "");

    // Something wrong with a file that somebody names is an error. Areas are no lines, and lines no
    // areas.
    let own = |name: &str| home.join(name);
    let mut damaged = std::fs::read(rivers).expect("the rivers");
    let middle = damaged.len() / 2;
    damaged[middle] ^= 4;
    std::fs::write(own("damaged"), &damaged).expect("write");
    let mut one = atlas_geo::strokes::Builder::new(2, atlas_geo::strokes::Size { pieces: 6, strokes: 0, corners: 0 }).expect("room");
    (0..6).for_each(|_| one.end_piece(false).expect("a piece"));
    std::fs::write(own("two levels"), atlas_assembler::write_strokes(&one.finish().expect("strokes"))).expect("write");
    // The gate has nothing against a line that is only seen from afar. But nobody can draw that.
    let levels = shipped_strokes()[0].levels();
    let mut one = atlas_geo::strokes::Builder::new(levels, atlas_geo::strokes::Size { pieces: 6, strokes: 1, corners: 2 }).expect("room");
    one.corner([100, 100]).and_then(|()| one.corner([3000, 2000])).and_then(|()| one.end_stroke(0)).expect("a line");
    (0..6).for_each(|_| one.end_piece(false).expect("a piece"));
    std::fs::write(own("far"), atlas_assembler::write_strokes(&one.finish().expect("strokes"))).expect("write");
    // One that says it has 17 million corners, for which 64 MiB are not enough. (Whether that is true
    // is not looked at any more, nor is memory taken for them.)
    let mut large = std::fs::read(own("far")).expect("a file");
    large[17..21].copy_from_slice(&17_000_000u32.to_le_bytes());
    std::fs::write(own("large"), large).expect("write");
    // And one with so many that there is room for them, but not for what ships as well.
    let size = atlas_geo::strokes::Size { pieces: 10, strokes: 1, corners: 5_350_000 };
    let mut one = atlas_geo::strokes::Builder::new(levels, size).expect("room");
    (0..size.corners).for_each(|i| one.corner([(i % 2) as u16, 0]).expect("a corner"));
    one.end_stroke(0).and_then(|()| one.end_piece(true)).expect("a line");
    (1..10).for_each(|_| one.end_piece(false).expect("a piece"));
    std::fs::write(own("vast"), atlas_assembler::write_strokes(&one.finish().expect("strokes"))).expect("write");
    let (two_levels, far, vast) = (own("two levels"), own("far"), own("vast"));
    let [damaged_file, two_levels_file, far_file, large_file, vast_file] =
        [own("damaged"), two_levels.clone(), far.clone(), own("large"), vast.clone()]
            .map(|path| path.to_str().expect("a path of letters").to_string());
    for (options, why) in [
        (["--rivers", "/no/such/file"], "/no/such/file"),
        (["--borders", &damaged_file], "damaged: "),
        (["--rivers", &two_levels_file], "do not have the same levels"),
        (["--rivers", &far_file], "far: lines that nobody can see any closer"),
        (["--borders", &far_file], "far: lines that nobody can see any closer"),
        (["--rivers", &large_file], "large: larger than allowed"),
        (["--borders", &large_file], "large: larger than allowed"),
        (["--rivers", &vast_file], "vast: too many corners"),
        (["--borders", &vast_file], "vast: too many corners"),
        (["--rivers", lakes], "something else than strokes"),
        (["--lakes", rivers], "something else than a mosaic"),
    ] {
        let (ended_well, seen, (_, complaint)) = look(&options);
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{options:?}: {complaint}");
    }
    // The same in the program's own place takes away what is in the file, and nothing else.
    std::fs::write(own("rivers.strokes"), &damaged).expect("write");
    gives(&[], with_borders, "no rivers: ");
    gives(&["--no-rivers"], with_borders, "");
    std::fs::copy(&two_levels, own("rivers.strokes")).expect("a copy of the file");
    gives(&[], with_borders, "no rivers: ");
    std::fs::copy(&far, own("rivers.strokes")).expect("a copy of the file");
    gives(&[], with_borders, "rivers.strokes: lines that nobody can see any closer");
    std::fs::copy(&far, own("borders.strokes")).expect("a copy of the file");
    gives(&[], ground, "no rivers: ");
    gives(&["--no-rivers"], ground, "no borders: ");
    std::fs::copy(borders, own("borders.strokes")).expect("a copy of the file");
    // (These were left out as well, and their file got the blame, for they come after the rivers.)
    std::fs::copy(&vast, own("rivers.strokes")).expect("a copy of the file");
    gives(&[], with_borders, "rivers.strokes: too many corners");
    std::fs::remove_file(own("rivers.strokes")).expect("take the rivers away");
    gives(&[], with_borders, "");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// The Alps from the height at which roads are seen.
const ALPS: Place = Place { lat: 48.0, lon: 12.0, alt: 600_000.0, ..DAY };

/// No roads come with the program. Whoever names a file sees them on the land that does, in the picture that the
/// engine makes of them, and says with a switch that they do not want to.
#[test]
fn e2e_roads_have_their_switch_and_their_file() {
    let _gpu = gpu_lock();
    let home = e2e::source::artefacts("options_roads").join("a program alone");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("a folder");
    let (program, out) = (home.join("atlas"), home.join("picture.png"));
    std::fs::copy(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program).expect("a copy of the program");
    for file in shipped_files().into_iter().chain(shipped_line_files()) {
        std::fs::copy(&file, home.join(file.file_name().expect("a name"))).expect("a copy of the file");
    }
    let written = |name: &str, strokes: &atlas_geo::strokes::Strokes| {
        std::fs::write(home.join(name), atlas_assembler::write_strokes(strokes)).expect("write");
        home.join(name).to_str().expect("a path of letters").to_string()
    };
    let roads = written("some roads", &some_roads());
    let look = |options: &[&str]| {
        let _ = std::fs::remove_file(&out);
        let run = start(&program, &ALPS, options, &out);
        (run.status.success(), std::fs::read(&out).ok(), said(&run))
    };
    let all = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER).with(Features::LAND);
    let all = all.with(Features::LAKES).with(Features::ICE).with(Features::RIVERS).with(Features::BORDERS);
    let pictures = [all, all.with(Features::ROADS)].map(|features| picture(&ALPS, features, 3.0));
    assert!(pictures[0] != pictures[1], "roads that nobody sees");
    let gives = |options: &[&str], roads: bool, complains: &str| {
        let (ended_well, seen, (said, complaint)) = look(options);
        let line = said.lines().find(|line| line.starts_with("frame ")).unwrap_or_default();
        assert!(ended_well && line.ends_with(if roads { ", roads on" } else { ", roads off" }), "{options:?}: {line}\n{complaint}");
        assert!(seen.as_ref() == Some(&pictures[usize::from(roads)]), "{options:?}: another picture");
        assert!(complaint.contains(complains) && complaint.is_empty() == complains.is_empty(), "{options:?}: {complaint}");
    };
    gives(&[], false, "");
    gives(&["--roads", &roads], true, "");
    gives(&["--no-roads"], false, "");
    // What is off is not even looked at.
    gives(&["--no-roads", "--roads", "/no/such/file"], false, "");
    // Beside the program they are found as all else is. Then nobody asked for them, and one that is not in
    // order takes nothing else away.
    std::fs::copy(&roads, home.join("roads.strokes")).expect("a copy of the file");
    gives(&[], true, "");
    gives(&["--no-roads"], false, "");
    // The gate has nothing against dashes, but no road has any.
    let borders = shipped_line_files()[1].to_str().expect("a path of letters").to_string();
    std::fs::copy(&borders, home.join("roads.strokes")).expect("a copy of the file");
    gives(&[], false, "roads.strokes: roads that are dashes");
    std::fs::remove_file(home.join("roads.strokes")).expect("take the roads away");
    let lakes = shipped_files()[1].to_str().expect("a path of letters").to_string();
    for (file, why) in [("/no/such/file", "/no/such/file"), (&borders, "roads that are dashes"), (&lakes, "something else than strokes")] {
        let (ended_well, seen, (_, complaint)) = look(&["--roads", file]);
        assert!(!ended_well && seen.is_none() && complaint.contains(why), "{file}: {complaint}");
    }
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// Where a screen has several small pixels in place of one, lines are as many times as wide, and
/// nothing else is another.
#[test]
fn e2e_lines_are_as_wide_as_a_screen_is_dense() {
    let _gpu = gpu_lock();
    let files = shipped_line_files().map(|file| file.to_str().expect("a path of letters").to_string());
    let ground = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER).with(Features::LAND);
    let lines = ground.with(Features::RIVERS).with(Features::BORDERS);
    let mut pictures = Vec::new();
    for (density, option) in [(1.0, None), (1.0, Some("1")), (2.6, Some("2.6")), (8.0, Some("8"))] {
        let mut options = vec!["--rivers", &files[0], "--borders", &files[1]];
        options.extend(option.iter().flat_map(|density| ["--density", density]));
        let (written, _) = run(&EUROPE, &options);
        let (layout, pixels) = drawn(&EUROPE, lines, 3.0, OutputMode::SdrSrgb, density);
        let expected = atlas_png::encode_rgb8(SIZE.0, SIZE.1, &decode_rgb8(layout, &pixels).concat());
        assert!(written == expected, "{options:?}: not the picture at density {density}");
        pictures.push(written);
    }
    assert!(pictures[0] == pictures[1] && pictures[1] != pictures[2] && pictures[2] != pictures[3]);
    // Without lines it says nothing.
    assert!(run(&EUROPE, &["--density", "3"]).0 == picture(&EUROPE, ground, 3.0));
}

/// The world is drawn as much smaller as somebody says, and as large as the picture where nobody does, or where a window would choose.
/// What it costs says how large it was.
#[test]
fn e2e_the_world_is_drawn_at_the_scale_given() {
    let _gpu = gpu_lock();
    let ground = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER).with(Features::LAND);
    let mut pictures = Vec::new();
    let given = [(1.0, None), (1.0, Some("auto")), (1.0, Some("1")), (0.9, Some("0.95")), (0.7, Some("0.7")), (0.5, Some("0.5"))];
    for (scale, option) in given {
        let mut options = vec!["--measure"];
        options.extend(option.iter().flat_map(|scale| ["--scale", scale]));
        let (written, said) = run(&EUROPE, &options);
        let (layout, pixels) = enlarged(&EUROPE, ground, 3.0, OutputMode::SdrSrgb, (1.0, scale));
        let expected = atlas_png::encode_rgb8(SIZE.0, SIZE.1, &decode_rgb8(layout, &pixels).concat());
        assert!(written == expected, "{options:?}: not the picture at scale {scale}");
        let line = atlas_frame::scale::world([SIZE.0, SIZE.1], scale).map(|[w, h]| format!("world            {w}x{h}, enlarged"));
        assert_eq!(said.lines().find(|line| line.starts_with("world ")), line.as_deref(), "{options:?}: {said}");
        pictures.push(written);
    }
    assert!(pictures[0] == pictures[1] && pictures[1] == pictures[2] && (3..6).all(|n| pictures[n] != pictures[n - 1]));
}

/// The GPU has no memory for a smaller world. It is drawn as large as the picture then, and the program says why.
#[test]
fn e2e_a_world_that_cannot_be_enlarged_is_said() {
    let _gpu = gpu_lock();
    let (program, out) = (e2e::program(env!("CARGO_BIN_EXE_atlas")), e2e::source::artefacts("options_scale").join("picture.png"));
    let right = picture(&DAY, Features::ALL.with(Features::SUN).with(Features::DITHER), 3.0);
    let _ = std::fs::remove_file(&out);
    // Memory is asked for twice before that: for the picture, and to read it.
    let options = ["--no-land", "--no-air-table", "--scale", "0.6", "--frames", "2"];
    let run = command(&program, &DAY, &options, &out).env("ATLAS_ANSWERS", "vkAllocateMemory 2 1 -2").output().expect("start");
    let (said, complaint) = said(&run);
    assert!(run.status.success() && !said.contains("enlarged"), "{said}{complaint}");
    assert_eq!(complaint, "the world is not enlarged: the GPU could not make what it needs\n");
    assert!(std::fs::read(&out).ok().as_ref() == Some(&right), "not the picture as large as it is");
}

/// The GPU has no memory for the corners. It is the same as with anything else that is wrong:
/// an error for a land that somebody named, and a globe without land for the program's own.
#[test]
fn e2e_no_memory_for_the_land_is_said() {
    let _gpu = gpu_lock();
    let home = e2e::source::artefacts("options_land_memory").join("a program alone");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("a folder");
    let (program, out) = (home.join("atlas"), home.join("picture.png"));
    e2e::second_name(e2e::program(env!("CARGO_BIN_EXE_atlas")), &program);
    std::fs::copy(shipped_file(), home.join("land.mosaic")).expect("a copy of the land");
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
    let bare = Features::ALL.with(Features::AIR_TABLE).with(Features::SUN).with(Features::DITHER);
    assert!(seen == Some(picture(&DAY, bare, 3.0)), "not the picture without land");
    std::fs::remove_dir_all(&home).expect("clean up");
}

/// Nor has it any for the table that the air comes out of, or its driver cannot make some other thing that such a table
/// takes. Every pixel goes through the air itself then, and the program says why.
#[test]
fn e2e_a_table_of_the_air_that_cannot_be_made_is_said() {
    let _gpu = gpu_lock();
    let (program, out) = (e2e::program(env!("CARGO_BIN_EXE_atlas")), e2e::source::artefacts("options_air").join("picture.png"));
    let marched = Features::ALL.with(Features::SUN).with(Features::DITHER);
    let right = picture(&DAY, marched, 3.0);
    // Memory is asked for twice before that: for the picture, and to read it. And there is the pass that the picture has.
    for answer in ["vkAllocateMemory 2 1 -2", "vkCreateRenderPass 1 1 -13"] {
        let _ = std::fs::remove_file(&out);
        let run = command(&program, &DAY, &["--no-land"], &out).env("ATLAS_ANSWERS", answer).output().expect("start");
        let (said, complaint) = said(&run);
        assert!(run.status.success() && said.contains("air table off"), "{said}{complaint}");
        let words: Vec<&str> = answer.split(' ').collect();
        // (Until 2026-12-25 it spoke of the table alone. But the image of northern lights comes and goes with it.)
        let expected = format!("no table of the air and no image of northern lights: {} failed with VkResult {}\n", words[0], words[3]);
        assert_eq!(complaint, expected);
        assert!(std::fs::read(&out).ok().as_ref() == Some(&right), "not the picture without a table");
    }
}

/// PowerVR's GPUs draw northern lights wrongly that every pixel works out (docs/DRIVERS.md). So theirs come out of an image
/// from so far away, too, that they are sharper without one, and other makers' GPUs do without. And where nothing of that
/// kind can be made there are none, while the others go on without it.
#[test]
fn e2e_powervr_has_northern_lights_out_of_an_image_or_none() {
    /// All of the Earth, at midnight in northern Norway.
    const AFAR: Place = Place { alt: 1.2e7, pitch: -90.0, ..NIGHT };
    const KP: f32 = 6.0;
    let _gpu = gpu_lock();
    let (program, out) = (e2e::program(env!("CARGO_BIN_EXE_atlas")), e2e::source::artefacts("options_maker").join("picture.png"));
    let dark = Features::ALL.with(Features::SUN).with(Features::MOON).with(Features::PLANETS).with(Features::DITHER);
    let lit = dark.with(Features::AURORA);
    let images = Features::AIR_TABLE.with(Features::AURORA_IMAGE);
    let cases = [
        ("5045", false, lit.with(images)),
        ("4112", false, lit.with(images).with(Features::AURORA_IMAGE_ALWAYS)),
        ("5045", true, lit),
        ("4112", true, dark),
    ];
    let mut pictures = Vec::new();
    for (vendor, is_refused, features) in cases {
        let _ = std::fs::remove_file(&out);
        let mut atlas = command(&program, &AFAR, &["--no-land", "--aurora", &KP.to_string()], &out);
        atlas.env("ATLAS_VENDOR", vendor);
        if is_refused {
            atlas.env("ATLAS_ANSWERS", "vkCreateRenderPass 1 1 -13");
        }
        let run = atlas.output().expect("start");
        let ((said, complaint), what) = (said(&run), format!("maker {vendor}, refused: {is_refused}"));
        assert!(run.status.success(), "{what}: {said}{complaint}");
        // (Until 2026-12-25 it spoke of the table alone, and nobody heard where the lights were.)
        let without = "no table of the air and no image of northern lights: vkCreateRenderPass failed with VkResult -13\n";
        let gone = "no northern lights: this GPU draws them wrongly without that image\n";
        let expected = [if is_refused { without } else { "" }, if is_refused && vendor == "4112" { gone } else { "" }].concat();
        assert_eq!(complaint, expected, "{what}");
        for (name, part) in [("aurora", Features::AURORA), ("air table", Features::AIR_TABLE), ("aurora image", Features::AURORA_IMAGE)] {
            let state = format!(", {name} {}", if features.contains(part) { "on" } else { "off" });
            assert!(said.contains(&state), "{what}: {state:?} expected in\n{said}");
        }
        let written = std::fs::read(&out).expect("the picture");
        assert!(written == picture(&AFAR, features, KP), "{what}: not the picture of {features:?}");
        assert!(!pictures.contains(&written), "{what}: a case that proves nothing");
        pictures.push(written);
    }
}

/// Numbers that are none, and numbers that make no sense: the program says so
/// at once. (With an exposure of NaN a window used to draw for ever.)
#[test]
fn e2e_numbers_that_make_no_sense_are_refused() {
    let refused = |option: &str, value: &str| {
        // (It is asked for something that it would do else, and the first line has to name the option: the help
        // that follows names all.)
        let words = [option, value, "--measure"];
        let run = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas"))).args(words).output().expect("start the program");
        let err = String::from_utf8_lossy(&run.stderr).to_string();
        assert!(!run.status.success() && err.lines().next().is_some_and(|line| line.contains(option)), "{option} {value}: {err}");
    };
    let numbers =
        ["--lat", "--lon", "--alt", "--heading", "--pitch", "--roll", "--fov", "--time", "--exposure", "--aurora", "--density", "--scale"];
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
        ("--density", "0.9"),
        ("--density", "8.1"),
        ("--scale", "Auto"),
        ("--scale", "0.49"),
        ("--scale", "1.01"),
        ("--size", "0x5"),
        ("--size", "16385x5"),
        ("--tier", "4"),
        ("--tier", "9"),
        ("--tier", "-1"),
    ];
    for (option, value) in ends {
        refused(option, value);
    }
}

/// Somebody else may have filled the folder that the program is started in, one of downloads for instance, or the one
/// that it lies in itself. No code from there is run, whatever name it has, and no file in the folder where it is
/// started is taken for one of the program's own.
#[test]
fn e2e_nothing_is_taken_from_the_folder_it_is_started_in() {
    const LIBRARIES: [&str; 4] = ["libvulkan.1.dylib", "libvulkan.dylib", "libvulkan.so.1", "libvulkan.so"];
    let _gpu = gpu_lock();
    let place = e2e::source::artefacts("options_elsewhere");
    let _ = std::fs::remove_dir_all(&place);
    let (home, downloads, frameworks) = (place.join("a program alone"), place.join("downloads"), place.join("Frameworks"));
    for folder in [&home, &downloads.join("assets"), &frameworks] {
        std::fs::create_dir_all(folder).expect("a folder");
    }
    let programs = [&home, &downloads].map(|folder| folder.join("atlas"));
    for program in &programs {
        e2e::second_name(e2e::program(env!("CARGO_BIN_EXE_atlas")), program);
    }
    let [alone, downloaded] = &programs;
    let real = e2e::vulkan_library().expect("a driver named by ATLAS_VK_LIB or found by the tests");
    let stranger = build(Shim::Stranger, &real);
    for name in LIBRARIES {
        std::fs::copy(&stranger, downloads.join(name)).expect("a copy of the library");
    }
    // Where a program in a bundle has its own (`e2e_a_bundle_runs_on_its_own_driver_and_no_other`), and this one is
    // in none.
    for name in ["libvulkan_driver.dylib", "libvulkan.1.dylib"] {
        std::fs::copy(&stranger, frameworks.join(name)).expect("a copy of the library");
    }
    let heights = e2e::source::root().join("assets/ground.heights");
    let files = shipped_files().into_iter().chain(shipped_line_files()).chain(shipped_name_files());
    for file in files.chain([shipped_star_file(), heights]) {
        for folder in [&downloads, &downloads.join("assets")] {
            std::fs::copy(&file, folder.join(file.file_name().expect("a name"))).expect("a copy of the file");
        }
    }
    let start = |program: &Path, folder: &Path, options: &[&str]| {
        let mut atlas = Command::new(program);
        atlas.current_dir(folder).args(["--size", "160x100", "--measure"]).args(options);
        // Who sets one of these says where code is to be taken from. (`cargo` sets one for its tests.)
        for variable in ["ATLAS_VK_LIB", "LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"] {
            atlas.env_remove(variable);
        }
        said(&atlas.output().expect("start the program"))
    };
    // They can be run, and say so: who names one of them gets it.
    for name in LIBRARIES {
        let (out, err) = start(alone, &downloads, &["--vulkan", &format!("./{name}")]);
        assert!(err.contains(STRANGER) && err.contains("neither a Vulkan loader nor a Vulkan driver"), "{name}: {out}{err}");
    }
    // It depends on the machine whether there is a driver then. But the program has gone to look for one.
    for (program, folder) in [(alone, &downloads), (downloaded, &home), (downloaded, &downloads)] {
        let (out, err) = start(program, folder, &[]);
        let what = format!("{}, started in {}", program.display(), folder.display());
        assert!(!err.contains(STRANGER), "{what}, ran what somebody else has put there: {out}{err}");
        assert!(!err.contains("globe renderer"), "{what}, did not even look for a driver: {out}{err}");
    }

    let (out, err) = start(alone, &downloads, &["--vulkan", &real]);
    assert!(out.contains("land off, lakes off, ice off, rivers off, borders off, names off, "), "{out}{err}");
    assert!(out.contains("stars off, relief off"), "{out}{err}");
    for missing in [
        "no land: land.mosaic is not",
        "no names: open_sans.letters is not",
        "no stars: stars.lights is not",
        "no relief: ground.heights is not",
    ] {
        assert!(err.contains(missing), "{missing}: {out}{err}");
    }
    std::fs::remove_dir_all(&place).expect("clean up");
}

/// Who asks for the help gets it where the next program can read it. Who asks for nothing hears that, and does not
/// wait for a picture that nobody sees.
#[test]
fn e2e_help_is_for_reading_and_nothing_is_done_for_nobody() {
    let start = |options: &[&str]| {
        let run = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas"))).args(options).output().expect("start the program");
        (run.status.code(), said(&run))
    };
    for option in ["--help", "-h"] {
        let (code, (out, err)) = start(&[option]);
        assert!(code == Some(0) && err.is_empty(), "{option}: {err}");
        assert!(out.starts_with("atlas - globe renderer\n") && out.contains("--script FILE"), "{option}: {out}");
    }
    // (The best tier is one, too: what is missing is something to do.)
    for options in [&[][..], &["--lat", "10"], &["--tier", "3"], &["--present"], &["--frames", "2"]] {
        let (code, (out, err)) = start(options);
        assert!(code == Some(2) && out.is_empty(), "{options:?}: {out}");
        assert!(err.starts_with("error: nothing to do: ") && err.contains("globe renderer"), "{options:?}: {err}");
    }
}

/// What a line of `--measure` says, and the three numbers of it that are times: of the frame in the middle, of the
/// slowest but one in a hundred, and of the slowest.
fn times(out: &str, name: &str) -> (String, [u64; 3]) {
    let line = out.lines().find_map(|line| line.strip_prefix(name)).unwrap_or_else(|| panic!("no `{name}` in\n{out}"));
    let mut numbers = line.split(|c: char| !c.is_ascii_digit()).filter_map(|word| word.parse().ok());
    let mut number = || numbers.next().unwrap_or(0);
    let (middle, _hundredths, _of_how_many, late, latest) = (number(), number(), number(), number(), number());
    (line.trim().to_string(), [middle, late, latest])
}

/// What `--measure` says of a bare globe by day. `answer`: what the driver says to a call (`ATLAS_ANSWERS`).
fn measured(options: &[&str], library: Option<&Path>, answer: Option<&str>) -> String {
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    atlas.args(["--no-land", "--no-names", "--no-stars", "--no-relief", "--size", "160x100", "--time", "1700045000", "--measure"]);
    match library {
        Some(library) => atlas.arg("--vulkan").arg(library),
        None => atlas.args(e2e::vulkan_library().iter().flat_map(|library| ["--vulkan", library])),
    };
    let run = atlas.args(options).envs(answer.map(|answer| ("ATLAS_ANSWERS", answer))).output().expect("start the program");
    let (out, err) = said(&run);
    assert!(run.status.success() && err.is_empty(), "{options:?}: {out}{err}");
    out
}

/// `--measure` says what the GPU took by its own clock, beside the time that somebody waited for it, and which is
/// which. Where a device has no clock it says that. The device's name is shown as anything else that others have
/// thought up.
#[test]
fn e2e_a_frame_is_measured_by_the_clock_of_the_gpu_too() {
    let _gpu = gpu_lock();
    let measure = |options: &[&str], library| measured(options, library, None);
    for frames in ["1", "2", "7"] {
        let out = measure(&["--frames", frames], None);
        let (of_the_gpu, worked) = times(&out, "gpu at work ");
        let (of_the_wall, waited) = times(&out, "waited for it ");
        let (_, took) = times(&out, "frame interval ");
        assert!(of_the_gpu.ends_with("by its own clock"), "{of_the_gpu}");
        assert!(of_the_wall.ends_with("wall clock: handed over to finished, with the copy back"), "{of_the_wall}");
        for times in [worked, waited, took] {
            assert!(times[0] > 0 && times.is_sorted(), "{times:?} in\n{out}");
        }
        // This holds for every frame, however busy the machine, and so for each of the three.
        assert!((0..3).all(|n| worked[n] <= took[n] && waited[n] <= took[n]), "longer than the frame:\n{out}");
    }
    // On a surface a frame's time comes with the second one after it.
    let out = measure(&["--present", "--frames", "2"], None);
    assert_eq!(times(&out, "gpu at work ").0, "not known yet (--frames 3 or more)");
    let out = measure(&["--present", "--frames", "3"], None);
    let (line, worked) = times(&out, "gpu at work ");
    assert!(line.ends_with("by its own clock") && worked[0] > 0, "{out}");
    assert!(times(&out, "waited for it ").0.ends_with("wall clock: a slot, the next image, present"), "{out}");

    let real = e2e::vulkan_library().expect("a driver named by ATLAS_VK_LIB or found by the tests");
    let out = measure(&["--frames", "2"], Some(&build(Shim::Clockless, &real)));
    assert_eq!(times(&out, "gpu at work ").0, "no timer in this device");
    assert_eq!(times(&out, "device ").0, "\u{fffd}[2JGPU\u{fffd}made up");
}

/// There are phones whose clock always says 0 (docs/DRIVERS.md). That is as good as none, and more frames do not help.
#[test]
fn e2e_a_clock_that_says_nothing_is_no_timer() {
    let _gpu = gpu_lock();
    for options in [&["--frames", "1"][..], &["--present", "--frames", "4"]] {
        let out = measured(options, None, Some("vkGetQueryPoolResults 0 99 0"));
        assert_eq!(times(&out, "gpu at work ").0, "no timer in this device", "{options:?}");
    }
}

/// A script is a file of the one who starts the program, as good as what they type, and it may write pictures. So it
/// is read as a whole, and nothing of it is done if there is anything in it that the program does not know.
#[test]
fn e2e_a_script_is_understood_as_a_whole_or_not_begun() {
    const LARGEST: usize = 1 << 20;
    let place = e2e::source::artefacts("options_script");
    let (path, shot) = (place.join("script"), place.join("shot.png"));
    let _ = std::fs::remove_file(&shot);
    let play = |script: &Path| {
        let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
        // (It fails before it opens a window, which not every machine could.)
        let run = atlas.args(["--window", "--size", "160x100", "--script"]).arg(script).output().expect("start the program");
        let (out, err) = said(&run);
        assert!(!run.status.success() && out.is_empty() && !shot.exists(), "{out}{err}");
        err
    };
    let refused = |script: &[u8], why: &str| {
        std::fs::write(&path, script).expect("write the script");
        let err = play(&path);
        assert!(err.contains(why), "{why}: {err}");
    };
    let capture = format!("capture {}\n", shot.display());
    refused(format!("{capture}write /tmp/x\n").as_bytes(), "script line 2: cannot read 'write /tmp/x'");
    refused(format!("{capture}\u{1b}[2J\n").as_bytes(), "script line 2: cannot read '\u{fffd}[2J'");
    refused(&[capture.as_bytes(), &[0xff]].concat(), "no text (UTF-8)");
    // As long as one may be, and longer by a byte.
    let long = |length: usize| [&vec![b'#'; length - 5][..], b"\njump"].concat();
    refused(&long(LARGEST), "script line 2: cannot read 'jump'");
    refused(&long(LARGEST + 1), "too large");
    assert!(play(Path::new("/dev/null")).contains("not a file"));
}
