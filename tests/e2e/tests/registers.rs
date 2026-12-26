//! How many numbers the programs of the GPU keep at a time (`e2e::registers`, docs/PHONES.md). A phone's GPU has
//! few registers. A program that needs more of them than there are writes numbers to memory and reads them
//! again, and that takes most of its time then.

#![forbid(unsafe_code)]

use atlas_engine::shaders_gen::{ENLARGE_FRAG, ENLARGE_VERT};
use atlas_frame::{Features, OutputMode};
use atlas_globe::shaders_gen::{AIR_TABLE_FRAG, AIR_TABLE_VERT, GLOBE_FRAG, GLOBE_VERT};
use atlas_globe::{MAX_TIER, aurora, pipeline_key};
use atlas_ground::shaders_gen::{GROUND_FRAG, GROUND_VERT};
use atlas_houses::shaders_gen::{HOUSE_FRAG, HOUSE_VERT};
use atlas_land::paint;
use atlas_land::shaders_gen::{COVER_FRAG, COVER_VERT, LAND_VERT, LINE_FRAG, LINE_VERT};
use atlas_names::shaders_gen::{NAME_FRAG, NAME_TURNED_FRAG, NAME_TURNED_VERT, NAME_VERT};
use e2e::registers::{Half, judge, most_alive, most_alive_in};
use e2e::spirv::Module;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const WITH_AIR: &str = "globe.frag with air";
const WITH_TABLE: &str = "globe.frag with air out of a table";
const WITH_LIGHTS: &str = "globe.frag with northern lights";
const OUT_OF_AN_IMAGE: &str = "globe.frag with northern lights out of an image";
const STEPS_AND_AN_IMAGE: &str = "globe.frag with air in steps and northern lights out of an image";
const ON_A_SURFACE: &str = "globe.frag on a surface of the ground";
const WITH_COVER: &str = "globe.frag with what covers the ground";
const WITH_PHOTOS: &str = "globe.frag with photos of the ground";
const FILLS_IMAGE: &str = "globe.frag that fills the image of northern lights";
const CORNERS_WITH_TABLE: &str = "globe.vert with air out of a table";
const CORNERS_OF_IMAGE: &str = "globe.vert that fills the image of northern lights";

/// The programs that keep so much that there may be no room for two corners or pixels side by side, and how much. None
/// of them gets worse from here on, and one that gets better is to be written down as that. (What Mesa's compiler for
/// a Mali-G52 and a G610 makes of them is in docs/PHONES.md.)
const EXCEPTIONS: [(&str, usize); 17] = [
    // Where a point of light is, how large and how bright, and the same of the Moon's glare. (There is room for two on
    // both. Without points it keeps 6. When it had 32 there was room for one in the second half that Mesa makes of it.)
    ("globe.vert", 27),
    // With light and shadow on the ground, land and the graticule. Without light and shadow it keeps 27, where it goes
    // through the rows of a pixel on the Moon (then there is room for two on the G52), and without that 25, where it
    // works out the longitude and the latitude of a place for the graticule.
    ("globe.frag", 28),
    // At every step on the way through the air it works out how deep that is towards the sun or the Moon. The ray is
    // kept for it, what came together so far, and how the light of both turns into the ray. (Without a Moon 39. When
    // it went to the sun in steps, too, and kept the light on the ground, it was 53.)
    (WITH_AIR, 43),
    // With a table the air costs no loop, and is read when all of the ground is done. So all that is kept for it on the
    // ground is where in the table that is, where in that of the Moon's light, and how long the way is. (Read before the ground,
    // with all that came out of it kept, it was 34.)
    (WITH_TABLE, 32),
    // Where in both tables which ray is, which is worked out for the corners: once for a picture, and for each star.
    (CORNERS_WITH_TABLE, 31),
    // Where it looks for curtains and rays between two steps on the way through the lights. (When these came last, and
    // the ground and the air had to be kept for them, it was 74.)
    (WITH_LIGHTS, 56),
    // On the same way: how far away the ground is, and that it is a surface.
    (ON_A_SURFACE, 58),
    // The same. Where a photo is looked for it keeps far less than on the way through the lights.
    (WITH_PHOTOS, 58),
    // The same way through the lights, with nothing to keep for a picture.
    (FILLS_IMAGE, 54),
    // As with a table of the air alone: the image is read last. (Until 2026-12-25 it asked the image how large it is, and it was 34.)
    (OUT_OF_AN_IMAGE, 32),
    // As with air in steps alone. There are pictures of this kind since 2026-12-25: where the
    // ground has a surface, or somebody has switched the table off.
    (STEPS_AND_AN_IMAGE, 43),
    // Where cells are large it reads four of them at a time, and keeps which classes the nearest have, how near these are and how much
    // each class has so far. That is 33, and all that is kept for what comes after the land. (While all sixteen cells
    // were kept until the end it was 87.)
    (WITH_COVER, 50),
    // At every step along a ray: where that is and how the sun stands to it, how deep the air is above its beginning,
    // and what came together so far. It runs for no more than the 6,144 texels of a table, and not for every picture.
    ("air_table.frag", 49),
    // What is the same for all of these rays, worked out for the three corners of a table.
    ("air_table.vert", 21),
    // On a side of a tile whose neighbour is coarser a corner lies on that one's edge: it works out both ends of that,
    // and keeps the first while it is at the second. (There is room for two on both.)
    ("land.vert", 32),
    // Both ends of an edge, and the planes that cut it off at the sides of the picture. (It was 81 while it picked
    // from arrays.)
    ("line.vert", 50),
    // It works out four distances at a time, and how each changes from pixel to pixel. (There is room for two on both.)
    ("line.frag", 38),
];

