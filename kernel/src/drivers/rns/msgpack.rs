//! A minimal MessagePack codec, written here because nothing in the ecosystem
//! links into this kernel.
//!
//! Every msgpack crate available either pulls the standard library through
//! `serde_json` and `rmp-serde`, or depends on `num-traits` with its default
//! `std` feature enabled, which Cargo feature unification will not let a
//! dependent turn off: a probe build for `xtensa-esp32s3-none-elf` fails in
//! `num-traits` with `can't find crate for std` on a literal `extern crate std`.
//! LXMF needs only arrays, maps, strings, binary, integers, floats and nil, so
//! the subset is small enough to own.
//!
//! MessagePack is self-delimiting: a decoder reads one value and knows exactly
//! where it ends, so a value may be followed by anything without a length
//! prefix. That property is what lets this decoder return a new offset rather
//! than consuming the whole buffer.

use alloc::string::String;
use alloc::vec::Vec;

/// A decoded msgpack value. LXMF uses strings and binary interchangeably for
/// title and content, so both are kept distinct here and the caller decides.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    UInt(u64),
    Int(i64),
    F32(f32),
    F64(f64),
    /// Raw bytes. MessagePack distinguishes `bin` from `str`; LXMF fields hold
    /// packed bytes inside a `bin`, and confusion between the two is a recorded
    /// failure mode of other implementations.
    Bin(Vec<u8>),
    Str(String),
    Array(Vec<Value>),
    /// Insertion order is preserved and duplicates are not merged. Keys are not
    /// kept as `Value` because every map LXMF uses has small integer or string
    /// keys and comparing them is simpler than ordering arbitrary values.
    Map(Vec<(Value, Value)>),
}

impl Value {
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::UInt(v) => Some(*v),
            Value::Int(v) if *v >= 0 => Some(*v as u64),
            _ => None,
        }
    }

    /// Float value, accepting an integer where a float is expected because a
    /// timestamp may legally arrive as either.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::F64(v) => Some(*v),
            Value::F32(v) => Some(*v as f64),
            Value::UInt(v) => Some(*v as f64),
            Value::Int(v) => Some(*v as f64),
            _ => None,
        }
    }

    /// Bytes of a `bin` or a `str`, since a peer may send either for a text
    /// field and refusing one of them would drop legitimate messages.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bin(b) => Some(b),
            Value::Str(s) => Some(s.as_bytes()),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_map(&self) -> Option<&[(Value, Value)]> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

pub struct Encoder {
    out: Vec<u8>,
}

impl Encoder {
    pub fn new() -> Self {
        Self {
            out: Vec::with_capacity(128),
        }
    }

    pub fn with_capacity(n: usize) -> Self {
        Self {
            out: Vec::with_capacity(n),
        }
    }

    pub fn finish(self) -> Vec<u8> {
        self.out
    }

