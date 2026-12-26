use super::*;
use atlas_camera::Camera;
use atlas_frame::{MAX_PIECES, MAX_PUSH_BYTES};
use core::f64::consts::TAU;

/// Numbers from 0 to 1 that look like chance, and are the same every time.
fn always_the_same(seed: u64) -> impl FnMut() -> f64 {
    let mut state = seed;
    move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn anywhere(some: &mut impl FnMut() -> f64) -> DVec3 {
    let z = 2.0 * some() - 1.0;
    let (sin, cos) = (TAU * some()).sin_cos();
    let r = (1.0 - z * z).sqrt();
    DVec3::new(r * cos, r * sin, z)
}

/// Heights in metres, one for each corner of the grid.
fn grid(height: impl Fn(usize, usize) -> f64) -> Grid {
    // (There is no other way to make one than out of steps from what is expected, and on nothing 0 is expected.)
    struct Told<'a>(&'a dyn Fn(usize, usize) -> f64);
    impl atlas_geo::heights::Steps for Told<'_> {
        fn row(&mut self, [x, y]: [usize; 2], expected: &[i32], _: &[u8], steps: &mut [i32]) {
            let apart = if steps.len() == expected.len() { 2 } else { 1 };
            for (i, (step, expected)) in steps.iter_mut().zip(expected).enumerate() {
                *step = (self.0(x + apart * i, y) * f64::from(METRE)).round() as i32 - expected;
            }
        }
    }
    let mut out = Grid::flat();
    atlas_geo::heights::finer(None, 0, 1, &mut Told(&height), &mut Default::default(), &mut out);
    for (y, row) in out.rows().iter().enumerate() {
        for (x, told) in row.iter().enumerate() {
            assert_eq!(*told, (height(x, y) * f64::from(METRE)).round() as i32, "{x} {y}");
        }
    }
    out
}

fn looking(eye: DVec3, to: DVec3, fov_y: f64) -> View {
    let up = if to.normalize().cross(eye.normalize()).length() < 0.1 { DVec3::new(0.3, 0.5, 0.8) } else { eye.normalize() };
    View {
        camera: Camera::look_at(eye, eye + to, up, fov_y),
        width: 1600,
        height: 900,
        density: 1.0,
        sun_dir: DVec3::X,
        sun_illuminance: 20.0,
        exposure: 1.0,
    }
}

/// One of the numbers of a piece: its heights, row by row with one more on each side, and then how far its walls go down.
fn told(words: &[u32], first: usize, number: usize) -> i32 {
    (words[first + number / 2] >> (16 * (number % 2)) & 0xffff) as i32
}

/// Which of them the height of a corner is, or of a place one cell beyond the border.
fn number([column, row]: [i32; 2]) -> usize {
    (row + 1) as usize * WIDE + (column + 1) as usize
}

/// Where a corner is in the picture.
fn corner(face: &[u32; FACE_WORDS], piece: &PieceDraw, heights: &[u32], number: usize) -> [f32; 4] {
    corner_and_way(face, piece, heights, number).0
}

/// What shaders/ground.vert does with a corner, in the same 32 bits and in the same order.
fn corner_and_way(face: &[u32; FACE_WORDS], piece: &PieceDraw, heights: &[u32], number: usize) -> ([f32; 4], [f32; 3]) {
    type V = [f32; 3];
    let dot = |a: V, b: V| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let each = |f: &dyn Fn(usize) -> f32| -> V { [f(0), f(1), f(2)] };
    let word = |i: usize| f32::from_bits(face[i]);
    let row = |i: usize| -> V { [word(4 * i), word(4 * i + 1), word(4 * i + 2)] };
    let (unit, base, near) = (word(3), word(15), word(19));
    let metre = 0.25f32 / 6_378_137.0;
    let (offset, squash) = (row(3), row(4));

    let first = piece.push[3] as usize;
    let mut at = [number % SIDE, number / SIDE];
    let mut beside = [0.0; 2];
    let mut deeper = 0;
    if number >= SIDE * SIDE {
        let side = at[1] - SIDE;
        at = if side < 2 { [at[0], side * CELLS] } else { [(side - 2) * CELLS, at[0]] };
        beside = at.map(|at| OUT as f32 * (f32::from(at == CELLS) - f32::from(at == 0)));
        deeper = told(heights, first, WIDE * WIDE);
    }
    let number = (at[1] + 1) * WIDE + at[0] + 1;
    let height = |number: usize| told(heights, first, number);
    let steps = (height(number) - i32::from(ZERO) - deeper) as f32;
    let (h, higher) = (steps * metre, (steps - base) * metre);
    let to_right = (height(number + 1) - height(number - 1)) as f32 * metre;
    let upwards = (height(number + WIDE) - height(number - WIDE)) as f32 * metre;
    let cell = f32::from_bits(piece.push[2]);
    let d: V = [0, 1, 2]
        .map(|i| if i < 2 { ((f32::from_bits(piece.push[i]) + (at[i] as f32 + beside[i]) * cell) - word(20 + i)) * unit } else { 0.0 });
    let place: V = [word(7), word(11), 1.0];

    let long = dot(place, place).sqrt();
    let more = dot(each(&|i| 2.0 * place[i] + d[i]), d);
    let longer = (long * long + more).sqrt();
    let less = more / ((longer + long) * long);
    let x = each(&|i| (d[i] - place[i] * less) / longer);
    let s = each(&|i| (place[i] + d[i]) / longer);
    let two_cells = 2.0 * cell * unit / longer;

    let up = each(&|i| place[i] / (long * squash[i]));
    let long = dot(up, up).sqrt();
    let up = each(&|i| up[i] / long);
    let d = each(&|i| x[i] / (squash[i] * long));
    let more = dot(each(&|i| 2.0 * up[i] + d[i]), d);
    let longer = (1.0 + more).sqrt();
    let turned = each(&|i| (d[i] - up[i] * (more / (longer + 1.0))) / longer);
    let p = each(&|i| offset[i] + up[i] * higher + x[i] * squash[i] + turned[i] * h);

    let up = each(&|i| up[i] + turned[i]);
    let [along, across] = [(0, to_right), (1, upwards)]
        .map(|(axis, more)| each(&|i| (if i == axis { 1.0 } else { 0.0 } - s[i] * s[axis]) * squash[i] + up[i] * (more / two_cells)));
    let away = each(&|i| along[(i + 1) % 3] * across[(i + 2) % 3] - along[(i + 2) % 3] * across[(i + 1) % 3]);
    let [right, down] = [row(0), row(1)].map(|way| dot(way, away) / dot(way, way).sqrt());
    ([dot(row(0), p), dot(row(1), p), near, dot(row(2), p)], [right, down, dot(row(2), away)])
}

/// Every corner of every piece in sight is where it belongs, as far as anybody could see: from two metres over the ground, among
/// peaks of 8,800 m, and from as high up as the ground is drawn.
#[test]
fn a_corner_stays_in_its_place_in_32_bits() {
    let mut some = always_the_same(5);
    let heights = grid(|x, y| 4450.0 + 4400.0 * ((x as f64 * 0.31).sin() * (y as f64 * 0.23).cos()));
    let mut faces = [0; 6];
    for (level, own, tolerated) in [(12, 2.0, 0.05), (12, 200.0, 0.05), (8, 3e3, 0.01), (5, 1e5, 0.01), (3, 1.9e6, 0.01)] {
        let (mut worst, mut worst_metres, mut corners) = (0f64, 0f64, 0u32);
        for _ in 0..40 {
            let under = anywhere(&mut some);
            let (tile, [x, y]) = Tile::seen(under, level);
            let mut maker = Maker::new(level);
            maker.add(tile, &heights);
            let (ground, surface) = maker.finish().unwrap();
            let height = heights.ground(x, y) + own;
            let eye = metres(under.normalize(), height);
            let there = metres(tile.at(some(), some()), 4000.0) - eye;
            let view = looking(eye, there, 0.8);
            let mut frame = Frame::new();
            ground.emit(&mut frame, &view);
            assert!(frame.pieces().is_empty() || check(&frame.ground, frame.pieces(), surface.words().len()).is_ok());
            let tan = [0.4f64.tan() * 1600.0 / 900.0, 0.4f64.tan()];
            for piece in frame.pieces() {
                faces[piece.face as usize] += 1;
                let place = ground.places[piece.push[3] as usize / WORDS];
                for number in 0..SIDE * SIDE {
                    let [column, row] = [(number % SIDE) as f64, (number / SIDE) as f64].map(|at| at / CELLS as f64);
                    let of_tile = [0, 1].map(|i| (place.at[i] % PIECES as u32) as usize * CELLS);
                    let height = heights.rows()[of_tile[1] + number / SIDE][of_tile[0] + number % SIDE];
                    let height = (f64::from(height) / f64::from(METRE) / STEP + 0.5).floor() * STEP;
                    let of = Tile { level: level + 2, face: place.face, x: place.at[0], y: place.at[1] };
                    let truth = metres(of.at(column, row), height) - eye;
                    let camera = &view.camera;
                    let truth = [camera.right().dot(truth), -camera.up().dot(truth), camera.forward().dot(truth)];
                    if truth[2] < 1.0 {
                        continue;
                    }
                    let [x, y, near, w] = corner(&frame.ground.push[piece.face as usize], piece, surface.words(), number).map(f64::from);
                    assert!((near * WGS84_A - NEAR).abs() < 1e-7);
                    let off = [x * tan[0] - truth[0] / WGS84_A, y * tan[1] - truth[1] / WGS84_A, w - truth[2] / WGS84_A];
                    let off = off.iter().map(|off| off * off).sum::<f64>().sqrt() * WGS84_A;
                    let far = truth.iter().map(|part| part * part).sum::<f64>().sqrt();
                    worst = worst.max(off / far / (0.8 / 900.0));
                    worst_metres = worst_metres.max(off);
                    corners += 1;
                }
            }
        }
        println!("level {level}, {own} m over it: {corners} corners, {worst:.4} px and {worst_metres:.4} m off at most");
        assert!(worst < tolerated && corners > 10_000, "{worst} px off, {own} m over the ground of level {level}");
    }
    assert!(faces.iter().all(|pieces| *pieces > 0), "a face that no viewer has seen: {faces:?}");
}

/// The same for whoever stands on the ground of a survey, whose corners are three metres apart, on a mountain and by the sea: they are close
/// in front of the viewer, and seen from there a pixel is a millimetre wide.
#[test]
fn a_corner_of_a_survey_stays_in_its_place_in_32_bits() {
    let mut some = always_the_same(15);
    for (level, height, own) in
        [(FINEST, 4478.0, 2.0), (FINEST, 4478.0, 30.0), (FINEST, 8800.0, 2.0), (FINEST, 3.0, 2.0), (13, 4478.0, 2.0)]
    {
        // (As steep as 60 degrees.)
        let heights = grid(|x, y| height + 0.6 * (x as f64 - 64.0) * f64::from(height > 100.0) + 2.0 * (y as f64 * 0.9).sin());
        let (mut worst, mut corners, mut nearest) = (0f64, 0u32, f64::MAX);
        for _ in 0..60 {
            let under = anywhere(&mut some);
            let (tile, [x, y]) = Tile::seen(under, level);
            let mut maker = Maker::new(level);
            maker.add(tile, &heights);
            let (ground, surface) = maker.finish().unwrap();
            let eye = metres(under.normalize(), heights.ground(x, y) + own);
            let there = metres(tile.at(some(), some()), height) - eye;
            let view = looking(eye, there, 0.8);
            let mut frame = Frame::new();
            ground.emit(&mut frame, &view);
            for piece in frame.pieces() {
                let place = ground.places[piece.push[3] as usize / WORDS];
                let of = Tile { level: level + 2, face: place.face, x: place.at[0], y: place.at[1] };
                for number in 0..SIDE * SIDE {
                    let [column, row] = [number % SIDE, number / SIDE];
                    let truth = metres(
                        of.at(column as f64 / CELLS as f64, row as f64 / CELLS as f64),
                        surface.corner(piece.push[3] as usize / WORDS, column, row) * STEP,
                    ) - eye;
                    let camera = &view.camera;
                    let truth = [camera.right().dot(truth), -camera.up().dot(truth), camera.forward().dot(truth)];
                    if truth[2] < 0.5 {
                        continue;
                    }
                    let [x, y, _, w] = corner(&frame.ground.push[piece.face as usize], piece, surface.words(), number).map(f64::from);
                    let tan = [0.4f64.tan() * 1600.0 / 900.0, 0.4f64.tan()];
                    let off = [x * tan[0] - truth[0] / WGS84_A, y * tan[1] - truth[1] / WGS84_A, w - truth[2] / WGS84_A];
                    let off = off.iter().map(|off| off * off).sum::<f64>().sqrt() * WGS84_A;
                    let far = truth.iter().map(|part| part * part).sum::<f64>().sqrt();
                    (worst, nearest) = (worst.max(off / far / (0.8 / 900.0)), nearest.min(far));
                    corners += 1;
                }
            }
        }
        println!(
            "level {level}, {own} m over a mountain of {height} m: {corners} corners, the nearest {nearest:.1} m away, {worst:.4} px off at most"
        );
        assert!(worst < 0.1 && corners > 10_000 && nearest < 2.0 * own, "{worst} px off, {own} m over {height} m on level {level}");
    }
}

