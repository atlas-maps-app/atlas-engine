//! What tests of a layer's life have in common, be it of land, of ice or of lines: a small world
//! with that layer in it, what an engine is told and what it keeps, and what happens if any call that
//! the layer consists of fails: when it comes, in a window, and on another screen. And what happens then to
//! names and stars, which are drawn in the passes of all these, to relief, which is on the ground of all these, and
//! to a table of the air.

use crate::cover::{Covering, Ground, patches};
use crate::failing::{FAILURE, command, fail_each_call};
use crate::land::{World, land_frame};
use crate::lines::{LINES, lines_of};
use crate::names::{Named, made_up};
use crate::relief::{Hills, Relief};
use crate::sky::{Point, stars_of};
use crate::{SUN, decode_rgb8, engine, gpu_lock, surface_engine};
use atlas_assembler::Kind;
use atlas_camera::Camera;
use atlas_engine::vulkan_trace::answers::{Report, change_reports, change_surface_capabilities};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{Engine, GpuError, GpuMemStats, Scene, Settings, SurfaceSource, build_frame_with, vulkan_trace};
use atlas_frame::{Features, Frame, Layer, Line, OutputMode, View};
use atlas_geo::cover::{BUILT, CROPS, GRASS, TREES};
use atlas_geo::planets::Light;
use atlas_geo::stars::Stars;
use atlas_geo::strokes::{ROADS_FROM, road_rank, road_seen_from};
use atlas_geo::{Geodetic, names};
use atlas_math::DQuat;
use atlas_vk::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

pub const SDR: OutputMode = OutputMode::SdrSrgb;

pub fn above(lat: f64, lon: f64, height: f64, pitch: f64, (width, height_px): (u32, u32)) -> View {
    let camera = Camera::from_geodetic(Geodetic::from_degrees(lat, lon, height), 0.3, pitch, 0.0, 1.0);
    View { camera, width, height: height_px, density: 1.0, sun_dir: camera.pos.normalize(), sun_illuminance: SUN, exposure: 1.0 }
}

/// The coast of Norway, in tiles of several levels. Every `step` another place.
pub fn norway(step: u32, size: (u32, u32)) -> View {
    above(58.0 + 0.1 * f64::from(step), 5.0 + 0.1 * f64::from(step), 400_000.0, -0.6, size)
}

/// What the journal says when a viewport is set.
pub fn viewport(cmd: &str, [x, y]: [i32; 2], [width, height]: [u32; 2]) -> String {
    let viewport = format!("VkViewport {{ x: {x}, y: {y}, width: {width}, height: {height}, minDepth: 0, maxDepth: 1 }}");
    format!("vkCmdSetViewport({cmd}, 0, 1, [{viewport}])")
}

pub fn frame_of(view: &View, world: Option<&World>, features: Features) -> Frame {
    land_frame(view, world, Settings { features, tier: 1, output: SDR })
}

/// A world of few corners and the same picture of it with nothing else in it, for tests that
/// begin anew a hundred times.
#[derive(Clone, Copy)]
pub struct Simple {
    pub world: &'static World,
    pub features: Features,
    /// How many programs it takes, but for the one that draws the globe, and that for names.
    pub programs: usize,
    /// Names, which the engine has from its beginning.
    pub named: Option<&'static Named>,
    /// Stars, likewise. The sky is not turned: their directions are in ECEF.
    pub stars: Option<&'static Stars>,
    /// Light and shadow on the ground, likewise.
    pub relief: Option<&'static Relief>,
    /// What covers the ground, which comes before the land.
    pub cover: bool,
}

/// Three names around the coast of Norway, of both kinds and in all sizes, and one far away.
pub fn few_names() -> &'static Named {
    static FEW: OnceLock<Named> = OnceLock::new();
    use names::Kind::{Country, Town};
    FEW.get_or_init(|| {
        let near = [(Country, 12, [61.0, 9.0], "Here"), (Town, 14, [61.0, 0.0], "There"), (Town, 17, [64.0, 3.0], "O, too")];
        made_up(&[near[0], near[1], near[2], (Town, 20, [0.0, 0.0], "Far")])
    })
}

