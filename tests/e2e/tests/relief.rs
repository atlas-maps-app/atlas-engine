//! Light and shadow on the ground, as a picture has them: as light as the slope there says, as steep as the
//! document says, out of cells that are as large as a pixel, and a factor on the light that there is. (What
//! they cost, and that nothing of them is there without them, is what `relief_life.rs` is about.)
//!
//! Limits come from what Vulkan promises, not from what a driver happens to give: there are 16 steps from
//! texel to texel and from one size of the image to the next, numbers that need no more may have 16 bits, and
//! half floats may be cut.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, ReliefSize, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::cube::{face_of, from_face, to_face, to_unit};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, ecef_to_geodetic, geodetic_to_ecef, ray_ellipsoid};
use atlas_globe::{ALBEDO, GRATICULE_COLOR};
use atlas_math::DVec3;
use atlas_relief::{MOST, tiles};
use e2e::land::{Expected, Kind, Pixels, World, by_an_edge, from, lit, made_up, something_near_but, turned, visible};
use e2e::reference::{pixel_ray, screen_ray};
use e2e::relief::{Hills, Relief, brighter, cell, east_north, light, light_at, picture, picture_with, pixel_wide, steeper};
use e2e::{Rng, Shot, engine, gpu_lock};
use std::f64::consts::FRAC_1_SQRT_2;

const RELIEF: Features = Features::RELIEF;
/// As many levels as ship: cells of 12.5 km.
const LEVELS: u8 = 4;
const CELL: f64 = WGS84_A / 512.0;
/// Without land all is sea, and its floor is drawn half as steep.
const SEA: f64 = 0.5;

/// Where a ray from the viewer meets the ground first, in ECEF.
fn ground(view: &View, ray: DVec3) -> Option<DVec3> {
    let ray = ray.normalize();
    ray_ellipsoid(view.camera.pos, ray).filter(|hit| hit.0 > 0.0).map(|(near, _)| view.camera.pos + ray * near)
}

/// The same picture with relief and without.
fn both(eng: &mut Engine, view: &View) -> [Shot; 2] {
    [RELIEF, Features::NONE].map(|features| picture(eng, view, None, features))
}

/// How far from a slope of these hills to the east or to the north the one may be that is drawn there. The cells that are
/// read are `cell` metres wide at the most, and those that are mixed lie `reach` of them apart, across and up. (At a corner of
/// the cube only three faces meet, and of four cells one is missing.)
fn exact(hills: &Hills, slope: f64, lat: f64, cell: f64, reach: f64, corner: bool) -> f64 {
    let [steepest, changes, bends] = hills.most();
    // So far apart are the places that are mixed, at the most: from corner to corner of a square.
    let way = 2f64.sqrt() * cell * reach;
    // So much can their slopes differ. (To the poles east turns with every step.)
    let turns = (way * lat.tan().abs() / WGS84_A).min(2.0);
    let apart = way * (changes + steepest / WGS84_A) + turns * steepest;
    // The root of each is mixed, and that is off by a quarter of it at the most. And how much is taken of each is right to a
    // 16th, across, up, and from size to size. Of the cell that is missing at a corner it is a quarter at the most. The
    // mean of the other three should be there, says the specification, but a driver may mix them in any other way
    // (https://docs.vulkan.org/spec/latest/chapters/textures.html, "Cube Map Edge Handling").
    let missing = if corner { 0.25 } else { 0.0 };
    let mixed = (0.25 + 3.0 / 16.0 + missing) * apart;
    // Between two places, and within a cell, slopes are not on a straight line. (Mixed along a curve they are off by as much
    // everywhere as they are half way between two cells else.)
    let bent = (2.0 / 8.0 + 2.0 / 24.0) * bends * cell * cell + 2.0 * steepest * (cell / WGS84_A).powi(2);
    // A byte is half a step off, and what is read may have no more digits than a half float.
    let root = ((slope.abs() + apart) / MOST).sqrt();
    let step = 0.5 / 127.0 + root / 1024.0;
    mixed + bent + MOST * step * (2.0 * root + step)
}

/// Every pixel is as light as the ground there is for a light from the upper left, however that rises and wherever on the
/// globe it is: on all faces of the cube, across their edges and corners, and around the poles.
#[test]
fn e2e_the_ground_is_as_light_as_its_slope_says() {
    // From close by, where a pixel is 3 to 6 km wide, and from closer by, where a cell has 8 to 45 pixels.
    for (seed, views, heights) in [(0x6c69, 48, [435e3, 870e3]), (0x6e69, 24, [40e3, 180e3])] {
        let mut rng = Rng(seed);
        as_light_as_its_slope_says(&Hills::new(0x6869), (160, 120), views, 2, |n| {
            // The poles, edges and corners of the cube, and anywhere.
            let under = match n % 6 {
                0 => DVec3::Z * if n % 12 == 0 { 1.0 } else { -1.0 } + rng.direction() * 0.01,
                1..=3 => by_an_edge(&mut rng, n, 0.02),
                _ => rng.direction(),
            };
            let height = rng.range(heights[0], heights[1]);
            (under, height, [rng.range(0.0, 360.0), rng.range(-90.0, -50.0), rng.range(-180.0, 180.0), 45.0])
        });
    }
    // The whole globe. (Pixels are 9 to 60 km wide, so the ground rises and falls in fewer and longer waves.)
    let mut rng = Rng(0x676c);
    as_light_as_its_slope_says(&Hills::in_waves(0x6f62, 2, 17e6), (640, 480), 12, 6, |_| {
        (rng.direction(), rng.range(0.8, 5.0) * WGS84_A, [rng.range(0.0, 360.0), -90.0, rng.range(-180.0, 180.0), 45.0])
    });
}

