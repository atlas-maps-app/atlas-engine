//! Buildings come and go with all that they need (docs/parts/houses.md): they cost what they say, are not there while
//! none is to be seen, and come through whatever happens to an engine.
#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::{Answer, answer};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{Engine, GpuError, Scene, Settings, build_frame_with, target_format};
use atlas_frame::{
    Features, Frame, HOUSE_WORDS, HOUSES_WORDS, HouseDraw, Layer, MAX_HOUSES, MAX_NAMES, MAX_PACKETS, OutputMode, Sky, TileDraw, View,
};
use atlas_geo::cube::{Tile, to_unit};
use atlas_geo::{Geodetic, Place, WGS84_A, WGS84_B, ecef_to_geodetic, enu_basis, geodetic_to_ecef};
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_math::DVec3;
use atlas_measure::{AllocScope, FrameStats, heap_tracking_active};
use e2e::aurora_reference::magnetic_pole;
use e2e::buildings::Metres;
use e2e::failing::{FAILURE, command, fail_each_call};
use e2e::land::{World, from};
use e2e::life::{SDR, Simple, calls, few_names, live};
use e2e::lines::LINES;
use e2e::northern_lights::NIGHT;
use e2e::osm::Map;
use e2e::street::{Built, build, village};
use e2e::{Rng, decode_rgb8, engine, gpu_lock};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const OUTPUTS: [OutputMode; 4] = [SDR, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq, OutputMode::LinearHdr];
/// On the coast of Norway.
const HERE: (f64, f64) = (60.4, 5.3);

/// A village with roofs of all shapes.
fn there() -> &'static Built {
    static THERE: OnceLock<Built> = OnceLock::new();
    THERE.get_or_init(|| build(&village(Place::from_degrees(HERE.0, HERE.1).unwrap(), 3)))
}

/// One house with a flat roof, at the same place.
fn alone() -> &'static Built {
    static ALONE: OnceLock<Built> = OnceLock::new();
    ALONE.get_or_init(|| {
        let mut map = Map::default();
        let corner = |x: i32, y: i32| {
            let place = Place::from_degrees(HERE.0, HERE.1).unwrap();
            Place::new(place.lat() + 900 * y, place.lon() + 1800 * x).unwrap()
        };
        map.ring(&[corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)], &[("building", "yes"), ("height", "30")]);
        build(&map)
    })
}

/// Near there four tiles of buildings meet.
fn crossing() -> (f64, f64) {
    let here = geodetic_to_ecef(Geodetic::from_degrees(HERE.0, HERE.1, 0.0));
    let at = Tile::seen(to_unit(here), 14).0.at(0.0, 0.0);
    let g = ecef_to_geodetic(at.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
    (g.lat.to_degrees(), g.lon.to_degrees())
}

/// Four houses with domes around that place, one in each of the tiles.
fn apart() -> &'static Built {
    static APART: OnceLock<Built> = OnceLock::new();
    APART.get_or_init(|| {
        let (lat, lon) = crossing();
        let (metres, mut map) = (Metres::around(Place::from_degrees(lat, lon).unwrap()), Map::default());
        for [east, north] in [[-40.0, -40.0], [40.0, -40.0], [40.0, 40.0], [-40.0, 40.0]] {
            let ring = [[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]];
            let ring = ring.map(|[x, y]| metres.place([east + x, north + y]));
            map.ring(&ring, &[("building", "yes"), ("height", "25"), ("roof:shape", "dome"), ("roof:height", "8")]);
        }
        build(&map)
    })
}

/// A look at a place from its south, 250 m away.
fn to_the_north((lat, lon): (f64, f64), size: (u32, u32)) -> View {
    from(lat - 0.0022, lon, 60.0, [0.0, -12.0, 60.0], size)
}

/// At the village.
fn towards(size: (u32, u32)) -> View {
    to_the_north(HERE, size)
}

/// And away from it.
fn away(size: (u32, u32)) -> View {
    from(HERE.0 - 0.0022, HERE.1, 60.0, [180.0, -12.0, 60.0], size)
}

fn frame_of(view: &View, built: Option<&Built>, features: Features, output: OutputMode) -> Frame {
    let world = Simple::with_lines().world;
    let scene = Scene {
        land: features.contains(Features::LAND).then_some(&world.land),
        names: features.contains(Features::NAMES).then_some(&few_names().chosen),
        houses: built.map(|built| &built.houses),
        ..Scene::default()
    };
    let mut frame = Frame::new();
    let features = features.with(Features::BUILDINGS);
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output }).unwrap();
    frame
}