/// One triangle beside the other covers a piece, each is seen from above, and between its corners the ground is where `Grid::ground`
/// has it.
#[test]
fn the_triangles_are_the_ground() {
    let numbers: Vec<usize> = numbers().map(usize::from).collect();
    assert_eq!(numbers.len(), NUMBERS + WALLS);
    let numbers = &numbers[..NUMBERS];
    let mut some = always_the_same(3);
    let heights = grid(|x, y| ((x * 37 + y * 91) % 64) as f64 * 16.0);
    let at = |corner: usize| [corner % SIDE, corner / SIDE].map(|at| at as f64);
    let mut twice = 0.0;
    for three in numbers.chunks_exact(3) {
        let [a, b, c] = [three[0], three[1], three[2]].map(at);
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        assert!(area == 1.0, "a triangle that is no half of a cell seen from above: {three:?}");
        twice += area;
        let mut parts = [some(), some(), some()];
        let sum: f64 = parts.iter().sum();
        parts.iter_mut().for_each(|part| *part /= sum);
        let mean = |of: [f64; 3]| (0..3).map(|i| parts[i] * of[i]).sum::<f64>();
        let height = mean([three[0], three[1], three[2]].map(|corner| f64::from(heights.rows()[corner / SIDE][corner % SIDE])));
        let [x, y] = [0, 1].map(|i| mean([a[i], b[i], c[i]]) / TILE_CELLS as f64);
        assert!((height / f64::from(METRE) - heights.ground(x, y)).abs() < 1e-9);
    }
    assert_eq!(twice, 2.0 * (CELLS * CELLS) as f64);
}

/// Heights are told to the nearest step, but water is not less than 4 m deep and low land not lower than a triangle is flat. A piece that
/// has nothing above the ellipsoid is none.
#[test]
fn a_surface_has_the_heights_that_it_was_given() {
    let tile = Tile { level: 3, face: 4, x: 2, y: 7 };
    let height = |x: usize, y: usize| match (x, y) {
        // The lower left piece is at the bottom of the sea, the one above it has one corner on land.
        (0..=32, 0..=32) => -4000.0,
        (0..=32, 33..=64) => {
            if (x, y) == (7, 50) {
                8.0
            } else {
                -3.0
            }
        }
        _ => 8848.86 - 0.37 * (x + 3 * y) as f64,
    };
    let mut maker = Maker::new(3);
    maker.add(tile, &grid(height));
    // Tiles that do not belong to it change nothing.
    maker.add(Tile { level: 2, y: 3, ..tile }, &grid(|_, _| 100.0));
    maker.add(Tile { x: 8, ..tile }, &grid(|_, _| 100.0));
    maker.add(Tile { face: 6, ..tile }, &grid(|_, _| 100.0));
    let (ground, surface) = maker.finish().unwrap();
    assert_eq!((ground.pieces(), surface.words().len()), (15, 15 * WORDS));
    for (piece, place) in ground.places.iter().enumerate() {
        let [left, below] = [place.at[0] - 8, place.at[1] - 28].map(|at| at as usize * CELLS);
        assert!((left, below) != (0, 0), "the sea is drawn");
        for number in 0..SIDE * SIDE {
            let told = told(surface.words(), piece * WORDS, self::number([number % SIDE, number / SIDE].map(|at| at as i32)));
            let truth = match height(left + number % SIDE, below + number / SIDE) {
                land if land > 0.0 => land,
                water => water.clamp(-1024.0, -4.0),
            };
            let off = (f64::from(told) - f64::from(ZERO)) * STEP - truth;
            assert!(off.abs() <= 0.5 * STEP + 0.5 / f64::from(METRE), "{off} m off");
        }
    }
    // Nothing is finer than the finest level: from there on numbers of 32 bits do not tell one corner from the next.
    let fine = Tile { level: FINEST, face: 4, x: 1000, y: 2000 };
    let mut maker = Maker::new(FINEST);
    maker.add(fine, &grid(|_, _| 100.0));
    maker.add(Tile { level: FINEST + 1, x: 2000, y: 4000, ..fine }, &grid(|x, y| 100.0 + ((x + y) % 2) as f64 * 50.0));
    assert_eq!(maker.finish().unwrap().0.pieces(), 16);
    // Others are others, and the same somewhere else are, too.
    let id = |tile: Tile, height: f64| {
        let mut maker = Maker::new(3);
        maker.add(tile, &grid(|_, _| height));
        maker.finish().map(|(ground, surface)| {
            assert_eq!(ground.id, surface.id());
            surface.id()
        })
    };
    assert!(id(tile, 7.0) != id(tile, 7.25) && id(tile, 7.0) != id(Tile { x: 3, ..tile }, 7.0) && id(tile, 7.0).is_some());
    assert_eq!((id(tile, 7.0), id(tile, 0.0)), (id(tile, 7.0), None));
}

/// The whole globe as a highland, as high as anything is.
fn highland(height: f64) -> Ground {
    let heights = grid(|_, _| height);
    let mut maker = Maker::new(3);
    for (face, y, x) in (0..6).flat_map(|face| (0..8).flat_map(move |y| (0..8).map(move |x| (face, y, x)))) {
        maker.add(Tile { level: 3, face, x, y }, &heights);
    }
    maker.finish().unwrap().0
}

/// No piece is missing that somebody could see, and few are drawn that nobody can.
#[test]
fn what_is_in_sight_is_drawn() {
    let mut some = always_the_same(17);
    let height = 8800.0;
    let ground = highland(height);
    assert_eq!(ground.pieces(), 6144);
    let (mut seen, mut behind, mut beside) = (0u32, 0u32, 0u32);
    let (mut drawn, mut most) = (0, 0);
    let mut frame = Frame::new();
    for _ in 0..600 {
        let over = anywhere(&mut some);
        let up = 10f64.powf(3.95 + 2.35 * some());
        let eye = metres(over, up.min(HIGHEST));
        let to = if some() < 0.3 { -over } else { (anywhere(&mut some) - over * 0.3).normalize() };
        let view = looking(eye, to, 0.3 + 1.2 * some());
        frame.reset();
        ground.emit(&mut frame, &view);
        let mut is_drawn = vec![false; ground.pieces()];
        frame.pieces().iter().for_each(|piece| is_drawn[piece.push[3] as usize / WORDS] = true);
        drawn += frame.pieces().len();
        most = most.max(frame.pieces().len());
        let tan_y = (0.5 * view.camera.fov_y).tan();
        let tan_x = tan_y * 1600.0 / 900.0;
        for (place, is_drawn) in ground.places.iter().zip(&is_drawn) {
            if place.way.dot(over) < 0.5 {
                assert!(!is_drawn, "a piece on the other side of the Earth");
                continue;
            }
            let tile = Tile { level: 5, face: place.face, x: place.at[0], y: place.at[1] };
            let is_seen = (0..6).any(|i| {
                let edge = |at: f64| if i % 2 == 0 { at.round() } else { at };
                let to = metres(tile.at(edge(some()), edge(some())), height) - eye;
                let camera = &view.camera;
                let [x, y, w] = [camera.right(), camera.up(), camera.forward()].map(|axis| axis.dot(to));
                if w < NEAR || x.abs() > w * tan_x || y.abs() > w * tan_y {
                    beside += 1;
                    return false;
                }
                let is_free = ray_ellipsoid(eye, to.normalize()).is_none_or(|(near, far)| near > to.length() || far < 0.0);
                behind += u32::from(!is_free);
                is_free
            });
            seen += u32::from(is_seen);
            assert!(*is_drawn || !is_seen, "a piece is missing, seen from {up} m");
        }
    }
    println!("{seen} pieces in sight, {drawn} drawn, {most} at most; {behind} places behind the horizon, {beside} beside the picture");
    assert!(seen > 10_000 && behind > 10_000 && beside > 100_000);
    assert!(drawn < 2 * seen as usize, "{drawn} pieces drawn for {seen} in sight");
}

/// Though all of the globe were land, a frame has room for what is in sight from anywhere, through a lens as wide as any.
#[test]
fn a_frame_has_room_for_all_pieces_in_sight() {
    let mut some = always_the_same(23);
    let ground = highland(9000.0);
    let mut frame = Frame::new();
    let mut most = 0;
    for i in 0..3000 {
        let over = anywhere(&mut some);
        let eye = metres(over, HIGHEST * if i % 2 == 0 { 0.9999 } else { some() });
        let to = (anywhere(&mut some) - over * if i % 3 == 0 { 10.0 } else { 1.0 }).normalize();
        frame.reset();
        ground.emit(&mut frame, &looking(eye, to, 1.9));
        most = most.max(frame.pieces().len());
    }
    println!("{most} pieces at most");
    assert!((400..MAX_PIECES).contains(&most), "{most} pieces in sight");
}

/// From too far away, from nowhere and in no direction nothing is drawn, and the frame says nothing of the ground.
#[test]
fn a_viewer_far_away_sees_no_pieces() {
    let ground = highland(3000.0);
    let mut frame = Frame::new();
    let over = DVec3::new(0.6, 0.0, 0.8);
    assert!(ground.emit(&mut frame, &looking(metres(over, 0.99 * HIGHEST), -over, 0.8)) && !frame.pieces().is_empty());
    assert!(frame.ground.id == ground.id && frame.ground.id != 0);
    let mut lost = looking(metres(over, 1e5), -over, 0.8);
    lost.camera.pos.y = f64::NAN;
    let mut blind = looking(metres(over, 1e5), -over, 0.8);
    blind.camera.fov_y = f64::NAN;
    for view in [looking(metres(over, 1.02 * HIGHEST), -over, 0.8), lost, blind] {
        frame.reset();
        assert!(!ground.emit(&mut frame, &view) && frame.pieces().is_empty() && frame.ground == GroundDraw::EMPTY);
    }
}

#[test]
fn the_engine_is_told_what_is_wrong_with_a_piece() {
    let ground = highland(3000.0);
    let mut frame = Frame::new();
    let over = DVec3::new(0.6, 0.0, 0.8);
    ground.emit(&mut frame, &looking(metres(over, 1e5), -over, 0.8));
    let words = ground.pieces() * WORDS;
    assert_eq!(check(&frame.ground, frame.pieces(), words), Ok(()));
    let last = frame.pieces().iter().map(|piece| piece.push[3] as usize).max().unwrap();
    assert!(check(&frame.ground, frame.pieces(), last + WORDS).is_ok() && check(&frame.ground, frame.pieces(), last + WORDS - 1).is_err());
    let mut piece = frame.pieces()[0];
    piece.face = 6;
    assert!(check(&frame.ground, &[piece], words).is_err());
    piece = frame.pieces()[0];
    piece.push[1] = f32::NAN.to_bits();
    assert!(check(&frame.ground, &[piece], words).is_err());
    let mut shared = frame.ground;
    shared.push[5][FACE_WORDS - 1] = f32::INFINITY.to_bits();
    assert!(check(&shared, frame.pieces(), words).is_err());
    const { assert!(4 * (FACE_WORDS + PIECE_WORDS) <= MAX_PUSH_BYTES) };
}

/// Walls hang down from all four sides of a piece without a hole, and are seen from outside.
#[test]
fn walls_are_around_a_piece() {
    let numbers: Vec<usize> = numbers().skip(NUMBERS).map(usize::from).collect();
    // A corner of the border, and whether it is one at the foot of the wall.
    let at = |number: usize| -> DVec3 {
        if number < SIDE * SIDE {
            return DVec3::new((number % SIDE) as f64, (number / SIDE) as f64, 0.0);
        }
        let [side, i] = [(number - SIDE * SIDE) / SIDE, (number - SIDE * SIDE) % SIDE].map(|n| n as f64);
        let end = CELLS as f64;
        let [x, y] = [[i, 0.0], [i, end], [0.0, i], [end, i]][side as usize];
        DVec3::new(x, y, -1.0)
    };
    let mut area = [0.0; 4];
    for three in numbers.chunks_exact(3) {
        let [a, b, c] = [three[0], three[1], three[2]].map(at);
        let out = (b - a).cross(c - a);
        assert!(out.z == 0.0 && out.length() == 1.0, "a triangle that does not stand upright: {three:?}");
        let middle = (a + b + c) * (1.0 / 3.0);
        assert!((middle - DVec3::new(16.0, 16.0, middle.z)).dot(out) == 16.0, "a wall seen from inside: {three:?}");
        area[if out.y != 0.0 { usize::from(out.y > 0.0) } else { 2 + usize::from(out.x > 0.0) }] += 0.5;
    }
    assert_eq!(area, [CELLS as f64; 4]);
}

/// Mountains that are rougher on every finer level and stand somewhere else there: the heights of a tile. What two of one level share is
/// the same for both.
fn hills(tile: Tile) -> Grid {
    rough(tile, 60.0, 1000.0)
}

/// Hills whose levels are not far apart, so that a coarser one is drawn from close by.
fn gentle(tile: Tile) -> Grid {
    rough(tile, 0.0, 100.0)
}

