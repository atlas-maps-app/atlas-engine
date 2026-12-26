//! What photos of the ground cost an engine, that nothing of them is there without them, and that they come through whatever happens to a ground.
//! (What they look like is what `photos.rs` is about. How tiles get to the GPU is the same for what covers the ground: `cover_life.rs`.)
#![forbid(unsafe_code)]

use atlas_cover::{Choice, MOST_PLACES};
use atlas_engine::vulkan_trace::answers::{Answer, answer, change_surface_capabilities};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{CoverSize, DEFAULT_FRAME_TIMEOUT, Engine, GpuError, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, View};
use atlas_ground::{Ground, Surface};
use atlas_measure::{AllocScope, heap_tracking_active};
use atlas_vk::{VK_TIMEOUT, VkExtent2D};
use e2e::cover::{Covering, patches};
use e2e::failing::{FAILURE, command, fail_each_call};
use e2e::ground::{degree_of_mountains, with_a_degree};
use e2e::land::turned;
use e2e::life::{SDR, calls, live, told};
use e2e::photos::{BYTES, Photo, Photos, waves};
use e2e::{engine, gpu_lock, surface_engine};
use std::sync::OnceLock;
use std::time::Duration;

const PHOTOS: Features = Features::PHOTOS;
const GROUND: Features = Features::ALL.with(Features::GROUND);

fn mountains() -> &'static (Ground, Surface) {
    static THERE: OnceLock<(Ground, Surface)> = OnceLock::new();
    THERE.get_or_init(|| {
        let (ground, surface, _) = with_a_degree(&degree_of_mountains([7.0, 46.5]));
        (ground, surface)
    })
}

fn few_colours() -> impl Photo {
    let waves = waves(5, 0.001);
    move |at, _| (waves(at), 1.0)
}

/// Over the Alps, another place with every step.
fn flight(step: u32, size: (u32, u32)) -> View {
    turned(45.8 + 0.02 * f64::from(step), 7.2 + 0.03 * f64::from(step), 15_000.0, [40.0, -50.0, 0.0, 45.0], size)
}

fn fill(frame: &mut Frame, view: &View, ground: Option<&Ground>, photos: bool, features: Features) {
    let scene = Scene { ground, photos, ..Scene::default() };
    build_frame_with(frame, view, &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
}

fn frame_of(view: &View, ground: Option<&Ground>, photos: bool, features: Features) -> Frame {
    let mut frame = Frame::new();
    fill(&mut frame, view, ground, photos, features);
    frame
}

/// An image, a buffer, and what the program is told. In flight a picture brings along what is new in it, and nothing else, and takes no
/// memory. Beside that it has one thing more to do than without: to say where in a buffer the table is.
#[test]
fn e2e_photos_cost_what_they_say() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let (size, (ground, surface)) = ((320, 200), mountains());
    let mut eng = engine(size.0, size.1, SDR);
    let bare = live(&eng);
    let mut photos = Photos::new(&mut eng, 112, 0..14, None, few_colours());
    let with = live(&eng);
    // What the document says, and a user pays: another number is another decision.
    let (image, bytes) = (112 * 266_256, 266_256);
    assert_eq!(BYTES, bytes);
    let sum = 2 * image + 2 * 2304;
    let more = with.live_bytes - bare.live_bytes;
    // (Drivers may round each of them up, and a row of the image as well.)
    assert!((sum..=sum + image / 4 + 3 * 64 * 1024).contains(&more), "{more} bytes instead of {sum}");
    assert_eq!(with.live_allocations - bare.live_allocations, 3);
    eng.set_ground(Some(surface)).unwrap();

    let mut frame = Frame::new();
    let (mut brought, mut programs) = (0, 0);
    for step in 0..12 {
        let view = flight(step, size);
        fill(&mut frame, &view, Some(ground), true, GROUND);
        let plain = eng.render(&frame).unwrap();
        photos.choice.look(&view);
        photos.bring(&mut eng, &view);
        let settled = live(&eng);
        let scope = AllocScope::begin();
        fill(&mut frame, &view, Some(ground), eng.photos(), GROUND.with(PHOTOS));
        let stats = eng.render(&frame).unwrap();
        let allocations = (stats.heap_allocs, scope.allocs());
        assert!(frame.photos, "step {step}");
        assert!(stats.upload_bytes.is_multiple_of(bytes as u64), "step {step}");
        assert_eq!(
            (stats.passes, stats.draw_calls, stats.vertices, stats.pipeline_binds, stats.push_constant_bytes, stats.shaded_pixels),
            (plain.passes, plain.draw_calls, plain.vertices, plain.pipeline_binds, plain.push_constant_bytes, plain.shaded_pixels),
            "step {step}"
        );
        if stats.pipelines_created == 0 {
            assert_eq!(allocations, (0, 0), "step {step} allocated");
            assert_eq!(live(&eng), settled, "step {step} made something that stayed");
        }
        brought += stats.upload_bytes / bytes as u64;
        programs += stats.pipelines_created;
        // The same once more brings nothing along.
        assert_eq!(eng.render(&frame).unwrap().upload_bytes, 0, "step {step}");
    }
    println!("{brought} tiles in 12 pictures");
    assert_eq!(programs, 1, "programs with photos");
    assert!(brought > 60);
}