/// Three stars in the sky over Norway, from one that is no more than half white to one with a glare around
/// it. One is behind the Earth, and one behind the viewer.
pub fn few_stars() -> &'static Stars {
    static FEW: OnceLock<Stars> = OnceLock::new();
    FEW.get_or_init(|| {
        let view = norway(0, (160, 120));
        let at = |x, y, most, color| Point::with(&view, (x, y), most, color).light;
        let set = at(70.0, 90.0, 5.0, [100; 3]);
        let behind = Light { direction: -view.camera.forward(), ..set };
        stars_of(&[
            at(66.0, 12.0, 0.5, [130, 100, 60]),
            at(80.3, 22.0, 5.0, [88, 100, 140]),
            at(93.0, 9.5, 50.0, [160, 90, 40]),
            set,
            behind,
        ])
    })
}

/// Ground that rises and falls, on a single level: the smallest image there is.
pub fn few_hills() -> &'static Relief {
    static FEW: OnceLock<Relief> = OnceLock::new();
    FEW.get_or_init(|| {
        let hills = Hills::new(0x6665);
        Relief::new(1, |_, at| hills.height(at))
    })
}

/// A ground of large patches.
pub fn few_patches() -> impl Ground {
    patches(0x6665, 0.05, [TREES, GRASS, CROPS, BUILT])
}

/// Gives an engine without land the coarsest level of a ground, for Norway in a picture of any size.
pub fn covered(eng: &mut Engine, ground: impl Ground) {
    // (None is wider than this one, and all are as high.)
    Covering::new(eng, 6, 1, ground).bring(eng, &norway(0, (500, 100)));
}

impl Simple {
    pub fn land() -> Self {
        Self { world: World::coarse(), features: Features::LAND, programs: 2, named: None, stars: None, relief: None, cover: false }
    }

    /// All of the land is under ice.
    pub fn with_ice() -> Self {
        static ICY: OnceLock<World> = OnceLock::new();
        let coarse = &World::coarse().mosaic;
        let world = ICY.get_or_init(|| World::of(coarse.clone(), None, Some(coarse.clone())));
        Self { world, features: Features::LAND.with(Features::ICE), programs: 4, named: None, stars: None, relief: None, cover: false }
    }

    /// Two rivers and a border go through it.
    pub fn with_lines() -> Self {
        static LINED: OnceLock<World> = OnceLock::new();
        let world = LINED.get_or_init(|| {
            let mosaic = World::coarse().mosaic.clone();
            let strokes = |courses: Vec<Vec<[f64; 2]>>| {
                let kinds = vec![Some(Kind { rank: 0, dashed: false }); courses.len()];
                let lines = lines_of(courses.into_iter().map(|course| vec![course]).collect());
                Some(atlas_assembler::strokes(&lines, &kinds, mosaic.levels()).expect("strokes"))
            };
            let rivers = strokes(vec![vec![[60.0, 7.0], [61.5, 9.0], [61.0, 12.0]], vec![[63.0, 8.0], [65.0, 14.0]]]);
            let borders = strokes(vec![vec![[59.0, 11.0], [62.0, 12.5], [66.0, 15.0]]]);
            World::with(mosaic, None, None, rivers, borders)
        });
        // (Two for each of its passes, and the one that draws lines.)
        Self { world, features: LINES, programs: 5, named: None, stars: None, relief: None, cover: false }
    }

    /// The same with a road and a motorway.
    pub fn with_roads() -> Self {
        static ROADED: OnceLock<World> = OnceLock::new();
        let lines = Self::with_lines();
        let world = ROADED.get_or_init(|| {
            let of = lines.world;
            let courses = vec![vec![vec![[58.5, 8.0], [61.0, 9.5], [64.0, 12.0]]], vec![vec![[59.5, 6.5], [60.5, 14.0]]]];
            let kinds = [false, true].map(|is_motorway| Some(Kind { rank: road_rank(ROADS_FROM, is_motorway), dashed: false }));
            let roads = atlas_assembler::strokes_seen(&lines_of(courses), &kinds, of.mosaic.levels(), road_seen_from).expect("strokes");
            World::with_roads(of.mosaic.clone(), [of.rivers.clone(), of.borders.clone(), Some(roads)])
        });
        // (No more programs: those for lines draw all kinds of them.)
        Self { world, features: lines.features.with(Features::ROADS), ..lines }
    }

    /// The same, with names over all of it.
    pub fn with_names() -> Self {
        let lines = Self::with_lines();
        Self { features: LINES.with(Features::NAMES), named: Some(few_names()), ..lines }
    }

    /// The same with stars over it instead.
    pub fn with_stars() -> Self {
        let lines = Self::with_lines();
        Self { features: LINES.with(Features::STARS), stars: Some(few_stars()), ..lines }
    }

