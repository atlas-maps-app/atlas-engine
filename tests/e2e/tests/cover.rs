//! What covers the ground, as it is seen: every pixel has the colour of what is there. What that is the tests make up themselves, so
//! they know it without tiles and cells. A picture with cover is held against the same one without: all else in it is the same, so
//! what it is brighter by is the colour and nothing else. (What it costs, and that it comes through whatever happens to an engine, is
//! what `cover_life.rs` is about.)
#![forbid(unsafe_code)]

use atlas_cover::What;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::cover::{BARE, BUILT, CROPS, Cells, GRASS, ICE, TREES, WATER};
use atlas_geo::cube::{face_of, to_unit};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_globe::ICE_ALBEDO;
use atlas_math::DVec3;
use e2e::cover::{Covering, Ground, Spot, brighter_by, cell_at, cells_of, patches, spot};
use e2e::land::{Pixels, World, anywhere, by_an_edge, from, lit, shares_in};
use e2e::{Rng, Shot, engine, gpu_lock, light_of};

const COVER: Features = Features::LAND.with(Features::COVER);

/// An engine for ground all over the Earth, that knows what covers it.
fn engine_for<G: Ground>(size: Pixels, places: u32, levels: u8, ground: G) -> (Engine, Covering<G>, World) {
    let world = World::without_sea(2);
    let mut engine = engine(size.0, size.1, OutputMode::LinearHdr);
    let covering = Covering::new(&mut engine, places, levels, ground);
    engine.set_land(Some(&world.corners)).unwrap();
    (engine, covering, world)
}

/// As an application draws it.
fn shoot(engine: &mut Engine, view: &View, world: &World, features: Features) -> Shot {
    let mut frame = Frame::new();
    let scene = Scene { land: Some(&world.land), cover: engine.cover(), ..Scene::default() };
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output: OutputMode::LinearHdr }).expect("a frame");
    assert_eq!(frame.cover, features.contains(COVER));
    let stats = engine.render(&frame).expect("a picture");
    let (width, height) = engine.size();
    let rgba = engine.pixels().chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| light_of([p[i], p[i + 1]]))).collect();
    Shot { width, height, rgba, stats }
}

/// How much brighter each colour of a pixel is with cover. `None` where it is too dark to say.
fn brighter(with: &Shot, without: &Shot, x: u32, y: u32) -> Option<[f64; 3]> {
    let (with, without) = (with.at(x, y), without.at(x, y));
    without[..3].iter().all(|c| *c > 0.0005).then(|| [0, 1, 2].map(|c| f64::from(with[c]) / f64::from(without[c])))
}

/// By how much two of them differ at the most, as a part of the second.
fn apart(seen: [f64; 3], right: [f64; 3]) -> f64 {
    seen.iter().zip(right).map(|(seen, right)| (seen / right - 1.0).abs()).fold(0.0, f64::max)
}

/// The classes at places all around a spot, up to so far from it, in so many rings.
fn around(ground: &impl Ground, spot: Spot, far: f64, rings: i32) -> Vec<u8> {
    let across = spot.at.cross(if spot.at.z.abs() < 0.7 { DVec3::Z } else { DVec3::X }).normalize();
    let up = spot.at.cross(across).normalize();
    let mut classes = vec![ground(spot.at.normalize())];
    for ring in 1..=rings {
        for step in 0..6 * ring {
            let (sin, cos) = (f64::from(step) / f64::from(6 * ring) * std::f64::consts::TAU).sin_cos();
            classes.push(ground((spot.at + (across * cos + up * sin) * (far * f64::from(ring) / f64::from(rings))).normalize()));
        }
    }
    classes.sort_unstable();
    classes.dedup();
    classes
}