/// So many views over these hills. Each is from above a direction, so high, and turned like this.
fn as_light_as_its_slope_says(
    hills: &Hills,
    size: Pixels,
    views: usize,
    every: usize,
    mut next: impl FnMut(usize) -> (DVec3, f64, [f64; 4]),
) {
    let _gpu = gpu_lock();
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    Relief::new(LEVELS, |_, at| hills.height(at)).given_to(&mut eng);
    let (mut signal, mut noise) = (0.0, 0.0);
    for n in 0..views {
        let (under, height, look) = next(n);
        let place = ecef_to_geodetic(under * (WGS84_A / under.length()));
        let view = turned(place.lat.to_degrees(), place.lon.to_degrees(), height, look, size);
        let [with, without] = both(&mut eng, &view);
        let mut seen = 0;
        for (x, y) in (0..size.1).step_by(every).flat_map(|y| (0..size.0).step_by(every).map(move |x| (x, y))) {
            let ray = pixel_ray(&view, x, y);
            let Some(at) = ground(&view, ray) else { continue };
            let Some([least, most]) = brighter(&with, &without, x, y) else { continue };
            // How large the cells are that such a pixel reads. (That it does is what another test is about.)
            let wide = pixel_wide(&view, ray, at);
            let unit = to_unit(at);
            let unit = [unit.x, unit.y, unit.z].map(f64::abs);
            let largest = unit.iter().fold(0.0, |most: f64, way| most.max(*way));
            let slant = (-ray.normalize().dot(at.normalize())).max(0.05);
            let long = wide / slant * largest.powf(-1.5) * 1.05;
            let cells = if long < CELL { CELL } else { CELL * 2f64.powf((long / CELL).log2().ceil()) };
            // (At the edge of the globe a pixel is so long that what it reads says little about the place.)
            if cells > 16.0 * CELL {
                continue;
            }
            let (rises, lat) = (hills.rises(at), ecef_to_geodetic(at).lat);
            let times = SEA * steeper(wide, CELL);
            // Four cells side by side are mixed, and more on one side if there are smaller ones among them; or nine, from close by.
            let reach = if long >= CELL { 1.5 } else { [1.0, 2.0][usize::from(long < 0.27 * CELL)] };
            // Whether it is less than a cell to two edges of a face. (From the middle of a face to its edge it is the radius of the Earth.)
            let corner = unit.iter().all(|way| way / largest > 1.0 - cells / WGS84_A);
            let [east, north] = east_north(at).map(|way| {
                let slope = rises.dot(way);
                [way * (slope * times), way * (exact(hills, slope, lat, cells, reach, corner) * times)]
            });
            // The least and the most light of ground that is drawn with slopes which are off by so much.
            let light = light_at(&view, at);
            let expected = light(east[0] + north[0]);
            let mut range = [expected; 2];
            for (i, j) in (-2..=2).flat_map(|i| (-2..=2).map(move |j| (f64::from(i) / 2.0, f64::from(j) / 2.0))) {
                let light = light(east[0] + east[1] * i + north[0] + north[1] * j);
                range = [range[0].min(light), range[1].max(light)];
            }
            // (How far away a place is, the program counts on a ball. That is 0.34% off at the most, and a quarter of it counts.)
            let slack = 0.001 + 0.001 * (expected - 1.0).abs();
            let holds = most >= range[0] - slack && least <= range[1] + slack;
            assert!(holds, "view {n}, pixel {x}, {y}, at {at:?}: {least:.4} to {most:.4} instead of {expected:.4}, {range:.4?}");
            seen += 1;
            // (Around a pole east is another way in every cell, so less is known of its light. What holds there is asked for as
            // well, but whether that says much is another question.)
            if lat.abs() < 85f64.to_radians() {
                (signal, noise) = (signal + (expected - 1.0).abs(), noise + (range[1] - range[0]) / 2.0);
            }
        }
        assert!(seen > 500, "view {n}: only {seen} pixels");
    }
    // Or this would say little.
    assert!(noise < 0.5 * signal, "light differs by {signal:.0}, and is known to {noise:.0}");
}

/// Ground around a place that rises to the north-west, the same on every level or not. Up to 20 km above and
/// below that place it does, and then it is flat.
fn ramp(place: DVec3, slope: impl Fn(u8) -> f64) -> impl Fn(u8, DVec3) -> f64 {
    let to = north_west(place);
    move |level, at| (slope(level) * (at - place).dot(to)).clamp(-20_000.0, 20_000.0)
}

fn north_west(place: DVec3) -> DVec3 {
    let [east, north] = east_north(place);
    (north - east) * FRAC_1_SQRT_2
}

/// How steep ground is that rises to the north-west if its slopes to the west and to the north have such a byte each.
fn steep(byte: f64) -> f64 {
    2f64.sqrt() * MOST * (byte / 127.0).powi(2)
}

/// A small picture from so high above a place on the equator, with north up, in which pixels are as wide as this.
fn down_at(place: Geodetic, height: f64, wide: f64, size: Pixels) -> View {
    let fov = 2.0 * (wide / height * f64::from(size.1) / 2.0).atan();
    from(place.lat.to_degrees(), place.lon.to_degrees(), height, [0.0, -90.0, fov.to_degrees()], size)
}

/// How many times as steep as it is the ground is drawn that the pixel in the middle shows. It rises towards the light, so that
/// it is the darker the steeper it is drawn.
fn drawn(view: &View, [with, without]: &[Shot; 2], slope: f64) -> f64 {
    let (x, y) = (view.width / 2, view.height / 2);
    let at = ground(view, pixel_ray(view, x, y)).expect("the ground");
    let [least, most] = brighter(with, without, x, y).expect("a pixel that shows it");
    let rises = north_west(at) * slope;
    let (mut low, mut high) = (0.0, 1.0 / slope);
    for _ in 0..40 {
        let middle = 0.5 * (low + high);
        *(if light(view, at, rises, middle) > 0.5 * (least + most) { &mut low } else { &mut high }) = middle;
    }
    0.5 * (low + high)
}

