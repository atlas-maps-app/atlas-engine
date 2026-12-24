//! Where a map has the names of countries, and from how far away and how long every name is seen.

use crate::{Edges, Sea};
use atlas_geo::names::{Kind, Name, Names, PICTURE, type_of_sea};
use atlas_geo::strokes::{FARTHEST, LAST_RANK};
use atlas_geo::{Place, WGS84_A, enu_basis, geodetic_to_ecef, surface_normal};
use atlas_math::DVec3;
use std::collections::BTreeSet;

/// A country, or another part of the Earth with a name of its own.
#[derive(Clone, Debug)]
pub struct Country {
    pub text: String,
    /// Where its name may stand.
    pub spots: Vec<Place>,
    /// Where its towns are, which say how far it reaches.
    pub towns: Vec<Place>,
}

#[derive(Clone, Debug)]
pub struct Town {
    pub text: String,
    pub place: Place,
    /// On which level of the maps that are usual on the web it begins to be seen: on level 0 the whole
    /// Earth is 256 pixels wide, on the next one twice as many.
    pub level: f64,
    /// Which one matters more of two that begin to be seen together.
    pub weight: f64,
}

/// How wide a letter of a country's name is on the screen, in pixels, more or less.
const LETTER: f64 = 9.4;
/// And one of a sea's, as a part of the size of its type.
const LETTER_OF_SEA: f64 = 0.5;
/// So many times as wide as its [`size`] is a country, more or less.
const WIDE: f64 = 3.6;
/// The last rank on which a country's name begins to be seen, however small it is.
const SMALLEST: f64 = 22.0;

/// How wide a letter of a town's name is, how far a dot reaches to its sides, how far apart two names have to
/// be beside each other, and how far from one line to another one above it: in pixels, more or less.
const LETTER_OF_TOWN: f64 = 7.6;
const DOT: f64 = 4.0;
const GAP: f64 = 8.0;
const LINE: f64 = 24.0;

/// The name of a country may stand where there is at least so much of the most room that there is.
const LEAST: f64 = 0.5;
/// So many steps from one place that is tried to the next are as long as the most room, and none is farther
/// away than so many times that.
const STEPS: i32 = 8;
const FAR: i32 = 5;
/// To have no room at all is as bad as to hide the name that matters most for so many ranks.
const ROOM: f64 = 4.0;
/// And so is to stand at the end of the country instead of where it has most room.
const WAY: f64 = 8.0;

/// How far a country reaches, metres: half of its towns are farther away from the one that is nearest to
/// all of them. (Not from the middle of its area, which is in the tundra or in a desert for some.) If it
/// has more room than that around its name, or no towns, it is as much as that.
fn size(towns: &[Place], room: f64) -> f64 {
    let at: Vec<DVec3> = towns.iter().map(|town| geodetic_to_ecef(town.geodetic(0.0))).collect();
    let far = |from: &DVec3| at.iter().map(|to| (*to - *from).length()).collect::<Vec<f64>>();
    let nearest = at.iter().map(far).min_by(|one, other| one.iter().sum::<f64>().total_cmp(&other.iter().sum()));
    let mut far = nearest.unwrap_or_default();
    far.sort_by(f64::total_cmp);
    far.get(far.len() / 2).map_or(room, |half| half.max(room))
}

/// On which rank something so many metres wide is as many pixels wide.
fn rank(metres: f64, pixels: f64) -> f64 {
    4.0 * (FARTHEST * pixels / metres).log2()
}

/// A name with a place: that of a town, of a sea, or of a larger country.
struct Other {
    /// Metres from the middle of the Earth.
    at: DVec3,
    /// From which rank on and until which one it is seen.
    ranks: [f64; 2],
    /// How far it reaches to the west and to the east of its place, in pixels.
    reach: [f64; 2],
}

/// A place where the name of a country could be.
struct Spot {
    place: Place,
    /// Metres to the nearest coast or border.
    room: f64,
    at: DVec3,
    east: DVec3,
    north: DVec3,
}

impl Spot {
    fn new(place: Place, edges: &[&Edges]) -> Self {
        let geodetic = place.geodetic(0.0);
        let (east, north, _) = enu_basis(geodetic.lat, geodetic.lon);
        let room = edges.iter().map(|edges| edges.room(place)).fold(f64::INFINITY, f64::min);
        Self { place, room, at: geodetic_to_ecef(geodetic), east, north }
    }

