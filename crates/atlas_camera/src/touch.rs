//! From fingers on the picture to the camera: pure logic, no device, no clock.
//!
//! One finger holds the ground that it has touched. The camera moves over the Earth so that this
//! place stays under the finger, at the same height and with the same view of the horizon. Let go
//! in motion, the Earth turns on for a moment. A finger on the sky looks around instead.
//!
//! Two fingers hold the ground between them. The height is divided by as much as they part, and
//! the picture turns as they do. Side by side, and both up or both down, they raise the view
//! towards the horizon and lower it again, about what is in the middle of the picture.
//!
//! All but the look around is one question ([`hold`]): where is a camera of this height and with
//! this view of the horizon, that sees this place of the Earth at that point of the picture?
//!
//! The Earth is an ellipsoid here. Where there is higher ground ([`Ground`]) it is asked how high that is
//! when fingers take hold, once, where they touch it. Until they let go the hand works on an ellipsoid
//! that is higher by that, and all heights count from there. Without such ground nothing of that is there.
//!
//! Like [`FlyControls`](crate::FlyControls) it ends in exact rest: [`Hand::is_still`].

pub use crate::LOWEST;
use crate::{Camera, Flat, Ground, level_roll};
use atlas_geo::{Ellipsoid, WGS84, surface_normal};
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use atlas_math::{DQuat, DVec3};
use core::f64::consts::{FRAC_PI_2, PI, TAU};
use core::ops::{Add, Sub};

/// A finger on the picture: points to the right and down from its upper left corner, and when it
/// was there, in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Finger {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub time: f64,
}

/// Width and height of the picture in points.
pub type View = (f64, f64);

/// Time constant with which the Earth comes to rest after it was let go in motion, seconds.
pub const GLIDE: f64 = 0.35;
/// The height that two fingers can reach, metres: from there the Earth is a ball that a hand could hold. (The
/// other way it is [`LOWEST`].)
pub const HIGHEST: f64 = 5.0e7;

/// Points that a finger of two has to move before it is clear what they want.
const UNDECIDED: f64 = 8.0;
/// Points that two fingers have to move along their circle before they turn the picture. Nobody
/// parts them without turning them a little.
const TURNS_AFTER: f64 = 12.0;
/// How much two fingers raise the view with each point up, radians.
const RAISE: f64 = 0.3 * PI / 180.0;
/// Seconds without motion after which a finger has come to rest, and seconds that tell its speed.
const RESTED: f64 = 0.05;
const RECENT: f64 = 0.1;
/// Points per second below which letting go is just that.
const SLOWEST_GLIDE: f64 = 50.0;
/// When what is left of a glide is less than this, in points, it is over.
const REST: f64 = 0.25;
/// A glide goes at most this far in a second: in heights over the ground, and in radians.
const FASTEST_GLIDE: (f64, f64) = (8.0, 3.0);
/// More fingers than these are not looked at. Only the first two of them count.
const MOST_FINGERS: usize = 5;

/// A point of the picture, or the way from one to another.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    x: f64,
    y: f64,
}

impl Add for Place {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self { x: self.x + o.x, y: self.y + o.y }
    }
}

impl Sub for Place {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self { x: self.x - o.x, y: self.y - o.y }
    }
}

impl Place {
    fn times(self, k: f64) -> Self {
        Self { x: self.x * k, y: self.y * k }
    }

    fn length(self) -> f64 {
        self.x.hypot(self.y)
    }
}

impl Finger {
    fn place(&self) -> Place {
        Place { x: self.x, y: self.y }
    }
}

/// What the fingers have hold of.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Grip {
    #[default]
    Nothing,
    /// One finger has this place of the Earth, seen so far from the finger.
    Ground {
        ground: DVec3,
        off: Place,
    },
    /// One finger has what is in this direction.
    Sky(DVec3),
    /// Two fingers have not said yet what they want.
    Two,
    Pinch(Pinch),
    Raise(Raise),
}

/// Two fingers that part, turn and move together. What they had when they began, and:
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pinch {
    /// The ground between them, if there is any.
    ground: Option<DVec3>,
    spread: f64,
    height: f64,
    /// How far the view is raised from straight down.
    raised: f64,
    /// The way from one finger to the other, clockwise from the right, as it was last.
    angle: f64,
    /// How far they have turned in all, and whether that was enough to be meant.
    turned: f64,
    turning: bool,
}

