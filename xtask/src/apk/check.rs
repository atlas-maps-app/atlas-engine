//! Reads a package back: whether everything is in there that should be, and nothing else, and whether
//! a phone would install it and load what is in it.

use super::{File, Kind, LIBRARY, PLACE, Tools, debug, read, run, shipped, write};
use crate::icon::{Drawing, android};
use atlas_gate::unzip;
use atlas_window::ndk::OLDEST;
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::{env, fmt};

/// Budgets, in bytes. Whoever needs more writes it down here. (All of it was 7,100,000 until the stars came. Light and
/// shadow on the ground take 2,882,630 for how high the ground is, and 31,328 of the library, which was 400,000. It was
/// 430,000 until the log said what the first start on a phone is stopped by, which takes 5,696, 440,000 until it
/// could show the Earth out of one file, and 490,000 until the air came out of a table, which takes 20,648. Then a phone
/// looked at the finger last and waited for its display, which takes 5,560. That left 552 bytes of 510,000 for the library, and
/// was 1,684 more than the 10,100,000 that all of it had: a package grows by 4,096 at a time, for its signature begins at a
/// multiple of that. So both got room again, for northern lights in an image of their own, which came next. That was 520,000 and
/// 10,120,000 until there were buildings. What reads and draws them takes 70,616 of the library. It was 592,000 and
/// 10,190,000 until the ground had a surface, which takes 27,440, and 616,000 and 10,210,000 until that had finer levels for a part
/// of the Earth, which take 20,320. 4,536 more are for asking a phone what all that costs, which made it 640,000. And all of it was
/// 10,230,000 until all low land was land, which takes 6,984 in the heights, and 16,384 here: the library begins at a multiple of that.
/// These were 640,000 and 10,250,000 until fingers held the ground and the camera stayed above it, which takes 11,592. And they were
/// 656,000 and 10,262,000 until northern lights came out of their image without a table of the air as well, and on some GPUs from
/// everywhere. That takes 1,040, which was 104 more than there was room for in the library, and in the package it was one step more.
/// And 660,000 and 10,270,000 until the world could be drawn smaller than the picture, which takes 9,752. All of it was 10,274,000 until
/// there was an icon. That takes 6,060, but all of it lies where the gap before the library was: a package with it is 355 larger, and
/// there was room for 284. And 667,000 and 10,275,000 until the program chose by itself how much smaller the world is, which takes 8,848. All of it was
/// 10,283,000 until releases were signed with a key that lasts, which has twice as many bits: that takes 4,096. These were 676,000
/// and 10,287,000 until ground could have cells of 3 m, in several places at once, and was rock and snow high up. That takes 5,192, and in the
/// package two steps of 4,096, for the signature begins at a multiple of that. These were 682,000 and 10,295,000 until the program could show
/// what covers the ground, which takes 45,376. And these were 728,000 and 10,340,000 until there were photos of the ground: what reads and
/// draws them takes 26,664.)
pub const LARGEST_LIBRARY: usize = 754_000;
pub const LARGEST_PACKAGE: usize = 10_365_000;

/// The debug package's. In its library there are a log, a panel and a page after a start that has failed as well, with all that belongs to
/// them, which take 137,504, and the names of its functions, which take 291,408. The rest is for what is still to come. (These were 1,100,000
/// and 10,710,000 until the program could show what covers the ground, which takes 59,800 with the names of its functions. And they were
/// 1,160,000 and 10,770,000 until there were photos of the ground, which take 42,000 with those names.)
pub const LARGEST_DEBUG_LIBRARY: usize = 1_205_000;
pub const LARGEST_DEBUG_PACKAGE: usize = 10_815_000;

/// How much more there may be in one that can use the internet, whoever's it is: its library has the page about that and the letters for
/// it, which take 42,000, and what is behind the page, down to the connection, which takes 54,000. (The debug package has letters already.)
pub const LARGEST_CONNECTION: usize = 100_000;

