//! The land that comes with the program, and what is on it, that is lakes, ice, rivers, borders
//! and roads: where their files are, and the way in, which leads through the gate (`atlas_gate`).

use crate::Args;
use alloc::string::{String, ToString};
use alloc::{format, vec::Vec};
use atlas_engine::Engine;
use atlas_frame::{Features, Layer, Line};
use atlas_gate::Refused;
use atlas_land::{Corners, Ground, Land, Lines, Unfit};
use atlas_sys::Path;
use atlas_window::Shipped;

/// The largest file that is read, twenty times the largest that ships, and the most memory that
/// the areas in it may take. (To make corners of them for the GPU takes more for a moment: 250 MB
/// for the worst file that was tried. `atlas_land` limits their number.)
pub const LARGEST: usize = 64 << 20;

/// What there can be on the land: what it is called, and the file that comes with the program.
const ON_THE_LAND: [(Features, &str, &str); 5] = [
    (Features::LAKES, "lakes", "lakes.mosaic"),
    (Features::ICE, "ice", "ice.mosaic"),
    (Features::RIVERS, "rivers", "rivers.strokes"),
    (Features::BORDERS, "borders", "borders.strokes"),
    (Features::ROADS, "roads", "roads.strokes"),
];

/// What a part on the land is called. None: it is the land, or not on the ground.
pub fn name(part: Features) -> Option<&'static str> {
    ON_THE_LAND.iter().find(|(on_it, ..)| *on_it == part).map(|(_, name, _)| *name)
}

/// Gives the engine the land and what is on it, as far as that is switched on, and returns
/// what frames need of it. Without the land's file the program goes on without land, and says
/// so. But if somebody named one of the files, it is an error not to show what they asked for.
pub fn give(args: &Args, features: Features, engine: &mut Engine) -> Result<Option<Land>, String> {
    let files = [
        (Features::LAND, &args.land),
        (Features::LAKES, &args.lakes),
        (Features::ICE, &args.ice),
        (Features::RIVERS, &args.rivers),
        (Features::BORDERS, &args.borders),
        (Features::ROADS, &args.roads),
    ];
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
    let areas = Layer::ALL.into_iter().filter(|layer| !land.has(*layer)).map(Layer::feature);
    let lines = Line::ALL.into_iter().filter(|line| !land.has_line(*line)).map(Line::feature);
    areas.chain(lines).fold(features, Features::without)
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

/// What a file is read with.
pub type Reader<T> = fn(&[u8], usize) -> Result<T, Refused>;

/// The land and what is on it, as far as that is switched on, out of their files.
pub fn load(args: &Args, features: Features, asked: Asked) -> Result<Option<(Land, Corners)>, String> {
    if !features.contains(Features::LAND) {
        return Ok(None);
    }
    let path = named_file(args, &args.land, "--land", "land.mosaic")?;
    let land = read(&path, atlas_gate::mosaic)?;
    let on_it = OnTheLand { args, features, asked };
    let mut lakes = on_it.load(Features::LAKES, atlas_gate::mosaic)?;
    let mut ice = on_it.load(Features::ICE, atlas_gate::mosaic)?;
    let mut rivers = on_it.load(Features::RIVERS, atlas_gate::strokes)?;
    let mut borders = on_it.load(Features::BORDERS, atlas_gate::strokes)?;
    let mut roads = on_it.load(Features::ROADS, atlas_gate::strokes)?;
    loop {
        let ground = Ground { land: &land, lakes: lakes.as_ref(), ice: ice.as_ref() };
        let lines = Lines { rivers: rivers.as_ref(), borders: borders.as_ref(), roads: roads.as_ref() };
        let Unfit { part, why } = match Land::with(ground, lines) {
            Ok(all) => return Ok(Some(all)),
            Err(unfit) => unfit,
        };
        // The gate has nothing against its file, but it cannot be drawn. The others can.
        match part {
            Features::LAKES => lakes = None,
            Features::ICE => ice = None,
            Features::RIVERS => rivers = None,
            Features::BORDERS => borders = None,
            Features::ROADS => roads = None,
            _ => return Err(format!("{path}: {why}")),
        }
        let file = on_it.path(part).unwrap_or_default();
        on_it.go_without(part, format!("{file}: {why}"))?;
    }
}

/// Looks for what is on the land.
struct OnTheLand<'a> {
    args: &'a Args,
    features: Features,
    asked: Asked,
}