/// Two fingers that raise the view. What they had when they began:
#[derive(Clone, Copy, Debug, PartialEq)]
struct Raise {
    /// The ground in the middle of the picture, if there is any, and how far away it is.
    ground: Option<DVec3>,
    distance: f64,
    y: f64,
    height: f64,
    raised: f64,
}

/// What goes on after the last finger has let go.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Glide {
    /// Points per second.
    speed: f64,
    way: Way,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// The camera goes around the Earth: by this with each point, as an axis times an angle.
    Around(DVec3),
    /// The view turns: as if the finger, from this place on, went this way with each point.
    Look { direction: DVec3, place: Place, way: Place },
}

/// See the module documentation. [`down`](Self::down), [`moved`](Self::moved) and [`up`](Self::up)
/// tell it what the fingers do; [`step`](Self::step) moves the camera.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hand {
    /// In the order in which they came.
    fingers: [Finger; MOST_FINGERS],
    count: usize,
    /// Where the first two were when they took hold.
    from: [Place; 2],
    grip: Grip,
    /// The camera does not know yet where they are now.
    moved: bool,
    /// The last places of a finger that is alone. The newest is the last one.
    trail: [Finger; 8],
    /// Since when it has been alone, if it was not from the start.
    alone_since: Option<f64>,
    glide: Option<Glide>,
    /// The Earth, as high everywhere as the ground is that they have hold of, or that they had last.
    earth: Ellipsoid,
}

impl Hand {
    /// A finger touches the picture.
    pub fn down(&mut self, camera: &mut Camera, view: View, finger: Finger) {
        self.down_over(&Flat, camera, view, finger);
    }

    /// The same over ground.
    pub fn down_over(&mut self, over: &dyn Ground, camera: &mut Camera, view: View, finger: Finger) {
        self.follow(over, camera, view);
        self.glide = None;
        self.forget(finger.id); // it cannot be there, unless something went unsaid
        if self.count < MOST_FINGERS && finger.is_a_place() {
            self.fingers[self.count] = finger;
            self.count += 1;
        }
        self.alone_since = None;
        self.take_hold(over, camera, view);
    }

    /// It is somewhere else. The camera follows with the next step.
    pub fn moved(&mut self, finger: Finger) {
        let known = self.fingers[..self.count].iter_mut().find(|f| f.id == finger.id);
        let Some(known) = known.filter(|_| finger.is_a_place()) else { return };
        *known = finger;
        self.moved = true;
        if self.count == 1 {
            self.trail.rotate_left(1);
            self.trail[self.trail.len() - 1] = finger;
        }
    }

    /// It lets go.
    pub fn up(&mut self, camera: &mut Camera, view: View, finger: Finger) {
        self.up_over(&Flat, camera, view, finger);
    }

    /// The same over ground.
    pub fn up_over(&mut self, over: &dyn Ground, camera: &mut Camera, view: View, finger: Finger) {
        self.follow(over, camera, view);
        if self.count == 1 && self.fingers[0].id == finger.id {
            self.glide = self.let_go(camera, view, finger.time);
        }
        self.forget(finger.id);
        self.alone_since = Some(finger.time);
        self.take_hold(over, camera, view);
    }

    /// Nothing is held any more, and nothing goes on: the system took the fingers for something
    /// else, or nobody looks any more.
    pub fn release(&mut self) {
        *self = Self::default();
    }

    /// Every further step would leave the camera where it is.
    pub fn is_still(&self) -> bool {
        !self.moved && self.glide.is_none()
    }

    /// At least one finger is on the picture, moving or not.
    pub fn holds(&self) -> bool {
        self.count > 0
    }

    /// Moves `camera` to where the fingers want it, or lets `dt` seconds pass after the last one
    /// has let go.
    pub fn step(&mut self, camera: &mut Camera, view: View, dt: f64) {
        self.step_over(&Flat, camera, view, dt);
    }

