//! Land in the picture is where land is on the Earth.
//!
//! What a pixel has to show is asked of Natural Earth's own polygons, in latitude
//! and longitude, with rays through the pixel (`e2e::land`). That shares nothing
//! with how the engine does it: neither the cube nor the tiles, nor the counting.
//! Close to the ground, where those polygons are too coarse to see their ends, it is
//! asked of the outlines in the tiles, still with rays.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::Engine;
use atlas_frame::{Features, View};
use atlas_geo::cube::Tile;
use atlas_geo::mosaic::{Cover, STEPS};
use atlas_geo::{Areas, Geodetic, Place, WGS84_A, WGS84_B, ecef_to_geodetic};
use atlas_globe::{ALBEDO, LAND_ALBEDO};
use atlas_math::{DQuat, DVec3};
use e2e::land::{Comparison, Expected, Map, Pixels as Size, World, land_in, seen_in, shoot_land, something_else_near};
use e2e::land::{anywhere, by_an_edge, engine_with, exposure_of_its_own, from, lit, turned};
use e2e::{Rng, gpu_lock, reference};

/// Nothing but land on the whole Earth, and no picture shows anything else: between
/// two tiles, on one face of the cube or on two, of one level or of two, nothing is
/// open, and nothing at the horizon.
///
/// But for a sample now and then that the driver leaves out where it cuts triangles off
/// (`Comparison::add`): in the middle of the picture, away from where that is, there is none.
#[test]
fn e2e_a_world_without_sea_shows_none() {
    let _gpu = gpu_lock();
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let (mut judged, mut tiles, mut left_out) = (0, 0, 0);
    for (levels, views, (w, h)) in
        [(7, 480, (320, 240)), (16, 160, (320, 240)), (2, 80, (240, 320)), (4, 80, (96, 128)), (7, 48, (1080, 1200))]
    {
        let world = World::without_sea(levels);
        let mut eng = engine_with(&world, (w, h));
        for n in 0..views {
            let view = anywhere(&mut rng, n, (w, h));
            let (shot, drawn) = shoot_land(&mut eng, &view, &world, Features::LAND, 0);
            tiles += drawn;
            for (i, pixel) in shot.rgba.iter().enumerate() {
                let Some(land) = land_in(*pixel) else { continue };
                let (x, y) = (i as u32 % w, i as u32 / w);
                let whole = (land - 1.0).abs() < 0.02;
                let middle = (w / 4..3 * w / 4).contains(&x) && (h / 4..3 * h / 4).contains(&y);
                assert!(whole || (!middle && land > 0.7), "{levels} levels, view {n}, {view:?}: pixel {x}, {y}: {land} of it is land");
                (judged, left_out) = (judged + 1, left_out + u32::from(!whole));
            }
        }
    }
    assert!(judged > 70_000_000 && tiles > 7000, "{judged} pixels, {tiles} tiles");
    assert!(left_out <= 4, "{left_out} of {judged} pixels are open");
}

/// The horizon through a telescope, over the border of a tile that is just behind it. The
/// ground has to go on there: a border is drawn as straight lines, which close to the ground
/// are longer than it is to the horizon.
#[test]
fn e2e_the_horizon_is_closed_through_a_telescope() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let world = World::without_sea(7);
    let mut eng = engine_with(&world, size);
    let mut rng = Rng(0x7e1e_5c09);
    let on_earth = |s: DVec3| s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
    let (mut edge, mut left_out) = (0, 0);
    for n in 0..1000 {
        // A tile of the last level, and a place up to half a tile beside it, on the same face.
        let [x, y] = [(); 2].map(|()| 1 + rng.next_u64() as u32 % 62);
        let tile = Tile { level: 6, face: (n % 6) as u8, x, y };
        let (beside, along) = (rng.range(0.0, 0.5), rng.range(0.0, 1.0));
        let under = on_earth(tile.at(-beside, along));
        let up = under.normalize();
        // From 2 m to 10 km up, across the border to the horizon.
        let height = 10f64.powf(rng.range(0.3, 4.0));
        let across = on_earth(tile.at(1.0, rng.range(0.0, 1.0))) - under;
        let ahead = (across - up * across.dot(up)).normalize();
        let dip = (WGS84_A / (WGS84_A + height)).acos();
        let fov = 10f64.powf(rng.range(-0.5, 1.3)).to_radians();
        let eye = under + up * height;
        let view = lit(Camera::look_at(eye, eye + ahead - up * dip.tan(), up, fov), size);
        let (shot, _) = shoot_land(&mut eng, &view, &world, Features::LAND, 0);
        for (i, pixel) in shot.rgba.iter().enumerate() {
            let Some(land) = land_in(*pixel) else { continue };
            assert!(land > 0.7, "view {n}, {view:?}: pixel {i}: {land} of it is land");
            left_out += u32::from(land < 0.98);
            edge += u32::from(i as u32 >= size.0 && land_in(shot.rgba[i - size.0 as usize]).is_none());
        }
    }
    assert!(edge > 300_000 && left_out <= 4, "{left_out} pixels are open, {edge} are at the horizon");
}

