//! Minecraft's NBT format (gzip-compressed, big-endian), enough to read and rewrite
//! `level.dat` and write `playerdata/<uuid>.dat` byte-for-byte faithfully. Strings are kept as
//! raw bytes (Java's modified UTF-8) so nothing changes on the way through.

use std::io::{Read, Write};

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    Str(Vec<u8>),
    /// element type id, elements
    List(u8, Vec<Tag>),
    Compound(Vec<(Vec<u8>, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    pub fn id(&self) -> u8 {
        match self {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::Str(_) => 8,
            Tag::List(..) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }
    pub fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(items) => items.iter().find(|(k, _)| k == key.as_bytes()).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Tag> {
        match self {
            Tag::Compound(items) => items.iter_mut().find(|(k, _)| k == key.as_bytes()).map(|(_, v)| v),
            _ => None,
        }
    }
    /// Remove a key from a compound and return its value.
    pub fn take(&mut self, key: &str) -> Option<Tag> {
        match self {
            Tag::Compound(items) => {
                let i = items.iter().position(|(k, _)| k == key.as_bytes())?;
                Some(items.remove(i).1)
            }
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<String> {
        match self {
            Tag::Str(b) => Some(String::from_utf8_lossy(b).to_string()),
            _ => None,
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        if self.i + n > self.b.len() {
            return Err("the file ends too early".into());
        }
        let s = &self.b[self.i..self.i + n];
        self.i += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn len(&mut self) -> Result<usize, String> {
        let n = self.i32()?;
        if n < 0 || n as usize > self.b.len() {
            return Err("a length in the file is impossible".into());
        }
        Ok(n as usize)
    }
    fn string(&mut self) -> Result<Vec<u8>, String> {
        let n = self.i16()? as u16 as usize;
        Ok(self.take(n)?.to_vec())
    }
    fn payload(&mut self, id: u8, depth: usize) -> Result<Tag, String> {
        if depth > 512 {
            return Err("the file nests too deep".into());
        }
        Ok(match id {
            1 => Tag::Byte(self.u8()? as i8),
            2 => Tag::Short(self.i16()?),
            3 => Tag::Int(self.i32()?),
            4 => Tag::Long(self.i64()?),
            5 => Tag::Float(f32::from_bits(self.i32()? as u32)),
            6 => Tag::Double(f64::from_bits(self.i64()? as u64)),
            7 => {
                let n = self.len()?;
                Tag::ByteArray(self.take(n)?.to_vec())
            }
            8 => Tag::Str(self.string()?),
            9 => {
                let elem = self.u8()?;
                let n = self.len()?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(self.payload(elem, depth + 1)?);
                }
                Tag::List(elem, v)
            }
            10 => {
                let mut items = vec![];
                loop {
                    let t = self.u8()?;
                    if t == 0 {
                        break;
                    }
                    let name = self.string()?;
                    items.push((name, self.payload(t, depth + 1)?));
                }
                Tag::Compound(items)
            }
            11 => {
                let n = self.len()?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(self.i32()?);
                }
                Tag::IntArray(v)
            }
            12 => {
                let n = self.len()?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(self.i64()?);
                }
                Tag::LongArray(v)
            }
            other => return Err(format!("unknown NBT tag type {other}")),
        })
    }
}

fn write_payload(out: &mut Vec<u8>, t: &Tag) {
    match t {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Tag::ByteArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            out.extend_from_slice(v);
        }
        Tag::Str(s) => write_string(out, s),
        Tag::List(elem, v) => {
            out.push(if v.is_empty() { *elem } else { v[0].id() });
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for e in v {
                write_payload(out, e);
            }
        }
        Tag::Compound(items) => {
            for (k, v) in items {
                out.push(v.id());
                write_string(out, k);
                write_payload(out, v);
            }
            out.push(0);
        }
        Tag::IntArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
    }
}

fn write_string(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s);
}

/// Read a whole NBT file (gzip-compressed or plain): the root's name and value.
pub fn read(bytes: &[u8]) -> Result<(Vec<u8>, Tag), String> {
    let mut raw = vec![];
    let data: &[u8] = if bytes.starts_with(&[0x1f, 0x8b]) {
        flate2::read::GzDecoder::new(bytes).take(256 * 1024 * 1024).read_to_end(&mut raw).map_err(|e| format!("couldn't unpack it: {e}"))?;
        &raw
    } else {
        bytes
    };
    let mut r = Reader { b: data, i: 0 };
    let id = r.u8()?;
    if id != 10 {
        return Err("it doesn't start with a compound tag".into());
    }
    let name = r.string()?;
    let root = r.payload(10, 0)?;
    Ok((name, root))
}

/// Write a whole NBT file, gzip-compressed like Minecraft does.
pub fn write_gz(name: &[u8], root: &Tag) -> Vec<u8> {
    let mut raw = vec![root.id()];
    write_string(&mut raw, name);
    write_payload(&mut raw, root);
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = enc.write_all(&raw);
    enc.finish().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_all_tag_types() {
        let root = Tag::Compound(vec![(
            b"Data".to_vec(),
            Tag::Compound(vec![
                (b"ByteVal".to_vec(), Tag::Byte(-42)),
                (b"ShortVal".to_vec(), Tag::Short(-12345)),
                (b"IntVal".to_vec(), Tag::Int(123456789)),
                (b"LongVal".to_vec(), Tag::Long(-9876543210123)),
                (b"FloatVal".to_vec(), Tag::Float(3.5)),
                (b"DoubleVal".to_vec(), Tag::Double(-123.456789)),
                (b"ByteArr".to_vec(), Tag::ByteArray(vec![0, 1, 127, 255])),
                (b"LevelName".to_vec(), Tag::Str("Mundo Café".as_bytes().to_vec())),
                (b"EmptyList".to_vec(), Tag::List(0, vec![])),
                (b"Pos".to_vec(), Tag::List(6, vec![Tag::Double(10.5), Tag::Double(64.0), Tag::Double(-20.25)])),
                (b"UUID".to_vec(), Tag::IntArray(vec![0x11223344, 0x55667788, -0x66554433, -0x221100ff])),
                (b"LongArr".to_vec(), Tag::LongArray(vec![1, -2, i64::MAX, i64::MIN])),
            ]),
        )]);
        let gz = write_gz(b"", &root);
        assert!(gz.starts_with(&[0x1f, 0x8b]));
        let (name, decoded) = read(&gz).expect("roundtrip read");
        assert!(name.is_empty());
        assert_eq!(decoded, root);
    }
}
