//! `apk`: puts the program into a package that a phone with Android installs.
//!
//! ```text
//! atlas.apk
//!   AndroidManifest.xml                     what it is, for Android
//!   assets/LICENSE
//!   assets/land.mosaic                      the land of the Earth,
//!   assets/lakes.mosaic, ice.mosaic         and what is on it
//!   assets/rivers.strokes, borders.strokes
//!   assets/ground.heights                   how high it is, for light and shadow on it,
//!   assets/places.names                     the names of countries, seas and towns,
//!   assets/open_sans.letters, .txt          and the letters, with their licence
//!   assets/stars.lights, .txt               the stars, and whose list they are from
//!   res/mipmap-anydpi-v26/icon.xml          the icon: which of these is which
//!   res/drawable/background.xml, foreground.xml, one_colour.xml
//!   resources.arsc                          and the list by which the manifest names it
//!   lib/arm64-v8a/libatlas_android.so       the program
//! ```
//!
//! With `--finer FILE` there are finer heights for a part of the Earth in it as well (`docs/parts/ground.md`), and a text that
//! says whose they are. That is for a phone of one's own: such a package has another name, and no release has them.
//!
//! With `--debug` it is another program beside that one, for whoever wants to know what goes wrong on a phone: `debug.rs`.
//!
//! That takes the NDK, the build-tools and one platform of the SDK, and Java, but neither Gradle
//! nor anything from the net. What comes out is read back (`check`) before it gets its name. Why
//! everything is as it is says `docs/parts/android.md`.

mod check;
mod debug;

use crate::bundle::maps;
use crate::icon::{self, Drawing};
use crate::{cargo, find_in_ndk, sdk_roots};
use atlas_window::ndk::OLDEST;
use check::Found;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const MANIFEST: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="io.github.atlas_maps_app.atlas" android:versionCode="@CODE@" android:versionName="@VERSION@">
  <uses-sdk android:minSdkVersion="@OLDEST@" android:targetSdkVersion="36"/>
  <!-- Vulkan 1.1 -->
  <uses-feature android:name="android.hardware.vulkan.version" android:version="0x401000"/>
  <!-- A mouse or a trackpad will do. -->
  <uses-feature android:name="android.hardware.touchscreen" android:required="false"/>
  <!-- There is no Java in it, and the library is mapped out of the package. -->
  <application android:label="Atlas" android:icon="@mipmap/icon" android:appCategory="maps" android:allowBackup="false"
      android:hasCode="false" android:extractNativeLibs="false"
      android:theme="@android:style/Theme.Black.NoTitleBar.Fullscreen">
    <!-- With `adb` one can put a layer in front of the driver that says what is wrong. -->
    <meta-data android:name="com.android.graphics.injectLayers.enable" android:value="true"/>
    <!-- If one of these changes the program sees to it itself, and goes on. `density` is not among them:
         Android would not tell the program the new one. For that, and for whatever is new in a newer Android,
         it is made anew, and the flight goes on where it was. -->
    <activity android:name="android.app.NativeActivity" android:exported="true" android:launchMode="singleTask"
        android:configChanges="assetsPaths|colorMode|fontScale|fontWeightAdjustment|grammaticalGender|keyboard|keyboardHidden|layoutDirection|locale|mcc|mnc|navigation|orientation|screenLayout|screenSize|smallestScreenSize|touchscreen|uiMode">
      <meta-data android:name="android.app.lib_name" android:value="atlas_android"/>
      <intent-filter>
        <action android:name="android.intent.action.MAIN"/>
        <category android:name="android.intent.category.LAUNCHER"/>
      </intent-filter>
    </activity>
  </application>
</manifest>
"#;

const PACKAGE: &str = "atlas.apk";
/// And with something in it that not everybody gets.
const PACKAGE_WITH_MORE: &str = "atlas-with-finer-ground.apk";
/// What that is: the names that the program knows them by.
/// (A short name: a phone takes 91 characters of options, and this is one of them.)
const FINER: &str = "assets/finer";
const FINER_NOTICE: &str = "assets/finer.txt";
/// The library, and where it is in the package.
const LIBRARY: &str = "libatlas_android.so";
const PLACE: &str = "lib/arm64-v8a/libatlas_android.so";

/// Which of the two programs a package has in it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    /// The one that everybody gets.
    ForEverybody,
    /// The debug package's (`debug.rs`), and from which commit it is.
    Debug(String),
}

impl Kind {
    /// What the package is called.
    fn file(&self, has_more: bool) -> &'static str {
        match (self, has_more) {
            (Self::ForEverybody, false) => PACKAGE,
            (Self::ForEverybody, true) => PACKAGE_WITH_MORE,
            (Self::Debug(_), false) => debug::PACKAGE,
            (Self::Debug(_), true) => debug::PACKAGE_WITH_MORE,
        }
    }

    /// The same where it leaves this repository. There may be many debug packages on a phone, so each says from which commit it is.
    fn file_for_others(&self, has_more: bool) -> String {
        let file = self.file(has_more);
        match self {
            Self::ForEverybody => file.to_string(),
            Self::Debug(commit) => file.replace(".apk", &format!("-{commit}.apk")),
        }
    }

    fn manifest(&self) -> String {
        match self {
            Self::ForEverybody => MANIFEST.to_string(),
            Self::Debug(commit) => debug::manifest(commit),
        }
    }

    /// Its icon says at once which of the two it is.
    fn icon(&self) -> Drawing {
        icon::drawing(if *self == Self::ForEverybody { icon::FOR_EVERYBODY } else { icon::DEBUG })
    }

    /// Where it is put together. (Each has a folder of its own, for the names of its functions stay there.)
    fn work(&self, root: &Path) -> PathBuf {
        root.join(if *self == Self::ForEverybody { "target/apk" } else { "target/apk-debug" })
    }
}

