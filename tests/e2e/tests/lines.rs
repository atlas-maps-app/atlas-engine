//! Rivers and borders in the picture are where they are on the Earth, and as wide as they should
//! be, with smooth edges.
//!
//! What a pixel has to show is asked of the lines themselves with 64 rays through it
//! (`e2e::lines::Courses`). What has to be exact is shown with lines that are the very same on
//! every level of tiles.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::Settings;
use atlas_frame::{Features, Frame, Line, OutputMode, View};
use atlas_geo::ray_ellipsoid;
use atlas_globe::{ALBEDO, BORDER_COLOR, ICE_ALBEDO, LAND_ALBEDO};
use e2e::land::{Pixels, World, engine_with, from, land_frame, made_up, shares_in, shoot_land};
use e2e::lines::{
    Apart, Courses, Found, LINES, Limits, all_land_with, draw, drawn_by_nobody, of_the_shipped, only, shipped_on_all_land, straight,
    tile_of, toward, woven,
};
use e2e::reference::screen_ray;
use e2e::{Rng, gpu_lock};

const SIZES: [Pixels; 2] = [(320, 240), (240, 520)];

/// Lines that are the same on every level, seen from 1 km to 30,000 km, from anywhere, on ordinary
/// screens and on finer ones. (0.028 apart is what `docs/parts/lines.md` says about the way they are
/// drawn. Lines that turn or cross in a pixel make most of it.)
#[test]
fn e2e_lines_cover_as_much_as_they_have_to() {
    let _gpu = gpu_lock();
    let woven = woven();
    let (mut rng, mut found) = (Rng(0x11e5), Found::default());
    for size in SIZES {
        let mut eng = engine_with(&woven.0, size);
        for n in 0..150 {
            let (place, height) = (woven.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(3.0, 7.5)));
            let density = [1.0, 1.0, 2.6][n % 3];
            let view = View { density, ..toward(&mut rng, place, height, size) };
            found.add(&mut eng, &view, woven, None, |_| true);
        }
    }
    found.within(Limits { stray: 100_000, usual: 0.032, share: 0.002, beside: 0.001, lost: (0.0005, 0.35) }, 150_000);
}

/// The rivers and borders that ship, dashes and all, from 300 m to 60 km: as the last level has them,
/// which is all that is drawn from there. (But for the long edges that are cut. How they are told of
/// from farther away is `lines_anywhere.rs`'s. The first drawing that was reviewed was 0.023 apart.)
#[test]
fn e2e_rivers_and_borders_are_as_the_last_level_has_them() {
    let _gpu = gpu_lock();
    let shipped = shipped_on_all_land();
    let unsure = of_the_shipped(Courses::that_are_cut);
    let (mut rng, mut found, mut pictures) = (Rng(0x5417), Found::default(), 0);
    // (A tile says how many levels there are below its own.)
    let is_last = |frame: &Frame| Line::ALL.iter().flat_map(|line| frame.lines_of(*line)).all(|tile| tile.push[3] >> 4 & 15 == 0);
    for size in SIZES {
        let mut eng = engine_with(&shipped.0, size);
        for n in 0..100 {
            let (place, height) = (shipped.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(2.5, 4.8)));
            let view = toward(&mut rng, place, height, size);
            found.add(&mut eng, &view, shipped, Some(&unsure), |frame| {
                pictures += u32::from(is_last(frame));
                is_last(frame)
            });
        }
    }
    assert!(pictures > 100, "{pictures} pictures with nothing but the last level");
    found.within(Limits { stray: 100_000, usual: 0.02, share: 0.003, beside: 0.001, lost: (0.0002, 0.1) }, 30_000);
}

/// From afar coarser levels are drawn, from which most corners are gone. All the same nothing is more
/// than a pixel beside its place, nothing is missing, and all is as wide.
#[test]
fn e2e_rivers_and_borders_from_afar_are_where_they_are_from_close_by() {
    let _gpu = gpu_lock();
    let shipped = shipped_on_all_land();
    let unsure = of_the_shipped(Courses::that_are_dashed);
    let (mut rng, mut found) = (Rng(0xafa2), Found::default());
    for size in SIZES {
        let mut eng = engine_with(&shipped.0, size);
        for n in 0..60 {
            let (place, height) = (shipped.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(5.0, 7.5)));
            let view = toward(&mut rng, place, height, size);
            found.add(&mut eng, &view, shipped, Some(&unsure), |_| true);
        }
    }
    found.within(Limits { stray: 100_000, usual: 0.08, share: 0.02, beside: 0.005, lost: (0.012, 0.75) }, 60_000);
}

