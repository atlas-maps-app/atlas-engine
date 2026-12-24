//! The names that come with the program: where their files are, and the way in, which leads through
//! the gate (`atlas_gate`).

use crate::Args;
use crate::land::{own_file, read};
use alloc::format;
use alloc::string::{String, ToString};
use atlas_engine::Engine;
use atlas_frame::Features;
use atlas_names::{Names, Words};
use atlas_sys::Path;

/// Gives the engine the names, if they are switched on, and returns what frames need of them. Without
/// their files the program goes on without names, and says so. But if somebody named one of the
/// files, it is an error not to show what they asked for.
pub fn give(args: &Args, features: Features, engine: &mut Engine) -> Result<Option<Names>, String> {
    if !features.contains(Features::NAMES) {
        return Ok(None);
    }
    let given = load(args).and_then(|(names, words)| engine.set_names(Some(&words)).map(|()| names).map_err(|e| e.to_string()));
    match given {
        Ok(names) => Ok(Some(names)),
        Err(why) if args.names.is_some() || args.letters.is_some() => Err(why),
        Err(why) => {
            crate::complain("no names", &why);
            Ok(None)
        }
    }
}

/// The names and the letters they are written with, out of their files.
pub fn load(args: &Args) -> Result<(Names, Words), String> {
    let path = |named: &Option<String>, option: &str, own: &str| match named {
        Some(named) => Ok(Path::from(named)),
        None => own_file(args, own).ok_or_else(|| format!("{own} is not where it should be; {option} FILE says where it is")),
    };
    let drawn = path(&args.letters, "--letters", "open_sans.letters")?;
    let letters = read(&drawn, atlas_gate::letters)?;
    let path = path(&args.names, "--names", "places.names")?;
    let names = read(&path, atlas_gate::names)?;
    // (Each is right by itself. It may be either that the other one does not go with.)
    Names::new(&names, &letters).map_err(|why| format!("{path} with {drawn}: {why}"))
}
