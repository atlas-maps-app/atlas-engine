//! The Earth out of one file, of which only what is in view is in memory (`docs/parts/store.md`). A thread reads what a
//! picture misses and makes corners of it, and the picture shows something coarser until that is there.

use crate::land::{self, Asked, wrong};
use alloc::string::{String, ToString};
use alloc::{boxed::Box, format, vec, vec::Vec};
use atlas_engine::{Engine, GpuError, Scene, Settings, build_frame_of_blocks};
use atlas_frame::{Features, Frame, View};
use atlas_land::Corners;
use atlas_land::blocks::{Blocks, Job, Limits, Tools};
use atlas_sys::{File, Guard, Instant, Path, Shared, Thread};
use core::time::Duration;

/// The most that there may be. A picture of 2880 x 1800 needs room for 96 blocks, 12.6 MB for the GPU, so that it need
/// not read again what it has just had. The rest is far more than such a picture has ever taken.
const LIMITS: Limits = Limits { blocks: 96, words: 512 << 10, orders: 4, memory: 32 << 20 };
/// What the thread may take to unpack blocks.
const TOOLS: usize = 8 << 20;
/// What cannot be read is tried again after so long, and then after twice as long each time.
const SOON: Duration = Duration::from_millis(250);
const LATER: Duration = Duration::from_secs(4);
/// Somebody who looks at a window waits no longer for a disk.
const PATIENCE: Duration = Duration::from_secs(1);

/// What goes to the thread, and what comes back from it.
struct Both {
    /// What there is in the file, or why nobody knows.
    layers: Option<Result<Vec<atlas_gate::Layer>, String>>,
    /// For the blocks of those of them that are on.
    tools: Option<Tools>,
    /// What matters most comes first.
    to_read: Vec<Job>,
    back: Vec<Job>,
    /// Why the last one that was refused was.
    why: Option<String>,
    ends: bool,
}

/// Waits until something is there that comes from the thread, but not for longer than so long after `since`. Whether it
/// is there.
pub fn has_come<T>(both: &mut Guard<'_, T>, since: Instant, at_most: Duration, is_there: impl Fn(&T) -> bool) -> bool {
    while !is_there(both) {
        let left = at_most.saturating_sub(since.elapsed());
        if left.is_zero() {
            return false;
        }
        both.wait_for(left);
    }
    true
}

/// The thread, for as long as somebody needs it. (Nobody waits for its end: a disk that does not answer would hold the
/// program.)
struct Reader(Shared<Both>);

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.lock().ends = true;
        self.0.wake();
    }
}

/// Bytes that can be had from any place on. The thread has them. (It asks for a block at a time and not for a corner,
/// so that one thread for both kinds of them does.)
pub trait Source {
    fn size(&self) -> Result<u64, String>;

    /// How many there were, if not so many as there is room for.
    fn read_at(&self, place: u64, into: &mut [u8]) -> Result<usize, String>;
}

impl Source for File {
    fn size(&self) -> Result<u64, String> {
        File::size(self).map_err(|e| e.to_string())
    }

    fn read_at(&self, place: u64, into: &mut [u8]) -> Result<usize, String> {
        File::read_at(self, place, into).map_err(|e| e.to_string())
    }
}

/// All that is in a file. A phone's package has no other way: it hands out a file from its beginning to its end, and
/// that to the program's own thread.
impl Source for Vec<u8> {
    fn size(&self) -> Result<u64, String> {
        Ok(self.len() as u64)
    }

    fn read_at(&self, place: u64, into: &mut [u8]) -> Result<usize, String> {
        let there = usize::try_from(place).ok().and_then(|place| self.get(place..)).unwrap_or_default();
        let count = there.len().min(into.len());
        into[..count].copy_from_slice(&there[..count]);
        Ok(count)
    }
}

/// See the head of this file.
pub struct World {
    path: Path,
    blocks: Blocks,
    reader: Reader,
    /// So many jobs are with the thread, and how long nothing has come or gone.
    out: usize,
    since: Instant,
    /// Another number whenever a picture would show more than the last one did.
    news: u64,
    /// The first picture waits for all that is in it.
    is_new: bool,
    /// Somebody asked for this very file as the program was started: it has to show what is in it.
    is_asked_for: bool,
    /// When something was refused for the last time, and how long after that it is tried again.
    again: Option<(Instant, Duration)>,
}

