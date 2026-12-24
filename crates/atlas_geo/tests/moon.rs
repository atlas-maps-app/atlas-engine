//! Where the Moon is, against a longer series and against published places.
//!
//! The reference is the whole of chapter 47 of Meeus, *Astronomical Algorithms*: 120 terms and nine
//! more, with nutation (chapter 22) and with the time that clocks were behind in every year. It is
//! held to the worked example of the book and to 92 places that the Jet Propulsion Laboratory
//! computes from its ephemeris DE441, which has nothing to do with any series.
//! `moon.rs` has the larger terms of the same tables, and simpler angles.
//!
//! The places are from <https://ssd.jpl.nasa.gov/horizons/>, target 301.
#![forbid(unsafe_code)]

use atlas_geo::moon::{MOON_RADIUS, moon_ecef};
use atlas_geo::sun::gmst;
use atlas_geo::{Geodetic, enu_basis, geodetic_to_ecef};
use atlas_math::DVec3;

/// How many times the Moon's elongation, the sun's anomaly, the Moon's anomaly and its distance
/// from the node, then the sine in millionths of a degree and the cosine in metres.
type Term = ([i32; 4], i32, i32);

/// Table 47.A.
#[rustfmt::skip]
const LONGITUDE: [Term; 60] = [
    ([0, 0, 1, 0], 6_288_774, -20_905_355), ([2, 0, -1, 0], 1_274_027, -3_699_111), ([2, 0, 0, 0], 658_314, -2_955_968),
    ([0, 0, 2, 0], 213_618, -569_925), ([0, 1, 0, 0], -185_116, 48_888), ([0, 0, 0, 2], -114_332, -3_149),
    ([2, 0, -2, 0], 58_793, 246_158), ([2, -1, -1, 0], 57_066, -152_138), ([2, 0, 1, 0], 53_322, -170_733),
    ([2, -1, 0, 0], 45_758, -204_586), ([0, 1, -1, 0], -40_923, -129_620), ([1, 0, 0, 0], -34_720, 108_743),
    ([0, 1, 1, 0], -30_383, 104_755), ([2, 0, 0, -2], 15_327, 10_321), ([0, 0, 1, 2], -12_528, 0), ([0, 0, 1, -2], 10_980, 79_661),
    ([4, 0, -1, 0], 10_675, -34_782), ([0, 0, 3, 0], 10_034, -23_210), ([4, 0, -2, 0], 8_548, -21_636), ([2, 1, -1, 0], -7_888, 24_208),
    ([2, 1, 0, 0], -6_766, 30_824), ([1, 0, -1, 0], -5_163, -8_379), ([1, 1, 0, 0], 4_987, -16_675), ([2, -1, 1, 0], 4_036, -12_831),
    ([2, 0, 2, 0], 3_994, -10_445), ([4, 0, 0, 0], 3_861, -11_650), ([2, 0, -3, 0], 3_665, 14_403), ([0, 1, -2, 0], -2_689, -7_003),
    ([2, 0, -1, 2], -2_602, 0), ([2, -1, -2, 0], 2_390, 10_056), ([1, 0, 1, 0], -2_348, 6_322), ([2, -2, 0, 0], 2_236, -9_884),
    ([0, 1, 2, 0], -2_120, 5_751), ([0, 2, 0, 0], -2_069, 0), ([2, -2, -1, 0], 2_048, -4_950), ([2, 0, 1, -2], -1_773, 4_130),
    ([2, 0, 0, 2], -1_595, 0), ([4, -1, -1, 0], 1_215, -3_958), ([0, 0, 2, 2], -1_110, 0), ([3, 0, -1, 0], -892, 3_258),
    ([2, 1, 1, 0], -810, 2_616), ([4, -1, -2, 0], 759, -1_897), ([0, 2, -1, 0], -713, -2_117), ([2, 2, -1, 0], -700, 2_354),
    ([2, 1, -2, 0], 691, 0), ([2, -1, 0, -2], 596, 0), ([4, 0, 1, 0], 549, -1_423), ([0, 0, 4, 0], 537, -1_117),
    ([4, -1, 0, 0], 520, -1_571), ([1, 0, -2, 0], -487, -1_739), ([2, 1, 0, -2], -399, 0), ([0, 0, 2, -2], -381, -4_421),
    ([1, 1, 1, 0], 351, 0), ([3, 0, -2, 0], -340, 0), ([4, 0, -3, 0], 330, 0), ([2, -1, 2, 0], 327, 0), ([0, 2, 1, 0], -323, 1_165),
    ([1, 1, -1, 0], 299, 0), ([2, 0, 3, 0], 294, 0), ([2, 0, -1, -2], 0, 8_752),
];
/// Table 47.B.
#[rustfmt::skip]
const LATITUDE: [Term; 60] = [
    ([0, 0, 0, 1], 5_128_122, 0), ([0, 0, 1, 1], 280_602, 0), ([0, 0, 1, -1], 277_693, 0), ([2, 0, 0, -1], 173_237, 0),
    ([2, 0, -1, 1], 55_413, 0), ([2, 0, -1, -1], 46_271, 0), ([2, 0, 0, 1], 32_573, 0), ([0, 0, 2, 1], 17_198, 0),
    ([2, 0, 1, -1], 9_266, 0), ([0, 0, 2, -1], 8_822, 0), ([2, -1, 0, -1], 8_216, 0), ([2, 0, -2, -1], 4_324, 0),
    ([2, 0, 1, 1], 4_200, 0), ([2, 1, 0, -1], -3_359, 0), ([2, -1, -1, 1], 2_463, 0), ([2, -1, 0, 1], 2_211, 0),
    ([2, -1, -1, -1], 2_065, 0), ([0, 1, -1, -1], -1_870, 0), ([4, 0, -1, -1], 1_828, 0), ([0, 1, 0, 1], -1_794, 0),
    ([0, 0, 0, 3], -1_749, 0), ([0, 1, -1, 1], -1_565, 0), ([1, 0, 0, 1], -1_491, 0), ([0, 1, 1, 1], -1_475, 0),
    ([0, 1, 1, -1], -1_410, 0), ([0, 1, 0, -1], -1_344, 0), ([1, 0, 0, -1], -1_335, 0), ([0, 0, 3, 1], 1_107, 0),
    ([4, 0, 0, -1], 1_021, 0), ([4, 0, -1, 1], 833, 0), ([0, 0, 1, -3], 777, 0), ([4, 0, -2, 1], 671, 0), ([2, 0, 0, -3], 607, 0),
    ([2, 0, 2, -1], 596, 0), ([2, -1, 1, -1], 491, 0), ([2, 0, -2, 1], -451, 0), ([0, 0, 3, -1], 439, 0), ([2, 0, 2, 1], 422, 0),
    ([2, 0, -3, -1], 421, 0), ([2, 1, -1, 1], -366, 0), ([2, 1, 0, 1], -351, 0), ([4, 0, 0, 1], 331, 0), ([2, -1, 1, 1], 315, 0),
    ([2, -2, 0, -1], 302, 0), ([0, 0, 1, 3], -283, 0), ([2, 1, 1, -1], -229, 0), ([1, 1, 0, -1], 223, 0), ([1, 1, 0, 1], 223, 0),
    ([0, 1, -2, -1], -220, 0), ([2, 1, -1, -1], -220, 0), ([1, 0, 1, 1], -185, 0), ([2, -1, -2, -1], 181, 0), ([0, 1, 2, 1], -177, 0),
    ([4, 0, -2, -1], 176, 0), ([4, -1, -1, -1], 166, 0), ([1, 0, 1, -1], -164, 0), ([4, 0, 1, -1], 132, 0), ([1, 0, -1, -1], -119, 0),
    ([4, -1, 0, -1], 115, 0), ([2, -2, 0, 1], 107, 0),
];

