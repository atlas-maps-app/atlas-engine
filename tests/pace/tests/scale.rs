//! What drives the scale of the world on a phone (`atlas_frame::pace`): by itself, and on the computed phone. **All of this is a
//! model.** It says which of two controllers is better on the same flights, and nothing about how many pictures a real phone shows.
#![forbid(unsafe_code)]

use atlas_frame::Features;
use atlas_frame::pace::{Choice, Drawn, Pace, TIERS};
use atlas_frame::scale::LARGEST;
use atlas_globe::{MAX_TIER, tier_prices};
use pace::flights::flights;
use pace::phone::{Dice, PHONES, Phone};
use pace::score::{Score, usual};
use pace::today::{fly, fly_scaled};
use std::cell::RefCell;

const HERTZ: f64 = 60.0;

fn prices() -> [f32; TIERS] {
    tier_prices(Features::ATMOSPHERE, false)
}

/// What the controller asks for, picture by picture, of a GPU that does `speed(n)` pictures of tier 0 in all pixels a second, and whose times
/// come two pictures late. No clock, no chance and no display that is waited for but to its next refresh.
fn drives(pictures: usize, speed: impl Fn(usize) -> f64, see: impl FnMut(usize, Choice, f64)) {
    drives_enlarged(pictures, speed, 0.0, see);
}

/// The same where enlarging costs as much as so much of a picture of tier 0 in all pixels.
fn drives_enlarged(pictures: usize, speed: impl Fn(usize) -> f64, enlarging: f64, mut see: impl FnMut(usize, Choice, f64)) {
    let mut pace = Pace::new(0, MAX_TIER);
    let (mut now, mut drawn): (f64, Vec<(Choice, f64, f64)>) = (0.0, Vec::new());
    for n in 0..pictures {
        let choice = pace.next(now, 1.0 / HERTZ, prices(), None);
        // (Nothing is drawn between nine tenths and the whole, and the controller hears what was.)
        let choice =
            Choice { scale: if choice.scale < 1.0 && enlarging > 0.0 { choice.scale.min(LARGEST) } else { choice.scale }, ..choice };
        let work = f64::from(choice.scale).powi(2) * f64::from(prices()[usize::from(choice.tier)] / prices()[0]);
        let gpu = (work + if choice.scale < 1.0 { enlarging } else { 0.0 }) / speed(n);
        see(n, choice, gpu);
        let interval = (gpu * HERTZ - 1.0e-9).ceil().max(1.0) / HERTZ;
        now += interval;
        drawn.push((choice, gpu, interval));
        if let Some((choice, gpu, interval)) = n.checked_sub(2).map(|n| drawn[n]) {
            let ns = |seconds: f64| (seconds * 1.0e9) as u64;
            let (gpu_ns, interval_ns) = (Some(ns(gpu)), Some(ns(interval)));
            pace.drawn(now, &Drawn { choice, prices: prices(), gpu_ns, cpu_ns: 1_000_000, interval_ns, made_a_program: false });
        }
    }
}

/// A GPU that always does the same gets the same picture after twenty seconds, whatever it can do: from one for which half the width and height is
/// too much to one that is bored with the best tier. But for a moment now and then, in which it gets a little more to do to see whether its clock comes
/// up: that is no more than 4 % of the width. And it is as full as it should be, as long as anything can be got back.
#[test]
fn a_steady_gpu_is_left_alone() {
    for speed in [10.0, 25.0, 40.0, 60.0, 75.0, 90.0, 120.0, 200.0, 1_000.0, 20_000.0] {
        let (mut last, mut full) = (None, 0.0);
        drives(
            20_000,
            |_| speed,
            |n, choice, gpu| {
                if n >= 1_200 {
                    let before: Choice = *last.get_or_insert(choice);
                    assert!(
                        before.tier == choice.tier && (before.scale - choice.scale).abs() < 0.04,
                        "{speed}: {before:?}, {choice:?} at {n}"
                    );
                }
                full = gpu * HERTZ;
            },
        );
        let last = last.expect("many pictures");
        println!("{speed} a second: {last:?}, {full:.3} full");
        assert!(full < 0.95 || last.scale == 0.5, "{speed}: {full}");
        assert!(full > 0.80 || last.scale == 1.0, "{speed}: {full}");
    }
}

