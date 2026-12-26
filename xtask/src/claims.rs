//! What `README.md` says in numbers, held against the repository, and against the
//! documents that have measured them. A number was true when it was written;
//! whoever changes something else later does not see that it no longer is.

use std::fs;
use std::path::Path;

/// The largest the shipped program may be, in KB of 1000 bytes. A budget like
/// any other, and no more than what is there needs: whatever comes and needs more
/// raises it, and says what for in `docs/parts/app.md`. (It was 453 before there were
/// buildings. They take 63, more than half of that to read their file and to make their
/// meshes, and the file grows in steps of 16. It was 519 before the ground had a surface, which
/// takes one step, and 536 before that ground had finer levels, which take one more. It was 552 before
/// fingers held that ground and the camera stayed above it: one more. It was 569 before the program could
/// ask somebody: when, by which connection, and what became of it. That takes 24, with the room that was left one step.
/// It was 589 before the world could be drawn smaller than the picture. That takes 7, and there was room for 4: one more. And it was 605
/// before ground could have cells of 3 m, in several places at once, and was rock and snow high up. That takes 5: one more. It was 622
/// before the program could show what covers the ground. That takes 41, and there was room for 14: two more. And it was 655 before
/// there were photos of the ground. They take 25, and there was room for 7: two more.)
const PROGRAM_KB: u64 = 688;

/// Numbers that a document has from another one: the words after the number, and then the document that says how
/// it was counted, and the words after it there. All of these words are in their file once.
const REPEATED: [(&str, &str, &str, &str); 10] = [
    ("README.md", " views, all", "docs/parts/land.md", " views, 3.5 million pixels right"),
    ("README.md", " pictures, from 10 cm", "docs/parts/lines.md", " pictures. The rows from"),
    ("docs/TESTING.md", " pictures: made-up lines", "docs/parts/lines.md", " pictures. The rows from"),
    ("README.md", " towns, of", "docs/parts/names.md", " towns in them"),
    ("README.md", " oceans, seas, bays", "docs/parts/names.md", " oceans, seas, bays"),
    ("README.md", " countries and other parts", "docs/parts/names.md", " countries and other parts"),
    ("README.md", " pairs of views", "docs/parts/names.md", " times two views"),
    ("docs/TESTING.md", " pairs of views next to each other", "docs/parts/names.md", " times two views"),
    ("README.md", " that eyes can see from", "docs/parts/stars.md", " of them, where they stand"),
    ("README.md", " damaged streams", "docs/parts/gate.md", " streams that differ from one of"),
];

/// The number in front of `words`, which occur once. Where the text is broken
/// into lines does not matter.
fn number_before(text: &str, words: &str) -> Option<u64> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (before, after) = text.split_once(words)?;
    // (7,341 has a comma.)
    let digits = before.rsplit(|c: char| !(c.is_ascii_digit() || c == ',')).next()?.replace(',', "");
    if after.contains(words) { None } else { digits.parse().ok() }
}

/// Lines that are neither empty nor a comment.
fn entries(list: &str) -> u64 {
    list.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).count() as u64
}

