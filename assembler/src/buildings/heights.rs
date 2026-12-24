//! How high a building is, after what its tags say.
//!
//! What the numbers mean is said in OpenStreetMap's wiki
//! (<https://wiki.openstreetmap.org/wiki/Simple_3D_Buildings>). What to do when they are missing
//! or contradict each other follows streets.gl's `helpers/getBuildingParamsFromOSMTags.ts`,
//! `helpers/tagHelpers.ts`, `helpers/isUnderground.ts` and `OSMAreaQualifierFactory.ts`
//! (<https://github.com/StrandedKitty/streets-gl>, MIT License, Copyright (c) 2020-2023
//! StrandedKitty: `docs/port/streets-gl-LICENSE.txt`), with these differences:
//!
//! * A level is 3.5 m high and not 4. `docs/parts/buildings.md` has the numbers.
//! * If both the height and the levels are known, a level is as high as they say.
//! * Whoever says that something ends below the place where it begins has counted from there.
//! * What is no number, or cannot be meant, is as if it had not been said. But what is said of
//!   several parts at once (`3;4`), roughly (`~10`) or from one to the other (`10-12`) is a number.
//! * If nobody says how high a roof is, that follows from its shape and from how wide it is, and
//!   not from a level that is all of a low building.
//! * If nobody says how high a building is, that follows from what it is.

use super::Not;
use super::roofs::{Kind, Wish};

/// How high a level is if nobody says it, in metres.
const LEVEL: f64 = 3.5;
/// Nothing on Earth is higher (the tower in Jeddah is to be 1,008 m high), or has more levels.
const HIGHEST: f64 = 1_020.0;
const LEVELS: f64 = 200.0;
/// A roof on posts is so thick if it is flat.
const SLAB: f64 = 0.3;
/// If less than this is left of a building above the place where a part of it begins, the part ends
/// higher up.
const LEAST: f64 = 1.0;
/// No more than this of a height is roof if nobody says how high that is.
const ROOF: f64 = 0.4;
/// How many levels a building has that does not say it, by what it is, and all that are not named
/// here: as many as those often have that do say it, or as their heights make.
/// `docs/parts/buildings.md` has the numbers.
const USUAL: [(f64, &[&str]); 3] = [
    (
        1.0,
        &[
            "allotment_house",
            "bungalow",
            "cabin",
            "carport",
            "garage",
            "garages",
            "greenhouse",
            "hut",
            "kiosk",
            "outbuilding",
            "roof",
            "service",
            "shed",
            "static_caravan",
        ],
    ),
    // (Most churches say that they have one level. But that one is not as low as others.)
    (3.0, &["cathedral", "church", "hospital", "hotel", "mosque", "office", "synagogue", "temple", "university"]),
    (4.0, &["apartments", "dormitory"]),
];
const OTHERS: f64 = 1.6;

/// What is not there yet, or not any more. (Ruins are there.)
const GONE: [&str; 5] = ["construction", "proposed", "demolished", "collapsed", "razed"];

/// How the text of a tag becomes a number.
type Read = fn(&str) -> Option<f64>;

/// What the tags of a building, or of a part of one, say about its height. All of them count from
/// the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Said {
    /// It says that it is a building. It may be a part of another one as well.
    pub building: bool,
    pub part: bool,
    pub height: Option<f64>,
    pub min_height: Option<f64>,
    pub roof_height: Option<f64>,
    /// Those of the roof are not among them.
    pub levels: Option<f64>,
    pub min_level: Option<f64>,
    pub roof_levels: Option<f64>,
    pub roof: Option<Wish>,
    /// How high a level is in the building that it is a part of, if that one says so.
    pub level: Option<f64>,
    /// It is a part that does not say how high it is: that is what its building says, if it does.
    pub inherited: bool,
    /// How many levels it has if nobody says how high it is, by what it is.
    pub usual: Option<f64>,
    /// There are no walls below its roof.
    pub open: bool,
    /// It lies in the ground.
    pub under: bool,
    /// It is not there yet, or not any more.
    pub gone: bool,
    /// So many numbers were none.
    pub nonsense: u32,
}

