//! The ground as a surface with real heights (`--ground`), out of the same file as light and shadow on it: the way in
//! leads through the gate (`atlas_gate`), and all of it is read once, at one level of detail.

use crate::Args;
use crate::land::{LARGEST, bytes, named_file, wrong};
use alloc::string::{String, ToString};
use atlas_engine::Engine;
use atlas_frame::Features;
use atlas_gate::Heights;
use atlas_geo::cube::{FACES, Tile};
use atlas_ground::{Ground, Maker};

/// The finest level of a file that is taken: 6 MB for the GPU, with cells of 12.5 km. (It is the last one of the file that
/// ships. One more would be four times as much, for all of the globe at once.)
const LEVEL: u8 = 3;

/// Gives the engine the ground, if somebody asked for it, and returns what frames need of it. Then it is an error if they
/// cannot have it.
pub fn give(args: &Args, features: Features, engine: &mut Engine) -> Result<Option<Ground>, String> {
    if !features.contains(Features::GROUND) {
        return Ok(None);
    }
    let path = named_file(args, &args.heights, "--heights", "ground.heights")?;
    let file = bytes(&path)?;
    let heights = Heights::new(&file, file.len() as u64, LARGEST).map_err(|refused| wrong(&path, &refused))?;
    let level = LEVEL.min(heights.levels() - 1);
    let (mut way, mut maker, along) = (heights.way(&file), Maker::new(level), 1u32 << level);
    for (face, y, x) in (0..FACES).flat_map(|face| (0..along).flat_map(move |y| (0..along).map(move |x| (face, y, x)))) {
        let tile = Tile { level, face, x, y };
        maker.add(tile, way.to(tile).map_err(|refused| wrong(&path, &refused))?);
    }
    let (ground, surface) = maker.finish().ok_or("--ground: nothing is above the sea in that file")?;
    engine.set_ground(Some(&surface)).map_err(|e| e.to_string())?;
    Ok(Some(ground))
}
