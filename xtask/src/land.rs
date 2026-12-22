//! `land`: makes the land that the engine draws out of Natural Earth's.

use atlas_geo::mosaic::Cover;
use std::fs;
use std::path::Path;

/// What comes out, and ships.
const FILE: &str = "assets/land.mosaic";

/// On the last level a step is 49 m. Natural Earth's finest land is made for maps on which
/// ten kilometres are a millimetre.
const LEVELS: u8 = 7;

/// No shapefile that is meant here is larger unpacked.
const LARGEST: usize = 64 << 20;

pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
    let (check, archive) = match options {
        ["--check", archive] => (true, Path::new(archive)),
        [archive] => (false, Path::new(archive)),
        _ => return Err("usage: cargo run -p xtask -- land [--check] <ne_10m_land.zip>".into()),
    };
    let bytes = fs::read(archive).map_err(|e| format!("land: {}: {e}", archive.display()))?;
    let shapes = archive.with_extension("shp");
    let shapes = shapes.file_name().and_then(|name| name.to_str()).ok_or("land: a file without a name")?;
    let refused = |what: &'static str| move |refused| format!("land: {what} is refused: {refused}");
    let unpacked = atlas_gate::unzip(&bytes, shapes, LARGEST).map_err(refused("the archive"))?;
    let areas = atlas_gate::shapefile_areas(&unpacked).map_err(refused("the shapefile"))?;
    let mosaic = atlas_assembler::mosaic(&areas, LEVELS).map_err(|why| format!("land: {why}"))?;
    let file = atlas_assembler::write(&mosaic);

    println!("land: {} areas, {} rings, {} corners", areas.len(), areas.rings().len(), areas.places().len());
    for level in 0..LEVELS {
        let (mut pieces, mut parts, mut corners) = (0, 0, 0);
        for (i, piece) in mosaic.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == level) {
            pieces += 1;
            parts += usize::from(matches!(piece.cover, Cover::Part { .. }));
            corners += mosaic.chains(i).map(<[_]>::len).sum::<usize>();
        }
        println!("land: level {level}: {pieces} pieces, {parts} with a coast of {corners} corners");
    }
    let memory = mosaic.size().bytes().unwrap_or(usize::MAX);
    // Nothing that the engine would not take.
    if atlas_gate::mosaic(&file, memory).map_err(refused("what was made"))? != mosaic {
        return Err("land: what was written is not what is read".into());
    }
    let path = root.join(FILE);
    if check {
        if fs::read(&path).map_err(|e| format!("land: {FILE}: {e}"))? != file {
            return Err(format!("land: {FILE} is not what is made of {}", archive.display()));
        }
        println!("land: {FILE} is what is made of {}, to the byte", archive.display());
        return Ok(());
    }
    fs::create_dir_all(path.parent().unwrap_or(root)).map_err(|e| format!("land: {e}"))?;
    fs::write(&path, &file).map_err(|e| format!("land: {FILE}: {e}"))?;
    println!("land: wrote {FILE}, {} bytes; {memory} bytes in memory", file.len());
    Ok(())
}
