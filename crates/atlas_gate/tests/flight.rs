//! Where a flight has come to, there and back, out of bytes that are written here after the description
//! of the format (`crates/atlas_gate/src/flight.rs`), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_camera::touch::{Finger, HIGHEST, Hand, LOWEST};
use atlas_camera::{Camera, FlyConfig, FlyInput};
use atlas_gate::{FLIGHT, Flight, Refused, Why, flight};
use atlas_geo::Geodetic;
use atlas_math::{DQuat, DVec3};
use atlas_measure::{AllocScope, CountingAlloc, heap_tracking_active};
use core::f64::consts::{PI, TAU};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn range(&mut self, from: f64, to: f64) -> f64 {
        from + (to - from) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }
}

/// The parts and the tiers that there are here.
const PARTS: u32 = 0b111_1111;
const TIERS: u8 = 4;

fn read(bytes: &[u8]) -> Result<Flight, Refused> {
    flight(bytes, PARTS, TIERS)
}

/// What the description says of these numbers, as a program with these parts leaves them, and of a world whose size goes by itself. (Version 1
/// ended with the tier, and what it left let a newer program go on without its newest part. Version 2 ended with the parts that there were.)
fn written(long: [f64; 8], exposure: f32, short: [u32; 2]) -> Vec<u8> {
    written_at(long, exposure, short, 0.0)
}

fn written_at(long: [f64; 8], exposure: f32, [parts, tier]: [u32; 2], scale: f32) -> Vec<u8> {
    let mut out = b"FLIGHT\0\x03".to_vec();
    long.iter().for_each(|number| out.extend(number.to_le_bytes()));
    out.extend(exposure.to_le_bytes());
    out.extend(parts.to_le_bytes());
    out.extend(tier.to_le_bytes());
    out.extend(PARTS.to_le_bytes());
    out.extend(scale.to_le_bytes());
    out
}

/// The same, left by a program that had other parts.
fn of_a_program_with(parts: u32, bytes: &[u8]) -> Vec<u8> {
    [&bytes[..84], &parts.to_le_bytes(), &bytes[88..]].concat()
}

/// All of it, to the last bit.
fn bits(flight: &Flight) -> Vec<u64> {
    let Flight { pos: DVec3 { x, y, z }, orient, moved, exposure, parts, known, tier, scale } = *flight;
    let long = [x, y, z, orient.x, orient.y, orient.z, orient.w, moved].map(f64::to_bits);
    let fixed = [exposure, scale].map(|fixed| fixed.map_or(u64::MAX, |number| u64::from(number.to_bits())));
    long.into_iter().chain(fixed).chain([tier.map_or(u64::MAX, u64::from), u64::from(parts), u64::from(known)]).collect()
}

fn square(q: DQuat) -> f64 {
    q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w
}

