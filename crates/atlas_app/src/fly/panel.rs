//! The debug package's panel over the picture (docs/parts/panel.md): why it lags, a switch for every part, the log, and what
//! can be done about all that with a finger. Nothing for everybody has any of this file: it is there with the feature `debug`
//! alone, and on phones.
//!
//! Closed it is a button in a corner. Open it is over one half of the picture, and the other half goes on being a map: a
//! finger belongs to where it went down until it leaves.
//!
//! It is written anew twice a second at the most, and drawn with the pictures that come anyway. At rest there is a
//! picture for it only if one of its characters has changed. What it says of pictures is therefore about those of a movement.

pub mod failed;
pub mod numbers;
pub mod paper;

pub use super::measure::PLACES;
use super::measure::{self, MOUNTAINS};
use super::{App, Scene, looks_the_same, toggle};
use crate::ground::{self, Given};
use crate::{complain, harmless, now, say};
use alloc::string::{String, ToString};
use alloc::{format, vec::Vec};
use atlas_camera::Camera;
use atlas_frame::panel::{CELL, Color, Look as Letters, MAX_CELLS, Panel as Grid, glyph};
use atlas_frame::{Features, Frame};
use atlas_globe::MAX_TIER;
use atlas_measure::FrameStats;
use atlas_sys::{Float, Instant};
use atlas_window::debug::{self, Export};
use atlas_window::{Key, Phase};
use core::fmt::Write as _;
use core::time::Duration;
use numbers::{Numbers, OVER_AFTER, Sum, why};
use paper::{Buttons, INDENT, LEFT, Line, Paper, Place, on, plain, rows_of};

/// It is written anew after so long, if nobody touches it.
const EVERY: Duration = Duration::from_millis(500);
/// A finger that moves so far on a page, in points, moves the page, and presses nothing any more.
const MOVES: f64 = 10.0;
/// More fingers than people have.
const FINGERS: usize = 12;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Now,
    Parts,
    Log,
    Do,
}

/// What a button does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Open,
    Close,
    Page(Page),
    /// The same as this key.
    Key(Key),
    /// The ground's surface, and the table that air comes out of. (No key does that.)
    Surface,
    Table,
    Mark,
    Measure,
    Export(Export),
    /// One of [`PLACES`].
    Go(usize),
    Home,
    Crash,
}

/// What takes long.
#[derive(Clone, Copy, PartialEq)]
enum Long {
    Measure,
    Export(Export),
}

/// The switches of the page about parts, in rows of four where there is room for that: what it says on each, what it does,
/// and which part that is.
pub const SWITCHES: [(&str, What, Features); 18] = [
    ("land", What::Key(Key::C), Features::LAND),
    ("lakes", What::Key(Key::K), Features::LAKES),
    ("ice", What::Key(Key::I), Features::ICE),
    ("relief", What::Key(Key::J), Features::RELIEF),
    ("rivers", What::Key(Key::V), Features::RIVERS),
    ("borders", What::Key(Key::B), Features::BORDERS),
    ("roads", What::Key(Key::Y), Features::ROADS),
    ("houses", What::Key(Key::Z), Features::BUILDINGS),
    ("names", What::Key(Key::P), Features::NAMES),
    ("grid", What::Key(Key::G), Features::GRATICULE),
    ("surface", What::Surface, Features::GROUND),
    ("aurora", What::Key(Key::N), Features::AURORA),
    ("air", What::Key(Key::T), Features::ATMOSPHERE),
    ("fast air", What::Table, Features::AIR_TABLE),
    ("sun", What::Key(Key::U), Features::SUN),
    ("Moon", What::Key(Key::M), Features::MOON),
    ("planets", What::Key(Key::O), Features::PLANETS),
    ("stars", What::Key(Key::H), Features::STARS),
];
const QUALITIES: [(&str, Key); 5] = [("auto", Key::Digit0), ("1", Key::Digit1), ("2", Key::Digit2), ("3", Key::Digit3), ("4", Key::Digit4)];
pub const PAGES: [(&str, Page); 4] = [("NOW", Page::Now), ("PARTS", Page::Parts), ("LOG", Page::Log), ("DO", Page::Do)];

/// A finger that presses, or moves the page.
#[derive(Clone, Copy)]
struct Held {
    id: u32,
    /// Where it went down, and where it was last: down the picture, in pixels.
    from: f64,
    last: f64,
    moves: bool,
    does: Option<What>,
}

pub struct Panel {
    pub page: Page,
    pub is_open: bool,
    /// Where it is, once it was written.
    pub place: Option<Place>,
    /// What is drawn, and what is written until it is clear whether that is anything else.
    pub drawn: [u32; MAX_CELLS],
    next: [u32; MAX_CELLS],
    /// Changes with what is drawn.
    changes: u64,
    pub buttons: Buttons<What>,
    /// Something was touched since it was written.
    is_old: bool,
    written: Option<Instant>,
    /// Fingers that went down on it, wherever they are now, and the first of them.
    fingers: [Option<u32>; FINGERS],
    held: Option<Held>,
    /// By how many rows each page is moved up; the log, down.
    pub moved: [u32; 4],
    /// How far a page can be moved.
    pub farthest: u32,
    /// The newest line that the page with the log has shown.
    line: u64,
    pub numbers: Numbers,
    /// How well the picture is drawn that is on show, which at rest is another one than those of a movement.
    on_show: u8,
    /// What came of the last thing that was done, and in which colour: another one if it is not what somebody wanted.
    said: (Color, Line),
    /// These parts could not be had.
    refused: Features,
    marks: u32,
    /// By how many seconds a place has moved the time, to show itself in its light, and whether it has brought the surface along. That
    /// is no wish for later: it goes with whoever goes on or home, and is not kept for a restart.
    lent: f64,
    lent_surface: bool,
    /// The button for that was tapped once.
    may_crash: bool,
    /// What takes long is done when people have seen that it begins: with the picture after so many.
    wants: Option<(Long, u64)>,
}