/// Close to the ground all of it is next to the horizon but for what is under the viewer's
/// feet, and so are the corners that are drawn. Coarse pixels are larger than the whole way
/// from there up to the viewer's own height: a tile's triangles were no more than lines, and
/// all land was sea in 121 of 200 views (64 x 64 pixels, 120 degrees, from half a metre). With
/// fine ones, 0.1 mm to 1 mm of the ground, a row or a column of them was open at the border of
/// the picture in up to 20 of 60 views. (Triangles began close to the viewer then, against both. They
/// begin in the middle of their square again: that is as good as any other place as long as every corner
/// stays below the viewer, and what is cut off beside the picture is not seen.)
#[test]
fn e2e_nothing_is_open_low_over_the_ground() {
    let _gpu = gpu_lock();
    let world = World::without_sea(7);
    let mut rng = Rng(0x10_5e1f);
    let (mut judged, mut left_out) = (0, 0);
    let mut look = |eng: &mut Engine, view: &View| {
        let (shot, _) = shoot_land(eng, view, &world, Features::LAND, 0);
        for (i, pixel) in shot.rgba.iter().enumerate() {
            let Some(land) = land_in(*pixel) else { continue };
            assert!(land > 0.7, "{view:?}: pixel {}, {}: {land} of it is land", i as u32 % view.width, i as u32 / view.width);
            (judged, left_out) = (judged + 1, left_out + u32::from(land < 0.98));
        }
    };

    // What it took to close them, each with views that nothing else closed: they were found among some
    // hundred thousand. For these three it was that the triangles of a square began close by, and not in
    // its middle.
    let recorded = [
        from(-19.9967, 163.6183, 2.0, [6.6133, -7.5008, 120.0], (64, 64)),
        from(49.7057, 47.6191, 2.0, [231.3871, -69.4655, 60.0], (1080, 2400)),
        from(-24.0497, -172.7038, 2.0, [94.0649, -88.4887, 10.0], (1080, 2400)),
        // Corners that are behind the viewer are rounded too.
        turned(32.230453, 16.779631, 2.0, [330.978162, -9.096188, 209.858654, 120.0], (160, 120)),
        // They stay farther below the viewer's height than they are moved when they are rounded.
        lit(
            Camera {
                pos: DVec3::new(1071114.3601751206, -4446001.162410046, 4431046.1678524455),
                orient: DQuat { x: 0.3719012744017091, y: 0.6506197220440069, z: -0.5284564256670535, w: -0.39889500568065034 },
                fov_y: 2.5102145347257987,
            },
            (1000, 64),
        ),
        lit(
            Camera {
                pos: DVec3::new(-4493300.585110142, 4493300.592054382, -546978.5472703169),
                orient: DQuat { x: 0.003086340886272937, y: -0.03774313530772936, z: -0.7618369691639826, w: 0.6466609332966646 },
                fov_y: 1.9558703340596038,
            },
            (64, 64),
        ),
        // One that is exactly beside the viewer, neither before nor behind them, would be a
        // thousand million pixels away. That is more than a GPU counts to.
        from(1.232_173e-6, 9.228_823e-7, 693.669_1, [0.0, 0.0, 63.459_1], (1000, 64)),
        from(1.7367420543726035e-5, 179.99999323533297, 201.41806129688496, [270.0, -0.08491789352048074, 10.363674280480339], (1000, 64)),
        from(-88.966982921513, 89.9943594969461, 167.6517468837104, [270.0, -1.1186753552346334, 2.387956714573751], (64, 1000)),
        from(-88.8535720103029, 180.0004696257466, 31.873269968135073, [90.0, -0.8961101306644736, 5.8427647667002], (240, 320)),
        from(-85.71596043944034, 0.005299788973240134, 469.7471236696982, [90.0, -1.2899651247198156, 1.4800361535102535], (64, 1000)),
    ];
    for view in &recorded {
        look(&mut engine_with(&world, (view.width, view.height)), view);
    }

    // Towards the horizon with coarse pixels, half of the views as one holds a camera and half
    // turned about, half of them where two faces of the cube meet; and anywhere below it with
    // fine ones.
    for (size, views) in [((64, 64), 480), ((160, 120), 320), ((320, 240), 160), ((1000, 64), 160)] {
        let mut eng = engine_with(&world, size);
        for n in 0..views {
            let far = 10f64.powf(rng.range(-8.0, -2.0));
            let under = if n % 4 < 2 { rng.direction() } else { by_an_edge(&mut rng, n / 4, far) };
            let place = ecef_to_geodetic(under * (WGS84_A / under.length()));
            let (height, fov) = (10f64.powf(rng.range(-0.3, 1.3)), rng.range(45.0, 140.0));
            let roll = rng.range(0.0, 360.0) * f64::from(n as u32 % 2);
            let look_at = [rng.range(0.0, 360.0), rng.range(-30.0, 5.0), roll, fov];
            look(&mut eng, &turned(place.lat.to_degrees(), place.lon.to_degrees(), height, look_at, size));
        }
    }
    let size = (1080, 2400);
    let mut eng = engine_with(&world, size);
    for _ in 0..50 {
        let (lat, lon) = (rng.range(-1.0, 1.0).asin().to_degrees(), rng.range(-180.0, 180.0));
        let look_at = [rng.range(0.0, 360.0), rng.range(-90.0, 0.0), rng.range(8.0, 30.0)];
        look(&mut eng, &from(lat, lon, 10f64.powf(rng.range(0.3, 1.0)), look_at, size));
    }
    // Straight along the sides of tiles from the middle of a face, which is where 0 or 180 degrees
    // or a quarter of a turn east or west meet the equator, or a pole: corners beside the viewer.
    for size in [(64, 1000), (1000, 64)] {
        let mut eng = engine_with(&world, size);
        for n in 0..240 {
            let beside = 10f64.powf(rng.range(-7.0, 1.0));
            let [north, east] = [(); 2].map(|()| rng.range(-1.0, 1.0) * beside);
            let turn = 90.0 * f64::from(n / 6 % 4);
            let (lat, lon) = match n % 6 {
                4 => (90.0 - north.abs(), turn),
                5 => (north.abs() - 90.0, turn),
                quarter => (north, 90.0 * f64::from(quarter) - 90.0 + if quarter == 3 { -east.abs() } else { east }),
            };
            let (height, fov) = (10f64.powf(rng.range(0.0, 4.0)), 10f64.powf(rng.range(0.0, 1.9)));
            let dip = (WGS84_A / (WGS84_A + height)).acos().to_degrees();
            look(&mut eng, &from(lat, lon, height, [90.0 * f64::from(n % 4), rng.range(-0.5, 0.3) * fov - dip, fov], size));
        }
    }
    assert!(judged > 120_000_000, "{judged} pixels");
    assert!(left_out <= 2, "{left_out} of {judged} pixels are open");
}

