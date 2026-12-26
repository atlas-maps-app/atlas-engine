//! The page on which somebody turns the internet on (docs/parts/internet.md), without a phone and without a picture: that nobody can turn
//! it on while something is out of sight that is to be known before, that the number is never there without whose it is, that nothing is
//! cut off, and what it says of each state. What fingers do with it is in `crates/atlas_android/tests/internet_page.rs`.
//!
//! Only with the feature: `cargo test -p atlas_app --features internet,e2e/internet --test internet_page`.
#![forbid(unsafe_code)]

use atlas_app::internet::page::{Panel, What, told};
use atlas_app::internet::{LICENCE, State, how_it_stands};
use atlas_app::sheet::paper::{Button, Place};
use atlas_frame::Frame;
use atlas_frame::panel::{CELL, Color, glyph};
use atlas_gate::Kp;
use atlas_gate::ask::{Ask, Source};
use atlas_measure::{AllocScope, heap_tracking_active};
use atlas_sys::Instant;
use atlas_window::Phase;
use e2e as _; // (It counts what is taken from memory.)
use std::time::Duration;

const USUAL: f32 = 3.0;
/// 24 December 2026.
const DAY: i64 = 20_811 * 86_400;
const LONG: &str = "the folder of this program cannot be written to, for there is no room left on this phone (error 28)";

const OFF: State<'_> = State { on: false, lights: true, waits: false, kp: None, last: None, wrong: None };
const ON: State<'_> = State { on: true, ..OFF };

fn measured(hour: i64, thirds: u8) -> Option<Kp> {
    Some(Kp { begins: DAY + hour * 3600, thirds })
}

/// TURN ON takes no finger that went down before it was on show for a second: the one who taps there has just turned it off, and taps once more.
/// When the program hears of that finger has no say in it. All other buttons take one at once.
#[test]
fn turn_on_takes_no_second_tap() {
    let (mut panel, size, density) = (Panel::new(), (1080, 2340), 2.6);
    panel.is_open = true;
    let place = panel.place(size, density, &OFF, USUAL).expect("there is room");
    panel.write(place, &OFF, USUAL);
    panel.sheet.show(place, true);
    let middle = |does: What| {
        let button = panel.sheet.buttons.all.iter().flatten().find(|button| button.does == does).expect("a button");
        let along = |side: usize, of: [u32; 2]| f64::from(place.at[side]) + f64::from((of[0] + of[1]) * CELL[side] * place.scale) / 2.0;
        (along(0, button.columns), along(1, button.rows))
    };
    let (on, cross) = (middle(What::Turn(true)), middle(What::Close));
    let taps = |sheet: &mut atlas_app::sheet::Sheet<What>, at: (f64, f64), when: Instant| {
        assert_eq!(sheet.takes(0, Phase::Down, at, density, when), Some(None));
        sheet.takes(0, Phase::Up, at, density, when).expect("a finger of its own")
    };
    let after = |since: Instant, ms: u64| since.checked_add(Duration::from_millis(ms)).expect("a time");
    // At the start nobody has turned anything off.
    let begin = Instant::now();
    assert_eq!(taps(&mut panel.sheet, on, begin), Some(What::Turn(true)));
    let before = panel.sheet.changes();
    panel.sheet.has_to_be_read(What::Turn(true));
    assert_ne!(panel.sheet.changes(), before, "without a picture of it nobody could ever turn it on again");
    // Nobody has seen it yet, however long that takes.
    assert_eq!(taps(&mut panel.sheet, on, after(begin, 60_000)), None);
    assert_eq!(taps(&mut panel.sheet, cross, begin), Some(What::Close));
    let earliest = Instant::now();
    panel.sheet.is_on_show();
    let latest = Instant::now();
    // (And only the first picture counts.)
    std::thread::sleep(Duration::from_millis(20));
    panel.sheet.is_on_show();
    for when in [begin, after(earliest, 0), after(earliest, 999)] {
        assert_eq!(taps(&mut panel.sheet, on, when), None);
        assert_eq!(taps(&mut panel.sheet, cross, when), Some(What::Close));
    }
    assert_eq!(taps(&mut panel.sheet, on, after(latest, 1001)), Some(What::Turn(true)));
}