/// Wherever keys and fingers take a camera, and however long, it goes on from there: there and back
/// the view is the same to the last bit. The bytes are those that the description asks for.
#[test]
fn e2e_a_flight_goes_on_where_it_was() {
    let mut r = Random(2029);
    let cfg = FlyConfig { speed_per_altitude: 0.8, min_speed: 5.0, min_altitude: Some(LOWEST), follow_ground: true };
    let (mut checked, mut lowest, mut highest, mut worst) = (0, f64::MAX, 0.0f64, 0.0f64);
    let mut check = |camera: &Camera, r: &mut Random| {
        let flight = Flight {
            pos: camera.pos,
            orient: camera.orient,
            moved: r.range(-1.0e6, 1.0e6),
            exposure: (r.next() % 2 == 0).then_some(r.range(1.0e-3, 1.0e7) as f32),
            parts: r.next() as u32 & PARTS,
            known: PARTS,
            tier: Some((r.next() % 5) as u8).filter(|tier| *tier < TIERS),
            scale: (r.next() % 2 == 0).then_some(r.range(0.5, 1.0) as f32),
        };
        let bytes = flight.bytes();
        let (DVec3 { x, y, z }, q) = (flight.pos, flight.orient);
        let last = [flight.parts, flight.tier.map_or(0, |tier| u32::from(tier) + 1)];
        let long = [x, y, z, q.x, q.y, q.z, q.w, flight.moved];
        let want = written_at(long, flight.exposure.unwrap_or(0.0), last, flight.scale.unwrap_or(0.0));
        assert_eq!(bytes[..], want, "{flight:?}");
        let back = read(&bytes).unwrap_or_else(|refused| panic!("{refused}: {flight:?}"));
        assert_eq!(bits(&back), bits(&flight));
        let height = camera.altitude();
        (checked, lowest, highest) = (checked + 1, lowest.min(height), highest.max(height));
        worst = worst.max((square(q) - 1.0).abs());
    };
    for _ in 0..200 {
        let height = LOWEST * (HIGHEST / LOWEST).powf(r.range(0.0, 1.0));
        let place = Geodetic::from_degrees(r.range(-90.0, 90.0), r.range(-180.0, 180.0), height);
        let (heading, pitch, roll) = (r.range(-TAU, TAU), r.range(-0.5 * PI, 0.5 * PI), r.range(-PI, PI));
        let mut camera = Camera::from_geodetic(place, heading, pitch, roll, 0.8);
        check(&camera, &mut r);
        // With keys, as long as somebody may hold them down.
        for _ in 0..50 {
            let [right, up, forward, yaw, pitch, roll] = [4.0, 0.5, 1.0, 0.1, 0.1, 0.1].map(|most: f64| r.range(-most, most));
            camera.fly(&FlyInput { right, up, forward, yaw, pitch, roll }, &cfg, r.range(0.0, 0.1));
            check(&camera, &mut r);
        }
        // With fingers: one looks around or takes the ground along, two pinch, turn and raise the view.
        let (view, mut hand, mut time) = ((360.0, 800.0), Hand::default(), 0.0);
        for touch in 0..8 {
            let mut fingers = [0, 1].map(|id| Finger { id, x: r.range(0.0, view.0), y: r.range(0.0, view.1), time });
            let count = 1 + touch % 2;
            fingers[..count].iter().for_each(|finger| hand.down(&mut camera, view, *finger));
            for _ in 0..6 {
                time += 0.016;
                for finger in &mut fingers[..count] {
                    *finger = Finger { x: finger.x + r.range(-40.0, 40.0), y: finger.y + r.range(-40.0, 40.0), time, ..*finger };
                    hand.moved(*finger);
                }
                hand.step(&mut camera, view, 0.016);
                check(&camera, &mut r);
            }
            fingers[..count].iter().for_each(|finger| hand.up(&mut camera, view, *finger));
            hand.step(&mut camera, view, 0.016);
            check(&camera, &mut r);
            hand.release();
        }
    }
    assert_eq!(checked, 200 * (1 + 50 + 8 * 7));
    assert!(lowest < 3.0 && highest > 4.0e7, "from {lowest} to {highest} metres");
    // What is refused for its length begins a hundred times farther out.
    assert!(worst < 1.0e-14, "{worst}");
}

/// Above Norway, looking north, the time moved by an hour, everything fixed.
fn example() -> ([f64; 8], f32, [u32; 2]) {
    let camera = Camera::from_geodetic(Geodetic::from_degrees(60.0, 9.0, 2.0e5), 0.0, -0.4, 0.0, 0.8);
    let (p, q) = (camera.pos, camera.orient);
    ([p.x, p.y, p.z, q.x, q.y, q.z, q.w, 3600.0], 2.5, [PARTS, u32::from(TIERS)])
}

