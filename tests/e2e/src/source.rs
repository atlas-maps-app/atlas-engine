//! The repository's Rust sources as data, for the tests that guard the
//! repository itself: a small lexer (so that a comment or a string is never
//! mistaken for code), and which files are crate roots.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Identifiers and keywords.
    Word,
    Lifetime,
    /// Strings, byte strings, C strings, characters and numbers.
    Literal,
    /// One character of punctuation; `==` is two tokens.
    Punct,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token<'a> {
    pub kind: Kind,
    pub text: &'a str,
    /// 1-based line of the first character.
    pub line: usize,
}

impl Token<'_> {
    pub fn is(&self, text: &str) -> bool {
        self.kind != Kind::Literal && self.text == text
    }
}

/// The tokens of a Rust source file, without comments (doc comments included)
/// and white space.
pub fn lex(source: &str) -> Result<Vec<Token<'_>>, String> {
    let bytes = source.as_bytes();
    let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let is_word = |c: char| c == '_' || c.is_alphanumeric();
    let word_end = |from: usize| source[from..].find(|c| !is_word(c)).map_or(source.len(), |n| from + n);
    let mut out = Vec::new();
    let (mut i, mut line) = (0, 1);
    while i < bytes.len() {
        let start = i;
        let c = source[i..].chars().next().expect("on a character boundary");
        let unterminated = |what: &str| format!("line {line}: unterminated {what}");
        let kind = if c.is_whitespace() {
            i += c.len_utf8();
            None
        } else if source[i..].starts_with("//") {
            i = source[i..].find('\n').map_or(source.len(), |n| i + n);
            None
        } else if source[i..].starts_with("/*") {
            let mut depth = 0;
            loop {
                match (at(i), at(i + 1)) {
                    (b'/', b'*') => (depth, i) = (depth + 1, i + 2),
                    (b'*', b'/') => (depth, i) = (depth - 1, i + 2),
                    _ if i >= bytes.len() => return Err(unterminated("comment")),
                    _ => i += 1,
                }
                if depth == 0 {
                    break;
                }
            }
            None
        } else if let Some((prefix, hashes)) = raw_string_prefix(&source[i..]) {
            let close = format!("\"{}", "#".repeat(hashes));
            let body = i + prefix;
            i = body + source[body..].find(&close).ok_or_else(|| unterminated("raw string"))? + close.len();
            Some(Kind::Literal)
        } else if c == '"' || (matches!(c, 'b' | 'c') && at(i + 1) == b'"') {
            i = quoted_end(bytes, source[i..].find('"').expect("matched") + i, b'"').ok_or_else(|| unterminated("string"))?;
            Some(Kind::Literal)
        } else if c == 'b' && at(i + 1) == b'\'' {
            i = quoted_end(bytes, i + 1, b'\'').ok_or_else(|| unterminated("byte"))?;
            Some(Kind::Literal)
        } else if c == '\'' {
            // 'a' and '\n' are characters; 'a without a closing quote is a
            // lifetime or a loop label.
            let mut next = source[i + 1..].chars();
            let (first, second) = (next.next(), next.next());
            if first == Some('\\') || second == Some('\'') {
                i = quoted_end(bytes, i, b'\'').ok_or_else(|| unterminated("character"))?;
                Some(Kind::Literal)
            } else {
                i = word_end(i + 1);
                Some(Kind::Lifetime)
            }
        } else if c.is_ascii_digit() {
            i = word_end(i);
            if at(i) == b'.' && at(i + 1).is_ascii_digit() {
                i = word_end(i + 1);
            }
            Some(Kind::Literal)
        } else if is_word(c) {
            i = word_end(i);
            // r#type
            if &source[start..i] == "r" && at(i) == b'#' && source[i + 1..].starts_with(is_word) {
                i = word_end(i + 1);
            }
            Some(Kind::Word)
        } else {
            i += c.len_utf8();
            Some(Kind::Punct)
        };
        if let Some(kind) = kind {
            out.push(Token { kind, text: &source[start..i], line });
        }
        line += source[start..i].matches('\n').count();
    }
    Ok(out)
}

/// For `r"`, `r#"`, `br##"`, `cr"` ...: the length up to and including the
/// quote, and the number of `#`.
fn raw_string_prefix(s: &str) -> Option<(usize, usize)> {
    let r = if s.starts_with("br") || s.starts_with("cr") { 2 } else { usize::from(s.starts_with('r')) };
    if r == 0 {
        return None;
    }
    let hashes = s[r..].bytes().take_while(|&b| b == b'#').count();
    (s.as_bytes().get(r + hashes) == Some(&b'"')).then_some((r + hashes + 1, hashes))
}

