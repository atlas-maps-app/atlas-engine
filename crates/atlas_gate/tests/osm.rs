//! OpenStreetMap's files: a small one as other programs write them
//! (`data/small.osm.pbf`), and files written here field by field, right and with
//! one thing wrong.
#![forbid(unsafe_code)]

use atlas_gate::osm::{Block, File, Kind, Mark, Pieces};
use atlas_gate::{Refused, Why};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

type Text = &'static str;
type Tags = Vec<(Text, Text)>;
type Members = Vec<(Kind, i64, Text)>;

/// What is in a file, in order.
#[derive(Clone, Debug, Default, PartialEq)]
struct Map {
    /// Ids, latitudes and longitudes in 1e-7 degrees.
    nodes: Vec<(i64, i32, i32, Tags)>,
    ways: Vec<(i64, Vec<i64>, Tags)>,
    relations: Vec<(i64, Members, Tags)>,
}

impl Map {
    /// Adds what is in a block. Texts are leaked, to be as easy to handle as those in the test.
    fn take(&mut self, block: &Block) {
        fn tags(tags: atlas_gate::osm::Tags) -> Tags {
            tags.iter().map(|(k, v)| (&*k.to_string().leak(), &*v.to_string().leak())).collect()
        }
        self.nodes.extend(block.nodes().map(|n| (n.id, n.place.lat(), n.place.lon(), tags(n.tags))));
        self.ways.extend(block.ways().map(|w| (w.id, w.nodes.to_vec(), tags(w.tags))));
        let members = |r: &atlas_gate::osm::Relation| r.members().map(|(kind, id, role)| (kind, id, &*role.to_string().leak())).collect();
        self.relations.extend(block.relations().map(|r| (r.id, members(&r), tags(r.tags))));
    }
}

/// Everything a file holds, and in how many blocks.
fn read(file: &[u8]) -> Result<(Map, usize), Refused> {
    let mut file = File::new(file, usize::MAX)?;
    let (mut block, mut map, mut blocks) = (Block::default(), Map::default(), 0);
    while file.next(&mut block)? {
        blocks += 1;
        map.take(&block);
    }
    assert_eq!(file.next(&mut block), Ok(false), "after the end");
    Ok((map, blocks))
}

const SMALL: &[u8] = include_bytes!("data/small.osm.pbf");

#[test]
fn e2e_a_file_as_others_write_it() {
    let (map, blocks) = read(SMALL).unwrap();
    assert_eq!(blocks, 3);
    let nodes = vec![
        (101, 696_489_000, 189_551_000, vec![]),
        (102, 696_490_000, 189_551_500, vec![]),
        (103, 696_490_200, 189_554_000, vec![]),
        (104, 696_488_900, 189_553_800, vec![]),
        (250, 696_500_001, 189_600_002, vec![("natural", "tree"), ("height", "4.5")]),
        (9_876_543_210, 696_495_000, 189_570_000, vec![("name", "Tromsø"), ("place", "city")]),
    ];
    assert_eq!(map.nodes, nodes);
    let house = (7, vec![101, 102, 103, 104, 101], vec![("building", "house"), ("building:levels", "2")]);
    assert_eq!(map.ways, [house, (12, vec![104, 9_876_543_210], vec![("highway", "footway")])]);
    let members = vec![(Kind::Way, 7, "outer"), (Kind::Way, 12, ""), (Kind::Node, 250, "stop")];
    assert_eq!(map.relations, [(3, members, vec![("type", "site")])]);

    // One tag by its key.
    let (mut file, mut block) = (File::new(SMALL, usize::MAX).unwrap(), Block::default());
    file.next(&mut block).unwrap();
    let tromso = block.nodes().last().unwrap();
    assert_eq!((tromso.tags.get("name"), tromso.tags.get("Name"), tromso.tags.get("city")), (Some("Tromsø"), None, None));
    assert_eq!(format!("{:?}", tromso.tags), r#"{"name": "Tromsø", "place": "city"}"#);

    // Of two tags with one key both are there, and the first is what one finds.
    let nodes = vec![(1, 0, 0, vec![("name", "first"), ("name", "second")])];
    let mut texts = Table(vec![""]);
    let group = group(&Map { nodes: nodes.clone(), ..Map::default() }, &mut texts, [100, 0, 0]);
    let twice = [header(), blob("OSMData", &[texts.write(), group].concat())].concat();
    assert_eq!(read(&twice).unwrap().0.nodes, nodes);
    File::new(&twice, usize::MAX).unwrap().next(&mut block).unwrap();
    assert_eq!(block.nodes().next().unwrap().tags.get("name"), Some("first"));
}

// -------------------------------------------------------- written by hand --

fn number(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while n > 127 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
    out
}

/// A field that holds a number.
fn num(field: u64, n: u64) -> Vec<u8> {
    [number(field * 8), number(n)].concat()
}

/// A field that holds bytes.
fn put(field: u64, bytes: &[u8]) -> Vec<u8> {
    [&number(field * 8 + 2), &number(bytes.len() as u64), bytes].concat()
}

/// A field that holds a list of numbers.
fn list(field: u64, numbers: impl IntoIterator<Item = u64>) -> Vec<u8> {
    put(field, &numbers.into_iter().flat_map(number).collect::<Vec<_>>())
}

/// Each number less the one before, with the sign in the lowest bit.
fn differences(numbers: impl IntoIterator<Item = i64>) -> Vec<u64> {
    let mut last = 0i64;
    let mut difference = |n: i64| {
        let d = i128::from(n) - i128::from(std::mem::replace(&mut last, n));
        (if d < 0 { -2 * d - 1 } else { 2 * d }) as u64
    };
    numbers.into_iter().map(&mut difference).collect()
}

/// A zlib stream that does not compress (RFC 1950 and 1951).
fn stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut parts = data.chunks(65_535).peekable();
    while let Some(part) = parts.next() {
        out.push(u8::from(parts.peek().is_none()));
        out.extend((part.len() as u16).to_le_bytes());
        out.extend((!(part.len() as u16)).to_le_bytes());
        out.extend(part);
    }
    if data.is_empty() {
        out.extend([1, 0, 0, 255, 255]);
    }
    let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), byte| ((a + u32::from(*byte)) % 65_521, (a + u32::from(*byte) + b) % 65_521));
    out.extend((b << 16 | a).to_be_bytes());
    out
}

