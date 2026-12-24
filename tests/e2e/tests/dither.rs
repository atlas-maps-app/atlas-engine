//! Dithering: an output with 256 or 1024 steps shows what lies between two of
//! them. The judge is the scene-linear picture of the same view, encoded here
//! in `f64`, where nothing is rounded.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, GpuError, Settings, build_frame_under};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::{Geodetic, sun::sun_direction_ecef};
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_math::DVec3;
use e2e::reference::{bt709_to_bt2020, pq_oetf, srgb_oetf, tonemap_aces};
use e2e::{SUN, engine, globe_frame, gpu_lock, light_of, orbit_view, step_of_ten_bits};

/// A small part of a large screen: a gradient takes as many pixels here as on
/// one that is 1200 pixels high.
const SIZE: (u32, u32) = (320, 200);
const FIELD_OF_VIEW: f64 = 10.0;
const OUTPUTS: [OutputMode; 3] = [OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq];

fn from(place: (f64, f64, f64), heading: f64, pitch: f64, time: f64, exposure: f32) -> View {
    let place = Geodetic::from_degrees(place.0, place.1, place.2);
    let camera = Camera::from_geodetic(place, heading.to_radians(), pitch.to_radians(), 0.0, FIELD_OF_VIEW.to_radians());
    View { camera, width: SIZE.0, height: SIZE.1, density: 1.0, sun_dir: sun_direction_ecef(time), sun_illuminance: SUN, exposure }
}