/// The ground has the colour of the class that is there, wherever one looks, from however high: exactly that where nothing else is
/// near, and something between those that are near everywhere else.
#[test]
fn e2e_the_ground_has_the_colour_of_what_covers_it() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let classes = [TREES, GRASS, CROPS, BUILT];
    let (mut clear, mut mixed, mut right, mut closer, mut rng) = (0u32, 0u32, 0u32, 0u32, Rng(0x636f_7665));
    for n in 0..32 {
        // From 3 km to 10,000 km up. (Every fourth over an edge of the cube or a corner.)
        let mut view = anywhere(&mut rng, n, size);
        let height = 10f64.powf(rng.range(3.5, 7.0));
        view.camera.pos = view.camera.pos.normalize() * (WGS84_A + height);
        // Where it looks a patch is about 20 pixels wide. The finest level may be coarser than what a picture asks for.
        let Some(middle) = spot(&view, [80.0, 80.0]) else { continue };
        let long = middle.pixel.iter().map(|way| way.length()).fold(0.0, f64::max);
        let finest = ((cell_at(0.0) / long).log2() as i32 + n as i32 % 3 - 1).clamp(0, 14) as u8;
        let ground = patches(n as u64 + 1, (30.0 * long).max(8.0 * cell_at(f64::from(finest))).min(1.5), classes);
        let (mut engine, mut covering, world) = engine_for(size, 112, finest + 1, ground);
        covering.bring(&mut engine, &view);
        let without = shoot(&mut engine, &view, &world, Features::LAND);
        let with = shoot(&mut engine, &view, &world, COVER);
        let coarser = f64::from(covering.choice.coarser());
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            // (Every fifth pixel is enough, in another place in every row.)
            if (x + 2 * y) % 5 != 0 {
                continue;
            }
            let Some(spot) = spot(&view, [f64::from(x) + 0.5, f64::from(y) + 0.5]) else { continue };
            let Some(seen) = brighter(&with, &without, x, y) else { continue };
            let long = spot.pixel.iter().map(|way| way.length()).fold(0.0, f64::max);
            // A cell is up to twice as long as a pixel, or as large as they are on the finest level. What is around a place reaches
            // 1.5 cells each way, and it is good to half a cell what one of them stands for.
            let cell = (2.0 * long * coarser.exp2()).max(cell_at(f64::from(finest)));
            let far = 2.9 * cell + long;
            // Whether it is one of the classes that are there, or something between them.
            let is_of = |there: &[u8]| {
                (0..3).all(|c| {
                    let some = there.iter().map(|class| brighter_by(*class)[c]);
                    let (least, most) = (some.clone().fold(f64::INFINITY, f64::min), some.fold(0.0, f64::max));
                    (least * 0.996..most * 1.004).contains(&seen[c])
                })
            };
            let mut there = around(&covering.ground, spot, far, 4);
            if !is_of(&there) {
                // (Where two borders cross a patch may be too thin for so few places. This is looked at closer.)
                there = around(&covering.ground, spot, far, 40);
                closer += 1;
                assert!(is_of(&there), "picture {n}, pixel {x}, {y}: {seen:?} is none of {there:?}");
            }
            if there.len() == 1 {
                clear += 1;
                continue;
            }
            mixed += 1;
            let here = brighter_by((covering.ground)(spot.at.normalize()));
            right += u32::from(classes.iter().all(|class| apart(seen, here) <= apart(seen, brighter_by(*class))));
        }
    }
    println!("clear {clear}, mixed {mixed}, of these {right} right; {closer} looked at closer");
    assert!(clear > 10_000 && mixed > 30_000, "too few: {clear} clear ones and {mixed} others");
    assert!(f64::from(right) > 0.85 * f64::from(mixed), "only {right} of {mixed} have mostly the colour of what is in their middle");
}