/// A blob around `body`, which is a message of the kind `Blob`.
fn framed(kind: &str, body: &[u8]) -> Vec<u8> {
    let head = [put(1, kind.as_bytes()), num(3, body.len() as u64)].concat();
    [&(head.len() as u32).to_be_bytes()[..], &head, body].concat()
}

fn blob(kind: &str, data: &[u8]) -> Vec<u8> {
    framed(kind, &[num(2, data.len() as u64), put(3, &stored(data))].concat())
}

fn header() -> Vec<u8> {
    blob("OSMHeader", &[put(4, b"OsmSchema-V0.6"), put(4, b"DenseNodes")].concat())
}

/// The texts of a block.
struct Table(Vec<Text>);

impl Table {
    fn number(&mut self, text: Text) -> u64 {
        let i = self.0.iter().skip(1).position(|t| *t == text);
        i.map_or_else(
            || {
                self.0.push(text);
                self.0.len() as u64 - 1
            },
            |i| i as u64 + 1,
        )
    }
    fn tags(&mut self, tags: &Tags) -> Vec<u8> {
        let keys: Vec<u64> = tags.iter().map(|t| self.number(t.0)).collect();
        let values: Vec<u64> = tags.iter().map(|t| self.number(t.1)).collect();
        if tags.is_empty() { Vec::new() } else { [list(2, keys), list(3, values)].concat() }
    }
    fn write(&self) -> Vec<u8> {
        put(1, &self.0.iter().flat_map(|text| put(1, text.as_bytes())).collect::<Vec<_>>())
    }
}

/// Things of one kind, `unit` and the two offsets: how places are written.
fn group(map: &Map, texts: &mut Table, [unit, lat, lon]: [i64; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    if !map.nodes.is_empty() {
        let mut nodes = list(1, differences(map.nodes.iter().map(|n| n.0)));
        nodes.extend(list(8, differences(map.nodes.iter().map(|n| (100 * i64::from(n.1) - lat) / unit))));
        nodes.extend(list(9, differences(map.nodes.iter().map(|n| (100 * i64::from(n.2) - lon) / unit))));
        if map.nodes.iter().any(|n| !n.3.is_empty()) {
            let mut tags = Vec::new();
            for node in &map.nodes {
                tags.extend(node.3.iter().flat_map(|t| [texts.number(t.0), texts.number(t.1)]));
                tags.push(0);
            }
            nodes.extend(list(10, tags));
        }
        out.extend(put(2, &nodes));
    }
    for (id, refs, tags) in &map.ways {
        let way = [num(1, *id as u64), texts.tags(tags), list(8, differences(refs.iter().copied()))].concat();
        out.extend(put(3, &way));
    }
    for (id, members, tags) in &map.relations {
        let roles: Vec<u64> = members.iter().map(|m| if m.2.is_empty() { 0 } else { texts.number(m.2) }).collect();
        let ids = differences(members.iter().map(|m| m.1));
        let relation = [num(1, *id as u64), texts.tags(tags), list(8, roles), list(9, ids), list(10, members.iter().map(|m| m.0 as u64))];
        out.extend(put(4, &relation.concat()));
    }
    put(2, &out)
}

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
    /// Of any size up to 2^`bits`, small ones as often as large ones.
    fn of_any_size(&mut self, bits: u64) -> i64 {
        let bits = self.below(bits);
        self.below(1 << bits) as i64 + 1
    }
}

const TEXTS: [Text; 10] = ["building", "yes", "name", "Ærøskøbing", "東京", "", "highway", "a rather long text, for a tag", "1", "🌋"];

fn random_tags(r: &mut Random) -> Tags {
    (0..r.below(4)).map(|_| (TEXTS[r.below(10) as usize], TEXTS[r.below(10) as usize])).collect()
}

/// A file of several blocks, with several groups each.
fn random_file(r: &mut Random) -> (Vec<u8>, Map, usize) {
    let (mut file, mut all) = (header(), Map::default());
    let mut last = [0; 3];
    let blocks = 1 + r.below(5) as usize;
    for block in 0..blocks {
        let mut texts = Table(vec![""]);
        // Places in steps of 1e-7 degrees fit into any of these.
        let scale = [[100, 0, 0], [1, 7, -5], [50, 1_000_000_000, -1_000_000_000], [100, -900, 1_800_000_000]][r.below(4) as usize];
        let mut groups = Vec::new();
        for _ in 0..r.below(4) {
            // Nodes first, then ways, then relations.
            let kind = (block * 3 / blocks) as u64;
            let mut map = Map::default();
            for _ in 0..r.below(12) {
                last[kind as usize] += r.of_any_size(30);
                let id = last[kind as usize];
                let (tags, n) = (random_tags(r), r.below(6));
                match kind {
                    0 => {
                        let within = |r: &mut Random, most: i64| (r.below(2 * most as u64 + 1) as i64 - most) as i32;
                        map.nodes.push((id, within(r, 900_000_000), within(r, 1_800_000_000), tags));
                    }
                    1 => map.ways.push((id, (0..n).map(|_| r.of_any_size(40)).collect(), tags)),
                    _ => {
                        let kinds = [Kind::Node, Kind::Way, Kind::Relation];
                        let member = |r: &mut Random| (kinds[r.below(3) as usize], r.of_any_size(40), TEXTS[r.below(10) as usize]);
                        map.relations.push((id, (0..n).map(|_| member(r)).collect(), tags));
                    }
                }
            }
            groups.extend(group(&map, &mut texts, scale));
            all.nodes.extend(map.nodes);
            all.ways.extend(map.ways);
            all.relations.extend(map.relations);
        }
        let scale = [num(17, scale[0] as u64), num(19, scale[1] as u64), num(20, scale[2] as u64)].concat();
        // The parts of a message may come in any order.
        let mut parts = [texts.write(), groups, if scale == [num(17, 100), num(19, 0), num(20, 0)].concat() { vec![] } else { scale }];
        parts.rotate_left(r.below(3) as usize);
        let data = parts.concat();
        file.extend(if r.below(2) == 0 { blob("OSMData", &data) } else { framed("OSMData", &put(1, &data)) });
    }
    (file, all, blocks)
}