/// Year, month, day, hour and minute: universal time.
type Moment = [i64; 5];
/// When, two angles in degrees, and something about the distance.
type Seen = (Moment, f64, f64, f64);

/// Right ascension and declination, seen from the centre of the Earth, in degrees (apparent, from
/// the true equator and equinox of the date), and the distance in kilometres.
#[rustfmt::skip]
const PUBLISHED: [Seen; 92] = [
    ([1950, 1, 1, 0, 0], 58.45176, 24.15248, 399_626.0), ([1951, 2, 3, 5, 0], 271.47098, -28.50796, 364_984.0),
    ([1952, 9, 26, 16, 26], 271.50226, -27.36493, 375_235.0), ([1953, 5, 2, 12, 0], 260.18560, -26.75222, 384_519.0),
    ([1954, 5, 21, 3, 52], 276.84726, -24.12472, 394_177.0), ([1956, 1, 12, 15, 18], 287.15262, -19.96189, 405_831.0),
    ([1956, 9, 1, 0, 0], 106.64630, 19.13607, 364_452.0), ([1957, 9, 5, 2, 44], 298.50797, -15.87576, 401_757.0),
    ([1959, 4, 29, 14, 10], 306.32548, -14.25755, 380_857.0), ([1960, 1, 1, 12, 0], 318.91047, -12.48052, 368_390.0),
    ([1960, 12, 21, 1, 36], 307.77854, -16.09939, 360_900.0), ([1962, 8, 14, 13, 2], 305.72641, -18.87874, 366_868.0),
    ([1963, 5, 3, 0, 0], 162.04854, 11.50806, 399_110.0), ([1964, 4, 7, 0, 28], 310.41205, -21.02203, 392_639.0),
    ([1965, 11, 29, 11, 54], 322.35072, -20.17995, 404_792.0), ([1966, 9, 1, 12, 0], 356.88137, -5.78003, 406_282.0),
    ([1967, 7, 23, 23, 20], 332.64173, -16.07520, 392_900.0), ([1969, 3, 16, 10, 46], 336.13682, -12.52330, 373_592.0),
    ([1970, 1, 1, 0, 0], 188.93150, -6.34013, 391_986.0), ([1970, 11, 7, 22, 12], 335.15429, -9.98197, 368_692.0),
    ([1972, 7, 1, 9, 38], 335.27814, -6.75224, 380_869.0), ([1973, 5, 2, 12, 0], 32.87641, 18.03559, 362_707.0),
    ([1974, 2, 22, 21, 4], 340.77998, -2.87351, 398_252.0), ([1975, 10, 17, 8, 30], 351.04015, 1.04254, 406_039.0),
    ([1976, 9, 1, 0, 0], 245.37352, -18.79224, 372_067.0), ([1977, 6, 9, 19, 56], 1.84054, 2.71949, 395_025.0),
    ([1979, 2, 1, 7, 22], 7.88314, 1.47381, 369_991.0), ([1980, 1, 1, 12, 0], 89.72197, 18.98023, 386_733.0),
    ([1980, 9, 24, 18, 48], 6.82318, -1.11132, 357_539.0), ([1982, 5, 19, 6, 14], 6.26555, -2.81650, 376_999.0),
    ([1983, 5, 3, 0, 0], 290.38678, -24.13602, 402_600.0), ([1984, 1, 10, 17, 40], 13.02455, 0.54864, 400_745.0),
    ([1985, 9, 3, 5, 6], 22.65824, 7.88307, 403_276.0), ([1986, 9, 1, 12, 0], 129.31164, 23.70473, 396_194.0),
    ([1987, 4, 27, 16, 32], 29.54111, 14.06367, 388_000.0), ([1988, 12, 19, 3, 58], 31.93406, 17.46501, 372_527.0),
    ([1990, 1, 1, 0, 0], 328.48206, -11.83974, 380_750.0), ([1990, 8, 12, 15, 24], 32.01440, 18.54086, 371_222.0),
    ([1992, 4, 5, 2, 50], 34.71961, 18.24431, 385_035.0), ([1993, 5, 2, 12, 0], 170.45292, -1.47359, 364_268.0),
    ([1993, 11, 27, 14, 16], 43.60532, 18.22326, 401_068.0), ([1995, 7, 22, 1, 42], 55.94636, 17.47694, 404_061.0),
    ([1996, 9, 1, 0, 0], 21.72503, 7.68441, 373_708.0), ([1997, 3, 14, 13, 8], 65.80314, 16.59247, 385_043.0),
    ([1998, 11, 6, 0, 34], 68.15527, 16.93079, 360_502.0), ([2000, 1, 1, 12, 0], 222.45220, -10.90065, 402_417.0),
    ([2000, 6, 29, 12, 0], 64.35098, 17.29456, 362_801.0), ([2002, 2, 20, 23, 26], 66.16264, 20.14208, 388_674.0),
    ([2003, 5, 3, 0, 0], 56.07412, 19.67958, 405_600.0), ([2003, 10, 15, 10, 52], 76.42638, 25.25585, 404_738.0),
    ([2005, 6, 7, 22, 18], 88.58086, 28.12144, 400_768.0), ([2006, 9, 1, 12, 0], 253.49798, -27.80379, 387_071.0),
    ([2007, 1, 30, 9, 44], 97.18003, 28.15763, 384_267.0), ([2008, 9, 22, 21, 10], 100.06787, 26.36524, 371_063.0),
    ([2010, 1, 1, 0, 0], 104.46594, 23.49933, 359_365.0), ([2010, 5, 17, 8, 36], 99.41325, 23.52715, 372_391.0),
    ([2012, 1, 8, 20, 2], 103.04549, 20.42379, 388_553.0), ([2013, 5, 2, 12, 0], 313.59750, -11.94010, 374_365.0),
    ([2013, 9, 1, 7, 28], 112.68239, 16.91919, 403_887.0), ([2015, 4, 25, 18, 54], 124.04775, 14.80050, 398_407.0),
    ([2016, 9, 1, 0, 0], 156.16435, 9.13098, 391_566.0), ([2016, 12, 17, 6, 20], 131.82864, 15.59986, 373_684.0),
    ([2018, 8, 10, 17, 46], 130.97744, 18.36816, 358_072.0), ([2020, 1, 1, 12, 0], 354.74882, -7.79942, 404_414.0),
    ([2020, 4, 3, 5, 12], 129.28715, 21.42332, 373_520.0), ([2021, 11, 25, 16, 38], 136.49871, 21.84516, 397_317.0),
    ([2023, 5, 3, 0, 0], 189.43605, -1.66025, 392_094.0), ([2023, 7, 20, 4, 4], 147.42270, 17.98784, 406_300.0),
    ([2025, 3, 12, 15, 30], 156.58344, 12.04509, 397_284.0), ([2026, 9, 1, 12, 0], 28.41319, 16.65000, 376_409.0),
    ([2026, 11, 4, 2, 56], 161.41313, 6.59965, 380_446.0), ([2028, 6, 27, 14, 22], 161.02898, 3.80765, 367_512.0),
    ([2030, 1, 1, 0, 0], 235.60431, -22.15334, 364_497.0), ([2030, 2, 19, 1, 48], 160.54388, 2.89912, 373_571.0),
    ([2031, 10, 13, 13, 14], 165.85810, 1.02516, 394_240.0), ([2033, 5, 2, 12, 0], 87.30861, 18.59213, 378_174.0),
    ([2033, 6, 6, 0, 40], 176.46325, -0.63145, 404_228.0), ([2035, 1, 28, 12, 6], 187.52366, -1.10402, 389_709.0),
    ([2036, 9, 1, 0, 0], 288.23368, -19.71898, 404_034.0), ([2036, 9, 20, 23, 32], 191.73683, -0.47245, 365_769.0),
    ([2038, 5, 15, 10, 58], 189.48426, 1.48570, 362_928.0), ([2040, 1, 1, 12, 0], 125.35963, 23.54225, 403_877.0),
    ([2040, 1, 6, 22, 24], 190.77859, 0.39787, 384_310.0), ([2041, 8, 30, 9, 50], 197.33726, -5.50438, 402_675.0),
    ([2043, 4, 23, 21, 16], 206.32342, -12.83955, 405_356.0), ([2043, 5, 3, 0, 0], 323.73493, -18.47919, 383_332.0),
    ([2044, 12, 15, 8, 42], 215.02258, -18.75950, 393_645.0), ([2046, 8, 8, 20, 8], 219.57192, -20.90713, 373_508.0),
    ([2046, 9, 1, 12, 0], 169.00762, 0.70101, 358_340.0), ([2048, 4, 1, 7, 34], 219.11790, -19.23633, 363_553.0),
    ([2049, 11, 23, 19, 0], 220.56598, -17.34279, 378_705.0), ([2050, 1, 1, 0, 0], 15.92136, 10.45035, 378_709.0),
];

