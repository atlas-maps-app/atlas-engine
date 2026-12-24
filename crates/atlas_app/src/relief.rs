//! Light and shadow on the ground in the program: where the heights are that they are made of, the way in,
//! which leads through the gate (`atlas_gate`), and how the engine gets them, some with every picture.

use crate::Args;
use crate::land::{LARGEST, bytes, named_file, wrong};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use atlas_engine::{Engine, ReliefSize};
use atlas_frame::Features;
use atlas_gate::{Heights, Way};
use atlas_relief::{Slopes, tiles};
use atlas_sys::{Instant, Path};
use core::time::Duration;

/// So many levels are taken out of a file at the most: 67 MB for the GPU, and one more would be 268. (The one
/// that ships has four.)
const MOST_LEVELS: u8 = 5;

/// What the engine has not got yet of light and shadow, and what they are made of. When it has all, this
/// can go.
pub struct Relief {
    way: Way<Heights, Vec<u8>>,
    slopes: Slopes,
    levels: u8,
    given: u32,
    path: Path,
}

/// Gives the engine an image for light and shadow on the ground, if they are switched on, and the first of its
/// tiles ([`Relief::feed`]). `at_once` is how many a picture may bring along. Without the file the program goes on
/// without them, and says so. But if somebody named one, it is an error not to show what they asked for.
pub fn give(args: &Args, features: Features, at_once: u32, time: Duration, engine: &mut Engine) -> Result<Option<Relief>, String> {
    if !features.contains(Features::RELIEF) {
        return Ok(None);
    }
    match load(args, at_once, time, engine) {
        Ok(relief) => Ok(Some(relief)),
        Err(why) if args.heights.is_some() => Err(why),
        Err(why) => {
            crate::complain("no relief", &why);
            Ok(None)
        }
    }
}

/// The same without asking for the switch. After an error there is nothing of them in the engine.
pub fn load(args: &Args, at_once: u32, time: Duration, engine: &mut Engine) -> Result<Relief, String> {
    let path = named_file(args, &args.heights, "--heights", "ground.heights")?;
    let file = bytes(&path)?;
    let heights = Heights::new(&file, file.len() as u64, LARGEST).map_err(|refused| wrong(&path, &refused))?;
    let levels = heights.levels().min(MOST_LEVELS);
    engine.set_relief(Some(ReliefSize { levels, at_once })).map_err(|e| e.to_string())?;
    let mut relief = Relief { way: Way::new(heights, file), slopes: Slopes::default(), levels, given: 0, path };
    match relief.feed(time, engine) {
        Ok(()) => Ok(relief),
        Err(why) => engine.set_relief(None).map_err(|e| e.to_string()).and(Err(why)),
    }
}

impl Relief {
    /// Gives the engine what it can take of them until its next picture, or less: so many tiles as can be done in `time`.
    /// But one at least, or there would never be an end to it. And the six whole faces together: before the last of them is
    /// there nothing is seen of them, and the GPU's driver would have to compile a program for a picture or two without them.
    pub fn feed(&mut self, time: Duration, engine: &mut Engine) -> Result<(), String> {
        let (begin, before) = (Instant::now(), self.given);
        while let Some(tile) = engine.wanted_slopes() {
            let ground = self.way.to(tile).map_err(|refused| wrong(&self.path, &refused))?;
            self.slopes.take(tile, ground);
            engine.give_slopes(&self.slopes).map_err(|e| e.to_string())?;
            self.given += 1;
            if self.given >= tiles(1) && !one_more_fits(self.given - before, begin.elapsed(), time) {
                break;
            }
        }
        Ok(())
    }

    /// How many tiles the engine was given.
    pub fn given(&self) -> u32 {
        self.given
    }

    /// Whether these are all.
    pub fn is_done(&self) -> bool {
        self.given == tiles(self.levels)
    }
}

/// Whether there is `time` for one more, if it takes as long as these did on average.
fn one_more_fits(done: u32, took: Duration, time: Duration) -> bool {
    took.as_nanos() * u128::from(done + 1) <= time.as_nanos() * u128::from(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_more_tiles_are_begun_than_there_is_time_for() {
        // So many of four are done if each takes so long.
        let done = |each: Duration, time: Duration| (1..4).find(|n| !one_more_fits(*n, each * *n, time)).unwrap_or(4);
        let micros = Duration::from_micros;
        for (each, some) in [(0, 4), (225, 4), (500, 4), (501, 3), (666, 3), (667, 2), (1000, 2), (1001, 1), (2000, 1), (60_000_000, 1)] {
            assert_eq!(done(micros(each), micros(2000)), some, "tiles of {each} µs in 2 ms");
        }
        // Whoever has no time gets one, and who has all time gets all.
        assert_eq!([Duration::ZERO, Duration::MAX].map(|time| done(micros(5000), time)), [1, 4]);
    }

    /// The six whole faces come together, however slow a machine is. Here there is no time at all.
    #[test]
    fn the_first_picture_has_light_and_shadow() {
        let _gpu = e2e::gpu_lock();
        let ships = e2e::source::root().join("assets/ground.heights").to_str().expect("a path that is text").to_string();
        let options = ["--window".to_string(), "--heights".to_string(), ships];
        let args = crate::parse_args(options.into_iter(), false).expect("options");
        let mut engine = e2e::engine(16, 16, atlas_frame::OutputMode::SdrSrgb);
        let relief = load(&args, 6, Duration::ZERO, &mut engine).expect("light and shadow");
        assert_eq!(relief.given(), 6);
        assert!(engine.relief() > 0, "a picture that is drawn now has nothing to read");
    }
}
