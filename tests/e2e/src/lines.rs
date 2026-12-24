//! Lines for the tests: those that ship, some that nobody has ever drawn, and an independent
//! answer to the question how much of a pixel they cover.
//!
//! [`Courses`] knows where lines are on the Earth and when each of them begins to be seen, and
//! nothing else: no levels, no triangles, no GPU. It asks the ground that a pixel shows, at 64
//! places, how far it is from there to the next line.

use crate::land::{Pixels, World, exposure_of_its_own, land_frame, lit};
use crate::light_of;
use crate::reference::screen_ray;
use crate::{Rng, Shot, source};
use atlas_assembler::Kind;
use atlas_camera::Camera;
use atlas_engine::{Engine, Settings};
use atlas_frame::{Features, Frame, Line, OutputMode, View};
use atlas_geo::cube::{FACES, Tile, axes, to_unit};
use atlas_geo::mosaic::STEPS;
use atlas_geo::strokes::{Builder, FARTHEST, Size, Strokes};
use atlas_geo::{Geodetic, Lines, Place, WGS84_A, WGS84_B, ecef_to_geodetic, enu_basis, geodetic_to_ecef, ray_ellipsoid};
use atlas_globe::{ALBEDO, BORDER_COLOR, LAND_ALBEDO};
use atlas_math::DVec3;
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI};
use std::path::PathBuf;
use std::sync::OnceLock;

/// The land and what lies on it as lines.
pub const LINES: Features = Features::LAND.with(Features::RIVERS).with(Features::BORDERS);

/// The files of rivers and borders that ship.
pub fn shipped_line_files() -> [PathBuf; 2] {
    ["rivers", "borders"].map(|what| source::root().join("assets").join(format!("{what}.strokes")))
}

/// The rivers and the borders that ship, read as an application reads them.
pub fn shipped_strokes() -> [Strokes; 2] {
    shipped_line_files().map(|file| {
        let file = std::fs::read(file).expect("a file that ships");
        atlas_gate::strokes(&file, 64 << 20).expect("a file that ships")
    })
}

/// Half as many pixels as a line is wide, on an ordinary screen, where one of them shows `metres` of
/// the ground: what `docs/parts/lines.md` promises. A line of a rank begins as nothing where a pixel
/// shows as much as one on a map whose zoom level is a quarter of that rank.
pub fn half_width(line: Line, rank: u8, metres: f64) -> f64 {
    let levels = (FARTHEST / metres).log2() - f64::from(rank) / 4.0;
    let (growth, most) = match line {
        Line::Rivers => (0.7, 3.0),
        Line::Borders => (4.0, 1.8),
    };
    0.5 * (growth * levels).clamp(0.0, most)
}

/// From one place to the next, and which way.
#[derive(Clone, Copy, Debug)]
enum Edge {
    /// Straight on a map, in degrees of latitude and longitude.
    OnAMap([[f64; 2]; 2]),
    /// Straight on a face of the cube that the tiles are on, which is the shortest way on the
    /// sphere that the ellipsoid is stretched to.
    OnTheSphere([DVec3; 2]),
}

impl Edge {
    /// A place on it, in ECEF. 0: where it begins, 1: where it ends.
    fn at(&self, t: f64) -> DVec3 {
        match self {
            Self::OnAMap([a, b]) => {
                let [lat, lon] = [0, 1].map(|axis| a[axis] + (b[axis] - a[axis]) * t);
                geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))
            }
            Self::OnTheSphere([a, b]) => {
                let there = (*a + (*b - *a) * t).normalize();
                DVec3::new(there.x * WGS84_A, there.y * WGS84_A, there.z * WGS84_B)
            }
        }
    }
}

/// Lines of one kind, as they are on the Earth.
pub struct Courses {
    line: Line,
    /// Each with its rank.
    edges: Vec<(Edge, u8)>,
    /// How much farther than they are wide they reach to their sides, in metres. Nothing, but where
    /// this is about places of which nobody can tell.
    more: f64,
}

