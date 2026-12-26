//! Whether the GPU draws the same picture twice the same, for the debug package.
//!
//! Nothing in a picture is left to chance: out of the same numbers come the same bits, on every GPU that does as it is told. If they do
//! not, the driver has made something else of a program than what stands in it. Whoever looks at such a picture may see
//! that something is wrong, or may not, and cannot say whose fault it is. This can. (A phone had drawn northern lights wrong, each time
//! in another way. All else that it drew was the same to the last bit.)
//!
//! It cannot tell a picture that is wrong in the same way each time from one that is right.

use super::{AT_MOST, App, Case, MAX_TIER, MOUNTAINS, NIGHT, PLACES, Place, SMALLER, TOO_LONG, WITHOUT, scene};
use crate::{Args, complain, say};
use alloc::string::String;
use alloc::{format, vec::Vec};
use atlas_frame::Features;
use atlas_sys::Instant;
use atlas_window::Event;
use core::time::Duration;

/// Northern lights from so high that they come out of no image, but are worked out in each pixel. The Sun is right behind the Earth. If
/// any of the day were in sight, or of its last glow, the eyes would be used to that and see nothing of them. (From 15,000 km some is.)
pub static AFAR: Place =
    Place { name: "northern lights from afar", lat: 24.0, lon: 9.0, height: 1.2e7, heading: 0.0, pitch: -90.0, time: NIGHT };

/// At each place.
const ALWAYS: [(&str, Features); 3] = [("", Features::NONE), ("no air table", Features::AIR_TABLE), ("no air", Features::ATMOSPHERE)];

/// What came of two pictures.
enum Found {
    Same,
    /// So many pixels are not the same, of how many, and the first one: across and down.
    Unlike(usize, usize, [usize; 2]),
    /// The images of this window cannot be copied out of.
    Unreadable,
    /// The GPU cannot enlarge a smaller world. It has drawn one as large as the picture, as in all the others. (The log has that already.)
    Whole,
}

