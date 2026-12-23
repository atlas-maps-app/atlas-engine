//! What land costs an engine, that nothing of it is there without it, and that it comes
//! through whatever happens to an engine: resizes, windows that come and go, calls that
//! fail. (Where it shows is what `land.rs` is about.)
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::vulkan_trace::answers::{Answer, Report, answer, change_reports, change_surface_capabilities};
use atlas_engine::vulkan_trace::{self, journal, order};
use atlas_engine::{
    DEFAULT_FRAME_TIMEOUT, Engine, FRAMES_IN_FLIGHT, GpuError, GpuMemStats, MAX_PIPELINES, Scene, Settings, SurfaceSource, build_frame_with,
};
use atlas_frame::{DrawPacket, Features, Frame, LAND_WORDS, OutputMode, Sky, TILE_WORDS, TileDraw, View};
use atlas_geo::Geodetic;
use atlas_measure::{AllocScope, heap_tracking_active};
use atlas_vk::*;
use e2e::failing::{FAILURE, command, fail_each_call};
use e2e::land::{World, land_frame};
use e2e::{SUN, decode_rgb8, engine, gpu_lock, surface_engine};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const SDR: OutputMode = OutputMode::SdrSrgb;
const WITH_LAND: Features = Features::ALL.with(Features::LAND);

fn above(lat: f64, lon: f64, height: f64, pitch: f64, (width, height_px): (u32, u32)) -> View {
    let camera = Camera::from_geodetic(Geodetic::from_degrees(lat, lon, height), 0.3, pitch, 0.0, 1.0);
    View { camera, width, height: height_px, sun_dir: camera.pos.normalize(), sun_illuminance: SUN, exposure: 1.0 }
}

/// The coast of Norway, in tiles of several levels. Every `step` another place.
fn norway(step: u32, size: (u32, u32)) -> View {
    above(58.0 + 0.1 * f64::from(step), 5.0 + 0.1 * f64::from(step), 400_000.0, -0.6, size)
}

/// The middle of the Pacific: from here no land is above the horizon.
fn ocean(size: (u32, u32)) -> View {
    above(-48.0, -125.0, 100_000.0, -0.5, size)
}

fn frame_of(view: &View, world: Option<&World>, features: Features) -> Frame {
    land_frame(view, world, Settings { features, tier: 1, output: SDR })
}

/// Norway, for the size the engine has now, with the land that ships.
fn picture(eng: &Engine) -> Frame {
    seen(eng, World::shipped(), WITH_LAND)
}

/// The same from few corners and with nothing else in it, for tests that begin anew a
/// hundred times.
fn simple_picture(eng: &Engine) -> Frame {
    seen(eng, World::coarse(), Features::LAND)
}

fn seen(eng: &Engine, world: &World, features: Features) -> Frame {
    let (width, height) = eng.size();
    let frame = frame_of(&norway(0, (width.max(1), height.max(1))), Some(world), features);
    assert!(!frame.tiles().is_empty());
    frame
}

/// What such a frame has to look like: drawn by an engine that does nothing else.
fn right_picture(size: (u32, u32)) -> Vec<[u8; 3]> {
    alone(size, World::shipped(), picture)
}

fn alone(size: (u32, u32), world: &World, picture: impl Fn(&Engine) -> Frame) -> Vec<[u8; 3]> {
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&world.corners)).unwrap();
    eng.render(&picture(&eng)).unwrap();
    decode_rgb8(eng.pixel_layout(), eng.pixels())
}

/// What the driver is told while `f` runs, sorted by name.
fn calls(f: impl FnOnce()) -> Vec<(&'static str, u64)> {
    let before = vulkan_trace::counts();
    f();
    vulkan_trace::since(&before)
}

/// What is there, whatever there has been before.
fn live(eng: &Engine) -> GpuMemStats {
    GpuMemStats { peak_bytes: 0, ..eng.gpu_stats() }
}

