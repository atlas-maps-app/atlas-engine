//! Guards on the repository itself.
//!
//! * The test ledger is append-only: a test that ever passed on `main` must
//!   keep existing. Deleting or renaming one fails here until `LEDGER.txt` is
//!   edited by hand, which reviewers are told to refuse (see CLAUDE.md), and
//!   which `xtask ci` refuses too: it compares the ledger with git.
//! * A test in the ledger is one that cargo builds and runs, and the ledger
//!   records a hash of its code: nobody can silence, empty or loosen a test
//!   without a line in the ledger's diff.
//! * No external dependencies, ever.
//! * Generated SPIR-V must match the shader sources.
#![forbid(unsafe_code)]

use e2e::source::{self, Attribute, Token, attribute, files, group_end, is_crate_root, lex, package_dirs, root};
use std::collections::{BTreeMap, BTreeSet};

/// Conditions other than `cfg(test)` that may stand above tests, as
/// `#![cfg(…)]` of the file or `#[cfg(…)]` of a module declared in it, each
/// with the reason why the tests are built all the same.
const ALLOWED_CFGS: &[(&str, &str)] = &[
    // atlas_vk is its own dev-dependency with this feature on, so its tests
    // cannot be built without it. `xtask ci` checks that they ran.
    ("crates/atlas_vk/tests/abi.rs", "cfg(feature=\"abi-table\")"),
    // Cocoa exists on a Mac only, and so do the tests inside its module.
    // `xtask tests` on another platform does not ask for them (`only_on_a_mac`).
    ("crates/atlas_window/src/lib.rs", "cfg(all(target_os=\"macos\",target_arch=\"aarch64\"))"),
];

/// How the root of a crate begins that has no standard library where it ships, and has it in its tests. In
/// a build for tests nothing is left of this line, so it cannot keep any from running. Only this very line.
const NO_STD: &str = "cfg_attr(not(test),no_std)";

/// What the sources say about tests. The rule is textual and strict: a test is
///
/// ```text
/// #[test]
/// fn name() { … }
/// ```
///
/// with no attributes other than `should_panic`, `allow` and `expect`, directly
/// in a file or in (nested) `mod` blocks whose only attributes are
/// `#[cfg(test)]`, `allow` and `expect`, in a file that `mod` declarations of
/// the same kind reach from a crate root. Everything else that carries
/// `#[test]`, and `ignore` in any attribute, is a problem.
///
/// Not visible here: a target switched off in Cargo.toml, a test made by a
/// macro from another file, a doc-test. The first two are caught by `xtask ci`,
/// which compares the ledger with what ran.
#[derive(Debug, Default)]
struct Tree {
    /// "path/file.rs::name" and the hash of the test's code.
    tests: BTreeMap<String, u64>,
    /// "path/file.rs::<helpers>" and the hash of everything else in a file
    /// that exists for tests: tolerances, tables, helper functions, shared
    /// references. A loosened tolerance is a line in the ledger's diff too.
    helpers: BTreeMap<String, u64>,
    problems: Vec<String>,
}

/// Files that exist for tests only.
fn is_test_support(file: &str) -> bool {
    file.starts_with("tests/") || file.contains("/tests/")
}

/// The tokens of a file that belong to no `#[test]` function.
fn without_tests<'a>(tokens: &[Token<'a>]) -> Result<Vec<Token<'a>>, String> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i < tokens.len() {
        let (start, mut is_test) = (i, false);
        while let Some(a) = attribute(tokens, i)? {
            is_test |= !a.inner && a.text() == "test";
            i = a.end;
        }
        if is_test {
            while i < tokens.len() && !tokens[i].is("{") {
                i = if tokens[i].is("(") || tokens[i].is("[") { group_end(tokens, i)? } else { i + 1 };
            }
            i = if i < tokens.len() { group_end(tokens, i)? } else { i };
        } else {
            i = i.max(start + 1);
            out.extend_from_slice(&tokens[start..i]);
        }
    }
    Ok(out)
}

struct Scanner<'a> {
    sources: &'a BTreeMap<String, String>,
    tree: Tree,
    /// Files reached from a crate root, with the tests found in each.
    reached: BTreeMap<String, usize>,
}

