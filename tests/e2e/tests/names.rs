//! Names in pictures: where they are, what they look like and in which colours, against pictures that are
//! worked out in another way (`tests/e2e/src/names.rs`), and against shapes whose edges are known.
//! (Which names a picture has: `names_chosen.rs`. What they cost: `names_life.rs`.)
#![forbid(unsafe_code)]

use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::names::{Kind, Name};
use atlas_geo::{Place, geodetic_to_ecef};
use atlas_land::Land;
use atlas_text::{Curve, EDGE, Letters, STEPS, Typeface, UNITS};
use e2e::land::{World, from, turned};
use e2e::lines::LINES;
use e2e::names::{Named, Seen, lean_of, made_up, pixels_of, size_of};
use e2e::reference::project;
use e2e::{Rng, engine, gpu_lock};

/// Draws a picture. Returns its pixels, and which names are in it.
fn draw(eng: &mut Engine, view: &View, land: Option<&Land>, named: &Named, features: Features) -> (Vec<[f64; 4]>, Vec<Seen>) {
    let mut frame = Frame::new();
    let scene = Scene { land, names: Some(&named.chosen), ..Scene::default() };
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier: 1, output: eng.output() }).expect("a frame");
    eng.render(&frame).expect("a picture");
    (pixels_of(eng), named.seen(&frame))
}

/// Draws a picture with names and one without, puts the names over that one here, and says by how much the
/// two differ in any of their pixels, how many names there are, and to how many pixels they make a
/// difference.
fn compare(eng: &mut Engine, view: &View, land: Option<&Land>, named: &Named, features: Features) -> (f64, usize, usize) {
    let (mut right, none) = draw(eng, view, land, named, features.without(Features::NAMES));
    assert!(none.is_empty(), "names that are off");
    let without = right.clone();
    let (drawn, seen) = draw(eng, view, land, named, features.with(Features::NAMES));
    named.draw_over(&mut right, view, eng.output(), &seen);
    let off = |(one, other): (&[f64; 4], &[f64; 4])| [0, 1, 2, 3].map(|k| (one[k] - other[k]).abs()).into_iter().fold(0.0, f64::max);
    let worst = drawn.iter().zip(&right).map(off).fold(0.0, f64::max);
    (worst, seen.len(), drawn.iter().zip(&without).filter(|(one, other)| one != other).count())
}

const SIZE: (u32, u32) = (640, 400);

/// Places with many names, seen from above, along the ground, with the head on one side, and on screens
/// of any density.
fn views() -> Vec<(&'static str, View)> {
    let on = |density: f32, view: View| View { density, ..view };
    vec![
        ("the globe", from(10.0, 20.0, 9e6, [0.0, -90.0, 50.0], SIZE)),
        ("Europe", from(47.0, 10.0, 9e5, [0.0, -70.0, 50.0], SIZE)),
        ("Europe, dense", on(2.0, from(47.0, 10.0, 9e5, [0.0, -70.0, 50.0], SIZE))),
        ("Europe, a little dense", on(1.3, from(47.0, 10.0, 9e5, [0.0, -70.0, 50.0], SIZE))),
        ("Tokyo", from(35.0, 139.0, 6e4, [30.0, -30.0, 60.0], SIZE)),
        ("Tokyo, very dense", on(3.0, from(35.0, 139.0, 6e4, [30.0, -30.0, 60.0], SIZE))),
        ("Lagos, askew", turned(6.0, 3.0, 2e5, [20.0, -40.0, 33.0, 70.0], SIZE)),
        ("Bogota, upside down", turned(4.0, -74.0, 1e6, [90.0, -60.0, 180.0, 40.0], SIZE)),
        ("seas of Asia, askew", turned(2.0, 122.0, 3e6, [10.0, -80.0, 20.0, 60.0], SIZE)),
        ("an ocean, askew", turned(-15.0, 75.0, 8e6, [20.0, -80.0, -30.0, 50.0], SIZE)),
        ("the horizon", from(51.0, 0.0, 3e4, [100.0, 0.0, 80.0], SIZE)),
    ]
}

/// How large the type of each name is that is one of a sea, in pixels of an ordinary screen.
fn seas(named: &Named, seen: &[Seen]) -> Vec<f64> {
    seen.iter().map(|one| named.at(one.which)).filter(|name| name.kind == Kind::Sea).map(|name| size_of(&name)).collect()
}

