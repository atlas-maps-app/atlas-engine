//! Which tiles a picture needs, and what the GPU has to know about each of them.

use crate::lines::{Begin, END};
use crate::pieces::{KINDS, List, Lists, Piece, kind_of, line_of, parts_of};
use crate::{Content, LAYERS, Land, bit, dash_bit, dashes_of, line_bit, part_of, squares};
use alloc::vec::Vec;
use atlas_frame::{Features, Frame, LAND_WORDS, LandDraw, Layer, Line, MAX_DENSITY, MAX_TILES, TILE_WORDS, TileDraw, View};
use atlas_geo::cube::{ABOVE, BELOW, FACES, LEFT, RIGHT, Tile, axes, to_face, to_unit};
use atlas_geo::mosaic::{PIXELS, STEPS};
use atlas_geo::strokes::{road_seen_from, seen_from};
use atlas_geo::{WGS84_A, WGS84_B};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use atlas_store::{self as store, Finer, Store};
use core::f64::consts::PI;

/// The largest that a tile is drawn, in pixels in the middle of the picture. An outline is
/// off by 0.7 of them at most (`docs/parts/assembler.md`). Towards the corners of the picture a
/// lens enlarges, and that with it.
const LARGEST: f64 = PIXELS;

/// Half as wide as the widest line is, in pixels of an ordinary screen (`shaders/line.vert`).
const HALF_A_LINE: f64 = 1.5;

/// The side of a square in the middle of a face, on the unit sphere. Elsewhere it is shorter.
fn square(level: u8) -> f64 {
    2.0 / f64::from(1u32 << (u32::from(level) + squares(level)))
}

#[inline(never)]
fn are_finite(vectors: &[DVec3]) -> bool {
    vectors.iter().all(|v| v.is_finite())
}

/// [`View::density`], as far as there are such screens.
fn dense(density: f32) -> f64 {
    // (Not `clamp`, which leaves what is no number as it is.)
    if density >= 1.0 { f64::from(density.min(MAX_DENSITY)) } else { 1.0 }
}

/// The viewer, in unit space (metres divided by the ellipsoid's semi-axes). There the
/// ellipsoid is the unit sphere.
pub(crate) struct Eye {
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
    /// How wide a line is that has one of them on an ordinary screen: [`View::density`], but no less than one.
    density: f64,
    /// A pixel of an ordinary screen that shows the picture as large as people see it, as an angle. What goes by this is the
    /// same however many pixels the picture has, and however many of them are drawn.
    ordinary: f64,
    /// The layers and lines that they look for. All, unless something else is said.
    pub(crate) parts: u8,
    /// How far beside the picture there may be something that is seen in it, as an angle.
    room: f64,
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
        let density = dense(view.density);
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
            density,
            ordinary: pixel * density,
            parts: u8::MAX,
            room: 0.0,
        };
        let known = are_finite(&eye.rows) && are_finite(&eye.sides) && height.is_finite() && eye.near.is_finite();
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

    /// Part of a tile, unless it is not in the picture, nor so close beside it (`room`, as an angle).
    #[inline(never)]
    fn look(&self, tile: Tile, [across, up]: Within, room: f64) -> Option<Seen> {
        // Its neighbours end where it begins, if it is left out.
        let nearest = nearest(tile, [across, up], self.under);
        if nearest < (self.horizon + self.behind(square(tile.level))).min(PI).cos() {
            return None;
        }
        // Beside the picture, if all of its corners are. Between them the ground is higher by
        // so much at most.
        let [left, right, below, over] = [across[0], across[1], up[0], up[1]];
        let corners = [tile.at(left, below), tile.at(right, below), tile.at(left, over), tile.at(right, over)];
        let middle = tile.at(0.5 * (across[0] + across[1]), 0.5 * (up[0] + up[1]));
        let reach = corners.iter().map(|corner| (*corner - middle).length()).fold(0.0, f64::max);
        let mut above = 0.5 * reach * reach + 0.01 * reach;
        if room > 0.0 {
            above += room * ((middle - self.at).length() + reach);
        }
        let beside = self.sides.iter().any(|side| corners.iter().all(|corner| side.dot(*corner - self.at) < -above));
        (!beside).then_some(Seen { corners, middle, nearest })
    }

    /// How near to the place under the viewer is what a part has in a tile, as in [`Seen`], unless it is not in
    /// the picture.
    fn nearest(&self, tile: Tile, content: &Content, room: f64) -> Option<f64> {
        self.look(tile, within(content), room).map(|seen| seen.nearest)
    }
}

/// Part of a tile: from where to where, across and up, in tiles from its lower left corner.
type Within = [[f64; 2]; 2];
const WHOLE: Within = [[0.0, 1.0]; 2];

/// Part of a tile that is in the picture, on the unit sphere.
struct Seen {
    corners: [DVec3; 4],
    middle: DVec3,
    /// How far it is from the place under the viewer to the nearest of it: the cosine of the
    /// angle at the centre.
    nearest: f64,
}

impl Eye {
    /// The place opposite the viewer is mirrored to everywhere at once. An outline that goes
    /// round it goes round the whole picture, and one that passes closer to it than its edges
    /// are long goes through the middle. Such a tile is not drawn: only its quarters are, as
    /// far as they are not like it. (No face is that has its middle on the viewer's side.)
    fn is_opposite(&self, tile: Tile, middle: DVec3) -> bool {
        middle.dot(self.under) < 0.0 && nearest(tile, WHOLE, self.under * -1.0) > square(tile.level).cos()
    }

    /// About how many of the pixels that are drawn a tile takes, seen as slanting as its middle is. (Its quarters take
    /// as many together, or as good as.)
    pub(crate) fn pixels(&self, tile: Tile) -> u32 {
        let (middle, [u, v]) = (tile.at(0.5, 0.5), tile.on_face(0.5, 0.5));
        let to = middle - self.at;
        let far = to.length().max(self.height);
        let (across, slant) = (2.0 / (f64::from(1u32 << tile.level) * far * self.pixel), (to.dot(middle) / far).abs().max(0.02));
        // What is farther out on a face is smaller on the sphere, for it is farther from the centre, and slanting.
        let out = (1.0 + u * u + v * v).sqrt();
        let pixels = across * across * slant / (out * out * out);
        pixels.min(f64::from(self.size[0]) * f64::from(self.size[1])).max(1.0) as u32
    }

    /// How large a tile is against what it may be. If that is more than 1 its quarters are drawn. (The one opposite the
    /// viewer has no size.)
    fn size(&self, seen: &Seen) -> f64 {
        let across = |a: usize, b: usize| (seen.corners[a] - seen.corners[b]).length();
        let size = across(0, 3).max(across(1, 2)) * core::f64::consts::FRAC_1_SQRT_2;
        // As far away as its nearest place.
        size / (self.distance(seen.nearest) * self.largest)
    }

    /// How far it is from the viewer to a place that is so far from the one under them (as in
    /// [`Seen::nearest`]).
    fn distance(&self, nearest: f64) -> f64 {
        (self.height * self.height + 2.0 * (1.0 + self.height) * (1.0 - nearest)).sqrt()
    }
}

/// The slot of a block that is not there.
const NOWHERE: u32 = u32::MAX;

/// What was found of a tile, for each kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Here([Option<store::Found>; KINDS]);

/// A tile that is in the picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Candidate {
    pub(crate) tile: Tile,
    here: Here,
    /// The parts that have an outline in it, or lines, and those that cover all of it.
    outline: u8,
    all: u8,
    /// How many times larger it would be drawn than it may be. 0 if there is nothing finer.
    size: f64,
}

impl Candidate {
    pub(crate) const NONE: Self = Self { tile: Tile::whole(0), here: Here([None; KINDS]), outline: 0, all: 0, size: 0.0 };

    fn covers(&self, layer: Layer) -> bool {
        self.all & bit(layer) != 0
    }

    /// Whether nothing can be seen of the land in it, nor of the lakes: all of it is under ice,
    /// or all of it is a lake.
    fn is_hidden(&self) -> bool {
        self.covers(Layer::Ice) || (self.covers(Layer::Land) && self.covers(Layer::Lakes))
    }
}

/// All that there is on the ground, or as much of it as is there: tiles, from the faces of the cube down to
/// where there is nothing finer, and what the parts have in them. What of that is drawn, and how, is the
/// same for both.
#[derive(Clone, Copy)]
pub(crate) struct There<'a> {
    pub lists: &'a Lists,
    /// Where the blocks are that are there. `None`: everything is, and each layer is one block.
    pub store: Option<&'a Store>,
}

impl<'a> There<'a> {
    /// What there is of a tile.
    pub(crate) fn here(&self, tile: Tile) -> Here {
        Here(self.lists.kinds.map(|layer| Some(self.find(layer?, tile))))
    }

    /// The same of one layer.
    #[inline(never)]
    fn find(&self, layer: usize, tile: Tile) -> store::Found {
        // (Of a layer whose first block is not there nobody knows anything but that it is missing.)
        let nothing = |finer| store::Found { slot: NOWHERE, piece: 0, level: 0, finer };
        match self.store {
            Some(store) => store.find(layer, tile).unwrap_or_else(nothing),
            None => {
                let face = self.whole(layer as u32, tile.face.into(), 0);
                let quarters = (0..tile.level).rev().map(|to| (tile.y >> to & 1) << 1 | tile.x >> to & 1);
                quarters.fold(face, |found, i| self.quarter(found, i))
            }
        }
    }

    /// A piece of a layer that is there as a whole.
    fn whole(&self, slot: u32, piece: u32, level: u8) -> store::Found {
        let is_last = self.lists.quarters[slot as usize][piece as usize] == 0;
        store::Found { slot, piece, level, finer: if is_last { Finer::Nothing } else { Finer::Here } }
    }

    /// What there is of a quarter of a tile. If that is nothing finer it is what there is of the tile.
    fn quarter(&self, found: store::Found, i: u32) -> store::Found {
        match self.store {
            Some(store) => store.quarter(found, i),
            None if found.finer == Finer::Nothing => found,
            None => self.whole(found.slot, self.lists.quarters[found.slot as usize][found.piece as usize] + i, found.level + 1),
        }
    }

