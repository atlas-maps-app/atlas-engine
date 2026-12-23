//! Which tiles a picture needs, and what the GPU has to know about each of them.

use crate::{Land, squares};
use atlas_frame::{Frame, LAND_WORDS, LandDraw, MAX_TILES, TILE_WORDS, TileDraw, View};
use atlas_geo::cube::{ABOVE, BELOW, FACES, LEFT, RIGHT, Tile, axes, to_face, to_unit};
use atlas_geo::mosaic::STEPS;
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
use core::f64::consts::PI;

/// The largest that a tile is drawn, in pixels in the middle of the picture. An outline is
/// off by 0.7 of them at most (`docs/parts/assembler.md`).
const LARGEST: f64 = 724.0;

/// The side of a square in the middle of a face, on the unit sphere. Elsewhere it is shorter.
fn square(level: u8) -> f64 {
    2.0 / f64::from(1u32 << (u32::from(level) + squares(level)))
}

/// The viewer, in unit space (metres divided by the ellipsoid's semi-axes). There the
/// ellipsoid is the unit sphere.
struct Eye {
    at: DVec3,
    /// The place under them, on the sphere.
    under: DVec3,
    /// Above that place.
    height: f64,
    /// What a vector from the viewer has to be multiplied with to be on the picture: across
    /// and down, from -1 to 1 times its depth, and its depth.
    rows: [DVec3; 3],
    /// The four sides of the picture, as planes through the viewer. They point inward.
    sides: [DVec3; 4],
    /// How far from the place under them the ground ends, as an angle at the centre.
    horizon: f64,
    /// How far it is from the viewer to there.
    sight: f64,
    /// A pixel in the middle of the picture, as an angle. Elsewhere they are smaller.
    pixel: f64,
    /// The largest that a tile is drawn, divided by its distance.
    largest: f64,
    /// A depth that is less than that of anything in the picture.
    near: f64,
    /// The place under them on the cube, whose faces are at 1 and -1.
    place: [f64; 3],
    /// Steps of the last level from the middle of a face to its edge.
    half: f64,
    /// The picture's width and height, in pixels.
    size: [u32; 2],
}

impl Eye {
    /// `None` for one that is not above the ground, or nowhere.
    fn new(view: &View, levels: u8) -> Option<Self> {
        let cam = &view.camera;
        let at = to_unit(cam.pos);
        let distance = at.length();
        // The difference of the squares, which is not one of two large numbers.
        let height = (at.length_squared() - 1.0) / (distance + 1.0);
        let tan_y = (cam.fov_y * 0.5).tan();
        let tan_x = tan_y * f64::from(view.width) / f64::from(view.height);
        // From metres to unit space, but for a factor, which does not matter.
        let back = DVec3::new(1.0, 1.0, WGS84_B / WGS84_A);
        let [right, down, ahead] = [cam.right(), -cam.up(), cam.forward()].map(|axis| axis.mul_elem(back));
        let sides = [ahead * tan_x + right, ahead * tan_x - right, ahead * tan_y + down, ahead * tan_y - down];
        let under = at * (1.0 / distance);
        let pixel = 2.0 * tan_y / f64::from(view.height);
        let eye = Self {
            at,
            under,
            height,
            rows: [right * (1.0 / tan_x), down * (1.0 / tan_y), ahead],
            sides: sides.map(DVec3::normalize),
            horizon: (1.0 / distance).acos(),
            sight: (height * (2.0 + height)).sqrt(),
            pixel,
            largest: (LARGEST * pixel).min(1.0),
            near: 0.25 * height / (1.0 + tan_x * tan_x + tan_y * tan_y).sqrt(),
            place: [under.x, under.y, under.z].map(|at| at / under.x.abs().max(under.y.abs()).max(under.z.abs())),
            half: f64::from(STEPS) * 0.5 * f64::from(levels - 1).exp2(),
            size: [view.width, view.height],
        };
        let known = eye.rows.iter().chain(&eye.sides).all(|v| v.is_finite()) && height.is_finite() && eye.near.is_finite();
        (known && height > 0.0).then_some(eye)
    }

