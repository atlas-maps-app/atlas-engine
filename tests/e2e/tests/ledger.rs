//! Guards on the repository itself.
//!
//! * The test ledger is append-only: a test that ever passed on `main` must
//!   keep existing. Deleting or renaming one fails here until `LEDGER.txt` is
//!   edited by hand, which reviewers are told to refuse (see CLAUDE.md).
//! * No external dependencies, ever.
//! * Generated SPIR-V must match the shader sources.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("workspace root")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.filter_map(Result::ok) {
        let p = e.path();
        let name = e.file_name();
        if p.is_dir() {
            if name != "target" && name != ".git" {
                rust_files(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Every `#[test]` function in the workspace as "relative/path.rs::name".
fn tests_in_tree() -> BTreeSet<String> {
    let root = root();
    let mut files = Vec::new();
    for dir in ["crates", "tests", "xtask"] {
        rust_files(&root.join(dir), &mut files);
    }
    let mut out = BTreeSet::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("read source");
        let rel = file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let mut pending = false;
        for line in text.lines() {
            let t = line.trim();
            if t == "#[test]" {
                pending = true;
            } else if pending && !t.starts_with("#[") && !t.starts_with("//") {
                if let Some(rest) = t.strip_prefix("fn ")
                    && let Some(name) = rest.split('(').next()
                {
                    out.insert(format!("{rel}::{}", name.trim()));
                }
                pending = false;
            }
        }
    }
    out
}

#[test]
fn e2e_test_ledger_is_append_only() {
    let ledger_path = root().join("tests/e2e/LEDGER.txt");
    let text = std::fs::read_to_string(&ledger_path).unwrap_or_default();
    let ledger: BTreeSet<String> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect();
    let tree = tests_in_tree();
    assert!(tree.len() >= 40, "test discovery is broken: found {} tests", tree.len());

    let new: Vec<&String> = tree.difference(&ledger).collect();
    if std::env::var_os("ATLAS_LEDGER_UPDATE").is_some() && !new.is_empty() {
        // Append only: existing lines are never rewritten.
        let mut appended = text.clone();
        if !appended.is_empty() && !appended.ends_with('\n') {
            appended.push('\n');
        }
        for t in &new {
            appended.push_str(t);
            appended.push('\n');
        }
        std::fs::write(&ledger_path, appended).expect("write ledger");
    } else {
        assert!(
            new.is_empty(),
            "tests not yet in the ledger (run `ATLAS_LEDGER_UPDATE=1 cargo test -p e2e --test ledger`):\n  {}",
            new.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n  ")
        );
    }

    let gone: Vec<&String> = ledger.difference(&tree).collect();
    assert!(
        gone.is_empty(),
        "tests were deleted or renamed. Established tests are never removed; restore them:\n  {}",
        gone.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n  ")
    );
}

#[test]
fn e2e_no_external_dependencies() {
    // Cargo.lock lists every package in the build. Each must be a workspace
    // member: no registry, no git sources.
    let lock = std::fs::read_to_string(root().join("Cargo.lock")).expect("Cargo.lock must be checked in");
    let packages = lock.matches("[[package]]").count();
    assert!(packages >= 12, "Cargo.lock looks wrong: {packages} packages");
    for line in lock.lines() {
        assert!(!line.trim_start().starts_with("source ="), "external dependency in Cargo.lock: {line}");
        assert!(!line.trim_start().starts_with("checksum ="), "external dependency in Cargo.lock: {line}");
    }
    // And every manifest only uses path/workspace dependencies.
    let root = root();
    let mut manifests = vec![root.join("Cargo.toml"), root.join("xtask/Cargo.toml"), root.join("tests/e2e/Cargo.toml")];
    for e in std::fs::read_dir(root.join("crates")).unwrap().filter_map(Result::ok) {
        manifests.push(e.path().join("Cargo.toml"));
    }
    for m in manifests {
        let text = std::fs::read_to_string(&m).unwrap_or_else(|e| panic!("{}: {e}", m.display()));
        for line in text.lines().map(str::trim) {
            for forbidden in ["version = \"", "git = ", "registry = "] {
                if line.contains(forbidden) && !line.starts_with("version = \"0.1.0\"") && !line.starts_with("rust-version") {
                    panic!("{}: dependency that is not a path dependency: {line}", m.display());
                }
            }
        }
    }
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[test]
fn e2e_generated_spirv_matches_shader_sources() {
    use atlas_globe::shaders_gen::*;
    let root = root();
    let hash = |name: &str| fnv1a64(&std::fs::read(root.join("shaders").join(name)).expect("shader source"));
    assert_eq!(hash("globe.vert"), GLOBE_VERT_SOURCE_FNV, "globe.vert changed: run `cargo run -p xtask -- shaders`");
    assert_eq!(hash("globe.frag"), GLOBE_FRAG_SOURCE_FNV, "globe.frag changed: run `cargo run -p xtask -- shaders`");
    for spv in [&GLOBE_VERT[..], &GLOBE_FRAG[..]] {
        assert_eq!(spv[0], 0x0723_0203, "SPIR-V magic");
        assert_eq!(spv[1] >> 16, 1, "SPIR-V major version");
        assert!(spv.len() > 100);
    }
}
