//! The debug package that may go online (docs/parts/internet.md) has the debug panel and no page of its own for that: PARTS has a switch for
//! it, and NOW says how it stands. Without a phone; with one it is `crates/atlas_android/tests/both_on_the_panel.rs`.
//!
//! Only with both features: `cargo test -p atlas_app --features internet,debug,e2e/internet,e2e/debug --test both_on_the_panel`.
#![forbid(unsafe_code)]

use atlas_app::internet::{LICENCE, State, told};
use atlas_app::panel::paper::{Button, Place};
use atlas_app::panel::{Facts, Look, Page, Panel, What};
use atlas_frame::Features;
use atlas_frame::panel::Color;
use atlas_gate::Kp;
use atlas_gate::ask::Source;
use e2e as _;

const OFF: State<'_> = State { on: false, lights: true, waits: false, kp: None, last: None, wrong: None };
/// 24 December 2026, from 6 to 9.
const NOW: State<'_> = State {
    on: true,
    kp: Some(Kp { begins: 20_811 * 86_400 + 6 * 3600, thirds: 13 }),
    last: Some(20_811 * 86_400),
    wrong: Some("cut"),
    ..OFF
};

fn written(page: Page, state: State<'static>, (size, density): ((u32, u32), f64)) -> (Panel, Place) {
    let (mut panel, place) = (Panel::new(), Place::open(size, density).expect("there is room"));
    (panel.is_open, panel.page) = (true, page);
    panel.write(place, &facts(size, state));
    // (NOW has more than there is room for: down to its end.)
    panel.sheet.moved = panel.sheet.farthest;
    panel.write(place, &facts(size, state));
    (panel, place)
}

fn facts(size: (u32, u32), state: State<'static>) -> Facts<'static> {
    Facts {
        size,
        interval: 1.0 / 60.0,
        fixed_tier: None,
        features: Features::ALL,
        wanted: Features::ALL,
        has_table: true,
        exposure_by_itself: true,
        fixed_scale: None,
        enlarges: true,
        bytes: 1,
        heat: None,
        look: Look { lat: 0.0, lon: 0.0, height: 1e7, heading: 0.0, pitch: -90.0, roll: 0.0 },
        internet: (state, 3.0),
    }
}

/// All words of it in a row, with one space between two of them.
fn words((panel, place): &(Panel, Place)) -> String {
    let letter = |word: &u32| char::from_u32(word & 0xff).filter(|c| (' '..='~').contains(c)).unwrap_or(' ');
    let rows = panel.sheet.drawn[..(place.columns * place.rows) as usize].chunks(place.columns as usize);
    let text: Vec<String> = rows.map(|row| row.iter().map(letter).collect()).collect();
    text.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

const SIZES: [((u32, u32), f64); 4] = [((1080, 2340), 2.6), ((2340, 1080), 2.6), ((1080, 1920), 3.0), ((720, 1280), 2.0)];

/// The switch is blue while somebody may be asked, and says the name of what it is for, whole.
#[test]
fn parts_has_a_switch_for_it() {
    for size in SIZES {
        for (state, color) in [(OFF, Color::Button), (NOW, Color::ButtonOn)] {
            let (panel, place) = written(Page::Parts, state, size);
            let all = &panel.sheet.buttons.all[..panel.sheet.buttons.count];
            let its: Vec<_> = all.iter().flatten().filter(|button| button.does == What::Internet).collect();
            let [button] = its[..] else { panic!("{} of them at {size:?}", its.len()) };
            let row = (button.rows[0] + (button.rows[1] - button.rows[0]) / 2) * place.columns;
            let cells = &panel.sheet.drawn[(row + button.columns[0]) as usize..(row + button.columns[1]) as usize];
            let text: String = cells.iter().filter_map(|word| char::from_u32(word & 0xff)).filter(|c| c.is_ascii_alphabetic()).collect();
            assert_eq!(text, "internet", "{size:?}");
            assert!(cells[1..cells.len() - 1].iter().all(|word| word >> 12 & 15 == color as u32), "{size:?}, {color:?}");
        }
    }
}

/// Before anybody can turn it on they have all of what that is in front of them, word for word as on the page of the package that has no debug
/// panel, and above the button that does it. Nothing else is there but the way back.
#[test]
fn before_it_is_turned_on_it_is_said_what_that_is() {
    let mut all = Vec::new();
    told(|(about, words)| all.push(format!("{about} {words}")));
    assert_eq!(all.len(), 4);
    for (size, density) in SIZES {
        let (mut panel, place) = (Panel::new(), Place::open(size, density).expect("there is room"));
        (panel.is_open, panel.page, panel.asks) = (true, Page::Parts, true);
        panel.write(place, &facts(size, OFF));
        assert_eq!(panel.sheet.farthest, 0, "there is more of it than can be seen at {size:?}");
        let buttons: Vec<_> = panel.sheet.buttons.all[..panel.sheet.buttons.count].iter().flatten().copied().collect();
        let does = |button: &Button<What>| {
            ![What::Page(Page::Now), What::Page(Page::Log), What::Page(Page::Do), What::Close].contains(&button.does)
        };
        let its: Vec<_> = buttons.iter().filter(|button| does(button)).collect();
        // (The first one is the tab of this page.)
        let [_, leaves, turns] = its[..] else { panic!("{its:?} at {size:?}") };
        assert_eq!((leaves.does, turns.does), (What::Page(Page::Parts), What::TurnOn));
        // What is above that, by itself.
        let above = (turns.rows[0] * place.columns) as usize;
        panel.sheet.drawn[above..].fill(u32::from(b' '));
        let said = words(&(panel, place));
        for told in &all {
            assert!(said.contains(told.as_str()), "{told:?} is not above the button at {size:?}: {said}");
        }
    }
}

/// While it is off that is all there is to say, and there is no number that nobody has measured. While it is on whoever has measured the number
/// is named with it, as the licence asks for.
#[test]
fn now_says_how_it_stands() {
    for size in SIZES {
        let said = words(&written(Page::Now, OFF, size));
        assert!(said.contains("internet It is off. Nobody is asked."), "{size:?}: {said}");
        assert!(!said.contains("Kp"), "{size:?}: {said}");
        // Unless it could not be kept: then it may be on again after a while, and nobody would know why.
        let said = words(&written(Page::Now, State { wrong: Some("cut"), ..OFF }, size));
        let is_there = said.contains("internet It is off. Nobody is asked until a restart. Not saved: cut");
        assert!(is_there && !said.contains("Kp"), "{size:?}: {said}");
        let said = words(&written(Page::Now, NOW, size));
        let credit = Source::Kp.about().credit;
        for part in ["Kp 4.33, measured from 06:00 to 09:00 UTC", credit, "Last asked on 2026-12-24 at 00:00 UTC.", "What is wrong: cut"] {
            assert!(said.contains(part), "{part:?} at {size:?}: {said}");
        }
        // (An address may be longer than a row.)
        assert!(said.replace(' ', "").contains(LICENCE), "{size:?}: {said}");
    }
}
