//! Images of letters against their outlines, which are measured here in other ways: in closed form where
//! a letter is made of rectangles, and else from places all along the outlines.
#![forbid(unsafe_code)]

use atlas_assembler::{letters, write_letters};
use atlas_measure::{CountingAlloc, HeldScope};
use atlas_text::{Curve, EDGE, Image, Letters, STEPS, Typeface, UNITS};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// In units: to the right, and up.
type Point = [f64; 2];

/// From one sample to the next, in units.
const STEP: f64 = UNITS as f64 / STEPS as f64;

/// SplitMix64.
struct Random(u64);

impl Random {
    fn below(&mut self, n: i64) -> i64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n as u64) as i64
    }
}

/// A ring of straight pieces.
fn ring(corners: &[[i16; 2]]) -> Vec<Curve> {
    (0..corners.len()).map(|i| Curve { from: corners[i], over: corners[i], to: corners[(i + 1) % corners.len()] }).collect()
}

/// From the left to the right, and from below to above. Clockwise, as what is ink.
fn rectangle([left, right]: [i16; 2], [below, above]: [i16; 2]) -> Vec<Curve> {
    ring(&[[left, below], [left, above], [right, above], [right, below]])
}

/// Drawn, one letter is all there is.
fn drawn(em: u32, advance: u32, outline: Vec<Curve>) -> Letters {
    drawn_as('a', em, advance, outline).unwrap()
}

fn drawn_as(character: char, em: u32, advance: u32, outline: Vec<Curve>) -> Result<Letters, String> {
    let ends = outline.len() as u32;
    letters(&Typeface::new(em, vec![(character, advance, ends)], outline).unwrap())
}

/// Every sample of an image, and of all places around it on the grid, against what is said of its place:
/// how deep in the ink it is, in units. Below 0 outside. No sample is off by more than half a unit, for it
/// is a whole number, and what the measuring here may be off by.
fn compare(image: &Image, may_be_off: f64, deep: impl Fn(Point) -> f64) {
    let [width, height] = image.size.map(i32::from);
    let at = |x: i32, y: i32| {
        let inside = (0..width).contains(&x) && (0..height).contains(&y);
        if inside { image.samples[(y * width + x) as usize] } else { 0 }
    };
    for y in -3..height + 3 {
        for x in -3..width + 3 {
            let place = [i32::from(image.from[0]) + x, i32::from(image.from[1]) + y].map(|n| f64::from(n) * STEP);
            let there = (f64::from(EDGE) + deep(place)).clamp(0.0, 255.0);
            let sample = f64::from(at(x, y));
            assert!((sample - there).abs() <= 0.5 + may_be_off, "{x}, {y} at {place:?}: {sample}, not {there}");
        }
    }
    // No larger than it has to be: it begins and ends with a row and a column of nothing, and next to
    // them there is something.
    let row = |y| (0..width).any(|x| at(x, y) > 0);
    let column = |x| (0..height).any(|y| at(x, y) > 0);
    assert!(row(1) && row(height - 2) && column(1) && column(width - 2), "nothing in two rows, or columns");
}

/// How deep a place is in a rectangle.
fn in_rectangle([left, right]: Point, [below, above]: Point, [x, y]: Point) -> f64 {
    let (across, up) = ((left - x).max(x - right), (below - y).max(y - above));
    if across <= 0.0 && up <= 0.0 { -across.max(up) } else { -across.max(0.0).hypot(up.max(0.0)) }
}

