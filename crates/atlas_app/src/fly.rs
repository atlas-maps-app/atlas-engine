//! `atlas --window`: fly around the globe.
//!
//! Three rules keep it cheap:
//! - A frame is drawn only when it would differ from the one on show. At rest
//!   the program sleeps until something happens; a hidden window draws
//!   nothing.
//! - While the camera moves, the quality tier follows the time the GPU works
//!   on a frame, so that motion stays smooth.
//! - When it has stopped for a moment, one last frame is drawn at the best
//!   tier.
//!
//! Light and shadow on the ground come little by little, with the first pictures: as long as that goes on
//! there is always a next one.
//!
//! With `--script FILE` the input comes from a file instead of a person, time
//! passes in steps of 1/60 s and the tier is fixed: the same script always
//! gives the same pictures. The input still goes through the window system.

mod again;
#[cfg(feature = "internet")]
pub mod internet;
mod measure;
#[cfg(feature = "debug")]
pub mod panel;
#[cfg(feature = "panel")]
pub mod sheet;

// What lies over the picture. (The debug package's panel has a switch for what the other one is for.)
#[cfg(all(feature = "internet", not(feature = "debug")))]
use internet::page as panel;

use crate::cover::{self, Covering};
use crate::ground::{self, Given, Over};
use crate::land::{self, Asked, Earth};
use crate::live::{self, Lights};
use crate::relief::{self, Relief};
use crate::{Args, buildings, harmless, moon_at, names, now, planets_at, save_png, say, stars, stars_at, view_from, whose};
use alloc::string::{String, ToString};
use alloc::{format, vec::Vec};
use atlas_camera::touch::{Finger, Hand};
use atlas_camera::{Camera, FlyConfig, FlyControls, Motion};
use atlas_engine::{Engine, EngineConfig, GpuError, OnTheWay, Settings};
use atlas_frame::adaptive::{Adaptive, Target};
#[cfg(feature = "debug")]
use atlas_frame::pace::Minute;
use atlas_frame::pace::{Choice, Drawn, Pace};
use atlas_frame::{Features, Frame, OutputMode, Sky, scale};
use atlas_gate::Flight;
use atlas_geo::stars::Stars;
use atlas_globe::MAX_TIER;
use atlas_globe::look::{Eyes, aurora_in_sight, exposure_for, light_in_view_with};
use atlas_houses::Houses;
use atlas_measure::FrameStats;
use atlas_names::Names;
use atlas_sys::{Float, Instant, Path, println};
use atlas_window::{Event, Key, Phase, TOUCH_SCREENS, Touch, Window, WindowConfig};
use core::fmt::Write as _;
use core::time::Duration;

pub const KEYS: &str = "\
  W S  A D  R F     forwards/back, left/right, up/down
  arrows            turn and look up/down
  Q E               bank left/right, L levels the horizon
  drag              look around: what is under the pointer stays there
  wheel, pinch      push forwards or back
  shift / control   faster / slower
  , .               turn time back or forward, and with it the sky
  - =               darker, brighter; X lets the exposure follow the light
  1 2 3 4           fix the quality tier, 0 chooses by itself
  5                 all pixels in flight, too, or as many as the GPU does in time
  M O H             Moon, planets, stars on or off
  G T N U C         graticule, atmosphere, northern lights, sun, land on or off
  K I V B Y         lakes, ice, rivers, borders, roads on or off
  P                 names of countries, seas and towns on or off
  J                 light and shadow on the ground on or off
  Z                 buildings on or off, if --buildings says where some are
  home              back to the start
  escape            quit
";

/// Flying around the Earth: the ground decides what is level.
const CONFIG: FlyConfig = FlyConfig { speed_per_altitude: 0.8, min_speed: 5.0, min_altitude: Some(2.0), follow_ground: true };
/// Seconds of the day that pass per second while a time key is held.
const TIME_LAPSE: f64 = 3600.0;
/// The share of the time until the next picture that the GPU may work on one:
/// in flight, and over a camera at rest, where nothing is in a hurry. There too
/// a picture is late only after the first of them.
const GPU_SHARE: (f64, f64) = (0.85, 0.25);
/// Seconds between two pictures of an aurora over a camera at rest. It drifts
/// so slowly that in this time at most 2% of the picture changes by more than
/// two of 255 steps, and that in the worst storm (docs/parts/aurora.md).
const SKY_INTERVAL: f64 = 1.0 / 15.0;
/// After a pause (asleep, or the window being dragged) the flight goes on from
/// where it was, not with a leap, and so do the eyes: seconds that count.
const LONGEST_STEP: f64 = 0.1;
/// So many tiles of light and shadow on the ground come with a picture at the most: 197 KB. The first six are whole faces of
/// the cube, and are all there is to see of it from far away. With 85 pictures all 510 are there.
const SLOPES_AT_ONCE: u32 = 6;
/// And fewer if they would take longer than this. On an Apple M1 Pro it is five or six of them. A small processor does fewer:
/// then more pictures have to come, but none of them comes late.
const SLOPES_TIME: Duration = Duration::from_millis(2);
/// Seconds without motion until the best picture is drawn. It takes a weak phone nearly half a second, for
/// which the next movement would have to wait, and the first time its GPU program has to be made too. Who
/// moves on within this time does not wait for it, and it is so short that nobody misses it for long.
const MOMENT: f64 = 0.3;
/// The longest that one frame may wait for the GPU and the display of a phone. The system may want
/// its window back meanwhile, and asks people whether they want to end a program that has not
/// answered for five seconds.
const PATIENCE: Duration = Duration::from_secs(2);
/// So much earlier than it has to be a picture is with the GPU of a phone, while something moves. A picture shows where
/// a finger was when this began, so the program looks at it as late as it can. With less to spare the GPU would often
/// have nothing to do, for no picture takes it as long as the one before (docs/parts/pace.md).
const IN_TIME: Duration = Duration::from_millis(2);
/// A sun that moved less than this (as a cosine: 0.01 degrees) is the same.
const SAME_SUN: f64 = 1.0 - 1.5e-8;

/// Everything a picture depends on.
#[derive(Clone, Copy, PartialEq)]
struct Scene {
    camera: Camera,
    size: (u32, u32),
    density: f32,
    features: Features,
    tier: u8,
    /// How large the world is drawn against the picture ([`Frame::scale`]).
    scale: f32,
    /// Unix time, which places the sun and the Moon.
    time: f64,
    /// Seconds, which move the aurora.
    sky: f64,
    exposure: f32,
    /// See [`App::news`].
    news: u64,
    /// How many tiles of light and shadow on the ground it is out of. 0: of all, or there are none.
    slopes: u32,
    /// It is drawn as one of many, each of another place. That is all but the same picture.
    in_motion: bool,
    /// Which one of all that the panel has looked like is over it.
    #[cfg(feature = "panel")]
    panel: u64,
}

/// What a look around found.
#[derive(Clone, Copy)]
struct Seen {
    /// The eyes are still getting used to the light.
    adapting: bool,
    /// The aurora is on and would show in the picture.
    aurora: bool,
}

struct App<'a> {
    args: &'a Args,
    window: Window,
    engine: Engine,
    controls: FlyControls,
    /// What fingers do on the screen, where there are screens for that.
    hands: [Hand; TOUCH_SCREENS],
    /// Whether they have moved the camera since the last look. That may be over by now.
    went: [bool; TOUCH_SCREENS],
    /// When the last thing was that they did since the last look, in seconds as the system says it. 0: nothing.
    touched: [f64; TOUCH_SCREENS],
    camera: Camera,
    features: Features,
    /// There while its part is on, as the engine's share of it is.
    earth: Option<Earth>,
    /// Changes when more of the land is there than the last picture shows.
    news: u64,
    /// The same for what covers it, or for photos of the ground.
    covered: u64,
    /// Likewise.
    names: Option<Names>,
    /// Likewise.
    stars: Option<Stars>,
    /// There until the engine has all of it.
    relief: Option<Relief>,
    /// There if somebody named a file with it.
    covering: Option<Covering>,
    /// There while its part is on.
    houses: Option<Houses>,
    /// The ground, if it has a surface.
    ground: Option<Given>,
    /// `None`: the controller chooses.
    fixed_tier: Option<u8>,
    /// How large the world is drawn against the picture, always. `None`: in flight as large as the GPU does it in time, and at
    /// rest with all pixels.
    fixed_scale: Option<f32>,
    /// How large it is in the picture on show, against the picture: in width and height, from a half to 1.
    scale_on_show: f64,
    /// False when the GPU could not make what enlarges a world that is drawn smaller.
    enlarges: bool,
    /// Unix time shown, which places the sun, the Moon and all else in the sky, and how far keys have moved
    /// it from the one that it is.
    time: f64,
    moved: f64,
    /// How far the clock has leapt since the program began, where a script says that it has.
    leapt: f64,
    /// On a phone, for the next time ([`again`]): the parts that somebody wants to see, whether they
    /// could be had or not.
    wanted: Features,
    /// The aurora's own time. It drifts at its own pace also when the sun is
    /// told to stand still or to hurry.
    sky: f64,
    /// How strong it is, and whoever is asked for that.
    lights: Lights,
    kp: f32,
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
    /// The size of the picture for which the GPU could not make the table that the air comes out of, or the image that northern lights
    /// do. For another one, or another surface, it is asked anew, and after the key that switches the air.
    no_table_at: Option<(u32, u32)>,
    /// When the program did, for its log to say how long people waited for the first picture.
    began: Instant,
    /// Frames shown so far.
    drawn: u64,
    #[cfg(feature = "panel")]
    panel: panel::Panel,
}

