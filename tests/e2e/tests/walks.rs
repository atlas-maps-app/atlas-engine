//! The random walks that judge light which is scattered again and again (`tests/e2e/src/walks.rs`),
//! judged themselves, by what is known without them:
//!
//! - published numbers for flat layers, one that scatters to all sides alike (right to 0.3%) and one of
//!   haze (0.4%);
//! - light that turns twice in a flat layer of air and haze, which is worked out as an integral (0.4%);
//! - light that cannot get lost: where nothing takes any, an Earth under a bright sky is as bright as
//!   the sky (0.09%, all rays together);
//! - the first turn, which the other reference works out as an integral (0.03%, all together).
//!
//! That is how exact the walks are that a test takes here, 19 million in all: one standard deviation.
//! `ATLAS_WALKS=25` takes 25 times as many, and is five times as exact. No GPU is needed.
#![forbid(unsafe_code)]

use atlas_geo::WGS84_A;
use atlas_math::DVec3;
use core::f64::consts::PI;
use e2e::atmosphere_reference::{self as truth, EARTH, Model, Quadrature};
use e2e::walks::{Ball, Mean, gather};

/// A mean may be off by so many of its own errors. Chance alone takes one in 150,000 farther.
const FAR: f64 = 4.5;

const COLOURS: [&str; 3] = ["red", "green", "blue"];

/// How many walks a test takes: so many, or `ATLAS_WALKS` times as many. Whatever is off by more than chance
/// shows then: every error shrinks with the square root of that number.
fn walks(n: usize) -> usize {
    n * std::env::var("ATLAS_WALKS").map_or(1, |times| times.parse().expect("ATLAS_WALKS is a whole number"))
}

/// The mean is what it has to be, and known to this share of it: too few walks would agree with anything.
fn assert_is(what: &str, found: Mean, wanted: f64, share: f64) {
    let off = (found.value - wanted) / found.error;
    println!("{what}: {:.6} +- {:.6}, wanted {wanted:.6} ({off:+.1} errors)", found.value, found.error);
    assert!(off.abs() <= FAR, "{what}: {found:?} is {off:+.1} errors off {wanted}");
    assert!(found.error <= share * wanted, "{what}: {found:?} says too little about {wanted}");
}

/// Many means as one: by which share of what it has to be each one is off, and the error of that. All together
/// are known far better than any of them, and what is off by a little everywhere shows.
fn assert_together(what: &str, means: &[(f64, f64)], share: f64) {
    let sum = |part: fn(f64, f64) -> f64| means.iter().map(|&(off, error)| part(off, error)).sum::<f64>();
    let (n, weight) = (means.len() as f64, sum(|_, error| error.powi(-2)));
    let (off, error) = (sum(|off, error| off * error.powi(-2)) / weight, 1.0 / weight.sqrt());
    let usual = (sum(|off, error| (off / error).powi(2)) / n).sqrt();
    println!("{what}: {n} means, off by {:.3} +- {:.3}% all together, and by {usual:.2} of their errors each", 100.0 * off, 100.0 * error);
    assert!(off.abs() <= FAR * error && error < share, "{what}: all together {off} +- {error}");
    // Errors that say too much or too little of themselves would make every other limit here worthless.
    assert!((usual - 1.0).abs() < 4.0 / (2.0 * n).sqrt(), "{what}: means are off by {usual} of the errors that they claim");
}

/// A flat layer, alike from top to bottom: on a ball a million times as large as it is thick. Light that flies
/// straight through meets something `depth` times. The share `omega` of what is stopped is scattered, by
/// the haze's law. The ground is black.
fn layer(depth: f64, omega: f64, g: f64) -> Ball {
    let haze = Model { mie_scattering: omega * depth, mie_extinction: depth, mie_scale_height: f64::INFINITY, mie_g: g, ..EARTH };
    let air = Model { top: 1.0, rayleigh_scattering: [0.0; 3], ozone_absorption: [0.0; 3], ground_albedo: [0.0; 3], ..haze };
    Ball { air, radius: 1.0e6 }
}

/// Somewhere over the x axis, and a direction that rises there by this sine.
fn rising(sine: f64) -> DVec3 {
    DVec3::new(sine, (1.0 - sine * sine).sqrt(), 0.0)
}

