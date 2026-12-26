//! The ground as a surface with real heights (`--ground`), out of the same file as light and shadow on it: the way in
//! leads through the gate (`atlas_gate`), and all of it is read once. That is one level of detail for the whole globe, and finer
//! ones for a part of it out of a file that somebody names (`--finer`): none comes with the program.

use crate::land::{LARGEST, bytes, named_file, wrong};
use crate::{Args, view_from};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use atlas_camera::{Camera, LOWEST};
use atlas_engine::Engine;
use atlas_frame::Features;
use atlas_gate::Heights;
use atlas_ground::{Ground, Maker, Surface};
use atlas_math::DVec3;
use atlas_names::Names;
use atlas_sys::Path;
use core::ops::RangeInclusive;

/// The finest level that is taken of the whole globe: 6 MB for the GPU, with cells of 12.5 km. (It is the last one of the file that
/// ships. One more would be four times as much, for all of the globe at once.)
const LEVEL: u8 = 3;
/// More tiles of finer ground than this are refused before any is read. A tile of flat ground is some 50 bytes of a file, and here it becomes
/// 16 pieces with 39 KB. So many are 161 MB, which not every GPU takes at once ([`give`]). (A degree with cells of 30 m has some 600.)
const MOST: usize = 4096;

/// What frames need of it, and what has to be said to whoever sees something of it.
pub struct Given {
    pub ground: Ground,
    /// The heights once more, as the GPU has them: the camera has to stay above them, and fingers take hold of them.
    surface: Surface,
    pub notice: Option<String>,
    /// The file with finer heights, if there is one, by its name.
    #[cfg(feature = "debug")]
    pub finer: Option<String>,
}

/// Gives the engine the ground, if somebody asked for it. Then it is an error if they cannot have it. Finer ground that this GPU cannot take is
/// none: whoever named the file is told so, and has the rest.
pub fn give(args: &Args, features: Features, engine: &mut Engine) -> Result<Option<Given>, String> {
    if !features.contains(Features::GROUND) {
        return Ok(None);
    }
    let path = named_file(args, &args.heights, "--heights", "ground.heights")?;
    let finer = &args.finer;
    #[cfg(all(feature = "debug", any(target_os = "android", feature = "stand-in")))]
    let finer = &finer.clone().or_else(of_the_package);
    let mut finer = finer.as_deref().map(Path::from);
    let (mut ground, mut surface, mut notice) = made(&path, finer.as_ref())?;
    // Vulkan promises 128 MB for one buffer, and many phones have no more.
    let (takes, most) = (surface.bytes(), u64::from(engine.device().max_storage_buffer));
    if let Some(left_out) = finer.take_if(|_| takes > most) {
        let [takes, most] = [takes, most].map(|bytes| bytes as f64 * 1e-6);
        let why = format_args!("the ground with it takes {takes:.1} MB, and this GPU reads no more than {most:.1} MB at once");
        crate::say(format_args!("ground: {} is left out, because {why}", crate::harmless(&left_out.to_string())));
        (ground, surface, notice) = made(&path, None)?;
    }
    if let Some(said) = &notice {
        crate::say(format_args!("ground: {said}"));
    }
    engine.set_ground(Some(&surface)).map_err(|e| e.to_string())?;
    Ok(Some(Given {
        ground,
        surface,
        notice,
        #[cfg(feature = "debug")]
        finer: finer.map(|path| path.to_string()),
    }))
}

/// The ground out of the file of the whole globe and out of one that has it finer for a part, and the notice of that one.
fn made(path: &Path, finer: Option<&Path>) -> Result<(Ground, Surface, Option<String>), String> {
    let (file, whole) = open(path)?;
    if whole.first_level() > 0 {
        return Err(wrong(path, &"heights of a part of the Earth: --finer takes them"));
    }
    let level = LEVEL.min(whole.levels() - 1);
    let mut maker = Maker::new(level);
    add(&mut maker, path, &file, &whole, level..=level)?;
    let mut notice = None;
    if let Some(path) = finer {
        let (file, finer) = open(path)?;
        // (Only a part of the Earth has a notice.)
        notice = finer.notice().filter(|_| finer.first_level() == level + 1).map(ToString::to_string);
        if notice.is_none() {
            return Err(wrong(path, &"not the heights of a part of the Earth from the next level on"));
        }
        let levels = level + 1..=finer.levels() - 1;
        let tiles: usize = levels.clone().map(|level| finer.tiles(level).count()).sum();
        if tiles > MOST {
            return Err(wrong(path, &format_args!("{tiles} tiles, and no more than {MOST} are taken")));
        }
        add(&mut maker, path, &file, &finer, levels)?;
    }
    let (ground, surface) = maker.finish().ok_or("--ground: nothing is above the sea in that file")?;
    Ok((ground, surface, notice))
}

impl Given {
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

/// Adds all that a file has on these levels.
fn add(maker: &mut Maker, path: &Path, file: &[u8], heights: &Heights, levels: RangeInclusive<u8>) -> Result<(), String> {
    let mut way = heights.way(file);
    for tile in levels.flat_map(|level| heights.tiles(level)) {
        maker.add(tile, way.to(tile).map_err(|refused| wrong(path, &refused))?);
    }
    Ok(())
}

/// The finer ground for a part of the Earth that a debug package may have in it (`xtask apk --debug --finer FILE`), for people who
/// have no cable at hand. Whoever has a surface sees it, by `--ground` or by the panel, unless `--finer` names another one.
///
/// It switches no surface on by itself. Nothing lies on one yet, and from 2,000 km up there is only sea to be seen: that would be
/// the first thing that people see.
#[cfg(all(feature = "debug", any(target_os = "android", feature = "stand-in")))]
fn of_the_package() -> Option<String> {
    /// What `xtask` calls it there.
    const FILE: &str = "finer";
    atlas_window::Shipped::open(&Path::from(FILE)).is_some().then(|| FILE.into())
}

/// Says that there is some, and how to get to see it.
#[cfg(all(feature = "debug", any(target_os = "android", feature = "stand-in")))]
pub fn tell_of_the_package() {
    if of_the_package().is_some() {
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
        let id = |finer: Option<&Path>| made(&Path::from(&ships), finer).map(|(_, surface, _)| (surface.id(), surface.bytes()));
        let (with, takes) = id(Some(&Path::from(&finer))).expect("both");
        let (without, less) = id(None).expect("what ships");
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
            let given = give(&args, args.features, &mut engine).expect("no reason to end").expect("some ground");
            assert_eq!((given.surface.id(), given.notice.as_deref()), (id, notice), "with {most} of {takes} bytes");
        }
    }
}