fn toggle(features: Features, part: Features) -> Features {
    if features.contains(part) { features.without(part) } else { features.with(part) }
}

/// The names are on while there are some. (Whether a picture is the one on show is told by what is on.)
fn named(features: Features, names: Option<&Names>) -> Features {
    if names.is_some() { features.with(Features::NAMES) } else { features.without(Features::NAMES) }
}

/// The stars likewise.
fn starry(features: Features, stars: Option<&Stars>) -> Features {
    if stars.is_some() { features.with(Features::STARS) } else { features.without(Features::STARS) }
}

/// Light and shadow likewise.
fn shaded(features: Features, relief: Option<&Relief>) -> Features {
    if relief.is_some() { features.with(Features::RELIEF) } else { features.without(Features::RELIEF) }
}

/// And the buildings.
fn built(features: Features, houses: Option<&Houses>) -> Features {
    if houses.is_some() { features.with(Features::BUILDINGS) } else { features.without(Features::BUILDINGS) }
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

/// As [`App::covers`], for whoever has the parts of it in hand.
fn covers<'a>(covering: &'a mut Option<Covering>, has_land: bool, ground: &'a mut Option<Given>) -> Option<&'a mut Covering> {
    if has_land { covering.as_mut() } else { ground.as_mut()?.photos.as_mut() }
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
            Event::Touch(touched) => self.touch(touched.touch()),
            Event::FocusLost => {
                self.controls.release_all();
                self.hands = Default::default();
                self.time_keys = [false; 2];
                #[cfg(feature = "panel")]
                self.panel.sheet.let_go();
            }
            Event::Resized { .. } => {} // `follow_window` looks at the size itself
            Event::CloseRequested => self.quit = true,
        }
    }

    fn touch(&mut self, Touch { finger: id, phase, x, y, time }: Touch) {
        let picture = self.size_in_points();
        let (x, y) = self.in_the_picture((x, y));
        #[cfg(feature = "panel")]
        if self.is_on_the_sheet(id, phase, (x, y), time) {
            return;
        }
        let finger = Finger { id, x, y, time };
        self.touched = [time; TOUCH_SCREENS];
        let over = Over { given: self.ground.as_ref(), size: self.engine.size() };
        for (hand, went) in self.hands.iter_mut().zip(&mut self.went) {
            let before = self.camera;
            match phase {
                Phase::Down => hand.down_over(&over, &mut self.camera, picture, finger),
                Phase::Moved => hand.moved(finger),
                Phase::Up => hand.up_over(&over, &mut self.camera, picture, finger),
                Phase::Cancelled => hand.release(),
            }
            *went |= self.camera != before;
        }
    }

    /// A finger did something at this place of the picture, in points, and at this time. Whether that is one of the sheet that lies over it. If it
    /// has pressed something there, that is done.
    #[cfg(feature = "panel")]
    fn is_on_the_sheet(&mut self, id: u32, phase: Phase, (x, y): (f64, f64), time: f64) -> bool {
        let (size, points) = (self.engine.size(), self.size_in_points());
        if points.0 <= 0.0 || points.1 <= 0.0 {
            return false;
        }
        let at = (x * f64::from(size.0) / points.0, y * f64::from(size.1) / points.1);
        let (density, time) = (f64::from(size.0) / points.0, when(Instant::now(), time));
        let Some(pressed) = self.panel.sheet.takes(id, phase, at, density, time) else { return false };
        if let Some(what) = pressed {
            panel::act(self, what);
        }
        true
    }

    fn command(&mut self, key: Key) {
        let before = self.features;
        match key {
            Key::Digit0 => self.fixed_tier = None,
            Key::Digit1 | Key::Digit2 | Key::Digit3 | Key::Digit4 => {
                let tier = [Key::Digit1, Key::Digit2, Key::Digit3, Key::Digit4].iter().position(|k| *k == key).unwrap_or(0);
                self.fixed_tier = Some((tier as u8).min(MAX_TIER));
            }
            Key::Digit5 => self.fixed_scale = if self.fixed_scale.is_none() { Some(1.0) } else { None },
            Key::G => self.features = toggle(self.features, Features::GRATICULE),
            Key::T => (self.features, self.no_table_at) = (toggle(self.features, Features::ATMOSPHERE), None),
            Key::N => self.features = toggle(self.features, Features::AURORA),
            Key::U => self.features = toggle(self.features, Features::SUN),
            Key::M => self.features = toggle(self.features, Features::MOON),
            Key::O => self.features = toggle(self.features, Features::PLANETS),
            Key::H => self.toggle_stars(),
            Key::C => self.toggle_ground(Features::LAND),
            Key::K => self.toggle_ground(Features::LAKES),
            Key::I => self.toggle_ground(Features::ICE),
            Key::V => self.toggle_ground(Features::RIVERS),
            Key::B => self.toggle_ground(Features::BORDERS),
            Key::Y => self.toggle_ground(Features::ROADS),
            Key::P => self.toggle_names(),
            Key::J => self.toggle_relief(),
            Key::Z => self.toggle_houses(),
            Key::X => match self.fixed_exposure.take() {
                // The eyes go on from what is on show.
                Some(fixed) => self.eyes = Eyes::used_to(fixed),
                None => self.fixed_exposure = Some(self.eyes.exposure()),
            },
            Key::Minus | Key::Equal => {
                let now = self.fixed_exposure.unwrap_or(self.eyes.exposure());
                let changed = if key == Key::Minus { now * 0.5 } else { now * 2.0 };
                self.fixed_exposure = Some(changed.clamp(1.0e-3, 1.0e7));
            }
            Key::Home => self.camera = self.args.camera(),
            Key::Escape => self.quit = true,
            _ => {}
        }
        if self.window.is_handheld() {
            let switched = before.0 ^ self.features.0;
            self.wanted = Features(self.wanted.0 & !switched | self.features.0 & switched);
        }
        if before != self.features {
            if let Err(why) = self.get_ready_for_houses() {
                crate::complain("the first building in sight may come late", &why);
            }
        }
    }

    /// The land, or what is on it. Off, nothing of it is left in anybody's memory; on, its
    /// file is read again. (All of the ground is in one buffer of the GPU, so it goes and comes
    /// as a whole. What is on the land comes back with it as it was.)
    fn toggle_ground(&mut self, part: Features) {
        let mut wanted = toggle(self.features, part);
        loop {
            // The files come first. If they are of no use, nothing has been given up for them.
            let new = match land::load(self.args, wanted, Asked::ByKey(part)) {
                Ok(new) => new,
                Err(why) => return crate::complain("the ground stays as it is", &why),
            };
            if self.drop_land().is_err() {
                return; // the GPU does not come to an end: all stays as it is, and so do the keys
            }
            let Some((earth, corners)) = new else { break };
            let Err(why) = self.engine.set_land(Some(&corners)) else {
                self.earth = Some(earth);
                break;
            };
            let new_on_it = land::name(part).filter(|_| wanted.contains(part));
            crate::complain(&format!("no {}", new_on_it.unwrap_or("land")), &why.to_string());
            if new_on_it.is_none() {
                break;
            }
            wanted = wanted.without(part); // as it was, for which there was room
        }
        self.features = land::present(wanted, self.earth.as_ref());
    }

    /// The names, likewise: off, nothing of them is left, and on, their files are read again.
    fn toggle_names(&mut self) {
        let new = if self.names.is_some() { Ok(None) } else { names::load(self.args).map(Some) };
        let given = new.and_then(|new| {
            self.engine.set_names(new.as_ref().map(|(_, words)| words)).map_err(|e| e.to_string())?;
            let mut names = new.map(|(names, _)| names);
            Given::carry(self.ground.as_ref(), names.as_mut());
            Ok(names)
        });
        match given {
            Ok(names) => (self.features, self.names) = (named(self.features, names.as_ref()), names),
            // (Switched on, there were none. Off, the GPU does not come to an end with them.)
            Err(why) => crate::complain("the names stay as they are", &why),
        }
    }

    /// The stars, likewise.
    fn toggle_stars(&mut self) {
        let new = match self.stars {
            Some(_) => self.engine.set_stars(None).map(|()| None).map_err(|e| e.to_string()),
            None => stars::load(self.args, &mut self.engine).map(Some),
        };
        match new {
            Ok(new) => (self.features, self.stars) = (starry(self.features, new.as_ref()), new),
            Err(why) => crate::complain("the stars stay as they are", &why),
        }
    }

    /// Light and shadow on the ground, likewise. On, they come little by little, as they did at the start.
    fn toggle_relief(&mut self) {
        let new = match self.features.contains(Features::RELIEF) {
            true => self.engine.set_relief(None).map(|()| None).map_err(|e| e.to_string()),
            false => relief::load(self.args, SLOPES_AT_ONCE, Duration::ZERO, &mut self.engine).map(Some),
        };
        match new {
            Ok(relief) => (self.features, self.relief) = (shaded(self.features, relief.as_ref()), relief),
            Err(why) => crate::complain("light and shadow stay as they are", &why),
        }
    }

    /// Gives the engine what the next picture may bring along of them, or as much of it as can be done in `time`.
    fn feed(&mut self, time: Duration) -> Result<(), String> {
        let Some(relief) = &mut self.relief else { return Ok(()) };
        if let Err(why) = relief.feed(time, &mut self.engine) {
            // Only now is the tile looked at that something is wrong with.
            crate::complain("no relief", &why);
            self.engine.set_relief(None).map_err(|e| e.to_string())?;
            (self.features, self.relief) = (shaded(self.features, None), None);
        } else if relief.is_done() {
            self.relief = None; // and with it the file, and all that was unpacked
        }
        Ok(())
    }

    /// The buildings, likewise.
    fn toggle_houses(&mut self) {
        let new = match self.houses {
            Some(_) => buildings::take_away(&mut self.engine).map(|()| None),
            None => buildings::load(self.args, &mut self.engine).map(Some),
        };
        match new {
            Ok(new) => (self.features, self.houses) = (built(self.features, new.as_ref()), new),
            Err(why) => crate::complain("the buildings stay as they are", &why),
        }
    }

    /// How well a flight is drawn as it begins. Of a phone's GPU nobody knows anything yet: a picture that takes
    /// it too long would be the first thing that people see of it.
    fn first_tier(&self) -> u8 {
        if self.window.is_handheld() && !self.args.tier_given { 0 } else { self.args.tier.min(MAX_TIER) }
    }

    /// Has the programs made that a picture with buildings needs, in a flight as it begins and at rest. That takes a moment,
    /// but not one in which somebody flies towards the first of them.
    fn get_ready_for_houses(&mut self) -> Result<(), String> {
        let Some(houses) = &self.houses else { return Ok(()) };
        let at = atlas_geo::ecef_to_geodetic(houses.somewhere());
        let above = atlas_geo::Geodetic { height: at.height + 500.0, ..at };
        let camera = Camera::from_geodetic(above, 0.0, -core::f64::consts::FRAC_PI_2, 0.0, self.camera.fov_y);
        for (tier, in_motion) in [(self.first_tier(), true), (MAX_TIER, false)] {
            let scene = Scene { camera, ..self.scene(tier, Seen { adapting: false, aurora: false }, in_motion) };
            self.build(&scene, None)?.map_err(|e| e.to_string())?;
            let mut ready = self.engine.prepare(&self.frame);
            if ready.as_ref().is_err_and(|why| self.draws_all_pixels(why)) {
                self.build(&Scene { scale: 1.0, ..scene }, None)?.map_err(|e| e.to_string())?;
                ready = self.engine.prepare(&self.frame);
            }
            match ready {
                // (The first picture finds that out as well, and says so.)
                Err(_) if self.engine.lacks_table() => return Ok(()),
                result => result.map_err(|e| e.to_string())?,
            };
        }
        Ok(())
    }

    /// Whether the GPU could not make what enlarges a smaller world. Then it is not asked again: from now on every picture has all pixels.
    fn draws_all_pixels(&mut self, why: &GpuError) -> bool {
        let is_so = crate::draws_all_pixels(why, &mut self.frame);
        self.enlarges &= !is_so;
        is_so
    }

    /// Has the programs made, and the image, that a picture like this one needs when its world is drawn smaller. Else they would be
    /// made when the first movement begins to be late, and it would stand still for that. False if not even the picture with
    /// all pixels can be had: [`draw`](Self::draw) knows what to do then, and what is missing is not what enlarges. But if that is the
    /// table of the air the picture does without, here as there: it is not asked for twice.
    fn get_ready_to_enlarge(&mut self, scene: &mut Scene) -> Result<bool, String> {
        for scale in [1.0, scale::SMALLEST] {
            let ready = self.build(&Scene { scale, ..*scene }, None)?;
            #[cfg(feature = "panel")]
            self.panel.sheet.put(&mut self.frame);
            match ready.and_then(|()| self.engine.prepare(&self.frame)) {
                Err(why) if scale == 1.0 => {
                    let Some(features) = self.does_without_a_table(&why, scene.features) else { return Ok(false) };
                    scene.features = features;
                    return self.get_ready_to_enlarge(scene);
                }
                Err(why) if self.draws_all_pixels(&why) => {}
                result => drop(result.map_err(|e| e.to_string())?),
            }
        }
        Ok(true)
    }

    /// If it was the table of the air that the GPU could not make, or the image of northern lights: says so, and what there is to draw
    /// without them.
    fn does_without_a_table(&mut self, why: &GpuError, features: Features) -> Option<Features> {
        if !self.has_table() || !self.engine.lacks_table() {
            return None;
        }
        self.no_table_at = Some(self.engine.size());
        let without = self.engine.parts(features, false);
        crate::without_a_table(why, features.without(without));
        Some(without)
    }

    fn drop_land(&mut self) -> Result<(), String> {
        self.engine.set_land(None).map_err(|e| e.to_string())?;
        self.earth = None;
        self.features = self.features.without(Features::LAND);
        Ok(())
    }

    fn poll(&mut self) {
        self.window.poll(|e| self.events.push(e));
        for i in 0..self.events.len() {
            self.handle(self.events[i]);
        }
        self.events.clear();
        if let Some(Earth::World(world)) = &mut self.earth {
            self.news = world.look();
        }
        if let Some(covering) = covers(&mut self.covering, self.earth.is_some(), &mut self.ground) {
            self.covered = covering.news();
        }
    }

    /// What covers the land, while there is some, or photos on a ground with a surface. (Without land no picture takes what is on its way,
    /// and nobody has to wait for it. And it is never both, for a ground with a surface has no land.)
    fn covers(&self) -> Option<&Covering> {
        let on_land = self.covering.as_ref().filter(|_| self.earth.is_some());
        on_land.or_else(|| self.ground.as_ref()?.photos.as_ref())
    }

    /// Whether more of the land is on its way.
    fn is_waiting(&self) -> bool {
        matches!(&self.earth, Some(Earth::World(world)) if world.is_waiting()) || self.covers().is_some_and(Covering::is_waiting)
    }

    /// How long nobody has to look whether more of the land has come.
    fn nap(&self) -> Duration {
        let nap = if let Some(Earth::World(world)) = &self.earth { world.nap() } else { Duration::MAX };
        self.covers().map_or(nap, |covering| covering.nap().min(nap))
    }

    /// Lets `dt` seconds pass. Returns whether anything is in motion.
    fn advance(&mut self, dt: f64) -> bool {
        let picture = self.size_in_points();
        let over = Over { given: self.ground.as_ref(), size: self.engine.size() };
        let mut moving = !self.controls.is_still();
        if moving {
            self.controls.step_over(&over, &mut self.camera, &CONFIG, dt);
        }
        if TOUCH_SCREENS != 0 {
            for (hand, went) in self.hands.iter_mut().zip(&mut self.went) {
                // (A stroke that came and went while a picture was being drawn is no rest.)
                moving |= core::mem::take(went) || !hand.is_still();
                hand.step_over(&over, &mut self.camera, picture, dt);
            }
        }
        // (The options and a key can put it anywhere, too.)
        self.camera.lift(&over);
        let flow = self.time_keys[1] as i32 - self.time_keys[0] as i32;
        let moved = flow as f64 * TIME_LAPSE * dt;
        self.time += moved;
        self.moved += moved;
        moving || flow != 0
    }

    /// Rebuilds the swapchain when the window has another size, and goes with the system where it
    /// gives and takes what there is to draw on. Returns whether there is anything.
    fn follow_window(&mut self) -> Result<bool, String> {
        let (engine, no_table_at) = (&mut self.engine, &mut self.no_table_at);
        let there = self.window.follow_surface(|surface| match surface {
            None => engine.detach_surface(),
            Some(surface) => {
                *no_table_at = None;
                engine.attach_surface(surface)
            }
        });
        let size = self.window.size();
        if !there.map_err(|e| e.to_string())? || size.0 == 0 || size.1 == 0 {
            return Ok(false);
        }
        if self.window.is_handheld() {
            self.hold_upright(size);
        } else if size != self.engine.size() {
            self.engine.resize(size.0, size.1).map_err(|e| e.to_string())?;
        }
        Ok(true)
    }

    /// Keeps the angle of view what it should be ([`angle_along`]).
    fn hold_upright(&mut self, size: (u32, u32)) {
        let fov_y = angle_along(self.args, size);
        if self.camera.fov_y != fov_y {
            self.camera.fov_y = fov_y;
            // What the fingers hold they took hold of in another picture.
            self.hands = Default::default();
        }
    }

    /// Where in the picture this place of the window is, in points. It is the same, unless the system
    /// stretches the picture to the size of its window ([`Engine::size`]), in each direction by itself.
    ///
    /// In a picture for an old driver both have the same share, but for the rounding. In the moment
    /// between the window's turn and the picture's they have not: what people see then is the picture
    /// from before in a window of another shape.
    fn in_the_picture(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let ((width, height), (there_x, there_y)) = (self.engine.size(), self.window.size());
        let share = |drawn: u32, there: u32| if drawn == 0 || there == 0 { 1.0 } else { f64::from(drawn) / f64::from(there) };
        (x * share(width, there_x), y * share(height, there_y))
    }

    /// The size of the picture.
    fn size_in_points(&self) -> (f64, f64) {
        self.in_the_picture(self.window.size_in_points())
    }

    fn density(&self) -> f32 {
        self.args.density.unwrap_or(self.window.density() as f32)
    }

    fn exposure(&self) -> f32 {
        self.fixed_exposure.unwrap_or(self.eyes.exposure())
    }

    /// Looks around for `dt` seconds, in which the eyes adapt to the light.
    fn look_around(&mut self, dt: f64) -> Seen {
        let mut view = view_from(self.camera, self.engine.size(), self.density(), self.time, 1.0);
        let light = || light_in_view_with(&view, self.features, moon_at(self.features, self.time));
        let adapting = self.fixed_exposure.is_none() && self.eyes.adapt(exposure_for(light()), dt);
        view.exposure = self.exposure();
        self.no_table_at = self.no_table_at.filter(|size| *size == self.engine.size());
        // (Where a GPU can have none nothing of them moves, and nobody has to know how strong they are.)
        let wanted = self.engine.parts(self.features, self.has_table()).contains(Features::AURORA);
        self.kp = self.lights.look(wanted, self.time, self.sky);
        let aurora = wanted && aurora_in_sight(&view, self.kp, self.engine.output());
        Seen { adapting, aurora }
    }

    /// Whether the air may come out of a table, and northern lights out of an image, as far as this GPU has said.
    fn has_table(&self) -> bool {
        self.no_table_at.is_none()
    }

    /// The picture to draw: what is on, less an aurora that cannot be seen anyway, and what this GPU makes of the rest.
    fn scene(&self, tier: u8, seen: Seen, in_motion: bool) -> Scene {
        let features = if seen.aurora { self.features } else { self.features.without(Features::AURORA) };
        let features = self.engine.parts(features, self.has_table());
        Scene {
            camera: self.camera,
            size: self.engine.size(),
            density: self.density(),
            features,
            tier,
            scale: self.fixed_scale.filter(|_| self.enlarges).unwrap_or(1.0),
            time: self.time,
            sky: self.sky,
            exposure: self.exposure(),
            news: self.news + self.covered,
            slopes: self.relief.as_ref().map_or(0, Relief::given),
            in_motion,
            #[cfg(feature = "panel")]
            panel: self.panel.sheet.changes(),
        }
    }

    /// Makes the frame that shows it. `is_all`: not before all of the land is there that is in the picture. `None`: nobody
    /// is going to draw the frame, and nothing is read for it. The inner result is as [`land::build`] says.
    fn build(&mut self, scene: &Scene, is_all: Option<bool>) -> Result<Result<(), GpuError>, String> {
        let view = view_from(scene.camera, scene.size, scene.density, scene.time, scene.exposure);
        if let (Some(covering), Some(is_all)) = (covers(&mut self.covering, self.earth.is_some(), &mut self.ground), is_all) {
            covering.bring(&mut self.engine, &view.of_the_world(scene.scale), is_all)?;
        }
        let settings = Settings { features: scene.features, tier: scene.tier, output: self.engine.output() };
        let planets = planets_at(scene.features, scene.time);
        let shown = atlas_engine::Scene {
            sky: Sky { kp: self.kp, seconds: scene.sky },
            land: None, // it is in `earth`
            names: self.names.as_ref(),
            houses: self.houses.as_ref(),
            ground: self.ground.as_ref().map(|it| &it.ground),
            moon: moon_at(scene.features, scene.time),
            planets: planets.as_slice().as_flattened(),
            stars: stars_at(scene.features, self.stars.as_ref(), scene.time),
            relief: self.engine.relief(),
            cover: self.covering.is_some(),
            photos: self.ground.as_ref().is_some_and(|it| it.photos.is_some()),
            // (On a phone a rest has the program of the flights around it. To make another one for what is in
            // sight here would hold up the next stroke, and save the GPU 0.2 % of its work.)
            in_motion: scene.in_motion || self.window.is_handheld(),
        };
        let (earth, engine, frame) = (self.earth.as_mut(), &mut self.engine, &mut self.frame);
        frame.scale = scene.scale;
        match is_all {
            Some(is_all) => land::build(earth, engine, frame, &view, shown, &settings, is_all),
            None => land::sketch(earth, engine, frame, &view, shown, &settings).map(Ok),
        }
    }

    /// `is_all`: as above.
    fn draw(&mut self, scene: &Scene, is_all: bool) -> Result<FrameStats, String> {
        let begin = Instant::now();
        let ready = self.build(scene, Some(is_all))?;
        let built = begin.elapsed().as_nanos() as u64;
        #[cfg(feature = "panel")]
        self.panel.sheet.put(&mut self.frame);
        // (What a phone's GPU is late for may be corners that have just come.)
        let mut stats = match ready.and_then(|()| self.engine.render(&self.frame)) {
            Err(why @ GpuError::SurfaceLost) if self.window.is_handheld() => {
                // The window goes, and has not said so yet, or it was taken for something else for
                // a moment. Either way there will be another surface, but not for ever.
                self.engine.detach_surface().map_err(|e| e.to_string())?;
                if !self.window.surface_lost(format_args!("{why}")) {
                    return Err(why.to_string());
                }
                return Ok(FrameStats::default());
            }
            // Nothing is lost. But the system may have said something meanwhile, and wait.
            Err(why @ GpuError::Timeout) if self.window.is_handheld() => {
                crate::complain("a picture is late", &why.to_string());
                return Ok(FrameStats::default());
            }
            Err(GpuError::NoDepth) => {
                crate::complain("no buildings", "the GPU could not make what it needs for them in a window of this size");
                buildings::take_away(&mut self.engine)?;
                (self.features, self.houses) = (self.features.without(Features::BUILDINGS), None);
                return Ok(FrameStats::default()); // as below
            }
            Err(why) if self.draws_all_pixels(&why) => return self.draw(&Scene { scale: 1.0, ..*scene }, is_all),
            Err(GpuError::NoTarget) if self.earth.is_some() => {
                crate::complain("no land", "the GPU could not make what it needs in a window of this size");
                self.drop_land()?;
                return Ok(FrameStats::default()); // nothing is on show; the next round draws the globe
            }
            Err(why) => match self.does_without_a_table(&why, scene.features) {
                Some(features) => return self.draw(&Scene { features, ..*scene }, is_all),
                None => return Err(why.to_string()),
            },
            Ok(stats) => stats,
        };
        stats.cpu_build_ns = built;
        if self.drawn == 0 && stats.presents > 0 && self.window.is_handheld() {
            let (after, (programs, took)) = (self.began.elapsed().as_millis(), self.engine.programs_heard_of());
            say(format_args!(
                "the first picture is on its way after {after} ms, and {programs} programs took {} of them",
                took.as_millis()
            ));
        }
        self.drawn += stats.presents as u64;
        if stats.presents > 0 {
            self.scale_on_show = self.frame.share();
        }
        Ok(stats)
    }
}