/// Off means absent. An engine that nobody gave any has no image, no buffer and no other kind of set, whatever a frame asks for: its
/// frames are the same to the last word, in what the driver is told and in the picture. And the program is the one that there was before.
#[test]
fn e2e_photos_that_are_off_are_not_there() {
    let _gpu = gpu_lock();
    let (size, (ground, surface)) = ((320, 200), mountains());
    let view = flight(3, size);
    let make = |with_photos: bool| {
        let journal = journal::record();
        let mut eng = engine(size.0, size.1, SDR);
        if with_photos {
            eng.set_photos(None).unwrap();
        }
        eng.set_ground(Some(surface)).unwrap();
        (eng, journal.take().into_iter().map(|line| command(&line).to_string()).collect::<Vec<_>>())
    };
    let ((mut innocent, before), (mut asked, after)) = (make(false), make(true));
    assert_eq!(before, after, "taking away what is not there is something to a driver");
    assert_eq!(live(&innocent), live(&asked));
    let never = frame_of(&view, Some(ground), false, GROUND);
    for (why, photos, features) in [("off", true, GROUND), ("without a file", false, GROUND.with(PHOTOS))] {
        let off = frame_of(&view, Some(ground), photos, features);
        assert_eq!((off.packets(), off.photos, off.push_bytes()), (never.packets(), false, never.push_bytes()), "{why}");
        innocent.render(&never).unwrap();
        asked.render(&off).unwrap();
        assert_eq!(told(&mut innocent, &never), told(&mut asked, &off), "{why}");
        assert!(innocent.pixels() == asked.pixels(), "{why}: another picture");
    }
    // Without a surface there is nothing that they could lie on. (On land there will be, one day.)
    assert!(!frame_of(&view, None, true, Features::ALL.with(PHOTOS)).photos);
    // Nobody who has them and leaves them off sees them either, and what is taken away leaves nothing behind.
    let mut eng = engine(size.0, size.1, SDR);
    let bare = live(&eng);
    let mut photos = Photos::new(&mut eng, 112, 0..14, None, few_colours());
    eng.set_ground(Some(surface)).unwrap();
    photos.bring(&mut eng, &view);
    eng.render(&frame_of(&view, Some(ground), eng.photos(), GROUND)).unwrap();
    innocent.render(&never).unwrap();
    assert!(eng.pixels() == innocent.pixels(), "they are off, and show");
    eng.render(&frame_of(&view, Some(ground), eng.photos(), GROUND.with(PHOTOS))).unwrap();
    let differ = eng.pixels().chunks_exact(4).zip(innocent.pixels().chunks_exact(4)).filter(|(a, b)| a != b).count();
    assert!(differ > 20_000, "they show in {differ} pixels");
    eng.set_ground(None).unwrap();
    eng.set_photos(None).unwrap();
    assert_eq!((live(&eng).live_allocations, live(&eng).live_bytes), (bare.live_allocations, bare.live_bytes));
}

