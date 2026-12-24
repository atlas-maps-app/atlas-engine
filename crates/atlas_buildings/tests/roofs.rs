//! Buildings with roofs, as meshes. The roofs are put together here, corner by corner, so that it
//! is known in whole numbers what has to come out.
#![forbid(unsafe_code)]

use atlas_buildings::{Link, Mesh, Roof, Solid, Vertex, Why, normal};
use std::collections::HashMap;

struct Random(u64);

impl Random {
    /// From 0 to `n` - 1.
    fn below(&mut self, n: i32) -> i32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % n as u64) as i32
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as i32) as usize]
    }
}

/// A building that owns what [`Solid`] borrows.
#[derive(Clone, Debug, Default)]
struct House {
    corners: Vec<[i16; 2]>,
    ends: Vec<u16>,
    bottom: i16,
    top: i16,
    rises: Vec<i16>,
    nodes: Vec<[i16; 3]>,
    normals: Vec<[i8; 2]>,
    ways: Vec<u16>,
    way_ends: Vec<u16>,
    faces: Vec<u16>,
}

/// What a mesh has: its corners, three for each flat triangle, and three for each curved one.
type Made = (Vec<Vertex>, Vec<u16>, Vec<u16>);

impl House {
    fn view(&self) -> Solid<'_> {
        let roof = Roof {
            rises: &self.rises,
            nodes: &self.nodes,
            normals: &self.normals,
            ways: &self.ways,
            ends: &self.way_ends,
            faces: &self.faces,
        };
        Solid { corners: &self.corners, ends: &self.ends, bottom: self.bottom, top: self.top, roof }
    }

    /// Adds a face with one way round it.
    fn face(&mut self, way: &[u16]) {
        self.ways.extend(way);
        self.way_ends.push(self.ways.len() as u16);
        self.faces.push(self.way_ends.len() as u16);
    }

    /// Its mesh, in as much memory as is said to be enough, or in less.
    fn mesh(&self, floor: bool, [less_vertices, less_indices]: [usize; 2]) -> Result<Made, Why> {
        let (solid, [vertices, indices]) = (self.view(), self.view().most());
        let mut vertices = vec![Vertex::default(); vertices - less_vertices];
        let mut indices = vec![0; indices - less_indices];
        let mut links = vec![Link::default(); solid.room()];
        let mut mesh = Mesh::new(&mut vertices, &mut indices);
        let added = mesh.add(&solid, 0, floor, &mut links);
        let made = (mesh.vertices().to_vec(), mesh.indices().to_vec(), mesh.curved().to_vec());
        if added.is_err() {
            assert_eq!((made.0.len(), made.1.len(), made.2.len()), (0, 0, 0), "it leaves nothing behind");
        }
        added.map(|()| made)
    }

    /// Everything that a mesh of it has to be. `volume`: six times what is in it.
    fn judge(&self, volume: i64) -> Made {
        let made = self.mesh(true, [0; 2]).unwrap_or_else(|why| panic!("{why:?}: {self:?}"));
        let (vertices, flat, curved) = &made;
        let mut ways: HashMap<[[i16; 3]; 2], i32> = HashMap::new();
        let mut all = 0;
        for (i, three) in flat.chunks_exact(3).chain(curved.chunks_exact(3)).enumerate() {
            let corners = [0, 1, 2].map(|k| vertices[usize::from(three[k])]);
            for k in 0..3 {
                let (a, b) = (corners[k].at, corners[(k + 1) % 3].at);
                assert_ne!(a, b, "{self:?}");
                *ways.entry([a, b]).or_default() += 1;
                *ways.entry([b, a]).or_default() -= 1;
            }
            let [a, b, c] = corners.map(|v| v.at.map(i64::from));
            let [ab, ac] = [b, c].map(|p| [0, 1, 2].map(|k| p[k] - a[k]));
            let across = [ab[1] * ac[2] - ab[2] * ac[1], ab[2] * ac[0] - ab[0] * ac[2], ab[0] * ac[1] - ab[1] * ac[0]];
            all += (0..3).map(|k| a[k] * across[k]).sum::<i64>();
            // All faces are flat, to the last step. So their triangles look just where they do.
            let own = across.map(|x| x as f64);
            let length = own.iter().map(|x| x * x).sum::<f64>().sqrt();
            assert!(length > 0.0, "a triangle that is none: {self:?}");
            if i < flat.len() / 3 {
                let looks = unpack(corners[0].normal);
                let turned = (0..3).map(|k| own[k] / length * looks[k]).sum::<f64>().min(1.0).acos().to_degrees();
                assert!(turned < 1.0, "{turned} degrees: {corners:?} of {self:?}");
            }
        }
        assert!(ways.values().all(|n| *n == 0), "open: {self:?}");
        assert_eq!(all, volume, "{self:?}");
        made
    }
}

