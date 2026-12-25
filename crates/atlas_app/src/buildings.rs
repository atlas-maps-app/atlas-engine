//! Buildings out of a file that somebody names (`--buildings`): none come with the program. The way in leads through
//! the gate (`atlas_gate`), and their meshes are made here, once, when the file is read.

use crate::Args;
use crate::land::read;
use alloc::format;
use alloc::string::{String, ToString};
use atlas_engine::Engine;
use atlas_frame::Features;
use atlas_gate::buildings::{File, Room};
use atlas_houses::{Houses, Maker, Meshes};
use atlas_sys::Path;

/// The most memory that the meshes of all buildings may take on the GPU. That is enough for some 200,000 of them.
const MOST: usize = 64 << 20;

/// Gives the engine the buildings out of the file that was named, if there is one, and returns what frames need of them.
/// Whoever names one wants to see it, so it is an error if they cannot.
pub fn give(args: &Args, features: Features, engine: &mut Engine) -> Result<Option<Houses>, String> {
    if !features.contains(Features::BUILDINGS) {
        return Ok(None);
    }
    load(args, engine).map(Some)
}

/// Gives the engine the buildings out of their file, and returns what frames need of them. Says whose map it is.
pub fn load(args: &Args, engine: &mut Engine) -> Result<Houses, String> {
    let file = args.buildings.as_ref().ok_or("none come with the program; --buildings FILE says where some are")?;
    let (houses, meshes, notice) = read(&Path::from(file), meshes)?.map_err(|why| format!("{file}: {why}"))?;
    let given = engine.set_depth(true).and_then(|()| engine.set_houses(Some(&meshes)));
    if let Err(why) = given {
        take_away(engine)?;
        return Err(why.to_string());
    }
    crate::say(format_args!("buildings: {notice}"));
    Ok(houses)
}

/// The engine has none then, nor anything that only they need.
pub fn take_away(engine: &mut Engine) -> Result<(), String> {
    engine.set_houses(None).and_then(|()| engine.set_depth(false)).map_err(|e| e.to_string())
}

/// The meshes of all buildings in a file, and where that says its map comes from. Or why there are none, if there is
/// nothing wrong with the file.
type Made = Result<(Houses, Meshes, String), &'static str>;

fn meshes(file: &[u8], limit: usize) -> Result<Made, atlas_gate::Refused> {
    let file = File::new(file, limit)?;
    let mut room = Room::of(&file.size);
    let mut maker = Maker::new(MOST);
    for (tile, mut solids) in file.tiles() {
        maker.tile(tile, file.steps(tile.level));
        while let Some(next) = solids.next(&mut room)? {
            if let Err(why) = maker.add(&next.solid, next.joined) {
                return Ok(Err(why.text()));
            }
        }
    }
    let made = maker.finish().ok_or("there is no building in it");
    Ok(made.map(|(houses, meshes)| (houses, meshes, file.notice.to_string())))
}