    /// The same over ground. A mountain on the way of a glide lifts the camera, and it glides on.
    pub fn step_over(&mut self, over: &dyn Ground, camera: &mut Camera, view: View, dt: f64) {
        self.follow(over, camera, view);
        let Some(Glide { speed, way }) = &mut self.glide else { return };
        // Exactly what an exponential covers in this time, so that the frame rate does not matter.
        let fade = (-dt / GLIDE).exp();
        let points = *speed * GLIDE * (1.0 - fade);
        *speed *= fade;
        match way {
            Way::Around(turn) => *camera = around(&self.earth, camera, *turn * points),
            Way::Look { direction, place, way } => {
                *place = *place + way.times(points);
                look(camera, view, *direction, *place);
            }
        }
        camera.lift(over);
        if *speed * GLIDE < REST {
            self.glide = None;
        }
    }

    fn forget(&mut self, id: u32) {
        if let Some(k) = self.fingers[..self.count].iter().position(|f| f.id == id) {
            self.fingers.copy_within(k + 1..self.count, k);
            self.count -= 1;
        }
    }

    /// Finds out what is under the fingers that there are now.
    fn take_hold(&mut self, over: &dyn Ground, camera: &Camera, view: View) {
        let first = self.fingers[0];
        self.from = [first.place(), self.fingers[1].place()];
        self.trail = [first; 8];
        self.grip = match self.count {
            0 => Grip::Nothing,
            1 => {
                let place = first.place();
                let off = middle(view) - place;
                let (earth, ground) = touched(over, camera, view, place);
                self.earth = earth;
                // From far away there is much sky, and nothing in it to look for. A finger there
                // turns the Earth as one in the middle of the picture would.
                let far = highest_view(&earth, stand(&earth, camera).1) == 0.0;
                match (ground, ground_at(&earth, camera, view, middle(view)).filter(|_| far)) {
                    (Some(ground), _) => Grip::Ground { ground, off: Place::default() },
                    (None, Some(ground)) => Grip::Ground { ground, off },
                    (None, None) => Grip::Sky(direction(camera, view, place)),
                }
            }
            _ => Grip::Two,
        };
    }

    /// Moves the camera to where the fingers are now.
    fn follow(&mut self, over: &dyn Ground, camera: &mut Camera, view: View) {
        if !core::mem::take(&mut self.moved) {
            return;
        }
        let (a, b) = (self.fingers[0].place(), self.fingers[1].place());
        let start = *camera;
        match &mut self.grip {
            Grip::Nothing => {}
            Grip::Ground { ground, off } => {
                let height = stand(&self.earth, camera).1;
                if height <= 0.0 {
                    // A key has taken the camera below what the finger holds, and from below there is nothing to go around. It takes hold anew.
                    self.take_hold(over, camera, view);
                } else {
                    *camera = hold(&self.earth, camera, view, *ground, a + *off, height, 0.0);
                }
            }
            Grip::Sky(direction) => look(camera, view, *direction, a),
            Grip::Two => {
                if let Some((raising, share)) = decide(self.from, [a, b]) {
                    // They take hold where it was clear, and not where they are by now: a slow device looks only
                    // now and then, and what they did meanwhile would be lost.
                    self.from = on_the_way(self.from, [a, b], share);
                    let begin = if raising { raise } else { pinch };
                    (self.earth, self.grip) = begin(over, camera, view, self.from);
                    self.moved = true;
                    self.follow(over, camera, view); // (only once more: it is another grip now)
                }
            }
            Grip::Pinch(pinch) => pinch.follow(&self.earth, camera, view, [a, b]),
            Grip::Raise(raising) => {
                raising.follow(&self.earth, camera, view, [a, b]);
                // The ground has come into the middle of the picture: from here on about that.
                if raising.ground.is_none() && ground_at(&self.earth, camera, view, middle(view)).is_some() {
                    (self.earth, self.grip) = raise(over, camera, view, [a, b]);
                }
            }
        }
        self.lift(over, camera, view, [a, b], &start);
    }

