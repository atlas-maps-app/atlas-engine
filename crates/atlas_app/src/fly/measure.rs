//! What pictures cost on the device that this runs on. It is a phone: nobody here can look into it,
//! and whoever has it can send its log (docs/parts/android.md).
//!
//! The program flies by itself over four places, each of them hard in its own way, in every
//! quality, and then without one part after another. All of that twice. First with the display, as
//! people see it: a GPU that has time to spare slows down then, and takes longer for the same
//! picture. The second time nothing waits for the display, which shows what the GPU can do.
//!
//! If the ground has a surface (`--ground`, docs/parts/ground.md) all of it is about that, at one place in front of mountains: as people
//! see it, without it, and with as many triangles as it says.
//!
//! The debug package then draws some of these pictures twice, to see whether they come out the same.

#[cfg(feature = "debug")]
pub mod twice;

use super::{App, PATIENCE, Scene, angle_along};
use crate::{Args, Made, moon_at, say, view_from};
use alloc::string::{String, ToString};
use alloc::{format, vec::Vec};
use atlas_camera::Camera;
use atlas_engine::GpuError;
use atlas_frame::Features;
use atlas_geo::Geodetic;
use atlas_globe::MAX_TIER;
use atlas_globe::look::{Eyes, exposure_for, light_in_view_with};
use atlas_ground::{NUMBERS, WALLS};
use atlas_measure::FrameStats;
use atlas_sys::{Float, Instant};
use atlas_window::Event;
use core::time::Duration;

/// Where it flies, when, and which way it looks: degrees, metres and Unix time.
pub struct Place {
    pub name: &'static str,
    lat: f64,
    lon: f64,
    height: f64,
    heading: f64,
    pitch: f64,
    pub time: f64,
}

/// An afternoon in June, and a night in December.
const DAY: f64 = 1.75e9;
const NIGHT: f64 = 1.7661e9;

pub const PLACES: [Place; 5] = [
    // All of the Earth, as people see it first.
    Place { name: "globe", lat: 20.0, lon: 10.0, height: 1.7e7, heading: 0.0, pitch: -90.0, time: DAY },
    // Straight down on some of everything that there is on the ground, with the most triangles, and with
    // the most names.
    Place { name: "Europe", lat: 52.0, lon: 15.0, height: 4.0e6, heading: 0.0, pitch: -90.0, time: DAY },
    // From an aeroplane: air in every pixel.
    Place { name: "Finland", lat: 60.2, lon: 22.0, height: 2.0e4, heading: 0.0, pitch: -20.0, time: DAY },
    // Northern lights along the edge of the Earth, and stars above it.
    Place { name: "aurora", lat: 60.0, lon: 20.0, height: 4.0e5, heading: 0.0, pitch: -15.0, time: NIGHT },
    // Mount Everest from the south-west, on a morning in October. Only if the ground has a surface, and then nothing else.
    Place { name: "Everest", lat: 27.85, lon: 86.80, height: 6500.0, heading: 34.0, pitch: 2.0, time: 1.792_809_3e9 },
];
pub const MOUNTAINS: &Place = &PLACES[4];

/// What is measured there after what people see. Without the surface air comes out of a table where it can, and once it does not,
/// like in all the others. The least number of triangles is one piece: that is what the pass alone costs. More of them than there are
/// to see are the same ones again, and the most are nearly as many as a frame has room for. "Counted" are those that are drawn once more, to count in each pixel what is behind the ground, as areas
/// on it will be: that is twice as many triangles, and a depth buffer with a count in it.
const ON_THE_GROUND: [(&str, &[Features], Option<usize>, bool); 9] = [
    ("no ground", &[Features::GROUND], None, false),
    ("no air table", &[Features::GROUND, Features::AIR_TABLE], None, false),
    ("2k triangles", &[], Some(1), false),
    ("100k triangles", &[], Some(49), false),
    ("1M triangles", &[], Some(489), false),
    ("2M triangles", &[], Some(977), false),
    ("2k counted", &[], Some(1), true),
    ("100k counted", &[], Some(49), true),
    ("1M counted", &[], Some(489), true),
];

