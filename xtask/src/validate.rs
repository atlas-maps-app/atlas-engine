//! `validate`: the tests that draw, once more, watched by the Khronos validation layer; and the
//! program on the smallest devices, which another layer plays.
//!
//! The CPU driver that the tests run on forgives mistakes in the use of Vulkan that others do
//! not. The first layer knows the rules of the specification and names those that a call breaks.
//! The other one takes away what a phone does not have. Both come with the Vulkan SDK, not with
//! this repository, and `ci` does without them. `docs/TESTING.md` says what they found and what
//! they cannot see.
//!
//! `validate SDK DRIVER [NAME,...] [K/N]`: SDK is the folder with the SDK's `lib` and `share`,
//! DRIVER the library of a Vulkan driver, a NAME a part of the name of a test file, or `devices`,
//! and K/N every Nth file from the Kth on, for several runs side by side.

use super::ledger::{self, Binary};
use super::libtest::{self, Outcome};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;

/// The crates whose tests make Vulkan objects.
const PACKAGES: [&str; 5] = ["atlas_android", "atlas_app", "atlas_engine", "atlas_gpu", "e2e"];

/// Test files that say nothing under the layer, and why.
const LEFT_OUT: [(&str, &str); 1] = [("tests/e2e/tests/timing.rs", "it compares times, and the layer takes its own")];

const OTHER_FORMAT: &str = "VUID-VkSwapchainCreateInfoKHR-imageFormat-01273";
const MOVES: &str = "a surface is said to change to a format that the driver's has not";
const OFFERED: &str = "the engine is told of a format that the surface does not have";
const PLAYED: &str = "the Android that these tests play has the formats of phones, which the driver's surface has not";

/// In the place of a test: whichever of the file. Nothing is expected of a single one there, and they
/// all run at once.
const WHOLE_FILE: &str = "";

/// What the layer rightly says about a test, and why it stays: the file, the test, the message.
/// Each of them has to come: a run without them would show that nobody is watching.
const EXPECTED: [(&str, &str, &str, &str); 25] = [
    ("crates/atlas_android/tests/program.rs", WHOLE_FILE, OTHER_FORMAT, PLAYED),
    ("crates/atlas_android/tests/debug_panel.rs", WHOLE_FILE, OTHER_FORMAT, PLAYED),
    ("crates/atlas_android/tests/debug_finer.rs", WHOLE_FILE, OTHER_FORMAT, PLAYED),
    ("crates/atlas_android/tests/internet_page.rs", WHOLE_FILE, OTHER_FORMAT, PLAYED),
    ("crates/atlas_android/tests/both_on_the_panel.rs", WHOLE_FILE, OTHER_FORMAT, PLAYED),
    ("tests/e2e/tests/turned.rs", WHOLE_FILE, OTHER_FORMAT, PLAYED),
    ("tests/e2e/tests/debug_panel_turned.rs", WHOLE_FILE, OTHER_FORMAT, PLAYED),
    ("tests/e2e/tests/debug_panel.rs", "e2e_a_panel_comes_through_all_that_changes_under_it", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/air_life.rs", "e2e_a_table_stays_on_a_surface_of_another_format", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/depth.rs", "e2e_depth_moves_to_other_sizes_and_formats", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/cover_life.rs", "e2e_cover_moves_to_a_surface_of_another_format", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/land_life.rs", "e2e_land_moves_to_a_surface_of_another_format", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/land_life.rs", "e2e_land_with_ice_moves_to_a_surface_of_another_format", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/lines_life.rs", "e2e_land_with_lines_moves_to_a_surface_of_another_format", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/lines_life.rs", "e2e_land_with_roads_moves_to_a_surface_of_another_format", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/names_life.rs", "e2e_names_move_to_a_surface_of_another_format", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/names_life.rs", "e2e_names_without_land_move_to_a_surface_of_another_format", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/relief_life.rs", "e2e_relief_moves_to_a_surface_of_another_format", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/stars_life.rs", "e2e_stars_move_to_a_surface_of_another_format", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/scaled.rs", "e2e_an_enlarged_world_lives_through_everything", OTHER_FORMAT, MOVES),
    ("tests/e2e/tests/commands.rs", "e2e_a_surface_gets_the_colour_space_it_was_chosen_for", OTHER_FORMAT, OFFERED),
    (
        "tests/e2e/tests/commands.rs",
        "e2e_a_surface_gets_the_colour_space_it_was_chosen_for",
        "VUID-VkSwapchainCreateInfoKHR-imageColorSpace-parameter",
        "and of colour spaces that take an extension the driver does not have",
    ),
    ("tests/e2e/tests/commands.rs", "e2e_pixels_are_described_as_they_are_stored", OTHER_FORMAT, OFFERED),
    ("tests/e2e/tests/commands.rs", "e2e_ten_bits_for_sdr_only_where_asked_for", OTHER_FORMAT, OFFERED),
    (
        "tests/e2e/tests/order.rs",
        "e2e_presented_frames_follow_the_order_rules",
        "SYNC-HAZARD-PRESENT-AFTER-WRITE",
        "the display that this test plays hands each image on to the driver later, and by itself",
    ),
];

/// Everything that is switched on: the rules, and whether what one command writes is there when
/// another one reads it, or a program does. (The layer has a third part, programs that watch
/// themselves on the GPU. It wants to know where buffers are, which Vulkan 1.1 cannot say.)
const SETTINGS: &str = "\
khronos_validation.debug_action = VK_DBG_LAYER_ACTION_LOG_MSG
khronos_validation.report_flags = error,warn,info
khronos_validation.validate_sync = true
khronos_validation.syncval_shader_accesses_heuristic = true
";