/// A straight border is drawn as one, whichever way it goes through the cells: it leaves the line by a part of a cell, and does not
/// go around cells. And it is a pixel wide, however large they are.
#[test]
fn e2e_borders_do_not_follow_the_cells() {
    let _gpu = gpu_lock();
    let size = (240, 200);
    let (mut worst, mut wide, mut of_cells) = (0.0f64, 0.0f64, 0.0f64);
    for n in 0..18 {
        // Over the middle of a face, where cells are square. One is 20 pixels wide.
        let (view, level) = (from(0.0, 0.0, 1335.0, [0.0, -90.0, 40.0], size), 9);
        let angle = f64::from(n) * std::f64::consts::PI / 18.0 + 0.02;
        let way = DVec3::new(0.0, angle.cos(), angle.sin());
        let ground = move |at: DVec3| if at.dot(way) > 1.7e-5 { CROPS } else { TREES };
        let (mut engine, mut covering, world) = engine_for(size, 112, level + 1, ground);
        covering.bring(&mut engine, &view);
        assert_eq!(covering.choice.coarser(), 0.0);
        let without = shoot(&mut engine, &view, &world, Features::LAND);
        let with = shoot(&mut engine, &view, &world, COVER);
        let cell = cell_at(f64::from(level));
        let long = spot(&view, [120.0, 100.0]).unwrap().pixel[0].length();
        assert!((16.0..24.0).contains(&(cell / long)), "a cell is {} pixels wide", cell / long);
        let [woods, fields] = [TREES, CROPS].map(|class| brighter_by(class)[0]);
        // How far on the wrong side of the line, in cells, a pixel is seen as if it were on the other one: the furthest each way.
        let (mut furthest, mut between) = ([[0.0f64; 2]; 2], 0u32);
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            let at = spot(&view, [f64::from(x) + 0.5, f64::from(y) + 0.5]).unwrap().at;
            let (beyond, at_x) = ((at.dot(way) - 1.7e-5) / cell, at.x);
            let share = (brighter(&with, &without, x, y).unwrap()[0] - woods) / (fields - woods);
            // And the same if every cell were a square.
            let middle = |at: f64| ((at / at_x / cell).floor() + 0.5) * cell;
            let square = ground(DVec3::new(1.0, middle(at.y), middle(at.z)).normalize()) == CROPS;
            for (furthest, is_beyond) in furthest.iter_mut().zip([share > 0.5, square]) {
                match (beyond > 0.0, is_beyond) {
                    (true, false) => furthest[0] = furthest[0].max(beyond),
                    (false, true) => furthest[1] = furthest[1].max(-beyond),
                    _ => {}
                }
            }
            between += u32::from((0.02..0.98).contains(&share));
        }
        // A cell is what is in its middle, so all of the line may be up to half a cell away. Then it is bent by so much.
        let [bent, square] = furthest.map(|[there, here]| 0.5 * (there + here));
        let across = f64::from(size.0) / angle.cos().abs().max(angle.sin().abs() * f64::from(size.0) / f64::from(size.1));
        let pixels = f64::from(between) / across;
        println!("{:3.0} degrees: bent by {bent:.2} cells, squares by {square:.2}, {pixels:.1} pixels wide", angle.to_degrees());
        worst = worst.max(bent);
        wide = wide.max(pixels);
        of_cells = of_cells.max(square);
    }
    assert!(worst < 0.45 && of_cells > 0.6, "bent by {worst} cells, where squares are by {of_cells}");
    assert!(wide < 2.5, "{wide} pixels wide");
}

/// Small patches are round. A border is where the nine cells around a place have as much of one class as of the other, each with a hump
/// three cells wide: here that is reckoned once more, cell by cell. (Straight borders hardly show whether all nine are asked.)
#[test]
fn e2e_borders_are_where_nine_cells_put_them() {
    let _gpu = gpu_lock();
    let (size, level) = ((160, 120), 6);
    let cell = cell_at(f64::from(level));
    let hump = |away: f64| match away.abs() {
        away if away < 0.5 => 0.75 - away * away,
        away if away < 1.5 => 0.5 * (1.5 - away) * (1.5 - away),
        _ => 0.0,
    };
    let (mut clear, mut wrong) = ([0u32; 2], 0u32);
    for (seed, lat, lon) in [(0x636f_7665, 0.0, 0.0), (0x6e69_6e65, 11.0, -7.0)] {
        // Every cell of the finest level has a class by chance. One is 40 pixels wide.
        let is_field = move |x: f64, y: f64| {
            let cell = [x, y].map(|n| n as i64 as u64);
            Rng(cell[0].wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ cell[1].wrapping_mul(0xc2b2_ae3d_27d4_eb4f) ^ seed).unit() < 0.45
        };
        let ground = move |at: DVec3| if is_field((at.y / at.x / cell).floor(), (at.z / at.x / cell).floor()) { CROPS } else { TREES };
        let view = from(lat, lon, 3200.0, [0.0, -90.0, 40.0], size);
        let (mut engine, mut covering, world) = engine_for(size, 112, level + 1, ground);
        covering.bring(&mut engine, &view);
        assert_eq!(covering.choice.coarser(), 0.0);
        let without = shoot(&mut engine, &view, &world, Features::LAND);
        let with = shoot(&mut engine, &view, &world, COVER);
        let [woods, fields] = [TREES, CROPS].map(|class| brighter_by(class)[0]);
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            let at = spot(&view, [f64::from(x) + 0.5, f64::from(y) + 0.5]).unwrap().at;
            let (across, up) = (at.y / at.x / cell, at.z / at.x / cell);
            let share: f64 = (0..9)
                .map(|n| (across.floor() + f64::from(n % 3 - 1), up.floor() + f64::from(n / 3 - 1)))
                .filter(|(x, y)| is_field(*x, *y))
                .map(|(x, y)| hump(across - x - 0.5) * hump(up - y - 0.5))
                .sum();
            // (Within about a pixel of the border it may be either, or something between them.)
            if (share - 0.5).abs() < 0.03 {
                continue;
            }
            let right = share > 0.5;
            let seen = (brighter(&with, &without, x, y).unwrap()[0] - woods) / (fields - woods);
            clear[usize::from(right)] += 1;
            wrong += u32::from((seen - f64::from(u8::from(right))).abs() > 0.02);
        }
    }
    println!("{clear:?} pixels of woods and of fields, {wrong} of them wrong");
    assert!(clear.iter().all(|count| *count > 5000), "too few: {clear:?}");
    assert_eq!(wrong, 0, "of {clear:?} pixels");
}

