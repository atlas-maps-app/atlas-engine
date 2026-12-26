//! `icon`: the icon of Atlas. It is drawn once, in `icon/drawing.rs`, as a few shapes and not as pixels. Here it becomes pictures.
//!
//! ```text
//! cargo run -p xtask -- icon --out FOLDER [--size N]
//!   icon.png         the program for everybody
//!   icon-debug.png   the debug package, where the bar of the A is orange
//! ```

pub mod android;
mod drawing;
mod fill;
pub mod mac;
mod png;

pub use drawing::{DEBUG, FOR_EVERYBODY, drawing};
use drawing::{LOOKS, Look};
use fill::Picture;
use std::fs;
use std::path::PathBuf;

/// Something that is painted in one colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// Its outline, or where its line goes, as SVG and Android write it (`fill.rs` says what of that).
    path: String,
    /// As Android writes it: `0xaarrggbb`, in sRGB. The first two digits say how much it hides of what is under it, and `ff` is all of it.
    colour: u32,
    /// Nothing for an area.
    line: Option<Line>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    width: f64,
    /// Whether half a circle is at both of its ends.
    is_round: bool,
}

impl Shape {
    fn area(path: &str, colour: u32) -> Self {
        Self { path: path.into(), colour, line: None }
    }

    fn line(path: &str, colour: u32, width: f64, is_round: bool) -> Self {
        Self { line: Some(Line { width, is_round }), ..Self::area(path, colour) }
    }
}

/// The layers that Android wants, each from the bottom to the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    background: Vec<Shape>,
    foreground: Vec<Shape>,
    /// What stands for all of it where every icon has the colour of the wallpaper.
    one_colour: Vec<Shape>,
}

impl Drawing {
    /// The three of them, in the order of `android::LAYERS`.
    pub fn layers(&self) -> [&[Shape]; 3] {
        [&self.background, &self.foreground, &self.one_colour]
    }
}

/// What one sees of it, at the most: with round corners, from 18 to 90.
const TILE: &str = "M34,18L74,18A16,16 0 0 1 90,34L90,74A16,16 0 0 1 74,90L34,90A16,16 0 0 1 18,74L18,34A16,16 0 0 1 34,18Z";

/// The icon with round corners, from edge to edge, in so many pixels each way.
fn tile(look: Look, size: usize) -> Result<Picture, String> {
    let Drawing { background, foreground, .. } = drawing(look);
    shown(&[background, foreground].concat(), size)
}

/// What is seen of these shapes in the same way.
pub fn shown(shapes: &[Shape], size: usize) -> Result<Picture, String> {
    fill::draw(shapes, Some(&Shape::area(TILE, 0)), 18.0, 72.0, size)
}