/// What each half of a program for corners keeps where that is most: the one that says where a corner is, and the one
/// that says the rest. Compilers for Arm's GPUs make two programs of every one, and each has to find room by itself. As
/// above, one that gets better is to be written down as that.
const HALVES: [(&str, [usize; 2]); 12] = [
    // It hands on sixteen numbers that are the same for all of a table: it has three corners.
    ("air_table.vert", [8, 21]),
    ("cover.vert", [2, 0]),
    // A triangle over all of the picture, and where in the smaller world its corners are.
    ("enlarge.vert", [2, 2]),
    // (When the glare of the Moon and light and shadow on the ground had met in it the second one kept 32, and a G52 had
    // one thread for it. Since then what is handed on is said last.)
    ("globe.vert", [25, 23]),
    // It says how large the image is, in texels.
    (CORNERS_OF_IMAGE, [2, 4]),
    // Where in both tables of the air which ray is. (So a G52 has one thread for it, and a G610 as well: that counts for
    // stars. Without them there are three corners.)
    (CORNERS_WITH_TABLE, [25, 43]),
    // Where a corner is and nothing else.
    ("ground.vert", [14, 16]),
    ("house.vert", [5, 20]),
    // It hands nothing on.
    ("land.vert", [32, 0]),
    ("line.vert", [50, 50]),
    ("name.turned.vert", [16, 17]),
    ("name.vert", [16, 17]),
];