fn give(eng: &mut Engine, built: Option<&Built>) {
    eng.set_depth(built.is_some()).unwrap();
    eng.set_houses(built.map(|built| &built.meshes)).unwrap();
}

/// Each corner takes 8 bytes and each number of one 2. A frame says once what light there is and for each tile where it is,
/// draws a tile once, and once more if some of its roofs are curved. After the first of them it makes nothing.
#[test]
fn e2e_buildings_cost_what_they_say() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let size = (200, 130);
    for output in OUTPUTS {
        for (built, at, seen) in [(there(), HERE, [1, 1]), (alone(), HERE, [1, 0]), (apart(), crossing(), [4, 4])] {
            let mut eng = engine(size.0, size.1, output);
            let has_curved = seen[1] > 0;
            let [bare, frame] = [None, Some(built)].map(|built| frame_of(&to_the_north(at, size), built, Features::ALL, output));
            eng.render(&bare).unwrap();
            let without = live(&eng);
            eng.set_houses(Some(&built.meshes)).unwrap();
            let given = live(&eng);
            let pieces = built.meshes.pieces();
            let numbers: u64 = pieces.iter().map(|piece| u64::from(piece.flat + piece.curved).div_ceil(2) * 4).sum();
            let bytes = 8 * u64::from(built.meshes.corners()) + numbers;
            assert_eq!(bytes, 4 * built.meshes.words().len() as u64);
            let more = given.live_bytes - without.live_bytes;
            assert!((bytes..bytes + 1024).contains(&more), "{more} bytes instead of {bytes}");
            assert_eq!(given.live_allocations - without.live_allocations, 1);
            eng.set_depth(true).unwrap();
            // The globe has another program in this pass, and there is one for flat faces, and one for curved ones.
            let programs = 2 + u32::from(has_curved);
            let first = eng.render(&frame).unwrap();
            assert_eq!(first.pipelines_created, programs, "{output:?}");
            let with = live(&eng);
            let drawn = frame.drawn_houses();
            let (tiles, round) = (drawn.len() as u32, drawn.iter().filter(|house| house.curved).count() as u32);
            assert_eq!([tiles, round], seen, "so many tiles, and so many with curved roofs");
            let of = |house: &HouseDraw| pieces[house.piece as usize].flat + pieces[house.piece as usize].curved;
            let scope = AllocScope::begin();
            for _ in 0..5 {
                eng.render(&frame).unwrap();
            }
            assert_eq!(scope.allocs(), 0, "a frame asks for memory");
            for _ in 0..3 {
                let mut stats = FrameStats::default();
                // (Whoever writes down what is sent needs memory for it.)
                let sent = calls(|| stats = eng.render(&frame).unwrap());
                assert_eq!((stats.pipelines_created, stats.upload_bytes), (0, 0));
                assert_eq!(stats.draw_calls, 1 + tiles + round);
                assert_eq!(stats.vertices, 3 + drawn.iter().map(of).sum::<u32>());
                assert_eq!(stats.pipeline_binds, programs);
                let words = HOUSES_WORDS as u32 + (tiles + round) * HOUSE_WORDS as u32;
                assert_eq!(stats.push_constant_bytes, 80 + 4 * words);
                assert_eq!(stats.push_constant_bytes, frame.push_bytes());
                let count = |name: &str| sent.iter().find(|(command, _)| *command == name).map_or(0, |(_, count)| *count as u32);
                assert_eq!((count("vkCmdDrawIndexed"), count("vkCmdDraw")), (tiles + round, 1));
                assert_eq!((count("vkCmdBindPipeline"), count("vkCmdBindIndexBuffer")), (programs, 1));
            }
            assert_eq!(live(&eng), with, "a frame made something that stayed");
            // Four samples of colour and of depth.
            let pixels = u64::from(size.0 * size.1);
            assert!(with.live_bytes - given.live_bytes < 4 * pixels * (u64::from(target_format(output).1) + 4) + 128 * 1024);
            // They go, and with them the programs that nothing else is drawn with. The globe's goes with the pass.
            eng.set_houses(None).unwrap();
            let own = given.live_objects - without.live_objects;
            assert_eq!(with.live_objects - live(&eng).live_objects, own + programs - 1, "{output:?}: a program is left of them");
            eng.set_depth(false).unwrap();
            assert_eq!(live(&eng), without, "{output:?}: something is left of them");
            assert_eq!(eng.render(&frame).err(), Some(GpuError::FrameMismatch));
            eng.render(&bare).unwrap();
        }
    }
}

