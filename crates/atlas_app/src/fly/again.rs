//! Android ends a program when it needs its memory, or when something changes that it cannot go on
//! with, and starts it again when people come back. For them it has never been away: the flight goes
//! on where it was.
//!
//! What is kept is what the flight itself changes, which `atlas_gate::Flight` lists. The options are
//! not among it. They are there again; and if they are others than before, somebody wants to see
//! something else, and nothing of what was kept is found (`atlas_window`).
//!
//! It may be a newer program that goes on, installed over the older one. What somebody has switched stays as it is, and a part that
//! is new is as at every start.

use super::App;
use crate::{Args, complain, say};
use alloc::string::ToString;
use atlas_camera::Camera;
use atlas_frame::Features;
use atlas_gate::{Flight, flight};
use atlas_globe::MAX_TIER;
use atlas_window::Window;

/// The parts that there are, a bit each, up to the newest one that somebody can switch.
const PARTS: u32 = 2 * Features::AURORA_IMAGE.0 - 1;

/// Where the flight begins, and with which camera: where the options say, or where it was when the
/// system ended the program.
pub fn start(window: &Window, args: &Args) -> (Flight, Camera) {
    let mut camera = args.camera();
    let (exposure, tier) = (args.exposure_given.then_some(args.exposure), args.tier_given.then_some(args.tier.min(MAX_TIER)));
    let mut begins = Flight {
        pos: camera.pos,
        orient: camera.orient,
        moved: 0.0,
        exposure,
        parts: args.features.0,
        known: PARTS,
        tier,
        scale: args.scale,
    };
    if let Some(kept) = window.kept() {
        match flight(&kept, PARTS, MAX_TIER + 1) {
            Ok(there) => {
                say(format_args!("goes on where it was"));
                let new = args.features.0 & !there.known;
                (camera.pos, camera.orient, begins) = (there.pos, there.orient, Flight { parts: there.parts | new, ..there });
            }
            Err(why) => complain("begins at its start", &why.to_string()),
        }
    }
    (begins, camera)
}

/// Leaves where the flight is with the window, where the system finds it whenever it likes.
pub fn keep(app: &App) {
    let Camera { pos, orient, .. } = app.camera;
    let (moved, exposure, parts, tier) = (app.moved, app.fixed_exposure, app.wanted.0, app.fixed_tier);
    // (Where somebody has gone to look with the panel it is another time of day only as long as they do.)
    #[cfg(feature = "debug")]
    let moved = moved - app.panel.lent();
    app.window.keep(&Flight { pos, orient, moved, exposure, parts, known: PARTS, tier, scale: app.fixed_scale }.bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_args;

    /// Wherever the options take somebody, the flight can go on from there.
    #[test]
    fn goes_on_from_wherever_options_lead() {
        for height in ["-10000", "0", "2", "17000000", "1000000000"] {
            for (lat, lon) in [(-90, 0), (90, 180), (0, -180), (0, 0), (47, 8), (-33, 151)] {
                let place = format!("--window --alt {height} --lat {lat} --lon {lon} --heading 350 --pitch -45 --roll 170");
                for rest in ["", " --exposure 1e-6 --tier 0 --scale 0.5", " --exposure 1e9 --tier 3 --no-names --scale 1", " --ground"] {
                    let args = parse_args((place.clone() + rest).split(' ').map(String::from), false).expect("they are right");
                    let Camera { pos, orient, .. } = args.camera();
                    let (exposure, tier) = (args.exposure_given.then_some(args.exposure), args.tier_given.then_some(args.tier));
                    let there = Flight { pos, orient, moved: 0.0, exposure, parts: args.features.0, known: PARTS, tier, scale: args.scale };
                    assert_eq!(flight(&there.bytes(), PARTS, MAX_TIER + 1), Ok(there), "{place}{rest}");
                }
            }
        }
    }

    /// A part that is newer than what this file knows would make every flight begin anew.
    #[test]
    fn knows_every_part() {
        // (Buildings are on as soon as somebody says where some are, and the ground is a surface if somebody asks for that. The two
        // do not go together.)
        let parts = |words: &str| parse_args(words.split(' ').map(String::from), false).expect("they are right").features.0;
        let all = parts("--window --aurora 3 --buildings FILE") | parts("--window --ground");
        assert_eq!(all, PARTS, "all of them are on at first, and the newest is the last");
    }

    /// A newer program reads what an older one has left, which says with a bit for each part whether it was on. So a part never gets
    /// another bit, and a bit never another part. (New ones come after the last.)
    #[test]
    fn each_part_keeps_its_bit() {
        let first = "atmosphere graticule aurora dither sun land lakes ice rivers borders names moon planets stars relief roads";
        for (bit, part) in first.split(' ').chain(["air-table", "buildings", "ground", "aurora-image"]).enumerate() {
            let on = |words: &str| parse_args(words.split(' ').map(String::from), false).expect(part).features.0;
            // (With a surface of the ground there is no map of the land.)
            let (with, without) = match part {
                "buildings" => (on("--window --buildings FILE"), on("--window")),
                "ground" => (on("--window --ground"), on("--window")),
                _ => (on("--window --aurora 3"), on(&format!("--window --aurora 3 --no-{part}"))),
            };
            assert_eq!(with & !without, 1 << bit, "{part}");
        }
        assert_eq!(PARTS, (1 << 20) - 1, "and there are no others");
    }
}
