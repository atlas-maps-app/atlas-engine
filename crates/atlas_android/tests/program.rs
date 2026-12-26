//! The whole program on Android, as far as that can be had without a phone: the function that
//! Android calls, what stands between the two, the program, the engine and a driver.
//!
//! Android itself is played: activities, windows and input by `atlas_window::android::stand_in`,
//! and its own part of Vulkan by `atlas_vk::trace::android`, which hands over what people see:
//! the picture as the display turns it. `docs/parts/android.md` says where the two could differ
//! from a phone. What the picture should be is drawn beside it, on no display at all.

use atlas_android::ANativeActivity_onCreate;
use atlas_camera::Camera;
use atlas_camera::touch::{Finger, Hand};
use atlas_engine::vulkan_trace::android as vulkan;
use atlas_engine::vulkan_trace::answers::{Answer, Answering, Report, ReportsChanged, answer, change_reports, change_surface_capabilities};
use atlas_engine::vulkan_trace::{counts, journal, since};
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, Layer, Line, OutputMode, Sky, View};
use atlas_geo::{Geodetic, moon::moon_ecef, planets::planets, stars::to_ecef, sun::sun_direction_ecef};
use atlas_globe::MAX_TIER;
use atlas_globe::look::{NIGHT_EXPOSURE, exposure_for, light_in_view_with};
use atlas_land::Land;
use atlas_names::Names;
use atlas_vk::{
    VK_ERROR_INCOMPATIBLE_DRIVER, VK_ERROR_NATIVE_WINDOW_IN_USE_KHR, VK_ERROR_OUT_OF_DATE_KHR, VK_ERROR_OUT_OF_HOST_MEMORY,
    VK_ERROR_SURFACE_LOST_KHR, VK_FORMAT_D32_SFLOAT_S8_UINT, VK_PRESENT_MODE_FIFO_KHR, VK_SUBOPTIMAL_KHR, VK_TIMEOUT,
};
use atlas_window::android::stand_in::{Activity, Do, Fingers, Input, Model, Packed, Phone, Shape, code_from_key, window_at};
use atlas_window::{Key, ndk};
use e2e::land::World;
use e2e::names::Named;
use e2e::relief::Relief;
use e2e::sky::shipped as shipped_stars;
use e2e::street::{file_of, village};
use e2e::{GpuLock, Rng, decode_rgb8, engine, gpu_lock, vulkan_library};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Small, because everything is drawn by the processor, and no side is a multiple of the other.
const UPRIGHT: Shape = Shape { width: 90, height: 160, turns: 0 };
/// With these the picture depends on nothing but the camera. (The world has all pixels also while something moves: how many it would have
/// by itself goes by how long this machine takes, and tests compare such pictures. Until 2026-12-25 it always had all of them.)
const STILL: &str = "--scale 1 --time 1.75e9 --exposure 1 --tier 1 --no-aurora --no-dither";
/// The same where only pictures at rest are compared, which have all pixels anyway. (Android has no room for more options beside a place.)
const AT_REST: &str = "--time 1.75e9 --exposure 1 --tier 1 --no-aurora --no-dither";
const TIME: f64 = 1.75e9;
/// Long enough for whatever has to happen, on a machine that others use too: so many looks, a
/// millisecond or more apart. (If all of this has to stand still for a while, that does not count.)
const LOOKS: u32 = 30_000;
/// The same for 600 pictures. They come as the display takes them, and thirty in a second are 20 s for all. (Or for a single one
/// of two million triangles, if a processor draws it beside other tests: there it took 15 s.)
const FOR_600_PICTURES: u32 = 4 * LOOKS;
/// Long enough for something that must not happen to happen.
const A_MOMENT: Duration = Duration::from_millis(100);

/// The clock of the program, for a display to go by.
fn steady_clock() -> u64 {
    atlas_sys::Instant::now().nanoseconds()
}

/// A quick stroke with one finger. The globe glides on for some seconds then.
fn thrown() -> Vec<Input> {
    let mut alone = Alone::new(UPRIGHT);
    vec![alone.down(0, -20.0, 0.0), alone.after(0.02).moved(&[(0, 0.0, 0.0)]), alone.after(0.02).up(0, 20.0, 0.0)]
}

