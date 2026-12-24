//! What each quality tier of the atmosphere and of the aurora costs. The tables
//! are a contract: the controller's cost ratios, the measured frame times and the
//! measured errors in the documents are all those of exactly these sample counts.
#![forbid(unsafe_code)]

use atlas_frame::{Features, OutputMode};
use atlas_globe::{ATMOSPHERE_TIERS, AURORA_TIERS, MAX_TIER, pipeline_key};

/// `docs/parts/atmosphere.md`, "Quality tiers": view samples, sun samples,
/// density evaluations of a sky pixel and of a ground pixel.
const DOCUMENTED: [[u32; 4]; 4] = [[6, 2, 18, 20], [10, 3, 40, 43], [16, 4, 80, 84], [32, 8, 288, 296]];

#[test]
fn every_tier_takes_exactly_the_documented_samples() {
    assert_eq!((ATMOSPHERE_TIERS.len(), usize::from(MAX_TIER)), (DOCUMENTED.len(), DOCUMENTED.len() - 1));
    for (tier, documented) in (0u8..).zip(DOCUMENTED) {
        for features in [Features::ATMOSPHERE, Features::ALL] {
            for output in [OutputMode::LinearHdr, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
                // What the GPU program is really specialised with.
                let spec = pipeline_key(features, tier, output).spec;
                let (view, sun) = (spec[2], spec[3]);
                // Each view sample evaluates the density where it is and at
                // every sample towards the sun; a ground pixel marches to the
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