/// Lines that nobody has ever drawn, from a map through the assembler to the picture. Here the map is
/// asked, in latitude and longitude.
#[test]
fn e2e_lines_are_where_the_map_has_them() {
    let _gpu = gpu_lock();
    let made = drawn_by_nobody();
    let (mut rng, mut found) = (Rng(0x0a9), Found::default());
    for size in SIZES {
        let mut eng = engine_with(&made.0, size);
        for n in 0..80 {
            let (place, height) = (made.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(5.0, 7.5)));
            let view = toward(&mut rng, place, height, size);
            found.add(&mut eng, &view, made, None, |_| true);
        }
    }
    found.within(Limits { stray: 100_000, usual: 0.07, share: 0.01, beside: 0.002, lost: (0.006, 0.8) }, 200_000);
}

/// The longest edges there are on each level, seen from anywhere, in a picture that is so high that a
/// tile gets as large in it as in any. An edge is straight in space: its middle is under the ground, on
/// the first level by 4.4 km, and seen from the side it is beside its place. So the shader raises it, at
/// both ends as far over the ground as its middle is under it. (When it was raised for somebody far away as
/// for one close by, rivers were 0.029 apart here and borders 0.037, 95 and 159 of their pixels showed
/// nothing, and one was wrong by 0.50.)
#[test]
fn e2e_an_edge_is_in_its_place_on_every_level() {
    let _gpu = gpu_lock();
    let straight = straight();
    let (mut rng, mut found, mut levels) = (Rng(0x1e7e1), Found::default(), 0);
    let size = (480, 720);
    let mut eng = engine_with(&straight.0, size);
    for n in 0..120 {
        let (place, height) = (straight.1[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(5.0, 7.3)));
        let view = toward(&mut rng, place, height, size);
        found.add(&mut eng, &view, straight, None, |frame| {
            // (A tile says how many levels there are below its own.)
            Line::ALL.iter().flat_map(|line| frame.lines_of(*line)).for_each(|tile| levels |= 1 << (tile.push[3] >> 4 & 15));
            true
        });
    }
    assert!(levels == (1 << 7) - 1, "tiles of every level: {levels:b}");
    found.within(Limits { stray: 1_000_000, usual: 0.025, share: 0.001, beside: 0.0002, lost: (0.0006, 0.1) }, 30_000);
    assert!(found.apart.iter().all(|apart| apart.worst < 0.36), "{:?}", found.apart);
}

