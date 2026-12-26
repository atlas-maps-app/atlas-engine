//! What came of flights, and the table of docs/parts/pace.md.

use crate::flights::{Flight, flights, restless};
use crate::phone::{NOW, PHONES, Phone};
use crate::today::{Flown, fly, fly_scaled};
use std::fmt::Write as _;

/// By so much a scale has to go one way before it counts that it did.
const SWING: f64 = 0.1;

/// Of several flights together. A picture counts if the camera moves in it and did so in the one
/// before, for then it is known when it was due: one refresh after that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Score {
    pictures: f64,
    seconds: f64,
    late: f64,
    /// Seconds: the longest that a picture stood, and from the beginning of a movement to its first
    /// picture at the most.
    pub longest: f64,
    pub answer: f64,
    tiers: f64,
    scales: f64,
    swings: f64,
    changes: f64,
    delays: f64,
    busy: f64,
    flown: f64,
}

impl Score {
    pub fn of(flown: &Flown) -> Self {
        let mut score = Self { busy: flown.busy, flown: flown.seconds, ..Self::default() };
        // The largest and the smallest scale since it turned last, and whether it was on its way up then.
        let (mut most, mut least, mut rises) = (0.0f64, f64::INFINITY, None);
        for pair in flown.pictures.windows(2) {
            let [before, picture] = pair else { continue };
            let seen = (picture.taken + 1) as f64 * flown.refresh;
            if let Some(began) = picture.answers {
                score.answer = score.answer.max(seen - began);
                (most, least, rises) = (0.0, f64::INFINITY, None);
            }
            if !(picture.moving && before.moving && picture.answers.is_none()) {
                continue;
            }
            let stood = picture.taken - before.taken;
            score.pictures += 1.0;
            score.seconds += stood as f64 * flown.refresh;
            score.late += f64::from(u32::from(stood > 1));
            score.longest = score.longest.max(stood as f64 * flown.refresh);
            score.tiers += f64::from(picture.tier);
            score.scales += picture.scale;
            (most, least) = (most.max(picture.scale), least.min(picture.scale));
            let turned = match rises {
                Some(true) => picture.scale < most * (1.0 - SWING),
                Some(false) => picture.scale > least * (1.0 + SWING),
                None => most > least * (1.0 + SWING),
            };
            if turned {
                rises = Some(picture.scale == most);
                (most, least) = (picture.scale, picture.scale);
                score.swings += 1.0;
            }
            score.changes += f64::from(u32::from(picture.tier != before.tier));
            score.delays += seen - picture.input;
        }
        score
    }

    pub fn and(self, other: Self) -> Self {
        Self {
            pictures: self.pictures + other.pictures,
            seconds: self.seconds + other.seconds,
            late: self.late + other.late,
            longest: self.longest.max(other.longest),
            answer: self.answer.max(other.answer),
            tiers: self.tiers + other.tiers,
            scales: self.scales + other.scales,
            swings: self.swings + other.swings,
            changes: self.changes + other.changes,
            delays: self.delays + other.delays,
            busy: self.busy + other.busy,
            flown: self.flown + other.flown,
        }
    }

    /// Pictures a second.
    pub fn rate(&self) -> f64 {
        self.pictures / self.seconds
    }

    /// The part of the pictures that came at least one refresh late.
    pub fn late(&self) -> f64 {
        self.late / self.pictures
    }

    /// The tier of a picture, on average.
    pub fn tier(&self) -> f64 {
        self.tiers / self.pictures
    }

    /// The scale of the world, on average.
    pub fn scale(&self) -> f64 {
        self.scales / self.pictures
    }

    /// How often in a minute the scale turns: it has gone down by a tenth, and goes up by one, or the other way around. That is what
    /// somebody could see who does not wait for it.
    pub fn swings(&self) -> f64 {
        self.swings / self.seconds * 60.0
    }

    /// How often the tier changes in a minute.
    pub fn changes(&self) -> f64 {
        self.changes / self.seconds * 60.0
    }

    /// Seconds from reading the input to where it is seen, on average.
    pub fn delay(&self) -> f64 {
        self.delays / self.pictures
    }

