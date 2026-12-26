//! A panel of characters over the picture (docs/parts/panel.md): that every dot of it is as it was asked for, on every output; what it costs; that nothing of it is there while it is off; and that it
//! comes through whatever happens to an engine.
//!
//! Only with the feature: `cargo test -p e2e --features debug --test debug_panel`.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::panel::{FONT, SRGB, stored};
use atlas_engine::surface::Turn;
use atlas_engine::vulkan_trace::answers::{Answer, Report, answer, change_reports, change_surface_capabilities};
use atlas_engine::vulkan_trace::order;
use atlas_engine::{DEFAULT_FRAME_TIMEOUT, Engine, FRAMES_IN_FLIGHT, GpuError, Scene, Settings, SurfaceSource, build_frame_with};
use atlas_frame::panel::{COLORS, Color, GLYPHS, Look, MAX_CELLS, PANEL_WORDS, Panel, glyph};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_gate::Heights;
use atlas_geo::{Geodetic, enu_basis, geodetic_to_ecef};
use atlas_ground::{Ground, Maker, Surface};
use atlas_measure::{AllocScope, FrameStats, heap_tracking_active};
use atlas_vk::*;
use e2e::failing::{FAILURE, command, fail_each_call};
use e2e::land::World;
use e2e::life::{SDR, calls, live, norway, told};
use e2e::panel::{ALL, GLOBE, LAND, PASSES, frame_of, give, is_ink, judge, mixed, numbers, read};
use e2e::reference::srgb_eotf;
use e2e::{Rng, engine, gpu_lock, surface_engine};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const TEXT: Look = Look { ink: Color::Ink, ground: Color::Ground, hides: 220 };

/// Lines of text, all in one look, with nothing behind their ends.
fn lines(text: &[&str], at: [u32; 2], scale: u32) -> Panel {
    let columns = text.iter().map(|line| line.len()).max().unwrap_or(0);
    let mut panel = Panel { at, columns: columns as u32, rows: text.len() as u32, scale, ..Panel::NONE };
    for (row, line) in text.iter().enumerate() {
        line.bytes().enumerate().for_each(|(column, byte)| panel.cells[row * columns + column] = TEXT.of(byte.into()));
    }
    panel
}

#[test]
fn e2e_a_character_of_a_panel_is_one_word_and_says_all_of_it() {
    const LOOK: Look = Look { ink: Color::Ink, ground: Color::Ground, hides: 200 };
    assert_eq!(LOOK.of(b'A' as u32), 0x00c8_1641);
    assert_eq!(LOOK.of(300) & 0xff, b'?' as u32, "there is none of that number");
    let [above, below] = LOOK.large(b'A' as u32);
    assert_eq!([above, below].concat(), [0x01c8_1641, 0x03c8_1641, 0x05c8_1641, 0x07c8_1641]);
}

#[test]
fn e2e_a_panel_that_cannot_be_drawn_is_refused() {
    let good = Panel { columns: 64, rows: 32, scale: 3, cells: [TEXT.of(b'x'.into()); MAX_CELLS], ..Panel::NONE };
    assert_eq!((good.check(), good.drawn().len()), (Ok(()), MAX_CELLS));
    assert_eq!((Panel::NONE.check(), Panel::NONE.drawn().len()), (Ok(()), 0));
    let mut wrong_letter = good.clone();
    wrong_letter.cells[MAX_CELLS - 1] = GLYPHS as u32;
    // (Behind the last row anything may be left.)
    assert_eq!(Panel { rows: 31, ..wrong_letter.clone() }.check(), Ok(()));
    let mut wrong_bits = good.clone();
    wrong_bits.cells[0] |= 1 << 27;
    let panels = [
        Panel { rows: 33, ..good.clone() },
        Panel { columns: u32::MAX, rows: u32::MAX, ..good.clone() },
        Panel { scale: 0, ..good.clone() },
        Panel { scale: 65, ..good.clone() },
        Panel { at: [0, u32::MAX], ..good.clone() },
        wrong_letter,
        wrong_bits,
    ];
    for wrong in panels {
        assert!(wrong.check().is_err() && wrong.drawn().len() <= MAX_CELLS);
    }
}

#[test]
fn e2e_a_panel_is_gone_with_the_next_frame() {
    let mut f = Frame::new();
    assert_eq!((f.panel.drawn().len(), f.push_bytes()), (0, 0));
    f.panel = Panel { columns: 10, rows: 2, ..Panel::NONE };
    assert_eq!((f.panel.drawn().len(), f.push_bytes() as usize), (20, 4 * PANEL_WORDS));
    f.reset();
    assert_eq!((f.panel.drawn().len(), f.push_bytes()), (0, 0));
}

