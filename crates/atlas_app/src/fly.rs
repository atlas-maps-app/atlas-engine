//! `atlas --window`: fly around the globe.
//!
//! Three rules keep it cheap:
//! - A frame is drawn only when it would differ from the one on show. At rest
//!   the program sleeps until something happens; a hidden window draws
//!   nothing.
//! - While the camera moves, the quality tier follows the time the GPU works
//!   on a frame, so that motion stays smooth.
//! - When it stops, one last frame is drawn at the best tier.
//!
//! With `--script FILE` the input comes from a file instead of a person, time
//! passes in steps of 1/60 s and the tier is fixed: the same script always
//! gives the same pictures. The input still goes through the window system.

use crate::{Args, now, save_png, view_from};
use atlas_camera::{Camera, FlyConfig, FlyControls, Motion};
use atlas_engine::{Engine, EngineConfig, FRAMES_IN_FLIGHT, Settings, build_frame_under};
use atlas_frame::adaptive::Adaptive;
use atlas_frame::{Features, Frame, Sky};
use atlas_globe::MAX_TIER;
use atlas_globe::look::{Eyes, aurora_shows, exposure_for, look};
use atlas_measure::FrameStats;
use atlas_window::{Event, Key, Window, WindowConfig};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

pub const KEYS: &str = "\
  W S  A D  R F     forwards/back, left/right, up/down
  arrows            turn and look up/down
  Q E               bank left/right, L levels the horizon
  drag              look around: what is under the pointer stays there
  wheel, pinch      push forwards or back
  shift / control   faster / slower
  , .               turn time back or forward, moving the sun
  - =               darker, brighter; X lets the exposure follow the light
  1 2 3 4           fix the quality tier, 0 chooses by itself
  G T N             graticule, atmosphere, northern lights on or off
  home              back to the start
  escape            quit
";

/// Flying around the Earth: the ground decides what is level.
const CONFIG: FlyConfig = FlyConfig { speed_per_altitude: 0.8, min_speed: 5.0, min_altitude: Some(2.0), follow_ground: true };
/// Seconds of the day that pass per second while a time key is held.
const TIME_LAPSE: f64 = 3600.0;
/// The share of a refresh interval the GPU may work on a frame.
const GPU_SHARE: f64 = 0.85;
/// Seconds between two pictures of an aurora over a camera at rest. It drifts
/// so slowly that 99.9% of the picture changes by two of 255 steps at most in
/// this time (docs/parts/aurora.md).
const SKY_INTERVAL: f64 = 1.0 / 15.0;
/// A sun that moved less than this (as a cosine: 0.01 degrees) is the same.
const SAME_SUN: f64 = 1.0 - 1.5e-8;

/// Everything a picture depends on.
#[derive(Clone, Copy, PartialEq)]
struct Scene {
    camera: Camera,
    size: (u32, u32),
    features: Features,
    tier: u8,
    /// Unix time, which places the sun.
    time: f64,
    /// Seconds, which move the aurora.
    sky: f64,
    exposure: f32,
}

/// What a look around found.
#[derive(Clone, Copy)]
struct Seen {
    /// The eyes are still getting used to the light.
    adapting: bool,
    /// The aurora is on, may be in view, and is bright enough to be seen.
    aurora: bool,
}

struct App<'a> {
    args: &'a Args,
    window: Window,
    engine: Engine,
    controls: FlyControls,
    camera: Camera,
    features: Features,
    /// `None`: the controller chooses.
    fixed_tier: Option<u8>,
    /// Unix time shown, which places the sun.
    time: f64,
    /// The aurora's own time. It drifts at its own pace also when the sun is
    /// told to stand still or to hurry.
    sky: f64,
    /// `None`: the exposure follows the light, as eyes do.
    fixed_exposure: Option<f32>,
    eyes: Eyes,
    /// The keys that turn time back and forward.
    time_keys: [bool; 2],
    quit: bool,
    /// Reused, so that a frame without news allocates nothing.
    events: Vec<Event>,
    /// Keys and drags that have arrived, for scripts to wait for.
    input_seen: u64,
    frame: Frame,
    /// Frames shown so far.
    drawn: u64,
}

