//! `buildings`: what the engine would draw of the buildings in a file of OpenStreetMap, and a file
//! of its own with them.

use atlas_assembler::buildings::{Buildings, Kind, Written, buildings, check, write};
use atlas_buildings::{Link, Mesh, Vertex, WORK, Why};
use atlas_gate::buildings::{File, Room, Solids};
use atlas_geo::Plane;
use atlas_geo::cube::Tile;
use std::fs;
use std::time::Instant;

/// As much as one block of a file may take unpacked. (They have 32 MB at most.)
const LIMIT: usize = 64 << 20;
/// So often everything is done to see how long it takes. The least of all counts: whatever takes
/// longer is something else that the machine does.
const TIMES: usize = 20;

/// The memory of a device that loads tiles. Nothing is added while it does.
struct Memory {
    room: Room,
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
    links: Vec<Link>,
}

/// What a device makes of tiles.
#[derive(Default)]
struct Made {
    meshes: usize,
    vertices: usize,
    triangles: usize,
    /// Those of curved roofs.
    curved: usize,
    /// Solids of which there is no mesh, and what the first of them is.
    without: usize,
    first: Option<String>,
}

/// Makes the meshes of a tile as a device does it: from the bits of a file, and a new one when one
/// is full.
fn meshes(file: &File, tile: Tile, mut solids: Solids, memory: &mut Memory, made: &mut Made) -> Result<(), String> {
    let (plane, steps) = (Plane::of(tile), file.steps(tile.level));
    let Memory { room, vertices, indices, links } = memory;
    let mut ground = 0;
    let mut mesh = Mesh::new(&mut *vertices, &mut *indices);
    let take = |made: &mut Made, mesh: &Mesh| {
        let curved = mesh.curved().len() / 3;
        made.meshes += 1;
        made.vertices += mesh.vertices().len();
        made.triangles += mesh.indices().len() / 3 + curved;
        made.curved += curved;
    };
    while let Some(next) = solids.next(room).map_err(|why| format!("{tile:?}: {why}"))? {
        let solid = &next.solid;
        if !next.joined {
            let [x, y] = solid.corners[0].map(|at| f64::from(at) / steps);
            ground = (plane.ground(x, y).unwrap_or(0.0) * steps).round() as i16;
        }
        // Whoever stands on the ground hides what is below.
        let mut added = mesh.add(solid, ground, solid.bottom > 0, links);
        if added == Err(Why::Full) {
            take(made, &mesh);
            mesh = Mesh::new(&mut *vertices, &mut *indices);
            added = mesh.add(solid, ground, solid.bottom > 0, links);
        }
        if let Err(why) = added {
            made.without += 1;
            made.first.get_or_insert_with(|| format!("{why:?}: {solid:?} in {tile:?}"));
        }
    }
    take(made, &mesh);
    Ok(())
}

/// The least time that something takes, in microseconds.
fn micros(mut what: impl FnMut() -> Result<(), String>) -> Result<f64, String> {
    let mut least = f64::INFINITY;
    for _ in 0..TIMES {
        let start = Instant::now();
        what()?;
        least = least.min(start.elapsed().as_secs_f64() * 1e6);
    }
    Ok(least)
}

fn say(built: &Buildings) {
    let c = built.counts;
    println!("buildings: {} outlines, {} of them of parts; something is made of {}", c.said, c.parts, c.built);
    println!(
        "buildings: left out: {} said twice, {} not closed, {} not there yet or not any more, {} in the ground, {} without a height, \
         {} empty, {} too large, {} because their parts are there",
        c.twice, c.open, c.gone, c.under, c.sheet, c.empty, c.huge, c.covered
    );
    println!(
        "buildings: of {} there is what their parts leave of them, and of {} that is as high as something else; {} parts are in no \
         building, and {} far from the one that a relation puts them to",
        c.rest, c.lowered, c.alone, c.apart
    );
    println!(
        "buildings: repaired: {} that cross or touch themselves; {} are in several pieces, and {} more were too thin",
        c.cut, c.parted, c.thin
    );
    println!("buildings: {} places say that they are one, and have no outline; relations name {} ways twice", c.points, c.repeated);
    println!("buildings: of {} nobody says how high they are, {} tags say nothing that can be meant", c.guessed, c.nonsense);
    let solids = || built.tiles.values().flatten().flat_map(|building| &building.solids);
    let mut roofs = c.roofs;
    roofs[Kind::Flat as usize] = solids().count() as u32 - c.roofs.iter().sum::<u32>();
    let roofs: Vec<String> = Kind::ALL.iter().zip(roofs).map(|(kind, n)| format!("{n} {kind:?}")).collect();
    println!("buildings: roofs: {}", roofs.join(", ").to_lowercase());
    println!("buildings: {} of the flat ones have a shape that is not known, {} one that cannot be made there", c.strange, c.plain);
    let corners: usize = solids().map(|solid| solid.corners.len()).sum();
    let count = built.tiles.values().map(Vec::len).sum::<usize>();
    println!("buildings: {count} buildings of {} solids with {corners} corners in {} tiles", solids().count(), built.tiles.len());
    let work = || solids().map(|solid| solid.view().work());
    let (most, all) = (work().max().unwrap_or(0), work().sum::<u64>());
    println!("buildings: work to cut them into triangles: {most} for one at most, of {WORK} that may be, and {all} for all");
}

