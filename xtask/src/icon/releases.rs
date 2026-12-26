//! Each release until 1.0 has an icon of its own, and shows it at the top of its page. The pictures of all of them stay in
//! `docs/releases`, two for each: `0.2.0.png`, and `0.2.0-debug.png` with the bar of the debug package.
//!
//! `drawing.rs` says for which release its drawing is. Between two releases that is the next one as soon as somebody draws it, while
//! `Cargo.toml` still has the last one. So nothing here asks for both to be the same, but whoever makes a release.

use super::drawing::RELEASE;
use super::{LOOKS, png, tile};
use std::fs;
use std::path::Path;

/// How wide the pictures are, in pixels. A page shows them half as wide, for displays with twice as many.
const SIZE: usize = 192;

/// The first release with an icon. (0.1.0 went out without any, and nobody changes a release that is there.) And the first one that
/// may keep the icon of the one before: by then people should know it.
const FIRST: [u32; 3] = [0, 2, 0];
const SETTLED: [u32; 3] = [1, 0, 0];

fn has_its_own(version: &str) -> Result<bool, String> {
    let numbers: Option<Vec<u32>> = version.split('.').map(|number| number.parse().ok()).collect();
    let numbers = numbers.and_then(|numbers| <[u32; 3]>::try_from(numbers).ok());
    Ok((FIRST..SETTLED).contains(&numbers.ok_or(format!("icon: {version:?} is no version"))?))
}

/// The pictures of a release, by their names: what is behind the version in each.
const NAMES: [&str; 2] = ["", "-debug"];

/// How the page of a release begins. It goes to the pictures by the release's tag, so that it shows them as they were, whatever
/// becomes of them here. (GitHub does not follow a path within the repository there.)
pub fn head(version: &str) -> String {
    let place = format!("https://raw.githubusercontent.com/atlas-maps-app/atlas-engine/v{version}/docs/releases/{version}");
    let words = [format!("The icon of Atlas {version}"), format!("The icon of Atlas Debug {version}, with an orange bar")];
    let picture = |(name, words)| format!("<img src=\"{place}{name}.png\" width=\"{}\" alt=\"{words}\">\n", SIZE / 2);
    NAMES.iter().zip(words).map(picture).collect()
}

/// Writes the pictures of the release that the drawing is for.
pub fn write(folder: &Path) -> Result<(), String> {
    for (look, name) in LOOKS.into_iter().zip(NAMES) {
        let file = folder.join(format!("{RELEASE}{name}.png"));
        fs::write(&file, png::png(&tile(look, SIZE)?)).map_err(|e| format!("icon: {}: {e}", file.display()))?;
        println!("icon: {}", file.display());
    }
    println!("icon: docs/releases/{RELEASE}.md has to begin with\n{}", head(RELEASE));
    Ok(())
}

/// Whether this version may go out: the drawing is for it, and all that `fits` asks is so.
pub fn ready(folder: &Path, version: &str) -> Result<(), String> {
    if has_its_own(version)? && version != RELEASE {
        return Err(format!("icon: {version} has the icon of {RELEASE}: each release until 1.0 has another one (docs/RELEASES.md)"));
    }
    fits(folder)
}

