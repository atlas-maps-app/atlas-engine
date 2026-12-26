//! Draws shapes as pixels: each pixel is asked at 64 places, or at 256 in a small picture.
//!
//! At each place the shapes lie on each other as Android and browsers lay them: what can be seen through mixes the numbers
//! that colours are written with. The places of a pixel are mixed as light is, for that is what the eye does with an edge.
//! Where a paint goes from one colour to another, all places of a pixel have the one in its middle.

use super::{Paint, Shape};
use std::f64::consts::{PI, TAU};

type Point = [f64; 2];

/// Red, green, blue, and how much of the pixel there is, 8 bits each.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub size: usize,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// How many of its pixels are other ones in another picture, by more than so many steps of 255. From 0 to 1, and 1 if that is of
    /// another size.
    pub fn apart(&self, other: &Self, steps: u8) -> f64 {
        let is_other = |(a, b): &(&[u8], &[u8])| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > steps);
        let others = self.rgba.chunks(4).zip(other.rgba.chunks(4)).filter(is_other).count();
        if self.size == other.size { others as f64 / (self.size * self.size) as f64 } else { 1.0 }
    }
}

/// Draws the square whose upper left corner is at `from` and that is `side` wide, and of it only what is in `mask`.
pub fn draw(shapes: &[Shape], mask: Option<&Shape>, from: f64, side: f64, size: usize) -> Result<Picture, String> {
    assert!(shapes.len() < 32, "a bit for each of them");
    let fine = if size > 256 { 8 } else { 16 };
    let all = shapes.iter().chain(mask).map(outline).collect::<Result<Vec<_>, _>>()?;
    let only = if mask.is_some() { 1u32 << shapes.len() } else { 0 };
    let (samples, step) = (size * fine, side / (size * fine) as f64);
    let mut rgba = Vec::with_capacity(4 * size * size);
    for y in 0..size {
        // Light of three colours, and how many places there are to it.
        let mut sums = vec![[0.0f64; 4]; size];
        // What was last seen in each pixel, and which shapes that was: most have the same ones everywhere.
        let mut last = vec![(0u32, [0.0f64; 4]); size];
        for row in 0..fine {
            // Which shapes are at each place.
            let mut there = vec![0u32; samples];
            let level = from + (((y * fine + row) as f64) + 0.5) * step;
            for (i, edges) in all.iter().enumerate() {
                for [left, right] in inside(edges, level) {
                    let place = |x: f64| ((x - from) / step - 0.5).ceil().clamp(0.0, samples as f64) as usize;
                    let (left, right) = (place(left), place(right));
                    there[left..right.max(left)].iter_mut().for_each(|which| *which |= 1 << i);
                }
            }
            for (x, places) in there.chunks(fine).enumerate() {
                for &which in places.iter().filter(|&which| which & only == only) {
                    if last[x].0 != which {
                        let middle = [x, y].map(|pixel| from + (pixel as f64 + 0.5) * side / size as f64);
                        last[x] = (which, seen(shapes, which, middle));
                    }
                    (0..4).for_each(|i| sums[x][i] += last[x].1[i]);
                }
            }
        }
        for [red, green, blue, count] in sums {
            let part = |sum: f64| (written(sum / count.max(1e-9)) * 255.0).round() as u8;
            rgba.extend([part(red), part(green), part(blue), (count / (fine * fine) as f64 * 255.0).round() as u8]);
        }
    }
    Ok(Picture { size, rgba })
}

/// The light that comes from a place where these shapes are, times how much is there at all.
fn seen(shapes: &[Shape], which: u32, at: Point) -> [f64; 4] {
    let mut mixed = [0.0; 4];
    for shape in shapes.iter().enumerate().filter(|(i, _)| which >> i & 1 == 1).map(|(_, shape)| shape) {
        let own = shape.paint.at(at);
        mixed = [0, 1, 2, 3].map(|i| own[i] + mixed[i] * (1.0 - own[3]));
    }
    let [red, green, blue, there] = mixed;
    let [red, green, blue] = [red, green, blue].map(|mixed| if there > 0.0 { light(mixed / there) * there } else { 0.0 });
    [red, green, blue, there]
}