/// So many metres more on each level, and so many up and down from one corner to the next, half as many on each finer level.
fn rough(tile: Tile, by_level: f64, up_and_down: f64) -> Grid {
    let whole = (TILE_CELLS as u32) << tile.level;
    let level = f64::from(tile.level);
    grid(|x, y| {
        let s = tile.at(x as f64 / TILE_CELLS as f64, y as f64 / TILE_CELLS as f64).normalize();
        let slow = 3000.0 + 1200.0 * (9.0 * s.x + 1.0).sin() * (7.0 * s.y).cos() + by_level * level * (30.0 * s.z + level).sin();
        let [x, y] = [tile.x * TILE_CELLS as u32 + x as u32, tile.y * TILE_CELLS as u32 + y as u32];
        // (Nothing on the edge of a face, where another one counts otherwise.)
        if x % whole == 0 || y % whole == 0 {
            return slow;
        }
        let mut some = always_the_same(u64::from(tile.level) << 58 ^ u64::from(tile.face) << 50 ^ u64::from(x) << 25 ^ u64::from(y));
        slow + up_and_down / f64::from(1u32 << (tile.level - 3)) * (some() - 0.5)
    })
}

/// Ground that goes up and down by kilometres from one cell to the next, on every level.
fn cliffs(tile: Tile) -> Grid {
    grid(|x, y| {
        let s = tile.at(x as f64 / TILE_CELLS as f64, y as f64 / TILE_CELLS as f64).normalize();
        let waves = s * (100.0 * f64::from(1u32 << tile.level));
        4500.0 + 1300.0 * (waves.x.sin() + (1.3 * waves.y).sin() + (0.9 * waves.z).cos())
    })
}

/// A globe of mountains, a part of which is there up to level 7: a rectangle of tiles on each of them.
fn mountains() -> (Ground, Surface) {
    globe_of(hills)
}

fn globe_without_a_part(heights: fn(Tile) -> Grid) -> Maker {
    let mut maker = Maker::new(3);
    for (face, y, x) in (0..6).flat_map(|face| (0..8).flat_map(move |y| (0..8).map(move |x| (face, y, x)))) {
        let tile = Tile { level: 3, face, x, y };
        maker.add(tile, &heights(tile));
    }
    maker
}

fn globe_of(heights: fn(Tile) -> Grid) -> (Ground, Surface) {
    let mut maker = globe_without_a_part(heights);
    // (At the lower edge of the face the tiles of another one are beside them.)
    for (level, columns, rows) in [(4, 6..8, 0..2), (5, 13..15, 0..3), (6, 27..29, 0..5), (7, 55..57, 0..9)] {
        for (y, x) in rows.flat_map(|y| columns.clone().map(move |x| (y, x))) {
            let tile = Tile { level, face: 2, x, y };
            maker.add(tile, &heights(tile));
        }
    }
    maker.finish().unwrap()
}

/// How high the surface of a piece is at a place of its own, from 0 to 1, in metres.
fn surface_at(words: &[u32], piece: usize, [x, y]: [f64; 2]) -> f64 {
    let [x, y] = [x, y].map(|at| at * CELLS as f64);
    let [i, j] = [x, y].map(|at| (at as usize).min(CELLS - 1));
    let [x, y] = [x - i as f64, y - j as f64];
    let at = |i: usize, j: usize| (f64::from(told(words, piece * WORDS, number([i as i32, j as i32]))) - f64::from(ZERO)) * STEP;
    let (a, d) = (at(i, j), at(i + 1, j + 1));
    if x > y { a + (at(i + 1, j) - a) * x + (d - at(i + 1, j)) * y } else { a + (d - at(i, j + 1)) * x + (at(i, j + 1) - a) * y }
}

/// Where a direction is on a piece, if it is on it.
fn on(place: &Place, s: DVec3) -> Option<[f64; 2]> {
    let (tile, at) = Tile::seen(s, place.level);
    (tile == Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] }).then_some(at)
}

/// How far from the centre of the Earth the flat triangles of a piece are in a direction, in metres.
fn far_out((ground, surface): &(Ground, Surface), piece: usize, s: DVec3) -> f64 {
    let place = &ground.places[piece];
    let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
    let at = on(place, s).unwrap().map(|at| at * CELLS as f64);
    let [i, j] = at.map(|at| (at as usize).min(CELLS - 1));
    let corner = |i: usize, j: usize| {
        let at = [i, j].map(|at| at as f64 / CELLS as f64);
        metres(tile.at(at[0], at[1]), surface_at(surface.words(), piece, at))
    };
    let (a, d) = (corner(i, j), corner(i + 1, j + 1));
    let c = if at[0] - i as f64 > at[1] - j as f64 { corner(i + 1, j) } else { corner(i, j + 1) };
    let away = (c - a).cross(d - a);
    away.dot(a) / away.dot(metres(s, 0.0).normalize())
}

/// The cells of a piece are flat and the Earth is not: that counts in how far a piece is off what is finer, and in how deep walls go beside a
/// coarser one. Here one is 4 m off in the middle of its cells, which are 10 km wide, and half a metre by its heights.
#[test]
fn a_flat_cell_is_below_the_round_earth() {
    let coarse = Tile { level: 3, face: 1, x: 4, y: 4 };
    let is_between = |at: usize| (8..=24).contains(&(at % CELLS));
    let made = |finer: f64, corners: f64| {
        let mut maker = Maker::new(3);
        maker.add(coarse, &grid(|_, _| 100.0));
        maker.add(coarse.quarter(0), &grid(|x, y| if is_between(x) || is_between(y) { finer } else { corners }));
        let made = maker.finish().unwrap();
        assert_eq!(made.0.pieces(), 16 + 16);
        made
    };
    let mut some = always_the_same(71);
    let own = made(100.75, 100.75);
    let mut worst = 0f64;
    for _ in 0..4000 {
        let s = coarse.at(0.5 * some(), 0.5 * some());
        let mut pieces = own.0.places.iter().enumerate().filter(|(_, place)| on(place, s).is_some()).map(|(i, _)| i);
        let (Some(whole), Some(finer), None) = (pieces.next(), pieces.next(), pieces.next()) else { panic!("two levels") };
        let apart = (far_out(&own, whole, s) - far_out(&own, finer, s)).abs();
        worst = worst.max(apart);
        assert!(apart <= own.0.places[whole].off, "{apart} m apart, and it says {} m", own.0.places[whole].off);
    }
    assert!(worst > 3.0, "{worst}");

    // Walls as deep as two heights differ: 2,900 m, more than a tenth of a cell, which they have at least. (Not at the corners of pieces, where another
    // rule makes them as deep.)
    let own = made(3000.0, 100.0);
    let mut deepest = 0f64;
    for (finer, place) in own.0.places.iter().enumerate().filter(|(_, place)| place.level == 6 && place.has_walls) {
        let tile = Tile { level: 6, face: 1, x: place.at[0], y: place.at[1] };
        let deep = f64::from(own.1.words()[finer * WORDS + WORDS - 1] >> 16) * STEP;
        for n in 0..32 {
            // (In the middle of a coarser cell, a hair to this side of the upper border and to the other one.)
            let along = (f64::from(n) + 0.999) / 32.0;
            let [here, there] = [1.0 - 1e-9, 1.0 + 1e-9].map(|up| tile.at(along, up));
            let Some(other) = own.0.places.iter().position(|place| on(place, there).is_some()) else { continue };
            if own.0.places.iter().skip(other + 1).any(|place| on(place, there).is_some()) {
                continue; // it is as fine there
            }
            let apart = far_out(&own, finer, here) - far_out(&own, other, there);
            deepest = deepest.max(apart);
            assert!(deep > apart, "a wall of {deep} m, and the ground beside it is {apart} m lower");
        }
    }
    assert!(deepest > 2901.0, "{deepest}");
}

/// A mountain that is only on a finer level is seen as far as it can be, over a plain that is as low as the sea.
#[test]
fn a_mountain_of_a_finer_level_is_seen_over_the_horizon() {
    let coarse = Tile { level: 3, face: 1, x: 4, y: 4 };
    let mut maker = Maker::new(3);
    maker.add(coarse, &grid(|_, _| 10.0));
    maker.add(coarse.quarter(0), &grid(|x, y| if (x, y) == (65, 65) { 8000.0 } else { 10.0 }));
    let (ground, _) = maker.finish().unwrap();
    let top = metres(coarse.quarter(0).at(65.0 / 128.0, 65.0 / 128.0), 8000.0);
    let up = to_unit(top).normalize();
    let mut frame = Frame::new();
    // From 100 m above the sea its top is seen from 355 km away: from there is one that is seen, and one that is not.
    // (From one side the plain on its coarser piece is closer than it is, and in sight. From the other one it is not.)
    for (far, is_seen) in [150e3f64, 300e3, 340e3, 500e3].into_iter().flat_map(|far| [far, -far]).map(|far| (far, far.abs() < 350e3)) {
        let turned = up * (far / WGS84_A).cos() + up.cross(DVec3::Z).normalize() * (far / WGS84_A).sin();
        let eye = metres(turned, 100.0);
        let to = top - eye;
        let is_free = ray_ellipsoid(eye, to.normalize()).is_none_or(|(near, _)| near > to.length() || near < 0.0);
        assert_eq!(is_free, is_seen, "{far} m away");
        frame.reset();
        ground.emit(&mut frame, &looking(eye, to, 0.3));
        let is_drawn = frame.pieces().iter().any(|piece| on(&ground.places[piece.push[3] as usize / WORDS], up).is_some());
        assert!(is_drawn || !is_seen, "nothing of a mountain is there {far} m away");
    }
}

/// Feet of walls are under the ground beside them where that falls by more than its cells are wide, on one level and over the edge of a face.
#[test]
fn walls_beside_a_cliff_of_their_own_level() {
    let left = Tile { level: 7, face: 1, x: 127, y: 60 };
    let (beside, _) = left.beside(RIGHT);
    assert_ne!(beside.face, left.face);
    let mut maker = Maker::new(7);
    // A ridge on the edge of the face, and 8 km below it the ground one cell farther. (It ends before the corners of pieces, where walls go as deep as all
    // that is around them.)
    for tile in [left, beside] {
        maker.add(
            tile,
            &grid(|x, y| {
                let s = tile.at(x as f64 / TILE_CELLS as f64, y as f64 / TILE_CELLS as f64);
                let along = if x % TILE_CELLS == 0 { y } else { x } % CELLS;
                if on_the_edge(s, left.face, beside.face) && (8..=24).contains(&along) { 8010.0 } else { 10.0 }
            }),
        );
    }
    let (ground, surface) = maker.finish().unwrap();
    let mut feet = 0;
    for (own, place) in ground.places.iter().enumerate().filter(|(_, place)| place.has_walls) {
        let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
        let deep = f64::from(surface.words()[own * WORDS + WORDS - 1] >> 16) * STEP;
        for (side, n) in (0..4).flat_map(|side| (1..32).map(move |n| (side, f64::from(n) / 32.0))) {
            let way = |out: f64| [[n, -out], [n, 1.0 + out], [-out, n], [1.0 + out, n]][side];
            let foot = way(0.1 / CELLS as f64);
            let foot = tile.at(foot[0], foot[1]);
            let Some((there, at)) = ground.places.iter().enumerate().find_map(|(i, place)| on(place, foot).map(|at| (i, at))) else {
                continue;
            };
            let over = surface_at(surface.words(), there, at) - (surface_at(surface.words(), own, way(0.0)) - deep);
            // (A line of corners has a bend where it goes over the edge of a face, so a foot is a little beside the line that it hangs from: by a tenth of a
            // cell at a corner of the cube, and by 0.0062 of one here. Where the ridge ends that is 50 m of 8 km.)
            assert!(over > -80.0, "a foot is {} m above the ground beside it", -over);
            feet += 1;
        }
    }
    assert!(feet > 200, "{feet}");
}

/// Whether a direction is on the edge between two faces.
fn on_the_edge(s: DVec3, one: u8, other: u8) -> bool {
    let [a, b] = [one, other].map(|face| to_face(face, s).z);
    (a - b).abs() < 1e-9 * a.abs()
}