/// By the numbers of the standards: sRGB keeps its steps, white is 203 of the 10,000 candela that PQ can say (0.5807), and
/// grey stays grey in other primaries.
#[test]
fn e2e_the_colours_of_a_panel_are_stored_as_each_output_has_them() {
    let channels = |word: u32| [0, 10, 20].map(|shift| f64::from(word >> shift & 1023) / 1023.0);
    for output in [OutputMode::SdrSrgb, OutputMode::SdrSrgb10] {
        for step in 0..256u32 {
            let stored = channels(stored(step << 16 | (255 - step) << 8 | 7, output)).map(|c| (c * 255.0).round() as u32);
            assert_eq!(stored, [step, 255 - step, 7]);
        }
    }
    let near = |found: [f64; 3], right: [f64; 3]| (0..3).all(|k| (found[k] - right[k]).abs() < 0.0008);
    assert!(near(channels(stored(0xffffff, OutputMode::Hdr10Pq)), [0.5807; 3]));
    assert!(near(channels(stored(0xffffff, OutputMode::LinearHdr)), [1.0; 3]));
    // Those of names are worked out by themselves (`atlas_names::choice`).
    assert!(near(channels(stored(0xffe7b3, OutputMode::Hdr10Pq)), [0.5709, 0.5587, 0.5076]));
    assert!(near(channels(stored(0xa9d3ff, OutputMode::Hdr10Pq)), [0.5109, 0.5342, 0.5764]));
    assert!(near(channels(stored(0xa9d3ff, OutputMode::LinearHdr)), [0.3968, 0.6514, 1.0]));
}

/// What is read has to stand out from what is behind it: 4.5 to 1 is what the W3C asks for of small type (WCAG 2.1,
/// success criterion 1.4.3).
#[test]
fn e2e_whatever_is_read_on_a_panel_stands_out() {
    let light = |color: Color| {
        let [r, g, b] = [16, 8, 0].map(|shift| srgb_eotf(f64::from(SRGB[color as usize] >> shift & 255) / 255.0));
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let contrast = |a: Color, b: Color| (light(a).max(light(b)) + 0.05) / (light(a).min(light(b)) + 0.05);
    for ink in [Color::Ink, Color::Dim, Color::Good, Color::Late, Color::Bad, Color::Title] {
        assert!(contrast(ink, Color::Ground) >= 4.5, "{ink:?} on the ground: {}", contrast(ink, Color::Ground));
        assert!(contrast(ink, Color::Button) >= 4.5, "{ink:?} on a button: {}", contrast(ink, Color::Button));
    }
    for button in [Color::ButtonOn, Color::Danger] {
        assert!(contrast(Color::Ink, button) >= 4.5, "{button:?}: {}", contrast(Color::Ink, button));
    }
}

/// Letters do not touch each other, no two are the same, and none is empty but the space.
#[test]
fn e2e_every_letter_of_a_panel_is_one_of_its_own() {
    let of = |n: usize| <[u32; 4]>::try_from(&FONT[4 * n..4 * n + 4]).unwrap();
    let last_column = 0x8080_8080;
    for n in 33..127 {
        assert!(of(n).iter().any(|w| *w != 0), "{} is empty", n as u8 as char);
        assert!(of(n).iter().all(|w| w & last_column == 0), "{} touches the next one", n as u8 as char);
        assert!((32..n).all(|other| of(other) != of(n)), "{} is another one", n as u8 as char);
        assert_eq!((of(n)[0] & 0xff, of(n)[3] >> 24), (0, 0), "{} touches the line above or below", n as u8 as char);
    }
    assert_eq!((of(0), of(32)), ([0; 4], [0; 4]));
    let ink = |n: usize| of(n).iter().map(|w| w.count_ones()).sum::<u32>();
    assert_eq!([1, 2, 3, 4, 5, 6, 7, 8].map(ink), [14, 28, 42, 56, 70, 84, 98, 112], "bars, seven dots wide");
    assert_eq!((25..32).map(ink).sum::<u32>() + ink(127), 0, "nothing is there");
}

fn numbers_of(stats: &FrameStats) -> [u32; 6] {
    [stats.passes, stats.draw_calls, stats.pipeline_binds, stats.push_constant_bytes, stats.vertices, stats.upload_bytes as u32]
}

/// Letters are not upside down, nor seen in a mirror: some of them as they were meant, drawn once more by hand, and what is
/// no letter by what it is for.
#[test]
fn e2e_the_letters_are_those_that_they_should_be() {
    let shape =
        |glyph: u32| -> Vec<String> { (0..16).map(|y| (0..8).map(|x| if is_ink(glyph, x, y) { '#' } else { '.' }).collect()).collect() };
    let rows = |glyph: u32, first: usize, right: &[&str]| {
        let found = shape(glyph);
        assert_eq!(found[first..first + right.len()], *right, "character {glyph}");
        let rest = found[..first].iter().chain(&found[first + right.len()..]).all(|row| row == "........");
        assert!(rest, "character {glyph} has more");
    };
    let r = [".#####..", ".#....#.", ".#....#.", ".#....#.", ".#....#.", ".#####..", ".#.#....", ".#..#...", ".#...#..", ".#....#."];
    rows(b'R'.into(), 2, &r);
    rows(
        b'j'.into(),
        2,
        &[
            "....#...", "........", "........", "...##...", "....#...", "....#...", "....#...", "....#...", "....#...", "....#...",
            ".#..#...", ".#..#...", "..##....",
        ],
    );
    rows(
        b'7'.into(),
        2,
        &[".######.", "......#.", "......#.", ".....#..", ".....#..", "....#...", "....#...", "...#....", "...#....", "...#...."],
    );
    for eighths in 1..=8 {
        rows(glyph::bar(eighths), 16 - 2 * eighths as usize, &["#######."; 16][..2 * eighths as usize]);
    }
    rows(glyph::RULE, 8, &["########"]);
    rows(glyph::ABOVE, 6, &["...#....", "..###...", ".#####..", "#######."]);
    rows(glyph::BELOW, 6, &["#######.", ".#####..", "..###...", "...#...."]);
    rows(glyph::ABSENT, 7, &["#####..."]);
    rows(glyph::DEGREE, 2, &["..##....", ".#..#...", ".#..#...", "..##...."]);
    rows(glyph::TIMES, 6, &[".#...#..", "..#.#...", "...#....", "..#.#...", ".#...#.."]);
    rows(glyph::ON, 5, &[".###....", "#####...", "#####...", "#####...", ".###...."]);
    rows(glyph::OFF, 5, &[".###....", "#...#...", "#...#...", "#...#...", ".###...."]);
    // A button of three characters by three is one piece, with a dot of nothing around it, and alike from all sides.
    let button: Vec<Vec<bool>> = (0..48)
        .map(|y| {
            (0..24)
                .map(|x| {
                    glyph::EDGES[y as usize / 16][x as usize / 8] == 32
                        || is_ink(glyph::EDGES[y as usize / 16][x as usize / 8], x % 8, y % 16)
                })
                .collect()
        })
        .collect();
    let ink = button.iter().flatten().filter(|ink| **ink).count();
    assert_eq!(ink, 22 * 46 - 4 * 6, "its corners are round");
    for (y, row) in button.iter().enumerate() {
        assert!(row.iter().eq(row.iter().rev()) && *row == button[47 - y], "row {y}");
        assert_eq!(row.iter().any(|ink| *ink), (1..47).contains(&y), "row {y}");
    }
    assert_eq!(FONT.len(), 4 * GLYPHS);
    // Everybody else here goes by this sheet: two letters that had changed their places in it would be read as they should be.
    // Whoever changes one has looked at a picture with all of them, and writes the new number (FNV-1a).
    let sum = FONT
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |sum: u64, byte| (sum ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3));
    assert_eq!(sum, 0xa06c_c819_7465_c849, "{sum:#x}: there are other letters now");
}

