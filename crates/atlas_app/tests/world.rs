//! The program with the Earth out of one file (`--world`), of which it reads only what it shows. The file is made of
//! those that ship, so that it has to show the same as with them.

#![forbid(unsafe_code)]

use atlas_assembler::{Content, write_world_for};
use atlas_camera::Camera;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::{Geodetic, moon::moon_ecef, planets::planets, sun::sun_direction_ecef};
use atlas_land::size::{SLOT, Words};
use e2e::land::{World, shipped_files};
use e2e::lines::shipped_line_files;
use e2e::{SUN, decode_rgb8, engine, gpu_lock};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const HAS_WINDOWS: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));
const NAMES: [&str; 5] = ["land", "lakes", "ice", "rivers", "borders"];
/// Noon over Europe, in June.
const TIME: &str = "1718967600";

/// The files that ship, as one.
fn earth() -> &'static [u8] {
    static EARTH: OnceLock<Vec<u8>> = OnceLock::new();
    EARTH.get_or_init(|| {
        let read = |path: PathBuf| std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let areas = shipped_files().map(|path| atlas_gate::mosaic(&read(path), usize::MAX).unwrap());
        let lines = shipped_line_files().map(|path| atlas_gate::strokes(&read(path), usize::MAX).unwrap());
        let all: Vec<_> = areas.iter().map(Content::Areas).chain(lines.iter().map(Content::Lines)).collect();
        let layers: Vec<_> = NAMES.into_iter().zip(all).collect();
        let mut words = Words::default();
        let takes = |content: Content, i: usize| match content {
            Content::Areas(mosaic) => words.of_area(mosaic, i),
            Content::Lines(strokes) => words.of_lines(strokes, i),
        };
        write_world_for(&layers, 16 << 10, SLOT, takes).unwrap()
    })
}

fn file(name: &str) -> PathBuf {
    e2e::source::artefacts("world").join(name)
}

/// The five files that ship, each by its name.
fn five() -> &'static [&'static str] {
    static FIVE: OnceLock<Vec<&str>> = OnceLock::new();
    FIVE.get_or_init(|| {
        let files = shipped_files().into_iter().chain(shipped_line_files());
        let named = ["--land", "--lakes", "--ice", "--rivers", "--borders"].into_iter().zip(files);
        named.flat_map(|(option, file)| [option, file.to_str().expect("a path of letters").to_string().leak()]).collect()
    })
}

/// The Earth in a file of its own, for a test that may do something to it.
fn earth_in(name: &str) -> PathBuf {
    let path = file(name);
    std::fs::write(&path, earth()).expect("write the world");
    path
}

/// Where the blocks of the file are that do not hold the first tiles of a layer. (The places of these are in the head,
/// and they are the first of their layer.)
fn finer() -> Vec<std::ops::Range<u64>> {
    let world = atlas_gate::world(&earth()[..4096]).unwrap();
    let mut room = atlas_gate::Room::of(&world.layers, usize::MAX).unwrap();
    let mut finer = Vec::new();
    for layer in &world.layers {
        let mut next = vec![(*layer.first().place, None::<atlas_gate::Below>)];
        while let Some((place, above)) = next.pop() {
            let words = above.as_ref().map(|above| &above.words[place.words()]);
            let block = atlas_gate::Block { layer, place: &place, above: words };
            let range = block.range();
            let (_, below) = block.read(&earth()[range.start as usize..range.end as usize], &mut room).unwrap();
            next.extend(below.blocks(layer).map(|block| (*block.place, Some(below.clone()))));
            if above.is_some() {
                finer.push(range);
            }
        }
    }
    finer
}

fn atlas(options: &[&str]) -> Command {
    by_the_clock(&[&["--time", TIME], options].concat())
}

/// The program where it is as late as the clock says. (Without what else it would read from files of its own, and complain
/// about if they are not there.)
fn by_the_clock(options: &[&str]) -> Command {
    let mut atlas = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    atlas.args(["--no-names", "--no-stars", "--no-relief"]).args(options);
    if let Some(lib) = e2e::vulkan_library() {
        atlas.args(["--vulkan", &lib]);
    }
    atlas
}

