//! What a table of the air costs an engine (`atlas_globe::air`), and that for the light of the Moon, that nothing of either is
//! there without it, and that they come through whatever happens to an engine. (What they look like is what
//! `air_table.rs` is about.)
#![forbid(unsafe_code)]

use atlas_engine::vulkan_trace::answers::change_surface_capabilities;
use atlas_engine::vulkan_trace::journal;
use atlas_engine::{Engine, FRAMES_IN_FLIGHT, GpuError, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, View};
use atlas_globe::air;
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_math::{DQuat, DVec3};
use atlas_measure::{AllocScope, FrameStats, heap_tracking_active};
use atlas_vk::*;
use e2e::failing::{command, fail_each_call};
use e2e::land::World;
use e2e::life::{SDR, Simple, fails_anywhere, fails_in_a_window, few_hills, few_stars, live, moves_to_another_format, norway, shown_as};
use e2e::lines::LINES;
use e2e::{Rng, decode_rgb8, engine, gpu_lock, surface_engine};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

const AIR: Features = Features::ATMOSPHERE;
const TABLE: Features = AIR.with(Features::AIR_TABLE);
/// By night there is another one, for the light of the Moon.
const BOTH: Features = TABLE.with(Features::MOON);
/// Its texels, and how many bytes they have in each of its three images.
const TEXELS: u64 = 64 * 96;
const IMAGE: u64 = TEXELS * 8;