impl Courses {
    /// Lines on a map, as somebody has drawn them. (Those without a rank are not drawn.)
    pub fn on_a_map(line: Line, lines: &Lines, ranks: &[Option<u8>]) -> Self {
        let degrees = |place: Place| [place.lat(), place.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE));
        let mut edges = Vec::new();
        for (i, rank) in ranks.iter().enumerate() {
            let Some(rank) = rank else { continue };
            for course in lines.courses_of(i) {
                edges.extend(course.windows(2).map(|two| (Edge::OnAMap([degrees(two[0]), degrees(two[1])]), *rank)));
            }
        }
        Self { line, edges, more: 0.0 }
    }

    /// What tiles have on their last level. (Not independent of the tiles, but of their drawing;
    /// `assembler/tests/strokes.rs` holds the tiles against a map.)
    pub fn on_the_last_level(line: Line, strokes: &Strokes) -> Self {
        Self { line, edges: Self::edges_of(strokes, |_, _| true), more: 0.0 }
    }

    /// Of these the ones that are drawn as a whole.
    pub fn that_are_whole(line: Line, strokes: &Strokes) -> Self {
        Self { line, edges: Self::edges_of(strokes, |is_dash, _| !is_dash), more: 0.0 }
    }

    /// Of these the ones that nobody can tell the place of from close by. An edge of more than 90 steps
    /// is cut, or it would lie too deep under the ground, and where it is cut it goes to a whole step
    /// (`atlas_land::lines`): it may run up to half a step, 25 m, beside its line.
    pub fn that_are_cut(line: Line, strokes: &Strokes) -> Self {
        Self { line, edges: Self::edges_of(strokes, |_, long| long > 90.0), more: 26.0 }
    }

    /// The dashes, and the gaps between them. On every level they are elsewhere on their line, for they
    /// are as long in the picture. (A dash has 48 steps, and is 56 from the next one.)
    pub fn that_are_dashed(line: Line, strokes: &Strokes) -> Self {
        Self { line, edges: Self::edges_of(strokes, |is_dash, _| is_dash), more: 29.0 * 50.0 }
    }

    /// The edges on the last level of which `is_meant` says so: whether they are of a dash, and how long
    /// they are, in steps.
    fn edges_of(strokes: &Strokes, is_meant: impl Fn(bool, f64) -> bool) -> Vec<(Edge, u8)> {
        let mut edges = Vec::new();
        for (i, piece) in strokes.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level + 1 == strokes.levels()) {
            let at = |corner: [u16; 2]| {
                let [x, y] = corner.map(|steps| f64::from(steps) / f64::from(STEPS));
                piece.tile.at(x, y)
            };
            let whole = strokes.of(i).len() - strokes.dashes(i);
            for (n, stroke) in strokes.of(i).enumerate() {
                let long = |two: &[[u16; 2]]| (0..2).map(|axis| f64::from(two[0][axis]) - f64::from(two[1][axis])).fold(0.0, f64::hypot);
                let meant = stroke.corners.windows(2).filter(|two| is_meant(n >= whole, long(two)));
                edges.extend(meant.map(|two| (Edge::OnTheSphere([at(two[0]), at(two[1])]), stroke.rank)));
            }
        }
        edges
    }

    /// A place on one of them.
    pub fn somewhere(&self, rng: &mut Rng) -> DVec3 {
        self.somewhere_along(rng).0
    }

    /// Such a place, and which way the line goes there.
    pub fn somewhere_along(&self, rng: &mut Rng) -> (DVec3, DVec3) {
        let (edge, _) = self.edges[(rng.unit() * self.edges.len() as f64) as usize];
        let t = rng.unit();
        (edge.at(t), (edge.at(1.0) - edge.at(0.0)).normalize())
    }

    /// Such a place, and what a pixel shows of the ground, in metres, where a line of its rank begins.
    pub fn somewhere_ranked(&self, rng: &mut Rng) -> (DVec3, f64) {
        let (edge, rank) = self.edges[(rng.unit() * self.edges.len() as f64) as usize];
        (edge.at(rng.unit()), FARTHEST * f64::exp2(-f64::from(rank) / 4.0))
    }

    /// How much of every pixel they cover.
    pub fn covered(&self, view: &View) -> Covered {
        let (width, height) = (view.width as usize, view.height as usize);
        let chords = self.chords(view);
        // Which of them may be in a pixel.
        let mut near: Vec<(u32, u32)> = Vec::new();
        chords.iter().enumerate().for_each(|(i, chord)| chord.pixels(view, |pixel| near.push((pixel, i as u32))));
        near.sort_unstable();
        let pixels: Vec<&[(u32, u32)]> = near.chunk_by(|a, b| a.0 == b.0).collect();
        let mut seen: Vec<(u32, u64)> = pixels.iter().map(|chords| (chords[0].0, 0)).collect();
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let share = seen.len().div_ceil(threads).max(1);
        std::thread::scope(|scope| {
            for (seen, pixels) in seen.chunks_mut(share).zip(pixels.chunks(share)) {
                let chords = &chords;
                scope.spawn(move || {
                    for ((pixel, places), near) in seen.iter_mut().zip(pixels) {
                        let at = [*pixel as usize % width, *pixel as usize / width].map(|n| n as f64);
                        *places = places_covered(view, at, near.iter().map(|(_, i)| &chords[*i as usize]));
                    }
                });
            }
        });
        let mut places = vec![0; width * height];
        seen.into_iter().for_each(|(pixel, covered)| places[pixel as usize] = covered);
        Covered { width, places }
    }

    /// All that may be seen of them, in pieces that are straight: nowhere deeper under the ground than
    /// a 50th of a pixel.
    fn chords(&self, view: &View) -> Vec<Chord> {
        let viewer = Viewer::of(view);
        let mut chords = Vec::new();
        for (edge, rank) in &self.edges {
            let mut rest = vec![[0.0, 1.0]];
            while let Some([from, to]) = rest.pop() {
                let half = 0.5 * (from + to);
                let [a, middle, b] = [from, half, to].map(|t| edge.at(t));
                let long = (middle - a).length() + (b - middle).length();
                let nearest = ((middle - viewer.eye).length() - 0.6 * long).max(1e-3);
                let is_seen = viewer.may_see(middle, 0.6 * long + self.more) && viewer.half(self.line, *rank, nearest) > 0.0;
                if !is_seen || long == 0.0 {
                    continue;
                }
                if long * long / (8.0 * WGS84_B) > 0.02 * nearest * viewer.angle {
                    rest.extend([[from, half], [half, to]]);
                    continue;
                }
                let long = (b - a).length();
                // (On a map it turns all the time, and what is beside a joint may be beyond both pieces.)
                let turns = matches!(edge, Edge::OnAMap(_));
                let ends = [from == 0.0 || turns, to == 1.0 || turns];
                chords.push(Chord {
                    from: a,
                    way: (b - a) * (1.0 / long),
                    long,
                    ends,
                    line: self.line,
                    rank: *rank,
                    more: self.more,
                    viewer,
                });
            }
        }
        chords
    }
}

/// Where one looks from, and how.
#[derive(Clone, Copy)]
struct Viewer {
    eye: DVec3,
    ahead: DVec3,
    /// From a pixel to the next one on its right, and to the one under it, one metre ahead.
    right: DVec3,
    down: DVec3,
    /// What a pixel in the middle of the picture shows of something that is one metre away.
    angle: f64,
    density: f64,
    /// From the middle of the picture to a corner, in radians, and as much more as a line is wide.
    corner: f64,
    /// How far away the horizon is, and some more.
    horizon: f64,
}

