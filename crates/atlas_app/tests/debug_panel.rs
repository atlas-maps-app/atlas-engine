//! What the debug package's panel says (docs/parts/panel.md), without a phone and without a picture: that nothing on its pages is cut
//! off or covered at any size, that it asks for no memory, what its numbers come to and which reason for a lag they give.
//! What fingers do with it is in `crates/atlas_android/tests/debug_panel.rs`.
//!
//! Only with the feature: `cargo test -p atlas_app --features debug,e2e/debug --test debug_panel`.
#![forbid(unsafe_code)]

use atlas_app::panel::failed::{self, Does};
use atlas_app::panel::numbers::{A_SECOND, AT_LEAST, Numbers, OVER_AFTER, PICTURES, Sum, why};
use atlas_app::panel::paper::{self, Buttons, Line, MADE_FOR, MOST, Paper, Place, rows_of};
use atlas_app::panel::{AFAR, Facts, Look, PAGES, PLACES, Page, Panel, SWITCHES, What, beside};
use atlas_app::sheet::Sheet;
use atlas_camera::Camera;
use atlas_engine::{Settings, build_frame_under};
use atlas_frame::panel::{CELL, Color, MAX_CELLS, Panel as Grid, glyph};
use atlas_frame::{Features, Frame, OutputMode, Sky, View, scale};
use atlas_geo::Geodetic;
use atlas_geo::moon::moon_ecef;
use atlas_geo::sun::sun_direction_ecef;
use atlas_globe::look::{exposure_for, light_in_view_with};
use atlas_measure::{AllocScope, FrameStats, heap_tracking_active};
use atlas_sys::Instant;
use atlas_window::{Key, Phase, debug};
use e2e::panel::is_ink;
use std::time::Duration;

const PLACE: Place = Place { at: [0, 0], columns: 45, rows: 24, scale: 3, free: [0, 0, 1], button: 3 };

fn facts() -> Facts<'static> {
    Facts {
        size: (1080, 2340),
        interval: 1.0 / 60.0,
        fixed_tier: None,
        features: Features::ALL.without(Features::GRATICULE),
        wanted: Features::ALL.with(Features::ROADS),
        has_table: true,
        exposure_by_itself: true,
        fixed_scale: None,
        enlarges: true,
        bytes: 123_456_789,
        heat: Some("light"),
        look: Look { lat: -47.123_45, lon: -128.123_45, height: 12_345_678.0, heading: 359.7, pitch: -89.9, roll: 0.0 },
        // (What that says is `both_on_the_panel.rs`'s.)
        #[cfg(feature = "internet")]
        internet: (atlas_app::internet::State { on: false, lights: true, waits: false, kp: None, asked: 0, last: None, wrong: None }, 3.0),
    }
}

fn moved(panel: &mut Panel) {
    let mut at = Instant::now();
    for _ in 0..200 {
        at = at.checked_add(Duration::from_millis(33)).unwrap();
        let stats = FrameStats {
            gpu_ns: Some(123_400_000),
            cpu_build_ns: 11_100_000,
            vertices: 3_000_000,
            draw_calls: 999,
            ..FrameStats::default()
        };
        panel.numbers.picture(&stats, (3, 0.72), Some(Duration::from_millis(123)), at, 1.0 / 60.0);
    }
}

/// What it says, row by row, with `#` for what is no letter.
fn text(panel: &Panel, place: Place) -> Vec<String> {
    let letter = |word: &u32| if (32..127).contains(&(word & 0xff)) { (word & 0xff) as u8 as char } else { '#' };
    panel.sheet.drawn.chunks(place.columns as usize).take(place.rows as usize).map(|row| row.iter().map(letter).collect()).collect()
}

fn all_places() -> impl Iterator<Item = Place> {
    let sizes = [(1080, 2340), (2340, 1080), (1080, 2400), (720, 1600), (1600, 720), (1080, 1000), (1170, 1080), (1600, 2560), (360, 640)];
    sizes.into_iter().flat_map(|size| [1.0, 2.0, 2.6, 3.0, 4.0].into_iter().filter_map(move |density| Place::open(size, density)))
}

/// On every page, wherever the panel is and however far that is moved: what is on a button is all there, buttons do not lie over each
/// other nor over any text, and each is as high as a finger needs. Nothing of the map is seen through it. And every page can be moved until
/// all of it was seen.
#[test]
fn nothing_on_a_page_is_cut_off_or_covered() {
    let labels = |page: Page| -> Vec<&str> {
        match page {
            Page::Parts => SWITCHES.iter().map(|(name, ..)| *name).chain(["full res", "auto", "1", "2", "3", "4"]).collect(),
            Page::Do => PLACES
                .iter()
                .map(|place| place.name)
                .chain(["home", "MARK THIS", "save the log", "share the log", "measure", "exposure", "crash on purpose"])
                .collect(),
            Page::Now => {
                vec!["GPU", "CPU", "finger", "quality", "picture", "triangles", "GPU memory", "heat", "place", "height", "looks", "commit"]
            }
            Page::Log => vec![],
        }
    };
    for place in all_places() {
        for (_, page) in PAGES {
            let mut panel = Panel::new();
            (panel.is_open, panel.page) = (true, page);
            moved(&mut panel);
            let mut missing = labels(page);
            loop {
                panel.write(place, &facts());
                let rows = text(&panel, place);
                assert!(panel.sheet.drawn[..(place.rows * place.columns) as usize].iter().all(|word| word >> 16 & 0xff == 255), "{page:?}");
                missing.retain(|label| !rows.iter().any(|row| row.contains(label)));
                assert!(!rows.iter().any(|row| row.contains("to 360")), "north is 0: {rows:#?}");
                assert!(PAGES.iter().all(|(name, _)| rows[..place.button as usize].iter().any(|row| row.contains(name))), "{rows:#?}");
                let buttons: Vec<_> = panel.sheet.buttons.all[..panel.sheet.buttons.count].iter().flatten().collect();
                assert!(buttons.len() < paper::MOST_BUTTONS, "there may be more than there is room for");
                for (nth, button) in buttons.iter().enumerate() {
                    let is_apart = |other: &&&paper::Button<What>| {
                        let apart = |a: [u32; 2], b: [u32; 2]| a[1] <= b[0] || b[1] <= a[0];
                        apart(button.rows, other.rows) || apart(button.columns, other.columns)
                    };
                    assert!(buttons[nth + 1..].iter().all(|other| is_apart(&other)), "{:?} on {place:?}", button.does);
                    assert!(button.columns[1] <= place.columns - place.free[1] && button.rows[1] <= place.down(), "{:?}", button.does);
                    assert!(button.columns[1] - button.columns[0] >= 5, "{:?}", button.does);
                    // Its edges are whole: no text has run over them.
                    for row in button.rows[0]..button.rows[1] {
                        let ends = [button.columns[0], button.columns[1] - 1]
                            .map(|column| panel.sheet.drawn[(row * place.columns + column) as usize] & 0xff);
                        let edges = |side: usize| glyph::EDGES.map(|row| row[side]);
                        // (In the last column a sign may say that there is more above or below.)
                        let is_right = edges(2).contains(&ends[1]) || [glyph::ABOVE, glyph::BELOW].contains(&ends[1]);
                        assert!(edges(0).contains(&ends[0]) && is_right, "{:?} on {place:?}: {rows:#?}", button.does);
                    }
                }
                let up = panel.sheet.moved;
                if up >= panel.sheet.farthest {
                    break;
                }
                panel.sheet.moved = up + 1;
            }
            assert_eq!(missing, [""; 0], "{page:?} on {place:?}");
        }
    }
}