/// The globe turns until this is so, however slow the machine is. (Thrown once it is at rest after two and a half seconds.)
fn turns_until(activity: &Activity<'_>, what: &str, done: impl Fn() -> bool) {
    let mut looks = 0;
    while !done() {
        if looks % 500 == 0 {
            activity.inputs(thrown());
        }
        looks += 1;
        assert!(looks < LOOKS, "it does not come to this: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// From `onCreate` until people can use it, for a test that says what the second picture is. In `Activity::open` the system asks
/// for a picture, too. If it does so when the first one has begun already there is another one like it, and whether that
/// happens is a matter of how fast the machine is.
fn opens_with_one_picture(activity: &Activity<'_>, shape: Shape) {
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveQueue, Do::GiveWindow(shape), Do::Layout, Do::Focus(true)]);
}

/// This process is on Android from now on, as far as Vulkan is concerned. Every test begins with
/// this, and holds what it returns until all else is gone.
fn on_android() -> GpuLock {
    let lock = gpu_lock();
    let look = |address| {
        let Shape { width, height, turns } = window_at(address)?;
        Some(vulkan::Window { width: width as u32, height: height as u32, turns })
    };
    vulkan::enter(look, &vulkan_library().expect("a Vulkan driver"));
    vulkan::look(true);
    lock
}

/// A phone, and the program on it.
struct Stage {
    phone: Phone,
}

fn within(what: &str, done: impl Fn() -> bool) {
    within_looks(LOOKS, || what.into(), done);
}

/// The same with another number of looks, for what takes long wherever it happens. What it should come to is
/// asked for only if it does not, and may say how far it has come.
fn within_looks(most: u32, what: impl Fn() -> String, done: impl Fn() -> bool) {
    let mut looks = 0;
    while !done() {
        looks += 1;
        assert!(looks < most, "it does not come to this: {}", what());
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// How often this command has been called since `before`.
fn calls(before: &[(&'static str, u64)], name: &str) -> u64 {
    since(before).iter().find(|(n, _)| *n == name).map_or(0, |(_, count)| *count)
}

/// The files of the package, as they are in this repository.
fn shipped() -> Vec<Packed> {
    let ground = ["land.mosaic", "lakes.mosaic", "ice.mosaic", "rivers.strokes", "borders.strokes", "ground.heights"];
    let file = |name| Packed {
        name,
        bytes: std::fs::read(e2e::source::root().join("assets").join(name)).expect("it is there").into(),
        breaks_after: None,
    };
    ground.into_iter().chain(["places.names", "open_sans.letters", "stars.lights"]).map(file).collect()
}

impl Stage {
    /// With an empty package. Most tests are not about the land, and quicker without it.
    fn new(options: &str) -> Self {
        Self::with(options, Vec::new())
    }

    fn with(options: &str, files: Vec<Packed>) -> Self {
        Self { phone: Phone::new(&Model { options: options.into(), files, ..Model::default() }) }
    }

    fn launch(&self) -> Activity<'_> {
        self.launch_again(&[])
    }

    /// In the place of an activity that has left this.
    fn launch_again(&self, left: &[u8]) -> Activity<'_> {
        // SAFETY: it is the function of that name.
        unsafe { self.phone.launch_again(left, ANativeActivity_onCreate) }
    }

    /// The same, and brings it to the front. The very first picture is this one.
    fn goes_on_with(&self, left: &[u8], shape: Shape, want: &Picture) -> Activity<'_> {
        let (activity, one) = (self.launch_again(left), vulkan::ration(1));
        activity.open(shape);
        let window = activity.life().window.expect("a window");
        within("the first picture", || vulkan::shown(window).is_some());
        assert_eq!(want.differs_from(&activity), "", "the first picture\n{:#?}", self.phone.log());
        drop(one);
        activity
    }

    /// How many lines of the log have this in them.
    fn said(&self, what: &str) -> usize {
        self.phone.log().iter().filter(|line| line.contains(what)).count()
    }

    /// Once it is at rest a key is held down with which time flies: from then on everything moves. How well
    /// that is drawn is not fixed any more, if it ever was.
    fn lets_time_fly(&self, activity: &Activity<'_>) {
        within("it is at rest", || self.said("tier") > 0);
        for key in [Key::Digit0, Key::Period] {
            activity.input(Input::Key { code: code_from_key(key), action: ndk::AKEY_EVENT_ACTION_DOWN, repeats: 0, keyboard_first: false });
        }
    }

    /// How well it was drawn in motion, counted from 1: the log says so twice in a second. (Only there does it
    /// say how many pictures there are.)
    fn tiers(&self) -> Vec<u32> {
        let of = |line: &String| line.split_once("  tier ")?.1.split_once(' ')?.0.parse().ok();
        self.phone.log().iter().filter(|line| line.contains(" fps")).filter_map(of).collect()
    }

    /// What it has done since then, for a test that waits for more of it.
    fn pictures_and_lines(&self, before: &[(&'static str, u64)]) -> String {
        format!("pictures, and lines about them, after {:?} and {:#?}", since(before), self.phone.log())
    }

    /// Waits until people see this.
    fn shows(&self, activity: &Activity<'_>, want: &Picture) {
        let mut looks = 0;
        loop {
            let wrong = want.differs_from(activity);
            if wrong.is_empty() {
                return;
            }
            let ends = activity.life().finishing;
            looks += 1;
            assert!(looks < LOOKS && !ends, "people see {wrong}; it ends: {ends}\n{:#?}", self.phone.log());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Waits until nothing is drawn any more. People see this then.
    fn rests_with(&self, activity: &Activity<'_>, want: &Picture) {
        self.rests();
        assert_eq!(want.differs_from(activity), "", "what people see at rest");
    }

    /// Waits until nothing is drawn any more. (The best picture comes 0.3 s after all the others. In many
    /// steps: if all of this has to stand still for a while then only one of them is over.)
    fn rests(&self) {
        for _ in 0..100 {
            let before = counts();
            (0..60).for_each(|_| std::thread::sleep(A_MOMENT / 10));
            if calls(&before, "vkQueuePresentKHR") == 0 {
                return;
            }
        }
        panic!("it goes on drawing");
    }

    /// Waits until it has drawn all that it wants to, and ends. A machine with much else to do may take as long as it likes for
    /// that, if only one picture comes after the other. (The most that a test here asks for are some 180, and a line that begins
    /// anew has a few more.)
    fn ends_by_itself(&self, activity: &Activity<'_>) {
        let before = counts();
        let (mut pictures, mut looks) = (0, 0);
        while !activity.life().finishing {
            let now = calls(&before, "vkQueuePresentKHR");
            (pictures, looks) = (now, if now > pictures { 0 } else { looks + 1 });
            assert!(looks < FOR_600_PICTURES && now < 1_000, "it does not end by itself: {}", self.pictures_and_lines(&before));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The best tier, counted from 0, that the program still measures at this place. Where a picture takes longer than half a
    /// second it leaves out the better ones, and says so. On a machine with much else to do that happens here as well. Then its
    /// table has to say that it was so.
    fn best_tier_at(&self, place: &str) -> u8 {
        let (log, begin) = (self.phone.log(), format!("left out: {place} in tier "));
        let slow = |line: &String| line.strip_prefix(&begin)?.split_once("for in tier ")?.1.split(' ').next()?.parse::<u8>().ok();
        let Some(slow) = log.iter().filter_map(slow).min() else { return MAX_TIER };
        let is_slow = |row: &Row| row.what == place && row.tier + 1 == slow && row.times[0] >= 500.0;
        assert!(table(&log).iter().any(is_slow), "better ones than tier {slow} are left out for nothing: {log:#?}");
        slow - 1
    }

    /// Ends the activity, and looks whether all was well.
    fn end(&self, activity: &Activity<'_>) {
        activity.end();
        let log = self.phone.log();
        for line in ["the order of Vulkan calls was watched", "the program has ended", "is gone"] {
            assert!(log.iter().any(|l| l == line), "\"{line}\" is not in {log:#?}");
        }
        assert!(!log.iter().any(|l| l.contains("error") || l.contains("panicked")), "{log:#?}");
        assert_eq!(self.phone.faults(), [""; 0]);
    }
}

/// What people should see.
struct Picture {
    size: (u32, u32),
    pixels: Vec<[u8; 3]>,
    /// All over a window that has another size.
    stretched: bool,
}

impl Picture {
    /// What they see now.
    fn of(activity: &Activity<'_>) -> Self {
        let seen = activity.life().window.and_then(vulkan::shown).expect("a picture");
        let pixels = seen.pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect();
        Self { size: (seen.width, seen.height), pixels, stretched: seen.was_stretched }
    }

    fn stretched(self) -> Self {
        Self { stretched: true, ..self }
    }

    /// How many pixels are others there, and not only rounded otherwise.
    fn others_than(&self, other: &Self) -> usize {
        assert_eq!(self.size, other.size);
        let differs = |(a, b): &(&[u8; 3], &[u8; 3])| (0..3).any(|c| a[c].abs_diff(b[c]) > 1);
        self.pixels.iter().zip(&other.pixels).filter(differs).count()
    }

    /// The largest difference of a pixel to what people see, in steps of 255.
    fn steps_from(&self, activity: &Activity<'_>) -> u8 {
        let steps = |(a, b): (&[u8; 3], &[u8; 3])| (0..3).map(|c| a[c].abs_diff(b[c])).max();
        self.pixels.iter().zip(&Self::of(activity).pixels).filter_map(steps).max().expect("pixels")
    }

    /// What is wrong with what they do see; nothing if it is this. Two values may be rounded
    /// otherwise in a picture that is drawn turned.
    fn differs_from(&self, activity: &Activity<'_>) -> String {
        let Some(seen) = activity.life().window.and_then(vulkan::shown) else { return "nothing at all".into() };
        if (seen.width, seen.height, seen.was_stretched) != (self.size.0, self.size.1, self.stretched) || seen.was_turned {
            let vulkan::Shown { width, height, was_stretched, was_turned, .. } = seen;
            return format!("{width} x {height} pixels, not {:?}; stretched: {was_stretched}, turned: {was_turned}", self.size);
        }
        let differ = self.pixels.iter().zip(seen.pixels.chunks_exact(4));
        let steps = differ.map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0));
        let (most, many) = steps.fold((0, 0), |(most, many), step| (step.max(most), many + usize::from(step > 0)));
        if most <= 1 && 50 * many <= self.pixels.len() {
            return String::new();
        }
        format!("something else in {many} of {} pixels, by up to {most} steps", self.pixels.len())
    }
}

/// Draws what should be seen.
struct Beside {
    engine: Engine,
    parts: Features,
    land: Option<&'static Land>,
    names: Option<&'static Names>,
}

impl Beside {
    fn new() -> Self {
        Self::with(Features::ALL)
    }

    /// With land and what is on it, with names, with stars and with light and shadow on the ground, if these have any.
    fn with(parts: Features) -> Self {
        let mut engine = engine(UPRIGHT.width as u32, UPRIGHT.height as u32, OutputMode::SdrSrgb);
        // (What it draws is right however long it takes.)
        engine.set_frame_timeout(Duration::from_secs(600));
        engine.set_stars(parts.contains(Features::STARS).then(shipped_stars)).expect("stars");
        // (It takes a while to get ready.)
        let world = parts.contains(Features::LAND).then(World::with_lines);
        let land = world.and_then(|world| world.given_to(&mut engine, parts));
        let names = Named::given(&mut engine, parts);
        if parts.contains(Features::RELIEF) {
            Relief::shipped().given_to(&mut engine);
        }
        Self { engine, parts: with_a_sky(parts), land, names }
    }

    fn picture(&mut self, camera: Camera, shape: Shape) -> Picture {
        self.draw(&seen_from(camera, shape, TIME), TIME, Sky::default(), self.parts, 1)
    }

    fn draw(&mut self, view: &View, time: f64, sky: Sky, features: Features, tier: u8) -> Picture {
        self.draw_at(1.0, view, time, sky, features, tier)
    }

    /// The same with a world that is so much smaller, and enlarged.
    fn draw_at(&mut self, scale: f32, view: &View, time: f64, sky: Sky, features: Features, tier: u8) -> Picture {
        let size = (view.width, view.height);
        if self.engine.size() != size {
            self.engine.resize(size.0, size.1).expect("a size");
        }
        let settings = Settings { features, tier, output: OutputMode::SdrSrgb };
        let (mut frame, planets, stars) = (Frame::new(), planets(time), features.contains(Features::STARS).then(shipped_stars));
        let (moon, stars) = (Some(moon_ecef(time)), stars.map(|stars| (stars, to_ecef(time))));
        let relief = self.engine.relief();
        let scene = Scene {
            sky,
            land: self.land,
            names: self.names,
            houses: None,
            moon,
            planets: &planets,
            stars,
            relief,
            ground: None,
            cover: false,
            photos: false,
            in_motion: false,
        };
        frame.scale = scale;
        build_frame_with(&mut frame, view, &scene, &settings).expect("a frame");
        self.engine.render(&frame).expect("a picture");
        Picture { size, pixels: decode_rgb8(self.engine.pixel_layout(), self.engine.pixels()), stretched: false }
    }
}

/// These, and all of the sky that needs no file. (The air is out of a table, and northern lights out of an image, as the program has
/// them if nobody says otherwise.)
fn with_a_sky(parts: Features) -> Features {
    [Features::AIR_TABLE, Features::AURORA_IMAGE, Features::SUN, Features::MOON, Features::PLANETS].into_iter().fold(parts, Features::with)
}

/// The same with the air worked out anew for every pixel, which the program does if it is asked for (`--no-air-table`). That takes more
/// steps in every tier, so by day a picture tells in which one it was drawn. Out of a table the air is the same in all of them.
fn with_a_sky_in_steps(parts: Features) -> Features {
    with_a_sky(parts).without(Features::AIR_TABLE)
}

/// At this moment, in the light of day.
fn seen_from(camera: Camera, shape: Shape, time: f64) -> View {
    let ((width, height), sun_dir) = (size(shape), sun_direction_ecef(time));
    // (The stand-in has 320 dots per inch, which are two pixels to a point.)
    View { camera, width, height, density: 2.0, sun_dir, sun_illuminance: core::f32::consts::PI, exposure: 1.0 }
}

fn size(shape: Shape) -> (u32, u32) {
    (shape.width as u32, shape.height as u32)
}

/// Where the camera is at the start: straight above this place. The shorter side of the picture is
/// 35 degrees wide.
fn start(lat: f64, lon: f64, height: f64, shape: Shape) -> Camera {
    looking((lat, lon, height), 0.0, -90.0, shape)
}

fn looking((lat, lon, height): (f64, f64, f64), heading: f64, pitch: f64, shape: Shape) -> Camera {
    let (width, height_px) = (f64::from(shape.width), f64::from(shape.height));
    let fov_y = 2.0 * (17.5f64.to_radians().tan() * height_px / width.min(height_px)).atan();
    Camera::from_geodetic(Geodetic::from_degrees(lat, lon, height), heading.to_radians(), pitch.to_radians(), 0.0, fov_y)
}

/// From this height, above this place, if nobody says otherwise.
fn usual(shape: Shape) -> Camera {
    start(20.0, 10.0, 1.7e7, shape)
}

fn all_ways(shape: Shape) -> [Shape; 4] {
    let on = |shape: Shape| shape.turned();
    [shape, on(shape), on(on(shape)), on(on(on(shape)))]
}

/// The first picture, whichever way the phone is held, and then turned round and round: upright,
/// all of the globe in it, and drawn the way the display has it, which then has nothing to turn.
#[test]
fn e2e_on_android_the_globe_is_upright_whichever_way_it_is_held() {
    let _gpu = on_android();
    let mut beside = Beside::new();
    for held in all_ways(UPRIGHT) {
        let stage = Stage::new(STILL);
        let activity = stage.launch();
        activity.open(held);
        for shape in all_ways(held) {
            if shape != held {
                activity.reshape(shape);
            }
            stage.shows(&activity, &beside.picture(usual(shape), shape));
        }
        stage.rests();
        stage.end(&activity);
    }
}

/// There are phones on which a surface goes on with the size that it had before the phone was turned, for as
/// long as it is there. So nobody goes by an old one: another size is another surface.
#[test]
fn e2e_on_android_a_surface_may_go_on_with_its_old_size() {
    let _gpu = on_android();
    let _old = vulkan::old_sizes();
    let (stage, mut beside) = (Stage::new(STILL), Beside::new());
    let activity = stage.launch();
    activity.open(UPRIGHT);
    let [_, once, twice, thrice] = all_ways(UPRIGHT);
    for shape in [once, UPRIGHT, thrice, twice, once] {
        activity.reshape(shape);
        let want = beside.picture(usual(shape), shape);
        stage.shows(&activity, &want);
        stage.rests_with(&activity, &want);
    }
    stage.end(&activity);
}

/// The same camera and the same fingers, by themselves: `Hand` is tested on its own
/// (`crates/atlas_camera/tests/touch.rs`), and here is whether it gets what it should have. Places
/// are points from the middle of the picture, to the right and down.
struct Alone {
    camera: Camera,
    hand: Hand,
    /// Of the picture, and of the window that it is all over.
    shape: Shape,
    window: Shape,
    /// Pixels of the picture to a point.
    density: f64,
    time: f64,
    /// What Android has of them.
    fingers: Fingers,
}

impl Alone {
    fn new(shape: Shape) -> Self {
        let (hand, fingers) = (Hand::default(), Fingers::default());
        Self { camera: usual(shape), hand, shape, window: shape, density: 2.0, time: 0.0, fingers }
    }

    /// In points, of which there is one for two pixels as a rule.
    fn size(&self) -> (f64, f64) {
        (f64::from(self.shape.width) / self.density, f64::from(self.shape.height) / self.density)
    }

    fn finger(&self, id: i32, x: f32, y: f32) -> Finger {
        let (width, height) = self.size();
        Finger { id: id as u32, x: 0.5 * width + f64::from(x), y: 0.5 * height + f64::from(y), time: self.time }
    }

    /// The same place in pixels of the window, from the corner.
    fn pixel(&self, x: f32, y: f32) -> (f32, f32) {
        let (drawn, seen) = (self.shape, self.window);
        let density = self.density as f32;
        let along = |place: f32, drawn: i32, seen: i32| 0.5 * seen as f32 + density * place * (seen as f32 / drawn as f32);
        (along(x, drawn.width, seen.width), along(y, drawn.height, seen.height))
    }

    fn after(&mut self, seconds: f64) -> &mut Self {
        self.time += seconds;
        self.fingers.after(seconds);
        self
    }

    fn down(&mut self, id: i32, x: f32, y: f32) -> Input {
        let (size, finger, pixel) = (self.size(), self.finger(id, x, y), self.pixel(x, y));
        self.hand.down(&mut self.camera, size, finger);
        self.fingers.down(id, pixel.0, pixel.1)
    }

    fn moved(&mut self, places: &[(i32, f32, f32)]) -> Input {
        for (id, x, y) in places {
            self.hand.moved(self.finger(*id, *x, *y));
        }
        let size = self.size();
        self.hand.step(&mut self.camera, size, 1.0 / 60.0);
        let pixels = places.iter().map(|(id, x, y)| (*id, self.pixel(*x, *y).0, self.pixel(*x, *y).1));
        let pixels: Vec<_> = pixels.collect();
        self.fingers.moved(&pixels)
    }

    fn up(&mut self, id: i32, x: f32, y: f32) -> Input {
        let (size, finger) = (self.size(), self.finger(id, x, y));
        self.hand.up(&mut self.camera, size, finger);
        self.fingers.up(id)
    }
}

/// One finger takes the ground along, two go down and turn. What comes out is what these fingers
/// do by themselves, also when the display is turned: a place on the screen is what people see.
#[test]
fn e2e_on_android_fingers_move_the_ground() {
    let _gpu = on_android();
    let mut beside = Beside::new();
    for shape in [UPRIGHT, UPRIGHT.turned()] {
        let stage = Stage::new(STILL);
        let activity = stage.launch();
        activity.open(shape);
        let mut alone = Alone::new(shape);
        let first = beside.picture(alone.camera, shape);
        stage.shows(&activity, &first);

        activity.input(alone.down(0, -5.0, -4.0));
        activity.input(alone.after(0.1).moved(&[(0, 6.0, 8.0)]));
        let second = beside.picture(alone.camera, shape);
        assert_ne!(first.pixels, second.pixels, "nothing has moved");
        stage.shows(&activity, &second);
        // A finger that has come to rest before it goes leaves the globe where it is.
        activity.input(alone.after(1.0).up(0, 6.0, 8.0));
        stage.rests_with(&activity, &second);

        // Two fingers move far enough to say what they want, and a point further, which counts. Then they part, and go
        // around each other. (That is no straight way, so the program is to see each of these places. Until 2026-12-24
        // that point did not count, and the first place was not compared here.)
        activity.inputs(vec![alone.after(1.0).down(0, -14.0, 0.0), alone.down(1, 14.0, 0.0)]);
        let ways = [[(0, -14.0, -9.0), (1, 14.0, 9.0)], [(0, -6.0, -18.0), (1, 6.0, 18.0)], [(0, 7.0, -18.0), (1, -9.0, 18.0)]];
        for places in ways {
            let before = alone.camera;
            activity.input(alone.after(0.1).moved(&places));
            assert_ne!(before, alone.camera, "nothing has moved");
            stage.shows(&activity, &beside.picture(alone.camera, shape));
        }

        // The phone is turned meanwhile. What the fingers do then is about another picture.
        let turned = shape.turned();
        activity.reshape(turned);
        alone.camera.fov_y = usual(turned).fov_y;
        let last = beside.picture(alone.camera, turned);
        stage.shows(&activity, &last);
        activity.input(alone.fingers.after(0.2).moved(&[(0, 10.0, 10.0), (1, 20.0, 60.0)]));
        stage.rests_with(&activity, &last);
        // Something else comes to the front while a finger is down. Nobody says when it is up.
        activity.inputs(vec![alone.fingers.up(1), alone.fingers.up(0), alone.fingers.down(0, 40.0, 40.0)]);
        activity.leave();
        activity.come_back(turned);
        activity.input(alone.fingers.after(0.2).moved(&[(0, 60.0, 50.0)]));
        stage.rests_with(&activity, &last);
        stage.end(&activity);
    }
}

/// Where a flight is that a program left behind: the place of its camera, which comes first in it (`atlas_gate::Flight`).
fn left_at(left: &[u8]) -> Geodetic {
    let mark = left.windows(7).position(|bytes| bytes == b"FLIGHT\0").expect("a flight");
    let number = |i: usize| f64::from_le_bytes(left[mark + 8 + 8 * i..][..8].try_into().unwrap());
    let mut place = usual(UPRIGHT).pos;
    (place.x, place.y, place.z) = (number(0), number(1), number(2));
    atlas_geo::ecef_to_geodetic(place)
}

/// And how large the world was drawn, which comes last: 0 if that went by itself.
fn scale_left_at(left: &[u8]) -> f32 {
    let mark = left.windows(7).position(|bytes| bytes == b"FLIGHT\0").expect("a flight");
    f32::from_le_bytes(left[mark + 88..mark + 92].try_into().unwrap())
}

/// In the mountains a finger holds the ground that it touches, and two that part go down to that and no farther. Nobody is in a mountain, neither at the
/// start nor afterwards.
#[test]
fn e2e_on_android_fingers_hold_the_mountains() {
    let _gpu = on_android();
    // What a flight comes to that begins at this height over the highest ground there is on the level that ships, and in which this is done.
    let flight = |height: f64, what: &dyn Fn(&Activity<'_>, &mut Alone)| {
        let files = shipped().into_iter().filter(|file| file.name == "ground.heights").collect();
        let stage = Stage::with(&format!(" --ground --tier 0 --lat 28 --lon 87 --alt {height} --pitch -90 --time 1.79281e9"), files);
        let activity = stage.launch();
        activity.open(UPRIGHT);
        within("a picture", || activity.life().window.and_then(vulkan::shown).is_some());
        stage.rests();
        what(&activity, &mut Alone::new(UPRIGHT));
        stage.rests();
        let at = left_at(&activity.make_way());
        drop(stage);
        at
    };
    let nothing = |_: &Activity<'_>, _: &mut Alone| {};
    // Two starts deep in the same mountain are on it.
    let [on_it, too] = [100, 3000].map(|height| flight(f64::from(height), &nothing));
    let ground = on_it.height - 2.0;
    assert!(ground > 5000.0 && (too.height - on_it.height).abs() < 0.01, "{on_it:?} {too:?}");

    let over = 800.0;
    let point = 2.0 * (0.5 * usual(UPRIGHT).fov_y).tan() * over / Alone::new(UPRIGHT).size().1;
    let start = flight(ground + over, &nothing);
    let dragged = flight(ground + over, &|activity, hand| {
        activity.input(hand.down(0, 0.0, 0.0));
        activity.input(hand.after(0.1).moved(&[(0, 30.0, 40.0)]));
        activity.input(hand.after(1.0).up(0, 30.0, 40.0));
    });
    let place = |at: Geodetic| atlas_geo::geodetic_to_ecef(Geodetic { height: ground, ..at });
    let went = (place(dragged) - place(start)).length() / point;
    // (The ground is not flat, and 8 m higher or lower are a hundredth.)
    assert!((went - 50.0).abs() < 2.0, "the finger moved 50 points, and the ground {went}");
    assert!((dragged.height - start.height).abs() < 0.1, "{start:?} {dragged:?}");

    // From 80 points apart to 160 and to 2,000. (The first eight of each finger are what it takes to be sure.)
    for (half, wanted) in [(80.0, over * 48.0 / 80.0), (1000.0, over * 48.0 / 1000.0)] {
        let pinched = flight(ground + over, &|activity, hand| {
            activity.inputs(vec![hand.down(0, -40.0, 0.0), hand.down(1, 40.0, 0.0)]);
            activity.input(hand.after(0.1).moved(&[(0, -half, 0.0), (1, half, 0.0)]));
            activity.inputs(vec![hand.after(1.0).up(0, -half, 0.0), hand.up(1, half, 0.0)]);
        });
        let now = pinched.height - ground;
        assert!((now - wanted).abs() < 10.0, "{now} m over the ground, and not {wanted}");
    }
    // Ahead with a key, which is down, for longer than it takes.
    let press = |action: i32| Input::Key { code: code_from_key(Key::W), action, repeats: 0, keyboard_first: false };
    let dived = flight(ground + 30.0, &|activity, _| {
        activity.input(press(ndk::AKEY_EVENT_ACTION_DOWN));
        std::thread::sleep(Duration::from_secs(5));
        activity.input(press(ndk::AKEY_EVENT_ACTION_UP));
    });
    assert!((dived.height - on_it.height).abs() < 0.01, "{dived:?}, and not {on_it:?}");
}

/// Old drivers get narrower pictures, because they can show no others, and lower ones in the same
/// proportion (`tests/e2e/tests/turned.rs`; at first they were as high as the window, and nothing round
/// was round). Android stretches them to the size of the window. The ground stays under the finger that
/// holds it: where people see it, not where it would be in a picture that is as large as the window.
#[test]
fn e2e_on_android_fingers_hold_the_ground_of_a_stretched_picture() {
    let _gpu = on_android();
    let _old = change_reports(|report| {
        if let Report::Device(device) = report {
            (device.vendorID, device.driverVersion) = (0x1010, 1 << 22);
        }
    });
    let mut beside = Beside::new();
    let small = Shape { width: 64, height: 114, turns: 0 };
    for (shape, drawn) in [(UPRIGHT, small), (UPRIGHT.turned(), small.turned())] {
        let stage = Stage::new(STILL);
        let activity = stage.launch();
        activity.open(shape);
        // (What fits into it goes by the window.)
        let mut alone = Alone { camera: usual(shape), window: shape, ..Alone::new(drawn) };
        let first = beside.picture(alone.camera, drawn).stretched();
        stage.shows(&activity, &first);
        activity.input(alone.down(0, -5.0, -4.0));
        activity.input(alone.after(0.1).moved(&[(0, 9.0, 8.0)]));
        let second = beside.picture(alone.camera, drawn).stretched();
        assert_ne!(first.pixels, second.pixels, "nothing has moved");
        stage.shows(&activity, &second);
        activity.input(alone.after(1.0).up(0, 9.0, 8.0));
        stage.rests_with(&activity, &second);
        // Two of them go around each other, as above. The program has to have seen the first place before they go on:
        // from two moves that it finds at the same time it takes the last one, as if they had gone straight there.
        // (Until 2026-12-24 nobody waited for it here, and on a busy machine the globe stood still where it should
        // have moved.)
        activity.inputs(vec![alone.after(1.0).down(0, -10.0, 0.0), alone.down(1, 10.0, 0.0)]);
        for places in [[(0, -10.0, -9.0), (1, 10.0, 9.0)], [(0, -4.0, -14.0), (1, 6.0, 13.0)]] {
            let before = alone.camera;
            activity.input(alone.after(0.1).moved(&places));
            assert_ne!(before, alone.camera, "nothing has moved");
            stage.shows(&activity, &beside.picture(alone.camera, drawn).stretched());
        }
        let size = if shape == UPRIGHT { "64 x 114 at 2 pixels to a point" } else { "114 x 64 at 2 pixels to a point" };
        assert_eq!([stage.said("driver 0x400000 of 0x1010"), stage.said(size)], [1, 1], "{:#?}", stage.phone.log());
        stage.end(&activity);
    }
}

/// A display with many pixels gets as many: 1440 x 3120, as the first real phone has, at 560 to an inch. What has a size in points
/// has the same on the glass: lines, and what a finger holds. `--high-density` asks for what there is anyway.
///
/// (Until 2026-12-25 a picture had no more than 1080 across, and the display enlarged it, unless that option was given. Since the owner's
/// decision of that day there is no limit. So this holds now that every pixel is drawn, and it is the world alone that is drawn
/// smaller and enlarged, by the engine, while something moves.)
#[test]
fn e2e_on_android_a_dense_display_enlarges_the_picture() {
    let _gpu = on_android();
    let shape = |width, height| Shape { width, height, turns: 0 };
    let window = shape(1440, 3120);
    let mut beside = Beside::new();
    let mut picture = |alone: &Alone| {
        let view = View { density: alone.density as f32, ..seen_from(alone.camera, alone.shape, TIME) };
        beside.draw(&view, TIME, Sky::default(), with_a_sky(Features::ALL), 0)
    };
    for (option, window) in [("", window), ("", window.turned()), (" --high-density", window)] {
        let (drawn, density) = (window, 3.5);
        // (A finger drags here, and pictures are compared: so the world has all pixels also while something moves.)
        let options = format!("--scale 1 --time 1.75e9 --exposure 1 --tier 0 --no-aurora --no-dither{option}");
        let stage = Stage { phone: Phone::new(&Model { options, dots: 560, ..Model::default() }) };
        let activity = stage.launch();
        activity.open(window);
        let mut alone = Alone { window, density, ..Alone::new(drawn) };
        stage.shows(&activity, &picture(&alone));
        if option.is_empty() && window.turns == 0 {
            activity.inputs(vec![alone.down(0, -50.0, -40.0), alone.after(0.1).moved(&[(0, 60.0, 80.0)])]);
            stage.shows(&activity, &picture(&alone));
            activity.input(alone.after(1.0).up(0, 60.0, 80.0));
        }
        let size = format!("{} x {} at {density} pixels to a point", drawn.width, drawn.height);
        assert_eq!(stage.said(&size), 1, "{:#?}", stage.phone.log());
        stage.end(&activity);
    }
}

/// Such a phone is turned while the program runs, a finger drags on it, and people go away and come back. Each time the
/// picture has as many pixels as before, and the ground stays under the finger.
#[test]
fn e2e_on_android_a_dense_display_is_turned_meanwhile() {
    let _gpu = on_android();
    let shape = |width, height| Shape { width, height, turns: 0 };
    // (1080 x 1170 of them until 2026-12-25, see above.)
    let (window, drawn, density) = (shape(1200, 1300), shape(1200, 1300), 3.5);
    let mut beside = Beside::new();
    let mut picture = |alone: &Alone| {
        let view = View { density: alone.density as f32, ..seen_from(alone.camera, alone.shape, TIME) };
        beside.draw(&view, TIME, Sky::default(), with_a_sky(Features::ALL), 0)
    };
    // (With all pixels also while something moves, for pictures are compared.)
    let options = "--scale 1 --time 1.75e9 --exposure 1 --tier 0 --no-aurora --no-dither".into();
    let stage = Stage { phone: Phone::new(&Model { options, dots: 560, ..Model::default() }) };
    let activity = stage.launch();
    activity.open(window);
    stage.shows(&activity, &picture(&Alone { window, density, ..Alone::new(drawn) }));
    let (window, drawn) = (window.turned(), drawn.turned());
    activity.reshape(window);
    let mut alone = Alone { window, density, ..Alone::new(drawn) };
    stage.shows(&activity, &picture(&alone));
    activity.inputs(vec![alone.down(0, -50.0, -40.0), alone.after(0.1).moved(&[(0, 60.0, 80.0)])]);
    stage.shows(&activity, &picture(&alone));
    activity.input(alone.after(1.0).up(0, 60.0, 80.0));
    activity.leave();
    activity.come_back(window);
    stage.shows(&activity, &picture(&alone));
    stage.end(&activity);
}

/// A GPU that says of every picture that it took 40 ms, however few pixels it had. So it seems to do less and less.
fn always_late() -> ReportsChanged {
    let mut clock = 1u64 << 20;
    change_reports(move |report| match report {
        Report::Device(device) => device.limits.timestampPeriod = 1.0,
        Report::Times(times) => {
            times.copy_from_slice(&[clock, clock + 40_000_000]);
            clock += 50_000_000;
        }
        _ => {}
    })
}

/// While something moves the world is drawn as much smaller as the GPU would be late for all of its pixels, down to a half of the
/// width, and names with all of them. At rest every pixel is there. And a key has all of them drawn in flight, too.
#[test]
fn e2e_on_android_a_world_that_moves_has_the_pixels_that_the_gpu_does_in_time() {
    let _gpu = on_android();
    let _times = always_late();
    let shape = Shape { width: 360, height: 800, turns: 0 };
    let parts = everything().without(Features::AURORA).without(Features::DITHER);
    let mut beside = Beside::with(parts);
    let mut picture =
        |alone: &Alone, scale: f32| beside.draw_at(scale, &seen_from(alone.camera, shape, TIME), TIME, Sky::default(), parts, 1);
    let stage = Stage::with(AT_REST, shipped());
    let activity = stage.launch();
    activity.open(shape);
    let mut alone = Alone::new(shape);
    stage.shows(&activity, &picture(&alone, 1.0));
    // A finger drags, and stays where it is. As long as it does another movement may follow at any time.
    let drags = |alone: &mut Alone, y: f32| {
        for n in 1..=18 {
            let before = counts();
            activity.input(alone.after(0.05).moved(&[(0, 2.0 * n as f32, y + n as f32)]));
            within("a picture for it", || calls(&before, "vkQueuePresentKHR") > 0);
        }
    };
    activity.input(alone.down(0, 0.0, 0.0));
    drags(&mut alone, 0.0);
    let (smaller, whole) = (picture(&alone, 0.5), picture(&alone, 1.0));
    assert!(smaller.others_than(&whole) > 10_000, "pictures in which nobody would see a difference");
    stage.shows(&activity, &smaller);
    // It rests before it leaves, so nothing glides.
    activity.input(alone.after(1.0).up(0, 36.0, 18.0));
    stage.rests_with(&activity, &whole);
    assert!(stage.said("world at 0.5") > 0, "{:#?}", stage.phone.log());
    // And with the key.
    let code = code_from_key(Key::Digit5);
    for action in [ndk::AKEY_EVENT_ACTION_DOWN, ndk::AKEY_EVENT_ACTION_UP] {
        activity.input(Input::Key { code, action, repeats: 0, keyboard_first: false });
    }
    activity.input(alone.after(1.0).down(0, 0.0, 0.0));
    drags(&mut alone, 0.0);
    stage.shows(&activity, &picture(&alone, 1.0));
    activity.input(alone.after(1.0).up(0, 36.0, 18.0));
    stage.end(&activity);
}

/// While a program is busy fingers go down, move, move again and are up, and it finds all of that at once. People see
/// what they would have seen if it had looked after each of these: nothing that fingers have done is lost.
#[test]
fn e2e_on_android_what_fingers_have_done_meanwhile_counts() {
    let _gpu = on_android();
    let mut beside = Beside::new();
    let stage = Stage::new(STILL);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    let mut alone = Alone::new(UPRIGHT);
    stage.shows(&activity, &beside.picture(alone.camera, UPRIGHT));
    // (Straight on, for nobody has seen where they were in between. They rest before they go, so nothing glides.)
    let one = |alone: &mut Alone| {
        let mut all = vec![alone.after(1.0).down(0, -5.0, -4.0)];
        all.extend([(1.0, 2.0), (7.0, 8.0)].map(|(x, y)| alone.after(0.1).moved(&[(0, x, y)])));
        all.push(alone.after(1.0).up(0, 7.0, 8.0));
        all
    };
    let two = |alone: &mut Alone, [from, over, to]: [f32; 3]| {
        let mut all = vec![alone.after(1.0).down(0, 0.0, -from), alone.down(1, 0.0, from)];
        all.extend([over, to].map(|half| alone.after(0.1).moved(&[(0, 0.0, -half), (1, 0.0, half)])));
        all.extend([alone.after(1.0).up(1, 0.0, to), alone.up(0, 0.0, -to)]);
        all
    };
    for what in ["one finger", "two that part", "two that close"] {
        let before = beside.picture(alone.camera, UPRIGHT);
        let all = match what {
            "one finger" => one(&mut alone),
            "two that part" => two(&mut alone, [10.0, 19.0, 30.0]),
            _ => two(&mut alone, [30.0, 21.0, 12.0]),
        };
        let after = beside.picture(alone.camera, UPRIGHT);
        assert_ne!(before.pixels, after.pixels, "{what}: nothing has moved");
        activity.inputs(all);
        stage.shows(&activity, &after);
        stage.rests_with(&activity, &after);
    }
    stage.end(&activity);
}

/// Let go in motion, the globe goes on for a moment, and then nothing is drawn any more.
#[test]
fn e2e_on_android_the_globe_comes_to_rest() {
    let _gpu = on_android();
    let stage = Stage::new(STILL);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    stage.shows(&activity, &Beside::new().picture(usual(UPRIGHT), UPRIGHT));
    let mut hand = Fingers::default();
    activity.input(hand.down(0, 45.0, 80.0));
    for n in 1..=6 {
        activity.input(hand.after(0.016).moved(&[(0, 45.0 + 4.0 * n as f32, 80.0)]));
    }
    let before = counts();
    activity.input(hand.after(0.001).up(0));
    within("it goes on", || calls(&before, "vkQueuePresentKHR") >= 5);
    stage.rests();
    // One picture for each that the system asks for, though nothing has changed; and it need not
    // wait for longer than that takes.
    let (before, late) = (counts(), "later than the system would like");
    let had = stage.said(late);
    let mut asked = 0;
    while asked == 0 || (stage.said(late) - had == asked && asked < 6) {
        activity.does(Do::Redraw);
        asked += 1;
    }
    assert!(stage.said(late) - had < asked, "each of them is late");
    within("as many pictures", || calls(&before, "vkQueuePresentKHR") == asked as u64);
    stage.rests();
    assert_eq!(calls(&before, "vkQueuePresentKHR"), asked as u64);
    assert_eq!(calls(&before, "vkCreateSwapchainKHR"), 0);
    stage.end(&activity);
}

/// The window goes in the middle of a frame, while the program waits for the display to give it an
/// image. The call that takes it away returns when nothing on the GPU has to do with it any more.
#[test]
fn e2e_on_android_a_window_goes_in_the_middle_of_a_frame() {
    let _gpu = on_android();
    let mut beside = Beside::new();
    let stage = Stage::new(STILL);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    let picture = beside.picture(usual(UPRIGHT), UPRIGHT);
    for _ in 0..3 {
        stage.shows(&activity, &picture);
        let window = activity.life().window.expect("a window");
        assert_eq!(vulkan::surfaces(window), 1);
        let busy = vulkan::busy();
        let asked = activity.begin(Do::Redraw);
        within("it is in the middle of a frame", vulkan::somebody_waits);
        asked.wait(); // the system goes on after a second
        activity.does_all(&[Do::Focus(false), Do::Pause, Do::Stop]);
        let taken = activity.begin(Do::TakeWindow);
        assert!(!taken.returns_within(A_MOMENT), "there is a surface for it, and a frame on its way");
        assert_eq!(vulkan::surfaces(window), 1);
        drop(busy);
        taken.wait();
        assert_eq!(vulkan::surfaces(window), 0, "nothing of it is left");
        stage.rests();
        activity.come_back(UPRIGHT);
    }
    stage.shows(&activity, &picture);
    // The display never gives an image again. The system gets its window back all the same, before
    // it asks people whether they want to end this.
    let busy = vulkan::busy();
    let asked = activity.begin(Do::Redraw);
    within("it is in the middle of a frame", vulkan::somebody_waits);
    asked.wait();
    let taken = activity.begin(Do::TakeWindow);
    assert!(taken.returns_within(Duration::from_secs(10)), "it waits for as long as the display takes");
    drop(busy);
    activity.does_all(&[Do::GiveWindow(UPRIGHT), Do::Redraw]);
    stage.shows(&activity, &picture);
    stage.end(&activity);
}

/// What Vulkan says on a phone every day: a surface that is lost, out of date, or not quite right,
/// and an image that does not come. None of it ends the program, and each time there is a picture
/// again.
#[test]
fn e2e_on_android_a_lost_surface_comes_back() {
    let _gpu = on_android();
    let stage = Stage::new(STILL);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    let picture = Beside::new().picture(usual(UPRIGHT), UPRIGHT);
    stage.shows(&activity, &picture);
    for (command, result, done, times) in [
        ("vkAcquireNextImageKHR", VK_ERROR_SURFACE_LOST_KHR, false, 1),
        ("vkAcquireNextImageKHR", VK_ERROR_SURFACE_LOST_KHR, false, 3),
        ("vkQueuePresentKHR", VK_ERROR_SURFACE_LOST_KHR, true, 1),
        ("vkCreateAndroidSurfaceKHR", VK_ERROR_SURFACE_LOST_KHR, false, 2),
        ("vkCreateSwapchainKHR", VK_ERROR_SURFACE_LOST_KHR, false, 2),
        ("vkGetPhysicalDeviceSurfaceFormatsKHR", VK_ERROR_SURFACE_LOST_KHR, false, 1),
        ("vkGetPhysicalDeviceSurfacePresentModesKHR", VK_ERROR_SURFACE_LOST_KHR, false, 1),
        ("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", VK_ERROR_SURFACE_LOST_KHR, false, 1),
        ("vkAcquireNextImageKHR", VK_ERROR_OUT_OF_DATE_KHR, false, 1),
        ("vkQueuePresentKHR", VK_ERROR_OUT_OF_DATE_KHR, true, 2),
        ("vkQueuePresentKHR", VK_SUBOPTIMAL_KHR, true, 5),
        ("vkAcquireNextImageKHR", VK_TIMEOUT, false, 3),
    ] {
        let what = format!("{command} says {result}");
        let answers = answer(&[Answer { command, after: 0, times, result, done }]);
        // (A new window has the program make all of it anew.)
        vulkan::look(true);
        activity.does_all(&[Do::ReplaceWindow(UPRIGHT), Do::Redraw]);
        if result != VK_SUBOPTIMAL_KHR {
            within(&what, || answers.given() == times);
        }
        stage.shows(&activity, &picture);
        drop(answers);
        assert!(!activity.life().finishing, "{what}, and it ends");
    }
    stage.rests();
    stage.end(&activity);
}

/// The same before there is an engine: it is made for the next window, or for this one a little
/// later. And whoever ends the activity meanwhile does not wait for one.
#[test]
fn e2e_on_android_a_window_may_go_before_there_is_an_engine() {
    let _gpu = on_android();
    let picture = Beside::new().picture(usual(UPRIGHT), UPRIGHT);
    for (command, result) in [
        ("vkCreateAndroidSurfaceKHR", VK_ERROR_NATIVE_WINDOW_IN_USE_KHR),
        ("vkGetPhysicalDeviceSurfaceFormatsKHR", VK_ERROR_SURFACE_LOST_KHR),
        ("vkGetPhysicalDeviceSurfacePresentModesKHR", VK_ERROR_SURFACE_LOST_KHR),
        ("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", VK_ERROR_SURFACE_LOST_KHR),
        ("vkCreateSwapchainKHR", VK_ERROR_SURFACE_LOST_KHR),
    ] {
        for times in [3, u64::MAX] {
            let answers = answer(&[Answer { command, after: 0, times, result, done: false }]);
            let stage = Stage::new(STILL);
            let activity = stage.launch();
            if times == 3 {
                activity.open(UPRIGHT);
                stage.shows(&activity, &picture);
                assert_eq!(answers.given(), times);
            } else {
                activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT), Do::TakeWindow, Do::Stop]);
            }
            activity.end();
            assert_eq!(stage.said("the program has ended"), 1);
        }
    }
}

/// The land and what is on it comes out of the package, and is the same as anywhere else. What
/// cannot be read is said, and the rest is there. Only if somebody has asked for it by its name the
/// program ends: it would not show what they wanted.
#[test]
fn e2e_on_android_the_land_comes_out_of_the_package() {
    let _gpu = on_android();
    let on_the_ground = [Features::LAKES, Features::ICE, Features::RIVERS, Features::BORDERS];
    let parts = Features::ALL.with(Features::LAND).with(Features::NAMES).with(Features::RELIEF);
    let everything = on_the_ground.into_iter().fold(parts, Features::with);
    let mut whole = Beside::with(everything);
    // All of the globe, and the Alps with the lakes around them.
    let near = start(46.0, 8.0, 8.0e5, UPRIGHT);
    let (far_picture, near_picture) = (whole.picture(usual(UPRIGHT), UPRIGHT), whole.picture(near, UPRIGHT));
    let options = format!("{AT_REST} --lat 46 --lon 8 --alt 8e5");
    for (options, picture) in [(STILL, &far_picture), (&options, &near_picture)] {
        let stage = Stage::with(options, shipped());
        let activity = stage.launch();
        activity.open(UPRIGHT);
        stage.shows(&activity, picture);
        assert_eq!(stage.said("no "), 0, "{:#?}", stage.phone.log());
        stage.end(&activity);
    }

    let mut files = shipped();
    files[1].breaks_after = Some(100_000);
    let picture = Beside::with(everything.without(Features::LAKES)).picture(near, UPRIGHT);
    assert_ne!(picture.pixels, near_picture.pixels, "there are lakes to be seen");
    for (options, is_named) in [(options.as_str(), false), ("--land land.mosaic --lakes lakes.mosaic", true)] {
        let stage = Stage::with(options, files.clone());
        let activity = stage.launch();
        activity.open(UPRIGHT);
        let what = if is_named { "error" } else { "no lakes" };
        if is_named {
            within("it wants to end", || activity.life().finishing);
        } else {
            stage.shows(&activity, &picture);
        }
        assert_eq!(stage.said(&format!("{what}: lakes.mosaic: the system cannot read it")), 1, "{:#?}", stage.phone.log());
        activity.end();
    }
}

/// The land and what is on it may also be one file (`--world`), of which elsewhere no more than what is in view is in
/// memory. The system hands out a file of the package from its beginning to its end, so here all of it is, and one that
/// is too large for that is refused. What people see is the same as with five files, from the first picture with land on,
/// also if the GPU is late for the corners.
#[test]
fn e2e_on_android_the_land_may_be_one_file() {
    let _gpu = on_android();
    let on_the_ground = [Features::LAND, Features::LAKES, Features::ICE, Features::RIVERS, Features::BORDERS];
    let ground = on_the_ground.into_iter().fold(Features::ALL, Features::with);
    let pack = |bytes: Vec<u8>| vec![Packed { name: "w", bytes: bytes.into(), breaks_after: None }];
    let files = pack(World::with_lines().in_one_file(16 << 10));
    // The Alps. (Android has no room for more options.)
    let with_five = "--time 1.75e9 --exposure 1 --tier 1 --no-dither --lat 46 --alt 8e5";
    let options = format!("{with_five} --world w");
    let mut beside = Beside::with(ground);
    let mut picture = |shape: Shape, parts: Features| {
        let view = seen_from(start(46.0, 10.0, 8.0e5, shape), shape, TIME);
        beside.draw(&view, TIME, Sky::default(), with_a_sky(parts), 1)
    };
    // (On its side a picture is drawn turned. Which triangle has a sample that is right on its edge is not the same then: so
    // there and in a picture that nobody turned some pixels at coasts and borders are others, whatever the files are.)
    let on_its_side = UPRIGHT.turned();
    let stage = Stage::with(with_five, shipped().into_iter().take(5).collect());
    let activity = stage.launch();
    activity.open(on_its_side);
    within("the land out of five files", || activity.life().window.and_then(vulkan::shown).is_some());
    stage.rests();
    let on_its_side_with_five = Picture::of(&activity);
    let others = on_its_side_with_five.others_than(&picture(on_its_side, ground));
    assert!(others < 72, "{others} pixels are others than in a picture that was not turned");
    stage.end(&activity);
    drop(stage);

    let stage = Stage::with(&options, files.clone());
    let activity = stage.launch();
    activity.open(on_its_side);
    stage.shows(&activity, &on_its_side_with_five);
    activity.reshape(UPRIGHT);
    let [bare, whole] = [Features::ALL, ground].map(|parts| picture(UPRIGHT, parts));
    stage.shows(&activity, &whole);
    assert_eq!(stage.said("no land") + stage.said("coarse"), 0, "{:#?}", stage.phone.log());
    stage.end(&activity);
    drop(stage);

    // Somebody switches it on later, and three times the GPU does not say in time that it is done with what it had. (Corners
    // wait for the picture before the last one. For the GPU to be late with that there has to be one.)
    let stage = Stage::with(&format!("{options} --no-land"), files);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    stage.shows(&activity, &bare);
    let press = |key: Key| {
        activity.input(Input::Key { code: code_from_key(key), action: ndk::AKEY_EVENT_ACTION_DOWN, repeats: 0, keyboard_first: false })
    };
    // (All pixels also while there is more to come: the first picture with land is compared. A phone takes no longer options than these.)
    press(Key::Digit5);
    press(Key::G);
    within("a globe without its grid", || !bare.differs_from(&activity).is_empty());
    press(Key::G);
    stage.shows(&activity, &bare);
    stage.rests();
    let one = vulkan::ration(1);
    let late = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 3, result: VK_TIMEOUT, done: false }]);
    press(Key::C);
    within("a picture with land", || activity.life().finishing || !bare.differs_from(&activity).is_empty());
    assert_eq!(whole.differs_from(&activity), "", "the first one\n{:#?}", stage.phone.log());
    assert_eq!((late.given(), stage.said("a picture is late")), (3, 3), "{:#?}", stage.phone.log());
    drop((late, one));
    stage.end(&activity);
    drop(stage);

    let stage = Stage::with("--world w", pack(vec![0; 64 << 20]));
    let activity = stage.launch();
    activity.open(UPRIGHT);
    within("it wants to end", || activity.life().finishing);
    assert_eq!(stage.said("error: w: too large: a file of the package is in memory as a whole"), 1, "{:#?}", stage.phone.log());
    activity.end();
}

