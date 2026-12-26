//! What drives the scale of the world on a phone (`atlas_frame::pace`): by itself, and on the computed phone. **All of this is a
//! model.** It says which of two controllers is better on the same flights, and nothing about how many pictures a real phone shows.
#![forbid(unsafe_code)]

use atlas_frame::Features;
use atlas_frame::pace::{Asked, Choice, Drawn, Minute, Pace, TIERS};
use atlas_frame::scale::LARGEST;
use atlas_globe::{MAX_TIER, tier_prices};
use pace::flights::{flights, long};
use pace::phone::{Dice, NOW, PHONES, Phone, Trouble};
use pace::score::{Score, usual};
use pace::today::{Flown, fly, fly_scaled};
use std::cell::RefCell;
use std::collections::VecDeque;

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
    let (mut now, mut drawn): (f64, Vec<(Choice, Asked, f64, f64)>) = (0.0, Vec::new());
    for n in 0..pictures {
        let choice = pace.next(now, 1.0 / HERTZ, prices(), None);
        let asked = pace.asked();
        // (Nothing is drawn between nine tenths and the whole, and the controller hears what was.)
        let choice =
            Choice { scale: if choice.scale < 1.0 && enlarging > 0.0 { choice.scale.min(LARGEST) } else { choice.scale }, ..choice };
        let work = f64::from(choice.scale).powi(2) * f64::from(prices()[usize::from(choice.tier)] / prices()[0]);
        let gpu = (work + if choice.scale < 1.0 { enlarging } else { 0.0 }) / speed(n);
        see(n, choice, gpu);
        let interval = (gpu * HERTZ - 1.0e-9).ceil().max(1.0) / HERTZ;
        now += interval;
        drawn.push((choice, asked, gpu, interval));
        if let Some((choice, asked, gpu, interval)) = n.checked_sub(2).map(|n| drawn[n]) {
            let ns = |seconds: f64| (seconds * 1.0e9) as u64;
            let (gpu_says, interval_ns) = (Some(ns(gpu)), Some(ns(interval)));
            pace.drawn(now, &Drawn { choice, asked, prices: prices(), gpu_says, cpu_ns: 1_000_000, interval_ns, made_a_program: false });
        }
    }
}

/// What the next picture meets.
#[derive(Clone, Copy)]
struct Meets {
    /// How often the program is told that the display shows a picture in a second, and how often it does.
    told: f64,
    hertz: f64,
    /// Seconds that the GPU takes for all pixels, whichever the tier, and the part of that which it says. 0: it says none.
    gpu: f64,
    says: f64,
    /// So many refreshes go by while something else is busy, and whether the program can see that.
    lost: f64,
    seen: bool,
}

const QUICK: Meets = Meets { told: HERTZ, hertz: HERTZ, gpu: 0.002, says: 1.0, lost: 0.0, seen: false };

/// The controller, picture by picture, on a display that is waited for. The time of a picture comes with the second one after it, also when there
/// was a rest in between.
struct Drive {
    pace: Pace,
    now: f64,
    /// (None: it was one at rest, of which the program notes nothing.)
    on_the_way: VecDeque<Option<Drawn>>,
    rested: bool,
    /// How many were late for no reason that the controller knows.
    late: usize,
}

impl Drive {
    fn new(first: u8) -> Self {
        Self { pace: Pace::new(first, MAX_TIER), now: 0.0, on_the_way: VecDeque::new(), rested: true, late: 0 }
    }

    fn hears(&mut self, drawn: Option<Drawn>) {
        self.on_the_way.push_back(drawn);
        if self.on_the_way.len() > 2 {
            if let Some(Some(drawn)) = self.on_the_way.pop_front() {
                self.late += usize::from(self.pace.drawn(self.now, &drawn));
            }
        }
    }

