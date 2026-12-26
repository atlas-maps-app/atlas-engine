//! How fine a picture reads each tile. It is the rule of `shaders/ground_cover.glsl`, for a whole tile at once.

use atlas_frame::View;
use atlas_geo::cube::{Tile, to_face, to_unit};
use atlas_geo::{WGS84_A, WGS84_B, cover::CELLS};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// Nothing is closer to anybody than a metre. (Whoever stands among mountains may be on the ground itself, as far as anybody knows here. Its pixels
/// would have no size, and however coarse the picture were, this tile would stay the finest.)
const CLOSEST: f64 = 1.0 / WGS84_A;

/// Where somebody looks from, and what they see. In unit space, in which the ground is a sphere with the radius 1.
#[derive(PartialEq)]
pub(crate) struct Eye {
    at: DVec3,
    /// The place under them, and how high above it they are.
    under: DVec3,
    height: f64,
    /// The four sides of the picture, as planes through the viewer. They point inward.
    sides: [DVec3; 4],
    ahead: DVec3,
    /// A pixel in the middle of the picture, as an angle.
    pixel: f64,
    /// How much longer the way to a corner of the picture is than the one to its middle.
    widest: f64,
    /// How high the ground may be, if it is a surface with real heights. And how far beside the place on the map that it is over it may be then,
    /// for up is not quite away from the middle.
    highest: Option<f64>,
    leans: f64,
}

impl Eye {
    /// `None` for one that is not above the ground, or nowhere.
    pub fn new(view: &View, highest: Option<f64>) -> Option<Self> {
        let cam = &view.camera;
        let at = to_unit(cam.pos);
        let distance = at.length();
        let tan_y = (cam.fov_y * 0.5).tan();
        let tan_x = tan_y * f64::from(view.width) / f64::from(view.height);
        let back = DVec3::new(1.0, 1.0, WGS84_B / WGS84_A);
        let [right, down, ahead] = [cam.right(), -cam.up(), cam.forward()].map(|axis| axis.mul_elem(back));
        let sides = [ahead * tan_x + right, ahead * tan_x - right, ahead * tan_y + down, ahead * tan_y - down];
        let eye = Self {
            at,
            under: at * (1.0 / distance),
            // The difference of the squares, which is not one of two large numbers.
            height: (at.length_squared() - 1.0) / (distance + 1.0),
            sides: sides.map(DVec3::normalize),
            ahead: ahead.normalize(),
            pixel: 2.0 * tan_y / f64::from(view.height),
            widest: (1.0 + tan_x * tan_x + tan_y * tan_y).sqrt(),
            highest: highest.map(|metres| metres.max(0.0) / WGS84_B),
            // (Twice the flattening is the most that the two directions differ by.)
            leans: highest.map_or(0.0, |metres| 2.1 * (1.0 - WGS84_B / WGS84_A) * metres.max(0.0) / WGS84_B),
        };
        let sees = eye.sides.iter().chain([&eye.ahead]).all(|v| (v.x + v.y + v.z).is_finite()) && eye.pixel > 0.0;
        (sees && eye.height > 0.0 && eye.height.is_finite()).then_some(eye)
    }

    /// The finest level that a pixel asks for that shows something of this tile. `None`: none does.
    ///
    /// It may say a little too much. It never says too little, or there would be a picture that lacks something and that nobody
    /// knows of.
    pub fn level(&self, tile: Tile) -> Option<f64> {
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| tile.at(x, y));
        let middle = tile.at(0.5, 0.5);
        // The nearest place of it. All that counts is how far that is from the one under the viewer: with that a pixel gets longer,
        // both because it is farther away and because it is seen from the side.
        let nearest = nearest(tile, self.under);
        let around = self.at.length();
        // (These are differences of numbers that are nearly 1.)
        let aside = around * (1.0 - nearest);
        let up = self.height - aside;
        // Behind the horizon. The ground of a tile is seen up to where it is level with the eye, and a mountain from as far as its own
        // horizon is behind that.
        let horizon = |height: f64| (1.0 / (1.0 + height)).acos();
        if self.highest.map_or(up < 0.0, |highest| nearest.acos() > horizon(self.height) + horizon(highest)) {
            return None;
        }
        // (Of a surface nobody knows here how high it is in a tile. So it may be as high as the eye.)
        let above = self.highest.map_or(self.height, |highest| (self.height - highest).max(0.0));
        let away = ((above * above + 2.0 * aside).sqrt() - self.leans).max(CLOSEST);
        // Beside the picture, if all of its corners are. Between them the ground is higher by so much at most.
        let reach = corners.iter().map(|corner| (*corner - middle).length()).fold(0.0, f64::max);
        let above = 0.5 * reach * reach + 0.01 * reach + self.leans;
        let raised = 1.0 + self.highest.unwrap_or(0.0);
        let beside = |side: &DVec3, corner: DVec3| side.dot(corner - self.at) < -above;
        if self.sides.iter().any(|side| corners.iter().all(|corner| beside(side, *corner) && beside(side, *corner * raised))) {
            return None;
        }
        // Towards the sides of the picture pixels are smaller. Where they are smallest in a tile is at one of its corners.
        let aside = corners.iter().map(|corner| {
            let to = *corner - self.at;
            let depth = to.dot(self.ahead);
            if depth > 0.0 { to.length() / depth } else { f64::INFINITY }
        });
        let aside = (1.02 * aside.fold(1.0, f64::max)).min(self.widest);
        // (Nor how steep it is: it may be seen straight on.)
        let slant = if self.highest.is_some() { 1.0 } else { (up / away).max(0.05) };
        let along = away * self.pixel / (aside * slant);
        // How much of a cell's width there is at the middle of a face, and not where it is most to the side.
        let middle = corners.iter().chain([&middle]).map(|at| to_face(tile.face, *at).z).fold(0.0, f64::max);
        Some(1.5 * middle.log2() - (0.5 * CELLS as f64 * along).log2())
    }
}

/// The place in a tile that is nearest to the direction `to`, as the cosine of the angle between them. Both are seen from the
/// centre.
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
