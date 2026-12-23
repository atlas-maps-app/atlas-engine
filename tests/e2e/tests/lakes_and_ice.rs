//! Lakes and ice in the picture are where they are on the Earth: lakes on the land, and
//! ice over everything.
//!
//! What a pixel has to show is asked of maps in latitude and longitude, or close to the
//! ground of the outlines in the tiles, with rays through the pixel, as in `land.rs`.
//! What has to be exact is shown with worlds that nobody lives on, in which a lake or a
//! glacier has the very outlines of the land.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::Settings;
use atlas_engine::vulkan_trace::answers::change_programs;
use atlas_frame::{Features, Layer, OutputMode};
use atlas_geo::mosaic::{Cover, Mosaic, STEPS};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, ecef_to_geodetic};
use atlas_globe::{ALBEDO, ICE_ALBEDO};
use atlas_land::paint;
use atlas_math::DVec3;
use e2e::land::{
    Comparison, Expected, Kind, World, all_seen_in, anywhere, engine_with, from, land_frame, land_in, lit, made_up, shares_in, shoot_land,
    turned,
};
use e2e::{Rng, Shot, gpu_lock, reference};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// Everything that there is on the ground.
const GROUND: Features = Features::LAND.with(Features::LAKES).with(Features::ICE);

/// Made-up lakes and ice on Natural Earth's land, seen from 160 km to 50,000 km. The maps are
/// asked that they were made from, in which many of them overlap.
#[test]
fn e2e_lakes_and_ice_are_where_the_map_has_them() {
    let _gpu = gpu_lock();
    let (world, maps) = made_up();
    let mut rng = Rng(0x1ce_5ca1e);
    let mut found = Comparison::but_for(4);
    for size in [(320, 240), (240, 520)] {
        let mut eng = engine_with(world, size);
        for _ in 0..30 {
            let (lat, lon) = (rng.range(-1.0, 1.0).asin().to_degrees(), rng.range(-180.0, 180.0));
            let look = [rng.range(0.0, 360.0), rng.range(-90.0, -5.0), rng.range(20.0, 80.0)];
            let view = from(lat, lon, 10f64.powf(rng.range(5.2, 7.7)), look, size);
            let (shot, _) = shoot_land(&mut eng, &view, world, GROUND, 0);
            found.add_all(&view, &shot, |p| maps.each_ref().map(|map| map.shows(p)));
        }
    }
    assert!(found.clear.iter().zip([1_600_000, 230_000, 500_000]).all(|(clear, least)| *clear > least), "{found:?}");
    assert!(found.coast > 140_000 && found.thin < 50, "{found:?}");
    // As right as land alone is (`e2e_land_is_where_the_map_has_it`).
    right_on_average(&found, 0.032, 0.002);
}

/// That in pixels where two kinds meet none of the three is off by more on average.
fn right_on_average(found: &Comparison, off: f64, bias: f64) {
    for kind in Kind::ALL {
        let (is_off, is_more) = (found.off_of(kind), found.bias_of(kind));
        assert!(is_off < off && is_more.abs() < bias, "{kind:?} is off by {is_off}, all together by {is_more}: {found:?}");
    }
}

/// A place on one of the outlines of the last level.
fn somewhere_on(mosaic: &Mosaic, rng: &mut Rng) -> DVec3 {
    loop {
        let i = rng.next_u64() as usize % mosaic.pieces().len();
        let piece = mosaic.pieces()[i];
        if piece.tile.level + 1 == mosaic.levels() && matches!(piece.cover, Cover::Part { .. }) {
            let chain = mosaic.chains(i).next().expect("an outline");
            let [x, y] = chain[chain.len() / 2].map(|at| f64::from(at) / f64::from(STEPS));
            return on_earth(piece.tile.at(x, y));
        }
    }
}

fn on_earth(s: DVec3) -> DVec3 {
    s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B))
}

