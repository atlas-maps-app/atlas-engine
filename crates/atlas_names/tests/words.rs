//! Names and letters as numbers for the GPU, word for word, and what cannot be written that way.
#![forbid(unsafe_code)]

use atlas_geo::Place;
use atlas_geo::names::{Kind, LONGEST, Name, Names as Given};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};
use atlas_names::{MAX_LETTERS, MAX_WORDS, Names};
use atlas_text::{Image, Letters};

#[global_allocator]
static HEAP: CountingAlloc = CountingAlloc;

/// The middle one of three by three samples is ink, or whatever is said.
fn image(character: char, advance: u16, samples: &[u8]) -> Image<'_> {
    let (from, size) = if samples.is_empty() { ([0; 2], [0; 2]) } else { ([-1, 2], [3; 2]) };
    Image { character, advance, from, size, samples }
}

fn letters(all: &[Image]) -> Letters {
    let mut letters = Letters::with_room(all.len(), 0);
    all.iter().for_each(|letter| letters.push(*letter).expect("a letter"));
    letters
}

fn names(all: &[(Kind, &str)]) -> Given {
    let mut names = Given::with_room(all.len(), 0);
    let place = Place::from_degrees(1.0, 2.0).expect("a place");
    all.iter().for_each(|(kind, text)| names.push(Name { kind: *kind, rank: 3, fills: 4, place, text }).expect("a name"));
    names
}

const INK: [u8; 9] = [0, 0, 0, 0, 200, 0, 0, 0, 0];

#[test]
fn names_and_letters_become_these_words() {
    let wide = [0, 0, 0, 0, 0, 0, 7, 8, 9, 0, 0, 0, 0, 0, 0];
    let letters = letters(&[
        image(' ', 100, &[]),
        image('a', 300, &INK),
        Image { size: [5, 3], from: [-3, -2], ..image('b', 400, &wide) },
        image('•', 500, &INK),
    ]);
    let given = names(&[(Kind::Country, "ab a"), (Kind::Town, "b")]);
    let (names, words) = Names::new(&given, &letters).expect("names");
    assert_eq!((names.len(), names.is_empty(), words.begin()), (2, false, 17));
    let word = |bytes: [u8; 4]| u32::from_le_bytes(bytes);
    let none = u32::MAX;
    // Heads: where the samples are, in bytes, and where the first of them is and how many there are.
    let (a, b, dot) = (32, 32 + 9, 32 + 9 + 15);
    let mut expected = vec![32, 0, a, word([255, 2, 3, 3]), b, word([253, 254, 5, 3]), dot, word([255, 2, 3, 3])];
    // The samples, one behind the other, four in a word.
    let samples: Vec<u8> = [&INK[..], &wide, &INK, &[0; 3]].concat();
    expected.extend(samples.chunks_exact(4).map(|four| word([four[0], four[1], four[2], four[3]])));
    // The names: nothing is there of a space, and a town has a dot, 192 units behind which its name begins.
    expected.extend([none, 1, 2 | 300 << 16, 1 | 800 << 16, none, 3, 2 | 692 << 16, none]);
    assert_eq!(words.words(), expected);

    // The name of a sea is written as that of a country is.
    let sea = self::names(&[(Kind::Sea, "ab a"), (Kind::Town, "b")]);
    assert_eq!(Names::new(&sea, &letters).expect("names").1.words(), expected);

    // Other words have another number, the same words the same.
    let id = |given: &Given| Names::new(given, &letters).expect("names").1.id();
    assert_eq!(id(&given), words.id());
    let others = [names_of("ab b"), names_of("ab"), names_of("ba a")].map(|given| id(&given));
    assert!(others.iter().all(|id| *id != words.id() && *id != 0), "{others:?}");
}

fn names_of(text: &str) -> Given {
    names(&[(Kind::Country, text), (Kind::Town, "b")])
}

#[test]
fn no_names_are_no_error() {
    let (names, words) = Names::new(&names(&[]), &letters(&[image('•', 1, &INK)])).expect("no names");
    assert!(names.is_empty() && words.words().last() == Some(&u32::MAX) && words.begin() as usize == words.words().len() - 1);
}

#[test]
fn what_cannot_be_written_is_refused() {
    let refused = |given: &[(Kind, &str)], all: &[Image]| Names::new(&names(given), &letters(all)).err();
    let (a, dot) = (image('a', 300, &INK), image('•', 500, &INK));
    assert_eq!(refused(&[(Kind::Country, "a")], &[a, dot]), None);
    // A letter that is not there. The dot has to be there even if there is no town.
    let missing = Some("names with a letter that there is no image of");
    assert_eq!(refused(&[(Kind::Country, "ab")], &[a, dot]), missing);
    assert_eq!(refused(&[(Kind::Country, "a a")], &[a, dot]), missing);
    assert_eq!(refused(&[(Kind::Country, "a")], &[a]), missing);
    // A dot that nobody sees is no mark. (A sample of 168 is on the edge of the ink.)
    let unseen = Some("a mark of which nothing is to be seen");
    assert_eq!(refused(&[], &[a, image('•', 500, &[0, 0, 0, 0, 168, 0, 0, 0, 0])]), unseen);
    assert_eq!(refused(&[], &[a, image('•', 500, &[0, 0, 0, 0, 169, 0, 0, 0, 0])]), None);
    // The longest name there can be, of letters as wide as they can be so that its end is still a number.
    let long = "a".repeat(LONGEST);
    let as_wide = |advance: u16, dot: u16| refused(&[(Kind::Town, &long)], &[image('a', advance, &INK), image('•', dot, &INK)]);
    let (most, rest) = ((65_535 - 192) / 63, (65_535 - 192) % 63);
    assert_eq!(as_wide(most, rest), None);
    assert_eq!(as_wide(most, rest + 1), Some("a name that is too long"));
    assert_eq!(as_wide(1, u16::MAX), Some("a name that is too long"));
    assert_eq!(MAX_LETTERS, 64);
}

/// The most words that there can be are given out for letters as well as for names, and one more is
/// refused before any memory is taken. Else it is asked for twice, and to the byte: for the words, and
/// for the list of places.
#[test]
fn there_is_an_end_to_how_many_there_can_be() {
    let small = letters(&[image('a', 1, &INK), image('•', 1, &INK)]);
    // (Two for each letter, their samples, and a name of one letter has one more behind it. That of a
    // town has the dot, too.)
    for (kind, each) in [(Kind::Country, 2), (Kind::Town, 3)] {
        let of = |count: usize| {
            let mut names = Given::with_room(count, count);
            let place = Place::from_degrees(1.0, 2.0).expect("a place");
            (0..count).for_each(|_| names.push(Name { kind, rank: 0, fills: 1, place, text: "a" }).expect("a name"));
            let (asked, held) = (AllocScope::begin(), HeldScope::begin());
            let made = Names::new(&names, &small).map(|(_, words)| words.words().len());
            (made, asked.allocs(), held.peak() as usize)
        };
        let most = (MAX_WORDS - 4 - 18 / 4 - 2) / each;
        let (words, times, bytes) = of(most);
        let words = words.expect("as many as there can be");
        assert!(words <= MAX_WORDS && words + each >= MAX_WORDS, "{words}");
        assert_eq!((times, bytes), (2, 4 * words + 40 * most), "{kind:?}");
        assert_eq!(of(most + 1), (Err("more names and letters than there is room for"), 0, 0));
    }
}
