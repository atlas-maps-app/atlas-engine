//! Land out of one file on the GPU: corners of its blocks come and go while pictures are drawn. The
//! pictures are those of land that is there as a whole, what is missing leaves nothing open, and nobody
//! writes to where the GPU may still read. (Which tiles are drawn while others are missing is what the tests of
//! `atlas_land` are about.)
#![forbid(unsafe_code)]

use atlas_engine::surface::Turn;
use atlas_engine::vulkan_trace::answers::{Answer, answer, hold};
use atlas_engine::vulkan_trace::order;
use atlas_engine::{DEFAULT_FRAME_TIMEOUT, Engine, FRAMES_IN_FLIGHT, GpuError, Scene, Settings, build_frame_of_blocks, build_frame_with};
use atlas_frame::{Features, Frame, Layer, Line, OutputMode, TileDraw, View};
use atlas_geo::mosaic::{Builder, Cover, Size};
use atlas_geo::strokes;
use atlas_land::Corners;
use atlas_land::blocks::{Blocks, Job, Limits, Tools};
use atlas_land::lines;
use atlas_land::size::SLOT;
use atlas_math::f16_to_f32;
use atlas_measure::{AllocScope, FrameStats, heap_tracking_active};
use atlas_vk::VK_TIMEOUT;
use e2e::land::{World, anywhere, land_in};
use e2e::life::{SDR, above, calls, frame_of, live, norway};
use e2e::lines::{LINES, RIVERS_AND_BORDERS};
use e2e::{Rng, engine, gpu_lock, surface_engine};
use std::time::Duration;

/// What an application does with such a file.
struct Reader<'a> {
    file: &'a [u8],
    blocks: Blocks,
    tools: Tools,
    out: Vec<Job>,
}

impl<'a> Reader<'a> {
    fn new(file: &'a [u8], blocks: u32) -> (Self, Corners) {
        let layers = atlas_gate::world(&file[..file.len().min(4096)]).expect("a head").layers;
        let limits = Limits { blocks, words: 1 << 20, orders: 4, memory: 64 << 20 };
        let (blocks, corners) = Blocks::new(&layers, &limits).expect("it can be drawn");
        let tools = blocks.tools(1 << 20).expect("room");
        (Self { file, blocks, tools, out: Vec::with_capacity(4) }, corners)
    }

    /// The picture of what is there. After it what is missing in it is on its way.
    fn frame(&mut self, frame: &mut Frame, view: &View, settings: &Settings) {
        build_frame_of_blocks(frame, view, Turn::None, &Scene::default(), &mut self.blocks, settings).expect("a frame");
        while let Some(job) = self.blocks.to_read() {
            self.out.push(job);
        }
    }

    /// One block has been read.
    fn read(&mut self, i: usize) {
        let mut job = self.out.swap_remove(i);
        let range = job.range();
        job.bytes().copy_from_slice(&self.file[range.start as usize..range.end as usize]);
        job.make(&mut self.tools).expect("a block");
        self.blocks.arrived(job);
    }

    /// Hands what has been read to the engine. How many bytes it took.
    fn put(&mut self, eng: &mut Engine) -> u64 {
        let mut bytes = 0;
        let put = self.blocks.put(|slot, words| {
            let is_there = eng.put_corners(slot, words)?;
            bytes += if is_there { 4 * words.len() as u64 } else { 0 };
            Ok::<_, GpuError>(is_there)
        });
        put.expect("room for a block");
        bytes
    }

    /// Draws until nothing is missing.
    fn finish(&mut self, eng: &mut Engine, view: &View, features: Features) -> (Frame, FrameStats) {
        let mut frame = Frame::new();
        loop {
            self.frame(&mut frame, view, &Settings { features, tier: 1, output: eng.output() });
            let stats = eng.render(&frame).expect("a picture");
            if self.out.is_empty() && self.blocks.counts().on_their_way == 0 {
                return (frame, stats);
            }
            while !self.out.is_empty() {
                self.read(0);
            }
            self.put(eng);
        }
    }
}