/// Where the letters are and what they look like, over the bare globe, over land, and over land with lines
/// on it: these are drawn in passes of other kinds.
#[test]
fn e2e_names_look_as_their_letters_say() {
    let _gpu = gpu_lock();
    let named = Named::shipped();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    eng.set_names(Some(&named.words)).unwrap();
    let all = Features::ALL.with(LINES).with(Features::LAKES).with(Features::ICE);
    for features in [Features::NONE, Features::ALL.with(Features::LAND), all] {
        let land = World::given(&mut eng, features);
        let (mut names, mut pixels, mut at_sea) = (0, 0, vec![]);
        for (what, view) in views() {
            let (off, count, changed) = compare(&mut eng, &view, land, named, features);
            // The dot of a town, and with it its name, is where the town is: that both sides find the
            // middle of the dot in a way of their own makes less than a hundredth of a pixel. The rest is
            // that halves have eleven bits.
            assert!(off < 0.0055 * f64::from(view.density), "{what}, {features:?}: off by {off}");
            assert!(count > 1 && changed > 500, "{what}: {count} names, seen in {changed} pixels");
            let mut frame = Frame::new();
            named.chosen.emit(&mut frame, &view, OutputMode::LinearHdr);
            at_sea.extend(seas(named, &named.seen(&frame)));
            (names, pixels) = (names + count, pixels + changed);
        }
        assert!(names > 80 && pixels > 80_000, "only {names} names in {pixels} pixels");
        let of = |size: f64| at_sea.iter().filter(|&&one| one == size).count();
        let sizes = [18.0, 15.0, 13.0].map(of);
        assert!(at_sea.len() > 5 && !sizes.contains(&0), "so many are those of seas, in the three sizes: {sizes:?}");
    }
}

/// The same in every output. What is there is hidden to a part by what comes over it, in the values that a
/// picture is stored in: a pixel is the same to a step, of 255 or of 1023.
#[test]
fn e2e_names_have_their_colours_in_every_output() {
    let _gpu = gpu_lock();
    let named = Named::shipped();
    let features = Features::ALL.with(Features::LAND).with(Features::SUN).with(Features::DITHER);
    for (output, step) in [
        (OutputMode::SdrSrgb, 1.0 / 255.0),
        (OutputMode::SdrSrgb10, 1.0 / 1023.0),
        (OutputMode::Hdr10Pq, 1.0 / 1023.0),
        (OutputMode::LinearHdr, 0.0),
    ] {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        eng.set_names(Some(&named.words)).unwrap();
        let land = World::given(&mut eng, features);
        for (what, view) in views() {
            let (off, count, _) = compare(&mut eng, &view, land, named, features);
            assert!(off <= 1.01 * step + 0.0055 * f64::from(view.density), "{output:?}, {what}: off by {off}");
            assert!(count > 1, "{what}: {count} names");
        }
        // The middle of a stroke is all ink: white for a town, for a country `#ffe7b3`.
        let (drawn, seen) = draw(&mut eng, &views()[1].1, land, named, features.with(Features::NAMES));
        let most = |of: fn(&[f64; 4]) -> f64| drawn.iter().copied().max_by(|a, b| of(a).total_cmp(&of(b))).unwrap();
        let [white, yellow] = match output {
            OutputMode::LinearHdr => [[1.0; 3], [1.0, 0.7991, 0.4508]],
            OutputMode::SdrSrgb | OutputMode::SdrSrgb10 => [[1.0; 3], [255.0, 231.0, 179.0].map(|n| n / 255.0)],
            OutputMode::Hdr10Pq => [[0.5807; 3], [0.5709, 0.5587, 0.5076]],
        };
        for (found, right) in [(most(|p| p[2]), white), (most(|p| p[0] - p[2]), yellow)] {
            assert!((0..3).all(|k| (found[k] - right[k]).abs() < step + 0.001), "{output:?}: {found:?}, not {right:?}");
        }
        // And `#a9d3ff` for a sea: the pixel that is the closest one to that. (The sky, the sea itself and
        // what is between white and a dark halo come nowhere near it.)
        let blue = match output {
            OutputMode::LinearHdr => [0.3968, 0.6514, 1.0],
            OutputMode::SdrSrgb | OutputMode::SdrSrgb10 => [169.0, 211.0, 255.0].map(|n| n / 255.0),
            OutputMode::Hdr10Pq => [0.5109, 0.5342, 0.5764],
        };
        let off = |pixel: &[f64; 4]| (0..3).map(|k| (pixel[k] - blue[k]).abs()).fold(0.0, f64::max);
        let closest = drawn.iter().map(off).fold(f64::INFINITY, f64::min);
        assert!(!seas(named, &seen).is_empty() && closest < step + 0.001, "{output:?}: {closest}");
        let (bare, _) = draw(&mut eng, &views()[1].1, land, named, features.without(Features::NAMES));
        assert!(bare.iter().map(off).fold(f64::INFINITY, f64::min) > 0.02, "{output:?}: it is there without the name, too");
    }
}

