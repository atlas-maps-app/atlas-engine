//! Roads in the picture are where they are on the Earth and as wide as they should be, and motorways are
//! told from others. (What they cost, and that nothing of them is there without them, is
//! `lines_life.rs`'s. How they get into tiles is `assembler/tests/strokes.rs`'s, as for all lines.)
#![forbid(unsafe_code)]

use atlas_frame::{Features, View};
use atlas_geo::ecef_to_geodetic;
use atlas_geo::strokes::road_seen_from;
use atlas_globe::{ALBEDO, BORDER_COLOR, ICE_ALBEDO, LAND_ALBEDO, MOTORWAY_COLOR, ROAD_COLOR};
use e2e::land::{Pixels, engine_with, from, shoot_land};
use e2e::lines::{Found, Grid, LINES, Limits, ROADS, draw, toward, woven_roads};
use e2e::{Rng, gpu_lock};

const SIZES: [Pixels; 2] = [(320, 240), (240, 520)];
const ALL: Features = LINES.with(Features::ROADS);

/// Roads and motorways that are the same on every level, seen from 1 km to 10,000 km, from anywhere, on ordinary
/// screens and on finer ones, held against 64 rays through every pixel.
///
/// The limits are those that `e2e_lines_cover_as_much_as_they_have_to` has for rivers and borders, but for one.
/// Where two lines of a kind are side by side in a pixel it shows as much as the one that covers more of it, not
/// as much as both (`docs/parts/lines.md`), and motorways are wide for longer than other lines. So 126 of their
/// 130,772 pixels show too little, each no less than its neighbours do of a single edge. (18 more show too much,
/// at sharp corners seen from low over the ground: that is known, too.)
#[test]
fn e2e_roads_cover_as_much_as_they_have_to() {
    let _gpu = gpu_lock();
    let woven = woven_roads();
    let (mut rng, mut found) = (Rng(0x70ad5), Found::of_roads());
    for size in SIZES {
        let mut eng = engine_with(&woven.0, size);
        for n in 0..100 {
            let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(3.0, 7.0)));
            let density = [1.0, 1.0, 2.6][n % 3];
            let view = View { density, ..toward(&mut rng, place, height, size) };
            found.add(&mut eng, &view, woven, None, |_| true);
        }
    }
    found.within(Limits { stray: 100_000, usual: 0.032, share: 0.002, beside: 0.0015, lost: (0.0005, 0.35) }, 50_000);
}

/// Where lines cross a border is over a motorway, that over another road, and that over a river: each in its own
/// colour, whichever goes across and whichever along. So it is on land, in a lake, at sea and on ice, but for the
/// river, which is under the ice; and where the graticule runs along a road, or along a motorway, it is under that.
/// The colour is all that this asks for, and not the light.
#[test]
fn e2e_what_is_over_what_where_lines_cross() {
    let _gpu = gpu_lock();
    let size = (64, 64);
    // A colour's parts, as parts of all of it, and how far two of them are apart.
    let parts = |rgb: [f64; 3]| rgb.map(|v| v / rgb.iter().sum::<f64>());
    let apart = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    let ground = ALL.with(Features::LAKES).with(Features::ICE);
    // What is everywhere, of land, lakes and ice, and what a river looks like there.
    let everywhere =
        [([true, false, false], ALBEDO), ([true, true, false], ALBEDO), ([false; 3], ALBEDO), ([true, false, true], ICE_ALBEDO)];
    for ((is_all, river), in_the_middle) in everywhere.into_iter().flat_map(|all| [1, 2].map(|nth| (all, nth))) {
        let grid = Grid { in_the_middle };
        let world = grid.on(is_all);
        let mut eng = engine_with(&world, size);
        let mut middle = |x: u32, y: u32, height: f64, features: Features| {
            let place = ecef_to_geodetic(grid.crossing(x, y));
            // On a screen with eight pixels for one: the narrowest of them has 14 pixels.
            let straight_down = from(place.lat.to_degrees(), place.lon.to_degrees(), height, [0.0, -90.0, 45.0], size);
            let view = View { density: 8.0, ..straight_down };
            let (shot, _) = shoot_land(&mut eng, &view, &world, features, 0);
            parts([0, 1, 2].map(|k| f64::from(shot.rgba[32 * 64 + 32][k])))
        };
        let colors = [river, ROAD_COLOR, MOTORWAY_COLOR, BORDER_COLOR];
        for (x, y) in (0..4).flat_map(|x| (0..4).map(move |y| (x, y))) {
            let over = parts(colors[x.max(y) as usize]);
            let seen = middle(x, y, 20_000.0, ground.with(Features::GRATICULE));
            assert!(apart(seen, over) < 0.004, "{x} over {y}, {is_all:?}, {in_the_middle}: {seen:?} and not {over:?}");
        }
        // They are not over each other everywhere: from where no road is seen yet there is the ground. And the
        // graticule is where it was over there.
        let bare = match is_all {
            [_, _, true] => ICE_ALBEDO,
            [true, false, _] => LAND_ALBEDO,
            _ => ALBEDO,
        };
        let [without, with] = [ground, ground.with(Features::GRATICULE)].map(|features| middle(1, 2, 3.0e7, features));
        assert!(apart(without, parts(bare)) < 0.004, "{is_all:?}: {without:?} and not {bare:?}");
        assert!(apart(with, without) > 0.01, "{is_all:?}: no graticule in {with:?}");
    }
}

/// The first roads are seen where a pixel shows 19.6 km, on the third level of a map. From there on a motorway
/// gets a pixel wider with every level, and another road six tenths of one, until they are 3 and 1.8 wide.
#[test]
fn e2e_roads_begin_on_the_third_level() {
    let _gpu = gpu_lock();
    let grid = Grid { in_the_middle: 2 };
    let world = grid.on([true, false, false]);
    let size = (240, 240);
    let mut eng = engine_with(&world, size);
    // How wide they are, where a pixel right under the viewer shows so many metres: a road and a motorway cross
    // there, and no other is less than 25 pixels away. So long is what each has on both sides of the middle.
    let mut wide = |metres: f64| {
        let place = ecef_to_geodetic(grid.crossing(1, 2));
        let height = metres * 240.0 / (2.0 * 22.5f64.to_radians().tan());
        let view = from(place.lat.to_degrees(), place.lon.to_degrees(), height, [0.0, -90.0, 45.0], size);
        let (drawn, _) = draw(&mut eng, &view, &world, ROADS);
        let from_the_middle = |i: usize| (((i % 240) as f64 - 119.5).powi(2) + ((i / 240) as f64 - 119.5).powi(2)).sqrt();
        let near = || drawn.iter().enumerate().filter(|(i, _)| from_the_middle(*i) < 25.0);
        // (Two steps of what the image of the lines holds are as much as light is rounded by.)
        [0, 1].map(|k| near().flat_map(|(_, drawn)| *drawn).map(|drawn| drawn[k]).filter(|drawn| *drawn > 0.008).sum::<f64>() / 50.0)
    };
    assert_eq!(wide(19_700.0), [0.0; 2]);
    for metres in [19_000.0, 16_000.0, 12_000.0, 9_000.0, 6_000.0, 3_000.0, 1_500.0, 500.0] {
        let (wide, levels) = (wide(metres), (road_seen_from(0) / metres).log2());
        let right = [(0.6 * levels).min(1.8), levels.min(3.0)];
        assert!((0..2).all(|k| (wide[k] - right[k]).abs() < 0.02 + 0.03 * right[k]), "{metres} m: {wide:?} and not {right:?}");
    }
}