/// Some drivers cut a triangle off where the picture ends, and work out in 32 bits where that is. A side
/// of a tile has corners every 50 km, and may pass by right before the viewer's feet. What it was off by
/// there was some pixels, and by so many the land ended before the picture did: this driver left a
/// sample of 2,046 pixels in a row out, in the first of these pictures, and Mesa's for the CPU whole
/// columns of others. So land is drawn to twice as much as the picture, and where a GPU cannot draw that,
/// to some pixels more.
#[test]
fn e2e_land_goes_on_to_the_border_of_the_picture() {
    let _gpu = gpu_lock();
    let world = World::without_sea(7);
    let (mut judged, mut left_out) = (0, 0);
    let mut look = |eng: &mut Engine, view: &View| {
        let (shot, _) = shoot_land(eng, view, &world, Features::LAND, 0);
        let land = shot.rgba.iter().filter_map(|pixel| land_in(*pixel));
        let (all, open) = land.fold((0, 0), |(all, open), land| (all + 1, open + u32::from(land < 0.98)));
        (judged, left_out) = (judged + all, left_out + open);
    };
    // Exactly above a side, with the head on one side: the picture goes from the horizon to what is before
    // one's feet. As wide as this driver can draw it, so that there is room for more above and below it
    // only; and with room on all sides.
    let pos = DVec3::new(6298582.711570523, 0.0, -1000887.6033025748);
    let ahead = DVec3::new(-0.011129275652400877, 0.9999364826175555, 0.0017804364308942056);
    let up = DVec3::new(-0.157969077061837, 0.0, -0.9874440595255166);
    for size in [(8192, 16), (8000, 16), (6000, 16)] {
        look(&mut engine_with(&world, size), &lit(Camera::look_at(pos, pos + ahead, up, 0.11474091253018136), size));
    }
    // Beside a side, by up to 20 times as far as the viewer is up, which is 10 cm to 2 m, looking anywhere
    // below the horizon. A phone, a low picture, and a window that somebody has made as large as they like.
    // (That is an odd number of pixels, which get only some more around them.)
    let on_earth = |s: DVec3| s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
    let mut rng = Rng(0x51de);
    for (size, widest) in [((360, 800), 60.0), ((1440, 200), 60.0), ((641, 361), 100.0)] {
        let mut eng = engine_with(&world, size);
        for n in 0..120 {
            let [x, y] = [(); 2].map(|()| 1 + rng.next_u64() as u32 % 62);
            let tile = Tile { level: 6, face: (n % 6) as u8, x, y };
            let (height, along) = (10f64.powf(rng.range(-1.0, 0.3)), rng.range(0.0, 1.0));
            let beside = |part: f64| if n % 12 < 6 { tile.at(part, along) } else { tile.at(along, part) };
            let (side, inside) = (on_earth(beside(0.0)), on_earth(beside(1e-3)));
            let far = height * 10f64.powf(rng.range(-2.0, 1.3)) * if rng.unit() < 0.5 { -1.0 } else { 1.0 };
            let place = ecef_to_geodetic(side + (inside - side).normalize() * far);
            let look_at = [rng.range(0.0, 360.0), rng.range(-80.0, 0.0), rng.range(20.0, widest)];
            look(&mut eng, &from(place.lat.to_degrees(), place.lon.to_degrees(), height, look_at, size));
        }
    }
    assert!(judged > 60_000_000, "{judged} pixels");
    assert!(left_out <= 2, "{left_out} of {judged} pixels are open");
}

