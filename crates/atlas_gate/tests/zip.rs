//! Files out of ZIP archives: as the programs in use pack them
//! (`data/zips.txt`), and archives written here field by field, one of them
//! wrong.
#![forbid(unsafe_code)]

use atlas_gate::{Refused, Why, unzip};
use atlas_measure::{AllocScope, CountingAlloc};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// What `data/make_zips.py` packs.
fn packed_files() -> [(&'static str, Vec<u8>); 4] {
    [
        ("land.shp", b"here and there ".repeat(20)),
        ("land.dbf", (0..300u32).map(|i| (i * i * 7 % 251) as u8).collect()),
        ("empty", Vec::new()),
        ("more/land.shp", b"another one".to_vec()),
    ]
}

fn archives() -> Vec<(&'static str, Vec<u8>)> {
    let bytes = |hex: &str| (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let lines = include_str!("data/zips.txt").lines().filter(|l| !l.starts_with('#'));
    lines.map(|l| l.split_once(' ').unwrap()).map(|(program, hex)| (program, bytes(hex))).collect()
}

#[test]
fn e2e_archives_of_every_packer_open() {
    let archives = archives();
    assert_eq!(archives.len(), 7);
    for (program, archive) in &archives {
        for (name, data) in packed_files() {
            assert_eq!(unzip(archive, name, data.len()).as_ref(), Ok(&data), "{program}, {name}");
            if let Some(less) = data.len().checked_sub(1) {
                assert_eq!(unzip(archive, name, less).unwrap_err().why, Why::TooLarge, "{program}, {name}");
            }
        }
        // Not by a part of its name, nor in another spelling.
        for name in ["", "land", "land.sh", "land.shp ", "LAND.SHP", "more", "more/"] {
            match unzip(archive, name, 1000) {
                Err(refused) => assert_eq!(refused.why, Why::Missing, "{program}, {name}"),
                Ok(data) => assert!(name == "more/" && data.is_empty(), "{program}, {name}"),
            }
        }
    }
}

/// Whatever single bit is wrong: it is noticed, or it changes nothing about the
/// file. And an archive that was cut off never opens.
#[test]
fn e2e_a_damaged_archive_never_gives_wrong_bytes() {
    for (program, archive) in archives() {
        for (name, data) in packed_files() {
            let mut unnoticed = 0;
            let mut damaged = archive.clone();
            for bit in 0..8 * archive.len() {
                damaged[bit / 8] ^= 1 << (bit % 8);
                if let Ok(out) = unzip(&damaged, name, 1000) {
                    assert_eq!(out, data, "{program}, {name}, bit {bit}");
                    unnoticed += 1;
                }
                damaged[bit / 8] ^= 1 << (bit % 8);
            }
            // The other files, times, attributes, and what else a packer notes.
            assert!(unnoticed < 8 * archive.len() - 8 * data.len().min(16), "{program}, {name}: {unnoticed}");
            for end in 0..archive.len() {
                assert!(unzip(&archive[..end], name, 1000).is_err(), "{program}, {name}, {end} bytes of it");
            }
        }
    }
}

// -------------------------------------------------------- written by hand --

/// CRC-32 by its definition, bit by bit.
fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |s, _| if s & 1 == 1 { s >> 1 ^ 0xedb8_8320 } else { s >> 1 }))
}

struct File {
    name: &'static str,
    flags: u16,
    method: u16,
    packed: Vec<u8>,
    data: Vec<u8>,
}