    /// Where the ground is higher it lifts the camera ([`Camera::lift`]). What the fingers hold stays under them all the same: from the new height the
    /// camera has to be elsewhere for that, and there the ground may be higher once more. `start` is where the camera was before.
    fn lift(&mut self, over: &dyn Ground, camera: &mut Camera, view: View, places: [Place; 2], start: &Camera) {
        /// Each takes some microseconds, and most of the time there are two.
        const ROUNDS: u32 = 24;
        let held = match self.grip {
            Grip::Ground { ground, off } => Some((ground, places[0] + off)),
            Grip::Pinch(Pinch { ground: Some(ground), .. }) => Some((ground, between(places))),
            Grip::Raise(Raise { ground: Some(ground), .. }) => Some((ground, middle(view))),
            _ => None,
        };
        let height = stand(&self.earth, camera).1;
        let asked = held.map_or(0.0, |(ground, _)| (ground - camera.pos).length());
        for _ in 0..ROUNDS {
            let before = camera.pos;
            camera.lift(over);
            let Some((ground, place)) = held.filter(|_| camera.pos != before) else { return };
            if let Grip::Raise(_) = self.grip {
                // The ground behind the camera is in the way: the view is raised less. (How far, the fingers say anew every time.)
                look(camera, view, (ground - camera.pos).normalize(), place);
                return;
            }
            if (camera.pos - before).length() < 1.0e-5 * asked {
                return; // a hundredth of a point
            }
            *camera = hold(&self.earth, camera, view, ground, place, stand(&self.earth, camera).1, 0.0);
            // (A camera that comes out on top of a ridge 200 m high needs 1.2, and with 1.5 it still jumps now and then.)
            if (ground - camera.pos).length() > 1.25 * asked {
                break;
            }
        }
        // The ground behind the camera is steeper than the way to what is held: farther back it is only higher, and so on for kilometres. Then the camera
        // goes no farther back, only up if two fingers ask for that, and the view turns.
        let (up, _) = stand(&self.earth, start);
        *camera = Camera { pos: ground_below(&self.earth, up) + up * height, ..*start };
        camera.lift(over);
        if let Some((ground, place)) = held {
            look(camera, view, (ground - camera.pos).normalize(), place);
        }
        if let Grip::Pinch(pinch) = &mut self.grip {
            pinch.raised = raised(camera, up);
        }
    }

    /// What goes on when the only finger lets go at this time.
    fn let_go(&self, camera: &Camera, view: View, time: f64) -> Option<Glide> {
        // Two fingers do not let go at the same moment. What the last one does until it follows
        // is not meant.
        if self.alone_since.is_some_and(|since| time - since < 1.5 * RECENT) {
            return None;
        }
        let last = self.trail[self.trail.len() - 1];
        let first = self.trail.iter().find(|f| time - f.time <= RECENT)?;
        let passed = last.time - first.time;
        if time - last.time > RESTED || passed < 0.1 * RECENT {
            return None;
        }
        let way = (last.place() - first.place()).times(1.0 / passed);
        let speed = way.length();
        if speed < SLOWEST_GLIDE {
            return None;
        }
        let way = way.times(1.0 / speed); // one point
        match self.grip {
            Grip::Ground { ground, off } => {
                let height = stand(&self.earth, camera).1;
                if height <= 0.0 {
                    return None; // a key has taken the camera below it
                }
                let next = hold(&self.earth, camera, view, ground, last.place() + off + way, height, 0.0);
                let q = next.orient.mul(back(camera.orient));
                let axis = DVec3::new(q.x, q.y, q.z);
                let (sin, cos) = (axis.length(), q.w);
                if sin == 0.0 {
                    return None;
                }
                let angle = 2.0 * (sin * cos.signum()).atan2(cos.abs());
                let (heights, radians) = FASTEST_GLIDE;
                let most = (heights * height / self.earth.a).min(radians) / angle.abs();
                Some(Glide { speed: speed.min(most), way: Way::Around(axis * (angle / sin)) })
            }
            Grip::Sky(direction) => Some(Glide { speed, way: Way::Look { direction, place: last.place(), way } }),
            _ => None,
        }
    }
}

impl Finger {
    fn is_a_place(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.time.is_finite()
    }
}

