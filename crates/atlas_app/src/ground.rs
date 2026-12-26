//! The ground as a surface with real heights (`--ground`), out of the same file as light and shadow on it: the way in
//! leads through the gate (`atlas_gate`), and all of it is read once. That is one level of detail for the whole globe, and finer
//! ones for parts of it out of files that somebody names (`--finer`): none comes with the program.

use crate::cover::{self, Covering};
use crate::land::{LARGEST, bytes, named_file, wrong};
use crate::{Args, view_from};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use atlas_camera::{Camera, LOWEST};
use atlas_engine::Engine;
use atlas_frame::Features;
use atlas_gate::Heights;
use atlas_geo::cube::Tile;
use atlas_ground::{Ground, Maker, Surface};
use atlas_math::DVec3;
use atlas_names::Names;
use atlas_sys::Path;
use core::ops::RangeInclusive;

/// The finest level that is taken of the whole globe: 6 MB for the GPU, with cells of 12.5 km. (It is the last one of the file that
/// ships. One more would be four times as much, for all of the globe at once.)
const LEVEL: u8 = 3;
/// More tiles of finer ground than this, of all files together, are refused before any is read. A tile of flat ground is some 50 bytes of a file, and here it becomes
/// 16 pieces with 39 KB. So many are 161 MB, which not every GPU takes at once ([`give`]). (A degree with cells of 30 m has some 600.)
const MOST: usize = 4096;

/// What frames need of it, and what has to be said to whoever sees something of it.
pub struct Given {
    pub ground: Ground,
    /// The heights once more, as the GPU has them: the camera has to stay above them, and fingers take hold of them.
    surface: Surface,
    /// Whose the finer heights are that are in it: each of them once.
    pub notice: Option<String>,
    /// Photos that lie on it, if somebody named a file with some and wants to see them.
    pub photos: Option<Covering>,
    /// The files with finer heights that are in it, by their names.
    #[cfg(feature = "debug")]
    pub finer: Vec<String>,
}

/// Gives the engine the ground, if somebody asked for it, and photos that lie on it, of which a frame can bring so many tiles along. Then it is
/// an error if they cannot have it. Finer ground that this GPU cannot take is none: whoever named the file is told so, and has the rest.
pub fn give(args: &Args, features: Features, at_once: u32, engine: &mut Engine) -> Result<Option<Given>, String> {
    if !features.contains(Features::GROUND) {
        return Ok(None);
    }
    let path = named_file(args, &args.heights, "--heights", "ground.heights")?;
    let mut finer = args.finer.clone();
    #[cfg(all(feature = "debug", any(target_os = "android", feature = "stand-in")))]
    if finer.is_empty() {
        finer = of_the_package();
    }
    // Vulkan promises 128 MB for one buffer, and many phones have no more.
    let most = u64::from(engine.device().max_storage_buffer);
    let (ground, surface, notices) = loop {
        let (ground, surface, notices) = made(&path, &mut finer)?;
        let takes = surface.bytes();
        // (If what ships is too large by itself the engine says so.)
        if takes <= most || finer.is_empty() {
            break (ground, surface, notices);
        }
        let last = finer.pop().unwrap_or_default();
        let [takes, most] = [takes, most].map(|bytes| bytes as f64 * 1e-6);
        left_out(&last, format_args!("the ground with it takes {takes:.1} MB, and this GPU reads no more than {most:.1} MB at once"));
    };
    for said in &notices {
        crate::say(format_args!("ground: {said}"));
    }
    let mut given = Given {
        ground,
        surface,
        notice: (!notices.is_empty()).then(|| notices.join("; ")),
        photos: None,
        #[cfg(feature = "debug")]
        finer,
    };
    given.lay(args.photos.as_ref().filter(|_| features.contains(Features::PHOTOS)), at_once, engine)??;
    Ok(Some(given))
}

/// Finer ground that is not there is no reason to end, but somebody has named it.
fn left_out(file: &str, why: core::fmt::Arguments) {
    crate::say(format_args!("ground: {} is left out, because {why}", crate::harmless(file)));
}

