//! What the engine's programs cost on phones (the program `phones`, docs/PHONES.md): whether each number is
//! that of the program, the part and the column that it stands beside, and what is said if one cannot be had.
//! The numbers are those of a driver that is made up for this (`tests/e2e/src/shim.rs`): they follow from the
//! programs, and no two are the same.

#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, Answering, answer, change_programs};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::moon::moon_ecef;
use atlas_geo::names::Kind;
use atlas_geo::planets::{Light, planets};
use atlas_geo::stars::Stars;
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_globe::pipeline_key;
use atlas_math::{DQuat, DVec3};
use atlas_vk::VK_SUCCESS;
use e2e::land::World;
use e2e::life::{above, covered, few_hills, few_patches};
use e2e::names::{Named, made_up};
use e2e::phones::in_the_frame;
use e2e::shim::{Shim, build, numbers_of};
use e2e::sky::stars_of;
use e2e::{engine, gpu_lock, street, vulkan_library};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex, OnceLock};

/// So large that a pixel is narrow enough for northern lights out of an image.
const SIZE: (u32, u32) = (640, 432);
const SDR: OutputMode = OutputMode::SdrSrgb;
const HDR: OutputMode = OutputMode::Hdr10Pq;

const LINES: Features = Features::RIVERS.with(Features::BORDERS);
const POINTS: Features = Features::PLANETS.with(Features::STARS);
const SKY: Features = Features::MOON.with(POINTS);
const DAY: Features = Features::ATMOSPHERE
    .with(Features::GRATICULE)
    .with(Features::SUN)
    .with(Features::DITHER)
    .with(Features::LAND)
    .with(Features::LAKES)
    .with(Features::ICE)
    .with(Features::NAMES)
    .with(LINES)
    .with(SKY)
    .with(Features::RELIEF);
const NIGHT: Features = DAY.with(Features::AURORA);
const TABLE: Features = Features::AIR_TABLE;