impl Viewer {
    fn of(view: &View) -> Self {
        let eye = view.camera.pos;
        let up = (0.5 * view.camera.fov_y).tan();
        let angle = 2.0 * up / f64::from(view.height);
        let aside = up * f64::from(view.width) / f64::from(view.height);
        let horizon = (eye.length_squared() - WGS84_B * WGS84_B).max(0.0).sqrt() + 1000.0;
        let density = f64::from(view.density);
        Self {
            eye,
            ahead: view.camera.forward(),
            right: view.camera.right() * angle,
            down: view.camera.up() * -angle,
            angle,
            density,
            // (No line is wider than three pixels.)
            corner: up.hypot(aside).atan() + beside(1.5 * density * angle),
            horizon,
        }
    }

    /// Whether anything can be seen of what is so near to a place. (Not sure if it is.)
    fn may_see(&self, place: DVec3, near: f64) -> bool {
        let to = place - self.eye;
        let far = to.length();
        let aside = (to.dot(self.ahead) / far.max(1e-9)).clamp(-1.0, 1.0).acos();
        far - near < self.horizon && (far <= near || aside < self.corner + (near / far).asin())
    }

    /// How far a line reaches to its sides, in metres on the ground, where it is this far away.
    fn half(&self, line: Line, rank: u8, away: f64) -> f64 {
        let pixel = away * self.angle * self.density;
        half_width(line, rank, pixel) * pixel
    }
}

/// Under which angle from a place that is one metre away one sees what is so far from there, at most.
fn beside(far: f64) -> f64 {
    if far < 1.0 { far.asin() } else { PI }
}

/// A piece of a line that is straight, as a viewer sees it.
struct Chord {
    from: DVec3,
    way: DVec3,
    long: f64,
    /// Whether the edge ends there too, or goes straight on.
    ends: [bool; 2],
    line: Line,
    rank: u8,
    more: f64,
    viewer: Viewer,
}

impl Chord {
    /// The place on it that is nearest to another one.
    fn next(&self, place: DVec3) -> DVec3 {
        self.from + self.way * (place - self.from).dot(self.way).clamp(0.0, self.long)
    }

    /// What is beyond an end where the edge goes straight on is for its next piece to say, which is nearer
    /// to it. (A line gets wider with the distance. So this one would claim too much before its nearer
    /// end: a millionth of the line's width in ordinary pictures, but a 70th where the line is 20 degrees
    /// wide, and through a wide lens that is several pixels.)
    fn covers(&self, ground: DVec3) -> bool {
        let along = (ground - self.from).dot(self.way);
        let is_beyond = along < 0.0 && !self.ends[0] || along > self.long && !self.ends[1];
        let next = self.next(ground);
        let half = self.viewer.half(self.line, self.rank, (next - self.viewer.eye).length());
        (ground - next).length() <= half + self.more && !(is_beyond && self.more == 0.0)
    }

    /// Tells the pixels that it may be seen in, and a few more. It does not ask where in the picture
    /// it is: towards the sides a lens enlarges without end, and what is beside the viewer is in no
    /// picture, but may be wide enough to reach into one. It compares directions, first with that of
    /// the whole picture, then with those of its quarters, and so on.
    fn pixels(&self, view: &View, mut tell: impl FnMut(u32)) {
        let Viewer { eye, ahead, right, down, angle, .. } = self.viewer;
        let nearest = (self.next(eye) - eye).length();
        let half = beside((self.viewer.half(self.line, self.rank, nearest) + self.more) / nearest);
        // Between the directions of its ends lie those that are on the right side of two planes. All of
        // them are in a third one.
        let [a, b] = [self.from, self.from + self.way * self.long].map(|end| (end - eye).normalize());
        let plane = a.cross(b);
        let plane = plane * (1.0 / plane.length().max(1e-30));
        let (after_a, before_b) = (plane.cross(a), b.cross(plane));
        let mut squares = vec![(0, 0, view.width.max(view.height).next_power_of_two())];
        while let Some((x, y, size)) = squares.pop() {
            if x >= view.width || y >= view.height {
                continue;
            }
            let middle = |first: u32, all: u32| f64::from(first) + 0.5 * f64::from(size) - 0.5 * f64::from(all);
            let ray = (ahead + right * middle(x, view.width) + down * middle(y, view.height)).normalize();
            // What is one metre away or farther is seen largest when one looks straight at it.
            let to_a_corner = FRAC_1_SQRT_2 * f64::from(size) * angle;
            let most = half + 2.0 * (0.5 * to_a_corner).atan();
            let is_near = if most >= FRAC_PI_2 {
                true
            } else if ray.dot(after_a) >= 0.0 && ray.dot(before_b) >= 0.0 {
                ray.dot(plane).abs() <= most.sin()
            } else {
                ray.dot(a).max(ray.dot(b)) >= most.cos()
            };
            if is_near && size == 1 {
                tell(y * view.width + x);
            } else if is_near {
                let half = size / 2;
                squares.extend([(x, y, half), (x + half, y, half), (x, y + half, half), (x + half, y + half, half)]);
            }
        }
    }
}

/// Which of 64 places in a pixel are covered, no two of which are in one row or one column.
fn places_covered<'a>(view: &View, [x, y]: [f64; 2], near: impl Iterator<Item = &'a Chord> + Clone) -> u64 {
    let eye = view.camera.pos;
    let is_covered = |i: u32| {
        let ray = screen_ray(view, x + (f64::from(i) + 0.5) / 64.0, y + (f64::from(i * 19 % 64) + 0.5) / 64.0).normalize();
        let there = ray_ellipsoid(eye, ray).filter(|(near, _)| *near > 0.0);
        there.is_some_and(|(far, _)| near.clone().any(|chord| chord.covers(eye + ray * far)))
    };
    (0..64).filter(|i| is_covered(*i)).fold(0, |places, i| places | 1 << i)
}

/// How much of every pixel of a picture is covered.
pub struct Covered {
    width: usize,
    places: Vec<u64>,
}

impl Covered {
    /// 0 to 1.
    pub fn at(&self, x: usize, y: usize) -> f64 {
        f64::from(self.places[y * self.width + x].count_ones()) / 64.0
    }

