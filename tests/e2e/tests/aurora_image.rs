//! The aurora out of an image (docs/parts/aurora.md, "Out of an image"): how near it comes to the
//! truth, that nothing leaps while a viewer climbs or takes another lens, and that the edge of the
//! Earth is neither lit from behind nor dark. (What it costs and how it comes and goes is what
//! `aurora_life.rs` is about.)
#![forbid(unsafe_code)]

use atlas_engine::Engine;
use atlas_engine::vulkan_trace::answers::{Report, change_reports};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::ray_ellipsoid;
use e2e::aurora_reference::Aurora;
use e2e::northern_lights::{AIRLESS, NIGHT, PHONE, Place, as_it_is, blocks, in_every_pixel, in_steps, light, off, worked_out};
use e2e::reference::screen_ray;
use e2e::{Rng, engine, gpu_lock};
use std::hash::{DefaultHasher, Hash, Hasher};

const LINEAR: OutputMode = OutputMode::LinearHdr;

fn drawn(eng: &mut Engine, frame: &Frame) -> Vec<[f64; 3]> {
    eng.render(frame).expect("a picture");
    light(eng)
}

fn hash_of(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn shows_ground(view: &View, x: u32, y: u32) -> bool {
    let dir = screen_ray(view, f64::from(x) + 0.5, f64::from(y) + 0.5);
    ray_ellipsoid(view.camera.pos, dir).is_some_and(|(near, _)| near > 0.0)
}

/// Pictures of a phone with the edge of the Earth in them and what is above it, from an aircraft,
/// from low orbit and from a third of the Earth's width away, against rays that are followed in
/// `f64` in steps of 2 km, four for a pixel. How far single pixels, the means of 4 x 4 and those of
/// 8 x 8 are off (root mean squares, and of these last ones the largest), in steps of a display.
/// The limits are 10% above what was measured.
#[test]
fn e2e_an_aurora_out_of_an_image_is_what_many_rays_see() {
    let kinds = [
        ("2 km, the edge", 2.0e3, (32.0, 40.0), (0.01, 0.04), [0.64, 0.62, 0.53, 2.95]),
        ("2 km, the sky", 2.0e3, (26.0, 34.0), (0.1, 0.8), [0.53, 0.52, 0.52, 3.7]),
        ("300 km", 300.0e3, (34.0, 52.0), (-0.03, 0.04), [3.8, 3.7, 3.4, 21.5]),
        ("2,000 km", 2_000.0e3, (46.0, 66.0), (-0.08, 0.01), [5.7, 4.3, 3.5, 27.8]),
    ];
    held_against_rays(NIGHT, 60, &kinds);
}

/// The same without any air, which hides little by little what is near the horizon. (Until 2026-12-25 every pixel worked out its own
/// then.)
#[test]
fn e2e_an_aurora_without_air_is_what_many_rays_see() {
    let kinds = [
        ("2 km, the edge", 2.0e3, (32.0, 40.0), (0.01, 0.04), [4.7, 4.0, 3.05, 13.7]),
        ("2 km, the sky", 2.0e3, (26.0, 34.0), (0.1, 0.8), [0.81, 0.8, 0.78, 3.95]),
        ("300 km", 300.0e3, (34.0, 52.0), (-0.03, 0.04), [5.8, 5.5, 4.65, 20.3]),
        ("2,000 km", 2_000.0e3, (46.0, 66.0), (-0.08, 0.01), [4.6, 3.95, 3.4, 14.6]),
    ];
    held_against_rays(AIRLESS, 24, &kinds);
}

/// Where no pixel may work out its own there is this image from however far away (`Engine::parts`). With two pixels to a texel it
/// is not twice as good there as 4 samples in every pixel, nor as good as 18 are: whoever may has these. (docs/parts/aurora.md)
/// It is without air, for from so far away that has daylight in it at the edge of the Earth.
#[test]
fn e2e_an_aurora_out_of_an_image_from_afar_is_nearly_what_many_rays_see() {
    let kinds = [
        ("17,000 km", 17.0e6, (50.0, 90.0), (-0.12, 0.0), [9.8, 5.7, 3.3, 14.0]),
        ("40,000 km", 40.0e6, (40.0, 95.0), (-0.12, 0.0), [18.2, 8.2, 5.8, 25.5]),
    ];
    held_against_rays(AIRLESS.with(Features::AURORA_IMAGE_ALWAYS), 24, &kinds);
}

/// Height, metres; distance from the magnetic pole, degrees; how far above the edge of the
/// Earth the middle of the picture is, radians. And how far off it may be.
type Kind = (&'static str, f64, (f64, f64), (f64, f64), [f64; 4]);

/// So many blocks of 8 x 8 pixels in each of six pictures of each kind.
fn held_against_rays(features: Features, blocks_each: usize, kinds: &[Kind]) {
    const SIZE: (u32, u32) = (480, 304);
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(71);
    for (name, height, colats, above, allowed) in kinds.iter().copied() {
        // From afar they are a small part of any picture.
        let afar = height > 9.2e6;
        // The image, and 4 and 18 samples in every pixel: the worst tier and the best.
        let mut sums = [[0.0f64; 4]; 3];
        let (mut given, mut seen) = (0.0, 0.0);
        for n in 0..6 {
            let sky = Sky { kp: 2.0 + (n % 4) as f32, seconds: rng.range(0.0, 1024.0) };
            // One with light in a third of it. (Or, from afar, in a twentieth.)
            let found = (0..100).find_map(|_| {
                let (colat, aside) = (rng.range(colats.0, colats.1), rng.range(-0.8, 0.8) * if afar { 0.25 } else { 1.0 });
                let place = Place { height, colat, aside, above: rng.range(above.0, above.1) };
                let view = place.view(SIZE, PHONE);
                let frame = as_it_is(&view, sky, features, 0, LINEAR);
                frame.aurora?;
                let picture = drawn(&mut eng, &frame);
                let lit = picture.iter().filter(|p| in_steps(p)[1] > 2.0).count();
                (if afar { 20 } else { 3 } * lit > picture.len()).then_some((view, picture))
            });
            let (view, picture) = found.unwrap_or_else(|| panic!("no aurora from {name}"));
            let others = [4, 18].map(|samples| drawn(&mut eng, &worked_out(as_it_is(&view, sky, features, 3, LINEAR), sky, samples)));
            let corner = |rng: &mut Rng, side: u32| rng.next_u64() as u32 % (side / 8) * 8;
            // (From afar, blocks in which there is any light, and none but this: some of the day may be in sight there, of which those
            // rays know nothing.)
            let dark = drawn(&mut eng, &as_it_is(&view, sky, features.without(Features::AURORA), 0, LINEAR));
            let is_lit = |x: u32, y: u32| {
                let any = |shot: &[[f64; 3]], over| (0..64).any(|k| in_steps(&shot[((y + k / 8) * SIZE.0 + x + k % 8) as usize])[1] > over);
                any(&picture, 1.0) && !any(&dark, 0.0)
            };
            let at: Vec<(u32, u32)> = std::iter::repeat_with(|| (corner(&mut rng, SIZE.0), corner(&mut rng, SIZE.1)))
                .filter(|(x, y)| !afar || is_lit(*x, *y))
                .take(blocks_each)
                .flat_map(|(x, y)| (0..64).map(move |k| (x + k % 8, y + k / 8)))
                .collect();
            let rays = Aurora::new(sky, view.sun_dir);
            let has_air = features.contains(Features::ATMOSPHERE);
            let exact = if has_air { rays.pixels_through_air(&view, &at, 2, 2000.0) } else { rays.pixels(&view, &at, 2, 2000.0) };
            let exact: Vec<_> = exact.iter().map(in_steps).collect();
            for (kind, (picture, sums)) in [&picture, &others[0], &others[1]].into_iter().zip(&mut sums).enumerate() {
                let shown: Vec<_> = at.iter().map(|(x, y)| in_steps(&picture[(y * SIZE.0 + x) as usize])).collect();
                for (shown, exact) in shown.chunks(64).zip(exact.chunks(64)) {
                    sums[0] += shown.iter().zip(exact).map(|(a, b)| off(a, b).powi(2)).sum::<f64>() / 64.0;
                    let [small, large] = [4, 8].map(|k| {
                        let (shown, exact) = (blocks(shown, 8, k), blocks(exact, 8, k));
                        shown.iter().zip(&exact).map(|(a, b)| off(a, b).powi(2)).collect::<Vec<_>>()
                    });
                    sums[1] += small.iter().sum::<f64>() / 4.0;
                    sums[2] += large[0];
                    sums[3] = large[0].max(sums[3]);
                }
                if kind == 0 {
                    given += exact.iter().map(|p| p[1]).sum::<f64>();
                    seen += shown.iter().map(|p| p[1]).sum::<f64>();
                }
            }
        }
        let judged = (6 * blocks_each) as f64;
        let [image, worst, best] =
            sums.map(|[pixels, small, large, largest]| [pixels / judged, small / judged, large / judged, largest].map(f64::sqrt));
        let share = seen / given;
        println!("{name}: out of the image {image:.2?}, 4 samples in every pixel {worst:.2?}, 18 {best:.2?}; {share:.4} of the light");
        for ((off, allowed), worst) in image.iter().zip(allowed).zip(worst) {
            assert!(*off < allowed, "{name}: off by {image:.2?}, {allowed:?} allowed");
            assert!(afar || *off < 0.5 * worst, "{name}: off by {image:.2?}, and with 4 samples in every pixel by {worst:?}");
        }
        // (From afar only blocks are looked at that show light, and so none that has lost all of it to its neighbours. There it was
        // 1.05 and 1.09.)
        assert!((0.97..if afar { 1.12 } else { 1.03 }).contains(&share), "{name}: {share:.4} of the light");
    }
}

/// Without air it is the same image, drawn from the same numbers to the last bit, and no table of the air is there. And the ground is as
/// dark as without lights where nobody can see any before it, bit for bit. (How well it shows them is what the test above asks.)
///
/// (Until 2026-12-25 there was no image without a table of the air. Then a phone's GPU was seen to draw lights wrongly that every
/// pixel works out: docs/DRIVERS.md.)
#[test]
fn e2e_without_air_northern_lights_come_out_of_the_same_image() {
    const SIZE: (u32, u32) = (320, 200);
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    for (height, colat, aside, above) in [(2.0e3, 34.0, 0.0, 0.0), (400.0e3, 45.0, 0.0, 0.02), (1_000.0e3, 50.0, -0.4, 0.0)] {
        let view = Place { height, colat, aside, above }.view(SIZE, PHONE);
        let sky = Sky { kp: 4.0, seconds: 300.0 };
        let [with, without] = [NIGHT, AIRLESS].map(|features| as_it_is(&view, sky, features, 0, LINEAR));
        assert!(with.air.is_some() && with.aurora.is_some(), "from {height} m");
        assert_eq!((without.air, without.moon_air, without.aurora), (None, None, with.aurora), "from {height} m");
        let key = &without.packets()[0].key;
        assert!(atlas_globe::reads_aurora(key) && !atlas_globe::reads_air_table(key), "from {height} m: {key:?}");
        // At every tier it is the same picture, to the last bit.
        let picture = drawn(&mut eng, &without);
        assert!(picture == drawn(&mut eng, &as_it_is(&view, sky, AIRLESS, 3, LINEAR)), "from {height} m: another tier is another picture");
        let lit = picture.iter().filter(|p| in_steps(p)[1] > 20.0).count();
        assert!(4 * lit > picture.len(), "from {height} m: only {lit} pixels show any");
        let dark = drawn(&mut eng, &as_it_is(&view, sky, AIRLESS.without(Features::AURORA), 0, LINEAR));
        let mut on_ground = 0;
        for (x, y) in
            (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))).filter(|(x, y)| height < 80.0e3 && shows_ground(&view, *x, *y))
        {
            let at = (y * SIZE.0 + x) as usize;
            assert_eq!(picture[at], dark[at], "from {height} m: an aurora on the ground, {x}, {y}");
            on_ground += 1;
        }
        assert_eq!(on_ground > 10_000, height < 80.0e3, "from {height} m: {on_ground} pixels of the ground");
    }
}