/// Whether every release in this folder has its own icon and shows it, and the pictures of the newest one are what is drawn now.
fn fits(folder: &Path) -> Result<(), String> {
    let wrong = |file: &Path, e: std::io::Error| format!("icon: {}: {e}", file.display());
    let mut files = Vec::new();
    for file in fs::read_dir(folder).map_err(|e| wrong(folder, e))? {
        files.push(file.map_err(|e| wrong(folder, e))?.path());
    }
    files.sort();
    let read = |version: &str, name: &str| {
        let file = folder.join(format!("{version}{name}.png"));
        png::read(&fs::read(&file).map_err(|e| wrong(&file, e))?).map_err(|what| format!("icon: {}: {what}", file.display()))
    };
    for (look, name) in LOOKS.into_iter().zip(NAMES) {
        // (Another machine may work out a sine by another last digit.)
        if tile(look, SIZE)?.apart(&read(RELEASE, name)?, 2) > 0.0 {
            return Err(format!("icon: docs/releases/{RELEASE}{name}.png is another drawing: cargo run -p xtask -- icon --release"));
        }
    }
    // Every text, with the pictures that it has to show.
    for text in files.iter().filter(|file| file.extension().is_some_and(|end| end == "md")) {
        let version = text.file_stem().unwrap_or_default().to_string_lossy();
        if has_its_own(&version)? {
            NAMES.iter().try_for_each(|name| read(&version, name).map(drop))?;
            if !fs::read_to_string(text).map_err(|e| wrong(text, e))?.starts_with(&head(&version)) {
                return Err(format!("icon: docs/releases/{version}.md does not begin with its icon:\n{}", head(&version)));
            }
        }
    }
    let mut pictures: Vec<(&Path, _)> = Vec::new();
    for file in files.iter().filter(|file| file.extension().is_some_and(|end| end == "png")) {
        let picture =
            png::read(&fs::read(file).map_err(|e| wrong(file, e))?).map_err(|what| format!("icon: {}: {what}", file.display()))?;
        // The bar alone is 3 % of a picture. What is less than 1 % nobody sees.
        if let Some((other, _)) = pictures.iter().find(|(_, other)| picture.apart(other, 24) < 0.01) {
            return Err(format!("icon: {} looks like {}", file.display(), other.display()));
        }
        pictures.push((file, picture));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::fill::Picture;
    use super::*;
    use crate::areas::tests::Folder;

    /// Every release has its icon and shows it, in this repository as it is.
    #[test]
    fn every_release_has_an_icon_of_its_own() {
        fits(&crate::root().join("docs/releases")).unwrap();
        ready(&crate::root().join("docs/releases"), RELEASE).unwrap();
    }

    /// No release goes out with the icon of another one, without its pictures, or without showing them, until 1.0.
    #[test]
    fn a_release_with_an_old_icon_is_refused() {
        let folder = Folder::new();
        let folder = &folder.0;
        fs::create_dir(folder).unwrap();
        let refused = |version: &str, why: &str| {
            let said = ready(folder, version).unwrap_err();
            assert!(said.contains(why), "{version}: {said}");
        };
        let text = |version: &str, text: &str| fs::write(folder.join(format!("{version}.md")), text).unwrap();
        refused(RELEASE, &format!("{RELEASE}.png: "));
        write(folder).unwrap();
        ready(folder, RELEASE).unwrap();
        // The text of a release shows both pictures first of all, by the address that they keep.
        text(RELEASE, &format!("{}\nWhat is new.", head(RELEASE)));
        ready(folder, RELEASE).unwrap();
        for (from, to) in [("", "What is new.\n"), ("-debug.png", ".png"), ("/v0.", "/main/v0."), ("alt=\"The", "alt=\"\" title=\"The")] {
            text(RELEASE, &head(RELEASE).replacen(from, to, 1));
            refused(RELEASE, "does not begin with its icon");
        }
        text(RELEASE, &head(RELEASE));

        // The next one, while the drawing is still that of the last.
        refused("0.99.0", &format!("0.99.0 has the icon of {RELEASE}"));
        // Its pictures are missing, or are the old ones, or look like them to whoever does not count pixels.
        text("0.99.0", &head("0.99.0"));
        refused(RELEASE, "0.99.0.png: ");
        let old = |name: &str| fs::read(folder.join(format!("{RELEASE}{name}.png"))).unwrap();
        let place = |name: &str| folder.join(format!("0.99.0{name}.png"));
        NAMES.into_iter().for_each(|name| fs::write(place(name), old(name)).unwrap());
        refused(RELEASE, "0.99.0-debug.png looks like");
        let changed = |name: &str, rows: usize| {
            let Picture { size, mut rgba } = png::read(&old(name)).unwrap();
            rgba[4 * size * 60..4 * size * (60 + rows)].iter_mut().for_each(|n| *n ^= 0x40);
            fs::write(place(name), png::png(&Picture { size, rgba })).unwrap();
        };
        NAMES.into_iter().for_each(|name| changed(name, 1));
        refused(RELEASE, "0.99.0-debug.png looks like");
        NAMES.into_iter().for_each(|name| changed(name, 8));
        ready(folder, RELEASE).unwrap();
        // And the pictures of this one have to be what is drawn now.
        fs::write(folder.join(format!("{RELEASE}.png")), fs::read(place("")).unwrap()).unwrap();
        refused(RELEASE, &format!("{RELEASE}.png is another drawing: cargo run -p xtask -- icon --release"));
        write(folder).unwrap();

        // The first one had none, and stays as it is. From 1.0.0 on an icon may stay, too.
        for version in ["0.1.0", "1.0.0", "1.2.3"] {
            text(version, "What is new.");
            ready(folder, version).unwrap();
        }
        for version in ["0.2", "0.2.0.1", "next", "0.2.x"] {
            refused(version, "is no version");
        }
    }

    /// The first screen of the repository and the page about the icon show the newest one, and that page has all of them.
    #[test]
    fn the_documents_show_every_icon() {
        let read = |file: &str| fs::read_to_string(crate::root().join(file)).unwrap();
        assert!(read("README.md").contains(&format!("<img src=\"docs/releases/{RELEASE}.png\"")), "README.md shows an old icon");
        let page = read("docs/parts/icon.md");
        let mut rows = 0;
        for file in fs::read_dir(crate::root().join("docs/releases")).unwrap() {
            let name = file.unwrap().file_name().into_string().unwrap();
            if let Some(version) = name.strip_suffix("-debug.png") {
                let row = page.lines().find(|line| line.starts_with(&format!("| {version} | "))).unwrap_or_default();
                let shown = ["", "-debug"].map(|which| format!("../releases/{version}{which}.png"));
                assert!(shown.iter().all(|picture| row.contains(picture)), "docs/parts/icon.md has no row for {version}");
                rows += 1;
            }
        }
        assert!(rows > 0);
    }
}