impl Default for Panel {
    fn default() -> Self {
        Self::new()
    }
}

impl Panel {
    pub fn new() -> Self {
        Self {
            page: Page::Now,
            is_open: false,
            place: None,
            drawn: [0; MAX_CELLS],
            next: [0; MAX_CELLS],
            changes: 0,
            buttons: Buttons::NONE,
            is_old: true,
            written: None,
            fingers: [None; FINGERS],
            held: None,
            moved: [0; 4],
            farthest: 0,
            line: 0,
            numbers: Numbers::new(),
            on_show: MAX_TIER,
            said: (Color::Title, Line::EMPTY),
            refused: Features::NONE,
            marks: 0,
            lent: 0.0,
            lent_surface: false,
            may_crash: false,
            wants: None,
        }
    }

    /// Which one of all that it has looked like so far is to be drawn.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Puts it into a frame.
    pub fn put(&self, frame: &mut Frame) {
        let Some(place) = self.place else { return };
        let Grid { at, columns, rows, scale, cells } = &mut frame.panel;
        (*at, *columns, *rows, *scale) = (place.at, place.columns, place.rows, place.scale);
        let count = (place.columns * place.rows) as usize;
        cells[..count].copy_from_slice(&self.drawn[..count]);
    }

    /// Nothing of it is drawn, until it is written again.
    fn vanish(&mut self) {
        (self.place, self.is_old) = (None, true);
        self.changes += 1;
        self.let_go();
    }

    /// The system took the fingers for something else.
    pub fn let_go(&mut self) {
        (self.fingers, self.held, self.is_old) = ([None; FINGERS], None, true);
    }

    /// The seconds of the time that are only there for the place where somebody has gone to look.
    pub fn lent(&self) -> f64 {
        self.lent
    }

    /// How long nobody has to look whether something on it has changed.
    pub fn nap(&self) -> f64 {
        let soon = if self.is_open { EVERY.as_secs_f64() } else { f64::MAX };
        // (It says when a movement is over, open or closed.)
        if self.numbers.are_over() { soon } else { soon.min(OVER_AFTER.as_secs_f64()) }
    }

    fn page_moved(&mut self) -> &mut u32 {
        &mut self.moved[self.page as usize]
    }

    /// One of its own fingers does something.
    fn finger(&mut self, id: u32, phase: Phase, (x, y): (f64, f64), density: f64) -> Option<What> {
        let does = self.place.and_then(|place| place.cell((x, y))).and_then(|cell| self.buttons.at(cell));
        if phase == Phase::Down {
            // (Another one beside the first has nothing to do.)
            if self.held.is_none_or(|held| held.id == id) {
                self.held = Some(Held { id, from: y, last: y, moves: false, does });
                self.is_old = true;
            }
            return None;
        }
        let mut held = self.held.filter(|held| held.id == id)?;
        if !held.moves && (y - held.from).abs() > MOVES * density && self.farthest > 0 {
            (held.moves, held.does, held.last, self.is_old) = (true, None, held.from, true);
        }
        if held.moves {
            let row = f64::from(CELL[1] * self.place.map_or(1, |place| place.scale));
            let rows = ((held.last - y) / row) as i32;
            if rows != 0 {
                held.last -= f64::from(rows) * row;
                // (The log is moved from its end.)
                let rows = i64::from(if self.page == Page::Log { -rows } else { rows });
                let farthest = i64::from(self.farthest);
                let moved = self.page_moved();
                *moved = (i64::from(*moved) + rows).clamp(0, farthest) as u32;
                self.is_old = true;
            }
        }
        self.held = Some(held);
        match phase {
            Phase::Up => {
                (self.held, self.is_old) = (None, true);
                held.does.filter(|pressed| does == Some(*pressed))
            }
            Phase::Cancelled => {
                (self.held, self.is_old) = (None, true);
                None
            }
            Phase::Down | Phase::Moved => None,
        }
    }

    fn says(&mut self, what: core::fmt::Arguments<'_>) {
        (self.said, self.is_old) = ((Color::Title, Line::of(what)), true);
    }

    /// The same of what could not be done.
    fn regrets(&mut self, what: core::fmt::Arguments<'_>) {
        (self.said, self.is_old) = ((Color::Late, Line::of(what)), true);
    }
}

/// A finger did something at this place of the picture, in points. Whether that is the panel's.
pub(super) fn takes(app: &mut App, id: u32, phase: Phase, (x, y): (f64, f64)) -> bool {
    let (size, points) = (app.engine.size(), app.size_in_points());
    if points.0 <= 0.0 || points.1 <= 0.0 {
        return false;
    }
    let at = (x * f64::from(size.0) / points.0, y * f64::from(size.1) / points.1);
    let panel = &mut app.panel;
    let known = panel.fingers.iter().position(|finger| *finger == Some(id));
    let known = match phase {
        // (Its number may be that of one whose end nobody has heard of.)
        Phase::Down => {
            if let Some(known) = known {
                panel.fingers[known] = None;
            }
            let is_on_it = panel.place.is_some_and(|place| place.cell(at).is_some());
            let room = panel.fingers.iter().position(Option::is_none).filter(|_| is_on_it);
            if let Some(room) = room {
                panel.fingers[room] = Some(id);
            }
            room
        }
        _ => known,
    };
    let Some(known) = known else { return false };
    if matches!(phase, Phase::Up | Phase::Cancelled) {
        panel.fingers[known] = None;
    }
    if let Some(what) = panel.finger(id, phase, at, f64::from(size.0) / points.0) {
        act(app, what);
    }
    true
}