/// Memory, objects, commands and bytes: equalities, as for the globe in `budget.rs`.
#[test]
fn e2e_land_costs_what_its_tiles_say() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let size = (640, 360);
    let world = World::shipped();
    let mut eng = engine(size.0, size.1, SDR);
    let plain = live(&eng);
    eng.set_land(Some(&world.corners)).unwrap();
    let with = live(&eng);

    // The corners, once; and for every pixel four samples of a byte, a count for each of
    // them, and their mean. Drivers may round each of the four up.
    let bytes = 4 * world.corners.words().len() as u64 + 9 * u64::from(size.0 * size.1);
    // What the document says, and a user pays: another number is another decision.
    assert_eq!(4 * world.corners.words().len(), 7_737_884);
    let more = with.live_bytes - plain.live_bytes;
    assert!((bytes..bytes + 4 * 64 * 1024).contains(&more), "{more} bytes instead of {bytes}");
    assert_eq!(with.live_allocations - plain.live_allocations, 4);
    // A buffer, three images with a view each, a framebuffer; a set layout, a pool for
    // the set, a pipeline layout; a pass and two programs.
    assert_eq!(with.live_objects - plain.live_objects, 1 + 6 + 1 + 3 + 3);

    let settings = Settings { features: WITH_LAND, tier: 1, output: SDR };
    let scene = Scene { sky: Sky::default(), land: Some(&world.land) };
    let mut frame = Frame::new();
    build_frame_with(&mut frame, &norway(0, size), &scene, &settings).unwrap();
    assert_eq!(eng.render(&frame).unwrap().pipelines_created, 1, "the globe with land is another program");
    let settled = live(&eng);
    let mut tiles_seen = Vec::new();
    for step in 0..60 {
        let scope = AllocScope::begin();
        build_frame_with(&mut frame, &norway(step, size), &scene, &settings).unwrap();
        let stats = eng.render(&frame).unwrap();
        assert_eq!((stats.heap_allocs, scope.allocs()), (0, 0), "frame {step} allocated");
        let tiles = frame.tiles().len() as u32;
        tiles_seen.push(tiles);
        assert_eq!((stats.passes, stats.draw_calls, stats.pipeline_binds), (1, tiles + 2, 3), "frame {step}");
        assert_eq!(stats.push_constant_bytes, 80 + 104 + 20 * tiles, "frame {step}");
        assert_eq!(frame.push_bytes(), stats.push_constant_bytes, "the frame says so itself");
        assert_eq!((stats.upload_bytes, stats.pipelines_created), (0, 0), "frame {step}");
        // A triangle for every edge, one to cover the mask, one for the globe.
        let edges: u32 = frame.tiles().iter().map(|tile| tile.count - 1).sum();
        assert_eq!(stats.vertices, 3 * (edges + 2), "frame {step}");
        assert_eq!(stats.shaded_pixels, 2 * u64::from(size.0 * size.1), "frame {step}: once for the mask, once for the picture");
    }
    assert_eq!(live(&eng), settled, "60 frames made something that stayed");
    assert!(tiles_seen.iter().min() >= Some(&4) && tiles_seen.iter().max() <= Some(&30), "{tiles_seen:?}");
    assert_eq!((LAND_WORDS, TILE_WORDS), (26, 5));

    // And the same from the driver's side: nothing but these on top of a frame without.
    let sent = calls(|| {
        eng.render(&frame).unwrap();
    });
    let without = frame_of(&norway(59, size), None, WITH_LAND);
    eng.render(&without).unwrap();
    let mut expected = calls(|| {
        eng.render(&without).unwrap();
    });
    let tiles = frame.tiles().len() as u64;
    for (name, more) in [
        ("vkCmdBindDescriptorSets", 1),
        ("vkCmdNextSubpass", 1),
        ("vkCmdBindPipeline", 2),
        ("vkCmdPushConstants", tiles + 1),
        ("vkCmdDraw", tiles + 1),
    ] {
        match expected.iter_mut().find(|(n, _)| *n == name) {
            Some((_, times)) => *times += more,
            None => expected.push((name, more)),
        }
    }
    expected.sort_unstable();
    assert_eq!(sent, expected);

    // Another size: other images, the same programs.
    let before = live(&eng);
    eng.resize(320, 180).unwrap();
    let smaller = frame_of(&norway(0, (320, 180)), Some(world), WITH_LAND);
    assert_eq!(eng.render(&smaller).unwrap().pipelines_created, 0);
    assert_eq!(live(&eng).live_objects, before.live_objects);
    eng.resize(size.0, size.1).unwrap();
    assert_eq!(live(&eng), before);
}

/// Rule 6: a part that is off, has no data or nothing to show is not there. The measure is
/// an engine that has never heard of land.
#[test]
fn e2e_without_land_a_frame_is_what_it_was() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let world = World::shipped();
    let (mut innocent, mut eng) = (engine(size.0, size.1, SDR), engine(size.0, size.1, SDR));
    let (coast, ocean) = (norway(0, size), ocean(size));
    for (what, view, land, features) in [
        ("it is off", &coast, Some(world), Features::ALL),
        ("there are no data", &coast, None, WITH_LAND),
        ("there is none in sight", &ocean, Some(world), WITH_LAND),
    ] {
        let expected = frame_of(view, None, Features::ALL);
        let frame = frame_of(view, land, features);
        assert_eq!((frame.packets(), frame.tiles().len()), (expected.packets(), 0), "{what}");
        assert_eq!(frame.push_bytes(), 80, "{what}");
        innocent.render(&expected).unwrap();
        // Nor does it matter that the engine could draw some.
        for has_land in [false, true] {
            eng.set_land(has_land.then_some(&world.corners)).unwrap();
            eng.render(&frame).unwrap();
            let [plain, sent] = [(&mut innocent, &expected), (&mut eng, &frame)].map(|(eng, frame)| {
                calls(|| {
                    let stats = eng.render(frame).unwrap();
                    assert_eq!((stats.draw_calls, stats.pipeline_binds, stats.push_constant_bytes), (1, 1, 80), "{what}");
                })
            });
            assert_eq!(plain, sent, "{what}, the engine has land: {has_land}");
            assert!(innocent.pixels() == eng.pixels(), "{what}: another picture, the engine has land: {has_land}");
        }
    }

    // It leaves nothing behind, however often it comes, and brings the same picture.
    eng.set_land(None).unwrap();
    let before = live(&eng);
    assert_eq!(before, live(&innocent));
    let frame = picture(&eng);
    let mut pictures = Vec::new();
    for _ in 0..3 {
        eng.set_land(Some(&world.corners)).unwrap();
        eng.render(&frame).unwrap();
        pictures.push(eng.pixels().to_vec());
        // Another one takes its place.
        let other = World::without_sea(3);
        eng.set_land(Some(&other.corners)).unwrap();
        eng.render(&frame_of(&norway(0, size), Some(&other), WITH_LAND)).unwrap();
        assert!(eng.pixels() != &pictures[0][..], "nothing but land looks like Norway");
        eng.set_land(None).unwrap();
        eng.set_land(None).expect("taking away what is not there is no mistake");
        assert_eq!(live(&eng), before);
    }
    assert!(pictures[0] == pictures[1] && pictures[0] == pictures[2], "the same frame gave another picture");
    innocent.render(&frame_of(&coast, None, Features::ALL)).unwrap();
    assert!(innocent.pixels() != &pictures[0][..], "land shows");
}