/// The first step down leaves a fifth of the pixels out and costs a pass more. Whatever that pass costs, next to nothing or more than it saves, the
/// picture does not go to and fro between the two on a GPU that always does about the same. (With a pass for a fiftieth of a picture it did so up to 151
/// times in three minutes, whenever the controller tried whether the GPU does more.)
#[test]
fn a_dear_second_pass_makes_nothing_swing() {
    for enlarging in [0.005, 0.02, 0.05, 0.1, 0.19, 0.3, 0.5] {
        let mut most = (0, 0.0);
        for speed in (0..80).map(|n| 50.0 + 0.5 * f64::from(n)) {
            let (mut swings, mut last, dice) = (0, None, RefCell::new(Dice::new(0x5ca1_d004)));
            drives_enlarged(
                12_000,
                // (No picture takes as long as the last one: a twentieth more or less.)
                |_| speed * (0.95 + 0.1 * dice.borrow_mut().roll()),
                enlarging,
                |n, choice, _| {
                    let is_all = choice.scale == 1.0;
                    if n >= 1_200 {
                        swings += usize::from(last.is_some_and(|last| last != is_all));
                    }
                    last = Some(is_all);
                },
            );
            most = if swings > most.0 { (swings, speed) } else { most };
        }
        assert_eq!(most.0, 0, "enlarging for {enlarging} of a picture: {most:?} times in three minutes");
    }
}

/// Whatever the GPU does, tiers change as seldom as [`Adaptive`](atlas_frame::adaptive::Adaptive) promises, for it changes them.
#[test]
fn tiers_change_as_seldom_as_promised() {
    for seed in 0..20 {
        // A speed that leaps up to a hundredfold, after 1 to 400 pictures.
        let (mut dice, mut speeds) = (Dice::new(0x5ca1_e000 + seed), Vec::new());
        while speeds.len() < 60_000 {
            // (Ten to the power of nothing to two, by a rule that every machine reckons alike.)
            let part = dice.roll();
            let speed = 6.0 + 1_000.0 * part * part * part;
            speeds.extend(std::iter::repeat_n(speed, 1 + (400.0 * dice.roll()) as usize));
        }
        let (mut crossed, mut last) = ([0u32; TIERS], None);
        drives(
            60_000,
            |n| speeds[n],
            |_, choice, _| {
                assert!((0.5..=1.0).contains(&choice.scale) && choice.tier <= MAX_TIER, "{choice:?}");
                let before: u8 = last.replace(choice.tier).unwrap_or(choice.tier);
                (choice.tier.min(before)..choice.tier.max(before)).for_each(|tier| crossed[usize::from(tier)] += 1);
            },
        );
        assert!(crossed.iter().all(|times| *times <= 15 + 60_000 / 480), "{seed}: {crossed:?}");
        assert!(crossed.iter().sum::<u32>() > 0, "{seed}: nothing ever changed");
    }
}

/// Ten seconds at a hundred-and-fiftieth of its speed, for which half the width is nearly too much, and then all pixels are back within five
/// seconds. That takes 0.4 % a picture, or 1 % once the clock is seen to have gone up, and never more at once, also where a better tier comes meanwhile.
#[test]
fn all_pixels_come_back_when_the_gpu_does() {
    let (mut back, mut last, mut tiers) = (None, 0.0, [0; 2]);
    drives(
        4_000,
        |n| if (600..1_200).contains(&n) { 20.0 } else { 3_000.0 },
        |n, choice, _| {
            if n == 1_199 {
                assert!(choice.scale < 0.6, "{choice:?}");
            }
            if n > 1_200 {
                assert!(choice.scale <= 1.0101 * last, "picture {n}: {last} and then {choice:?}");
                if choice.scale == 1.0 && back.is_none() {
                    (back, tiers[1]) = (Some(n - 1_200), choice.tier);
                }
            } else {
                tiers[0] = choice.tier;
            }
            last = choice.scale;
        },
    );
    println!("{back:?} pictures, tiers {tiers:?}");
    assert!(tiers[0] < tiers[1], "no better tier came on the way: {tiers:?}");
    assert!(back.is_some_and(|pictures| pictures <= 300), "{back:?}");
}