/// Every way in which it can stand, more or less, with the longest words.
fn states() -> Vec<State<'static>> {
    let mut all = Vec::new();
    for (on, lights, waits) in (0..8).map(|n| (n & 1 == 1, n & 2 == 2, n & 4 == 4)) {
        for kp in [None, measured(21, 26)] {
            for last in [None, Some(DAY + 7 * 3600 + 12 * 60), Some(DAY + 86_399)] {
                all.extend([None, Some(LONG)].map(|wrong| State { on, lights, waits, kp, last, wrong }));
            }
        }
    }
    all
}

/// Phones and tablets, upright and lying, with letters and buttons as large as is usual and as people can have them, one that folds, and a
/// phone's display that is shared with another program: width and height, and pixels to a point.
const SIZES: [((u32, u32), f64); 26] = [
    ((1080, 2340), 2.6),
    ((2340, 1080), 2.6),
    ((1080, 2400), 3.0),
    ((2400, 1080), 3.0),
    ((1440, 3120), 3.5),
    ((3120, 1440), 3.5),
    ((720, 1600), 2.0),
    ((1600, 720), 2.0),
    ((1080, 1920), 3.0),
    ((1920, 1080), 3.0),
    ((720, 1280), 2.0),
    ((1280, 720), 2.0),
    ((1080, 2340), 3.375),
    ((2340, 1080), 3.375),
    ((1080, 2340), 4.0),
    ((2340, 1080), 4.0),
    ((360, 640), 1.0),
    ((640, 360), 1.0),
    ((904, 2316), 2.625),
    ((2316, 904), 2.625),
    ((1840, 2208), 2.625),
    ((1600, 2560), 2.0),
    ((2560, 1600), 1.0),
    ((1080, 1000), 2.6),
    ((1170, 1080), 2.6),
    ((1080, 1160), 2.6),
];

/// The page or the button in a picture of this size.
fn written(state: &State<'_>, is_open: bool, size: (u32, u32), density: f64) -> (Panel, Place) {
    let mut panel = Panel::new();
    panel.is_open = is_open;
    let place = panel.place(size, density, state, USUAL).unwrap_or_else(|| panic!("nothing of it is there at {size:?} with {density}"));
    panel.write(place, state, USUAL);
    (panel, place)
}

/// What it says, row by row, with `#` for what is no letter.
fn text(panel: &Panel, place: Place) -> Vec<String> {
    let letter = |word: &u32| if (32..127).contains(&(word & 0xff)) { (word & 0xff) as u8 as char } else { '#' };
    panel.sheet.drawn.chunks(place.columns as usize).take(place.rows as usize).map(|row| row.iter().map(letter).collect()).collect()
}

/// The words of all that, one after the other, with one space between them, whatever row they are in.
fn words(rows: &[String]) -> String {
    rows.iter().flat_map(|row| row.split_whitespace()).collect::<Vec<_>>().join(" ")
}

/// What is to be known before: about what, and the words.
fn all_told() -> Vec<(String, String)> {
    let mut all = Vec::new();
    told(|(about, words)| all.push((about.to_string(), words.to_string())));
    all
}

fn button(panel: &Panel, does: What) -> Button<What> {
    let all: Vec<_> = panel.sheet.buttons.all[..panel.sheet.buttons.count].iter().flatten().filter(|button| button.does == does).collect();
    assert_eq!(all.len(), 1, "{does:?}");
    *all[0]
}

