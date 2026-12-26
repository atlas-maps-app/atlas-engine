//! What the programs of the GPU cost on phones: the work of the program `phones`, which `xtask phones`
//! starts once for each GPU (docs/PHONES.md).
//!
//! An engine is given one frame after the other, each with other parts in it. For every pipeline that it
//! makes for them the driver is asked what its compiler has made of the programs
//! (`atlas_vk::trace::costs`), and a table says so. They are the engine's own pipelines: the same programs,
//! cut in the same way, in the same passes and states as in a window.
//!
//! A compiler can go down with a program, and it takes the whole process with it. So the pipelines are made
//! in a process of their own. If that does not come back, its last words say which programs it was at, and
//! another one begins again without those. They get a second try by themselves, in another way
//! ([`WHOLE`]).

use crate::land::World;
use crate::life::{above, covered, few_hills, few_patches};
use crate::names::{Named, made_up};
use crate::sky::stars_of;
use crate::street;
use crate::vulkan_library;
use atlas_engine::vulkan_trace::answers::{Answer, Report, answer, change_programs, change_reports};
use atlas_engine::vulkan_trace::costs::{self, News, Number, Part, Program, Value};
use atlas_engine::{Engine, EngineConfig, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, PipelineKey, Sky, View};
use atlas_geo::names::Kind;
use atlas_geo::planets::Light;
use atlas_geo::stars::Stars;
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_globe::shaders_gen::{AIR_TABLE_FRAG, AIR_TABLE_VERT, GLOBE_FRAG, GLOBE_VERT};
use atlas_globe::{MAX_TIER, aurora, pipeline_key};
use atlas_houses::shaders_gen::{HOUSE_FRAG, HOUSE_VERT};
use atlas_land::paint;
use atlas_land::shaders_gen::{COVER_FRAG, COVER_VERT, LAND_VERT, LINE_FRAG, LINE_VERT};
use atlas_math::{DQuat, DVec3};
use atlas_names::shaders_gen::{NAME_FRAG, NAME_VERT};
use atlas_vk::*;
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex, MutexGuard};

// ---------------------------------------------------- what there is to be made --

/// What a program costs does not depend on how large the picture is. But there has to be room for a name,
/// a line has to be wide enough to be seen, and a pixel narrow enough that northern lights come out of an
/// image.
const SIZE: (u32, u32) = (640, 432);
/// The Gulf of Alaska from 300 km up: land, ice, rivers and the border with Canada.
const PLACE: [f64; 2] = [59.0, -142.5];

const SDR: OutputMode = OutputMode::SdrSrgb;
const HDR: OutputMode = OutputMode::Hdr10Pq;
/// Points of light. They are in the programs by day as well, when no star can be seen. (For a pixel a star is what
/// a planet is.)
const POINTS: Features = Features::PLANETS.with(Features::STARS);
const SKY: Features = Features::MOON.with(POINTS);
/// All that can be in a picture by day, of what ships. (No roads do, nor what covers the ground.)
const BY_DAY: Features = Features::ALL
    .with(Features::SUN)
    .with(Features::DITHER)
    .with(Features::LAND)
    .with(Features::LAKES)
    .with(Features::ICE)
    .with(Features::RIVERS)
    .with(Features::BORDERS)
    .with(Features::NAMES)
    .with(SKY)
    .with(Features::RELIEF);

/// A picture, and what the globe's program for it is called.
struct Picture {
    name: String,
    features: Features,
    tier: u8,
    output: OutputMode,
}