/// The direction that two numbers mean.
fn unpack([x, y]: [i8; 2]) -> [f64; 3] {
    let (x, y) = (f64::from(x) / 127.0, f64::from(y) / 127.0);
    let z = 1.0 - x.abs() - y.abs();
    let fold = |a: f64, b: f64| if z >= 0.0 { a } else { (1.0 - b.abs()).copysign(a) };
    let (x, y) = (fold(x, y), fold(y, x));
    let length = (x * x + y * y + z * z).sqrt();
    [x / length, y / length, z / length]
}

/// 320 steps by 160, and 90 high to where its roof begins, which is 60 high: a ridge from one end
/// to the other.
fn gabled() -> House {
    let corners = vec![[0, 0], [320, 0], [320, 80], [320, 160], [0, 160], [0, 80]];
    let mut house = House { corners, ends: vec![6], bottom: 10, top: 100, rises: vec![0, 0, 60, 0, 0, 60], ..House::default() };
    house.face(&[0, 1, 2, 5]);
    house.face(&[5, 2, 3, 4]);
    house
}

#[test]
fn a_gabled_house_shares_its_corners() {
    let mut house = gabled();
    let volume = 6 * 320 * 160 * (90 + 60 / 2);
    let (vertices, indices, curved) = house.judge(volume);
    // Two for each corner of its outline and one more for each in the floor: each of its faces
    // finds one that nobody else needs.
    assert_eq!((vertices.len(), curved.len()), (18, 0));
    // Two for each of six walls, two for each half of the roof, and four for the floor.
    assert_eq!(indices.len(), 3 * (12 + 4 + 4));
    assert_eq!(house.mesh(false, [0; 2]).unwrap().1.len(), 3 * (12 + 4));

    // Without any wall below the roof: only the triangles at its ends are left of them.
    house.bottom = 100;
    let (_, indices, _) = house.judge(6 * 320 * 160 * 30);
    assert_eq!(indices.len(), 3 * (2 * 2 + 4 + 4));

    // One that goes up to one side: all of the outline is one face.
    house = House { rises: vec![0, 0, 30, 60, 60, 30], ..gabled() };
    (house.ways, house.way_ends, house.faces) = Default::default();
    let (_, indices, _) = house.judge(volume);
    assert_eq!(indices.len(), 3 * (12 + 4 + 4));
}

/// A square house, and on it a smaller square that is turned by 45 degrees: nine faces over twelve
/// places, five of them with two triangles. Each triangle begins with a corner that says how it
/// looks. If the second one of a face takes the corner that the first one has taken, all faces find
/// one.
#[test]
fn both_triangles_of_a_face_begin_at_the_same_corner() {
    let corners = vec![[0, 0], [45, 0], [90, 0], [90, 45], [90, 90], [45, 90], [0, 90], [0, 45]];
    let mut house = House { corners, ends: vec![8], top: 50, rises: vec![0; 8], ..House::default() };
    house.nodes = vec![[45, 15, 30], [75, 45, 30], [45, 75, 30], [15, 45, 30]];
    house.face(&[8, 9, 10, 11]);
    for i in 0..4 {
        let to = (2 * i + 2) % 8;
        house.face(&[2 * i, 2 * i + 1, to, 8 + i]);
        house.face(&[to, 8 + (i + 1) % 4, 8 + i]);
    }
    // (Six times what is in the block, and in what is on it: its height by the area below, the area
    // above, and four times that in the middle, which is a square without its corners.)
    let middle = 75 * 75 - 4 * 15 * 15 / 2;
    let (vertices, indices, _) = house.judge(6 * 90 * 90 * 50 + 30 * (90 * 90 + 4 * middle + 60 * 60 / 2));
    assert_eq!(indices.len(), 3 * (16 + 5 * 2 + 4 + 6));
    assert_eq!(vertices.len(), 8 + 12 + 8, "no corner is there twice, but those of the floor");
}

