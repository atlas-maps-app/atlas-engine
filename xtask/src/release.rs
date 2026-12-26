//! `release`: what is published for others, made on the kind of machine that it is for.
//!
//! ```text
//! atlas-0.1.0-linux-x86_64.tar.gz
//!   atlas-0.1.0-linux-x86_64/
//!     atlas                             the program
//!     land.mosaic, ...                  the files that it draws from: all of `bundle::maps`
//!     LICENSE
//!     README.txt                        how to start it, and where its source is
//! atlas-0.1.0-android-arm64.apk         with `--phone`: the packages that `apk` makes, the one for everybody,
//! atlas-0.1.0-android-arm64-internet.apk   the same program with a switch in it (`apk --internet`),
//! atlas-0.1.0-android-arm64-debug.apk      and the one for whoever wants to know what goes wrong (`apk --debug`)
//! ```
//!
//! Before an archive gets its name it is unpacked in another place, by the system's own `tar`, and the program in
//! it has to draw the picture that it draws in the repository, where every file is. That has to be a picture, too, of
//! [`VIEW`] and in many colours. So a file that is missing or damaged, or a program that does not start by itself or
//! draws nothing, is noticed here and not by whoever fetched it.
//!
//! `.github/workflows/release.yml` runs this on GitHub's machines (`docs/RELEASES.md`).

use crate::bundle::maps;
use crate::{apk, cargo};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const README: &str = "\
Atlas @VERSION@, a map engine around an exact globe

  ./atlas --out globe.png --measure --time 1700045000     a picture of Africa by day, and what it cost
  ./atlas --help                                          everything else
@WINDOW@
It needs a driver for Vulkan 1.1. Where the system has none, or to use another one, name its library.
@DRIVER@

This is an early version. Its tests use a driver that draws on the processor. Of real graphics chips we know of two
that have run it, both in phones and in an older version. What it does on yours is worth a report.

@SENDS@ Without --time it is now, and a picture of a place where it is night
is black.

The source, what is known to be wrong with every part, and where the data comes from:
https://github.com/atlas-maps-app/atlas-engine/tree/v@VERSION@

Copyright (C) 2026 the Atlas engine authors. GNU General Public License, version 3: LICENSE. The letters are under
the SIL Open Font License (open_sans.txt), and stars.txt says whose list the stars are from.
";

