//! Answers of servers, written here after RFC 9112, right and with one thing wrong. What is let in is
//! compared with what a lenient reader finds in it that shares nothing with the one of the gate.
#![forbid(unsafe_code)]

use atlas_gate::{Answer, HTTP_HEAD, Refused, Why, http};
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

/// What the gate makes of it: the status, the pause, and the content.
fn read(received: &[u8], most: usize) -> Result<(u16, Option<u32>, Vec<u8>), Refused> {
    let mut room = received.to_vec();
    let scope = AllocScope::begin();
    let answer = http(&mut room, most);
    assert_eq!(scope.allocs(), 0, "reading an answer allocates");
    let Answer { status, pause, length } = answer?;
    assert!(length <= most && length <= received.len(), "{length} bytes of {}", received.len());
    Ok((status, pause, room[..length].to_vec()))
}

/// The answer that RFC 9110 has as its example (section 3.9), with its 51 bytes.
const EXAMPLE: &str = "HTTP/1.1 200 OK\r\nDate: Mon, 27 Jul 2009 12:28:53 GMT\r\nServer: Apache\r\n\
    Last-Modified: Wed, 22 Jul 2009 19:15:56 GMT\r\nETag: \"34aa387-d-1568eb00\"\r\nAccept-Ranges: bytes\r\n\
    Content-Length: 51\r\nVary: Accept-Encoding\r\nContent-Type: text/plain\r\n\r\n\
    Hello World! My content includes a trailing CRLF.\r\n";

/// Content in pieces of these sizes, as RFC 9112 has it in section 7.1.
fn in_pieces(content: &[u8], mut size: impl FnMut() -> usize) -> Vec<u8> {
    let mut out = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    let mut rest = content;
    while !rest.is_empty() {
        let (piece, after) = rest.split_at(size().clamp(1, rest.len()));
        out.extend(format!("{:x}\r\n", piece.len()).bytes());
        out.extend(piece);
        out.extend(b"\r\n");
        rest = after;
    }
    out.extend(b"0\r\n\r\n");
    out
}

#[test]
fn e2e_content_comes_out_as_it_went_in() {
    let content = b"Hello World! My content includes a trailing CRLF.\r\n";
    assert_eq!(read(EXAMPLE.as_bytes(), 51), Ok((200, None, content.to_vec())));
    let mut r = Random(9112);
    for n in 0..2000 {
        let content: Vec<u8> = (0..r.below(3000)).map(|_| r.next() as u8).collect();
        let largest = 1 + r.below(700);
        let pieces = in_pieces(&content, || 1 + r.below(largest));
        assert_eq!(read(&pieces, content.len()), Ok((200, None, content.clone())), "{n}: in pieces");
        let whole = [format!("HTTP/1.1 200 \r\ncontent-LENGTH:\t{}  \r\n\r\n", content.len()).as_bytes(), &content].concat();
        assert_eq!(read(&whole, content.len()), Ok((200, None, content.clone())), "{n}: whole");
        // One byte less than there is, and it is too much.
        if !content.is_empty() {
            for received in [pieces, whole] {
                assert_eq!(read(&received, content.len() - 1).map_err(|refused| refused.why), Err(Why::TooLarge), "{n}");
            }
        }
    }
    // Lengths in capitals, and with zeros in front.
    let pieces = [&b"HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n00001A\r\n"[..], &[7; 26], b"\r\n000\r\n\r\n"].concat();
    assert_eq!(read(&pieces, 26), Ok((200, None, vec![7; 26])));
}