#[test]
fn e2e_whatever_is_in_a_file_comes_out() {
    let mut r = Random(2004);
    let mut seen = Map::default();
    for n in 0..1500 {
        let (file, map, blocks) = random_file(&mut r);
        assert_eq!(read(&file), Ok((map.clone(), blocks)), "file {n}");
        seen.nodes.extend(map.nodes);
        seen.ways.extend(map.ways);
        seen.relations.extend(map.relations);
    }
    assert!(seen.nodes.len() > 5000 && seen.ways.len() > 5000 && seen.relations.len() > 5000);
}

/// The same by its pieces: what is in each block, and where that begins. Every byte is wanted once, one after the other.
fn by_pieces(file: &[u8]) -> Result<Vec<(Mark, Map)>, Refused> {
    let (mut pieces, mut block, mut all, mut end) = (Pieces::new(file.len() as u64, usize::MAX), Block::default(), Vec::new(), 0);
    while let Some(range) = pieces.wants()? {
        assert_eq!(range.start, end);
        end = range.end;
        let mark = pieces.mark();
        if pieces.take(&file[range.start as usize..range.end as usize], &mut block)? {
            let mut map = Map::default();
            map.take(&block);
            all.push((mark, map));
        }
    }
    assert_eq!((end, pieces.wants()), (file.len() as u64, Ok(None)));
    Ok(all)
}

/// A file that nobody has in memory says the same, and is refused for the same reason. And any of its blocks can be read again.
#[test]
fn e2e_a_file_in_pieces_is_the_same_file() {
    let mut r = Random(1866);
    for n in 0..300 {
        let (file, map, blocks) = random_file(&mut r);
        let all = by_pieces(&file).unwrap();
        let mut together = Map::default();
        for (_, part) in &all {
            together.nodes.extend(part.nodes.clone());
            together.ways.extend(part.ways.clone());
            together.relations.extend(part.relations.clone());
        }
        assert_eq!((together, all.len()), (map, blocks), "file {n}");
        // Back to any block, also from the middle of a piece.
        let (mut pieces, mut block) = (Pieces::new(file.len() as u64, usize::MAX), Block::default());
        let step = |pieces: &mut Pieces, block: &mut Block| {
            let range = pieces.wants().unwrap().unwrap();
            pieces.take(&file[range.start as usize..range.end as usize], block).unwrap()
        };
        (0..3).for_each(|_| assert!(!step(&mut pieces, &mut block), "the header of the file"));
        for i in 0..6 {
            let (mark, part) = &all[r.below(all.len() as u64) as usize];
            pieces.go_to(*mark);
            assert_eq!(pieces.mark(), *mark);
            while !step(&mut pieces, &mut block) {}
            let mut again = Map::default();
            again.take(&block);
            assert_eq!(again, *part, "file {n}");
            (0..i % 3).for_each(|_| _ = pieces.wants().unwrap().is_some_and(|_| step(&mut pieces, &mut block)));
        }
    }
    // Whatever is missing at its end, and whichever byte is wrong.
    for end in 0..SMALL.len() {
        let mut wrong = SMALL.to_vec();
        wrong[end] ^= 0x41;
        for file in [&SMALL[..end], &wrong] {
            assert_eq!(by_pieces(file).map(|_| ()), read(file).map(|_| ()), "{end}");
        }
    }
}

/// What comes before a block counts, also for whoever goes back to it. And nothing is taken but what was asked for.
#[test]
fn e2e_a_piece_is_what_was_asked_for() {
    let data = |id: i64| {
        let mut texts = Table(vec![""]);
        let group = group(&Map { nodes: vec![(id, 0, 0, vec![])], ..Map::default() }, &mut texts, [100, 0, 0]);
        blob("OSMData", &[texts.write(), group].concat())
    };
    let file = [header(), data(5), data(4)].concat();
    let (mut pieces, mut block) = (Pieces::new(file.len() as u64, usize::MAX), Block::default());
    assert_eq!((pieces.wants(), pieces.as_of()), (Ok(Some(0..4)), None));
    let wrong = |at: usize| Err(Refused { at, why: Why::Truncated });
    assert_eq!([&[][..], &file[..3], &file[..5]].map(|bytes| pieces.take(bytes, &mut block)), [wrong(0); 3]);
    let mut second = None;
    let refused = loop {
        let range = pieces.wants().unwrap().unwrap();
        let bytes = &file[range.start as usize..range.end as usize];
        match pieces.take(bytes, &mut block) {
            Ok(true) => second = Some(pieces.mark()),
            Ok(false) => {}
            Err(refused) => break refused,
        }
    };
    let at = file.len() - data(4).len();
    assert_eq!(refused, Refused { at, why: Why::Unsupported("things that are not in the order of their ids") });
    // The same bytes are wanted again, and from the mark on they are no better.
    pieces.go_to(second.unwrap());
    let again = loop {
        let range = pieces.wants().unwrap().unwrap();
        if let Err(refused) = pieces.take(&file[range.start as usize..range.end as usize], &mut block) {
            break refused;
        }
    };
    assert_eq!((again, block.nodes().len()), (refused, 0));
    let range = pieces.wants().unwrap().unwrap();
    assert_eq!(range, at as u64 + (data(4).len() - range.clone().count()) as u64..file.len() as u64);
    assert_eq!(pieces.take(&file[range.start as usize..range.end as usize], &mut block), Err(refused));

    // At the end nothing is wanted and nothing taken, however often somebody comes with it.
    let file = [header(), data(5)].concat();
    let mut pieces = Pieces::new(file.len() as u64, usize::MAX);
    while let Some(range) = pieces.wants().unwrap() {
        pieces.take(&file[range.start as usize..range.end as usize], &mut block).unwrap();
    }
    for _ in 0..3 {
        assert_eq!((pieces.take(&[], &mut block), pieces.wants()), (Ok(false), Ok(None)));
        assert_eq!((pieces.take(&[0; 4], &mut block), pieces.wants()), (wrong(file.len()), Ok(None)));
    }
}

