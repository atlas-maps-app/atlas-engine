//! What a phone says of the one thing that it asks others for, in the package that may do so (docs/parts/internet.md). Nothing without the
//! feature `internet` has any of this.
//!
//! That package has a page on which somebody turns it on, or off again. The debug package has a panel instead, with a switch for it among
//! those for the parts, and says there how it stands.

#[cfg(not(feature = "debug"))]
pub mod page;

use super::sheet::paper::Line;
use crate::kp;
pub use crate::live::State;
use atlas_frame::panel::Color;
pub use atlas_gate::ask::LICENCE;
use atlas_gate::ask::{Ask, Source};

/// Hands over what is to be known before anybody turns it on: about what, and the words. (`atlas_gate::ask` has the question word for word, and
/// docs/parts/ask.md all that others see of it.)
pub fn told(each: impl FnMut((&str, &str))) {
    let about = Source::Kp.about();
    let who = Line::of(format_args!("GFZ Potsdam, {}, is asked, at most {} times in 24 hours.", about.host, about.a_day));
    let all = [
        ("what", "The lights in the picture get as strong as they are now (Kp, 0 to 9)."),
        ("who", who.text()),
        ("sent", "Two dates, today's and yesterday's. Nothing about you or this phone."),
        ("seen", "Your internet address, when it asks, and roughly which system you have. Every server sees that."),
    ];
    all.into_iter().for_each(each);
}
/// Their words begin so many characters after what they are about.
pub const ABOUT: u32 = 5;

/// How it stands, line by line, and in which colour. **That it asks, or will, is only said while nothing is wrong**, for it may be
/// just that why it cannot. While it is off nobody is asked, and only one thing can be wrong: that this could not be kept. Then it may be
/// on again when the program is started anew.
pub fn how_it_stands(state: &State<'_>, usual: f32, mut each: impl FnMut(Color, &Line)) {
    let State { on, lights, waits, kp, last, wrong } = *state;
    let mut says = |ink: Color, what: core::fmt::Arguments<'_>| each(ink, &Line::of(what));
    let kp = kp.filter(|_| on && lights);
    let first = match kp {
        _ if !on && wrong.is_some() => "It is off. Nobody is asked until a restart.",
        _ if !on => "It is off. Nobody is asked.",
        _ if !lights => "It is on, but the lights are switched off. Until they are back nobody is asked.",
        Some(_) if wrong.is_none() => "It is on. It asks when a new number is due.",
        Some(_) => "It is on.",
        None if waits => "It is on, and asks just now.",
        None if wrong.is_none() => "It is on, but there is no number yet. It asks again by itself.",
        None => "It is on, but there is no number yet.",
    };
    says(Color::Title, format_args!("{first}"));
    match kp {
        Some(kp) => {
            let hour = kp::hour(kp);
            // (The credit in two lines, so that what the licence is called stays in one.)
            let credit = Source::Kp.about().credit;
            let (who, licence) = credit.rsplit_once(", ").unwrap_or((credit, ""));
            says(Color::Ink, format_args!("Kp {:.2}, measured from {hour:02}:00 to {:02}:00 UTC", kp.value(), hour + 3));
            says(Color::Ink, format_args!("by {who},"));
            says(Color::Ink, format_args!("{licence}"));
            says(Color::Dim, format_args!("{LICENCE}"));
        }
        None if lights => says(Color::Ink, format_args!("Kp {usual:.2}, as usual. Nobody has measured it.")),
        None => {}
    }
    // (With its day, for it may have been off for long.)
    if let Some((last, day)) = last.and_then(|last| Some((last, Ask::kp(last)?.date()))) {
        let minute = last.rem_euclid(86_400) / 60;
        says(Color::Dim, format_args!("Last asked on {day} at {:02}:{:02} UTC.", minute / 60, minute % 60));
    }
    match wrong {
        Some(why) if on => says(Color::Late, format_args!("What is wrong: {why}")),
        Some(why) => says(Color::Late, format_args!("Not saved: {why}")),
        None => {}
    }
}
