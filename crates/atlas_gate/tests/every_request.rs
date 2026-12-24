//! Every request that the program can make, against a list that somebody has read (`asks.txt`), filled
//! in by a calendar that counts one day after the other.
#![forbid(unsafe_code)]

use atlas_gate::ask::{Ask, Source};
use std::collections::{BTreeMap, BTreeSet};

/// Every day from the first one of 1970 up to the end of 2199, in order.
fn calendar() -> Vec<String> {
    let mut days = Vec::new();
    for year in 1970..2200 {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        for (month, long) in [31, 28 + usize::from(leap), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31].into_iter().enumerate() {
            days.extend((1..=long).map(|day| format!("{year}-{:02}-{day:02}", month + 1)));
        }
    }
    days
}

/// All requests that `asks.txt` allows, by the name of who is asked.
fn allowed(calendar: &[String]) -> BTreeMap<String, Vec<String>> {
    let list = include_str!("asks.txt").lines().filter(|line| !line.starts_with('#')).collect::<Vec<_>>().join("\n");
    let kinds = list.split("\n\n").map(str::trim).filter(|kind| !kind.is_empty());
    let one = |kind: &str| {
        let (first, lines) = kind.split_once('\n').expect("a request");
        let [name, from, to] = first.split(' ').collect::<Vec<_>>()[..] else { panic!("{first}") };
        let place = |day: &str| calendar.iter().position(|d| d == day).unwrap_or_else(|| panic!("no such day: {day}"));
        let pattern: String = lines.lines().map(|line| format!("{line}\r\n")).chain(["\r\n".to_string()]).collect();
        let fill = |i: usize| pattern.replace("{day before}", &calendar[i - 1]).replace("{day}", &calendar[i]);
        (name.to_string(), (place(from)..=place(to)).map(fill).collect())
    };
    kinds.map(one).collect()
}

#[test]
fn e2e_no_request_can_be_made_that_is_not_in_the_list() {
    let calendar = calendar();
    // The calendar itself: days that somebody else has counted.
    // (Unix time 1,000,000,000 was on 9 September 2001, and 2,000,000,000 will be on 18 May 2033.)
    assert_eq!((&*calendar[11_574], &*calendar[23_148]), ("2001-09-09", "2033-05-18"));
    let allowed = allowed(&calendar);
    assert_eq!(allowed.keys().collect::<Vec<_>>(), Source::ALL.map(|s| s.about().name).iter().collect::<Vec<_>>());
    for source in Source::ALL {
        let made: Vec<String> = Ask::every().filter(|ask| ask.source() == source).map(Ask::text).collect();
        let allowed = &allowed[source.about().name];
        for (made, allowed) in made.iter().zip(allowed) {
            assert_eq!(made, allowed);
        }
        assert_eq!(made.len(), allowed.len(), "{source:?}: how many there are");
    }
    // None is there twice, and `every` leaves none out that a clock can lead to.
    let every: BTreeSet<Ask> = Ask::every().collect();
    assert_eq!(every.len(), allowed.values().map(Vec::len).sum::<usize>());
    let texts: BTreeSet<String> = Ask::every().map(Ask::text).collect();
    assert_eq!(texts.len(), every.len());
}

/// What a clock says is all that goes in. Whatever it says, nothing else comes out.
#[test]
fn e2e_no_clock_leads_to_another_request() {
    let calendar = calendar();
    let every: BTreeSet<Ask> = Ask::every().collect();
    let (first, last) =
        (calendar.iter().position(|d| d == "2026-12-24").unwrap(), calendar.iter().position(|d| d == "2100-12-31").unwrap());
    let mut met = BTreeSet::new();
    for (day, date) in calendar.iter().enumerate() {
        // The first and the last second of the day, and others in between.
        for second in [0, 1, 3_599, 43_200 + day as i64 % 1000, 86_399] {
            let ask = Ask::kp(day as i64 * 86_400 + second);
            assert_eq!(ask.is_some(), (first..=last).contains(&day), "{date}, second {second}");
            let Some(ask) = ask else { continue };
            assert!(ask.text().contains(&format!("&end={date}T")), "{date}, second {second}: {}", ask.text());
            assert!(every.contains(&ask), "{date}");
            // What it asks for begins with the day before.
            assert_eq!(ask.begins(), (day as i64 - 1) * 86_400, "{date}");
            met.insert(ask);
        }
    }
    assert_eq!(met, every);
    // 65,536 days later the number of a day would begin again.
    let round = (1 << 16) * 86_400;
    for clock in [i64::MIN, i64::MIN + 1, -1, 1 << 40, i64::MAX - 1, i64::MAX, 1_798_100_000 + round, 1_798_100_000 - round] {
        assert_eq!(Ask::kp(clock), None, "{clock}");
    }
}

/// What holds for all of them, now and when there are more.
#[test]
fn e2e_every_request_says_as_little_as_it_can() {
    for source in Source::ALL {
        let about = source.about();
        let seldom = about.every >= 10_800 && about.period >= 3600 && about.pause >= 900 && about.a_day <= 24;
        assert!(seldom && about.most <= 4096, "{about:?}: more than the only one there is needs");
        assert!(
            about.host.split('.').count() > 1
                && about.host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.".contains(&b))
        );
        for word in [about.name, about.what, about.credit] {
            assert!(!word.is_empty() && !word.contains('|') && word.is_ascii(), "{word}");
        }
    }
    for ask in Ask::every() {
        let text = ask.text();
        assert!(text.len() <= 200 && text.is_ascii(), "{text}");
        let head = text.strip_suffix("\r\n\r\n").expect("an empty line at the end");
        let lines: Vec<&str> = head.split("\r\n").collect();
        assert!(lines.iter().all(|line| !line.is_empty() && !line.contains(char::is_control)), "{text:?}");
        let [method, path, version] = lines[0].split(' ').collect::<Vec<_>>()[..] else { panic!("{text}") };
        assert!(method == "GET" && path.starts_with('/') && version == "HTTP/1.1", "{text}");
        // Nothing that says anything of somebody, not even which program this is. (`User-Agent`,
        // `Accept-Language`, `Cookie`, `Referer`, `If-None-Match` ...)
        let names: Vec<&str> = lines[1..].iter().map(|line| line.split(": ").next().unwrap()).collect();
        assert_eq!(names, ["Host", "Accept-Encoding", "Connection"]);
        assert_eq!(lines[1], format!("Host: {}", ask.source().about().host));
        assert_eq!(lines[2..], ["Accept-Encoding: identity", "Connection: close"]);
    }
}
