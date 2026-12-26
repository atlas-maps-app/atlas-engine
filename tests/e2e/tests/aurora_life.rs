//! What an image of the aurora costs an engine (`atlas_globe::aurora`), that nothing of it is there
//! without an aurora, and that it comes through whatever happens to an engine. (What it looks like
//! is what `aurora_image.rs` is about.)
#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::change_surface_capabilities;
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{Engine, FRAMES_IN_FLIGHT, GpuError, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_globe::aurora::image_for;
use atlas_math::{DQuat, DVec3};
use atlas_measure::{AllocScope, FrameStats, heap_tracking_active};
use atlas_vk::*;
use e2e::failing::{command, fail_each_call};
use e2e::land::World;
use e2e::life::{SDR, few_hills, few_stars, live, shown_as, told, viewport};
use e2e::northern_lights::{AIRLESS, NIGHT, PHONE, Place};
use e2e::{Rng, decode_rgb8, engine, gpu_lock, surface_engine};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// The same without an aurora, and with one that every pixel works out.
const DARK: Features = NIGHT.without(Features::AURORA);
const EVERY_PIXEL: Features = NIGHT.without(Features::AIR_TABLE).without(Features::AURORA_IMAGE);
const SKY: Sky = Sky { kp: 5.0, seconds: 40.0 };

/// Northern lights at the edge of the Earth, from low orbit. Every `step` from another place.
fn lights(step: u32, size: (u32, u32)) -> View {
    Place { height: 400.0e3 + 1000.0 * f64::from(step), colat: 45.0, aside: 0.0, above: 0.02 }.view(size, PHONE)
}

fn fill(frame: &mut Frame, view: &View, world: Option<&World>, features: Features) {
    let stars = features.contains(Features::STARS).then(|| (few_stars(), DQuat::IDENTITY));
    let relief = if features.contains(Features::RELIEF) { atlas_relief::side(few_hills().levels()) } else { 0 };
    let moon = Some(view.sun_dir * -384_400.0e3);
    let scene = Scene { sky: SKY, land: world.map(|world| &world.land), moon, stars, relief, ..Scene::default() };
    build_frame_with(frame, view, &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
}

fn frame_of(view: &View, world: Option<&World>, features: Features) -> Frame {
    let mut frame = Frame::new();
    fill(&mut frame, view, world, features);
    frame
}

/// Memory for an image with half the width and height of the picture, and in each picture one draw
/// to as much of it as is needed, and 80 bytes that say how. No picture after the first allocates
/// or makes anything.
#[test]
fn e2e_an_image_of_the_aurora_costs_what_it_says() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let size = (640, 360);
    let mut eng = engine(size.0, size.1, SDR);
    let mut frame = Frame::new();
    let mut view = lights(0, size);
    fill(&mut frame, &view, None, DARK);
    eng.render(&frame).unwrap();
    let (plain, without) = (eng.render(&frame).unwrap(), live(&eng));
    fill(&mut frame, &view, None, NIGHT);
    let drawn = frame.aurora.expect("an image").size;
    // Two programs: what fills the image, and the globe's that reads it.
    assert_eq!(eng.render(&frame).unwrap().pipelines_created, 2);
    let with = live(&eng);
    let [width, height] = image_for(size.0, size.1).map(u64::from);
    assert_eq!([width, height], [322, 182]);
    let bytes = with.live_bytes - without.live_bytes;
    assert!((8 * width * height..8 * width * height + 64 * 1024).contains(&bytes), "{bytes} bytes");
    assert_eq!(with.live_allocations - without.live_allocations, 1);
    // The image, how it is looked at, what is drawn to, and the pass that does.
    assert_eq!(with.live_objects - without.live_objects, 4 + 2);

    let counts = |s: &FrameStats| {
        let numbers = [s.passes, s.draw_calls, s.vertices, s.pipeline_binds, s.push_constant_bytes].map(u64::from);
        numbers.into_iter().chain([s.shaded_pixels]).collect::<Vec<_>>()
    };
    // (Nothing of the Earth's air is another one for somebody who turns.)
    for step in 0..100 {
        view.camera.orient = view.camera.orient.mul(DQuat::from_axis_angle(DVec3::Z, 0.01));
        let scope = AllocScope::begin();
        fill(&mut frame, &view, None, NIGHT);
        let stats = eng.render(&frame).unwrap();
        assert_eq!((stats.heap_allocs, scope.allocs(), stats.upload_bytes, stats.pipelines_created), (0, 0, 0, 0));
        assert_eq!(live(&eng), with, "something was made that stayed");
        let more: Vec<_> = counts(&stats).iter().zip(counts(&plain)).map(|(with, without)| with - without).collect();
        assert_eq!(more, [1, 1, 3, 1, 80, u64::from(drawn[0]) * u64::from(drawn[1])], "step {step}");
    }
    // Here a texel is as wide as nine pixels, for the farthest curtains are 3,500 km away.
    assert_eq!(drawn, [size.0, size.1].map(|side| (f64::from(side) / 8.9) as u32 + 2));
}

/// Without air there is no table of it either: nothing is made and nothing is drawn but the image and what
/// belongs to that. A table comes with the first picture that has air, and the image stays as it is.
#[test]
fn e2e_without_air_an_image_of_the_aurora_costs_no_table() {
    let _gpu = gpu_lock();
    let size = (640, 360);
    let mut eng = engine(size.0, size.1, SDR);
    let view = lights(0, size);
    let of = |features| frame_of(&view, None, features);
    eng.render(&of(Features::NONE)).unwrap();
    let (plain, without) = (eng.render(&of(Features::NONE)).unwrap(), live(&eng));
    let journal = journal::record();
    // What fills the image, and the globe's that reads it.
    assert_eq!(eng.render(&of(AIRLESS)).unwrap().pipelines_created, 2);
    let calls = journal.take();
    let made = |name: &str| calls.iter().filter(|line| command(line) == name).count();
    assert_eq!(["vkCreateImage", "vkCreateRenderPass", "vkCreateFramebuffer", "vkUpdateDescriptorSets"].map(made), [1; 4]);
    let with = live(&eng);
    assert_eq!(with.live_allocations - without.live_allocations, 1);
    // The image, how it is looked at, what is drawn to, and the pass that does. How it is read between its texels, of which kind the
    // sets are that lead to it, and of which those that a program does not have, and a pool of them. Where the globe's program finds
    // it, and both programs.
    assert_eq!(with.live_objects - without.live_objects, 4 + 1 + 2 + 1 + 1 + 2);
    let stats = eng.render(&of(AIRLESS)).unwrap();
    assert_eq!((stats.passes, stats.draw_calls, stats.pipelines_created), (plain.passes + 1, plain.draw_calls + 1, 0));
    assert_eq!(live(&eng), with);

    // Then there is air: three images more, what fills them, and another program of the globe's.
    assert_eq!(eng.render(&of(NIGHT)).unwrap().pipelines_created, 2);
    assert_eq!(live(&eng).live_allocations - with.live_allocations, 3);
}

/// Of the sets that lead to the image one is for a picture that reads nothing but that. It is written when the first such picture comes, and
/// again when the picture has got another size, for then there is another image. Nothing is written that a frame in flight may still
/// read.
#[test]
fn e2e_a_picture_finds_the_image_of_the_aurora_beside_a_table_or_alone() {
    let _gpu = gpu_lock();
    let (size, smaller) = ((640, 360), (320, 180));
    // Which set each of these pictures finds, and which ones are written. (They are numbered as they are met.)
    let sets_of = |pictures: &[(Features, (u32, u32))]| {
        let mut eng = engine(size.0, size.1, SDR);
        let journal = journal::record();
        for (features, size) in pictures {
            // (Every new size begins with a new image, and so does the same one once more.)
            if eng.size() != *size {
                eng.resize(size.0, size.1).unwrap();
            }
            eng.render(&frame_of(&lights(0, *size), None, *features)).unwrap();
        }
        let calls = journal.take();
        ["vkCmdBindDescriptorSets", "vkUpdateDescriptorSets"].map(|name| -> String {
            let set = |line: &String| line.split_once("VkDescriptorSet#").expect("a set").1.split([',', ']']).next().unwrap().to_string();
            calls.iter().filter(|line| command(line) == name).map(set).collect::<Vec<_>>().join(" ")
        })
    };
    let moonlit = NIGHT.with(Features::MOON);
    let all = [AIRLESS, NIGHT, moonlit, AIRLESS, DARK, AIRLESS].map(|features| (features, size));
    assert_eq!(sets_of(&all), ["1 3 5 1 2 1", "1 2 3 4 5"]);
    let another_size = [(NIGHT, size), (AIRLESS, size), (AIRLESS, smaller), (AIRLESS, smaller), (NIGHT, smaller)];
    assert_eq!(sets_of(&another_size), ["2 3 3 3 2", "1 2 3 2 3"]);
    // Whoever never has a picture without air has no use for it.
    let with_air = [NIGHT, moonlit, NIGHT].map(|features| (features, size));
    assert_eq!(sets_of(&with_air), ["2 4 2", "1 2 3 4"]);
}

/// Rule 6 for the image: where there is no aurora, or it is off, or none in sight, or what comes out of
/// tables and images is off, or where a pixel is so wide that every one works out its own, it is as if there had
/// never been an image: in what a frame consists of, in every word that the driver is told, and in
/// the picture.
///
/// (Here stood "without air" with a table asked for: an image needed one until 2026-12-25. Since then lights come out of the image
/// without air, too, because a phone's GPU was seen to draw those wrongly that every pixel works out (docs/DRIVERS.md). What there is
/// then is what `e2e_without_air_an_image_of_the_aurora_costs_no_table` says.)
#[test]
fn e2e_without_northern_lights_there_is_no_image_of_them() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let [mut eng, mut innocent] = [0; 2].map(|_| engine(size.0, size.1, SDR));
    let world = World::with_lines();
    for eng in [&mut eng, &mut innocent] {
        eng.set_land(Some(&world.corners)).unwrap();
    }
    let at_night = lights(0, size);
    let by_day = View { sun_dir: at_night.camera.pos.normalize(), exposure: 1.0, ..at_night };
    let in_the_tropics = Place { height: 400.0e3, colat: 90.0, aside: 0.0, above: 0.02 }.view(size, PHONE);
    let wide = Place { height: 400.0e3, colat: 45.0, aside: 0.0, above: 0.02 }.view(size, 3.0e-3);
    let far = Place { height: 30_000.0e3, colat: 45.0, aside: 0.0, above: -0.1 }.view(size, PHONE);
    eng.render(&frame_of(&at_night, Some(world), NIGHT)).unwrap();
    for (what, view, features, is_there) in [
        ("off", at_night, DARK, false),
        ("without a table", at_night, EVERY_PIXEL, true),
        ("without air or an image", at_night, Features::AURORA, true),
        ("by day", by_day, NIGHT, false),
        ("in the tropics", in_the_tropics, NIGHT, false),
        ("through a wide lens", wide, NIGHT, true),
        ("from far away", far, NIGHT, true),
    ] {
        for world in [None, Some(world)] {
            let features = if world.is_some() { features.with(Features::LAND) } else { features };
            let frame = frame_of(&view, world, features);
            assert_eq!(frame.aurora, None, "{what}");
            let key = &frame.packets()[0].key;
            assert!(!atlas_globe::reads_aurora(key) && key.spec[5] == u32::from(is_there), "{what}: {key:?}");
            // (The first time a program is made. And a table is filled when it has been filled for
            // somebody else.)
            for eng in [&mut eng, &mut innocent] {
                eng.render(&frame).unwrap();
            }
            assert_eq!(told(&mut innocent, &frame), told(&mut eng, &frame), "{what}");
            assert!(innocent.pixels() == eng.pixels(), "{what}: another picture");
        }
    }
    let more = live(&eng).live_allocations - live(&innocent).live_allocations;
    assert_eq!(more, 1, "one of them has had an image");
}