/// Where a face of the cube ends there is no line, however close one is: a place that is rounded to the very end of a face is in the
/// last cell there, and not in one of the other side of its tile, which is 5 km away.
#[test]
fn e2e_no_line_is_seen_where_a_face_ends() {
    let _gpu = gpu_lock();
    let (size, level) = ((160, 120), 11);
    // Woods for 20 cells on each side of an edge, and fields everywhere else.
    let near = 1.0 - 20.0 * cell_at(f64::from(level));
    let ground = move |at: DVec3| {
        let mut far = [at.x, at.y, at.z].map(f64::abs);
        far.sort_by(f64::total_cmp);
        if far[1] > near * far[2] { TREES } else { CROPS }
    };
    let (mut engine, mut covering, world) = engine_for(size, 112, level + 1, ground);
    let mut rng = Rng(0x6564_6765);
    let (mut wrong, mut count) = (Vec::new(), 0u32);
    for edge in 0..12 {
        // Two axes have the same length there, whichever way each goes, and the third is shorter.
        let (axis, along) = (edge % 3, rng.range(-0.9, 0.9));
        let sides = [edge / 3 % 2, edge / 6].map(|side| if side == 0 { 1.0 } else { -1.0 });
        let mut at = [0.0; 3];
        (at[axis], at[(axis + 1) % 3], at[(axis + 2) % 3]) = (along, sides[0], sides[1]);
        let unit = DVec3::new(at[0], at[1], at[2]).normalize();
        let place = atlas_geo::ecef_to_geodetic(unit.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
        let view = from(place.lat.to_degrees(), place.lon.to_degrees(), 125.0, [rng.range(0.0, 360.0), -90.0, 50.0], size);
        covering.bring(&mut engine, &view);
        assert_eq!(covering.choice.coarser(), 0.0);
        let without = shoot(&mut engine, &view, &world, Features::LAND);
        let with = shoot(&mut engine, &view, &world, COVER);
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            let seen = brighter(&with, &without, x, y).unwrap();
            count += 1;
            if apart(seen, brighter_by(TREES)) > 0.01 {
                wrong.push((edge, x, y));
            }
        }
    }
    assert_eq!(count, 12 * size.0 * size.1);
    assert!(wrong.is_empty(), "{} pixels of fields in the middle of woods, the first of them {:?}", wrong.len(), wrong[0]);
}