fn said(run: &Output) -> (String, String) {
    (String::from_utf8_lossy(&run.stdout).to_string(), String::from_utf8_lossy(&run.stderr).to_string())
}

/// The picture that the program writes, and what it says about it.
fn picture(ground: &[&str], options: &[&str]) -> (Vec<u8>, String) {
    let path = file("picture.png");
    let run = atlas(options).args(ground).arg("--out").arg(&path).output().expect("start the program");
    let (out, err) = said(&run);
    assert!(run.status.success() && err.is_empty(), "{ground:?} {options:?}: {out}{err}");
    (std::fs::read(&path).expect("the picture"), out)
}

/// The number after a label in what `--measure` prints.
fn number<'a>(out: &'a str, label: &str) -> &'a str {
    out.lines().find_map(|line| line.strip_prefix(label)).unwrap_or_else(|| panic!("no {label:?} in\n{out}")).trim()
}

#[test]
fn e2e_one_file_shows_what_the_five_show() {
    let _gpu = gpu_lock();
    let world = earth_in("pictures.world");
    let world = ["--world", world.to_str().expect("a path of letters")];
    let views: [&[&str]; 7] = [
        &["--size", "640x400"],
        &["--size", "400x400", "--lat", "66", "--lon", "-72", "--alt", "3000000"],
        &["--size", "300x640", "--density", "3", "--lat", "48", "--lon", "12", "--alt", "900000", "--pitch", "-60"],
        &["--size", "640x400", "--lat", "46.4", "--lon", "8.5", "--alt", "60000", "--pitch", "-20", "--heading", "200"],
        &["--size", "640x400", "--lat", "61", "--lon", "31", "--alt", "1500000", "--no-lakes", "--no-rivers"],
        &["--size", "640x400", "--lat", "70", "--lon", "-40", "--alt", "2500000", "--no-ice", "--no-borders"],
        &["--size", "640x400", "--lat", "-10", "--lon", "40", "--alt", "64000000"],
    ];
    for view in views {
        let options = [view, &["--measure", "--frames", "3"]].concat();
        let ((shown, out), (all, all_out)) = (picture(&world, &options), picture(five(), &options));
        assert!(shown == all, "{view:?}: another picture");
        for label in ["frame  ", "passes", "draw calls", "vertices", "pipeline binds", "push constants", "shaded pixels"] {
            assert_eq!(number(&out, label), number(&all_out, label), "{view:?}: {label}");
        }
        // The first picture had to wait for its land. After it nothing is copied, and no memory taken.
        let copied = number(&out, "uploads");
        assert!(copied.starts_with("first frame ") && copied.ends_with(", last frame 0 bytes"), "{view:?}: {copied}");
        assert!(!copied.starts_with("first frame 0,"), "{view:?}: {copied}");
        assert_eq!(number(&all_out, "uploads"), "first frame 0, last frame 0 bytes", "{view:?}");
        assert!(number(&out, "heap allocs").ends_with("later frames 0 total"), "{view:?}: {out}");
    }
    let (globe, _) = picture(&world, &["--size", "640x400", "--no-land"]);
    assert!(globe == picture(five(), &["--size", "640x400", "--no-land"]).0);
}

/// A driver that cannot make the table that the air comes out of takes nothing else away. The picture is built once more,
/// without the table, and all the land is in it that was read for the first time.
#[test]
fn e2e_one_file_shows_its_land_without_a_table_of_the_air() {
    let _gpu = gpu_lock();
    let world = earth_in("no_table.world");
    let world = ["--world", world.to_str().expect("a path of letters")];
    let view = ["--size", "640x400", "--lat", "46.4", "--lon", "8.5", "--alt", "900000", "--pitch", "-60"];
    let (right, _) = picture(&world, &[&view[..], &["--no-air-table"]].concat());
    let out = file("no_table.png");
    // (Three passes are made before that of the table: the picture's, and the land's with it and by itself.)
    let run = atlas(&view).args(world).arg("--out").arg(&out).env("ATLAS_ANSWERS", "vkCreateRenderPass 3 1 -13").output();
    let run = run.expect("start the program");
    assert!(run.status.success(), "{:?}", said(&run));
    // (Until 2026-12-25 it spoke of the table alone. But the image of northern lights comes and goes with it.)
    assert_eq!(said(&run).1, "no table of the air and no image of northern lights: vkCreateRenderPass failed with VkResult -13\n");
    assert!(std::fs::read(&out).ok() == Some(right), "another picture: {}", out.display());
}