/// Every place in sight is drawn by one piece, and by one that is off the finest heights there by less than a pixel. If there is room
/// for so many.
#[test]
fn every_place_is_drawn_once_and_as_fine_as_it_is_seen() {
    let (ground, surface) = mountains();
    let mut some = always_the_same(41);
    let mut frame = Frame::new();
    let (mut seen, mut on_level, mut most, mut worst) = (0, [0u32; 10], 0, 0f64);
    let part = Tile { level: 7, face: 2, x: 55, y: 4 };
    // The finest piece at a place.
    let finest = |s: DVec3| ground.places.iter().enumerate().rev().find_map(|(i, place)| on(place, s).map(|at| (i, at))).unwrap();
    for turn in 0..60 {
        let over = part.at(3.0 * some() - 1.0, 9.0 * some() - 4.0);
        let up = 10f64.powf(3.8 + 2.0 * some());
        let eye = metres(over, up);
        let to = metres(part.at(2.0 * some(), 9.0 * some() - 4.0), 3000.0) - eye;
        let mut view = looking(eye, to, 0.3 + 0.7 * some());
        // (On such small pictures there is room, so that nothing is left to be coarser than it has to be.)
        let size = if turn % 2 == 0 { [640, 360] } else { [360, 640] };
        [view.width, view.height] = size;
        frame.reset();
        ground.emit(&mut frame, &view);
        most = most.max(frame.pieces().len());
        assert!(check(&frame.ground, frame.pieces(), surface.words().len()).is_ok());
        let drawn: Vec<usize> = frame.pieces().iter().map(|piece| piece.push[3] as usize / WORDS).collect();
        let tan_y = (0.5 * view.camera.fov_y).tan();
        let pixels = 0.5 * f64::from(size[1]) / tan_y;
        for _ in 0..200 {
            let s = part.at(4.0 * some() - 1.5, 13.0 * some() - 6.0);
            let (own, at) = finest(s);
            let height = surface_at(surface.words(), own, at);
            let to = metres(s, height) - eye;
            let camera = &view.camera;
            let [x, y, w] = [camera.right(), camera.up(), camera.forward()].map(|axis| axis.dot(to));
            if w < NEAR || x.abs() > w * tan_y * f64::from(size[0]) / f64::from(size[1]) || y.abs() > w * tan_y {
                continue;
            }
            if ray_ellipsoid(eye, to.normalize()).is_some_and(|(near, _)| near > 0.0 && near < to.length()) {
                continue;
            }
            seen += 1;
            let there: Vec<(usize, [f64; 2])> = drawn.iter().filter_map(|i| on(&ground.places[*i], s).map(|at| (*i, at))).collect();
            assert_eq!(there.len(), 1, "turn {turn}: so many pieces at a place in sight");
            let (piece, at) = there[0];
            on_level[usize::from(ground.places[piece].level)] += 1;
            let off = (surface_at(surface.words(), piece, at) - height).abs() * pixels / to.length();
            worst = worst.max(off);
            assert!(off <= PIXELS, "turn {turn}: {off} pixels off, from {up} m");
        }
    }
    println!("{seen} places in sight, on the levels {on_level:?}, {most} pieces at most, {worst} pixels off at most");
    assert!(most < MAX_PIECES && seen > 2000 && on_level[5..].iter().all(|count| *count > 20), "{seen} {on_level:?} {most}");
}

/// All that is drawn in the place of a piece is in its ball, also what is finer there: what is beside the ball is in no picture. And
/// what of the ball is closest to the viewer says how fine it has to be, not its middle.
#[test]
fn a_ball_has_all_that_is_in_the_place_of_a_piece() {
    // Low land, on which only a finer level knows of peaks.
    let mut maker = Maker::new(3);
    let land = Tile { level: 3, face: 1, x: 3, y: 4 };
    maker.add(land, &grid(|_, _| 100.0));
    maker.add(Tile { level: 4, x: 6, y: 8, ..land }, &grid(|x, y| if (x % 32, y % 32) == (0, 0) { 8000.0 } else { 100.0 }));
    let peaks = maker.finish().unwrap();
    let mut some = always_the_same(53);
    for (ground, surface) in [mountains(), peaks] {
        let mut seen = 0;
        for (i, place) in ground.places.iter().enumerate().filter(|(_, place)| place.level > 5) {
            let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
            // It, and all that it is in the place of.
            let above: Vec<&Place> = (5..=place.level)
                .map(|up| (up, place.at.map(|at| at >> (place.level - up))))
                .map(|(up, at)| ground.places.iter().find(|one| (one.level, one.face, one.at) == (up, place.face, at)).unwrap())
                .collect();
            for number in 0..SIDE * SIDE {
                let [x, y] = [number % SIDE, number / SIDE].map(|at| at as f64 / CELLS as f64);
                let height = surface_at(surface.words(), i, [x, y]);
                let s = tile.at(x, y);
                let corner = metres(s, height);
                for one in &above {
                    assert!((corner - one.middle).length() <= one.reach && height <= one.highest, "{height} m, above level {}", one.level);
                }
                if number % 97 == 0 {
                    let eye = corner + metres(s, 0.0).normalize() * 10f64.powf(2.0 + 3.0 * some());
                    let lens = Lens::of(&looking(eye, eye * -1.0, 1.0)).unwrap();
                    for one in &above {
                        let least = lens.pixels * one.off / (corner - eye).length();
                        assert!(lens.off(one) >= least * (1.0 - 1e-9), "{} pixels off, not {least}", lens.off(one));
                        seen += u32::from(one.off > 0.0);
                    }
                }
            }
        }
        assert!(seen >= 16 * 12, "{seen}");
    }
}

/// Walls are in the ball of their piece as well, with their feet, which stand outside of it. (What is under the ellipsoid is not seen.)
#[test]
fn a_ball_has_the_walls_of_its_piece() {
    for (ground, surface) in [mountains(), globe_of(cliffs), two_files()] {
        let mut feet = 0;
        for (piece, place) in ground.places.iter().enumerate().filter(|(_, place)| place.has_walls) {
            for corner in place.corners(&surface, piece, DVec3::ZERO) {
                let away = (corner - place.middle).length();
                if away > place.reach {
                    let height = ecef_to_geodetic(corner).height;
                    assert!(height < 0.0, "{} m outside of {} m, and {height} m high, {place:?}", away - place.reach, place.reach);
                }
                feet += 1;
            }
        }
        assert!(feet > 100_000, "{feet}");
    }
}

/// How high above the sea somebody stands makes no difference to how fine the ground around them can be: hills at 3,300 m take as many pieces as the same hills at 300 m. (Balls that
/// began at the ellipsoid were as large as the plateau is high. So a view had all that is around it in it, twice as many pieces in all, and was coarser for that.)
#[test]
fn ground_far_above_the_sea_takes_no_more_pieces() {
    let at = Tile { level: 15, face: 1, x: 16_000, y: 18_000 };
    // Hills of the same shape on each level around one place, half as high on each finer one.
    let hills = |base: f64| {
        let mut maker = Maker::new(6);
        for level in 6..=FINEST {
            let [x, y] = [at.x, at.y].map(|at| at >> (FINEST - level));
            for (x, y) in (y - 1..=y + 1).flat_map(|y| (x - 1..=x + 1).map(move |x| (x, y))) {
                let tile = Tile { level, face: at.face, x, y };
                let high = 0.02 * 2.0 * WGS84_A / f64::from((TILE_CELLS as u32) << level);
                let up = |x: usize, y: usize| base + high * f64::from((x as i32 * 5 + y as i32 * 11) % 17 - 8);
                maker.add(tile, &grid(up));
            }
        }
        maker.finish().unwrap()
    };
    let [low, high] = [300.0, 3300.0].map(hills);
    assert_eq!(low.0.pieces(), high.0.pieces());
    let mut some = always_the_same(61);
    let mut sums = [0; 2];
    for _ in 0..40 {
        let place = [some(), some()];
        let around = some() * 6.3;
        let counts = [&low, &high].map(|(ground, surface)| {
            let foot = metres(at.at(place[0], place[1]), 0.0);
            let up = foot.normalize();
            let eye = foot + up * (ground.highest(surface, foot, 1.0) + 2.0);
            let aside = up.cross(DVec3::new(0.0, 0.0, 1.0)).normalize();
            let ahead = aside * around.cos() + up.cross(aside) * around.sin() - up * 0.2;
            let lens = Lens::of(&looking(eye, ahead, 0.8)).unwrap();
            let mut count = 0;
            // (From up there the horizon is farther away, and more of the coarsest pieces are before it.)
            ground.choose(&lens, PIXELS, &mut |_, place| count += u32::from(place.level > 9));
            count
        });
        sums = [sums[0] + counts[0], sums[1] + counts[1]];
    }
    println!("{sums:?} pieces in 40 views, 300 m and 3,300 m above the sea");
    assert!(sums[0] > 40 * 100 && sums[0].abs_diff(sums[1]) < sums[0] / 100, "{sums:?}");
}

/// Where two pieces meet that do not have the same heights a wall reaches from the higher one to the lower one, whichever of them is
/// drawn finer. That is so on the edge of a face of the cube, too.
#[test]
fn no_gap_is_between_two_levels() {
    let (ground, surface) = mountains();
    let mut some = always_the_same(43);
    let mut frame = Frame::new();
    let part = Tile { level: 7, face: 2, x: 55, y: 4 };
    let (mut met, mut over_an_edge, mut widest) = (0, 0, 0f64);
    for _ in 0..40 {
        let eye = metres(part.at(3.0 * some() - 1.0, 9.0 * some() - 4.5), 10f64.powf(3.8 + 1.5 * some()));
        let view = looking(eye, eye * -1.0, 1.9);
        frame.reset();
        ground.emit(&mut frame, &view);
        let drawn: Vec<(usize, bool)> = frame.pieces().iter().map(|piece| (piece.push[3] as usize / WORDS, piece.has_walls)).collect();
        for (own, own_walls) in &drawn {
            let place = &ground.places[*own];
            let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
            for side in 0..4 {
                let along = some();
                // A little to this side of the border and to the other one.
                let way = |out: f64| match side {
                    0 => [along, -out],
                    1 => [along, 1.0 + out],
                    2 => [-out, along],
                    _ => [1.0 + out, along],
                };
                let [here, there] = [way(-1e-7), way(1e-7)].map(|[x, y]| tile.at(x, y));
                let Some((other, other_walls, at)) =
                    drawn.iter().find_map(|(i, walls)| on(&ground.places[*i], there).map(|at| (*i, *walls, at)))
                else {
                    continue;
                };
                let heights = [surface_at(surface.words(), *own, on(place, here).unwrap()), surface_at(surface.words(), other, at)];
                let apart = (heights[0] - heights[1]).abs();
                if ground.places[other].level == place.level {
                    // (The heights are a step along the border away from each other, a ten millionth of a piece.)
                    assert!(apart < 0.01, "neighbours of one level are {apart} m apart");
                    continue;
                }
                met += 1;
                over_an_edge += u32::from(ground.places[other].face != place.face);
                widest = widest.max(apart);
                let (higher, has_walls) = if heights[0] > heights[1] { (*own, *own_walls) } else { (other, other_walls) };
                let deep = f64::from(surface.words()[higher * WORDS + WORDS - 1] >> 16) * STEP;
                assert!(apart < 0.01 || has_walls && deep > apart, "a gap of {apart} m, and a wall of {deep} m, {has_walls}");
            }
        }
    }
    println!("{met} places where two levels meet, {over_an_edge} on the edge of a face, up to {widest} m apart");
    assert!(met > 1000 && over_an_edge > 20 && widest > 100.0, "{met} {over_an_edge} {widest}");
}

/// The mountains with a second part to the right of the first one and over the edge of the face, out of another file: there the ground is up to kilometres higher or lower,
/// on the border of the two as well.
fn two_files() -> (Ground, Surface) {
    let mut maker = globe_without_a_part(hills);
    for (level, columns, more, rows) in [(4, 6..8, 10, 0..2), (5, 13..15, 19, 0..3), (6, 27..29, 33, 0..5), (7, 55..57, 61, 0..9)] {
        for (y, x) in rows.flat_map(|y| (columns.start..more).map(move |x| (y, x))) {
            let tile = Tile { level, face: 2, x, y };
            let other = |tile: Tile| rough(tile, -200.0, 1000.0);
            maker.add(tile, &if columns.contains(&x) { hills(tile) } else { other(tile) });
            if y == 0 {
                let (over_the_edge, _) = tile.beside(SIDES[0]);
                assert_ne!(over_the_edge.face, 2);
                maker.add(over_the_edge, &other(over_the_edge));
            }
        }
    }
    maker.finish().unwrap()
}

/// Two files with ground for places beside each other need not say the same about their border. What is apart there is closed by a wall from the higher one to the
/// lower one, between two pieces of one level as well as between two levels, and its feet are under the ground.
#[test]
fn no_gap_is_between_two_files() {
    let globe = two_files();
    walls_of(&globe);
    let (ground, surface) = &globe;
    let mut some = always_the_same(46);
    let mut frame = Frame::new();
    let mut met = [0; 3];
    for _ in 0..60 {
        let eye = Tile { level: 7, face: 2, x: 57, y: 2 }.at(5.0 * some() - 2.5, 5.0 * some() - 4.0);
        let eye = metres(eye, 10f64.powf(3.9 + 1.6 * some()));
        frame.reset();
        ground.emit(&mut frame, &looking(eye, eye * -1.0, 1.9));
        let drawn: Vec<(usize, bool)> = frame.pieces().iter().map(|piece| (piece.push[3] as usize / WORDS, piece.has_walls)).collect();
        for (own, place) in drawn.iter().map(|(own, _)| (*own, &ground.places[*own])) {
            let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
            for (side, along) in (0..4).map(|side| (side, some())) {
                let way = |out: f64| [[along, -out], [along, 1.0 + out], [-out, along], [1.0 + out, along]][side];
                let there = tile.at(way(1e-7)[0], way(1e-7)[1]);
                let beside = drawn.iter().find_map(|(i, _)| on(&ground.places[*i], there).map(|at| (*i, at)));
                let Some((other, at)) = beside else { continue };
                let heights = [surface_at(surface.words(), own, way(0.0)), surface_at(surface.words(), other, at)];
                let apart = (heights[0] - heights[1]).abs();
                if apart < 1.0 {
                    continue;
                }
                let higher = if heights[0] > heights[1] { own } else { other };
                let deep = f64::from(surface.words()[higher * WORDS + WORDS - 1] >> 16) * STEP;
                assert!(ground.places[higher].has_walls && deep > apart, "a gap of {apart} m, and a wall of {deep} m, {place:?}");
                let [same_level, same_face] = [ground.places[other].level == place.level, ground.places[other].face == place.face];
                met[if !same_level { 2 } else { usize::from(!same_face) }] += 1;
            }
        }
    }
    // How steep it is on that border is told by the ground beyond, and not by how far that is below.
    let told = |piece: usize, x: i32, y: i32| told(surface.words(), piece * WORDS, number([x, y]));
    let mut steep = 0;
    for (left, place) in ground.places.iter().enumerate() {
        let is_right = |other: &Place| (other.level, other.face, other.at) == (place.level, place.face, [place.at[0] + 1, place.at[1]]);
        let Some(right) = ground.places.iter().position(is_right) else { continue };
        for y in 0..=CELLS as i32 {
            let far = CELLS as i32;
            if told(left, far, y) != told(right, 0, y) {
                assert_eq!(told(left, far + 1, y) - told(left, far, y), told(right, 1, y) - told(right, 0, y));
                steep += 1;
            }
        }
    }
    assert!(steep > 100, "{steep}");
    println!(
        "places where the ground is apart: {} on one level, {} of them over the edge of a face, {} between two levels",
        met[0] + met[1],
        met[1],
        met[2]
    );
    assert!(met.iter().all(|met| *met > 100), "{met:?}");
}