/// Shores of lakes and edges of glaciers that are really there, seen from 30 m to 100 km above
/// them or beside them. The rays ask the outlines of the last level.
#[test]
fn e2e_shores_and_glaciers_are_where_the_outlines_have_them() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let world = World::everything();
    let mut eng = engine_with(world, size);
    let mut rng = Rng(0x0540_42e5);
    let mut found = Comparison::but_for(1);
    let layers = [&world.lakes, &world.ice].map(|layer| layer.as_ref().expect("a layer that ships"));
    for n in 0..60 {
        let there = somewhere_on(layers[n % 2], &mut rng);
        // Up to six times as far away as high, in any direction.
        let height = 10f64.powf(rng.range(1.5, 5.0));
        let up = there.normalize();
        let side = up.cross(rng.direction()).normalize();
        let place = ecef_to_geodetic(there + side * (height * rng.range(0.1, 6.0)));
        let eye = Camera::from_geodetic(Geodetic { height, ..place }, 0.0, 0.0, 0.0, 1.0).pos;
        let view = lit(Camera::look_at(eye, there, up, rng.range(20.0, 80.0).to_radians()), size);
        let (shot, _) = shoot_land(&mut eng, &view, world, GROUND, 0);
        found.add_all(&view, &shot, |p| world.layers_at(p));
    }
    assert!(found.clear.iter().zip([950_000, 1_750_000, 600_000]).all(|(clear, least)| *clear > least), "{found:?}");
    assert!(found.coast > 115_000 && found.thin < 300, "{found:?}");
    // As right as a beach is (`e2e_a_beach_is_where_the_outlines_have_it`).
    right_on_average(&found, 0.013, 0.001);
}

/// From afar coarser levels are drawn, from which the smallest lakes are gone and most corners of
/// the others. The rays ask the outlines of the last level all the same: nothing is more than a
/// pixel beside its place, or missing where one could see it.
#[test]
fn e2e_lakes_and_ice_from_afar_are_where_they_are_from_close_by() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let world = World::everything();
    let mut eng = engine_with(world, size);
    let mut rng = Rng(0xfa4_1a4e5);
    let mut found = Comparison::of_a_coarser_level();
    let layers = [&world.lakes, &world.ice].map(|layer| layer.as_ref().expect("a layer that ships"));
    for n in 0..60 {
        let there = somewhere_on(layers[n % 2], &mut rng);
        // From 100 km to 30,000 km, through anything from a wide lens to a telescope.
        let height = 10f64.powf(rng.range(5.0, 7.5));
        let horizon = (WGS84_A / (WGS84_A + height)).acos();
        let up = there.normalize();
        let side = up.cross(rng.direction()).normalize();
        let angle = rng.range(0.0, 0.8 * horizon);
        let under = up * angle.cos() + side * angle.sin();
        let fov = 10f64.powf(rng.range(0.3, 1.78)).to_radians();
        let view = lit(Camera::look_at(on_earth(under) + under * height, there, under.cross(side), fov), size);
        let (shot, _) = shoot_land(&mut eng, &view, world, GROUND, 0);
        found.add_all(&view, &shot, |p| world.layers_at(p));
    }
    assert!(found.clear.iter().zip([900_000, 2_000_000, 320_000]).all(|(clear, least)| *clear > least), "{found:?}");
    assert!(found.coast > 320_000 && found.thin < 1200, "{found:?}");
    // As right as a coast is from there (`e2e_a_coast_from_afar_is_where_it_is_from_close_by`).
    right_on_average(&found, 0.042, 0.005);
}