/// End of a literal whose opening quote is at `open`, escapes respected.
fn quoted_end(bytes: &[u8], open: usize, quote: u8) -> Option<usize> {
    let mut i = open + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b if b == quote => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// Index just past the group (`(…)`, `[…]` or `{…}`) that opens at `open`.
pub fn group_end(tokens: &[Token], open: usize) -> Result<usize, String> {
    let mut stack = Vec::new();
    for (i, t) in tokens.iter().enumerate().skip(open) {
        if t.kind != Kind::Punct {
            continue;
        }
        match t.text {
            "(" => stack.push(")"),
            "[" => stack.push("]"),
            "{" => stack.push("}"),
            ")" | "]" | "}" => {
                if stack.pop() != Some(t.text) {
                    return Err(format!("line {}: unbalanced `{}`", t.line, t.text));
                }
                if stack.is_empty() {
                    return Ok(i + 1);
                }
            }
            _ => {}
        }
    }
    Err(format!("line {}: group never closes", tokens.get(open).map_or(0, |t| t.line)))
}

/// An attribute, `#[…]` or `#![…]`.
#[derive(Clone, Copy, Debug)]
pub struct Attribute<'t, 's> {
    pub inner: bool,
    /// The tokens between the brackets.
    pub tokens: &'t [Token<'s>],
    /// Index just past the closing bracket.
    pub end: usize,
}

impl Attribute<'_, '_> {
    /// The attribute without white space, for comparison and messages.
    pub fn text(&self) -> String {
        self.tokens.iter().map(|t| t.text).collect()
    }
    pub fn is(&self, name: &str) -> bool {
        self.tokens.first().is_some_and(|t| t.is(name))
    }
    pub fn mentions(&self, word: &str) -> bool {
        self.tokens.iter().any(|t| t.kind == Kind::Word && t.text == word)
    }
}

/// The attribute that starts at token `i`, if one does.
pub fn attribute<'t, 's>(tokens: &'t [Token<'s>], i: usize) -> Result<Option<Attribute<'t, 's>>, String> {
    let is = |i: usize, text: &str| tokens.get(i).is_some_and(|t| t.is(text));
    if !is(i, "#") {
        return Ok(None);
    }
    let inner = is(i + 1, "!");
    let open = i + 1 + usize::from(inner);
    if !is(open, "[") {
        return Ok(None);
    }
    let end = group_end(tokens, open)?;
    Ok(Some(Attribute { inner, tokens: &tokens[open + 1..end - 1], end }))
}

/// The checkout the running test belongs to.
///
/// Asked for at run time. When two checkouts share a build directory, cargo may
/// run the test binary it built for the other one, and a path baked into it at
/// compile time would have the guards judge, and pass, the wrong tree.
pub fn root() -> PathBuf {
    let package = std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into());
    let package = PathBuf::from(package).canonicalize().expect("the package's directory");
    let root = package.ancestors().find(|d| d.join("Cargo.lock").is_file());
    root.expect("a directory with Cargo.lock above the package").to_path_buf()
}

/// Where a test may leave files: inside the checkout's build output.
pub fn artefacts(directory: &str) -> PathBuf {
    let dir = place(directory, std::env::var_os("ATLAS_PROGRAMS").is_some());
    std::fs::create_dir_all(&dir).expect("make a directory for artefacts");
    dir
}

/// Leaves a file for something that opens it by its name. (Tests beside the code of a part have no business with files
/// but for that.)
pub fn leave(path: PathBuf, bytes: &[u8]) -> PathBuf {
    std::fs::write(&path, bytes).expect("write an artefact");
    path
}

/// The same tests look at what ships and at what cargo has built for them, and both may run at the same time.
pub fn place(directory: &str, ships: bool) -> PathBuf {
    root().join("target/e2e-artifacts").join(if ships { "ships" } else { "" }).join(directory)
}

/// Every file of the working tree whose path satisfies `keep`, as sorted paths
/// from the root. Build output and hidden directories are not part of it.
pub fn files(root: &Path, keep: &dyn Fn(&str) -> bool) -> Vec<String> {
    fn walk(root: &Path, dir: &str, keep: &dyn Fn(&str) -> bool, out: &mut Vec<String>) {
        let entries = std::fs::read_dir(root.join(dir)).unwrap_or_else(|e| panic!("{dir}: {e}"));
        for entry in entries.map(|e| e.expect("directory entry")) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            if entry.path().is_dir() {
                if name != "target" && !name.starts_with('.') {
                    walk(root, &path, keep, out);
                }
            } else if keep(&path) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, "", keep, &mut out);
    out.sort();
    out
}

