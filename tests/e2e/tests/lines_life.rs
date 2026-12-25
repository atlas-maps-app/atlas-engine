//! What rivers and borders cost an engine, that nothing of them is there without them, and that they
//! come through whatever happens to an engine. (Where they show is what `lines.rs` is about, and
//! `land_life.rs` has the same for what they are on.)
#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::journal;
use atlas_engine::{Engine, GpuError, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, Layer, Line, TileDraw, View};
use atlas_geo::mosaic::{Builder, Cover, Size};
use atlas_measure::{AllocScope, heap_tracking_active};
use atlas_vk::*;
use e2e::failing::command;
use e2e::land::{World, anywhere};
use e2e::life::{
    SDR, Simple, above, calls, fails_anywhere, fails_in_a_window, frame_of, list_of, live, moves_to_another_format, norway, viewport,
};
use e2e::lines::{LINES, RIVERS_AND_BORDERS};
use e2e::{Rng, engine, gpu_lock};

const WITHOUT_LINES: Features = Features::ALL.with(Features::LAND).with(Features::LAKES).with(Features::ICE);
const WITH_ALL: Features = WITHOUT_LINES.with(LINES);
/// Which setting of the globe's program says that there are roads.
const ROADS: usize = 20;

/// Rivers and borders, and lakes; no ice in sight.
fn ghana(size: (u32, u32)) -> View {
    above(4.0, 0.0, 400_000.0, -0.8, size)
}

/// Rivers on land that has no borders.
fn iceland(size: (u32, u32)) -> View {
    above(63.0, -20.0, 100_000.0, -0.6, size)
}

/// Borders where no river is, in the west of the Sahara.
fn sahara(size: (u32, u32)) -> View {
    above(23.0, -8.0, 40_000.0, -0.9, size)
}

/// Land, and no line anywhere on it.
fn hawaii(size: (u32, u32)) -> View {
    above(18.5, -156.5, 50_000.0, -0.6, size)
}

/// Nothing but ice up to the horizon.
fn south_pole(size: (u32, u32)) -> View {
    above(-86.0, 60.0, 5_000.0, -0.5, size)
}

/// Nothing on the ground at all, in the south of the Pacific, as far from any land as one can get.
fn open_sea(size: (u32, u32)) -> View {
    above(-48.9, -123.4, 50_000.0, -1.2, size)
}

/// Such views, and whether there are rivers in them, and borders.
fn views(size: (u32, u32)) -> [(&'static str, View, [bool; 2]); 6] {
    [
        ("Norway", norway(0, size), [true, true]),
        ("Ghana", ghana(size), [true, true]),
        ("Iceland", iceland(size), [true, false]),
        ("the Sahara", sahara(size), [false, true]),
        ("Hawaii", hawaii(size), [false, false]),
        ("the South Pole", south_pole(size), [false, false]),
    ]
}

/// Memory, objects, commands and bytes of rivers and borders: equalities, as `land_life.rs` has them
/// for what they are on.
#[test]
fn e2e_rivers_and_borders_cost_what_their_tiles_say() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let size = (640, 360);
    let world = World::with_lines();
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&World::everything().corners)).unwrap();
    let without = live(&eng);
    eng.set_land(Some(&world.corners)).unwrap();
    let with = live(&eng);
    // A word for every corner, and one after all of them; and for every pixel two bytes, one for each
    // kind of lines. Drivers may round both up.
    let corners = 4 * (world.corners.words().len() - World::everything().corners.words().len()) as u64;
    // What the document says, and a user pays: another number is another decision. (It was 3,554,736 until
    // every tile was made of what touches it. Since then the borders have a stroke and four corners more on
    // the last three levels. The rivers have three corners more on two levels, and three fewer on two others:
    // of two that are as good another one is left out. But here an edge that is too long is cut in two, and
    // that makes two words more.)
    assert_eq!(corners, 3_554_760);
    let bytes = corners + 2 * u64::from(size.0 * size.1);
    let more = with.live_bytes - without.live_bytes;
    assert!((bytes..bytes + 2 * 64 * 1024).contains(&more), "{more} bytes instead of {bytes}");
    assert_eq!(with.live_allocations - without.live_allocations, 1);
    // An image with its view. Then all that belongs to a pass is there twice, for frames with lines
    // and for those without: the pass, a framebuffer, the four programs for land and ice. And the
    // program that draws lines.
    assert_eq!(with.live_objects - without.live_objects, 2 + 1 + 1 + 4 + 1);

    let settings = Settings { features: WITH_ALL, tier: 1, output: SDR };
    let scene = Scene { land: Some(&world.land), ..Scene::default() };
    let mut frame = Frame::new();
    // Each kind of picture has a program for the globe, which is made when it is first seen.
    for (what, view, _) in views(size) {
        build_frame_with(&mut frame, &view, &scene, &settings).unwrap();
        assert!(eng.render(&frame).unwrap().pipelines_created <= 1, "{what}");
    }
    let settled = live(&eng);
    let mut most = [0; 2];
    for step in 0..60 {
        let (what, view, is_there) = match step % 6 {
            0 => ("on the way along Norway", norway(step, size), [true, true]),
            n => views(size)[n as usize],
        };
        let scope = AllocScope::begin();
        build_frame_with(&mut frame, &view, &scene, &settings).unwrap();
        let stats = eng.render(&frame).unwrap();
        assert_eq!((stats.heap_allocs, scope.allocs()), (0, 0), "{what} allocated");
        let lines = RIVERS_AND_BORDERS.map(|line| frame.lines_of(line).len() as u32);
        assert_eq!(lines.map(|tiles| tiles > 0), is_there, "{what}: {lines:?}");
        most = [0, 1].map(|k| most[k].max(lines[k]));
        let lines = lines[0] + lines[1];
        // As without lines (`e2e_lakes_and_ice_cost_what_their_tiles_say`): land and lakes are painted
        // once, together, and ice once.
        let areas = frame.tile_count() as u32;
        let ice = frame.tiles_of(Layer::Ice).len() as u32;
        let coats = u32::from(areas > ice) + u32::from(ice > 0);
        // On top of it one program for all lines, and what each of their tiles is drawn with.
        assert_eq!((stats.passes, stats.draw_calls), (1, areas + coats + 1 + lines), "{what}");
        assert_eq!(stats.pipeline_binds, 2 * coats + 1 + u32::from(lines > 0), "{what}");
        // (What tiles share is sent for the areas, and again for the lines, since areas are drawn to twice as
        // much as the picture: `e2e_a_frame_with_lines_is_these_commands_in_this_order`.)
        let kinds = u32::from(areas > 0) + u32::from(lines > 0);
        assert_eq!(stats.push_constant_bytes, 80 + 104 * kinds + 20 * (areas + lines), "{what}");
        assert_eq!(frame.push_bytes(), stats.push_constant_bytes, "the frame says so itself");
        assert_eq!((stats.upload_bytes, stats.pipelines_created), (0, 0), "{what}");
        // A triangle for every edge, be it of an area or of a line.
        let tiles = Layer::ALL.into_iter().flat_map(|layer| frame.tiles_of(layer));
        let tiles = tiles.chain(Line::ALL.into_iter().flat_map(|line| frame.lines_of(line)));
        let edges: u32 = tiles.map(|tile| tile.count - 1).sum();
        assert_eq!(stats.vertices, 3 * (edges + coats + 1), "{what}");
        // (How many pixels lines are drawn to, only the GPU knows.)
        assert_eq!(stats.shaded_pixels, u64::from(coats + 1) * u64::from(size.0 * size.1), "{what}");
    }
    assert_eq!(live(&eng), settled, "60 frames made something that stayed");
    assert!((10..=30).contains(&most[0]) && (10..=40).contains(&most[1]), "{most:?}");
}

