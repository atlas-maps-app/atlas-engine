//! Checksums. They find damage, not intent: whoever changes data on purpose
//! writes the sum that goes with it.

/// CRC-32 as in ZIP and PNG, 8 bytes at a time.
pub fn crc32(data: &[u8]) -> u32 {
    /// `[n][b]`: what byte `b` does to the sum when `n` more bytes follow.
    static TABLES: [[u32; 256]; 8] = {
        let mut tables = [[0; 256]; 8];
        let mut i = 0;
        while i < 8 * 256 {
            let (n, byte) = (i / 256, i % 256);
            let mut sum = if n == 0 { byte as u32 } else { tables[n - 1][byte] };
            let mut bit = 0;
            while bit < 8 {
                sum = if sum & 1 == 1 { sum >> 1 ^ 0xedb8_8320 } else { sum >> 1 };
                bit += 1;
            }
            tables[n][byte] = sum;
            i += 1;
        }
        tables
    };
    let mut sum = !0u32;
    let mut parts = data.chunks_exact(8);
    for part in &mut parts {
        let part = u64::from_le_bytes(part.try_into().unwrap_or_default()) ^ u64::from(sum);
        sum = 0;
        for (table, byte) in TABLES.iter().rev().zip(part.to_le_bytes()) {
            sum ^= table[usize::from(byte)];
        }
    }
    for byte in parts.remainder() {
        sum = sum >> 8 ^ TABLES[0][usize::from(sum as u8 ^ byte)];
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