    /// The least and the most of that in a pixel and those up to `r` away.
    pub fn around(&self, x: usize, y: usize, r: usize) -> [f64; 2] {
        let height = self.places.len() / self.width;
        let mut out = [1.0f64, 0.0];
        for y in y.saturating_sub(r)..(y + r + 1).min(height) {
            for x in x.saturating_sub(r)..(x + r + 1).min(self.width) {
                let here = self.at(x, y);
                out = [out[0].min(here), out[1].max(here)];
            }
        }
        out
    }
}

/// How much of a pixel is covered by rivers, and by borders, from its colour alone. The picture has
/// nothing but the globe in it, all of it land, and these lines. `None` where it is black.
///
/// Borders are over rivers: under one that covers all of a pixel nobody knows.
pub fn covered_in(rgba: [f32; 4]) -> Option<[f64; 2]> {
    let vector = |rgb: [f64; 3]| DVec3::new(rgb[0], rgb[1], rgb[2]);
    let [water, land, border] = [ALBEDO, LAND_ALBEDO, BORDER_COLOR].map(vector);
    let seen = vector([rgba[0], rgba[1], rgba[2]].map(f64::from));
    // seen = brightness * (w water + l land + b border), w + l + b = 1: Cramer's rule.
    let shares = [land.cross(border), border.cross(water), water.cross(land)].map(|two| seen.dot(two) / water.dot(land.cross(border)));
    let brightness = shares.iter().sum::<f64>();
    let [water, land, border] = shares.map(|share| share / brightness);
    (seen.z > 0.0).then(|| [if border < 0.99 { water / (water + land) } else { 0.0 }, border])
}

/// The tile that lines are drawn in, by what the shader is told about it: one of its corners, in steps of
/// the last level from the place under the viewer, which way it lies, and how many finer levels there are.
pub fn tile_of(push: &[u32], view: &View, levels: u8) -> Tile {
    let under = to_unit(view.camera.pos);
    let most = under.x.abs().max(under.y.abs()).max(under.z.abs());
    let half = f64::from(STEPS) * 0.5 * f64::from(levels - 1).exp2();
    let (out, finer) = (push[3] & 3, push[3] >> 4 & 15);
    let face = (0..FACES).find(|face| axes(*face)[2] as u32 == out && u32::from(face % 2) == push[3] >> 2 & 1).expect("a face");
    let [across, up, _] = axes(face);
    let [x, y] = [across, up].map(|axis| {
        let from_the_middle = f64::from(push[axis] as i32) + ([under.x, under.y, under.z][axis] / most * half).floor();
        ((from_the_middle + half) / f64::from(u32::from(STEPS) << finer)).round() as u32
    });
    Tile { level: levels - 1 - finer as u8, face, x, y }
}

/// Draws a picture with `world`'s land and lines, and says how much of every pixel is covered by
/// rivers, and by borders. `None` where the pixel, or one next to it, is not all ground.
pub fn draw(engine: &mut Engine, view: &View, world: &World, features: Features) -> (Vec<Option<[f64; 2]>>, Frame) {
    let frame = land_frame(view, Some(world), Settings { features, tier: 0, output: OutputMode::LinearHdr });
    let stats = engine.render(&frame).expect("render");
    let (width, height) = engine.size();
    let rgba = engine.pixels().chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| light_of([p[i], p[i + 1]]))).collect();
    let shot = Shot { width, height, rgba, stats };
    let is_ground = |x: f64, y: f64| {
        let there = ray_ellipsoid(view.camera.pos, screen_ray(view, x, y).normalize());
        there.is_some_and(|(near, _)| near > 0.0)
    };
    // The horizon is a curve that goes round what it encloses: where these four show the ground,
    // all between them does.
    let corners = [[-1.0, -1.0], [2.0, -1.0], [-1.0, 2.0], [2.0, 2.0]];
    let seen = shot.rgba.iter().enumerate().map(|(i, rgba)| {
        let at = [i as u32 % width, i as u32 / width].map(f64::from);
        corners.iter().all(|[dx, dy]| is_ground(at[0] + dx, at[1] + dy)).then(|| covered_in(*rgba)).flatten()
    });
    (seen.collect(), frame)
}

/// How far a picture is from what it has to be, in all pixels that a line covers some of, or has to.
#[derive(Clone, Copy, Debug, Default)]
pub struct Apart {
    pub pixels: u32,
    squares: f64,
    sum: f64,
    pub worst: f64,
    /// How much of the picture is covered, and has to be, in pixels.
    pub covered: [f64; 2],
}

impl Apart {
    pub fn add(&mut self, drawn: f64, right: f64) {
        if drawn > 0.002 || right > 0.0 {
            self.pixels += 1;
            self.squares += (drawn - right) * (drawn - right);
            self.sum += drawn - right;
            self.worst = self.worst.max((drawn - right).abs());
            self.covered = [self.covered[0] + drawn, self.covered[1] + right];
        }
    }

    /// The usual distance (root of the mean square).
    pub fn usual(&self) -> f64 {
        (self.squares / f64::from(self.pixels)).sqrt()
    }

    /// How much too much there is, on average.
    pub fn bias(&self) -> f64 {
        self.sum / f64::from(self.pixels)
    }
}

/// Pictures of lines, and what they have to show.
#[derive(Default, Debug)]
pub struct Found {
    /// How many there are.
    pictures: u32,
    /// Rivers and borders.
    pub apart: [Apart; 2],
    /// Pixels that have no line in them, nor any of those up to two away.
    pub clear: u64,
    /// Those of them that show some of a line all the same, and the most that one does.
    pub stray: (u64, f64),
    /// Pixels that show less of a line than any of those around them should, or more.
    pub beside: [u32; 2],
    /// Pixels that show nothing where some of a line should be seen, and the most of one that should.
    pub lost: [(u32, f64); 2],
}