fn motion_for(key: Key) -> Option<Motion> {
    Some(match key {
        Key::W => Motion::Forward,
        Key::S => Motion::Back,
        Key::A => Motion::Left,
        Key::D => Motion::Right,
        Key::R => Motion::Up,
        Key::F => Motion::Down,
        Key::Left => Motion::TurnLeft,
        Key::Right => Motion::TurnRight,
        Key::Up => Motion::NoseUp,
        Key::Down => Motion::NoseDown,
        Key::Q => Motion::BankLeft,
        Key::E => Motion::BankRight,
        Key::L => Motion::Level,
        Key::Shift => Motion::Fast,
        Key::Control => Motion::Slow,
        _ => return None,
    })
}

impl App<'_> {
    fn handle(&mut self, event: Event) {
        self.input_seen += matches!(event, Event::Key { .. } | Event::Drag { .. }) as u64;
        match event {
            Event::Key { key, down } => {
                if let Some(motion) = motion_for(key) {
                    self.controls.set(motion, down);
                } else if matches!(key, Key::Comma | Key::Period) {
                    self.time_keys[(key == Key::Period) as usize] = down;
                } else if down {
                    self.command(key);
                }
            }
            Event::Drag { dx, dy } => self.controls.drag(dx, dy, self.window.size_in_points().1, self.camera.fov_y),
            Event::Scroll { dy } => self.controls.push(dy * 0.02),
            Event::Pinch { scale } => self.controls.push(scale * 4.0),
            Event::FocusLost => {
                self.controls.release_all();
                self.time_keys = [false; 2];
            }
            Event::Resized { .. } => {} // `follow_window` looks at the size itself
            Event::CloseRequested => self.quit = true,
        }
    }

    fn command(&mut self, key: Key) {
        let toggle = |f: Features, part: Features| if f.contains(part) { f.without(part) } else { f.with(part) };
        match key {
            Key::Digit0 => self.fixed_tier = None,
            Key::Digit1 | Key::Digit2 | Key::Digit3 | Key::Digit4 => {
                let tier = [Key::Digit1, Key::Digit2, Key::Digit3, Key::Digit4].iter().position(|k| *k == key).unwrap_or(0);
                self.fixed_tier = Some((tier as u8).min(MAX_TIER));
            }
            Key::G => self.features = toggle(self.features, Features::GRATICULE),
            Key::T => self.features = toggle(self.features, Features::ATMOSPHERE),
            Key::N => self.features = toggle(self.features, Features::AURORA),
            Key::X => self.fixed_exposure = self.fixed_exposure.is_none().then(|| self.eyes.exposure()),
            Key::Minus | Key::Equal => {
                let now = self.fixed_exposure.unwrap_or(self.eyes.exposure());
                let changed = if key == Key::Minus { now * 0.5 } else { now * 2.0 };
                self.fixed_exposure = Some(changed.clamp(1.0e-3, 1.0e7));
            }
            Key::Home => self.camera = self.args.camera(),
            Key::Escape => self.quit = true,
            _ => {}
        }
    }

    fn poll(&mut self) {
        self.window.poll(|e| self.events.push(e));
        for i in 0..self.events.len() {
            self.handle(self.events[i]);
        }
        self.events.clear();
    }

    /// Lets `dt` seconds pass. Returns whether anything is in motion.
    fn advance(&mut self, dt: f64) -> bool {
        let moving = !self.controls.is_still();
        if moving {
            self.controls.step(&mut self.camera, &CONFIG, dt);
        }
        let flow = self.time_keys[1] as i32 - self.time_keys[0] as i32;
        self.time += flow as f64 * TIME_LAPSE * dt;
        moving || flow != 0
    }

    /// Rebuilds the swapchain when the window has another size. Returns
    /// whether there is anything to draw on.
    fn follow_window(&mut self) -> Result<bool, String> {
        let size = self.window.size();
        if size.0 == 0 || size.1 == 0 {
            return Ok(false);
        }
        if size != self.engine.size() {
            self.engine.resize(size.0, size.1).map_err(|e| e.to_string())?;
        }
        Ok(true)
    }

    fn exposure(&self) -> f32 {
        self.fixed_exposure.unwrap_or(self.eyes.exposure())
    }

    /// Looks around for `dt` seconds, in which the eyes adapt to the light.
    fn look_around(&mut self, dt: f64) -> Seen {
        let there = look(&view_from(self.camera, self.engine.size(), self.time, 1.0), self.args.kp);
        let adapting = self.fixed_exposure.is_none() && self.eyes.adapt(exposure_for(there.brightest), dt);
        let aurora = self.features.contains(Features::AURORA) && there.aurora && aurora_shows(self.args.kp, self.exposure());
        Seen { adapting, aurora }
    }

    /// The picture to draw: what is on, less what cannot be seen anyway.
    fn scene(&self, tier: u8, seen: Seen) -> Scene {
        let features = if seen.aurora { self.features } else { self.features.without(Features::AURORA) };
        Scene { camera: self.camera, size: self.engine.size(), features, tier, time: self.time, sky: self.sky, exposure: self.exposure() }
    }

    fn draw(&mut self, scene: &Scene) -> Result<FrameStats, String> {
        let begin = Instant::now();
        let view = view_from(scene.camera, scene.size, scene.time, scene.exposure);
        let settings = Settings { features: scene.features, tier: scene.tier, output: self.engine.output() };
        let sky = Sky { kp: self.args.kp, seconds: scene.sky };
        build_frame_under(&mut self.frame, &view, &sky, &settings).map_err(|_| "frame full".to_string())?;
        let built = begin.elapsed().as_nanos() as u64;
        let mut stats = self.engine.render(&self.frame).map_err(|e| e.to_string())?;
        stats.cpu_build_ns = built;
        self.drawn += stats.presents as u64;
        Ok(stats)
    }
}