/// Every pixel is what has to be there, in all outputs, those of ten bits and of light without a curve too, where white is as
/// bright as paper is. (Every pass and every turn of a display: `debug_panel_turned.rs`.)
#[test]
fn e2e_a_panel_has_the_same_colours_on_every_output() {
    let _gpu = gpu_lock();
    let size = (400, 370);
    let mut rng = Rng(0x7061_6e66);
    // How much green white has: the colour f2f6fa, by the standards' own formulas.
    for (output, right) in [(SDR, 0.965), (OutputMode::SdrSrgb10, 0.965), (OutputMode::Hdr10Pq, 0.572), (OutputMode::LinearHdr, 0.921)] {
        let mut eng = engine(size.0, size.1, output);
        give(&mut eng);
        eng.set_panel(true).unwrap();
        for (what, features, deep) in [PASSES[0], PASSES[5]] {
            let mut frame = frame_of(size, Turn::None, (features, deep), output);
            eng.render(&frame).unwrap();
            let below = numbers(&eng).0;
            for scale in [1, 2] {
                frame.panel = mixed(&mut rng, [7, 9], scale);
                eng.render(&frame).unwrap();
                judge(&format!("{what}, {output:?}"), &eng, &below, &frame);
            }
            // White, and nothing behind it.
            let white = Look { ink: Color::Ink, ground: Color::Ink, hides: 255 }.of(b' '.into());
            frame.panel = Panel { at: [0; 2], columns: 1, rows: 1, scale: 1, cells: [white; MAX_CELLS] };
            eng.render(&frame).unwrap();
            let shown = numbers(&eng).0[0][1];
            assert!((shown - right).abs() < 0.004, "{output:?}: {shown} instead of {right}");
        }
    }
}

