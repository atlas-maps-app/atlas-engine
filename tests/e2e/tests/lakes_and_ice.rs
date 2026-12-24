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
use atlas_frame::{Features, Layer, OutputMode, View};
use atlas_geo::{Geodetic, WGS84_A, geodetic_to_ecef};
use atlas_globe::{ALBEDO, ICE_ALBEDO};
use atlas_land::paint;
use atlas_math::DVec3;
use e2e::land::{
    Comparison, Expected, Kind, Pixels, World, all_seen_in, anywhere, engine_with, exposure_of_its_own, from, land_frame, land_in, lit,
    made_up, shares_in, shoot_land, turned,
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
    // (`docs/parts/land.md`: an outline is drawn up to 0.7 pixels beside its place.)
    let mut found = Comparison::within(0.7);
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
    assert!(found.coast > 140_000 && found.thin < 50 && found.by_samples <= 4, "{found:?}");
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

/// A view of a place on an outline: its latitude and longitude, latitude, longitude and height of
/// the eye, and how far one sees up and down. In degrees, the height in metres.
///
/// The tests below drew theirs by lot among the pieces of the files, until those were made anew. Then
/// each was another one, there was less ice or water in all of them together than has to be looked
/// at, and that said nothing about the engine. So here they are, as they were drawn at first.
type Look = [f64; 6];

fn look([lat, lon, eye_lat, eye_lon, height, fov]: Look, up: impl Fn(DVec3, DVec3) -> DVec3, size: Pixels) -> View {
    let there = geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0));
    let eye = geodetic_to_ecef(Geodetic::from_degrees(eye_lat, eye_lon, height));
    lit(Camera::look_at(eye, there, up(there, eye), fov.to_radians()), size)
}

