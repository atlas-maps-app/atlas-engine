//! What covers the ground in the program, and photos of it: the file, of which only what is in view is in memory, and how the engine gets
//! tiles of it. A thread reads what a picture misses, and the picture shows something coarser until that is there (`docs/parts/cover.md`,
//! `docs/parts/photos.md`).

use crate::land::wrong;
use crate::world::{Source, has_come};
use alloc::string::{String, ToString};
use alloc::{boxed::Box, format, vec::Vec};
use atlas_cover::{Choice, What};
use atlas_engine::{CoverSize, Engine};
use atlas_frame::View;
use atlas_gate::{Cover, Ground, Photos, Refused, UnpackedCover, UnpackedPhoto};
use atlas_geo::cover::{Cells, Room};
use atlas_geo::cube::Tile;
use atlas_geo::{Place, photo};
use atlas_sys::{File, Instant, Path, Shared, Thread};
use core::ops::Range;
use core::time::Duration;

/// So many tiles are in the GPU's memory, 7.5 MB, or 30 MB for photos. The picture of a phone reads that many at the most, or nearly
/// (`atlas_cover`).
const PLACES: u32 = 112;
/// So many a picture of a flight may bring along, 266 KB.
pub const IN_FLIGHT: u32 = 4;
/// And of photos, 533 KB.
pub const PHOTOS_IN_FLIGHT: u32 = 2;
/// So many are with the thread at the most. What was asked for when the camera was somewhere else is soon done.
const JOBS: usize = 8;
/// So many the thread keeps as they came out of the file, 2.1 MB: a tile is told after the one that it is a quarter of.
const KEPT: usize = 32;
/// And of photos, 6.7 MB. (There can be 15 on the way to the finest one.)
const PHOTOS_KEPT: usize = 16;
/// Somebody who looks at a window waits no longer for a disk.
const PATIENCE: Duration = Duration::from_secs(1);
const SELDOM: Duration = Duration::from_millis(250);
/// Who has not moved the camera for so long lets it rest. (That is less than what the best picture waits for, so that has it all.)
const REST: Duration = Duration::from_millis(200);

/// What the tiles are of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Of {
    Cover,
    Photos,
}

impl Of {
    fn takes(self, engine: &Engine) -> bool {
        if self == Self::Cover { engine.takes_cover() } else { engine.takes_photos() }
    }

    fn named(self) -> &'static str {
        if self == Self::Cover { "what covers the ground" } else { "photos of the ground" }
    }
}

/// The cells of a tile, as the engine takes them.
enum Held {
    Cover(Cells),
    Photo(Vec<u8>),
}

/// One tile on its way.
struct Job {
    tile: Tile,
    what: What,
    cells: Held,
}

/// What a file says of itself.
struct Says {
    levels: u8,
    /// Whose data it is.
    notice: String,
    /// What it shows, and the corners of the place that this is within, in the south-west and in the north-east. Without: the whole Earth.
    shows: Option<(String, [Place; 2])>,
}

/// What goes to the thread, and what comes back from it.
struct Both {
    /// What the file says of itself, or what is wrong with it.
    opened: Option<Result<Says, String>>,
    to_read: Vec<Job>,
    back: Vec<Job>,
    /// Why the last tile that could not be read could not.
    why: Option<String>,
    ends: bool,
}

/// The thread, for as long as somebody needs it.
struct Reader(Shared<Both>);

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.lock().ends = true;
        self.0.wake();
    }
}

/// See the head of this file.
pub struct Covering {
    of: Of,
    path: Path,
    choice: Choice,
    reader: Reader,
    notice: String,
    /// As in [`Says`].
    shows: Option<(String, [Place; 2])>,
    /// Jobs that nobody needs now, and the tiles that the others are for.
    spare: Vec<Job>,
    out: Vec<Tile>,
    since: Instant,
    /// The table that the engine has.
    told: Option<u64>,
    /// Another number whenever a picture would show more than the last one did.
    news: u64,
    /// The first picture waits for what it can bring along.
    is_new: bool,
    /// When the camera was seen to move.
    moved: Instant,
    /// Somebody was told that something cannot be read.
    is_said: bool,
}