/// All flights but the two special ones, three times each, with today's controller and with the one of the scale.
fn both(phone: &Phone) -> [Score; 2] {
    let flights = flights();
    [fly, fly_scaled].map(|fly| usual(&flights, phone, fly))
}

/// On the computed phones that are too weak for all pixels more pictures come, and far fewer of them late. The one that is not loses nothing.
#[test]
fn weak_phones_show_more_and_strong_ones_no_less() {
    for phone in &PHONES {
        let [before, now] = both(phone);
        println!(
            "{}: {:.1} a second and {:.1} % late, before {:.1} and {:.1} %",
            phone.name,
            now.rate(),
            100.0 * now.late(),
            before.rate(),
            100.0 * before.late()
        );
        assert!(now.late() < 0.5 * before.late() + 0.02 && now.rate() > 0.99 * before.rate(), "{}", phone.name);
    }
}

/// A GPU that says that a picture took it a third of what it did would be given three times too much. Time that is lost tells.
#[test]
fn times_that_are_too_short_are_found_out() {
    for says in [0.3, 0.5, 0.7] {
        let phone = Phone { says, ..PHONES[2] };
        let [believes, score] = both(&phone);
        println!(
            "{says}: {:.1} a second, {:.1} % late, and {:.1} % if it is believed",
            score.rate(),
            100.0 * score.late(),
            100.0 * believes.late()
        );
        assert!(score.late() < 0.33 && score.late() < 0.5 * believes.late(), "{says}: {}", score.late());
    }
}

/// Some GPUs say of every picture that it took no time. That is the same as if they said nothing: lost time decides alone.
#[test]
fn a_time_of_nothing_is_none() {
    let mut paces = [Pace::new(0, MAX_TIER), Pace::new(0, MAX_TIER)];
    let (mut now, mut scales) = (0.0, Vec::new());
    for n in 0..2_000 {
        let interval = if n < 600 { 2.0 / HERTZ } else { 1.0 / HERTZ };
        let choices = [0, 1].map(|k| paces[k].next(now, 1.0 / HERTZ, prices(), None));
        assert_eq!(choices[0], choices[1], "picture {n}");
        now += interval;
        for (pace, gpu_ns) in paces.iter_mut().zip([Some(0), None]) {
            let interval_ns = Some((interval * 1.0e9) as u64);
            pace.drawn(now, &Drawn { choice: choices[0], prices: prices(), gpu_ns, cpu_ns: 1_000_000, interval_ns, made_a_program: false });
        }
        scales.push(choices[0].scale);
    }
    // Late pictures cost pixels, and pictures in time bring them back.
    assert!(scales[599] == 0.5 && scales[1_999] > 0.5, "{} and {}", scales[599], scales[1_999]);
    let phone = Phone { says: 0.0, ..PHONES[2] };
    let [believes, score] = both(&phone);
    println!("{:.1} a second, {:.1} % late", score.rate(), 100.0 * score.late());
    assert!(score.late() < 0.5 * believes.late());
}

/// Light and shadow come to the ground with 85 pictures, drawn as in flight. After these a GPU with time to spare has a better tier: whoever puts a
/// finger on the screen then does not see the lowest one. One for which a better tier would just fit waits longer.
#[test]
fn a_quick_gpu_has_a_better_tier_soon() {
    let after = |room: f64| {
        let mut last = 0;
        // (So many times what it takes to have the next tier in all pixels fill 0.88 of its time.)
        let speed = room * HERTZ / 0.88 * f64::from(prices()[1] / prices()[0]);
        drives(85, |_| speed, |_, choice, _| last = choice.tier);
        last
    };
    assert_eq!([after(1.1), after(1.9)], [0; 2], "nothing to spare");
    assert!(after(2.1) >= 1 && after(1_000.0) >= 2, "{} and {}", after(2.1), after(1_000.0));
}