#[test]
fn e2e_a_world_that_cannot_be_used_is_an_error() {
    let _gpu = gpu_lock();
    let start = |path: &Path, more: &[&str]| {
        let mut run = atlas(&["--size", "200x120"]);
        let run = run.arg("--world").arg(path).args(more).arg("--out").arg(file("no_world.png")).output().expect("start the program");
        let (out, err) = said(&run);
        assert!(!out.contains("panicked") && !err.contains("failed at"), "{out}{err}");
        (run.status.code(), err)
    };
    let with = |name: &str, change: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = earth().to_vec();
        change(&mut bytes);
        let path = file(name);
        std::fs::write(&path, bytes).expect("write the world");
        path
    };
    let first = atlas_gate::world(&earth()[..4096]).unwrap().layer("land").unwrap().first().range();
    let cases = [
        (file("nowhere.world"), "No such file or directory"),
        (file(""), "not a file"),
        (with("empty.world", &|bytes| bytes.clear()), "at byte 0"),
        (with("short.world", &|bytes| bytes.truncate(1 << 20)), "it has 1048576 bytes, and says that they are"),
        (with("long.world", &|bytes| bytes.push(0)), "and says that they are"),
        (with("head.world", &|bytes| bytes[30] ^= 1), "at byte"),
        (with("block.world", &|bytes| bytes[first.start as usize + 9] ^= 1), "the block at"),
        (shipped_files()[0].clone(), "at byte 0"),
    ];
    for (path, why) in cases {
        let (code, err) = start(&path, &[]);
        let name = path.display().to_string();
        assert!(code == Some(1) && err.starts_with("error: ") && err.contains(&name) && err.contains(why), "{name}: {code:?} {err}");
        // Who does not want to see any land does not need it either.
        assert_eq!(start(&path, &["--no-land"]), (Some(0), String::new()), "{name}");
    }
    // One of the five beside it would be two answers to one question. And roads are drawn with the land that they are for,
    // which is in memory as a whole.
    let good = earth_in("good.world");
    for option in ["--land", "--lakes", "--ice", "--rivers", "--borders", "--roads"] {
        let (code, err) = start(&good, &[option, "x"]);
        assert!(code == Some(2) && err.contains("--world does not go with"), "{option}: {code:?} {err}");
    }
    assert_eq!(start(&good, &[]), (Some(0), String::new()));
}

/// Runs the program with a script.
fn fly(ground: &[&str], name: &str, script: &str) -> (String, String) {
    let path = file(&format!("{name}.txt"));
    std::fs::write(&path, script).expect("write the script");
    let from = ["--window", "--size", "400x260", "--tier", "1", "--lat", "45", "--lon", "5", "--alt", "4000000", "--pitch", "-60"];
    let run = atlas(&from).args(ground).arg("--script").arg(&path).output().expect("start the program");
    let (out, err) = said(&run);
    assert!(run.status.success() && e2e::watched(&out), "{name}: {out}{err}");
    (out, err)
}

/// Whether there are windows here. If not the program has to say so.
fn has_windows() -> bool {
    if !HAS_WINDOWS {
        let run = atlas(&["--window", "--size", "200x120"]).output().expect("start the program");
        assert!(!run.status.success() && said(&run).1.contains("windows are not supported on this platform yet"));
    }
    HAS_WINDOWS
}

/// What the program says if there is no file of roads beside the land that somebody names.
const NO_ROADS_OF_FIVE: &str = "no roads: there is no roads.strokes for this land\n";