/// So do names, which stand upright on a phone that lies on its side. Without their letters there are
/// none, and the log says why.
#[test]
fn e2e_on_android_names_come_out_of_the_package() {
    let _gpu = on_android();
    let above = |shape| start(46.0, 8.0, 8.0e5, shape);
    let options = format!("{AT_REST} --lat 46 --lon 8 --alt 8e5");
    let (mut named, mut nameless) = (Beside::with(Features::ALL.with(Features::NAMES)), Beside::new());
    // Larger than the pictures of the other tests, so that there is room for more than one.
    let upright = Shape { width: 240, height: 420, turns: 0 };
    let mut files = shipped().split_off(6);
    let stage = Stage::with(&options, files.clone());
    let activity = stage.launch();
    activity.open(upright);
    for shape in all_ways(upright) {
        if shape != upright {
            activity.reshape(shape);
        }
        let picture = named.picture(above(shape), shape);
        let without = nameless.picture(above(shape), shape);
        let inked = picture.pixels.iter().zip(&without.pixels).filter(|(a, b)| a != b).count();
        assert!(100 * inked > picture.pixels.len(), "{inked} pixels are of names");
        stage.shows(&activity, &picture);
    }
    assert_eq!(stage.said("no names"), 0, "{:#?}", stage.phone.log());
    stage.end(&activity);
    drop(stage);

    files[1].breaks_after = Some(100_000);
    let stage = Stage::with(&options, files);
    let activity = stage.launch();
    activity.open(upright);
    stage.shows(&activity, &nameless.picture(above(upright), upright));
    assert_eq!(stage.said("no names: open_sans.letters: the system cannot read it"), 1, "{:#?}", stage.phone.log());
    stage.end(&activity);
}

/// And so does light and shadow on the ground, which comes little by little and from the same side, whichever way the phone
/// is held. If its file cannot be read there is none, and the log says why.
#[test]
fn e2e_on_android_light_and_shadow_come_out_of_the_package() {
    let _gpu = on_android();
    // The Andes: mountains from one side of the picture to the other.
    let above = |shape| start(-25.0, -68.0, 1.0e6, shape);
    let options = format!("{AT_REST} --lat -25 --lon -68 --alt 1e6");
    let (mut shaded, mut flat) = (Beside::with(Features::ALL.with(Features::RELIEF)), Beside::new());
    let mut files = shipped().split_off(5);
    files.truncate(1);
    let stage = Stage::with(&options, files.clone());
    let activity = stage.launch();
    activity.open(UPRIGHT);
    for shape in all_ways(UPRIGHT) {
        if shape != UPRIGHT {
            activity.reshape(shape);
        }
        let picture = shaded.picture(above(shape), shape);
        let without = flat.picture(above(shape), shape);
        // What people see may be one step off, in a fiftieth of all pixels. This is more than that, and in ten times as many.
        let differs = |(a, b): (&[u8; 3], &[u8; 3])| (0..3).any(|c| a[c].abs_diff(b[c]) > 1);
        let lit = picture.pixels.iter().zip(&without.pixels).filter(|(a, b)| differs((a, b))).count();
        assert!(5 * lit > picture.pixels.len(), "light or shadow is on {lit} pixels");
        stage.shows(&activity, &picture);
    }
    assert_eq!(stage.said("no relief"), 0, "{:#?}", stage.phone.log());
    stage.rests();
    stage.end(&activity);
    drop(stage);

    files[0].breaks_after = Some(100_000);
    let stage = Stage::with(&options, files);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    stage.shows(&activity, &flat.picture(above(UPRIGHT), UPRIGHT));
    assert_eq!(stage.said("no relief: ground.heights: the system cannot read it"), 1, "{:#?}", stage.phone.log());
    stage.end(&activity);
}

/// They come with 85 pictures, or with more, and these are drawn as in flight. So by then the program knows how quick the
/// GPU is. With a quick one, whoever puts a finger on the screen does not see the lowest quality.
#[test]
fn e2e_on_android_light_and_shadow_show_how_quick_the_gpu_is() {
    let _gpu = on_android();
    // (Its clock says that pictures take it no time to speak of. One tier more takes 30 of them.)
    let _clock = change_reports(|report| {
        if let Report::Device(device) = report {
            device.limits.timestampPeriod *= 1.0e-3;
        }
    });
    let mut files = shipped().split_off(5);
    files.truncate(1);
    let stage = Stage::with("--time 1.75e9 --exposure 1 --no-aurora --no-dither --no-air-table", files);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    within("the first picture", || activity.life().window.and_then(vulkan::shown).is_some());
    stage.rests();

    let mut alone = Alone::new(UPRIGHT);
    activity.inputs(vec![alone.down(0, -5.0, -4.0), alone.after(0.1).moved(&[(0, 6.0, 8.0)])]);
    let (parts, view) = (Features::ALL.with(Features::RELIEF), seen_from(alone.camera, UPRIGHT, TIME));
    let mut beside = Beside::with(parts);
    let [lowest, better @ ..] = [0, 2, 3].map(|tier| beside.draw(&view, TIME, Sky::default(), with_a_sky_in_steps(parts), tier));
    within("a better quality", || better.iter().any(|picture| picture.differs_from(&activity).is_empty()));
    assert_ne!(lowest.differs_from(&activity), "", "one cannot be told from the other");
    activity.input(alone.after(1.0).up(0, 6.0, 8.0));
    stage.end(&activity);
}

/// PowerVR's GPUs draw northern lights wrongly that every pixel works out (docs/DRIVERS.md). So there they come out of an image from
/// all of the Earth's width away, too, where they are sharper without one, and other makers' GPUs do without. If nothing of that kind
/// can be made there are none, and the others go on.
#[test]
fn e2e_on_android_powervr_has_northern_lights_out_of_an_image_or_none() {
    const NIGHT: f64 = 1.7e9;
    let _gpu = on_android();
    let mut beside = Beside::new();
    let shape = UPRIGHT;
    let dark = with_a_sky(Features::ALL);
    let lit = dark.with(Features::AURORA);
    let none = |parts: Features| parts.without(Features::AIR_TABLE).without(Features::AURORA_IMAGE);
    let mut picture = |parts| {
        let view = View { exposure: NIGHT_EXPOSURE, ..seen_from(start(69.6, 19.0, 1.2e7, shape), shape, NIGHT) };
        beside.draw(&view, NIGHT, Sky { kp: 6.0, seconds: NIGHT }, parts, 1)
    };
    let cases = [
        (0x13b5, false, picture(lit)),
        (0x1010, false, picture(lit.with(Features::AURORA_IMAGE_ALWAYS))),
        (0x13b5, true, picture(none(lit))),
        (0x1010, true, picture(none(dark))),
    ];
    for (n, (_, _, one)) in cases.iter().enumerate() {
        assert!(cases[..n].iter().all(|(_, _, other)| other.pixels != one.pixels), "case {n} proves nothing");
    }
    for (vendor, is_refused, expected) in cases {
        // (With a driver that is not one of the old ones, which get narrower pictures.)
        let _maker = change_reports(move |report| {
            if let Report::Device(device) = report {
                (device.vendorID, device.driverVersion) = (vendor, 23 << 22);
            }
        });
        // (The first pass is that of the picture.)
        let refused = Answer { command: "vkCreateRenderPass", after: 1, times: 1, result: -13, done: false };
        let _refused = is_refused.then(|| answer(&[refused]));
        let stage = Stage::new("--time 1.7e9 --exposure 1e6 --tier 1 --aurora 6 --no-dither --lat 69.6 --lon 19 --alt 1.2e7");
        // (The very first picture. In every other one the lights have moved, and nobody can wait for that one again.)
        let activity = stage.goes_on_with(&[], shape, &expected);
        let what = format!("maker {vendor:#x}, refused: {is_refused}");
        // (Until 2026-12-25 it spoke of the table alone, and nobody heard where the lights were.)
        let said = ["no table of the air and no image of northern lights: vkCreateRenderPass failed", "no northern lights: this GPU"];
        let expected = [is_refused, is_refused && vendor == 0x1010].map(usize::from);
        assert_eq!(said.map(|what| stage.said(what)), expected, "{what}: {:#?}", stage.phone.log());
        stage.end(&activity);
    }
}

/// Where a PowerVR cannot make that image there are no lights, and so nothing moves there: the best picture comes, as it does where
/// nobody wants any. (Until 2026-12-25 the program went on waiting for the next lights, up to a thousand times a second, and never
/// drew its best.) What it had no room for once it asks for again when the phone is turned, and when somebody comes back.
#[test]
fn e2e_on_android_northern_lights_are_waited_for_only_where_there_can_be_some() {
    const NIGHT: f64 = 1.7e9;
    let _gpu = on_android();
    let _maker = change_reports(|report| {
        if let Report::Device(device) = report {
            (device.vendorID, device.driverVersion) = (0x1010, 23 << 22);
        }
    });
    let mut beside = Beside::new();
    let dark = with_a_sky(Features::ALL).without(Features::AIR_TABLE).without(Features::AURORA_IMAGE);
    let view = View { exposure: NIGHT_EXPOSURE, ..seen_from(start(69.6, 19.0, 1.2e7, UPRIGHT), UPRIGHT, NIGHT) };
    let [first, best] = [0, 3].map(|tier| beside.draw(&view, NIGHT, Sky { kp: 6.0, seconds: NIGHT }, dark, tier));
    assert_ne!(first.pixels, best.pixels, "the best picture cannot be told from the first one");
    for what in ["turns the phone", "goes and comes back"] {
        let stage = Stage::new("--time 1.7e9 --exposure 1e6 --aurora 6 --no-dither --lat 69.6 --lon 19 --alt 1.2e7");
        // (The first pass is that of the picture.)
        let _refused = answer(&[Answer { command: "vkCreateRenderPass", after: 1, times: 1, result: -13, done: false }]);
        let activity = stage.launch();
        activity.open(UPRIGHT);
        stage.shows(&activity, &best);
        stage.rests();
        let before = counts();
        if what == "turns the phone" {
            activity.reshape(all_ways(UPRIGHT)[1]);
        } else {
            activity.leave();
            activity.come_back(UPRIGHT);
        }
        // Now there are lights, and they move.
        within(what, || calls(&before, "vkQueuePresentKHR") > 20);
        assert_eq!(stage.said("no northern lights"), 1, "somebody {what}: {:#?}", stage.phone.log());
        stage.end(&activity);
    }
}