/// With three buttons Android's bar lies over the lowest 48 points of the picture, or of a phone that lies over those at one side. Nothing
/// that is to be read or pressed is under it. And the map has nearly the other half.
#[test]
fn nothing_is_under_the_bar_of_the_system() {
    // (On the last one letters are large enough to come down to the bar.)
    let large = [((1600, 2560), 2.0), ((2560, 1600), 2.0), ((1840, 2208), 2.625), ((2208, 1840), 2.625), ((1920, 1080), 1.6)];
    let phones = [((1080, 2340), 2.625), ((2340, 1080), 2.625), ((720, 1280), 2.0), ((1280, 720), 2.0), ((904, 2316), 2.625)];
    for ((width, height), density) in phones.into_iter().chain([((2316, 904), 2.625), ((1440, 3120), 3.5)]).chain(large) {
        let (bar, is_large) = (48.0 * density, f64::from(width.min(height)) >= 600.0 * density);
        let place = Place::open((width, height), density).expect("there is room");
        let what = format!("{width} x {height} at {density}: {place:?}");
        let begins = f64::from(place.at[0] + place.free[0] * CELL[0] * place.scale);
        let ends = f64::from(place.at[1] + place.down() * CELL[1] * place.scale);
        let lies = place.at[1] == 0;
        assert!(!lies || begins >= bar, "{what}");
        assert!((lies && !is_large) || ends <= f64::from(height) - bar, "{what}");
        assert!(ends > f64::from(height) - bar - f64::from(2 * CELL[1] * place.scale) || place.rows == MOST[1], "room for nothing: {what}");
        let covers = if lies {
            f64::from(place.columns * CELL[0] * place.scale) / f64::from(width)
        } else {
            1.0 - f64::from(place.at[1]) / f64::from(height)
        };
        assert!((0.3..0.58).contains(&covers), "{covers}: {what}");
        if let Some(closed) = Place::closed((width, height), density) {
            assert!(width < height || f64::from(closed.at[0]) >= bar, "{what}: {closed:?}");
        }
    }
    // The page after a failed start as well, also where everything is twice as large as usual.
    let enlarged = [((1080, 2340), 5.25), ((2340, 1080), 5.25), ((720, 1600), 4.0), ((720, 1280), 4.0), ((1080, 1920), 4.0)];
    for ((width, height), density) in phones.into_iter().chain([((2316, 904), 2.625), ((1440, 3120), 3.5)]).chain(large).chain(enlarged) {
        let (bar, is_large) = (48.0 * density, f64::from(width.min(height)) >= 600.0 * density);
        let place = Place::alone((width, height), density);
        let what = format!("{width} x {height} at {density}: {place:?}");
        let ends = f64::from(place.at[1] + place.rows * CELL[1] * place.scale);
        assert!(width < height || f64::from(place.at[0]) >= bar, "{what}");
        assert!((width > height && !is_large) || ends <= f64::from(height) - bar, "{what}");
    }
}

/// The pages with numbers and buttons are there as a whole on every phone that is usual now, held either way.
#[test]
fn pages_fit_on_a_usual_phone() {
    for (size, density) in [((1080, 2340), 2.6), ((2340, 1080), 2.6), ((1080, 2400), 2.8), ((2400, 1080), 2.8), ((720, 1600), 2.0)] {
        let place = Place::open(size, density).unwrap();
        for page in [Page::Now, Page::Parts, Page::Do] {
            let mut panel = Panel::new();
            (panel.is_open, panel.page) = (true, page);
            moved(&mut panel);
            panel.write(place, &facts());
            assert_eq!(panel.sheet.farthest, 0, "{page:?} at {size:?}");
        }
    }
}

/// Whatever a page says, it says without asking for memory, and it is the same as before if nothing has changed.
#[test]
fn to_write_it_asks_for_no_memory() {
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let (mut panel, facts, mut frame) = (Panel::new(), facts(), Frame::new());
    moved(&mut panel);
    debug::lines(0, &mut |_, _| ()); // (Its own memory comes with the first line.)
    for (is_open, page) in [(false, Page::Now), (true, Page::Now), (true, Page::Parts), (true, Page::Log), (true, Page::Do)] {
        (panel.is_open, panel.page) = (is_open, page);
        let scope = AllocScope::begin();
        let is_other = panel.write(PLACE, &facts);
        panel.sheet.place = Some(PLACE);
        panel.sheet.put(&mut frame);
        assert_eq!(scope.allocs(), 0, "{page:?}");
        assert!(is_other, "{page:?}");
        assert_eq!(frame.panel.check(), Ok(()));
        assert_eq!(frame.panel.drawn(), &panel.sheet.drawn[..45 * 24]);
        assert!(!panel.write(PLACE, &facts), "{page:?} is another one though nothing has changed");
    }
}

/// The options that a mark is written down with lead back to its camera.
#[test]
fn a_mark_leads_back_to_its_place() {
    for height in [2.0, 12_345.678, 1.7e7] {
        for (lat, lon) in [(0.0, 0.0), (47.25, 8.5), (-33.1, 151.2), (78.0, -170.0)] {
            for (heading, pitch, roll) in
                [(0.0, -90.0, 0.0), (123.0, -90.0, 0.0), (0.0, 0.0, 0.0), (359.0, -20.0, 5.0), (200.0, 45.0, -170.0)]
            {
                let camera = |look: &Look| {
                    let at = Geodetic::from_degrees(look.lat, look.lon, look.height);
                    Camera::from_geodetic(at, look.heading.to_radians(), look.pitch.to_radians(), look.roll.to_radians(), 1.0)
                };
                let from = Look { lat, lon, height, heading, pitch, roll };
                let (there, back) = (camera(&from), camera(&Look::of(&camera(&from))));
                assert!((there.pos - back.pos).length() < 1.0e-5, "{from:?}: {:?}", Look::of(&there));
                let off = [there.forward() - back.forward(), there.up() - back.up()].map(|off| off.length());
                assert!(off.iter().all(|off| *off < 1.0e-6), "{from:?}: {:?}, {off:?}", Look::of(&there));
            }
        }
    }
}

/// Whoever goes to the mountains sees them beside the panel, and not behind its edge: what the camera is to look at is in the middle of what
/// the panel leaves free, wherever that is. Without a panel it is in the middle of the picture.
#[test]
fn mountains_are_in_the_middle_of_what_is_free() {
    const FOV: f64 = 0.8;
    let mountains = PLACES.iter().find(|place| place.name == "Everest").expect("a place");
    let there = mountains.camera(0.0, FOV).forward();
    let usual =
        [((1080, 2340), 2.6), ((2340, 1080), 2.6), ((720, 1600), 2.0), ((1600, 720), 2.0), ((1170, 1080), 2.6), ((2560, 1600), 1.0)];
    for (size, density) in usual {
        let open = Place::open(size, density);
        let (width, height) = (f64::from(size.0), f64::from(size.1));
        for panel in [None, open] {
            let camera = mountains.past(beside(panel, size, FOV), FOV);
            let seen = [camera.right(), camera.up(), camera.forward()].map(|side| side.dot(there));
            let to_a_pixel = 0.5 * height / (0.5 * FOV).tan() / seen[2];
            let found = [0.5 * width + seen[0] * to_a_pixel, 0.5 * height - seen[1] * to_a_pixel];
            let right = match panel {
                None => [0.5 * width, 0.5 * height],
                Some(place) if place.at[1] > 0 => [0.5 * width, 0.5 * f64::from(place.at[1])],
                Some(place) => [0.5 * (width + f64::from(place.columns * CELL[0] * place.scale)), 0.5 * height],
            };
            // (Sideways it is a little off, for the camera does not look along the horizon.)
            let off = found.iter().zip(right).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            assert!(off < 0.01 * height, "{size:?}: {found:?}, not {right:?}");
        }
    }
}

