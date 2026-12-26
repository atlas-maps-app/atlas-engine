//! `cover --osm`: the same tiles out of OpenStreetMap: of one country, all of it out of this one source, and nothing beyond its border
//! (docs/DATA.md, section 4, says why).

use super::{LEVELS, PLACES, compared, proved, random, read, said, seen, told};
use atlas_assembler::buildings::Id;
use atlas_assembler::{ClassMap, Extract, Left, Shapes, Within, cover};
use atlas_gate::Cover;
use atlas_geo::Place;
use atlas_geo::cover::UNKNOWN;
use std::fs::{self, File};
use std::path::Path;
use std::time::Instant;

/// As much as one block of a file may take unpacked. (They have 32 MB at most.)
const LIMIT: usize = 64 << 20;
/// So many corners may all have that is wanted of a file. Switzerland has 23 million.
const CORNERS: usize = 35_000_000;
/// So many of the things that are left out are named, of each kind.
const NAMED: usize = 20;

const USAGE: &str = "usage: cargo run --release -p xtask -- cover --osm <FILE.osm.pbf> <--country XX|--box WEST,SOUTH,EAST,NORTH> \
                     [--levels N] <--to FILE|--of FILE|--measure>";

#[derive(Clone, Copy, Debug, PartialEq)]
enum What<'a> {
    /// A file is made.
    Make(&'a str),
    /// One that is there is judged.
    Judge(&'a str),
    /// It is said how much of the ground each class has.
    Measure,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Options<'a> {
    file: &'a str,
    within: Within<'a>,
    levels: u8,
    what: What<'a>,
}

/// What is asked for, or `None` if that cannot be made out.
fn options<'a>(args: &[&'a str]) -> Option<Options<'a>> {
    let (mut file, mut within, mut levels, mut what) = (None, None, None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let once = match *arg {
            "--osm" => file.replace(*args.next()?).is_none(),
            "--country" => within.replace(Within::Country(args.next()?)).is_none(),
            "--box" => within.replace(Within::Box(corners(args.next()?)?)).is_none(),
            "--levels" => levels.replace(args.next()?.parse().ok()?).is_none(),
            "--to" => what.replace(What::Make(args.next()?)).is_none(),
            "--of" => what.replace(What::Judge(args.next()?)).is_none(),
            "--measure" => what.replace(What::Measure).is_none(),
            _ => false,
        };
        if !once {
            return None;
        }
    }
    let options = Options { file: file?, within: within?, levels: levels.unwrap_or(LEVELS), what: what? };
    // (What is given away is one source for a whole country. Of a box one can only say how it is.)
    let is_whole = matches!(options.within, Within::Country(_)) || !matches!(options.what, What::Make(_));
    is_whole.then_some(options)
}

/// `7.5,45.9,7.9,46.1`: the south-west and the north-east.
fn corners(text: &str) -> Option<[Place; 2]> {
    let numbers = text.split(',').map(|number| number.parse().ok()).collect::<Option<Vec<f64>>>()?;
    let [west, south, east, north] = numbers[..] else { return None };
    (west < east && south < north).then_some([Place::from_degrees(south, west)?, Place::from_degrees(north, east)?])
}

