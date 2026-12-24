//! What each quality tier of the atmosphere and of the aurora costs. The tables
//! are a contract: the controller's cost ratios, the measured frame times and the
//! measured errors in the documents are all those of exactly these sample counts.
#![forbid(unsafe_code)]

use atlas_frame::{Features, OutputMode};
use atlas_globe::{ATMOSPHERE_TIERS, AURORA_TIERS, MAX_TIER, pipeline_key};

/// `docs/parts/atmosphere.md`, "Quality tiers": view samples, sun samples,
/// looks at the air of a sky pixel and of a ground pixel.
///
/// The tiers took 2, 3, 4 and 8 samples towards the sun, 18 to 288 looks at the air for a pixel of the sky. One
/// stands for a formula that takes the whole way in one. Against 128 samples in its place it is 0.10% off on
/// average, 0.65% at most (`e2e_atmosphere_formula_to_the_sun_is_as_good_as_many_steps`).
///
/// The best tier had 32 samples along the ray. Its 8 towards the sun made the air too bright, and 32 along the
/// ray make it too dark: in five places only the two together kept the error within the limits of
/// `tests/e2e/tests/atmosphere_reference.rs`. No limit has moved for the formula, so 40 samples keep them now.
const DOCUMENTED: [[u32; 4]; 4] = [[6, 1, 12, 13], [10, 1, 20, 21], [16, 1, 32, 33], [40, 1, 80, 81]];

#[test]
fn every_tier_takes_exactly_the_documented_samples() {
    assert_eq!((ATMOSPHERE_TIERS.len(), usize::from(MAX_TIER)), (DOCUMENTED.len(), DOCUMENTED.len() - 1));
    for (tier, documented) in (0u8..).zip(DOCUMENTED) {
        for features in [Features::ATMOSPHERE, Features::ALL] {
            for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
                // What the GPU program is really specialised with.
                let spec = pipeline_key(features, tier, output).spec;
                let (view, sun) = (spec[2], spec[3]);
                // Each view sample asks how dense the air is where it is, and at
                // every sample towards the sun; a ground pixel asks for the way to the
                // sun once more.
                let sky = view * (1 + sun);
                assert_eq!([view, sun, sky, sky + sun], documented, "tier {tier}: [view, sun, sky pixel, ground pixel], {output:?}");
            }
        }
    }
}

#[test]
fn the_document_has_the_same_table() {
    let text = include_str!("../../../docs/parts/atmosphere.md");
    for (tier, [view, sun, sky, ground]) in DOCUMENTED.iter().enumerate() {
        let row = format!("| {tier} | {view} x {sun} | {sky} | {ground} |");
        assert!(text.lines().any(|l| l == row), "docs/parts/atmosphere.md has no row `{row}`");
    }
}

/// `docs/parts/aurora.md`, "Quality tiers": samples on each side of a ray's lowest
/// point.
const AURORA_DOCUMENTED: [u32; 4] = [4, 6, 9, 18];

#[test]
fn every_tier_of_the_aurora_takes_exactly_the_documented_samples() {
    assert_eq!(AURORA_TIERS.len(), AURORA_DOCUMENTED.len());
    for (tier, documented) in (0u8..).zip(AURORA_DOCUMENTED) {
        for features in [Features::AURORA, Features::ALL.with(Features::AURORA)] {
            for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
                assert_eq!(pipeline_key(features, tier, output).spec[6], documented, "tier {tier}, {output:?}");
            }
        }
    }
    let [a, b, c, d] = AURORA_DOCUMENTED;
    let row = format!("| samples | {a} | {b} | {c} | {d} |");
    let text = include_str!("../../../docs/parts/aurora.md");
    assert!(text.lines().any(|l| l == row), "docs/parts/aurora.md has no row `{row}`");
}