/// Over the edge of a face another file may have other heights as well, and there a border can be counted from its other end. Here each of the two has rocks on it that the other one does not
/// have, and what is a quarter from one end for the one is a quarter from the other end for the other one.
#[test]
fn no_gap_is_between_two_files_over_the_edge_of_a_face() {
    let mut met = 0;
    for (face, (x, y, side)) in
        (0..FACES).flat_map(|face| [(127, 60, RIGHT), (0, 60, LEFT), (60, 127, ABOVE), (60, 0, BELOW)].map(|at| (face, at)))
    {
        let one = Tile { level: 7, face, x, y };
        let (other, back) = one.beside(side);
        assert_ne!(one.face, other.face);
        // So many cells along the border of the first tile a place on it is, whichever tile it is a corner of.
        let along = |s: DVec3| {
            let q = to_face(face, s);
            let at = if [LEFT, RIGHT].contains(&side) { q.y } else { q.x } / q.z;
            (((at + 1.0) * 64.0 - 60.0) * TILE_CELLS as f64).round() as usize
        };
        let mut maker = Maker::new(7);
        for (tile, side, rock) in [(one, side, CELLS / 4), (other, back, CELLS - CELLS / 4)] {
            maker.add(
                tile,
                &grid(|x, y| {
                    let [x, y] = [x, y].map(|at| at as f64 / TILE_CELLS as f64);
                    let border = match side {
                        BELOW => tile.at(x, 0.0),
                        ABOVE => tile.at(x, 1.0),
                        LEFT => tile.at(0.0, y),
                        _ => tile.at(1.0, y),
                    };
                    if along(border) % CELLS == rock { 610.0 } else { 10.0 }
                }),
            );
        }
        let (ground, surface) = maker.finish().unwrap();
        let on_the_border = |place: &&Place| place.at[0] / PIECES as u32 == one.x && place.at[1] / PIECES as u32 == one.y;
        for place in ground.places.iter().filter(|place| place.face == face).filter(on_the_border) {
            let own = ground.places.iter().position(|one| (one.face, one.at) == (place.face, place.at)).unwrap();
            let tile = Tile { level: place.level, face, x: place.at[0], y: place.at[1] };
            for n in 1..CELLS {
                let n = n as f64 / CELLS as f64;
                let way = |out: f64| match side {
                    BELOW => [n, -out],
                    ABOVE => [n, 1.0 + out],
                    LEFT => [-out, n],
                    _ => [1.0 + out, n],
                };
                let there = tile.at(way(1e-7)[0], way(1e-7)[1]);
                let beside = ground.places.iter().enumerate().find_map(|(i, place)| on(place, there).map(|at| (i, at)));
                let Some((beside, at)) = beside.filter(|(i, _)| ground.places[*i].face == other.face) else { continue };
                let heights = [surface_at(surface.words(), own, way(0.0)), surface_at(surface.words(), beside, at)];
                let apart = (heights[0] - heights[1]).abs();
                if apart > 1.0 {
                    let higher = if heights[0] > heights[1] { own } else { beside };
                    let deep = f64::from(surface.words()[higher * WORDS + WORDS - 1] >> 16) * STEP;
                    assert!(deep > apart, "a gap of {apart} m, and a wall of {deep} m, {place:?}");
                    met += 1;
                }
            }
        }
    }
    // Two rocks for each piece on 24 edges of tiles.
    assert_eq!(met, 24 * PIECES * 2);
}

/// A wall ends under the ground beside it, whatever level that is of: nobody sees its feet, and nothing behind it is hidden by them. That
/// is so for all pieces that have walls, and those on the edge of a face do, whatever is beside them.
#[test]
fn walls_have_their_feet_under_the_ground() {
    walls_of(&mountains());
    walls_of(&globe_of(cliffs));
}

fn walls_of((ground, surface): &(Ground, Surface)) {
    let mut some = always_the_same(44);
    let mut frame = Frame::new();
    let part = Tile { level: 7, face: 2, x: 55, y: 4 };
    let mut met = [0; 4];
    let mut least = f64::MAX;
    for _ in 0..40 {
        let eye = metres(part.at(3.0 * some() - 1.0, 9.0 * some() - 4.5), 10f64.powf(3.8 + 1.5 * some()));
        frame.reset();
        ground.emit(&mut frame, &looking(eye, eye * -1.0, 1.9));
        let drawn: Vec<(usize, bool)> = frame.pieces().iter().map(|piece| (piece.push[3] as usize / WORDS, piece.has_walls)).collect();
        for (own, has_walls) in &drawn {
            let place = &ground.places[*own];
            let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
            for side in 0..4 {
                let along = some();
                let way = |out: f64| [[along, -out], [along, 1.0 + out], [-out, along], [1.0 + out, along]][side];
                let [there, beyond] = [1e-7, 0.1 / CELLS as f64].map(|out| tile.at(way(out)[0], way(out)[1]));
                let is_beside = |s: DVec3| drawn.iter().find_map(|(i, _)| on(&ground.places[*i], s).map(|at| (*i, at)));
                let (Some((other, _)), Some((there, at))) = (is_beside(there), is_beside(beyond)) else { continue };
                let (level, face) = (ground.places[other].level, ground.places[other].face);
                assert!(*has_walls || (level, face) == (place.level, place.face), "no wall beside {:?}", ground.places[other]);
                if !has_walls {
                    continue;
                }
                let deep = f64::from(surface.words()[own * WORDS + WORDS - 1] >> 16) * STEP;
                assert!(deep * 1.01 > 0.1 * 2.0 * WGS84_A / f64::from((CELLS as u32) << place.level), "a wall like a line, {deep} m deep");
                let top = surface_at(surface.words(), *own, way(0.0));
                let over = surface_at(surface.words(), there, at) - (top - deep);
                least = least.min(over);
                assert!(over > 0.0, "a foot is {} m above the ground beside it, of {place:?} beside {:?}", -over, ground.places[other]);
                let kind = if face != place.face { 3 } else { 1 + level.cmp(&place.level) as i32 };
                met[kind as usize] += 1;
            }
        }
    }
    // Under a corner of a piece they are outside both ways.
    let mut corners = 0;
    for (own, place) in ground.places.iter().enumerate().filter(|(_, place)| place.has_walls) {
        let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
        let deep = f64::from(surface.words()[own * WORDS + WORDS - 1] >> 16) * STEP;
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let out = |at: f64| if at == 0.0 { -0.1 / CELLS as f64 } else { 1.0 + 0.1 / CELLS as f64 };
            let foot = tile.at(out(x), out(y));
            let top = surface_at(surface.words(), own, [x, y]);
            // (Of the finest level there and of all others: which one is drawn there depends on the picture.)
            for (there, at) in ground.places.iter().enumerate().filter_map(|(i, place)| on(place, foot).map(|at| (i, at))) {
                let over = surface_at(surface.words(), there, at) - (top - deep);
                assert!(over > 0.0, "the foot under a corner is {} m above the ground there, of {place:?}", -over);
                corners += 1;
            }
        }
    }
    assert!(corners > 1000, "{corners}");
    println!("beside a coarser, the same, a finer level, beyond the edge of a face: {met:?}; {least} m below the ground at least");
    assert!(met.iter().all(|met| *met > 100), "{met:?}");
}

/// The foot of a wall is below its top and a tenth of a cell farther out, in 32 bits as well.
#[test]
fn walls_go_straight_down() {
    let (ground, surface) = mountains();
    let mut frame = Frame::new();
    let part = Tile { level: 7, face: 2, x: 55, y: 1 };
    let eye = metres(part.at(0.3, 0.2), 9000.0);
    let view = looking(eye, metres(part.at(1.0, 3.0), 3000.0) - eye, 1.0);
    ground.emit(&mut frame, &view);
    let mut feet = 0;
    for piece in frame.pieces().iter().filter(|piece| piece.has_walls) {
        let place = &ground.places[piece.push[3] as usize / WORDS];
        let deep = f64::from(surface.words()[piece.push[3] as usize + WORDS - 1] >> 16) * STEP;
        assert!(deep > 0.0);
        let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
        for i in 0..4 * SIDE {
            let (side, i) = (i / SIDE, i % SIDE);
            let at = [[i, 0], [i, CELLS], [0, i], [CELLS, i]][side].map(|at| at as f64 / CELLS as f64);
            let height = surface_at(surface.words(), piece.push[3] as usize / WORDS, at) - deep;
            let out = 0.1 / CELLS as f64;
            // (Under a corner of the piece both ways, for each of the two walls that meet there.)
            let [x, y] = at.map(|at| {
                if at == 0.0 {
                    -out
                } else if at == 1.0 {
                    1.0 + out
                } else {
                    at
                }
            });
            let foot = metres(tile.at(x, y), height) - eye;
            let camera = &view.camera;
            let ahead = camera.forward().dot(foot);
            if ahead < 1.0 {
                continue;
            }
            let number = SIDE * SIDE + side * SIDE + i;
            let [x, y, _, w] = corner(&frame.ground.push[piece.face as usize], piece, surface.words(), number).map(f64::from);
            let tan = [0.5f64.tan() * 1600.0 / 900.0, 0.5f64.tan()];
            let off = [x * tan[0] - camera.right().dot(foot) / WGS84_A, y * tan[1] + camera.up().dot(foot) / WGS84_A, w - ahead / WGS84_A];
            let off = off.iter().map(|off| off * off).sum::<f64>().sqrt() * WGS84_A / foot.length();
            assert!(off < 1e-4, "a foot is {off} of its distance beside its place");
            feet += 1;
        }
    }
    assert!(feet > 1000, "{feet}");
}

/// The heights of a piece, and how high the ground is one cell beyond its borders: what is beside it on the same face has that very
/// height, so that both say the same of how steep the ground is where they touch. Beyond the edge of a face, or where only something coarser is
/// beside it, it is as much higher than the border as what is there is higher than itself at the border.
#[test]
fn a_piece_knows_how_high_it_is_beyond_its_borders() {
    let (ground, surface) = mountains();
    let find = |level: u8, face: u8, at: [i64; 2]| {
        ground.places.iter().position(|place| (place.level, place.face) == (level, face) && place.at.map(i64::from) == at)
    };
    let height = |piece: usize, at: [i32; 2]| f64::from(told(surface.words(), piece * WORDS, number(at))) - f64::from(ZERO);
    let last = CELLS as i32;
    let (mut same, mut coarser, mut over_an_edge) = (0, 0, 0);
    for (i, place) in ground.places.iter().enumerate() {
        let of = |[x, y]: [i32; 2]| {
            let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
            tile.at(f64::from(x) / CELLS as f64, f64::from(y) / CELLS as f64)
        };
        for (n, [dx, dy]) in (0..=last).flat_map(|n| [[0, -1], [0, 1], [-1, 0], [1, 0]].map(|way| (n, way))) {
            let border = if dx == 0 { [n, (dy + 1) / 2 * last] } else { [(dx + 1) / 2 * last, n] };
            let beyond = [border[0] + dx, border[1] + dy];
            let side = 1i64 << place.level;
            let beside = [i64::from(place.at[0]) + i64::from(dx), i64::from(place.at[1]) + i64::from(dy)];
            let is_on_the_face = beside.iter().all(|at| (0..side).contains(at));
            if let Some(beside) = find(place.level, place.face, beside).filter(|_| is_on_the_face) {
                assert_eq!(height(i, beyond), height(beside, [beyond[0] - dx * last, beyond[1] - dy * last]), "{place:?} {beyond:?}");
                assert_eq!(height(i, border), height(beside, [border[0] - dx * last, border[1] - dy * last]), "{place:?} {border:?}");
                same += 1;
                continue;
            }
            let there = (0..=place.level).rev().find_map(|level| {
                let (tile, at) = Tile::seen(of(beyond), level);
                Some((find(level, tile.face, [tile.x, tile.y].map(i64::from))?, at))
            });
            let Some((there, at)) = there else { continue };
            // (Its border is on this one's as well, and what is beside it is on it, or as good as.)
            let place_there = &ground.places[there];
            let own = Tile { level: place_there.level, face: place_there.face, x: place_there.at[0], y: place_there.at[1] };
            let q = atlas_geo::cube::to_face(own.face, of(border));
            let along = f64::from(1u32 << own.level);
            let edge =
                [(q.x / q.z, own.x), (q.y / q.z, own.y)].map(|(q, from)| ((q + 1.0) * 0.5 * along - f64::from(from)).clamp(0.0, 1.0));
            let more = (surface_at(surface.words(), there, at) - surface_at(surface.words(), there, edge)) / STEP;
            let off = height(i, beyond) - height(i, border) - more;
            assert!(off.abs() < 0.51, "{place:?} {beyond:?}: {off} steps beside {place_there:?}");
            *(if place_there.level < place.level { &mut coarser } else { &mut over_an_edge }) += 1;
        }
    }
    println!("{same} beside one of the same level, {coarser} beside a coarser one, {over_an_edge} beyond the edge of a face");
    assert!(same > 10_000 && coarser > 1000 && over_an_edge > 1000);
}