/// The day on which so many seconds had passed since the beginning of 1970 (the calendar of today at all times).
fn day(seconds: i64) -> String {
    // Years begin with March here, so that a day more in February comes last. 400 of them have 146,097 days.
    let days = seconds.div_euclid(86_400) + 719_468;
    let (century4, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (day, month) = (day - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    format!("{:04}-{month:02}-{day:02}", 400 * century4 + year + i64::from(month < 3))
}

/// Whose data it is, under which licence, out of which file, and by what it was changed: the ODbL asks for the first three where somebody uses
/// it, and for the last one where he gives it away (4.2, 4.6). `sum` is the file's SHA-256.
fn notice(path: &str, sum: &str, as_of: Option<i64>, updates: Option<&str>) -> String {
    let as_of = as_of.map_or(String::new(), |seconds| format!(", as of {}", day(seconds)));
    // (Whoever made the file may have written anything there.)
    let is_address = |text: &&str| text.starts_with("https://") && text.len() <= 200 && text.bytes().all(|byte| byte.is_ascii_graphic());
    let updates = updates.filter(is_address).map_or(String::new(), |address| format!(", updates: {address}"));
    format!(
        "© OpenStreetMap contributors, https://www.openstreetmap.org/copyright \
         / Open Database License (ODbL) 1.0, https://opendatacommons.org/licenses/odbl/1-0/ \
         / made of {}{as_of}{updates}, SHA-256: {sum} \
         / by the assembler of version {}, https://github.com/atlas-maps-app/atlas-engine",
        super::name(Path::new(path)),
        env!("CARGO_PKG_VERSION")
    )
}

fn shapes(options: &Options) -> Result<Shapes, String> {
    let file = |e: std::io::Error| format!("{}: {e}", options.file);
    let mut open = File::open(options.file).map_err(file)?;
    let size = open.metadata().map_err(file)?.len();
    let mut read = |range, bytes: &mut Vec<u8>| {
        *bytes = read(&mut open, range)?;
        Ok(())
    };
    Shapes::new(Extract { size, limit: LIMIT, corners: CORNERS, read: &mut read }, options.within)
        .map_err(|why| format!("{}: {why}", options.file))
}

/// How many these are, and the names of the first ones, if there are any.
fn named(words: &str, all: &[Id]) -> Option<String> {
    let more = if all.len() > NAMED { format!(" and {} more", all.len() - NAMED) } else { String::new() };
    let first: Vec<String> = all.iter().take(NAMED).map(|id| format!("{id:?}")).collect();
    (!all.is_empty()).then(|| format!("{words}: {}: {}{more}", all.len(), first.join(", ")))
}

/// What is left out and why, and what is not followed.
fn left_out(shapes: &Shapes) -> Vec<String> {
    let of = |why: Left, words: &str| {
        let all: Vec<Id> = shapes.left.iter().filter(|(_, left)| *left == why).map(|(id, _)| *id).collect();
        named(&format!("left out, {words}"), &all)
    };
    let all = [
        of(Left::Open, "for its outline does not close"),
        of(Left::Missing, "for not all of it is in the file"),
        of(Left::NoWays, "for it has no way of its own"),
        of(Left::Empty, "for nothing is inside of its outline"),
    ];
    let nested = named("drawn by its own ways, but it has relations among its members, which are not followed", &shapes.nested);
    all.into_iter().flatten().chain(nested).collect()
}

pub fn command(args: &[&str]) -> Result<(), String> {
    let options = options(args).ok_or(USAGE)?;
    let name = |why: String| format!("cover: {why}");
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let start = Instant::now();
    let shapes = shapes(&options).map_err(name)?;
    let [count, corners] = shapes.count();
    println!(
        "cover: {count} areas with {corners} corners, read in {:.1} s; {} of them are somewhere else, and {} ways more are said by a relation too",
        start.elapsed().as_secs_f64(),
        shapes.outside,
        shapes.twice
    );
    left_out(&shapes).iter().for_each(|line| println!("cover: {line}"));
    let square_km = shapes.square_km(threads).map_err(name)?;
    let all: f64 = square_km.iter().sum();
    if all == 0.0 {
        return Err(name("there is no ground in that".into()));
    }
    let shares = square_km.map(|own| own / all);
    println!(
        "cover: {all:.0} square kilometres, {:.2} % of them have a class; %: {}",
        100.0 * (1.0 - shares[usize::from(UNKNOWN)]),
        told(&shares)
    );
    let file = match options.what {
        What::Measure => return Ok(()),
        What::Judge(file) => file,
        What::Make(file) => {
            let start = Instant::now();
            let part = |sheet: usize, _: usize| Ok(shapes.classes(sheet));
            let (per_degree, cells) = (Shapes::PER_DEGREE, Shapes::CELLS);
            let map = ClassMap { per_degree, cells, side: cells, sheets: shapes.sheets(), beyond: UNKNOWN, part: &part, threads };
            let sum = crate::apk::sum(Path::new(options.file)).map_err(name)?;
            let notice = notice(options.file, &sum, shapes.as_of, shapes.updates.as_deref());
            let (made, levels) = cover(&map, options.levels, &notice).map_err(name)?;
            for (number, level) in levels.iter().enumerate() {
                println!("cover: level {number}: {}", said(level));
            }
            println!("cover: {} bytes, made in {:.1} s on {threads} threads", made.len(), start.elapsed().as_secs_f64());
            proved(&made).map_err(name)?;
            fs::write(file, made).map_err(|e| name(format!("{file}: {e}")))?;
            println!("cover: wrote {file}");
            file
        }
    };
    let file = fs::read(file).map_err(|e| name(format!("{file}: {e}")))?;
    println!("cover: {}", proved(&file).map_err(name)?);
    let judged = judged(&shapes, &file, threads).map_err(name)?;
    judged.iter().for_each(|line| println!("cover: {line}"));
    Ok(())
}

/// Compares the class of every level with that of the shapes, at places that are spread evenly over the country. The shapes are asked
/// themselves there, and not the map that was made of them.
fn judged(shapes: &Shapes, file: &[u8], threads: usize) -> Result<Vec<String>, String> {
    let finest = Cover::whole(file).map_err(|refused| refused.to_string())?.levels() - 1;
    // Sheets are equally large in degrees, and none is without a piece of the country or of its border.
    let (sheets, degrees) = (shapes.sheets(), f64::from(Shapes::CELLS) / f64::from(Shapes::PER_DEGREE));
    let mut random = random();
    let mut some = || {
        let [x, y] = sheets[(random() * sheets.len() as f64) as usize].place.map(|before| (f64::from(before) + random()) * degrees);
        (Place::from_degrees(90.0 - y, x - 180.0), random())
    };
    let mut asked = Vec::with_capacity(PLACES);
    while asked.len() < PLACES {
        let before = asked.len();
        let places: Vec<_> = (0..PLACES).map(|_| some()).collect();
        let class = |(place, part): &(Option<Place>, f64)| {
            // A degree of longitude is shorter the farther north or south it is.
            let at = place.as_ref()?.geodetic(0.0);
            let class = if *part < at.lat.cos() { shapes.at((*place)?)? } else { return None };
            let (tile, inside) = seen(at.lon, at.lat, finest);
            Some((tile, inside, class))
        };
        std::thread::scope(|scope| {
            let of = places
                .chunks(PLACES.div_ceil(threads))
                .map(|places| scope.spawn(move || places.iter().filter_map(class).collect::<Vec<_>>()));
            let of: Vec<_> = of.collect();
            of.into_iter().for_each(|some| asked.extend(some.join().expect("a thread that asks the shapes")));
        });
        // (The smallest country of all, 0.5 square kilometres in up to four sheets of 23, has four times as many.)
        if asked.len() - before < PLACES / 1000 {
            return Err("it is too small to be judged".into());
        }
    }
    asked.truncate(PLACES);
    compared(file, asked, |class| class != UNKNOWN, "that have one")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::tests::Folder;
    use atlas_gate::{CoverWay, Covered};
    use atlas_geo::cover::{CROPS, TREES, WATER};
    use e2e::osm::{Map, Tags};

    /// So many hundredths of a degree east and north of 7 E, 46 N.
    fn place(x: f64, y: f64) -> Place {
        Place::from_degrees(46.0 + 0.01 * y, 7.0 + 0.01 * x).unwrap()
    }

    /// Two countries of 8 x 11 km, one to the east of the other: woods to the north-west of a slanting line and fields beyond, across both
    /// of them, and a lake in the first one. The strip in the south of each has nothing.
    fn two_countries() -> Map {
        let mut map = Map::default();
        let (forest, fields, lake): (Tags, Tags, Tags) = (&[("landuse", "forest")], &[("landuse", "farmland")], &[("natural", "water")]);
        map.ring(&[place(-5.0, 2.0), place(5.0, 2.0), place(25.0, 15.0), place(-5.0, 15.0)], forest);
        map.ring(&[place(5.0, 2.0), place(30.0, 2.0), place(30.0, 15.0), place(25.0, 15.0)], fields);
        map.ring(&[place(1.0, 5.0), place(3.0, 5.0), place(3.0, 8.0), place(1.0, 8.0)], lake);
        for (code, west) in [("AA", 0.0), ("BB", 10.0)] {
            let border = [place(west, 0.0), place(west + 10.0, 0.0), place(west + 10.0, 10.0), place(west, 10.0)];
            let way = map.ring(&border, &[]);
            map.relation(&[(way, "outer")], &[("boundary", "administrative"), ("admin_level", "2"), ("ISO3166-1", code)]);
        }
        map
    }

    impl Folder {
        fn extract(&self, map: &Map) -> String {
            fs::create_dir_all(&self.0).unwrap();
            let path = self.0.join("two-261226.osm.pbf");
            fs::write(&path, map.file()).unwrap();
            path.to_str().unwrap().to_string()
        }
    }

    #[test]
    fn a_country_is_made_of_its_shapes_and_judged_by_them() {
        let folder = Folder::new();
        let extract = folder.extract(&two_countries());
        let to = folder.0.join("aa.cover");
        let to = to.to_str().unwrap();
        command(&["--osm", &extract, "--country", "AA", "--to", to]).unwrap();
        let file = fs::read(to).unwrap();
        let cover = Cover::whole(&file).unwrap();
        // The sum is that of the extract, as the program says it with which others compare it.
        let sum = crate::apk::sum(Path::new(&extract)).unwrap();
        assert_eq!((cover.levels(), cover.notice()), (LEVELS, &notice("two-261226.osm.pbf", &sum, None, None)[..]));
        assert!(sum.len() == 64 && cover.notice().contains(&sum), "{}", cover.notice());
        // Nothing is known beyond the border, though the map goes on there.
        let mut way = CoverWay::new(&cover, &file);
        let mut at = |x: f64, y: f64| {
            let there = place(x, y).geodetic(0.0);
            let (tile, [x, y]) = seen(there.lon, there.lat, LEVELS - 1);
            match way.to(tile).unwrap() {
                Covered::All(class) => class,
                Covered::Cells(cells) => cells.at(x, y),
                Covered::Coarser(_) => UNKNOWN,
            }
        };
        let places = [at(0.5, 9.5), at(9.5, 2.5), at(2.0, 6.0), at(5.0, 1.0), at(-0.5, 9.5), at(10.5, 2.5), at(5.0, 10.5)];
        assert_eq!(places, [TREES, CROPS, WATER, UNKNOWN, UNKNOWN, UNKNOWN, UNKNOWN]);

        // The second country's file is that of another place, and one of a map where all is the other way round is wrong nearly everywhere.
        let options = |code| Options { file: &extract, within: Within::Country(code), levels: LEVELS, what: What::Measure };
        let own = shapes(&options("AA")).unwrap();
        let share = |lines: &[String], word: usize| -> f64 { lines[1].split(' ').nth(word).unwrap().parse().unwrap() };
        let right = judged(&own, &file, 2).unwrap();
        assert!(right[1].starts_with("level 11: the same class at ") && right.len() == 13, "{right:?}");
        // (A fifth of the ground has no class, and the lake has 6 of 100 parts: the places are spread evenly.)
        assert!(right[0].starts_with("at 1000000 places the map has, in %: unknown 20.") && right[0].contains(", water 6."), "{right:?}");
        assert!(share(&right, 6) > 99.0 && share(&right, 12) > 99.0, "{right:?}");
        let other = judged(&shapes(&options("BB")).unwrap(), &file, 2).unwrap();
        assert!((15.0..25.0).contains(&share(&other, 6)) && share(&other, 12) < 0.5, "{other:?}");
        // As a command: one that is there is judged, and one that is not is not.
        command(&["--osm", &extract, "--country", "AA", "--of", to]).unwrap();
        command(&["--osm", &extract, "--box", "7,46,7.05,46.1", "--measure"]).unwrap();
        // A box between two rows of cells has no ground, and one of a few of them is hardly ever met.
        let box_of = |corners: &str| command(&["--osm", &extract, "--box", corners, "--of", to]).unwrap_err();
        assert_eq!(box_of("7.05,46.05,7.06,46.0500001"), "cover: there is no ground in that");
        assert_eq!(box_of("7.05,46.05,7.0501,46.0501"), "cover: it is too small to be judged");
        assert!(
            command(&["--osm", &extract, "--country", "AA", "--of", "nowhere.cover"]).unwrap_err().starts_with("cover: nowhere.cover: ")
        );
    }

    #[test]
    fn nothing_is_written_of_what_is_no_country() {
        let folder = Folder::new();
        let extract = folder.extract(&two_countries());
        let to = folder.0.join("cc.cover");
        let why = command(&["--osm", &extract, "--country", "CC", "--to", to.to_str().unwrap()]).unwrap_err();
        assert!(
            why.starts_with("cover: ") && why.ends_with("two-261226.osm.pbf: nothing in the file says that it is the border of CC"),
            "{why}"
        );
        assert!(!to.exists());
    }

    #[test]
    fn what_is_left_out_is_named() {
        let folder = Folder::new();
        let mut map = two_countries();
        for i in 0..25 {
            let row = map.row(&[place(0.0, 0.0), place(1.0, 0.0), place(1.0, 1.0)]);
            map.way(&row, &[("natural", "wood")]);
            if i == 7 {
                map.relation(&[(4711, "outer")], &[("type", "multipolygon"), ("natural", "wood")]);
            }
        }
        map.relation(&[], &[("type", "multipolygon"), ("natural", "wood")]);
        let way = map.ring(&[place(0.0, 0.0), place(1.0, 0.0), place(1.0, 1.0)], &[]);
        let members = [(Id::Way(way), "outer"), (Id::Relation(3), "inner")];
        map.whole(&members, &[("type", "multipolygon"), ("natural", "wood")]);
        let extract = folder.extract(&map);
        let options = Options { file: &extract, within: Within::Country("AA"), levels: 1, what: What::Measure };
        let ways: Vec<String> = (6..26).map(|id| format!("Way({id})")).collect();
        let expected = [
            format!("left out, for its outline does not close: 25: {} and 5 more", ways.join(", ")),
            "left out, for not all of it is in the file: 1: Relation(3)".to_string(),
            "left out, for it has no way of its own: 1: Relation(4)".to_string(),
            "drawn by its own ways, but it has relations among its members, which are not followed: 1: Relation(5)".to_string(),
        ];
        assert_eq!(left_out(&shapes(&options).unwrap()), expected);
    }

    #[test]
    fn whose_data_it_is_and_of_which_day() {
        for (seconds, expected) in [
            (0, "1970-01-01"),
            (-1, "1969-12-31"),
            (951_782_400, "2000-02-29"),
            (951_868_800, "2000-03-01"),
            (1_798_060_887, "2026-12-23"),
            (1_798_761_599, "2026-12-31"),
            (4_107_542_399, "2100-02-28"),
            (4_107_542_400, "2100-03-01"),
            (13_574_563_200, "2400-02-29"),
        ] {
            assert_eq!(day(seconds), expected);
        }
        // What docs/DATA.md promises (2.7 and 4). It is a text of one line in the file, and no folder of somebody is in it.
        let sum = "23765f58e0e4c62600f4264efe5b93a26cecafdc683c9ae6bf68b59445b59c36";
        let updates = "https://download.example.org/luxembourg/updates";
        let all = notice("/a/folder/of/mine/luxembourg-261223.osm.pbf", sum, Some(1_798_060_887), Some(updates));
        let parts: Vec<&str> = all.split(" / ").collect();
        let expected = [
            "© OpenStreetMap contributors, https://www.openstreetmap.org/copyright",
            "Open Database License (ODbL) 1.0, https://opendatacommons.org/licenses/odbl/1-0/",
            &format!("made of luxembourg-261223.osm.pbf, as of 2026-12-23, updates: {updates}, SHA-256: {sum}"),
            &format!("by the assembler of version {}, https://github.com/atlas-maps-app/atlas-engine", env!("CARGO_PKG_VERSION")),
        ];
        assert_eq!(parts, expected);
        assert!(all.len() < 500 && !all.contains(char::is_control), "{all}");
        // What is not known is not there, nor what is no address, whatever it is.
        let long = format!("https://{}", "a".repeat(200));
        for updates in [None, Some(""), Some("ftp://a"), Some("https://a b"), Some("https://a\nb"), Some("https://ä"), Some(&long)] {
            assert_eq!(notice("a.osm.pbf", sum, None, updates).split(" / ").nth(2).unwrap(), format!("made of a.osm.pbf, SHA-256: {sum}"));
        }
    }

    #[test]
    fn what_is_asked_for_is_understood_or_said_to_be_wrong() {
        let made = Options { file: "a.osm.pbf", within: Within::Country("LU"), levels: 12, what: What::Make("x.cover") };
        assert_eq!(options(&["--osm", "a.osm.pbf", "--country", "LU", "--to", "x.cover"]), Some(made));
        let corners = [(45.9, -7.5), (46.1, 7.9)].map(|(lat, lon)| Place::from_degrees(lat, lon).unwrap());
        let judged = Options { file: "a.osm.pbf", within: Within::Box(corners), levels: 9, what: What::Judge("x.cover") };
        assert_eq!(options(&["--of", "x.cover", "--levels", "9", "--box", "-7.5,45.9,7.9,46.1", "--osm", "a.osm.pbf"]), Some(judged));
        let measured = Options { what: What::Measure, levels: 12, ..judged };
        assert_eq!(options(&["--osm", "a.osm.pbf", "--box", "-7.5,45.9,7.9,46.1", "--measure"]), Some(measured));
        for wrong in [
            &["--osm"][..],
            &["--osm", "a", "--to", "x"],
            &["--osm", "a", "--country", "LU"],
            &["--country", "LU", "--to", "x", "--osm"],
            &["--osm", "a", "--country", "LU", "--to", "x", "--of", "x"],
            &["--osm", "a", "--osm", "b", "--country", "LU", "--to", "x"],
            &["--osm", "a", "--country", "LU", "--box", "1,2,3,4", "--measure"],
            &["--osm", "a", "--country", "LU", "--to", "x", "b"],
            &["--osm", "a", "--country", "LU", "--levels", "many", "--to", "x"],
            // A piece of a country is measured, and not made.
            &["--osm", "a", "--box", "1,2,3,4", "--to", "x"],
            &["--osm", "a", "--box", "1,2,3", "--measure"],
            &["--osm", "a", "--box", "3,2,1,4", "--measure"],
            &["--osm", "a", "--box", "1,4,3,2", "--measure"],
            &["--osm", "a", "--box", "1,2,3,91", "--measure"],
            &["--osm", "a", "--box", "1,2,3,NaN", "--measure"],
        ] {
            assert_eq!(options(wrong), None, "{wrong:?}");
            assert_eq!(command(wrong).unwrap_err(), USAGE);
        }
    }
}
