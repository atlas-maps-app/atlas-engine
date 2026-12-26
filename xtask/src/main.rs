//! Developer tasks. Nothing here ships: the engine builds with `cargo` alone.
//!
//!   cargo run -p xtask -- shaders           compile shaders/*.{vert,frag} into Rust source
//!   cargo run -p xtask -- shaders --check   prove the checked-in SPIR-V is what the sources compile to
//!   cargo run -p xtask -- abi               compare what is declared of Vulkan, the NDK and the systems with their C headers
//!   cargo run -p xtask -- android           type-check the program for Android
//!   cargo run -p xtask -- mutants [NAME,...] [K/N]  prove the tests notice every defect in tests/mutants/
//!   cargo run -p xtask -- ci                everything a change must pass
//!   cargo run -p xtask -- tests             the last step of that alone: every test, and what ships
//!   cargo run -p xtask -- validate SDK DRIVER [NAME,...] [K/N]  the tests that draw, under the validation layer
//!   cargo run -p xtask -- phones [NAME,...]      what the GPU programs cost on phones, by Mesa's compilers
//!   cargo run -p xtask -- bundle --driver FILE   Atlas.app with its own Vulkan driver
//!   cargo run -p xtask -- apk               the package for phones with Android, signed and read back
//!   cargo run -p xtask -- apk --internet    the same with a switch, for one question to one server (docs/parts/ask.md)
//!   cargo run -p xtask -- apk --debug       the same with a log that can be handed on (docs/parts/debug.md)
//!   cargo run -p xtask -- release [--phone [--any-key]]   what is published for others, made and tried
//!   cargo run -p xtask -- icon --out FOLDER [--size N]   the icon as pictures, and that of the debug package
//!   cargo run -p xtask -- land ne_10m_land.zip   make assets/land.mosaic out of Natural Earth's land
//!   cargo run -p xtask -- land --check FILE      prove that it was made of that
//!   cargo run -p xtask -- lakes ...              the same for assets/lakes.mosaic
//!   cargo run -p xtask -- ice ...                and assets/ice.mosaic, out of two files
//!   cargo run -p xtask -- rivers ...             and assets/rivers.strokes
//!   cargo run -p xtask -- borders ...            and assets/borders.strokes
//!   cargo run --release -p xtask -- roads ne_10m_roads.zip FILE   the same for roads, which do not come with the program
//!   cargo run --release -p xtask -- heights ...  and assets/ground.heights, out of NOAA's ETOPO 2022
//!   cargo run -p xtask -- names ...              and assets/places.names and assets/open_sans.letters
//!   cargo run -p xtask -- stars stars.csv        and assets/stars.lights out of the list of Sky Map
//!   cargo run -p xtask -- world FILE             put all areas and lines into one file, in blocks
//!   cargo run -p xtask -- world --check FILE     prove that it was made of them
//!   cargo run -p xtask -- buildings FILE.osm.pbf [TO.houses NOTICE]   what would be drawn of the
//!                                            buildings in it, and a file with them for the engine
//!   cargo run --release -p xtask -- cover --to FILE ESA_WorldCover...tif...   tiles of what covers the ground
//!   cargo run --release -p xtask -- cover --of FILE ESA_WorldCover...tif...   how much of the map is in them
//!   cargo run --release -p xtask -- cover --osm FILE.osm.pbf --country XX --to FILE   the same out of OpenStreetMap;
//!                                            with --of FILE or --measure only what is in it
//!   cargo run --release -p xtask -- photos --to FILE --name PLACE --when DAY --notice TEXT swissimage...tif...   tiles of photos of the ground
//!   cargo run --release -p xtask -- photos --of FILE   what such a file says of itself
//!
//! `shaders` and `abi` need tools from the Android NDK (glslc, spirv-opt, spirv-val,
//! vulkan_core.h) or equivalents named by ATLAS_GLSLC / ATLAS_SPIRV_OPT /
//! ATLAS_SPIRV_VAL / ATLAS_VULKAN_INCLUDE. Their *outputs* are checked in.
#![forbid(unsafe_code)]

mod apk;
mod areas;
mod beside;
mod buildings;
mod bundle;
mod claims;
mod cover;
mod heights;
mod history;
mod icon;
mod java;
mod lines;
mod names;
mod ndk;
mod phones;
mod photos;
mod release;
mod roads;
mod stars;
mod system;
mod validate;
mod world;

use atlas_land::paint;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;
use std::{env, fs};

fn main() {
    let root = root();
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let outcome = match args[..] {
        ["shaders"] => generate_shaders(&root).map(|report| println!("{report}")),
        ["shaders", "--check"] => check_shaders(&root),
        ["abi"] => {
            abi(&root);
            ndk::check(&root);
            java::write(&root).and_then(|()| system::write(&root))
        }
        ["android"] => {
            android(&root);
            system::links(&root).map(|said| println!("{said}"))
        }
        ["mutants", ref options @ ..] => mutants::command(&root, options),
        ["ci"] => ci(&root),
        ["tests"] => tests(&root),
        ["validate", ref options @ ..] => validate::command(&root, options),
        ["phones", ref options @ ..] => phones::command(&root, options),
        ["bundle", ref options @ ..] => bundle::command(&root, options),
        ["apk", ref options @ ..] => apk::command(&root, options),
        ["release", ref options @ ..] => release::command(&root, options),
        ["icon", ref options @ ..] => icon::command(options),
        [name @ ("land" | "lakes" | "ice"), ref options @ ..] => areas::command(&root, name, options),
        [name @ ("rivers" | "borders"), ref options @ ..] => lines::command(&root, name, options),
        ["roads", ref options @ ..] => roads::command(&root, options),
        ["cover", ref options @ ..] => cover::command(options),
        ["photos", ref options @ ..] => photos::command(options),
        ["heights", ref options @ ..] => heights::command(&root, options),
        ["names", ref options @ ..] => names::command(&root, options),
        ["stars", ref options @ ..] => stars::command(&root, options),
        ["world", ref options @ ..] => world::command(&root, options),
        ["buildings", ref options @ ..] => buildings::command(options),
        _ => {
            eprintln!(
                "usage: cargo run -p xtask -- <shaders [--check]|abi|android|mutants [NAME,...] [K/N]|ci|tests|validate SDK DRIVER [NAME,...] [K/N]|phones [NAME,...]|bundle --driver FILE|apk [--internet] [--debug] [--finer FILE] [--out FOLDER]|release [--phone]|icon --out FOLDER [--size N]|<land|lakes|ice|rivers|borders|heights|names|stars> [--check] FILE...|roads [--check] FILE FILE|world [--check] FILE|buildings FILE [TO NOTICE]|cover <--to|--of> FILE FILE...|cover --osm FILE <--country XX|--box WEST,SOUTH,EAST,NORTH> <--to FILE|--of FILE|--measure>|photos <--to|--of> FILE [--name PLACE --when DAY --notice TEXT FILE...]>"
            );
            std::process::exit(2);
        }
    };
    if let Err(e) = outcome {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// The checkout this command was started for. Asked for at run time: when two
/// checkouts share a build directory, cargo may start the binary it built for
/// the other one, and a path baked into it would point there.
fn root() -> PathBuf {
    let package = env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into());
    PathBuf::from(package).parent().expect("workspace root").to_path_buf()
}

/// Cargo, for this checkout, in the checkout's own build directory: with one
/// shared between checkouts, cargo hands out binaries built from the other's
/// sources as up to date, and `ci` would judge those.
fn cargo(root: &Path) -> Command {
    let mut cargo = Command::new("cargo");
    cargo.current_dir(root).env("CARGO_TARGET_DIR", root.join("target"));
    cargo
}

/// Everything a change must pass, cheapest first; stops at the first failure.
fn ci(root: &Path) -> Result<(), String> {
    let start = Instant::now();
    let mut report = Vec::new();
    let mut step = |name: &str, run: &dyn Fn() -> Result<String, String>| -> Result<(), String> {
        println!("ci: {name}");
        let start = Instant::now();
        let found = run().map_err(|e| format!("{e}\nci: FAILED: {name}"))?;
        // (A warning is a line of its own.)
        let (found, warning) = found.split_at(found.find('\n').unwrap_or(found.len()));
        report.push(format!("ci: {name}: {found} ({:.1} s){warning}", start.elapsed().as_secs_f64()));
        Ok(())
    };
    let no_git = env::var_os("ATLAS_NO_GIT").is_some_and(|v| v == "1");
    step("ledger is append-only", &|| ledger::check_against_git(root, no_git))?;
    step("no test and no mutant was ever deleted", &|| history::check(root, no_git))?;
    step("SPIR-V is what the shaders compile to", &|| check_shaders(root).map(|()| format!("{} modules identical", SHADERS.len())))?;
    step("the system is declared as its headers do", &|| system::check(root))?;
    step("formatted, and no warnings in any build", &|| {
        run(cargo(root).args(["fmt", "--all", "--check"]));
        run(cargo(root).args(["clippy", "-q", "--workspace", "--all-targets", "--", "-D", "warnings"]));
        // Code that exists in debug builds only leaves other warnings behind.
        run(cargo(root).args(["clippy", "-q", "--release", "-p", "atlas_app", "--", "-D", "warnings"]));
        for apart in [&DEBUG[..], &INTERNET[..]] {
            run(cargo(root).args(["clippy", "-q"]).args(apart).args(["--all-targets", "--", "-D", "warnings"]));
        }
        // (With both there is no page about the internet, and so none of its tests.)
        let both = ["--lib", "--test", "both*", "--", "-D", "warnings"];
        run(cargo(root).args(["clippy", "-q"]).args(DEBUG).args(INTERNET).args(both));
        Ok("clean".into())
    })?;
    step("release build", &|| {
        run(cargo(root).args(["build", "--release", "-p", "atlas_app"]));
        Ok("built".into())
    })?;
    step("the numbers in README.md", &|| {
        claims::check(root, &root.join("target/release").join(format!("atlas{}", env::consts::EXE_SUFFIX)))
    })?;
    step("what programs cost is not asked in the program", &|| {
        phones::has_none_of_it(&root.join("target/release").join(format!("atlas{}", env::consts::EXE_SUFFIX)))
    })?;
    step("Android type-check", &|| {
        android(root);
        Ok("passed".into())
    })?;
    step("all that the program needs is there on Android", &|| system::links(root))?;
    step("Android package", &|| apk::ci(root))?;
    let more = || Ok::<_, String>([ships(root)?, apart(root)?].into_iter().flatten().collect());
    step("tests", &|| ledger::run_tests(root, more()?, beside::at_once()?, &mut std::io::stdout()))?;
    println!("\n{}\nci: all green in {:.0} s", report.join("\n"), start.elapsed().as_secs_f64());
    Ok(())
}

/// Whether this is a machine that has all: the others have no code for windows.
const A_MAC: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

fn run(cmd: &mut Command) {
    let status = cmd.status().unwrap_or_else(|e| panic!("cannot start {cmd:?}: {e}"));
    if !status.success() {
        eprintln!("failed: {cmd:?}");
        std::process::exit(1);
    }
}

/// Where the Android SDK may be.
fn sdk_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Ok(v) = env::var(var) {
            out.push(PathBuf::from(v));
        }
    }
    if let Ok(home) = env::var("HOME") {
        out.push(Path::new(&home).join("Library/Android/sdk"));
        out.push(Path::new(&home).join("Android/Sdk"));
    }
    out
}

fn ndk_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for var in ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"] {
        if let Ok(v) = env::var(var) {
            out.push(PathBuf::from(v));
        }
    }
    for sdk in sdk_roots() {
        if let Ok(rd) = fs::read_dir(sdk.join("ndk")) {
            let mut versions: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
            versions.sort();
            versions.reverse(); // newest first
            out.extend(versions);
        }
    }
    out
}

