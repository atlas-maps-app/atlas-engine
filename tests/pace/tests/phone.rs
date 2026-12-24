//! The computed phone against what is known of real ones: a little physics, the published rule of a
//! governor, and closed forms for what is in a picture.
#![forbid(unsafe_code)]

use atlas_geo::{WGS84_A, WGS84_B};
use pace::flights::{ALL_RAYS, Flight, Moment, flights, nudged};
use pace::phone::{Dice, Governor, Gpu, PHONES, Phone};
use pace::score::Score;
use pace::today::fly;

/// Nothing but ground, and always in motion.
fn ground(seconds: u32) -> Flight {
    Flight::over(Moment { ground: ALL_RAYS, moving: true, ..Moment::default() }, seconds)
}

#[test]
fn twenty_milliseconds_are_fifty_pictures_a_second() {
    // With four images nothing is in the way but the GPU, one picture after the other, and the display.
    for milliseconds in [2.0, 5.0, 10.0, 16.0, 20.0, 25.0, 40.0, 70.0] {
        let phone = Phone { images: 4, ..Phone::plain([milliseconds * 1.0e-3; 4]) };
        let rate = Score::of(&fly(&ground(60), &phone, 1)).rate();
        let most = f64::min(60.0, 1000.0 / milliseconds);
        assert!((rate / most - 1.0).abs() < 0.01, "{milliseconds} ms: {rate} pictures a second, not {most}");
    }
    // With three the GPU has to wait for one: it is free a refresh after the next picture was taken, and
    // 20 ms later it is too late for the refresh after that. So two pictures take three refreshes.
    let rate = Score::of(&fly(&ground(60), &Phone::plain([0.020; 4]), 1)).rate();
    assert!((rate - 40.0).abs() < 0.4, "{rate} pictures a second");
}

#[test]
fn a_picture_waits_for_those_before_it() {
    // With a GPU in time all images are full. At a refresh the display gives one back. The program records a
    // picture for it, which takes a millisecond, while the GPU draws the one before. When both are done
    // Android lets the program go on, and it reads the input for the next one. That is seen when the
    // display has gone through all images, and one refresh after it was taken itself.
    for (hertz, gpu) in [(60.0, 0.004), (90.0, 0.004), (120.0, 0.004), (60.0, 0.0002)] {
        for images in [3, 4, 5] {
            let phone = Phone { hertz, images, ..Phone::plain([gpu; 4]) };
            let score = Score::of(&fly(&ground(60), &phone, 1));
            assert_eq!((score.late(), (score.rate() - hertz).abs() < 1.0e-6), (0.0, true), "{hertz} Hz, {images} images");
            let refreshes = (score.delay() + f64::max(gpu, 0.001)) * hertz;
            assert!((refreshes - (images as f64 + 1.0)).abs() < 0.01, "{hertz} Hz, {images} images: {refreshes} refreshes");
        }
    }
}

#[test]
fn a_picture_takes_the_weak_phone_what_was_reckoned() {
    // A reviewer's sums: 215,508 corners of triangles take 1 to 2 ms, and with nothing but ground or air tier 0
    // takes 54 cycles for a pixel on two cores of 950 MHz, and tier 3 634 ms for a picture. That was when the
    // tiers went to the sun in steps. From the prices since then follow 50 cycles, and 319 ms.
    let takes = |display: (u32, u32), tier, seen: Moment| {
        let phone = Phone { display, noise: 0.0, hiccups: 0.0, ..PHONES[1] };
        phone.work(&seen, tier, &mut Dice::new(1)) * 1.0e3
    };
    let (all, full, small) = (Moment { ground: ALL_RAYS, ..Moment::default() }, (1080, 2400), (720, 1600));
    let near = |found: f64, reckoned: f64| assert!((found / reckoned - 1.0).abs() < 0.01, "{found} ms, not {reckoned}");
    near(takes(full, 0, all), 1080.0 * 2400.0 * 50.0 / (2.0 * 950.0e6) * 1.0e3);
    near(takes(small, 0, Moment { ground: 500, air: ALL_RAYS - 500, ..all }), 720.0 * 1600.0 * 50.0 / (2.0 * 950.0e6) * 1.0e3);
    near(takes(full, 3, all), 319.0);
    // What is in a third of the picture costs a third.
    let third = Moment { aurora: ALL_RAYS / 3, ..all };
    near(takes(full, 0, third) - takes(full, 0, all), 1080.0 * 2400.0 * 5_500.0 / 61.0e9 * 1.0e3 / 3.0);
    let empty = takes(full, 0, Moment::default());
    assert!(empty < 0.1 * takes(full, 0, all), "space takes {empty} ms");
    assert!((1.0..2.0).contains(&(takes(full, 0, Moment { triangles: 215_508 / 3, ..Moment::default() }) - empty)));
}