/// Which way is away from the ground at a corner: across the way from the corner on its left to that on its right, and across the one from
/// below to above. In 32 bits, for a viewer among the mountains, and for the foot of a wall as for its top.
#[test]
fn a_corner_knows_how_steep_the_ground_is() {
    let (ground, surface) = mountains();
    let (mut worst, mut worst_foot, mut corners, mut steepest) = (0f64, 0f64, 0, 1f64);
    for heading in 0..4 {
        let mut frame = Frame::new();
        let part = Tile { level: 7, face: 2, x: 55, y: 1 };
        let eye = metres(part.at(0.3, 0.2), 6000.0);
        let turned = f64::from(heading) * TAU / 4.0;
        let view = looking(eye, metres(part.at(0.3 + 3.0 * turned.cos(), 0.2 + 3.0 * turned.sin()), 3000.0) - eye, 1.0);
        ground.emit(&mut frame, &view);
        for piece in frame.pieces() {
            let first = piece.push[3] as usize;
            let place = &ground.places[first / WORDS];
            let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
            let at = |[x, y]: [i32; 2]| {
                let height = (f64::from(told(surface.words(), first, number([x, y]))) - f64::from(ZERO)) * STEP;
                metres(tile.at(f64::from(x) / CELLS as f64, f64::from(y) / CELLS as f64), height)
            };
            let last = CELLS as i32;
            for number in 0..SIDE * (SIDE + 4) {
                let (n, row) = ((number % SIDE) as i32, (number / SIDE) as i32);
                let [x, y] = if row <= last { [n, row] } else { [[n, 0], [n, last], [0, n], [last, n]][(row - last - 1) as usize] };
                let truth = (at([x + 1, y]) - at([x - 1, y])).cross(at([x, y + 1]) - at([x, y - 1])).normalize();
                let way = corner_and_way(&frame.ground.push[piece.face as usize], piece, surface.words(), number).1.map(f64::from);
                let camera = &view.camera;
                let way = (camera.right() * way[0] - camera.up() * way[1] + camera.forward() * way[2]).normalize();
                let worst = if row <= last { &mut worst } else { &mut worst_foot };
                *worst = worst.max(way.cross(truth).length());
                assert!(way.dot(truth) > 0.0);
                steepest = steepest.min(truth.dot(at([x, y]).normalize()));
                corners += 1;
            }
        }
    }
    println!(
        "{corners} corners, {worst:.5} off at most, {worst_foot:.5} at feet, and the steepest is {:.0} degrees steep",
        steepest.acos().to_degrees()
    );
    // (These mountains are gentle. How steep ones look is held against 64 bits in tests/e2e/tests/ground.rs.)
    // (A foot stands a tenth of a cell outside, both ways under a corner. On the way there the Earth turns by 2e-4 where cells are 12.5 km wide.)
    assert!(worst < 2e-4 && worst_foot < 3e-4 && corners > 100_000 && steepest < 0.995, "{worst} {worst_foot} {corners} {steepest}");
}

/// Finer heights that say nothing new take no room, and those without the piece that they are a quarter of are left out.
#[test]
fn what_makes_no_difference_is_left_out() {
    let slope = |tile: Tile, bump: f64| {
        let cell = 1usize << (5 - tile.level);
        grid(move |x, y| {
            let [x, y] = [(tile.x, x), (tile.y, y)].map(|(tile, at)| (tile as usize * TILE_CELLS + at) * cell);
            (x + 2 * y) as f64 + if (x, y) == (2601, 2301) { bump } else { 0.0 }
        })
    };
    let made = |bump: f64, without: u32| {
        let coarse = Tile { level: 3, face: 1, x: 5, y: 4 };
        let mut maker = Maker::new(3);
        maker.add(coarse, &slope(coarse, 0.0));
        for tile in [0, 1, 2, 3].map(|quarter| coarse.quarter(quarter)) {
            maker.add(tile, &slope(tile, 0.0));
            for finer in [0, 1, 2, 3].map(|quarter| tile.quarter(quarter)).into_iter().filter(|finer| finer.number() as u32 % 16 != without)
            {
                maker.add(finer, &slope(finer, bump));
            }
        }
        maker.finish().unwrap().0
    };
    // 16 pieces a tile. With a bump of 8 m on the last level the one that it is on is there, and with it the other three that are in
    // the place of the same one. So it is on the level before.
    assert_eq!(made(0.0, 99).pieces(), 16);
    assert_eq!(made(8.0, 99).pieces(), 16 + 4 + 4);
    let holes: Vec<usize> = (0..16).map(|without| made(8.0, without).pieces()).collect();
    assert_eq!(holes.iter().filter(|pieces| **pieces == 16).count(), 1, "{holes:?}");
    assert_eq!(holes.iter().filter(|pieces| **pieces == 24).count(), 15, "{holes:?}");
}

/// However much there is to see, a frame has room for it: then some of it is coarser, and nothing is missing.
#[test]
fn too_much_to_see_is_drawn_coarser() {
    let mut maker = Maker::new(3);
    let mut add = |tile: Tile| maker.add(tile, &hills(tile));
    add(Tile { level: 3, face: 0, x: 3, y: 3 });
    // The lower left quarter of that, on every level.
    for (level, n) in [(4, 1u32), (5, 2), (6, 4), (7, 8)] {
        for (y, x) in (0..n).flat_map(|y| (0..n).map(move |x| (y, x))) {
            add(Tile { level, face: 0, x: 6 * n + x, y: 6 * n + y });
        }
    }
    let (ground, _) = maker.finish().unwrap();
    assert_eq!(ground.pieces(), 16 * (1 + 1 + 4 + 16 + 64));
    let eye = metres(Tile { level: 3, face: 0, x: 3, y: 3 }.at(0.5, 0.5), 1.6e6);
    let mut view = looking(eye, eye * -1.0, 1.2);
    let mut frame = Frame::new();
    let mut before = 0;
    // From a picture in which nobody sees more than the coarsest pieces to one with pixels of two metres.
    for height in [90, 9000, 90_000, 900_000] {
        (view.width, view.height) = (height / 9 * 16, height);
        frame.reset();
        ground.emit(&mut frame, &view);
        let pieces = frame.pieces().len();
        println!("{pieces} pieces of {} in a picture {height} pixels high", ground.pieces());
        // All of the tile is there: 4 x 4 pieces of its own, each as wide as 16 of the finest ones.
        let area: f64 = frame.pieces().iter().map(|piece| f64::from(f32::from_bits(piece.push[2])).powi(2)).sum();
        assert_eq!(area, 16.0 * 256.0);
        assert!(pieces >= before);
        before = pieces;
    }
    // (All of the finest ones would be 1,036 with the twelve that have no finer ones.)
    assert!((500..=MAX_PIECES).contains(&before), "{before}");
}

/// What is higher than 0 is land, by however little, and what is not is water. That is said before anything is rounded.
#[test]
fn land_is_land_however_low() {
    let tile = Tile { level: 7, face: 1, x: 40, y: 50 };
    // From a metre under the ellipsoid to a metre above it, in the smallest parts that a file can tell.
    let height = |x: usize, y: usize| ((x + SIDE * y) % 129) as f64 / f64::from(METRE) - 1.0;
    let mut maker = Maker::new(7);
    maker.add(tile, &grid(height));
    let (ground, surface) = maker.finish().unwrap();
    let mut land = 0;
    for (piece, place) in ground.places.iter().enumerate() {
        let [left, below] = [place.at[0], place.at[1]].map(|at| at as usize % PIECES * CELLS);
        for number in 0..SIDE * SIDE {
            let [x, y] = [number % SIDE, number / SIDE];
            let told = surface_at(surface.words(), piece, [x, y].map(|at| at as f64 / CELLS as f64));
            let truth = height(left + x, below + y);
            assert_eq!(told > 0.0, truth > 0.0, "{truth} m, and drawn at {told} m");
            land += u32::from(truth > 0.0);
        }
    }
    assert!((8000..9000).contains(&land), "{land}");
}

/// Land that is no higher than a metre is land everywhere, though its cells are flat and the Earth is not. And water stays water.
#[test]
fn low_land_is_not_under_water() {
    for level in [3, 5, 8] {
        let tile = Tile { level, face: 2, x: 1 << (level - 1), y: 1 << (level - 1) };
        // (Land on the right half.)
        let mut maker = Maker::new(level);
        maker.add(tile, &grid(|x, _| if x >= 64 { 1.0 } else { -1.0 }));
        let (ground, surface) = maker.finish().unwrap();
        assert_eq!(ground.pieces(), 12, "one of its four columns of pieces has only water");
        let mut lowest = f64::MAX;
        for (i, place) in ground.places.iter().enumerate() {
            let of = Tile { level: level + 2, face: place.face, x: place.at[0], y: place.at[1] };
            for cell in 0..CELLS * CELLS {
                let [x, y] = [cell % CELLS, cell / CELLS];
                if (place.at[0] as usize % PIECES) * CELLS + x < 64 {
                    continue;
                }
                // The longest side of both triangles is where they are deepest.
                let at = |x: usize, y: usize| {
                    let [x, y] = [x, y].map(|at| at as f64 / CELLS as f64);
                    metres(of.at(x, y), surface_at(surface.words(), i, [x, y]))
                };
                let middle = (at(x, y) + at(x + 1, y + 1)) * 0.5;
                lowest = lowest.min((to_unit(middle).length() - 1.0) * WGS84_A);
            }
        }
        println!("level {level}: the lowest land is at {lowest} m");
        assert!((0.0..1.5).contains(&lowest), "level {level}: {lowest} m");
    }
}

/// The ground as a camera has it whose pictures have so many pixels.
struct Drawn<'a>(&'a (Ground, Surface), [u32; 2]);

impl Drawn<'_> {
    fn view(&self, camera: Camera) -> View {
        View { camera, width: self.1[0], height: self.1[1], ..looking(DVec3::X * 7e6, -DVec3::X, 1.0) }
    }
}

impl atlas_camera::Ground for Drawn<'_> {
    fn seen(&self, camera: &Camera, direction: DVec3) -> f64 {
        self.0.0.seen(&self.0.1, &self.view(*camera), direction)
    }

    fn under(&self, camera: &Camera) -> Option<f64> {
        Some(self.0.0.highest(&self.0.1, camera.pos, 2.0))
    }
}

/// What a GPU shows of a frame in some directions, worked out from what it is given: how far away the closest triangle is that turns its upper side
/// to the viewer, in metres. The corners are where the program has them, in 32 bits.
fn shown(ground: &Ground, frame: &Frame, words: &[u32], view: &View, ways: &[DVec3]) -> Vec<Option<f64>> {
    let camera = &view.camera;
    let tan_y = (0.5 * camera.fov_y).tan();
    let tan_x = tan_y * f64::from(view.width) / f64::from(view.height);
    // To the right, down and ahead, as the corners are.
    let ways: Vec<DVec3> =
        ways.iter().map(|way| DVec3::new(camera.right().dot(*way), -camera.up().dot(*way), camera.forward().dot(*way))).collect();
    let mut nearest = vec![f64::MAX; ways.len()];
    let numbers: Vec<usize> = numbers().map(usize::from).collect();
    for piece in frame.pieces() {
        let place = &ground.places[piece.push[3] as usize / WORDS];
        let to = place.middle - camera.pos;
        let to = DVec3::new(camera.right().dot(to), -camera.up().dot(to), camera.forward().dot(to));
        if ways.iter().all(|way| to.cross(*way).length() > 1.1 * place.reach) {
            continue;
        }
        let corners: Vec<DVec3> = (0..SIDE * SIDE + 4 * SIDE)
            .map(|number| corner(&frame.ground.push[piece.face as usize], piece, words, number).map(f64::from))
            .map(|[x, y, _, w]| DVec3::new(x * tan_x, y * tan_y, w) * WGS84_A)
            .collect();
        for three in numbers[..if piece.has_walls { NUMBERS + WALLS } else { NUMBERS }].chunks(3) {
            let [a, b, c] = [corners[three[0]], corners[three[1]], corners[three[2]]];
            for (way, nearest) in ways.iter().zip(&mut nearest) {
                // The share that each corner has in the place where the ray goes through their plane.
                let (one, other) = (b - a, c - a);
                let across = way.cross(other);
                let turned = one.dot(across);
                if turned <= 0.0 {
                    continue; // seen from below
                }
                let share = -a.dot(across) / turned;
                let up = (-a).cross(one);
                let (more, far) = (way.dot(up) / turned, other.dot(up) / turned);
                if share >= 0.0 && more >= 0.0 && share + more <= 1.0 && far > 0.0 && far < *nearest {
                    *nearest = far;
                }
            }
        }
    }
    nearest.into_iter().map(|far| (far < f64::MAX).then_some(far)).collect()
}