/// The same in motion, and there one program draws them all, the open sea as well. No part of the pass is without a
/// draw: where no area is in sight what paints the land runs all the same, and where no line is, an edge that
/// covers nothing is drawn.
#[test]
fn e2e_in_motion_rivers_and_borders_cost_what_their_tiles_say() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let (size, world) = ((320, 200), World::with_lines());
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&world.corners)).unwrap();
    let settings = Settings { features: WITH_ALL, tier: 1, output: SDR };
    let scene = Scene { land: Some(&world.land), in_motion: true, ..Scene::default() };
    let (mut frame, mut settled, mut at_sea) = (Frame::new(), None, 0);
    for step in 0..42 {
        let (what, view) = match step % 7 {
            0 => ("on the way along Norway", norway(step, size)),
            1 => ("the open sea", open_sea(size)),
            n => (views(size)[n as usize - 1].0, views(size)[n as usize - 1].1),
        };
        let scope = AllocScope::begin();
        build_frame_with(&mut frame, &view, &scene, &settings).unwrap();
        let stats = eng.render(&frame).unwrap();
        // (The first frame has its program made.)
        let settled = settled.get_or_insert_with(|| live(&eng));
        assert_eq!((stats.pipelines_created, live(&eng)), (u32::from(step == 0), *settled), "{what} made something");
        assert!(step == 0 || (stats.heap_allocs, scope.allocs()) == (0, 0), "{what} allocated");
        let (areas, ice, lines) = (frame.tile_count() as u32, frame.tiles_of(Layer::Ice).len() as u32, frame.line_count() as u32);
        at_sea += u32::from(areas + lines == 0);
        let coats = (u32::from(areas > ice) + u32::from(ice > 0)).max(1);
        let binds = if areas > 0 { 2 * coats } else { 1 };
        assert_eq!((stats.passes, stats.draw_calls), (1, areas + coats + lines.max(1) + 1), "{what}");
        assert_eq!(stats.pipeline_binds, binds + 2, "{what}");
        let pushed = 80 + 104 * (u32::from(areas > 0) + 1) + 20 * (areas + lines.max(1));
        assert_eq!((stats.push_constant_bytes, frame.push_bytes(), stats.upload_bytes), (pushed, pushed, 0), "{what}");
        let tiles = Layer::ALL.into_iter().flat_map(|layer| frame.tiles_of(layer));
        let tiles = tiles.chain(Line::ALL.into_iter().flat_map(|line| frame.lines_of(line)));
        let edges: u32 = tiles.map(|tile| tile.count - 1).sum();
        assert_eq!(stats.vertices, 3 * (edges + coats + u32::from(lines == 0) + 1), "{what}");
        assert_eq!(stats.shaded_pixels, u64::from(coats + 1) * u64::from(size.0 * size.1), "{what}");
    }
    assert_eq!(at_sea, 6);
}

/// What a frame consists of on the ground, but for where the corners are in the engine's buffer.
fn on_the_ground(frame: &Frame) -> Vec<(u32, [u32; 5])> {
    let areas = Layer::ALL.into_iter().flat_map(|layer| frame.tiles_of(layer));
    let lines = Line::ALL.into_iter().flat_map(|line| frame.lines_of(line));
    areas.chain(lines).map(|tile| (tile.count, tile.push)).collect()
}

/// All that the driver is told about a frame, word for word, but for where the corners are, and how
/// much time is left to wait.
fn told(eng: &mut Engine, frame: &Frame) -> Vec<String> {
    let journal = journal::record();
    assert_eq!(eng.render(frame).unwrap().upload_bytes, 0);
    let without_them = |line: String| {
        let keep = match command(&line) {
            "vkCmdDraw" => 3,
            "vkWaitForFences" => 4,
            _ => return line,
        };
        line.split(", ").take(keep).collect::<Vec<_>>().join(", ")
    };
    journal.take().into_iter().map(without_them).collect()
}

/// Rule 6 for lines: a kind of them that is off is as if there had never been data of it, in what a
/// frame consists of, in every word that the driver is told, and in the picture. The same goes for a
/// kind that is on and not in sight.
#[test]
fn e2e_rivers_or_borders_that_are_off_are_not_there() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let world = World::with_lines();
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&world.corners)).unwrap();
    let mut pictures = Vec::new();
    for (what, features, rivers, borders) in [
        ("rivers are off", WITH_ALL.without(Features::RIVERS), &None, &world.borders),
        ("borders are off", WITH_ALL.without(Features::BORDERS), &world.rivers, &None),
        ("both are off", WITHOUT_LINES, &None, &None),
        ("nothing is off", WITH_ALL, &world.rivers, &world.borders),
    ] {
        let never = World::with(world.mosaic.clone(), world.lakes.clone(), world.ice.clone(), rivers.clone(), borders.clone());
        let mut innocent = engine(size.0, size.1, SDR);
        innocent.set_land(Some(&never.corners)).unwrap();
        for (place, view, _) in views(size) {
            let (off, expected) = (frame_of(&view, Some(world), features), frame_of(&view, Some(&never), WITH_ALL));
            assert_eq!(off.packets(), expected.packets(), "{what}, {place}");
            assert_eq!(off.land.push, expected.land.push, "{what}, {place}");
            assert_eq!(on_the_ground(&off), on_the_ground(&expected), "{what}, {place}");
            // (The first time a program is made.)
            innocent.render(&expected).unwrap();
            eng.render(&off).unwrap();
            assert_eq!(told(&mut innocent, &expected), told(&mut eng, &off), "{what}, {place}");
            assert!(innocent.pixels() == eng.pixels(), "{what}, {place}: another picture");
            if place == "Norway" {
                pictures.push(eng.pixels().to_vec());
            }
        }
    }
    let differ = |a: &[u8], b: &[u8]| a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(a, b)| a != b).count();
    let [no_rivers, no_borders, neither, all] = &pictures[..] else { unreachable!() };
    let shows = [no_rivers, no_borders, neither].map(|without| differ(without, all));
    assert!(shows[0] > 200 && shows[1] > 500 && shows[2] > shows[0].max(shows[1]), "they show in so many pixels: {shows:?}");

    // On, but without land.
    let plain = frame_of(&norway(0, size), None, Features::ALL);
    let frame = frame_of(&norway(0, size), Some(world), WITH_ALL.without(Features::LAND));
    assert_eq!((frame.packets(), frame.has_ground(), frame.push_bytes()), (plain.packets(), false, 80));
}