/// `apk [--debug] [--library FILE] [--out DIRECTORY] [--finer FILE]`, or `apk [--debug] --check FILE` for a package that is there.
pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
    let is_debug = options.contains(&"--debug");
    let options: Vec<&str> = options.iter().copied().filter(|option| *option != "--debug").collect();
    if let ["--check", package] = options[..] {
        let (tools, file) = (Tools::find()?, Path::new(package));
        let kind = if is_debug { Kind::Debug(debug::commit_of(&tools, file)?) } else { Kind::ForEverybody };
        let work = kind.work(root);
        make_folder(&work)?;
        println!("apk: {package}: {}", check::package_of(&kind, root, &tools, file, &work, &[])?);
        return Ok(());
    }
    let (mut library, mut out, mut more) = (None, None, Vec::new());
    for pair in options.chunks(2) {
        let [name, value] = pair else { return Err(format!("{} needs a value", pair[0])) };
        match *name {
            "--library" => library = Some(PathBuf::from(value)),
            "--out" => out = Some(PathBuf::from(value)),
            "--finer" => more = finer(Path::new(value))?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let tools = Tools::find()?;
    let kind = if is_debug { Kind::Debug(debug::commit(root)) } else { Kind::ForEverybody };
    let library = library.map_or_else(|| build(root, &tools, &kind), Ok)?;
    let (mut package, found) = make_one(&kind, root, &tools, &library, &kind.work(root), &more)?;
    if let Some(out) = out {
        make_folder(&out)?;
        let to = out.join(kind.file_for_others(!more.is_empty()));
        write(&to, &read(&package)?)?;
        package = to;
    }
    println!("apk: {}: {found}\napk: its SHA-256: {}", package.display(), sum(&package)?);
    println!("apk: to install it: adb install -r \"{}\"", package.display());
    Ok(())
}

/// The SHA-256 of a file, by the program with which others compare it (`docs/RELEASES.md`).
fn sum(file: &Path) -> Result<String, String> {
    let mut asking = if cfg!(target_os = "linux") { Command::new("sha256sum") } else { Command::new("shasum") };
    if !cfg!(target_os = "linux") {
        asking.args(["-a", "256"]);
    }
    let said = run(asking.arg(file))?;
    let sum = said.get(..64).filter(|sum| sum.bytes().all(|c| c.is_ascii_hexdigit()));
    sum.map(str::to_string).ok_or_else(|| format!("apk: {}: {said} is no SHA-256", file.display()))
}

/// Finer heights for a part of the Earth, and whose they are: nobody gets the one without the other.
fn finer(file: &Path) -> Result<Vec<File>, String> {
    let bytes = read(file)?;
    let wrong = |what: &dyn std::fmt::Display| format!("apk: {}: {what}", file.display());
    let heights = atlas_gate::Heights::new(&bytes, bytes.len() as u64, 64 << 20).map_err(|refused| wrong(&refused))?;
    let notice = heights.notice().ok_or_else(|| wrong(&"not the heights of a part of the Earth"))?;
    Ok(vec![(FINER_NOTICE.to_string(), format!("{notice}\n").into_bytes()), (FINER.to_string(), bytes)])
}

/// For `ci`: the package that would be given to others, and the debug package.
pub fn ci(root: &Path) -> Result<String, String> {
    let tools = Tools::find()?;
    let [found, debug] = [Kind::ForEverybody, Kind::Debug(debug::commit(root))].map(|kind| {
        let library = build(root, &tools, &kind)?;
        Ok::<_, String>(make_one(&kind, root, &tools, &library, &kind.work(root), &[])?.1)
    });
    Ok(format!("{}; the debug package {}", found?, debug?))
}

/// Where the tools are.
struct Tools {
    /// The programs of the NDK.
    ndk: PathBuf,
    /// The build-tools of the SDK.
    build: PathBuf,
    /// What a platform of the SDK declares, for the manifest.
    platform: PathBuf,
}

/// Whether Google makes the NDK and the build-tools for this machine. (It does for Windows as well, where
/// nobody has tried this.)
const MADE_HERE: bool = cfg!(any(target_os = "macos", all(target_os = "linux", target_arch = "x86_64")));

/// What to do where there is no NDK. (`docs/TESTING.md` says the same, and what else it takes.)
const NDK: &str = "install r30 (30.0.16248370), which Android Studio can do, or set ANDROID_NDK_HOME to where it is";

/// Says what is not here, and what to do about it.
fn missing(what: &str, remedy: &str, made_here: bool) -> String {
    let elsewhere = "make the package on a Mac, or on Linux on an Intel processor";
    let (os, processor) = (env::consts::OS, env::consts::ARCH);
    if made_here {
        format!("apk: there is no {what}: {remedy}")
    } else {
        format!("apk: there is no {what}: Google makes none for {os} on {processor}; {elsewhere}")
    }
}

impl Tools {
    fn find() -> Result<Self, String> {
        let program = find_in_ndk("toolchains/llvm/prebuilt/*/bin", "llvm-readelf");
        let ndk = program.as_deref().and_then(Path::parent).map(PathBuf::from);
        let ndk = ndk.ok_or_else(|| missing("Android NDK", NDK, MADE_HERE))?;
        let in_the_sdk = |folder: &str, file: &str, made_here: bool| {
            let found = sdk_roots().iter().find_map(|sdk| newest(&sdk.join(folder), file));
            let what = format!("{folder}/*/{file} of an Android SDK");
            found.ok_or_else(|| missing(&what, "install that part of it, or set ANDROID_HOME", made_here))
        };
        // (A platform is the same on every machine.)
        let (build, platform) = (in_the_sdk("build-tools", "zipalign", MADE_HERE)?, in_the_sdk("platforms", "android.jar", true)?);
        Ok(Self { ndk, build, platform: platform.join("android.jar") })
    }

    fn ndk(&self, name: &str) -> Command {
        Command::new(self.ndk.join(name))
    }

    fn build(&self, name: &str) -> Command {
        Command::new(self.build.join(name))
    }
}

/// The newest version in a folder of the SDK that has this file. They are called after their
/// numbers, which do not all have as many digits.
pub fn newest(versions: &Path, file: &str) -> Option<PathBuf> {
    let numbers = |path: &PathBuf| -> Vec<u32> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.split(|c: char| !c.is_ascii_digit()).filter_map(|number| number.parse().ok()).collect()
    };
    let folders = fs::read_dir(versions).ok()?.filter_map(|entry| entry.ok().map(|entry| entry.path()));
    folders.filter(|folder| folder.join(file).is_file()).max_by_key(numbers)
}

/// Runs a program. Returns what it prints.
pub fn run(command: &mut Command) -> Result<String, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let done = command.output().map_err(|e| format!("apk: cannot start {name}: {e}"))?;
    let [out, err] = [&done.stdout, &done.stderr].map(|text| String::from_utf8_lossy(text).trim().to_string());
    if done.status.success() { Ok(out) } else { Err(format!("apk: {name}: {out}\n{err}")) }
}

/// A program that comes with Java.
pub fn java(name: &str) -> Command {
    Command::new(env::var_os("JAVA_HOME").map_or(name.into(), |java| Path::new(&java).join("bin").join(name)))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("apk: {}: {e}", path.display()))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("apk: {}: {e}", path.display()))
}

fn make_folder(folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| format!("apk: {}: {e}", folder.display()))
}