    /// The same with light and shadow on the ground instead.
    pub fn with_relief() -> Self {
        let lines = Self::with_lines();
        Self { features: LINES.with(Features::RELIEF), relief: Some(few_hills()), ..lines }
    }

    /// The same under air out of a table.
    pub fn with_a_table() -> Self {
        let lines = Self::with_lines();
        Self { features: LINES.with(Features::ATMOSPHERE).with(Features::AIR_TABLE), ..lines }
    }

    /// The same with colours of what covers the ground instead.
    pub fn with_cover() -> Self {
        let lines = Self::with_lines();
        Self { features: LINES.with(Features::COVER), cover: true, ..lines }
    }

    /// There from the first picture with it for as long as the engine, whatever becomes of land and window.
    fn has_table(self) -> bool {
        self.features.contains(Features::AIR_TABLE)
    }

    /// Gives an engine that has just begun its names, its stars and its relief.
    fn names_for(self, mut eng: Engine) -> Engine {
        if let Some(named) = self.named {
            eng.set_names(Some(&named.words)).expect("names");
        }
        if self.stars.is_some() {
            eng.set_stars(self.stars).expect("stars");
        }
        if let Some(relief) = self.relief {
            relief.given_to(&mut eng);
        }
        if self.cover {
            covered(&mut eng, few_patches());
        }
        eng
    }

    pub fn picture(self, eng: &Engine) -> Frame {
        let frame = match (self.named, self.stars, self.relief) {
            (None, None, None) if !self.cover => seen(eng, self.world, self.features),
            (named, stars, relief) => {
                let (width, height) = eng.size();
                let (names, stars) = (named.map(|named| &named.chosen), stars.map(|stars| (stars, DQuat::IDENTITY)));
                let scene =
                    Scene { land: Some(&self.world.land), names, stars, relief: eng.relief(), cover: eng.cover(), ..Scene::default() };
                let mut frame = Frame::new();
                let settings = Settings { features: self.features, tier: 1, output: SDR };
                build_frame_with(&mut frame, &norway(0, (width.max(1), height.max(1))), &scene, &settings).expect("a frame");
                let shows = eng.size() != (0, 0);
                assert_eq!(frame.drawn_names().is_empty(), named.is_none() || !shows);
                assert!(!shows || frame.packets().len() == 1 + usize::from(stars.is_some()));
                assert_eq!((frame.relief > 0, frame.cover), (relief.is_some(), self.cover));
                frame
            }
        };
        assert_eq!(frame.tiles_of(Layer::Ice).is_empty(), !self.features.contains(Features::ICE));
        // (Without a surface the engine has no size. The only pixel of a picture for that shows so much
        // of the ground that no line is as wide as to be seen.)
        for line in Line::ALL.into_iter().filter(|_| eng.size() != (0, 0)) {
            assert_eq!(frame.lines_of(line).is_empty(), !self.features.contains(line.feature()));
        }
        frame
    }

    /// What it has to look like.
    pub fn right(self, size: (u32, u32)) -> Vec<[u8; 3]> {
        let mut eng = self.names_for(engine(size.0, size.1, SDR));
        eng.set_land(Some(&self.world.corners)).unwrap();
        eng.render(&self.picture(&eng)).unwrap();
        decode_rgb8(eng.pixel_layout(), eng.pixels())
    }
}

/// Norway, for the size the engine has now.
pub fn seen(eng: &Engine, world: &World, features: Features) -> Frame {
    let (width, height) = eng.size();
    let frame = frame_of(&norway(0, (width.max(1), height.max(1))), Some(world), features);
    assert!(!frame.tiles().is_empty());
    frame
}

/// A picture as it has to be: drawn by an engine that does nothing else.
pub fn alone(size: (u32, u32), world: &World, picture: impl Fn(&Engine) -> Frame) -> Vec<[u8; 3]> {
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&world.corners)).unwrap();
    eng.render(&picture(&eng)).unwrap();
    decode_rgb8(eng.pixel_layout(), eng.pixels())
}

/// What the driver is told while `f` runs, sorted by name.
pub fn calls(f: impl FnOnce()) -> Vec<(&'static str, u64)> {
    let before = vulkan_trace::counts();
    f();
    vulkan_trace::since(&before)
}

