//! Checksums. They find damage, not intent: whoever changes data on purpose
//! writes the sum that goes with it.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// `[n][b]`: what byte `b` does to the sum when `n` more bytes follow.
type Tables = [[AtomicU32; 256]; 8];

/// (Made when they are needed first, for they are quicker to make than to read from a disk. Who
/// needs them at the same moment makes the same ones.)
fn tables() -> &'static Tables {
    static TABLES: Tables = [const { [const { AtomicU32::new(0) }; 256] }; 8];
    static MADE: AtomicBool = AtomicBool::new(false);
    if !MADE.load(Ordering::Acquire) {
        let mut sums = [0; 256];
        for (i, made) in TABLES.iter().flatten().enumerate() {
            let sum = if i < 256 { i as u32 } else { sums[i % 256] };
            sums[i % 256] = (0..8).fold(sum, |sum, _| if sum & 1 == 1 { sum >> 1 ^ 0xedb8_8320 } else { sum >> 1 });
            made.store(sums[i % 256], Ordering::Relaxed);
        }
        MADE.store(true, Ordering::Release);
    }
    &TABLES
}

/// CRC-32 as in ZIP and PNG, 8 bytes at a time.
pub fn crc32(data: &[u8]) -> u32 {
    let tables = tables();
    let mut sum = !0u32;
    let mut parts = data.chunks_exact(8);
    for part in &mut parts {
        let part = u64::from_le_bytes(part.try_into().unwrap_or_default()) ^ u64::from(sum);
        sum = 0;
        for (table, byte) in tables.iter().rev().zip(part.to_le_bytes()) {
            sum ^= table[usize::from(byte)].load(Ordering::Relaxed);
        }
    }
    for byte in parts.remainder() {
        sum = sum >> 8 ^ tables[0][usize::from(sum as u8 ^ byte)].load(Ordering::Relaxed);
    }
    !sum
}

/// Adler-32 (RFC 1950).
pub fn adler32(data: &[u8]) -> u32 {
    const MODULUS: u32 = 65_521;
    // After so many bytes of 255 both sums still fit into 32 bits.
    const STEPS: usize = 5552;
    let (mut a, mut b) = (1u32, 0u32);
    for part in data.chunks(STEPS) {
        for &byte in part {
            a += u32::from(byte);
            b += a;
        }
        a %= MODULUS;
        b %= MODULUS;
    }
    b << 16 | a
}