/// Links the library, with the names of all that is in it.
fn build(root: &Path, tools: &Tools, kind: &Kind) -> Result<PathBuf, String> {
    let mut linking = cargo(root);
    linking.env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", tools.ndk.join(format!("aarch64-linux-android{OLDEST}-clang")));
    linking.args(["rustc", "--release", "-p", "atlas_android", "--lib", "--crate-type", "cdylib"]);
    if let Kind::Debug(commit) = kind {
        // (`atlas_window::debug::COMMIT`: the first line of its log says it.)
        linking.args(["--features", "debug"]).env("ATLAS_COMMIT", commit);
    }
    linking.args(["--target", "aarch64-linux-android", "--", "-C", "strip=none"]);
    for option in [
        // What the oldest Android does not have is an error here, and not on a phone.
        "--no-undefined",
        "-soname,libatlas_android.so",
        "-z,max-page-size=16384",
        "-z,common-page-size=16384",
        // The report of a crash says with this which library it was.
        "--build-id=sha1",
    ] {
        linking.args(["-C", &format!("link-arg=-Wl,{option}")]);
    }
    crate::run(&mut linking);
    Ok(root.join("target/aarch64-linux-android/release").join(LIBRARY))
}

/// Makes the package for everybody in the folder `work`, around a library. The library with its names stays there
/// too: in the report of a crash there are only addresses, and `ndk-stack` looks them up in it.
#[cfg(test)]
fn make(root: &Path, tools: &Tools, linked: &Path, work: &Path) -> Result<(PathBuf, Found), String> {
    make_with(root, tools, linked, work, &[])
}

/// The same with some more files in it, and then it has another name.
#[cfg(test)]
fn make_with(root: &Path, tools: &Tools, linked: &Path, work: &Path, more: &[File]) -> Result<(PathBuf, Found), String> {
    make_one(&Kind::ForEverybody, root, tools, linked, work, more)
}

/// The same for either of the two. (The debug package keeps the names of its functions, so that Android's own report has them.)
fn make_one(kind: &Kind, root: &Path, tools: &Tools, linked: &Path, work: &Path, more: &[File]) -> Result<(PathBuf, Found), String> {
    let (parts, symbols, package) = (work.join("parts"), work.join("symbols"), work.join(kind.file(!more.is_empty())));
    make_folder(&parts)?;
    make_folder(&symbols)?;
    write(&symbols.join(LIBRARY), &read(linked)?)?;
    let library = parts.join(LIBRARY);
    let (less, key) = match kind {
        Kind::ForEverybody => ("--strip-all", key(work)?),
        Kind::Debug(_) => ("--strip-debug", root.join(debug::KEY)),
    };
    run(tools.ndk("llvm-strip").args([less, "-o"]).args([&library, linked]))?;
    let mut files = contents(root, compiled(tools, &kind.manifest(), &kind.icon(), &parts)?, read(&library)?)?;
    // (The library is the last one.)
    files.splice(files.len() - 1..files.len() - 1, more.iter().cloned());
    let signed = signed(tools, &aligned(tools, &archive(&files), &parts)?, &key)?;
    let found = check::package_of(kind, root, tools, &signed, &parts, more)?;
    fs::rename(&signed, &package).map_err(|e| format!("apk: {}: {e}", package.display()))?;
    fs::remove_dir_all(&parts).map_err(|e| format!("apk: {}: {e}", parts.display()))?;
    Ok((package, found))
}

/// A file in the package.
type File = (String, Vec<u8>);

/// What comes from this repository as it is: its name in the package, and where it is.
fn shipped(root: &Path) -> Vec<(String, PathBuf)> {
    let maps = maps().map(|name| (format!("assets/{name}"), root.join("assets").join(name)));
    std::iter::once(("assets/LICENSE".to_string(), root.join("LICENSE"))).chain(maps).collect()
}

/// All that is in the package: the manifest, what comes from this repository as it is, the icon, and the library.
fn contents(root: &Path, mut compiled: Vec<File>, library: Vec<u8>) -> Result<Vec<File>, String> {
    let icon = compiled.split_off(1);
    let mut files = compiled;
    for (name, file) in shipped(root) {
        files.push((name, read(&file)?));
    }
    // (It is small, and there is a gap before the library, which begins at a multiple of 16 KB. So it takes next to nothing.)
    files.extend(icon);
    files.push((PLACE.to_string(), library));
    Ok(files)
}

/// The manifest as Android reads it, which is not as text, and after it the icon, which it names by a number.
fn compiled(tools: &Tools, manifest: &str, icon: &Drawing, parts: &Path) -> Result<Vec<File>, String> {
    let version = env!("CARGO_PKG_VERSION");
    // Of two versions the newer one has the larger number: 0.1.0 has 100, and 1.0.0 has 10,000. That ends at 99:
    // 0.1.100 would have the number of 0.2.0.
    let code = version.split('.').fold(0, |code, part| code * 100 + part.parse::<u32>().unwrap_or(0));
    let text = manifest.replace("@VERSION@", version).replace("@CODE@", &code.to_string()).replace("@OLDEST@", &OLDEST.to_string());
    let [source, linked, flat, shapes] = ["AndroidManifest.xml", "manifest.apk", "icon.zip", "icon"].map(|name| parts.join(name));
    write(&source, text.as_bytes())?;
    // (Whatever is in that folder would be in the package.)
    let _ = fs::remove_dir_all(&shapes);
    for (name, text) in icon::android::sources(icon) {
        let file = shapes.join(name);
        make_folder(file.parent().unwrap_or(&shapes))?;
        write(&file, text.as_bytes())?;
    }
    run(tools.build("aapt2").args(["compile", "--dir"]).arg(shapes.join("res")).arg("-o").arg(&flat))?;
    let mut linking = tools.build("aapt2");
    // (Else it would write into it what it was compiled with.)
    linking.args(["link", "--no-compile-sdk-metadata", "-I"]).arg(&tools.platform);
    run(linking.arg("--manifest").arg(&source).arg("-o").args([&linked, &flat]))?;
    let linked = read(&linked)?;
    let file = |name: &str| {
        let bytes = atlas_gate::unzip(&linked, name, 1 << 20).map_err(|refused| format!("apk: {name}: {refused}"))?;
        Ok((name.to_string(), bytes))
    };
    let icon = icon::android::files(icon);
    std::iter::once("AndroidManifest.xml").chain(icon.iter().map(String::as_str)).map(file).collect()
}