/// How far pictures may be from what they have to show, rivers and borders alike.
#[derive(Clone, Copy)]
pub struct Limits {
    /// Where no line is near one may be seen in one of so many pixels.
    pub stray: u64,
    /// The usual distance, for pixels with some of a line in them.
    pub usual: f64,
    /// How much more or less all lines together may cover, of what they have to.
    pub share: f64,
    /// The part of those pixels that may be beside what is around them.
    pub beside: f64,
    /// The part of them that may show nothing, and how much of a line one of these may lack.
    pub lost: (f64, f64),
}

impl Found {
    /// Draws a picture and compares it, but for the places of `unsure`. `is_meant` may leave it out.
    ///
    /// Each has [an exposure of its own](exposure_of_its_own), whatever `view` says. With one for all a
    /// border that covers all of a pixel seemed to cover 0.08 % less, and with a driver that cuts light off
    /// instead of rounding it 0.05 % more. Added up over all pictures that was the most of what lines had
    /// too much or too little.
    pub fn add(
        &mut self,
        engine: &mut Engine,
        view: &View,
        (world, courses): &(World, [Courses; 2]),
        unsure: Option<&[Courses; 2]>,
        is_meant: impl FnOnce(&Frame) -> bool,
    ) {
        let view = &View { exposure: exposure_of_its_own(self.pictures as usize), ..*view };
        self.pictures += 1;
        let (drawn, frame) = draw(engine, view, world, LINES);
        if !is_meant(&frame) {
            return;
        }
        let right = courses.each_ref().map(|courses| courses.covered(view));
        let unsure = unsure.map(|unsure| unsure.each_ref().map(|courses| courses.covered(view)));
        for (i, drawn) in drawn.iter().enumerate() {
            let Some(drawn) = drawn else { continue };
            let (x, y) = (i % view.width as usize, i / view.width as usize);
            for line in Line::ALL {
                // What is under a border nobody sees.
                let k = line as usize;
                let is_hidden = line == Line::Rivers && drawn[1] > 0.5;
                if is_hidden || unsure.as_ref().is_some_and(|unsure| unsure[k].around(x, y, 2)[1] > 0.0) {
                    continue;
                }
                let (drawn, right) = (drawn[k], &right[k]);
                self.apart[k].add(drawn, right.at(x, y));
                if right.around(x, y, 2)[1] == 0.0 {
                    self.clear += 1;
                    self.stray = (self.stray.0 + u64::from(drawn > 0.008), self.stray.1.max(drawn));
                }
                let [least, most] = right.around(x, y, 1);
                self.beside[k] += u32::from(drawn < least - 0.1 || drawn > most + 0.1);
                let should = right.at(x, y);
                if drawn < 0.004 && should > 0.03 {
                    self.lost[k] = (self.lost[k].0 + 1, self.lost[k].1.max(should));
                }
            }
        }
    }

    /// Where no line is near none is seen, but for one in 100,000 pixels or so, which shows up to a
    /// third of one: seen from low over the ground, a line's sharp corner goes on for some pixels
    /// (`docs/parts/lines.md`, "Known flaws"). It says what was found, for that document
    /// (`cargo test -- --nocapture`).
    pub fn within(&self, limits: Limits, pixels: u32) {
        for (k, line) in Line::ALL.iter().enumerate() {
            let (apart, lost) = (&self.apart[k], self.lost[k]);
            println!(
                "{line:?}: {:.4} apart, {:.2} % covered, {} of {} pixels beside, at most {:.2} off; {} lost, at most {:.2}",
                apart.usual(),
                100.0 * apart.covered[0] / apart.covered[1],
                self.beside[k],
                apart.pixels,
                apart.worst,
                lost.0,
                lost.1
            );
        }
        println!("Neither: {} of {} pixels stray, at most {:.2}", self.stray.0, self.clear, self.stray.1);
        assert!(self.stray.0 * limits.stray < self.clear && self.stray.1 < 0.33, "{self:?}");
        for (k, apart) in self.apart.iter().enumerate() {
            let share = apart.covered[0] / apart.covered[1];
            assert!(apart.pixels > pixels, "too few to say anything: {self:?}");
            assert!(
                apart.usual() < limits.usual && (share - 1.0).abs() < limits.share,
                "{} apart, {share} covered: {self:?}",
                apart.usual()
            );
            let of = |part: f64| part * f64::from(apart.pixels);
            assert!(f64::from(self.beside[k]) < of(limits.beside), "{} beside: {self:?}", self.beside[k]);
            let lost = self.lost[k];
            assert!(f64::from(lost.0) <= of(limits.lost.0) && lost.1 < limits.lost.1, "{lost:?} lost: {self:?}");
        }
    }
}

/// A globe that is all land, with these lines on it.
pub fn all_land_with(rivers: Option<Strokes>, borders: Option<Strokes>) -> World {
    let levels = rivers.as_ref().or(borders.as_ref()).expect("lines").levels();
    World::with(World::without_sea(levels).mosaic, None, None, rivers, borders)
}

/// The rivers and borders that ship, on a globe that is all land.
pub fn shipped_on_all_land() -> &'static (World, [Courses; 2]) {
    static MADE: OnceLock<(World, [Courses; 2])> = OnceLock::new();
    MADE.get_or_init(|| {
        let [rivers, borders] = shipped_strokes();
        let courses = [Courses::on_the_last_level(Line::Rivers, &rivers), Courses::on_the_last_level(Line::Borders, &borders)];
        (all_land_with(Some(rivers), Some(borders)), courses)
    })
}

/// Something else about the lines in it: `of` is asked for the rivers, and for the borders.
pub fn of_the_shipped(of: impl Fn(Line, &Strokes) -> Courses) -> [Courses; 2] {
    let (world, _) = shipped_on_all_land();
    [(Line::Rivers, &world.rivers), (Line::Borders, &world.borders)].map(|(line, strokes)| of(line, strokes.as_ref().expect("lines")))
}

