//! PSD (Photoshop document) decoding: the file's merged (flattened) image, which Photoshop stores
//! after the layer data, so the layers, masks, resources and colour tables are skipped; of the layers
//! only their count is read.
//! Rows `image.supportedFormats` and `image-psd`; plan H10.img.1.
//!
//! Reads version 1 files with 8 or 16 bits per channel in gray, RGB or CMYK mode, stored raw or
//! with PackBits. The first channel beyond the colour channels is the image's transparency when the
//! layer count is negative, as Adobe's file format document defines it; otherwise it is a saved
//! selection or a spot colour, and the image is opaque. 16-bit samples are cut to their high byte. Bitmap, indexed, duotone, Lab and multichannel modes, 32
//! bits per channel, large documents (version 2) and ZIP-compressed image data are refused with
//! [`ImageError::Corrupt`] naming what they are.
//!
//! The bytes are untrusted. The size is checked against the caller's budget before the pixel
//! buffer is allocated, the channel count is capped at [`MAX_CHANNELS`], and the file has to hold
//! the image data (raw) or every row's packed bytes (PackBits) before anything is allocated.

use super::{ImageError, Rgba8, be16, be32, check_size, truncated};

/// Most channels a PSD header may state (the format's own limit).
const MAX_CHANNELS: u16 = 56;
/// Bytes of the file header, which holds the size.
const HEADER_LEN: usize = 26;

struct Header {
    version: u16,
    channels: u16,
    width: u32,
    height: u32,
    depth: u16,
    mode: u16,
}

fn header(b: &[u8]) -> Result<Header, ImageError> {
    let cut = || truncated("PSD");
    if b.get(..4) != Some(b"8BPS".as_slice()) {
        return Err(ImageError::Corrupt("the file does not start with a PSD signature".into()));
    }
    Ok(Header {
        version: be16(b, 4).ok_or_else(cut)?,
        channels: be16(b, 12).ok_or_else(cut)?,
        height: be32(b, 14).ok_or_else(cut)?,
        width: be32(b, 18).ok_or_else(cut)?,
        depth: be16(b, 22).ok_or_else(cut)?,
        mode: be16(b, 24).ok_or_else(cut)?,
    })
}

/// The pixel size the header states.
pub(crate) fn size(b: &[u8]) -> Result<(u32, u32), ImageError> {
    let h = header(b)?;
    Ok((h.width, h.height))
}

/// Whether the merged image's first extra channel is its transparency: the layer count in the layer and
/// mask section `section` is negative. The layers of a file with 16 bits per channel stand in an
/// `Lr16` block behind the empty ordinary place.
fn has_transparency(section: &[u8]) -> bool {
    let long = |at: usize| be32(section, at).and_then(|n| usize::try_from(n).ok());
    let negative = |at: usize| section.get(at).is_some_and(|b| b & 0x80 != 0);
    let Some(info) = long(0) else { return false };
    if info >= 2 {
        return negative(4);
    }
    // The global mask comes next, then blocks of a signature, a key, a length and the data, which is
    // padded to four bytes.
    let after_info = info.saturating_add(4);
    let Some(mask) = long(after_info) else { return false };
    let mut at = after_info.saturating_add(4).saturating_add(mask);
    while let Some(head) = section.get(at..at.saturating_add(8)) {
        if !(head.starts_with(b"8BIM") || head.starts_with(b"8B64")) {
            return false;
        }
        let Some(len) = long(at.saturating_add(8)) else { return false };
        let data = at.saturating_add(12);
        if head.ends_with(b"Lr16") {
            return len >= 2 && negative(data);
        }
        at = data.saturating_add(len).saturating_add(3) & !3;
    }
    false
}

