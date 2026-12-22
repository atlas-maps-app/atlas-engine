use crate::{Refused, Why};

/// Takes one number after the other from a part of the input, and never one from
/// beyond its end.
pub struct Reader<'a> {
    /// The input up to the end of the part.
    pub input: &'a [u8],
    /// Where the next number is.
    pub at: usize,
    /// What is wrong if there is none.
    pub short: Why,
}

impl<'a> Reader<'a> {
    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], Refused> {
        let Some(bytes) = self.input.get(self.at..).and_then(|rest| rest.get(..n)) else {
            return Err(Refused { at: self.input.len(), why: self.short });
        };
        self.at += n;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Refused> {
        self.bytes(N).map(|bytes| bytes.try_into().unwrap_or([0; N]))
    }

    pub fn u16(&mut self) -> Result<u16, Refused> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Result<u32, Refused> {
        self.array().map(u32::from_le_bytes)
    }

    /// The highest byte first.
    pub fn u32_big(&mut self) -> Result<u32, Refused> {
        self.array().map(u32::from_be_bytes)
    }

    pub fn f64(&mut self) -> Result<f64, Refused> {
        self.array().map(f64::from_le_bytes)
    }
}