#[test]
fn e2e_every_broken_rule_of_a_flight_is_named() {
    let (long, exposure, short) = example();
    let good = written(long, exposure, short);
    let flight = read(&good).expect("all is right");
    assert_eq!((good.len(), flight.bytes()[..].to_vec()), (FLIGHT, good.clone()));
    assert_eq!((flight.exposure, flight.parts, flight.known, flight.tier), (Some(2.5), PARTS, PARTS, Some(TIERS - 1)));
    let free = read(&written(long, 0.0, [0, 0])).expect("nothing is fixed");
    assert_eq!((free.exposure, free.parts, free.tier, free.scale), (None, 0, None, None));
    // As large as the options allow, both ends with them.
    for scale in [0.5, 0.75, 1.0] {
        assert_eq!(read(&written_at(long, exposure, short, scale)).map(|flight| flight.scale), Ok(Some(scale)));
    }

    // The numbers of eight bytes, one after the other: which, and what instead.
    let (place, direction) = ("a place that nobody flies to", "a direction that is none");
    let time = "a time that is too far away";
    let with = |changes: &[(usize, f64)]| {
        let mut long = long;
        changes.iter().for_each(|(which, number)| long[*which] = *number);
        read(&written(long, exposure, short))
    };
    let no_number = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    for which in 0..8 {
        let (at, why) = [(8, place), (32, direction), (64, time)][usize::from(which >= 3) + usize::from(which >= 7)];
        for number in no_number.into_iter().chain([1.0e300, -1.0e300]) {
            assert_eq!(with(&[(which, number)]), Err(Refused { at, why: Why::Malformed(why) }), "{number} for number {which}");
        }
    }
    // Along the axis of the Earth, where the height is easy to tell.
    let pole = 6_356_752.314_245;
    let up = |height: f64| with(&[(0, 0.0), (1, 0.0), (2, -pole - height)]);
    for (height, is_let_in) in [(-pole, false), (-1.1e4, false), (-1.0e4, true), (0.0, true), (1.0e9, true), (1.1e9, false)] {
        assert_eq!(up(height).is_ok(), is_let_in, "{height} metres");
        assert!(is_let_in || up(height) == Err(Refused { at: 8, why: Why::Malformed(place) }));
    }
    let turned = |by: f64| with(&[(3, long[3] * by), (4, long[4] * by), (5, long[5] * by), (6, long[6] * by)]);
    for (by, is_let_in) in [(0.0, false), (0.5, false), (1.0 - 1.0e-11, false), (1.0 + 1.0e-11, false), (2.0, false), (-1.0, true)] {
        assert_eq!(turned(by).is_ok(), is_let_in, "a direction of the length {by}");
        assert!(is_let_in || turned(by) == Err(Refused { at: 32, why: Why::Malformed(direction) }));
    }
    for (moved, is_let_in) in [(1.0e11, true), (-1.0e11, true), (1.01e11, false), (-1.01e11, false)] {
        assert_eq!(with(&[(7, moved)]).is_ok(), is_let_in, "{moved} seconds");
    }

    // The ones of four.
    let refused = |at: usize, why: Why| Err(Refused { at, why });
    for exposure in [-0.0, 1.0e-7, 1.1e9, -1.0, f32::NAN, f32::INFINITY] {
        let why = Why::Malformed("an exposure that shows nothing");
        assert_eq!(read(&written(long, exposure, short)), refused(72, why), "{exposure}");
    }
    for scale in [-0.0, 1.0e-7, 0.499_999_97, 1.000_000_1, -1.0, f32::NAN, f32::INFINITY] {
        let why = Why::Malformed("a world of a size that there is not");
        assert_eq!(read(&written_at(long, exposure, short, scale)), refused(88, why), "{scale}");
    }
    let no_part = Why::Malformed("a part that there was not");
    for bit in 7..32 {
        assert_eq!(read(&written(long, exposure, [PARTS | 1 << bit, 1])), refused(76, no_part), "part {bit}");
    }
    let no_tier = Why::Unsupported("a tier that there is not");
    for tier in [u32::from(TIERS) + 1, 256, 257, u32::MAX] {
        assert_eq!(read(&written(long, exposure, [PARTS, tier])), refused(80, no_tier), "tier {tier}");
    }
    // An older program had fewer parts, and a newer one has more. Which it had is said, and what only the newer one has is left out.
    // (Until 2026-12-25 both were refused, and whoever installed a newer package lost what they had switched. That happens once now, with
    // what version 1 has left, for that does not say which parts there were.)
    for count in 0..=32 {
        let there_were = u32::MAX.checked_shr(32 - count).unwrap_or(0);
        for on in [0, there_were, there_were & 0x5555_5555] {
            let left = of_a_program_with(there_were, &written(long, exposure, [on, 1]));
            let flight = read(&left).unwrap_or_else(|refused| panic!("{refused}: {count} parts"));
            assert_eq!((flight.parts, flight.known), (on & PARTS, there_were & PARTS), "{count} parts");
        }
        for bit in count..32 {
            let left = of_a_program_with(there_were, &written(long, exposure, [1 << bit, 1]));
            assert_eq!(read(&left), refused(76, no_part), "part {bit} of {count}");
        }
    }
    for bit in (0..32).filter(|bit| ![6, 7].contains(bit)) {
        let gap = Why::Malformed("parts with a gap between them");
        assert_eq!(read(&of_a_program_with(PARTS ^ 1 << bit, &good)), refused(84, gap), "part {bit}");
    }

    // The mark, the version and the length.
    for at in 0..7 {
        let mut other = good.clone();
        other[at] ^= 1;
        assert_eq!(read(&other), refused(0, Why::Malformed("something else than a flight")), "byte {at}");
    }
    let no_version = Why::Unsupported("another version than 2 or 3");
    for version in (0..=u8::MAX).filter(|version| ![2, 3].contains(version)) {
        assert_eq!(read(&[&b"FLIGHT\0"[..], &[version], &good[8..]].concat()), refused(7, no_version), "version {version}");
    }
    let first = [b"FLIGHT\0\x01", &good[8..84]].concat();
    assert_eq!(read(&first), refused(7, no_version), "as the first version wrote it");
    for end in 0..FLIGHT {
        assert_eq!(read(&good[..end]), refused(end, Why::Truncated), "{end} bytes of it");
    }
    for more in [vec![0], good.clone()] {
        let longer = [&good[..], &more].concat();
        assert_eq!(read(&longer), refused(FLIGHT, Why::Malformed("more after the end")), "{} bytes", longer.len());
    }
}