/// Every engine that is watched says so, and by which parts of the layer: these have to be among
/// them.
const WATCHED: &str = "CURRENT-VALIDATION-ENABLED";
const PARTS: [&str; 5] = ["Core Checks", "Synchronization", "Stateless Parameter", "Object lifetime", "Thread Safety"];

/// The devices that are played: a file of the SDK, a profile in it, which holds what a device has to
/// have at least, and whether that names a format with a stencil. Extensions, formats and what a format
/// is good for are taken away if they are not in it, and so are features and limits that it says less of
/// than the driver has. Of others it says nothing, and they stay: only the last one names them all.
const DEVICES: [(&str, &str, bool); 3] = [
    ("VP_ANDROID_vulkan_profile_2022.json", "VP_ANDROID_vulkan_profile_2022", false),
    ("VP_ANDROID_vulkan_profile_2025.json", "VP_ANDROID_vulkan_profile_2025", true),
    ("VP_LUNARG_minimum_requirements.json", "VP_LUNARG_minimum_requirements_1_1", false),
];

/// What the program draws there: everything there is, by day and by night, for each kind of screen.
const PLACES: [&str; 2] = [
    "--lat 43.5 --lon 13 --alt 700000 --heading 350 --pitch -48 --time 1782036000",
    "--lat 62 --lon 15 --alt 600000 --heading 340 --pitch -35 --time 1766250000 --aurora 7 --exposure 40",
];
const IN_LIGHT: &str = "linear";
const OUTPUTS: [&str; 4] = ["sdr", "sdr10", "hdr10", IN_LIGHT];

/// Vulkan promises each device one of two formats with a stencil, which a profile cannot say: most of
/// those that are used here name neither. This is one of them. (Without it there is no land.)
const STENCIL: &str = "\"atlas_stencil\": {\"formats\": {\"VK_FORMAT_D32_SFLOAT_S8_UINT\": {\"VkFormatProperties\": \
    {\"linearTilingFeatures\": [], \"optimalTilingFeatures\": [\"VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT\"], \
    \"bufferFeatures\": []}}}},";

/// What the layer said about a test file, or about one test.
#[derive(Debug, Default, PartialEq, Eq)]
struct Said {
    /// So many tests passed meanwhile, and so many engines were watched.
    tests: usize,
    engines: usize,
    /// Each kind of message, how often it came, and the text of the first one.
    messages: BTreeMap<String, (usize, String)>,
}

pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
    let [sdk, driver, ref choice @ ..] = *options else {
        return Err("validate SDK DRIVER [NAME,...] [K/N]: the SDK's folder with `lib` and `share`, and a driver's library".into());
    };
    let there = |path: PathBuf| fs::canonicalize(&path).map_err(|e| format!("{}: {e}", path.display()));
    let library = if cfg!(target_os = "macos") { "lib/libvulkan.dylib" } else { "lib/libvulkan.so" };
    let (loader, driver) = (there(Path::new(sdk).join(library))?, there(driver.into())?);
    let layers = there(Path::new(sdk).join("share/vulkan/explicit_layer.d"))?;
    there(layers.join("VkLayer_khronos_validation.json"))?;
    let profiles = Path::new(sdk).join("share/vulkan/config/VK_LAYER_KHRONOS_profiles");

    // (Another share of the work may run beside this one.)
    let own = Own(root.join("target/validate").join(std::process::id().to_string()));
    fs::create_dir_all(&own.0).map_err(|e| format!("{}: {e}", own.0.display()))?;
    let watch = Watch { loader, layers, manifest: own.0.join("driver.json"), pipe: Pipe::new(own.0.join("said"))? };
    write(&watch.manifest, &manifest_of(&driver))?;
    let settings = own.0.join("settings.txt");
    write(&settings, &watch.settings())?;

    let mut built = Vec::new();
    for call in calls() {
        built.extend(ledger::built(root, &call)?);
    }
    let (files, devices) = chosen(built, choice)?;
    let (mut broken, mut tests, mut engines, mut messages) = (Vec::new(), 0, 0, 0);
    for file in &files {
        let (wrong, said) = one_file(file, &watch, &settings)?;
        let count: usize = said.messages.values().map(|(n, _)| n).sum();
        let verdict = if wrong.is_empty() { "ok    " } else { "WRONG " };
        println!("{verdict} {}: {} tests, {} engines, {count} messages", file.crate_root, said.tests, said.engines);
        (tests, engines, messages) = (tests + said.tests, engines + said.engines, messages + count);
        broken.extend(wrong);
    }
    if engines == 0 && !files.is_empty() {
        broken.push("nobody has watched: none of these tests has an engine, or the layer is not there".into());
    }
    if devices {
        broken.extend(on_small_devices(root, &profiles, &own.0, &watch)?);
    }
    if broken.is_empty() {
        let files = files.len();
        println!("validate: all right: {files} test files, {tests} tests, {engines} engines, {messages} messages, each expected");
        return Ok(());
    }
    Err(format!("validate: {}", broken.join("\nvalidate: ")))
}

/// What cargo is asked for: the tests of these crates, and in calls of their own those that are built apart, as in `ci`.
fn calls() -> Vec<Vec<&'static str>> {
    let all = PACKAGES.iter().flat_map(|package| ["-p", package]).collect();
    [vec![all], super::apart_tests().into()].concat()
}