/// What everybody can look up on another map.
#[test]
fn e2e_known_lakes_islands_and_glaciers_are_there() {
    let _gpu = gpu_lock();
    let world = World::everything();
    let size = (16, 16);
    let mut eng = engine_with(world, size);
    // With at least 31 km of the same around them, which is as much as a pixel shows of the
    // ground from 20,000 km.
    let water = [
        ("Lake Superior", 47.7, -87.5),
        ("Lake Michigan", 43.5, -87.0),
        ("Lake Huron", 44.8, -82.4),
        ("Lake Victoria", -1.0, 33.0),
        ("Lake Ladoga", 60.8, 31.5),
        ("the Great Slave Lake", 61.7, -114.0),
        ("the Caspian Sea", 42.0, 51.0),
        // And the sea is still there.
        ("Hudson Bay", 60.0, -86.0),
        ("the North Pole", 90.0, 0.0),
        ("the Weddell Sea", -70.0, -40.0),
    ];
    let land = [("Kansas", 38.5, -98.0), ("the Sahara", 23.0, 10.0), ("Alice Springs", -23.7, 133.9), ("Moscow", 55.75, 37.6)];
    let ice = [
        ("Greenland", 72.0, -40.0),
        ("the South Pole", -90.0, 0.0),
        ("the Ross Ice Shelf", -81.0, -175.0),
        ("the Ronne Ice Shelf", -78.0, -60.0),
        ("the Amery Ice Shelf", -70.0, 71.5),
    ];
    // Smaller, so not from as far away.
    let smaller_water = [
        ("Lake Baikal", 53.5, 108.2),
        ("Lake Tanganyika", -6.5, 29.6),
        ("Lake Malawi", -12.0, 34.6),
        ("Lake Winnipeg", 52.5, -97.7),
        ("Lake Titicaca", -15.8, -69.4),
        ("Lake Inari", 69.0, 27.8),
        ("Lake Geneva", 46.45, 6.6),
        ("Saimaa", 61.3, 28.3),
    ];
    let smaller_land = [
        ("Jameson Land, in Greenland", 71.2, -23.5),
        ("Manitoulin Island, in Lake Huron", 45.75, -82.2),
        ("Isle Royale, in Lake Superior", 48.0, -88.85),
        ("Olkhon, in Lake Baikal", 53.15, 107.4),
        ("Samosir, in Lake Toba", 2.6, 98.83),
    ];
    let smaller_ice = [
        ("Vatnajokull", 64.4, -16.8),
        ("Austfonna", 79.8, 24.0),
        ("Novaya Zemlya", 76.0, 62.0),
        ("the Devon Ice Cap", 75.3, -82.0),
        ("the Penny Ice Cap", 67.2, -66.2),
        ("Jostedalsbreen", 61.7, 7.0),
        ("the Southern Patagonian Ice Field", -49.5, -73.4),
    ];
    let heights = [2.0e7, 5.0e5, 1.0e4, 100.0, 2.0];
    for (places, heights, expected) in [
        (&water[..], &heights[..], Kind::Water),
        (&land, &heights, Kind::Land),
        (&ice, &heights, Kind::Ice),
        (&smaller_water, &heights[1..], Kind::Water),
        (&smaller_land, &heights[1..], Kind::Land),
        (&smaller_ice, &heights[1..], Kind::Ice),
    ] {
        for &(name, lat, lon) in places {
            for &height in heights {
                let view = from(lat, lon, height, [0.0, -90.0, 1.0], size);
                let (shot, _) = shoot_land(&mut eng, &view, world, GROUND, 0);
                let shown = shares_in(shot.at(8, 8)).expect("the ground, in the light of the sun");
                assert!(shown[expected as usize] > 0.95, "{name}, from {height} m: {shown:?} (water, land, ice)");
            }
        }
    }
}

/// How much of every pixel is land in a picture without ice. `None` where there is no ground.
fn land_alone(shot: &Shot) -> Vec<Option<f64>> {
    shot.rgba.iter().map(|pixel| land_in(*pixel)).collect()
}