/// The programs of the globe in the table, and what is in the pictures that need them.
const GLOBE: [(&str, Features, u8, OutputMode); 32] = [
    ("globe.frag, by day, tier 0", DAY, 0, SDR),
    ("globe.frag, by day, tier 1", DAY, 1, SDR),
    ("globe.frag, by day, tier 2", DAY, 2, SDR),
    ("globe.frag, by day, tier 3", DAY, 3, SDR),
    ("globe.frag, at night, tier 0", NIGHT, 0, SDR),
    ("globe.frag, at night, tier 1", NIGHT, 1, SDR),
    ("globe.frag, at night, tier 2", NIGHT, 2, SDR),
    ("globe.frag, at night, tier 3", NIGHT, 3, SDR),
    ("globe.frag, by day, tier 0, without air", DAY.without(Features::ATMOSPHERE), 0, SDR),
    ("globe.frag, by day, tier 0, without the graticule", DAY.without(Features::GRATICULE), 0, SDR),
    ("globe.frag, by day, tier 0, without the sun", DAY.without(Features::SUN), 0, SDR),
    ("globe.frag, by day, tier 0, without dithering", DAY.without(Features::DITHER), 0, SDR),
    ("globe.frag, by day, tier 0, without rivers", DAY.without(Features::RIVERS), 0, SDR),
    ("globe.frag, by day, tier 0, without borders", DAY.without(Features::BORDERS), 0, SDR),
    ("globe.frag, by day, tier 0, without rivers and borders", DAY.without(LINES), 0, SDR),
    ("globe.frag, by day, tier 0, without ice", DAY.without(Features::ICE), 0, SDR),
    ("globe.frag, by day, tier 0, without land", DAY.without(Features::LAND.with(Features::ICE).with(LINES)), 0, SDR),
    ("globe.frag, by day, tier 0, without light and shadow", DAY.without(Features::RELIEF), 0, SDR),
    ("globe.frag, by day, tier 0, without the Moon", DAY.without(Features::MOON), 0, SDR),
    ("globe.frag, by day, tier 0, without planets and stars", DAY.without(POINTS), 0, SDR),
    ("globe.frag, by day, tier 0, without Moon, planets and stars", DAY.without(SKY), 0, SDR),
    ("globe.frag, by day, tier 0, without air, Moon, planets and stars", DAY.without(SKY.with(Features::ATMOSPHERE)), 0, SDR),
    ("globe.frag, at night, tier 0, without the Moon", NIGHT.without(Features::MOON), 0, SDR),
    ("globe.frag, at night, tier 0, without planets and stars", NIGHT.without(POINTS), 0, SDR),
    ("globe.frag, at night, tier 0, without Moon, planets and stars", NIGHT.without(SKY), 0, SDR),
    ("globe.frag, by day, air from a table", DAY.with(TABLE), 0, SDR),
    ("globe.frag, by day, air from a table, without the Moon", DAY.with(TABLE).without(Features::MOON), 0, SDR),
    ("globe.frag, at night, air from a table, northern lights from an image", NIGHT.with(TABLE).with(Features::AURORA_IMAGE), 0, SDR),
    ("globe.frag, nothing on it", Features::NONE, 0, SDR),
    ("globe.frag, by day, tier 0, HDR10", DAY, 0, HDR),
    ("globe.frag, by day, tier 0, with roads", DAY.with(Features::ROADS), 0, SDR),
    ("globe.frag, by day, tier 0, with roads and what covers the ground", DAY.with(Features::ROADS).with(Features::COVER), 0, SDR),
];
/// The programs for corners that go with these, in the order of the table. (One of them says where the light on the
/// ground comes from. There were nine until then. And three say where in its tables the air is: one of them says as
/// well that northern lights come out of an image, which makes no difference to what it does.)
const CORNERS: [&str; 13] = [
    "globe.vert",
    "globe.vert, without air",
    "globe.vert, without the sun",
    "globe.vert, without light and shadow",
    "globe.vert, without the Moon",
    "globe.vert, without planets and stars",
    "globe.vert, without Moon, planets and stars",
    "globe.vert, without air, Moon, planets and stars",
    "globe.vert, air from a table",
    "globe.vert, air from a table, without the Moon",
    "globe.vert, at night, air from a table, northern lights from an image",
    "globe.vert, nothing on it",
    "globe.vert, HDR10",
];
/// Which one. All else that can be in a picture makes no difference to it.
fn corners(features: Features, output: OutputMode) -> &'static str {
    let parts = [Features::ATMOSPHERE, Features::SUN, Features::RELIEF, Features::MOON, POINTS];
    CORNERS[match parts.map(|part| features.contains(part)) {
        [true, true, true, true, true] if fills_lights(features) => 10,
        [true, true, true, true, true] if features.contains(TABLE) => 8,
        [true, true, true, false, true] if features.contains(TABLE) => 9,
        [true, true, true, true, true] if output == HDR => 12,
        [true, true, true, true, true] => 0,
        [false, true, true, true, true] => 1,
        [true, false, true, true, true] => 2,
        [true, true, false, true, true] => 3,
        [true, true, true, false, true] => 4,
        [true, true, true, true, false] => 5,
        [true, true, true, false, false] => 6,
        [false, true, true, false, false] => 7,
        _ => 11,
    }]
}
/// The programs that draw land, in the order in which the engine hands them to the driver, twice (with lines
/// there is another pass), and those for lines and names.
const LAND: [&str; 7] =
    ["land.vert", "cover.vert", "cover.frag, land alone", "cover.vert", "cover.frag, land", "cover.vert", "cover.frag, ice"];
const LINE: [&str; 2] = ["line.vert", "line.frag"];
/// Those for lines on a land that has roads.
const LINE_WITH_ROADS: [&str; 2] = ["line.vert, with roads", "line.frag, with roads"];
const NAME: [&str; 2] = ["name.vert", "name.frag"];
/// Those for buildings with flat faces, and for curved roofs.
const HOUSE: [&str; 4] = ["house.vert", "house.frag", "house.vert, curved roofs", "house.frag, curved roofs"];
/// Those that fill the tables of the air. An engine makes them when it draws the first picture that has one.
const AIR: [&str; 2] = ["air_table.vert", "air_table.frag"];
/// Those that fill the image of northern lights, for the first picture that has them out of one.
const LIGHTS: [&str; 2] = ["globe.vert, to fill an image of northern lights", "globe.frag, to fill an image of northern lights"];

/// The order of the table.
fn order() -> Vec<&'static str> {
    let land = ["land.vert", "cover.vert", "cover.frag, land alone", "cover.frag, land", "cover.frag, ice"];
    [&CORNERS[..], &GLOBE.map(|(name, ..)| name), &AIR, &LIGHTS, &land, &LINE, &LINE_WITH_ROADS, &HOUSE, &NAME].concat()
}

/// A country in Alaska, where there is all else that can be on the ground.
fn a_name() -> Named {
    made_up(&[(Kind::Country, 10, [62.0, -141.0], "Here")])
}