/// There is one aurora for all tiers, in motion and at rest: how fine the image is goes by the
/// place and by the lens. (So nothing leaps when a finger lets go.) And with it there is one
/// program for all of a flight: with a table of the air a tier says nothing else.
#[test]
fn e2e_every_tier_has_the_same_northern_lights() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let mut eng = engine(size.0, size.1, SDR);
    let view = lights(0, size);
    let scene = Scene { sky: SKY, ..Scene::default() };
    let mut pictures = Vec::new();
    for tier in 0..=atlas_globe::MAX_TIER {
        let mut frame = Frame::new();
        build_frame_with(&mut frame, &view, &scene, &Settings { features: NIGHT, tier, output: SDR }).unwrap();
        let made = eng.render(&frame).unwrap().pipelines_created;
        assert_eq!(made, if tier == 0 { 3 } else { 0 }, "tier {tier}: the table's, the image's, and the globe's");
        pictures.push((frame.aurora, frame.packets()[0], eng.pixels().to_vec()));
    }
    assert!(pictures.iter().all(|picture| picture.0.is_some() && *picture == pictures[0]));
}

/// The pass that fills the image comes right before that of the picture, behind those of the
/// tables. The globe's program finds it in the fourth set, with the tables: that is another set
/// than without it. All else is as it is without an aurora.
#[test]
fn e2e_a_frame_with_an_image_of_the_aurora_is_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    const STAGES: VkFlags = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
    const GRAPHICS: VkFlags = VK_PIPELINE_BIND_POINT_GRAPHICS;
    // What a line says, without which object of a kind it is about: those are numbered as they are
    // met.
    let kinds = |lines: Vec<String>| -> Vec<String> {
        let without_number = |line: &String| {
            let mut parts = line.split('#');
            let begin = parts.next().unwrap_or("").to_string();
            parts.fold(begin, |text, part| text + "#" + part.trim_start_matches(|c: char| c.is_ascii_digit()))
        };
        lines.iter().map(without_number).collect()
    };
    for moon in [Features::NONE, Features::MOON] {
        let mut eng = engine(size.0, size.1, SDR);
        let [dark, lit] = [DARK, NIGHT].map(|features| frame_of(&lights(0, size), None, features.with(moon)));
        assert_eq!(dark.moon_air.is_some(), moon == Features::MOON);
        // (The first time programs are made.)
        for frame in [&dark, &lit] {
            eng.render(frame).unwrap();
        }
        let [plain, with] = [&dark, &lit].map(|frame| kinds(told(&mut eng, frame)));
        let [width, height] = lit.aurora.expect("an image").size;
        let area = format!("VkRect2D {{ offset: VkOffset2D {{ x: 0, y: 0 }}, extent: VkExtent2D {{ width: {width}, height: {height} }} }}");
        let pass = "VkRenderPassBeginInfo { renderPass: VkRenderPass#, framebuffer: VkFramebuffer#, renderArea:";
        let fills = [
            format!(
                "vkCmdBeginRenderPass(VkCommandBuffer#, {pass} {area}, clearValueCount: 0, pClearValues: null }}, {VK_SUBPASS_CONTENTS_INLINE})"
            ),
            viewport("VkCommandBuffer#", [0, 0], [width, height]),
            format!("vkCmdSetScissor(VkCommandBuffer#, 0, 1, [{area}])"),
            format!("vkCmdBindPipeline(VkCommandBuffer#, {GRAPHICS}, VkPipeline#)"),
            format!("vkCmdPushConstants(VkCommandBuffer#, VkPipelineLayout#, {STAGES}, 0, 80, data)"),
            "vkCmdDraw(VkCommandBuffer#, 3, 1, 0, 0)".to_string(),
            "vkCmdEndRenderPass(VkCommandBuffer#)".to_string(),
        ];
        let at = plain.iter().position(|line| command(line) == "vkCmdBeginRenderPass").expect("a pass");
        assert_eq!(with[at..at + fills.len()], fills);
        assert_eq!([&with[..at], &with[at + fills.len()..]].concat(), plain);
    }
    // Of the sets there are four: with one table or two, and with the image or not. One that a
    // frame in flight may still read is never written again.
    let mut eng = engine(size.0, size.1, SDR);
    let journal = journal::record();
    for features in [DARK, NIGHT, DARK.with(Features::MOON), NIGHT.with(Features::MOON), NIGHT, DARK] {
        eng.render(&frame_of(&lights(0, size), None, features)).unwrap();
    }
    let calls = journal.take();
    let of = |name: &str| calls.iter().filter(|line| command(line) == name).cloned().collect::<Vec<_>>();
    let set = |line: &String| line.split_once("VkDescriptorSet#").expect("a set").1.split([',', ']']).next().unwrap().to_string();
    let bound: Vec<String> = of("vkCmdBindDescriptorSets").iter().map(set).collect();
    let written: Vec<String> = of("vkUpdateDescriptorSets").iter().map(set).collect();
    // (They are numbered as they are met here.)
    assert_eq!(bound, ["1", "2", "3", "4", "2", "1"], "with the image it is another set, and with another table, too");
    assert_eq!(written, ["1", "2", "3", "4"], "each is written once, before it is read");
}