/// Nobody is asked for more than a blob may have, whatever a file says and however long it is: whoever reads would make room for that first.
#[test]
fn e2e_no_piece_is_longer_than_a_blob_may_be() {
    // 100 GB, of which only the beginning is ever read. (What is missing of a blob would be asked for.)
    let long = |kind: &[u8], size: u64| {
        let head = [put(1, kind), num(3, size)].concat();
        let file = [header(), (head.len() as u32).to_be_bytes().to_vec(), head].concat();
        let (mut pieces, mut block) = (Pieces::new(100_000_000_000, 1 << 20), Block::default());
        let mut longest = 0;
        loop {
            let range = pieces.wants().unwrap().unwrap();
            longest = longest.max(range.end - range.start);
            if range.end > file.len() as u64 {
                return Ok(longest);
            }
            if let Err(refused) = pieces.take(&file[range.start as usize..range.end as usize], &mut block) {
                // (And so it goes on.)
                assert_eq!(pieces.wants(), Ok(Some(range)));
                return Err((longest, refused));
            }
        }
    };
    assert_eq!(long(b"OSMData", (32 << 20) - 1), Ok((32 << 20) - 1));
    let refused = Refused { at: header().len(), why: Why::Malformed("a blob of 32 MB or more") };
    for size in [32 << 20, 99_000_000_000, 1 << 40, u64::MAX] {
        let (longest, why) = long(b"OSMData", size).unwrap_err();
        assert!(longest < 100 && why == refused, "{size}: {longest} bytes, {why:?}");
    }
}

/// Up to when a file knows what was changed is in its header, and where one gets what came after that.
#[test]
fn e2e_a_file_says_of_which_day_it_is() {
    let day = |more: &[Vec<u8>]| {
        let file = blob("OSMHeader", &[put(4, b"OsmSchema-V0.6"), put(4, b"DenseNodes"), more.concat()].concat());
        let (mut pieces, mut block) = (Pieces::new(file.len() as u64, usize::MAX), Block::default());
        while let Some(range) = pieces.wants()? {
            pieces.take(&file[range.start as usize..range.end as usize], &mut block)?;
        }
        Ok((pieces.as_of(), pieces.updates().map(str::to_string)))
    };
    assert_eq!(day(&[num(32, 1_798_146_000), num(33, 4711)]), Ok((Some(1_798_146_000), None)));
    assert_eq!([day(&[]), day(&[num(33, 4711)]), day(&[num(32, 0)])], [Ok((None, None)), Ok((None, None)), Ok((Some(0), None))]);
    let address = "https://example.org/updates";
    assert_eq!(day(&[num(32, 7), put(34, address.as_bytes())]), Ok((Some(7), Some(address.to_string()))));
    for (wrong, why) in [
        (vec![num(32, 1), num(32, 2)], "a field that is there twice"),
        (vec![put(34, b"a"), put(34, b"a")], "a field that is there twice"),
        (vec![put(34, b"\xe6")], "text that is not UTF-8"),
    ] {
        assert_eq!(day(&wrong), Err(Refused { at: 0, why: Why::Malformed(why) }));
    }
}

/// Everything that is there is there once and in order, whichever blocks it is
/// in.
#[test]
fn e2e_a_file_is_in_order() {
    let node = |id| Map { nodes: vec![(id, 0, 0, vec![])], ..Map::default() };
    let way = |id| Map { ways: vec![(id, vec![1, 2], vec![])], ..Map::default() };
    let relation = |id| Map { relations: vec![(id, vec![], vec![])], ..Map::default() };
    let data = |maps: &[Map]| {
        let mut texts = Table(vec![""]);
        maps.iter().flat_map(|m| group(m, &mut texts, [100, 0, 0])).collect::<Vec<u8>>()
    };
    let refused = |blocks: &[Vec<Map>]| {
        let mut file = header();
        let at = blocks.iter().map(|maps| (file.len(), file.extend(blob("OSMData", &data(maps)))).0).last().unwrap();
        match read(&file) {
            Ok(_) => false,
            Err(refused) => {
                assert_eq!(refused, Refused { at, why: Why::Unsupported("things that are not in the order of their ids") });
                true
            }
        }
    };
    let good = [node(1), node(2), way(1), way(9), relation(1), relation(2)];
    for cut in 1..good.len() {
        assert!(!refused(&[good[..cut].to_vec(), good[cut..].to_vec()]), "cut at {cut}");
    }
    for wrong in [
        vec![vec![node(5)], vec![node(5)]],
        vec![vec![node(5), node(4)]],
        vec![vec![way(1)], vec![node(2)]],
        vec![vec![way(7), way(7)]],
        vec![vec![relation(1)], vec![way(2)]],
        vec![vec![relation(3), relation(2)]],
        vec![vec![node(0)]],
        vec![vec![node(-3)]],
        vec![vec![way(0)]],
        vec![vec![relation(-1)]],
    ] {
        assert!(refused(&wrong), "{wrong:?}");
    }
}

