//! `stars`: make the stars that the engine draws out of the list that Sky Map (Stardroid) is made with.

use crate::areas::ship;
use atlas_geo::stars::MAX_STARS;
use std::fs;
use std::path::Path;

pub fn command(root: &Path, options: &[&str]) -> Result<(), String> {
    let check = options.first() == Some(&"--check");
    let [list] = options[usize::from(check)..] else {
        return Err("usage: cargo run -p xtask -- stars [--check] <stars.csv>".into());
    };
    let text = fs::read(list).map_err(|e| format!("stars: {list}: {e}"))?;
    let found = atlas_gate::star_list(&text).map_err(|refused| format!("stars: {list} is refused: {refused}"))?;
    let stars = atlas_assembler::stars(&found);
    let count = |is: fn(&atlas_geo::stars::Star) -> bool| found.iter().filter(|star| is(star)).count();
    println!(
        "stars: {} in the list, {} of them without a colour, {} with a rough place",
        found.len(),
        count(|star| star.index.is_none()),
        count(|star| star.rough)
    );
    println!("stars: {} to the eye", stars.len());
    let file = atlas_assembler::write_stars(&stars).map_err(|why| format!("stars: {why}"))?;
    // Nothing that the engine would not take.
    atlas_gate::stars(&file, 16 * MAX_STARS).map_err(|refused| format!("stars: what was made is refused: {refused}"))?;
    ship(root, "stars", "assets/stars.lights", &file, check, &[list])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::tests::Folder;

    const HEAD: &str = "id,ra_deg,dec_deg,magnitude,names,bv\n";
    const SIRIUS: &str = "star/sirius,101.28708,-16.71611,-1.44,Sirius|Dog Star,0.00\n";
    const FAINT: &str = "star/a,10.00000,20.00000,6.00,,\n";

    /// Makes what ships of a list of these lines, or `--check`s it.
    fn made(folder: &Folder, options: &[&str], lines: &[&str]) -> Result<Vec<u8>, String> {
        let list = folder.0.join("stars.csv");
        fs::create_dir_all(&folder.0).unwrap();
        fs::write(&list, lines.concat()).unwrap();
        command(&folder.0, &[options, &[list.to_str().unwrap()]].concat())?;
        Ok(fs::read(folder.0.join("assets/stars.lights")).unwrap())
    }

    #[test]
    fn what_is_made_of_a_list_of_stars_is_proved_to_be_made_of_it() {
        let folder = Folder::new();
        let file = made(&folder, &[], &[HEAD, FAINT, SIRIUS]).unwrap();
        let stars = atlas_gate::stars(&file, 32).unwrap();
        assert_eq!(stars.count(), 2);
        // The brightest first: of two of them so much light, and of three times as much one.
        let light = |magnitude: f64| 10f64.powf(-0.4 * (magnitude + 26.74));
        assert_eq!([-1.4, 5.9, 6.1].map(|magnitude| stars.brighter_than(light(magnitude))), [1, 1, 2]);

        // As far as nobody sees the difference it is the same.
        assert_eq!(made(&folder, &["--check"], &[HEAD, SIRIUS, FAINT]).as_ref(), Ok(&file));
        let why = made(&folder, &["--check"], &[HEAD, SIRIUS]).unwrap_err();
        assert!(why.contains("assets/stars.lights is not what is made of"), "{why}");
        assert_eq!(fs::read(folder.0.join("assets/stars.lights")).unwrap(), file, "it has written what it only had to check");

        for (lines, said) in [
            (&[FAINT, SIRIUS][..], "something else than this list of stars"),
            (&[HEAD, "star/a,10.00000,20.00000,6.00,\n"], "less than six things about a star"),
            (&[HEAD], "no star at all"),
        ] {
            let why = made(&folder, &[], lines).unwrap_err();
            assert!(why.starts_with("stars: ") && why.contains(said), "{why}");
        }
        assert_eq!(fs::read(folder.0.join("assets/stars.lights")).unwrap(), file, "a list that is refused has left something");
        for options in [&[][..], &["--check"], &["one.csv", "two.csv"]] {
            assert!(command(&folder.0, options).unwrap_err().starts_with("usage: "), "{options:?}");
        }
        assert!(command(&folder.0, &["nowhere.csv"]).unwrap_err().starts_with("stars: nowhere.csv: "));
    }
}