/// Whether a file may leave: everything that was built is in it and nothing else, and a device can
/// make a mesh of each. Says what that costs. Whatever is wrong is counted, and said at the end.
fn judged(written: &Written, built: &Buildings) -> Result<(), String> {
    let file = &written.file;
    check(written, &built.tiles).map_err(|why| format!("buildings: what is written is not what is meant: {why}"))?;
    let count = built.tiles.values().map(Vec::len).sum::<usize>().max(1) as f64;
    println!("buildings: a file of {} bytes: {:.2} for a building", file.len(), file.len() as f64 / count);
    let open = || File::new(file, LIMIT).map_err(|why| format!("buildings: {why}"));
    let houses = open()?;
    // (A mesh has 65,535 corners at most, and three triangles share one at least.)
    let mut memory = Memory {
        room: Room::of(&houses.size),
        vertices: vec![Vertex::default(); 1 << 16],
        indices: vec![0; 3 << 18],
        links: vec![Link::default(); houses.size.links()],
    };
    let opened = micros(|| open().map(|_| ()))?;
    let read = micros(|| {
        for (tile, mut solids) in houses.tiles() {
            while solids.next(&mut memory.room).map_err(|why| format!("{tile:?}: {why}"))?.is_some() {}
        }
        Ok(())
    })?;
    let mut all = Made::default();
    let made = micros(|| {
        all = Made::default();
        houses.tiles().try_for_each(|(tile, solids)| meshes(&houses, tile, solids, &mut memory, &mut all))
    })?;
    let bytes = all.vertices * size_of::<Vertex>() + 3 * all.triangles * size_of::<u16>();
    println!(
        "buildings: {} meshes: {} vertices, {} triangles ({} of curved roofs), {bytes} bytes for a GPU: {:.0} for a building",
        all.meshes,
        all.vertices,
        all.triangles,
        all.curved,
        bytes as f64 / count
    );
    println!(
        "buildings: opened in {opened:.0} microseconds, read in {read:.0} ({:.2} a building), read and made into meshes in {made:.0} ({:.2})",
        read / count,
        made / count
    );
    match all.first {
        Some(first) => Err(format!("buildings: {} have no mesh. The first is {first}", all.without)),
        None => Ok(()),
    }
}

