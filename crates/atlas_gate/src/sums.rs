//! Checksums. They find damage, not intent: whoever changes data on purpose
//! writes the sum that goes with it.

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
