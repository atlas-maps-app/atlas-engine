//! Dashed borders and dry rivers, those that ship, on screens of any density.
//!
//! A line is so many times as many pixels wide as a screen is finer than an ordinary one. Its dashes
//! and the gaps between them have to be as many times as long, or their round ends close the gaps: a
//! review found hardly any gaps left on screens with four pixels for one, and few with three.
#![forbid(unsafe_code)]

use atlas_engine::{Engine, Settings};
use atlas_frame::{Frame, Line, OutputMode, TileDraw, View};
use atlas_geo::cube::Tile;
use atlas_geo::mosaic::STEPS;
use atlas_geo::strokes::Strokes;
use atlas_geo::{WGS84_A, WGS84_B, ecef_to_geodetic};
use atlas_math::DVec3;
use e2e::land::{Pixels, World, engine_with, from, land_frame, shoot_land};
use e2e::lines::{Apart, Courses, LINES, covered_in, half_width, of_the_shipped, shipped_on_all_land, tile_of};
use e2e::reference::project;
use e2e::{Rng, Shot, gpu_lock};
use std::collections::HashSet;

/// How long a dash is on every level, in steps, and how far it is from there to the next one.
const DASH: f64 = 48.0;
const GAP: f64 = 56.0;

/// The tiles that lines of a kind are drawn in, and where the strokes begin that are drawn there. (Those
/// are the words with 63 in the place of a rank.)
fn tiles_of(frame: &Frame, line: Line, view: &View, world: &World) -> Vec<(Tile, HashSet<[u16; 2]>)> {
    let begins = |draw: &TileDraw| {
        let words = &world.corners.words()[draw.first as usize..][..draw.count as usize];
        words.iter().filter(|word| *word >> 26 == 63).map(|word| [word >> 13 & 0x1fff, word & 0x1fff].map(|at| at as u16)).collect()
    };
    frame.lines_of(line).iter().map(|draw| (tile_of(&draw.push, view, world.mosaic.levels()), begins(draw))).collect()
}

/// The middle of a dash or of a gap in a tile, and its ends, in steps, and what rank its line has.
struct Middle {
    at: [f64; 2],
    ends: [[f64; 2]; 2],
    is_gap: bool,
    rank: u8,
}