fn find_in_ndk(relative_glob_dir: &str, file: &str) -> Option<PathBuf> {
    // `relative_glob_dir` contains one `*` path component (the host tag).
    let (before, after) = relative_glob_dir.split_once('*').expect("one wildcard");
    for ndk in ndk_roots() {
        let Ok(rd) = fs::read_dir(ndk.join(before)) else { continue };
        for host in rd.filter_map(|e| e.ok()) {
            let candidate = host.path().join(after.trim_start_matches('/')).join(file);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

fn tool(env_var: &str, name: &str) -> PathBuf {
    if let Ok(v) = env::var(env_var) {
        return PathBuf::from(v);
    }
    find_in_ndk("shader-tools/*", name).unwrap_or_else(|| PathBuf::from(name))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// (source file and what is defined for it, Rust identifier, generated module of the owning crate, and
/// the values each of its settings is tried with: `constant_id` 0, 1, ...)
type Shader = (&'static str, &'static str, &'static str, &'static [&'static [u32]]);

const SHADERS: &[Shader] = &[
    // It gets the settings of globe.frag, of which it has a few, and two of its own.
    (
        "globe.vert",
        "GLOBE_VERT",
        "crates/atlas_globe/src/shaders_gen.rs",
        &[
            &[0, 1],
            &[0],
            &[0],
            &[0],
            &[0],
            &[0],
            &[0],
            &[0],
            &[0, 1],
            &[0],
            &[0],
            &[0],
            &[0],
            &[0],
            &[0, 1],
            &[0, 1],
            &[3e-4f32.to_bits()],
            &[0, 1],
            &[0, 1],
            &[0],
            &[0],
            &[0, 1],
            &[0, 2],
            &[0],
            &[0],
            &[0],
        ],
    ),
    // The parts and the output in every combination. Numbers of steps decide
    // nothing, so one of each will do. But one step towards the sun is a formula
    // (atlas_globe::ATMOSPHERE_TIERS), and nothing else is handed over.
    (
        "globe.frag",
        "GLOBE_FRAG",
        "crates/atlas_globe/src/shaders_gen.rs",
        &[
            &[0, 1],
            &[0, 1],
            &[16],
            &[1],
            &[0, 1, 2],
            &[0, 1],
            &[24],
            &[0, 1],
            &[0, 1],
            &[255],
            &[0, 1],
            &[0, 1],
            &[0, 1],
            &[0, 1],
            &[0, 1],
            &[0, 1],
            &[0],
            &[0],
            &[0, 1],
            &[512f32.to_bits()],
            &[0, 1],
            &[0, 1],
            &[0, 1, 2],
            &[0, 1],
            &[0, 1],
            &[0, 1],
        ],
    ),
    ("air_table.vert", "AIR_TABLE_VERT", "crates/atlas_globe/src/shaders_gen.rs", &[]),
    ("air_table.frag", "AIR_TABLE_FRAG", "crates/atlas_globe/src/shaders_gen.rs", &[]),
    ("enlarge.vert", "ENLARGE_VERT", "crates/atlas_engine/src/shaders_gen.rs", &[]),
    ("enlarge.frag", "ENLARGE_FRAG", "crates/atlas_engine/src/shaders_gen.rs", &[]),
    ("land.vert", "LAND_VERT", "crates/atlas_land/src/shaders_gen.rs", &[]),
    ("cover.vert", "COVER_VERT", "crates/atlas_land/src/shaders_gen.rs", &[]),
    // For land alone, for land with ice, and for ice.
    (
        "cover.frag",
        "COVER_FRAG",
        "crates/atlas_land/src/shaders_gen.rs",
        &[&[paint::LAND_ALONE.to_bits(), paint::LAND.to_bits(), paint::ICE.to_bits()]],
    ),
    // For a land without roads, and for one with some.
    ("line.vert", "LINE_VERT", "crates/atlas_land/src/shaders_gen.rs", &[&[0, 1]]),
    ("line.frag", "LINE_FRAG", "crates/atlas_land/src/shaders_gen.rs", &[&[0, 1]]),
    ("name.vert", "NAME_VERT", "crates/atlas_names/src/shaders_gen.rs", &[]),
    ("name.frag", "NAME_FRAG", "crates/atlas_names/src/shaders_gen.rs", &[]),
    // For a display that is turned by one quarter, by two and by three. (A program that asks whether it is
    // would be another one also where no display ever is.)
    ("name.vert -DTURNED", "NAME_TURNED_VERT", "crates/atlas_names/src/shaders_gen.rs", &[&[1, 2, 3]]),
    ("name.frag -DTURNED", "NAME_TURNED_FRAG", "crates/atlas_names/src/shaders_gen.rs", &[&[1, 2, 3]]),
    // For the program that helps to find faults only, and for a display that is turned in any way or in none.
    ("panel.vert", "PANEL_VERT", "crates/atlas_engine/src/panel/shaders_gen.rs", &[&[0, 1, 2, 3]]),
    ("panel.frag", "PANEL_FRAG", "crates/atlas_engine/src/panel/shaders_gen.rs", &[&[0, 1, 2, 3]]),
    // For tests only.
    ("probe.vert", "PROBE_VERT", "tests/e2e/src/probe_gen.rs", &[]),
    ("probe.frag", "PROBE_FRAG", "tests/e2e/src/probe_gen.rs", &[]),
    ("wall.vert", "WALL_VERT", "tests/e2e/src/probe_gen.rs", &[]),
    ("wall.frag", "WALL_FRAG", "tests/e2e/src/probe_gen.rs", &[]),
    ("ground.vert", "GROUND_VERT", "crates/atlas_ground/src/shaders_gen.rs", &[]),
    ("ground.frag", "GROUND_FRAG", "crates/atlas_ground/src/shaders_gen.rs", &[]),
    // With air or without, for flat faces and for curved ones; it gets the settings of house.frag, too.
    ("house.vert", "HOUSE_VERT", "crates/atlas_houses/src/shaders_gen.rs", &[&[0, 1], &[0, 1], &[0], &[0], &[1], &[0.1f32.to_bits()]]),
    ("house.frag", "HOUSE_FRAG", "crates/atlas_houses/src/shaders_gen.rs", &[&[0, 1], &[0, 1], &[0, 1, 2], &[0, 1], &[255, 1023]]),
];

/// Every way to take one value from each list.
fn combinations(lists: &[&[u32]]) -> Vec<Vec<u32>> {
    lists.iter().fold(vec![vec![]], |made, values| made.iter().flat_map(|m| values.iter().map(|v| [&m[..], &[*v]].concat())).collect())
}

/// Every way in which the engine cuts a program. It never says that there are roads, or what covers the land, and no land for
/// them, nor that the air comes out of a table and there is none (`atlas_globe::pipeline_key`), and
/// there would be nearly twice as many ways to try if it did. A program that reads an aurora out of
/// an image works out none, and what fills that image does nothing else (`atlas_globe::aurora`).
/// And a ground with a surface has no land, nothing that lies on that, and no such table, but it alone has photos. (Its aurora comes out of an image all
/// the same.)
fn ways(file: &str, settings: &[&[u32]]) -> Vec<Vec<u32>> {
    const AIR: usize = 0;
    const AURORA: usize = 5;
    const LAND: usize = 10;
    const ON_LAND: [usize; 4] = [11, 12, 13, ROADS];
    const ROADS: usize = 20;
    const AIR_TABLE: usize = 21;
    const AURORA_IMAGE: usize = 22;
    const GROUND: usize = 23;
    const COVER: usize = 24;
    const PHOTOS: usize = 25;
    let mut ways = combinations(settings);
    if !file.starts_with("globe.") {
        return ways;
    }
    let nothing_else = |way: &[u32]| {
        (0..settings.len()).filter(|n| *n != AURORA_IMAGE).all(|n| settings[n].len() == 1 || way[n] == u32::from(n == AURORA))
    };
    let is_bare = |way: &[u32]| [LAND, AIR_TABLE].iter().chain(&ON_LAND).all(|part| way[*part] == 0);
    ways.retain(|way| match way[AURORA_IMAGE] {
        _ if way[ROADS].max(way[COVER]) > way[LAND] || way[AIR_TABLE] > way[AIR] => false,
        _ if way[GROUND] == 1 && !is_bare(way) || way[PHOTOS] > way[GROUND] => false,
        0 => true,
        1 => way[AURORA] == 0,
        _ => way[GROUND] == 0 && nothing_else(way),
    });
    ways
}

fn spirv_val() -> Command {
    let mut validator = Command::new(tool("ATLAS_SPIRV_VAL", "spirv-val"));
    validator.args(["--target-env", "vulkan1.1"]);
    validator
}

/// Asks `spirv-val`, or who takes its place, whether a program is valid.
fn validate(mut validator: Command, what: &str, words: &[u32]) -> Result<(), String> {
    let mut running =
        validator.stdin(Stdio::piped()).spawn().map_err(|e| missing(Path::new(validator.get_program()), "ATLAS_SPIRV_VAL", e))?;
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let fed = running.stdin.take().expect("piped stdin").write_all(&bytes);
    let valid = running.wait().map_err(|e| format!("shaders: spirv-val: {e}"))?.success();
    if !valid || fed.is_err() {
        return Err(format!("shaders: spirv-val rejects {what}"));
    }
    Ok(())
}

fn missing(tool: &Path, var: &str, e: std::io::Error) -> String {
    format!("shaders: cannot start {}: {e} (install the Android NDK or set {var})", tool.display())
}

/// The engine hands a program to the driver cut down to what is on. So that has to be `valid`,
/// in every combination of settings.
fn validate_cuts(
    file: &str,
    words: &[u32],
    settings: &[&[u32]],
    valid: impl Fn(&str, &[u32]) -> Result<(), String> + Copy + Send + Sync,
) -> Result<(), String> {
    // There are thousands, and each is a program to start.
    side_by_side(&ways(file, settings), |settings: &Vec<u32>| {
        let what = format!("{file} with the settings {settings:?}");
        let mut room = vec![0; words.len()];
        let cut = atlas_spirv::cut(words, settings, &mut room).map_err(|e| format!("shaders: {what} cannot be cut: {e}"))?;
        valid(&what, cut)
    })
}

/// The program with its ids in the order in which they first appear. Nothing else of it
/// changes, and like that it packs best (`atlas_spirv::Packed`).
fn numbered(file: &str, program: &[u8]) -> Result<Vec<u8>, String> {
    let optimizer = tool("ATLAS_SPIRV_OPT", "spirv-opt");
    let mut running = Command::new(&optimizer)
        .args(["--compact-ids", "-", "-o", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| missing(&optimizer, "ATLAS_SPIRV_OPT", e))?;
    // It reads all of it before it writes anything.
    let fed = running.stdin.take().expect("piped stdin").write_all(program);
    let done = running.wait_with_output().map_err(|e| format!("shaders: spirv-opt: {e}"))?;
    if !done.status.success() || fed.is_err() {
        return Err(format!("shaders: spirv-opt rejects {file}"));
    }
    Ok(done.stdout)
}

/// The source of a shader with that of the files that it includes in their places, and
/// their names. (An included file includes no other.) It is named as in [`SHADERS`], where a file's name may be
/// followed by what `glslc` is told.
fn whole_source(root: &Path, listed: &str) -> Result<(String, Vec<String>), String> {
    let read = |name: &str| fs::read_to_string(root.join("shaders").join(name)).map_err(|e| format!("shaders: {name}: {e}"));
    let (file, _) = listed.split_once(' ').unwrap_or((listed, ""));
    let (mut whole, mut included) = (String::new(), Vec::new());
    for line in read(file)?.split_inclusive('\n') {
        match line.trim_end().strip_prefix("#include \"").and_then(|rest| rest.strip_suffix('"')) {
            Some(name) => {
                whole.push_str(&read(name)?);
                included.push(name.to_string());
            }
            None => whole.push_str(line),
        }
    }
    Ok((whole, included))
}

/// Compiles one shader: the FNV-1a of its whole source and its SPIR-V, validated as a whole and as
/// the engine cuts it. Nothing is written to disk.
fn compile_shader(root: &Path, file: &str, settings: &[&[u32]]) -> Result<(u64, Vec<u32>), String> {
    let glslc = tool("ATLAS_GLSLC", "glslc");
    let mut told = file.split(' ');
    let path = root.join("shaders").join(told.next().expect("a file"));
    let (source, _) = whole_source(root, file)?;

    let compiled = Command::new(&glslc)
        .args(["--target-env=vulkan1.1", "-O", "-Werror", "-o", "-"])
        .args(told)
        .arg(&path)
        .output()
        .map_err(|e| missing(&glslc, "ATLAS_GLSLC", e))?;
    if !compiled.status.success() {
        return Err(format!("shaders: {file} does not compile:\n{}", String::from_utf8_lossy(&compiled.stderr)));
    }
    let bytes = numbered(file, &compiled.stdout)?;
    if bytes.len() % 4 != 0 || bytes.len() < 20 {
        return Err(format!("shaders: {file}: glslc produced {} bytes, which is not SPIR-V", bytes.len()));
    }
    let words: Vec<u32> = bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    if words[0] != 0x0723_0203 {
        return Err(format!("shaders: {file}: bad SPIR-V magic 0x{:08x}", words[0]));
    }

    validate(spirv_val(), file, &words)?;
    // One that finds nothing wrong with half a program has not looked.
    let mut silent = spirv_val();
    silent.stdout(Stdio::null()).stderr(Stdio::null());
    if validate(silent, file, &words[..words.len() / 2]).is_ok() {
        return Err(format!("shaders: spirv-val finds nothing wrong with half of {file}"));
    }
    validate_cuts(file, &words, settings, |what, cut| validate(spirv_val(), what, cut))?;
    Ok((fnv1a64(source.as_bytes()), words))
}

/// Checks all `items`, as many at a time as there are processors. An error if there is
/// something wrong with one of them.
fn side_by_side<T: Sync>(items: &[T], check: impl Fn(&T) -> Result<(), String> + Copy + Send) -> Result<(), String> {
    let at_a_time = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        let shares: Vec<_> = (0..at_a_time)
            .map(|k| items.iter().skip(k).step_by(at_a_time))
            .map(|mut share| scope.spawn(move || share.try_for_each(check)))
            .collect();
        shares.into_iter().try_for_each(|share| share.join().expect("a check that ends"))
    })
}

/// Compiles every shader into its owning crate; returns what was written.
fn generate_shaders(root: &Path) -> Result<String, String> {
    let mut report = Vec::new();
    let mut outputs: Vec<(&str, String)> = Vec::new();
    for &(file, ident, dest, settings) in SHADERS {
        let (source_fnv, words) = compile_shader(root, file, settings)?;
        let bytes = words.len() * 4;

        let mut text = String::new();
        writeln!(text, "/// FNV-1a 64 of `shaders/{file}`; a test fails when the source changes without regenerating.").unwrap();
        writeln!(text, "pub const {ident}_SOURCE_FNV: u64 = 0x{source_fnv:016x};").unwrap();
        writeln!(text, "/// SPIR-V of `shaders/{file}` ({bytes} bytes).").unwrap();
        writeln!(text, "pub static {ident}: [u32; {}] = [", words.len()).unwrap();
        for chunk in words.chunks(8) {
            let line: Vec<String> = chunk.iter().map(|w| format!("0x{w:08x}")).collect();
            writeln!(text, "    {},", line.join(", ")).unwrap();
        }
        writeln!(text, "];\n").unwrap();
        report.push(format!("shaders: {file} -> {bytes} bytes of SPIR-V"));

        match outputs.iter_mut().find(|(d, _)| *d == dest) {
            Some((_, t)) => t.push_str(&text),
            None => outputs.push((dest, text)),
        }
    }
    for (dest, body) in outputs {
        let header = "// @generated by `cargo run -p xtask -- shaders`. Do not edit.\n#![allow(clippy::unreadable_literal)]\n\n";
        fs::write(root.join(dest), format!("{header}{}", body.trim_end().to_string() + "\n"))
            .map_err(|e| format!("shaders: cannot write {dest}: {e}"))?;
        // As `cargo fmt` would leave it, so that unchanged shaders make no diff.
        let package = dest.split('/').nth(1).expect("crates/<package>/src/...");
        run(cargo(root).args(["fmt", "--package", package]));
        report.push(format!("shaders: wrote {dest}"));
    }
    Ok(report.join("\n"))
}

/// Files under `shaders/` that nothing compiles.
fn unlisted_shaders(files: &[String]) -> Vec<String> {
    files.iter().filter(|f| !SHADERS.iter().any(|(listed, ..)| listed == f)).cloned().collect()
}

/// `shaders --check`: compiles every shader in memory and compares it with the
/// checked-in module, word for word. The source hash alone (which is all that
/// `cargo test` can check without glslc) says nothing about the words.
fn check_shaders(root: &Path) -> Result<(), String> {
    let entries = fs::read_dir(root.join("shaders")).map_err(|e| format!("shaders: {e}"))?;
    let mut files: Vec<String> = entries.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    for (listed, ..) in SHADERS {
        let (_, included) = whole_source(root, listed)?;
        files.retain(|file| !included.contains(file));
    }
    let unlisted = unlisted_shaders(&files);
    if !unlisted.is_empty() {
        return Err(format!("shaders: nothing compiles {}: list it in SHADERS (xtask/src/main.rs)", unlisted.join(", ")));
    }
    for &(file, ident, dest, settings) in SHADERS {
        let (source_fnv, words) = compile_shader(root, file, settings)?;
        let text = fs::read_to_string(root.join(dest)).map_err(|e| format!("shaders: {dest}: {e}"))?;
        let expected = SHADERS.iter().filter(|(_, _, d, _)| *d == dest).count();
        let found = text.matches("pub static ").count();
        if found != expected {
            return Err(format!("shaders: {dest} holds {found} modules, {expected} are generated into it"));
        }
        compare_generated(&text, ident, source_fnv, &words).map_err(|e| {
            let version = Command::new(tool("ATLAS_GLSLC", "glslc")).arg("--version").output();
            let version = version.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            format!(
                "shaders: {dest} is not what shaders/{file} compiles to: {e}\n\
                 Run `cargo run -p xtask -- shaders`. If the source did not change, this glslc differs from the one used before:\n{version}"
            )
        })?;
        let ways = ways(file, settings).len();
        println!("shaders: {file}: {} words identical to {dest}, valid cut in each of {ways} ways", words.len());
    }
    Ok(())
}

/// The module `ident` in a generated file: its source hash and its words.
fn parse_generated(text: &str, ident: &str) -> Result<(u64, Vec<u32>), String> {
    let after = |marker: &str| -> Result<&str, String> {
        let mut parts = text.split(marker);
        match (parts.next(), parts.next(), parts.next()) {
            (Some(_), Some(rest), None) => Ok(rest),
            (_, None, _) => Err(format!("`{marker}` is missing")),
            _ => Err(format!("`{marker}` occurs more than once")),
        }
    };
    let hex = |s: &str| -> Result<u64, String> {
        let digits = s.trim().strip_prefix("0x").ok_or_else(|| format!("`{}` is not a hexadecimal word", s.trim()))?;
        u64::from_str_radix(&digits.replace('_', ""), 16).map_err(|e| format!("`{digits}`: {e}"))
    };
    let fnv = after(&format!("pub const {ident}_SOURCE_FNV: u64 = "))?;
    let fnv = hex(fnv.split(';').next().unwrap_or_default())?;
    let array = after(&format!("pub static {ident}: [u32; "))?;
    let (len, body) = array.split_once("] = [").ok_or("malformed array")?;
    let len: usize = len.trim().parse().map_err(|e| format!("array length `{len}`: {e}"))?;
    let (body, _) = body.split_once("];").ok_or("unterminated array")?;
    let mut words = Vec::with_capacity(len);
    for w in body.split(',').filter(|w| !w.trim().is_empty()) {
        words.push(u32::try_from(hex(w)?).map_err(|_| format!("`{}` does not fit 32 bits", w.trim()))?);
    }
    if words.len() != len {
        return Err(format!("{ident} declares {len} words and holds {}", words.len()));
    }
    Ok((fnv, words))
}

/// The checked-in module must equal the freshly compiled one: hash and words.
fn compare_generated(text: &str, ident: &str, source_fnv: u64, words: &[u32]) -> Result<(), String> {
    let (recorded_fnv, recorded) = parse_generated(text, ident)?;
    if recorded_fnv != source_fnv {
        return Err(format!("recorded source hash 0x{recorded_fnv:016x}, the source has 0x{source_fnv:016x}"));
    }
    if recorded.len() != words.len() {
        return Err(format!("{} words are checked in, {} were compiled", recorded.len(), words.len()));
    }
    match (0..words.len()).find(|&i| recorded[i] != words[i]) {
        Some(i) => Err(format!("word {i} is 0x{:08x}, compiled 0x{:08x} (the recorded source hash is right)", recorded[i], words[i])),
        None => Ok(()),
    }
}

fn abi(root: &Path) {
    let include = match env::var("ATLAS_VULKAN_INCLUDE") {
        Ok(v) => PathBuf::from(v),
        Err(_) => find_in_ndk("toolchains/llvm/prebuilt/*/sysroot/usr/include", "vulkan/vulkan_core.h")
            .map(|p| p.parent().unwrap().parent().unwrap().to_path_buf())
            .expect("vulkan_core.h not found: set ATLAS_VULKAN_INCLUDE or install the Android NDK"),
    };
    let tmp = root.join("target/xtask-abi");
    let inc = tmp.join("include");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&inc).expect("create temp dir");
    // Expose only the Vulkan headers, not the rest of the (Android) sysroot.
    for dir in ["vulkan", "vk_video"] {
        std::os::unix::fs::symlink(include.join(dir), inc.join(dir)).expect("symlink headers");
    }

    let cc = env::var("CC").unwrap_or_else(|_| "cc".into());
    let includes = "#include <stdio.h>\n#include <stddef.h>\n#include <stdint.h>\n#include <vulkan/vulkan_core.h>\n\
                    #include <vulkan/vulkan_metal.h>\n#include <vulkan/vulkan_android.h>\n#include <vulkan/vk_icd.h>\n";

    // Function signatures. Each Rust declaration, written out as a C function
    // pointer type, initialises a variable of the header's `PFN_` type. With
    // -Werror the compiler rejects any difference in arity, width, signedness,
    // pointee type or constness.
    let sigs = atlas_vk::abi_signatures();
    let sig_source = |sigs: &[(String, String)]| {
        let mut c = String::from(includes);
        for (name, sig) in sigs {
            writeln!(c, "static const PFN_{name} sig_{name} = ({})0;", c_fn_pointer(sig)).unwrap();
        }
        c.push_str("int main(void) {\n");
        for (name, _) in sigs {
            writeln!(c, "  (void)sig_{name};").unwrap();
        }
        c.push_str("  return 0;\n}\n");
        c
    };
    let compiles = |name: &str, source: &str, quiet: bool| -> bool {
        let path = tmp.join(name);
        fs::write(&path, source).expect("write signature probe");
        let mut cmd = Command::new(&cc);
        cmd.args(["-std=c11", "-Wall", "-Werror", "-fsyntax-only", "-I"]).arg(&inc).arg(&path);
        if quiet {
            cmd.stderr(std::process::Stdio::null());
        }
        cmd.status().expect("start C compiler").success()
    };
    if !compiles("signatures.c", &sig_source(&sigs), false) {
        eprintln!("abi: a function signature in atlas_vk disagrees with the Vulkan header (see the compiler output above)");
        std::process::exit(1);
    }
    // The check must have teeth: three deliberately wrong signature sets have
    // to be rejected, or an accepting compiler proves nothing.
    type Mutate = fn(&str) -> Option<String>;
    let mutants: [(&str, Mutate); 3] = [
        ("an argument dropped", |sig| {
            let (head, tail) = sig.split_once(')')?;
            let (kept, _) = head.rsplit_once(", ")?;
            Some(format!("{kept}){tail}"))
        }),
        ("u32 widened to u64", |sig| {
            sig.contains("(u32, ")
                .then(|| sig.replacen("(u32, ", "(u64, ", 1))
                .or_else(|| sig.contains(", u32").then(|| sig.replacen(", u32", ", u64", 1)))
        }),
        ("*const turned into *mut", |sig| sig.contains("*const Vk").then(|| sig.replacen("*const Vk", "*mut Vk", 1))),
    ];
    for (what, mutate) in mutants {
        let mut wrong = sigs.clone();
        let target = wrong.iter_mut().find_map(|(_, sig)| mutate(sig).map(|m| *sig = m));
        assert!(target.is_some(), "no signature to mutate for: {what}");
        assert!(
            !compiles("signatures_mutant.c", &sig_source(&wrong), true),
            "the C compiler accepted a wrong signature ({what}): the check is void"
        );
    }
    let header_version = fs::read_to_string(include.join("vulkan/vulkan_core.h"))
        .ok()
        .and_then(|h| h.lines().find(|l| l.starts_with("#define VK_HEADER_VERSION ")).map(|l| l.trim().to_string()))
        .unwrap_or_default();
    let mut text = format!(
        "# Each declaration below was accepted by a C compiler as the header's PFN_ type ({header_version}).\n\
         # Regenerate: cargo run -p xtask -- abi\n"
    );
    for (name, sig) in &sigs {
        writeln!(text, "sig {name} {sig}").unwrap();
    }
    let dest = root.join("crates/atlas_vk/abi/signatures.txt");
    fs::write(&dest, &text).expect("write signatures.txt");
    println!("abi: wrote {} ({} signatures, 3 mutants rejected)", dest.display(), sigs.len());

    // Field types. Sizes and offsets cannot tell a float from a uint32_t, a
    // pointer from a handle, or `const float*` from `const uint64_t*`. For
    // every field, a pointer to it initialises a pointer to the C type that
    // the Rust declaration stands for; with -Werror any other type is rejected.
    let fields = atlas_vk::abi_field_types();
    let field_source = |fields: &[(String, String)]| {
        let mut c = String::from(includes);
        for (n, (key, ty)) in fields.iter().enumerate() {
            let (st, field) = key.split_once('.').expect("Struct.field");
            writeln!(c, "__attribute__((unused)) static void field_{n}({st} *s) {{ {} = &s->{field}; (void)p; }}", c_pointer_to(ty))
                .unwrap();
        }
        c.push_str("int main(void) { return 0; }\n");
        c
    };
    if !compiles("fields.c", &field_source(&fields), false) {
        eprintln!("abi: a structure field in atlas_vk has another type than in the Vulkan header (see the compiler output above)");
        std::process::exit(1);
    }
    let field_mutants: [(&str, &str, &str); 3] = [
        ("a float declared as u32", "f32", "u32"),
        ("a pointee changed", "*const f32", "*const u64"),
        ("a pointer declared as the handle itself", "*const VkSemaphore", "VkSemaphore"),
    ];
    for (what, from, to) in field_mutants {
        let mut wrong = fields.clone();
        let target = wrong.iter_mut().find(|(_, ty)| ty == from).map(|(_, ty)| *ty = to.to_string());
        assert!(target.is_some(), "no field to mutate for: {what}");
        assert!(
            !compiles("fields_mutant.c", &field_source(&wrong), true),
            "the C compiler accepted a wrong field type ({what}): the check is void"
        );
    }
    let mut text = format!(
        "# The type of each field below was accepted by a C compiler as the header's ({header_version}).\n\
         # Regenerate: cargo run -p xtask -- abi\n"
    );
    for (key, ty) in &fields {
        writeln!(text, "field {key} {ty}").unwrap();
    }
    let dest = root.join("crates/atlas_vk/abi/fields.txt");
    fs::write(&dest, &text).expect("write fields.txt");
    println!("abi: wrote {} ({} fields, 3 mutants rejected)", dest.display(), fields.len());

    let mut c = String::from(includes);
    c.push_str("int main(void) {\n");
    for (key, _) in atlas_vk::abi_table() {
        let (kind, name) = key.split_once(' ').expect("kind name");
        match kind {
            "size" => writeln!(c, "  printf(\"size {name} %zu\\n\", sizeof({name}));").unwrap(),
            "align" => writeln!(c, "  printf(\"align {name} %zu\\n\", _Alignof({name}));").unwrap(),
            "off" => {
                let (ty, field) = name.split_once('.').expect("type.field");
                writeln!(c, "  printf(\"off {name} %zu\\n\", offsetof({ty}, {field}));").unwrap();
            }
            "const" => writeln!(c, "  printf(\"const {name} %llu\\n\", (unsigned long long)({name}));").unwrap(),
            other => panic!("unknown ABI entry kind {other}"),
        }
    }
    c.push_str("  return 0;\n}\n");
    let c_path = tmp.join("probe.c");
    let exe = tmp.join("probe");
    fs::write(&c_path, c).expect("write probe");
    run(Command::new(&cc).arg("-std=c11").arg("-I").arg(&inc).arg("-o").arg(&exe).arg(&c_path));
    let out = Command::new(&exe).output().expect("run probe");
    assert!(out.status.success(), "probe failed");
    let text = format!(
        "# Produced by a C compiler from vulkan_core.h ({header_version}), LP64.\n# Regenerate: cargo run -p xtask -- abi\n{}",
        String::from_utf8(out.stdout).expect("utf8")
    );
    let dest = root.join("crates/atlas_vk/abi/expected.txt");
    fs::write(&dest, &text).expect("write expected.txt");
    println!("abi: wrote {} ({} entries)", dest.display(), text.lines().count() - 2);
}

/// A Rust type from `atlas_vk`'s command tables as the C type it stands for.
fn c_type(t: &str) -> String {
    let t = t.trim();
    if let Some(rest) = t.strip_prefix("*const ") {
        return format!("{} const *", c_type(rest));
    }
    if let Some(rest) = t.strip_prefix("*mut ") {
        return format!("{} *", c_type(rest));
    }
    match t {
        "c_void" => "void",
        "c_char" => "char",
        "c_int" => "int",
        "c_long" => "long",
        "c_ulong" => "unsigned long",
        "i8" => "int8_t",
        "u8" => "uint8_t",
        "u16" => "uint16_t",
        "i64" => "int64_t",
        "f64" => "double",
        "ANativeWindow" => "struct ANativeWindow",
        "u32" => "uint32_t",
        "i32" => "int32_t",
        "u64" => "uint64_t",
        "usize" => "size_t",
        "f32" => "float",
        "Alloc" => "VkAllocationCallbacks const *",
        vulkan_name => vulkan_name,
    }
    .to_string()
}

/// The C declaration of `p`, a pointer to a field of Rust type `ty`.
fn c_pointer_to(ty: &str) -> String {
    match ty.strip_prefix('[').and_then(|t| t.strip_suffix(']')).and_then(|t| t.rsplit_once(';')) {
        Some((element, len)) => format!("{} (*p)[{}]", c_type(element), len.trim()),
        None => format!("{} *p", c_type(ty)),
    }
}

/// `fn(A, B) -> R` as the C type `R (VKAPI_PTR *)(A, B)`.
fn c_fn_pointer(sig: &str) -> String {
    let inner = sig.strip_prefix("fn(").expect("signature starts with fn(");
    let (args, ret) = match inner.rsplit_once(") -> ") {
        Some((args, ret)) => (args, c_type(ret)),
        None => (inner.strip_suffix(')').expect("signature ends with )"), "void".to_string()),
    };
    let args: Vec<String> = args.split(',').map(c_type).filter(|a| !a.is_empty()).collect();
    format!("{ret} (VKAPI_PTR *)({})", if args.is_empty() { "void".to_string() } else { args.join(", ") })
}

fn android(root: &Path) {
    // All of the program for Android, on ARM and as in an emulator, without a warning: nothing else looks
    // at what is only there. No linker or NDK is needed for that; it needs
    // `rustup target add aarch64-linux-android x86_64-linux-android`.
    for target in ["aarch64-linux-android", "x86_64-linux-android"] {
        for build in [&[][..], &["--release"]] {
            // (A character of C has a sign on some systems and none on others, and so there are casts
            // that do something on some of them.)
            let lints = ["--", "-D", "warnings", "-A", "clippy::unnecessary_cast"];
            let what = ["--target", target, "-p", "atlas_android", "-p", "atlas_app"];
            let [debug, internet] = ["atlas_android/debug", "atlas_android/internet"];
            for package in [&[][..], &["--features", debug], &["--features", internet], &["--features", debug, "--features", internet]] {
                run(cargo(root).args(["clippy", "-q"]).args(build).args(what).args(package).args(lints));
            }
        }
        println!("android: {target} type-checks");
    }
}

/// `tests`: that every test in the ledger ran and passed, and the program as it ships. If that cannot be built
/// the rest is tried all the same: whoever reads the log of another machine wants to know all of it.
fn tests(root: &Path) -> Result<(), String> {
    let (mut more, mut wrong) = (Vec::new(), String::new());
    for some in [ships(root), apart(root)] {
        match some {
            Ok(runs) => more.extend(runs),
            Err(why) => wrong += &format!("\n{why}"),
        }
    }
    let found = ledger::run_tests(root, more, beside::at_once()?, &mut std::io::stdout());
    let found = found.map_err(|e| format!("{e}{wrong}"))?;
    if !wrong.is_empty() {
        return Err(format!("\ntests: {found}{wrong}"));
    }
    println!("\ntests: {found}");
    Ok(())
}

/// What is said of a test file that starts what ships.
const AS_IT_SHIPS: &str = " as it ships";

/// The tests that start a program once more, with the ones that a release build makes. What cargo
/// builds for tests has the standard library, unwinds when something fails, and is compiled in another
/// way: none of that is so in what ships (docs/parts/sys.md).
fn ships(root: &Path) -> Result<Vec<beside::Run>, String> {
    for package in ["ends", "atlas_app"] {
        // (One by one: what one asks of a crate that both have is no business of the other.)
        let built = cargo(root).args(["build", "--release", "-p", package]).status().map_err(|e| format!("cannot start cargo: {e}"))?;
        if !built.success() {
            return Err(format!("tests: {package} does not build as it ships"));
        }
    }
    // Numbers, memory, files and threads. (Not linked as one piece, which takes minutes and changes
    // nothing within a function.) Then how a program begins and ends, by one that can be made to fail, and `atlas`
    // itself: its options and files, what it says to wrong ones, in a bundle and in a window.
    let in_pieces = ["--config", "profile.release.lto=false", "--config", "profile.release.codegen-units=16"];
    let mut files = ledger::built(root, &[&["-p", "atlas_sys", "--release"], &in_pieces[..]].concat())?;
    files.extend(ledger::built(root, &["--workspace"])?.into_iter().filter(|file| STARTING.contains(&&*file.crate_root)));
    let mut runs = Vec::new();
    for file in &files {
        for mut run in beside::runs(file, &source(root, &file.crate_root)?) {
            run.command.env("ATLAS_PROGRAMS", root.join("target/release")).args(ANSWERED.iter().flat_map(|name| ["--skip", name]));
            run.name += AS_IT_SHIPS;
            runs.push(run);
        }
    }
    Ok(runs)
}

/// What only the debug package for phones has (docs/parts/debug.md) is behind the feature `debug` of these packages, and
/// so are the test files whose names begin like that. All of it is built in calls of its own: cargo unites the features of
/// all that it builds in one, and every other test is to go on testing what everybody gets.
#[rustfmt::skip]
const DEBUG: [&str; 10] = [
    "-p", "atlas_window", "-p", "atlas_app", "-p", "atlas_android", "-p", "e2e",
    "--features", "atlas_window/debug,atlas_app/debug,atlas_android/debug,e2e/debug",
];

/// The same for what only the packages with internet have (docs/parts/internet.md and docs/parts/ask.md), and its feature `internet`. (The
/// switch is tested on the phone that is played, without the rest of the program. Hence the last one.)
#[rustfmt::skip]
const INTERNET: [&str; 14] = [
    "-p", "atlas_sys", "-p", "atlas_live", "-p", "atlas_window", "-p", "atlas_app", "-p", "atlas_android", "-p", "e2e",
    "--features", "atlas_sys/internet,atlas_live/internet,atlas_window/internet,atlas_app/internet,atlas_android/internet,e2e/internet,atlas_app/stand-in",
];

/// What cargo is asked for to build all tests that `cargo test --workspace` leaves out, one call after the other: those of either, and what is
/// only there with both.
fn apart_tests() -> [Vec<&'static str>; 3] {
    let debug = [&DEBUG[..], &["--test", "debug*"]].concat();
    let internet = [&INTERNET[..], &["--test", "internet*"]].concat();
    let both = [&DEBUG[..], &INTERNET[..], &["--test", "both*"]].concat();
    [debug, internet, both]
}

fn apart(root: &Path) -> Result<Vec<beside::Run>, String> {
    let mut runs = Vec::new();
    for asked in apart_tests() {
        for file in ledger::built(root, &asked)? {
            runs.extend(beside::runs(&file, &source(root, &file.crate_root)?));
        }
    }
    Ok(runs)
}

fn source(root: &Path, file: &str) -> Result<String, String> {
    fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"))
}

/// The files with tests that start a program. (`e2e_what_ships_can_be_tested` in rules.rs compares this list and the next one
/// with what is there.)
const STARTING: [&str; 17] = [
    "crates/atlas_app/tests/buildings.rs",
    "crates/atlas_app/tests/bundle.rs",
    "crates/atlas_app/tests/ground.rs",
    "crates/atlas_app/tests/cover.rs",
    "crates/atlas_app/tests/live.rs",
    "crates/atlas_app/tests/moon.rs",
    "crates/atlas_app/tests/names.rs",
    "crates/atlas_app/tests/night.rs",
    "crates/atlas_app/tests/options.rs",
    "crates/atlas_app/tests/photos.rs",
    "crates/atlas_app/tests/planets.rs",
    "crates/atlas_app/tests/relief.rs",
    "crates/atlas_app/tests/requests.rs",
    "crates/atlas_app/tests/stars.rs",
    "crates/atlas_app/tests/window.rs",
    "crates/atlas_app/tests/world.rs",
    "tests/ends/tests/ends.rs",
];

/// Those of these tests that have the driver answer something wrong (`ATLAS_ANSWERS`), which only a build for
/// tests can do.
const ANSWERED: [&str; 22] = [
    "e2e_a_clock_that_says_nothing_is_no_timer",
    "e2e_a_table_of_the_air_that_cannot_be_made_is_said",
    "e2e_a_world_that_cannot_be_enlarged_is_said",
    "e2e_no_memory_for_the_buildings_is_said",
    "e2e_no_memory_for_the_land_is_said",
    "e2e_no_memory_for_the_names_is_said",
    "e2e_no_memory_for_the_relief_is_said",
    "e2e_no_memory_for_the_stars_is_said",
    "e2e_one_file_shows_its_land_without_a_table_of_the_air",
    "e2e_powervr_has_northern_lights_out_of_an_image_or_none",
    "e2e_window_at_rest_shows_names_that_come_late",
    "e2e_window_at_rest_shows_relief_that_comes_late",
    "e2e_window_enlarges_a_smaller_world",
    "e2e_window_goes_on_when_the_names_cannot_come",
    "e2e_window_goes_on_when_the_stars_cannot_come",
    "e2e_window_goes_on_when_there_is_no_memory_for_the_air",
    "e2e_window_goes_on_when_there_is_no_memory_for_the_land",
    "e2e_window_goes_on_when_there_is_no_memory_for_the_relief",
    "e2e_window_knows_what_there_is_no_memory_for",
    "e2e_window_keeps_the_land_when_there_is_no_memory_for_the_ice",
    "e2e_window_shows_the_buildings_when_it_cannot_enlarge",
    "e2e_window_with_a_smaller_world_says_that_it_is_the_land",
];

/// What libtest and cargo print about a test run.
mod libtest {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Outcome {
        Ok,
        Failed,
        Ignored,
    }

    /// `test <name> ... ok|FAILED|ignored[, reason]`, the line libtest prints
    /// for each test. The name loses the ` - should panic` libtest adds.
    pub fn line(line: &str) -> Option<(&str, Outcome)> {
        let (name, outcome) = line.strip_prefix("test ")?.rsplit_once(" ... ")?;
        let outcome = match outcome.split([',', ' ']).next()? {
            "ok" => Outcome::Ok,
            "FAILED" => Outcome::Failed,
            "ignored" => Outcome::Ignored,
            _ => return None,
        };
        Some((name.strip_suffix(" - should panic").unwrap_or(name), outcome))
    }

    /// Whether a program that said how many tests there will be has told of each, and said at the end what came of
    /// them. One that leaves early may end as if all was well.
    pub fn whole(stdout: &str) -> Result<(), String> {
        let announced = |l: &str| l.strip_prefix("running ")?.split_once(" test")?.0.parse::<usize>().ok();
        let (mut open, mut results) = (None, 0);
        for l in stdout.lines() {
            if let Some(count) = announced(l) {
                open = Some((count, 0));
            } else if l.starts_with("test result: ") {
                match open.take() {
                    Some((count, told)) if count == told => results += 1,
                    Some((count, told)) => return Err(format!("told of {told} tests, and there are {count}")),
                    None => return Err("a result of nothing".into()),
                }
            } else if let (Some((_, told)), Some(_)) = (&mut open, line(l)) {
                *told += 1;
            }
        }
        if open.is_some() || results == 0 { Err("ended without a result".into()) } else { Ok(()) }
    }

    /// Number of tests that passed, over every `test result:` line.
    pub fn passed(stdout: &str) -> usize {
        let count = |l: &str| l.strip_prefix("test result: ")?.split_once(" passed")?.0.rsplit(' ').next()?.parse::<usize>().ok();
        stdout.lines().filter_map(count).sum()
    }
}

/// The test ledger against git (nothing was taken out of it) and against
/// reality (every test in it ran, and passed). What the ledger's own test
/// (`tests/e2e/tests/ledger.rs`) cannot know: that test only reads sources.
mod ledger {
    use super::beside::{self, Again, Run};
    use super::json::{self, Json};
    use super::libtest::Outcome;
    use std::collections::{BTreeMap, BTreeSet};
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::Duration;

    const PATH: &str = "tests/e2e/LEDGER.txt";

    /// The tests the ledger lists, without their hashes. (It also records the
    /// helpers of tests, `file.rs::<helpers>`, which do not run by themselves.)
    pub fn entries(text: &str) -> BTreeSet<String> {
        let lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
        let names = lines.map(|l| l.split_once(" @ ").map_or(l, |(entry, _)| entry));
        names.filter(|n| !n.ends_with("::<helpers>")).map(String::from).collect()
    }

    /// The first line of `base` that `current` does not have, in order.
    /// Branches merged in parallel may have put lines in between.
    pub fn lost_line<'a>(base: &'a str, current: &str) -> Option<&'a str> {
        let mut current = current.lines().map(str::trim_end);
        base.lines().map(str::trim_end).find(|line| !current.any(|c| c == *line))
    }

    /// Everything the ledger held where this branch left `origin/main` (or at
    /// `HEAD` without that ref) must still be in the working tree's ledger.
    /// Returns what it was compared with.
    pub fn check_against_git(root: &Path, no_git: bool) -> Result<String, String> {
        let git = |args: &[&str]| -> Result<String, String> {
            let out = Command::new("git").current_dir(root).args(args).output().map_err(|e| format!("cannot start git: {e}"))?;
            if out.status.success() {
                Ok(String::from_utf8_lossy(&out.stdout).into_owned())
            } else {
                Err(format!("`git {}` failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
            }
        };
        let base = || -> Result<(String, String), String> {
            git(&["rev-parse", "--verify", "HEAD^{commit}"])?;
            let main = "refs/remotes/origin/main";
            let (what, commit) = match git(&["rev-parse", "--verify", "--quiet", &format!("{main}^{{commit}}")]) {
                Ok(_) => ("the merge base with origin/main", git(&["merge-base", "HEAD", main])?),
                Err(_) => {
                    eprintln!(
                        "\n{0}\nWARNING: there is no origin/main here, so the ledger is compared with HEAD, which\n         \
                         shows uncommitted edits only. `git fetch origin main` for the full check.\n{0}\n",
                        "*".repeat(78)
                    );
                    ("HEAD (there is no origin/main)", git(&["rev-parse", "HEAD"])?)
                }
            };
            let commit = commit.trim();
            let text = git(&["show", &format!("{commit}:{PATH}")])?;
            Ok((format!("{what}, {}", &commit[..commit.len().min(10)]), text))
        };
        let (what, base) = match base() {
            Ok(found) => found,
            Err(e) if no_git => {
                let warning = "NOT CHECKED against git (ATLAS_NO_GIT=1): lines may have been deleted from it";
                eprintln!("\n{0}\nWARNING: the ledger was {warning}\n         {e}\n{0}\n", "*".repeat(78));
                return Ok(warning.into());
            }
            Err(e) => {
                return Err(format!(
                    "ledger: cannot tell whether lines were deleted: {e}\nSet ATLAS_NO_GIT=1 to go on without this check."
                ));
            }
        };
        let current = std::fs::read_to_string(root.join(PATH)).map_err(|e| format!("ledger: {PATH}: {e}"))?;
        match lost_line(&base, &current) {
            None => Ok(format!("all {} lines of {what} are there", base.lines().count())),
            Some(line) => Err(format!("ledger: {PATH} is append-only, but this line of {what} is gone or was moved:\n  {line}")),
        }
    }

    /// One test executable and the source file of its crate root.
    #[derive(Debug, PartialEq, Eq)]
    pub struct Binary {
        /// Path from the repository root.
        pub crate_root: String,
        pub package_dir: PathBuf,
        pub executable: PathBuf,
    }

    /// The test executables among cargo's `--message-format=json` messages.
    pub fn binaries(messages: &str, root: &Path) -> Result<Vec<Binary>, String> {
        let mut out = Vec::new();
        for line in messages.lines().filter(|l| l.starts_with('{')) {
            let message = json::parse(line).map_err(|e| format!("cargo's JSON: {e}: {line}"))?;
            let is_test = message.at(&["profile", "test"]) == Some(&Json::Bool(true));
            let Some(executable) = message.at(&["executable"]).and_then(Json::str).filter(|_| is_test) else { continue };
            let path = |keys: &[&str]| {
                message.at(keys).and_then(Json::str).map(Path::new).ok_or_else(|| format!("cargo's JSON: no {keys:?}: {line}"))
            };
            let crate_root = path(&["target", "src_path"])?;
            let crate_root = crate_root.strip_prefix(root).map_err(|_| format!("{} is outside the repository", crate_root.display()))?;
            out.push(Binary {
                crate_root: crate_root.to_string_lossy().replace('\\', "/"),
                package_dir: path(&["manifest_path"])?.parent().unwrap_or(root).to_path_buf(),
                executable: executable.into(),
            });
        }
        Ok(out)
    }

    /// The ledger entry of a test as libtest names it (`module::path::name`):
    /// the module path is followed from the binary's crate root through the
    /// files that hold the modules; a module without a file is inline.
    pub fn entry(crate_root: &str, test: &str, exists: &dyn Fn(&str) -> bool) -> String {
        let (modules, name) = test.rsplit_once("::").unwrap_or(("", test));
        let mut file = crate_root.to_string();
        let mut dir = crate_root.rsplit_once('/').map_or("", |(d, _)| d).to_string();
        for module in modules.split("::").filter(|m| !m.is_empty()) {
            dir = format!("{dir}/{module}");
            if let Some(found) = [format!("{dir}.rs"), format!("{dir}/mod.rs")].into_iter().find(|f| exists(f)) {
                file = found;
            }
        }
        format!("{file}::{name}")
    }

    /// The tests in the ledger that only a Mac has: those in the code for its windows, which the compiler sees
    /// nowhere else (`crates/atlas_window/src/lib.rs`).
    pub fn only_on_a_mac(ledger: &BTreeSet<String>) -> BTreeSet<String> {
        ledger.iter().filter(|entry| entry.starts_with("crates/atlas_window/src/macos/")).cloned().collect()
    }

    /// Every way in which what ran is not what the ledger promises.
    pub fn problems(ledger: &BTreeSet<String>, ran: &[(String, Outcome)]) -> Vec<String> {
        let mut outcomes: BTreeMap<&str, Vec<Outcome>> = BTreeMap::new();
        for (entry, outcome) in ran {
            outcomes.entry(entry).or_default().push(*outcome);
        }
        let mut out = Vec::new();
        for entry in ledger.iter().filter(|e| !outcomes.contains_key(e.as_str())) {
            out.push(format!("did not run: {entry}"));
        }
        for (entry, outcomes) in outcomes {
            if outcomes.contains(&Outcome::Failed) {
                out.push(format!("failed: {entry}"));
            }
            if outcomes.contains(&Outcome::Ignored) {
                out.push(format!("ignored: {entry}"));
            }
            if !ledger.contains(entry) {
                out.push(format!("ran, but is not in the ledger: {entry}"));
            }
        }
        out
    }

    /// Tests that ran more than once: what came of the one time might not be what came of the other.
    pub fn ran_twice(ran: &[(String, Outcome)]) -> Vec<String> {
        let mut entries: Vec<&str> = ran.iter().map(|(entry, _)| entry.as_str()).collect();
        entries.sort_unstable();
        entries.windows(2).filter(|two| two[0] == two[1]).map(|two| format!("ran twice: {}", two[0])).collect()
    }

    /// The test files that `cargo test` with these options would run, built.
    pub fn built(root: &Path, options: &[&str]) -> Result<Vec<Binary>, String> {
        let mut cargo = super::cargo(root);
        cargo.args(["test", "--no-run", "--message-format=json-render-diagnostics"]).args(options);
        let built = cargo.stderr(Stdio::inherit()).output().map_err(|e| format!("cannot start cargo: {e}"))?;
        if !built.status.success() {
            return Err("tests: they do not build".into());
        }
        binaries(&String::from_utf8_lossy(&built.stdout), root)
    }

    /// So many programs that run alone may fail at first and then pass twice in a row. If it is more, a whole check says
    /// something about the machine and nothing about what was checked.
    const MOST_DISTURBED: usize = 2;

    /// `cargo test --workspace`, binary by binary, so that each result line is
    /// known to come from one crate: two crates may have tests, or whole test
    /// files, of the same name. Several of them run [beside each other](beside::run),
    /// and so does what there is `more` of: tests that this call of cargo does not build,
    /// and those of what ships, which stand for nothing in the ledger.
    pub fn run_tests(root: &Path, more: Vec<Run>, at_once: usize, log: &mut dyn Write) -> Result<String, String> {
        const DOC_TESTS: &str = "the doc-tests";
        let binaries = built(root, &["--workspace"])?;
        let mut runs = Vec::new();
        for file in &binaries {
            runs.extend(beside::runs(file, &super::source(root, &file.crate_root)?));
        }
        let mut command = super::cargo(root);
        command.args(["test", "--workspace", "--doc"]);
        runs.push(Run { name: DOC_TESTS.into(), command, alone: false, long: usize::MAX });
        let shipped = more.iter().filter(|run| run.name.ends_with(super::AS_IT_SHIPS)).count();
        runs.extend(more);
        let (came, most) = beside::watched(Duration::from_secs(1), || beside::run(runs, at_once, log));
        let came = came.map_err(|e| format!("tests: {e}"))?;

        let exists = |f: &str| root.join(f).is_file();
        let (mut ran, mut broken) = (Vec::new(), Vec::new());
        for file in &came {
            let tests = file.tests.iter();
            if file.name == DOC_TESTS {
                // They are not in the ledger, but they too must pass and run.
                broken.extend(tests.filter(|(_, o)| *o == Outcome::Ignored).map(|(name, _)| format!("ignored doc-test: {name}")));
            } else if !file.name.ends_with(super::AS_IT_SHIPS) {
                ran.extend(tests.map(|(name, outcome)| (entry(&file.name, name, &exists), *outcome)));
            }
            if !file.success {
                let what = if file.name == DOC_TESTS { "" } else { "the test binary of " };
                broken.push(format!("{what}{} failed", file.name));
            }
        }
        broken.extend(ran_twice(&ran));

        let ledger = entries(&super::source(root, PATH)?);
        let elsewhere = if super::A_MAC { BTreeSet::new() } else { only_on_a_mac(&ledger) };
        broken.extend(problems(&ledger.difference(&elsewhere).cloned().collect(), &ran));
        // That is no defect. But it takes time, and whoever sees the same file here again and again should know.
        let mut warning = String::new();
        for (when, what) in
            [(Again::Alone, "failed beside others, passes alone"), (Again::Twice, "failed alone, then passes twice in a row")]
        {
            let names: Vec<&str> = came.iter().filter(|f| f.again == when && f.success).map(|f| f.name.as_str()).collect();
            if !names.is_empty() {
                warning += &format!("\nWARNING: {what}: {}", names.join(", "));
            }
            if when == Again::Twice && names.len() > MOST_DISTURBED {
                broken.push(format!(
                    "{} failed alone at first: this machine has too much else to do to judge what measures time",
                    names.len()
                ));
            }
        }
        if !broken.is_empty() {
            return Err(format!("\ntests: what ran is not what the ledger lists:\n  {}{warning}", broken.join("\n  ")));
        }
        let mut found = format!("{} of {} ledger entries ran and passed, in {} binaries", ran.len(), ledger.len(), binaries.len());
        if !elsewhere.is_empty() {
            found += &format!("; the other {} are for a Mac's windows", elsewhere.len());
        }
        if shipped > 0 {
            found += "; what ships passed as it ships";
        }
        found += &format!("; {at_once} at a time, with {} MB of memory at most", most.div_ceil(1024));
        Ok(found + &warning)
    }
}

/// As much JSON as cargo's messages need.
mod json {
    #[derive(Clone, Debug, PartialEq)]
    pub enum Json {
        Null,
        Bool(bool),
        /// Unparsed: no number in cargo's messages is of interest.
        Number(String),
        String(String),
        Array(Vec<Json>),
        Object(Vec<(String, Json)>),
    }

    impl Json {
        pub fn at(&self, keys: &[&str]) -> Option<&Json> {
            keys.iter().try_fold(self, |v, key| match v {
                Json::Object(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            })
        }
        pub fn str(&self) -> Option<&str> {
            if let Json::String(s) = self { Some(s) } else { None }
        }
    }

    pub fn parse(text: &str) -> Result<Json, String> {
        let mut p = Parser { text, at: 0 };
        let value = p.value()?;
        p.space();
        if p.at == text.len() { Ok(value) } else { Err(format!("trailing text at byte {}", p.at)) }
    }

    struct Parser<'a> {
        text: &'a str,
        at: usize,
    }

    impl Parser<'_> {
        fn space(&mut self) {
            self.at = self.text.len() - self.text[self.at..].trim_start().len();
        }
        fn eat(&mut self, token: &str) -> bool {
            self.space();
            let found = self.text[self.at..].starts_with(token);
            self.at += if found { token.len() } else { 0 };
            found
        }
        fn expect(&mut self, token: &str) -> Result<(), String> {
            if self.eat(token) { Ok(()) } else { Err(format!("expected `{token}` at byte {}", self.at)) }
        }

        fn value(&mut self) -> Result<Json, String> {
            for (word, value) in [("null", Json::Null), ("true", Json::Bool(true)), ("false", Json::Bool(false))] {
                if self.eat(word) {
                    return Ok(value);
                }
            }
            if self.eat("[") {
                let mut items = Vec::new();
                if self.eat("]") {
                    return Ok(Json::Array(items));
                }
                loop {
                    items.push(self.value()?);
                    if !self.eat(",") {
                        self.expect("]")?;
                        return Ok(Json::Array(items));
                    }
                }
            }
            if self.eat("{") {
                let mut members = Vec::new();
                if self.eat("}") {
                    return Ok(Json::Object(members));
                }
                loop {
                    self.expect("\"")?;
                    let key = self.string()?;
                    self.expect(":")?;
                    members.push((key, self.value()?));
                    if !self.eat(",") {
                        self.expect("}")?;
                        return Ok(Json::Object(members));
                    }
                }
            }
            if self.eat("\"") {
                return self.string().map(Json::String);
            }
            let rest = &self.text[self.at..];
            let len = rest.find(|c: char| !matches!(c, '0'..='9' | '-' | '+' | '.' | 'e' | 'E')).unwrap_or(rest.len());
            if len == 0 {
                return Err(format!("expected a value at byte {}", self.at));
            }
            self.at += len;
            Ok(Json::Number(rest[..len].to_string()))
        }

        /// The rest of a string whose opening quote was read.
        fn string(&mut self) -> Result<String, String> {
            let mut units: Vec<u16> = Vec::new();
            let mut chars = self.text[self.at..].char_indices();
            while let Some((i, c)) = chars.next() {
                let mut buffer = [0; 2];
                match c {
                    '"' => {
                        self.at += i + 1;
                        return String::from_utf16(&units).map_err(|e| e.to_string());
                    }
                    '\\' => match chars.next().map(|(_, c)| c) {
                        Some('u') => {
                            let hex: String = chars.by_ref().take(4).map(|(_, c)| c).collect();
                            units.push(u16::from_str_radix(&hex, 16).map_err(|e| format!("\\u{hex}: {e}"))?);
                        }
                        Some(c) => {
                            let c = match c {
                                'n' => '\n',
                                't' => '\t',
                                'r' => '\r',
                                'b' => '\u{8}',
                                'f' => '\u{c}',
                                '"' | '\\' | '/' => c,
                                _ => return Err(format!("unknown escape \\{c}")),
                            };
                            units.extend_from_slice(c.encode_utf16(&mut buffer));
                        }
                        None => break,
                    },
                    c => units.extend_from_slice(c.encode_utf16(&mut buffer)),
                }
            }
            Err("unterminated string".into())
        }
    }
}

/// `mutants`: proof that the tests have teeth. The format and the rules are in
/// `tests/mutants/README.md`.
///
/// The working tree is only ever read. Its files are copied into a temporary
/// directory outside the repository; every mutant is applied, built and tested
/// in that copy, with the copy's own target directory. Whatever interrupts a
/// run, the working tree has no defect planted in it.
mod mutants {
    use super::{A_MAC, SHADERS, check_shaders, generate_shaders, libtest};
    use std::io::Write as _;
    use std::path::{Component, Path, PathBuf};
    use std::process::Command;
    use std::time::Instant;
    use std::{env, fs};

    const DIR: &str = "tests/mutants";

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Mutant {
        pub name: String,
        pub file: String,
        pub killed_by: Vec<String>,
        pub find: String,
        pub replace: String,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Verdict {
        /// The suite noticed.
        Killed {
            /// The tests that failed, or how the test process died.
            by: String,
            /// The first words of the first failure: a kill counts for the
            /// reader only if the test failed for the right reason.
            why: String,
        },
        /// Every test passed on defective code.
        Survived,
        /// The text to mutate occurs this many times, not once.
        Stale(usize),
        /// No test judged the mutant: it did not build, for instance.
        Invalid(String),
    }

    /// Those that are asked for: with one of the parts of names given (`land_,gpu_mask`),
    /// and of these every Nth from the Kth on (`2/4`), so that several runs at the same
    /// time, each in a copy of its own, do the work of one.
    pub fn chosen(mutants: Vec<Mutant>, options: &[&str]) -> Result<Vec<Mutant>, String> {
        let (mut names, mut share) = (None, None);
        for option in options {
            let twice = match option.split_once('/') {
                Some((k, n)) => {
                    let numbers = k.parse().ok().zip(n.parse().ok()).filter(|(k, n)| (1..=*n).contains(k));
                    let numbers = numbers.ok_or_else(|| format!("mutants: `{option}` is no share such as 2/4"))?;
                    share.replace(numbers).is_some()
                }
                None => names.replace(option).is_some(),
            };
            if twice {
                return Err(format!("mutants: `{option}` is one too many: names go in one list, with commas"));
            }
        }
        let (names, share) = (names.map_or("", |names| *names), share.unwrap_or((1, 1)));
        let asked = |m: &Mutant| names.split(',').any(|name| m.name.contains(name));
        let chosen: Vec<Mutant> = mutants.into_iter().filter(asked).skip(share.0 - 1).step_by(share.1).collect();
        if chosen.is_empty() { Err(format!("mutants: no mutant in {DIR} matches `{}`", options.join(" "))) } else { Ok(chosen) }
    }

    /// Tests, or files of them, that look elsewhere at no more than the words that this is no Mac: those of
    /// windows, of a program in a bundle, and of its icon. (And all whose names begin with `e2e_window_`.) And one of sines
    /// and cosines, which other systems calculate alike whether one asks for both at once or not. And the one
    /// that looks in the folder where a program starts, which is where a Mac looks for libraries, and no other. And
    /// the connection by which somebody is asked, which is a Mac's (`wire`), with what the program makes of the answers (`live`). And
    /// that of a phone by a real Java, since it is a Mac that has the fence around it (`internet_wire`).
    const OF_A_MAC: [&str; 11] = [
        "window",
        "wire",
        "internet_wire",
        "live",
        "night",
        "bundle",
        "e2e_a_program_in_a_bundle_looks_nowhere_else",
        "a_bundle_has_the_icon_that_its_list_names",
        "a_mac_reads_the_pictures_as_they_were_drawn",
        "a_sine_and_its_cosine_are_stds_pair",
        "e2e_nothing_is_taken_from_the_folder_it_is_started_in",
    ];

    /// Those that this machine can judge, and the others with the reason. What is only on a Mac is not even
    /// compiled elsewhere, or [not looked at](OF_A_MAC). And where the shaders are compiled to other words
    /// than the ones in the repository, a test may fail for that alone.
    pub fn for_here(mutants: Vec<Mutant>, a_mac: bool, same_words: bool) -> (Vec<Mutant>, Vec<(Mutant, &'static str)>) {
        let (mut here, mut elsewhere) = (Vec::new(), Vec::new());
        for m in mutants {
            let says = |word: &str| m.killed_by.iter().any(|w| w == word);
            let of_a_mac = |w: &String| OF_A_MAC.contains(&&**w) || w.starts_with("e2e_window_");
            let in_its_code = m.file.starts_with("crates/atlas_window/src/macos/") && says("atlas_window");
            let mac = in_its_code || m.killed_by.iter().any(of_a_mac);
            if mac && !a_mac {
                elsewhere.push((m, "only a Mac can judge it"));
            } else if m.file.starts_with("shaders/") && !same_words {
                elsewhere.push((m, "this compiler makes other words of the shaders"));
            } else {
                here.push(m);
            }
        }
        (here, elsewhere)
    }

    pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
        let start = Instant::now();
        let mutants = chosen(load(&root.join(DIR))?, options)?;
        let words = if mutants.iter().any(|m| m.file.starts_with("shaders/")) { check_shaders(root) } else { Ok(()) };
        if let Err(why) = &words {
            if A_MAC {
                return Err(why.clone());
            }
            println!("mutants: {why}");
        }
        let (mutants, elsewhere) = for_here(mutants, A_MAC, words.is_ok());
        for (m, why) in &elsewhere {
            println!("not here  {}: {why}", m.name);
        }
        if mutants.is_empty() {
            return Err("mutants: none of these can be judged on this machine".into());
        }
        let verdicts = run(root, &repository_files(root)?, &mutants)?;
        let count = |f: fn(&Verdict) -> bool| verdicts.iter().filter(|v| f(v)).count();
        let killed = count(|v| matches!(v, Verdict::Killed { .. }));
        let summary = format!(
            "mutants: {} mutants, {killed} killed, {} survived, {} stale, {} invalid, in {:.0} s{}",
            verdicts.len(),
            count(|v| matches!(v, Verdict::Survived)),
            count(|v| matches!(v, Verdict::Stale(_))),
            count(|v| matches!(v, Verdict::Invalid(_))),
            start.elapsed().as_secs_f64(),
            if elsewhere.is_empty() { String::new() } else { format!("; {} not judged on this machine", elsewhere.len()) }
        );
        if killed == verdicts.len() {
            println!("{summary}");
            Ok(())
        } else {
            Err(format!("{summary}\nmutants: FAILED: every mutant must be killed"))
        }
    }

    /// Every mutant in `dir`, by name.
    fn load(dir: &Path) -> Result<Vec<Mutant>, String> {
        let entries = fs::read_dir(dir).map_err(|e| format!("mutants: {}: {e}", dir.display()))?;
        let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        paths.sort();
        let mut out = Vec::new();
        for path in paths {
            let file_name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            match file_name.strip_suffix(".mutant") {
                Some(name) => {
                    let text = fs::read_to_string(&path).map_err(|e| format!("mutants: {file_name}: {e}"))?;
                    out.push(parse(name, &text).map_err(|e| format!("mutants: {file_name}: {e}"))?);
                }
                None if file_name == "README.md" || file_name.starts_with('.') => {}
                None => return Err(format!("mutants: {DIR}/{file_name} is neither a .mutant file nor the README")),
            }
        }
        Ok(out)
    }

    pub fn parse(name: &str, text: &str) -> Result<Mutant, String> {
        let mut lines = text.lines();
        let (mut described, mut file, mut killed_by) = (false, None, None);
        loop {
            let line = lines.next().ok_or("no `--- find` line")?;
            if line == "--- find" {
                break;
            } else if let Some(comment) = line.strip_prefix('#') {
                described |= !comment.trim().is_empty();
            } else if let Some(v) = line.strip_prefix("file:") {
                if file.replace(v.trim().to_string()).is_some() {
                    return Err("more than one `file:`".into());
                }
            } else if let Some(v) = line.strip_prefix("killed-by:") {
                if killed_by.replace(v.split_whitespace().map(String::from).collect::<Vec<_>>()).is_some() {
                    return Err("more than one `killed-by:`".into());
                }
            } else if !line.trim().is_empty() {
                return Err(format!("unexpected line before `--- find`: {line}"));
            }
        }
        let mut block = |end: &str| -> Result<String, String> {
            let mut out = Vec::new();
            loop {
                match lines.next() {
                    None => return Err(format!("no `{end}` line")),
                    Some(l) if l == end => return Ok(out.join("\n")),
                    Some(l) => out.push(l),
                }
            }
        };
        let find = block("--- replace")?;
        let replace = block("--- end")?;
        if let Some(rest) = lines.find(|l| !l.trim().is_empty()) {
            return Err(format!("unexpected line after `--- end`: {rest}"));
        }
        let file = file.filter(|f| !f.is_empty()).ok_or("no `file:`")?;
        let killed_by = killed_by.filter(|k| !k.is_empty()).ok_or("no `killed-by:`")?;
        if !Path::new(&file).components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(format!("`file: {file}` is not a path from the repository root"));
        }
        if !described {
            return Err("no `#` line says what the defect is".into());
        }
        if find.trim().is_empty() {
            return Err("nothing to find".into());
        }
        if find == replace {
            return Err("`find` and `replace` are the same: that is not a defect".into());
        }
        Ok(Mutant { name: name.to_string(), file, killed_by, find, replace })
    }

    /// The mutated source, or how often `find` occurs when that is not once.
    pub fn apply(source: &str, m: &Mutant) -> Result<String, usize> {
        let found = source.as_bytes().windows(m.find.len()).filter(|w| *w == m.find.as_bytes()).count();
        if found == 1 { Ok(source.replacen(&m.find, &m.replace, 1)) } else { Err(found) }
    }

    /// Judges a finished `cargo test`. Cargo's own messages are on stderr and
    /// the tests' on stdout, so a test that prints a compiler message is not
    /// mistaken for a compiler error, or the other way round.
    pub fn classify(success: bool, stdout: &str, stderr: &str) -> Verdict {
        if success {
            return Verdict::Survived;
        }
        if stderr.lines().any(|l| l.starts_with("error: could not compile")) {
            let first = stderr.lines().find(|l| l.starts_with("error")).unwrap_or_default();
            return Verdict::Invalid(format!("it does not compile: {first}"));
        }
        let mut failed: Vec<&str> =
            stdout.lines().filter_map(libtest::line).filter(|(_, o)| *o == libtest::Outcome::Failed).map(|(name, _)| name).collect();
        failed.sort_unstable();
        failed.dedup();
        if !failed.is_empty() {
            return Verdict::Killed { by: failed.join(", "), why: first_panic(stdout) };
        }
        // A test process that dies (abort, stack overflow, crash) prints no
        // FAILED line; cargo reports the signal.
        if stderr.lines().any(|l| l.starts_with("error: test failed")) {
            let how = stderr.lines().map(str::trim).find(|l| l.contains("process didn't exit successfully"));
            let how = how.and_then(|l| l.rsplit_once('(')).map_or("no test result", |(_, h)| h.trim_end_matches(')'));
            return Verdict::Killed { by: format!("a test process that died ({how})"), why: first_panic(stdout) };
        }
        let first = stderr.lines().find(|l| l.starts_with("error")).unwrap_or("cargo failed without a message");
        Verdict::Invalid(format!("no test ran: {first}"))
    }

    /// [`classify`], but the ledger's own test does not count unless the mutant
    /// names it: it fails for any edit of any test, so it says nothing about
    /// whether the defect was noticed.
    pub fn verdict(killed_by: &[String], success: bool, stdout: &str, stderr: &str) -> Verdict {
        const LEDGER_TEST: &str = "e2e_test_ledger_is_append_only";
        let named = killed_by.iter().any(|a| a == "ledger" || a == LEDGER_TEST);
        match classify(success, stdout, stderr) {
            Verdict::Killed { by, .. } if !named && by == LEDGER_TEST => Verdict::Survived,
            other => other,
        }
    }

    /// The message of the first panic in a test's captured output, on one line.
    fn first_panic(stdout: &str) -> String {
        let message = stdout.lines().skip_while(|l| !l.contains(" panicked at ")).skip(1);
        let message: Vec<&str> = message.map(str::trim).take_while(|l| !l.is_empty() && !l.starts_with("note: ")).take(3).collect();
        let message = message.join(" ");
        match message.char_indices().nth(160) {
            Some((end, _)) => format!("{}...", &message[..end]),
            None => message,
        }
    }

    /// The files that make up the repository as it is in the working tree:
    /// tracked files, and new files that are not ignored.
    fn repository_files(root: &Path) -> Result<Vec<String>, String> {
        let out = Command::new("git")
            .current_dir(root)
            .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"])
            .output()
            .map_err(|e| format!("mutants: cannot start git: {e}"))?;
        if !out.status.success() {
            return Err(format!("mutants: git ls-files failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        let names = String::from_utf8(out.stdout).map_err(|e| format!("mutants: a file name is not UTF-8: {e}"))?;
        let mut files: Vec<String> = names.split('\0').filter(|n| !n.is_empty()).map(String::from).collect();
        files.sort_unstable();
        files.dedup();
        // A tracked file deleted in the working tree is not part of it.
        files.retain(|f| root.join(f).is_file());
        Ok(files)
    }

    /// A copy of the repository in a temporary directory outside of it, removed
    /// when this value is dropped. Everything the runner writes goes through it.
    pub struct Scratch {
        dir: PathBuf,
    }

    impl Scratch {
        pub fn create(root: &Path, files: &[String]) -> Result<Self, String> {
            let real = |p: &Path| p.canonicalize().map_err(|e| format!("mutants: {}: {e}", p.display()));
            let (root, temp) = (real(root)?, real(&env::temp_dir())?);
            if temp.starts_with(&root) {
                return Err(format!("mutants: the temporary directory {} is inside the repository; set TMPDIR", temp.display()));
            }
            // The process id and the time keep two runners apart.
            let unique = std::time::UNIX_EPOCH.elapsed().map(|d| d.as_nanos()).unwrap_or_default();
            let dir = temp.join(format!("atlas-mutants-{}-{unique}", std::process::id()));
            fs::create_dir(&dir).map_err(|e| format!("mutants: {}: {e}", dir.display()))?;
            let scratch = Self { dir };
            for file in files {
                // Contents, not links or attributes: nothing in the copy can
                // lead back to the working tree.
                let bytes = fs::read(root.join(file)).map_err(|e| format!("mutants: cannot copy {file}: {e}"))?;
                scratch.write(file, &bytes)?;
            }
            Ok(scratch)
        }

        pub fn repo(&self) -> PathBuf {
            self.dir.join("repo")
        }

        fn read(&self, file: &str) -> Result<Vec<u8>, String> {
            fs::read(self.repo().join(file)).map_err(|e| format!("mutants: copy of {file}: {e}"))
        }

        pub fn write(&self, file: &str, bytes: &[u8]) -> Result<(), String> {
            let path = self.repo().join(file);
            let made = path.parent().map_or(Ok(()), fs::create_dir_all);
            made.and_then(|()| fs::write(&path, bytes)).map_err(|e| format!("mutants: copy of {file}: {e}"))
        }

        /// `cargo test <args>` in the copy. `ships -p <package> ...` stands for `-p <package> ...` with
        /// the program of that package as it ships, which is built before that.
        fn test(&self, args: &[String]) -> Result<(bool, String, String), String> {
            let target = self.dir.join("target");
            let cargo = |what: &str, args: &[&str], programs: Option<PathBuf>| {
                let mut cargo = Command::new("cargo");
                cargo.current_dir(self.repo()).arg(what).args(args).env("CARGO_TARGET_DIR", &target);
                cargo.env("CARGO_TERM_COLOR", "never").env("CARGO_NET_OFFLINE", "true");
                cargo.env_remove("ATLAS_LEDGER_UPDATE").env_remove("RUST_TEST_NOCAPTURE").env_remove("ATLAS_PROGRAMS");
                programs.map(|folder| cargo.env("ATLAS_PROGRAMS", folder));
                let out = cargo.output().map_err(|e| format!("mutants: cannot start cargo: {e}"))?;
                let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
                Ok((out.status.success(), text(&out.stdout), text(&out.stderr)))
            };
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let ["ships", tests @ ..] = &args[..] else { return cargo("test", &args, None) };
            let ["-p", package, ..] = tests else { return Err(format!("mutants: `ships {}`: of which package?", tests.join(" "))) };
            let built = cargo("build", &["--release", "-p", package], None)?;
            if built.0 { cargo("test", tests, Some(target.join("release"))) } else { Ok(built) }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            if let Err(e) = fs::remove_dir_all(&self.dir) {
                eprintln!("mutants: could not remove {}: {e}", self.dir.display());
            }
        }
    }

    /// Runs `mutants` against a copy of `files` of the repository at `root`.
    pub fn run(root: &Path, files: &[String], mutants: &[Mutant]) -> Result<Vec<Verdict>, String> {
        let scratch = Scratch::create(root, files)?;
        println!("mutants: {} files copied to {}; the working tree is not touched", files.len(), scratch.dir.display());

        // A kill means something only if the same command passes, and tests
        // something, on the code without the defect.
        let mut commands: Vec<&Vec<String>> = mutants.iter().map(|m| &m.killed_by).collect();
        commands.sort_unstable();
        commands.dedup();
        // One that fails by itself judges none of its mutants. The others are judged all the same: where a run
        // takes an hour, whoever reads it wants to know of all.
        let (all, mut unfit) = (commands.len(), Vec::new());
        for args in commands {
            let start = Instant::now();
            let (success, stdout, stderr) = scratch.test(args)?;
            let shown = args.join(" ");
            if !success {
                let why = format!("`cargo test {shown}` fails without any mutant; no kill would mean anything");
                unfit.push((args, why.clone()));
                if unfit.len() == all {
                    return Err(format!("mutants: {why}\n{stdout}\n{stderr}"));
                }
                println!("unfit     {why}\n{stdout}\n{stderr}");
                continue;
            }
            let passed = libtest::passed(&stdout);
            if passed == 0 {
                return Err(format!("mutants: `cargo test {shown}` runs no test, so it cannot kill anything"));
            }
            println!("baseline  cargo test {shown}: {passed} passed ({:.1} s)", start.elapsed().as_secs_f64());
        }

        let mut verdicts = Vec::new();
        for m in mutants {
            let start = Instant::now();
            let verdict = match unfit.iter().find(|(args, _)| **args == m.killed_by) {
                Some((_, why)) => Verdict::Invalid(why.clone()),
                None => judge(&scratch, m)?,
            };
            let secs = start.elapsed().as_secs_f64();
            match &verdict {
                Verdict::Killed { by, why } => println!("killed    {} by {by} ({secs:.1} s): {why}", m.name),
                Verdict::Survived => {
                    println!("SURVIVED  {}: `cargo test {}` passes on the defect ({secs:.1} s)", m.name, m.killed_by.join(" "))
                }
                Verdict::Stale(n) => println!("STALE     {}: the text to find occurs {n} times in {}, not once", m.name, m.file),
                Verdict::Invalid(why) => println!("INVALID   {}: {why} ({secs:.1} s)", m.name),
            }
            let _ = std::io::stdout().flush();
            verdicts.push(verdict);
        }
        Ok(verdicts)
    }

    /// Plants one defect in the copy, tests it, and restores the copy.
    fn judge(scratch: &Scratch, m: &Mutant) -> Result<Verdict, String> {
        if !scratch.repo().join(&m.file).is_file() {
            return Ok(Verdict::Invalid(format!("there is no file {}", m.file)));
        }
        let source = String::from_utf8(scratch.read(&m.file)?).map_err(|_| format!("mutants: {} is not UTF-8", m.file))?;
        let mutated = match apply(&source, m) {
            Ok(text) => text,
            Err(found) => return Ok(Verdict::Stale(found)),
        };
        let mut restore = vec![(m.file.as_str(), source.into_bytes())];
        let is_shader = m.file.starts_with("shaders/");
        if is_shader {
            for &(_, _, generated, _) in SHADERS {
                if restore.iter().all(|(f, _)| *f != generated) {
                    restore.push((generated, scratch.read(generated)?));
                }
            }
        }
        scratch.write(&m.file, mutated.as_bytes())?;
        let built = if is_shader { generate_shaders(&scratch.repo()) } else { Ok(String::new()) };
        let verdict = match built {
            Ok(_) => {
                let (success, stdout, stderr) = scratch.test(&m.killed_by)?;
                verdict(&m.killed_by, success, &stdout, &stderr)
            }
            Err(e) => Verdict::Invalid(e),
        };
        // Written, not renamed or copied back: cargo rebuilds what is newer
        // than its last build, so the restored files must be new.
        for (file, bytes) in restore {
            scratch.write(file, &bytes)?;
        }
        Ok(verdict)
    }
}

#[cfg(test)]
mod tests {
    use super::json::Json;
    use super::libtest::{self, Outcome};
    use super::mutants::{self, Mutant, Scratch, Verdict};
    use super::*;

    const MUTANT: &str =
        "# The sign is wrong.\nfile: src/lib.rs\nkilled-by: -p fixture  --lib\n--- find\na + b\n\n  c\n--- replace\na - b\n--- end\n";

    #[test]
    fn mutant_files_parse_and_malformed_ones_are_rejected() {
        let m = mutants::parse("sign", MUTANT).unwrap();
        assert_eq!((m.name.as_str(), m.file.as_str()), ("sign", "src/lib.rs"));
        assert_eq!(m.killed_by, ["-p", "fixture", "--lib"]);
        assert_eq!((m.find.as_str(), m.replace.as_str()), ("a + b\n\n  c", "a - b"));
        // Deleting the text is a defect too.
        assert_eq!(mutants::parse("x", &MUTANT.replace("a - b\n", "")).unwrap().replace, "");

        for (from, to, why) in [
            ("# The sign is wrong.\n", "", "what the defect is"),
            ("file: src/lib.rs\n", "", "no `file:`"),
            ("file: src/lib.rs", "file: ../elsewhere.rs", "not a path from the repository root"),
            ("file: src/lib.rs", "file: /etc/hosts", "not a path from the repository root"),
            ("file: src/lib.rs", "file: a.rs\nfile: b.rs", "more than one `file:`"),
            ("killed-by: -p fixture  --lib\n", "", "no `killed-by:`"),
            ("killed-by:", "killed by:", "unexpected line"),
            ("--- find\n", "", "unexpected line"),
            ("--- replace\n", "", "no `--- replace` line"),
            ("--- end\n", "", "no `--- end` line"),
            ("--- end\n", "--- end\nmore\n", "unexpected line after"),
            ("a + b\n\n  c", "", "nothing to find"),
            ("a - b", "a + b\n\n  c", "the same"),
        ] {
            assert!(MUTANT.contains(from), "{from}");
            let error = mutants::parse("x", &MUTANT.replacen(from, to, 1)).expect_err(why);
            assert!(error.contains(why), "expected `{why}`, got `{error}`");
        }
    }

    #[test]
    fn mutant_text_must_occur_exactly_once() {
        let m = Mutant { name: "m".into(), file: "f".into(), killed_by: vec!["x".into()], find: "aa".into(), replace: "b".into() };
        assert_eq!(mutants::apply("-aa-", &m).unwrap(), "-b-");
        assert_eq!(mutants::apply("-a-", &m), Err(0));
        assert_eq!(mutants::apply("aa aa", &m), Err(2));
        // Overlapping occurrences are ambiguous as well.
        assert_eq!(mutants::apply("aaa", &m), Err(2));
        assert_eq!(mutants::apply("", &m), Err(0));
    }

    #[test]
    fn several_runs_share_the_mutants() {
        let one = |name: &str| Mutant { name: name.into(), ..mutants::parse("", MUTANT).unwrap() };
        let all: Vec<Mutant> = ["a_1", "a_2", "b_1", "b_2", "c_1"].map(one).into();
        let chosen = |options: &[&str]| -> Result<Vec<String>, String> {
            Ok(mutants::chosen(all.clone(), options)?.into_iter().map(|m| m.name).collect())
        };
        assert_eq!(chosen(&[]).unwrap(), ["a_1", "a_2", "b_1", "b_2", "c_1"]);
        assert_eq!(chosen(&["b_"]).unwrap(), ["b_1", "b_2"]);
        assert_eq!(chosen(&["c_,a_"]).unwrap(), ["a_1", "a_2", "c_1"]);
        // All of them, and none twice.
        assert_eq!(chosen(&["1/2"]).unwrap(), ["a_1", "b_1", "c_1"]);
        assert_eq!(chosen(&["2/2"]).unwrap(), ["a_2", "b_2"]);
        assert_eq!(chosen(&["_1", "2/3"]).unwrap(), ["b_1"]);
        // Nothing to do is no success.
        for nothing in [&["d_"][..], &["b_", "3/3"], &["0/2"], &["3/2"], &["1/0"], &["x/2"], &["/"]] {
            assert!(chosen(nothing).is_err(), "{nothing:?}");
        }
        // Nor is half of what was asked for.
        for twice in [&["a_", "b_"][..], &["1/2", "2/2"], &["a_", "1/2", "b_"]] {
            assert!(chosen(twice).is_err_and(|why| why.contains("one too many")), "{twice:?}");
        }
    }

    #[test]
    fn a_machine_judges_the_mutants_that_it_can() {
        let one = |name: &str, file: &str, killed_by: &str| {
            let killed_by = killed_by.split(' ').map(String::from).collect();
            Mutant { name: name.into(), file: file.into(), killed_by, ..mutants::parse("", MUTANT).unwrap() }
        };
        let all = [
            one("view", "crates/atlas_window/src/macos/view.rs", "-p atlas_window a_message"),
            one("socket", "crates/atlas_window/src/macos/view.rs", "-p e2e --test rules"),
            one("window", "crates/atlas_app/src/fly.rs", "-p atlas_app --test window e2e_window_shows"),
            one("night", "crates/atlas_app/src/fly.rs", "-p atlas_app --test night"),
            one("names", "crates/atlas_app/src/fly.rs", "-p atlas_app --test names e2e_window_switches_the_names"),
            one("switch", "crates/atlas_app/src/lib.rs", "-p atlas_app --test names e2e_names_have_their_switch"),
            one("bundle", "crates/atlas_app/src/lib.rs", "-p atlas_app --test bundle"),
            one("present", "crates/atlas_window/src/lib.rs", "-p atlas_window --lib"),
            one("life", "crates/atlas_gpu/src/lib.rs", "-p e2e --test window_life"),
            one("driver", "crates/atlas_vk/src/loader.rs", "-p e2e --test entry e2e_a_program_in_a_bundle_looks_nowhere_else"),
            one("folder", "crates/atlas_vk/src/loader.rs", "-p e2e --test entry"),
            one("sine", "crates/atlas_sys/src/number.rs", "-p atlas_sys --test numbers a_sine_and_its_cosine_are_stds_pair"),
            one("wire", "crates/atlas_sys/src/connection.rs", "-p e2e --test wire"),
            one("java", "crates/atlas_sys/src/java/connection.rs", "-p e2e --features internet --test internet_wire"),
            one("played", "crates/atlas_sys/src/java/connection.rs", "-p atlas_window --features internet --test internet"),
            one("live", "crates/atlas_app/src/live.rs", "-p atlas_app --test live"),
            one("root", "crates/atlas_sys/src/number.rs", "-p atlas_sys --test numbers"),
            one("shader", "shaders/globe.frag", "-p e2e --test aurora"),
        ];
        let split = |a_mac, same_words| {
            let (here, elsewhere) = mutants::for_here(all.to_vec(), a_mac, same_words);
            assert_eq!(here.len() + elsewhere.len(), all.len());
            elsewhere.into_iter().map(|(m, _)| m.name).collect::<Vec<_>>()
        };
        assert_eq!(split(true, true), [""; 0]);
        assert_eq!(split(false, true), ["view", "window", "night", "names", "bundle", "driver", "sine", "wire", "java", "live"]);
        assert_eq!(split(false, false), ["view", "window", "night", "names", "bundle", "driver", "sine", "wire", "java", "live", "shader"]);
        assert_eq!(split(true, false), ["shader"]);
    }

    #[test]
    fn the_ledgers_own_test_is_no_kill() {
        let words = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        let ledger = "test e2e_test_ledger_is_append_only ... FAILED\n\ntest result: FAILED. 0 passed; 1 failed\n";
        let both = "test a ... FAILED\ntest e2e_test_ledger_is_append_only ... FAILED\n";
        let stderr = "error: test failed, to rerun pass `-p e2e`\n";
        // It fails for every edit of a test, so it proves nothing by itself,
        assert_eq!(mutants::verdict(&words("-p e2e"), false, ledger, stderr), Verdict::Survived);
        // unless it is the guard under test, or another test fails too.
        assert!(matches!(mutants::verdict(&words("-p e2e --test ledger"), false, ledger, stderr), Verdict::Killed { .. }));
        assert!(matches!(mutants::verdict(&words("-p e2e"), false, both, stderr), Verdict::Killed { by, .. } if by.starts_with("a, ")));
    }

    #[test]
    fn a_shader_nobody_compiles_is_noticed() {
        let files = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(unlisted_shaders(&files(&["globe.vert", "globe.frag"])), [""; 0]);
        assert_eq!(unlisted_shaders(&files(&["globe.vert", "tiles.frag", "globe.frag"])), ["tiles.frag"]);
    }

    /// What a program includes is part of its source: another word in there, and it has to be compiled again.
    #[test]
    fn a_source_is_whole_with_what_it_includes() {
        let dir = TempDir::new("included");
        fs::create_dir_all(dir.0.join("shaders")).unwrap();
        let write = |name: &str, text: &str| fs::write(dir.0.join("shaders").join(name), text).unwrap();
        write("a.frag", "one\n#include \"b.glsl\"\n// #include \"c.glsl\"\nthree");
        write("b.glsl", "two\n");
        assert_eq!(whole_source(&dir.0, "a.frag"), Ok(("one\ntwo\n// #include \"c.glsl\"\nthree".into(), vec!["b.glsl".to_string()])));
        assert_eq!(whole_source(&dir.0, "b.glsl"), Ok(("two\n".into(), vec![])));
        // Some are compiled twice, with a word more for `glslc`: it is the same source.
        assert_eq!(whole_source(&dir.0, "a.frag -DTURNED"), whole_source(&dir.0, "a.frag"));
        write("a.frag", "#include \"d.glsl\"\n");
        assert!(whole_source(&dir.0, "a.frag").unwrap_err().starts_with("shaders: d.glsl: "));
    }

    #[test]
    fn only_a_failing_test_counts_as_a_kill() {
        let killed = |by: &str, why: &str| Verdict::Killed { by: by.into(), why: why.into() };
        let ok = "running 2 tests\ntest a ... ok\ntest b ... ok\n\ntest result: ok. 2 passed; 0 failed; 0 ignored\n";
        assert_eq!(mutants::classify(true, ok, ""), Verdict::Survived);

        let failed = "test m::b ... FAILED\ntest a ... ok\ntest c - should panic ... FAILED\n\n---- m::b stdout ----\n\n\
                      thread 'm::b' (1) panicked at src/lib.rs:1:1:\nassertion failed:\n  x == 1\nnote: run with `RUST_BACKTRACE=1`\n\n\
                      test result: FAILED. 1 passed; 2 failed\n";
        let rerun = "error: test failed, to rerun pass `-p x --lib`\n";
        assert_eq!(mutants::classify(false, failed, rerun), killed("c, m::b", "assertion failed: x == 1"));
        // A failing test may print anything, a compiler message included.
        let noisy = format!("{failed}error: could not compile `x`\n");
        assert_eq!(mutants::classify(false, &noisy, rerun), killed("c, m::b", "assertion failed: x == 1"));

        let crash = "error: test failed, to rerun pass `--lib`\n\nCaused by:\n  process didn't exit successfully: `/t/x-1` (signal: 6, SIGABRT: process abort signal)\n";
        assert_eq!(
            mutants::classify(false, "running 1 test\n", crash),
            killed("a test process that died (signal: 6, SIGABRT: process abort signal)", "")
        );

        let compile = "error[E0308]: mismatched types\nerror: could not compile `x` (lib test) due to 1 previous error\n";
        assert!(matches!(mutants::classify(false, "", compile), Verdict::Invalid(why) if why.contains("E0308")));
        let usage = "error: no test target named `nope` in `x` package\n";
        assert!(matches!(mutants::classify(false, "", usage), Verdict::Invalid(why) if why.contains("no test ran")));
        assert!(matches!(mutants::classify(false, "", ""), Verdict::Invalid(_)));
    }

    #[test]
    fn libtest_lines_are_understood() {
        assert_eq!(libtest::line("test a::b ... ok"), Some(("a::b", Outcome::Ok)));
        assert_eq!(libtest::line("test a ... FAILED"), Some(("a", Outcome::Failed)));
        assert_eq!(libtest::line("test a ... ignored"), Some(("a", Outcome::Ignored)));
        assert_eq!(libtest::line("test a ... ignored, too slow"), Some(("a", Outcome::Ignored)));
        assert_eq!(libtest::line("test a - should panic ... ok"), Some(("a", Outcome::Ok)));
        assert_eq!(libtest::line("test result: ok. 1 passed; 0 failed"), None);
        assert_eq!(libtest::line("tests are ... ok"), None);
        assert_eq!(libtest::passed("test result: ok. 3 passed; 0 failed\nx\ntest result: FAILED. 4 passed; 1 failed\n"), 7);
        assert_eq!(libtest::passed("test result: ok. 0 passed; 0 failed; 5 filtered out\n"), 0);
    }

    /// A program that leaves before it is done may do so as if all was well.
    #[test]
    fn test_programs_have_to_tell_of_all_that_they_announce() {
        let (two, result) = ("running 2 tests\ntest a ... ok\nabout a\ntest b ... ignored\n", "\ntest result: ok. 1 passed; 0 failed\n");
        let none = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed\n";
        for whole in [&[two, result][..], &[none], &[none, two, result, none], &["warning: x\n", none]] {
            assert_eq!(libtest::whole(&whole.concat()), Ok(()));
        }
        let without = "ended without a result";
        for (cut, why) in [
            (&[""][..], without),
            (&[two], without),
            (&[two, result, two], without),
            (&["running 1 test\n", result], "told of 0 tests, and there are 1"),
            (&["running 3 tests\n", two, result], "told of 2 tests, and there are 3"),
            (&[result], "a result of nothing"),
        ] {
            let cut = cut.concat().replace("running 3 tests\nrunning 2 tests\n", "running 3 tests\n");
            assert_eq!(libtest::whole(&cut), Err(why.to_string()), "{cut}");
        }
    }

    /// A whole suite: built, run and compared with its ledger, as `ci` does it.
    #[test]
    fn a_suite_is_judged_by_what_ran_beside_others_or_alone() {
        let dir = TempDir::new("suite");
        let write = |file: &str, text: &str| {
            fs::create_dir_all(dir.0.join(file).parent().unwrap()).unwrap();
            fs::write(dir.0.join(file), text).unwrap();
        };
        let odd = "#[test]\nfn d() {\n    match include_bytes_at_run_time() {\n        b\"fails\" => panic!(\"as asked\"),\n        \
                   b\"leaves\" => std::process::exit(0),\n        _ => {}\n    }\n}\n\n\
                   fn include_bytes_at_run_time() -> &'static [u8] {\n    std::fs::read(\"mood\").unwrap().leak()\n}\n";
        for (file, text) in [
            ("Cargo.toml", "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n"),
            ("src/lib.rs", "/// ```\n/// assert_eq!(fixture::two(), 2);\n/// ```\npub fn two() -> u32 {\n    2\n}\n"),
            ("tests/good.rs", "#[test]\nfn a() {}\n\n#[test]\nfn b() {}\n"),
            // Fails the first time.
            (
                "tests/flaky.rs",
                "#[test]\nfn c() {\n    let there = std::fs::exists(\"there\").unwrap();\n    \
                                std::fs::write(\"there\", \"\").unwrap();\n    assert!(there);\n}\n",
            ),
            ("tests/odd.rs", odd),
            ("tests/e2e/LEDGER.txt", "tests/flaky.rs::c @ 1\ntests/good.rs::a @ 2\ntests/good.rs::b @ 3\ntests/odd.rs::d @ 4\n"),
        ] {
            write(file, text);
        }
        let root = fs::canonicalize(&dir.0).unwrap();
        let suite = |mood: &str, ships: Vec<beside::Run>| {
            write("mood", mood);
            // How much memory it took is another one each time.
            let found = ledger::run_tests(&root, ships, 2, &mut Vec::new())?;
            let (found, rest) = found.split_once(" at a time, with ").unwrap();
            Ok::<_, String>(format!("{found}{}", rest.split_once(" MB of memory at most").unwrap().1))
        };
        let found = "4 of 4 ledger entries ran and passed, in 4 binaries";
        assert_eq!(suite("good", vec![]).unwrap(), format!("{found}; 2\nWARNING: failed beside others, passes alone: tests/flaky.rs"));
        let begin = "\ntests: what ran is not what the ledger lists:\n  the test binary of ";
        assert_eq!(suite("fails", vec![]).unwrap_err(), format!("{begin}tests/odd.rs failed\n  failed: tests/odd.rs::d"));
        assert_eq!(suite("leaves", vec![]).unwrap_err(), format!("{begin}tests/odd.rs failed\n  did not run: tests/odd.rs::d"));

        // What ships runs with them and has to pass, but does not stand for what is in the ledger.
        let ships = |outcome: &str| {
            let mut command = Command::new("sh");
            command.args(["-c", &format!("echo running 1 test; echo 'test a ... {outcome}'; echo test result: 1; [ {outcome} = ok ]")]);
            vec![beside::Run { name: format!("tests/good.rs{AS_IT_SHIPS}"), command, alone: false, long: 0 }]
        };
        assert_eq!(suite("good", ships("ok")).unwrap(), format!("{found}; what ships passed as it ships; 2"));
        assert_eq!(suite("good", ships("FAILED")).unwrap_err(), format!("{begin}tests/good.rs as it ships failed"));

        // What runs alone and fails there at first, one or some of them.
        let disturbed = |names: &[&str]| {
            let once = |name: &&str| {
                let (there, passes) = (format!("{name}_there"), "echo running 1 test; echo 'test a ... ok'; echo test result: 1");
                let mut command = Command::new("sh");
                command.args(["-c", &format!("if [ -e {there} ]; then {passes}; else touch {there}; exit 1; fi")]).current_dir(&root);
                beside::Run { name: format!("{name}{AS_IT_SHIPS}"), command, alone: true, long: 0 }
            };
            suite("good", names.iter().map(once).collect())
        };
        let twice = "WARNING: failed alone, then passes twice in a row";
        assert_eq!(
            disturbed(&["a", "b"]).unwrap(),
            format!("{found}; what ships passed as it ships; 2\n{twice}: a as it ships, b as it ships")
        );
        let why = disturbed(&["c", "d", "e"]).unwrap_err();
        assert!(
            why.contains("  3 failed alone at first: ") && why.ends_with(&format!("{twice}: c as it ships, d as it ships, e as it ships")),
            "{why}"
        );
        write("tests/e2e/LEDGER.txt", "tests/flaky.rs::c @ 1\ntests/good.rs::a @ 2\ntests/good.rs::b @ 3\n");
        let why = suite("good", vec![]).unwrap_err();
        assert!(why.ends_with("\n  ran, but is not in the ledger: tests/odd.rs::d"), "{why}");
    }

    /// An empty directory, removed again whether or not the test passes.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = env::temp_dir().join(format!("atlas-xtask-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Path, contents and modification time of every file under `dir`.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
        let mut out = Vec::new();
        for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                out.extend(snapshot(&path));
            } else {
                out.push((path.clone(), fs::read(&path).unwrap(), entry.metadata().unwrap().modified().unwrap()));
            }
        }
        out.sort();
        out
    }

    fn copies_of_this_process() -> usize {
        let prefix = format!("atlas-mutants-{}-", std::process::id());
        fs::read_dir(env::temp_dir()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&prefix)).count()
    }

    /// Tests that start the runner take turns: how many copies there are is counted for the whole process.
    fn one_run_at_a_time() -> std::sync::MutexGuard<'static, ()> {
        static RUNS: std::sync::Mutex<()> = std::sync::Mutex::new(());
        RUNS.lock().unwrap_or_else(|failed| failed.into_inner())
    }

    /// The runner itself, on a small crate: each verdict is reached for real,
    /// and the tree it is started from is never written to, not even by a run
    /// that stops half way.
    #[test]
    fn runner_judges_mutants_and_never_touches_the_working_tree() {
        let _alone = one_run_at_a_time();
        let dir = TempDir::new("fixture");
        let root = dir.0.clone();
        fs::create_dir_all(root.join("src")).unwrap();
        let manifest = "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n";
        let source = "pub fn double(x: u32) -> u32 {\n    x * 2\n}\n\npub fn untested() -> u32 {\n    7\n}\n\n\
                      #[test]\nfn doubles() {\n    assert_eq!(double(4), 8);\n}\n";
        fs::write(root.join("Cargo.toml"), manifest).unwrap();
        fs::write(root.join("src/lib.rs"), source).unwrap();
        let files = ["Cargo.toml", "src/lib.rs"].map(String::from);
        let before = snapshot(&root);

        let mutant = |name: &str, find: &str, replace: &str, killed_by: &[&str]| Mutant {
            name: name.into(),
            file: "src/lib.rs".into(),
            killed_by: killed_by.iter().map(|a| a.to_string()).collect(),
            find: find.into(),
            replace: replace.into(),
        };
        let set = [
            mutant("wrong_factor", "x * 2", "x * 3", &["--lib"]),
            mutant("survivor", "    7", "    8", &["--lib"]),
            mutant("stale", "x * 5", "x * 6", &["--lib"]),
            mutant("does_not_compile", "x * 2", "x * \"2\"", &["--lib"]),
            mutant("aborts", "x * 2", "std::process::abort()", &["--lib"]),
            // After all of these the copy must be back in its original state.
            mutant("survivor_again", "    7", "    9", &["--lib", "doubles"]),
        ];
        let verdicts = mutants::run(&root, &files, &set).unwrap();
        assert!(
            matches!(&verdicts[0], Verdict::Killed { by, why } if by == "doubles" && why.contains("left: 12") && why.contains("right: 8")),
            "{:?}",
            verdicts[0]
        );
        assert_eq!(verdicts[1], Verdict::Survived);
        assert_eq!(verdicts[2], Verdict::Stale(0));
        assert!(matches!(&verdicts[3], Verdict::Invalid(why) if why.contains("does not compile")), "{:?}", verdicts[3]);
        assert!(matches!(&verdicts[4], Verdict::Killed { by, .. } if by.contains("SIGABRT")), "{:?}", verdicts[4]);
        assert_eq!(verdicts[5], Verdict::Survived);
        assert!(snapshot(&root) == before, "the runner changed the working tree");
        assert_eq!(copies_of_this_process(), 0, "the runner left its copy behind");

        // A command that tests nothing, or fails without a mutant, is an error.
        let error = mutants::run(&root, &files, &[mutant("typo", "x * 2", "x * 3", &["--lib", "no_such_test"])]).unwrap_err();
        assert!(error.contains("runs no test"), "{error}");
        let error = mutants::run(&root, &files, &[mutant("typo", "x * 2", "x * 3", &["--test", "nope"])]).unwrap_err();
        assert!(error.contains("fails without any mutant"), "{error}");
        // But the others are judged that can be, on either side of it.
        let set = [
            mutant("before", "x * 2", "x * 3", &["--lib"]),
            mutant("typo", "x * 2", "x * 3", &["--test", "nope"]),
            mutant("behind", "    7", "    8", &["--lib"]),
        ];
        let verdicts = mutants::run(&root, &files, &set).unwrap();
        assert!(matches!(&verdicts[0], Verdict::Killed { .. }), "{:?}", verdicts[0]);
        assert!(matches!(&verdicts[1], Verdict::Invalid(why) if why.contains("fails without any mutant")), "{:?}", verdicts[1]);
        assert_eq!(verdicts[2], Verdict::Survived);

        // Interrupted between planting a defect and restoring it: the defect
        // is in the copy only.
        let scratch = Scratch::create(&root, &files).unwrap();
        scratch.write("src/lib.rs", b"planted defect").unwrap();
        assert!(!scratch.repo().starts_with(&root));
        assert_eq!(fs::read(scratch.repo().join("src/lib.rs")).unwrap(), b"planted defect");
        assert!(snapshot(&root) == before, "a planted defect reached the working tree");
        drop(scratch);
        assert_eq!(copies_of_this_process(), 0);
    }

    /// What ships is built in another way than what is built for tests, and a defect may be in the one alone.
    #[test]
    fn runner_judges_what_ships() {
        let _alone = one_run_at_a_time();
        let dir = TempDir::new("ships");
        let program = "fn main() {\n    println!(\"{}\", if cfg!(debug_assertions) { \"for tests\" } else { \"ships\" });\n}\n";
        let test = "#[test]\nfn says() {\n    let folder = std::env::var_os(\"ATLAS_PROGRAMS\").map(std::path::PathBuf::from);\n    \
                    let program = folder.map_or(env!(\"CARGO_BIN_EXE_fixture\").into(), |folder| folder.join(\"fixture\"));\n    \
                    let said = std::process::Command::new(program).output().unwrap().stdout;\n    \
                    assert!(said == b\"for tests\\n\" || said == b\"ships\\n\");\n}\n";
        let files = [
            ("Cargo.toml", "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n"),
            ("src/main.rs", program),
            ("tests/says.rs", test),
        ];
        for (file, text) in files {
            fs::create_dir_all(dir.0.join(file).parent().unwrap()).unwrap();
            fs::write(dir.0.join(file), text).unwrap();
        }
        let mutant = |find: &str, replace: &str, killed_by: &str| Mutant {
            name: format!("{replace} {killed_by}"),
            file: "src/main.rs".into(),
            killed_by: killed_by.split(' ').map(String::from).collect(),
            find: find.into(),
            replace: replace.into(),
        };
        let set = [
            mutant("\"ships\"", "\"sinks\"", "ships -p fixture"),
            mutant("\"ships\"", "\"sinks\"", "-p fixture"),
            mutant("\"for tests\"", "\"for nobody\"", "ships -p fixture --test says"),
            mutant("\"for tests\"", "\"for nobody\"", "-p fixture"),
            mutant("\"ships\"", "5", "ships -p fixture"),
        ];
        let verdicts = mutants::run(&dir.0, &files.map(|(file, _)| file.to_string()), &set).unwrap();
        assert!(matches!(&verdicts[0], Verdict::Killed { by, .. } if by == "says"), "{:?}", verdicts[0]);
        assert_eq!((&verdicts[1], &verdicts[2]), (&Verdict::Survived, &Verdict::Survived));
        assert!(matches!(&verdicts[3], Verdict::Killed { by, .. } if by == "says"), "{:?}", verdicts[3]);
        assert!(matches!(&verdicts[4], Verdict::Invalid(why) if why.contains("does not compile")), "{:?}", verdicts[4]);
        let error = mutants::run(&dir.0, &["Cargo.toml".to_string()], &[mutant("a", "b", "ships --test says")]).unwrap_err();
        assert!(error.contains("of which package"), "{error}");
    }

    #[test]
    fn shaders_are_cut_in_every_combination_of_settings() {
        assert_eq!(combinations(&[]), [[0u32; 0]]);
        assert_eq!(combinations(&[&[0, 1], &[7], &[2, 3]]), [[0, 7, 2], [0, 7, 3], [1, 7, 2], [1, 7, 3]]);
        // The seventeen parts and the three outputs of the globe. (Seven, until there were rivers and
        // borders, nine until there was the Moon, ten until there were planets, eleven until there was relief,
        // twelve until there were roads, thirteen until the air came out of a table, fourteen until the ground
        // had a surface, fifteen until something covered the land, and sixteen until there were photos of the ground.)
        let globe = SHADERS.iter().find(|(file, ..)| *file == "globe.frag").unwrap();
        // (Each three times since 2026-12-24: without an image of the aurora, and with one to read
        // or to fill.)
        assert_eq!(combinations(globe.3).len(), 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 3 * 3);
        // There are roads where there is land, and a table where there is air: three ways each for
        // two parts. For each of them without an aurora there is one more, which reads that out of an
        // image. (Until 2026-12-25 only for those with a table.) And one fills the image. With a surface of the ground eight
        // parts are free: air, grid, aurora, dithering, sun, Moon, points and relief. And there is one more for each without an
        // aurora there, too. What covers the ground is there where there is land, as roads are: five ways for the three of
        // them, and not three for two. And photos are there on a surface or not, whatever else is.
        let ways = ways(globe.0, globe.3);
        let out_of_an_image = 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 3 * 3 * 5;
        let on_a_surface = 2 * 2 * 2 * 2 * 2 * 2 * 2 * 3 * (2 + 1) * 2;
        assert_eq!(ways.len(), 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 2 * 3 * 3 * 5 + out_of_an_image + 1 + on_a_surface);
        assert!(ways.iter().all(|way| way[20] <= way[10] && way[21] <= way[0] && way[24] <= way[10]));
        assert!(ways.iter().all(|way| way[22] != 1 || way[5] == 0));
        assert!(ways.iter().all(|way| way[25] <= way[23] && way[23] <= 1 - way[10].max(way[21])));
        let fills: Vec<_> = ways.iter().filter(|way| way[22] == 2).collect();
        assert_eq!(fills, [&[0, 0, 16, 1, 0, 1, 24, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 512f32.to_bits(), 0, 0, 2, 0, 0, 0]]);
    }

    /// `spirv-val` sees what a driver gets, all of it: the globe with any parts, and the program
    /// that paints the mask with each of its paints.
    #[test]
    fn what_is_validated_is_what_the_engine_hands_over() {
        let paints = [paint::LAND_ALONE, paint::LAND, paint::ICE].map(|paint| vec![paint.to_bits()]);
        // Of the globe there are four times as many as before there were rivers and borders, with
        // the Moon twice as many again, once more with planets, and once more with relief. With
        // roads, which are only asked for on land, there are half as many again, and half as many
        // again with a table of the air, which is only asked for where there is air. Half of all
        // work out no aurora, and may read one out of an image. (Until 2026-12-25 only with a table.) And one fills that.
        // With what covers the ground, which is only asked for on land, there are two thirds as many again.
        // A ground with a surface has no land and no table yet: 768 more, and 384 that read such an image. And all of these once more
        // with photos.
        let everything = [(1, 0, 0), (1, 1, 0), (0, 1, 1), (0, 0, 1)].map(|(aurora, table, image)| {
            vec![1, 1, 16, 1, 0, aurora, 24, 1, 1, 255, 1, 1, 1, 1, 1, 1, 0, 0, 1, 512f32.to_bits(), 1, table, image, 0, 1, 0]
        });
        for (name, program, count, some) in [
            ("globe.frag", &atlas_globe::shaders_gen::GLOBE_FRAG[..], 46080 + 23040 + 1 + 1152 * 2, &everything[..]),
            ("cover.frag", &atlas_land::shaders_gen::COVER_FRAG[..], 3, &paints[..]),
        ] {
            let (_, _, _, settings) = SHADERS.iter().find(|(file, ..)| *file == name).unwrap();
            let seen = std::sync::Mutex::new(Vec::new());
            let look = |_: &str, words: &[u32]| {
                seen.lock().unwrap().push(words.to_vec());
                Ok(())
            };
            assert_eq!(validate_cuts(name, program, settings, look), Ok(()));
            let mut seen = seen.into_inner().unwrap();
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), count, "{name}: different programs");
            for settings in some {
                let mut room = vec![0; program.len()];
                let cut = atlas_spirv::cut(program, settings, &mut room).unwrap();
                assert!(cut.len() < program.len() && seen.iter().any(|words| words == cut), "{name} with {settings:?}");
            }
            let refuse = |what: &str, _: &[u32]| if what.contains(&format!("{:?}", some[0])) { Err(what.to_string()) } else { Ok(()) };
            assert!(validate_cuts(name, program, settings, refuse).unwrap_err().starts_with(name));
        }
    }

    /// Side by side everything is looked at, once, and whichever it is that is wrong, it is
    /// said.
    #[test]
    fn checks_side_by_side_leave_nothing_out() {
        for count in [0, 1, 7, 100] {
            let items: Vec<usize> = (0..count).collect();
            let seen: Vec<_> = items.iter().map(|_| std::sync::atomic::AtomicU32::new(0)).collect();
            let look = |item: &usize| {
                seen[*item].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Ok(())
            };
            assert_eq!(side_by_side(&items, look), Ok(()));
            assert!(seen.iter().all(|times| times.load(std::sync::atomic::Ordering::Relaxed) == 1), "of {count}");
            for wrong in 0..count {
                let check = |item: &usize| if *item == wrong { Err(format!("{item}")) } else { Ok(()) };
                assert_eq!(side_by_side(&items, check), Err(wrong.to_string()), "of {count}");
            }
        }
    }

    /// `spirv-val` is all that keeps a program that was cut wrong from the drivers.
    /// Here a shell says what it might say.
    #[test]
    fn what_the_validator_says_counts() {
        let asked = |script: &str| {
            let mut shell = Command::new("sh");
            shell.args(["-c", script]);
            validate(shell, "a program", &[0x0723_0203, 1])
        };
        assert_eq!(asked("cat > /dev/null"), Ok(()));
        assert_eq!(asked("cat > /dev/null; exit 1"), Err("shaders: spirv-val rejects a program".into()));
        // It is asked about this program: these eight bytes, and no more.
        assert_eq!(asked("test \"$(od -An -v -tx1 | tr -d ' \\n')\" = 0302230701000000"), Ok(()));
        let nobody = validate(Command::new("no-such-validator"), "a program", &[]).unwrap_err();
        assert!(nobody.contains("cannot start no-such-validator") && nobody.contains("ATLAS_SPIRV_VAL"), "{nobody}");
    }

    #[test]
    fn generated_spirv_is_compared_word_for_word() {
        let text = "pub const A_SOURCE_FNV: u64 = 0x00000000000000aa;\npub static A: [u32; 3] = [\n    0x07230203, 0x00000001,\n    0x00000002,\n];\n\
                    pub const B_SOURCE_FNV: u64 = 0xbb;\npub static B: [u32; 1] = [0x3];\n";
        let words = [0x0723_0203, 1, 2];
        assert_eq!(parse_generated(text, "A"), Ok((0xaa, words.to_vec())));
        assert_eq!(parse_generated(text, "B"), Ok((0xbb, vec![3])));
        assert_eq!(compare_generated(text, "A", 0xaa, &words), Ok(()));
        // The reviewer's hole: a stale module under an up-to-date source hash.
        assert!(compare_generated(text, "A", 0xaa, &[0x0723_0203, 1, 9]).unwrap_err().contains("word 2"));
        assert!(compare_generated(text, "A", 0xab, &words).unwrap_err().contains("source hash"));
        assert!(compare_generated(text, "A", 0xaa, &words[..2]).unwrap_err().contains("3 words are checked in"));
        assert!(parse_generated(text, "C").is_err());
        assert!(parse_generated(&text.replace("[u32; 3]", "[u32; 4]"), "A").unwrap_err().contains("declares 4"));
        assert!(parse_generated(&text.replace("0x00000001", "1"), "A").is_err());
        assert!(parse_generated(&format!("{text}{text}"), "A").unwrap_err().contains("more than once"));
    }
    #[test]
    fn json_messages_parse() {
        let v =
            json::parse(r#" {"a": [1, -2.5e3, true, null], "b": {"c": "x\\y \"q\" \u00e9 \ud83d\ude00 é"}, "d": {}, "e": []} "#).unwrap();
        assert_eq!(v.at(&["b", "c"]).and_then(Json::str), Some("x\\y \"q\" é 😀 é"));
        assert_eq!(
            v.at(&["a"]),
            Some(&Json::Array(vec![Json::Number("1".into()), Json::Number("-2.5e3".into()), Json::Bool(true), Json::Null]))
        );
        assert_eq!((v.at(&["d"]), v.at(&["e"])), (Some(&Json::Object(vec![])), Some(&Json::Array(vec![]))));
        assert_eq!((v.at(&["b", "x"]), v.at(&["a", "c"])), (None, None));
        for bad in ["", "{", "[1", "{\"a\" 1}", "\"a", "{} x", "[1 2]", "\"\\q\""] {
            assert!(json::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn test_names_lead_to_the_files_in_the_ledger() {
        let files =
            ["c/src/lib.rs", "c/src/adaptive.rs", "c/src/deep/mod.rs", "c/src/deep/er.rs", "c/tests/abi.rs", "c/src/outer/inner.rs"];
        let entry = |root: &str, test: &str| ledger::entry(root, test, &|f| files.contains(&f));
        assert_eq!(entry("c/src/lib.rs", "top"), "c/src/lib.rs::top");
        assert_eq!(entry("c/src/lib.rs", "tests::a"), "c/src/lib.rs::a");
        assert_eq!(entry("c/src/lib.rs", "adaptive::tests::a"), "c/src/adaptive.rs::a");
        assert_eq!(entry("c/src/lib.rs", "deep::a"), "c/src/deep/mod.rs::a");
        assert_eq!(entry("c/src/lib.rs", "deep::er::tests::more::a"), "c/src/deep/er.rs::a");
        // `mod outer { mod inner; }`
        assert_eq!(entry("c/src/lib.rs", "outer::inner::a"), "c/src/outer/inner.rs::a");
        // Test files of the same name in two packages stay apart.
        assert_eq!(entry("c/tests/abi.rs", "a"), "c/tests/abi.rs::a");
        assert_eq!(entry("d/tests/abi.rs", "a"), "d/tests/abi.rs::a");
    }

    #[test]
    fn test_binaries_are_read_from_cargo_messages() {
        let message = |test: bool, exe: &str| {
            format!(
                r#"{{"reason":"compiler-artifact","manifest_path":"/r/crates/x/Cargo.toml","target":{{"name":"x","src_path":"/r/crates/x/src/lib.rs","test":true}},"profile":{{"opt_level":"2","test":{test}}},"executable":{exe},"fresh":true}}"#
            )
        };
        let text = [
            message(true, r#""/r/t/x-1""#),
            message(false, "null"),
            message(false, r#""/r/t/bin""#),
            r#"{"reason":"build-finished","success":true}"#.into(),
        ];
        let found = ledger::binaries(&text.join("\n"), Path::new("/r")).unwrap();
        assert_eq!(
            found,
            [ledger::Binary { crate_root: "crates/x/src/lib.rs".into(), package_dir: "/r/crates/x".into(), executable: "/r/t/x-1".into() }]
        );
        assert!(ledger::binaries(&text[0], Path::new("/elsewhere")).is_err());
    }

    #[test]
    fn every_ledger_entry_must_have_run_and_passed() {
        let ledger = ledger::entries("# comment\n\na.rs::x\na.rs::y @ 0123456789abcdef\na.rs::x @ 0123456789abcdef\n");
        assert_eq!(ledger.iter().collect::<Vec<_>>(), ["a.rs::x", "a.rs::y"]);
        let judge = |ran: &[(&str, Outcome)]| ledger::problems(&ledger, &ran.iter().map(|(n, o)| (n.to_string(), *o)).collect::<Vec<_>>());
        assert_eq!(judge(&[("a.rs::x", Outcome::Ok), ("a.rs::y", Outcome::Ok)]), [""; 0]);
        assert_eq!(judge(&[("a.rs::x", Outcome::Ok)]), ["did not run: a.rs::y"]);
        assert_eq!(judge(&[("a.rs::x", Outcome::Ignored), ("a.rs::y", Outcome::Failed)]), ["ignored: a.rs::x", "failed: a.rs::y"]);
        // Same name in another file is not the same test.
        assert_eq!(
            judge(&[("a.rs::x", Outcome::Ok), ("b.rs::y", Outcome::Ok)]),
            ["did not run: a.rs::y", "ran, but is not in the ledger: b.rs::y"]
        );
        // One passing run does not excuse another that was skipped.
        assert_eq!(judge(&[("a.rs::x", Outcome::Ok), ("a.rs::x", Outcome::Ignored), ("a.rs::y", Outcome::Ok)]), ["ignored: a.rs::x"]);
    }

    #[test]
    fn no_test_counts_that_ran_twice() {
        let ran = |names: &[&str]| ledger::ran_twice(&names.iter().map(|n| (n.to_string(), Outcome::Ok)).collect::<Vec<_>>());
        assert_eq!(ran(&["b.rs::x", "a.rs::x", "a.rs::y"]), [""; 0]);
        assert_eq!(ran(&["b.rs::x", "a.rs::x", "a.rs::y", "b.rs::x"]), ["ran twice: b.rs::x"]);
    }

    #[test]
    fn only_tests_of_a_macs_windows_may_be_missing_elsewhere() {
        let ledger = std::fs::read_to_string(root().join("tests/e2e/LEDGER.txt")).expect("the ledger");
        let found = ledger::only_on_a_mac(&ledger::entries(&ledger));
        let files: std::collections::BTreeSet<&str> = found.iter().filter_map(|entry| entry.split("::").next()).collect();
        assert_eq!(
            files.into_iter().collect::<Vec<_>>(),
            ["crates/atlas_window/src/macos/mod.rs", "crates/atlas_window/src/macos/objc.rs"]
        );
        let some = ledger::entries("crates/atlas_window/src/lib.rs::a\ncrates/atlas_window/src/macos/x.rs::b\ntests/macos/x.rs::c\n");
        assert_eq!(ledger::only_on_a_mac(&some).into_iter().collect::<Vec<_>>(), ["crates/atlas_window/src/macos/x.rs::b"]);
    }

    #[test]
    fn ledger_lines_may_be_added_but_not_lost() {
        let base = "# head\na\nb\nb\nc\n";
        for fine in [base, "# head\na\nb\nb\nc", "# head\na\nb\nnew\nb\nc\nnew\n", "# head\nnew\na\nb\nb\nc\n"] {
            assert_eq!(ledger::lost_line(base, fine), None, "{fine}");
        }
        assert_eq!(ledger::lost_line(base, "# head\na\nb\nb\n"), Some("c"));
        assert_eq!(ledger::lost_line(base, "# head\na\nb\nc\n"), Some("b"), "one of two equal lines");
        assert_eq!(ledger::lost_line(base, "# head\nb\na\nb\nc\n"), Some("b"), "reordered");
        assert_eq!(ledger::lost_line(base, "# head\na\nb @ 1\nb\nc\n"), Some("b"), "rewritten");
        assert_eq!(ledger::lost_line(base, ""), Some("# head"));
        assert_eq!(ledger::lost_line("", "a\n"), None);
    }

    /// The comparison with git, on a real repository.
    #[test]
    fn ledger_is_compared_with_the_merge_base() {
        let dir = TempDir::new("git");
        let root = dir.0.clone();
        let path = root.join("tests/e2e/LEDGER.txt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let git = |args: &[&str]| {
            let mut cmd = Command::new("git");
            cmd.current_dir(&root).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            let out = cmd.args(["-c", "user.name=t", "-c", "user.email=t@localhost"]).args(args).output().expect("this test needs git");
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        let commit = |text: &str| {
            fs::write(&path, text).unwrap();
            git(&["add", "-A"]);
            git(&["commit", "-q", "-m", "x"]);
        };
        let check = |text: &str, no_git: bool| {
            fs::write(&path, text).unwrap();
            ledger::check_against_git(&root, no_git)
        };

        // No repository: an error that says how to go on, or a warning.
        let error = check("a\n", false).unwrap_err();
        assert!(error.contains("cannot tell") && error.contains("ATLAS_NO_GIT=1"), "{error}");
        assert!(check("a\n", true).unwrap().contains("NOT CHECKED"));

        // Without origin/main: against HEAD.
        git(&["init", "-q"]);
        commit("a\nb\n");
        assert!(check("a\nb\nc\n", false).unwrap().contains("HEAD"));
        assert!(check("a\n", false).unwrap_err().contains("  b"));

        // With it: against the merge base, so what a branch added itself it
        // may still take back, and what main gained since does not matter.
        git(&["branch", "main-line"]);
        git(&["checkout", "-q", "-b", "topic"]);
        commit("a\nb\nmine\n");
        git(&["checkout", "-q", "main-line"]);
        commit("a\nb\ntheirs\n");
        git(&["update-ref", "refs/remotes/origin/main", "main-line"]);
        git(&["checkout", "-q", "topic"]);
        assert!(check("a\nb\nother\n", false).unwrap().contains("merge base with origin/main"));
        // The variable excuses a missing git, not a deleted line.
        for no_git in [false, true] {
            assert!(check("b\nmine\n", no_git).unwrap_err().contains("  a"));
        }
        // Committing the deletion does not hide it.
        commit("b\nmine\n");
        assert!(check("b\nmine\n", false).unwrap_err().contains("  a"));
    }
}