/// What version 2 has left, byte for byte as it did: 2,031,856 m above the north pole, where a program with these parts had the second and the fifth
/// switched off. That goes on, and nobody had said how large the world is, so it goes by itself. No later version may stop to read
/// this: whoever installs one keeps what they have switched.
#[test]
fn e2e_what_version_2_has_left_goes_on() {
    #[rustfmt::skip]
    let left: [u8; 88] = [
        b'F', b'L', b'I', b'G', b'H', b'T', 0, 2,
        0, 0, 0, 0, 0, 0, 0, 0, // where: 0, 0 and two to the power of 23
        0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0x60, 0x41,
        0, 0, 0, 0, 0, 0, 0, 0, // which way: 0, 0, 0 and 1
        0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0xf0, 0x3f,
        0, 0, 0, 0, 0, 0, 0xa0, 0x40, // 2048 seconds
        0, 0, 0, 0x40, // an exposure of 2
        0b110_1101, 0, 0, 0,
        2, 0, 0, 0, // the second tier
        0b111_1111, 0, 0, 0,
    ];
    let (pos, orient) = (DVec3::new(0.0, 0.0, 8_388_608.0), DQuat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 });
    let (exposure, tier) = (Some(2.0), Some(1));
    let flight = Flight { pos, orient, moved: 2048.0, exposure, parts: 0b110_1101, known: 0b111_1111, tier, scale: None };
    assert_eq!(read(&left), Ok(flight));
    // The program that has read it leaves it as version 3.
    assert_eq!(flight.bytes()[..], [&left[..7], &[3], &left[8..], &[0; 4]].concat());
    for end in 0..left.len() {
        assert_eq!(read(&left[..end]), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
    let longer = [&left[..], &1.0f32.to_le_bytes()].concat();
    assert_eq!(read(&longer), Err(Refused { at: 88, why: Why::Malformed("more after the end") }));
}

/// Whatever becomes of the bytes on their way: what is let in is a view that the camera could have, and
/// it is what is in the bytes, for which there is one way only to write it. None of it takes memory.
#[test]
fn e2e_a_damaged_flight_is_no_other_place() {
    assert!(heap_tracking_active());
    let (long, exposure, short) = example();
    let good = written(long, exposure, short);
    let (mut let_in, mut refused) = (0, 0);
    let mut look = |bytes: &[u8]| {
        let scope = AllocScope::begin();
        let read = read(bytes);
        assert_eq!(scope.allocs(), 0);
        let Ok(flight) = read else {
            refused += 1;
            return;
        };
        let_in += 1;
        // (What only a newer program has is left out, and nothing else.)
        let here = |at: usize| (u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) & PARTS).to_le_bytes();
        assert_eq!(flight.bytes()[..], [&bytes[..76], &here(76), &bytes[80..84], &here(84), &bytes[88..]].concat());
        let camera = Camera { pos: flight.pos, orient: flight.orient, fov_y: 0.8 };
        assert!((-10_002.0..1.1e9).contains(&camera.altitude()), "{flight:?}");
        for (axis, length) in [(camera.forward(), 1.0), (camera.right(), 1.0), (camera.up(), 1.0)] {
            assert!((axis.length() - length).abs() < 1.0e-11, "{flight:?}");
        }
        assert!(flight.moved.is_finite() && flight.exposure.is_none_or(|e| e.is_normal() && e > 0.0), "{flight:?}");
        assert!(flight.parts & !flight.known == 0 && flight.known & !PARTS == 0, "{flight:?}");
        assert!(flight.tier.is_none_or(|tier| tier < TIERS), "{flight:?}");
        assert!(flight.scale.is_none_or(|scale| (0.5..=1.0).contains(&scale)), "{flight:?}");
    };
    // Every other value of every byte.
    for at in 0..FLIGHT {
        let mut bytes = good.clone();
        for by in 1..=u8::MAX {
            bytes[at] = good[at] ^ by;
            look(&bytes);
        }
    }
    // Several at once, and the mark with nothing but chance behind it.
    let mut r = Random(84);
    for _ in 0..50_000 {
        let mut bytes = good.clone();
        for _ in 0..2 + r.next() % 4 {
            let at = 8 + r.next() as usize % (FLIGHT - 8);
            bytes[at] = r.next() as u8;
        }
        look(&bytes);
        bytes[8..].fill_with(|| r.next() as u8);
        look(&bytes);
    }
    assert!(let_in > 1000 && refused > 100_000, "{let_in} of them are let in, {refused} are not");
}