impl Paint {
    /// Red, green and blue times how much it hides, and how much that is: from 0 to 1. It is these numbers that go evenly from one
    /// colour to the next, as Android has them. So of a colour that hides nothing, nothing shines through beside it.
    fn at(&self, [x, y]: Point) -> [f64; 4] {
        let numbers = |colour: u32| {
            let [hides, red, green, blue] = colour.to_be_bytes().map(|number| f64::from(number) / 255.0);
            [red * hides, green * hides, blue * hides, hides]
        };
        let (along, stops) = match self {
            Paint::Flat(colour) => return numbers(*colour),
            Paint::Linear([from, to], stops) => {
                let way = [to[0] - from[0], to[1] - from[1]];
                (((x - from[0]) * way[0] + (y - from[1]) * way[1]) / (way[0] * way[0] + way[1] * way[1]), stops)
            }
            Paint::Radial(middle, radius, stops) => ((x - middle[0]).hypot(y - middle[1]) / radius, stops),
        };
        let next = stops.iter().position(|stop| stop.0 > along).unwrap_or(stops.len());
        // (Before the first one and behind the last one it stays as it is there.)
        let [a, b] = [next.saturating_sub(1), next.min(stops.len() - 1)].map(|i| stops[i]);
        let part = if a.0 < b.0 { (along - a.0) / (b.0 - a.0) } else { 0.0 };
        let [a, b] = [a.1, b.1].map(numbers);
        [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * part)
    }
}

/// How much light a number of sRGB stands for (IEC 61966-2-1), and the other way round.
pub fn light(number: f64) -> f64 {
    if number <= 0.04045 { number / 12.92 } else { ((number + 0.055) / 1.055).powf(2.4) }
}

fn written(light: f64) -> f64 {
    if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 }
}

/// From where to where a row is inside of an outline: where that has gone around it more often one way than the other.
fn inside(edges: &[[Point; 2]], level: f64) -> Vec<[f64; 2]> {
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for [[ax, ay], [bx, by]] in edges {
        if (*ay <= level) != (*by <= level) {
            crossings.push((ax + (level - ay) / (by - ay) * (bx - ax), if ay < by { 1 } else { -1 }));
        }
    }
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut around = 0;
    let mut found = Vec::new();
    for pair in crossings.windows(2) {
        around += pair[0].1;
        if around != 0 {
            found.push([pair[0].0, pair[1].0]);
        }
    }
    found
}

/// The edges of what is painted. A line becomes an area: a rectangle for each piece of it, and a slice of a circle where two meet
/// and at a round end. They all go around the same way, so that nothing is left out where they lie on each other.
fn outline(shape: &Shape) -> Result<Vec<[Point; 2]>, String> {
    let closed = |corners: &[Point]| (0..corners.len()).map(|i| [corners[i], corners[(i + 1) % corners.len()]]).collect::<Vec<_>>();
    let ways = ways(&shape.path)?;
    let Some(line) = shape.line else { return Ok(ways.iter().flat_map(|way| closed(way)).collect()) };
    let half = line.width / 2.0;
    let mut edges = Vec::new();
    for way in ways {
        let pieces: Vec<[Point; 2]> = way.windows(2).map(|pair| [pair[0], pair[1]]).filter(|[a, b]| a != b).collect();
        let ahead = |[a, b]: [Point; 2]| (b[1] - a[1]).atan2(b[0] - a[0]);
        let around = |[x, y]: Point, angle: f64| [x + half * angle.cos(), y + half * angle.sin()];
        let mut slice = |at: Point, from: f64, turn: f64| {
            let steps = (turn.abs() / 0.05).ceil();
            let bow: Vec<Point> = (0..=steps as usize).map(|i| around(at, from + turn * i as f64 / steps.max(1.0))).collect();
            let corners: Vec<Point> = std::iter::once(at).chain(bow).collect();
            edges.extend(closed(&if turn < 0.0 { corners.into_iter().rev().collect::<Vec<_>>() } else { corners }));
        };
        for (i, &piece) in pieces.iter().enumerate() {
            let [a, b] = piece;
            let angle = ahead(piece);
            if let Some(&next) = pieces.get(i + 1) {
                let turn = (ahead(next) - angle + PI).rem_euclid(TAU) - PI;
                slice(b, angle - turn.signum() * PI / 2.0, turn);
            }
            if line.is_round && i == 0 {
                slice(a, angle + PI / 2.0, PI);
            }
            if line.is_round && i + 1 == pieces.len() {
                slice(b, angle - PI / 2.0, PI);
            }
        }
        for piece in pieces {
            let ([a, b], angle) = (piece, ahead(piece));
            let [left, right] = [angle - PI / 2.0, angle + PI / 2.0];
            edges.extend(closed(&[around(a, left), around(b, left), around(b, right), around(a, right)]));
        }
    }
    Ok(edges)
}