    /// Draws one, and says how, and how many refreshes went by until the next could be.
    fn picture(&mut self, meets: Meets) -> (Choice, f64) {
        let prices = [1.0; TIERS];
        let choice = self.pace.next(self.now, 1.0 / meets.told, prices, None);
        let takes = meets.gpu * f64::from(choice.scale).powi(2);
        // (A hundredth more is still in time: where it is tried whether the clock comes up a refresh is filled to the last bit.)
        let refreshes = (takes * meets.hertz - 0.01).ceil().max(1.0) + meets.lost;
        let ns = |seconds: f64| (seconds * 1.0e9) as u64;
        let drawn = Drawn {
            choice,
            asked: self.pace.asked(),
            prices,
            gpu_says: (meets.says > 0.0).then_some(ns(takes * meets.says)),
            cpu_ns: 1_000_000 + if meets.seen { ns(meets.lost / meets.hertz) } else { 0 },
            interval_ns: (!std::mem::take(&mut self.rested)).then_some(ns(refreshes / meets.hertz)),
            made_a_program: false,
        };
        self.now += refreshes / meets.hertz;
        self.hears(Some(drawn));
        (choice, refreshes)
    }

    /// The same for so many seconds. Returns every scale.
    fn pictures(&mut self, seconds: f64, meets: Meets) -> Vec<f32> {
        let (end, mut scales) = (self.now + seconds, Vec::new());
        while self.now < end {
            scales.push(self.picture(meets).0.scale);
        }
        scales
    }

    /// Nothing moves for so many seconds. After 0.3 of them there is a picture at rest.
    fn rests(&mut self, seconds: f64) {
        self.now += seconds;
        self.rested = true;
        if seconds > 0.3 {
            self.hears(None);
        }
    }
}

/// How many of these pictures have fewer than all pixels.
fn smaller(scales: &[f32]) -> usize {
    scales.iter().filter(|scale| **scale < 1.0).count()
}

/// A GPU that always does the same gets the same picture after twenty seconds, whatever it can do: from one for which half the width and height is
/// too much to one that is bored with the best tier. But for a moment now and then, in which it gets a little more to do to see whether its clock comes
/// up: that is no more than 4 % of the width. (The first one is so slow that it takes two refreshes for the fewest pixels. So it gets as many as it does
/// in two, and once in a minute it is tried whether one is enough.) And it is as full as it should be, as long as anything can be got back.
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
                        before.tier == choice.tier && (before.scale - choice.scale).abs() < if speed > 10.0 { 0.04 } else { 0.06 },
                        "{speed}: {before:?}, {choice:?} at {n}"
                    );
                }
                full = gpu * HERTZ;
            },
        );
        let last = last.expect("many pictures");
        let full = if speed > 10.0 { full } else { full / 2.0 };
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

/// A GPU that says that a picture took it a third of what it did gets three times too much to do. Whoever reads the log of Atlas Debug finds that out: nearly every
/// picture is late, and neither the GPU nor the program says that it is why.
///
/// (On 2026-12-25, before this was public, the controller itself was to find it out, and to have less than a third of the pictures late then. That expectation was
/// wrong: what it went by does not say that times are too short. Why, and what it does now, is in `a_gpu_that_says_too_little_is_believed`.)
#[test]
fn times_that_are_too_short_are_found_out() {
    for says in [0.3, 0.5, 0.6] {
        // One and a half refreshes for all pixels, and another GPU that says what is so.
        let (mut drive, mut honest) = (Drive::new(0), Drive::new(0));
        for _ in 0..620 {
            drive.picture(Meets { gpu: 1.5 / HERTZ, says, ..QUICK });
            honest.picture(Meets { gpu: 1.5 / HERTZ, ..QUICK });
        }
        println!("{says}: {} of 620 are late for no reason", drive.late);
        assert!(drive.late > 500, "{says}: {}", drive.late);
        assert!(honest.late < 5, "{}", honest.late);
    }
}

/// A GPU that says of a picture that it took a third of what it did is believed, and gets more than it can do. That is a known flaw
/// (docs/parts/pace.md), and here is what it costs on this phone: about what it costs to draw all pixels always. (One that says 0.8 or 0.9 of them may be
/// worse off than that. That is in the document, too.)
///
/// Time that is lost cannot tell the controller of it, for it is lost for other reasons as well, and a world that had become small for one of these
/// stayed so: `whoever_is_held_up_gets_all_pixels_back`. No log of a phone shows such a GPU.
#[test]
fn a_gpu_that_says_too_little_is_believed() {
    for says in [0.3, 0.5, 0.7] {
        let phone = Phone { says, ..NOW[2] };
        let [all, score] = both(&phone);
        println!(
            "{says}: {:.1} a second and {:.1} % late at {:.2}, and {:.1} and {:.1} % in all pixels",
            score.rate(),
            100.0 * score.late(),
            score.scale(),
            all.rate(),
            100.0 * all.late()
        );
        assert!(score.late() < 1.25 * all.late() && score.rate() > 0.95 * all.rate(), "{says}: {}", score.late());
    }
}

