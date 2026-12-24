//! Stars out of the list that Sky Map (Stardroid) is made with. No line of it is here: these are written
//! as those are (`docs/parts/stars.md` says where they are), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::{Refused, Why, star_list};
use atlas_geo::stars::Star;
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const HEAD: &str = "id,ra_deg,dec_deg,magnitude,names,bv\n";

/// A number of so many units in the last of so many digits after the point.
fn decimal(units: i64, digits: usize) -> String {
    let all = format!("{:0width$}", units.unsigned_abs(), width = digits + 1);
    let (before, after) = all.split_at(all.len() - digits);
    format!("{}{before}.{after}", if units < 0 { "-" } else { "" })
}

/// A line, and the star that is in it.
fn random(r: &mut Random) -> (String, Star) {
    let mut between = |least: i64, most: i64| least + r.below((most - least) as u64 + 1) as i64;
    let rough = between(0, 9) == 0;
    // Hundredths of an hour, or hundred thousandths of a degree.
    let ascension = if rough { 15 * between(0, 2399) } else { between(0, 35_999_999) };
    let (right, right_digits) = if rough { (ascension, 2) } else { (ascension, 5) };
    let digits = if rough { between(1, 2) as usize } else { 5 };
    let up = between(-90 * 10i64.pow(digits as u32), 90 * 10i64.pow(digits as u32));
    let (magnitude, magnitude_digits) = if between(0, 3) == 0 { (between(-20, 80), 1) } else { (between(-200, 800), 2) };
    let index = (between(0, 9) > 0).then(|| between(-99, 899));
    let name = ["", "Sirius|Dog Star", "41 Sagittarii", "p Eridani", "|", "-1.0"][between(0, 5) as usize];
    let id = ["a", "j051648+460036", "sirius", "x/y_z-2"][between(0, 3) as usize];
    let line = format!(
        "star/{id},{},{},{},{name},{}\n",
        decimal(right, right_digits),
        decimal(up, digits),
        decimal(magnitude, magnitude_digits),
        index.map_or(String::new(), |index| decimal(index, 2))
    );
    let units = |number: i64, digits: usize| number as f64 / 10f64.powi(digits as i32);
    let place = [units(right, right_digits), units(up, digits)];
    let index = index.map(|index| units(index, 2));
    (line, Star { place, rough, magnitude: units(magnitude, magnitude_digits), index })
}

#[test]
fn e2e_stars_of_a_list_come_out_as_they_were_written() {
    let mut r = Random(1991);
    for n in 0..100 {
        let (lines, stars): (Vec<String>, Vec<Star>) = (0..r.below(200)).map(|_| random(&mut r)).unzip();
        let read = star_list((HEAD.to_string() + &lines.concat()).as_bytes()).unwrap_or_else(|refused| panic!("list {n}: {refused}"));
        assert_eq!(read, stars, "list {n}");
    }
}

/// Two lines that are right.
const GOOD: [&str; 2] = ["star/vega,279.23458,38.78361,0.03,Vega,0.00\n", "star/j051648+460036,79.200005,46.01,0.96,,\n"];

fn list(lines: &[&str]) -> Vec<u8> {
    (HEAD.to_string() + &lines.concat()).into_bytes()
}