/// What is left out, and at which of these places, to see what it costs there. (Without their image every pixel works northern lights
/// out. PowerVR's GPUs draw noise then, which is why they have the image from everywhere. It is drawn there as well, on purpose: to be measured.)
const WITHOUT: [(usize, &str, &[Features]); 8] = [
    (1, "no names", &[Features::NAMES]),
    (1, "no lines", &[Features::RIVERS, Features::BORDERS]),
    (1, "no land", &[Features::LAND]),
    (1, "no relief", &[Features::RELIEF]),
    (2, "no air", &[Features::ATMOSPHERE]),
    (3, "no aurora", &[Features::AURORA]),
    (3, "no lights image", &[Features::AURORA_IMAGE]),
    (3, "no stars", &[Features::STARS]),
];

/// How much smaller the world is drawn as well, and enlarged (docs/parts/pace.md). Beside the line with all pixels these say what every
/// pixel costs, and what a picture costs without any.
const SMALLER: [(&str, f32); 3] = [("world at 0.9", 0.9), ("world at 0.7", 0.7), ("world at 0.5", 0.5)];

/// Seconds at a place that do not count, in which programs are made and the GPU finds its pace, and
/// those that do. If somebody has said how many pictures should count (`--frames`), there is no
/// need for either.
const GETS_READY: f64 = 0.3;
const COUNTS: f64 = 0.9;
/// So many pictures do not count in any case: the time that the GPU took comes two pictures late.
const FIRST: u32 = 3;
/// After so long a line ends with what there is, however slow the GPU is. (With `--frames`: so long after its
/// last picture.)
const AT_MOST: Duration = Duration::from_secs(10);
/// Seconds that a picture may take. If most take longer the better ones of that place are not drawn at all. A
/// driver may take a GPU that works on one for two seconds for one that hangs.
const TOO_LONG: f64 = 0.5;

impl Place {
    /// The camera after so many seconds. It is on its way to the east, and turns. So no picture is
    /// like the one before: some GPUs do not write again what has not changed, and seem faster than
    /// they are in flight.
    pub fn camera(&self, seconds: f64, fov_y: f64) -> Camera {
        let place = Geodetic::from_degrees(self.lat, self.lon + 1.0e-6 * self.height * seconds, self.height);
        Camera::from_geodetic(place, (self.heading + 10.0 * seconds).to_radians(), self.pitch.to_radians(), 0.0, fov_y)
    }

    /// The first of them, but so far past it to the left and down, in radians.
    #[cfg(feature = "debug")]
    pub fn past(&self, [left, down]: [f64; 2], fov_y: f64) -> Camera {
        let place = Geodetic::from_degrees(self.lat, self.lon, self.height);
        Camera::from_geodetic(place, self.heading.to_radians() - left, self.pitch.to_radians() - down, 0.0, fov_y)
    }
}

/// A line of the log.
struct Case {
    place: &'static Place,
    what: &'static str,
    tier: u8,
    parts: Features,
    /// So many pieces of the ground's surface, or as many as there are to see.
    pieces: Option<usize>,
    /// Whether it is also counted what is behind them.
    counts: bool,
    /// At how much of its width and height the world is drawn ([`Frame::scale`](atlas_frame::Frame::scale)).
    scale: f32,
}