/// Some GPUs say of every picture that it took no time. That is the same as if they said nothing: lost time decides alone.
#[test]
fn a_time_of_nothing_is_none() {
    let mut drives = [Drive::new(0), Drive::new(0)];
    let mut scales = Vec::new();
    for n in 0..3_000 {
        // All pixels take it 1.4 refreshes, and then a quarter of one.
        let meets = Meets { gpu: if n < 1_000 { 1.4 } else { 0.25 } / HERTZ, says: 0.0, ..QUICK };
        let [(choice, _), (same, _)] = [0, 1].map(|k| {
            let drawn = drives[k].picture(meets);
            // (The second says 0 of the one that comes next.)
            if let (1, Some(Some(next))) = (k, drives[k].on_the_way.front_mut()) {
                next.gpu_says = Some(0);
            }
            drawn
        });
        assert_eq!(choice, same, "picture {n}");
        scales.push(choice.scale);
    }
    // Late pictures cost pixels, and pictures in time bring them back.
    assert!(scales[999] == 0.7 && scales[2_999] == 1.0, "{} and {}", scales[999], scales[2_999]);
    let phone = Phone { says: 0.0, ..PHONES[2] };
    let [believes, score] = both(&phone);
    println!("{:.1} a second, {:.1} % late", score.rate(), 100.0 * score.late());
    assert!(score.late() < 0.5 * believes.late());
}

/// One that says no times, is quick and is never late has what it began with.
#[test]
fn a_gpu_without_times_that_is_in_time_keeps_what_it_has() {
    for first in 0..=MAX_TIER {
        let mut drive = Drive::new(first);
        for n in 0..3_000 {
            let choice = drive.picture(Meets { says: 0.0, ..QUICK }).0;
            assert_eq!(choice, Choice { scale: 1.0, tier: first }, "picture {n}");
            assert_eq!(drive.pace.tier(), first);
        }
    }
}

/// Without times fewer pixels are a guess. Where something else is why pictures are late they are all back after a moment. The guess is made again
/// and again, but less and less often. And where it is right it stays.
#[test]
fn fewer_pixels_that_do_not_help_are_taken_back() {
    let slow = Meets { says: 0.0, ..QUICK };
    let mut drive = Drive::new(0);
    // Every eighth picture is a refresh late, for five minutes.
    let mut scales = Vec::new();
    for n in 0..16_000 {
        scales.push(drive.picture(Meets { lost: f64::from(u32::from(n % 8 == 0)), ..slow }).0.scale);
    }
    let guesses = scales.windows(2).filter(|two| two[0] == 1.0 && two[1] < 1.0).count();
    let part = smaller(&scales) as f64 / scales.len() as f64;
    println!("{guesses} guesses, {:.1} % of the pictures", 100.0 * part);
    assert!((3..=8).contains(&guesses) && part < 0.06, "{guesses} guesses, {part}");
    // Nothing of that is left when it is over.
    let after = drive.pictures(60.0, slow);
    assert_eq!(smaller(&after[600..]), 0, "after ten seconds");
    // This one is too slow for all pixels, and is in time with half of them.
    let mut drive = Drive::new(0);
    let scales = drive.pictures(60.0, Meets { gpu: 1.8 / HERTZ, ..slow });
    let part = smaller(&scales[600..]) as f64 / scales[600..].len() as f64;
    println!("{:.1} % with fewer, where it is right", 100.0 * part);
    assert!(part > 0.9, "{part}");
}