/// How steep slopes are drawn depends on how wide a pixel is there and how wide the cells are, as the document says it. There
/// is no step in that: neither from far away to close by, nor where a pixel is just as wide as a cell.
#[test]
fn e2e_slopes_are_drawn_as_steep_as_the_document_says() {
    let _gpu = gpu_lock();
    let size = (16, 16);
    let place = Geodetic::from_degrees(0.0, 21.0, 0.0);
    // For slopes that are drawn as they are, the steepest: only then the light of one can be told from that of another.
    // (Where it is steeper than that, it is over sooner. A pixel far away is wider than that.)
    let grounds = [(100.0, 0.0..2.0), (56.0, 2.0..5.0), (38.0, 5.0..20.0)];
    let mut measured = Vec::new();
    for levels in [LEVELS, 3] {
        let cell = cell(128 << (levels - 1));
        let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
        for (byte, times) in &grounds {
            Relief::new(levels, ramp(geodetic_to_ecef(place), |_| steep(*byte))).given_to(&mut eng);
            let wide = (0..64).map(|n| 0.5 * 1.2f64.powi(n)).chain((-8..=8).map(|n| cell * (1.0 + 0.01 * f64::from(n))));
            for wide in wide.filter(|wide| *wide < 45_000.0 && times.contains(&steeper(*wide, cell))) {
                let view = down_at(place, 100.0 * wide, wide, size);
                let pictures = both(&mut eng, &view);
                let (drawn, expected) = (drawn(&view, &pictures, steep(*byte)) / SEA, steeper(wide, cell));
                // Each of the two pictures is right to a 1024th, and so is what was read out of the image, twice. (From close by it
                // is read four times, and the mean of four numbers of 16 bits is right to another 1024th.)
                let shade = 0.5 * expected * steep(*byte);
                let read = if wide < 0.27 * cell { 4.0 } else { 2.0 };
                let off = expected * (3.0 / 1024.0 / shade + read / 1024.0) + 0.001 * expected;
                assert!(
                    (drawn - expected).abs() < off,
                    "{levels} levels, {wide:.1} m: {drawn:.3} times instead of {expected:.3}, +-{off:.3}"
                );
                measured.push((levels, wide, drawn, off));
            }
        }
    }
    assert!(measured.len() > 110);
    // Ground that leans away from the light by more than 45 degrees gets none, and not less than that. Here it is
    // drawn as if it rose 1.16 m on each.
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    Relief::new(LEVELS, ramp(geodetic_to_ecef(place), |_| steep(127.0))).given_to(&mut eng);
    let view = down_at(place, 100e3, 370.0, size);
    assert!((SEA * steeper(370.0, CELL) * steep(127.0) - 1.16).abs() < 0.01);
    let dark = picture(&mut eng, &view, None, RELIEF);
    assert_eq!(dark.at(size.0 / 2, size.1 / 2)[..3], [0.0; 3], "light where there is none");
    // From one width to one that is a hundredth larger it goes on by half a hundredth, or by a quarter, on both sides of a cell.
    for levels in [LEVELS, 3] {
        let cell = cell(128 << (levels - 1));
        let mut near: Vec<_> = measured.iter().filter(|one| one.0 == levels && (one.1 / cell - 1.0).abs() < 0.085).collect();
        near.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert!(near.len() >= 17 && near[0].1 < cell && near[near.len() - 1].1 > cell);
        for two in near.windows(2) {
            let step = two[1].2 / two[0].2;
            assert!((0.98..1.03).contains(&step), "{levels} levels: from {:.0} to {:.0} m {step:.3} times as steep", two[0].1, two[1].1);
        }
    }
    // The table in the document: seen from so many kilometres with 1,080 pixels for 45 degrees, a pixel is so many
    // metres wide, and slopes are drawn so many times as steep.
    let said = include_str!("../../../docs/parts/relief.md");
    let rows: Vec<Vec<f64>> = said
        .lines()
        .filter(|line| line.split('|').nth(1).is_some_and(|cell| cell.ends_with(" km ")))
        .map(|line| line.split(['|', ' ']).filter_map(|word| word.replace(',', "").parse().ok()).collect())
        .collect();
    assert!(rows.len() >= 6 && rows.iter().all(|row| row.len() == 4), "{rows:?}");
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    for (byte, times) in &grounds {
        Relief::new(LEVELS, ramp(geodetic_to_ecef(place), |_| steep(*byte))).given_to(&mut eng);
        for row in &rows {
            let [height, wide, many] = row[..3] else { panic!("{row:?}") };
            let right = height * 1e3 * 2.0 * 22.5f64.to_radians().tan() / 1080.0;
            assert!((wide - right).abs() < 0.03 * right, "{row:?}: a pixel is {right:.1} m wide");
            if times.contains(&steeper(right, CELL)) {
                let view = down_at(place, height * 1e3, right, size);
                let pictures = both(&mut eng, &view);
                let drawn = drawn(&view, &pictures, steep(*byte)) / SEA;
                assert!((drawn - many).abs() < 0.05 + 0.03 * many, "from {height} km: {drawn:.2} times as steep, the document says {many}");
            }
        }
    }
}

/// Ground that goes up and down from cell to cell of the finest level, in waves that are three to four of them long. None of it is
/// steeper than the steepest slope that there can be.
fn rough(levels: u8) -> Relief {
    let waves = Hills::in_waves(0x726f, 3, 2.8 * cell(128 << (levels - 1)));
    let steepest = waves.most()[0];
    Relief::new(levels, |_, at| waves.height(at) * (MOST / steepest))
}

/// A view from above, somewhere on a face of the cube or where faces meet, in which a cell is so many pixels wide. (To the edges and
/// corners cells are smaller, in one direction more than in the other: there it is the middle of the two.)
fn above(rng: &mut Rng, n: usize, by_an_edge_of_the_cube: bool, cell: f64) -> impl Fn(f64, Pixels) -> View {
    let to = |unit: DVec3| unit.x.abs().max(unit.y.abs()).max(unit.z.abs());
    let unit = if by_an_edge_of_the_cube {
        to_unit(by_an_edge(rng, n, 0.5 * cell / WGS84_A)).normalize()
    } else {
        (0..).map(|_| rng.direction()).find(|unit| to(*unit) > 0.8).unwrap()
    };
    let place = ecef_to_geodetic(unit * WGS84_A);
    let wide = cell * to(unit).powf(1.5);
    move |pixels, size| down_at(place, 500.0 * wide / pixels, wide / pixels, size)
}

