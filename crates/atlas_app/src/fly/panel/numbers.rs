//! What the last pictures of a movement cost, and why it lags if it does. Pictures at rest do not count: nobody waits for
//! them, northern lights are drawn less often then on purpose, and a panel that draws one because a number has changed would
//! have another number then.

use atlas_engine::FRAMES_IN_FLIGHT;
use atlas_frame::panel::Color;
use atlas_measure::FrameStats;
use atlas_sys::Instant;
use core::time::Duration;

/// So many pictures are remembered: those of a second, also on a display that shows 120.
pub const PICTURES: usize = 128;
pub const A_SECOND: Duration = Duration::from_secs(1);
/// A picture that comes so much later than the one before, in times of what the display needs for one, is late.
const LATE: f64 = 1.5;
/// So many are looked at also if they took longer than that: whoever waits for them wants to know.
pub const AT_LEAST: usize = 4;
/// A movement is over when nothing has moved for so long.
pub const OVER_AFTER: Duration = Duration::from_millis(300);
/// A finger that moves says so sixty times a second at least. If it has not for so long, it lies still.
const LIES_STILL: Duration = Duration::from_millis(50);
/// A movement tells something if it has more pictures than two, and lasts so long. A finger that rolls off the glass makes one, too.
const LASTS: Duration = Duration::from_millis(100);

/// A picture, in microseconds.
#[derive(Clone, Copy)]
pub struct Shot {
    at: Option<Instant>,
    /// With it a movement begins.
    is_first: bool,
    /// Nothing had moved since the one before, so that it had to wait for a finger.
    has_waited: bool,
    /// Since the one before, if the finger did not lie still meanwhile: then nobody has waited for a picture.
    every: Option<u32>,
    /// What the GPU worked on one. (It says so two pictures later.)
    pub gpu: Option<u32>,
    cpu: u32,
    pub is_late: bool,
    /// Programs were made for the GPU before it could come.
    programs: u32,
}

const NONE: Shot = Shot { at: None, is_first: false, has_waited: false, every: None, gpu: None, cpu: 0, is_late: false, programs: 0 };

/// Those of the last movement that is long enough to tell something, or of the first one.
pub struct Numbers {
    shots: [Shot; PICTURES],
    /// Where the next one goes.
    next: usize,
    /// The last one's: what it consisted of.
    pub last: FrameStats,
    pub tier: u8,
    /// How much of the picture's width and height the world was drawn with ([`Frame::share`](atlas_frame::Frame::share)).
    pub share: f64,
    pub seen_after: Option<Duration>,
    /// In seconds, how often the display showed one then. (Many are slower while nobody touches them.)
    pub interval: f64,
    /// How many the newest movement has, and when it began.
    so_far: usize,
    began: Option<Instant>,
    is_over: bool,
    /// Nothing has moved since its last picture.
    pauses: bool,
    /// Whether the pictures were of a movement of which the GPU tells next.
    were_moving: [bool; FRAMES_IN_FLIGHT],
}

/// What they come to: usual is what half of them are not above.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sum {
    /// Pictures of the last second of the last movement.
    pub pictures: usize,
    /// How many there would be in a whole one.
    pub rate: f64,
    /// Microseconds: the usual one, and the worst.
    pub gpu: Option<[u32; 2]>,
    pub cpu: [u32; 2],
    pub programs: u32,
    pub late: usize,
    /// So many had to wait for the finger.
    pub waited: usize,
    /// Whether that is enough to say anything of a movement.
    pub tells: bool,
}

fn microseconds(nanoseconds: u64) -> u32 {
    (nanoseconds / 1000).min(u64::from(u32::MAX)) as u32
}

/// The one in the middle, and the largest. They are sorted then.
fn usual_and_worst(values: &mut [u32]) -> Option<[u32; 2]> {
    values.sort_unstable();
    Some([*values.get(values.len().saturating_sub(1) / 2)?, *values.last()?])
}

impl Default for Numbers {
    fn default() -> Self {
        Self::new()
    }
}

