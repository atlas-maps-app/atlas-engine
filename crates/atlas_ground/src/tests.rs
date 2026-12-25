use super::*;
use atlas_camera::Camera;
use atlas_frame::{MAX_PIECES, MAX_PUSH_BYTES};
use atlas_geo::ray_ellipsoid;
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
    let (unit, metre, near) = (word(3), word(15), word(19));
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
    let h = (height(number) - i32::from(ZERO) - deeper) as f32 * metre;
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
    let p = each(&|i| offset[i] + up[i] * h + x[i] * squash[i] + turned[i] * h);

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
    let whole = (TILE_CELLS as u32) << tile.level;
    let level = f64::from(tile.level);
    grid(|x, y| {
        let s = tile.at(x as f64 / TILE_CELLS as f64, y as f64 / TILE_CELLS as f64).normalize();
        let slow = 3000.0 + 1200.0 * (9.0 * s.x + 1.0).sin() * (7.0 * s.y).cos() + 60.0 * level * (30.0 * s.z + level).sin();
        let [x, y] = [tile.x * TILE_CELLS as u32 + x as u32, tile.y * TILE_CELLS as u32 + y as u32];
        // (Nothing on the edge of a face, where another one counts otherwise.)
        if x % whole == 0 || y % whole == 0 {
            return slow;
        }
        let mut some = always_the_same(u64::from(tile.level) << 58 ^ u64::from(tile.face) << 50 ^ u64::from(x) << 25 ^ u64::from(y));
        slow + 1000.0 / f64::from(1u32 << (tile.level - 3)) * (some() - 0.5)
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

fn globe_of(heights: fn(Tile) -> Grid) -> (Ground, Surface) {
    let mut maker = Maker::new(3);
    for (face, y, x) in (0..6).flat_map(|face| (0..8).flat_map(move |y| (0..8).map(move |x| (face, y, x)))) {
        let tile = Tile { level: 3, face, x, y };
        maker.add(tile, &heights(tile));
    }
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
        (view.width, view.height) = (640, 360);
        frame.reset();
        ground.emit(&mut frame, &view);
        most = most.max(frame.pieces().len());
        assert!(check(&frame.ground, frame.pieces(), surface.words().len()).is_ok());
        let drawn: Vec<usize> = frame.pieces().iter().map(|piece| piece.push[3] as usize / WORDS).collect();
        let tan_y = (0.5 * view.camera.fov_y).tan();
        let pixels = 180.0 / tan_y;
        for _ in 0..200 {
            let s = part.at(4.0 * some() - 1.5, 13.0 * some() - 6.0);
            let (own, at) = finest(s);
            let height = surface_at(surface.words(), own, at);
            let to = metres(s, height) - eye;
            let camera = &view.camera;
            let [x, y, w] = [camera.right(), camera.up(), camera.forward()].map(|axis| axis.dot(to));
            if w < NEAR || x.abs() > w * tan_y * 16.0 / 9.0 || y.abs() > w * tan_y {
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