/// All that the driver is told about a frame, word for word, but for how much time is left to wait.
fn told(eng: &mut Engine, frame: &Frame) -> Vec<String> {
    let journal = journal::record();
    eng.render(frame).unwrap();
    let without_time = |line: String| match command(&line) {
        "vkWaitForFences" => line.rsplit_once(", ").expect("a time").0.to_string(),
        _ => line,
    };
    journal.take().into_iter().map(without_time).collect()
}

/// Rule 6 for buildings: a picture without one of them is drawn as if there were none on the whole Earth, in every word that
/// the driver is told, on every output and whatever else is in it.
#[test]
fn e2e_buildings_that_are_not_in_the_picture_are_not_there() {
    let _gpu = gpu_lock();
    let (size, world) = ((160, 120), Simple::with_lines().world);
    for output in OUTPUTS {
        for features in [Features::NONE, Features::ALL.with(LINES).with(Features::NAMES)] {
            let [mut eng, mut innocent] = [0; 2].map(|_| {
                let mut eng = engine(size.0, size.1, output);
                if features.contains(Features::LAND) {
                    eng.set_land(Some(&world.corners)).unwrap();
                    eng.set_names(Some(&few_names().words)).unwrap();
                }
                eng
            });
            give(&mut eng, Some(there()));
            let high = from(HERE.0, HERE.1, 9_000.0, [0.0, -90.0, 60.0], size);
            for (what, view) in [("they are behind the viewer", away(size)), ("they are too far below", high)] {
                let [bare, frame] = [None, Some(there())].map(|built| frame_of(&view, built, features, output));
                innocent.render(&bare).unwrap();
                eng.render(&frame).unwrap();
                eng.render(&frame_of(&towards(size), Some(there()), features, output)).unwrap();
                assert_eq!(told(&mut innocent, &bare), told(&mut eng, &frame), "{what}, {output:?}");
                assert!(innocent.pixels() == eng.pixels(), "{what}, {output:?}: another picture");
            }
        }
    }
    // And whoever turns them off has none.
    let view = towards(size);
    let mut frame = Frame::new();
    let scene = Scene { houses: Some(&there().houses), ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features: Features::ALL, tier: 1, output: SDR }).unwrap();
    assert!(frame.drawn_houses().is_empty() && !frame.deep);
}

/// Air [out of a table](../../../docs/parts/atmosphere.md) and buildings do not know of each other. The table is filled before
/// the pass in which something stands too. So everything around the buildings is as an engine draws it that has none, and they are
/// as they are where the globe works the air out for every pixel.
///
/// (A pixel in which a wall ends is partly globe, and there both kinds of air may be a little apart. So it may be as far from the one
/// with the other air as the globe behind it is, and no farther: what is mixed cannot be further apart than what it is mixed of.
/// That holds for light. Of each of the four pictures there are steps, and each may be off by half a one: so it is two steps more.
/// Where a wall fills the pixel nothing is mixed, and nearly all of them are such: there it is one.
/// On Mesa's driver a pixel of the sky may be a step brighter as well if there are four samples for it.)
#[test]
fn e2e_buildings_stand_before_air_out_of_a_table() {
    let _gpu = gpu_lock();
    let (size, world, view) = ((160, 120), Simple::with_lines().world, towards((160, 120)));
    let [mut eng, mut innocent] = [0; 2].map(|_| {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_land(Some(&world.corners)).unwrap();
        eng
    });
    give(&mut eng, Some(there()));
    let picture = |eng: &mut Engine, built, features| {
        eng.render(&frame_of(&view, built, features, SDR)).unwrap();
        decode_rgb8(eng.pixel_layout(), eng.pixels())
    };
    let all = Features::ALL.with(LINES);
    // (It is the first picture of its engine, so nobody else has filled the table.)
    let stands = picture(&mut eng, Some(there()), all.with(Features::AIR_TABLE));
    let bare = picture(&mut innocent, None, all.with(Features::AIR_TABLE));
    let [in_steps, bare_in_steps] = [Some(there()), None].map(|built| picture(&mut eng, built, all));
    let (mut covered, mut same) = (0, 0);
    for pixel in 0..stands.len() {
        let is_covered = in_steps[pixel] != bare_in_steps[pixel];
        for channel in 0..3 {
            let [stands, bare, in_steps, bare_in_steps] =
                [&stands, &bare, &in_steps, &bare_in_steps].map(|picture| picture[pixel][channel]);
            let (right, off) = if is_covered { (in_steps, 2 + bare.abs_diff(bare_in_steps)) } else { (bare, 1) };
            assert!(
                stands.abs_diff(right) <= off,
                "pixel {pixel}, {channel}, covered: {is_covered}: {stands}, not {right}; without buildings {bare}, and {bare_in_steps}"
            );
        }
        covered += usize::from(is_covered);
        same += usize::from(is_covered && (0..3).all(|channel| stands[pixel][channel].abs_diff(in_steps[pixel][channel]) <= 1));
    }
    assert!((1_000..15_000).contains(&covered), "{covered} pixels show buildings");
    println!("{same} of {covered} pixels with buildings are the same with either air, to a step");
    assert!(same * 20 >= covered * 19, "only {same} of {covered} pixels with buildings are the same with either air");
}