/// Lakes with the very outlines of the land take all of it away, and on a globe without sea they
/// leave land where the Earth has none: sample by sample, for a lake counts exactly as often as
/// the land under it, the other way round.
///
/// (But for a sample now and then that the driver leaves out where it cuts triangles off, as in
/// `e2e_what_is_not_land_is_sea`.)
#[test]
fn e2e_a_lake_takes_away_the_land_under_it_and_no_more() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let earth = World::shipped();
    let flooded = World::of(earth.mosaic.clone(), Some(earth.mosaic.clone()), None);
    let no_sea = World::of(World::without_sea(7).mosaic, Some(earth.mosaic.clone()), None);
    let mut engines = [earth, &flooded, &no_sea].map(|world| engine_with(world, size));
    let mut rng = Rng(0xf1_00d);
    let (mut judged, mut shore, mut twice, mut left_out, mut lakes) = (0, 0, 0, 0, 0);
    for n in 0..160 {
        let view = anywhere(&mut rng, n, size);
        let mut worlds = engines.iter_mut().zip([earth, &flooded, &no_sea]);
        let [alone, none, rest] = [(); 3].map(|()| {
            let (eng, world) = worlds.next().expect("three of them");
            land_alone(&shoot_land(eng, &view, world, GROUND, 0).0)
        });
        let settings = Settings { features: GROUND, tier: 0, output: OutputMode::LinearHdr };
        let frame = land_frame(&view, Some(&flooded), settings);
        assert_eq!(frame.tiles().len(), frame.tiles_of(Layer::Lakes).len(), "a lake for all land, but where neither is drawn");
        lakes += frame.tiles_of(Layer::Lakes).len();
        for (i, ((alone, none), rest)) in alone.iter().zip(&none).zip(&rest).enumerate() {
            let (Some(alone), Some(none), Some(rest)) = (alone, none, rest) else { continue };
            assert!(none.abs() < 0.02, "view {n}, {view:?}: {none} of pixel {i} is land under a lake");
            let both = alone + rest;
            assert!(both > 0.73, "view {n}, {view:?}: pixel {i} is land in neither: {alone} and {rest}");
            (judged, shore) = (judged + 1, shore + u32::from(*alone > 0.02 && *alone < 0.98));
            (twice, left_out) = (twice + u32::from(both > 1.02), left_out + u32::from(both < 0.98));
        }
    }
    assert!(judged > 8_000_000 && shore > 10_000 && lakes > 250, "{judged} pixels, {shore} at a shore, {lakes} tiles of lakes");
    assert!(twice < shore / 100, "{twice} of {judged} pixels are land in both");
    assert!(left_out <= 2, "{left_out} of {judged} pixels are land in neither to the full");
}

/// Ice with the very outlines of the land hides all of it, and shows wherever it was; ice where
/// the sea is hides that; and where ice is everywhere nothing else is seen, of land or of lakes.
#[test]
fn e2e_ice_covers_what_is_under_it_and_no_more() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let earth = World::shipped();
    let on_land = World::of(earth.mosaic.clone(), None, Some(earth.mosaic.clone()));
    let on_the_sea = World::of(earth.mosaic.clone(), None, Some(earth.turned_inside_out().mosaic));
    let everywhere = World::of(earth.mosaic.clone(), Some(earth.mosaic.clone()), Some(World::without_sea(7).mosaic));
    let mut engines = [earth, &on_land, &on_the_sea, &everywhere].map(|world| engine_with(world, size));
    let mut rng = Rng(0x1ce_c04e5);
    let (mut judged, mut coast, mut left_out, mut icy, mut both) = (0, 0, 0, 0, 0);
    for n in 0..160 {
        let view = anywhere(&mut rng, n, size);
        let mut worlds = engines.iter_mut().zip([earth, &on_land, &on_the_sea, &everywhere]);
        let [alone, on_land, on_the_sea, everywhere] = [(); 4].map(|()| {
            let (eng, world) = worlds.next().expect("four of them");
            shoot_land(eng, &view, world, GROUND, 0).0
        });
        for (i, pixel) in alone.rgba.iter().enumerate() {
            let Some(land) = land_in(*pixel) else { continue };
            let what = || format!("view {n}, {view:?}: pixel {i}, {land} of which was land");
            let shares = |shot: &Shot| shares_in(shot.rgba[i]).expect("the same ground");
            let (first, second, third) = (shares(&on_land), shares(&on_the_sea), shares(&everywhere));
            let ice = Kind::Ice as usize;
            assert!(first[Kind::Land as usize].abs() < 0.05 && (first[ice] - land).abs() < 0.05, "{}, under ice: {first:?}", what());
            assert!(second[Kind::Water as usize] < 0.27, "{}, and the sea under ice: {second:?}", what());
            // (Beside a tile of another level one sample may be both. There ice is seen.)
            let its_land = second[Kind::Land as usize];
            assert!(second[ice] > 0.95 - land, "{}, and the sea under ice: {second:?}", what());
            assert!(its_land < land + 0.05 && its_land > land - 0.27, "{}, and the sea under ice: {second:?}", what());
            assert!(third[ice] > 0.73, "{}, all under ice: {third:?}", what());
            (judged, coast) = (judged + 1, coast + u32::from(land > 0.02 && land < 0.98));
            left_out += u32::from(second[Kind::Water as usize] > 0.05) + u32::from(third[ice] < 0.95);
            icy += u32::from(first[ice] > 0.95);
            both += u32::from(its_land < land - 0.05);
        }
    }
    assert!(judged > 8_000_000 && coast > 10_000 && icy > 2_000_000, "{judged} pixels, {coast} at a coast, {icy} of ice");
    assert!(both < coast / 100, "{both} of {judged} pixels show ice on land without any, {coast} at a coast");
    assert!(left_out <= 3, "{left_out} of {judged} pixels are open");
}

