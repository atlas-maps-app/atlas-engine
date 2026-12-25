//! Today's controller and today's loop on the computed phone: what the controller promises, what
//! docs/parts/frame.md says of governors, and the table of docs/parts/pace.md.
#![forbid(unsafe_code)]

use atlas_frame::adaptive::Adaptive;
use atlas_geo::sun::sun_direction_ecef;
use atlas_globe::MAX_TIER;
use pace::flights::{ALL_RAYS, Flight, Moment, flights};
use pace::phone::{Governor, PHONES, Phone, Prices};
use pace::score::Score;
use pace::today::{FRAMES_IN_FLIGHT, GPU_SHARE, IN_TIME, LONGEST_WAIT, MOMENT, Picture, SUN_MOVED, fly};

/// The controller's T on a display of 60 Hz, in seconds.
const T: f64 = 0.85 / 60.0;

/// Nothing but ground, and always in motion.
fn ground(seconds: u32) -> Flight {
    Flight::over(Moment { ground: ALL_RAYS, moving: true, ..Moment::default() }, seconds)
}

/// The tiers of the pictures of a phone on which each takes such a part of T.
fn tiers(seconds: u32, first_tier: u8, takes: [f64; 4]) -> Vec<u8> {
    let phone = Phone { first_tier, ..Phone::plain(takes.map(|part| part * T)) };
    fly(&ground(seconds), &phone, 1).pictures.iter().map(|picture| picture.tier).collect()
}

#[test]
fn overload_costs_a_tier_every_five_pictures() {
    // Promised are three slow pictures if they take twice as long as they may. Their times come two
    // pictures late, and those of the tier before do not count.
    for takes in [2.0, 3.0, 20.0] {
        assert_eq!(tiers(10, 2, [takes; 4])[..12], [2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 0, 0], "{takes} T");
    }
    // Nine if it is a fifth.
    for takes in [1.2, 1.4, 1.7] {
        let first = tiers(10, 2, [takes; 4]).iter().position(|tier| *tier == 1);
        assert!(first.is_some_and(|n| (5..=9 + 2).contains(&n)), "{takes} T: {first:?}");
    }
}

#[test]
fn a_tier_is_tried_as_soon_as_promised() {
    let first = |takes: [f64; 4]| tiers(600, 2, takes).iter().position(|tier| *tier == 3).expect("the best tier");
    // At half of T after 41 pictures, and two later than that.
    assert!((30..=43).contains(&first([0.5, 0.5, 0.5, 0.9])));
    // At 0.7, 0.8 and 0.9 T, where nobody knows whether the next would fit, after minutes.
    for (takes, promised) in [(0.7, 17_400), (0.8, 22_800), (0.9, 30_900)] {
        let first = first([takes, takes, takes, 1.0]);
        assert!((10_000..=promised).contains(&first), "{takes} T: after {first} pictures");
    }
}

#[test]
fn tiers_change_as_rarely_as_promised_on_any_phone() {
    // Real flights, chance, and a governor in between; from a phone for which nothing fits to one for
    // which all does. The farther a tier is from the next, the more it is tried in vain: today's take 1.4 to 2.2
    // times what the one below takes, and one is crossed 28 times in ten minutes at the most. As long as they went
    // to the sun in steps it was up to 2.9 times, and 38 times. So that is flown, too.
    let in_steps = Prices { air: [1_356.0, 2_570.0, 4_664.0, 14_560.0], ..PHONES[1].prices };
    let flights = flights();
    let mut most = 0;
    for (step, prices) in (0..16).flat_map(|step| [(step, PHONES[1].prices), (step, in_steps)]) {
        let phone = Phone { speed: 40.0e9 * f64::from(1u32 << (step / 2)) * [1.0, 1.4][step as usize % 2], prices, ..PHONES[1] };
        for flight in &flights {
            let pictures = fly(flight, &phone, 7).pictures;
            let tiers: Vec<u8> = pictures.iter().filter(|picture| picture.moving).map(|picture| picture.tier).collect();
            for below in 0..MAX_TIER {
                let crossed = tiers.windows(2).filter(|pair| (pair[0] > below) != (pair[1] > below)).count();
                assert!(crossed <= 15 + tiers.len() / 480, "{}: {crossed} times in {}", flight.name, tiers.len());
                most = most.max(crossed);
            }
        }
    }
    assert!(most >= 10, "nothing in here puts the controller to the test: {most} times at the most");
}