#[test]
fn e2e_window_flies_over_one_file_as_over_five() {
    let _gpu = gpu_lock();
    if !has_windows() {
        return;
    }
    let world = earth_in("flight.world");
    let no_roads = format!("no roads: nothing of that is in {}\n", world.display());
    let world = ["--world", world.to_str().expect("a path of letters")];
    // Down to the ground, around, away, with parts that go and come back, and another window.
    let steps = [
        "",
        "press w\nframes 40\nrelease w\n",
        "press left\nframes 25\nrelease left\n",
        "press k\nrelease k\n",
        "press b\nrelease b\n",
        "press c\nrelease c\n",
        "press k\nrelease k\n",
        "press c\nrelease c\n",
        "press s\nframes 60\nrelease s\n",
        "resize 500 300\n",
        "press b\nrelease b\nframes 2\n",
        // Neither has roads.
        "press y\nrelease y\n",
    ];
    let shot = |who: &str, n: usize| file(&format!("flight_{who}_{n}.png"));
    let script = |who: &str| -> String {
        steps.iter().enumerate().map(|(n, step)| format!("{step}capture {}\n", shot(who, n).display())).collect::<String>()
    };
    let (out, err) = fly(&world, "one", &script("one"));
    let (all_out, all_err) = fly(five(), "five", &script("five"));
    assert_eq!((err, all_err), (no_roads, NO_ROADS_OF_FIVE.to_string()));
    assert_eq!(number(&out, "pose:"), number(&all_out, "pose:"));
    for (n, step) in steps.iter().enumerate() {
        let [one, five] = ["one", "five"].map(|who| std::fs::read(shot(who, n)).expect("a picture"));
        assert!(one == five, "after step {n}, {step:?}: {}", shot("one", n).display());
    }
}

/// Every picture of a script waits for all that is in it. Here somebody close over the ground looks round, and one picture
/// later more blocks are in sight that were not there than are ever on their way at once. (Four: `LIMITS` in `world.rs`.)
#[test]
fn e2e_window_waits_for_all_that_is_in_a_picture_of_a_script() {
    let _gpu = gpu_lock();
    if !has_windows() {
        return;
    }
    let world = earth_in("turned.world");
    let one = ["--world", world.to_str().expect("a path of letters")];
    let [(one, out), (five, _)] = [(&one[..], "turned_one"), (five(), "turned_five")].map(|(ground, name)| {
        let shot = file(&format!("{name}.png"));
        let script = format!("frames 1\nmemory\ndrag 1040 0\nframes 1\ncapture {}\nmemory\n", shot.display());
        let (out, err) = fly(&[ground, &["--alt", "100000", "--pitch", "-10"]].concat(), name, &script);
        assert!(err.is_empty(), "{err}");
        (std::fs::read(shot).expect("a picture"), out)
    });
    let there = |line: &str| line.strip_prefix("blocks: ")?.split(' ').next()?.parse::<u32>().ok();
    let there: Vec<u32> = out.lines().filter_map(there).collect();
    assert!(there.len() == 2 && there[1] > there[0] + 2 * 4, "{out}");
    assert!(one == five, "not all of it is there");
}

/// No roads come with the program, and there are none in one file. Whoever presses their key is told so, and whoever
/// switches on the land has not asked for them.
#[test]
fn e2e_window_says_what_is_missing_to_whoever_asks_for_it() {
    let _gpu = gpu_lock();
    if !has_windows() {
        return;
    }
    let world = earth_in("asked.world");
    let nothing = format!("no roads: nothing of that is in {}\n", world.display());
    let one = ["--world", world.to_str().expect("a path of letters")];
    for (ground, name, no_roads) in [(&one[..], "asked_one", nothing), (five(), "asked_five", NO_ROADS_OF_FIVE.to_string())] {
        let ground = [&["--no-land"], ground].concat();
        let (_, err) = fly(&ground, name, "press c\nrelease c\npress y\nrelease y\n");
        assert_eq!(err, no_roads, "once, for the second key");
    }
}

