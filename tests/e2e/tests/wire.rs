//! The connection by which the program asks somebody, and what the documentation of `atlas_live::Wire` demands of it: each
//! of these is looked at on the line itself, or by the server that was asked.
//!
//! The servers are on this machine, and whoever asks is behind a fence that lets nothing out of it (`near.rs`). Where a system has no
//! connection yet, all of these require that it says so.
#![forbid(unsafe_code)]

use atlas_gate::ask::Ask;
use atlas_gate::{Refused, Why, http, kp_index};
use atlas_live::{CONNECTS, Https, Nothing, Wire};
use e2e::near::{Came, HOST, Hello, MOMENT, Seen, Server, Shows, Speaks, Then, doors, near, only_from_here, says, serves};
use std::io::Write;
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

const ASKS: &str = env!("CARGO_BIN_EXE_asks");
/// As much as the program has room for.
const ROOM: usize = 12_289;
/// The versions that a server here speaks, each of them one only.
const NEW: Speaks = Speaks::Tls13;
const OLD: Speaks = Speaks::Tls12;
const TOO_OLD: Speaks = Speaks::Tls11;
const EVER: u32 = 1_000_000;

fn question() -> String {
    Ask::kp(MOMENT).expect("a day of the list").text()
}

fn answer() -> Vec<u8> {
    let content = r#"{"Kp":[2.333,4.0],"datetime":["2026-12-24T00:00:00Z","2026-12-24T03:00:00Z"],"meta":{"source":"a test"},"status":["pre","pre"]}"#;
    let length = content.len();
    format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{content}")
        .into_bytes()
}

/// Nothing was sent.
fn unsent(why: &str) -> Came {
    Came::Unsent(why.to_string())
}

/// It was, and there is no answer.
fn unanswered(why: &str) -> Came {
    Came::Unanswered(why.to_string())
}

/// Whether there is a connection here. If not, it has to say so.
fn connects() -> bool {
    if !CONNECTS {
        let came = Https::default().carry(Ask::kp(MOMENT).unwrap(), &mut [0; 100], 1, &|| true);
        assert_eq!(came, Err(Nothing::Unsent("this system has no connection yet")));
    }
    CONNECTS
}

/// The server got the question, all of it and nothing else, and on the line there was one thing as long as that.
fn got_the_question(seen: &Seen, version: Speaks) {
    assert_eq!(String::from_utf8_lossy(&seen.question), question(), "{}", seen.complaint);
    // What makes it secret adds 17 bytes or, in the older version, 24 or 16.
    let is_it = |length: &&usize| if version == NEW { **length == 151 + 17 } else { [151 + 24, 151 + 16].contains(*length) };
    let records = Hello::records(&seen.from);
    assert_eq!(records.iter().filter(is_it).count(), 1, "{records:?}");
    assert!(records.iter().filter(|length| !is_it(length)).all(|length| *length < 100), "something else was sent: {records:?}");
}

/// Not a line more than what stands in `ask.rs`, whatever the version: no name of a program, no language, no cookie. What is
/// said before anything is secret has the name of the server, and nothing by which it could know who asks.
#[test]
fn e2e_the_server_gets_the_question_and_nothing_else() {
    if !connects() || !serves("that the server gets the question and nothing else") {
        return;
    }
    assert_eq!(question().len(), 151);
    for version in [NEW, OLD] {
        let server = Server::new(Shows::Right, version, says(&answer()));
        let fenced = near().fenced(server.port);
        let came = fenced.ask(ASKS, 1, 30, EVER, ROOM);
        assert_eq!(came[0].1, Came::Bytes(answer()), "{version:?}");
        assert_eq!(fenced.said(), [format!("to {HOST} 443"), "judged true".to_string()], "{version:?}");
        let seen = server.seen();
        assert_eq!(seen.len(), 1, "one connection for one question");
        got_the_question(&seen[0], version);

        let hello = Hello::read(&seen[0].from);
        // A list with one name in it: how long the list is, what kind of a name, how long it is.
        let name = [&[0, HOST.len() as u8 + 3, 0, 0, HOST.len() as u8], HOST.as_bytes()].concat();
        assert_eq!(hello.extension(0), Some(&name[..]));
        // The versions that it speaks, but for one that means nothing.
        let versions: Vec<&[u8]> = hello.extension(43).expect("its versions")[1..].chunks(2).filter(|v| v[0] & 15 != 10).collect();
        assert_eq!(versions, [[3, 4], [3, 3]], "TLS 1.3 and 1.2");
        // Nor does it say that it would like to talk about something else than what is asked for.
        assert_eq!(hello.extension(16), None, "protocols: {hello:?}");
    }
}