/// Whatever safe code can write into a frame: what does not fit is refused before the
/// driver hears of it, and the engine goes on.
#[test]
fn e2e_a_frame_with_land_that_does_not_fit_is_refused() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let world = World::shipped();
    let good = frame_of(&norway(0, size), Some(world), WITH_LAND);
    let corners = world.corners.words().len() as u32;
    /// The same frame with other tiles, and packets changed by `edit`.
    fn rebuilt(good: &Frame, tiles: &[TileDraw], edit: impl Fn(&mut DrawPacket)) -> Frame {
        let mut frame = Frame::new();
        (frame.target, frame.land) = (good.target, good.land);
        tiles.iter().for_each(|tile| frame.push_tile(*tile).unwrap());
        for packet in good.packets() {
            let mut packet = *packet;
            edit(&mut packet);
            frame.push(packet).unwrap();
        }
        frame
    }
    let with_tile = |edit: &dyn Fn(&mut TileDraw)| {
        let mut tiles = good.tiles().to_vec();
        edit(tiles.last_mut().unwrap());
        rebuilt(&good, &tiles, |_| ())
    };
    let mut foreign = rebuilt(&good, good.tiles(), |_| ());
    foreign.land.id ^= 1;
    let mut nobodys = rebuilt(&good, good.tiles(), |_| ());
    nobodys.land.id = 0;
    let coarse = frame_of(&norway(0, size), Some(World::coarse()), WITH_LAND);
    assert!(coarse.tiles().iter().all(|tile| tile.first + tile.count <= corners), "nothing else is wrong with it");
    let mismatch = [("tiles with another number", foreign), ("tiles of no land", nobodys), ("the tiles of another land", coarse)];
    let wrong = [
        ("a tile that ends behind the last corner", with_tile(&|t| t.count = corners - t.first + 1)),
        ("a tile that begins behind the last corner", with_tile(&|t| t.first = corners)),
        ("a tile that begins at the end of all numbers", with_tile(&|t| t.first = u32::MAX)),
        ("a tile that goes beyond all numbers", with_tile(&|t| t.count = u32::MAX)),
        ("a tile without a corner", with_tile(&|t| t.count = 0)),
        ("a tile with one corner, and no edge", with_tile(&|t| t.count = 1)),
        ("tiles, and a globe without land", rebuilt(&good, good.tiles(), |p| p.key.spec[10] = 0)),
        ("a globe with land, and no tiles", rebuilt(&good, &[], |_| ())),
        ("a globe with land that is 2", rebuilt(&good, good.tiles(), |p| p.key.spec[10] = 2)),
        ("no globe that shows the land", {
            let mut frame = rebuilt(&good, good.tiles(), |_| ());
            let mut other = good.packets()[0];
            other.key.spec[10] = 0;
            frame.push(other).unwrap();
            frame
        }),
    ];

    let mut eng = engine(size.0, size.1, SDR);
    let plain = frame_of(&norway(0, size), None, Features::ALL);
    eng.render(&plain).unwrap();
    let without = eng.pixels().to_vec();
    // An engine without land knows none.
    let none = calls(|| assert_eq!(eng.render(&good).err(), Some(GpuError::FrameMismatch)));
    assert_eq!(none, []);
    eng.set_land(Some(&world.corners)).unwrap();
    eng.render(&good).unwrap();
    let with = eng.pixels().to_vec();
    let settled = eng.gpu_stats();
    let refused = |frame: &Frame, eng: &mut Engine| {
        let mut error = None;
        let sent = calls(|| error = eng.render(frame).err());
        assert_eq!(sent, [], "it reached the driver: {error:?}");
        error.expect("it is refused")
    };
    for (what, frame) in &mismatch {
        assert_eq!(refused(frame, &mut eng), GpuError::FrameMismatch, "{what}");
    }
    for (what, frame) in &wrong {
        assert!(matches!(refused(frame, &mut eng), GpuError::InvalidArgument(_)), "{what}");
    }
    eng.render(&good).unwrap();
    assert!(eng.pixels() == &with[..], "another picture after frames that were refused");
    eng.render(&plain).unwrap();
    assert!(eng.pixels() == &without[..]);
    assert_eq!(eng.gpu_stats(), settled);
}

/// Whether these calls, which make everything that has the target's size, went as far as
/// the land's images. They come last, and with them comes the question whether the GPU can
/// count in bytes.
fn as_far_as_the_mask(calls: &[String]) -> bool {
    let question = format!("vkGetPhysicalDeviceFormatProperties(VkPhysicalDevice#1, {VK_FORMAT_S8_UINT}, out)");
    calls.contains(&question)
}

/// Every call that land consists of fails once: when it comes, when another one takes its
/// place, and when the picture gets another size. Nothing is left behind, the engine goes
/// on, and the next try works.
#[test]
fn e2e_land_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let (size, world, other) = ((96, 64), World::coarse(), World::without_sea(2));
    let right = alone(size, world, simple_picture);
    let plain_picture = |eng: &mut Engine| eng.render(&frame_of(&norway(0, size), None, Features::NONE));
    // Compiling programs takes longer than all else together, so the picture afterwards is
    // drawn once for each command, not for each call of it.
    let drawn = RefCell::new(BTreeSet::new());
    let first_of_its_kind = |what: &str, line: &str| drawn.borrow_mut().insert(format!("{what}: {}", command(line)));
    let draws_again = |eng: &mut Engine, line: &str| {
        eng.render(&simple_picture(eng)).unwrap_or_else(|e| panic!("{e} after {line}"));
        assert!(decode_rgb8(eng.pixel_layout(), eng.pixels()) == right, "another picture after {line}");
    };

    let failed = fail_each_call("land", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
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
        assert_eq!(eng.render(&simple_picture(&eng)).err(), Some(GpuError::FrameMismatch), "{line}: there is no land");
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
        let mut eng = engine(size.0, size.1, SDR);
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
        let mut eng = engine(48, 80, SDR);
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
            assert_eq!(eng.render(&simple_picture(&eng)).err(), Some(GpuError::NoTarget), "{line}");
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

/// What is made when a window with land in it gets another size, call by call. What fails
/// of the window itself is the end, as it is without land. The images for the land are the
/// largest there are: if there is no memory for them, frames with land are refused and all
/// others are drawn, until the window has another size once more.
#[test]
fn e2e_land_that_fails_in_a_window_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    static WIDTH: AtomicU32 = AtomicU32::new(320);
    let _changed = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: WIDTH.load(Ordering::Relaxed), height: 120 });
    let right = alone((320, 120), World::coarse(), simple_picture);
    let without_land = Cell::new(0);
    let failed = fail_each_call("land in a window of another size", |journal, failing| {
        WIDTH.store(320, Ordering::Relaxed);
        let mut eng = surface_engine(320, 120, SDR);
        eng.set_land(Some(&World::coarse().corners)).unwrap();
        let frame = simple_picture(&eng);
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
        assert_eq!(live(&eng).live_allocations, 1, "{line}: more than the corners is left of the land");
        for _ in 0..2 {
            assert_eq!(eng.render(&simple_picture(&eng)).err(), Some(GpuError::NoTarget), "{line}");
            let plain = frame_of(&norway(0, (400, 120)), None, Features::NONE);
            assert_eq!(eng.render(&plain).map(|s| s.presents), Ok(1), "without land, after {line}");
        }
        WIDTH.store(320, Ordering::Relaxed);
        eng.resize(320, 120).unwrap();
        assert!(shown_as(&mut eng, simple_picture) == right, "{line}: another picture in the next size");
        without_land.set(without_land.get() + 1);
        calls
    });
    assert!(failed >= 30 && without_land.get() >= 15, "only {failed} calls were made to fail, and {} of the land", without_land.get());
}

