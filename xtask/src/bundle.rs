//! `bundle`: puts the program and a Vulkan driver into an application bundle.
//!
//! ```text
//! Atlas.app/Contents/
//!   Info.plist
//!   MacOS/atlas
//!   Frameworks/libvulkan_driver.dylib   opened directly, without a loader
//!   Resources/land.mosaic               the land of the Earth,
//!   Resources/lakes.mosaic, ice.mosaic  and what is on it
//!   Resources/rivers.strokes, borders.strokes
//!   Resources/ground.heights            how high it is, for light and shadow on it,
//!   Resources/places.names              the names of countries and towns,
//!   Resources/open_sans.letters, .txt   and the letters, with their licence
//!   Resources/stars.lights, .txt        the stars, and whose list they are from
//!   Resources/LICENSE, and a notice for the driver if one is given
//! ```
//!
//! A program inside a bundle opens the driver in its bundle and no other
//! (`atlas_vk::default_library_candidates`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

/// The maps that ship with the program, out of `assets/`, the letters of the names on them, and the stars.
/// What says whose these are goes wherever they go. (The package for phones has them too.)
pub fn maps() -> impl Iterator<Item = &'static str> {
    let ground = ["land.mosaic", "lakes.mosaic", "ice.mosaic", "rivers.strokes", "borders.strokes", "ground.heights"];
    ground.into_iter().chain(["places.names", "open_sans.letters", "open_sans.txt", "stars.lights", "stars.txt"])
}

const INFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Atlas</string>
  <key>CFBundleIdentifier</key><string>io.github.atlas-maps-app.atlas</string>
  <key>CFBundleExecutable</key><string>atlas</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>@VERSION@</string>
  <key>CFBundleVersion</key><string>@VERSION@</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.navigation</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#;

/// `bundle --driver FILE [--notice FILE] [--program FILE] [--out DIRECTORY]`
pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("application bundles are made on a Mac".into());
    }
    let (mut driver, mut notice, mut program, mut out) = (None, None, None, root.join("target"));
    for pair in options.chunks(2) {
        let [name, value] = pair else { return Err(format!("{} needs a value", pair[0])) };
        let path = PathBuf::from(value);
        match *name {
            "--driver" => driver = Some(path),
            "--notice" => notice = Some(path),
            "--program" => program = Some(path),
            "--out" => out = path,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let driver = driver.ok_or("--driver FILE is needed: the Vulkan driver to ship, for example libvulkan_kosmickrisp.dylib")?;
    let program = match program {
        Some(p) => p,
        None => {
            // (Into this folder, whatever the user has set for others.)
            run(super::cargo(root).args(["build", "--release", "-p", "atlas_app"]))?;
            root.join("target/release/atlas")
        }
    };
    let app = out.join("Atlas.app");
    let contents = app.join("Contents");
    if app.exists() {
        // Only ever something this command made: it has our identifier.
        let ours = fs::read_to_string(contents.join("Info.plist")).is_ok_and(|p| p.contains("io.github.atlas-maps-app.atlas"));
        if !ours {
            return Err(format!("{} exists and was not made by this command", app.display()));
        }
        fs::remove_dir_all(&app).map_err(|e| format!("{}: {e}", app.display()))?;
    }
    for dir in ["MacOS", "Frameworks", "Resources"] {
        fs::create_dir_all(contents.join(dir)).map_err(|e| format!("{dir}: {e}"))?;
    }
    let copy = |from: &Path, to: &str| {
        let to = contents.join(to);
        fs::copy(from, &to).map(|_| to).map_err(|e| format!("{}: {e}", from.display()))
    };
    let library = copy(&driver, "Frameworks/libvulkan_driver.dylib")?;
    copy(&program, "MacOS/atlas")?;
    for file in maps() {
        copy(&root.join("assets").join(file), &format!("Resources/{file}"))?;
    }
    copy(&root.join("LICENSE"), "Resources/LICENSE")?;
    if let Some(notice) = &notice {
        copy(notice, "Resources/VULKAN-DRIVER-LICENSE")?;
    }
    fs::write(contents.join("Info.plist"), INFO.replace("@VERSION@", env!("CARGO_PKG_VERSION"))).map_err(|e| format!("Info.plist: {e}"))?;
    // From the inside out, with no identity: enough to run on this machine.
    // Giving it to others takes a developer certificate and notarisation.
    for signed in [&library, &app] {
        run(Command::new("codesign").args(["--force", "--sign", "-"]).arg(signed))?;
    }
    println!("bundle: {}", app.display());
    Ok(())
}

fn run(command: &mut Command) -> Result<(), String> {
    let done = command.output().map_err(|e| format!("{:?}: {e}", command.get_program()))?;
    if done.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&done.stderr).trim().to_string()) }
}