/// Whether `new` would look like `old`. The sun may move a little: with the
/// real time running, a still view is redrawn every few seconds. So may an
/// aurora, for a moment.
fn looks_the_same(old: &Scene, new: &Scene) -> bool {
    let sun = |s: &Scene| atlas_geo::sun::sun_direction_ecef(s.time);
    let but_time = |s: &Scene| Scene { time: 0.0, sky: 0.0, ..*s };
    but_time(old) == but_time(new)
        && (old.time == new.time || sun(old).dot(sun(new)) > SAME_SUN)
        && !(new.features.contains(Features::AURORA) && (new.sky - old.sky).abs() >= SKY_INTERVAL)
}

/// Whether to draw `new` now: not when nobody can see it (once there is a
/// picture at all), and not when it is on show already.
fn worth_drawing(shown: Option<&Scene>, new: &Scene, visible: bool) -> bool {
    shown.is_none_or(|old| visible && !looks_the_same(old, new))
}

pub fn run(args: &Args) -> Result<(), String> {
    let script = match &args.script {
        Some(path) => Some(parse_script(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?)?),
        None => None,
    };
    let window = Window::open(&WindowConfig {
        title: "Atlas",
        width: args.width,
        height: args.height,
        high_density: args.high_density,
        take_focus: script.is_none(),
    })
    .map_err(|e| e.to_string())?;
    let config = EngineConfig {
        surface: Some(window.surface()),
        ..EngineConfig::offscreen(args.width, args.height, args.output, args.vulkan.as_deref())
    };
    let engine = Engine::new(&config).map_err(|e| e.to_string())?;
    let mut app = App {
        args,
        window,
        engine,
        controls: FlyControls::default(),
        camera: args.camera(),
        features: args.features,
        fixed_tier: args.tier_given.then_some(args.tier.min(MAX_TIER)),
        time: args.time.unwrap_or_else(now),
        sky: args.time.unwrap_or_else(now),
        fixed_exposure: (args.exposure_given || args.script.is_some()).then_some(args.exposure),
        eyes: Eyes::used_to(args.exposure),
        time_keys: [false; 2],
        quit: false,
        events: Vec::with_capacity(64),
        input_seen: 0,
        frame: Frame::new(),
        drawn: 0,
    };
    match script {
        Some(steps) => play(&mut app, &steps)?,
        None => {
            println!("Atlas on {}\n\n{KEYS}", app.engine.device().name());
            interactive(&mut app, None)?;
        }
    }
    drop(app);
    // Test builds watch the order of Vulkan calls, teardown included.
    if atlas_engine::CALL_TRACING {
        println!("the order of Vulkan calls was watched");
    }
    let broken = atlas_engine::take_order_violations();
    if broken.is_empty() { Ok(()) } else { Err(format!("Vulkan calls out of order: {}", broken.join("; "))) }
}

