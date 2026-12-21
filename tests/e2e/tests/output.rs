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
