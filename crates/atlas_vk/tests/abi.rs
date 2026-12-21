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