fn scan(sources: &BTreeMap<String, String>, roots: &[String]) -> Result<Tree, String> {
    let mut s = Scanner { sources, tree: Tree::default(), reached: BTreeMap::new() };
    for file in roots {
        s.file(file, source::parent(file), None)?;
    }
    for (file, text) in sources {
        let tokens = lex(text).map_err(|e| format!("{file}: {e}"))?;
        if is_test_support(file) {
            let helpers = without_tests(&tokens).map_err(|e| format!("{file}: {e}"))?;
            s.tree.helpers.insert(format!("{file}::<helpers>"), code_hash(&helpers));
        }
        let mut marked = 0;
        for i in 0..tokens.len() {
            let Some(a) = attribute(&tokens, i).map_err(|e| format!("{file}: {e}"))? else { continue };
            marked += usize::from(a.text() == "test");
            if a.mentions("ignore") {
                s.tree.problems.push(format!("{file}:{}: `#[{}]`: established tests always run", tokens[i].line, a.text()));
            }
        }
        match s.reached.get(file) {
            None if marked > 0 => {
                s.tree.problems.push(format!("{file}: has {marked} tests but no crate root leads to it: it is never compiled"))
            }
            Some(&found) if found != marked => {
                s.tree
                    .problems
                    .push(format!("{file}: {marked} `#[test]`s, but only {found} directly in a module (none may come from a macro)"));
            }
            _ => {}
        }
    }
    Ok(s.tree)
}

impl Scanner<'_> {
    /// `dir` is where the file's child modules live.
    fn file(&mut self, file: &str, dir: &str, silenced: Option<String>) -> Result<(), String> {
        if self.reached.contains_key(file) {
            return Ok(());
        }
        let text = self.sources.get(file).ok_or_else(|| format!("{file}: no such source"))?;
        let tokens = lex(text).map_err(|e| format!("{file}: {e}"))?;
        self.reached.insert(file.to_string(), 0);
        self.items(file, dir, &tokens, silenced).map_err(|e| format!("{file}: {e}"))
    }

    /// The items of one module. `silenced` names what may keep it from being
    /// compiled.
    fn items(&mut self, file: &str, dir: &str, tokens: &[Token], mut silenced: Option<String>) -> Result<(), String> {
        let mut i = 0;
        while i < tokens.len() {
            let start = i;
            let mut attributes: Vec<Attribute> = Vec::new();
            while let Some(a) = attribute(tokens, i)? {
                i = a.end;
                if !a.inner {
                    attributes.push(a);
                } else if (a.is("cfg") || a.is("cfg_attr")) && a.text() != NO_STD && !ALLOWED_CFGS.contains(&(file, a.text().as_str())) {
                    silenced = Some(format!("#![{}]", a.text()));
                }
            }
            let is = |i: usize, text: &str| tokens.get(i).is_some_and(|t| t.is(text));
            if is(i, "pub") {
                i += 1;
                if is(i, "(") {
                    i = group_end(tokens, i)?;
                }
            }
            // The item ends with its first block, or with a semicolon.
            let mut end = i;
            while end < tokens.len() && !is(end, "{") && !is(end, ";") {
                end = if is(end, "(") || is(end, "[") { group_end(tokens, end)? } else { end + 1 };
            }
            let body = end;
            end = if is(body, "{") { group_end(tokens, body)? } else { (body + 1).min(tokens.len()) };

            let lint = |a: &Attribute| a.is("allow") || a.is("expect");
            if is(i, "mod") && body == i + 2 {
                let name = tokens[i + 1].text;
                let child = if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") };
                let harmless = |a: &&Attribute| lint(a) || a.text() == "cfg(test)" || ALLOWED_CFGS.contains(&(file, a.text().as_str()));
                let condition = attributes.iter().find(|a| !harmless(a)).map(|a| format!("#[{}] mod {name}", a.text()));
                let silenced = silenced.clone().or(condition);
                if is(body, "{") {
                    self.items(file, &child, &tokens[body + 1..end - 1], silenced)?;
                } else {
                    let candidates = [format!("{child}.rs"), format!("{child}/mod.rs")];
                    if let Some(found) = candidates.iter().find(|c| self.sources.contains_key(*c)) {
                        self.file(found, &child, silenced)?;
                    }
                }
            } else if attributes.iter().any(|a| a.text() == "test") {
                *self.reached.get_mut(file).expect("file is being scanned") += 1;
                if !is(i, "fn") || !is(body, "{") || !is(i + 2, "(") {
                    return Err(format!("line {}: `#[test]` is not followed by a plain function", tokens[start].line));
                }
                let entry = format!("{file}::{}", tokens[i + 1].text);
                let harmless = |a: &&Attribute| lint(a) || a.text() == "test" || a.is("should_panic");
                let condition = attributes.iter().find(|a| !harmless(a)).map(|a| format!("#[{}]", a.text()));
                if let Some(why) = condition.or_else(|| silenced.clone()) {
                    self.tree.problems.push(format!("{entry}: `{why}` can keep it from running"));
                }
                if self.tree.tests.insert(entry.clone(), code_hash(&tokens[start..end])).is_some() {
                    self.tree.problems.push(format!("{entry}: two tests of this name in one file"));
                }
            }
            i = end;
        }
        Ok(())
    }
}