/// And so do the stars. (What else shines at night needs no file.) If theirs cannot be read there are none,
/// and the log says why.
#[test]
fn e2e_on_android_stars_come_out_of_the_package() {
    const NIGHT: f64 = 1.7661e9;
    const STARRY: Features = Features::ALL.with(Features::STARS);
    let _gpu = on_android();
    // Over the edge of the Earth, from as high as a space station flies. (Android has no room for more options.)
    let from = |shape| looking((20.0, 10.0, 4.0e5), 0.0, -15.0, shape);
    let options = "--time 1.7661e9 --exposure 1e6 --tier 1 --no-aurora --no-dither --alt 4e5 --pitch -15";
    let mut beside = Beside::with(STARRY);
    let mut picture = |shape: Shape, parts: Features| {
        let view = View { exposure: NIGHT_EXPOSURE, ..seen_from(from(shape), shape, NIGHT) };
        beside.draw(&view, NIGHT, Sky::default(), with_a_sky(parts), 1)
    };
    let mut files = shipped().split_off(8);
    let stage = Stage::with(options, files.clone());
    let activity = stage.launch();
    activity.open(UPRIGHT);
    for shape in all_ways(UPRIGHT) {
        if shape != UPRIGHT {
            activity.reshape(shape);
        }
        let [with, without] = [STARRY, Features::ALL].map(|parts| picture(shape, parts));
        let lit = with.pixels.iter().zip(&without.pixels).filter(|(a, b)| a != b).count();
        assert!(100 * lit > with.pixels.len(), "{lit} pixels are of stars");
        stage.shows(&activity, &with);
    }
    assert_eq!(stage.said("no stars"), 0, "{:#?}", stage.phone.log());
    stage.end(&activity);
    drop(stage);

    files[0].breaks_after = Some(10_000);
    let stage = Stage::with(options, files);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    stage.shows(&activity, &picture(UPRIGHT, Features::ALL));
    assert_eq!(stage.said("no stars: stars.lights: the system cannot read it"), 1, "{:#?}", stage.phone.log());
    stage.end(&activity);
}

/// Drivers of Adreno 5xx crash on a set with nothing in it between two others (docs/DRIVERS.md). So no driver ever hears of one
/// from the whole program, whatever its parts have together. The land has three things in its set, and names, stars, and light
/// and shadow have one each. The tables of the air have six, and one kind of set with a single thing stands for whatever a program
/// does not have beside them.
#[test]
fn e2e_on_android_a_whole_start_has_no_set_with_nothing_in_it() {
    let _gpu = on_android();
    let stage = Stage::with(STILL, shipped());
    let journal = journal::record();
    let activity = stage.launch();
    activity.open(UPRIGHT);
    stage.rests();
    let lines = journal.take();
    drop(journal);
    let things = |line: &String| -> u32 {
        let (_, count) = line.split_once("bindingCount: ").expect("how many things are in it");
        count.split(',').next().and_then(|count| count.parse().ok()).expect("a number")
    };
    let mut sets: Vec<u32> = lines.iter().filter(|line| line.starts_with("vkCreateDescriptorSetLayout(")).map(things).collect();
    sets.sort_unstable();
    assert_eq!(sets, [1, 1, 1, 1, 3, 6], "how many things are in each set, {:#?}", stage.phone.log());
    stage.end(&activity);
}

/// Android ends an activity and makes another one in its place: because of another wallpaper, because
/// people want everything to be larger, or, while they look at something else, because it needs the
/// memory, and then the whole process ends. They come back to where they were.
#[test]
fn e2e_on_android_the_flight_goes_on_where_it_was() {
    let _gpu = on_android();
    // (Lines are wider when there are more pixels to a point, so there are none.)
    let mut beside = Beside::with(Features::ALL.without(Features::GRATICULE));
    let options = format!("{STILL} --no-graticule");
    let mut stage = Stage::new(&options);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    // Two fingers go apart and around each other, and take the globe with them.
    let mut alone = Alone::new(UPRIGHT);
    activity.inputs(vec![alone.down(0, -10.0, 0.0), alone.down(1, 10.0, 0.0)]);
    for places in [[(0, -14.0, -9.0), (1, 14.0, 9.0)], [(0, -5.0, -20.0), (1, 9.0, 18.0)]] {
        activity.input(alone.after(0.1).moved(&places));
        stage.shows(&activity, &beside.picture(alone.camera, UPRIGHT));
    }
    activity.inputs(vec![alone.after(1.0).up(1, 9.0, 18.0), alone.after(1.0).up(0, -5.0, -20.0)]);
    let there = beside.picture(alone.camera, UPRIGHT);
    assert!(there.steps_from(&activity) <= 1 && beside.picture(usual(UPRIGHT), UPRIGHT).steps_from(&activity) > 50);

    // Another wallpaper. And from there it goes on as ever.
    let left = activity.make_way();
    let goes_on = "goes on where it was";
    assert_eq!(stage.said(goes_on), 0);
    let activity = stage.goes_on_with(&left, UPRIGHT, &there);
    assert_eq!(stage.said(goes_on), 1);
    alone.fingers = Fingers::default();
    alone.hand = Hand::default();
    activity.input(alone.down(0, -5.0, -4.0));
    activity.input(alone.after(0.1).moved(&[(0, 9.0, 12.0)]));
    let further = beside.picture(alone.camera, UPRIGHT);
    assert_ne!(there.pixels, further.pixels, "nothing has moved");
    stage.shows(&activity, &further);
    activity.input(alone.after(1.0).up(0, 9.0, 12.0));
    stage.rests_with(&activity, &further);

    // Everything is larger, and the phone was turned meanwhile.
    stage.phone.set_dots(480);
    let left = activity.make_way();
    let turned = UPRIGHT.turned();
    alone.camera.fov_y = usual(turned).fov_y;
    let sideways = beside.picture(alone.camera, turned);
    let activity = stage.goes_on_with(&left, turned, &sideways);
    assert_eq!(stage.said("starts on API level 34, 3 pixels to a point"), 1);

    // The process ends too. Nobody has touched it since, but what it leaves is as good.
    let left = activity.make_way();
    drop(stage);
    stage = Stage::new(&options);
    let activity = stage.goes_on_with(&left, UPRIGHT, &further);
    stage.end(&activity);
    drop(stage);

    // Whoever wants to see something else begins there, and so does whoever gets nothing of any use.
    let mut useless = left.clone();
    let mark = left.windows(7).position(|bytes| bytes == b"FLIGHT\0").expect("a flight");
    useless[mark + 8..mark + 16].fill(0xff);
    let elsewhere = format!("{AT_REST} --no-graticule --alt 9e6"); // (a phone takes 91 characters)
    // (As the gate says it, wherever it finds something. The words that were expected here at first were
    // never anybody's.)
    let begins = "begins at its start: malformed: a place that nobody flies to at byte 8";
    for (options, left, height, said) in [(&elsewhere, &left, 9.0e6, 0), (&options, &useless, 1.7e7, 1)] {
        let stage = Stage::new(options);
        let activity = stage.goes_on_with(left, UPRIGHT, &beside.picture(start(20.0, 10.0, height, UPRIGHT), UPRIGHT));
        assert_eq!([goes_on, begins].map(|what| stage.said(what)), [0, said], "{:#?}", stage.phone.log());
        stage.end(&activity);
    }
}

/// Whoever has a keyboard finds everything as they left it: the time and the light, how well it is
/// drawn, and what is shown. What was not to be had then is there as soon as it can be.
#[test]
fn e2e_on_android_what_keys_have_changed_stays_so() {
    let _gpu = on_android();
    let press = |activity: &Activity<'_>, key: Key, down: bool| {
        let action = if down { ndk::AKEY_EVENT_ACTION_DOWN } else { ndk::AKEY_EVENT_ACTION_UP };
        activity.input(Input::Key { code: code_from_key(key), action, repeats: 0, keyboard_first: false });
    };
    let stage = Stage::new(STILL);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    let mut beside = Beside::new();
    let mut picture = |parts: Features, exposure: f32, tier: u8| {
        let view = View { exposure, ..seen_from(usual(UPRIGHT), UPRIGHT, TIME) };
        beside.draw(&view, TIME, Sky::default(), with_a_sky(parts), tier)
    };
    // It begins as the options say, with the second tier: they count from 0, and the log and the keys from 1.
    // (This was held against a picture of the third one at first, which is another.)
    stage.shows(&activity, &picture(Features::ALL, 1.0, 1));
    // The third tier, half as bright, no graticule: this can be told in advance. And the world has as many pixels as the GPU does in time,
    // which nobody sees at rest.
    for key in [Key::Digit3, Key::Minus, Key::G, Key::Digit5] {
        press(&activity, key, true);
        press(&activity, key, false);
    }
    let darker = picture(Features::ALL.without(Features::GRATICULE), 0.5, 2);
    stage.shows(&activity, &darker);
    // And how long somebody holds down a key that moves the sun, that cannot.
    press(&activity, Key::Period, true);
    within("the sun moves", || darker.steps_from(&activity) > 20);
    press(&activity, Key::Period, false);
    stage.rests();
    let (last, tiers) = (Picture::of(&activity), ["tier 3", "tier 2"].map(|tier| stage.said(tier)));
    let left = activity.make_way();
    assert_eq!(scale_left_at(&left), 0.0, "the options had fixed it, and a key has undone that");
    let activity = stage.goes_on_with(&left, UPRIGHT, &last);
    within("how well it is drawn", || stage.said("tier 3") > tiers[0]);
    stage.rests_with(&activity, &last);
    assert_eq!(stage.said("tier 2"), tiers[1], "{:#?}", stage.phone.log());
    assert_eq!(stage.said("no land: land.mosaic"), 2, "each time it is missed");
    let left = activity.make_way();
    assert_eq!(scale_left_at(&left), 0.0, "it goes by the options again");
    drop(stage);

    // With everything in its package.
    let stage = Stage::with(STILL, shipped());
    let activity = stage.launch_again(&left);
    activity.open(UPRIGHT);
    within("land and names", || activity.life().window.and_then(vulkan::shown).is_some() && last.steps_from(&activity) > 20);
    assert_eq!([stage.said("goes on where it was"), stage.said("no land")], [1, 0], "{:#?}", stage.phone.log());
    stage.end(&activity);
}

/// Android keeps what a flight has left while a newer package is installed over the older one, and hands it to the newer. A part
/// that is new there was not on when it was left, though nobody had switched it off. So that one is on as at every start, and what
/// somebody has switched stays as it was.
///
/// What the first version has left does not say which parts there were. So nothing of that is taken up, and all begins as at the
/// start: that happens once. (Until 2026-12-25 it was to happen with each package that has a part more, and this expected that the
/// second kind begins at its start as well. The owner of this project has decided that day that it is for once only.)
///
/// The second version has left all but how large the world was drawn, which nobody could switch: that is taken up, and the world goes
/// by itself.
#[test]
fn e2e_on_android_a_newer_package_begins_with_all_of_its_parts() {
    let _gpu = on_android();
    let mut beside = Beside::new();
    let mut picture = |parts: Features| {
        let view = View { exposure: 1.0, ..seen_from(usual(UPRIGHT), UPRIGHT, TIME) };
        beside.draw(&view, TIME, Sky::default(), with_a_sky(parts), 1)
    };
    let (start, without) = (picture(Features::ALL), picture(Features::ALL.without(Features::GRATICULE)));
    let stage = Stage::new(STILL);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    stage.shows(&activity, &start);
    for action in [ndk::AKEY_EVENT_ACTION_DOWN, ndk::AKEY_EVENT_ACTION_UP] {
        activity.input(Input::Key { code: code_from_key(Key::G), action, repeats: 0, keyboard_first: false });
    }
    stage.shows(&activity, &without);
    let left = activity.make_way();
    drop(stage);

    // What the first two versions left: the same without its last numbers, and one byte before it says how long it is.
    let mark = left.windows(7).position(|bytes| bytes == b"FLIGHT\0").expect("a flight");
    let [first, second] = [(1, 84), (2, 88)].map(|(version, long)| {
        let (says, rest) = (left[mark - 1] - (92 - long), &left[mark + 8..mark + usize::from(long)]);
        [&left[..mark - 1], &[says], b"FLIGHT\0", &[version], rest, &left[mark + 92..]].concat()
    });
    // And what a program leaves that is like this one, but for the newest part: it has none.
    let parts = |left: &[u8]| {
        let mark = left.windows(7).position(|bytes| bytes == b"FLIGHT\0").expect("a flight");
        [76, 84].map(|at| u32::from_le_bytes(left[mark + at..mark + at + 4].try_into().unwrap()))
    };
    let [on, there_are] = parts(&left);
    // (That is the newest of those that are on at first. What came after it is on only if somebody names a file with it.)
    let (grid, newest) = (Features::GRATICULE.0, 1 << on.ilog2());
    assert_eq!((on & grid, newest), (0, Features::AURORA_IMAGE.0), "one was switched off, and the newest is on at first");
    let knowing = |known: u32| {
        let mut other = left.clone();
        for (at, word) in [(76, on & known), (84, known)] {
            other[mark + at..mark + at + 4].copy_from_slice(&word.to_le_bytes());
        }
        other
    };
    // And one that has that part, but neither photos of the ground nor what covers the land.
    let (fewer, older) = (knowing(newest - 1), knowing(2 * newest - 1));
    assert!(there_are > 2 * newest - 1);
    // (The options have fixed how large the world is, and so says what a program of this version leaves.)
    let all = [
        (&left, &without, true, 1.0),
        (&first, &start, false, 1.0),
        (&second, &without, true, 0.0),
        (&fewer, &without, true, 1.0),
        (&older, &without, true, 1.0),
    ];
    for (left, want, goes_on, scale) in all {
        let stage = Stage::new(STILL);
        let activity = stage.goes_on_with(left, UPRIGHT, want);
        let refused =
            if goes_on { "begins at its start" } else { "begins at its start: not supported: another version than 2 or 3 at byte 7" };
        let said = ["goes on where it was", refused].map(|what| stage.said(what));
        assert_eq!(said, [usize::from(goes_on), usize::from(!goes_on)], "{:#?}", stage.phone.log());
        // Whatever it began with, it has all of its parts now, and leaves which ones these are.
        let is_on = if goes_on { on } else { on | grid };
        let left = activity.make_way();
        assert_eq!((parts(&left), scale_left_at(&left)), ([is_on, there_are], scale), "{:#?}", stage.phone.log());
    }
}

/// What covers the land and photos of the ground are on if somebody names a file with them. Whoever comes back to such a flight finds it as they left
/// it, and what they have switched off is off. And a flight that an older package left, which knew nothing of either, goes on with them, and with all
/// else that it says. (A flight with something on that the program did not know to be a part would be taken for damaged, and begin at its start.)
#[test]
fn e2e_on_android_a_flight_goes_on_with_cover_and_with_photos() {
    let _gpu = on_android();
    let older = 2 * Features::AURORA_IMAGE.0 - 1;
    for (option, part, file) in
        [("--cover", Features::COVER, e2e::cover::stripes(40)), ("--photos", Features::PHOTOS, e2e::photos::file(700.0))]
    {
        // (Android has no room for a long name.)
        let path = std::env::temp_dir().join(format!("atlas{option}-{}", std::process::id()));
        std::fs::write(&path, file).expect("write");
        let options = format!("--time 1.75e9 {option} {}", path.display());
        let comes_to = |left: &[u8], goes_on: bool, switches: bool| {
            let stage = Stage::with(&options, shipped().into_iter().filter(|file| file.name == "ground.heights").collect());
            let activity = stage.launch_again(left);
            activity.open(UPRIGHT);
            stage.rests();
            let said = ["goes on where it was", "begins at its start"].map(|what| stage.said(what));
            assert_eq!(said, [usize::from(goes_on), 0], "{option}: {:#?}", stage.phone.log());
            if switches {
                for action in [ndk::AKEY_EVENT_ACTION_DOWN, ndk::AKEY_EVENT_ACTION_UP] {
                    activity.input(Input::Key { code: code_from_key(Key::G), action, repeats: 0, keyboard_first: false });
                }
                stage.rests();
            }
            activity.make_way()
        };
        let left = comes_to(&[], false, true);
        let mark = left.windows(7).position(|bytes| bytes == b"FLIGHT ").expect("a flight");
        let word = |at: usize| u32::from_le_bytes(left[mark + at..mark + at + 4].try_into().unwrap());
        assert_eq!(word(76) & (part.0 | Features::GRATICULE.0), part.0, "it is on, and the grid is not");
        let mut from_an_older_one = left.clone();
        for (at, word) in [(76, word(76) & older), (84, older)] {
            from_an_older_one[mark + at..mark + at + 4].copy_from_slice(&word.to_le_bytes());
        }
        for before in [&left, &from_an_older_one] {
            assert!(comes_to(before, true, false) == left, "{option}: something else than was left");
        }
        std::fs::remove_file(&path).expect("clean up");
    }
}

/// While a phone sleeps, the clock that a program measures time with stands still, and the Earth does
/// not. Whoever wakes it finds the sun where it is.
#[test]
fn e2e_on_android_the_sun_is_where_it_is_after_a_sleep() {
    const HALF_A_DAY: f64 = 12.0 * 3600.0;
    let _gpu = on_android();
    let stage = Stage::new("--exposure 1 --tier 1 --no-aurora --no-dither");
    let activity = stage.launch();
    activity.open(UPRIGHT);
    let mut beside = Beside::new();
    let mut in_seconds = |seconds: f64| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("after 1970").as_secs_f64();
        let (view, sky) = (seen_from(usual(UPRIGHT), UPRIGHT, now + seconds), Sky::default());
        beside.draw(&view, now + seconds, sky, with_a_sky(Features::ALL), 1)
    };
    // (Another one is drawn when the sun has moved by a hundredth of a degree.)
    let mut comes = |slept: f64| {
        let mut looks = 0;
        while in_seconds(slept).steps_from(&activity) > 2 {
            looks += 1;
            assert!(looks < 1000, "the sun is not where it should be after {slept} s");
        }
    };
    comes(0.0);
    activity.leave();
    stage.phone.sleep(HALF_A_DAY);
    activity.come_back(UPRIGHT);
    comes(HALF_A_DAY);
    // Whatever the time of day is, it is another one then.
    assert!(in_seconds(0.0).steps_from(&activity) > 20);
    stage.end(&activity);
}

/// A surface that can be made and never shows anything, whatever it is that does not work, is no
/// reason to try for ever: the program ends, and the log says why.
#[test]
fn e2e_on_android_a_surface_that_is_of_no_use_ends_it() {
    let _gpu = on_android();
    let picture = Beside::new().picture(usual(UPRIGHT), UPRIGHT);
    for (command, done) in [("vkCreateSwapchainKHR", false), ("vkAcquireNextImageKHR", false), ("vkQueuePresentKHR", true)] {
        let stage = Stage::new(STILL);
        let activity = stage.launch();
        activity.open(UPRIGHT);
        stage.shows(&activity, &picture);
        stage.rests();
        let begin = Instant::now();
        let result = VK_ERROR_SURFACE_LOST_KHR;
        let answers = answer(&[Answer { command, after: 0, times: u64::MAX, result, done }]);
        activity.does(Do::ReplaceWindow(UPRIGHT));
        within("it gives up", || activity.life().finishing);
        assert_eq!(answers.given(), 7, "{command}");
        drop(answers);
        let log = stage.phone.log();
        assert_eq!(stage.said("has lost its surface (7 in a row): the surface is gone"), 1, "{command}: {log:#?}");
        assert_eq!(stage.said("error: the surface is gone"), 1, "{command}: {log:#?}");
        assert!(stage.said("has lost its surface") <= 1 + begin.elapsed().as_secs() as usize, "{command}: {log:#?}");
        activity.end();
        assert_eq!(stage.phone.faults(), [""; 0]);
    }
}