/// Does what a button is for.
fn act(app: &mut App, what: What) {
    let panel = &mut app.panel;
    let may_crash = core::mem::take(&mut panel.may_crash);
    (panel.said, panel.is_old) = ((Color::Title, Line::EMPTY), true);
    match what {
        What::Open => panel.is_open = true,
        What::Close => panel.is_open = false,
        What::Page(page) => {
            // (Whoever is there already wants to see its beginning, or the newest line.)
            panel.page = page;
            *panel.page_moved() = 0;
        }
        What::Key(key) => switch(app, key),
        What::Surface => {
            app.panel.lent_surface = false;
            let is_on = !app.features.contains(Features::GROUND);
            match surface(app, is_on) {
                Ok(()) if is_on => app.panel.says(format_args!("Nothing lies on it yet: no land, no lines, no houses.")),
                Ok(()) => (),
                Err(why) => app.panel.regrets(format_args!("surface: {why}")),
            }
        }
        What::Table if !app.has_table => panel.regrets(format_args!("fast air: the GPU could not make its table")),
        What::Table => {
            app.features = toggle(app.features, Features::AIR_TABLE);
            app.wanted = with(app.wanted, Features::AIR_TABLE, app.features.contains(Features::AIR_TABLE));
        }
        What::Mark => mark(app),
        What::Measure => {
            panel.says(format_args!("It flies by itself now, for some minutes."));
            panel.wants = Some((Long::Measure, app.drawn));
            panel.changes += 1; // for it waits for a picture, though all of that may be out of sight
        }
        What::Export(how) => {
            panel.says(format_args!("{}", if how == Export::Save { "Saving the log ..." } else { "Getting the log ready ..." }));
            panel.wants = Some((Long::Export(how), app.drawn));
            panel.changes += 1;
        }
        What::Go(place) => {
            let Some(place) = PLACES.get(place) else { return };
            leaves(app);
            app.camera = place.camera(0.0, app.camera.fov_y);
            let moved = place.time - clock(app);
            (app.panel.lent, app.moved) = (moved - app.moved, moved);
            // (Who goes to the mountains wants to see them, and no smooth globe.)
            if place.name != MOUNTAINS.name || app.features.contains(Features::GROUND) {
                app.panel.says(format_args!("There: {}, at its time of day.", place.name));
                return;
            }
            match surface(app, true) {
                Ok(()) => app.panel.says(format_args!("There: {}, at its time of day. The surface is on for it.", place.name)),
                Err(why) => app.panel.regrets(format_args!("There: {}, but no surface: {why}", place.name)),
            }
            app.panel.lent_surface = app.features.contains(Features::GROUND);
        }
        What::Home => {
            panel.says(format_args!("Back at the start, at the present time."));
            leaves(app);
            app.moved = 0.0;
            app.command(Key::Home);
        }
        What::Crash if !may_crash => {
            panel.may_crash = true;
            panel.regrets(format_args!("Tap it again, and the program crashes. The next start says so in the log."));
        }
        What::Crash => {
            say(format_args!("crashes on purpose now"));
            debug::crash();
        }
    }
}

/// The time without what keys and places have moved it by.
fn clock(app: &App) -> f64 {
    app.args.time.unwrap_or_else(|| now() + app.leapt)
}

/// Whoever goes on from a place leaves there what it has lent, and no finger holds the globe any more.
fn leaves(app: &mut App) {
    app.hands = Default::default();
    app.moved -= core::mem::take(&mut app.panel.lent);
    if core::mem::take(&mut app.panel.lent_surface) {
        // (If it stays, the log says why, and so does its switch.)
        let _ = surface(app, false);
    }
}

fn with(features: Features, part: Features, is_on: bool) -> Features {
    if is_on { features.with(part) } else { features.without(part) }
}

/// Switches the surface of the ground on or off, as others go with their keys: on, its file is read as at a start with `--ground`,
/// and off, nothing of it is left. An engine has a land or a surface: so the land goes for it, and comes back behind it.
///
/// What people want of the land does not change with that, and it is what a restart begins with: a surface that was switched on
/// here is not there then.
fn surface(app: &mut App, is_on: bool) -> Result<(), String> {
    let part = Features::GROUND;
    let done = if is_on {
        let given = app.drop_land().and_then(|()| ground::give(app.args, part, &mut app.engine));
        given.map(|given| {
            app.ground = given;
            Given::carry(app.ground.as_ref(), app.names.as_mut());
        })
    } else {
        app.wanted = app.wanted.without(part);
        if app.args.features.contains(part) {
            // It was there from the start, for which the land was left out. Nobody has said that they want none.
            app.wanted = app.wanted.with(Features::LAND);
        }
        app.engine.set_ground(None).map_err(|e| e.to_string()).map(|()| {
            app.ground = None;
            // (Down on the smooth globe again.)
            app.names.iter_mut().for_each(|names| names.stand_on(|_| 0.0));
        })
    };
    app.features = with(app.features, part, app.ground.is_some());
    app.panel.refused = with(app.panel.refused, part, done.is_err());
    if app.ground.is_none() && app.wanted.contains(Features::LAND) && !app.features.contains(Features::LAND) {
        app.toggle_ground(Features::LAND);
    }
    if let Err(why) = &done {
        complain("the surface stays as it is", why);
    }
    done
}

/// The same as the key does. If it does nothing there is a line in the log that says why not.
fn switch(app: &mut App, key: Key) {
    let before = (app.features, debug::newest());
    app.command(key);
    let Some((name, _, part)) = SWITCHES.iter().find(|(_, what, _)| *what == What::Key(key)) else { return };
    if app.features != before.0 {
        app.panel.refused = app.panel.refused.without(*part);
        return;
    }
    app.panel.refused = app.panel.refused.with(*part);
    // (The first line since then, but for those that tell of a program for the GPU: they may come at any time.)
    let mut why = Line::EMPTY;
    debug::lines(before.1 + 1, &mut |_, line| {
        if why.text().is_empty() && !PROGRAMS.iter().any(|begin| line.starts_with(begin)) {
            why = Line::of(format_args!("{line}"));
        }
    });
    // (What comes behind that is for whoever can write options.)
    let ends = [" is not where it should be", " for this land"];
    let file = ends.iter().find_map(|end| why.text().split_once(end)).and_then(|(before, _)| before.rsplit(' ').next());
    match (file, why.text()) {
        (Some(file), _) => app.panel.regrets(format_args!("{name}: this package has no {file}")),
        (None, "") => app.panel.regrets(format_args!("{name}: it stays as it is")),
        (None, why) => app.panel.regrets(format_args!("{why}")),
    }
}