/// Two places are looked at for their northern lights, to see whether those are the same twice. So they have to be on show there: without
/// them it is another picture, in the same light. From one place a phone has them out of an image, and from the other no phone has. (That
/// one was over the pole at first. A part of the day was in sight, the eyes were used to it, and with the lights and
/// without them it was the same picture.)
#[test]
fn northern_lights_are_on_show_where_they_are_looked_at() {
    let _gpu = e2e::gpu_lock();
    let everything = [Features::AIR_TABLE, Features::AURORA, Features::AURORA_IMAGE, Features::MOON];
    let everything = everything.into_iter().fold(Features::ATMOSPHERE, Features::with);
    let near = PLACES.iter().find(|place| place.name == "aurora").expect("a place");
    let frame = |view: &View, seconds: f64, features: Features| {
        let mut frame = Frame::new();
        let settings = Settings { features, tier: 3, output: OutputMode::SdrSrgb };
        build_frame_under(&mut frame, view, &Sky { kp: 3.0, seconds }, &settings).expect("a frame");
        frame
    };
    let mut engine = e2e::engine(270, 585, OutputMode::SdrSrgb);
    for (place, has_image) in [(near, true), (&AFAR, false)] {
        let (time, name) = (place.time, place.name);
        // (The lens of the program, 45 degrees along the shorter side.)
        let view = |(width, height): (u32, u32)| {
            let (sun_dir, sun_illuminance) = (sun_direction_ecef(time), std::f32::consts::PI);
            let sides = f64::from(height) / f64::from(width.min(height));
            let camera = place.camera(0.0, 2.0 * (22.5f64.to_radians().tan() * sides).atan());
            let view = View { camera, width, height, density: 1.0, sun_dir, sun_illuminance, exposure: 1.0 };
            View { exposure: exposure_for(light_in_view_with(&view, everything, Some(moon_ecef(time)))), ..view }
        };
        for size in [(1080, 2340), (2340, 1080), (1440, 3120), (720, 1600)] {
            assert_eq!(frame(&view(size), time, everything).aurora.is_some(), has_image, "{name} at {size:?}");
        }
        for features in
            [Features::NONE, Features::AIR_TABLE, Features::ATMOSPHERE, Features::AURORA_IMAGE].map(|part| everything.without(part))
        {
            let view = view(engine.size());
            let [with, without] = [features, features.without(Features::AURORA)].map(|features| {
                engine.render(&frame(&view, time, features)).expect("a picture");
                e2e::decode_rgb8(engine.pixel_layout(), engine.pixels())
            });
            let brighter = with.iter().zip(&without).filter(|(a, b)| a[1] >= b[1].saturating_add(16)).count();
            assert!(brighter * 200 > with.len(), "{name} with {features:?}: {brighter} of {} pixels show them", with.len());
        }
    }
}

/// The signs on the switches are letters that the panel has, and no name is longer than its button.
#[test]
fn signs_are_there() {
    for sign in ['●', '○', '–', '×', '°'] {
        assert_ne!(paper::letter(sign), u32::from(b'?'), "{sign}");
        assert!((0..16).any(|y| (0..8).any(|x| is_ink(paper::letter(sign), x, y))), "{sign}");
    }
    assert!(SWITCHES.iter().all(|(name, ..)| name.len() <= 8));
    let parts = SWITCHES.iter().fold(Features::NONE, |all, (_, _, part)| {
        assert!(!all.contains(*part), "one part has two switches");
        all.with(*part)
    });
    // (What covers the land has a file and no switch yet, and an image that is there always is for measurements.)
    let all = parts.with(Features::DITHER).with(Features::AURORA_IMAGE_ALWAYS).with(Features::COVER);
    assert_eq!(all.0, u32::MAX >> all.0.leading_zeros(), "one that there is has none");
}

/// Phones, upright and lying, and what is no phone.
const SIZES: [((u32, u32), f64); 18] = [
    ((1080, 2340), 2.6),
    ((2340, 1080), 2.6),
    ((1080, 2400), 3.0),
    ((2400, 1080), 3.0),
    ((720, 1600), 2.0),
    ((1600, 720), 2.0),
    // Shorter ones, on which a page has to be moved.
    ((1080, 1920), 3.0),
    ((1920, 1080), 3.0),
    ((720, 1280), 2.0),
    ((1280, 720), 2.0),
    ((1080, 2340), 4.0),
    ((2340, 1080), 4.0),
    ((360, 640), 1.0),
    ((640, 360), 1.0),
    ((1600, 2560), 2.0),
    ((2560, 1600), 1.0),
    ((1080, 1000), 2.6),
    // Beside another program.
    ((1170, 1080), 2.6),
];

/// Half of the picture at the most, and what a bar of the system may take of that, to its edges, with letters of whole pixels; and never
/// more characters than fit.
#[test]
fn it_is_the_lower_or_the_left_half() {
    for ((width, height), density) in SIZES {
        let what = format!("{width} x {height} at {density}");
        let Some(place) = Place::open((width, height), density) else {
            assert!(f64::from(width) / density < 300.0 || f64::from(height) / density < 300.0, "{what}: there is none");
            continue;
        };
        let (right, below) = (place.at[0] + place.columns * 8 * place.scale, place.at[1] + place.rows * 16 * place.scale);
        assert!(place.columns * place.rows <= MAX_CELLS as u32, "{what}: {place:?}");
        assert!(place.button * 16 * place.scale >= (48.0 * density) as u32, "{what}: {place:?}");
        // A character is as wide as half of 16 points, or not much less.
        assert!(f64::from(place.scale) <= density + 0.5 && f64::from(place.scale) >= density / 2.0, "{what}: {place:?}");
        // (One that is hardly wider than high is no phone that lies.)
        let bar = (48.0 * density) as u32;
        let lies = width > height && place.at[1] == 0;
        assert!(lies == (width as f64 > 1.2 * height as f64), "{what}: {place:?}");
        if lies {
            assert!(place.at == [0, 0] && right <= width / 2 + bar, "{what}: {place:?}");
            assert!(below >= height || place.rows == MOST[1], "{what}: {place:?}");
        } else {
            assert!(place.at[0] == 0 && place.at[1] + bar >= height / 2 && below == height, "{what}: {place:?}");
            assert!(right >= width || place.columns == MOST[0], "{what}: {place:?}");
        }
        // What is read is inside of the picture, and off its corners.
        let [left, beside, under] = place.free;
        assert!(place.at[0] + (place.columns - beside) * 8 * place.scale <= width, "{what}: {place:?}");
        assert!(place.at[1] + (place.rows - under) * 16 * place.scale <= height, "{what}: {place:?}");
        assert!(!lies || left * 8 * place.scale >= bar, "{what}: {place:?}");
        assert!(place.across() >= 33 && place.down() >= 6, "{what}: {place:?}");
    }
    // What the pages were made for fits on every usual phone.
    for ((width, height), density) in &SIZES[..10] {
        let place = Place::open((*width, *height), *density).unwrap();
        // With letters as large as the display would have them: 8 points wide and 16 high.
        assert!(f64::from(place.scale) >= density - 0.5, "{width} x {height}: {place:?}");
        assert!(place.across() >= MADE_FOR[0] && place.down() >= MADE_FOR[1], "{width} x {height}: {place:?}");
    }
    assert_eq!(Place::open((0, 0), 2.0), None);
    assert_eq!(Place::open((90, 160), 2.0), None, "there is no room for anything");
}