#[test]
fn e2e_diag_edges() {
    let _gpu = gpu_lock();
    let (size, world, view) = ((160, 120), Simple::with_lines().world, towards((160, 120)));
    let all = Features::ALL.with(LINES);
    let sets = [
        ("all", all),
        ("no lines", Features::ALL),
        ("no land", all.without(Features::LAND)),
        ("no graticule", all.without(Features::GRATICULE)),
        ("no dither", all.without(Features::DITHER)),
        ("air alone", Features::GLOBE.with(Features::ATMOSPHERE).with(Features::AIR_TABLE).with(Features::BUILDINGS)),
    ];
    for (what, set) in sets {
        let [mut eng, mut innocent] = [0; 2].map(|_| {
            let mut eng = engine(size.0, size.1, SDR);
            eng.set_land(Some(&world.corners)).unwrap();
            eng
        });
        give(&mut eng, Some(there()));
        let picture = |eng: &mut Engine, built, features| {
            eng.render(&frame_of(&view, built, features, SDR)).unwrap();
            decode_rgb8(eng.pixel_layout(), eng.pixels())
        };
        let (table, steps) = (set.with(Features::AIR_TABLE), set.without(Features::AIR_TABLE));
        let stands = picture(&mut eng, Some(there()), table);
        let bare = picture(&mut innocent, None, table);
        let again = picture(&mut eng, Some(there()), table);
        let in_steps = picture(&mut eng, Some(there()), steps);
        let bare_in_steps = picture(&mut eng, None, steps);
        let later = picture(&mut eng, Some(there()), table);
        println!("DIAG {what}: first and second alike {}, first and last {}", stands == again, stands == later);
        let mut counts = [0; 12];
        let mut worst = Vec::new();
        for pixel in 0..stands.len() {
            if in_steps[pixel] == bare_in_steps[pixel] {
                continue;
            }
            let over = (0..3).map(|c| i32::from(stands[pixel][c].abs_diff(in_steps[pixel][c])) - i32::from(bare[pixel][c].abs_diff(bare_in_steps[pixel][c]))).max().unwrap();
            counts[over.clamp(0, 11) as usize] += 1;
            worst.push((over, pixel));
        }
        println!("DIAG {what}: covered pixels by steps too many {counts:?}");
        worst.sort_by(|a, b| b.cmp(a));
        for (over, pixel) in worst.iter().take(7) {
            println!("DIAG   {over} at {}, {}: table {:?} steps {:?} bare {:?} bare in steps {:?}", pixel % 160, pixel / 160, stands[*pixel], in_steps[*pixel], bare[*pixel], bare_in_steps[*pixel]);
        }
    }
}

