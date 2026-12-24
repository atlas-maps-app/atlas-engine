//! The Earth out of one file, of which only what is in view is in memory (`docs/parts/store.md`). A thread reads what a
//! picture misses and makes corners of it, and the picture shows something coarser until that is there.

use crate::land::{self, Asked, wrong};
use alloc::string::{String, ToString};
use alloc::{format, vec, vec::Vec};
use atlas_engine::{Engine, GpuError, Scene, Settings, build_frame_of_blocks};
use atlas_frame::{Features, Frame, View};
use atlas_land::Corners;
use atlas_land::blocks::{Blocks, Job, Limits, Tools};
use atlas_sys::{File, Instant, Path, Shared, Thread};
use core::time::Duration;

/// The most that there may be. A picture of 2880 x 1800 needs room for 96 blocks, 12.6 MB for the GPU, so that it need
/// not read again what it has just had. The rest is far more than such a picture has ever taken.
const LIMITS: Limits = Limits { blocks: 96, words: 512 << 10, orders: 4, memory: 32 << 20 };
/// What the thread may take to unpack blocks.
const TOOLS: usize = 8 << 20;
/// What cannot be read is tried again after so long, and then after twice as long each time.
const SOON: Duration = Duration::from_millis(250);
const LATER: Duration = Duration::from_secs(4);

/// What goes to the thread, and what comes back from it.
struct Both {
    /// What matters most comes first.
    to_read: Vec<Job>,
    back: Vec<Job>,
    /// Why the last one that was refused was.
    why: Option<String>,
    ends: bool,
}

/// Bytes that can be had from any place on. The thread has them.
trait Source: Send + 'static {
    /// How many there were, if not so many as there is room for.
    fn read_at(&self, place: u64, into: &mut [u8]) -> Result<usize, String>;
}

impl Source for File {
    fn read_at(&self, place: u64, into: &mut [u8]) -> Result<usize, String> {
        File::read_at(self, place, into).map_err(|e| e.to_string())
    }
}