/// From so far away that the Earth is some pixels wide the ground has to go on far behind the
/// horizon, to be more than a pixel outside of the globe's edge: a world without sea shows none
/// there. But it must not go round the place opposite the viewer, nor pass right by it: then
/// land and sea changed places.
#[test]
fn e2e_land_keeps_its_place_from_far_away() {
    let _gpu = gpu_lock();
    // A view of an Earth so many pixels wide. Every other one is from above a place where tiles
    // meet, or next to it, and so is the place opposite the viewer.
    let far_away = |rng: &mut Rng, n: usize, size: Size, wide: f64| {
        let mut under = rng.direction();
        if n % 2 == 1 {
            let beside = 10f64.powf(rng.range(-5.0, -1.0));
            let mut near = || (rng.range(-2.0, 2.0).round() * 0.5 + rng.range(-1.0, 1.0) * beside).clamp(-1.0, 1.0);
            let mut p = [if n % 4 == 1 { 1.0 } else { -1.0 }, near(), near()];
            p.rotate_left(n / 4 % 3);
            under = DVec3::new(p[0] * WGS84_A, p[1] * WGS84_A, p[2] * WGS84_B);
        }
        let under = ecef_to_geodetic(under * (WGS84_A / under.length()));
        let look = [rng.range(0.0, 360.0), -90.0, rng.range(40.0, 100.0)];
        let pixel = 2.0 * (look[2] * 0.5).to_radians().tan() / f64::from(size.1);
        from(under.lat.to_degrees(), under.lon.to_degrees(), 2.0 * WGS84_A / (pixel * wide), look, size)
    };
    let mut rng = Rng(0xfa7_a3a7);

    let (world, size) = (World::without_sea(7), (64, 48));
    let mut eng = engine_with(&world, size);
    // From the 2000th on it is hardly there.
    let (mut tiny, mut seen) = (Rng(0x71_4e47), 0);
    for n in 0..2600 {
        let (rng, wide) = if n < 2000 {
            let wide = 10f64.powf(rng.range(0.7, 1.48));
            (&mut rng, wide)
        } else {
            let wide = tiny.range(1.0, 5.0);
            (&mut tiny, wide)
        };
        let view = far_away(rng, n, size, wide);
        let (shot, _) = shoot_land(&mut eng, &view, &world, Features::LAND, 0);
        let ground: Vec<f64> = shot.rgba.iter().filter_map(|pixel| land_in(*pixel)).collect();
        let open = ground.iter().filter(|land| **land < 0.98).count();
        assert_eq!(open, 0, "view {n}, {wide} pixels wide, {view:?}");
        seen += if n < 2000 { 0 } else { ground.len() };
    }
    assert!(seen > 3500, "{seen} pixels of an Earth 1 to 5 pixels wide");

    // From the Moon's distance on, through longer and longer lenses: somewhere on an Earth 30 to
    // 6000 pixels wide, or next to it, down to pixels of 3.3e-6 radians.
    let (mut at_the_edge, mut seen) = (0, 0);
    for n in 0..400 {
        let radii = 60.0 * 75f64.powf(tiny.unit());
        let wide = 30.0 * (6000.0f64.min(2.0 / (3.3e-6 * radii)) / 30.0).powf(tiny.unit());
        let up = tiny.direction();
        let aside = up.cross(tiny.direction()).normalize() * tiny.range(0.0, 1.05);
        let lens = 2.0 * (f64::from(size.1) / (radii * wide)).atan();
        let view = lit(Camera::look_at(up * (radii * WGS84_A), aside * WGS84_A, up.cross(tiny.direction()), lens), size);
        let (shot, _) = shoot_land(&mut eng, &view, &world, Features::LAND, 0);
        let ground: Vec<f64> = shot.rgba.iter().filter_map(|pixel| land_in(*pixel)).collect();
        let open = ground.iter().filter(|land| **land < 0.98).count();
        assert_eq!(open, 0, "view {n}, {radii} radii away, {wide} pixels wide, {view:?}");
        seen += ground.len();
        at_the_edge += usize::from(!ground.is_empty() && ground.len() < shot.rgba.len());
    }
    assert!(seen > 500_000 && at_the_edge > 150, "{seen} pixels, {at_the_edge} views of the edge");

    let (world, map, size) = (World::coarse(), Map::coarse(), (320, 240));
    let mut eng = engine_with(world, size);
    // In the middle of the globe, and at its edge, where a pixel is thousands of kilometres deep.
    let mut found = [(0, 0.0, 0.0, 0.0f64); 2];
    for n in 0..240 {
        let wide = 10f64.powf(rng.range(0.7, 1.48));
        let view = far_away(&mut rng, n, size, wide);
        let (shot, _) = shoot_land(&mut eng, &view, world, Features::LAND, 0);
        for (y, x) in (1..size.1 - 1).flat_map(|y| (1..size.0 - 1).map(move |x| (y, x))) {
            let Some(land) = land_in(shot.at(x, y)) else { continue };
            let edge = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].iter().any(|(x, y)| land_in(shot.at(*x, *y)).is_none());
            let more = land - seen_in(&view, [x as i32, y as i32], 8, |p| map.shows(p)).land;
            let (pixels, off, bias, worst) = &mut found[usize::from(edge)];
            (*pixels, *off, *bias, *worst) = (*pixels + 1, *off + more.abs(), *bias + more, worst.max(more.abs()));
        }
    }
    let [middle, edge] = found.map(|(n, off, bias, worst)| (n, off / f64::from(n), bias / f64::from(n), worst));
    assert!(middle.0 > 30_000 && middle.1 < 0.04 && middle.2.abs() < 0.003 && middle.3 < 0.8, "in the middle: {middle:?}");
    assert!(edge.0 > 8000 && edge.1 < 0.11 && edge.2.abs() < 0.02, "at the edge: {edge:?}");
}

#[test]
fn e2e_land_is_where_the_map_has_it() {
    let _gpu = gpu_lock();
    let (world, map) = (World::coarse(), Map::coarse());
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let mut found = Comparison::default();
    for size in [(320, 240), (240, 520)] {
        let mut eng = engine_with(world, size);
        for _ in 0..40 {
            let (lat, lon) = (rng.range(-1.0, 1.0).asin().to_degrees(), rng.range(-180.0, 180.0));
            let look = [rng.range(0.0, 360.0), rng.range(-90.0, -5.0), rng.range(20.0, 80.0)];
            let view = from(lat, lon, 10f64.powf(rng.range(5.2, 7.7)), look, size);
            let (shot, _) = shoot_land(&mut eng, &view, world, Features::LAND, 0);
            found.add(&view, &shot, |p| map.shows(p));
        }
    }
    assert!(found.all_clear() > 3_500_000 && found.coast > 55_000 && found.thin < 50, "{found:?}");
    // With four samples a pixel, which stand for a quarter of it each, no picture could be
    // right to less than some hundredths. But there is not more land than there should be,
    // nor less.
    assert!(
        found.off() < 0.032 && found.bias().abs() < 0.002,
        "a pixel at a coast is off by {}, all together by {}",
        found.off(),
        found.bias()
    );
}

