//! Images of letters that say how far it is to the edge of the ink, out of the outlines of a typeface.
//! What an image is: `atlas_text::Letters`.

use atlas_text::{Curve, EDGE, Image, Letter, Letters, STEPS, Typeface, UNITS};

/// In units: to the right, and up.
type Point = [f64; 2];
/// Straight from one place to another one.
type Straight = [Point; 2];

/// No curve is farther away than this, in units, from the straight pieces that it is replaced by.
const OFF: f64 = 0.05;

/// So far beside a piece one looks what is on its sides, in units. A gap between two parts of a letter that
/// is narrower than that is none: nobody sees it.
const BESIDE: f64 = 1e-3;

/// No letter has more pieces than this, once they are cut where they meet: what has to be compared grows
/// with the square of it. (Of all letters of Open Sans it is `‰` that has the most, 823.)
const PIECES: usize = 10_000;

/// From one sample to the next, in units.
const STEP: f64 = UNITS as f64 / STEPS as f64;

/// The letters of a typeface as the engine draws them.
pub fn letters(face: &Typeface) -> Result<Letters, String> {
    let mut images = Vec::new();
    for letter in face.letters() {
        let image = image(&letter, f64::from(face.em())).map_err(|why| format!("{:?}: {why}", letter.character))?;
        images.push((letter.character, image));
    }
    let samples = images.iter().map(|(_, image)| image.samples.len()).sum();
    let mut all = Letters::with_room(images.len(), samples);
    for (character, Drawn { advance, from, size, samples }) in &images {
        let image = Image { character: *character, advance: *advance, from: *from, size: *size, samples };
        all.push(image).map_err(|why| format!("{character:?}: {why}"))?;
    }
    Ok(all)
}

/// [`Image`] with samples of its own.
struct Drawn {
    advance: u16,
    from: [i8; 2],
    size: [u8; 2],
    samples: Vec<u8>,
}

fn image(letter: &Letter, em: f64) -> Result<Drawn, String> {
    let scale = f64::from(UNITS) / em;
    let too_large = "a letter that is too large for an image";
    let advance = u16::try_from((f64::from(letter.advance) * scale).round() as i64).map_err(|_| too_large)?;
    // (With one more than there may be it is refused at once.)
    let pieces: Vec<Straight> = letter.outline.iter().flat_map(|curve| straight(curve, scale)).take(PIECES + 1).collect();
    let edges = edges(&pieces).ok_or_else(|| format!("a letter of more than {PIECES} pieces"))?;
    if edges.is_empty() {
        return Ok(Drawn { advance, from: [0; 2], size: [0; 2], samples: Vec::new() });
    }
    // As far as anything is to be seen of it, and a sample more.
    let ends = [0, 1].map(|k| {
        let along = || edges.iter().flatten().map(|at| at[k]);
        let reach = f64::from(EDGE);
        let ends = [along().fold(f64::INFINITY, f64::min) - reach, along().fold(f64::NEG_INFINITY, f64::max) + reach];
        [(ends[0] / STEP).floor() as i64, (ends[1] / STEP).ceil() as i64]
    });
    // (Of these rows and columns no more than one is left out at each end, below.)
    if ends.iter().any(|[from, to]| to - from >= i64::from(u8::MAX) + 2) {
        return Err(too_large.into());
    }
    let sample = |x: i64, y: i64| {
        let at = [x, y].map(|n| n as f64 * STEP);
        let far = edges.iter().map(|edge| nearest(edge, at).1).fold(f64::INFINITY, f64::min).sqrt();
        // (Where two parts of the letter meet on a line through this very place, rounding would say whether
        // it is in one of them, in both or in none. Beside it there is no doubt, if the way there is not
        // along the line: it is as steep as the golden section, and hardly any line is.)
        let deep = if in_ink(&pieces, [at[0] + BESIDE, at[1] + 0.618 * BESIDE]) { far } else { -far };
        (f64::from(EDGE) + deep).round().clamp(0.0, 255.0) as u8
    };
    let rows: Vec<Vec<u8>> = (ends[1][0]..=ends[1][1]).map(|y| (ends[0][0]..=ends[0][1]).map(|x| sample(x, y)).collect()).collect();
    // Rows and columns of nothing but 0 are left out, but for one on each side.
    let ink = |row: &Vec<u8>| row.iter().any(|sample| *sample > 0);
    let above = rows.iter().position(ink).ok_or("a letter that nobody sees")?;
    let below = rows.iter().rposition(ink).unwrap_or(above);
    let column = |x: &usize| rows.iter().any(|row| row[*x] > 0);
    let left = (0..rows[0].len()).find(column).unwrap_or(0);
    let right = (0..rows[0].len()).rfind(column).unwrap_or(left);
    if left == 0 || above == 0 {
        return Err("a letter that reaches further than it can".into());
    }
    let samples: Vec<u8> = rows[above - 1..=below + 1].iter().flat_map(|row| &row[left - 1..=right + 1]).copied().collect();
    let place = |first: i64, left_out: usize| i8::try_from(first + left_out as i64 - 1).map_err(|_| too_large);
    let from = [place(ends[0][0], left)?, place(ends[1][0], above)?];
    let count = |first: usize, last: usize| u8::try_from(last - first + 3).map_err(|_| too_large);
    let size = [count(left, right)?, count(above, below)?];
    Ok(Drawn { advance, from, size, samples })
}

