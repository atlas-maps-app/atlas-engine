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
use atlas_gate::ask::Source;

/// How it stands, line by line, and in which colour.
pub fn how_it_stands(state: &State<'_>, usual: f32, mut each: impl FnMut(Color, &Line)) {
    let State { on, lights, waits, kp, asked, last, wrong } = *state;
    let mut says = |ink: Color, what: core::fmt::Arguments<'_>| each(ink, &Line::of(what));
    let kp = kp.filter(|_| on && lights);
    let first = match kp {
        _ if !on => "It is off. Nobody is asked.",
        _ if !lights => "It is on, but the lights are switched off. Until they are back nobody is asked.",
        Some(_) => "It is on. It asks when a new number is due.",
        None if waits => "It is on, and asks just now.",
        None => "It is on, but there is no number yet. It asks again by itself.",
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
    if asked > 0 {
        let times = if asked == 1 { Line::of(format_args!("once")) } else { Line::of(format_args!("{asked} times")) };
        let minute = last.map_or(0, |last| last.rem_euclid(86_400) / 60);
        says(Color::Dim, format_args!("Asked {} in 24 hours, last {:02}:{:02} UTC.", times.text(), minute / 60, minute % 60));
    }
    if let Some(why) = wrong {
        says(Color::Late, format_args!("What is wrong: {why}"));
    }
}