/// Every program that the engine gives to a driver, and how many numbers it keeps: of all the ways in which it
/// is cut, the most.
fn programs() -> &'static [(&'static str, usize)] {
    static PROGRAMS: OnceLock<Vec<(&'static str, usize)>> = OnceLock::new();
    PROGRAMS.get_or_init(count_all)
}

/// Programs by their names, each with the most that one of its kinds keeps.
type Most = BTreeMap<&'static str, usize>;

fn count(most: &mut Most, name: &'static str, program: &[u32]) {
    let keeps = most_alive(program).unwrap_or_else(|e| panic!("{name}: {e}"));
    let most = most.entry(name).or_insert(keeps);
    *most = keeps.max(*most);
}

fn count_all() -> Vec<(&'static str, usize)> {
    let mut most = Most::new();
    let whole: [(&'static str, &[u32]); 10] = [
        ("air_table.vert", &AIR_TABLE_VERT),
        ("air_table.frag", &AIR_TABLE_FRAG),
        ("land.vert", &LAND_VERT),
        ("ground.vert", &GROUND_VERT),
        ("ground.frag", &GROUND_FRAG),
        ("cover.vert", &COVER_VERT),
        ("name.vert", &NAME_VERT),
        ("name.frag", &NAME_FRAG),
        ("enlarge.vert", &ENLARGE_VERT),
        ("enlarge.frag", &ENLARGE_FRAG),
    ];
    for (name, program) in whole {
        count(&mut most, name, program);
    }
    // For a land without roads, and for one with some.
    for (name, program) in [("line.vert", &LINE_VERT[..]), ("line.frag", &LINE_FRAG)] {
        let mut room = vec![0; program.len()];
        for has_roads in [0, 1] {
            count(&mut most, name, atlas_spirv::cut(program, &[has_roads], &mut room).unwrap());
        }
    }
    // As long as the longest of those that are cut here.
    let mut room = vec![0; COVER_FRAG.len().max(NAME_TURNED_VERT.len()).max(NAME_TURNED_FRAG.len())];
    for paint in [paint::LAND_ALONE, paint::LAND, paint::ICE] {
        count(&mut most, "cover.frag", atlas_spirv::cut(&COVER_FRAG, &[paint.to_bits()], &mut room).unwrap());
    }
    // Those of names on a phone whose display is turned by one, two or three quarters.
    for quarters in 1..=3 {
        count(&mut most, "name.turned.vert", atlas_spirv::cut(&NAME_TURNED_VERT, &[quarters], &mut room).unwrap());
        count(&mut most, "name.turned.frag", atlas_spirv::cut(&NAME_TURNED_FRAG, &[quarters], &mut room).unwrap());
    }

    for (corners, pixels) in houses() {
        count(&mut most, "house.vert", &corners);
        count(&mut most, "house.frag", &pixels);
    }

    // The globe's, with every set of parts that makes others of them. (With what covers the ground these are as many again. All else
    // that is on the land comes after it and is done when it begins. So there these are all on, or all off.)
    let on_land = [Features::ICE, Features::RIVERS, Features::BORDERS, Features::ROADS].into_iter().fold(Features::NONE, Features::with);
    let covered = (0..1 << 17).filter(|set| [0, on_land.0].contains(&(set & on_land.0))).map(|set| Features(set | Features::COVER.0));
    let mut keys = BTreeSet::new();
    // (On a surface of the ground there is no land yet, and no table of the air.)
    let on_a_surface = |features: &Features| !features.contains(Features::LAND) && !features.contains(Features::AIR_TABLE);
    let on_a_ground = [Features::GROUND, Features::GROUND.with(Features::PHOTOS)];
    let surfaces = (0..1 << 17).map(Features).filter(on_a_surface).flat_map(|features| on_a_ground.map(|ground| features.with(ground)));
    let sets: Vec<Features> = (0..1 << 17)
        .map(Features)
        .chain(surfaces)
        .chain(covered)
        .filter(|features| keys.insert(pipeline_key(*features, 0, OutputMode::SdrSrgb).spec))
        .collect();
    for switch in [&GLOBE_VERT[..], &GLOBE_FRAG].iter().flat_map(|program| Module::parse(program).unwrap().switches()) {
        let values: BTreeSet<u32> = keys.iter().map(|key| key[switch as usize]).collect();
        assert_eq!(values, [0, 1].into(), "setting {switch} is never on, or never off, in all these programs");
    }
    let outputs = [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::Hdr10Pq, OutputMode::SdrSrgb10];
    let globe = std::thread::scope(|scope| {
        let sets = &sets;
        outputs.map(|output| scope.spawn(move || count_globe(sets, output))).map(|thread| thread.join().unwrap())
    });
    for (name, keeps) in globe.into_iter().flatten() {
        let most = most.entry(name).or_insert(keeps);
        *most = keeps.max(*most);
    }
    most.into_iter().collect()
}

/// Those of buildings, with air and without, for flat faces and for curved ones, on every output.
fn houses() -> Vec<(Vec<u32>, Vec<u32>)> {
    let mut all = Vec::new();
    for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::Hdr10Pq, OutputMode::SdrSrgb10] {
        for features in [Features::NONE, Features::ATMOSPHERE].map(|air| air.with(Features::DITHER)) {
            let flat = atlas_houses::pipeline_key(features, output);
            all.extend([flat, atlas_houses::curved(flat)].map(|key| {
                let cut = |program: &[u32]| {
                    atlas_spirv::cut(program, &key.spec[..key.spec_len as usize], &mut vec![0; program.len()]).unwrap().to_vec()
                };
                (cut(&HOUSE_VERT), cut(&HOUSE_FRAG))
            }));
        }
    }
    all
}

/// The globe's two programs for one output, each set of parts at another tier in its turn. (That is a number of
/// steps, and no other program.)
fn count_globe(sets: &[Features], output: OutputMode) -> Most {
    let (mut most, mut corners, mut room) = (Most::new(), BTreeSet::new(), vec![0; GLOBE_FRAG.len()]);
    for (nth, features) in sets.iter().enumerate() {
        let key = pipeline_key(*features, nth as u8 % (MAX_TIER + 1), output);
        let settings = &key.spec[..key.spec_len as usize];
        // To the one for corners most sets are the same, and to a pixel a star is what a planet is.
        let vert = atlas_spirv::cut(&GLOBE_VERT, settings, &mut room).unwrap();
        let table = features.contains(Features::ATMOSPHERE.with(Features::AIR_TABLE));
        if corners.insert(vert.to_vec()) {
            count(&mut most, if table { CORNERS_WITH_TABLE } else { "globe.vert" }, vert);
        }
        if !features.contains(Features::STARS) {
            let covered = features.contains(Features::LAND.with(Features::COVER));
            let name = match features {
                _ if features.contains(Features::GROUND.with(Features::PHOTOS)) => WITH_PHOTOS,
                _ if features.contains(Features::GROUND) => ON_A_SURFACE,
                _ if features.contains(Features::AURORA) => WITH_LIGHTS,
                _ if covered => WITH_COVER,
                _ if table => WITH_TABLE,
                _ if features.contains(Features::ATMOSPHERE) => WITH_AIR,
                _ => "globe.frag",
            };
            count(&mut most, name, atlas_spirv::cut(&GLOBE_FRAG, settings, &mut room).unwrap());
            // And the same with an image of the aurora. To corners it is no other program.
            if features.contains(Features::AURORA) {
                let key = aurora::out_of_an_image(key);
                let name = match features.contains(Features::ATMOSPHERE) && !table {
                    _ if covered => WITH_COVER,
                    _ if features.contains(Features::GROUND.with(Features::PHOTOS)) => WITH_PHOTOS,
                    true => STEPS_AND_AN_IMAGE,
                    false => OUT_OF_AN_IMAGE,
                };
                count(&mut most, name, atlas_spirv::cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize], &mut room).unwrap());
            }
        }
    }
    for (name, program) in [(CORNERS_OF_IMAGE, &GLOBE_VERT[..]), (FILLS_IMAGE, &GLOBE_FRAG)] {
        count(&mut most, name, atlas_spirv::cut(program, &aurora::FILLER.spec[..aurora::FILLER.spec_len as usize], &mut room).unwrap());
    }
    most
}

