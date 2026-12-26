//! The drawing itself, and nothing else: whoever wants another icon writes it here.
//!
//! It is 108 wide and 108 high, as Android wants it, with 0 at the upper left. Android moves its layers a little and lays a shape
//! over them that every phone chooses for itself. Of all that one sees the 72 in the middle at most, and a circle of 66 for certain.
//! So what matters stays in that circle, and the background goes on to the edge.
//!
//! An A over the globe: its legs are the meridians 32.4 degrees to the left and to the right of the middle, from the pole to
//! 22 degrees south, and its bar is the parallel of 16.5 degrees north, on a globe of 28 that is seen from 24 degrees north.
//! From far away circles on a globe are parts of ellipses, and so they are written here as such.
//!
//! In a picture of 24 pixels, the smallest one that has to be readable, a pixel is 3 wide, and the lines between them are at 18,
//! 21, 24 and so on. So the legs and the bar are 6 wide, the legs are at 36 to 42 and at 66 to 72 where they are upright, and
//! the bar is at 54 to 60, or as near to that as a bow can be. That is why the degrees are no round numbers.
//!
//! What gives it depth is light from the upper left, a thin glow around the globe, and soft shadows to the lower right of the legs and
//! of the bar. A shadow with a soft edge is a line of a colour that hides little, four times, each one narrower: Android has no other
//! soft edges for a drawing like this one.

use super::Paint::{Flat, Linear, Radial};
use super::{Drawing, Shape};

/// The release that this drawing is for. Until 1.0 each one has another icon (`releases.rs`), so whoever draws the next one says so
/// here first.
pub const RELEASE: &str = "0.2.0";

/// What is not the same in every icon: the bar. Another colour is one more of these, and no other drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// What its picture is called.
    pub name: &'static str,
    /// At both ends, and where it is lightest.
    bar: [u32; 2],
}

/// A blue between those of the water and of the air.
pub const FOR_EVERYBODY: Look = Look { name: "icon", bar: [0xff4fa3e8, 0xff63b6f4] };
/// The debug package has an orange bar, so that nobody takes one for the other.
pub const DEBUG: Look = Look { name: "icon-debug", bar: [0xffffab26, 0xffffc04f] };
pub const LOOKS: [Look; 2] = [FOR_EVERYBODY, DEBUG];

const WHITE: u32 = 0xffffffff;

const ALL: &str = "M0,0L108,0L108,108L0,108Z";
/// As far as the glow goes, the edge of the air, and the Earth in it.
const GLOW: &str = "M54,19A35,35 0 0 1 54,89A35,35 0 0 1 54,19Z";
const AIR: &str = "M54,24A30,30 0 0 1 54,84A30,30 0 0 1 54,24Z";
const EARTH: &str = "M54,25.8A28.2,28.2 0 0 1 54,82.2A28.2,28.2 0 0 1 54,25.8Z";
/// Natural Earth's land at 1:110 million (public domain), as it is seen from far above 30 degrees north and 14 east, without
/// what is smaller than 3.3, and with no more corners than it takes to stay within 0.84 of the coast.
const LAND: &str = "M60.3,30L62.2,28.8L56.4,26.3L63.1,27.3L60.4,26.7L68.6,29.9L74.7,34.8L79.7,42.5L82.2,53.6L80.9,48.7L79.4,47.4L79,56.8\
    L76.4,51.9L74.2,51.3L70,52.7L67.9,51.6L69.8,54.2L71,52.5L72.7,53.8L71.6,57.1L67.5,60.6L61.7,53.4L67.3,61.1L70.6,59.9L70.2,62.5\
    L65.7,69.3L66.3,72.4L61.7,77.5L56.3,79.5L54.2,76.4L51.7,66.4L49.3,65.1L43.5,65.2L39.7,59.4L40.5,56.1L46.2,50.5L52.8,50.5L52.5,52.1\
    L56.2,53.8L57.1,52.5L62.4,52.7L62.5,49.9L59.3,50.4L58.6,49.1L63.8,47.2L61.7,45.8L62.1,44.7L60.9,46.4L59.6,45.5L59.4,48.2L57.2,48.9\
    L57.6,50.7L53.7,46.4L55.7,49L54.8,50.1L52.2,47L50.1,47.4L47.7,50.3L45.2,49.7L45.8,46.8L48.6,46.8L48.1,44.5L52.3,42.7L53.1,40.9\
    L52.8,42.2L54,42.6L56.7,41.1L57.7,39.6L55.8,39.5L56,37.3L54.5,41.6L51.9,40.4L54.9,35.9L58.7,36.1L57.7,36.9L58.9,37.8L59.1,35.8\
    L62.6,34.4L60.8,32.9L63.7,34.6L61.3,32.7L62.2,32.5Z\
    M44.4,29.9L40.2,30.7L36.4,34.4L41,32.2L37.8,37.7L34.8,37L35.9,37.3L35.2,39.2L33.7,38.2L31.5,39.2L32.1,38.5L28.6,42.6L30.7,38L26.7,47\
    L26.2,51.2L29,61L32.7,65.5L32.6,70.6L31.5,70.5L33.3,73.2L36.2,75.9L30,68.9L26.6,60.7L25.8,53.7L26.7,47L29.6,39.8L34.4,33.7L31.7,36.7\
    L37.2,31.3L44,27.6L54.4,25.9L45.8,28Z\
    M51.9,30.9L48.3,34.9L42,36.5L47.7,30.5Z\
    M66.2,46.6L68,48.3L67.3,46.2L65.6,43.8L64.8,45.3Z\
    M49.7,40.2L50.2,43.6L47.9,43.7Z\
    M70.1,70.8L68,75L66.8,75.4L66.9,74.3Z";