/// All that the driver is told about a frame, word for word, but for how much time is left to wait.
pub fn told(eng: &mut Engine, frame: &Frame) -> Vec<String> {
    let journal = journal::record();
    eng.render(frame).unwrap();
    let without_time = |line: String| match command(&line) {
        "vkWaitForFences" => line.rsplit_once(", ").expect("a time").0.to_string(),
        _ => line,
    };
    journal.take().into_iter().map(without_time).collect()
}

/// What is there, whatever there has been before.
pub fn live(eng: &Engine) -> GpuMemStats {
    GpuMemStats { peak_bytes: 0, ..eng.gpu_stats() }
}

/// Shows the frame and returns the picture as it was presented.
pub fn shown_as(eng: &mut Engine, picture: impl Fn(&Engine) -> Frame) -> Vec<[u8; 3]> {
    assert!(eng.capture_next_frame());
    let frame = picture(eng);
    assert_eq!(eng.render(&frame).unwrap().presents, 1);
    decode_rgb8(eng.pixel_layout(), eng.pixels())
}

/// Whether these calls, which make everything that has the target's size, went as far as
/// the land's images. They come last, and with them comes the question whether the GPU can
/// count in bytes.
fn as_far_as_the_mask(calls: &[String]) -> bool {
    let question = format!("vkGetPhysicalDeviceFormatProperties(VkPhysicalDevice#1, {VK_FORMAT_S8_UINT}, out)");
    calls.contains(&question)
}

/// Every call that a layer consists of fails once: when it comes, when another one takes its
/// place, and when the picture gets another size. Nothing is left behind, the engine goes
/// on, and the next try works.
pub fn fails_anywhere(simple: Simple) {
    let _gpu = gpu_lock();
    let (size, world, other) = ((96, 64), simple.world, World::without_sea(2));
    let right = simple.right(size);
    let plain_picture = |eng: &mut Engine| eng.render(&frame_of(&norway(0, size), None, Features::NONE));
    // Compiling programs takes longer than all else together, so the picture afterwards is
    // drawn once for each command, not for each call of it.
    let drawn = RefCell::new(BTreeSet::new());
    let first_of_its_kind = |what: &str, line: &str| drawn.borrow_mut().insert(format!("{what}: {}", command(line)));
    let draws_again = |eng: &mut Engine, line: &str| {
        eng.render(&simple.picture(eng)).unwrap_or_else(|e| panic!("{e} after {line}"));
        assert!(decode_rgb8(eng.pixel_layout(), eng.pixels()) == right, "another picture after {line}");
    };

    let failed = fail_each_call("land", |journal, failing| {
        let mut eng = simple.names_for(engine(size.0, size.1, SDR));
        let (before, plain) = (journal.take(), live(&eng));
        let set = eng.set_land(Some(&world.corners));
        let calls = [before, journal.take()];
        let Some(line) = failing else {
            set.expect("land");
            draws_again(&mut eng, "nothing");
            return calls;
        };
        let expected = match command(line) {
            "vkGetDeviceProcAddr" => format!("MissingCommand({})", line.split(", ").nth(1).unwrap().trim_end_matches(')')),
            name => format!("Vk {{ call: {name:?}, result: {FAILURE} }}"),
        };
        assert_eq!(format!("{:?}", set.unwrap_err()), expected, "{line}");
        assert_eq!(live(&eng), plain, "{line}: what was made before it is still there");
        assert_eq!(eng.render(&simple.picture(&eng)).err(), Some(GpuError::FrameMismatch), "{line}: there is no land");
        let first = first_of_its_kind("land", line);
        if first {
            plain_picture(&mut eng).unwrap_or_else(|e| panic!("{e} without land, after {line}"));
        }
        eng.set_land(Some(&world.corners)).unwrap_or_else(|e| panic!("{e} after {line}"));
        if first {
            draws_again(&mut eng, line);
        }
        calls
    });
    assert!(failed >= 30, "only {failed} calls were made to fail");

    let failed = fail_each_call("another land", |journal, failing| {
        let mut eng = simple.names_for(engine(size.0, size.1, SDR));
        let plain = live(&eng);
        eng.set_land(Some(&other.corners)).unwrap();
        let before = journal.take();
        let set = eng.set_land(Some(&world.corners));
        let calls = [before, journal.take()];
        let Some(line) = failing else {
            set.expect("another land");
            draws_again(&mut eng, "nothing");
            return calls;
        };
        assert!(set.is_err(), "went on without {line}");
        // A wait that failed proves nothing about frames in flight: that is the end.
        if command(line) == "vkDeviceWaitIdle" {
            return calls;
        }
        assert_eq!(live(&eng), plain, "{line}: neither of the two is there");
        eng.set_land(Some(&world.corners)).unwrap_or_else(|e| panic!("{e} after {line}"));
        if first_of_its_kind("another land", line) {
            draws_again(&mut eng, line);
        }
        calls
    });
    assert!(failed >= 30, "only {failed} calls were made to fail");

    let failed = fail_each_call("land in another size", |journal, failing| {
        let mut eng = simple.names_for(engine(48, 80, SDR));
        eng.set_land(Some(&world.corners)).unwrap();
        let before = journal.take();
        let resized = eng.resize(size.0, size.1);
        let calls = [before, journal.take()];
        let Some(line) = failing else {
            resized.expect("another size");
            draws_again(&mut eng, "nothing");
            return calls;
        };
        assert!(resized.is_err(), "went on without {line}");
        // With no images there is nothing to draw land with, until they are made. (An
        // error that came before all else leaves the size there was.)
        if eng.size() == size {
            assert_eq!(eng.render(&simple.picture(&eng)).err(), Some(GpuError::NoTarget), "{line}");
            // The target comes before them: everything else can be drawn if it is there.
            let expected = (!as_far_as_the_mask(&calls[1])).then_some(GpuError::NoTarget);
            assert_eq!(plain_picture(&mut eng).err(), expected, "{line}");
        }
        // Land that comes now finds a target of the new size, or none, but nothing that is
        // left of the old one.
        eng.set_land(Some(&world.corners)).unwrap_or_else(|e| panic!("{e} after {line}"));
        eng.resize(size.0, size.1).unwrap_or_else(|e| panic!("{e} after {line}"));
        if first_of_its_kind("land in another size", line) {
            draws_again(&mut eng, line);
        }
        calls
    });
    assert!(failed >= 25, "only {failed} calls were made to fail");
}