/// What differs between the systems: a window, where a driver is, and whether there is a connection.
const MAC: [&str; 3] = [
    "  ./atlas --window                                        fly around in it; the keys are printed\n",
    "A browser made of Chromium has one that draws on the processor. This takes the first that it finds:

  export ATLAS_VK_LIB=\"$(ls /Applications/*.app/Contents/Frameworks/*.framework/Versions/Current/Libraries/libvk_swiftshader.dylib | head -1)\"

KosmicKrisp (libvulkan_kosmickrisp.dylib) would draw on the graphics chip. As far as we know it has drawn nothing
with this program yet.

Apple has not checked this program. If a browser fetched the archive, macOS says of what is in it that it cannot be
checked for malicious software, and offers to throw it away. Choose \"Done\". Then see whether you have what was
published: beside the archive on the page of the release stands its SHA-256, and this has to print the same, in the
folder in which the archive is:

  shasum -a 256 atlas-@VERSION@-macos-aarch64.tar.gz

And say, in this folder here, that you want it:

  xattr -dr com.apple.quarantine .

(Or, after it was refused: System Settings, Privacy & Security, \"Open Anyway\".) It is made for macOS 11 or later. As
far as we know nobody has tried it on one before 26.",
    "It sends nothing and asks for nothing, unless you say --live kp. Then it asks GFZ Potsdam (kp.gfz.de) how strong the
northern lights are now, at most 24 times in 24 hours. What it sends is two dates and no name, and like every server GFZ
sees your internet address: ./atlas --requests prints every request that it can send.",
];
const LINUX: [&str; 3] = [
    "\nThere is no window on Linux yet.@NEEDS@\n",
    "This one draws on the processor. Debian and Ubuntu have it in the package mesa-vulkan-drivers:

  export ATLAS_VK_LIB=/usr/lib/$(uname -m)-linux-gnu/libvulkan_lvp.so

To see whether you have what was published: beside the archive on the page of the release stands its SHA-256, and this
has to print the same, in the folder in which the archive is:

  sha256sum atlas-@VERSION@-linux-$(uname -m).tar.gz",
    "It sends nothing and asks for nothing.",
];

/// A view with land, lakes, ice, rivers, borders, names, and light and shadow on mountains: Europe by day, from 3,000 km.
/// (The height is in metres. The first release was tried with a view from 3 km, on which there is nothing but a meadow.)
const VIEW: [&str; 8] = ["--lat", "48", "--lon", "12", "--alt", "3000000", "--time", "1782036000"];
/// How large that picture is.
const SIZE: [usize; 2] = [640, 400];
/// The fewest colours that it has. With SwiftShader it has 18,541. An Earth that is all sea has 2,249 there, the same
/// place by night 2,183, the meadow 47, and a black picture one.
const COLOURS: usize = 5_000;

/// `release [--program FILE] [--out DIRECTORY]`, or `release --phone [--any-key] [--out DIRECTORY]`
pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
    let (phone, any_key, options) = match options {
        ["--phone", "--any-key", rest @ ..] => (true, true, rest),
        ["--phone", rest @ ..] => (true, false, rest),
        all => (false, false, all),
    };
    let (mut program, mut out) = (None, root.join("target/release-files"));
    for pair in options.chunks(2) {
        let [name, value] = pair else { return Err(format!("{} needs a value", pair[0])) };
        match *name {
            "--program" if !phone => program = Some(PathBuf::from(value)),
            "--out" => out = PathBuf::from(value),
            other => return Err(format!("unknown option {other}")),
        }
    }
    make_folder(&out)?;
    if phone {
        // (All or none: no release has two of them.)
        for (name, made, found) in apk::for_a_release(root, any_key)? {
            let package = out.join(called(name));
            write(&package, &read(&made)?)?;
            println!("release: {}: {found}", package.display());
        }
        if any_key {
            println!("release: these are for a trial. The key was made here, and no phone takes one of them for a newer Atlas");
        }
        return Ok(());
    }
    let program = match program {
        Some(program) => program,
        None => {
            run(cargo(root).args(["build", "--release", "-p", "atlas_app"]))?;
            root.join("target/release/atlas")
        }
    };
    // As old as the commit, whenever it is made. (After the number git may complain about something else.)
    let time = run(Command::new("git").current_dir(root).args(["show", "-s", "--format=%ct", "HEAD"]))?;
    let time = time.lines().next().unwrap_or_default();
    let time = time.parse().map_err(|_| format!("release: git says that the commit is from {time:?}"))?;
    let archive = make(root, &program, time, &root.join("target/release-work"))?;
    let place = out.join(archive.file_name().expect("a file"));
    write(&place, &read(&archive)?)?;
    println!("release: {}: {} bytes, and its program draws Europe as in the repository", place.display(), read(&place)?.len());
    Ok(())
}

/// What a package for phones is called in a release.
fn called(name: &str) -> String {
    format!("atlas-{VERSION}-android-arm64{name}.apk")
}

/// Makes the archive in the folder `work`, with files as old as `time`, and tries it.
fn make(root: &Path, program: &Path, time: u64, work: &Path) -> Result<PathBuf, String> {
    let _ = fs::remove_dir_all(work);
    make_folder(work)?;
    let name = format!("atlas-{VERSION}-{}-{}", env::consts::OS, env::consts::ARCH);
    let bytes = read(program)?;
    let readme = readme(&bytes, if cfg!(target_os = "macos") { MAC } else { LINUX });
    let mut files = vec![("atlas", bytes)];
    for file in maps() {
        files.push((file, read(&root.join("assets").join(file))?));
    }
    files.push(("LICENSE", read(&root.join("LICENSE"))?));
    files.push(("README.txt", readme.into_bytes()));
    let archive = packed(work, &name, time, &files)?;
    check(&archive, &name, &files, program, &work.join("tried"))?;
    Ok(archive)
}