    /// How far behind the horizon the ground has to go on where tiles end that have squares
    /// of this size, as an angle at the centre.
    ///
    /// The ground that is m behind it is seen above it, mirrored (`shaders/land.vert`), by
    /// m^2 / 2 from as far away as `sight` + m. That has to be a pixel, or samples of a pixel
    /// at the edge of the globe that are in the sky would have none. And the end of a tile is
    /// a straight line from one square to the next, which could come before the horizon if
    /// it were not two squares behind it.
    fn behind(&self, square: f64) -> f64 {
        self.pixel + (self.pixel * (self.pixel + 2.0 * self.sight) + 4.0 * square * square).sqrt()
    }
}

/// A tile that is in the picture.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    tile: Tile,
    /// Its piece of the land. `None`: it is inside of one that is nothing but land.
    node: Option<u32>,
    /// How many times larger it would be drawn than it may be. 0 if there is nothing finer.
    size: f64,
}

impl Candidate {
    const NONE: Self = Self { tile: Tile::whole(0), node: None, size: 0.0 };
}

impl Land {
    /// Adds the land that is in the picture to a frame. Whether there is any. Never
    /// allocates.
    pub fn emit(&self, frame: &mut Frame, view: &View) -> bool {
        let Some(eye) = Eye::new(view, self.levels) else { return false };
        let mut tiles = [Candidate::NONE; MAX_TILES];
        let tiles = self.choose(&eye, &mut tiles);
        for (candidate, sides) in tiles.iter().zip(sides(tiles)) {
            let (first, count, squares) = self.corners(candidate);
            if count > 0 {
                let draw = TileDraw { first, count, push: tile_words(&eye, self.levels, candidate.tile, squares, sides) };
                frame.push_tile(draw).expect("a frame has room for as many tiles as are chosen");
            }
        }
        if frame.tiles().is_empty() {
            return false;
        }
        frame.land = LandDraw { id: self.id, push: land_words(&eye) };
        true
    }

    /// The tiles that together show all land in the picture, none of them too large. If there
    /// would be too many the largest stay as large as they are.
    fn choose<'a>(&self, eye: &Eye, tiles: &'a mut [Candidate; MAX_TILES]) -> &'a [Candidate] {
        let mut count = 0;
        for face in 0..FACES {
            if let Some(candidate) = self.look(eye, Tile::whole(face), Some(u32::from(face))) {
                tiles[count] = candidate;
                count += 1;
            }
        }
        // The largest is replaced by its quarters until all are small enough.
        while let Some(largest) = (0..count).max_by(|a, b| tiles[*a].size.total_cmp(&tiles[*b].size)) {
            if tiles[largest].size <= 1.0 || count + 3 > MAX_TILES {
                break;
            }
            let Candidate { tile, node, .. } = tiles[largest];
            count -= 1;
            tiles[largest] = tiles[count];
            let quarters = node.map_or(0, |node| self.nodes[node as usize].quarters);
            for i in 0..4 {
                if let Some(candidate) = self.look(eye, tile.quarter(i), (quarters != 0).then_some(quarters + i)) {
                    tiles[count] = candidate;
                    count += 1;
                }
            }
        }
        &tiles[..count]
    }

    /// The first of its corners, their number, and squares along a side (as a power of
    /// two). A tile that is nothing but land is one square.
    fn corners(&self, candidate: &Candidate) -> (u32, u32, u32) {
        let level = candidate.tile.level;
        match candidate.node.map(|node| self.nodes[node as usize]).filter(|node| !node.all) {
            Some(node) => (node.first, node.count, squares(level)),
            None => {
                let (first, count) = self.full[usize::from(level)];
                (first, count, 0)
            }
        }
    }

    /// The tile, unless there is nothing of the land in it or it is not in the picture.
    fn look(&self, eye: &Eye, tile: Tile, node: Option<u32>) -> Option<Candidate> {
        let (finer, all) = node.map_or((false, true), |node| {
            let node = self.nodes[node as usize];
            (node.quarters != 0, node.all)
        });
        if !finer && !all && node.is_some_and(|node| self.nodes[node as usize].count == 0) {
            return None;
        }
        // Its neighbours end where it begins, if it is left out.
        let nearest = nearest(tile, eye.under);
        if nearest < (eye.horizon + eye.behind(square(tile.level))).min(PI).cos() {
            return None;
        }
        // Beside the picture, if all of its corners are. Between them the ground is higher by
        // so much at most.
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| tile.at(x, y));
        let middle = tile.at(0.5, 0.5);
        let reach = corners.iter().map(|corner| (*corner - middle).length()).fold(0.0, f64::max);
        let above = 0.5 * reach * reach + 0.01 * reach;
        if eye.sides.iter().any(|side| corners.iter().all(|corner| side.dot(*corner - eye.at) < -above)) {
            return None;
        }
        // The place opposite the viewer is mirrored to everywhere at once. An outline that goes
        // round it goes round the whole picture, and one that passes closer to it than its edges
        // are long goes through the middle. Such a tile is not drawn: only its quarters are, as
        // far as they are not like it. (No face is that has its middle on the viewer's side.)
        let opposite = middle.dot(eye.under) < 0.0 && self::nearest(tile, eye.under * -1.0) > square(tile.level).cos();
        let quarters = finer || (all && tile.level + 1 < self.levels);
        if opposite && !quarters {
            return None;
        }
        let size = if opposite {
            f64::INFINITY
        } else if quarters {
            let across = |a: usize, b: usize| (corners[a] - corners[b]).length();
            let size = across(0, 3).max(across(1, 2)) * core::f64::consts::FRAC_1_SQRT_2;
            // As far away as its nearest place.
            let distance = (eye.height * eye.height + 2.0 * (1.0 + eye.height) * (1.0 - nearest)).sqrt();
            size / (distance * eye.largest)
        } else {
            0.0
        };
        Some(Candidate { tile, node, size })
    }
}