/// All that the manifest says, once more. Whoever changes it (`apk.rs`) says so here, too: what `aapt2 dump xmltree
/// --file AndroidManifest.xml atlas.apk` prints, less the lines of the source.
const MANIFEST: &str = include_str!("manifest.txt");
/// And what the debug package's says, with a version of its own for each commit.
const DEBUG_MANIFEST: &str = include_str!("manifest_debug.txt");
/// What one that can use the internet says besides, each behind such a line: the one permission that it asks for, and that it wants no
/// connection that is not secret.
const WITH_INTERNET: [(&str, &str); 2] = [
    (
        "        A: android:targetSdkVersion(0x01010270)=36\n",
        "      E: uses-permission\n        A: android:name(0x01010003)=\"android.permission.INTERNET\" (Raw: \"android.permission.INTERNET\")\n",
    ),
    ("        A: android:extractNativeLibs(0x010104ea)=false\n", "        A: android:usesCleartextTraffic(0x010104ec)=false\n"),
];

/// All that has a number in the package, as `aapt2 dump resources` prints it: the icon and its three layers. And which layer is
/// which, as `aapt2 dump xmltree` prints that.
const LIST: &str = include_str!("resources.txt");
const ICON: &str = include_str!("icon.txt");

/// Some words that the library of the debug package has in it: functions that it calls, programs that it starts, and what it says. In
/// the one for everybody there is none of them, for all of that is absent there. And a debug package without them has no log, or no
/// panel.
const ONLY_FOR_DEBUG: [&str; 6] = [
    "sigaction",
    "posix_spawn",
    "/system/bin/logcat",
    "The program has crashed",
    "getHistoricalProcessExitReasons",
    "MARK THIS MOMENT IN THE LOG",
];

/// The same for one that can use the internet: the threads that ask, what they ask Java for, and what somebody agrees to who turns that
/// on. In a library without all of this there is nobody who asks (docs/parts/ask.md).
const ONLY_WITH_INTERNET: [&str; 5] =
    ["atlas-live", "atlas-asks", "javax/net/ssl/SSLParameters", "setEndpointIdentificationAlgorithm", " may be asked, at most "];

/// What is in the names of the system's own functions with which a connection begins, or a question about where somebody is. No library of ours
/// has one of them, also not one that it could do without: a connection is Java's business, which asks whether the program may.
const CONNECTS: [&str; 6] = ["socket", "connect", "addrinfo", "nameinfo", "gethostby", "res_"];

/// Another program would carry away what it is handed, as a browser does with an address that somebody has written something into, and no
/// permission is needed for that. The debug package hands its log on in this way, and only that one can: in the library with internet there is
/// nothing of the kind, and the one for everybody asks Java for nothing at all.
const PAST_ANY_PERMISSION: [&str; 2] = ["java/", "android/content"];

/// The largest pages of memory that there are on phones. A library is mapped part by part, and
/// each has to begin where such a page can.
const PAGE: u64 = 0x4000;

/// What may have to be there when the program is loaded. (Vulkan is looked for when it runs. It can
/// say so then if there is none.)
const SYSTEM: [&str; 5] = ["libandroid.so", "liblog.so", "libdl.so", "libm.so", "libc.so"];

/// What there is to say about a package if nothing is wrong with it.
#[derive(Debug, PartialEq)]
pub struct Found {
    size: usize,
    library: usize,
    /// How many functions of the system the program uses...
    pub functions: usize,
    /// ...and from which API level on Android has all of them.
    pub since: u32,
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self { size, library, functions, since } = self;
        write!(f, "{size} bytes, {library} of them the program, which uses {functions} functions that Android has since API level {since}")
    }
}

/// Reads a package for everybody back. What had to be unpacked for that is left in the folder `work`.
#[cfg(test)]
pub fn package(root: &Path, tools: &Tools, package: &Path, work: &Path) -> Result<Found, String> {
    package_of(&Kind::FOR_EVERYBODY, root, tools, package, work, &[])
}