/// How far light is, at the most, from the mean of what it is so many pixels to both sides, across and down.
fn bend(light: &[f64], size: Pixels, over: usize) -> f64 {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let off = |at: usize, step: usize| (0.5 * (light[at - step] + light[at + step]) - light[at]).abs();
    let across = (0..height).flat_map(|y| (over..width - over).map(move |x| (y * width + x, over)));
    let down = (over..height - over).flat_map(|y| (0..width).map(move |x| (y * width + x, over * width)));
    across.chain(down).fold(0.0, |most, (at, step)| off(at, step).max(most))
}

/// From close by a cell is many pixels wide. Light goes over cells along a curve there, which bends a little everywhere and
/// nowhere at once. (Along straight lines from the middle of one cell to that of the next there is a bend at every one,
/// and all of them together are seen as a lattice.) Where faces of the cube meet nothing jumps.
///
/// This is the one test here that asks for more than Vulkan promises, 16 steps from texel to texel. With so few nothing is
/// smooth from close by, whatever a program does. Nearly all GPUs have 256 (docs/parts/relief.md). And it asks for the mean of
/// three cells where the fourth is missing, at a corner of the cube, which Vulkan only recommends.
#[test]
fn e2e_light_has_no_bends_where_cells_meet() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    let mut rng = Rng(0x6265);
    for levels in [LEVELS, 3] {
        rough(levels).given_to(&mut eng);
        for by_an_edge in [false, true] {
            // How far light is from a straight line over so many pixels. A cell has 40.
            let pixels = [if by_an_edge { 1 } else { 3 }, 40];
            let mut most = [0.0f64; 2];
            for n in 0..12 {
                let view = above(&mut rng, n, by_an_edge, cell(128 << (levels - 1)))(40.0, size);
                let [with, without] = both(&mut eng, &view);
                let every = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y)));
                let light: Vec<f64> = every
                    .map(|(x, y)| brighter(&with, &without, x, y).expect("a place that has light"))
                    .map(|[least, most]| 0.5 * (least + most))
                    .collect();
                most = [0, 1].map(|i| most[i].max(bend(&light, size, pixels[i])));
            }
            // Over the width of a cell it is far from one, or this would say nothing.
            assert!(most[1] > 0.1, "{levels} levels: {most:.4?}");
            // On a face: what bends as much everywhere is off by (3/40)² of that over 3 pixels, a 178th, or by some times that where
            // it bends more than elsewhere. Two straight lines are off by 3/40 where they meet, a 13th. The limit is between.
            // By an edge: nine cells are four again at the edge itself, and may bend there, by a 40th of that over one pixel.
            // What jumps is off by half of the jump, however few pixels that is.
            let least = if by_an_edge { 12.0 } else { 24.0 };
            assert!(most[0] < most[1] / least, "{levels} levels, by an edge: {by_an_edge}: off by {most:.4?} over {pixels:?} pixels");
        }
    }
}

/// From afar a GPU mixes the cells as it does everywhere, and from close by it is a curve. Nobody sees where the one becomes the
/// other: as one comes closer, light changes little by little.
#[test]
fn e2e_the_curve_sets_in_little_by_little() {
    let _gpu = gpu_lock();
    let size = (16, 16);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    rough(LEVELS).given_to(&mut eng);
    let mut rng = Rng(0x6c74);
    let mut widest = 0.0f64;
    for n in 0..12 {
        let view = above(&mut rng, n, false, CELL);
        // From three pixels for a cell to ten, a fiftieth more with every step.
        let light: Vec<f64> = (0..61)
            .map(|step| view(3.0 * 1.02f64.powi(step), size))
            .map(|view| brighter_in_the_middle(&both(&mut eng, &view), size))
            .collect();
        let range = light.iter().fold([f64::MAX, f64::MIN], |[least, most], light| [least.min(*light), most.max(*light)]);
        let all = range[1] - range[0];
        for (step, two) in light.windows(2).enumerate() {
            // (The curve takes 35 steps to set in. And slopes are drawn less steep with each, by a two-hundredth.)
            let change = (two[1] - two[0]).abs();
            assert!(
                change < all / 6.0 + 0.003,
                "place {n}, step {step}: light changes by {change:.4} at once, and by {all:.4} on the whole way"
            );
        }
        widest = widest.max(all);
    }
    assert!(widest > 0.1, "light hardly changes: {widest:.4}");
}

/// What is drawn is where it is, however cells are mixed: in straight lines, or along a curve from close by. On every face of the
/// cube there is a table mountain here, four cells wide, and its cliffs have just one cell from top to bottom. So what is lighter or
/// darker for a cliff has its middle where that cell has it.
#[test]
fn e2e_a_cliff_is_drawn_where_it_is() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut rng = Rng(0x636c);
    // In cells from the middle of its face.
    let middles: [[f64; 2]; 6] = std::array::from_fn(|_| [0, 1].map(|_| rng.range(-300.0, 300.0).round()));
    let from_middle = |face: u8, at: DVec3| {
        let (q, middle) = (to_face(face, to_unit(at)), middles[usize::from(face)]);
        [512.0 * q.x / q.z - middle[0], 512.0 * q.y / q.z - middle[1]]
    };
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    let on_top = |at: DVec3| from_middle(face_of(to_unit(at)), at).iter().all(|cells| cells.abs() < 2.5);
    Relief::new(LEVELS, |_, at| if on_top(at) { 2_000.0 } else { 0.0 }).given_to(&mut eng);
    let mut seen = [0; 2];
    for (face, middle) in (0..6).zip(middles) {
        let unit = from_face(face, DVec3::new(middle[0] / 512.0, middle[1] / 512.0, 1.0)).normalize();
        let place = ecef_to_geodetic(unit.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
        // So many pixels for a cell. (They are smaller there than in the middle of a face.)
        for (n, pixels) in [3.0, 10.0].into_iter().enumerate() {
            let wide = CELL * unit.x.abs().max(unit.y.abs()).max(unit.z.abs()).powf(1.5) / pixels;
            let fov = 2.0 * (f64::from(size.1) / 2.0 / 500.0).atan();
            let look = [rng.range(0.0, 360.0), -90.0, fov.to_degrees()];
            let view = from(place.lat.to_degrees(), place.lon.to_degrees(), 500.0 * wide, look, size);
            let [with, without] = both(&mut eng, &view);
            // Of what lies up to two cells to both sides of a cliff's middle: how much light changes there, and where. (What is at the
            // ends of a cliff counts less and less, so that it does not matter which pixels are still in.)
            let mut cliffs = [[[0.0f64; 2]; 2]; 2];
            for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
                let cells = from_middle(face, ground(&view, pixel_ray(&view, x, y)).expect("the ground"));
                let [least, most] = brighter(&with, &without, x, y).expect("a place that has light");
                let changes = (0.5 * (least + most) - 1.0).abs();
                for (axis, side) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let (off, along) = (cells[axis] - [-2.5, 2.5][side], cells[1 - axis].abs());
                    if off.abs() < 2.0 && along < 1.0 && changes > 0.01 {
                        let counts = changes * (1.0 - along);
                        cliffs[axis][side][0] += counts;
                        cliffs[axis][side][1] += counts * off;
                    }
                }
            }
            for (axis, side) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let [changes, off] = cliffs[axis][side];
                // (Light may go along a cliff. Then there is nothing to be seen of it.)
                if changes > 0.1 * pixels * pixels {
                    let off = off / changes;
                    // How much is taken of each cell is right to a 16th.
                    assert!(off.abs() < 0.1, "face {face}, {pixels} pixels for a cell, axis {axis}, side {side}: {off:.3} cells beside it");
                    seen[n] += 1;
                }
            }
        }
    }
    assert!(seen.iter().all(|seen| *seen >= 16), "cliffs seen: {seen:?}");
}