fn views(size: (u32, u32)) -> [View; 6] {
    [
        above(20.0, 10.0, 15_000_000.0, -1.57, size),
        norway(0, size),
        // Baffin Island, Ghana, and the South Pole.
        above(63.0, -74.0, 700_000.0, -0.8, size),
        above(4.0, 0.0, 400_000.0, -0.8, size),
        above(-86.0, 60.0, 5_000.0, -0.5, size),
        // The middle of the Pacific, and no land in sight.
        above(-48.0, -125.0, 100_000.0, -0.5, size),
    ]
}

/// Everything that ships, out of one file: the same pixels, for the same work. What was copied for a picture is in its
/// numbers to the byte, and what the slots take is there once.
#[test]
fn e2e_land_out_of_one_file_is_the_same_picture() {
    let _gpu = gpu_lock();
    let size = (640, 360);
    let world = World::with_lines();
    let file = world.in_one_file(16 << 10);
    let [mut right, mut eng] = [(); 2].map(|()| engine(size.0, size.1, SDR));
    let plain = live(&eng);
    right.set_land(Some(&world.corners)).unwrap();
    let (mut reader, corners) = Reader::new(&file, 48);
    eng.set_land(Some(&corners)).unwrap();
    let words = |corners: &Corners| 4 * (corners.words().len() + corners.slots() * Corners::SLOT_WORDS) as u64;
    assert_eq!((corners.slots(), Corners::SLOT_WORDS), (48, 32 << 10));
    // (Drivers may round up.)
    let more = live(&eng).live_bytes - plain.live_bytes;
    let expected = live(&right).live_bytes - plain.live_bytes - words(&world.corners) + words(&corners);
    assert!(more.abs_diff(expected) < 64 << 10, "{more} bytes and not {expected}");
    let settled = live(&eng);
    // What a block leaves in its slot has nothing to do with the next one there: these are corners in the middle of a
    // tile, that go on with a line.
    let others = vec![lines::word(1, [2048, 2048]); SLOT];
    (0..48).for_each(|slot| assert_eq!(eng.put_corners(slot, &others), Ok(true)));
    let (mut all, mut copied) = (0, 48 * 4 * SLOT as u64);
    for view in views(size) {
        let expected = right.render(&frame_of(&view, Some(world), LINES)).unwrap();
        let mut frame = Frame::new();
        let stats = loop {
            reader.frame(&mut frame, &view, &Settings { features: LINES, tier: 1, output: SDR });
            let stats = eng.render(&frame).unwrap();
            assert_eq!(stats.upload_bytes, copied);
            (all, copied) = (all + copied, 0);
            if reader.out.is_empty() {
                break stats;
            }
            while !reader.out.is_empty() {
                reader.read(0);
            }
            copied = reader.put(&mut eng);
            assert!(copied > 0, "offscreen no picture is in flight");
        };
        assert!(eng.pixels() == right.pixels(), "another picture: {view:?}");
        let work = |stats: &FrameStats| {
            (stats.draw_calls, stats.vertices, stats.passes, stats.shaded_pixels, stats.push_constant_bytes, stats.pipeline_binds)
        };
        assert_eq!(work(&stats), work(&expected), "{view:?}");
    }
    // What has been read is not read again.
    let read = all - 48 * 4 * SLOT as u64;
    assert!((500_000..8_000_000).contains(&read), "{read} bytes");
    assert_eq!(live(&eng).live_bytes, settled.live_bytes);
}