/// Displays with many pixels have more of them to a dot than two, and pictures may be smaller than a panel, or end in the middle of it.
#[test]
fn e2e_a_panel_with_larger_dots_is_as_right() {
    let _gpu = gpu_lock();
    let mut rng = Rng(0x7061_6e69);
    let mut eng = engine(16, 16, SDR);
    give(&mut eng);
    eng.set_panel(true).unwrap();
    for (nth, size) in [(1, 1), (17, 33), (291, 277), (900, 60)].into_iter().enumerate() {
        eng.resize(size.0, size.1).unwrap();
        for (step, scale) in [3, 4, 5, 64].into_iter().enumerate() {
            let (what, features, deep) = PASSES[(nth + step) % PASSES.len()];
            let mut frame = frame_of(size, Turn::None, (features, deep), SDR);
            eng.render(&frame).unwrap();
            let below = numbers(&eng).0;
            let anywhere = [rng.next_u64() as u32 % size.0, rng.next_u64() as u32 % size.1];
            for at in [[0, 0], anywhere, [size.0, 0], [1 << 20, 1 << 20]] {
                frame.panel = mixed(&mut rng, at, scale);
                eng.render(&frame).unwrap();
                judge(&format!("{what}, {size:?}, {scale} pixels to a dot, at {at:?}"), &eng, &below, &frame);
            }
        }
    }
}

/// The ground with a surface has a pass of its own, and another one while it counts what is behind it. The panel is in both, with a
/// program that was made for each.
#[test]
fn e2e_a_panel_is_over_the_ground_as_well() {
    let _gpu = gpu_lock();
    let size = (400, 370);
    let (ground, surface) = a_ground();
    let view = View { density: 1.0, exposure: 1.0, sun_illuminance: 20.0, ..the_himalaya(size) };
    let scene = Scene { ground: Some(&ground), ..Scene::default() };
    let features = Features::ALL.without(Features::DITHER).with(Features::GROUND);
    let mut frame = Frame::new();
    build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output: SDR }).unwrap();
    assert!(!frame.pieces().is_empty());
    let mut rng = Rng(0x7061_6e6a);
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_panel(true).unwrap();
    eng.set_ground(Some(&surface)).unwrap();
    for (nth, counts) in [false, true, false].into_iter().enumerate() {
        eng.count_behind_ground(counts).unwrap();
        frame.panel = Panel::NONE;
        eng.render(&frame).unwrap();
        let below = numbers(&eng).0;
        frame.panel = mixed(&mut rng, [3 + nth as u32, 5], 2);
        // (No picture shows on every GPU that a program is that of the other pass.)
        assert_eq!(eng.render(&frame).unwrap().pipelines_created, 1, "{nth}");
        let changed = judge(&format!("counts: {counts}"), &eng, &below, &frame);
        assert!(changed > 60_000, "{changed}");
        assert_eq!(eng.render(&frame).unwrap().pipelines_created, 0, "{nth}");
    }
}

/// Over a world that is drawn smaller and enlarged it is as sharp as over any other, dot for dot, whatever pass has drawn that: it is
/// drawn after the world is as large as the picture, and with one program for all of them.
#[test]
fn e2e_a_panel_has_all_its_pixels_over_a_smaller_world() {
    let _gpu = gpu_lock();
    let size = (400, 370);
    let (ground, surface) = a_ground();
    let mut rng = Rng(0x7061_6e6b);
    let mut frame = Frame::new();
    for output in [SDR, OutputMode::LinearHdr] {
        let mut eng = engine(size.0, size.1, output);
        eng.set_panel(true).unwrap();
        give(&mut eng);
        let mut made = 0;
        let mountains = [("mountains", Features::ALL.without(Features::DITHER).with(Features::GROUND), false)];
        for (nth, (name, features, deep)) in PASSES.into_iter().chain(mountains).enumerate() {
            let is_ground = features.contains(Features::GROUND);
            if is_ground {
                eng.set_land(None).unwrap();
                eng.set_ground(Some(&surface)).unwrap();
            }
            frame.scale = [0.5, 0.9, 0.7][nth % 3];
            let land = features.contains(Features::LAND).then(|| &World::with_lines().land);
            let scene = Scene { land, names: Some(&e2e::life::few_names().chosen), ground: Some(&ground), ..Scene::default() };
            let view = if is_ground { the_himalaya(size) } else { norway(0, size) };
            build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output }).unwrap();
            frame.deep = deep;
            assert!(frame.world.is_some() && frame.pieces().is_empty() != is_ground, "{name}");
            eng.render(&frame).unwrap();
            let below = numbers(&eng).0;
            frame.panel = mixed(&mut rng, [3 + nth as u32, 5], 2);
            made += eng.render(&frame).unwrap().pipelines_created;
            // (Wherever it is drawn there is one sample for a pixel.)
            frame.deep = false;
            let changed = judge(&format!("{name}, smaller"), &eng, &below, &frame);
            assert!(changed > 60_000, "{name}: {changed}");
        }
        assert_eq!(made, 1, "programs for the panel");
    }
}