/// Outlines in units, and the letters that are made of them, each `ADVANCE` wide.
type Outlines = Vec<(char, Vec<Vec<[f64; 2]>>)>;
const ADVANCE: u32 = 700;

/// By rays from a place to the right: corners in a row are joined, and the last one to the first one.
fn inside(rings: &[Vec<[f64; 2]>], [x, y]: [f64; 2]) -> bool {
    let edges = rings.iter().flat_map(|ring| (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()])));
    let right_of = |(a, b): ([f64; 2], [f64; 2])| (a[1] <= y) != (b[1] <= y) && a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) > x;
    edges.filter(|edge| right_of(*edge)).count() % 2 == 1
}

fn letters_of(outlines: &Outlines) -> Letters {
    let (mut letters, mut curves) = (vec![], vec![]);
    for (character, rings) in outlines {
        for ring in rings {
            // (A typeface has whole numbers, of half a unit here.)
            let corner = |i: usize| ring[i % ring.len()].map(|n| (2.0 * n).round() as i16);
            curves.extend((0..ring.len()).map(|i| Curve { from: corner(i), over: corner(i), to: corner(i + 1) }));
        }
        letters.push((*character, 2 * ADVANCE, curves.len() as u32));
    }
    atlas_assembler::letters(&Typeface::new(2 * UNITS as u32, letters, curves).expect("a typeface")).expect("letters")
}