/// The same for each of them, with some more files in it: these, which do not count against its budget, and nothing else.
pub fn package_of(kind: &Kind, root: &Path, tools: &Tools, package: &Path, work: &Path, more: &[File]) -> Result<Found, String> {
    let wrong = |what: String| format!("apk: {}: {what}", package.display());
    let (mut largest, mut largest_library, manifest) = match kind.debug {
        None => (LARGEST_PACKAGE, LARGEST_LIBRARY, MANIFEST),
        Some(_) => (LARGEST_DEBUG_PACKAGE, LARGEST_DEBUG_LIBRARY, DEBUG_MANIFEST),
    };
    let mut expected = manifest.replace("@VERSION@", &kind.version());
    if kind.internet {
        // (Its manifest is longer as well, and the library behind that begins at a multiple of such a page. The gap in front of it may be used up
        // by that, so all of it may be one page larger at once.)
        (largest, largest_library) = (largest + LARGEST_CONNECTION + PAGE as usize, largest_library + LARGEST_CONNECTION);
        let [number, version] = [env!("CARGO_PKG_VERSION"), &kind.version()].map(|version| format!("\"{version}\""));
        expected = WITH_INTERNET
            .iter()
            .fold(expected.replace(&number, &version), |text, (line, more)| text.replace(line, &[*line, *more].concat()));
    }
    let bytes = read(package)?;
    let largest = largest + more.iter().map(|(name, bytes)| 2 * name.len() + bytes.len() + 128).sum::<usize>();
    if bytes.len() > largest {
        return Err(wrong(format!("{} bytes are more than its budget of {largest}", bytes.len())));
    }
    let there = files(&bytes).map_err(wrong)?;
    let plain = without_signature(&bytes, there.last().map_or(0, |(_, place)| place.end));
    let shipped = shipped(root);
    let is_known = |name: &str| {
        ["AndroidManifest.xml", PLACE].contains(&name)
            || android::files().any(|known| known == name)
            || shipped.iter().any(|(known, _)| known == name)
            || more.iter().any(|(known, _)| known == name)
    };
    if let Some((name, _)) = there.iter().find(|(name, _)| !is_known(name)) {
        return Err(wrong(format!("{name} has no business in there")));
    }
    // The gate looks at the whole archive, whichever file it is asked for.
    let inside = |name: &str| unzip(&plain, name, largest).map_err(|refused| wrong(format!("{name}: {refused}")));
    for (name, file) in &shipped {
        if inside(name)? != read(file)? {
            return Err(wrong(format!("{name} is not what {} is", file.display())));
        }
    }
    for (name, bytes) in more {
        if inside(name)? != *bytes {
            return Err(wrong(format!("{name} is not what it should be")));
        }
    }
    let (mut manifest, library) = (inside("AndroidManifest.xml")?, inside(PLACE)?);
    // (And what else `aapt2` has made.)
    for name in android::files() {
        manifest.extend(inside(name)?);
    }
    // A library has to begin at a multiple of 16 KB, everything else at one of 4 bytes.
    let aligned = run(tools.build("zipalign").args(["-c", "-P", "16", "4"]).arg(package));
    aligned.map_err(|_| wrong("Android cannot map what is in it from where it is".into()))?;
    let manifest_says = dump(tools, package, &["xmltree", "--file", "AndroidManifest.xml"])?;
    fits("manifest", &manifest_says, &expected).map_err(wrong)?;
    icon_fits(tools, package, &kind.icon()).map_err(wrong)?;

    if library.len() > largest_library {
        return Err(wrong(format!("the {} bytes of its library are more than their budget of {largest_library}", library.len())));
    }
    let says = |word: &str| library.windows(word.len()).any(|part| part == word.as_bytes());
    match &kind.debug {
        None => {
            if let Some(word) = ONLY_FOR_DEBUG.iter().find(|word| says(word)) {
                return Err(wrong(format!("in its library is \"{word}\", which only the debug package has")));
            }
        }
        Some(commit) => {
            if let Some(word) = ONLY_FOR_DEBUG.iter().copied().chain([commit.as_str()]).find(|word| !says(word)) {
                return Err(wrong(format!("in its library is no \"{word}\": it is another one than the debug package's, or older")));
            }
        }
    }
    if let Some(word) = ONLY_WITH_INTERNET.iter().find(|word| says(word) != kind.internet) {
        return Err(wrong(if kind.internet {
            format!("in its library is no \"{word}\": it cannot use the internet, or not as it should")
        } else {
            format!("somebody is in its library who asks others: \"{word}\"")
        }));
    }
    let [anything, others] = PAST_ANY_PERMISSION;
    let word = if kind.internet { others } else { anything };
    if kind.debug.is_none() && says(word) {
        return Err(wrong(format!("in its library is \"{word}\": it can ask Java for more than it should")));
    }
    // A path says who made it.
    for path in [Some(root.into()), env::var_os("HOME")].into_iter().flatten() {
        let path = path.as_encoded_bytes();
        let has_it = |bytes: &[u8]| path.len() > 1 && bytes.windows(path.len()).any(|part| part == path);
        if has_it(&library) || has_it(&manifest) {
            return Err(wrong("there is a path of this machine in it".into()));
        }
    }
    let unpacked = work.join("unpacked.so");
    write(&unpacked, &library)?;
    let (functions, since) = loads(tools, &unpacked).map_err(wrong)?;

    let mut asking = tools.build("apksigner");
    let asking = asking.args(["verify", "--verbose", "--print-certs", "--min-sdk-version", &OLDEST.to_string()]);
    let verified = run(asking.arg(package)).ok().filter(|said| said.contains("(APK Signature Scheme v3): true"));
    let said = verified.ok_or_else(|| wrong("its signature is not right".into()))?;
    if said.contains(debug::PUBLIC) != kind.debug.is_some() {
        return Err(wrong("the key that everybody has is for debug packages, for all of them and for nothing else".into()));
    }
    Ok(Found { size: bytes.len(), library: library.len(), functions, since })
}

