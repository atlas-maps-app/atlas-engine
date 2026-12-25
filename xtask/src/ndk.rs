//! `abi`, for Android: whether `atlas_window` declares the NDK as its headers do. The NDK's own
//! compiler is asked, for the oldest Android that the program runs on. It only looks at the
//! types; nothing is linked and nothing is run.

use super::{c_pointer_to, c_type, find_in_ndk};
use atlas_window::ndk::{OLDEST, table};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const HEADERS: [&str; 25] = [
    "stddef.h",
    "stdint.h",
    "stdlib.h",
    "dlfcn.h",
    "fcntl.h",
    "jni.h",
    "signal.h",
    "spawn.h",
    "sys/syscall.h",
    "sys/wait.h",
    "time.h",
    "ucontext.h",
    "unistd.h",
    "android/native_activity.h",
    "android/looper.h",
    "android/input.h",
    "android/keycodes.h",
    "android/native_window.h",
    "android/window.h",
    "android/asset_manager.h",
    "android/configuration.h",
    "android/choreographer.h",
    "android/log.h",
    "android/thermal.h",
    "sys/system_properties.h",
];

/// What our structures are called there, if it is something else.
const NAMES: [(&str, &str); 5] = [
    ("Action", "struct sigaction"),
    ("Calendar", "struct tm"),
    ("JNIInvokeInterface", "struct JNIInvokeInterface"),
    ("JNINativeInterface", "struct JNINativeInterface"),
    ("Pause", "struct timespec"),
];

/// The NDK's compiler for C.
pub fn clang() -> PathBuf {
    find_in_ndk("toolchains/llvm/prebuilt/*/bin", "clang").expect("no clang: install the Android NDK or set ANDROID_NDK_HOME")
}

/// Which NDK it is, for the record.
fn revision(clang: &Path) -> String {
    let properties = clang.ancestors().map(|dir| dir.join("source.properties")).find(|file| file.is_file());
    let text = properties.and_then(|file| fs::read_to_string(file).ok()).unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("Pkg.Revision = ")).unwrap_or("unknown").to_string()
}

/// `fn(A, B) -> R` as C: a pointer to such a function, called `name`.
fn pointer(signature: &str, name: &str) -> String {
    let inner = signature.strip_prefix("fn(").unwrap_or_else(|| panic!("not a signature: {signature}"));
    let (args, ret) = match inner.rsplit_once(") -> ") {
        Some((args, ret)) => (args, argument(ret)),
        None => (inner.strip_suffix(')').expect("`)` at the end"), "void".to_string()),
    };
    let args: Vec<String> = args.split(',').filter(|a| !a.trim().is_empty()).map(argument).collect();
    format!("{ret} (*{name})({})", if args.is_empty() { "void".to_string() } else { args.join(", ") })
}

/// A type of Rust as C. The names of callbacks are those of the headers.
fn argument(rust: &str) -> String {
    let rust = rust.trim();
    match rust.strip_prefix("Option<").and_then(|r| r.strip_suffix('>')) {
        Some(callback) => callback.to_string(),
        None => c_type(rust),
    }
}

/// The C program that compiles if a line of the table is right.
fn probe(lines: &[String]) -> String {
    let mut c = String::new();
    for header in HEADERS {
        writeln!(c, "#include <{header}>").unwrap();
    }
    for (ours, theirs) in NAMES {
        writeln!(c, "typedef {theirs} {ours};").unwrap();
    }
    for (n, line) in lines.iter().enumerate() {
        let (kind, rest) = line.split_once(' ').expect("kind and name");
        let (name, what) = rest.split_once(' ').expect("name and what it is");
        let place = || name.split_once('.').expect("Struct.field");
        match kind {
            "sig" => writeln!(c, "__attribute__((unused)) static {} = {name};", pointer(what, &format!("sig_{n}"))),
            "later" => {
                let (_, signature) = what.split_once(' ').expect("level and signature");
                writeln!(c, "__attribute__((unused)) static {} = {name};", pointer(signature, &format!("sig_{n}")))
            }
            // The header's name for the type, set to a pointer of the type that is declared.
            "callback" => writeln!(c, "__attribute__((unused)) static const {name} callback_{n} = ({})0;", pointer(what, "")),
            "size" => writeln!(c, "_Static_assert(sizeof({name}) == {what}, \"{line}\");"),
            "align" => writeln!(c, "_Static_assert(_Alignof({name}) == {what}, \"{line}\");"),
            "off" => writeln!(c, "_Static_assert(offsetof({}, {}) == {what}, \"{line}\");", place().0, place().1),
            "const" => writeln!(c, "_Static_assert((long long)({name}) == {what}LL, \"{line}\");"),
            "field" => {
                // A pointer to the field, set to a pointer to what it is declared to be.
                let of = |callback: &str| callback.strip_prefix("unsafe extern \"C\" ").map(|signature| pointer(signature, "*p"));
                let declared = what.strip_prefix("Option<").and_then(|w| w.strip_suffix('>')).and_then(of);
                let declared = declared.unwrap_or_else(|| c_pointer_to(what));
                let (holder, field) = place();
                writeln!(c, "__attribute__((unused)) static void field_{n}({holder} *s) {{ {declared} = &s->{field}; (void)p; }}")
            }
            other => panic!("what is `{other}`? {line}"),
        }
        .unwrap();
    }
    c
}