/// The place of a tile that is nearest to the direction `to`, as the cosine of the angle
/// between them. Both are seen from the centre.
fn nearest(tile: Tile, to: DVec3) -> f64 {
    let to = to_face(tile.face, to);
    let ([left, below], [right, above]) = (tile.on_face(0.0, 0.0), tile.on_face(1.0, 1.0));
    let holds = |x: f64, y: f64| (left..=right).contains(&x) && (below..=above).contains(&y);
    if to.z > 0.0 && holds(to.x / to.z, to.y / to.z) {
        return 1.0;
    }
    // Along a side the cosine has at most one hill, and its ends.
    let side = |at: f64, across: f64, along: f64, [from, end]: [f64; 2]| {
        let (a, b) = (at * across + to.z, at * at + 1.0);
        let hill = if a > 0.0 { (along * b / a).clamp(from, end) } else { from };
        [from, hill, end].into_iter().map(|t| (a + t * along) / (b + t * t).sqrt()).fold(-1.0, f64::max)
    };
    let upright = side(left, to.x, to.y, [below, above]).max(side(right, to.x, to.y, [below, above]));
    let level = side(below, to.y, to.x, [left, right]).max(side(above, to.y, to.x, [left, right]));
    upright.max(level).min(1.0)
}

/// The tiles of a picture, to be found by what they are. As many places as twice the most
/// tiles there can be: most are found at once.
struct Found([u8; 2 * MAX_TILES]);

/// No tile.
const NONE: u8 = u8::MAX;
const _: () = assert!(MAX_TILES <= NONE as usize && (2 * MAX_TILES).is_power_of_two());

impl Found {
    fn new(tiles: &[Candidate]) -> Self {
        let mut found = Self([NONE; 2 * MAX_TILES]);
        for (i, candidate) in tiles.iter().enumerate() {
            let place = found.places(candidate.tile).find(|place| found.0[*place] == NONE);
            found.0[place.expect("half of them are free")] = i as u8;
        }
        found
    }

    /// Where it would be, one after the other.
    fn places(&self, tile: Tile) -> impl Iterator<Item = usize> + use<> {
        let number = u64::from(tile.level) << 40 | u64::from(tile.face) << 36 | u64::from(tile.x) << 18 | u64::from(tile.y);
        let first = number.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (u64::BITS - (2 * MAX_TILES).ilog2());
        (0..2 * MAX_TILES).map(move |i| (first as usize + i) % (2 * MAX_TILES))
    }

    fn get(&self, tiles: &[Candidate], tile: Tile) -> Option<usize> {
        let mut there = self.places(tile).map(|place| self.0[place]).take_while(|i| *i != NONE).map(usize::from);
        there.find(|i| tiles[*i].tile == tile)
    }
}