impl World {
    /// Opens a file, and reads its first bytes. Of what is in it there will only be what is on.
    pub fn open(path: Path, features: Features, asked: Asked) -> Result<(Self, Corners), String> {
        let shipped = land::shipped(&path).transpose()?;
        if shipped.as_ref().is_some_and(|all| all.len() == land::LARGEST) {
            return Err(wrong(&path, &"too large: a file of the package is in memory as a whole"));
        }
        let there = path.clone();
        let open = move || -> Result<Box<dyn Source>, String> {
            Ok(match shipped {
                Some(all) => Box::new(all),
                None => Box::new(File::open(&there).map_err(|e| e.to_string())?),
            })
        };
        Self::out_of(open, path, features, asked)
    }

    /// The thread opens it, too. So whatever a disk does, nobody else waits for it for longer than they want to.
    fn out_of(
        open: impl FnOnce() -> Result<Box<dyn Source>, String> + Send + 'static,
        path: Path,
        features: Features,
        asked: Asked,
    ) -> Result<(Self, Corners), String> {
        let most = LIMITS.orders as usize;
        let [to_read, back] = [Vec::with_capacity(most), Vec::with_capacity(most)];
        let reader = Reader(Shared::new(Both { layers: None, tools: None, to_read, back, why: None, ends: false }));
        let theirs = reader.0.clone();
        Thread::start(c"atlas reads", 64 << 10, move || read_all(&theirs, open)).map_err(|e| e.to_string())?;
        let since = Instant::now();
        let mut both = reader.0.lock();
        // (Nobody looks at anything yet when the program starts, and a disk may have to wake up for that.)
        let at_most = if asked == Asked::ToStart { Duration::MAX } else { PATIENCE };
        let _ = has_come(&mut both, since, at_most, |both| both.layers.is_some());
        let layers = both.layers.take().unwrap_or_else(|| Err("no answer from the disk".to_string()));
        let mut layers = layers.map_err(|why| wrong(&path, &why))?;
        layers.retain(|layer| layer.name() == "land" || land::is_on(layer.name(), features));
        let (blocks, corners) = Blocks::new(&layers, &LIMITS).map_err(|unfit| wrong(&path, &unfit.why))?;
        both.tools = Some(blocks.tools(TOOLS).map_err(|refused| wrong(&path, &refused))?);
        drop(both);
        let is_asked_for = asked == Asked::ToStart;
        Ok((Self { path, blocks, reader, out: 0, since, news: 0, is_new: true, is_asked_for, again: None }, corners))
    }

    pub fn blocks(&self) -> &Blocks {
        &self.blocks
    }

    /// Takes what the thread has done. The number that comes back is another one whenever the next picture would
    /// show more than the last.
    pub fn look(&mut self) -> u64 {
        let mut both = self.reader.0.lock();
        if !both.back.is_empty() {
            self.since = Instant::now();
        }
        self.out -= both.back.len();
        self.news += both.back.len() as u64;
        both.back.drain(..).for_each(|job| self.blocks.arrived(job));
        let why = both.why.take();
        drop(both);
        let counts = self.blocks.counts();
        // What has come may have to wait for a picture, because the last one still shows what was in its place.
        self.news += u64::from(self.out == 0 && counts.on_their_way > 0);
        if counts.refused == 0 && why.is_none() {
            // (What is tried again may be on its way, or it goes there with the next picture. Nobody knows yet whether it
            // can be had now.)
            if counts.on_their_way + counts.waiting == 0 {
                self.again = None;
            }
            return self.news;
        }
        match self.again {
            None => {
                crate::complain("the ground stays coarse", &wrong(&self.path, &why.unwrap_or_default()));
                self.again = Some((Instant::now(), SOON));
            }
            // It was no use, and that may have taken long.
            Some((_, after)) if why.is_some() => self.again = Some((Instant::now(), after)),
            Some((since, after)) if since.elapsed() >= after => {
                self.blocks.try_again();
                self.news += 1;
                self.again = Some((Instant::now(), (2 * after).min(LATER)));
            }
            _ => {}
        }
        self.news
    }