/// A pixel at the edge of the globe shows as much ice as there is on its own ground, and as much
/// land, as nearly as those of its samples can tell that are not in the sky
/// (`e2e_land_goes_on_to_the_edge_of_the_globe` says why that is not simple).
///
/// The ice is made up, and all over the globe. Of the ice that ships most has long straight edges
/// near a pole, and in 60 views of those from 100 km to 1000 km there is 1.6% too little of it.
/// (Land in its place has 1.5%, in the same views.)
#[test]
fn e2e_ice_goes_on_to_the_edge_of_the_globe() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let (world, maps) = made_up();
    let mut eng = engine_with(world, size);
    let mut rng = Rng(0xed_6e1ce);
    // From 2 m to 1 km, to 100 km, to 1000 km, and to 50,000 km; how far they may be off, and all
    // together. (That is chance, for one coast may be in a hundred of these pixels. In eight other
    // sets of 60 views from 1 to 100 and to 1000 km it was up to 1%, more or less.)
    let heights = [(0.3, 3.0, 0.01, 0.006), (3.0, 5.0, 0.04, 0.018), (5.0, 6.0, 0.055, 0.006), (6.0, 7.7, 0.085, 0.006)];
    for (low, high, most, all_together) in heights {
        let (mut edge, mut both, mut wrong, mut off, mut bias) = (0, 0, 0, [0.0; 3], [0.0; 3]);
        for _ in 0..60 {
            let (lat, lon) = (rng.range(-1.0, 1.0).asin().to_degrees(), rng.range(-180.0, 180.0));
            let height = 10f64.powf(rng.range(low, high));
            // Towards the horizon.
            let dip = (WGS84_A / (WGS84_A + height)).acos().to_degrees();
            let look = [rng.range(0.0, 360.0), rng.range(-10.0, 10.0) - dip, rng.range(20.0, 60.0)];
            let view = from(lat, lon, height, look, size);
            let (shot, _) = shoot_land(&mut eng, &view, world, GROUND, 0);
            for (y, x) in (1..size.1 - 1).flat_map(|y| (1..size.0 - 1).map(move |x| (y, x))) {
                let Some(shown) = shares_in(shot.at(x, y)) else { continue };
                if [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].iter().all(|(x, y)| shares_in(shot.at(*x, *y)).is_some()) {
                    continue;
                }
                let seen = all_seen_in(&view, [x as i32, y as i32], 8, |p| maps.each_ref().map(|map| map.shows(p)));
                if seen.ground == 1.0 {
                    continue;
                }
                let more = [0, 1, 2].map(|kind| shown[kind] - seen.shares()[kind]);
                (edge, both) = (edge + 1, both + u32::from(seen.ice > 0.0 && seen.land > 0.0));
                wrong += u32::from(more.iter().any(|more| more.abs() > 0.55));
                for kind in 0..3 {
                    (off[kind], bias[kind]) = (off[kind] + more[kind].abs(), bias[kind] + more[kind]);
                }
            }
        }
        let [off, bias] = [off, bias].map(|all| all.map(|all: f64| all / f64::from(edge)));
        let what = format!("10^{low} to 10^{high} m: {edge} pixels, {both} of ice and land, {wrong} wrong");
        assert!(edge > 8500 && wrong < edge / 200 && (low < 5.0 || both > 200), "{what}");
        let right = off.iter().all(|off| *off < most) && bias.iter().all(|bias| bias.abs() < all_together);
        assert!(right, "{what}: they are off by {off:?} (water, land, ice), all together by {bias:?}");
    }
}