    /// The part of the time in which the GPU was busy.
    pub fn busy(&self) -> f64 {
        self.busy / self.flown
    }
}

/// All flights but the two special ones, three times each.
pub fn usual(flights: &[Flight], phone: &Phone, fly: fn(&Flight, &Phone, u64) -> Flown) -> Score {
    let flown = flights[..flights.len() - 2].iter().flat_map(|flight| (1..=3).map(move |seed| Score::of(&fly(flight, phone, seed))));
    flown.fold(Score::default(), Score::and)
}

/// What today's controller does on the phones there are here.
pub fn table() -> String {
    let flights = flights();
    let [.., on_a_table, ten_minutes] = &flights[..] else { unreachable!("ten flights") };
    let mut text = String::from(
        "| phone | pictures a second | late | longest | tier | changes a minute | delay | answer | GPU busy | on a table | the tenth minute |\n\
         |---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    let liar = Phone { name: "example, says 0", says: 0.0, ..PHONES[2] };
    for phone in PHONES.iter().chain([&liar]) {
        let score = usual(&flights, phone, fly);
        let rests = Score::of(&fly(on_a_table, phone, 1));
        let mut hot = fly(ten_minutes, phone, 1);
        hot.pictures.retain(|picture| picture.input >= 540.0);
        let _ = writeln!(
            text,
            "| {} | {:.1} | {:.0} % | {:.0} ms | {:.2} | {:.1} | {:.0} ms | {:.0} ms | {:.0} % | {:.0} % | {:.1} |",
            phone.name,
            score.rate(),
            score.late() * 100.0,
            score.longest * 1.0e3,
            score.tier(),
            score.changes(),
            score.delay() * 1.0e3,
            score.answer * 1.0e3,
            score.busy() * 100.0,
            rests.busy() * 100.0,
            Score::of(&hot).rate(),
        );
    }
    text
}

/// What the controller of the scale does on the phones as they are now ([`NOW`]). Before it are the same flights with all pixels, and before
/// those with no more than 1080 across, which was the limit on phones until 2026-12-25.
pub fn table_of_scales() -> String {
    let flights = flights();
    let [.., ten_minutes] = &flights[..] else { unreachable!("ten flights") };
    let short_rests = restless(0.0, 1.0);
    let mut text = String::from(
        "| phone | pixels | pictures a second | late | longest | delay | scale | swings a minute | GPU busy | the tenth minute | with short rests |\n\
         |---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    let liars = [("example, says 0", 0.0), ("example, says a third", 1.0 / 3.0)].map(|(name, says)| Phone { name, says, ..NOW[2] });
    for phone in NOW.iter().chain(&liars) {
        let limited = phone.at_most(1080);
        let mut line = |what: &str, phone: &Phone, fly: fn(&Flight, &Phone, u64) -> Flown| {
            let score = usual(&flights, phone, fly);
            let mut hot = fly(ten_minutes, phone, 1);
            hot.pictures.retain(|picture| picture.input >= 540.0);
            let hot = Score::of(&hot);
            let scales = if score.scale() < 1.0 {
                [format!("{:.2}", score.scale()), format!("{:.1}", score.swings())]
            } else {
                ["1".into(), "".into()]
            };
            let at = |score: &Score| if score.scale() < 1.0 { format!(" at {:.2}", score.scale()) } else { String::new() };
            let touched = (1..=3).fold(Score::default(), |sum, seed| sum.and(Score::of(&fly(&short_rests, phone, seed))));
            let _ = writeln!(
                text,
                "| {} | {what} | {:.1} | {:.0} % | {:.0} ms | {:.0} ms | {} | {} | {:.0} % | {:.1}{} | {:.0} % late{} |",
                phone.name,
                score.rate(),
                score.late() * 100.0,
                score.longest * 1.0e3,
                score.delay() * 1.0e3,
                scales[0],
                scales[1],
                score.busy() * 100.0,
                hot.rate(),
                at(&hot),
                touched.late() * 100.0,
                at(&touched),
            );
        };
        if limited.display != phone.display {
            line("1080 across", &limited, fly);
        }
        line("all", phone, fly);
        line("by itself", phone, fly_scaled);
    }
    text
}