/// Opens the file that somebody named, and gives the engine room for tiles of it. A picture may bring `at_once` of them along. This comes
/// before the land ([`Engine::set_cover`]). `None`: nobody named one.
pub fn give(file: Option<&String>, at_once: u32, engine: &mut Engine) -> Result<Option<Covering>, String> {
    let Some(file) = file else { return Ok(None) };
    let path = Path::from(file.as_str());
    let there = path.clone();
    let mut covering = Covering::out_of(move || Ok(Box::new(File::open(&there).map_err(|e| e.to_string())?)), path)?;
    engine.set_cover(Some(CoverSize { places: PLACES, at_once })).map_err(|e| e.to_string())?;
    // (That there is nothing yet. For pictures with buildings programs are made before the first one, and those are for land with cover.)
    covering.tell(engine)?;
    crate::say(format_args!("what covers the ground: {}", covering.notice));
    Ok(Some(covering))
}

/// The same for photos of the ground. They lie on a surface, so this comes before that ([`Engine::set_photos`]).
pub fn give_photos(file: Option<&String>, at_once: u32, engine: &mut Engine) -> Result<Option<Covering>, String> {
    let Some(file) = file else { return Ok(None) };
    let path = Path::from(file.as_str());
    let there = path.clone();
    let mut photos = Covering::of_photos(move || Ok(Box::new(File::open(&there).map_err(|e| e.to_string())?)), path)?;
    engine.set_photos(Some(CoverSize { places: PLACES, at_once })).map_err(|e| e.to_string())?;
    photos.tell(engine)?;
    crate::say(format_args!("photos of the ground: {}, {}", photos.shows.as_ref().map_or("", |(what, _)| what), photos.notice));
    Ok(Some(photos))
}

impl Covering {
    /// Whose data these are. That goes into every picture that is stored.
    pub fn notice(&self) -> &str {
        &self.notice
    }

    /// The corners of the place that they are of, in the south-west and in the north-east. `None`: of the whole Earth.
    pub fn corners(&self) -> Option<[Place; 2]> {
        self.shows.as_ref().map(|(_, corners)| *corners)
    }

    /// The ground is a surface from now on that is nowhere higher than so many metres where these are.
    pub fn lie_on(&mut self, highest: f64) {
        self.choice.lie_on(highest);
    }

    fn out_of(open: impl FnOnce() -> Result<Box<dyn Source>, String> + Send + 'static, path: Path) -> Result<Self, String> {
        Self::read_by(Of::Cover, |both| read_all::<OfCover>(both, open), path)
    }

    fn of_photos(open: impl FnOnce() -> Result<Box<dyn Source>, String> + Send + 'static, path: Path) -> Result<Self, String> {
        Self::read_by(Of::Photos, |both| read_all::<OfPhotos>(both, open), path)
    }

    /// `reads` is what the thread does.
    fn read_by(of: Of, reads: impl FnOnce(&Shared<Both>) + Send + 'static, path: Path) -> Result<Self, String> {
        let [to_read, back] = [Vec::with_capacity(JOBS), Vec::with_capacity(JOBS)];
        let reader = Reader(Shared::new(Both { opened: None, to_read, back, why: None, ends: false }));
        let theirs = reader.0.clone();
        let name = if of == Of::Cover { c"atlas covers" } else { c"atlas photos" };
        Thread::start(name, 256 << 10, move || reads(&theirs)).map_err(|e| e.to_string())?;
        let mut both = reader.0.lock();
        // (Nobody looks at anything yet when the program starts.)
        let _ = has_come(&mut both, Instant::now(), Duration::MAX, |both| both.opened.is_some());
        let opened = both.opened.take().unwrap_or_else(|| Err("no answer from the disk".to_string()));
        drop(both);
        let Says { levels, notice, shows } = opened.map_err(|why| wrong(&path, &why))?;
        let (choice, cells): (_, fn() -> Held) = match of {
            Of::Cover => (Choice::new(PLACES as usize, levels), || Held::Cover(Cells::all(0))),
            Of::Photos => (Choice::of_some_places(PLACES as usize, levels), || Held::Photo(alloc::vec![0; 4 * Cells::BYTES])),
        };
        let job = |_| Job { tile: Tile::whole(0), what: What::Nothing, cells: cells() };
        Ok(Self {
            of,
            path,
            choice,
            reader,
            notice,
            shows,
            spare: (0..JOBS).map(job).collect(),
            out: Vec::with_capacity(JOBS),
            since: Instant::now(),
            told: None,
            news: 0,
            is_new: true,
            moved: Instant::now(),
            is_said: false,
        })
    }