/// PowerVR's GPUs draw lights wrongly that every pixel works out (docs/DRIVERS.md). So there no pixel does so in any picture: the
/// lights come out of their image also from so far away that other makers' GPUs work them out, and where that image cannot be made
/// there are none.
#[test]
fn e2e_powervr_has_every_aurora_out_of_an_image() {
    const SIZE: (u32, u32) = (320, 200);
    /// Where a program says that every pixel works out an aurora.
    const WORKS_OUT: usize = 5;
    let _gpu = gpu_lock();
    let sky = Sky { kp: 6.0, seconds: 300.0 };
    // (From the last one a pixel sees 15 km.)
    let views = [2.0e3, 400.0e3, 40.0e6].map(|height| {
        let (colat, above) = if height < 1.0e6 { (40.0, 0.02) } else { (60.0, -0.05) };
        Place { height, colat, aside: 0.0, above }.view(SIZE, PHONE)
    });
    for (vendor, is_wrong) in [(0x1010, true), (0x13b5, false)] {
        let _driver = change_reports(move |report| {
            if let Report::Device(device) = report {
                device.vendorID = vendor;
            }
        });
        let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
        assert_eq!(eng.device().vendor, vendor);
        for (n, view) in views.iter().enumerate() {
            for lights in [NIGHT, AIRLESS] {
                let what = format!("view {n}, {lights:?}, maker {vendor:#x}");
                let dark = drawn(&mut eng, &as_it_is(view, sky, lights.without(Features::AURORA), 0, LINEAR));
                let frame = as_it_is(view, sky, eng.parts(lights, true), 0, LINEAR);
                assert_eq!(frame.aurora.is_some(), is_wrong || n < 2, "{what}");
                let key = frame.packets()[0].key;
                assert_eq!(
                    [key.spec[WORKS_OUT] == 1, atlas_globe::reads_aurora(&key)],
                    [n == 2 && !is_wrong, frame.aurora.is_some()],
                    "{what}"
                );
                let lit = drawn(&mut eng, &frame);
                let changed = lit.iter().zip(&dark).filter(|(a, b)| off(a, b) > 0.0).count();
                assert!(20 * changed > lit.len(), "{what}: lights in {changed} pixels");
                // Without one, and without a table.
                let frame = as_it_is(view, sky, eng.parts(lights, false), 0, LINEAR);
                assert_eq!((frame.aurora, frame.air), (None, None), "{what}");
                assert_eq!(frame.packets()[0].key.spec[WORKS_OUT], u32::from(!is_wrong), "{what}");
            }
        }
    }
}

