//! Output transforms: the SDR and HDR10 targets must be exactly the documented
//! encodings of the scene-linear image.
#![forbid(unsafe_code)]

use atlas_frame::{Features, OutputMode};
use atlas_math::DVec3;
use e2e::reference::{bt709_to_bt2020, pq_oetf, srgb_oetf, tonemap_aces};
use e2e::{engine, gpu_lock, orbit_view, shoot, shoot_encoded};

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
