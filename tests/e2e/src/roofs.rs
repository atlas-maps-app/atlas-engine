//! Buildings with their roofs as formulas in metres, without any faces: what is in them, place by
//! place. The code that makes roofs is judged by this, and shares nothing with it.

use crate::buildings::odd;
use std::f64::consts::PI;

/// A shape of a roof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Flat,
    Skillion,
    Gabled,
    Round,
    Pyramidal,
    Dome,
    Onion,
    Gambrel,
    Saltbox,
    DoubleSaltbox,
}

/// A building: metres to the east, to the north, and above the ground.
#[derive(Clone, Debug)]
pub struct Model {
    /// The way round it, and those round its holes.
    pub rings: Vec<Vec<[f64; 2]>>,
    pub bottom: f64,
    /// Where the roof begins.
    pub eaves: f64,
    pub top: f64,
    pub form: Form,
    /// Where the water runs, if all of the roof looks there or away from it.
    pub to: [f64; 2],
    /// Where the top is, if there is one.
    pub middle: [f64; 2],
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// From where to where a ring reaches in a direction.
pub fn reach(ring: &[[f64; 2]], to: [f64; 2]) -> [f64; 2] {
    let far = ring.iter().map(|p| dot(*p, to));
    [far.clone().fold(f64::INFINITY, f64::min), far.fold(f64::NEG_INFINITY, f64::max)]
}

/// The directions along the smallest rectangle around a ring and across it. All of them are tried,
/// a fiftieth of a degree apart.
pub fn rectangle(ring: &[[f64; 2]]) -> [[f64; 2]; 2] {
    let of = |i: i32| {
        let (sin, cos) = (PI / 9000.0 * f64::from(i)).sin_cos();
        let sides = [[cos, sin], [-sin, cos]];
        let [long, short] = sides.map(|side| reach(ring, side)).map(|[from, to]| to - from);
        (long * short, if long > short { sides } else { [sides[1], sides[0]] })
    };
    (0..4500).map(of).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1
}

/// How much of the smallest rectangle around them is in some rings.
pub fn filled(rings: &[Vec<[f64; 2]>]) -> f64 {
    let area = |ring: &Vec<[f64; 2]>| {
        let next = ring.iter().cycle().skip(1);
        ring.iter().zip(next).map(|(a, b)| 0.5 * (a[0] * b[1] - a[1] * b[0])).sum::<f64>().abs()
    };
    let [long, short] = rectangle(&rings[0]).map(|[x, y]| {
        let far = || rings[0].iter().map(|p| p[0] * x + p[1] * y);
        far().fold(f64::NEG_INFINITY, f64::max) - far().fold(f64::INFINITY, f64::min)
    });
    (area(&rings[0]) - rings[1..].iter().map(area).sum::<f64>()) / (long * short)
}

/// The middle of what is in a ring.
pub fn centroid(ring: &[[f64; 2]]) -> [f64; 2] {
    let (mut all, mut sum) = (0.0, [0.0; 2]);
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        let turn = a[0] * b[1] - a[1] * b[0];
        all += 3.0 * turn;
        sum = [0, 1].map(|k| sum[k] + turn * (a[k] + b[k]));
    }
    sum.map(|sum| sum / all)
}

/// How far an onion is from its middle, level by level: streets.gl's `OnionRoofBuilder.ts` says it
/// at every ninth of its height. (<https://github.com/StrandedKitty/streets-gl>, MIT License,
/// Copyright (c) 2020-2023 StrandedKitty: `docs/port/streets-gl-LICENSE.txt`.)
fn onion(high: f64) -> f64 {
    let at = [1.0, 1.147, 1.176, 1.147, 1.0, 0.765, 0.412, 0.159, 0.035, 0.0];
    let i = (9.0 * high).floor().clamp(0.0, 8.0);
    let (below, above) = (at[i as usize], at[i as usize + 1]);
    below + (above - below) * (9.0 * high - i)
}

impl Model {
    /// How high the roof is above its eaves in a place, as a part of all of it. For those that are
    /// the same from end to end.
    fn across(&self, p: [f64; 2]) -> f64 {
        let [from, to] = reach(&self.rings[0], self.to);
        let x = ((dot(p, self.to) - from) / (to - from)).clamp(0.0, 1.0);
        match self.form {
            Form::Skillion => 1.0 - x,
            Form::Gabled => 1.0 - (2.0 * x - 1.0).abs(),
            Form::Round => (1.0 - (2.0 * x - 1.0).powi(2)).sqrt(),
            // Bent at 0.15 of the way from wall to wall, where it is 0.6 of all of it high.
            Form::Gambrel => {
                let near = 0.5 - (x - 0.5).abs();
                if near < 0.15 { 4.0 * near } else { 0.6 + 0.4 * (near - 0.15) / 0.35 }
            }
            // Its ridge is at 0.3 of the way, and one of its walls goes up to 0.2 of its height.
            Form::Saltbox if x < 0.3 => 0.2 + 0.8 * x / 0.3,
            Form::Saltbox => (1.0 - x) / 0.7,
            Form::DoubleSaltbox => (4.0 * (0.5 - (x - 0.5).abs())).min(1.0),
            _ => 1.0,
        }
    }

    /// Whether a place is in it.
    pub fn holds(&self, [x, y, z]: [f64; 3]) -> bool {
        if z < self.bottom || z > self.top {
            return false;
        }
        let high = ((z - self.eaves) / (self.top - self.eaves).max(1e-9)).max(0.0);
        // Those with a top are at every height as their outline, only smaller.
        let near = match self.form {
            Form::Pyramidal => 1.0 - high,
            Form::Dome => (1.0 - high * high).sqrt(),
            Form::Onion => onion(high),
            _ => return odd(&self.rings, [x, y]) && high <= self.across([x, y]),
        };
        let [mx, my] = self.middle;
        near > 0.0 && odd(&self.rings, [mx + (x - mx) / near, my + (y - my) / near])
    }

    /// Whether a place is in it, if everything that is not farther than `off` from there agrees.
    pub fn surely(&self, [x, y, z]: [f64; 3], off: f64) -> Option<bool> {
        let is_in = self.holds([x, y, z]);
        // At the corners of a cube around it, and in the middles of its edges and faces.
        let step = |i: i32| off * f64::from(i % 3 - 1);
        let mut around = (0..27).map(|i| [x + step(i), y + step(i / 3), z + step(i / 9)]);
        around.all(|p| self.holds(p) == is_in).then_some(is_in)
    }

    /// How far out a place is on the way from the middle to the wall that is seen beyond it: 1 is
    /// at that wall.
    pub fn out(&self, p: [f64; 2]) -> f64 {
        let ring = &self.rings[0];
        let turn = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
        let way = |q: [f64; 2]| [q[0] - self.middle[0], q[1] - self.middle[1]];
        let far = |i: usize| {
            let (a, b, p) = (way(ring[i]), way(ring[(i + 1) % ring.len()]), way(p));
            let wall = [b[0] - a[0], b[1] - a[1]];
            (turn(a, p) >= 0.0 && turn(p, b) >= 0.0).then(|| turn(p, wall) / turn(a, wall))
        };
        (0..ring.len()).find_map(far).unwrap_or(0.0)
    }

    /// How high it is in a place of its outline, for those that are nowhere wider than below.
    pub fn height(&self, p: [f64; 2]) -> f64 {
        let out = self.out(p).min(1.0);
        let part = match self.form {
            Form::Pyramidal => 1.0 - out,
            Form::Dome => (1.0 - out * out).sqrt(),
            _ => self.across(p),
        };
        self.eaves + part * (self.top - self.eaves)
    }
}