/// Land and sea change places, and the coast stays: every sample is one or the other,
/// so the two pictures together are land once everywhere. Beside a tile of another
/// level one lies over the other by a hair, and a sample there can be land in both, but
/// never in neither.
#[test]
fn e2e_what_is_not_land_is_sea() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let world = World::shipped();
    let other = world.turned_inside_out();
    let mut engines = [engine_with(world, size), engine_with(&other, size)];
    let mut rng = Rng(0x0dd_ba11);
    let (mut judged, mut coast, mut twice, mut edge, mut left_out) = (0, 0, 0, 0, 0);
    for n in 0..240 {
        let view = anywhere(&mut rng, n, size);
        let [this, that] = [(0, world), (1, &other)].map(|(i, world)| shoot_land(&mut engines[i], &view, world, Features::LAND, 0).0);
        for i in 0..this.rgba.len() {
            let Some((a, b)) = land_in(this.rgba[i]).zip(land_in(that.rgba[i])) else { continue };
            // (The driver may leave a sample out, as above.)
            assert!(a + b > 0.73, "view {n}, {view:?}: pixel {i} is neither land nor sea: {a} and {b}");
            left_out += u32::from(a + b < 0.98);
            // At the edge of the globe samples in the sky have what is behind the horizon.
            let sky = |x: u32, y: u32| x < size.0 && y < size.1 && land_in(this.at(x, y)).is_none();
            let (x, y) = (i as u32 % size.0, i as u32 / size.0);
            edge += u32::from(sky(x.wrapping_sub(1), y) || sky(x + 1, y) || sky(x, y.wrapping_sub(1)) || sky(x, y + 1));
            judged += 1;
            coast += u32::from(a > 0.02 && a < 0.98);
            twice += u32::from(a + b > 1.02);
        }
    }
    assert!(judged > 5_000_000 && coast > 20_000 && edge > 20_000, "{judged} pixels, {coast} at a coast, {edge} at the edge");
    assert!(twice < coast / 100, "{twice} of {judged} pixels are land in both");
    assert!(left_out <= 2, "{left_out} of {judged} pixels are neither to the full");
}

/// A pixel at the edge of the globe shows the ground if its middle does, and some of its
/// samples are in the sky. All the same it shows as much land as there is on its own ground,
/// as nearly as those samples can tell. (So close to the edge a pixel may be a thousand
/// kilometres deep.)
#[test]
fn e2e_land_goes_on_to_the_edge_of_the_globe() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let world = World::shipped();
    let mut eng = engine_with(world, size);
    let mut rng = Rng(0xed_6e00);
    // From 2 m to 1 km, to 100 km, to 1000 km, and to 50,000 km.
    for (low, high) in [(0.3, 3.0), (3.0, 5.0), (5.0, 6.0), (6.0, 7.7)] {
        let (mut edge, mut off, mut bias, mut wrong, mut worst) = (0, 0.0, 0.0, 0, 0.0f64);
        for _ in 0..60 {
            let (lat, lon) = (rng.range(-1.0, 1.0).asin().to_degrees(), rng.range(-180.0, 180.0));
            let height = 10f64.powf(rng.range(low, high));
            // Towards the horizon.
            let dip = (WGS84_A / (WGS84_A + height)).acos().to_degrees();
            let look = [rng.range(0.0, 360.0), rng.range(-10.0, 10.0) - dip, rng.range(20.0, 60.0)];
            let view = from(lat, lon, height, look, size);
            let (shot, _) = shoot_land(&mut eng, &view, world, Features::LAND, 0);
            for (y, x) in (1..size.1 - 1).flat_map(|y| (1..size.0 - 1).map(move |x| (y, x))) {
                let Some(land) = land_in(shot.at(x, y)) else { continue };
                if [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].iter().all(|(x, y)| land_in(shot.at(*x, *y)).is_some()) {
                    continue;
                }
                let seen = seen_in(&view, [x as i32, y as i32], 8, |p| world.shows(p));
                if seen.ground == 1.0 {
                    continue;
                }
                let more = land - seen.land;
                (edge, off, bias) = (edge + 1, off + more.abs(), bias + more);
                (wrong, worst) = (wrong + u32::from(more.abs() > 0.5), worst.max(more.abs()));
            }
        }
        let [off, bias] = [off, bias].map(|all| all / f64::from(edge));
        assert!(
            edge > 7000 && off < 0.045 && bias.abs() < 0.006 && wrong < edge / 100 && worst < 0.99,
            "10^{low} to 10^{high} m: {edge} pixels are off by {off}, all together by {bias}, {wrong} by more than half, one by {worst}"
        );
    }
}