/// The whole way, from outlines to pixels: how much of a pixel is ink is what the shape of the letters
/// says, which is measured here at 256 places in every pixel.
#[test]
fn e2e_a_pixel_is_ink_as_far_as_the_outlines_go_through_it() {
    let _gpu = gpu_lock();
    let ring = |r: f64, [x, y]: [f64; 2]| -> Vec<[f64; 2]> {
        let at = |i: i32| (-f64::from(i) * std::f64::consts::TAU / 48.0).sin_cos();
        (0..48).map(at).map(|(sin, cos)| [x + r * cos, y + r * sin].map(f64::round)).collect()
    };
    let box_of = |[left, right]: [f64; 2], [below, above]: [f64; 2]| vec![[left, below], [left, above], [right, above], [right, below]];
    let back = |mut ring: Vec<[f64; 2]>| {
        ring.reverse();
        ring
    };
    // As thick as the strokes of letters are: 80 to 140 units.
    let outlines: Outlines = vec![
        ('I', vec![box_of([300.0, 400.0], [0.0, 730.0])]),
        ('L', vec![vec![[120.0, 0.0], [120.0, 730.0], [220.0, 730.0], [220.0, 90.0], [560.0, 90.0], [560.0, 0.0]]]),
        ('O', vec![ring(290.0, [350.0, 270.0]), back(ring(180.0, [350.0, 270.0]))]),
        ('V', vec![vec![[60.0, 730.0], [170.0, 730.0], [350.0, 140.0], [530.0, 730.0], [640.0, 730.0], [400.0, 0.0], [300.0, 0.0]]]),
        ('•', vec![ring(130.0, [350.0, 380.0])]),
    ];
    let text = "LOVILLIO";
    let place = Place::from_degrees(12.0, 34.0).unwrap();
    let of = |kind: Kind| {
        let mut names = atlas_geo::names::Names::with_room(1, text.len());
        names.push(Name { kind, rank: 0, fills: u8::MAX, place, text }).unwrap();
        Named::new(names, letters_of(&outlines))
    };
    // Letters that stand, and those of a sea, which lean.
    let both = [Kind::Country, Kind::Sea].map(of);

    // By night there is nothing to be seen but the name.
    let size = (400, 80);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    let mut rng = Rng(77);
    // Corners become rounder the larger the type is: its samples stay where they are.
    let screens = [(1.0f32, 0.25), (1.3, 0.25), (2.0, 0.35), (3.0, 0.5)];
    for ((density, corners), named) in both.iter().flat_map(|named| screens.map(|screen| (screen, named))) {
        eng.set_names(Some(&named.words)).unwrap();
        // The red of a country's name is 1, and the blue of a sea's.
        let (color, lean) = if lean_of(&named.at(0)) == 0.0 { (0, 0.0) } else { (2, 0.2) };
        let (mut sum, mut squares, mut count, mut worst, mut ink) = (0.0, 0.0, 0.0f64, 0.0f64, 0.0);
        for _ in 0..6 {
            // Somewhere else between the pixels every time.
            let day = from(12.0 + rng.range(-0.2, 0.2), 34.0 + rng.range(-0.2, 0.2), 2e6, [0.0, -90.0, 50.0], size);
            let view = View { density, sun_dir: -day.sun_dir, ..day };
            let (drawn, seen) = draw(&mut eng, &view, None, named, Features::NAMES);
            assert_eq!((seen.len(), seen[0].clear), (1, 1.0));
            let at = named.origin(&view, &named.at(0)).unwrap();
            let unit = size_of(&named.at(0)) * f64::from(density) / f64::from(UNITS);
            for (i, pixel) in drawn.iter().enumerate() {
                let [x, y] = [i as u32 % size.0, i as u32 / size.0].map(f64::from);
                let there = |k: u32| {
                    let [px, py] = [x + f64::from(k % 16) / 16.0 + 1.0 / 32.0, y + f64::from(k / 16) / 16.0 + 1.0 / 32.0];
                    let up = (at[1] - py) / unit;
                    let across = (px - at[0]) / unit - lean * up;
                    let letter = (across / f64::from(ADVANCE)).floor();
                    let shape = text.chars().nth(letter as usize).filter(|_| letter >= 0.0);
                    let rings = shape.map(|shape| &outlines.iter().find(|one| one.0 == shape).unwrap().1);
                    rings.is_some_and(|rings| inside(rings, [across - letter * f64::from(ADVANCE), up]))
                };
                let right = f64::from((0..256).filter(|k| there(*k)).count() as u32) / 256.0;
                // (The halo is so dark that it is no ink, to a 200th.)
                let off = pixel[color] - right;
                if right > 0.0 || pixel[color] > 0.01 {
                    (sum, squares, count, worst) = (sum + off, squares + off * off, count + 1.0, worst.max(off.abs()));
                }
                ink += right;
            }
        }
        let usual = (squares / count).sqrt();
        assert!(count > 2000.0 && ink > 0.5 * count, "{ink} of {count} pixels are ink");
        let what = format!("density {density}, leaning by {lean}");
        // (In what leans something is up to 1.105 times as far away from its edge as its samples say, or that part
        // of it, by which way the edge goes.)
        let corners = if lean > 0.0 { 1.105 * corners } else { corners };
        assert!(usual < 0.03 && worst < corners && (sum / ink).abs() < 0.008, "{what}: {usual}, {worst}, {}", sum / ink);
    }
}

/// The dot is where the town is: that is all that a reader can hold a name to. Seen from anywhere, with
/// the head on any side, on any screen.
#[test]
fn e2e_the_dot_of_a_town_is_where_the_town_is() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    let mut rng = Rng(0xd07);
    for n in 0..120 {
        let [lat, lon] = [rng.range(-85.0, 85.0), rng.range(-180.0, 180.0)];
        // The two sizes of type that towns have.
        let named = made_up(&[(Kind::Town, [0, 17][n % 2], [lat, lon], "l")]);
        eng.set_names(Some(&named.words)).unwrap();
        // From the south of it, as high as the way is far, or from right above.
        let height = 10f64.powf(rng.range(3.0, 4.3));
        let [look, back] = if n % 3 == 0 { [-90.0, 0.0] } else { [-45.0, 1.0] };
        let away = back * height / 111_000.0;
        let turn = [rng.range(-3.0, 3.0), look, rng.range(-180.0, 180.0), rng.range(30.0, 60.0)];
        let day = turned(lat - away, lon, height, turn, size);
        let view = View { density: [1.0, 1.5, 2.0, 3.0][n % 4], sun_dir: -day.sun_dir, ..day };
        let (drawn, seen) = draw(&mut eng, &view, None, &named, Features::NAMES);
        assert!(seen.len() == 1 && seen[0].clear == 1.0, "{n}: {seen:?}");
        let (x, y) = project(&view, geodetic_to_ecef(Place::from_degrees(lat, lon).unwrap().geodetic(0.0))).unwrap();
        // A dot is 230 units wide or so, and as far behind its middle begins the letter.
        let radius = 230.0 * size_of(&named.at(0)) * f64::from(view.density) / f64::from(UNITS);
        assert!((radius..160.0 - radius).contains(&x) && (radius..120.0 - radius).contains(&y), "{n}: beside the picture, {x}, {y}");
        let (mut ink, mut at) = (0.0, [0.0; 2]);
        for (i, pixel) in drawn.iter().enumerate() {
            let place = [i as u32 % size.0, i as u32 / size.0].map(|n| f64::from(n) + 0.5);
            if (place[0] - x).abs() < radius && (place[1] - y).abs() < radius {
                let full = (pixel[0] - 0.0025).max(0.0);
                (ink, at) = (ink + full, [at[0] + full * place[0], at[1] + full * place[1]]);
            }
        }
        let off = [at[0] / ink - x, at[1] / ink - y];
        assert!(off[0].hypot(off[1]) < 0.05, "{n}: {off:?} pixels beside the town");
    }
}