/// A ZIP archive of files as they are: not compressed, and without a time, so that the same files make
/// the same archive.
fn archive(files: &[File]) -> Vec<u8> {
    let table: [u32; 256] = std::array::from_fn(|byte| (0..8).fold(byte as u32, |sum, _| (sum >> 1) ^ ((sum & 1) * 0xedb8_8320)));
    let sum = |bytes: &[u8]| !bytes.iter().fold(!0u32, |sum, byte| (sum >> 8) ^ table[usize::from(sum as u8 ^ byte)]);
    let shorts = |numbers: &[u16]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let words = |numbers: &[u32]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, bytes) in files {
        let (start, size) = (out.len() as u32, bytes.len() as u32);
        // The version of the format, no flags, not compressed, the first of January 1980.
        let facts = [shorts(&[10, 0, 0, 0, 0x21]), words(&[sum(bytes), size, size]), shorts(&[name.len() as u16, 0])].concat();
        out.extend([b"PK\x03\x04", &facts[..], name.as_bytes(), bytes].concat());
        directory.extend([b"PK\x01\x02", &shorts(&[10])[..], &facts, &[0; 10], &words(&[start]), name.as_bytes()].concat());
    }
    let (count, end) = (files.len() as u16, words(&[directory.len() as u32, out.len() as u32]));
    out.extend([&directory[..], b"PK\x05\x06", &shorts(&[0, 0, count, count]), &end, &[0; 2]].concat());
    out
}

/// The same archive with each file where it can be mapped: a library at a multiple of 16 KB.
fn aligned(tools: &Tools, archive: &[u8], parts: &Path) -> Result<PathBuf, String> {
    let [plain, aligned] = ["plain.apk", "aligned.apk"].map(|name| parts.join(name));
    write(&plain, archive)?;
    run(tools.build("zipalign").args(["-f", "-P", "16", "4"]).args([&plain, &aligned]))?;
    Ok(aligned)
}

/// What keeps the key. It is no secret, because the key is worth nothing.
const PASSWORD: &str = "atlas-atlas";

/// The key that packages are signed with. Android wants a signature so that a program on a phone can only
/// be replaced by whoever made it. This one says nothing about who that is: it is made when
/// there is none, and is where everything may be deleted at any time (`target`).
fn key(work: &Path) -> Result<PathBuf, String> {
    let key = work.join("key.p12");
    if !key.is_file() {
        let mut making = java("keytool");
        making.args(["-genkeypair", "-alias", "atlas", "-keyalg", "RSA", "-keysize", "2048", "-validity", "10000"]);
        run(making.args(["-dname", "CN=Atlas", "-storetype", "PKCS12", "-storepass", PASSWORD, "-keystore"]).arg(&key))?;
    }
    Ok(key)
}

/// The same package, signed.
fn signed(tools: &Tools, package: &Path, key: &Path) -> Result<PathBuf, String> {
    let signed = package.with_file_name("signed.apk");
    let mut signing = tools.build("apksigner");
    // The first way to sign is for Android before 7 and puts files into the package, and the fourth puts
    // one next to it.
    signing.args(["sign", "--v1-signing-enabled", "false", "--v4-signing-enabled", "false"]);
    // (Else it would put the files somewhere else once more.)
    signing.args(["--alignment-preserved", "true"]);
    signing.args(["--ks-pass", &format!("pass:{PASSWORD}"), "--ks"]).arg(key);
    run(signing.arg("--out").args([&signed, package]))?;
    Ok(signed)
}

#[cfg(test)]
mod tests {
    use super::check::{LARGEST_LIBRARY, LARGEST_PACKAGE, loads, package};
    use super::*;

    /// The tools. Where Google makes them they have to be here: else nothing of this would be tested, and
    /// nobody would know. On other machines there is one thing that can be asked, that it is said what is
    /// missing and why.
    fn tools() -> Option<Tools> {
        match Tools::find() {
            Err(why) if !MADE_HERE => {
                assert!(why.contains("apk: there is no ") && why.contains("Google makes none for "), "{why}");
                None
            }
            found => Some(found.unwrap()),
        }
    }

    #[test]
    fn whoever_has_no_tools_learns_why() {
        let said = |made_here| missing("Android NDK", NDK, made_here);
        let remedy = "install r30 (30.0.16248370), which Android Studio can do, or set ANDROID_NDK_HOME to where it is";
        assert_eq!(said(true), format!("apk: there is no Android NDK: {remedy}"));
        assert!(fs::read_to_string(crate::root().join("docs/TESTING.md")).unwrap().contains("r30 (30.0.16248370)"));
        let here = format!("apk: there is no Android NDK: Google makes none for {} on {}", env::consts::OS, env::consts::ARCH);
        assert!(said(false).starts_with(&here), "{}", said(false));
    }