/// In motion one program draws all that there are blocks of, whether one of them is there and in sight or not: the same
/// one as for land that is there as a whole, and it makes the same picture. If there is no ice in the file, none may come.
#[test]
fn e2e_in_motion_one_program_draws_whatever_blocks_come() {
    let _gpu = gpu_lock();
    let (size, mut frame) = ((160, 100), Frame::new());
    let [mut right, mut eng] = [(); 2].map(|()| engine(size.0, size.1, SDR));
    let all = LINES.with(Features::LAKES).with(Features::ICE);
    let settings = Settings { features: all, tier: 0, output: SDR };
    // (The last one looks straight down in the middle of the Pacific, and there is nothing at all.)
    let views = views(size).into_iter().chain([above(-48.0, -125.0, 300_000.0, -1.57, size)]);
    for (world, parts) in [(World::shipped(), 1), (World::everything(), 3), (World::with_lines(), 5)] {
        let file = world.in_one_file(16 << 10);
        // (Of all five parts Norway takes 49 blocks, and Baffin Island 52.)
        let (mut reader, corners) = Reader::new(&file, 64);
        eng.set_land(Some(&corners)).unwrap();
        right.set_land(Some(&world.corners)).unwrap();
        let features = [Features::LAND, Features::LAKES, Features::ICE, Features::RIVERS, Features::BORDERS];
        let there = features.map(|part| reader.blocks.less_what_is_missing(all).contains(part));
        assert_eq!(there.iter().filter(|part| **part).count(), parts, "{there:?}");
        for view in views.clone() {
            let whole = Scene { land: Some(&world.land), in_motion: true, ..Scene::default() };
            build_frame_with(&mut frame, &view, &whole, &settings).expect("a frame");
            let (program, work) = (frame.packets()[0].key, right.render(&frame).expect("a picture").draw_calls);
            // Before anything has come, and after.
            let (mut same, mut drawn) = (false, 0);
            for _ in 0..2 {
                let scene = Scene { in_motion: true, ..Scene::default() };
                build_frame_of_blocks(&mut frame, &view, Turn::None, &scene, &mut reader.blocks, &settings).expect("a frame");
                assert!(frame.packets()[0].key == program, "{parts} parts, {view:?}");
                drawn = eng.render(&frame).expect("a picture").draw_calls;
                same = eng.pixels() == right.pixels();
                reader.finish(&mut eng, &view, all);
                // (Else something is drawn coarser, as it should be, and this is not the same picture.)
                assert_eq!(reader.blocks.counts().without_room, 0, "{parts} parts, {view:?}");
            }
            assert!(same && drawn == work, "another picture with {drawn} draws, and not {work}: {parts} parts, {view:?}");
        }
    }
}

/// The last line of a block ends where it ends, and not where the one goes on that was in its slot before. (How far a
/// line goes on beyond an edge of it is looked up in its next corners.)
#[test]
fn e2e_the_last_line_of_a_block_does_not_go_on() {
    let _gpu = gpu_lock();
    let size = (640, 360);
    // In every tile there is one line, that ends on its way to the middle.
    let levels = 7;
    let pieces = 6 * (4usize.pow(levels.into()) - 1) / 3;
    let mut all = strokes::Builder::new(levels, strokes::Size { pieces, strokes: pieces, corners: 2 * pieces }).unwrap();
    while let Some(tile) = all.tile() {
        all.stroke_of(&[[600, 600], [1500, 1500]], 0).unwrap();
        all.end_piece(tile.level + 1 < levels).unwrap();
    }
    let world = World::with(World::without_sea(levels).mosaic, None, None, Some(all.finish().unwrap()), None);
    // There are few tiles in a block, and most of the slots hold the last line of one that is in the picture.
    let file = world.in_one_file(100);
    let [mut right, mut eng] = [(); 2].map(|()| engine(size.0, size.1, SDR));
    right.set_land(Some(&world.corners)).unwrap();
    let (mut reader, corners) = Reader::new(&file, 200);
    eng.set_land(Some(&corners)).unwrap();
    let others = vec![lines::word(1, [2048, 2048]); SLOT];
    (0..200).for_each(|slot| assert_eq!(eng.put_corners(slot, &others), Ok(true)));
    let (features, mut lines) = (Features::LAND.with(Features::RIVERS), 0);
    for [lat, lon] in [[20.0, 10.0], [50.0, 100.0], [-30.0, -60.0]] {
        // (On such a screen a line is nine pixels wide.)
        let view = View { density: 3.0, ..above(lat, lon, 300_000.0, -1.2, size) };
        let (frame, _) = reader.finish(&mut eng, &view, features);
        let whole = frame_of(&view, Some(&world), features);
        right.render(&whole).unwrap();
        lines += frame.lines_of(Line::Rivers).len();
        assert!(eng.pixels() == right.pixels(), "another picture: {view:?}");
    }
    assert!(lines > 8, "{lines} lines");
}