/// Only 200 has something to read. All others say why there is nothing.
#[test]
fn e2e_what_is_no_answer_says_why() {
    for (first, status) in
        [("301 Moved Permanently", 301), ("404 ", 404), ("206 Partial Content", 206), ("101 Switching Protocols", 101), ("599 x", 599)]
    {
        let more = "Location: https://somewhere.else/\r\nContent-Length: 3\r\n\r\nabc";
        assert_eq!(read(format!("HTTP/1.1 {first}\r\n{more}").as_bytes(), 10), Ok((status, None, vec![])), "{first}");
    }
    for (value, pause) in [
        ("120", Some(120)),
        ("0", Some(0)),
        ("99999999999999999999999", Some(!0)),
        // Seconds more than there are numbers, and one: that is not one second.
        (&more_than_all(1).to_string(), Some(!0)),
        // It wants to have time, and does not say how much in seconds: the most that there is.
        ("-1", Some(!0)),
        ("", Some(!0)),
        ("Wed, 21 Oct 2026 07:28:00 GMT", Some(!0)),
    ] {
        for status in [429, 503] {
            let received = format!("HTTP/1.1 {status} Later\r\nRetry-After: {value}\r\n\r\n");
            assert_eq!(read(received.as_bytes(), 10), Ok((status, pause, vec![])), "{value}");
        }
    }
    let twice = "HTTP/1.1 429 Later\r\nRetry-After: 9\r\nRetry-After: 700\r\nretry-after: 80\r\n\r\n";
    assert_eq!(read(twice.as_bytes(), 10), Ok((429, Some(700), vec![])));
}

/// A number that is this one if somebody counts beyond the last number that this machine has, and goes on
/// from 0.
fn more_than_all(n: u128) -> u128 {
    usize::MAX as u128 + 1 + n
}

/// Before it answers a server may say that it goes on, or what will be needed. That is passed over, and it
/// has no more room than if it were not there.
#[test]
fn e2e_what_a_server_says_before_it_answers_is_passed_over() {
    let hints = "HTTP/1.1 103 Early Hints\r\nLink: </a.css>; rel=preload\r\nContent-Length: 7\r\nRetry-After: 9\r\n\r\n";
    let goes_on = "HTTP/1.1 100 Continue\r\n\r\n";
    let content = EXAMPLE.as_bytes()[EXAMPLE.len() - 51..].to_vec();
    for before in ["", hints, goes_on, &[goes_on, hints, goes_on].concat(), &"HTTP/1.1 199 \r\n\r\n".repeat(50)] {
        let received = [before, EXAMPLE].concat();
        assert_eq!(read(received.as_bytes(), 51), Ok((200, None, content.clone())), "{before:?}");
        assert_eq!(read([before, "HTTP/1.1 404 No\r\n\r\n"].concat().as_bytes(), 51), Ok((404, None, vec![])), "{before:?}");
        // Whoever only says that has not answered.
        assert_eq!(read(before.as_bytes(), 51), Err(Refused { at: before.len(), why: Why::Truncated }));
        // What comes after it has to be an answer as well.
        let nothing = Why::Malformed("something else than an answer of a server");
        assert_eq!(read([before, "<html>\r\n\r\n"].concat().as_bytes(), 51), Err(Refused { at: before.len(), why: nothing }));
    }
    // All together have the room that one has.
    let least = "HTTP/1.1 200 \r\nContent-Length: 0\r\n\r\n";
    let fits = |lines: usize, longer: usize| {
        let mut received = goes_on.repeat(lines);
        received += &format!("HTTP/1.1 100 {}\r\n\r\n{least}", "x".repeat(longer));
        (received.len(), read(received.as_bytes(), 0))
    };
    let lines = (HTTP_HEAD - 200) / goes_on.len();
    let (length, _) = fits(lines, 0);
    assert_eq!(fits(lines, HTTP_HEAD - length), (HTTP_HEAD, Ok((200, None, vec![]))));
    assert_eq!(fits(lines, HTTP_HEAD - length + 1).1.map_err(|refused| refused.why), Err(Why::TooLarge));
    assert_eq!(read(goes_on.repeat(100_000).as_bytes(), 0).map_err(|refused| refused.why), Err(Why::TooLarge));
}