/// Whether a package is signed with the key that has this certificate, and with no other one.
pub fn is_signed_by(tools: &Tools, package: &Path, certificate: &str) -> Result<(), String> {
    let said = run(tools.build("apksigner").args(["verify", "--print-certs", "--min-sdk-version", &OLDEST.to_string()]).arg(package))?;
    let signers: Vec<&str> =
        said.lines().filter_map(|line| line.split_once("certificate SHA-256 digest: ")).map(|(_, sum)| sum.trim()).collect();
    if signers.is_empty() || signers.iter().any(|signer| *signer != certificate) {
        return Err(format!("apk: {}: it is signed with the key {}, and not with {certificate}", package.display(), signers.join(" and ")));
    }
    Ok(())
}

/// The number in these bytes, the least first; 0 if they are not there.
fn number(bytes: &[u8], place: Range<usize>) -> usize {
    bytes.get(place).map_or(0, |bytes| bytes.iter().rev().fold(0, |number, byte| (number << 8) | usize::from(*byte)))
}

/// The archive without its signature, which stands between the files, which end at `end`, and their
/// directory. The format of an archive knows nothing of it, and neither does the gate.
fn without_signature(package: &[u8], end: usize) -> Vec<u8> {
    let tail = package.len().saturating_sub(22);
    let directory = number(package, tail + 16..tail + 20);
    // At its end it has its size, which does not count the eight bytes at its beginning, and its name.
    let [size, name] = [24, 16].map(|back| directory.saturating_sub(back));
    let start = directory.saturating_sub(number(package, size..name).saturating_add(8));
    // It begins at a multiple of 4 KB, and before it there is nothing.
    let nothing = package.get(end..start).is_some_and(|gap| gap.len() < 4096 && gap.iter().all(|&byte| byte == 0));
    if package.get(name..directory) != Some(b"APK Sig Block 42") || !nothing {
        return package.to_vec();
    }
    let mut plain = [&package[..end], &package[directory..]].concat();
    let tail = plain.len() - 22;
    plain[tail + 16..tail + 20].copy_from_slice(&(end as u32).to_le_bytes());
    plain
}