/// The same for the choice of tiles, which is one for all that is on the ground, in more views.
#[test]
fn e2e_lines_that_are_off_decide_nothing() {
    let world = World::with_lines();
    for (features, rivers, borders) in [
        (WITH_ALL.without(Features::RIVERS), None, world.borders.clone()),
        (WITH_ALL.without(Features::BORDERS), world.rivers.clone(), None),
        (WITHOUT_LINES, None, None),
    ] {
        let never = World::with(world.mosaic.clone(), world.lakes.clone(), world.ice.clone(), rivers, borders);
        let (mut rng, mut chosen, mut others) = (Rng(0x11ff), 0, 0);
        for n in 0..2000 {
            let view = anywhere(&mut rng, n, (1280, 720));
            let [off, expected, all] = [(world, features), (&never, WITH_ALL), (world, WITH_ALL)]
                .map(|(world, features)| on_the_ground(&frame_of(&view, Some(world), features)));
            assert!(off == expected, "{features:?}, view {n}, {view:?}: other tiles than without any data");
            // And how dense a screen is says nothing about anything but lines.
            if features == WITHOUT_LINES {
                let density = [3.0, 0.0, f32::NAN, f32::INFINITY][n % 4];
                let there = on_the_ground(&frame_of(&View { density, ..view }, Some(world), features));
                assert!(there == off, "view {n}, {view:?}: other tiles at density {density}");
            }
            chosen += off.len();
            others += usize::from(off != all);
        }
        assert!(chosen > 8_000 && others > 300, "{features:?}: only {chosen} tiles, and {others} pictures with more in them");
    }
}

/// Whatever safe code can write into a frame with lines: what does not fit is refused before the
/// driver hears of it, and the engine goes on.
#[test]
fn e2e_a_frame_with_lines_that_does_not_fit_is_refused() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let world = World::with_lines();
    let good = &frame_of(&norway(0, size), Some(world), WITH_ALL);
    let corners = world.corners.words().len() as u32;
    /// The same frame with other lines, and another program for the globe: whether that shows land,
    /// ice, rivers and borders. (There are many of them at once: too much for the stack of a test.)
    fn rebuilt(good: &Frame, lines: impl Fn(Line) -> Vec<TileDraw>, shows: [u32; 4]) -> Box<Frame> {
        let mut frame = Box::new(Frame::new());
        (frame.target, frame.land) = (good.target, good.land);
        for layer in Layer::ALL {
            good.tiles_of(layer).iter().for_each(|tile| frame.push_tile_of(layer, *tile).unwrap());
        }
        for line in RIVERS_AND_BORDERS {
            lines(line).iter().for_each(|tile| frame.push_line(line, *tile).unwrap());
        }
        for packet in good.packets() {
            let mut packet = *packet;
            packet.key.spec[10..14].copy_from_slice(&shows);
            frame.push(packet).unwrap();
        }
        frame
    }
    let as_they_are = |line| good.lines_of(line).to_vec();
    let without = |left_out: Line| move |line| if line == left_out { Vec::new() } else { good.lines_of(line).to_vec() };
    let with_tile = |of: Line, edit: &dyn Fn(&mut TileDraw)| {
        let lines = |line| {
            let mut tiles = good.lines_of(line).to_vec();
            if line == of {
                edit(tiles.last_mut().unwrap());
            }
            tiles
        };
        rebuilt(good, lines, [1; 4])
    };
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&world.corners)).unwrap();
    // This much is allowed: the same frame, and ones without a kind of lines that say so.
    for frame in [
        rebuilt(good, as_they_are, [1; 4]),
        rebuilt(good, without(Line::Rivers), [1, 1, 0, 1]),
        rebuilt(good, without(Line::Borders), [1, 1, 1, 0]),
        rebuilt(good, |_| Vec::new(), [1, 1, 0, 0]),
    ] {
        eng.render(&frame).unwrap();
    }
    eng.render(good).unwrap();
    let (right, settled) = (eng.pixels().to_vec(), eng.gpu_stats());
    let refused = |frame: &Frame, eng: &mut Engine, what: &str| {
        let mut error = None;
        let sent = calls(|| error = eng.render(frame).err());
        assert_eq!(sent, [], "{what} reached the driver: {error:?}");
        assert!(matches!(error, Some(GpuError::InvalidArgument(_))), "{what}: {error:?}");
    };
    for (what, frame) in [
        ("a river that ends behind the last corner", with_tile(Line::Rivers, &|t| t.count = corners - t.first + 1)),
        ("a border that ends behind the last corner", with_tile(Line::Borders, &|t| t.count = corners - t.first + 1)),
        ("a border that begins at the end of all numbers", with_tile(Line::Borders, &|t| t.first = u32::MAX)),
        ("a river that goes beyond all numbers", with_tile(Line::Rivers, &|t| t.count = u32::MAX)),
        ("a river without an edge", with_tile(Line::Rivers, &|t| t.count = 1)),
        ("a border without a corner", with_tile(Line::Borders, &|t| t.count = 0)),
        ("rivers, and a globe that shows none", rebuilt(good, as_they_are, [1, 1, 0, 1])),
        ("borders, and a globe that shows none", rebuilt(good, as_they_are, [1, 1, 1, 0])),
        ("lines, and a globe without land", rebuilt(good, as_they_are, [0, 0, 1, 1])),
        ("a globe with rivers, and none", rebuilt(good, without(Line::Rivers), [1; 4])),
        ("a globe with borders, and none", rebuilt(good, without(Line::Borders), [1; 4])),
        ("rivers that are 2", rebuilt(good, as_they_are, [1, 1, 2, 1])),
        ("borders that are 2", rebuilt(good, as_they_are, [1, 1, 1, 2])),
    ] {
        refused(&frame, &mut eng, what);
    }
    eng.render(good).unwrap();
    assert!(eng.pixels() == &right[..], "another picture after frames that were refused");
    assert_eq!(eng.gpu_stats(), settled);

    // An engine whose land has no lines has no program for any, and no pass.
    let bare = World::everything();
    eng.set_land(Some(&bare.corners)).unwrap();
    let frame = frame_of(&norway(0, size), Some(bare), WITH_ALL);
    eng.render(&frame).unwrap();
    let one = |_| vec![frame.tiles()[0]];
    refused(&rebuilt(&frame, one, [1; 4]), &mut eng, "lines on a land without any");

    // The largest tiles there can be, as many as fit: more vertices than a frame can count.
    eng.set_land(Some(&world.corners)).unwrap();
    let all = TileDraw { first: 0, count: corners, push: good.lines_of(Line::Rivers)[0].push };
    let mut frame = rebuilt(good, |_| vec![all; 128], [1; 4]);
    while frame.push_tile_of(Layer::Lakes, all).is_ok() {}
    refused(&frame, &mut eng, "all corners in every tile");
}

/// Every call that a land with lines consists of fails once.
#[test]
fn e2e_land_with_lines_that_fails_anywhere_leaves_nothing_behind() {
    fails_anywhere(Simple::with_lines());
}