/// Whatever safe code can say to an engine about them: what does not fit is refused before the driver hears of it, and the engine goes on.
#[test]
fn e2e_photos_that_do_not_fit_are_refused() {
    let _gpu = gpu_lock();
    let (size, (ground, surface)) = ((160, 120), mountains());
    let view = flight(0, size);
    let [plain, good] = [false, true].map(|photos| frame_of(&view, Some(ground), photos, Features::GROUND.with(PHOTOS)));
    let invalid = |result: Result<(), GpuError>| matches!(result, Err(GpuError::InvalidArgument(_)));
    let cells = vec![200; BYTES];
    let mut eng = engine(size.0, size.1, SDR);
    // An engine without any.
    let table = *Choice::of_some_places(6, 1).table();
    assert!(!eng.photos() && !eng.takes_photos());
    let sent = calls(|| {
        assert!(invalid(eng.give_photo(0, &cells)) && invalid(eng.tell_photos(&table)));
        for (places, at_once) in [(0, 1), (MOST_PLACES as u32 + 1, 1), (u32::MAX, 1), (6, 0)] {
            assert!(invalid(eng.set_photos(Some(CoverSize { places, at_once }))), "{places}, {at_once}");
        }
    });
    assert!(sent.is_empty() && !eng.takes_photos(), "{sent:?}");
    eng.set_ground(Some(surface)).unwrap();
    // They come before the ground, and go after it.
    let sent = calls(|| {
        assert!(invalid(eng.set_photos(Some(CoverSize { places: 6, at_once: 2 }))));
        assert_eq!(eng.render(&good).err(), Some(GpuError::FrameMismatch), "an engine without photos");
    });
    assert!(sent.is_empty(), "{sent:?}");
    eng.set_ground(None).unwrap();
    eng.set_photos(Some(CoverSize { places: 6, at_once: 2 })).unwrap();
    // (What covers land is another matter, and is not told what they are.)
    assert!(!eng.takes_cover() && invalid(eng.tell_cover(&table)));
    eng.set_ground(Some(surface)).unwrap();
    let sent = calls(|| {
        assert!(invalid(eng.set_photos(None)), "with a ground there");
        assert!(!eng.photos(), "nobody has said what is where");
        assert_eq!(eng.render(&good).err(), Some(GpuError::FrameMismatch));
        // So many go with a frame, each to a place that there is, and as many bytes as it has.
        assert!(invalid(eng.give_photo(6, &cells)) && invalid(eng.give_photo(u32::MAX, &cells)));
        for wrong in [&cells[..BYTES - 1], &cells[..BYTES / 4], &[]] {
            assert!(invalid(eng.give_photo(0, wrong)), "{} bytes", wrong.len());
        }
        for place in [0, 5, 0, 5] {
            assert_eq!(eng.give_photo(place, &cells), Ok(()));
        }
        assert!(!eng.takes_photos() && invalid(eng.give_photo(1, &cells)));
        eng.tell_photos(&table).unwrap();
    });
    assert!(sent.is_empty() && eng.photos(), "{sent:?}");
    // The frame says that they are there, and the program does not read them, or the other way round.
    let mut lies = [true, false].map(|photos| frame_of(&view, Some(ground), photos, Features::GROUND.with(PHOTOS)));
    lies[0].photos = false;
    lies[1].photos = true;
    for (lie, what) in lies.iter().zip(["a program that reads them", "a program that does not"]) {
        let sent = calls(|| assert!(matches!(eng.render(lie), Err(GpuError::InvalidArgument(_))), "{what}"));
        assert!(sent.is_empty(), "{what}: {sent:?}");
    }
    assert_eq!(eng.render(&good).unwrap().upload_bytes, 2 * BYTES as u64);
    assert!(eng.takes_photos());
    eng.render(&plain).unwrap();
}

