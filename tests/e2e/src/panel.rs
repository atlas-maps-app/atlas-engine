//! What a picture with a panel has to look like (`atlas_frame::panel`), dot by dot, and what can be read in one. It judges
//! `shaders/panel.*`, and knows of the engine only the letters and the colours, which `tests/debug_panel.rs` holds against
//! drawings and numbers of its own.

use crate::land::World;
use crate::life::{few_names, norway};
use crate::lines::LINES;
use crate::reference::{bt709_to_bt2020, pq_oetf, srgb_eotf};
use crate::{Rng, light_of};
use atlas_engine::panel::{FONT, SRGB};
use atlas_engine::surface::Turn;
use atlas_engine::{Engine, PixelLayout, Scene, Settings, build_frame_turned};
use atlas_frame::panel::{Color, GLYPHS, Look, Panel, glyph};
use atlas_frame::{Features, Frame, OutputMode};

/// Parts of a picture.
pub const GLOBE: Features = Features::ALL.with(Features::SUN).without(Features::DITHER);
pub const LAND: Features = GLOBE.with(Features::LAND);
pub const ALL: Features = GLOBE.with(LINES).with(Features::NAMES);
/// The kinds of passes, by what else is in the picture, and whether it has depth.
pub const PASSES: [(&str, Features, bool); 6] = [
    ("no land", GLOBE, false),
    ("land", LAND, false),
    ("lines and names", ALL, false),
    ("no land, but depth", GLOBE, true),
    ("land and depth", LAND, true),
    ("lines, names and depth", ALL, true),
];

/// Whether this dot of a character, across and down from its upper left one, is ink.
pub fn is_ink(glyph: u32, x: u32, y: u32) -> bool {
    let nth = y * 8 + x;
    FONT[4 * glyph as usize + nth as usize / 32] >> (nth % 32) & 1 == 1
}

/// A colour as an output has it, before it is rounded to its steps.
pub fn color(srgb: u32, output: OutputMode) -> [f64; 3] {
    let said = [16, 8, 0].map(|shift| f64::from(srgb >> shift & 255) / 255.0);
    match output {
        OutputMode::SdrSrgb | OutputMode::SdrSrgb10 => said,
        OutputMode::LinearHdr => said.map(srgb_eotf),
        // White is as bright as paper, 203 candela per square metre, of 10,000.
        OutputMode::Hdr10Pq => bt709_to_bt2020(said.map(srgb_eotf)).map(|light| pq_oetf(light * 0.0203)),
    }
}

/// Which colour a panel has at a pixel of the picture that people see, and how much of the picture that hides. None, if it is beside.
fn has(panel: &Panel, (x, y): (u32, u32)) -> Option<(u32, f64)> {
    let (width, height) = (8 * panel.scale, 16 * panel.scale);
    if x < panel.at[0] || y < panel.at[1] {
        return None;
    }
    let (x, y) = (x - panel.at[0], y - panel.at[1]);
    let (column, row) = (x / width, y / height);
    if column >= panel.columns || row >= panel.rows {
        return None;
    }
    let word = panel.cells[(row * panel.columns + column) as usize];
    let (mut dot, mut line) = (x % width / panel.scale, y % height / panel.scale);
    if word >> 24 & 1 == 1 {
        (dot, line) = (dot / 2 + 4 * (word >> 25 & 1), line / 2 + 8 * (word >> 26 & 1));
    }
    let (which, share) =
        if is_ink(word & 0xff, dot, line) { (word >> 8 & 15, 1.0) } else { (word >> 12 & 15, f64::from(word >> 16 & 255) / 255.0) };
    Some((which, share))
}

/// What a pixel shows then, if it shows `below` without the panel.
pub fn over(panel: &Panel, at: (u32, u32), below: [f64; 3], output: OutputMode) -> [f64; 3] {
    let Some((which, share)) = has(panel, at) else { return below };
    let color = color(SRGB[which as usize], output);
    [0, 1, 2].map(|c| color[c] * share + below[c] * (1.0 - share))
}