/// The heights that come with the program, and the Himalaya from the plain in the south.
fn a_ground() -> (Ground, Surface) {
    let file = std::fs::read(e2e::source::root().join("assets/ground.heights")).unwrap();
    let heights = Heights::new(&file, file.len() as u64, 1 << 20).unwrap();
    let (mut way, mut maker) = (heights.way(&file), Maker::new(3));
    for tile in heights.tiles(3) {
        maker.add(tile, way.to(tile).unwrap());
    }
    maker.finish().unwrap()
}

fn the_himalaya((width, height): (u32, u32)) -> View {
    let at = Geodetic::from_degrees(26.6, 86.6, 3100.0);
    let (eye, (east, north, up)) = (geodetic_to_ecef(at), enu_basis(at.lat, at.lon));
    let ahead = (north + east * 0.09).normalize();
    let camera = Camera::look_at(eye, eye + ahead, up, 40f64.to_radians());
    View { camera, width, height, sun_dir: (ahead * 0.98 + up * 0.2).normalize(), ..norway(0, (width, height)) }
}

/// What was asked for can be read in the picture, by somebody who knows the letters and where to look: by day over ice, and
/// in the smallest size. A panel may go beyond the edge of a picture.
#[test]
fn e2e_what_a_panel_says_can_be_read() {
    let _gpu = gpu_lock();
    let size = (400, 300);
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_panel(true).unwrap();
    let text = ["The quick brown fox jumps over", "the lazy dog. 0123456789 {|}~", "GPU 12.3 ms, 58/s; #852407b5?"];
    for (scale, at) in [(1, [0, 0]), (1, [13, 57]), (2, [3, 100])] {
        // As bright as it can be.
        let view = View { exposure: 1000.0, ..norway(0, size) };
        let mut frame = e2e::globe_frame(&view, GLOBE, 1, SDR);
        frame.panel = lines(&text, at, scale);
        eng.render(&frame).unwrap();
        let mut picture = e2e::decode_rgb8(eng.pixel_layout(), eng.pixels());
        if scale == 2 {
            // 30 characters are 480 pixels wide: what is missing is not read, and nothing else is hurt.
            let whole = 24;
            let part = Panel { columns: whole, ..frame.panel.clone() };
            let seen = read(&picture, size.0, &part);
            assert!(text.iter().zip(&seen).all(|(text, seen)| *seen == text[..whole as usize]), "{seen:?}");
            continue;
        }
        let seen = read(&picture, size.0, &frame.panel);
        assert_eq!(seen.iter().map(|line| line.replace('\u{fffd}', " ").trim_end().to_string()).collect::<Vec<_>>(), text);
        // One dot of ink that is missing, and it is no letter any more.
        picture[((at[1] + 3) * size.0 + at[0] + 3) as usize] = [0; 3];
        assert_ne!(read(&picture, size.0, &frame.panel)[0].as_bytes()[0], b'T');
    }
}

/// A draw of two triangles, whatever it says, and as many words as it has characters, and its colours. No frame that has a
/// panel allocates or makes anything once its program is there: one for each kind of pass that it is seen in.
#[test]
fn e2e_a_panel_costs_what_it_says() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let size = (400, 370);
    let mut eng = engine(size.0, size.1, SDR);
    give(&mut eng);
    let without = live(&eng);
    eng.set_panel(true).unwrap();
    let with = live(&eng);
    let bytes = 4 * (FONT.len() + FRAMES_IN_FLIGHT * (COLORS + MAX_CELLS)) as u64;
    assert_eq!(bytes, 18_560);
    let more = with.live_bytes - without.live_bytes;
    assert!((bytes..bytes + 64 * 1024).contains(&more), "{more} bytes instead of {bytes}");
    // A buffer, a set that leads to it, in its pool, and of which kind that is; and what else programs find.
    assert_eq!((with.live_allocations - without.live_allocations, with.live_objects - without.live_objects), (1, 1 + 2 + 1));
    let mut rng = Rng(0x7061_6e67);
    for (what, features, deep) in PASSES {
        let mut frame = frame_of(size, Turn::None, (features, deep), SDR);
        let mut programs = 0;
        eng.render(&frame).unwrap();
        for step in 0..12 {
            frame.panel = Panel::NONE;
            let plain = eng.render(&frame).unwrap();
            frame.panel = mixed(&mut rng, [step, step], 1 + step % 2);
            frame.panel.rows = 1 + step % 11;
            let settled = live(&eng);
            let scope = AllocScope::begin();
            let stats = eng.render(&frame).unwrap();
            let allocations = (stats.heap_allocs, scope.allocs());
            let words = COLORS as u32 + 24 * frame.panel.rows;
            let more: Vec<u32> = numbers_of(&stats).iter().zip(numbers_of(&plain)).map(|(with, without)| with - without).collect();
            assert_eq!(more, [0, 1, 1, 4 * PANEL_WORDS as u32, 6, 4 * words], "{what}, step {step}");
            assert_eq!(frame.push_bytes(), stats.push_constant_bytes, "the frame says so itself");
            if step > 0 {
                assert_eq!((allocations, live(&eng)), ((0, 0), settled), "{what}, step {step}");
            }
            programs += stats.pipelines_created;
        }
        assert_eq!(programs, 1, "{what}: programs for a panel");
    }
}