/// Whether two fingers want to raise the view (or else to pinch and to turn), once they have moved
/// far enough to tell; and after which share of their way that was, if they went at a steady pace.
fn decide([a0, b0]: [Place; 2], [a, b]: [Place; 2]) -> Option<(bool, f64)> {
    let (da, db) = (a - a0, b - b0);
    let far = da.length().max(db.length());
    let beside = (b0.x - a0.x).abs() > (b0.y - a0.y).abs();
    let upright = da.y.abs() + db.y.abs() > 2.0 * (da.x.abs() + db.x.abs());
    let (less, more) = (da.y.abs().min(db.y.abs()), da.y.abs().max(db.y.abs()));
    let (raising, after) = match beside && upright {
        false => (false, UNDECIDED),
        true if less * 4.0 >= more => (da.y * db.y > 0.0, UNDECIDED),
        // One is ahead of the other. That may be all there is, or the other is about to follow.
        true => (false, 2.0 * UNDECIDED),
    };
    (far >= after).then(|| (raising, after / far))
}

fn between([a, b]: [Place; 2]) -> Place {
    (a + b).times(0.5)
}

/// Where two fingers were after this share of their way: at a steady pace in how far apart they are, in the
/// direction from one to the other, and in where their middle is. (If each of them went straight, two that only go
/// around each other would have been closer together on the way, and the height would change by that.)
fn on_the_way(from: [Place; 2], to: [Place; 2], share: f64) -> [Place; 2] {
    let apart = |[a, b]: [Place; 2]| ((b - a).length(), (b.y - a.y).atan2(b.x - a.x));
    let ((far, angle), (far_now, angle_now)) = (apart(from), apart(to));
    let (far, angle) = (far + (far_now - far) * share, angle + wrapped(angle_now - angle) * share);
    let middle = between(from) + (between(to) - between(from)).times(share);
    let half = Place { x: angle.cos(), y: angle.sin() }.times(0.5 * far);
    [middle - half, middle + half]
}

fn pinch(over: &dyn Ground, camera: &Camera, view: View, places: [Place; 2]) -> (Ellipsoid, Grip) {
    let (earth, ground) = touched(over, camera, view, between(places));
    let (up, height) = stand(&earth, camera);
    let way = places[1] - places[0];
    let pinch = Pinch {
        ground,
        spread: way.length().max(1.0),
        height,
        raised: raised(camera, up),
        angle: way.y.atan2(way.x),
        turned: 0.0,
        turning: false,
    };
    (earth, Grip::Pinch(pinch))
}

impl Pinch {
    fn follow(&mut self, earth: &Ellipsoid, camera: &mut Camera, view: View, places: [Place; 2]) {
        let way = places[1] - places[0];
        let spread = way.length().max(1.0);
        let height = (self.height * self.spread / spread).clamp(LOWEST.min(self.height), HIGHEST.max(self.height));
        let angle = way.y.atan2(way.x);
        let turn = wrapped(angle - self.angle);
        self.angle = angle;
        self.turned += turn;
        // (What it takes to be sure does not count, and all that they have turned beyond that does.)
        let beyond = self.turned.abs() - TURNS_AFTER / (spread * 0.5);
        let turn = match self.turning {
            true => turn,
            false => beyond.max(0.0).copysign(self.turned),
        };
        self.turning |= beyond > 0.0;

        // Going up, the view comes down: from far away it would be a view of the sky.
        let (up, _) = stand(earth, camera);
        let beyond = (self.raised - highest_view(earth, self.height)).max(0.0);
        let most = if height > self.height { highest_view(earth, height) + beyond } else { PI };
        camera.orient = raised_by(camera.orient, up, self.raised.min(most) - raised(camera, up));

        match self.ground {
            // The fingers take the picture with them, so the camera turns the other way.
            Some(ground) => *camera = hold(earth, camera, view, ground, between(places), height, -turn),
            None => {
                camera.pos = ground_below(earth, up) + up * height;
                camera.orient = DQuat::from_axis_angle(up, turn).mul(camera.orient).normalize();
            }
        }
    }
}

fn raise(over: &dyn Ground, camera: &Camera, view: View, places: [Place; 2]) -> (Ellipsoid, Grip) {
    let (earth, ground) = touched(over, camera, view, middle(view));
    let (up, height) = stand(&earth, camera);
    let distance = ground.map_or(0.0, |ground| (ground - camera.pos).length());
    (earth, Grip::Raise(Raise { ground, distance, y: between(places).y, height, raised: raised(camera, up) }))
}