/// Whether `new` would look like `old`. The sun may move a little: with the
/// real time running, a still view is redrawn every few seconds. So may an
/// aurora, for a moment. And another tier is another picture only if something in it goes by
/// that: out of a table the air is the same in all of them. A world that was drawn smaller while something
/// moved is drawn with all pixels when it rests, and not before.
fn looks_the_same(old: &Scene, new: &Scene) -> bool {
    let sun = |s: &Scene| atlas_geo::sun::sun_direction_ecef(s.time);
    let but_these = |s: &Scene| Scene { time: 0.0, sky: 0.0, tier: 0, scale: 1.0, in_motion: false, ..*s };
    // (What a display is like has no say in it, so any will do.)
    let program = |s: &Scene| atlas_globe::pipeline_key(s.features, s.tier, OutputMode::SdrSrgb);
    but_these(old) == but_these(new)
        && (old.scale == new.scale || new.in_motion)
        && program(old) == program(new)
        && (old.time == new.time || sun(old).dot(sun(new)) > SAME_SUN)
        && !(new.features.contains(Features::AURORA) && (new.sky - old.sky).abs() >= SKY_INTERVAL)
}

/// Whether to draw `new` now: not when nobody can see it (once there is a
/// picture at all), and not when it is on show already.
fn worth_drawing(shown: Option<&Scene>, new: &Scene, visible: bool) -> bool {
    shown.is_none_or(|old| visible && !looks_the_same(old, new))
}