/// The files of an archive, one after the other, and where their bytes are. Android maps them, and
/// so none may be compressed.
fn files(archive: &[u8]) -> Result<Vec<(String, Range<usize>)>, String> {
    let (mut at, mut found) = (0, Vec::new());
    while archive.get(at..at + 4) == Some(b"PK\x03\x04") {
        let name = at + 30..at + 30 + number(archive, at + 26..at + 28);
        let start = name.end + number(archive, at + 28..at + 30);
        let name = String::from_utf8_lossy(archive.get(name).unwrap_or_default()).into_owned();
        if number(archive, at + 8..at + 10) != 0 {
            return Err(format!("{name} is compressed"));
        }
        at = start + number(archive, at + 18..at + 22);
        found.push((name, start..at));
    }
    Ok(found)
}

/// What the SDK's own reader says of a manifest, line by line, but not where in its source something was.
fn facts(tree: &str) -> impl Iterator<Item = String> + '_ {
    let fact =
        |line: &str| line.split(" (line=").next().map(|line| line.replace("http://schemas.android.com/apk/res/android:", "android:"));
    tree.lines().filter_map(fact)
}

/// What the SDK's own reader has to say of a package.
fn dump(tools: &Tools, package: &Path, what: &[&str]) -> Result<String, String> {
    run(tools.build("aapt2").arg("dump").args(what).arg(package))
}

/// Whether something says what it should, from the first line to the last, and nothing else. A phone goes by what the manifest
/// says, and in most cases has no word for what is wrong with it.
fn fits(what: &str, tree: &str, expected: &str) -> Result<(), String> {
    let (mut said, mut known) = (facts(tree), facts(expected));
    loop {
        match (said.next(), known.next()) {
            (None, None) => return Ok(()),
            (is, should) if is == should => {}
            (is, should) => {
                let [is, should] = [is, should].map(|line| line.map_or("nothing more".into(), |line| line.trim().to_string()));
                return Err(format!("its {what} says {is}, and not {should}"));
            }
        }
    }
}

/// Whether the icon is the one of this program, and nothing but the icon has a number.
fn icon_fits(tools: &Tools, package: &Path, drawing: &Drawing) -> Result<(), String> {
    let list = dump(tools, package, &["resources"])?;
    // (One line has the name of the package. The manifest has it, too.)
    let list: Vec<&str> = list.lines().filter(|line| !line.starts_with("Package name=")).collect();
    fits("list of resources", &list.join("\n"), LIST)?;
    let tree = |file: &str| dump(tools, package, &["xmltree", "--file", file]);
    fits("icon", &tree(android::ICON)?, ICON)?;
    for (file, shapes) in android::LAYERS.into_iter().zip(drawing.layers()) {
        if android::layer(&tree(file)?).map_err(|what| format!("{file}: {what}"))? != shapes {
            return Err(format!("{file} is not what is drawn for it"));
        }
    }
    Ok(())
}