/// **As long as it is off, whoever sees the button that turns it on sees all that is to be known before, at any size, and has not to move
/// anything for that.** (What it is about is beside its first row, and so among its words.)
#[test]
fn nobody_can_turn_it_on_while_something_is_out_of_sight() {
    let (mut count, all) = (0, all_told());
    for (size, density) in SIZES {
        for state in states().iter().filter(|state| !state.on) {
            let (panel, place) = written(state, true, size, density);
            let (rows, what) = (text(&panel, place), format!("{size:?} with {density}: {place:?}, {state:?}"));
            assert_eq!(panel.sheet.farthest, 0, "{what}");
            let on = button(&panel, What::Turn(true));
            let label = |row: &String| row.contains("TURN ON");
            assert!(rows[on.rows[0] as usize..on.rows[1] as usize].iter().any(label), "{what}\n{rows:#?}");
            // Above the button, all of it, in this order.
            let above = words(&rows[..on.rows[0] as usize]);
            let mut from = 0;
            for (about, words) in &all {
                let there = above[from..].find(&format!("{about} {words}"));
                from += there.unwrap_or_else(|| panic!("{words:?} is not there as a whole: {what}\n{rows:#?}"));
            }
            let stands = above.find("It is off. Nobody is asked").expect("how it stands");
            assert!(stands < above.find(&all[0].1).unwrap(), "{what}");
            count += 1;
        }
    }
    assert_eq!(count, SIZES.len() * states().len() / 2);
}

/// What is told before is what the list of questions says: who, how often, and what. If that is ever another one this has to be as well.
#[test]
fn it_tells_what_is_true() {
    let about = Source::Kp.about();
    let all = all_told();
    let told = |which: &str| &all.iter().find(|(about, _)| about == which).expect("it is told").1;
    assert_eq!((about.host, all.len()), ("kp.gfz.de", 4));
    assert!(told("who").contains(about.host) && told("who").contains(&format!("at most {} times in 24 hours", about.a_day)));
    // Two questions of different days differ in two dates and in nothing else: those of a day and of the one before.
    let text = |day: i64| Ask::kp(DAY + day * 86_400).expect("a question").text();
    let first = text(0).replace("2026-12-24", "TODAY").replace("2026-12-23", "YESTERDAY");
    assert_eq!(first, text(5).replace("2026-12-29", "TODAY").replace("2026-12-28", "YESTERDAY"));
    assert!(first.contains("TODAY") && first.contains("YESTERDAY") && told("sent").contains("Two dates, today's and yesterday's."));
    assert!(told("seen").contains("internet address"));
}

/// Wherever a number is that somebody has measured, there is whose it is, with the licence, as a whole and without moving the page. (On the
/// small button there is room for the number alone. It leads there.)
#[test]
fn a_number_is_never_without_whose_it_is() {
    for (size, density) in SIZES {
        for state in states() {
            let (panel, place) = written(&state, true, size, density);
            let (rows, what) = (text(&panel, place), format!("{size:?} with {density}: {place:?}, {state:?}"));
            let said = words(&rows);
            let is_there = said.contains("Kp 8.67");
            assert_eq!(is_there, state.on && state.lights && state.kp.is_some(), "{what}\n{rows:#?}");
            let whose = format!("Kp 8.67, measured from 21:00 to 24:00 UTC by {} {LICENCE}", Source::Kp.about().credit);
            assert_eq!(said.contains(&whose), is_there, "{what}\n{rows:#?}");
            // And so is all else that says how it stands.
            let mut stands = Vec::new();
            how_it_stands(&state, USUAL, |_, line| stands.push(line.text().to_string()));
            assert!(said.contains(&words(&stands)), "{what}: {stands:#?} is not all in\n{rows:#?}");
        }
    }
}