/// If a window becomes so small that there is no room for it, it is gone, and a finger there is no finger on it. That takes one picture,
/// and none after it.
#[test]
fn it_is_gone_where_there_is_no_room() {
    let mut sheet = Sheet::<u8>::new();
    let place = Place::closed((360, 800), 1.0);
    let at = (40.0, 40.0);
    assert_eq!(sheet.goes_to(place), place);
    sheet.show(place.expect("there is room"), true);
    assert_eq!((sheet.changes(), sheet.takes(1, Phase::Down, at, 1.0, Instant::now())), (1, Some(None)));
    for _ in 0..2 {
        assert_eq!(sheet.goes_to(Place::closed((90, 160), 2.0)), None);
        assert_eq!((sheet.place, sheet.changes(), sheet.is_time(false)), (None, 2, false));
        assert_eq!(sheet.takes(2, Phase::Down, at, 1.0, Instant::now()), None);
    }
}

#[test]
fn the_button_that_opens_it_is_off_the_corner() {
    for (size, density) in SIZES {
        let Some(place) = Place::closed(size, density) else {
            assert_eq!(Place::open(size, density), None);
            continue;
        };
        let points = |pixels: u32| f64::from(pixels) / density;
        // (And off a bar at the side.)
        let left = if size.0 > size.1 { 48.0..49.5 } else { 24.0..25.5 };
        assert!(left.contains(&points(place.at[0])) && (24.0..25.5).contains(&points(place.at[1])), "{size:?}: {place:?}");
        let sides = [place.columns * 8 * place.scale, place.rows * 16 * place.scale].map(points);
        assert!(sides.into_iter().all(|side| (48.0..110.0).contains(&side)), "{size:?} at {density}: {sides:?}");
    }
}

#[test]
fn a_text_is_cut_where_it_can_be() {
    let rows = |text: &str, across: u32| {
        let mut all = Vec::new();
        let count = rows_of(text, across, |nth, part| {
            assert_eq!(nth as usize, all.len());
            all.push(part.to_string());
        });
        assert_eq!(count as usize, all.len());
        all
    };
    assert_eq!(rows("", 10), [""]);
    assert_eq!(rows("ten of ten", 10), ["ten of ten"]);
    assert_eq!(rows("one two three four", 10), ["one two", "three", "four"]);
    assert_eq!(rows("abcdefghijklmnopqrstuvwxyz", 10), ["abcdefghij", "klmnopqr", "stuvwxyz"]);
    // A space near the beginning is no reason for a row that is nearly empty.
    assert_eq!(rows("a bcdefghijklmnop", 10), ["a bcdefghi", "jklmnop"]);
    assert_eq!(rows("47.0° 8.0° × 2", 10), ["47.0° 8.0°", "× 2"]);
    for across in 1..40 {
        let text = "The GPU of this phone made in 1234 ms what-is-a-very-long-word-without-any-space and more";
        let parts = rows(text, across);
        assert_eq!(parts.concat().replace(' ', ""), text.replace(' ', ""), "nothing is lost");
        let long = |(nth, part): (usize, &String)| part.chars().count() <= if nth == 0 { across } else { across.max(3) - 2 } as usize;
        assert!(parts.iter().enumerate().all(long), "{across}: {parts:?}");
    }
}

#[test]
fn a_line_is_cut_off_and_never_in_a_letter() {
    assert_eq!(Line::of(format_args!("{} {:.1}", "a", 1.25)).text(), "a 1.2");
    let long = Line::of(format_args!("{}{}", "x".repeat(199), "°°"));
    assert_eq!(long.text(), "x".repeat(199), "there is no room for half of one");
}

/// What is moved up behind the tabs cannot be seen there, nor touched.
#[test]
fn what_scrolls_stays_in_its_rows() {
    let place = Place::open((1080, 2340), 2.6).unwrap();
    let (mut cells, mut buttons) = ([0; MAX_CELLS], Buttons::NONE);
    let mut paper = Paper::new(&mut cells, &mut buttons, place, None);
    paper.button([0, 0], 10, "tab", Color::Button, 1);
    paper.below(3, 2);
    paper.button([0, 0], 10, "half", Color::Button, 2);
    paper.button([20, 40], 10, "far", Color::Button, 3);
    assert_eq!(paper.wanted, 43);
    assert_eq!(buttons.at((4, 2)), Some(1));
    assert_eq!(buttons.at((4, 3)), Some(2), "its last row");
    assert_eq!(buttons.at((4, 4)), None);
    let place_of = |does| buttons.all[..buttons.count].iter().flatten().find(|button| button.does == does).map(|it| [it.columns, it.rows]);
    assert_eq!((place_of(2), place_of(3)), (Some([[0, 10], [3, 4]]), None));
    let row = |row: u32| cells[(row * place.columns) as usize..][..10].iter().map(|word| word & 0xff).collect::<Vec<_>>();
    assert_eq!(row(2), row(3), "the lower edge of both");
    assert!(row(4).iter().all(|letter| *letter == 32));
}

const MS: u64 = 1_000_000;
const AT_60: f64 = 1.0 / 60.0;

fn stats(gpu_ms: u64, cpu_ms: u64) -> FrameStats {
    FrameStats { gpu_ns: Some(gpu_ms * MS), cpu_build_ns: cpu_ms * MS / 2, cpu_record_ns: cpu_ms * MS / 2, ..FrameStats::default() }
}

fn after(at: Instant, time: Duration) -> Instant {
    at.checked_add(time).expect("a time")
}

/// Pictures so many milliseconds after each other, with their costs.
fn pictures(numbers: &mut Numbers, from: Instant, every: &[(u64, u64, u64)]) -> Instant {
    every.iter().fold(from, |at, (later, gpu, cpu)| {
        let at = after(at, Duration::from_millis(*later));
        numbers.picture(&stats(*gpu, *cpu), (1, 1.0), None, at, AT_60);
        at
    })
}

/// Nothing moves for long enough, and the best picture is drawn, and one for the panel. The time after that.
fn rest(numbers: &mut Numbers, from: Instant) -> Instant {
    assert!(!numbers.rests(after(from, OVER_AFTER - Duration::from_millis(1))) && !numbers.are_over(), "too soon");
    let at = after(from, OVER_AFTER);
    assert!(numbers.rests(at) && numbers.are_over(), "it is news that nothing moves any more");
    assert!(!numbers.rests(after(at, A_SECOND)), "but once");
    (0..2).for_each(|_| numbers.another());
    at
}