/// The angle of view from the lower edge of the picture to the upper one, on a device that people
/// turn around: the one that was asked for is that of the shorter side. So nothing gets larger or
/// smaller when it is turned, and what fits into the picture still does.
fn angle_along(args: &Args, (width, height): (u32, u32)) -> f64 {
    let sides = f64::from(height) / f64::from(width.min(height).max(1));
    2.0 * Float::atan(Float::tan(args.fov.to_radians() * 0.5) * sides)
}

pub fn run(args: &Args) -> Result<(), String> {
    let began = Instant::now();
    let script = match &args.script {
        Some(path) => Some(parse_script(&script(path)?)?),
        None => None,
    };
    #[cfg(feature = "debug")]
    let how_the_last_failed = atlas_window::debug::last_start_failed();
    let mut window = Window::open(&WindowConfig {
        title: "Atlas",
        width: args.width,
        height: args.height,
        high_density: args.high_density,
        take_focus: script.is_none(),
    })
    .map_err(|e| e.to_string())?;
    #[cfg(feature = "debug")]
    if let Some(how) = &how_the_last_failed {
        if panel::failed::shows(&mut window, how)? {
            return Ok(());
        }
    }
    let mut engine = engine_for(&mut window, args)?;
    if window.is_handheld() {
        // Whatever goes wrong from here on, its log says on what.
        introduce(args, &window, &engine);
        engine.tell_of_programs(crate::tells_of_a_program);
    }
    let (Flight { moved, exposure: fixed_exposure, parts, tier: fixed_tier, scale, .. }, mut camera) = again::start(&window, args);
    let wanted = Features(parts);
    let covering = cover::give(args.cover.as_ref(), cover::IN_FLIGHT, &mut engine)?;
    let earth = land::give(args, wanted, &mut engine)?;
    #[cfg(feature = "panel")]
    if window.is_handheld() {
        engine.set_panel(true).map_err(|e| e.to_string())?;
    }
    let mut names = names::give(args, wanted, &mut engine)?;
    let stars = stars::give(args, wanted, &mut engine)?;
    let houses = buildings::give(args, wanted, &mut engine)?;
    let ground = ground::give(args, wanted, cover::PHOTOS_IN_FLIGHT, &mut engine)?;
    Given::carry(ground.as_ref(), names.as_mut());
    // (If pictures are measured, all of them are to have the same to do: the first one brings all of it along.)
    let measures = window.is_handheld() && args.measure;
    let (at_once, given) = if measures { (u32::MAX, Duration::MAX) } else { (SLOPES_AT_ONCE, Duration::ZERO) };
    let relief = relief::give(args, wanted, at_once, given, &mut engine)?;
    let sky = args.time.unwrap_or_else(now);
    let time = sky + moved;
    if window.is_handheld() {
        engine.set_frame_timeout(PATIENCE);
        if window.waits_without_a_limit() {
            engine.wait_for_images_without_a_limit();
        }
        camera.fov_y = angle_along(args, engine.size());
    }
    // Nobody waits in the dark for their eyes when the window opens by night.
    let first_view = view_from(camera, engine.size(), 1.0, time, 1.0);
    let first_light = exposure_for(light_in_view_with(&first_view, wanted, moon_at(wanted, time)));
    let mut app = App {
        args,
        window,
        engine,
        controls: FlyControls::default(),
        hands: Default::default(),
        went: Default::default(),
        touched: Default::default(),
        camera,
        features: built(starry(named(land::present(wanted, earth.as_ref()), names.as_ref()), stars.as_ref()), houses.as_ref()),
        earth,
        news: 0,
        covered: 0,
        names,
        stars,
        relief,
        covering,
        houses,
        ground,
        fixed_tier,
        fixed_scale: scale,
        scale_on_show: 1.0,
        enlarges: true,
        time,
        moved,
        leapt: 0.0,
        wanted,
        sky,
        lights: Lights::new(args),
        kp: args.kp,
        fixed_exposure,
        eyes: Eyes::used_to(first_light),
        time_keys: [false; 2],
        quit: false,
        events: Vec::with_capacity(64),
        input_seen: 0,
        frame: Frame::new(),
        no_table_at: None,
        began,
        drawn: 0,
        #[cfg(feature = "panel")]
        panel: panel::Panel::new(),
    };
    app.features = shaded(app.features, app.relief.as_ref());
    app.get_ready_for_houses()?;
    match script {
        Some(steps) => play(&mut app, &steps)?,
        None => {
            if !app.window.is_handheld() {
                say(format_args!("Atlas on {}\n\n{KEYS}", harmless(app.engine.device().name())));
            }
            if measures {
                measure::everything(&mut app)?;
            } else {
                interactive(&mut app, Until::Closed, Duration::ZERO)?;
            }
        }
    }
    drop(app);
    // Test builds watch the order of Vulkan calls, teardown included.
    if atlas_engine::CALL_TRACING {
        say(format_args!("the order of Vulkan calls was watched"));
    }
    let broken = atlas_engine::take_order_violations();
    if broken.is_empty() { Ok(()) } else { Err(format!("Vulkan calls out of order: {}", broken.join("; "))) }
}