/// What a layer without end that scatters to all sides alike sends back is known in closed form (Chandrasekhar
/// 1950), with a function H of the albedo and of each of the two slants. Its values are those of
/// table 3 in <https://arxiv.org/abs/1611.10197>.
#[test]
fn e2e_walks_see_a_deep_layer_as_chandrasekhar_says() {
    // Albedo; how steep the sun stands and H of that; the same of the eye.
    let published = [
        (0.90, (1.0, 1.850_098_516_769_812), (1.0, 1.850_098_516_769_812)),
        (0.90, (0.3, 1.391_350_320_632_572), (0.7, 1.689_347_600_330_646)),
        (0.99, (0.5, 1.848_601_016_447_846), (0.2, 1.399_767_224_074_789)),
    ];
    for (seed, (omega, (sun, h_sun), (eye, h_eye))) in (1u64..).zip(published) {
        let deep = layer(200.0, omega, 0.0);
        let above = DVec3::X * (deep.radius + 1.0);
        let found = deep.ray(0, above, -rising(eye), rising(sun), walks(200_000), seed).all;
        let wanted = omega / (4.0 * PI) * sun / (sun + eye) * h_sun * h_eye;
        assert_is(&format!("deep layer, albedo {omega}, sun {sun}, eye {eye}"), found, wanted, 0.004);
    }
}

/// Haze much like the Earth's, in a layer that is 2 deep, straight below the sun: what van de Hulst's tables (1980)
/// say about it is quoted in table 6.1 of <https://omlc.org/software/mc/mcml/MCman.pdf>.
#[test]
fn e2e_walks_through_haze_agree_with_van_de_hulst() {
    let haze = layer(2.0, 0.9, 0.75);
    let (ground, top) = (DVec3::X * haze.radius, DVec3::X * (haze.radius + 1.0));
    let back = haze.on_surface(0, top, -DVec3::X, DVec3::X, walks(600_000), 1).all;
    assert_is("sent back", back, 0.09739, 0.005);
    // The table's number has in it what comes straight through.
    let through = haze.on_surface(0, ground, DVec3::X, DVec3::X, walks(600_000), 2).all;
    assert_is("scattered through", through, 0.66096 - (-2.0f64).exp(), 0.005);
}

/// Light that has turned twice in a flat layer of air and haze, worked out as an integral: over the two depths in closed
/// form, and over all directions between the turns on a grid. At either turn it meets air or haze, each as often
/// as there is of it, and each turns it by a law of its own. (No other check has much of both in one place, so
/// none would notice a walk that always goes by what there is more of.)
#[test]
fn e2e_walks_tell_air_from_haze_at_every_turn() {
    const G: f64 = 0.75;
    // The haze takes a sixth of what it stops.
    let (air, haze, stopped) = (0.4, 0.5, 0.4 + 0.6);
    let model = layer(0.6, haze / 0.6, G).air;
    let ball = Ball { air: Model { rayleigh_scattering: [air; 3], rayleigh_scale_height: f64::INFINITY, ..model }, radius: 1.0e6 };
    let law = |mu: f64| (air * truth::rayleigh_phase(mu) + haze * truth::henyey_greenstein(G, mu)) / stopped;
    // What is under exp(-x t) from the top of the layer to its bottom.
    let under = |x: f64| (1.0 - (-stopped * x).exp()) / x;
    let above = DVec3::X * (ball.radius + 1.0);
    // How steep the sun stands, and how steep the eye looks down: towards where the sun is, and away from it.
    for (seed, (sun, eye, side)) in (1u64..).zip([(0.5, 0.7, -1.0), (0.5, 0.7, 1.0), (0.9, 0.2, 1.0)]) {
        let (to_sun, back) = (rising(sun), rising(eye));
        let dir = DVec3::new(-back.x, side * back.y, 0.0);
        // How much of the light comes through on its three ways, for a middle one that rises so steeply.
        let through = |rise: f64| {
            let (steep, level) = (rise.abs(), under(1.0 / eye + 1.0 / sun));
            if rise > 0.0 {
                (level - under(1.0 / eye + 1.0 / steep)) / (1.0 - steep / sun) / eye
            } else {
                let left = |steep: f64| (-stopped * (1.0 / steep + 1.0 / sun)).exp();
                (level - (left(steep) - left(eye)) / (1.0 / eye - 1.0 / steep)) / (1.0 + steep / sun) / eye
            }
        };
        // (An even number: none is level, and none as steep as the sun or the eye.)
        const RISES: usize = 1_000;
        const AROUND: usize = 400;
        let mut wanted = 0.0;
        for i in 0..RISES {
            let rise = 2.0 * (i as f64 + 0.5) / RISES as f64 - 1.0;
            let ways = through(rise) * 4.0 * PI / (RISES * AROUND) as f64;
            for j in 0..AROUND {
                let (sin, cos) = (2.0 * PI * (j as f64 + 0.5) / AROUND as f64).sin_cos();
                let middle = DVec3::new(rise, 0.0, 0.0) + DVec3::new(0.0, cos, sin) * (1.0 - rise * rise).sqrt();
                wanted += law(dir.dot(middle)) * law(middle.dot(to_sun)) * ways;
            }
        }
        let found = ball.ray(0, above, dir, to_sun, walks(1_000_000), seed);
        assert_is(&format!("turned twice in air and haze, sun {sun}, eye {eye}, {side}"), found.twice, wanted, 0.005);
    }
}