/// Light comes from the upper left of the picture, however one looks. Here the ground rises across the way that it comes, or along it,
/// or in between. (Where it rises to the light it hardly matters whether that is a few degrees beside, but across it does.)
#[test]
fn e2e_light_comes_from_the_upper_left() {
    let _gpu = gpu_lock();
    let (size, wide) = ((16, 16), 370.0);
    let fov = 2.0 * (f64::from(size.1) / 2.0 / 100.0).atan();
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    let mut rng = Rng(0x7570);
    for [lat, lon] in [[0.0, 21.0], [50.0, -100.0], [-35.0, 140.0]] {
        let place = geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0));
        Relief::new(LEVELS, ramp(place, |_| steep(80.0))).given_to(&mut eng);
        for n in 0..16 {
            // From up to 30 degrees beside the plumb line, with the head on any side.
            let to_viewer = (place.normalize() + rng.direction() * 0.5).normalize();
            let camera = Camera::look_at(place + to_viewer * (100.0 * wide), place, rng.direction(), fov);
            let view = lit(camera, size);
            let [with, without] = both(&mut eng, &view);
            let (x, y) = (size.0 / 2, size.1 / 2);
            let ray = pixel_ray(&view, x, y);
            let at = ground(&view, ray).expect("the ground");
            let [least, most] = brighter(&with, &without, x, y).expect("a place that has light");
            let steeper = SEA * steeper(pixel_wide(&view, ray, at), CELL);
            // Its slopes to the west and to the north are one step of a byte off at the most.
            let expected = light(&view, at, north_west(at) * steep(80.0), steeper);
            let off = 0.002 + 0.01 * expected;
            let holds = most >= expected - off && least <= expected + off;
            assert!(holds, "{lat}, {lon}, view {n}: {least:.4} to {most:.4} instead of {expected:.4}");
        }
    }
}

/// How bright the pixel in the middle is.
fn brighter_in_the_middle([with, without]: &[Shot; 2], size: Pixels) -> f64 {
    let [least, most] = brighter(with, without, size.0 / 2, size.1 / 2).expect("a place that has light");
    0.5 * (least + most)
}

/// How long and how short a pixel is on a face of the cube, in cells of the finest level, by the rays through the middle
/// of its sides. And how much smaller cells are there than in the middle of a face, in one direction; in the
/// other it is the square of that.
fn footprint(view: &View, x: u32, y: u32) -> Option<([f64; 2], f64)> {
    let middle = to_unit(ground(view, pixel_ray(view, x, y))?);
    let on_face = |[dx, dy]: [f64; 2]| {
        let q = to_face(face_of(middle), to_unit(ground(view, screen_ray(view, f64::from(x) + dx, f64::from(y) + dy))?));
        Some([q.x / q.z, q.y / q.z].map(|at| 512.0 * at))
    };
    let [left, right, above, below] = [[0.0, 0.5], [1.0, 0.5], [0.5, 0.0], [0.5, 1.0]].map(on_face);
    let across = [0, 1].map(|axis| right.unwrap()[axis] - left.unwrap()[axis]);
    let down = [0, 1].map(|axis| below.unwrap()[axis] - above.unwrap()[axis]);
    // The half axes of the ellipse that a circle in the picture becomes.
    let dot = |a: [f64; 2], b: [f64; 2]| a[0] * b[0] + a[1] * b[1];
    let (half, apart) = ((dot(across, across) + dot(down, down)) / 2.0, (dot(across, across) - dot(down, down)) / 2.0);
    let more = apart.hypot(dot(across, down));
    let smaller = middle.x.abs().max(middle.y.abs()).max(middle.z.abs()) / middle.length();
    Some(([(half + more).sqrt(), (half - more).max(0.0).sqrt()], smaller))
}

/// How exact it is which size a pixel reads ([`size_read`]), where cells are so much smaller than in the middle of a face. They are
/// smaller in one direction than in the other, and the program takes the middle of the two; then there are 16 steps from size to
/// size; and slopes are known to about a step of a byte, of which 12 are from one size to the next.
fn exact_size(smaller: f64) -> f64 {
    0.5 * (1.0 / smaller).log2() + 1.0 / 16.0 + EXACT_SLOPE
}

/// The last of these is all that is left where a pixel reads one size and no other.
const EXACT_SLOPE: f64 = 1.1 / 12.0;

