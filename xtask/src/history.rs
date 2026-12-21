//! What must never disappear, checked against the whole history of the
//! checked-out commit: tests listed in the ledger, and mutant files. This needs
//! no remote and no agreement on what "main" is, and it finds a deletion that
//! has already been committed. (A shallow clone has only part of the history.)
//!
//! It is about names. That the ledger's *lines*, old hashes included, stay
//! where they are is checked against `origin/main`.

use std::path::Path;
use std::process::Command;

const LEDGER: &str = "tests/e2e/LEDGER.txt";
const MUTANTS: &str = "tests/mutants";

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").current_dir(root).args(args).output().map_err(|e| format!("cannot start git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!("`git {}` failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Returns what was looked at, or what is missing.
pub fn check(root: &Path, no_git: bool) -> Result<String, String> {
    match git(root, &["rev-parse", "--verify", "HEAD^{commit}"]) {
        Ok(_) => {}
        Err(_) if no_git => return Ok("NOT CHECKED (ATLAS_NO_GIT=1)".into()),
        Err(e) => return Err(format!("history: {e}\nSet ATLAS_NO_GIT=1 to go on without this check.")),
    }
    // `-m`: a merge can lose lines too, against any of its parents. What a
    // merge takes from the other side shows as a loss that is none, because
    // the line is there in the end; only the present state counts.
    let ledger = std::fs::read_to_string(root.join(LEDGER)).map_err(|e| format!("history: {LEDGER}: {e}"))?;
    let changes = git(root, &["log", "-m", "-p", "-U0", "--no-color", "--no-ext-diff", "--format=", "--", LEDGER])?;
    let name = |line: &str| line.split_once(" @ ").map_or(line.trim(), |(name, _)| name.trim()).to_string();
    let present: std::collections::BTreeSet<String> = ledger.lines().map(name).collect();
    let mut lost: Vec<String> = changes
        .lines()
        .filter(|l| l.starts_with('-') && !l.starts_with("--- "))
        .map(|l| name(&l[1..]))
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.ends_with("::<helpers>") && !present.contains(l))
        .map(|l| format!("{LEDGER}: {l}"))
        .collect();
    let deleted = git(root, &["log", "-m", "--diff-filter=D", "--no-renames", "--name-only", "--format=", "--", MUTANTS])?;
    let committed = git(root, &["ls-tree", "-r", "--name-only", "HEAD", "--", MUTANTS])?;
    let mutants = |l: &&str| l.ends_with(".mutant") && !root.join(l).is_file();
    lost.extend(deleted.lines().chain(committed.lines()).filter(mutants).map(String::from));
    lost.sort();
    lost.dedup();
    if lost.is_empty() {
        let commits = git(root, &["rev-list", "--count", "HEAD"])?;
        return Ok(format!("no test and no mutant was lost in {} commits", commits.trim()));
    }
    Err(format!("history: tests and mutants are never deleted; these are gone:\n  {}", lost.join("\n  ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A repository in a temporary directory, removed at the end.
    struct Repo(std::path::PathBuf);

    impl Repo {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("atlas-history-{}-{:?}", std::process::id(), std::thread::current().id()));
            fs::create_dir_all(dir.join(MUTANTS)).unwrap();
            fs::create_dir_all(dir.join("tests/e2e")).unwrap();
            let repo = Self(dir);
            repo.git(&["init", "-q"]);
            repo
        }
        fn git(&self, args: &[&str]) {
            let mut cmd = Command::new("git");
            cmd.current_dir(&self.0).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            let out = cmd.args(["-c", "user.name=t", "-c", "user.email=t@localhost"]).args(args).output().expect("this test needs git");
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        }
        fn write(&self, ledger: &str, mutants: &[&str]) {
            fs::write(self.0.join(LEDGER), ledger).unwrap();
            let _ = fs::remove_dir_all(self.0.join(MUTANTS));
            fs::create_dir_all(self.0.join(MUTANTS)).unwrap();
            for m in mutants {
                fs::write(self.0.join(MUTANTS).join(format!("{m}.mutant")), format!("# {m}")).unwrap();
            }
        }
        fn commit(&self, ledger: &str, mutants: &[&str]) {
            self.write(ledger, mutants);
            self.git(&["add", "-A"]);
            self.git(&["commit", "-q", "--allow-empty", "-m", "x"]);
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_committed_deletion_is_found_without_a_remote() {
        let r = Repo::new();
        r.commit("# head\na\nb\n", &["one", "two"]);
        // A new hash for a test is a change, not a loss.
        r.commit("# another head\na @ 1\nb\nc\n", &["one", "two", "three"]);
        assert!(check(&r.0, false).unwrap().contains("in 2 commits"));
        // In the working tree only.
        r.write("a\nc\n", &["one", "two", "three"]);
        assert!(check(&r.0, false).is_ok(), "an uncommitted edit of the ledger is the merge-base check's business");
        r.write("a\nb\nc\n", &["one", "three"]);
        assert!(check(&r.0, false).unwrap_err().contains("two.mutant"));
        // Committed, and more work on top.
        r.commit("a\nc\n", &["one", "three"]);
        r.commit("a\nc\nd\n", &["one", "three", "four"]);
        let e = check(&r.0, false).unwrap_err();
        assert!(e.contains("LEDGER.txt: b") && e.contains("two.mutant") && !e.contains("LEDGER.txt: a"), "{e}");
        // Bringing them back settles it.
        r.write("a\nc\nd\nb\n", &["one", "two", "three", "four"]);
        assert!(check(&r.0, false).is_ok());
    }

    #[test]
    fn a_deletion_inside_a_merge_is_found_and_a_plain_merge_is_not_one() {
        let r = Repo::new();
        r.commit("a\n", &["one"]);
        r.git(&["branch", "-m", "trunk"]);
        r.git(&["checkout", "-q", "-b", "side"]);
        r.commit("a\nside\n", &["one", "side"]);
        r.git(&["checkout", "-q", "trunk"]);
        r.commit("a\ntrunk\n", &["one", "trunk"]);
        r.git(&["merge", "-q", "--no-commit", "-s", "ours", "side"]);
        r.commit("a\ntrunk\nside\n", &["one", "trunk", "side"]);
        assert!(check(&r.0, false).is_ok());
        // The same merge, but the other branch's line and mutant fell out.
        r.git(&["reset", "-q", "--hard", "HEAD~1"]);
        r.git(&["merge", "-q", "--no-commit", "-s", "ours", "side"]);
        r.commit("a\ntrunk\n", &["one", "trunk"]);
        let e = check(&r.0, false).unwrap_err();
        assert!(e.contains("LEDGER.txt: side") && e.contains("side.mutant"), "{e}");
    }

    #[test]
    fn no_history_is_an_error_that_says_how_to_go_on() {
        let r = Repo::new();
        r.write("a\n", &[]);
        assert!(check(&r.0, false).unwrap_err().contains("ATLAS_NO_GIT=1"));
        assert!(check(&r.0, true).unwrap().contains("NOT CHECKED"));
    }
}