/// How to start this program, on a system of this kind.
fn readme(program: &[u8], [window, driver, sends]: [&str; 3]) -> String {
    let needs = glibc(program)
        .map(|[a, b]| format!(" The system needs glibc {a}.{b} or later: `ldd --version` says which one it has."))
        .unwrap_or_default();
    let text = README.replace("@WINDOW@", window).replace("@NEEDS@", &needs).replace("@DRIVER@", driver);
    text.replace("@SENDS@", sends).replace("@VERSION@", VERSION)
}

/// The newest version of Linux's C library that a program needs. Each function that it takes from there stands in its
/// file with the version since which the library has it as it is now: "GLIBC_2.35".
fn glibc(program: &[u8]) -> Option<[u32; 2]> {
    const NAME: &[u8] = b"GLIBC_";
    let versions = program.windows(NAME.len()).enumerate().filter(|(_, name)| *name == NAME).filter_map(|(at, name)| {
        let rest = &program[at + name.len()..];
        let end = rest.iter().position(|byte| !byte.is_ascii_digit() && *byte != b'.').unwrap_or(rest.len());
        let mut numbers = std::str::from_utf8(&rest[..end]).ok()?.split('.').map(|number| number.parse().ok());
        Some([numbers.next()??, numbers.next()??])
    });
    versions.max()
}

/// The archive with these files, in the folder `work`.
fn packed(work: &Path, name: &str, time: u64, files: &[(&str, Vec<u8>)]) -> Result<PathBuf, String> {
    let plain = work.join(format!("{name}.tar"));
    write(&plain, &tar(name, time, files))?;
    // (`-n`: without the name and the time of what was there before.)
    run(Command::new("gzip").args(["-9", "-n", "-f"]).arg(&plain))?;
    Ok(work.join(format!("{name}.tar.gz")))
}