/// A place in the plane of the equator, so high above the x axis.
fn above(height: f64) -> DVec3 {
    DVec3::X * (WGS84_A + height)
}
/// A direction in that plane, so many degrees above what is level there. Beyond 90 it looks the other way.
fn over(degrees: f64) -> DVec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    DVec3::new(sin, cos, 0.0)
}

/// Under a sky that is bright all over nobody can see what only scatters: a ray brings as much light as
/// if nothing were there. So all that it brings after a turn or more is what does not come straight, on the
/// ball of the Earth, through its air, over ground as white as can be, whatever the laws of scattering are.
#[test]
fn e2e_walks_lose_no_light_where_nothing_takes_any() {
    let white = Model { mie_scattering: EARTH.mie_extinction, ozone_absorption: [0.0; 3], ground_albedo: [1.0; 3], ..EARTH };
    let ball = Ball { air: white, radius: WGS84_A };
    // Up, towards the horizon and to the ground; through the edge of the air, and past it to the ground.
    let rays = [(2.0, 90.0), (2.0, 20.0), (2.0, 2.0), (10.0e3, 0.0), (10.0e3, -30.0), (99.0e3, -90.0), (99.0e3, -9.0), (99.0e3, -10.2)];
    let mut means = Vec::new();
    for (seed, (height, look)) in (1u64..).zip(rays) {
        let (eye, dir) = (above(height), over(look));
        let to_the_ground = truth::in_shadow(eye, dir);
        for (colour, name) in COLOURS.into_iter().enumerate() {
            let straight = if to_the_ground { 0.0 } else { truth::sun_transmittance(&white, eye, dir, Quadrature::DEFAULT)[colour] };
            let light = gather(walks(200_000), seed, |rng| {
                let part_of_the_sky = rng.direction();
                ball.walk(colour, eye, dir, part_of_the_sky, rng).map(|light| 4.0 * PI * light)
            });
            assert_is(&format!("from {height} m, {look} degrees, {name}"), light.all, 1.0 - straight, 0.02);
            means.push((light.all.value / (1.0 - straight) - 1.0, light.all.error / (1.0 - straight)));
        }
    }
    assert_together("nothing takes any light", &means, 0.002);
}

/// The first turn, which the other reference works out as an integral over the ellipsoid's air. In the equator's
/// plane that is the air of a ball, so nothing may be off but by chance: no ray, and not all together.
#[test]
fn e2e_walks_see_the_first_turn_as_the_other_reference_does() {
    let ball = Ball { air: EARTH, radius: WGS84_A };
    // How high the eye is, how high it looks, how high the sun stands there.
    let rays = [
        // From the ground: by day, away from the sun, low suns, dusk.
        (2.0, 60.0, 60.0),
        (2.0, 5.0, 50.0),
        (2.0, 175.0, 20.0),
        (2.0, 8.0, 5.0),
        (2.0, 3.0, 0.5),
        (2.0, 8.0, -4.0),
        // From 10 km: to the ground, along the haze, to the horizon.
        (10.0e3, -40.0, 30.0),
        (10.0e3, -3.5, 10.0),
        (10.0e3, 0.0, 60.0),
        (10.0e3, 178.0, 3.0),
        // From space: straight down, slanting, through the edge of the air by day and at dusk.
        (400.0e3, -90.0, 80.0),
        (400.0e3, -25.0, 40.0),
        (400.0e3, -19.0, 30.0),
        (400.0e3, -160.6, 70.0),
        (400.0e3, -19.5, -21.0),
        (13.0e6, -90.0, 45.0),
    ];
    let mut means = Vec::new();
    for (seed, (height, look, sun)) in (1u64..).zip(rays) {
        let (eye, dir, to_sun) = (above(height), over(look), over(sun));
        let truth = truth::ray_radiance(&EARTH, eye, dir, to_sun, 1.0, Quadrature::DEFAULT).rgb;
        for (colour, name) in COLOURS.into_iter().enumerate() {
            let light = ball.ray(colour, eye, dir, to_sun, walks(200_000), seed);
            assert_is(&format!("from {height} m, {look} degrees, sun {sun}, {name}"), light.once, truth[colour], 0.03);
            let more = [light.more.value, light.more.error].map(|part| 100.0 * part / light.all.value);
            println!("    turned more often: {:.1} +- {:.1}% of all", more[0], more[1]);
            means.push((light.once.value / truth[colour] - 1.0, light.once.error / truth[colour]));
        }
    }
    assert_together("the first turn", &means, 0.001);
}
