//! The application bundle: made by the developer tool, run as it would ship.

#![forbid(unsafe_code)]

use e2e::land::shipped_files;
use e2e::lines::shipped_line_files;
use e2e::names::shipped_name_files;
use e2e::shim::{Shim, build};
use e2e::sky::shipped_star_file;
use e2e::source::{artefacts, root};
use e2e::{gpu_lock, vulkan_library};
use std::process::{Command, Output};

const PICTURE: [&str; 8] = ["--size", "160x120", "--time", "1700045000", "--alt", "9000000", "--measure", "--out"];

/// How it ended, and what it said: one that a signal ends says nothing.
fn text(run: &Output) -> String {
    format!("{}\n{}{}", run.status, String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr))
}

/// `xtask`: the one that runs the tests, if it says where it is, or else the one that cargo makes. (Not cargo's in any
/// case: this file runs twice at the same time, and cargo puts the program in its place anew every time. A Mac that
/// finds no file while it checks a program that begins ends it, without a word.)
fn developer_tool() -> Command {
    let by_cargo = || {
        let mut cargo = Command::new("cargo");
        cargo.args(["run", "-q", "-p", "xtask", "--"]);
        cargo
    };
    let mut tool = std::env::var_os("ATLAS_XTASK").map_or_else(by_cargo, Command::new);
    tool.current_dir(root()).env("CARGO_MANIFEST_DIR", root().join("xtask"));
    tool
}

#[test]
fn e2e_a_bundle_runs_on_its_own_driver_and_no_other() {
    let _gpu = gpu_lock();
    let real = vulkan_library().expect("a driver named by ATLAS_VK_LIB or found by the tests");
    let dir = artefacts("bundle");
    // The driver that ships is played by a stand-in of the newest kind.
    let driver = build(Shim::Driver7, &real);
    let bundle = || {
        let mut tool = developer_tool();
        tool.args(["bundle", "--program"]).arg(e2e::program(env!("CARGO_BIN_EXE_atlas")));
        tool.arg("--driver").arg(&driver).arg("--out").arg(&dir).output().expect("start the developer tool")
    };
    let made = bundle();
    if !cfg!(target_os = "macos") {
        assert!(!made.status.success() && text(&made).contains("application bundles are made on a Mac"), "{}", text(&made));
        return;
    }
    assert!(made.status.success(), "{}", text(&made));
    let app = dir.join("Atlas.app");
    let program = app.join("Contents/MacOS/atlas");
    let verified = Command::new("codesign").args(["--verify", "--deep", "--strict"]).arg(&app).output().expect("codesign");
    assert!(verified.status.success(), "{}", text(&verified));

    // The bundled program needs nothing from outside and lets nothing in:
    // here the environment names a library that does not exist.
    let (bundled, plain) = (dir.join("bundled.png"), dir.join("plain.png"));
    let run = Command::new(&program).args(PICTURE).arg(&bundled).env("ATLAS_VK_LIB", "/no/such/library").output().expect("start");
    assert!(run.status.success(), "{}", text(&run));
    assert!(text(&run).contains("the driver itself (interface version 7)"), "{}", text(&run));
    let all = "land on, lakes on, ice on, rivers on, borders on, names on, moon on, planets on, stars on, relief on";
    assert!(text(&run).contains(all), "{}", text(&run));
    // (Until there were lakes and ice the land was all that shipped, and all that was named here.
    // Then came rivers and borders, then names, then stars, and then light and shadow on the ground.)
    let mut same = Command::new(e2e::program(env!("CARGO_BIN_EXE_atlas")));
    same.args(PICTURE).arg(&plain).env("ATLAS_VK_LIB", &real);
    let others = [shipped_star_file(), root().join("assets/ground.heights")];
    let files = shipped_files().into_iter().chain(shipped_line_files()).chain(shipped_name_files()).chain(others);
    let options = ["--land", "--lakes", "--ice", "--rivers", "--borders", "--names", "--letters", "--stars", "--heights"];
    for (option, file) in options.iter().zip(files) {
        same.arg(option).arg(file);
    }
    let run = same.output().expect("start");
    assert!(run.status.success() && text(&run).contains(all), "{}", text(&run));
    assert!(std::fs::read(&bundled).unwrap() == std::fs::read(&plain).unwrap(), "the bundle draws another picture");

    let run = Command::new(&program).args(["--vulkan", &real]).output().expect("start");
    assert!(!run.status.success() && text(&run).contains("uses its own driver only"), "{}", text(&run));

    // The letters are somebody's work, and go nowhere without saying whose, and what that person allows.
    let licence = std::fs::read_to_string(app.join("Contents/Resources/open_sans.txt")).expect("the licence of the letters");
    assert!(licence.contains("Copyright 2020 The Open Sans Project Authors") && licence.contains("SIL OPEN FONT LICENSE Version 1.1"));
    // So are the stars, whose licence is that of the program, or a later one.
    let whose = std::fs::read_to_string(app.join("Contents/Resources/stars.txt")).expect("whose the stars are");
    assert!(whose.contains("Sky Map (Stardroid)") && whose.contains("GNU General Public License, version 3"), "{whose}");
    assert!(whose.contains("Copyright (c) 2026 Penterakt LLC") && whose.contains("GPL-3.0-or-later"), "{whose}");

    // Without its land it draws the globe alone, and does not take what lies
    // next to it, or where a repository would have it.
    let land = app.join("Contents/Resources/land.mosaic");
    std::fs::create_dir_all(app.join("assets")).expect("a folder");
    std::fs::copy(&land, app.join("assets/land.mosaic")).expect("a copy of the land");
    std::fs::rename(&land, app.join("Contents/MacOS/land.mosaic")).expect("put the land elsewhere");
    let run = Command::new(&program).args(PICTURE).arg(&bundled).output().expect("start");
    assert!(run.status.success() && text(&run).contains("land off") && text(&run).contains("no land: "), "{}", text(&run));

    // Without its driver it does not go looking for one, not even for the
    // working one the environment names.
    std::fs::remove_file(app.join("Contents/Frameworks/libvulkan_driver.dylib")).expect("take the driver out");
    let run = Command::new(&program).args(PICTURE).arg(&bundled).env("ATLAS_VK_LIB", &real).output().expect("start");
    assert!(!run.status.success() && text(&run).contains("no Vulkan library found"), "{}", text(&run));

    // The tool replaces its own bundle, but nothing that merely has the name.
    std::fs::write(app.join("Contents/Info.plist"), "somebody else's").expect("write");
    let again = bundle();
    assert!(!again.status.success() && text(&again).contains("was not made by this command"), "{}", text(&again));
    std::fs::remove_dir_all(&app).expect("clean up");
}

/// What unwinds a program comes with the standard library, or by it. A Mac's system has it too, so that nobody
/// would miss it there, but on Linux and Android a program that asks for it cannot be linked.
#[test]
fn e2e_what_ships_has_nobody_to_unwind_it() {
    let program = std::fs::read(e2e::program(env!("CARGO_BIN_EXE_atlas"))).expect("the program");
    let name = b"_Unwind_"; // so begin the names of all that it might ask for
    let ships = std::env::var_os("ATLAS_PROGRAMS").is_some();
    assert_eq!(program.windows(name.len()).any(|at| at == name), !ships);
}