/// A pyramid like that one, with a roof that says at each corner how it looks there: that of a tent.
fn tent(mut house: House) -> House {
    house.nodes.extend(house.corners.iter().map(|p| [p[0], p[1], 0]));
    house.normals = [[0, 0, 1], [-1, -1, 1], [1, -1, 1], [1, 1, 1], [-1, 1, 1]].map(normal).to_vec();
    (house.ways, house.way_ends, house.faces) = Default::default();
    (0..4).for_each(|i| house.face(&[5 + i, 5 + (i + 1) % 4, 4]));
    house
}

/// Three tents, the largest first, share the memory from both of its ends: the walls from the
/// beginning on, the roofs from the end back.
#[test]
fn whoever_wants_the_first_curved_roofs_draws_the_last_triangles() {
    let tents = [90, 60, 30].map(|size| {
        let corners = vec![[0, 0], [size, 0], [size, size], [0, size]];
        tent(House { corners, ends: vec![4], top: size, nodes: vec![[size / 2, size / 2, size]], ..House::default() })
    });
    // Eight triangles of walls and four of a roof for each.
    let needed = 3 * 3 * (8 + 4);
    for room in 0..=needed {
        let (mut vertices, mut indices) = (vec![Vertex::default(); 100], vec![0; room]);
        let mut links = vec![Link::default(); 100];
        let mut mesh = Mesh::new(&mut vertices, &mut indices);
        let added = tents.iter().take_while(|tent| mesh.add(&tent.view(), 0, false, &mut links).is_ok()).count();
        // (With room for a part of a roof the program ended in a build that looks for overflows.)
        assert_eq!(added, room / 36, "memory for {room} numbers");
        assert_eq!([mesh.indices().len(), mesh.curved().len()], [24 * added, 12 * added]);
        // The roof of the first is at the end, those of the first two before it.
        for (i, roof) in mesh.curved().rchunks_exact(12).enumerate() {
            let high = |k: &u16| mesh.vertices()[usize::from(*k)].at[2];
            assert_eq!(roof.iter().map(high).max(), Some(2 * [90, 60, 30][i]), "{i} of {added}");
        }
    }
}

#[test]
fn a_pyramid_has_one_top() {
    let mut house = House { corners: vec![[0, 0], [90, 0], [90, 60], [0, 60]], ends: vec![4], top: 50, ..House::default() };
    house.nodes = vec![[40, 20, 70]];
    (0..4).for_each(|i| house.face(&[i, (i + 1) % 4, 4]));
    let (vertices, indices, curved) = house.judge(6 * 90 * 60 * 50 + 2 * 90 * 60 * 70);
    assert_eq!((vertices.len(), indices.len(), curved.len()), (4 + 4 + 1 + 4, 3 * (8 + 4 + 2), 0));

    // The same one with corners that say themselves where they look: those are the triangles of a
    // curve, and its corners are as they were given.
    let house = tent(house);
    let (vertices, indices, curved) = house.judge(6 * 90 * 60 * 50 + 2 * 90 * 60 * 70);
    assert_eq!((indices.len(), curved.len()), (3 * (8 + 2), 3 * 4));
    for i in curved {
        let vertex = vertices[usize::from(i)];
        let node = house.nodes.iter().position(|p| [p[0], p[1], p[2] + 50] == vertex.at).unwrap();
        assert_eq!(vertex.normal, house.normals[node]);
    }
}