/// The ground out of the file of the whole globe and out of those that have it finer for a part, and the notices of these, each once. In `finer` only those stay
/// that are in it. Where two of them are about the same place the one that was named first is.
fn made(path: &Path, finer: &mut Vec<String>) -> Result<(Ground, Surface, Vec<String>), String> {
    let (file, whole) = open(path)?;
    if whole.first_level() > 0 {
        return Err(wrong(path, &"heights of a part of the Earth: --finer takes them"));
    }
    let level = LEVEL.min(whole.levels() - 1);
    let mut maker = Maker::new(level);
    add(&mut maker, path, &file, &whole, level..=level, &[])?;
    let (mut taken, mut names, mut notices, mut tiles) = (Vec::new(), Vec::<String>::new(), Vec::new(), 0);
    for name in finer.drain(..) {
        let path = &Path::from(name.as_str());
        let (file, part) = open(path)?;
        // (Only a part of the Earth has a notice.)
        let Some(notice) = part.notice().filter(|_| part.first_level() == level + 1).map(ToString::to_string) else {
            return Err(wrong(path, &"not the heights of a part of the Earth from the next level on"));
        };
        let levels = level + 1..=part.levels() - 1;
        let own: usize = levels.clone().map(|level| part.tiles(level).count()).sum();
        if own > MOST {
            return Err(wrong(path, &format_args!("{own} tiles, and no more than {MOST} are taken")));
        }
        if let Some(other) = taken.iter().position(|other| is_about_the_same(other, &part)) {
            left_out(&name, format_args!("{} is about the same place and was named first", crate::harmless(&names[other])));
            continue;
        }
        if tiles + own > MOST {
            left_out(&name, format_args!("with it there would be {} tiles, and no more than {MOST} are taken", tiles + own));
            continue;
        }
        tiles += own;
        add(&mut maker, path, &file, &part, levels, &taken)?;
        taken.push(part);
        names.push(name);
        if !notices.contains(&notice) {
            notices.push(notice);
        }
    }
    *finer = names;
    let (ground, surface) = maker.finish().ok_or("--ground: nothing is above the sea in that file")?;
    Ok((ground, surface, notices))
}

/// Whether two files have a tile of their finest level at the same place, or a finer one within it. That is what a file is about. The coarser tiles around that
/// are wider, and two places beside each other both have some of them.
fn is_about_the_same(one: &Heights, other: &Heights) -> bool {
    let (coarse, fine) = if one.levels() <= other.levels() { (one, other) } else { (other, one) };
    let [level, last] = [coarse, fine].map(|heights| heights.levels() - 1);
    let within = |tile: Tile| Tile { level, x: tile.x >> (last - level), y: tile.y >> (last - level), ..tile };
    fine.tiles(last).any(|tile| coarse.bounds(within(tile)).is_ok())
}

impl Given {
    /// Gives the engine this ground, with the photos out of a file on it, or without any. After an inner error the ground has none, and after an
    /// outer one the engine has no ground.
    pub fn lay(&mut self, photos: Option<&String>, at_once: u32, engine: &mut Engine) -> Result<Result<(), String>, String> {
        // (The ground leads its programs to the photos. So it goes before them, and comes back behind them.)
        engine.set_ground(None).map_err(|e| e.to_string())?;
        self.photos = None;
        engine.set_photos(None).map_err(|e| e.to_string())?;
        let photos = cover::give_photos(photos, at_once, engine);
        engine.set_ground(Some(&self.surface)).map_err(|e| e.to_string())?;
        Ok(photos.map(|photos| {
            self.photos = photos;
            if let Some(photos) = &mut self.photos {
                photos.lie_on(self.ground.highest_within(photos.corners()));
            }
        }))
    }

    /// Names that stand on the ground, as they do on the ellipsoid without it.
    pub fn carry(given: Option<&Self>, names: Option<&mut Names>) {
        if let (Some(given), Some(names)) = (given, names) {
            names.stand_on(|place| given.ground.highest(&given.surface, place, 0.0));
        }
    }
}

/// The ground as a camera has it that makes pictures of this size.
pub struct Over<'a> {
    pub given: Option<&'a Given>,
    pub size: (u32, u32),
}

impl atlas_camera::Ground for Over<'_> {
    fn seen(&self, camera: &Camera, direction: DVec3) -> f64 {
        let Some(given) = self.given else { return 0.0 };
        given.ground.seen(&given.surface, &view_from(*camera, self.size, 1.0, 0.0, 1.0), direction)
    }

    /// As far beside the camera as it has to be over the ground: so nothing is closer to it than that, and a picture that begins 10 cm before it
    /// has no hole, not even at the steepest wall.
    fn under(&self, camera: &Camera) -> Option<f64> {
        self.given.map(|given| given.ground.highest(&given.surface, camera.pos, LOWEST))
    }
}

/// A file of heights, and what is where in it.
fn open(path: &Path) -> Result<(Vec<u8>, Heights), String> {
    let file = bytes(path)?;
    let heights = Heights::new(&file, file.len() as u64, LARGEST).map_err(|refused| wrong(path, &refused))?;
    Ok((file, heights))
}

