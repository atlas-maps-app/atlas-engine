//! What the tests of this crate share: folders of their own, and servers that are functions.
#![allow(dead_code)]

use atlas_gate::ask::Ask;
use atlas_live::{Nothing, Wire};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// An empty folder that is gone when this is.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("atlas-live-{}-{next}", std::process::id()));
        std::fs::create_dir(&path).expect("make a folder");
        Self(path)
    }
    pub fn path(&self) -> atlas_sys::Path {
        atlas_sys::Path::from(self.0.to_str().expect("a folder with an ordinary name"))
    }
    /// What the program keeps there.
    pub fn file(&self) -> PathBuf {
        self.0.join("kp.kept")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A function in the place of a server and all that is between it and the program.
pub struct Server<F>(pub F);

impl<F: FnMut(Ask, &dyn Fn() -> bool) -> Result<Vec<u8>, Nothing> + Send + 'static> Wire for Server<F> {
    fn carry(&mut self, ask: Ask, room: &mut [u8], seconds: u32, wanted: &dyn Fn() -> bool) -> Result<usize, Nothing> {
        assert_eq!(seconds, 30);
        let sent = (self.0)(ask, wanted)?;
        // What does not fit is not taken.
        let length = sent.len().min(room.len());
        room[..length].copy_from_slice(&sent[..length]);
        Ok(length)
    }
}

/// SplitMix64: the same numbers on every machine.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// 24 December 2026, midnight.
pub const CHRISTMAS: i64 = 20_811 * DAY;
pub const DAY: i64 = 86_400;
pub const HOUR: i64 = 3600;

/// The date of a day, counted one by one from the first of 1970.
pub fn date(day: i64) -> String {
    let (mut year, mut month, mut left) = (1970, 1, day);
    loop {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let long = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month - 1];
        if left < long {
            return format!("{year:04}-{month:02}-{:02}", left + 1);
        }
        left -= long;
        month += 1;
        if month > 12 {
            (year, month) = (year + 1, 1);
        }
    }
}

/// The Kp index of the interval that begins at this moment, in thirds, as the servers here have it.
pub fn thirds(begins: i64) -> u8 {
    (Random(begins as u64).next() % 28) as u8
}

/// What a server answers that has a number ten minutes after its interval is over.
pub fn gfz(ask: Ask, now: i64) -> Vec<u8> {
    gfz_late(ask, now, 0)
}

/// What it answers if it has them so many seconds later than that.
pub fn gfz_late(ask: Ask, now: i64, late: i64) -> Vec<u8> {
    gfz_with(ask, now, |begins| (begins + 3 * HOUR + 600 + late <= now).then(|| thirds(begins)))
}

/// What a server answers that has a first number so many seconds after its interval has begun, and another one, the last,
/// ten minutes after it is over.
pub fn gfz_early(ask: Ask, now: i64, after: i64) -> Vec<u8> {
    gfz_with(ask, now, |begins| {
        let last = begins + 3 * HOUR + 600 <= now;
        (begins + after <= now).then(|| if last { thirds(begins) } else { first_thirds(begins) })
    })
}

/// What was said of an interval first. It is never what is said in the end.
pub fn first_thirds(begins: i64) -> u8 {
    (thirds(begins) + 1) % 28
}

/// The two days up to now, with the numbers that there are.
fn gfz_with(ask: Ask, now: i64, number: impl Fn(i64) -> Option<u8>) -> Vec<u8> {
    let text = ask.text();
    let day = now.div_euclid(DAY);
    let asked = format!("start={}T00:00:00Z&end={}T23:59:59Z", date(day - 1), date(day));
    assert!(text.contains(&asked), "asked for other days than {asked}: {text}");
    let (mut times, mut numbers) = (Vec::new(), Vec::new());
    for begins in (0..16).map(|n| (day - 1) * DAY + n * 3 * HOUR).filter(|begins| *begins <= now) {
        times.push(format!("\"{}T{:02}:00:00Z\"", date(begins.div_euclid(DAY)), begins % DAY / HOUR));
        numbers.push(number(begins).map_or("-1".to_string(), |thirds| format!("{:.3}", f64::from(thirds) / 3.0)));
    }
    let content = format!(r#"{{"meta":{{"source":"a test"}},"datetime":[{}],"Kp":[{}]}}"#, times.join(","), numbers.join(","));
    answer(200, &content)
}

/// An answer with this status and content.
pub fn answer(status: u16, content: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status} So\r\nContent-Length: {}\r\n\r\n{content}", content.len()).into_bytes()
}

/// How often it was asked within 24 hours, whenever they begin.
pub fn most_in_24_hours(asked: &[i64]) -> usize {
    let after = |from: &i64| asked.partition_point(|time| *time < from + DAY);
    asked.iter().enumerate().map(|(n, from)| after(from) - n).max().unwrap_or(0)
}
