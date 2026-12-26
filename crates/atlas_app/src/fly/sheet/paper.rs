//! Where a sheet is, and what is written and drawn on it: a grid of characters (`atlas_frame::panel`), with buttons that a
//! finger finds. Nothing here asks for memory.

use atlas_frame::panel::{CELL, Color, Look, MAX_CELLS, glyph};
use atlas_sys::Float;
use core::fmt;

/// The least that a button is high and wide, and that the closed one stays off a corner of the picture, in points: as much as
/// a finger needs (Android asks for 48), and more than the round corners of displays take away.
const FINGER: f64 = 48.0;
const OFF_THE_CORNER: f64 = 24.0;
/// Where Android has three buttons to go back and home it may lay a bar with them over the picture, so high or wide, in points: below,
/// and at one side of a small display that lies. Nobody can press what is under it. So the panel is a little more than a half.
const BAR: f64 = 48.0;
/// A display with so many points along its shorter side has it below, however it is held.
const LARGE: f64 = 600.0;
/// So many characters across, and so many rows, are enough: a page with more of them is moved with a finger. If fewer fit, letters
/// are smaller, down to half of what the display would have them.
pub const MADE_FOR: [u32; 2] = [36, 18];
/// A page that is alone and is not moved has room for this many characters in all, if letters may be smaller for that.
const ALONE: u32 = 1100;
/// With fewer than so many across there is none: what is on its buttons would not fit.
const LEAST_ACROSS: u32 = 33;
/// A button that is alone over the picture has room for as many at least, its edges and all.
const SMALL: [u32; 2] = [8, 4];
/// And never more than this.
pub const MOST: [u32; 2] = [64, 32];

/// Where a sheet is in a picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    /// Its upper left corner, in pixels.
    pub at: [u32; 2],
    pub columns: u32,
    pub rows: u32,
    /// Pixels to a dot of a letter.
    pub scale: u32,
    /// So many columns on either side, and rows below, stay free: of all that is to be read.
    pub free: [u32; 3],
    /// So many rows a button has.
    pub button: u32,
}

fn whole(x: f64) -> u32 {
    x.max(0.0) as u32
}

impl Place {
    /// Of an open one in a picture of this size with so many pixels to a point: the lower half, or the left one if it is wider
    /// than high, and that is wide enough, and what a bar of the system may take of it. Nothing, if there is too little room for
    /// anything.
    pub fn open(size: (u32, u32), density: f64) -> Option<Self> {
        let left = if size.0 > size.1 { Self::half(size, density, true) } else { None };
        left.or_else(|| Self::half(size, density, false))
    }

    /// Of a page that has all of the picture to itself: in the middle of it, off its corners, and nowhere under a bar of the system. Its
    /// letters are as large as there is room for all of it.
    pub fn alone((width, height): (u32, u32), density: f64) -> Self {
        let is_large = f64::from(width.min(height)) >= LARGE * density;
        let room = [(width, width > height), (height, width <= height || is_large)].map(|(side, has_bar)| {
            let off = if has_bar { BAR } else { OFF_THE_CORNER };
            side.saturating_sub(2 * whole(Float::ceil(off * density)))
        });
        // (If somebody has everything enlarged, few letters are in a row, and it takes more rows than anywhere else.)
        let count = |scale: u32| {
            let columns = (room[0] / (CELL[0] * scale)).clamp(1, MOST[0]);
            let most = if columns < MADE_FOR[0] { MAX_CELLS as u32 / columns } else { MOST[1] };
            [columns, (room[1] / (CELL[1] * scale)).clamp(1, most)]
        };
        let is_enough = |scale: &u32| count(*scale)[0] >= MADE_FOR[0] && count(*scale).iter().product::<u32>() >= ALONE;
        let wanted = whole(density + 0.5).max(1);
        let least = wanted.div_ceil(2);
        let scale = (least..=wanted).rev().find(is_enough).unwrap_or(least);
        let [columns, rows] = count(scale);
        let at = [width.saturating_sub(columns * CELL[0] * scale) / 2, height.saturating_sub(rows * CELL[1] * scale) / 2];
        Self { at, columns, rows, scale, free: [0; 3], button: Self::button(density, scale) }
    }