/// A window goes from a display of 120 Hz to one of 60, and the program goes on being told 120. A GPU with time for all pixels on both draws all of
/// them on both, whether it says times or not. One with time for them on the slower one has them there, but for a moment in each minute.
#[test]
fn a_display_that_is_slower_than_it_is_said_to_be_is_found_out() {
    for says in [1.0, 0.0] {
        for gpu in [0.001, 0.002, 0.004] {
            let (mut drive, there) = (Drive::new(2), Meets { told: 120.0, hertz: 120.0, gpu, says, ..QUICK });
            assert_eq!(smaller(&drive.pictures(5.0, there)), 0, "{gpu} s, says {says}: at the beginning");
            let on_the_slower = drive.pictures(120.0, Meets { hertz: 60.0, ..there });
            // (Without times it has to be tried whether fewer pixels help: once in a minute.)
            let part = smaller(&on_the_slower) as f64 / on_the_slower.len() as f64;
            println!("{gpu} s, says {says}: {:.1} % with fewer pixels", 100.0 * part);
            assert!(part <= if says > 0.0 { 0.0 } else { 0.06 }, "{gpu} s, says {says}: {part}");
            let back = drive.pictures(70.0, there);
            assert_eq!(smaller(&back[1_200..]), 0, "{gpu} s, says {says}: back again");
        }
    }
    let (mut drive, there) = (Drive::new(2), Meets { told: 120.0, hertz: 60.0, gpu: 0.012, ..QUICK });
    let scales = drive.pictures(300.0, there);
    let part = smaller(&scales) as f64 / scales.len() as f64;
    println!("12 ms: {:.1} % with fewer pixels", 100.0 * part);
    assert!(part < 0.05, "{part}");
    // And if it is as quick as it was said to be after all, that is seen within a minute.
    let scales = drive.pictures(70.0, Meets { hertz: 120.0, ..there });
    let last = &scales[scales.len() - 600..];
    assert!(last.iter().all(|scale| (0.7..0.9).contains(scale)), "{last:?}");
}

/// The rate of the display goes up, and the pictures that are on their way were asked for at the lower one. They are not late, so a GPU without times
/// keeps all pixels.
#[test]
fn a_display_that_gets_quicker_costs_no_pixels() {
    for (before, after) in [(60.0, 144.0), (30.0, 120.0), (60.0, 120.0), (30.0, 144.0)] {
        for pictures in 600..632 {
            let (mut drive, meets) = (Drive::new(MAX_TIER), Meets { gpu: 0.001, says: 0.0, ..QUICK });
            // (The picture for which the rate has just changed waits for the one before as long as that is shown.)
            for (hertz, pictures) in [(before, pictures), (after, 200)] {
                for n in 0..pictures {
                    let old = if n == 0 && hertz == after { before } else { hertz };
                    let choice = drive.picture(Meets { told: hertz, hertz: old, ..meets }).0;
                    assert_eq!(choice.scale, 1.0, "from {before} to {after} Hz after {pictures}, picture {n}");
                }
            }
        }
    }
}

/// Atlas Debug's log says how many pictures come late though the GPU says that it was quick, and the program was. That is how a GPU would be found that
/// says too little, or a display that is slower than the system says. Nothing else counts as that.
#[test]
fn a_picture_that_is_late_for_no_reason_is_counted() {
    let late = |meets: Meets, every: usize| {
        let mut drive = Drive::new(0);
        for n in 0..620 {
            drive.picture(Meets { lost: if n % every == 0 { meets.lost } else { 0.0 }, ..meets });
        }
        drive.late
    };
    let lost = Meets { lost: 1.0, ..QUICK };
    // (The first has none before it, and the last two are not known yet.)
    assert_eq!((late(QUICK, 1), late(lost, 10)), (0, 61));
    assert_eq!(late(Meets { seen: true, ..lost }, 10), 0, "the program was busy");
    assert_eq!(late(Meets { gpu: 0.12, ..QUICK }, 1), 0, "the GPU was, also with the fewest pixels");
    assert_eq!(late(Meets { says: 0.0, ..lost }, 10), 0, "it says nothing");
    // A display of 30 Hz. (And a GPU that says too little: `times_that_are_too_short_are_found_out`.)
    let slower = late(Meets { hertz: 30.0, ..QUICK }, 1);
    assert!(slower > 500, "{slower}");
}