/// Close to the ground: a coast that is really there, seen from 30 m to 100 km above it
/// or beside it. The rays ask the outlines of the last level.
#[test]
fn e2e_a_beach_is_where_the_outlines_have_it() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let world = World::shipped();
    let mut eng = engine_with(world, size);
    let last = world.mosaic.levels() - 1;
    let beaches: Vec<usize> = world
        .mosaic
        .pieces()
        .iter()
        .enumerate()
        .filter(|(_, p)| p.tile.level == last && matches!(p.cover, Cover::Part { .. }))
        .map(|(i, _)| i)
        .collect();
    let mut rng = Rng(0xbeac_4000);
    let mut found = Comparison::default();
    for n in 0..60 {
        let piece = beaches[rng.next_u64() as usize % beaches.len()];
        let chain = world.mosaic.chains(piece).next().unwrap();
        let [x, y] = chain[chain.len() / 2].map(|at| f64::from(at) / f64::from(STEPS));
        let on_earth = |s: DVec3| s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
        let beach = on_earth(world.mosaic.pieces()[piece].tile.at(x, y));
        // Up to six times as far away as high, in any direction.
        let height = 10f64.powf(rng.range(1.5, 5.0));
        let up = beach.normalize();
        let side = up.cross(rng.direction()).normalize();
        let place = ecef_to_geodetic(beach + side * (height * rng.range(0.1, 6.0)));
        let eye = Camera::from_geodetic(Geodetic { height, ..place }, 0.0, 0.0, 0.0, 1.0).pos;
        // (Or what light is rounded by would be a part of the last number below.)
        let exposure = exposure_of_its_own(n);
        let view = View { exposure, ..lit(Camera::look_at(eye, beach, up, rng.range(20.0, 80.0).to_radians()), size) };
        let (shot, _) = shoot_land(&mut eng, &view, world, Features::LAND, 0);
        found.add(&view, &shot, |p| world.shows(p));
    }
    assert!(found.all_clear() > 3_500_000 && found.coast > 90_000 && found.thin < 300, "{found:?}");
    // (More than half of the pixels at a coast show places so close to a cut edge that the
    // outlines do not say on which side of it they are. The others do.)
    assert!(
        found.off() < 0.012 && found.bias().abs() < 0.001,
        "a pixel at a coast is off by {}, all together by {}",
        found.off(),
        found.bias()
    );
}

/// From afar coarser levels are drawn, from which most corners of a coast are gone and its
/// smallest islands. The rays ask the outlines of the last level all the same: nothing is
/// more than a pixel beside its place, or missing where one could see it.
#[test]
fn e2e_a_coast_from_afar_is_where_it_is_from_close_by() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let world = World::shipped();
    let mut eng = engine_with(world, size);
    let mut rng = Rng(0xfa4_c0a5);
    let mut found = Comparison::of_a_coarser_level();
    for _ in 0..100 {
        // From 100 km to 30,000 km, through anything from a wide lens to a telescope. In a
        // picture as small as this only the latter needs tiles that are not the largest.
        let under = rng.direction();
        let height = 10f64.powf(rng.range(5.0, 7.5));
        let horizon = (WGS84_A / (WGS84_A + height)).acos();
        let side = under.cross(rng.direction()).normalize();
        let angle = rng.range(0.0, 0.8 * horizon);
        let on_earth = |s: DVec3| s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B));
        let there = on_earth(under * angle.cos() + side * angle.sin());
        let fov = 10f64.powf(rng.range(0.3, 1.78)).to_radians();
        let view = lit(Camera::look_at(on_earth(under) + under * height, there, under.cross(side), fov), size);
        let (shot, _) = shoot_land(&mut eng, &view, world, Features::LAND, 0);
        found.add(&view, &shot, |p| world.shows(p));
    }
    assert!(found.all_clear() > 5_500_000 && found.coast > 120_000 && found.thin < 400, "{found:?}");
    assert!(
        found.off() < 0.042 && found.bias().abs() < 0.005,
        "a pixel at a coast is off by {}, all together by {}",
        found.off(),
        found.bias()
    );
}

/// An edge is straight in space, so its middle is under the ground: 49 m for one of 50 km.
/// Two coasts of 1100 km that are one straight line each are cut into so many edges that
/// nobody sees it: from 30 m to 3 km away they are where the map has them.
///
/// 60 views, and five more of the first 600: those in which the driver left out samples, 22
/// to 80 of them, before the shader rounded the corners of all triangles to a sixteenth of a
/// pixel (`Comparison::add` allows three in all).
#[test]
fn e2e_a_long_straight_coast_stays_on_the_ground() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    // Meridians on whole steps of the last level, 2^17 of which go from the middle of a face
    // of the cube to its edge: no corner is beside them.
    let coasts = [23_111.0, 47_713.0].map(|steps: f64| (steps / 131_072.0).atan().to_degrees());
    let [west, east] = coasts;
    let corners = [(-5.0, west), (-5.0, east), (5.0, east), (5.0, west)];
    let places = corners.map(|(lat, lon)| Place::from_degrees(lat, lon).unwrap());
    let areas = Areas::new(places.to_vec(), vec![4], vec![1]).unwrap();
    let (world, map) = (World::new(atlas_assembler::mosaic(&areas, 7).unwrap()), Map::new(&areas));
    let mut eng = engine_with(&world, size);
    let mut rng = Rng(0x57_4a16);
    let mut found = Comparison::default();
    for n in 0..600 {
        let height = 10f64.powf(rng.range(1.5, 3.5));
        let coast = Geodetic::from_degrees(rng.range(-4.5, 4.5), coasts[n % 2], 0.0);
        let beach = Camera::from_geodetic(coast, 0.0, 0.0, 0.0, 1.0).pos;
        let up = beach.normalize();
        let side = up.cross(rng.direction()).normalize();
        let place = ecef_to_geodetic(beach + side * (height * rng.range(0.1, 6.0)));
        let eye = Camera::from_geodetic(Geodetic { height, ..place }, 0.0, 0.0, 0.0, 1.0).pos;
        let view = lit(Camera::look_at(eye, beach, up, rng.range(20.0, 80.0).to_radians()), size);
        if n >= 60 && ![99, 112, 301, 406, 471].contains(&n) {
            continue;
        }
        let (shot, _) = shoot_land(&mut eng, &view, &world, Features::LAND, 0);
        found.add(&view, &shot, |p| map.shows(p));
    }
    assert!(found.all_clear() > 4_000_000 && found.coast > 60_000 && found.thin == 0, "{found:?}");
    assert!(
        found.off() < 0.03 && found.bias().abs() < 0.002,
        "a pixel at a coast is off by {}, all together by {}",
        found.off(),
        found.bias()
    );
}