/// How many frames it takes until the tier above is expected to fit, if a frame takes a part of T and the
/// ratio is not known: the doubt has to bring it from 3 down to 1 / part, and then it waits 480 frames
/// ("Why no tier is lost" in crates/atlas_frame/src/adaptive.rs).
fn doubt(part: f64) -> f64 {
    10_000.0 * (2.0 / (1.0 / part - 1.0)).ln() + 480.0
}

/// What a picture of each tier takes at the highest clock in what docs/parts/frame.md says of governors,
/// in parts of T.
const FITS: [f64; 4] = [0.10, 0.18, 0.30, 0.55];

#[test]
fn an_ideal_governor_that_takes_three_frames_hides_what_fits() {
    // Its clocks are eighths of the highest, from two on, and it knows at once which will do. That one
    // comes so many frames later. From which frame on is the best tier there for good?
    let holds_from = |goal: f64, later: usize, dearer: f64| {
        let mut quality = Adaptive::new(0, MAX_TIER);
        let (mut clocks, mut since) = (vec![1.0; later], 0);
        for frame in 1..=200_000 {
            let takes = dearer * FITS[usize::from(quality.tier())];
            quality.update((takes / clocks.remove(0) * 1.0e7) as u64, 10_000_000);
            clocks.push(((takes / goal * 8.0).ceil() / 8.0).clamp(0.25, 1.0));
            since = if quality.tier() < MAX_TIER { frame } else { since };
        }
        (since < 200_000).then(|| f64::from(since))
    };
    for goal in [0.8, 0.9] {
        // Tier 1 takes 0.72 T at the lowest clock, tier 2 0.8 T at the next.
        let expected = 30.0 + doubt(0.18 / 0.25) + doubt(0.30 / 0.375);
        for later in [1, 2] {
            let found = holds_from(goal, later, 1.0);
            assert!(found.is_some_and(|frame| (frame - expected).abs() < 20.0), "{goal}, {later}: {found:?}, not {expected}");
        }
        for later in [3, 6] {
            assert_eq!(holds_from(goal, later, 1.0), None, "{goal}, {later}");
        }
    }
    // With a goal of 0.7 tier 2 takes 0.6 T, and less than that is headroom. So it hangs on a hair.
    for later in [1, 2, 3, 6] {
        let (less, more) = (holds_from(0.7, later, 0.99), holds_from(0.7, later, 1.01));
        assert!(less.is_some_and(|frame| frame < 180.0), "{later}: {less:?}");
        assert!(if later < 3 { more.is_some_and(|frame| frame > 11_000.0) } else { more.is_none() }, "{later}: {more:?}");
    }
}

#[test]
fn the_published_governor_hides_what_fits_as_well() {
    // Fifty minutes on the phone, whose governor looks every so many refreshes: the first picture of the
    // best tier, how many there are, and the most without another in between.
    let best = |refreshes: f64| {
        let governor = Governor { period: refreshes / 60.0, up: 90, down: 5 };
        let phone = Phone { governor, clocks: PHONES[1].clocks, first_tier: 2, ..Phone::plain(FITS.map(|part| part * T)) };
        let pictures = fly(&ground(3_000), &phone, 1).pictures;
        let runs = pictures.split(|picture| picture.tier < MAX_TIER).map(<[Picture]>::len);
        (pictures.iter().position(|picture| picture.tier == MAX_TIER), runs.clone().sum::<usize>(), runs.max())
    };
    // A tenth of a second, as is usual, is six. Tier 2 takes 0.75 T at the second clock, and looks as if
    // nothing better would fit.
    let (first, all, longest) = best(6.0);
    assert!(first.is_some_and(|n| (n as f64 - doubt(0.30 / 0.40)).abs() < 5.0), "first at picture {first:?}");
    // When it is tried it has been slow three times before the governor has looked.
    assert!(longest == Some(5) && all < 100, "{all} pictures, {longest:?} in a row");
    // One that looks twice in a refresh is quick enough.
    let (first, all, longest) = best(0.5);
    assert!(first.is_some_and(|n| n < 18_500 && all > 160_000) && longest == Some(all), "{first:?}, {all}, {longest:?}");

    // On real flights it costs the strong phone a tier, though that is busier for it.
    let flights = flights();
    let strong = |clocks: &'static [f64]| {
        let phone = Phone { clocks, ..PHONES[4] };
        flights[..8].iter().map(|flight| Score::of(&fly(flight, &phone, 1))).fold(Score::default(), Score::and)
    };
    let (governed, free) = (strong(PHONES[4].clocks), strong(&[1.0]));
    assert!(governed.tier() < 0.2 && free.tier() > 1.0, "tier {} and {}", governed.tier(), free.tier());
    assert!(governed.busy() > free.busy(), "busy {} and {}", governed.busy(), free.busy());
}