/// What everybody can look up on another map: a river or a border goes through these places. The files
/// are made for maps at 1:10 million, on which a pen's line is 3 km wide.
#[test]
fn e2e_known_rivers_and_borders_are_there() {
    let _gpu = gpu_lock();
    let (world, _) = shipped_on_all_land();
    let size = (160, 160);
    let mut eng = engine_with(world, size);
    // What there is of each in the middle of a picture from 100 km up, less than 5 km away.
    let mut there = |lat: f64, lon: f64| {
        let view = from(lat, lon, 100_000.0, [0.0, -90.0, 45.0], size);
        let (drawn, _) = draw(&mut eng, &view, world, LINES);
        let metres = 2.0 * 100_000.0 * 22.5f64.to_radians().tan() / 160.0;
        let near = |i: usize| (i as f64 % 160.0 - 79.5).hypot((i / 160) as f64 - 79.5) * metres < 5_000.0;
        let mut most = [0.0f64; 2];
        for drawn in drawn.iter().enumerate().filter(|(i, _)| near(*i)).filter_map(|(_, drawn)| *drawn) {
            most = [most[0].max(drawn[0]), most[1].max(drawn[1])];
        }
        most
    };
    for (name, lat, lon) in [
        ("the Rhine at Cologne", 50.941, 6.965),
        ("the Danube in Budapest", 47.499, 19.044),
        ("the Nile in Cairo", 30.044, 31.229),
        ("where the two Niles meet", 15.612, 32.495),
        ("the Seine in Paris", 48.855, 2.347),
        ("the Mississippi at St. Louis", 38.625, -90.182),
        ("the Yangtze in Wuhan", 30.550, 114.288),
        ("the Amazon at Obidos", -1.919, -55.518),
        ("the Congo at Kinshasa", -4.300, 15.300),
        ("the Volga at Volgograd", 48.708, 44.530),
        ("the Ganges at Varanasi", 25.307, 83.012),
        ("the Murray at Mildura", -34.180, 142.160),
    ] {
        let [river, _] = there(lat, lon);
        assert!(river > 0.9, "{name}: {river}");
    }
    for (name, lat, lon) in [
        ("Germany, France and Switzerland", 47.590, 7.589),
        ("Germany, Belgium and the Netherlands", 50.755, 6.021),
        ("Norway, Sweden and Finland", 69.060, 20.549),
        ("the top of Mount Everest", 27.988, 86.925),
        ("the Peace Arch", 49.002, -122.757),
        ("the 49th parallel, far from anything", 49.0, -105.0),
        ("the 141st meridian, between Alaska and the Yukon", 65.0, -141.0),
        ("Egypt and Sudan on the 22nd parallel", 22.0, 28.0),
        ("Argentina, Brazil and Paraguay", -25.594, -54.594),
        ("the Aconcagua's neighbour, the pass of Los Libertadores", -32.826, -70.071),
    ] {
        let [_, border] = there(lat, lon);
        assert!(border > 0.9, "{name}: {border}");
    }
    for (name, lat, lon) in [
        ("the middle of Australia", -25.61, 134.35),
        ("the ice of Greenland", 72.58, -38.46),
        ("the South Pole", -89.9, 0.0),
        ("the Pacific", 0.0, -150.0),
        ("the Empty Quarter", 20.5, 49.5),
    ] {
        assert!(there(lat, lon).iter().all(|line| *line < 0.005), "{name}: {:?}", there(lat, lon));
    }
}

/// On a screen with twice as many pixels for the same thing a line has twice as many, and looks the
/// same: four pixels there show together what one shows here.
#[test]
fn e2e_a_finer_screen_shows_the_same_lines() {
    let _gpu = gpu_lock();
    let (world, courses) = woven();
    let mut rng = Rng(0xf1e5);
    let (size, fine) = ((240, 180), (480, 360));
    let (mut eng, mut finer) = (engine_with(world, size), engine_with(world, fine));
    let (mut apart, mut as_ever) = ([Apart::default(); 2], [Apart::default(); 2]);
    for n in 0..60 {
        let (place, height) = (courses[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(3.0, 7.5)));
        let view = toward(&mut rng, place, height, size);
        let (here, _) = draw(&mut eng, &view, world, LINES);
        let of_four = |drawn: &[Option<[f64; 2]>], i: usize| {
            let (x, y) = (i % 240 * 2, i / 240 * 2);
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| drawn[(y + dy) * 480 + x + dx]);
            let all = four.into_iter().collect::<Option<Vec<_>>>()?;
            Some([0, 1].map(|k| all.iter().map(|drawn| drawn[k]).sum::<f64>() / 4.0))
        };
        for (density, apart) in [(2.0, &mut apart), (1.0, &mut as_ever)] {
            let (there, _) = draw(&mut finer, &View { width: 480, height: 360, density, ..view }, world, LINES);
            for (i, here) in here.iter().enumerate() {
                let (Some(here), Some(there)) = (here, of_four(&there, i)) else { continue };
                // What is under a border nobody sees.
                for k in (0..2).filter(|k| here[*k].max(there[*k]) > 0.02 && (*k == 1 || here[1].max(there[1]) < 0.1)) {
                    apart[k].add(there[k], here[k]);
                }
            }
        }
    }
    let share = |apart: Apart| apart.covered[0] / apart.covered[1];
    for (apart, as_ever) in apart.iter().zip(as_ever) {
        assert!(
            apart.pixels > 10_000 && apart.usual() < 0.035 && (share(*apart) - 1.0).abs() < 0.01,
            "{} {}: {apart:?}",
            apart.usual(),
            share(*apart)
        );
        // Which says something, for without that they would be lost there.
        assert!(share(as_ever) < 0.75 && as_ever.usual() > 0.2, "{} {}", as_ever.usual(), share(as_ever));
    }
}