/// Lakes and ice in turn, from 30 m to 100 km high and up to six times as far away.
#[rustfmt::skip]
const FROM_CLOSE_BY: [Look; 60] = [
    [45.7907449, 58.909511, 44.8600954, 58.5616904, 19353.18, 35.69],
    [39.1670459, 95.4472426, 39.353412, 95.7785521, 5966.24, 79.78],
    [-0.0244471, 32.3791721, -0.1223337, 32.3278433, 2380.22, 23.15],
    [42.523889, 44.3080822, 42.6096819, 44.2962459, 1994.69, 60.21],
    [-0.5145959, 29.3444692, -0.4125684, 29.3180757, 6065.19, 64.92],
    [37.9466225, 70.861659, 37.9466254, 70.861037, 293.93, 50.2],
    [-30.6214045, 139.6309465, -30.9792699, 138.3817585, 28936.42, 40.74],
    [29.6648986, 101.872707, 29.6643609, 101.8730204, 48.76, 26.78],
    [60.0498197, -150.6668358, 58.8487402, -150.1079309, 33463.81, 47.05],
    [78.7446649, 20.5988346, 78.745071, 20.6015599, 77.22, 65.31],
    [44.576623, -100.6589228, 44.5765312, -100.6597545, 139.11, 67.94],
    [-48.5739635, -73.8308757, -48.3655608, -74.1301085, 7044.23, 28.14],
    [35.4738096, -104.2113733, 35.4733909, -104.2037292, 163.7, 28.65],
    [80.1214604, -93.2540744, 79.6804692, -93.1136093, 8500.71, 37.22],
    [34.6154575, 88.9335208, 34.6170882, 88.9297235, 136.5, 42.99],
    [-29.6719031, -69.3627513, -29.3521074, -68.9195354, 24693.04, 66.41],
    [-30.3406862, 140.0139747, -30.3407041, 140.0106819, 66.58, 28.0],
    [39.1034287, 67.6841155, 39.2607413, 68.9159489, 20931.81, 66.34],
    [53.4268383, -74.1332458, 53.4226029, -74.2490941, 9520.3, 34.66],
    [29.6648986, 101.872707, 29.7886333, 101.6842334, 4631.78, 53.96],
    [34.6154575, 88.9335208, 34.6149193, 88.9341251, 54.18, 62.04],
    [-69.5488338, 74.0122386, -69.5714777, 73.7799864, 1659.3, 60.63],
    [53.7837645, -89.6162808, 54.1363778, -90.1808633, 14862.31, 46.82],
    [-78.213573, -176.8686965, -78.2157412, -176.8722521, 1775.25, 65.43],
    [49.9483276, -90.9028414, 50.7708185, -90.5633144, 20405.34, 28.13],
    [-70.022689, -1.4742688, -69.9825125, -1.49508, 1454.28, 40.2],
    [50.5096555, 100.2116433, 50.504211, 100.2294279, 1425.62, 56.82],
    [57.3083218, -129.098403, 57.3085385, -129.1001255, 35.72, 42.04],
    [61.2221424, -117.4760362, 65.7019246, -122.6115413, 97825.27, 64.11],
    [29.912817, 94.4871446, 29.9212113, 94.4932975, 340.62, 66.28],
    [66.5543383, -122.7552654, 66.5518941, -122.7643097, 421.05, 33.41],
    [53.0732163, -128.1345333, 53.0799659, -128.140977, 158.72, 72.22],
    [48.8867558, 97.386859, 48.8984503, 97.3806341, 742.21, 31.49],
    [46.4490051, 10.6875294, 44.8805494, 8.3519758, 48864.54, 47.72],
    [52.9725935, -100.9944696, 52.89368, -101.3915571, 58676.09, 35.9],
    [-65.9727965, 52.2217859, -65.7558211, 52.0487896, 7370.04, 50.1],
    [40.406206, 70.342853, 40.1707488, 70.5830036, 47258.2, 54.67],
    [-69.1132154, 30.6951209, -69.1235188, 30.7156722, 1497.47, 36.19],
    [33.0449772, 119.2843144, 33.1021017, 119.3358238, 1491.15, 65.84],
    [54.1483536, -120.6031985, 54.1466131, -120.6078838, 76.71, 31.96],
    [42.6534524, -113.3160304, 46.1026123, -113.8311728, 64523.18, 63.03],
    [40.4587433, 74.5895356, 40.4853174, 74.6085045, 1572.82, 22.83],
    [48.7461826, -86.6318184, 48.7375708, -86.6214909, 443.01, 27.99],
    [70.4994546, -74.1549827, 70.4880257, -74.1928995, 376.34, 33.32],
    [37.4618222, -110.6877656, 37.2806918, -110.484545, 27613.7, 70.13],
    [35.1946359, 77.7009671, 35.1926449, 77.7003304, 38.36, 22.06],
    [-30.7017526, 25.7412657, -30.6942608, 25.8535352, 1924.97, 34.01],
    [-42.7935254, -72.4967567, -42.795151, -72.4947874, 55.23, 37.66],
    [26.2092573, -98.9834683, 26.2084511, -98.9829073, 43.57, 52.26],
    [-76.3104934, -54.3178173, -77.4934111, -52.7409074, 29591.22, 78.54],
    [33.1050848, -107.29666, 33.2540533, -106.6864787, 37897.8, 54.01],
    [-73.1625866, -85.8012515, -73.3470252, -85.9349446, 80777.21, 40.54],
    [31.7305173, 35.4765982, 31.7174846, 35.4732265, 277.4, 23.0],
    [-70.1404034, 161.5669583, -70.1241033, 161.5616187, 2953.13, 58.54],
    [59.242457, -138.1385392, 57.9582638, -138.5494727, 94038.88, 76.72],
    [57.4071755, -124.1542372, 57.3436342, -124.4545181, 10962.71, 79.62],
    [43.3204441, -119.1547652, 43.3052042, -119.1080495, 836.52, 43.71],
    [59.378331, -138.1143824, 62.3068162, -133.7695102, 75035.06, 38.34],
    [66.7138367, -69.9931101, 66.7898329, -69.5248222, 4254.19, 47.96],
    [-77.5726631, 174.0185203, -77.2860182, 175.0123927, 14204.59, 30.17],
];