/// Off is absent: without a panel in it a frame is told to the driver word for word as by an engine that has never heard of
/// one, whether the engine could draw one or not. And taken away nothing is left of it.
#[test]
fn e2e_a_panel_that_is_off_is_not_there() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let [mut eng, mut innocent] = [0; 2].map(|_| engine(size.0, size.1, SDR));
    [&mut eng, &mut innocent].into_iter().for_each(give);
    eng.set_panel(true).unwrap();
    for (what, features, deep) in PASSES {
        let mut frame = frame_of(size, Turn::None, (features, deep), SDR);
        // (The first time programs are made.)
        [&mut eng, &mut innocent].into_iter().for_each(|eng| {
            eng.render(&frame).unwrap();
        });
        assert_eq!(told(&mut eng, &frame), told(&mut innocent, &frame), "{what}");
        assert!(eng.pixels() == innocent.pixels(), "{what}: another picture");
        // With one it is another picture, and then again the same one.
        frame.panel = lines(&["on"], [8, 8], 2);
        eng.render(&frame).unwrap();
        assert!(eng.pixels() != innocent.pixels(), "{what}: no panel");
        frame.panel.rows = 0;
        assert_eq!(told(&mut eng, &frame), told(&mut innocent, &frame), "{what}, after it");
        assert!(eng.pixels() == innocent.pixels(), "{what}: something of it is left");
    }
    eng.set_panel(false).unwrap();
    assert_eq!(live(&eng), live(&innocent));
    // To say the same twice is to say nothing.
    let nothing = calls(|| eng.set_panel(false).unwrap());
    eng.set_panel(true).unwrap();
    assert_eq!((nothing, calls(|| eng.set_panel(true).unwrap())), (vec![], vec![]));
}

/// Whatever safe code can write into a frame: a panel that does not fit is refused before the driver hears of it, and so is
/// one that the engine has nothing to draw with.
#[test]
fn e2e_a_panel_that_does_not_fit_is_refused() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, SDR);
    let mut frame = e2e::globe_frame(&norway(0, size), GLOBE, 1, SDR);
    let good = lines(&["a panel"], [8, 8], 1);
    let refused = |eng: &mut Engine, frame: &Frame, what: &str| {
        let mut error = [None, None];
        let sent = calls(|| error = [eng.render(frame).err(), eng.prepare(frame).err()]);
        assert_eq!(sent, [], "{what} reached the driver: {error:?}");
        error[0].filter(|_| error[0] == error[1]).unwrap_or_else(|| panic!("{what}: {error:?}"))
    };
    frame.panel = good.clone();
    assert_eq!(refused(&mut eng, &frame, "an engine without a panel"), GpuError::FrameMismatch);
    eng.set_panel(true).unwrap();
    eng.render(&frame).unwrap();
    let right = eng.pixels().to_vec();
    let bad_letter = Panel { cells: [GLYPHS as u32; MAX_CELLS], ..good.clone() };
    for (what, panel) in [
        ("too many characters", Panel { columns: 64, rows: 33, ..good.clone() }),
        ("more than there are numbers", Panel { columns: 1 << 16, rows: 1 << 16, ..good.clone() }),
        ("no size", Panel { scale: 0, ..good.clone() }),
        ("too large", Panel { scale: 65, ..good.clone() }),
        ("too far away", Panel { at: [u32::MAX, 0], ..good.clone() }),
        ("a letter that does not exist", bad_letter),
    ] {
        frame.panel = panel;
        assert!(matches!(refused(&mut eng, &frame, what), GpuError::InvalidArgument(_)), "{what}");
    }
    // The most that there can be, and the farthest away.
    for panel in [
        Panel { columns: 64, rows: 32, cells: [TEXT.of(b'x'.into()); MAX_CELLS], ..good.clone() },
        Panel { columns: 2048, rows: 1, scale: 64, ..good.clone() },
        Panel { at: [1 << 20; 2], ..good.clone() },
    ] {
        frame.panel = panel;
        eng.render(&frame).unwrap();
    }
    frame.panel = good;
    eng.render(&frame).unwrap();
    assert!(eng.pixels() == &right[..], "another picture after frames that were refused");
}