impl OnTheLand<'_> {
    /// The file that somebody named for a part, and the one that comes with the program.
    fn files(&self, part: Features) -> (&Option<String>, &'static str) {
        let named = match part {
            Features::LAKES => &self.args.lakes,
            Features::ICE => &self.args.ice,
            Features::RIVERS => &self.args.rivers,
            Features::BORDERS => &self.args.borders,
            _ => &self.args.roads,
        };
        (named, ON_THE_LAND.iter().find(|(on_it, ..)| *on_it == part).map_or("", |(.., own)| own))
    }

    /// Where a part is. What comes with the program is made for the land that does. So one that
    /// somebody names has only on it what they name too.
    fn path(&self, part: Features) -> Option<Path> {
        match self.files(part) {
            (Some(named), _) => Some(Path::from(named)),
            (None, _) if self.args.land.is_some() => None,
            (None, own) => own_file(self.args, own),
        }
    }

    /// One of its parts, if that is on and there is a file with nothing wrong in it.
    fn load<T>(&self, part: Features, reader: Reader<T>) -> Result<Option<T>, String> {
        if !self.features.contains(part) {
            return Ok(None);
        }
        let it = match self.path(part) {
            Some(path) => read(&path, reader),
            // It is no mistake if there is none. But who presses its key wants to know.
            None if self.asked == Asked::ToStart => return Ok(None),
            None => Err(format!("there is no {} for this land", self.files(part).1)),
        };
        match it {
            Ok(it) => Ok(Some(it)),
            Err(why) => self.go_without(part, why).map(|()| None),
        }
    }

    /// Says why a part is not shown. It is an error if the program starts and somebody named its
    /// file.
    fn go_without(&self, part: Features, why: String) -> Result<(), String> {
        if self.asked == Asked::ToStart && self.files(part).0.is_some() {
            return Err(why);
        }
        crate::complain(&format!("no {}", name(part).unwrap_or("land")), &why);
        Ok(())
    }
}

/// What is in a file, if there is nothing wrong with it. (Where the program comes in a package, a
/// name without a folder is that of a file in there.)
pub fn read<T>(path: &Path, reader: Reader<T>) -> Result<T, String> {
    reader(&bytes(path)?, LARGEST).map_err(|refused| wrong(path, &refused))
}

pub fn wrong(path: &Path, why: &dyn core::fmt::Display) -> String {
    format!("{path}: {why}")
}

/// All that is in it. (This is compiled once, and not for every kind of file.)
pub fn bytes(path: &Path) -> Result<Vec<u8>, String> {
    match Shipped::open(path) {
        Some(shipped) => shipped.read(LARGEST).map_err(|why| wrong(path, &why)),
        None => atlas_sys::read_file(path, LARGEST).map_err(|why| wrong(path, &why)),
    }
}

/// A file that comes with the program. The package of a phone and an application bundle have it
/// inside. Else it is next to the program, or where the repository has it, seen from where `cargo`
/// puts programs.
pub fn own_file(args: &Args, file: &str) -> Option<Path> {
    let shipped = Path::from(file);
    if Shipped::open(&shipped).is_some() {
        return Some(shipped);
    }
    let folder = args.program.as_ref()?.parent();
    let places: &[&str] = if args.bundled { &["../Resources"] } else { &[".", "../../assets"] };
    places.iter().map(|place| folder.join(place).join(file)).find(Path::is_file)
}

/// The file that somebody named with an option, or the one that comes with the program.
pub fn named_file(args: &Args, named: &Option<String>, option: &str, own: &str) -> Result<Path, String> {
    match named {
        Some(named) => Ok(Path::from(named)),
        None => own_file(args, own).ok_or_else(|| format!("{own} is not where it should be; {option} FILE says where it is")),
    }
}