/// Shows the frame and returns the picture as it was presented.
fn shown(eng: &mut Engine) -> Vec<[u8; 3]> {
    shown_as(eng, picture)
}

fn shown_as(eng: &mut Engine, picture: impl Fn(&Engine) -> Frame) -> Vec<[u8; 3]> {
    assert!(eng.capture_next_frame());
    let frame = picture(eng);
    assert_eq!(eng.render(&frame).unwrap().presents, 1);
    decode_rgb8(eng.pixel_layout(), eng.pixels())
}

/// In a window: land comes and goes while frames are in flight, and it is there after a
/// resize, on another surface, and once a window has an area again.
#[test]
fn e2e_land_goes_along_with_the_window() {
    let _gpu = gpu_lock();
    static WIDTH: AtomicU32 = AtomicU32::new(320);
    WIDTH.store(320, Ordering::Relaxed);
    let _changed = change_surface_capabilities(|c| {
        let width = WIDTH.load(Ordering::Relaxed);
        c.currentExtent = VkExtent2D { width, height: if width == 0 { 0 } else { 200 } };
    });
    let world = World::shipped();
    let right = [right_picture((320, 200)), right_picture((400, 200))];
    let mut eng = surface_engine(320, 200, SDR);
    let in_flight = |eng: &mut Engine, frame: &Frame| {
        for n in 0..2 * FRAMES_IN_FLIGHT {
            assert_eq!(eng.render(frame).unwrap().presents, 1, "frame {n}");
        }
    };
    let plain = frame_of(&norway(0, (320, 200)), None, Features::ALL);
    in_flight(&mut eng, &plain);
    let objects = live(&eng);
    for round in 0..2 {
        eng.set_land(Some(&world.corners)).unwrap();
        let frame = picture(&eng);
        in_flight(&mut eng, &frame);
        assert!(shown(&mut eng) == right[0], "round {round}");
        in_flight(&mut eng, &frame);
        eng.set_land(None).unwrap();
        in_flight(&mut eng, &plain);
    }
    // (All that is new is what the captures are copied to.)
    assert_eq!(live(&eng).live_objects, objects.live_objects + 1, "land that is gone left something");

    eng.set_land(Some(&world.corners)).unwrap();
    assert!(shown(&mut eng) == right[0]);
    let objects = live(&eng);
    for width in [400, 320] {
        WIDTH.store(width, Ordering::Relaxed);
        eng.resize(width, 200).unwrap();
        assert!(shown(&mut eng) == right[usize::from(width == 400)], "{width} pixels wide");
    }
    // Land that comes between a new size and its first frame waits for that frame: the
    // images there still are have the old one.
    for width in [400, 320] {
        WIDTH.store(width, Ordering::Relaxed);
        eng.resize(width, 200).unwrap();
        eng.set_land(None).unwrap();
        let sent = calls(|| eng.set_land(Some(&world.corners)).unwrap());
        assert!(!sent.iter().any(|(name, _)| ["vkCreateFramebuffer", "vkCreateImage"].contains(name)), "{sent:?}");
        assert!(shown(&mut eng) == right[usize::from(width == 400)], "{width} pixels wide");
    }
    // No area: nothing to draw on, and nothing to draw land with.
    WIDTH.store(0, Ordering::Relaxed);
    eng.resize(0, 0).unwrap();
    assert_eq!(eng.render(&frame_of(&norway(0, (320, 200)), Some(world), WITH_LAND)).unwrap().presents, 0);
    eng.set_land(None).unwrap();
    eng.set_land(Some(&world.corners)).unwrap();
    WIDTH.store(320, Ordering::Relaxed);
    eng.resize(320, 200).unwrap();
    assert!(shown(&mut eng) == right[0], "after a window without area");
    // The surface goes, by itself or because the application lets go of it.
    for lost in [true, false] {
        let frame = picture(&eng);
        in_flight(&mut eng, &frame);
        if lost {
            let _answers =
                answer(&[Answer { command: "vkQueuePresentKHR", after: 0, times: 1, result: VK_ERROR_SURFACE_LOST_KHR, done: true }]);
            assert_eq!(eng.render(&frame).err(), Some(GpuError::SurfaceLost));
        } else {
            eng.detach_surface().unwrap();
        }
        // Land can come while there is no surface.
        eng.set_land(Some(&world.corners)).unwrap();
        eng.attach_surface(SurfaceSource::HEADLESS).unwrap();
        assert!(shown(&mut eng) == right[0], "on another surface, the old one was lost: {lost}");
        assert_eq!(eng.render(&frame).unwrap().pipelines_created, 0);
    }
    assert_eq!(live(&eng), objects);
}

