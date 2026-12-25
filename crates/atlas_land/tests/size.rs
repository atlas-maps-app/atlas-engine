//! What is counted for a tile is what is made for it.
#![forbid(unsafe_code)]

use atlas_geo::mosaic::Mosaic;
use atlas_geo::strokes::Strokes;
use atlas_land::size::Words;
use atlas_land::{Ground, Land, Lines, fans};

/// With each layer that ships there are as many words more as are counted for it.
#[test]
fn e2e_words_are_counted_as_they_are_made() {
    let file = |name: &str| std::fs::read(format!("{}/../../assets/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let [land, lakes, ice] = ["land", "lakes", "ice"].map(|name| atlas_gate::mosaic(&file(&format!("{name}.mosaic")), usize::MAX).unwrap());
    let [rivers, borders] = ["rivers", "borders"].map(|name| atlas_gate::strokes(&file(&format!("{name}.strokes")), usize::MAX).unwrap());
    let mut count = Words::default();
    let mut of_areas = |all: &Mosaic| (0..all.pieces().len()).map(|i| count.of_area(all, i)).sum::<usize>();
    let areas = [&land, &lakes, &ice].map(&mut of_areas);
    let mut of_lines = |all: &Strokes| (0..all.pieces().len()).map(|i| count.of_lines(all, i)).sum::<usize>();
    let lines = [&rivers, &borders].map(&mut of_lines);

    let made = |ground, lines| Land::with(ground, lines).unwrap().1.words().len();
    let mut ground = Ground { land: &land, lakes: None, ice: None };
    let mut all = vec![made(ground, Lines::default())];
    ground.lakes = Some(&lakes);
    all.push(made(ground, Lines::default()));
    ground.ice = Some(&ice);
    all.push(made(ground, Lines::default()));
    all.push(made(ground, Lines { rivers: Some(&rivers), ..Lines::default() }));
    all.push(made(ground, Lines { rivers: Some(&rivers), borders: Some(&borders), roads: None }));
    // Beside the land there are tiles that are covered as a whole, of three sizes, and behind all lines there
    // is one word more.
    let mut full = Vec::new();
    [4, 3, 2].iter().for_each(|squares| fans::full(1 << squares, &mut full));
    let more: Vec<usize> = all.windows(2).map(|two| two[1] - two[0]).collect();
    assert_eq!((all[0], more), (full.len() + areas[0], vec![areas[1], areas[2], lines[0] + 1, lines[1]]));
    assert!(areas.iter().chain(&lines).all(|words| *words > 100_000), "{areas:?} {lines:?}");
}