impl Numbers {
    pub fn new() -> Self {
        Self {
            shots: [NONE; PICTURES],
            next: 0,
            last: FrameStats::default(),
            tier: 0,
            share: 1.0,
            seen_after: None,
            interval: 0.0,
            so_far: 0,
            began: None,
            is_over: true,
            pauses: false,
            were_moving: [false; FRAMES_IN_FLIGHT],
        }
    }

    /// The one before the next, whichever movement it is of.
    fn before(&self, back: usize) -> &Shot {
        &self.shots[(self.next + PICTURES - back) % PICTURES]
    }

    /// Whether the newest movement is long enough to tell something.
    fn tells(&self) -> bool {
        let lasts = self.before(1).at.zip(self.began).map(|(last, began)| last.saturating_duration_since(began));
        self.so_far > 2 && lasts >= Some(LASTS)
    }

    /// How many of the newest are left out, since they tell nothing, and those of the movement before do.
    fn too_few(&self) -> usize {
        let is_there = self.so_far < PICTURES && self.before(self.so_far + 1).at.is_some();
        if is_there && !self.tells() { self.so_far } else { 0 }
    }

    /// The GPU tells of a picture so many later. Whether what it says now is of a movement.
    fn was_moving(&mut self, moves: bool) -> bool {
        self.were_moving.rotate_left(1);
        core::mem::replace(&mut self.were_moving[FRAMES_IN_FLIGHT - 1], moves)
    }

    /// A picture that is not of a movement.
    pub fn another(&mut self) {
        self.was_moving(false);
    }

    /// One more picture of a movement, `now`, on a display that shows one every so many seconds.
    pub fn picture(&mut self, stats: &FrameStats, (tier, share): (u8, f64), seen_after: Option<Duration>, now: Instant, interval: f64) {
        let is_first = core::mem::take(&mut self.is_over);
        if is_first {
            // (If the last movement tells nothing it is forgotten. Those before it are what is to be said until this one does.)
            let forgotten = if self.tells() { 0 } else { self.so_far.min(PICTURES) };
            for _ in 0..forgotten {
                self.next = (self.next + PICTURES - 1) % PICTURES;
                self.shots[self.next] = NONE;
            }
            (self.so_far, self.began, self.pauses) = (0, Some(now), false);
        }
        let has_waited = core::mem::take(&mut self.pauses);
        let every = self.before(1).at.filter(|_| !is_first).map(|before| now.saturating_duration_since(before));
        let every = every.filter(|every| !has_waited || *every < LIES_STILL);
        let was_moving = self.was_moving(true);
        self.shots[self.next] = Shot {
            at: Some(now),
            is_first,
            has_waited,
            every: every.map(|every| microseconds(every.as_nanos() as u64)),
            // (Pictures at rest are the best that there are, and take longest.)
            gpu: stats.gpu_ns.filter(|_| was_moving).map(microseconds),
            cpu: microseconds(stats.cpu_build_ns + stats.cpu_record_ns),
            is_late: !has_waited && every.is_some_and(|every| every.as_secs_f64() > LATE * interval),
            programs: stats.pipelines_created,
        };
        self.next = (self.next + 1) % PICTURES;
        self.so_far += 1;
        if self.too_few() == 0 {
            (self.last, self.tier, self.share) = (*stats, tier, share);
            (self.seen_after, self.interval) = (seen_after, interval);
        }
    }

    /// Nothing moves, `now`. A finger that lies still for a moment may go on with the same movement. If it does not, that is
    /// over, and the next picture begins another one. Whether that is news.
    pub fn rests(&mut self, now: Instant) -> bool {
        self.pauses = true;
        let was_over = self.is_over;
        self.is_over |= self.before(1).at.is_none_or(|last| now.saturating_duration_since(last) >= OVER_AFTER);
        self.is_over && !was_over
    }

    /// Whether nothing moves any more.
    pub fn are_over(&self) -> bool {
        self.is_over
    }

    /// The last ones, the newest first.
    pub fn newest(&self) -> impl Iterator<Item = &Shot> {
        (1 + self.too_few()..=PICTURES).map(|back| self.before(back)).take_while(|shot| shot.at.is_some())
    }

