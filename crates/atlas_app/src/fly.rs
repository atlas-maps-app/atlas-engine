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
use atlas_engine::{Engine, EngineConfig, FRAMES_IN_FLIGHT, Settings, build_frame};
use atlas_frame::adaptive::Adaptive;
use atlas_frame::{Features, Frame};
use atlas_globe::MAX_TIER;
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
  1 2 3 4           fix the quality tier, 0 chooses by itself
  G T               graticule, atmosphere on or off
  home              back to the start
  escape            quit
";

/// Flying around the Earth: the ground decides what is level.
const CONFIG: FlyConfig = FlyConfig { speed_per_altitude: 0.8, min_speed: 5.0, min_altitude: Some(2.0), follow_ground: true };
/// Seconds of the day that pass per second while a time key is held.
const TIME_LAPSE: f64 = 3600.0;
/// The share of a refresh interval the GPU may work on a frame.
const GPU_SHARE: f64 = 0.85;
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

    fn scene(&self, tier: u8) -> Scene {
        Scene { camera: self.camera, size: self.engine.size(), features: self.features, tier, time: self.time }
    }

    fn draw(&mut self, scene: &Scene) -> Result<FrameStats, String> {
        let begin = Instant::now();
        let view = view_from(scene.camera, scene.size, scene.time, self.args.exposure);
        let settings = Settings { features: scene.features, tier: scene.tier, output: self.engine.output() };
        build_frame(&mut self.frame, &view, &settings).map_err(|_| "frame full".to_string())?;
        let built = begin.elapsed().as_nanos() as u64;
        let mut stats = self.engine.render(&self.frame).map_err(|e| e.to_string())?;
        stats.cpu_build_ns = built;
        self.drawn += stats.presents as u64;
        Ok(stats)
    }
}

/// Whether `new` would look like `old`. The sun may move a little: with the
/// real time running, a still view is redrawn every few seconds.
fn looks_the_same(old: &Scene, new: &Scene) -> bool {
    let sun = |s: &Scene| atlas_geo::sun::sun_direction_ecef(s.time);
    Scene { time: 0.0, ..*old } == Scene { time: 0.0, ..*new } && (old.time == new.time || sun(old).dot(sun(new)) > SAME_SUN)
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
    let mut quality = Adaptive::new(app.args.tier.min(MAX_TIER), MAX_TIER);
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
        if app.args.time.is_none() {
            app.time += passed; // the real time, unless one was given
        }
        // After a pause (asleep, or the window being dragged) the flight goes
        // on from here, not with a leap.
        let moving = app.advance(passed.min(0.1));
        if !app.follow_window()? {
            app.window.wait(Duration::from_millis(250));
            continue;
        }
        // Behind other windows, or with the screen locked, nothing is seen.
        // A script does not care, so that tests can run then too.
        let visible = at_most.is_some() || app.window.is_visible();
        let tier = app.fixed_tier.unwrap_or(if moving { quality.tier() } else { MAX_TIER });
        let scene = app.scene(tier);
        if !worth_drawing(shown.as_ref(), &scene, visible) {
            title.show(app, tier, None, moving);
            let nap = Duration::from_millis(match (visible, moving) {
                (false, _) => 250,
                (true, true) => 4,
                (true, false) => 1000,
            });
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
            let target = GPU_SHARE * 1.0e9 / app.window.refresh_rate();
            quality.update_drawn_at(drawn_at, ns, target as u64);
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

const SCRIPT_KEYS: [(&str, Key); 23] = [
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
                    present(app, tier)?;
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
                present(app, tier)?;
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
/// that has just changed is not presented.
fn present(app: &mut App, tier: u8) -> Result<(), String> {
    for _ in 0..10 {
        app.follow_window()?;
        let scene = app.scene(tier);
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
        Scene { camera, size: (640, 400), features: Features::ALL, tier: 3, time: 1.7e9 }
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