    /// Of a page that is as high as its words are, but no more than a half of the picture, at its lower edge. Or at its left one if it is
    /// wider than high. `least`: how many characters its longest word takes. `most`: if so many are across, and a button has so many rows,
    /// how many rows it may ever have to have in sight. That says how large its letters are and how wide it is, and so neither changes
    /// with what is on it. `now`: likewise, how many it has to have in sight now, which may be more than a half, and how many it has in all.
    pub fn of_words(
        (width, height): (u32, u32),
        density: f64,
        least: u32,
        most: impl Fn(u32, u32) -> u32,
        now: impl Fn(u32, u32) -> [u32; 2],
    ) -> Option<Self> {
        let lies = width > height;
        let wanted = whole(density + 0.5).max(1);
        let mut place = None;
        for scale in (wanted.div_ceil(2)..=wanted).rev() {
            let (mut it, down) = (Self::laid((width, height), density, lies, scale), CELL[1] * scale);
            let room = |it: &Self| if lies { it.down() } else { (height / down).min(MOST[1]).saturating_sub(it.free[2]) };
            let is_enough = |it: &Self| it.across() >= least && most(it.across(), it.button) <= room(it);
            let widest = if lies { (width / (CELL[0] * scale)).min(MOST[0]) } else { 0 };
            while !is_enough(&it) && it.columns < widest {
                it.columns += 1;
            }
            let was_enough = is_enough(&it);
            if !lies {
                let [in_sight, all] = now(it.across(), it.button);
                it.rows = all.min(it.down()).max(in_sight).min(room(&it)) + it.free[2];
                it.at[1] = height - it.rows * down;
            }
            if it.has_room() {
                place = Some(it);
            }
            if was_enough {
                break;
            }
        }
        place
    }

    fn half((width, height): (u32, u32), density: f64, lies: bool) -> Option<Self> {
        let most = Self::share((width, height), lies);
        let wanted = whole(density + 0.5).max(1);
        let fits = (most.0 / (CELL[0] * MADE_FOR[0])).min(most.1 / (CELL[1] * MADE_FOR[1]));
        let place = Self::laid((width, height), density, lies, fits.clamp(wanted.div_ceil(2), wanted));
        place.has_room().then_some(place)
    }

    /// Whether what is on buttons fits, and some of them do.
    fn has_room(&self) -> bool {
        self.across() >= LEAST_ACROSS && self.rows >= 3 * self.button
    }

    /// How much of the picture is a half.
    fn share((width, height): (u32, u32), lies: bool) -> (u32, u32) {
        if lies { (width / 2, height) } else { (width, height / 2) }
    }

    /// Over one half of the picture, with letters of this size.
    fn laid((width, height): (u32, u32), density: f64, lies: bool, scale: u32) -> Self {
        let most = Self::share((width, height), lies);
        let (across, down) = (CELL[0] * scale, CELL[1] * scale);
        // The side along the edge of the picture is covered to the last pixel, though a character may not fit any more.
        let (columns, rows) = if lies { (most.0 / across, height.div_ceil(down)) } else { (width.div_ceil(across), most.1 / down) };
        let button = Self::button(density, scale);
        // What stays free, and so much of that is no part of the half: the rest only keeps text off the corners of the display, which are
        // at the left end of every row if it lies, and else below the last one.
        let cells = |points: f64, cell: u32| whole(Float::ceil(points * density / f64::from(cell)));
        let corner = if lies { cells(OFF_THE_CORNER, across) } else { cells(0.75 * OFF_THE_CORNER, down).min(rows / 8) };
        let bar = cells(BAR, if lies { across } else { down }).max(corner);
        let (columns, rows) = if lies { (columns + bar - corner, rows) } else { (columns, (rows + bar - corner).min(height / down)) };
        let (columns, rows) = (columns.min(MOST[0]), rows.min(MOST[1]));
        let free = if lies {
            let is_large = f64::from(height) >= LARGE * density;
            let below = if is_large { whole(Float::ceil(BAR * density)) } else { 0 };
            [bar, 0, (rows * down + below).saturating_sub(height).div_ceil(down)]
        } else {
            [0, (columns * across).saturating_sub(width).div_ceil(across), bar]
        };
        let at = if lies { [0, 0] } else { [0, height - rows * down] };
        Self { at, columns, rows, scale, free, button }
    }