/// What it is made of, call by call: an image of the same kind as those of the table and with as
/// many texels as a picture of this size may need, and a pass like the table's, which has whoever
/// fills it wait for those who read it, and those for who fills it.
#[test]
fn e2e_an_image_of_the_aurora_is_made_of_these_objects() {
    let _gpu = gpu_lock();
    let size = (321, 200);
    let mut eng = engine(size.0, size.1, SDR);
    let journal = journal::record();
    let [first, second] = [DARK, NIGHT].map(|features| {
        eng.render(&frame_of(&lights(0, size), None, features)).unwrap();
        journal.take()
    });
    let of = |calls: &[String], name: &str| calls.iter().filter(|line| command(line) == name).cloned().collect::<Vec<_>>();
    let [table, image] = [&first, &second].map(|calls| of(calls, "vkCreateImage"));
    let [image] = &image[..] else { panic!("one image: {image:?}") };
    assert_eq!(*image, table[0].replace("width: 64, height: 96,", "width: 162, height: 102,"));
    let [table, pass] = [&first, &second].map(|calls| of(calls, "vkCreateRenderPass"));
    let ([table], [pass]) = (&table[..], &pass[..]) else { panic!("one pass each: {table:?}, {pass:?}") };
    let waits = |pass: &str| pass.split_once("pDependencies: ").expect("what waits for what").1.to_string();
    assert_eq!(waits(pass), waits(table));
    assert!(pass.contains("attachmentCount: 1,") && pass.contains("colorAttachmentCount: 1,"), "{pass}");
    for (name, count) in [
        ("vkCreateFramebuffer", 1),
        ("vkCreateImageView", 1),
        ("vkAllocateMemory", 1),
        ("vkUpdateDescriptorSets", 1),
        ("vkCreateGraphicsPipelines", 2),
        ("vkCreateSampler", 0),
        ("vkCreateDescriptorPool", 0),
        ("vkCreateDescriptorSetLayout", 0),
        ("vkCreatePipelineLayout", 0),
    ] {
        assert_eq!(of(&second, name).len(), count, "{name}");
    }
}

