//! What is on the ground comes into sight and leaves it all the time while somebody flies: the first ice, the last
//! river. In motion one program of the GPU draws all of that at each quality, whether any of it is in sight
//! or not, for to make another one takes a phone longer than many pictures. What people see is the same.
#![forbid(unsafe_code)]

use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, Line, OutputMode, Sky, View};
use atlas_geo::sun::sun_direction_ecef;
use atlas_globe::look::{exposure_for, light_in_view};
use atlas_globe::{reads_ice, reads_land, reads_lines};
use e2e::land::World;
use e2e::life::{SDR, above};
use e2e::names::Named;
use e2e::relief::Relief;
use e2e::{decode_rgb8, engine, gpu_lock};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};

const GROUND: Features = Features::LAND.with(Features::LAKES).with(Features::ICE).with(Features::RIVERS).with(Features::BORDERS);
const ALL: Features = GROUND
    .with(Features::ATMOSPHERE)
    .with(Features::GRATICULE)
    .with(Features::DITHER)
    .with(Features::SUN)
    .with(Features::NAMES)
    .with(Features::AURORA);
/// It is winter in the north then, and an aurora as far south as this storm brings it.
const TIME: f64 = 1.7661e9;
const SKY: Sky = Sky { kp: 5.0, seconds: 0.0 };
const HEIGHTS: [f64; 4] = [15_000_000.0, 3_000_000.0, 800_000.0, 200_000.0];

/// So many views on a way from pole to pole and back, six times, while the Earth turns below it three times.
/// The eyes are used to what light there is.
fn around(height: f64, pictures: u32, size: (u32, u32), density: f32) -> impl Iterator<Item = View> {
    (0..pictures).map(move |n| {
        let t = f64::from(n) / f64::from(pictures);
        let (lat, lon) = (80.0 * (6.0 * TAU * t).sin(), (1080.0 * t + 180.0).rem_euclid(360.0) - 180.0);
        let view = above(lat, lon, height, if height > 1.0e7 { -0.5 * PI } else { -0.9 }, size);
        let view = View { density, sun_dir: sun_direction_ecef(TIME), ..view };
        View { exposure: exposure_for(light_in_view(&view, ALL)), ..view }
    })
}

/// What a program draws on the ground: land, ice, rivers, borders.
fn ground_of(frame: &Frame) -> [bool; 4] {
    let key = &frame.packets()[0].key;
    [reads_land(key), reads_ice(key), reads_lines(key, Line::Rivers), reads_lines(key, Line::Borders)]
}

fn scene(in_motion: bool) -> Scene<'static> {
    Scene { land: Some(&World::with_lines().land), names: Some(&Named::shipped().chosen), sky: SKY, in_motion, ..Scene::default() }
}

/// Around the Earth from four heights, in a window and on a phone: at rest each view has the program that draws what
/// is in it and nothing else, and that is one after the other. In motion there is one for each quality, and
/// one more with an aurora. A part that is off is in neither.
#[test]
fn e2e_in_motion_one_program_draws_whatever_comes_into_sight() {
    let mut frame = Frame::new();
    for (size, density) in [((960, 600), 1.0), ((1080, 2400), 3.0)] {
        for features in [ALL, ALL.without(Features::AURORA), ALL.without(Features::ICE).without(Features::RIVERS)] {
            let (mut at_rest, mut in_motion, mut without_ground) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
            for view in HEIGHTS.into_iter().flat_map(|height| around(height, 600, size, density)) {
                let mut key = |moves: bool| {
                    build_frame_with(&mut frame, &view, &scene(moves), &Settings { features, tier: 1, output: SDR }).expect("a frame");
                    (ground_of(&frame), frame.packets()[0].key.spec)
                };
                // (Of the two the other one comes first, so that what is left of it would be seen.)
                in_motion.insert(key(true));
                let (ground, spec) = key(false);
                at_rest.insert((ground, spec));
                if ground == [false; 4] {
                    without_ground.insert(spec);
                }
            }
            let on = [Features::LAND, Features::ICE, Features::RIVERS, Features::BORDERS].map(|part| features.contains(part));
            assert!(in_motion.iter().all(|(ground, _)| *ground == on), "{on:?} are on, and drawn is {in_motion:?}");
            assert_eq!(in_motion.len(), 1 + usize::from(features.contains(Features::AURORA)), "programs in motion");
            assert!(at_rest.len() >= if on[1] { 9 } else { 4 }, "only {} programs at rest: these flights show nothing", at_rest.len());
            assert!(!without_ground.is_empty(), "there is land in every picture");
        }
    }
}