/// An archive (POSIX's "ustar") with these files in a folder, of which the first is a program. It says nothing about
/// whoever made it: the same files give the same archive on every machine.
fn tar(folder: &str, time: u64, files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut all = Vec::new();
    for (i, (name, bytes)) in files.iter().enumerate() {
        let mut head = [0; 512];
        let mut put = |at: usize, text: &str| head[at..at + text.len()].copy_from_slice(text.as_bytes());
        put(0, &format!("{folder}/{name}"));
        put(100, if i == 0 { "0000755" } else { "0000644" });
        // It belongs to nobody in particular.
        put(108, "0000000");
        put(116, "0000000");
        put(124, &format!("{:011o}", bytes.len()));
        put(136, &format!("{time:011o}"));
        // The sum of all that stands here counts itself as spaces.
        put(148, "        ");
        put(156, "0");
        put(257, "ustar\x0000");
        let sum: u32 = head.iter().map(|byte| u32::from(*byte)).sum();
        head[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        all.extend(head);
        all.extend(bytes);
        all.resize(all.len().next_multiple_of(512), 0);
    }
    all.resize(all.len() + 1024, 0);
    all
}

/// Unpacks the archive into the folder `tried`, looks at every file, and lets the program there draw a picture.
fn check(archive: &Path, name: &str, files: &[(&str, Vec<u8>)], program: &Path, tried: &Path) -> Result<(), String> {
    let wrong = |what: String| format!("release: {}: {what}", archive.display());
    make_folder(tried)?;
    run(Command::new("tar").arg("-xzf").arg(archive).arg("-C").arg(tried))?;
    let folder = tried.join(name);
    let there = fs::read_dir(&folder).map_err(|e| wrong(e.to_string()))?.count();
    if there != files.len() {
        return Err(wrong(format!("{there} files, and {} were put in", files.len())));
    }
    for (file, bytes) in files {
        if read(&folder.join(file))? != *bytes {
            return Err(wrong(format!("{file} is not what was put in")));
        }
    }
    let size = SIZE.map(|side| side.to_string()).join("x");
    let draw = |program: &Path, picture: PathBuf| -> Result<(String, Vec<u8>), String> {
        // (Not from a folder in which it would find something by chance.)
        let said = run(Command::new(program).current_dir("/").args(VIEW).args(["--size", &size, "--out"]).arg(&picture))?;
        Ok((said, read(&picture)?))
    };
    let (_, right) = draw(&absolute(program)?, absolute(&tried.join("right.png"))?)?;
    let (said, picture) = draw(&absolute(&folder.join("atlas"))?, absolute(&tried.join("tried.png"))?)?;
    if let Some(line) = said.lines().find(|line| line.contains("is not where it should be")) {
        return Err(wrong(format!("its program says: {line}")));
    }
    if picture != right {
        return Err(wrong("its program draws another picture than the one in the repository".into()));
    }
    // (Two that draw nothing draw the same.)
    let found = colours(&picture).map_err(&wrong)?;
    if found < COLOURS {
        return Err(wrong(format!("the picture of its program has {found} colours, and Europe has more than {COLOURS}")));
    }
    Ok(())
}

/// How many colours there are in a picture of [`SIZE`], written as the program writes it (PNG): a red, a green and a
/// blue byte for each pixel.
fn colours(picture: &[u8]) -> Result<usize, String> {
    let [width, height] = SIZE;
    let none = |why: &str| format!("its program has not drawn a picture of {width} x {height}: {why}");
    let sides = SIZE.map(|side| (side as u32).to_be_bytes()).concat();
    let head = [&b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"[..], &sides, &[8, 2, 0, 0, 0]].concat();
    // Behind that, and behind each of the pieces that follow, there are four bytes of a sum. A piece begins with how
    // long it is and of which kind.
    let mut rest = picture.strip_prefix(&head[..]).and_then(|rest| rest.get(4..)).ok_or_else(|| none("it begins as another file"))?;
    let mut packed = Vec::new();
    while let Some((length, piece)) = rest.split_first_chunk() {
        let length = u32::from_be_bytes(*length) as usize;
        rest = piece.get(length + 8..).ok_or_else(|| none("it ends too early"))?;
        if piece.starts_with(b"IDAT") {
            packed.extend(&piece[4..length + 4]);
        }
    }
    // In front of each row stands in which way it is written: 0, as it is.
    let mut rows = vec![0; (1 + 3 * width) * height];
    let written = atlas_gate::zlib(&packed, &mut rows).map_err(|refused| none(&refused.to_string()))?;
    let rows = || rows.chunks_exact(1 + 3 * width);
    if written != rows().len() * (1 + 3 * width) || rows().any(|row| row[0] != 0) {
        return Err(none("its rows are not as the program writes them"));
    }
    Ok(rows().flat_map(|row| row[1..].chunks_exact(3)).collect::<HashSet<_>>().len())
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("release: {}: {e}", path.display()))
}

/// What a program says, on both ways that it has.
fn run(command: &mut Command) -> Result<String, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let done = command.output().map_err(|e| format!("release: cannot start {name}: {e}"))?;
    let said = [&done.stdout, &done.stderr].map(|text| String::from_utf8_lossy(text).into_owned()).concat();
    if done.status.success() { Ok(said) } else { Err(format!("release: {name}: {}: {said}", done.status)) }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("release: {}: {e}", path.display()))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("release: {}: {e}", path.display()))
}