/// Every call that a panel consists of fails once: when it comes, and in the first picture with it.
#[test]
fn e2e_a_panel_that_fails_anywhere_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let plain = e2e::globe_frame(&norway(0, size), Features::NONE, 0, SDR);
    let mut frame = e2e::globe_frame(&norway(0, size), Features::NONE, 0, SDR);
    frame.panel = lines(&["a panel"], [8, 8], 1);
    let frame = frame;
    let mut eng = engine(size.0, size.1, SDR);
    let bare = live(&eng);
    eng.set_panel(true).unwrap();
    eng.render(&frame).unwrap();
    let right = eng.pixels().to_vec();
    drop(eng);
    let failed = fail_each_call("a panel", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
        let begin = journal.take();
        let set = eng.set_panel(true);
        let calls = [begin, journal.take()];
        if let Some(line) = failing {
            let expected = match command(line) {
                "vkGetDeviceProcAddr" => format!("MissingCommand({})", line.split(", ").nth(1).unwrap().trim_end_matches(')')),
                name => format!("Vk {{ call: {name:?}, result: {FAILURE} }}"),
            };
            assert_eq!(format!("{:?}", set.unwrap_err()), expected, "{line}");
            assert_eq!(live(&eng), bare, "{line}: what was made before it is still there");
            assert_eq!(eng.render(&frame).err(), Some(GpuError::FrameMismatch), "{line}");
            eng.set_panel(true).unwrap_or_else(|e| panic!("{e} after {line}"));
        }
        eng.render(&frame).unwrap_or_else(|e| panic!("{e} after {failing:?}"));
        assert!(eng.pixels() == &right[..], "another picture after {failing:?}");
        calls
    });
    assert!(failed >= 8, "only {failed} calls were made to fail");

    let failed = fail_each_call("the first picture with a panel", |journal, failing| {
        let mut eng = engine(size.0, size.1, SDR);
        eng.set_panel(true).unwrap();
        eng.render(&plain).unwrap();
        let begin = journal.take();
        let drawn = eng.render(&frame);
        let calls = [begin, journal.take()];
        let Some(line) = failing else {
            assert_eq!(drawn.map(|stats| stats.pipelines_created), Ok(1));
            return calls;
        };
        assert!(drawn.is_err(), "went on without {line}");
        assert_eq!([eng.render(&plain).err(), eng.set_panel(false).err()], [Some(GpuError::Failed); 2], "{line}");
        calls
    });
    assert!(failed >= 6, "only {failed} calls were made to fail");
}

/// In a window a picture is drawn while the one before it is on its way, and each has a panel of its own: what the one says
/// is not written over what the other reads. (Every test here is under the rules of order that Vulkan has, and those know
/// where the words of a panel are: see `order`.) It goes when none on its way needs it.
#[test]
fn e2e_pictures_on_their_way_keep_their_panels() {
    let _gpu = gpu_lock();
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let size = (160, 120);
    let mut eng = surface_engine(size.0, size.1, SDR);
    let mut frame = e2e::globe_frame(&norway(0, size), Features::NONE, 0, SDR);
    // (What a picture is read back into is there from the first one on that is.)
    assert!(eng.capture_next_frame());
    eng.render(&frame).unwrap();
    let without = live(&eng);
    for pictures in [FRAMES_IN_FLIGHT as u32 + 1, FRAMES_IN_FLIGHT as u32 + 2] {
        eng.set_panel(true).unwrap();
        for step in 0..pictures {
            let text = format!("picture {step}");
            frame.panel = lines(&[&text], [8, 8 + step], 1);
            assert!(eng.capture_next_frame());
            order::take_words_written();
            assert_eq!(eng.render(&frame).unwrap().presents, 1);
            // (The letters come with the first one, and none but its own words are written ever: the others may be read just now.)
            assert_eq!(order::take_words_written(), COLORS + text.len(), "of {pictures}");
            let picture = e2e::decode_rgb8(eng.pixel_layout(), eng.pixels());
            assert_eq!(read(&picture, size.0, &frame.panel), [text], "of {pictures}");
        }
        for _ in 0..pictures {
            assert_eq!(eng.render(&frame).unwrap().presents, 1);
        }
        let sent = calls(|| eng.set_panel(false).unwrap());
        let waits = sent.iter().find(|(name, _)| *name == "vkWaitForFences").map_or(0, |(_, times)| *times);
        assert_eq!(waits as usize, FRAMES_IN_FLIGHT, "{sent:?}");
        frame.panel = Panel::NONE;
        assert_eq!(eng.render(&frame).unwrap().presents, 1);
        assert_eq!(live(&eng), without, "something of it is left after {pictures} pictures");
    }
    // While the GPU is busy for too long it stays.
    eng.set_panel(true).unwrap();
    frame.panel = lines(&["busy"], [8, 8], 1);
    assert_eq!(eng.render(&frame).unwrap().presents, 1);
    {
        let _answers = answer(&[Answer { command: "vkWaitForFences", after: 0, times: 1, result: VK_TIMEOUT, done: false }]);
        eng.set_frame_timeout(Duration::from_millis(5));
        assert_eq!(eng.set_panel(false), Err(GpuError::Timeout));
    }
    eng.set_frame_timeout(DEFAULT_FRAME_TIMEOUT);
    assert_eq!(eng.render(&frame).unwrap().presents, 1);
}

