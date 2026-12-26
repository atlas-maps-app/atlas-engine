//! The icon as a Mac wants it: one file with a picture for each size ("icns"). `iconutil` makes that file out of our pictures. It is on
//! every Mac, and bundles are made on Macs only.
//!
//! On a Mac a program brings its shape along: a square of 824 in a picture of 1024 with round corners, and nothing around it, as
//! Apple's template for icons has it.

use super::fill::{Picture, draw};
use super::{Drawing, Look, Shape, TILE, drawing, png};
use std::fs;
use std::path::Path;
use std::process::Command;

/// What `iconutil` calls each size, and how many pixels that is. (It also knows 16, 128 and 256 for displays with twice as many pixels.
/// Those would be the pictures of 32, 256 and 512 pixels once more, and without them the file is a quarter smaller.)
const SIZES: [(&str, usize); 7] =
    [("16x16", 16), ("32x32", 32), ("32x32@2x", 64), ("128x128", 128), ("256x256", 256), ("512x512", 512), ("512x512@2x", 1024)];

fn picture(look: Look, size: usize) -> Result<Picture, String> {
    let Drawing { background, foreground, .. } = drawing(look);
    let side = 72.0 / 824.0 * 1024.0;
    draw(&[background, foreground].concat(), Some(&Shape::area(TILE, 0)), 54.0 - side / 2.0, side, size)
}

/// The file with the icon. `folder` is for its pictures: it is made here, and gone afterwards. Its name has to end in `.iconset`, or
/// `iconutil` does not take it.
pub fn icns(look: Look, folder: &Path) -> Result<Vec<u8>, String> {
    made_by("iconutil", look, folder)
}

fn made_by(tool: &str, look: Look, folder: &Path) -> Result<Vec<u8>, String> {
    let wrong = |e: std::io::Error| format!("icon: {}: {e}", folder.display());
    let file = folder.with_extension("icns");
    fs::create_dir(folder).map_err(wrong)?;
    let made = || {
        for (name, size) in SIZES {
            fs::write(folder.join(format!("icon_{name}.png")), png::png(&picture(look, size)?)).map_err(wrong)?;
        }
        let done = Command::new(tool).args(["--convert", "icns"]).arg(folder).arg("-o").arg(&file).output();
        let done = done.map_err(|e| format!("icon: this machine has no {tool}, and without it there would be no icon: {e}"))?;
        if !done.status.success() {
            return Err(format!("icon: {tool}: {}", String::from_utf8_lossy(&done.stderr).trim()));
        }
        fs::read(&file).map_err(wrong)
    };
    let made = made();
    // Whatever came of it, nothing is left for the next time to stumble over.
    let _ = fs::remove_file(&file);
    fs::remove_dir_all(folder).map_err(wrong)?;
    made
}

#[cfg(test)]
mod tests {
    use super::super::tests::read_any;
    use super::super::{DEBUG, FOR_EVERYBODY};
    use super::*;
    use crate::areas::tests::Folder;

    /// In every size it has the shape that Apple's template has: 824 of 1024, with round corners, and nothing around it.
    #[test]
    fn a_mac_gets_the_shape_that_it_wants() {
        for (_, size) in SIZES {
            let picture = picture(FOR_EVERYBODY, size).unwrap();
            let there = |x: usize, y: usize| picture.rgba[4 * (y * size + x) + 3];
            for wide in [(0..size).map(|x| there(x, size / 2)).collect::<Vec<_>>(), (0..size).map(|y| there(size / 2, y)).collect()] {
                let row: f64 = wide.iter().map(|&n| f64::from(n) / 255.0).sum();
                assert!((row / size as f64 - 824.0 / 1024.0).abs() < 0.001, "{size}: {row} pixels wide");
                assert_eq!([wide[0], wide[size / 2], wide[size - 1]], [0, 255, 0], "{size}");
            }
            // Its corner is round: 103 of 1024 is just inside of a square one.
            assert_eq!(there(103 * size / 1024, 103 * size / 1024), 0, "{size}");
        }
    }

    /// A Mac reads out of the file what was drawn, in every size and in no other one. The same drawing makes the same file, and the
    /// pictures are gone afterwards. (Only on a Mac.)
    #[test]
    fn a_mac_reads_the_pictures_as_they_were_drawn() {
        if !cfg!(target_os = "macos") {
            return;
        }
        let folder = Folder::new();
        fs::create_dir(&folder.0).unwrap();
        let [parts, one, png] = ["parts.iconset", "one.icns", "one.png"].map(|name| folder.0.join(name));
        let [bytes, again, other] = [FOR_EVERYBODY, FOR_EVERYBODY, DEBUG].map(|look| icns(look, &parts).unwrap());
        assert!(bytes == again && bytes != other && fs::read_dir(&folder.0).unwrap().count() == 0);
        assert!(bytes.len() < 250_000, "{} bytes are more than its budget", bytes.len());

        // The file is a list of pictures, each with its name and how long it is. `sips` reads one of them, so each gets a file of its
        // own. (`iconutil` takes them apart as well, but not as it has put them in: at the edges of the two smallest it takes the
        // colours for ones that are multiplied by how much there is of a pixel.)
        let mut sizes = Vec::new();
        let mut rest = &bytes[8..];
        while !rest.is_empty() {
            let long = u32::from_be_bytes(rest[4..8].try_into().unwrap());
            let (part, more) = rest.split_at(long as usize);
            rest = more;
            if part.starts_with(b"info") {
                continue;
            }
            fs::write(&one, [&b"icns"[..], &(long + 8).to_be_bytes(), part].concat()).unwrap();
            let done = Command::new("sips").args(["-s", "format", "png"]).arg(&one).arg("--out").arg(&png).output().unwrap();
            assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
            let theirs = read_any(&fs::read(&png).unwrap());
            let drawn = picture(FOR_EVERYBODY, theirs.size).unwrap();
            // (Where there is little of a pixel its colour is not kept to the last digit. What one sees of it is.)
            let seen = |pixel: &[u8], i: usize| f64::from(pixel[i]) * if i == 3 { 1.0 } else { f64::from(pixel[3]) / 255.0 };
            for (i, (a, b)) in theirs.rgba.chunks(4).zip(drawn.rgba.chunks(4)).enumerate() {
                assert!((0..4).all(|c| (seen(a, c) - seen(b, c)).abs() <= 1.0), "{}, pixel {i}: {a:?}, and not {b:?}", theirs.size);
            }
            sizes.push(theirs.size);
        }
        sizes.sort();
        assert_eq!(sizes, SIZES.map(|(_, size)| size));
    }

    /// Where the tool is missing, or does not want the pictures, one is told so, and nothing is left over.
    #[test]
    fn whoever_has_no_iconutil_is_told_so() {
        let folder = Folder::new();
        fs::create_dir(&folder.0).unwrap();
        let said = made_by("no-iconutil-here", FOR_EVERYBODY, &folder.0.join("parts.iconset")).unwrap_err();
        assert!(said.contains("this machine has no no-iconutil-here, and without it there would be no icon"), "{said}");
        if cfg!(target_os = "macos") {
            // (It goes by the name of the folder.)
            let said = icns(FOR_EVERYBODY, &folder.0.join("parts")).unwrap_err();
            assert!(said.starts_with("icon: iconutil: "), "{said}");
        }
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
    }
}