    /// Of the button that opens it, with letters like those that are then on it.
    pub fn closed(size: (u32, u32), density: f64) -> Option<Self> {
        Self::off_the_corner(size, density, Self::open(size, density)?.scale)
    }

    /// Of a button that is as small as a finger allows, with letters that have room on it.
    pub fn small(size: (u32, u32), density: f64) -> Option<Self> {
        Self::off_the_corner(size, density, whole(FINGER * density / f64::from(SMALL[0] * CELL[0]) + 0.5).max(1))
    }

    fn off_the_corner((width, height): (u32, u32), density: f64, scale: u32) -> Option<Self> {
        let [corner, bar] = [OFF_THE_CORNER, BAR].map(|points| whole(Float::ceil(points * density)));
        let left = if width > height { bar } else { corner };
        let wide = whole(Float::ceil(FINGER * density / f64::from(CELL[0] * scale))).max(SMALL[0]);
        let button = Self::button(density, scale).max(SMALL[1]);
        let place = Self { at: [left, corner], columns: wide, rows: button, scale, free: [0; 3], button };
        let fits = left + wide * CELL[0] * scale <= width && corner + button * CELL[1] * scale <= height;
        fits.then_some(place)
    }

    fn button(density: f64, scale: u32) -> u32 {
        whole(Float::ceil(FINGER * density / f64::from(CELL[1] * scale))).max(3)
    }

    /// The character at this place of the picture, in pixels. (It may be beside the last one on purpose: the panel is there.)
    pub fn cell(&self, (x, y): (f64, f64)) -> Option<(u32, u32)> {
        let along = |at: f64, from: u32, cell: u32, count: u32| {
            let nth = (at - f64::from(from)) / f64::from(cell * self.scale);
            (nth >= 0.0 && nth < f64::from(count)).then_some(nth as u32)
        };
        Some((along(x, self.at[0], CELL[0], self.columns)?, along(y, self.at[1], CELL[1], self.rows)?))
    }

    /// How many columns there are to write in.
    pub fn across(&self) -> u32 {
        self.columns.saturating_sub(self.free[0] + self.free[1])
    }

    /// And rows.
    pub fn down(&self) -> u32 {
        self.rows.saturating_sub(self.free[2])
    }
}

/// A line of text that is made of numbers and words without asking for memory. What does not fit is cut off.
pub struct Line {
    text: [u8; 200],
    length: usize,
}

impl Line {
    pub const EMPTY: Self = Self { text: [0; 200], length: 0 };

    pub fn of(what: fmt::Arguments<'_>) -> Self {
        let mut line = Self::EMPTY;
        // (It never fails: see below.)
        let _ = fmt::Write::write_fmt(&mut line, what);
        line
    }

    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.text[..self.length]).unwrap_or_default()
    }
}

impl fmt::Write for Line {
    fn write_str(&mut self, more: &str) -> fmt::Result {
        for c in more.chars() {
            let end = self.length + c.len_utf8();
            if end > self.text.len() {
                break;
            }
            c.encode_utf8(&mut self.text[self.length..end]);
            self.length = end;
        }
        Ok(())
    }
}

/// The character for one of a text: those that are no ASCII and the letters have not are a question mark.
pub fn letter(c: char) -> u32 {
    match c {
        ' '..='~' => c as u32,
        '°' => glyph::DEGREE,
        '×' => glyph::TIMES,
        '●' => glyph::ON,
        '○' => glyph::OFF,
        '–' => glyph::ABSENT,
        _ => b'?'.into(),
    }
}

/// What stands on the page itself. It hides all of the picture: names of the map are as white as what is written here, and a twentieth of
/// them was still enough to be in the way of whoever reads it. (That is what it let through until 2026-12-25.)
pub const fn plain(ink: Color) -> Look {
    Look { ink, ground: Color::Ground, hides: 255 }
}