const LEGS: &str = "M40.09,72.5A28,13.706 -75.53 0 1 54,28.42A28,13.706 75.53 0 1 67.91,72.5";
const BAR: &str = "M40.41,56.15A26.847,10.92 0 0 0 67.59,56.15";
/// The same bow, 3 shorter at both ends: its shadow does not lie on the outer sides of the legs.
const SHORT_BAR: &str = "M43.4,56.77A26.847,10.92 0 0 0 64.6,56.77";
/// The same as what one sees of `AIR` around `EARTH`, as a line.
const RING: &str = "M54,24.9A29.1,29.1 0 0 1 54,83.1A29.1,29.1 0 0 1 54,24.9Z";

/// How wide each line of a shadow is, and its colour.
type Shadow = [(f64, u32); 4];

pub fn drawing(look: Look) -> Drawing {
    let line = |path: &str, colour: u32, width: f64, is_round: bool| Shape::line(path, Flat(colour), width, is_round);
    let shadow = |of: &str, by: [f64; 2], lines: Shadow| lines.map(|(width, colour)| line(of, colour, width, true).moved(by));
    let middle = [54.0, 54.0];
    let [end, lightest] = look.bar;

    // From behind to the front.
    let space = Radial([40.0, 34.0], 54.0, vec![(0.0, 0xff16305f), (1.0, 0xff0a1836)]);
    let glow = Radial(middle, 35.0, vec![(0.0, 0x006fd0ff), (0.829, 0x006fd0ff), (0.857, 0x386fd0ff), (1.0, 0x006fd0ff)]);
    let air = Linear([[34.0, 34.0], [74.0, 74.0]], vec![(0.0, 0xffa6e4ff), (0.5, 0xff6fd0ff), (1.0, 0xff3f9fe0)]);
    let water = Flat(0xff1a62cc);
    let land = Flat(0xff3f84e2);
    let light = vec![(0.0, 0x42ffffff), (0.42, 0x00ffffff), (0.42, 0x00030d26), (0.7, 0x40030d26), (1.0, 0xb3030d26)];
    let light = Radial([41.0, 39.0], 51.0, light);
    let under_the_legs = [(9.8, 0x0d030d26), (8.8, 0x12030d26), (7.8, 0x17030d26), (6.8, 0x1f030d26)];
    let under_the_bar = [(7.6, 0x14030d26), (6.6, 0x1a030d26), (5.6, 0x1f030d26), (4.6, 0x21030d26)];
    let along = Linear([[39.6, 0.0], [68.4, 0.0]], vec![(0.0, end), (0.42, lightest), (1.0, end)]);

    let globe = [(GLOW, glow), (AIR, air), (EARTH, water), (LAND, land), (EARTH, light)].map(|(path, paint)| Shape::area(path, paint));
    let a = shadow(LEGS, [1.1, 1.5], under_the_legs).into_iter().chain([line(LEGS, WHITE, 6.0, true)]);
    let a = a.chain(shadow(SHORT_BAR, [0.6, 1.5], under_the_bar)).chain([Shape::line(BAR, along, 6.0, false)]);
    Drawing {
        background: vec![Shape::area(ALL, space)],
        foreground: globe.into_iter().chain(a).collect(),
        // (Android takes a colour of its own for this one, and of what is here only where something is.)
        one_colour: vec![line(RING, WHITE, 1.8, true), line(LEGS, WHITE, 6.0, true), line(BAR, WHITE, 6.0, false)],
    }
}