#[test]
fn e2e_a_letter_of_straight_lines_is_as_far_away_as_it_is() {
    // A bar whose edges are on no sample, in typefaces of other sizes: a step is half as large as a unit,
    // or as large as 2.048 units.
    for (em, scale) in [(2048, 0.5), (1000, 1.024), (500, 2.048)] {
        let of = |ends: Point| ends.map(|n| (n / scale) as i16);
        let ([left, right], [below, above]) = (of([90.0, 251.0]), of([-130.0, 700.0]));
        let all = drawn(em, (333.0 / scale) as u32, rectangle([left, right], [below, above]));
        let image = all.at(0);
        assert_eq!((image.character, all.len()), ('a', 1));
        assert!((f64::from(image.advance) - f64::from((333.0 / scale) as u32) * scale).abs() <= 0.5, "{}", image.advance);
        let [across, up] = [[left, right], [below, above]].map(|ends| ends.map(|n| f64::from(n) * scale));
        compare(&image, 1e-9, |place| in_rectangle(across, up, place));
    }

    // What is cut out of a letter is not of it: a ring with a hole, whose outline goes the other way.
    let mut hole = rectangle([300, 500], [300, 600]);
    hole.reverse();
    hole.iter_mut().for_each(|curve| *curve = Curve { from: curve.to, over: curve.to, to: curve.from });
    let all = drawn(1024, 700, [rectangle([100, 700], [100, 800]), hole].concat());
    compare(&all.at(0), 1e-9, |place| {
        let [outer, inner] = [[[100.0, 700.0], [100.0, 800.0]], [[300.0, 500.0], [300.0, 600.0]]].map(|[x, y]| in_rectangle(x, y, place));
        // (Between the two it is as deep as the nearer edge is far away.)
        outer.min(-inner)
    });

    // A space goes on, and there is nothing to be seen of it.
    let space = drawn_as(' ', 1000, 260, vec![]).unwrap();
    let image = space.at(0);
    assert_eq!((image.advance, image.size, image.samples), (266, [0, 0], &[][..]));
    // Nor of outlines that go around nothing: there and back, or around the same place one way and the other.
    let twice = [[100, 0], [100, 500], [300, 500], [300, 0], [100, 0], [300, 0], [300, 500], [100, 500]];
    for outline in [ring(&[[100, 0], [400, 300]]), ring(&twice)] {
        assert_eq!(drawn_as(' ', 1000, 260, outline.clone()).unwrap(), space);
        // That is a space, and no letter. And a letter is no space.
        for (character, outline) in [('a', outline), (' ', rectangle([100, 300], [0, 500]))] {
            let why = drawn_as(character, 1000, 260, outline).unwrap_err();
            assert_eq!(why, format!("{character:?}: a letter that nobody sees, or a space that one does"));
        }
    }
}

#[test]
fn e2e_parts_that_overlap_are_one_letter() {
    // A cross, of two bars and as it is drawn in one go; both bars go round the same way.
    let bars = [rectangle([100, 700], [300, 420]), rectangle([330, 470], [50, 760])].concat();
    let cross = ring(&[
        [100, 300],
        [100, 420],
        [330, 420],
        [330, 760],
        [470, 760],
        [470, 420],
        [700, 420],
        [700, 300],
        [470, 300],
        [470, 50],
        [330, 50],
        [330, 300],
    ]);
    let both = [bars, cross].map(|outline| drawn(1024, 800, outline));
    assert_eq!(both[0], both[1]);
    // As are two that lie next to each other: between them there is no edge.
    let halves = [rectangle([100, 300], [0, 500]), rectangle([300, 640], [0, 500])].concat();
    assert_eq!(drawn(1024, 800, halves), drawn(1024, 800, rectangle([100, 640], [0, 500])));
    // One inside another one, which goes round it the same way, is not to be seen.
    let inside = [rectangle([100, 640], [0, 500]), rectangle([200, 400], [100, 300])].concat();
    assert_eq!(drawn(1024, 800, inside), drawn(1024, 800, rectangle([100, 640], [0, 500])));
    // What an outline goes around is ink, whichever way it goes. (The corner on the right is as high as the
    // middle of the line on the left.)
    let mut arrow = [[100, 0], [100, 400], [300, 400], [400, 200], [300, 0]];
    let one_way = drawn(1024, 800, ring(&arrow));
    arrow.reverse();
    assert_eq!(one_way, drawn(1024, 800, ring(&arrow)));
}

/// Two parts that meet on a line, from `a` to `b` on it and from `c` to `d`, and what they are together, drawn
/// in one go: on the left of the line as far as `wide` goes, and on the right of it as far.
fn assert_that_parts_are_one(em: u32, [a, b, c, d]: [[i16; 2]; 4], wide: [i16; 2], back: bool) {
    let left = |at: [i16; 2]| [at[0] + wide[0], at[1] + wide[1]];
    let right = |at: [i16; 2]| [at[0] - wide[0], at[1] - wide[1]];
    let mut second = [d, right(d), right(c), c];
    if back {
        second.reverse();
    }
    let parts = [ring(&[a, left(a), left(b), b]), ring(&second)].concat();
    let whole = ring(&[a, left(a), left(b), b, d, right(d), right(c), c]);
    let [parts, whole] = [parts, whole].map(|outline| drawn(em, 600, outline));
    let (one, other) = (parts.at(0), whole.at(0));
    let what = format!("{a:?} to {b:?} and {c:?} to {d:?} of {em}");
    assert_eq!((one.from, one.size), (other.from, other.size), "{what}");
    // (Something may be rounded the other way.)
    let off = one.samples.iter().zip(other.samples).map(|(one, other)| one.abs_diff(*other)).max();
    assert!(off <= Some(1), "off by {off:?}: {what}");
}

