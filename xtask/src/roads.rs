//! `roads`: makes the roads out of Natural Earth's file. They do not come with the program: the file is
//! written where the caller wants it.

use crate::areas::unpacked;
use crate::lines::{To, make};
use atlas_assembler::Kind;
use atlas_geo::strokes::{ROADS_FROM, road_rank, road_seen_from};
use atlas_geo::{Lines, geodetic_to_ecef};
use std::path::Path;

/// The levels of the maps that are usual on the web on which a road may begin to be seen, from the first to
/// the last. (A file has quarters of a level, from `ROADS_FROM` on, which is the third.)
const SEEN: [u8; 2] = [ROADS_FROM / 4, 10];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// What is for cars alone.
    Motorway,
    Road,
}

const CLASSES: [(Class, &str); 2] = [(Class::Motorway, "motorways"), (Class::Road, "other roads")];

/// What the table that comes with the roads says of one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Road {
    class: Class,
    /// On which of those levels it begins to be seen.
    zoom: f64,
}

/// The names of the columns that say it.
const COLUMNS: ([&str; 1], [&str; 2]) = (["type"], ["expressway", "min_zoom"]);

/// `None` for what is no road. (Ferries are to come: they are dashes, and there is no look for them yet.)
fn road(kind: &str, numbers: [Option<f64>; 2]) -> Result<Option<Road>, String> {
    let [is_fast, zoom] = numbers.map(|number| number.unwrap_or(f64::NAN));
    let class = match kind {
        // What else is said here holds for Europe and North America only. Everywhere else a small road is
        // "Unknown", and "Road" is the name of two ranks. `expressway` means the same on all continents.
        "Major Highway" | "Secondary Highway" | "Road" | "Bypass" | "Unknown" if is_fast == 1.0 => Class::Motorway,
        "Major Highway" | "Secondary Highway" | "Road" | "Bypass" | "Unknown" if is_fast == 0.0 => Class::Road,
        "Beltway" => Class::Motorway,
        "Ferry Route" | "Ferry, seasonal" | "Track" => return Ok(None),
        _ => return Err(format!("a road of a kind that is not known: {kind:?}, {is_fast}")),
    };
    if !(f64::from(SEEN[0])..=f64::from(SEEN[1])).contains(&zoom) {
        return Err(format!("a road that begins to be seen on level {zoom}"));
    }
    Ok(Some(Road { class, zoom }))
}

impl Road {
    /// The same in quarters of a level, which is what a file has.
    fn quarters(&self) -> u8 {
        (4.0 * self.zoom).round() as u8
    }

    fn kind(&self) -> Kind {
        Kind { rank: road_rank(self.quarters(), self.class == Class::Motorway), dashed: false }
    }
}

/// How long a line is, in kilometres. (The table says that, too, and is wrong by more than 2% for half of
/// all.)
fn km(lines: &Lines, line: usize) -> f64 {
    let long = |two: &[atlas_geo::Place]| {
        let [a, b] = [0, 1].map(|i| geodetic_to_ecef(two[i].geodetic(0.0)));
        (b - a).length() / 1000.0
    };
    lines.courses_of(line).flat_map(|places| places.windows(2)).map(long).sum()
}

pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
    let (check, files) = match options {
        ["--check", files @ ..] => (true, files),
        files => (false, files),
    };
    let [archive, file] = files else { return Err(usage()) };
    if files.iter().any(|file| file.starts_with("--")) {
        return Err(usage());
    }
    let (shapes, bytes) = unpacked("roads", Path::new(archive), "shp")?;
    let lines = atlas_gate::shapefile_lines(&bytes).map_err(|refused| format!("roads: {shapes} is refused: {refused}"))?;
    println!("roads: {shapes}: {} lines, {} courses, {} places", lines.len(), lines.courses().len(), lines.places().len());
    let (table, bytes) = unpacked("roads", Path::new(archive), "dbf")?;
    let rows = atlas_gate::table(&bytes, COLUMNS.0, COLUMNS.1).map_err(|refused| format!("roads: {table} is refused: {refused}"))?;
    let roads = rows.iter().map(|row| road(row.texts[0], row.numbers)).collect::<Result<Vec<_>, String>>();
    let roads = roads.map_err(|why| format!("roads: {table}: {why}"))?;
    let kinds: Vec<Option<Kind>> = roads.iter().map(|road| Some(road.as_ref()?.kind())).collect();
    // (This sees to it that there are as many roads as lines.)
    make(root, "roads", &lines, &kinds, road_seen_from, To { file, check, archive })?;
    say(&lines, &roads);
    Ok(())
}

fn usage() -> String {
    "usage: cargo run -p xtask -- roads [--check] <ne_10m_roads.zip> <FILE>".to_string()
}