/// Whether each phone that the package is for loads this library. How many functions of the system
/// it uses, and from which API level on they are all there.
pub fn loads(tools: &Tools, library: &Path) -> Result<(usize, u32), String> {
    let text = run(tools.ndk("llvm-readelf").args(["-W", "-h", "-l", "-d"]).arg(library))?;
    let lines = || text.lines().map(|line| line.split_whitespace().collect::<Vec<_>>());
    if !lines().any(|line| line == ["Machine:", "AArch64"]) {
        return Err("its library is for another processor".into());
    }

    // `LOAD  place in the file, address, address, size in the file, size, rights, alignment`
    let hex = |word: &str| u64::from_str_radix(word.trim_start_matches("0x"), 16).unwrap_or(u64::MAX);
    let parts = |kind: &'static str| {
        lines().filter(move |line| line.len() > 7 && line[0] == kind).map(move |line| {
            let begin = hex(line[2]);
            (begin, begin.saturating_add(hex(line[5])), hex(line[line.len() - 1]))
        })
    };
    if parts("LOAD").count() == 0 || parts("LOAD").any(|(.., alignment)| alignment % PAGE != 0) {
        return Err("its library cannot be mapped in pages of 16 KB".into());
    }
    // What only changes while it is loaded is locked afterwards, by whole pages, and with it whatever
    // else is on the last one.
    for (_, end, _) in parts("GNU_RELRO") {
        if end % PAGE != 0 && parts("LOAD").any(|(begin, last, _)| begin < end && end < last) {
            return Err("its library locks what it writes to, in pages of 16 KB".into());
        }
    }

    // `0x000000000000000e (SONAME)  Library soname: [libatlas_android.so]`
    let named = |tag: &'static str| {
        let lines = lines().filter(move |line| line.get(1) == Some(&tag));
        lines.filter_map(|line| Some(line.last()?.trim_matches(['[', ']']).to_string())).collect::<Vec<_>>()
    };
    if named("(SONAME)") != [LIBRARY] {
        return Err("its library calls itself something else".into());
    }
    let needed = named("(NEEDED)");
    if let Some(other) = needed.iter().find(|name| !SYSTEM.contains(&name.as_str())) {
        return Err(format!("its library needs {other}"));
    }
    // There is a list of places that depend on where the library is mapped. Before API level 30
    // Android only knows its own kind of it.
    if OLDEST < 30 && !named("(RELR)").is_empty() {
        return Err(format!("API level {OLDEST} does not know how to load its library"));
    }

    // For each API level the NDK has the libraries of the system without what is in them.
    let of_the_system = tools.ndk.join("../sysroot/usr/lib/aarch64-linux-android");
    let names = |which: &str, files: &[PathBuf]| -> Result<BTreeSet<String>, String> {
        let text = run(tools.ndk("llvm-nm").args(["-D", "-j", which]).args(files))?;
        // `libm.so:`, and `sin@LIBC` with the version of a name
        let names = text.lines().filter(|line| !line.is_empty() && !line.ends_with(':'));
        Ok(names.filter_map(|line| line.split('@').next()).map(str::to_string).collect())
    };
    let library = [library.to_path_buf()];
    let shown = names("--defined-only", &library)?;
    if !shown.iter().eq(["ANativeActivity_onCreate"]) {
        return Err(format!("its library shows {shown:?}, and not the one function that Android looks for"));
    }
    let used = names("--undefined-only", &library)?;
    if let Some(function) = used.iter().find(|function| CONNECTS.iter().any(|part| function.contains(part))) {
        return Err(format!("its library can begin a connection by itself, with {function}"));
    }
    let missing = |level: u32| -> Result<BTreeSet<String>, String> {
        let libraries: Vec<PathBuf> = needed.iter().map(|name| of_the_system.join(level.to_string()).join(name)).collect();
        Ok(&used - &names("--defined-only", &libraries)?)
    };
    let not_there = missing(OLDEST)?;
    if !not_there.is_empty() {
        return Err(format!("API level {OLDEST} does not have {not_there:?}"));
    }
    let since = (1..OLDEST).rev().take_while(|&level| missing(level).is_ok_and(|names| names.is_empty())).last();
    Ok((used.len(), since.unwrap_or(OLDEST)))
}