/// Where something begins and ends, in metres above the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heights {
    pub bottom: f64,
    /// Where its walls end and its roof begins. A flat one has nothing below the top.
    pub eaves: f64,
    pub top: f64,
    /// Whether each of its pieces has a roof as high as that piece is wide, but none that ends
    /// higher than this. (Nobody says how high it is, but for its angle perhaps.)
    pub is_own: bool,
}

impl Said {
    /// `None` if it is neither a building nor a part of one. `tag` is asked for the value of a tag.
    pub fn of<'a>(tag: impl Fn(&str) -> Option<&'a str>) -> Option<Self> {
        let said = ["building", "building:part"].map(|key| tag(key).filter(|what| *what != "no"));
        // (If only one of the two is there, that one counts.)
        let there = said.map(|what| what.filter(|what| !GONE.contains(what)));
        let gone = there == [None; 2];
        let [building, part] = if gone { said } else { there };
        // Whatever is both has the walls of a part.
        let open = ["roof", "carport"].contains(&part.or(building)?);
        let under = under(&tag) || building.is_none() && is_below(&tag);
        let mut nonsense = 0;
        let mut number = |keys: &[&str], read: Read, one: fn(f64, f64) -> f64, is_meant: fn(f64) -> bool| {
            // (What cannot be read does not hide what can.)
            let number = keys.iter().filter_map(|key| tag(key)).find_map(|text| {
                let number = loosely(text, read, one).filter(|n| is_meant(*n));
                nonsense += u32::from(number.is_none());
                number
            });
            // What begins below the ground is seen from there on.
            number.map(|n| n.max(0.0))
        };
        // A height of 0 says nothing about something that is there. No levels do: all of them are
        // in the roof, or in the ground.
        let height = number(&["height", "est_height"], metres, f64::max, |n| n > 0.0 && n <= HIGHEST);
        // (Of several parts the lowest one says where all of them begin.)
        let min_height = number(&["min_height"], metres, f64::min, |n| n <= HIGHEST);
        let roof_height = number(&["roof:height"], metres, f64::max, |n| n <= HIGHEST);
        let levels = number(&["building:levels"], count, f64::max, |n| n <= LEVELS);
        let min_level = number(&["building:min_level"], count, f64::min, |n| n <= LEVELS);
        let roof_levels = number(&["roof:levels"], count, f64::max, |n| n <= LEVELS);
        let (roof, of_roof) = Wish::of(&tag);
        let usual = |what: &str| USUAL.iter().find(|(_, all)| all.contains(&what)).map(|(levels, _)| *levels);
        Some(Self {
            building: building.is_some(),
            part: part.is_some(),
            height,
            min_height,
            roof_height,
            levels,
            min_level,
            roof_levels,
            roof,
            level: None,
            inherited: false,
            usual: [part, building].into_iter().flatten().find_map(usual),
            open,
            under,
            gone,
            nonsense: nonsense + of_roof,
        })
    }

    /// How high one of its levels is, if that is known.
    fn level(&self) -> Option<f64> {
        let (height, levels) = self.height.zip(self.levels.filter(|levels| *levels > 0.0))?;
        Some(match self.roof_height.filter(|roof| *roof < height) {
            Some(roof) => (height - roof) / levels,
            None => height / (levels + self.roof_levels.unwrap_or(0.0)),
        })
    }

    /// Whether nobody has said how high it is.
    pub fn is_silent(&self) -> bool {
        self.height.is_none() && self.levels.is_none()
    }

    /// Whether it says itself how high it is.
    pub fn says_height(&self) -> bool {
        !self.is_silent() && !self.inherited
    }

    /// What is said about one thing in two places: here, and where nothing is said here, there. How
    /// high it is, where it begins and what roof it has are three things.
    pub fn or(mut self, other: &Self) -> Self {
        // (What begins higher up has no posts.)
        self.open |= other.open && self.min_height.is_none() && self.min_level.is_none();
        if self.is_silent() {
            (self.height, self.levels) = (other.height, other.levels);
        }
        if self.min_height.is_none() && self.min_level.is_none() {
            (self.min_height, self.min_level) = (other.min_height, other.min_level);
        }
        if self.roof_height.is_none() && self.roof_levels.is_none() && self.roof.is_none() {
            (self.roof_height, self.roof_levels, self.roof) = (other.roof_height, other.roof_levels, other.roof);
        }
        self.usual = self.usual.or(other.usual);
        self.under |= other.under;
        self
    }

    /// The same, but nobody says how high it is, nor its roof.
    pub fn unsaid(self) -> Self {
        Self { height: None, levels: None, roof_height: None, roof_levels: None, ..self }
    }

    /// What a part says, together with what its building says where the part says nothing. A part
    /// that says how high it is has a roof of its own, if it has any.
    pub fn within(mut self, building: &Self) -> Self {
        self.level = building.level();
        if !self.is_silent() {
            return self;
        }
        self.inherited = true;
        self.or(building)
    }

    /// `usual`: how high the highest roof on one of its pieces is if nobody says it, but for a flat
    /// one. An error if it does not go up from where it begins.
    pub fn heights(&self, usual: f64) -> Result<Heights, Not> {
        let level = self.level().or(self.level).unwrap_or(LEVEL);
        let Wish { kind, angle, .. } = self.roof.unwrap_or_default();
        let is_flat = kind == Kind::Flat;
        // (No levels in a roof does not mean that it has no height.)
        let levels = self.roof_levels.filter(|levels| *levels > 0.0 && angle.is_none());
        let said = self.roof_height.or(levels.map(|levels| levels * level));
        let roof = said.unwrap_or(if is_flat { 0.0 } else { usual });
        let bottom = self.min_height.unwrap_or(self.min_level.unwrap_or(0.0) * level);
        // A part that does not say where it ends ends with its building. But if not even a metre is left
        // of it then, it is a level high.
        let ends_there = |end: f64| !self.inherited || bottom == 0.0 || end >= bottom + LEAST;
        // What is only a guess leaves most of the height to the walls.
        let is_guess = said.is_none() && angle.is_none();
        let (walls, top) = if let Some(height) = self.height.filter(|height| ends_there(*height)) {
            // Whoever says that it ends below the place where it begins has counted from there.
            let top = if height < bottom { bottom + height } else { height };
            // (Domes and onions can be all there is.)
            let most = if is_guess && ![Kind::Dome, Kind::Onion].contains(&kind) { ROOF } else { 1.0 };
            (top - roof.min(most * (top - bottom)), top)
        } else {
            let walls = self.levels.or(self.usual).unwrap_or(OTHERS) * level;
            let end = walls + said.unwrap_or(0.0);
            let is_from_there = if self.inherited {
                !ends_there(end)
            } else if self.levels.is_some() {
                // (As many levels as there are below it have been counted from there as well. But the
                // roof of a petrol station has none, and says where it is.)
                end < bottom || end == bottom && roof == 0.0 && !self.open
            } else {
                // Nobody says how high it is. What begins higher up has a level at least.
                walls < bottom + level
            };
            // (Whoever says of a roof on posts no more than where it is has said nothing of walls.)
            let high = if self.open && !self.says_height() {
                0.0
            } else if self.inherited {
                level
            } else {
                walls
            };
            let walls = if is_from_there { bottom + high } else { walls };
            // (Without any walls the roof is all there is.)
            let most = if is_guess && walls > bottom { ROOF / (1.0 - ROOF) * (walls - bottom) } else { f64::INFINITY };
            (walls.max(bottom), walls + roof.min(most))
        };
        let eaves = if is_flat { top } else { walls };
        let under = if is_flat { top - roof.max(SLAB) } else { eaves };
        let bottom = match self.open {
            // (A roof on posts that is no more than a sheet is a slab.)
            true if self.min_height.is_none() || bottom == top => bottom.min(top - SLAB).max(under).max(0.0),
            _ => bottom,
        };
        match bottom < top {
            true => Ok(Heights { bottom, eaves, top, is_own: said.is_none() && !is_flat }),
            false => Err(if top > 0.0 { Not::Sheet } else { Not::Under }),
        }
    }
}