/// The loop of the program: until the window is closed, or `at_most` has
/// passed (scripts). Returns the last picture.
fn interactive(app: &mut App, at_most: Option<Duration>) -> Result<Option<Scene>, String> {
    let begin = Instant::now();
    let timed = app.engine.set_gpu_timing(true).map_err(|e| e.to_string())?;
    // One controller for flight, and one for an aurora over a camera at rest,
    // which has more time per picture.
    let mut quality = [Adaptive::new(app.args.tier.min(MAX_TIER), MAX_TIER); 2];
    let frame_time = 1.0 / app.window.refresh_rate();
    let time_for_a_picture = [frame_time, frame_time.max(SKY_INTERVAL)];
    // The tiers of the frames whose GPU time is still to come: a time is
    // reported with the frame that uses the same slot next.
    let mut tiers_in_flight = [None; FRAMES_IN_FLIGHT];
    let mut shown: Option<Scene> = None;
    let mut last = Instant::now();
    let mut title = Title::new();
    loop {
        app.poll();
        if app.quit || at_most.is_some_and(|t| begin.elapsed() > t) {
            return Ok(shown);
        }
        let passed = last.elapsed().as_secs_f64();
        last = Instant::now();
        app.sky += passed;
        if app.args.time.is_none() {
            app.time += passed; // the real time, unless one was given
        }
        // After a pause (asleep, or the window being dragged) the flight goes
        // on from here, not with a leap.
        let flying = app.advance(passed.min(0.1));
        if !app.follow_window()? {
            app.window.wait(Duration::from_millis(250));
            continue;
        }
        // Behind other windows, or with the screen locked, nothing is seen.
        // A script does not care, so that tests can run then too.
        let visible = at_most.is_some() || app.window.is_visible();
        let seen = app.look_around(passed.min(0.1));
        let flying = flying || seen.adapting;
        let moving = flying || seen.aurora;
        let pace = !flying as usize;
        let tier = app.fixed_tier.unwrap_or(if moving { quality[pace].tier() } else { MAX_TIER });
        let scene = app.scene(tier, seen);
        if !worth_drawing(shown.as_ref(), &scene, visible) {
            title.show(app, tier, None, moving);
            let nap = match &shown {
                _ if !visible => 0.25,
                _ if flying => 0.004,
                Some(old) if seen.aurora => (old.sky + SKY_INTERVAL - app.sky).clamp(0.001, SKY_INTERVAL),
                _ => 1.0,
            };
            let nap = Duration::from_secs_f64(nap);
            app.window.wait(at_most.map_or(nap, |t| nap.min(t)));
            continue;
        }
        let stats = app.draw(&scene)?;
        if stats.presents == 0 {
            continue; // the surface changed; the next round adapts
        }
        shown = Some(scene);
        let timed_tier = tiers_in_flight[0];
        tiers_in_flight.rotate_left(1);
        tiers_in_flight[FRAMES_IN_FLIGHT - 1] = Some(tier);
        if let (true, Some((drawn_at, ns))) = (timed && moving && app.fixed_tier.is_none(), sample_for_quality(&stats, timed_tier)) {
            let target = GPU_SHARE * 1.0e9 * time_for_a_picture[pace];
            quality[pace].update_drawn_at(drawn_at, ns, target as u64);
        }
        title.show(app, tier, stats.gpu_ns, moving);
    }
}