/// The same at moments that 92 dates do not find. An ephemeris of its own, fitted to DE441 (to 0.7 seconds of arc),
/// was asked for every six hours from 1950 to 2050: in the first row the Moon is furthest from where it
/// should be, in the second its distance is, and the others are among the worst of other decades.
#[rustfmt::skip]
const FURTHEST: [Seen; 6] = [
    ([1955, 12, 1, 0, 0], 86.063566, 22.559840, 358_048.0), ([1989, 4, 29, 0, 0], 313.351573, -19.486888, 376_775.2),
    ([1950, 1, 18, 12, 0], 303.217904, -24.791246, 380_059.6), ([2034, 5, 11, 12, 0], 322.707861, -11.194241, 382_485.0),
    ([2037, 2, 28, 18, 0], 145.207983, 15.292088, 357_867.5), ([2041, 9, 14, 12, 0], 45.729144, 18.314206, 373_244.0),
];

/// Azimuth from the north by the east, and elevation, without refraction, in degrees, and the
/// Moon's diameter in seconds of arc. From Tromso, Sydney, and the equator near Quito: latitude,
/// longitude and height.
#[rustfmt::skip]
const FROM_THE_GROUND: [([f64; 3], &[Seen]); 3] = [
    ([69.6492, 18.9553, 100.0], &[
    ([2023, 11, 23, 18, 0], 155.6209, 22.7038, 1945.4), ([2023, 11, 29, 5, 0], 264.6584, 31.3036, 1862.1),
    ([2023, 12, 4, 16, 0], 353.0671, -8.2497, 1768.9), ([2023, 12, 10, 3, 0], 108.1833, -12.4905, 1839.9),
    ([2023, 12, 15, 14, 0], 190.9587, -6.6093, 1940.9), ([2023, 12, 21, 1, 0], 289.7190, -2.4079, 1916.4),
    ([2023, 12, 26, 12, 0], 22.7957, 8.4947, 1842.7), ([2023, 12, 31, 23, 0], 119.6457, 23.0492, 1782.6),
    ([2024, 1, 6, 10, 0], 233.1258, -5.8957, 1829.7), ([2024, 1, 11, 21, 0], 316.8636, -42.4727, 1945.2),
    ([2024, 1, 17, 8, 0], 60.0142, -5.1586, 1927.1), ([2024, 1, 22, 19, 0], 150.3727, 45.8086, 1847.5),
    ([2024, 1, 28, 6, 0], 262.7447, 15.3913, 1776.3),
    ]),
    ([-33.8688, 151.2093, 50.0], &[
    ([1975, 3, 4, 9, 0], 156.0940, -31.7900, 1841.8), ([1979, 3, 12, 19, 24], 275.4667, -5.7630, 1773.0),
    ([1983, 3, 21, 5, 48], 23.4215, 29.5104, 1929.7), ([1987, 3, 29, 16, 12], 128.9044, -48.9064, 1868.4),
    ([1991, 4, 7, 2, 36], 245.7565, 5.1086, 1779.8), ([1995, 4, 15, 13, 0], 32.1758, 63.1376, 1998.8),
    ([1999, 4, 23, 23, 24], 113.1712, -55.1412, 1837.0), ([2003, 5, 2, 9, 48], 274.7175, -25.9361, 1752.9),
    ([2007, 5, 10, 20, 12], 22.2157, 67.8471, 1943.0), ([2011, 5, 19, 6, 36], 136.4742, -19.2642, 1912.7),
    ([2015, 5, 27, 17, 0], 256.3227, -20.3273, 1765.0), ([2019, 6, 5, 3, 24], 1.7092, 33.0435, 1945.5),
    ([2023, 6, 13, 13, 48], 102.4088, -35.9036, 1862.4), ([2027, 6, 22, 0, 12], 236.8299, -11.2713, 1761.6),
    ([2031, 6, 30, 10, 36], 323.9022, 68.2841, 1950.8), ([2035, 7, 8, 21, 0], 100.9314, -33.6323, 1912.6),
    ]),
    ([-0.2, -78.5, 2850.0], &[
    ([1955, 3, 4, 9, 0], 291.3000, -16.5551, 1901.4), ([1961, 6, 17, 17, 48], 69.1077, 42.9297, 1788.2),
    ([1967, 10, 2, 2, 36], 301.3797, -71.7919, 1938.3), ([1974, 1, 15, 11, 24], 193.6956, 74.7918, 1873.0),
    ([1980, 4, 30, 20, 12], 109.3643, -51.0095, 1770.5), ([1986, 8, 15, 5, 0], 239.4799, 24.7682, 1968.1),
    ([1992, 11, 28, 13, 48], 108.3358, -11.6500, 1795.3), ([1999, 3, 14, 22, 36], 253.3235, -23.2289, 1873.4),
    ([2005, 6, 28, 7, 24], 91.2658, 36.7517, 1932.0), ([2011, 10, 12, 16, 12], 309.4560, -69.1575, 1738.1),
    ([2018, 1, 26, 1, 0], 316.4057, 71.7368, 1954.7), ([2024, 5, 11, 9, 48], 37.0396, -54.1389, 1849.6),
    ([2030, 8, 25, 18, 36], 290.8276, 28.7763, 1824.1), ([2036, 12, 9, 3, 24], 76.9030, -13.7513, 1934.8),
    ([2043, 3, 25, 12, 12], 268.8671, -14.6500, 1782.5), ([2049, 7, 8, 21, 0], 110.2638, 50.5339, 1882.8),
    ]),
];