/// All that is in a file. A phone's package has no other way: it hands out a file from its beginning to its end, and
/// that to the program's own thread.
impl Source for Vec<u8> {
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
    both: Shared<Both>,
    /// So many jobs are with the thread.
    out: usize,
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
        if let Some(all) = land::shipped(&path) {
            let all = all?;
            if all.len() == land::LARGEST {
                return Err(wrong(&path, &"too large: a file of the package is in memory as a whole"));
            }
            let bytes = all.len() as u64;
            return Self::out_of(all, bytes, path, features, asked);
        }
        let file = File::open(&path).map_err(|why| wrong(&path, &why))?;
        let bytes = file.size().map_err(|why| wrong(&path, &why))?;
        Self::out_of(file, bytes, path, features, asked)
    }

    fn out_of(file: impl Source, bytes: u64, path: Path, features: Features, asked: Asked) -> Result<(Self, Corners), String> {
        let mut layers = layers(&file, bytes).map_err(|why| wrong(&path, &why))?;
        layers.retain(|layer| layer.name() == "land" || land::is_on(layer.name(), features));
        let (blocks, corners) = Blocks::new(&layers, &LIMITS).map_err(|unfit| wrong(&path, &unfit.why))?;
        let tools = blocks.tools(TOOLS).map_err(|refused| wrong(&path, &refused))?;
        let most = LIMITS.orders as usize;
        let both = Shared::new(Both { to_read: Vec::with_capacity(most), back: Vec::with_capacity(most), why: None, ends: false });
        let theirs = both.clone();
        // (Nobody waits for its end: a disk that does not answer would hold the program.)
        Thread::start(c"atlas reads", 64 << 10, move || read_all(&theirs, &file, tools)).map_err(|e| e.to_string())?;
        let is_asked_for = asked == Asked::ToStart;
        Ok((Self { path, blocks, both, out: 0, news: 0, is_new: true, is_asked_for, again: None }, corners))
    }

    pub fn blocks(&self) -> &Blocks {
        &self.blocks
    }

    /// Takes what the thread has done. The number that comes back is another one whenever the next picture would
    /// show more than the last.
    pub fn look(&mut self) -> u64 {
        let mut both = self.both.lock();
        self.out -= both.back.len();
        self.news += both.back.len() as u64;
        both.back.drain(..).for_each(|job| self.blocks.arrived(job));
        let why = both.why.take();
        drop(both);
        let counts = self.blocks.counts();
        // What has come may have to wait for a picture, because the last one still shows what was in its place.
        self.news += u64::from(self.out == 0 && counts.on_their_way > 0);
        if counts.refused == 0 && why.is_none() {
            // (What is tried again may be on its way, and nobody knows yet whether it can be had now.)
            if counts.on_their_way == 0 {
                self.again = None;
            }
            return self.news;
        }
        match self.again {
            None => {
                crate::complain("the ground stays coarse", &wrong(&self.path, &why.unwrap_or_default()));
                self.again = Some((Instant::now(), SOON));
            }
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

    /// How long nobody has to look whether anything has come. (What has come is there with the next picture. If the
    /// window is hidden there may be none for hours.)
    pub fn nap(&self) -> Duration {
        match self.again {
            _ if self.out > 0 => Duration::from_millis(2),
            Some(_) => SOON,
            None => Duration::MAX,
        }
    }

    /// Builds a frame of what is there, and has what is missing read. `is_all`: not before all is there. The inner
    /// result is as [`land::build`] says. If the GPU was late the next frame goes on where this one was.
    pub fn build(
        &mut self,
        engine: &mut Engine,
        frame: &mut Frame,
        view: &View,
        scene: &Scene<'_>,
        settings: &Settings,
        is_all: bool,
    ) -> Result<Result<(), GpuError>, String> {
        let is_all = self.is_new || is_all;
        loop {
            let copied = self.blocks.put(|slot, words| engine.put_corners(slot, words));
            if copied.is_err() {
                return Ok(copied);
            }
            let built = build_frame_of_blocks(frame, view, engine.turn(), scene, &mut self.blocks, settings);
            built.map_err(|_| "frame full".to_string())?;
            let mut both = self.both.lock();
            while let Some(job) = self.blocks.to_read() {
                both.to_read.push(job);
                self.out += 1;
                self.both.wake();
            }
            if !is_all || !self.is_reading() {
                (self.is_new, self.is_asked_for) = (false, false);
                return Ok(copied);
            }
            // For all of them, and not for the first that comes: else it would be up to the disk which of them are there in the
            // end where there is no room for all that a picture asks for.
            while both.back.len() < self.out {
                both.wait();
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

impl Drop for World {
    fn drop(&mut self) {
        self.both.lock().ends = true;
        self.both.wake();
    }
}

/// What is in a file of so many bytes.
fn layers(file: &impl Source, bytes: u64) -> Result<Vec<atlas_gate::Layer>, String> {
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
fn read_all(shared: &Shared<Both>, file: &impl Source, mut tools: Tools) {
    let mut both = shared.lock();
    while !both.ends {
        if both.to_read.is_empty() {
            both.wait();
            continue;
        }
        let mut job = both.to_read.remove(0);
        drop(both);
        let failed = read(file, &mut job, &mut tools).err();
        both = shared.lock();
        both.back.push(job);
        if failed.is_some() {
            both.why = failed;
        }
        shared.wake();
    }
}

fn read(file: &impl Source, job: &mut Job, tools: &mut Tools) -> Result<(), String> {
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
    use atlas_assembler::{Content, write_world};
    use atlas_camera::Camera;
    use atlas_geo::Geodetic;

    /// A picture as [`World::build`] makes it, for an engine that has room for everything. What is missing in it is not
    /// handed to the thread but comes back, for a test that does what a disk does.
    fn missing(world: &mut World) -> Vec<Job> {
        let camera = Camera::from_geodetic(Geodetic::from_degrees(50.0, 10.0, 3.0e6), 0.0, -1.5, 0.0, 0.8);
        let view = crate::view_from(camera, (640, 400), 1.0, 0.0, 1.0);
        world.blocks.put(|_, _| Ok::<_, ()>(true)).unwrap();
        world.blocks.emit(&mut Frame::new(), &view, Features::LAND);
        let jobs: Vec<Job> = core::iter::from_fn(|| world.blocks.to_read()).collect();
        world.out += jobs.len();
        jobs
    }

    fn comes_back(world: &World, mut job: Job, bytes: Option<(&[u8], &mut Tools)>) {
        let mut both = world.both.lock();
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

    /// A window is hidden while a block is on its way. It is read, and with that nothing is left to look for, although
    /// the block is only there with the next picture.
    #[test]
    fn nobody_looks_for_what_waits_for_a_picture() {
        let file = write_world(&[("land", Content::Areas(&e2e::land::World::coarse().mosaic))], 4 << 10).unwrap();
        let path = e2e::source::artefacts("world").join("hidden.world");
        std::fs::write(&path, &file).unwrap();
        let (mut world, _) = World::open(Path::from(path.to_str().unwrap()), Features::LAND, Asked::ByKey).unwrap();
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
        let file = write_world(&[("land", Content::Areas(&e2e::land::World::coarse().mosaic))], 4 << 10).unwrap();
        let path = e2e::source::artefacts("world").join("said_once.world");
        std::fs::write(&path, &file).unwrap();
        let (mut world, _) = World::open(Path::from(path.to_str().unwrap()), Features::LAND, Asked::ByKey).unwrap();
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
}