/// Land everywhere, with an outline along the border of every tile, so that it takes a block to know it.
fn nothing_but_land(levels: u8) -> World {
    const BORDER: [[u16; 2]; 5] = [[0, 0], [4096, 0], [4096, 4096], [0, 4096], [0, 0]];
    let pieces = 6 * (4usize.pow(levels.into()) - 1) / 3;
    let mut all = Builder::new(levels, Size { pieces, chains: pieces, corners: 5 * pieces }).unwrap();
    while let Some(tile) = all.tile() {
        all.chain_of(&BORDER).unwrap();
        all.end_piece(Cover::Part { corner: false }, tile.level + 1 < levels).unwrap();
    }
    World::new(all.finish().unwrap())
}

/// Nothing but land, of which some is always missing, is on its way or cannot be read at all: between the tiles that are
/// drawn in place of others and those beside them nothing is open. (See `e2e_a_world_without_sea_shows_none`.)
#[test]
fn e2e_nothing_is_open_while_land_is_missing() {
    let _gpu = gpu_lock();
    let (w, h) = (320, 240);
    let world = nothing_but_land(6);
    let file = world.in_one_file(200);
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let mut rng = Rng(0x51_0e_b1_0c);
    let settings = Settings { features: Features::LAND, tier: 0, output: OutputMode::LinearHdr };
    let (mut judged, mut left_out, mut pictures, mut behind) = (0, 0, 0, 0);
    for round in 0..12 {
        let (mut reader, corners) = Reader::new(&file, 200);
        eng.set_land(Some(&corners)).unwrap();
        // The first picture waits for what is in it, as the program's does. From then on the six faces are there with their
        // quarters. (From far away a face cannot be drawn as a whole, and without its quarters there would be nothing.)
        reader.finish(&mut eng, &norway(0, (w, h)), Features::LAND);
        for n in 0..6 {
            let view = anywhere(&mut rng, 6 * round + n, (w, h));
            for _ in 0..8 {
                let mut frame = Frame::new();
                reader.frame(&mut frame, &view, &settings);
                pictures += 1;
                behind += u32::from(!reader.out.is_empty());
                eng.render(&frame).unwrap();
                for (i, p) in eng.pixels().chunks_exact(8).enumerate() {
                    let pixel = [0, 2, 4, 6].map(|i| f16_to_f32(u16::from_le_bytes([p[i], p[i + 1]])));
                    let Some(land) = land_in(pixel) else { continue };
                    let (x, y) = (i as u32 % w, i as u32 / w);
                    let whole = (land - 1.0).abs() < 0.02;
                    let middle = (w / 4..3 * w / 4).contains(&x) && (h / 4..3 * h / 4).contains(&y);
                    assert!(whole || (!middle && land > 0.7), "round {round}, view {n}, {view:?}: pixel {x}, {y}: {land} of it is land");
                    (judged, left_out) = (judged + 1, left_out + u32::from(!whole));
                }
                if reader.out.is_empty() {
                    break;
                }
                // Some of them come, and one of twenty cannot be had.
                for _ in 0..1 + rng.next_u64() as usize % reader.out.len() {
                    let i = rng.next_u64() as usize % reader.out.len();
                    if rng.unit() < 0.05 {
                        let mut job = reader.out.swap_remove(i);
                        job.refuse();
                        reader.blocks.arrived(job);
                    } else {
                        reader.read(i);
                    }
                }
                reader.put(&mut eng);
            }
        }
    }
    println!("{judged} pixels in {pictures} pictures, {left_out} of them open; in {behind} something was missing");
    assert!(judged > 5_000_000 && behind > 100, "{judged} pixels, {behind} of {pictures} pictures");
    assert!(left_out <= 4, "{left_out} of {judged} pixels are open");
}

