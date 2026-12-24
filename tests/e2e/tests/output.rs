//! Output transforms: the SDR and HDR10 targets must be exactly the documented
//! encodings of the scene-linear image.
#![forbid(unsafe_code)]

use atlas_engine::PixelLayout;
use atlas_frame::{Features, OutputMode};
use atlas_math::DVec3;
use e2e::reference::{bt709_to_bt2020, pq_oetf, srgb_oetf, tonemap_aces};
use e2e::{engine, gpu_lock, light_of, orbit_view, sea_of_light, shoot, shoot_encoded, step_of_ten_bits};

const W: u32 = 200;
const H: u32 = 150;

fn scene(exposure: f32) -> atlas_frame::View {
    let mut v = orbit_view(15.0, 100.0, 2.8, 50.0, W, H, DVec3::new(-0.1, 0.9, 0.4));
    v.exposure = exposure;
    v
}

#[test]
fn e2e_sdr_output_is_tonemapped_srgb_of_linear() {
    let _gpu = gpu_lock();
    let view = scene(2.0);
    let linear = shoot(&mut engine(W, H, OutputMode::LinearHdr), &view, Features::ALL, 2);
    let sdr = shoot_encoded(&mut engine(W, H, OutputMode::SdrSrgb), &view, Features::ALL, 2);
    assert_eq!(sdr.len(), (W * H * 4) as usize);

    let mut worst = 0.0f64;
    let mut distinct = std::collections::BTreeSet::new();
    for (lin, enc) in linear.rgba.iter().zip(sdr.chunks_exact(4)) {
        for c in 0..3 {
            let expected = srgb_oetf(tonemap_aces(lin[c] as f64)) * 255.0;
            worst = worst.max((enc[c] as f64 - expected).abs());
            distinct.insert(enc[c]);
        }
        assert_eq!(enc[3], 255, "alpha");
    }
    // 0.5 is rounding; the rest covers the half-float quantisation of the
    // linear frame the expectation is computed from.
    assert!(worst <= 1.5, "sRGB output is {worst} codes away from srgb(aces(linear))");
    assert!(distinct.len() > 100, "frame uses only {} code values: not a meaningful comparison", distinct.len());
}

/// The same light in 1024 steps: four for each one of 8 bits, not the same 256
/// spread out.
#[test]
fn e2e_ten_bit_sdr_output_is_the_same_in_finer_steps() {
    let _gpu = gpu_lock();
    let view = scene(2.0);
    let linear = shoot(&mut engine(W, H, OutputMode::LinearHdr), &view, Features::ALL, 2);
    let mut eng = engine(W, H, OutputMode::SdrSrgb10);
    let ten = shoot_encoded(&mut eng, &view, Features::ALL, 2);
    assert_eq!((ten.len(), eng.pixel_layout()), ((W * H * 4) as usize, PixelLayout::Rgb10A2));

    let mut worst = 0.0f64;
    let mut distinct = std::collections::BTreeSet::new();
    for (lin, enc) in linear.rgba.iter().zip(ten.chunks_exact(4)) {
        let packed = u32::from_le_bytes([enc[0], enc[1], enc[2], enc[3]]);
        assert_eq!(packed >> 30, 3, "alpha");
        for (c, light) in lin[..3].iter().enumerate() {
            let code = packed >> (10 * c) & 1023;
            let expected = srgb_oetf(tonemap_aces(*light as f64)) * 1023.0;
            worst = worst.max((code as f64 - expected).abs());
            distinct.insert(code);
        }
    }
    assert!(worst <= 1.5, "ten-bit sRGB output is {worst} codes away from srgb(aces(linear))");
    assert!(distinct.len() > 400, "frame uses only {} code values", distinct.len());
}