    /// How long ago the last one was.
    pub fn last_moved(&self) -> Option<Duration> {
        self.newest().next()?.at.map(|at| at.elapsed())
    }

    /// Those of the last second of the last movement.
    fn of_a_second(&self) -> impl Iterator<Item = &Shot> {
        let last = self.newest().next().and_then(|shot| shot.at);
        let (mut goes_on, mut nth) = (true, 0);
        self.newest().take_while(move |shot| {
            let is_near = shot.at.zip(last).is_some_and(|(at, last)| last.saturating_duration_since(at) < A_SECOND);
            nth += 1;
            core::mem::replace(&mut goes_on, !shot.is_first) && (is_near || nth <= AT_LEAST)
        })
    }

    pub fn sum(&self) -> Sum {
        let mut values = [0; PICTURES];
        let mut of = |what: &dyn Fn(&Shot) -> Option<u32>| {
            let mut count = 0;
            for (room, value) in values.iter_mut().zip(self.of_a_second().filter_map(what)) {
                (*room, count) = (value, count + 1);
            }
            usual_and_worst(&mut values[..count])
        };
        let (gpu, cpu) = (of(&|shot| shot.gpu), of(&|shot| Some(shot.cpu)).unwrap_or_default());
        let every = || self.of_a_second().filter_map(|shot| shot.every);
        let (count, time) = every().fold((0, 0u64), |(count, time), every| (count + 1, time + u64::from(every)));
        Sum {
            pictures: self.of_a_second().count(),
            rate: if time > 0 { f64::from(count) * 1.0e6 / time as f64 } else { 0.0 },
            gpu,
            cpu,
            programs: self.of_a_second().map(|shot| shot.programs).sum(),
            late: self.of_a_second().filter(|shot| shot.is_late).count(),
            waited: self.of_a_second().filter(|shot| shot.has_waited).count(),
            tells: self.tells() || self.too_few() > 0,
        }
    }
}

/// In one line why it lags, or that it does not: the first of these that is so, in the order in which it would hide the others.
/// `left`: so many steps down there are still, to a worse quality or to fewer pixels. `fixed`: somebody has fixed the quality.
pub fn why(sum: &Sum, interval: f64, left: u8, fixed: bool) -> (Color, &'static str) {
    let interval = interval * 1.0e6;
    let share = |microseconds: u32| f64::from(microseconds) / interval;
    let gpu = sum.gpu.unwrap_or_default();
    match sum {
        Sum { pictures: 0, .. } => (Color::Dim, "Nothing moved yet: drag the map"),
        _ if !sum.tells => (Color::Dim, "Too short a movement to tell"),
        // (Now and then one is a little late on any display.)
        _ if sum.rate * interval >= 0.93e6 && sum.late * 20 <= sum.pictures => (Color::Good, "As fast as the display"),
        // (Some displays show more pictures in a second than the glass feels movements of a finger.)
        _ if sum.waited * 2 > sum.pictures && sum.late * 20 <= sum.pictures => (Color::Good, "As fast as the finger"),
        Sum { programs: 1.., .. } => (Color::Late, "Slow: the driver made programs"),
        _ if share(gpu[0]) > 0.85 && fixed => (Color::Bad, "Slow: the GPU, at fixed quality"),
        _ if share(gpu[0]) > 0.85 && left == 0 => (Color::Bad, "Slow: the GPU, at least quality"),
        _ if share(gpu[0]) > 0.85 => (Color::Bad, "Slow: too much for the GPU"),
        _ if share(sum.cpu[0]) > 0.5 => (Color::Bad, "Slow: the program, not the GPU"),
        _ if share(gpu[1]) > 1.0 => (Color::Late, "Uneven: the GPU, at times"),
        _ if share(sum.cpu[1]) > 1.0 => (Color::Late, "Uneven: the program, at times"),
        // (Not every GPU says how long it takes.)
        _ if sum.gpu.is_none() => (Color::Late, "Slow: not the program"),
        _ => (Color::Late, "Slow: neither GPU nor program"),
    }
}