/// Soft gradients of the kinds the engine draws, and whether they are so slow
/// that they would show bands.
fn scenes() -> [(&'static str, View, Features, bool); 4] {
    let globe = orbit_view(15.0, 100.0, 2.8, FIELD_OF_VIEW, SIZE.0, SIZE.1, DVec3::new(-0.1, 0.9, 0.4));
    // Quito in the morning, looking away from the sun; before dawn, looking up.
    let (quito, seven) = ((0.0, -78.5, 3_000.0), 1_700_000_000.0 - 10.0 * 3600.0);
    [
        ("the globe", View { exposure: 2.0, ..globe }, Features::ATMOSPHERE, true),
        ("a blue sky", from(quito, 270.0, 60.0, seven, 1.5), Features::ATMOSPHERE, true),
        ("before dawn", from(quito, 90.0, 80.0, seven - 1.6 * 3600.0, 3.0e3), Features::ATMOSPHERE, true),
        ("northern lights", from((69.6, 19.0, 400.0), 0.0, 25.0, 1_700_000_000.0, NIGHT_EXPOSURE), Features::AURORA, false),
    ]
}

fn draw(eng: &mut Engine, view: &View, features: Features) -> Vec<u8> {
    let mut frame = Frame::new();
    let settings = Settings { features, tier: 2, output: eng.output() };
    build_frame_under(&mut frame, view, &Sky { kp: 4.0, seconds: 0.0 }, &settings).expect("frame");
    eng.render(&frame).expect("render");
    eng.pixels().to_vec()
}

/// What every channel should be, in steps of the output and fractions of them.
fn exact(linear: &[u8], output: OutputMode) -> Vec<[f64; 3]> {
    let pixel = |p: &[u8]| {
        let rgb = [0, 2, 4].map(|i| light_of([p[i], p[i + 1]]) as f64);
        match output {
            OutputMode::SdrSrgb => rgb.map(|c| srgb_oetf(tonemap_aces(c.max(0.0))) * 255.0),
            OutputMode::SdrSrgb10 => rgb.map(|c| step_of_ten_bits(srgb_oetf(tonemap_aces(c.max(0.0))))),
            _ => bt709_to_bt2020(rgb).map(|c| step_of_ten_bits(pq_oetf(c * 203.0 / 10_000.0))),
        }
    };
    linear.chunks_exact(8).map(pixel).collect()
}

/// What every channel is, in steps.
fn shown(pixels: &[u8], output: OutputMode) -> Vec<[f64; 3]> {
    let pixel = |p: &[u8]| match output {
        OutputMode::SdrSrgb => [p[0], p[1], p[2]].map(f64::from),
        _ => {
            let packed = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            [0, 10, 20].map(|shift| f64::from(packed >> shift & 1023))
        }
    };
    pixels.chunks_exact(4).map(pixel).collect()
}

/// How far a picture is from what it should be, in steps.
struct Error {
    /// What 8 x 8 pixels are off together, root mean square, where bands would
    /// be at least 16 pixels wide: the value moves by less than half a step.
    bands: f64,
    /// Number of such places, of 3000.
    places: u32,
    /// What single pixels are off in luminance, root mean square: grain.
    grain: f64,
    /// The most that any channel of any pixel is off.
    worst: f64,
}

fn compare(exact: &[[f64; 3]], shown: &[[f64; 3]]) -> Error {
    let width = SIZE.0 as usize;
    let off = |at: usize, c: usize| shown[at][c] - exact[at][c];
    let (mut squares, mut places) = (0.0, 0);
    for block in 0..exact.len() / 64 {
        let corner = block / (width / 8) * 8 * width + block % (width / 8) * 8;
        let inside = || (0..64).map(|i| corner + i / 8 * width + i % 8);
        for c in 0..3 {
            let lowest = inside().map(|at| exact[at][c]).fold(f64::MAX, f64::min);
            let highest = inside().map(|at| exact[at][c]).fold(0.0, f64::max);
            if highest - lowest < 0.5 && highest > 0.5 {
                squares += (inside().map(|at| off(at, c)).sum::<f64>() / 64.0).powi(2);
                places += 1;
            }
        }
    }
    let luminance = |at: usize| 0.2126 * off(at, 0) + 0.7152 * off(at, 1) + 0.0722 * off(at, 2);
    let grain = (0..exact.len()).map(|at| luminance(at).powi(2)).sum::<f64>() / exact.len() as f64;
    let worst = (0..exact.len()).flat_map(|at| [0, 1, 2].map(|c| off(at, c).abs())).fold(0.0, f64::max);
    Error { bands: f64::sqrt(squares / f64::from(places.max(1))), places, grain: grain.sqrt(), worst }
}

#[test]
fn e2e_dithering_shows_what_lies_between_two_steps() {
    let _gpu = gpu_lock();
    let mut linear = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    for output in OUTPUTS {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        for (name, view, features, slow) in scenes() {
            let truth = exact(&draw(&mut linear, &view, features), output);
            let [plain, fine] =
                [features, features.with(Features::DITHER)].map(|f| compare(&truth, &shown(&draw(&mut eng, &view, f), output)));
            let numbers = format!(
                "{output:?}, {name}: {} places off by {:.3} steps, dithered {:.4}; grain {:.3}, dithered {:.3}; worst {:.3}, dithered {:.3}",
                plain.places, plain.bands, fine.bands, plain.grain, fine.grain, plain.worst, fine.worst
            );
            println!("{numbers}");
            // The bands are there, and then they are not. The limits are those
            // of docs/parts/output.md, 10% above what was measured.
            // In ten bits of sRGB the sky before dawn takes a step every few pixels:
            // no bands.
            let none = output == OutputMode::SdrSrgb10 && name == "before dawn";
            assert!(!slow || none || (plain.places > 1000 && plain.bands > 0.15), "a scene that proves nothing: {numbers}");
            assert!(none || fine.bands < 0.022, "{numbers}");
            // With the pattern alike in all three colours the grain is 0.41.
            assert!(fine.grain < 0.26, "{numbers}");
            // Half a step of rounding and half a one of pattern: never the step
            // after the next. The rest is what half floats leave open: sRGB in ten
            // bits has the finest steps, nearly as fine as theirs.
            let open = if output == OutputMode::SdrSrgb10 { 0.15 } else { 0.05 };
            assert!(plain.worst < 0.65 && fine.worst < 1.0 + open, "{numbers}");
        }
    }
}

/// What is exactly on a step needs no pattern: space and night stay black, what
/// is blown out stays at the top. So an even area stays even, and compresses as
/// well as before.
#[test]
fn e2e_dithering_leaves_what_is_on_a_step_alone() {
    let _gpu = gpu_lock();
    let globe = orbit_view(15.0, 100.0, 5.0, 25.0, SIZE.0, SIZE.1, DVec3::new(-0.6, 0.3, 0.2));
    let view = View { exposure: 3.0e4, ..globe };
    let mut linear = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    for (output, top) in OUTPUTS.into_iter().zip([255.0, 1023.0, 1023.0]) {
        let truth = exact(&draw(&mut linear, &view, Features::NONE), output);
        let fine = shown(&draw(&mut engine(SIZE.0, SIZE.1, output), &view, Features::DITHER), output);
        let (mut black, mut white) = (0, 0);
        for (at, (truth, fine)) in truth.iter().zip(&fine).enumerate() {
            for c in 0..3 {
                if truth[c] < 0.001 {
                    assert_eq!(fine[c], 0.0, "{output:?}: pixel {at}, channel {c} is black");
                    black += 1;
                } else if truth[c] > top - 1.0e-6 {
                    assert_eq!(fine[c], top, "{output:?}: pixel {at}, channel {c} is as bright as can be");
                    white += 1;
                }
            }
        }
        assert!(black > 50_000 && white > 20_000, "{output:?}: {black} black and {white} white prove little");
    }
}

/// A float target has steps enough: there the part changes neither the picture
/// nor the program, and a packet that asks for it all the same is refused.
#[test]
fn e2e_dithering_has_no_business_in_a_float_target() {
    let _gpu = gpu_lock();
    let (_, view, features, _) = scenes()[0];
    let mut linear = engine(SIZE.0, SIZE.1, OutputMode::LinearHdr);
    let plain = draw(&mut linear, &view, features);
    assert!(draw(&mut linear, &view, features.with(Features::DITHER)) == plain, "another picture");
    assert_eq!(linear.pipeline_count(), 1, "another program");

    for (output, dither, steps) in [
        (OutputMode::LinearHdr, 1, 1),
        (OutputMode::LinearHdr, 1, 1023),
        (OutputMode::SdrSrgb, 2, 255),
        (OutputMode::Hdr10Pq, u32::MAX, 1023),
        // Steps that no output has.
        (OutputMode::SdrSrgb, 1, 0),
        (OutputMode::SdrSrgb, 1, 254),
        (OutputMode::SdrSrgb10, 1, 1024),
    ] {
        let good = globe_frame(&view, features, 2, output);
        let mut packet = good.packets()[0];
        (packet.key.spec[7], packet.key.spec[9]) = (dither, steps);
        let mut frame = Frame::new();
        frame.target = good.target;
        frame.push(packet).expect("room");
        let refused = engine(SIZE.0, SIZE.1, output).render(&frame);
        assert!(matches!(refused, Err(GpuError::InvalidArgument(_))), "{output:?}, constants {dither} and {steps}: {refused:?}");
    }
}
