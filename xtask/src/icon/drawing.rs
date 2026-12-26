//! The drawing itself, and nothing else: whoever wants another icon writes it here.
//!
//! It is 108 wide and 108 high, as Android wants it, with 0 at the upper left. Android moves its layers a little and lays a shape
//! over them that every phone chooses for itself. Of all that one sees the 72 in the middle at most, and a circle of 66 for certain.
//! So what matters stays in that circle, and the background goes on to the edge.
//!
//! An A over the globe: its legs are the meridians 34 degrees to the left and to the right of the middle, from the pole to
//! 22 degrees south, and its bar is the parallel of 14 degrees north, on a globe of 28 that is seen from 24 degrees north.
//! From far away circles on a globe are parts of ellipses, and so they are written here as such.
//!
//! It is flat: each shape has one colour, and the night is a dark shape on the right side of the globe.

use super::{Drawing, Shape};

/// What is not the same in every icon: the bar. Another colour is one more of these, and no other drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// What its picture is called.
    pub name: &'static str,
    bar: u32,
}

/// The green of northern lights.
pub const FOR_EVERYBODY: Look = Look { name: "icon", bar: 0xff4df2a4 };
/// The debug package has an orange bar, so that nobody takes one for the other.
pub const DEBUG: Look = Look { name: "icon-debug", bar: 0xffffb02e };
pub const LOOKS: [Look; 2] = [FOR_EVERYBODY, DEBUG];

const WHITE: u32 = 0xffffffff;

const ALL: &str = "M0,0L108,0L108,108L0,108Z";
/// The edge of the air, and the Earth in it.
const AIR: &str = "M54,24A30,30 0 0 1 54,84A30,30 0 0 1 54,24Z";
const EARTH: &str = "M54,25.8A28.2,28.2 0 0 1 54,82.2A28.2,28.2 0 0 1 54,25.8Z";
/// Where it is night: down along the edge of the Earth, and back up along a wider bow.
const NIGHT: &str = "M54,25.8A28.2,28.2 0 0 1 54,82.2A36,36 0 0 0 54,25.8Z";
/// Natural Earth's land at 1:110 million (public domain), as it is seen from far above 30 degrees north and 14 east, without
/// what is smaller than 3.3, and with no more corners than it takes to stay within 0.84 of the coast.
const LAND: &str = "M60.4,30.1L62.3,28.8L56.4,26.3L63.1,27.3L60.4,26.6L68.5,29.9L74.7,34.9L79.7,42.5L82.2,53.6L80.9,48.8L79.4,47.4L79,56.8L76.5,51.9\
    L74.2,51.3L70,52.7L67.9,51.6L69.8,54.2L71,52.4L72.7,53.8L71.7,57.1L67.6,60.7L61.7,53.5L67.3,61.1L70.6,60L70.3,62.5L65.7,69.2\
    L66.3,72.4L61.7,77.5L56.3,79.5L54.2,76.5L51.7,66.4L49.3,65.2L43.5,65.2L39.7,59.4L40.5,56.1L46.2,50.4L52.9,50.6L52.5,52.1L56.2,53.8\
    L57.1,52.5L62.4,52.6L62.6,49.9L59.3,50.4L58.6,49.1L63.7,47.2L61.6,45.9L62.1,44.7L60.9,46.4L59.5,45.5L59.4,48.3L57.2,48.9L57.7,50.7\
    L53.7,46.4L55.7,49L54.8,50L52.2,47L50.1,47.4L47.7,50.2L45.2,49.7L45.9,46.8L48.6,46.8L48,44.5L52.3,42.7L53.1,40.8L52.9,42.2L54,42.6\
    L56.7,41L57.7,39.7L55.8,39.6L56,37.3L54.5,41.6L51.9,40.4L54.8,35.9L58.7,36.1L57.7,36.9L58.9,37.8L59.1,35.7L62.6,34.4L60.8,32.9\
    L63.7,34.7L61.2,32.7L62.1,32.5Z\
    M44.4,29.9L40.2,30.7L36.3,34.4L41,32.2L37.8,37.7L34.8,37L35.9,37.3L35.2,39.2L33.7,38.2L31.5,39.3L32.2,38.5L28.5,42.6L30.7,38L26.7,47\
    L26.2,51.2L28.9,61L32.7,65.5L32.6,70.6L31.5,70.5L33.3,73.1L36.2,75.9L30.1,68.8L26.6,60.7L25.8,53.7L26.6,47L29.7,39.8L34.4,33.7\
    L31.8,36.8L37.3,31.3L44,27.7L54.4,25.9L45.7,28Z\
    M51.9,30.9L48.4,34.9L42,36.5L47.6,30.5Z\
    M66.2,46.6L68,48.3L67.3,46.2L65.6,43.8L64.9,45.3Z\
    M49.7,40.2L50.1,43.6L47.8,43.8Z\
    M70.1,70.8L68,75L66.8,75.4L67,74.4Z";

const LEGS: &str = "M39.48,72.34A28,14.304 -74.66 0 1 54,28.42A28,14.304 74.66 0 1 68.52,72.34";
const BAR: &str = "M39.6,57.18A27.168,11.05 0 0 0 68.4,57.18";
/// The same as what one sees of `AIR` around `EARTH`, as a line.
const RING: &str = "M54,24.9A29.1,29.1 0 0 1 54,83.1A29.1,29.1 0 0 1 54,24.9Z";

pub fn drawing(look: Look) -> Drawing {
    let a = |leg: u32, bar: u32| [Shape::line(LEGS, leg, 5.6, true), Shape::line(BAR, bar, 5.0, false)];
    // From behind to the front.
    let globe = [(AIR, 0xff6fd0ff), (EARTH, 0xff1558bd), (LAND, 0xff3f86df), (NIGHT, 0x73061a45)];
    let globe = globe.map(|(path, colour)| Shape::area(path, colour));
    Drawing {
        background: vec![Shape::area(ALL, 0xff0a1836)],
        foreground: globe.into_iter().chain(a(WHITE, look.bar)).collect(),
        // (Android takes a colour of its own for this one, and of what is here only where something is.)
        one_colour: [Shape::line(RING, WHITE, 1.8, true)].into_iter().chain(a(WHITE, WHITE)).collect(),
    }
}