#[test]
fn e2e_window_rests_when_all_is_there() {
    let _gpu = gpu_lock();
    if !has_windows() {
        return;
    }
    let world = earth_in("rest.world");
    let shot = file("rest.png");
    // A flight as a person flies, whose pictures nobody waits for.
    let script =
        format!("live 0.3\npress w\nlive 1.5\nrelease w\npress 2 at rest\nmemory\nlive 0.5\nmemory\ncapture {}\nmemory\n", shot.display());
    let (out, err) = fly(&["--world", world.to_str().expect("a path of letters")], "rest", &script);
    assert!(err.is_empty(), "{err}");
    let blocks: Vec<&str> = out.lines().filter_map(|line| line.strip_prefix("blocks: ")).collect();
    // It rests, and there is nothing left to be read for the very same view.
    assert!(blocks.len() == 3 && blocks.iter().all(|line| *line == blocks[0] && line.contains(" 0 on their way")), "{out}");
    let live: Vec<&str> = out.lines().filter(|line| line.starts_with("live: ")).collect();
    // (Each begins with its first picture, and none follows that.)
    assert!(live[3].starts_with("live: 1 frames"), "{out}");
}

/// While a machine sleeps the Earth goes on, and what tells a program how much time has passed does not. Whoever
/// wakes it sees the land in the light of that hour, and nothing had to be read again for it.
#[test]
fn e2e_window_over_one_file_wakes_in_the_light_of_the_hour() {
    const SLEPT: f64 = 12.0 * 3600.0;
    let _gpu = gpu_lock();
    if !has_windows() {
        return;
    }
    let clock = || SystemTime::now().duration_since(UNIX_EPOCH).expect("a time after 1970").as_secs_f64();
    let begin = clock();
    // From high above where it will be noon by then. There is land in sight whatever the hour.
    let sun = sun_direction_ecef(begin + SLEPT);
    let lon = sun.y.atan2(sun.x).to_degrees().round();
    let (world, shot, script) = (earth_in("slept.world"), file("slept.png"), file("slept.txt"));
    let steps = format!("live 0.3\nmemory\nclock {SLEPT}\nlive 0.3\nmemory\ncapture {}\n", shot.display());
    std::fs::write(&script, steps).expect("write the script");
    let mut run = by_the_clock(&["--window", "--size", "400x260", "--tier", "1", "--exposure", "1", "--no-aurora"]);
    run.args(["--lat", "50", "--lon", &lon.to_string(), "--alt", "9000000", "--pitch", "-80", "--fov", "60"]);
    let run = run.arg("--world").arg(&world).arg("--script").arg(&script).output().expect("start the program");
    let ((out, err), end) = (said(&run), clock());
    assert!(run.status.success() && err.is_empty() && e2e::watched(&out), "{out}{err}");
    let blocks: Vec<&str> = out.lines().filter(|line| line.starts_with("blocks: ")).collect();
    assert!(blocks.len() == 2 && blocks[0] == blocks[1], "{out}");

    // The program says which time the picture shows. It is drawn here with all of the land in memory.
    let time: f64 = number(&out, "time:").parse().expect("a number");
    assert!((begin + SLEPT..=end + SLEPT).contains(&time), "it shows {time} s, begun at {begin}:\n{out}");
    let place = Geodetic::from_degrees(50.0, lon, 9.0e6);
    let camera = Camera::from_geodetic(place, 0.0, (-80.0f64).to_radians(), 0.0, 60.0f64.to_radians());
    let sun_dir = sun_direction_ecef(time);
    let view = View { camera, width: 400, height: 260, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 };
    let sky = [Features::AIR_TABLE, Features::SUN, Features::MOON, Features::PLANETS, Features::DITHER];
    let ground = [Features::LAND, Features::LAKES, Features::ICE, Features::RIVERS, Features::BORDERS];
    let shown = std::fs::read(&shot).expect("the picture");
    let [bare, whole] = [&sky[..], &[sky.as_slice(), &ground].concat()].map(|parts| {
        let features = parts.iter().fold(Features::ALL, |all, part| all.with(*part));
        let (mut engine, mut frame, planets) = (engine(400, 260, OutputMode::SdrSrgb), Frame::new(), planets(time));
        let land = World::given(&mut engine, features);
        let scene = Scene { land, moon: Some(moon_ecef(time)), planets: &planets, ..Scene::default() };
        build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: OutputMode::SdrSrgb }).expect("a frame");
        engine.render(&frame).expect("a picture");
        atlas_png::encode_rgb8(400, 260, &decode_rgb8(engine.pixel_layout(), engine.pixels()).concat())
    });
    assert!(bare != whole, "there is land in sight");
    assert!(shown == whole, "not the picture that should be on show: {}", shot.display());
}