/// Worked out by hand: a second of pictures at 50 in a second, of which the first two seconds do not count any more.
#[test]
fn a_sum_is_of_the_last_second_of_a_movement() {
    let (mut numbers, begin) = (Numbers::new(), Instant::now());
    assert_eq!(numbers.sum(), Sum::default());
    let at = pictures(&mut numbers, begin, &[(0, 99, 99); 50]);
    let at = pictures(&mut numbers, at, &[(20, 90, 90); 60]);
    let mut second = [(20, 8, 2); 50];
    (second[10], second[40]) = ((20, 15, 2), (20, 8, 7));
    let at = pictures(&mut numbers, at, &second);
    let sum = numbers.sum();
    assert_eq!((sum.pictures, sum.gpu, sum.cpu, sum.late), (50, Some([8000, 15000]), [2000, 7000], 0));
    assert!((sum.rate - 50.0).abs() < 1.0e-6, "{sum:?}");
    // After a rest another movement begins, and the one before has no say any more.
    let at = rest(&mut numbers, at);
    let at = pictures(&mut numbers, at, &[(900, 3, 1), (17, 3, 1), (17, 4, 1), (70, 5, 1)]);
    let sum = numbers.sum();
    assert_eq!((sum.pictures, sum.gpu, sum.late), (4, Some([4000, 5000]), 1));
    assert!((sum.rate - 3.0e3 / 104.0).abs() < 1.0e-6, "{sum:?}");
    assert_eq!(
        numbers.newest().take(2).map(|shot| (shot.gpu, shot.is_late)).collect::<Vec<_>>(),
        [(Some(5000), true), (Some(4000), false)]
    );
    // Where the GPU does not tell, nothing is said of it.
    let at = rest(&mut numbers, at);
    for nth in 1..=10 {
        numbers.picture(&FrameStats::default(), (0, 1.0), None, after(at, nth * Duration::from_millis(20)), AT_60);
    }
    let sum = numbers.sum();
    assert_eq!((sum.pictures, sum.gpu), (10, None));
    assert!((sum.rate - 50.0).abs() < 1.0e-6, "{sum:?}");
}

/// Whoever drags the map until it lags looks at the panel then. The finger lies still meanwhile, and rolls a little when it goes.
#[test]
fn a_finger_that_rolls_off_takes_nothing_away() {
    let mut numbers = Numbers::new();
    // The first movement of all is a short one, and there is nothing else to tell of.
    let at = pictures(&mut numbers, Instant::now(), &[(17, 5, 2); 2]);
    assert_eq!((numbers.sum().pictures, numbers.sum().tells), (2, false));
    let at = rest(&mut numbers, at);
    let at = pictures(&mut numbers, at, &[(40, 38, 2); 30]);
    let sum = numbers.sum();
    assert_eq!((sum.pictures, sum.gpu, sum.tells), (25, Some([38_000; 2]), true));
    let looks = |numbers: &Numbers| (numbers.sum(), numbers.newest().count(), numbers.last.vertices, numbers.tier, numbers.seen_after);
    let before = looks(&numbers);
    assert_eq!(before.1, 30);
    // It rolls off, twice, and then somebody taps the map.
    let mut at = rest(&mut numbers, at);
    for few in [1, 2, 6] {
        for _ in 0..few {
            at = after(at, Duration::from_millis(16));
            let odd = FrameStats { gpu_ns: Some(1), vertices: 7, ..FrameStats::default() };
            numbers.picture(&odd, (3, 1.0), Some(A_SECOND), at, AT_60);
            assert_eq!((looks(&numbers), numbers.are_over()), (before, false), "{few}");
        }
        at = rest(&mut numbers, at);
        assert_eq!(looks(&numbers), before, "{few}");
    }
    // One that is long enough takes its place, with its first picture, too.
    pictures(&mut numbers, at, &[(17, 5, 2); 8]);
    let sum = numbers.sum();
    assert_eq!((sum.pictures, sum.gpu, numbers.newest().count(), numbers.tier), (8, Some([5000; 2]), 38, 1));
}

/// Whatever it says of a movement is there as a whole on all phones that are usual now, and nothing lies over it.
#[test]
fn a_sentence_is_there_as_a_whole() {
    let phones =
        [((1080, 2340), 2.625), ((1920, 1080), 2.625), ((720, 1280), 2.0), ((1280, 720), 2.0), ((904, 2316), 2.625), ((2316, 904), 2.625)];
    let mut sentences = std::collections::BTreeSet::new();
    // GPU and CPU of all but one, those of that one, how long after each other, fixed quality, tier, programs.
    for (gpu, cpu, worst_gpu, worst_cpu, every, fixed, tier, programs) in [
        (5, 1, 5, 1, 17, false, 1, 0),
        (20, 1, 20, 1, 34, false, 1, 0),
        (20, 1, 20, 1, 34, true, 1, 0),
        (20, 1, 20, 1, 34, false, 0, 0),
        (5, 12, 5, 12, 34, false, 1, 0),
        (5, 1, 40, 1, 34, false, 1, 0),
        (5, 1, 5, 40, 34, false, 1, 0),
        (5, 1, 5, 1, 34, false, 1, 0),
        (5, 1, 5, 1, 34, false, 1, 3),
        (1240, 1, 1240, 1, 1240, true, 3, 0),
        // One that does not say how long it takes.
        (0, 1, 0, 1, 34, false, 1, 0),
    ] {
        for (size, density) in phones {
            let place = Place::open(size, density).expect("there is room");
            let mut panel = Panel::new();
            (panel.is_open, panel.page) = (true, Page::Now);
            let mut at = Instant::now();
            for nth in 0..40 {
                at = after(at, Duration::from_millis(every));
                let (gpu, cpu) = if nth == 30 { (worst_gpu, worst_cpu) } else { (gpu, cpu) };
                let of_all = stats(gpu, cpu);
                let gpu_ns = of_all.gpu_ns.filter(|_| gpu > 0);
                let stats = FrameStats { pipelines_created: if nth == 30 { programs } else { 0 }, gpu_ns, ..of_all };
                panel.numbers.picture(&stats, (tier, if tier == 0 { least_share([1080, 2340]) } else { 1.0 }), None, at, AT_60);
            }
            panel.numbers.rests(after(at, A_SECOND));
            let facts = Facts { fixed_tier: fixed.then_some(tier), ..facts() };
            let sentence = why(&panel.numbers.sum(), AT_60, tier, fixed).1;
            sentences.insert(sentence);
            for (page, wanted) in [(Page::Now, sentence), (Page::Now, "at rest"), (Page::Do, "Looks wrong? Mark it at once.")] {
                panel.page = page;
                panel.write(place, &facts);
                let rows = text(&panel, place);
                assert!(rows.iter().any(|row| row.contains(wanted)), "{size:?} at {density}: {wanted:?} is not in {rows:#?}");
            }
        }
    }
    assert_eq!(sentences.len(), 10, "{sentences:#?}");
}