/// A phone changes how often its display shows a picture, and what a picture may take changes with that. This GPU has all pixels of the lowest tier
/// in 10 ms. For 120 pictures a second that is too long, so there are fewer pixels. For 60 there is time for the next tier, and for 30 for the one
/// above that, both in all pixels. Where all tiers are one program the best one costs nothing,
/// and once there was time for it, it stays.
/// (`e2e_on_android_quality_follows_the_display` has it in the program, for tiers alone.)
#[test]
fn tiers_and_pixels_follow_the_display() {
    for (prices, tiers) in [(prices(), [0, 1, 2, 0]), ([1.0; TIERS], [0, MAX_TIER, MAX_TIER, MAX_TIER])] {
        let (mut pace, mut now) = (Pace::new(0, MAX_TIER), 0.0);
        for (hertz, tier) in [120.0, 60.0, 30.0, 120.0].into_iter().zip(tiers) {
            let mut choice = None;
            for _ in 0..(20.0 * hertz) as usize {
                let next = pace.next(now, 1.0 / hertz, prices, None);
                let work = f64::from(next.scale).powi(2) * f64::from(prices[usize::from(next.tier)] / prices[0]);
                now += 1.0 / hertz;
                let (gpu_ns, interval_ns) = (Some((work * 1.0e7) as u64), Some((1.0e9 / hertz) as u64));
                pace.drawn(now, &Drawn { choice: next, prices, gpu_ns, cpu_ns: 1_000_000, interval_ns, made_a_program: false });
                choice = Some(next);
            }
            let Choice { scale, tier: chosen } = choice.expect("a picture");
            assert_eq!(chosen, tier, "{prices:?} at {hertz} Hz");
            assert!(if hertz > 100.0 { (0.8..0.95).contains(&scale) } else { scale == 1.0 }, "{prices:?} at {hertz} Hz: {scale}");
        }
    }
}

/// The clock of a GPU that has rested is low, and what a picture takes then is no reason for another tier.
#[test]
fn no_tier_changes_right_after_a_rest() {
    let mut pace = Pace::new(0, MAX_TIER);
    let mut now = 0.0;
    let fly_on = |pace: &mut Pace, now: &mut f64, pictures: usize, speed: f64| {
        let mut tiers = Vec::new();
        for _ in 0..pictures {
            let choice = pace.next(*now, 1.0 / HERTZ, prices(), None);
            let work = f64::from(choice.scale).powi(2) * f64::from(prices()[usize::from(choice.tier)] / prices()[0]);
            *now += 1.0 / HERTZ;
            let (gpu_ns, interval_ns) = (Some((work / speed * 1.0e9) as u64), Some(16_666_666));
            pace.drawn(*now, &Drawn { choice, prices: prices(), gpu_ns, cpu_ns: 1_000_000, interval_ns, made_a_program: false });
            tiers.push(choice.tier);
        }
        tiers
    };
    assert_eq!(fly_on(&mut pace, &mut now, 2_000, 20_000.0).last(), Some(&MAX_TIER));
    now += 5.0;
    // For 0.4 s, 24 pictures, the best tier stays, however slow the GPU is. After that it goes.
    let after = fly_on(&mut pace, &mut now, 60, 40.0);
    let first = after.iter().position(|tier| *tier < MAX_TIER).expect("another tier in the end");
    assert!((24..40).contains(&first), "after {first} pictures");
}

#[test]
fn the_document_has_the_table_of_scales() {
    let document = include_str!("../../../docs/parts/pace.md");
    let table = pace::score::table_of_scales();
    assert!(document.contains(&table), "docs/parts/pace.md needs what `cargo run -q -p pace --release` prints:\n{table}");
}

/// The model of it stands for these lines of the program.
#[test]
fn the_program_drives_as_the_model_does() {
    let program = include_str!("../../../crates/atlas_app/src/fly.rs");
    for line in [
        "let mut drives = Pace::new(app.first_tier(), MAX_TIER);",
        "let drives_scale = left > 0.0 && pace == 0 && app.enlarges && app.fixed_scale.is_none();",
        "drives.next(begin.elapsed().as_secs_f64(), refresh_interval, prices, app.fixed_tier);",
        "handed_over = None; // (No time is lost where nothing is drawn.)",
        "cpu_ns: stats.cpu_build_ns + stats.cpu_record_ns,",
        "made_a_program: stats.pipelines_created > 0,",
        "gpu_ns: stats.gpu_ns.filter(|_| timed), ..known",
    ] {
        assert!(program.contains(line), "fly.rs no longer says `{line}`: tests/pace/src/today.rs has to follow it");
    }
}