/// One star, which is bright enough for the day. (Where it is does not matter: a program does not depend on it.)
fn a_star() -> Stars {
    stars_of(&[Light { direction: DVec3::X, light: 1.0e-3, color: [100; 3] }])
}

/// The land for these parts.
fn world_of(features: Features) -> &'static World {
    if features.contains(Features::ROADS) { World::with_some_roads() } else { World::with_lines() }
}

/// The Gulf of Alaska, with these parts: at night if northern lights are one of them, as they do not show by day.
fn frame(names: &Named, features: Features, tier: u8, output: OutputMode) -> Frame {
    let day = View { density: 3.0, ..above(59.5, -142.0, 350_000.0, -0.35, SIZE) };
    let night = features.contains(Features::AURORA);
    let view = if night { View { sun_dir: day.sun_dir * -1.0, exposure: NIGHT_EXPOSURE, ..day } } else { day };
    let scene = Scene {
        sky: Sky { kp: 5.0, seconds: 1000.0 },
        land: Some(&world_of(features).land),
        names: Some(&names.chosen),
        houses: None,
        ground: None,
        moon: Some(moon_ecef(0.0)),
        planets: &planets(0.0),
        stars: Some((&a_star(), DQuat::IDENTITY)),
        relief: atlas_relief::side(few_hills().levels()),
        cover: features.contains(Features::COVER),
        photos: false,
        in_motion: false,
    };
    let mut frame = Frame::new();
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier, output }).unwrap();
    let key = in_the_frame(pipeline_key(features, tier, output));
    assert!(frame.packets().iter().all(|packet| packet.key == key), "not all of it is in sight");
    assert_eq!(frame.packets().len() > 1, features.contains(Features::STARS));
    assert_eq!(frame.drawn_names().len(), features.contains(Features::NAMES) as usize);
    frame
}

/// Nobody looks at the pictures. So the driver does not hear that it is to draw them.
fn undrawn() -> Answering {
    let undrawn = |command| Answer { command, after: 0, times: u64::MAX, result: VK_SUCCESS, done: false };
    answer(&[undrawn("vkQueueSubmit"), undrawn("vkWaitForFences")])
}

/// (Until 2026-12-25 this went by the table of the air, without which there was no image. Now it has a switch of its own.)
fn fills_lights(features: Features) -> bool {
    features.contains(Features::AURORA.with(Features::AURORA_IMAGE))
}

/// The programs of the table, as an engine hands them to the driver when it is to draw frames.
fn in_frames() -> &'static BTreeMap<&'static str, Vec<u32>> {
    static PROGRAMS: OnceLock<BTreeMap<&'static str, Vec<u32>>> = OnceLock::new();
    PROGRAMS.get_or_init(|| {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let programs = seen.clone();
        let _watching = change_programs(move |program| {
            programs.lock().unwrap().push(program.to_vec());
            None
        });
        let _undrawn = undrawn();
        let mut all = BTreeMap::new();
        let mut handed_over = |names: &[&'static str]| {
            let programs = std::mem::take(&mut *seen.lock().unwrap());
            assert_eq!(programs.len(), names.len(), "for {names:?}");
            for (name, program) in names.iter().zip(programs) {
                let known = all.entry(*name).or_insert_with(|| program.clone());
                assert!(*known == program, "{name}: another program in another pass");
            }
        };
        let names = a_name();
        for output in [SDR, HDR] {
            let mut engine = engine(SIZE.0, SIZE.1, output);
            engine.set_land(Some(&World::with_lines().corners)).unwrap();
            handed_over(&[&LAND[..], &LAND, &LINE].concat());
            engine.set_names(Some(&names.words)).unwrap();
            engine.set_stars(Some(&a_star())).unwrap();
            few_hills().given_to(&mut engine);
            // The parts of passes for which there is a program for names, made when one is drawn there.
            let mut with_names = BTreeSet::new();
            let mut has_tables = false;
            for (name, features, tier, _) in GLOBE.into_iter().filter(|picture| picture.3 == output) {
                // (Those with roads come last. With their land all passes are new, each time.)
                if features.contains(Features::ROADS) {
                    if features.contains(Features::COVER) {
                        engine.set_land(None).unwrap();
                        covered(&mut engine, few_patches());
                    }
                    engine.set_land(Some(&world_of(features).corners)).unwrap();
                    handed_over(&[&LAND[..], &LAND, &LINE_WITH_ROADS].concat());
                    with_names.clear();
                }
                engine.render(&frame(&names, features, tier, output)).unwrap();
                let part = [Features::LAND, Features::RIVERS, Features::BORDERS].map(|one| features.contains(one));
                let first = features.contains(Features::NAMES) && with_names.insert((part[0], part[1] || part[2]));
                let fills = features.contains(TABLE) && !std::mem::replace(&mut has_tables, true);
                // (There is one picture with northern lights and a table.)
                let lights = fills_lights(features);
                let before = [if first { &NAME[..] } else { &[] }, if fills { &AIR } else { &[] }, if lights { &LIGHTS } else { &[] }];
                handed_over(&[&before.concat()[..], &[corners(features, output), name]].concat());
            }
            if output == SDR {
                // Before the bare globe, which has the same programs in the pass that they stand in.
                let (built, view) = street::in_sight((192, 128));
                engine.set_depth(true).unwrap();
                engine.set_houses(Some(&built.meshes)).unwrap();
                let mut frame = frame(&names, Features::NONE, 0, output);
                street::add_to(&mut frame, &built, &view, output);
                engine.render(&frame).unwrap();
                handed_over(&[&[corners(Features::NONE, output), "globe.frag, nothing on it"], &HOUSE[..]].concat());
            }
        }
        all
    })
}