#[test]
fn e2e_land_with_lines_that_fails_in_a_window_leaves_nothing_behind() {
    fails_in_a_window(Simple::with_lines());
}

#[test]
fn e2e_land_with_lines_moves_to_a_surface_of_another_format() {
    moves_to_another_format(Simple::with_lines());
}

/// Land without anything but lines: a globe of water with rivers and borders on it.
fn nothing_but_lines() -> World {
    let of = Simple::with_lines().world;
    let mut builder = Builder::new(of.mosaic.levels(), Size { pieces: 6, chains: 0, corners: 0 }).unwrap();
    (0..6).for_each(|_| builder.end_piece(Cover::None, false).unwrap());
    World::with(builder.finish().unwrap(), None, None, of.rivers.clone(), of.borders.clone())
}

/// Frames with lines, word for word (`land_life.rs` has those without): a CPU driver draws the right
/// picture whatever the order. The mask is made as ever; then lines are drawn, all by one program, in
/// the next part of the pass; then the globe, which reads both.
#[test]
fn e2e_a_frame_with_lines_is_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let (w, h) = (320, 200);
    let world = World::with_lines();
    let mut eng = engine(w, h, SDR);
    eng.set_land(Some(&world.corners)).unwrap();

    let commands = |eng: &mut Engine, frame: &Frame| {
        eng.render(frame).unwrap();
        let journal = journal::record();
        eng.render(frame).unwrap();
        let lines = journal.take().into_iter().skip(1).take_while(|line| command(line) != "vkCmdEndRenderPass");
        lines.collect::<Vec<_>>()
    };
    let cmd = "VkCommandBuffer#1";
    const BOTH: VkFlags = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
    let area = format!("VkRect2D {{ offset: VkOffset2D {{ x: 0, y: 0 }}, extent: VkExtent2D {{ width: {w}, height: {h} }} }}");
    let bind = |n: u32| format!("vkCmdBindPipeline({cmd}, {VK_PIPELINE_BIND_POINT_GRAPHICS}, VkPipeline#{n})");
    let push = |from: u32, bytes: u32| format!("vkCmdPushConstants({cmd}, VkPipelineLayout#1, {BOTH}, {from}, {bytes}, data)");
    let draw = |vertices: u32, first: u32| format!("vkCmdDraw({cmd}, {vertices}, 1, {first}, 0)");
    let next = || format!("vkCmdNextSubpass({cmd}, {VK_SUBPASS_CONTENTS_INLINE})");
    // The target black and opaque; no sample is land, and none has been counted (see
    // `e2e_a_frame_with_land_is_these_commands_in_this_order`); the mask, which is not cleared; and no
    // line anywhere.
    let begin = |with_lines: bool| {
        let none = f32::from_bits(127);
        let clear = ["[0, 0, 0, 1]", "[0, 0, 0, 0]", &format!("[0, {none}, 0, 0]"), "[0, 0, 0, 0]", "[0, 0, 0, 0]"].map(String::from);
        let clear = &clear[..if with_lines { 5 } else { 3 }];
        vec![
            format!(
                "vkCmdBeginRenderPass({cmd}, VkRenderPassBeginInfo {{ renderPass: VkRenderPass#1, framebuffer: VkFramebuffer#1, \
                 renderArea: {area}, clearValueCount: {}, pClearValues: {} }}, {VK_SUBPASS_CONTENTS_INLINE})",
                clear.len(),
                list_of(clear)
            ),
            // (Areas are drawn to twice as much as the picture:
            // `e2e_a_frame_with_land_is_these_commands_in_this_order` says why.)
            viewport(cmd, [-(w as i32) / 2, -(h as i32) / 2], [2 * w, 2 * h]),
            format!("vkCmdSetScissor({cmd}, 0, 1, [{area}])"),
            format!(
                "vkCmdBindDescriptorSets({cmd}, {VK_PIPELINE_BIND_POINT_GRAPHICS}, VkPipelineLayout#1, 0, 1, [VkDescriptorSet#1], 0, null)"
            ),
        ]
    };
    let drawn = |tiles: &[TileDraw]| {
        assert!(!tiles.is_empty());
        let commands = |tile: &TileDraw| [push(104, 20), draw(3 * (tile.count - 1), 3 * tile.first)];
        tiles.iter().flat_map(commands).collect::<Vec<_>>()
    };
    let globe = |n: u32| vec![next(), bind(n), push(0, 80), draw(3, 0)];
    // Lines are drawn to the picture alone, as the globe is. So what tiles share is sent once more: how large
    // the picture is, and with it across and down. (Before there was one viewport for all, and they had
    // what the areas have.)
    let picture = || viewport(cmd, [0, 0], [w, h]);

    // The journal numbers programs as it meets them.
    let frame = frame_of(&norway(0, (w, h)), Some(world), WITH_ALL);
    let expected = [
        begin(true),
        vec![bind(1), push(0, 104)],
        drawn(frame.tiles_of(Layer::Land)),
        drawn(frame.tiles_of(Layer::Lakes)),
        vec![bind(2), draw(3, 0), bind(1)],
        drawn(frame.tiles_of(Layer::Ice)),
        vec![bind(3), draw(3, 0), picture(), next(), bind(4), push(0, 104)],
        drawn(frame.lines_of(Line::Rivers)),
        drawn(frame.lines_of(Line::Borders)),
        globe(5),
    ];
    assert_eq!(commands(&mut eng, &frame), expected.concat());

    // One kind of lines, and no ice.
    let frame = frame_of(&sahara((w, h)), Some(world), WITH_ALL);
    assert!(frame.lines_of(Line::Rivers).is_empty() && frame.tiles_of(Layer::Ice).is_empty() && frame.tiles_of(Layer::Lakes).is_empty());
    let expected = [
        begin(true),
        vec![bind(1), push(0, 104)],
        drawn(frame.tiles_of(Layer::Land)),
        vec![bind(2), draw(3, 0), picture(), next(), bind(3), push(0, 104)],
        drawn(frame.lines_of(Line::Borders)),
        globe(4),
    ];
    assert_eq!(commands(&mut eng, &frame), expected.concat());

    // None: the pass that has never heard of any.
    let frame = frame_of(&hawaii((w, h)), Some(world), WITH_ALL);
    let expected =
        [begin(false), vec![bind(1), push(0, 104)], drawn(frame.tiles_of(Layer::Land)), vec![bind(2), draw(3, 0), picture()], globe(3)];
    assert_eq!(commands(&mut eng, &frame), expected.concat());

    // Nothing else: what tiles share comes with the first program that needs it. What paints the land runs
    // all the same, and has nothing to paint. (It did not until there was a list of what other drivers get
    // wrong: with some a pass in which nothing is drawn does not hand on its samples. Why is in `LandLayer`.)
    let water = nothing_but_lines();
    eng.set_land(Some(&water.corners)).unwrap();
    let frame = frame_of(&norway(0, (w, h)), Some(&water), WITH_ALL);
    assert_eq!(frame.tile_count(), 0);
    let expected = [
        begin(true),
        vec![bind(1), draw(3, 0), picture(), next(), bind(2), push(0, 104)],
        drawn(frame.lines_of(Line::Rivers)),
        drawn(frame.lines_of(Line::Borders)),
        globe(3),
    ];
    assert_eq!(commands(&mut eng, &frame), expected.concat());
    let (stats, lines) = (eng.render(&frame).unwrap(), frame.line_count() as u32);
    assert_eq!((stats.draw_calls, stats.pipeline_binds, stats.push_constant_bytes), (1 + lines + 1, 3, 80 + 104 + 20 * lines));
    assert_eq!(stats.shaded_pixels, 2 * u64::from(w * h));

    // In motion, far out at sea: any of it may come, and nothing is in sight. No part of the pass is without
    // something to draw then either. In that for lines it is what would be the edge from the last corner of all to
    // the word behind it, with which another line would begin. So it is none, and paints nothing
    // (`e2e_in_motion_the_picture_is_the_same`).
    eng.set_land(Some(&world.corners)).unwrap();
    let mut frame = Frame::new();
    let settings = Settings { features: WITH_ALL, tier: 1, output: SDR };
    let scene = Scene { land: Some(&world.land), in_motion: true, ..Scene::default() };
    build_frame_with(&mut frame, &open_sea((w, h)), &scene, &settings).unwrap();
    assert!(!frame.has_ground() && frame.draws_lines(), "there is something in sight");
    let last = world.corners.words().len() as u32 - 1;
    let expected = [
        begin(true),
        vec![bind(1), draw(3, 0), picture(), next(), bind(2), push(0, 104), push(104, 20), draw(3, 3 * (last - 1))],
        globe(3),
    ];
    assert_eq!(commands(&mut eng, &frame), expected.concat());
    let stats = eng.render(&frame).unwrap();
    assert_eq!((stats.draw_calls, stats.pipeline_binds, stats.vertices), (3, 3, 9));
    assert_eq!((stats.push_constant_bytes, frame.push_bytes()), (80 + 104 + 20, 80 + 104 + 20));
}