/// The image has kilorayleighs in it, whatever the sun is like: under one that is twice as bright,
/// and at half the exposure, the picture is the same.
#[test]
fn e2e_only_the_product_of_sun_and_exposure_counts() {
    const SIZE: (u32, u32) = (240, 160);
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let sky = Sky { kp: 5.0, seconds: 40.0 };
    let view = Place { height: 400.0e3, colat: 45.0, aside: 0.3, above: 0.03 }.view(SIZE, PHONE);
    let brighter = View { sun_illuminance: 2.0 * view.sun_illuminance, exposure: 0.5 * view.exposure, ..view };
    let [one, other] = [view, brighter].map(|view| {
        let frame = as_it_is(&view, sky, NIGHT, 0, LINEAR);
        assert!(frame.aurora.is_some());
        drawn(&mut eng, &frame)
    });
    assert!(one.iter().filter(|p| p[1] > 0.01).count() > one.len() / 2, "an aurora all over it");
    for (one, other) in one.iter().zip(&other) {
        assert!(off(one, other) <= 0.002 * one[1].abs() + 1.0e-6, "{other:?} instead of {one:?}");
    }
}

/// What a picture changes by that the one before it was not to become: of single pixels, and of the
/// means of 4 x 4, the root mean square, in steps of a display. `right` is what the reference
/// changes by.
fn restless([last, now]: [&[[f64; 3]]; 2], right: [&[[f64; 3]]; 2], width: usize) -> [f64; 2] {
    [1, 4].map(|k| {
        let [a, b, c, d] = [last, now, right[0], right[1]].map(|picture| blocks(picture, width, k));
        let of = |n: usize| (0..3).map(|i| (b[n][i] - a[n][i] - d[n][i] + c[n][i]).abs()).fold(0.0, f64::max);
        ((0..a.len()).map(|n| of(n).powi(2)).sum::<f64>() / a.len() as f64).sqrt()
    })
}