#[test]
fn chance_favours_nobody() {
    // Pictures take a tenth more or less at the most, and what they should on average. Six in a thousand
    // are held up, for 3 to 12 ms.
    let work = |phone: &Phone| -> Vec<f64> {
        let mut dice = Dice::new(5);
        (0..100_000).map(|_| phone.work(&Moment { ground: ALL_RAYS, ..Moment::default() }, 0, &mut dice)).collect()
    };
    let noisy = work(&Phone { noise: 0.1, ..Phone::plain([1.0; 4]) });
    assert!(noisy.iter().all(|work| (0.9..1.1).contains(work)));
    assert!((noisy.iter().sum::<f64>() / 1.0e5 - 1.0).abs() < 0.001);
    let held_up = work(&Phone { hiccups: 0.006, ..Phone::plain([0.0; 4]) });
    assert!(held_up.iter().all(|work| *work == 0.0 || (0.003..0.012).contains(work)));
    assert!((500..700).contains(&held_up.iter().filter(|work| **work > 0.0).count()));
}

#[test]
fn a_lower_clock_takes_longer_but_not_what_waits_for_memory() {
    for (memory, takes) in [(0.0, 0.020), (0.2, 0.018), (1.0, 0.010)] {
        let mut gpu = Gpu::new(&Phone { clocks: &[0.5], memory, ..PHONES[1] });
        let (began, done) = gpu.draw(1.0, 0.010);
        assert!(began == 1.0 && (done - began - takes).abs() < 1.0e-9, "{memory}: {began} to {done}");
        // One picture after the other.
        assert_eq!(gpu.draw(1.001, 0.010).0, done);
        assert!((gpu.busy - 2.0 * takes).abs() < 1.0e-9, "{memory}: {}", gpu.busy);
    }
}

/// The clock that `simple_ondemand` asks for, in whole numbers as the original has it, after a time of
/// which the GPU was busy for a part (governor_simpleondemand.c, see docs/parts/pace.md).
fn asked_for(busy: u64, time: u64, clock: u64, highest: u64, up: u64, down: u64) -> u64 {
    match busy * 100 {
        load if load > time * up => highest,
        load if load > time * (up - down) => clock,
        _ => busy * clock / time * 100 / (up - down / 2),
    }
}

#[test]
fn the_governor_keeps_to_the_published_rule() {
    let clocks: Vec<u64> = PHONES[1].clocks.iter().map(|c| (c * 1.0e9).round() as u64).collect();
    let highest = *clocks.last().unwrap();
    // As it is by default, looking as often as Arm's driver and as Rockchip's boards; and as Linux'
    // `panfrost` has it.
    for (period, up, down) in [(0.1, 90, 5), (0.02, 90, 5), (0.05, 45, 5)] {
        let governor = Governor { period, up, down };
        let mut gpu = Gpu::new(&Phone { governor, memory: 0.0, ..PHONES[1] });
        let (mut dice, mut clock, mut seen) = (Dice::new(1), clocks[0], [0; 7]);
        for time in 0..3_000 {
            // Two thousandths of the time and up, but never exactly where the rule changes.
            let busy = 2 * (dice.roll() * 990.0) as u64 + 1;
            let start = f64::from(time) + 0.005;
            gpu.draw(start * period, busy as f64 / 2000.0 * period * gpu.clock());
            gpu.draw((start + 1.0) * period - 0.001 * period, 0.0);
            let asked = asked_for(busy, 2000, clock, highest, up.into(), down.into());
            let which = clocks.iter().position(|c| *c >= asked).unwrap();
            clock = clocks[which];
            seen[which] += 1;
            assert_eq!((gpu.clock() * 1.0e9).round() as u64, clock, "{governor:?}, time {time}: busy for {busy} of 2000");
        }
        assert!(seen.iter().all(|times| *times > 20), "{governor:?}: {seen:?}");
    }
}