#[test]
fn e2e_hdr10_output_is_pq_bt2020_of_linear() {
    let _gpu = gpu_lock();
    let view = scene(6.0);
    let linear = shoot(&mut engine(W, H, OutputMode::LinearHdr), &view, Features::ALL, 2);
    let hdr = shoot_encoded(&mut engine(W, H, OutputMode::Hdr10Pq), &view, Features::ALL, 2);

    let mut worst = 0.0f64;
    let mut max_code = 0u32;
    for (lin, enc) in linear.rgba.iter().zip(hdr.chunks_exact(4)) {
        let packed = u32::from_le_bytes([enc[0], enc[1], enc[2], enc[3]]);
        let codes = [packed & 0x3ff, (packed >> 10) & 0x3ff, (packed >> 20) & 0x3ff];
        assert_eq!(packed >> 30, 3, "alpha");
        let wide = bt709_to_bt2020([lin[0] as f64, lin[1] as f64, lin[2] as f64]);
        for c in 0..3 {
            // Scene 1.0 = 203 cd/m² (BT.2408 reference white).
            let expected = pq_oetf(wide[c] * 203.0 / 10_000.0) * 1023.0;
            worst = worst.max((codes[c] as f64 - expected).abs());
            max_code = max_code.max(codes[c]);
        }
    }
    assert!(worst <= 1.5, "HDR10 output is {worst} codes away from pq(bt2020(linear))");
    // Real HDR: the brightest pixels are above SDR reference white (203 cd/m²
    // is 58.07% PQ, full-range 10-bit code 594) instead of being clipped to it.
    let white_code = (pq_oetf(203.0 / 10_000.0) * 1023.0).round() as u32;
    assert_eq!(white_code, 594);
    assert!(max_code > white_code + 20, "brightest code {max_code}: highlights are clipped at reference white");
}

#[test]
fn e2e_linear_target_keeps_highlights_above_one() {
    let _gpu = gpu_lock();
    let shot = shoot(&mut engine(W, H, OutputMode::LinearHdr), &scene(40.0), Features::ALL, 2);
    let max = shot.rgba.iter().flat_map(|p| p[..3].iter().copied()).fold(0.0f32, f32::max);
    assert!(max > 1.5, "scene-linear target clipped at {max}");
    assert!(max.is_finite());
}

#[test]
fn e2e_exposure_scales_linear_output_linearly() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let one = shoot(&mut eng, &scene(1.0), Features::ALL, 2);
    let four = shoot(&mut eng, &scene(4.0), Features::ALL, 2);
    let mut judged = 0;
    for (a, b) in one.rgba.iter().zip(&four.rgba) {
        for c in 0..3 {
            if a[c] > 1.0e-3 {
                let ratio = b[c] / a[c];
                assert!((ratio - 4.0).abs() < 0.01, "exposure 4x gave {ratio}x");
                judged += 1;
            }
        }
    }
    assert!(judged > 10_000);
}

/// Exposures beyond all reason, as a program may ask for them: what is lit ends at
/// the most that each output can show, and what is dark stays dark. No number is
/// infinite or none, which a display might show as anything.
#[test]
fn e2e_no_exposure_leads_beyond_what_an_output_can_show() {
    let _gpu = gpu_lock();
    let mut linear = engine(W, H, OutputMode::LinearHdr);
    let mut sdr = engine(W, H, OutputMode::SdrSrgb);
    let mut hdr = engine(W, H, OutputMode::Hdr10Pq);
    for features in [Features::NONE, Features::ALL] {
        let day = shoot(&mut linear, &scene(1.0), features, 2);
        for exposure in [1.0e6f32, 1.0e12, 1.0e25, f32::MAX] {
            let view = scene(exposure);
            let shot = shoot(&mut linear, &view, features, 2);
            let (sdr, hdr) = (shoot_encoded(&mut sdr, &view, features, 2), shoot_encoded(&mut hdr, &view, features, 2));
            let (mut lit, mut dark) = (0, 0);
            for (n, (day, shown)) in day.rgba.iter().zip(&shot.rgba).enumerate() {
                let (day, shown, sdr) = (&day[..3], &shown[..3], &sdr[4 * n..4 * n + 3]);
                let packed = u32::from_le_bytes([hdr[4 * n], hdr[4 * n + 1], hdr[4 * n + 2], hdr[4 * n + 3]]);
                let hdr = [packed & 0x3ff, (packed >> 10) & 0x3ff, (packed >> 20) & 0x3ff];
                assert!(shown.iter().all(|c| c.is_finite()), "exposure {exposure:e}: {shown:?}, by day {day:?}");
                if day.iter().all(|c| *c > 1.0e-3) {
                    for (day, shown) in day.iter().zip(shown) {
                        let expected = (*day as f64 * exposure as f64).min(65_504.0);
                        assert!((*shown as f64 / expected - 1.0).abs() < 0.01, "exposure {exposure:e}: {shown}, not {expected}");
                    }
                    assert!(sdr == [255; 3] && hdr == [1023; 3], "exposure {exposure:e}: {day:?} by day, shown as {sdr:?} and {hdr:?}");
                    lit += 1;
                } else if features == Features::NONE && day == [0.0; 3] {
                    assert!(
                        shown == [0.0; 3] && sdr == [0; 3] && hdr == [0; 3],
                        "exposure {exposure:e}: {shown:?}, {sdr:?}, {hdr:?} in the dark"
                    );
                    dark += 1;
                }
            }
            assert!(lit > 2000 && (dark > 2000 || features != Features::NONE), "{lit} pixels in the light, {dark} in the dark");
        }
    }
}