    /// Appends bytes that are already msgpack-encoded. Used where a value
    /// carries its own header, such as an LXMF field whose payload is a bin of
    /// an inner map: re-encoding it would wrap it twice.
    pub fn extend_raw(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    pub fn nil(&mut self) {
        self.out.push(0xc0);
    }

    pub fn bool(&mut self, v: bool) {
        self.out.push(if v { 0xc3 } else { 0xc2 });
    }

    pub fn uint(&mut self, v: u64) {
        if v < 128 {
            self.out.push(v as u8);
        } else if v <= u8::MAX as u64 {
            self.out.push(0xcc);
            self.out.push(v as u8);
        } else if v <= u16::MAX as u64 {
            self.out.push(0xcd);
            self.out.extend_from_slice(&(v as u16).to_be_bytes());
        } else if v <= u32::MAX as u64 {
            self.out.push(0xce);
            self.out.extend_from_slice(&(v as u32).to_be_bytes());
        } else {
            self.out.push(0xcf);
            self.out.extend_from_slice(&v.to_be_bytes());
        }
    }

    pub fn int(&mut self, v: i64) {
        if v >= 0 {
            self.uint(v as u64);
        } else if v >= -32 {
            self.out.push(v as u8); // negative fixint
        } else if v >= i8::MIN as i64 {
            self.out.push(0xd0);
            self.out.push(v as i8 as u8);
        } else if v >= i16::MIN as i64 {
            self.out.push(0xd1);
            self.out.extend_from_slice(&(v as i16).to_be_bytes());
        } else if v >= i32::MIN as i64 {
            self.out.push(0xd2);
            self.out.extend_from_slice(&(v as i32).to_be_bytes());
        } else {
            self.out.push(0xd3);
            self.out.extend_from_slice(&v.to_be_bytes());
        }
    }

    pub fn f64(&mut self, v: f64) {
        self.out.push(0xcb);
        self.out.extend_from_slice(&v.to_bits().to_be_bytes());
    }

    pub fn bin(&mut self, b: &[u8]) {
        let n = b.len();
        if n <= u8::MAX as usize {
            self.out.push(0xc4);
            self.out.push(n as u8);
        } else if n <= u16::MAX as usize {
            self.out.push(0xc5);
            self.out.extend_from_slice(&(n as u16).to_be_bytes());
        } else {
            self.out.push(0xc6);
            self.out.extend_from_slice(&(n as u32).to_be_bytes());
        }
        self.out.extend_from_slice(b);
    }

    pub fn str(&mut self, s: &str) {
        let b = s.as_bytes();
        let n = b.len();
        if n < 32 {
            self.out.push(0xa0 | n as u8);
        } else if n <= u8::MAX as usize {
            self.out.push(0xd9);
            self.out.push(n as u8);
        } else if n <= u16::MAX as usize {
            self.out.push(0xda);
            self.out.extend_from_slice(&(n as u16).to_be_bytes());
        } else {
            self.out.push(0xdb);
            self.out.extend_from_slice(&(n as u32).to_be_bytes());
        }
        self.out.extend_from_slice(b);
    }

    pub fn array_len(&mut self, n: usize) {
        if n < 16 {
            self.out.push(0x90 | n as u8);
        } else if n <= u16::MAX as usize {
            self.out.push(0xdc);
            self.out.extend_from_slice(&(n as u16).to_be_bytes());
        } else {
            self.out.push(0xdd);
            self.out.extend_from_slice(&(n as u32).to_be_bytes());
        }
    }

    pub fn map_len(&mut self, n: usize) {
        if n < 16 {
            self.out.push(0x80 | n as u8);
        } else if n <= u16::MAX as usize {
            self.out.push(0xde);
            self.out.extend_from_slice(&(n as u16).to_be_bytes());
        } else {
            self.out.push(0xdf);
            self.out.extend_from_slice(&(n as u32).to_be_bytes());
        }
    }
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum MpError {
    UnexpectedEnd,
    BadPrefix(u8),
    TooDeep,
    Utf8,
    Trailing,
}

/// Nesting bound. LXMF's own structure is four deep; this exists so a hostile
/// or corrupt buffer cannot recurse the decoder into a stack overflow.
const MAX_DEPTH: u8 = 16;

pub fn decode(buf: &[u8]) -> Result<(Value, usize), MpError> {
    let mut d = Decoder { buf, pos: 0 };
    let v = d.value(0)?;
    Ok((v, d.pos))
}

/// Decodes exactly one value and requires the whole buffer to be consumed.
pub fn decode_exact(buf: &[u8]) -> Result<Value, MpError> {
    let (v, n) = decode(buf)?;
    if n != buf.len() {
        return Err(MpError::Trailing);
    }
    Ok(v)
}

struct Decoder<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], MpError> {
        let end = self.pos.checked_add(n).ok_or(MpError::UnexpectedEnd)?;
        if end > self.buf.len() {
            return Err(MpError::UnexpectedEnd);
        }
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, MpError> {
        Ok(self.take(1)?[0])
    }