/// Runs the tests of a file: all at once, or each by itself if something is expected of one of
/// them, so that it is known who said it.
fn one_file(file: &Binary, watch: &Watch, settings: &Path) -> Result<(Vec<String>, Said), String> {
    let start = |options: &[&str]| {
        let mut test = Command::new(&file.executable);
        test.args(options).current_dir(&file.package_dir).env("CARGO_MANIFEST_DIR", &file.package_dir);
        test.env_remove("ATLAS_LEDGER_UPDATE");
        test
    };
    let single = EXPECTED.iter().filter(|(f, test, ..)| *f == file.crate_root && *test != WHOLE_FILE);
    let theirs: Vec<&str> = single.map(|(_, test, ..)| *test).collect();
    if theirs.is_empty() {
        let (out, mut said) = watch.run(&mut start(&["--nocapture"]), LAYER, settings)?;
        said.tests = passed(&out);
        return Ok((judge(&file.crate_root, None, &said, &out), said));
    }
    let out = start(&["--list", "--format=terse"]).output().map_err(|e| format!("cannot start {}: {e}", file.crate_root))?;
    let list = String::from_utf8_lossy(&out.stdout);
    let tests: Vec<&str> = list.lines().filter_map(|line| line.strip_suffix(": test")).collect();
    let gone = theirs.iter().filter(|test| !tests.contains(test));
    let mut wrong: Vec<String> =
        gone.map(|test| format!("{}: there is no {test} of which something is expected", file.crate_root)).collect();
    let mut all = Said::default();
    for test in tests {
        let (out, said) = watch.run(&mut start(&["--nocapture", "--exact", test]), LAYER, settings)?;
        wrong.extend(judge(&file.crate_root, Some(test), &said, &out));
        (all.tests, all.engines) = (all.tests + passed(&out), all.engines + said.engines);
        for (name, (count, text)) in said.messages {
            all.messages.entry(name).or_insert((0, text)).0 += count;
        }
    }
    Ok((wrong, all))
}

/// How many tests passed, as they say themselves at the end.
fn passed(out: &Output) -> usize {
    let printed = String::from_utf8_lossy(&out.stdout);
    let count = |line: &str| line.strip_prefix("test result: ")?.split_once(". ")?.1.split_once(" passed;")?.0.parse::<usize>().ok();
    printed.lines().filter_map(count).sum()
}

/// The folder of one run, gone when it ends.
struct Own(PathBuf);

impl Drop for Own {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Where the layer writes to: a pipe with a name. So it is heard from the programs, too, that a test
/// starts by itself and whose output it keeps.
struct Pipe(PathBuf, File);

/// What this command writes into the pipe when nobody else does any more.
const END: &[u8] = b"\nvalidate: that was all\n";

impl Pipe {
    fn new(path: PathBuf) -> Result<Self, String> {
        let made = Command::new("mkfifo").arg(&path).status().map_err(|e| format!("cannot start mkfifo: {e}"))?;
        let why = |e: io::Error| format!("{}: {e}", path.display());
        // (Open at both ends: nobody has to wait for the other one, and it does not end in between.)
        let pipe = File::options().read(true).write(true).open(&path).map_err(why)?;
        if made.success() { Ok(Self(path, pipe)) } else { Err(format!("{}: is no pipe", path.display())) }
    }

    /// Runs a program: what it printed, and what came through the pipe meanwhile.
    /// (Two programs that write at a time do not get into each other's words up to 512 bytes. Few messages
    /// are longer, and the tests take turns.)
    fn listen(&self, program: &mut Command) -> Result<(Output, String), String> {
        let hear = || -> io::Result<String> {
            let (mut heard, mut some) = (Vec::new(), [0; 4096]);
            while !heard.ends_with(END) {
                let count = (&self.1).read(&mut some)?;
                heard.extend_from_slice(&some[..count]);
            }
            heard.truncate(heard.len() - END.len());
            Ok(String::from_utf8_lossy(&heard).into_owned())
        };
        let (out, heard) = thread::scope(|scope| {
            let heard = scope.spawn(hear);
            let out = program.output();
            (&self.1).write_all(END).expect("a pipe that is open");
            (out, heard.join().expect("a thread that does not panic"))
        });
        let out = out.map_err(|e| format!("cannot start {}: {e}", program.get_program().to_string_lossy()))?;
        Ok((out, heard.map_err(|e| format!("{}: {e}", self.0.display()))?))
    }
}

const LAYER: &str = "VK_LAYER_KHRONOS_validation";

/// What stands between a program and the driver.
struct Watch {
    loader: PathBuf,
    layers: PathBuf,
    manifest: PathBuf,
    pipe: Pipe,
}

impl Watch {
    fn settings(&self) -> String {
        format!("{SETTINGS}khronos_validation.log_filename = {}\n", self.pipe.0.display())
    }