/// A pixel shows cells that are as large as it is long on the ground. So nothing is left out, and nothing flickers when the
/// picture moves; and no detail is missing that there is room for. Here the ground is steeper on every finer
/// level, so that the light says which of them a pixel has read.
#[test]
fn e2e_a_pixel_reads_cells_of_its_own_size() {
    let _gpu = gpu_lock();
    let size = (24, 24);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    let mut levels_seen = [0; 4];
    // The middle of a face, of an edge of the cube, a corner of it, and somewhere else.
    for [lat, lon] in [[0.0, 0.0], [0.0, 45.0], [35.36, 45.0], [-20.0, 160.0]] {
        let there = Geodetic::from_degrees(lat, lon, 0.0);
        let place = geodetic_to_ecef(there);
        Relief::new(LEVELS, ramp(place, |level| steep(12.0 * f64::from(level + 1)))).given_to(&mut eng);
        let up = place.normalize();
        for (n, elevation) in [90.0f64, 90.0, 60.0, 35.0, 20.0, 11.0].into_iter().enumerate() {
            for step in 0..12 {
                // So wide is a pixel, and so long if one looks from the side.
                let long = 5_000.0 * 1.35f64.powi(step);
                let (sin, cos) = elevation.to_radians().sin_cos();
                let distance = if n == 0 { 40.0 } else { 300.0 } * long * sin;
                let to_viewer = up * sin - east_north(place)[1] * cos;
                let fov = 2.0 * (long * sin / distance * f64::from(size.1) / 2.0).atan();
                let camera = Camera::look_at(place + to_viewer * distance, place, east_north(place)[1], fov);
                let view = lit(camera, size);
                let [with, without] = both(&mut eng, &view);
                for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
                    let near = ground(&view, pixel_ray(&view, x, y)).is_some_and(|at| (at - place).length() < 150e3);
                    if !near {
                        continue;
                    }
                    let Some(read) = size_read(&view, [&with, &without], x, y) else { continue };
                    let ([longest, _], smaller) = footprint(&view, x, y).expect("the ground");
                    let expected = longest.log2().clamp(0.0, 3.0);
                    let off = exact_size(smaller);
                    let holds = read[1] >= expected - off && read[0] <= expected + off;
                    assert!(
                        holds,
                        "{lat}, {lon}, from {elevation} degrees, pixel {x}, {y}, {longest:.2} cells long: \
                         size {:.2} to {:.2} instead of {expected:.2}, +-{off:.2}",
                        read[0], read[1]
                    );
                    levels_seen[(0.5 * (read[0] + read[1])).round().clamp(0.0, 3.0) as usize] += 1;
                }
            }
        }
    }
    assert!(levels_seen.iter().all(|seen| *seen > 300), "{levels_seen:?}");
}

/// Relief is how much more or less light a place gets than if it were flat. So whatever the sun does, it is the same, and at
/// night there is none; and lines that are drawn over the ground are not light or dark themselves.
#[test]
fn e2e_relief_does_not_change_with_the_hour() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let hills = Hills::new(0x686f);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    Relief::new(3, |_, at| hills.height(at)).given_to(&mut eng);
    let mut rng = Rng(0x7572);
    for n in 0..8 {
        let view = turned(rng.range(-60.0, 60.0), rng.range(-180.0, 180.0), 3e6, [rng.range(0.0, 360.0), -80.0, 0.0, 45.0], size);
        let noon = both(&mut eng, &view);
        let (mut lit, mut dark) = (0, 0);
        for n in 0..3 {
            // Some time of the day, and twice when it begins or ends there.
            let (up, any) = (view.camera.pos.normalize(), rng.direction());
            let level = (any - up * any.dot(up)).normalize();
            let sun = (level + up * if n == 0 { rng.range(0.5, 2.0) } else { rng.range(-0.1, 0.1) }).normalize();
            let other = both(&mut eng, &View { sun_dir: sun, ..view });
            for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
                if other[1].at(x, y)[..3] == [0.0; 3] {
                    assert_eq!(other[0].at(x, y)[..3], [0.0; 3], "view {n}, pixel {x}, {y}: light at night, or in the sky");
                    dark += 1;
                }
                let ratios = [&noon, &other].map(|[with, without]| brighter(with, without, x, y));
                let [Some([least, most]), Some([other_least, other_most])] = ratios else { continue };
                assert!(least <= other_most && other_least <= most, "view {n}, pixel {x}, {y}: {ratios:?}");
                lit += 1;
            }
        }
        assert!(lit > 5_000 && dark > 500, "view {n}: {lit} pixels by day, {dark} at night");

        // Under a line there is less of it, as much as there is less of the ground.
        let lined = [RELIEF, Features::NONE].map(|features| picture(&mut eng, &view, None, features.with(Features::GRATICULE)));
        let mut lines = 0;
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            let red = |shot: &Shot| f64::from(shot.at(x, y)[0]);
            let ground = red(&noon[1]);
            // How much of the pixel is the line's: it is as many times as red as the sea.
            let line = (red(&lined[1]) / ground - 1.0) / (GRATICULE_COLOR[0] / ALBEDO[0] - 1.0);
            if ground > 0.002 && line > 0.3 {
                let [more, more_with_it] = [&noon, &lined].map(|[with, without]| red(with) - red(without));
                let off = red(&lined[1]) * 3.0 / 1024.0;
                assert!(
                    (more_with_it - (1.0 - line) * more).abs() < off,
                    "view {n}, pixel {x}, {y}: {more_with_it} of {more}, line {line}"
                );
                lines += 1;
            }
        }
        assert!(lines > 300, "view {n}: {lines} pixels with lines");
    }
}

