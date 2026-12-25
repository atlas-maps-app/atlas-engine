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

/// What shaders/ground.vert does with a corner, in the same 32 bits and in the same order.
fn corner(face: &[u32; FACE_WORDS], piece: &PieceDraw, heights: &[u32], number: usize) -> [f32; 4] {
    type V = [f32; 3];
    let dot = |a: V, b: V| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let each = |f: &dyn Fn(usize) -> f32| -> V { [f(0), f(1), f(2)] };
    let word = |i: usize| f32::from_bits(face[i]);
    let row = |i: usize| -> V { [word(4 * i), word(4 * i + 1), word(4 * i + 2)] };
    let (unit, metre, near) = (word(3), word(15), word(19));
    let (offset, squash) = (row(3), row(4));

    let two = heights[piece.push[2] as usize + number / 2];
    let h = (((two >> (16 * (number % 2))) & 0xffff) as i32 - i32::from(ZERO)) as f32 * metre;
    let at = [number % SIDE, number / SIDE].map(|at| at as f32);
    let d: V = [0, 1, 2].map(|i| if i < 2 { ((f32::from_bits(piece.push[i]) + at[i]) - word(20 + i)) * unit } else { 0.0 });
    let place: V = [word(7), word(11), 1.0];

    let long = dot(place, place).sqrt();
    let more = dot(each(&|i| 2.0 * place[i] + d[i]), d);
    let longer = (long * long + more).sqrt();
    let less = more / ((longer + long) * long);
    let x = each(&|i| (d[i] - place[i] * less) / longer);

    let up = each(&|i| place[i] / (long * squash[i]));
    let long = dot(up, up).sqrt();
    let up = each(&|i| up[i] / long);
    let d = each(&|i| x[i] / (squash[i] * long));
    let more = dot(each(&|i| 2.0 * up[i] + d[i]), d);
    let longer = (1.0 + more).sqrt();
    let turned = each(&|i| (d[i] - up[i] * (more / (longer + 1.0))) / longer);
    let p = each(&|i| offset[i] + up[i] * h + x[i] * squash[i] + turned[i] * h);
    [dot(row(0), p), dot(row(1), p), near, dot(row(2), p)]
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
                let place = ground.places[piece.push[2] as usize / WORDS];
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
    assert_eq!(numbers.len(), NUMBERS);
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
            let told = surface.words()[piece * WORDS + number / 2] >> (16 * (number % 2)) & 0xffff;
            let truth = match height(left + number % SIDE, below + number / SIDE) {
                land if land > 0.0 => land,
                water => water.clamp(-1024.0, -4.0),
            };
            let off = (f64::from(told) - f64::from(ZERO)) * STEP - truth;
            assert!(off.abs() <= 0.5 * STEP + 0.5 / f64::from(METRE), "{off} m off");
        }
    }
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
        frame.pieces().iter().for_each(|piece| is_drawn[piece.push[2] as usize / WORDS] = true);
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
    let last = frame.pieces().iter().map(|piece| piece.push[2] as usize).max().unwrap();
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

/// How high the surface of a piece is at a place of its own, from 0 to 1, in metres.
fn surface_at(words: &[u32], piece: usize, [x, y]: [f64; 2]) -> f64 {
    let [x, y] = [x, y].map(|at| at * CELLS as f64);
    let [i, j] = [x, y].map(|at| (at as usize).min(CELLS - 1));
    let [x, y] = [x - i as f64, y - j as f64];
    let at = |i: usize, j: usize| {
        let number = j * SIDE + i;
        (f64::from(words[piece * WORDS + number / 2] >> (16 * (number % 2)) & 0xffff) - f64::from(ZERO)) * STEP
    };
    let (a, d) = (at(i, j), at(i + 1, j + 1));
    if x > y { a + (at(i + 1, j) - a) * x + (d - at(i + 1, j)) * y } else { a + (d - at(i, j + 1)) * x + (at(i, j + 1) - a) * y }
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