/// From 30,000 km down to 3 km over the same place, by one part in a hundred from picture to picture:
/// lines come as nothing and grow, so that there never is one all at once, be it because a finer
/// level begins.
#[test]
fn e2e_lines_come_and_grow_without_a_jump() {
    let _gpu = gpu_lock();
    let (world, _) = shipped_on_all_land();
    let size = (200, 200);
    let mut eng = engine_with(world, size);
    for (lat, lon) in [(47.6, 9.5), (30.0, 78.0), (-25.6, -54.6)] {
        let mut before: Option<[f64; 2]> = None;
        // The largest step from one picture to the next, and the most there was in any.
        let (mut jumps, mut most) = ([0.0f64; 2], [0.0f64; 2]);
        let mut height = 30_000_000.0;
        while height > 3_000.0 {
            let view = from(lat, lon, height, [0.0, -90.0, 45.0], size);
            let (drawn, _) = draw(&mut eng, &view, world, LINES);
            let mut covered = [0.0; 2];
            drawn.iter().flatten().for_each(|drawn| covered.iter_mut().zip(drawn).for_each(|(sum, one)| *sum += one));
            if let Some(before) = before {
                for k in 0..2 {
                    jumps[k] = jumps[k].max((covered[k] - before[k]).abs() / 40_000.0);
                }
            }
            most = [0, 1].map(|k| most[k].max(covered[k]));
            before = Some(covered);
            height *= 0.99;
        }
        // One in 500 pixels: that much a line covers that is one pixel wide and goes through two
        // fifths of the picture.
        assert!(jumps.iter().all(|jump| *jump < 0.002), "{lat} {lon}: {jumps:?}");
        assert!(most.iter().all(|most| *most > 200.0), "{lat} {lon}: there have to be rivers and borders on the way: {most:?}");
    }
}

/// Two views straight down to a place from as good as the same height, right above and right below every
/// one at which a frame says something else about lines ([`changes_seen`]).
fn changes(world: &World, (lat, lon): (f64, f64), size: Pixels, density: f32) -> Vec<([View; 2], bool)> {
    // (Through a lens that makes a tile as large as on a real screen: larger than the picture.)
    let view = |height: f64, times: u32| {
        let lens = 2.0 * (f64::from(times) * 5.5f64.to_radians().tan()).atan().to_degrees();
        View { density, ..from(lat, lon, height, [0.0, -90.0, lens], (size.0 * times, size.1 * times)) }
    };
    changes_seen(world, view, [100_000_000.0, 2.0])
}

/// Two views from as good as the same height, right above and right below every one between two at which a
/// frame says something else about lines in whole numbers: other tiles in the place of some (`true`), or
/// only that one comes into the picture or leaves it, or has more lines or fewer. `view` says what is seen
/// from a height, or in a picture that is so many times larger on all sides, with pixels as large: what
/// leaves the picture is still there.
fn changes_seen(world: &World, view: impl Fn(f64, u32) -> View, [highest, lowest]: [f64; 2]) -> Vec<([View; 2], bool)> {
    let tiles = |view: View| {
        let frame = land_frame(&view, Some(world), Settings { features: LINES, tier: 0, output: OutputMode::LinearHdr });
        let of = |line: Line| frame.lines_of(line).iter().map(move |draw| (line as u32, draw));
        let mut all: Vec<_> = Line::ALL
            .into_iter()
            .flat_map(of)
            .map(|(line, draw)| ((line, tile_of(&draw.push, &view, world.mosaic.levels())), [draw.first, draw.count]))
            .collect();
        all.sort_unstable_by_key(|((line, tile), _)| (*line, tile.level, tile.face, tile.x, tile.y));
        all
    };
    let look = |height: f64| (height, tiles(view(height, 1)));
    let mut found = Vec::new();
    let mut above = look(highest);
    while above.0 > lowest {
        let mut below = look(0.95 * above.0);
        if above.1 == below.1 {
            above = below;
            continue;
        }
        // The first of the changes on the way.
        while above.0 / below.0 > 1.0 + 1e-7 {
            let middle = look(0.5 * (above.0 + below.0));
            if middle.1 == above.1 { above = middle } else { below = middle }
        }
        let is_gone = |one: &(f64, Vec<_>), other: f64| {
            let there = tiles(view(other, 2));
            one.1.iter().any(|(tile, _)| !there.iter().any(|(this, _)| this == tile))
        };
        let is_replaced = is_gone(&above, below.0) || is_gone(&below, above.0);
        found.push(([above.0, below.0].map(|height| view(height, 1)), is_replaced));
        above = below;
    }
    found
}