/// How lines begin that tell of a program (`tells_of_a_program`).
const PROGRAMS: [&str; 2] = ["makes a program: ", "made in "];

/// Writes down everything that there is to say about this moment.
fn mark(app: &mut App) {
    app.panel.marks += 1;
    let nth = app.panel.marks;
    say(format_args!("mark {nth}: {}", state(app)));
    say(format_args!("mark {nth} again: {}", again(app)));
    app.panel.says(format_args!("Mark {nth} is in the log."));
}

/// Milliseconds.
fn ms(microseconds: u32) -> f64 {
    f64::from(microseconds) * 1.0e-3
}

/// Behind the point, for so many pictures a second: with few of them it matters.
fn digits(rate: f64) -> usize {
    usize::from(rate < 9.95)
}

/// All of the page with the numbers, and the camera to all digits, in one line.
fn state(app: &App) -> String {
    let Panel { numbers, on_show, .. } = &app.panel;
    let (sum, size, hertz) = (numbers.sum(), app.engine.size(), app.window.refresh_rate());
    let mut text = format!("nothing has moved yet, {hertz:.0} pictures a second would be in time");
    if let Some(ago) = numbers.last_moved() {
        let hertz = 1.0 / numbers.interval;
        text = format!("{:.1} pictures a second of {hertz:.0}, {} late, {:.1} s ago", sum.rate, sum.late, ago.as_secs_f64());
        if let Some([usual, worst]) = sum.gpu {
            let _ = write!(text, ", GPU {:.2} ms, at worst {:.2}", ms(usual), ms(worst));
        }
        let _ = write!(text, ", CPU {:.2} ms, at worst {:.2}", ms(sum.cpu[0]), ms(sum.cpu[1]));
        if let Some(after) = numbers.seen_after {
            let _ = write!(text, ", seen after {:.0} ms", after.as_secs_f64() * 1.0e3);
        }
        let (triangles, draws) = less_the_panel(&numbers.last);
        let _ = write!(text, ", quality {}, {triangles} triangles in {draws} draws", numbers.tier + 1);
    }
    let by = if app.fixed_tier.is_some() { "fixed" } else { "by itself" };
    let _ = write!(text, "; on show quality {} {by}, {} x {} at {}", on_show + 1, size.0, size.1, app.density());
    let _ = write!(text, ", {} bytes of the GPU, heat {}", app.engine.gpu_stats().live_bytes, app.window.heat().unwrap_or("not told"));
    let (p, q) = (app.camera.pos, app.camera.orient);
    let _ = write!(text, ", camera {:?} {:?} {:?} {:?} {:?} {:?} {:?}", p.x, p.y, p.z, q.x, q.y, q.z, q.w);
    text
}

/// Options with which the same picture can be drawn again anywhere.
fn again(app: &App) -> String {
    let ((width, height), Look { lat, lon, height: above, heading, pitch, roll }) = (app.engine.size(), Look::of(&app.camera));
    let mut text = format!("--size {width}x{height} --density {} --lat {lat} --lon {lon} --alt {above}", app.density());
    let _ = write!(text, " --heading {heading} --pitch {pitch} --roll {roll} --fov {}", app.camera.fov_y.to_degrees());
    let _ = write!(text, " --time {} --exposure {} --tier {}", app.time, app.exposure(), app.panel.on_show);
    for (part, word) in OPTIONS {
        if !app.features.contains(part) {
            let _ = write!(text, " {word}");
        }
    }
    if app.features.contains(Features::AURORA) {
        let _ = write!(text, " --aurora {}", app.kp);
    }
    if app.features.contains(Features::GROUND) {
        text += " --ground";
    }
    text
}

/// The options that leave a part out.
const OPTIONS: [(Features, &str); 18] = [
    (Features::DITHER, "--no-dither"),
    (Features::LAND, "--no-land"),
    (Features::LAKES, "--no-lakes"),
    (Features::ICE, "--no-ice"),
    (Features::RIVERS, "--no-rivers"),
    (Features::BORDERS, "--no-borders"),
    (Features::ROADS, "--no-roads"),
    (Features::NAMES, "--no-names"),
    (Features::RELIEF, "--no-relief"),
    (Features::ATMOSPHERE, "--no-atmosphere"),
    (Features::AIR_TABLE, "--no-air-table"),
    (Features::AURORA_IMAGE, "--no-aurora-image"),
    (Features::AURORA, "--no-aurora"),
    (Features::GRATICULE, "--no-graticule"),
    (Features::SUN, "--no-sun"),
    (Features::MOON, "--no-moon"),
    (Features::PLANETS, "--no-planets"),
    (Features::STARS, "--no-stars"),
];

/// Where a camera is and which way it looks, in the numbers that options have: degrees and metres.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub lat: f64,
    pub lon: f64,
    pub height: f64,
    pub heading: f64,
    pub pitch: f64,
    pub roll: f64,
}