#[test]
fn e2e_every_broken_rule_of_openstreetmaps_format_is_named() {
    let (bad, rare) = (Why::Malformed, Why::Unsupported);
    let early = bad("a number or a list that ends too early");
    let unknown = rare("a field that OpenStreetMap does not use");
    let twice = bad("a field that is there twice");
    let unequal = bad("lists that should be equally long");
    let too_long = bad("a number of more than 64 bits");
    let contradiction = bad("a size that contradicts itself");
    let no_content = bad("a blob without content, or with two");
    let off_the_globe = bad("a place that is not on the globe");
    let texts = put(1, &[put(1, b""), put(1, b"a")].concat());

    // Headers.
    let first = |file: Vec<u8>| File::new(&file, usize::MAX).map(|_| ()).unwrap_err();
    let feature = |name: &[u8]| blob("OSMHeader", &[put(4, b"OsmSchema-V0.6"), put(4, b"DenseNodes"), put(4, name)].concat());
    let head = |head: Vec<u8>| [&(head.len() as u32).to_be_bytes()[..], &head].concat();
    let no_header = bad("something else than the header of a file");
    let body = put(1, &[put(4, b"OsmSchema-V0.6"), put(4, b"DenseNodes")].concat());
    let headers: Vec<(&str, Vec<u8>, Why)> = vec![
        ("nothing", vec![], no_header),
        ("data first", blob("OSMData", &texts), no_header),
        ("another format", b"<?xml version='1.0'?>".to_vec(), bad("something else than a blob")),
        ("a blob of another kind", blob("OSMOther", b""), rare("a blob of another kind")),
        ("a blob of no kind", head(num(3, 0)), rare("a blob of another kind")),
        ("a history", feature(b"HistoricalInformation"), rare("a history of the map")),
        ("a feature of tomorrow", feature(b"Smells"), rare("a feature that is required to read it")),
        ("without a schema", blob("OSMHeader", &put(4, b"DenseNodes")), rare("another version of the format")),
        ("without dense nodes", blob("OSMHeader", &put(4, b"OsmSchema-V0.6")), rare("another version of the format")),
        ("a field of tomorrow", blob("OSMHeader", &put(6, b"")), unknown),
        ("a header's field of tomorrow", head(num(4, 1)), unknown),
        ("two kinds", head([put(1, b"OSMHeader"), put(1, b"OSMHeader")].concat()), twice),
        ("no content", framed("OSMHeader", &num(2, 0)), no_content),
        ("content twice", framed("OSMHeader", &[put(1, b"a"), put(3, &stored(b"a")), num(2, 1)].concat()), no_content),
        ("packed, and no size", framed("OSMHeader", &put(3, &stored(b"a"))), no_content),
        ("a size that is wrong", framed("OSMHeader", &[put(1, b"a"), num(2, 2)].concat()), contradiction),
        ("more than it says", framed("OSMHeader", &[num(2, 1), put(3, &stored(b"ab"))].concat()), contradiction),
        ("less than it says", framed("OSMHeader", &[num(2, 3), put(3, &stored(b"ab"))].concat()), contradiction),
        ("a size no packer reaches", framed("OSMHeader", &[num(2, 20_000), put(3, &stored(b"ab"))].concat()), contradiction),
        ("32 MB", framed("OSMHeader", &[num(2, 32 << 20), put(3, &stored(b"ab"))].concat()), bad("a blob of 32 MB or more")),
        ("32 MB as they are", framed("OSMHeader", &put(1, &vec![0; 32 << 20])), bad("a blob of 32 MB or more")),
        ("LZ4", framed("OSMHeader", &[num(2, 1), put(6, b"a")].concat()), rare("a compression other than zlib")),
        ("something else in a blob", framed("OSMHeader", &[body.clone(), put(9, b"b")].concat()), unknown),
        // (None of these 32 MB is there: what the blob says of itself is enough.)
        ("32 MB, says what comes before them", head([put(1, b"OSMHeader"), num(3, 32 << 20)].concat()), bad("a blob of 32 MB or more")),
        ("two sizes", head([put(1, b"OSMHeader"), num(3, 0), num(3, 1)].concat()), twice),
        ("damaged", framed("OSMHeader", &[num(2, 1), put(3, &[&stored(b"a")[..8], &[0; 4]].concat())].concat()), Why::Damaged),
        ("cut off inside", framed("OSMHeader", &[num(2, 1), put(3, &stored(b"a")[..9])].concat()), early),
    ];
    for (name, file, why) in headers {
        assert_eq!(first(file), Refused { at: 0, why }, "{name}");
    }
    // A size beyond 32 bits is not cut off to one that fits. (Such a blob was once refused only for it was not in the file. In one that is
    // long enough it would have been read.)
    let sized = |size: u64| [head([put(1, b"OSMHeader"), num(3, size)].concat()), body.clone()].concat();
    assert!(File::new(&sized(body.len() as u64), usize::MAX).is_ok());
    let far = sized((1 << 32) + body.len() as u64);
    assert_eq!(first(far), Refused { at: 0, why: bad("a blob of 32 MB or more") });
    // One that is only not there is cut off, up to the last byte that a blob may have.
    let short = sized((32 << 20) - 1);
    assert_eq!(first(short.clone()), Refused { at: short.len(), why: Why::Truncated });

    // Blocks: a group of nodes, of ways, of relations.
    let nodes = |fields: &[Vec<u8>]| [texts.clone(), put(2, &put(2, &fields.concat()))].concat();
    let way = |fields: &[Vec<u8>]| [texts.clone(), put(2, &put(3, &fields.concat()))].concat();
    let relation = |fields: &[Vec<u8>]| [texts.clone(), put(2, &put(4, &fields.concat()))].concat();
    let at = |lat: i64, lon: i64| nodes(&[list(1, [2]), list(8, differences([lat])), list(9, differences([lon]))]);
    let one = [list(1, [2]), list(8, [0]), list(9, [0])];
    let with = |fields: &[Vec<u8>]| nodes(&[&one[..], fields].concat());
    let scaled = |fields: &[Vec<u8>]| [at(1, 1), fields.concat()].concat();
    let blocks: Vec<(&str, Vec<u8>, Why)> = vec![
        ("a field of tomorrow", put(3, b""), unknown),
        ("a field of a kind that is not in use", vec![1 << 3 | 5, 0, 0, 0, 0], unknown),
        ("a message that is a number", num(1, 5), unknown),
        ("a message that is cut off", vec![10, 5, 1], early),
        ("a number that is cut off", vec![17 << 3 & 127 | 128, 1, 128], early),
        ("a number of 70 bits", [number(17 * 8), vec![255; 9], vec![2]].concat(), too_long),
        ("a number of eleven bytes", [number(17 * 8), vec![128; 10], vec![0]].concat(), too_long),
        ("two tables of texts", [texts.clone(), texts.clone()].concat(), twice),
        ("text in another alphabet", put(1, &put(1, b"\xe6")), bad("text that is not UTF-8")),
        ("something else among the texts", put(1, &put(2, b"a")), unknown),
        ("a unit of 0", scaled(&[num(17, 0)]), bad("a unit that is not above 0")),
        ("a unit below 0", scaled(&[num(17, u64::MAX)]), bad("a unit that is not above 0")),
        ("too large a unit", scaled(&[num(17, 1 << 31)]), bad("a unit that is not above 0")),
        ("a unit that would be 100 in 32 bits", scaled(&[num(17, (1 << 32) + 100)]), bad("a unit that is not above 0")),
        ("two offsets", scaled(&[num(19, 100), num(19, 5000)]), twice),
        ("a field that would be the unit in 8 bits", scaled(&[num(256 + 17, 100)]), unknown),
        ("a unit that leads away", scaled(&[num(17, 1 << 30), num(19, 90_000_000_000)]), off_the_globe),
        ("an offset that leads away", scaled(&[num(19, i64::MAX as u64)]), off_the_globe),
        ("nodes one by one", put(2, &put(1, &num(1, 2))), rare("nodes that are not packed together")),
        ("a list of changes", put(2, &put(5, b"")), unknown),
        ("a group of two kinds", put(2, &[put(3, &num(1, 1)), put(4, &num(1, 1))].concat()), bad("a group of different things")),
        ("two lists of nodes", put(2, &[put(2, b""), put(2, b"")].concat()), bad("a group of different things")),
        ("a latitude too far", at(900_000_001, 0), off_the_globe),
        ("a longitude too far", at(0, -1_800_000_001), off_the_globe),
        ("a longitude much too far", at(0, i64::MIN / 2), off_the_globe),
        ("a node without a latitude", nodes(&[list(1, [2]), list(9, [0])]), early),
        ("a node without a longitude", nodes(&[list(1, [2]), list(8, [0])]), early),
        ("a latitude without a node", nodes(&[list(1, [2]), list(8, [0, 0]), list(9, [0])]), unequal),
        ("ids twice", nodes(&[list(1, [2]), list(1, [2])]), twice),
        ("places twice", with(&[list(8, [0])]), twice),
        ("information twice", with(&[put(5, b""), put(5, b"")]), twice),
        ("something else among the nodes", with(&[put(11, b"")]), unknown),
        ("tags that do not end", with(&[list(10, [1, 1])]), early),
        ("a key without a value", with(&[list(10, [1, 0])]), bad("a key without a value")),
        ("tags for nobody", with(&[list(10, [0, 0])]), unequal),
        ("a key that is not there", with(&[list(10, [2, 1, 0])]), bad("a text that is not in the table")),
        ("a value that is not there", with(&[list(10, [1, u64::MAX, 0])]), bad("a text that is not in the table")),
        (
            "an id beyond all numbers",
            nodes(&[list(1, [u64::MAX - 1, 4]), list(8, [0, 0]), list(9, [0, 0])]),
            bad("a sum of more than 64 bits"),
        ),
        ("a way without an id", way(&[list(8, [2])]), bad("something without an id")),
        ("a way with two ids", way(&[num(1, 1), num(1, 2)]), twice),
        ("a way with places", way(&[num(1, 1), list(9, [2])]), rare("places in ways")),
        ("a way with something else", way(&[num(1, 1), num(4, 2)]), unknown),
        ("more keys than values", way(&[num(1, 1), list(2, [1, 1]), list(3, [1])]), early),
        ("more values than keys", way(&[num(1, 1), list(2, [1]), list(3, [1, 1])]), unequal),
        ("a way through node 0", way(&[num(1, 1), list(8, differences([5, 0]))]), rare("an id that is not above 0")),
        ("a way through node -1", way(&[num(1, 1), list(8, differences([-1]))]), rare("an id that is not above 0")),
        (
            "a text that would be there in 32 bits",
            way(&[num(1, 1), list(2, [(1 << 32) + 1]), list(3, [1])]),
            bad("a text that is not in the table"),
        ),
        ("a way's text that is not there", way(&[num(1, 1), list(2, [1]), list(3, [2])]), bad("a text that is not in the table")),
        ("a relation without an id", relation(&[]), bad("something without an id")),
        ("a member without a role", relation(&[num(1, 1), list(9, [2]), list(10, [0])]), early),
        ("a member without a kind", relation(&[num(1, 1), list(9, [2]), list(8, [0])]), early),
        ("a role without a member", relation(&[num(1, 1), list(8, [0])]), unequal),
        ("a kind without a member", relation(&[num(1, 1), list(10, [0])]), unequal),
        ("a member 0", relation(&[num(1, 1), list(8, [0]), list(9, [0]), list(10, [1])]), rare("an id that is not above 0")),
        ("a member -5", relation(&[num(1, 1), list(8, [0]), list(9, differences([-5])), list(10, [1])]), rare("an id that is not above 0")),
        (
            "a kind that would be a node in 8 bits",
            relation(&[num(1, 1), list(8, [0]), list(9, [2]), list(10, [256])]),
            bad("a member of no known kind"),
        ),
        ("a member of another kind", relation(&[num(1, 1), list(8, [0]), list(9, [2]), list(10, [3])]), bad("a member of no known kind")),
        (
            "a role that is not there",
            relation(&[num(1, 1), list(8, [9]), list(9, [2]), list(10, [1])]),
            bad("a text that is not in the table"),
        ),
        ("something else in a relation", relation(&[num(1, 1), num(8, 2)]), unknown),
    ];
    let start = header().len();
    let mut block = Block::default();
    for (name, data, why) in blocks {
        let file = [header(), blob("OSMData", &data)].concat();
        let mut file = File::new(&file, usize::MAX).unwrap();
        let refused = Err(Refused { at: start, why });
        assert_eq!(file.next(&mut block), refused, "{name}");
        // Nothing of it can be seen, and trying again does not help.
        assert_eq!((block.nodes().len(), block.ways().len(), block.relations().len()), (0, 0, 0), "{name}");
        assert_eq!(file.next(&mut block), refused, "{name}, again");
    }
    // Nor does the block before stay when there is no next one, or when that one
    // cannot even be unpacked.
    let last = [header(), blob("OSMData", &at(1, 1))].concat();
    let damaged = [last.clone(), framed("OSMData", &[num(2, 1), put(3, b"no zlib")].concat())].concat();
    for (file, after) in [(&last, Ok(false)), (&damaged, Err(Refused { at: last.len(), why: bad("not a zlib stream") }))] {
        let mut file = File::new(file, usize::MAX).unwrap();
        assert_eq!((file.next(&mut block), block.nodes().len()), (Ok(true), 1));
        assert_eq!((file.next(&mut block), block.nodes().len()), (after, 0));
    }
    let two = [header(), header()].concat();
    assert_eq!(File::new(&two, usize::MAX).unwrap().next(&mut block), Err(Refused { at: start, why: bad("a second header") }));

    // As close to those as is allowed.
    let good = |data: Vec<u8>| read(&[header(), blob("OSMData", &data)].concat()).unwrap().0;
    assert_eq!(good(vec![]), Map::default());
    assert_eq!(good(at(900_000_000, -1_800_000_000)).nodes, [(1, 900_000_000, -1_800_000_000, vec![])]);
    assert_eq!(good(with(&[list(10, [1, 1, 0])])).nodes, [(1, 0, 0, vec![("a", "a")])]);
    assert_eq!(good(with(&[list(10, [0]), put(5, b"\xff\xff")])).nodes, [(1, 0, 0, vec![])]);
    assert_eq!(good(with(&[put(10, b"")])).nodes, [(1, 0, 0, vec![])]);
    assert_eq!(good(way(&[num(1, i64::MAX as u64)])).ways, [(i64::MAX, vec![], vec![])]);
    // Places between two steps go to the nearest.
    for (nano, step) in [(149, 1), (150, 2), (-149, -1), (-151, -2)] {
        let data = [at(0, 0), num(19, nano as u64), num(20, nano as u64)].concat();
        assert_eq!(good(data).nodes, [(1, step, step, vec![])], "{nano}");
    }
}