/// Corners for a slot that is not there, or more than there is room for, are refused, and so is a picture that names
/// some that nobody has copied, or that are in two slots. What is there stays as it is.
#[test]
fn e2e_corners_that_do_not_fit_are_refused() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let world = World::shipped();
    let file = world.in_one_file(16 << 10);
    let (mut reader, corners) = Reader::new(&file, 24);
    let mut eng = engine(size.0, size.1, SDR);
    let refused = |answer: Result<bool, GpuError>| assert!(matches!(answer, Err(GpuError::InvalidArgument(_))), "{answer:?}");
    refused(eng.put_corners(0, &[1, 2]));
    eng.set_land(Some(&world.corners)).unwrap();
    // This one has no slots.
    refused(eng.put_corners(0, &[1, 2]));
    eng.set_land(Some(&corners)).unwrap();
    let (good, _) = reader.finish(&mut eng, &norway(0, size), Features::LAND);
    let right = eng.pixels().to_vec();
    let settled = eng.gpu_stats();
    refused(eng.put_corners(24, &[1, 2]));
    refused(eng.put_corners(u32::MAX, &[1, 2]));
    refused(eng.put_corners(0, &vec![0; Corners::SLOT_WORDS]));

    let fixed = corners.words().len() as u32;
    let slot_of = |first: u32| (first - fixed) / Corners::SLOT_WORDS as u32;
    let used: Vec<u32> = good.tiles().iter().map(|tile| tile.first).filter(|first| *first >= fixed).map(slot_of).collect();
    let free = (0..24).find(|slot| !used.contains(slot)).expect("room for one more");
    let begin = |slot: u32| fixed + slot * Corners::SLOT_WORDS as u32;
    let with = |first: u32, count: u32| {
        let mut frame = Frame::new();
        (frame.target, frame.land) = (good.target, good.land);
        good.tiles().iter().for_each(|tile| frame.push_tile(*tile).unwrap());
        frame.push_tile(TileDraw { first, count, ..good.tiles()[0] }).unwrap();
        good.packets().iter().for_each(|packet| frame.push(*packet).unwrap());
        frame
    };
    assert_eq!(eng.put_corners(free, &[0; 100]), Ok(true));
    eng.render(&with(begin(free) + 10, 90)).expect("all that is there");
    for (what, frame) in [
        ("one more than there is", with(begin(free) + 10, 91)),
        ("behind the last", with(begin(free) + 100, 2)),
        ("into the next slot", with(begin(free) + 99, Corners::SLOT_WORDS as u32)),
        ("from what is always there on into a slot", with(fixed - 2, 4)),
        ("behind all slots", with(begin(24), 2)),
        ("at the end of all numbers", with(u32::MAX, 2)),
    ] {
        let sent = calls(|| assert!(matches!(eng.render(&frame), Err(GpuError::InvalidArgument(_))), "{what}"));
        assert_eq!(sent, [], "{what}: it reached the driver");
    }
    // Fewer than before: what was behind them is no longer there.
    assert_eq!(eng.put_corners(free, &[0; 50]), Ok(true));
    assert!(matches!(eng.render(&with(begin(free) + 10, 90)), Err(GpuError::InvalidArgument(_))));
    // The most there is room for.
    assert_eq!(eng.put_corners(free, &vec![0; SLOT]), Ok(true));
    eng.render(&with(begin(free), SLOT as u32)).unwrap();
    eng.render(&good).unwrap();
    assert!(eng.pixels() == right, "another picture after all that");
    assert_eq!(eng.gpu_stats(), settled);
    // The same corners once more, for land that is new to the engine: nothing is in its slots.
    eng.set_land(Some(&corners)).unwrap();
    assert!(matches!(eng.render(&good), Err(GpuError::InvalidArgument(_))));
}