/// Adds all that a file has on these levels and none of these others.
fn add(
    maker: &mut Maker,
    path: &Path,
    file: &[u8],
    heights: &Heights,
    levels: RangeInclusive<u8>,
    others: &[Heights],
) -> Result<(), String> {
    let mut way = heights.way(file);
    let is_new = |tile: &Tile| others.iter().all(|other| other.bounds(*tile).is_err());
    for tile in levels.flat_map(|level| heights.tiles(level)).filter(is_new) {
        maker.add(tile, way.to(tile).map_err(|refused| wrong(path, &refused))?);
    }
    Ok(())
}

/// The finer ground for a part of the Earth that a debug package may have in it (`xtask apk --debug --finer FILE`, once or more), for people who
/// have no cable at hand. Whoever has a surface sees it, by `--ground` or by the panel, unless `--finer` names another one.
///
/// It switches no surface on by itself. Nothing lies on one yet, and from 2,000 km up there is only sea to be seen: that would be
/// the first thing that people see.
#[cfg(all(feature = "debug", any(target_os = "android", feature = "stand-in")))]
fn of_the_package() -> Vec<String> {
    // (What `xtask` calls them there: finer, finer2, finer3.)
    let names = (1..).map(|n: u32| if n == 1 { "finer".into() } else { alloc::format!("finer{n}") });
    names.take_while(|name: &String| atlas_window::Shipped::open(&Path::from(name.as_str())).is_some()).collect()
}

