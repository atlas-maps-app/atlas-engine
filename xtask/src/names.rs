//! `names`: makes the names of towns and countries out of Natural Earth's files, and images of the
//! letters that they are written with out of a typeface.

use crate::areas::{ship, unpacked};
use atlas_assembler::{Country, Dry, Edges, Sea, Town};
use atlas_gate::Refused;
use atlas_geo::names::Kind;
use atlas_geo::{Areas, Place};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Files, in this order.
const USAGE: &str = "<ne_10m_populated_places_simple.zip> <ne_10m_admin_0_label_points.zip> <ne_10m_land.zip> \
                     <ne_10m_admin_0_boundary_lines_land.zip> <ne_10m_geography_marine_polys.zip> <OpenSans-Regular.ttf>";

/// The mark at the place of a town.
const DOT: char = '•';

/// Towns are seen a level later than the table says, countries first.
const LATER: f64 = 1.0;

/// What is wrong in the tables. Each of these has to be there, or the command stops: then somebody has put
/// it right, and it does not belong here any more.
struct Wrong {
    /// The number of a town, what the table calls it, and what it is called. If that is nothing it is left out.
    towns: &'static [(f64, &'static str, &'static str)],
    /// What a country is called by most of its towns, and what it is called.
    countries: &'static [(&'static str, &'static str)],
}

const WRONG: Wrong = Wrong {
    // (But for an accent and for what is there twice, the table has each right one, too: in other columns.)
    towns: &[
        // Another town. The one with this name is 540 km further west, and in the table as well.
        (1_159_149_391.0, "Niamey", "Maradi"),
        // Written wrongly.
        (1_159_151_377.0, "Shenyeng", "Shenyang"),
        (1_159_147_155.0, "Mudangiang", "Mudanjiang"),
        (1_159_146_993.0, "Jianmen", "Tianmen"),
        (1_159_151_601.0, "Bogota", "Bogot\u{e1}"),
        // What they were called before, or how they were written, unlike others in the same countries.
        (1_159_150_965.0, "Nur-Sultan", "Astana"),
        (1_159_149_325.0, "Odessa", "Odesa"),
        (1_159_150_953.0, "Banghazi", "Benghazi"),
        (1_159_149_921.0, "Huaiyin", "Huai'an"),
        (1_159_150_915.0, "Vishakhapatnam", "Visakhapatnam"),
        (1_159_149_163.0, "Nasik", "Nashik"),
        (1_159_149_157.0, "Sholapur", "Solapur"),
        // A second time, 4 km beside the first one.
        (1_159_139_819.0, "Bandar Lampung", ""),
    ],
    countries: &[
        ("Hong Kong S.A.R.", "Hong Kong"),
        ("Macau S.A.R", "Macau"),
        ("Guinea Bissau", "Guinea-Bissau"),
        ("Aland", "\u{c5}land"),
        ("Curacao", "Cura\u{e7}ao"),
        ("Sao Tome and Principe", "S\u{e3}o Tom\u{e9} and Pr\u{ed}ncipe"),
        ("St. Barthelemy", "St. Barth\u{e9}lemy"),
    ],
};

impl Wrong {
    fn towns_put_right(&self, spots: &mut Vec<Spot>) -> Result<(), String> {
        for (number, wrong, right) in self.towns {
            let here = spots.iter().position(|spot| spot.number == *number && spot.text == *wrong);
            let here = here.ok_or_else(|| format!("names: there is no {wrong} with the number {number}"))?;
            if right.is_empty() {
                spots.remove(here);
            } else {
                spots[here].text = right;
            }
        }
        Ok(())
    }

    fn countries_put_right(&self, countries: &mut [Country]) -> Result<(), String> {
        for (wrong, right) in self.countries {
            let country = countries.iter_mut().find(|country| country.text == *wrong);
            country.ok_or_else(|| format!("names: no country is called {wrong}"))?.text = right.to_string();
        }
        Ok(())
    }
}

/// What the table of towns says of one.
#[derive(Clone, Copy)]
struct Spot<'a> {
    number: f64,
    text: &'a str,
    /// The same without accents.
    plain: &'a str,
    /// The name of its country, and the three letters for it.
    country: [&'a str; 2],
    level: f64,
    people: f64,
    capital: bool,
    place: Place,
}

/// What the table of the places for countries' names says of one.
#[derive(Clone, Copy)]
struct Point<'a> {
    text: &'a str,
    /// The three letters for its country, and those for the part of it.
    country: &'a str,
    part: &'a str,
    /// The least is that for the largest part of the country.
    scale: f64,
    class: Class,
    place: Place,
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    /// Nobody else says that it is theirs.
    Own,
    /// Several do.
    Claimed,
    /// Land that nobody has or wants, or that is let to somebody: not a country.
    Other,
}

fn class(name: &str) -> Result<Class, String> {
    Ok(match name {
        "Admin-0 scale ranks" | "Admin-0 breakaway and disputed" => Class::Own,
        "Admin-0 claim area" => Class::Claimed,
        "Admin-0 indeterminant" | "Admin-0 overlay" | "Admin-0 lease" => Class::Other,
        _ => return Err(format!("a place of a kind that is not known: {name:?}")),
    })
}