/// Every call that it consists of fails once, in the first picture with an aurora: with a table
/// there already, and without, and without any air. Nothing of it is left behind, and the engine says that it was the
/// table, or what belongs to it: a picture without one comes all the same, with an aurora that
/// every pixel works out, and when nothing fails any more the one with an image.
#[test]
fn e2e_an_image_of_the_aurora_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    for (before, plain, after, programs) in
        [(DARK, EVERY_PIXEL, NIGHT, 2), (EVERY_PIXEL, EVERY_PIXEL, NIGHT, 3), (Features::NONE, Features::AURORA, AIRLESS, 2)]
    {
        let [first, plain, frame] = [before, plain, after].map(|features| frame_of(&lights(0, size), None, features));
        assert!(frame.aurora.is_some());
        let (right, went_on) = (RefCell::new(Vec::new()), Cell::new(0));
        let failed = fail_each_call("the first picture with an image of the aurora", |journal, failing| {
            let mut eng = engine(size.0, size.1, SDR);
            eng.render(&first).unwrap();
            let there = live(&eng);
            let begin = journal.take();
            let drawn = eng.render(&frame);
            let calls = [begin, journal.take()];
            match failing {
                None => {
                    assert_eq!(drawn.map(|stats| stats.pipelines_created), Ok(programs));
                    right.replace(eng.pixels().to_vec());
                }
                Some(line) if eng.lacks_table() => {
                    assert!(drawn.is_err(), "{line}: that was no error");
                    // (What was made of it before that, and is whole, stays for the next try: at
                    // most the table, and the image's pass and itself.)
                    assert!(live(&eng).live_allocations <= there.live_allocations + 4, "{line}");
                    eng.render(&plain).unwrap();
                    assert!(!eng.lacks_table(), "{line}");
                    eng.render(&frame).unwrap();
                    assert!(eng.pixels() == &right.borrow()[..], "{line}: another picture with an image that came late");
                    went_on.set(went_on.get() + 1);
                }
                Some(line) => {
                    assert!(drawn.is_err(), "went on without {line}");
                    assert_eq!(eng.render(&plain).err(), Some(GpuError::Failed), "{line}");
                }
            }
            calls
        });
        // The image, its memory (which is bound to it), its view, what the pass draws to, and the
        // pass, and three calls for the program that fills it. And three more for the one that
        // reads it.
        assert!(failed >= 8 + 3 && went_on.get() >= 8, "{failed} calls were made to fail, and {} were not the end", went_on.get());
    }
}