/// What a name loses because the shader looks at two letters only for a pixel, the ones on both sides of the
/// piece of the name that the pixel is in: how much of the ink at most in one place, and how much of the
/// halo. A piece ends between the letter before its last one and the one behind that, `part` of the way from
/// the one to the other. (Also how many pieces there are.)
fn lost(named: &Named, name: &Name, part: f64) -> (usize, [f64; 2]) {
    let size = size_of(name) / f64::from(UNITS);
    // How much of a place is ink, and how much halo or ink, by a sample.
    let shows = |sample: f64| [0.5, 0.5 + 1.5].map(|more| ((sample - f64::from(EDGE)) * size + more).clamp(0.0, 1.0));
    let letters = named.set(name).0.into_iter().map(|(i, x)| (named.letters.at(i), x * f64::from(STEPS) / f64::from(UNITS)));
    let letters: Vec<_> = letters.filter(|one| !one.0.samples.is_empty()).collect();
    let from = |i: usize| letters[i].1 + f64::from(letters[i].0.from[0]);
    let to = |i: usize| from(i) + f64::from(letters[i].0.size[0]) - 1.0;
    let end = |i: usize| {
        let before = if i > 0 { to(i - 1) } else { from(0) };
        let behind = if i + 1 < letters.len() { from(i + 1) } else { to(i) };
        before + part * (behind - before)
    };
    // What the samples of a letter say about a place, in steps.
    let sample = |i: usize, [x, y]: [f64; 2]| {
        let image = &letters[i].0;
        let [wide, high] = image.size.map(i32::from);
        let (x, y) = (x - from(i), y - f64::from(image.from[1]));
        let one = |x: i32, y: i32| {
            let there = (0..wide).contains(&x) && (0..high).contains(&y);
            if there { f64::from(image.samples[(y * wide + x) as usize]) } else { 0.0 }
        };
        let (column, row) = (x.floor() as i32, y.floor() as i32);
        let along = |row: i32| one(column, row) * (1.0 - x.fract()) + one(column + 1, row) * x.fract();
        along(row) * (1.0 - y.fract()) + along(row + 1) * y.fract()
    };
    let mut most = [0.0f64; 2];
    for i in 0..letters.len() - 1 {
        assert!(end(i) < end(i + 1), "{}: piece {i} ends before it begins", name.text);
        // Wherever another letter reaches into the piece: at its first and last place, and four times from one
        // sample to the next, across and up.
        for other in (0..letters.len()).filter(|other| *other != i && *other != i + 1) {
            let (first, last) = (from(other).max(end(i)), to(other).min(end(i + 1)));
            let image = &letters[other].0;
            for k in 0..=(4.0 * (last - first)).ceil().max(-1.0) as i32 {
                for row in 0..4 * (i32::from(image.size[1]) - 1) {
                    let place = [(first + 0.25 * f64::from(k)).min(last), f64::from(image.from[1]) + 0.25 * f64::from(row)];
                    let (all, two) = (sample(other, place), sample(i, place).max(sample(i + 1, place)));
                    if all > two {
                        most = [0, 1].map(|k| most[k].max(shows(all)[k] - shows(two)[k]));
                    }
                }
            }
        }
    }
    (letters.len() - 1, most)
}