/// On the way down to a place everything grows little by little, but for what a frame says in whole
/// numbers: in which tiles lines are drawn, and how many of the lines there. So here are all heights at
/// which one of these changes, right above and right below, and every pixel counts for itself. (The test
/// before this one adds up whole pictures: what goes in one place and comes in another it does not see.
/// A review found that, and that it fails where many dashes are.)
///
/// A line that begins, or a tile that comes into the picture or leaves it, is not to be seen. Where a tile
/// is replaced by its quarters a whole line moves, by about a pixel at most: nearly all that is covered
/// then was so before, or is no more than a pixel beside what was. Dashes are elsewhere on their line at
/// once, for they are as long in the picture on every level. That is a known flaw, and this is how much
/// of one (`docs/parts/lines.md`).
#[test]
fn e2e_nothing_but_dashes_jumps_where_tiles_change() {
    let _gpu = gpu_lock();
    let (world, _) = shipped_on_all_land();
    let strokes = [&world.rivers, &world.borders].map(|strokes| strokes.as_ref().expect("lines"));
    // Two of the review, and those where most changed of 16 with many lines or dashes, the last one for
    // rivers that are dry for a part of the year. Some on a screen with four pixels for one, too.
    let (east, south, high, plain, bend, dry) = ((28.0, 95.0), (10.0, 31.0), (35.0, 77.5), (30.0, 78.0), (34.6, 109.8), (-18.4, 145.4));
    let whole = [(east, 1), (east, 2), (south, 1), (plain, 1), (bend, 1)];
    let dashed = [(east, 1), (east, 2), (high, 1), (dry, 2)];
    // At most so much of the picture is another, so much of what lines cover, and so much of that is
    // farther than a pixel from where there was a line, or will be one, and in no pixel more than that.
    // (Dashes had 1.1 and 0.7, in all pictures in which lines covered more than a 2000th. There was one with
    // few lines, 1300 km over the last place: 0.00074 of it is covered. That it kept to these limits was due to
    // what light is rounded by, which was added to that, and with another driver it did not. For each of the
    // pictures here these are as strict as the others were, or stricter.)
    let limits = [[0.01, 0.45, 0.035, 0.55], [0.01, 1.0, 0.64, 1.01]];
    for (places, dashes, limits) in [(&whole[..], false, limits[0]), (&dashed[..], true, limits[1])] {
        let [rivers, borders] = strokes.map(|strokes| only(dashes, strokes));
        let world = all_land_with(Some(rivers), Some(borders));
        // The most in any of the changes, and in all of them that nobody may see.
        let (mut worst, mut unseen, mut replaced) = ([0.0f64; 4], 0.0f64, 0);
        for &(place, density) in places {
            let size = (300 * density, 300 * density);
            let mut eng = engine_with(&world, size);
            for (two, is_replaced) in changes(&world, place, size, density as f32) {
                let [above, below] = two.map(|view| draw(&mut eng, &view, &world, LINES).0);
                let changed = changed(&above, &below, size);
                if is_replaced {
                    replaced += 1;
                    changed.iter().for_each(|of_a_kind| worst = [0, 1, 2, 3].map(|i| worst[i].max(of_a_kind[i])));
                } else {
                    unseen = changed.iter().fold(unseen, |unseen, of_a_kind| unseen.max(of_a_kind[4]));
                }
            }
            println!("dashes {dashes} {place:?} x{density}: {replaced} replaced, {worst:.4?}, unseen {unseen:.4}");
        }
        assert!(replaced > 20 && unseen < 0.01, "{replaced} replaced, and {unseen} where none is");
        assert!(worst.iter().zip(limits).all(|(most, limit)| *most < limit), "{worst:?} of {limits:?}, dashes: {dashes}");
    }
}