/// Whatever is wrong with a file, it is read to its end or refused, and what
/// comes out until then are places on the globe and texts.
#[test]
fn e2e_a_damaged_file_is_read_or_refused() {
    let mut r = Random(9);
    let (mut accepted, mut refused) = (0, 0);
    for _ in 0..60 {
        // As they are, so that damage reaches the numbers and not a checksum.
        let mut texts = Table(vec![""]);
        let nodes = (1..9).map(|i| (3 * i, 7 * i as i32, -5 * i as i32, random_tags(&mut r))).collect();
        let groups = group(&Map { nodes, ..Map::default() }, &mut texts, [100, 0, 0]);
        let relations = vec![(1, vec![(Kind::Way, 5, "name")], random_tags(&mut r))];
        let groups =
            [groups, group(&Map { ways: vec![(4, vec![3, 6, 3], random_tags(&mut r))], ..Map::default() }, &mut texts, [100, 0, 0])]
                .concat();
        let groups = [groups, group(&Map { relations, ..Map::default() }, &mut texts, [100, 0, 0])].concat();
        let good = [header(), framed("OSMData", &put(1, &[texts.write(), groups].concat()))].concat();
        for _ in 0..500 {
            let mut file = good.clone();
            for _ in 0..1 + r.below(3) {
                let at = header().len() + r.below((good.len() - header().len()) as u64) as usize;
                file[at] = if r.below(2) == 0 { file[at] ^ 1 << r.below(8) } else { r.next() as u8 };
            }
            match read(&file) {
                Ok(_) => accepted += 1,
                Err(_) => refused += 1,
            }
        }
    }
    assert!(accepted > 1000 && refused > 10_000, "{accepted} accepted, {refused} refused");
    // Packed, every single bit is protected, and so is the end.
    let whole = read(SMALL).unwrap();
    let mut file = SMALL.to_vec();
    for bit in 0..8 * file.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        if let Ok(other) = read(&file) {
            assert_eq!(other, whole, "bit {bit}");
        }
        file[bit / 8] ^= 1 << (bit % 8);
    }
    // But the format has no mark for the end of a file. One that was cut off
    // after its header, its nodes or its ways looks complete.
    let ends = (1..SMALL.len()).filter(|end| read(&SMALL[..*end]).is_ok()).count();
    assert_eq!(ends, 3);
}