/// The same picture, drawn both ways, with light and shadow on the ground or without.
fn drawn(engine: &mut Engine, frame: &mut Frame, view: &View, tier: u8, relief: bool) -> [Vec<[u8; 3]>; 2] {
    [false, true].map(|in_motion| {
        let scene = Scene { relief: if relief { engine.relief() } else { 0 }, ..scene(in_motion) };
        let features = if relief { ALL.with(Features::RELIEF) } else { ALL };
        build_frame_with(frame, view, &scene, &Settings { features, tier, output: OutputMode::SdrSrgb }).expect("a frame");
        engine.render(frame).expect("a picture");
        decode_rgb8(engine.pixel_layout(), engine.pixels())
    })
}

/// Nothing jumps when a flight ends, and the program that draws only what is there takes over. It is the same
/// picture, but that some pixels round the last bit of a number the other way: those by one step of 255.
/// Looked at are the places where ice, rivers, borders or all of the ground come into sight or leave it.
#[test]
fn e2e_in_motion_the_picture_is_the_same() {
    let _gpu = gpu_lock();
    let (size, mut frame) = ((320, 200), Frame::new());
    let mut engine = engine(size.0, size.1, OutputMode::SdrSrgb);
    engine.set_land(Some(&World::with_lines().corners)).expect("land");
    engine.set_names(Some(&Named::shipped().words)).expect("names");
    Relief::shipped().given_to(&mut engine);
    // Before and after each change, up to six times for each set of things in sight.
    let mut places: BTreeMap<[bool; 4], Vec<View>> = BTreeMap::new();
    for height in HEIGHTS {
        let mut last = None;
        for view in around(height, 1800, size, 1.0) {
            build_frame_with(&mut frame, &view, &scene(false), &Settings { features: ALL, tier: 0, output: SDR }).expect("a frame");
            let ground = ground_of(&frame);
            if let Some((other, before)) = last.replace((ground, view)).filter(|(other, _)| *other != ground) {
                for (ground, view) in [(other, before), (ground, view)] {
                    let views = places.entry(ground).or_default();
                    if views.len() < 6 {
                        views.push(view);
                    }
                }
            }
        }
    }
    assert!(places.len() >= 8 && places.contains_key(&[false; 4]) && places.contains_key(&[true; 4]), "{:?}", places.keys());
    let mut most = 0;
    for (ground, views) in &places {
        for (n, view) in views.iter().enumerate() {
            let (tier, relief) = ([0, 3, 0, 3, 1, 2][n], n % 4 < 2);
            let [exact, moving] = drawn(&mut engine, &mut frame, view, tier, relief);
            let steps = exact.iter().zip(&moving).map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0));
            let (largest, pixels) = steps.fold((0, 0), |(largest, pixels), step| (step.max(largest), pixels + usize::from(step > 0)));
            assert!(largest <= 1 && pixels <= 98, "{ground:?}, {n} at tier {tier}, relief {relief}: {pixels} differ, by {largest}");
            most = most.max(pixels);
        }
    }
    println!(
        "{} views of {} kinds, and at most {most} pixels of 64,000 one step off",
        places.values().map(Vec::len).sum::<usize>(),
        places.len()
    );
}

/// Land without ice has no program that draws any, whatever is on: the engine would refuse it.
#[test]
fn e2e_in_motion_nothing_is_drawn_that_there_are_no_data_for() {
    let _gpu = gpu_lock();
    let (size, mut frame) = ((160, 100), Frame::new());
    let mut engine = engine(size.0, size.1, OutputMode::SdrSrgb);
    let views = [(10.0, -0.9), (-40.0, -0.9), (10.0, 0.9)].map(|(lat, pitch)| above(lat, 20.0, 800_000.0, pitch, size));
    for world in [World::shipped(), World::everything(), World::with_lines()] {
        engine.set_land(Some(&world.corners)).expect("land");
        for view in &views {
            let scene = Scene { land: Some(&world.land), in_motion: true, ..Scene::default() };
            build_frame_with(&mut frame, view, &scene, &Settings { features: ALL, tier: 0, output: SDR }).expect("a frame");
            let there = [true, world.ice.is_some(), world.rivers.is_some(), world.borders.is_some()];
            assert_eq!(ground_of(&frame), there);
            engine.render(&frame).expect("a picture");
        }
    }
    // If there is no land at all, none may come.
    build_frame_with(
        &mut frame,
        &views[0],
        &Scene { in_motion: true, ..Scene::default() },
        &Settings { features: ALL, tier: 0, output: SDR },
    )
    .expect("a frame");
    assert_eq!(ground_of(&frame), [false; 4]);
}