/// A line that is straight is the same on every level: a coarser one has nothing to leave out. So what
/// changes of it where tiles are replaced by their quarters is only how far its edges are beside their
/// place, for an edge is straight in space and the ground is not. That is seen from the side, so these
/// look at it aslant. No pixel changes by more than a quarter of what it shows of a line that covers it.
/// (By 0.70 when an edge was raised for somebody far away as for one close by. And by 0.42 as long as its
/// ends were not seen where the corners are: the middle of a pixel between a fine tile and a coarse one
/// belonged to neither of them.)
#[test]
fn e2e_a_straight_line_stays_where_it_is_when_tiles_change() {
    let _gpu = gpu_lock();
    let (world, courses) = straight();
    let size = (480, 720);
    let mut eng = engine_with(world, size);
    let (mut rng, mut most, mut replaced) = (Rng(0x57a1), [0.0f64; 2], 0);
    for n in 0..8 {
        let place = courses[n % 2].somewhere(&mut rng);
        let view = |height: f64, times: u32| {
            // From the same side at every height.
            let view = toward(&mut Rng(0x57a2 + n as u64), place, height, (size.0 * times, size.1 * times));
            let lens = 2.0 * (f64::from(times) * 22.5f64.to_radians().tan()).atan();
            View { camera: Camera { fov_y: lens, ..view.camera }, ..view }
        };
        for (two, is_replaced) in changes_seen(world, view, [20_000_000.0, 20_000.0]) {
            let [above, below] = two.map(|view| draw(&mut eng, &view, world, LINES).0);
            let of_a_kind = changed(&above, &below, size);
            if is_replaced {
                replaced += 1;
                most = [0, 1].map(|k| most[k].max(of_a_kind[k][4]));
            }
        }
    }
    println!("{replaced} replaced, at most {most:.4?} in a pixel");
    assert!(replaced > 90 && most.iter().all(|most| *most < 0.26), "{replaced} replaced, {most:?} in a pixel");
}

/// Of rivers and of borders: how much two pictures differ, as a part of the picture and of what lines cover
/// there; how much of that is farther than a pixel from any line in the other one, as a part of what lines
/// cover; how much one pixel has of that at most; and how much one differs at most.
fn changed(above: &[Option<[f64; 2]>], below: &[Option<[f64; 2]>], size: Pixels) -> [[f64; 5]; 2] {
    let (width, height) = (size.0 as usize, size.1 as usize);
    // The most that a pixel or one of its neighbours shows of a line.
    let around = |all: &[Option<[f64; 2]>], x: usize, y: usize, k: usize| {
        let rows = y.saturating_sub(1)..(y + 2).min(height);
        let near = rows.flat_map(|y| (x.saturating_sub(1)..(x + 2).min(width)).map(move |x| y * width + x));
        near.filter_map(|i| all[i]).fold(0.0, |most, covered| f64::max(most, covered[k]))
    };
    [0, 1].map(|k| {
        let (mut covered, mut other, mut beside, mut most, mut most_other) = (0.0, 0.0, 0.0, 0.0f64, 0.0f64);
        for (i, (a, b)) in above.iter().zip(below).enumerate() {
            let (Some(a), Some(b)) = (a, b) else { continue };
            // (What is under a border nobody sees.)
            if k == 0 && a[1].max(b[1]) > 0.1 {
                continue;
            }
            // (Nor is there a line where no more is seen than what light is rounded by. That is less than
            // 0.001 of a pixel, but much the same in all of them: in the picture with the fewest lines it was a
            // quarter of what these cover, all added up, and with another driver as much less than nothing.
            // This hides nothing but lines of less than 0.004 of a pixel, which began less than 0.006 of a
            // zoom level ago: one right across a picture is hidden if it goes or comes as a whole, that is
            // 1.2 of 90,000 pixels. If every pixel of a picture had such a line, 0.004 of the picture could go
            // unnoticed.)
            if a[k].max(b[k]) < 0.004 {
                continue;
            }
            let change = (a[k] - b[k]).abs();
            (covered, other, most_other) = (covered + 0.5 * (a[k] + b[k]), other + change, most_other.max(change));
            if change > 0.004 {
                let (x, y) = (i % width, i / width);
                let from_nowhere = (b[k] - around(above, x, y, k)).max(a[k] - around(below, x, y, k)).max(0.0);
                (beside, most) = (beside + from_nowhere, most.max(from_nowhere));
            }
        }
        let all = f64::from(size.0 * size.1);
        // (Lines that cover less than a 1000th of the picture are taken for as much: of three dashes it is
        // chance how many of them are where some were before.)
        let of_lines = f64::max(covered, 0.001 * all);
        [other / all, other / of_lines, beside / of_lines, most, most_other]
    })
}