impl Raise {
    fn follow(&mut self, earth: &Ellipsoid, camera: &mut Camera, view: View, places: [Place; 2]) {
        let (up, _) = stand(earth, camera);
        let wanted = (self.raised + (self.y - between(places).y) * RAISE).max(0.0);
        let Some(ground) = self.ground else {
            // Nothing to go around: the view turns where it is.
            let wanted = wanted.min(PI - 0.2);
            camera.orient = raised_by(camera.orient, up, wanted - raised(camera, up)).normalize();
            return;
        };
        // The lower the camera comes on its way around, the higher it may look.
        let (mut to, mut height) = (self.raised, self.height);
        for _ in 0..4 {
            to = wanted.min(highest_view(earth, height).max(self.raised));
            height = self.height_when(earth, to).max(LOWEST);
        }
        camera.orient = raised_by(camera.orient, up, to - raised(camera, up));
        *camera = hold(earth, camera, view, ground, middle(view), height, 0.0);
    }

    /// The height from which the ground in the middle of the picture is as far away as it was,
    /// when the view is raised so far.
    fn height_when(&self, earth: &Ellipsoid, raised: f64) -> f64 {
        let above = |raised: f64| {
            // A triangle: the middle of the Earth, the ground, the camera.
            let (side, ahead) = (self.distance * raised.sin(), self.distance * raised.cos());
            ahead - side * side / (earth.a + (earth.a * earth.a - side * side).max(0.0).sqrt())
        };
        // (As a share, so that nothing changes before anything has.)
        self.height * (above(raised) / above(self.raised)).clamp(0.0, 1.0e3)
    }
}

// --- Where things are.

fn middle((width, height): View) -> Place {
    Place { x: width * 0.5, y: height * 0.5 }
}

/// What is seen at this place of the picture, as a unit vector.
fn direction(camera: &Camera, view: View, place: Place) -> DVec3 {
    let per_point = 2.0 * (camera.fov_y * 0.5).tan() / view.1.max(1.0);
    let off = (place - middle(view)).times(per_point);
    (camera.forward() + camera.right() * off.x - camera.up() * off.y).normalize()
}

/// Straight up at the camera, and its height.
fn stand(earth: &Ellipsoid, camera: &Camera) -> (DVec3, f64) {
    let g = earth.geodetic(camera.pos);
    (surface_normal(g.lat, g.lon), g.height)
}

/// The place of the ellipsoid where this is straight up, and the other way round.
fn ground_below(earth: &Ellipsoid, up: DVec3) -> DVec3 {
    let axes = DVec3::new(earth.a, earth.a, earth.b);
    let scaled = up.mul_elem(axes);
    scaled.mul_elem(axes) * (1.0 / scaled.length())
}

fn up_at(earth: &Ellipsoid, ground: DVec3) -> DVec3 {
    let k = (earth.a / earth.b) * (earth.a / earth.b);
    DVec3::new(ground.x, ground.y, ground.z * k).normalize()
}

/// How far from straight down the ground can be held, from this height. It is seen at about eight
/// degrees there. Farther out a point of the picture is kilometres, and then there is no ground.
fn flattest(earth: &Ellipsoid, height: f64) -> f64 {
    (0.99 * earth.b / (earth.a + height.max(0.0))).asin()
}

/// How far fingers raise the view from straight down, at this height: to the horizon near the
/// ground, and by twice as much less as the horizon is lower there. From 2,600 km on not at all.
fn highest_view(earth: &Ellipsoid, height: f64) -> f64 {
    let dip = (earth.a / (earth.a + height.max(0.0))).acos();
    (FRAC_PI_2 - 2.0 * dip).max(0.0).min(flattest(earth, height))
}

/// `direction`, if the ground can be held there from this height; else the nearest to it, towards
/// straight down, where it can.
fn lowered(earth: &Ellipsoid, direction: DVec3, up: DVec3, height: f64) -> DVec3 {
    let (sin, cos) = flattest(earth, height).sin_cos();
    let down = -direction.dot(up);
    let side = direction + up * down;
    if down >= cos || side == DVec3::ZERO { direction } else { side * (sin / side.length()) - up * cos }
}

