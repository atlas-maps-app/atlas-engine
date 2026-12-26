//! What it costs an engine to know what covers the ground, that nothing of it is there without it, and that it comes through whatever
//! happens to an engine. (What it looks like is what `cover.rs` is about.)
#![forbid(unsafe_code)]

use atlas_cover::{Choice, MOST_PLACES, Table};
use atlas_engine::vulkan_trace::answers::{Answer, answer, change_surface_capabilities};
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{CoverSize, DEFAULT_FRAME_TIMEOUT, Engine, FRAMES_IN_FLIGHT, GpuError, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::cover::{CROPS, Cells, GRASS, TREES};
use atlas_measure::{AllocScope, heap_tracking_active};
use atlas_vk::*;
use e2e::cover::{Covering, patches};
use e2e::failing::{FAILURE, command, fail_each_call};
use e2e::land::World;
use e2e::life::{
    SDR, Simple, above, calls, covered, fails_anywhere, fails_in_a_window, few_patches, live, moves_to_another_format, norway, shown_as,
};
use e2e::lines::LINES;
use e2e::{decode_rgb8, engine, gpu_lock, surface_engine};
use std::ops::Range;
use std::time::Duration;

const COVER: Features = Features::COVER;

fn fill(frame: &mut Frame, view: &View, world: Option<&World>, cover: bool, features: Features) {
    let scene = Scene { land: world.map(|world| &world.land), cover, ..Scene::default() };
    build_frame_with(frame, view, &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
}

fn frame_of(view: &View, world: Option<&World>, cover: bool, features: Features) -> Frame {
    let mut frame = Frame::new();
    fill(&mut frame, view, world, cover, features);
    frame
}

/// The two kinds of pictures that it is seen in: with lines on the land, for which it has another program, and without.
fn pictures() -> [(&'static str, Features); 2] {
    let land = Features::ALL.with(Features::LAND);
    [("land", land), ("lines", land.with(Features::LAKES).with(Features::ICE).with(LINES))]
}

/// Over the Alps and the plain of the Po, another place with every step.
fn flight(step: u32, size: (u32, u32)) -> View {
    above(44.0 + 0.02 * f64::from(step), 7.0 + 0.03 * f64::from(step), 60_000.0, -1.0, size)
}

/// Bytes of the image, of the buffer that all tiles of a picture go through, and of what the program is told, for two frames.
fn bytes(places: u64, at_once: u64) -> [u64; 3] {
    [places * 66_564, at_once * 66_564, 2 * 2304]
}

/// An image, a buffer, and what the program is told. In flight a picture brings along what is new in it, and nothing else, and takes no
/// memory. Beside that it has one thing more to do than without: to say where in a buffer the table is.
#[test]
fn e2e_cover_costs_what_it_says() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let (size, world) = ((320, 200), World::with_lines());
    let mut eng = engine(size.0, size.1, SDR);
    let bare = live(&eng);
    let mut covering = Covering::new(&mut eng, 112, 12, patches(3, 0.004, [TREES, GRASS, CROPS, TREES]));
    let with = live(&eng);
    // What the document says, and a user pays: another number is another decision.
    let [image, others @ ..] = bytes(112, 112);
    let sum = image + others.iter().sum::<u64>();
    let more = with.live_bytes - bare.live_bytes;
    // Drivers may round each of them up, and a row of the image as well: Mesa's makes 320 texels of the 258, and 260 rows.
    assert!((sum..=sum + image / 4 + 3 * 64 * 1024).contains(&more), "{more} bytes instead of {sum}");
    assert_eq!(with.live_allocations - bare.live_allocations, 3);
    eng.set_land(Some(&world.corners)).unwrap();

    let mut frame = Frame::new();
    for (what, features) in pictures() {
        let (mut brought, mut programs) = (0, 0);
        for step in 0..12 {
            let view = flight(step, size);
            fill(&mut frame, &view, Some(world), true, features);
            let plain = eng.render(&frame).unwrap();
            covering.choice.look(&view);
            let missing = covering.choice.missing().count() as u64;
            covering.bring(&mut eng, &view);
            let settled = live(&eng);
            let scope = AllocScope::begin();
            fill(&mut frame, &view, Some(world), eng.cover(), features.with(COVER));
            let stats = eng.render(&frame).unwrap();
            let allocations = (stats.heap_allocs, scope.allocs());
            assert!(frame.cover, "{what}, step {step}");
            assert!(stats.upload_bytes.is_multiple_of(66_564) && stats.upload_bytes >= 66_564 * missing, "{what}, step {step}");
            assert_eq!(
                (stats.passes, stats.draw_calls, stats.vertices, stats.pipeline_binds, stats.push_constant_bytes, stats.shaded_pixels),
                (plain.passes, plain.draw_calls, plain.vertices, plain.pipeline_binds, plain.push_constant_bytes, plain.shaded_pixels),
                "{what}, step {step}"
            );
            if stats.pipelines_created == 0 {
                assert_eq!(allocations, (0, 0), "{what}, step {step} allocated");
                assert_eq!(live(&eng), settled, "{what}, step {step} made something that stayed");
            }
            brought += stats.upload_bytes / 66_564;
            programs += stats.pipelines_created;
            // The same once more brings nothing along.
            assert_eq!(eng.render(&frame).unwrap().upload_bytes, 0, "{what}, step {step}");
        }
        assert_eq!(programs, 1, "{what}: programs with cover");
        println!("{what}: {brought} tiles in 12 pictures");
    }
}

/// All that the driver is told about a frame, word for word, but for how much time is left to wait.
fn told(eng: &mut Engine, frame: &Frame) -> Vec<String> {
    let journal = journal::record();
    eng.render(frame).unwrap();
    let without_time = |line: String| match command(&line) {
        "vkWaitForFences" => line.rsplit_once(", ").expect("a time").0.to_string(),
        _ => line,
    };
    journal.take().into_iter().map(without_time).collect()
}

/// Off means absent. An engine that nobody gave any has no image, no buffer and no other kind of set, whatever a frame asks for: its
/// frames are the same to the last word, in what the driver is told and in the picture. And the program is the one that there was before
/// anybody thought of this.
#[test]
fn e2e_cover_that_is_off_is_not_there() {
    let _gpu = gpu_lock();
    let (size, world) = ((320, 200), World::with_lines());
    let view = flight(0, size);
    let make = |with_cover: bool| {
        let journal = journal::record();
        let mut eng = engine(size.0, size.1, SDR);
        if with_cover {
            eng.set_cover(None).unwrap();
        }
        eng.set_land(Some(&world.corners)).unwrap();
        (eng, journal.take().into_iter().map(|line| command(&line).to_string()).collect::<Vec<_>>())
    };
    let ((mut innocent, before), (mut asked, after)) = (make(false), make(true));
    assert_eq!(before, after, "taking away what is not there is something to a driver");
    assert_eq!(live(&innocent), live(&asked));
    for (what, features) in pictures() {
        let never = frame_of(&view, Some(world), false, features);
        for (why, cover, features) in [("off", true, features), ("without a file", false, features.with(COVER))] {
            let off = frame_of(&view, Some(world), cover, features);
            assert_eq!((off.packets(), off.cover, off.push_bytes()), (never.packets(), false, never.push_bytes()), "{what}, {why}");
            innocent.render(&never).unwrap();
            asked.render(&off).unwrap();
            assert_eq!(told(&mut innocent, &never), told(&mut asked, &off), "{what}, {why}");
            assert!(innocent.pixels() == asked.pixels(), "{what}, {why}: another picture");
        }
    }
    // Without land there is nothing that it could be on.
    assert!(!frame_of(&view, None, true, Features::ALL.with(COVER)).cover);
    // Nobody who has it and leaves it off sees it either, and what is taken away leaves nothing behind.
    let mut eng = engine(size.0, size.1, SDR);
    let bare = live(&eng);
    let mut covering = Covering::new(&mut eng, 112, 12, few_patches());
    eng.set_land(Some(&world.corners)).unwrap();
    covering.bring(&mut eng, &view);
    for (what, features) in pictures() {
        eng.render(&frame_of(&view, Some(world), eng.cover(), features)).unwrap();
        innocent.render(&frame_of(&view, Some(world), false, features)).unwrap();
        assert!(eng.pixels() == innocent.pixels(), "{what}: it is off, and shows");
        eng.render(&frame_of(&view, Some(world), eng.cover(), features.with(COVER))).unwrap();
        let differ = eng.pixels().chunks_exact(4).zip(innocent.pixels().chunks_exact(4)).filter(|(a, b)| a != b).count();
        assert!(differ > 20_000, "{what}: it shows in {differ} pixels");
    }
    eng.set_land(None).unwrap();
    eng.set_cover(None).unwrap();
    // (A program that drew without land may be there, and is the engine's own.)
    assert_eq!((live(&eng).live_allocations, live(&eng).live_bytes), (bare.live_allocations, bare.live_bytes));
}

/// Whatever safe code can say to an engine about it: what does not fit is refused before the driver hears of it, and the engine goes on.
#[test]
fn e2e_cover_that_does_not_fit_is_refused() {
    let _gpu = gpu_lock();
    let (size, world) = ((160, 120), World::coarse());
    let view = norway(0, size);
    let [plain, good] = [false, true].map(|cover| frame_of(&view, Some(world), cover, Features::LAND.with(COVER)));
    let invalid = |result: Result<(), GpuError>| matches!(result, Err(GpuError::InvalidArgument(_)));
    let cells = Cells::all(CROPS);
    let mut eng = engine(size.0, size.1, SDR);
    // An engine without it.
    let table = *Choice::new(6, 1).table();
    assert!(!eng.cover() && !eng.takes_cover());
    let sent = calls(|| {
        assert!(invalid(eng.give_cover(0, &cells)) && invalid(eng.tell_cover(&table)));
        for size in [
            CoverSize { places: 0, at_once: 1 },
            CoverSize { places: MOST_PLACES as u32 + 1, at_once: 1 },
            CoverSize { places: u32::MAX, at_once: 1 },
            CoverSize { places: 6, at_once: 0 },
        ] {
            assert!(invalid(eng.set_cover(Some(size))), "{size:?}");
        }
    });
    assert!(sent.is_empty() && !eng.takes_cover(), "{sent:?}");
    eng.set_land(Some(&world.corners)).unwrap();
    // It comes before the land, and goes after it.
    let sent = calls(|| {
        assert!(invalid(eng.set_cover(Some(CoverSize { places: 6, at_once: 2 }))));
        assert_eq!(eng.render(&good).err(), Some(GpuError::FrameMismatch), "an engine without cover");
    });
    assert!(sent.is_empty(), "{sent:?}");
    eng.set_land(None).unwrap();
    eng.set_cover(Some(CoverSize { places: 6, at_once: 2 })).unwrap();
    eng.set_land(Some(&world.corners)).unwrap();
    let sent = calls(|| {
        assert!(invalid(eng.set_cover(None)), "with land there");
        assert!(!eng.cover(), "nobody has said what is where");
        assert_eq!(eng.render(&good).err(), Some(GpuError::FrameMismatch));
        // So many go with a frame, each to a place that there is. One that was given twice counts once.
        assert!(invalid(eng.give_cover(6, &cells)) && invalid(eng.give_cover(u32::MAX, &cells)));
        for place in [0, 5, 0, 5] {
            assert_eq!(eng.give_cover(place, &cells), Ok(()));
        }
        assert!(!eng.takes_cover() && invalid(eng.give_cover(1, &cells)));
        eng.tell_cover(&table).unwrap();
    });
    assert!(sent.is_empty() && eng.cover(), "{sent:?}");
    // The frame says that it is there, and the program does not read it, or the other way round.
    let mut lies = [true, false].map(|cover| frame_of(&view, Some(world), cover, Features::LAND.with(COVER)));
    lies[0].cover = false;
    lies[1].cover = true;
    for (lie, what) in lies.iter().zip(["a program that reads it", "a program that does not"]) {
        let sent = calls(|| assert!(matches!(eng.render(lie), Err(GpuError::InvalidArgument(_))), "{what}"));
        assert!(sent.is_empty(), "{what}: {sent:?}");
    }
    assert_eq!(eng.render(&good).unwrap().upload_bytes, 2 * 66_564);
    assert!(eng.takes_cover());
    eng.render(&plain).unwrap();
}

/// Every call that it consists of fails once: when it comes, and in the first picture with it.
#[test]
fn e2e_cover_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let (size, world) = ((160, 120), World::coarse());
    let features = Features::LAND.with(COVER);
    let mut eng = engine(size.0, size.1, SDR);
    let bare = live(&eng);
    covered(&mut eng, few_patches());
    eng.set_land(Some(&world.corners)).unwrap();
    let (plain, frame) =
        (frame_of(&norway(0, size), Some(world), false, features), frame_of(&norway(0, size), Some(world), true, features));
    eng.render(&frame).unwrap();
    let right = eng.pixels().to_vec();
    drop(eng);
    let some = Some(CoverSize { places: 6, at_once: 6 });
    let failed = fail_each_call("cover", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
        let begin = journal.take();
        let set = eng.set_cover(some);
        let calls = [begin, journal.take()];
        let Some(line) = failing else {
            set.expect("cover");
            return calls;
        };
        let expected = match command(line) {
            "vkGetDeviceProcAddr" => format!("MissingCommand({})", line.split(", ").nth(1).unwrap().trim_end_matches(')')),
            name => format!("Vk {{ call: {name:?}, result: {FAILURE} }}"),
        };
        assert_eq!(format!("{:?}", set.unwrap_err()), expected, "{line}");
        assert_eq!(live(&eng), bare, "{line}: what was made before it is still there");
        assert!(!eng.cover() && !eng.takes_cover(), "{line}");
        // It can be asked for again, and all is as if nothing had happened.
        covered(&mut eng, few_patches());
        eng.set_land(Some(&world.corners)).unwrap();
        eng.render(&frame).unwrap_or_else(|e| panic!("{e} after {line}"));
        assert!(eng.pixels() == &right[..], "another picture after {line}");
        calls
    });
    assert!(failed >= 8, "only {failed} calls were made to fail");

    let failed = fail_each_call("the first picture with cover", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
        covered(&mut eng, few_patches());
        eng.set_land(Some(&world.corners)).unwrap();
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

/// What becomes of the land, whatever call of its fails, is no harm to what covers it: it is in the next picture that there is.
#[test]
fn e2e_cover_comes_through_a_land_that_fails_anywhere() {
    fails_anywhere(Simple::with_cover());
}

#[test]
fn e2e_cover_comes_through_a_window_that_fails_anywhere() {
    fails_in_a_window(Simple::with_cover());
}

#[test]
fn e2e_cover_moves_to_a_surface_of_another_format() {
    moves_to_another_format(Simple::with_cover());
}

/// The number that stands behind these words in what the driver was told.
fn number(told: &str, words: &str) -> u64 {
    let behind = told.split_once(words).unwrap_or_else(|| panic!("no {words} in {told}")).1;
    behind.chars().take_while(char::is_ascii_digit).collect::<String>().parse().expect("a number")
}

/// Which places of the image a frame has written, and out of which bytes of the buffer.
fn copied(lines: &[String]) -> Vec<(u64, Range<u64>)> {
    let copies = lines.iter().filter(|line| command(line) == "vkCmdCopyBufferToImage");
    let regions = copies.flat_map(|line| line.split("VkBufferImageCopy {").skip(1));
    let one = |region| (number(region, "baseArrayLayer: "), number(region, "bufferOffset: "));
    regions.map(one).map(|(to, at)| (to, at..at + 66_564)).collect()
}

/// Each place of the image is in one layout at a time, and one kind of work has it: programs that read, or copies. A copy comes when the
/// programs of the pictures before are done with the place, and its cells are out of all caches before a program reads them. (A driver
/// that draws with the CPU has no use for layouts, and does all in the order in which it is told. So a picture shows nothing of it.)
#[test]
fn e2e_each_place_is_ready_before_it_is_read() {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Has {
        Nobody,
        Copies,
        Programs,
    }
    const PLACES: u32 = 112;
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 320, height: 200 });
    let (size, world) = ((320, 200), World::coarse());
    let new_engines: [fn(u32, u32, OutputMode) -> Engine; 2] = [engine, surface_engine];
    for new_engine in new_engines {
        let journal = journal::record();
        let mut eng = new_engine(size.0, size.1, SDR);
        let mut covering = Covering::new(&mut eng, PLACES, 12, patches(3, 0.004, [TREES, GRASS, CROPS, TREES]));
        eng.set_land(Some(&world.corners)).unwrap();
        let mut brought = Vec::new();
        for step in 0..8 {
            // (Far enough from one to the next to see something new.)
            let view = flight(20 * step, size);
            covering.bring(&mut eng, &view);
            let frame = frame_of(&view, Some(world), eng.cover(), Features::LAND.with(COVER));
            brought.push(eng.render(&frame).unwrap().upload_bytes / 66_564);
        }
        // One command copies sixteen at the most. Both are needed: more than that in the first picture, and some later.
        assert!(brought[0] > 16 && brought[1..].iter().sum::<u64>() > 8, "{brought:?}");

        let lines = journal.take();
        let sheets = format!("viewType: {VK_IMAGE_VIEW_TYPE_2D_ARRAY},");
        let view = lines.iter().find(|line| command(line) == "vkCreateImageView" && line.contains(&sheets)).expect("an image with places");
        let image = format!("VkImage#{},", number(view, "image: VkImage#"));
        let mut places = [(u64::from(VK_IMAGE_LAYOUT_UNDEFINED), Has::Nobody); PLACES as usize];
        let (mut copies, mut passes) = (0, 0);
        for line in &lines {
            match command(line) {
                "vkCmdPipelineBarrier" if line.contains(&image) => {
                    let mut stages = line.split(", ").skip(1).map(|stage| stage.parse::<u32>().expect("a stage"));
                    let [before, after] = [0; 2].map(|_| stages.next().expect("two stages"));
                    for change in line.split("VkImageMemoryBarrier {").skip(1) {
                        assert!(change.contains(&image), "{line}");
                        let [written, used] = ["srcAccessMask: ", "dstAccessMask: "].map(|mask| number(change, mask) as u32);
                        let [old, new] = ["oldLayout: ", "newLayout: "].map(|layout| number(change, layout));
                        let [first, count] = ["baseArrayLayer: ", "layerCount: "].map(|number_of| number(change, number_of) as usize);
                        for place in &mut places[first..first + count] {
                            // (Whoever does not need what was there may say so instead of the layout.)
                            assert!(old == place.0 || old == u64::from(VK_IMAGE_LAYOUT_UNDEFINED), "{place:?}: {line}");
                            let has = if new == u64::from(VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL) {
                                assert!(place.1 != Has::Copies, "{place:?}: {line}");
                                assert_ne!(before & VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, 0, "pictures before may still read: {line}");
                                assert_ne!(after & VK_PIPELINE_STAGE_TRANSFER_BIT, 0, "{line}");
                                assert_ne!(used & VK_ACCESS_TRANSFER_WRITE_BIT, 0, "{line}");
                                Has::Copies
                            } else {
                                assert_eq!((old, place.1), (place.0, Has::Copies), "what was copied is lost: {line}");
                                assert_ne!(before & VK_PIPELINE_STAGE_TRANSFER_BIT, 0, "nobody waits for the copies: {line}");
                                assert_ne!(written & VK_ACCESS_TRANSFER_WRITE_BIT, 0, "what they wrote may be in a cache: {line}");
                                assert_ne!(after & VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, 0, "programs do not wait: {line}");
                                assert_ne!(used & VK_ACCESS_SHADER_READ_BIT, 0, "{line}");
                                Has::Programs
                            };
                            *place = (new, has);
                        }
                    }
                }
                "vkCmdCopyBufferToImage" if line.contains(&image) => {
                    let named = number(line, &format!("{image} "));
                    for (place, _) in copied(std::slice::from_ref(line)) {
                        assert_eq!(places[place as usize], (named, Has::Copies), "place {place}: {line}");
                        copies += 1;
                    }
                }
                // Programs may read every place, also one with nothing in it: the table alone says which they do.
                "vkCmdBeginRenderPass" => {
                    let ready = (u64::from(VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL), Has::Programs);
                    assert!(places.iter().all(|place| *place == ready), "picture {passes}: {places:?}");
                    passes += 1;
                }
                _ => {}
            }
        }
        assert_eq!((copies, passes), (brought.iter().sum::<u64>(), 8));
    }
}