/// Every call that they consist of fails once: when they come, when a ground comes that they lie on, and in the first picture with them. Nothing
/// is left behind, and the next try works.
#[test]
fn e2e_photos_that_fail_anywhere_leave_nothing_behind() {
    let _gpu = gpu_lock();
    let (size, (ground, surface)) = ((160, 120), mountains());
    let (view, features) = (flight(0, size), Features::GROUND.with(PHOTOS));
    let few = |eng: &mut Engine| Photos::new(eng, 20, 0..11, None, few_colours());
    let mut eng = engine(size.0, size.1, SDR);
    let bare = live(&eng);
    few(&mut eng).bring(&mut eng, &view);
    eng.set_ground(Some(surface)).unwrap();
    let [plain, frame] = [false, true].map(|photos| frame_of(&view, Some(ground), photos, features));
    eng.render(&frame).unwrap();
    let right = eng.pixels().to_vec();
    drop(eng);
    let expected = |line: &str| match command(line) {
        "vkGetDeviceProcAddr" => format!("MissingCommand({})", line.split(", ").nth(1).unwrap().trim_end_matches(')')),
        name => format!("Vk {{ call: {name:?}, result: {FAILURE} }}"),
    };
    let failed = fail_each_call("photos", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
        let begin = journal.take();
        let set = eng.set_photos(Some(CoverSize { places: 20, at_once: 20 }));
        let calls = [begin, journal.take()];
        let Some(line) = failing else {
            set.expect("photos");
            return calls;
        };
        assert_eq!(format!("{:?}", set.unwrap_err()), expected(line), "{line}");
        assert_eq!(live(&eng), bare, "{line}: what was made before it is still there");
        assert!(!eng.photos() && !eng.takes_photos(), "{line}");
        // They can be asked for again, and all is as if nothing had happened.
        few(&mut eng).bring(&mut eng, &view);
        eng.set_ground(Some(surface)).unwrap();
        eng.render(&frame).unwrap_or_else(|e| panic!("{e} after {line}"));
        assert!(eng.pixels() == &right[..], "another picture after {line}");
        calls
    });
    assert!(failed >= 8, "only {failed} calls were made to fail");

    let is_a_wait = |line: &str| ["vkDeviceWaitIdle", "vkWaitForFences"].contains(&command(line));
    let failed = fail_each_call("a ground with photos", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
        let mut photos = few(&mut eng);
        photos.bring(&mut eng, &view);
        let (begin, there) = (journal.take(), live(&eng));
        let set = eng.set_ground(Some(surface));
        let calls = [begin, journal.take()];
        let Some(line) = failing.filter(|line| !is_a_wait(line)) else {
            assert!(set.is_ok() || failing.is_some());
            return calls;
        };
        assert_eq!(format!("{:?}", set.unwrap_err()), expected(line), "{line}");
        assert_eq!(live(&eng), there, "{line}: the photos stay, and nothing else");
        eng.set_ground(Some(surface)).unwrap();
        eng.render(&frame).unwrap_or_else(|e| panic!("{e} after {line}"));
        assert!(eng.pixels() == &right[..], "another picture after {line}");
        calls
    });
    assert!(failed >= 8, "only {failed} calls were made to fail");

    let failed = fail_each_call("the first picture with photos", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
        few(&mut eng).bring(&mut eng, &view);
        eng.set_ground(Some(surface)).unwrap();
        let begin = journal.take();
        let drawn = eng.render(&frame);
        let calls = [begin, journal.take()];
        let Some(line) = failing else {
            drawn.expect("a picture");
            return calls;
        };
        // Then it is the end, as it is with every other part.
        assert!(drawn.is_err(), "went on without {line}");
        assert_eq!(eng.render(&plain).err(), Some(GpuError::Failed), "{line}");
        calls
    });
    assert!(failed >= 6, "only {failed} calls were made to fail");
}