/// What lines are drawn with, on top of what `e2e_the_mask_lives_inside_of_a_pass` has for the land.
/// Two frames in flight share their image, too, and nothing of what is in it ever goes to memory. All
/// that is for frames without lines is made as if there were none.
#[test]
fn e2e_the_image_of_the_lines_lives_inside_of_a_pass() {
    let _gpu = gpu_lock();
    let (w, h) = (96, 64);
    let made = |world: &World| {
        let mut eng = engine(w, h, SDR);
        let journal = journal::record();
        eng.set_land(Some(&world.corners)).unwrap();
        journal.take()
    };
    let of = |lines: &[String], name: &str| lines.iter().filter(|line| command(line) == name).cloned().collect::<Vec<_>>();
    let simple = Simple::with_lines().world;
    let (land, lines) = (made(&World::new(simple.mosaic.clone())), made(simple));
    let (land, lines) = (|name| of(&land, name), |name| of(&lines, name));

    let (color, read) = (VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT, VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT);
    let image = format!(
        "vkCreateImage(VkDevice#1, VkImageCreateInfo {{ flags: 0, imageType: {VK_IMAGE_TYPE_2D}, format: {VK_FORMAT_R8G8_UNORM}, \
         extent: VkExtent3D {{ width: {w}, height: {h}, depth: 1 }}, mipLevels: 1, arrayLayers: 1, samples: {VK_SAMPLE_COUNT_1_BIT}, \
         tiling: {VK_IMAGE_TILING_OPTIMAL}, usage: {}, sharingMode: {VK_SHARING_MODE_EXCLUSIVE}, queueFamilyIndexCount: 0, \
         pQueueFamilyIndices: null, initialLayout: {VK_IMAGE_LAYOUT_UNDEFINED} }}, null, out)",
        color | read | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT
    );
    assert_eq!(lines("vkCreateImage"), [land("vkCreateImage"), vec![image]].concat());
    // The device is asked first whether it can make such an image, of this format and for these uses.
    let ask = "vkGetPhysicalDeviceImageFormatProperties";
    let asked = format!(
        "{ask}(VkPhysicalDevice#1, {VK_FORMAT_R8G8_UNORM}, {VK_IMAGE_TYPE_2D}, {VK_IMAGE_TILING_OPTIMAL}, {}, 0, out)",
        color | read | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT
    );
    assert_eq!(lines(ask), [land(ask), vec![asked]].concat());

    // The pass for frames without lines is the one of a land without any. The other one, compared with
    // it, has the lines' image at the end, cleared at the beginning and forgotten at the end;
    let [without, with] = &lines("vkCreateRenderPass")[..] else { panic!("two passes") };
    assert_eq!([without.clone()].as_slice(), land("vkCreateRenderPass"));
    let one = VK_SAMPLE_COUNT_1_BIT;
    let (clear, no, forget) = (VK_ATTACHMENT_LOAD_OP_CLEAR, VK_ATTACHMENT_LOAD_OP_DONT_CARE, VK_ATTACHMENT_STORE_OP_DONT_CARE);
    let (painted, readable) = (VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL);
    let attachment = format!(
        "VkAttachmentDescription {{ flags: 0, format: {VK_FORMAT_R8G8_UNORM}, samples: {one}, loadOp: {clear}, storeOp: {forget}, \
         stencilLoadOp: {no}, stencilStoreOp: {forget}, initialLayout: {VK_IMAGE_LAYOUT_UNDEFINED}, finalLayout: {readable} }}"
    );
    let used = |attachment: u32, layout: u32| format!("VkAttachmentReference {{ attachment: {attachment}, layout: {layout} }}");
    // a part between the two others, which draws to it and keeps the mask; and the last part reads
    // both.
    let subpass = |reads: String, draws: u32, keeps: &str| {
        format!(
            "VkSubpassDescription {{ flags: 0, pipelineBindPoint: {VK_PIPELINE_BIND_POINT_GRAPHICS}, {reads}, \
             colorAttachmentCount: 1, pColorAttachments: [{}], pResolveAttachments: null, pDepthStencilAttachment: null, {keeps} }}",
            used(draws, painted)
        )
    };
    let nothing = "preserveAttachmentCount: 0, pPreserveAttachments: null";
    let last =
        |reads: &[String]| subpass(format!("inputAttachmentCount: {}, pInputAttachments: {}", reads.len(), list_of(reads)), 0, nothing);
    let (mask, line) = (used(3, readable), used(4, readable));
    let between =
        subpass("inputAttachmentCount: 0, pInputAttachments: null".to_string(), 4, "preserveAttachmentCount: 1, pPreserveAttachments: [3]");
    // The frame before has drawn its lines before this one clears them, and draws others, for which
    // it looks at what is there. They are drawn before the pixel is that reads them.
    const OUTPUT: VkFlags = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
    const PAINT: VkFlags = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
    let dependency = |[from, to]: [u32; 2], [stage, next_stage]: [VkFlags; 2], [access, next]: [VkFlags; 2], flags: VkFlags| {
        format!(
            "VkSubpassDependency {{ srcSubpass: {from}, dstSubpass: {to}, srcStageMask: {stage}, dstStageMask: {next_stage}, \
             srcAccessMask: {access}, dstAccessMask: {next}, dependencyFlags: {flags} }}"
        )
    };
    let theirs = [
        dependency([VK_SUBPASS_EXTERNAL, 1], [OUTPUT; 2], [PAINT, VK_ACCESS_COLOR_ATTACHMENT_READ_BIT | PAINT], 0),
        dependency(
            [1, 2],
            [OUTPUT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT | OUTPUT],
            [PAINT, VK_ACCESS_INPUT_ATTACHMENT_READ_BIT | PAINT],
            VK_DEPENDENCY_BY_REGION_BIT,
        ),
        // The part between them keeps the mask, so it has to come after the part that made it: a
        // pass may not keep an image otherwise (VUID-VkRenderPassCreateInfo-None-10915). This test
        // expected two dependencies here and none of this kind, which was wrong: the first run
        // with a validation layer said so. The one from the mask to the last part is still there.
        dependency([0, 1], [OUTPUT; 2], [0, 0], VK_DEPENDENCY_BY_REGION_BIT),
    ];
    // (What belongs to the last part in a pass without lines, 1, belongs to it here, 2.)
    let mut expected = without.clone();
    for (from, to) in [
        ("attachmentCount: 4, pAttachments: [".to_string(), "attachmentCount: 5, pAttachments: [".to_string()),
        ("], subpassCount: 2, ".to_string(), format!(", {attachment}], subpassCount: 3, ")),
        (last(std::slice::from_ref(&mask)), format!("{between}, {}", last(&[mask, line]))),
        ("srcSubpass: 0, dstSubpass: 1, ".to_string(), "srcSubpass: 0, dstSubpass: 2, ".to_string()),
        (format!("srcSubpass: {VK_SUBPASS_EXTERNAL}, dstSubpass: 1, "), format!("srcSubpass: {VK_SUBPASS_EXTERNAL}, dstSubpass: 2, ")),
        (format!("srcSubpass: 1, dstSubpass: {VK_SUBPASS_EXTERNAL}, "), format!("srcSubpass: 2, dstSubpass: {VK_SUBPASS_EXTERNAL}, ")),
        ("dependencyCount: 4, ".to_string(), "dependencyCount: 7, ".to_string()),
        ("] }, null, out)".to_string(), format!(", {}] }}, null, out)", theirs.join(", "))),
    ] {
        assert_eq!(expected.matches(&from).count(), 1, "{from}\nin\n{expected}");
        expected = expected.replace(&from, &to);
    }
    assert_eq!(*with, expected);

    // The programs find the image after the mask, and only the pass with lines has a framebuffer with
    // it. (The views are numbered here: the target's, then the mask's, then the lines'.)
    let [layout] = &lines("vkCreateDescriptorSetLayout")[..] else { panic!("one layout for all programs") };
    let binding = |n: u32| {
        format!(
            "VkDescriptorSetLayoutBinding {{ binding: {n}, descriptorType: {VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT}, descriptorCount: 1, \
             stageFlags: {VK_SHADER_STAGE_FRAGMENT_BIT}, pImmutableSamplers: null }}"
        )
    };
    let expected = land("vkCreateDescriptorSetLayout")[0].replace("bindingCount: 2", "bindingCount: 3");
    assert_eq!(*layout, expected.replace(&binding(1), &format!("{}, {}", binding(1), binding(2))));
    let [writes] = &lines("vkUpdateDescriptorSets")[..] else { panic!("written once") };
    let theirs = format!(
        "VkWriteDescriptorSet {{ dstSet: VkDescriptorSet#1, dstBinding: 2, dstArrayElement: 0, descriptorCount: 1, \
         descriptorType: {VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT}, pImageInfo: [VkDescriptorImageInfo {{ sampler: null, \
         imageView: VkImageView#5, imageLayout: {readable} }}], pBufferInfo: null, pTexelBufferView: null }}]"
    );
    let expected = land("vkUpdateDescriptorSets")[0].replace("(VkDevice#1, 2, ", "(VkDevice#1, 3, ");
    assert_eq!(*writes, expected.replace("], 0, null)", &format!(", {theirs}, 0, null)")));
    let [without, with] = &lines("vkCreateFramebuffer")[..] else { panic!("one for each pass") };
    assert_eq!([without.clone()].as_slice(), land("vkCreateFramebuffer"));
    let five = without
        .replace("VkRenderPass#1, attachmentCount: 4", "VkRenderPass#2, attachmentCount: 5")
        .replace("VkImageView#4]", "VkImageView#4, VkImageView#5]");
    assert_eq!(*with, five);

    // The programs for the mask are the same in both passes. That for lines needs no samples, looks at
    // no count, and leaves the most of all that is written to a pixel, of each of two numbers.
    let programs = lines("vkCreateGraphicsPipelines");
    let ours = land("vkCreateGraphicsPipelines");
    assert_eq!((ours.len(), programs.len()), (2, 5));
    let as_if = |pass: u32, line: &String| {
        // (Shader modules are made anew for each.)
        let mut numbers = 0..;
        let line = line.replace(&format!("VkRenderPass#{pass}"), "the pass");
        let mut parts = line.split("VkShaderModule#");
        let first = parts.next().unwrap_or_default().to_string();
        parts.fold(first, |all, part| format!("{all}shader {}{}", numbers.next().unwrap_or(0), part.trim_start_matches(char::is_numeric)))
    };
    for (n, plain) in ours.iter().enumerate() {
        assert_eq!(as_if(1, &programs[n]), as_if(1, plain), "program {n}, without lines");
        assert_eq!(as_if(2, &programs[2 + n]), as_if(1, plain), "program {n}, with lines");
    }
    let (blend, most) = (VK_BLEND_FACTOR_ONE, VK_BLEND_OP_MAX);
    for part in [
        "stageCount: 2, pStages: [".to_string(),
        format!("cullMode: {VK_CULL_MODE_NONE}, "),
        format!("rasterizationSamples: {one}, sampleShadingEnable: {VK_FALSE}, "),
        "pDepthStencilState: null, ".to_string(),
        format!(
            "blendEnable: {VK_TRUE}, srcColorBlendFactor: {blend}, dstColorBlendFactor: {blend}, colorBlendOp: {most}, \
             srcAlphaBlendFactor: {blend}, dstAlphaBlendFactor: {blend}, alphaBlendOp: {most}, colorWriteMask: {} }}",
            VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT
        ),
        "layout: VkPipelineLayout#1, renderPass: VkRenderPass#2, subpass: 1, ".to_string(),
    ] {
        assert!(programs[4].contains(&part), "{part}\nis missing in\n{}", programs[4]);
    }
}