/// Seconds that clocks were behind an even time (terrestrial minus universal time), as observed
/// (<https://maia.usno.navy.mil/ser7/historic_deltat.data> and
/// <https://eclipse.gsfc.nasa.gov/SEhelp/deltaT.html>). Since 2017 it is 69.2 s as long as nobody
/// adds a leap second, and the published places take that for granted as well.
const CLOCKS: [(f64, f64); 11] = [
    (1950.0, 29.15),
    (1955.0, 31.07),
    (1960.0, 33.15),
    (1965.0, 35.74),
    (1970.0, 40.18),
    (1980.0, 50.54),
    (1990.0, 56.86),
    (2000.0, 63.83),
    (2010.0, 66.07),
    (2017.0, 69.18),
    (2051.0, 69.18),
];

fn behind(jd: f64) -> f64 {
    let year = 2000.0 + (jd - 2_451_545.0) / 365.25;
    let n = CLOCKS.iter().rposition(|(from, _)| *from <= year).unwrap_or(0).min(CLOCKS.len() - 2);
    let ((from, a), (to, b)) = (CLOCKS[n], CLOCKS[n + 1]);
    a + (b - a) * (year - from) / (to - from)
}

/// Seconds since the beginning of 1970, by the calendar.
fn unix([year, month, day, hour, minute]: Moment) -> f64 {
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 719_469;
    (days * 86_400 + hour * 3600 + minute * 60) as f64
}

