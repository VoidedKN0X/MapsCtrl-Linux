//! Bounds-checked big-endian / variable-byte reader over one block of a map file
//! (the equivalent of Mapsforge's `ReadBuffer`).

use std::io;

pub(crate) struct ReadBuffer<'a> {
    data: &'a [u8],
    pos: usize,
}

pub(crate) fn corrupt(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

fn eof() -> io::Error {
    corrupt("unexpected end of block")
}

impl<'a> ReadBuffer<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        ReadBuffer { data, pos: 0 }
    }

    #[inline]
    pub fn position(&self) -> usize {
        self.pos
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn set_position(&mut self, pos: usize) -> io::Result<()> {
        if pos > self.data.len() {
            return Err(eof());
        }
        self.pos = pos;
        Ok(())
    }

    pub fn skip(&mut self, n: usize) -> io::Result<()> {
        self.set_position(self.pos.checked_add(n).ok_or_else(eof)?)
    }

    #[inline]
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or_else(eof)?;
        let s = self.data.get(self.pos..end).ok_or_else(eof)?;
        self.pos = end;
        Ok(s)
    }

    #[inline]
    pub fn read_u8(&mut self) -> io::Result<u8> {
        let b = *self.data.get(self.pos).ok_or_else(eof)?;
        self.pos += 1;
        Ok(b)
    }

    pub fn read_i8(&mut self) -> io::Result<i8> {
        Ok(self.read_u8()? as i8)
    }

    pub fn read_i16(&mut self) -> io::Result<i16> {
        let s = self.take(2)?;
        Ok(i16::from_be_bytes([s[0], s[1]]))
    }

    pub fn read_i32(&mut self) -> io::Result<i32> {
        let s = self.take(4)?;
        Ok(i32::from_be_bytes(s.try_into().unwrap()))
    }

    pub fn read_i64(&mut self) -> io::Result<i64> {
        let s = self.take(8)?;
        Ok(i64::from_be_bytes(s.try_into().unwrap()))
    }

    pub fn read_f32(&mut self) -> io::Result<f32> {
        Ok(f32::from_bits(self.read_i32()? as u32))
    }

    /// VBE-U INT. Like Java, bits beyond 32 are dropped (shifts wrap), never panics.
    #[inline]
    pub fn read_var_u(&mut self) -> io::Result<u32> {
        let mut v: u32 = 0;
        let mut shift: u32 = 0;
        loop {
            let b = self.read_u8()?;
            if b & 0x80 == 0 {
                return Ok(v | (b as u32).wrapping_shl(shift));
            }
            v |= ((b & 0x7f) as u32).wrapping_shl(shift);
            shift += 7;
            if shift > 63 {
                return Err(corrupt("variable-byte integer too long"));
            }
        }
    }

    /// VBE-S INT (sign bit 0x40 in the last byte, magnitude encoding).
    #[inline]
    pub fn read_var_s(&mut self) -> io::Result<i32> {
        let mut v: u32 = 0;
        let mut shift: u32 = 0;
        loop {
            let b = self.read_u8()?;
            if b & 0x80 == 0 {
                let v = (v | ((b & 0x3f) as u32).wrapping_shl(shift)) as i32;
                return Ok(if b & 0x40 != 0 { v.wrapping_neg() } else { v });
            }
            v |= ((b & 0x7f) as u32).wrapping_shl(shift);
            shift += 7;
            if shift > 63 {
                return Err(corrupt("variable-byte integer too long"));
            }
        }
    }

    pub fn read_bytes(&mut self, n: usize) -> io::Result<&'a [u8]> {
        self.take(n)
    }

    /// A string of `n` bytes (lossy UTF-8, as Java decodes with replacement characters).
    pub fn read_string_n(&mut self, n: usize) -> io::Result<String> {
        let s = self.take(n)?;
        Ok(match std::str::from_utf8(s) {
            Ok(s) => s.to_owned(),
            Err(_) => String::from_utf8_lossy(s).into_owned(),
        })
    }

    /// Length-prefixed (VBE-U) UTF-8 string.
    pub fn read_string(&mut self) -> io::Result<String> {
        let n = self.read_var_u()? as usize;
        self.read_string_n(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints() {
        // 0x81 0x01 = 1 | (1 << 7) = 129
        let d = [0x81u8, 0x01, 0x05, 0x45, 0x80, 0x41];
        let mut r = ReadBuffer::new(&d);
        assert_eq!(r.read_var_u().unwrap(), 129);
        assert_eq!(r.read_var_s().unwrap(), 5);
        assert_eq!(r.read_var_s().unwrap(), -5);
        // 0x80 0x41: 0 | (1 << 7), negative
        assert_eq!(r.read_var_s().unwrap(), -128);
        assert!(r.read_u8().is_err());
    }
}