/// How far a pixel may be from that, on an output with steps of this size: as many roundings as there are, each of half a step.
/// Where the panel hides all of the picture nothing is added up, and there is one alone.
///
/// In a pass with depth a pixel has four samples, which may show different colours. The panel is laid over each of them, and what
/// that comes to is rounded. (A driver may round what it adds to it before, too, and Mesa does.) People see the mean of the four,
/// which is rounded again; and so was the one without the panel that this is worked out from.
fn near(panel: &Panel, at: (u32, u32), step: f64, has_samples: bool) -> f64 {
    let Some((_, share)) = has(panel, at) else { return 0.0 };
    let roundings = match (share < 1.0, has_samples) {
        (false, _) => 1.0,
        (true, false) => 2.0,
        (true, true) => 3.0 + (1.0 - share),
    };
    // The panel's own colours are stored in steps of 1023.
    0.5 * (roundings * step + share / 1023.0) + 1.0e-6
}

/// The lines of text in a picture of 8 bits, `width` pixels wide, where a panel is: what an eye reads there that knows the
/// letters and nothing of the panel but where it is. Ink is what has one of the colours that text has. The signs of switches are
/// there as well. What is none of these is `\u{fffd}`, and what is not all in the picture is empty. (One that is twice as large is four of those.)
pub fn read(picture: &[[u8; 3]], width: u32, panel: &Panel) -> Vec<String> {
    let inks = [Color::Ink, Color::Dim, Color::Good, Color::Late, Color::Bad, Color::Title].map(|color| {
        let srgb = SRGB[color as usize];
        [16, 8, 0].map(|shift| (srgb >> shift & 255) as u8)
    });
    let shown = |x: u32, y: u32| picture[(y * width + x) as usize];
    let ink = |x: u32, y: u32| inks.iter().any(|ink| (0..3).all(|c| ink[c].abs_diff(shown(x, y)[c]) <= 2));
    let letter = |column: u32, row: u32| {
        let ends = [panel.at[0] + 8 * (column + 1) * panel.scale, panel.at[1] + 16 * (row + 1) * panel.scale];
        if ends[0] > width || ends[1] > picture.len() as u32 / width {
            return ' ';
        }
        let dot = |x: u32, y: u32| {
            let [x, y] = [panel.at[0] + (8 * column + x) * panel.scale, panel.at[1] + (16 * row + y) * panel.scale];
            // Both ends of it: it is as large as it should be.
            ink(x, y) && ink(x + panel.scale - 1, y + panel.scale - 1)
        };
        let is_like = |glyph: &u32| (0..16).all(|y| (0..8).all(|x| dot(x, y) == is_ink(*glyph, x, y)));
        let signs = [(glyph::ON, '●'), (glyph::OFF, '○'), (glyph::ABSENT, '–'), (glyph::DEGREE, '°'), (glyph::TIMES, '×')];
        let sign = || signs.into_iter().find(|(glyph, _)| is_like(glyph)).map_or('\u{fffd}', |(_, sign)| sign);
        (32..127).find(is_like).map_or_else(sign, |glyph| glyph as u8 as char)
    };
    (0..panel.rows).map(|row| (0..panel.columns).map(|column| letter(column, row)).collect()).collect()
}

/// Norway for a display that is turned like this.
pub fn frame_of(size: (u32, u32), turn: Turn, (features, deep): (Features, bool), output: OutputMode) -> Frame {
    let mut frame = Frame::new();
    let land = features.contains(Features::LAND).then(|| &World::with_lines().land);
    let scene = Scene { land, names: Some(&few_names().chosen), ..Scene::default() };
    build_frame_turned(&mut frame, &norway(0, size), turn, &scene, &Settings { features, tier: 1, output }).expect("a frame");
    frame.deep |= deep;
    frame
}

/// Gives an engine all that these frames are drawn with.
pub fn give(eng: &mut Engine) {
    eng.set_land(Some(&World::with_lines().corners)).unwrap();
    eng.set_names(Some(&few_names().words)).unwrap();
    eng.set_depth(true).unwrap();
}