/// The same from 100 km to 30,000 km, through anything from a wide lens to a telescope.
#[rustfmt::skip]
const FROM_AFAR: [Look; 60] = [
    [43.81378, 78.05363, 40.86117, 73.42498, 19440081.2, 32.867],
    [65.69423, -18.91784, 50.56904, -32.81823, 19161754.7, 35.255],
    [44.44627, -75.77036, 32.85888, -55.14353, 8612564.5, 26.074],
    [-29.6719, -69.36275, -35.98091, -62.18107, 410597.5, 39.748],
    [70.99884, -80.80828, 62.55603, -76.0797, 11042408.8, 4.549],
    [-44.50955, 168.41399, -29.40872, 110.18461, 18084873.2, 23.209],
    [-8.52836, 26.56785, 3.50611, 54.92927, 14271491.6, 6.195],
    [46.67889, 8.17094, 30.45401, 24.20218, 1361565.7, 4.812],
    [61.34011, -104.41709, 36.19928, -70.2524, 21312548.4, 14.671],
    [39.16705, 95.44724, 3.67496, 82.49712, 17336954.3, 13.854],
    [46.14933, 8.7632, 28.51857, 36.49769, 2112322.8, 26.708],
    [79.84774, 17.45011, 60.03759, -8.21837, 10143106.3, 3.744],
    [48.64155, 117.16971, 65.76203, 139.59399, 1131783.1, 49.847],
    [53.29767, -119.14957, 52.96826, -120.39869, 191677.0, 5.096],
    [44.74723, -86.1033, 48.68526, -84.19697, 560256.0, 27.792],
    [-73.30576, -127.11395, -75.19804, -122.49275, 667220.1, 7.505],
    [61.47226, 23.59019, 65.83441, 176.5578, 8853881.0, 57.409],
    [55.98598, -159.92473, 47.51387, -175.06154, 693697.3, 2.784],
    [51.04174, -73.19449, 45.24113, -72.14898, 691907.4, 22.503],
    [-69.48522, -72.96764, -71.10683, -46.46979, 21187468.5, 4.15],
    [66.94007, 30.72805, 73.8141, 14.01365, 141079.7, 18.857],
    [51.39556, -125.31053, 45.34406, -117.31231, 5210626.8, 2.02],
    [29.77947, 119.07872, 29.95946, 124.74927, 228136.8, 13.641],
    [-75.57504, -146.36349, -71.25596, -154.96468, 184641.1, 10.999],
    [68.4276, 151.64976, 34.0259, -161.18023, 10338280.6, 3.604],
    [-77.66826, 163.44525, -69.51841, -175.6017, 17931656.8, 9.718],
    [31.1739, 118.97344, 31.93488, 132.15244, 658030.5, 31.081],
    [-64.42706, -57.25837, -26.75738, -101.57922, 18246880.0, 21.506],
    [65.91323, -124.78995, 52.67545, -122.15103, 392756.6, 27.39],
    [31.70518, 80.00192, 38.35999, 74.28272, 219936.9, 25.592],
    [39.26662, -4.78506, 47.46, 34.06379, 4144376.4, 3.62],
    [57.30832, -129.0984, 53.74397, -130.26742, 1481614.0, 4.012],
    [54.91414, 160.33424, 56.82761, -124.85758, 23898974.9, 4.677],
    [31.9855, 95.20412, 31.66043, 97.21503, 438356.1, 35.948],
    [-18.61449, -49.78864, -35.1881, -79.28944, 3232015.8, 35.848],
    [30.07338, 80.87755, 34.71634, 84.04008, 3872375.9, 17.937],
    [48.77862, -72.06701, 52.45214, -75.74376, 247858.2, 4.81],
    [64.6413, -16.57105, 67.32489, -8.04382, 4817574.6, 2.382],
    [-32.32862, -52.7111, -27.95539, -81.0602, 1775105.9, 2.901],
    [30.49749, 80.29429, 35.50309, 83.41102, 20847286.2, 58.474],
    [45.71715, 123.94517, 46.55669, 124.08563, 181259.8, 18.468],
    [-74.22499, -111.86441, -76.09022, -146.16098, 570442.2, 8.312],
    [51.30421, -93.2351, 79.96743, -125.78795, 1903936.4, 2.695],
    [82.16469, -43.04528, 81.87291, -48.36754, 396968.5, 30.242],
    [65.20665, 29.51384, 41.8723, 65.92863, 10803793.6, 4.659],
    [46.23864, -121.52683, 48.75238, -118.69541, 5226261.3, 8.483],
    [63.86303, 66.07078, 40.78123, 75.39418, 1541758.4, 3.18],
    [-43.75958, 169.99005, -43.71558, 169.95784, 120698.9, 12.936],
    [43.63363, -83.76111, 18.53831, -76.27639, 1800056.2, 10.594],
    [75.94329, -59.89361, 73.16851, -98.4811, 244377.8, 7.421],
    [50.2086, 64.16153, 32.96725, 50.36312, 1836543.0, 11.139],
    [31.09104, 95.56678, 26.74951, 98.58109, 811669.5, 59.628],
    [54.0579, -100.21681, 58.95913, -122.5162, 633493.4, 11.038],
    [67.87281, -32.17552, 67.85986, -31.62359, 17807558.4, 3.123],
    [38.94343, -120.0418, 49.65498, -76.98928, 10349560.9, 2.983],
    [42.52389, 44.30808, 30.26288, 63.65962, 872172.3, 59.985],
    [-22.52117, 129.10728, -28.02312, 130.16318, 223250.0, 20.019],
    [66.15699, -51.33588, 48.58261, -61.18099, 731045.7, 3.223],
    [43.08874, -79.07534, -2.72685, -64.88267, 6191467.2, 25.226],
    [-77.15379, -157.62174, -83.01259, -179.89868, 170309.9, 54.406],
];