/// The globe has another program for every set of parts, tier and output, thousands of them. These say most:
///
/// - Everything that can be in a picture, by day and at night, at every tier. A phone changes between these
///   while somebody flies, and draws one of them most of the time.
/// - By day at tier 0, which is for the cheapest phones, without one part after the other. The
///   difference is what that part costs.
/// - At night, when a program has the most to do, without what else is in the sky.
/// - By day and at night with the air out of a table, and the northern lights out of an image. A tier has no
///   say in either.
/// - The globe with nothing on it, and an output with another curve (HDR10).
/// - By day at tier 0 with roads, for which the land is another one, and that with what covers the ground as well, which has to be
///   there before the land: so these come last.
fn pictures() -> Vec<Picture> {
    let picture = |name: String, features, tier, output| Picture { name: format!("globe.frag, {name}"), features, tier, output };
    let mut all = Vec::new();
    all.extend((0..=MAX_TIER).map(|tier| picture(format!("by day, tier {tier}"), BY_DAY, tier, SDR)));
    all.extend((0..=MAX_TIER).map(|tier| picture(format!("at night, tier {tier}"), BY_DAY.with(Features::AURORA), tier, SDR)));
    for (what, parts) in [
        ("air", Features::ATMOSPHERE),
        ("the graticule", Features::GRATICULE),
        ("the sun", Features::SUN),
        ("dithering", Features::DITHER),
        ("rivers", Features::RIVERS),
        ("borders", Features::BORDERS),
        ("rivers and borders", Features::RIVERS.with(Features::BORDERS)),
        ("ice", Features::ICE),
        ("land", Features::LAND.with(Features::ICE).with(Features::RIVERS).with(Features::BORDERS)),
        ("light and shadow", Features::RELIEF),
        ("the Moon", Features::MOON),
        ("planets and stars", POINTS),
        ("Moon, planets and stars", SKY),
        ("air, Moon, planets and stars", SKY.with(Features::ATMOSPHERE)),
    ] {
        all.push(picture(format!("by day, tier 0, without {what}"), BY_DAY.without(parts), 0, SDR));
    }
    for (what, parts) in [("the Moon", Features::MOON), ("planets and stars", POINTS), ("Moon, planets and stars", SKY)] {
        all.push(picture(format!("at night, tier 0, without {what}"), BY_DAY.with(Features::AURORA).without(parts), 0, SDR));
    }
    // (The image of the lights has had a switch of its own since 2026-12-25. Before, whoever had a table had that as well.)
    let table = BY_DAY.with(Features::AIR_TABLE).with(Features::AURORA_IMAGE);
    all.push(picture("by day, air from a table".into(), table, 0, SDR));
    all.push(picture("by day, air from a table, without the Moon".into(), table.without(Features::MOON), 0, SDR));
    all.push(picture("at night, air from a table, northern lights from an image".into(), table.with(Features::AURORA), 0, SDR));
    all.push(picture("nothing on it".into(), Features::NONE, 0, SDR));
    all.push(picture("by day, tier 0, HDR10".into(), BY_DAY, 0, HDR));
    let with_roads = BY_DAY.with(Features::ROADS);
    all.push(picture("by day, tier 0, with roads".into(), with_roads, 0, SDR));
    all.push(picture("by day, tier 0, with roads and what covers the ground".into(), with_roads.with(Features::COVER), 0, SDR));
    all
}

/// What is above the horizon: the Moon, and beside it a light that is a planet and a star at once. (It is as bright as
/// it takes to be seen by day.)
struct Above {
    moon: DVec3,
    light: [Light; 1],
    stars: Stars,
}

impl Above {
    fn new() -> Self {
        let camera = above(PLACE[0], PLACE[1], 300_000.0, -0.35, SIZE).camera;
        let there = |aside: f64| (camera.forward() + camera.up() * 0.5 + camera.right() * aside).normalize();
        let light = [Light { direction: there(0.2), light: 1.0e-3, color: [100; 3] }];
        Self { moon: camera.pos + there(-0.2) * 384_400.0e3, stars: stars_of(&light), light }
    }
}