#[test]
fn a_view_at_rest_is_drawn_when_the_sun_has_moved() {
    let flights = flights();
    let (on_a_table, phone) = (&flights[flights.len() - 2], &PHONES[1]);
    let pictures = fly(on_a_table, phone, 1).pictures;
    // The first one is as in flight, and the best one comes a moment after it has been drawn. (Until
    // 2026-12-24 the best one was the first. It takes this phone 0.7 s, and its program had to be made.)
    let drawn = phone.build + phone.program + phone.record;
    let expected = [0.0].into_iter().chain((0..10).map(|n| drawn + MOMENT + f64::from(n) * SUN_MOVED));
    assert!(pictures.iter().map(|picture| picture.input).eq(expected), "{pictures:?}");
    assert_eq!((pictures[0].tier, phone.first_tier), (0, 0));
    assert!(pictures[1..].iter().all(|picture| picture.tier == MAX_TIER));
    assert!(pictures.iter().all(|picture| !picture.moving && picture.answers.is_none()));

    // That is after three naps of a second, in every month: the program waits until the cosine is less.
    let source = include_str!("../../../crates/atlas_app/src/fly.rs");
    let same = "const SAME_SUN: f64 = 1.0 - 1.5e-8;";
    assert!(source.contains(same) && source.contains("                _ => 1.0,\n"), "the program sleeps for another time");
    for month in 0..12 {
        let time = 1.75e9 + f64::from(month) * 30.44 * 86_400.0;
        let same_after = |naps: f64| sun_direction_ecef(time).dot(sun_direction_ecef(time + naps)) > 1.0 - 1.5e-8;
        assert!(same_after(SUN_MOVED - 1.0) && !same_after(SUN_MOVED), "month {month}");
    }
}

#[test]
fn a_movement_is_answered_when_the_gpu_is_done_with_the_picture_at_rest() {
    let flights = flights();
    let finger = flights.iter().find(|flight| flight.name == "a finger").unwrap();
    let answers = |phone: &Phone| -> Vec<(Picture, Picture)> {
        let pictures = fly(finger, phone, 1).pictures;
        pictures.windows(2).filter(|pair| pair[1].answers.is_some()).map(|pair| (pair[0], pair[1])).collect()
    };
    for phone in &PHONES {
        let answers = answers(phone);
        assert_eq!(answers.len(), 20, "{}: one for each stroke", phone.name);
        for (n, (rest, first)) in answers.iter().enumerate() {
            // A stroke begins every 1.7 s, and is seen by the next moment of the flight.
            let begins = 0.3 + 1.7 * n as f64;
            assert!(first.answers.is_some_and(|began| (0.0..0.034).contains(&(began - begins))), "{n}: {first:?}");
            // Its first picture comes after the one at rest, which has the best tier and may still be on its way.
            // (The first stroke begins so soon after the program that there is no best picture yet. Until
            // 2026-12-24 that was the first of all.)
            let tier = if n == 0 { phone.first_tier } else { MAX_TIER };
            assert!(!rest.moving && rest.tier == tier && first.moving && first.done - first.gpu >= rest.done, "{n}: {rest:?}");
        }
    }
}

#[test]
fn a_gpu_that_says_no_times_keeps_the_first_tier() {
    // Nobody knows then what a picture takes. A better tier may be too much for it.
    for first_tier in 0..=MAX_TIER {
        let phone = Phone { first_tier, says: 0.0, ..PHONES[2] };
        let pictures = fly(&ground(60), &phone, 1).pictures;
        assert!(pictures.len() > 100 && pictures.iter().all(|picture| picture.tier == first_tier), "from tier {first_tier}");
    }
}

