//! `land`, `lakes` and `ice`: make what the engine draws out of Natural Earth's files.

use atlas_assembler::{filled, square_km, union};
use atlas_geo::Areas;
use atlas_geo::mosaic::Cover;
use std::fs;
use std::path::Path;

/// On the last level a step is 49 m. Natural Earth's finest maps are made for a size at which
/// ten kilometres are a millimetre.
const LEVELS: u8 = 7;

/// Square kilometres. Between the ice of Antarctica and its shelves, which are in two files, are
/// thousands of gaps, a few metres wide and all of them smaller than this. No rock that rises
/// out of the ice is, in either file, and no island in a lake.
const GAP: f64 = 1.0;

/// No shapefile that is meant here is larger unpacked.
const LARGEST: usize = 64 << 20;

/// The areas of an archive that has a shapefile of its own name in it.
fn areas(name: &str, archive: &Path) -> Result<Areas, String> {
    let bytes = fs::read(archive).map_err(|e| format!("{name}: {}: {e}", archive.display()))?;
    let shapes = archive.with_extension("shp");
    let shapes = shapes.file_name().and_then(|file| file.to_str()).ok_or_else(|| format!("{name}: a file without a name"))?;
    let refused = |refused| format!("{name}: {shapes} is refused: {refused}");
    let unpacked = atlas_gate::unzip(&bytes, shapes, LARGEST).map_err(refused)?;
    let (areas, left_out) = atlas_gate::shapefile_areas_without_narrow(&unpacked).map_err(refused)?;
    println!("{name}: {shapes}: {} areas, {} rings, {} corners", areas.len(), areas.rings().len(), areas.places().len());
    if left_out > 0 {
        println!("{name}: {shapes}: {left_out} rings are too narrow for 1e-7 degrees");
    }
    Ok(areas)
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
    let mut all = archives.iter().map(|archive| areas(name, Path::new(archive))).collect::<Result<Vec<Areas>, String>>()?;
    // Areas that overlap or touch are one. Land is as it should be.
    if name != "land" {
        let one = union(&all);
        let whole = filled(&one, GAP);
        println!("{name}: together {} rings, {} corners", whole.rings().len(), whole.places().len());
        let holes = |areas: &Areas| areas.rings().map(square_km).filter(|size| *size < 0.0).map(f64::abs).collect::<Vec<f64>>();
        let (gaps, left) = (holes(&one).into_iter().filter(|size| *size < GAP), holes(&whole));
        println!(
            "{name}: {} gaps are closed, of {:.2} square kilometres at most; the smallest hole that is left has {:.2}",
            gaps.clone().count(),
            gaps.fold(0.0, f64::max),
            left.into_iter().fold(f64::INFINITY, f64::min)
        );
        all = vec![whole];
    }
    let mosaic = atlas_assembler::mosaic(&all[0], LEVELS).map_err(|why| format!("{name}: {why}"))?;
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
    // Nothing that the engine would not take.
    if atlas_gate::mosaic(&file, memory).map_err(|refused| format!("{name}: what was made is refused: {refused}"))? != mosaic {
        return Err(format!("{name}: what was written is not what is read"));
    }
    // What comes out, and ships.
    let ships = format!("assets/{name}.mosaic");
    let path = root.join(&ships);
    if check {
        if fs::read(&path).map_err(|e| format!("{name}: {ships}: {e}"))? != file {
            return Err(format!("{name}: {ships} is not what is made of {}", archives.join(" and ")));
        }
        println!("{name}: {ships} is what is made of {}, to the byte", archives.join(" and "));
        return Ok(());
    }
    fs::create_dir_all(path.parent().unwrap_or(root)).map_err(|e| format!("{name}: {e}"))?;
    fs::write(&path, &file).map_err(|e| format!("{name}: {ships}: {e}"))?;
    println!("{name}: wrote {ships}, {} bytes; {memory} bytes in memory", file.len());
    Ok(())
}