/// All that is measured, in its order. `parts` are on. With `--tier` it is that tier alone. Nothing is counted if the GPU cannot.
fn cases(args: &Args, mut parts: Features, can_count: bool) -> Vec<Case> {
    if !parts.contains(Features::LAND) {
        // The lines are on the land.
        parts = parts.without(Features::RIVERS).without(Features::BORDERS);
    }
    if !parts.contains(Features::AURORA) {
        parts = parts.without(Features::AURORA_IMAGE);
    }
    let best = if args.tier_given { args.tier.min(MAX_TIER) } else { MAX_TIER };
    let tiers = if args.tier_given { best..=best } else { 0..=best };
    let scale = args.scale.unwrap_or(1.0);
    let as_seen = |place| tiers.clone().map(move |tier| Case { place, what: "", tier, parts, pieces: None, counts: false, scale });
    // (Not if somebody has said how large it is.)
    let smaller = |place| {
        let these = SMALLER.iter().filter(|_| args.scale.is_none());
        these.map(move |(what, scale)| Case { place, what, tier: best, parts, pieces: None, counts: false, scale: *scale })
    };
    if parts.contains(Features::GROUND) {
        let others = ON_THE_GROUND.iter().filter(|(.., counts)| can_count || !counts).map(|(what, missing, pieces, counts)| {
            let parts = missing.iter().fold(parts, |parts, part| parts.without(*part));
            Case { place: MOUNTAINS, what, tier: best, parts, pieces: *pieces, counts: *counts, scale }
        });
        let again = Case { place: MOUNTAINS, what: "again", tier: best, parts, pieces: None, counts: false, scale };
        return as_seen(MOUNTAINS).chain(others).chain(smaller(MOUNTAINS)).chain([again]).collect();
    }
    // Where the air comes out of a table all tiers are one program at these places, and a line for each would be the same one four times. The
    // first place has them all the same: what they differ by is chance. At the others smaller worlds are in the place of three of them, for all
    // lines together have to be over within a minute.
    let has_table = parts.contains(Features::ATMOSPHERE.with(Features::AIR_TABLE));
    let everywhere = PLACES[..4].iter().enumerate().flat_map(|(n, place)| {
        let is_one = n > 0 && has_table && args.scale.is_none();
        let (all, one) = (as_seen(place).filter(move |case| !is_one || case.tier == best), smaller(place).filter(move |_| is_one));
        all.chain(one)
    });
    let without = WITHOUT.iter().map(|(place, what, missing)| {
        let parts = missing.iter().fold(parts, |parts, part| parts.without(*part));
        Case { place: &PLACES[*place], what, tier: best, parts, pieces: None, counts: false, scale }
    });
    // (What is not there cannot be left out.)
    let mut cases: Vec<Case> = everywhere.chain(without.filter(|case| case.parts != parts)).collect();
    // The first one once more: a phone that gets warm gets slower.
    cases.push(Case { place: &PLACES[0], what: "again", tier: best, parts, pieces: None, counts: false, scale });
    cases
}

/// What the pictures that count took, in nanoseconds.
#[derive(Default)]
struct Costs {
    /// On the GPU. Nothing, if it does not say.
    gpu: Vec<u64>,
    build: Vec<u64>,
    record: Vec<u64>,
    /// From one to the next.
    every: Vec<u64>,
    /// All of them, one after the other, in seconds.
    together: f64,
    /// This is about the others as well.
    made: Made,
}

/// The value that such a part of them is not above, in milliseconds.
fn up_to(part: f64, values: &mut [u64]) -> String {
    nanoseconds_up_to(part, values).map_or("-".into(), |ns| format!("{:.2}", ns as f64 * 1.0e-6))
}

fn nanoseconds_up_to(part: f64, values: &mut [u64]) -> Option<u64> {
    values.sort_unstable();
    let at = Float::ceil(part * values.len() as f64) as usize;
    values.get(at.max(1) - 1).copied()
}

const HEAD: &str = "                      tier   every     GPU 9 in 10   build  record  programs made in longest";

impl Costs {
    /// One more picture, and how long all that count have taken with it.
    fn count(&mut self, stats: &FrameStats, together: Duration) {
        self.gpu.extend(stats.gpu_ns);
        self.build.push(stats.cpu_build_ns);
        self.record.push(stats.cpu_record_ns);
        let together = together.as_secs_f64();
        self.every.push(((together - self.together) * 1.0e9) as u64);
        self.together = together;
    }

    fn line(&mut self, case: &Case) -> String {
        let name = format!("{} {}", case.place.name, case.what);
        let every = format!("{:.2}", 1000.0 * self.together / self.build.len() as f64);
        let (gpu, most) = (up_to(0.5, &mut self.gpu), up_to(0.9, &mut self.gpu));
        let (build, record) = (up_to(0.5, &mut self.build), up_to(0.5, &mut self.record));
        let Made { programs, .. } = self.made;
        let [time, longest] = [self.made.time, self.made.longest].map(|ns| ns as f64 * 1.0e-6);
        // (Where a number is longer than there is room for, it still does not run into the next one.)
        let of_pictures = format!("{name:<22}{:>4} {every:>7} {gpu:>7} {most:>7} {build:>7} {record:>7}", case.tier + 1);
        format!("{of_pictures} {programs:>9} {time:>7.0} {longest:>7.0}")
    }
}