/// The Moon gives light, too, half a million times less than the sun. On the ground light and shadow are the same part of it.
#[test]
fn e2e_relief_is_the_same_by_the_light_of_the_moon() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let hills = Hills::new(0x6d6f);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    Relief::new(3, |_, at| hills.height(at)).given_to(&mut eng);
    let mut rng = Rng(0x6f6e);
    for n in 0..6 {
        let view = turned(rng.range(-60.0, 60.0), rng.range(-180.0, 180.0), 3e6, [rng.range(0.0, 360.0), -80.0, 0.0, 45.0], size);
        let noon = both(&mut eng, &view);
        // At midnight, for eyes that are used to it, and with the Moon anywhere that is not close to the horizon.
        let (up, any) = (view.camera.pos.normalize(), rng.direction());
        let level = (any - up * any.dot(up)).normalize();
        let moon = Some((level + up * rng.range(1.0, 3.0)).normalize() * 384_400e3);
        let night = View { sun_dir: up * -1.0, exposure: 3e5, ..view };
        let [by_the_moon, without_it] = [(moon, Features::MOON), (None, Features::NONE)]
            .map(|(moon, more)| [RELIEF, Features::NONE].map(|features| picture_with(&mut eng, &night, None, moon, features.with(more))));
        let mut lit = 0;
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            assert_eq!(without_it[0].at(x, y)[..3], [0.0; 3], "view {n}, pixel {x}, {y}: light at night without a Moon");
            let ratios = [&noon, &by_the_moon].map(|[with, without]| brighter(with, without, x, y));
            let [Some([least, most]), Some([its_least, its_most])] = ratios else { continue };
            assert!(least <= its_most && its_least <= most, "view {n}, pixel {x}, {y}: {ratios:?}");
            lit += usize::from(!(0.98..1.02).contains(&least));
        }
        // (Where it is as light as on flat ground this would say nothing.)
        assert!(lit > 5_000, "view {n}: light or shadow on {lit} pixels");
    }
}

/// Which size of the image the pixel in the middle has read, over ground as in [`by_level`]: the least and the most that
/// its light allows. 0 is the finest, and every one after it is twice as coarse.
fn size_read(view: &View, [with, without]: [&Shot; 2], x: u32, y: u32) -> Option<[f64; 2]> {
    let ray = pixel_ray(view, x, y);
    let at = ground(view, ray)?;
    let [least, most] = brighter(with, without, x, y)?;
    let steeper = SEA * steeper(pixel_wide(view, ray, at), CELL);
    // The byte that a slope has with which there is so much light.
    let byte = |shade: f64| {
        let (mut low, mut high) = (0.0, 70.0);
        for _ in 0..30 {
            let middle = 0.5 * (low + high);
            let darker = light(view, at, north_west(at) * steep(middle), steeper) < shade;
            *(if darker { &mut high } else { &mut low }) = middle;
        }
        0.5 * (low + high)
    };
    Some([least, most].map(|light| (48.0 - byte(light)) / 12.0))
}

/// Ground around a place that is steeper on every finer level, so that the light says which of them is read.
fn by_level(place: DVec3) -> Relief {
    Relief::new(LEVELS, ramp(place, |level| steep(12.0 * f64::from(level + 1))))
}

/// The image is filled from the coarse levels on, some tiles with each frame, and a picture shows the finest level of
/// which all is there: it gets finer level after level, and nothing changes in between. As long as not even
/// the first one is there, there is no relief.
#[test]
fn e2e_relief_gets_finer_level_after_level() {
    let _gpu = gpu_lock();
    let size = (24, 24);
    let place = Geodetic::from_degrees(-20.0, 160.0, 0.0);
    let relief = by_level(geodetic_to_ecef(place));
    // Pixels that would read the finest level, along a curve and as it is, and one that reads the third of them and the fourth,
    // whatever else is there.
    let views = [1e3, 3e3, 45e3].map(|wide| down_at(place, 40.0 * wide, wide, size));
    let middle = (size.0 / 2, size.1 / 2);
    let plain = {
        let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
        views.map(|view| picture(&mut eng, &view, None, Features::NONE))
    };
    let mut alone = [0; 3];
    for at_once in [600, 400, 100, 7, 1] {
        let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
        eng.set_relief(Some(ReliefSize { levels: LEVELS, at_once })).unwrap();
        let (mut given, mut before) = (0, None);
        while given < tiles(LEVELS) {
            let more = relief.feed(&mut eng);
            assert_eq!(more, at_once.min(tiles(LEVELS) - given), "{given} tiles are there");
            given += more;
            let levels = (0..=LEVELS).rev().find(|levels| tiles(*levels) <= given).unwrap();
            assert_eq!(eng.relief(), if levels > 0 { 1024 } else { 0 }, "{given} tiles are there");
            let pictures = views.map(|view| picture(&mut eng, &view, None, RELIEF));
            for (n, view) in views.iter().enumerate() {
                if levels == 0 {
                    assert!(pictures[n].rgba == plain[n].rgba, "relief out of {given} tiles");
                    continue;
                }
                let read = size_read(view, [&pictures[n], &plain[n]], middle.0, middle.1).expect("the ground");
                let ([longest, _], smaller) = footprint(view, middle.0, middle.1).expect("the ground");
                let finest = f64::from(LEVELS - levels);
                let expected = longest.log2().max(finest);
                let off = exact_size(smaller);
                assert!(read[1] >= expected - off && read[0] <= expected + off, "{given} tiles: size {read:.2?} instead of {expected:.2}");
                // A pixel that is less than half as long as the finest cells reads those alone, however exactly a driver reckons
                // sizes. If one of the four reads that make the curve were out of the next size, that would be 0.25 more.
                if longest.log2() < finest - 1.0 {
                    let holds = read[1] >= finest - EXACT_SLOPE && read[0] <= finest + EXACT_SLOPE;
                    assert!(holds, "{given} tiles, view {n}: size {read:.3?} instead of {finest} alone");
                    alone[n] += 1;
                }
            }
            if let Some((_, last)) = before.take().filter(|(before, _): &(u8, [Shot; 3])| *before == levels) {
                assert!((0..3).all(|n| last[n].rgba == pictures[n].rgba), "tile {given} shows before its level is there");
            }
            before = Some((levels, pictures));
        }
        assert_eq!(eng.wanted_slopes(), None);
    }
    assert!(alone[..2].iter().all(|seen| *seen > 500), "pictures that read one size alone: {alone:?}");
}

