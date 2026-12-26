//! The page after a start that has not gone well: the one before this ended before a picture of it had been there for a while
//! (`atlas_window::debug::last_start_failed`). Whatever has ended it may do so again, and before anybody can open the panel. So this
//! start asks nothing of the GPU. It paints one page by hand, with the letters and the buttons of the panel, says how the last one has
//! ended, and hands on the log. Then the program ends, and the next start is one like any other.

use super::super::sheet::paper::{Buttons, LEFT, Line, Paper, Place, plain, rows_of};
use alloc::{format, string::String};
use atlas_engine::panel::{FONT, SRGB};
use atlas_frame::panel::{CELL, Color, MAX_CELLS};
use atlas_window::debug::Export;
use atlas_window::{Event, Phase, Window};
use core::time::Duration;

/// What a button does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Does {
    Share,
    Leave,
}

/// How far it is with the log.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Log {
    /// Nobody has asked for it.
    Waits,
    /// It is asked for, and will be put together as soon as the page says so.
    Wanted,
    /// It is there, or it cannot be had. The page says which.
    Saved,
    Refused,
}

pub struct Page<'a> {
    /// How the last start has ended.
    how: &'a str,
    pub log: Log,
    pub said: Line,
    pub cells: [u32; MAX_CELLS],
    pub buttons: Buttons<Does>,
    pub place: Option<Place>,
    /// The finger that is on a button, and on which.
    held: Option<(u32, Does)>,
}

impl<'a> Page<'a> {
    pub fn new(how: &'a str) -> Self {
        Self { how, log: Log::Waits, said: Line::EMPTY, cells: [0; MAX_CELLS], buttons: Buttons::NONE, place: None, held: None }
    }

    /// Writes it for a picture of this size.
    pub fn write(&mut self, size: (u32, u32), density: f64) {
        let place = Place::alone(size, density);
        self.place = Some(place);
        let mut paper = Paper::new(&mut self.cells, &mut self.buttons, place, self.held.map(|(_, does)| does));
        let (across, high) = (paper.across(), paper.button_rows());
        // The buttons are at the lower end, side by side where there is room for that.
        let is_beside = across >= 48;
        let first = place.down().saturating_sub(if self.log == Log::Waits && !is_beside { 2 * high } else { high });
        match self.log {
            Log::Waits => {
                let half = if is_beside { across / 2 } else { across };
                let at = if is_beside { [half, first] } else { [0, first + high] };
                paper.button([0, first], half, "SAVE AND SHARE THE LOG", Color::ButtonOn, Does::Share);
                paper.button(at, across - at[0], "NOT NOW", Color::Button, Does::Leave);
            }
            Log::Wanted => {}
            Log::Saved | Log::Refused => paper.button([0, first], across, "CLOSE", Color::ButtonOn, Does::Leave),
        }
        // What is to be read, down to them.
        for (nth, line) in (0..).zip(["The last start", "did not go well"]) {
            paper.large(LEFT, 2 * nth, plain(Color::Title), line);
        }
        let mut at = 5;
        let mut says = |ink: Color, text: &str| {
            at += 1 + rows_of(text, paper.text_across(), |nth, part| {
                if at + nth < first {
                    paper.text(LEFT, at + nth, plain(ink), part);
                }
            });
        };
        match self.log {
            Log::Waits => {
                says(Color::Late, self.how);
                says(Color::Ink, "The log says more. It will be a file in Download/Atlas, and only those you send it to will see it.");
            }
            Log::Wanted => says(Color::Ink, "Getting the log ready ..."),
            Log::Saved | Log::Refused => {
                says(if self.log == Log::Saved { Color::Ink } else { Color::Late }, self.said.text());
                says(Color::Dim, "The next start will be an ordinary one.");
            }
        }
    }

    /// Paints it as the GPU would, over nothing: so many pixels of memory are a row.
    pub fn paint(&self, (width, height): (u32, u32), row: usize, pixels: &mut [u32]) {
        let color = |which: u32| SRGB[which as usize & 15].swap_bytes() >> 8 | 0xff00_0000;
        for (row, y) in pixels.chunks_mut(row.max(1)).zip(0..height) {
            for (pixel, x) in row.iter_mut().zip(0..width) {
                *pixel = color(self.dot((x, y)).unwrap_or(Color::Ground as u32));
            }
        }
    }