/// A coast that goes through the middle of squares, where their triangles begin, and somebody right above it.
/// To them all triangles along it are lines, and which way round one goes hangs on the last sixteenth of a
/// pixel. This driver takes that from the three corners as it has rounded them, also where one is behind the
/// viewer, but draws what is left when it has cut that one off. So both have to be the same corners: when
/// those behind the viewer were not rounded in the shader, 31 to 348 pixels of each of these pictures were
/// land in place of sea, or sea in place of land.
#[test]
fn e2e_a_coast_right_below_the_viewer_is_a_line() {
    let _gpu = gpu_lock();
    let size = (64, 64);
    // Meridians again, 22.5 and 46.5 squares of the last level from the middle of a face, which has 128 of
    // them on each side of that.
    let coasts = [22.5f64, 46.5].map(|squares| (squares / 128.0).atan().to_degrees());
    let [west, east] = coasts;
    let corners = [(-5.0, west), (-5.0, east), (5.0, east), (5.0, west)];
    let places = corners.map(|(lat, lon)| Place::from_degrees(lat, lon).unwrap());
    let areas = Areas::new(places.to_vec(), vec![4], vec![1]).unwrap();
    let (world, map) = (World::new(atlas_assembler::mosaic(&areas, 7).unwrap()), Map::new(&areas));
    let mut eng = engine_with(&world, size);
    let mut found = Comparison::default();
    // Which coast, where on it, how high, and where to. Of 80 views made at random these are the ones in
    // which that decided about more than 30 pixels, and nothing else did (docs/parts/land.md, "Known flaws").
    for (coast, lat, height, look_at) in [
        (0, 0.56, 2.01, [174.82, -48.7, 0.0, 86.0]),
        (1, 0.46, 1.63, [180.07, -41.2, 136.8, 47.0]),
        (0, -4.02, 0.83, [0.01, -29.2, 0.0, 49.0]),
        (1, -4.09, 7.71, [0.0, -3.4, 271.6, 136.0]),
        (0, -3.36, 1.11, [5.27, -25.4, 0.0, 24.0]),
        (0, 4.34, 2.97, [179.98, -19.0, 0.0, 88.0]),
        (0, 4.33, 24.62, [180.03, -46.0, 0.0, 87.0]),
        (0, -2.75, 16.49, [179.9, 1.8, 0.0, 104.0]),
        (0, -4.12, 4.03, [179.26, 4.3, 0.0, 109.0]),
        (1, -1.23, 13.46, [179.65, -7.3, 45.2, 119.0]),
        (0, -0.17, 2.16, [4.92, -20.1, 0.0, 132.0]),
        (1, 2.85, 8.78, [7.69, -55.6, 67.7, 33.0]),
    ] {
        let view = turned(lat, coasts[coast], height, look_at, size);
        let (shot, _) = shoot_land(&mut eng, &view, &world, Features::LAND, 0);
        found.add(&view, &shot, |p| map.shows(p));
    }
    assert!(found.all_clear() > 30_000 && found.coast > 500, "{found:?}");
    assert_eq!((found.thin, found.left_out), (0, 0), "{found:?}");
}

/// What everybody can look up on another map.
#[test]
fn e2e_known_places_are_land_or_sea() {
    let _gpu = gpu_lock();
    let world = World::shipped();
    let size = (16, 16);
    let mut eng = engine_with(world, size);
    let land = [
        ("the Sahara", 23.0, 10.0),
        ("Moscow", 55.75, 37.6),
        ("Kansas", 38.5, -98.0),
        ("the Amazon", -5.0, -62.0),
        ("the Congo", 0.0, 22.0),
        ("Alice Springs", -23.7, 133.9),
        ("Siberia", 65.0, 110.0),
        ("Greenland", 72.0, -40.0),
        ("Antarctica", -82.0, 60.0),
        ("the South Pole", -90.0, 0.0),
        ("Iceland", 64.9, -18.5),
        ("Borneo", 1.0, 114.0),
        ("Madagascar", -19.0, 46.5),
        ("Tasmania", -42.0, 146.6),
    ];
    let sea = [
        ("the middle of the Pacific", 0.0, -140.0),
        ("the North Atlantic", 45.0, -35.0),
        ("the Indian Ocean", -20.0, 80.0),
        ("the South Atlantic", -35.0, -15.0),
        ("the Mediterranean", 34.0, 18.0),
        ("the Gulf of Mexico", 25.0, -90.0),
        ("the North Sea", 56.0, 3.0),
        ("the North Pole", 90.0, 0.0),
        ("the Tasman Sea", -38.0, 160.0),
        ("Hudson Bay", 60.0, -86.0),
        ("the Black Sea", 43.0, 34.0),
        ("the date line, north of Fiji", -10.0, 180.0),
    ];
    for (places, expected) in [(&land[..], 1.0), (&sea[..], 0.0)] {
        for &(name, lat, lon) in places {
            // From afar and from close by: other tiles, and other levels.
            for height in [2.0e7, 5.0e5, 1.0e4, 100.0, 2.0] {
                let view = from(lat, lon, height, [0.0, -90.0, 1.0], size);
                let (shot, _) = shoot_land(&mut eng, &view, world, Features::LAND, 0);
                let shown = land_in(shot.at(8, 8)).expect("the ground, in the light of the sun");
                assert!((shown - expected).abs() < 0.02, "{name}, from {height} m: {shown}");
            }
        }
    }
}