/// Another screen may store its pixels differently: all that belongs to the format is made
/// again. Whatever of it fails, the engine has no surface then and can get one.
#[test]
fn e2e_land_moves_to_a_surface_of_another_format() {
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
    let right = alone((160, 120), World::coarse(), simple_picture);
    let failed = fail_each_call("a surface of another format", |journal, failing| {
        FORMAT.store(VK_FORMAT_B8G8R8A8_UNORM, Ordering::Relaxed);
        let mut eng = surface_engine(160, 120, SDR);
        eng.set_land(Some(&World::coarse().corners)).unwrap();
        assert!(shown_as(&mut eng, simple_picture) == right);
        let before = journal.take();
        FORMAT.store(VK_FORMAT_R8G8B8A8_UNORM, Ordering::Relaxed);
        let attached = eng.attach_surface(SurfaceSource::HEADLESS);
        let calls = [before, journal.take()];
        let Some(line) = failing else {
            attached.expect("a surface");
            assert_eq!(eng.swapchain().unwrap().format, VK_FORMAT_R8G8B8A8_UNORM);
            assert!(shown_as(&mut eng, simple_picture) == right, "in another format");
            return calls;
        };
        assert!(attached.is_err(), "went on without {line}");
        if command(line) == "vkDeviceWaitIdle" {
            return calls;
        }
        // It has none, and says so before it draws with what is not there.
        assert_eq!(eng.render(&simple_picture(&eng)).err(), Some(GpuError::SurfaceLost), "{line}");
        assert_eq!(eng.resize(160, 120).err(), Some(GpuError::SurfaceLost), "{line}");
        eng.attach_surface(SurfaceSource::HEADLESS).unwrap_or_else(|e| panic!("{e} after {line}"));
        assert!(shown_as(&mut eng, simple_picture) == right, "another picture after {line}");
        calls
    });
    assert!(failed >= 12, "only {failed} calls were made to fail");
}

/// More programs than the engine keeps, all of them with land: those that had to make room
/// still wait for their frames when the land goes.
#[test]
fn e2e_land_goes_with_all_of_its_programs() {
    let _gpu = gpu_lock();
    let mut eng = surface_engine(160, 120, SDR);
    let (width, height) = eng.size();
    let world = World::shipped();
    let good = frame_of(&norway(0, (width, height)), Some(world), WITH_LAND);
    let settled = live(&eng);
    eng.set_land(Some(&world.corners)).unwrap();
    for steps in 1..=MAX_PIPELINES as u32 + 1 {
        let mut frame = Frame::new();
        (frame.target, frame.land) = (good.target, good.land);
        good.tiles().iter().for_each(|tile| frame.push_tile(*tile).unwrap());
        let mut packet = good.packets()[0];
        packet.key.spec[2] = steps;
        frame.push(packet).unwrap();
        assert_eq!(eng.render(&frame).unwrap().pipelines_created, 1, "{steps}");
    }
    assert_eq!(eng.retired_pipelines(), 1, "one waits for a frame in flight");
    eng.set_land(None).unwrap();
    assert_eq!((eng.retired_pipelines(), eng.pipeline_count()), (0, 0));
    assert_eq!(order::take_violations(), [""; 0]);
    // The swapchain came with the first frame.
    let (now, chain) = (live(&eng), eng.swapchain().unwrap().images);
    assert_eq!(now.live_allocations, settled.live_allocations);
    assert!(now.live_objects <= settled.live_objects + 4 * chain, "{now:?} after {settled:?}");
}

/// While the GPU is busy for too long the land stays, and so does everything that a frame
/// in flight draws with.
#[test]
fn e2e_land_stays_until_the_gpu_is_done_with_it() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let world = World::shipped();
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&world.corners)).unwrap();
    let frame = picture(&eng);
    eng.render(&frame).unwrap();
    let (right, settled) = (eng.pixels().to_vec(), eng.gpu_stats());
    {
        // The frame is handed over, and nobody hears that it is done.
        let _answers = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 3, result: VK_TIMEOUT, done: false }]);
        eng.set_frame_timeout(Duration::from_millis(5));
        assert_eq!(eng.render(&frame).err(), Some(GpuError::Timeout));
        let sent = calls(|| {
            assert_eq!(eng.set_land(None), Err(GpuError::Timeout));
            assert_eq!(eng.set_land(Some(&World::without_sea(2).corners)), Err(GpuError::Timeout));
        });
        assert_eq!(sent, [("vkWaitForFences", 2)], "asking is all that may happen");
    }
    eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    assert_eq!(eng.gpu_stats(), settled);
    eng.render(&frame).expect("the land that was there");
    assert!(eng.pixels() == &right[..]);
}

/// As the journal writes a list.
fn list_of(items: &[String]) -> String {
    format!("[{}]", items.join(", "))
}

const BOTH: VkFlags = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;