    /// Runs a program with these layers below it.
    fn run(&self, program: &mut Command, layers: &str, settings: &Path) -> Result<(Output, Said), String> {
        program.env("ATLAS_VK_LIB", &self.loader).env("VK_DRIVER_FILES", &self.manifest).env("VK_LAYER_PATH", &self.layers);
        program.env("VK_INSTANCE_LAYERS", layers).env("VK_LAYER_SETTINGS_PATH", settings);
        let (out, heard) = self.pipe.listen(program)?;
        Ok((out, said(&heard)))
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Draws the same with all that the driver has and with what each of the devices has at least.
/// All pictures have to be the same, byte for byte, with nothing said about any. Two things show that
/// the devices are there: one picture is larger than they take, and is refused, and one is drawn on a
/// device that has nothing but what its profile names, which is no format with a stencil for most.
fn on_small_devices(root: &Path, profiles: &Path, own: &Path, watch: &Watch) -> Result<Vec<String>, String> {
    let status = super::cargo(root).args(["build", "-q", "--release", "-p", "atlas_app"]).status();
    if !status.map_err(|e| format!("cannot start cargo: {e}"))?.success() {
        return Err("validate: the program does not build".into());
    }
    let program = root.join("target/release").join(format!("atlas{}", std::env::consts::EXE_SUFFIX));
    let (all_of_it, played) = (own.join("settings.txt"), own.join("devices"));
    fs::create_dir_all(&played).map_err(|e| format!("{}: {e}", played.display()))?;
    // The picture, or what is wrong. (No file holds a frame in light. So there is no picture of that one, and
    // what counts is that it is drawn, and what is said about it.)
    let draw = |layers: &str, settings: &Path, options: &str| -> Result<Result<Vec<u8>, String>, String> {
        let picture = own.join("picture.png");
        let _ = fs::remove_file(&picture);
        let mut atlas = Command::new(&program);
        atlas.current_dir(root).args(options.split_whitespace());
        let in_light = options.ends_with(IN_LIGHT);
        if in_light {
            // (Somebody has to want something of the program. It does not draw for nobody.)
            atlas.arg("--measure");
        } else {
            atlas.arg("--out").arg(&picture);
        }
        let (out, said) = watch.run(&mut atlas, layers, settings)?;
        // (The layer that plays the device has its own words, and writes where the program does.)
        let printed = String::from_utf8_lossy(&out.stdout);
        let messages = said.messages.into_keys().chain(printed.lines().filter(|l| l.contains("PROFILES ERROR")).map(String::from));
        let messages: Vec<String> = messages.collect();
        let complaint = String::from_utf8_lossy(&out.stderr);
        Ok(match fs::read(&picture) {
            _ if !messages.is_empty() => Err(messages.join(", ")),
            _ if !out.status.success() => Err(complaint.lines().next().unwrap_or("it ends without a word").to_string()),
            _ if said.engines == 0 => Err("nobody has watched".into()),
            Ok(picture) => Ok(picture),
            Err(_) if in_light => Ok(Vec::new()),
            Err(e) => Err(format!("no picture: {e}")),
        })
    };
    const TOO_LARGE: &str = "--size 4097x16";
    let sights: Vec<String> = PLACES.iter().flat_map(|p| OUTPUTS.map(|o| format!("--size 640x360 --tier 2 {p} --output {o}"))).collect();
    let mut whole = Vec::new();
    for sight in sights.iter().map(String::as_str).chain([TOO_LARGE]) {
        whole.push(draw(LAYER, &all_of_it, sight)?.map_err(|why| format!("validate: {sight}: {why}"))?);
    }
    let mut wrong = Vec::new();
    for (file, profile, has_a_stencil) in DEVICES {
        let text = fs::read_to_string(profiles.join(file)).map_err(|e| format!("{}: {e}", profiles.join(file).display()))?;
        let settings = own.join(format!("{profile}.txt"));
        write(&settings, &(watch.settings() + &settings_of(&played, profile)))?;
        let before = wrong.len();
        let layers = format!("{LAYER}:VK_LAYER_KHRONOS_profiles");
        write(&played.join(file), &text)?;
        match draw(&layers, &settings, &sights[0])? {
            Ok(here) if (here == whole[0]) == has_a_stencil => {}
            Ok(_) => wrong.push(format!("{profile}: land without a stencil, or none with one: are formats taken away?")),
            Err(why) => wrong.push(format!("{profile}: {}: {why}", sights[0])),
        }
        let text = with_a_stencil(&text, profile).ok_or_else(|| format!("{file}: no {profile} as this command knows it"))?;
        write(&played.join(file), &text)?;
        for (sight, picture) in sights.iter().zip(&whole) {
            match draw(&layers, &settings, sight)? {
                Ok(here) if here == *picture => {}
                Ok(_) => wrong.push(format!("{profile}: {sight}: not the picture that the driver gives")),
                Err(why) => wrong.push(format!("{profile}: {sight}: {why}")),
            }
        }
        if draw(&layers, &settings, TOO_LARGE)?.is_ok() {
            wrong.push(format!("{profile}: {TOO_LARGE} was drawn: is the device there?"));
        }
        println!("{} {profile}: {} pictures", if wrong.len() == before { "ok    " } else { "WRONG " }, sights.len());
    }
    Ok(wrong)
}

/// The profile with a format in it that has a stencil.
fn with_a_stencil(text: &str, profile: &str) -> Option<String> {
    let (all, list) = ("\"capabilities\": {", "\"capabilities\": [");
    let text = text.find(all).map(|_| text.replacen(all, &format!("{all} {STENCIL}"), 1))?;
    let its_own = text.find(&format!("\"{profile}\": {{"))?;
    let at = its_own + text[its_own..].find(list)? + list.len();
    Some(format!("{} \"atlas_stencil\",{}", &text[..at], &text[at..]))
}

/// The settings of the layer that plays a device.
fn settings_of(profiles: &Path, profile: &str) -> String {
    let parts = ["API_VERSION", "FEATURES", "PROPERTIES", "EXTENSIONS", "FORMATS", "QUEUE_FAMILY_PROPERTIES"];
    format!(
        "khronos_profiles.profile_emulation = true\n\
         khronos_profiles.profile_dirs = {}\n\
         khronos_profiles.profile_name = {profile}\n\
         khronos_profiles.simulate_capabilities = {}\n\
         khronos_profiles.default_format_values = DEFAULT_FORMAT_VALUES_UNSUPPORTED\n\
         khronos_profiles.debug_reports = DEBUG_REPORT_ERROR_BIT\n",
        profiles.display(),
        parts.map(|p| format!("SIMULATE_{p}_BIT")).join(",")
    )
}

/// How the loader learns of a driver.
fn manifest_of(driver: &Path) -> String {
    let path = driver.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    format!("{{\"file_format_version\": \"1.0.0\", \"ICD\": {{\"library_path\": \"{path}\", \"api_version\": \"1.1.0\"}}}}\n")
}

/// Those with one of the parts of names, and of these every Nth from the Kth on; and whether the
/// small devices are wanted, which are the work of the first share.
fn chosen(files: Vec<Binary>, choice: &[&str]) -> Result<(Vec<Binary>, bool), String> {
    let (mut names, mut share) = (Vec::new(), (1, 1));
    for option in choice {
        match option.split_once('/').map(|(k, n)| (k.parse::<usize>(), n.parse::<usize>())) {
            Some((Ok(k), Ok(n))) if (1..=n).contains(&k) => share = (k, n),
            Some((Ok(_), Ok(_))) => return Err(format!("{option} is no share of the work, like 2/4")),
            // (A slash may be a part of a name.)
            _ => names.extend(option.split(',')),
        }
    }
    let mut files: Vec<Binary> = files.into_iter().filter(|f| LEFT_OUT.iter().all(|(file, _)| f.crate_root != *file)).collect();
    // (Cargo names them as they get ready. Runs side by side have to agree about whose they are.)
    files.sort_by(|one, other| one.crate_root.cmp(&other.crate_root));
    if let Some(nobody) = names.iter().find(|n| **n != "devices" && !files.iter().any(|f| f.crate_root.contains(**n))) {
        return Err(format!("validate: no test file is called {nobody}"));
    }
    let kept = files.into_iter().filter(|f| names.is_empty() || names.iter().any(|n| f.crate_root.contains(n)));
    let kept: Vec<Binary> = kept.enumerate().filter(|(i, _)| i % share.1 == share.0 - 1).map(|(_, f)| f).collect();
    let devices = share.0 == 1 && (names.is_empty() || names.contains(&"devices"));
    Ok((kept, devices))
}

/// What the layer wrote. A message begins with its kind and its name, and goes on until an empty
/// line, or until another one begins: two programs may write at a time.
fn said(heard: &str) -> Said {
    fn begins(line: &str) -> Option<(&str, &str)> {
        let (kind, rest) = line[line.find("Validation ")?..].split_once(": [ ")?;
        Some((kind, rest.split_once(" ]")?.0))
    }
    let mut said = Said::default();
    let mut lines = heard.lines().peekable();
    while let Some(line) = lines.next() {
        let Some((kind, name)) = begins(line) else { continue };
        let mut text = Vec::new();
        while let Some(more) = lines.next_if(|line| !line.trim().is_empty() && begins(line).is_none()) {
            text.push(more);
        }
        let watched = name == WATCHED && PARTS.iter().all(|part| text.iter().any(|line| line.contains(part)));
        if watched {
            said.engines += 1;
        } else if name == WATCHED || kind != "Validation Information" {
            said.messages.entry(name.to_string()).or_insert((0, text.join("\n    "))).0 += 1;
        }
    }
    said
}

/// Everything that is not as it has to be, about all tests of a file or one that ran alone.
fn judge(file: &str, test: Option<&str>, said: &Said, out: &Output) -> Vec<String> {
    let place = test.map_or(file.to_string(), |test| format!("{file}::{test}"));
    let expected: Vec<_> = EXPECTED.iter().filter(|(f, t, ..)| *f == file && *t == test.unwrap_or(WHOLE_FILE)).collect();
    let mut wrong = Vec::new();
    for (name, (count, text)) in said.messages.iter().filter(|(name, _)| expected.iter().all(|(_, _, message, _)| message != name)) {
        wrong.push(format!("{place}: {name}, {count} times:\n    {text}"));
    }
    for (_, _, message, why) in expected.iter().filter(|(_, _, message, _)| !said.messages.contains_key(*message)) {
        wrong.push(format!("{place}: {message} did not come ({why}): is the layer there?"));
    }
    if !out.status.success() {
        let printed = String::from_utf8_lossy(&out.stdout);
        let failed = printed.lines().filter_map(libtest::line).filter(|(_, outcome)| *outcome == Outcome::Failed);
        let failed: Vec<&str> = failed.map(|(name, _)| name).collect();
        let who = if failed.is_empty() { "before its end".into() } else { failed.join(", ") };
        wrong.push(format!("{place}: failed: {who}\n{}", String::from_utf8_lossy(&out.stderr)));
    }
    wrong
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Binary {
        Binary { crate_root: name.into(), package_dir: PathBuf::new(), executable: PathBuf::new() }
    }

    /// How a program ended that a shell can be.
    fn ended(script: &str) -> Output {
        Command::new("sh").args(["-c", script]).output().expect("a shell")
    }

    const HEARD: &str = "\
Validation Information: [ CURRENT-VALIDATION-ENABLED ] | MessageID = 0x3
vkCreateInstance(): Current Validation Enabled:
  - Core Checks
  - Synchronization
  - Stateless Parameter
  - Object lifetime
  - Thread Safety

Validation Error: [ VUID-vkCmdDraw-None-1 ] | MessageID = 0x1
vkCmdDraw(): something is missing.
The Vulkan spec states: it must be there

Validation Information: [ Something-Else ] | MessageID = 0x4
that nobody has asked for

Validation Warning: [ WARNING-Setting ] | MessageID = 0x2
vkCreateDevice(): so so.
Objects: 1 Validation Error: [ VUID-vkCmdDraw-None-1 ] | MessageID = 0x1
vkCmdDraw(): once more, from a program that did not wait for the one before.

";

    #[test]
    fn what_the_validation_layer_says_is_found_and_judged() {
        let found = said(HEARD);
        assert_eq!(found.engines, 1);
        let draw = (2, "vkCmdDraw(): something is missing.\n    The Vulkan spec states: it must be there".to_string());
        let device = (1, "vkCreateDevice(): so so.".to_string());
        assert_eq!(found.messages, [("VUID-vkCmdDraw-None-1".to_string(), draw), ("WARNING-Setting".to_string(), device)].into());
        // Who is watched by a part of the layer only is not watched.
        for part in PARTS {
            let less = said(&HEARD.replace(&format!("  - {part}\n"), ""));
            assert!(less.engines == 0 && less.messages.len() == 3 && less.messages.contains_key(WATCHED), "{part}: {less:?}");
        }

        let (well, badly) = (ended("exit 0"), ended("echo 'test e2e_two ... ok'; echo 'test e2e_three ... FAILED'; exit 101"));
        let end = |word: &str, passed: u32| format!("echo; echo 'test result: {word}. {passed} passed; 1 failed; 0 ignored; 0 measured'");
        assert_eq!([&well, &ended(&end("ok", 12)), &ended(&end("FAILED", 7))].map(passed), [0, 12, 7]);
        let (place, quiet) = ("tests/e2e/tests/look.rs", Said::default());
        // Two kinds of messages that nobody expected, and a failed test.
        let wrong = judge(place, None, &found, &badly);
        assert!(wrong.len() == 3 && wrong[2].contains("look.rs: failed: e2e_three\n"), "{wrong:?}");
        // A file about which nothing is expected and nothing is said is fine, unless it broke off.
        assert_eq!(judge(place, None, &quiet, &well), Vec::<String>::new());
        assert_eq!(judge(place, None, &quiet, &ended("kill -9 $$")), ["tests/e2e/tests/look.rs: failed: before its end\n"]);

        // What is expected of a test has to come, each of it, and from no other test.
        let place = "tests/e2e/tests/commands.rs";
        let test = "e2e_a_surface_gets_the_colour_space_it_was_chosen_for";
        let its: Vec<&str> = EXPECTED.iter().filter(|(f, t, ..)| (*f, *t) == (place, test)).map(|(_, _, message, _)| *message).collect();
        let quiet_but = |names: &[&str]| Said {
            messages: names.iter().map(|name| (name.to_string(), (1, String::new()))).collect(),
            ..Said::default()
        };
        let some = |n: usize| quiet_but(&its[..n]);
        assert_eq!(its.len(), 2);
        assert_eq!(judge(place, Some(test), &some(2), &well), Vec::<String>::new());
        assert_eq!(judge(place, Some(test), &some(1), &well).len(), 1);
        for (file, test) in
            [(place, Some("e2e_vsync_decides_how_images_are_shown")), (place, None), ("tests/e2e/tests/look.rs", Some(test))]
        {
            assert_eq!(judge(file, test, &some(2), &well).len(), 2, "{file} {test:?}");
        }
        // Nor does one message excuse another one that is much like it.
        for (file, test, message, _) in EXPECTED {
            let other = quiet_but(&[&format!("{}-OTHER", message.rsplit_once('-').expect("a name of parts").0)]);
            assert!(judge(file, Some(test), &other, &well).iter().any(|wrong| wrong.contains("-OTHER, 1 times")), "{message}");
        }
    }

    /// Of a file whose tests all say the same it is expected once, from whichever of them, and nothing else
    /// is. Its tests are looked at together, so there is no other file of which that is expected.
    #[test]
    fn what_a_whole_file_says_is_expected_of_it() {
        let whole: Vec<_> = EXPECTED.iter().filter(|(_, test, ..)| *test == WHOLE_FILE).collect();
        assert!(!whole.is_empty());
        for (file, _, message, _) in whole {
            assert_eq!(EXPECTED.iter().filter(|(f, ..)| f == file).count(), 1, "{file}");
            let says = |names: &[&str]| Said {
                messages: names.iter().map(|name| (name.to_string(), (3, String::new()))).collect(),
                ..Said::default()
            };
            let well = ended("exit 0");
            assert_eq!(judge(file, None, &says(&[message]), &well), Vec::<String>::new());
            assert!(judge(file, None, &says(&[]), &well)[0].contains("did not come"));
            assert_eq!(judge(file, None, &says(&[message, "VUID-vkCmdDraw-None-1"]), &well).len(), 1);
            assert_eq!(judge("tests/e2e/tests/look.rs", None, &says(&[message]), &well).len(), 1);
        }
    }

    /// Whoever tells the engine of a format that the driver's surface has not is on the list. The layer says so
    /// each time, rightly, and else the next one to run it would have to find out whether something is wrong.
    #[test]
    fn whoever_plays_another_format_is_expected_to_be_heard() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the workspace");
        let mut players = 0;
        for folder in PACKAGES.map(|name| if name == "e2e" { "tests/e2e/tests".into() } else { format!("crates/{name}/tests") }) {
            for entry in fs::read_dir(root.join(&folder)).into_iter().flatten() {
                let path = entry.expect("an entry").path();
                let Some(name) = path.file_name().and_then(|name| name.to_str()).filter(|name| name.ends_with(".rs")) else { continue };
                let (file, text) = (format!("{folder}/{name}"), fs::read_to_string(&path).expect("a file"));
                for test in text.split("#[test]\n").skip(1) {
                    if ["Report::SurfaceFormats(", "moves_to_another_format("].iter().all(|word| !test.contains(word)) {
                        continue;
                    }
                    players += 1;
                    let (_, name) = test.split_once("fn ").expect("a function");
                    let name = name.split('(').next().unwrap_or_default();
                    let its = |(f, t, message, _): &&(&str, &str, &str, &str)| {
                        *f == file && [name, WHOLE_FILE].contains(t) && *message == OTHER_FORMAT
                    };
                    assert!(EXPECTED.iter().any(|expected| its(&expected)), "{file}::{name} is not on the list");
                }
            }
        }
        assert!(players > 12, "only {players} are found");
    }

    /// Whatever crate has a test that waits for its turn on the GPU is one of those that are looked at.
    #[test]
    fn every_test_that_draws_is_looked_at() {
        fn draws(at: &Path) -> bool {
            let inside = || fs::read_dir(at).into_iter().flatten().map(|entry| entry.expect("an entry").path());
            let here = at.extension().is_some_and(|e| e == "rs") && fs::read_to_string(at).expect("a file").contains("gpu_lock()");
            here || at.is_dir() && inside().any(|path| draws(&path))
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the workspace");
        let crates = fs::read_dir(root.join("crates")).expect("the crates").map(|entry| entry.expect("an entry").path());
        let all = crates.chain(["assembler", "tests/e2e"].map(|folder| root.join(folder)));
        let drawing = all.filter(|folder| draws(&folder.join("tests")) || draws(&folder.join("src")));
        let names: Vec<String> = drawing.map(|folder| folder.file_name().expect("a name").to_string_lossy().into_owned()).collect();
        assert!(names.len() > 1 && names.iter().all(|name| PACKAGES.contains(&name.as_str())), "{names:?}");
    }

    /// Cargo leaves out a test file that asks for a feature which nobody has switched on, and says nothing.
    #[test]
    fn no_test_file_is_left_out_for_its_features() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the workspace");
        let mut asking = 0;
        for package in PACKAGES {
            let folder = if package == "e2e" { "tests/e2e".into() } else { format!("crates/{package}") };
            let manifest = fs::read_to_string(root.join(folder).join("Cargo.toml")).expect("a manifest");
            for test in manifest.split("[[test]]").skip(1) {
                let value = |key: &str| {
                    let line = test.lines().take_while(|line| !line.starts_with('[')).find(|line| line.split(' ').next() == Some(key))?;
                    Some(line.split_once('=')?.1.replace(['"', '[', ']', ' '], ""))
                };
                let (name, Some(features)) = (value("name").expect("a name"), value("required-features")) else { continue };
                asking += 1;
                let named = |words: &[&str]| {
                    let begins = |word: &&str| word.strip_suffix('*').is_some_and(|begin| name.starts_with(begin));
                    words.windows(2).any(|two| two[0] == "--test" && (two[1] == name || begins(&two[1])))
                };
                let on = |words: &[&str], feature: &str| words.iter().flat_map(|word| word.split(',')).any(|word| word == feature);
                let built = calls().iter().any(|words| {
                    let all = features.split(',').all(|feature| on(words, &format!("{package}/{feature}")));
                    all && words.windows(2).any(|two| two == ["-p", package]) && named(words)
                });
                assert!(built, "{name} of {package} needs {features}");
            }
        }
        assert!(asking > 1, "{asking}");
    }

    /// The programs that a test starts write to the same pipe, whatever becomes of what they print.
    #[test]
    fn whatever_is_said_to_the_pipe_is_heard() {
        let own = Own(std::env::temp_dir().join(format!("atlas-validate-{}", std::process::id())));
        fs::create_dir_all(&own.0).expect("a folder");
        let pipe = Pipe::new(own.0.join("said")).expect("a pipe");
        let shell = |script: &str| {
            let mut shell = Command::new("sh");
            shell.args(["-c", script]).env("SAID", &pipe.0);
            shell
        };
        // Two at a time, far more than a pipe holds, from programs whose output nobody sees.
        let much = "for i in 1 2 3 4 5 6 7 8 9; do sh -c 'head -c 20000 /dev/zero | tr \"\\0\" x > \"$SAID\"' > /dev/null & done; wait; echo printed";
        let (out, heard) = pipe.listen(&mut shell(much)).expect("a shell");
        assert_eq!((String::from_utf8_lossy(&out.stdout).trim(), heard.len()), ("printed", 180_000));
        assert!(heard.bytes().all(|byte| byte == b'x'));
        // One that is not there leaves nothing behind for the next one.
        assert!(pipe.listen(&mut Command::new(own.0.join("nobody"))).unwrap_err().contains("cannot start"));
        assert_eq!(pipe.listen(&mut shell("echo once > \"$SAID\"")).expect("a shell").1, "once\n");
        assert_eq!(pipe.listen(&mut shell("exit 3")).expect("a shell").1, "");
        let folder = own.0.clone();
        drop((pipe, own));
        assert!(!folder.exists());
    }

    #[test]
    fn test_files_to_validate_are_chosen_by_name_and_share() {
        let all = || -> Vec<Binary> {
            ["a/tests/land.rs", "a/tests/lines.rs", LEFT_OUT[0].0, "b/src/lib.rs", "b/tests/land.rs"].map(file).into()
        };
        let names_out_of = |files: Vec<Binary>, choice: &[&str]| -> Vec<String> {
            let (files, devices) = chosen(files, choice).expect("some");
            files.into_iter().map(|f| f.crate_root).chain(devices.then(|| "devices".to_string())).collect()
        };
        let names = |choice: &[&str]| names_out_of(all(), choice);
        assert_eq!(names(&[]), ["a/tests/land.rs", "a/tests/lines.rs", "b/src/lib.rs", "b/tests/land.rs", "devices"]);
        assert_eq!(names(&["land"]), ["a/tests/land.rs", "b/tests/land.rs"]);
        assert_eq!(names(&["b/tests/land"]), ["b/tests/land.rs"]);
        assert_eq!(names(&["lines,lib"]), ["a/tests/lines.rs", "b/src/lib.rs"]);
        assert_eq!(names(&["devices"]), ["devices"]);
        let shares = [names(&["1/3"]), names(&["2/3"]), names(&["3/3"])].concat();
        assert_eq!(shares, ["a/tests/land.rs", "b/tests/land.rs", "devices", "a/tests/lines.rs", "b/src/lib.rs"]);
        // Cargo names the files in another order each time, and still each has its share, and nobody has two.
        let turned = |by: usize, choice: &str| {
            let mut files = all();
            files.rotate_left(by);
            names_out_of(files, &[choice])
        };
        assert_eq!([turned(3, "1/3"), turned(1, "2/3"), turned(4, "3/3")].concat(), shares);
        assert_eq!(names(&["land", "2/2"]), ["b/tests/land.rs"]);
        for wrong in ["0/2", "3/2", "x/2", "nothing_like_it", "land,nothing_like_it", "timing"] {
            assert!(chosen(all(), &[wrong]).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_small_device_gets_the_stencil_that_vulkan_promises() {
        let profile = |lists: [&str; 2]| {
            format!(
                "{{\"capabilities\": {{ \"least\": {{}} }}, \"profiles\": {{ \
                 \"P_1\": {{ \"capabilities\": [{}] }}, \"P_2\": {{ \"capabilities\": [{}] }} }} }}",
                lists[0], lists[1]
            )
        };
        let before = profile(["\"least\"", "\"least\""]);
        let after = with_a_stencil(&before, "P_2").expect("known");
        // The list of that one profile names it, and it is there: once each.
        let listed = profile(["\"least\"", " \"atlas_stencil\",\"least\""]);
        assert_eq!(after, listed.replacen("{ \"least\"", &format!("{{ {STENCIL} \"least\""), 1));
        assert_eq!(with_a_stencil(&before, "P_3"), None);
        assert_eq!(with_a_stencil("{}", "P_1"), None);
    }

    /// What the two layers are told, word for word: nothing of what they can do is left out by mistake, for
    /// a run would be as quiet as one with nothing to say.
    #[test]
    fn the_layers_are_told_to_look_at_everything() {
        for (setting, what) in [
            ("debug_action", "VK_DBG_LAYER_ACTION_LOG_MSG"),
            ("report_flags", "error,warn,info"),
            ("validate_sync", "true"),
            ("syncval_shader_accesses_heuristic", "true"),
        ] {
            assert!(SETTINGS.lines().any(|line| line == format!("khronos_validation.{setting} = {what}")), "{setting}");
        }
        assert_eq!(SETTINGS.lines().count(), 4);
        // All that the other one can take away.
        let played = settings_of(Path::new("/a folder"), "SMALL");
        let all = ["API_VERSION", "FEATURES", "PROPERTIES", "EXTENSIONS", "FORMATS", "QUEUE_FAMILY_PROPERTIES"];
        let bits: Vec<String> = all.map(|part| format!("SIMULATE_{part}_BIT")).into();
        for (setting, what) in [
            ("profile_emulation", "true"),
            ("profile_dirs", "/a folder"),
            ("profile_name", "SMALL"),
            ("simulate_capabilities", &bits.join(",")),
            ("default_format_values", "DEFAULT_FORMAT_VALUES_UNSUPPORTED"),
            ("debug_reports", "DEBUG_REPORT_ERROR_BIT"),
        ] {
            assert!(played.lines().any(|line| line == format!("khronos_profiles.{setting} = {what}")), "{setting}");
        }
        assert_eq!(played.lines().count(), 6);
    }

    #[test]
    fn a_driver_is_named_to_the_loader_as_json() {
        let text = manifest_of(Path::new("/a folder/with \"quotes\"/and\\this/lib.so"));
        assert_eq!(
            text,
            "{\"file_format_version\": \"1.0.0\", \"ICD\": {\"library_path\": \"/a folder/with \\\"quotes\\\"/and\\\\this/lib.so\", \
             \"api_version\": \"1.1.0\"}}\n"
        );
    }
}