/// Measures all of it, and writes down what came of it.
pub fn everything(app: &mut App) -> Result<(), String> {
    app.window.keep_screen_on();
    app.engine.set_gpu_timing(true).map_err(|e| e.to_string())?;
    // (The engine has all of light and shadow already. What they were made of can go.)
    app.feed(Duration::MAX)?;
    let can_count = app.features.contains(Features::GROUND) && can_count(app)?;
    let (begin, cases) = (Instant::now(), cases(app.args, app.features, can_count));
    say(format_args!("measures how many milliseconds a picture takes, in twice {} lines, and ends by itself", cases.len()));
    if let Some(scale) = app.args.scale.filter(|scale| *scale < 1.0) {
        let scale = scale.min(atlas_frame::scale::LARGEST); // (none between that and the whole is drawn)
        say(format_args!("the world is drawn at {scale} of the picture's width and height, and enlarged"));
    }
    // Of each place, as well as it is measured: as far as pictures do not take too long.
    let mut best = [MAX_TIER; PLACES.len()];
    for vsync in [true, false] {
        let waits = app.engine.set_vsync(vsync).map_err(|e| e.to_string())?;
        if waits != vsync {
            say(format_args!("pictures always wait for this display"));
            break;
        }
        if vsync {
            say(format_args!("with the display, {:.0} Hz:\n{HEAD}", app.window.refresh_rate()));
        } else {
            say(format_args!("without waiting for the display:\n{HEAD}"));
        }
        for case in &cases {
            let place = PLACES.iter().position(|place| place.name == case.place.name).unwrap_or_default();
            if case.tier > best[place] && case.what.is_empty() {
                let (name, tier, slow) = (case.place.name, case.tier + 1, best[place] + 1);
                say(format_args!("left out: {name} in tier {tier}, for in tier {slow} a picture takes more than {TOO_LONG} s"));
                continue;
            }
            // (What a part costs is measured with the best pictures that are left.)
            let case = &Case { tier: case.tier.min(best[place]), ..*case };
            // (Where the world cannot be enlarged it would be measured as large as ever, by a name that says something else. The first of these
            // lines finds that out.)
            let is_whole = |app: &App| case.scale < 1.0 && !app.enlarges && app.args.scale.is_none();
            let costs = if is_whole(app) { Some(Costs::default()) } else { fly_over(app, case)? };
            let Some(mut costs) = costs else { return Ok(()) };
            if is_whole(app) {
                say(format_args!("left out: {} {}, for the world is not enlarged here", case.place.name, case.what));
                continue;
            }
            if costs.build.is_empty() {
                return Err(format!("no picture of {} in {} seconds", case.place.name, AT_MOST.as_secs()));
            }
            say(format_args!("{}", costs.line(case)));
            if vsync && case.what.is_empty() && case.parts.contains(Features::GROUND) {
                let pieces = app.frame.pieces();
                let numbers: usize = pieces.iter().map(|piece| NUMBERS + if piece.has_walls { WALLS } else { 0 }).sum();
                say(format_args!("(at its end with {} pieces of the ground, which are {} triangles)", pieces.len(), numbers / 3));
            }
            // (Half of them, for something else may hold up any one.)
            let usual = nanoseconds_up_to(0.5, &mut costs.every).unwrap_or(0);
            if usual as f64 * 1.0e-9 > TOO_LONG {
                best[place] = case.tier;
            }
        }
    }
    let there = app.engine.gpu_stats();
    let (bytes, seconds) = (there.live_bytes, begin.elapsed().as_secs_f64());
    say(format_args!("measured everything in {seconds:.0} seconds; the GPU has {bytes} bytes for it, without the images of the window"));
    #[cfg(feature = "debug")]
    twice::look(app, cases[0].parts, best)?;
    Ok(())
}