    /// The colour of a pixel, if there is a character at it. (What its ground lets through is the same ground.)
    fn dot(&self, at: (u32, u32)) -> Option<u32> {
        let place = self.place?;
        let (x, y) = (at.0.checked_sub(place.at[0])? / place.scale, at.1.checked_sub(place.at[1])? / place.scale);
        let (column, row) = (x / CELL[0], y / CELL[1]);
        if column >= place.columns || row >= place.rows {
            return None;
        }
        let word = self.cells[(row * place.columns + column) as usize];
        let (mut x, mut y) = (x % CELL[0], y % CELL[1]);
        // A quarter of a letter that is twice as large.
        if word >> 24 & 1 == 1 {
            (x, y) = (x / 2 + 4 * (word >> 25 & 1), y / 2 + 8 * (word >> 26 & 1));
        }
        let nth = y * CELL[0] + x;
        let is_ink = FONT[(4 * (word & 127) + nth / 32) as usize] >> (nth % 32) & 1 == 1;
        Some(if is_ink { word >> 8 & 15 } else { word >> 12 & 15 })
    }

    /// A finger does something at this place, in pixels. What it has pressed, and whether the page looks different now.
    pub fn finger(&mut self, id: u32, phase: Phase, at: (f64, f64)) -> (Option<Does>, bool) {
        let does = self.place.and_then(|place| place.cell(at)).and_then(|cell| self.buttons.at(cell));
        let before = self.held;
        match phase {
            Phase::Down => self.held = before.filter(|(held, _)| *held != id).or(does.map(|does| (id, does))),
            Phase::Moved => {}
            Phase::Up | Phase::Cancelled => self.held = before.filter(|(held, _)| *held != id),
        }
        let pressed = before.filter(|(held, on)| phase == Phase::Up && *held == id && does == Some(*on));
        (pressed.map(|(_, does)| does), self.held != before)
    }
}

/// Shows it until somebody has decided. Whether it could be shown: if not, the program goes its usual way.
pub fn shows(window: &mut Window, how: &str) -> Result<bool, String> {
    let mut page = Page::new(how);
    let (mut is_new, mut leaves) = (true, false);
    while !leaves {
        let (density, mut is_painted) = (window.density(), false);
        let can = window.paint(is_new, &mut |size, row, pixels| {
            page.write(size, density);
            page.paint(size, row, pixels);
            is_painted = true;
        })?;
        if !can {
            return Ok(false);
        }
        is_new &= !is_painted;
        // (In there the window may have become another one, with more or fewer pixels to a point.)
        if is_painted && window.density() != density {
            is_new = true;
            continue;
        }
        // (Not before the page says so. If there is no window now that waits for one: nobody can choose whom to give it to without it.)
        if page.log == Log::Wanted && !is_new {
            let about = format!("This start has drawn nothing. {how}\n");
            (page.log, page.said) = match window.export(Export::Share, &about) {
                Ok(name) => (Log::Saved, Line::of(format_args!("Saved: {name} in Download/Atlas"))),
                Err(why) => (Log::Refused, Line::of(format_args!("{why}"))),
            };
            // (That may take seconds. Whoever has tapped again meanwhile has not meant the button that comes now.)
            window.poll(|event| leaves |= matches!(event, Event::CloseRequested));
            page.held = None;
            is_new = true;
            continue;
        }
        window.wait(Duration::from_secs(60));
        window.poll(|event| match event {
            Event::Touch(touched) => {
                let finger = touched.touch();
                let (does, looks_different) = page.finger(finger.finger, finger.phase, (finger.x * density, finger.y * density));
                is_new |= looks_different;
                match does {
                    Some(Does::Share) => page.log = Log::Wanted,
                    Some(Does::Leave) => leaves = true,
                    None => {}
                }
            }
            Event::FocusLost => is_new |= page.held.take().is_some(),
            Event::CloseRequested => leaves = true,
            _ => {}
        });
    }
    Ok(true)
}