/// Both halves of every program for corners, of all the ways in which it is cut the most.
fn halves() -> BTreeMap<&'static str, [usize; 2]> {
    let mut most = BTreeMap::new();
    let mut count = |name: &'static str, program: &[u32]| {
        let keeps = [Half::Place, Half::Rest].map(|half| most_alive_in(half, program).unwrap_or_else(|e| panic!("{name}: {e}")));
        let most = most.entry(name).or_insert(keeps);
        *most = [0, 1].map(|half| keeps[half].max(most[half]));
    };
    let whole: [(&'static str, &[u32]); 6] = [
        ("air_table.vert", &AIR_TABLE_VERT),
        ("land.vert", &LAND_VERT),
        ("cover.vert", &COVER_VERT),
        ("name.vert", &NAME_VERT),
        ("ground.vert", &GROUND_VERT),
        ("enlarge.vert", &ENLARGE_VERT),
    ];
    whole.into_iter().for_each(|(name, program)| count(name, program));
    let mut room = vec![0; GLOBE_VERT.len().max(NAME_TURNED_VERT.len()).max(LINE_VERT.len())];
    // For a land without roads, and for one with some.
    for has_roads in [0, 1] {
        count("line.vert", atlas_spirv::cut(&LINE_VERT, &[has_roads], &mut room).unwrap());
    }
    for quarters in 1..=3 {
        count("name.turned.vert", atlas_spirv::cut(&NAME_TURNED_VERT, &[quarters], &mut room).unwrap());
    }
    count(CORNERS_OF_IMAGE, atlas_spirv::cut(&GLOBE_VERT, &aurora::FILLER.spec[..aurora::FILLER.spec_len as usize], &mut room).unwrap());
    houses().iter().for_each(|(corners, _)| count("house.vert", corners));
    // (Of the settings only those count that the program knows. One is the light that nobody sees any more, a number.)
    let known: Vec<usize> = Module::parse(&GLOBE_VERT).unwrap().switches().into_iter().map(|switch| switch as usize).collect();
    let mut kinds = BTreeSet::new();
    for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::Hdr10Pq, OutputMode::SdrSrgb10] {
        for features in (0..1 << 17).map(Features) {
            let key = pipeline_key(features, 0, output);
            if kinds.insert((output as u32, known.iter().map(|switch| key.spec[*switch]).collect::<Vec<_>>())) {
                let name = if atlas_globe::reads_air_table(&key) { CORNERS_WITH_TABLE } else { "globe.vert" };
                count(name, atlas_spirv::cut(&GLOBE_VERT, &key.spec[..key.spec_len as usize], &mut room).unwrap());
            }
        }
    }
    most
}