    /// Gives the engine what has come for a picture, as far as the next frame can bring it along, and has what is missing read.
    /// `is_all`: not before all is there. The first picture waits as well, but only for as much as it can bring along, and not for long.
    pub fn bring(&mut self, engine: &mut Engine, view: &View, is_all: bool) -> Result<(), String> {
        let (since, at_most) = (Instant::now(), if is_all { Duration::MAX } else { PATIENCE });
        let waits = is_all || self.is_new;
        self.is_new = false;
        if self.choice.look(view) {
            self.moved = Instant::now();
        }
        if is_all || self.rests() {
            self.choice.rest();
        }
        let reader = self.reader.0.clone();
        let mut both = reader.lock();
        loop {
            let mut next = 0;
            while let Some(job) = both.back.get(next) {
                if job.what.has_cells() && !self.of.takes(engine) {
                    next += 1;
                    continue;
                }
                let job = both.back.remove(next);
                if let Some(place) = self.choice.put(job.tile, job.what) {
                    let given = match &job.cells {
                        Held::Cover(cells) => engine.give_cover(place as u32, cells),
                        Held::Photo(cells) => engine.give_photo(place as u32, cells),
                    };
                    given.map_err(|e| e.to_string())?;
                }
                self.out.retain(|tile| *tile != job.tile);
                self.spare.push(job);
                self.since = Instant::now();
            }
            // (What has come may say that there is more, or less, than anybody knew.)
            if self.choice.look_again() && (is_all || self.rests()) {
                self.choice.rest();
            }
            if let Some(why) = both.why.take() {
                let why = wrong(&self.path, &why);
                if is_all {
                    return Err(why);
                }
                if !core::mem::replace(&mut self.is_said, true) {
                    crate::complain(&format!("{} stays coarse", self.of.named()), &why);
                }
            }
            for tile in self.choice.missing() {
                if self.out.contains(&tile) {
                    continue;
                }
                let Some(job) = self.spare.pop() else { break };
                if self.out.is_empty() {
                    self.since = Instant::now();
                }
                self.out.push(tile);
                both.to_read.push(Job { tile, ..job });
                reader.wake();
            }
            if !waits || self.out.is_empty() || !self.of.takes(engine) || !has_come(&mut both, since, at_most, |both| !both.back.is_empty())
            {
                break;
            }
        }
        self.tell(engine)
    }

    /// Tells the engine where everything is, if that is not what it was told last.
    fn tell(&mut self, engine: &mut Engine) -> Result<(), String> {
        if self.told != Some(self.choice.changes()) {
            let table = self.choice.table();
            let told = if self.of == Of::Cover { engine.tell_cover(table) } else { engine.tell_photos(table) };
            told.map_err(|e| e.to_string())?;
            self.told = Some(self.choice.changes());
        }
        Ok(())
    }

    /// Whether the camera rests, and the next picture would be finer for that.
    fn rests(&self) -> bool {
        self.choice.may_be_finer() && self.moved.elapsed() >= REST
    }

    /// Another number whenever the next picture would show more than the last.
    pub fn news(&mut self) -> u64 {
        self.news += u64::from(self.rests() || !self.reader.0.lock().back.is_empty());
        self.news
    }

    /// Whether more may come by itself.
    pub fn is_waiting(&self) -> bool {
        self.choice.may_be_finer() || !self.out.is_empty()
    }

    /// How long nobody has to look whether anything has come. That is seldom if it takes long.
    pub fn nap(&self) -> Duration {
        let soon = Duration::from_millis(2);
        let read = if self.out.is_empty() { Duration::MAX } else { (self.since.elapsed() / 8).clamp(soon, SELDOM) };
        let rest = if self.choice.may_be_finer() { REST.saturating_sub(self.moved.elapsed()).max(soon) } else { Duration::MAX };
        read.min(rest)
    }
}

/// A file with tiles, each of which is told after the one that it is a quarter of.
trait Tiled: Sized {
    /// A tile as it came out of the file.
    type Own: Default;
    /// Its cells, as the engine takes them.
    type Cells;
    /// So many of the first the thread keeps.
    const KEPT: usize;