/// Somebody moves, or takes another lens, by a little from each of these views to the next. The
/// number of texels that the image has and the number of samples that they get change with every
/// one of them. Nothing leaps with that:
///
/// - No pixel changes by more from one picture to the next than `largest` times what the largest
///   change is with 256 samples in every pixel.
/// - What a picture changes by that is not there (pixels, and 4 x 4) is no more than `allowed`.
/// - And it is as much in each picture as in the twenty around it, or not half as much more. That
///   would be a leap.
fn moves_without_leaps(way: &str, views: &[View], size: (u32, u32), largest: f64, allowed: [f64; 2]) -> Vec<u64> {
    let mut eng = engine(size.0, size.1, LINEAR);
    let sky = Sky { kp: 4.0, seconds: 100.0 };
    let width = size.0 as usize;
    let mut last: Option<[Vec<[f64; 3]>; 4]> = None;
    // Of the image, and of 4 and 18 samples in every pixel, which the worst tier takes and the
    // best.
    let mut changes = [const { Vec::<[f64; 2]>::new() }; 3];
    let (mut most, mut pictures) = ([0.0f64; 2], Vec::new());
    for view in views {
        let image = as_it_is(view, sky, NIGHT, 0, LINEAR);
        assert!(image.aurora.is_some(), "every one of them has an image");
        let mut picture = |frame: &Frame| -> Vec<_> { drawn(&mut eng, frame).iter().map(in_steps).collect() };
        let others = [4, 18, 256].map(|samples| picture(&in_every_pixel(view, sky, samples, LINEAR)));
        let image = picture(&image);
        pictures.push(hash_of(eng.pixels()));
        let [four, eighteen, right] = others;
        let now = [image, four, eighteen, right];
        if let Some(last) = &last {
            for (way, changes) in changes.iter_mut().enumerate() {
                changes.push(restless([&last[way], &now[way]], [&last[3], &now[3]], width));
            }
            let change = |way: usize| last[way].iter().zip(&now[way]).map(|(a, b)| off(a, b)).fold(0.0, f64::max);
            most = [most[0].max(change(0)), most[1].max(change(3))];
        }
        last = Some(now);
    }
    let mean = |of: &[[f64; 2]]| [0, 1].map(|k| (of.iter().map(|x| x[k] * x[k]).sum::<f64>() / of.len() as f64).sqrt());
    let [image, four, eighteen] = changes.each_ref().map(|of| mean(of));
    let leap = (0..changes[0].len())
        .map(|n| {
            let near = &changes[0][n.saturating_sub(10)..(n + 11).min(changes[0].len())];
            changes[0][n][1] * (near.len() - 1) as f64 / (near.iter().map(|x| x[1]).sum::<f64>() - changes[0][n][1])
        })
        .fold(0.0, f64::max);
    println!("{way}: a pixel changes by {:.1} steps at most, and should by {:.1}", most[0], most[1]);
    println!(
        "  what is not there: {image:.2?} out of the image, {four:.2?} with 4 samples in every pixel, {eighteen:.2?} with 18; {leap:.2} times those around it at most"
    );
    assert!(most[0] < largest * most[1], "{way}: a pixel changes by {:.1} steps, and by {:.1} with 256 samples", most[0], most[1]);
    assert!(image[0] < allowed[0] && image[1] < allowed[1], "{way}: changes by {image:.2?} steps that are not there, {allowed:?} allowed");
    assert!(leap < 1.5, "{way}: one picture changes {leap:.2} times as much as those around it");
    pictures
}