/// Whether the GPU has a depth buffer with a count in it. The log says so, for nobody knows it of a phone before.
fn can_count(app: &mut App) -> Result<bool, String> {
    let made = app.engine.count_behind_ground(true);
    let can = !matches!(made, Err(GpuError::UnsupportedFormat(_)));
    if can {
        made.and_then(|()| app.engine.count_behind_ground(false)).map_err(|e| e.to_string())?;
    }
    say(format_args!("depth with a count in it (D32_SFLOAT_S8_UINT): {}", if can { "there is one" } else { "there is none" }));
    Ok(can)
}

/// Flies over one place. Nothing: somebody has ended the program.
fn fly_over(app: &mut App, case: &Case) -> Result<Option<Costs>, String> {
    // If somebody has said how many pictures should count they are always the same ones, a sixtieth
    // of a second apart.
    let counted = app.args.frames > 1;
    let (gets_ready, takes) = if counted { (0.0, 0.0) } else { (GETS_READY, COUNTS) };
    if case.parts.contains(Features::GROUND) {
        app.engine.count_behind_ground(case.counts).map_err(|e| e.to_string())?;
    }
    let (mut costs, mut last) = (Costs::default(), Instant::now());
    // How long this takes already. (If all of the program stands still for a while, that does not count.)
    let (mut takes_already, mut round) = (Duration::ZERO, Instant::now());
    // If something becomes of the window meanwhile, it begins anew. (Programs that were made for the
    // GPU until then stay, also if their picture was never seen.)
    'anew: loop {
        costs = Costs { made: costs.made, ..Costs::default() };
        let (begin, size) = (Instant::now(), app.engine.size());
        let (mut pictures, mut counts) = (0, None);
        loop {
            let mut quit = false;
            app.window.poll(|event| quit |= event == Event::CloseRequested);
            if quit {
                // (Whoever goes on after a measurement would never hear of it: nobody says so twice.)
                app.quit = true;
                return Ok(None);
            }
            if !app.follow_window()? {
                app.window.wait(Duration::from_millis(250));
                last = Instant::now();
                (takes_already, round) = (Duration::ZERO, last);
                continue 'anew;
            }
            let now = Instant::now();
            takes_already += now.saturating_duration_since(round).min(PATIENCE);
            round = now;
            if takes_already >= AT_MOST {
                return Ok(Some(costs));
            }
            if app.engine.size() != size {
                continue 'anew;
            }
            // Whatever picture the system waits for, it is this one.
            app.window.wants_picture();
            let seconds = if counted { f64::from(pictures) / 60.0 } else { begin.elapsed().as_secs_f64() };
            let scene = scene(app, case, seconds);
            // (In flight nobody would wait for what is missing of the land. But a coarser one would cost less.)
            let stats = app.draw(&scene, true)?;
            if stats.presents == 0 {
                // (Nobody saw it: the one before is still there. But programs may have been made for it.)
                costs.made.count(&stats, Duration::ZERO);
                continue 'anew;
            }
            app.window.picture_shown();
            pictures += 1;
            if counted {
                takes_already = Duration::ZERO;
            }
            let now = Instant::now();
            costs.made.count(&stats, now.saturating_duration_since(last));
            last = now;
            match counts {
                None if pictures >= FIRST && begin.elapsed().as_secs_f64() >= gets_ready => counts = Some(now),
                None => {}
                Some(since) => {
                    costs.count(&stats, now.saturating_duration_since(since));
                    if costs.build.len() >= app.args.frames as usize && costs.together >= takes {
                        return Ok(Some(costs));
                    }
                }
            }
        }
    }
}

/// The picture after so many seconds, seen by eyes that are used to its light.
fn scene(app: &mut App, case: &Case, seconds: f64) -> Scene {
    let (place, size) = (case.place, app.engine.size());
    app.camera = place.camera(seconds, angle_along(app.args, size));
    (app.time, app.sky, app.features) = (place.time, place.time + seconds, case.parts);
    if let Some(given) = &mut app.ground {
        given.ground.measure(case.pieces);
    }
    let view = view_from(app.camera, size, 1.0, app.time, 1.0);
    let light = light_in_view_with(&view, app.features, moon_at(app.features, app.time));
    app.eyes = Eyes::used_to(exposure_for(light));
    let seen = app.look_around(0.0);
    Scene { scale: if app.enlarges { case.scale } else { 1.0 }, ..app.scene(case.tier, seen, true) }
}