    #[inline(never)]
    fn below(&self, here: Here, i: u32) -> Here {
        Here(here.0.map(|found| Some(self.quarter(found?, i))))
    }

    fn piece(&self, found: store::Found) -> (&'a List, Piece) {
        const EMPTY: &List = &List { pieces: Vec::new(), contents: Vec::new(), begins: Vec::new() };
        let list = self.lists.lists.get(found.slot as usize).unwrap_or(EMPTY);
        (list, list.pieces.get(found.piece as usize).copied().unwrap_or_default())
    }

    /// Of a tile: the parts that have more to say about its quarters, or may have because what they have in it
    /// is missing, those that have an outline in it, or lines, and those that cover all of it.
    fn sets(&self, tile: Tile, here: Here) -> [u8; 3] {
        let [mut finer, mut outline, mut all] = [0; 3];
        for (kind, found) in here.0.iter().enumerate() {
            let Some(found) = found else { continue };
            let (_, piece) = self.piece(*found);
            let is_own = found.level == tile.level;
            if found.finer != Finer::Nothing {
                // (What is missing may have anything in it. Of a layer of which nothing is there that is all.)
                finer |= if is_own && piece.finer != 0 { piece.finer } else { parts_of(kind) };
            }
            outline |= if is_own { piece.outline } else { 0 };
            all |= piece.all;
        }
        [finer, outline, all]
    }

    /// What a part has in a tile, if it has an outline there, or lines.
    fn content(&self, here: Here, part: usize) -> Option<Content> {
        let (list, piece) = self.piece(here.0[kind_of(part)]?);
        if piece.outline & 1 << part == 0 {
            return None;
        }
        // The dashes of a kind come first.
        let is_second = part < KINDS && line_of(part).is_some_and(|line| piece.outline & dash_bit(line) != 0);
        list.contents.get(piece.contents as usize + usize::from(is_second)).copied()
    }