/// From 50 km to 2,500 km, by one and a half percent of the height in each picture, with the edge
/// of the Earth in the middle. And back: every picture is the same as on the way up, bit for bit.
#[test]
fn e2e_no_northern_light_leaps_as_a_viewer_climbs() {
    const SIZE: (u32, u32) = (64, 304);
    const STEPS: u32 = 263;
    let _gpu = gpu_lock();
    let height = |n: u32| 50.0e3 * 50.0f64.powf(f64::from(n) / f64::from(STEPS - 1));
    let views: Vec<View> =
        (0..STEPS).map(|n| Place { height: height(n), colat: 45.0, aside: 0.3, above: 0.02 }.view(SIZE, PHONE)).collect();
    let pictures = moves_without_leaps("a climb", &views, SIZE, 1.1, [1.8, 1.6]);
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    for (view, picture) in views.iter().zip(&pictures).rev() {
        eng.render(&as_it_is(view, Sky { kp: 4.0, seconds: 100.0 }, NIGHT, 0, LINEAR)).unwrap();
        assert_eq!(hash_of(eng.pixels()), *picture, "another picture on the way back");
    }
}

/// The same 400 km up with a lens that gets shorter, from pixels a third as wide as a phone's to
/// some that are six times as wide.
#[test]
fn e2e_no_northern_light_leaps_as_the_lens_changes() {
    const SIZE: (u32, u32) = (64, 304);
    const STEPS: u32 = 201;
    let _gpu = gpu_lock();
    let pixel = |n: u32| 1.0e-4 * 20.0f64.powf(f64::from(n) / f64::from(STEPS - 1));
    let views: Vec<View> =
        (0..STEPS).map(|n| Place { height: 400.0e3, colat: 48.0, aside: 0.3, above: 0.02 }.view(SIZE, pixel(n))).collect();
    moves_without_leaps("a zoom", &views, SIZE, 2.0, [2.1, 1.75]);
}