/// Nor do buildings and northern lights [out of an image](../../../docs/parts/aurora.md) know of each other. Nobody sees the
/// lights through a wall, and beside the walls they are as they are without buildings. A pixel in which a wall ends shows
/// something between the two.
#[test]
fn e2e_buildings_stand_before_northern_lights_out_of_an_image() {
    let _gpu = gpu_lock();
    let size = (216, 162);
    let day = from(HERE.0 - 0.0022, HERE.1, 5.0, [0.0, 10.0, 60.0], size);
    // At midnight the Sun is behind the magnetic pole.
    let (up, pole) = (day.sun_dir, magnetic_pole());
    let night = View { sun_dir: -((up - pole * up.dot(pole)).normalize() + pole * 0.7).normalize(), exposure: NIGHT_EXPOSURE, ..day };
    let mut eng = engine(size.0, size.1, SDR);
    give(&mut eng, Some(there()));
    let mut picture = |view: &View, built: Option<&Built>, lights: bool| {
        let features = NIGHT.with(Features::BUILDINGS);
        let features = if lights { features } else { features.without(Features::AURORA) };
        let scene = Scene { sky: Sky { kp: 7.0, ..Sky::default() }, houses: built.map(|built| &built.houses), ..Scene::default() };
        let mut frame = Frame::new();
        build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output: SDR }).unwrap();
        assert_eq!((frame.deep, frame.aurora.is_some()), (built.is_some(), lights));
        eng.render(&frame).unwrap();
        decode_rgb8(eng.pixel_layout(), eng.pixels())
    };
    // (Again the buildings come first.)
    let [stands, bare] = [Some(there()), None].map(|built| picture(&night, built, true));
    let walls = picture(&night, Some(there()), false);
    let by_day = [Some(there()), None].map(|built| picture(&day, built, false));
    let (mut hidden, mut free) = (0, 0);
    for pixel in 0..stands.len() {
        let is_covered = by_day[0][pixel] != by_day[1][pixel];
        let (seen, sky, wall) = (stands[pixel], bare[pixel], if is_covered { walls[pixel] } else { bare[pixel] });
        let is_right = |c: usize| (sky[c].min(wall[c]).saturating_sub(1)..=sky[c].max(wall[c]).saturating_add(1)).contains(&seen[c]);
        assert!((0..3).all(is_right), "pixel {pixel}, covered: {is_covered}: {seen:?}, {sky:?} without buildings, {wall:?} without lights");
        let is_bright = sky[1] > wall[1].saturating_add(8);
        (hidden, free) = (hidden + u32::from(is_bright && seen == wall), free + u32::from(!is_covered && sky[1] > 40));
    }
    assert!(hidden > 300 && free > 3_000, "{hidden} pixels in which a wall hides the lights, and {free} in which they are to be seen");
}

/// What the driver is told to draw a picture that has everything: first the land's counts, then the buildings, flat faces
/// before curved ones, then the globe behind them, which finds its mask again, and at last the names.
#[test]
fn e2e_buildings_are_drawn_before_all_else() {
    let _gpu = gpu_lock();
    let (size, world) = ((160, 120), Simple::with_lines().world);
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&world.corners)).unwrap();
    eng.set_names(Some(&few_names().words)).unwrap();
    give(&mut eng, Some(there()));
    let mut frame = frame_of(&towards(size), Some(there()), LINES.with(Features::NAMES), SDR);
    // (None of the names is so close.)
    let named = frame_of(&e2e::life::norway(0, size), None, Features::NAMES, SDR);
    assert!(!named.drawn_names().is_empty());
    frame.names = named.names;
    named.drawn_names().iter().for_each(|name| frame.push_name(*name).unwrap());
    eng.render(&frame).unwrap();
    let lines = told(&mut eng, &frame);
    let begin = lines.iter().position(|line| command(line) == "vkCmdBindIndexBuffer").expect("buildings");
    let commands: Vec<&str> = lines[begin - 1..].iter().map(|line| command(line)).collect();
    let (tiles, round) = (frame.drawn_houses().len(), frame.drawn_houses().iter().filter(|house| house.curved).count());
    let mut expected = vec!["vkCmdBindDescriptorSets", "vkCmdBindIndexBuffer", "vkCmdPushConstants"];
    for count in [tiles, round] {
        expected.push("vkCmdBindPipeline");
        expected.extend(["vkCmdPushConstants", "vkCmdDrawIndexed"].repeat(count));
    }
    expected.push("vkCmdBindDescriptorSets");
    expected.extend(["vkCmdBindPipeline", "vkCmdPushConstants", "vkCmdDraw"]);
    assert_eq!(commands[..expected.len()], expected);
    // The set of the land is the one that its lines have been drawn with, and the last program is that for names.
    let sets: Vec<&String> = lines.iter().filter(|line| command(line) == "vkCmdBindDescriptorSets").collect();
    assert_eq!(sets.len(), 4, "{sets:#?}");
    assert!(sets[0] == sets[2] && sets[1] != sets[0] && sets[3] != sets[0] && sets[3] != sets[1], "{sets:#?}");
}