impl Look {
    pub fn of(camera: &Camera) -> Self {
        let at = atlas_geo::ecef_to_geodetic(camera.pos);
        let (east, north, up) = atlas_geo::enu_basis(at.lat, at.lon);
        let (forward, right) = (camera.forward(), camera.right());
        // Straight down or up nothing is ahead. Then the heading is where the upper edge of the picture is, and nothing leans.
        let flat = Float::sqrt(forward.dot(east) * forward.dot(east) + forward.dot(north) * forward.dot(north));
        let ahead = if flat > 1.0e-6 { forward } else { camera.up() * -forward.dot(up).signum() };
        let heading = Float::atan2(ahead.dot(east), ahead.dot(north));
        let (sin, cos) = Float::sin_cos(heading);
        let level = east * cos - north * sin;
        let above = level.cross(forward);
        let whole = heading.to_degrees();
        Self {
            lat: at.lat.to_degrees(),
            lon: at.lon.to_degrees(),
            height: at.height,
            heading: if whole < 0.0 { whole + 360.0 } else { whole },
            pitch: Float::atan2(forward.dot(up), flat).to_degrees(),
            roll: Float::atan2(-right.dot(above), right.dot(level)).to_degrees(),
        }
    }
}

/// What the program says of itself at the beginning of a log that is handed on.
fn about(app: &App) -> String {
    let device = app.engine.device();
    let parts: Vec<&str> = SWITCHES.iter().filter(|(_, _, part)| app.features.contains(*part)).map(|(name, ..)| *name).collect();
    format!(
        "GPU: {}, Vulkan {:#x}, driver {:#x} of {:#x}\nswapchain: {:?}\non: {}\nnow: {}\nagain: {}\n",
        harmless(device.name()),
        device.api_version,
        device.driver_version,
        device.vendor,
        app.engine.swapchain(),
        parts.join(", "),
        state(app),
        again(app)
    )
}

/// Does what was asked for with a finger and takes long. Whether the picture on show is another one then.
pub(super) fn works(app: &mut App) -> Result<bool, String> {
    let Some((what, drawn)) = app.panel.wants else { return Ok(false) };
    // (If no picture can come, as long as nobody can see one, it does not wait for that.)
    if app.drawn <= drawn && app.window.is_visible() {
        return Ok(false);
    }
    let how = match what {
        Long::Export(how) => how,
        // (While light and shadow still come a picture costs more than later.)
        Long::Measure if app.relief.is_some() => return Ok(false),
        Long::Measure => return measures(app).map(|()| true),
    };
    app.panel.wants = None;
    let about = about(app);
    match app.window.export(how, &about) {
        Ok(name) => app.panel.says(format_args!("Saved: {name} in Download/Atlas")),
        // (It is a whole sentence, and the log has it already.)
        Err(why) => app.panel.regrets(format_args!("{why}")),
    }
    Ok(false)
}

/// Measures, as `--measure` does, and goes back to where it was.
fn measures(app: &mut App) -> Result<(), String> {
    app.panel.wants = None;
    app.panel.vanish();
    let begin = Instant::now();
    let before = (app.camera, app.features, app.eyes, app.sky);
    let result = measure::everything(app);
    (app.camera, app.features, app.eyes, app.sky) = before;
    if let Some(given) = &mut app.ground {
        given.ground.measure(None);
        app.engine.count_behind_ground(false).map_err(|e| e.to_string())?;
    }
    app.engine.set_vsync(true).map_err(|e| e.to_string())?;
    app.window.let_screen_go_dark();
    // What fingers did meanwhile nobody has looked at.
    app.hands = Default::default();
    app.panel.let_go();
    match result {
        Ok(()) if app.quit => {}
        Ok(()) => app.panel.says(format_args!("Measured, in {} seconds: it is in the log.", begin.elapsed().as_secs())),
        Err(why) => {
            complain("not everything was measured", &why);
            app.panel.regrets(format_args!("Not everything was measured: {why}"));
        }
    }
    Ok(())
}

/// A picture was shown. It counts if somebody moves the globe. If it is there for the panel alone, nobody else is to hear what it took.
pub(super) fn counts(app: &mut App, scene: &Scene, before: Option<&Scene>, moving: bool, stats: FrameStats) -> FrameStats {
    app.panel.on_show = scene.tier;
    if moving {
        let (tier, after, interval) = (scene.tier, app.engine.seen_after(), 1.0 / app.window.refresh_rate());
        app.panel.numbers.picture(&stats, tier, after, Instant::now(), interval);
        return stats;
    }
    app.panel.numbers.another();
    let is_for_it_alone =
        before.is_some_and(|old| old.panel != scene.panel && looks_the_same(&Scene { panel: scene.panel, ..*old }, scene));
    if is_for_it_alone { FrameStats { gpu_ns: None, ..stats } } else { stats }
}

/// Writes it anew, if it is time for that. `moving`: somebody moves the globe, and pictures come anyway.
pub(super) fn look(app: &mut App, moving: bool) {
    let (size, density) = (app.engine.size(), app.window.density());
    let place = if app.panel.is_open { Place::open(size, density) } else { Place::closed(size, density) };
    if !moving && app.panel.numbers.rests(Instant::now()) {
        app.panel.is_old = true;
    }
    let is_time = app.panel.written.is_none_or(|written| written.elapsed() >= EVERY);
    let is_other = place != app.panel.place;
    if !(app.panel.is_old || is_other || is_time && (moving || app.panel.is_open)) {
        return;
    }
    (app.panel.is_old, app.panel.written) = (false, Some(Instant::now()));
    let Some(place) = place else {
        if app.panel.place.take().is_some() {
            app.panel.changes += 1;
        }
        return;
    };
    if is_other {
        app.panel.held = None; // what it was on is somewhere else
    }
    let facts = Facts::of(app);
    if app.panel.write(place, &facts) || is_other {
        app.panel.place = Some(place);
        app.panel.changes += 1;
    }
}

/// What the pages say of the program.
pub struct Facts {
    pub size: (u32, u32),
    pub interval: f64,
    pub fixed_tier: Option<u8>,
    pub features: Features,
    pub wanted: Features,
    pub has_table: bool,
    pub exposure_by_itself: bool,
    pub bytes: u64,
    pub heat: Option<&'static str>,
    pub look: Look,
}