/// Of these lines those that are drawn as a whole, or the dashes, in the same tiles.
pub fn only(dashes: bool, strokes: &Strokes) -> Strokes {
    let these = |i: usize| {
        let whole = strokes.of(i).len() - strokes.dashes(i);
        strokes.of(i).enumerate().filter(move |(n, _)| (*n >= whole) == dashes).map(|(_, stroke)| stroke)
    };
    let pieces = strokes.pieces().len();
    let all = || (0..pieces).flat_map(these);
    let size = Size { pieces, strokes: all().count(), corners: all().map(|stroke| stroke.corners.len()).sum() };
    let mut builder = Builder::new(strokes.levels(), size).expect("as many levels");
    for (i, piece) in strokes.pieces().iter().enumerate() {
        for stroke in these(i) {
            stroke.corners.iter().for_each(|corner| builder.corner(*corner).expect("a corner of these"));
            if dashes { builder.end_dash(stroke.rank) } else { builder.end_stroke(stroke.rank) }.expect("one of these");
        }
        builder.end_piece(piece.quarters().is_some()).expect("a piece of these");
    }
    builder.finish().expect("some of these")
}

/// How many levels the made-up worlds below have: as many as what ships.
const LEVELS: u8 = 7;
/// A step of the first level, which is 64 of the last one.
const LATTICE: i32 = STEPS as i32;

/// A line of [`woven`]: a face, its corners there, in steps of the first level, and its rank.
type Walk = (u8, Vec<[i32; 2]>, u8);

/// Rivers and borders that are the very same lines on every level: they turn only where the first
/// level has a step, and go only straight along the steps of a tile or from corner to corner of
/// them, so nothing has to be rounded or left out anywhere. Whatever a picture of them shows that
/// should not be is the drawing's.
pub fn woven() -> &'static (World, [Courses; 2]) {
    static MADE: OnceLock<(World, [Courses; 2])> = OnceLock::new();
    MADE.get_or_init(|| of_walks(&mut Rng(0x7ead_5e1f), |rng| (0..260).map(|n| (walk(rng, n), LATTICE)).collect()))
}

/// The same with the finest lines there can be: a pixel shows 130 m where the first of them begin,
/// and 3 m where the last ones do.
pub fn finest() -> &'static (World, [Courses; 2]) {
    static MADE: OnceLock<(World, [Courses; 2])> = OnceLock::new();
    let fine = |(face, corners, rank): Walk| (face, corners, 41 + rank % 22);
    MADE.get_or_init(|| of_walks(&mut Rng(0xf1ae), |rng| (0..260).map(|n| (fine(walk(rng, n)), LATTICE)).collect()))
}

/// A river along the equator and one along a meridian, borders like that somewhere else, and the two
/// places where they cross. These are in the middle of a face, where nothing has a fraction.
pub fn crossings() -> (&'static (World, [Courses; 2]), [DVec3; 2]) {
    static MADE: OnceLock<(World, [Courses; 2])> = OnceLock::new();
    // Those around the first and the second axis of space.
    let faces = [0, 2];
    let made = MADE.get_or_init(|| {
        let mut next = faces.into_iter();
        let half = LATTICE / 2;
        of_walks(&mut Rng(0), move |_| {
            let face = next.next().expect("rivers, and then borders");
            [[[0, half], [LATTICE, half]], [[half, 0], [half, LATTICE]]].map(|way| ((face, way.to_vec(), 0), LATTICE)).to_vec()
        })
    });
    (made, faces.map(|face| Edge::OnTheSphere([Tile::whole(face).at(0.5, 0.5); 2]).at(0.0)))
}

/// One river and one border, each straight through a whole face: along the steps of a tile, and from
/// corner to corner. A tile has a single edge of them, so the engine cuts it, into edges as long as there
/// are any on its level.
pub fn straight() -> &'static (World, [Courses; 2]) {
    static MADE: OnceLock<(World, [Courses; 2])> = OnceLock::new();
    MADE.get_or_init(|| {
        let half = LATTICE / 2;
        let mut next = [(0, [[0, half], [LATTICE, half]]), (2, [[0, 0], [LATTICE, LATTICE]])].into_iter();
        of_walks(&mut Rng(0), move |_| {
            let (face, way) = next.next().expect("a river, and then a border");
            vec![((face, way.to_vec(), 0), LATTICE)]
        })
    })
}

/// Lines that go straight for a thousand kilometres and more, but in pieces of 3 or of 12 steps.
pub fn in_short_pieces() -> &'static (World, [Courses; 2]) {
    static MADE: OnceLock<(World, [Courses; 2])> = OnceLock::new();
    let straight = |rng: &mut Rng, n: u32| {
        let way = [[1, 0], [0, 1], [1, 1], [1, -1]][n as usize % 4];
        let far = 400 + (rng.unit() * 400.0) as i32;
        let at = way.map(|way: i32| if way < 0 { far } else { 0 } + (rng.unit() * f64::from(LATTICE - far)) as i32);
        let walk = ((rng.unit() * f64::from(FACES)) as u8, vec![at, [0, 1].map(|axis| at[axis] + way[axis] * far)], n as u8 % 8);
        (walk, if n % 2 == 0 { 3 } else { 12 })
    };
    MADE.get_or_init(|| of_walks(&mut Rng(0xbead), |rng| (0..12).map(|n| straight(rng, n)).collect()))
}