#[test]
fn e2e_sdr_transform_is_pinned_to_published_numbers() {
    // `e2e_sdr_output_is_tonemapped_srgb_of_linear` shows GPU = CPU transform;
    // this shows CPU transform = published curve, so a constant that is wrong
    // in both places cannot pass.
    //
    // Narkowicz' fit x(2.51x + 0.03) / (x(2.43x + 0.59) + 0.14), worked out in
    // exact fractions from the published constants. Example, x = 1:
    // 2.54 / 3.16 = 127/158. From x = 7.3 on the curve is above 1 and clamps.
    let aces = [
        (0.0, 0.0),
        (0.01, 551.0 / 146_143.0),   // 0.003770
        (0.05, 311.0 / 7_023.0),     // 0.044283
        (0.18, 21_681.0 / 81_233.0), // 0.266899
        (0.5, 257.0 / 417.0),        // 0.616307
        (1.0, 127.0 / 158.0),        // 0.803797
        (2.0, 505.0 / 552.0),        // 0.914855
        (4.0, 2_014.0 / 2_069.0),    // 0.973417
        (10.0, 1.0),
    ];
    for (x, expected) in aces {
        let y = tonemap_aces(x);
        assert!((y - expected).abs() < 1.0e-12, "aces({x}) = {y}, published fit gives {expected}");
    }
    // IEC 61966-2-1: the end points, the linear segment, its end at code value
    // 0.04045, and points of the power segment (0.5 linear is 8-bit code 188,
    // an 18 % grey card is code 118).
    let srgb = [(0.0, 0.0), (0.001, 0.012_92), (0.003_130_8, 0.040_45), (0.18, 0.461_356), (0.214_041, 0.5), (0.5, 0.735_357), (1.0, 1.0)];
    for (x, expected) in srgb {
        let y = srgb_oetf(x);
        assert!((y - expected).abs() < 1.0e-6, "srgb({x}) = {y}, IEC 61966-2-1 gives {expected}");
    }
    assert_eq!((srgb_oetf(0.5) * 255.0).round(), 188.0);
    assert_eq!((srgb_oetf(0.18) * 255.0).round(), 118.0);
    // Both together: scene mid grey ends up at 8-bit code 141.
    assert_eq!((srgb_oetf(tonemap_aces(0.18)) * 255.0).round(), 141.0);
}

/// Inverse of a 3x3 matrix given as rows, by cofactors.
fn inverse(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let minor = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let det: f64 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
    [0, 1, 2].map(|r| [0, 1, 2].map(|c| minor(c, r) / det))
}