#[test]
fn a_face_may_have_more_corners_than_the_outline() {
    // A flat roof in two faces, one inside of the other: a triangle, and eight corners in it.
    let mut house = House { corners: vec![[-90, -60], [90, -60], [0, 90]], ends: vec![3], top: 10, rises: vec![0; 3], ..House::default() };
    house.nodes = [[20, 0], [14, 14], [0, 20], [-14, 14], [-20, 0], [-14, -14], [0, -20], [14, -14]].map(|[x, y]| [x, y, 0]).to_vec();
    house.face(&[3, 4, 5, 6, 7, 8, 9, 10]);
    house.ways.extend([0, 1, 2, 10, 9, 8, 7, 6, 5, 4, 3]);
    house.way_ends.extend([11, 19]);
    house.faces.push(3);
    house.judge(6 * (180 * 150 / 2) * 10);
}

/// A roof like a landscape: a triangle or two on each field of a board, and yards in it that touch
/// neither each other nor the outside. Returns it with six times what is in it.
fn landscape(random: &mut Random) -> (House, i64) {
    let size = [1 + random.below(7), 1 + random.below(7)];
    let [columns, rows] = size.map(|n| {
        let mut at = -200;
        (0..=n)
            .map(|_| {
                at += 1 + random.below(60);
                at as i16
            })
            .collect::<Vec<i16>>()
    });
    let flat = random.below(3) == 0;
    let mut heights = vec![vec![0; rows.len()]; columns.len()];
    heights.iter_mut().flatten().for_each(|high| *high = random.pick(&[0, 0, 1, 7, 80]));
    let slope = [random.below(4), random.below(4)];
    let high = |x: usize, y: usize| match flat {
        // One face over everything, on a slope.
        true => (slope[0] * (i32::from(columns[x]) + 200) + slope[1] * (i32::from(rows[y]) + 200)) as i16,
        false => heights[x][y],
    };
    // Yards: every other field at most, and none at the edge.
    let mut yards = Vec::new();
    for x in (1..size[0] as usize - usize::from(size[0] > 0)).step_by(2) {
        for y in (1..size[1] as usize - usize::from(size[1] > 0)).step_by(2) {
            if random.below(2) == 0 {
                yards.push([x, y]);
            }
        }
    }
    let [w, h] = size.map(|n| n as usize);
    let mut house = House { bottom: random.pick(&[-9, 0, 30]), top: 30, ..House::default() };
    let mut numbers: HashMap<[usize; 2], u16> = HashMap::new();
    let outside = (0..w).map(|x| [x, 0]).chain((0..h).map(|y| [w, y])).chain((0..w).map(|x| [w - x, h])).chain((0..h).map(|y| [0, h - y]));
    let mut walks = vec![outside.collect::<Vec<_>>()];
    walks.extend(yards.iter().map(|[x, y]| vec![[*x, *y], [*x, y + 1], [x + 1, y + 1], [x + 1, *y]]));
    for walk in walks {
        for [x, y] in walk {
            numbers.insert([x, y], house.corners.len() as u16);
            house.corners.push([columns[x], rows[y]]);
            house.rises.push(high(x, y));
        }
        house.ends.push(house.corners.len() as u16);
    }
    if !flat {
        for [x, y] in (1..w).flat_map(|x| (1..h).map(move |y| [x, y])) {
            numbers.entry([x, y]).or_insert_with(|| {
                house.nodes.push([columns[x], rows[y], high(x, y)]);
                (house.corners.len() + house.nodes.len() - 1) as u16
            });
        }
    }
    // Six times the volume: over each triangle its area by the mean of three heights.
    let mut volume = 0;
    for x in 0..w {
        for y in 0..h {
            if yards.contains(&[x, y]) {
                continue;
            }
            let area = (i64::from(columns[x + 1]) - i64::from(columns[x])) * (i64::from(rows[y + 1]) - i64::from(rows[y]));
            let [a, b, c, d] = [[x, y], [x + 1, y], [x + 1, y + 1], [x, y + 1]];
            let threes = if random.below(2) == 0 { [[a, b, c], [a, c, d]] } else { [[b, c, d], [b, d, a]] };
            for mut three in threes {
                three.rotate_left(random.below(3) as usize);
                let up: i64 = three.iter().map(|[x, y]| i64::from(high(*x, *y)) + 30 - i64::from(house.bottom)).sum();
                volume += area * up;
                if !flat {
                    house.face(&three.map(|p| numbers[&p]));
                }
            }
        }
    }
    (house, volume)
}