/// A curve in straight pieces, one of them if it is straight. (Not one at all if it goes nowhere.)
fn straight(curve: &Curve, scale: f64) -> Vec<Straight> {
    let [a, b, c] = [curve.from, curve.over, curve.to].map(|at| at.map(|n| f64::from(n) * scale));
    // It is farthest away from a straight line in its middle: by a quarter of this. With twice as many
    // pieces it is a quarter as far.
    let bend = [0, 1].map(|k| a[k] - 2.0 * b[k] + c[k]);
    let off = 0.25 * (bend[0] * bend[0] + bend[1] * bend[1]).sqrt();
    // (A line is one whose middle is its beginning. Its bend is its length, but it goes the same way.)
    let count = if curve.over == curve.from { 1 } else { (off / OFF).sqrt().ceil().max(1.0) as u32 };
    let at = |i: u32| {
        if i == count {
            return c;
        }
        let t = f64::from(i) / f64::from(count);
        [0, 1].map(|k| (1.0 - t) * (1.0 - t) * a[k] + 2.0 * t * (1.0 - t) * b[k] + t * t * c[k])
    };
    (0..count).map(|i| [at(i), at(i + 1)]).filter(|[from, to]| from != to).collect()
}

/// What of the outlines is an edge of the ink: what has ink on one side only. The parts that a typeface
/// puts a letter together of may overlap, as C and its cedilla do. `None` if there are more than [`PIECES`]
/// between the places where they meet.
fn edges(pieces: &[Straight]) -> Option<Vec<Straight>> {
    if pieces.len() > PIECES {
        return None;
    }
    let (mut edges, mut count) = (Vec::new(), 0);
    for piece in pieces {
        let [from, to] = *piece;
        let met = pieces.iter().flat_map(|other| [crossing(piece, other), passing(piece, other[0])]);
        let mut cuts: Vec<f64> = met.flatten().chain([0.0, 1.0]).collect();
        cuts.sort_by(f64::total_cmp);
        let at = |t: f64| [0, 1].map(|k| from[k] + t * (to[k] - from[k]));
        for part in cuts.windows(2).map(|two| [at(two[0]), at(two[1])]).filter(|[from, to]| from != to) {
            count += 1;
            if count > PIECES {
                return None;
            }
            let [left, right] = sides(&part).map(|side| in_ink(pieces, side));
            if left != right {
                edges.push(part);
            }
        }
    }
    Some(edges)
}