/// A block that is used again reserves nothing, and no number in a file makes
/// the reader reserve memory.
#[test]
fn e2e_memory_for_a_file_is_bounded() {
    let mut texts = Table(vec![""]);
    let nodes = (1..8001).map(|i| (i, i as i32, i as i32, vec![("name", "1")])).collect();
    let nodes = group(&Map { nodes, ..Map::default() }, &mut texts, [100, 0, 0]);
    let mut file = header();
    let data = [texts.write(), nodes].concat();
    file.extend(blob("OSMData", &data));
    let ways: Vec<_> = (1..8001).map(|i| (i, vec![i, i + 1], vec![("name", "1")])).collect();
    for part in ways.chunks(1000) {
        let mut texts = Table(vec![""]);
        let group = group(&Map { ways: part.to_vec(), ..Map::default() }, &mut texts, [100, 0, 0]);
        file.extend(blob("OSMData", &[texts.write(), group].concat()));
    }
    let (mut block, mut allocations) = (Block::default(), Vec::new());
    let mut open = File::new(&file, usize::MAX).unwrap();
    loop {
        let scope = AllocScope::begin();
        let more = open.next(&mut block).unwrap();
        allocations.push(scope.allocs());
        if !more {
            break;
        }
    }
    assert_eq!(allocations.len(), 10);
    assert!(allocations[0] > 0 && allocations[2..].iter().all(|n| *n == 0), "{allocations:?}");

    // 30 MB, says a blob of 30 bytes. And 31 MB, and 4 GB, says the header of a blob.
    let claims = framed("OSMData", &[num(2, 30 << 20), put(3, &stored(b"ab"))].concat());
    let far = |size: u64| {
        let header = [put(1, b"OSMData"), num(3, size)].concat();
        [&[0, 0, 0, header.len() as u8][..], &header].concat()
    };
    let (contradiction, too_long) = (Why::Malformed("a size that contradicts itself"), Why::Malformed("a blob of 32 MB or more"));
    for (claim, why) in [(claims, contradiction), (far(31 << 20), Why::Truncated), (far(4_000_000_000), too_long)] {
        let file = [header(), claim].concat();
        let mut open = File::new(&file, usize::MAX).unwrap();
        let scope = AllocScope::begin();
        let refused = open.next(&mut block);
        assert_eq!(scope.bytes(), 0);
        assert_eq!(refused.unwrap_err().why, why);
    }
}