/// Whether the `layer` of a part is below that of the ground. The wiki asks for one on parts that
/// are in the ground. (On a whole building it does not say so: it orders what crosses.)
fn is_below<'a>(tag: &impl Fn(&str) -> Option<&'a str>) -> bool {
    tag("layer").and_then(count).is_some_and(|layer| layer < 0.0)
}

/// Whether it lies in the ground.
fn under<'a>(tag: &impl Fn(&str) -> Option<&'a str>) -> bool {
    // (`-2--1` is from one to the other.)
    let highest = |levels: &str| count(levels).or_else(|| range(levels).filter(|(_, unit)| unit.is_empty()).map(|([_, high], _)| high));
    let below = |levels: &str| highest(levels).is_some_and(|level| level < 0.0);
    tag("location") == Some("underground")
        || tag("parking") == Some("underground")
        || tag("underground") == Some("yes")
        || tag("tunnel").is_some_and(|tunnel| tunnel != "no")
        || tag("level").is_some_and(|levels| levels.split(';').all(below))
}

/// A number at the beginning of a text, and what comes after it.
fn number(text: &str) -> Option<(f64, &str)> {
    let digits = text.trim_start_matches(['-', '+']);
    let sign = &text[..text.len() - digits.len()];
    let end = digits.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').unwrap_or(digits.len());
    let (digits, rest) = digits.split_at(end);
    // (Not by all of what Rust takes for a number: that has "1e9", "inf" and "nan".)
    let number: f64 = digits.replace(',', ".").parse().ok()?;
    let sign = match sign {
        "" | "+" => 1.0,
        "-" => -1.0,
        _ => return None,
    };
    Some((sign * number, rest.trim_start()))
}