    fn is_reading(&self) -> bool {
        self.blocks.counts().on_their_way > 0
    }

    /// Whether more may come by itself.
    pub fn is_waiting(&self) -> bool {
        self.is_reading() || self.again.is_some()
    }

    /// How long nobody has to look whether anything has come. That is seldom if it takes long. (What has come is there
    /// with the next picture. If the window is hidden there may be none for hours.)
    pub fn nap(&self) -> Duration {
        match self.again {
            _ if self.out > 0 => (self.since.elapsed() / 8).clamp(Duration::from_millis(2), SOON),
            Some(_) => SOON,
            None => Duration::MAX,
        }
    }

    /// Builds a frame of what is there. What is missing is noted, until the next one.
    pub fn sketch(
        &mut self,
        engine: &Engine,
        frame: &mut Frame,
        view: &View,
        scene: &Scene<'_>,
        settings: &Settings,
    ) -> Result<(), String> {
        build_frame_of_blocks(frame, view, engine.turn(), scene, &mut self.blocks, settings).map_err(|_| "frame full".to_string())
    }

    /// Builds a frame of what is there, and has what is missing read. `is_all`: not before all is there. The first one
    /// waits for that, too, but not for long: what has not come then is shown when it comes. The inner result is as
    /// [`land::build`] says. If the GPU was late the next frame goes on where this one was.
    pub fn build(
        &mut self,
        engine: &mut Engine,
        frame: &mut Frame,
        view: &View,
        scene: &Scene<'_>,
        settings: &Settings,
        is_all: bool,
    ) -> Result<Result<(), GpuError>, String> {
        let (since, at_most) = (Instant::now(), if is_all { Duration::MAX } else { PATIENCE });
        let is_all = self.is_new || is_all;
        loop {
            let copied = self.blocks.put(|slot, words| engine.put_corners(slot, words));
            if copied.is_err() {
                return Ok(copied);
            }
            self.sketch(engine, frame, view, scene, settings)?;
            let mut both = self.reader.0.lock();
            while let Some(job) = self.blocks.to_read() {
                both.to_read.push(job);
                if self.out == 0 {
                    self.since = Instant::now();
                }
                self.out += 1;
                self.reader.0.wake();
            }
            // For all of them, and not for the first that comes: else it would be up to the disk which of them are there in the
            // end where there is no room for all that a picture asks for.
            let out = self.out;
            if !is_all || !self.is_reading() || !has_come(&mut both, since, at_most, |both| both.back.len() == out) {
                (self.is_new, self.is_asked_for) = (false, false);
                return Ok(copied);
            }
            if let Some(why) = both.why.take_if(|_| self.is_asked_for) {
                return Err(wrong(&self.path, &why));
            }
            drop(both);
            self.look();
            // Then no place is in use, and all that has come can be copied.
            let waited = engine.wait_for_frames();
            if waited.is_err() {
                return Ok(waited);
            }
        }
    }
}

/// What is in a file.
fn layers(file: &dyn Source) -> Result<Vec<atlas_gate::Layer>, String> {
    let bytes = file.size()?;
    let mut head = vec![0; atlas_gate::World::HEAD];
    let there = file.read_at(0, &mut head)?;
    let world = atlas_gate::world(&head[..there]).map_err(|refused| refused.to_string())?;
    // (What was not copied to its end is noticed here, and not when somebody flies to where it is missing.)
    if world.bytes != bytes {
        return Err(format!("it has {bytes} bytes, and says that they are {}", world.bytes));
    }
    Ok(world.layers)
}