/// The same land with roads on it, and without.
fn with_and_without_roads() -> [&'static World; 2] {
    [Simple::with_roads().world, Simple::with_lines().world]
}

const WITH_ROADS: Features = WITH_ALL.with(Features::ROADS);

/// Rule 6 for roads: off, or without data of them, or not in sight, they are as if nobody had ever thought of
/// any, in what a frame consists of, in every word that the driver is told about it, and in the picture. (Only
/// the program that draws rivers and borders is another one if the land has roads. A compiler may round the last
/// bit of a number the other way in it: some pixels with lines are one step of 255 off then.)
#[test]
fn e2e_roads_that_are_off_are_not_there() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let [with, without] = with_and_without_roads();
    let engines = [with, without].map(|world| {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_land(Some(&world.corners)).unwrap();
        eng
    });
    let [mut eng, mut innocent] = engines;
    // Where a pixel shows 55 km no road is seen yet, but rivers and borders are.
    let far = above(60.0, 10.0, 1.0e7, -1.5, size);
    let (alone, on_nothing) = (Features::LAND.with(Features::ROADS), Features::ALL.with(Features::ROADS));
    // What is on where there are roads, and where there are none.
    for (what, view, [here, there], lines) in [
        ("off", norway(0, size), [WITH_ALL, WITH_ROADS], true),
        ("off, and nothing else on the land", norway(0, size), [Features::LAND, alone], false),
        ("too far away", far, [WITH_ROADS, WITH_ROADS], true),
        ("on, and no land", norway(0, size), [on_nothing, Features::ALL], false),
    ] {
        let (off, expected) = (frame_of(&view, Some(with), here), frame_of(&view, Some(without), there));
        assert_eq!((off.packets(), off.land.push), (expected.packets(), expected.land.push), "{what}");
        assert_eq!(on_the_ground(&off), on_the_ground(&expected), "{what}");
        assert_eq!((off.lines_of(Line::Roads).len(), off.lines_of(Line::Rivers).is_empty()), (0, !lines), "{what}");
        innocent.render(&expected).unwrap();
        eng.render(&off).unwrap();
        assert_eq!(told(&mut innocent, &expected), told(&mut eng, &off), "{what}");
        let steps = innocent.pixels().iter().zip(eng.pixels()).map(|(a, b)| a.abs_diff(*b));
        let (largest, differ) = steps.fold((0, 0), |(largest, differ), step| (step.max(largest), differ + usize::from(step > 0)));
        assert!(largest <= u8::from(lines) && differ <= 640, "{what}: {differ} bytes of 256,000 are off, by up to {largest}");
    }
    // Which would say nothing if they were not there when they are on.
    let [on, off] = [WITH_ROADS, WITH_ALL].map(|features| {
        let frame = frame_of(&norway(0, size), Some(with), features);
        eng.render(&frame).unwrap();
        (frame.lines_of(Line::Roads).len(), eng.pixels().to_vec())
    });
    let differ = on.1.chunks_exact(4).zip(off.1.chunks_exact(4)).filter(|(a, b)| a != b).count();
    assert!(on.0 > 0 && off.0 == 0 && differ > 100, "{} tiles, {differ} pixels", on.0);
}