/// An archive, and where in it the parts begin: each file, its entry in the
/// directory, the end. Behind a file whose flags say so stands its sum and its
/// sizes. (That was missing here once; what the flag promises has to be there.)
fn archive(files: &[File]) -> (Vec<u8>, Vec<usize>, Vec<usize>, usize) {
    let facts = |f: &File| {
        let [sum, packed, size] = [crc32(&f.data), f.packed.len() as u32, f.data.len() as u32];
        let mut out = [20, f.flags, f.method, 0x6000, 0x5c21].map(u16::to_le_bytes).concat();
        out.extend([sum, packed, size].map(u32::to_le_bytes).concat());
        out.extend((f.name.len() as u16).to_le_bytes());
        out
    };
    let (mut out, mut starts, mut entries) = (Vec::new(), Vec::new(), Vec::new());
    for f in files {
        starts.push(out.len());
        out.extend(b"PK\x03\x04");
        out.extend(facts(f));
        out.extend(2u16.to_le_bytes());
        out.extend(f.name.as_bytes());
        out.extend(b"..");
        out.extend(&f.packed);
        if f.flags & 8 != 0 {
            let [sum, packed, size] = [crc32(&f.data), f.packed.len() as u32, f.data.len() as u32];
            out.extend([0x0807_4b50, sum, packed, size].map(u32::to_le_bytes).concat());
        }
    }
    let directory = out.len();
    for (f, start) in files.iter().zip(&starts) {
        entries.push(out.len());
        out.extend(b"PK\x01\x02\x14\x03");
        out.extend(facts(f));
        out.extend([3u16, 5, 0, 0].map(u16::to_le_bytes).concat());
        out.extend(0u32.to_le_bytes());
        out.extend((*start as u32).to_le_bytes());
        out.extend(f.name.as_bytes());
        out.extend(b"...comme");
    }
    let end = out.len();
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([files.len() as u16; 2].map(u16::to_le_bytes).concat());
    out.extend([(end - directory) as u32, directory as u32].map(u32::to_le_bytes).concat());
    out.extend([0, 0]);
    (out, starts, entries, end)
}

fn stored(name: &'static str, data: &[u8]) -> File {
    File { name, flags: 0, method: 0, packed: data.to_vec(), data: data.to_vec() }
}

/// The byte `a` nine times, deflated: `a`, and the 8 before it again.
fn nine() -> File {
    File { name: "nine", flags: 0, method: 8, packed: vec![0x4b, 0x84, 0x01, 0x00], data: vec![b'a'; 9] }
}