fn far(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The place that is so far along an edge: 0 is where it begins, and 1 where it ends.
fn along(edge: &[[f64; 2]], t: f64) -> [f64; 2] {
    [0, 1].map(|axis| edge[0][axis] + (edge[1][axis] - edge[0][axis]) * t)
}

fn to_an_edge(at: [f64; 2], edge: &[[f64; 2]]) -> f64 {
    let way = [0, 1].map(|axis| edge[1][axis] - edge[0][axis]);
    let t = ((at[0] - edge[0][0]) * way[0] + (at[1] - edge[0][1]) * way[1]) / (way[0] * way[0] + way[1] * way[1]);
    far(at, along(edge, t.clamp(0.0, 1.0)))
}

/// All dashes of a kind of line that are drawn in a tile, from end to end, and all gaps between two of
/// them. Not those that are close to something else, or to a side of the tile: there may be something
/// beyond it.
fn middles(all: [&Strokes; 2], line: Line, tile: Tile, drawn: &HashSet<[u16; 2]>) -> Vec<Middle> {
    // Every stroke in the tile, of both kinds: whether it is one of these dashes, its rank and its corners.
    let mut there: Vec<(bool, u8, Vec<[f64; 2]>)> = Vec::new();
    for (strokes, kind) in all.into_iter().zip(Line::ALL) {
        let Some(i) = strokes.pieces().iter().position(|piece| piece.tile == tile) else { continue };
        let whole = strokes.of(i).len() - strokes.dashes(i);
        for (n, stroke) in strokes.of(i).enumerate() {
            let is_dash = kind == line && n >= whole && drawn.contains(&stroke.corners[0]);
            there.push((is_dash, stroke.rank, stroke.corners.iter().map(|corner| corner.map(f64::from)).collect()));
        }
    }
    let long = |corners: &[[f64; 2]]| corners.windows(2).map(|edge| far(edge[0], edge[1])).sum::<f64>();
    let is_whole = |n: &usize| there.get(*n).is_some_and(|(is_dash, _, corners)| *is_dash && (long(corners) - DASH).abs() < 2.0);
    let mut found = Vec::new();
    for n in (0..there.len()).filter(is_whole) {
        let (_, rank, corners) = &there[n];
        // Half of the way from end to end.
        let mut rest = 0.5 * long(corners);
        for edge in corners.windows(2) {
            let here = far(edge[0], edge[1]);
            if (0.0..here).contains(&rest) {
                let ends = [corners[0], corners[corners.len() - 1]];
                found.push(([n, n], Middle { at: along(edge, rest / here), ends, is_gap: false, rank: *rank }));
            }
            rest -= here;
        }
        if is_whole(&(n + 1)) {
            let two = [corners[corners.len() - 1], there[n + 1].2[0]];
            // (Of one line, and nearly straight.)
            if (GAP - 3.0..GAP + 2.0).contains(&far(two[0], two[1])) {
                found.push(([n, n + 1], Middle { at: along(&two, 0.5), ends: two, is_gap: true, rank: *rank }));
            }
        }
    }
    found.retain(|(own, middle)| {
        let is_inside = middle.at.iter().all(|at| (40.0..f64::from(STEPS) - 40.0).contains(at));
        let others = there.iter().enumerate().filter(|(n, _)| !own.contains(n)).flat_map(|(_, (_, _, corners))| corners.windows(2));
        is_inside && others.map(|edge| to_an_edge(middle.at, edge)).all(|far| far > 40.0)
    });
    found.into_iter().map(|(_, middle)| middle).collect()
}

/// A dash or a gap in a picture, with all measures in pixels of an ordinary screen.
struct Shown {
    is_gap: bool,
    /// How much of the pixel in its middle is covered by a line of its kind.
    covered: f64,
    /// How long it is: if it were seen straight on from as far away, and as the picture has it.
    long: [f64; 2],
    /// How wide its line is.
    wide: f64,
}

impl Shown {
    /// What is left of a gap between the round ends on both of its sides, in the same two measures.
    fn left(&self) -> [f64; 2] {
        let left = self.long[0] - self.wide;
        [left, left * self.long[1] / self.long[0]]
    }
}

/// All dashes and gaps of a kind of line in a picture that have nothing else close to them.
fn shown(engine: &mut Engine, view: &View, world: &World, line: Line) -> (Shot, Vec<Shown>) {
    let strokes = [&world.rivers, &world.borders].map(|strokes| strokes.as_ref().expect("lines"));
    let (shot, _) = shoot_land(engine, view, world, LINES, 0);
    let frame = land_frame(view, Some(world), Settings { features: LINES, tier: 0, output: OutputMode::LinearHdr });
    // What a pixel of an ordinary screen shows of something that is a metre away.
    let pixel = 2.0 * (0.5 * view.camera.fov_y).tan() / f64::from(view.height) * f64::from(view.density);
    let mut all = Vec::new();
    for (tile, begins) in tiles_of(&frame, line, view, world) {
        for Middle { at, ends, is_gap, rank } in middles(strokes, line, tile, &begins) {
            let place =
                |at: [f64; 2]| tile.at(at[0] / f64::from(STEPS), at[1] / f64::from(STEPS)).mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
            // (Nor what is behind the horizon, or so close to it that a dash is no longer than it is wide.)
            let to_there = place(at) - view.camera.pos;
            if to_there.normalize().dot(place(at).normalize()) > -0.2 {
                continue;
            }
            let is_inside = |(x, y): &(f64, f64)| (0.0..f64::from(view.width)).contains(x) && (0.0..f64::from(view.height)).contains(y);
            let Some((x, y)) = project(view, place(at)).filter(is_inside) else { continue };
            let covered = covered_in(shot.rgba[y as usize * view.width as usize + x as usize]).expect("ground");
            // (What is under a border nobody sees.)
            if line == Line::Rivers && covered[1] > 0.1 {
                continue;
            }
            let (Some(from), Some(to)) = (project(view, place(ends[0])), project(view, place(ends[1]))) else { continue };
            let there = to_there.length() * pixel;
            all.push(Shown {
                is_gap,
                covered: covered[line as usize],
                long: [(place(ends[0]) - place(ends[1])).length() / there, (from.0 - to.0).hypot(from.1 - to.1) / f64::from(view.density)],
                wide: 2.0 * half_width(line, rank, there),
            });
        }
    }
    (shot, all)
}

/// One view at four densities, on screens that have as many times as many pixels across and down. The
/// middle of every gap is empty, and that of every dash is not. And a finer screen shows what an ordinary
/// one does: so many pixels together are as dark as one of it.
#[test]
fn e2e_dashed_lines_look_the_same_on_every_screen() {
    let _gpu = gpu_lock();
    let (world, _) = shipped_on_all_land();
    let (dashed, whole) = (of_the_shipped(Courses::that_are_dashed), of_the_shipped(Courses::that_are_whole));
    const SIZE: Pixels = (360, 800);
    const DENSITIES: [u32; 4] = [1, 2, 3, 4];
    let mut engines = DENSITIES.map(|times| engine_with(world, (SIZE.0 * times, SIZE.1 * times)));
    let mut rng = Rng(0xda_5e5);
    // By density and kind: how many gaps, and the most that is covered of the pixel in the middle of one;
    // how many dashes, and the least.
    let (mut gaps, mut dashes) = ([[(0u32, 0.0f64); 2]; 4], [[(0u32, 1.0f64); 2]; 4]);
    let mut apart = [[Apart::default(); 2]; 4];
    let mut with_gaps = [0; 2];
    const VIEWS: u32 = 48;
    for n in 0..VIEWS {
        let k = n as usize % 2;
        let line = Line::ALL[k];
        // From 60 km up to 8,000, where the ground still fills the picture: seven levels of tiles, and
        // more than three pictures of either kind for each.
        let height = 60_000.0 * f64::powf(8_000.0 / 60.0, (f64::from(n) + 0.5) / f64::from(VIEWS));
        let place = ecef_to_geodetic(dashed[k].somewhere(&mut rng));
        let look = [rng.range(0.0, 360.0), -90.0, 45.0];
        let view = from(place.lat.to_degrees(), place.lon.to_degrees(), height, look, SIZE);
        // Where something else than dashes may be, on the ordinary screen.
        let others = [0, 1].map(|k| whole[k].covered(&view));
        let mut here = Vec::new();
        for (d, times) in DENSITIES.into_iter().enumerate() {
            let fine = View { width: SIZE.0 * times, height: SIZE.1 * times, density: times as f32, ..view };
            let (shot, middles) = shown(&mut engines[d], &fine, world, line);
            let covered = |x: usize, y: usize| covered_in(shot.rgba[y * fine.width as usize + x]).expect("ground");
            let before = gaps[d][k].0;
            for middle in middles {
                if middle.is_gap {
                    gaps[d][k] = (gaps[d][k].0 + 1, gaps[d][k].1.max(middle.covered));
                } else if middle.wide > 1.7 {
                    dashes[d][k] = (dashes[d][k].0 + 1, dashes[d][k].1.min(middle.covered));
                }
            }
            let (width, times) = (SIZE.0 as usize, times as usize);
            if times == 1 {
                with_gaps[k] += u32::from(gaps[d][k].0 > before);
                here = (0..width * SIZE.1 as usize).map(|i| covered(i % width, i / width)).collect();
                continue;
            }
            for (i, here) in here.iter().enumerate() {
                let (x, y) = (i % width, i / width);
                if others.iter().any(|others| others.around(x, y, 2)[1] > 0.0) {
                    continue;
                }
                let mut there = [0.0; 2];
                for n in 0..times * times {
                    let one = covered(x * times + n % times, y * times + n / times);
                    there = [0, 1].map(|k| there[k] + one[k] / (times * times) as f64);
                }
                for k in (0..2).filter(|k| here[*k].max(there[*k]) > 0.02 && (*k == 1 || here[1].max(there[1]) < 0.1)) {
                    apart[d][k].add(there[k], here[k]);
                }
            }
        }
    }
    assert!(with_gaps.iter().all(|views| *views > 18), "gaps in {with_gaps:?} of 24 pictures");
    for (d, times) in DENSITIES.into_iter().enumerate() {
        for k in 0..2 {
            let ((gaps, most), (dashes, least)) = (gaps[d][k], dashes[d][k]);
            let what = format!("{:?}, {times} for one: {gaps} gaps up to {most}, {dashes} dashes from {least}", Line::ALL[k]);
            // (The narrowest gap leaves 2 pixels of an ordinary screen between two ends of a river.)
            assert!(gaps > 500 && most < if times == 1 { 0.05 } else { 0.01 }, "{what}");
            assert!(dashes > 300 && least > if times == 1 { 0.7 } else { 0.99 }, "{what}");
            if times > 1 {
                // An ordinary screen shows a little more: the soft edge of a round end is a pixel wide, and
                // takes a quarter of one more for every dash.
                let (apart, share) = (apart[d][k], apart[d][k].covered[0] / apart[d][k].covered[1]);
                assert!(apart.pixels > 15_000 && apart.usual() < 0.03, "{what}, {} apart", apart.usual());
                assert!((0.975..1.0).contains(&share), "{what}, {share} of what an ordinary screen shows");
            }
        }
    }
}

/// A phone held upright, on its side, with a wide lens, and one that looks aslant: dashes are as long
/// everywhere, and gaps as open. How long they are is measured on the ground, from the corners of what is
/// drawn, and not asked of the engine. (A review found them shorter on a phone on its side and through a
/// wide lens: 3.3 pixels instead of 5 in the middle of all, and in one of three gaps there were less than
/// two left. A tile of the land is no larger than it is far away, and a picture of few rows has few
/// pixels for that.)
#[test]
fn e2e_dashes_are_as_long_in_every_picture() {
    let _gpu = gpu_lock();
    let (world, _) = shipped_on_all_land();
    let dashed = of_the_shipped(Courses::that_are_dashed);
    let mut rng = Rng(0x51de);
    // The picture on an ordinary screen, its lens, how far it looks down, and from how high at most.
    for (name, size, lens, down, highest) in [
        ("upright", (360, 800), 45.0, 90.0, 4_000_000.0),
        ("on its side", (800, 360), 45.0, 90.0, 2_000_000.0),
        ("a wide lens", (360, 800), 90.0, 90.0, 1_500_000.0),
        ("aslant", (360, 800), 45.0, 45.0, 1_500_000.0),
    ] {
        for times in [1, 3] {
            let size = (size.0 * times, size.1 * times);
            let mut engine = engine_with(world, size);
            // How long dashes are. How many gaps there are, and how many with less than two pixels between
            // the round ends. The most that is covered of the pixel in the middle of a gap that has two
            // pixels in the picture, and the least of one in a dash of a line that is wide enough.
            let (mut long, mut gaps, mut short, mut most, mut least) = (Vec::new(), 0, 0, 0.0f64, 1.0f64);
            for n in 0..32 {
                let line = Line::ALL[n % 2];
                // (From where dashes are not drawn on the last level, on which they get as long as one comes
                // close.)
                let height = 150_000.0 * f64::powf(highest / 150_000.0, (n as f64 + 0.5) / 32.0);
                let place = ecef_to_geodetic(dashed[n % 2].somewhere(&mut rng));
                let heading = rng.range(0.0, 360.0);
                // The place is in the middle of the picture, and so many degrees from the one under the viewer.
                let ahead = height / f64::to_radians(down).tan() / 111_000.0;
                let (north, east) = (heading.to_radians().cos(), heading.to_radians().sin());
                let (lat, lon) = (place.lat.to_degrees() - ahead * north, place.lon.to_degrees() - ahead * east / place.lat.cos());
                let view = View { density: times as f32, ..from(lat, lon, height, [heading, -down, lens], size) };
                for one in shown(&mut engine, &view, world, line).1 {
                    if one.is_gap {
                        gaps += 1;
                        short += u32::from(one.left()[0] < 2.0);
                        if one.left()[1] > 2.0 {
                            most = most.max(one.covered);
                        }
                    } else {
                        long.push(one.long[0]);
                        if one.wide > 1.7 && one.long[1] > 2.0 {
                            least = least.min(one.covered);
                        }
                    }
                }
            }
            long.sort_by(f64::total_cmp);
            let long_at = |part: f64| long[(part * (long.len() - 1) as f64) as usize];
            let [shortest, middle, longest] = [0.01, 0.5, 0.99].map(long_at);
            let what = format!(
                "{name}, {times} for one: {} dashes of {shortest:.1}, {middle:.1} and {longest:.1} pixels, {least:.4} covered at least; {gaps} gaps, {short} of them too short, {most:.4} covered at most",
                long.len()
            );
            println!("{what}");
            // (A tile is as large as its nearest corner allows, and what is farther away in it is smaller:
            // so the shortest are where somebody looks aslant.)
            assert!(long.len() > 700 && gaps > 500, "{what}");
            assert!(shortest > 2.0 && (3.8..6.0).contains(&middle) && longest < 11.0, "{what}");
            assert!(6 * short < gaps && most < 0.25 && least > 0.4, "{what}");
        }
    }
}