/// Puts all that there is into a frame, as far as `features` say so. The Moon is opposite to the sun.
fn fill(frame: &mut Frame, view: &View, world: Option<&World>, features: Features) {
    let stars = features.contains(Features::STARS).then(|| (few_stars(), DQuat::IDENTITY));
    let scene = Scene { land: world.map(|world| &world.land), moon: Some(view.sun_dir * -384_400.0e3), stars, ..Scene::default() };
    build_frame_with(frame, view, &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
}

/// The coast of Norway at midnight.
fn midnight(step: u32, size: (u32, u32)) -> View {
    let day = norway(step, size);
    View { sun_dir: -day.sun_dir, exposure: NIGHT_EXPOSURE, ..day }
}

fn frame_of(view: &View, world: Option<&World>, features: Features) -> Frame {
    let mut frame = Frame::new();
    fill(&mut frame, view, world, features);
    frame
}

/// Memory once and for all, for the three images. A draw to them, and 32 bytes that say from what, for a picture from
/// another place or under another sun, and nothing for one in another direction. No picture after the first allocates or
/// makes anything. By moonlight it is all of that twice, but for the program that fills them.
#[test]
fn e2e_a_table_costs_what_it_says() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    assert_eq!(u64::from(air::SIZE[0]) * u64::from(air::SIZE[1]), TEXELS);
    let size = (640, 360);
    let mut eng = engine(size.0, size.1, SDR);
    let mut frame = Frame::new();
    // Three images and how they are looked at, and what the pass draws to.
    let table = 2 * 3 + 1;
    // How many tables, and what else is made for the first: the pass, how all of them are read between their texels,
    // of which kind the sets are that lead to them, and of which those that a program does not have, and a pool of them; where the
    // globe's program finds them, and the program that fills them. The globe has another program every time.
    for (view, moon, tables, more, programs) in
        [(norway(0, size), Features::NONE, 1, table + 1 + 1 + 2 + 1 + 2, 2), (midnight(0, size), Features::MOON, 2, table, 1)]
    {
        fill(&mut frame, &view, None, AIR.with(moon));
        eng.render(&frame).unwrap();
        let (plain, without) = (eng.render(&frame).unwrap(), live(&eng));
        fill(&mut frame, &view, None, TABLE.with(moon));
        assert_eq!(eng.render(&frame).unwrap().pipelines_created, programs, "{tables} tables");
        let with = live(&eng);
        // Drivers may round each of them up.
        let bytes = with.live_bytes - without.live_bytes;
        assert!((3 * IMAGE..3 * (IMAGE + 64 * 1024)).contains(&bytes), "{bytes} bytes for another table, there are {tables}");
        assert_eq!(with.live_allocations - without.live_allocations, 3, "{tables} tables");
        assert_eq!(with.live_objects - without.live_objects, more + 1, "{tables} tables");

        let counts = |s: &FrameStats| {
            let numbers = [s.passes, s.draw_calls, s.vertices, s.pipeline_binds, s.push_constant_bytes].map(u64::from);
            numbers.into_iter().chain([s.shaded_pixels]).collect::<Vec<_>>()
        };
        let mut turned = view;
        let mut render = |view: &View| {
            let scope = AllocScope::begin();
            fill(&mut frame, view, None, TABLE.with(moon));
            let stats = eng.render(&frame).unwrap();
            assert_eq!((stats.heap_allocs, scope.allocs(), stats.upload_bytes, stats.pipelines_created), (0, 0, 0, 0));
            assert_eq!(live(&eng), with, "something was made that stayed");
            counts(&stats).iter().zip(counts(&plain)).map(|(with, without)| with - without).collect::<Vec<_>>()
        };
        for step in 0..100 {
            turned.camera.orient = turned.camera.orient.mul(DQuat::from_axis_angle(DVec3::Y, 0.01));
            assert_eq!(render(&turned), [0; 6], "step {step}, in another direction, {tables} tables");
            turned.camera.pos += DVec3::new(10.0, 0.0, 0.0);
            let filled = [1, 1, 3, 1, 32, TEXELS].map(|number| tables * number);
            assert_eq!(render(&turned), filled, "step {step}, from another place, {tables} tables");
        }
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

/// Rule 6 for the table: where it is off, or there is no air, it is as if there had never been one, in what a frame consists
/// of, in every word that the driver is told, and in the picture.
#[test]
fn e2e_a_table_that_is_off_is_not_there() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let [mut eng, mut innocent] = [0; 2].map(|_| engine(size.0, size.1, SDR));
    let world = World::with_lines();
    for eng in [&mut eng, &mut innocent] {
        eng.set_land(Some(&world.corners)).unwrap();
    }
    let view = norway(0, size);
    for (what, world, features) in
        [("nothing", None, Features::NONE), ("a graticule", None, Features::GRATICULE), ("land and lines", Some(world), LINES)]
    {
        // Without air nobody asks for it, ...
        let (off, no_air) = (frame_of(&view, world, features), frame_of(&view, world, features.with(Features::AIR_TABLE)));
        assert_eq!((off.packets(), off.air), (no_air.packets(), no_air.air), "{what}");
        assert_eq!(off.air, None);
        // ... and with air there is a switch.
        let (off, on) = (frame_of(&view, world, features.with(AIR)), frame_of(&view, world, features.with(TABLE)));
        assert!(off.air.is_none() && on.air.is_some(), "{what}");
        // (The first time a program is made.)
        innocent.render(&off).unwrap();
        eng.render(&on).unwrap();
        eng.render(&off).unwrap();
        assert_eq!(live(&eng).live_allocations - live(&innocent).live_allocations, 3, "{what}: one of them has had a table");
        assert_eq!(told(&mut innocent, &off), told(&mut eng, &off), "{what}");
        assert!(innocent.pixels() == eng.pixels(), "{what}: another picture");
    }
}

/// Every call that a table consists of fails once, in the first picture with one, with land there and without, and in the first
/// one that has both. Nothing of it is left behind, and the engine says that it was the table: a picture without one comes all the
/// same, and when nothing fails any more the one with it. If what fails is the program that reads the table, it is the end, as with that of
/// any other part.
#[test]
fn e2e_a_table_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    for (world, features, passes) in [(None, TABLE, 2), (Some(World::coarse()), TABLE, 2), (None, BOTH, 3)] {
        let land = if world.is_some() { Features::LAND } else { Features::NONE };
        let view = if features == BOTH { midnight(0, size) } else { norway(0, size) };
        let [plain, frame] = [AIR, features].map(|features| frame_of(&view, world, land.with(features)));
        let (right, went_on) = (RefCell::new(Vec::new()), Cell::new(0));
        let failed = fail_each_call("the first picture with a table", |journal, failing| {
            let mut eng = engine(size.0, size.1, SDR);
            eng.set_land(world.map(|world| &world.corners)).unwrap();
            eng.render(&plain).unwrap();
            let marched = eng.pixels().to_vec();
            let begin = journal.take();
            let drawn = eng.render(&frame);
            let calls = [begin, journal.take()];
            match failing {
                None => {
                    assert_eq!(drawn.map(|stats| (stats.pipelines_created, stats.passes)), Ok((2, passes)));
                    right.replace(eng.pixels().to_vec());
                }
                Some(line) if eng.lacks_table() => {
                    assert!(drawn.is_err(), "{line}: that was no error");
                    eng.render(&plain).unwrap();
                    assert!(!eng.lacks_table() && eng.pixels() == marched, "{line}: another picture without a table");
                    eng.render(&frame).unwrap();
                    assert!(eng.pixels() == &right.borrow()[..], "{line}: another picture with a table that came late");
                    went_on.set(went_on.get() + 1);
                }
                Some(line) => {
                    assert!(drawn.is_err(), "went on without {line}");
                    assert_eq!(eng.render(&plain).err(), Some(GpuError::Failed), "{line}");
                }
            }
            calls
        });
        // Images, their memory (which is bound to them) and views, and what the pass draws to, for each table; the pass,
        // how they are read, two kinds of sets, the pool and the sets; three calls for the program that fills them; and
        // where they are found, and as many for the one that reads them.
        let calls = (4 * 3 + 1) * (passes as usize - 1) + 6 + 3;
        assert!(failed >= calls + 4, "only {failed} calls were made to fail and not {calls} and 4, {features:?}");
        assert!(went_on.get() >= calls, "only {} of {calls} were not the end, {features:?}", went_on.get());
    }
}