impl Facts {
    fn of(app: &App) -> Self {
        Self {
            size: app.engine.size(),
            interval: 1.0 / app.window.refresh_rate(),
            fixed_tier: app.fixed_tier,
            features: app.features,
            wanted: app.wanted,
            has_table: app.has_table,
            exposure_by_itself: app.fixed_exposure.is_none(),
            bytes: app.engine.gpu_stats().live_bytes,
            heat: app.window.heat(),
            look: Look::of(&app.camera),
        }
    }
}

impl Panel {
    /// Writes all of it. Whether anything is another character than what is drawn.
    pub fn write(&mut self, place: Place, facts: &Facts) -> bool {
        let (is_open, page) = (self.is_open, self.page);
        let pressed = self.held.filter(|held| !held.moves).and_then(|held| held.does);
        let Self { next, buttons, .. } = self;
        let mut paper = Paper::new(next, buttons, place, pressed);
        let (sum, tabs) = (self.numbers.sum(), paper.button_rows());
        if !is_open {
            closed(&mut paper, &sum, self.numbers.are_over());
            self.farthest = 0;
        } else {
            // Four pages and a cross.
            let (across, cross) = (paper.across(), (paper.across() / 7).max(5));
            let wide = (across - cross) / 4;
            for ((name, of), nth) in PAGES.into_iter().zip(0..) {
                paper.button([nth * wide, 0], wide, name, if of == page { Color::ButtonOn } else { Color::Button }, What::Page(of));
            }
            paper.button([4 * wide, 0], across - 4 * wide, "×", Color::Button, What::Close);
            let up = self.moved[page as usize];
            if page == Page::Log {
                paper.below(tabs, 0);
                (self.moved[page as usize], self.farthest) = log(&mut paper, up, &mut self.line);
            } else {
                paper.below(tabs, up);
                match page {
                    Page::Now => now_page(&mut paper, &self.numbers, &sum, facts),
                    Page::Parts => parts(&mut paper, &self.numbers, &sum, facts, self.refused, &self.said),
                    Page::Do | Page::Log => what_to_do(&mut paper, &self.said, self.may_crash),
                }
                self.farthest = paper.wanted.saturating_sub(paper.seen());
                if up > self.farthest {
                    // (There is less of it than before, or more room.)
                    (self.moved[page as usize], self.is_old) = (self.farthest, true);
                }
                paper.more(up > 0, up < self.farthest);
            }
        }
        let count = (place.columns * place.rows) as usize;
        let is_other = self.drawn[..count] != self.next[..count];
        if is_other {
            self.drawn[..count].copy_from_slice(&self.next[..count]);
        }
        is_other
    }
}

type Pages<'a> = Paper<'a, What>;

/// The button that opens it: how many pictures a second there are, and what one takes the GPU. Darker, once that is over.
fn closed(paper: &mut Pages<'_>, sum: &Sum, is_over: bool) {
    let (wide, high) = (paper.across(), paper.button_rows());
    paper.button([0, 0], wide, "", Color::Button, What::Open);
    let look = Letters { ink: if is_over && sum.tells { Color::Dim } else { Color::Ink }, ..on(Color::Button) };
    let mut centred = |row: u32, line: &Line| {
        let long = line.text().chars().count() as u32;
        paper.text(wide.saturating_sub(long).div_ceil(2), row, look, line.text());
    };
    let first = high / 2 - 1;
    if !sum.tells {
        centred(first, &Line::of(format_args!("debug")));
        centred(first + 1, &Line::of(format_args!("panel")));
        return;
    }
    centred(first, &Line::of(format_args!("{:.*}/s", digits(sum.rate), sum.rate)));
    if let Some([usual, _]) = sum.gpu {
        centred(first + 1, &Line::of(format_args!("{:.0} ms", ms(usual))));
    }
}

/// Triangles and draws of a picture. The panel itself is not counted: one draw of two triangles.
fn less_the_panel(stats: &FrameStats) -> (u32, u32) {
    ((stats.vertices / 3).saturating_sub(2), stats.draw_calls.saturating_sub(1))
}

/// A row of a table: what it is, and what it says.
fn row(paper: &mut Pages<'_>, at: &mut u32, name: &str, what: core::fmt::Arguments<'_>) {
    const NAMES: u32 = 12;
    paper.text(LEFT, *at, plain(Color::Dim), name);
    let room = paper.text_across().saturating_sub(NAMES);
    *at += rows_of(Line::of(what).text(), room, |nth, part| {
        paper.text(LEFT + NAMES, *at + nth, plain(Color::Ink), part);
    });
}

/// In which row the graph begins, and how many it has, of which the lower ones are the time that the display leaves for a picture.
const TOP: u32 = 3;
const GRAPH: u32 = 3;
const IN_TIME: u32 = 2;