/// The page after a failed start has the picture to itself: in the middle of it, off its corners, with buttons that a finger can hit
/// without looking twice, and with every word that it has to say, however long the last words of that start were.
#[test]
fn a_page_after_a_failed_start_fits_everywhere() {
    let how = "It has crashed: signal 11 (SIGSEGV), code 1, address 0x0000000000000008, in thread atlas. Before that it has said: \
               makes a program: what draws the names, for a pass with land, for a display that is turned by a quarter, with samples and \
               without depth, and that is all that was there when it ended at last";
    let phones = [
        ((1080, 2340), 2.625),
        ((2340, 1080), 2.625),
        ((720, 1280), 2.0),
        ((1280, 720), 2.0),
        ((904, 2316), 2.625),
        ((2316, 904), 2.625),
        ((1080, 1080), 2.625),
        ((1600, 2560), 2.0),
        ((360, 640), 1.0),
        ((1080, 2400), 4.0),
        // Everything twice as large as usual.
        ((1080, 2340), 5.25),
        ((720, 1600), 4.0),
    ];
    for ((width, height), density) in phones {
        let mut page = failed::Page::new(how);
        for log in [failed::Log::Waits, failed::Log::Wanted, failed::Log::Saved, failed::Log::Refused] {
            page.log = log;
            page.said = Line::of(format_args!("Saved: Atlas 2026-12-25 13.28.22.txt in Download/Atlas"));
            page.write((width, height), density);
            let place = page.place.expect("a place");
            let what = format!("{width} x {height} at {density}, {log:?}, {place:?}");
            let end = [place.at[0] + place.columns * CELL[0] * place.scale, place.at[1] + place.rows * CELL[1] * place.scale];
            let corner = 24.0 * density;
            assert!(place.at.iter().all(|at| f64::from(*at) >= corner.floor()), "{what}");
            assert!(f64::from(width - end[0]) >= corner.floor() && f64::from(height - end[1]) >= corner.floor(), "{what}");
            assert!((width - end[0]).abs_diff(place.at[0]) <= 1 && (height - end[1]).abs_diff(place.at[1]) <= 1, "{what}");

            // What a hand paints is what the page says: the rows of memory are longer than those of the picture, the last one is not, and
            // nobody writes where there is no picture.
            let (row, wide) = (width as usize + 5, width as usize);
            let mut pixels = vec![7; row * (height as usize - 1) + wide];
            page.paint((width, height), row, &mut pixels);
            assert!(
                pixels.chunks(row).all(|row| row[..wide].iter().all(|p| p >> 24 == 255) && row[wide..].iter().all(|p| *p == 7)),
                "{what}"
            );
            let picture: Vec<[u8; 3]> =
                pixels.chunks(row).flat_map(|row| &row[..wide]).map(|p| [*p as u8, (p >> 8) as u8, (p >> 16) as u8]).collect();
            let grid = Grid { at: place.at, columns: place.columns, rows: place.rows, scale: place.scale, ..Grid::NONE };
            let seen = e2e::panel::read(&picture, width, &grid);
            let words = seen.iter().map(|row| row.trim()).collect::<Vec<_>>().join(" ");
            let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
            let (says, buttons): (&[&str], &[(&str, Does)]) = match log {
                failed::Log::Waits => {
                    (&[how, "only those you send it to will see it."], &[("SAVE AND SHARE THE LOG", Does::Share), ("NOT NOW", Does::Leave)])
                }
                failed::Log::Wanted => (&["Getting the log ready ..."], &[]),
                _ => (
                    &["Saved: Atlas 2026-12-25 13.28.22.txt in Download/Atlas", "The next start will be an ordinary one."],
                    &[("CLOSE", Does::Leave)],
                ),
            };
            for says in says {
                assert!(words.contains(says), "{what}: {says:?} is not in {seen:#?}");
            }
            assert_eq!(page.buttons.count, buttons.len(), "{what}");
            for (label, does) in buttons {
                let button = page.buttons.all.iter().flatten().find(|button| button.does == *does).expect("it is there");
                let points = |cells: [u32; 2], cell: u32| f64::from((cells[1] - cells[0]) * cell * place.scale) / density;
                assert!(points(button.rows, CELL[1]) >= 48.0 && points(button.columns, CELL[0]) >= 48.0, "{what}: {label}");
                assert!(button.rows[1] <= place.rows && button.columns[1] <= place.columns, "{what}: {label}");
                let there = (button.rows[0]..button.rows[1]).any(|row| {
                    let row: String = seen[row as usize].chars().skip(button.columns[0] as usize).collect();
                    row.contains(label)
                });
                assert!(there, "{what}: {label} is not on it: {seen:#?}");
            }
        }
    }
}

/// A button does something if a finger goes down and up on it, and no other finger has a say in that. While it is down the button looks
/// different.
#[test]
fn a_page_after_a_failed_start_has_buttons() {
    let mut page = failed::Page::new("The last that it has said: has a window of 1080 x 2340");
    page.write((1080, 2340), 2.625);
    let middle = |page: &failed::Page<'_>, does: Does| {
        let (place, button) = (page.place.unwrap(), *page.buttons.all.iter().flatten().find(|button| button.does == does).unwrap());
        let along = |at: u32, cells: [u32; 2], cell: u32| f64::from(at) + f64::from((cells[0] + cells[1]) * cell * place.scale) / 2.0;
        (along(place.at[0], button.columns, CELL[0]), along(place.at[1], button.rows, CELL[1]))
    };
    let (share, leave) = (middle(&page, Does::Share), middle(&page, Does::Leave));
    let before = page.cells;
    assert_eq!(page.finger(1, Phase::Down, share), (None, true));
    page.write((1080, 2340), 2.625);
    assert_ne!(page.cells, before, "nobody sees that a finger is on it");
    assert_eq!(page.finger(2, Phase::Down, leave), (None, false));
    assert_eq!(page.finger(2, Phase::Up, leave), (None, false), "another finger");
    assert_eq!(page.finger(1, Phase::Moved, leave), (None, false));
    assert_eq!(page.finger(1, Phase::Up, leave), (None, true), "it has left the button");
    page.write((1080, 2340), 2.625);
    assert_eq!(page.cells, before);
    for (at, does) in [(share, Some(Does::Share)), (leave, Some(Does::Leave)), ((1.0, 1.0), None)] {
        page.finger(1, Phase::Down, at);
        assert_eq!(page.finger(1, Phase::Up, at).0, does);
    }
    page.finger(1, Phase::Down, leave);
    assert_eq!(page.finger(1, Phase::Cancelled, leave).0, None, "the system has taken it");
}

/// Taps on the map that slip a little tell nothing, however many there are, also not of each other.
#[test]
fn taps_tell_nothing() {
    let mut numbers = Numbers::new();
    let mut at = Instant::now();
    let says = |numbers: &Numbers| why(&numbers.sum(), AT_60, 1, false).1;
    for tap in 1..=3 {
        at = pictures(&mut numbers, at, &[(17, 5, 2)]);
        assert_eq!((says(&numbers), numbers.newest().count()), ("Too short a movement to tell", 1), "{tap}");
        at = rest(&mut numbers, at);
        assert_eq!(says(&numbers), "Too short a movement to tell", "{tap}");
    }
    at = pictures(&mut numbers, at, &[(17, 5, 2); 2]);
    assert_eq!(says(&numbers), "Too short a movement to tell", "a longer one begins");
    at = pictures(&mut numbers, at, &[(17, 5, 2); 58]);
    assert_eq!(says(&numbers), "As fast as the display");
    at = rest(&mut numbers, at);
    pictures(&mut numbers, at, &[(17, 5, 2)]);
    assert_eq!((says(&numbers), numbers.newest().count()), ("As fast as the display", 60));
}