/// The same path, so far to the right and down.
pub fn moved(path: &str, [right, down]: Point) -> Result<String, String> {
    let mut out = String::new();
    for (own, mut numbers) in words(path)? {
        // The last two numbers behind each letter are a place.
        if let [.., x, y] = &mut numbers[..] {
            (*x, *y) = (*x + right, *y + down);
        }
        let short = |number: &f64| ((number * 1000.0).round() / 1000.0).to_string();
        out += &format!("{}{}", &own[..1], numbers.iter().map(short).collect::<Vec<_>>().join(","));
    }
    Ok(out)
}

fn wrong(what: &str) -> String {
    format!("icon: \"{what}\" is no part of a path")
}

/// Each letter of a path with what is behind it, as it is written and as numbers.
fn words(path: &str) -> Result<Vec<(&str, Vec<f64>)>, String> {
    if !path.is_ascii() {
        return Err(wrong(path));
    }
    let mut words = Vec::new();
    let mut rest = path;
    while !rest.is_empty() {
        let end = rest[1..].find(|c: char| c.is_ascii_alphabetic()).map_or(rest.len(), |at| at + 1);
        let (own, next) = rest.split_at(end);
        let numbers = own[1..].split([',', ' ']).filter(|number| !number.is_empty()).map(str::parse::<f64>);
        words.push((own, numbers.collect::<Result<_, _>>().map_err(|_| wrong(own))?));
        rest = next;
    }
    Ok(words)
}

/// The corners along a path in the words of SVG, of which there are four here, all with places and not with steps: `M` to begin
/// somewhere, `L` for a straight line, `A` for a part of an ellipse, and `Z` to go back to the beginning.
fn ways(path: &str) -> Result<Vec<Vec<Point>>, String> {
    let mut ways: Vec<Vec<Point>> = Vec::new();
    for (own, numbers) in words(path)? {
        match (&own[..1], &numbers[..], ways.last_mut()) {
            ("M", &[x, y], _) => ways.push(vec![[x, y]]),
            ("L", &[x, y], Some(way)) => way.push([x, y]),
            ("A", &[wide, high, tilt, is_long, is_clockwise, x, y], Some(way)) => {
                let from = way[way.len() - 1];
                way.extend(bow(from, [x, y], [wide, high], tilt.to_radians(), is_long != 0.0, is_clockwise != 0.0));
            }
            ("Z", &[], Some(way)) => way.push(way[0]),
            _ => return Err(wrong(own)),
        }
    }
    Ok(ways)
}

/// A part of an ellipse as many short straight lines, less than 0.001 beside it.
/// (How it is found from its two ends: SVG 2, appendix B.2.4.)
fn bow(from: Point, to: Point, [wide, high]: Point, tilt: f64, is_long: bool, is_clockwise: bool) -> Vec<Point> {
    let (sin, cos) = tilt.sin_cos();
    // In here the ellipse is a circle of 1.
    let to_circle = |[x, y]: Point| [(x * cos + y * sin) / wide, (y * cos - x * sin) / high];
    let [a, b] = [from, to].map(to_circle);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let apart = dx.hypot(dy);
    if apart == 0.0 {
        return Vec::new();
    }
    // (Rounded numbers may be a little too far apart for it. Then it is half of a larger one.)
    let grown = (apart / 2.0).max(1.0);
    let back = (grown * grown - apart * apart / 4.0).max(0.0).sqrt() / apart * if is_long == is_clockwise { -1.0 } else { 1.0 };
    let middle = [(a[0] + b[0]) / 2.0 - back * dy, (a[1] + b[1]) / 2.0 + back * dx];
    let angle = |p: Point| (p[1] - middle[1]).atan2(p[0] - middle[0]);
    let turn = if is_clockwise { (angle(b) - angle(a)).rem_euclid(TAU) } else { -(angle(a) - angle(b)).rem_euclid(TAU) };
    let steps = (turn.abs() / (0.008 / (wide.max(high) * grown)).sqrt()).ceil().max(1.0);
    let along = |i: usize| {
        let (sin_here, cos_here) = (angle(a) + turn * i as f64 / steps).sin_cos();
        let [x, y] = [wide * (middle[0] + grown * cos_here), high * (middle[1] + grown * sin_here)];
        [x * cos - y * sin, x * sin + y * cos]
    };
    (1..steps as usize).map(along).chain([to]).collect()
}