/// Rivers are part of the land, and under the ice; lakes and the sea look like them. Borders go over
/// everything. So from what a pixel shows without lines, and how much of it is covered on a globe
/// that is all land, follows what it shows with them.
#[test]
fn e2e_rivers_are_under_the_ice_and_borders_over_everything() {
    let _gpu = gpu_lock();
    let (bare, courses) = woven();
    let (made, _) = made_up();
    let world = World::with(made.mosaic.clone(), made.lakes.clone(), made.ice.clone(), bare.rivers.clone(), bare.borders.clone());
    let size = (320, 240);
    let (mut eng, mut on_land) = (engine_with(&world, size), engine_with(bare, size));
    let ground = Features::LAND.with(Features::LAKES).with(Features::ICE);
    let mut rng = Rng(0x0e2);
    // How many pixels of each kind are under a river, and under a border.
    let mut under = [[0u32; 2]; 3];
    for n in 0..60 {
        let (place, height) = (courses[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(5.0, 7.5)));
        let view = toward(&mut rng, place, height, size);
        let (without, _) = shoot_land(&mut eng, &view, &world, ground, 0);
        let (with, _) = shoot_land(&mut eng, &view, &world, ground.with(LINES), 0);
        let (covered, _) = draw(&mut on_land, &view, bare, LINES);
        for ((without, with), covered) in without.rgba.iter().zip(&with.rgba).zip(&covered) {
            let (Some([river, border]), Some(shares)) = (covered, shares_in(*without)) else { continue };
            // (Under a border nobody knows how much of a river there is.)
            if *border > 0.01 && *river > 0.01 {
                continue;
            }
            let [water, land, ice] = shares;
            let brightest = without[0].max(without[1]).max(without[2]);
            for rgb in 0..3 {
                let of = |land_albedo: f64| water * ALBEDO[rgb] + land * land_albedo + ice * ICE_ALBEDO[rgb];
                let ground = of(LAND_ALBEDO[rgb] + river * (ALBEDO[rgb] - LAND_ALBEDO[rgb]));
                let albedo = ground + border * (BORDER_COLOR[rgb] - ground);
                let expected = f64::from(without[rgb]) * albedo / of(LAND_ALBEDO[rgb]);
                let off = (f64::from(with[rgb]) - expected).abs() / f64::from(brightest);
                assert!(off < 0.04, "{with:?} on {without:?}, {covered:?}");
            }
            if let Some(kind) = shares.iter().position(|share| *share > 0.99) {
                under[kind][0] += u32::from(*river > 0.5);
                under[kind][1] += u32::from(*border > 0.5);
            }
        }
    }
    assert!(under.iter().flatten().all(|pixels| *pixels > 300), "water, land and ice under rivers and under borders: {under:?}");
}

/// Where no line is the picture is the one without them, to the last bit: the sky, the edge of the
/// globe and all of the ground. (But for the few pixels of which `Found::within` speaks.)
#[test]
fn e2e_lines_change_nothing_but_the_ground_they_cover() {
    let _gpu = gpu_lock();
    let (world, courses) = woven();
    let size = (320, 240);
    let mut eng = engine_with(world, size);
    let mut rng = Rng(0x5ca1);
    // On the ground, and in the sky.
    let (mut same, mut other) = ([0u32; 2], [0u32; 2]);
    for n in 0..40 {
        let (place, height) = (courses[n % 2].somewhere(&mut rng), 10f64.powf(rng.range(3.0, 7.5)));
        let view = toward(&mut rng, place, height, size);
        // Everything that there is in the sky as well.
        let all = Features::ALL.with(Features::SUN).with(Features::LAND);
        let (without, _) = shoot_land(&mut eng, &view, world, all, 0);
        let (with, _) = shoot_land(&mut eng, &view, world, all.with(LINES), 0);
        let covered = courses.each_ref().map(|courses| courses.covered(&view));
        for (i, (without, with)) in without.rgba.iter().zip(&with.rgba).enumerate() {
            let (x, y) = (i % 320, i / 320);
            if covered.iter().all(|covered| covered.around(x, y, 2)[1] == 0.0) {
                let ray = screen_ray(&view, x as f64 + 0.5, y as f64 + 0.5).normalize();
                let is_sky = ray_ellipsoid(view.camera.pos, ray).is_none_or(|(near, _)| near < 0.0);
                if without == with { same[usize::from(is_sky)] += 1 } else { other[usize::from(is_sky)] += 1 }
            }
        }
    }
    assert!(same[0] > 2_000_000 && same[1] > 100_000 && other[0] * 100_000 < same[0] && other[1] == 0, "{same:?} and {other:?}");
}