/// The log says how many of these there were in the last minute, and not before: not in the same second of another minute or hour either.
#[test]
fn a_minute_later_nobody_was_late() {
    let mut late = Minute::default();
    assert_eq!(late.how_many(0), 0);
    for (second, times) in [(0, 2), (3, 5), (59, 1)] {
        (0..times).for_each(|_| late.one_more(second));
    }
    assert_eq!([3, 58, 59, 60, 62, 63, 118, 119].map(|now| late.how_many(now)), [8, 8, 8, 6, 6, 1, 1, 0]);
    late.one_more(3603);
    assert_eq!((late.how_many(3603), late.how_many(3663)), (1, 0));
}

/// What the first picture of all takes says nothing of those after it: it may wait for much that no other waits for.
#[test]
fn a_slow_first_picture_costs_no_pixels() {
    for first in [0.02, 0.04, 1.0] {
        let (mut drive, meets) = (Drive::new(0), Meets { told: 120.0, hertz: 120.0, gpu: 0.004, ..QUICK });
        drive.picture(Meets { gpu: first, ..meets });
        assert_eq!(smaller(&drive.pictures(5.0, meets)), 0, "{first} s");
        drive.rests(2.0);
        assert_eq!(smaller(&drive.pictures(5.0, meets)), 0, "{first} s, after a rest");
    }
}

/// A finger that taps and drags, on a GPU whose clock is low after each rest and comes up after 24 pictures. The first picture after a rest has as many
/// pixels as fitted right after the rests before, whether these were long or short, and whether the times came before the next rest or after it.
#[test]
fn the_first_pictures_after_a_rest_go_by_those_after_the_rests_before() {
    let (warm, cold) = (Meets { gpu: 1.0 / 60.0, ..QUICK }, Meets { gpu: 1.0 / 25.0, ..QUICK });
    // How large the first one is after such a rest, and how many are late, if so many are drawn at the lower clock and so many at the higher one.
    let touches = |drive: &mut Drive, seconds: f64, low: usize, high: usize, slow: Meets| {
        drive.rests(seconds);
        let drawn: Vec<(Choice, f64)> = (0..low + high).map(|n| drive.picture(if n < low { slow } else { warm })).collect();
        (drawn[0].0.scale, drawn.iter().filter(|(_, refreshes)| *refreshes > 1.0).count())
    };
    // (sqrt(0.88 * 25 / 60) of the width and height fit in at the lower clock, or a little more by what it did last.)
    let fits = 0.55..0.70;
    for seconds in [0.2, 1.0, 40.0] {
        let mut drive = Drive::new(0);
        drive.pictures(3.0, warm);
        // (Before the first rest nobody knows.)
        for movement in 0..12 {
            let (first, late) = touches(&mut drive, seconds, 24, 60, cold);
            println!("{seconds} s, movement {movement}: {first:.2}, {late} late");
            assert!(movement < 2 || (fits.contains(&first) && late == 0), "{seconds} s, movement {movement}: {first}, {late} late");
        }
    }
    // Taps, of which none is as long as it takes until a time is known.
    let mut drive = Drive::new(0);
    drive.pictures(3.0, warm);
    let taps = |drive: &mut Drive, slow: Meets| (0..12).map(|_| touches(drive, 0.2, 2, 0, slow).0).last().expect("twelve");
    let at_25 = taps(&mut drive, cold);
    let at_33 = taps(&mut drive, Meets { gpu: 1.0 / 33.0, ..QUICK });
    println!("taps: {at_25:.2} and {at_33:.2}");
    assert!(fits.contains(&at_25) && at_33 > at_25 + 0.05, "{at_25} and {at_33}");
    // From long rests to short ones, after which the clock is still up, and back. The first is too small, or too large, once.
    let mut drive = Drive::new(0);
    drive.pictures(3.0, warm);
    let mut firsts = [[0.0; 6]; 3];
    let mut late = [0; 3];
    for (kind, (seconds, slow)) in [(5.0, cold), (0.2, warm), (5.0, cold)].into_iter().enumerate() {
        for first in &mut firsts[kind] {
            let (scale, more) = touches(&mut drive, seconds, 24, 60, slow);
            (*first, late[kind]) = (scale, late[kind] + more);
        }
    }
    println!("{firsts:.2?}, {late:?} late");
    assert!(fits.contains(&firsts[0][5]) && firsts[1][5] > 0.85 && fits.contains(&firsts[2][5]), "{firsts:?}");
    assert!(late[1] == 0 && late[2] <= 12, "{late:?}");
}