/// A frame with land, word for word (`commands.rs` has the others): a CPU driver draws the
/// right picture whatever the order.
#[test]
fn e2e_a_frame_with_land_is_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let (w, h) = (96, 64);
    let mut eng = engine(w, h, SDR);
    eng.set_land(Some(&World::shipped().corners)).unwrap();
    let frame = picture(&eng);
    eng.render(&frame).unwrap();
    let journal = journal::record();
    eng.render(&frame).unwrap();
    let got = journal.take();

    let cmd = "VkCommandBuffer#1";
    let area = format!("VkRect2D {{ offset: VkOffset2D {{ x: 0, y: 0 }}, extent: VkExtent2D {{ width: {w}, height: {h} }} }}");
    let bind = |n: u32| format!("vkCmdBindPipeline({cmd}, {VK_PIPELINE_BIND_POINT_GRAPHICS}, VkPipeline#{n})");
    let push = |from: u32, bytes: u32| format!("vkCmdPushConstants({cmd}, VkPipelineLayout#1, {BOTH}, {from}, {bytes}, data)");
    // Without a vertex buffer: the shader finds the corners by the vertex's number.
    let draw = |vertices: u32, first: u32| format!("vkCmdDraw({cmd}, {vertices}, 1, {first}, 0)");
    let mut expected = vec![
        format!(
            "vkBeginCommandBuffer({cmd}, VkCommandBufferBeginInfo {{ flags: {VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT}, pInheritanceInfo: null }})"
        ),
        // The target black and opaque, as without land; no sample is land, and none has
        // been counted. (The mask is not cleared: all of it is written.)
        format!(
            "vkCmdBeginRenderPass({cmd}, VkRenderPassBeginInfo {{ renderPass: VkRenderPass#1, framebuffer: VkFramebuffer#1, \
             renderArea: {area}, clearValueCount: 3, pClearValues: [[0, 0, 0, 1], [0, 0, 0, 0], [0, 0, 0, 0]] }}, {VK_SUBPASS_CONTENTS_INLINE})"
        ),
        format!("vkCmdSetViewport({cmd}, 0, 1, [VkViewport {{ x: 0, y: 0, width: {w}, height: {h}, minDepth: 0, maxDepth: 1 }}])"),
        format!("vkCmdSetScissor({cmd}, 0, 1, [{area}])"),
        // Once for all three programs: they have one layout.
        format!(
            "vkCmdBindDescriptorSets({cmd}, {VK_PIPELINE_BIND_POINT_GRAPHICS}, VkPipelineLayout#1, 0, 1, [VkDescriptorSet#1], 0, null)"
        ),
        bind(1),
        push(0, 104),
    ];
    assert!(frame.tiles().len() > 4);
    for tile in frame.tiles() {
        // A triangle for each edge, which is a corner and the next.
        expected.extend([push(104, 20), draw(3 * (tile.count - 1), 3 * tile.first)]);
    }
    // All that was counted is land; then the globe, which knows where that is.
    expected.extend([bind(2), draw(3, 0), format!("vkCmdNextSubpass({cmd}, {VK_SUBPASS_CONTENTS_INLINE})")]);
    expected.extend([bind(3), push(0, 80), draw(3, 0), format!("vkCmdEndRenderPass({cmd})")]);
    assert_eq!(got[..expected.len()], expected);
    let rest: Vec<&str> = got[expected.len()..].iter().map(|line| command(line)).collect();
    let as_without =
        ["vkCmdCopyImageToBuffer", "vkCmdPipelineBarrier", "vkEndCommandBuffer", "vkQueueSubmit", "vkWaitForFences", "vkResetFences"];
    assert_eq!(rest, as_without);
}