/// A frame shows the buildings that the engine has, or none.
#[test]
fn e2e_a_frame_with_other_buildings_is_refused() {
    let _gpu = gpu_lock();
    let size = (96, 64);
    let mut eng = engine(size.0, size.1, SDR);
    let frame = || frame_of(&towards(size), Some(there()), Features::NONE, SDR);
    let refused = |eng: &mut Engine, what: &str, change: &dyn Fn(&mut Frame), expected: Option<GpuError>| {
        let mut wrong = frame();
        change(&mut wrong);
        for prepares in [true, false] {
            let sent = calls(|| {
                let got = if prepares { eng.prepare(&wrong).err() } else { eng.render(&wrong).err() };
                match &expected {
                    Some(_) => assert_eq!(got, expected, "{what}"),
                    None => assert!(matches!(got, Some(GpuError::InvalidArgument(_))), "{what}: {got:?}"),
                }
            });
            let made = sent.iter().any(|(name, _)| name.starts_with("vkCreate") || *name == "vkQueueSubmit");
            assert!(!made, "{what}: {sent:?}");
        }
    };
    let as_it_is = |_: &mut Frame| {};
    refused(&mut eng, "no buildings and no depth", &as_it_is, Some(GpuError::FrameMismatch));
    eng.set_depth(true).unwrap();
    refused(&mut eng, "no buildings", &as_it_is, Some(GpuError::FrameMismatch));
    eng.set_houses(Some(&alone().meshes)).unwrap();
    refused(&mut eng, "other buildings", &as_it_is, Some(GpuError::FrameMismatch));
    eng.set_houses(Some(&there().meshes)).unwrap();
    // The same frame with one of its draws changed.
    let changed = |change: &dyn Fn(&mut HouseDraw)| {
        let mut again = frame();
        let (houses, mut each) = (again.houses, again.drawn_houses().to_vec());
        change(&mut each[0]);
        let packets = again.packets().to_vec();
        let target = again.target;
        again.reset();
        (again.houses, again.target) = (houses, target);
        packets.iter().for_each(|packet| again.push(*packet).unwrap());
        each.iter().for_each(|house| again.push_house(*house).unwrap());
        again
    };
    eng.render(&changed(&|_| {})).unwrap();
    let nan = f32::NAN.to_bits();
    refused(&mut eng, "a tile that is none", &|frame| *frame = changed(&|house| house.piece = 10_000), None);
    refused(&mut eng, "a curved roof that is none", &|frame| *frame = changed(&|house| house.curved = !house.curved), None);
    refused(&mut eng, "a place that is none", &|frame| *frame = changed(&|house| house.push[4] = nan), None);
    refused(&mut eng, "light that is none", &|frame| frame.houses.push[2] = f32::INFINITY.to_bits(), None);
    refused(&mut eng, "the globe's program", &|frame| frame.houses.key = frame.packets()[0].key, None);
    refused(&mut eng, "a curve that does not exist", &|frame| frame.houses.key.spec[2] = 3, None);
    refused(&mut eng, "steps of no output", &|frame| (frame.houses.key.spec[3], frame.houses.key.spec[4]) = (1, 100), None);
    refused(&mut eng, "a frame in which nothing stands", &|frame| frame.deep = false, None);
    eng.render(&frame()).unwrap();
}