fn julian_date(unix_seconds: f64) -> f64 {
    2_440_587.5 + unix_seconds / 86_400.0
}

/// Every 3.7 days from 1950 to 2050.
fn a_century() -> impl Iterator<Item = f64> {
    let (start, end) = (unix([1950, 1, 1, 0, 0]), unix([2050, 1, 1, 0, 0]));
    (0..).map(move |k| start + k as f64 * 3.7 * 86_400.0).take_while(move |t| *t < end)
}

/// The Moon of chapter 47 at a Julian Ephemeris Date: longitude and latitude in degrees from the
/// mean equinox of the date, and the distance in kilometres.
fn chapter_47(jde: f64) -> (f64, f64, f64) {
    let t = (jde - 2_451_545.0) / 36_525.0;
    let angle = |c: [f64; 4]| (c[0] + t * (c[1] + t * (c[2] + t * c[3]))).to_radians();
    let l = angle([218.316_447_7, 481_267.881_234_21, -0.001_578_6, 1.0 / 538_841.0]);
    let d = angle([297.850_192_1, 445_267.111_403_4, -0.001_881_9, 1.0 / 545_868.0]);
    let m = angle([357.529_109_2, 35_999.050_290_9, -0.000_153_6, 1.0 / 24_490_000.0]);
    let moon = angle([134.963_396_4, 477_198.867_505_5, 0.008_741_4, 1.0 / 69_699.0]);
    let f = angle([93.272_095, 483_202.017_523_3, -0.003_653_9, -1.0 / 3_526_000.0]);
    let (venus, jupiter) = (angle([119.75, 131.849, 0.0, 0.0]), angle([53.09, 479_264.29, 0.0, 0.0]));
    let third = angle([313.45, 481_266.484, 0.0, 0.0]);
    // The Earth's way around the sun becomes rounder.
    let e = 1.0 - 0.002_516 * t - 0.000_007_4 * t * t;
    let series = |terms: &[Term], wave: fn(f64) -> f64, amplitude: fn(&Term) -> i32| -> f64 {
        let one = |term: &Term| {
            let [nd, nm, nmoon, nf] = term.0.map(f64::from);
            amplitude(term) as f64 * e.powi(term.0[1].abs()) * wave(nd * d + nm * m + nmoon * moon + nf * f)
        };
        terms.iter().map(one).sum()
    };
    let longitude = series(&LONGITUDE, f64::sin, |term| term.1) + 3958.0 * venus.sin() + 1962.0 * (l - f).sin() + 318.0 * jupiter.sin();
    let latitude = series(&LATITUDE, f64::sin, |term| term.1) - 2235.0 * l.sin()
        + 382.0 * third.sin()
        + 175.0 * ((venus - f).sin() + (venus + f).sin())
        + 127.0 * (l - moon).sin()
        - 115.0 * (l + moon).sin();
    let distance = 385_000.56 + series(&LONGITUDE, f64::cos, |term| term.2) / 1000.0;
    ((l.to_degrees() + longitude * 1e-6).rem_euclid(360.0), latitude * 1e-6, distance)
}