/// Low over the ground a pixel at the horizon has samples that find nothing, and those that are left
/// say what it is (`e2e_nothing_is_open_low_over_the_ground`). They do for ice as for land.
#[test]
fn e2e_ice_has_no_holes_low_over_the_ground() {
    let _gpu = gpu_lock();
    let everywhere = World::without_sea(7).mosaic;
    let world = World::of(everywhere.clone(), None, Some(everywhere));
    let mut rng = Rng(0x10_1ce);
    let (mut judged, mut left_out) = (0, 0);
    for size in [(64, 64), (320, 240)] {
        let mut eng = engine_with(&world, size);
        for _ in 0..200 {
            let height = 10f64.powf(rng.range(-0.3, 1.0));
            let look = [rng.range(0.0, 360.0), rng.range(-20.0, 5.0), rng.range(-180.0, 180.0), rng.range(20.0, 120.0)];
            let view = turned(rng.range(-80.0, 80.0), rng.range(-180.0, 180.0), height, look, size);
            let (shot, _) = shoot_land(&mut eng, &view, &world, GROUND, 0);
            for (i, shares) in shot.rgba.iter().enumerate().filter_map(|(i, pixel)| Some((i as u32, shares_in(*pixel)?))) {
                let ice = shares[Kind::Ice as usize];
                assert!(ice > 0.7, "{view:?}: pixel {}, {}: {ice} of it is ice", i % size.0, i / size.0);
                (judged, left_out) = (judged + 1, left_out + u32::from(ice < 0.95));
            }
        }
    }
    assert!(judged > 9_000_000 && left_out <= 2, "{left_out} of {judged} pixels are open");
}

/// One byte says for each pixel how many of its samples are land and how many are ice. A GPU may
/// keep the next number above or below the one it was given (Vulkan 1.3, 3.9.2), and so may the
/// mean of the four. Whatever it does with them, up to five steps of that byte, the picture is the
/// same to the last bit.
#[test]
fn e2e_ice_is_the_same_however_a_gpu_rounds_the_mask() {
    const PAINTED: [f32; 2] = [paint::LAND, paint::ICE];
    let _gpu = gpu_lock();
    let size = (320, 240);
    let (world, _) = made_up();
    let pictures = |off: [f32; 2]| {
        let changed = Arc::new(AtomicU32::new(0));
        let seen = changed.clone();
        let _otherwise = change_programs(move |program| {
            let mut other = program.to_vec();
            let paint = other.iter_mut().find_map(|word| {
                let which = PAINTED.iter().position(|painted| *word == painted.to_bits())?;
                Some((word, which))
            });
            let (word, which) = paint?;
            *word = (PAINTED[which] + off[which] / 255.0).to_bits();
            seen.fetch_add(1 << (8 * which), Ordering::Relaxed);
            Some(other)
        });
        let mut eng = engine_with(world, size);
        assert_eq!(changed.load(Ordering::Relaxed), 0x0101, "one program that paints land, and one that paints ice");
        let mut rng = Rng(0x0ff_5e7);
        let mut shots = Vec::new();
        for _ in 0..12 {
            let (lat, lon) = (rng.range(-1.0, 1.0).asin().to_degrees(), rng.range(-180.0, 180.0));
            let look = [rng.range(0.0, 360.0), rng.range(-90.0, -20.0), rng.range(30.0, 80.0)];
            let view = from(lat, lon, 10f64.powf(rng.range(5.5, 7.5)), look, size);
            shots.extend(shoot_land(&mut eng, &view, world, GROUND, 0).0.rgba);
        }
        shots
    };
    let right = pictures([0.0; 2]);
    // Samples of all three in a pixel, any number of each.
    let mut kinds = [0; 15];
    for shares in right.iter().filter_map(|pixel| shares_in(*pixel)) {
        let [_, land, ice] = shares.map(|share| (4.0 * share).round() as usize);
        kinds[land * (11 - land) / 2 + ice] += 1;
    }
    assert!(kinds.iter().all(|pixels| *pixels > 5), "{kinds:?}");
    for off in [[-5.0, -5.0], [5.0, 5.0], [-5.0, 5.0], [5.0, -5.0], [-1.0, 1.0]] {
        let other = pictures(off);
        let differ = right.iter().zip(&other).filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "pixels change if land and ice are painted {off:?} steps beside");
    }
}

