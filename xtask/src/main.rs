//! Developer tasks. Nothing here ships: the engine builds with `cargo` alone.
//!
//!   cargo run -p xtask -- shaders   compile shaders/*.{vert,frag} into Rust source
//!   cargo run -p xtask -- abi       regenerate the Vulkan ABI truth table from the C header
//!   cargo run -p xtask -- android   type-check the engine for aarch64 Android
//!   cargo run -p xtask -- ci        everything a change must pass
//!
//! `shaders` and `abi` need tools from the Android NDK (glslc, spirv-val,
//! vulkan_core.h) or equivalents named by ATLAS_GLSLC / ATLAS_SPIRV_VAL /
//! ATLAS_VULKAN_INCLUDE. Their *outputs* are checked in.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().expect("workspace root").to_path_buf();
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("shaders") => shaders(&root),
        Some("abi") => abi(&root),
        Some("android") => android(&root),
        Some("ci") => {
            run(Command::new("cargo").current_dir(&root).args(["test", "--workspace"]));
            run(Command::new("cargo").current_dir(&root).args(["build", "--release", "-p", "atlas_app"]));
            android(&root);
            println!("ci: all green");
        }
        _ => {
            eprintln!("usage: cargo run -p xtask -- <shaders|abi|android|ci>");
            std::process::exit(2);
        }
    }
}

fn run(cmd: &mut Command) {
    let status = cmd.status().unwrap_or_else(|e| panic!("cannot start {cmd:?}: {e}"));
    if !status.success() {
        eprintln!("failed: {cmd:?}");
        std::process::exit(1);
    }
}

fn ndk_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for var in ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"] {
        if let Ok(v) = env::var(var) {
            out.push(PathBuf::from(v));
        }
    }
    let mut sdk_dirs = Vec::new();
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Ok(v) = env::var(var) {
            sdk_dirs.push(PathBuf::from(v));
        }
    }
    if let Ok(home) = env::var("HOME") {
        sdk_dirs.push(Path::new(&home).join("Library/Android/sdk"));
        sdk_dirs.push(Path::new(&home).join("Android/Sdk"));
    }
    for sdk in sdk_dirs {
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

/// (source file, Rust identifier, generated module of the owning crate)
const SHADERS: &[(&str, &str, &str)] = &[
    ("globe.vert", "GLOBE_VERT", "crates/atlas_globe/src/shaders_gen.rs"),
    ("globe.frag", "GLOBE_FRAG", "crates/atlas_globe/src/shaders_gen.rs"),
];

fn shaders(root: &Path) {
    let glslc = tool("ATLAS_GLSLC", "glslc");
    let spirv_val = tool("ATLAS_SPIRV_VAL", "spirv-val");
    let tmp = root.join("target/xtask-shaders");
    fs::create_dir_all(&tmp).expect("create temp dir");

    let mut outputs: Vec<(&str, String)> = Vec::new();
    for &(file, ident, dest) in SHADERS {
        let src_path = root.join("shaders").join(file);
        let src = fs::read(&src_path).unwrap_or_else(|e| panic!("{}: {e}", src_path.display()));
        let spv_path = tmp.join(format!("{file}.spv"));
        run(Command::new(&glslc).args(["--target-env=vulkan1.1", "-O", "-Werror", "-o"]).arg(&spv_path).arg(&src_path));
        run(Command::new(&spirv_val).args(["--target-env", "vulkan1.1"]).arg(&spv_path));
        let bytes = fs::read(&spv_path).expect("read spv");
        assert!(bytes.len() % 4 == 0 && bytes.len() >= 20, "bad SPIR-V size");
        let words: Vec<u32> = bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        assert_eq!(words[0], 0x0723_0203, "bad SPIR-V magic");

        let mut text = String::new();
        writeln!(text, "/// FNV-1a 64 of `shaders/{file}`; a test fails when the source changes without regenerating.").unwrap();
        writeln!(text, "pub const {ident}_SOURCE_FNV: u64 = 0x{:016x};", fnv1a64(&src)).unwrap();
        writeln!(text, "/// SPIR-V of `shaders/{file}` ({} bytes).", bytes.len()).unwrap();
        writeln!(text, "pub static {ident}: [u32; {}] = [", words.len()).unwrap();
        for chunk in words.chunks(8) {
            let line: Vec<String> = chunk.iter().map(|w| format!("0x{w:08x}")).collect();
            writeln!(text, "    {},", line.join(", ")).unwrap();
        }
        writeln!(text, "];\n").unwrap();
        println!("shaders: {file} -> {} bytes of SPIR-V", bytes.len());

        match outputs.iter_mut().find(|(d, _)| *d == dest) {
            Some((_, t)) => t.push_str(&text),
            None => outputs.push((dest, text)),
        }
    }
    for (dest, body) in outputs {
        let header = "// @generated by `cargo run -p xtask -- shaders`. Do not edit.\n#![allow(clippy::unreadable_literal)]\n\n";
        fs::write(root.join(dest), format!("{header}{}", body.trim_end().to_string() + "\n")).expect("write generated shaders");
        println!("shaders: wrote {dest}");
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

    let mut c = String::from("#include <stdio.h>\n#include <stddef.h>\n#include <vulkan/vulkan_core.h>\nint main(void) {\n");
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
    let cc = env::var("CC").unwrap_or_else(|_| "cc".into());
    run(Command::new(cc).arg("-std=c11").arg("-I").arg(&inc).arg("-o").arg(&exe).arg(&c_path));
    let out = Command::new(&exe).output().expect("run probe");
    assert!(out.status.success(), "probe failed");
    let header_version = fs::read_to_string(include.join("vulkan/vulkan_core.h"))
        .ok()
        .and_then(|h| h.lines().find(|l| l.starts_with("#define VK_HEADER_VERSION ")).map(|l| l.trim().to_string()))
        .unwrap_or_default();
    let text = format!(
        "# Produced by a C compiler from vulkan_core.h ({header_version}), LP64.\n# Regenerate: cargo run -p xtask -- abi\n{}",
        String::from_utf8(out.stdout).expect("utf8")
    );
    let dest = root.join("crates/atlas_vk/abi/expected.txt");
    fs::write(&dest, &text).expect("write expected.txt");
    println!("abi: wrote {} ({} entries)", dest.display(), text.lines().count() - 2);
}

fn android(root: &Path) {
    // Type-checks every engine crate for 64-bit ARM Android. No linker or NDK
    // needed for `check`; needs `rustup target add aarch64-linux-android`.
    run(Command::new("cargo").current_dir(root).args([
        "check",
        "--target",
        "aarch64-linux-android",
        "-p",
        "atlas_engine",
        "-p",
        "atlas_app",
    ]));
    println!("android: aarch64-linux-android type-checks");
}