fn now_page(paper: &mut Pages<'_>, numbers: &Numbers, sum: &Sum, facts: &Facts) {
    // (What it was then: a display that nobody touches may have become slower.)
    let interval = if sum.pictures > 0 { numbers.interval } else { facts.interval };
    let (color, sentence) = why(sum, interval, numbers.tier, facts.fixed_tier.is_some());
    // As large as can be read from afar: how many there are, and what one takes the GPU.
    let mut line = Line::of(format_args!("at rest"));
    if sum.tells {
        if numbers.are_over() {
            paper.text(paper.across().saturating_sub(8), 0, plain(Color::Dim), "at rest");
        }
        let between = if paper.across() < 44 { " " } else { "  " };
        line = match sum.gpu {
            Some([usual, _]) => {
                let digits_of_time = usize::from(ms(usual) < 99.95);
                Line::of(format_args!("{:.*}/s{between}{:.*} ms", digits(sum.rate), sum.rate, digits_of_time, ms(usual)))
            }
            None => Line::of(format_args!("{:.*}/s", digits(sum.rate), sum.rate)),
        };
    }
    paper.large(LEFT, 0, plain(color), line.text());
    paper.text(LEFT, 2, plain(color), sentence);
    // What the GPU took for the last pictures, the newest on the right.
    let across = paper.across();
    let most = interval * 1.0e6 * f64::from(GRAPH) / f64::from(IN_TIME);
    let ground =
        |row: u32| if row < GRAPH - IN_TIME { plain(Color::Late) } else { Letters { ground: Color::Button, ..plain(Color::Title) } };
    for (row, column) in (0..GRAPH).flat_map(|row| (0..across).map(move |column| (row, column))) {
        paper.put(column, TOP + row, ground(row).of(b' '.into()));
    }
    for (shot, back) in numbers.newest().zip(1..=across) {
        let Some(gpu) = shot.gpu else { continue };
        let eighths = ((f64::from(gpu) / most * f64::from(8 * GRAPH)).ceil() as u32).clamp(1, 8 * GRAPH);
        for row in 0..GRAPH {
            let here = eighths.saturating_sub(8 * (GRAPH - 1 - row)).min(8);
            let ink = if shot.is_late { Color::Late } else { Color::Title };
            let which = if here > 0 { glyph::bar(here) } else { b' '.into() };
            paper.put(across - back, TOP + row, Letters { ink, ..ground(row) }.of(which));
        }
    }
    let time = interval * 1.0e3;
    let what = if across < 44 { "" } else { "GPU per picture; " };
    let caption = Line::of(format_args!("{what}{time:.1} ms are in time; "));
    let end = paper.text(LEFT, TOP + GRAPH, plain(Color::Dim), caption.text());
    paper.text(end, TOP + GRAPH, plain(Color::Late), "late");

    let (at, last) = (&mut (TOP + GRAPH + 1), &numbers.last);
    match sum.gpu {
        Some([usual, worst]) => row(paper, at, "GPU", format_args!("{:.1} ms, at worst {:.1}", ms(usual), ms(worst))),
        None if sum.tells => row(paper, at, "GPU", format_args!("does not say")),
        None => row(paper, at, "GPU", format_args!("–")),
    }
    // (Before anything has moved there is nothing to say of these, and nothing is what they say.)
    let has_moved = sum.pictures > 0;
    if has_moved {
        row(paper, at, "CPU", format_args!("{:.1} ms, at worst {:.1}", ms(sum.cpu[0]), ms(sum.cpu[1])));
    } else {
        row(paper, at, "CPU", format_args!("–"));
    }
    match numbers.seen_after {
        Some(after) => row(paper, at, "finger", format_args!("seen after {:.0} ms", after.as_secs_f64() * 1.0e3)),
        None if has_moved => row(paper, at, "finger", format_args!("the display does not tell")),
        None => row(paper, at, "finger", format_args!("–")),
    }
    match facts.fixed_tier {
        Some(tier) => row(paper, at, "quality", format_args!("{} of {}, fixed", tier + 1, MAX_TIER + 1)),
        None if has_moved => row(paper, at, "quality", format_args!("{} of {}, by itself", numbers.tier + 1, MAX_TIER + 1)),
        None => row(paper, at, "quality", format_args!("by itself")),
    }
    row(paper, at, "picture", format_args!("{} × {}, {:.0} a second", facts.size.0, facts.size.1, 1.0 / facts.interval));
    if has_moved {
        let (triangles, draws) = less_the_panel(last);
        row(paper, at, "triangles", format_args!("{triangles} in {draws} draws"));
    } else {
        row(paper, at, "triangles", format_args!("–"));
    }
    row(paper, at, "GPU memory", format_args!("{:.1} MB", facts.bytes as f64 * 1.0e-6));
    row(paper, at, "heat", format_args!("{}", facts.heat.unwrap_or("the phone does not tell")));
    let Look { lat, lon, height, heading, pitch, .. } = facts.look;
    row(paper, at, "place", format_args!("{lat:.4}° {lon:.4}°"));
    if height < 1.0e4 {
        row(paper, at, "height", format_args!("{height:.0} m"));
    } else {
        row(paper, at, "height", format_args!("{:.1} km", height * 1.0e-3));
    }
    // (A hair west of north is north, and not 360°.)
    let heading = (heading + 0.5) as u32 % 360;
    row(paper, at, "looks", format_args!("to {heading}°, {:.0}° {}", pitch.abs(), if pitch < 0.0 { "down" } else { "up" }));
    row(paper, at, "commit", format_args!("{}", debug::COMMIT));
}

/// So many rows above the buttons of a page say something, whatever that is: a button never moves away from under a finger.
const ABOVE: u32 = 2;

/// One of them is enough, if all the buttons then have room, which are so many rows.
fn above(paper: &Pages<'_>, buttons: u32) -> u32 {
    if paper.seen() == buttons + 1 { 1 } else { ABOVE }
}

/// What came of the last thing that was done. Whether there is anything of that. (More than there is room for is in the log, and
/// three points say that there is more.)
fn result(paper: &mut Pages<'_>, above: u32, (color, said): &(Color, Line)) -> bool {
    let across = paper.text_across();
    let rows = rows_of(said.text(), across, |nth, part| {
        if nth < above {
            paper.text(LEFT + if nth == 0 { 0 } else { INDENT }, nth, plain(*color), part);
        }
    });
    if rows > above {
        paper.text(across - 3, above - 1, plain(*color), " ...");
    }
    !said.text().is_empty()
}