/// A server that does not show a good certificate for its name hears nothing, nor does one that speaks only what is not
/// secret enough. And nobody else is asked about the certificate, whatever it says of who could be: the system is told not to
/// (`near.rs` would say so if it were not). That nobody comes is looked at as well, but would not be enough: on this machine
/// the system has asked nobody even when it was allowed to.
#[test]
fn e2e_a_server_that_is_not_who_it_should_be_hears_nothing() {
    if !connects() || !serves("that a server hears nothing which is not who it should be") {
        return;
    }
    let certificate = "the server does not show a good certificate for its name";
    let cases = [
        ("an authority that nobody knows", Shows::Right, NEW, false, certificate),
        ("the same in the older version", Shows::Right, OLD, false, certificate),
        ("another name", Shows::OtherName, NEW, true, certificate),
        ("the same in the older version", Shows::OtherName, OLD, true, certificate),
        ("a certificate that is over", Shows::Old, NEW, true, certificate),
        ("one whose authority is not shown", Shows::NotAll, NEW, true, certificate),
        ("a version that is too old", Shows::Right, TOO_OLD, true, "there is no way to talk to the server in secret"),
    ];
    let before = near().asked_about();
    for (name, shows, version, known, why) in cases {
        let server = Server::new(shows, version, says(&answer()));
        let mut fenced = near().fenced(server.port);
        if !known {
            fenced = fenced.stranger();
        }
        let came = fenced.ask(ASKS, 1, 30, EVER, ROOM);
        assert_eq!(came[0].1, unsent(why), "{name}");
        let judged = if version == TOO_OLD { &[][..] } else { &["judged false"] };
        assert_eq!(fenced.said()[1..], *judged, "{name}");
        let seen = server.seen();
        assert_eq!((seen.len(), &seen[0].question[..]), (1, &[][..]), "{name}");
        let records = Hello::records(&seen[0].from);
        assert!(records.iter().all(|length| *length < 100), "{name}: something was sent: {records:?}");
        if version == TOO_OLD {
            // Here all of it can be read: it says that it does not want that, and goes.
            let greeting = 5 + usize::from(seen[0].from[3]) * 256 + usize::from(seen[0].from[4]);
            let refusal = &seen[0].from[greeting..];
            assert!(matches!(refusal, [21, 3, _, 0, 2, 2, 70]), "{name}: {refusal:?}");
        }
    }
    // One that says where to ask whether it was taken back is good, and nobody is asked.
    let server = Server::new(Shows::AskMe, NEW, says(&answer()));
    let fenced = near().fenced(server.port);
    assert_eq!(fenced.ask(ASKS, 1, 30, EVER, ROOM)[0].1, Came::Bytes(answer()));
    sleep(Duration::from_millis(500));
    assert_eq!(near().asked_about(), before, "somebody was asked about a certificate");
}