/// Which part of the way along a piece is the nearest to a place, and how far that is away, squared.
fn nearest([from, to]: &Straight, at: Point) -> (f64, f64) {
    let (along, there) = ([to[0] - from[0], to[1] - from[1]], [at[0] - from[0], at[1] - from[1]]);
    let t = (along[0] * there[0] + along[1] * there[1]) / (along[0] * along[0] + along[1] * along[1]);
    let t = t.clamp(0.0, 1.0);
    let off = [there[0] - t * along[0], there[1] - t * along[1]];
    (t, off[0] * off[0] + off[1] * off[1])
}

/// Whether there is ink at a place: whether the outlines go around it more often one way than the other.
fn in_ink(pieces: &[Straight], at: Point) -> bool {
    let turns = |[from, to]: &Straight| {
        let up = from[1] <= at[1] && at[1] < to[1];
        let down = to[1] <= at[1] && at[1] < from[1];
        if !up && !down || turn(*from, *to, at) >= 0.0 && down || turn(*from, *to, at) <= 0.0 && up {
            return 0;
        }
        if up { 1 } else { -1 }
    };
    pieces.iter().map(turns).sum::<i32>() != 0
}

/// Above 0 if one has to turn left on the way from `a` to `b` to get to `c`.
fn turn(a: Point, b: Point, c: Point) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// A place on each side of a piece, beside its middle.
fn sides([from, to]: &Straight) -> [Point; 2] {
    let along = [to[0] - from[0], to[1] - from[1]];
    let long = (along[0] * along[0] + along[1] * along[1]).sqrt();
    let aside = [-along[1], along[0]].map(|n| n / long * BESIDE);
    [1.0, -1.0].map(|side| [0, 1].map(|k| 0.5 * (from[k] + to[k]) + side * aside[k]))
}

/// Which part of the way along a piece another one goes through it.
fn crossing([a, b]: &Straight, [c, d]: &Straight) -> Option<f64> {
    let (from, to) = (turn(*c, *d, *a), turn(*c, *d, *b));
    (from * to < 0.0 && turn(*a, *b, *c) * turn(*a, *b, *d) < 0.0).then(|| from / (from - to))
}

/// Which part of the way along a piece it passes a corner, if that is on it, or so close that one looks past
/// it: from there on something else may be on that side.
fn passing(piece: &Straight, corner: Point) -> Option<f64> {
    let (t, squared) = nearest(piece, corner);
    (squared < BESIDE * BESIDE).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each piece is as close to its curve as is said, and there are no more of them than that takes.
    #[test]
    fn curves_have_as_many_pieces_as_they_need() {
        let mut counts = Vec::new();
        for i in 0..300 {
            // From anywhere to anywhere, and round about.
            let [from, over, to] = [[31, 77], [113, 59], [47, 101]].map(|by| by.map(|by| (i * by % 1000 - 400) as i16));
            let scale = [0.25, 0.512, 2.0][i as usize % 3];
            let pieces = straight(&Curve { from, over, to }, scale);
            let count = pieces.len() as f64;
            for (j, [begin, end]) in pieces.iter().enumerate() {
                // Where the curve is in the middle of the piece: between places between its places.
                let part = (j as f64 + 0.5) / count;
                let between = |a: Point, b: Point| [0, 1].map(|k| a[k] + part * (b[k] - a[k]));
                let [a, b, c] = [from, over, to].map(|at| at.map(|n| f64::from(n) * scale));
                let at = between(between(a, b), between(b, c));
                let far = (at[0] - 0.5 * (begin[0] + end[0])).hypot(at[1] - 0.5 * (begin[1] + end[1]));
                assert!(far <= OFF * 1.000_001, "{from:?} {over:?} {to:?}: {far} units away");
                // With one piece less it would be too far away.
                let farther = far * (count / (count - 1.0)).powi(2);
                assert!(count == 1.0 || farther > OFF * 0.999_999, "{from:?} {over:?} {to:?}: {count} pieces, only {far} units away");
            }
            counts.push(pieces.len());
        }
        assert!(counts.iter().min() < Some(&12) && counts.iter().max() > Some(&80), "{counts:?}");
    }
}