/// `program` is the release build. Returns what was looked at.
pub fn check(root: &Path, program: &Path) -> Result<String, String> {
    let read = |path: &str| fs::read_to_string(root.join(path)).map_err(|e| format!("{path}: {e}"));
    let abi = |list: &str| read(&format!("crates/atlas_vk/abi/{list}.txt")).map(|text| entries(&text));
    // (Whether each of these tests runs is checked where they run.)
    let tests = crate::ledger::entries(&read("tests/e2e/LEDGER.txt")?).len() as u64;
    let files = fs::read_dir(root.join("tests/mutants")).map_err(|e| format!("tests/mutants: {e}"))?;
    let mutants = files.filter_map(Result::ok).filter(|f| f.path().extension().is_some_and(|e| e == "mutant")).count() as u64;
    let bytes = fs::metadata(program).map_err(|e| format!("{}: {e}", program.display()))?.len();

    // The words after a number, the least it may be and the most.
    let mut claims = vec![
        (" tests**", tests, tests),
        (" deliberate defects**", mutants, mutants),
        (" layouts and constants", abi("expected")?, abi("expected")?),
        (" field types", abi("fields")?, abi("fields")?),
        (" function signatures", abi("signatures")?, abi("signatures")?),
        (" KB).", PROGRAM_KB, PROGRAM_KB),
    ];
    // "About" is two per cent more or less. Another system's program has
    // another size.
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        claims.push((" KB on a Mac", bytes * 98 / 100_000, bytes * 102 / 100_000));
    }
    let readme = read("README.md")?;
    let mut wrong = Vec::new();
    for (file, words, source, there) in REPEATED {
        match (number_before(&read(file)?, words), number_before(&read(source)?, there)) {
            (Some(said), Some(counted)) if said == counted => {}
            (Some(said), Some(counted)) => wrong.push(format!("{file}: \"{said}{words}\" should be {counted}, as {source} has it")),
            (None, _) => wrong.push(format!("{file}: \"{words}\" has no number in front of it, or is there twice")),
            (_, None) => wrong.push(format!("{source}: \"{there}\" has no number in front of it, or is there twice")),
        }
    }
    for (words, least, most) in &claims {
        match number_before(&readme, words) {
            Some(n) if (least..=most).contains(&&n) => {}
            Some(n) if least == most => wrong.push(format!("\"{n}{words}\" should be {most}")),
            Some(n) => wrong.push(format!("\"{n}{words}\" should be {least} to {most}")),
            None => wrong.push(format!("\"{words}\" has no number in front of it, or is there twice")),
        }
    }
    if bytes > PROGRAM_KB * 1000 {
        wrong.push(format!("the program has {bytes} bytes, more than the {PROGRAM_KB} KB it may have"));
    }
    if wrong.is_empty() {
        return Ok(format!("{} are right, and the program has {bytes} bytes", claims.len() + REPEATED.len()));
    }
    Err(format!("README.md or what it was taken from does not say what is there:\n  {}", wrong.join("\n  ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The most there may be is what it is; the rest is made up.
    fn readme() -> String {
        format!(
            "The bindings: 2 layouts and constants, 1 field types, 3\n  function signatures. The program has about \
             100 KB on a Mac (never more than\n  {PROGRAM_KB} KB).\n- **4 tests**, and **2 deliberate\n  defects**.\n"
        ) + &repeated("README.md")
    }

    /// What such a file says of the numbers that are in two documents: 1,000 for the first of them, 2,000 for the
    /// second. Whoever counts for two is one line.
    fn repeated(file: &str) -> String {
        let mut lines = Vec::new();
        for (n, (there, words, source, counted)) in REPEATED.iter().enumerate() {
            let first = REPEATED.iter().position(|(_, _, s, c)| (s, c) == (source, counted)).unwrap_or(n);
            for (place, words) in [(there, words), (source, counted)] {
                let line = format!("There are {},000{words} here.\n", first + 1);
                if *place == file && !lines.contains(&line) {
                    lines.push(line);
                }
            }
        }
        lines.concat()
    }

    /// A repository for which all of that is true, in a temporary directory.
    struct Repo(std::path::PathBuf);

    impl Repo {
        fn new() -> Self {
            let unique = format!("atlas-claims-{}-{:?}", std::process::id(), std::thread::current().id());
            let repo = Self(std::env::temp_dir().join(unique));
            for (path, text) in [
                ("README.md", readme().as_str()),
                ("tests/e2e/LEDGER.txt", "# head\nx::a @ 1\nx::b @ 1\nx::a @ 2\nx.rs::<helpers> @ 3\ny::a @ 1\ny::b @ 1\n"),
                ("tests/mutants/one.mutant", ""),
                ("tests/mutants/two.mutant", ""),
                ("tests/mutants/README.md", ""),
                ("crates/atlas_vk/abi/expected.txt", "# head\n\na 1\nb 2\n"),
                ("crates/atlas_vk/abi/fields.txt", "a u32\n"),
                ("crates/atlas_vk/abi/signatures.txt", "sig a\nsig b\nsig c\n"),
            ] {
                repo.write(path, text);
            }
            for file in REPEATED.iter().flat_map(|(file, _, source, _)| [*file, *source]).filter(|file| *file != "README.md") {
                repo.write(file, &repeated(file));
            }
            repo.program(100_000);
            repo
        }
        fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        /// A file of that size which takes no room.
        fn program(&self, bytes: u64) {
            fs::File::create(self.0.join("atlas")).unwrap().set_len(bytes).unwrap();
        }
        fn check(&self) -> Result<String, String> {
            check(&self.0, &self.0.join("atlas"))
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn numbers_in_the_readme_must_be_true() {
        let repo = Repo::new();
        repo.check().unwrap();
        for (from, to, why) in [
            ("2 layouts", "3 layouts", "\"3 layouts and constants\" should be 2"),
            ("1 field", "10 field", "\"10 field types\" should be 1"),
            ("3\n  function", "4\n  function", "\"4 function signatures\" should be 3"),
            (&format!("{PROGRAM_KB}"), "7", &format!("\"7 KB).\" should be {PROGRAM_KB}")),
            ("4 tests", "5 tests", "\"5 tests**\" should be 4"),
            ("2 deliberate", "1 deliberate", "\"1 deliberate defects**\" should be 2"),
            // None, or two that may disagree.
            ("4 tests", "many tests", "\" tests**\" has no number"),
            ("4 tests**", "4 tests** or 5 tests**", "\" tests**\" has no number in front of it, or is there twice"),
        ] {
            assert!(readme().contains(from), "{from}");
            repo.write("README.md", &readme().replace(from, to));
            let said = repo.check().expect_err(to);
            assert!(said.contains(why) && said.lines().count() == 2, "{to}: {said}");
        }
    }

    /// Whoever counts anew writes it into the document of the part, and not always into README.
    #[test]
    fn a_number_in_two_documents_is_the_one_that_was_counted() {
        let repo = Repo::new();
        assert!(repo.check().unwrap().starts_with(&format!(
            "{} are right",
            REPEATED.len() + 6 + usize::from(cfg!(all(target_os = "macos", target_arch = "aarch64")))
        )));
        for (n, (file, words, source, there)) in REPEATED.into_iter().enumerate() {
            let line = |words: &str, number: &str| format!("There are {number}{words} here.\n");
            let first = REPEATED.iter().position(|(_, _, s, c)| (*s, *c) == (source, there)).unwrap_or(n) + 1;
            let text = if file == "README.md" { readme() } else { repeated(file) };
            let right = line(words, &format!("{first},000"));
            assert!(text.contains(&right), "{file}: {right}");
            for (number, why) in [
                ("1,234", format!("\"1234{words}\" should be {first}000, as {source} has it")),
                ("many", format!("{file}: \"{words}\" has no number")),
            ] {
                repo.write(file, &text.replace(&right, &line(words, number)));
                let said = repo.check().expect_err(words);
                assert!(said.contains(&why) && said.lines().count() == 2, "{words}: {said}");
            }
            repo.write(file, &text);
            repo.check().unwrap();
            // Nor may it go from where it was counted.
            let counted = repeated(source);
            repo.write(source, &counted.replace(&line(there, &format!("{first},000")), ""));
            assert!(repo.check().expect_err(there).contains(&format!("{source}: \"{there}\" has no number")), "{there}");
            repo.write(source, &counted);
        }
    }

    #[test]
    fn a_program_that_grew_is_noticed() {
        let repo = Repo::new();
        // By a little, "about" is still true.
        for bytes in [98_100, 101_900] {
            repo.program(bytes);
            repo.check().unwrap();
        }
        repo.program(104_000);
        let on_a_mac = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        assert_eq!(repo.check().err().map(|e| e.contains("\"100 KB on a Mac\" should be 101 to 106")), on_a_mac.then_some(true));
        // Beyond its budget there is no saying it right.
        repo.write("README.md", &readme().replace("about 100", &format!("about {PROGRAM_KB}")));
        repo.program(PROGRAM_KB * 1000);
        repo.check().unwrap();
        repo.program(PROGRAM_KB * 1000 + 1);
        let said = repo.check().unwrap_err();
        let why = format!("{} bytes, more than the {PROGRAM_KB} KB", PROGRAM_KB * 1000 + 1);
        assert!(said.contains(&why) && said.lines().count() == 2, "{said}");
        fs::remove_file(repo.0.join("atlas")).unwrap();
        assert!(repo.check().is_err());
    }
}