    /// Where the lines of each rank begin, of what [`content`](Self::content) says. The last says where they
    /// end.
    pub(crate) fn begins(&self, here: Here, part: usize) -> &'a [Begin] {
        let (Some(lines), Some(found)) = (self.content(here, part), here.0[kind_of(part)]) else { return &[] };
        &self.piece(found).0.begins[lines.first as usize..][..lines.count as usize]
    }

    /// The first word of what a part has in a tile is behind so many others.
    fn from(&self, here: Here, part: usize) -> u32 {
        here.0[kind_of(part)].map_or(0, |found| self.lists.from + found.slot * self.lists.apart)
    }

    /// If what a part has in a tile is missing, and in one above it is an outline or are lines, which can be
    /// drawn instead: the level of that.
    fn behind(&self, tile: Tile, here: Here, part: usize) -> Option<u8> {
        let found = here.0[kind_of(part)].filter(|found| found.level < tile.level)?;
        let is_missing = matches!(found.finer, Finer::Missing | Finer::Refused);
        (is_missing && self.piece(found).1.outline != 0).then_some(found.level)
    }

    /// Who looks for those layers and lines only that are on. The others are as if there were no data. `None`
    /// for one who sees none of the ground, or is nowhere.
    ///
    /// `share` is how many pixels the view has where people see one ([`Frame::share`]): the ground has the detail that
    /// is seen in the picture, not less because the world is drawn smaller and enlarged.
    pub(crate) fn eye(&self, view: &View, share: f64, features: Features) -> Option<Eye> {
        let mut eye = Eye::new(view, self.lists.levels)?;
        // A pixel of the picture, and how dense those are: on an ordinary screen that is less than one in a smaller world. (As an
        // f32 it is the very number that the picture has, or as good as that. Else dashes could get tiles of their own.)
        let (pixel, density) = (eye.pixel * share, dense((f64::from(view.density) / share) as f32));
        eye.largest = (LARGEST * pixel).min(1.0);
        eye.ordinary = pixel * density;
        // (No line is narrower than a pixel that is drawn.)
        eye.density = (density * share).max(1.0);
        eye.parts = Layer::ALL.into_iter().filter(|layer| features.contains(layer.feature())).fold(0, |set, layer| set | bit(layer));
        let lines = Line::ALL.into_iter().filter(|line| features.contains(line.feature())).fold(0, |set, line| set | line_bit(line));
        let lines = lines & self.lists.parts;
        if lines != 0 {
            eye.parts |= lines;
            // Half a line's width, and a pixel for its soft edge.
            eye.room = (HALF_A_LINE * eye.density + 1.0) * eye.pixel;
        }
        Some(eye)
    }

    /// Adds what is in a picture to a frame. Whether there is any. Never allocates.
    ///
    /// (The one who calls it may be compiled to be small. Made a part of that, this would be, too, and take
    /// longer.)
    #[inline(never)]
    pub(crate) fn draw(&self, frame: &mut Frame, eye: &Eye) -> bool {
        let mut room = [Candidate::NONE; MAX_TILES];
        let tiles = self.choose(eye, &mut room);
        let all = sides(tiles);
        let is_on = |layer: &Layer| eye.parts & bit(*layer) != 0;
        let is_behind = Layer::ALL.map(|layer| is_on(&layer) && self.is_behind(tiles, layer as usize));
        for layer in Layer::ALL.into_iter().filter(is_on) {
            let (own, mut room);
            let (mut tiles, mut sides) = (tiles, &all);
            if is_behind[layer as usize] {
                room = [Candidate::NONE; MAX_TILES];
                tiles = self.there(eye, bit(layer), tiles, true, &mut room);
                own = self::sides(tiles);
                sides = &own;
            }
            for (candidate, sides) in tiles.iter().zip(*sides) {
                let (first, count, squares) = self.corners(candidate, layer);
                // (What lies over a tile as a whole does not where a coarser outline is drawn in place of that.)
                let is_hidden = layer != Layer::Ice && candidate.is_hidden() && is_behind == [false; LAYERS];
                if count == 0 || is_hidden || self.is_beside(eye, candidate, layer) {
                    continue;
                }
                let mut push = tile_words(eye, self.lists.levels, candidate.tile, squares, sides);
                if layer == Layer::Lakes {
                    push[3] |= LESS;
                }
                frame.push_tile_of(layer, TileDraw { first, count, push }).expect("a frame has room for as many tiles as are chosen");
            }
        }
        // (Whose picture it is says it also if there is nothing of it in sight.)
        frame.land = LandDraw { id: self.lists.id, push: land_words(eye) };
        self.emit_lines(frame, eye, tiles);
        frame.has_ground()
    }

    /// Adds the lines that are in the picture, of these parts, in these tiles.
    ///
    /// A dash has as many steps in every tile, and so has a gap. On a finer screen a line is so many
    /// times as many pixels wide, and its dashes have to be as many times as long, or their round ends
    /// would close the gaps. So there they are drawn in tiles of their own, that may be as many times
    /// as large. The same goes for a picture of few rows, and for a wide lens: no tile of the land is
    /// larger than it is far away, and there it has fewer pixels for that. Everything else keeps the
    /// detail that it has.
    fn emit_lines(&self, frame: &mut Frame, eye: &Eye, tiles: &[Candidate]) {
        let with = |tiles: &[Candidate], part: u8| tiles.iter().filter(|tile| tile.outline & part != 0).count();
        let (on, largest) = (eye.parts, LARGEST * eye.ordinary);
        let is_larger = largest > eye.largest;
        let of_others = |parts: u8| Eye { parts, largest, ..*eye };
        for line in Line::ALL.into_iter().filter(|line| on & line_bit(*line) != 0) {
            let (whole, dashes) = (1 << part_of(line), dash_bit(line));
            let [mut room, mut own, mut own_others];
            let mut tiles = tiles;
            if self.is_behind(tiles, part_of(line)) {
                own = [Candidate::NONE; MAX_TILES];
                tiles = self.there(eye, whole | dashes, tiles, false, &mut own);
            }
            // What is drawn in the tiles of the land, and the tiles for the rest.
            let (mut here, mut others, mut rest) = (whole | dashes, &[][..], dashes);
            if is_larger && on & dashes != 0 {
                (room, here) = ([Candidate::NONE; MAX_TILES], whole);
                loop {
                    others = self.choose(&of_others(rest), &mut room);
                    if self.is_behind(others, part_of(line)) {
                        own_others = [Candidate::NONE; MAX_TILES];
                        others = self.there(eye, rest, others, false, &mut own_others);
                    }
                    if with(tiles, here) + with(others, rest) <= MAX_TILES {
                        break;
                    }
                    // A frame has no room for so many tiles: the other lines have to be content with the
                    // larger ones.
                    (here, rest) = (0, whole | dashes);
                }
            }
            let others = others.iter().map(|tile| (tile, rest));
            for (candidate, parts) in tiles.iter().map(|tile| (tile, here)).chain(others) {
                // (Who looks for dashes only has not asked what covers a tile.)
                let all = || self.sets(candidate.tile, candidate.here)[2] & on;
                let is_hidden = || line == Line::Rivers && Candidate { all: all(), ..*candidate }.is_hidden();
                if let Some((first, count)) = self.lines(eye, candidate, line, parts).filter(|_| !is_hidden()) {
                    let mut push = tile_words(eye, self.lists.levels, candidate.tile, 0, 0);
                    push[3] |= match line {
                        Line::Rivers => 0,
                        Line::Borders => BORDER,
                        Line::Roads => ROAD,
                    };
                    push[4] = word(eye.density);
                    frame.push_line(line, TileDraw { first, count, push }).expect("a frame has room for as many tiles as are chosen");
                }
            }
        }
    }

    /// The tiles that together show all there is in the picture, none of them too large. If
    /// there would be too many the largest stay as large as they are. They are the same for all
    /// layers, so there is one choice, and one for each side which corners are on it.
    fn choose<'t>(&self, eye: &Eye, tiles: &'t mut [Candidate; MAX_TILES]) -> &'t [Candidate] {
        let mut count = 0;
        for face in 0..FACES {
            if let Some(candidate) = self.look(eye, Tile::whole(face), self.here(Tile::whole(face))) {
                tiles[count] = candidate;
                count += 1;
            }
        }
        // The largest is replaced by its quarters until all are small enough.
        while let Some(largest) = (0..count).max_by(|a, b| tiles[*a].size.total_cmp(&tiles[*b].size)) {
            if tiles[largest].size <= 1.0 || count + 3 > MAX_TILES {
                break;
            }
            let Candidate { tile, here, .. } = tiles[largest];
            count -= 1;
            tiles[largest] = tiles[count];
            for i in 0..4 {
                if let Some(candidate) = self.look(eye, tile.quarter(i), self.below(here, i)) {
                    tiles[count] = candidate;
                    count += 1;
                }
            }
        }
        if self.store.is_some() {
            for Candidate { tile, here, size, .. } in &tiles[..count] {
                // (Those that are as large as they should be are asked for at once.)
                let weight = if *size > 0.0 && *size <= 1.0 { eye.pixels(*tile) } else { self.takes(eye, *tile) };
                // (At least 1: none of its quarters may be in the picture though it is, and what does not matter is never
                // read. Then one of a much coarser level would be drawn for it, and for all others that are in that.)
                self.want_of(eye.parts, *tile, *here, weight.max(1));
            }
        }
        &tiles[..count]
    }

    /// About how many pixels of the picture a tile takes that somebody goes no further down from: as many as all those
    /// together that they would come to if they did not know that nothing is finer in it. So the blocks that it is in matter as
    /// much as they did while they were missing, and none goes for one that it has gone for itself.
    fn takes(&self, eye: &Eye, tile: Tile) -> u32 {
        let Some(seen) = eye.look(tile, WHOLE, eye.room) else { return 0 };
        let is_small = !eye.is_opposite(tile, seen.middle) && eye.size(&seen) <= 1.0;
        if is_small || tile.level + 1 >= self.lists.levels {
            return eye.pixels(tile);
        }
        (0..4).fold(0, |all, i| self.takes(eye, tile.quarter(i)).saturating_add(all))
    }

    /// Wants what was found of some parts in a tile.
    pub(crate) fn want_of(&self, parts: u8, tile: Tile, here: Here, weight: u32) {
        for (kind, found) in here.0.into_iter().enumerate() {
            if let (Some(store), Some(layer), Some(found)) =
                (self.store, self.lists.kinds[kind], found.filter(|_| parts & parts_of(kind) != 0))
            {
                store.want_found(layer, Some(found).filter(|found| found.slot != NOWHERE), tile.level, weight);
            }
        }
    }

    /// Whether something finer of a part is missing in any of the tiles.
    #[inline(never)]
    fn is_behind(&self, tiles: &[Candidate], part: usize) -> bool {
        self.store.is_some() && tiles.iter().any(|candidate| self.behind(candidate.tile, candidate.here, part).is_some())
    }

    /// The tiles of a picture for one layer, or one kind of line (`parts`), of which something finer is
    /// missing: in place of some of them the ones above them that are there.
    ///
    /// Areas have to `meet` at the sides of their tiles, where one of them may have more corners than the
    /// other, but not very many more ([`sides`]). So what is next to one of those that are above is no finer
    /// than that allows.
    ///
    /// And closer to the viewer than a square of the coarser one it is no finer at all. A side that goes past there has
    /// a corner far ahead and the next one far behind, and in the picture they are as good as in one place. They are
    /// rounded, and where the line goes that they make depends on that (`shaders/land.vert`). The corners that only
    /// the finer one has are not on it: the ground would be open between the two. (Where nothing is missing no two levels
    /// meet there: what is much larger is farther away.)
    #[inline(never)]
    fn there<'t>(&self, eye: &Eye, parts: u8, tiles: &[Candidate], meet: bool, own: &'t mut [Candidate; MAX_TILES]) -> &'t [Candidate] {
        let part = parts.trailing_zeros() as usize;
        // The level of the tile that is drawn for each of them.
        let mut levels = [0; MAX_TILES];
        for (level, Candidate { tile, here, .. }) in levels.iter_mut().zip(tiles) {
            *level = self.behind(*tile, *here, part).unwrap_or(tile.level);
        }
        let found = Found::new(tiles);
        let mut before = [0; MAX_TILES];
        while meet && levels != before {
            before = levels;
            for (one, Candidate { tile, .. }) in tiles.iter().enumerate() {
                for other in [RIGHT, LEFT, ABOVE, BELOW].into_iter().filter_map(|side| Some(found.beside(tiles, *tile, side)?.0)) {
                    let coarser = levels[one].min(levels[other]);
                    let is_close = |tile: Tile| eye.distance(nearest(tile, WHOLE, eye.under)) < square(coarser);
                    let is_past = levels[one] != levels[other] && is_close(*tile) && is_close(tiles[other].tile);
                    let finest = if is_past { coarser } else { coarser + squares(coarser) as u8 };
                    levels[one] = levels[one].min(finest);
                    levels[other] = levels[other].min(finest);
                }
                if levels[one] < tile.level {
                    // What is above it has more in it than this one, and that is not to be drawn twice.
                    let above = tile.above(levels[one]);
                    for (level, Candidate { tile, .. }) in levels.iter_mut().zip(tiles) {
                        if *level > above.level && tile.above(above.level) == above {
                            *level = above.level;
                        }
                    }
                }
            }
        }
        let mut count = 0;
        for (candidate, level) in tiles.iter().zip(levels) {
            let mut candidate = *candidate;
            if level < candidate.tile.level {
                let tile = candidate.tile.above(level);
                // (Were it drawn its outlines would go everywhere. Its quarters could be, but they are not there.)
                if own[..count].iter().any(|other| other.tile == tile) || eye.is_opposite(tile, tile.at(0.5, 0.5)) {
                    continue;
                }
                let here = self.here(tile);
                let [_, outline, all] = self.sets(tile, here);
                candidate = Candidate { tile, here, outline: outline & parts, all: all & parts, size: 0.0 };
            }
            own[count] = candidate;
            count += 1;
        }
        &own[..count]
    }

    /// Whether what a layer has in a tile that is in the picture is not in the picture. Most
    /// tiles reach beyond it.
    fn is_beside(&self, eye: &Eye, candidate: &Candidate, layer: Layer) -> bool {
        let outline = self.content(candidate.here, layer as usize).filter(|_| candidate.outline & bit(layer) != 0);
        outline.is_some_and(|outline| eye.nearest(candidate.tile, &outline, 0.0).is_none())
    }

    /// The first corner of the lines in a tile that are to be drawn, and how many. Lines of higher
    /// ranks than that cannot be seen from as far away as the viewer is. `parts`: those that are drawn as
    /// a whole, or dashes, or both.
    fn lines(&self, eye: &Eye, candidate: &Candidate, line: Line, parts: u8) -> Option<(u32, u32)> {
        let mut all: Option<(u32, u32)> = None;
        let seen_from = if line == Line::Roads { road_seen_from } else { seen_from };
        for (part, is_dashed) in [(dashes_of(line), true), (Some(part_of(line)), false)] {
            let Some(part) = part.filter(|part| parts & 1 << part != 0) else { continue };
            let Some(lines) = self.content(candidate.here, part) else { continue };
            let Some(nearest) = eye.nearest(candidate.tile, &lines, eye.room) else { continue };
            // As many metres as a pixel of an ordinary screen would show there.
            let pixel = eye.distance(nearest) * eye.ordinary * WGS84_A;
            let begins = self.begins(candidate.here, part);
            // Dashes that can be seen are the last ones, and lines the first.
            let turn = begins.iter().find(|begin| begin.rank == END || (seen_from(begin.rank) > pixel) == is_dashed)?.at;
            let (from, to) = if is_dashed { (turn, begins[begins.len() - 1].at) } else { (begins[0].at, turn) };
            if from < to {
                // (Where the dashes end the lines begin.)
                let (first, count) = all.unwrap_or((from, 0));
                all = Some((first, count + to - from));
            }
        }
        all.map(|(first, count)| (self.from(candidate.here, part_of(line)) + first, count))
    }

    /// The first of a layer's corners there, their number, and squares along a side (as a power
    /// of two). A tile that is covered as a whole is one square.
    fn corners(&self, candidate: &Candidate, layer: Layer) -> (u32, u32, u32) {
        let level = candidate.tile.level;
        if candidate.covers(layer) {
            let (first, count) = self.lists.full[usize::from(level)];
            (first, count, 0)
        } else if let Some(outline) = self.content(candidate.here, layer as usize).filter(|_| candidate.outline & bit(layer) != 0) {
            (self.from(candidate.here, layer as usize) + outline.first, outline.count, squares(level))
        } else {
            (0, 0, 0)
        }
    }

    /// The tile, unless there is nothing in it or it is not in the picture. `here`: what there is of it.
    fn look(&self, eye: &Eye, tile: Tile, here: Here) -> Option<Candidate> {
        let [finer, outline, all] = self.sets(tile, here).map(|set| set & eye.parts);
        let is_empty = finer | outline | all == 0;
        if is_empty && self.store.is_none() {
            return None;
        }
        let seen = eye.look(tile, WHOLE, eye.room)?;
        let opposite = eye.is_opposite(tile, seen.middle);
        let quarters = finer | all != 0 && tile.level + 1 < self.lists.levels;
        if is_empty || (opposite && !quarters) {
            if self.store.is_some() {
                self.want_of(eye.parts, tile, here, self.takes(eye, tile));
            }
            return None;
        }
        let size = if opposite {
            f64::INFINITY
        } else if quarters {
            eye.size(&seen)
        } else {
            0.0
        };
        Some(Candidate { tile, here, outline, all, size })
    }
}

impl Land {
    pub(crate) fn there(&self) -> There<'_> {
        There { lists: &self.lists, store: None }
    }

    /// Adds the land that is in the picture to a frame, and all that is on it. Whether there
    /// is any. Never allocates.
    pub fn emit(&self, frame: &mut Frame, view: &View) -> bool {
        self.emit_parts(frame, view, Features::LAND.with(Features::LAKES).with(Features::ICE))
    }

    /// The same of those layers only that are on. The others are as if there were no data.
    pub fn emit_parts(&self, frame: &mut Frame, view: &View, features: Features) -> bool {
        let there = self.there();
        there.eye(view, frame.share(), features).is_some_and(|eye| there.draw(frame, &eye))
    }
}