/// What is seen is a scale that glides: by no more than 6 % of the width from one picture to the next, down or up, whatever the GPU does and whichever
/// tier comes or goes. (Up it is 1 %, if a picture takes a sixtieth of a second.) But for the first pictures after a rest, before which there was one with all pixels.
#[test]
fn no_scale_leaps() {
    for seed in 0..20 {
        let (mut dice, mut speeds) = (Dice::new(0x91_1de0 + seed), Vec::new());
        while speeds.len() < 20_000 {
            // (A picture of a sixth of a second counts as one after a rest. No GPU here takes as long.)
            let part = dice.roll();
            speeds.extend(std::iter::repeat_n(50.0 + 1_000.0 * part * part * part, 1 + (400.0 * dice.roll()) as usize));
        }
        let (mut last, mut tiers) = (None, 0);
        drives(
            20_000,
            |n| speeds[n],
            |n, choice, _| {
                let before: Choice = last.replace(choice).unwrap_or(choice);
                tiers += u32::from(before.tier > choice.tier);
                assert!(
                    n <= 24 || (0.9399 * before.scale..=1.0619 * before.scale).contains(&choice.scale),
                    "{seed}, picture {n}: {before:?} and then {choice:?}"
                );
            },
        );
        assert!(tiers > 5, "{seed}: hardly a tier has gone");
    }
}

/// The mean scale in the second half of a flight, while something moves.
fn since(flown: &Flown, begin: f64) -> f64 {
    let scales: Vec<f64> = flown.pictures.iter().filter(|p| p.moving && p.input > begin).map(|p| p.scale).collect();
    scales.iter().sum::<f64>() / scales.len() as f64
}