/// In a window pictures are on their way while the next one is made. Whatever becomes of that one, each tile goes to the GPU once, out
/// of bytes that no picture on its way copies from, and what a program is told stays as it is until the pictures that read it are done.
#[test]
fn e2e_nobody_writes_what_a_picture_on_its_way_reads() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let (size, world) = ((160, 120), World::coarse());
    let features = Features::LAND.with(COVER);
    let says = |command, result, done| Some(Answer { command, after: 0, times: 1, result, done });
    // What happens to a picture, what becomes of it, and whether its commands were handed over.
    let fates = [
        ("nothing", None, Ok(1), true),
        ("the one two before is not done", says("vkWaitForFences", VK_TIMEOUT, false), Err(GpuError::Timeout), false),
        ("no image is free", says("vkAcquireNextImageKHR", VK_NOT_READY, false), Err(GpuError::Timeout), false),
        ("the window has changed", says("vkAcquireNextImageKHR", VK_ERROR_OUT_OF_DATE_KHR, false), Ok(0), false),
        ("the window has changed since", says("vkQueuePresentKHR", VK_ERROR_OUT_OF_DATE_KHR, true), Ok(0), true),
    ];
    let ground = || patches(0x7000, 0.02, [TREES, GRASS, CROPS, TREES]);
    const PLACES: u32 = 20;
    let view = |n: u32| above(58.0 + 0.7 * f64::from(n), 8.0 + 2.0 * f64::from(n), 90_000.0, -1.2, size);
    for (what, fate, becomes, handed_over) in fates {
        let mut eng = surface_engine(size.0, size.1, SDR);
        eng.set_cover(Some(CoverSize { places: PLACES, at_once: 3 })).unwrap();
        eng.set_land(Some(&world.corners)).unwrap();
        let mut covering = Covering::over(ground(), PLACES, 7);
        let (mut before, mut brought, mut asked): (Vec<Vec<Range<u64>>>, usize, usize) = (Vec::new(), 0, 0);
        for n in 0..14 {
            // Every picture sees something new, and places are used again.
            covering.choice.look(&view(n));
            let missing: Vec<_> = covering.choice.missing().collect();
            for tile in missing {
                if eng.takes_cover() {
                    covering.put(&mut eng, tile);
                    asked += 1;
                }
            }
            covering.tell(&mut eng);
            let mut fate = fate.filter(|_| n == 5);
            let lines = loop {
                let journal = journal::record();
                let drawn = {
                    let _answers = fate.map(|fate| answer(&[fate]));
                    let mut frame = Frame::new();
                    fill(&mut frame, &view(n), Some(world), eng.cover(), features);
                    eng.render(&frame).map(|stats| stats.presents)
                };
                let lines = journal.take();
                assert_eq!(drawn, if fate.is_some() { becomes } else { Ok(1) }, "{what}: picture {n}");
                if fate.is_none() || handed_over {
                    break lines;
                }
                assert!(copied(&lines).is_empty(), "{what}: picture {n}");
                fate = None;
            };
            let copies = copied(&lines);
            brought += copies.len();
            for (_, from) in &copies {
                let apart = |other: &Range<u64>| from.end <= other.start || other.end <= from.start;
                assert!(before.iter().rev().take(FRAMES_IN_FLIGHT).flatten().all(apart), "{what}: written while it may be copied");
            }
            before.push(copies.into_iter().map(|(_, from)| from).collect());
        }
        assert_eq!(brought, asked, "{what}: each once");
        assert!(brought > PLACES as usize + 5, "{what}: only {brought} tiles, and hardly a place was used again");
        // In the end it is what an engine shows that has never done anything else.
        let shown = shown_as(&mut eng, |eng| frame_of(&view(13), Some(world), eng.cover(), features));
        let mut right = engine(size.0, size.1, SDR);
        right.set_cover(Some(CoverSize { places: PLACES, at_once: PLACES })).unwrap();
        right.set_land(Some(&world.corners)).unwrap();
        let there: Vec<_> = covering.choice.seen().to_vec();
        let mut anew = Covering::over(ground(), PLACES, 7);
        anew.choice.look(&view(13));
        for tile in there.into_iter().filter(|tile| covering.is_there(*tile)) {
            anew.put(&mut right, tile);
        }
        anew.tell(&mut right);
        right.render(&frame_of(&view(13), Some(world), right.cover(), features)).unwrap();
        assert!(shown == decode_rgb8(right.pixel_layout(), right.pixels()), "{what}: another picture");
    }
}