#[test]
fn e2e_every_broken_rule_of_an_archive_is_named() {
    let (good, starts, entries, end) = archive(&[stored("one", b"first"), nine()]);
    assert_eq!(unzip(&good, "one", 100).unwrap(), b"first");
    assert_eq!(unzip(&good, "nine", 100).unwrap(), b"aaaaaaaaa");
    // The second file, and the fields of what describes it.
    let (file, entry) = (starts[1], entries[1]);
    let directory = entries[0] as u32;
    let field = |i: usize| [4, 6, 8, 10, 12, 14, 18, 22, 26][i];
    let [flags, method, sum, packed, size] = [1, 2, 5, 6, 7].map(|i| (file + field(i), entry + 2 + field(i)));

    let n = |n: u32| n.to_le_bytes().to_vec();
    let short = |n: u16| n.to_le_bytes().to_vec();
    let bad = |rule| Why::Malformed(rule);
    let rare = |what| Why::Unsupported(what);
    let contradiction = bad("a file that contradicts the directory");
    let wrong_size = bad("a size that contradicts itself");
    let elsewhere = bad("a directory that is not where it should be");
    let another_size = bad("a directory of another size than it says");
    let no_end = bad("something else than the end of an archive");
    let not_in_a_row = rare("files that do not follow each other as in the directory");
    // What is written where, and what is said then.
    type Changes = Vec<(usize, Vec<u8>)>;
    let changes: Vec<(&str, usize, Changes, Why)> = vec![
        ("no end", end, vec![(end, b"QK".to_vec())], no_end),
        ("a comment that is not there", end, vec![(end + 20, short(1))], no_end),
        ("the second part of two", end, vec![(end + 4, short(1))], rare("an archive in several parts")),
        ("a file in another part", entry, vec![(entry + 34, short(7))], rare("an archive in several parts")),
        ("a directory in another part", end, vec![(end + 6, short(1))], rare("an archive in several parts")),
        ("files in other parts", end, vec![(end + 10, short(3))], rare("an archive in several parts")),
        ("too many files for ZIP", end, vec![(end + 8, short(0xffff)), (end + 10, short(0xffff))], rare("ZIP64")),
        ("too large a directory for ZIP", end, vec![(end + 12, n(!0))], rare("ZIP64")),
        ("a directory too far for ZIP", end, vec![(end + 16, n(!0))], rare("ZIP64")),
        ("a directory that begins earlier", end, vec![(end + 16, n(directory - 1))], elsewhere),
        ("a directory that ends later", end, vec![(end + 12, n((end - entries[0]) as u32 + 1))], elsewhere),
        ("a file more than there are", end, vec![(end + 8, short(3)), (end + 10, short(3))], another_size),
        ("a file less than there are", entry, vec![(end + 8, short(1)), (end + 10, short(1))], another_size),
        ("no entry", entry, vec![(entry, b"QK".to_vec())], bad("something else than a file in the directory")),
        ("a name beyond the directory", end, vec![(entry + 28, short(500))], another_size),
        ("an encrypted file", entry, vec![(flags.0, short(1)), (flags.1, short(1))], rare("encryption, or another rare feature")),
        ("a patch", entry, vec![(flags.0, short(32)), (flags.1, short(32))], rare("encryption, or another rare feature")),
        ("DEFLATE64", entry, vec![(method.0, short(9)), (method.1, short(9))], rare("a compression other than DEFLATE")),
        ("too large a file for ZIP", entry, vec![(size.1, n(!0))], rare("ZIP64")),
        ("too large a packed file for ZIP", entry, vec![(packed.1, n(!0))], rare("ZIP64")),
        ("a file too far for ZIP", entry, vec![(entry + 42, n(!0))], rare("ZIP64")),
        ("a file somewhere else", 1, vec![(entry + 42, n(1))], bad("something else than a file")),
        ("a file in the directory", entries[0], vec![(entry + 42, n(directory))], bad("a file that reaches into the directory")),
        ("a file beyond the end", entries[0], vec![(entry + 42, n(!1))], bad("a file that reaches into the directory")),
        ("a file that is too long", entries[0], vec![(packed.0, n(9)), (packed.1, n(9))], bad("a file that reaches into the directory")),
        ("other flags", file, vec![(flags.0, short(2))], contradiction),
        ("another method", file, vec![(method.0, short(0))], contradiction),
        ("another sum", file, vec![(sum.0, n(7))], contradiction),
        ("another packed size", file, vec![(packed.0, n(3))], contradiction),
        ("another size", file, vec![(size.0, n(8))], contradiction),
        ("another name", file, vec![(file + 30, b"mine".to_vec())], contradiction),
        ("a wrong sum twice", file + 36, vec![(sum.0, n(7)), (sum.1, n(7))], Why::Damaged),
        ("a size too small, twice", file + 36, vec![(size.0, n(8)), (size.1, n(8))], wrong_size),
        ("a size too large, twice", file + 36, vec![(size.0, n(10)), (size.1, n(10))], wrong_size),
        ("a size no packer reaches", entry, vec![(size.0, n(4 * 1032 + 1)), (size.1, n(4 * 1032 + 1))], wrong_size),
        ("something stored that shrank", entry, vec![(method.0, short(0)), (method.1, short(0))], wrong_size),
        ("a packed size too small, twice", entries[0] - 1, vec![(packed.0, n(3)), (packed.1, n(3))], not_in_a_row),
        ("a stream that is none", file + 36, vec![(file + 36, vec![7])], bad("a block of no known kind")),
    ];
    for (name, at, changes, why) in &changes {
        let mut archive = good.clone();
        for (at, bytes) in changes {
            assert_ne!(archive[*at..at + bytes.len()], bytes[..], "{name}: no change");
            archive[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        assert_eq!(unzip(&archive, "nine", 100_000), Err(Refused { at: *at, why: *why }), "{name}");
    }

    // Around the archive.
    assert_eq!(unzip(&[b"MZ", &good[..]].concat(), "nine", 100).unwrap_err(), Refused { at: end + 2, why: elsewhere });
    assert_eq!(unzip(&[&good[..], b"\n"].concat(), "nine", 100).unwrap_err(), Refused { at: end + 1, why: no_end });
    assert_eq!(unzip(b"PK\x05\x06", "nine", 100).unwrap_err(), Refused { at: 4, why: Why::Truncated });
    // Whom of the two to believe is nobody's guess.
    let (twins, _, entries, _) = archive(&[stored("one", b"first"), stored("one", b"second")]);
    assert_eq!(unzip(&twins, "one", 100).unwrap_err(), Refused { at: entries[1], why: bad("two files of the same name") });
    // More in the packed file than its stream, and less. (The second was called
    // incomplete here once. The archive is not: whoever fetches what is missing
    // on such an answer would do so for ever.)
    for packed in [vec![0x4b, 0x84, 0x01, 0x00, 0x00], vec![0x4b, 0x84, 0x01]] {
        let refused = unzip(&archive(&[File { packed, ..nine() }]).0, "nine", 100).unwrap_err();
        assert_eq!(refused, Refused { at: 36, why: wrong_size });
    }
    // Something stored that is more than it says.
    let more = File { packed: b"first and more".to_vec(), ..stored("one", b"first") };
    assert_eq!(unzip(&archive(&[more]).0, "one", 5).unwrap_err().why, wrong_size);
    // Some packers write the end of ZIP64 although nothing is large.
    let zip64 = [&good[..end], b"PK\x06\x06", &[0; 52], b"PK\x06\x07", &[0; 16], &good[end..]].concat();
    assert_eq!(unzip(&zip64, "nine", 100).unwrap_err(), Refused { at: end + 76, why: rare("ZIP64") });
    // An archive without files is one.
    assert_eq!(unzip(&archive(&[]).0, "nine", 100).unwrap_err(), Refused { at: 0, why: Why::Missing });
    assert_eq!(unzip(&good, "ten", 100).unwrap_err().to_string(), format!("what was asked for is missing: noticed at byte {end}"));
}

/// What the directory does not name is not in an archive: not in front of the
/// files, as in programs that unpack themselves, not between them, not behind.
/// Somebody else who reads it may find it there, and see another file.
#[test]
fn e2e_an_archive_is_its_files_and_nothing_else() {
    let (good, starts, entries, end) = archive(&[stored("one", b"first"), nine()]);
    let not_in_a_row = |at| Refused { at, why: Why::Unsupported("files that do not follow each other as in the directory") };
    // Puts `more` at `at` and corrects all places behind it.
    let with = |at: usize, more: &[u8]| {
        let mut out = good.clone();
        for place in entries.iter().map(|entry| entry + 42).chain([end + 16]) {
            let there = u32::from_le_bytes(out[place..place + 4].try_into().unwrap());
            if there as usize >= at {
                out[place..place + 4].copy_from_slice(&(there + more.len() as u32).to_le_bytes());
            }
        }
        out.splice(at..at, more.iter().copied());
        out
    };
    for name in ["one", "nine"] {
        assert!(unzip(&with(0, b""), name, 100).is_ok());
        for at in [0, starts[1], entries[0]] {
            assert_eq!(unzip(&with(at, b"#!/bin/sh\n"), name, 100).unwrap_err(), not_in_a_row(at), "{name}, at {at}");
        }
        // Whoever reads this from the front finds another `one`.
        let (other, ..) = archive(&[stored("one", b"other")]);
        assert_eq!(unzip(&with(0, &other), name, 100).unwrap_err(), not_in_a_row(0));
        // In another order, or one of them twice.
        let [one, two] = [&good[entries[0]..entries[1]], &good[entries[1]..end]];
        let swapped = [&good[..entries[0]], two, one, &good[end..]].concat();
        assert_eq!(unzip(&swapped, name, 100).unwrap_err(), not_in_a_row(0));
        let mut twice = [&good[..entries[0]], one, one, &good[end..]].concat();
        let size = 2 * one.len() as u32;
        let end = entries[0] + size as usize;
        twice[end + 12..end + 16].copy_from_slice(&size.to_le_bytes());
        assert_eq!(unzip(&twice, name, 100).unwrap_err(), not_in_a_row(0));
    }
}

/// Whoever packs into a pipe knows the sum and the sizes only after the file.
/// What stands in front of it then is 0, or right.
#[test]
fn e2e_what_a_packer_did_not_know_yet_may_be_missing() {
    let file = File { flags: 8 | 1 << 11 | 0b110, ..nine() };
    let (good, starts, _, _) = archive(&[file]);
    assert_eq!(starts, [0]);
    let mut nothing = good.clone();
    nothing[14..26].fill(0);
    assert_eq!(unzip(&good, "nine", 9), unzip(&nothing, "nine", 9));
    assert_eq!(unzip(&nothing, "nine", 9).unwrap(), b"aaaaaaaaa");
    for at in [14, 18, 22] {
        let mut wrong = nothing.clone();
        wrong[at] = good[at].wrapping_add(1);
        assert_eq!(unzip(&wrong, "nine", 9).unwrap_err().why, Why::Malformed("a file that contradicts the directory"));
    }
    // Behind the file they have to be right: a mark, the sum, the sizes. And they
    // have to be there.
    assert_eq!(nothing[40..44], *b"PK\x07\x08");
    for at in 40..56 {
        let mut wrong = nothing.clone();
        wrong[at] ^= 1;
        assert_eq!(unzip(&wrong, "nine", 9).unwrap_err().why, Why::Malformed("a file that contradicts the directory"), "{at}");
    }
    let mut missing = [&nothing[..40], &nothing[56..]].concat();
    let end = missing.len() - 22;
    missing[end + 16] -= 16;
    assert_eq!(unzip(&missing, "nine", 9).unwrap_err().why, Why::Malformed("a file that reaches into the directory"));
    // Without the flag, 0 is a contradiction.
    let mut wrong = archive(&[nine()]).0;
    wrong[14..18].fill(0);
    assert_eq!(unzip(&wrong, "nine", 9).unwrap_err().why, Why::Malformed("a file that contradicts the directory"));
}

/// No size in an archive makes the reader reserve memory before it is known to be
/// possible and allowed.
#[test]
fn e2e_a_size_is_checked_before_memory_is_reserved() {
    let allocated = |archive: &[u8], limit: usize| {
        let scope = AllocScope::begin();
        let result = unzip(archive, "nine", limit);
        let allocated = (scope.allocs(), scope.bytes());
        (result.map(|data| data.len()).map_err(|refused| refused.why), allocated)
    };
    let claiming = |size: u32| {
        let (mut archive, _, entries, _) = archive(&[nine()]);
        archive[22..26].copy_from_slice(&size.to_le_bytes());
        archive[entries[0] + 24..][..4].copy_from_slice(&size.to_le_bytes());
        archive
    };
    assert_eq!(allocated(&claiming(9), 9), (Ok(9), (1, 9)));
    assert_eq!(allocated(&claiming(9), 8), (Err(Why::TooLarge), (0, 0)));
    let wrong = Err(Why::Malformed("a size that contradicts itself"));
    assert_eq!(allocated(&claiming(4_000_000_000), usize::MAX), (wrong, (0, 0)));
    // 4 packed bytes can stand for this many, so it takes a look at them.
    assert_eq!(allocated(&claiming(4 * 1032), usize::MAX), (wrong, (1, 4 * 1032)));
}

/// The sum is computed 8 bytes at a time, with a remainder of every length.
#[test]
fn the_sum_of_a_file_of_any_length_is_right() {
    for n in 0..40u32 {
        let data: Vec<u8> = (0..n).map(|i| (i * 37 + 200) as u8).collect();
        let (archive, ..) = archive(&[stored("it", &data)]);
        assert_eq!(unzip(&archive, "it", 40), Ok(data), "{n} bytes");
    }
}