/// Nothing is cut off or lies over anything else, each button is as large as a finger needs, and the page can be moved until all was seen.
/// The large button is where it was, whatever stands above it, and nothing is under the bar that Android may lay over a picture.
#[test]
fn everything_has_its_place() {
    let all = all_told();
    for (size, density) in SIZES {
        let mut turns = Vec::new();
        for state in states() {
            let (mut panel, place) = written(&state, true, size, density);
            let what = format!("{size:?} with {density}: {place:?}, {state:?}");
            let mut missing: Vec<&str> = all.iter().flat_map(|(_, words)| words.split_whitespace()).collect();
            loop {
                let rows = text(&panel, place);
                missing.retain(|word| !rows.iter().any(|row| row.contains(word)));
                let buttons = [button(&panel, What::Close), button(&panel, What::Turn(!state.on))];
                assert_eq!(panel.sheet.buttons.count, 2, "{what}");
                for button in buttons {
                    let [high, wide] = [button.rows, button.columns].map(|[from, to]| f64::from(to - from));
                    assert!(high * f64::from(CELL[1] * place.scale) >= 48.0 * density, "{what}: {button:?}");
                    assert!(wide * f64::from(CELL[0] * place.scale) >= 48.0 * density, "{what}: {button:?}");
                    assert!(button.columns[1] <= place.columns - place.free[1] && button.rows[1] <= place.down(), "{what}: {button:?}");
                    // Its edges are whole.
                    for row in button.rows[0]..button.rows[1] {
                        let ends = [button.columns[0], button.columns[1] - 1]
                            .map(|column| panel.sheet.drawn[(row * place.columns + column) as usize] & 0xff);
                        let edges = |side: usize| glyph::EDGES.map(|row| row[side]);
                        assert!(edges(0).contains(&ends[0]) && edges(2).contains(&ends[1]), "{what}: {button:?}\n{rows:#?}");
                    }
                }
                turns.push(place.at[1] + buttons[1].rows[0] * CELL[1] * place.scale);
                if panel.sheet.moved >= panel.sheet.farthest {
                    break;
                }
                panel.sheet.moved += 1;
                panel.write(place, &state, USUAL);
            }
            assert_eq!(missing, [""; 0], "{what}");
            // The bar with three buttons, below or at the left.
            let (lies, bar) = (size.0 > size.1, 48.0 * density);
            let is_large = f64::from(size.0.min(size.1)) >= 600.0 * density;
            let begins = f64::from(place.at[0] + place.free[0] * CELL[0] * place.scale);
            let ends = f64::from(place.at[1] + place.down() * CELL[1] * place.scale);
            assert!(!lies || begins >= bar, "{what}");
            assert!((lies && !is_large) || ends <= f64::from(size.1) - bar, "{what}");
        }
        assert!(turns.iter().all(|at| *at == turns[0]), "the button is not always at the same place at {size:?} with {density}: {turns:?}");
    }
}

/// On usual phones the map has at least two fifths of the picture, whatever the page says.
#[test]
fn there_is_a_map_beside_it() {
    for (size, density) in SIZES.into_iter().take(8) {
        for state in states() {
            let (_, place) = written(&state, true, size, density);
            let covers = if size.0 > size.1 {
                f64::from(place.columns * CELL[0] * place.scale) / f64::from(size.0)
            } else {
                1.0 - f64::from(place.at[1]) / f64::from(size.1)
            };
            assert!(covers <= 0.6, "{covers} of {size:?} with {density}: {place:?}, {state:?}");
        }
    }
}

/// Closed it is a small button: as large as a finger needs, and hardly larger. Both its rows are on it as a whole.
#[test]
fn the_button_in_the_corner_is_small() {
    for (size, density) in SIZES {
        for state in states() {
            let (panel, place) = written(&state, false, size, density);
            let (rows, what) = (text(&panel, place), format!("{size:?} with {density}: {place:?}, {state:?}"));
            let button = button(&panel, What::Open);
            assert_eq!((button.rows, button.columns), ([0, place.rows], [0, place.columns]), "{what}");
            for (nth, cells) in [place.columns, place.rows].into_iter().enumerate() {
                let points = f64::from(cells * CELL[nth] * place.scale) / density;
                assert!((48.0..=64.0).contains(&points), "{points}: {what}");
            }
            let first = match (state.lights, state.on, state.kp) {
                (false, ..) => "lights off",
                (true, true, Some(_)) => "Kp 8.7 now",
                (true, true, None) => ["Kp 3.0 no news", "Kp 3.0 asking"][usize::from(state.waits)],
                (true, false, _) => "Kp 3.0 usual",
            };
            let inside: Vec<String> = rows.iter().map(|row| row.replace('#', " ")).collect();
            assert_eq!(words(&inside), first, "{what}\n{rows:#?}");
            // It is blue only while somebody may be asked.
            let ground = panel.sheet.drawn[(place.columns + 1) as usize] >> 12 & 15;
            let right = if state.on && state.lights { Color::ButtonOn } else { Color::Button };
            assert_eq!(ground, right as u32, "{what}");
        }
    }
}