/// No name that ships loses any ink by that. A few lose a bit of a halo: where one letter reaches over a
/// narrow one and another one under it, as in Vijayawada.
#[test]
fn e2e_two_letters_are_enough_for_a_piece_of_a_name() {
    let named = Named::shipped();
    let (mut pieces, mut names, mut waters, mut worst) = (0, Vec::new(), Vec::new(), 0.0);
    for name in named.names.iter() {
        let (count, [ink, halo]) = lost(named, &name, 0.5);
        assert!(ink <= 0.0, "{}: {ink} of the ink is missing somewhere", name.text);
        if halo > 0.02 {
            if name.kind == Kind::Sea { &mut waters } else { &mut names }.push(name.text);
        }
        (pieces, worst) = (pieces + count, halo.max(worst));
    }
    // What the document says: another number is worth a look.
    assert!(pieces > 60_000 && names.len() == 103 && names.contains(&"Vijayawada") && worst < 0.76, "{names:?}, {worst}");
    assert!(waters.len() == 6 && waters.contains(&"Storfjorden"), "{waters:?}");
}

/// The pieces that the shader makes are those: they end in the middle. Names of which much more would be
/// missing if they ended elsewhere have in the picture what they should have.
#[test]
fn e2e_a_piece_of_a_name_ends_in_the_middle_between_its_neighbours() {
    let _gpu = gpu_lock();
    let shipped = Named::shipped();
    let halo = |name: &Name, part: f64| lost(shipped, name, part).1[1];
    let mut telling: Vec<(&str, f64)> = Vec::new();
    let towns = shipped.names.iter().filter(|name| name.kind == Kind::Town && name.rank > 16);
    for name in towns.filter(|name| name.text.contains(['g', 'i', 'j', 'l', '\''])) {
        let middle = halo(&name, 0.5);
        if halo(&name, 0.35).max(halo(&name, 0.65)) > middle + 0.1 {
            telling.push((name.text, middle));
        }
    }
    assert!(telling.len() > 80, "{} names say where a piece ends", telling.len());

    let size = (1280, 720);
    let mut eng = engine(size.0, size.1, OutputMode::LinearHdr);
    let mut missing = 0;
    for some in telling.chunks(100) {
        // In rows and columns on the bright side of the globe, where a halo is most to be seen.
        let place = |i: usize| [9.0 - 0.9 * (i / 5) as f64, -15.0 + 6.5 * (i % 5) as f64];
        let all: Vec<_> = some.iter().enumerate().map(|(i, one)| (Kind::Town, 17, place(i), one.0)).collect();
        let named = made_up(&all);
        eng.set_names(Some(&named.words)).unwrap();
        let day = turned(0.0, 0.0, 3.0e6, [0.0, -90.0, 0.0, 40.0], size);
        let view = View { exposure: 8.0 * day.exposure, ..day };
        let (bare, _) = draw(&mut eng, &view, None, &named, Features::NONE);
        let (drawn, seen) = draw(&mut eng, &view, None, &named, Features::NAMES);
        assert!(seen.len() == some.len() && seen.iter().all(|one| one.clear == 1.0), "{} of {}", seen.len(), some.len());
        let mut right = bare.clone();
        named.draw_over(&mut right, &view, OutputMode::LinearHdr, &seen);
        for (i, (text, by)) in some.iter().enumerate() {
            let [x, y] = named.origin(&view, &named.at(i)).unwrap();
            let wide = named.set(&named.at(i)).1 * 13.0 / f64::from(UNITS);
            let mut most = 0.0f64;
            for (k, pixel) in drawn.iter().enumerate() {
                let at = [k as u32 % size.0, k as u32 / size.0].map(|n| f64::from(n) + 0.5);
                if at[0] > x - 4.0 && at[0] < x + wide + 4.0 && at[1] > y - 14.0 && at[1] < y + 6.0 {
                    // As a part of all that a halo takes from what is there.
                    most = most.max((pixel[2] - right[k][2]) / (0.72 * bare[k][2]));
                }
            }
            assert!(most < by + 0.02, "{text}: {most} of its halo is missing, not {by}");
            missing += usize::from(most > 0.02);
        }
    }
    assert!(missing > 20, "{missing} names have less of a halo than they should");
}
