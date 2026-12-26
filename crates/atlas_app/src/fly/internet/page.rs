//! The page of the package with internet on which somebody turns the internet on, or off again (docs/parts/internet.md). **It is off until
//! then, and nobody is asked for anything.**
//!
//! Closed it is a small button in a corner that says how strong the northern lights are, and whether that is so now or as usual. Open it is
//! a page as high as its words. All that is to be known before is there in sight, and the button that turns it on is below that, at the
//! lower edge, where a thumb is. It is at the same place when it is on, whatever stands above it.
//!
//! It is made of a [`Sheet`], as the debug package's panel is.

use super::super::App;
use super::super::sheet::paper::{LEFT, Line, Paper, Place, on, plain, rows_in};
use super::super::sheet::{EVERY, Sheet};
use super::{LICENCE, State, how_it_stands};
use atlas_frame::panel::Color;
use atlas_gate::Kp;
use atlas_gate::ask::Source;

/// What a button does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Open,
    Close,
    /// Turns it on or off.
    Turn(bool),
}

const TITLE: &str = "Northern lights";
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
const ABOUT: u32 = 5;

/// Whether it is on or off, there is hardly ever more to say than this.
const FULL: State<'_> = State {
    on: false,
    lights: true,
    waits: false,
    kp: Some(Kp { begins: 0, thirds: 0 }),
    asked: 24,
    last: Some(0),
    wrong: Some("one hundred characters that say in a few words what has gone wrong, and what that has to do with this"),
};

/// How it stands, as far as it is told in words, but for what is wrong.
#[derive(Clone, Copy, PartialEq)]
struct Brief {
    on: bool,
    lights: bool,
    waits: bool,
    kp: Option<Kp>,
    asked: u32,
    last: Option<i64>,
    is_wrong: bool,
}

impl Brief {
    fn of(state: &State<'_>) -> Self {
        let State { on, lights, waits, kp, asked, last, wrong } = *state;
        Self { on, lights, waits, kp, asked, last, is_wrong: wrong.is_some() }
    }
}

pub struct Panel {
    pub is_open: bool,
    pub sheet: Sheet<What>,
    /// How it stood when that was looked at last.
    brief: Option<Brief>,
    /// The size of the picture then, and how many pixels a point had.
    size: ((u32, u32), f64),
}

impl Default for Panel {
    fn default() -> Self {
        Self::new()
    }
}

impl Panel {
    pub fn new() -> Self {
        Self { is_open: false, sheet: Sheet::new(), brief: None, size: ((0, 0), 0.0) }
    }

    /// How long nobody has to look whether something on it has changed.
    pub fn nap(&self) -> f64 {
        if self.is_open { EVERY.as_secs_f64() } else { f64::MAX }
    }

    /// Where it is to be. (There is no button for a page that has no room.)
    pub fn place(&self, size: (u32, u32), density: f64, state: &State<'_>, usual: f32) -> Option<Place> {
        let rows = |state: &State<'_>, across: u32, button: u32| {
            // (Whoever has it on has read what it does, and may move the page to see that again.)
            let [stands, all] = read(state, usual, across, |_, _, _, _| ());
            [if state.on { stands } else { all }, all].map(|rows| 2 * button + rows)
        };
        let most = |across: u32, button: u32| {
            let all = [state, &State { on: true, ..FULL }, &State { on: false, ..FULL }];
            all.into_iter().map(|state| rows(state, across, button)[0]).max().unwrap_or(0)
        };
        // (And a row between the words and the button, if there is room for one.)
        let now = |across: u32, button: u32| rows(state, across, button).map(|rows| rows + 1);
        let page = Place::of_words(size, density, LICENCE.len() as u32 + 2 * LEFT, most, now);
        if self.is_open { page } else { page.and(Place::small(size, density)) }
    }

    /// Writes all of it. Whether anything is another character than what is drawn. `usual`: how strong the lights are if nobody is asked.
    pub fn write(&mut self, place: Place, state: &State<'_>, usual: f32) -> bool {
        let up = self.sheet.moved;
        let mut paper = self.sheet.paper(place);
        let (across, high) = (paper.across(), paper.button_rows());
        if !self.is_open {
            closed(&mut paper, state, usual);
            return self.sheet.is_other(place);
        }
        // What it is about, and a cross, which is as wide as it is high and one more, to be in its middle. (A character is twice as high
        // as wide.)
        let cross = 2 * high + 1;
        paper.button([across - cross, 0], cross, "×", Color::Button, What::Close);
        if LEFT + 2 * TITLE.len() as u32 + cross <= across {
            paper.large(LEFT, 0, plain(Color::Title), TITLE);
        } else {
            paper.text(LEFT, (high - 1) / 2, plain(Color::Title), TITLE);
        }
        // What is to be read, down to the button. If there is no room for all of it, it can be moved.
        let last = paper.down().saturating_sub(high);
        paper.between([high, last], up);
        let [_, rows] = read(state, usual, across, |row, column, ink, text| {
            paper.text(column, row, plain(ink), text);
        });
        let farthest = rows.saturating_sub(paper.seen());
        paper.more(up > 0, up < farthest);
        paper.below(last, 0);
        let (text, color) = if state.on { ("TURN OFF", Color::Button) } else { ("TURN ON", Color::ButtonOn) };
        paper.button([0, 0], across, text, color, What::Turn(!state.on));
        self.sheet.farthest = farthest;
        if up > farthest {
            (self.sheet.moved, self.sheet.is_old) = (farthest, true);
        }
        self.sheet.is_other(place)
    }
}