/// What it says of how it stands, word for word.
#[test]
fn it_says_how_it_stands() {
    let says = |state: State<'_>| {
        let mut all = Vec::new();
        how_it_stands(&state, USUAL, |_, line| all.push(line.text().to_string()));
        all
    };
    let usual = "Kp 3.00, as usual. Nobody has measured it.";
    assert_eq!(says(OFF), ["It is off. Nobody is asked.", usual]);
    // When somebody was asked last is said also when it is off, and on which day. And a number that is not on show is not said.
    let (last, asked_last) = (Some(DAY + 7 * 3600 + 12 * 60 + 59), "Last asked on 2026-12-24 at 07:12 UTC.");
    let asked = State { last, kp: measured(6, 13), ..OFF };
    assert_eq!(says(asked), ["It is off. Nobody is asked.", usual, asked_last]);
    assert_eq!(says(State { waits: true, ..ON }), ["It is on, and asks just now.", usual]);
    assert_eq!(says(ON), ["It is on, but there is no number yet. It asks again by itself.", usual]);
    let measured = State { on: true, ..asked };
    let with = [
        "It is on. It asks when a new number is due.",
        "Kp 4.33, measured from 06:00 to 09:00 UTC",
        "by GFZ Helmholtz Centre for Geosciences,",
        "CC BY 4.0",
        "creativecommons.org/licenses/by/4.0",
        asked_last,
    ];
    assert_eq!([false, true].map(|waits| says(State { waits, ..measured })), [with, with]);
    // Lights that are not in the picture ask nobody, and have no strength.
    let dark = "It is on, but the lights are switched off. Until they are back nobody is asked.";
    assert_eq!(says(State { lights: false, last: None, ..measured }), [dark]);
}

/// Something is wrong, and that may be why nobody will be asked. So it is not said that somebody is, or will be: neither with a number nor
/// without one. And if it could not be kept that it is off, that is said, with what follows from it.
#[test]
fn while_something_is_wrong_it_promises_nothing() {
    let says = |state: State<'_>| {
        let mut all = Vec::new();
        how_it_stands(&state, USUAL, |_, line| all.push(line.text().to_string()));
        all
    };
    let is_wrong = State { wrong: Some("no folder"), ..ON };
    let what = "What is wrong: no folder";
    assert_eq!(says(is_wrong), ["It is on, but there is no number yet.", "Kp 3.00, as usual. Nobody has measured it.", what]);
    let with = says(State { kp: measured(6, 13), ..is_wrong });
    assert_eq!((with[0].as_str(), with.last().unwrap().as_str()), ("It is on.", what));
    let off = says(State { on: false, ..is_wrong });
    assert_eq!(off[0], "It is off. Nobody is asked until a restart.");
    assert_eq!(off.last().unwrap(), "Not saved: no folder");
}

/// Whatever it says, it says without asking for memory, and it is the same as before if nothing has changed.
#[test]
fn to_write_it_asks_for_no_memory() {
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let (mut panel, mut frame, all) = (Panel::new(), Frame::new(), states());
    for is_open in [false, true] {
        panel.is_open = is_open;
        let mut others = 0;
        for state in &all {
            let scope = AllocScope::begin();
            let place = panel.place((1080, 2340), 2.6, state, USUAL).expect("there is room");
            others += usize::from(panel.write(place, state, USUAL));
            panel.sheet.show(place, true);
            panel.sheet.put(&mut frame);
            assert_eq!(scope.allocs(), 0, "{state:?}");
            assert_eq!((frame.panel.check(), frame.panel.at, frame.panel.rows), (Ok(()), place.at, place.rows));
            assert_eq!(frame.panel.drawn(), &panel.sheet.drawn[..(place.columns * place.rows) as usize]);
            assert!(!panel.write(place, state, USUAL), "{state:?} is another one though nothing has changed");
        }
        assert!(others > 5, "{others}");
    }
}