#[test]
fn e2e_parts_that_meet_on_a_slanting_line_are_one_letter() {
    let mut random = Random(6);
    // The line goes through corners of both, and in most of these typefaces through places of samples: a
    // computer has hardly any of them exactly.
    for em in [1000, 1240, 2000, 3000, 4096] {
        for i in 0..12 {
            let step = em as i64 / 40;
            let way = [random.below(5) - 2, 1 + random.below(3)];
            let on_the_line = |n: i64| way.map(|k| (n * k * step) as i16);
            let (a, c) = (random.below(4), random.below(4));
            let [b, d] = [0; 2].map(|_| a.max(c) + 1 + random.below(4));
            let wide = [-way[1], way[0]].map(|k| (2 * k * step) as i16);
            assert_that_parts_are_one(em, [a, b, c, d].map(on_the_line), wide, i % 2 == 0);
        }
    }
    // And if a corner is not on the line of the other part, but as close to it as a corner can be that is not:
    // less than the thousandth part of a unit. Between them is a gap that nobody sees, or both have it.
    for i in 0..24 {
        let (way, side) = ([500 + random.below(1000), 1001 + random.below(1000)], [1, -1][i % 2]);
        // (If there is such a place at all, there is one before the end of the line.)
        let beside = (0..way[0]).find(|x| (side + way[1] * x).rem_euclid(way[0]) == 0);
        let Some(x) = beside else { continue };
        let [from, to] = [[0, 0], way].map(|at| at.map(|n| n as i16));
        let start = [x, (side + way[1] * x) / way[0]].map(|n| n as i16);
        let end = [start[0] + to[0], start[1] + to[1]];
        assert_that_parts_are_one(4096, [from, to, start, end], [-900, 450], i % 4 < 2);
    }

    // But a gap that is a quarter of a unit wide is one.
    let bars = [[400, 1199], [1200, 2000]];
    let all = drawn(4096, 700, bars.map(|bar| rectangle(bar, [0, 2000])).concat());
    compare(&all.at(0), 1e-9, |place| {
        let [one, other] = bars.map(|bar| in_rectangle(bar.map(|n| 0.25 * f64::from(n)), [0.0, 500.0], place));
        one.max(other)
    });
}

/// How often straight pieces go around a place: by the angles that they are seen in from there.
fn turns(pieces: &[[Point; 2]], at: Point) -> i64 {
    let angle = |[from, to]: &[Point; 2]| {
        let [a, b] = [from, to].map(|end| [end[0] - at[0], end[1] - at[1]]);
        (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1])
    };
    (pieces.iter().map(angle).sum::<f64>() / std::f64::consts::TAU).round() as i64
}

/// As [`compare`], with what outlines say, given as short straight pieces: how far it is to the nearest
/// place on them with ink on one side only, of places that are `APART` from each other.
fn compare_with_outlines(image: &Image, pieces: &[[Point; 2]]) {
    const APART: f64 = 0.5;
    let mut edge: Vec<Point> = Vec::new();
    for piece in pieces {
        let [from, to] = *piece;
        let way = [to[0] - from[0], to[1] - from[1]];
        let long = way[0].hypot(way[1]);
        let count = (long / APART).ceil();
        for i in 0..count as i32 {
            let part = (f64::from(i) + 0.5) / count;
            let at = [from[0] + part * way[0], from[1] + part * way[1]];
            // (Closer to the line than any other one is, but where two of them meet.)
            let aside = [-way[1] / long * 1e-6, way[0] / long * 1e-6];
            let [left, right] = [1.0, -1.0].map(|side| turns(pieces, [at[0] + side * aside[0], at[1] + side * aside[1]]) != 0);
            if left != right {
                edge.push(at);
            }
        }
    }
    assert!(!edge.is_empty());
    // At most half as far as they are apart it is along the outline from the nearest place there to the nearest
    // one of these.
    compare(image, 0.5 * APART, |place| {
        let far = edge.iter().map(|at| (at[0] - place[0]).hypot(at[1] - place[1])).fold(f64::INFINITY, f64::min);
        if turns(pieces, place) != 0 { far } else { -far }
    });
}

