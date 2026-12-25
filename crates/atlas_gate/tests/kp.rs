//! Answers with the Kp index, written here after GFZ's description of them, right and with one thing
//! wrong. What is let in is compared with what a reader of all of JSON finds in it.
#![forbid(unsafe_code)]

use atlas_gate::{HTTP_HEAD, Kp, KpIndex, Refused, Why, http, kp_index};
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

const HOUR: i64 = 3600;
/// Midnight at the beginning of 24 December 2026 in UTC, as `date -u -r` has it.
const EVE: i64 = 1_798_070_400;

/// Two days, of the second one what there is at half past seven in the morning.
const ANSWER: &str = concat!(
    r#"{"meta":{"source":"GFZ Potsdam","license":"CC BY 4.0"},"#,
    r#""datetime":["2026-12-23T00:00:00Z","2026-12-23T03:00:00Z","2026-12-23T06:00:00Z","2026-12-23T09:00:00Z","#,
    r#""2026-12-23T12:00:00Z","2026-12-23T15:00:00Z","2026-12-23T18:00:00Z","2026-12-23T21:00:00Z","#,
    r#""2026-12-24T00:00:00Z","2026-12-24T03:00:00Z","2026-12-24T06:00:00Z"],"#,
    r#""Kp":[0,0.333,0.667,1,2.333,3.0,8.667,9.000,4.333,5.667,-1],"#,
    r#""status":["def","def","def","def","pre","pre","pre","pre","pre","pre","pre"]}"#
);

/// The numbers of an answer at the moments at which they are the newest ones.
fn all(index: &KpIndex) -> Vec<(i64, u8)> {
    let hours = (-24..=48).step_by(3).map(|h| EVE + h * HOUR);
    hours.filter_map(|begins| index.at(begins).filter(|kp| kp.begins == begins)).map(|kp| (kp.begins, kp.thirds)).collect()
}