#[test]
fn any_roof_becomes_a_closed_mesh() {
    let mut random = Random(5);
    let (mut yards, mut copies, mut open) = (0, 0, 0);
    for _ in 0..6000 {
        let (house, volume) = landscape(&mut random);
        let (vertices, indices, _) = house.judge(volume);
        yards += house.ends.len() - 1;
        copies += vertices.len() - 3 * house.corners.len() - house.nodes.len();
        open += usize::from(house.bottom == house.top);
        // The floor is the last thing in it, and the rest is the same without.
        let (some, fewer, _) = house.mesh(false, [0; 2]).unwrap();
        assert_eq!((&vertices[..some.len()], &indices[..fewer.len()]), (&some[..], &fewer[..]));
        // One less than it takes is not enough.
        let most = house.view().most();
        for less in [[most[0] - vertices.len() + 1, 0], [0, most[1] - indices.len() + 1]] {
            assert_eq!(house.mesh(true, less).err(), Some(Why::Full));
        }
        house.mesh(true, [most[0] - vertices.len(), most[1] - indices.len()]).unwrap();
    }
    println!("{yards} yards, {copies} corners that are there twice, {open} without walls");
    assert!(yards > 2000 && copies > 2000 && open > 1000);
}

#[test]
fn what_is_no_roof_is_refused_and_leaves_nothing() {
    type Spoil = fn(&mut House);
    let broken: [(&str, Spoil); 11] = [
        ("a height for some corners only", |house| house.rises.truncate(5)),
        ("a node that is not there", |house| house.ways[3] = 6),
        ("a way that ends beyond the last one", |house| house.way_ends[1] = 9),
        ("a face of two corners", |house| (house.ways, house.way_ends, house.faces) = (vec![0, 1], vec![2], vec![1])),
        ("a face without a way", |house| house.faces.push(2)),
        ("faces that go back", |house| house.faces.reverse()),
        ("ways that go back", |house| house.way_ends.reverse()),
        ("a corner higher than can be", |house| (house.top, house.rises[2]) = (30_000, 3000)),
        ("a roof that goes down below the floor", |house| house.rises[2] = -91),
        ("a floor above the walls", |house| house.bottom = 101),
        ("no outline", |house| (house.corners, house.ends) = Default::default()),
    ];
    for (what, spoil) in broken {
        let mut house = gabled();
        spoil(&mut house);
        assert_eq!(house.mesh(true, [0; 2]).err(), Some(Why::Broken), "{what}");
    }
    // Whatever it is, there is an end, and nobody writes where he should not.
    let mut random = Random(6);
    let mut some = 0;
    for round in 0..60_000 {
        let (mut house, _) = landscape(&mut random);
        for _ in 0..1 + round % 4 {
            let number = random.below(40) as u16;
            let mut some = |numbers: &mut Vec<u16>| match random.below(3) {
                0 => numbers.push(number),
                1 => drop(numbers.pop()),
                _ if numbers.is_empty() => {}
                _ => {
                    let i = random.below(numbers.len() as i32) as usize;
                    numbers[i] = number;
                }
            };
            match round / 4 % 7 {
                0 => some(&mut house.ends),
                1 => some(&mut house.ways),
                2 => some(&mut house.way_ends),
                3 => some(&mut house.faces),
                4 => drop(house.nodes.pop()),
                5 => drop(house.rises.pop()),
                _ => house.normals.push([number as i8, 0]),
            }
        }
        some += usize::from(house.mesh(true, [0; 2]).is_ok());
    }
    println!("{some} of 60000 are something all the same");
    assert!((1000..50_000).contains(&some), "{some}");
}