#[test]
fn e2e_a_table_comes_through_a_land_that_fails_anywhere() {
    fails_anywhere(Simple::with_a_table());
}

#[test]
fn e2e_a_table_comes_through_a_window_that_fails_anywhere() {
    fails_in_a_window(Simple::with_a_table());
}

#[test]
fn e2e_a_table_stays_on_a_surface_of_another_format() {
    moves_to_another_format(Simple::with_a_table());
}

/// Land, stars and relief come and go, the picture gets another size, and the air is out of a table or not, in any
/// order: every picture is the one that an engine draws that has never had anything else. And when all of it is gone,
/// there is no more than in an engine that has drawn one picture with a table and one without.
#[test]
fn e2e_a_table_land_stars_and_relief_come_and_go_in_any_order() {
    let _gpu = gpu_lock();
    let lands = [None, Some(World::coarse()), Some(Simple::with_lines().world)];
    let sizes = [(160, 120), (200, 90)];
    let give = |eng: &mut Engine, part: usize, to: usize| match part {
        0 => eng.set_land(lands[to].map(|world| &world.corners)).unwrap(),
        1 => eng.set_stars((to > 0).then(few_stars)).unwrap(),
        2 if to > 0 => few_hills().given_to(eng),
        2 => eng.set_relief(None).unwrap(),
        3 => eng.resize(sizes[to].0, sizes[to].1).unwrap(),
        _ => {}
    };
    let picture = |eng: &mut Engine, [land, star, _, size, table]: [usize; 5]| {
        let stars = (star > 0).then(|| (few_stars(), DQuat::IDENTITY));
        let scene = Scene { land: lands[land].map(|world| &world.land), stars, relief: eng.relief(), ..Scene::default() };
        let features = LINES.with([AIR, TABLE][table]).with(Features::STARS).with(Features::RELIEF);
        let mut frame = Frame::new();
        build_frame_with(&mut frame, &norway(0, sizes[size]), &scene, &Settings { features, tier: 1, output: SDR }).expect("a frame");
        eng.render(&frame).unwrap();
        eng.pixels().to_vec()
    };
    let mut right = BTreeMap::new();
    let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
    (0..2).for_each(|table| drop(picture(&mut eng, [0, 0, 0, 0, table])));
    let (settled, mut now, mut rng) = (live(&eng), [0; 5], Rng(0x6169_7273));
    for step in 0..600 {
        let part = (rng.next_u64() % 5) as usize;
        now[part] = (rng.next_u64() % [3, 2, 2, 2, 2][part]) as usize;
        give(&mut eng, part, now[part]);
        let expected = right.entry(now).or_insert_with(|| {
            let mut eng = engine(sizes[0].0, sizes[0].1, SDR);
            (0..5).for_each(|part| give(&mut eng, part, now[part]));
            picture(&mut eng, now)
        });
        // (Now and then two changes follow each other without a picture in between.)
        if step % 5 != 0 {
            assert!(picture(&mut eng, now) == *expected, "step {step}: another picture of {now:?}");
        }
    }
    assert_eq!(right.len(), 48, "not all of them have been there");
    (0..5).for_each(|part| give(&mut eng, part, 0));
    assert_eq!(live(&eng), settled, "something is left of what came and went");
}