/// `icon --out FOLDER [--size N]`
pub fn command(options: &[&str]) -> Result<(), String> {
    let (mut out, mut size) = (None, 256);
    for pair in options.chunks(2) {
        match *pair {
            ["--out", folder] => out = Some(PathBuf::from(folder)),
            ["--size", number] => {
                let number = number.parse().ok().filter(|size| (1..=2048).contains(size));
                size = number.ok_or("icon: --size takes a number of pixels, 2048 at most")?;
            }
            [name, ..] => return Err(format!("icon: {name} is no option, or needs a value")),
            [] => {}
        }
    }
    let out = out.ok_or("usage: cargo run -p xtask -- icon --out FOLDER [--size N]")?;
    fs::create_dir_all(&out).map_err(|e| format!("icon: {}: {e}", out.display()))?;
    for look in LOOKS {
        let file = out.join(format!("{}.png", look.name));
        fs::write(&file, png::png(&tile(look, size)?)).map_err(|e| format!("icon: {}: {e}", file.display()))?;
        println!("icon: {}", file.display());
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::areas::tests::Folder;
    use e2e::Rng;
    use fill::{draw, light};

    /// Which of the shapes these are.
    const LAND: usize = 2;
    const NIGHT: usize = 3;
    const LEGS: usize = 4;
    const BAR: usize = 5;

    /// All of the 108, so many pixels each way.
    fn whole(shapes: &[Shape], size: usize) -> Picture {
        draw(shapes, None, 0.0, 108.0, size).unwrap()
    }

    /// Red, green, blue, and how much there is, at a place of the 108.
    fn at(picture: &Picture, [x, y]: [f64; 2]) -> [u8; 4] {
        let pixel = |v: f64| (v / 108.0 * picture.size as f64) as usize;
        let i = 4 * (pixel(y) * picture.size + pixel(x));
        picture.rgba[i..i + 4].try_into().unwrap()
    }

    /// A PNG file as ours are, by the reader that the engine reads the stars' and the letters' files with, and by the rules of the
    /// format.
    pub fn read(png: &[u8]) -> Picture {
        let (kinds, picture) = parts(png);
        assert_eq!(kinds, [b"IHDR", b"sRGB", b"IDAT", b"IEND"]);
        // The sum of an empty end is the same in every PNG file there is.
        assert!(png.ends_with(b"IEND\xae\x42\x60\x82"));
        picture
    }

    /// And one that somebody else has written: with more in it, and with every way there is to write a row.
    pub fn read_any(png: &[u8]) -> Picture {
        parts(png).1
    }

    fn parts(png: &[u8]) -> (Vec<&[u8]>, Picture) {
        let (mut rest, mut parts) = (png.strip_prefix(b"\x89PNG\r\n\x1a\n").unwrap(), Vec::new());
        while !rest.is_empty() {
            let long = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            parts.push((&rest[4..8], &rest[8..8 + long]));
            rest = &rest[12 + long..];
        }
        let size = u32::from_be_bytes(parts[0].1[..4].try_into().unwrap()) as usize;
        assert_eq!(parts[0].1[4..], [&(size as u32).to_be_bytes()[..], &[8, 6, 0, 0, 0]].concat());
        let long = 4 * size;
        let mut rows = vec![0; size * (long + 1) + 1];
        let packed: Vec<u8> = parts.iter().filter(|part| part.0 == b"IDAT").flat_map(|part| part.1).copied().collect();
        assert_eq!(atlas_gate::zlib(&packed, &mut rows), Ok(size * (long + 1)));
        let mut rgba = vec![0u8; long];
        for row in rows.chunks_exact(long + 1) {
            for (i, new) in row[1..].iter().enumerate() {
                let [left, up, corner] = [4, long, long + 4].map(|back| {
                    let is_there = back == long || i >= 4;
                    if is_there { i32::from(rgba[rgba.len() - back]) } else { 0 }
                });
                let nearest = |to: i32| [left, up, corner].into_iter().min_by_key(|of| (of - to).abs()).unwrap_or(0);
                let before = match row[0] {
                    0 => 0,
                    1 => left,
                    2 => up,
                    3 => (left + up) / 2,
                    4 => nearest(left + up - corner),
                    other => panic!("a row of the kind {other}"),
                };
                rgba.push(new.wrapping_add(before as u8));
            }
        }
        (parts.iter().map(|part| part.0).collect(), Picture { size, rgba: rgba.split_off(long) })
    }

    /// The legs and the bar are where the meridians and the parallel are, by turning places on a ball: as wide as they should be, and
    /// neither shorter nor longer, with half a circle at the feet and none at the bar.
    #[test]
    fn the_a_is_made_of_circles_on_a_globe() {
        let tilt = 24f64.to_radians();
        let seen = |lat: f64, lon: f64| {
            let (lat, lon) = (lat.to_radians(), lon.to_radians());
            [54.0 + 28.0 * lat.cos() * lon.sin(), 54.0 - 28.0 * (lat.sin() * tilt.cos() - lat.cos() * lon.cos() * tilt.sin())]
        };
        let leg = |side: f64| move |along: f64| seen(90.0 - 112.0 * along, side * 34.0);
        // Which shape, the way that it should go, from where on nothing else is in its way, and whether its end is round.
        type Way<'a> = (usize, &'a dyn Fn(f64) -> [f64; 2], f64, bool);
        let ways: [Way; 3] =
            [(LEGS, &leg(-1.0), 0.2, true), (LEGS, &leg(1.0), 0.2, true), (BAR, &|along| seen(14.0, 64.0 * along - 32.0), 0.0, false)];
        for (which, way, from, is_round) in ways {
            let shape = drawing(FOR_EVERYBODY).foreground.swap_remove(which);
            let half = shape.line.unwrap().width / 2.0;
            let picture = whole(&[shape], 1080);
            let is_there = |[x, y]: [f64; 2], [dx, dy]: [f64; 2], far: f64| at(&picture, [x + far * dx, y + far * dy])[3] == 255;
            let ahead = |along: f64| {
                let ([ax, ay], [bx, by]) = (way(along - 1e-4), way(along + 1e-4));
                let long = (bx - ax).hypot(by - ay);
                [(bx - ax) / long, (by - ay) / long]
            };
            for i in 0..=200 {
                // (Where the legs meet each is in the other's way.)
                let along = from + (1.0 - from) * f64::from(i) / 200.0;
                let [dx, dy] = ahead(along);
                for beside in [[-dy, dx], [dy, -dx]] {
                    let ends = (1..200).contains(&i) || is_round;
                    let edge = [half - 0.2, half + 0.2].map(|far| is_there(way(along), beside, far));
                    assert!(!ends || edge == [true, false], "shape {which} at {along}: {edge:?}");
                }
            }
            let end = if is_round { half } else { 0.0 };
            assert_eq!([end - 0.2, end + 0.2].map(|far| is_there(way(1.0), ahead(1.0), far)), [true, false], "the end of shape {which}");
        }
    }

    /// The land on it is that of the Earth, by Natural Earth's own polygons in latitude and longitude, seen from above 30
    /// degrees north and 14 east. It is drawn with few corners, so near a coast it need not be right.
    #[test]
    fn the_land_on_it_is_that_of_the_earth() {
        let map = e2e::land::Map::coarse();
        let land = whole(&[drawing(FOR_EVERYBODY).foreground.swap_remove(LAND)], 1080);
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let (mut asked, mut right, mut wet) = (0, 0, 0);
        for (x, y) in (0..400).flat_map(|y| (0..400).map(move |x| (x, y))) {
            let [right_of, up] = [f64::from(x) - 199.5, 199.5 - f64::from(y)].map(|steps| steps / 200.0);
            let far = right_of.hypot(up);
            // (Seen as flat as at the edge, what is left out there is wide.)
            if far > 0.97 {
                continue;
            }
            let towards = (1.0 - far * far).sqrt();
            let lat = (up * cos + towards * sin).asin().to_degrees();
            let lon = 14.0 + right_of.atan2(towards * cos - up * sin).to_degrees();
            let lon = (lon + 180.0).rem_euclid(360.0) - 180.0;
            let is_land = map.holds([lat, lon]);
            let is_drawn = at(&land, [54.0 + 28.2 * right_of, 54.0 - 28.2 * up])[3] > 127;
            (asked, right, wet) = (asked + 1, right + u32::from(is_land == is_drawn), wet + u32::from(!is_land));
        }
        println!("{right} of {asked} places are right, {wet} are sea");
        assert!(asked > 110_000 && f64::from(right) > 0.95 * f64::from(asked), "{right} of {asked} places are right");
        assert!((0.3..0.7).contains(&(f64::from(wet) / f64::from(asked))), "{wet} of {asked} are sea");
    }

    /// Whatever shape a phone lays over it: the background is everywhere, and all else is in the circle of 66 that Android promises to
    /// show.
    #[test]
    fn no_phone_cuts_anything_off() {
        for look in LOOKS {
            let Drawing { background, foreground, one_colour } = drawing(look);
            assert!(whole(&background, 270).rgba.chunks_exact(4).all(|pixel| pixel[3] == 255), "a hole in the background");
            for shapes in [foreground, one_colour] {
                let picture = whole(&shapes, 540);
                let far = |i: usize| ((i % 540) as f64 - 269.5).hypot((i / 540) as f64 - 269.5) / 5.0;
                let there = picture.rgba.chunks_exact(4).enumerate().filter(|(_, pixel)| pixel[3] > 0);
                let farthest = there.map(|(i, _)| far(i)).fold(0.0, f64::max);
                assert!((29.0..33.0).contains(&farthest), "something is {farthest} from the middle");
            }
        }
    }

    /// The only shadow is the night: it is on the right side of the globe, and nowhere beside it.
    #[test]
    fn light_and_shadow_stay_on_the_globe() {
        let shapes = drawing(FOR_EVERYBODY).foreground;
        let night = whole(&shapes[NIGHT..=NIGHT], 540);
        let far = |i: usize| ((i % 540) as f64 - 269.5).hypot((i / 540) as f64 - 269.5) / 5.0;
        let farthest = (0..540 * 540).filter(|i| night.rgba[4 * i + 3] > 0).map(far).fold(0.0, f64::max);
        assert!((28.0..28.4).contains(&farthest), "it is night {farthest} from the middle");
        let day = whole(&shapes[..LAND], 540);
        let both = whole(&[&shapes[..LAND], &shapes[NIGHT..=NIGHT]].concat(), 540);
        let darker = |x: f64| brightness(at(&both, [x, 54.0])) / brightness(at(&day, [x, 54.0]));
        assert_eq!([27.0, 40.0, 54.0, 66.0].map(darker), [1.0; 4]);
        assert!([69.0, 75.0, 81.0].map(darker).iter().all(|part| *part < 0.6), "{:?}", [69.0, 75.0, 81.0].map(darker));
    }

    /// The bar is green in the icon for everybody, and orange in that of the debug package. Nothing else in the picture is
    /// another one. No two icons have the same bar.
    #[test]
    fn the_bar_says_which_program_it_is() {
        let [all, debug] = [FOR_EVERYBODY, DEBUG].map(|look| tile(look, 720).unwrap());
        // A picture of 72, at 10 pixels each: near both ends of the bar, and in its middle.
        for x in [240, 360, 480] {
            for (picture, colour) in [(&all, 0x4df2_a4ff_u32), (&debug, 0xffb0_2eff)] {
                assert_eq!(picture.rgba[4 * (408 * 720 + x)..][..4], colour.to_be_bytes(), "at {x}");
            }
        }
        let only_the_bar = draw(&drawing(DEBUG).foreground[BAR..], None, 18.0, 72.0, 720).unwrap();
        for (i, (one, other)) in all.rgba.chunks_exact(4).zip(debug.rgba.chunks_exact(4)).enumerate() {
            assert!(one == other || only_the_bar.rgba[4 * i + 3] > 0, "pixel {} of row {} is another one", i % 720, i / 720);
        }
        for (i, look) in LOOKS.iter().enumerate() {
            let same = |other: &&Look| drawing(**other) == drawing(*look);
            assert_eq!(LOOKS.iter().filter(same).count(), 1, "icon {i} looks like another one");
        }
    }

    /// How much lighter a pixel is to the eye than another one, as the rules for web pages have it (WCAG 2.2, 1.4.11):
    /// what has to be made out in a picture should have 3 at least.
    fn contrast(a: [u8; 4], b: [u8; 4]) -> f64 {
        (brightness(a) + 0.05) / (brightness(b) + 0.05)
    }

    fn brightness(pixel: [u8; 4]) -> f64 {
        [0.2126, 0.7152, 0.0722].iter().zip(pixel).map(|(part, n)| part * light(f64::from(n) / 255.0)).sum()
    }

    /// At 24 and at 48 pixels there is an A. In every row from where its legs part each of them has a pixel that is all of it, between
    /// them is one that is nothing of it, and the leg is much lighter than what is beside it. The bar closes the hole above it, and in
    /// every column between the legs it is lighter than what is above and below it.
    #[test]
    fn the_a_can_be_read_at_24_pixels() {
        for (look, size) in LOOKS.into_iter().flat_map(|look| [(look, 24), (look, 48)]) {
            let shapes = drawing(look);
            let shown = tile(look, size).unwrap();
            let pixel = |picture: &Picture, x: usize, y: usize| <[u8; 4]>::try_from(&picture.rgba[4 * (y * size + x)..][..4]).unwrap();
            // How much of each pixel belongs to these.
            let only = |which: usize| draw(&shapes.foreground[which..=which], None, 18.0, 72.0, size).unwrap();
            let [legs, bar] = [LEGS, BAR].map(only);
            let nothing = |x: usize, y: usize| pixel(&legs, x, y)[3] == 0 && pixel(&bar, x, y)[3] < 26;
            let (scale, half) = (size / 24, size / 2);
            let mut worst = f64::MAX;
            // The hole is open from 36 on, the bar is at 54 to 62, and the legs end at 72.
            for y in (6 * scale + scale / 2..12 * scale).chain(15 * scale..18 * scale) {
                assert!(nothing(half, y) && nothing(half - 1, y), "{size} pixels, row {y}: no hole");
                for side in [0..half, half..size] {
                    let (whole, x) = side.map(|x| (pixel(&legs, x, y)[3], x)).max().unwrap();
                    // (Where a leg is steep no pixel of 24 need be all of it. Three quarters of one have to be.)
                    assert!(whole > 191, "{size} pixels, row {y}: a leg has {whole} of 255 of a pixel");
                    let beside = [(0..x).rev().find(|&x| nothing(x, y)), (x..size).find(|&x| nothing(x, y))];
                    worst =
                        beside.iter().map(|other| contrast(pixel(&shown, x, y), pixel(&shown, other.unwrap(), y))).fold(worst, f64::min);
                }
            }
            // The bar, against what is in the hole and under it.
            let (mut least, mut columns) = (f64::MAX, 0);
            for x in 0..size {
                let whole: Vec<usize> = (0..size).filter(|&y| pixel(&bar, x, y)[3] > 191).collect();
                let [Some(first), Some(last)] = [whole.first(), whole.last()] else { continue };
                let above = (0..*first).rev().find(|&y| pixel(&bar, x, y)[3] < 26).unwrap();
                let below = (*last..size).find(|&y| pixel(&bar, x, y)[3] < 26).unwrap();
                if (above..=below).all(|y| pixel(&legs, x, y)[3] == 0) {
                    // (It is less than two pixels of 24 high. One of them is all of it.)
                    assert!(whole.len() >= scale, "{size} pixels: rows {whole:?} of the bar at {x}");
                    columns += 1;
                    for (y, other) in whole.iter().flat_map(|&y| [(y, above), (y, below)]) {
                        least = least.min(contrast(pixel(&shown, x, y), pixel(&shown, x, other)));
                    }
                }
            }
            println!("{}, {size} pixels: legs {worst:.2}, bar {least:.2} in {columns} columns", look.name);
            assert!(worst > 3.0, "{size} pixels: a leg is only {worst} times as light as what is beside it");
            assert!(columns >= 6 * scale && least > 1.7, "{size} pixels: the bar is only {least} times as light as what is around it");
        }
    }

    /// What is half white and half black sends half the light of white, which is written as 188 and not as 128. What can be
    /// seen through mixes what is written, as on a phone. And areas are as large as they are.
    #[test]
    fn pixels_are_counted_and_mixed_as_light() {
        let flat = Shape::area;
        let black = 0xff00_0000;
        let all = "M0,0L4,0L4,4L0,4Z";
        let picture = draw(&[flat(all, black), flat("M0,0L1.5,0L1.5,4L0,4Z", 0xffff_ffff)], None, 0.0, 4.0, 4).unwrap();
        assert_eq!([0.5, 1.5, 2.5].map(|x| picture.rgba[4 * x as usize]), [255, 188, 0]);
        let over = draw(&[flat("M0,0L2,0L2,4L0,4Z", 0xffff_ffff), flat(all, 0x66ff_8000)], None, 0.0, 4.0, 4).unwrap();
        assert_eq!([&over.rgba[..4], &over.rgba[12..16]], [&[255, 204, 153, 255], &[255, 128, 0, 102]]);

        let painted = |shape: Shape| whole(&[shape], 540).rgba.chunks_exact(4).map(|pixel| f64::from(pixel[3]) / 255.0 / 25.0).sum::<f64>();
        let line = |path: &str, width: f64, is_round: bool| Shape::line(path, black, width, is_round);
        let pi = std::f64::consts::PI;
        for (what, shape, area) in [
            ("a circle", flat("M54,24A30,30 0 0 1 54,84A30,30 0 1 1 54,24Z", black), 900.0 * pi),
            ("a long bow and its chord", flat("M54,24A30,30 0 1 0 84,54Z", black), 675.0 * pi + 450.0),
            ("a short one", flat("M54,24A30,30 0 0 1 84,54Z", black), 225.0 * pi - 450.0),
            ("a turned ellipse", flat("M36.679,44A20,7 30 0 1 71.321,64A20,7 30 0 1 36.679,44Z", black), 140.0 * pi),
            // It is made as large as it has to be, here by the square root of 0.75 + 100 / 49.
            ("one that is too small", flat("M34,54A20,7 30 0 1 74,54A20,7 30 0 1 34,54Z", black), 140.0 * pi * 2.7908),
            ("a hole that goes around the other way", flat("M10,10L50,10L50,50L10,50ZM20,20L20,40L40,40L40,20Z", black), 1200.0),
            ("two that go around the same way", flat("M10,10L50,10L50,50L10,50ZM20,20L40,20L40,40L20,40Z", black), 1600.0),
            ("a line", line("M20,20L80,20", 6.0, false), 360.0),
            ("a line with round ends", line("M20,20L80,20", 6.0, true), 360.0 + 9.0 * pi),
            // The corner: a square of 3 each way is there twice, and a quarter of a circle is new.
            ("a line with a corner", line("M20,20L80,20L80,80", 6.0, false), 720.0 - 9.0 + 2.25 * pi),
            ("a ring", line("M54,24A30,30 0 0 1 54,84A30,30 0 0 1 54,24Z", 6.0, false), 360.0 * pi),
        ] {
            let found = painted(shape);
            assert!((found - area).abs() < 0.002 * area, "{what}: {found}, and not {area}");
        }
        for (path, why) in
            [("L3,3", "L3,3"), ("M1,2Q3,4 5,6", "Q3,4 5,6"), ("M1", "M1"), ("M1,2m3,4", "m3,4"), ("5M1,2", "5"), ("Mü", "Mü")]
        {
            let said = draw(&[flat(path, black)], None, 0.0, 108.0, 1).unwrap_err();
            assert_eq!(said, format!("icon: \"{why}\" is no part of a path"));
        }
    }

    /// Whatever is written as PNG is there again, in runs of every length and with every byte, and what is of one colour is small.
    #[test]
    fn a_picture_is_the_same_out_of_its_file() {
        let mut rng = Rng(0x1c0_4b17);
        for size in [1, 3, 24, 101] {
            let mut rgba = Vec::new();
            while rgba.len() < 4 * size * size {
                let (pixel, many) = (rng.next_u64().to_le_bytes(), rng.next_u64() % [2, 5, 300][rgba.len() % 3]);
                (0..=many).for_each(|_| rgba.extend(&pixel[..4]));
            }
            rgba.truncate(4 * size * size);
            let picture = Picture { size, rgba };
            assert!(read(&png::png(&picture)) == picture, "{size} pixels");
        }
        let plain = Picture { size: 512, rgba: [1, 2, 3, 255].repeat(512 * 512) };
        assert!(read(&png::png(&plain)) == plain);
        assert!(png::png(&plain).len() < 10_000, "{} bytes", png::png(&plain).len());
    }

    /// The command writes both, twice the same, and what the documents show is one of them.
    #[test]
    fn the_command_writes_the_pictures_that_the_documents_show() {
        let folder = Folder::new();
        let out = folder.0.join("a new folder");
        let write = |more: &[&str]| {
            command(&[&["--out", out.to_str().unwrap()], more].concat()).unwrap();
            ["icon.png", "icon-debug.png"].map(|name| fs::read(out.join(name)).unwrap())
        };
        let [all, debug] = write(&[]);
        assert!(all != debug);
        assert!(write(&["--size", "256"]) == [all.clone(), debug], "the same drawing is another file");
        // (Another machine may work out a sine by another last digit.)
        let shown = read(&fs::read(crate::root().join("docs/images/icon.png")).unwrap());
        let near = |a: &Picture, b: &Picture| a.size == b.size && a.rgba.iter().zip(&b.rgba).all(|(a, b)| a.abs_diff(*b) < 3);
        assert!(near(&shown, &read(&all)), "docs/images/icon.png is another drawing: cargo run -p xtask -- icon --out docs/images");
        // Its corners are round, and one sees through them. Its middle is that of the globe.
        assert_eq!([shown.rgba[3], shown.rgba[4 * 128 + 3], read(&write(&["--size", "24"])[0]).size as u8], [0, 255, 24]);

        for (options, why) in [
            (&[][..], "usage: "),
            (&["--size", "24"], "usage: "),
            (&["--out"], "--out is no option, or needs a value"),
            (&["--in", "x"], "--in is no option"),
            (&["--out", "x", "--size", "0"], "a number of pixels"),
            (&["--out", "x", "--size", "2049"], "2048 at most"),
        ] {
            let said = command(options).unwrap_err();
            assert!(said.contains(why), "{options:?}: {said}");
        }
    }
}
