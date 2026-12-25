//! gzip (RFC 1952) around the native file's bytes (`roundtrip.nativeGzip`).

use std::io::{self, Write};

use miniz_oxide::deflate::core::{CompressorOxide, TDEFLFlush, TDEFLStatus, compress_to_output, create_comp_flags_from_zip_params};

use crate::{FormatError, MAX_BYTES};

const MAGIC: [u8; 2] = [0x1f, 0x8b];

pub fn is_gzip(bytes: &[u8]) -> bool {
    bytes.get(..2) == Some(&MAGIC[..])
}

/// The checksum of data that comes in pieces.
struct Crc {
    table: [u32; 256],
    value: u32,
}

impl Crc {
    fn new() -> Crc {
        let mut table = [0u32; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        Crc { table, value: !0 }
    }

    fn add(&mut self, data: &[u8]) {
        for b in data {
            let i = usize::from((self.value as u8) ^ b);
            self.value = self.table.get(i).copied().unwrap_or(0) ^ (self.value >> 8);
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.add(data);
    !crc.value
}

/// Compresses data that comes in pieces, without a file name or time: the same data gives the same bytes, however it
/// is cut.
pub struct Encoder {
    deflate: Box<CompressorOxide>,
    crc: Crc,
    length: u32,
}

impl Encoder {
    /// Begins a stream in `out`.
    pub fn begin(out: &mut dyn Write) -> io::Result<Encoder> {
        out.write_all(&[MAGIC[0], MAGIC[1], 8, 0, 0, 0, 0, 0, 0, 255])?;
        let deflate = Box::new(CompressorOxide::new(create_comp_flags_from_zip_params(9, 0, 0)));
        Ok(Encoder { deflate, crc: Crc::new(), length: 0 })
    }

    fn put(&mut self, mut data: &[u8], flush: TDEFLFlush, out: &mut dyn Write) -> io::Result<()> {
        let mut failed = None;
        loop {
            let (status, taken) = compress_to_output(&mut self.deflate, data, flush, |bytes| match out.write_all(bytes) {
                Ok(()) => true,
                Err(e) => {
                    failed = Some(e);
                    false
                }
            });
            if let Some(e) = failed.take() {
                return Err(e);
            }
            data = data.get(taken..).unwrap_or_default();
            match status {
                TDEFLStatus::Done => return Ok(()),
                TDEFLStatus::Okay if data.is_empty() && flush != TDEFLFlush::Finish => return Ok(()),
                TDEFLStatus::Okay if taken > 0 => {}
                _ => return Err(io::Error::other("the data cannot be compressed")),
            }
        }
    }

    pub fn write(&mut self, data: &[u8], out: &mut dyn Write) -> io::Result<()> {
        self.crc.add(data);
        self.length = self.length.wrapping_add(data.len() as u32);
        if data.is_empty() { Ok(()) } else { self.put(data, TDEFLFlush::None, out) }
    }

    pub fn finish(mut self, out: &mut dyn Write) -> io::Result<()> {
        self.put(&[], TDEFLFlush::Finish, out)?;
        out.write_all(&(!self.crc.value).to_le_bytes())?;
        out.write_all(&self.length.to_le_bytes())
    }
}

/// The data a gzip stream holds, at most [`MAX_BYTES`].
pub fn decompress(bytes: &[u8]) -> Result<Vec<u8>, FormatError> {
    let bad = |what: &str| FormatError::NotGlyphcraft(format!("gzip: {what}"));
    let flags = *bytes.get(3).ok_or_else(|| bad("the header is cut short"))?;
    if bytes.get(2) != Some(&8) {
        return Err(bad("not deflate-compressed"));
    }
    let mut at = 10usize;
    let u16_at = |i: usize| bytes.get(i..i + 2).and_then(|b| <[u8; 2]>::try_from(b).ok()).map(|b| usize::from(u16::from_le_bytes(b)));
    if flags & 0x04 != 0 {
        at += 2 + u16_at(at).ok_or_else(|| bad("the extra field is cut short"))?;
    }
    for flag in [0x08, 0x10] {
        if flags & flag != 0 {
            let rest = bytes.get(at..).ok_or_else(|| bad("the header is cut short"))?;
            at += rest.iter().position(|b| *b == 0).ok_or_else(|| bad("a header string is not terminated"))? + 1;
        }
    }
    if flags & 0x02 != 0 {
        at += 2;
    }
    let body = bytes.get(at..bytes.len().saturating_sub(8)).ok_or_else(|| bad("the stream is cut short"))?;
    let data = miniz_oxide::inflate::decompress_to_vec_with_limit(body, MAX_BYTES)
        .map_err(|_| bad("the data does not inflate, or is larger than the limit"))?;
    let trailer = bytes.get(bytes.len().saturating_sub(8)..).ok_or_else(|| bad("the trailer is missing"))?;
    let crc = trailer.get(..4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
    if crc != Some(crc32(&data)) {
        return Err(bad("the checksum does not match"));
    }
    Ok(data)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// `data` as a gzip stream.
    pub fn compress(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut z = Encoder::begin(&mut out).unwrap();
        z.write(data, &mut out).unwrap();
        z.finish(&mut out).unwrap();
        out
    }

    #[test]
    fn pieces_compress_to_the_bytes_of_the_whole() {
        let data: Vec<u8> = (0..60_000u32).flat_map(|i| format!("{{\"x\": {}, \"y\": {}}},\n", i * 7919 % 1000, i % 977).into_bytes()).collect();
        let whole = miniz_oxide::deflate::compress_to_vec(&data, 9);
        for size in [1_000, 100_000, data.len()] {
            let mut out = Vec::new();
            let mut z = Encoder::begin(&mut out).unwrap();
            data.chunks(size).for_each(|piece| z.write(piece, &mut out).unwrap());
            z.finish(&mut out).unwrap();
            assert!(out[10..out.len() - 8] == whole, "pieces of {size}");
            assert!(decompress(&out).unwrap() == data);
        }
    }

    #[test]
    fn data_round_trips_and_damage_is_caught() {
        let data = b"{\"format\": \"glyphcraft\"}\n".repeat(100);
        let z = compress(&data);
        assert!(is_gzip(&z) && z.len() < data.len());
        assert_eq!(decompress(&z).unwrap(), data);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let mut bad = z.clone();
        let n = bad.len();
        bad[n - 6] ^= 1;
        assert!(decompress(&bad).is_err());
        for cut in 0..z.len() {
            let _ = decompress(&z[..cut]);
        }
    }
}