/// While one flies nothing jumps: finer cells come in little by little, and pictures that are next to each other differ by no more
/// where they do than anywhere else.
#[test]
fn e2e_no_picture_of_a_flight_jumps() {
    let _gpu = gpu_lock();
    let (size, height) = ((64, 48), 40e3);
    let view = |n: u32| from(47.0, 8.0, height * 1.002f64.powi(n as i32), [20.0, -90.0, 20.0], size);
    // Patches of a few pixels each, so that every level draws them in another way.
    let long = spot(&view(0), [32.0, 24.0]).unwrap().pixel[0].length();
    let (mut engine, mut covering, world) = engine_for(size, 112, 13, patches(5, 5.0 * long, [TREES, GRASS, CROPS, BUILT]));
    let mut pictures: Vec<Vec<f64>> = Vec::new();
    for n in 0..750 {
        covering.bring(&mut engine, &view(n));
        assert_eq!(covering.choice.coarser(), 0.0);
        let shot = shoot(&mut engine, &view(n), &world, COVER);
        pictures.push(shot.rgba.iter().map(|p| f64::from(p[0] + p[1])).collect());
    }
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
    let light = mean(&pictures[0]);
    let mut steps: Vec<f64> = pictures
        .windows(2)
        .map(|two| two[0].iter().zip(&two[1]).map(|(a, b)| (a - b).abs()).sum::<f64>() / two[0].len() as f64 / light)
        .collect();
    steps.sort_by(f64::total_cmp);
    let (usual, most) = (steps[steps.len() / 2], steps[steps.len() - 1]);
    println!("from picture to picture: usually {usual:.5}, {most:.5} at the most");
    assert!(most < 3.0 * usual, "a picture jumps: by {most}, where they usually change by {usual}");
}

/// Seen from so far that many patches are in a pixel the ground is as bright as all of them together, and calm: without a finer level
/// than one asks for nothing is picked out of them by chance.
#[test]
fn e2e_from_afar_it_is_a_mixture() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut rng = Rng(0x6661_7221);
    for n in 0..6 {
        let under = by_an_edge(&mut rng, n, 0.5);
        let place = atlas_geo::ecef_to_geodetic(under * (WGS84_A / under.length()));
        let view = from(place.lat.to_degrees(), place.lon.to_degrees(), 3e6, [30.0, -90.0, 30.0], size);
        let long = spot(&view, [80.0, 60.0]).unwrap().pixel[0].length();
        let ground = patches(n as u64 + 70, 3.0 * long, [TREES, CROPS, TREES, BUILT]);
        let (mut engine, mut covering, world) = engine_for(size, 112, 9, ground);
        covering.bring(&mut engine, &view);
        let without = shoot(&mut engine, &view, &world, Features::LAND);
        let with = shoot(&mut engine, &view, &world, COVER);
        let (mut seen, mut right, mut count) = ([0.0; 3], [0.0; 3], 0.0);
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            let some = brighter(&with, &without, x, y).unwrap();
            for part in 0..9 {
                let within = |part: u32| (f64::from(part) + 0.5) / 3.0;
                let at = spot(&view, [f64::from(x) + within(part % 3), f64::from(y) + within(part / 3)]).unwrap().at;
                let there = brighter_by((covering.ground)(at.normalize()));
                (0..3).for_each(|c| right[c] += there[c] / 9.0);
            }
            (0..3).for_each(|c| seen[c] += some[c]);
            count += 1.0;
        }
        let off = apart(seen, right);
        println!("picture {n}: {:?} instead of {:?}", seen.map(|c| c / count), right.map(|c| c / count));
        assert!(off < 0.03, "picture {n} is {off} brighter or darker than the ground");
    }
}

/// While a tile is on its way the coarser one is shown that is there, and where there is none at all land is as it is without cover.
#[test]
fn e2e_what_is_not_there_yet_is_shown_coarser() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let view = from(30.0, 8.0, 60e3, [0.0, -90.0, 50.0], size); // (All of it is on one face.)
    let (mut engine, mut covering, world) = engine_for(size, 112, 10, |_: DVec3| CROPS);
    covering.tell(&mut engine);
    let plain = shoot(&mut engine, &view, &world, Features::LAND);
    let nothing = shoot(&mut engine, &view, &world, COVER);
    let off = |shot: &Shot, class: u8| {
        let all = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y)));
        all.map(|(x, y)| apart(brighter(shot, &plain, x, y).unwrap(), brighter_by(class))).fold(0.0, f64::max)
    };
    assert!(off(&nothing, 0) < 0.003, "nothing is known, and land looks {} different", off(&nothing, 0));
    covering.choice.look(&view);
    let mut levels = Vec::new();
    loop {
        let Some(tile) = covering.choice.missing().next() else { break };
        covering.put(&mut engine, tile);
        covering.tell(&mut engine);
        let shot = shoot(&mut engine, &view, &world, COVER);
        // One tile of level 0 is enough: all that is finer is shown out of it, and so on, without a hole.
        assert!(off(&shot, CROPS) < 0.004, "with {tile:?}: {}", off(&shot, CROPS));
        levels.push(tile.level);
    }
    assert!(levels.is_sorted() && levels.last().is_some_and(|level| *level > 5), "{levels:?}");
}