/// On the floor of the sea slopes are steeper than on land, and they are drawn half as steep: where a map is blue it is
/// quiet. A lake counts as the sea, and ice as land.
#[test]
fn e2e_the_floor_of_the_sea_is_drawn_half_as_steep() {
    let _gpu = gpu_lock();
    let size = (128, 96);
    let (world, maps) = made_up();
    let layers = |at: DVec3| [0, 1, 2].map(|layer| maps[layer].shows(at));
    let features = [Features::LAKES, Features::ICE].into_iter().fold(Features::LAND, Features::with);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    eng.set_land(Some(&world.corners)).unwrap();
    let mut rng = Rng(0x666c);
    // A place in the middle of some of everything, or of the sea alone.
    let mut somewhere = |mixed: bool| loop {
        let unit = rng.direction();
        let place = ecef_to_geodetic(unit * (WGS84_A / unit.length()));
        let middle = geodetic_to_ecef(Geodetic { height: 0.0, ..place });
        let [east, north] = east_north(middle);
        let around =
            (0..81).map(|n| middle + (east * f64::from(n % 9 - 4) + north * f64::from(n / 9 - 4)) * if mixed { 30e3 } else { 300e3 });
        let kinds = around.fold([0.0; 3], |sum, at| {
            let here = visible(layers(at));
            [0, 1, 2].map(|kind| sum[kind] + here[kind])
        });
        if place.lat.abs() < 1.0 && if mixed { kinds.iter().all(|kind| *kind > 12.0) } else { kinds[0] == 81.0 } {
            break middle;
        }
    };
    let mut seen = [0; 4];
    for _ in 0..4 {
        let place = somewhere(true);
        Relief::new(LEVELS, ramp(place, |_| steep(38.0))).given_to(&mut eng);
        let view = down_at(ecef_to_geodetic(place), 600e3, 3e3, size);
        let expected = Expected::of_all(&view, layers);
        let [with, without] = [features.with(RELIEF), features].map(|features| picture(&mut eng, &view, Some(&world.land), features));
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            let ray = pixel_ray(&view, x, y);
            let at = ground(&view, ray).expect("the ground");
            let Some([least, most]) = brighter(&with, &without, x, y).filter(|_| (at - place).length() < 150e3) else { continue };
            let steeper = steeper(pixel_wide(&view, ray, at), CELL);
            // (Bytes may be one more or less than 38 beside the place, for there it is another way to the east.)
            let range = |part: f64| [39.0, 37.0].map(|byte| light(&view, at, north_west(at) * steep(byte), part * steeper));
            let [land, sea] = [range(1.0), range(SEA)];
            assert!(land[1] < sea[0] - 0.05, "it rises to the light, and is the darker the steeper it is drawn");
            let pixel = [x as i32, y as i32];
            let kind = expected.only(pixel, 1);
            let right = match kind {
                Some(Kind::Water) => sea,
                Some(_) => land,
                None => [land[0], sea[1]],
            };
            let holds = most >= right[0] - 0.001 && least <= right[1] + 0.001;
            // (Something may be there that is so narrow that no ray has met it.)
            let holds = holds || kind.is_some_and(|kind| something_near_but(kind, &view, pixel, layers));
            assert!(holds, "{kind:?} at {place:?}, pixel {x}, {y}: {least:.3} to {most:.3} instead of {right:.3?}");
            seen[kind.map_or(3, |kind| kind as usize)] += 1;
        }
    }
    assert!(seen.iter().all(|seen| *seen > 1000), "water, land, ice, and some of each: {seen:?}");

    // Where there is only the sea the frame has no land in it, and the program is one that knows of none. It looks the same.
    let place = somewhere(false);
    Relief::new(LEVELS, ramp(place, |_| steep(38.0))).given_to(&mut eng);
    let view = down_at(ecef_to_geodetic(place), 600e3, 3e3, size);
    let sea = picture(&mut eng, &view, Some(&world.land), features.with(RELIEF));
    assert_eq!(sea.stats.draw_calls, 1, "there is land in the picture");
    let [with, without] = both(&mut eng, &view);
    assert!(sea.rgba == with.rgba, "another sea without land");
    let drawn = drawn(&view, &[with, without], steep(38.0));
    assert!((drawn / (SEA * steeper(3e3, CELL)) - 1.0).abs() < 0.06, "drawn {drawn:.2} times as steep");
}

/// Flat ground looks as it ever did, in every kind of picture and with all else in it: no number of it is more than one step
/// beside what it was. (The program takes one by a root of 1, and a GPU may be off by a hair there.)
#[test]
fn e2e_flat_ground_looks_as_ever() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let world = World::with_lines();
    let all = [Features::LAND, Features::LAKES, Features::ICE, Features::RIVERS, Features::BORDERS, Features::SUN];
    let all = all.into_iter().fold(Features::ALL, Features::with);
    let flat = Relief::new(2, |_, _| 0.0);
    for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::Hdr10Pq] {
        let mut eng = engine(size.0, size.1, output);
        eng.set_land(Some(&world.corners)).unwrap();
        flat.given_to(&mut eng);
        for (n, features) in [all, Features::NONE, Features::LAND.with(Features::ICE)].into_iter().enumerate() {
            let view = from(46.0, 8.0, 400e3 * f64::from(n as u32 + 1), [20.0, -60.0, 50.0], size);
            let [with, without] = [features.with(RELIEF), features].map(|features| {
                let mut frame = Frame::new();
                let scene = Scene { land: Some(&world.land), relief: eng.relief(), ..Scene::default() };
                build_frame_with(&mut frame, &view, &scene, &Settings { features, tier: 1, output }).unwrap();
                eng.render(&frame).unwrap();
                numbers(&eng)
            });
            let apart = with.iter().zip(&without).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(apart <= 1, "{output:?}, {features:?}: {apart} steps apart");
        }
    }
}

/// The numbers of a picture, as it stores them.
fn numbers(eng: &Engine) -> Vec<u32> {
    let bytes = eng.pixels();
    match eng.output() {
        OutputMode::LinearHdr => bytes.chunks_exact(2).map(|b| u32::from(u16::from_le_bytes([b[0], b[1]]))).collect(),
        OutputMode::SdrSrgb => bytes.iter().map(|b| u32::from(*b)).collect(),
        OutputMode::Hdr10Pq | OutputMode::SdrSrgb10 => {
            let pixels = bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            pixels.flat_map(|p| [p & 1023, p >> 10 & 1023, p >> 20 & 1023]).collect()
        }
    }
}