fn product(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    [0, 1, 2].map(|r| [0, 1, 2].map(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

/// Linear RGB to CIE XYZ for a display with these primaries and white point
/// (x, y chromaticities): each primary in the amount that makes equal parts of
/// all three the white.
fn rgb_to_xyz(primaries: [(f64, f64); 3], white: (f64, f64)) -> [[f64; 3]; 3] {
    let xyz = |(x, y): (f64, f64)| [x / y, 1.0, (1.0 - x - y) / y];
    let p = primaries.map(xyz);
    let columns = [0, 1, 2].map(|r| [p[0][r], p[1][r], p[2][r]]);
    let (inv, w) = (inverse(columns), xyz(white));
    let amount = [0, 1, 2].map(|r| (0..3).map(|c| inv[r][c] * w[c]).sum::<f64>());
    [0, 1, 2].map(|r| [0, 1, 2].map(|c| columns[r][c] * amount[c]))
}

#[test]
fn e2e_bt2020_matrix_follows_from_the_published_primaries() {
    // `e2e_hdr10_output_is_pq_bt2020_of_linear` shows GPU = CPU transform; this
    // shows CPU transform = the change of primaries it is meant to be, so an
    // entry that is wrong in both places cannot pass.
    //
    // Chromaticities of red, green and blue from ITU-R BT.709-6 (table 1.3)
    // and BT.2020-2 (table 3); both have the white point D65.
    let d65 = (0.3127, 0.3290);
    let bt709 = rgb_to_xyz([(0.640, 0.330), (0.300, 0.600), (0.150, 0.060)], d65);
    let bt2020 = rgb_to_xyz([(0.708, 0.292), (0.170, 0.797), (0.131, 0.046)], d65);
    // The derivation itself: the second row is luminance, and both standards
    // state its coefficients to four decimals.
    for (m, published) in [(bt709, [0.2126, 0.7152, 0.0722]), (bt2020, [0.2627, 0.6780, 0.0593])] {
        assert!((0..3).all(|c| (m[1][c] - published[c]).abs() < 6e-5), "luminance {:?}, published {published:?}", m[1]);
    }
    let expected = product(inverse(bt2020), bt709);

    // One primary at a time gives the columns. The engine uses the four
    // decimals of ITU-R BT.2087, so each entry is off by half a unit of the
    // last one at most, and a little for the rounding of the standard.
    let unit = |c: usize| [0, 1, 2].map(|k| f64::from(k == c));
    let columns = [0, 1, 2].map(|c| bt709_to_bt2020(unit(c)));
    for r in 0..3 {
        for c in 0..3 {
            let (used, exact) = (columns[c][r], expected[r][c]);
            assert!((used - exact).abs() < 1e-4, "BT.709 to BT.2020, row {r}, column {c}: {used} is used, the primaries give {exact:.5}");
        }
    }
}

/// The tests judge light by float targets, and a driver may round light to the half floats in
/// them or cut it. On either kind what a test reads is what was drawn, to half a step between two
/// half floats, and neither more nor less on average.
#[test]
fn e2e_a_half_float_is_read_as_the_light_it_was_made_of() {
    const LIGHTS: u32 = 500;
    let _gpu = gpu_lock();
    let mut eng = engine(4, 4, OutputMode::LinearHdr);
    let mut sum = 0.0;
    for n in 0..LIGHTS {
        // From a ten-thousandth to ten thousand: each somewhere else between two half floats.
        let light = 10f32.powf(8.0 * n as f32 / LIGHTS as f32 - 4.0);
        let read = f64::from(light_of(sea_of_light(&mut eng, light).to_le_bytes()));
        let step = 2f64.powf(f64::from(light).log2().floor() - 10.0);
        let off = (read - f64::from(light)) / step;
        assert!(off.abs() < 0.502, "{light} is read as {read}, {off} steps beside it");
        sum += off;
    }
    let mean = sum / f64::from(LIGHTS);
    assert!(mean.abs() < 0.03, "{mean} of a step too much on average");
    assert_eq!(light_of(sea_of_light(&mut eng, 0.0).to_le_bytes()), 0.0, "nothing is nothing");
}

/// The same for an output of ten bits: a driver may show the nearer one of two steps, or drop bits. On
/// either kind a test knows which step a number has to be shown as.
#[test]
fn e2e_a_step_of_ten_bits_is_the_nearest_to_where_a_number_stands() {
    const LIGHTS: u32 = 500;
    let _gpu = gpu_lock();
    let mut eng = engine(4, 4, OutputMode::SdrSrgb10);
    let mut sum = 0.0;
    for n in 0..LIGHTS {
        // From nearly nothing to nearly as bright as can be.
        let light = 10f32.powf(4.0 * n as f32 / LIGHTS as f32 - 3.0);
        let number = srgb_oetf(tonemap_aces(f64::from(light)));
        let (shown, there) = (f64::from(sea_of_light(&mut eng, light)), step_of_ten_bits(number));
        assert!((shown - there).abs() < 0.51, "{light}, which is {number}, is shown as {shown}, not as {there}");
        sum += shown - there;
    }
    let mean = sum / f64::from(LIGHTS);
    assert!(mean.abs() < 0.03, "{mean} of a step too much on average");
    assert_eq!([0.0, 1.0].map(step_of_ten_bits), [0.0, 1023.0], "nothing is nothing, and all is all");
}