/// All corners that a frame draws are numbers of 32 bits. The most that buildings can have count with those of the land, but
/// only where there are some.
#[test]
fn e2e_buildings_count_with_the_corners_of_the_land() {
    let _gpu = gpu_lock();
    // (That of the program: only so do so many corners fit into a frame.)
    let (size, world) = ((96, 64), World::with_lines());
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&world.corners)).unwrap();
    give(&mut eng, Some(there()));
    let [ground, near] = [None, Some(&there().houses)].map(|houses| {
        let scene = Scene { land: Some(&world.land), houses, ..Scene::default() };
        let features = Features::BUILDINGS.with(Features::LAND).with(Features::LAKES).with(Features::ICE);
        let mut frame = Frame::new();
        build_frame_with(&mut frame, &towards(size), &scene, &Settings { features, tier: 0, output: SDR }).unwrap();
        frame
    });
    assert!(ground.drawn_houses().is_empty() && !near.drawn_houses().is_empty());
    let all = world.corners.words().len() as u64;
    // A frame that draws the whole land over and over again, until it has so many corners, with buildings or without.
    let crowded = |mut left: u64, has_houses: bool| {
        let from = if has_houses { &near } else { &ground };
        let mut frame = Frame::new();
        (frame.target, frame.land, frame.houses, frame.deep) = (from.target, from.land, from.houses, from.deep);
        for layer in [Layer::Land, Layer::Lakes, Layer::Ice].into_iter().flat_map(|layer| [layer; 128]) {
            // (None has a single corner.)
            let count = left.min(all) - u64::from(left == all + 1);
            left -= count;
            if count > 0 {
                let push = from.tiles()[0].push;
                frame.push_tile_of(layer, TileDraw { first: 0, count: count as u32, push }).unwrap();
            }
        }
        assert_eq!(left, 0, "so many corners do not fit");
        from.packets().iter().for_each(|packet| frame.push(*packet).unwrap());
        from.drawn_houses().iter().for_each(|house| frame.push_house(*house).unwrap());
        frame
    };
    let names = 6 * 65 * MAX_NAMES as u64;
    // (A triangle covers land, one ice, and one is for no line, which a frame in motion has where none is in sight.)
    let most = (u64::from(u32::MAX) - names) / 3 - 3 - MAX_PACKETS as u64;
    // (Eight numbers for each of 65,535 corners.)
    let of_houses = (MAX_HOUSES as u64 * 8 * 65_535).div_ceil(3);
    let mut answer_to = |frame: &Frame| {
        // (The driver never hears of those that fit: it would draw for hours.)
        let _answer = answer(&[Answer { command: "vkBeginCommandBuffer", after: 0, times: 1, result: FAILURE, done: false }]);
        eng.render(frame).err().unwrap()
    };
    let is_refused = |error| matches!(error, GpuError::InvalidArgument(_));
    assert!(is_refused(answer_to(&crowded(most + 1, false))) && is_refused(answer_to(&crowded(most - of_houses + 1, true))));
    assert_eq!(answer_to(&crowded(most - of_houses, true)), GpuError::Vk { call: "vkBeginCommandBuffer", result: FAILURE });
}

/// Every call that buildings and their first picture consist of fails once. Nothing is left behind. Without the images of
/// the pass they stand in the engine goes on, and without anything else that a frame needs it does not.
#[test]
fn e2e_buildings_that_fail_anywhere_leave_nothing_behind() {
    let _gpu = gpu_lock();
    let size = (96, 64);
    let [bare, frame] = [None, Some(alone())].map(|built| frame_of(&towards(size), built, Features::NONE, SDR));
    let mut eng = engine(size.0, size.1, SDR);
    eng.render(&bare).unwrap();
    let without = eng.pixels().to_vec();
    give(&mut eng, Some(alone()));
    eng.render(&frame).unwrap();
    let right = eng.pixels().to_vec();
    assert!(right != without);
    drop(eng);
    let failed = fail_each_call("giving buildings to an engine", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_depth(true).unwrap();
        eng.render(&bare).unwrap();
        let (before, there) = (journal.take(), live(&eng));
        let given = eng.set_houses(Some(&alone().meshes));
        let calls = [before, journal.take()];
        if let Some(line) = failing {
            let expected = match command(line) {
                "vkGetDeviceProcAddr" => format!("MissingCommand({})", line.split(", ").nth(1).unwrap().trim_end_matches(')')),
                command => format!("Vk {{ call: {command:?}, result: {FAILURE} }}"),
            };
            assert_eq!(format!("{:?}", given.unwrap_err()), expected, "{line}");
            assert_eq!(live(&eng), there, "{line}: something is left");
            eng.set_houses(Some(&alone().meshes)).unwrap_or_else(|e| panic!("{e} after {line}"));
        }
        eng.render(&frame).unwrap();
        assert!(eng.pixels() == &right[..], "another picture");
        calls
    });
    // What the bindings are made of, a buffer and its memory.
    assert!(failed >= 7, "{failed} calls");
    let failed = fail_each_call("the first picture with buildings", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
        give(&mut eng, Some(alone()));
        eng.render(&bare).unwrap();
        let before = journal.take();
        let first = eng.render(&frame);
        let calls = [before, journal.take()];
        match (failing, first) {
            (None, first) => assert_eq!(first.unwrap().draw_calls, 2),
            (Some(line), Err(GpuError::NoDepth)) => {
                // As an application does it: without them, until somebody asks for them again.
                give(&mut eng, None);
                eng.render(&bare).unwrap_or_else(|e| panic!("{e} after {line}"));
                assert!(eng.pixels() == &without[..], "another picture after {line}");
                give(&mut eng, Some(alone()));
                eng.render(&frame).unwrap_or_else(|e| panic!("{e} after {line}"));
                assert!(eng.pixels() == &right[..], "another picture after {line}");
            }
            (Some(line), Err(_)) => assert_eq!(eng.render(&bare).err(), Some(GpuError::Failed), "{line}"),
            (Some(line), Ok(_)) => panic!("went on without {line}"),
        }
        calls
    });
    assert!(failed >= 16, "{failed} calls");
}