/// Whether the compiler has nothing against it, for a version of Android.
fn compiles(clang: &Path, dir: &Path, level: u32, lines: &[String], quiet: bool) -> bool {
    let file = dir.join("ndk.c");
    fs::write(&file, probe(lines)).expect("write the probe");
    let mut cmd = Command::new(clang);
    cmd.arg(format!("--target=aarch64-linux-android{level}")).args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"]);
    if quiet {
        cmd.stderr(Stdio::null());
    }
    cmd.arg(&file).status().expect("start the NDK's clang").success()
}

/// A table with one mistake in it, for each kind of mistake there is. One that is accepted
/// makes the whole check worthless.
fn mistakes(lines: &[String]) -> Vec<(&'static str, Vec<String>)> {
    let with = |what: &'static str, kind: &str, change: &dyn Fn(&str) -> Option<String>| {
        let mut wrong = lines.to_vec();
        let line = wrong.iter_mut().filter(|l| l.starts_with(kind)).find_map(|l| change(l).map(|new| *l = new));
        assert!(line.is_some(), "nothing to try this with: {what}");
        (what, wrong)
    };
    let next = |line: &str| {
        let (what, number) = line.rsplit_once(' ')?;
        Some(format!("{what} {}", number.parse::<i64>().ok()? + 1))
    };
    let swap = |line: &str, from: &str, to: &str| line.contains(from).then(|| line.replacen(from, to, 1));
    vec![
        with("an argument too few", "sig ", &|l| swap(l, ", i32)", ")").or(swap(l, ", c_int)", ")"))),
        with("an argument of twice the size", "sig ", &|l| swap(l, ", c_int", ", i64")),
        with("a result with a point where there is none", "sig ", &|l| swap(l, "-> i32", "-> f32")),
        with("a pointer to something else", "sig ", &|l| swap(l, "*mut ANativeWindow", "*mut AInputQueue")),
        with("a function that writes to what is only lent", "sig ", &|l| swap(l, "*const AInputEvent", "*mut AInputEvent")),
        with("a callback that returns nothing", "callback ", &|l| swap(l, " -> c_int", "")),
        with("a callback of the activity with one argument less", "field ", &|l| swap(l, ", c_int)", ")")),
        with("a field of another kind", "field ", &|l| swap(l, "*mut AAssetManager", "*mut AInputQueue")),
        with("a field in another place", "off ", &next),
        with("a structure of another size", "size ", &next),
        with("a register in another place", "off ucontext_t.", &next),
        with("another place in Java's table of functions", "off JNINativeInterface.", &|l| {
            let (what, place) = l.rsplit_once(' ')?;
            Some(format!("{what} {}", place.parse::<i64>().ok()? + 8))
        }),
        with("a function of Java's that takes something else", "field JNINativeInterface.", &|l| swap(l, ", jclass", ", i32")),
        with("something of another size in what only the system makes", "size ((", &next),
        with("another value", "const ", &next),
        // It is there from Android 11 on: declared as if it were always, the program would not
        // even be loaded by Android 10.
        with("a function that the oldest Android does not have", "later ", &|l| {
            let (name, rest) = l.strip_prefix("later ")?.split_once(' ')?;
            Some(format!("sig {name} {}", rest.split_once(' ')?.1))
        }),
    ]
}

/// Checks the declarations and writes down what was accepted.
pub fn check(root: &Path) {
    let clang = clang();
    let dir = root.join("target/xtask-abi");
    fs::create_dir_all(&dir).expect("create the folder for the probe");
    let lines = table();
    let (later, always): (Vec<String>, Vec<String>) = lines.iter().cloned().partition(|l| l.starts_with("later "));
    if !compiles(&clang, &dir, OLDEST, &always, false) {
        eprintln!("abi: the NDK's headers have something else than crates/atlas_window/src/ndk.rs (see above)");
        std::process::exit(1);
    }
    // What is not in every Android says from which one on.
    for line in &later {
        let level: u32 = line.split(' ').nth(2).and_then(|l| l.parse().ok()).expect("a level");
        assert!(level > OLDEST, "{line}: there is no need to look for it at run time");
        for (at, expected) in [(level - 1, false), (level, true)] {
            let found = compiles(&clang, &dir, at, std::slice::from_ref(line), !expected);
            assert_eq!(found, expected, "the headers for Android {at}: {line}");
        }
    }
    let wrong = mistakes(&lines);
    for (what, table) in &wrong {
        let table: Vec<String> = table.iter().filter(|l| !l.starts_with("later ")).cloned().collect();
        assert!(!compiles(&clang, &dir, OLDEST, &table, true), "the compiler has nothing against {what}: the check is void");
    }
    let mut text = format!(
        "# Each line was accepted by the compiler of the NDK (revision {}) as what its headers have,\n\
         # for API level {OLDEST}; what is there only later, for the level it names.\n\
         # Regenerate: cargo run -p xtask -- abi\n",
        revision(&clang)
    );
    lines.iter().for_each(|line| writeln!(text, "{line}").unwrap());
    let dest = root.join("crates/atlas_window/abi/ndk.txt");
    fs::create_dir_all(dest.parent().expect("a folder")).expect("create abi/");
    fs::write(&dest, text).expect("write ndk.txt");
    println!("abi: wrote {} ({} lines, {} mistakes rejected)", dest.display(), lines.len(), wrong.len());
}