/// For every tile, where one of another level is beside it: four bits for each of its sides.
/// On such a side the coarser of the two has a corner every 2^n steps of this tile.
fn sides(tiles: &[Candidate]) -> [u32; MAX_TILES] {
    let found = Found::new(tiles);
    let mut sides = [0; MAX_TILES];
    for (i, Candidate { tile, .. }) in tiles.iter().enumerate() {
        for side in [RIGHT, LEFT, ABOVE, BELOW] {
            let (mut beyond, back) = tile.beside(side);
            // One of this level, or a coarser one. The finer ones will come to this side.
            for coarser in 0..=tile.level {
                if let Some(other) = found.get(tiles, beyond) {
                    if coarser > 0 {
                        let wide = STEPS.ilog2() - squares(beyond.level);
                        // Tiles that meet are not so different that the corners of this one
                        // are none of the coarser one's: what is much larger is farther away.
                        // Were they, the sides would not meet. (That takes a picture that no
                        // screen has: 65,536 pixels wide and 2 high, from less than a
                        // millionth of a metre up, of a land with 16 levels.)
                        let here = wide + u32::from(coarser);
                        sides[i] |= here.min(STEPS.ilog2()) << (4 * side);
                        sides[other] |= wide << (4 * back);
                    }
                    break;
                }
                beyond = Tile { level: beyond.level.saturating_sub(1), x: beyond.x / 2, y: beyond.y / 2, ..beyond };
            }
        }
    }
    sides
}

/// The one place where this part narrows `f64` to `f32`.
fn word(value: f64) -> u32 {
    (value as f32).to_bits()
}

/// The push constants that all tiles share, as `shaders/land.vert` reads them.
fn land_words(eye: &Eye) -> [u32; LAND_WORDS] {
    let mut push = [0; LAND_WORDS];
    // The picture of a place, given as its distance from the place under the viewer.
    for (to, row) in push.chunks_exact_mut(4).zip(eye.rows) {
        to.copy_from_slice(&[row.x, row.y, row.z, -eye.height * row.dot(eye.under)].map(word));
    }
    push[12..16].copy_from_slice(&[eye.under.x, eye.under.y, eye.under.z, eye.height].map(word));
    push[16..19].copy_from_slice(&eye.place.map(word));
    push[19] = word(1.0 / eye.half);
    push[20..23].copy_from_slice(&eye.place.map(|at| word(at * eye.half - (at * eye.half).floor())));
    push[23] = word(eye.near);
    // A GPU may round what it draws to a sixteenth of a pixel.
    push[24] = word(eye.pixel / 8.0);
    // (No picture is larger than 2^16 pixels.)
    push[25] = eye.size[0] & 0xffff | eye.size[1] << 16;
    push
}