#[test]
fn e2e_every_broken_rule_of_the_list_is_named() {
    let read = star_list(&list(&GOOD)).unwrap();
    assert_eq!(read[0], Star { place: [279.23458, 38.78361], rough: false, magnitude: 0.03, index: Some(0.0) });
    assert_eq!(read[1], Star { place: [79.200005, 46.01], rough: true, magnitude: 0.96, index: None });
    assert_eq!(star_list(&list(&[])), Ok(vec![]));

    let bad = Why::Malformed;
    let (none, many, few) = (
        bad("a number that is none, or that no star has"),
        bad("more than six things about a star"),
        bad("less than six things about a star"),
    );
    let (text, place) = (bad("something else than plain text"), bad("a place that is neither known well nor roughly"));
    let star = bad("something else than a star");
    // The second line instead: where in it that is noticed, and why.
    let wrong: [(&str, usize, Why); 42] = [
        ("star/a,1.0,2.0,3.0,b,0.10,\n", 26, many),
        ("star/a,1.0,2.0,3.0,b,c,0.10\n", 23, many),
        ("star/a,1.0,2.0,3.0,0.10\n", 23, few),
        ("star/a\n", 6, few),
        ("\n", 0, few),
        ("star/a,1.0,2.0,3.0,\"b\",0.10\n", 19, text),
        ("star/a,1.0,2.0,3.0,\u{e9},0.10\n", 19, text),
        ("star/a,1.0,2.0,3.0,b,0.10\r\n", 25, text),
        ("star/a,1.0,2.0,3.0,\t,0.10\n", 19, text),
        ("star/a,1.0,2.0,3.0,\0,0.10\n", 19, text),
        ("star/,1.0,2.0,3.0,,\n", 0, star),
        (",1.0,2.0,3.0,,\n", 0, star),
        ("planet/a,1.0,2.0,3.0,,\n", 0, star),
        ("STAR/a,1.0,2.0,3.0,,\n", 0, star),
        ("star/a,,2.0,3.0,,\n", 7, none),
        ("star/a,1,2.0,3.0,,\n", 7, none),
        ("star/a,1.,2.0,3.0,,\n", 7, none),
        ("star/a,.1,2.0,3.0,,\n", 7, none),
        ("star/a, 1.0,2.0,3.0,,\n", 7, none),
        ("star/a,+1.0,2.0,3.0,,\n", 7, none),
        ("star/a,1.0e1,2.0,3.0,,\n", 7, none),
        ("star/a,1.0.0,2.0,3.0,,\n", 7, none),
        ("star/a,nan,2.0,3.0,,\n", 7, none),
        ("star/a,inf.0,2.0,3.0,,\n", 7, none),
        ("star/a,0001.0,2.0,3.0,,\n", 7, none),
        ("star/a,1.0000000,2.0,3.0,,\n", 7, none),
        ("star/a,-0.1,2.0,3.0,,\n", 7, none),
        ("star/a,360.1,2.0,3.0,,\n", 7, none),
        ("star/a,1.0,,3.0,,\n", 11, none),
        ("star/a,1.0,90.1,3.0,,\n", 11, none),
        ("star/a,1.0,-90.00001,3.0,,\n", 11, none),
        ("star/a,1.0,--9.0,3.0,,\n", 11, none),
        ("star/a,1.0,2.000,3.0,,\n", 11, place),
        ("star/a,1.0,2.0000,3.0,,\n", 11, place),
        ("star/a,1.0,2.000000,3.0,,\n", 11, place),
        ("star/a,1.0,2.0,,,\n", 15, none),
        ("star/a,1.0,2.0,-2.01,,\n", 15, none),
        ("star/a,1.0,2.0,8.01,,\n", 15, none),
        ("star/a,1.0,2.0,3.0,b,-\n", 21, none),
        ("star/a,1.0,2.0,3.0,b,-1.01\n", 21, none),
        ("star/a,1.0,2.0,3.0,b,9.01\n", 21, none),
        ("star/a,1.0,2.0,3.0,b, \n", 21, none),
    ];
    let before = HEAD.len() + GOOD[0].len();
    for (line, at, why) in wrong {
        assert_eq!(star_list(&list(&[GOOD[0], line, GOOD[1]])), Err(Refused { at: before + at, why }), "{line:?}");
    }
    // A line may have 200 characters before its end.
    for (n, fits) in [(180, true), (181, false)] {
        let long = format!("star/a,1.0,2.0,3.0,{},\n", "b".repeat(n));
        let refused = Refused { at: before + 200, why: bad("a line that is too long") };
        assert_eq!(star_list(&list(&[GOOD[0], &long])).map(|stars| stars.len()), if fits { Ok(2) } else { Err(refused) });
    }
    // Another beginning, and whatever is cut off.
    let good = list(&GOOD);
    for at in 0..HEAD.len() {
        let mut other = good.clone();
        other[at] ^= 1;
        assert_eq!(star_list(&other), Err(Refused { at: 0, why: bad("something else than this list of stars") }), "{at}");
    }
    for end in 0..good.len() {
        let read = star_list(&good[..end]);
        let at_a_line = [HEAD.len(), before].contains(&end);
        let why = if end < HEAD.len() { (0, bad("something else than this list of stars")) } else { (end, Why::Truncated) };
        assert_eq!(
            read.map(|stars| stars.len()),
            if at_a_line { Ok((end - HEAD.len()) / GOOD[0].len()) } else { Err(Refused { at: why.0, why: why.1 }) },
            "{end}"
        );
    }
}

/// Whatever somebody writes into it, it is read or refused, and what is read are stars.
#[test]
fn e2e_a_damaged_list_does_no_harm() {
    let mut r = Random(6004);
    let lines: String = (0..40).map(|_| random(&mut r).0).collect();
    let good = list(&[&lines]);
    let signs = b"0123456789.,-+|\"\n\r eE\0\xff";
    let (mut read, mut refused) = (0, 0);
    for _ in 0..50_000 {
        let mut file = good.clone();
        for _ in 0..1 + r.below(3) {
            let at = HEAD.len() + r.below((file.len() - HEAD.len()) as u64) as usize;
            let sign = signs[r.below(signs.len() as u64) as usize];
            match r.below(3) {
                0 => file[at] = sign,
                1 => file.insert(at, sign),
                _ => drop(file.remove(at)),
            }
        }
        match star_list(&file) {
            Err(why) => {
                assert!(why.at <= file.len());
                refused += 1;
            }
            Ok(stars) => {
                let is_star = |star: &Star| {
                    let [right, up] = star.place;
                    (0.0..=360.0).contains(&right)
                        && (-90.0..=90.0).contains(&up)
                        && (-2.0..=8.0).contains(&star.magnitude)
                        && star.index.is_none_or(|index| (-1.0..=9.0).contains(&index))
                };
                assert!(stars.iter().all(is_star));
                read += 1;
            }
        }
    }
    assert!(read > 5000 && refused > 5000, "{read} are read, {refused} refused");
}

/// Memory is reserved once, and no more than so many times what the file has.
#[test]
fn e2e_memory_for_a_list_is_bounded_by_its_size() {
    for line in ["star/a,0.0,0.0,0.0,,\n", GOOD[0]] {
        let file = list(&[&line.repeat(1000)]);
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        assert_eq!(star_list(&file).map(|stars| stars.len()), Ok(1000));
        assert_eq!(all.allocs(), 1);
        assert!(held.peak() as f64 <= 2.4 * file.len() as f64, "{} bytes for {}", held.peak(), file.len());
    }
}