/// Says that there is some, and how to get to see it.
#[cfg(all(feature = "debug", any(target_os = "android", feature = "stand-in")))]
pub fn tell_of_the_package() {
    if !of_the_package().is_empty() {
        crate::say(format_args!(
            "this package has finer ground in it for a part of the Earth: it is there once the surface is on (DO, Everest, or --ground)"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_engine::vulkan_trace::answers::{Report, change_reports};

    /// A GPU that reads just as much at once as the ground with a finer part takes has all of it. One that reads a byte less has the ground
    /// of the whole globe, and nobody is named for heights that are not there.
    #[test]
    fn finer_ground_that_a_gpu_cannot_take_is_left_out() {
        let _gpu = e2e::gpu_lock();
        let heights = (0..91 * 91).map(|i| 2000.0 + (i % 91) as f32 * 10.0).collect();
        let part = atlas_assembler::Cutout { first: [86.6, 28.9], per_degree: [60, 60], columns: 91, heights };
        let (file, _) = atlas_assembler::heights_of_a_part(&part, &mut |_| Ok(4000.0), [4, 6], 1.0, "somebody").expect("a part");
        let finer = e2e::source::leave(e2e::source::artefacts("left_out").join("a part.heights"), &file);
        let ships = e2e::source::root().join("assets/ground.heights");
        let [finer, ships] = [finer, ships].map(|path| path.to_str().expect("a path that is text").to_string());
        let id = |mut finer: Vec<String>| made(&Path::from(&ships), &mut finer).map(|(_, surface, _)| (surface.id(), surface.bytes()));
        let (with, takes) = id(vec![finer.clone()]).expect("both");
        let (without, less) = id(Vec::new()).expect("what ships");
        assert!(takes > less && with != without);

        let options = ["--window", "--ground", "--heights", &ships, "--finer", &finer].map(str::to_string);
        let args = crate::parse_args(options.into_iter(), false).expect("options");
        for (most, id, notice) in [(takes, with, Some("somebody")), (takes - 1, without, None)] {
            let _changed = change_reports(move |report| {
                if let Report::Device(device) = report {
                    device.limits.maxStorageBufferRange = most as u32;
                }
            });
            let mut engine = e2e::engine(16, 16, atlas_frame::OutputMode::SdrSrgb);
            let given = give(&args, args.features, 1, &mut engine).expect("no reason to end").expect("some ground");
            assert_eq!((given.surface.id(), given.notice.as_deref()), (id, notice), "with {most} of {takes} bytes");
        }
    }

    /// A file about a part of the Earth: a slope that begins so high, on the levels from 4 to this one.
    fn part(name: &str, first: [f64; 2], degrees: usize, per_degree: u32, last: u8, height: f32, whose: &str) -> String {
        let columns = degrees * per_degree as usize + 1;
        let heights = (0..columns * columns).map(|i| height + (i % columns) as f32).collect();
        let part = atlas_assembler::Cutout { first, per_degree: [per_degree; 2], columns, heights };
        let (file, _) = atlas_assembler::heights_of_a_part(&part, &mut |_| Ok(f64::from(height)), [4, last], 1.0, whose).expect("a part");
        let path = e2e::source::leave(e2e::source::artefacts("several").join(name), &file);
        path.to_str().expect("a path that is text").to_string()
    }

    /// Of two files that are about the same place only the one that was named first is there. Two places beside each other are both there, also if both files have
    /// the same coarse tile around them. Each notice is there once, and none of what is left out.
    #[test]
    fn of_two_files_about_the_same_place_the_first_is_drawn() {
        let ships = e2e::source::root().join("assets/ground.heights").to_str().expect("a path that is text").to_string();
        let one = part("one", [86.6, 28.9], 1, 60, 6, 3000.0, "one");
        // It has a level less, and is wider. Then one more to the east, whose finest tiles are others, and one of the same people.
        let over_it = part("over it", [86.1, 29.4], 2, 60, 5, 6000.0, "over it");
        let beside = part("beside", [88.8, 28.9], 1, 60, 6, 5000.0, "beside");
        let far_away = part("far away", [7.0, 60.0], 1, 60, 6, 1000.0, "beside");
        let ground = |files: &[&String]| {
            let mut files: Vec<String> = files.iter().copied().cloned().collect();
            let (ground, surface, notices) = made(&Path::from(&ships), &mut files).expect("some ground");
            (ground, surface, notices, files)
        };
        for (named, drawn, notices) in [
            (&[&one, &over_it][..], &[&one][..], &["one"][..]),
            (&[&over_it, &one], &[&over_it], &["over it"]),
            (&[&one, &one], &[&one], &["one"]),
            (&[&one, &over_it, &beside], &[&one, &beside], &["one", "beside"]),
            (&[&beside, &one, &far_away], &[&beside, &one, &far_away], &["beside", "one"]),
        ] {
            let (_, surface, said, there) = ground(named);
            assert!(there.iter().eq(drawn.iter().copied()) && said == notices, "{there:?} by {said:?}");
            assert_eq!(surface.id(), ground(drawn).1.id(), "{named:?}: others than {drawn:?}");
        }
        // Both have the coarse tile that both places are in. It is there once, out of the file that was named first.
        let mut maker = Maker::new(LEVEL);
        let (mut there, mut both) = (Vec::new(), 0);
        for (path, levels) in [(&ships, LEVEL..=LEVEL), (&one, LEVEL + 1..=6), (&beside, LEVEL + 1..=6)] {
            let (file, heights) = open(&Path::from(path)).expect("a file");
            let mut way = heights.way(&file);
            for tile in levels.flat_map(|level| heights.tiles(level)) {
                if there.contains(&tile) {
                    both += 1;
                    continue;
                }
                maker.add(tile, way.to(tile).expect("a tile"));
                there.push(tile);
            }
        }
        assert!(both > 0, "nothing coarse around both");
        assert_eq!(ground(&[&one, &beside]).1.id(), maker.finish().expect("some ground").1.id());
        // At each of the two places the ground is that of its own file.
        let together = ground(&[&one, &beside]);
        for (alone, lon) in [(&one, 87.1), (&beside, 89.3)] {
            let at = atlas_geo::geodetic_to_ecef(atlas_geo::Geodetic::from_degrees(28.4, lon, 0.0));
            let alone = ground(&[alone]);
            assert_eq!(together.0.highest(&together.1, at, 0.0), alone.0.highest(&alone.1, at, 0.0), "at {lon} degrees east");
        }
    }

    /// If the GPU at hand cannot read the ground with all files at once the one that was named last is left out, and whoever measured only that is not named.
    #[test]
    fn a_gpu_that_cannot_take_all_files_has_the_first() {
        let _gpu = e2e::gpu_lock();
        let ships = e2e::source::root().join("assets/ground.heights").to_str().expect("a path that is text").to_string();
        let first = part("first", [86.6, 28.9], 1, 60, 6, 3000.0, "first");
        let second = part("second", [7.0, 60.0], 1, 60, 6, 1000.0, "second");
        let mut both = vec![first.clone(), second.clone()];
        let takes = made(&Path::from(&ships), &mut both).expect("some ground").1.bytes();
        let options = ["--ground", "--out", "none.png", "--heights", &ships, "--finer", &first, "--finer", &second].map(str::to_string);
        let args = crate::parse_args(options.into_iter(), false).expect("options");
        for (most, there) in [(takes, &["first", "second"][..]), (takes - 1, &["first"])] {
            let _changed = change_reports(move |report| {
                if let Report::Device(device) = report {
                    device.limits.maxStorageBufferRange = most as u32;
                }
            });
            let mut engine = e2e::engine(16, 16, atlas_frame::OutputMode::SdrSrgb);
            let given = give(&args, args.features, 1, &mut engine).expect("no reason to end").expect("some ground");
            #[cfg(feature = "debug")]
            assert!(given.finer.iter().zip(there).all(|(path, name)| path.ends_with(name)) && given.finer.len() == there.len());
            assert_eq!(given.notice, Some(there.join("; ")), "with {most} of {takes} bytes");
        }
    }
}
