//! The Rust declarations must agree, entry for entry, with what a C compiler
//! computes from the real `vulkan_core.h`. `abi/expected.txt` is that output
//! (regenerate with `cargo run -p xtask -- abi`).
#![cfg(feature = "abi-table")]

use std::collections::BTreeMap;

#[test]
fn e2e_vk_abi_matches_c_header() {
    // Layouts in expected.txt are for 64-bit targets (LP64), the only ones the
    // engine supports.
    assert_eq!(core::mem::size_of::<usize>(), 8);

    let expected: BTreeMap<String, u64> = include_str!("../abi/expected.txt")
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (key, value) = l.rsplit_once(' ').expect("malformed line");
            (key.to_string(), value.parse::<u64>().expect("malformed value"))
        })
        .collect();
    let actual: BTreeMap<String, u64> = atlas_vk::abi_table().into_iter().collect();

    assert!(expected.len() > 400, "expected.txt looks truncated: {} entries", expected.len());
    let mut problems = Vec::new();
    for (k, v) in &actual {
        match expected.get(k) {
            None => problems.push(format!("not in expected.txt (run `cargo run -p xtask -- abi`): {k}")),
            Some(e) if e != v => problems.push(format!("{k}: rust = {v}, C = {e}")),
            _ => {}
        }
    }
    for k in expected.keys() {
        if !actual.contains_key(k) {
            problems.push(format!("in expected.txt but no longer declared in Rust: {k}"));
        }
    }
    assert!(problems.is_empty(), "Vulkan ABI mismatch:\n{}", problems.join("\n"));
}

/// Struct layouts are not the whole ABI: a command declared with a missing
/// argument or a wrong width is undefined behaviour at the first call.
/// `abi/signatures.txt` lists every declaration that a C compiler accepted as
/// the header's `PFN_` type; the declarations in the crate must be exactly
/// those, so an edit without re-verification fails here.
#[test]
fn e2e_vk_signatures_match_c_header() {
    let verified: BTreeMap<&str, &str> = include_str!("../abi/signatures.txt")
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| l.strip_prefix("sig ").expect("malformed line").split_once(' ').expect("malformed line"))
        .collect();
    let declared = atlas_vk::abi_signatures();
    assert!(declared.len() >= 60, "command tables look truncated: {} commands", declared.len());
    let mut problems = Vec::new();
    for (name, sig) in &declared {
        match verified.get(name.as_str()) {
            None => problems.push(format!("never verified (run `cargo run -p xtask -- abi`): {name}")),
            Some(v) if v != sig => problems.push(format!("{name}: declared `{sig}`, verified `{v}`")),
            _ => {}
        }
    }
    for name in verified.keys() {
        if !declared.iter().any(|(n, _)| n == name) {
            problems.push(format!("in signatures.txt but no longer declared in Rust: {name}"));
        }
    }
    assert!(problems.is_empty(), "Vulkan command signatures changed since they were verified:\n{}", problems.join("\n"));
}

/// Sizes and offsets are blind to the kind of a field: a `float` declared as
/// `u32`, a pointer declared as a handle, `*const f32` declared as
/// `*const u64` all have the layout of the real thing. `abi/fields.txt` lists
/// the type of every field as a C compiler accepted it; the declarations in
/// the crate must be exactly those.
#[test]
fn e2e_vk_field_types_match_c_header() {
    let verified: BTreeMap<&str, &str> = include_str!("../abi/fields.txt")
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| l.strip_prefix("field ").expect("malformed line").split_once(' ').expect("malformed line"))
        .collect();
    let declared = atlas_vk::abi_field_types();
    assert!(declared.len() >= 300, "structure tables look truncated: {} fields", declared.len());
    let mut problems = Vec::new();
    for (key, ty) in &declared {
        match verified.get(key.as_str()) {
            None => problems.push(format!("never verified (run `cargo run -p xtask -- abi`): {key}")),
            Some(v) if v != ty => problems.push(format!("{key}: declared `{ty}`, verified `{v}`")),
            _ => {}
        }
    }
    for key in verified.keys() {
        if !declared.iter().any(|(k, _)| k == key) {
            problems.push(format!("in fields.txt but no longer declared in Rust: {key}"));
        }
    }
    assert!(problems.is_empty(), "Vulkan field types changed since they were verified:\n{}", problems.join("\n"));
}