/// What is made when a window with such a layer in it gets another size, call by call. What fails
/// of the window itself is the end, as it is without land. The images for the land are the
/// largest there are: if there is no memory for them, frames with land are refused and all
/// others are drawn, until the window has another size once more.
pub fn fails_in_a_window(simple: Simple) {
    let _gpu = gpu_lock();
    static WIDTH: AtomicU32 = AtomicU32::new(320);
    let _changed = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: WIDTH.load(Ordering::Relaxed), height: 120 });
    let right = simple.right((320, 120));
    let without_land = Cell::new(0);
    let failed = fail_each_call("land in a window of another size", |journal, failing| {
        WIDTH.store(320, Ordering::Relaxed);
        let mut eng = simple.names_for(surface_engine(320, 120, SDR));
        eng.set_land(Some(&simple.world.corners)).unwrap();
        let frame = simple.picture(&eng);
        eng.render(&frame).unwrap();
        let before = journal.take();
        // Built for the size before, so that it makes a new swapchain and draws nothing.
        WIDTH.store(400, Ordering::Relaxed);
        let rebuilt = eng.resize(400, 120).and_then(|()| eng.render(&frame));
        let calls = [before, journal.take()];
        match failing {
            Some(line) if !as_far_as_the_mask(&calls[1]) => {
                assert!(rebuilt.is_err(), "went on without {line}");
                return calls;
            }
            _ => assert_eq!(rebuilt.map(|s| (s.swapchain_recreations, s.presents)), Ok((1, 0)), "{failing:?}"),
        }
        let Some(line) = failing else { return calls };
        let others = [simple.named.is_some(), simple.stars.is_some(), simple.relief.is_some()].map(u32::from).iter().sum::<u32>();
        // (Of cover there are an image, what the program is told of it, and the buffer through which cells get there.)
        let others = others + 3 * u32::from(simple.has_table()) + 3 * u32::from(simple.cover);
        assert_eq!(live(&eng).live_allocations, 1 + others, "{line}: more than the corners is left of the land");
        for _ in 0..2 {
            assert_eq!(eng.render(&simple.picture(&eng)).err(), Some(GpuError::NoTarget), "{line}");
            let plain = frame_of(&norway(0, (400, 120)), None, Features::NONE);
            assert_eq!(eng.render(&plain).map(|s| s.presents), Ok(1), "without land, after {line}");
        }
        WIDTH.store(320, Ordering::Relaxed);
        eng.resize(320, 120).unwrap();
        assert!(shown_as(&mut eng, |eng| simple.picture(eng)) == right, "{line}: another picture in the next size");
        without_land.set(without_land.get() + 1);
        calls
    });
    assert!(failed >= 30 && without_land.get() >= 15, "only {failed} calls were made to fail, and {} of the land", without_land.get());
}