fn make_folder(folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| format!("release: {}: {e}", folder.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn folder(name: &str) -> PathBuf {
        let folder = crate::root().join("target/release-tests").join(name);
        let _ = fs::remove_dir_all(&folder);
        make_folder(&folder).unwrap();
        folder
    }

    /// A picture as the program writes it, of this size and with these bytes.
    fn picture([width, height]: [usize; 2], bytes: impl Iterator<Item = u8>) -> Vec<u8> {
        atlas_png::encode_rgb8(width as u32, height as u32, &bytes.take(3 * width * height).collect::<Vec<_>>())
    }

    /// Plays the program: it draws a picture in many colours if it finds the files of the repository, beside itself or
    /// else there. `also` is what else it does. (`$here` is where it has found something, and `$out` is its picture.)
    fn play(folder: &Path, also: &str) -> PathBuf {
        let assets = crate::root().join("assets");
        let (text, program) = (folder.join("play.txt"), folder.join("play"));
        let [files, drawn] = ["files", "drawn.png"].map(|name| folder.join(name));
        let shell = |script: &str| run(Command::new("sh").arg("-c").arg(script).current_dir(&assets)).unwrap();
        shell(&format!("cat ./*.mosaic stars.lights > '{}'", files.display()));
        write(&drawn, &picture(SIZE, read(&files).unwrap().into_iter())).unwrap();
        let script = format!(
            "#!/bin/sh\nhere=$(dirname \"$0\")\n[ -e \"$here/README.txt\" ] || here='{}'\n\
             while [ $# -gt 1 ]; do [ \"$1\" = --out ] && out=$2; shift; done\n\
             cat \"$here\"/*.mosaic \"$here/stars.lights\" | cmp -s - '{}' && cp '{}' \"$out\"\n{also}\n",
            assets.display(),
            files.display(),
            drawn.display()
        );
        write(&text, script.as_bytes()).unwrap();
        // (Another process writes what will be started. What other tests start while this one writes has the file open
        // for writing as well, and Linux starts no program that is: "Text file busy".)
        run(Command::new("cp").arg(&text).arg(&program)).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    /// Whoever says nothing of a trial gets no package without the key that every release is signed with. (That is asked for before anything else, so an
    /// empty folder will do for the repository here, and no tools of Android's are needed.)
    #[test]
    fn a_release_for_phones_asks_for_the_key_that_lasts() {
        assert!(!apk::has_a_key(), "this is no place for tests: here is the key that every release is signed with");
        let (root, out) = (folder("no repository"), folder("no packages"));
        // (Whoever does not ask begins to build. Cargo has to end at once then, and not to look for a repository around this folder.)
        write(&root.join("Cargo.toml"), b"there is none").unwrap();
        let why = command(&root, &["--phone", "--out", out.to_str().unwrap()]).unwrap_err();
        assert!(why.contains("the key that every release is signed with is not here"), "{why}");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    }

    /// Everything that the program draws from is in the archive, with whose it is, and nothing else. The same files
    /// give the same archive.
    #[test]
    fn an_archive_has_everything_and_its_program_has_drawn() {
        let work = folder("whole");
        let program = play(&work, "");
        let archive = make(&crate::root(), &program, 1_750_000_000, &work.join("one")).unwrap();
        let name = archive.file_name().unwrap().to_str().unwrap().strip_suffix(".tar.gz").unwrap().to_string();
        assert!(name.starts_with(&format!("atlas-{VERSION}-")) && name.ends_with(env::consts::ARCH), "{name}");
        let listed = run(Command::new("tar").arg("-tzf").arg(&archive)).unwrap();
        let expected: Vec<_> =
            ["atlas"].into_iter().chain(maps()).chain(["LICENSE", "README.txt"]).map(|file| format!("{name}/{file}")).collect();
        assert_eq!(listed.lines().collect::<Vec<_>>(), expected);
        assert!(expected.contains(&format!("{name}/open_sans.txt")) && expected.contains(&format!("{name}/stars.txt")));
        let readme = String::from_utf8(read(&work.join("one/tried").join(&name).join("README.txt")).unwrap()).unwrap();
        assert!(readme.contains(&format!("tree/v{VERSION}")) && !readme.contains("@"), "{readme}");

        let again = make(&crate::root(), &program, 1_750_000_000, &work.join("two")).unwrap();
        assert!(read(&archive).unwrap() == read(&again).unwrap(), "the same files make another archive");
    }

    /// Whoever has an older system learns from the page beside the program why it does not start.
    #[test]
    fn a_program_says_which_system_it_needs() {
        let program = b"GLIBC_2.2.5\0GLIBC_2.9\0GLIBC_2.35\0GLIBC_2.4\0GLIBC_PRIVATE\0GLIBC_";
        let linux = readme(program, LINUX);
        assert!(linux.contains("on Linux yet. The system needs glibc 2.35 or later: `ldd --version`"), "{linux}");
        // (A Mac has no such library, and a program that needs nothing of it says nothing.)
        for text in [readme(program, MAC), readme(b"GLIBC_PRIVATE", LINUX)] {
            assert!(!text.contains("glibc"), "{text}");
        }
        assert!([MAC, LINUX].iter().all(|system| !readme(program, *system).contains('@')), "{linux}");
    }

    /// Nobody learns from an archive who made it and where.
    #[test]
    fn an_archive_does_not_say_who_made_it() {
        let work = folder("nobody");
        let all = tar("there", 1_750_000_000, &[("one", vec![1; 513]), ("two", vec![])]);
        assert_eq!(all.len(), 512 + 1024 + 512 + 1024);
        for head in [&all[..512], &all[1536..2048]] {
            assert_eq!((&head[108..124], &head[265..512]), (&b"0000000\x000000000\0"[..], &[0; 247][..]), "an owner, or more");
        }
        write(&work.join("a.tar"), &all).unwrap();
        run(Command::new("tar").arg("-xf").arg(work.join("a.tar")).arg("-C").arg(&work)).unwrap();
        let there = |name: &str| fs::metadata(work.join("there").join(name)).unwrap();
        let old = there("two").modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        assert_eq!((there("one").len(), there("two").len(), old), (513, 0, 1_750_000_000));
        assert_eq!([there("one"), there("two")].map(|file| file.permissions().mode() & 0o777), [0o755, 0o644]);
    }

    /// What nobody could use is noticed before it has its name.
    #[test]
    fn an_archive_that_is_not_right_is_refused() {
        let work = folder("wrong");
        let refused = |name: &str, also: &str| make(&crate::root(), &play(&work, also), 0, &work.join(name)).unwrap_err();
        let missing = "[ -e \"$here/README.txt\" ] && echo 'no stars: stars.lights is not where it should be; --stars FILE says'; true";
        let why = refused("missing", missing);
        assert!(why.contains("its program says: no stars: stars.lights"), "{why}");
        let why = refused("other", "[ -e \"$here/README.txt\" ] && echo more >> \"$out\"; true");
        assert!(why.contains("draws another picture"), "{why}");
        let why = refused("ends", "[ -e \"$here/README.txt\" ] && echo 'no driver' && exit 3; true");
        assert!(why.contains("no driver") && why.contains('3'), "{why}");

        let program = play(&work, "");
        let files = [("atlas", read(&program).unwrap()), ("land.mosaic", vec![1; 1000]), ("README.txt", vec![2; 1000])];
        let mut changed = files.clone();
        changed[1].1[999] = 0;
        for (what, there) in [("2 files, and 3 were put in", &files[..2]), ("land.mosaic is not what was put in", &changed)] {
            let archive = packed(&work, "a", 0, there).unwrap();
            let why = check(&archive, "a", &files, &program, &work.join("tried")).unwrap_err();
            assert!(why.contains(what), "{why}");
            fs::remove_dir_all(work.join("tried")).unwrap();
        }
    }

    /// A program that draws nothing draws the same wherever it is. So the picture has to be one.
    #[test]
    fn a_program_that_draws_nothing_is_refused() {
        let work = folder("nothing");
        let refused = |name: &str, instead: &[u8]| {
            let file = work.join(format!("{name}.png"));
            write(&file, instead).unwrap();
            let also = format!("cp '{}' \"$out\"", file.display());
            make(&crate::root(), &play(&work, &also), 0, &work.join(name)).unwrap_err()
        };
        let why = refused("text", b"not a picture");
        assert!(why.contains("has not drawn a picture of 640 x 400: it begins as another file"), "{why}");
        let why = refused("black", &picture(SIZE, std::iter::repeat(0)));
        assert!(why.contains("the picture of its program has 1 colours"), "{why}");
        // One of another size, one that ends in the middle, and one whose bytes are not what their sum says.
        let many = || (0..).flat_map(|n: u32| n.to_be_bytes().into_iter().skip(1));
        let right = picture(SIZE, many());
        assert_eq!(colours(&right), Ok(640 * 400));
        let mut changed = right.clone();
        changed[1000] ^= 1;
        for (what, instead) in [("begins", &picture([400, 640], many())[..]), ("too early", &right[..right.len() / 2]), ("sum", &changed)] {
            let why = colours(instead).unwrap_err();
            assert!(why.contains(what), "{why}");
        }
    }

    /// What an archive is tried with shows a continent: the land, and what is on it.
    #[test]
    fn an_archive_is_tried_with_a_view_of_europe() {
        let number = |name: &str| VIEW[VIEW.iter().position(|word| *word == name).unwrap() + 1].parse::<f64>().unwrap();
        // Straight down, with 45 degrees from the lower edge to the upper one, and flat ground.
        let high = 2.0 * number("--alt") * 22.5_f64.to_radians().tan();
        assert!((2e6..4e6).contains(&high), "{high} m of ground");
        assert!((45.0..52.0).contains(&number("--lat")) && (5.0..20.0).contains(&number("--lon")));
    }

    /// Whoever fetches an archive learns how to see that it is the one that was published. (The page beside the program
    /// names the archive as it is called.)
    #[test]
    fn an_archive_says_how_to_look_at_it() {
        for (system, command) in
            [(MAC, "shasum -a 256 atlas-@-macos-aarch64.tar.gz"), (LINUX, "sha256sum atlas-@-linux-$(uname -m).tar.gz")]
        {
            let page = readme(b"", system);
            assert!(page.contains(&format!("\n  {}\n", command.replace('@', VERSION))), "{page}");
        }
    }

    /// The program asks somebody on a Mac only, and only if it is told to. The page beside it says so, with the option and who that is.
    #[test]
    fn an_archive_says_whether_anybody_is_asked() {
        let [mac, linux] = [MAC, LINUX].map(|system| readme(b"", system));
        for says in [
            "asks for nothing, unless you say --live kp.",
            "GFZ Potsdam",
            "24 times in 24 hours",
            "sees your internet address",
            "--requests",
        ] {
            assert!(mac.contains(says) && !linux.contains(says), "{says}: {mac}");
        }
        assert!(linux.contains("It sends nothing and asks for nothing. Without"), "{linux}");
    }

    #[test]
    fn options_that_nobody_knows_are_refused() {
        for (options, why) in [
            (&["--out"][..], "--out needs a value"),
            (&["--driver", "x"], "unknown option --driver"),
            (&["--phone", "--program", "x"], "unknown option --program"),
            (&["--any-key", "--phone", "x"], "unknown option --any-key"),
        ] {
            assert_eq!(command(&crate::root(), options).unwrap_err(), why);
        }
    }

    /// Each package gets the name under which the last job of `release.yml` looks for it, and that takes no other one.
    #[test]
    fn a_release_is_called_what_is_published() {
        let workflow = fs::read_to_string(crate::root().join(".github/workflows/release.yml")).unwrap();
        for name in apk::NAMES {
            let file = called(name).replace(VERSION, "$version");
            assert_eq!(workflow.matches(&format!("\"{file}\"")).count(), 1, "{file}");
        }
        assert_eq!(workflow.matches("-android-arm64").count(), apk::NAMES.len());
    }

    /// Which packages a release has nobody chooses by what they type: `apk::for_a_release` has the list, and that has the debug package under a name of
    /// its own. So none of them can take the place of another one. (The last word of each has no meaning at all, so nothing is made here in any case.)
    #[test]
    fn a_release_is_never_the_debug_package() {
        for options in [&["--phone", "--debug", "yes", "-"][..], &["--debug", "--phone", "-"], &["--debug", "yes", "-"]] {
            assert_eq!(command(&crate::root(), options).unwrap_err(), "unknown option --debug", "{options:?}");
        }
    }
}