/// The level that a pixel reads if it is not to be coarser, as `docs/parts/cover.md` says: a cell is one to two pixels wide there.
fn wanted(view: &View, x: u32, y: u32) -> Option<f64> {
    let (camera, high) = (&view.camera, f64::from(view.height));
    let tan = (camera.fov_y * 0.5).tan();
    let aside = |at: u32, size: u32| (2.0 * f64::from(at) + 1.0 - f64::from(size)) * tan / high;
    let dir = camera.forward() + camera.right() * aside(x, view.width) - camera.up() * aside(y, view.height);
    // On the unit sphere, where a pixel is as wide as its distance makes it, and longer where one looks along the ground.
    let (from, to) = (to_unit(camera.pos), to_unit(dir) * WGS84_A);
    let (long, way) = (to.length(), to.normalize());
    let b = from.dot(way);
    let under = b * b - (from.length_squared() - 1.0);
    let far = -b - under.max(0.0).sqrt();
    if under < 0.0 || far < 0.0 {
        return None;
    }
    let at = from + way * far;
    let along = far * 2.0 * tan / high / long / (-way.dot(at)).max(0.05);
    let middle = at.x.abs().max(at.y.abs()).max(at.z.abs());
    Some(-(128.0 * along).log2() + 1.5 * middle.log2())
}

/// Where there are too few places all of a picture reads coarser tiles, and the program for the GPU has to know by how much: each pixel
/// shows the level that is its own then, and in the last quarter before the next one so much of that, whatever finer ones there are.
#[test]
fn e2e_with_few_places_every_pixel_reads_its_own_level() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    // (On every other level another class.)
    let class = |level: f64| [TREES, CROPS][level as usize % 2];
    let (mut engine, mut covering, world) = engine_for(size, 11, 13, |_: DVec3| CROPS);
    let (mut pure, mut mixed, mut coarse, mut rng) = (0u32, 0u32, 0u32, Rng(0x636f_6172));
    for n in 0..16 {
        let (lat, lon, height) = (rng.range(-80.0, 80.0), rng.range(-180.0, 180.0), 10f64.powf(rng.range(4.5, 6.0)));
        let view = from(lat, lon, height, [rng.range(0.0, 360.0), rng.range(-90.0, -40.0), 50.0], size);
        covering.choice.look(&view);
        loop {
            let Some(tile) = covering.choice.missing().next() else { break };
            let place = covering.choice.put(tile, What::Cells).expect("a place");
            engine.give_cover(place as u32, &Cells::all(class(tile.level.into()))).expect("cells for the engine");
        }
        covering.tell(&mut engine);
        let coarser = f64::from(covering.choice.coarser());
        coarse += u32::from(coarser > 0.0);
        let without = shoot(&mut engine, &view, &world, Features::LAND);
        let with = shoot(&mut engine, &view, &world, COVER);
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            let (Some(seen), Some(wanted)) = (brighter(&with, &without, x, y), wanted(&view, x, y)) else { continue };
            // (The program reckons with fewer digits. Within so little it only goes one way.)
            let ends = [-0.01, 0.01].map(|less| {
                let level = (wanted - coarser + less).clamp(0.0, 12.0);
                let next = (4.0 * level.fract() - 3.0).max(0.0);
                let [here, finer] = [level, level + 1.0].map(|level| brighter_by(class(level)));
                [0, 1, 2].map(|c| here[c] + (finer[c] - here[c]) * next)
            });
            let is_right = (0..3).all(|c| (ends[0][c].min(ends[1][c]) * 0.99..ends[0][c].max(ends[1][c]) * 1.01).contains(&seen[c]));
            assert!(is_right, "picture {n}, pixel {x}, {y}: {seen:?} on level {wanted} less {coarser}, which has {ends:?}");
            *if ends[0] == ends[1] { &mut pure } else { &mut mixed } += 1;
        }
    }
    println!("{coarse} pictures are coarser, {pure} pixels show one level, and {mixed} two");
    assert!(coarse >= 8 && pure > 50_000 && mixed > 10_000, "too few: {coarse}, {pure}, {mixed}");
}