/// Rivers and borders of such walks. With each goes how many steps of a tile its edges have at most.
fn of_walks(rng: &mut Rng, mut walks: impl FnMut(&mut Rng) -> Vec<(Walk, i32)>) -> (World, [Courses; 2]) {
    let made = Line::ALL.map(|line| {
        let walks = walks(rng);
        let place = |face: u8, at: [i32; 2]| Tile::whole(face).at(f64::from(at[0]) / 4096.0, f64::from(at[1]) / 4096.0);
        let edges = walks.iter().flat_map(|((face, corners, rank), _)| {
            corners.windows(2).map(|two| (Edge::OnTheSphere([place(*face, two[0]), place(*face, two[1])]), *rank))
        });
        (in_tiles(&walks), Courses { line, edges: edges.collect(), more: 0.0 })
    });
    let [(rivers, first), (borders, second)] = made;
    (all_land_with(Some(rivers), Some(borders)), [first, second])
}

/// Anywhere on the cube, in any of the eight directions. Every fourth one is a small one with many
/// corners, every fourth one a long one with few.
fn walk(rng: &mut Rng, n: u32) -> Walk {
    let (corners, long) = match n % 4 {
        0 => (40, 4.0),
        1 => (5, 1500.0),
        _ => (12, 120.0),
    };
    let mut at = [(); 2].map(|()| (rng.unit() * f64::from(LATTICE + 1)) as i32);
    let mut walk = vec![at];
    while walk.len() < corners {
        let way = [(); 2].map(|()| (rng.unit() * 3.0) as i32 - 1);
        // (Short ones are as likely as long ones.)
        let far = f64::powf(long, rng.unit()).round() as i32;
        let next = [0, 1].map(|axis| at[axis] + way[axis] * far);
        if way != [0, 0] && next.iter().all(|v| (0..=LATTICE).contains(v)) {
            walk.push(next);
            at = next;
        }
    }
    ((rng.unit() * f64::from(FACES)) as u8, walk, (rng.unit() * 41.0) as u8)
}

/// Such lines in tiles, by nothing but whole numbers.
fn in_tiles(walks: &[(Walk, i32)]) -> Strokes {
    /// Its level, its face, and where on that it is.
    type There = (u8, u8, u32, u32);
    /// For every tile, its strokes: ranks and corners.
    type Drawn = BTreeMap<There, Vec<(u8, Vec<[u16; 2]>)>>;
    let mut drawn = Drawn::new();
    for level in 0..LEVELS {
        let size = LATTICE >> level;
        for ((face, corners, rank), most) in walks {
            let mut open: Option<(There, Vec<[i32; 2]>)> = None;
            let mut close = |done: Option<(There, Vec<[i32; 2]>)>| {
                let Some((tile, places)) = done else { return };
                let corner = |at: &[i32; 2]| [at[0] - tile.2 as i32 * size, at[1] - tile.3 as i32 * size].map(|v| v << level);
                let mut corners = vec![corner(&places[0]).map(|v| v as u16)];
                for two in places.windows(2) {
                    let [a, b] = [corner(&two[0]), corner(&two[1])];
                    let far = (b[0] - a[0]).abs().max((b[1] - a[1]).abs());
                    let ends = (1..=far.div_euclid(*most)).map(|n| n * most).chain((far % most != 0).then_some(far));
                    corners.extend(ends.map(|n| [0, 1].map(|axis| (a[axis] + (b[axis] - a[axis]).signum() * n) as u16)));
                }
                drawn.entry(tile).or_default().push((*rank, corners));
            };
            for two in corners.windows(2) {
                let way = [0, 1].map(|axis| (two[1][axis] - two[0][axis]).signum());
                let mut at = two[0];
                while at != two[1] {
                    let next = [at[0] + way[0], at[1] + way[1]];
                    // The tile that has the middle of this step in it.
                    let [x, y] = [0, 1].map(|axis| ((at[axis] + next[axis]) / 2 / size).min((1 << level) - 1) as u32);
                    let tile = (level, *face, x, y);
                    match &mut open {
                        Some((same, places)) if *same == tile => {
                            // Straight on, or a corner.
                            let n = places.len();
                            let before = [0, 1].map(|axis| (places[n - 1][axis] - places[n - 2][axis]).signum());
                            if before == way {
                                places[n - 1] = next;
                            } else {
                                places.push(next);
                            }
                        }
                        _ => close(open.replace((tile, vec![at, next]))),
                    }
                    at = next;
                }
            }
            close(open.take());
        }
    }
    let mut pieces = Vec::new();
    let mut now: Vec<(u8, u32, u32)> = (0..FACES).map(|face| (face, 0, 0)).collect();
    for level in 0..LEVELS {
        let mut finer = Vec::new();
        for (face, x, y) in now {
            let mut strokes = drawn.remove(&(level, face, x, y)).unwrap_or_default();
            strokes.sort_by_key(|(rank, _)| *rank);
            let more = !strokes.is_empty() && level + 1 < LEVELS;
            if more {
                let tile = Tile { level, face, x, y };
                finer.extend([0, 1, 2, 3].map(|i| tile.quarter(i)).map(|tile| (tile.face, tile.x, tile.y)));
            }
            pieces.push((more, strokes));
        }
        now = finer;
    }
    assert!(drawn.is_empty(), "every tile with a line is a quarter of one");
    let all = || pieces.iter().flat_map(|(_, strokes)| strokes);
    let size = Size { pieces: pieces.len(), strokes: all().count(), corners: all().map(|(_, corners)| corners.len()).sum() };
    let mut builder = Builder::new(LEVELS, size).expect("strokes");
    for (more, strokes) in &pieces {
        for (rank, corners) in strokes {
            corners.iter().for_each(|corner| builder.corner(*corner).expect("a corner"));
            builder.end_stroke(*rank).expect("a stroke");
        }
        builder.end_piece(*more).expect("a piece");
    }
    builder.finish().expect("strokes")
}