/// On a surface pictures are in flight. Corners that one of them is drawn with stay until it is done: until then the
/// others have to wait, and are asked for again. For that the engine waits as long as it would for its next
/// picture, and no longer than it is allowed to.
#[test]
fn e2e_nobody_writes_where_a_picture_in_flight_reads() {
    /// The nanoseconds that the driver is told to take longer for a wait.
    const HELD: u64 = 1_000_000_000;
    let _gpu = gpu_lock();
    let world = World::shipped();
    let file = world.in_one_file(16 << 10);
    // (Such a surface has the size it likes.)
    let mut eng = surface_engine(640, 360, SDR);
    let size = eng.size();
    let (mut reader, corners) = Reader::new(&file, 24);
    eng.set_land(Some(&corners)).unwrap();
    let (good, _) = reader.finish(&mut eng, &norway(0, size), Features::LAND);
    let plain = frame_of(&norway(0, size), None, Features::LAND);
    let fixed = corners.words().len();
    let slot =
        good.tiles().iter().find_map(|tile| (tile.first as usize).checked_sub(fixed)).expect("a tile of a block") / Corners::SLOT_WORDS;
    let slot = slot as u32;
    for _ in 0..FRAMES_IN_FLIGHT {
        eng.render(&good).unwrap();
    }
    // Again and again, for as long as pictures with them come.
    for _ in 0..3 {
        assert_eq!(eng.put_corners(slot, &[7; 100]), Ok(false));
        assert_eq!(eng.render(&good).unwrap().upload_bytes, 0);
    }
    eng.render(&plain).unwrap();
    order::take_words_written();
    // The last picture with them is the one before the last: it is done when the next one can begin.
    let sent = calls(|| assert_eq!(eng.put_corners(slot, &[7; 100]), Ok(true)));
    assert!(sent.iter().all(|(name, _)| ["vkWaitForFences", "vkResetFences", "vkGetQueryPoolResults"].contains(name)), "{sent:?}");
    // Whether it is done was asked before anything was written: the watch hears of every word, and knows the pictures
    // in flight and what they read (`e2e_nobody_writes_what_a_frame_in_flight_reads`).
    assert_eq!(order::take_words_written(), 101);
    assert_eq!(order::take_violations(), [""; 0]);
    assert!(matches!(eng.render(&good), Err(GpuError::InvalidArgument(_))), "they are gone");
    assert_eq!(eng.render(&plain).unwrap().upload_bytes, 400);

    // Whoever has waited for all pictures may put corners anywhere, whichever of them was the last.
    let as_many_as_ever = vec![0; SLOT];
    for pictures in 1..=2 * FRAMES_IN_FLIGHT {
        assert_eq!(eng.put_corners(slot, &as_many_as_ever), Ok(true));
        (0..pictures).for_each(|_| _ = eng.render(&good).unwrap());
        eng.wait_for_frames().unwrap();
        assert_eq!(eng.put_corners(slot, &[7; 100]), Ok(true), "after {pictures} pictures");
        assert_eq!(calls(|| eng.wait_for_frames().unwrap()), [], "there was nothing to wait for");
    }

    // How long that took is in the numbers of the next picture, and of no other. (The driver is told to take a second for
    // it, however fast it is. No picture waits that long by itself: not each of ten, whatever else the machine does.)
    for all in [false, true] {
        (0..FRAMES_IN_FLIGHT).for_each(|_| _ = eng.render(&plain).unwrap());
        {
            let _slow = hold("vkWaitForFences", Duration::from_nanos(HELD));
            if all { eng.wait_for_frames().unwrap() } else { assert_eq!(eng.put_corners(slot, &[7; 100]), Ok(true)) }
        }
        let waited = eng.render(&plain).unwrap().gpu_wait_ns;
        let waits = if all { FRAMES_IN_FLIGHT as u64 } else { 1 };
        assert!(waited >= waits * HELD, "{waited} ns for {waits} waits");
        assert!((0..10).any(|_| eng.render(&plain).unwrap().gpu_wait_ns < HELD), "counted twice");
    }

    // Nobody hears that a picture is done: then nothing is copied, and the engine goes on.
    for _ in 0..FRAMES_IN_FLIGHT {
        eng.render(&plain).unwrap();
    }
    {
        let _answers = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 1, result: VK_TIMEOUT, done: false }]);
        eng.set_frame_timeout(Duration::from_millis(5));
        assert_eq!(eng.put_corners(slot, &[7; 300]), Err(GpuError::Timeout));
    }
    eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    assert_eq!(eng.render(&plain).unwrap().upload_bytes, 0);
    assert_eq!(eng.put_corners(slot, &[7; 300]), Ok(true));
    assert_eq!(eng.render(&plain).unwrap().upload_bytes, 1200);
}