#[test]
fn e2e_every_broken_rule_of_http_is_named() {
    let good = "HTTP/1.1 200 OK\r\nServer: a\r\nContent-Length: 5\r\n\r\nabcde";
    let parts = "HTTP/1.1 200 OK\r\nServer: a\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
    for right in [good, parts] {
        assert_eq!(read(right.as_bytes(), 5), Ok((200, None, b"abcde".to_vec())));
    }
    let (bad, rare) = (Why::Malformed, Why::Unsupported);
    let (nothing, nameless) = (bad("something else than an answer of a server"), bad("a line without a name"));
    let (sign, no_length) = (bad("a sign that has no place in a line"), bad("a length that is none"));
    let (more, off) = (bad("more after the end"), bad("a piece that does not end where it should"));
    let (packed, other_way) = (rare("packed, which nobody has asked for"), rare("sent in another way than in pieces"));
    // Lengths that are 5 and 2 for whoever goes on from 0 after the last number.
    let (whole, piece) = (format!(": {}", more_than_all(5)), format!("{:x}\r\nde", more_than_all(2)));
    // Which of the two, what is replaced by what, and how far from there something is noticed.
    let cases: &[(&str, &str, &str, &str, isize, Why)] = &[
        ("the version before", good, "HTTP/1.1", "HTTP/1.0", 0, nothing),
        ("the version after", good, "HTTP/1.1", "HTTP/2", 0, nothing),
        ("another protocol", good, "HTTP/1.1", "ICY", 0, nothing),
        ("two digits", good, "200", "20", -9, nothing),
        ("four digits", good, "200", "2000", -9, nothing),
        ("six hundred", good, "200", "600", -9, nothing),
        ("no space behind the status", good, " OK", "", -12, nothing),
        ("a line with an end of its own", good, "OK\r\n", "OK\n", 2, sign),
        ("half an end", good, "OK\r\n", "OK\rx\n", 2, sign),
        ("a zero in a line", good, "Server: a", "Server: \0", 8, sign),
        ("a line that goes on", good, "Server: a\r\n", "Server: a\r\n b: c\r\n", 11, nameless),
        ("a space before the colon", good, "Content-Length:", "Content-Length :", 0, nameless),
        ("no colon", good, "Server: a", "Server", 0, nameless),
        ("no name", good, "Server: a", ": a", 0, nameless),
        ("a length twice", good, "Server: a", "Content-Length: 5", 19, bad("a length that is there twice")),
        ("two lengths in one", good, ": 5", ": 5, 5", -14, no_length),
        ("a length below nothing", good, ": 5", ": -5", -14, no_length),
        ("a length with a sign", good, ": 5", ": +5", -14, no_length),
        ("no length", good, ": 5", ":", -14, no_length),
        ("nobody says how long it is", good, "Content-Length", "Content-Width", 20, rare("content without a length")),
        ("a length for every purpose", good, ": 5", ": 99999999999999999999999999", 32, Why::TooLarge),
        ("a length that is right for whoever begins again", good, ": 5", &whole, whole.len() as isize + 4, Why::TooLarge),
        ("less than was said", good, ": 5", ": 4", 11, more),
        ("both lengths", parts, "Server: a", "Content-Length: 5", 49, bad("two lengths")),
        ("packed", good, "Server: a", "Content-Encoding: gzip", 0, packed),
        ("packed, and in pieces", parts, "chunked", "gzip, chunked", -19, other_way),
        ("in pieces of pieces", parts, "Server: a", "Transfer-Encoding: chunked", 28, other_way),
        ("in no pieces", good, "Server: a", "Transfer-Encoding: identity", 0, other_way),
        ("a piece without a length", parts, "2\r\nde", "\r\nde", 0, bad("a piece without a length")),
        ("a piece that is shorter", parts, "3\r\nabc", "4\r\nabc", 7, off),
        ("pieces that are more than there is room for", parts, "2\r\nde", "3\r\nde!", 0, Why::TooLarge),
        ("a piece that is longer", parts, "2\r\nde", "1\r\nde", 4, off),
        ("a piece with something said about it", parts, "2\r\nde", "2;a=b\r\nde", 1, off),
        ("a piece with a sign", parts, "2\r\nde", "-2\r\nde", 0, off),
        ("a piece as people count", parts, "2\r\nde", "0x2\r\nde", 1, off),
        ("a piece larger than all numbers", parts, "2\r\nde", "ffffffffffffffffffffff\r\nde", 0, Why::TooLarge),
        ("a piece that is right for whoever begins again", parts, "2\r\nde", &piece, 0, Why::TooLarge),
        ("a piece that makes the sum begin again", parts, "2\r\nde", "fffffffffffffffd\r\nde", 0, Why::TooLarge),
        ("lines behind the last piece", parts, "0\r\n\r\n", "0\r\na: b\r\n\r\n", 3, off),
        ("another answer behind it", parts, "0\r\n\r\n", "0\r\n\r\nHTTP/1.1 200 OK\r\n\r\n", 5, more),
    ];
    for (name, of, from, to, noticed, why) in cases {
        assert_eq!(of.matches(from).count(), 1, "{name}: {from:?} is not there once");
        let received = of.replace(from, to);
        let at = of.find(from).unwrap().wrapping_add_signed(*noticed);
        assert_eq!(read(received.as_bytes(), 5), Err(Refused { at, why: *why }), "{name}: {received:?}");
    }
}