/// Another screen may store its pixels differently: all that belongs to the format is made
/// again, and no program is used that was made for the old one. (Vulkan forbids that. The driver here
/// draws the right picture all the same.) Whatever of it fails, the engine has no surface then and can
/// get one.
pub fn moves_to_another_format(simple: Simple) {
    const PROGRAMS: &str = "vkCreateGraphicsPipelines";
    let _gpu = gpu_lock();
    static FORMAT: AtomicU32 = AtomicU32::new(0);
    FORMAT.store(VK_FORMAT_B8G8R8A8_UNORM, Ordering::Relaxed);
    let _formats = change_reports(|report| {
        if let Report::SurfaceFormats(formats) = report {
            let format = FORMAT.load(Ordering::Relaxed);
            *formats = vec![VkSurfaceFormatKHR { format, colorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR }];
        }
    });
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let right = simple.right((160, 120));
    let failed = fail_each_call("a surface of another format", |journal, failing| {
        FORMAT.store(VK_FORMAT_B8G8R8A8_UNORM, Ordering::Relaxed);
        let mut eng = simple.names_for(surface_engine(160, 120, SDR));
        eng.set_land(Some(&simple.world.corners)).unwrap();
        assert!(shown_as(&mut eng, |eng| simple.picture(eng)) == right);
        let before = journal.take();
        FORMAT.store(VK_FORMAT_R8G8B8A8_UNORM, Ordering::Relaxed);
        let attached = eng.attach_surface(SurfaceSource::HEADLESS);
        let calls = [before, journal.take()];
        let Some(line) = failing else {
            attached.expect("a surface");
            let made = calls.each_ref().map(|calls| calls.iter().filter(|line| command(line) == PROGRAMS).count());
            assert_eq!(made[1], simple.programs, "all of them belong to the pass, which is another one now");
            assert_eq!(eng.swapchain().unwrap().format, VK_FORMAT_R8G8B8A8_UNORM);
            let drawn = self::calls(|| assert!(shown_as(&mut eng, |eng| simple.picture(eng)) == right, "in another format"));
            let more = drawn.iter().find(|call| call.0 == PROGRAMS).map_or(0, |call| call.1 as usize);
            // (What fills a table does not hang on the format of the screen.)
            assert_eq!(made[1] + more + usize::from(simple.has_table()), made[0], "as many programs as for the format before");
            return calls;
        };
        assert!(attached.is_err(), "went on without {line}");
        if command(line) == "vkDeviceWaitIdle" {
            return calls;
        }
        // It has none, and says so before it draws with what is not there.
        assert_eq!(eng.render(&simple.picture(&eng)).err(), Some(GpuError::SurfaceLost), "{line}");
        assert_eq!(eng.prepare(&simple.picture(&eng)).err(), Some(GpuError::SurfaceLost), "{line}");
        assert_eq!(eng.resize(160, 120).err(), Some(GpuError::SurfaceLost), "{line}");
        eng.attach_surface(SurfaceSource::HEADLESS).unwrap_or_else(|e| panic!("{e} after {line}"));
        assert!(shown_as(&mut eng, |eng| simple.picture(eng)) == right, "another picture after {line}");
        calls
    });
    assert!(failed >= 12, "only {failed} calls were made to fail");
}

/// As the journal writes a list.
pub fn list_of(items: &[String]) -> String {
    format!("[{}]", items.join(", "))
}

/// How a program counts for one side of its triangles.
pub fn counting(op: u32) -> String {
    format!(
        "VkStencilOpState {{ failOp: {VK_STENCIL_OP_KEEP}, passOp: {op}, depthFailOp: {VK_STENCIL_OP_KEEP}, \
         compareOp: {VK_COMPARE_OP_ALWAYS}, compareMask: 255, writeMask: 255, reference: 0 }}"
    )
}

/// How it picks the samples that have more than none, which is 127: those have the highest bit,
/// which that has not. `op`: what becomes of the count of every sample, picked or not.
pub fn more_than_none(op: u32, write: u32) -> String {
    format!(
        "VkStencilOpState {{ failOp: {op}, passOp: {op}, depthFailOp: {VK_STENCIL_OP_KEEP}, \
         compareOp: {VK_COMPARE_OP_NOT_EQUAL}, compareMask: 128, writeMask: {write}, reference: 127 }}"
    )
}
