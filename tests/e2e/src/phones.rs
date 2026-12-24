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
use crate::life::above;
use crate::names::{Named, made_up};
use crate::vulkan_library;
use atlas_engine::vulkan_trace::answers::{Answer, Report, answer, change_programs, change_reports};
use atlas_engine::vulkan_trace::costs::{self, News, Number, Part, Program, Value};
use atlas_engine::{Engine, EngineConfig, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, PipelineKey, Sky, View};
use atlas_geo::names::Kind;
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_globe::shaders_gen::{GLOBE_FRAG, GLOBE_VERT};
use atlas_globe::{MAX_TIER, pipeline_key};
use atlas_land::paint;
use atlas_land::shaders_gen::{COVER_FRAG, COVER_VERT, LAND_VERT, LINE_FRAG, LINE_VERT};
use atlas_names::shaders_gen::{NAME_FRAG, NAME_VERT};
use atlas_vk::*;
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex, MutexGuard};

// ---------------------------------------------------- what there is to be made --

/// What a program costs does not depend on how large the picture is. But there has to be room for a name,
/// and a line has to be wide enough to be seen.
const SIZE: (u32, u32) = (192, 128);
/// The Gulf of Alaska from 300 km up: land, ice, rivers and the border with Canada.
const PLACE: [f64; 2] = [59.0, -142.5];

const SDR: OutputMode = OutputMode::SdrSrgb;
/// All that can be in a picture by day.
const BY_DAY: Features = Features::ALL
    .with(Features::SUN)
    .with(Features::DITHER)
    .with(Features::LAND)
    .with(Features::LAKES)
    .with(Features::ICE)
    .with(Features::RIVERS)
    .with(Features::BORDERS)
    .with(Features::NAMES);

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
/// - The globe with nothing on it, and an output with another curve (HDR10).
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
    ] {
        all.push(picture(format!("by day, tier 0, without {what}"), BY_DAY.without(parts), 0, SDR));
    }
    all.push(picture("nothing on it".into(), Features::NONE, 0, SDR));
    all.push(picture("by day, tier 0, HDR10".into(), BY_DAY, 0, OutputMode::Hdr10Pq));
    all
}

impl Picture {
    fn key(&self) -> PipelineKey {
        pipeline_key(self.features, self.tier, self.output)
    }

    /// The frame, which has to need the program that it is there for: every part has to be in sight.
    fn frame(&self, named: &Named) -> Result<Frame, String> {
        let day = above(PLACE[0], PLACE[1], 300_000.0, -0.35, SIZE);
        let night = self.features.contains(Features::AURORA);
        let view = if night { View { sun_dir: day.sun_dir * -1.0, exposure: NIGHT_EXPOSURE, ..day } } else { day };
        let scene = Scene {
            sky: Sky { kp: 5.0, seconds: 40.0 },
            land: Some(&World::with_lines().land),
            names: self.features.contains(Features::NAMES).then_some(&named.chosen),
        };
        let mut frame = Frame::new();
        let settings = Settings { features: self.features, tier: self.tier, output: self.output };
        build_frame_with(&mut frame, &view, &scene, &settings).map_err(|_| format!("{}: too much for a frame", self.name))?;
        if frame.packets().len() != 1 || frame.packets()[0].key != self.key() {
            return Err(format!("{}: not all of it is in the picture", self.name));
        }
        Ok(frame)
    }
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

/// TRIAL ONLY, never to be landed.
struct Try {
    name: String,
    /// The program for corners, if it is not the engine's own.
    vert: Option<Vec<u32>>,
    words: Vec<u32>,
    /// It fills the table of the air, in a pass of its own.
    fills: bool,
}

/// TRIAL ONLY: programs for corners.
const R3_VERT: &[u8] = include_bytes!("trial/r3.vert.spv");
const F2_VERT: &[u8] = include_bytes!("trial/f2.vert.spv");

fn program_words(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
}

/// TRIAL ONLY.
fn trials() -> Vec<Try> {
    macro_rules! program {
        ($name:literal) => {
            program_words(include_bytes!(concat!("trial/", $name, ".spv")))
        };
    }
    let night = BY_DAY.with(Features::AURORA);
    let globe = |name: &str, vert: Option<Vec<u32>>, all: &[u32], features, tier: u8, formula: bool| {
        let key = pipeline_key(features, tier, SDR);
        let mut settings = key.spec[..key.spec_len as usize].to_vec();
        if formula {
            // One step towards the sun stands for the formula.
            settings[3] = 1;
        }
        Try { name: format!("trial: {name}"), vert, words: cut(all, &settings), fills: false }
    };
    // (These are cut already: with their steps written out they are too long for `atlas_spirv`.)
    let ready = |name: &str, words| Try { name: format!("trial: {name}"), vert: None, words, fills: false };
    let corners = || Some(program_words(R3_VERT));
    vec![
        Try {
            name: "trial: fills the table, numbers pushed".into(),
            vert: Some(COVER_VERT.to_vec()),
            words: program!("f1.frag"),
            fills: true,
        },
        Try {
            name: "trial: fills the table, numbers from its corners".into(),
            vert: Some(program_words(F2_VERT)),
            words: program!("f2.frag"),
            fills: true,
        },
        globe("day, table, 12 single numbers read (as before)", None, &program!("r0.frag"), BY_DAY, 0, true),
        globe("day, table, 4 whole vec4s read", None, &program!("r1.frag"), BY_DAY, 0, true),
        globe("day, table, 3 vec4s in the order of use", None, &program!("r2.frag"), BY_DAY, 0, true),
        globe("day, table, the 3 from the corners, flat", corners(), &program!("r3.frag"), BY_DAY, 0, true),
        globe("night, table, 3 vec4s in the order of use", None, &program!("r2.frag"), night, 0, true),
        globe("night, table, the 3 from the corners, flat", corners(), &program!("r3.frag"), night, 0, true),
        globe("day, march by formula, its loop counted once", None, &program!("march.frag"), BY_DAY, 0, true),
        ready("day, march by formula, tier 0, its 6 steps written out", program!("m6.frag")),
        ready("day, march by formula, tier 1, its 10 steps written out", program!("m10.frag")),
        ready("day, march of today, tier 0, its 6 steps written out", program!("t6.frag")),
        ready("day, march of today, tier 1, its 10 steps written out", program!("t10.frag")),
    ]
}

/// TRIAL ONLY: hands over those of them that are wanted. They are made beside the globe's program by day at tier 0.
fn try_out(work: &Work) {
    let key = pictures()[0].key();
    let beside = cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize]);
    let wanted = |words: &[u32]| work.programs.iter().any(|known| known.wanted && known.words == words);
    let trials = trials().into_iter().filter(|t| wanted(&t.words)).map(|t| costs::Trial {
        beside: beside.clone(),
        vert: t.vert,
        words: t.words,
        fills: t.fills,
    });
    *lock(&costs::TRIALS) = trials.collect();
}