/// The push constants of a tile. `squares`: along its side, as a power of two.
fn tile_words(eye: &Eye, levels: u8, tile: Tile, squares: u32, sides: u32) -> [u32; TILE_WORDS] {
    let finer = u32::from(levels - 1 - tile.level);
    let [across, up, out] = axes(tile.face);
    let half = eye.half as i64;
    // Its lower left corner on the cube.
    let mut corner = [0; 3];
    for (axis, tiles) in [(across, tile.x), (up, tile.y)] {
        corner[axis] = ((i64::from(tiles) * i64::from(STEPS)) << finer) - half;
    }
    corner[out] = if tile.face % 2 == 0 { half } else { -half };
    // From there to the place under the viewer they are less than 2^28.
    let from = |axis: usize| (corner[axis] - (eye.place[axis] * eye.half).floor() as i64) as i32 as u32;
    let kind = out as u32 | u32::from(tile.face % 2) << 2 | finer << 4 | (STEPS.ilog2() - squares) << 8;
    [from(0), from(1), from(2), kind, sides]
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_camera::Camera;
    use atlas_geo::cube::{face_of, from_face};
    use atlas_geo::mosaic::{Builder, Cover, Mosaic, Size};
    use atlas_geo::{Geodetic, ray_ellipsoid};

    struct Random(u64);

    impl Random {
        fn range(&mut self, low: f64, high: f64) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            low + (high - low) * (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
        fn direction(&mut self) -> DVec3 {
            let (z, lon) = (self.range(-1.0, 1.0), self.range(-3.0, 3.0));
            let r = (1.0 - z * z).sqrt();
            DVec3::new(r * lon.cos(), r * lon.sin(), z)
        }
        /// From anywhere, near and far, over the ground and in any direction from up to down.
        fn view(&mut self, [width, height]: [u32; 2]) -> View {
            let mut p = self.direction();
            if self.range(0.0, 1.0) < 0.3 {
                // Close to an edge of the cube.
                p = DVec3::new(p.x, p.x * (1.0 + 10f64.powf(self.range(-5.0, -1.0))), p.z);
            }
            let up = [self.range(-90.0, 10.0), self.range(0.0, 360.0), self.range(10.0, 100.0)].map(f64::to_radians);
            let over = Geodetic { lat: p.z.atan2(p.x.hypot(p.y)), lon: p.y.atan2(p.x), height: 10f64.powf(self.range(0.3, 7.8)) };
            let camera = Camera::from_geodetic(over, up[1], up[0], 0.0, up[2]);
            View { camera, width, height, sun_dir: DVec3::X, sun_illuminance: 1.0, exposure: 1.0 }
        }
        /// Where the most tiles are: towards the horizon, through lenses of 100 degrees to half
        /// a degree.
        fn view_of_the_horizon(&mut self, [width, height]: [u32; 2]) -> View {
            let (p, above) = (self.direction(), 10f64.powf(self.range(0.3, 7.7)));
            let lens = self.range(0.5f64.ln(), 100f64.ln()).exp().to_radians();
            // The horizon is so far below what is level.
            let below = (WGS84_A / (WGS84_A + above)).acos();
            let pitch = (self.range(-0.7, 0.5) * lens - below).max(-0.5 * PI);
            let over = Geodetic { lat: p.z.atan2(p.x.hypot(p.y)), lon: p.y.atan2(p.x), height: above };
            let camera = Camera::from_geodetic(over, self.range(0.0, 2.0 * PI), pitch, 0.0, lens);
            View { camera, width, height, sun_dir: DVec3::X, sun_illuminance: 1.0, exposure: 1.0 }
        }
    }

    /// A world of seven levels. `piece` says what is in each of its pieces, and whether
    /// there is something finer.
    fn world(mut piece: impl FnMut() -> (Cover, bool)) -> (Mosaic, Land) {
        const LEVELS: u8 = 7;
        let mut pieces: Vec<(Cover, bool)> = Vec::new();
        let mut on_level = usize::from(FACES);
        for level in 0..LEVELS {
            let from = pieces.len();
            pieces.extend((0..on_level).map(|_| piece()).map(|(cover, finer)| (cover, finer && level + 1 < LEVELS)));
            on_level = 4 * pieces[from..].iter().filter(|(_, finer)| *finer).count();
        }
        let chains = pieces.iter().filter(|(cover, _)| matches!(cover, Cover::Part { .. })).count();
        let mut builder = Builder::new(LEVELS, Size { pieces: pieces.len(), chains, corners: 2 * chains }).unwrap();
        for (cover, finer) in pieces {
            if matches!(cover, Cover::Part { .. }) {
                [[0, 0], [STEPS, STEPS]].iter().for_each(|corner| builder.corner(*corner).unwrap());
                builder.end_chain().unwrap();
            }
            builder.end_piece(cover, finer).unwrap();
        }
        let mosaic = builder.finish().unwrap();
        let (land, _) = Land::new(&mosaic).unwrap();
        (mosaic, land)
    }

    const COAST: Cover = Cover::Part { corner: false };

    /// A coast in every tile: no picture can need more of them.
    fn coast_everywhere() -> (Mosaic, Land) {
        world(|| (COAST, true))
    }

    /// Land, sea and coasts by chance. Where there is nothing on one level there may be an
    /// island on the next.
    fn patchwork() -> (Mosaic, Land) {
        let mut random = Random(0x9a7c);
        world(|| match random.range(0.0, 10.0) as u32 {
            0 => (Cover::None, true),
            1 => (Cover::All, true),
            2 => (Cover::None, false),
            3 => (Cover::All, false),
            _ => (COAST, true),
        })
    }

    const SIZES: [[u32; 2]; 6] = [[320, 240], [1280, 720], [1080, 2400], [2560, 1440], [3840, 2160], [7680, 4320]];

    /// Where on its face, in tiles from its corner.
    fn within(tile: Tile, s: DVec3) -> Option<[f64; 2]> {
        let q = to_face(tile.face, s);
        let ([left, below], [right, above]) = (tile.on_face(0.0, 0.0), tile.on_face(1.0, 1.0));
        let at = [(q.x / q.z - left) / (right - left), (q.y / q.z - below) / (above - below)];
        (tile.face == face_of(s) && at.iter().all(|at| (0.0..1.0).contains(at))).then_some(at)
    }

    /// Every place on the ground that the picture shows is in one of the tiles, and in one
    /// only, unless there is no land in its part of the globe. They are small enough, and
    /// fit in a frame.
    #[test]
    fn the_tiles_of_a_picture_show_all_of_it_once() {
        let worlds = [patchwork(), coast_everywhere()];
        let mut random = Random(0x5eed);
        // How large the largest tile is where there is no room for more of them.
        let mut most = [0.0f64; SIZES.len()];
        let (mut shown, mut sea, mut full, mut finest) = (0, 0, 0, 0);
        for n in 0..12_000 {
            let (mosaic, land) = &worlds[n / SIZES.len() % 2];
            let view = random.view(SIZES[n % SIZES.len()]);
            let eye = Eye::new(&view, land.levels).expect("above the ground");
            let mut tiles = [Candidate::NONE; MAX_TILES];
            let tiles = land.choose(&eye, &mut tiles);
            let largest = tiles.iter().map(|candidate| candidate.size).fold(0.0, f64::max);
            if largest > 1.0 {
                assert!(tiles.len() + 3 > MAX_TILES, "{largest} with {} tiles for {view:?}", tiles.len());
                full += 1;
                most[n % SIZES.len()] = most[n % SIZES.len()].max(largest);
            }
            finest += tiles.iter().filter(|candidate| candidate.tile.level + 1 == land.levels).count();
            let tan = (view.camera.fov_y * 0.5).tan();
            for _ in 0..40 {
                let [x, y] = [0, 1].map(|_| random.range(-1.0, 1.0));
                let (camera, wide) = (&view.camera, f64::from(view.width) / f64::from(view.height));
                let ray = (camera.forward() + camera.right() * (x * tan * wide) + camera.up() * (y * tan)).normalize();
                let Some((near, _)) = ray_ellipsoid(camera.pos, ray).filter(|(near, _)| *near > 0.0) else { continue };
                let place = to_unit(camera.pos + ray * near);
                match tiles.iter().filter(|candidate| within(candidate.tile, place).is_some()).count() {
                    1 => shown += 1,
                    0 => {
                        let (piece, _) = mosaic.find(place, land.levels - 1);
                        assert_eq!(mosaic.pieces()[piece].cover, Cover::None, "not shown: {place:?} for {view:?}");
                        sea += 1;
                    }
                    more => panic!("{more} tiles at {place:?} for {view:?}"),
                }
            }
        }
        // An outline is off by 0.7 pixels times this. (In two runs of 900,000 such views: never
        // up to a phone's 1080 x 2400, twice at 2560 x 1440, by 2% and by 5%, and up to 1.5
        // times and 3.3 times with more pixels. Towards the horizon: the next test.)
        assert_eq!(most[..3], [0.0; 3]);
        assert!(most[3] < 1.1 && most[4] < 1.5 && most[5] < 3.2, "{most:?}");
        assert!(shown > 200_000 && sea > 50_000 && finest > 50_000 && full > 100, "{shown} {sea} {finest} {full}");
    }

    /// Most tiles are needed towards the horizon where all is land, through a long lens, and by a
    /// phone that is held sideways. There is hardly ever no room for them, and then the largest
    /// tiles are not much too large.
    #[test]
    fn a_phone_hardly_ever_needs_more_tiles_than_there_can_be() {
        let (_, land) = world(|| (Cover::All, false));
        let mut random = Random(0x9403e);
        for (size, pictures, times) in [([1080, 2400], 6, 1.2), ([2400, 1080], 60, 1.5)] {
            // In how many pictures there is no room for all, and how large the largest tile is.
            let (mut full, mut most) = (0, 0.0f64);
            for _ in 0..40_000 {
                let eye = Eye::new(&random.view_of_the_horizon(size), land.levels).expect("above the ground");
                let mut tiles = [Candidate::NONE; MAX_TILES];
                let largest = land.choose(&eye, &mut tiles).iter().map(|candidate| candidate.size).fold(0.0, f64::max);
                (full, most) = (full + u32::from(largest > 1.0), most.max(largest));
            }
            assert!(full <= pictures && most < times, "{size:?}: no room in {full} pictures, up to {most} times too large");
        }
    }

    #[test]
    fn the_nearest_place_of_a_tile_is_none_nearer() {
        let mut random = Random(0xbee);
        for _ in 0..3000 {
            let level = random.range(0.0, 7.0) as u8;
            let one = |random: &mut Random| random.range(0.0, f64::from(1u32 << level)) as u32;
            let tile = Tile { level, face: random.range(0.0, 6.0) as u8, x: one(&mut random), y: one(&mut random) };
            // Far away, and close by.
            let mut to = random.direction();
            if random.range(0.0, 1.0) < 0.7 {
                to = (tile.at(0.5, 0.5) + to * (4.0 / f64::from(1u32 << level))).normalize();
            }
            let nearest = nearest(tile, to);
            let grid = (0..=40).flat_map(|x| (0..=40).map(move |y| tile.at(f64::from(x) / 40.0, f64::from(y) / 40.0)));
            let seen = grid.map(|place| place.dot(to)).fold(-1.0, f64::max);
            // Between two places of the grid it can be nearer by half of their distance.
            let angle = |cosine: f64| cosine.clamp(-1.0, 1.0).acos();
            let apart = 2.0 / f64::from(1u32 << level) / 40.0;
            assert!(nearest >= seen - 1e-12, "{tile:?}, {to:?}: {seen} is nearer than {nearest}");
            assert!(angle(seen) - angle(nearest) < apart, "{tile:?}, {to:?}: {nearest}, but only {seen}");
        }
    }

    /// The steps of the last level from the middle of the cube to a place in a tile, as the
    /// shader finds them from the push constants.
    fn on_cube(eye: &Eye, push: &[u32; TILE_WORDS], q: [i64; 2]) -> [i64; 3] {
        let (kind, finer) = (push[3], push[3] >> 4 & 15);
        let [x, y] = if kind & 4 != 0 { [q[1] << finer, q[0] << finer] } else { q.map(|q| q << finer) };
        let along = [[0, x, y], [y, 0, x], [x, y, 0]][(kind & 3) as usize];
        [0, 1, 2].map(|axis| {
            let from = (eye.place[axis] * eye.half).floor() as i64;
            i64::from(push[axis] as i32) + along[axis] + from
        })
    }

    /// Whatever tile a place belongs to, the same numbers say where it is. That is what keeps
    /// the borders between tiles closed.
    #[test]
    fn a_place_has_the_same_numbers_in_every_tile() {
        let mut random = Random(0xcafe);
        for n in 0..2000 {
            let levels = [7, 2, 16][n % 3];
            let eye = Eye::new(&random.view([1280, 720]), levels).unwrap();
            let level = random.range(0.0, f64::from(levels)) as u8;
            let one = |random: &mut Random| random.range(0.0, f64::from(1u32 << level)) as u32;
            let tile = Tile { level, face: random.range(0.0, 6.0) as u8, x: one(&mut random), y: one(&mut random) };
            let push = tile_words(&eye, levels, tile, 2, 0);
            assert_eq!((push[3] >> 8 & 15, push[4]), (10, 0));
            for q in [[0, 0], [4096, 0], [0, 4096], [4096, 4096], [1, 4095], [1234, 987]] {
                let [u, v] = tile.on_face(q[0] as f64 / 4096.0, q[1] as f64 / 4096.0);
                let p = from_face(tile.face, DVec3::new(u, v, 1.0)) * eye.half;
                assert_eq!(on_cube(&eye, &push, q).map(|at| at as f64), [p.x, p.y, p.z], "{tile:?} at {q:?}");
            }
        }
        // And the place under the viewer is where the numbers begin.
        let eye = Eye::new(&random.view([640, 480]), 7).unwrap();
        let push = land_words(&eye).map(f32::from_bits);
        for axis in 0..3 {
            let steps = (eye.place[axis] * eye.half).floor() + f64::from(push[20 + axis]);
            assert!((steps * f64::from(push[19]) - eye.place[axis]).abs() < 1e-12);
        }
    }

    /// Beside which sides there are tiles of another level, found by comparing every tile
    /// with every other one.
    #[test]
    fn a_side_knows_who_is_beyond() {
        let (_, land) = patchwork();
        let mut random = Random(0xf00d);
        // A side as a stretch on the cube, in whole steps: where it begins and ends.
        let half = 1i64 << 20;
        let stretch = |tile: Tile, side: u8| {
            let ends = match side {
                RIGHT => [(1.0, 0.0), (1.0, 1.0)],
                LEFT => [(0.0, 0.0), (0.0, 1.0)],
                ABOVE => [(0.0, 1.0), (1.0, 1.0)],
                _ => [(0.0, 0.0), (1.0, 0.0)],
            };
            ends.map(|(x, y)| {
                let [u, v] = tile.on_face(x, y);
                let p = from_face(tile.face, DVec3::new(u, v, 1.0)) * half as f64;
                [p.x as i64, p.y as i64, p.z as i64]
            })
        };
        // How long the two have in common.
        let common = |a: [[i64; 3]; 2], b: [[i64; 3]; 2]| {
            let along: Vec<usize> = (0..3).filter(|axis| a[0][*axis] != a[1][*axis]).collect();
            let [axis] = along[..] else { panic!("a side has one direction") };
            let same = (0..3).filter(|k| *k != axis).all(|k| a[0][k] == b[0][k] && a[1][k] == b[1][k]);
            if same { (a[1][axis].min(b[1][axis]) - a[0][axis].max(b[0][axis])).max(0) } else { 0 }
        };
        let (mut coarser, mut finer, mut over_edges) = (0, 0, 0);
        for n in 0..3000 {
            let eye = Eye::new(&random.view(SIZES[n % SIZES.len()]), land.levels).unwrap();
            let mut tiles = [Candidate::NONE; MAX_TILES];
            let tiles = land.choose(&eye, &mut tiles);
            for (i, (candidate, sides)) in tiles.iter().zip(sides(tiles)).enumerate() {
                let tile = candidate.tile;
                let spacing = |tile: Tile| 2 * half / (1 << tile.level) / (1 << squares(tile.level));
                for side in [RIGHT, LEFT, ABOVE, BELOW] {
                    let here = stretch(tile, side);
                    let mut wide = 0;
                    for (_, other) in tiles.iter().enumerate().filter(|(j, _)| *j != i) {
                        let other = other.tile;
                        if other.level != tile.level
                            && [RIGHT, LEFT, ABOVE, BELOW].iter().any(|side| common(here, stretch(other, *side)) > 0)
                        {
                            let of = if other.level < tile.level { other } else { tile };
                            // In steps of this tile.
                            wide = (spacing(of) / (2 * half / (1 << tile.level) / i64::from(STEPS))).ilog2();
                            (coarser, finer) = (coarser + usize::from(of == other), finer + usize::from(of == tile));
                            over_edges += usize::from(other.face != tile.face);
                        }
                    }
                    assert_eq!(sides >> (4 * side) & 15, wide, "side {side} of {tile:?} among {tiles:?}");
                }
            }
        }
        assert!(coarser > 1000 && finer > 1000 && over_edges > 100, "{coarser} {finer} {over_edges}");
    }

    #[test]
    fn a_viewer_who_is_nowhere_sees_no_land() {
        let (_, land) = coast_everywhere();
        let mut random = Random(1);
        let mut frame = Frame::new();
        let good = random.view([320, 240]);
        let with = |change: fn(&mut View)| {
            let mut view = good;
            change(&mut view);
            view
        };
        let nowhere = [
            with(|v| v.camera.pos = DVec3::ZERO),
            with(|v| v.camera.pos = DVec3::new(6.0e6, 0.0, 0.0)),
            with(|v| v.camera.pos.x = f64::NAN),
            with(|v| v.camera.pos.x = f64::INFINITY),
            with(|v| v.camera.fov_y = f64::NAN),
            with(|v| v.height = 0),
            with(|v| (v.width, v.height) = (0, 0)),
        ];
        for view in nowhere {
            assert!(!land.emit(&mut frame, &view), "{view:?}");
            assert_eq!((frame.tiles().len(), frame.push_bytes()), (0, 0));
        }
    }
}