/// Ice in its own colour, under the lines of the graticule too, in the light of any sun. With all
/// else in the picture its light comes through the air as that of the sea does: less of it, and of
/// blue the least.
#[test]
fn e2e_ice_has_its_own_colour_in_the_same_light() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let world = World::everything();
    let mut eng = engine_with(world, size);
    let mut rng = Rng(0xc0_10e1ce);
    let (mut clear, mut on_a_line) = (0, 0);
    for n in 0..12 {
        // Over Greenland, or Antarctica.
        let (lat, lon) =
            if n % 3 == 0 { (rng.range(66.0, 80.0), rng.range(-50.0, -30.0)) } else { (rng.range(-90.0, -72.0), rng.range(-180.0, 180.0)) };
        let look = [rng.range(0.0, 360.0), rng.range(-90.0, -40.0), rng.range(30.0, 60.0)];
        let mut view = from(lat, lon, 10f64.powf(rng.range(4.5, 6.5)), look, size);
        view.sun_dir = (view.camera.pos.normalize() + rng.direction() * 0.8).normalize();
        view.exposure = rng.range(0.3, 3.0) as f32;
        let graticule = n % 2 == 1;
        let features = if graticule { Features::GRATICULE } else { Features::NONE };
        let all = features.with(Features::ATMOSPHERE).with(Features::SUN).with(Features::AURORA);
        let mut shoot = |features| shoot_land(&mut eng, &view, world, features, 1).0;
        let (shot, with, without) = (shoot(features.with(GROUND)), shoot(all.with(GROUND)), shoot(all));
        let seen = Expected::of_all(&view, |p| world.layers_at(p));
        let [plain, lined] = [false, graticule].map(|lines| reference::render_with(&view, lines, &|_| ICE_ALBEDO));
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            let pixel = [x as i32, y as i32];
            if seen.only(pixel, 2) != Some(Kind::Ice) || seen.at(pixel).ground < 1.0 {
                continue;
            }
            // (As in `e2e_only_the_ground_changes_its_colour`.)
            let rows = y.saturating_sub(1)..=(y + 1).min(size.1 - 1);
            let line_beside = { rows }.any(|y| (x.saturating_sub(1)..=(x + 1).min(size.0 - 1)).any(|x| lined.at(x, y).line > 0.0));
            let (plain, lined) = (plain.at(x, y), lined.at(x, y));
            if line_beside && lined.line < 1.0 {
                continue;
            }
            let [shot, with, without] = [&shot, &with, &without].map(|shot| [0, 1, 2].map(|c| f64::from(shot.at(x, y)[c])));
            for c in 0..3 {
                let near = 1.0e-4 + 0.004 * lined.rgb[c] + 0.25 * (lined.rgb[c] - plain.rgb[c]).abs();
                assert!((shot[c] - lined.rgb[c]).abs() < near, "view {n}, {view:?}: pixel {x}, {y}: {shot:?} instead of {:?}", lined.rgb);
            }
            if line_beside {
                on_a_line += 1;
                continue;
            }
            clear += 1;
            let more = [0, 1, 2].map(|c| (ICE_ALBEDO[c] - ALBEDO[c]) * plain.rgb[c] / ICE_ALBEDO[c]);
            if more[2] > 0.02 {
                let [red, green, blue] = [0, 1, 2].map(|c| (with[c] - without[c]) / more[c]);
                let through_the_air = red < 1.01 && red > green - 0.01 && green > blue - 0.01 && blue > 0.0;
                assert!(through_the_air, "view {n}, {view:?}: pixel {x}, {y}: {red}, {green}, {blue} of its light arrives");
            }
        }
    }
    assert!(clear > 500_000 && on_a_line > 3000, "{clear} pixels of ice, {on_a_line} on a line");
}