#[test]
fn e2e_a_letter_of_curves_is_as_far_away_as_it_is() {
    // The outlines of an o, and of something that nobody would write.
    let round = |[x, y]: [i16; 2], [wide, high]: [i16; 2]| {
        let at = |across: i16, up: i16| [x + across * wide, y + up * high];
        let corner = |over: [i16; 2], from: [i16; 2], to: [i16; 2]| Curve {
            from: at(from[0], from[1]),
            over: at(over[0], over[1]),
            to: at(to[0], to[1]),
        };
        let mut ring = vec![];
        for (from, to) in [([0, 1], [1, 0]), ([1, 0], [0, -1]), ([0, -1], [-1, 0]), ([-1, 0], [0, 1])] {
            ring.push(corner([from[0] + to[0], from[1] + to[1]], from, to));
        }
        ring
    };
    let mut inner = round([300, 280], [150, 190]);
    inner.reverse();
    inner.iter_mut().for_each(|curve| *curve = Curve { from: curve.to, over: curve.over, to: curve.from });
    let o = [round([300, 280], [260, 300]), inner].concat();
    let thorn = vec![
        Curve { from: [40, 20], over: [900, 40], to: [420, 700] },
        Curve { from: [420, 700], over: [400, 80], to: [60, 600] },
        Curve { from: [60, 600], over: [60, 600], to: [40, 20] },
    ];
    for outline in [o, thorn] {
        // Each curve in pieces so short that they are nowhere as far away from it as the hundredth part of
        // a unit.
        let mut pieces = vec![];
        for Curve { from, over, to } in &outline {
            let [a, b, c] = [from, over, to].map(|at| at.map(f64::from));
            let count = if from == over { 1 } else { 128 };
            let at = |i: i32| {
                let t = f64::from(i) / f64::from(count);
                // Straight between two places that go straight along both sides.
                let between = |a: Point, b: Point| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                between(between(a, b), between(b, c))
            };
            pieces.extend((0..count).map(|i| if count == 1 { [a, c] } else { [at(i), at(i + 1)] }));
        }
        let all = drawn(1024, 600, outline);
        compare_with_outlines(&all.at(0), &pieces);
    }
}

#[test]
fn e2e_letters_of_lines_across_each_other_have_the_ink_they_go_around() {
    let mut random = Random(1);
    let mut overlapping = 0;
    for _ in 0..12 {
        let mut outline = vec![];
        for _ in 0..1 + random.below(2) {
            let corners: Vec<[i16; 2]> = (0..3 + random.below(4)).map(|_| [0, 0].map(|_| 40 * random.below(20) as i16 + 13)).collect();
            outline.extend(ring(&corners));
        }
        let pieces: Vec<[Point; 2]> = outline.iter().map(|curve| [curve.from, curve.to].map(|at| at.map(f64::from))).collect();
        let pieces: Vec<[Point; 2]> = pieces.into_iter().filter(|[from, to]| from != to).collect();
        overlapping +=
            u32::from((0..400).any(|i| turns(&pieces, [f64::from(i % 20) * 40.0 + 30.7, f64::from(i / 20) * 40.0 + 30.9]).abs() > 1));
        compare_with_outlines(&drawn(1024, 700, outline).at(0), &pieces);
    }
    assert!(overlapping > 2, "none of them goes around anything twice");
}

#[test]
fn e2e_a_letter_that_no_image_can_hold_is_refused() {
    let one = |em, advance, outline: Vec<Curve>| {
        let ends = outline.len() as u32;
        letters(&Typeface::new(em, vec![('q', advance, ends)], outline).unwrap())
    };
    // Seven times as wide as the type is large, too far away from its place, and one that goes on too far.
    let all = [
        (1000, 500, rectangle([0, 7000], [0, 500])),
        (1000, 500, rectangle([5000, 5200], [0, 500])),
        (1000, 500, rectangle([0, 200], [-5000, -4500])),
        (1000, 65_000, vec![]),
    ];
    for (em, advance, outline) in all {
        let why = one(em, advance, outline).err();
        assert_eq!(why.as_deref(), Some("'q': a letter that is too large for an image"));
    }
    assert!(one(1000, 63_900, rectangle([0, 200], [0, 500])).is_ok());
}