fn within(content: &Content) -> Within {
    content.within.map(|ends| ends.map(|at| f64::from(at) / f64::from(STEPS)))
}

/// The place in a part of a tile that is nearest to the direction `to`, as the cosine of the
/// angle between them. Both are seen from the centre.
#[inline(never)]
fn nearest(tile: Tile, [across, up]: Within, to: DVec3) -> f64 {
    let to = to_face(tile.face, to);
    let ([left, below], [right, above]) = (tile.on_face(across[0], up[0]), tile.on_face(across[1], up[1]));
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

    /// The one that is beside a tile on one of its sides, if it is of this level or a coarser one. (Finer ones
    /// will come to this side.) And on which of its sides that is, and how many levels it is coarser.
    fn beside(&self, tiles: &[Candidate], tile: Tile, side: u8) -> Option<(usize, u8, u8)> {
        let (beyond, back) = tile.beside(side);
        (0..=tile.level).find_map(|coarser| Some((self.get(tiles, beyond.above(tile.level - coarser))?, back, coarser)))
    }
}

/// For every tile, where one of another level is beside it: four bits for each of its sides.
/// On such a side the coarser of the two has a corner every 2^n steps of this tile.
fn sides(tiles: &[Candidate]) -> [u32; MAX_TILES] {
    let found = Found::new(tiles);
    let mut sides = [0; MAX_TILES];
    for (i, Candidate { tile, .. }) in tiles.iter().enumerate() {
        for side in [RIGHT, LEFT, ABOVE, BELOW] {
            if let Some((other, back, coarser)) = found.beside(tiles, *tile, side).filter(|(.., coarser)| *coarser > 0) {
                let wide = STEPS.ilog2() - squares(tiles[other].tile.level);
                // Tiles that meet are not so different that the corners of this one
                // are none of the coarser one's: what is much larger is farther away.
                // Were they, the sides would not meet. (That takes a picture that no
                // screen has, of fewer than ten rows, or a lens of more than 165
                // degrees.)
                let here = wide + u32::from(coarser);
                sides[i] |= here.min(STEPS.ilog2()) << (4 * side);
                sides[other] |= wide << (4 * back);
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

/// Areas are drawn to so many pixels more than the picture has on both sides of it, where they are not
/// drawn to twice as many.
const AROUND: u32 = 4;

/// The push constants that all tiles of areas share, for the picture and half as much again on every side
/// of it, and how large that is. Its middle is the picture's, and what is around the picture is thrown
/// away. `most` is what a GPU can draw to.
///
/// Not every driver leaves alone what goes on beyond the picture. SwiftShader and Mesa's llvmpipe cut a
/// triangle off where the picture ends, and work out in 32 bits where that is. A side of a tile has
/// corners every 50 km, and may pass by right before somebody's feet: what it is off by there, some
/// millimetres, may be some pixels, and by so many the land ended before the picture did. Cut off
/// farther out nobody sees that (`docs/parts/land.md`, "Cut off beside the picture").
///
/// It is twice the picture because half of a number is exact. The shader rounds as it does for the
/// picture alone, and every corner stays where it was, to the last bit. A picture that is too wide for
/// that, or too high, gets four pixels more there, or as many as there are, and is rounded once more. So
/// is one with an odd number of pixels: twice as many would begin in the middle of a pixel, and a GPU may
/// round where a viewport begins to a whole one (`viewportSubPixelBits`).
pub fn with_pixels_around(land: &LandDraw, most: u32) -> ([u32; LAND_WORDS], [u32; 2]) {
    let mut push = land.push;
    let picture = [push[25] & 0xffff, push[25] >> 16];
    let most = most.min(0xffff);
    let larger = picture.map(|size| {
        let twice = 2 * size;
        if size % 2 == 0 && twice <= most { twice } else { size + 2 * AROUND.min(most.saturating_sub(size) / 2) }
    });
    // What was at the side of the picture is so much closer to the middle.
    for (i, row) in push[..8].chunks_exact_mut(4).enumerate() {
        let closer = picture[i] as f32 / larger[i] as f32;
        row.iter_mut().for_each(|x| *x = (f32::from_bits(*x) * closer).to_bits());
    }
    push[25] = larger[0] | larger[1] << 16;
    (push, larger)
}

/// In the fourth of a tile's words: its triangles go the other way round. (Of a tile of an area.)
const LESS: u32 = 1 << 3;
/// The same bit in a tile of lines: they are borders.
const BORDER: u32 = 1 << 3;
/// And another one: they are roads. (In a tile of an area it says how many squares there are.)
const ROAD: u32 = 1 << 8;

/// The push constants of a tile. `squares`: along its side, as a power of two.
#[inline(never)]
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
    use crate::tests::DASHES;
    use crate::{Ground, Lines};
    use atlas_camera::Camera;
    use atlas_geo::cube::{face_of, from_face};
    use atlas_geo::mosaic::{Builder, Cover, Mosaic, Size};
    use atlas_geo::strokes::{self, Strokes};
    use atlas_geo::{Geodetic, ray_ellipsoid};
    use core::array::from_fn;
    use std::collections::HashSet;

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
            View { camera, width, height, density: 1.0, sun_dir: DVec3::X, sun_illuminance: 1.0, exposure: 1.0 }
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
            View { camera, width, height, density: 1.0, sun_dir: DVec3::X, sun_illuminance: 1.0, exposure: 1.0 }
        }
    }

    /// Areas are drawn to twice the picture, to the last bit: halves of the same numbers, times twice as
    /// much. What a GPU cannot draw twice as wide, or twice as high, gets four pixels more there, or as
    /// many as there are, and so does an odd number of pixels. In all of them the picture is the middle:
    /// it begins at a whole pixel, and all that is in it is as far from the middle as before, and as large.
    #[test]
    fn the_picture_is_the_middle_of_a_larger_one() {
        let mut random = Random(0xa2_0d4d);
        let sizes = [
            ([360, 800], 4096, [720, 1600]),
            ([641, 2048], 4096, [649, 4096]),
            ([1440, 3200], 4096, [2880, 3208]),
            ([8192, 16], 8192, [8192, 32]),
            ([4093, 4095], 4096, [4095, 4095]),
            ([4096, 4088], 4096, [4096, 4096]),
            // (More than fit into 16 bits nobody can ask for.)
            ([640, 65_535], u32::MAX, [1280, 65_535]),
        ];
        // Where a place is drawn, in pixels from the middle, by what the shader is told.
        let drawn = |push: &[u32; LAND_WORDS], size: [u32; 2], place: DVec3| {
            let [across, down, depth] = [0, 4, 8].map(|row| {
                let [x, y, z, w] = from_fn(|i| f64::from(f32::from_bits(push[row + i])));
                DVec3::new(x, y, z).dot(place) + w
            });
            [across, down].iter().zip(size).map(|(p, size)| 0.5 * f64::from(size) * p / depth).collect::<Vec<_>>()
        };
        for (picture, most, larger) in sizes {
            for _ in 0..200 {
                let view = random.view(picture);
                let eye = Eye::new(&view, 7).expect("above the ground");
                let land = LandDraw { id: 1, push: land_words(&eye) };
                let (push, size) = with_pixels_around(&land, most);
                assert_eq!((size, push[25]), (larger, larger[0] | larger[1] << 16));
                assert!((0..2).all(|i| (size[i] - picture[i]) % 2 == 0), "begins at a whole pixel");
                assert_eq!(push[8..25], land.push[8..25], "what does not depend on how large it is");
                for i in (0..8).filter(|i| size[i / 4] == 2 * picture[i / 4]) {
                    assert_eq!(2.0 * f32::from_bits(push[i]), f32::from_bits(land.push[i]), "half of number {i}");
                }
                // (The axes of a stretched space are not quite upright on each other.)
                let [across, down, ahead] = eye.rows;
                let [to_x, to_y, to_depth] = [down.cross(ahead), ahead.cross(across), across.cross(down)];
                for _ in 0..20 {
                    // Anywhere in the picture, and up to ten times as far away as the viewer is up.
                    let far = eye.height * 10f64.powf(random.range(0.0, 1.0)) / to_depth.dot(ahead);
                    let [x, y] = [(); 2].map(|()| random.range(-1.0, 1.0));
                    let there = eye.under * eye.height + (to_x * x + to_y * y + to_depth) * far;
                    let (before, now) = (drawn(&land.push, picture, there), drawn(&push, size, there));
                    let off = (before[0] - now[0]).hypot(before[1] - now[1]);
                    assert!(off < 0.001 + 1e-6 * f64::from(size[0].max(size[1])), "{off} pixels: {before:?}, {now:?}, {view:?}");
                    let off = (before[0] - 0.5 * f64::from(picture[0]) * x).hypot(before[1] - 0.5 * f64::from(picture[1]) * y);
                    assert!(off < 0.5, "{off} pixels beside where it is seen: {before:?}, {view:?}");
                }
            }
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
        patchwork_of(0x9a7c)
    }

    fn patchwork_of(seed: u64) -> (Mosaic, Land) {
        let mut random = Random(seed);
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
            let eye = Eye::new(&view, land.lists.levels).expect("above the ground");
            let mut tiles = [Candidate::NONE; MAX_TILES];
            let tiles = land.there().choose(&eye, &mut tiles);
            let largest = tiles.iter().map(|candidate| candidate.size).fold(0.0, f64::max);
            if largest > 1.0 {
                assert!(tiles.len() + 3 > MAX_TILES, "{largest} with {} tiles for {view:?}", tiles.len());
                full += 1;
                most[n % SIZES.len()] = most[n % SIZES.len()].max(largest);
            }
            finest += tiles.iter().filter(|candidate| candidate.tile.level + 1 == land.lists.levels).count();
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
                        let (piece, _) = mosaic.find(place, land.lists.levels - 1);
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
                let eye = Eye::new(&random.view_of_the_horizon(size), land.lists.levels).expect("above the ground");
                let mut tiles = [Candidate::NONE; MAX_TILES];
                let largest = land.there().choose(&eye, &mut tiles).iter().map(|candidate| candidate.size).fold(0.0, f64::max);
                (full, most) = (full + u32::from(largest > 1.0), most.max(largest));
            }
            assert!(full <= pictures && most < times, "{size:?}: no room in {full} pictures, up to {most} times too large");
        }
    }

    /// Whichever tile a place is in, on every level the one tree says what the mosaics say: which
    /// layers have an outline in it, which cover all of it, and which go on.
    #[test]
    fn one_tree_has_what_all_mosaics_have() {
        let mosaics = [0x9a7c, 0x1a4e5, 0x1ce].map(|seed| patchwork_of(seed).0);
        let [land, lakes, ice] = &mosaics;
        let (tree, _) = Land::of(Ground { land, lakes: Some(lakes), ice: Some(ice) }).unwrap();
        let mut random = Random(0x7ee);
        // Tiles in which some layers go on and others do not, and where all have ended.
        let (mut some, mut none) = (0, 0);
        for _ in 0..20_000 {
            let place = random.direction();
            let mut tile = Tile::whole(face_of(place));
            let mut here = tree.there().here(tile);
            loop {
                let [finer, outline, all] = tree.there().sets(tile, here);
                for (layer, mosaic) in Layer::ALL.into_iter().zip(&mosaics) {
                    // Its piece, or the last there is before it.
                    let piece = &mosaic.pieces()[mosaic.find(place, tile.level).0];
                    let says = [piece.cover == COAST, piece.cover == Cover::All, piece.tile == tile && piece.quarters().is_some()];
                    let has = [outline, all, finer].map(|set| set & bit(layer) != 0);
                    assert_eq!(has, says, "{layer:?} in {tile:?}");
                    let corners = tree.there().content(here, layer as usize).map_or(0, |outline| outline.count);
                    assert_eq!(corners > 0, piece.cover == COAST, "{layer:?} in {tile:?}");
                }
                if finer == 0 {
                    assert!((0..4).all(|i| tree.there().below(here, i) == here));
                    none += 1;
                    break;
                }
                some += usize::from(finer.count_ones() < 3);
                let quarter = (0..4).find(|i| within(tile.quarter(*i), place).is_some()).expect("in one of them");
                (tile, here) = (tile.quarter(quarter), tree.there().below(here, quarter));
            }
        }
        assert!(some > 20_000 && none == 20_000, "{some} {none}");
    }

    /// Which of the pieces of a kind a tile is.
    fn number(candidate: &Candidate, kind: usize) -> usize {
        candidate.here.0[kind].expect("it is there").piece as usize
    }

    /// Three layers that have one small island in each of their pieces, somewhere, and where
    /// those are: from which step to which, across and up.
    fn islands(random: &mut Random) -> (Land, Vec<[Within; LAYERS]>) {
        const LEVELS: u8 = 5;
        let on_level = |level: u8| usize::from(FACES) << (2 * level);
        let pieces: usize = (0..LEVELS).map(on_level).sum();
        let mut places = vec![[WHOLE; LAYERS]; pieces];
        let mosaics: [Mosaic; LAYERS] = from_fn(|layer| {
            let mut builder = Builder::new(LEVELS, Size { pieces, chains: pieces, corners: 5 * pieces }).unwrap();
            for (n, places) in places.iter_mut().enumerate() {
                let [[left, right], [below, above]] = [(); 2].map(|()| {
                    let from = random.range(1.0, 3500.0);
                    [from, from + random.range(20.0, 500.0)].map(|at| at as u16)
                });
                for corner in [[left, below], [right, below], [right, above], [left, above], [left, below]] {
                    builder.corner(corner).unwrap();
                }
                builder.end_chain().unwrap();
                builder.end_piece(COAST, n < pieces - on_level(LEVELS - 1)).unwrap();
                places[layer] = [[left, right], [below, above]].map(|ends| ends.map(|at| f64::from(at) / f64::from(STEPS)));
            }
            builder.finish().unwrap()
        });
        let [land, lakes, ice] = &mosaics;
        (Land::of(Ground { land, lakes: Some(lakes), ice: Some(ice) }).unwrap().0, places)
    }

    /// Most tiles reach beyond the picture. What a layer has in them is drawn if any of it is in
    /// the picture, and hardly ever else.
    #[test]
    fn what_is_beside_the_picture_is_left_out_and_nothing_else() {
        let mut random = Random(0x15_1a4d);
        let (land, places) = islands(&mut random);
        // The same tiles in the same order: that is how the mosaics have them, too.
        assert!(land.lists.lists.iter().all(|list| list.pieces.len() == places.len()));
        let (mut seen, mut left_out, mut needless) = (0, 0, 0);
        for n in 0..4000 {
            let view = random.view(SIZES[n % SIZES.len()]);
            let eye = Eye::new(&view, land.lists.levels).expect("above the ground");
            let mut tiles = [Candidate::NONE; MAX_TILES];
            let mut frame = Frame::new();
            land.emit(&mut frame, &view);
            let camera = &view.camera;
            let tan = (camera.fov_y * 0.5).tan();
            let wide = tan * f64::from(view.width) / f64::from(view.height);
            let is_seen = |place: DVec3| {
                let ray = place.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)) - camera.pos;
                let [ahead, right, up] = [camera.forward(), camera.right(), camera.up()].map(|axis| ray.dot(axis));
                // On this side of the horizon.
                place.dot(to_unit(camera.pos)) > 1.0 && right.abs() < ahead * wide && up.abs() < ahead * tan
            };
            for candidate in land.there().choose(&eye, &mut tiles) {
                for layer in Layer::ALL {
                    let first = land.there().content(candidate.here, layer as usize).expect("an island everywhere").first;
                    let is_drawn = frame.tiles_of(layer).iter().any(|tile| tile.first == first);
                    let [across, up] = places[number(candidate, layer as usize)][layer as usize];
                    let at = |[from, to]: [f64; 2], n: u32| from + (to - from) * f64::from(n) / 8.0;
                    let shows = (0..81).any(|n| is_seen(candidate.tile.at(at(across, n % 9), at(up, n / 9))));
                    assert!(is_drawn || !shows, "{layer:?} of {:?} is missing for {view:?}", candidate.tile);
                    seen += usize::from(shows);
                    left_out += usize::from(!is_drawn);
                    needless += usize::from(is_drawn && !shows);
                }
            }
        }
        assert!(seen > 30_000 && left_out > 40_000 && needless < left_out / 6, "{seen} {left_out} {needless}");
    }

    /// How many lines of each kind there are in a tile of [`courses`].
    const COURSES: usize = 3;
    /// Rivers and borders. (Roads have a test of their own.)
    const BOTH: [Line; 2] = [Line::Rivers, Line::Borders];
    /// Lines of a tile, of both kinds: ranks, and where they begin and end, in tiles.
    type Courses = [[(u8, [[f64; 2]; 2]); COURSES]; BOTH.len()];

    /// Both kinds of lines, short ones of any rank, somewhere in every tile of all levels; and what
    /// there is in each, with nothing but `cover` under them.
    fn courses(random: &mut Random, covers: [Cover; LAYERS]) -> (Land, Vec<Courses>) {
        courses_with(random, covers, 0)
    }

    /// The same, but the last ones of a kind in every tile are dashes: so many of them.
    fn courses_with(random: &mut Random, covers: [Cover; LAYERS], dashes: usize) -> (Land, Vec<Courses>) {
        let ([rivers, borders], places) = strokes_with(random, dashes);
        (land_with(covers, Lines { rivers: Some(&rivers), borders: Some(&borders), roads: None }), places)
    }

    /// How many levels these have.
    const LEVELS: u8 = 5;

    fn strokes_with(random: &mut Random, dashes: usize) -> ([Strokes; 2], Vec<Courses>) {
        let on_level = |level: u8| usize::from(FACES) << (2 * level);
        let pieces: usize = (0..LEVELS).map(on_level).sum();
        let mut places = vec![[[(0, [[0.0; 2]; 2]); COURSES]; 2]; pieces];
        let strokes: [Strokes; 2] = from_fn(|line| {
            let size = strokes::Size { pieces, strokes: COURSES * pieces, corners: 2 * COURSES * pieces };
            let mut builder = strokes::Builder::new(LEVELS, size).unwrap();
            for (n, places) in places.iter_mut().enumerate() {
                let mut ranks = [(); COURSES].map(|()| random.range(0.0, 45.0) as u8);
                ranks[..COURSES - dashes].sort_unstable();
                ranks[COURSES - dashes..].sort_unstable();
                for (nth, (course, rank)) in places[line].iter_mut().zip(ranks).enumerate() {
                    let from = [(); 2].map(|()| random.range(1.0, 4000.0) as u16);
                    let to = from.map(|at| at + random.range(1.0, 60.0) as u16);
                    [from, to].iter().for_each(|corner| builder.corner(*corner).unwrap());
                    if nth < COURSES - dashes {
                        builder.end_stroke(rank).unwrap()
                    } else {
                        builder.end_dash(rank).unwrap()
                    }
                    *course = (rank, [from, to].map(|corner| corner.map(|at| f64::from(at) / f64::from(STEPS))));
                }
                builder.end_piece(n < pieces - on_level(LEVELS - 1)).unwrap();
            }
            builder.finish().unwrap()
        });
        (strokes, places)
    }

    fn land_with(covers: [Cover; LAYERS], lines: Lines) -> Land {
        let mosaics = covers.map(|cover| {
            let mut builder = Builder::new(LEVELS, Size { pieces: 6, chains: 0, corners: 0 }).unwrap();
            (0..FACES).for_each(|_| builder.end_piece(cover, false).unwrap());
            builder.finish().unwrap()
        });
        let ground = Ground { land: &mosaics[0], lakes: Some(&mosaics[1]), ice: Some(&mosaics[2]) };
        Land::with(ground, lines).unwrap().0
    }

    /// Whether a place on a line of a rank is in the picture, be it with the edge of the line only: then
    /// it says whether the place itself is beside it. How wide lines are is what `docs/parts/lines.md` says.
    fn shows(view: &View, place: DVec3, line: Line, rank: u8) -> Option<bool> {
        let (camera, density) = (&view.camera, f64::from(view.density));
        let tan = (camera.fov_y * 0.5).tan();
        let wide = tan * f64::from(view.width) / f64::from(view.height);
        let pixel = 2.0 * tan / f64::from(view.height);
        let ray = place.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)) - camera.pos;
        let [ahead, right, up] = [camera.forward(), camera.right(), camera.up()].map(|axis| ray.dot(axis));
        if place.dot(to_unit(camera.pos)) <= 1.0 || ahead <= 0.0 {
            return None;
        }
        let (quarters, growth, most) = match line {
            Line::Rivers => (rank, 0.7, 3.0),
            Line::Borders => (rank, 4.0, 1.8),
            Line::Roads if rank % 2 == 1 => (12 + rank / 2, 1.0, 3.0),
            Line::Roads => (12 + rank / 2, 0.6, 1.8),
        };
        let levels = (seen_from(quarters) / (ray.length() * pixel * density)).log2();
        let width = f64::min(growth * levels, most);
        // How far beside the picture it is, in pixels.
        let out = ((right / ahead).abs() - wide).max((up / ahead).abs() - tan) / pixel;
        // (The engine takes distances in unit space, where they are up to 0.3% longer: where a
        // line begins, that is a 60th of a pixel of its width.)
        (width > 0.0167 && out < 0.5 * width * density).then_some(out > 0.0)
    }

    /// Of the lines in a tile all are drawn that anything can be seen of, be it that only their edge
    /// reaches into the picture; and few others. How wide they are is what `docs/parts/lines.md` says.
    #[test]
    fn every_line_that_shows_is_drawn_and_few_others() {
        let mut random = Random(0x11_4e5);
        let (land, places) = courses(&mut random, [Cover::All, Cover::None, Cover::None]);
        assert!(land.lists.lists[LAYERS..].iter().all(|list| list.pieces.len() == places.len()));
        // Of all that show those that do only from beside the picture.
        let (mut seen, mut beside, mut left_out, mut needless) = (0, 0, 0, 0);
        for n in 0..6000 {
            let density = [1.0, 1.0, 2.6, 4.0][n % 4];
            let view = View { density, ..random.view(SIZES[n % SIZES.len()]) };
            let eye = Eye::new(&view, land.lists.levels).expect("above the ground");
            let mut tiles = [Candidate::NONE; MAX_TILES];
            let mut frame = Frame::new();
            land.emit_parts(&mut frame, &view, Features::LAND.with(Features::RIVERS).with(Features::BORDERS));
            // (The choice, as `emit_parts` makes it.)
            let eye = Eye { parts: land.lists.parts, room: (HALF_A_LINE * eye.density + 1.0) * eye.pixel, ..eye };
            for candidate in land.there().choose(&eye, &mut tiles) {
                for line in BOTH {
                    let first = land.there().begins(candidate.here, part_of(line)).first().expect("lines everywhere").at;
                    // Two corners each: none is so long that it is cut.
                    let drawn = frame.lines_of(line).iter().find(|tile| tile.first == first).map_or(0, |tile| tile.count as usize / 2);
                    for (nth, (rank, [from, to])) in places[number(candidate, part_of(line))][line as usize].iter().enumerate() {
                        let at = |t: f64| candidate.tile.at(from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t);
                        let found: Vec<bool> = (0..=8).filter_map(|i| shows(&view, at(f64::from(i) / 8.0), line, *rank)).collect();
                        assert!(nth < drawn || found.is_empty(), "{line:?} {nth} in {:?} is missing for {view:?}", candidate.tile);
                        seen += usize::from(!found.is_empty());
                        beside += usize::from(!found.is_empty() && found.iter().all(|out| *out));
                        left_out += usize::from(nth >= drawn);
                        needless += usize::from(nth < drawn && found.is_empty());
                    }
                }
            }
        }
        // (Those of a tile that are drawn needlessly are of a higher rank than its nearest place shows.)
        assert!(seen > 40_000 && beside > 80 && left_out > 100_000 && needless < left_out / 3, "{seen} {beside} {left_out} {needless}");
    }

    /// The same for roads. Their ranks are read in another way: the last bit says that one is a motorway, and
    /// what is before it how many quarters of a level after the third it begins to be seen.
    #[test]
    fn every_road_that_shows_is_drawn_and_few_others() {
        let mut random = Random(0x70ad);
        let ([roads, _], places) = strokes_with(&mut random, 0);
        let land = land_with([Cover::All, Cover::None, Cover::None], Lines { roads: Some(&roads), ..Lines::default() });
        let (mut seen, mut motorways, mut left_out, mut needless) = (0, 0, 0, 0);
        for n in 0..6000 {
            let density = [1.0, 1.0, 2.6, 4.0][n % 4];
            let view = View { density, ..random.view(SIZES[n % SIZES.len()]) };
            let eye = Eye::new(&view, land.lists.levels).expect("above the ground");
            let mut tiles = [Candidate::NONE; MAX_TILES];
            let mut frame = Frame::new();
            land.emit_parts(&mut frame, &view, Features::LAND.with(Features::RIVERS).with(Features::BORDERS).with(Features::ROADS));
            assert!(BOTH.iter().all(|line| frame.lines_of(*line).is_empty()));
            // (The choice, as `emit_parts` makes it.)
            let eye = Eye { parts: land.lists.parts, room: (HALF_A_LINE * eye.density + 1.0) * eye.pixel, ..eye };
            for candidate in land.there().choose(&eye, &mut tiles) {
                let first = land.there().begins(candidate.here, part_of(Line::Roads)).first().expect("roads everywhere").at;
                let tile = frame.lines_of(Line::Roads).iter().find(|tile| tile.first == first);
                // It says that they are roads, and not that they are borders.
                assert!(tile.is_none_or(|tile| tile.push[3] & (ROAD | BORDER) == ROAD));
                let drawn = tile.map_or(0, |tile| tile.count as usize / 2);
                for (nth, (rank, [from, to])) in places[number(candidate, part_of(Line::Roads))][0].iter().enumerate() {
                    let at = |t: f64| candidate.tile.at(from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t);
                    let is_seen = (0..=8).any(|i| shows(&view, at(f64::from(i) / 8.0), Line::Roads, *rank).is_some());
                    assert!(nth < drawn || !is_seen, "{nth} in {:?} is missing for {view:?}", candidate.tile);
                    seen += usize::from(is_seen);
                    motorways += usize::from(is_seen && rank % 2 == 1);
                    left_out += usize::from(nth >= drawn);
                    needless += usize::from(nth < drawn && !is_seen);
                }
            }
        }
        assert!(
            seen > 10_000 && motorways > seen / 3 && left_out > 50_000 && needless < left_out / 3,
            "{seen} {motorways} {left_out} {needless}"
        );
    }

    /// The words that are drawn of a kind of line. None of them is drawn twice.
    fn drawn(frame: &Frame, line: Line) -> Vec<u32> {
        let mut words: Vec<u32> = frame.lines_of(line).iter().flat_map(|tile| tile.first..tile.first + tile.count).collect();
        let all = words.len();
        words.sort_unstable();
        words.dedup();
        assert_eq!(words.len(), all, "a line in two draws");
        words
    }

    /// A world that is drawn smaller and enlarged has the detail that the picture shows, not that of a smaller picture: the
    /// same tiles, and the same lines in them. (It shows half a pixel more at the edges, and a little more behind the horizon,
    /// so there may be a tile more. And one that is behind the viewer and close beside the picture may be left out by one
    /// view and not by the other.)
    #[test]
    fn a_world_drawn_smaller_has_the_same_tiles() {
        use atlas_frame::{FrameTarget, OutputMode, scale};
        let mut random = Random(0x5ca1_e001);
        let (land, _) = courses_with(&mut random, [Cover::All, Cover::None, Cover::All], 1);
        let (features, mut frames) =
            (Features::ALL.with(Features::ICE).with(Features::RIVERS).with(Features::BORDERS), [Frame::new(), Frame::new()]);
        let features = features.with(Features::LAND).with(Features::LAKES);
        const DENSITIES: [f32; 5] = [1.0, 1.5, 2.0, 2.6, 3.5];
        let (mut counts, mut of_a_small_one) = ([[0; 3]; 5], 0);
        for n in 0..5000 {
            // (On an ordinary screen a line has less than a pixel of a smaller world, and is drawn with one all the same. That
            // says nothing about which lines there are: they were once chosen for a coarser picture there.)
            let view = View { density: DENSITIES[n % 5], ..random.view(SIZES[n % SIZES.len()]) };
            let picture = [view.width, view.height];
            let Some(world) = scale::world(picture, random.range(0.5, 1.0) as f32) else { continue };
            let small = view.smaller(world);
            for (frame, (view, world)) in frames.iter_mut().zip([(&view, None), (&small, Some(world))]) {
                frame.reset();
                frame.target = FrameTarget { width: picture[0], height: picture[1], output: OutputMode::SdrSrgb };
                frame.world = world;
                land.emit_parts(frame, view, features);
            }
            let kinds = Layer::ALL.len() + Line::ALL.len();
            let tiles = |frame: &Frame, kind: usize| -> HashSet<(u32, u32, [u32; 3])> {
                let tiles =
                    Layer::ALL.get(kind).map_or_else(|| frame.lines_of(Line::ALL[kind - Layer::ALL.len()]), |layer| frame.tiles_of(*layer));
                tiles.iter().map(|tile| (tile.first, tile.count, [tile.push[0], tile.push[1], tile.push[2]])).collect()
            };
            for kind in 0..kinds {
                let [seen, drawn] = [0, 1].map(|n| tiles(&frames[n], kind));
                let counts = &mut counts[n % 5];
                counts[0] += seen.len();
                counts[1] += drawn.difference(&seen).count();
                // (Where more lines of a tile are drawn none is missing. On an ordinary screen a line is wider in a smaller world than in the
                // picture, and comes into it from farther beside.)
                let is_there = |(first, count, at): &(u32, u32, [u32; 3])| {
                    drawn.iter().any(|by| by.2 == *at && by.0 <= *first && by.0 + by.1 >= first + count)
                };
                counts[2] += seen.iter().filter(|tile| !is_there(tile)).count();
            }
            // If the detail went by the pixels that are drawn there would be fewer.
            frames[1].reset();
            frames[1].target = FrameTarget { width: world[0], height: world[1], output: OutputMode::SdrSrgb };
            land.emit_parts(&mut frames[1], &small, features);
            of_a_small_one += (0..kinds).map(|kind| tiles(&frames[1], kind).len()).sum::<usize>();
        }
        println!("tiles, how many more and how many less: {counts:?}, {of_a_small_one} for a small picture");
        for (density, [all, more, less]) in DENSITIES.into_iter().zip(counts) {
            assert!(all > 8_000 && more < all / 50 && less < all / 2_000, "{density}: {all}, {more} more and {less} less");
        }
        assert!(of_a_small_one < counts.iter().map(|counts| counts[0]).sum::<usize>() * 19 / 20);
    }

    /// Dashes are drawn in tiles that may be so many times as large as others as the screen is finer than
    /// an ordinary one, and all other lines in the tiles of the land. If a frame has no room for both
    /// then all are in the larger ones. Of either all are drawn that show, once, and nothing from other
    /// tiles. Where both would be the same tiles a tile is one draw.
    #[test]
    fn every_dash_that_shows_is_drawn_in_a_tile_as_large_as_it_needs() {
        let mut random = Random(0xda_5e5);
        const DASHED: usize = 2;
        let (land, places) = courses_with(&mut random, [Cover::All, Cover::None, Cover::None], DASHED);
        // Where the tiles are the same, where they are not, and where there is no room for both: pictures,
        // and dashes that show in them.
        let mut counts = [[0; 2]; 3];
        for n in 0..6000 {
            let view = match n % 5 {
                // Where there are too many tiles for a frame.
                0 => View { density: 1.2, ..random.view_of_the_horizon([7680, 4320]) },
                k => View { density: [1.0, 2.6, 4.0, 8.0][k - 1], ..random.view(SIZES[n % SIZES.len()]) },
            };
            let mut frame = Frame::new();
            land.emit_parts(&mut frame, &view, Features::LAND.with(Features::RIVERS).with(Features::BORDERS));
            // (The choices, as `emit_parts` makes them.)
            let eye = Eye::new(&view, land.lists.levels).expect("above the ground");
            let eye = Eye { parts: land.lists.parts, room: (HALF_A_LINE * eye.density + 1.0) * eye.pixel, ..eye };
            let mut tiles = [[Candidate::NONE; MAX_TILES]; 2];
            let [ground, larger] = &mut tiles;
            let ground = land.there().choose(&eye, ground);
            // (No tile of the land is larger than it is far away. A dash does not ask for that.)
            let largest = 724.0 * eye.density * eye.pixel;
            let larger = land.there().choose(&Eye { parts: DASHES, largest, ..eye }, larger);
            // (There are lines of every kind in every tile.)
            let (case, whole, dashes) = match ground.len() + larger.len() {
                _ if view.density == 1.0 && largest <= 1.0 => (0, ground, ground),
                all if all <= MAX_TILES => (1, ground, larger),
                _ => (2, larger, larger),
            };
            counts[case][0] += 1;
            for line in BOTH {
                let drawn = drawn(&frame, line);
                let tiles: HashSet<&[u32]> = frame.lines_of(line).iter().map(|tile| &tile.push[..4]).collect();
                assert!(case != 0 || tiles.len() == frame.lines_of(line).len(), "a tile in two draws for {view:?}");
                let mut from_these = 0;
                for (part, tiles, dashed) in [(part_of(line), whole, false), (dashes_of(line).expect("dashes"), dashes, true)] {
                    for candidate in tiles {
                        let first = land.there().begins(candidate.here, part).first().expect("lines everywhere").at;
                        for (nth, (rank, ends)) in places[number(candidate, part_of(line))][line as usize].iter().enumerate() {
                            if (nth >= COURSES - DASHED) != dashed {
                                continue;
                            }
                            // Two corners each, and dashes from the last to the first.
                            let before = if dashed { COURSES - 1 - nth } else { nth };
                            let is_drawn = drawn.binary_search(&(first + 2 * before as u32)).is_ok();
                            let at = |axis: usize, t: f64| ends[0][axis] + (ends[1][axis] - ends[0][axis]) * t;
                            let place = |i: u32| candidate.tile.at(at(0, f64::from(i) / 8.0), at(1, f64::from(i) / 8.0));
                            let is_seen = (0..=8).any(|i| shows(&view, place(i), line, *rank).is_some());
                            assert!(is_drawn || !is_seen, "{line:?} {nth} in {:?} is missing for {view:?}", candidate.tile);
                            from_these += 2 * usize::from(is_drawn);
                            counts[case][1] += usize::from(is_seen && dashed);
                        }
                    }
                }
                assert_eq!(drawn.len(), from_these, "{line:?} out of other tiles for {view:?}");
            }
        }
        assert!(counts.iter().all(|[pictures, dashes]| *pictures > 50 && *dashes > 5000), "{counts:?}");
    }

    /// The dashes of a finer screen are those of an ordinary one that is as large.
    #[test]
    fn a_finer_screen_shows_the_same_dashes() {
        let mut random = Random(0xf1_4e5);
        let (land, _) = courses_with(&mut random, [Cover::All, Cover::None, Cover::None], 2);
        let mut dashes: Vec<(u32, u32)> = Vec::new();
        for (list, line) in land.lists.lists[LAYERS..].iter().zip(BOTH) {
            for piece in list.pieces.iter().filter(|piece| piece.outline & dash_bit(line) != 0) {
                // (They come before the other lines of a piece.)
                let Content { first, count, .. } = list.contents[piece.contents as usize];
                let begins = &list.begins[first as usize..][..count as usize];
                dashes.push((begins[0].at, begins[begins.len() - 1].at));
            }
        }
        dashes.sort_unstable();
        let is_dash = |word: u32| dashes[..dashes.partition_point(|(from, _)| *from <= word)].last().is_some_and(|(_, to)| word < *to);
        let (mut all, mut more) = (0, 0);
        for n in 0..4000 {
            let times = [2, 3, 4, 8][n % 4];
            let small = random.view([[360, 800], [640, 360], [960, 540]][n % 3]);
            let fine = View { width: small.width * times, height: small.height * times, density: times as f32, ..small };
            for line in BOTH {
                let [here, there] = [&small, &fine].map(|view| {
                    let mut frame = Frame::new();
                    land.emit_parts(&mut frame, view, Features::LAND.with(Features::RIVERS).with(Features::BORDERS));
                    drawn(&frame, line).into_iter().filter(|word| is_dash(*word)).collect::<Vec<_>>()
                });
                // (Some that are just beside the picture are drawn on an ordinary screen only: the soft edge
                // of a line is one pixel there, and here it is one of the smaller ones.)
                assert!(there.iter().all(|word| here.binary_search(word).is_ok()), "{fine:?}");
                all += here.len();
                more += here.len() - there.len();
            }
        }
        assert!(all > 20_000 && more < all / 20, "{more} of {all}");
    }

    /// A dash is 48 steps long, and about as long in every picture: 4 to 8 pixels of an ordinary screen, on
    /// a screen of any density, in a picture of any shape and through any lens. This asks no tile how large
    /// it is drawn, but how long 48 steps of it are where the viewer is right above them. (A review found
    /// them half as long and less on a phone that is held sideways, and through wide lenses.)
    #[test]
    fn a_dash_is_as_long_in_every_picture() {
        const LEVELS: u8 = 7;
        // Two dashes in every tile, in its corners: the box around them is all of it.
        let pieces: usize = (0..LEVELS).map(|level| usize::from(FACES) << (2 * level)).sum();
        let mut builder = strokes::Builder::new(LEVELS, strokes::Size { pieces, strokes: 2 * pieces, corners: 4 * pieces }).unwrap();
        for n in 0..pieces {
            for dash in [[[0, 0], [48, 0]], [[STEPS - 48, STEPS], [STEPS, STEPS]]] {
                dash.iter().for_each(|corner| builder.corner(*corner).unwrap());
                builder.end_dash(0).unwrap();
            }
            builder.end_piece(n < pieces - (usize::from(FACES) << (2 * (LEVELS - 1)))).unwrap();
        }
        let dashes = builder.finish().unwrap();
        let (land, _) = Land::with(
            Ground { land: &world(|| (Cover::All, false)).0, lakes: None, ice: None },
            Lines { borders: Some(&dashes), ..Lines::default() },
        )
        .unwrap();
        let mut random = Random(0xda54);
        let mut asked = 0;
        for _ in 0..4000 {
            // So many rows and columns an ordinary screen would have there.
            let [rows, columns] = [(); 2].map(|()| random.range(200f64.ln(), 2000f64.ln()).exp());
            let (density, fov_y) = (random.range(1.0, 8.0).floor(), random.range(20.0, 120.0f64).to_radians());
            let place = random.direction();
            let height = random.range(3e4f64.ln(), 8e6f64.ln()).exp();
            let over = Geodetic { lat: place.z.atan2(place.x.hypot(place.y)), lon: place.y.atan2(place.x), height };
            let view = View {
                camera: Camera::from_geodetic(over, random.range(0.0, 6.0), -0.5 * PI, 0.0, fov_y),
                width: (columns * density) as u32,
                height: (rows * density) as u32,
                density: density as f32,
                ..random.view([1, 1])
            };
            let mut frame = Frame::new();
            land.emit_parts(&mut frame, &view, Features::LAND.with(Features::BORDERS));
            let eye = Eye::new(&view, land.lists.levels).expect("above the ground");
            // The one tile that has the place under the viewer in it, and where in it that is.
            let under = |tile: &TileDraw| {
                let finer = tile.push[3] >> 4 & 15;
                let level = land.lists.levels - 1 - finer as u8;
                let face = (0..FACES).find(|face| {
                    tile_words(&eye, land.lists.levels, Tile { level, face: *face, x: 0, y: 0 }, 0, 0)[3] & 0xf7 == tile.push[3] & 0xf7
                });
                let face = face.expect("one of the six");
                (0..1u32 << level).flat_map(|x| (0..1u32 << level).map(move |y| Tile { level, face, x, y })).find_map(|there| {
                    let at = within(there, eye.under)?;
                    (tile_words(&eye, land.lists.levels, there, 0, 0)[..3] == tile.push[..3]).then_some((there, at))
                })
            };
            let there: Vec<(Tile, [f64; 2])> = frame.lines_of(Line::Borders).iter().filter_map(under).collect();
            let [(tile, [x, y])] = there[..] else { panic!("{} tiles under {view:?}", there.len()) };
            // (Of the last level a dash is as long as it is, and of the first one it cannot be longer.)
            if tile.level + 1 == land.lists.levels || tile.level == 0 {
                continue;
            }
            let on_the_ground = |at: DVec3| at.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
            let from = on_the_ground(tile.at(x, y));
            for to in [tile.at(x + 48.0 / 4096.0, y), tile.at(x, y + 48.0 / 4096.0)] {
                let angle = (on_the_ground(to) - from).length() / (from - view.camera.pos).length();
                let long = angle / (2.0 * (0.5 * fov_y).tan() / f64::from(view.height)) / density;
                // It would be 4.2 to 8.5 if a tile were a square with the same steps everywhere. Towards the
                // edges of a face its sides are not equal, and its steps get shorter. (Of 42,602 the
                // shortest was 2.9 and the longest 10.1, and 12.0 on the first level but one.)
                assert!((2.8..12.1).contains(&long), "{long} pixels in {tile:?} for {view:?}");
                asked += 1;
            }
        }
        assert!(asked > 4000, "{asked}");
    }

    /// A river under ice or in a lake nobody sees. A border goes over both.
    #[test]
    fn rivers_are_left_out_where_nobody_can_see_them() {
        let mut random = Random(0x1_dee);
        let lines = Features::LAND.with(Features::RIVERS).with(Features::BORDERS);
        for (lakes, ice) in [(Cover::None, Cover::None), (Cover::None, Cover::All), (Cover::All, Cover::None)] {
            let (land, _) = courses(&mut random, [Cover::All, lakes, ice]);
            // Whether what would hide them is on, and how many tiles then have rivers, and borders.
            for (features, hidden) in
                [(lines, false), (lines.with(Features::LAKES).with(Features::ICE), lakes == Cover::All || ice == Cover::All)]
            {
                let mut tiles = [0; 2];
                for _ in 0..200 {
                    let mut frame = Frame::new();
                    land.emit_parts(&mut frame, &random.view([1280, 720]), features);
                    tiles = [0, 1].map(|k| tiles[k] + frame.lines_of(BOTH[k]).len());
                }
                assert!((tiles[0] == 0) == hidden && tiles[1] > 300, "{lakes:?}, {ice:?}, {features:?}: {tiles:?}");
            }
        }
    }

    /// A road goes over both, on a dam or across the ice. So the same tiles have roads, whatever covers them.
    #[test]
    fn roads_are_drawn_over_lakes_and_ice() {
        let ([roads, _], _) = strokes_with(&mut Random(0x1_dee), 0);
        let all = Features::LAND.with(Features::LAKES).with(Features::ICE).with(Features::ROADS);
        let tiles = [(Cover::None, Cover::None), (Cover::None, Cover::All), (Cover::All, Cover::None)].map(|(lakes, ice)| {
            let land = land_with([Cover::All, lakes, ice], Lines { roads: Some(&roads), ..Lines::default() });
            let mut random = Random(0x0a_d5);
            let tiles = (0..200).flat_map(|_| {
                let mut frame = Frame::new();
                land.emit_parts(&mut frame, &random.view([1280, 720]), all);
                frame.lines_of(Line::Roads).iter().map(|tile| tile.push).collect::<Vec<_>>()
            });
            tiles.collect::<Vec<_>>()
        });
        assert!(tiles[0].len() > 300, "{} tiles with roads", tiles[0].len());
        assert!(tiles[1] == tiles[0], "{} of {} on ice", tiles[1].len(), tiles[0].len());
        assert!(tiles[2] == tiles[0], "{} of {} in lakes", tiles[2].len(), tiles[0].len());
    }

    /// The same for one that is dry for a part of the year, on a screen where dashes have tiles of their
    /// own, and where a frame has no room for these and all others.
    #[test]
    fn dry_rivers_are_left_out_where_nobody_can_see_them() {
        let mut random = Random(0x1_dee);
        let all = Features::LAND.with(Features::LAKES).with(Features::ICE).with(Features::RIVERS).with(Features::BORDERS);
        for (lakes, ice) in [(Cover::None, Cover::None), (Cover::None, Cover::All), (Cover::All, Cover::None)] {
            let (land, _) = courses_with(&mut random, [Cover::All, lakes, ice], 2);
            let mut tiles = [0; 2];
            for n in 0..200 {
                let view = match n % 2 {
                    0 => View { density: 3.0, ..random.view([1080, 2400]) },
                    _ => View { density: 1.2, ..random.view_of_the_horizon([7680, 4320]) },
                };
                let mut frame = Frame::new();
                land.emit_parts(&mut frame, &view, all);
                tiles = [0, 1].map(|k| tiles[k] + frame.lines_of(BOTH[k]).len());
            }
            let hidden = lakes == Cover::All || ice == Cover::All;
            assert!((tiles[0] == 0) == hidden && tiles[1] > 300, "{lakes:?}, {ice:?}: {tiles:?}");
        }
    }

    /// What the program that draws lines is told about a tile, on top of what it is told of the land.
    #[test]
    fn a_tile_of_lines_says_what_they_are() {
        let mut random = Random(0x7_11e);
        let (land, _) = courses(&mut random, [Cover::All, Cover::None, Cover::None]);
        let camera = Camera::from_geodetic(Geodetic::from_degrees(20.0, 30.0, 1.0e6), 0.0, -1.0, 0.0, 1.0);
        let view = View { camera, ..random.view([1280, 720]) };
        // (Less than 1 is taken for 1, and so is what is no number. That a frame of infinite density has
        // no land was asserted here. It was wrong, for nobody wants that: it is as dense as can be.)
        let (least, most) = ([0.5, -1.0, f32::NEG_INFINITY, f32::NAN], [8.0, 8.1, f32::MAX, f32::INFINITY]);
        let least = least.map(|density| (density, 1.0)).into_iter();
        for (density, taken) in least.chain(most.map(|density| (density, 8.0))).chain([(1.0, 1.0f32), (2.6, 2.6)]) {
            let view = View { density, ..view };
            let mut frame = Frame::new();
            assert!(land.emit_parts(&mut frame, &view, Features::LAND.with(Features::RIVERS).with(Features::BORDERS)));
            for line in BOTH {
                assert!(!frame.lines_of(line).is_empty());
                for tile in frame.lines_of(line) {
                    // The land in the same tile, which is all of it, stands at the same place.
                    let ground = frame
                        .tiles()
                        .iter()
                        .find(|ground| ground.push[..3] == tile.push[..3] && ground.push[3] & 0xf7 == tile.push[3] & 0xf7);
                    assert!(ground.is_some(), "{line:?}: {:x?}", tile.push);
                    assert_eq!((tile.push[3] & 8 != 0, tile.push[4]), (line == Line::Borders, taken.to_bits()), "{line:?}");
                }
            }
        }
    }

    /// Of a tile that is all ice only that is drawn, and nothing of one that is all land and all
    /// lake. Of any other everything is, layer by layer, in the order of the tiles.
    #[test]
    fn what_nobody_can_see_is_not_drawn() {
        let mosaics = [0x9a7c, 0x1a4e5, 0x1ce].map(|seed| patchwork_of(seed).0);
        let [land, lakes, ice] = &mosaics;
        let (tree, _) = Land::of(Ground { land, lakes: Some(lakes), ice: Some(ice) }).unwrap();
        let mut random = Random(0x4_1dde);
        let (mut under_ice, mut under_a_lake, mut drawn) = (0, 0, 0);
        for n in 0..2000 {
            let view = random.view(SIZES[n % SIZES.len()]);
            let eye = Eye::new(&view, tree.lists.levels).expect("above the ground");
            let (mut tiles, mut frame) = ([Candidate::NONE; MAX_TILES], Frame::new());
            tree.emit(&mut frame, &view);
            let mut expected: [Vec<(u32, u32)>; LAYERS] = Default::default();
            for candidate in tree.there().choose(&eye, &mut tiles) {
                let middle = candidate.tile.at(0.5, 0.5);
                let covers = mosaics.each_ref().map(|mosaic| mosaic.pieces()[mosaic.find(middle, candidate.tile.level).0].cover);
                let hidden = if covers[2] == Cover::All {
                    under_ice += usize::from(covers[0] != Cover::None);
                    [true, true, false]
                } else {
                    let drowned = covers[0] == Cover::All && covers[1] == Cover::All;
                    under_a_lake += usize::from(drowned);
                    [drowned, drowned, false]
                };
                for layer in Layer::ALL {
                    let (n, (first, count, _)) = (layer as usize, tree.there().corners(candidate, layer));
                    if covers[n] != Cover::None && !hidden[n] {
                        expected[n].push((first, count));
                    }
                }
            }
            for (layer, expected) in Layer::ALL.into_iter().zip(expected) {
                let tiles: Vec<_> = frame.tiles_of(layer).iter().map(|tile| (tile.first, tile.count)).collect();
                assert_eq!(tiles, expected, "{layer:?} for {view:?}");
                drawn += tiles.len();
            }
        }
        assert!(under_ice > 4000 && under_a_lake > 1500 && drawn > 25_000, "{under_ice} {under_a_lake} {drawn}");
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
            let nearest = nearest(tile, WHOLE, to);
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
            let eye = Eye::new(&random.view(SIZES[n % SIZES.len()]), land.lists.levels).unwrap();
            let mut tiles = [Candidate::NONE; MAX_TILES];
            let tiles = land.there().choose(&eye, &mut tiles);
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