    /// Reads what says where everything is.
    fn open(file: &dyn Source) -> Result<Self, String>;
    fn says(&self) -> Says;
    fn tile(own: &Self::Own) -> Option<Tile>;
    /// Where in the file a tile is, or what it is if it has no bytes there.
    fn place(&self, tile: Tile, above: Option<&Self::Own>) -> Result<Result<Range<u64>, What>, Refused>;
    fn read(&mut self, tile: Tile, bytes: &[u8], above: Option<&Self::Own>, own: &mut Self::Own) -> Result<(), Refused>;
    /// What one is that was read, and its cells if it has some.
    fn give(own: &Self::Own, cells: &mut Self::Cells) -> What;
    fn held(cells: &mut Held) -> Option<&mut Self::Cells>;
}

/// What covers the ground.
struct OfCover(Cover, Room);

impl Tiled for OfCover {
    type Own = UnpackedCover;
    type Cells = Cells;
    const KEPT: usize = KEPT;

    fn open(file: &dyn Source) -> Result<Self, String> {
        let size = file.size()?;
        let [mut first, mut last] =
            [alloc::vec![0; Cover::FIRST], alloc::vec![0; (Cover::end(size).end - Cover::end(size).start) as usize]];
        let there = file.read_at(0, &mut first)?;
        let end = file.read_at(Cover::end(size).start, &mut last)?;
        let cover = Cover::new(&first[..there], &last[..end], size).map_err(|refused| refused.to_string())?;
        Ok(Self(cover, Room::default()))
    }

    fn says(&self) -> Says {
        Says { levels: self.0.levels(), notice: self.0.notice().to_string(), shows: None }
    }

    fn tile(own: &UnpackedCover) -> Option<Tile> {
        own.tile()
    }

    fn place(&self, tile: Tile, above: Option<&UnpackedCover>) -> Result<Result<Range<u64>, What>, Refused> {
        Ok(match self.0.ground(tile, above)? {
            Some(Ground::Block(place)) => Ok(place.range()),
            Some(Ground::All(class)) => Err(What::All(class)),
            None => Err(What::Nothing),
        })
    }

    fn read(&mut self, tile: Tile, bytes: &[u8], above: Option<&UnpackedCover>, own: &mut UnpackedCover) -> Result<(), Refused> {
        self.0.read(tile, bytes, above, &mut self.1, own).map(|_| ())
    }

    fn give(own: &UnpackedCover, cells: &mut Cells) -> What {
        let Some(own) = own.cells() else { return What::Nothing };
        cells.copy_from(own);
        What::Cells
    }

    fn held(cells: &mut Held) -> Option<&mut Cells> {
        if let Held::Cover(cells) = cells { Some(cells) } else { None }
    }
}

/// Photos of it.
struct OfPhotos(Photos, photo::Room);

impl Tiled for OfPhotos {
    type Own = UnpackedPhoto;
    type Cells = Vec<u8>;
    const KEPT: usize = PHOTOS_KEPT;

    fn open(file: &dyn Source) -> Result<Self, String> {
        let mut first = alloc::vec![0; Photos::FIRST];
        let there = file.read_at(0, &mut first)?;
        let photos = Photos::new(&first[..there], file.size()?).map_err(|refused| refused.to_string())?;
        Ok(Self(photos, photo::Room::default()))
    }

    fn says(&self) -> Says {
        let Self(photos, _) = self;
        let shows = (format!("{}, {}", photos.name(), photos.when()), photos.frame());
        Says { levels: photos.levels(), notice: photos.notice().to_string(), shows: Some(shows) }
    }

    fn tile(own: &UnpackedPhoto) -> Option<Tile> {
        own.tile()
    }

    fn place(&self, tile: Tile, above: Option<&UnpackedPhoto>) -> Result<Result<Range<u64>, What>, Refused> {
        Ok(self.0.place(tile, above)?.map(|place| place.range()).ok_or(What::Nothing))
    }

    fn read(&mut self, tile: Tile, bytes: &[u8], above: Option<&UnpackedPhoto>, own: &mut UnpackedPhoto) -> Result<(), Refused> {
        self.0.read(tile, bytes, above, &mut self.1, own).map(|_| ())
    }

