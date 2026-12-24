//! The stars that come with the program: the way in for them, which leads through the gate (`atlas_gate`).

use crate::Args;
use crate::land::{named_file, read};
use alloc::string::{String, ToString};
use atlas_engine::Engine;
use atlas_frame::Features;
use atlas_geo::stars::Stars;

/// Gives the engine the stars, if they are switched on, and returns them. Without their file the program
/// goes on without stars, and says so. But if somebody named one, it is an error not to show what they
/// asked for.
pub fn give(args: &Args, features: Features, engine: &mut Engine) -> Result<Option<Stars>, String> {
    if !features.contains(Features::STARS) {
        return Ok(None);
    }
    load(args, engine).map(Some).or_else(|why| {
        if args.stars.is_some() {
            return Err(why);
        }
        crate::complain("no stars", &why);
        Ok(None)
    })
}

/// Gives the engine the stars out of their file, and returns them.
pub fn load(args: &Args, engine: &mut Engine) -> Result<Stars, String> {
    let stars = read(&named_file(args, &args.stars, "--stars", "stars.lights")?, atlas_gate::stars)?;
    engine.set_stars(Some(&stars)).map_err(|e| e.to_string())?;
    Ok(stars)
}