/// From one number to another one that is not lower, and the unit that follows them.
fn range(text: &str) -> Option<([f64; 2], &str)> {
    let (low, rest) = number(text.trim())?;
    let (high, unit) = number(rest.strip_prefix('-')?.trim_start())?;
    (low <= high).then_some(([low, high], unit))
}

/// A number that was written for people. `~10` is 10, and `10-12 m` is 10 m at least. `3;4` is said
/// of a building with parts of 3 and of 4: it is `one` of the two.
fn loosely(text: &str, read: Read, one: fn(f64, f64) -> f64) -> Option<f64> {
    let some = |text: &str| {
        let text = text.trim();
        let low = || range(text).and_then(|([low, _], unit)| read(&format!("{low}{unit}")));
        read(text.strip_prefix('~').unwrap_or(text)).or_else(low)
    };
    text.split(';').map(some).reduce(|a, b| Some(one(a?, b?)))?
}

/// A number and nothing else.
pub fn count(text: &str) -> Option<f64> {
    number(text.trim()).filter(|(_, rest)| rest.is_empty()).map(|(n, _)| n)
}

/// A length in metres. Without a unit it is one.
/// (<https://wiki.openstreetmap.org/wiki/Map_features/Units>)
fn metres(text: &str) -> Option<f64> {
    let (n, unit) = number(text.trim())?;
    let inches = |text: &str| {
        let (inches, unit) = number(text)?;
        ["\"", "''", "in"].contains(&unit).then_some(inches * 0.0254)
    };
    Some(match unit.to_ascii_lowercase().as_str() {
        "" | "m" | "metre" | "metres" | "meter" | "meters" => n,
        "cm" => n * 0.01,
        "mm" => n * 0.001,
        "km" => n * 1000.0,
        "'" | "ft" | "ft." | "feet" | "foot" => n * 0.3048,
        "\"" | "''" | "in" => n * 0.0254,
        unit => n * 0.3048 + inches(unit.strip_prefix('\'').or_else(|| unit.strip_prefix("ft"))?.trim_start())?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(tags: &[(&str, &str)]) -> Option<Said> {
        Said::of(|key| tags.iter().find(|tag| tag.0 == key).map(|tag| tag.1))
    }

    #[test]
    fn lengths_are_read_as_they_are_written() {
        let near = |text: &str, metres: f64| {
            let read = super::metres(text).unwrap_or_else(|| panic!("{text} is a length"));
            assert!((read - metres).abs() < 1e-12, "{text}: {read}");
        };
        for text in ["12", "12.0", " 12 ", "+12", "12m", "12 m", "12 M", "12,0 metres", "1200 cm", "1200cm", "12000 mm", "0.012 km"] {
            near(text, 12.0);
        }
        // An inch is 25.4 mm, a foot has 12.
        for text in ["7'4\"", "7' 4\"", "7'4''", "7 ' 4 \"", "7ft 4in", "7 ft 4 in", "88\"", "88 in", "7.333333333333333 ft"] {
            near(text, 2.2352);
        }
        for text in ["40'", "40 ft", "40ft", "40 feet"] {
            near(text, 12.192);
        }
        near(".5", 0.5);
        near("-3", -3.0);
        for text in [
            "",
            " ",
            "m",
            "high",
            "12 stories",
            "3-4",
            "3;4",
            "1e3",
            "inf",
            "nan",
            "1.2.3",
            "1.200,5",
            "--3",
            "7'4",
            "7 4\"",
            "ft 7",
            "~12",
            "12 €",
        ] {
            assert_eq!(super::metres(text), None, "{text}");
        }
        for text in ["3", " 3", "3.0", "3,0"] {
            assert_eq!(count(text), Some(3.0));
        }
        for text in ["RDC", "3 m", "2-3", "1;2", "3+1", "3+", ""] {
            assert_eq!(count(text), None, "{text}");
        }
    }

    #[test]
    fn what_is_said_loosely_is_a_number_as_well() {
        // Of several parts at once it is the highest, or the lowest where that is asked for.
        for (text, high, low) in [
            ("12", 12.0, 12.0),
            ("3;4", 4.0, 3.0),
            ("10; 12 m;11", 12.0, 10.0),
            ("~10", 10.0, 10.0),
            ("~ 10 m", 10.0, 10.0),
            ("10-12", 10.0, 10.0),
            ("06-10 m", 6.0, 6.0),
            ("600 - 1000 cm", 6.0, 6.0),
            ("~3;8-9", 8.0, 3.0),
        ] {
            assert_eq!([f64::max, f64::min].map(|one| loosely(text, metres, one)), [Some(high), Some(low)], "{text}");
        }
        // Nothing else is. (It is not known what is meant by it, or it is not of a building.)
        for text in [
            "",
            ";",
            "3;",
            "3;high",
            "~",
            "~~3",
            "-~3",
            "3-",
            "-3-",
            "12-10",
            "3-4-5",
            "3+1",
            "3/4",
            "3..4",
            "3 4",
            "about 10",
            "10 m - 12 m",
        ] {
            assert_eq!([f64::max, f64::min].map(|one| loosely(text, metres, one)), [None; 2], "{text}");
        }
        // Levels have no unit.
        assert_eq!(["2-3", "2-3 m", "~2"].map(|text| loosely(text, count, f64::max)), [Some(2.0), None, Some(2.0)]);
        assert_eq!(loosely("-2--1", count, f64::max), Some(-2.0));
    }

    #[test]
    fn what_is_a_building() {
        let yes = |tags: &[(&str, &str)]| said(tags).is_some_and(|said| !said.gone);
        assert!(yes(&[("building", "yes")]) && yes(&[("building", "church"), ("name", "St. Mary")]) && yes(&[("building", "roof")]));
        assert!(said(&[]).is_none() && said(&[("building", "no")]).is_none() && said(&[("height", "12")]).is_none());
        // What is not there yet, or not any more, says that it is one, and is counted. (A building
        // site was none at first, and nobody heard of it.) What is left of ruins is there.
        assert!(yes(&[("building", "ruins")]));
        for what in ["construction", "proposed", "demolished", "collapsed", "razed"] {
            for key in ["building", "building:part"] {
                assert!(said(&[(key, what)]).unwrap().gone, "{key}={what}");
            }
            // The part of a house where somebody is building is there.
            let part = said(&[("building", what), ("building:part", "yes")]).unwrap();
            assert_eq!((part.gone, part.building, part.part), (false, false, true), "{what}");
        }
        let under = |key, value| said(&[("building", "yes"), (key, value)]).unwrap().under;
        for (key, value) in [
            ("location", "underground"),
            ("parking", "underground"),
            ("tunnel", "yes"),
            ("underground", "yes"),
            ("level", "-1"),
            ("level", "-2;-1"),
            ("level", "-2--1"),
            ("level", "-5;-3 - -2"),
        ] {
            assert!(under(key, value), "{key}={value}");
        }
        for (key, value) in [
            ("location", "surface"),
            ("parking", "multi-storey"),
            ("tunnel", "no"),
            ("level", "0"),
            ("level", "-1;0"),
            ("level", "-1-0"),
            ("level", "-2--1 m"),
            ("layer", "-1"),
        ] {
            assert!(!under(key, value), "{key}={value}");
        }
        // The wiki asks for a layer on parts that are in the ground. On a whole building it says
        // what crosses what, and one that is both is a whole one.
        let part = |tags: &[(&str, &str)]| said(&[&[("building:part", "yes")], tags].concat()).unwrap().under;
        assert!(part(&[("layer", "-1")]) && part(&[("layer", "-2.5")]));
        assert!(!part(&[]) && !part(&[("layer", "0")]) && !part(&[("layer", "1")]) && !part(&[("layer", "ground")]));
        assert!(!part(&[("layer", "-1"), ("building", "yes")]));
    }

    #[test]
    fn heights_follow_from_what_is_said() {
        let from = |tags: &[(&str, &str)]| {
            let said = said(&[&[("building", "yes")], tags].concat()).unwrap();
            (said.heights(0.0).map(|h| [h.bottom, h.top].map(|at| (at * 1e9).round() / 1e9)), said.nonsense)
        };
        let (height, levels, roof_height, roof_levels) = ("height", "building:levels", "roof:height", "roof:levels");
        let (min_height, min_level) = ("min_height", "building:min_level");
        for (tags, bottom, top) in [
            // (Until somebody measured what that costs, whoever said nothing had one level.)
            (&[][..], 0.0, 5.6),
            (&[(height, "12")], 0.0, 12.0),
            (&[("est_height", "12")], 0.0, 12.0),
            (&[("est_height", "12"), (height, "9")], 0.0, 9.0),
            (&[(levels, "4")], 0.0, 14.0),
            (&[(levels, "2.5")], 0.0, 8.75),
            // Those of the roof come on top of the others. The height has everything in it.
            (&[(levels, "4"), (roof_levels, "1")], 0.0, 17.5),
            (&[(levels, "4"), (roof_height, "2")], 0.0, 16.0),
            (&[(height, "12"), (roof_height, "2")], 0.0, 12.0),
            (&[(levels, "0"), (roof_levels, "2")], 0.0, 7.0),
            (&[(roof_height, "2")], 0.0, 7.6),
            // Nothing but the height counts if it is there.
            (&[(height, "12"), (levels, "9")], 0.0, 12.0),
            // What begins above the ground.
            (&[(height, "12"), (min_height, "9")], 9.0, 12.0),
            (&[(levels, "4"), (min_level, "3")], 10.5, 14.0),
            // A level is as high as the two say together: 5 m, then 4, then 10.
            (&[(height, "20"), (levels, "4"), (min_level, "1")], 5.0, 20.0),
            (&[(height, "20"), (levels, "4"), (roof_height, "4"), (min_level, "1")], 4.0, 20.0),
            (&[(height, "60"), (levels, "4"), (roof_levels, "2"), (min_level, "1")], 10.0, 60.0),
            (&[(height, "20"), (min_level, "1"), (min_height, "3")], 3.0, 20.0),
            // Nobody says how high it is, but it is higher up than others end. What is as high as
            // they are, or higher, but not by a level, is not as thin as that.
            (&[(min_level, "2")], 7.0, 12.6),
            (&[(min_height, "9")], 9.0, 14.6),
            (&[(min_height, "3")], 3.0, 8.6),
            (&[(min_height, "2")], 2.0, 5.6),
            // Counted from where it begins, not from the ground.
            (&[(height, "3"), (min_height, "9")], 9.0, 12.0),
            (&[(levels, "1"), (min_level, "3")], 10.5, 14.0),
            (&[(levels, "3"), (min_level, "3")], 10.5, 21.0),
            (&[(levels, "1"), (min_height, "9")], 9.0, 12.5),
            // Below the ground nobody sees it.
            (&[(height, "12"), (min_height, "-3")], 0.0, 12.0),
            // Roughly, or of several parts at once.
            (&[(height, "~10")], 0.0, 10.0),
            (&[(height, "10-12")], 0.0, 10.0),
            (&[(height, "10;12")], 0.0, 12.0),
            (&[(levels, "3;4")], 0.0, 14.0),
            (&[(levels, "3-4")], 0.0, 10.5),
            (&[(levels, "4"), (roof_levels, "1;2")], 0.0, 21.0),
            (&[(height, "12"), (min_height, "9;3")], 3.0, 12.0),
            (&[(levels, "4"), (min_level, "1;2")], 3.5, 14.0),
            // The highest there are: the Burj Khalifa, and one that is being built.
            (&[(height, "828"), (levels, "163")], 0.0, 828.0),
            (&[(levels, "163")], 0.0, 570.5),
            (&[(height, "1008")], 0.0, 1008.0),
        ] {
            assert_eq!(from(tags), (Ok([bottom, top]), 0), "{tags:?}");
        }
        assert_eq!(from(&[(levels, "0")]), (Err(Not::Under), 0), "all of it is in the ground");
        assert_eq!(from(&[(levels, "0"), (height, "5")]), (Ok([0.0, 5.0]), 0));
        // It ends where it begins. (That was taken for counted from there, and stood up to 18 m.)
        assert_eq!(from(&[(height, "9"), (min_height, "9")]), (Err(Not::Sheet), 0));
        // As if it had not been said.
        for (key, value) in [
            (height, "high"),
            (height, "0"),
            (height, "-3"),
            (height, "5000"),
            (levels, "RDC"),
            (levels, "1000"),
            (min_level, "?"),
            (roof_height, "x"),
            (roof_levels, "y"),
            (min_height, "z"),
            (levels, "5+1"),
            (height, "3;"),
            (height, "10;5000"),
        ] {
            assert_eq!(from(&[(key, value)]), (Ok([0.0, 5.6]), 1), "{key}={value}");
        }
        assert_eq!(from(&[(height, "tall"), (levels, "2")]), (Ok([0.0, 7.0]), 1));
        // It does not hide what somebody else has estimated.
        assert_eq!(from(&[(height, "tall"), ("est_height", "12")]), (Ok([0.0, 12.0]), 1));
        // What is a part, and what is both, has the walls of the part.
        let part = |tags: &[(&str, &str)]| said(tags).map(|said| (said.building, said.part, said.open));
        assert_eq!(part(&[("building:part", "yes")]), Some((false, true, false)));
        assert_eq!(part(&[("building:part", "roof")]), Some((false, true, true)));
        assert_eq!(part(&[("building:part", "yes"), ("building", "roof")]), Some((true, true, false)));
        assert_eq!(part(&[("building:part", "no"), ("building", "roof")]), Some((true, false, true)));
        assert_eq!(part(&[("building:part", "no")]), None);
        // A roof without walls. It is not open where it is said to begin.
        let open = |what: &str, tags: &[(&str, &str)]| {
            said(&[&[("building", what)], tags].concat()).unwrap().heights(0.0).map(|h| [h.bottom, h.top])
        };
        for what in ["roof", "carport"] {
            assert_eq!(open(what, &[(height, "5")]), Ok([4.7, 5.0]));
            assert_eq!(open(what, &[(height, "5"), (roof_height, "2")]), Ok([3.0, 5.0]));
            assert_eq!(open(what, &[(height, "5"), (min_height, "4")]), Ok([4.0, 5.0]));
            assert_eq!(open(what, &[]), Ok([3.2, 3.5]));
            // It says where it is, but not how thick.
            assert_eq!(open(what, &[(min_height, "4")]), Ok([3.7, 4.0]));
            // One that ends where it begins is as thick as any.
            assert_eq!(open(what, &[(height, "5"), (min_height, "5")]), Ok([4.7, 5.0]));
        }
    }

    /// Whoever does not say how high it is, is as high as others of its kind.
    #[test]
    fn what_a_building_is_says_how_high_it_may_be() {
        let top = |tags: &[(&str, &str)]| (said(tags).unwrap().heights(0.0).unwrap().top / 3.5 * 1e9).round() / 1e9;
        for (what, levels) in [("shed", 1.0), ("garages", 1.0), ("roof", 1.0), ("church", 3.0), ("hospital", 3.0), ("apartments", 4.0)] {
            assert_eq!([top(&[("building", what)]), top(&[("building:part", what)])], [levels; 2], "{what}");
            // It counts for nothing if anything is said.
            assert_eq!(top(&[("building", what), ("building:levels", "7")]), 7.0, "{what}");
        }
        for what in ["yes", "house", "detached", "terrace", "farm", "school", "Apartments", "tower"] {
            assert_eq!(top(&[("building", what)]), 1.6, "{what}");
        }
        // A part of a building is as high as a part of that kind, or as the building.
        let part = |part: &str, building: &str| {
            let building = said(&[("building", building)]).unwrap();
            (said(&[("building:part", part)]).unwrap().within(&building).heights(0.0).unwrap().top / 3.5 * 1e9).round() / 1e9
        };
        assert_eq!(
            [part("yes", "apartments"), part("garage", "apartments"), part("yes", "yes"), part("yes", "shed")],
            [4.0, 1.0, 1.6, 1.0]
        );
        // Both at once: what the part says.
        assert_eq!(top(&[("building", "apartments"), ("building:part", "garage")]), 1.0);
    }

    /// Nobody says how high a roof is. Its shape says 100 m, but no more than 0.4 of all of it is
    /// roof, however it is known how high the walls are.
    #[test]
    fn a_guessed_roof_is_not_most_of_a_building() {
        let heights = |tags: &[(&str, &str)]| {
            let heights = said(&[&[("building", "yes")], tags].concat()).unwrap().heights(100.0).unwrap();
            [heights.bottom, heights.eaves, heights.top].map(|at| (at * 1e9).round() / 1e9)
        };
        let gabled = ("roof:shape", "gabled");
        assert_eq!(heights(&[gabled, ("height", "10")]), [0.0, 6.0, 10.0]);
        // (These had a roof of 100 m until a reviewer saw it.)
        assert_eq!(heights(&[gabled, ("building:levels", "3")]), [0.0, 10.5, 17.5]);
        assert_eq!(
            heights(&[gabled, ("building:levels", "3"), ("building:min_level", "1")]),
            [3.5, 10.5, 10.5 + 7.0 * 2.0 / 3.0].map(|at: f64| (at * 1e9).round() / 1e9)
        );
        assert_eq!(heights(&[gabled]), [0.0, 5.6, 5.6 / 0.6].map(|at: f64| (at * 1e9).round() / 1e9));
        // Who says it, by a height, an angle or levels, is asked no more.
        assert_eq!(heights(&[gabled, ("building:levels", "3"), ("roof:height", "30")]), [0.0, 10.5, 40.5]);
        assert_eq!(heights(&[gabled, ("building:levels", "3"), ("roof:levels", "4")]), [0.0, 10.5, 24.5]);
        assert_eq!(heights(&[gabled, ("building:levels", "3"), ("roof:angle", "80")]), [0.0, 10.5, 110.5]);
        // Without any walls the roof is all there is.
        assert_eq!(heights(&[gabled, ("building:levels", "0")]), [0.0, 0.0, 100.0]);
        // A dome says how high it is by how wide it is, if the height of all of it is known.
        assert_eq!(heights(&[("roof:shape", "dome"), ("height", "10")]), [0.0, 0.0, 10.0]);
        assert_eq!(heights(&[("roof:shape", "dome"), ("building:levels", "3")]), [0.0, 10.5, 17.5]);
        // An angle says nothing about a dome, so its levels count.
        let dome = [("roof:shape", "dome"), ("building:levels", "3"), ("roof:angle", "30"), ("roof:levels", "1")];
        assert_eq!(heights(&dome), [0.0, 10.5, 14.0]);
    }
}