/// Whose names a driver has, for its parts of programs and for their numbers.
struct Family {
    plays: &'static str,
    vertex: [&'static str; 2],
    fragment: &'static str,
    /// The columns that it has a number for, and which one of its numbers that is.
    columns: &'static [(&'static str, u64)],
    /// What there is no column for.
    others: &'static str,
}

const BIFROST: Family = Family {
    plays: "bifrost",
    vertex: ["vertex", "varying"],
    fragment: "fragment",
    columns: &[
        ("instructions", 0),
        ("cycles", 3),
        ("arithmetic", 4),
        ("texture", 5),
        ("load/store", 6),
        ("varying", 7),
        ("threads", 9),
        ("bytes", 10),
        ("loops", 11),
        ("spills", 12),
        ("fills", 13),
    ],
    others: "Clauses, Preloads, Tuples",
};
const VALHALL: Family = Family {
    plays: "valhall",
    vertex: ["vertex", "varying"],
    fragment: "fragment",
    columns: &[
        ("instructions", 0),
        ("cycles", 1),
        ("fma", 2),
        ("cvt", 3),
        ("sfu", 4),
        ("varying", 5),
        ("texture", 6),
        ("load/store", 7),
        ("bytes", 8),
        ("threads", 9),
        ("loops", 10),
        ("spills", 11),
        ("fills", 12),
    ],
    others: "",
};
const ADRENO: Family = Family {
    plays: "adreno",
    vertex: ["VS", "Binning VS"],
    fragment: "FS",
    columns: &[
        ("waves", 0),
        ("instructions", 1),
        ("bytes", 2),
        ("nops", 3),
        ("registers", 6),
        ("half", 7),
        ("wait ss", 12),
        ("wait sy", 13),
        ("spills", 22),
        ("fills", 23),
        ("preamble", 24),
    ],
    others: "COV Count, Early preamble, Instructions with SS sync bit, Instructions with SY sync bit, Last helper instruction, \
             Last interpolation instruction, MOV Count, cat0 instructions, cat1 instructions, cat2 instructions, cat3 instructions, \
             cat4 instructions, cat5 instructions, cat6 instructions, cat7 instructions",
};
/// Of these the driver gives a fraction, a quarter each time.
const CYCLES: [&str; 8] = ["cycles", "arithmetic", "fma", "cvt", "sfu", "varying", "texture", "load/store"];

/// A line of a table, without the cells that nothing is in.
type Row = BTreeMap<String, String>;

impl Family {
    /// What has to be in the table for one part of a program, the `nth` of those that the driver has made.
    fn row(&self, name: &str, part: &str, nth: u64) -> Row {
        let first = numbers_of(&in_frames()[name]) + 100 * nth;
        let numbers = self.columns.iter().map(|(column, which)| {
            let number = first + which;
            let text = match *column {
                // (This driver counts words, of four bytes each.)
                "bytes" if self.plays == "adreno" => (4 * number).to_string(),
                column if CYCLES.contains(&column) => format!("{number}.25"),
                _ => number.to_string(),
            };
            (column.to_string(), text)
        });
        [("program".to_string(), name.to_string()), ("part".to_string(), part.to_string())].into_iter().chain(numbers).collect()
    }