/// The merged image of `b` as RGBA, refused beyond `budget` pixels.
pub(crate) fn decode(b: &[u8], budget: u64) -> Result<Rgba8, ImageError> {
    let h = header(b)?;
    if h.version != 1 {
        return Err(ImageError::Corrupt(format!("PSD version {} (large documents) is not decoded", h.version)));
    }
    check_size(h.width, h.height, budget)?;
    if h.channels == 0 || h.channels > MAX_CHANNELS {
        return Err(ImageError::Corrupt(format!("the PSD states {} channels; between 1 and {MAX_CHANNELS} are read", h.channels)));
    }
    let bytes_per_sample = match h.depth {
        8 => 1,
        16 => 2,
        other => return Err(ImageError::Corrupt(format!("PSD images with {other} bits per channel are not decoded"))),
    };
    let colour: usize = match h.mode {
        1 => 1,
        3 => 3,
        4 => 4,
        other => return Err(ImageError::Corrupt(format!("PSD colour mode {other} is not decoded (gray, RGB and CMYK are)"))),
    };
    let channels = usize::from(h.channels);
    if channels < colour {
        return Err(ImageError::Corrupt(format!("the PSD has {channels} channels; its colour mode needs {colour}")));
    }
    // Colour mode data, image resources and layer and mask information: skipped by length.
    let cut = || truncated("PSD");
    let mut at = HEADER_LEN;
    let mut layers: &[u8] = &[];
    for _ in 0..3 {
        let len = usize::try_from(be32(b, at).ok_or_else(cut)?).map_err(|_| cut())?;
        let start = at.checked_add(4).ok_or_else(cut)?;
        at = start.checked_add(len).ok_or_else(cut)?;
        layers = b.get(start..at).ok_or_else(cut)?;
    }
    // The colour channels, then the first extra channel when it is the transparency.
    let used = if channels > colour && has_transparency(layers) { colour + 1 } else { colour };
    let compression = be16(b, at).ok_or_else(cut)?;
    let body = b.get(at + 2..).ok_or_else(cut)?;

    let width = usize::try_from(h.width).map_err(|_| cut())?;
    let rows = usize::try_from(h.height).map_err(|_| cut())?;
    // At most MAX_SIDE × MAX_SIDE × 2 after check_size.
    let row_bytes = width * bytes_per_sample;
    let mut source = match compression {
        0 => {
            let need = row_bytes.checked_mul(rows).and_then(|n| n.checked_mul(used)).ok_or_else(cut)?;
            let data = body.get(..need).ok_or_else(cut)?;
            Rows::Raw(data.chunks_exact(row_bytes))
        }
        1 => {
            // One byte count per row of every channel, then the packed rows.
            let table_len = rows.checked_mul(channels).and_then(|n| n.checked_mul(2)).ok_or_else(cut)?;
            let table = body.get(..table_len).ok_or_else(cut)?;
            let data = body.get(table_len..).ok_or_else(cut)?;
            let used_counts = table.get(..rows * used * 2).ok_or_else(cut)?;
            // A packed row holds at least one two-byte run per 128 samples. Checking the counts
            // against the file first keeps a tiny file from asking for a large buffer.
            let min_row = row_bytes.div_ceil(128) * 2;
            let mut total = 0usize;
            for count in used_counts.as_chunks::<2>().0 {
                let n = usize::from(be16(count, 0).ok_or_else(cut)?);
                if n < min_row {
                    return Err(ImageError::Corrupt("a PSD row is packed into fewer bytes than its width needs".into()));
                }
                total = total.checked_add(n).ok_or_else(cut)?;
            }
            if total > data.len() {
                return Err(cut());
            }
            Rows::Rle { counts: used_counts.as_chunks::<2>().0.iter(), data, scratch: Vec::with_capacity(row_bytes), row_bytes }
        }
        2 | 3 => return Err(ImageError::Corrupt("ZIP-compressed PSD image data is not decoded".into())),
        other => return Err(ImageError::Corrupt(format!("the PSD states an unknown compression {other}"))),
    };

    let pixel_count = width.checked_mul(rows).ok_or_else(cut)?;
    let mut pixels = vec![0u8; pixel_count.checked_mul(4).ok_or_else(cut)?];
    let mut alpha = (used > colour).then(|| vec![255u8; pixel_count]);
    for channel in 0..used {
        let (dest, stride, offset) = match (channel < colour, alpha.as_mut()) {
            (true, _) => (pixels.as_mut_slice(), 4, channel),
            (false, Some(alpha)) => (alpha.as_mut_slice(), 1, 0),
            (false, None) => break,
        };
        for dest_row in dest.chunks_exact_mut(width * stride) {
            let row = source.next_row()?;
            for (d, s) in dest_row.iter_mut().skip(offset).step_by(stride).zip(row.iter().step_by(bytes_per_sample)) {
                *d = *s;
            }
        }
    }

    let mut alphas = alpha.iter().flatten();
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = alphas.next().copied().unwrap_or(255);
        let [c0, c1, c2, c3] = px;
        match colour {
            1 => (*c1, *c2) = (*c0, *c0),
            // Photoshop stores CMYK inverted: a stored 255 is no ink.
            4 => {
                let k = u16::from(*c3);
                let mul = |c: u8| u8::try_from(u16::from(c) * k / 255).unwrap_or(u8::MAX);
                (*c0, *c1, *c2) = (mul(*c0), mul(*c1), mul(*c2));
            }
            _ => {}
        }
        *c3 = a;
    }
    Ok(Rgba8 { width: h.width, height: h.height, pixels })
}