/// Nutation in longitude, and the true tilt of the Earth's axis, in radians (chapter 22, good to
/// 0.5" and 0.1").
fn nutation(jde: f64) -> (f64, f64) {
    let t = (jde - 2_451_545.0) / 36_525.0;
    let angle = |a: f64, b: f64| (a + b * t).to_radians();
    let (node, sun, moon) = (angle(125.044_52, -1_934.136_261), angle(280.466_5, 36_000.769_8), angle(218.316_5, 481_267.881_3));
    let sway = -17.20 * node.sin() - 1.32 * (2.0 * sun).sin() - 0.23 * (2.0 * moon).sin() + 0.21 * (2.0 * node).sin();
    let nod = 9.20 * node.cos() + 0.57 * (2.0 * sun).cos() + 0.10 * (2.0 * moon).cos() - 0.09 * (2.0 * node).cos();
    let mean = 84_381.448 - 46.815 * t - 0.000_59 * t * t + 0.001_813 * t * t * t;
    ((sway / 3600.0).to_radians(), ((mean + nod) / 3600.0).to_radians())
}

fn direction(right_ascension: f64, declination: f64) -> DVec3 {
    let ((sin_a, cos_a), (sin_d, cos_d)) = (right_ascension.sin_cos(), declination.sin_cos());
    DVec3::new(cos_d * cos_a, cos_d * sin_a, sin_d)
}