impl Picture {
    /// The land in it.
    fn world(&self) -> &'static World {
        if self.features.contains(Features::ROADS) { World::with_some_roads() } else { World::with_lines() }
    }

    fn key(&self) -> PipelineKey {
        in_the_frame(pipeline_key(self.features, self.tier, self.output))
    }

    /// The frame, which has to need the program that it is there for: every part has to be in sight.
    fn frame(&self, named: &Named, sky: &Above) -> Result<Frame, String> {
        // (With as large a name as on a phone: on a display that is as wide with fewer pixels it would have no room.)
        let day = View { density: 3.0, ..above(PLACE[0], PLACE[1], 300_000.0, -0.35, SIZE) };
        let night = self.features.contains(Features::AURORA);
        let view = if night { View { sun_dir: day.sun_dir * -1.0, exposure: NIGHT_EXPOSURE, ..day } } else { day };
        let scene = Scene {
            sky: Sky { kp: 5.0, seconds: 40.0 },
            land: Some(&self.world().land),
            names: self.features.contains(Features::NAMES).then_some(&named.chosen),
            houses: None,
            ground: None,
            moon: Some(sky.moon),
            planets: &sky.light,
            stars: Some((&sky.stars, DQuat::IDENTITY)),
            relief: atlas_relief::side(few_hills().levels()),
            cover: self.features.contains(Features::COVER),
            photos: false,
            in_motion: false,
        };
        let mut frame = Frame::new();
        let settings = Settings { features: self.features, tier: self.tier, output: self.output };
        build_frame_with(&mut frame, &view, &scene, &settings).map_err(|_| format!("{}: too much for a frame", self.name))?;
        // The globe, and once more for planets and for stars, by the same program.
        let draws = 1 + [Features::PLANETS, Features::STARS].iter().filter(|points| self.features.contains(**points)).count();
        if frame.packets().len() != draws || frame.packets().iter().any(|packet| packet.key != self.key()) {
            return Err(format!("{}: not all of it is in the picture", self.name));
        }
        Ok(frame)
    }
}

/// The program of these parts, in a frame of this engine. (A program with light and shadow on the ground says how wide
/// the image is that it reads, too, or half of it. And one with the air out of a table has its northern lights out of an
/// image: pixels are narrow here.)
pub fn in_the_frame(mut key: PipelineKey) -> PipelineKey {
    if atlas_globe::reads_relief(&key) {
        let half = 0.5 * atlas_relief::side(few_hills().levels()) as f32;
        key.spec[atlas_globe::RELIEF_HALF_WORD] = half.to_bits();
    }
    let has_lights = key.spec[5] == 1;
    if atlas_globe::reads_air_table(&key) && has_lights { aurora::out_of_an_image(key) } else { key }
}

/// One of the engine's programs.
struct Known {
    /// The file it is made of (`shaders`), and what it is cut to.
    name: String,
    stage: u32,
    words: Vec<u32>,
    /// Several pipelines have it. So the driver always gets it.
    shared: bool,
    /// Whether the table is to say what it costs.
    wanted: bool,
    made: bool,
    /// What the driver says of it. If that is something else in another pipeline, then that too.
    parts: Vec<Part>,
}

/// Cuts a program as the engine does.
fn cut(program: &[u32], settings: &[u32]) -> Vec<u32> {
    let mut room = vec![0; program.len()];
    atlas_spirv::cut(program, settings, &mut room).expect("a program that can be cut").to_vec()
}

fn cover(paint: f32) -> Vec<u32> {
    cut(&COVER_FRAG, &[paint.to_bits()])
}

/// One of those for buildings, with air.
fn house(program: &[u32], curved: bool) -> Vec<u32> {
    let flat = atlas_houses::pipeline_key(BY_DAY, SDR);
    let key = if curved { atlas_houses::curved(flat) } else { flat };
    cut(program, &key.spec[..key.spec_len as usize])
}