/// In the first half of a flight something else keeps the program from its work for a refresh, now and then or often, whether it can see that or not.
/// From twelve seconds later on the world is as large as if nothing had been. (That is the mean of what is left of the flight. After ten seconds the controller tries
/// again whether the clock of the GPU comes up, and now and then it takes a second or a third trial.)
#[test]
fn whoever_is_held_up_gets_all_pixels_back() {
    let without_times = [NOW[0], NOW[2], NOW[6]].map(|phone| Phone { says: 0.0, ..phone });
    let mut wrong = Vec::new();
    for flight in flights().iter().filter(|flight| ["ten minutes", "over the poles"].contains(&flight.name)) {
        for phone in NOW.iter().chain(&without_times) {
            // (In the longer one. In the other there are 48 seconds to look at, and with other chances a world may have another step in them.)
            let step = if flight.name == "ten minutes" { 0.05 } else { 0.15 };
            let means = [(0.0, true), (0.05, true), (0.15, true), (0.05, false), (0.15, false)].map(|(often, is_seen)| {
                let trouble = Trouble { often, refreshes: 1.0, until: 0.5, is_seen };
                since(&fly_scaled(flight, &Phone { trouble, ..*phone }, 1), 0.5 * flight.seconds() + 12.0)
            });
            println!("{}, {}, says {}: {means:.3?}", flight.name, phone.name, phone.says);
            if means.iter().any(|mean| *mean < means[0] - step) {
                wrong.push(format!("{}, {}, says {}", flight.name, phone.name, phone.says));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// In how many seconds of a flight the GPU is at one of its two lowest clocks, a quarter of the pictures late, and the world as small as it gets. And how many of
/// these came in a row at the most.
fn caught(flown: &Flown) -> (usize, usize) {
    let (mut all, mut row, mut longest) = (0, 0, 0);
    let mut two = flown.pictures.windows(2).peekable();
    for second in 1..=flown.seconds as usize {
        let (mut pictures, mut late, mut low, mut scales) = (0, 0, 0, 0.0);
        while let Some(two) = two.next_if(|two| two[1].input < second as f64) {
            pictures += 1;
            late += usize::from(two[1].taken - two[0].taken >= 2);
            low += usize::from(two[1].clock < 0.5);
            scales += two[1].scale;
        }
        let is_caught = 4 * late > pictures && 2 * low > pictures && scales < 0.53 * f64::from(pictures as u32);
        row = if is_caught { row + 1 } else { 0 };
        (all, longest) = (all + usize::from(is_caught), longest.max(row));
    }
    (all, longest)
}

/// If the fewest pixels take a GPU a little more than a refresh at its lowest clock, every other picture takes two. Then it is busy for 71 % of the time, and
/// the rule that sets the clock leaves that down: half the width, for minutes, on a GPU that could do far more. It gets out of there within seconds, also while something
/// else is busy. And it glides, as always.
#[test]
fn no_gpu_is_caught_at_a_low_clock() {
    let held_up = Trouble { often: 0.1, refreshes: 1.0, until: 30.0 / 180.0, is_seen: false };
    // (What each was before, in the worst of four flights: caught for 128, 129, 80, 78 and 168 seconds in a row.)
    let cases = [
        ("the globe", Phone { speed: 45.0e9, ..NOW[1] }),
        ("Europe", Phone { speed: 70.0e9, ..NOW[1] }),
        ("Finland", Phone { speed: 63.0e9, ..NOW[1] }),
        ("the globe", Phone { trouble: held_up, ..NOW[1] }),
        ("Europe", Phone { trouble: held_up, speed: 141.0e9, hertz: 120.0, ..NOW[1] }),
    ];
    for (name, phone) in cases {
        let flight = long(name, 180, 0.0, 1.0);
        for seed in 1..=4 {
            let flown = fly_scaled(&flight, &phone, seed);
            let (all, row) = caught(&flown);
            let (rate, scale) = (flown.pictures.len() as f64 / flown.seconds, since(&flown, 0.0));
            println!("{name}, {:.0}e9, seed {seed}: {all} s, {row} in a row, {rate:.1} a second at {scale:.2}", phone.speed / 1.0e9);
            assert!(row <= 5 && all <= 9, "{name}, {:.0}e9, seed {seed}: {all} s, {row} in a row", phone.speed / 1.0e9);
            assert!(rate > 0.93 * phone.hertz && scale > 0.6, "{name}, {:.0}e9, seed {seed}: {rate} at {scale}", phone.speed / 1.0e9);
            // (Up to nine tenths. From there to all pixels is a step.)
            let leap = flown.pictures.windows(2).find(|two| two[1].scale > 1.0601 * two[0].scale && two[1].scale < 1.0);
            assert_eq!(leap, None, "{name}, seed {seed}");
        }
    }
}

/// A GPU for which the fewest pixels are too many at its highest clock, too, has them all the same: with all pixels it would show far fewer pictures. It is tried
/// less and less often whether it can do more, so nobody sees a world that gets sharper and coarser all the time.
#[test]
fn a_gpu_that_is_too_slow_for_the_fewest_pixels_has_these() {
    // (For the last two they are just about right at the highest clock. So it helps each time, and not for long.)
    let cases = [
        ("Europe", 60.0, 31.0e9, 8, 39.0),
        ("Finland", 60.0, 28.0e9, 8, 39.0),
        ("the globe", 60.0, 21.0e9, 45, 39.0),
        ("Europe", 120.0, 70.0e9, 45, 90.0),
    ];
    for (name, hertz, speed, most, pictures) in cases {
        let (flight, phone) = (long(name, 180, 0.0, 1.0), Phone { speed, hertz, ..NOW[1] });
        let all = fly(&flight, &phone, 1);
        for seed in 1..=4 {
            let flown = fly_scaled(&flight, &phone, seed);
            let (mut is_small, mut times) = (false, 0);
            for picture in &flown.pictures {
                times += usize::from(is_small && picture.scale > 0.56);
                is_small = picture.scale < 0.52 || (is_small && picture.scale <= 0.56);
            }
            let rate = flown.pictures.len() as f64 / flown.seconds;
            let of_all = all.pictures.len() as f64 / all.seconds;
            println!(
                "{name}, {:.0}e9, seed {seed}: {times} times, {rate:.1} a second at {:.3}, and {of_all:.1} in all pixels",
                speed / 1.0e9,
                since(&flown, 0.0)
            );
            assert!((1..=most).contains(&times), "{name}, seed {seed}: {times} times");
            assert!(rate > pictures && rate > 1.5 * of_all, "{name}, seed {seed}: {rate} pictures a second, and {of_all} in all pixels");
        }
    }
}

/// A quick GPU becomes so slow that the fewest pixels take it one and a quarter refreshes. The world gets as small as it can without a stop on the way, and only
/// then it is tried whether with more to do the GPU gets quicker again.
#[test]
fn a_world_gets_small_before_it_is_tried_with_more() {
    let mut drive = Drive::new(0);
    drive.pictures(5.0, QUICK);
    let slow = Meets { gpu: 5.0 / HERTZ, ..QUICK };
    let scales: Vec<f32> = (0..60).map(|_| drive.picture(slow).0.scale).collect();
    let small = scales.iter().position(|scale| *scale < 0.52).expect("a small world");
    println!("{small} pictures: {scales:.2?}");
    // (It falls by 6 % a picture, and hears of the first slow one two later. The second in a row is believed.)
    assert!(small <= 15 && scales[..small].windows(2).all(|two| two[1] <= two[0]), "{small} pictures: {scales:?}");
    assert!(scales[small..].iter().any(|scale| *scale > 0.6), "{scales:?}");
}

/// The display shows half as many pictures in a second as the system says, and in the first half of ten minutes something else is busy besides. The world
/// is as large as if the system had said what is so, to within a step. (Once in a minute it is found out anew, with fewer pixels for a moment.)
#[test]
fn a_phone_that_is_told_the_wrong_rate_has_as_many_pixels() {
    let flights = flights();
    let [.., ten_minutes] = &flights[..] else { unreachable!("ten flights") };
    let mut wrong = Vec::new();
    for phone in [NOW[0], NOW[1], NOW[2], NOW[5], NOW[6], Phone { says: 0.0, ..NOW[6] }] {
        let mean = |says_refresh, often| {
            let trouble = Trouble { often, refreshes: 1.0, until: 0.5, is_seen: false };
            since(&fly_scaled(ten_minutes, &Phone { hertz: 60.0, says_refresh, trouble, ..phone }, 1), 312.0)
        };
        let means = [mean(1.0, 0.0), mean(0.5, 0.0), mean(0.5, 0.1)];
        println!("{}, says {}: {means:.3?}", phone.name, phone.says);
        if means.iter().any(|mean| *mean < means[0] - 0.1) {
            wrong.push(format!("{}, says {}", phone.name, phone.says));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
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
                let (gpu_says, interval_ns) = (Some((work * 1.0e7) as u64), Some((1.0e9 / hertz) as u64));
                let asked = pace.asked();
                pace.drawn(now, &Drawn { choice: next, asked, prices, gpu_says, cpu_ns: 1_000_000, interval_ns, made_a_program: false });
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
            let (gpu_says, interval_ns) = (Some((work / speed * 1.0e9) as u64), Some(16_666_666));
            let asked = pace.asked();
            pace.drawn(*now, &Drawn { choice, asked, prices: prices(), gpu_says, cpu_ns: 1_000_000, interval_ns, made_a_program: false });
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
        "let itself = (last.elapsed().as_nanos() as u64).saturating_sub(stats.gpu_wait_ns);",
        "cpu_ns: itself,",
        // (On a desk, where a window may be dragged to another display. No test has two of them.)
        "if app.window.is_handheld() || asked_for_it.elapsed() >= Duration::from_secs(1) {",
        "(refresh_interval, asked_for_it) = (1.0 / app.window.refresh_rate(), Instant::now());",
        "made_a_program: stats.pipelines_created > 0,",
        "gpu_says: stats.gpu_ns.filter(|_| timed), ..known",
    ] {
        assert!(program.contains(line), "fly.rs no longer says `{line}`: tests/pace/src/today.rs has to follow it");
    }
}
