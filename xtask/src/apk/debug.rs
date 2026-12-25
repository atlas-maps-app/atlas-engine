//! The debug package (`apk --debug`, `docs/parts/debug.md`): the program for everybody with a panel, a log that is kept and a way
//! to hand it on, for whoever wants to know what goes wrong on a phone. It is made of the same files in the same way, and is
//! another program for Android, so that both can be there at once. What is not the same:
//!
//! - its name, and its number: that is the same for all debug packages, so that one can go back to an older one;
//! - its version says from which commit it is, and so does the library;
//! - its library has the names of its functions;
//! - its key lies in this repository, where everybody can take it. So a newer debug package takes the place of an older one and
//!   keeps its logs, wherever each of them was made. And so the key says nothing about who has made one.

use super::{MANIFEST, Tools, run};
use std::path::Path;
use std::process::Command;

pub const PACKAGE: &str = "atlas-debug.apk";
pub const PACKAGE_WITH_MORE: &str = "atlas-debug-with-finer-ground.apk";

/// (Beside it is a text that says what it is worth. Its password is the one of all keys here.)
pub const KEY: &str = "xtask/src/apk/public-key-proves-nothing.p12";
/// The SHA-256 of its certificate, as `apksigner verify --print-certs` prints it. A package for everybody that is signed with it
/// could be replaced on a phone by anybody's.
pub const PUBLIC: &str = "bff32b1aa7faff81311b7ba8663936a5cfb09eb4c605e4e969b54374cd6b3f6b";

/// What its manifest says otherwise than the one for everybody. (`@VERSION@` is what that puts there.)
pub const INSTEAD: [(&str, &str); 4] = [
    ("package=\"io.github.atlas_maps_app.atlas\"", "package=\"io.github.atlas_maps_app.atlas.debug\""),
    ("android:label=\"Atlas\"", "android:label=\"Atlas Debug\""),
    ("\"@CODE@\"", "\"1\""),
    ("\"@VERSION@\"", "\"@VERSION@-debug-@COMMIT@\""),
];

pub fn manifest(commit: &str) -> String {
    INSTEAD.iter().fold(MANIFEST.to_string(), |text, (all, own)| text.replace(all, own)).replace("@COMMIT@", commit)
}

/// The version with all that is behind the number, as the manifest has it.
pub fn version(commit: &str) -> String {
    format!("{}-debug-{commit}", env!("CARGO_PKG_VERSION"))
}

/// What is said where nobody knows the commit: this is no repository, or there is no git.
const UNKNOWN: &str = "unknown";
/// What is said behind it if something here is not as it is in that commit.
const CHANGED: &str = "-changed";

/// From which commit a package made now is.
pub fn commit(root: &Path) -> String {
    let git = |words: &[&str]| run(Command::new("git").current_dir(root).args(words));
    let Ok(hash) = git(&["rev-parse", "--verify", "HEAD"]) else { return UNKNOWN.into() };
    let is_changed = !git(&["status", "--porcelain"]).is_ok_and(|files| files.is_empty());
    let short = hash.get(..8).unwrap_or(UNKNOWN);
    if is_changed { format!("{short}{CHANGED}") } else { short.into() }
}

/// Whether it is what `commit` says.
fn is_a_commit(commit: &str) -> bool {
    let hash = commit.strip_suffix(CHANGED).unwrap_or(commit);
    commit == UNKNOWN || hash.len() == 8 && hash.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// From which commit a package is that is there, by its own word.
pub fn commit_of(tools: &Tools, package: &Path) -> Result<String, String> {
    let said = run(tools.build("aapt2").args(["dump", "badging"]).arg(package))?;
    let version = said.split_once("versionName='").and_then(|(_, rest)| rest.split_once('\'')).map(|(version, _)| version);
    let commit = version.and_then(|version| version.split_once("-debug-")).map(|(_, commit)| commit);
    let commit = commit.filter(|commit| is_a_commit(commit));
    commit.map(str::to_string).ok_or_else(|| format!("apk: {}: it does not say from which commit it is", package.display()))
}