/// All programs that are to be in the table, in its order.
fn programs() -> Vec<Known> {
    const VERTEX: u32 = VK_SHADER_STAGE_VERTEX_BIT;
    const FRAGMENT: u32 = VK_SHADER_STAGE_FRAGMENT_BIT;
    let program =
        |name: &str, stage, words, shared| Known { name: name.into(), stage, words, shared, wanted: true, made: false, parts: Vec::new() };
    let globe = |shader: &[u32], key: PipelineKey| cut(shader, &key.spec[..key.spec_len as usize]);
    // The one for corners is cut as well. What it does about points of light hangs on what else is in the sky, and what
    // nobody sees of them on the output. (And of a part that is gone it still says that it is off, which costs nothing.)
    let mut all: Vec<Known> = Vec::new();
    for picture in pictures() {
        let words = globe(&GLOBE_VERT, picture.key());
        match all.iter_mut().find(|known| known.words == words) {
            Some(known) => known.shared = true,
            None => all.push(program(
                &picture.name.replace(".frag", ".vert").replace(", tier 0", "").replace(", by day", ""),
                VERTEX,
                words,
                false,
            )),
        }
    }
    all.extend(pictures().iter().map(|picture| program(&picture.name, FRAGMENT, globe(&GLOBE_FRAG, picture.key()), false)));
    all.extend([
        program("air_table.vert", VERTEX, AIR_TABLE_VERT.to_vec(), false),
        program("air_table.frag", FRAGMENT, AIR_TABLE_FRAG.to_vec(), false),
        program("globe.vert, to fill an image of northern lights", VERTEX, globe(&GLOBE_VERT, aurora::FILLER), false),
        program("globe.frag, to fill an image of northern lights", FRAGMENT, globe(&GLOBE_FRAG, aurora::FILLER), false),
        program("land.vert", VERTEX, LAND_VERT.to_vec(), false),
        program("cover.vert", VERTEX, COVER_VERT.to_vec(), true),
        program("cover.frag, land alone", FRAGMENT, cover(paint::LAND_ALONE), false),
        program("cover.frag, land", FRAGMENT, cover(paint::LAND), false),
        program("cover.frag, ice", FRAGMENT, cover(paint::ICE), false),
        program("line.vert", VERTEX, cut(&LINE_VERT, &[0]), false),
        program("line.frag", FRAGMENT, cut(&LINE_FRAG, &[0]), false),
        program("line.vert, with roads", VERTEX, cut(&LINE_VERT, &[1]), false),
        program("line.frag, with roads", FRAGMENT, cut(&LINE_FRAG, &[1]), false),
        program("house.vert", VERTEX, house(&HOUSE_VERT, false), false),
        program("house.frag", FRAGMENT, house(&HOUSE_FRAG, false), false),
        program("house.vert, curved roofs", VERTEX, house(&HOUSE_VERT, true), false),
        program("house.frag, curved roofs", FRAGMENT, house(&HOUSE_FRAG, true), false),
        program("name.vert", VERTEX, NAME_VERT.to_vec(), false),
        program("name.frag", FRAGMENT, NAME_FRAG.to_vec(), false),
    ]);
    all
}

// ------------------------------------------------------ while they are made --

/// What is known by now.
struct Work {
    programs: Vec<Known>,
    /// Whether this is the second try.
    second: bool,
    /// The next pipeline has a program that stands in for another one.
    another: bool,
    /// Why the driver does not say what programs cost, if it does not.
    silent: Option<&'static str>,
    problems: Vec<String>,
}

/// Said before a pipeline is made, and after: the last words of a process that a compiler has ended.
const MAKING: &str = "making ";
const MADE: &str = "made ";
/// Between the names of a pipeline's programs.
const AND: &str = " + ";

impl Work {
    /// About all programs but those of these pipelines, or, on a second try, about nothing else.
    fn new(pipelines: &[&str], second: bool) -> Self {
        let mut programs = programs();
        for known in &mut programs {
            let named = pipelines.iter().any(|pipeline| pipeline.split(AND).any(|name| name == known.name));
            known.wanted = if second { named } else { !named || known.shared };
        }
        Self { programs, second, another: false, silent: None, problems: Vec::new() }
    }

    /// What the driver gets in the place of a program that is not wanted: one that covers the picture.
    fn instead_of(&mut self, words: &[u32]) -> Option<Vec<u32>> {
        let known = self.programs.iter().find(|known| !known.wanted && !known.shared && known.words == words)?;
        self.another = true;
        Some(if known.stage == VK_SHADER_STAGE_VERTEX_BIT { COVER_VERT.to_vec() } else { cover(paint::LAND_ALONE) })
    }

    fn find(&mut self, program: &Program) -> Option<&mut Known> {
        self.programs.iter_mut().find(|known| known.stage == program.stage && known.words == program.words)
    }

    /// What a pipeline is called: like its programs.
    fn title(&mut self, pipeline: &[Program]) -> String {
        let name = |program| self.find(program).map_or("a program that is not in the list".to_string(), |known| known.name.clone());
        pipeline.iter().map(name).collect::<Vec<_>>().join(AND)
    }

    fn hear(&mut self, news: News<'_>) {
        match news {
            News::Device(told) => self.silent = told.err(),
            News::Coming(pipeline) => eprintln!("{MAKING}{}", self.title(pipeline)),
            // (The engine hears of it too, and ends.)
            News::Made(_, Err(failed)) if failed.call == "vkCreateGraphicsPipelines" => {}
            News::Made(pipeline, told) => {
                let title = self.title(pipeline);
                eprintln!("{MADE}{title}");
                match told {
                    Err(failed) => self.problems.push(format!("{title}: {} failed with VkResult {}", failed.call, failed.result)),
                    Ok(_) if self.another => {}
                    Ok(parts) => self.take_down(&title, pipeline, parts),
                }
                self.another = false;
            }
        }
    }