/// A connection that was cut is not one that has ended, wherever that was.
#[test]
fn e2e_a_connection_that_was_cut_brings_nothing() {
    let mut r = Random(7);
    let content: Vec<u8> = (0..300).map(|_| r.next() as u8).collect();
    for received in [EXAMPLE.as_bytes().to_vec(), in_pieces(&content, || 1 + r.below(40))] {
        assert!(read(&received, 4096).is_ok());
        for cut in 0..received.len() {
            assert_eq!(read(&received[..cut], 4096), Err(Refused { at: cut, why: Why::Truncated }), "cut at {cut}");
        }
    }
}

/// A server may send what it likes, for as long as it is let.
#[test]
fn e2e_a_hostile_server_is_stopped_at_the_limits() {
    // Lines without an end, and without end.
    let line = |n: usize| [b"HTTP/1.1 200 OK\r\na: ", &vec![b'x'; n][..], b"\r\nContent-Length: 0\r\n\r\n"].concat();
    let around = line(0).len();
    assert_eq!(read(&line(HTTP_HEAD - around), 10), Ok((200, None, vec![])));
    for n in [HTTP_HEAD - around + 1, HTTP_HEAD, 1 << 20] {
        assert_eq!(read(&line(n), 10).map_err(|refused| refused.why), Err(Why::TooLarge), "a line of {n}");
    }
    let many = [b"HTTP/1.1 200 OK\r\n", &b"a: b\r\n".repeat(100_000)[..]].concat();
    assert_eq!(read(&many, 10).map_err(|refused| refused.why), Err(Why::TooLarge));
    // One that goes on until the connection ends was not cut: it was too long before that. And nobody has
    // looked any further than there is room for it.
    for n in [HTTP_HEAD + 1, HTTP_HEAD + 100, 1 << 20] {
        let endless = [&b"HTTP/1.1 200 OK\r\na: "[..], &vec![b'x'; n]].concat();
        for received in [&endless[..n], &endless] {
            assert_eq!(read(received, 10), Err(Refused { at: HTTP_HEAD, why: Why::TooLarge }), "{} bytes", received.len());
        }
        assert_eq!(read(&endless[..HTTP_HEAD], 10), Err(Refused { at: HTTP_HEAD, why: Why::Truncated }));
    }
    // A million pieces of one byte are put together with the work that a million bytes are. If all that is
    // left were moved for each of them, that would be 3,000,000,000,000 bytes.
    let content = vec![b'x'; 1 << 20];
    let pieces = in_pieces(&content, || 1);
    let before = busy();
    assert_eq!(read(&pieces, 1 << 20), Ok((200, None, content)));
    let work = busy() - before;
    assert!(work < 20.0, "a processor worked for {work} s");
}