/// How large an image can be, to the sample, and how many pieces a letter can have: what is larger, or has
/// more, is refused before it takes any memory or time to speak of.
#[test]
fn e2e_a_letter_that_would_take_gigabytes_or_hours_is_refused() {
    let one = |em, outline: Vec<Curve>| {
        let ends = outline.len() as u32;
        letters(&Typeface::new(em, vec![('q', 500, ends)], outline).unwrap())
    };
    // It begins at 167.8 units and ends at 6,334.8. The samples at 0 and at 6,502.4, which are 254 steps apart,
    // are so far away from it that they say nothing. Between them are 253 that do, and with one more on each
    // side that makes 255. If it ends a fifth of a unit later, it is one more.
    for (end, fits) in [(31_674, true), (31_675, false)] {
        for letter in [rectangle([839, end], [0, 500]), rectangle([0, 500], [839, end])] {
            let made = one(5120, letter);
            assert_eq!(made.as_ref().is_ok_and(|made| made.at(0).size.contains(&255)), fits, "{end}");
            assert_eq!(made.err().as_deref(), if fits { None } else { Some("'q': a letter that is too large for an image") });
        }
    }
    // 3,000 samples wide, and as high.
    let scope = HeldScope::begin();
    let why = one(100, rectangle([0, 7500], [0, 7500])).unwrap_err();
    assert_eq!(why, "'q': a letter that is too large for an image");
    assert!(scope.peak() < 10_000, "{} bytes", scope.peak());

    // A curve that leans out as far as it can, of the smallest type that there is, is more than 5,000 pieces.
    let [from, over] = [[i16::MIN; 2], [i16::MAX; 2]];
    let scope = HeldScope::begin();
    let why = one(32, vec![Curve { from, over, to: from }; 12]).unwrap_err();
    assert_eq!(why, "'q': a letter of more than 10000 pieces");
    assert!(scope.peak() < 1_500_000, "{} bytes", scope.peak());
    // One line too many, none of which meets another one but at its ends.
    let teeth = |count: i16, high: [i16; 2]| (0..count).map(move |i| [6 * i, high[usize::from(i % 2 == 1)]]);
    let comb: Vec<[i16; 2]> = teeth(5001, [100, 600]).chain(teeth(5000, [-600, -100]).rev()).collect();
    assert_eq!(one(16_384, ring(&comb)).unwrap_err(), "'q': a letter of more than 10000 pieces");
    // Few lines, but each goes through many others.
    let hatched = |count: i16| {
        let across: Vec<[i16; 2]> = (0..count).map(|i| [i * 8, if i % 2 == 0 { 0 } else { 803 }]).collect();
        [ring(&across), ring(&across.iter().map(|[x, y]| [*y, *x]).collect::<Vec<_>>())].concat()
    };
    assert!(one(1024, hatched(60)).is_ok());
    assert_eq!(one(1024, hatched(100)).unwrap_err(), "'q': a letter of more than 10000 pieces");
}

/// The way through a file, whose format the reader's own tests write for themselves.
#[test]
fn e2e_letters_are_read_as_they_were_written() {
    // One of nothing, one below the line and to the left of its place, one far to the right of it and wide, and
    // one whose number needs more than 16 bits.
    let outlines = [
        (' ', 260, vec![]),
        ('a', 65_535, rectangle([-900, -100], [-1200, -300])),
        ('é', 0, rectangle([2500, 6000], [100, 200])),
        ('\u{1d4b3}', 700, [rectangle([100, 700], [100, 800]), rectangle([200, 300], [700, 1000])].concat()),
    ];
    let mut ends = 0;
    let heads = outlines.iter().map(|(character, advance, outline)| {
        ends += outline.len() as u32;
        (*character, *advance, ends)
    });
    let heads = heads.collect();
    let face = Typeface::new(1024, heads, outlines.iter().flat_map(|one| one.2.clone()).collect()).unwrap();
    let made = letters(&face).unwrap();
    assert!(made.at(1).from.iter().all(|at| *at < -10) && made.at(2).from[0] > 80 && made.at(2).size[0] > 127);
    assert_eq!(atlas_gate::letters(&write_letters(&made), 1 << 20), Ok(made));
}