/// Each question has a connection of its own, and nothing in it comes from the one before: no ticket, no session, nothing that
/// is sent before the server has said who it is.
#[test]
fn e2e_no_question_knows_of_the_one_before() {
    if !connects() || !serves("that no question knows of the one before") {
        return;
    }
    for version in [NEW, OLD] {
        let server = Server::new(Shows::Right, version, says(&answer()));
        let came = near().fenced(server.port).ask(ASKS, 3, 30, EVER, ROOM);
        assert!(came.iter().all(|(_, came)| *came == Came::Bytes(answer())), "{version:?}: {came:?}");
        let seen = server.seen();
        assert_eq!(seen.iter().map(|seen| seen.alone).collect::<Vec<_>>(), [true; 3], "a connection for each, one at a time");
        for (n, one) in seen.iter().enumerate() {
            got_the_question(one, version);
            let hello = Hello::read(&one.from);
            for (number, what) in [(35, "a ticket"), (41, "a key from before"), (42, "something that is sent early")] {
                assert_eq!(hello.extension(number), None, "{version:?}: it has {what}");
            }
            // Neither what it said before, nor what a server did, in anything that is not secret.
            for before in &seen[..n] {
                let theirs = Hello::read(&before.from);
                assert!(hello.session.is_empty() || hello.session != theirs.session, "{version:?}: it goes on with a session");
                let has = |mark: &[u8]| mark.len() > 8 && one.from.windows(mark.len()).any(|some| some == mark);
                assert!(!has(&session_of_the_server(&before.to)), "{version:?}: it goes on with the server's session");
                assert_ne!(hello.extension(51), theirs.extension(51), "{version:?}: the same key twice");
            }
        }
    }
}

/// By which the server would go on with a connection (RFC 5246, 7.4.1.3): in the first thing that it says, after two bytes for the
/// version and 32 by chance.
fn session_of_the_server(said: &[u8]) -> Vec<u8> {
    assert_eq!((said[0], said[5]), (22, 2), "this is no greeting of a server");
    let at = 5 + 4 + 2 + 32;
    said[at + 1..][..usize::from(said[at])].to_vec()
}