/// The engine for what there is to draw into.
fn engine_for(window: &mut Window, args: &Args) -> Result<Engine, String> {
    let made_for = |surface| {
        let size_and_rest = EngineConfig::offscreen(args.width, args.height, args.output, args.vulkan.as_deref());
        Engine::new(&EngineConfig { surface: Some(surface), ..size_and_rest })
    };
    let mut made = made_for(window.surface());
    // On a phone the system may take the window back while the engine is being made. Then it is made
    // for the one that comes next.
    let blames_the_window = |why| matches!(why, GpuError::SurfaceLost | GpuError::Vk { call: "vkCreateAndroidSurfaceKHR", .. });
    let mut quit = false;
    while window.is_handheld() && !quit {
        let Some(why) = made.as_ref().err().filter(|why| blames_the_window(**why)) else { break };
        if !window.surface_lost(format_args!("{why}")) {
            break;
        }
        window.wait(Duration::from_millis(250));
        window.poll(|event| quit |= event == Event::CloseRequested);
        window.follow_surface(|surface| {
            let Some(surface) = surface else { return Ok(()) };
            made = made_for(surface);
            made.as_ref().map(drop).map_err(|why| why.to_string())
        })?;
    }
    made.map_err(|why| why.to_string())
}

/// Says what this runs on, for whoever reads the log of a phone that nobody here has seen.
fn introduce(args: &Args, window: &Window, engine: &Engine) {
    let device = engine.device();
    let [major, minor, patch] = [device.api_version >> 22 & 0x7f, device.api_version >> 12 & 0x3ff, device.api_version & 0xfff];
    let (vendor, driver) = (device.vendor, device.driver_version);
    say(format_args!("Atlas on {}, Vulkan {major}.{minor}.{patch}, driver {driver:#x} of {vendor:#x}", harmless(device.name())));
    let ((width, height), made) = (engine.size(), engine.swapchain());
    let density = args.density.unwrap_or(window.density() as f32);
    say(format_args!("{width} x {height} at {density} pixels to a point, {:.0} Hz, {made:?}", window.refresh_rate()));
    say(format_args!("the GPU's clock has {} bits and ticks every {} ns", device.timestamp_bits, device.timestamp_period));
}

/// What the loop did, for scripts to tell.
#[derive(Default)]
struct Ran {
    /// Rounds that it began by itself, with a new picture or without: few, if
    /// it sleeps when it can.
    rounds: u32,
    /// Rounds that began because something happened, if only that the pointer
    /// moved over the window.
    woken: u32,
    /// The tiers of the first and of the last picture.
    tiers: (u8, u8),
    /// The smallest scale of the world that there was, and that of the last picture.
    scales: (f64, f64),
}

/// The nanoseconds the GPU may work on a picture.
fn time_for_a_picture(flying: bool, refresh_interval: f64) -> u64 {
    let seconds = if flying { GPU_SHARE.0 * refresh_interval } else { GPU_SHARE.1 * refresh_interval.max(SKY_INTERVAL) };
    (seconds * 1.0e9) as u64
}

/// And when a picture is late. At rest that is much more than it should take: with
/// so little to do a GPU slows down, and that is no reason for worse pictures.
fn target(flying: bool, refresh_interval: f64) -> Target {
    let until_the_next = if flying { refresh_interval } else { refresh_interval.max(SKY_INTERVAL) };
    Target { work_ns: time_for_a_picture(flying, refresh_interval), late_ns: (GPU_SHARE.0 * until_the_next * 1.0e9) as u64 }
}

/// How long the loop of the program goes on.
#[derive(Clone, Copy)]
enum Until {
    /// Until the window is closed.
    Closed,
    /// (Scripts.) Until so much time has passed.
    Passed(Duration),
    /// (Scripts.) Until there is nothing new to draw. Then this key is pressed, and it goes on until
    /// there is nothing new once more.
    AtRestAfter(Key),
}