    fn rows(&self, name: &str) -> Vec<Row> {
        let mut parts = if name.contains(".vert") { self.vertex.to_vec() } else { vec![self.fragment] };
        // (The engine has no program for pixels where it counts land. This driver has one then, and says so.)
        if self.plays == "adreno" && name == "land.vert" {
            parts.push("driver's FS");
        }
        parts.iter().zip(0..).map(|(part, nth)| self.row(name, part, nth)).collect()
    }
}

/// Runs the program as `xtask phones` does, for the driver that is made up here, with what that is told.
fn phones(args: &[&str], settings: &[(&str, &str)]) -> Output {
    static DRIVER: OnceLock<PathBuf> = OnceLock::new();
    let driver = DRIVER.get_or_init(|| {
        let real = vulkan_library().expect("this test needs a driver named by ATLAS_VK_LIB or found by the tests");
        build(Shim::Telling, &real)
    });
    let mut phones = Command::new(env!("CARGO_BIN_EXE_phones"));
    phones.args(args).env("ATLAS_VK_LIB", driver).envs(settings.iter().copied());
    phones.output().expect("start the program")
}

/// The table in what it has printed.
fn table(said: &str) -> Vec<Row> {
    let cells = |line: &str| -> Vec<String> {
        let line = line.strip_prefix('|').and_then(|line| line.strip_suffix('|')).unwrap_or_else(|| panic!("not a whole line: {line}"));
        line.split('|').map(|cell| cell.trim().to_string()).collect()
    };
    let mut lines = said.lines().filter(|line| line.starts_with('|')).map(cells);
    let columns = lines.next().unwrap_or_else(|| panic!("no table: {said}"));
    let ruler = lines.next().expect("a line below the names of the columns");
    assert!(ruler.len() == columns.len() && ruler.iter().all(|cell| cell.trim_matches(['-', ':']).is_empty()), "{ruler:?}");
    let row = |cells: Vec<String>| -> Row {
        assert_eq!(cells.len(), columns.len(), "{cells:?}");
        columns.iter().cloned().zip(cells).filter(|(_, cell)| !cell.is_empty()).collect()
    };
    lines.map(row).collect()
}

fn told(ran: &Output) -> (&str, &str) {
    (std::str::from_utf8(&ran.stdout).unwrap(), std::str::from_utf8(&ran.stderr).unwrap())
}

fn assert_table(found: &[Row], expected: &[Row]) {
    for (found, expected) in found.iter().zip(expected) {
        assert_eq!(found, expected);
    }
    assert_eq!(found.len(), expected.len());
}

/// The programs are those that frames need, by name and in the same order each time. Each number is that of the
/// program and the part in its line, and stands below the name that it goes by, whatever the driver calls it.
#[test]
fn e2e_costs_are_those_of_the_programs_that_frames_need() {
    let _gpu = gpu_lock();
    let order = order();
    let different: BTreeSet<u64> = order.iter().map(|name| numbers_of(&in_frames()[name])).collect();
    assert_eq!(different.len(), order.len(), "two programs with the same numbers: `numbers_of` has to be another one");
    assert_eq!(in_frames().len(), order.len());
    for family in [BIFROST, VALHALL, ADRENO] {
        let ran = phones(&["Made-up"], &[("PLAYS", family.plays)]);
        let (said, errors) = told(&ran);
        assert!(ran.status.success() && errors.is_empty(), "{}: {errors}", family.plays);
        assert_eq!(said.lines().next(), Some("Made-up GPU, driver 25.2.8"));
        assert_table(&table(said), &order.iter().flat_map(|name| family.rows(name)).collect::<Vec<_>>());
        let others = said.lines().filter_map(|line| line.strip_prefix("Not in the table: ")).collect::<Vec<_>>();
        assert_eq!(others.join("\n").trim_end_matches('.'), family.others, "{}", family.plays);
    }
}