/// Memory, objects, commands and bytes of roads: equalities, as `e2e_rivers_and_borders_cost_what_their_tiles_say`
/// has them.
#[test]
fn e2e_roads_cost_what_their_tiles_say() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let size = (640, 360);
    let [with, without] = with_and_without_roads();
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&without.corners)).unwrap();
    let before = live(&eng);
    eng.set_land(Some(&with.corners)).unwrap();
    let settled = live(&eng);
    // A word for every corner, and two bytes more for every pixel: the image that rivers and borders have has room
    // for roads and motorways then. No object more. (Drivers may round.)
    let corners = 4 * (with.corners.words().len() - without.corners.words().len()) as u64;
    let bytes = corners + 2 * u64::from(size.0 * size.1);
    let more = settled.live_bytes - before.live_bytes;
    assert!((bytes..bytes + 2 * 64 * 1024).contains(&more), "{more} bytes instead of {bytes}");
    assert_eq!((settled.live_allocations, settled.live_objects), (before.live_allocations, before.live_objects));

    let view = norway(0, size);
    let settings = |features| Settings { features, tier: 1, output: SDR };
    let scene = Scene { land: Some(&with.land), ..Scene::default() };
    let mut frame = Frame::new();
    let mut cost = |features| {
        build_frame_with(&mut frame, &view, &scene, &settings(features)).unwrap();
        eng.render(&frame).unwrap();
        let scope = AllocScope::begin();
        build_frame_with(&mut frame, &view, &scene, &settings(features)).unwrap();
        let stats = eng.render(&frame).unwrap();
        assert_eq!((stats.heap_allocs, scope.allocs()), (0, 0));
        assert_eq!((stats.upload_bytes, stats.pipelines_created), (0, 0));
        assert_eq!(frame.push_bytes(), stats.push_constant_bytes, "the frame says so itself");
        let roads = frame.lines_of(Line::Roads);
        (stats, roads.len() as u32, roads.iter().map(|tile| tile.count - 1).sum::<u32>())
    };
    let ((off, none, _), (on, tiles, edges)) = (cost(WITH_ALL), cost(WITH_ROADS));
    assert!(none == 0 && tiles > 0);
    // A draw and 20 bytes for each of their tiles, a triangle for each edge, and nothing else.
    assert_eq!((on.passes, on.draw_calls, on.pipeline_binds), (off.passes, off.draw_calls + tiles, off.pipeline_binds));
    assert_eq!((on.push_constant_bytes, on.vertices), (off.push_constant_bytes + 20 * tiles, off.vertices + 3 * edges));
    assert_eq!(on.shaded_pixels, off.shaded_pixels);
}

/// What the driver was told, without the numbers of handles. One has the number of another if the driver put it where that
/// was before, and that is not the same each time.
fn without_numbers(line: &str) -> String {
    let mut parts = line.split('#');
    let first = parts.next().unwrap_or_default().to_string();
    parts.fold(first, |line, part| line + part.trim_start_matches(|c: char| c.is_ascii_digit()))
}

/// What is made for a land with roads is what is made for one with rivers and borders alone, word for word, but
/// for the image of the lines: that has four numbers for each pixel, all of which are drawn, and not two.
#[test]
fn e2e_roads_have_room_in_the_image_of_the_lines() {
    let _gpu = gpu_lock();
    let made = |world: &World| {
        let mut eng = engine(96, 64, SDR);
        let journal = journal::record();
        eng.set_land(Some(&world.corners)).unwrap();
        journal.take().iter().map(|line| without_numbers(line)).collect::<Vec<_>>()
    };
    let [with, without] = with_and_without_roads().map(made);
    assert_eq!(with.len(), without.len());
    let two = VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT;
    let four = two | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT;
    let mut others = Vec::new();
    for (with, without) in with.iter().zip(&without) {
        let what = command(with);
        assert_eq!(what, command(without));
        // (How large the buffer for the corners is, and what memory it needs, is another matter.)
        let is_about_corners = what.contains("Buffer") || what.contains("Memory");
        // (A program's own words are not in here, only how many there are.)
        if with == without || is_about_corners || what == "vkCreateShaderModule" {
            continue;
        }
        // They differ in one place, which says what the image of the lines has, and in no other.
        let (before, its, others_have) = match what {
            "vkGetPhysicalDeviceImageFormatProperties" => ("(VkPhysicalDevice, ", VK_FORMAT_R8G8B8A8_UNORM, VK_FORMAT_R8G8_UNORM),
            "vkCreateGraphicsPipelines" => ("colorWriteMask: ", four, two),
            _ => ("format: ", VK_FORMAT_R8G8B8A8_UNORM, VK_FORMAT_R8G8_UNORM),
        };
        let same = with.bytes().zip(without.bytes()).take_while(|(a, b)| a == b).count();
        let rest = with[same..].strip_prefix(&its.to_string());
        assert!(
            with[..same].ends_with(before) && rest.is_some() && rest == without[same..].strip_prefix(&others_have.to_string()),
            "{with}\nand without roads\n{without}"
        );
        others.push(what.to_string());
    }
    let expected = [
        "vkGetPhysicalDeviceImageFormatProperties",
        "vkCreateImage",
        "vkCreateImageView",
        "vkCreateRenderPass",
        "vkCreateGraphicsPipelines",
    ];
    others.sort_unstable();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(others, expected);
}