/// The loop of the program. The round before the first was `pause` ago.
fn interactive(app: &mut App, until: Until, pause: Duration) -> Result<Ran, String> {
    /// So long a script waits for a picture to come to rest.
    const PATIENCE: Duration = Duration::from_secs(60);
    let at_most = match until {
        Until::Closed => None,
        Until::Passed(time) => Some(time),
        Until::AtRestAfter(_) => Some(PATIENCE),
    };
    // How much input there is when the key has arrived, once it was pressed.
    let mut arrived = None;
    let begin = Instant::now();
    let timed = app.engine.set_gpu_timing(true).map_err(|e| e.to_string())?;
    // One controller for flight, and one for an aurora over a camera at rest,
    // which has more time per picture.
    let mut quality = [Adaptive::new(app.first_tier(), MAX_TIER); 2];
    // And one for flight that says how large the world is drawn as well, unless somebody has said that. And when the last picture
    // was handed over, if nothing has rested since.
    let mut drives = Pace::new(app.first_tier(), MAX_TIER);
    let mut handed_over: Option<Instant> = None;
    // What enlarges a smaller world is there, or cannot be. (It is made before the first picture is on show: nobody is in the middle
    // of a movement then. Where all pixels were asked for until a key takes that back, it is made with the next picture.)
    let mut can_enlarge = false;
    let (mut refresh_interval, mut asked_for_it) = (1.0 / app.window.refresh_rate(), begin);
    // Of the pictures whose time is still to come: the tier, and what the second controller chose, if it did.
    let mut on_the_way = OnTheWay::<(u8, Option<Drawn>)>::default();
    let mut shown: Option<Scene> = None;
    // Until when something moved, or nothing was on show yet. And whether a finger lies on the screen.
    let (mut moved, mut holds) = (begin, false);
    let mut last = begin.checked_sub(pause).unwrap_or(begin);
    let mut title = Title::new();
    let mut ran = Ran { scales: (1.0, 1.0), ..Ran::default() };
    let mut woken = false;
    loop {
        app.poll();
        #[cfg(feature = "debug")]
        if panel::works(app)? {
            // It was away for a while, and whatever is on show is another picture.
            (shown, on_the_way, last) = (None, OnTheWay::default(), Instant::now());
            (handed_over, can_enlarge) = (None, false);
        }
        if app.quit || at_most.is_some_and(|t| begin.elapsed() > t) {
            return if matches!(until, Until::AtRestAfter(_)) { Err("the picture does not come to rest".into()) } else { Ok(ran) };
        }
        *if woken { &mut ran.woken } else { &mut ran.rounds } += 1;
        woken = false;
        let passed = last.elapsed().as_secs_f64();
        last = Instant::now();
        let touched = core::mem::take(&mut app.touched);
        app.sky += passed;
        let step = passed.min(LONGEST_STEP);
        let flying = app.advance(step);
        #[cfg(feature = "panel")]
        let by_hand = flying;
        // What tells how much time has passed stands still while a machine sleeps, and the Earth does not.
        // So the clock is asked each time anew.
        app.time = app.args.time.unwrap_or_else(|| now() + app.leapt) + app.moved;
        if app.window.is_handheld() {
            again::keep(app);
        }
        if !app.follow_window()? {
            woken = app.window.wait(Duration::from_millis(250));
            continue;
        }
        // It changes on a phone, to save power. On a desk it does when somebody moves the window to another display, and asking takes longer.
        if app.window.is_handheld() || asked_for_it.elapsed() >= Duration::from_secs(1) {
            (refresh_interval, asked_for_it) = (1.0 / app.window.refresh_rate(), Instant::now());
        }
        if app.window.wants_picture() {
            (shown, can_enlarge) = (None, false);
        }
        app.feed(SLOPES_TIME)?;
        // Behind other windows, or with the screen locked, nothing is seen.
        // A script does not care, so that tests can run then too.
        let visible = at_most.is_some() || app.window.is_visible();
        let seen = app.look_around(step);
        let flying = flying || seen.adapting;
        // (Light and shadow that get finer are like a flight: better many pictures than the best.)
        let flying = flying || app.relief.is_some();
        let moving = flying || seen.aurora;
        let pace = usize::from(seen.aurora && !flying);
        // The first picture is one as in flight, for it is there sooner. So is what is on show when a
        // movement ends, until it is clear that no other follows. A finger that lies on the screen may
        // begin one at any time, and when it leaves it may be back at once. And where some of the land has
        // just come more of it may follow.
        let held = core::mem::replace(&mut holds, app.hands.iter().any(Hand::holds));
        let lies = held || holds;
        if moving || goes_on(shown.as_ref(), lies, app.news + app.covered) {
            moved = Instant::now();
        }
        let left = MOMENT - moved.elapsed().as_secs_f64();
        let tier = app.fixed_tier.unwrap_or(if left > 0.0 { quality[pace].tier() } else { MAX_TIER });
        // (Over a camera at rest there is time enough for all pixels, however an aurora drifts.)
        let drives_scale = left > 0.0 && pace == 0 && app.enlarges && app.fixed_scale.is_none();
        let tier = if drives_scale { app.fixed_tier.unwrap_or(drives.tier()) } else { tier };
        let better_follows = left > 0.0 && !moving && (app.fixed_tier.is_none() || drives_scale);
        #[cfg(feature = "panel")]
        if app.window.is_handheld() {
            panel::look(app, by_hand);
        }
        let mut scene = app.scene(tier, seen, left > 0.0);
        // The movement of a finger that lies on the best picture would have to wait for the next best one. So
        // none is drawn only because the sun has gone on, until the finger moves or has left.
        if let Some(old) = shown.filter(|old| lies && !moving && !old.in_motion) {
            scene.time = old.time;
        }
        if !worth_drawing(shown.as_ref(), &scene, visible) {
            handed_over = None; // (No time is lost where nothing is drawn.)
            if let (Until::AtRestAfter(key), false) = (until, better_follows) {
                if arrived.is_some_and(|input| app.input_seen >= input) && !app.is_waiting() {
                    return Ok(ran);
                }
                if arrived.is_none() {
                    arrived = Some(app.input_seen + 2);
                    [true, false].into_iter().for_each(|down| app.window.post_key(key, down));
                }
            }
            title.show(app, tier, None, moving, seen.aurora);
            let nap = match &shown {
                _ if !visible => 0.25,
                _ if flying => 0.004,
                Some(old) if seen.aurora => (old.sky + SKY_INTERVAL - app.sky).clamp(0.001, SKY_INTERVAL),
                _ if better_follows => left,
                _ => 1.0,
            };
            #[cfg(feature = "panel")]
            let nap = nap.min(app.panel.nap());
            let nap = nap_until(visible, nap, app.nap());
            woken = app.window.wait(at_most.map_or(nap, |t| nap.min(t)));
            continue;
        }
        let prices = atlas_globe::tier_prices(scene.features, app.frame.aurora.is_some());
        if drives_scale {
            Choice { scale: scene.scale, tier: scene.tier } =
                drives.next(begin.elapsed().as_secs_f64(), refresh_interval, prices, app.fixed_tier);
        }
        if !can_enlarge && app.enlarges && app.fixed_scale.is_none() {
            can_enlarge = app.get_ready_to_enlarge(&mut scene)?;
            // (If it cannot be had this picture has all of its pixels, as all others.)
            scene.scale = if app.enlarges { scene.scale } else { 1.0 };
        }
        let tier = scene.tier;
        let asked = drives.asked();
        let stats = app.draw(&scene, false)?;
        // (All that the program did in this round but wait.)
        let itself = (last.elapsed().as_nanos() as u64).saturating_sub(stats.gpu_wait_ns);
        let before = if stats.presents > 0 { handed_over.replace(Instant::now()) } else { None };
        let before = before.filter(|_| on_the_way.last().is_some_and(|(_, drawn)| drawn.is_some()));
        let drawn = drives_scale.then_some(Drawn {
            // (Not what was asked for: the world has whole steps of pixels.)
            choice: Choice { scale: app.scale_on_show as f32, tier },
            asked,
            prices,
            gpu_says: None,
            cpu_ns: itself,
            interval_ns: before.map(|before| before.elapsed().as_nanos() as u64),
            made_a_program: stats.pipelines_created > 0,
        });
        let known = on_the_way.drawn(&stats, (tier, drawn));
        if stats.presents == 0 {
            continue; // the surface changed; the next round adapts
        }
        app.window.picture_shown();
        #[cfg(feature = "panel")]
        app.panel.sheet.is_on_show();
        // (A picture that is there for the panel alone says nothing new to the log. If it did there would be another line
        // to show on it, and so on for ever.)
        #[cfg(feature = "debug")]
        let stats = panel::counts(app, &scene, shown.as_ref(), by_hand, stats);
        ran.tiers = (if shown.is_none() { tier } else { ran.tiers.0 }, tier);
        ran.scales = (ran.scales.0.min(app.scale_on_show), app.scale_on_show);
        shown = Some(scene);
        if left > 0.0 {
            moved = Instant::now(); // however long this one took
        }
        let is_judged = timed && moving && app.fixed_tier.is_none() && !drives_scale;
        if let (true, Some((drawn_at, ns))) = (is_judged, sample_for_quality(&stats, known.map(|(tier, _)| tier))) {
            quality[pace].update_drawn_at(drawn_at, ns, target(flying, refresh_interval));
        }
        if let Some((_, Some(known))) = known {
            let known = Drawn { gpu_says: stats.gpu_ns.filter(|_| timed), ..known };
            let _for_no_reason = drives.drawn(begin.elapsed().as_secs_f64(), &known);
            #[cfg(feature = "debug")]
            if _for_no_reason {
                title.late.one_more(app.began.elapsed().as_secs());
            }
        }
        title.show(app, tier, stats.gpu_ns, moving, seen.aurora);
        if app.window.is_handheld() {
            // A finger goes on while a picture waits for those before it. So first this waits, and then the next round
            // looks at the finger: when the GPU is nearly done, or after the best picture when it is done, and when no
            // more than one finished picture waits for the display.
            let took = last.elapsed().saturating_sub(Duration::from_nanos(stats.gpu_wait_ns));
            let ahead = (left > 0.0).then_some(took + IN_TIME);
            let input = touched.into_iter().fold(last, when);
            let rest = app.engine.catch_up(input, ahead, app.window.refresh()).map_err(|e| e.to_string())?;
            app.window.pause(rest);
        }
    }
}

/// When a finger did something. The system says so in seconds, by the clock that the program goes by, too. But a time that has not
/// come yet, or that is longer ago than any picture may take, cannot be right. Then it was when the program looked.
fn when(looked: Instant, touched: f64) -> Instant {
    let ago = looked.nanoseconds() as f64 * 1.0e-9 - touched;
    let is_right = (0.0..PATIENCE.as_secs_f64()).contains(&ago);
    looked.checked_sub(Duration::from_secs_f64(if is_right { ago } else { 0.0 })).unwrap_or(looked)
}

/// Whether another picture as in flight may follow this one, though nothing moves: there was none yet, a finger lies on
/// the screen or did just now, or more of the land has come. (The best one stays, whatever comes: it would look worse
/// for a moment.)
fn goes_on(shown: Option<&Scene>, held: bool, news: u64) -> bool {
    shown.is_none_or(|old| old.in_motion && (held || old.news != news))
}