/// Whoever touches the sea is told 0, and not how high a mountain is that stands behind it and below the horizon.
#[test]
fn what_is_behind_the_sea_is_not_touched() {
    const ISLAND: Tile = Tile { level: 3, face: 1, x: 4, y: 4 };
    let (ground, surface) = globe_without_a_part(|tile| {
        grid(|x, y| if tile == ISLAND && [x, y].iter().all(|at| (1..TILE_CELLS).contains(at)) { 8000.0 } else { 0.0 })
    })
    .finish()
    .unwrap();
    // 240 km before its flank, which is a cell wide, and 100 m high: 3 km of it are below the horizon.
    let eye = metres(ISLAND.at(-0.15, 0.5), 100.0);
    for (height, wanted) in [(500.0, 0.0), (1500.0, 0.0), (2500.0, 0.0), (4000.0, 4000.0), (7000.0, 7000.0)] {
        let way = metres(ISLAND.at(height / 8000.0 / TILE_CELLS as f64, 0.5), height) - eye;
        let told = ground.seen(&surface, &looking(eye, way, 0.8), way.normalize());
        assert!((told - wanted).abs() < 20.0, "{told} m, and not {wanted} m");
    }
}

/// The way to a place of a picture, which goes from -1 to 1 to the right and down.
fn way_to(camera: &Camera, [width, height]: [u32; 2], x: f64, y: f64) -> DVec3 {
    let tan = (0.5 * camera.fov_y).tan();
    (camera.forward() + camera.right() * (x * tan * f64::from(width) / f64::from(height)) - camera.up() * (y * tan)).normalize()
}

/// A finger touches the corners that are drawn, and the feet of walls: they are where the program has them, in a picture of 1000 pixels to less than a tenth of one.
#[test]
fn what_is_touched_has_the_corners_that_are_drawn() {
    let (ground, surface) = mountains();
    let part = Tile { level: 7, face: 2, x: 55, y: 1 };
    let eye = metres(part.at(0.3, 0.2), 7000.0);
    let mut view = looking(eye, metres(part.at(2.3, 1.2), 0.0) - eye, 1.0);
    (view.width, view.height) = (1000, 1000);
    let mut frame = Frame::new();
    ground.emit(&mut frame, &view);
    let (camera, tan) = (&view.camera, 0.5f64.tan());
    let (mut feet, mut worst) = (0, 0f64);
    for piece in frame.pieces() {
        let own = piece.push[3] as usize / WORDS;
        let corners = ground.places[own].corners(&surface, own, eye);
        for (number, there) in corners.into_iter().enumerate() {
            let [x, y, _, ahead] = corner(&frame.ground.push[piece.face as usize], piece, surface.words(), number).map(f64::from);
            let far = there.dot(camera.forward());
            if x.hypot(y) < 3.0 * ahead {
                let [right, down] = [camera.right(), -camera.up()].map(|axis| there.dot(axis) / far / tan);
                worst = worst.max(500.0 * (x / ahead - right).hypot(y / ahead - down)).max((ahead * WGS84_A / far - 1.0).abs());
                feet += u32::from(number >= FEET);
            }
        }
    }
    println!("{feet} feet, {worst} pixels off");
    assert!(feet > 1000 && worst < 0.1, "{feet} {worst}");
}

/// Whoever touches the ground is told how high that is which they see: the triangles of this very picture, with their walls, and not the finest ones
/// that there are. Of the sea and of the sky they are told 0.
#[test]
fn what_is_touched_is_what_is_drawn() {
    let (mut some, mut any) = (always_the_same(61), always_the_same(67));
    let part = Tile { level: 7, face: 2, x: 55, y: 4 };
    let (mut places, mut elsewhere, mut coarser, mut none, mut worst) = (0, 0, 0, 0, 0f64);
    let globes = [mountains(), globe_of(cliffs), globe_of(gentle)];
    for turn in 0..180 {
        let globe = &globes[turn % 3];
        let (ground, surface) = globe;
        let over = part.at(3.0 * some() - 1.0, 9.0 * some() - 4.0);
        let low = metres(over, 0.0);
        // (Over the gentle hills from so high that they are drawn coarser.)
        let up = if turn % 3 == 2 { 3.5 + 2.0 * some() } else { 0.5 + 5.0 * some() };
        let eye = metres(over, ground.highest(surface, low, 2.0) + 10f64.powf(up));
        let to = metres(part.at(3.0 * some() - 1.0, 13.0 * some() - 6.0), 3000.0) - eye;
        // (Small pictures, in which much is drawn coarser, and one as large as a phone's.)
        let size = [90, 200].map(|side| side * [1, 2, 5][turn / 3 % 3]);
        let drawn = Drawn(globe, size);
        let camera = looking(eye, to, 0.8).camera;
        let view = drawn.view(camera);
        let mut frame = Frame::new();
        ground.emit(&mut frame, &view);
        let mut ways: Vec<DVec3> = (0..12).map(|_| way_to(&camera, size, 2.0 * some() - 1.0, 2.0 * some() - 1.0)).collect();
        // And towards walls, which few of them meet: somewhere above one of the feet.
        let walls: Vec<_> = frame.pieces().iter().filter(|piece| piece.has_walls).collect();
        for _ in 0..if walls.is_empty() { 0 } else { 6 } {
            let own = walls[(any() * walls.len() as f64) as usize].push[3] as usize / WORDS;
            let deep = f64::from(surface.words()[own * WORDS + WORDS - 1] >> 16) * STEP;
            let foot = ground.places[own].corners(surface, own, eye)[FEET + (any() * 4.0 * SIDE as f64) as usize];
            ways.push((foot + (eye + foot).normalize() * (deep * any())).normalize());
        }
        for (way, far) in ways.iter().zip(shown(ground, &frame, surface.words(), &view, &ways)) {
            let told = atlas_camera::Ground::seen(&drawn, &camera, *way);
            let sea = ray_ellipsoid(eye, *way).map(|(near, _)| near).filter(|near| *near > 0.0);
            let far = far.filter(|far| sea.is_none_or(|sea| *far < sea));
            let Some(far) = far else {
                none += 1;
                assert_eq!(told, 0.0, "turn {turn}");
                continue;
            };
            let there = eye + *way * far;
            let height = ecef_to_geodetic(there).height;
            places += 1;
            // (The corners are in 32 bits here. Beside the edge of a mountain that may be another one.)
            if (told - height).abs() > 0.05 + 5e-5 * far {
                elsewhere += 1;
                continue;
            }
            worst = worst.max((told - height).abs() / far);
            let finest = ground.highest(surface, there, 0.0);
            coarser += u32::from((finest - height).abs() > 1.0 + 1e-4 * far);
        }
    }
    println!("{places} places, {elsewhere} elsewhere, {coarser} drawn coarser, {none} times none; {worst} of the distance off");
    // (Whoever tells of the finest ground there is would be wrong three times as often as this lets anybody be.)
    assert!(places > 900 && elsewhere < 3 && coarser > places / 30 && none > 50, "{places} {elsewhere} {coarser} {none}");
}

/// How high the ground is around a place: never less than any place there is, and where nothing is steep beside it just that.
#[test]
fn the_ground_around_a_place_is_as_high_as_its_highest_place() {
    let part = Tile { level: 7, face: 2, x: 55, y: 4 };
    let mut some = always_the_same(47);
    for (ground, surface) in [mountains(), globe_of(cliffs)] {
        // How high the finest piece at a place is.
        let height = |s: DVec3| {
            let (own, at) = ground.places.iter().enumerate().rev().find_map(|(i, place)| on(place, s).map(|at| (i, at))).unwrap();
            surface_at(surface.words(), own, at).max(0.0)
        };
        let mut exact = 0;
        for n in 0..3000 {
            // Anywhere, around the finer part, and on the crossings of its pieces.
            let s = match n % 4 {
                0 => anywhere(&mut some),
                1 => part.at(f64::from(n / 4 % 13) * 0.25 - 1.0, f64::from(n / 52 % 40) * 0.25 - 5.0),
                _ => part.at(4.0 * some() - 1.5, 13.0 * some() - 6.0),
            };
            // (From any height it is asked of the place straight below.)
            let (place, around) = (metres(s, 1e4 * some()), [0.0, 2.0, 300.0][n as usize % 3]);
            let told = ground.highest(&surface, place, around);
            let up = metres(s, 1.0) - metres(s, 0.0);
            let aside = up.cross(DVec3::new(0.3, 0.5, 0.8)).normalize();
            let beside = |far: f64, angle: f64| {
                let place = metres(s, 0.0) + (aside * angle.cos() + up.cross(aside) * angle.sin()) * far;
                height(to_unit(place).normalize())
            };
            for _ in 0..20 {
                let there = beside(around * some(), TAU * some());
                assert!(told > there - 0.01, "{told} m, and {there} m less than {around} m beside it");
            }
            exact += u32::from(around == 0.0 && (told - height(s)).abs() < 0.01);
        }
        // (On a border it is that of the higher side, and beside one that of a wall.)
        println!("{exact} of 1000 as high as the ground itself");
        assert!(exact > 850, "{exact}");
    }
    // A piece of land in the sea, and the sea around it.
    let island = Tile { level: 3, face: 4, x: 2, y: 5 };
    let mut maker = Maker::new(3);
    maker.add(island, &grid(|x, y| if (32..=64).contains(&x) && (32..=64).contains(&y) { 500.0 } else { -500.0 }));
    let (ground, surface) = maker.finish().unwrap();
    let height = |x: f64, y: f64| ground.highest(&surface, metres(island.at(x, y), 0.0), 0.0);
    assert_eq!([height(0.37, 0.4), height(0.1, 0.1), height(0.26 - 0.02, 0.4), height(3.0, 3.0)], [500.0, 0.0, 0.0, 0.0]);
}

/// Under a corner of a piece the feet of its walls are outside both ways. Whoever stands between them and the corner is under a wall, and is lifted onto it.
#[test]
fn walls_lean_over_whoever_is_beside_a_corner() {
    let mut some = always_the_same(59);
    let mut under = 0;
    for (ground, surface) in [mountains(), globe_of(cliffs)] {
        for (own, place) in ground.places.iter().enumerate().filter(|(_, place)| place.has_walls && place.finer.is_none()) {
            let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
            let deep = f64::from(surface.words()[own * WORDS + WORDS - 1] >> 16) * STEP;
            for corner in [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]] {
                let down = some();
                let out = down * OUT / CELLS as f64;
                let [x, y] = corner.map(|at| if at == 0.0 { -out } else { 1.0 + out });
                let s = tile.at(x, y);
                let wall = surface_at(surface.words(), own, corner) - deep * down;
                let told = ground.highest(&surface, metres(s, 0.0), 0.0);
                assert!(told > wall - 0.1, "{told} m, and a wall of {place:?} is {wall} m high there");
                let there = ground.places.iter().enumerate().rev().find_map(|(i, place)| on(place, s).map(|at| (i, at)));
                under += u32::from(there.is_none_or(|(i, at)| surface_at(surface.words(), i, at) < wall - 1.0));
            }
        }
    }
    println!("{under} places under a wall");
    assert!(under > 100, "{under}");
}

/// Around the equator, the poles and the meridians that go through the middles of the faces the ground is no higher than anywhere else: a quarter of
/// the way around from the middle of a face the square of some metres on it is all of the face, and its highest mountain was the answer.
#[test]
fn nobody_is_lifted_to_the_mountains_of_another_face() {
    // (The finer part ends in the middle of a face, with a wall.)
    let (ground, surface) = globe_without_a_part(hills).finish().unwrap();
    let mut some = always_the_same(53);
    for n in 0..3000 {
        // Up to 3 m from one of the three planes, or from two of them.
        let mut s = anywhere(&mut some);
        let mut beside = || (2.0 * some() - 1.0) * 3.0 / WGS84_A;
        for plane in [Some(n % 3), (n % 5 == 0).then_some((n + 1) % 3)].into_iter().flatten() {
            *[&mut s.x, &mut s.y, &mut s.z][plane] = beside();
        }
        let s = s.normalize();
        let (own, at) = ground.places.iter().enumerate().rev().find_map(|(i, place)| on(place, s).map(|at| (i, at))).unwrap();
        let (told, there) = (ground.highest(&surface, metres(s, 1e4), 2.0), surface_at(surface.words(), own, at));
        // (Its cells are 10 km wide, and nothing is as steep as 1 in 2.)
        assert!((told - there).abs() < 1.0, "{told} m in place of {there} at {s:?}");
    }
}

/// The highest corner of the finest pieces, as a place in unit space, and its height.
fn summit((ground, surface): &(Ground, Surface)) -> (DVec3, f64) {
    let mut highest = (DVec3::ZERO, 0.0);
    for (i, place) in ground.places.iter().enumerate().filter(|(_, place)| place.level == ground.finest) {
        let tile = Tile { level: place.level, face: place.face, x: place.at[0], y: place.at[1] };
        for (x, y) in (0..=32).flat_map(|y| (0..=32).map(move |x| (f64::from(x) / 32.0, f64::from(y) / 32.0))) {
            let height = surface_at(surface.words(), i, [x, y]);
            if height > highest.1 {
                highest = (tile.at(x, y), height);
            }
        }
    }
    highest
}