/// The Earth in a file of its own of which only the first blocks of each layer are good.
fn gone_bad(name: &str) -> PathBuf {
    let path = file(name);
    let mut bytes = earth().to_vec();
    finer().into_iter().for_each(|range| bytes[range.start as usize..range.end as usize].fill(0));
    std::fs::write(&path, bytes).expect("write the world");
    path
}

#[test]
fn e2e_window_goes_on_when_the_file_goes_bad() {
    let _gpu = gpu_lock();
    if !has_windows() {
        return;
    }
    let path = gone_bad("bad.world");
    let (coarse, good) = (file("bad_coarse.png"), file("bad_good.png"));
    // (The land is switched on by a key. Else the program would not start with such a file.)
    let script = format!("press c\nrelease c\ncapture {}\npress 2 at rest\ncapture {}\n", coarse.display(), good.display());
    let script_file = file("bad.txt");
    std::fs::write(&script_file, script).expect("write the script");
    let _ = std::fs::remove_file(&coarse);
    let from = ["--size", "400x260", "--tier", "1", "--lat", "46", "--lon", "9", "--alt", "2000000"];
    let mut run = atlas(&from);
    run.args(["--window", "--no-land"]);
    run.arg("--world").arg(&path).arg("--script").arg(&script_file).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut run = run.spawn().expect("start the program");
    let mut said = String::new();
    let mut complaints = BufReader::new(run.stderr.take().expect("its complaints"));
    complaints.read_line(&mut said).expect("a complaint");
    assert!(said.starts_with("the ground stays coarse: ") && said.contains("bad.world: the block at "), "{said}");
    // The first picture is there, as coarse as it has to be. Then the file is as it was.
    let begin = Instant::now();
    while !coarse.is_file() && begin.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut all = std::fs::OpenOptions::new().write(true).open(&path).expect("open the world");
    all.write_all(earth()).expect("write the blocks");
    complaints.read_to_string(&mut said).expect("the rest");
    let status = run.wait().expect("its end");
    assert!(status.success() && said.lines().count() == 1, "{status}: {said}");
    let read = |path: &Path| std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let whole = picture(five(), &from).0;
    assert!(read(&good) == whole, "what could be read again is not shown");
    assert!(read(&coarse) != whole, "nothing was coarse");
}

#[test]
fn e2e_window_shows_the_same_every_time_in_a_file_that_is_bad() {
    let _gpu = gpu_lock();
    if !has_windows() {
        return;
    }
    let (bad, good) = (gone_bad("always_bad.world"), earth_in("always_good.world"));
    let steps = [
        "press c\nrelease c\n",
        "press w\nframes 40\nrelease w\n",
        "press left\nframes 25\nrelease left\n",
        "press s\nframes 60\nrelease s\n",
    ];
    let [one, other, whole] = [("one", &bad), ("other", &bad), ("whole", &good)].map(|(who, path)| {
        let shots = [0, 1, 2, 3].map(|n| file(&format!("always_{who}_{n}.png")));
        let script: String = steps.iter().zip(&shots).map(|(step, shot)| format!("{step}capture {}\n", shot.display())).collect();
        let (_, err) = fly(&["--no-land", "--world", path.to_str().expect("a path of letters")], &format!("always_{who}"), &script);
        assert!(
            if path == &good { err.is_empty() } else { err.lines().count() == 1 && err.starts_with("the ground stays coarse: ") },
            "{err}"
        );
        shots.map(|shot| std::fs::read(shot).expect("a picture"))
    });
    assert!(one == other, "two pictures for one script");
    assert!(one.iter().zip(&whole).all(|(coarse, whole)| coarse != whole), "nothing was coarse");
}