/// Hash of code as the compiler sees it: comments and white space do not
/// count, nor does a comma before a closing bracket (rustfmt adds and removes
/// those when it wraps lines).
fn code_hash(tokens: &[Token]) -> u64 {
    let mut text = String::new();
    for (i, t) in tokens.iter().enumerate() {
        let closing = tokens.get(i + 1).is_some_and(|n| n.is(")") || n.is("]") || n.is("}"));
        if !(t.is(",") && closing) {
            text.push_str(t.text);
            text.push('\u{1f}');
        }
    }
    fnv1a64(text.as_bytes())
}

/// Every test of the ledger with its newest recorded hash. A line is
/// `file::name` or `file::name @ hash`; parallel branches append to the file
/// and git keeps the lines of both, so lines may repeat and come in any order,
/// and the last hash of a test is the current one.
fn parse_ledger(text: &str) -> Result<BTreeMap<String, Option<u64>>, String> {
    let mut out: BTreeMap<String, Option<u64>> = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (entry, hash) = match line.split_once(" @ ") {
            Some((entry, hex)) if hex.len() == 16 => (entry, Some(u64::from_str_radix(hex, 16).map_err(|e| format!("`{line}`: {e}"))?)),
            Some(_) => return Err(format!("`{line}`: the hash is not 16 hexadecimal digits")),
            None => (line, None),
        };
        if !entry.contains(".rs::") || entry.contains(char::is_whitespace) {
            return Err(format!("`{line}` is not `file.rs::test`"));
        }
        let newest = out.entry(entry.to_string()).or_default();
        *newest = hash.or(*newest);
    }
    Ok(out)
}

/// The lines the ledger lacks: tests it does not list, and tests whose code is
/// not the code it recorded last.
fn missing_lines(ledger: &BTreeMap<String, Option<u64>>, tree: &Tree) -> Vec<String> {
    let all = tree.tests.iter().chain(&tree.helpers);
    let outdated = all.filter(|(entry, hash)| ledger.get(*entry).copied().flatten() != Some(**hash));
    outdated.map(|(entry, hash)| format!("{entry} @ {hash:016x}")).collect()
}