/// Of a tile that is all of one class, its hem too, the table says which that is, and no cells go to the GPU. Nobody can tell by the
/// picture, also not where nothing else is in sight and no cell was ever brought along.
#[test]
fn e2e_a_tile_of_one_class_needs_no_cells() {
    let _gpu = gpu_lock();
    let size = (240, 160);
    let ground = || patches(11, 0.3, [TREES, CROPS, GRASS, BUILT]);
    let (mut without, mut covering, world) = engine_for(size, 112, 8, ground());
    let (mut engine, mut fewer, _) = engine_for(size, 112, 8, ground());
    let is_all = |cells: &Cells| cells.as_bytes().iter().all(|class| *class == cells.as_bytes()[0]).then(|| cells.as_bytes()[0]);
    let (mut copied, mut told, mut borders) = (0, 0, 0);
    let mut rng = Rng(77);
    for _ in 0..16 {
        let (lat, lon, height) = (rng.range(-85.0, 85.0), rng.range(-180.0, 180.0), 10f64.powf(rng.range(4.7, 6.0)));
        let view = from(lat, lon, height, [20.0, -70.0, 50.0], size);
        covering.bring(&mut without, &view);
        fewer.choice.look(&view);
        loop {
            let Some(tile) = fewer.choice.missing().next() else { break };
            match is_all(&cells_of(tile, &fewer.ground)) {
                Some(class) if tile.level > 0 => {
                    assert_eq!(fewer.choice.put(tile, What::All(class)), None);
                    told += 1;
                }
                _ => {
                    fewer.put(&mut engine, tile);
                    copied += 1;
                }
            }
        }
        fewer.tell(&mut engine);
        let right = shoot(&mut without, &view, &world, COVER);
        let shot = shoot(&mut engine, &view, &world, COVER);
        for (seen, right) in shot.rgba.iter().zip(&right.rgba).filter(|(_, right)| right[1] > 0.0005) {
            let off = apart([0, 1, 2].map(|c| seen[c].into()), [0, 1, 2].map(|c| right[c].into()));
            assert!(off < 0.004, "{lat}, {lon}: {seen:?} instead of {right:?}");
        }
        borders += right.rgba.windows(2).filter(|two| (two[0][0] / two[1][0] - 1.0).abs() > 0.1).count();
    }
    println!("{told} tiles of one class, {copied} with cells, {borders} borders");
    assert!(told > 20 && borders > 500, "{told} tiles of one class, {borders} borders");

    // And the whole Earth of one class each side: nothing is copied but what makes the image ready, and that is done with the first
    // picture, whatever it shows.
    let (mut engine, mut plain, _) = engine_for(size, 6, 1, |_: DVec3| 0);
    let view = from(0.0, 45.0, 2e7, [0.0, -90.0, 50.0], size);
    plain.choice.look(&view);
    let class_of = |face: u8| [TREES, CROPS, GRASS, BUILT][usize::from(face % 4)];
    for tile in plain.choice.missing().collect::<Vec<_>>() {
        assert_eq!(plain.choice.put(tile, What::All(class_of(tile.face))), None);
    }
    plain.tell(&mut engine);
    let off = shoot(&mut engine, &view, &world, Features::LAND);
    let shots = [0, 1].map(|_| shoot(&mut engine, &view, &world, COVER));
    assert_eq!(shots.each_ref().map(|shot| shot.stats.upload_bytes), [0, 0]);
    let mut seen = [0; 6];
    for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
        // (Where all of a pixel is on one side of the cube, and none of it beside the Earth.)
        let corners = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(right, down)| spot(&view, [f64::from(x + right), f64::from(y + down)]));
        let faces = corners.map(|spot| spot.map(|spot| face_of(spot.at.normalize())));
        let (Some(face), true) = (faces[0], faces.iter().all(|face| *face == faces[0])) else { continue };
        let Some(more) = brighter(&shots[1], &off, x, y) else { continue };
        assert!(apart(more, brighter_by(class_of(face))) < 0.004, "{x} {y}, on side {face}: {more:?}");
        seen[usize::from(face)] += 1;
    }
    assert!(seen.iter().filter(|n| **n > 200).count() == 4 && seen.iter().sum::<u32>() > 5000, "{seen:?}");
}