/// In a window a picture is drawn while the one before is on its way, and here each of them needs a table of its own. There
/// is one table for all, so every picture has to wait until the one before has read it. (That the GPU is told to wait stands in the
/// pass that fills the table, and `e2e_a_table_is_made_of_these_objects` holds that word for word. The tests' watch over the order of
/// calls knows nothing of it, and on a CPU that draws one picture after the other these here would be right without it.)
#[test]
fn e2e_pictures_on_their_way_share_a_table() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let size = (160, 120);
    let (mut window, mut alone) = (surface_engine(size.0, size.1, SDR), engine(size.0, size.1, SDR));
    for step in 0..3 * FRAMES_IN_FLIGHT as u32 {
        let picture = || frame_of(&norway(step, size), None, TABLE);
        alone.render(&picture()).unwrap();
        // (Nobody looks at every second one, so that it is still on its way when the next one comes.)
        if step % 2 == 0 {
            let stats = window.render(&picture()).unwrap();
            assert_eq!((stats.presents, stats.passes), (1, 2), "picture {step}");
        } else {
            let shown = shown_as(&mut window, |_| picture());
            assert!(shown == decode_rgb8(alone.pixel_layout(), alone.pixels()), "picture {step}");
        }
    }
}

/// The pass that fills the table comes before that of the picture, and so does another one by moonlight. The globe's program
/// finds both in its fourth set, of which there is one without the Moon's table and one with it. All else is as it is
/// without.
#[test]
fn e2e_a_frame_with_a_table_is_these_commands_in_this_order() {
    let _gpu = gpu_lock();
    let size = (320, 200);
    let mut eng = engine(size.0, size.1, SDR);
    const STAGES: VkFlags = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;
    const GRAPHICS: VkFlags = VK_PIPELINE_BIND_POINT_GRAPHICS;
    // What a line says, without which object of a kind it is about: those are numbered as they are met.
    let kinds = |lines: Vec<String>| -> Vec<String> {
        let without_number = |line: &String| {
            let mut parts = line.split('#');
            let begin = parts.next().unwrap_or("").to_string();
            parts.fold(begin, |text, part| text + "#" + part.trim_start_matches(|c: char| c.is_ascii_digit()))
        };
        lines.iter().map(without_number).collect()
    };
    let area = "VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent: VkExtent2D { width: 64, height: 96 } }";
    let pass = "VkRenderPassBeginInfo { renderPass: VkRenderPass#, framebuffer: VkFramebuffer#, renderArea:";
    let fills = [
        format!(
            "vkCmdBeginRenderPass(VkCommandBuffer#, {pass} {area}, clearValueCount: 0, pClearValues: null }}, {VK_SUBPASS_CONTENTS_INLINE})"
        ),
        e2e::life::viewport("VkCommandBuffer#", [0, 0], [64, 96]),
        format!("vkCmdSetScissor(VkCommandBuffer#, 0, 1, [{area}])"),
        format!("vkCmdBindPipeline(VkCommandBuffer#, {GRAPHICS}, VkPipeline#)"),
        format!("vkCmdPushConstants(VkCommandBuffer#, VkPipelineLayout#, {STAGES}, 0, 32, data)"),
        "vkCmdDraw(VkCommandBuffer#, 3, 1, 0, 0)".to_string(),
        "vkCmdEndRenderPass(VkCommandBuffer#)".to_string(),
    ];
    type Flight = fn(u32, (u32, u32)) -> View;
    let flights: [(Flight, Features, usize); 2] = [(norway, Features::NONE, 1), (midnight, Features::MOON, 2)];
    for (place, moon, tables) in flights {
        let frames = [(0, AIR), (0, TABLE), (1, TABLE)].map(|(step, features)| frame_of(&place(step, size), None, features.with(moon)));
        // (The first time programs are made.)
        frames[..2].iter().for_each(|frame| {
            eng.render(frame).unwrap();
        });
        let [plain, still, filled] = frames.map(|frame| told(&mut eng, &frame));
        let [plain, still, filled] = [plain, still, filled].map(kinds);
        // One line more where nothing has changed: where the tables are.
        let find = format!("vkCmdBindDescriptorSets(VkCommandBuffer#, {GRAPHICS}, VkPipelineLayout#, 3, 1, [VkDescriptorSet#], 0, null)");
        let at = still.iter().position(|line| *line == find).expect("the tables' set");
        assert_eq!(command(&still[at - 1]), "vkCmdBindPipeline");
        assert_eq!([&still[..at], &still[at + 1..]].concat(), plain, "{tables} tables");
        // And seven more for each table where it has.
        let at = plain.iter().position(|line| command(line) == "vkCmdBeginRenderPass").expect("a pass");
        let expected = vec![&fills[..]; tables].concat();
        assert_eq!(filled[at..at + expected.len()], expected, "{tables} tables");
        assert_eq!([&filled[..at], &filled[at + expected.len()..]].concat(), still, "{tables} tables");
    }
    // The set of both tables is another one than that of the sun's alone, for that one may still be read by a frame in flight. (Both
    // frames are in one record, for in each the objects are numbered anew.)
    let journal = journal::record();
    for frame in [frame_of(&norway(2, size), None, TABLE), frame_of(&midnight(2, size), None, BOTH)] {
        eng.render(&frame).unwrap();
    }
    let sets = journal.take().into_iter().filter(|line| command(line) == "vkCmdBindDescriptorSets");
    let sets = sets.map(|line| line.split_once("VkDescriptorSet#").expect("a set").1.split(']').next().map(str::to_string));
    assert_eq!(sets.collect::<Vec<_>>(), [Some("1".to_string()), Some("2".to_string())]);
}