/// While the GPU is busy for too long they stay, with all that a frame in flight reads or copies. And a window whose pictures are on their way while the
/// next one is made shows the same in the end as one that has never done anything else.
#[test]
fn e2e_photos_stay_until_the_gpu_is_done_with_them() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let (size, (ground, surface)) = ((160, 120), mountains());
    let features = Features::GROUND.with(PHOTOS);
    let mut eng = engine(size.0, size.1, SDR);
    Photos::new(&mut eng, 20, 0..11, None, few_colours()).bring(&mut eng, &flight(0, size));
    eng.set_ground(Some(surface)).unwrap();
    let frame = frame_of(&flight(0, size), Some(ground), true, features);
    {
        // The frame is handed over, and nobody hears that it is done.
        let _answers = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 3, result: VK_TIMEOUT, done: false }]);
        eng.set_frame_timeout(Duration::from_millis(5));
        assert_eq!(eng.render(&frame).err(), Some(GpuError::Timeout));
        assert!(!eng.takes_photos(), "the bytes are being copied");
        assert!(eng.give_photo(0, &vec![7; BYTES]).is_err());
        let before = live(&eng);
        assert_eq!(eng.set_ground(None), Err(GpuError::Timeout));
        assert_eq!(live(&eng).live_allocations, before.live_allocations);
    }
    eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    // The tiles are there now, and are not brought a second time.
    assert_eq!(eng.render(&frame).map(|stats| stats.upload_bytes), Ok(0));
    assert!(eng.takes_photos());

    let mut window = surface_engine(size.0, size.1, SDR);
    window.set_photos(Some(CoverSize { places: 40, at_once: 2 })).unwrap();
    window.set_ground(Some(surface)).unwrap();
    let mut photos = Photos::over(40, 0..11, None, few_colours());
    for step in 0..90 {
        // (It flies, and then it rests until all is there.)
        let view = flight(step.min(9), size);
        photos.choice.look(&view);
        photos.choice.look_again();
        if step > 9 {
            photos.choice.rest();
        }
        let missing: Vec<_> = photos.choice.missing().collect();
        for tile in missing {
            if window.takes_photos() {
                photos.put(&mut window, tile);
            }
        }
        photos.tell(&mut window);
        let stats = window.render(&frame_of(&view, Some(ground), window.photos(), features)).unwrap();
        assert!(stats.presents == 1 && stats.upload_bytes <= 2 * BYTES as u64);
    }
    photos.choice.look_again();
    assert_eq!(photos.choice.missing().count(), 0, "90 pictures are not enough");
    let last = |eng: &Engine| frame_of(&flight(9, size), Some(ground), eng.photos(), features);
    let shown = e2e::life::shown_as(&mut window, last);
    let mut right = engine(size.0, size.1, SDR);
    Photos::new(&mut right, 40, 0..11, None, few_colours()).bring(&mut right, &flight(9, size));
    right.set_ground(Some(surface)).unwrap();
    right.render(&last(&right)).unwrap();
    assert!(shown == e2e::decode_rgb8(right.pixel_layout(), right.pixels()), "another picture");
}

/// What covers the land and photos of the ground are two things that an engine may have at once, each with an image of its own. None is told what the other one is.
#[test]
fn e2e_photos_and_what_covers_the_land_do_not_meet() {
    let _gpu = gpu_lock();
    let (size, (ground, surface)) = ((160, 120), mountains());
    let view = flight(2, size);
    let world = e2e::land::World::coarse();
    let on_land = |eng: &Engine| {
        let mut frame = Frame::new();
        let scene = Scene { land: Some(&world.land), cover: eng.cover(), photos: eng.photos(), ..Scene::default() };
        let features = Features::LAND.with(Features::COVER).with(PHOTOS);
        build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
        assert!(frame.cover && !frame.photos);
        frame
    };
    let on_ground = |eng: &Engine| frame_of(&view, Some(ground), eng.photos(), Features::GROUND.with(PHOTOS));
    let picture = |cover: bool, photos: bool| {
        let mut eng = engine(size.0, size.1, SDR);
        let classes = [1, 3, 4, 5];
        if cover {
            Covering::new(&mut eng, 112, 9, patches(3, 0.004, classes)).bring(&mut eng, &view);
        }
        if photos {
            Photos::new(&mut eng, 40, 0..11, None, few_colours()).bring(&mut eng, &view);
        }
        let land = cover.then(|| {
            eng.set_land(Some(&world.corners)).unwrap();
            eng.render(&on_land(&eng)).unwrap();
            let picture = eng.pixels().to_vec();
            eng.set_land(None).unwrap();
            picture
        });
        let ground = photos.then(|| {
            eng.set_ground(Some(surface)).unwrap();
            eng.render(&on_ground(&eng)).unwrap();
            eng.pixels().to_vec()
        });
        (land, ground)
    };
    let both = picture(true, true);
    assert!(both.0 == picture(true, false).0, "the land has other colours with photos there");
    assert!(both.1 == picture(false, true).1, "the ground has other colours with something else there");
}