    /// For how many ranks a name is hidden by that of a country that stands here, or hides it, whichever
    /// matters less, if one looks straight down with the north above.
    fn hides(&self, ranks: [f64; 2], reach: f64, other: &Other) -> f64 {
        let way = other.at - self.at;
        let (east, north) = (way.dot(self.east), way.dot(self.north));
        // They are beside or above each other as soon as a pixel shows so many metres or less.
        let beside = east.abs() / (reach + GAP + other.reach[usize::from(east < 0.0)]);
        let apart = rank(beside.max(north.abs() / LINE), 1.0);
        (apart.min(ranks[1]).min(other.ranks[1]) - ranks[0].max(other.ranks[0])).max(0.0)
    }
}

/// Places around one, in rows and columns, as far as one comes without crossing a coast or a border and with
/// room enough everywhere. The one itself is the first.
fn around(start: Spot, edges: &[&Edges]) -> Vec<Spot> {
    let geodetic = start.place.geodetic(0.0);
    let up = surface_normal(geodetic.lat, geodetic.lon);
    let (east, north, most) = (start.east, start.north, start.room);
    let mut seen = BTreeSet::from([(0, 0)]);
    let mut next = vec![(0, 0)];
    let mut all = vec![start];
    while let Some((x, y)) = next.pop() {
        for (x, y) in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
            if i32::abs(x).max(i32::abs(y)) > FAR * STEPS || !seen.insert((x, y)) {
                continue;
            }
            let way = (east * f64::from(x) + north * f64::from(y)) * (most / f64::from(STEPS) / WGS84_A);
            let far = way.length();
            let at = up * far.cos() + way * (far.sin() / far);
            let [lat, lon] = [at.z.clamp(-1.0, 1.0).asin(), at.y.atan2(at.x)].map(f64::to_degrees);
            // (Where it is less than half of the way to a border to the next place, that is on the same side.)
            const { assert!(LEAST > 1.0 / STEPS as f64) };
            if let Some(spot) = Place::from_degrees(lat, lon).map(|place| Spot::new(place, edges)).filter(|spot| spot.room >= LEAST * most)
            {
                all.push(spot);
                next.push((x, y));
            }
        }
    }
    all
}

/// Where the name of a country or of a sea stands. There should be room for it, few others should be hidden
/// there, and those that matter for as few ranks as can be, and it should not be far from where there is most
/// room.
///
/// It reaches so many pixels to both sides and is seen on these ranks, the country is so large, and `others` are
/// all names that it could meet.
fn best(start: Spot, reach: f64, ranks: [f64; 2], size: f64, edges: &[&Edges], others: &[Other]) -> Place {
    let (middle, most) = (start.at, start.room);
    let spots = around(start, edges);
    let far = spots.iter().map(|spot| (spot.at - middle).length()).fold(0.0, f64::max);
    // Of two names the one that matters less is hidden: the one that is seen later.
    let later = |other: &Other| ranks[0].max(other.ranks[0]);
    // (Those that it cannot meet anywhere are not asked at every place.)
    let meets = |other: &&Other| {
        let pixels = reach + GAP + other.reach[0].max(other.reach[1]) + LINE;
        (other.at - middle).length() < far + pixels * FARTHEST * (-0.25 * later(other)).exp2()
    };
    let others: Vec<&Other> = others.iter().filter(meets).collect();
    let met = |spot: &Spot| others.iter().map(|other| (spot.hides(ranks, reach, other), later(other))).filter(|one| one.0 > 0.0).collect();
    let hidden: Vec<Vec<(f64, f64)>> = spots.iter().map(met).collect();
    let first = hidden.iter().flatten().map(|one| one.1).fold(f64::INFINITY, f64::min);
    let cost = |i: &usize| {
        let spot = &spots[*i];
        // One that is seen a level later than the first of them counts half.
        let hides: f64 = hidden[*i].iter().map(|(ranks, later)| ranks * (0.25 * (first - later)).exp2()).sum();
        let way = (spot.at - middle).length() / (0.5 * WIDE * size);
        hides + ROOM * (1.0 - spot.room / most).max(0.0) + WAY * way
    };
    let least = (0..spots.len()).min_by(|one, other| cost(one).total_cmp(&cost(other))).unwrap_or(0);
    spots[least].place
}

/// Names of countries and towns in the order in which they matter: from how far away they are seen, and
/// what is seen from as far away by its size.
///
/// The name of a country stands about where there is most room for it, where it is farthest to a coast or a
/// border, but not on the names of its towns if it need not ([`best`]). It is seen as soon as it is not longer
/// than the country is wide, more or less, and until the country fills the picture.
pub fn names(countries: &[Country], towns: &[Town], edges: &Edges) -> Result<Names, String> {
    names_with_seas(countries, &[], towns, edges)
}

