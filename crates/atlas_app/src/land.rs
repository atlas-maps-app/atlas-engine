//! The land that comes with the program, and the lakes and the ice on it: where their files
//! are, and the way in, which leads through the gate (`atlas_gate`).

use crate::Args;
use atlas_engine::Engine;
use atlas_frame::{Features, Layer};
use atlas_geo::mosaic::Mosaic;
use atlas_land::{Corners, Ground, Land};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The largest file that is read, twenty times the largest that ships, and the most memory that
/// the areas in it may take. (To make corners of them for the GPU takes more for a moment: 250 MB
/// for the worst file that was tried. `atlas_land` limits their number.)
const LARGEST: usize = 64 << 20;

/// Gives the engine the land and what is on it, as far as that is switched on, and returns
/// what frames need of it. Without the land's file the program goes on without land, and says
/// so. But if somebody named one of the files, it is an error not to show what they asked for.
pub fn give(args: &Args, features: Features, engine: &mut Engine) -> Result<Option<Land>, String> {
    let files = [(Features::LAND, &args.land), (Features::LAKES, &args.lakes), (Features::ICE, &args.ice)];
    let is_named = files.iter().any(|(part, file)| features.contains(*part) && file.is_some());
    let given = load(args, features, Asked::ToStart).and_then(|loaded| {
        let Some((land, corners)) = loaded else { return Ok(None) };
        engine.set_land(Some(&corners)).map_err(|e| e.to_string())?;
        Ok(Some(land))
    });
    given.or_else(|why| {
        if is_named {
            return Err(why);
        }
        crate::complain("no land", &why);
        Ok(None)
    })
}

/// The parts that are on, less those of the ground that are not there after all.
pub fn present(features: Features, land: Option<&Land>) -> Features {
    let Some(land) = land else { return features.without(Features::LAND) };
    let missing = Layer::ALL.into_iter().filter(|layer| !land.has(*layer));
    missing.fold(features, |features, layer| features.without(layer.feature()))
}

/// Why the files are read.
#[derive(Clone, Copy, PartialEq)]
pub enum Asked {
    /// The program starts. It does not if it cannot show what somebody named.
    ToStart,
    /// A key was pressed, which is no reason to end the program. It shows what it can, and
    /// says what it cannot.
    ByKey,
}

/// The land and what is on it, as far as that is switched on, out of their files.
pub fn load(args: &Args, features: Features, asked: Asked) -> Result<Option<(Land, Corners)>, String> {
    if !features.contains(Features::LAND) {
        return Ok(None);
    }
    let land = match &args.land {
        Some(named) => read(Path::new(named))?,
        None => read(&own_file(args, "land").ok_or("land.mosaic is not where it should be; --land FILE says where it is")?)?,
    };
    let on_it = |part: Features, named: &Option<String>, name: &str| {
        // What comes with the program is made for the land that does. So one that somebody names
        // has only on it what they name too.
        let path = match named {
            _ if !features.contains(part) => return Ok(None),
            Some(named) => Some(PathBuf::from(named)),
            None if args.land.is_some() => None,
            None => own_file(args, name),
        };
        let it = match path {
            Some(path) => read(&path).and_then(|it| match it.levels() == land.levels() {
                true => Ok(it),
                false => Err(format!("{}: this and the land do not have the same levels", path.display())),
            }),
            // It is no mistake if there is none. But who presses its key wants to know.
            None if asked == Asked::ToStart => return Ok(None),
            None => Err(format!("there is no {name}.mosaic for this land")),
        };
        match it {
            Ok(it) => Ok(Some(it)),
            Err(why) if asked == Asked::ToStart && named.is_some() => Err(why),
            Err(why) => {
                crate::complain(&format!("no {name}"), &why);
                Ok(None)
            }
        }
    };
    let (lakes, ice) = (on_it(Features::LAKES, &args.lakes, "lakes")?, on_it(Features::ICE, &args.ice, "ice")?);
    Ok(Some(Land::of(Ground { land: &land, lakes: lakes.as_ref(), ice: ice.as_ref() })?))
}

/// The areas in a file, if there is nothing wrong with it.
fn read(path: &Path) -> Result<Mosaic, String> {
    let mut file = Vec::new();
    let wrong = |why: &dyn std::fmt::Display| format!("{}: {why}", path.display());
    let about = std::fs::metadata(path).map_err(|e| wrong(&e))?;
    if !about.is_file() {
        return Err(wrong(&"not a file")); // from a pipe one might wait for ever
    }
    if about.len() > LARGEST as u64 {
        return Err(wrong(&"too large"));
    }
    // (It may grow while it is read.)
    std::fs::File::open(path).and_then(|f| f.take(LARGEST as u64).read_to_end(&mut file)).map_err(|e| wrong(&e))?;
    atlas_gate::mosaic(&file, LARGEST).map_err(|refused| wrong(&refused))
}

/// A file that comes with the program. An application bundle has it inside. Else it is next
/// to the program, or where the repository has it, seen from where `cargo` puts programs.
fn own_file(args: &Args, name: &str) -> Option<PathBuf> {
    let folder = args.program.as_deref().and_then(Path::parent)?;
    let places: &[&str] = if args.bundled { &["../Resources"] } else { &[".", "../../assets"] };
    places.iter().map(|place| folder.join(place).join(format!("{name}.mosaic"))).find(|path| path.is_file())
}
