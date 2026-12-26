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

    pub fn u64(&mut self) -> Result<u64, Refused> {
        self.array().map(u64::from_le_bytes)
    }

    /// The highest byte first.
    pub fn u32_big(&mut self) -> Result<u32, Refused> {
        self.array().map(u32::from_be_bytes)
    }

    pub fn u16_big(&mut self) -> Result<u16, Refused> {
        self.array().map(u16::from_be_bytes)
    }

    pub fn i16_big(&mut self) -> Result<i16, Refused> {
        self.array().map(i16::from_be_bytes)
    }

    pub fn i64(&mut self) -> Result<i64, Refused> {
        self.array().map(i64::from_le_bytes)
    }

    pub fn f64(&mut self) -> Result<f64, Refused> {
        self.array().map(f64::from_le_bytes)
    }

    /// Seven bits per byte, the lowest first. The last byte is below 128, and it is not 0
    /// if there are others: every number is written in one way.
    #[inline]
    pub fn number(&mut self) -> Result<u32, Refused> {
        // Most have one.
        if let Some(byte @ 0..128) = self.input.get(self.at) {
            self.at += 1;
            return Ok(u32::from(*byte));
        }
        let at = self.at;
        let mut number = 0;
        for i in 0..5 {
            let byte = self.bytes(1)?[0];
            number |= u64::from(byte & 127) << (7 * i);
            if byte < 128 {
                let refuse = |what| Err(Refused { at, why: Why::Malformed(what) });
                return match u32::try_from(number) {
                    Ok(_) if byte == 0 => refuse("a number in more bytes than it takes"),
                    Ok(number) => Ok(number),
                    Err(_) => refuse("a number of more than 32 bits"),
                };
            }
        }
        Err(Refused { at, why: Why::Malformed("a number of more than 32 bits") })
    }
}