#[test]
fn e2e_the_numbers_of_an_answer_come_out_in_thirds() {
    let index = kp_index(ANSWER.as_bytes()).unwrap();
    let thirds = [0, 1, 2, 3, 7, 9, 26, 27, 13, 17];
    assert_eq!(all(&index), (0..).zip(thirds).map(|(n, thirds)| (EVE - 24 * HOUR + n * 3 * HOUR, thirds)).collect::<Vec<_>>());
    assert_eq!(index.last(), Some(Kp { begins: EVE + 3 * HOUR, thirds: 17 }));
    // GFZ writes a third as 0.333, two of them as 0.667.
    for (thirds, written) in (0..=27).zip((0..10).flat_map(|n| [f64::from(n), f64::from(n) + 0.333, f64::from(n) + 0.667])) {
        let value = Kp { begins: 0, thirds }.value();
        assert!((f64::from(value) - written).abs() < 4e-4, "{thirds} thirds are {value}, not {written}");
        for text in [format!("{written:.3}"), format!("{written}"), format!("{written:?}")] {
            let answer = format!(r#"{{"datetime":["2026-12-24T00:00:00Z"],"Kp":[{text}]}}"#);
            assert_eq!(kp_index(answer.as_bytes()).unwrap().at(EVE), Some(Kp { begins: EVE, thirds }), "{text}");
        }
    }
}

/// As the server really answers: every sign of the first real answer, but for the numbers, the days and the times, which are made
/// up. (It was asked at 08:29. The last of these numbers is for three hours that were not over then.)
const REAL_HEAD: &str = "HTTP/1.1 200 OK\r\nDate: Sun, 14 Mar 2027 08:29:31 GMT\r\nServer: Apache/2.4.99 (Debian)\r\n\
    Content-Length: 466\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n";
const REAL: &str = concat!(
    r#"{"Kp":[2.667,4.0,3.333,5.667,1.0,0.333,6.333,2.0,1.667,3.667,7.333],"#,
    r#""datetime":["2027-03-13T00:00:00Z","2027-03-13T03:00:00Z","2027-03-13T06:00:00Z","2027-03-13T09:00:00Z","#,
    r#""2027-03-13T12:00:00Z","2027-03-13T15:00:00Z","2027-03-13T18:00:00Z","2027-03-13T21:00:00Z","#,
    r#""2027-03-14T00:00:00Z","2027-03-14T03:00:00Z","2027-03-14T06:00:00Z"],"#,
    r#""meta":{"license":"CC BY 4.0","source":"GFZ Potsdam"},"#,
    r#""status":["pre","pre","pre","pre","pre","pre","pre","pre","pre","pre","pre"]}"#,
    "\n"
);

#[test]
fn e2e_an_answer_as_the_server_gives_it_is_read() {
    let mut received = format!("{REAL_HEAD}{REAL}").into_bytes();
    assert_eq!((REAL_HEAD.len(), REAL.len(), received.len()), (160, 466, 626));
    let answer = http(&mut received, 4096).expect("an answer");
    assert_eq!((answer.status, answer.pause, answer.length), (200, None, 466));
    assert!(REAL_HEAD.len() < HTTP_HEAD);
    let index = kp_index(&received[..answer.length]).expect("the index");
    // 13 March 2027, as `date -u -j` has it.
    let begins = 1_804_896_000;
    assert_eq!(index.begins(), begins);
    let thirds = [8, 12, 10, 17, 3, 1, 19, 6, 5, 11, 22];
    let hours = (0..).step_by(3).map(|hour| begins + hour * HOUR);
    for (begins, thirds) in hours.zip(thirds) {
        assert_eq!(index.at(begins), Some(Kp { begins, thirds }));
    }
    let last = begins + 30 * HOUR;
    assert_eq!(index.last(), Some(Kp { begins: last, thirds: 22 }));
    // The number of the hours that are running is shown, and asked for again when they are over.
    let asked = last + 2 * HOUR + 29 * 60;
    assert_eq!((index.at(asked), index.next(asked)), (index.last(), Some(last + 3 * HOUR)));
}

/// It is asked again when an interval is over: the one that is running, if there is a number for it already, or
/// else the one that follows the last one with a number.
#[test]
fn e2e_a_newer_number_is_there_when_an_interval_is_over() {
    // The last number is that of 3 to 6 o'clock.
    let index = kp_index(ANSWER.as_bytes()).unwrap();
    let next = |hours: i64, seconds: i64| (index.next(EVE + hours * HOUR + seconds).unwrap() - EVE) / HOUR;
    assert_eq!([next(3, 0), next(4, 0), next(6, -1)], [6, 6, 6], "it is a number for hours that are not over");
    assert_eq!([next(6, 0), next(7, 0), next(9, -1)], [9, 9, 9], "they are over, and the next ones are not");
    assert_eq!([next(9, 0), next(12, 0), next(40, 0)], [9, 9, 9], "it is late");
    // Numbers for what has not begun make nobody wait for the end of that.
    assert_eq!([next(0, 0), next(-1, 0), next(-3, -1)], [3, 0, -3]);
    let none = kp_index(br#"{"datetime":["2026-12-24T00:00:00Z"],"Kp":[null]}"#).unwrap();
    assert_eq!(none.next(EVE), None);
}

/// A number counts from the beginning of its interval until nine hours after that.
#[test]
fn e2e_a_number_is_shown_as_long_as_it_says_something() {
    let index = kp_index(ANSWER.as_bytes()).unwrap();
    let at = |moment: i64| index.at(moment).map(|kp| (kp.begins - EVE) / HOUR);
    assert_eq!(at(EVE - 24 * HOUR - 1), None, "before the first one");
    assert_eq!(at(EVE - 24 * HOUR), Some(-24));
    assert_eq!(at(EVE - 1), Some(-3), "what is said of the time to come does not count");
    assert_eq!(at(EVE), Some(0));
    assert_eq!(at(EVE + 3 * HOUR - 1), Some(0));
    assert_eq!(at(EVE + 3 * HOUR), Some(3));
    assert_eq!(at(EVE + 7 * HOUR), Some(3), "there is none yet from six o'clock on");
    assert_eq!(at(EVE + 12 * HOUR - 1), Some(3));
    assert_eq!(at(EVE + 12 * HOUR), None, "too old");
    assert_eq!((at(i64::MIN), at(i64::MAX)), (None, None));
    // Without any number, and without any interval.
    for nothing in [r#"{"datetime":["2026-12-24T00:00:00Z"],"Kp":[null]}"#, r#"{"datetime":[],"Kp":[],"status":[]}"#] {
        let index = kp_index(nothing.as_bytes()).unwrap();
        assert_eq!((index.at(EVE), index.last()), (None, None), "{nothing}");
    }
}

/// Every day of 300 years, at every hour, by a calendar that counts one after the other.
#[test]
fn e2e_a_time_is_the_one_that_a_calendar_has() {
    let (mut day, mut found) = (0, 0);
    for year in 1970..2270 {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        for (month, long) in [31, 28 + i64::from(leap), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31].into_iter().enumerate() {
            for date in 0..=32 {
                let is_one = (1..=long).contains(&date);
                let hour = [0, 3, 6, 9, 12, 15, 18, 21][(date % 8) as usize];
                let answer = format!(r#"{{"datetime":["{year}-{:02}-{date:02}T{hour:02}:00:00Z"],"Kp":[1]}}"#, month + 1);
                let begins = kp_index(answer.as_bytes()).ok().and_then(|index| index.last()).map(|kp| kp.begins);
                assert_eq!(begins, is_one.then_some((day + date - 1) * 24 * HOUR + hour * HOUR), "{answer}");
                found += i64::from(is_one);
            }
            day += long;
        }
    }
    // 365 for each, and 73 more: 75 are divided by four, and 2100 and 2200 have none.
    assert_eq!((found, day), (109_573, 109_573));
}

#[test]
fn e2e_every_broken_rule_of_an_answer_is_named() {
    let good =
        r#"{"metadata":{"a":"b"},"datetime":["2026-12-24T00:00:00Z","2026-12-24T03:00:00Z"],"Kp":[2.333,-1.000],"status":["pre","def"]}"#;
    let right = kp_index(good.as_bytes()).unwrap();
    assert_eq!(all(&right), [(EVE, 7)]);
    let (bad, rare) = (Why::Malformed, Why::Unsupported);
    let (no_text, other) = (bad("a text with other signs"), bad("something else than what comes next"));
    let (no_time, late) = (bad("a time that is none"), bad("a time that does not follow the one before it"));
    let (no_number, no_kp) = (bad("a number that is none"), bad("a number that the index does not have"));
    let (key, twice) = (rare("a key that is not known"), bad("a key that is there twice"));
    let (first, second) = ("\"2026-12-24T00:00:00Z\"", "\"2026-12-24T03:00:00Z\"");
    // What is replaced by what, and how far into it, or behind it, something is noticed.
    let cases: &[(&str, &str, &str, usize, Why)] = &[
        ("no object", "{\"metadata", "[\"metadata", 0, other),
        ("a key without quotes", "\"Kp\"", "Kp", 0, other),
        ("another key", "\"Kp\"", "\"kp\"", 0, key),
        ("a key too many", "\"Kp\"", "\"ap\":[2,3],\"Kp\"", 0, key),
        ("a key twice", "\"status\"", "\"Kp\":[1,1],\"status\"", 0, twice),
        ("what is said about it twice", "\"datetime\"", "\"meta\":{\"a\":\"b\"},\"datetime\"", 0, twice),
        ("a key in secret writing", "\"Kp\"", "\"\\u004bp\"", 1, no_text),
        ("a sign that is not ASCII", "\"a\"", "\"\u{e4}\"", 1, no_text),
        ("a line break in a text", "\"a\"", "\"\n\"", 1, no_text),
        ("a number where a text should be", "\"b\"", "1", 0, other),
        ("a comma at the end of what is said about it", "\"b\"}", "\"b\",}", 4, other),
        ("nothing said about it", "{\"a\":\"b\"}", "{}", 1, other),
        ("a number instead of a list", "[2.333,-1.000]", "2.333", 0, other),
        ("a list in a list", "[2.333", "[[2.333", 1, no_number),
        ("a comma too many", "-1.000]", "-1.000,]", 7, no_number),
        ("a comma alone", "[2.333", "[,2.333", 1, no_number),
        ("no comma", "2.333,-1", "2.333 -1", 6, other),
        ("a number less", ",-1.000", "", 0, bad("lists of different lengths")),
        ("a state less", ",\"def\"", "", 0, bad("lists of different lengths")),
        ("a time less", ",\"2026-12-24T03:00:00Z\"", "", 0, bad("lists of different lengths")),
        ("no numbers", "\"Kp\":[2.333,-1.000],", "", 0, Why::Missing),
        ("another state", "\"def\"", "\"now\"", 0, rare("a state that is not known")),
        ("ten", "2.333", "10", 1, other),
        ("more than nine", "2.333", "9.333", 0, no_kp),
        ("less than nothing", "2.333", "-2", 0, no_kp),
        ("minus nothing", "2.333", "-0", 0, no_kp),
        ("nearly none", "-1.000", "-1.001", 0, no_kp),
        ("no third", "2.333", "2.5", 0, no_kp),
        ("nearly a third", "2.333", "2.332", 0, no_kp),
        ("a third with fewer digits", "2.333", "2.33", 0, no_kp),
        ("a third with more digits", "2.333", "2.3333", 5, other),
        ("no digit behind the point", "2.333", "2.", 2, no_number),
        ("no digit before the point", "2.333", ".333", 0, no_number),
        ("an exponent", "2.333", "2e0", 1, other),
        ("a sign that nobody needs", "2.333", "+2", 0, no_number),
        ("a sign alone", "2.333", "-", 1, no_number),
        ("no number", "2.333", "NaN", 0, no_number),
        ("nearly nothing", "2.333", "nul", 3, no_number),
        ("a number as a text", "2.333", "\"2.333\"", 0, no_number),
        ("the same time twice", second, first, 0, late),
        ("a time that is missing", second, "\"2026-12-24T06:00:00Z\"", 0, late),
        ("the times the other way round", first, "\"2026-12-24T06:00:00Z\"", 23, late),
        ("an hour at which none begins", first, "\"2026-12-24T01:00:00Z\"", 0, no_time),
        ("an hour too many", first, "\"2026-12-24T24:00:00Z\"", 0, no_time),
        ("half an hour", first, "\"2026-12-24T00:30:00Z\"", 0, no_time),
        ("a second", first, "\"2026-12-24T00:00:01Z\"", 0, no_time),
        ("a month too many", first, "\"2026-13-24T00:00:00Z\"", 0, no_time),
        ("no month", first, "\"2026-00-24T00:00:00Z\"", 0, no_time),
        ("a day too many", first, "\"2026-11-31T00:00:00Z\"", 0, no_time),
        ("another time than that of Greenwich", first, "\"2026-12-24T00:00:00+01:00\"", 0, no_time),
        ("no time zone", first, "\"2026-12-24T00:00:00\"", 0, no_time),
        ("a space in a time", first, "\"2026-12-24 00:00:00Z\"", 0, no_time),
        ("no time", first, "\"\"", 0, no_time),
        ("something behind it", "\"def\"]}", "\"def\"]}{", 7, bad("more after the end")),
    ];
    for (name, from, to, noticed, why) in cases {
        assert_eq!(good.matches(from).count(), 1, "{name}: {from} is not there once");
        let answer = good.replace(from, to);
        let at = good.find(from).unwrap() + noticed;
        // (Of what is missing it is only known at the end.)
        let at = if [Why::Missing, bad("lists of different lengths")].contains(why) { answer.len() } else { at };
        assert_eq!(kp_index(answer.as_bytes()), Err(Refused { at, why: *why }), "{name}: {answer}");
    }
    // As many as two days have, and not one more.
    let many = |n: usize| {
        let time = |i: usize| format!("\"2026-12-{:02}T{:02}:00:00Z\"", 24 + i / 8, i % 8 * 3);
        format!(r#"{{"Kp":[{}],"datetime":[{}]}}"#, vec!["1"; n].join(","), (0..n).map(time).collect::<Vec<_>>().join(","))
    };
    assert_eq!(kp_index(many(16).as_bytes()).map(|index| index.last()), Ok(Some(Kp { begins: EVE + 45 * HOUR, thirds: 3 })));
    assert_eq!(kp_index(many(17).as_bytes()), Err(Refused { at: 7 + 2 * 16, why: Why::TooLarge }));
    // What is allowed: any order, no states, space between things and at the end.
    let spaced = "\n{ \"Kp\" : [ 2.333 , null\t] ,\r\n\"datetime\":[\"2026-12-24T00:00:00Z\",\"2026-12-24T03:00:00Z\"] } \n";
    assert_eq!(kp_index(spaced.as_bytes()), Ok(right));
}

/// All of JSON, as far as it can be in an answer: the reader that the one of the gate is held against. It
/// is lenient on purpose, and knows nothing of Kp.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Null,
    Number(f64),
    Text(String),
    List(Vec<Value>),
    Object(Vec<(String, Value)>),
}

fn json(text: &mut &str) -> Option<Value> {
    fn take(text: &mut &str, what: char) -> Option<()> {
        *text = text.trim_start().strip_prefix(what)?;
        Some(())
    }
    *text = text.trim_start();
    match text.chars().next()? {
        '"' => {
            let (inside, rest) = text[1..].split_once('"')?;
            *text = rest;
            Some(Value::Text(inside.to_string()))
        }
        open @ ('[' | '{') => {
            let (is_list, close) = (open == '[', if open == '[' { ']' } else { '}' });
            let (mut list, mut object) = (Vec::new(), Vec::new());
            take(text, open)?;
            while take(text, close).is_none() {
                if !(list.is_empty() && object.is_empty()) {
                    take(text, ',')?;
                }
                if is_list {
                    list.push(json(text)?);
                } else {
                    let Value::Text(key) = json(text)? else { return None };
                    take(text, ':')?;
                    object.push((key, json(text)?));
                }
            }
            Some(if is_list { Value::List(list) } else { Value::Object(object) })
        }
        _ => {
            let (word, rest) = text.split_at(text.find([',', ']', '}', ' ', '\n', '\t', '\r']).unwrap_or(text.len()));
            *text = rest;
            if word == "null" { Some(Value::Null) } else { word.parse().ok().map(Value::Number) }
        }
    }
}

/// The numbers in an answer and the hours for which they are, if it is one. In seconds and thirds.
fn judged(answer: &[u8]) -> Option<Vec<(String, Option<f64>)>> {
    let mut text = std::str::from_utf8(answer).ok()?;
    let Value::Object(object) = json(&mut text)? else { return None };
    let list = |name: &str| {
        let mut all = object.iter().filter(|(key, _)| key == name);
        match (all.next(), all.next()) {
            (Some((_, Value::List(list))), None) => Some(list.clone()),
            _ => None,
        }
    };
    let (times, numbers) = (list("datetime")?, list("Kp")?);
    let one = |(time, number): (&Value, &Value)| match (time, number) {
        (Value::Text(time), Value::Null) => Some((time.clone(), None)),
        (Value::Text(time), Value::Number(n)) => Some((time.clone(), (*n >= 0.0).then_some(*n))),
        _ => None,
    };
    (text.trim().is_empty() && times.len() == numbers.len()).then(|| times.iter().zip(&numbers).map(one).collect())?
}

/// What the gate lets in is what the lenient reader found, too. `None` if it was refused.
fn agreed(answer: &[u8]) -> Option<Option<Kp>> {
    let scope = AllocScope::begin();
    let read = kp_index(answer);
    assert_eq!(scope.allocs(), 0, "reading an answer allocates");
    let shown = || String::from_utf8_lossy(answer).to_string();
    let index = match read {
        Ok(index) => index,
        Err(refused) => {
            assert!(refused.at <= answer.len(), "{refused}: {}", shown());
            return None;
        }
    };
    let all = judged(answer).unwrap_or_else(|| panic!("let in, and is none: {}", shown()));
    let last = all.iter().rev().find_map(|(time, number)| number.map(|number| (time, number)));
    assert_eq!(index.last().is_some(), last.is_some(), "{}", shown());
    if let (Some(kp), Some((time, number))) = (index.last(), last) {
        assert!((f64::from(kp.value()) - number).abs() < 0.001, "{} for {number}: {}", kp.value(), shown());
        // (The time was compared with a calendar above. Here it is only which one it is.)
        let alone = format!(r#"{{"datetime":["{time}"],"Kp":[0]}}"#);
        assert_eq!(kp_index(alone.as_bytes()).unwrap().last().map(|kp| kp.begins), Some(kp.begins), "{}", shown());
    }
    Some(index.last())
}

#[test]
fn e2e_an_answer_that_is_cut_short_is_incomplete() {
    for cut in 0..ANSWER.len() {
        assert_eq!(kp_index(&ANSWER.as_bytes()[..cut]), Err(Refused { at: cut, why: Why::Truncated }), "cut at {cut}");
    }
}

#[test]
fn e2e_whatever_is_wrong_in_an_answer_nothing_is_made_up() {
    let good = ANSWER.as_bytes();
    let right = agreed(good).expect("a good answer");
    // Every single bit.
    let (mut same, mut others) = (0, 0);
    for bit in 0..good.len() * 8 {
        let mut answer = good.to_vec();
        answer[bit / 8] ^= 1 << (bit % 8);
        match agreed(&answer) {
            Some(last) if last == right => same += 1,
            Some(_) => others += 1,
            None => {}
        }
    }
    // One digit can become another one, and what is said about the whole is not looked at.
    println!("{} bits: {same} change nothing of the newest number, {others} make another one of it", good.len() * 8);
    assert!(same + others < good.len() && others > 0, "{same} and {others}");
    // Pieces that are doubled, left out, moved, or have other bytes in them.
    let mut r = Random(1932);
    let mut let_in = 0;
    for _ in 0..40_000 {
        let mut answer = good.to_vec();
        for _ in 0..1 + r.below(3) {
            let (from, long) = (r.below(answer.len()), 1 + r.below(24));
            let piece = answer[from..(from + long).min(answer.len())].to_vec();
            match r.below(4) {
                0 => drop(answer.drain(from..from + piece.len())),
                1 => drop(answer.splice(from..from, piece)),
                2 => {
                    let to = r.below(answer.len());
                    answer.splice(to..to, piece);
                }
                _ => answer[from] = b"{}[]:,\"\\ 0123456789.-+eEnulTZ\n\0\xff"[r.below(32)],
            }
            if answer.is_empty() {
                answer.push(b'{');
            }
        }
        let_in += usize::from(agreed(&answer).is_some());
    }
    println!("{let_in} of 40,000 changed answers are let in");
    assert!(let_in > 100, "nothing was let in, so nothing was compared: {let_in}");
}

/// Large things take no longer than their size, and no more memory than small ones.
#[test]
fn e2e_a_hostile_answer_is_refused_where_it_begins_to_be_one() {
    let head = r#"{"datetime":[],"Kp":[],"meta":{"a":""#;
    let long = |byte: u8| [head.as_bytes(), &vec![byte; 1 << 20]].concat();
    assert_eq!(kp_index(&long(b'a')), Err(Refused { at: head.len() + (1 << 20), why: Why::Truncated }));
    assert_eq!(kp_index(&long(b'\n')), Err(Refused { at: head.len(), why: Why::Malformed("a text with other signs") }));
    assert_eq!(kp_index(&vec![b'['; 1 << 20]), Err(Refused { at: 0, why: Why::Malformed("something else than what comes next") }));
    assert_eq!(kp_index(&vec![b' '; 1 << 20]), Err(Refused { at: 1 << 20, why: Why::Truncated }));
    let digits = [br#"{"Kp":["#, &vec![b'1'; 1 << 20][..]].concat();
    assert_eq!(kp_index(&digits), Err(Refused { at: 8, why: Why::Malformed("something else than what comes next") }));
    for zeros in 0..100 {
        assert!(kp_index(&vec![0; zeros]).is_err());
    }
}