/// Without the mark that says that one writes to the right, and with single spaces.
fn cleaned(text: &str) -> String {
    text.replace('\u{200e}', "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The three letters for a country. (South Sudan and Svalbard have others in one of the tables.)
fn code(letters: &str) -> &str {
    match letters {
        "SDS" => "SSD",
        "NSV" => "SJM",
        _ => letters,
    }
}

/// Every country has the name that most of its towns say. What has a place for its name but no town is
/// called what is said there: far islands mostly, each by its own name.
fn countries(spots: &[Spot], points: &[Point]) -> Vec<Country> {
    let mut towns: BTreeMap<&str, Vec<&Spot>> = BTreeMap::new();
    spots.iter().for_each(|spot| towns.entry(code(spot.country[1])).or_default().push(spot));
    // (What is a country of its own for the towns there may be a part of another one here.)
    let own =
        |point: &Point| [point.part, point.country].map(|letters| code(letters).to_string()).into_iter().find(|c| towns.contains_key(&**c));
    let country_of = |point: &Point| own(point).unwrap_or_else(|| code(point.country).to_string());
    let of = |country: &str| points.iter().filter(|point| country_of(point) == country).collect::<Vec<_>>();
    // Where the largest part of it is, and nobody else says that it is theirs, if there is such a place.
    let best = |points: Vec<&Point>| {
        let all = |class| points.iter().copied().filter(|point| point.class == class).collect::<Vec<_>>();
        let points = if all(Class::Own).is_empty() { all(Class::Claimed) } else { all(Class::Own) };
        let least = points.iter().map(|point| point.scale).fold(f64::INFINITY, f64::min);
        points.iter().filter(|point| point.scale == least).map(|point| point.place).collect::<Vec<Place>>()
    };
    let mut all = Vec::new();
    for (country, towns) in &towns {
        let mut said: BTreeMap<String, usize> = BTreeMap::new();
        towns.iter().for_each(|spot| *said.entry(cleaned(spot.country[0])).or_default() += 1);
        let text = said.iter().rev().max_by_key(|(_, times)| **times).map(|(text, _)| text.clone()).unwrap_or_default();
        let towns: Vec<Place> = towns.iter().map(|spot| spot.place).collect();
        let spots = best(of(country));
        all.push(Country { text, spots: if spots.is_empty() { towns.clone() } else { spots }, towns });
    }
    // (Null Island is where one gets with coordinates of 0, and a joke.)
    let without = |point: &&Point| point.class == Class::Own && own(point).is_none() && point.country != "NUL";
    let texts: BTreeSet<[&str; 2]> = points.iter().filter(without).map(|point| [code(point.country), point.text]).collect();
    for [country, text] in texts {
        let spots = best(of(country).into_iter().filter(|point| point.text == text).collect());
        all.push(Country { text: in_full(&cleaned(text)), spots, towns: Vec::new() });
    }
    all
}

/// What the table of waters says of one: seas, bays, straits, and lagoons, estuaries and lakes at coasts.
struct Water<'a> {
    text: &'a str,
    /// What it is called there where it is, more or less.
    own: &'a str,
    /// From which level on somebody wants it to be seen, and until which one.
    levels: [f64; 2],
    areas: Areas,
}

/// These are called otherwise in English: by their old names, or by that of a town.
const RENAMED: [(&str, &str); 4] = [
    ("Hangzhouwan", "Hangzhou Bay"),
    ("Kaliningrad", "Curonian Lagoon"),
    ("Tikahtnu Inlet", "Cook Inlet"),
    ("Uummannaq fjord", "Uummannaq Fjord"),
];

/// Outlines of these take in more than what has the name, up to a whole sea beside it, and there would be
/// most room for it. Only this part of them counts: degrees, the south and the west, the north and the east.
const PARTS: [(&str, [[f64; 2]; 2]); 16] = [
    ("Bransfield Strait", [[-64.2, -62.5], [-61.9, -56.5]]),
    ("Bristol Channel", [[51.0, -4.7], [51.8, -2.5]]),
    ("Buli Bay", [[0.4, 128.1], [1.1, 128.75]]),
    ("Geographe Bay", [[-33.8, 114.9], [-33.2, 115.8]]),
    ("Gulf St Vincent", [[-35.7, 137.6], [-34.0, 138.8]]),
    ("Hamilton Inlet", [[53.9, -58.8], [54.7, -57.0]]),
    ("Irish Sea", [[52.9, -6.6], [55.0, -2.5]]),
    ("Kao Bay", [[0.7, 127.5], [1.5, 128.2]]),
    ("Massachusetts Bay", [[42.1, -71.2], [42.7, -70.0]]),
    ("McMurdo Sound", [[-78.0, 162.0], [-77.0, 167.0]]),
    ("San Francisco Bay", [[37.3, -122.6], [37.9, -121.8]]),
    ("Sea of the Hebrides", [[56.6, -7.6], [57.6, -5.9]]),
    ("Trondheimsfjord", [[63.2, 9.7], [64.2, 11.6]]),
    ("Uchiura Bay", [[41.9, 140.2], [42.7, 141.0]]),
    ("White Sea", [[63.5, 31.5], [66.5, 40.0]]),
    ("Øresund", [[55.6, 12.4], [56.1, 13.0]]),
];

/// Of these the table has only some shreds of an outline, along a coast. And where in an ocean there is most
/// room is as far from any island as one can get, often at an end of it, where no map has its name. Where the
/// names stand instead, degrees, and how large the waters are, kilometres: half as large as a square of their
/// size, or so.
const BY_HAND: [(&str, [f64; 2], f64); 19] = [
    ("Arctic Ocean", [84.0, -170.0], 1870.0),
    ("Bab-el-Mandeb", [12.65, 43.3], 15.0),
    ("Drake Passage", [-58.6, -64.5], 400.0),
    ("Indian Ocean", [-20.0, 78.0], 4200.0),
    ("Kara Strait", [70.45, 58.1], 25.0),
    ("La Pérouse Strait", [45.75, 142.0], 25.0),
    ("Luzon Strait", [20.3, 121.1], 125.0),
    ("Maputo Bay", [-25.95, 32.8], 16.0),
    ("Mediterranean Sea", [35.0, 18.0], 626.0),
    ("North Atlantic Ocean", [33.0, -43.0], 3220.0),
    ("North Pacific Ocean", [31.0, -165.0], 4390.0),
    ("Prydz Bay", [-68.4, 75.2], 90.0),
    ("Scotia Sea", [-57.5, -40.0], 470.0),
    ("South Atlantic Ocean", [-28.0, -17.0], 3170.0),
    ("South Pacific Ocean", [-32.0, -122.0], 4600.0),
    ("Southern Ocean", [-62.5, 95.0], 2340.0),
    ("St. Helena Bay", [-32.6, 18.1], 22.0),
    ("Strait of Gibraltar", [35.93, -5.6], 17.0),
    ("Yucatán Channel", [21.65, -85.9], 105.0),
];

/// The English name of a water. Where two have the same, which are the halves of oceans, they are called what
/// the table itself says.
fn called(waters: &[Water], text: &str, own: &str) -> String {
    let twice = waters.iter().filter(|other| other.text == text).count() > 1;
    let text = cleaned(if twice { own } else { text });
    RENAMED.iter().find(|(from, _)| *from == text).map_or(text, |(_, to)| to.to_string())
}

/// Every water that has a name and a place for it.
fn seas(waters: &[Water], land: &Areas) -> Result<Vec<Sea>, String> {
    let named = |water: &&Water| !cleaned(water.text).is_empty();
    let land = Dry::new(land);
    let mut all = Vec::new();
    let place = |[lat, lon]: [f64; 2]| Place::from_degrees(lat, lon).ok_or("a place that is not on the globe");
    for Water { text, own, levels, areas } in waters.iter().filter(named) {
        let text = called(waters, text, own);
        let sea = match BY_HAND.iter().find(|(name, ..)| *name == text) {
            Some((_, at, km)) => Some(Sea { text: text.clone(), place: place(*at)?, size: 1000.0 * km, levels: *levels, outline: None }),
            None => {
                let within =
                    PARTS.iter().find(|(name, _)| *name == text).map(|(_, [from, to])| Ok::<_, &str>([place(*from)?, place(*to)?]));
                Sea::of(text.clone(), areas, within.transpose()?, &land, *levels).map_err(|why| format!("{text}: {why}"))?
            }
        };
        if sea.is_none() {
            println!("names: {text} has no place for its name");
        }
        all.extend(sea);
    }
    Ok(all)
}

/// Those names are abbreviated, others are not.
fn in_full(text: &str) -> String {
    let word = |word: &str| match word {
        "I." => "Island".to_string(),
        "Is." => "Islands".to_string(),
        "Fr." => "French".to_string(),
        "S." => "Southern and".to_string(),
        _ => word.to_string(),
    };
    text.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
    make(root, options, &WRONG)
}

fn make(root: &Path, options: &[&str], wrong: &Wrong) -> Result<(), String> {
    let check = options.first() == Some(&"--check");
    let files = &options[usize::from(check)..];
    let [places, points, land, borders, waters, typeface] = *files else {
        return Err(format!("usage: cargo run -p xtask -- names [--check] {USAGE}"));
    };
    let of = |archive: &str, ending: &str| unpacked("names", Path::new(archive), ending);
    let refused = |file: &str| {
        let file = file.to_string();
        move |refused: Refused| format!("names: {file} is refused: {refused}")
    };

    let (name, table) = of(places, "dbf")?;
    let numbers = ["ne_id", "min_zoom", "pop_max", "adm0cap"];
    let rows = atlas_gate::table(&table, ["name", "nameascii", "adm0name", "adm0_a3"], numbers);
    let rows = rows.map_err(refused(&name))?;
    let (name, shapes) = of(places, "shp")?;
    let at = atlas_gate::shapefile_points(&shapes).map_err(refused(&name))?;
    if at.len() != rows.len() {
        return Err(format!("names: {name}: {} places, and rows for {}", at.len(), rows.len()));
    }
    let mut spots = Vec::new();
    for (row, place) in rows.iter().zip(at) {
        let ([text, plain, name, letters], [number, level, people, capital]) = (row.texts, row.numbers);
        let level = level.ok_or_else(|| format!("names: {text}: a town that is never seen"))?;
        let (number, people, capital) = (number.unwrap_or(0.0), people.unwrap_or(0.0), capital == Some(1.0));
        spots.push(Spot { number, text, plain, country: [name, letters], level, people, capital, place });
    }
    wrong.towns_put_right(&mut spots)?;

    let (name, table) = of(points, "dbf")?;
    let texts = ["sr_subunit", "sr_adm0_a3", "sr_su_a3", "featurecla"];
    let rows = atlas_gate::table_without_breaks(&table, texts, ["scalerank"]);
    let (rows, breaks) = rows.map_err(refused(&name))?;
    println!("names: {name}: {breaks} texts end with a line break");
    let (name, shapes) = of(points, "shp")?;
    let at = atlas_gate::shapefile_points(&shapes).map_err(refused(&name))?;
    if at.len() != rows.len() {
        return Err(format!("names: {name}: {} places, and rows for {}", at.len(), rows.len()));
    }
    let mut points = Vec::new();
    for (row, place) in rows.iter().zip(at) {
        let [text, country, part, kind] = row.texts;
        let class = class(kind).map_err(|why| format!("names: {name}: {why}"))?;
        points.push(Point { text, country, part, scale: row.numbers[0].unwrap_or(f64::INFINITY), class, place });
    }

    let (name, shapes) = of(land, "shp")?;
    let (land, _) = atlas_gate::shapefile_areas_without_narrow(&shapes).map_err(refused(&name))?;
    let (name, shapes) = of(borders, "shp")?;
    let borders = atlas_gate::shapefile_lines(&shapes).map_err(refused(&name))?;

    let (name, table) = of(waters, "dbf")?;
    let rows = atlas_gate::table(&table, ["name_en", "name"], ["min_label", "max_label"]).map_err(refused(&name))?;
    let (name, shapes) = of(waters, "shp")?;
    let (areas, _) = atlas_gate::shapefile_areas_without_narrow(&shapes).map_err(refused(&name))?;
    if areas.len() != rows.len() {
        return Err(format!("names: {name}: {} areas, and rows for {}", areas.len(), rows.len()));
    }
    let mut waters = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let ([text, own], [Some(from), Some(until)]) = (row.texts, row.numbers) else {
            return Err(format!("names: {}: a sea that is never seen", row.texts[0]));
        };
        let rings: Vec<&[Place]> = areas.rings_of(i).collect();
        let ends = rings.iter().scan(0, |end, ring| {
            *end += ring.len() as u32;
            Some(*end)
        });
        let of_one = Areas::new(rings.concat(), ends.collect(), vec![rings.len() as u32]);
        waters.push(Water { text, own, levels: [from, until], areas: of_one.ok_or("names: an area of no rings")? });
    }
    let names: Vec<String> = waters.iter().map(|water| called(&waters, water.text, water.own)).collect();
    let by_hand = RENAMED.iter().map(|(_, to)| to).chain(PARTS.iter().map(|(text, _)| text)).chain(BY_HAND.iter().map(|(text, ..)| text));
    if let Some(missing) = by_hand.into_iter().find(|text| names.iter().filter(|name| name == *text).count() != 1) {
        return Err(format!("names: {name} has not one {missing}"));
    }
    let seas = seas(&waters, &land).map_err(|why| format!("names: {why}"))?;

    let mut countries = countries(&spots, &points);
    wrong.countries_put_right(&mut countries)?;
    println!("names: {} towns, {} seas, {} countries and other parts of the Earth", spots.len(), seas.len(), countries.len());

    // What the typeface has. A name with something else is written without accents.
    let name = typeface;
    let typeface = std::fs::read(name).map_err(|e| format!("names: {name}: {e}"))?;
    let texts = || {
        let areas = countries.iter().map(|country| country.text.clone()).chain(seas.iter().map(|sea| sea.text.clone()));
        areas.chain(spots.iter().map(|spot| cleaned(spot.text)))
    };
    let plain = || spots.iter().map(|spot| cleaned(spot.plain));
    let characters: BTreeSet<char> = texts().chain(plain()).flat_map(|text| text.chars().collect::<Vec<_>>()).collect();
    let characters: Vec<char> = characters.into_iter().chain([DOT]).collect();
    let face = atlas_gate::typeface(&typeface, &characters, OUTLINES).map_err(refused(name))?;
    let written = |text: &str| text.chars().all(|c| face.letter(c).is_some());
    let mut towns = Vec::new();
    for Spot { text, plain, level, people, capital, place, .. } in &spots {
        let (text, plain) = (cleaned(text), cleaned(plain));
        if !written(&text) {
            println!("names: {text} is written {plain}");
        }
        let text = if written(&text) { text } else { plain };
        // Capitals first.
        towns.push(Town { text, place: *place, level: level + LATER, weight: if *capital { 1e12 } else { *people } });
    }
    let names =
        atlas_assembler::names_with_seas(&countries, &seas, &towns, &Edges::new(&land, &borders)).map_err(|why| format!("names: {why}"))?;

    let used: BTreeSet<char> = names.iter().flat_map(|name| name.text.chars()).chain([DOT]).collect();
    let used: Vec<char> = used.into_iter().collect();
    let face = atlas_gate::typeface(&typeface, &used, OUTLINES).map_err(refused(name))?;
    if let Some(missing) = used.iter().find(|c| face.letter(**c).is_none()) {
        return Err(format!("names: {name} has no {missing:?}"));
    }
    let letters = atlas_assembler::letters(&face).map_err(|why| format!("names: {name}: {why}"))?;

    let mut before = 0;
    for level in 0..16 {
        let until = names.iter().filter(|name| name.rank < 4 * (level + 1)).count();
        let countries = names.iter().take(until).skip(before).filter(|name| name.kind == Kind::Country).count();
        if until > before {
            println!("names: from level {level} on: {} more, {countries} of them countries", until - before);
        }
        before = until;
    }
    println!("names: {} bytes in memory", atlas_geo::names::Names::bytes(names.len(), names.texts()).unwrap_or(usize::MAX));
    println!("names: {} letters of {} samples", letters.len(), letters.samples().len());

    // Nothing that the engine would not take.
    let (file, drawn) = (atlas_assembler::write_names(&names), atlas_assembler::write_letters(&letters));
    if atlas_gate::names(&file, 1 << 20).map_err(refused("what was made"))? != names {
        return Err("names: what was written is not what is read".into());
    }
    if atlas_gate::letters(&drawn, 1 << 20).map_err(refused("what was made of letters"))? != letters {
        return Err("names: what was written of letters is not what is read".into());
    }
    ship(root, "names", "assets/places.names", &file, check, files)?;
    ship(root, "names", "assets/open_sans.letters", &drawn, check, files)
}