/// What a frame tells the quality controller: the tier it measured and the
/// time. Nothing if a pipeline was compiled in it, which happens once and says
/// nothing about the tier.
fn sample_for_quality(stats: &FrameStats, timed_tier: Option<u8>) -> Option<(u8, u64)> {
    let work = stats.gpu_ns?.max(stats.cpu_build_ns + stats.cpu_record_ns);
    (stats.pipelines_created == 0).then_some((timed_tier?, work))
}

/// The window title: where the camera is and what a frame costs, refreshed
/// twice a second.
struct Title {
    text: String,
    since: Instant,
    /// Frames shown until then.
    frames: u64,
    was_moving: bool,
}

impl Title {
    fn new() -> Self {
        Self { text: String::with_capacity(128), since: Instant::now(), frames: 0, was_moving: true }
    }

    fn show(&mut self, app: &mut App, tier: u8, gpu_ns: Option<u64>, moving: bool) {
        let seconds = self.since.elapsed().as_secs_f64();
        if seconds < 0.5 && moving == self.was_moving {
            return;
        }
        let fps = (app.drawn - self.frames) as f64 / seconds.max(1.0e-3);
        (self.since, self.frames, self.was_moving) = (Instant::now(), app.drawn, moving);
        let g = atlas_geo::ecef_to_geodetic(app.camera.pos);
        self.text.clear();
        let _ = write!(self.text, "Atlas  {:.3}° {:.3}°  ", g.lat.to_degrees(), g.lon.to_degrees());
        let _ = if g.height < 1.0e4 { write!(self.text, "{:.0} m", g.height) } else { write!(self.text, "{:.0} km", g.height / 1000.0) };
        let _ = write!(self.text, "  tier {}", tier + 1);
        if moving {
            let _ = write!(self.text, "  {fps:.0} fps");
        }
        if let Some(ns) = gpu_ns {
            let _ = write!(self.text, "  GPU {:.1} ms", ns as f64 * 1.0e-6);
        }
        app.window.set_title(&self.text);
    }
}

/// One line of a script.
enum Step {
    /// Render this many frames, 1/60 s apart.
    Frames(u32),
    Press(Key),
    Release(Key),
    Drag(f64, f64),
    Resize(u32, u32),
    /// Render a frame and store it.
    Capture(String),
    /// Hand over to the interactive loop for this many seconds of real time,
    /// and say what it drew.
    Live(f64),
    Close,
}

const SCRIPT_KEYS: [(&str, Key); 28] = [
    ("w", Key::W),
    ("a", Key::A),
    ("s", Key::S),
    ("d", Key::D),
    ("r", Key::R),
    ("f", Key::F),
    ("q", Key::Q),
    ("e", Key::E),
    ("l", Key::L),
    ("g", Key::G),
    ("t", Key::T),
    ("n", Key::N),
    ("x", Key::X),
    ("-", Key::Minus),
    ("=", Key::Equal),
    ("1", Key::Digit1),
    ("2", Key::Digit2),
    ("3", Key::Digit3),
    ("4", Key::Digit4),
    ("0", Key::Digit0),
    ("left", Key::Left),
    ("right", Key::Right),
    ("up", Key::Up),
    ("down", Key::Down),
    (",", Key::Comma),
    (".", Key::Period),
    ("home", Key::Home),
    ("escape", Key::Escape),
];

fn parse_script(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // A path may contain spaces.
        if let Some(path) = line.strip_prefix("capture ") {
            steps.push(Step::Capture(path.trim().to_string()));
            continue;
        }
        let wrong = || format!("script line {}: cannot read '{line}'", n + 1);
        let words: Vec<&str> = line.split_whitespace().collect();
        let key = |name: &str| SCRIPT_KEYS.iter().find(|(k, _)| *k == name).map(|(_, k)| *k).ok_or_else(wrong);
        steps.push(match words[..] {
            ["frames", count] => Step::Frames(count.parse().map_err(|_| wrong())?),
            ["press", name] => Step::Press(key(name)?),
            ["release", name] => Step::Release(key(name)?),
            ["drag", dx, dy] => Step::Drag(dx.parse().map_err(|_| wrong())?, dy.parse().map_err(|_| wrong())?),
            ["resize", w, h] => Step::Resize(w.parse().map_err(|_| wrong())?, h.parse().map_err(|_| wrong())?),
            ["live", seconds] => Step::Live(seconds.parse::<f64>().ok().filter(|s| (0.0..=60.0).contains(s)).ok_or_else(wrong)?),
            ["close"] => Step::Close,
            _ => return Err(wrong()),
        });
    }
    Ok(steps)
}