/// The time in which a finger lies still is nobody's fault. And there are displays that show more pictures in a second than the
/// glass feels movements.
#[test]
fn who_waits_for_the_finger_is_not_slow() {
    let mut numbers = Numbers::new();
    let at = pictures(&mut numbers, Instant::now(), &[(17, 5, 2); 20]);
    assert!(!numbers.rests(after(at, Duration::from_millis(100))));
    let at = pictures(&mut numbers, at, &[(200, 5, 2)]);
    pictures(&mut numbers, at, &[(17, 5, 2); 5]);
    let sum = numbers.sum();
    assert_eq!((sum.pictures, sum.waited, sum.late), (26, 1, 0), "one movement");
    assert!((sum.rate - 1000.0 / 17.0).abs() < 1.0e-6, "{sum:?}");
    assert_eq!(why(&sum, AT_60, 1, false).1, "As fast as the display");

    let (mut numbers, mut at) = (Numbers::new(), Instant::now());
    for _ in 0..30 {
        numbers.rests(after(at, Duration::from_millis(9)));
        at = after(at, Duration::from_millis(16));
        numbers.picture(&stats(3, 1), (1, 1.0), None, at, 1.0 / 120.0);
    }
    let sum = numbers.sum();
    assert_eq!((sum.pictures, sum.waited, sum.late), (30, 29, 0));
    assert!((sum.rate - 62.5).abs() < 1.0e-6, "{sum:?}");
    assert_eq!(why(&sum, 1.0 / 120.0, 1, false).1, "As fast as the finger");
}

/// Where each picture takes longer than a second the panel is needed most.
#[test]
fn it_says_something_however_slow_it_is() {
    let mut numbers = Numbers::new();
    pictures(&mut numbers, Instant::now(), &[(2000, 1900, 3); 9]);
    let sum = numbers.sum();
    assert_eq!((sum.pictures, sum.rate, sum.gpu), (AT_LEAST, 0.5, Some([1_900_000; 2])));
    assert_eq!(why(&sum, AT_60, 0, false).1, "Slow: the GPU, at least quality");
}

/// More pictures than are remembered, on a display that shows 144 in a second.
#[test]
fn a_fast_display_is_no_harm() {
    let mut numbers = Numbers::new();
    pictures(&mut numbers, Instant::now(), &[(7, 2, 1); 1000]);
    let sum = numbers.sum();
    assert_eq!((sum.pictures, numbers.newest().count()), (PICTURES, PICTURES));
    assert!((sum.rate - 1000.0 / 7.0).abs() < 1.0e-6);
}

#[test]
fn it_says_what_holds_it_up() {
    let says = |every: &[(u64, u64, u64)], tier: u8, fixed: bool, programs: u32| {
        let mut numbers = Numbers::new();
        pictures(&mut numbers, Instant::now(), every);
        why(&Sum { programs, ..numbers.sum() }, AT_60, tier, fixed).1
    };
    assert_eq!(says(&[(17, 5, 2); 2], 1, false, 0), "Too short a movement to tell");
    assert_eq!(says(&[], 1, false, 0), "Nothing moved yet: drag the map");
    assert_eq!(says(&[(17, 5, 2); 60], 1, false, 0), "As fast as the display");
    // One late one in a second is no news, and neither is a program that nobody waited for.
    let mut one = [(17, 5, 2); 58];
    one[30].0 = 34;
    assert_eq!(says(&one, 1, false, 1), "As fast as the display");
    assert_eq!(says(&[(33, 30, 2); 30], 2, false, 0), "Slow: too much for the GPU");
    assert_eq!(says(&[(33, 30, 2); 30], 2, true, 0), "Slow: the GPU, at fixed quality");
    assert_eq!(says(&[(33, 30, 2); 30], 0, false, 0), "Slow: the GPU, at least quality");
    assert_eq!(says(&[(33, 30, 2); 30], 0, false, 3), "Slow: the driver made programs");
    assert_eq!(says(&[(33, 9, 20); 30], 1, false, 0), "Slow: the program, not the GPU");
    assert_eq!(says(&[(33, 9, 2); 30], 1, false, 0), "Slow: neither GPU nor program");
    // A GPU that does not say how long it takes is not said to be quick.
    let silent = |cpu| Sum { pictures: 30, rate: 30.0, gpu: None, cpu: [cpu; 2], late: 29, tells: true, ..Sum::default() };
    assert_eq!(why(&silent(2_000), AT_60, 1, false).1, "Slow: not the program");
    assert_eq!(why(&silent(20_000), AT_60, 1, false).1, "Slow: the program, not the GPU");
    let some = |gpu, cpu| [[(17, 9, 2); 3], [(40, gpu, cpu); 3], [(17, 9, 2); 3]].concat();
    assert_eq!(says(&some(30, 2), 1, false, 0), "Uneven: the GPU, at times");
    assert_eq!(says(&some(9, 30), 1, false, 0), "Uneven: the program, at times");
}

/// Every number of the page, in its unit, worked out by hand from what the pictures took.
#[test]
fn every_number_is_the_right_one() {
    let mut panel = Panel::new();
    let mut at = Instant::now();
    for nth in 0..60 {
        at = after(at, Duration::from_millis(20));
        let (gpu, cpu) = if nth == 40 { (33, 7) } else { (8, 2) };
        // (Two of the triangles and one of the draws are the panel's own.)
        let of_all = FrameStats { vertices: 3 * 1234 + 6, draw_calls: 57, ..stats(gpu, cpu) };
        panel.numbers.picture(&of_all, (1, 1.0), Some(Duration::from_micros(45_600)), at, AT_60);
    }
    let facts =
        Facts { look: Look { lat: -47.123_44, lon: 128.123_46, height: 12_345_678.0, heading: 45.4, pitch: -12.6, roll: 0.0 }, ..facts() };
    panel.write(PLACE, &facts);
    let closed = text(&panel, PLACE);
    for says in ["50/s", "8 ms"] {
        assert!(closed.iter().any(|row| row.contains(says)), "{says}: {closed:#?}");
    }
    (panel.is_open, panel.page) = (true, Page::Now);
    panel.write(PLACE, &facts);
    let rows = text(&panel, PLACE);
    for (name, says) in [
        ("GPU", "8.0 ms, at worst 33.0"),
        ("CPU", "2.0 ms, at worst 7.0"),
        ("finger", "seen after 46 ms"),
        ("quality", "2 of 4, by itself"),
        ("picture", "1080 # 2340, 60 a second"),
        ("triangles", "1234 in 56 draws"),
        ("GPU memory", "123.5 MB"),
        ("heat", "light"),
        ("place", "-47.1234# 128.1235#"),
        ("height", "12345.7 km"),
        ("looks", "to 45#, 13# down"),
    ] {
        // (All of them begin in the same column.)
        let row = rows.iter().find_map(|row| row.trim().strip_prefix(&format!("{name:12}"))).unwrap_or_else(|| panic!("{name}: {rows:#?}"));
        assert_eq!(row.trim(), says, "{name}");
    }
    assert!(rows.iter().any(|row| row.contains("16.7 ms are in time; late")), "{rows:#?}");
}

/// How much of a picture's width and height the smallest world has that there is for it.
fn least_share(size: [u32; 2]) -> f64 {
    scale::share(size, scale::world(size, scale::SMALLEST).expect("a smaller world"))
}