/// The programs that the engine carries, as [`files`] has them, of other crates and its own. (That of the panel is in debug builds only.)
fn carried() -> BTreeSet<String> {
    let lines = include_str!("../../../crates/atlas_engine/src/packed.rs").lines();
    let named = lines.filter_map(|line| line.trim().split_once(" = "));
    let of_all = named.filter(|(_, from)| from.starts_with("atlas_") || from.starts_with("crate::shaders_gen"));
    of_all.map(|(name, _)| name.to_lowercase().replace('_', ".")).collect()
}

/// Which programs these names are of. (With dots only: `packed.rs` cannot say where one is in a name.)
fn files(names: &[&str]) -> BTreeSet<String> {
    names.iter().filter_map(|name| name.split(' ').next()).map(|file| file.replace('_', ".")).collect()
}

/// A program as docs/PHONES.md calls it.
fn in_the_document(name: &str) -> String {
    name.split_once(' ').map_or(format!("`{name}`"), |(file, with)| format!("`{file}` {with}"))
}

/// These are all programs for corners that the engine has, and the document has the same numbers.
#[test]
fn e2e_each_half_of_a_program_for_corners_keeps_what_is_written_down() {
    assert_eq!(halves().into_iter().collect::<Vec<_>>(), HALVES, "(docs/PHONES.md, \"How many numbers a program keeps\")");
    let of_corners = carried().into_iter().filter(|name| name.ends_with(".vert"));
    assert_eq!(of_corners.collect::<BTreeSet<_>>(), files(&HALVES.map(|(name, _)| name)), "a program that is not counted");
    let said = include_str!("../../../docs/PHONES.md");
    for (name, [place, rest]) in HALVES {
        let line = format!("| {} | {place} | {rest} | ", in_the_document(name));
        assert!(said.contains(&line), "docs/PHONES.md does not say: {line}");
    }
}

#[test]
fn e2e_no_program_keeps_more_than_a_phone_has_room_for() {
    let programs = programs();
    let wrong = judge(programs, &EXCEPTIONS);
    assert!(wrong.is_empty(), "{} (docs/PHONES.md, \"How many numbers a program keeps\")", wrong.join("\n"));

    // These are all that the engine has.
    assert_eq!(files(&programs.iter().map(|(name, _)| *name).collect::<Vec<_>>()), carried(), "a program that is not counted");
}

/// The document has the same numbers.
#[test]
fn e2e_the_document_says_how_much_every_program_keeps() {
    let said = include_str!("../../../docs/PHONES.md");
    let line = |(name, keeps): &(&str, usize)| format!("| {} | {keeps} | ", in_the_document(name));
    let missing: Vec<String> = programs().iter().map(line).filter(|line| !said.contains(line)).collect();
    assert!(missing.is_empty(), "docs/PHONES.md does not say:\n{}", missing.join("\n"));
}