/// When the picture gets another size the image goes, and comes back with the next aurora: as large
/// as it would be in an engine that has never had another size. The program that fills it stays. So
/// does everything in a window.
#[test]
fn e2e_an_image_of_the_aurora_follows_the_size_of_the_picture() {
    let _gpu = gpu_lock();
    let sizes = [(320, 200), (200, 320), (640, 100), (320, 200)];
    let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
    eng.render(&frame_of(&lights(0, sizes[0]), None, NIGHT)).unwrap();
    for size in sizes {
        let without = {
            eng.resize(size.0, size.1).unwrap();
            live(&eng).live_allocations
        };
        let frame = frame_of(&lights(0, size), None, NIGHT);
        let stats = eng.render(&frame).unwrap();
        let mut other = engine(size.0, size.1, SDR);
        other.render(&frame).unwrap();
        assert_eq!(stats.pipelines_created, 0, "{size:?}");
        assert!(eng.pixels() == other.pixels(), "{size:?}: another picture");
        assert_eq!(live(&eng), live(&other), "{size:?}");
        // (The same size once more changes nothing.)
        let is_new = u32::from(size != sizes[0] || without != live(&other).live_allocations);
        assert_eq!(
            live(&eng).live_allocations - without,
            is_new,
            "{size:?}: there is one image at a time, and one while there is an aurora"
        );
    }

    static WIDTH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(320);
    let width = || WIDTH.load(std::sync::atomic::Ordering::Relaxed);
    let _size = change_surface_capabilities(move |c| c.currentExtent = VkExtent2D { width: width(), height: 200 });
    let mut window = surface_engine(320, 200, SDR);
    for wide in [320, 400, 240] {
        WIDTH.store(wide, std::sync::atomic::Ordering::Relaxed);
        window.resize(wide, 200).unwrap();
        // (The first one makes the swapchain anew, if it has another size.)
        window.render(&frame_of(&lights(0, (wide, 200)), None, NIGHT)).unwrap();
        let mut other = engine(wide, 200, SDR);
        other.render(&frame_of(&lights(0, (wide, 200)), None, NIGHT)).unwrap();
        let shown = shown_as(&mut window, |_| frame_of(&lights(0, (wide, 200)), None, NIGHT));
        assert!(shown == decode_rgb8(other.pixel_layout(), other.pixels()), "a window {wide} wide");
    }
}