/// The row that begins with this, without that. (`#` is what is no letter.)
fn said_of(name: &str, panel: &mut Panel, facts: &Facts<'_>) -> String {
    (panel.is_open, panel.page) = (true, Page::Now);
    panel.write(PLACE, facts);
    let rows = text(panel, PLACE);
    let row = rows.iter().find_map(|row| row.trim().strip_prefix(&format!("{name:12}")));
    row.unwrap_or_else(|| panic!("{name}: {rows:#?}")).trim().to_string()
}

/// How many pixels the world had while something moved is beside the size of the picture, and only if they were fewer. At rest it always has
/// all of them, and so what it has in the picture on show would say nothing.
#[test]
fn it_says_how_large_the_world_was() {
    for (share, says) in [(1.0, "1080 # 2340, 60 a second"), (0.724, "1080 # 2340, world 72%, 60/s"), (0.5, "1080 # 2340, world 50%, 60/s")]
    {
        let mut panel = Panel::new();
        assert_eq!(said_of("picture", &mut panel, &facts()), "1080 # 2340, 60 a second");
        let mut at = Instant::now();
        for _ in 0..40 {
            at = after(at, Duration::from_millis(20));
            panel.numbers.picture(&stats(8, 2), (1, share), None, at, AT_60);
        }
        assert_eq!(said_of("picture", &mut panel, &facts()), says);
        panel.numbers.another();
        panel.numbers.rests(after(at, A_SECOND));
        assert_eq!(said_of("picture", &mut panel, &facts()), says, "at rest it says what it was");
    }
}

/// "At least quality" is the end: nothing is left that could make it faster. As long as the world can still have fewer pixels it is not. How few it can
/// have goes by whole steps, and so by the size of the picture: here there is one where that is less than a half, and one where it is more.
#[test]
fn at_least_quality_nothing_is_left_to_give_up() {
    let (least, more) = ("Slow: the GPU, at least quality", "Slow: too much for the GPU");
    let [small, large] = [[1080, 2340], [1440, 3120]].map(least_share);
    assert!(small < 0.5 && large > 0.5, "{small} and {large}");
    for (tier, share, fixed_scale, enlarges, says) in [
        (0, small, None, true, least),
        (1, small, None, true, more),
        (0, 0.6, None, true, more),
        // All pixels, or so many, because somebody wants that, or because this GPU cannot do it.
        (0, 1.0, Some(1.0), true, least),
        (0, 0.7, Some(0.7), true, least),
        (0, 1.0, None, false, least),
        (1, 1.0, None, false, more),
    ] {
        let (mut panel, mut at) = (Panel::new(), Instant::now());
        for _ in 0..40 {
            at = after(at, Duration::from_millis(34));
            panel.numbers.picture(&stats(30, 1), (tier, share), None, at, AT_60);
        }
        (panel.is_open, panel.page) = (true, Page::Now);
        panel.write(PLACE, &Facts { fixed_scale, enlarges, ..facts() });
        let rows = text(&panel, PLACE);
        assert!(rows.iter().any(|row| row.contains(says)), "{tier} {share} {fixed_scale:?} {enlarges}: {rows:#?}");
        // (On a larger display the least there is is another one.)
        if share == small {
            let mut write = |share: f64| {
                panel.numbers.share = share;
                panel.write(PLACE, &Facts { size: (1440, 3120), fixed_scale, enlarges, ..facts() });
                text(&panel, PLACE).iter().any(|row| row.contains(says))
            };
            assert_eq!([write(large), write(large + 0.01)], [true, tier > 0]);
        }
    }
}

/// "Full res" is on if the world has all pixels whatever moves, and not there if this GPU could not do with fewer anyway. The exposure is on
/// the page with what there is to do.
#[test]
fn full_res_is_a_switch() {
    let color = |facts: &Facts<'_>, page: Page, does: What| {
        let mut panel = Panel::new();
        (panel.is_open, panel.page) = (true, page);
        panel.write(PLACE, facts);
        let buttons = panel.sheet.buttons.all[..panel.sheet.buttons.count].iter().flatten().filter(|button| button.does == does);
        let [button] = buttons.collect::<Vec<_>>()[..] else { panic!("not one button for {does:?}") };
        let row = (button.rows[0] + (button.rows[1] - button.rows[0]) / 2) * PLACE.columns;
        let cells = &panel.sheet.drawn[(row + button.columns[0]) as usize..(row + button.columns[1]) as usize];
        let sign = ['●', '○', '–'].into_iter().find(|sign| cells.iter().any(|word| word & 0xff == paper::letter(*sign)));
        (sign.expect("a sign"), cells[1] >> 12 & 15)
    };
    let (on, off) = (Color::ButtonOn as u32, Color::Button as u32);
    for (fixed_scale, enlarges, says) in [
        (None, true, ('○', off)),
        (Some(1.0), true, ('●', on)),
        (Some(0.7), true, ('○', off)),
        (None, false, ('–', off)),
        (Some(1.0), false, ('–', off)),
    ] {
        let facts = Facts { fixed_scale, enlarges, ..facts() };
        assert_eq!(color(&facts, Page::Parts, What::Key(Key::Digit5)), says, "{fixed_scale:?} {enlarges}");
    }
    for (exposure_by_itself, says) in [(true, ('●', on)), (false, ('○', off))] {
        assert_eq!(color(&Facts { exposure_by_itself, ..facts() }, Page::Do, What::Key(Key::X)), says);
    }
}

/// In the graph the newest picture is on the right. The lower two of its three rows are the time that the display leaves for one, and one that
/// came late has another colour.
#[test]
fn a_graph_says_when_it_was_too_much() {
    let mut panel = Panel::new();
    (panel.is_open, panel.page) = (true, Page::Now);
    // With 60 pictures a second 25 ms are all of its height, and that has 24 steps.
    let at = pictures(&mut panel.numbers, Instant::now(), &[(20, 8, 2); 10]);
    pictures(&mut panel.numbers, at, &[(20, 1, 1), (20, 16, 2), (20, 17, 2), (40, 99, 2), (20, 5, 2)]);
    panel.write(PLACE, &facts());
    let column = |back: u32| {
        let word = |row: u32| panel.sheet.drawn[((PLACE.button + 3 + row) * PLACE.columns + PLACE.columns - back) as usize];
        [0, 1, 2].map(|row| (word(row) & 0xff, word(row) >> 8 & 15, word(row) >> 12 & 15))
    };
    let nothing = u32::from(b' ');
    for (back, high, is_late) in [(1, 5, false), (2, 24, true), (3, 17, false), (4, 16, false), (5, 1, false), (6, 8, false)] {
        let color = if is_late { Color::Late } else { Color::Title } as u32;
        let bars = [16, 8, 0].map(|below: u32| if high > below { glyph::bar((high - below).min(8)) } else { nothing });
        assert_eq!(column(back).map(|(which, ..)| which), bars, "the {back}. from the right");
        assert!(column(back).iter().all(|(which, ink, _)| *which == nothing || *ink == color), "the {back}. from the right");
        // What is over the time for a picture stands on something else than what is in it.
        let ground = column(back).map(|(.., ground)| ground);
        assert!(ground[0] != ground[1] && ground[1] == ground[2], "{ground:?}");
    }
    assert_eq!(column(16).map(|(which, ..)| which), [nothing; 3], "that is before the first one");
}