fn parts(paper: &mut Pages<'_>, numbers: &Numbers, sum: &Sum, facts: &Facts, refused: Features, said: &(Color, Line)) {
    let (across, high) = (paper.across(), paper.button_rows());
    // (The longest name has eight letters, and there are its sign and two edges.)
    let in_a_row = (across / 11).clamp(1, 5);
    let wide = across / in_a_row;
    let rows = (SWITCHES.len() as u32 + 1).div_ceil(in_a_row);
    let mut at = above(paper, (rows + 1) * high);
    if !result(paper, at, said) {
        match sum.gpu.filter(|_| sum.tells) {
            Some([usual, worst]) => {
                let line =
                    Line::of(format_args!("{:.*}/s   GPU {:.1} ms, at worst {:.1}", digits(sum.rate), sum.rate, ms(usual), ms(worst)));
                paper.text(LEFT, 0, plain(Color::Ink), line.text())
            }
            None => paper.text(LEFT, 0, plain(Color::Ink), "Fly, and see what a part costs."),
        };
        if at > 1 {
            paper.text(LEFT, 1, plain(Color::Dim), "● on   ○ off   – not there");
        }
    }
    // Somebody wants it, or has asked for it here, and it is not there. (A tap says why, and tries again.)
    let is_missing = |part: Features| match part {
        Features::AIR_TABLE => !facts.has_table,
        _ => !facts.features.contains(part) && (refused.contains(part) || facts.wanted.contains(part)),
    };
    let switches = SWITCHES.into_iter().map(|(name, what, part)| (name, what, facts.features.contains(part), is_missing(part)));
    let exposure = ("exposure", What::Key(Key::X), facts.exposure_by_itself, false);
    for ((name, what, is_on, is_missing), nth) in switches.chain([exposure]).zip(0..) {
        let (sign, color) = match (is_on, is_missing) {
            (_, true) => ('–', Color::Button),
            (true, _) => ('●', Color::ButtonOn),
            _ => ('○', Color::Button),
        };
        let (left, down) = (nth % in_a_row * wide, at + nth / in_a_row * high);
        // (The last one in a row has what is left of it.)
        let wide = if nth % in_a_row + 1 == in_a_row { across - left } else { wide };
        paper.button([left, down], wide, Line::of(format_args!("{sign}{name}")).text(), color, what);
    }
    at += rows * high;
    // How well it is drawn: by itself, or fixed. (What it is now is there in any case.)
    let one = (across / 7).max(5);
    let first = across - 4 * one;
    for ((name, key), nth) in QUALITIES.into_iter().zip(0..) {
        let is_on = facts.fixed_tier.map_or(nth == 0, |tier| nth == u32::from(tier) + 1);
        let color = if is_on { Color::ButtonOn } else { Color::Button };
        if nth == 0 {
            let mut auto = Line::of(format_args!("quality {name}"));
            if sum.pictures > 0 {
                auto = Line::of(format_args!("quality {name} ({})", numbers.tier + 1));
            }
            let text = if first >= 18 { auto.text() } else { "quality auto" };
            paper.button([0, at], first, if first >= 14 { text } else { name }, color, What::Key(key));
        } else {
            paper.button([first + (nth - 1) * one, at], one, name, color, What::Key(key));
        }
    }
}

fn what_to_do(paper: &mut Pages<'_>, said: &(Color, Line), may_crash: bool) {
    let (across, high) = (paper.across(), paper.button_rows());
    let half = across / 2;
    let mut at = above(paper, 6 * high);
    if !result(paper, at, said) {
        paper.text(LEFT, 0, plain(Color::Ink), "Looks wrong? Mark it at once.");
        if at > 1 {
            paper.text(LEFT, 1, plain(Color::Dim), "The log has all numbers then.");
        }
    }
    paper.button([0, at], across, "MARK THIS MOMENT IN THE LOG", Color::ButtonOn, What::Mark);
    paper.button([0, at + high], half, "save the log", Color::Button, What::Export(Export::Save));
    paper.button([half, at + high], across - half, "share the log", Color::Button, What::Export(Export::Share));
    paper.button([0, at + 2 * high], across, "measure it (some minutes)", Color::Button, What::Measure);
    at += 3 * high;
    let wide = across / 3;
    for (place, nth) in PLACES.iter().zip(0..) {
        let (left, down) = (nth % 3 * wide, at + nth / 3 * high);
        paper.button([left, down], if nth % 3 == 2 { across - left } else { wide }, place.name, Color::Button, What::Go(nth as usize));
    }
    paper.button([2 * wide, at + high], across - 2 * wide, "home", Color::Button, What::Home);
    at += 2 * high;
    let (text, color) = if may_crash { ("AGAIN: CRASH NOW", Color::Danger) } else { ("crash on purpose", Color::Button) };
    paper.button([0, at], across, text, color, What::Crash);
}

/// The last lines of the log, moved down by so many rows. How far that is now, and how far it could be: what has come since
/// does not move what somebody reads.
fn log(paper: &mut Pages<'_>, down: u32, shown: &mut u64) -> (u32, u32) {
    let (across, seen, newest) = (paper.text_across(), paper.seen(), debug::newest());
    let mut down = down;
    if down > 0 {
        debug::lines(*shown + 1, &mut |number, line| {
            if number <= newest {
                down += rows_of(line, across, |_, _| ());
            }
        });
    }
    *shown = newest;
    // First how many rows there are, and then those that can be seen.
    let mut all = 0;
    debug::lines(0, &mut |number, line| {
        if number <= newest {
            all += rows_of(line, across, |_, _| ());
        }
    });
    if all == 0 {
        paper.text(LEFT, 0, plain(Color::Dim), "Nothing yet.");
    }
    let farthest = all.saturating_sub(seen);
    let down = down.min(farthest);
    let first = all.saturating_sub(seen + down);
    let mut at = 0;
    debug::lines(0, &mut |number, line| {
        if number > newest || at >= first + seen {
            return;
        }
        // Every other line is a little darker, so that each is seen to be one.
        let look = plain(if number % 2 == 0 { Color::Ink } else { Color::Dim });
        at += rows_of(line, across, |part_nth, part| {
            if let Some(row) = (at + part_nth).checked_sub(first).filter(|row| *row < seen) {
                paper.text(LEFT + if part_nth == 0 { 0 } else { INDENT }, row, look, part);
            }
        });
    });
    paper.more(down < farthest, down > 0);
    (down, farthest)
}