/// How much is seen on which level.
fn say(lines: &Lines, roads: &[Option<Road>]) {
    let mut seen = [[0.0; CLASSES.len()]; SEEN[1] as usize + 1];
    for (line, road) in roads.iter().enumerate() {
        let Some(road) = road else { continue };
        let km = km(lines, line);
        seen.iter_mut().skip(road.quarters().div_ceil(4).into()).for_each(|seen| seen[road.class as usize] += km);
    }
    for (level, seen) in seen.iter().enumerate().skip(SEEN[0].into()) {
        let said: Vec<String> = CLASSES.iter().map(|(class, name)| format!("{:.0} km of {name}", seen[*class as usize])).collect();
        println!("roads: up to level {level}: {}", said.join(", "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::tests::{Folder, archive};
    use crate::lines::tests::{Line, shapefile};
    use std::collections::BTreeSet;
    use std::fs;

    const TYPES: [&str; 5] = ["Major Highway", "Secondary Highway", "Road", "Bypass", "Unknown"];

    #[test]
    fn a_road_is_what_its_table_says_or_none() {
        let is = |class, zoom| Ok(Some(Road { class, zoom }));
        for kind in TYPES {
            assert_eq!(road(kind, [Some(1.0), Some(3.0)]), is(Class::Motorway, 3.0), "{kind}");
            assert_eq!(road(kind, [Some(0.0), Some(7.1)]), is(Class::Road, 7.1), "{kind}");
            // Nobody has said whether it is for cars alone.
            assert!(road(kind, [None, Some(3.0)]).is_err_and(|why| why.contains("not known")), "{kind}");
        }
        assert_eq!(road("Beltway", [Some(0.0), Some(5.0)]), is(Class::Motorway, 5.0));
        for kind in ["Ferry Route", "Ferry, seasonal", "Track"] {
            assert_eq!(road(kind, [Some(0.0), Some(7.7)]), Ok(None), "{kind}");
        }
        for kind in ["", "road", "River", "Path"] {
            assert_eq!(road(kind, [Some(0.0); 2]), Err(format!("a road of a kind that is not known: {kind:?}, 0")));
        }
        for zoom in [Some(2.9), Some(10.1), Some(-3.0), Some(f64::INFINITY), None] {
            assert!(road("Road", [Some(0.0), zoom]).is_err_and(|why| why.contains("begins to be seen on level")), "{zoom:?}");
        }
    }

    /// Quarters of a level, from the third to the tenth.
    #[test]
    fn a_road_begins_on_the_level_that_the_table_says() {
        for (zoom, quarters) in [(3.0, 12), (4.0, 16), (7.0, 28), (7.1, 28), (7.5, 30), (7.6, 30), (7.7, 31), (10.0, 40)] {
            for (class, is_motorway) in [(Class::Road, false), (Class::Motorway, true)] {
                assert_eq!(Road { class, zoom }.kind(), Kind { rank: road_rank(quarters, is_motorway), dashed: false }, "{class:?} {zoom}");
            }
        }
    }

    /// What roads are: 20 characters, and two numbers of 6.
    fn table(roads: &[(&str, [&str; 2])]) -> Vec<u8> {
        let mut out = vec![3, 126, 12, 24];
        out.extend((roads.len() as u32).to_le_bytes());
        out.extend([32 + 3 * 32 + 1, 1 + 20 + 2 * 6].map(u16::to_le_bytes).concat());
        out.extend([0; 20]);
        let texts = COLUMNS.0.iter().map(|name| (name, b'C', 20));
        for (name, kind, width) in texts.chain(COLUMNS.1.iter().map(|name| (name, b'N', 6))) {
            let mut field = [0; 32];
            field[..name.len()].copy_from_slice(name.as_bytes());
            (field[11], field[16]) = (kind, width);
            out.extend(field);
        }
        out.push(13);
        out.extend(roads.iter().flat_map(|(kind, [fast, zoom])| format!(" {kind:<20}{fast:>6}{zoom:>6}").into_bytes()));
        out.push(26);
        out
    }

    /// Two roads, a motorway, and a line that is none.
    #[test]
    fn roads_are_made_as_the_table_says() {
        let folder = Folder::new();
        let map = folder.0.join("ne_10m_roads.zip");
        fs::create_dir_all(&folder.0).unwrap();
        let lines: [Line; 4] = [
            (&[[10.0, 1.0], [13.0, 1.0]], "", ""),
            (&[[11.0, 1.36], [12.0, 1.36]], "", ""),
            (&[[10.0, 2.0], [13.0, 2.0]], "", ""),
            (&[[20.0, 1.0], [21.0, 1.0]], "", ""),
        ];
        let kinds = [("Road", ["0", "5.0"]), ("Unknown", ["0", "6.0"]), ("Track", ["0", "3.0"]), ("Road", ["1", "7.6"])];
        let write = |kinds: &[(&str, [&str; 2])]| {
            fs::write(&map, archive(&[("ne_10m_roads.shp", &shapefile(&lines)), ("ne_10m_roads.dbf", &table(kinds))])).unwrap()
        };
        let (from, out) = (map.to_str().unwrap(), folder.0.join("roads.strokes"));
        let run = |options: &[&str]| command(&folder.0, &[options, &[from, out.to_str().unwrap()]].concat());
        write(&kinds);
        assert!(run(&["--check"]).is_err(), "there is no file yet");
        run(&[]).unwrap();
        let strokes = atlas_gate::strokes(&fs::read(&out).unwrap(), 1 << 20).unwrap();
        let pieces = || 0..strokes.pieces().len();
        assert!(pieces().all(|i| strokes.dashes(i) == 0));
        let ranks: BTreeSet<u8> = pieces().flat_map(|i| strokes.of(i).map(|stroke| stroke.rank)).collect();
        assert_eq!(ranks, [road_rank(20, false), road_rank(24, false), road_rank(30, true)].into());
        run(&["--check"]).unwrap();

        write(&[("Road", ["1", "5.0"]), kinds[1], kinds[2], kinds[3]]);
        assert!(run(&["--check"]).is_err_and(|why| why.contains("is not what is made of")));
        // As many rows as there are lines, and no others.
        write(&kinds[..3]);
        assert_eq!(run(&[]), Err("roads: 4 lines, and kinds for 3".to_string()));
        write(&[&kinds[..], &kinds[..1]].concat());
        assert_eq!(run(&[]), Err("roads: 4 lines, and kinds for 5".to_string()));
        for wrong in [&["--check"][..], &["a.zip"], &["--fast", "a.zip", "b"], &["a.zip", "--check", "b"], &["a.zip", "b", "c"]] {
            assert_eq!(command(&folder.0, wrong), Err(usage()), "{wrong:?}");
        }
    }
}