/// Lines on a map that nobody has ever drawn, from there into tiles as everything that ships, and
/// the map. Some go straight for thousands of kilometres, as borders do along a parallel or a
/// meridian, others turn at every kilometre; some go round a pole, over the edges and corners of the
/// cube, or up to the edge of the map and on at the other one.
pub fn drawn_by_nobody() -> &'static (World, [Courses; 2]) {
    static MADE: OnceLock<(World, [Courses; 2])> = OnceLock::new();
    MADE.get_or_init(|| {
        let mut rng = Rng(0x0b0d_1e55);
        let made = Line::ALL.map(|line| {
            let mut courses: Vec<(Vec<[f64; 2]>, u8)> = (0..220).map(|n| wander(&mut rng, n)).collect();
            let round = |lat: f64| (0..=36).map(|i| [lat, -180.0 + 10.0 * f64::from(i)]).collect();
            courses.extend([
                (vec![[49.0, -123.0], [49.0, -95.0]], 0),
                (vec![[60.0, -141.0], [69.6, -141.0]], 2),
                (vec![[22.0, 25.0], [22.0, 37.0]], 4),
                (vec![[-10.0, 45.0], [10.0, 45.0]], 0),
                (vec![[30.0, 40.0], [40.0, 50.0]], 3),
                (vec![[35.0, 179.0], [36.0, 180.0]], 0),
                (vec![[36.0, -180.0], [35.5, -178.0]], 0),
                (round(88.0), 6),
                (round(-71.0), 1),
            ]);
            let ranks: Vec<Option<u8>> = courses.iter().map(|(_, rank)| Some(*rank)).collect();
            let lines = lines_of(courses.into_iter().map(|(course, _)| vec![course]).collect());
            let kinds: Vec<_> = ranks.iter().map(|rank| rank.map(|rank| Kind { rank, dashed: false })).collect();
            (atlas_assembler::strokes(&lines, &kinds, LEVELS).expect("strokes"), Courses::on_a_map(line, &lines, &ranks))
        });
        let [(rivers, first), (borders, second)] = made;
        (all_land_with(Some(rivers), Some(borders)), [first, second])
    })
}

/// A course on the map, from anywhere, that turns a little at every place.
fn wander(rng: &mut Rng, n: u32) -> (Vec<[f64; 2]>, u8) {
    let (mut lat, mut lon) = (rng.range(-0.99, 0.99).asin().to_degrees(), rng.range(-178.0, 178.0));
    let step = 10f64.powf(rng.range(-2.3, 0.3));
    let mut turn = rng.range(0.0, 360.0f64);
    let mut course = vec![[lat, lon]];
    for _ in 0..if n % 3 == 0 { 300 } else { 40 } {
        turn += rng.range(-50.0, 50.0);
        let (north, east) = (turn.to_radians().cos() * step, turn.to_radians().sin() * step / lat.to_radians().cos());
        if (lat + north).abs() > 86.0 || (lon + east).abs() > 179.9 {
            turn += 180.0;
            continue;
        }
        (lat, lon) = (lat + north, lon + east);
        course.push([lat, lon]);
    }
    (course, (rng.unit() * 29.0) as u8)
}

/// Lines of these courses, each with its places in degrees of latitude and longitude.
pub fn lines_of(all: Vec<Vec<Vec<[f64; 2]>>>) -> Lines {
    let (mut places, mut course_ends, mut line_ends) = (Vec::new(), Vec::new(), Vec::new());
    for line in all {
        for course in line {
            places.extend(course.iter().map(|[lat, lon]| Place::from_degrees(*lat, *lon).expect("a place")));
            course_ends.push(places.len() as u32);
        }
        line_ends.push(course_ends.len() as u32);
    }
    Lines::new(places, course_ends, line_ends).expect("lines")
}

/// Looks at a place, or a little beside it, from so high and up to four times as far to its side, with
/// the head at any angle.
pub fn toward(rng: &mut Rng, place: DVec3, height: f64, size: Pixels) -> View {
    let there = ecef_to_geodetic(place);
    let (east, north, _) = enu_basis(there.lat, there.lon);
    let aside = |rng: &mut Rng, far: f64| {
        let turn = rng.range(0.0, std::f64::consts::TAU);
        (east * turn.cos() + north * turn.sin()) * far
    };
    // (Not from behind the horizon.)
    let most = (0.7 * (2.0 * WGS84_A * height).sqrt()).min(4.0 * height);
    let far = most * rng.unit();
    let under = ecef_to_geodetic(place + aside(rng, far));
    let eye = geodetic_to_ecef(Geodetic { height, ..under });
    let away = (eye - place).length();
    let target = place + aside(rng, 0.15 * away);
    lit(Camera::look_at(eye, target, rng.direction(), rng.range(0.4, 1.5)), size)
}

/// From over a place on a line ([`Courses::somewhere_along`]) along it, and down by so much for each
/// step ahead: the line is under one's feet.
pub fn along(rng: &mut Rng, (place, way): (DVec3, DVec3), height: f64, down: f64, fov: f64, size: Pixels) -> View {
    let up = place.normalize();
    let eye = place + up * height;
    let ahead = way + way.cross(up) * rng.range(-0.1, 0.1) - up * down;
    lit(Camera::look_at(eye, eye + ahead, up, fov), size)
}

/// Looks at a place from so high, over anywhere between there and where the horizon would hide it, the
/// farther the rarer. With the head at any angle.
pub fn low_over(rng: &mut Rng, place: DVec3, height: f64, fov: f64, size: Pixels) -> View {
    let there = ecef_to_geodetic(place);
    let (east, north, _) = enu_basis(there.lat, there.lon);
    let turn = rng.range(0.0, std::f64::consts::TAU);
    let horizon = (2.0 * WGS84_B * height).sqrt().min(8.0e6);
    let far = (0.95 * horizon * rng.unit()).min(height * f64::powf(100.0, rng.unit())) / WGS84_B;
    let under = ecef_to_geodetic(place * far.cos() + (east * turn.cos() + north * turn.sin()) * (WGS84_B * far.sin()));
    let eye = geodetic_to_ecef(Geodetic { height, ..under });
    let target = place + rng.direction() * (0.1 * fov * (eye - place).length());
    lit(Camera::look_at(eye, target, rng.direction(), fov), size)
}