/// Mesa's compiler for Mali goes down with `line.vert` if it makes two programs of it, and not if it makes one.
/// The table says what there is then, and why. (Two at once: each of them gets its own second try.)
#[test]
fn e2e_what_a_compiler_goes_down_with_gets_a_second_try() {
    let _gpu = gpu_lock();
    let at = |name: &str| numbers_of(&in_frames()[name]).to_string();
    let night = "globe.frag, at night, tier 3";
    let down = format!("{},{}", at("line.vert"), at(night));
    let ran = phones(&["Made-up"], &[("PLAYS", "bifrost"), ("GOES_DOWN_AT", &down)]);
    let (said, errors) = told(&ran);
    assert!(ran.status.success(), "{errors}");
    let expected = order().into_iter().flat_map(|name| match name {
        "line.vert" => vec![BIFROST.row(name, "vertex (2)", 0)],
        "line.frag" => vec![BIFROST.row(name, "fragment (2)", 0)],
        _ if name == night => vec![BIFROST.row(name, "fragment (2)", 0)],
        _ => BIFROST.rows(name),
    });
    assert_table(&table(said), &expected.collect::<Vec<_>>());
    let notes: Vec<&str> = said.lines().filter(|line| line.starts_with("(2)")).collect();
    assert_eq!(notes.len(), 2, "{notes:?}");
    for (note, pipeline) in notes.iter().zip(["line.vert + line.frag", "globe.vert + globe.frag, at night, tier 3"]) {
        assert!(note.starts_with(&format!("(2) The driver cannot make {pipeline} (signal: 6 (SIGABRT)")), "{note}");
        assert!(note.contains("BIFROST_MESA_DEBUG=noidvs"), "{note}");
    }
}

/// Everything else is told, and it ends with an error all the same.
#[test]
fn e2e_a_program_whose_cost_cannot_be_had_is_an_error() {
    let _gpu = gpu_lock();
    let refused = numbers_of(&in_frames()["name.frag"]).to_string();
    let ran = phones(&["Made-up"], &[("PLAYS", "bifrost"), ("REFUSES", &refused)]);
    let (said, errors) = told(&ran);
    assert_eq!((ran.status.code(), errors.trim()), (Some(1), "phones: 1 of the pipelines could not be made"));
    let empty = |name: &str| -> Row { [("program", name), ("part", "(2)")].map(|(a, b)| (a.to_string(), b.to_string())).into() };
    let expected = order().into_iter().flat_map(|name| if NAME.contains(&name) { vec![empty(name)] } else { BIFROST.rows(name) });
    assert_table(&table(said), &expected.collect::<Vec<_>>());
    let why = "vkCreateGraphicsPipelines failed with VkResult -13";
    let note = format!("(2) The driver cannot make name.vert + name.frag ({why}), nor if it is to leave the vertex program whole ({why}).");
    assert_eq!(said.lines().filter(|line| line.starts_with("(2)")).collect::<Vec<_>>(), [note]);
}

#[test]
fn e2e_a_driver_without_costs_and_another_gpu_are_errors() {
    let _gpu = gpu_lock();
    let silent = "Made-up GPU does not say what programs cost: it has no VK_KHR_pipeline_executable_properties";
    for (args, settings, why) in [
        (&["Made-up"][..], &[][..], silent),
        (&["Mali-G52"], &[("PLAYS", "bifrost")], "this is not Mali-G52, but Made-up GPU"),
        (&["Made-up", "GPU"], &[("PLAYS", "bifrost")], "usage: phones [GPU]"),
    ] {
        let ran = phones(args, settings);
        let (said, errors) = told(&ran);
        assert_eq!((ran.status.code(), said), (Some(1), ""), "{args:?}");
        assert_eq!(errors.trim_end(), format!("phones: {why}"));
    }
}

/// An engine that nobody asks makes every pipeline without the flag, on a device without the extension.
#[test]
fn e2e_no_frame_asks_what_programs_cost() {
    let _gpu = gpu_lock();
    let (journal, _undrawn, names) = (journal::record(), undrawn(), a_name());
    let mut engine = engine(SIZE.0, SIZE.1, SDR);
    engine.set_land(Some(&World::with_lines().corners)).unwrap();
    engine.set_names(Some(&names.words)).unwrap();
    engine.set_stars(Some(&a_star())).unwrap();
    few_hills().given_to(&mut engine);
    engine.render(&frame(&names, DAY, 0, SDR)).unwrap();
    let lines = journal.take();
    let of = |command: &str| lines.iter().filter(|line| line.starts_with(&format!("{command}("))).collect::<Vec<_>>();
    let pipelines = of("vkCreateGraphicsPipelines");
    assert_eq!(pipelines.len(), 11, "land in two passes, lines, names and the globe");
    for line in pipelines {
        assert_eq!(line.matches("VkGraphicsPipelineCreateInfo { flags: 0, ").count(), 1, "{line}");
    }
    let [device] = of("vkCreateDevice")[..] else { panic!("one device") };
    assert!(!device.contains("pipeline_executable"), "{device}");
    assert!(!lines.iter().any(|line| line.starts_with("vkGetPipelineExecutable")));
}
