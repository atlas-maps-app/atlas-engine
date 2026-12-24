//! `land`, `lakes` and `ice`: make what the engine draws out of Natural Earth's files.

use atlas_assembler::{filled, holes, union, up_to_the_end};
use atlas_geo::mosaic::Cover;
use atlas_geo::{Areas, Place};
use std::fs;
use std::path::Path;

/// On the last level a step is 49 m. Natural Earth's finest maps are made for a size at which
/// ten kilometres are a millimetre.
pub const LEVELS: u8 = 7;

/// Square kilometres. Between the ice of Antarctica and its shelves, which are in two files, are
/// thousands of gaps, a few metres wide and all of them smaller than this. No rock that rises
/// out of the ice is, in either file, and no island in a lake.
const GAP: f64 = 1.0;

/// Steps of 1e-7 degrees. West of Antarctica's 180th meridian its ice ends on it, east of it up
/// to 0.0003 degrees before: a cut of a few metres, all through the Ross Ice Shelf. No other
/// outline in any of the files comes closer to the end of the map than 0.0007 degrees.
const END: i32 = Place::DEGREE / 2000;

/// No shapefile that is meant here is larger unpacked.
const LARGEST: usize = 64 << 20;

/// A file out of an archive, the one that has its name with another ending.
pub fn unpacked(name: &str, archive: &Path, ending: &str) -> Result<(String, Vec<u8>), String> {
    let bytes = fs::read(archive).map_err(|e| format!("{name}: {}: {e}", archive.display()))?;
    let file = archive.with_extension(ending);
    let file = file.file_name().and_then(|file| file.to_str()).ok_or_else(|| format!("{name}: a file without a name"))?;
    let unpacked = atlas_gate::unzip(&bytes, file, LARGEST).map_err(|refused| format!("{name}: {file} is refused: {refused}"))?;
    Ok((file.to_string(), unpacked))
}

/// The areas of an archive that has a shapefile of its own name in it.
fn areas(name: &str, archive: &Path) -> Result<Areas, String> {
    let (shapes, unpacked) = unpacked(name, archive, "shp")?;
    let areas = atlas_gate::shapefile_areas_without_narrow(&unpacked);
    let (areas, left_out) = areas.map_err(|refused| format!("{name}: {shapes} is refused: {refused}"))?;
    println!("{name}: {shapes}: {} areas, {} rings, {} corners", areas.len(), areas.rings().len(), areas.places().len());
    if left_out > 0 {
        println!("{name}: {shapes}: {left_out} rings are too narrow for 1e-7 degrees");
    }
    Ok(areas)
}

/// Writes what ships, or proves that what is there is the same.
pub fn ship(root: &Path, name: &str, ships: &str, file: &[u8], check: bool, archives: &[&str]) -> Result<(), String> {
    let path = root.join(ships);
    if check {
        if fs::read(&path).map_err(|e| format!("{name}: {ships}: {e}"))? != file {
            return Err(format!("{name}: {ships} is not what is made of {}", archives.join(" and ")));
        }
        println!("{name}: {ships} is what is made of {}, to the byte", archives.join(" and "));
        return Ok(());
    }
    fs::create_dir_all(path.parent().unwrap_or(root)).map_err(|e| format!("{name}: {e}"))?;
    fs::write(&path, file).map_err(|e| format!("{name}: {ships}: {e}"))?;
    println!("{name}: wrote {ships}, {} bytes", file.len());
    Ok(())
}