#[test]
fn the_program_still_does_what_the_model_does() {
    let has = |file: &str, text: &str, lines: &[&str]| {
        for line in lines {
            assert!(text.contains(line), "{file} no longer says `{line}`: tests/pace/src/today.rs has to follow it");
        }
    };
    let share = format!("const GPU_SHARE: (f64, f64) = ({GPU_SHARE},");
    // (Until 2026-12-24 the best picture came as soon as nothing moved: `if moving` stood where `if left > 0.0`
    // stands now. A phone made programs for what was in sight, too, of which these phones knew nothing.)
    let moment = format!("const MOMENT: f64 = {MOMENT};");
    let in_time = format!("const IN_TIME: Duration = Duration::from_millis({});", IN_TIME * 1.0e3);
    let patience = format!("const PATIENCE: Duration = Duration::from_secs({});", LONGEST_WAIT * 8.0);
    // (This stood in the loop itself until there were buildings. Programs are made for them before the first picture, and those have to
    // be the ones for the quality with which it begins: so it is a function now, and says the same.)
    let first = format!("if self.window.is_handheld() && !self.args.tier_given {{ {} }} else {{ self.args.tier.min(", PHONES[1].first_tier);
    has(
        "fly.rs",
        include_str!("../../../crates/atlas_app/src/fly.rs"),
        &[
            &share,
            &moment,
            &in_time,
            &patience,
            "moved = Instant::now(); // however long this one took",
            "let took = last.elapsed().saturating_sub(Duration::from_nanos(stats.gpu_wait_ns));",
            "let ahead = (left > 0.0).then_some(took + IN_TIME);",
            // (Here stood `last`, which is when the program looks at the finger. Now it is when the finger was there, for the log.
            // That changes what the log says, and not when anything happens. The model counts from the look.)
            "let rest = app.engine.catch_up(input, ahead, app.window.refresh())",
            "app.window.pause(rest);",
            "let seconds = if flying { GPU_SHARE.0 * refresh_interval }",
            &first,
            "Adaptive::new(app.first_tier(), MAX_TIER)",
            "if left > 0.0 { quality[pace].tier() } else { MAX_TIER }",
            "_ if better_follows => left,",
            "in_motion: scene.in_motion || self.window.is_handheld(),",
            "quality[pace].update_drawn_at(drawn_at, ns, target(flying, refresh_interval));",
            "let work = stats.gpu_ns?.max(stats.cpu_build_ns + stats.cpu_record_ns);",
            "(stats.pipelines_created == 0).then_some((timed_tier?, work))",
        ],
    );
    let engine = include_str!("../../../crates/atlas_engine/src/lib.rs");
    let in_flight = format!("pub const FRAMES_IN_FLIGHT: usize = {FRAMES_IN_FLIGHT};");
    let longest = "let longest = self.timeout_ns / 8;";
    let enough = "let enough = ahead.map_or(u64::MAX, |ahead| takes.saturating_sub(ahead.as_nanos() as u64));";
    let taken = "taken = self.queue.done(picture, Instant::now().nanoseconds(), took, refresh);";
    has("lib.rs", engine, &[&in_flight, "t.newest_ns = (ns > 0).then_some(ns);", longest, enough, taken]);
    // The waits of a picture on a display, in this order.
    let waits = engine.split("fn render_surface").nth(1).unwrap();
    let places =
        ["self.wait_slot(slot_index", "self.resolve_pipelines(", "vkAcquireNextImageKHR)(", "vkQueueSubmit)(", "vkQueuePresentKHR)("]
            .map(|call| waits.find(call).unwrap_or(0));
    assert!(places[0] > 0 && places.is_sorted(), "the engine waits in another order: {places:?}");
}

#[test]
fn the_document_has_the_table_that_the_program_prints() {
    // This also says that the numbers are the same on every machine: they were written on one.
    let document = include_str!("../../../docs/parts/pace.md");
    let table = pace::score::table();
    assert!(document.contains(&table), "docs/parts/pace.md needs what `cargo run -q -p pace --release` prints:\n{table}");
}