/// The sea and lakes are what they were without cover, to the bit, whatever it says is there: it is about the land alone. And so is ice where it does
/// not know what is there.
#[test]
fn e2e_sea_and_ice_are_as_before() {
    let _gpu = gpu_lock();
    let size = (240, 160);
    let world = World::everything();
    let mut engine = engine(size.0, size.1, OutputMode::LinearHdr);
    // (Nothing is known in the south, where most of the ice is.)
    let class = |at: DVec3| if at.x > 0.5 { WATER } else { CROPS };
    let mut covering = Covering::new(&mut engine, 112, 6, move |at: DVec3| if at.z < 0.0 { 0 } else { class(at) });
    engine.set_land(Some(&world.corners)).unwrap();
    let (mut water, mut ice, mut land) = (0, 0, 0);
    for (lat, lon, height) in
        [(66.0, -40.0, 2e6), (47.0, 8.0, 3e6), (-75.0, 20.0, 4e6), (-80.0, 110.0, 3e6), (61.0, 26.0, 5e5), (45.0, -84.0, 1.2e6)]
    {
        let view = lit(from(lat, lon, height, [10.0, -80.0, 50.0], size).camera, size);
        covering.bring(&mut engine, &view);
        let parts = Features::LAND.with(Features::LAKES).with(Features::ICE);
        let without = shoot(&mut engine, &view, world, parts);
        let with = shoot(&mut engine, &view, world, parts.with(Features::COVER));
        for (with, without) in with.rgba.iter().zip(&without.rgba) {
            let Some([sea, ground, frozen]) = shares_in(*without) else { continue };
            if sea > 0.99 || frozen > 0.99 && lat < 0.0 {
                assert_eq!(with, without, "{lat}, {lon}: of the sea {sea}, of ice {frozen}");
                water += u32::from(sea > 0.99);
                ice += u32::from(frozen > 0.99);
            } else if ground > 0.99 {
                assert_ne!(with, without, "{lat}, {lon}: land as without cover");
                land += 1;
            }
        }
    }
    assert!(water > 15_000 && ice > 15_000 && land > 15_000, "{water} of water, {ice} of ice, {land} of land");
}

/// Where it is known what covers the ground there is ice only where that says so, and not where the land's own ice is, whose coasts are far
/// coarser: on Greenland and in the Alps, with a border in the middle of it.
#[test]
fn e2e_ice_is_where_the_cover_says_so() {
    let _gpu = gpu_lock();
    let size = (240, 160);
    let world = World::everything();
    let mut engine = engine(size.0, size.1, OutputMode::LinearHdr);
    let class = |at: DVec3| if at.y > -0.25 { ICE } else { BARE };
    let mut covering = Covering::new(&mut engine, 112, 6, class);
    engine.set_land(Some(&world.corners)).unwrap();
    let (mut ice, mut bare) = (0, 0);
    for (lat, lon, height) in [(72.0, -40.0, 1.5e6), (66.0, -45.0, 8e5), (78.0, -45.0, 6e5)] {
        let view = lit(from(lat, lon, height, [10.0, -80.0, 50.0], size).camera, size);
        covering.bring(&mut engine, &view);
        let parts = Features::LAND.with(Features::ICE);
        let without = shoot(&mut engine, &view, world, parts);
        let with = shoot(&mut engine, &view, world, parts.with(Features::COVER));
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            let Some([_, _, frozen]) = shares_in(without.at(x, y)) else { continue };
            let Some(spot) = spot(&view, [f64::from(x) + 0.5, f64::from(y) + 0.5]) else { continue };
            // (Beside the border both of them are in a pixel.)
            let Some(more) = brighter(&with, &without, x, y).filter(|_| frozen > 0.99 && (spot.at.y + 0.25).abs() > 0.02) else { continue };
            let class = class(spot.at.normalize());
            let own = [0, 1, 2].map(|c| f64::from(atlas_cover::COLOURS[usize::from(class)][c]) / ICE_ALBEDO[c]);
            assert!(apart(more, own) < 0.004, "{lat}, {lon}, {x} {y}: {more:?}, not {own:?}");
            *if class == ICE { &mut ice } else { &mut bare } += 1;
        }
    }
    assert!(ice > 3000 && bare > 3000, "{ice} of ice, {bare} of rock");
}