/// The Earth, as high as the ground at this place of the picture, and the place of the ground, if it can be held. If not, the Earth is as
/// high as the ground under the camera. (Who touches a mountain that is higher than the camera, or seen from too low, turns the view.
/// That keeps it under the finger as well.)
fn touched(over: &dyn Ground, camera: &Camera, view: View, place: Place) -> (Ellipsoid, Option<DVec3>) {
    let earth = WGS84.raised(over.seen(camera, direction(camera, view, place)));
    match ground_at(&earth, camera, view, place) {
        Some(ground) => (earth, Some(ground)),
        None => (WGS84.raised(over.under(camera).unwrap_or(0.0)), None),
    }
}

/// The ground at this place of the picture, if it can be held.
fn ground_at(earth: &Ellipsoid, camera: &Camera, view: View, place: Place) -> Option<DVec3> {
    let (up, height) = stand(earth, camera);
    let direction = direction(camera, view, place);
    if -direction.dot(up) < flattest(earth, height).cos() {
        return None;
    }
    let (near, _) = earth.ray(camera.pos, direction).filter(|(near, _)| *near > 0.0)?;
    Some(camera.pos + direction * near)
}

// --- Turning.

/// The same angle between -π and π.
fn wrapped(angle: f64) -> f64 {
    angle - TAU * (angle / TAU).round()
}

fn back(q: DQuat) -> DQuat {
    DQuat { x: -q.x, y: -q.y, z: -q.z, w: q.w }
}

/// The shortest turn from one unit vector to another.
fn shortest(from: DVec3, to: DVec3) -> DQuat {
    let axis = from.cross(to);
    DQuat { x: axis.x, y: axis.y, z: axis.z, w: 1.0 + from.dot(to) }.normalize()
}

/// What is to the right of a camera, along the ground.
fn level_right(orient: DQuat, up: DVec3) -> DVec3 {
    let right = orient.rotate(DVec3::X);
    let level = right - up * right.dot(up);
    if level.length_squared() > 1.0e-6 { level.normalize() } else { right }
}

/// How far the view is raised from straight down, about what is to its right: 90 degrees are the
/// horizon. (Not the angle between the two, which has no sign. To correct a view that is off to the
/// side by that would make it worse with every step.)
fn raised(camera: &Camera, up: DVec3) -> f64 {
    let forward = camera.forward();
    forward.dot(up.cross(level_right(camera.orient, up))).atan2(-forward.dot(up))
}

/// Raises the view by an angle. The horizon stays as level as it is.
fn raised_by(orient: DQuat, up: DVec3, angle: f64) -> DQuat {
    DQuat::from_axis_angle(level_right(orient, up), angle).mul(orient)
}

/// North where `up` is straight up; shorter towards the poles, and nothing there.
fn north(up: DVec3) -> DVec3 {
    up.cross(DVec3::Z.cross(up))
}

/// How far `direction` is to the left of north.
fn left_of_north(direction: DVec3, up: DVec3) -> f64 {
    (-direction.dot(DVec3::Z.cross(up))).atan2(direction.dot(north(up)))
}