/// Roads come after borders in a frame, and are drawn by the same program. (In a pixel the most remains of each
/// kind, so nobody sees which was first.) What says that they are roads is one bit, and none says borders.
#[test]
fn e2e_a_frame_with_roads_is_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let [with, _] = with_and_without_roads();
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&with.corners)).unwrap();
    let mut draws = |features| {
        let frame = frame_of(&norway(0, size), Some(with), features);
        eng.render(&frame).unwrap();
        (told(&mut eng, &frame), frame)
    };
    let ((without, _), (all, frame)) = (draws(WITH_ALL), draws(WITH_ROADS));
    let roads = frame.lines_of(Line::Roads);
    assert!(!roads.is_empty() && roads.iter().all(|tile| tile.push[3] & (1 << 8 | 1 << 3) == 1 << 8));
    let others = RIVERS_AND_BORDERS.map(|line| frame.lines_of(line)).concat();
    assert!(!others.is_empty() && others.iter().all(|tile| tile.push[3] & 1 << 8 == 0));
    // Without them it is the same but for two more commands for each tile, all in one place, and the program of the
    // globe, which reads them. (The journal gives handles their numbers in the order in which it meets them.)
    let from = all.iter().zip(&without).take_while(|(a, b)| a == b).count();
    let to = from + 2 * roads.len();
    assert_eq!(all.len(), without.len() + 2 * roads.len());
    assert_eq!(all[to..], without[from..]);
    // (Once more, for `told` leaves out which corners it is that are drawn.)
    let journal = journal::record();
    eng.render(&frame).unwrap();
    let exact = journal.take();
    assert_eq!(exact.len(), all.len());
    for (two, tile) in exact[from..to].chunks_exact(2).zip(roads) {
        assert_eq!([command(&two[0]), command(&two[1])], ["vkCmdPushConstants", "vkCmdDraw"]);
        let drawn = format!(", {}, 1, {}, 0)", 3 * (tile.count - 1), 3 * tile.first);
        assert!(two[1].ends_with(&drawn), "{} and not {drawn}", two[1]);
    }
    assert_eq!(command(&all[to]), "vkCmdNextSubpass");
}

/// Whatever safe code can write into a frame with roads: what does not fit is refused before the driver hears of
/// it.
#[test]
fn e2e_a_frame_with_roads_that_does_not_fit_is_refused() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let [with, without] = with_and_without_roads();
    let good = &frame_of(&norway(0, size), Some(with), WITH_ROADS);
    let corners = with.corners.words().len() as u32;
    // The same frame with other roads, and a globe that shows roads or not.
    let rebuilt = |roads: Vec<TileDraw>, shows: u32| {
        let mut frame = Frame::new();
        (frame.target, frame.land) = (good.target, good.land);
        good.tiles_of(Layer::Land).iter().for_each(|tile| frame.push_tile_of(Layer::Land, *tile).unwrap());
        for line in RIVERS_AND_BORDERS {
            good.lines_of(line).iter().for_each(|tile| frame.push_line(line, *tile).unwrap());
        }
        roads.iter().for_each(|tile| frame.push_line(Line::Roads, *tile).unwrap());
        let mut packet = good.packets()[0];
        packet.key.spec[ROADS] = shows;
        frame.push(packet).unwrap();
        frame
    };
    let roads = good.lines_of(Line::Roads).to_vec();
    let edited = |edit: &dyn Fn(&mut TileDraw)| {
        let mut roads = roads.clone();
        edit(roads.last_mut().unwrap());
        rebuilt(roads, 1)
    };
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_land(Some(&with.corners)).unwrap();
    eng.render(&rebuilt(roads.clone(), 1)).unwrap();
    let right = eng.pixels().to_vec();
    eng.render(&rebuilt(Vec::new(), 0)).unwrap();
    let settled = eng.gpu_stats();
    let refused = |frame: &Frame, eng: &mut Engine, what: &str| {
        let mut error = None;
        let sent = calls(|| error = eng.render(frame).err());
        assert_eq!(sent, [], "{what} reached the driver: {error:?}");
        assert!(matches!(error, Some(GpuError::InvalidArgument(_))), "{what}: {error:?}");
    };
    for (what, frame) in [
        ("a road that ends behind the last corner", edited(&|tile| tile.count = corners - tile.first + 1)),
        ("a road without an edge", edited(&|tile| tile.count = 1)),
        ("roads, and a globe that shows none", rebuilt(roads.clone(), 0)),
        ("a globe with roads, and none", rebuilt(Vec::new(), 1)),
        ("roads that are 2", rebuilt(roads.clone(), 2)),
    ] {
        refused(&frame, &mut eng, what);
    }
    eng.render(good).unwrap();
    assert!(eng.pixels() == &right[..], "another picture after frames that were refused");
    assert_eq!(eng.gpu_stats(), settled);
    // Rivers and borders are no roads: a land that has only those has no room for others in its image.
    eng.set_land(Some(&without.corners)).unwrap();
    let mut frame = frame_of(&norway(0, size), Some(without), WITH_ALL);
    eng.render(&frame).unwrap();
    let one = frame.lines_of(Line::Rivers)[0];
    frame.push_line(Line::Roads, one).unwrap();
    refused(&frame, &mut eng, "roads on a land without any, which the globe does not know of");
    let mut packet = frame.packets()[0];
    packet.key.spec[ROADS] = 1;
    let mut other = Frame::new();
    (other.target, other.land) = (frame.target, frame.land);
    frame.tiles_of(Layer::Land).iter().for_each(|tile| other.push_tile_of(Layer::Land, *tile).unwrap());
    for line in Line::ALL {
        frame.lines_of(line).iter().for_each(|tile| other.push_line(line, *tile).unwrap());
    }
    other.push(packet).unwrap();
    refused(&other, &mut eng, "roads on a land without any");
}

/// Every call that a land with roads consists of fails once.
#[test]
fn e2e_land_with_roads_that_fails_anywhere_leaves_nothing_behind() {
    fails_anywhere(Simple::with_roads());
}

#[test]
fn e2e_land_with_roads_moves_to_a_surface_of_another_format() {
    moves_to_another_format(Simple::with_roads());
}