    fn take_down(&mut self, title: &str, pipeline: &[Program], parts: Vec<Part>) {
        for program in pipeline {
            match self.find(program) {
                Some(known) => known.made = true,
                None => self.problems.push(format!("the engine makes {title}")),
            }
        }
        for mut part in parts {
            // (On the GPUs that this was made for every part is of one stage. One of several would be counted
            // to the first.)
            let mut of = pipeline.iter().find(|program| program.stage & part.stages != 0);
            // Land is counted without a program for pixels. Adreno's driver adds one of its own then, which
            // does nothing, and says what that costs. It stands beside the program that it was made for.
            if of.is_none() && part.stages != 0 {
                part.name = format!("driver's {}", part.name);
                of = pipeline.first();
            }
            match of.and_then(|program| self.find(program)) {
                Some(known) if known.parts.contains(&part) => {}
                Some(known) => known.parts.push(part),
                None => self.problems.push(format!("{title}: `{}` belongs to none of these", part.name)),
            }
        }
    }

    /// The table, if there is something in it for every program that is wanted.
    fn told(&self) -> Result<String, String> {
        let said = |known: &Known| known.parts.iter().any(|part| part.stages & known.stage != 0);
        let missing = self.programs.iter().filter(|known| known.wanted && !(known.made && said(known)));
        let missing = missing.map(|known| format!("nothing is said of {}", known.name));
        let problems: Vec<String> = self.problems.iter().cloned().chain(missing).collect();
        if problems.is_empty() { Ok(as_table(&self.programs, self.second)) } else { Err(problems.join("\n")) }
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Has the engine make its pipelines, in this process. Returns what is to be said of them, for the device
/// that it finds, whose name has to have `gpu` in it. For the rest see [`Work::new`].
fn table(gpu: &str, pipelines: &[&str], second: bool) -> Result<String, String> {
    let work = Arc::new(Mutex::new(Work::new(pipelines, second)));
    let (programs, news) = (work.clone(), work.clone());
    let _another = change_programs(move |words| lock(&programs).instead_of(words));
    let _asking = costs::ask(move |what| lock(&news).hear(what));
    // The version of each device's driver.
    let versions = Arc::new(Mutex::new(Vec::new()));
    let seen = versions.clone();
    let _seen = change_reports(move |report| {
        if let Report::Device(device) = report {
            let name: Vec<u8> = device.deviceName.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
            lock(&seen).push((String::from_utf8_lossy(&name).into_owned(), device.driverVersion));
        }
    });
    // The pipelines are there before the driver is to draw with them, and nobody looks at the pictures. (A GPU
    // that is only played would not draw them either.)
    let undrawn = |command| Answer { command, after: 0, times: u64::MAX, result: VK_SUCCESS, done: false };
    let _undrawn = answer(&[undrawn("vkQueueSubmit"), undrawn("vkWaitForFences")]);

    let library = vulkan_library();
    // (There is no town here with a name that ships.)
    let named = made_up(&[(Kind::Country, 10, [62.0, -141.0], "Here"), (Kind::Country, 10, [66.0, -138.0], "There")]);
    let sky = Above::new();
    let mut device = String::new();
    for output in [SDR, HDR] {
        let settings = EngineConfig::offscreen(SIZE.0, SIZE.1, output, library.as_deref());
        let mut engine = Engine::new(&settings).map_err(|e| e.to_string())?;
        device = engine.device().name().to_string();
        if !device.contains(gpu) {
            return Err(format!("this is not {gpu}, but {device}"));
        }
        if let Some(missing) = lock(&work).silent {
            return Err(format!("{device} does not say what programs cost: it has no {missing}"));
        }
        engine.set_land(Some(&World::with_lines().corners)).map_err(|e| e.to_string())?;
        engine.set_names(Some(&named.words)).map_err(|e| e.to_string())?;
        engine.set_stars(Some(&sky.stars)).map_err(|e| e.to_string())?;
        few_hills().given_to(&mut engine);
        for picture in pictures().iter().filter(|picture| picture.output == output) {
            if picture.features.contains(Features::ROADS) {
                if picture.features.contains(Features::COVER) {
                    engine.set_land(None).map_err(|e| e.to_string())?;
                    covered(&mut engine, few_patches());
                }
                engine.set_land(Some(&picture.world().corners)).map_err(|e| e.to_string())?;
            }
            engine.render(&picture.frame(&named, &sky)?).map_err(|e| e.to_string())?;
        }
        if output == SDR {
            // Buildings, before the bare globe: its program is in the list.
            let (built, view) = street::in_sight(SIZE);
            engine.set_depth(true).and_then(|()| engine.set_houses(Some(&built.meshes))).map_err(|e| e.to_string())?;
            let bare = Picture { name: "buildings".into(), features: Features::NONE, tier: 0, output };
            let mut frame = bare.frame(&named, &sky)?;
            street::add_to(&mut frame, &built, &view, output);
            engine.render(&frame).map_err(|e| e.to_string())?;
        }
    }
    let version = lock(&versions).iter().find(|(name, _)| *name == device).map_or(0, |(_, version)| *version);
    let [major, minor, patch] = [VK_API_VERSION_MAJOR, VK_API_VERSION_MINOR, VK_API_VERSION_PATCH].map(|part| part(version));
    Ok(format!("{device}, driver {major}.{minor}.{patch}\n\n{}", lock(&work).told()?))
}

// ---------------------------------------------------------------- the table --

/// The columns, and what Mesa's drivers for Mali and for Adreno call the numbers that belong there.
/// (docs/PHONES.md says what they mean.)
const COLUMNS: [(&str, &[&str]); 21] = [
    ("instructions", &["Instructions", "Instruction Count"]),
    ("cycles", &["Cycles"]),
    ("arithmetic", &["Arithmetic"]),
    ("fma", &["FMA"]),
    ("cvt", &["CVT"]),
    ("sfu", &["SFU"]),
    ("varying", &["Varying"]),
    ("texture", &["Texture"]),
    ("load/store", &["Load/store"]),
    ("nops", &["NOPs Count"]),
    ("wait ss", &["Estimated cycles stalled on SS"]),
    ("wait sy", &["Estimated cycles stalled on SY"]),
    ("registers", &["Registers used"]),
    ("half", &["Half-registers used"]),
    ("threads", &["Threads"]),
    ("waves", &["Max Waves Per Core"]),
    ("loops", &["Loops"]),
    ("spills", &["Spills", "STP Count"]),
    ("fills", &["Fills", "LDP Count"]),
    ("preamble", &["Preamble Instruction Count"]),
    ("bytes", &["Code size"]),
];
/// Beside what is from a second try, and in the place of what is not there after the first one.
const SECOND: &str = "(2)";

fn as_text(number: &Number) -> String {
    match number.value {
        Value::Switch(on) => if on { "yes" } else { "no" }.into(),
        Value::Signed(n) => n.to_string(),
        // (Adreno's driver counts its code in words of four bytes, and says so.)
        Value::Whole(n) if number.name == "Code size" && number.description.contains("dwords") => (4 * n).to_string(),
        Value::Whole(n) => n.to_string(),
        Value::Real(x) => format!("{x:.2}"),
    }
}

/// One line for every part that a driver has made of a program. How wide a column is does not depend on the
/// numbers, so that two tables differ only in lines where a number does.
fn as_table(programs: &[Known], second: bool) -> String {
    let widest = programs.iter().map(|known| known.name.len()).max().unwrap_or(0);
    let row = |program: &str, part: &str, numbers: &dyn Fn(&[&str]) -> String| {
        let cell = |(column, names): &(&str, &[&str])| format!(" {:>width$} |", numbers(names), width = column.len().max(7));
        format!("| {program:widest$} | {part:12} |{}\n", COLUMNS.iter().map(cell).collect::<String>())
    };
    let mut text = format!("| {:widest$} | {:12} |", "program", "part");
    COLUMNS.iter().for_each(|(column, _)| text += &format!(" {column:>7} |"));
    text += &format!("\n|{}|{}|", "-".repeat(widest + 2), "-".repeat(14));
    COLUMNS.iter().for_each(|(column, _)| text += &format!("{}:|", "-".repeat(column.len().max(7) + 1)));
    text += "\n";
    let mut others: Vec<&str> = Vec::new();
    for known in programs {
        if !known.wanted && !second {
            text += &row(&known.name, SECOND, &|_| String::new());
        }
        for part in &known.parts {
            let name = if second { format!("{} {SECOND}", part.name) } else { part.name.clone() };
            text += &row(&known.name, &name, &|names| {
                let numbers = part.numbers.iter().filter(|number| names.contains(&number.name.as_str()));
                numbers.map(as_text).collect::<Vec<_>>().join(" and ")
            });
            let has_a_column = |name: &str| COLUMNS.iter().any(|(_, names)| names.contains(&name));
            others.extend(part.numbers.iter().map(|number| number.name.as_str()).filter(|name| !has_a_column(name)));
        }
    }
    others.sort_unstable();
    others.dedup();
    if !others.is_empty() {
        text += &format!("\nNot in the table: {}.\n", others.join(", "));
    }
    text
}

/// The first two cells of a line of a table: a program and a part.
fn cells(line: &str) -> (&str, &str) {
    let mut cells = line.split('|').skip(1).map(str::trim);
    (cells.next().unwrap_or(""), cells.next().unwrap_or(""))
}

// ------------------------------------------------ processes of their own --

/// What Mesa's compiler for Mali is told on a second try. It makes two programs of a vertex program: one
/// that says where a corner is, and one for all the rest, which only runs for what is in sight. (Arm: "index
/// driven vertex shading".) With this it leaves the program whole.
const WHOLE: (&str, &str) = ("BIFROST_MESA_DEBUG", "noidvs");

/// The first argument of a process that makes the pipelines itself: without those that are named, or
/// without all others.
const FIRST_TRY: &str = "--without";
const SECOND_TRY: &str = "--only";
/// Before each line of what it has to tell. What else it prints is not ours: a driver, or a layer above it, may
/// say what it likes.
const TOLD: &str = "told: ";

/// What came of such a process.
enum Tried {
    Told(String),
    /// It is over, and this pipeline is the last one that it was at. And why, if it could still say so.
    Down {
        at: String,
        why: String,
    },
}

fn try_it(args: &[&str], settings: &[(&str, &str)]) -> Result<Tried, String> {
    let program = std::env::current_exe().map_err(|e| format!("where is this program? {e}"))?;
    let ran = Command::new(&program).args(args).envs(settings.iter().copied()).output();
    let ran = ran.map_err(|e| format!("{}: {e}", program.display()))?;
    let (printed, said) = (String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
    let told: String = printed.lines().filter_map(|line| line.strip_prefix(TOLD)).flat_map(|line| [line, "\n"]).collect();
    let is_note = |line: &&str| line.starts_with(MAKING) || line.starts_with(MADE);
    // What the driver has to say.
    said.lines().filter(|line| !is_note(line)).for_each(|line| eprintln!("{line}"));
    if ran.status.success() {
        return Ok(Tried::Told(told));
    }
    let last = said.lines().rfind(is_note).unwrap_or("made nothing");
    match (last.strip_prefix(MAKING), ran.status.code()) {
        (Some(at), Some(_)) => Ok(Tried::Down { at: at.into(), why: told.trim().into() }),
        (Some(at), None) => Ok(Tried::Down { at: at.into(), why: ran.status.to_string() }),
        (None, Some(_)) => Err(told.trim().into()),
        (None, None) => Err(format!("{}, after it has {last}", ran.status)),
    }
}

/// Prints the table for a GPU. An error says that there is none, or that something is missing in it.
fn in_processes_of_their_own(gpu: &str) -> Result<(), String> {
    let mut down = Vec::<(String, String)>::new();
    let table = loop {
        let without = down.iter().map(|(at, _)| at.as_str());
        match try_it(&[FIRST_TRY, gpu].into_iter().chain(without).collect::<Vec<_>>(), &[])? {
            Tried::Told(table) => break table,
            Tried::Down { at, why } if down.iter().any(|(known, _)| *known == at) => {
                return Err(format!("{at}, or what it has instead: {why}"));
            }
            Tried::Down { at, why } => down.push((at, why)),
        }
    };
    let (mut more, mut notes, mut missing) = (String::new(), String::new(), 0);
    for (at, why) in &down {
        notes += &format!("\n{SECOND} The driver cannot make {at} ({why})");
        match try_it(&[SECOND_TRY, gpu, at], &[WHOLE])? {
            Tried::Told(table) => {
                more += &table;
                notes += &format!(". It can if it leaves the vertex program whole ({}={}): these numbers are of that.\n", WHOLE.0, WHOLE.1);
            }
            Tried::Down { why, .. } => {
                missing += 1;
                notes += &format!(", nor if it is to leave the vertex program whole ({why}).\n");
            }
        }
    }
    for line in table.lines() {
        let (program, part) = cells(line);
        let mut instead = more.lines().filter(|line| cells(line).0 == program).peekable();
        if part == SECOND && instead.peek().is_some() {
            instead.for_each(|line| println!("{line}"));
        } else {
            println!("{line}");
        }
    }
    print!("{notes}");
    if missing == 0 { Ok(()) } else { Err(format!("{missing} of the pipelines could not be made")) }
}

/// The program `phones [GPU]`: prints the table for the driver that `ATLAS_VK_LIB` names and the device
/// that it has, whose name has to have `GPU` in it. Ends with an error if something is missing in it.
pub fn command(args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let [way @ (FIRST_TRY | SECOND_TRY), gpu, ref pipelines @ ..] = args[..] {
        // Another one of these has started it, and gets the table, or hears why there is none.
        let (told, code) = match table(gpu, pipelines, way == SECOND_TRY) {
            Ok(table) => (table, ExitCode::SUCCESS),
            Err(why) => (why, ExitCode::FAILURE),
        };
        told.trim_end().lines().for_each(|line| println!("{TOLD}{line}"));
        return code;
    }
    let done = match args[..] {
        [] => in_processes_of_their_own(""),
        [gpu] => in_processes_of_their_own(gpu),
        _ => Err("usage: phones [GPU]".into()),
    };
    if let Err(why) = done {
        eprintln!("phones: {why}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether nothing is missing cannot be seen in a table. So it is an error if there is a program that no
    /// pipeline has, or of which the driver says nothing, and one that the list does not know.
    #[test]
    fn e2e_a_table_of_costs_is_whole_or_there_is_none() {
        let part = |stages| Part { stages, name: "vertex".into(), description: String::new(), numbers: Vec::new() };
        let all: Vec<Program> = programs().into_iter().map(|known| Program { stage: known.stage, words: known.words }).collect();
        // The same words for another stage are another program.
        let foreign = Program { stage: VK_SHADER_STAGE_VERTEX_BIT, words: all.last().unwrap().words.clone() };
        let after = |pipelines: &[(&Program, Vec<Part>)]| {
            let mut work = Work::new(&[], false);
            for (program, parts) in pipelines {
                work.hear(News::Made(std::slice::from_ref(program), Ok(parts.clone())));
            }
            work.told()
        };
        let mut pipelines: Vec<_> = all.iter().map(|program| (program, vec![part(program.stage)])).collect();
        let table = after(&pipelines).expect("a whole table");
        assert_eq!(table.lines().filter(|line| line.contains("| vertex ")).count(), all.len());

        let last = pipelines.pop().unwrap();
        assert_eq!(after(&pipelines), Err("nothing is said of name.frag".into()));
        for of_others in [Vec::new(), vec![part(VK_SHADER_STAGE_VERTEX_BIT)]] {
            pipelines.push((last.0, of_others));
            assert_eq!(after(&pipelines), Err("nothing is said of name.frag".into()));
        }
        pipelines.push(last);
        assert!(after(&pipelines).is_ok(), "said later");
        pipelines.push((&foreign, vec![part(VK_SHADER_STAGE_VERTEX_BIT)]));
        let said = after(&pipelines).expect_err("a program that nobody knows");
        assert!(said.starts_with("the engine makes a program that is not in the list"), "{said}");
        pipelines.pop();
        pipelines.push((&all[0], vec![part(0)]));
        assert_eq!(after(&pipelines), Err("globe.vert: `vertex` belongs to none of these".into()), "of no stage at all");
    }
}
