//! Columns out of dBASE tables that are written here after the description of the format, right
//! and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::{Refused, Row, Why, table, table_without_breaks};
use atlas_measure::{AllocScope, CountingAlloc};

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
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// A column: its name, kind, width and number of decimals.
type Column<'a> = (&'a str, u8, u8, u8);

/// What is written into the rows is filled up as it is given.
fn dbf(columns: &[Column], rows: &[Vec<Vec<u8>>]) -> Vec<u8> {
    let begin = 32 + 32 * columns.len() as u16 + 1;
    let length = 1 + columns.iter().map(|column| u16::from(column.2)).sum::<u16>();
    let mut out = vec![3, 126, 12, 23];
    out.extend((rows.len() as u32).to_le_bytes());
    out.extend([begin, length].map(u16::to_le_bytes).concat());
    out.extend([0; 20]);
    for (i, (name, kind, width, decimals)) in columns.iter().enumerate() {
        let mut field = [0; 32];
        field[..name.len()].copy_from_slice(name.as_bytes());
        field[11] = *kind;
        // Where the column is, as some programs have it, and what only databases need.
        field[12] = i as u8;
        field[16] = *width;
        field[17] = *decimals;
        field[20] = 1;
        out.extend(field);
    }
    out.push(13);
    for row in rows {
        out.push(b' ');
        for (value, column) in row.iter().zip(columns) {
            assert_eq!(value.len(), usize::from(column.2));
            out.extend(value);
        }
    }
    out.push(26);
    out
}

/// Text at the left, numbers at the right.
fn filled(text: &str, column: &Column, with: u8) -> Vec<u8> {
    let rest = vec![with; usize::from(column.2) - text.len()];
    if column.1 == b'C' { [text.as_bytes(), &rest].concat() } else { [&rest, text.as_bytes()].concat() }
}

const COLUMNS: [Column; 6] = [
    ("NAME", b'C', 24, 0),
    ("RANK", b'N', 3, 0),
    ("OPENED", b'D', 8, 0),
    ("CLASS_OF_IT", b'C', 7, 0),
    ("ZOOM", b'N', 6, 2),
    ("Zoom", b'C', 1, 0),
];

#[test]
fn e2e_columns_come_out_as_they_went_in() {
    let mut r = Random(1978);
    let letters: Vec<char> = "Aare Río Grande, Обь 黄河 (1804) \u{1f30a}ß".chars().collect();
    let (mut nothing, mut too_long) = (0, 0);
    for n in 0..300 {
        let mut expected = Vec::new();
        let mut rows = Vec::new();
        for _ in 0..r.below(20) {
            let mut text = |width: usize| {
                let mut text = String::new();
                for _ in 0..r.below(width) {
                    let letter = letters[r.below(letters.len())];
                    if text.len() + letter.len_utf8() <= width {
                        text.push(letter);
                    }
                }
                text.trim().to_string()
            };
            let (name, class) = (text(24), text(7));
            let mut number = |width: usize, decimals: usize| match r.below(10) {
                0 => (String::new(), None),
                1 => ("*".repeat(width), None),
                _ => {
                    let units = r.below(10usize.pow(width as u32 - 2)) as i32 * if r.below(4) == 0 { -1 } else { 1 };
                    let value = f64::from(units) / 10f64.powi(decimals as i32);
                    (format!("{value:.decimals$}"), Some(value))
                }
            };
            let (rank, zoom) = (number(3, 0), number(6, 2));
            nothing += usize::from(rank.0.is_empty());
            too_long += usize::from(zoom.0.starts_with('*'));
            // Texts are filled up with spaces by one program and with zeros by another.
            let with = [b' ', 0][n % 2];
            let row = [&name, &rank.0, "20261223", &class, &zoom.0, "z"];
            rows.push(
                row.iter().zip(&COLUMNS).map(|(text, column)| filled(text, column, if column.1 == b'C' { with } else { b' ' })).collect(),
            );
            expected.push((name, class, rank.1, zoom.1));
        }
        let mut file = dbf(&COLUMNS, &rows);
        if n % 3 == 0 {
            file.pop();
        }
        let found = table(&file, ["CLASS_OF_IT", "NAME"], ["RANK", "ZOOM"]).unwrap_or_else(|refused| panic!("table {n}: {refused}"));
        let found: Vec<_> =
            found.iter().map(|row| (row.texts[1].to_string(), row.texts[0].to_string(), row.numbers[0], row.numbers[1])).collect();
        assert_eq!(found, expected, "table {n}");
        // One column alone, whatever is in the others.
        let zooms: Vec<_> = table(&file, [], ["ZOOM"]).unwrap().iter().map(|row: &Row<0, 1>| row.numbers[0]).collect();
        assert_eq!(zooms, expected.iter().map(|row| row.3).collect::<Vec<_>>(), "table {n}");
    }
    assert!(nothing > 100 && too_long > 100, "{nothing} numbers that are not there, {too_long} that were too long");
}