pub fn command(options: &[&str]) -> Result<(), String> {
    // (Whoever only wants to see what is in a map gets no file, so nobody has to know where it is
    // from.)
    let (from, to, notice) = match options {
        [from] => (from, None, "a file that is not kept"),
        [from, to, notice] => (from, Some(to), *notice),
        _ => {
            return Err("usage: cargo run --release -p xtask -- buildings <FILE.osm.pbf> [<TO.houses> <where the map comes \
                        from, its licence, and its day>]"
                .into());
        }
    };
    let bytes = fs::read(from).map_err(|e| format!("buildings: {from}: {e}"))?;
    let start = Instant::now();
    let built = buildings(&bytes, LIMIT).map_err(|why| format!("buildings: {from}: {why}"))?;
    println!("buildings: {from}: {} bytes, read in {:.2} s", bytes.len(), start.elapsed().as_secs_f64());
    say(&built);

    let written = write(&built.tiles, notice).map_err(|why| format!("buildings: {why}"))?;
    judged(&written, &built)?;
    if let Some(to) = to {
        fs::write(to, &written.file).map_err(|e| format!("buildings: {to}: {e}"))?;
        println!("buildings: written to {to}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::areas::tests::Folder;
    use atlas_assembler::buildings::{Building, Id, Solid};
    use atlas_geo::Place;
    use e2e::buildings::{Metres, NOTICE, read};
    use e2e::osm::Map;
    use std::collections::BTreeMap;

    /// As much as a device needs for a file.
    fn memory(file: &File) -> Memory {
        Memory {
            room: Room::of(&file.size),
            vertices: vec![Vertex::default(); 1 << 16],
            indices: vec![0; 3 << 17],
            links: vec![Link::default(); file.size.links()],
        }
    }

    /// Nine thousand huts in one tile have more corners than one mesh.
    #[test]
    fn what_is_written_is_what_is_on_the_map() {
        let (folder, mut map) = (Folder::new(), Map::default());
        let metres = Metres::around(Place::from_degrees(0.01, 0.01).unwrap());
        for i in 0..9000 {
            let [x, y] = [i % 100, i / 100].map(|at| 5.0 * f64::from(at) - 230.0);
            let hut = [[x, y], [x + 3.0, y], [x + 3.0, y + 2.0], [x, y + 2.0]].map(|p| metres.place(p));
            map.ring(&hut, &[("building", "hut"), ("height", "2.5")]);
        }
        fs::create_dir_all(&folder.0).unwrap();
        let [from, to] = ["huts.osm.pbf", "huts.houses"].map(|name| folder.0.join(name).to_str().unwrap().to_string());
        fs::write(&from, map.file()).unwrap();
        command(&[&from]).unwrap();
        // Nor is there one if nobody says where the map comes from.
        assert!(command(&[&from, &to]).is_err() && command(&[&from, &to, ""]).is_err());
        assert!(!fs::exists(&to).unwrap(), "nobody asked for a file");
        command(&[&from, &to, NOTICE]).unwrap();

        let file = fs::read(&to).unwrap();
        let file = File::new(&file, 1000).unwrap();
        assert_eq!(file.notice, NOTICE);
        let (tile, solids) = file.tiles().next().unwrap();
        let mut made = Made::default();
        meshes(&file, tile, solids, &mut memory(&file), &mut made).unwrap();
        // Two corners for each of the outline, and two triangles for each of its walls and for the roof.
        assert_eq!([made.meshes, made.vertices, made.triangles, made.curved], [2, 8 * 9000, 10 * 9000, 0]);
        assert_eq!((made.without, file.tiles().count()), (0, 1));
    }

    /// A hall of 3 km, and a tower on the middle of its roof.
    #[test]
    fn what_is_held_up_has_a_floor_and_stands_with_its_building() {
        let (mut map, metres) = (Map::default(), Metres::around(Place::from_degrees(0.01, 0.01).unwrap()));
        let block = |x: f64, long: f64| [[x, 0.0], [x + long, 0.0], [x + long, 40.0], [x, 40.0]].map(|p| metres.place(p));
        map.ring(&block(-1500.0, 3000.0), &[("building", "yes"), ("height", "10")]);
        map.ring(&block(0.0, 20.0), &[("building:part", "yes"), ("min_height", "10"), ("height", "30")]);
        let built = read(&map);
        let written = write(&built.tiles, NOTICE).unwrap();
        judged(&written, &built).unwrap();
        let file = File::new(&written.file, LIMIT).unwrap();
        let (tile, solids) = file.tiles().next().unwrap();
        let (mut made, mut memory) = (Made::default(), memory(&file));
        meshes(&file, tile, solids, &mut memory, &mut made).unwrap();
        // Two corners for each of both outlines and one more for each in the floor, two triangles for
        // each of their walls and for each of three faces.
        assert_eq!([made.vertices, made.triangles, made.without], [20, 2 * (8 + 3), 0]);
        // The ellipsoid is some steps lower at the end of the hall than in its middle. But the tower
        // begins just where the hall ends.
        let steps = file.steps(tile.level);
        let corner = |i: usize| memory.vertices[i].at.map(f64::from);
        let ground = |i: usize| (Plane::of(tile).ground(corner(i)[0] / steps, corner(i)[1] / steps).unwrap() * steps).round();
        assert!(ground(0) <= ground(8) - 2.0, "{} and {}", ground(0), ground(8));
        assert_eq!([corner(0)[2], corner(4)[2], corner(8)[2]], [0.0, 10.0, 10.0].map(|high| ground(0) + high * steps));
    }

    /// Nothing leaves that is not what was built, or of which a device can make no mesh.
    #[test]
    fn a_wrong_file_does_not_leave() {
        let one = |corners: [[i16; 2]; 4]| {
            let solid = Solid { corners: corners.to_vec(), ends: vec![4], bottom: 0, top: 100, guessed: false, roof: Default::default() };
            Building { id: Id::Way(i64::from(corners[1][0])), solids: vec![solid] }
        };
        let built = |all: Vec<Building>| Buildings {
            tiles: BTreeMap::from([(Tile { level: 14, face: 0, x: 0, y: 0 }, all)]),
            ..Buildings::default()
        };
        let [small, large] = [100, 200].map(|size| one([[0, 0], [size, 0], [size, size], [0, size]]));
        let good = built(vec![small.clone(), large]);
        let written = write(&good.tiles, NOTICE).unwrap();
        assert_eq!(judged(&written, &good), Ok(()));
        let why = judged(&written, &built(vec![small.clone()])).unwrap_err();
        assert!(why.contains("not what is meant"), "{why}");
        // Two walls that cross. The way round them is good enough for the file.
        let crossed = [130, 140].map(|x| one([[0, 100], [x, 0], [x, x], [0, 0]]));
        let bad = built([&[small][..], &crossed].concat());
        let why = judged(&write(&bad.tiles, NOTICE).unwrap(), &bad).unwrap_err();
        assert!(why.contains("2 have no mesh"), "{why}");
    }
}