pub fn command(root: &Path, name: &str, options: &[&str]) -> Result<(), String> {
    let archives = ["ne_10m_land.zip", "ne_10m_lakes.zip", "ne_10m_glaciated_areas.zip> <ne_10m_antarctic_ice_shelves_polys.zip"];
    let (usage, count) = match name {
        "land" => (archives[0], 1),
        "lakes" => (archives[1], 1),
        _ => (archives[2], 2),
    };
    let check = options.first() == Some(&"--check");
    let archives = &options[usize::from(check)..];
    if archives.len() != count {
        return Err(format!("usage: cargo run -p xtask -- {name} [--check] <{usage}>"));
    }
    let all = archives.iter().map(|archive| areas(name, Path::new(archive))).collect::<Result<Vec<Areas>, String>>()?;
    let ended: Vec<Areas> = all.iter().map(|areas| up_to_the_end(areas, END)).collect();
    let near = |p: &&Place| (1..END).contains(&(180 * Place::DEGREE - p.lon().abs()));
    let moved = all.iter().flat_map(Areas::places).filter(near).count();
    // Areas that overlap or touch are one.
    let one = union(&ended).map_err(|why| format!("{name}: {why}"))?;
    let filled = filled(&one, GAP)?;
    println!("{name}: together {} rings, {} corners; {moved} are put on the end of the map", filled.rings().len(), filled.places().len());
    let gaps = || holes(&one).map(|(_, size)| size).filter(|size| *size < GAP);
    println!(
        "{name}: {} gaps are closed, of {:.2} square kilometres at most; the smallest hole that is left has {:.2}",
        gaps().count(),
        gaps().fold(0.0, f64::max),
        holes(&filled).map(|(_, size)| size).fold(f64::INFINITY, f64::min)
    );
    let mosaic = atlas_assembler::mosaic(&filled, LEVELS).map_err(|why| format!("{name}: {why}"))?;
    let file = atlas_assembler::write(&mosaic);

    for level in 0..LEVELS {
        let (mut pieces, mut parts, mut corners) = (0, 0, 0);
        for (i, piece) in mosaic.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == level) {
            pieces += 1;
            parts += usize::from(matches!(piece.cover, Cover::Part { .. }));
            corners += mosaic.chains(i).map(<[_]>::len).sum::<usize>();
        }
        println!("{name}: level {level}: {pieces} pieces, {parts} with outlines of {corners} corners");
    }
    let memory = mosaic.size().bytes().unwrap_or(usize::MAX);
    println!("{name}: {memory} bytes in memory");
    // Nothing that the engine would not take.
    if atlas_gate::mosaic(&file, memory).map_err(|refused| format!("{name}: what was made is refused: {refused}"))? != mosaic {
        return Err(format!("{name}: what was written is not what is read"));
    }
    ship(root, name, &format!("assets/{name}.mosaic"), &file, check, archives)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A folder of its own, in which there may be a map and what is made of it.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new() -> Self {
            let unique = format!("atlas-areas-{}-{:?}", std::process::id(), std::thread::current().id());
            Self(std::env::temp_dir().join(unique))
        }

        /// Makes the lakes of areas of one ring each, longitude first in steps, or `--check`s them.
        fn lakes(&self, options: &[&str], areas: &[&[[i32; 2]]]) -> Result<Vec<u8>, String> {
            let map = self.0.join("ne_10m_lakes.zip");
            fs::create_dir_all(&self.0).unwrap();
            fs::write(&map, archive(&[("ne_10m_lakes.shp", &shapefile(areas))])).unwrap();
            command(&self.0, "lakes", &[options, &[map.to_str().unwrap()]].concat())?;
            Ok(fs::read(self.0.join("assets/lakes.mosaic")).unwrap())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Areas of one ring each, longitude first, in steps.
    pub fn shapefile(areas: &[&[[i32; 2]]]) -> Vec<u8> {
        let shape = |(i, ring): (usize, &&[[i32; 2]])| {
            // The last corner is the first one again.
            let corners = ring.iter().chain(&ring[..1]).flatten().map(|steps| f64::from(*steps) / f64::from(Place::DEGREE));
            let words = 24 + 8 * (ring.len() as u32 + 1);
            let mut out = [i as u32 + 1, words].map(u32::to_be_bytes).concat();
            out.extend(5u32.to_le_bytes());
            out.extend([0; 32]);
            out.extend([1, ring.len() as u32 + 1, 0].map(u32::to_le_bytes).concat());
            out.extend(corners.flat_map(f64::to_le_bytes));
            out
        };
        let shapes: Vec<u8> = areas.iter().enumerate().flat_map(shape).collect();
        let mut out = 9994u32.to_be_bytes().to_vec();
        out.extend([0; 20]);
        out.extend((50 + shapes.len() as u32 / 2).to_be_bytes());
        out.extend([1000u32, 5].map(u32::to_le_bytes).concat());
        out.extend([0; 64]);
        out.extend(shapes);
        out
    }

    /// Files, not packed.
    pub fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let bit = |sum: u32, _| if sum & 1 == 1 { sum >> 1 ^ 0xedb8_8320 } else { sum >> 1 };
        let (mut out, mut directory) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let sum = !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), bit));
            let size = data.len() as u32;
            let mut facts = [20, 0, 0, 0x6000, 0x5c21].map(u16::to_le_bytes).concat();
            facts.extend([sum, size, size].map(u32::to_le_bytes).concat());
            facts.extend([name.len() as u16, 0].map(u16::to_le_bytes).concat());
            let at = (out.len() as u32).to_le_bytes();
            directory.extend([b"PK\x01\x02\x14\x03", facts.as_slice(), &[0; 10], &at, name.as_bytes()].concat());
            out.extend([b"PK\x03\x04", facts.as_slice(), name.as_bytes(), data].concat());
        }
        let (count, at) = ((files.len() as u16).to_le_bytes(), out.len() as u32);
        let end = [directory.len() as u32, at].map(u32::to_le_bytes).concat();
        out.extend(directory);
        out.extend([b"PK\x05\x06\0\0\0\0", count.as_slice(), &count, &end, &[0; 2]].concat());
        out
    }

    const ISLAND: [[i32; 2]; 4] =
        [[100_000_000, 100_000_000], [100_000_000, 120_000_000], [120_000_000, 120_000_000], [120_000_000, 100_000_000]];
    const EAST: i32 = 180 * Place::DEGREE;

    #[test]
    fn what_is_made_of_a_map_is_proved_to_be_made_of_it() {
        let folder = Folder::new();
        let made = folder.lakes(&[], &[&ISLAND]).unwrap();
        assert_eq!(folder.lakes(&["--check"], &[&ISLAND]).unwrap(), made);
        let other = ISLAND.map(|[lon, lat]| [lon, lat + 10_000]);
        let why = folder.lakes(&["--check"], &[&other]).unwrap_err();
        assert!(why.contains("assets/lakes.mosaic is not what is made of"), "{why}");
        // Nor does it write then.
        assert_eq!(folder.lakes(&["--check"], &[&ISLAND]).unwrap(), made);
    }

    /// Two islands at the end of the map, a metre wide: nothing is left of them when their corners are put on
    /// it. (How many those are was counted before and after, and there were less than none.)
    #[test]
    fn what_vanishes_at_the_end_of_the_map_does_no_harm() {
        let folder = Folder::new();
        let island = folder.lakes(&[], &[&ISLAND]).unwrap();
        let narrow = [[EAST, 200_000_000], [EAST - 200, 200_000_000], [EAST, 200_000_100]];
        let there = narrow.map(|[lon, lat]| [-lon, lat]);
        assert_eq!(folder.lakes(&[], &[&narrow, &ISLAND, &[there[0], there[2], there[1]]]).unwrap(), island);
    }
}