/// Every test in the workspace. All of its Rust files are looked at, wherever
/// they are.
fn tests_in_tree() -> Tree {
    let root = root();
    let all = files(&root, &|_| true);
    let read = |f: &String| std::fs::read_to_string(root.join(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
    let sources: BTreeMap<String, String> = all.iter().filter(|f| f.ends_with(".rs")).map(|f| (f.clone(), read(f))).collect();
    let mut roots = Vec::new();
    for dir in package_dirs(&root, &all) {
        let manifest = read(&format!("{dir}/Cargo.toml"));
        roots.extend(sources.keys().filter(|f| is_crate_root(&dir, f, &manifest)).cloned());
    }
    scan(&sources, &roots).unwrap_or_else(|e| panic!("cannot tell which tests exist: {e}"))
}

#[test]
fn e2e_test_ledger_is_append_only() {
    let ledger_path = root().join("tests/e2e/LEDGER.txt");
    let text = std::fs::read_to_string(&ledger_path).unwrap_or_default();
    let ledger = parse_ledger(&text).unwrap_or_else(|e| panic!("tests/e2e/LEDGER.txt: {e}"));
    let tree = tests_in_tree();
    assert!(tree.tests.len() >= 40, "test discovery is broken: found {} tests", tree.tests.len());
    assert!(tree.problems.is_empty(), "tests that may not run (see `Tree` in this file for the rule):\n  {}", tree.problems.join("\n  "));

    let missing = missing_lines(&ledger, &tree);
    if std::env::var_os("ATLAS_LEDGER_UPDATE").is_some() && !missing.is_empty() {
        // Append only: existing lines are never rewritten.
        let mut appended = text.clone();
        if !appended.is_empty() && !appended.ends_with('\n') {
            appended.push('\n');
        }
        for line in &missing {
            appended.push_str(line);
            appended.push('\n');
        }
        std::fs::write(&ledger_path, appended).expect("write ledger");
    } else {
        assert!(
            missing.is_empty(),
            "tests (or helpers of tests) that are new, or whose code is not the code the ledger recorded:\n  {}\n\
             If that is intended, record it, and expect the reviewer to ask why an established test changed:\n  \
             ATLAS_LEDGER_UPDATE=1 cargo test -p e2e --test ledger",
            missing.join("\n  ")
        );
    }

    // Helpers may come and go; what tests need of them, the compiler asks for.
    let gone: BTreeSet<&String> = ledger.keys().filter(|t| !tree.tests.contains_key(*t) && !t.ends_with("::<helpers>")).collect();
    assert!(
        gone.is_empty(),
        "tests were deleted or renamed. Established tests are never removed; restore them:\n  {}",
        gone.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n  ")
    );
}

/// A tree of fixture files whose one crate root is `x/src/lib.rs`.
fn scan_fixture(files: &[(&str, &str)]) -> Tree {
    let sources = files.iter().map(|(f, s)| (f.to_string(), s.to_string())).collect();
    scan(&sources, &["x/src/lib.rs".to_string()]).unwrap()
}

#[test]
fn e2e_ledger_sees_every_way_to_silence_a_test() {
    let honest = "/// Doc.\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn a() { assert_eq!(f(), 1); }\n}\n\
                  #[test]\n#[should_panic(expected = \"x\")]\n#[allow(unused)]\npub(crate) fn b() { panic!(\"x\") }\n";
    let tree = scan_fixture(&[("x/src/lib.rs", honest)]);
    assert_eq!(tree.problems, [""; 0]);
    assert_eq!(tree.tests.keys().collect::<Vec<_>>(), ["x/src/lib.rs::a", "x/src/lib.rs::b"]);

    // Built for tests this is the same crate.
    let ships_without_std = scan_fixture(&[("x/src/lib.rs", &format!("#![cfg_attr(not(test), no_std)]\n{honest}"))]);
    assert_eq!((ships_without_std.problems, ships_without_std.tests), (vec![], tree.tests));

    // Still there for a reader, gone for cargo.
    let gone = |source: &str| {
        let tree = scan_fixture(&[("x/src/lib.rs", source)]);
        assert!(tree.tests.is_empty() && tree.problems.is_empty(), "{source}: {tree:?}");
    };
    gone("/*\n#[test]\nfn a() {}\n*/");
    gone("const S: &str = \"\n#[test]\nfn a() {}\n\";");
    gone("fn a() {}");

    let silenced = |files: &[(&str, &str)], why: &str| {
        let tree = scan_fixture(files);
        assert!(tree.problems.iter().any(|p| p.contains(why)), "expected `{why}` for {files:?}, got {:?}", tree.problems);
    };
    for (source, why) in [
        ("#[test]\n#[ignore]\nfn a() {}", "`#[ignore]`"),
        ("#[ignore = \"slow\"]\n#[test]\nfn a() {}", "`#[ignore=\"slow\"]`"),
        ("#[test]\n#[cfg_attr(all(), ignore)]\nfn a() {}", "ignore"),
        ("#[test] #[ignore] fn a() {}", "`#[ignore]`"),
        ("#[test]\n#[cfg(any())]\nfn a() {}", "`#[cfg(any())]` can keep"),
        ("#[cfg(feature = \"x\")]\nmod tests {\n#[test]\nfn a() {}\n}", "mod tests` can keep"),
        ("#[cfg(any())]\nmod outer { mod inner {\n#[test]\nfn a() {}\n} }", "mod outer` can keep"),
        ("mod tests {\n#![cfg(any())]\n#[test]\nfn a() {}\n}", "`#![cfg(any())]` can keep"),
        ("#![cfg(any())]\n#[test]\nfn a() {}", "`#![cfg(any())]` can keep"),
        ("#![cfg_attr(test, cfg(any()))]\n#[test]\nfn a() {}", "`#![cfg_attr(test,cfg(any()))]` can keep"),
        ("#![cfg_attr(test, no_std, cfg(any()))]\n#[test]\nfn a() {}", "`#![cfg_attr(test,no_std,cfg(any()))]` can keep"),
        ("#![cfg_attr(not(test), no_std)]\n#![cfg(any())]\n#[test]\nfn a() {}", "`#![cfg(any())]` can keep"),
        ("macro_rules! m { () => { #[test] fn a() {} } }", "only 0 directly in a module"),
        ("fn f() {\n#[test]\nfn a() {}\n}", "only 0 directly in a module"),
        ("mod m {\n#[test]\nfn a() {}\n}\nmod n {\n#[test]\nfn a() {}\n}", "two tests of this name"),
    ] {
        silenced(&[("x/src/lib.rs", source)], why);
    }

    // Files: reached through `mod`, silenced by the declaration, never built.
    let test = "#[test]\nfn a() {}";
    let tree = scan_fixture(&[("x/src/lib.rs", "pub mod p;\nmod q { mod r; }"), ("x/src/p/mod.rs", test), ("x/src/q/r.rs", test)]);
    assert_eq!(tree.problems, [""; 0]);
    assert_eq!(tree.tests.keys().collect::<Vec<_>>(), ["x/src/p/mod.rs::a", "x/src/q/r.rs::a"]);
    silenced(&[("x/src/lib.rs", "#[cfg(any())]\nmod p;"), ("x/src/p.rs", test)], "mod p` can keep");
    silenced(&[("x/src/lib.rs", "#[cfg(any())]\nmod p;"), ("x/src/p.rs", "mod q;"), ("x/src/p/q.rs", test)], "mod p` can keep");
    silenced(&[("x/src/lib.rs", ""), ("x/src/p.rs", test)], "never compiled");
    silenced(&[("x/src/lib.rs", "// mod p;"), ("x/src/p.rs", test)], "never compiled");
}

#[test]
fn e2e_ledger_hash_follows_the_code_not_its_formatting() {
    let hash = |source: &str| *scan_fixture(&[("x/src/lib.rs", source)]).tests.values().next().expect("one test");
    let code = "#[test]\nfn a() {\n    // Why.\n    assert_eq!(f(1, 2), \"a  b\");\n}";
    for same in [
        "#[test] fn a() { assert_eq!(f(1, 2), \"a  b\"); }",
        "/// Doc.\n#[test]\nfn a() {\n    assert_eq!(\n        f(1, 2,),\n        \"a  b\", /* new */\n    );\n}",
    ] {
        assert_eq!(hash(code), hash(same), "{same}");
    }
    for (from, to) in [
        ("    assert_eq!(f(1, 2), \"a  b\");\n", ""),
        ("f(1, 2)", "f(1, 3)"),
        ("a  b", "a b"),
        ("assert_eq", "assert_ne"),
        ("    assert", "    // assert"),
        ("    assert", "    return;\n    assert"),
        ("#[test]", "#[test]\n#[should_panic]"),
    ] {
        assert!(code.contains(from), "{from}");
        assert_ne!(hash(code), hash(&code.replace(from, to)), "{from} -> {to}");
    }
}

#[test]
fn e2e_ledger_sees_a_loosened_tolerance() {
    let file = "x/tests/a.rs";
    let helpers = |source: &str| -> Option<u64> {
        let sources = [(file.to_string(), source.to_string())].into_iter().collect();
        scan(&sources, &[file.to_string()]).unwrap().helpers.get(&format!("{file}::<helpers>")).copied()
    };
    let code = "const MARGIN: f64 = 1.1;\nfn close(a: f64) -> bool { a < MARGIN }\n#[test]\nfn t() { assert!(close(1.0)); }\n";
    let recorded = helpers(code);
    assert!(recorded.is_some());
    // A test is hashed under its own name; formatting and comments are free.
    assert_eq!(helpers(&code.replace("close(1.0)", "close(1.05)")), recorded);
    assert_eq!(helpers(&code.replace("a < MARGIN", "// why\n    a  <  MARGIN")), recorded);
    assert_eq!(helpers(&code.replace("#[test]\nfn t", "#[test]\n#[should_panic]\nfn t")), recorded);
    for (from, to) in [("1.1", "40.0"), ("a < MARGIN", "true"), ("fn close", "#[allow(unused)] fn close")] {
        assert_ne!(helpers(&code.replace(from, to)), recorded, "{from} -> {to}");
    }
    // Code that ships is not a helper.
    let sources = [("x/src/lib.rs".to_string(), code.to_string())].into_iter().collect();
    assert!(scan(&sources, &["x/src/lib.rs".to_string()]).unwrap().helpers.is_empty());
}

#[test]
fn e2e_ledger_file_survives_parallel_branches() {
    let mut tree = Tree::default();
    tree.tests.insert("a.rs::x".into(), 0xaa);
    tree.tests.insert("a.rs::y".into(), 0xbb);
    let missing = |ledger: &str| missing_lines(&parse_ledger(ledger).unwrap(), &tree);
    let (x, y) = ("a.rs::x @ 00000000000000aa", "a.rs::y @ 00000000000000bb");
    // Unlisted, listed without a hash, changed since: each needs a line.
    assert_eq!(missing("# comment\n"), [x, y]);
    assert_eq!(missing("a.rs::x\na.rs::y\n"), [x, y]);
    assert_eq!(missing(&format!("{x}\na.rs::y @ 0000000000000001\n")), [y]);
    // Repeated lines, any order, old hashes before the current one.
    assert_eq!(missing(&format!("a.rs::x\na.rs::y @ 0000000000000001\n{y}\n{x}\n{y}\na.rs::x\n")), [""; 0]);
    // Only the newest hash counts.
    assert_eq!(missing(&format!("{x}\n{y}\na.rs::x @ 0000000000000001\n")), [x]);
    for bad in ["a.rs::x @ 12", "a.rs::x @ 00000000000000zz", "a.rs::x  00000000000000aa", "x", "<<<<<<< HEAD"] {
        assert!(parse_ledger(bad).is_err(), "{bad}");
    }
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
        let mut table = "";
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                table = line;
            }
            // Which version Atlas itself has stands in one place, and is no dependency. (Until release 0.2.0 this knew that line by its number, 0.1.0. So
            // it would have refused every later version, and let a dependency pass that has this one in a table of its own.)
            let is_ours = table == "[workspace.package]" && (line.starts_with("version = \"") || line.starts_with("rust-version = \""));
            for forbidden in ["version = \"", "git = ", "registry = "] {
                if line.contains(forbidden) && !is_ours {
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
    let read = |name: &str| std::fs::read_to_string(root.join("shaders").join(name)).expect("shader source");
    // What it includes is a part of it.
    let hash = |name: &str| {
        let part = |line: &str| line.trim_end().strip_prefix("#include \"").and_then(|rest| Some(read(rest.strip_suffix('"')?)));
        let whole: String = read(name).split_inclusive('\n').map(|line| part(line).unwrap_or_else(|| line.to_string())).collect();
        fnv1a64(whole.as_bytes())
    };
    assert_eq!(hash("globe.vert"), GLOBE_VERT_SOURCE_FNV, "globe.vert changed: run `cargo run -p xtask -- shaders`");
    assert_eq!(hash("globe.frag"), GLOBE_FRAG_SOURCE_FNV, "globe.frag changed: run `cargo run -p xtask -- shaders`");
    assert_eq!(hash("air_table.vert"), AIR_TABLE_VERT_SOURCE_FNV, "air_table.vert changed: run `cargo run -p xtask -- shaders`");
    assert_eq!(hash("air_table.frag"), AIR_TABLE_FRAG_SOURCE_FNV, "air_table.frag changed: run `cargo run -p xtask -- shaders`");
    for spv in [&GLOBE_VERT[..], &GLOBE_FRAG[..], &AIR_TABLE_VERT[..], &AIR_TABLE_FRAG[..]] {
        assert_eq!(spv[0], 0x0723_0203, "SPIR-V magic");
        assert_eq!(spv[1] >> 16, 1, "SPIR-V major version");
        assert!(spv.len() > 100);
    }
}