/// "It is somewhere else now" is an answer like any other: nobody goes there. Nor does the environment lead anywhere, as it
/// does with many programs.
#[test]
fn e2e_nobody_leads_a_question_somewhere_else() {
    if !connects() || !serves("that nobody leads a question somewhere else") {
        return;
    }
    let elsewhere = Server::silent();
    let there = format!("127.0.0.1:{}", elsewhere.port);
    let moved = format!("HTTP/1.1 301 Moved Permanently\r\nLocation: https://{there}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .into_bytes();
    let server = Server::new(Shows::Right, NEW, says(&moved));
    let mut fenced = near().fenced(server.port);
    for name in ["http_proxy", "https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"] {
        fenced = fenced.env(name, &format!("http://{there}"));
    }
    assert_eq!(fenced.ask(ASKS, 1, 30, EVER, ROOM)[0].1, Came::Bytes(moved));
    assert_eq!(fenced.said().len(), 2, "{:?}", fenced.said());
    assert_eq!((server.seen().len(), elsewhere.seen().len()), (1, 0));
}

/// One time for all of it, from the beginning on: whether the server says nothing at all, or nothing after the question, or one byte after
/// the other so that there is always something new.
#[test]
fn e2e_a_server_that_takes_its_time_does_not_get_more_of_it() {
    if !connects() {
        return;
    }
    let waits = |_: &[u8], _: &mut _| Then::Waits;
    let drips = |_: &[u8], to: &mut std::process::ChildStdin| {
        for byte in answer().iter().cycle().take(400) {
            if to.write_all(&[*byte]).and_then(|()| to.flush()).is_err() {
                break;
            }
            sleep(Duration::from_millis(50));
        }
        Then::Waits
    };
    // (The first one has not even said who it is, so nothing was sent to it.)
    let mut servers = vec![("nothing at all", Server::silent(), unsent as fn(&str) -> Came)];
    if serves("a server that says nothing after the question, or one byte after the other") {
        servers.push(("nothing after the question", Server::new(Shows::Right, NEW, Arc::new(waits)), unanswered));
        servers.push(("one byte after the other", Server::new(Shows::Right, NEW, Arc::new(drips)), unanswered));
    }
    for (name, server, right) in &servers {
        let (took, came) = near().fenced(server.port).ask(ASKS, 1, 2, EVER, ROOM).remove(0);
        assert_eq!(came, right("there was no whole answer in time"), "{name}");
        // (It is 2 seconds. On a machine with much else to do it can be told late.)
        assert!((2000..8000).contains(&took), "{name}: it took {took} ms");
        assert_eq!(server.seen().len(), 1, "{name}: asked again");
    }
}

/// Whoever does not want to know any more waits for nobody.
#[test]
fn e2e_nobody_waits_for_an_answer_that_is_not_wanted() {
    if !connects() {
        return;
    }
    let server = Server::silent();
    for (took, came) in near().fenced(server.port).ask(ASKS, 2, 30, 300, ROOM) {
        assert_eq!(came, unsent("nobody wants to know any more"));
        assert!((300..8000).contains(&took), "it took {took} ms");
    }
    // And the line is let go of, though the program goes on.
    assert_eq!(server.seen().iter().map(|seen| seen.alone).collect::<Vec<_>>(), [true, true]);
    // If it is so from the beginning the system does not even hear whom somebody wanted to ask.
    let fenced = near().fenced(server.port);
    for (_, came) in fenced.ask(ASKS, 2, 30, 0, ROOM) {
        assert_eq!(came, unsent("nobody wants to know any more"));
    }
    assert_eq!((fenced.said(), server.seen().len()), (vec![], 2));
}

/// The question does not go out any more once it is not wanted, also if the server is there at the first look: the machine may have slept
/// since the question was written down. And if it is out already, that is what is said.
#[test]
fn e2e_what_is_not_wanted_any_more_is_not_sent() {
    if !connects() || !serves("that a question which is not wanted any more is not sent") {
        return;
    }
    let server = Server::new(Shows::Right, NEW, says(&answer()));
    for (_, came) in near().fenced(server.port).env("NEAR_DOZES", "1").ask(ASKS, 2, 30, 1000, ROOM) {
        assert_eq!(came, unsent("nobody wants to know any more"));
    }
    let seen = server.seen();
    assert!(seen.len() == 2 && seen.iter().all(|seen| seen.question.is_empty()), "the question went out");

    // (If the machine is slow the question may not be out after a second. Then that is as above, and it is tried again.)
    for _ in 0..5 {
        let server = Server::new(Shows::Right, NEW, Arc::new(|_: &[u8], _: &mut _| Then::Waits));
        let came = near().fenced(server.port).ask(ASKS, 1, 30, 1000, ROOM).remove(0).1;
        if server.seen().iter().any(|seen| !seen.question.is_empty()) {
            return assert_eq!(came, unanswered("nobody wants to know any more"));
        }
    }
    panic!("no question ever went out");
}

/// What is more than there is room for is left where it is, and an answer that breaks off is one that the gate knows
/// from a whole one.
#[test]
fn e2e_an_answer_has_an_end_here_or_none() {
    if !connects() || !serves("what becomes of an answer without an end, or of half of one") {
        return;
    }
    let endless = |_: &[u8], to: &mut std::process::ChildStdin| {
        while to.write_all(&[b'a'; 1000]).is_ok() {}
        Then::Waits
    };
    let server = Server::new(Shows::Right, NEW, Arc::new(endless));
    let (_, came) = near().fenced(server.port).ask(ASKS, 1, 30, EVER, ROOM).remove(0);
    assert_eq!(came, Came::Bytes(vec![b'a'; ROOM]));
    assert_eq!(server.seen().len(), 1);

    let whole = answer();
    let half = whole.len() - 20;
    for (name, there) in [("in the middle", half), ("before it begins", 0)] {
        let some = whole[..there].to_vec();
        let cut = move |_: &[u8], to: &mut std::process::ChildStdin| {
            to.write_all(&some).and_then(|()| to.flush()).expect("somebody listens");
            Then::Cut
        };
        let server = Server::new(Shows::Right, NEW, Arc::new(cut));
        let (_, came) = near().fenced(server.port).ask(ASKS, 1, 30, EVER, ROOM).remove(0);
        if there == 0 {
            assert!(matches!(&came, Came::Unanswered(_)) || came == Came::Bytes(vec![]), "{name}: {came:?}");
        } else {
            let Came::Bytes(mut bytes) = came else { panic!("{name}: {came:?}") };
            assert_eq!(bytes, whole[..half], "{name}");
            assert!(matches!(http(&mut bytes, 4096), Err(Refused { why: Why::Truncated, .. })), "{name}");
        }
        assert_eq!(server.seen().len(), 1, "{name}: asked again");
    }
    // The whole one is read.
    let mut whole = whole;
    let read = http(&mut whole, 4096).expect("an answer");
    assert!(kp_index(&whole[..read.length]).is_ok());
}

/// Once the question is out the server has it, whatever the system says of the connection after that: "there is no connection" is no sign
/// that nothing was sent. (Whether the system ever says so at that point by itself is not known.)
#[test]
fn e2e_a_question_that_is_out_is_not_taken_back() {
    if !connects() || !serves("what is said if the connection goes while the server answers") {
        return;
    }
    // EPERM, EADDRNOTAVAIL, ENETDOWN, ENETUNREACH, EHOSTDOWN and EHOSTUNREACH: with these nobody was reached, if they come first.
    for why in ["1", "49", "50", "51", "64", "65"] {
        let server = Server::new(Shows::Right, NEW, says(&answer()));
        let came = near().fenced(server.port).env("NEAR_FAILS", why).ask(ASKS, 1, 30, EVER, ROOM).remove(0).1;
        got_the_question(&server.seen()[0], NEW);
        assert_eq!(came, unanswered("there is no connection"), "error {why}");
    }
}

/// "Waiting" is the end also if the system finds the server a moment later: whoever hears of that end asks again another time, and then
/// the question must not have gone out.
#[test]
fn e2e_after_the_end_nothing_is_sent() {
    if !connects() || !serves("that nothing is sent after the end") {
        return;
    }
    let server = Server::new(Shows::Right, NEW, says(&answer()));
    for (_, came) in near().fenced(server.port).env("NEAR_WAVERS", "1").ask(ASKS, 3, 30, EVER, ROOM) {
        assert_eq!(came, unsent("the connection has failed"));
    }
    let seen = server.seen();
    assert!(seen.iter().all(|seen| seen.question.is_empty()), "{:?}", seen.iter().map(|seen| seen.question.len()).collect::<Vec<_>>());
}

/// More may come after the end, at any moment: what the system still has when somebody resets the connection, which everybody can who sits
/// on the line. That must not be the end of the program, and what is handed on is what there was at one moment.
#[test]
fn e2e_what_comes_after_the_end_harms_nobody() {
    if !connects() || !serves("what becomes of bytes that come after the end") {
        return;
    }
    let server = Server::new(Shows::Right, NEW, Arc::new(|_: &[u8], _: &mut _| Then::Waits));
    // (That it ends well is looked at by `ask`.)
    let all = near().fenced(server.port).env("NEAR_POURS", "1").ask(ASKS, 5, 30, EVER, ROOM);
    // There was one byte when the end was seen, and all others came after that.
    let right = all.iter().filter(|(_, came)| *came == Came::Bytes(vec![b'a'])).count();
    // (On a machine with much else to do there may not even have been a connection. Then nothing was learned.)
    let none = all.iter().filter(|(_, came)| matches!(came, Came::Unsent(_))).count();
    assert!(right + none == all.len() && right > 0, "{all:?}");
}

/// The system would wait for a connection for ever ("waiting"). That is an end, and nothing was sent.
#[test]
fn e2e_where_nobody_is_that_is_said_at_once() {
    if !connects() {
        return;
    }
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").and_then(|free| free.local_addr()).expect("a port").port();
    let cases = [
        ("nobody listens", "127.0.0.1", unsent("nobody answers, or the connection was cut")),
        // (The fence is what is in the way here. No name with this end can exist: RFC 6761.)
        ("nothing gets out of this machine", "192.0.2.1", unsent("there is no connection")),
        ("no name is known", "nobody.invalid", unsent("nobody says where the server is")),
    ];
    for (name, to, right) in cases {
        let fenced = near().fenced(nobody).to(to);
        let (took, came) = fenced.ask(ASKS, 1, 30, EVER, ROOM).remove(0);
        assert_eq!(came, right, "{name}");
        assert!(took < 10_000, "{name}: it took {took} ms");
        assert_eq!(fenced.said(), [format!("to {HOST} 443")], "{name}");
    }
}

/// Nobody else can get to the servers of these tests, not even for a moment: each listens at 127.0.0.1 only, as the system says while it
/// runs. (`Server::seen` looks at that in all other tests as well.)
#[test]
fn e2e_nobody_else_gets_to_the_servers_of_these_tests() {
    let ours = |all: &[&str]| only_from_here(&all.iter().map(|door| door.to_string()).collect::<Vec<_>>());
    assert!(ours(&["127.0.0.1:52719"]) && ours(&["127.0.0.1:1", "127.0.0.1:2"]));
    assert!(!ours(&[]) && !ours(&["*:52719"]) && !ours(&["127.0.0.1:1", "192.0.2.7:1"]) && !ours(&["[::1]:1"]));
    if !connects() {
        return;
    }
    let silent = Server::silent();
    // What this very process listens at, with all of its tests.
    let of_this = doors(std::process::id());
    assert!(only_from_here(&of_this) && of_this.contains(&format!("127.0.0.1:{}", silent.port)), "{of_this:?}");
    if !serves("who gets to a server that answers") {
        return;
    }
    for version in [NEW, OLD] {
        let server = Server::new(Shows::Right, version, says(&answer()));
        near().fenced(server.port).ask(ASKS, 1, 30, EVER, ROOM);
        assert_eq!(server.seen()[0].doors.len(), 1, "{version:?}: {:?}", server.seen()[0]);
    }
}

/// The one who asks for these tests asks nobody without the fence, nor behind one that has a hole where it counts, whatever else is refused
/// there. (Behind the right one it does: all other tests rest on that.) Nothing gets out here either: the library is there, and leads
/// everybody to a closed port.
#[test]
fn e2e_without_the_fence_nobody_is_asked() {
    if !connects() {
        return;
    }
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").and_then(|free| free.local_addr()).expect("a port").port();
    let fences = [
        ("none", "(version 1) (allow default)"),
        ("one where nobody may listen", "(version 1) (allow default) (deny network-bind)"),
        (
            "one that keeps everything in but what counts",
            "(version 1) (allow default) (deny network*) (allow network-outbound (remote tcp \"*:*\"))",
        ),
        (
            "one with a hole for one port",
            "(version 1) (allow default) (deny network*) (allow network-outbound (remote ip \"*:443\") (remote ip \"localhost:*\"))",
        ),
    ];
    for (name, fence) in fences {
        let fenced = near().fenced(nobody).behind(fence);
        let run = fenced.command(ASKS).args(["1", "1", "1", "1"]).output().expect("start `asks`");
        assert!(!run.status.success() && run.stdout.is_empty(), "{name}: {run:?}");
        assert_eq!(String::from_utf8_lossy(&run.stderr), "asks: this is not behind the fence, so nobody is asked\n", "{name}");
        // It has tried, and nobody was to be asked after that.
        assert_eq!(fenced.said(), ["kept from [192, 0, 2, 1] 443"], "{name}");
    }
}
