//! How active the aurora is, out of an answer that somebody has fetched and named (`--kp`).

use crate::Args;
use alloc::format;
use alloc::string::{String, ToString};
use atlas_frame::Features;
use atlas_gate::Kp;
use atlas_gate::ask::Source;
use atlas_sys::Path;

/// Puts the number of the file in the place of the one that was given or is usual, if a file was named
/// and an aurora is wanted. It is the one of the moment that is shown.
pub fn give(args: &mut Args) -> Result<(), String> {
    let Some(file) = args.kp_file.as_ref().filter(|_| args.features.contains(Features::AURORA)) else { return Ok(()) };
    let about = Source::Kp.about();
    let wrong = |why: String| format!("{file}: {why}");
    let answer = atlas_sys::read_file(&Path::from(file), about.most).map_err(|e| wrong(e.to_string()))?;
    let index = atlas_gate::kp_index(&answer).map_err(|e| wrong(e.to_string()))?;
    let moment = args.time.unwrap_or_else(crate::now) as i64;
    let Some(kp) = index.at(moment) else {
        let Some(last) = index.last() else { return Err(wrong("there is no number in it".to_string())) };
        let far = if moment < last.begins { "after" } else { "before" };
        let hours = (moment.abs_diff(last.begins) / 3600) as usize;
        return Err(wrong(format!("there is no number for this moment in it, the last one begins {hours} h {far} it")));
    };
    args.kp = kp.value();
    args.kp_from = Some(from(kp));
    Ok(())
}

/// The hour of the day at which it begins, in UTC. (It is less than nine hours old. So this says which day it was.)
pub fn hour(kp: Kp) -> usize {
    (kp.begins.rem_euclid(86_400) / 3600) as usize
}

/// What it is, from when, and who has measured it. The licence asks for that.
pub fn from(kp: Kp) -> String {
    format!("{:.2}, for the three hours from {:02}:00 UTC on ({})", kp.value(), hour(kp), Source::Kp.about().credit)
}