/// What the mask is made with. Two frames in flight share its images: what a pass does
/// first waits for all that the one before does with them. And nothing of what is in them
/// is ever read from memory or written to it.
#[test]
fn e2e_the_mask_lives_inside_of_a_pass() {
    let _gpu = gpu_lock();
    let (w, h) = (96, 64);
    let mut eng = engine(w, h, SDR);
    let journal = journal::record();
    eng.set_land(Some(&World::shipped().corners)).unwrap();
    let lines = journal.take();
    let made = |name: &str| lines.iter().filter(|line| command(line) == name).cloned().collect::<Vec<_>>();

    // Four samples of each pixel, their counts, and what is left of them. Memory for them
    // is needed only by a GPU that does not keep them on the chip.
    let (one, four) = (VK_SAMPLE_COUNT_1_BIT, VK_SAMPLE_COUNT_4_BIT);
    let (color, stencil) = (VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT, VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT);
    let images = [
        (VK_FORMAT_R8_UNORM, four, color),
        (VK_FORMAT_S8_UINT, four, stencil),
        (VK_FORMAT_R8_UNORM, one, color | VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT),
    ];
    let image = |(format, samples, usage)| {
        format!(
            "vkCreateImage(VkDevice#1, VkImageCreateInfo {{ flags: 0, imageType: {VK_IMAGE_TYPE_2D}, format: {format}, \
             extent: VkExtent3D {{ width: {w}, height: {h}, depth: 1 }}, mipLevels: 1, arrayLayers: 1, samples: {samples}, \
             tiling: {VK_IMAGE_TILING_OPTIMAL}, usage: {}, sharingMode: {VK_SHARING_MODE_EXCLUSIVE}, queueFamilyIndexCount: 0, \
             pQueueFamilyIndices: null, initialLayout: {VK_IMAGE_LAYOUT_UNDEFINED} }}, null, out)",
            usage | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT
        )
    };
    assert_eq!(made("vkCreateImage"), images.map(image));

    let (clear, no) = (VK_ATTACHMENT_LOAD_OP_CLEAR, VK_ATTACHMENT_LOAD_OP_DONT_CARE);
    let (keep, forget) = (VK_ATTACHMENT_STORE_OP_STORE, VK_ATTACHMENT_STORE_OP_DONT_CARE);
    let (painted, counted) = (VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL);
    let read = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
    // The target as without land; of the others nothing is stored.
    let attachments = [
        (VK_FORMAT_R8G8B8A8_UNORM, one, [clear, keep, no, forget], VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL),
        (VK_FORMAT_R8_UNORM, four, [clear, forget, no, forget], painted),
        (VK_FORMAT_S8_UINT, four, [no, forget, clear, forget], counted),
        // Not cleared: the mean of the samples is written to every pixel.
        (VK_FORMAT_R8_UNORM, one, [no, forget, no, forget], read),
    ];
    let attachments = attachments.map(|(format, samples, [load, store, stencil_load, stencil_store], last)| {
        format!(
            "VkAttachmentDescription {{ flags: 0, format: {format}, samples: {samples}, loadOp: {load}, storeOp: {store}, \
             stencilLoadOp: {stencil_load}, stencilStoreOp: {stencil_store}, initialLayout: {VK_IMAGE_LAYOUT_UNDEFINED}, finalLayout: {last} }}"
        )
    });
    let used = |attachment: u32, layout: u32| format!("VkAttachmentReference {{ attachment: {attachment}, layout: {layout} }}");
    let subpasses = [
        // Counts, and paints the samples, whose mean goes to the mask.
        format!(
            "VkSubpassDescription {{ flags: 0, pipelineBindPoint: {VK_PIPELINE_BIND_POINT_GRAPHICS}, inputAttachmentCount: 0, \
             pInputAttachments: null, colorAttachmentCount: 1, pColorAttachments: [{}], pResolveAttachments: {}, \
             pDepthStencilAttachment: {}, preserveAttachmentCount: 0, pPreserveAttachments: null }}",
            used(1, painted),
            used(3, painted),
            used(2, counted)
        ),
        // Reads the mask, and draws what is seen.
        format!(
            "VkSubpassDescription {{ flags: 0, pipelineBindPoint: {VK_PIPELINE_BIND_POINT_GRAPHICS}, inputAttachmentCount: 1, \
             pInputAttachments: [{}], colorAttachmentCount: 1, pColorAttachments: [{}], pResolveAttachments: null, \
             pDepthStencilAttachment: null, preserveAttachmentCount: 0, pPreserveAttachments: null }}",
            used(3, read),
            used(0, painted)
        ),
    ];
    const OUTPUT: VkFlags = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
    const LATE: VkFlags = VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT;
    const TESTS: VkFlags = VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT | LATE;
    const COPY: VkFlags = VK_PIPELINE_STAGE_TRANSFER_BIT;
    const PAINT: VkFlags = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
    const COUNT: VkFlags = VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT;
    const LOOK: VkFlags = VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_READ_BIT;
    const ALL_ELSE: u32 = VK_SUBPASS_EXTERNAL;
    let dependencies = [
        // The mask's images: the frame before has painted, counted and (which comes before
        // painting the picture, so it is over as well) read them, before anything of that
        // begins again. Clearing is painting, and for the counts an early test.
        ([ALL_ELSE, 0], [OUTPUT | LATE, OUTPUT | TESTS], [PAINT | COUNT, PAINT | COUNT | LOOK], 0),
        // The mean of a pixel's samples is written, by the stage that paints, before this
        // pixel's shader reads it. Of other pixels nobody has to know: a GPU that draws in
        // tiles can go from one part to the next inside of each.
        (
            [0, 1],
            [OUTPUT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT | OUTPUT],
            [PAINT, VK_ACCESS_INPUT_ATTACHMENT_READ_BIT | PAINT],
            VK_DEPENDENCY_BY_REGION_BIT,
        ),
        // The target, as without land (`e2e_render_passes_say_what_comes_before_and_after`).
        ([ALL_ELSE, 1], [COPY | OUTPUT, OUTPUT], [VK_ACCESS_TRANSFER_READ_BIT, PAINT], 0),
        ([1, ALL_ELSE], [OUTPUT, COPY], [PAINT, VK_ACCESS_TRANSFER_READ_BIT], 0),
    ];
    let dependencies = dependencies.map(|([from, to], [stage, next_stage], [access, next_access], flags)| {
        format!(
            "VkSubpassDependency {{ srcSubpass: {from}, dstSubpass: {to}, srcStageMask: {stage}, dstStageMask: {next_stage}, \
             srcAccessMask: {access}, dstAccessMask: {next_access}, dependencyFlags: {flags} }}"
        )
    });
    let pass = format!(
        "vkCreateRenderPass(VkDevice#1, VkRenderPassCreateInfo {{ flags: 0, attachmentCount: 4, pAttachments: {}, subpassCount: 2, \
         pSubpasses: {}, dependencyCount: 4, pDependencies: {} }}, null, out)",
        list_of(&attachments),
        list_of(&subpasses),
        list_of(&dependencies)
    );
    assert_eq!(made("vkCreateRenderPass"), [pass]);

    // The corners are for the vertex shader only, the mask for the fragment shader.
    let binding = |n: u32, kind: u32, stage: VkFlags| {
        format!(
            "VkDescriptorSetLayoutBinding {{ binding: {n}, descriptorType: {kind}, descriptorCount: 1, stageFlags: {stage}, \
             pImmutableSamplers: null }}"
        )
    };
    let bindings = [
        binding(0, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, VK_SHADER_STAGE_VERTEX_BIT),
        binding(1, VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, VK_SHADER_STAGE_FRAGMENT_BIT),
    ];
    let set_layout = format!(
        "vkCreateDescriptorSetLayout(VkDevice#1, VkDescriptorSetLayoutCreateInfo {{ flags: 0, bindingCount: 2, pBindings: {} }}, null, out)",
        list_of(&bindings)
    );
    assert_eq!(made("vkCreateDescriptorSetLayout"), [set_layout]);
    // All of the corners; the mask in the layout that the pass gives it for reading.
    let writes = format!(
        "[VkWriteDescriptorSet {{ dstSet: VkDescriptorSet#1, dstBinding: 0, dstArrayElement: 0, descriptorCount: 1, \
         descriptorType: {VK_DESCRIPTOR_TYPE_STORAGE_BUFFER}, pImageInfo: null, pBufferInfo: [VkDescriptorBufferInfo {{ \
         buffer: VkBuffer#1, offset: 0, range: {VK_WHOLE_SIZE} }}], pTexelBufferView: null }}, \
         VkWriteDescriptorSet {{ dstSet: VkDescriptorSet#1, dstBinding: 1, dstArrayElement: 0, descriptorCount: 1, \
         descriptorType: {VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT}, pImageInfo: [VkDescriptorImageInfo {{ sampler: null, \
         imageView: VkImageView#4, imageLayout: {read} }}], pBufferInfo: null, pTexelBufferView: null }}]"
    );
    assert_eq!(made("vkUpdateDescriptorSets"), [format!("vkUpdateDescriptorSets(VkDevice#1, 2, {writes}, 0, null)")]);
    // (The views are numbered here: the target's, then the mask's in the order above.)
    let framebuffer = format!(
        "vkCreateFramebuffer(VkDevice#1, VkFramebufferCreateInfo {{ flags: 0, renderPass: VkRenderPass#1, attachmentCount: 4, \
         pAttachments: [VkImageView#1, VkImageView#2, VkImageView#3, VkImageView#4], width: {w}, height: {h}, layers: 1 }}, null, out)"
    );
    assert_eq!(made("vkCreateFramebuffer"), [framebuffer]);

    let pipelines = made("vkCreateGraphicsPipelines");
    assert_eq!(pipelines.len(), 2);
    let face = |pass: u32, compare: u32, write: u32| {
        format!(
            "VkStencilOpState {{ failOp: {VK_STENCIL_OP_KEEP}, passOp: {pass}, depthFailOp: {VK_STENCIL_OP_KEEP}, \
             compareOp: {compare}, compareMask: 255, writeMask: {write}, reference: 0 }}"
        )
    };
    let (up, down) = (VK_STENCIL_OP_INCREMENT_AND_WRAP, VK_STENCIL_OP_DECREMENT_AND_WRAP);
    // One up for each triangle on whose front a sample is, one down for each back (wrapping:
    // on the way it may be less than none). The colours are left alone.
    let counts = [face(up, VK_COMPARE_OP_ALWAYS, 255), face(down, VK_COMPARE_OP_ALWAYS, 255)];
    // What is not none is land; the counts are only looked at.
    let covers = [(); 2].map(|()| face(VK_STENCIL_OP_KEEP, VK_COMPARE_OP_NOT_EQUAL, 0));
    for (n, (line, [front, back], stages, written)) in
        [(&pipelines[0], counts, 1, 0), (&pipelines[1], covers, 2, VK_COLOR_COMPONENT_R_BIT)].into_iter().enumerate()
    {
        for part in [
            // A count needs no shader for its pixels.
            format!("stageCount: {stages}, pStages: ["),
            // Both sides of a triangle count.
            format!("cullMode: {VK_CULL_MODE_NONE}, frontFace: {VK_FRONT_FACE_COUNTER_CLOCKWISE}, "),
            format!("rasterizationSamples: {four}, sampleShadingEnable: {VK_FALSE}, "),
            format!("depthTestEnable: {VK_FALSE}, depthWriteEnable: {VK_FALSE}, "),
            format!("stencilTestEnable: {VK_TRUE}, front: {front}, back: {back}, "),
            format!("colorWriteMask: {written} }}"),
            "layout: VkPipelineLayout#1, renderPass: VkRenderPass#1, subpass: 0, ".to_string(),
        ] {
            assert!(line.contains(&part), "program {n}: {part}\nis missing in\n{line}");
        }
    }
}