/// Does what a button is for.
pub(in crate::fly) fn act(app: &mut App, what: What) {
    let panel = &mut app.panel;
    match what {
        What::Open => (panel.is_open, panel.sheet.moved) = (true, 0),
        What::Close => panel.is_open = false,
        What::Turn(on) => {
            app.lights.turn(on);
            panel.sheet.moved = 0; // what it says first is new
        }
    }
    panel.sheet.is_old = true;
}

/// Writes it anew, if there is anything new. (Nothing on it goes with a movement.)
pub(in crate::fly) fn look(app: &mut App, _moving: bool) {
    let (size, density) = (app.engine.size(), app.window.density());
    let (state, usual, panel) = (app.lights.state(), app.args.kp, &mut app.panel);
    let (brief, size) = (Some(Brief::of(&state)), (size, density));
    if (brief, size) != (panel.brief, panel.size) {
        (panel.brief, panel.size, panel.sheet.is_old) = (brief, size, true);
    }
    if !panel.sheet.is_time(panel.is_open) {
        return;
    }
    let place = panel.place(size.0, size.1, &state, usual);
    if let Some(place) = panel.sheet.goes_to(place) {
        let is_other = panel.write(place, &state, usual);
        panel.sheet.show(place, is_other);
    }
}

/// The button that opens it: how strong the lights are, and why. It is blue while somebody may be asked.
fn closed(paper: &mut Paper<'_, What>, state: &State<'_>, usual: f32) {
    let strength = |kp: f32| Line::of(format_args!("Kp {kp:.1}"));
    let (first, second) = match state {
        State { lights: false, .. } => (Line::of(format_args!("lights")), "off"),
        State { on: false, .. } => (strength(usual), "usual"),
        State { kp: Some(kp), .. } => (strength(kp.value()), "now"),
        State { waits: true, .. } => (strength(usual), "asking"),
        _ => (strength(usual), "no news"),
    };
    let ground = if state.on && state.lights { Color::ButtonOn } else { Color::Button };
    let (across, high) = (paper.across(), paper.button_rows());
    paper.button([0, 0], across, "", ground, What::Open);
    for (row, text) in (high / 2 - 1..).zip([first.text(), second]) {
        paper.text(across.saturating_sub(text.len() as u32).div_ceil(2), row, on(ground), text);
    }
}

/// Hands over all that is to be read, row by row: which row that is, from which column on, in which colour, and what. How many rows say
/// how it stands, and how many there are in all.
fn read(state: &State<'_>, usual: f32, across: u32, mut each: impl FnMut(u32, u32, Color, &str)) -> [u32; 2] {
    let mut at = 0;
    let mut says = |about: &str, ink: Color, text: &str| {
        let from = LEFT + if about.is_empty() { 0 } else { ABOUT };
        each(at, LEFT, Color::Title, about);
        at += rows_in(text, [across.saturating_sub(from + LEFT); 2], |nth, part| each(at + nth, from, ink, part));
        at
    };
    let mut stands = 0;
    how_it_stands(state, usual, |ink, line| stands = says("", ink, line.text()));
    says("", Color::Dim, "");
    let mut all = stands;
    told(|(about, words)| all = says(about, Color::Ink, words));
    [stands, all]
}