fn play(app: &mut App, steps: &[Step]) -> Result<(), String> {
    /// Input takes a moment to come back from the window system.
    const PATIENCE: Duration = Duration::from_secs(5);
    let tier = app.args.tier.min(MAX_TIER);
    // Waits until `done` holds.
    let settle = |app: &mut App, what: &str, done: &dyn Fn(&App) -> bool| {
        let begin = Instant::now();
        loop {
            app.poll();
            if done(app) {
                return Ok(());
            }
            if begin.elapsed() > PATIENCE {
                return Err(format!("the window system did not deliver: {what}"));
            }
            app.window.wait(Duration::from_millis(5));
        }
    };
    // A size of its own accord (the window system may adjust the first one).
    app.poll();
    for step in steps {
        match step {
            Step::Frames(count) => {
                for _ in 0..*count {
                    app.poll();
                    app.advance(1.0 / 60.0);
                    app.sky += 1.0 / 60.0;
                    present(app, tier, 1.0 / 60.0)?;
                }
            }
            Step::Press(_) | Step::Release(_) | Step::Drag(..) => {
                let before = app.input_seen;
                match step {
                    Step::Drag(dx, dy) => app.window.post_drag(*dx, *dy),
                    Step::Press(key) => app.window.post_key(*key, true),
                    Step::Release(key) => app.window.post_key(*key, false),
                    _ => unreachable!("matched above"),
                }
                settle(app, "the input just posted", &|a| a.input_seen > before)?;
            }
            Step::Resize(w, h) => {
                app.window.set_size(*w, *h);
                settle(app, "a new size", &|a| a.window.size() == (*w, *h))?;
            }
            Step::Capture(path) => {
                app.follow_window()?;
                if !app.engine.capture_next_frame() {
                    return Err("this surface cannot be read back".into());
                }
                present(app, tier, 0.0)?;
                save_png(path, &app.engine).map_err(|e| format!("{path}: {e}"))?;
            }
            Step::Live(seconds) => {
                let before = app.drawn;
                let shown = interactive(app, Some(Duration::from_secs_f64(*seconds)))?;
                let tier = shown.map_or(0, |s| s.tier);
                println!("live: {} frames, last tier {tier}, still {}", app.drawn - before, app.controls.is_still());
            }
            Step::Close => {
                app.window.post_close();
                settle(app, "the window closing", &|a| a.quit)?;
            }
        }
    }
    let (p, q) = (app.camera.pos, app.camera.orient);
    println!("pose: {:?} {:?} {:?} {:?} {:?} {:?} {:?}", p.x, p.y, p.z, q.x, q.y, q.z, q.w);
    println!("frames: {} size: {}x{} quit: {}", app.drawn, app.engine.size().0, app.engine.size().1, app.quit);
    Ok(())
}