    fn give(own: &UnpackedPhoto, out: &mut Vec<u8>) -> What {
        let quarters = own.quarters().iter().rev().fold(0, |all, is_there| all << 1 | u8::from(*is_there));
        let cells = own.cells().filter(|cells| cells.is_some());
        if let Some(cells) = cells {
            cells.write(1, out);
        }
        What::Some { cells: cells.is_some(), quarters }
    }

    fn held(cells: &mut Held) -> Option<&mut Vec<u8>> {
        if let Held::Photo(cells) = cells { Some(cells) } else { None }
    }
}

/// What the thread has.
struct Kept<T: Tiled> {
    file: Box<dyn Source>,
    of: T,
    /// Tiles as they came out of the file, and when each was of use for the last time.
    kept: Vec<(T::Own, u64)>,
    turn: u64,
    bytes: Vec<u8>,
}

impl<T: Tiled> Kept<T> {
    fn open(file: Box<dyn Source>) -> Result<Self, String> {
        Ok(Self { of: T::open(&*file)?, file, kept: Vec::with_capacity(T::KEPT), turn: 0, bytes: Vec::new() })
    }

    /// What a tile is, and its cells if it has some. It is told after the one that it is a quarter of, and so on: those are read first, as
    /// far as they are not here.
    fn find(&mut self, tile: Tile, cells: &mut T::Cells) -> Result<What, String> {
        self.turn += 1;
        let is_here = |level: u8| self.kept.iter().position(|(kept, _)| T::tile(kept) == Some(tile.above(level)));
        let mut at = (0..=tile.level).rev().find_map(is_here);
        loop {
            let above = at.map(|at| {
                self.kept[at].1 = self.turn;
                &self.kept[at].0
            });
            let level = above.and_then(T::tile).map_or(0, |above| above.level + 1);
            if let (true, Some(own)) = (level > tile.level, above) {
                return Ok(T::give(own, cells));
            }
            let next = tile.above(level);
            let refused = |refused: Refused| refused.to_string();
            let range = match self.of.place(next, above).map_err(refused)? {
                Ok(range) => range,
                Err(what) => return Ok(what),
            };
            self.bytes.resize((range.end - range.start) as usize, 0);
            if self.file.read_at(range.start, &mut self.bytes)? != self.bytes.len() {
                return Err("it ends too early".to_string());
            }
            // Into the place of the one that was of no use for the longest time.
            let mut own = if self.kept.len() < T::KEPT {
                T::Own::default()
            } else {
                let oldest = (0..T::KEPT).filter(|i| Some(*i) != at).min_by_key(|i| self.kept[*i].1).unwrap_or(0);
                if at == Some(T::KEPT - 1) {
                    at = Some(oldest); // the last one takes its place
                }
                self.kept.swap_remove(oldest).0
            };
            let above = at.map(|at| &self.kept[at].0);
            let read = self.of.read(next, &self.bytes, above, &mut own).map_err(refused);
            at = Some(self.kept.len());
            self.kept.push((own, self.turn));
            read?;
        }
    }
}

