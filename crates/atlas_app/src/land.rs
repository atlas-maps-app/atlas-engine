//! The land that comes with the program, and what is on it, that is lakes, ice, rivers, borders
//! and roads: where their files are, and the way in, which leads through the gate (`atlas_gate`).

use crate::Args;
use crate::world::World;
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::{format, vec::Vec};
use atlas_engine::{Engine, GpuError, Scene, Settings, build_frame_turned};
use atlas_frame::{Features, Frame, View};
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

/// The land and what is on it, as the program has it.
pub enum Earth {
    /// All of it is in memory, out of a file for each part.
    Whole(Land),
    /// What is in view is, out of one file for all.
    World(Box<World>),
}

/// Whether something on the land is on, by what it is called.
pub fn is_on(name: &str, features: Features) -> bool {
    ON_THE_LAND.iter().any(|(part, own, _)| *own == name && features.contains(*part))
}

/// What a part on the land is called. None: it is the land, or not on the ground.
pub fn name(part: Features) -> Option<&'static str> {
    ON_THE_LAND.iter().find(|(on_it, ..)| *on_it == part).map(|(_, name, _)| *name)
}

/// Gives the engine the land and what is on it, as far as that is switched on, and returns
/// what frames need of it. Without the land's file the program goes on without land, and says
/// so. But if somebody named one of the files, it is an error not to show what they asked for.
pub fn give(args: &Args, features: Features, engine: &mut Engine) -> Result<Option<Earth>, String> {
    let files = [
        (Features::LAND, &args.land),
        (Features::LAKES, &args.lakes),
        (Features::ICE, &args.ice),
        (Features::RIVERS, &args.rivers),
        (Features::BORDERS, &args.borders),
        (Features::ROADS, &args.roads),
    ];
    let is_named = files.iter().any(|(part, file)| features.contains(*part) && file.is_some()) || args.world.is_some();
    let given = load(args, features, Asked::ToStart).and_then(|loaded| {
        let Some((earth, corners)) = loaded else { return Ok(None) };
        engine.set_land(Some(&corners)).map_err(|e| e.to_string())?;
        Ok(Some(earth))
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
pub fn present(features: Features, earth: Option<&Earth>) -> Features {
    match earth {
        Some(Earth::Whole(land)) => land.less_what_is_missing(features),
        Some(Earth::World(world)) => world.blocks().less_what_is_missing(features),
        None => features.without(Features::LAND),
    }
}

/// Builds a frame with the land as far as it is there. `is_all`: not before all is there that is in the picture. If the
/// display is turned, so is the frame, but not `view`, which is what people see.
///
/// What the engine has to say to that is in the inner result. It is what it could say to a frame, and no worse.
pub fn build(
    earth: Option<&mut Earth>,
    engine: &mut Engine,
    frame: &mut Frame,
    view: &View,
    scene: Scene<'_>,
    settings: &Settings,
    is_all: bool,
) -> Result<Result<(), GpuError>, String> {
    if let Some(Earth::World(world)) = earth {
        return world.build(engine, frame, view, &scene, settings, is_all);
    }
    sketch(earth, engine, frame, view, scene, settings).map(Ok)
}

/// The same for a frame that nobody draws, to see which programs it takes ([`Engine::prepare`]): nothing is read for it.
pub fn sketch(
    earth: Option<&mut Earth>,
    engine: &Engine,
    frame: &mut Frame,
    view: &View,
    scene: Scene<'_>,
    settings: &Settings,
) -> Result<(), String> {
    let land = match earth {
        Some(Earth::World(world)) => return world.sketch(engine, frame, view, &scene, settings),
        Some(Earth::Whole(land)) => Some(&*land),
        None => None,
    };
    build_frame_turned(frame, view, engine.turn(), &Scene { land, ..scene }, settings).map_err(|_| "frame full".to_string())
}

/// Why the files are read.
#[derive(Clone, Copy, PartialEq)]
pub enum Asked {
    /// The program starts. It does not if it cannot show what somebody named.
    ToStart,
    /// The key of this part was pressed, which is no reason to end the program. It shows what it
    /// can, and says what it cannot.
    ByKey(Features),
}

/// What a file is read with.
pub type Reader<T> = fn(&[u8], usize) -> Result<T, Refused>;

/// The land and what is on it, as far as that is switched on, out of their files.
pub fn load(args: &Args, features: Features, asked: Asked) -> Result<Option<(Earth, Corners)>, String> {
    if !features.contains(Features::LAND) {
        return Ok(None);
    }
    if let Some(named) = &args.world {
        let (world, corners) = World::open(Path::from(named), features, asked)?;
        let there = world.blocks().less_what_is_missing(features);
        // (As below: who presses the key of something wants to know that it is not there.)
        for (part, name, _) in ON_THE_LAND.iter().filter(|(part, ..)| asked == Asked::ByKey(*part)) {
            if features.contains(*part) && !there.contains(*part) {
                crate::complain(&format!("no {name}"), &format!("nothing of that is in {named}"));
            }
        }
        return Ok(Some((Earth::World(world.into()), corners)));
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
            Ok((land, corners)) => return Ok(Some((Earth::Whole(land), corners))),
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
            None if self.asked != Asked::ByKey(part) => return Ok(None),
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

/// What is wrong with a file, behind its name.
#[inline(never)]
pub fn wrong(path: &Path, why: &dyn core::fmt::Display) -> String {
    format!("{path}: {why}")
}

/// All that is in it. (This is compiled once, and not for every kind of file.)
pub fn bytes(path: &Path) -> Result<Vec<u8>, String> {
    shipped(path).unwrap_or_else(|| atlas_sys::read_file(path, LARGEST).map_err(|why| wrong(path, &why)))
}

/// All that is in a file of a phone's package, but no more than [`LARGEST`]. `None`: there is no such file in there, or
/// no package.
pub fn shipped(path: &Path) -> Option<Result<Vec<u8>, String>> {
    Shipped::open(path).map(|shipped| shipped.read(LARGEST).map_err(|why| wrong(path, &why)))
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