/// A flight in a window: blocks are read, copied and drawn, and once it has begun nothing takes memory, on either side.
/// In the end the picture is the right one, also in another size, for which nothing is read again.
#[test]
fn e2e_a_flight_out_of_one_file_takes_no_memory() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let world = World::with_lines();
    let file = world.in_one_file(16 << 10);
    // (Such a surface has the size it likes.)
    let mut eng = surface_engine(640, 360, SDR);
    let size = eng.size();
    let (mut reader, corners) = Reader::new(&file, 64);
    eng.set_land(Some(&corners)).unwrap();
    let settings = Settings { features: LINES, tier: 1, output: SDR };
    // All programs that it takes, and tools that have seen what comes. (While blocks are missing there may be no rivers in
    // a picture, or no borders. The globe is drawn by another program then.)
    for step in 0..40 {
        reader.finish(&mut eng, &norway(3 * step, size), LINES);
    }
    let (all, _) = reader.finish(&mut eng, &norway(0, size), LINES);
    // (Roads are lines, too, and there are none in this file.)
    assert!(RIVERS_AND_BORDERS.iter().all(|line| !all.lines_of(*line).is_empty()));
    for features in [LINES.without(Features::RIVERS), LINES.without(Features::BORDERS), Features::LAND] {
        reader.finish(&mut eng, &norway(0, size), features);
    }
    let (mut frame, mut copied, mut waited) = (Frame::new(), 0, 0);
    let settled = live(&eng);
    for step in (0..120).rev() {
        let scope = AllocScope::begin();
        reader.frame(&mut frame, &norway(step, size), &settings);
        let stats = eng.render(&frame).unwrap();
        assert_eq!((stats.heap_allocs, stats.upload_bytes, stats.pipelines_created), (0, copied, 0), "picture {step}");
        while !reader.out.is_empty() {
            reader.read(0);
        }
        copied = reader.put(&mut eng);
        assert_eq!(scope.allocs(), 0, "picture {step} took memory");
        waited += reader.blocks.counts().on_their_way;
    }
    assert_eq!(live(&eng), settled);
    println!("{waited} waited for a picture");
    let (last, _) = reader.finish(&mut eng, &norway(0, size), LINES);
    let mut right = engine(size.0, size.1, SDR);
    right.set_land(Some(&world.corners)).unwrap();
    right.render(&frame_of(&norway(0, size), Some(world), LINES)).unwrap();
    assert!(eng.capture_next_frame());
    eng.render(&last).unwrap();
    assert!(e2e::decode_rgb8(eng.pixel_layout(), eng.pixels()) == e2e::decode_rgb8(right.pixel_layout(), right.pixels()));
}

/// Without a part of what is on the ground, or without any land in the picture, a frame of blocks is the same as one of
/// land that is there as a whole.
#[test]
fn e2e_blocks_that_are_off_are_not_there() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let world = World::with_lines();
    let file = world.in_one_file(16 << 10);
    let (mut reader, corners) = Reader::new(&file, 48);
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&corners)).unwrap();
    let mut right = Frame::new();
    for view in views(size) {
        for off in [Features::NONE, Features::LAND, Features::ICE, Features::LAKES, Features::RIVERS, Features::BORDERS] {
            let features = LINES.without(off);
            let (frame, _) = reader.finish(&mut eng, &view, features);
            build_frame_with(
                &mut right,
                &view,
                &Scene { land: Some(&world.land), ..Scene::default() },
                &Settings { features, tier: 1, output: SDR },
            )
            .unwrap();
            let packets = |frame: &Frame| frame.packets().iter().map(|packet| packet.key).collect::<Vec<_>>();
            assert_eq!(packets(&frame), packets(&right), "{off:?} is off");
            let tiles = |frame: &Frame| {
                let areas = Layer::ALL.map(|layer| frame.tiles_of(layer).iter().map(|tile| tile.push).collect::<Vec<_>>());
                (areas, Line::ALL.map(|line| frame.lines_of(line).iter().map(|tile| tile.push).collect::<Vec<_>>()))
            };
            assert_eq!(tiles(&frame), tiles(&right), "{off:?} is off");
        }
    }
}