/// In a window a picture is drawn while the one before is on its way, and each of them fills the
/// image anew. There is one for all, so every picture has to wait until the one before has read it.
/// So it is without air, where the picture finds the image and no table, and when the air comes or goes between two pictures.
/// (As with the table, it is `…_is_made_of_these_objects` that holds the words for that.)
#[test]
fn e2e_pictures_on_their_way_share_an_image_of_the_aurora() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let size = (160, 120);
    let (mut window, mut alone) = (surface_engine(size.0, size.1, SDR), engine(size.0, size.1, SDR));
    // (Three of a kind, and then the other one. So half of the changes come while the picture before is on its way.)
    for step in 0..9 * FRAMES_IN_FLIGHT as u32 {
        let (features, passes) = if step / 3 % 2 == 0 { (NIGHT, 3) } else { (AIRLESS, 2) };
        let picture = || frame_of(&lights(100 * step, size), None, features);
        alone.render(&picture()).unwrap();
        // (Nobody looks at every second one, so that it is still on its way when the next one
        // comes.)
        if step % 2 == 0 {
            let stats = window.render(&picture()).unwrap();
            assert_eq!((stats.presents, stats.passes), (1, passes), "picture {step}");
        } else {
            let shown = shown_as(&mut window, |_| picture());
            assert!(shown == decode_rgb8(alone.pixel_layout(), alone.pixels()), "picture {step}");
        }
    }
}