    /// The example of the standard (FIPS 180-4).
    #[test]
    fn whoever_fetches_a_package_can_compare_it() {
        let file = folder("sum").join("a file");
        write(&file, b"abc").unwrap();
        assert_eq!(sum(&file), Ok("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into()));
        assert!(sum(&file.with_file_name("no file")).is_err());
    }

    /// An empty folder for one test.
    fn folder(name: &str) -> PathBuf {
        let folder = crate::root().join("target/apk-tests").join(name);
        let _ = fs::remove_dir_all(&folder);
        make_folder(&folder).unwrap();
        folder
    }

    /// `android-9` is older than `android-37.0`, and what has not got the file does not count.
    #[test]
    fn the_newest_tools_are_found_by_their_numbers() {
        let folder = folder("versions");
        assert_eq!(newest(&folder, "tool"), None);
        for version in ["android-9", "android-36.1", "android-37.0", "android-36", "android-100"] {
            make_folder(&folder.join(version)).unwrap();
            if version != "android-100" {
                write(&folder.join(version).join("tool"), b"").unwrap();
            }
        }
        assert_eq!(newest(&folder, "tool"), Some(folder.join("android-37.0")));
    }

    /// As little as Android loads, with a table of addresses that depend on where it is mapped.
    const SMALL: &str = r#"
#include <android/choreographer.h>
#include <android/log.h>
static int numbers[4];
static int *volatile places[] = {numbers, numbers + 1, numbers + 2, numbers + 3};
__attribute__((visibility("default"))) void ANativeActivity_onCreate(void *activity, void *saved, unsigned long size) {
    *places[size & 3] = __android_log_write(ANDROID_LOG_INFO, "atlas", "here");
}
"#;

    /// `SMALL` and what follows it, as the NDK's compiler links it for an API level.
    fn linked(tools: &Tools, folder: &Path, level: u32, more: &str, options: &[&str]) -> PathBuf {
        let [source, library] = ["small.c", LIBRARY].map(|name| folder.join(name));
        write(&source, format!("{SMALL}{more}").as_bytes()).unwrap();
        let mut compiler = tools.ndk("clang");
        compiler.arg(format!("--target=aarch64-linux-android{level}"));
        compiler.args(["-shared", "-nostartfiles", "-fPIC", "-fvisibility=hidden"]).arg(&source);
        // (What comes later counts. Before NDK 28 libraries are made for pages of 4 KB, unless one says so.)
        compiler.args(["-landroid", "-llog", "-Wl,-soname,libatlas_android.so", "-Wl,-z,max-page-size=16384"]).args(options);
        run(compiler.arg("-o").arg(&library)).unwrap();
        library
    }

    /// Where the library is in an archive.
    fn place(bytes: &[u8]) -> usize {
        bytes.windows(8).rposition(|part| part == b"\x7fELF\x02\x01\x01\0").expect("the library")
    }

    /// The oldest Android that the NDK still knows.
    fn first_level(tools: &Tools) -> u32 {
        let levels = fs::read_dir(tools.ndk.join("../sysroot/usr/lib/aarch64-linux-android")).unwrap();
        levels.filter_map(|level| level.unwrap().file_name().to_str()?.parse().ok()).min().unwrap()
    }

    /// Android takes it and finds everything in it, by the word of tools that are not ours, and
    /// there is nothing else. Made a second time it is the same, and signed with the same key: else
    /// a phone would not take it in the place of the first.
    #[test]
    fn a_package_has_what_a_phone_needs_and_nothing_else() {
        let Some(tools) = tools() else { return };
        let (root, work) = (crate::root(), folder("whole"));
        let library = linked(&tools, &work, OLDEST, "", &[]);
        let (made, found) = make(&root, &tools, &library, &work).unwrap();
        let expected = [
            "AndroidManifest.xml",
            "assets/LICENSE",
            "assets/land.mosaic",
            "assets/lakes.mosaic",
            "assets/ice.mosaic",
            "assets/rivers.strokes",
            "assets/borders.strokes",
            "assets/ground.heights",
            "assets/places.names",
            "assets/open_sans.letters",
            "assets/open_sans.txt",
            "assets/stars.lights",
            "assets/stars.txt",
            "res/mipmap-anydpi-v26/icon.xml",
            "res/drawable/background.xml",
            "res/drawable/foreground.xml",
            "res/drawable/one_colour.xml",
            "res/drawable/$background__0.xml",
            "res/drawable/$foreground__0.xml",
            "res/drawable/$foreground__1.xml",
            "res/drawable/$foreground__2.xml",
            "res/drawable/$foreground__3.xml",
            "resources.arsc",
            "lib/arm64-v8a/libatlas_android.so",
        ];
        assert_eq!(run(java("jar").arg("tf").arg(&made)).unwrap().lines().collect::<Vec<_>>(), expected);
        assert_eq!((found.functions, found.since), (1, first_level(&tools)), "it writes to the log, as on every Android");
        // The names that a crash report lacks are next to it, and only there.
        let has_names = |bytes: Vec<u8>| bytes.windows(8).any(|part| part == b"\0numbers");
        assert!(has_names(read(&work.join("symbols").join(LIBRARY)).unwrap()) && !has_names(read(&made).unwrap()));

        let first = read(&made).unwrap();
        make(&root, &tools, &library, &work).unwrap();
        assert!(read(&made).unwrap() == first, "the same library makes another package");

        // The library is where it can be mapped, wherever the files before it end. (At a multiple of 4 KB it
        // may be at one of 16 KB by chance, but not once more when one of those is longer by 4 KB.)
        let mut files =
            contents(&root, compiled(&tools, MANIFEST, &Kind::ForEverybody.icon(), &work).unwrap(), read(&library).unwrap()).unwrap();
        for longer in [0, 4096] {
            files[0].1.extend(vec![0; longer]);
            let file = aligned(&tools, &archive(&files), &work).unwrap();
            assert_eq!(place(&read(&file).unwrap()) % 16_384, 0, "{longer} bytes longer");
        }
    }

    /// Finer heights are in a package only if somebody names their file, and whose they are is beside them. Such a package has a name of
    /// its own, and whoever expects one for everybody refuses it.
    #[test]
    fn finer_heights_are_only_in_a_package_that_says_so() {
        let Some(tools) = tools() else { return };
        let (root, work) = (crate::root(), folder("finer"));
        let library = linked(&tools, &work, OLDEST, "", &[]);
        let flat = atlas_assembler::Cutout { first: [80.0, 20.0], per_degree: [60, 60], columns: 31, heights: vec![10.0; 31 * 31] };
        let (bytes, _) = atlas_assembler::heights_of_a_part(&flat, &mut |_| Ok(10.0), [4, 5], 1.0, "© somebody").unwrap();
        let file = work.join("a part.heights");
        write(&file, &bytes).unwrap();
        let more = finer(&file).unwrap();
        let (made, _) = make_with(&root, &tools, &library, &work, &more).unwrap();
        assert_eq!(made.file_name().unwrap(), "atlas-with-finer-ground.apk");
        let there = run(java("jar").arg("tf").arg(&made)).unwrap();
        let last: Vec<&str> = there.lines().rev().take(3).collect();
        assert_eq!(last, ["lib/arm64-v8a/libatlas_android.so", "assets/finer", "assets/finer.txt"]);
        let why = package(&root, &tools, &made, &work).expect_err("one for everybody");
        assert!(why.contains("assets/finer.txt has no business in there"), "{why}");
        // The heights of all of the Earth are for nobody in particular, and what is no such file is none.
        let whole = finer(&root.join("assets/ground.heights")).expect_err("the whole Earth");
        assert!(whole.contains("not the heights of a part of the Earth"), "{whole}");
        assert!(finer(&root.join("LICENSE")).is_err());
    }

    /// What follows `SMALL` in a library that says of itself what the debug package's does, from the commit `0123abcd`.
    const WITH_A_LOG: &str = r#"
__attribute__((used)) static const char *volatile words[] = {
    "sigaction", "posix_spawn", "/system/bin/logcat", "The program has crashed", "getHistoricalProcessExitReasons",
    "MARK THIS MOMENT IN THE LOG", "0123abcd"};
"#;

    /// The debug package is another program for Android, with the same files in it, so both can be there at once. It says from which commit
    /// it is, and has the names of its functions. One can go from each of them to any other one: all have the same number and the
    /// same key, wherever they are made.
    #[test]
    fn the_debug_package_is_another_program_out_of_the_same_files() {
        let Some(tools) = tools() else { return };
        let (root, work, elsewhere) = (crate::root(), folder("debug"), folder("debug elsewhere"));
        let library = linked(&tools, &work, OLDEST, WITH_A_LOG, &[]);
        let kind = Kind::Debug("0123abcd".into());
        let (made, _) = make_one(&kind, &root, &tools, &library, &work, &[]).unwrap();
        assert_eq!(made.file_name().unwrap(), "atlas-debug.apk");
        let names = [false, true].map(|has_more| kind.file_for_others(has_more));
        assert_eq!(names, ["atlas-debug-0123abcd.apk", "atlas-debug-with-finer-ground-0123abcd.apk"]);
        let said = run(tools.build("aapt2").args(["dump", "badging"]).arg(&made)).unwrap();
        for what in [
            concat!(
                "package: name='io.github.atlas_maps_app.atlas.debug' versionCode='1' versionName='",
                env!("CARGO_PKG_VERSION"),
                "-debug-0123abcd'"
            ),
            "application: label='Atlas Debug' ",
        ] {
            assert!(said.contains(what), "{what} is not in {said}");
        }
        assert_eq!(debug::commit_of(&tools, &made), Ok("0123abcd".into()));
        assert!(read(&made).unwrap().windows(8).any(|part| part == b"\0numbers"), "the names of its functions");
        let (again, _) = make_one(&kind, &root, &tools, &library, &elsewhere, &[]).unwrap();
        assert!(read(&made).unwrap() == read(&again).unwrap(), "made in another place it is another one");

        let plain = linked(&tools, &elsewhere, OLDEST, "", &[]);
        let (everybodys, _) = make(&root, &tools, &plain, &elsewhere).unwrap();
        let [ours, theirs] = [&made, &everybodys].map(|package| run(java("jar").arg("tf").arg(package)).unwrap());
        assert_eq!(ours, theirs);
        assert!(debug::commit_of(&tools, &everybodys).is_err());
        for (text, _) in debug::INSTEAD {
            assert_eq!(MANIFEST.matches(text).count(), 1, "{text}");
        }
    }

    /// Neither of the two is taken for the other one, and none is signed with the other's key: if the package for everybody were
    /// signed with the one that everybody has, anybody's could take its place.
    #[test]
    fn a_debug_package_that_is_not_right_is_refused() {
        let Some(tools) = tools() else { return };
        let (root, work, other) = (crate::root(), folder("wrong debug"), folder("wrong debug, the other library"));
        let (with_a_log, plain) = (linked(&tools, &work, OLDEST, WITH_A_LOG, &[]), linked(&tools, &other, OLDEST, "", &[]));
        let [all, debug, another] = [Kind::ForEverybody, Kind::Debug("0123abcd".into()), Kind::Debug("ffffffff".into())];
        let (own, public) = (key(&work).unwrap(), root.join(debug::KEY));
        let file = work.join("signed.apk");
        let made = |kind: &Kind, library: &Path, key: &Path| {
            let files = contents(&root, compiled(&tools, &kind.manifest(), &kind.icon(), &work).unwrap(), read(library).unwrap()).unwrap();
            let made = signed(&tools, &aligned(&tools, &archive(&files), &work).unwrap(), key).unwrap();
            assert_eq!(made, file);
            check::package_of(kind, &root, &tools, &file, &work, &[])
        };
        made(&all, &plain, &own).unwrap();
        for (kind, library, key, why) in [
            (&all, &with_a_log, &own, "in its library is \"sigaction\", which only the debug package has"),
            (&all, &plain, &public, "the key that everybody has"),
            (&debug, &plain, &public, "in its library is no \"sigaction\""),
            (&another, &with_a_log, &public, "in its library is no \"ffffffff\""),
            (&debug, &with_a_log, &own, "the key that everybody has"),
        ] {
            let said = made(kind, library, key).expect_err(why);
            assert!(said.contains(why), "{why}: {said}");
        }
        made(&debug, &with_a_log, &public).unwrap();
        for (kind, why) in [(&all, "versionCode(0x0101021b)=1, and not"), (&another, "-debug-0123abcd\"), and not A: android:versionName")]
        {
            let said = check::package_of(kind, &root, &tools, &file, &work, &[]).expect_err(why);
            assert!(said.contains(why), "{why}: {said}");
        }
    }

    /// A phone finds the icon, whatever its display is like, by the word of the SDK's reader. What it draws then, out of the shapes in the
    /// package, is the picture that `icon` writes: in the debug package the one with the orange bar.
    #[test]
    fn a_phone_finds_the_icon_of_each_program_and_draws_what_it_should() {
        let Some(tools) = tools() else { return };
        let (root, work) = (crate::root(), folder("icon"));
        let pictures = work.join("pictures");
        icon::command(&["--out", pictures.to_str().unwrap(), "--size", "108"]).unwrap();
        for (kind, more, picture) in [(Kind::ForEverybody, "", "icon.png"), (Kind::Debug("0123abcd".into()), WITH_A_LOG, "icon-debug.png")]
        {
            let library = linked(&tools, &work, OLDEST, more, &[]);
            let (made, _) = make_one(&kind, &root, &tools, &library, &work, &[]).unwrap();
            let dump = |what: &[&str]| run(tools.build("aapt2").arg("dump").args(what).arg(&made)).unwrap();
            let said = dump(&["badging"]);
            // For a display of 160 points to an inch, and for one of any number, which is what `anydpi` is called there.
            let places: Vec<&str> = said.lines().filter(|line| line.starts_with("application-icon-")).collect();
            let place = "'res/mipmap-anydpi-v26/icon.xml'";
            assert_eq!(places, [format!("application-icon-160:{place}"), format!("application-icon-65534:{place}")]);
            assert!(said.contains(&format!(" icon={place}")), "{said}");

            let list = dump(&["resources"]);
            let tree = |file: &str| Ok(dump(&["xmltree", "--file", file]));
            let layer = |file: &str| icon::android::layer(file, &list, &tree).unwrap();
            let [background, foreground, one_colour] = icon::android::LAYERS.map(layer);
            let drawn = icon::shown(&[background.clone(), foreground].concat(), 108).unwrap();
            assert!(drawn == icon::tests::read(&read(&pictures.join(picture)).unwrap()), "{picture} is another picture");
            // Where every icon has the colour of the wallpaper there is the A in its ring, and nothing behind it.
            let alone = icon::shown(&one_colour, 108).unwrap().rgba;
            let there = |[x, y]: [usize; 2]| alone[4 * (y * 108 + x) + 3];
            let [ring, leg, bar, hole, above] = [[10, 54], [31, 64], [54, 59], [54, 45], [54, 5]].map(there);
            assert_eq!([ring, leg, bar, hole, above], [255, 255, 255, 0, 0]);
        }
    }

    /// Whoever has changed something does not have what the commit has. And where nobody knows, that is said.
    #[test]
    fn a_package_says_from_which_commit_it_is() {
        let folder = env::temp_dir().join(format!("atlas-commit-{}", std::process::id()));
        make_folder(&folder).unwrap();
        // (Whoever tests this may sign their commits with a key of their own. Nobody is to be asked for that here.)
        let mine = ["-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false"];
        let git = |words: &[&str]| run(Command::new("git").current_dir(&folder).args(mine).args(words)).unwrap();
        assert_eq!(debug::commit(&folder), "unknown", "no repository");
        git(&["init", "-q"]);
        assert_eq!(debug::commit(&folder), "unknown", "nothing was ever committed");
        write(&folder.join("a"), b"one").unwrap();
        git(&["add", "a"]);
        git(&["commit", "-q", "-m", "one"]);
        let hash = git(&["rev-parse", "HEAD"]);
        assert_eq!((hash.len(), debug::commit(&folder)), (40, hash[..8].to_string()));
        write(&folder.join("a"), b"two").unwrap();
        assert_eq!(debug::commit(&folder), format!("{}-changed", &hash[..8]));
        fs::remove_dir_all(&folder).unwrap();
    }

    /// Whatever could get into a package by mistake, or be missing, and that a phone may only say much
    /// later, or never.
    #[test]
    fn a_package_that_is_not_right_is_refused() {
        let Some(tools) = tools() else { return };
        let (root, work) = (crate::root(), folder("wrong"));
        let library = read(&linked(&tools, &work, OLDEST, "", &[])).unwrap();
        let other = read(&linked(&tools, &work, OLDEST, "", &["-Wl,-z,max-page-size=4096"])).unwrap();
        let right = contents(&root, compiled(&tools, MANIFEST, &Kind::ForEverybody.icon(), &work).unwrap(), library).unwrap();
        let last = right.len() - 1;
        let refused = |file: &Path, why: &str| {
            let said = package(&root, &tools, file, &work).expect_err(why);
            assert!(said.contains(why), "{why}: {said}");
        };
        let with = |why: &str, change: &dyn Fn(&mut Vec<File>)| {
            let mut files = right.clone();
            change(&mut files);
            refused(&aligned(&tools, &archive(&files), &work).unwrap(), why);
        };

        // Nothing is wrong with this one, but nobody has signed it.
        with("its signature is not right", &|_| ());
        with("assets/notes.txt has no business in there", &|files| files.push(("assets/notes.txt".into(), b"?".to_vec())));
        with("assets/lakes.mosaic: ", &|files| drop(files.remove(3)));
        with("two files of the same name", &|files| files.push(files[1].clone()));
        with("assets/ice.mosaic is not what", &|files| files[4].1[1000] ^= 1);
        with("more than its budget", &|files| files[last].1.resize(LARGEST_PACKAGE, 0));
        with("more than their budget", &|files| files[last].1.resize(LARGEST_LIBRARY + 1, 0));
        with("a path of this machine", &|files| files[last].1.extend(root.as_os_str().as_encoded_bytes()));
        with("somebody is in its library who asks others", &|files| files[last].1.extend(b"atlas-live"));
        with("cannot be mapped in pages of 16 KB", &|files| files[last].1.clone_from(&other));

        for (why, from, to) in [
            ("A: package=\"org.example.atlas\"", "io.github.atlas_maps_app.atlas", "org.example.atlas"),
            ("versionCode(0x0101021b)=10, and not", "@CODE@", "10"),
            ("minSdkVersion(0x0101020c)=28", "@OLDEST@", "28"),
            // Android would do as it did for programs of that time, and later refuse it.
            ("targetSdkVersion(0x01010270)=28", "targetSdkVersion=\"36\"", "targetSdkVersion=\"28\""),
            ("version(0x01010519)=0x00400000", "\"0x401000\"", "\"0x400000\""),
            ("version(0x01010519)=0x00403000", "\"0x401000\"", "\"0x403000\""),
            ("required(0x0101028e)=false", "\"0x401000\"", "\"0x401000\" android:required=\"false\""),
            ("theme(0x01010000)=@0x01030008", "Theme.Black.NoTitleBar.Fullscreen", "Theme.Black"),
            ("and not A: android:icon(0x01010002)=@0x7f020000", " android:icon=\"@mipmap/icon\"", ""),
            // Neither the launcher nor `am start` could start it.
            ("exported(0x01010010)=false", "exported=\"true\"", "exported=\"false\""),
            ("launchMode(0x0101001d)=0", "\"singleTask\"", "\"standard\""),
            ("name(0x01010003)=\"android.intent.category.DEFAULT\"", "category.LAUNCHER", "category.DEFAULT"),
            // Android would end it for a new wallpaper, for the phone being turned, and for the night,
            ("configChanges(0x0101001f)=0x5000efff", "assetsPaths|", ""),
            ("configChanges(0x0101001f)=0xd000ef7f", "|orientation|", "|"),
            ("configChanges(0x0101001f)=0xd000edff", "|uiMode", ""),
            // and not for another density, which it would not be told.
            ("configChanges(0x0101001f)=0xd000ffff", "assetsPaths|", "assetsPaths|density|"),
            // It would look for Java, and copy the library out of the package.
            ("hasCode(0x0101000c)=true", "hasCode=\"false\"", "hasCode=\"true\""),
            ("extractNativeLibs(0x010104ea)=true", "extractNativeLibs=\"false\"", "extractNativeLibs=\"true\""),
            ("value(0x01010024)=\"atlas\"", "\"atlas_android\"", "\"atlas\""),
            // It needs no rights, and lets nobody look into it.
            ("E: uses-permission", "<application ", "<uses-permission android:name=\"android.permission.INTERNET\"/><application "),
            ("debuggable(0x0101000f)=true", "allowBackup=\"false\"", "allowBackup=\"false\" android:debuggable=\"true\""),
            // Nor is anything missing at its end.
            ("says nothing more, and not E: category", "<category android:name=\"android.intent.category.LAUNCHER\"/>", ""),
        ] {
            assert_eq!(MANIFEST.matches(from).count(), 1, "{from}");
            let made = compiled(&tools, &MANIFEST.replace(from, to), &Kind::ForEverybody.icon(), &work).unwrap();
            with(why, &|files| files[0].1.clone_from(&made[0].1));
        }

        // An icon that is not all there, or another one, or in the wrong places. A phone would show an empty one, or the other program's.
        let at = |name: &str| right.iter().position(|(file, _)| file == name).unwrap();
        let [which, back, front, list] =
            ["res/mipmap-anydpi-v26/icon.xml", "res/drawable/background.xml", "res/drawable/foreground.xml", "resources.arsc"].map(at);
        let debugs = compiled(&tools, MANIFEST, &Kind::Debug("0123abcd".into()).icon(), &work).unwrap();
        // (The paint of the bar is all that is not the same there.)
        let paint = at("res/drawable/$foreground__3.xml");
        let others: Vec<usize> = (1..debugs.len()).filter(|&i| debugs[i].1 != right[which + i - 1].1).collect();
        assert_eq!(others, [paint - which + 1]);
        let debugs = &debugs[others[0]].1;
        with("res/drawable/foreground.xml: ", &|files| drop(files.remove(front)));
        with("resources.arsc: ", &|files| drop(files.remove(list)));
        with("res/drawable/foreground.xml is not what is drawn for it", &|files| files[paint].1.clone_from(debugs));
        with("res/drawable/background.xml is not what is drawn for it", &|files| files[back].1.clone_from(&right[front].1));
        with("and not E: adaptive-icon", &|files| files[which].1.clone_from(&right[front].1));
        // Something else that has a number: Android would find it, and nobody has said what it is for. And an icon without the layer that
        // takes the colour of the wallpaper.
        let shapes = work.join("icon/res");
        let changed = |file: &str, text: &str, what: &str| {
            make_folder(shapes.join(file).parent().unwrap()).unwrap();
            write(&shapes.join(file), text.as_bytes()).unwrap();
            let [flat, linked] = ["icon.zip", "manifest.apk"].map(|name| work.join(name));
            run(tools.build("aapt2").args(["compile", "--dir"]).arg(&shapes).arg("-o").arg(&flat)).unwrap();
            let mut linking = tools.build("aapt2");
            linking.args(["link", "-I"]).arg(&tools.platform).arg("--manifest").arg(work.join("AndroidManifest.xml"));
            run(linking.arg("-o").args([&linked, &flat])).unwrap();
            atlas_gate::unzip(&read(&linked).unwrap(), what, 1 << 20).unwrap()
        };
        let longer = changed("values/more.xml", "<resources><string name=\"more\">more</string></resources>", "resources.arsc");
        with("its list of resources says type string", &|files| files[list].1.clone_from(&longer));
        let icon = fs::read_to_string(shapes.join("mipmap-anydpi-v26/icon.xml")).unwrap();
        let shorter: String = icon.split_inclusive('\n').filter(|line| !line.contains("monochrome")).collect();
        let shorter = changed("mipmap-anydpi-v26/icon.xml", &shorter, "res/mipmap-anydpi-v26/icon.xml");
        with("its icon says nothing more, and not E: monochrome", &|files| files[which].1.clone_from(&shorter));
        // What an earlier time has left in that folder does not come along.
        assert!(compiled(&tools, MANIFEST, &Kind::ForEverybody.icon(), &work).unwrap().pop().unwrap().1 == right[list].1);

        // Where files are is up to `zipalign`, which has to know how large pages can be.
        let (plain, moved) = (work.join("plain.apk"), work.join("moved.apk"));
        let mut bytes = archive(&right);
        write(&plain, &bytes).unwrap();
        refused(&plain, "cannot map");
        // (A multiple of 4 KB may be one of 16 KB by chance. Then it is none any more once a file before the
        // library is longer by 4 KB.)
        let in_small_pages = |longer: usize| {
            let mut files = right.clone();
            files[0].1.resize(right[0].1.len() + longer, 0);
            let small = work.join("small.apk");
            write(&small, &archive(&files)).unwrap();
            run(tools.build("zipalign").args(["-f", "-P", "4", "4"]).args([&small, &moved])).unwrap();
            place(&read(&moved).unwrap()) % 16_384 != 0
        };
        assert!(in_small_pages(0) || in_small_pages(4096));
        refused(&moved, "cannot map");
        bytes[8] = 8;
        write(&plain, &bytes).unwrap();
        refused(&plain, "AndroidManifest.xml is compressed");

        // Changed after it was signed, where nothing but the signature notices: in the gap before the
        // library. And where nothing should be: behind the files.
        let signed = signed(&tools, &aligned(&tools, &archive(&right), &work).unwrap(), &key(&work).unwrap()).unwrap();
        package(&root, &tools, &signed, &work).unwrap();
        let bytes = read(&signed).unwrap();
        let library = place(&bytes);
        for (why, at) in [("its signature is not right", library - 1), ("do not follow each other", library + right[last].1.len())] {
            let mut changed = bytes.clone();
            assert_eq!(changed[at], 0, "a gap");
            changed[at] = 1;
            write(&moved, &changed).unwrap();
            refused(&moved, why);
        }
    }

    /// Every one of these is a library that some phone would not load, or that would not run there.
    #[test]
    fn a_library_that_some_phone_would_not_load_is_refused() {
        let Some(tools) = tools() else { return };
        let work = folder("libraries");
        let refused = |library: &Path, why: &str| {
            let said = loads(&tools, library).expect_err(why);
            assert!(said.contains(why), "{why}: {said}");
        };
        let uses = |function: &str| format!("__attribute__((used)) static void *more(void) {{ return (void *){function}; }}\n");
        let newer = uses("AChoreographer_registerRefreshRateCallback");
        for (why, level, more, options) in [
            ("another processor", OLDEST, "", &["--target=x86_64-linux-android29"][..]),
            ("mapped in pages of 16 KB", OLDEST, "", &["-Wl,-z,max-page-size=4096"]),
            ("calls itself something else", OLDEST, "", &["-Wl,-soname,libatlas.so"]),
            ("needs libz.so", OLDEST, "", &["-Wl,--no-as-needed", "-lz"]),
            ("shows {}", OLDEST, "", &["-DANativeActivity_onCreate=onCreate", "-Dvisibility(kind)="]),
            ("shows {\"ANativeActivity_onCreate\", \"more\"}", OLDEST, "__attribute__((visibility(\"default\"))) void more(void) {}", &[]),
            // (Not every NDK packs what depends on the library's own address by itself.)
            ("does not know how to load", OLDEST, "", &["-Wl,--pack-dyn-relocs=relr", "-Wl,--no-use-android-relr-tags"]),
            ("does not have {\"AChoreographer_registerRefreshRateCallback\"}", 30, &newer, &[]),
        ] {
            refused(&linked(&tools, &work, level, more, options), why);
        }

        // Since when there is what, by the headers of the NDK.
        for (function, since) in [("AChoreographer_getInstance", 24), ("AChoreographer_postFrameCallback64", 29)] {
            let library = linked(&tools, &work, OLDEST, &uses(function), &[]);
            assert_eq!(loads(&tools, &library), Ok((2, since)), "{function}");
        }

        // What is locked fills whole pages. Here it is said to end 4 KB before that.
        let library = linked(&tools, &work, OLDEST, "", &["-Wl,-z,common-page-size=16384"]);
        assert!(loads(&tools, &library).is_ok());
        let mut bytes = read(&library).unwrap();
        let headers = (0..usize::from(bytes[56])).map(|i| 64 + 56 * i);
        let locked = headers.into_iter().find(|&at| bytes[at..at + 4] == [0x52, 0xe5, 0x74, 0x64]).expect("GNU_RELRO");
        let size = u64::from_le_bytes(bytes[locked + 40..locked + 48].try_into().unwrap());
        bytes[locked + 40..locked + 48].copy_from_slice(&(size - 0x1000).to_le_bytes());
        write(&library, &bytes).unwrap();
        refused(&library, "locks what it writes to");
    }
}