/// The encoded rows of the image data, channel after channel, top to bottom.
enum Rows<'a> {
    Raw(std::slice::ChunksExact<'a, u8>),
    Rle { counts: std::slice::Iter<'a, [u8; 2]>, data: &'a [u8], scratch: Vec<u8>, row_bytes: usize },
}

impl Rows<'_> {
    /// The next row's samples, `row_bytes` long.
    fn next_row(&mut self) -> Result<&[u8], ImageError> {
        match self {
            Rows::Raw(rows) => rows.next().ok_or_else(|| truncated("PSD")),
            Rows::Rle { counts, data, scratch, row_bytes } => {
                let n = counts.next().and_then(|c| be16(c, 0)).ok_or_else(|| truncated("PSD"))?;
                let (packed, rest) = data.split_at_checked(usize::from(n)).ok_or_else(|| truncated("PSD"))?;
                *data = rest;
                unpack(packed, scratch, *row_bytes)?;
                Ok(scratch.as_slice())
            }
        }
    }
}

/// PackBits: a count byte `n` of 0 to 127 is followed by `n + 1` literal bytes; -127 to -1 by one
/// byte repeated `1 - n` times; -128 does nothing. The row has to come out exactly `want` bytes.
fn unpack(src: &[u8], out: &mut Vec<u8>, want: usize) -> Result<(), ImageError> {
    let bad = || ImageError::Corrupt("a PSD row does not unpack to its width".into());
    out.clear();
    let mut it = src.iter();
    while let Some(&control) = it.next() {
        let n = control as i8;
        if n == -128 {
            continue;
        }
        // n ≥ 0: n + 1 literals; n < 0: 1 - n repeats, which is |n| + 1 as well.
        let len = usize::from(n.unsigned_abs()) + 1;
        if out.len().saturating_add(len) > want {
            return Err(bad());
        }
        if n >= 0 {
            for _ in 0..len {
                out.push(*it.next().ok_or_else(bad)?);
            }
        } else {
            let byte = *it.next().ok_or_else(bad)?;
            out.resize(out.len() + len, byte);
        }
    }
    if out.len() == want { Ok(()) } else { Err(bad()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImageFormat, ImageInfo, MAX_PIXELS, decode_rgba, sniff};

    /// A layer section that says no more than a layer count of −1: the merged image has transparency.
    const TRANSPARENT: &[u8] = &[0, 0, 0, 2, 0xFF, 0xFF, 0, 0, 0, 0];

    /// A version 1 PSD whose merged image has transparency when it has a channel to spare, with
    /// `data` as its image data (the compression field first).
    fn psd(width: u32, height: u32, channels: u16, depth: u16, mode: u16, compression: u16, data: &[u8]) -> Vec<u8> {
        psd_with(TRANSPARENT, width, height, channels, depth, mode, compression, data)
    }

    /// [`psd`] with the layer and mask section `layers`.
    #[allow(clippy::too_many_arguments)]
    fn psd_with(layers: &[u8], width: u32, height: u32, channels: u16, depth: u16, mode: u16, compression: u16, data: &[u8]) -> Vec<u8> {
        let mut b = b"8BPS".to_vec();
        b.extend(1u16.to_be_bytes());
        b.extend([0; 6]);
        b.extend(channels.to_be_bytes());
        b.extend(height.to_be_bytes());
        b.extend(width.to_be_bytes());
        b.extend(depth.to_be_bytes());
        b.extend(mode.to_be_bytes());
        // Colour mode data and image resources, the second with some bytes to show the skip by length,
        // then the layer and mask information.
        b.extend(0u32.to_be_bytes());
        b.extend(2u32.to_be_bytes());
        b.extend([9, 9]);
        b.extend(u32::try_from(layers.len()).unwrap().to_be_bytes());
        b.extend(layers);
        b.extend(compression.to_be_bytes());
        b.extend(data);
        b
    }

    #[test]
    fn raw_rgb_with_an_extra_channel_decodes_with_alpha() {
        // 2 × 1: red then green planes, blue plane, alpha plane, and a spot channel that is ignored.
        let planes = [[255, 0], [0, 255], [10, 20], [128, 64], [1, 1]].concat();
        let file = psd(2, 1, 5, 8, 3, 0, &planes);
        assert_eq!(sniff(&file).unwrap(), ImageInfo { format: ImageFormat::Psd, width: 2, height: 1 });
        let image = decode_rgba(&file, MAX_PIXELS).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.pixels, vec![255, 0, 10, 128, 0, 255, 20, 64]);
        // Without the extra channels the image is opaque.
        let opaque = decode_rgba(&psd(2, 1, 3, 8, 3, 0, &planes[..6]), MAX_PIXELS).unwrap();
        assert_eq!(opaque.pixels, vec![255, 0, 10, 255, 0, 255, 20, 255]);
    }

    #[test]
    fn an_extra_channel_is_transparency_only_where_the_layer_count_is_negative() {
        let planes = [[255, 0], [0, 255], [10, 20], [128, 64]].concat();
        let block = |key: &[u8; 4], data: &[u8]| {
            let mut b = b"8BIM".to_vec();
            b.extend(key);
            b.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
            b.extend(data);
            b.resize(b.len().next_multiple_of(4), 0);
            b
        };
        // No layers and no global mask, then the blocks.
        let behind = |blocks: &[Vec<u8>]| [vec![0u8; 8], blocks.concat()].concat();
        let cases: [(Vec<u8>, bool); 7] = [
            (Vec::new(), false),
            (vec![7, 7, 7], false),
            (vec![0, 0, 0, 2, 0, 1, 0, 0, 0, 0], false),
            (TRANSPARENT.to_vec(), true),
            (behind(&[block(b"Patt", &[1, 2, 3]), block(b"Lr16", &[0xFF, 0xFE])]), true),
            (behind(&[block(b"Lr16", &[0, 2])]), false),
            (behind(&[b"8BIMLr16\xFF\xFF\xFF\xFF".to_vec()]), false),
        ];
        for (layers, transparent) in cases {
            let image = decode_rgba(&psd_with(&layers, 2, 1, 4, 8, 3, 0, &planes), MAX_PIXELS).unwrap();
            let alpha: Vec<u8> = image.pixels.iter().skip(3).step_by(4).copied().collect();
            assert_eq!(alpha, if transparent { [128, 64] } else { [255, 255] }, "{layers:?}");
        }
    }

    #[test]
    fn packbits_gray_and_sixteen_bit_decode() {
        // 4 × 1 gray with alpha. Gray row: literal run of 2 (3 bytes), then a repeat of 2 (2 bytes).
        let gray = [1u8, 10, 20, 0xFF, 30]; // n = 1: two literals; n = -1 (0xFF): one byte twice
        let alpha = [0xFD, 200]; // n = -3: four repeats
        let mut data = Vec::new();
        data.extend((gray.len() as u16).to_be_bytes());
        data.extend((alpha.len() as u16).to_be_bytes());
        data.extend(gray);
        data.extend(alpha);
        let image = decode_rgba(&psd(4, 1, 2, 8, 1, 1, &data), MAX_PIXELS).unwrap();
        assert_eq!(image.pixels, vec![10, 10, 10, 200, 20, 20, 20, 200, 30, 30, 30, 200, 30, 30, 30, 200]);

        // 16 bits per channel keep the high byte.
        let wide = [0x12, 0x34, 0xAB, 0xCD, 0x00, 0x01, 0xFF, 0xFF, 0x80, 0x00, 0x7F, 0xFF];
        let image = decode_rgba(&psd(2, 1, 3, 16, 3, 0, &wide), MAX_PIXELS).unwrap();
        assert_eq!(image.pixels, vec![0x12, 0x00, 0x80, 255, 0xAB, 0xFF, 0x7F, 255]);
    }

    #[test]
    fn cmyk_is_stored_inverted() {
        // One pixel: no ink at all (stored 255 everywhere) is white; full black (k stored 0) is black.
        let white = decode_rgba(&psd(1, 1, 4, 8, 4, 0, &[255, 255, 255, 255]), MAX_PIXELS).unwrap();
        assert_eq!(white.pixels, vec![255, 255, 255, 255]);
        let black = decode_rgba(&psd(1, 1, 4, 8, 4, 0, &[255, 255, 255, 0]), MAX_PIXELS).unwrap();
        assert_eq!(black.pixels, vec![0, 0, 0, 255]);
        // Full cyan ink (c stored 0) leaves no red.
        let cyan = decode_rgba(&psd(1, 1, 4, 8, 4, 0, &[0, 255, 255, 255]), MAX_PIXELS).unwrap();
        assert_eq!(cyan.pixels, vec![0, 255, 255, 255]);
    }

    #[test]
    fn unsupported_variants_are_refused_by_name() {
        for (file, what) in [
            (psd(1, 1, 1, 1, 0, 0, &[0]), "1 bits"),
            (psd(1, 1, 1, 8, 7, 0, &[0]), "colour mode 7"),
            (psd(1, 1, 3, 32, 3, 0, &[0; 12]), "32 bits"),
            (psd(1, 1, 3, 8, 3, 2, &[0; 3]), "ZIP"),
            (psd(1, 1, 3, 8, 3, 9, &[0; 3]), "unknown compression"),
        ] {
            match decode_rgba(&file, MAX_PIXELS) {
                Err(ImageError::Corrupt(m)) => assert!(m.contains(what), "{m}"),
                other => panic!("{what}: {other:?}"),
            }
        }
        let mut v2 = psd(1, 1, 3, 8, 3, 0, &[0; 3]);
        v2.splice(4..6, 2u16.to_be_bytes());
        assert!(matches!(decode_rgba(&v2, MAX_PIXELS), Err(ImageError::Corrupt(_))));
    }

    #[test]
    fn hostile_psd_files_fail_without_panicking_or_allocating() {
        let good = psd(2, 1, 4, 8, 3, 0, &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(decode_rgba(&good, MAX_PIXELS).is_ok());
        // Every prefix is refused or read, never a panic.
        for cut in 0..good.len() {
            let _ = sniff(&good[..cut]);
            let _ = decode_rgba(&good[..cut], MAX_PIXELS);
        }
        assert!(matches!(decode_rgba(&good[..good.len() - 1], MAX_PIXELS), Err(ImageError::Corrupt(_))));
        // A header claiming 100,000 × 100,000 pixels, and one claiming 65,535 channels or none.
        let huge = psd(100_000, 100_000, 3, 8, 3, 0, &[]);
        assert!(matches!(decode_rgba(&huge, MAX_PIXELS), Err(ImageError::TooManyPixels { .. })));
        for channels in [0, 57, u16::MAX] {
            assert!(matches!(decode_rgba(&psd(1, 1, channels, 8, 3, 0, &[0; 3]), MAX_PIXELS), Err(ImageError::Corrupt(_))));
        }
        // The caller's budget is honoured.
        assert!(matches!(decode_rgba(&good, 1), Err(ImageError::TooManyPixels { .. })));
        // A zero size.
        assert!(matches!(sniff(&psd(0, 4, 3, 8, 3, 0, &[])), Err(ImageError::Corrupt(_))));
        // A section length that runs past the end of the file or past the address space.
        let mut long = good.clone();
        long.splice(26..30, u32::MAX.to_be_bytes());
        assert!(matches!(decode_rgba(&long, MAX_PIXELS), Err(ImageError::Corrupt(_))));
        // A large raw image whose data is missing is refused before the pixel buffer is allocated.
        let missing = psd(8_000, 8_000, 3, 8, 3, 0, &[1, 2, 3]);
        assert!(matches!(decode_rgba(&missing, MAX_PIXELS), Err(ImageError::Corrupt(_))));
        // PackBits: a row whose count says 1 byte for 8,000 pixels, a run past the row's end, a
        // literal run cut short, and a row that unpacks short.
        let mut tiny = Vec::new();
        for _ in 0..(8_000 * 3) {
            tiny.extend(1u16.to_be_bytes());
        }
        tiny.extend([0; 3]);
        assert!(matches!(decode_rgba(&psd(8_000, 8_000, 3, 8, 3, 1, &tiny), MAX_PIXELS), Err(ImageError::Corrupt(_))));
        for packed in [&[0xFDu8, 7][..], &[0x05, 1, 2][..], &[0x00, 1][..]] {
            let mut data = (packed.len() as u16).to_be_bytes().to_vec();
            data.extend(packed);
            let file = psd(2, 1, 1, 8, 1, 1, &data);
            assert!(matches!(decode_rgba(&file, MAX_PIXELS), Err(ImageError::Corrupt(_))), "{packed:?}");
        }
    }
}