/// Land and sea in their own colours, under the lines of the graticule. With all else in
/// the picture the sea is what it is without land, and the light of the land comes through
/// the air as that of the sea does: less of it, and of blue the least.
#[test]
fn e2e_only_the_ground_changes_its_colour() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let world = World::shipped();
    let mut eng = engine_with(world, size);
    let mut rng = Rng(0xc0_1045);
    let (mut clear, mut on_a_line, mut thin, mut left_out) = ([0, 0], 0, 0, 0);
    for n in 0..24 {
        let (lat, lon) = (rng.range(-1.0, 1.0).asin().to_degrees(), rng.range(-180.0, 180.0));
        let look = [rng.range(0.0, 360.0), rng.range(-90.0, -20.0), rng.range(30.0, 70.0)];
        let mut view = from(lat, lon, 10f64.powf(rng.range(5.0, 7.5)), look, size);
        view.sun_dir = (view.camera.pos.normalize() + rng.direction() * 0.8).normalize();
        view.exposure = rng.range(0.3, 3.0) as f32;
        let graticule = n % 2 == 1;
        let features = if graticule { Features::GRATICULE } else { Features::NONE };
        let all = features.with(Features::ATMOSPHERE).with(Features::SUN).with(Features::AURORA);
        let mut shoot = |features| shoot_land(&mut eng, &view, world, features, 1).0;
        let (shot, with, without) = (shoot(features.with(Features::LAND)), shoot(all.with(Features::LAND)), shoot(all));
        let seen = Expected::new(&view, |p| world.shows(p));
        let right = |graticule| [ALBEDO, LAND_ALBEDO].map(|albedo| reference::render_with(&view, graticule, &|_| albedo));
        let (plain, lined) = (right(false), right(graticule));
        for (x, y) in (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))) {
            let pixel = [x as i32, y as i32];
            let Some(land) = seen.all_around(pixel, 2).filter(|_| seen.at(pixel).ground == 1.0) else { continue };
            // The soft edges of lines are not judged, and their middle to a quarter of its
            // contrast, as in `e2e_graticule_follows_geodetic_coordinates`.
            let rows = y.saturating_sub(1)..=(y + 1).min(size.1 - 1);
            let line_beside = { rows }.any(|y| (x.saturating_sub(1)..=(x + 1).min(size.0 - 1)).any(|x| lined[0].at(x, y).line > 0.0));
            let [plain, lined] = [&plain, &lined].map(|picture| picture[usize::from(land)].at(x, y));
            if line_beside && lined.line < 1.0 {
                continue;
            }
            let [shot, with, without] = [&shot, &with, &without].map(|shot| [0, 1, 2].map(|c| f64::from(shot.at(x, y)[c])));
            let near = |a: f64, b: f64, share: f64| (a - b).abs() <= 1.0e-4 + share * b;
            let own_colour = (0..3).all(|c| {
                let contrast = (lined.rgb[c] - plain.rgb[c]).abs();
                (shot[c] - lined.rgb[c]).abs() < 1.0e-4 + 0.004 * lined.rgb[c] + 0.25 * contrast
            });
            // How much of what the land gives off more than the sea arrives.
            let more = [0, 1, 2].map(|c| (LAND_ALBEDO[c] - ALBEDO[c]) * plain.rgb[c] / LAND_ALBEDO[c]);
            let [red, green, blue] = [0, 1, 2].map(|c| (with[c] - without[c]) / more[c]);
            let rest = match land {
                false => (0..3).all(|c| near(with[c], without[c], 0.003)),
                // (Not where it is dark, or a line.)
                true if line_beside || more[2].abs() < 0.02 => true,
                true => red < 1.01 && red > green - 0.01 && green > blue - 0.01 && blue > 0.0,
            };
            if !own_colour || !rest {
                // An island that all rays pass beside, but not the GPU's samples? Or a sample
                // that the driver has left out (`Comparison::add`)?
                let near = something_else_near(&view, pixel, land, |p| world.shows(p));
                let what = format!("{shot:?} instead of {:?}, {with:?} and without land {without:?}", lined.rgb);
                (thin, left_out) = (thin + u32::from(near), left_out + u32::from(!near));
                assert!(near || left_out <= 3, "view {n}, {view:?}: pixel {x}, {y}, land: {land}: {what}");
                continue;
            }
            *(if line_beside { &mut on_a_line } else { &mut clear[usize::from(land)] }) += 1;
        }
    }
    let enough = clear[0] > 500_000 && clear[1] > 200_000 && on_a_line > 10_000;
    assert!(enough && thin < 100, "{clear:?} at sea and on land, {on_a_line} on a line, {thin} thin");
}