/// The reference: the direction from the Earth's centre, by the true equator and equinox, and the
/// distance in kilometres.
fn reference(unix_seconds: f64) -> (DVec3, f64) {
    let jd = julian_date(unix_seconds);
    let jde = jd + behind(jd) / 86_400.0;
    let (longitude, latitude, distance) = chapter_47(jde);
    let (sway, tilt) = nutation(jde);
    let v = direction(longitude.to_radians() + sway, latitude.to_radians());
    let (sin_e, cos_e) = tilt.sin_cos();
    (DVec3::new(v.x, v.y * cos_e - v.z * sin_e, v.y * sin_e + v.z * cos_e), distance)
}

/// From the stars to the ground: the Earth has turned by the apparent sidereal time.
fn over_the_ground(v: DVec3, unix_seconds: f64) -> DVec3 {
    let (sway, tilt) = nutation(julian_date(unix_seconds));
    let (sin, cos) = (gmst(unix_seconds) + sway * tilt.cos()).sin_cos();
    DVec3::new(v.x * cos + v.y * sin, v.y * cos - v.x * sin, v.z)
}

/// How far apart two directions are, in seconds of arc.
fn apart(a: DVec3, b: DVec3) -> f64 {
    a.cross(b).length().atan2(a.dot(b)).to_degrees() * 3600.0
}