/// Seconds that processors have worked for this program so far. (Not how long it is running: others want to
/// work as well.)
fn busy() -> f64 {
    // On a Linux the first number is that, in nanoseconds, for this thread.
    if let Ok(text) = std::fs::read_to_string("/proc/thread-self/schedstat") {
        return text.split(' ').next().and_then(|first| first.parse::<f64>().ok()).expect("a number") / 1e9;
    }
    let ps = std::process::Command::new("ps").args(["-o", "time=", "-p", &std::process::id().to_string()]).output().expect("ps");
    let text = String::from_utf8(ps.stdout).expect("a text");
    text.trim().split(':').fold(0.0, |all, part| all * 60.0 + part.parse::<f64>().unwrap_or_else(|_| panic!("{text:?}")))
}

/// The status and the content as a lenient reader sees them, if it can make anything of it.
fn judged(received: &[u8]) -> Option<(u16, Vec<u8>)> {
    let head = received.windows(4).position(|four| four == b"\r\n\r\n")?;
    let first = String::from_utf8_lossy(&received[..head]).split_whitespace().nth(1)?.to_string();
    if first.starts_with('1') && first != "101" {
        return judged(&received[head + 4..]);
    }
    let lines = String::from_utf8_lossy(&received[..head]).to_ascii_lowercase();
    let mut lines = lines.split("\r\n");
    let status = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let fields: Vec<(&str, &str)> =
        lines.filter_map(|line| line.split_once(':')).map(|(name, value)| (name.trim(), value.trim())).collect();
    let field = |name: &str| fields.iter().find(|(known, _)| *known == name).map(|(_, value)| *value);
    let content = &received[head + 4..];
    if status != 200 {
        return Some((status, vec![]));
    }
    if field("transfer-encoding") != Some("chunked") {
        let length = field("content-length").map_or(Some(content.len()), |length| length.parse().ok())?;
        return Some((status, content.get(..length)?.to_vec()));
    }
    let (mut out, mut rest) = (Vec::new(), content);
    loop {
        let end = rest.windows(2).position(|two| two == b"\r\n")?;
        let size = usize::from_str_radix(std::str::from_utf8(&rest[..end]).ok()?.split(';').next()?.trim(), 16).ok()?;
        rest = &rest[end + 2..];
        if size == 0 {
            return Some((status, out));
        }
        out.extend(rest.get(..size)?);
        rest = rest.get(size + 2..)?;
    }
}

#[test]
fn e2e_whatever_a_server_sends_nothing_is_made_up() {
    let mut r = Random(1991);
    let good = [EXAMPLE.as_bytes().to_vec(), in_pieces(b"0123456789 abcdef\r\n0\r\n\r\n", || 1 + r.below(12))];
    let mut let_in = [0; 2];
    let mut compare = |which: usize, received: &[u8]| match read(received, 4096) {
        Ok((status, _, content)) => {
            let_in[which] += 1;
            let shown = String::from_utf8_lossy(received);
            assert_eq!(Some((status, content)), judged(received), "{shown:?}");
        }
        Err(refused) => assert!(refused.at <= received.len(), "{refused}"),
    };
    for good in &good {
        // Every single bit.
        for bit in 0..good.len() * 8 {
            let mut received = good.clone();
            received[bit / 8] ^= 1 << (bit % 8);
            compare(0, &received);
        }
        // Pieces that are doubled, left out, moved, or have other bytes in them.
        for _ in 0..40_000 {
            let mut received = good.clone();
            for _ in 0..1 + r.below(3) {
                let from = r.below(received.len());
                let piece = received[from..(from + 1 + r.below(24)).min(received.len())].to_vec();
                match r.below(4) {
                    0 => drop(received.drain(from..from + piece.len())),
                    1 => drop(received.splice(from..from, piece)),
                    2 => {
                        let to = r.below(received.len());
                        received.splice(to..to, piece);
                    }
                    _ => received[from] = b"\r\n :;,0123456789abcdefABCDEF\0\xff-+"[r.below(32)],
                }
                if received.is_empty() {
                    received.push(b'H');
                }
            }
            compare(1, &received);
        }
    }
    println!("let in: {} with one bit wrong, {} of 80,000 with pieces changed", let_in[0], let_in[1]);
    assert!(let_in.iter().all(|n| *n > 1000), "so little was let in that little was compared: {let_in:?}");
}