/// How long to sleep where there is nothing to draw, if nothing happens before: so many seconds, or until somebody has to
/// look whether more of the ground has come. That is of no use while nobody can see it.
fn nap_until(visible: bool, seconds: f64, ground: Duration) -> Duration {
    let nap = Duration::from_secs_f64(seconds);
    if visible { nap.min(ground) } else { nap }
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
    /// How many pictures of the last minute came late though the GPU says that it was quick, and the program was. If that is often so on a
    /// phone its GPU says too short a time, or its display is slower than the system says (docs/parts/pace.md, "What it does not see").
    #[cfg(feature = "debug")]
    late: Minute,
}

impl Title {
    fn new() -> Self {
        Self {
            text: String::with_capacity(160),
            since: Instant::now(),
            frames: 0,
            was_moving: true,
            #[cfg(feature = "debug")]
            late: Minute::default(),
        }
    }

    fn show(&mut self, app: &mut App, tier: u8, gpu_ns: Option<u64>, moving: bool, aurora: bool) {
        let seconds = self.since.elapsed().as_secs_f64();
        // (On a phone it is a line of the log, and the debug package keeps that and hands it on. There it was seven lines of ten, and
        // what mattered was left out for it. At rest the program looks often enough to say where it has come to.)
        #[cfg(feature = "debug")]
        if app.window.is_handheld() && seconds < 2.0 {
            return;
        }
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
        if app.scale_on_show < 1.0 {
            let _ = write!(self.text, "  world at {:.2}", app.scale_on_show);
        }
        if moving {
            let _ = write!(self.text, "  {fps:.0} fps");
        }
        if let Some(ns) = gpu_ns {
            let _ = write!(self.text, "  GPU {:.1} ms", ns as f64 * 1.0e-6);
        }
        // (On a phone whose display tells: how long after the finger was there.)
        if let (true, Some(after)) = (moving, app.engine.seen_after()) {
            let _ = write!(self.text, "  seen after {:.0} ms", after.as_secs_f64() * 1.0e3);
        }
        #[cfg(feature = "debug")]
        if moving && app.enlarges && app.fixed_scale.is_none() {
            let _ = write!(self.text, "  {} late for no reason", self.late.how_many(app.began.elapsed().as_secs()));
        }
        if aurora {
            app.lights.write(&mut self.text);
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
    /// Say what there is on the GPU.
    Memory,
    /// As if the clock had leapt by so many seconds: the machine was asleep, or somebody has set it.
    Clock(f64),
    /// Wait until whoever is asked how strong the aurora is has told something new.
    Answer,
    /// Hand over to the interactive loop, and say what it did. As if it had been
    /// held up for so many seconds before.
    Live(Until, f64),
    Close,
}

const SCRIPT_KEYS: [(&str, Key); 42] = [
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
    ("u", Key::U),
    ("m", Key::M),
    ("o", Key::O),
    ("h", Key::H),
    ("c", Key::C),
    ("k", Key::K),
    ("i", Key::I),
    ("v", Key::V),
    ("b", Key::B),
    ("y", Key::Y),
    ("p", Key::P),
    ("j", Key::J),
    ("z", Key::Z),
    ("x", Key::X),
    ("-", Key::Minus),
    ("=", Key::Equal),
    ("1", Key::Digit1),
    ("2", Key::Digit2),
    ("3", Key::Digit3),
    ("4", Key::Digit4),
    ("5", Key::Digit5),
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

/// What a file with a script says.
fn script(path: &str) -> Result<String, String> {
    const LONGEST: usize = 1 << 20;
    let text = atlas_sys::read_file(&Path::from(path), LONGEST).map_err(|why| format!("{path}: {why}"))?;
    String::from_utf8(text).map_err(|_| format!("{path}: no text (UTF-8)"))
}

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
        let seconds = |text: &str| crate::numbers::real(text).filter(|s| (0.0..=60.0).contains(s)).ok_or_else(wrong);
        steps.push(match words[..] {
            ["frames", count] => Step::Frames(count.parse().map_err(|_| wrong())?),
            ["press", name] => Step::Press(key(name)?),
            ["press", name, "at", "rest"] => Step::Live(Until::AtRestAfter(key(name)?), 0.0),
            ["release", name] => Step::Release(key(name)?),
            ["drag", dx, dy] => Step::Drag(crate::numbers::real(dx).ok_or_else(wrong)?, crate::numbers::real(dy).ok_or_else(wrong)?),
            ["resize", w, h] => Step::Resize(w.parse().map_err(|_| wrong())?, h.parse().map_err(|_| wrong())?),
            ["live", time] => Step::Live(Until::Passed(Duration::from_secs_f64(seconds(time)?)), 0.0),
            ["live", time, pause] => Step::Live(Until::Passed(Duration::from_secs_f64(seconds(time)?)), seconds(pause)?),
            ["memory"] => Step::Memory,
            ["clock", leap] => Step::Clock(crate::numbers::real(leap).ok_or_else(wrong)?),
            ["answer"] => Step::Answer,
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
                // (A picture takes only some of what covers the land along.)
                while app.covers().is_some() {
                    present(app, tier, 0.0)?;
                    if !app.is_waiting() {
                        break;
                    }
                }
                app.follow_window()?;
                if !app.engine.capture_next_frame() {
                    return Err("this surface cannot be read back".into());
                }
                present(app, tier, 0.0)?;
                let measured = app.lights.whose();
                let whose = whose(app.ground.as_ref(), app.covering.as_ref());
                save_png(path, &app.engine, whose, measured.as_deref()).map_err(|e| format!("{path}: {e}"))?;
                println!("time: {:?}", app.time);
            }
            Step::Memory => {
                let there = app.engine.gpu_stats();
                println!("memory: {} bytes in {} allocations, {} objects", there.live_bytes, there.live_allocations, there.live_objects);
                if let Some(Earth::World(world)) = &app.earth {
                    let blocks = world.blocks().counts();
                    println!("blocks: {} there, {} on their way, {} news", blocks.there, blocks.on_their_way, app.news);
                }
            }
            Step::Clock(leap) => app.leapt += leap,
            Step::Answer => {
                let begin = Instant::now();
                while !app.lights.has_news() {
                    if begin.elapsed() > live::PATIENCE {
                        return Err("nobody has told anything new".into());
                    }
                    app.window.wait(Duration::from_millis(5));
                }
            }
            Step::Live(until, pause) => {
                let before = app.drawn;
                let Ran { rounds, woken, tiers: (first, last), scales: (smallest, scale) } =
                    interactive(app, *until, Duration::from_secs_f64(*pause))?;
                let (frames, still) = (app.drawn - before, app.controls.is_still());
                println!(
                    "live: {frames} frames, last tier {last}, still {still} (rounds {rounds}, woken {woken}, exposure {}, first tier {first}, \
                     smallest scale {smallest:.2}, last scale {scale:.2})",
                    app.exposure()
                );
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
        app.feed(Duration::MAX)?; // the same pictures on every machine
        let scene = app.scene(tier, seen, false);
        // (Nor does it matter how long a disk takes.)
        if app.draw(&scene, true)?.presents == 1 {
            return Ok(());
        }
    }
    Err("the surface does not settle".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_geo::planets::{Light, planets};
    use atlas_geo::{Geodetic, moon::moon_ecef, stars::to_ecef};
    use atlas_math::DVec3;

    fn scene() -> Scene {
        let camera = Camera::from_geodetic(Geodetic::from_degrees(10.0, 20.0, 5000.0), 0.0, 0.0, 0.0, 0.8);
        Scene {
            camera,
            size: (640, 400),
            density: 1.0,
            features: Features::ALL,
            tier: 3,
            scale: 1.0,
            time: 1.7e9,
            sky: 0.0,
            exposure: 1.0,
            news: 0,
            slopes: 0,
            in_motion: false,
            #[cfg(feature = "panel")]
            panel: 0,
        }
    }

    /// Nobody waits for something in a window that nobody can see, however soon it comes.
    #[test]
    fn a_window_sleeps_until_something_can_be_seen() {
        let ms = Duration::from_millis;
        for nap in [0.004, 0.25, 1.0] {
            assert_eq!([ms(0), ms(2), Duration::MAX].map(|ground| nap_until(false, nap, ground)), [Duration::from_secs_f64(nap); 3]);
        }
        assert_eq!([ms(2), ms(250), Duration::MAX].map(|ground| nap_until(true, 1.0, ground)), [ms(2), ms(250), ms(1000)]);
    }

    /// The best picture takes long, so it waits until no more land follows. But once it is on show there is no worse one
    /// for each block that comes: with a disk that fails that would go on for ever.
    #[test]
    fn the_best_picture_waits_for_the_land_and_stays() {
        let best = Scene { news: 7, ..scene() };
        let in_flight = Scene { in_motion: true, ..best };
        assert!(goes_on(None, false, 0), "nothing is on show yet");
        assert_eq!([7, 8].map(|news| goes_on(Some(&in_flight), false, news)), [false, true]);
        assert_eq!([7, 8].map(|news| goes_on(Some(&in_flight), true, news)), [true, true]);
        assert_eq!([7, 8].map(|news| goes_on(Some(&best), false, news)), [false, false]);
        assert!(worth_drawing(Some(&best), &Scene { news: 8, ..best }, true), "what has come is shown, as good as before");
    }

    #[test]
    fn a_picture_is_drawn_once_and_only_when_it_can_be_seen() {
        let old = scene();
        assert!(worth_drawing(None, &old, true));
        // The first one also behind another window: a window that has never
        // been drawn into shows garbage when it is uncovered.
        assert!(worth_drawing(None, &old, false));
        assert!(!worth_drawing(Some(&old), &old, true));
        // When a flight ends another program draws what is there, and nobody sees a difference.
        assert!(!worth_drawing(Some(&Scene { in_motion: true, ..old }), &old, true));
        let mut moved = old;
        moved.camera.pos.x += 1.0e-3;
        let changes = [
            moved,
            Scene { size: (641, 400), ..old },
            Scene { density: 2.0, ..old },
            Scene { features: Features::NONE, ..old },
            Scene { tier: 2, ..old },
            Scene { time: old.time + 60.0, ..old },
            Scene { exposure: 1.1, ..old },
            Scene { slopes: 4, ..old },
        ];
        for new in &changes {
            assert!(worth_drawing(Some(&old), new, true));
            assert!(!worth_drawing(Some(&old), new, false), "nobody can see it");
        }
    }

    /// Out of a table the air is the same in every tier. So the best picture of a day is on show already when a movement
    /// ends. Northern lights are drawn better at rest, with a table too.
    #[test]
    fn another_tier_is_another_picture_only_where_something_goes_by_it() {
        let by = |tier: u8, features: Features| Scene { tier, features, ..scene() };
        let table = Features::ALL.with(Features::AIR_TABLE);
        for (features, is_another) in
            [(Features::ALL, true), (table, false), (table.with(Features::AURORA), true), (table.without(Features::ATMOSPHERE), false)]
        {
            assert_eq!(worth_drawing(Some(&by(0, features)), &by(3, features), true), is_another, "{features:?}");
        }
    }

    /// While another movement may follow, a world that was drawn smaller is good enough. At rest it is drawn with all pixels.
    #[test]
    fn a_smaller_world_is_drawn_anew_when_it_rests() {
        let smaller = Scene { scale: 0.7, in_motion: true, ..scene() };
        assert!(!worth_drawing(Some(&smaller), &Scene { in_motion: true, ..scene() }, true));
        assert!(worth_drawing(Some(&smaller), &scene(), true));
        // Unless somebody has said how large it is.
        assert!(!worth_drawing(Some(&smaller), &Scene { in_motion: false, ..smaller }, true));
    }

    #[test]
    fn the_sun_moves_a_still_picture_every_few_seconds() {
        let old = scene();
        let after = |seconds: f64| !worth_drawing(Some(&old), &Scene { time: old.time + seconds, ..old }, true);
        assert!(after(1.0) && after(2.0), "the sun has not moved by a hundredth of a degree yet");
        assert!(!after(3.0));
    }

    /// What is good enough for the sun is for the Moon: as long as a picture stays, it moves by a
    /// fortieth of its width at most, also over somebody to whom it is as near as it gets.
    #[test]
    fn the_moon_moves_no_further_than_the_sun_while_a_picture_stays() {
        let mut furthest = 0.0f64;
        for hours in 0..28 * 24 {
            let old = Scene { time: 1.7e9 + 3600.0 * hours as f64, ..scene() };
            let after = |seconds: f64| Scene { time: old.time + seconds, ..old };
            let stays = (1..100).map(|n| 0.1 * n as f64).take_while(|s| looks_the_same(&old, &after(*s))).last().unwrap();
            let (from, to) = (moon_ecef(old.time), moon_ecef(after(stays).time));
            let viewer = from.normalize() * atlas_geo::WGS84_A;
            let (from, to) = ((from - viewer).normalize(), (to - viewer).normalize());
            furthest = furthest.max(from.cross(to).length().asin().to_degrees());
        }
        assert!((0.009..0.0115).contains(&furthest), "{furthest} degrees");
    }

    /// Nor do the planets, which go round with the sky.
    #[test]
    fn planets_move_no_further_than_the_sun_while_a_picture_stays() {
        for days in 0..366 {
            let old = Scene { time: 1.7e9 + 86_400.0 * days as f64, ..scene() };
            let after = |seconds: f64| Scene { time: old.time + seconds, ..old };
            let stays = (1..100).map(|n| 0.1 * n as f64).take_while(|s| looks_the_same(&old, &after(*s))).last().unwrap();
            for (from, to) in planets(old.time).iter().zip(planets(after(stays).time)) {
                let moved = from.direction.cross(to.direction).length().asin().to_degrees();
                assert!((0.008..0.0115).contains(&moved), "{moved} degrees on day {days}");
            }
        }
    }

    /// Nor does any star. (The sun is not always where the sky turns fastest: over its equator that is up to
    /// a tenth more.)
    #[test]
    fn stars_move_no_further_than_the_sun_while_a_picture_stays() {
        let mut furthest = (f64::MAX, 0.0f64);
        for days in 0..366 {
            let old = Scene { time: 1.7e9 + 86_400.0 * days as f64, ..scene() };
            let after = |seconds: f64| Scene { time: old.time + seconds, ..old };
            let stays = (1..100).map(|n| 0.1 * n as f64).take_while(|s| looks_the_same(&old, &after(*s))).last().unwrap();
            let [from, to] = [old.time, after(stays).time].map(to_ecef);
            let turned = 2.0 * (from.x * to.x + from.y * to.y + from.z * to.z + from.w * to.w).abs().min(1.0).acos();
            furthest = (furthest.0.min(turned.to_degrees()), furthest.1.max(turned.to_degrees()));
        }
        assert!(furthest.0 > 0.009 && furthest.1 < 0.0115, "{furthest:?} degrees");
    }

    /// What is off is not in use: nobody works out where it is.
    #[test]
    fn moon_and_planets_are_nowhere_when_they_are_off() {
        let (time, all) = (1.7e9, Features::ALL.with(Features::MOON).with(Features::PLANETS));
        assert_eq!((moon_at(all, time), planets_at(all, time)), (Some(moon_ecef(time)), Some(planets(time))));
        assert_eq!(moon_at(all.without(Features::MOON), time), None);
        assert_eq!(planets_at(all.without(Features::PLANETS), time), None);
    }

    /// Nor how the sky is turned.
    #[test]
    fn stars_are_nowhere_when_they_are_off() {
        let star = Light { direction: DVec3::new(0.0, 0.0, 1.0), light: 1.0e-12, color: [100; 3] };
        let stars = Stars::new([star].into_iter()).expect("a star");
        let (time, on) = (1.7e9, Features::ALL.with(Features::STARS));
        assert_eq!(stars_at(on, Some(&stars), time), Some((&stars, to_ecef(time))));
        assert_eq!(stars_at(on.without(Features::STARS), Some(&stars), time), None);
        assert_eq!(stars_at(on, None, time), None);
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
    fn the_gpu_has_most_of_the_time_in_flight_and_a_quarter_at_rest() {
        for (flying, hertz, milliseconds) in
            [(true, 60.0, 14.17), (true, 120.0, 7.08), (false, 60.0, 16.67), (false, 120.0, 16.67), (false, 1.0, 250.0)]
        {
            let time = time_for_a_picture(flying, 1.0 / hertz) as f64 * 1.0e-6;
            assert!((time - milliseconds).abs() < 0.01, "flying {flying} at {hertz} Hz: {time} ms");
        }
    }

    #[test]
    fn a_picture_is_late_when_the_next_one_is_nearly_due() {
        for (flying, hertz, milliseconds) in
            [(true, 60.0, 14.17), (true, 120.0, 7.08), (false, 60.0, 56.67), (false, 120.0, 56.67), (false, 1.0, 850.0)]
        {
            let Target { work_ns, late_ns } = target(flying, 1.0 / hertz);
            assert!((late_ns as f64 * 1.0e-6 - milliseconds).abs() < 0.01, "flying {flying} at {hertz} Hz: {late_ns} ns");
            assert_eq!(work_ns, time_for_a_picture(flying, 1.0 / hertz));
        }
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
        let text = "# a comment\n\nframes 3\n press w\ncapture /a path/with spaces.png \ndrag 1.5 -2\nlive 0.5\npress p at rest\nclock -3600\nclose";
        let steps = parse_script(text).expect("a good script");
        assert_eq!(steps.len(), 8);
        assert!(matches!(&steps[2], Step::Capture(p) if p == "/a path/with spaces.png"));
        for wrong in [
            "frames",
            "frames x",
            "press",
            "press enter",
            "press p at",
            "press enter at rest",
            "drag 1",
            "resize 3",
            "live -1",
            "live 1e9",
            "live 1 -1",
            "clock",
            "clock noon",
            "jump",
            "close now",
        ] {
            let e = parse_script(&format!("frames 1\n{wrong}")).err().unwrap_or_else(|| panic!("accepted: {wrong}"));
            assert!(e.contains("line 2") && e.contains(wrong), "{e}");
        }
    }

    #[test]
    fn the_help_names_every_letter_once() {
        let letter = |word: &str| word.chars().next().filter(|c| word.len() == 1 && c.is_ascii_alphabetic());
        let mut named: Vec<char> = KEYS.split_whitespace().filter_map(letter).collect();
        let mut keys: Vec<char> = SCRIPT_KEYS.iter().filter_map(|(name, _)| letter(name)).map(|c| c.to_ascii_uppercase()).collect();
        named.sort_unstable();
        keys.sort_unstable();
        assert_eq!(named, keys);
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