/// A phone, in points and in pixels.
const PHONE: (f64, f64) = (360.0, 800.0);
const PIXELS_OF_IT: [u32; 2] = [1080, 2400];

/// How high the camera is over the ellipsoid, and what is least of the ways to the ground around it, up to 60 degrees beside straight down and at last
/// everywhere. (The ground is what a wide view of just that place has.)
fn room(globe: &(Ground, Surface), camera: &Camera, some: &mut impl FnMut() -> f64) -> (f64, f64) {
    let (ground, surface) = globe;
    let height = ecef_to_geodetic(camera.pos).height;
    let up = metres(to_unit(camera.pos).normalize(), 1.0) - metres(to_unit(camera.pos).normalize(), 0.0);
    let mut least = f64::MAX;
    for to in [-up, up.cross(DVec3::new(0.3, 0.5, 0.8)), up.cross(DVec3::new(-0.7, 0.2, 0.1))] {
        let mut view = looking(camera.pos, to, 2.0);
        (view.width, view.height) = (1000, 1000);
        let mut frame = Frame::new();
        ground.emit(&mut frame, &view);
        let ways: Vec<DVec3> = (0..8).map(|_| way_to(&view.camera, [1, 1], 2.0 * some() - 1.0, 2.0 * some() - 1.0)).collect();
        for far in shown(ground, &frame, surface.words(), &view, &ways).into_iter().flatten() {
            least = least.min(far);
        }
    }
    (height, least)
}

/// What a finger touches stays under it, and what is between two fingers stays there while the height over it is divided, wherever that is: over the summit,
/// over high plains, from far above. Nobody gets under the ground by that.
#[test]
fn a_finger_holds_the_ground_that_is_drawn() {
    use atlas_camera::Ground as _;
    use atlas_camera::touch::{Finger, Hand};
    let globe = mountains();
    let (ground, surface) = &globe;
    let drawn = Drawn(&globe, PIXELS_OF_IT);
    let mut some = always_the_same(67);
    let part = Tile { level: 7, face: 2, x: 55, y: 4 };
    let (summit, highest) = summit(&globe);
    let (mut held, mut halved, mut worst) = (0, 0, 0f64);
    for turn in 0..150 {
        // First the summit from three heights, then anywhere.
        let (s, over) = match turn {
            0..=2 => (summit, [800.0, 5000.0, 50_000.0][turn]),
            _ => (part.at(2.0 * some(), 9.0 * some() - 4.0), 10f64.powf(1.0 + 3.5 * some())),
        };
        let height = ground.highest(surface, metres(s, 0.0), 2.0) + over;
        assert!(turn > 2 || height > highest);
        let at = ecef_to_geodetic(metres(s, height));
        let pitch = if turn < 3 { -90.0 } else { -90.0 + 60.0 * some() };
        let start = Camera::from_geodetic(at, TAU * some(), f64::to_radians(pitch), 0.0, 1.2);
        // In points, from the upper left corner, and what is drawn there.
        let place = |[x, y]: [f64; 2]| [x / PHONE.0 * 2.0 - 1.0, y / PHONE.1 * 2.0 - 1.0];
        let way = |camera: &Camera, at: [f64; 2]| way_to(camera, PIXELS_OF_IT, place(at)[0], place(at)[1]);
        let there = |camera: &Camera, at: [f64; 2]| {
            let view = drawn.view(*camera);
            let mut frame = Frame::new();
            ground.emit(&mut frame, &view);
            let way = way(camera, at);
            shown(ground, &frame, surface.words(), &view, &[way])[0].map(|far| (camera.pos + way * far, -way.dot(camera.pos.normalize())))
        };
        let seen = |camera: &Camera, there: DVec3| {
            let to = there - camera.pos;
            let points = 0.5 * PHONE.1 / (0.5 * camera.fov_y).tan() / to.dot(camera.forward());
            [0.5 * PHONE.0 + to.dot(camera.right()) * points, 0.5 * PHONE.1 - to.dot(camera.up()) * points]
        };
        let off = |[a, b]: [f64; 2], [c, d]: [f64; 2]| (a - c).hypot(b - d);
        let finger = |id: u32, [x, y]: [f64; 2], time: f64| Finger { id, x, y, time };
        let height = |camera: &Camera| ecef_to_geodetic(camera.pos).height;

        let from = [PHONE.0 * (0.25 + 0.5 * some()), PHONE.1 * (0.25 + 0.5 * some())];
        let Some((touched, _)) = there(&start, from).filter(|(_, down)| *down > 0.3) else { continue };
        // One finger, first a little and then farther.
        let (mut camera, mut hand) = (start, Hand::default());
        hand.down_over(&drawn, &mut camera, PHONE, finger(1, from, 0.0));
        for k in 1..=10 {
            let far = if k == 1 { 10.0 } else { 15.0 * f64::from(k) };
            let to = [from[0] + 0.6 * far, from[1] - 0.8 * far];
            hand.moved(finger(1, to, f64::from(k) / 60.0));
            hand.step_over(&drawn, &mut camera, PHONE, 1.0 / 60.0);
            if (height(&camera) - height(&start)).abs() > 0.1 {
                break; // a mountain is higher than the camera there
            }
            if way(&camera, to).dot(camera.pos.normalize()) < -0.3 {
                let drift = off(seen(&camera, touched), to);
                worst = worst.max(drift);
                assert!(drift < 1.0, "turn {turn}, {over} m over the ground: {drift} points from the finger");
                held += 1;
            }
        }
        // Two fingers, from 100 points apart to twice as far, and then to a thousand times.
        let (mut camera, mut hand) = (start, Hand::default());
        let pair = |half: f64| [[from[0] - half, from[1]], [from[0] + half, from[1]]];
        for id in 0..2 {
            hand.down_over(&drawn, &mut camera, PHONE, finger(id, pair(50.0)[id as usize], 0.0));
        }
        let own = ecef_to_geodetic(touched).height;
        for half in [70.0, 100.0, 500.0, 5e4] {
            (0..2).for_each(|id| hand.moved(finger(id, pair(half)[id as usize], half)));
            hand.step_over(&drawn, &mut camera, PHONE, 1.0 / 60.0);
            // (The first eight points of each are what it takes to be sure.)
            let wanted = own + ((height(&start) - own) * 58.0 / half).max(2.0);
            let least = drawn.under(&camera).unwrap() + 2.0;
            assert!(height(&camera) > least - 0.01, "turn {turn}: under the ground");
            assert!((height(&camera) - wanted.max(least)).abs() < 0.1 + 1e-4 * over, "turn {turn}: {} m, not {wanted}", height(&camera));
            if wanted > least && half < 5e4 {
                let drift = off(seen(&camera, touched), from);
                worst = worst.max(drift);
                assert!(drift < 1.0, "turn {turn}, {over} m over the ground: {drift} points from the middle of the fingers");
                halved += 1;
            }
        }
        let (_, least) = room(&globe, &camera, &mut some);
        assert!(least > 1.9, "turn {turn}: {least} m from the ground");
    }
    println!("{held} places held, {halved} times closer, {worst} points off");
    assert!(held > 700 && halved > 250, "{held} {halved}");
}

/// A flight as chance has it, with keys and with fingers, in which the camera is never under the ground nor closer to it than 2 m. Mountains lift it, and
/// it goes on.
#[test]
fn a_flight_stays_above_the_ground_that_is_drawn() {
    use atlas_camera::Ground as _;
    use atlas_camera::touch::{Finger, Hand};
    use atlas_camera::{FlyConfig, FlyControls, Motion};
    const RULES: FlyConfig = FlyConfig { speed_per_altitude: 0.8, min_speed: 5.0, min_altitude: Some(2.0), follow_ground: true };
    let part = Tile { level: 7, face: 2, x: 55, y: 4 };
    let mut some = always_the_same(71);
    let (mut lifted, mut lifted_in_a_glide, mut closest, mut looks) = (0, 0, f64::MAX, 0);
    for (n, globe) in [mountains(), globe_of(cliffs)].iter().enumerate() {
        let drawn = Drawn(globe, PIXELS_OF_IT);
        for flight in 0..12 {
            let over = metres(part.at(2.0 * some(), 8.0 * some() - 3.0), 0.0);
            let at = Geodetic { height: 3000.0 * some(), ..ecef_to_geodetic(over) };
            let mut camera = Camera::from_geodetic(at, TAU * some(), -1.2 * some(), 0.0, 1.0);
            camera.lift(&drawn);
            let (mut controls, mut hand, mut time) = (FlyControls::default(), Hand::default(), 0.0);
            for _ in 0..12 {
                let what = (some() * 6.0) as u32;
                let motions = [Motion::Forward, Motion::Down, Motion::Left, Motion::NoseDown, Motion::Back, Motion::Fast];
                let (one, other) = (motions[(some() * 6.0) as usize], motions[(some() * 6.0) as usize]);
                let from = [360.0 * some(), 800.0 * some()];
                let way = [400.0 * some() - 200.0, 400.0 * some() - 200.0];
                let finger = |id: u32, share: f64, time: f64| {
                    let side = if id == 0 { -1.0 } else { 1.0 };
                    // One goes that way, and two part or close.
                    let apart = if what < 4 { 0.0 } else { side * (60.0 + (if what == 4 { 200.0 } else { -40.0 }) * share) };
                    Finger { id, x: from[0] + way[0] * share + apart, y: from[1] + way[1] * share, time }
                };
                let fingers = if what < 2 {
                    0
                } else if what < 4 {
                    1
                } else {
                    2
                };
                for id in 0..fingers {
                    hand.down_over(&drawn, &mut camera, PHONE, finger(id, 0.0, time));
                }
                if fingers == 0 {
                    controls.set(one, true);
                    controls.set(other, true);
                }
                for step in 0..40 {
                    time += 1.0 / 60.0;
                    if step < 8 {
                        (0..fingers).for_each(|id| hand.moved(finger(id, f64::from(step + 1) / 8.0, time)));
                    }
                    if step == 8 {
                        (0..fingers).for_each(|id| hand.up_over(&drawn, &mut camera, PHONE, finger(id, 1.0, time)));
                    }
                    let glides = step > 8 && !hand.is_still();
                    let before = camera;
                    controls.step_over(&drawn, &mut camera, &RULES, 1.0 / 60.0);
                    hand.step_over(&drawn, &mut camera, PHONE, 1.0 / 60.0);
                    let height = ecef_to_geodetic(camera.pos).height;
                    let above = height - drawn.under(&camera).unwrap();
                    assert!(above > 1.99, "flight {n}/{flight}: {above} m over the ground");
                    if above < 2.01 && height - ecef_to_geodetic(before.pos).height > 1.0 {
                        lifted += 1;
                        lifted_in_a_glide += u32::from(glides && (camera.pos - before.pos).length() > 1.0);
                    }
                    if step % 10 == 0 && above < 500.0 {
                        let (_, least) = room(globe, &camera, &mut some);
                        closest = closest.min(least);
                        looks += 1;
                        assert!(least > 1.9, "flight {n}/{flight}: {least} m from the ground that is drawn, {above} m over it");
                    }
                }
                controls.release_all();
            }
        }
    }
    println!("{looks} looks, {closest} m from the ground at least, {lifted} times lifted, {lifted_in_a_glide} in a glide");
    assert!(looks > 200 && lifted > 20 && lifted_in_a_glide > 10, "{looks} {lifted} {lifted_in_a_glide}");
}

/// Whoever asks how high the ground is in a part of the Earth hears of no less than there is anywhere in it, nor of mountains that are far away.
#[test]
fn a_part_of_the_earth_is_nowhere_higher_than_is_said() {
    let (ground, surface) = mountains();
    let all = ground.highest_within(None);
    let mut some = always_the_same(0x6869_6768);
    let mut lower = 0;
    for n in 0..300 {
        // From 100 m to 40 degrees, anywhere, and a few of them where there is finer ground.
        let wide = 0.001 * 40_000f64.powf(some());
        let south = (170.0 * some() - 85.0).min(85.0 - wide);
        let west = if n % 10 == 0 { 180.0 - wide * some() } else { 360.0 * some() - 180.0 };
        let turned = |lon: f64| if lon > 180.0 { lon - 360.0 } else { lon };
        let place = |lat: f64, lon: f64| {
            let [lat, lon] = [lat, turned(lon)].map(|at| (at * f64::from(atlas_geo::Place::DEGREE)) as i32);
            atlas_geo::Place::new(lat, lon).unwrap()
        };
        let said = ground.highest_within(Some([place(south, west), place(south + wide, west + wide)]));
        for _ in 0..200 {
            let at = Geodetic::from_degrees(south + wide * some(), west + wide * some(), 0.0);
            let there = ground.highest(&surface, geodetic_to_ecef(at), 0.0);
            assert!(there <= said + 0.01, "part {n}, {wide} degrees wide: {there} m at {at:?}, and at most {said} were said");
        }
        assert!((0.0..=all).contains(&said));
        lower += u32::from(said < all - 500.0);
    }
    assert!(lower > 100, "only {lower} of 300 parts are lower than all of the Earth");
}