/// Blocks full of ways, then of relations: from the second of a kind on there is
/// room for everything, however many follow.
#[test]
fn e2e_a_block_that_is_used_again_reserves_nothing() {
    const BLOCKS: i64 = 40;
    let mut file = header();
    let tags = || vec![("name", "1"), ("building", "yes")];
    for kind in [Kind::Way, Kind::Relation] {
        for block in 0..BLOCKS {
            let (mut texts, mut map) = (Table(vec![""]), Map::default());
            // All of them have two bytes, so that no blob is larger than the first.
            for id in 1000 + 100 * block..1100 + 100 * block {
                match kind {
                    Kind::Way => map.ways.push((id, vec![1, 2, 3], tags())),
                    _ => map.relations.push((id, vec![(Kind::Way, 1, "outer"), (Kind::Node, 2, "")], tags())),
                }
            }
            let group = group(&map, &mut texts, [100, 0, 0]);
            file.extend(blob("OSMData", &[texts.write(), group].concat()));
        }
    }
    let (mut block, mut open) = (Block::default(), File::new(&file, usize::MAX).unwrap());
    let mut reserved = Vec::new();
    for i in 0..2 * BLOCKS {
        let scope = AllocScope::begin();
        assert_eq!(open.next(&mut block), Ok(true));
        if scope.allocs() > 0 {
            reserved.push(i);
        }
        assert_eq!(block.ways().len() + block.relations().len(), 100);
    }
    assert_eq!(reserved, [0, BLOCKS]);
}

/// A file cannot make its reader hold more than the caller allows: not by
/// filling a blob with the one kind of list that takes up most, nor by doing so
/// with one kind after the other.
#[test]
fn e2e_nobody_holds_more_than_the_limit() {
    const N: usize = 20_000;
    let zeros = |n: usize| vec![0; n];
    let ids = |first: i64, n: usize| [differences([first]), vec![2; n - 1]].concat();
    let (nothing, a) = (put(1, &put(1, b"")), put(1, &put(1, b"a")));
    let way = |fields: &[Vec<u8>]| put(2, &put(3, &fields.concat()));
    // What there can be most of in a blob of a given size.
    let kinds: Vec<(&str, Vec<u8>)> = vec![
        ("nodes", put(2, &put(2, &[list(1, ids(1, N)), put(8, &zeros(N)), put(9, &zeros(N))].concat()))),
        ("tags of nodes", {
            let tags: Vec<u8> = [vec![1; 2 * N], vec![0]].concat();
            let texts = put(1, &[put(1, b""), put(1, b"a")].concat());
            [texts, put(2, &put(2, &[list(1, ids(N as i64 + 1, 1)), put(8, &zeros(1)), put(9, &zeros(1)), put(10, &tags)].concat()))]
                .concat()
        }),
        ("texts of nothing", put(1, &put(1, b"").repeat(N))),
        ("one text", put(1, &put(1, &vec![b'a'; 3 * N]))),
        ("tags of a way", [nothing.clone(), way(&[num(1, 1), put(2, &zeros(N)), put(3, &zeros(N))])].concat()),
        ("nodes of a way", way(&[num(1, 2), list(8, [vec![2], vec![0; 3 * N]].concat())])),
        ("ways of nothing", put(2, &(3..N as u64).flat_map(|id| put(3, &num(1, id))).collect::<Vec<_>>())),
        ("members", {
            let ids = [&[2][..], &zeros(N - 1)].concat();
            [a, put(2, &put(4, &[num(1, 1), put(8, &zeros(N)), put(9, &ids), put(10, &zeros(N))].concat()))].concat()
        }),
        ("relations of nothing", put(2, &(2..N as u64).flat_map(|id| put(4, &num(1, id))).collect::<Vec<_>>())),
    ];
    let file = |data: &[&Vec<u8>]| [header(), data.iter().flat_map(|data| framed("OSMData", &put(1, data))).collect()].concat();
    let refused = Err(Refused { at: header().len(), why: Why::TooLarge });
    // Unpacked.
    let header_size = [put(4, b"OsmSchema-V0.6"), put(4, b"DenseNodes")].concat().len();
    let (mut limits, mut sum) = (Vec::new(), 0);
    for (name, data) in &kinds {
        let one = file(&[data]);
        // What a block needs for it.
        let (scope, mut block) = (HeldScope::begin(), Block::default());
        assert_eq!(File::new(&one, usize::MAX).unwrap().next(&mut block), Ok(true), "{name}");
        let needed = scope.bytes() as usize;
        drop(block);
        assert!(needed > 40_000 && needed <= 8 * data.len(), "{name}: {needed} bytes for {}", data.len());
        // As much is enough, together with as much for the blob; less is not, and
        // then nothing is reserved for the block.
        let limit = needed.max(data.len());
        let (scope, mut block) = (HeldScope::begin(), Block::default());
        assert_eq!(File::new(&one, limit).unwrap().next(&mut block), Ok(true), "{name}");
        assert_eq!(scope.peak() as usize, data.len() + needed, "{name}");
        drop((scope, block));
        let (scope, mut block) = (HeldScope::begin(), Block::default());
        assert_eq!(File::new(&one, limit - 1).unwrap().next(&mut block), refused, "{name}");
        let blob = if limit > data.len() { data.len() } else { header_size };
        assert_eq!(scope.peak() as usize, blob, "{name}");
        limits.push(limit);
        sum += needed;
    }
    // One after the other, in the order of a file. What one of them needed goes
    // when the next needs the room.
    let (all, limit) = (file(&kinds.iter().map(|kind| &kind.1).collect::<Vec<_>>()), limits.into_iter().max().unwrap());
    assert!(sum > 3 * limit, "{sum} for all, {limit} for one");
    let (scope, mut block) = (HeldScope::begin(), Block::default());
    let mut open = File::new(&all, limit).unwrap();
    for (name, _) in &kinds {
        assert_eq!(open.next(&mut block), Ok(true), "{name}");
    }
    assert!(scope.peak() as usize <= 2 * limit, "{} held, {limit} allowed for each", scope.peak());
    assert_eq!(open.next(&mut block), Ok(false));
}