    fn be16(&mut self) -> Result<u16, MpError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn be32(&mut self) -> Result<u32, MpError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn be64(&mut self) -> Result<u64, MpError> {
        let b = self.take(8)?;
        Ok(u64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn string(&mut self, n: usize) -> Result<Value, MpError> {
        let b = self.take(n)?;
        let s = core::str::from_utf8(b).map_err(|_| MpError::Utf8)?;
        Ok(Value::Str(String::from(s)))
    }

    fn value(&mut self, depth: u8) -> Result<Value, MpError> {
        if depth > MAX_DEPTH {
            return Err(MpError::TooDeep);
        }
        let b = self.u8()?;
        match b {
            // positive fixint
            0x00..=0x7f => Ok(Value::UInt(b as u64)),
            // negative fixint
            0xe0..=0xff => Ok(Value::Int(b as i8 as i64)),
            // fixmap
            0x80..=0x8f => self.map((b & 0x0f) as usize, depth),
            // fixarray
            0x90..=0x9f => self.array((b & 0x0f) as usize, depth),
            // fixstr
            0xa0..=0xbf => self.string((b & 0x1f) as usize),
            0xc0 => Ok(Value::Nil),
            0xc2 => Ok(Value::Bool(false)),
            0xc3 => Ok(Value::Bool(true)),
            0xc4 => {
                let n = self.u8()? as usize;
                Ok(Value::Bin(self.take(n)?.to_vec()))
            }
            0xc5 => {
                let n = self.be16()? as usize;
                Ok(Value::Bin(self.take(n)?.to_vec()))
            }
            0xc6 => {
                let n = self.be32()? as usize;
                Ok(Value::Bin(self.take(n)?.to_vec()))
            }
            0xca => {
                let bits = self.be32()?;
                Ok(Value::F32(f32::from_bits(bits)))
            }
            0xcb => {
                let bits = self.be64()?;
                Ok(Value::F64(f64::from_bits(bits)))
            }
            0xcc => Ok(Value::UInt(self.u8()? as u64)),
            0xcd => Ok(Value::UInt(self.be16()? as u64)),
            0xce => Ok(Value::UInt(self.be32()? as u64)),
            0xcf => Ok(Value::UInt(self.be64()?)),
            0xd0 => Ok(Value::Int(self.u8()? as i8 as i64)),
            0xd1 => Ok(Value::Int(self.be16()? as i16 as i64)),
            0xd2 => Ok(Value::Int(self.be32()? as i32 as i64)),
            0xd3 => Ok(Value::Int(self.be64()? as i64)),
            0xd9 => {
                let n = self.u8()? as usize;
                self.string(n)
            }
            0xda => {
                let n = self.be16()? as usize;
                self.string(n)
            }
            0xdb => {
                let n = self.be32()? as usize;
                self.string(n)
            }
            0xdc => {
                let n = self.be16()? as usize;
                self.array(n, depth)
            }
            0xdd => {
                let n = self.be32()? as usize;
                self.array(n, depth)
            }
            0xde => {
                let n = self.be16()? as usize;
                self.map(n, depth)
            }
            0xdf => {
                let n = self.be32()? as usize;
                self.map(n, depth)
            }
            other => Err(MpError::BadPrefix(other)),
        }
    }

    fn array(&mut self, n: usize, depth: u8) -> Result<Value, MpError> {
        // Bound the count against the bytes left: every element costs at least
        // one octet, so a claimed length larger than the remainder is a lie.
        if n > self.buf.len() - self.pos {
            return Err(MpError::UnexpectedEnd);
        }
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(self.value(depth + 1)?);
        }
        Ok(Value::Array(v))
    }

    fn map(&mut self, n: usize, depth: u8) -> Result<Value, MpError> {
        if n > self.buf.len() - self.pos {
            return Err(MpError::UnexpectedEnd);
        }
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            let k = self.value(depth + 1)?;
            let val = self.value(depth + 1)?;
            v.push((k, val));
        }
        Ok(Value::Map(v))
    }
}