/// Characters of all kinds in all colours, some of them large, and some not there: 24 across and 11 down.
pub fn mixed(rng: &mut Rng, at: [u32; 2], scale: u32) -> Panel {
    let mut panel = Panel { at, columns: 24, rows: 11, scale, ..Panel::NONE };
    let colors = [Color::None, Color::Ground, Color::Button, Color::ButtonOn, Color::Pressed, Color::Danger, Color::Ink, Color::Dim];
    let others = [Color::Good, Color::Late, Color::Bad, Color::Line, Color::Title];
    let any = |rng: &mut Rng| *colors.iter().chain(&others).nth(rng.next_u64() as usize % 13).unwrap();
    for (n, cell) in panel.cells[..264].iter_mut().enumerate() {
        let look = Look { ink: any(rng), ground: any(rng), hides: rng.next_u64() as u8 };
        // All that there are, and then the quarters of large ones.
        *cell = match n {
            0..GLYPHS => look.of(n as u32),
            128..192 => 0,
            _ => look.large(33 + (n as u32 - 192) / 4).concat()[n % 4],
        };
    }
    panel
}

/// The pixels of a picture as numbers, those of an output with steps from 0 to 1, and how large a step is.
pub fn numbers(eng: &Engine) -> (Vec<[f64; 3]>, f64) {
    let bytes = eng.pixels();
    let (order, steps) = match eng.pixel_layout() {
        PixelLayout::Rgba8 => ([0, 1, 2], 255.0),
        PixelLayout::Bgra8 => ([2, 1, 0], 255.0),
        PixelLayout::Rgb10A2 => ([0, 1, 2], 1023.0),
        PixelLayout::Bgr10A2 => ([2, 1, 0], 1023.0),
        PixelLayout::RgbaF16 => {
            let light = |p: &[u8]| [0, 2, 4].map(|k| f64::from(light_of([p[k], p[k + 1]])));
            return (bytes.chunks_exact(8).map(light).collect(), 0.001);
        }
    };
    let step = |p: &[u8], c: usize| {
        let word = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
        f64::from(if steps == 255.0 { word >> (8 * c) & 255 } else { word >> (10 * c) & 1023 })
    };
    (bytes.chunks_exact(4).map(|p| order.map(|c| step(p, c) / steps)).collect(), 1.0 / steps)
}

/// Where in a turned image the pixel of a picture is that is this large.
pub fn turned((x, y): (u32, u32), (w, h): (u32, u32), turn: Turn) -> (u32, u32) {
    match turn {
        Turn::None => (x, y),
        Turn::Quarter => (h - 1 - y, x),
        Turn::Half => (w - 1 - x, h - 1 - y),
        Turn::ThreeQuarters => (y, w - 1 - x),
    }
}

/// Holds each pixel of an image against what has to be there over the same one without a panel. How many the panel changes.
pub fn judge(what: &str, eng: &Engine, below: &[[f64; 3]], Frame { panel, deep, .. }: &Frame) -> usize {
    let (size, (found, step)) = (eng.size(), numbers(eng));
    let across = if eng.turn() as u32 % 2 == 0 { size.0 } else { size.1 };
    let mut changed = 0;
    for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
        let at = turned((x, y), size, eng.turn());
        let nth = (at.1 * across + at.0) as usize;
        let right = over(panel, (x, y), below[nth], eng.output());
        let near = near(panel, (x, y), step, *deep);
        let is_near = (0..3).all(|c| (found[nth][c] - right[c]).abs() <= near);
        assert!(is_near, "{what}, {:?}: ({x}, {y}) shows {:?} instead of {right:?}, give or take {near}", eng.turn(), found[nth]);
        if right == below[nth] {
            assert_eq!(found[nth], below[nth], "{what}, {:?}: ({x}, {y}) is another one without a character there", eng.turn());
        }
        changed += usize::from(found[nth] != below[nth]);
    }
    changed
}
