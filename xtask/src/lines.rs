//! `rivers` and `borders`: make the lines that the engine draws out of Natural Earth's files.

use crate::areas::{LEVELS, ship, unpacked};
use atlas_assembler::Kind;
use atlas_geo::Lines;
use atlas_geo::strokes::seen_from;
use std::path::Path;

/// How a line is drawn, or that it is not, as the table that comes with the lines says. `zoom`: on
/// which level of the maps that are usual on the web they should begin to be seen.
fn kind(name: &str, class: &str, zoom: Option<f64>) -> Result<Option<Kind>, String> {
    let dashed = match (name, class) {
        ("rivers", "River" | "Canal" | "Lake Centerline") => false,
        ("rivers", "River (Intermittent)") => true,
        ("borders", "International boundary (verify)") => false,
        // Where two countries do not agree, or have not said, where it is.
        ("borders", "Disputed (please verify)" | "Indefinite (please verify)" | "Line of control (please verify)") => true,
        ("borders", "Indeterminant frontier" | "Unrecognized") => true,
        // Zones and leased land on one side of a border.
        ("borders", "Overlay limit" | "Lease limit") => return Ok(None),
        _ => return Err(format!("a line of a kind that is not known: {class:?}")),
    };
    // One border has none: 4 km around an island in a river. The other part of it has 0, as most have.
    let zoom = zoom.unwrap_or(0.0);
    if !(0.0..=15.5).contains(&zoom) {
        return Err(format!("a line that should be seen from level {zoom} on"));
    }
    Ok(Some(Kind { rank: (4.0 * zoom).round() as u8, dashed }))
}

pub fn command(root: &Path, name: &str, options: &[&str]) -> Result<(), String> {
    let (usage, columns) = match name {
        "rivers" => ("ne_10m_rivers_lake_centerlines.zip", ["featurecla", "min_zoom"]),
        _ => ("ne_10m_admin_0_boundary_lines_land.zip", ["FEATURECLA", "MIN_ZOOM"]),
    };
    let check = options.first() == Some(&"--check");
    let [archive] = options[usize::from(check)..] else {
        return Err(format!("usage: cargo run -p xtask -- {name} [--check] <{usage}>"));
    };
    let (shapes, file) = unpacked(name, Path::new(archive), "shp")?;
    let lines = atlas_gate::shapefile_lines(&file).map_err(|refused| format!("{name}: {shapes} is refused: {refused}"))?;
    println!("{name}: {shapes}: {} lines, {} courses, {} places", lines.len(), lines.courses().len(), lines.places().len());
    let (table, file) = unpacked(name, Path::new(archive), "dbf")?;
    let rows = atlas_gate::table(&file, [columns[0]], [columns[1]]).map_err(|refused| format!("{name}: {table} is refused: {refused}"))?;
    let kinds = rows.iter().map(|row| kind(name, row.texts[0], row.numbers[0])).collect::<Result<Vec<_>, String>>();
    let kinds = kinds.map_err(|why| format!("{name}: {table}: {why}"))?;
    make(root, name, &lines, &kinds, seen_from, To { file: &format!("assets/{name}.strokes"), check, archive })
}

/// From when on a line of a rank is seen.
pub type Seen = fn(u8) -> f64;

/// Where strokes are written to, or if `check` what has to be there. And what they are made of.
pub struct To<'a> {
    pub file: &'a str,
    pub check: bool,
    pub archive: &'a str,
}