/// More places than all outlines have that are asked for here.
const OUTLINES: u32 = 1 << 20;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::tests::{Folder, archive, shapefile as areas};
    use crate::lines::tests::shapefile as lines;
    use atlas_geo::names::{Name, Names};
    use std::fs;

    fn place(lat: f64, lon: f64) -> Place {
        Place::from_degrees(lat, lon).unwrap()
    }

    fn town(country: [&'static str; 2], lat: f64) -> Spot<'static> {
        Spot { number: lat, text: "T", plain: "T", country, level: 3.0, people: 1.0, capital: false, place: place(lat, 0.0) }
    }

    fn point(country: &'static str, text: &'static str, scale: f64, class: Class, lat: f64) -> Point<'static> {
        Point { text, country, part: country, scale, class, place: place(lat, 0.0) }
    }

    /// Text, latitudes where it may stand, and those of its towns.
    fn made(spots: &[Spot], points: &[Point]) -> Vec<(String, Vec<f64>, Vec<f64>)> {
        let lat = |places: &[Place]| places.iter().map(|place| f64::from(place.lat()) / f64::from(Place::DEGREE)).collect();
        countries(spots, points).iter().map(|c| (c.text.clone(), lat(&c.spots), lat(&c.towns))).collect()
    }

    #[test]
    fn a_country_is_called_as_most_of_its_towns_say() {
        use Class::{Claimed, Other, Own};
        let aland = |text, lat| town([text, "AAA"], lat);
        let towns = [aland("Aland Rep.", 1.0), aland("Aland", 2.0), aland(" Al\u{200e}and ", 3.0), town(["South Beland", "SSD"], 4.0)];
        let points = [
            // It stands in the largest part of it, never where somebody else says that it is theirs.
            point("AAA", "Aland's Island", 2.0, Own, 10.0),
            point("AAA", "Aland", 0.0, Own, 11.0),
            point("AAA", "Aland, too", 0.0, Own, 12.0),
            point("AAA", "Claimed Hill", 0.0, Claimed, 13.0),
            point("AAA", "Rented Hill", -1.0, Other, 14.0),
            // By other letters here, and only where it is not alone.
            point("SDS", "S. Beland", 1.0, Claimed, 15.0),
        ];
        let first = [("Aland".to_string(), vec![11.0, 12.0], vec![1.0, 2.0, 3.0]), ("South Beland".to_string(), vec![15.0], vec![4.0])];
        assert_eq!(made(&towns, &points), first);
        // Nobody says where it may stand: at one of its towns.
        assert_eq!(made(&towns[..1], &points[4..]), [("Aland Rep.".to_string(), vec![1.0], vec![1.0])]);
        // Most of them count, not which comes first, and marks that nobody sees do not. If as many say one
        // thing as another it is always the same one.
        let called = |names: &[&'static str]| made(&names.iter().map(|text| aland(text, 1.0)).collect::<Vec<_>>(), &[])[0].0.clone();
        assert_eq!(called(&["Beland", "Aland", "Be\u{200e}land"]), "Beland");
        assert_eq!([called(&["Beland", "Aland"]), called(&["Aland", "Beland"])], ["Aland", "Aland"]);
    }

    /// What has towns of its own has its name there, and not that of the country that it is a part of here.
    #[test]
    fn a_part_with_towns_of_its_own_is_no_place_for_the_name_of_the_whole() {
        let towns = [town(["Whole", "WHL"], 1.0), town(["Svalbard", "SJM"], 2.0)];
        let of = |part, text, lat| Point { part, ..point("WHL", text, 0.0, Class::Own, lat) };
        // (By other letters here. And one that has no towns stays with the whole.)
        let points = [of("WHL", "Whole", 11.0), of("NSV", "Svalbard", 12.0), of("ISL", "Small Island", 13.0)];
        let named = |text: &str, spots: &[f64], town: f64| (text.to_string(), spots.to_vec(), vec![town]);
        assert_eq!(made(&towns, &points), [named("Svalbard", &[12.0], 2.0), named("Whole", &[11.0, 13.0], 1.0)]);
        assert_eq!(made(&towns[..1], &points), [named("Whole", &[11.0, 12.0, 13.0], 1.0)]);
        // Without any there is one for each text, as with others, and each where it is.
        let alone = |text: &str, spot: f64| (text.to_string(), vec![spot], vec![]);
        assert_eq!(made(&[], &points), [alone("Small Island", 13.0), alone("Svalbard", 12.0), alone("Whole", 11.0)]);
    }

    #[test]
    fn what_is_wrong_in_the_tables_is_put_right_or_nothing_is_made() {
        let wrong = Wrong { towns: &[(2.0, "T", "Right"), (3.0, "T", "")], countries: &[("Aland", "\u{c5}land")] };
        let numbers = |numbers: &[f64]| numbers.iter().map(|number| town(["Aland", "AAA"], *number)).collect::<Vec<Spot>>();
        let mut spots = numbers(&[1.0, 3.0, 2.0]);
        assert_eq!(wrong.towns_put_right(&mut spots), Ok(()));
        assert_eq!(spots.iter().map(|spot| (spot.number, spot.text)).collect::<Vec<_>>(), [(1.0, "T"), (2.0, "Right")]);
        // Once more, or without one of them, or if it is another one by now.
        assert_eq!(wrong.towns_put_right(&mut spots), Err("names: there is no T with the number 2".into()));
        assert_eq!(wrong.towns_put_right(&mut numbers(&[1.0, 2.0])), Err("names: there is no T with the number 3".into()));

        let mut all = countries(&[town(["Aland", "AAA"], 1.0), town(["Beland", "BBB"], 2.0)], &[]);
        assert_eq!(wrong.countries_put_right(&mut all), Ok(()));
        assert_eq!(all.iter().map(|country| country.text.as_str()).collect::<Vec<_>>(), ["\u{c5}land", "Beland"]);
        assert_eq!(wrong.countries_put_right(&mut all), Err("names: no country is called Aland".into()));
    }

    #[test]
    fn what_has_no_town_is_called_what_is_said_at_its_places() {
        use Class::{Claimed, Other, Own};
        let points = [
            point("FAR", "Farthest I.", 6.0, Own, 1.0),
            point("FAR", "Farthest I.", 5.0, Own, 2.0),
            point("FAR", "Fr. Far Is.", 6.0, Own, 3.0),
            point("FSA", "Fr. S.  Antarctic Lands", 0.0, Own, 4.0),
            point("NUL", "Null Island", 0.0, Own, 0.0),
            point("CLM", "Nobody's", 0.0, Claimed, 5.0),
            point("OTH", "No Man's Land", 0.0, Other, 6.0),
        ];
        let name = |text: &str, lat: f64| (text.to_string(), vec![lat], vec![]);
        // Also one that has other letters here than its towns would have.
        assert_eq!(made(&[], &[point("SDS", "Beland", 2.0, Own, 1.0)]), [name("Beland", 1.0)]);
        let all = [name("Farthest Island", 2.0), name("French Far Islands", 3.0), name("French Southern and Antarctic Lands", 4.0)];
        assert_eq!(made(&[], &points), all);
        // Once it has a town it is a country as others are.
        let made = made(&[town(["Far Republic", "FAR"], 7.0)], &points);
        assert_eq!(made, [("Far Republic".to_string(), vec![2.0], vec![7.0]), all[2].clone()]);
    }

    /// The outline of a square, longitude first, from its south-western corner, in degrees.
    fn square(lat: f64, lon: f64, wide: f64) -> [[i32; 2]; 4] {
        let corners = [[0.0, 0.0], [0.0, wide], [wide, wide], [wide, 0.0]];
        corners.map(|[east, north]| [lon + east, lat + north].map(|degrees| (degrees * f64::from(Place::DEGREE)).round() as i32))
    }

    fn area(ring: [[i32; 2]; 4]) -> Areas {
        Areas::new(ring.iter().map(|[lon, lat]| Place::new(*lat, *lon).unwrap()).collect(), vec![4], vec![1]).unwrap()
    }

    #[test]
    fn waters_have_their_english_names_and_those_of_which_only_shreds_are_left_their_places() {
        let water = |text, own, lat: f64| Water { text, own, levels: [5.0, 8.5], areas: area(square(lat, 30.0, 4.0)) };
        // Half of a sea, and all of a lake.
        let land = [area(square(9.0, 30.0, 2.0)), area(square(19.0, 29.0, 6.0))];
        let land = Areas::new(land.iter().flat_map(|one| one.places()).copied().collect(), vec![4, 8], vec![1, 2]).unwrap();
        let waters = [
            water(" Mare \u{200e} Nostrum ", "Mittelmeer", 0.0),
            water("", "Nobody knows", 5.0),
            water("Halved Sea", "Whole Sea", 10.0),
            water("Dry Lake", "Dry Lake", 20.0),
            water("Ocean", "NORTH  Ocean", 5.0),
            water("Ocean", "South Ocean", -9.0),
            water("Drake Passage", "Drake", 60.0),
            // Called like a town, and one with more than what has the name: from 50 to 58 degrees north.
            water("Kaliningrad", "Kaliningrad", 5.0),
            Water { text: "Irish Sea", own: "Irish Sea", levels: [5.0, 8.5], areas: area(square(50.0, -8.0, 8.0)) },
        ];
        let found = seas(&waters, &land).unwrap();
        let texts: Vec<&str> = found.iter().map(|sea| sea.text.as_str()).collect();
        assert_eq!(texts, ["Mare Nostrum", "Halved Sea", "NORTH Ocean", "South Ocean", "Drake Passage", "Curonian Lagoon", "Irish Sea"]);
        let degrees = |place: Place| [place.lat(), place.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE));
        // In the middle, to a kilometre or so, but for that of which the south is land, and that of which only a
        // part counts.
        let middles = [[2.0, 32.0], [12.5, 32.5], [7.0, 32.0], [-7.0, 32.0], [0.0; 2], [7.0, 32.0], [53.95, -4.55]];
        for (sea, at) in found.iter().zip(middles).filter(|(sea, _)| sea.text != "Drake Passage") {
            let [lat, lon] = degrees(sea.place);
            assert!((lat - at[0]).abs() < 0.03 && (lon - at[1]).abs() < 0.6 && sea.levels == [5.0, 8.5], "{sea:?}");
        }
        // That one is in none of its shreds, and as large as the passage is.
        let passage = &found[4];
        assert_eq!((passage.place, passage.size, passage.levels), (place(-58.6, -64.5), 400_000.0, [5.0, 8.5]));
        assert!(passage.outline.is_none() && found[6].outline.is_some());
        // None is the southern or the western end of a part that is not one, or is said to be in two ways.
        assert!(PARTS.iter().all(|(_, [from, to])| from[0] < to[0] && from[1] < to[1]));
        let mut by_hand: Vec<&str> = PARTS.iter().map(|(text, _)| *text).chain(BY_HAND.iter().map(|(text, ..)| *text)).collect();
        by_hand.sort_unstable();
        assert!(by_hand.windows(2).all(|two| two[0] != two[1]), "{by_hand:?}");
    }

    /// What is said by hand is in the map that ships: names, places, and how large those are that have no
    /// outline.
    #[test]
    fn what_is_said_of_seas_by_hand_is_in_the_map() {
        let file = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/places.names")).unwrap();
        let names = atlas_gate::names(&file, 1 << 24).unwrap();
        let seas = |text: &str| names.iter().filter(|name| name.kind == Kind::Sea && name.text == text).collect::<Vec<_>>();
        let of = |text: &str| <[Name; 1]>::try_from(seas(text)).unwrap_or_else(|seas| panic!("{text}: {seas:?}"))[0];
        for (from, to) in RENAMED {
            assert!(seas(from).is_empty() && !of(to).text.is_empty(), "{from}");
        }
        for (text, [from, to]) in PARTS {
            let at = [of(text).place.lat(), of(text).place.lon()].map(|steps| f64::from(steps) / f64::from(Place::DEGREE));
            assert!((0..2).all(|k| (from[k]..to[k]).contains(&at[k])), "{text}: {at:?}");
        }
        // The last levels that the table has for any of them, as ranks: until then they are seen at least.
        let last = [6.5, 7.5, 8.5, 9.5, 10.0].map(|level| (4.0 * level) as u8);
        for (text, [lat, lon], km) in BY_HAND {
            let name = of(text);
            assert_eq!(name.place, place(lat, lon), "{text}");
            // Until it is as wide as a picture of 1024 pixels: 3.6 times as many kilometres.
            let own = (4.0 * (156_543.03 * 1024.0 / (3600.0 * km)).log2()).round() as u8;
            assert!(name.fills == own || (name.fills > own && last.contains(&name.fills)), "{text}: {name:?}, and {own}");
        }
    }

    #[test]
    fn places_of_a_kind_that_is_not_known_are_refused() {
        for (name, is) in [
            ("Admin-0 scale ranks", Class::Own),
            ("Admin-0 breakaway and disputed", Class::Own),
            ("Admin-0 claim area", Class::Claimed),
            ("Admin-0 indeterminant", Class::Other),
            ("Admin-0 overlay", Class::Other),
            ("Admin-0 lease", Class::Other),
        ] {
            assert!(class(name).is_ok_and(|class| class == is), "{name}");
        }
        for name in ["", "Admin-0 Lease", "Admin-1 scale ranks"] {
            assert_eq!(class(name).err(), Some(format!("a place of a kind that is not known: {name:?}")));
        }
    }

    /// A letter for each of these characters: a box, for the first one 100 of 1000 steps wide, for the next
    /// one 110, and so on. A space has none.
    fn typeface(characters: &str) -> Vec<u8> {
        let mut characters: Vec<char> = characters.chars().collect();
        characters.sort_unstable();
        let big = |numbers: &[i32]| numbers.iter().flat_map(|n| (*n as u16).to_be_bytes()).collect::<Vec<u8>>();
        let count = characters.len() as i32 + 1;
        let glyph = |wide: i32| [big(&[1, 0, 0, wide, 700, 3, 0]), vec![1; 4], big(&[0, 0, wide, 0]), big(&[0, 700, 0, -700])].concat();
        let empty = characters.iter().position(|c| *c == ' ').map(|i| i as i32 + 1);
        let glyphs: Vec<Vec<u8>> = (0..count).map(|i| if Some(i) == empty { vec![] } else { glyph(90 + 10 * i) }).collect();
        let begins = |i: i32| glyphs[..i as usize].iter().map(|glyph| glyph.len() as i32).sum::<i32>();
        let (mut firsts, mut more) = (vec![], vec![]);
        for (i, character) in characters.iter().enumerate() {
            firsts.push(*character as i32);
            more.push(i as i32 + 1 - *character as i32);
        }
        firsts.push(0xffff);
        more.push(1);
        let ranges = [&[4, 16 + 8 * count, 0, 2 * count, 0, 0, 0], &firsts[..], &[0], &firsts, &more, &vec![0; count as usize]].concat();
        let tables = [
            (b"cmap", [big(&[0, 1, 3, 1, 0, 12]), big(&ranges)].concat()),
            (b"glyf", glyphs.concat()),
            (b"head", big(&[&[1, 0, 1, 0, 0, 0, 0x5f0f, 0x3cf5, 0, 1000][..], &[0; 15], &[0, 0]].concat())),
            (b"hhea", big(&[&[1, 0][..], &[0; 15], &[count]].concat())),
            (b"hmtx", (0..count).flat_map(|i| big(&[150 + 10 * i, 0])).collect()),
            (b"loca", big(&(0..=count).map(|i| begins(i) / 2).collect::<Vec<i32>>())),
            (b"maxp", big(&[&[1, 0, count][..], &[0; 13]].concat())),
        ];
        let mut out = [vec![0, 1, 0, 0], big(&[tables.len() as i32, 0, 0, 0])].concat();
        let mut data: Vec<u8> = vec![];
        for (name, table) in &tables {
            let word = |four: &[u8]| {
                four.iter().rev().zip([0, 8, 16, 24].iter().skip(4 - four.len())).fold(0, |w, (b, by)| w | u32::from(*b) << by)
            };
            let sum = table.chunks(4).fold(0u32, |sum, four| sum.wrapping_add(word(four)));
            let at = 12 + 16 * tables.len() + data.len();
            out.extend([&name[..], &sum.to_be_bytes(), &(at as u32).to_be_bytes(), &(table.len() as u32).to_be_bytes()].concat());
            data.extend(table);
            data.resize(data.len().next_multiple_of(4), 0);
        }
        [out, data].concat()
    }

    /// Points, longitude first.
    fn points(places: &[[f64; 2]]) -> Vec<u8> {
        let point = |(i, at): (usize, &[f64; 2])| {
            let head = [i as u32 + 1, 10].map(u32::to_be_bytes).concat();
            [head, 1u32.to_le_bytes().to_vec(), at.map(f64::to_le_bytes).concat()].concat()
        };
        let shapes: Vec<u8> = places.iter().enumerate().flat_map(point).collect();
        let size = (50 + shapes.len() as u32 / 2).to_be_bytes().to_vec();
        [9994u32.to_be_bytes().to_vec(), vec![0; 20], size, [1000u32, 1].map(u32::to_le_bytes).concat(), vec![0; 64], shapes].concat()
    }

    /// A table: texts of 40 bytes, and numbers of 12.
    fn table(texts: &[&str], numbers: &[&str], rows: &[Vec<&str>]) -> Vec<u8> {
        let mut out = vec![3, 126, 12, 23];
        out.extend((rows.len() as u32).to_le_bytes());
        let columns = texts.len() + numbers.len();
        out.extend([32 + 32 * columns + 1, 1 + 40 * texts.len() + 12 * numbers.len()].map(|n| (n as u16).to_le_bytes()).concat());
        out.extend([0; 20]);
        for (name, kind, width) in texts.iter().map(|name| (name, b'C', 40)).chain(numbers.iter().map(|name| (name, b'N', 12))) {
            let mut field = [0; 32];
            field[..name.len()].copy_from_slice(name.as_bytes());
            (field[11], field[16]) = (kind, width);
            out.extend(field);
        }
        out.push(13);
        for row in rows {
            out.push(b' ');
            for (i, value) in row.iter().enumerate() {
                let wide = if i < texts.len() { 40 } else { 12 };
                // (Texts are on the left, numbers on the right.)
                let spaces = vec![b' '; wide - value.len()];
                out.extend(if i < texts.len() { [value.as_bytes(), &spaces].concat() } else { [&spaces, value.as_bytes()].concat() });
            }
        }
        out.push(26);
        out
    }

    /// What is written into the files that names are made of.
    struct Files<'a> {
        towns: Vec<(Vec<&'a str>, [f64; 2])>,
        spots: Vec<(Vec<&'a str>, [f64; 2])>,
        /// Each is a square with a corner there, latitude first.
        waters: Vec<(Vec<&'a str>, [f64; 2])>,
        /// So many rows are missing at the end of each table.
        missing: [usize; 3],
        typeface: String,
    }

    /// What the table says, and the points.
    fn split<'a>(rows: &[(Vec<&'a str>, [f64; 2])]) -> (Vec<Vec<&'a str>>, Vec<u8>) {
        let (rows, places): (Vec<_>, Vec<_>) = rows.iter().cloned().unzip();
        (rows, points(&places))
    }

    impl Files<'_> {
        /// Makes the names, or `--check`s them.
        fn make(&self, folder: &Folder, options: &[&str]) -> Result<(Names, Vec<char>), String> {
            const DEGREE: i32 = Place::DEGREE;
            let at = |name: &str| folder.0.join(name).to_str().unwrap().to_string();
            fs::create_dir_all(&folder.0).unwrap();
            let zipped = |name: &str, shapes: &[u8], table: &[u8]| {
                let file = archive(&[(&format!("{name}.shp"), shapes), (&format!("{name}.dbf"), table)]);
                fs::write(at(&format!("{name}.zip")), file).unwrap();
            };
            let (rows, shapes) = split(&self.towns);
            let rows = &rows[..rows.len() - self.missing[0]];
            let numbers = ["ne_id", "min_zoom", "pop_max", "adm0cap"];
            zipped("towns", &shapes, &table(&["name", "nameascii", "adm0name", "adm0_a3"], &numbers, rows));
            let (rows, shapes) = split(&self.spots);
            let rows = &rows[..rows.len() - self.missing[1]];
            zipped("spots", &shapes, &table(&["sr_subunit", "sr_adm0_a3", "sr_su_a3", "featurecla"], &["scalerank"], rows));
            let island = [[-20, -20], [-20, 20], [20, 20], [20, -20]].map(|corner: [i32; 2]| corner.map(|n| n * DEGREE));
            zipped("land", &areas(&[&island]), &[]);
            zipped("borders", &lines(&[(&[[0.0, -20.0], [0.0, 20.0]], "", "")]), &[]);
            let (rows, corners): (Vec<_>, Vec<_>) = self.waters.iter().cloned().unzip();
            let rows = &rows[..rows.len() - self.missing[2]];
            let squares: Vec<_> = corners.iter().map(|[lat, lon]| square(*lat, *lon, 3.0)).collect();
            let squares: Vec<&[[i32; 2]]> = squares.iter().map(|ring| &ring[..]).collect();
            zipped("waters", &areas(&squares), &table(&["name_en", "name"], &["min_label", "max_label"], rows));
            fs::write(at("face.ttf"), typeface(&self.typeface)).unwrap();
            let files = ["towns.zip", "spots.zip", "land.zip", "borders.zip", "waters.zip", "face.ttf"].map(at);
            let wrong = Wrong { towns: &[(3.0, "Kapital", "Capital")], countries: &[("Beeland", "Beland")] };
            super::make(&folder.0, &[options, &files.each_ref().map(String::as_str)].concat(), &wrong)?;
            let read = |name: &str| fs::read(folder.0.join("assets").join(name)).unwrap();
            let letters = atlas_gate::letters(&read("open_sans.letters"), 1 << 20).unwrap();
            Ok((atlas_gate::names(&read("places.names"), 1 << 20).unwrap(), letters.iter().map(|letter| letter.character).collect()))
        }
    }

    #[test]
    fn what_is_made_of_names_is_proved_to_be_made_of_them() {
        let mut files = Files {
            towns: vec![
                (vec!["Port", "Port", "Aland", "AAA", "1", "2.0", "900", "0"], [-10.0, 0.0]),
                // Nobody has the first letter of this one.
                (vec!["\u{17d}alla", "Zalla", "Aland", "AAA", "2", "2.0", "1000", "0"], [-11.0, 0.0]),
                // (This one and its neighbour have a mistake in their names.)
                (vec!["Kapital", "Capital", "Aland", "AAA", "3", "2.0", "5", "1"], [-12.0, 0.0]),
                // (So far from the place for its country's name that neither is in the other's way.)
                (vec!["Early", "Early", "Beeland", "BBB", "4", "0.6", "", ""], [19.0, 19.0]),
                // Nobody has counted who lives there.
                (vec!["Nowhere", "Nowhere", "Aland", "AAA", "5", "2.0", "", ""], [-13.0, 0.0]),
                // The typeface has all of its letters.
                (vec!["\u{d6}rby", "Orby", "Aland", "AAA", "", "2.0", "10", "0"], [-14.0, 0.0]),
            ],
            spots: vec![
                (vec!["Aland", "AAA", "AAA", "Admin-0 scale ranks", "0"], [-10.0, 1.0]),
                // (A line break behind it, as in one of the texts of the real file.)
                (vec!["Beland\n", "BBB", "BBB", "Admin-0 scale ranks", "0"], [11.0, 1.0]),
                // There is more room here, but nobody says how large this part of it is.
                (vec!["Beland", "BBB", "BBB", "Admin-0 scale ranks", ""], [10.0, 0.0]),
                // It is farther to the coast from here than from the other place, but close to the border.
                (vec!["Aland", "AAA", "AAA", "Admin-0 scale ranks", "0"], [-2.0, 1.0]),
            ],
            waters: BY_HAND
                .iter()
                .map(|(name, ..)| (vec![*name, "Shreds", "7.0", "9.0"], [30.0, 40.0]))
                .chain(RENAMED.iter().map(|(name, _)| (vec![*name, "Harbour", "7.0", "15.0"], [40.0, 50.0])))
                // (Nothing of them is where a part of them would count.)
                .chain(PARTS.iter().map(|(name, _)| (vec![*name, "Too large", "7.0", "9.0"], [30.0, 80.0])))
                .chain([(vec!["Sea", "Mare", "3.0", "9.0"], [30.0, 60.0]), (vec!["", "Mare", "3.0", "9.0"], [30.0, 70.0])])
                .collect(),
            missing: [0; 3],
            typeface: ('A'..='Z').chain('a'..='z').chain(['\u{d6}', ' ', DOT, '-', '.', 'á', 'é']).collect(),
        };
        let folder = Folder::new();
        let (names, letters) = files.make(&folder, &[]).unwrap();
        let of = |names: &Names, kind| {
            names.iter().filter(|name| name.kind == kind).map(|name| (name.text.to_string(), name.rank)).collect::<Vec<_>>()
        };
        // A level later than the table says, capitals first, and then the largest.
        let towns = [("Early", 6), ("Capital", 12), ("Zalla", 12), ("Port", 12), ("\u{d6}rby", 12), ("Nowhere", 12)];
        let towns = towns.map(|(text, rank)| (text.to_string(), rank));
        assert_eq!(of(&names, Kind::Town), towns);
        let countries = of(&names, Kind::Country);
        assert_eq!(countries.iter().map(|(text, _)| text.as_str()).collect::<Vec<_>>(), ["Aland", "Beland"]);
        assert!(names.iter().any(|name| name.text == "Beland" && name.place == place(1.0, 11.0)));
        // (It may have moved aside a little, for its towns are close.)
        assert!(names.iter().any(|name| name.text == "Aland" && name.place.lon() < -5 * Place::DEGREE));
        // The seas are seen when the table says, if there is room by then: the largest one first.
        let seas = of(&names, Kind::Sea);
        assert_eq!((seas.len(), &seas[0]), (BY_HAND.len() + RENAMED.len() + 1, &("Sea".to_string(), 12)));
        assert_eq!(
            [&seas[1], &seas[2]],
            [("South Pacific Ocean", 28), ("North Pacific Ocean", 28)].map(|(text, rank)| (text.to_string(), rank)).each_ref()
        );
        // And until the table says, if they do not fill a picture later.
        let until = |text: &str| names.iter().find(|name| name.text == text).unwrap().fills;
        assert_eq!([until("Sea"), until("South Pacific Ocean"), until("Curonian Lagoon")], [36, 36, 60]);
        // No letter that no name needs, as the O that Örby is written with elsewhere, and the mark of the towns.
        let mut needed: Vec<char> = "AlandBelandPortZallaCapitalEarlyNowhere\u{d6}rbySea".chars().chain([DOT]).collect();
        needed.extend(BY_HAND.iter().flat_map(|(name, ..)| name.chars()).chain(RENAMED.iter().flat_map(|(_, name)| name.chars())));
        needed.sort_unstable();
        needed.dedup();
        assert_eq!(letters, needed);

        assert_eq!(files.make(&folder, &["--check"]).unwrap().0, names);
        files.towns[0].0[0] = "Harbour";
        let why = files.make(&folder, &["--check"]).unwrap_err();
        assert!(why.contains("assets/places.names is not what is made of"), "{why}");
        files.towns[0].0[0] = "Port";
        assert_eq!(files.make(&folder, &["--check"]).unwrap().0, names, "it has written what it only had to check");
        // The same names in another typeface, where every letter is a little wider.
        let all = files.typeface.clone();
        files.typeface = format!("!{all}");
        let why = files.make(&folder, &["--check"]).unwrap_err();
        assert!(why.contains("assets/open_sans.letters is not what is made of"), "{why}");
        files.typeface = all.clone();
        assert!(files.make(&folder, &["--check"]).is_ok(), "it has written letters that it only had to check");

        // A row for every place, and of kinds that are known; letters for every name, and the mark.
        for (missing, said) in [
            ([1, 0, 0], "towns.shp: 6 places, and rows for 5"),
            ([0, 2, 0], "spots.shp: 4 places, and rows for 2"),
            ([0, 0, 1], "waters.shp: 41 areas, and rows for 40"),
        ] {
            files.missing = missing;
            let why = files.make(&folder, &[]).unwrap_err();
            assert!(why.ends_with(said), "{why}");
        }
        files.missing = [0; 3];
        for (without, said) in [("Z", "has no 'Z'"), ("l", "has no 'l'"), ("\u{2022}", "has no '\u{2022}'")] {
            files.typeface = all.replace(without, "");
            let why = files.make(&folder, &[]).unwrap_err();
            assert!(why.ends_with(said), "{why}");
        }
        files.typeface = all;
        files.towns[1].0[5] = "";
        assert!(files.make(&folder, &[]).unwrap_err().ends_with("a town that is never seen"));
        files.towns[1].0[5] = "2.0";
        // Somebody has corrected what is corrected here.
        for (row, column, right) in [(2, 0, "Capital"), (3, 2, "Beland")] {
            let wrong = std::mem::replace(&mut files.towns[row].0[column], right);
            assert!(files.make(&folder, &[]).is_err_and(|why| why.contains(wrong)), "{right}");
            files.towns[row].0[column] = wrong;
        }
        files.spots[1].0[3] = "Admin-0 parking lot";
        assert!(files.make(&folder, &[]).unwrap_err().ends_with("a place of a kind that is not known: \"Admin-0 parking lot\""));
        files.spots[1].0[3] = "Admin-0 scale ranks";
        // Every sea of which something is said by hand is in the table, and once.
        let (renamed, parts) = (BY_HAND.len(), BY_HAND.len() + RENAMED.len());
        let sea = parts + PARTS.len();
        let [first, last] = [files.waters[0].0[0], files.waters[renamed - 1].0[0]];
        for (i, other, missing) in [
            (0, "Another", first),
            (renamed - 1, "", last),
            (sea, last, last),
            (renamed, "Hangzhou", RENAMED[0].1),
            (sea, RENAMED[3].1, RENAMED[3].1),
            (parts, "Another", PARTS[0].0),
        ] {
            let before = std::mem::replace(&mut files.waters[i].0[0], other);
            let why = files.make(&folder, &[]).unwrap_err();
            assert!(why.ends_with(&format!("waters.shp has not one {missing}")), "{i}: {why}");
            files.waters[i].0[0] = before;
        }
        for column in [2, 3] {
            let before = std::mem::take(&mut files.waters[sea].0[column]);
            assert!(files.make(&folder, &[]).unwrap_err().ends_with("Sea: a sea that is never seen"));
            files.waters[sea].0[column] = before;
        }
        assert!(command(&folder.0, &["--check", "one.zip"]).is_err_and(|why| why.starts_with("usage: ")));
    }
}