/// The GPU hangs in the middle of a frame, and every wait for it is in vain. The system gets its
/// window back after the frame's two seconds and two more, before it asks people whether they want to
/// end this. What the GPU may be using is left as it is, and in nobody's way: the next activity begins
/// anew.
#[test]
fn e2e_on_android_a_gpu_that_hangs_holds_nobody_up_for_long() {
    const LIMIT: u64 = 2_000_000_000;
    let _gpu = on_android();
    let picture = Beside::new().picture(usual(UPRIGHT), UPRIGHT);
    let stage = Stage::new(STILL);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    stage.shows(&activity, &picture);
    let busy = vulkan::busy();
    let asked = activity.begin(Do::Redraw);
    within("it is in the middle of a frame", vulkan::somebody_waits);
    let hangs = answer(&[Answer { command: "vkWaitForFences", after: 0, times: u64::MAX, result: VK_TIMEOUT, done: false }]);
    let journal = journal::record();
    asked.wait();
    activity.does_all(&[Do::Focus(false), Do::Pause, Do::TakeWindow]);
    let lines = journal.take();
    drop(journal);
    // (The frame waits for an image, and that has its limit too. It was handed over before this.)
    let limit = |line: &String| line.strip_prefix("vkWaitForFences(")?.trim_end_matches(')').rsplit(", ").next()?.parse::<u64>().ok();
    let limits: Vec<u64> = lines.iter().filter_map(limit).collect();
    assert!(matches!(limits[..], [once] if once <= LIMIT), "the waits after the frame's: {limits:?}");
    assert_eq!(lines.iter().find(|line| line.starts_with("vkDestroy") || line.starts_with("vkFree")), None);
    within("it ends", || activity.life().finishing);
    for line in ["a picture is late: GPU did not finish the frame in time", "error: GPU did not finish the frame in time"] {
        assert_eq!(stage.said(line), 1, "\"{line}\" is not in {:#?}", stage.phone.log());
    }
    activity.does_all(&[Do::Stop, Do::Destroy]);
    drop((hangs, busy));
    let next = stage.launch();
    next.open(UPRIGHT);
    stage.shows(&next, &picture);
    next.end();
    assert_eq!((stage.said("is gone"), stage.phone.windows(), stage.phone.faults()), (2, 0, Vec::new()));
    drop(stage);
    let stage = Stage::new(STILL);
    let another = stage.launch();
    another.open(UPRIGHT);
    stage.shows(&another, &picture);
    stage.end(&another);
}

/// What is wrong is in the log, and the program ends: people see that something is.
#[test]
fn e2e_on_android_what_is_wrong_is_said_and_ends_it() {
    let _gpu = on_android();
    let none = Answer { command: "vkCreateDevice", after: 0, times: 1, result: VK_ERROR_INCOMPATIBLE_DRIVER, done: false };
    for (options, answers, why) in [
        ("--tier high", None, "error: --tier: cannot parse 'high'"),
        ("--kp /no/such/file", None, "error: /no/such/file: "),
        ("", Some(answer(&[none])), "error: vkCreateDevice failed with VkResult -9"),
    ] {
        let stage = Stage::new(options);
        let activity = stage.launch();
        activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
        within("it wants to end", || activity.life().finishing);
        assert_eq!(stage.said(why), 1, "{:#?}", stage.phone.log());
        activity.end();
        drop(answers);
    }
}

/// Whoever wants to know what the program could ever send finds all of it in the log, as the document has it,
/// and nothing else happens.
#[test]
fn e2e_on_android_the_log_has_every_request_if_somebody_asks() {
    let _gpu = on_android();
    let document = include_str!("../../../docs/parts/ask.md");
    let (_, rest) = document.split_once("<!-- What `atlas --requests` prints. -->\n").expect("where it begins");
    let (all, _) = rest.split_once("<!-- That is all of it. -->").expect("where it ends");
    let before = counts();
    let stage = Stage::new("--requests");
    let activity = stage.launch();
    activity.does_all(&[Do::Start, Do::Resume, Do::GiveWindow(UPRIGHT)]);
    within("it wants to end", || activity.life().finishing);
    // (What the system says to the activity meanwhile may come between two lines.)
    let log = stage.phone.log();
    let mut said = log.iter();
    for line in all.lines().filter(|line| !line.is_empty()) {
        assert!(said.any(|one| one == line), "\"{line}\" is not where it should be in {log:#?}");
    }
    assert_eq!(calls(&before, "vkCreateInstance"), 0, "nothing is drawn");
    activity.end();
    assert_eq!(stage.phone.faults(), [""; 0]);
}

/// A driver may take long for a program, or crash over one. So the log says first which phone this is, then what its
/// GPU is, and then of every program what it is, before the driver has it: whatever happens there, the last line
/// says over what. And in the end how long people waited for the first picture, and for how much of that these
/// programs were made.
#[test]
fn e2e_on_android_the_log_names_every_program_before_it_is_made() {
    const MADE: &str = "vkCreateGraphicsPipelines";
    let _gpu = on_android();
    // (Somewhere where there are names in the picture.)
    let stage = Stage::with(&format!("{AT_REST} --lat 46 --lon 8 --alt 8e5"), shipped());
    let activity = stage.launch();
    let before = counts();
    activity.open(UPRIGHT);
    within("the first picture", || stage.said("the first picture is on its way") > 0);
    within("names", || stage.said("makes a program: what draws names") > 0);
    stage.rests();
    let (log, made) = (stage.phone.log(), calls(&before, MADE) as usize);
    assert!(log[0].starts_with("on a Nobody Stand-in (paper) with Android 14"), "{log:#?}");
    let place = |what: &str| log.iter().position(|line| line.starts_with(what)).unwrap_or_else(|| panic!("no \"{what}\": {log:#?}"));
    let announced: Vec<usize> = (0..log.len()).filter(|n| log[*n].starts_with("makes a program: ")).collect();
    assert!(place("Atlas on ") < announced[0], "{log:#?}");
    assert_eq!(announced.len(), made, "{log:#?}");
    // (Nobody else speaks in between: it is one thread that has them made and writes this.)
    let of_the_program = |n: usize| log[n + 1..].iter().find(|line| line.starts_with("made in ") && line.ends_with(" ms"));
    assert!(announced.iter().all(|n| of_the_program(*n).is_some()), "{log:#?}");
    assert_eq!(stage.said("made in "), made);
    for what in [
        "what counts areas",
        "what paints areas",
        "what draws lines",
        "what draws names",
        "what fills the table of the air",
        // ("Quality 2 of 4" until 2026-12-24, when the air was still worked out anew for every pixel.)
        "the globe, air out of a table, sun, land, ice, rivers, borders, Moon, planets, stars, relief, grid",
    ] {
        assert!(place(&format!("makes a program: {what}")) < log.len());
    }
    let first = &log[place("the first picture is on its way after ")];
    let numbers: Vec<usize> = first.split(' ').filter_map(|word| word.parse().ok()).collect();
    let until_then = announced.iter().filter(|n| **n < place("the first picture")).count();
    assert!(numbers[1] == until_then && numbers[0] >= numbers[2], "{until_then} programs: {first}");
    assert_eq!(stage.phone.errors(), [""; 0]);
    stage.end(&activity);
}

/// If the driver does not make one, the line above what went wrong says which. That is an error, for whoever
/// looks for nothing else, and what the program says of itself is not.
#[test]
fn e2e_on_android_what_went_wrong_is_an_error_in_the_log() {
    let _gpu = on_android();
    let stage = Stage::with(STILL, shipped());
    let activity = stage.launch();
    // (Of the land the first one counts, the second one paints.)
    let refuses = Answer { command: "vkCreateGraphicsPipelines", after: 1, times: 1, result: VK_ERROR_OUT_OF_HOST_MEMORY, done: false };
    let answers = answer(&[refuses]);
    activity.open(UPRIGHT);
    within("a picture without land", || stage.said("the first picture is on its way") > 0);
    assert_eq!(answers.given(), 1);
    drop(answers);
    let (log, errors) = (stage.phone.log(), stage.phone.errors());
    let [error] = &errors[..] else { panic!("{errors:#?}") };
    assert!(error.starts_with("no land: ") && error.contains("vkCreateGraphicsPipelines"), "{error}");
    let before = log.iter().position(|line| line == error).and_then(|n| log.get(n - 1));
    assert_eq!(before.map(String::as_str), Some("makes a program: what paints areas"), "{log:#?}");
    activity.end();
    assert_eq!(stage.phone.faults(), [""; 0]);
}

/// Android 10 waits for an image of the display as long as it takes, whatever it was told, and writes a line to the
/// log each time that it was told anything else. So there it is not, and from the next Android on it is.
#[test]
fn e2e_on_android_10_has_no_reason_to_complain() {
    let _gpu = on_android();
    for (level, limited) in [(29, false), (30, true)] {
        let stage = Stage { phone: Phone::new(&Model { options: STILL.into(), level, ..Model::default() }) };
        let journal = journal::record();
        let activity = stage.launch();
        activity.open(UPRIGHT);
        within("the first picture", || stage.said("the first picture is on its way") > 0);
        stage.rests();
        let lines = journal.take();
        drop(journal);
        let asks = lines.iter().filter_map(|line| line.strip_prefix("vkAcquireNextImageKHR("));
        // (The device, the swapchain, and then the nanoseconds.)
        let limits: Vec<u64> = asks.filter_map(|line| line.split(", ").nth(2)?.parse().ok()).collect();
        assert!(!limits.is_empty(), "{lines:#?}");
        assert!(limits.iter().all(|limit| if limited { *limit <= 2_000_000_000 } else { *limit == u64::MAX }), "level {level}: {limits:?}");
        // Nor is its display asked when it has shown a picture. If it was, Android 10 would call a window that is none as soon
        // as a swapchain goes that another one has replaced.
        let asked = lines.iter().any(|line| line.starts_with("vkGetPastPresentationTimingGOOGLE("));
        assert_eq!(asked, limited, "level {level}: {lines:#?}");
        stage.end(&activity);
    }
}

/// Without any options: the light, the time and the quality are those of the moment. The log says
/// what it runs on, for whoever has to find out from there why it does not.
#[test]
fn e2e_on_android_the_log_says_what_it_runs_on() {
    let _gpu = on_android();
    let stage = Stage::new("");
    let activity = stage.launch();
    activity.open(UPRIGHT);
    let window = activity.life().window.expect("a window");
    within("a picture", || vulkan::shown(window).is_some_and(|seen| seen.pixels.chunks_exact(4).any(|p| p[0] > 40)));
    within("where it is, and what a picture costs", || stage.said("tier") > 0);
    let beside = Beside::new();
    let device = beside.engine.device();
    for line in [
        format!("Atlas on {}, Vulkan 1.", device.name()),
        format!("the GPU's clock has {} bits and ticks every {} ns", device.timestamp_bits, device.timestamp_period),
        "90 x 160 at 2 pixels to a point, 60 Hz".into(),
        "Atlas  20.000° 10.000°  17000 km".into(),
    ] {
        assert_eq!(stage.said(&line).min(1), 1, "\"{line}\" is not in {:#?}", stage.phone.log());
    }
    // The key that ends it on a desk does so here.
    let code = code_from_key(Key::Escape);
    activity.input(Input::Key { code, action: ndk::AKEY_EVENT_ACTION_DOWN, repeats: 0, keyboard_first: false });
    within("it wants to end", || activity.life().finishing);
    stage.end(&activity);
}

/// Nobody knows how fast the GPU of a phone is before it has drawn something. So in motion the first
/// pictures are the cheapest ones, and better ones come when it has shown that it has the time for
/// them. One that says that a picture takes no time at all has shown nothing. Whoever asks for a
/// quality begins with that.
#[test]
fn e2e_on_android_quality_begins_low_and_climbs() {
    let _gpu = on_android();
    // How long a tick of the GPU's clock is, against what it says otherwise: so short that all of it
    // seems to be drawn in microseconds, however busy this machine is, or nothing.
    for (ticks, options, first, last) in [(1.0e-3, "", 1, 4), (0.0, "", 1, 1), (0.0, " --tier 1", 2, 2)] {
        let _clock = change_reports(move |report| {
            if let Report::Device(device) = report {
                device.limits.timestampPeriod *= ticks;
            }
        });
        let stage = Stage::new(&format!("--time 1.75e9 --exposure 1 --no-aurora{options}"));
        let activity = stage.launch();
        activity.open(UPRIGHT);
        let before = counts();
        stage.lets_time_fly(&activity);
        // (One tier more takes 30 pictures. If this machine stands still it takes more. Until 2026-12-25 this waited for three
        // lines as well. But a line comes only when there is something new to say, and on a machine with nothing else to do
        // there were sixty pictures in every second, and never a third one.)
        within_looks(
            FOR_600_PICTURES,
            || stage.pictures_and_lines(&before),
            || {
                let pictures = calls(&before, "vkQueuePresentKHR");
                pictures > 600 || (pictures > 150 && stage.tiers().iter().any(|tier| *tier >= last))
            },
        );
        let tiers = stage.tiers();
        assert_eq!((tiers[0], tiers.iter().max()), (first, Some(&last)), "{tiers:?}: {:#?}", stage.phone.log());
        stage.end(&activity);
    }
}

/// The first picture is one as in flight. The best one takes the GPU many times as long, and its program has
/// to be made first: so it comes when nothing has moved for a moment. A finger that lies on the screen may
/// move at any time, so it waits until that has left. When the finger does move, nothing has to be made.
#[test]
fn e2e_on_android_the_best_picture_waits_for_a_moment_of_rest() {
    const MOMENT: Duration = Duration::from_millis(300);
    let _gpu = on_android();
    let mut beside = Beside::new();
    let mut from = |camera| {
        [0, 3].map(|tier| beside.draw(&seen_from(camera, UPRIGHT, TIME), TIME, Sky::default(), with_a_sky_in_steps(Features::ALL), tier))
    };
    let mut alone = Alone::new(UPRIGHT);
    let [quick, best] = from(alone.camera);

    // (The world has all pixels in flight, too, for pictures of that are compared. How many it had otherwise goes by how quick this computer is.)
    let stage = Stage::new("--scale 1 --time 1.75e9 --exposure 1 --no-aurora --no-dither --no-air-table");
    let (activity, images) = (stage.launch(), vulkan::ration(0));
    opens_with_one_picture(&activity, UPRIGHT);
    let first = |quick: &Picture, best: &Picture| {
        let window = activity.life().window.expect("a window");
        within("the first picture", || vulkan::shown(window).is_some());
        assert_eq!(quick.differs_from(&activity), "", "the first picture\n{:#?}", stage.phone.log());
        assert_ne!(best.differs_from(&activity), "", "one cannot be told from the other");
    };
    // It takes longer than such a moment. That is no rest: nobody has seen anything yet.
    within("it is being drawn", vulkan::somebody_waits);
    std::thread::sleep(MOMENT);
    let begin = Instant::now();
    images.more(1);
    first(&quick, &best);
    within("the next one is being drawn", vulkan::somebody_waits);
    assert!(begin.elapsed() >= MOMENT, "the next one after {:?}", begin.elapsed());
    images.more(1);
    stage.shows(&activity, &best);
    drop(images);

    // The finger takes the ground along, and lies still.
    let (down, moved) = (alone.down(0, -5.0, -4.0), alone.after(0.1).moved(&[(0, 6.0, 8.0)]));
    let [quick_there, _] = from(alone.camera);
    let before = counts();
    activity.inputs(vec![down, moved]);
    stage.shows(&activity, &quick_there);
    stage.rests_with(&activity, &quick_there);
    // It goes on, lies still again, and leaves. It may be back at once, and so the best one waits for a whole
    // moment from then on.
    let moved = alone.after(1.0).moved(&[(0, 2.0, 3.0)]);
    let [quick_there, best_there] = from(alone.camera);
    let images = vulkan::ration(1);
    activity.input(moved);
    stage.shows(&activity, &quick_there);
    std::thread::sleep(MOMENT / 3);
    let begin = Instant::now();
    activity.input(alone.after(1.0).up(0, 2.0, 3.0));
    within("the best one is being drawn", vulkan::somebody_waits);
    assert!(begin.elapsed() >= MOMENT, "the best one after {:?}", begin.elapsed());
    drop(images);
    stage.shows(&activity, &best_there);
    assert_eq!(calls(&before, "vkCreateGraphicsPipelines"), 0, "all of them were there");

    // Whoever comes back from something else sees one soon as well.
    activity.leave();
    let images = vulkan::ration(1);
    activity.come_back(UPRIGHT);
    first(&quick_there, &best_there);
    drop(images);
    stage.rests_with(&activity, &best_there);
    stage.end(&activity);
}

/// The best picture takes a slow phone nearly half a second. A finger may come and be gone meanwhile, and the program
/// finds all of that at once. It was a movement all the same: the next picture is a quick one, for the next stroke may
/// follow, and the best one waits for a moment of rest again. (Until 2026-12-24 it was drawn at once, and whoever
/// strokes again and again waited for one after the other. A test here failed now and then on a slow machine, for
/// two strokes brought one picture and not two.)
#[test]
fn e2e_on_android_a_stroke_that_nobody_saw_was_a_movement() {
    let _gpu = on_android();
    let mut beside = Beside::new();
    let mut from = |camera| {
        [0, 3].map(|tier| beside.draw(&seen_from(camera, UPRIGHT, TIME), TIME, Sky::default(), with_a_sky_in_steps(Features::ALL), tier))
    };
    let mut alone = Alone::new(UPRIGHT);
    let [quick, best] = from(alone.camera);
    // (It lies still before it leaves, so nothing goes on by itself.)
    let stroke = vec![alone.down(0, -5.0, -4.0), alone.after(0.1).moved(&[(0, 6.0, 8.0)]), alone.after(1.0).up(0, 6.0, 8.0)];
    let [quick_there, best_there] = from(alone.camera);

    // (The world has all pixels in flight, too, for pictures of that are compared. How many it had otherwise goes by how quick this computer is.)
    let stage = Stage::new("--scale 1 --time 1.75e9 --exposure 1 --no-aurora --no-dither --no-air-table");
    let (activity, images) = (stage.launch(), vulkan::ration(1));
    opens_with_one_picture(&activity, UPRIGHT);
    stage.shows(&activity, &quick);
    within("the best one is being drawn", vulkan::somebody_waits);
    activity.inputs(stroke);
    let next = |old: &Picture, new: &Picture, what: &str| {
        images.more(1);
        within(what, || !old.differs_from(&activity).is_empty());
        assert_eq!(new.differs_from(&activity), "", "{what}\n{:#?}", stage.phone.log());
    };
    next(&quick, &best, "the best picture of where it began");
    next(&best, &quick_there, "a quick one of where it led");
    next(&quick_there, &best_there, "the best one of that");
    drop(images);
    stage.rests_with(&activity, &best_there);
    stage.end(&activity);
}

/// Out of a table the air is the same in every tier. So by day the quick picture is the best one already: after a stroke there is
/// that, and then nothing is drawn any more. (With the air in steps there are two, as above.)
#[test]
fn e2e_on_android_a_picture_out_of_a_table_is_shown_once() {
    const SHOW: &str = "vkQueuePresentKHR";
    let _gpu = on_android();
    for (options, pictures) in [("", 1), (" --no-air-table", 2)] {
        // (All pixels in flight, too. After a smaller world there is always another picture, the one with all of them:
        // `e2e_on_android_a_world_that_moves_has_the_pixels_that_the_gpu_does_in_time`.)
        let stage = Stage::new(&format!("--scale 1 --time 1.75e9 --exposure 1 --no-aurora --no-dither{options}"));
        let activity = stage.launch();
        activity.open(UPRIGHT);
        within("the first picture", || activity.life().window.and_then(vulkan::shown).is_some());
        stage.rests();
        // (It lies still before it leaves, so nothing goes on by itself.)
        let (before, mut alone) = (counts(), Alone::new(UPRIGHT));
        activity.inputs(vec![alone.down(0, -5.0, -4.0), alone.after(0.1).moved(&[(0, 6.0, 8.0)]), alone.after(1.0).up(0, 6.0, 8.0)]);
        within("a picture of where it led", || calls(&before, SHOW) > 0);
        stage.rests();
        assert_eq!(calls(&before, SHOW), pictures, "so many pictures after a stroke{options}: {:#?}", stage.phone.log());
        stage.end(&activity);
    }
}

/// Down, a drag, the finger lies still for a while, and the drag goes on. However long it lies there nothing better is
/// begun, so what follows is seen with the first picture there is. (In the first log of a real phone the best picture
/// came as soon as a finger lay still, 150 times in five minutes, and took the GPU 0.11 to 0.16 s each time. That was the
/// program of before 2026-12-24, and whoever dragged on waited for it.)
#[test]
fn e2e_on_android_a_finger_that_lies_still_and_goes_on_waits_for_nothing() {
    let _gpu = on_android();
    let mut beside = Beside::new();
    let mut quick = |camera| beside.draw(&seen_from(camera, UPRIGHT, TIME), TIME, Sky::default(), with_a_sky(Features::ALL), 0);
    // (The world has all pixels in flight, too, for pictures of that are compared. How many it had otherwise goes by how quick this computer is.)
    let stage = Stage::new("--scale 1 --time 1.75e9 --exposure 1 --no-aurora --no-dither");
    let activity = stage.launch();
    activity.open(UPRIGHT);
    within("the first picture", || activity.life().window.and_then(vulkan::shown).is_some());
    stage.rests();
    let (before, mut alone) = (counts(), Alone::new(UPRIGHT));
    activity.input(alone.down(0, -9.0, -9.0));
    for (pictures, still) in [(0, 0.05), (1, 0.1), (2, 0.5), (3, 3.0)] {
        std::thread::sleep(Duration::from_secs_f64(still));
        assert_eq!(calls(&before, "vkQueuePresentKHR"), pictures, "there is another one after {still} s");
        let place = -4.0 + 4.0 * pictures as f32;
        activity.input(alone.after(still).moved(&[(0, place, place)]));
        stage.shows(&activity, &quick(alone.camera));
    }
    activity.input(alone.after(1.0).up(0, 8.0, 8.0));
    stage.end(&activity);
}