/// Makes the strokes of lines, says what they are, and writes them.
pub fn make(root: &Path, name: &str, lines: &Lines, kinds: &[Option<Kind>], from: Seen, to: To) -> Result<(), String> {
    let strokes = atlas_assembler::strokes_seen(lines, kinds, LEVELS, from).map_err(|why| format!("{name}: {why}"))?;
    let file = atlas_assembler::write_strokes(&strokes);

    let dashed = kinds.iter().flatten().filter(|kind| kind.dashed).count();
    println!("{name}: {} are drawn, {dashed} of them dashed", kinds.iter().flatten().count());
    for level in 0..LEVELS {
        let (mut pieces, mut with, mut count, mut corners) = (0, 0, 0, 0);
        for (i, _) in strokes.pieces().iter().enumerate().filter(|(_, piece)| piece.tile.level == level) {
            pieces += 1;
            with += usize::from(strokes.of(i).len() > 0);
            count += strokes.of(i).len();
            corners += strokes.of(i).map(|stroke| stroke.corners.len()).sum::<usize>();
        }
        println!("{name}: level {level}: {pieces} pieces, {with} with {count} strokes of {corners} corners");
    }
    let memory = strokes.size().bytes().unwrap_or(usize::MAX);
    println!("{name}: {memory} bytes in memory");
    // Nothing that the engine would not take.
    if atlas_gate::strokes(&file, memory).map_err(|refused| format!("{name}: what was made is refused: {refused}"))? != strokes {
        return Err(format!("{name}: what was written is not what is read"));
    }
    ship(root, name, to.file, &file, to.check, &[to.archive])
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::areas::tests::{Folder, archive};
    use atlas_geo::strokes::Strokes;
    use std::fs;

    #[test]
    fn a_line_is_drawn_as_its_table_says_or_not_at_all() {
        let solid = |rank| Ok(Some(Kind { rank, dashed: false }));
        let dashed = |rank| Ok(Some(Kind { rank, dashed: true }));
        for class in ["River", "Canal", "Lake Centerline"] {
            assert_eq!(kind("rivers", class, Some(2.1)), solid(8), "{class}");
        }
        assert_eq!(kind("rivers", "River (Intermittent)", Some(6.0)), dashed(24));
        assert_eq!(kind("rivers", "River", Some(2.2)), solid(9), "the nearest");
        assert_eq!(kind("borders", "International boundary (verify)", Some(0.0)), solid(0));
        for class in ["Disputed", "Indefinite", "Line of control"] {
            assert_eq!(kind("borders", &format!("{class} (please verify)"), Some(3.6)), dashed(14), "{class}");
        }
        for class in ["Indeterminant frontier", "Unrecognized"] {
            assert_eq!(kind("borders", class, None), dashed(0), "{class}, and nobody says from when on");
        }
        for class in ["Overlay limit", "Lease limit"] {
            assert_eq!(kind("borders", class, Some(6.0)), Ok(None), "{class}");
        }
        // As far as there are ranks.
        assert_eq!(kind("rivers", "River", Some(15.5)), solid(62));
        for zoom in [-0.1, 15.6, f64::NAN, f64::INFINITY] {
            assert!(kind("rivers", "River", Some(zoom)).is_err_and(|why| why.contains("a line that should be seen from level")), "{zoom}");
        }
        // What nobody has thought of, and what belongs to the other file.
        for (name, class) in [("rivers", "Aqueduct"), ("rivers", "river"), ("rivers", ""), ("borders", "River"), ("rivers", "Unrecognized")]
        {
            assert_eq!(kind(name, class, Some(1.0)), Err(format!("a line of a kind that is not known: {class:?}")));
        }
    }

    /// A line of one course, longitude first in degrees, what it is and from when on it is seen.
    pub type Line<'a> = (&'a [[f64; 2]], &'a str, &'a str);

    pub fn shapefile(lines: &[Line]) -> Vec<u8> {
        let shape = |(i, (course, ..)): (usize, &Line)| {
            let words = 24 + 8 * course.len() as u32;
            let mut out = [i as u32 + 1, words].map(u32::to_be_bytes).concat();
            out.extend(3u32.to_le_bytes());
            out.extend([0; 32]);
            out.extend([1, course.len() as u32, 0].map(u32::to_le_bytes).concat());
            out.extend(course.iter().flatten().flat_map(|at| at.to_le_bytes()));
            out
        };
        let shapes: Vec<u8> = lines.iter().enumerate().flat_map(shape).collect();
        let mut out = 9994u32.to_be_bytes().to_vec();
        out.extend([0; 20]);
        out.extend((50 + shapes.len() as u32 / 2).to_be_bytes());
        out.extend([1000u32, 3].map(u32::to_le_bytes).concat());
        out.extend([0; 64]);
        out.extend(shapes);
        out
    }

    /// The table with what they are, 40 characters, and from when on they are seen, 8.
    fn table(columns: [&str; 2], lines: &[Line]) -> Vec<u8> {
        let mut out = vec![3, 126, 12, 23];
        out.extend((lines.len() as u32).to_le_bytes());
        out.extend([32 + 2 * 32 + 1, 1 + 40 + 8].map(u16::to_le_bytes).concat());
        out.extend([0; 20]);
        for (name, kind, width) in [(columns[0], b'C', 40), (columns[1], b'N', 8)] {
            let mut field = [0; 32];
            field[..name.len()].copy_from_slice(name.as_bytes());
            (field[11], field[16]) = (kind, width);
            out.extend(field);
        }
        out.push(13);
        out.extend(lines.iter().flat_map(|(_, class, zoom)| format!(" {class:<40}{zoom:>8}").into_bytes()));
        out.push(26);
        out
    }

    /// Makes the borders of a map, or `--check`s them.
    fn borders(folder: &Folder, options: &[&str], shapes: &[u8], table: &[u8]) -> Result<Strokes, String> {
        let name = "ne_10m_admin_0_boundary_lines_land";
        let map = folder.0.join(format!("{name}.zip"));
        fs::create_dir_all(&folder.0).unwrap();
        fs::write(&map, archive(&[(&format!("{name}.shp"), shapes), (&format!("{name}.dbf"), table)])).unwrap();
        command(&folder.0, "borders", &[options, &[map.to_str().unwrap()]].concat())?;
        let made = fs::read(folder.0.join("assets/borders.strokes")).unwrap();
        Ok(atlas_gate::strokes(&made, 1 << 20).unwrap())
    }

    #[test]
    fn what_is_made_of_lines_is_proved_to_be_made_of_them() {
        const NAMES: [&str; 2] = ["FEATURECLA", "MIN_ZOOM"];
        const SOLID: &str = "International boundary (verify)";
        let lines: [Line; 4] = [
            (&[[10.0, 10.0], [12.0, 11.0]], SOLID, "0.0"),
            (&[[20.0, 10.0], [22.0, 11.0]], "Disputed (please verify)", "2.0"),
            // Not drawn.
            (&[[30.0, 10.0], [32.0, 11.0]], "Lease limit", "0.0"),
            // Goes on where the first one ends.
            (&[[12.0, 11.0], [12.0, 13.0]], SOLID, "****"),
        ];
        let folder = Folder::new();
        let (shapes, rows) = (shapefile(&lines), table(NAMES, &lines));
        let made = borders(&folder, &[], &shapes, &rows).unwrap();
        // The first face is all there is of them. (On its first level the second line is seen: from 39 km
        // for a pixel on.) A border, and the dashes of the other.
        let ranks: Vec<u8> = made.of(0).map(|stroke| stroke.rank).collect();
        assert!(ranks.len() > 1 && ranks[0] == 0 && ranks[1..].iter().all(|rank| *rank == 8), "{ranks:?}");
        assert_eq!(made.dashes(0), ranks.len() - 1);
        assert_eq!(made.levels(), LEVELS);

        assert_eq!(borders(&folder, &["--check"], &shapes, &rows), Ok(made.clone()));
        let mut other = lines;
        other[0].0 = &[[10.0, 10.0], [12.0, 11.5]];
        let why = borders(&folder, &["--check"], &shapefile(&other), &rows).unwrap_err();
        assert!(why.contains("assets/borders.strokes is not what is made of"), "{why}");
        // Nor does it write then.
        assert_eq!(borders(&folder, &["--check"], &shapes, &rows), Ok(made.clone()));

        // A row for every line, and nothing that nobody knows.
        assert_eq!(borders(&folder, &[], &shapes, &table(NAMES, &lines[..3])).unwrap_err(), "borders: 4 lines, and kinds for 3");
        other[2].1 = "Fence";
        let why = borders(&folder, &[], &shapes, &table(NAMES, &other)).unwrap_err();
        assert!(why.ends_with("a line of a kind that is not known: \"Fence\""), "{why}");
        let why = borders(&folder, &[], &shapes, &table(["featurecla", "min_zoom"], &lines)).unwrap_err();
        assert!(why.contains("ne_10m_admin_0_boundary_lines_land.dbf is refused"), "{why}");
        // What is there is still what was made at first.
        assert_eq!(borders(&folder, &["--check"], &shapes, &rows), Ok(made));
        assert!(command(&folder.0, "rivers", &[]).is_err_and(|why| why.starts_with("usage: ")));
    }
}