/// Shores of lakes and edges of glaciers that are really there, seen from 30 m to 100 km above
/// them or beside them. The rays ask the outlines of the last level.
#[test]
fn e2e_shores_and_glaciers_are_where_the_outlines_have_them() {
    let _gpu = gpu_lock();
    let size = (320, 240);
    let world = World::everything();
    let mut eng = engine_with(world, size);
    // (`docs/parts/land.md`: an outline is drawn up to 0.7 pixels beside its place.)
    let mut found = Comparison::within(0.7);
    for (n, at) in FROM_CLOSE_BY.into_iter().enumerate() {
        // (With one exposure for all of them the last number below was what light is rounded by: with SwiftShader
        // from 0.0002 to 0.0018, by the exposure, and it is 0.0003 now. With Mesa's driver it was 0.00101.)
        let view = View { exposure: exposure_of_its_own(n), ..look(at, |there, _| there, size) };
        let (shot, _) = shoot_land(&mut eng, &view, world, GROUND, 0);
        found.add_all(&view, &shot, |p| world.layers_at(p));
    }
    assert!(found.clear.iter().zip([950_000, 1_750_000, 600_000]).all(|(clear, least)| *clear > least), "{found:?}");
    // (One pixel was let through here, however wrong. It is on a tongue of ice in the Andes that is
    // thinner than the distance of two rays. Each of its four samples has to be right now.)
    assert!(found.coast > 115_000 && found.thin < 300 && found.by_samples <= 1, "{found:?}");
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
    let mut found = Comparison::of_a_coarser_level();
    for at in FROM_AFAR {
        let view = look(at, |there, eye| there.cross(eye), size);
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