/// All programs that are to be in the table, in its order.
fn programs() -> Vec<Known> {
    const VERTEX: u32 = VK_SHADER_STAGE_VERTEX_BIT;
    const FRAGMENT: u32 = VK_SHADER_STAGE_FRAGMENT_BIT;
    let program =
        |name: &str, stage, words, shared| Known { name: name.into(), stage, words, shared, wanted: true, made: false, parts: Vec::new() };
    let mut all = vec![program("globe.vert", VERTEX, GLOBE_VERT.to_vec(), true)];
    for picture in pictures() {
        let key = picture.key();
        all.push(program(&picture.name, FRAGMENT, cut(&GLOBE_FRAG, &key.spec[..key.spec_len as usize]), false));
    }
    all.extend([
        program("land.vert", VERTEX, LAND_VERT.to_vec(), false),
        program("cover.vert", VERTEX, COVER_VERT.to_vec(), true),
        program("cover.frag, land alone", FRAGMENT, cover(paint::LAND_ALONE), false),
        program("cover.frag, land", FRAGMENT, cover(paint::LAND), false),
        program("cover.frag, ice", FRAGMENT, cover(paint::ICE), false),
        program("line.vert", VERTEX, LINE_VERT.to_vec(), false),
        program("line.frag", FRAGMENT, LINE_FRAG.to_vec(), false),
        program("name.vert", VERTEX, NAME_VERT.to_vec(), false),
        program("name.frag", FRAGMENT, NAME_FRAG.to_vec(), false),
    ]);
    // (The trials are made beside it, on a second try too.)
    all[1].shared = true;
    all.extend(trials().into_iter().map(|t| program(&t.name, FRAGMENT, t.words, false)));
    // (Those programs for corners that are not the engine's own.)
    let corners =
        [("trial: corners, the 3 numbers flat", program_words(R3_VERT)), ("trial: corners, for the filling", program_words(F2_VERT))];
    all.extend(corners.into_iter().map(|(name, words)| program(name, VERTEX, words, true)));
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
    try_out(&lock(&work));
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
    let mut device = String::new();
    for output in [SDR, OutputMode::Hdr10Pq] {
        let settings = EngineConfig::offscreen(SIZE.0, SIZE.1, output, library.as_deref());
        let mut engine = Engine::new(&settings).map_err(|e| e.to_string())?;
        device = engine.device().name().to_string();
        if !device.contains(gpu) {
            return Err(format!("this is not {gpu}, but {device}"));
        }
        if let Some(missing) = lock(&work).silent.filter(|_| std::env::var_os("ATLAS_TRIAL").is_none()) {
            return Err(format!("{device} does not say what programs cost: it has no {missing}"));
        }
        engine.set_land(Some(&World::with_lines().corners)).map_err(|e| e.to_string())?;
        engine.set_names(Some(&named.words)).map_err(|e| e.to_string())?;
        for picture in pictures().iter().filter(|picture| picture.output == output) {
            engine.render(&picture.frame(&named)?).map_err(|e| e.to_string())?;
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
    let (told, said) = (String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
    let is_note = |line: &&str| line.starts_with(MAKING) || line.starts_with(MADE);
    // What the driver has to say.
    said.lines().filter(|line| !is_note(line)).for_each(|line| eprintln!("{line}"));
    if ran.status.success() {
        return Ok(Tried::Told(told.into_owned()));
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
        println!("{}", told.trim_end());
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