/// A finger goes on while a picture waits for the GPU. So the program waits first, and then looks where the finger is.
/// It does not wait until the GPU is done, or that would have nothing to do while the next picture is built: only as long
/// as the last picture took, less what the program needs itself. After the best picture, the last one for now, it does.
/// (There is a best one to be had by day only if the air is worked out anew for every pixel: see
/// `e2e_on_android_a_picture_out_of_a_table_is_shown_once`.)
/// (Until 2026-12-24 it looked first. On a phone that needs 20 ms for a picture the finger was 50 ms further when that was seen.)
/// (The world has all pixels here in flight, too: pictures of the flight are compared, and this GPU says that it is late with each.)
#[test]
fn e2e_on_android_a_picture_shows_where_the_finger_is_and_not_where_it_was() {
    /// So long, says the GPU, every picture takes it, and so long the driver needs to hand one over. In nanoseconds.
    const TAKES: u64 = 200_000_000;
    const HANDING_OVER: u64 = 40_000_000;
    /// An eighth of the two seconds that a phone waits for a frame. No wait before one is longer.
    const LONGEST: u64 = 250_000_000;
    let _gpu = on_android();
    let mut beside = Beside::new();
    let mut quick =
        |alone: &Alone| beside.draw(&seen_from(alone.camera, UPRIGHT, TIME), TIME, Sky::default(), with_a_sky_in_steps(Features::ALL), 0);
    let takes = Arc::new(AtomicU64::new(0));
    let (says, mut clock) = (takes.clone(), 1 << 30);
    let _times = change_reports(move |report| match report {
        Report::Device(device) => device.limits.timestampPeriod = 1.0,
        Report::Times(times) => {
            times.copy_from_slice(&[clock, clock + says.load(Ordering::Relaxed)]);
            clock += 1 << 30;
        }
        _ => {}
    });
    let stage = Stage::new("--scale 1 --time 1.75e9 --exposure 1 --no-aurora --no-dither --no-air-table");
    let activity = stage.launch();
    activity.open(UPRIGHT);
    within("the first picture", || activity.life().window.and_then(vulkan::shown).is_some());
    stage.rests();
    let (before, mut alone) = (counts(), Alone::new(UPRIGHT));
    let shown = || calls(&before, "vkQueuePresentKHR");
    let waits = |gpu: &vulkan::Held, pictures: u64| {
        within("the program waits for the GPU", || shown() == pictures && gpu.somebody_waits());
    };

    // It has drawn where the finger was, and waits. The finger goes on, twice. The next picture has the last place. If the
    // GPU says no times nobody knows when it is nearly done, and the program is one picture further when it waits. (One
    // stroke there and one back: near a pole it matters which way a finger has gone.)
    for (ns, pictures, back) in [(0, 2, 1.0), (TAKES, 1, -1.0)] {
        takes.store(ns, Ordering::Relaxed);
        activity.input(alone.after(1.0).down(0, -9.0 * back, -9.0 * back));
        let (gpu, before) = (vulkan::hold_the_gpu(), shown());
        for picture in 1..=pictures {
            activity.input(alone.after(0.1).moved(&[(0, (picture as f32 - 7.0) * back, -5.0 * back)]));
            within("a picture", || shown() == before + picture);
        }
        waits(&gpu, before + pictures);
        for place in [0.0, 4.0 * back] {
            activity.input(alone.after(0.1).moved(&[(0, place, place)]));
        }
        drop(gpu);
        stage.shows(&activity, &quick(&alone));
        assert_eq!(shown(), before + pictures + 1, "one of them shows where the finger had been");
        activity.input(alone.after(1.0).up(0, 4.0 * back, 4.0 * back));
        stage.rests();
    }

    // The longest that it waits for each of the next ones, while the driver takes its time.
    activity.input(alone.after(1.0).down(0, 4.0, 4.0));
    let (journal, slow) = (journal::record(), vulkan::slow_to_hand_over(Duration::from_nanos(HANDING_OVER)));
    for place in [5.0, 6.0, 7.0, 8.0] {
        activity.input(alone.after(0.1).moved(&[(0, place, place)]));
        stage.shows(&activity, &quick(&alone));
    }
    // Then the finger leaves, and the best picture comes, for which it waits. The next finger goes on as well.
    let (gpu, pictures) = (vulkan::hold_the_gpu(), shown());
    activity.input(alone.after(1.0).up(0, 8.0, 8.0));
    waits(&gpu, pictures + 1);
    drop(slow);
    activity.input(alone.after(1.0).down(0, 8.0, 8.0));
    for place in [6.0, 3.0] {
        activity.input(alone.after(0.1).moved(&[(0, place, place)]));
    }
    drop(gpu);
    stage.shows(&activity, &quick(&alone));
    assert_eq!(shown(), pictures + 2, "one of them shows where the finger had been");

    // After each picture it waits for the one before, and then for this one. (What is drawn beside it has half a minute. And
    // the last picture may be seen before anybody waits for it, so this waits until all is done.)
    stage.rests();
    let lines = journal.take();
    let limit = |line: &String| line.strip_prefix("vkWaitForFences(")?.trim_end_matches(')').rsplit(", ").next()?.parse::<u64>().ok();
    let after = lines.split(|line| line.starts_with("vkQueuePresentKHR("));
    let its_own = |limit: &u64| *limit <= LONGEST;
    let limits: Vec<u64> = after.skip(1).filter_map(|lines| lines.iter().filter_map(limit).rfind(its_own)).collect();
    let [in_motion @ .., best, _] = &limits[..] else { panic!("{limits:?}") };
    assert!(in_motion.len() == 4 && in_motion.iter().all(|limit| *limit <= TAKES - HANDING_OVER), "{limits:?}");
    assert!(in_motion.iter().any(|limit| *limit > TAKES / 4), "the GPU has nothing to do: {limits:?}");
    assert!(*best > TAKES, "{limits:?}");
    activity.input(alone.after(1.0).up(0, 3.0, 3.0));
    stage.end(&activity);
}

/// Before a picture the program waits for a quarter of a second at the most. The best one takes a weak phone longer. That
/// is no GPU that hangs, and whoever leaves just then gets all of its memory back. Here somebody has pressed the key for
/// that before the program begins to wait, so nothing comes between this wait and its end.
#[test]
fn e2e_on_android_a_picture_that_takes_long_is_no_gpu_that_hangs() {
    let _gpu = on_android();
    let mut beside = Beside::new();
    let stage = Stage::new(STILL);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    let mut alone = Alone::new(UPRIGHT);
    stage.shows(&activity, &beside.picture(alone.camera, UPRIGHT));
    stage.rests();
    activity.input(alone.down(0, -5.0, -4.0));
    let (before, journal, images) = (counts(), journal::record(), vulkan::ration(0));
    activity.input(alone.after(0.1).moved(&[(0, 6.0, 8.0)]));
    within("it is in the middle of a picture", vulkan::somebody_waits);
    let takes_long = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 1, result: VK_TIMEOUT, done: false }]);
    let code = code_from_key(Key::Escape);
    activity.input(Input::Key { code, action: ndk::AKEY_EVENT_ACTION_DOWN, repeats: 0, keyboard_first: false });
    images.more(1);
    within("it wants to end", || activity.life().finishing);
    assert_eq!((takes_long.given(), calls(&before, "vkQueuePresentKHR")), (1, 1), "the wait is one after a picture");
    drop(takes_long);
    stage.end(&activity);
    assert!(journal.take().iter().any(|line| line.starts_with("vkDestroyDevice(")), "all of it stays behind");
    assert_eq!(stage.said("a picture is late"), 0, "{:#?}", stage.phone.log());
}

/// A quick GPU is done with a picture long before the display takes it. If each were begun as soon as there is an image for it, all
/// that wait would be older than they have to be: here five of them, and each is there for 33 ms. As long as something moves
/// one is begun when the display has taken the one before the last. Then no more than one that is finished waits.
///
/// The program has to reckon when that is. It may be too early by what it cannot know: how long a picture is on its way to the
/// display, and when the next refresh is if nothing waits for one. This it knows, too, when the display has told of that
/// picture. (It is told how long a refresh is. No display keeps to that, and the second one here is slower by a fifteenth.)
///
/// (Until 2026-12-26 this counted how many waited when a picture was done: three at the most. But on a machine with much else to
/// do one picture may be longer on its way than a later one takes altogether, and then there were four.)
#[test]
fn e2e_on_android_pictures_do_not_queue_up_for_the_display() {
    let _gpu = on_android();
    let _images = change_surface_capabilities(|caps| caps.minImageCount = 6);
    for hertz in [30.0, 28.0] {
        let model = Model { refresh_rate: 30.0, options: STILL.into(), ..Model::default() };
        let stage = Stage { phone: Phone::new(&model) };
        let display = vulkan::refreshing(Duration::from_secs_f64(1.0 / hertz), steady_clock);
        let activity = stage.launch();
        activity.open(UPRIGHT);
        within("the first picture", || activity.life().window.and_then(vulkan::shown).is_some());
        stage.rests();
        let before = display.given().len();
        turns_until(&activity, "many pictures", || {
            // (There is always news from the system. The program looks at it when it is time to.)
            stage.phone.set_refresh_rate(30.0);
            display.given().len() > before + 40
        });
        let (given, refresh) = (display.given(), 1.0e3 / hertz);
        let ms = |from: u64, to: u64| (to as i64 - from as i64) as f64 * 1.0e-6;
        for next in 2..given.len() {
            // What the program reckons from: of all before these the display has told by now. (It does so when four others have come
            // and people have seen it.) And with one that came when nothing waited it begins anew.
            let last = &given[next.saturating_sub(8)..next - 1];
            let anew = last.iter().rposition(|picture| picture.waited == 1);
            let last = &last[anew.unwrap_or(0)..];
            let early = ms(given[next].begun, given[next - 2].taken);
            let on_its_way = last.iter().map(|picture| ms(picture.begun, picture.done)).fold(0.0, f64::max);
            let unknown = if anew.is_some() { refresh } else { 0.0 };
            let slower = last.len() as f64 * (refresh - 1.0e3 / 30.0);
            let may = on_its_way + unknown + slower;
            assert!(early <= may, "{hertz} Hz: picture {next} is begun {early:.1} ms too early, and {may:.1} may be: {given:?}");
        }
        drop(display);
        stage.end(&activity);
    }
}

/// Twice a second the log says how long after a finger was there a picture was seen. That is all that a phone can say of a drag that
/// lags. It counts from when the program looked at the finger, and not from when the picture was drawn: here the
/// processor alone needs 50 ms for each.
#[test]
fn e2e_on_android_the_log_says_how_late_a_picture_is_seen() {
    let _gpu = on_android();
    const NEEDS: u64 = 50_000_000;
    let stage = Stage { phone: Phone::new(&Model { refresh_rate: 50.0, options: STILL.into(), ..Model::default() }) };
    let display = vulkan::refreshing(Duration::from_millis(20), steady_clock);
    let slow = vulkan::slow_to_hand_over(Duration::from_nanos(NEEDS));
    let activity = stage.launch();
    activity.open(UPRIGHT);
    within("the first picture", || activity.life().window.and_then(vulkan::shown).is_some());
    stage.rests();
    // The display tells of a picture when four have come after it. So after some of them it is about one of a globe that turns.
    let first = display.given().len();
    turns_until(&activity, "some pictures", || display.given().len() > first + 9);
    let before = stage.phone.log().len();
    let said = || -> Vec<f64> {
        let after = |line: &String| line.split_once("  seen after ")?.1.strip_suffix(" ms")?.parse().ok();
        stage.phone.log()[before..].iter().filter_map(after).collect()
    };
    turns_until(&activity, "it says so a few times", || said().len() > 3);
    // Each time it speaks of a picture that the display has shown. The input is newer than the picture before that one, and
    // the processor had yet to do all of its work.
    let given = display.given();
    let of = |pair: &[vulkan::Given]| {
        let ms = |time: u64| time as f64 * 1.0e-6;
        ms(pair[1].seen - pair[1].done + NEEDS) - 0.5..ms(pair[1].seen - pair[0].done) + 0.5
    };
    for time in said() {
        assert!(given.windows(2).any(|pair| of(pair).contains(&time)), "{time} ms, of {given:?}");
    }
    drop((slow, display));
    stage.end(&activity);
}

/// The system keeps what a finger does for a while before the program gets it. A picture is as much older then, and the log
/// says so, for with each event comes when it was. But some times cannot be right: one that has not come yet, none at all, and one
/// so long ago that nobody can have waited since. Then the log counts from when the program looked.
#[test]
fn e2e_on_android_the_log_counts_from_when_the_finger_was_there() {
    const SECOND: i64 = 1_000_000_000;
    const KEPT: i64 = 7 * SECOND / 10;
    /// What the system says of an event that comes now.
    type Says = fn(i64) -> i64;
    let _gpu = on_android();
    let stage = Stage { phone: Phone::new(&Model { refresh_rate: 50.0, options: STILL.into(), ..Model::default() }) };
    let display = vulkan::refreshing(Duration::from_millis(20), steady_clock);
    let activity = stage.launch();
    activity.open(UPRIGHT);
    within("the first picture", || activity.life().window.and_then(vulkan::shown).is_some());
    let mut fingers = Fingers::default();
    activity.input(fingers.down(0, 45.0, 80.0));
    // And how much older a picture is than the program's look then.
    let cases: [(i64, Says); 4] = [(KEPT, |now| now - KEPT), (0, |now| now + 10 * SECOND), (0, |_| 0), (0, |now| now - 10 * SECOND)];
    for (case, (older, says)) in cases.iter().enumerate() {
        let (first, mut before, mut longest) = (display.given().len(), steady_clock() as i64, 0);
        let (mut from, mut said) = (None, Vec::new());
        for look in 0..LOOKS {
            // The finger goes round and round.
            let (x, y) = (0.1 * look as f32).sin_cos();
            let (mut event, now) = (fingers.moved(&[(0, 45.0 + 20.0 * x, 80.0 + 20.0 * y)]), steady_clock() as i64);
            let Input::Motion { time, .. } = &mut event else { unreachable!() };
            *time = says(now);
            activity.input(event);
            (before, longest) = (now, longest.max(now - before));
            std::thread::sleep(Duration::from_millis(4));
            // The display tells of a picture when four have come after it. So after some of them it is about these events.
            let is_so = display.given().len() > first + 9;
            let log = stage.phone.log();
            if from.is_none() && is_so {
                from = Some(log.len());
            }
            let after = |line: &String| line.split_once("  seen after ")?.1.strip_suffix(" ms")?.parse::<f64>().ok();
            said = log[from.unwrap_or(log.len())..].iter().filter_map(after).collect();
            if said.len() > 1 {
                break;
            }
        }
        assert!(said.len() > 1, "case {case}: the log does not say so twice");
        // The program has looked after the picture before was given to the display, and before this one was. Then the last event was
        // no older than what lies between three of them.
        let given = display.given();
        let of = |pair: &[vulkan::Given]| {
            let ms = |from: u64, more: i64| (pair[1].seen as i64 - from as i64 + more) as f64 * 1.0e-6;
            ms(pair[1].done, *older) - 0.5..=ms(pair[0].done, older + if *older > 0 { 2 * longest } else { 0 }) + 0.5
        };
        for time in said {
            assert!(given[first..].windows(2).any(|pair| of(pair).contains(&time)), "case {case}: {time} ms, of {given:?}");
        }
    }
    drop(display);
    stage.end(&activity);
}