/// Not every device can count in a format that is nothing but a count. Vulkan promises one
/// of two others; and where it cannot be done at all, the engine goes on without land.
#[test]
fn e2e_land_makes_do_with_what_a_device_has() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let world = World::shipped();
    let right = right_picture(size);
    const NONE_OF_THEM: [u32; 3] = [VK_FORMAT_S8_UINT, VK_FORMAT_D24_UNORM_S8_UINT, VK_FORMAT_D32_SFLOAT_S8_UINT];
    let without = |missing: &'static [u32]| {
        change_reports(move |report| {
            if let Report::Format(format, properties) = report {
                if missing.contains(&format) {
                    properties.optimalTilingFeatures &= !VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT;
                }
            }
        })
    };
    {
        let _changed = without(&NONE_OF_THEM[..2]);
        let mut eng = engine(size.0, size.1, SDR);
        let journal = journal::record();
        eng.set_land(Some(&world.corners)).unwrap();
        let lines = journal.take();
        let (format, usage) = (VK_FORMAT_D32_SFLOAT_S8_UINT, VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT);
        let with = |name: &str, part: String| lines.iter().any(|line| command(line) == name && line.contains(&part));
        assert!(with("vkCreateImage", format!("format: {format}, ")), "{lines:#?}");
        assert!(with("vkCreateImage", format!("usage: {}, ", usage | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT)));
        // A view that is drawn to has to have all that the format has.
        let both = VK_IMAGE_ASPECT_DEPTH_BIT | VK_IMAGE_ASPECT_STENCIL_BIT;
        assert!(with("vkCreateImageView", format!("aspectMask: {both}, ")));
        assert!(with("vkCreateRenderPass", format!("format: {format}, samples: {VK_SAMPLE_COUNT_4_BIT}, ")));
        eng.render(&picture(&eng)).unwrap();
        assert!(decode_rgb8(eng.pixel_layout(), eng.pixels()) == right, "another format of the counts, another picture");
    }
    let refused = |expected: GpuError| {
        let mut eng = engine(size.0, size.1, SDR);
        let before = live(&eng);
        assert_eq!(eng.set_land(Some(&world.corners)), Err(expected));
        assert_eq!(live(&eng), before, "{expected:?}");
        let plain = frame_of(&norway(0, size), None, Features::ALL);
        eng.render(&plain).unwrap_or_else(|e| panic!("no picture without land: {e}, after {expected:?}"));
    };
    {
        let _changed = without(&NONE_OF_THEM);
        refused(GpuError::UnsupportedFormat(VK_FORMAT_S8_UINT));
    }
    let _changed = change_reports(|report| {
        if let Report::Device(device) = report {
            device.limits.maxStorageBufferRange = 1 << 20;
        }
    });
    refused(GpuError::InvalidArgument("a buffer larger than shaders can read"));
}