/// All that is drawn twice, in its order: at each place what is on, and then without this and that, as simple as it gets and as good.
/// The surface of the ground, if there is one, is looked at in front of the mountains alone. The world has all pixels, whatever somebody has said, but
/// in the last one: what enlarges a smaller world is a program as well, and what it draws a picture like any other.
fn cases(args: &Args, parts: Features) -> Vec<Case> {
    let only = [args.tier.min(MAX_TIER)];
    let tiers = if args.tier_given { &only[..] } else { &[0, MAX_TIER] };
    let flat = parts.without(Features::GROUND);
    let mut places: Vec<(&'static Place, Features)> = PLACES[..4].iter().chain([&AFAR]).map(|place| (place, flat)).collect();
    if parts != flat {
        places.push((MOUNTAINS, parts));
    }
    let mut cases = Vec::new();
    for (place, parts) in places {
        let here = WITHOUT.iter().filter(|(at, what, _)| PLACES[*at].name == place.name && *what != "no air");
        let here = here.map(|(_, what, missing)| (*what, missing.iter().fold(parts, |parts, part| parts.without(*part))));
        for (what, parts_left) in ALWAYS.map(|(what, missing)| (what, parts.without(missing))).into_iter().chain(here) {
            // (What is not there cannot be left out.)
            if what.is_empty() || parts_left != parts {
                let as_good = |tier: &u8| Case { place, what, tier: *tier, parts: parts_left, pieces: None, counts: false, scale: 1.0 };
                cases.extend(tiers.iter().map(as_good));
            }
        }
    }
    let (what, scale) = SMALLER[1];
    cases.push(Case { place: &PLACES[1], what, tier: tiers[0], parts: flat, pieces: None, counts: false, scale });
    cases
}

/// Draws all of it, a line of the log for each picture and one for all of them. `parts` are on, and `best` is for each of the places the
/// best quality in which a picture does not take too long.
pub fn look(app: &mut App, parts: Features, best: [u8; PLACES.len()]) -> Result<(), String> {
    let result = draws(app, parts, best);
    app.engine.stop_capturing();
    result
}

fn draws(app: &mut App, parts: Features, mut best: [u8; PLACES.len()]) -> Result<(), String> {
    let (begin, cases) = (Instant::now(), cases(app.args, parts));
    say(format_args!("draws each of {} pictures twice, to see whether it comes out the same", cases.len()));
    let mut afar = MAX_TIER;
    let (mut all, mut left_out, mut unlike, mut first, mut pixels) = (0, 0, 0, String::new(), Vec::new());
    // Nobody sees northern lights without their image near them who has not switched it off. On some GPUs they are noise then, which is known. So
    // what comes of these pictures is said apart: it is no reason to call a GPU wrong each time that somebody measures.
    let is_apart = |case: &Case| parts.contains(Features::AURORA_IMAGE) && !case.parts.contains(Features::AURORA_IMAGE);
    let mut noise = false;
    for case in &cases {
        let best = PLACES.iter().position(|place| place.name == case.place.name).map_or(&mut afar, |place| &mut best[place]);
        // (Where somebody has said how many pictures should count, it takes as long as it takes, as with the times.)
        if case.tier > *best || (app.args.frames <= 1 && begin.elapsed() >= AT_MOST) {
            left_out += 1;
            continue;
        }
        let Some((found, took)) = twice(app, case, &mut pixels)? else { return Ok(()) };
        if took.as_secs_f64() > TOO_LONG {
            *best = case.tier;
        }
        let name = format!("{} {}", case.place.name, case.what);
        let name = format!("{} in tier {}", name.trim_end(), case.tier + 1);
        all += usize::from(!is_apart(case) && !matches!(found, Found::Whole));
        match found {
            Found::Whole => {}
            Found::Same => say(format_args!("{name}: the same twice")),
            Found::Unlike(count, of, [x, y]) => {
                say(format_args!("{name}: {count} of {of} pixels differ, first at {x}, {y}"));
                if is_apart(case) {
                    noise = true;
                    continue;
                }
                if unlike == 0 {
                    first = name;
                }
                unlike += 1;
            }
            Found::Unreadable => {
                say(format_args!("no picture can be read back from this window, so nobody knows whether it comes out the same twice"));
                return Ok(());
            }
        }
    }
    if left_out > 0 {
        say(format_args!("({left_out} of them were not drawn: they take too long)"));
    }
    app.panel.unlike = [unlike, all];
    // (What went wrong stands at the beginning of a log that is handed on, and both of these are of that kind.)
    if noise {
        let is_never_seen = app.engine.parts(parts, app.has_table()).contains(Features::AURORA_IMAGE_ALWAYS);
        complain(
            "without their image the lights come out wrong on this GPU",
            if is_never_seen { "Atlas always takes them out of it" } else { "from far away Atlas draws them like that" },
        );
    }
    match unlike {
        0 => say(format_args!("every {}picture came out the same twice", if noise { "other " } else { "" })),
        _ => {
            complain(
                &format!("{unlike} of {all} pictures did not come out the same twice, first {first}"),
                "this GPU or its driver draws them wrongly",
            );
        }
    }
    Ok(())
}

/// Draws one of them twice, and how long the second one took. `first` is room for the first one. Nothing: somebody has ended the program.
fn twice(app: &mut App, case: &Case, first: &mut Vec<u8>) -> Result<Option<(Found, Duration)>, String> {
    // If something becomes of the window meanwhile, it begins anew.
    'anew: loop {
        first.clear();
        // (The same numbers for both: nothing may move in between.)
        let mut same = None;
        loop {
            let mut quit = false;
            app.window.poll(|event| quit |= event == Event::CloseRequested);
            if quit {
                app.quit = true;
                return Ok(None);
            }
            if !app.follow_window()? {
                app.window.wait(Duration::from_millis(250));
                continue 'anew;
            }
            let is_asked = app.engine.capture_next_frame();
            if !is_asked && app.engine.swapchain().is_some_and(|there| !there.can_capture) {
                return Ok(Some((Found::Unreadable, Duration::ZERO)));
            }
            app.window.wants_picture();
            let scene = *same.get_or_insert_with(|| scene(app, case, 0.0));
            let begin = Instant::now();
            let stats = app.draw(&scene, true)?;
            if stats.presents == 0 {
                continue 'anew;
            }
            app.window.picture_shown();
            if app.frame.scale != case.scale {
                return Ok(Some((Found::Whole, Duration::ZERO)));
            }
            // (Without this one's own pixels those of an older one would still be there.)
            let pixels = if stats.readback_bytes > 0 { app.engine.pixels() } else { &[] };
            if pixels.is_empty() || (!first.is_empty() && first.len() != pixels.len()) {
                continue 'anew;
            }
            if first.is_empty() {
                first.extend_from_slice(pixels);
                continue;
            }
            // As it was drawn: a display that is turned has its rows along the other side.
            let (width, height) = app.engine.turn().size(app.engine.size());
            return Ok(Some((compare(first, pixels, [width as usize, height as usize]), begin.elapsed())));
        }
    }
}

/// `size`: pixels across and down.
fn compare(one: &[u8], other: &[u8], [width, height]: [usize; 2]) -> Found {
    let all = width * height;
    let bytes = one.len() / all;
    let mut unlike = one.chunks_exact(bytes).zip(other.chunks_exact(bytes)).enumerate().filter(|(_, (a, b))| a != b).map(|(at, _)| at);
    match unlike.next() {
        None => Found::Same,
        Some(first) => Found::Unlike(1 + unlike.count(), all, [first % width, first / width]),
    }
}