/// How much north counts: all up to 75 degrees of latitude, and nothing from 85 on. Around a pole
/// it is in another direction with every step, and a picture that keeps to it spins.
fn north_counts(up: DVec3) -> f64 {
    let latitude = up.z.clamp(-1.0, 1.0).asin().abs().to_degrees();
    let t = ((85.0 - latitude) / 10.0).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The camera that has `ground` at `place` in its picture, `height` metres high. The horizon is
/// where `camera` has it, and so is north, but for `turn` to the right.
///
/// Turning a camera about the middle of the Earth keeps its height and its view of the horizon.
/// So it is turned until the ground is where it is wanted, by the shortest way, and then about
/// that ground, until north is right. On a ball that would be all. The Earth is one, but for one
/// part in 298, and that is how much of an error is left with every round.
fn hold(earth: &Ellipsoid, camera: &Camera, view: View, ground: DVec3, place: Place, height: f64, turn: f64) -> Camera {
    /// Rounds, and how many of them care about north. The rest are for the place alone.
    const ROUNDS: (u32, u32) = (12, 8);
    let (from, _) = stand(earth, camera);
    let (ray, before, wanted_up) = (lowered(earth, direction(camera, view, place), from, height), north(from), up_at(earth, ground));
    let close = 1.0e-15 + 1.0e-9 * height / earth.a;
    let mut turned = DQuat::IDENTITY;
    let mut left_wanted = None;
    for round in 0..ROUNDS.0 {
        let (up, ray) = (turned.rotate(from), turned.rotate(ray));
        let pos = ground_below(earth, up) + up * height;
        let Some((near, _)) = earth.ray(pos, ray) else { break };
        let there = up_at(earth, pos + ray * near);
        turned = shortest(there, wanted_up).mul(turned).normalize();

        let up = turned.rotate(from);
        let left = left_of_north(turned.rotate(before), up);
        let left_wanted = *left_wanted.get_or_insert((1.0 - north_counts(up)) * left - turn);
        let too_far_right = if round < ROUNDS.1 { wrapped(left_wanted - left) } else { 0.0 };
        if (there - wanted_up).length() <= close && too_far_right.abs() < 1.0e-12 {
            break;
        }
        // To turn about the ground takes the camera elsewhere, where north is elsewhere too. With
        // a pole near the way there is little to be had by turning, and then little is done.
        let gain = wanted_up.dot(up) - up.z * wanted_up.dot(north(up)) / (1.0 - up.z * up.z).max(1.0e-12);
        turned = DQuat::from_axis_angle(wanted_up, too_far_right * gain / (gain * gain).max(0.25)).mul(turned);
    }
    let up = turned.rotate(from).normalize();
    Camera { pos: ground_below(earth, up) + up * height, orient: turned.mul(camera.orient).normalize(), ..*camera }
}

/// The camera, taken around the Earth by an axis times an angle, at its height and with its view of
/// the horizon and of north.
fn around(earth: &Ellipsoid, camera: &Camera, turn: DVec3) -> Camera {
    let angle = turn.length();
    if angle == 0.0 {
        return *camera;
    }
    let (from, height) = stand(earth, camera);
    let turned = DQuat::from_axis_angle(turn * (1.0 / angle), angle);
    let up = turned.rotate(from).normalize();
    let left = left_of_north(turned.rotate(north(from)), up) * north_counts(up);
    let orient = DQuat::from_axis_angle(up, -left).mul(turned).mul(camera.orient).normalize();
    Camera { pos: ground_below(earth, up) + up * height, orient, ..*camera }
}

/// Turns the camera where it is, so that it sees `direction` at `place`. The horizon stays as
/// level as it is.
fn look(camera: &mut Camera, view: View, direction: DVec3, place: Place) {
    let (up, _) = stand(&WGS84, camera);
    let bank = DQuat::from_axis_angle(DVec3::Z, level_roll(camera).unwrap_or(0.0));
    // The place as a level camera has it: to the right, up, and ahead.
    let ray = bank.rotate(back(camera.orient).rotate(self::direction(camera, view, place)));
    let (right, above, ahead) = (ray.x, ray.y, -ray.z);
    let rise = direction.dot(up);
    let level = direction - up * rise;
    if level.length_squared() < 1.0e-12 || ahead <= 0.0 {
        return;
    }
    // First how far the nose is up, which decides how high the place is. There are two answers, one
    // of them for a camera that looks over its shoulder: the one closer to how it is now counts.
    let now = raised(camera, up) - FRAC_PI_2;
    let sum = (rise / above.hypot(ahead)).clamp(-1.0, 1.0).asin();
    let nose = [sum, PI - sum, -PI - sum].map(|sum| sum - above.atan2(ahead));
    let nose = nose.into_iter().min_by(|a, b| (a - now).abs().total_cmp(&(b - now).abs())).unwrap_or(now);
    let nose = nose.clamp(-FRAC_PI_2, FRAC_PI_2 - 0.2);
    let (sin, cos) = nose.sin_cos();
    // ...and then where it looks along the ground.
    let level = level.normalize();
    let aside = right.atan2(ahead * cos - above * sin);
    let heading = level * aside.cos() + up.cross(level) * aside.sin();
    let (forward, right) = (heading * cos + up * sin, heading.cross(up));
    camera.orient = DQuat::from_axes(right, right.cross(forward), -forward).mul(bank).normalize();
}