/// Draws the present scene until it is on show: a frame that meets a surface
/// that has just changed is not presented. `dt` seconds have passed since the
/// last one.
fn present(app: &mut App, tier: u8, dt: f64) -> Result<(), String> {
    app.follow_window()?;
    let seen = app.look_around(dt);
    for _ in 0..10 {
        app.follow_window()?;
        let scene = app.scene(tier, seen);
        if app.draw(&scene)?.presents == 1 {
            return Ok(());
        }
    }
    Err("the surface does not settle".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_geo::Geodetic;

    fn scene() -> Scene {
        let camera = Camera::from_geodetic(Geodetic::from_degrees(10.0, 20.0, 5000.0), 0.0, 0.0, 0.0, 0.8);
        Scene { camera, size: (640, 400), features: Features::ALL, tier: 3, time: 1.7e9, sky: 0.0, exposure: 1.0 }
    }

    #[test]
    fn a_picture_is_drawn_once_and_only_when_it_can_be_seen() {
        let old = scene();
        assert!(worth_drawing(None, &old, true));
        // The first one also behind another window: a window that has never
        // been drawn into shows garbage when it is uncovered.
        assert!(worth_drawing(None, &old, false));
        assert!(!worth_drawing(Some(&old), &old, true));
        let mut moved = old;
        moved.camera.pos.x += 1.0e-3;
        let changes = [
            moved,
            Scene { size: (641, 400), ..old },
            Scene { features: Features::NONE, ..old },
            Scene { tier: 2, ..old },
            Scene { time: old.time + 60.0, ..old },
            Scene { exposure: 1.1, ..old },
        ];
        for new in &changes {
            assert!(worth_drawing(Some(&old), new, true));
            assert!(!worth_drawing(Some(&old), new, false), "nobody can see it");
        }
    }

    #[test]
    fn the_sun_moves_a_still_picture_every_few_seconds() {
        let old = scene();
        let after = |seconds: f64| !worth_drawing(Some(&old), &Scene { time: old.time + seconds, ..old }, true);
        assert!(after(1.0) && after(2.0), "the sun has not moved by a hundredth of a degree yet");
        assert!(!after(3.0));
    }

    #[test]
    fn an_aurora_moves_a_still_picture_fifteen_times_a_second() {
        let old = scene();
        let later = |old: Scene, seconds: f64| worth_drawing(Some(&old), &Scene { sky: old.sky + seconds, ..old }, true);
        // Without one its time makes no difference.
        assert!(!later(old, 1000.0));
        let lit = Scene { features: Features::ALL.with(Features::AURORA), ..old };
        assert!(!later(lit, 0.05) && later(lit, 0.067) && later(lit, 1000.0));
    }

    #[test]
    fn a_frame_that_compiled_a_pipeline_does_not_count_for_quality() {
        let steady = FrameStats { cpu_build_ns: 1, cpu_record_ns: 2, gpu_ns: Some(9_000_000), ..FrameStats::default() };
        assert_eq!(sample_for_quality(&steady, Some(2)), Some((2, 9_000_000)));
        // The slower of the two processors counts.
        assert_eq!(sample_for_quality(&FrameStats { cpu_record_ns: 9_999_999, ..steady }, Some(2)), Some((2, 10_000_000)));
        let compiled = FrameStats { cpu_record_ns: 120_000_000, pipelines_created: 1, ..steady };
        assert_eq!(sample_for_quality(&compiled, Some(2)), None);
        // Nothing measured yet.
        assert_eq!(sample_for_quality(&steady, None), None);
        assert_eq!(sample_for_quality(&FrameStats { gpu_ns: None, ..steady }, Some(2)), None);
    }

    #[test]
    fn scripts_say_what_they_do_not_understand() {
        let text = "# a comment\n\nframes 3\n press w\ncapture /a path/with spaces.png \ndrag 1.5 -2\nlive 0.5\nclose";
        let steps = parse_script(text).expect("a good script");
        assert_eq!(steps.len(), 6);
        assert!(matches!(&steps[2], Step::Capture(p) if p == "/a path/with spaces.png"));
        for wrong in ["frames", "frames x", "press", "press enter", "drag 1", "resize 3", "live -1", "live 1e9", "jump", "close now"] {
            let e = parse_script(&format!("frames 1\n{wrong}")).err().unwrap_or_else(|| panic!("accepted: {wrong}"));
            assert!(e.contains("line 2") && e.contains(wrong), "{e}");
        }
    }

    #[test]
    fn every_key_of_the_help_does_something_or_is_a_command() {
        // Two motions never share a key, and scripts can press every motion
        // key except the modifiers.
        let motions: Vec<Motion> = SCRIPT_KEYS.iter().filter_map(|(_, k)| motion_for(*k)).collect();
        for (i, m) in motions.iter().enumerate() {
            assert!(!motions[..i].contains(m), "{m:?} is on two keys");
        }
        assert_eq!(motions.len(), 13);
        assert_eq!((motion_for(Key::Shift), motion_for(Key::Control)), (Some(Motion::Fast), Some(Motion::Slow)));
    }
}