/// Where a pixel is 9 km wide at the farthest curtains the image ends, and every pixel works out
/// its own aurora, with as many samples as its tier has. There the picture changes at once: from
/// the image to the lowest tier by hardly more than from that one to the best, which is what
/// somebody sees who comes to rest there, and to the best tier by hardly more than from the lowest
/// to the next.
#[test]
fn e2e_the_end_of_the_image_is_no_more_than_a_change_of_tier() {
    const SIZE: (u32, u32) = (480, 304);
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    for (name, height, colat, above) in
        [("400 km", 400.0e3, 45.0, 0.1), ("2,000 km", 2_000.0e3, 50.0, -0.06), ("8,000 km", 8_000.0e3, 60.0, -0.075)]
    {
        let place = Place { height, colat, aside: 0.2, above };
        let sky = Sky { kp: 4.0, seconds: 300.0 };
        // Half of what is left, again and again.
        let (mut narrow, mut wide) = (1.0e-4, 1.0e-2);
        let is_there = |pixel: f64| as_it_is(&place.view(SIZE, pixel), sky, NIGHT, 0, LINEAR).aurora.is_some();
        assert!(is_there(narrow) && !is_there(wide));
        while wide / narrow > 1.0 + 1.0e-5 {
            let middle = 0.5 * (narrow + wide);
            *(if is_there(middle) { &mut narrow } else { &mut wide }) = middle;
        }
        let mut picture = |pixel: f64, tier: u8| -> Vec<_> {
            drawn(&mut eng, &as_it_is(&place.view(SIZE, pixel), sky, NIGHT, tier, LINEAR)).iter().map(in_steps).collect()
        };
        let (last, first) = (picture(narrow, 0), [0, 1, 2, 3].map(|tier| picture(wide, tier)));
        let apart = |a: &[[f64; 3]], b: &[[f64; 3]]| {
            let (a, b) = (blocks(a, SIZE.0 as usize, 4), blocks(b, SIZE.0 as usize, 4));
            (a.iter().zip(&b).map(|(a, b)| off(a, b).powi(2)).sum::<f64>() / a.len() as f64).sqrt()
        };
        let leaps = first.each_ref().map(|tier| apart(&last, tier));
        let tiers = [1, 2, 3].map(|tier| apart(&first[0], &first[tier]));
        println!("{name}, pixels of {narrow:.2e}: to the four tiers {leaps:.2?}, from the lowest to the others {tiers:.2?}");
        assert!(leaps[0] < 1.3 * tiers[2] && leaps[3] < 1.3 * tiers[0], "{name}: {leaps:?}, and from the lowest to the others {tiers:?}");
    }
}