/// The sun goes on, and every few seconds there is a new best picture for that alone. But there is none under a finger that
/// lies on the screen: when it moves it would have to wait until the GPU is done with that.
#[test]
fn e2e_on_android_the_sun_waits_for_a_finger() {
    let _gpu = on_android();
    // (Its time is that of the clock.)
    let stage = Stage::new("--exposure 1 --no-aurora");
    let activity = stage.launch();
    activity.open(UPRIGHT);
    within("the first picture", || activity.life().window.and_then(vulkan::shown).is_some());
    stage.rests();
    let there_is_another = |before: &[(&'static str, u64)]| {
        within("the sun has moved", || calls(before, "vkQueuePresentKHR") > 0);
    };
    there_is_another(&counts());
    let mut alone = Alone::new(UPRIGHT);
    activity.input(alone.down(0, 5.0, 5.0));
    // After 2.4 s it has moved far enough, and the program looks once in a second.
    let before = counts();
    std::thread::sleep(Duration::from_millis(4500));
    assert_eq!(calls(&before, "vkQueuePresentKHR"), 0, "a picture for the sun, under a finger");
    // Then the finger leaves, and has moved nothing. (Counted from before that: a quick machine has drawn it by now.)
    activity.input(alone.after(5.0).up(0, 5.0, 5.0));
    there_is_another(&before);
    stage.end(&activity);
}

/// In flight one program of the GPU draws the ground, whatever comes into sight: the first picture has the program for all
/// of it. Here somebody flies west from the sea between Iceland and Greenland, whose ice comes next, then the sea again,
/// and then land with rivers and borders.
///
/// Nor is one made when the world gets smaller, which it does here for certain: this GPU says that every picture took it 40 ms.
#[test]
fn e2e_on_android_no_program_is_made_for_what_comes_into_sight() {
    const MADE: &str = "vkCreateGraphicsPipelines";
    let _gpu = on_android();
    let _times = always_late();
    let options = "--time 1.75e9 --exposure 1 --tier 1 --no-aurora --lat 62 --lon -30 --pitch -50 --alt 3e5";
    let mut ground = shipped();
    ground.truncate(6);
    let stage = Stage::with(options, ground);
    let activity = stage.launch();
    let begun = counts();
    activity.open(UPRIGHT);
    within("the first picture", || activity.life().window.and_then(vulkan::shown).is_some());
    let first = counts();
    assert!(calls(&begun, MADE) > 0);
    let down = |key| Input::Key { code: code_from_key(key), action: ndk::AKEY_EVENT_ACTION_DOWN, repeats: 0, keyboard_first: false };
    activity.inputs(vec![down(Key::A), down(Key::Shift)]);
    for pictures in [200, 400, 600] {
        within("a flight", || calls(&first, "vkQueuePresentKHR") > pictures);
    }
    // (Half of 90 pixels, without the last one, for that has nothing beside it: that is 44. This waited for "0.5" at first, which a quick machine
    // happened to write on the way down, and GitHub's did not.)
    within_looks(LOOKS, || format!("a smaller world: {:#?}", stage.phone.log()), || stage.said("world at 0.49") > 0);
    assert_eq!(calls(&first, MADE), 0, "programs were made in flight: {:#?}", stage.phone.log());
    stage.end(&activity);
}

/// Nor for the first building in sight, though it takes other programs than a picture without one: they are there before
/// the first picture, for a flight as a phone begins it and for a rest. Here somebody flies north from 5.7 km away, and
/// buildings are drawn from 5 km on. With the air out of a table, as the program begins, a flight and a rest have the same
/// program. Without one they have two.
#[test]
fn e2e_on_android_no_program_is_made_for_the_first_building() {
    const DRAWN: &str = "vkCmdDrawIndexed";
    let _gpu = on_android();
    // (A GPU that does not say how long it takes: so no other quality is tried in flight.)
    let _clock = change_reports(|report| {
        if let Report::Device(device) = report {
            device.limits.timestampPeriod = 0.0;
        }
    });
    let map = village(atlas_geo::Place::from_degrees(47.0, 8.0).expect("a place"), 3);
    let file: Arc<[u8]> = file_of(&map).into();
    for air in ["", " --no-air-table"] {
        // (A phone takes 91 characters of them.)
        let options = format!("--time 1.75e9 --buildings village --lat 46.9487 --lon 8 --alt 300 --pitch -5{air}");
        let stage = Stage::with(&options, vec![Packed { name: "village", bytes: file.clone(), breaks_after: None }]);
        let (begun, activity) = (counts(), stage.launch());
        activity.open(UPRIGHT);
        within("the first picture", || activity.life().window.and_then(vulkan::shown).is_some());
        stage.rests();
        assert_eq!(calls(&begun, DRAWN), 0, "they are in sight already");
        let far = counts();
        let keys =
            |action| [Key::W, Key::Shift].map(|key| Input::Key { code: code_from_key(key), action, repeats: 0, keyboard_first: false });
        activity.inputs(keys(ndk::AKEY_EVENT_ACTION_DOWN).into());
        within("the first building", || calls(&far, DRAWN) > 0);
        activity.inputs(keys(ndk::AKEY_EVENT_ACTION_UP).into());
        stage.rests();
        assert_eq!(calls(&far, "vkCreateGraphicsPipelines"), 0, "programs were made for it{air}: {:#?}", stage.phone.log());
        stage.end(&activity);
    }
}

/// Nor is one made when a finger has brought something new into sight and leaves: the next stroke would have to wait for it.
/// Here it goes from the sea to the coast of Norway and its ice, to the rivers behind that, and on to Sweden, where no
/// ice is, with a rest at each. On a desk each of these has a program that draws what is in sight there, and nothing else.
///
/// The air is worked out anew for every pixel here. Out of a table it is the same in every tier: by day there is no better
/// picture to be had at rest, and so none is drawn, and no program made for one (the test after
/// `e2e_on_android_a_stroke_that_nobody_saw_was_a_movement`). Until 2026-12-24 there was no table.
#[test]
fn e2e_on_android_a_rest_makes_no_program() {
    let _gpu = on_android();
    let mut ground = shipped();
    ground.truncate(5); // without light and shadow, for which it would draw a hundred pictures first
    let stage = Stage::with("--time 1.75e9 --exposure 1 --no-aurora --no-air-table --lat 66.6 --lon 10 --alt 1e5", ground);
    let (first, activity) = (counts(), stage.launch());
    activity.open(UPRIGHT);
    within("the first picture, and the best one", || calls(&first, "vkQueuePresentKHR") > 1);
    stage.rests();

    let mut alone = Alone { camera: looking((66.6, 10.0, 1.0e5), 0.0, -90.0, UPRIGHT), ..Alone::new(UPRIGHT) };
    let (mut frame, scene) = (Frame::new(), Scene { land: Some(&World::with_lines().land), ..Scene::default() });
    let ground = [Features::LAND, Features::LAKES, Features::ICE, Features::RIVERS, Features::BORDERS];
    let features = ground.into_iter().fold(with_a_sky_in_steps(Features::ALL), Features::with);
    let settings = Settings { features, tier: 3, output: OutputMode::SdrSrgb };
    let mut on_a_desk = |camera| {
        build_frame_with(&mut frame, &seen_from(camera, UPRIGHT, TIME), &scene, &settings).expect("a frame");
        frame.packets()[0].key.spec
    };
    let (before, mut programs) = (counts(), vec![on_a_desk(alone.camera)]);
    for _ in 0..3 {
        let first = counts();
        for _ in 0..2 {
            activity.inputs(vec![alone.after(1.0).down(0, 30.0, 0.0), alone.after(0.1).moved(&[(0, -30.0, 0.0)])]);
            activity.input(alone.after(1.0).up(0, -30.0, 0.0));
        }
        // (Also if it has seen both strokes at once.)
        within("one in motion, and one at rest", || calls(&first, "vkQueuePresentKHR") > 1);
        stage.rests();
        programs.push(on_a_desk(alone.camera));
    }
    assert_eq!(calls(&before, "vkCreateGraphicsPipelines"), 0, "programs were made at rest: {:#?}", stage.phone.log());
    programs.sort();
    programs.dedup();
    assert_eq!(programs.len(), 4, "a desk has so many here, and with fewer this shows little");
    stage.end(&activity);
}

/// A phone changes how often its display shows a picture, to save power or for a game, and what a picture
/// may take changes with that. Of those that take the GPU 10 milliseconds there may be sixty in a second,
/// and no better ones. If there are thirty there is time for the best, and if there are 120 not even for the
/// cheapest.
///
/// (The world has all pixels here, so the tiers alone give way. A program that chooses how many there are knows that all tiers
/// are one program here, and has the best one for nothing. And it sees that pictures come later than a GPU could be the reason for
/// that takes 10 milliseconds: this one says so, and is a slow computer. `tiers_and_pixels_follow_the_display` in tests/pace has it
/// without a computer.)
#[test]
fn e2e_on_android_quality_follows_the_display() {
    let _gpu = on_android();
    let mut clock = 1 << 20;
    let _times = change_reports(move |report| match report {
        Report::Device(device) => device.limits.timestampPeriod = 1.0,
        Report::Times(times) => {
            times.copy_from_slice(&[clock, clock + 10_000_000]);
            clock += 10_001_000;
        }
        _ => {}
    });
    let stage = Stage::new("--scale 1 --time 1.75e9 --exposure 1 --no-aurora");
    let activity = stage.launch();
    activity.open(UPRIGHT);
    stage.lets_time_fly(&activity);
    for (rate, tier) in [(60.0, 1), (30.0, 4), (120.0, 1)] {
        stage.phone.set_refresh_rate(rate);
        let before = counts();
        // (So many pictures take a second or more, and what is new is in the log after half of one. Until 2026-12-25 this waited
        // for three more lines as well, and those need not come: see `e2e_on_android_quality_begins_low_and_climbs`.)
        within_looks(
            FOR_600_PICTURES,
            || stage.pictures_and_lines(&before),
            || {
                let pictures = calls(&before, "vkQueuePresentKHR");
                pictures > 600 || (pictures > 150 && stage.tiers().last() == Some(&tier))
            },
        );
        assert_eq!(stage.tiers().last(), Some(&tier), "{rate} Hz: {:#?}", stage.phone.log());
    }
    stage.end(&activity);
}

/// Started again before the last one is gone, as Android does it: two programs in one process, each
/// with its own window and its own engine.
#[test]
fn e2e_on_android_a_second_one_begins_before_the_first_has_ended() {
    let _gpu = on_android();
    let mut beside = Beside::new();
    let stage = Stage::new(STILL);
    let first = stage.launch();
    first.open(UPRIGHT);
    stage.shows(&first, &beside.picture(usual(UPRIGHT), UPRIGHT));
    first.does_all(&[Do::Focus(false), Do::Pause]);
    let (second, shape) = (stage.launch(), UPRIGHT.turned());
    second.open(shape);
    stage.shows(&second, &beside.picture(usual(shape), shape));
    stage.shows(&first, &beside.picture(usual(UPRIGHT), UPRIGHT));
    stage.end(&first);
    second.does(Do::Redraw);
    stage.shows(&second, &beside.picture(usual(shape), shape));
    stage.end(&second);
}

/// Thousands of things that a system does, twelve times 400 in random orders, with fingers on the screen,
/// and with a Vulkan that has its moods. No window is used after it is gone, nothing is left
/// behind, nobody waits for anybody else for ever; and whenever people look, there is a picture as
/// large as the window, and upright.
#[test]
fn e2e_on_android_everything_happens_in_every_order() {
    let _gpu = on_android();
    let mut beside = Beside::new();
    let mut taken_away = 0;
    for seed in 1..=12u64 {
        let mut rng = Rng(0xa0d_0000 + seed);
        // (How many pixels the world has while a finger moves is for the program to say, as anywhere else. Pictures are compared at rest.)
        let stage = Stage::new(AT_REST);
        let activity = stage.launch();
        let (mut hand, mut gone) = (Fingers::default(), Vec::new());
        // In every other life nobody touches it, and so the picture is known.
        let untouched = seed % 2 == 0;
        let (mut mood, mut moods) = (None, MOST_MOODS);
        for call in 1..=400 {
            let what = loop {
                let what = something(&mut rng);
                if activity.allows(what) {
                    break what;
                }
            };
            match rng.next_u64() % 16 {
                0 | 1 => mood = some_mood(&mut rng, &mut moods),
                2 | 3 => mood = None,
                _ => {}
            }
            let before = activity.life().window;
            activity.does(what);
            if before != activity.life().window {
                gone.extend(before);
                taken_away += usize::from(before.is_some());
            }
            if !untouched && activity.life().queue.is_some() && rng.next_u64() % 2 == 0 {
                activity.input(some_finger(&mut rng, &mut hand));
            }
            for window in &gone {
                assert_eq!(vulkan::surfaces(*window), 0, "seed {seed}, call {call}, {what:?}: of a window that is gone");
            }
            assert!(!activity.life().finishing, "seed {seed}, call {call}, {what:?}: it wants to end\n{:#?}", stage.phone.log());
            if call % 50 == 0 {
                let shape = to_the_front(&activity, &mut rng);
                (mood, moods) = (None, MOST_MOODS);
                if untouched {
                    stage.shows(&activity, &beside.picture(usual(shape), shape));
                } else {
                    let window = activity.life().window.expect("a window");
                    let right = |s: &vulkan::Shown| (s.width, s.height) == size(shape) && !s.was_stretched && !s.was_turned;
                    within("a picture of that size", || vulkan::shown(window).as_ref().is_some_and(right));
                }
            }
        }
        drop(mood);
        stage.end(&activity);
    }
    assert!(taken_away >= 500, "only {taken_away} windows were taken away");
}

/// So often at most until there is a picture again: after seven times in a row without one the
/// program gives up.
const MOST_MOODS: u64 = 5;

/// What Vulkan may say at any time, once or twice.
fn some_mood(rng: &mut Rng, left: &mut u64) -> Option<Answering> {
    let (command, result, done) = [
        ("vkAcquireNextImageKHR", VK_ERROR_SURFACE_LOST_KHR, false),
        ("vkAcquireNextImageKHR", VK_ERROR_OUT_OF_DATE_KHR, false),
        ("vkAcquireNextImageKHR", VK_TIMEOUT, false),
        ("vkQueuePresentKHR", VK_ERROR_SURFACE_LOST_KHR, true),
        ("vkQueuePresentKHR", VK_ERROR_OUT_OF_DATE_KHR, true),
        ("vkQueuePresentKHR", VK_SUBOPTIMAL_KHR, true),
        ("vkCreateAndroidSurfaceKHR", VK_ERROR_SURFACE_LOST_KHR, false),
        ("vkCreateSwapchainKHR", VK_ERROR_SURFACE_LOST_KHR, false),
        ("vkGetPhysicalDeviceSurfaceFormatsKHR", VK_ERROR_SURFACE_LOST_KHR, false),
        ("vkGetPhysicalDeviceSurfacePresentModesKHR", VK_ERROR_SURFACE_LOST_KHR, false),
        ("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", VK_ERROR_SURFACE_LOST_KHR, false),
    ][rng.next_u64() as usize % 11];
    let times = (1 + rng.next_u64() % 2).min(*left);
    *left -= times;
    (times > 0).then(|| answer(&[Answer { command, after: 0, times, result, done }]))
}

fn some_shape(rng: &mut Rng) -> Shape {
    let shape = Shape::new(40 + 10 * (rng.next_u64() % 3) as i32, 64, 0);
    all_ways(shape)[rng.next_u64() as usize % 4]
}

fn something(rng: &mut Rng) -> Do {
    let shape = some_shape(rng);
    match rng.next_u64() % 24 {
        0 | 1 => Do::Start,
        2 | 3 => Do::Resume,
        4 => Do::SaveState,
        5 => Do::Pause,
        6 => Do::Stop,
        7 => Do::Focus(true),
        8 => Do::Focus(false),
        9 | 10 => Do::GiveQueue,
        11 => Do::TakeQueue,
        12..=15 => Do::GiveWindow(shape),
        16 => Do::Shape(shape),
        17 => Do::Changed,
        18 => Do::ReplaceWindow(shape),
        19 => Do::Layout,
        20 => Do::Redraw,
        21 | 22 => Do::TakeWindow,
        _ => Do::Configure,
    }
}

/// What a finger does next, of up to three.
fn some_finger(rng: &mut Rng, hand: &mut Fingers) -> Input {
    let (id, x, y) = (rng.next_u64() as i32 & 1, rng.range(0.0, 60.0) as f32, rng.range(0.0, 60.0) as f32);
    hand.after(0.01);
    match (hand.count(), rng.next_u64() % 8) {
        (0, _) => hand.down(id, x, y),
        (1, 0) if !hand.is_down(id) => hand.down(id, x, y),
        (_, 1) if hand.is_down(id) => hand.up(id),
        (_, 2) => hand.cancelled(),
        _ => {
            let id = if hand.is_down(id) { id } else { 1 - id };
            hand.moved(&[(id, x, y)])
        }
    }
}

/// Whatever state it is in: brings it where people look at it, in a window of another shape.
fn to_the_front(activity: &Activity<'_>, rng: &mut Rng) -> Shape {
    let shape = some_shape(rng);
    let window = if activity.life().window.is_some() { Do::ReplaceWindow(shape) } else { Do::GiveWindow(shape) };
    for what in [Do::Start, Do::Resume, window, Do::Layout, Do::Redraw] {
        if activity.allows(what) {
            activity.does(what);
        }
    }
    shape
}

/// All that is on at the start.
fn everything() -> Features {
    let more = [Features::DITHER, Features::AURORA, Features::NAMES, Features::STARS, Features::RELIEF];
    let ground = [Features::LAND, Features::LAKES, Features::ICE, Features::RIVERS, Features::BORDERS];
    more.into_iter().chain(ground).fold(with_a_sky(Features::ALL), Features::with)
}

/// What the program flies over when it measures itself: latitude, longitude and height, which way it
/// looks, and when.
type Place = (&'static str, (f64, f64, f64), f64, f64, f64);
const GLOBE: Place = ("globe", (20.0, 10.0, 1.7e7), 0.0, -90.0, 1.75e9);
const EUROPE: Place = ("Europe", (52.0, 15.0, 4.0e6), 0.0, -90.0, 1.75e9);
const FINLAND: Place = ("Finland", (60.2, 22.0, 2.0e4), 0.0, -20.0, 1.75e9);
const AURORA: Place = ("aurora", (60.0, 20.0, 4.0e5), 0.0, -15.0, 1.7661e9);

/// A line of its log: what it says there, the place, the tier from 0 on, what is on, and how large the world is drawn.
type Case = (String, Place, u8, Features, f32);

fn case(place: Place, what: &str, tier: u8, parts: Features) -> Case {
    (format!("{} {what}", place.0).trim().into(), place, tier, parts, 1.0)
}

/// The lines with a smaller world.
const SMALLER: [(&str, f32); 3] = [("world at 0.9", 0.9), ("world at 0.7", 0.7), ("world at 0.5", 0.5)];

fn cases(parts: Features) -> Vec<Case> {
    let mut all: Vec<Case> = Vec::new();
    // (All tiers are one program, and there are smaller worlds instead of three of them. The first place has them all, to see what chance does.)
    all.extend((0..4).map(|tier| case(GLOBE, "", tier, parts)));
    for place in [EUROPE, FINLAND, AURORA] {
        all.push(case(place, "", 3, parts));
        all.extend(SMALLER.map(|(what, scale)| (format!("{} {what}", place.0), place, 3, parts, scale)));
    }
    all.push(case(EUROPE, "no names", 3, parts.without(Features::NAMES)));
    all.push(case(EUROPE, "no lines", 3, parts.without(Features::RIVERS).without(Features::BORDERS)));
    all.push(case(EUROPE, "no land", 3, parts.without(Features::LAND)));
    all.push(case(EUROPE, "no relief", 3, parts.without(Features::RELIEF)));
    all.push(case(FINLAND, "no air", 3, parts.without(Features::ATMOSPHERE)));
    all.push(case(AURORA, "no aurora", 3, parts.without(Features::AURORA)));
    all.push(case(AURORA, "no lights image", 3, parts.without(Features::AURORA_IMAGE)));
    all.push(case(AURORA, "no stars", 3, parts.without(Features::STARS)));
    all.push(case(GLOBE, "again", 3, parts));
    all
}

/// What the lines of a table say if there is one tier: each place, with smaller worlds at all but the first, then these, and the first once more.
fn lines_of_one_tier(more: &[&str]) -> Vec<String> {
    let smaller = |place| SMALLER.map(|(what, _)| format!("{place} {what}"));
    let places = ["Europe", "Finland", "aurora"].into_iter().flat_map(|place| [place.to_owned()].into_iter().chain(smaller(place)));
    let more = more.iter().chain(&["globe again"]).map(|what| (*what).to_owned());
    ["globe".to_owned()].into_iter().chain(places).chain(more).collect()
}

/// What can be seen in picture `n` of a case, from 0 on. They are a sixtieth of a second apart, in
/// which the camera turns by 10 degrees a second and goes east.
fn flown((_, place, _, parts, _): &Case, n: u64, shape: Shape) -> (View, Sky) {
    let ((_, (lat, lon, height), heading, pitch, time), seconds) = (*place, n as f64 / 60.0);
    let camera = looking((lat, lon + 1.0e-6 * height * seconds, height), heading + 10.0 * seconds, pitch, shape);
    let mut view = seen_from(camera, shape, time);
    view.exposure = exposure_for(light_in_view_with(&view, *parts, Some(moon_ecef(time))));
    (view, Sky { seconds: time + seconds, ..Sky::default() })
}

impl Beside {
    fn measured(&mut self, case: &Case, n: u64, shape: Shape) -> Picture {
        let (view, sky) = flown(case, n, shape);
        self.draw_at(case.4, &view, case.1.4, sky, case.3, case.2)
    }
}

/// Each place shows what it is for, in the first picture and after the 1.2 seconds that a line
/// takes, upright and sideways: over Europe there is some of everything, with the most corners to
/// draw and the most names, and what is left out somewhere is missed there.
#[test]
fn e2e_on_android_each_place_shows_what_it_is_for() {
    let _gpu = on_android();
    let (land, mut beside, all) = (&World::with_lines().land, Beside::with(everything()), cases(everything()));
    // The same points, with three pixels to each as on a phone, and with one, which is drawn sooner.
    let (phone, coarse) = (Shape { width: 1080, height: 2400, turns: 0 }, Shape { width: 360, height: 800, turns: 0 });
    let on = |shape: Shape, (view, sky): (View, Sky)| {
        let density = shape.width.min(shape.height) as f32 / 360.0;
        (View { density, ..view }, sky)
    };
    let names = beside.names;
    let there_is = |case: &Case, n: u64, shape: Shape| -> ([u32; 5], usize) {
        let ((view, sky), mut frame) = (on(shape, flown(case, n, shape)), Frame::new());
        let settings = Settings { features: case.3, tier: case.2, output: OutputMode::SdrSrgb };
        build_frame_with(&mut frame, &view, &Scene { sky, land: Some(land), names, ..Scene::default() }, &settings).expect("a frame");
        let [land, lakes, ice] = Layer::ALL.map(|layer| frame.tiles_of(layer));
        let [rivers, borders] = [Line::Rivers, Line::Borders].map(|line| frame.lines_of(line));
        let corners = [land, lakes, ice, rivers, borders].map(|tiles| tiles.iter().map(|tile| tile.count).sum());
        (corners, frame.drawn_names().len())
    };
    for (sideways, n) in [(false, 0), (false, 72), (true, 0), (true, 72)] {
        let held = |shape: Shape| if sideways { shape.turned() } else { shape };
        let [globe, europe, finland, aurora] = [3, 7, 11, 15].map(|line: usize| there_is(&all[line], n, held(phone)));
        let sum = |corners: [u32; 5]| corners.iter().sum::<u32>();
        let has_less = |other: &([u32; 5], usize)| sum(other.0) < sum(europe.0) && other.1 < europe.1;
        assert!([globe, finland, aurora].iter().all(has_less), "{globe:?} {europe:?} {finland:?} {aurora:?}");
        assert!(europe.0.iter().all(|corners| *corners > 0), "land, lakes, ice, rivers, borders: {europe:?}");
        // How much of the picture is something else then, by so many steps or more. (Light and shadow on the ground make it a little
        // lighter or darker. From here 16 steps are a slope of some 8%, which one cell in a hundred has, and 4 steps are one of
        // 2%: docs/parts/relief.md.)
        let missed = [
            (7, 16, 16, 0.01),
            (7, 17, 16, 0.01),
            (7, 18, 16, 0.1),
            (7, 19, 4, 0.01),
            (11, 20, 16, 0.9),
            (15, 21, 16, 0.1),
            (15, 22, 16, 0.001),
        ];
        for (with, without, steps, at_least) in missed {
            let [with, without]: [&Case; 2] = [&all[with], &all[without]];
            let [a, b] = [with, without].map(|case| {
                let (view, sky) = on(coarse, flown(case, n, held(coarse)));
                beside.draw(&view, case.1.4, sky, case.3, case.2).pixels
            });
            let differs = |(a, b): (&[u8; 3], &[u8; 3])| (0..3).any(|c| a[c].abs_diff(b[c]) >= steps);
            let share = a.iter().zip(&b).filter(|(a, b)| differs((a, b))).count() as f64 / a.len() as f64;
            assert!(share > at_least && with.1 == without.1, "{} is {} in {share} of the picture", without.0, with.0);
        }
    }
}

/// A line of the table that is in the log then: what it says it is, and the numbers after that.
struct Row {
    what: String,
    tier: u8,
    /// Milliseconds: from one picture to the next, on the GPU for half of them and for nine of ten,
    /// building it, recording it.
    times: [f64; 5],
    /// How many programs were made for the GPU, how many milliseconds that took, and how many the longest
    /// picture was there.
    made: [f64; 3],
}

fn table(log: &[String]) -> Vec<Row> {
    let row = |line: &String| {
        let what = line.get(..22)?.trim().to_owned();
        let mut words = line.get(22..)?.split_whitespace();
        let tier = words.next()?.parse::<u8>().ok()?.checked_sub(1)?;
        let numbers = words.map(|word| if word == "-" { Some(f64::NAN) } else { word.parse().ok() });
        let [times @ .., a, b, c]: [f64; 8] = numbers.collect::<Option<Vec<f64>>>()?.try_into().ok()?;
        Some(Row { what, tier, times, made: [a, b, c] })
    };
    log.iter().filter_map(row).collect()
}

/// How long the GPU is said to work on the pictures of a line, one and then the other, in nanoseconds:
/// whole hundredths of a millisecond, as the log has them. No two lines have the same.
fn on_the_gpu(line: usize) -> [u64; 2] {
    [3_000_000 + 250_000 * line as u64, 20_000_000 + 70_000 * line as u64]
}

/// Asked to measure itself the program flies on its own, and the log has a line for each place, each
/// tier and each part that was left out, first with the display and then without waiting for it. It is
/// taken from one picture to the next here: what people see is what the next line is about. What the
/// GPU says of its times is known, and so is what the line has to say of that. And the clock on the
/// wall agrees with the rest.
///
/// (Until 2026-12-24 it was only held against 0 and against each other. That any time at all was more than
/// nothing was true on this machine, and need not be on a faster one.)
/// (Until 2026-12-25 there was a line for each tier over Europe, over Finland and under northern lights, too. With the air out of a table the
/// tiers are one program there, and those lines said the same thing four times. Now three of them have a smaller world.)
/// (Until 2026-12-26 all tiers of the globe had to be there on any machine. A slow one gets none of the better ones, as it should.)
#[test]
fn e2e_on_android_the_log_says_what_pictures_cost() {
    /// Pictures for each line: some that do not count, and then the ones that were asked for.
    const EACH: u64 = 3 + 2;
    /// So long, in milliseconds, the processor is held up in the engine with each picture.
    const HELD_UP: f64 = 4.0;
    let _gpu = on_android();
    let (mut beside, all) = (Beside::with(everything()), cases(everything()));
    // The clock of this GPU ticks every 40 nanoseconds. (The real one's ticks every nanosecond, and nobody
    // would notice who takes the one for the other.) It takes one time and the other by turns, so a line has
    // both, whichever pictures it counts: each time comes two pictures late, and three do not count.
    let is_drawn = Arc::new(AtomicUsize::new(0));
    let (line, mut clock, mut pictures) = (is_drawn.clone(), 1 << 20, 0);
    let _times = change_reports(move |report| match report {
        Report::Device(device) => device.limits.timestampPeriod = 40.0,
        Report::Times(times) => {
            let ticks = on_the_gpu(line.load(Ordering::Relaxed))[pictures % 2] / 40;
            times.copy_from_slice(&[clock, clock + ticks]);
            (clock, pictures) = (clock + ticks + 1000, pictures + 1);
            std::thread::sleep(Duration::from_secs_f64(1.0e-3 * HELD_UP));
        }
        _ => {}
    });
    let stage = Stage::with("--measure --frames 2", shipped());
    let activity = stage.launch();
    // (The first picture has its image right away. Programs are made for it, and if it had to wait for
    // two seconds then nobody would know of them.)
    let (before, begin, images) = (counts(), Instant::now(), vulkan::ration(1));
    let shown = || calls(&before, "vkQueuePresentKHR");
    // Lets it draw so many pictures, up to where it would like to begin another.
    let draws = |more: u64| {
        let after = shown() + more;
        images.more(more);
        within("the next picture", || (shown() == after && vulkan::somebody_waits()) || activity.life().finishing);
    };
    activity.open(UPRIGHT);
    within("the first picture", || shown() == 1 && vulkan::somebody_waits());
    // Keeps the last one there for a while. Returns how long that was.
    let stays = || {
        let since = Instant::now();
        std::thread::sleep(A_MOMENT / 2);
        since.elapsed().as_secs_f64()
    };
    // Of each line, in seconds: for how long pictures were held up, those that count, the longest and all of
    // them; and how long the line took at most.
    let (mut held, mut first, mut before_end) = (Vec::new(), 0, begin);
    // What they are about: all cases, but for those that take too long.
    let mut lines: Vec<Case> = Vec::new();
    for (name, place, tier, parts, scale) in all.iter().chain(&all).cloned() {
        // (The program waits for the first image of a line. So it has said by now what it leaves out before that.)
        let best = stage.best_tier_at(place.0);
        if tier > best && name == place.0 {
            continue;
        }
        let line = lines.len();
        lines.push((name, place, tier.min(best), parts, scale));
        let case = &lines[line];
        is_drawn.store(line, Ordering::Relaxed);
        // One picture of each line, not always the same.
        let which = line as u64 % EACH;
        let picture = beside.measured(case, which, UPRIGHT);
        draws(first + which + 1 - shown());
        // (On a machine with much else to do a picture may take so long that the line begins anew.)
        while !picture.differs_from(&activity).is_empty() {
            let (wrong, log) = (picture.differs_from(&activity), stage.phone.log());
            let may_come = table(&log).len() == line && shown() - first < 5 * EACH && !activity.life().finishing;
            assert!(may_come, "picture {which} of {case:?}: {wrong}\n{log:#?}");
            draws(1);
        }
        assert_eq!(activity.life().flags, ndk::AWINDOW_FLAG_KEEP_SCREEN_ON, "the screen goes dark");
        // It stays, and so does the one after it. If the line is over by then, that is time of the next one.
        let (mut stayed, since) = (Vec::new(), before_end);
        loop {
            let over = table(&stage.phone.log()).len() > line || activity.life().finishing;
            let seconds = if stayed.len() < 2 { stays() } else { 0.0 };
            if over {
                break;
            }
            stayed.push(seconds);
            before_end = Instant::now();
            draws(1);
        }
        // What is counted begins after the third picture and ends with the last one.
        let counts = shown() - first == EACH;
        let counted: f64 = (which..).zip(&stayed).filter(|(n, _)| counts && *n >= 2).map(|(_, seconds)| seconds).sum();
        held.push([counted, stayed.iter().copied().fold(0.0, f64::max), stayed.iter().sum(), since.elapsed().as_secs_f64()]);
        first = shown();
    }
    within("it ends by itself", || activity.life().finishing);
    let (took, log) = (begin.elapsed().as_secs_f64(), stage.phone.log());
    assert_eq!(calls(&before, "vkCreateSwapchainKHR"), 2, "one for each way to show them");
    let rows = table(&log);
    assert_eq!(rows.len(), lines.len(), "{log:#?}");
    for (line, ((row, case), [counted, one, both, whole])) in rows.iter().zip(&lines).zip(&held).enumerate() {
        assert_eq!((&row.what, row.tier), (&case.0, case.2));
        let [every, gpu, most, build, record] = row.times;
        assert_eq!([gpu, most], on_the_gpu(line).map(|ns| ns as f64 / 1.0e6), "{}: {:?}", row.what, row.times);
        // Of two pictures it says the shorter time, which is not above the mean of both. (And each number is
        // rounded to a hundredth.)
        assert!(record + 0.005 >= HELD_UP && build + record <= every + 0.015, "{}: {:?}", row.what, row.times);
        assert!(2.0e-3 * every >= *counted, "{}: {:?}, held up for {counted} s", row.what, row.times);
        // The longest picture is there for as long as one that was held up, and for no more than all of the
        // line without the other one. (These are whole milliseconds.)
        let ([programs, making, longest], ms) = (row.made, 1.0e3);
        assert!(longest + 1.0 >= every.max(ms * one) && longest <= ms * (whole - both + one) + 1.0, "{}: {longest}, not {one} s", row.what);
        assert!(if programs == 1.0 { making <= longest } else { programs > 1.0 || making == 0.0 }, "{}: {:?}", row.what, row.made);
    }
    let together: f64 = rows.iter().map(|row| 2.0e-3 * row.times[0]).sum();
    assert!(held.iter().map(|held| held[0]).sum::<f64>() < together && together < took, "{together} s of {took}");
    // Programs for the GPU are made once: here the one that draws the globe, and the one that fills the table of its air.
    // (It was one until 2026-12-24, when there was no such table.)
    assert_eq!(rows[0].made[0], 2.0);
    let second = lines.iter().rposition(|case| case.0 == "globe" && case.2 == 0).expect("a table without the display");
    assert!(rows[second..].iter().all(|row| row.made[..2] == [0.0; 2]));
    for line in ["with the display, 60 Hz", "without waiting for the display"] {
        assert_eq!(stage.said(line), 1, "\"{line}\" is not in {log:#?}");
    }
    stage.end(&activity);
}

/// The surface has changed before the first picture is on show. In the middle of a line the display
/// has no image to spare, in others the surface is lost, the window goes and another one comes, and
/// the phone is turned. Nothing is drawn while there is no window. Each time the line begins anew,
/// and in the end the table is whole.
/// (Until 2026-12-25 it had one line for each place: with one tier there was nothing else. Now all but the globe have three more, with a
/// smaller world: see `e2e_on_android_the_log_says_what_pictures_cost`.)
#[test]
fn e2e_on_android_measuring_goes_on_whatever_happens() {
    let _gpu = on_android();
    let stage = Stage::new("--measure --frames 2 --tier 0 --no-dither");
    let activity = stage.launch();
    let before = counts();
    let (shown, lines) = (|| calls(&before, "vkQueuePresentKHR"), || table(&stage.phone.log()).len());
    let comes_to = |pictures: u64| within("the middle of a line", || shown() == pictures && vulkan::somebody_waits());

    // No picture, and then two before there is no image. All of the first line, three pictures of the
    // second one, and the surface is lost.
    let no_image = |after, result| Answer { command: "vkAcquireNextImageKHR", after, times: 1, result, done: false };
    let answers = answer(&[no_image(0, VK_ERROR_OUT_OF_DATE_KHR), no_image(2, VK_TIMEOUT), no_image(5 + 3, VK_ERROR_SURFACE_LOST_KHR)]);
    // The second line anew, the third, and two pictures of the fourth.
    let images = vulkan::ration(2 + 5 + 3 + 2 * 5 + 2);
    activity.open(UPRIGHT);
    comes_to(22);
    assert_eq!((lines(), answers.given()), (3, 3));
    activity.does_all(&[Do::Focus(false), Do::Pause, Do::Stop]);
    let taken = activity.begin(Do::TakeWindow);
    assert!(!taken.returns_within(A_MOMENT), "a third one is on its way");
    drop(images);
    taken.wait();
    stage.rests();
    assert_eq!((shown(), lines(), activity.life().finishing), (23, 3, false));

    // The fourth line anew, four others, and a picture of the first one that does not wait.
    let images = vulkan::ration(5 * 5 + 1);
    activity.come_back(UPRIGHT.turned());
    comes_to(49);
    activity.does_all(&[Do::Configure, Do::Shape(UPRIGHT), Do::Changed]);
    let laid_out = activity.begin(Do::Layout);
    drop(images);
    laid_out.wait();
    stage.ends_by_itself(&activity);
    assert_eq!(shown(), 2 * 17 * 5 + 2 + 3 + 3 + 2, "what there was of a line is counted");
    let rows = table(&stage.phone.log());
    // (One draws the globe, one fills the table of its air. The first alone was all until 2026-12-24.)
    assert_eq!(rows[0].made[0], 2.0, "made for a picture that nobody saw");
    let rows: Vec<_> = rows.into_iter().map(|row| (row.what, row.tier)).collect();
    // (There is no land in this package, there are no names, and nothing says how high the ground is, so they cannot
    // be left out either.)
    let whats = lines_of_one_tier(&["Finland no air", "aurora no aurora", "aurora no lights image"]);
    let expected: Vec<_> = whats.iter().chain(&whats).map(|what| (what.clone(), 0)).collect();
    assert_eq!(rows, expected);
    let parts = everything().without(Features::LAND).without(Features::NAMES).without(Features::RELIEF).without(Features::DITHER);
    let last = Beside::with(parts).measured(&case(GLOBE, "again", 0, parts), 4, UPRIGHT);
    assert_eq!(last.differs_from(&activity), "", "the last picture");
    stage.end(&activity);
}

/// If the ground has a surface all that is measured is about that: as people see it, without it, and with a hundred thousand and a
/// million triangles, which is what a phone has to be asked (docs/parts/ground.md). A package can have finer ground in it, of
/// which the log says whose it is. A GPU that cannot count behind the ground says so, and is asked for the rest.
#[test]
fn e2e_on_android_the_ground_says_what_triangles_cost() {
    let _gpu = on_android();
    let finer = Packed { name: "finer", bytes: e2e::ground::rough_degree([86.0, 28.0]).into(), breaks_after: None };
    let what = "Everest";
    let plain = ["", "no ground", "no air table", "2k triangles", "100k triangles", "1M triangles", "2M triangles"];
    let counted = ["2k counted", "100k counted", "1M counted"];
    for can_count in [true, false] {
        let _none = change_reports(move |report| {
            if let Report::Format(VK_FORMAT_D32_SFLOAT_S8_UINT, about) = report {
                about.optimalTilingFeatures *= u32::from(can_count);
            }
        });
        let files = shipped().into_iter().filter(|file| file.name == "ground.heights").chain([finer.clone()]).collect();
        let stage = Stage::with(" --finer finer --measure --frames 2 --tier 0", files);
        let activity = stage.launch();
        let before = counts();
        activity.open(UPRIGHT);
        // (A processor has 53 million triangles to draw here, and other tests beside it: two minutes were not enough for all.)
        stage.ends_by_itself(&activity);
        let log = stage.phone.log();
        let rows: Vec<_> = table(&log).into_iter().map(|row| (row.what, row.tier)).collect();
        let lines = plain.iter().chain(counted.iter().filter(|_| can_count)).chain(SMALLER.iter().map(|(what, _)| what)).chain(&["again"]);
        let once: Vec<_> = lines.map(|line| (format!("{what} {line}").trim().to_owned(), 0)).collect();
        assert_eq!(rows, [&once[..], &once].concat(), "{log:#?}");
        // Five pictures for each line. (On a machine with much else to do there may be more.) A piece has 2,048 triangles, and
        // whoever counts draws each of them twice.
        let drawn = calls(&before, "vkCmdDrawIndexed");
        let asked = 2 * 5 * (977 + (1 + 49 + 489) * if can_count { 3 } else { 1 });
        assert!(drawn > asked, "{drawn} pieces were drawn, and {asked} were asked for");
        let said = if can_count { "there is one" } else { "there is none" };
        for line in
            [&format!("depth with a count in it (D32_SFLOAT_S8_UINT): {said}"), e2e::ground::NOTICE, "pieces of the ground, which are"]
        {
            assert_eq!(stage.said(line), 1, "\"{line}\" is not in {log:#?}");
        }
        stage.end(&activity);
    }
}

/// A display for which pictures always wait, a GPU that does not say how long it works, a tier that
/// somebody has chosen, and a part that is off: what cannot be measured then is not in the table,
/// and the log says why there is but one.
/// (Until 2026-12-25 it had one line for each place. Now all but the globe have three more, with a smaller world.)
#[test]
fn e2e_on_android_what_cannot_be_measured_is_left_out() {
    let _gpu = on_android();
    let _only = change_reports(|report| match report {
        Report::PresentModes(modes) => modes.retain(|mode| *mode == VK_PRESENT_MODE_FIFO_KHR),
        Report::QueueFamilies(families) => families.iter_mut().for_each(|family| family.timestampValidBits = 0),
        _ => {}
    });
    // (The space before the first word is on purpose: docs/parts/android.md.)
    let stage = Stage::new(" --measure --frames 2 --tier 2 --no-aurora");
    let activity = stage.launch();
    activity.open(UPRIGHT);
    stage.ends_by_itself(&activity);
    let rows = table(&stage.phone.log());
    let whats = lines_of_one_tier(&["Finland no air"]);
    assert_eq!(
        rows.iter().map(|row| (row.what.clone(), row.tier)).collect::<Vec<_>>(),
        whats.into_iter().map(|what| (what, 2)).collect::<Vec<_>>()
    );
    for Row { what, times: [every, gpu, most, build, record], .. } in &rows {
        // (Of two pictures, as above.)
        assert!(gpu.is_nan() && most.is_nan() && build + record <= every + 0.015, "{what}");
    }
    assert_eq!(stage.said("pictures always wait for this display"), 1);
    stage.end(&activity);
}

/// A GPU that cannot read a picture between its pixels, so that no world is enlarged. The program says so once, and leaves out the lines
/// with a smaller world: they would have the times of all pixels.
#[test]
fn e2e_on_android_a_world_that_cannot_be_smaller_is_not_measured() {
    let _gpu = on_android();
    let _only = change_reports(|report| match report {
        Report::PresentModes(modes) => modes.retain(|mode| *mode == VK_PRESENT_MODE_FIFO_KHR),
        Report::Format(atlas_vk::VK_FORMAT_R8G8B8A8_UNORM, props) => {
            props.optimalTilingFeatures &= !atlas_vk::VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT;
        }
        _ => {}
    });
    let stage = Stage::new("--measure --frames 2 --tier 2 --no-aurora --no-relief");
    let activity = stage.launch();
    // (Large enough for a world at 0.9.)
    activity.open(Shape { width: 180, height: 320, turns: 0 });
    within("it ends by itself", || activity.life().finishing);
    let whats: Vec<String> = table(&stage.phone.log()).into_iter().map(|row| row.what).collect();
    let right: Vec<String> = lines_of_one_tier(&["Finland no air"]).into_iter().filter(|what| !what.contains("world at")).collect();
    assert_eq!(whats, right);
    assert_eq!(stage.said("the world is not enlarged: "), 1);
    assert_eq!(stage.said("left out: "), 9);
    stage.end(&activity);
}

/// A display that has no image to spare for ever, or a GPU that hangs: each picture is given up after two seconds. Then
/// nothing can be measured, and nobody should have to wait for it. The program ends by itself, and says why.
#[test]
fn e2e_on_android_measuring_ends_if_no_picture_comes() {
    let _gpu = on_android();
    let stage = Stage::new("--measure");
    let activity = stage.launch();
    let busy = vulkan::busy();
    activity.open(UPRIGHT);
    within("it ends by itself", || activity.life().finishing);
    drop(busy);
    let log = stage.phone.log();
    assert!(table(&log).is_empty() && stage.said("a picture is late") > 1, "{log:#?}");
    assert_eq!(stage.phone.errors().last().map(String::as_str), Some("error: no picture of globe in 10 seconds"), "{log:#?}");
    activity.end();
    assert_eq!(stage.phone.faults(), [""; 0]);
}

/// Where pictures take longer than half a second better ones are not drawn at all: a driver may take the GPU for
/// one that hangs, and that would be the end of the measuring. The log says so, and what one part costs is
/// measured with the best ones that are left. One picture alone that something has held up is no reason for that.
/// (Until 2026-12-25 there was a line for each tier over Europe, over Finland and under northern lights, too. With the air out of a table the
/// tiers are one program there, and those lines said the same thing four times. Now three of them have a smaller world.)
/// (Until 2026-12-26 the one that was held up alone was over Europe. With one tier there was nothing better there that could have
/// been left out, and so nobody would have noticed.)
#[test]
fn e2e_on_android_what_takes_too_long_is_not_measured_better() {
    let _gpu = on_android();
    let stage = Stage::new("--measure --frames 2 --no-aurora --no-dither");
    let activity = stage.launch();
    // What does not count of the first line, and then the first of the two pictures that do. Together they take more than half a
    // second for each. (An image that does not come for two seconds is given up, and then the line begins anew.)
    let images = vulkan::ration(3);
    let before = counts();
    let shown = || calls(&before, "vkQueuePresentKHR");
    let held_up = |pictures: u64, for_so_long: Duration| {
        within("the next picture", || shown() == pictures && vulkan::somebody_waits());
        std::thread::sleep(for_so_long);
    };
    activity.open(UPRIGHT);
    held_up(3, Duration::from_millis(1100));
    // The other one, and what does not count of the second line. Both pictures that do take long.
    images.more(2 + 3);
    for pictures in [8, 9] {
        held_up(pictures, Duration::from_millis(700));
        images.more(1);
    }
    within("they were enough", || shown() == 10);
    drop(images);
    stage.ends_by_itself(&activity);
    let rows = table(&stage.phone.log());
    let mut expected: Vec<(String, u8)> = vec![("globe".into(), 0), ("globe".into(), 1)];
    let others = lines_of_one_tier(&["Finland no air"]);
    expected.extend(others[1..others.len() - 1].iter().map(|what| (what.clone(), 3)));
    expected.push(("globe again".into(), 1));
    let twice: Vec<_> = expected.iter().chain(&expected).cloned().collect();
    assert_eq!(rows.iter().map(|row| (row.what.clone(), row.tier)).collect::<Vec<_>>(), twice, "{:#?}", stage.phone.log());
    for tier in [3, 4] {
        let line = format!("left out: globe in tier {tier}, for in tier 2 a picture takes more than 0.5 s");
        assert_eq!(stage.said(&line), 2, "\"{line}\" is not in {:#?}", stage.phone.log());
    }
    stage.end(&activity);
}

/// Where every pixel goes through the air itself there is a line for each tier, and each is drawn in its own. (With the air out of a table all
/// tiers are the same picture, and nobody could tell by one which it was.)
#[test]
fn e2e_on_android_each_line_is_drawn_in_its_own_quality() {
    let _gpu = on_android();
    let parts = [Features::AIR_TABLE, Features::LAND, Features::NAMES, Features::RELIEF, Features::DITHER];
    let parts = parts.into_iter().fold(everything(), Features::without);
    let mut beside = Beside::with(parts);
    let pictures = [0, 1, 2, 3].map(|tier| beside.measured(&case(GLOBE, "", tier, parts), 0, UPRIGHT));
    let stage = Stage::new("--measure --frames 2 --no-air-table --no-dither");
    let activity = stage.launch();
    let (before, images) = (counts(), vulkan::ration(1));
    let shown = || calls(&before, "vkQueuePresentKHR");
    activity.open(UPRIGHT);
    within("the first picture", || shown() == 1 && vulkan::somebody_waits());
    'lines: for (line, picture) in pictures.iter().enumerate() {
        // The first picture of each line. (On a machine with much else to do one may begin anew, or there are no better ones.)
        while table(&stage.phone.log()).len() != line || !picture.differs_from(&activity).is_empty() {
            if line as u8 > stage.best_tier_at("globe") {
                break 'lines;
            }
            let after = shown() + 1;
            assert!(after < 60 && !activity.life().finishing, "tier {}: {:#?}", line + 1, stage.phone.log());
            images.more(1);
            within("the next picture", || (shown() == after && vulkan::somebody_waits()) || activity.life().finishing);
        }
        for (tier, other) in pictures.iter().enumerate().filter(|(tier, _)| *tier != line) {
            assert_ne!(other.differs_from(&activity), "", "tiers {} and {} look the same", line + 1, tier + 1);
        }
    }
    drop(images);
    activity.end();
}

/// If nobody says how many pictures there should be, each line takes a little more than a second,
/// however fast the phone is, and all of them less than a minute. Whoever ends the program meanwhile need
/// not wait for the rest.
///
/// (Until 2026-12-24 one line was held against the clock on the wall, which had to agree with it to a factor
/// of two. Where a machine stands still for a moment neither need be so.)
#[test]
fn e2e_on_android_a_line_takes_about_a_second() {
    let _gpu = on_android();
    let stage = Stage::new("--measure --tier 0");
    let activity = stage.launch();
    let (before, begin, lines) = (counts(), Instant::now(), || table(&stage.phone.log()).len());
    activity.open(UPRIGHT);
    within("two lines", || lines() >= 2);
    let (took, pictures) = (begin.elapsed().as_secs_f64(), calls(&before, "vkQueuePresentKHR"));
    // 0.3 seconds of each do not count, and 0.9 do. All of them take a minute at most. (Until 2026-12-25 it was less than one, for 48 lines.
    // Two more say what the image of the northern lights saves, in each of both tables, and it is a minute now.)
    let there = 2 * cases(everything()).len();
    assert!(took >= 2.0 * 1.2 && 1.2 * (there as f64) <= 60.0, "{took} s for two lines, and there are {there}");
    for row in &table(&stage.phone.log())[..2] {
        // No more pictures count than there were. (What the log says is rounded to a hundredth.)
        let every = 1.0e-3 * row.times[0];
        let together = (every + 5.0e-6) * pictures as f64;
        assert!(every <= took && together >= 0.9, "{}: {every} s for each of {pictures} pictures in {took} s", row.what);
    }
    activity.end();
    assert!(lines() < there, "it went on to the end");
    assert_eq!(stage.said("the program has ended"), 1);
}