/// The same with names of seas between those of countries and towns: each as soon as somebody says, if it is
/// not longer by then than the sea is wide, and until that fills the picture, or longer if somebody says so.
/// (An ocean is never as wide in a picture as it is: the globe is round.) They choose their places when all
/// countries have theirs, for a sea has room beside them, mostly, and a small country has none beside it.
pub fn names_with_seas(countries: &[Country], seas: &[Sea], towns: &[Town], edges: &Edges) -> Result<Names, String> {
    /// With what is behind the rank in the order: how large it is.
    struct Placed<'a>(Name<'a>, f64);
    let mut all = Vec::new();
    let long = |text: &str| text.chars().count() as f64;
    let town = |town: &Town| Other {
        at: geodetic_to_ecef(town.place.geodetic(0.0)),
        ranks: [(4.0 * town.level).round(), f64::INFINITY],
        reach: [DOT, DOT + LETTER_OF_TOWN * long(&town.text)],
    };
    let mut others: Vec<Other> = towns.iter().map(town).collect();
    // On these ranks something of this size has room for its name, and as much as there is in a picture.
    let fits = |text: &str, size: f64| rank(WIDE * size, long(text) * LETTER).ceil();
    let fills = |size: f64| rank(WIDE * size, PICTURE).round().min(254.0);
    // The larger ones choose first.
    let mut sized = Vec::new();
    for country @ Country { text, spots, towns } in countries {
        let most = spots.iter().map(|spot| Spot::new(*spot, &[edges])).max_by(|one, other| one.room.total_cmp(&other.room));
        let most = most.ok_or_else(|| format!("{text}: a country without a place for its name"))?;
        sized.push((size(towns, most.room), most, country));
    }
    sized.sort_by(|one, other| other.0.total_cmp(&one.0));
    for (size, most, Country { text, .. }) in sized {
        let rank = fits(text, size).clamp(0.0, SMALLEST) as u8;
        // (Later than that, for no name is so long.)
        let fills = fills(size) as u8;
        let (reach, ranks) = (0.5 * LETTER * long(text), [rank, fills].map(f64::from));
        let place = best(most, reach, ranks, size, &[edges], &others);
        others.push(Other { at: geodetic_to_ecef(place.geodetic(0.0)), ranks, reach: [reach; 2] });
        all.push(Placed(Name { kind: Kind::Country, rank, fills, place, text }, size));
    }
    let mut seas: Vec<&Sea> = seas.iter().collect();
    seas.sort_by(|one, other| other.size.total_cmp(&one.size));
    for Sea { text, place, size, levels, outline } in seas {
        let [said, until] = levels.map(|level| (4.0 * level).round());
        // (From rank to rank the type gets smaller, and the sea larger.)
        let wide = |seen: u8| LETTER_OF_SEA * type_of_sea(seen) * long(text);
        let fits = |seen: &u8| [said, rank(WIDE * size, wide(*seen))].iter().all(|least| f64::from(*seen) >= *least);
        let sound = [said, until].iter().all(|rank| (0.0..f64::from(u8::MAX)).contains(rank));
        let Some(seen) = (0..=LAST_RANK).find(fits).filter(|_| sound) else {
            return Err(format!("{text}: a sea {size} m large that is seen from level {} until {}", levels[0], levels[1]));
        };
        let reach = 0.5 * wide(seen);
        let ranks = [f64::from(seen), fills(*size).max(until).max(f64::from(seen) + 1.0)];
        let place = outline.as_ref().map_or(*place, |outline| {
            let edges = [edges, outline];
            best(Spot::new(*place, &edges), reach, ranks, *size, &edges, &others)
        });
        others.push(Other { at: geodetic_to_ecef(place.geodetic(0.0)), ranks, reach: [reach; 2] });
        let [rank, fills] = ranks.map(|rank| rank as u8);
        all.push(Placed(Name { kind: Kind::Sea, rank, fills, place, text }, *size));
    }
    for Town { text, place, level, weight } in towns {
        let rank = (4.0 * level).round();
        if !(0.0..=255.0).contains(&rank) {
            return Err(format!("{text}: a town that is seen from level {level} on"));
        }
        all.push(Placed(Name { kind: Kind::Town, rank: rank as u8, fills: u8::MAX, place: *place, text }, *weight));
    }
    // (The last two only for the same file every time.)
    all.sort_by(|Placed(one, large), Placed(other, larger)| {
        let first = one.rank.cmp(&other.rank).then((one.kind as u8).cmp(&(other.kind as u8)));
        first.then(larger.total_cmp(large)).then(one.text.cmp(other.text)).then(one.place.cmp(&other.place))
    });
    let mut names = Names::with_room(all.len(), all.iter().map(|Placed(name, _)| name.text.len()).sum());
    for Placed(name, _) in all {
        names.push(name).map_err(|why| format!("{}: {why}", name.text))?;
    }
    Ok(names)
}