/// Buildings come and go, others take their place, land and names come and go, and the picture gets another size, in any
/// order: every picture is the one of an engine that has never had anything else, and nothing is left at the end.
#[test]
fn e2e_buildings_land_and_names_come_and_go_in_any_order() {
    let _gpu = gpu_lock();
    let sizes = [(160, 120), (200, 90)];
    let world: &World = Simple::with_lines().world;
    // Which buildings, whether there is land, whether there are names, and which size.
    type Now = [usize; 4];
    let which = |now: &Now| [None, Some(there()), Some(alone())][now[0]];
    let set = |eng: &mut Engine, part: usize, now: &Now| match part {
        0 => give(eng, which(now)),
        1 => eng.set_land((now[1] == 1).then_some(&world.corners)).unwrap(),
        2 => eng.set_names((now[2] == 1).then_some(&few_names().words)).unwrap(),
        _ => eng.resize(sizes[now[3]].0, sizes[now[3]].1).unwrap(),
    };
    let picture = |eng: &mut Engine, now: &Now| {
        let land = if now[1] == 1 { LINES } else { Features::NONE };
        let features = if now[2] == 1 { land.with(Features::NAMES) } else { land };
        eng.render(&frame_of(&towards(sizes[now[3]]), which(now), features, SDR)).unwrap();
        eng.pixels().to_vec()
    };
    let mut right = BTreeMap::new();
    let (mut eng, mut now, mut rng) = (engine(sizes[0].0, sizes[0].1, SDR), [0; 4], Rng(0x6875));
    picture(&mut eng, &now);
    let settled = live(&eng);
    for step in 0..160 {
        let part = (rng.next_u64() % 4) as usize;
        now[part] = (now[part] + 1 + (part == 0 && rng.unit() < 0.5) as usize) % if part == 0 { 3 } else { 2 };
        set(&mut eng, part, &now);
        // (Now and then two changes follow each other without a picture in between.)
        if step % 5 == 0 {
            continue;
        }
        let expected = right.entry(now).or_insert_with(|| {
            let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
            (0..4).for_each(|part| set(&mut eng, part, &now));
            picture(&mut eng, &now)
        });
        assert!(&picture(&mut eng, &now) == expected, "step {step}: another picture of {now:?}");
    }
    assert!(right.len() > 18, "only {} of 24 have been there", right.len());
    now = [0; 4];
    (0..4).for_each(|part| set(&mut eng, part, &now));
    assert_eq!(live(&eng), settled, "something is left of what came and went");
}

/// An engine that was told what will come in sight makes nothing when it does.
#[test]
fn e2e_the_first_building_in_sight_is_not_late() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, SDR);
    give(&mut eng, Some(there()));
    let seen = |view: &View| frame_of(view, Some(there()), Features::ALL, SDR);
    eng.render(&seen(&away(size))).unwrap();
    // From above, as an application does it that knows no more than that there are some.
    let place = atlas_geo::ecef_to_geodetic(there().houses.somewhere());
    let above = atlas_camera::Camera::from_geodetic(Geodetic { height: 500.0, ..place }, 0.0, -std::f64::consts::FRAC_PI_2, 0.0, 1.0);
    // (It is over the village, looking down.)
    let (_, _, up) = enu_basis(place.lat, place.lon);
    assert!(above.forward().dot(up) < -0.999_999);
    assert_eq!(eng.prepare(&seen(&View { camera: above, ..away(size) })), Ok(3));
    let stats = eng.render(&seen(&towards(size))).unwrap();
    assert!(stats.pipelines_created == 0 && stats.draw_calls > 1, "{stats:?}");
    // (It has made the images of its size. From now on nothing is made.)
    let made = live(&eng);
    eng.render(&seen(&towards(size))).unwrap();
    assert_eq!(live(&eng), made);
}