#[cfg(test)]
mod tests {
    use super::{Case, Costs, HEAD, PLACES, cases, up_to};
    use crate::{Made, parse_args};
    use atlas_frame::Features;
    use atlas_measure::FrameStats;
    use std::time::Duration;

    /// Ten pictures whose times are known, and what can be worked out of them by hand. Each number is
    /// under its word, and both end at the same place.
    #[test]
    fn a_line_says_what_the_words_above_it_say() {
        let mut costs = Costs::default();
        for (n, k) in (1..).zip([7, 3, 10, 6, 2, 9, 5, 1, 8, 4]) {
            let (gpu_ns, cpu_build_ns, cpu_record_ns) = (Some(2_000_000 * k), 300_000 * k, 40_000 * k);
            costs.count(&FrameStats { gpu_ns, cpu_build_ns, cpu_record_ns, ..FrameStats::default() }, Duration::from_micros(16_670 * n));
        }
        costs.made = Made { programs: 23, time: 1_234_000_000, longest: 456_000_000 };
        let line =
            costs.line(&Case { place: &PLACES[2], what: "no air", tier: 3, parts: Features::ALL, pieces: None, counts: false, scale: 1.0 });
        assert_eq!(line.split_at(22).0.trim_end(), "Finland no air");
        let mut from = 22;
        for (word, number) in [
            ("tier", "4"),
            ("every", "16.67"),
            ("GPU", "10.00"),
            ("9 in 10", "18.00"),
            ("build", "1.50"),
            ("record", "0.20"),
            ("programs", "23"),
            ("made in", "1234"),
            ("longest", "456"),
        ] {
            let to = HEAD.find(word).expect(word) + word.len();
            assert_eq!(line[from..to].trim_start(), number, "{word}:\n{HEAD}\n{line}");
            from = to;
        }
        assert_eq!((from, from), (HEAD.len(), line.len()));
    }

    /// Smaller worlds are in the place of tiers that are one program. If somebody has said how large the world is, all lines have that size,
    /// and each tier has its line: also if it is said that it is as large as the picture.
    #[test]
    fn a_size_that_somebody_gives_is_that_of_all_lines() {
        let everything =
            [Features::AIR_TABLE, Features::LAND, Features::RIVERS, Features::BORDERS, Features::NAMES, Features::RELIEF, Features::STARS]
                .into_iter()
                .fold(Features::ALL.with(Features::AURORA), Features::with);
        let lines = |options: &[&str]| {
            let args = parse_args(options.iter().map(|option| (*option).into()), false).expect("options");
            let cases = cases(&args, everything, false);
            (cases.iter().map(|case| case.scale).collect::<Vec<_>>(), cases.iter().filter(|case| case.tier < 3).count(), cases.len())
        };
        let (scales, lower, all) = lines(&["--measure"]);
        assert_eq!((scales.iter().filter(|scale| **scale < 1.0).count(), lower, all), (9, 3, 24));
        for (option, scale) in [("1", 1.0), ("0.6", 0.6)] {
            assert_eq!(lines(&["--measure", "--scale", option]), (vec![scale; 24], 12, 24), "--scale {option}");
        }
    }

    /// The value in the middle, and the one that nine of ten are not above.
    #[test]
    fn what_most_of_them_are_not_above() {
        let mut ten = [7, 1, 9, 3, 10, 5, 2, 8, 4, 6].map(|ms| ms * 1_000_000);
        assert_eq!([0.5, 0.9].map(|part| up_to(part, &mut ten)), ["5.00", "9.00"]);
        let mut three = [30_000_000, 10_000_000, 20_004_999];
        assert_eq!([0.5, 0.9].map(|part| up_to(part, &mut three)), ["20.00", "30.00"]);
        assert_eq!([0.5, 0.9].map(|part| up_to(part, &mut [1_000])), ["0.00"; 2]);
        assert_eq!(up_to(0.5, &mut []), "-");
    }
}