/// When the land is gone there is no more than before it came, and likewise with depth: what drew the panel in passes with them is
/// gone, too. (No picture shows that. A program for a pass that is gone would do for one that is like it.)
#[test]
fn e2e_a_panel_leaves_nothing_in_passes_that_are_gone() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, SDR);
    eng.set_panel(true).unwrap();
    let draws = |eng: &mut Engine, features: Features, deep: bool| {
        let mut frame = frame_of(size, Turn::None, (features, deep), SDR);
        frame.panel = lines(&["over it"], [8, 8], 1);
        eng.render(&frame).unwrap();
        live(eng)
    };
    let settled = draws(&mut eng, GLOBE, false);
    for round in 0..2 {
        eng.set_land(Some(&World::with_lines().corners)).unwrap();
        assert!(draws(&mut eng, LAND, false).live_objects > settled.live_objects);
        eng.set_land(None).unwrap();
        assert_eq!(draws(&mut eng, GLOBE, false), settled, "the land has left something, round {round}");
        eng.set_depth(true).unwrap();
        assert!(draws(&mut eng, GLOBE, true).live_objects > settled.live_objects);
        eng.set_depth(false).unwrap();
        assert_eq!(draws(&mut eng, GLOBE, false), settled, "depth has left something, round {round}");
    }
}

/// Land comes and goes under it, depth does, and the picture gets another size and another format, in any order: a panel is in
/// every picture, as over an engine that has never had anything else.
#[test]
fn e2e_a_panel_comes_through_all_that_changes_under_it() {
    let _gpu = gpu_lock();
    static FORMAT: AtomicU32 = AtomicU32::new(VK_FORMAT_B8G8R8A8_UNORM);
    let _formats = change_reports(|report| {
        if let Report::SurfaceFormats(formats) = report {
            *formats = vec![VkSurfaceFormatKHR { format: FORMAT.load(Ordering::Relaxed), colorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR }];
        }
    });
    let size = (160, 120);
    let _size = change_surface_capabilities(|c| c.currentExtent = VkExtent2D { width: 160, height: 120 });
    let mut eng = surface_engine(size.0, size.1, SDR);
    give(&mut eng);
    eng.set_panel(true).unwrap();
    let mut rng = Rng(0x7061_6e68);
    let (mut land, mut deep, mut format) = (true, true, 0);
    for step in 0..60 {
        match rng.next_u64() % 3 {
            0 => {
                land = !land;
                eng.set_land(land.then(|| &World::with_lines().corners)).unwrap();
            }
            1 => {
                deep = !deep;
                eng.set_depth(deep).unwrap();
            }
            _ => {
                format = 1 - format;
                FORMAT.store([VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_R8G8B8A8_UNORM][format], Ordering::Relaxed);
                eng.attach_surface(SurfaceSource::HEADLESS).unwrap();
            }
        }
        let features = if land { ALL } else { GLOBE };
        let mut frame = frame_of(size, Turn::None, (features, deep), SDR);
        let text = format!("step {step}");
        frame.panel = lines(&[&text], [8, 8], 2);
        // A picture that asks for what is not there yet is prepared, or drawn at once.
        if step % 3 == 0 {
            eng.prepare(&frame).unwrap();
        }
        assert!(eng.capture_next_frame());
        let stats = eng.render(&frame).unwrap();
        assert_eq!((stats.presents, stats.pipelines_created > 0 && step % 3 == 0), (1, false), "step {step}");
        let picture = e2e::decode_rgb8(eng.pixel_layout(), eng.pixels());
        assert_eq!(read(&picture, size.0, &frame.panel), [text], "land {land}, depth {deep}, format {format}");
    }
}