/// What the thread does.
fn read_all(shared: &Shared<Both>, open: impl FnOnce() -> Result<Box<dyn Source>, String>) {
    let opened = open().and_then(|file| Ok((layers(&*file)?, file)));
    let mut both = shared.lock();
    let file = match opened {
        Ok((layers, file)) => {
            both.layers = Some(Ok(layers));
            file
        }
        Err(why) => {
            both.layers = Some(Err(why));
            return shared.wake();
        }
    };
    shared.wake();
    let mut tools = None;
    while !both.ends {
        tools = tools.or_else(|| both.tools.take());
        let (Some(tools), false) = (&mut tools, both.to_read.is_empty()) else {
            both.wait();
            continue;
        };
        let mut job = both.to_read.remove(0);
        drop(both);
        let failed = read(&*file, &mut job, tools).err();
        both = shared.lock();
        both.back.push(job);
        if failed.is_some() {
            both.why = failed;
        }
        shared.wake();
    }
}

fn read(file: &dyn Source, job: &mut Job, tools: &mut Tools) -> Result<(), String> {
    let place = job.range().start;
    let why = match file.read_at(place, job.bytes()) {
        Ok(there) if there == job.bytes().len() => return job.make(tools).map_err(|refused| format!("the block at {place}: {refused}")),
        Ok(_) => "it ends too early".to_string(),
        Err(why) => why,
    };
    job.refuse();
    Err(why)
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_camera::Camera;
    use atlas_frame::OutputMode::SdrSrgb;
    use atlas_geo::Geodetic;

    fn view(size: (u32, u32)) -> View {
        let camera = Camera::from_geodetic(Geodetic::from_degrees(50.0, 10.0, 3.0e6), 0.0, -1.5, 0.0, 0.8);
        crate::view_from(camera, size, 1.0, 0.0, 1.0)
    }

    /// A picture as [`World::build`] makes it, for an engine that has room for everything. What is missing in it is not
    /// handed to the thread but comes back, for a test that does what a disk does.
    fn missing(world: &mut World) -> Vec<Job> {
        world.blocks.put(|_, _| Ok::<_, ()>(true)).unwrap();
        world.blocks.emit(&mut Frame::new(), &view((640, 400)), Features::LAND);
        let jobs: Vec<Job> = core::iter::from_fn(|| world.blocks.to_read()).collect();
        (world.out, world.since) = (world.out + jobs.len(), Instant::now());
        jobs
    }

    fn comes_back(world: &World, mut job: Job, bytes: Option<(&[u8], &mut Tools)>) {
        let mut both = world.reader.0.lock();
        if let Some((file, tools)) = bytes {
            let range = job.range();
            job.bytes().copy_from_slice(&file[range.start as usize..range.end as usize]);
            job.make(tools).unwrap();
        } else {
            job.refuse();
            both.why = Some("a bad place".to_string());
        }
        both.back.push(job);
    }

    /// Such a file, on a disk.
    fn opened(name: &str, file: &[u8]) -> World {
        let path = e2e::source::leave(e2e::source::artefacts("world_alone").join(name), file);
        World::open(Path::from(path.to_str().unwrap()), Features::LAND, Asked::ByKey(Features::LAND)).unwrap().0
    }

    /// A window is hidden while a block is on its way. It is read, and with that nothing is left to look for, although
    /// the block is only there with the next picture.
    #[test]
    fn nobody_looks_for_what_waits_for_a_picture() {
        let file = e2e::land::World::coarse().in_one_file(4 << 10);
        let mut world = opened("hidden", &file);
        let mut tools = world.blocks.tools(TOOLS).unwrap();
        let mut jobs = missing(&mut world);
        assert!(jobs.len() == 1 && world.nap() < SOON);
        let shown = world.look();
        comes_back(&world, jobs.remove(0), Some((&file, &mut tools)));
        assert!(world.look() != shown && world.nap() == Duration::MAX && world.is_waiting());
        // The window is shown again, and the next blocks are missing.
        assert!(!missing(&mut world).is_empty() && world.nap() < SOON);
    }

    /// What cannot be read is said once, and then no more as long as it stays like that, however often it is tried
    /// and however long the disk takes to say so. When all of it is there nobody has to look any more.
    #[test]
    fn what_cannot_be_read_is_said_once() {
        let file = e2e::land::World::coarse().in_one_file(4 << 10);
        let mut world = opened("said_once", &file);
        let mut tools = world.blocks.tools(TOOLS).unwrap();
        assert!(!world.is_waiting() && world.nap() == Duration::MAX);
        // Without the first one there is nothing else to be read.
        let mut jobs = missing(&mut world);
        assert!(jobs.len() == 1 && world.is_waiting() && world.nap() < SOON);
        let mut after = SOON;
        for _ in 0..3 {
            comes_back(&world, jobs.remove(0), None);
            world.look();
            // (That is when it is said: if nothing was known of it.)
            assert_eq!(world.again.map(|(_, after)| after), Some(after), "said more than once");
            assert!(missing(&mut world).is_empty(), "it is tried again at once");
            assert!(world.is_waiting() && world.nap() == SOON);
            while jobs.is_empty() {
                std::thread::sleep(Duration::from_millis(5));
                world.look();
                jobs = missing(&mut world);
            }
            after *= 2;
            // It is on its way.
            world.look();
        }
        // Now it can be read, and all the others.
        while !jobs.is_empty() {
            jobs.into_iter().for_each(|job| comes_back(&world, job, Some((&file, &mut tools))));
            world.look();
            jobs = missing(&mut world);
        }
        world.look();
        assert!(world.again.is_none() && !world.is_waiting() && world.nap() == Duration::MAX);
        assert!(world.blocks.counts().there > 6, "{:?}", world.blocks.counts());
    }

    /// While the window is hidden no picture is made, and nothing is tried again. That is no reason to say the same once
    /// more when it is shown. It makes no difference whether there was a picture since it was refused: the store hears of
    /// that with the next one, and what may be tried again then only waits for somebody to order it.
    #[test]
    fn what_cannot_be_read_is_said_once_however_long_the_window_is_hidden() {
        let file = e2e::land::World::coarse().in_one_file(4 << 10);
        for is_known in [false, true] {
            let mut world = opened("said_and_hidden", &file);
            let mut jobs = missing(&mut world);
            comes_back(&world, jobs.remove(0), None);
            world.look();
            assert!(!is_known || missing(&mut world).is_empty() && world.blocks.counts().refused == 1);
            // It could be tried by now, and then once more.
            let hidden = Instant::now();
            while hidden.elapsed() < 4 * SOON {
                std::thread::sleep(Duration::from_millis(5));
                world.look();
                assert!(world.again.is_some(), "it is forgotten after {:?}, known: {is_known}", hidden.elapsed());
            }
            // Then it is tried.
            let mut jobs = missing(&mut world);
            while jobs.is_empty() {
                assert!(hidden.elapsed() < 2 * LATER, "nobody tries it again");
                world.look();
                jobs = missing(&mut world);
            }
            assert!(jobs.len() == 1 && world.is_waiting() && world.again.is_some_and(|(_, after)| after > SOON), "it is said again");
        }
    }

    /// If it takes almost as long as the pause until a disk says that it cannot read something, or longer, there is a whole
    /// pause after it all the same, and no longer one. Else such a disk would have nothing else to do.
    #[test]
    fn a_pause_begins_when_the_disk_has_said_no() {
        let (file, pause) = (e2e::land::World::coarse().in_one_file(4 << 10), 4 * SOON);
        for took in [pause / 2, pause * 2] {
            let mut world = opened("slow_to_say_no", &file);
            let mut jobs = missing(&mut world);
            world.again = Some((Instant::now().checked_sub(took).unwrap(), pause));
            let before = Instant::now();
            comes_back(&world, jobs.remove(0), None);
            world.look();
            let (since, after) = world.again.unwrap();
            assert!(since >= before && after == pause, "after {took:?}: {:?} ago, and {after:?}", since.elapsed());
            assert!(missing(&mut world).is_empty(), "it is tried again at once");
        }
    }

    /// A disk that is asked for something every now and then is looked at often, and one that takes long seldom.
    #[test]
    fn nobody_looks_all_the_time_whether_a_slow_disk_has_done_something() {
        let file = e2e::land::World::coarse().in_one_file(4 << 10);
        let mut world = opened("slow", &file);
        let mut tools = world.blocks.tools(TOOLS).unwrap();
        let nap_after = |world: &mut World, ms: u64| {
            world.since = Instant::now().checked_sub(Duration::from_millis(ms)).unwrap();
            world.nap()
        };
        assert_eq!(nap_after(&mut world, 1000), Duration::MAX, "nothing is on its way");
        let mut jobs = missing(&mut world);
        // (Between two lines here more time may pass than one thinks, but never less.)
        let [soon, later, much_later] = [0, 800, 4000].map(|ms| nap_after(&mut world, ms));
        assert!(Duration::from_millis(2) <= soon && soon < later && later >= Duration::from_millis(100) && much_later == SOON);
        // Something has come: what is next may not take long.
        world.since = Instant::now().checked_sub(LATER).unwrap();
        comes_back(&world, jobs.remove(0), Some((&file, &mut tools)));
        world.look();
        assert!(world.since.elapsed() < LATER);
    }

    /// A file on a disk that does not answer to somebody who wants more of it than its first bytes, or these, until it
    /// goes on: when somebody says so, or after [`STUCK`].
    struct Stuck {
        file: Vec<u8>,
        from: u64,
        goes_on: Shared<bool>,
    }

    const STUCK: Duration = Duration::from_secs(30);

    impl Source for Stuck {
        fn size(&self) -> Result<u64, String> {
            self.file.size()
        }

        fn read_at(&self, place: u64, into: &mut [u8]) -> Result<usize, String> {
            let since = Instant::now();
            let mut goes_on = self.goes_on.lock();
            while place >= self.from && !*goes_on && since.elapsed() < STUCK {
                goes_on.wait_for(STUCK);
            }
            self.file.read_at(place, into)
        }
    }

    /// If a disk does not answer the window goes on without what is on it: after a moment if a key was pressed, or for the
    /// first picture, and at once from then on. What has come in the end is shown.
    #[test]
    fn a_window_does_not_wait_for_a_disk_that_does_not_answer() {
        let _gpu = e2e::gpu_lock();
        let file = e2e::land::World::coarse().in_one_file(4 << 10);
        let goes_on = Shared::new(false);
        let opened = |from: u64, asked: Asked| {
            let stuck = Stuck { file: file.clone(), from, goes_on: goes_on.clone() };
            World::out_of(move || Ok(Box::new(stuck)), Path::from("a.world"), Features::LAND, asked)
        };
        let since = Instant::now();
        assert_eq!(opened(0, Asked::ByKey(Features::LAND)).err().unwrap(), "a.world: no answer from the disk");
        assert!((PATIENCE..STUCK / 2).contains(&since.elapsed()), "after {:?}", since.elapsed());

        let (mut engine, mut frame, view) = (e2e::engine(64, 48, SdrSrgb), Frame::new(), view((64, 48)));
        let settings = Settings { features: Features::LAND, tier: 1, output: SdrSrgb };
        for asked in [Asked::ByKey(Features::LAND), Asked::ToStart] {
            *goes_on.lock() = false;
            let (mut world, corners) = opened(1, asked).unwrap();
            engine.set_land(Some(&corners)).unwrap();
            let mut picture = |world: &mut World, is_all: bool| {
                let since = Instant::now();
                world.look();
                world.build(&mut engine, &mut frame, &view, &Scene::default(), &settings, is_all).unwrap().unwrap();
                (since.elapsed(), frame.tiles().len())
            };
            let (first, tiles) = picture(&mut world, false);
            assert!((PATIENCE..STUCK / 2).contains(&first) && tiles == 0, "after {first:?}, {tiles} tiles");
            let (next, tiles) = picture(&mut world, false);
            assert!(next < first && tiles == 0, "after {next:?}, {tiles} tiles");
            *goes_on.lock() = true;
            goes_on.wake();
            while world.is_waiting() {
                std::thread::sleep(Duration::from_millis(1));
                picture(&mut world, false);
            }
            let (_, tiles) = picture(&mut world, false);
            assert_eq!(tiles, picture(&mut world, true).1);
            assert!(tiles > 3, "{tiles}");
        }
    }
}