/// What the thread does.
fn read_all<T: Tiled>(shared: &Shared<Both>, open: impl FnOnce() -> Result<Box<dyn Source>, String>) {
    let opened = open().and_then(Kept::<T>::open);
    let mut both = shared.lock();
    let mut tiles = match opened {
        Ok(tiles) => {
            both.opened = Some(Ok(tiles.of.says()));
            tiles
        }
        Err(why) => {
            both.opened = Some(Err(why));
            return shared.wake();
        }
    };
    shared.wake();
    while !both.ends {
        if both.to_read.is_empty() {
            both.wait();
            continue;
        }
        let mut job = both.to_read.remove(0);
        drop(both);
        let found = T::held(&mut job.cells).map_or(Ok(What::Nothing), |cells| tiles.find(job.tile, cells));
        both = shared.lock();
        // What cannot be read is shown as coarse as it is there.
        job.what = found.unwrap_or_else(|why| {
            let Tile { level, face, x, y } = job.tile;
            both.why = Some(format!("the tile {x}, {y} of level {level} on face {face}: {why}"));
            What::Nothing
        });
        both.back.push(job);
        shared.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_assembler::{ClassMap, Sheet};
    use atlas_camera::Camera;
    use atlas_frame::OutputMode::SdrSrgb;
    use atlas_gate::{CoverWay, Covered, PhotoWay};
    use atlas_geo::Geodetic;

    use std::sync::{Arc, OnceLock};

    type Tiles = Kept<OfCover>;

    const LEVELS: u8 = 4;

    /// A file of the whole Earth: stripes at a slant, and nothing but water in the south.
    fn file() -> Vec<u8> {
        static FILE: OnceLock<Vec<u8>> = OnceLock::new();
        FILE.get_or_init(make).clone()
    }

    fn make() -> Vec<u8> {
        let sheets: Vec<Sheet> = (0..72).map(|n| Sheet { place: [n % 12, n / 12] }).collect();
        let part = |sheet: usize, _: usize| {
            let [west, north] = sheets[sheet].place.map(|n| n as usize * 120);
            let class = |cell: usize| match (west + cell % 120, north + cell / 120) {
                (_, 400..) => atlas_geo::cover::WATER,
                (x, y) => 1 + ((x + 2 * y) / 25 % 5) as u8,
            };
            Ok((0..120 * 120).map(class).collect())
        };
        let map = ClassMap { per_degree: 4, cells: 120, side: 120, sheets: &sheets, beyond: 0, part: &part, threads: 4 };
        atlas_assembler::cover(&map, LEVELS, "made up").expect("a file").0
    }

    fn view(lat: f64, height: f64) -> View {
        let camera = Camera::from_geodetic(Geodetic::from_degrees(lat, 10.0, height), 0.0, -1.5, 0.0, 0.8);
        crate::view_from(camera, (640, 400), 1.0, 0.0, 1.0)
    }

    struct Disk {
        file: Vec<u8>,
        /// Nothing behind so many bytes can be read, but for the end.
        broken: u64,
    }

    impl Source for Disk {
        fn size(&self) -> Result<u64, String> {
            self.file.size()
        }
        fn read_at(&self, at: u64, bytes: &mut [u8]) -> Result<usize, String> {
            let is_end = at + bytes.len() as u64 == self.file.len() as u64;
            if at >= self.broken && !is_end { Err("a bad place".to_string()) } else { self.file.read_at(at, bytes) }
        }
    }

    /// The thread finds each tile, in whatever order it is asked for them, as somebody does who has the whole file in memory and goes
    /// down from the face every time. And what it was asked for a moment ago it has still.
    #[test]
    fn the_thread_finds_what_is_in_the_file() {
        let file = file();
        let mut tiles = Tiles::open(Box::new(file.clone())).unwrap();
        let cover = Cover::whole(&file).unwrap();
        let (mut cells, mut random) = (Cells::all(0), 7u32);
        let mut counts = [0; 3];
        // (For a tile it takes up to one of each level along, so of the 32 that it keeps these are among the last that were of use.)
        let mut asked = [None; KEPT / LEVELS as usize];
        for _ in 0..1500 {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let level = (random >> 28) as u8 % (LEVELS + 1);
            let place = |shift: u32| random >> shift & ((1 << level) - 1);
            let tile = Tile { level, face: (random >> 24) as u8 % 6, x: place(4), y: place(12) };
            let found = tiles.find(tile, &mut cells);
            asked.rotate_right(1);
            asked[0] = (found == Ok(What::Cells)).then_some(tile);
            for asked in asked.into_iter().flatten() {
                assert!(tiles.kept.iter().any(|(kept, _)| kept.tile() == Some(asked)), "{asked:?} is gone when {tile:?} has come");
            }
            if level == LEVELS {
                // Nobody asks for such a one: `Choice` knows how many there are.
                assert!(found.is_err() || found == Ok(What::Nothing) || matches!(found, Ok(What::All(_))), "{tile:?}: {found:?}");
                continue;
            }
            match CoverWay::new(&cover, &file[..]).to(tile).unwrap() {
                Covered::All(class) => {
                    assert_eq!(found, Ok(What::All(class)), "{tile:?}");
                    counts[0] += 1;
                }
                Covered::Cells(right) => {
                    assert_eq!(found, Ok(What::Cells), "{tile:?}");
                    assert!(cells == *right, "{tile:?}");
                    counts[1] += 1;
                }
                Covered::Coarser(_) => {
                    assert_eq!(found, Ok(What::Nothing), "{tile:?}");
                    counts[2] += 1;
                }
            }
        }
        assert!(tiles.kept.len() == KEPT && counts[0] > 50 && counts[1] > 500, "{counts:?}");
    }

    /// The same for photos of a small place, and for what is beside it, of which there is nothing.
    #[test]
    fn the_thread_finds_photos_and_that_there_are_none() {
        let file = e2e::photos::larger_file(700.0, [1000, 800]);
        let photos = Photos::new(&file, file.len() as u64).unwrap();
        let mut tiles = Kept::<OfPhotos>::open(Box::new(file.clone())).unwrap();
        let says = tiles.of.says();
        assert_eq!((says.levels, &*says.notice), (photos.levels(), e2e::photos::ABOUT.notice));
        assert_eq!(says.shows, Some(("Nowhere, summer of 2023".to_string(), photos.frame())));
        let corners = photos.frame().map(|place| [place.lat(), place.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE)));
        let mut rng = e2e::Rng(9);
        let [mut cells, mut right] = [(); 2].map(|()| vec![7; 4 * Cells::BYTES]);
        // None, some with cells, and some without that say which finer ones there are.
        let mut counts = [0; 3];
        for _ in 0..800 {
            let level = rng.range(0.0, f64::from(photos.levels())) as u8;
            let [lat, lon] =
                [0, 1].map(|i| rng.range(1.5 * corners[0][i] - 0.5 * corners[1][i], 1.5 * corners[1][i] - 0.5 * corners[0][i]));
            let (tile, _) = Tile::seen(e2e::photos::under(Geodetic::from_degrees(lat, lon, 0.0)), level);
            let mut way = PhotoWay::new(&photos, &file[..]);
            let there = way.to(tile).unwrap();
            let found = tiles.find(tile, &mut cells).unwrap();
            let Some(there) = there else {
                assert_eq!(found, What::Nothing, "{tile:?}");
                counts[0] += 1;
                continue;
            };
            let quarters = (0..4).filter(|i| there.quarters()[*i]).map(|i| 1 << i).sum();
            let has_cells = there.cells().is_some_and(|cells| cells.is_some());
            assert_eq!(found, What::Some { cells: has_cells, quarters }, "{tile:?}");
            if has_cells {
                there.cells().unwrap().write(1, &mut right);
                assert!(cells == right, "{tile:?}");
            }
            counts[1 + usize::from(!has_cells)] += 1;
        }
        assert!(tiles.kept.len() == PHOTOS_KEPT && counts.iter().all(|count| *count > 30), "{counts:?}, {} kept", tiles.kept.len());
    }

    /// What cannot be read is no end of a flight: what is there of coarser tiles is shown. It is an error of a picture that has to have
    /// all of it, and of a file that is none.
    #[test]
    fn what_cannot_be_read_stays_coarse() {
        let _gpu = e2e::gpu_lock();
        let file = file();
        let mut engine = e2e::engine(640, 400, SdrSrgb);
        engine.set_cover(Some(CoverSize { places: PLACES, at_once: IN_FLIGHT })).unwrap();
        // The coarsest tiles come first in the file: a tenth of it is enough for some.
        let broken = |broken: u64| {
            let disk = Disk { file: file.clone(), broken };
            Covering::out_of(move || Ok(Box::new(disk)), Path::from("a file"))
        };
        let view = view(40.0, 2e5);
        let mut covering = broken(file.len() as u64 / 10).unwrap();
        let frame = e2e::globe_frame(&view, atlas_frame::Features::NONE, 0, SdrSrgb);
        let (mut brought, mut is_first) = (0, true);
        while brought == 0 || covering.is_waiting() {
            let (shown, begun) = (covering.news(), Instant::now());
            covering.bring(&mut engine, &view, false).unwrap();
            // The first picture waits for the coarsest tiles, but not for long.
            let is_known = covering.choice.missing().count() == 0 || covering.choice.missing().any(|tile| tile.level > 0);
            assert!(!core::mem::take(&mut is_first) || is_known || begun.elapsed() >= PATIENCE, "the first picture has nothing of it");
            // (Some go with each picture, and no more.)
            let bytes = engine.render(&frame).unwrap().upload_bytes;
            assert!(bytes <= u64::from(IN_FLIGHT) * Cells::BYTES as u64);
            brought += bytes / Cells::BYTES as u64;
            while covering.is_waiting() && covering.news() == shown {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        // Then nobody has to look any more, and what is there is shown.
        assert!(covering.is_said && engine.cover() && covering.nap() == Duration::MAX);
        assert_eq!(covering.choice.missing().count(), 0);
        let why = broken(file.len() as u64 / 10).unwrap().bring(&mut engine, &view, true).unwrap_err();
        assert!(why.starts_with("a file: the tile") && why.ends_with("a bad place"), "{why}");
        for (wrong, why) in [(vec![0; 10], "a file: "), (b"something else".repeat(100), "a file: ")] {
            let opened = Covering::out_of(move || Ok(Box::new(wrong)), Path::from("a file"));
            assert!(opened.err().is_some_and(|said| said.starts_with(why)));
        }
    }

    /// A window that stands still draws once more when something has come, and not before.
    #[test]
    fn whoever_waits_hears_what_has_come() {
        let file = file();
        let mut covering = Covering::out_of(move || Ok(Box::new(file)), Path::from("a file")).unwrap();
        assert_eq!([(); 3].map(|()| covering.news()), [0; 3], "nobody has asked for anything");
        let job = covering.spare.pop().unwrap();
        covering.reader.0.lock().to_read.push(job);
        covering.reader.0.wake();
        let since = Instant::now();
        while covering.reader.0.lock().back.is_empty() {
            assert!(since.elapsed() < Duration::from_secs(120), "the thread does not answer");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(covering.news() > 0);
    }

    /// A flight ends where there is hardly room for finer ones. When the camera has rested for a moment the window draws once more, with
    /// those. A picture that waits for all of it has them at once.
    #[test]
    fn whoever_rests_gets_all_that_there_is_room_for() {
        let _gpu = e2e::gpu_lock();
        let mut engine = e2e::engine(640, 400, SdrSrgb);
        engine.set_cover(Some(CoverSize { places: PLACES, at_once: IN_FLIGHT })).unwrap();
        for is_all in [false, true] {
            let file = file();
            let mut covering = Covering::out_of(move || Ok(Box::new(file)), Path::from("a file")).unwrap();
            covering.choice = Choice::new(10, LEVELS);
            let mut views = (0..4000).map(|step| view(0.015 * f64::from(step), 1.5e6));
            let last = views.find(|view| {
                covering.choice.look(view);
                covering.choice.may_be_finer()
            });
            let (last, coarser) = (last.expect("no picture has hardly room"), covering.choice.coarser());
            // It is as in flight still, and nobody has to draw.
            covering.moved = Instant::now();
            let shown = covering.news();
            assert!(covering.is_waiting() && covering.nap() <= REST);
            assert!(covering.news() == shown || covering.moved.elapsed() >= REST);
            if !is_all {
                covering.moved = Instant::now().checked_sub(REST).unwrap();
                assert!(covering.news() > shown);
            }
            covering.bring(&mut engine, &last, is_all).unwrap();
            assert!(covering.choice.coarser() < coarser && !covering.choice.may_be_finer());
            // From somewhere else it is another flight.
            let begun = Instant::now();
            covering.moved = begun.checked_sub(REST).unwrap();
            covering.bring(&mut engine, &last, false).unwrap();
            assert!(covering.moved.elapsed() >= REST, "it has not moved");
            covering.bring(&mut engine, &view(-20.0, 1.5e6), false).unwrap();
            assert!(covering.moved.elapsed() <= begun.elapsed(), "nobody has seen that it has moved");
        }
    }

    /// Nobody waits for a thread that is not needed any more, and it ends.
    #[test]
    fn the_thread_ends_with_whoever_needs_it() {
        struct Watched(Vec<u8>, #[allow(dead_code, reason = "it is there for as long as this is")] Arc<()>);
        impl Source for Watched {
            fn size(&self) -> Result<u64, String> {
                self.0.size()
            }
            fn read_at(&self, at: u64, bytes: &mut [u8]) -> Result<usize, String> {
                self.0.read_at(at, bytes)
            }
        }
        let is_there = Arc::new(());
        let watched = Watched(file(), is_there.clone());
        let covering = Covering::out_of(move || Ok(Box::new(watched)), Path::from("a file")).unwrap();
        assert_eq!(Arc::strong_count(&is_there), 2);
        drop(covering);
        let since = Instant::now();
        while Arc::strong_count(&is_there) > 1 {
            assert!(since.elapsed() < Duration::from_secs(20), "the thread goes on");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