/// At the edge of the Earth the image goes on for a texel and a half as if there were no ground,
/// and every pixel says itself whether it sees what is behind the edge. So no light from there is
/// on the ground: from 2 km up, where all of it comes from behind the edge, the ground is what it
/// is without an aurora, bit for bit. And right above the edge there is no dark seam: every row of
/// pixels has the light that the reference has there, and so has every row of the ground if there
/// are curtains in front of it.
#[test]
fn e2e_the_edge_of_the_earth_is_neither_lit_from_behind_nor_dark() {
    const SIZE: (u32, u32) = (480, 80);
    /// So many rows above the edge and below it.
    const NEAR: usize = 6;
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    // (From nearer to the pole there are curtains before the ground at the edge, and from farther
    // away behind it.)
    let near_and_far = [(300.0e3, [44.0, 34.0, 39.0]), (2_000.0e3, [64.0, 52.0, 58.0])];
    let places = near_and_far.map(|(height, colats)| [PHONE, 1.2e-3].map(|pixel| (height, colats, pixel)));
    for (height, colats, pixel) in [(2.0e3, [36.0; 3], PHONE)].iter().chain(places.as_flattened()).copied() {
        // Red and green, as it is and as it should be, in every row.
        let mut rows = vec![[[0.0f64; 2]; 2]; 2 * NEAR];
        for (n, aside) in [-0.5, 0.0, 0.5].into_iter().enumerate() {
            let sky = Sky { kp: 3.0 + n as f32, seconds: 100.0 * n as f64 };
            let view = Place { height, colat: colats[n], aside, above: 0.0 }.view(SIZE, pixel);
            let frame = as_it_is(&view, sky, NIGHT, 0, LINEAR);
            assert!(frame.aurora.is_some());
            let picture = drawn(&mut eng, &frame);
            let dark = drawn(&mut eng, &as_it_is(&view, sky, NIGHT.without(Features::AURORA), 0, LINEAR));
            let ground = |x: u32| (0..SIZE.1).find(|y| shows_ground(&view, x, *y)).expect("the ground");
            if height < 80.0e3 {
                for (x, y) in (0..SIZE.0).flat_map(|x| (ground(x)..SIZE.1).map(move |y| (x, y))) {
                    let at = (y * SIZE.0 + x) as usize;
                    assert_eq!(picture[at], dark[at], "an aurora on the ground, {x}, {y}");
                }
            }
            let columns = (0..SIZE.0).step_by(5).map(|x| (x, ground(x) - NEAR as u32));
            let at: Vec<_> = columns.flat_map(|(x, first)| (0..2 * NEAR as u32).map(move |row| (x, first + row))).collect();
            let exact = Aurora::new(sky, view.sun_dir).pixels_through_air(&view, &at, 2, 2000.0);
            for (k, ((x, y), exact)) in at.iter().zip(&exact).enumerate() {
                let (n, row) = ((y * SIZE.0 + x) as usize, &mut rows[k % (2 * NEAR)]);
                (0..2).for_each(|c| (row[0][c], row[1][c]) = (row[0][c] + picture[n][c] - dark[n][c], row[1][c] + exact[c]));
            }
        }
        let most = rows.iter().map(|[_, given]| given[0].max(given[1])).fold(0.0, f64::max);
        print!("from {:.0} km, pixels of {pixel:.1e}, so much of red and green in row after row: ", height / 1000.0);
        // (The edge goes through the pixels of the two rows beside it, which are one row here. Each
        // of them sees one side of it, and the reference as much of both as there is.)
        let below = rows.remove(NEAR);
        (0..2).for_each(|which| (0..2).for_each(|c| rows[NEAR - 1][which][c] += below[which][c]));
        for (k, [seen, given]) in rows.iter().enumerate() {
            for c in (0..2).filter(|c| given[*c] > 0.02 * most) {
                let share = seen[c] / given[c];
                print!("{share:.3}{}", if c == 0 { " " } else { ", " });
                let allowed = if k == NEAR - 1 { 0.1 } else { 0.06 };
                assert!(
                    (share - 1.0).abs() < allowed,
                    "{} rows below the edge, channel {c}: {share:.3} of the light",
                    k as i64 - NEAR as i64
                );
            }
        }
    }
}