/// While the GPU is busy for too long it stays, with all that a frame in flight reads or copies.
#[test]
fn e2e_cover_stays_until_the_gpu_is_done_with_it() {
    let _gpu = gpu_lock();
    let (size, world) = ((160, 120), World::coarse());
    let mut eng = engine(size.0, size.1, SDR);
    covered(&mut eng, few_patches());
    eng.set_land(Some(&world.corners)).unwrap();
    let frame = frame_of(&norway(0, size), Some(world), true, Features::LAND.with(COVER));
    {
        // The frame is handed over, and nobody hears that it is done.
        let _answers = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 3, result: VK_TIMEOUT, done: false }]);
        eng.set_frame_timeout(Duration::from_millis(5));
        assert_eq!(eng.render(&frame).err(), Some(GpuError::Timeout));
        assert!(!eng.takes_cover(), "the bytes are being copied");
        assert!(eng.give_cover(0, &Cells::all(CROPS)).is_err());
        // The table may be told: it goes to the copy of a frame when that is over.
        eng.tell_cover(&Table::clone(Choice::new(6, 1).table())).unwrap();
        let before = live(&eng);
        assert_eq!(eng.set_land(None), Err(GpuError::Timeout));
        assert_eq!(live(&eng).live_allocations, before.live_allocations);
    }
    eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    // The tiles are there now, and are not brought a second time.
    assert_eq!(eng.render(&frame).map(|stats| stats.upload_bytes), Ok(0));
    assert!(eng.takes_cover());
}