/// What is written on a button.
pub const fn on(ground: Color) -> Look {
    Look { ink: Color::Ink, ground, hides: 255 }
}

/// A button: which characters it has, from the first row and column to those behind the last, and what it does.
#[derive(Clone, Copy, Debug)]
pub struct Button<What> {
    pub rows: [u32; 2],
    pub columns: [u32; 2],
    pub does: What,
}

/// More than any page has.
pub const MOST_BUTTONS: usize = 40;

/// The buttons that are to be seen.
pub struct Buttons<What> {
    pub all: [Option<Button<What>>; MOST_BUTTONS],
    pub count: usize,
}

impl<What: Copy + PartialEq> Buttons<What> {
    pub const NONE: Self = Self { all: [None; MOST_BUTTONS], count: 0 };

    fn add(&mut self, button: Button<What>) {
        if let Some(room) = self.all.get_mut(self.count) {
            *room = Some(button);
            self.count += 1;
        }
    }

    /// What the button at this character does, if there is one.
    pub fn at(&self, (column, row): (u32, u32)) -> Option<What> {
        let is_there = |b: &&Button<What>| (b.rows[0]..b.rows[1]).contains(&row) && (b.columns[0]..b.columns[1]).contains(&column);
        self.all[..self.count].iter().flatten().find(is_there).map(|button| button.does)
    }
}

/// A panel while it is written.
pub struct Paper<'a, What> {
    cells: &'a mut [u32; MAX_CELLS],
    buttons: &'a mut Buttons<What>,
    place: Place,
    /// What a finger is on.
    pressed: Option<What>,
    /// The rows that are written to now, from the first to the one behind the last, and by how many rows that is moved up
    /// what is written there. Rows are counted from the first of these.
    rows: [u32; 2],
    up: u32,
    /// The last row that somebody wanted to write to, and one more.
    pub wanted: u32,
}

impl<'a, What: Copy + PartialEq> Paper<'a, What> {
    /// An empty one.
    pub fn new(cells: &'a mut [u32; MAX_CELLS], buttons: &'a mut Buttons<What>, place: Place, pressed: Option<What>) -> Self {
        cells.fill(plain(Color::Ink).of(b' '.into()));
        buttons.count = 0;
        let rows = [0, place.down()];
        Self { cells, buttons, place, pressed, rows, up: 0, wanted: 0 }
    }

    /// From now on only the rows from here on are written to, moved up by so many.
    pub fn below(&mut self, row: u32, up: u32) {
        self.between([row, self.place.down()], up);
    }

    /// The same of those from the first to the one behind the last.
    pub fn between(&mut self, rows: [u32; 2], up: u32) {
        (self.rows, self.up, self.wanted) = (rows, up, 0);
    }

    /// How many rows can be seen of those.
    pub fn seen(&self) -> u32 {
        self.rows[1].saturating_sub(self.rows[0])
    }

    /// The rows that there are.
    pub fn down(&self) -> u32 {
        self.place.down()
    }

    /// The columns that buttons have.
    pub fn across(&self) -> u32 {
        self.place.across()
    }

    /// And those that text has.
    pub fn text_across(&self) -> u32 {
        self.across().saturating_sub(2 * LEFT)
    }

    /// Rows of a button.
    pub fn button_rows(&self) -> u32 {
        self.place.button
    }

    fn row(&self, row: u32) -> Option<u32> {
        let at = row.checked_sub(self.up)? + self.rows[0];
        (at < self.rows[1]).then_some(at)
    }

    /// One character, wherever it is seen.
    pub fn put(&mut self, column: u32, row: u32, word: u32) {
        self.wanted = self.wanted.max(row + 1);
        let Some(row) = self.row(row) else { return };
        if column < self.across() {
            let at = row * self.place.columns + self.place.free[0] + column;
            if let Some(cell) = self.cells.get_mut(at as usize) {
                *cell = word;
            }
        }
    }