/// The directory part of a path, "" for a file in the root.
pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// The directories that hold a `[package]`, given every file of the tree.
pub fn package_dirs(root: &Path, all: &[String]) -> Vec<String> {
    let is_package = |m: &&String| {
        let text = std::fs::read_to_string(root.join(m)).unwrap_or_else(|e| panic!("{m}: {e}"));
        text.lines().any(|l| l.trim() == "[package]")
    };
    let manifests = all.iter().filter(|f| f.ends_with("/Cargo.toml") || *f == "Cargo.toml");
    manifests.filter(is_package).map(|m| parent(m).to_string()).collect()
}

/// Whether cargo compiles `file` as a crate of its own: the conventional
/// places, plus every `path = "….rs"` in the package's manifest.
pub fn is_crate_root(package_dir: &str, file: &str, manifest: &str) -> bool {
    let Some(rel) = file.strip_prefix(package_dir).map(|r| r.trim_start_matches('/')) else { return false };
    let named = manifest.lines().filter_map(|l| l.trim().strip_prefix("path")?.trim_start().strip_prefix('='));
    if named.map(|v| v.trim().trim_matches('"')).any(|v| v == rel) {
        return true;
    }
    match rel.split('/').collect::<Vec<_>>()[..] {
        ["build.rs"] | ["src", "lib.rs" | "main.rs"] => true,
        ["src", "bin", f] | ["tests" | "examples" | "benches", f] => f.ends_with(".rs"),
        ["src", "bin", _, f] | ["tests" | "examples" | "benches", _, f] => f == "main.rs",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<&str> {
        lex(source).unwrap().iter().map(|t| t.text).collect()
    }

    #[test]
    fn comments_and_literals_are_not_code() {
        assert_eq!(texts("a // unsafe\nb"), ["a", "b"]);
        assert_eq!(texts("a /* x /* nested */ unsafe */ b"), ["a", "b"]);
        assert_eq!(texts("/// #[ignore]\nfn f() {}"), ["fn", "f", "(", ")", "{", "}"]);
        // Quotes and comment markers inside literals.
        assert_eq!(texts(r#" "a \" // b" c "#), [r#""a \" // b""#, "c"]);
        assert_eq!(texts(r##" r#"a " /* b"# c "##), [r##"r#"a " /* b"#"##, "c"]);
        assert_eq!(texts(r#" b"\\" br"\" c"x" '"' b'"' c "#), [r#"b"\\""#, r#"br"\""#, r#"c"x""#, "'\"'", "b'\"'", "c"]);
        for t in lex("\"unsafe\" r\"unsafe\" 'u'").unwrap() {
            assert_eq!(t.kind, Kind::Literal);
        }
        for bad in ["/* a", "\"a", "r#\"a\"", "'\\n"] {
            assert!(lex(bad).unwrap_err().contains("unterminated"), "{bad}");
        }
    }

    #[test]
    fn characters_are_not_lifetimes() {
        let kinds = |s: &str| lex(s).unwrap().iter().map(|t| t.kind).collect::<Vec<_>>();
        assert_eq!(kinds("'a' '\\'' '\\u{1F600}' 'é' '/'"), [Kind::Literal; 5]);
        assert_eq!(kinds("'a 'static 'é"), [Kind::Lifetime; 3]);
        assert_eq!(texts("f::<'a,'b>('x')"), ["f", ":", ":", "<", "'a", ",", "'b", ">", "(", "'x'", ")"]);
    }

    #[test]
    fn words_numbers_and_lines() {
        assert_eq!(
            texts("r#type r x1.0.1 1.5e3 0..2 1_000u32 größe"),
            ["r#type", "r", "x1", ".", "0.1", "1.5e3", "0", ".", ".", "2", "1_000u32", "größe"]
        );
        let lines: Vec<usize> = lex("a\n\"x\ny\" /*\n*/ b\nc").unwrap().iter().map(|t| t.line).collect();
        assert_eq!(lines, [1, 2, 4, 5]);
        let tokens = lex("(a[b]{c}) d").unwrap();
        assert_eq!(group_end(&tokens, 0), Ok(9));
        assert!(group_end(&lex("(a]").unwrap(), 0).is_err() && group_end(&lex("(a").unwrap(), 0).is_err());
    }

    #[test]
    fn crate_roots_are_found() {
        let root = |f: &str| is_crate_root("crates/x", f, "[[bin]]\nname = \"y\"\npath = \"src/tool.rs\"\n");
        for f in
            ["src/lib.rs", "src/main.rs", "src/bin/a.rs", "src/bin/a/main.rs", "tests/t.rs", "tests/t/main.rs", "build.rs", "src/tool.rs"]
        {
            assert!(root(&format!("crates/x/{f}")), "{f}");
        }
        for f in ["src/other.rs", "src/a/lib.rs", "tests/common/mod.rs", "tests/data.txt"] {
            assert!(!root(&format!("crates/x/{f}")), "{f}");
        }
        assert!(!root("crates/y/src/lib.rs"));
    }
}
