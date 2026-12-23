//! The land that comes with the program: where its file is, and the way in, which leads
//! through the gate (`atlas_gate`).

use crate::Args;
use atlas_engine::Engine;
use atlas_frame::Features;
use atlas_land::Land;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The largest file that is read, twenty times what ships, and the most memory that the areas
/// in it may take. (To make corners of them for the GPU takes more for a moment: 250 MB for the
/// worst file that was tried. `atlas_land` limits their number.)
const LARGEST: usize = 64 << 20;

/// Gives the engine the land, unless it is switched off, and returns what frames need of
/// it. Without its file the program goes on without land, and says so; that is an error
/// only for a file that somebody named.
pub fn give(args: &Args, features: Features, engine: &mut Engine) -> Result<Option<Land>, String> {
    if !features.contains(Features::LAND) {
        return Ok(None);
    }
    match load(args, engine) {
        Ok(land) => Ok(Some(land)),
        Err(why) if args.land.is_some() => Err(why),
        Err(why) => {
            crate::complain("no land", &why);
            Ok(None)
        }
    }
}

fn load(args: &Args, engine: &mut Engine) -> Result<Land, String> {
    let path = match &args.land {
        Some(named) => named.into(),
        None => own_file(args).ok_or("land.mosaic is not where it should be; --land FILE says where it is")?,
    };
    let mut file = Vec::new();
    let wrong = |why: &dyn std::fmt::Display| format!("{}: {why}", path.display());
    let about = std::fs::metadata(&path).map_err(|e| wrong(&e))?;
    if !about.is_file() {
        return Err(wrong(&"not a file")); // from a pipe one might wait for ever
    }
    if about.len() > LARGEST as u64 {
        return Err(wrong(&"too large"));
    }
    // (It may grow while it is read.)
    std::fs::File::open(&path).and_then(|f| f.take(LARGEST as u64).read_to_end(&mut file)).map_err(|e| wrong(&e))?;
    let mosaic = atlas_gate::mosaic(&file, LARGEST).map_err(|refused| wrong(&refused))?;
    let (land, corners) = Land::new(&mosaic).map_err(|why| wrong(&why))?;
    engine.set_land(Some(&corners)).map_err(|e| e.to_string())?;
    Ok(land)
}

/// The file that comes with the program. An application bundle has it inside. Else it is
/// next to the program, or where the repository has it, seen from where `cargo` puts
/// programs.
fn own_file(args: &Args) -> Option<PathBuf> {
    let folder = args.program.as_deref().and_then(Path::parent)?;
    let places: &[&str] = if args.bundled { &["../Resources/land.mosaic"] } else { &["land.mosaic", "../../assets/land.mosaic"] };
    places.iter().map(|place| folder.join(place)).find(|path| path.is_file())
}