/// The largest and the root mean square.
fn worst_and_usual(errors: &[f64]) -> (f64, f64) {
    let worst = errors.iter().fold(0.0f64, |worst, e| worst.max(e.abs()));
    (worst, (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt())
}

#[test]
fn the_reference_reproduces_published_places() {
    // Meeus, example 47.a: 1992 April 12, 0h dynamical time.
    let (longitude, latitude, distance) = chapter_47(2_448_724.5);
    assert!((longitude - 133.162_655).abs() < 1e-6 && (latitude + 3.229_126).abs() < 1e-6, "{longitude:.6} {latitude:.6}");
    assert!((distance - 368_409.7).abs() < 0.05, "{distance:.2} km");

    let (sky, km): (Vec<f64>, Vec<f64>) = PUBLISHED
        .iter()
        .map(|(moment, a, d, distance)| {
            let (seen, km) = reference(unix(*moment));
            (apart(seen, direction(a.to_radians(), d.to_radians())), km - distance)
        })
        .unzip();
    let ((sky, usual), (km, _)) = (worst_and_usual(&sky), worst_and_usual(&km));
    println!("the whole chapter against DE441: {sky:.1}\" at most, {usual:.1}\" rms; {km:.0} km");
    // The book promises 10" in longitude and 4" in latitude.
    assert!(sky < 12.0 && usual < 3.5 && km < 50.0, "{sky:.1}\" at most, {usual:.1}\" rms, {km:.0} km");
}

/// docs/parts/moon.md: measured 17.9" at worst, 7.8" in the root mean square, and 31 km.
#[test]
fn moon_is_within_its_documented_error_for_a_century() {
    let (sky, km): (Vec<f64>, Vec<f64>) = a_century()
        .map(|t| {
            let (truth, distance) = reference(t);
            let moon = moon_ecef(t);
            (apart(moon, over_the_ground(truth, t)), moon.length() / 1000.0 - distance)
        })
        .unzip();
    let ((worst, usual), (km, _)) = (worst_and_usual(&sky), worst_and_usual(&km));
    println!("moon, {} dates: {worst:.1}\" at most, {usual:.1}\" rms; {km:.0} km", sky.len());
    assert!(sky.len() > 9_000, "only {} dates", sky.len());
    assert!(worst < 18.5 && usual < 8.0 && km < 32.0, "{worst:.1}\" at most, {usual:.1}\" rms, {km:.0} km");
}

/// The same against what others publish, seen from the middle of the Earth.
#[test]
fn moon_stands_where_it_is_published_to_stand() {
    let (sky, km): (Vec<f64>, Vec<f64>) = PUBLISHED
        .iter()
        .map(|(moment, a, d, distance)| {
            let t = unix(*moment);
            let moon = moon_ecef(t);
            (apart(moon, over_the_ground(direction(a.to_radians(), d.to_radians()), t)), moon.length() / 1000.0 - distance)
        })
        .unzip();
    let ((worst, usual), (km, _)) = (worst_and_usual(&sky), worst_and_usual(&km));
    println!("moon against DE441: {worst:.1}\" at most, {usual:.1}\" rms; {km:.0} km");
    assert!(worst < 15.5 && usual < 8.5 && km < 70.0, "{worst:.1}\" at most, {usual:.1}\" rms, {km:.0} km");
}

/// docs/parts/moon.md: how far off it is at the worst of all moments in these hundred years.
#[test]
fn moon_is_nowhere_further_off_than_the_document_says() {
    let (mut worst, mut worst_km) = (0.0f64, 0.0f64);
    for (moment, a, d, distance) in FURTHEST {
        let t = unix(moment);
        let moon = moon_ecef(t);
        let off = apart(moon, over_the_ground(direction(a.to_radians(), d.to_radians()), t));
        let km = moon.length() / 1000.0 - distance;
        println!("{moment:?}: {off:.1}\", {km:.1} km");
        (worst, worst_km) = (worst.max(off), worst_km.max(km.abs()));
    }
    // (And not less: who mends that has to change what the document says.)
    assert!((21.5..23.0).contains(&worst) && (72.0..73.5).contains(&worst_km), "{worst:.1}\" and {worst_km:.1} km at most");
}

/// And as it is seen, from places on the ground: a degree beside where the middle of the Earth sees
/// it, and larger when it stands high.
#[test]
fn moon_is_seen_from_the_ground_where_it_is_published_to_be_seen() {
    let (mut sky, mut widths, mut parallax) = (Vec::new(), Vec::new(), 0.0f64);
    for ([lat, lon, height], rows) in FROM_THE_GROUND {
        let place = Geodetic::from_degrees(lat, lon, height);
        let (here, (east, north, up)) = (geodetic_to_ecef(place), enu_basis(place.lat, place.lon));
        for (moment, azimuth, elevation, width) in rows {
            let ((sin_a, cos_a), (sin_e, cos_e)) = (azimuth.to_radians().sin_cos(), elevation.to_radians().sin_cos());
            let published = north * (cos_e * cos_a) + east * (cos_e * sin_a) + up * sin_e;
            let moon = moon_ecef(unix(*moment));
            let seen = moon - here;
            sky.push(apart(seen, published));
            widths.push(2.0 * (MOON_RADIUS / seen.length()).asin().to_degrees() * 3600.0 - width);
            parallax = parallax.max(apart(seen, moon));
        }
    }
    let ((worst, usual), (width, _)) = (worst_and_usual(&sky), worst_and_usual(&widths));
    println!("{} times from the ground: {worst:.1}\" at most, {usual:.1}\" rms, its width {width:.2}\"", sky.len());
    assert!(sky.len() == 45 && parallax > 3500.0, "places that prove nothing: {parallax:.0}\"");
    assert!(worst < 18.5 && usual < 9.0 && width < 0.4, "{worst:.1}\" at most, {usual:.1}\" rms, its width {width:.2}\"");
}

/// Whatever the clock says, there is a Moon, about as far away as ever: 356,400 to 406,700 km
/// (<https://en.wikipedia.org/wiki/Orbit_of_the_Moon>).
#[test]
fn there_is_a_moon_at_any_time() {
    for k in 0..600 {
        let t = 1000.0 * 1.05f64.powi(k) * if k % 2 == 0 { 1.0 } else { -1.0 };
        let distance = moon_ecef(t).length() / 1000.0;
        assert!((356_300.0..406_800.0).contains(&distance), "{distance:.0} km at {t} s");
    }
    for t in [f64::from(f32::MAX), f64::from(f32::MIN), 1e30, -1e30] {
        assert!((350_000.0..420_000.0).contains(&(moon_ecef(t).length() / 1000.0)), "at {t} s");
    }
}