/// What a table is made of, call by call.
#[test]
fn e2e_a_table_is_made_of_these_objects() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, SDR);
    let [plain, frame] = [AIR, TABLE].map(|features| frame_of(&norway(0, size), None, features));
    eng.render(&plain).unwrap();
    let journal = journal::record();
    eng.render(&frame).unwrap();
    let made = journal.take();
    let of = |name: &str| made.iter().filter(|line| command(line) == name).cloned().collect::<Vec<_>>();
    const TEXEL: u32 = VK_FORMAT_R16G16B16A16_SFLOAT;
    let image = format!(
        "vkCreateImage(VkDevice#1, VkImageCreateInfo {{ flags: 0, imageType: {VK_IMAGE_TYPE_2D}, format: {TEXEL}, extent: VkExtent3D \
         {{ width: 64, height: 96, depth: 1 }}, mipLevels: 1, arrayLayers: 1, samples: {VK_SAMPLE_COUNT_1_BIT}, tiling: \
         {VK_IMAGE_TILING_OPTIMAL}, usage: {}, sharingMode: {VK_SHARING_MODE_EXCLUSIVE}, queueFamilyIndexCount: 0, \
         pQueueFamilyIndices: null, initialLayout: {VK_IMAGE_LAYOUT_UNDEFINED} }}, null, out)",
        VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_SAMPLED_BIT
    );
    assert_eq!(of("vkCreateImage"), vec![image; 3]);
    let [sampler] = &of("vkCreateSampler")[..] else { panic!("one sampler for all") };
    let edge = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
    for said in
        [format!("magFilter: {VK_FILTER_LINEAR}, minFilter: {VK_FILTER_LINEAR},"), format!("addressModeU: {edge}, addressModeV: {edge},")]
    {
        assert!(sampler.contains(&said), "{said} is not said in {sampler}");
    }
    let [pass] = &of("vkCreateRenderPass")[..] else { panic!("one pass for all three") };
    let (reads, draws) = (VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT);
    const DRAWN: VkFlags = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
    for said in [
        // Whoever draws to it waits for those who read it, and for who drew to it before; who reads it for who draws.
        format!(
            "VkSubpassDependency {{ srcSubpass: {VK_SUBPASS_EXTERNAL}, dstSubpass: 0, srcStageMask: {}, dstStageMask: {draws}, \
             srcAccessMask: {DRAWN}, dstAccessMask: {DRAWN}, dependencyFlags: 0 }}",
            reads | draws
        ),
        format!(
            "VkSubpassDependency {{ srcSubpass: 0, dstSubpass: {VK_SUBPASS_EXTERNAL}, srcStageMask: {draws}, dstStageMask: {reads}, \
             srcAccessMask: {DRAWN}, dstAccessMask: {VK_ACCESS_SHADER_READ_BIT}, dependencyFlags: 0 }}"
        ),
    ] {
        assert!(pass.contains(&said), "{said} is not said in {pass}");
    }
    // One kind of set has both tables. The other one stands where land, stars and slopes would be, and says that there could be an
    // image: drivers of Adreno 5xx crash on a set with nothing in it (docs/DRIVERS.md).
    let sets = of("vkCreateDescriptorSetLayout");
    let [tables, vacant] = &sets[..] else { panic!("{sets:?}") };
    assert!(tables.contains("bindingCount: 6,") && vacant.contains("bindingCount: 1,"), "{sets:?}");
    let [layout] = &of("vkCreatePipelineLayout")[..] else { panic!("one more way to find all that a program reads") };
    let found = layout.split_once("pSetLayouts: [").expect("its sets").1.split_once(']').unwrap().0.split(", ").collect::<Vec<_>>();
    assert!(found.len() == 4 && found[..3] == [found[0]; 3] && found[3] != found[0], "{layout}");
    assert_eq!(of("vkCreateDescriptorPool").len(), 1);
    assert_eq!(of("vkCreateGraphicsPipelines").len(), 2);

    // Each set leads to six images: the first to the three of the sun's table, twice, and the second, which is written when
    // there is moonlight, to these and to those of the Moon's.
    let views = |lines: Vec<String>| -> Vec<Vec<String>> {
        let of_one = |line: &String| line.split("imageView: ").skip(1).map(|rest| rest.split(',').next().unwrap().to_string()).collect();
        lines.iter().map(of_one).collect()
    };
    let [first] = &views(of("vkUpdateDescriptorSets"))[..] else { panic!("a set that is written once") };
    let [frame] = [BOTH].map(|features| frame_of(&midnight(0, size), None, features));
    eng.render(&frame).unwrap();
    let made: Vec<String> = journal.take().into_iter().filter(|line| command(line) == "vkUpdateDescriptorSets").collect();
    let [second] = &views(made)[..] else { panic!("another set that is written once") };
    assert_eq!((first.len(), second.len(), &first[..3], &second[..3]), (6, 6, &first[3..], &first[..3]));
    assert_eq!(first[3..].iter().chain(&second[3..]).collect::<BTreeSet<_>>().len(), 6, "{first:?}, {second:?}");
}