#[test]
fn e2e_every_broken_rule_of_a_table_is_named() {
    let row = |name: &str, rank: &str, zoom: &str| {
        let row = [name, rank, "20261223", "River", zoom, "z"];
        row.iter().zip(&COLUMNS).map(|(text, column)| filled(text, column, b' ')).collect::<Vec<_>>()
    };
    let good = dbf(&COLUMNS, &[row("Rhein", "3", "4.70"), row("Donau", "-1", "2.00")]);
    let begin = 32 + 6 * 32 + 1;
    let length = 1 + 24 + 3 + 8 + 7 + 6 + 1;
    let field = |i: usize| 32 + 32 * i;
    let second = begin + length;
    let (bad, rare) = (Why::Malformed, Why::Unsupported);
    let little = |n: u32| n.to_le_bytes().to_vec();
    let small = |n: usize| (n as u16).to_le_bytes().to_vec();
    let nameless = bad("a column without a proper name");
    let other_kind = rare("a column of another kind than it should be");
    let (no_text, no_number) = (bad("a text that is none"), bad("a number that is none"));
    let a_size = bad("a beginning of a size that it cannot have");
    let more = rare("a table that says more about itself");
    type Changes = Vec<(usize, Vec<u8>)>;
    let changes: Vec<(&str, usize, Changes, Why)> = vec![
        ("a table with notes", 0, vec![(0, vec![0x83])], rare("another table than one of dBASE III without notes")),
        ("a table of dBASE V", 0, vec![(0, vec![5])], rare("another table than one of dBASE III without notes")),
        ("a table in the middle of a change", 12, vec![(14, vec![1])], more),
        ("a table in secret writing", 12, vec![(15, vec![1])], more),
        ("a table that names its letters", 12, vec![(29, vec![0x57])], more),
        ("no columns", 8, vec![(8, small(33))], a_size),
        ("half a column", 8, vec![(8, small(begin - 16))], a_size),
        ("room behind the columns", 8, vec![(8, small(begin + 1))], a_size),
        ("a column more than there are", field(6), vec![(8, small(begin + 32))], nameless),
        ("a column less", begin - 33, vec![(8, small(begin - 32))], bad("columns without an end")),
        ("another mark at the end of the columns", begin - 1, vec![(begin - 1, vec![0])], bad("columns without an end")),
        ("a column without a name", field(1), vec![(field(1), vec![0; 4])], nameless),
        ("a name with a space", field(1), vec![(field(1) + 1, vec![b' '])], nameless),
        ("a name that goes on behind its end", field(1), vec![(field(1) + 6, vec![b'X'])], nameless),
        ("a name that is not ASCII", field(1), vec![(field(1) + 1, vec![0xc3])], nameless),
        ("a column of no width", field(2) + 16, vec![(field(2) + 16, vec![0])], bad("a column without a width")),
        ("a wider column", 10, vec![(field(2) + 16, vec![9])], bad("a size that contradicts itself")),
        ("longer rows", 10, vec![(10, small(length + 1))], bad("a size that contradicts itself")),
        ("no such column of text", begin, vec![(field(0), b"MANE".to_vec())], Why::Missing),
        ("no such column of numbers", begin, vec![(field(4), b"ZOON".to_vec())], Why::Missing),
        ("the same column twice", field(5), vec![(field(5), b"NAME".to_vec())], bad("a column that is there twice")),
        ("numbers where text should be", field(0) + 11, vec![(field(0) + 11, vec![b'N'])], other_kind),
        ("text where numbers should be", field(4) + 11, vec![(field(4) + 11, vec![b'C'])], other_kind),
        ("numbers with an exponent", field(4) + 11, vec![(field(4) + 11, vec![b'F'])], other_kind),
        ("a row more", good.len(), vec![(4, little(3))], Why::Truncated),
        ("four billion rows", good.len(), vec![(4, little(!0))], Why::Truncated),
        ("a row less", second, vec![(4, little(1))], bad("more after the end")),
        ("another byte at the end", good.len() - 1, vec![(good.len() - 1, vec![0])], bad("more after the end")),
        ("a row that was deleted", second, vec![(second, vec![b'*'])], rare("a row that was deleted")),
        ("a row with another mark", second, vec![(second, vec![b'0'])], bad("a row that is neither there nor deleted")),
        ("a row with an empty mark", second, vec![(second, vec![0])], bad("a row that is neither there nor deleted")),
        ("a text that is not UTF-8", second + 1, vec![(second + 2, vec![0xff])], no_text),
        ("half a letter", second + 1, vec![(second + 24, vec![0xc3])], no_text),
        ("a line break in a text", second + 1, vec![(second + 2, vec![b'\n'])], no_text),
        ("a zero in the middle of a text", second + 1, vec![(second + 2, vec![0])], no_text),
        ("a sign that is no letter, beyond ASCII", second + 1, vec![(second + 2, vec![0xc2, 0x85])], no_text),
        ("a letter in a number", second + 25, vec![(second + 27, vec![b'x'])], no_number),
        ("an exponent", second + 43, vec![(second + 43, b"  1e99".to_vec())], no_number),
        ("an infinite number", second + 43, vec![(second + 43, b"   inf".to_vec())], no_number),
        ("no number at all", second + 43, vec![(second + 43, b"   nan".to_vec())], no_number),
        ("two points", second + 43, vec![(second + 43, b" 1.2.3".to_vec())], no_number),
        ("a sign alone", second + 43, vec![(second + 43, b"     -".to_vec())], no_number),
        ("a sign behind", second + 43, vec![(second + 43, b"  1.0-".to_vec())], no_number),
        ("a space in the middle", second + 43, vec![(second + 43, b"  1 .0".to_vec())], no_number),
        ("stars and a digit", second + 43, vec![(second + 43, b"*****1".to_vec())], no_number),
    ];
    let read = |file: &[u8]| {
        let rows = table(file, ["NAME"], ["RANK", "ZOOM"])?;
        Ok::<_, Refused>(rows.iter().map(|row| (row.texts[0].to_string(), row.numbers)).collect::<Vec<_>>())
    };
    let right = vec![("Rhein".to_string(), [Some(3.0), Some(4.7)]), ("Donau".to_string(), [Some(-1.0), Some(2.0)])];
    assert_eq!(read(&good), Ok(right.clone()));
    for (name, at, changes, why) in &changes {
        let mut file = good.clone();
        for (at, bytes) in changes {
            assert_ne!(file[*at..at + bytes.len()], bytes[..], "{name}: no change");
            file[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        assert_eq!(read(&file), Err(Refused { at: *at, why: *why }), "{name}");
    }
    // What is allowed: any day, any kind and content of a column that nobody asks for, no rows, no mark at
    // the end, a number with less around it.
    for (at, bytes) in [(1, vec![0; 3]), (field(2) + 11, vec![b'M']), (second + 30, vec![0xff, 0, 1]), (second + 49, vec![b'\n'])] {
        let mut file = good.clone();
        file[at..at + bytes.len()].copy_from_slice(&bytes);
        assert_eq!(read(&file), Ok(right.clone()), "something else at {at}");
    }
    assert_eq!(read(&dbf(&COLUMNS, &[])), Ok(vec![]));
    let short = dbf(&COLUMNS, &[row("", "", ".5"), row(" a ", "7.", "-.25")]);
    assert_eq!(read(&short), Ok(vec![(String::new(), [None, Some(0.5)]), ("a".to_string(), [Some(7.0), Some(-0.25)])]));
    // After the mark at the end there is nothing.
    let more = [good.as_slice(), &[26]].concat();
    assert_eq!(read(&more), Err(Refused { at: good.len() - 1, why: bad("more after the end") }));
    // Whatever is cut off, it is missed, but for that mark.
    for end in 0..good.len() {
        let whole = end == good.len() - 1;
        assert_eq!(read(&good[..end]), if whole { Ok(right.clone()) } else { Err(Refused { at: end, why: Why::Truncated }) }, "{end}");
    }
}

/// One line break behind a text is left out if somebody asks for that, and nothing else is.
#[test]
fn e2e_line_breaks_behind_texts_are_left_out_and_counted() {
    let row = |name: &[u8], class: &[u8], zoom: &[u8]| {
        let mut row: Vec<Vec<u8>> = COLUMNS.iter().map(|column| filled("", column, b' ')).collect();
        for (i, value) in [(0, name), (3, class), (4, zoom)] {
            row[i][..value.len()].copy_from_slice(value);
        }
        row
    };
    let read = |rows: &[Vec<Vec<u8>>]| {
        let file = dbf(&COLUMNS, rows);
        let (rows, breaks) = table_without_breaks(&file, ["CLASS_OF_IT", "NAME"], ["ZOOM"])?;
        let strict = table(&file, ["CLASS_OF_IT", "NAME"], ["ZOOM"]);
        // Where there is none, it is the same as without asking for it.
        assert_eq!(strict.is_ok(), breaks == 0);
        assert!(strict.is_err() || strict == Ok(rows.clone()));
        Ok::<_, Refused>((rows.iter().map(|row| [row.texts[1], row.texts[0]].map(str::to_string)).collect::<Vec<_>>(), breaks))
    };
    let texts = |rows: &[[&str; 2]]| rows.iter().map(|row| row.map(str::to_string)).collect::<Vec<_>>();
    let plain = [row(b"Rhein", b"River", b"1"), row(b"Brcko District", b"", b"2")];
    assert_eq!(read(&plain), Ok((texts(&[["Rhein", "River"], ["Brcko District", ""]]), 0)));
    let broken = [
        row(b"Rhein\n", b"River", b"1"),
        row(b"Brcko District", b"\n", b"2"),
        row(b"as long as there is room\n"[1..].into(), b"6 long\n", b""),
        // What fills a text up does so before a line break as well.
        row(b" Rio  Negro  \n", b" \n", b"3"),
    ];
    let right = [["Rhein", "River"], ["Brcko District", ""], ["s long as there is room", "6 long"], ["Rio  Negro", ""]];
    assert_eq!(read(&broken), Ok((texts(&right), 6)));
    // Not two of them, none in the middle or at the beginning, no other sign, and none in a number.
    let begin = 32 + 32 * COLUMNS.len() + 1 + 1;
    let (class, zoom) = (begin + 24 + 3 + 8, begin + 24 + 3 + 8 + 7);
    let bad = |at: usize, what: &'static str| Err(Refused { at, why: Why::Malformed(what) });
    for name in ["Rhein\n\n", "Rhe\nin", "\nRhein", "Rhein\r\n", "Rhein\r", "Rhein\t", "Rhein\n\0\n", "Rhein\0\n"] {
        assert_eq!(read(&[row(name.as_bytes(), b"", b"1")]), bad(begin, "a text that is none"), "{name:?}");
    }
    assert_eq!(read(&[row(b"Rhein", b"a\nb", b"1")]), bad(class, "a text that is none"));
    assert_eq!(read(&[row(b"Rhein", b"", b"1\n")]), bad(zoom, "a number that is none"));
}

/// Any bit may be wrong. What is let in then has as many rows, in one of which something is another.
#[test]
fn e2e_a_damaged_table_gives_rows_or_nothing() {
    let rows: Vec<Vec<Vec<u8>>> = (0..9).map(|i| vec![filled("Elbe", &COLUMNS[0], b' '), format!("{i:3}").into_bytes()]).collect();
    let good = dbf(&COLUMNS[..2], &rows);
    let read = |file: &[u8]| {
        let rows = table(file, ["NAME"], ["RANK"]).ok()?;
        Some(rows.iter().map(|row| (row.texts[0].to_string(), row.numbers[0])).collect::<Vec<_>>())
    };
    let before = read(&good).unwrap();
    let (mut accepted, mut other) = (0, 0);
    let mut file = good.clone();
    for bit in 0..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        if let Some(rows) = read(&file) {
            let differ = rows.iter().zip(&before).filter(|(a, b)| a != b).count();
            assert!(rows.len() == before.len() && differ <= 1, "bit {bit}");
            (accepted, other) = (accepted + 1, other + differ);
        }
        file[bit / 8] ^= 1 << (bit % 8);
    }
    assert!(other > 1000 && accepted > other && accepted < 8 * good.len(), "{accepted} of {}, {other} are others", 8 * good.len());
}

/// Memory is reserved for the rows that there are, whatever the numbers in the table say.
#[test]
fn e2e_memory_for_a_table_is_bounded_by_the_file() {
    let measure = |file: &[u8], columns: usize| {
        let scope = AllocScope::begin();
        let result = if columns == 1 { table(file, [], ["A"]).is_ok() } else { table(file, ["B", "C"], ["A", "D"]).is_ok() };
        (result, scope.allocs(), scope.bytes() as usize)
    };
    // The most that a table can ask for: columns of a single character.
    let narrow = [("A", b'N', 1, 0), ("B", b'C', 1, 0), ("C", b'C', 1, 0), ("D", b'N', 1, 0)];
    let row = vec![b"1".to_vec(), b"b".to_vec(), b"c".to_vec(), b"4".to_vec()];
    let file = dbf(&narrow, &vec![row; 10_000]);
    let (accepted, times, bytes) = measure(&file, 4);
    assert!(accepted && times == 1 && bytes == 64 * 10_000 && bytes < 16 * file.len(), "{times} times, {bytes} for {}", file.len());
    let (accepted, times, bytes) = measure(&file, 1);
    assert!(accepted && times == 1 && bytes == 16 * 10_000, "{times} times, {bytes}");
    let mut absurd = file;
    absurd[4..8].fill(0xff);
    assert_eq!(measure(&absurd, 4), (false, 0, 0));
    assert_eq!(measure(&[3; 1000], 1), (false, 0, 0));
}