    /// Writes a text from this column on, as far as there is room. The column behind it.
    pub fn text(&mut self, column: u32, row: u32, look: Look, text: &str) -> u32 {
        text.chars().fold(column, |at, c| {
            self.put(at, row, look.of(letter(c)));
            at + 1
        })
    }

    /// The same with letters that are twice as large, for which it takes two rows.
    pub fn large(&mut self, column: u32, row: u32, look: Look, text: &str) -> u32 {
        text.chars().fold(column, |at, c| {
            for (row, words) in (row..).zip(look.large(letter(c))) {
                (at..).zip(words).for_each(|(column, word)| self.put(column, row, word));
            }
            at + 2
        })
    }

    /// A button from this column on, so many wide, with what is on it, and what is said of it by its colour.
    pub fn button(&mut self, [column, row]: [u32; 2], wide: u32, text: &str, ground: Color, does: What) {
        let high = self.place.button;
        let ground = if self.pressed == Some(does) { Color::Pressed } else { ground };
        let (edge, inside) = (plain(ground), on(ground));
        for (y, x) in (0..high).flat_map(|y| (0..wide).map(move |x| (y, x))) {
            let part = |at: u32, count: u32| if at == 0 { 0 } else { 1 + usize::from(at == count - 1) };
            let which = glyph::EDGES[part(y, high)][part(x, wide)];
            let look = if which == b' '.into() { inside } else { edge };
            self.put(column + x, row + y, look.of(which));
        }
        // In the middle, or a row above it.
        let long = text.chars().count() as u32;
        let first = text.chars().next().unwrap_or(' ');
        let from = if "●○–".contains(first) { 1 } else { wide.saturating_sub(long).div_ceil(2) };
        self.text(column + from.max(1), row + (high - 1) / 2, inside, text);
        // Only what can be seen of it can be touched.
        let last = (row + high).saturating_sub(self.up) + self.rows[0];
        let rows = [(row + self.rows[0]).saturating_sub(self.up).max(self.rows[0]), last.min(self.rows[1])];
        if rows[0] < rows[1] {
            let from = self.place.free[0] + column;
            self.buttons.add(Button { rows, columns: [from, from + wide], does });
        }
    }

    /// Says at the right end of the first and the last row that there is more above, or below.
    pub fn more(&mut self, above: bool, below: bool) {
        let (last, across) = (self.seen().saturating_sub(1), self.across());
        for (_, row, which) in [(above, 0, glyph::ABOVE), (below, last, glyph::BELOW)].into_iter().filter(|(is, ..)| *is) {
            let up = core::mem::take(&mut self.up);
            self.put(across - 1, row, plain(Color::Title).of(which));
            self.up = up;
        }
    }
}

/// Text begins so many columns from the edge, where buttons begin, and ends as many before the other one.
pub const LEFT: u32 = 1;
/// Rows of a text behind its first one begin so much later.
pub const INDENT: u32 = 2;

/// Cuts a text into rows of so many characters, those behind the first one with some less, and hands them over with their
/// numbers. How many there are: at least one.
pub fn rows_of(text: &str, across: u32, each: impl FnMut(u32, &str)) -> u32 {
    rows_in(text, [across, across.saturating_sub(INDENT)], each)
}

/// The same with room for so many characters in the first row, and in all others.
pub fn rows_in(text: &str, across: [u32; 2], mut each: impl FnMut(u32, &str)) -> u32 {
    let (mut rest, mut nth) = (text.trim_end(), 0);
    loop {
        let room = across[usize::from(nth > 0)].max(1) as usize;
        let Some((end, _)) = rest.char_indices().nth(room) else {
            each(nth, rest);
            return nth + 1;
        };
        // The last space that leaves at least half a row. What comes behind it begins the next one.
        let fits = &rest[..end];
        let after = rest[end..].starts_with(' ').then_some(end);
        let cut = after.or_else(|| fits.rfind(' ').filter(|at| fits[..*at].chars().count() >= room / 2)).unwrap_or(end);
        each(nth, &rest[..cut]);
        rest = rest[cut..].trim_start();
        nth += 1;
    }
}