#[test]
fn a_full_load_makes_it_hot_and_then_slower() {
    // Ten minutes of pictures that take so many seconds at the highest clock, at most sixty a second.
    let after_pictures_of = |work: f64| {
        let (mut gpu, mut now) = (Gpu::new(&PHONES[1]), 0.0);
        while now < 600.0 {
            let (began, done) = gpu.draw(now, work);
            now = f64::max(done, began + 1.0 / 60.0);
        }
        gpu
    };
    let mut full = after_pictures_of(0.020);
    assert!(full.throttled > 200.0 && full.clock() < 1.0, "{} s, clock {}", full.throttled, full.clock());
    assert!((0.95..1.02).contains(&full.heat), "{}", full.heat);
    let light = after_pictures_of(0.004);
    assert!(light.throttled == 0.0 && light.heat < 0.6, "{} s, heat {}", light.throttled, light.heat);
    // After a rest it is as fast as it was.
    let (cool, before) = (900.0, full.throttled);
    full.draw(cool, 0.5);
    assert!(full.clock() == 1.0 && full.heat < 0.5, "clock {}, heat {}", full.clock(), full.heat);
    assert!(full.throttled - before < 60.0, "{} s more", full.throttled - before);

    // It nears what a load comes to as things do that get warm: by all but 1/e in 150 s.
    let mut gpu = Gpu::new(&Phone { clocks: &[1.0], ..PHONES[1] });
    let (first, last) = (gpu.heat, 0.3 + 1.2 * 0.5);
    for second in 0..600 {
        gpu.draw(f64::from(second), 0.5);
        let expected = last + (first - last) * (-f64::from(second) / 150.0).exp();
        assert!((gpu.heat - expected).abs() < 0.01, "after {second} s: {}, not {expected}", gpu.heat);
    }
}

#[test]
fn what_is_in_a_picture_has_its_size() {
    let flights = flights();
    let seen = |name: &str, time: f64| flights.iter().find(|flight| flight.name == name).unwrap().at(time);
    // Half of the picture's width and height, one unit in front of the camera.
    let (half_x, half_y) = (17.5f64.to_radians().tan(), 17.5f64.to_radians().tan() * 20.0 / 9.0);
    let rays = |share: f64| share * f64::from(ALL_RAYS);

    // From 17,000 km the Earth is a disc, and its air a ring around it.
    let disc = |height: f64| {
        let sine = (WGS84_A + height) / (WGS84_A + 1.7e7);
        core::f64::consts::PI * sine * sine / (1.0 - sine * sine) / (4.0 * half_x * half_y)
    };
    let globe = seen("the globe", 0.0);
    assert!((f64::from(globe.ground) - rays(disc(0.0))).abs() < 4.0, "{globe:?}, not {}", rays(disc(0.0)));
    assert!((f64::from(globe.ground + globe.air) - rays(disc(1.0e5))).abs() < 4.0, "{globe:?}, not {}", rays(disc(1.0e5)));
    assert_eq!((globe.aurora, globe.triangles), (0, 71_836));

    // From 20 km the horizon goes across, 15.5 degrees above the middle of a view that looks 20 degrees
    // down. There is nothing but air above it.
    let lower = (WGS84_A / (WGS84_A + 2.0e4)).acos();
    let below = 0.5 + 0.5 * (20f64.to_radians() - lower).tan() / half_y;
    let finland = seen("Finland", 0.0);
    assert!((f64::from(finland.ground) - rays(below)).abs() < 5.0, "{finland:?}, not {}", rays(below));
    assert_eq!(finland.ground + finland.air, ALL_RAYS);

    // At night over Finland an aurora is all over the sky. But it is a ring, and the pole of the Earth is
    // inside: looking along 160 degrees west from there it begins 6.9 degrees ahead. From 200 km up the
    // middle of the picture sees it between its lower edge and its upper one.
    let aurora = seen("an aurora", 0.0);
    assert!(aurora.aurora >= aurora.air, "{aurora:?}");
    let edge = |height: f64| {
        let (radius, ahead) = (WGS84_B + height, 6.9f64.to_radians());
        let pitch = (radius * ahead.cos() - WGS84_B - 2.0e5).atan2(radius * ahead.sin());
        (pitch + 25f64.to_radians()).tan() / half_y
    };
    let (pole, ring) = (seen("over the poles", 80.0 / 3.0), 0.5 * (edge(3.3e5) - edge(8.0e4)));
    assert!((f64::from(pole.aurora) - rays(ring)).abs() < 25.0, "{pole:?}, not {}", rays(ring));
}

#[test]
fn flights_do_not_hang_on_the_last_bit() {
    // One machine's sine may differ from another's in the last bit. That is a millionth of a millimetre on
    // the ground, and ten thousand times as much changes nothing. Light has fewer bits, and eighty times
    // what the last of them is worth changes nothing either.
    let usual = flights();
    for (degrees, brighter) in [(-1.0e-10, 0.999_99), (1.0e-10, 1.000_01)] {
        for (moved, flight) in nudged(degrees, brighter).iter().zip(&usual) {
            assert!(moved == flight, "{}", flight.name);
        }
    }
}

#[test]
fn the_same_seed_is_the_same_flight() {
    let flight = &flights()[5];
    let flown = |seed| fly(flight, &PHONES[2], seed);
    assert_eq!(flown(1), flown(1));
    assert_ne!(flown(1), flown(2));
}