/// What somebody has switched off does not come into sight either, though there are data for it. (The frame says
/// what its program draws, and the engine refuses one that says something else. In a flight that would be its end.)
#[test]
fn e2e_in_motion_what_is_off_stays_off() {
    let _gpu = gpu_lock();
    let (size, mut frame) = ((320, 200), Frame::new());
    let mut engine = engine(size.0, size.1, OutputMode::SdrSrgb);
    let world = World::with_lines();
    engine.set_land(Some(&world.corners)).expect("land");
    // The coast of Norway below, with its ice and rivers, and the border to Sweden.
    let view = above(66.6, 14.2, 90_000.0, -1.1, size);
    let mut picture = |features: Features, in_motion: bool| {
        let scene = Scene { land: Some(&world.land), in_motion, ..Scene::default() };
        build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 0, output: OutputMode::SdrSrgb }).expect("a frame");
        engine.render(&frame).expect("a picture");
        (ground_of(&frame), decode_rgb8(engine.pixel_layout(), engine.pixels()))
    };
    // So many pixels are another colour, and not only rounded the other way.
    let others = |a: &[[u8; 3]], b: &[[u8; 3]]| {
        let another = |(a, b): &(&[u8; 3], &[u8; 3])| (0..3).any(|c| a[c].abs_diff(b[c]) > 1);
        a.iter().zip(b).filter(another).count()
    };
    let (ground, all) = picture(ALL, true);
    assert_eq!(ground, [true; 4]);
    for (n, part) in [Features::LAND, Features::ICE, Features::RIVERS, Features::BORDERS].into_iter().enumerate() {
        let [(ground, without), (_, at_rest)] = [true, false].map(|in_motion| picture(ALL.without(part), in_motion));
        // (Without land there is nothing for the others to be on.)
        assert_eq!(ground, [0, 1, 2, 3].map(|other| n > 0 && other != n), "{part:?} is off");
        assert_eq!(others(&without, &at_rest), 0, "{part:?} is off, and a flight has another picture");
        let shows = others(&without, &all);
        println!("{part:?} is in {shows} pixels of 64,000");
        assert!(shows > 50, "{part:?} is in {shows} pixels of 64,000 only, and this shows nothing");
    }
}

/// Roads are as the rest of the ground. On a land that has them one program draws them in motion, whatever is in sight,
/// and it is the picture that there is at rest; on a land without there is no program for any.
#[test]
fn e2e_in_motion_roads_come_into_sight_as_the_rest_does() {
    let _gpu = gpu_lock();
    let (size, mut frame) = ((320, 200), Frame::new());
    let mut engine = engine(size.0, size.1, OutputMode::SdrSrgb);
    // Three places with roads, two without, and the sky.
    let places = [(48.0, 12.0, -0.9), (63.0, 11.0, -0.9), (62.0, -142.0, -0.9), (10.0, 20.0, -0.9), (-40.0, 20.0, -0.9), (48.0, 12.0, 0.9)];
    let features = ALL.with(Features::ROADS);
    let mut most = 0;
    for (world, has_roads) in [(World::with_some_roads(), true), (World::with_lines(), false)] {
        engine.set_land(Some(&world.corners)).expect("land");
        for (n, (lat, lon, pitch)) in places.into_iter().enumerate() {
            let view = above(lat, lon, 800_000.0, pitch, size);
            let [exact, moving] = [false, true].map(|in_motion| {
                let scene = Scene { land: Some(&world.land), in_motion, ..Scene::default() };
                build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 0, output: OutputMode::SdrSrgb }).expect("a frame");
                let in_sight = !frame.lines_of(Line::Roads).is_empty();
                assert_eq!(in_sight, has_roads && n < 3, "{lat}, {lon}");
                let drawn = reads_lines(&frame.packets()[0].key, Line::Roads);
                assert_eq!(drawn, in_sight || in_motion && has_roads, "{lat}, {lon}, in motion {in_motion}");
                engine.render(&frame).expect("a picture");
                decode_rgb8(engine.pixel_layout(), engine.pixels())
            });
            let steps = exact.iter().zip(&moving).map(|(a, b)| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0));
            let (largest, pixels) = steps.fold((0, 0), |(largest, pixels), step| (step.max(largest), pixels + usize::from(step > 0)));
            assert!(largest <= 1 && pixels <= 98, "{lat}, {lon}, roads {has_roads}: {pixels} differ, by {largest}");
            most = most.max(pixels);
        }
    }
    println!("at most {most} pixels of 64,000 one step off");
    // Switched off they do not come into sight.
    let (world, view) = (World::with_some_roads(), above(48.0, 12.0, 800_000.0, -0.9, size));
    engine.set_land(Some(&world.corners)).expect("land");
    let scene = Scene { land: Some(&world.land), in_motion: true, ..Scene::default() };
    build_frame_with(&mut frame, &view, &scene, &Settings { features: ALL, tier: 0, output: OutputMode::SdrSrgb }).expect("a frame");
    assert!(!reads_lines(&frame.packets()[0].key, Line::Roads) && frame.lines_of(Line::Roads).is_empty());
    engine.render(&frame).expect("a picture");
}
