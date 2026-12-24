//! What the program keeps on the disk of somebody whom it asks: that it comes back as it was, and that
//! nothing else is let in.
#![forbid(unsafe_code)]

use atlas_gate::{KEPT, Kept, Refused, Why, kept};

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

/// CRC-32, bit by bit, as its definition has it.
fn crc(bytes: &[u8]) -> u32 {
    !bytes
        .iter()
        .fold(!0u32, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |sum, _| if sum & 1 == 1 { sum >> 1 ^ 0xedb8_8320 } else { sum >> 1 }))
}

/// The file with a sum that fits, whatever is in it.
fn summed(all: &[u8]) -> Vec<u8> {
    [all, &crc(all).to_le_bytes()].concat()
}

const DAY: i64 = 86_400;
const NOON: i64 = 20_811 * DAY + DAY / 2;

fn example() -> Kept<'static> {
    let (asked, again, answered, used) = (NOON, NOON + 3600, NOON - 60, NOON + 7200);
    Kept { asked, again, answered, used, doubted: NOON - 9, failures: 2, refusals: 3, answer: b"{}" }
}

#[test]
fn e2e_what_is_kept_comes_back() {
    // Written out by hand once.
    let hand = [
        &b"KEPT\0\0\0\x01kp\0\0\0\0\0\0"[..],
        &NOON.to_le_bytes(),
        &(NOON + 3600).to_le_bytes(),
        &(NOON - 60).to_le_bytes(),
        &(NOON + 7200).to_le_bytes(),
        &(NOON - 9).to_le_bytes(),
        &[2, 0, 0, 0, 3, 0, 0, 0],
        b"{}",
    ];
    assert_eq!(example().bytes("kp"), summed(&hand.concat()));
    let mut r = Random(52);
    for n in 0..5000 {
        let answer: Vec<u8> = (0..r.below(3) * r.below(200)).map(|_| r.next() as u8).collect();
        let asked = r.below(1 << 40) as i64 + 1;
        let answered = if answer.is_empty() { 0 } else { 1 + r.below(asked as u64) as i64 };
        let again = asked + r.below(37 * DAY as u64 + 1) as i64;
        let (used, doubted) = (asked + r.below(DAY as u64 + 1) as i64, r.below(asked as u64 + 1) as i64);
        let (failures, refusals) = (r.next() as u32, r.next() as u32);
        let there = Kept { asked, again, answered, used, doubted, failures, refusals, answer: &answer };
        let name = ["kp", "quakes", "eight888"][r.below(3) as usize];
        let file = there.bytes(name);
        assert_eq!(file.len(), KEPT + answer.len());
        assert_eq!(kept(&file, name), Ok(there), "{n}");
    }
}

#[test]
fn e2e_every_broken_rule_of_what_is_kept_is_named() {
    let good = example().bytes("kp");
    let of = |change: &dyn Fn(&mut Kept)| {
        let mut there = example();
        change(&mut there);
        there.bytes("kp")
    };
    let changed = |at: usize, byte: u8| {
        let mut all = good[..good.len() - 4].to_vec();
        all[at] = byte;
        summed(&all)
    };
    let bad = Why::Malformed;
    let (waits, came) = (bad("a time to wait that nobody waits"), bad("an answer that came at another time than it can have"));
    let (used, doubt) = (bad("more questions than a day has"), bad("a doubt from another time than it can be"));
    let cases: [(&str, Vec<u8>, usize, Why); 20] = [
        ("another file", changed(0, b'k'), 0, bad("something else than what the program keeps")),
        ("the next version", changed(7, 2), 7, Why::Unsupported("another version than 1")),
        ("of somebody else", example().bytes("quakes"), 8, bad("kept of somebody else")),
        ("something behind the name", changed(15, 1), 8, bad("kept of somebody else")),
        ("asked before 1970", of(&|k| (k.asked, k.again) = (-1, 0)), 24, waits),
        ("again before it was asked", of(&|k| k.again = NOON - 1), 24, waits),
        ("asked at the end of all times", of(&|k| (k.asked, k.again) = (i64::MAX, i64::MAX)), 24, waits),
        ("asked a second after the last one", of(&|k| (k.asked, k.again) = ((1 << 40) + 1, (1 << 40) + 1)), 24, waits),
        ("again after more than a month", of(&|k| k.again = NOON + 37 * DAY + 1), 24, waits),
        ("never again", of(&|k| k.again = i64::MAX), 24, waits),
        ("again long ago", of(&|k| k.again = i64::MIN), 24, waits),
        ("answered before it was asked", of(&|k| k.answered = NOON + 1), 32, came),
        ("answered before 1970", of(&|k| k.answered = -1), 32, came),
        ("an answer from no time", of(&|k| k.answered = 0), 32, came),
        ("no answer from some time", of(&|k| k.answer = b""), 32, came),
        ("a day is used up before it was asked", of(&|k| k.used = NOON - 1), 40, used),
        ("more than a day is used up", of(&|k| k.used = NOON + DAY + 1), 40, used),
        ("used up for ever", of(&|k| k.used = i64::MAX), 40, used),
        ("doubted after it was asked", of(&|k| k.doubted = NOON + 1), 48, doubt),
        ("doubted before 1970", of(&|k| k.doubted = -1), 48, doubt),
    ];
    for (name, file, at, why) in cases {
        assert_eq!(kept(&file, "kp"), Err(Refused { at, why }), "{name}");
    }
}

/// A program that ends while it writes leaves the beginning of a file.
#[test]
fn e2e_what_was_kept_in_part_is_not_let_in() {
    let good = Kept { answer: &[b'x'; 300], ..example() }.bytes("kp");
    assert!(kept(&good, "kp").is_ok());
    for cut in 0..good.len() {
        let why = kept(&good[..cut], "kp").expect_err("half a file").why;
        assert!(matches!(why, Why::Truncated | Why::Damaged), "cut at {cut}: {why:?}");
    }
    // The system may have made room for all of it, and filled that with zeros.
    for cut in 0..good.len() - 4 {
        let mut file = good.clone();
        file[cut..].fill(0);
        assert!(kept(&file, "kp").is_err(), "nothing from {cut} on");
    }
    for bit in 0..good.len() * 8 {
        let mut file = good.clone();
        file[bit / 8] ^= 1 << (bit % 8);
        assert!(kept(&file, "kp").is_err(), "bit {bit}");
    }
}

/// Whoever writes a sum that fits can write what they like. What is let in even then is something that the
/// program could have written, to the last byte.
#[test]
fn e2e_whatever_is_in_the_file_it_cannot_stop_the_program() {
    let good = example().bytes("kp");
    let (mut r, mut let_in) = (Random(8), 0);
    for _ in 0..100_000 {
        let mut all = good[..good.len() - 4].to_vec();
        for _ in 0..1 + r.below(3) {
            let at = r.below(all.len() as u64) as usize;
            all[at] = if r.below(2) == 0 { r.next() as u8 } else { all[at] ^ 1 << r.below(8) };
        }
        if r.below(10) == 0 {
            all.truncate(r.below(all.len() as u64) as usize);
        }
        let file = summed(&all);
        if let Ok(there) = kept(&file, "kp") {
            let_in += 1;
            assert_eq!(there.bytes("kp"), file);
            assert!((0..=1 << 40).contains(&there.asked) && (0..=37 * DAY).contains(&(there.again - there.asked)));
            assert!((0..=DAY).contains(&(there.used - there.asked)) && there.answered.max(there.doubted) <= there.asked);
        }
    }
    assert!((1000..90_000).contains(&let_in), "{let_in}");
}
