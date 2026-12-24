//! How high a roof is that goes up from every wall with the same slope, place by place, by rules
//! that know nothing of waves, nodes or faces. The code that makes such roofs is judged by them,
//! and shares nothing with them. A slope of 1 is meant: as high as it is far from the wall below.
//!
//! * On an outline of right angles that is how far the nearest wall is, measured in squares
//!   ([`Squares`]).
//! * On any other one it is the height of the lowest of some slabs ([`Slabs`]): one goes up from each
//!   wall, and two from the way of each motorcycle that starts in a corner that looks inwards. That is
//!   a theorem of S.-W. Cheng and A. Vigneron, "Motorcycle graphs and straight skeletons", 2007.

type Vec2 = [f64; 2];

fn dot(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn less(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

/// A place that is so far from another one in some direction.
fn beyond(p: Vec2, way: Vec2, far: f64) -> Vec2 {
    [p[0] + far * way[0], p[1] + far * way[1]]
}

/// The walls of an outline, from corner to corner, with the inside on the left. The first ring goes
/// round it, and the others round its holes.
fn walls(rings: &[Vec<Vec2>]) -> Vec<Vec<[Vec2; 2]>> {
    let turned = |(i, ring): (usize, &Vec<Vec2>)| {
        let next = |k: usize| ring[(k + 1) % ring.len()];
        let area: f64 = (0..ring.len()).map(|k| cross(less(ring[k], ring[0]), less(next(k), ring[0]))).sum();
        let walls = (0..ring.len()).map(|k| [ring[k], next(k)]);
        if (area > 0.0) == (i == 0) { walls.collect() } else { walls.rev().map(|[a, b]| [b, a]).collect() }
    };
    rings.iter().enumerate().map(turned).collect()
}

/// The direction of a wall, with a length of 1, and that to its left.
fn directions([a, b]: [Vec2; 2]) -> [Vec2; 2] {
    let way = less(b, a);
    let [x, y] = way.map(|at| at / way[0].hypot(way[1]));
    [[x, y], [-y, x]]
}

/// The distance in squares from the walls of an outline of right angles, and how high above the
/// others the roof begins at each wall.
pub struct Squares {
    walls: Vec<[Vec2; 2]>,
    /// Whether both corners of a wall look outwards.
    outwards: Vec<bool>,
    pub raised: Vec<f64>,
}

/// A wall at which one ridge ends.
#[derive(Clone, Copy, Debug)]
pub struct End {
    pub wall: usize,
    pub middle: Vec2,
    /// Where it looks from outside.
    pub out: Vec2,
    pub long: f64,
}

impl Squares {
    pub fn of(rings: &[Vec<Vec2>]) -> Self {
        let walls = walls(rings);
        let turns = |[a, b]: [Vec2; 2], [c, d]: [Vec2; 2]| cross(less(b, a), less(d, c)) > 0.0;
        let both = |ring: &Vec<[Vec2; 2]>| {
            let n = ring.len();
            (0..n).map(|i| turns(ring[(i + n - 1) % n], ring[i]) && turns(ring[i], ring[(i + 1) % n])).collect::<Vec<_>>()
        };
        Self { outwards: walls.iter().flat_map(both).collect(), raised: vec![0.0; walls.concat().len()], walls: walls.concat() }
    }

    pub fn far(&self, p: Vec2) -> f64 {
        let far = self.walls.iter().zip(&self.raised).map(|(wall, raised)| {
            let [along, inward] = directions(*wall);
            let [from, to] = wall.map(|end| less(p, end));
            // How far before its beginning it is, or after its end, and how far away from its line.
            let beside = (-dot(from, along)).max(dot(to, along));
            raised + beside.max(dot(from, inward).abs())
        });
        far.fold(f64::INFINITY, f64::min)
    }

    /// Where ridges end: at walls between two corners that look outwards, if the slope above the
    /// wall goes at least 0.9 times as high as half of the wall is long (it goes all of that if
    /// nothing is near), and if a tenth of that length farther in than its top the roof is still
    /// nearly as high. Of two such walls that have a corner in common only the longer one counts.
    /// `None` if some centimetres would decide one of these things.
    ///
    /// These numbers (0.9, 0.1 and 0.3) are those of the code that is judged here. So this proves that
    /// it does what `docs/parts/buildings.md` says, by a way of its own to find out how high the roof
    /// is, but not that somebody would build a gable there. Nothing here knows that.
    pub fn ends(&self) -> Option<Vec<End>> {
        let mut ends: Vec<End> = Vec::new();
        for (wall, two) in self.walls.iter().enumerate().filter(|(wall, _)| self.outwards[*wall]) {
            let [along, inward] = directions(*two);
            let long = dot(less(two[1], two[0]), along);
            let far = |[x, y]: Vec2| self.far(beyond(beyond(two[0], along, x), inward, y));
            // How high the slope goes in a place along the wall, if it goes up so far at all.
            let least = 0.45 * long - 0.04;
            let slope = |x: f64| {
                let is_there = |y: f64| far([x, y]) > y - 1e-9;
                let (mut low, mut high) = (least, 0.5 * long + 1e-6);
                while is_there(least) && high - low > 1e-4 {
                    let middle = 0.5 * (low + high);
                    *(if is_there(middle) { &mut low } else { &mut high }) = middle;
                }
                [x, low]
            };
            // (It is nowhere higher than far from the ends of the wall. So its top is near the
            // middle.)
            let slopes: Vec<Vec2> = (0..=200).map(|i| slope(least + (long - 2.0 * least) * f64::from(i) / 200.0 + 1e-4)).collect();
            let top = slopes.iter().map(|at| at[1]).fold(0.0, f64::max);
            if top <= least {
                continue;
            }
            let tops = slopes.into_iter().filter(|at| at[1] > top - 0.002 * long);
            let level = |[x, y]: Vec2| [0.07, 0.1, 0.13].map(|on| y - far([x, y + on * long]) <= 0.3 * on * long);
            let level: Vec<[bool; 3]> = tops.map(level).collect();
            if top > 0.45 * long + 0.04 && level.contains(&[true; 3]) {
                ends.push(End { wall, middle: beyond(two[0], along, 0.5 * long), out: inward.map(|at| -at), long });
            } else if level.iter().any(|at| *at != [false; 3]) {
                return None;
            }
        }
        let touch = |a: &End, b: &End| self.walls[a.wall][1] == self.walls[b.wall][0] || self.walls[a.wall][0] == self.walls[b.wall][1];
        let beside = |end: &End| ends.iter().filter(|other| touch(end, other)).map(|other| other.long / end.long).fold(0.0, f64::max);
        if ends.iter().any(|end| (beside(end) - 1.0).abs() < 0.01) {
            return None;
        }
        Some(ends.iter().filter(|end| beside(end) < 1.0).copied().collect())
    }
}

/// Something that goes up with a slope of 1 to one side of a line, from a part of that line only.
struct Slab {
    /// The part of the line. (The way of a motorcycle goes up as well: it is as high as it is far
    /// from the line.)
    from: Vec2,
    to: Vec2,
    /// The wall that the line goes on.
    wall: [Vec2; 2],
}

/// The lowest of all slabs.
pub struct Slabs(Vec<Slab>);

/// What starts in a corner that looks inwards, as fast as the place moves in which the walls there
/// meet, and leaves a track that nobody crosses.
struct Motorcycle {
    from: Vec2,
    speed: Vec2,
    walls: [[Vec2; 2]; 2],
    end: f64,
}

impl Slabs {
    /// `None` if two motorcycles come to a place at nearly the same time: `apart` says how nearly.
    /// Then a small change of the outline makes another roof.
    pub fn of(rings: &[Vec<Vec2>], apart: f64) -> Option<Self> {
        let rings = walls(rings);
        let mut slabs = Vec::new();
        let mut motorcycles = Vec::new();
        for ring in &rings {
            for (i, wall) in ring.iter().enumerate() {
                slabs.push(Slab { from: wall[0], to: wall[1], wall: *wall });
                let before = ring[(i + ring.len() - 1) % ring.len()];
                let [a, b] = [before, *wall].map(|wall| directions(wall)[1]);
                let sin = cross(a, b);
                if sin < 0.0 {
                    // It is as far from both walls at any time.
                    let speed = [(b[1] - a[1]) / sin, (a[0] - b[0]) / sin];
                    motorcycles.push(Motorcycle { from: wall[0], speed, walls: [before, *wall], end: f64::INFINITY });
                }
            }
        }
        // It ends at a wall, or at the track of one that has been there before.
        for one in &mut motorcycles {
            for wall in rings.iter().flatten() {
                let (way, from) = (less(wall[1], wall[0]), less(wall[0], one.from));
                let turn = cross(one.speed, way);
                let [time, part] = [cross(from, way) / turn, cross(from, one.speed) / turn];
                if time > 1e-9 && (-1e-9..=1.0 + 1e-9).contains(&part) {
                    one.end = one.end.min(time);
                }
            }
        }
        let mut meetings = Vec::new();
        for (i, one) in motorcycles.iter().enumerate() {
            for (j, other) in motorcycles.iter().enumerate().filter(|(j, _)| *j != i) {
                let (turn, from) = (cross(one.speed, other.speed), less(other.from, one.from));
                let [time, before] = [cross(from, other.speed) / turn, cross(from, one.speed) / turn];
                if before >= 0.0 && time >= before {
                    meetings.push((time, before, i, j));
                }
            }
        }
        meetings.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (time, before, i, j) in meetings {
            if motorcycles[i].end >= time - apart && motorcycles[j].end >= before - apart {
                if time - before < apart {
                    return None;
                }
                if motorcycles[i].end >= time && motorcycles[j].end >= before {
                    motorcycles[i].end = time;
                }
            }
        }
        for Motorcycle { from, speed, walls, end } in motorcycles {
            slabs.extend(walls.map(|wall| Slab { from, to: beyond(from, speed, end), wall }));
        }
        Some(Self(slabs))
    }

    pub fn far(&self, p: Vec2) -> f64 {
        let high = self.0.iter().filter_map(|Slab { from, to, wall }| {
            // Along the wall, and away from it.
            let [q, from, to] = [p, *from, *to].map(|p| directions(*wall).map(|way| dot(less(p, wall[0]), way)));
            let part = (q[0] - from[0]) / (to[0] - from[0]);
            let is_above = (-1e-9..=1.0 + 1e-9).contains(&part) && q[1] >= from[1] + part * (to[1] - from[1]) - 1e-9;
            is_above.then_some(q[1])
        });
        high.fold(f64::INFINITY, f64::min)
    }
}

/// How far the place is that is farthest from all walls: the best of many, and from there on always
/// to a better one that is near.
pub fn deepest(rings: &[Vec<Vec2>], far: impl Fn(Vec2) -> f64) -> f64 {
    let reach = |axis: usize, most: f64| most * rings[0].iter().map(|p| most * p[axis]).fold(f64::NEG_INFINITY, f64::max);
    let ([west, east], [south, north]) = ([-1.0, 1.0].map(|most| reach(0, most)), [-1.0, 1.0].map(|most| reach(1, most)));
    let is_in = |p: Vec2| crate::buildings::odd(rings, p);
    let place = |i: i32| [west + (east - west) * f64::from(i % 60) / 60.0, south + (north - south) * f64::from(i / 60) / 60.0];
    let mut all: Vec<(f64, Vec2)> = (0..3600).map(place).filter(|p| is_in(*p)).map(|p| (far(p), p)).collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all.truncate(12);
    let climb = |&(mut high, mut p): &(f64, Vec2)| {
        let mut step = (east - west).max(north - south) / 60.0;
        while step > 1e-6 {
            let around =
                (0..32).map(|i| (std::f64::consts::TAU * f64::from(i) / 32.0).sin_cos()).map(|(sin, cos)| beyond(p, [cos, sin], step));
            let best = around.filter(|q| is_in(*q)).map(|q| (far(q), q)).max_by(|a, b| a.0.total_cmp(&b.0));
            match best {
                Some((higher, q)) if higher > high => (high, p) = (higher, q),
                _ => step *= 0.6,
            }
        }
        high
    };
    all.iter().map(climb).fold(0.0, f64::max)
}

/// How high a roof with a bend is, as a part of all of it, if it would be so high without one.
pub fn bent(part: f64, [at, up]: [f64; 2]) -> f64 {
    if part < at { part * up / at } else { 1.0 - (1.0 - part) * (1.0 - up) / (1.0 - at) }
}