/// Land, stars, relief and the Moon come and go, the picture gets another size, and there are
/// northern lights or not, out of an image or not, with air or without, in any order: every picture is the one that an
/// engine draws that has never had anything else.
#[test]
fn e2e_an_image_of_the_aurora_comes_and_goes_with_all_else_in_any_order() {
    let _gpu = gpu_lock();
    let sizes = [(160, 120), (200, 90)];
    let world = World::with_lines();
    let give = |eng: &mut Engine, part: usize, to: usize| match part {
        0 => eng.set_land((to > 0).then_some(&world.corners)).unwrap(),
        1 => eng.set_stars((to > 0).then(few_stars)).unwrap(),
        2 if to > 0 => few_hills().given_to(eng),
        2 => eng.set_relief(None).unwrap(),
        3 => eng.resize(sizes[to].0, sizes[to].1).unwrap(),
        _ => {}
    };
    let picture = |eng: &mut Engine, [land, star, hills, size, air, moon]: [usize; 6]| {
        let on = |part: Features, is_on: usize| if is_on > 0 { part } else { Features::NONE };
        let features =
            [DARK, EVERY_PIXEL, NIGHT, AIRLESS][air].with(on(Features::MOON, moon)).with(on(Features::LAND.with(Features::RIVERS), land));
        let features = features.with(on(Features::STARS, star)).with(on(Features::RELIEF, hills));
        eng.render(&frame_of(&lights(0, sizes[size]), (land > 0).then_some(world), features)).unwrap();
        eng.pixels().to_vec()
    };
    let mut right = BTreeMap::new();
    let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
    let (mut now, mut rng) = ([0; 6], Rng(0x6175_726f));
    for step in 0..400 {
        let part = (rng.next_u64() % 6) as usize;
        now[part] = (rng.next_u64() % [2, 2, 2, 2, 4, 2][part]) as usize;
        give(&mut eng, part, now[part]);
        let expected = right.entry(now).or_insert_with(|| {
            let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
            (0..6).for_each(|part| give(&mut eng, part, now[part]));
            picture(&mut eng, now)
        });
        // (Now and then two changes follow each other without a picture in between.)
        if step % 5 != 0 {
            assert!(picture(&mut eng, now) == *expected, "step {step}: another picture of {now:?}");
        }
    }
    assert!(right.len() > 60, "only {} of them have been there", right.len());
}

/// Linear light and what a display gets differ in what is made of it, and not in the aurora: it is
/// as bright in all four outputs, and nowhere has a texel more light than a half float holds.
#[test]
fn e2e_the_strongest_northern_lights_fit_into_the_image() {
    let _gpu = gpu_lock();
    let size = (480, 300);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    let mut most = 0.0f64;
    for (n, height) in [5.0e3, 100.0e3, 400.0e3, 1_500.0e3, 6_000.0e3].into_iter().enumerate() {
        let view = Place { height, colat: 40.0, aside: 0.4, above: 0.01 }.view(size, PHONE);
        let scene = Scene { sky: Sky { kp: 9.0, seconds: 100.0 * n as f64 }, ..Scene::default() };
        let mut frame = Frame::new();
        build_frame_with(&mut frame, &view, &scene, &Settings { features: NIGHT, tier: 0, output: OutputMode::LinearHdr }).unwrap();
        assert!(frame.aurora.is_some(), "from {height} m");
        eng.render(&frame).unwrap();
        let light = e2e::northern_lights::light(&eng);
        assert!(light.iter().all(|p| p.iter().all(|c| c.is_finite())), "from {height} m");
        // In kilorayleighs of the curtains, by their green.
        let kilorayleigh = f64::from(view.exposure) * e2e::aurora_reference::curtain()[1];
        most = light.iter().map(|p| p[1] / kilorayleigh).fold(most, f64::max);
    }
    println!("{most:.0} kR at most");
    // (Nowhere are they brighter than 21,000 kR: that is 240 times an average stretch of the oval,
    // atlas_globe::look.)
    assert!((3_000.0..21_400.0).contains(&most), "{most:.0} kR, and an image holds 65,504");
}
