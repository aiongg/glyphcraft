//! Decoding the images of a page (image XObjects and inline images) to straight RGBA.
//!
//! Read: 1, 2, 4, 8 and 16 bits per component in the gray, RGB and CMYK spaces (also as
//! `CalGray`, `CalRGB` and `ICCBased`, by their component count) and `Indexed` over those,
//! `Decode` arrays, image masks (stencils painted in the fill colour), soft masks (`SMask`) and
//! DCT (JPEG) data, with the stream filters `lopdf` decodes. Left undrawn: JPX, CCITT and JBIG2
//! data, `Separation`, `DeviceN` and `Lab` spaces, colour-key and explicit masks.
//!
//! Every size is capped: one image at [`crate::MAX_PDF_IMAGE_PIXELS`] pixels, all images of a
//! page together at [`crate::MAX_PDF_IMAGE_TOTAL_PIXELS`], and the stream data is decoded within
//! the file's [`Budget`].

use glyphcraft_imagery::MAX_SIDE;
use lopdf::{Dictionary, Document, Object, Stream};

use crate::content::colour;
use crate::load::{Budget, deref, number};
use crate::{MAX_PDF_IMAGE_PIXELS, PdfError};

/// A decoded image: `width × height` straight RGBA pixels, rows top to bottom.
pub(crate) struct Decoded {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

/// A colour space an image or shading can use.
#[derive(Clone, Debug)]
pub(crate) enum Space {
    Gray,
    Rgb,
    Cmyk,
    Indexed { base: Box<Space>, hival: usize, table: Vec<u8> },
}

/// Largest colour lookup table read for an `Indexed` space: 256 entries of 4 components.
const MAX_LOOKUP_BYTES: usize = 1_024;
/// Deepest chain of colour space names and arrays followed.
const MAX_SPACE_DEPTH: usize = 4;

impl Space {
    pub(crate) fn components(&self) -> usize {
        match self {
            Space::Gray | Space::Indexed { .. } => 1,
            Space::Rgb => 3,
            Space::Cmyk => 4,
        }
    }

    /// The colour of `comps` (each 0 to 1; as many as [`Space::components`]) as 8-bit RGB.
    pub(crate) fn rgb(&self, comps: &[f64]) -> [u8; 3] {
        colour(comps).unwrap_or([0.0; 3]).map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8)
    }

    fn indexed_rgb(&self, index: u32) -> [u8; 3] {
        let Space::Indexed { base, hival, table } = self else { return [0; 3] };
        let n = base.components();
        let i = usize::try_from(index).unwrap_or(usize::MAX).min(*hival);
        let Some(entry) = i.checked_mul(n).and_then(|from| table.get(from..from.checked_add(n)?)) else { return [0; 3] };
        let mut comps = [0.0f64; 4];
        for (slot, byte) in comps.iter_mut().zip(entry) {
            *slot = f64::from(*byte) / 255.0;
        }
        base.rgb(comps.get(..n).unwrap_or_default())
    }
}

/// The colour space `obj` names or holds, looking names up in the page's `/ColorSpace` resources.
pub(crate) fn space_of(doc: &Document, obj: &Object, resources: Option<&Dictionary>, depth: usize) -> Option<Space> {
    if depth > MAX_SPACE_DEPTH {
        return None;
    }
    match deref(doc, obj).ok()? {
        Object::Name(name) => match name.as_slice() {
            b"DeviceGray" | b"G" | b"CalGray" => Some(Space::Gray),
            b"DeviceRGB" | b"RGB" | b"CalRGB" => Some(Space::Rgb),
            b"DeviceCMYK" | b"CMYK" => Some(Space::Cmyk),
            other => {
                let spaces = crate::load::dict(doc, resources?.get(b"ColorSpace").ok()?)?;
                space_of(doc, spaces.get(other).ok()?, resources, depth + 1)
            }
        },
        Object::Array(items) => {
            let family = deref(doc, items.first()?).ok()?.as_name().ok()?;
            match family {
                b"CalGray" => Some(Space::Gray),
                b"CalRGB" => Some(Space::Rgb),
                b"ICCBased" => {
                    let Object::Stream(profile) = deref(doc, items.get(1)?).ok()? else { return None };
                    match number(doc, profile.dict.get(b"N").ok()?)? as i64 {
                        1 => Some(Space::Gray),
                        3 => Some(Space::Rgb),
                        4 => Some(Space::Cmyk),
                        _ => None,
                    }
                }
                b"Indexed" | b"I" => {
                    let base = space_of(doc, items.get(1)?, resources, depth + 1)?;
                    if matches!(base, Space::Indexed { .. }) {
                        return None;
                    }
                    let hival = number(doc, items.get(2)?)?;
                    if !(0.0..=255.0).contains(&hival) {
                        return None;
                    }
                    let table = match deref(doc, items.get(3)?).ok()? {
                        Object::String(bytes, _) => bytes.clone(),
                        Object::Stream(lookup) => lookup.get_plain_content_with_limit(MAX_LOOKUP_BYTES).ok()?,
                        _ => return None,
                    };
                    Some(Space::Indexed { base: Box::new(base), hival: hival as usize, table })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Sample number `i` of a row, `bpc` bits each.
fn sample(row: &[u8], i: usize, bpc: usize) -> u32 {
    match bpc {
        8 => row.get(i).copied().map_or(0, u32::from),
        16 => {
            let at = i.saturating_mul(2);
            row.get(at..at.saturating_add(2)).and_then(|b| <[u8; 2]>::try_from(b).ok()).map_or(0, |b| u32::from(u16::from_be_bytes(b)))
        }
        1 | 2 | 4 => {
            let bit = i.saturating_mul(bpc);
            let byte = row.get(bit / 8).copied().unwrap_or(0);
            let shift = 8usize.saturating_sub(bpc).saturating_sub(bit % 8);
            u32::from((byte >> shift) & ((1u8 << bpc) - 1))
        }
        _ => 0,
    }
}

/// The samples of `data` (rows padded to whole bytes) as RGBA, or `None` when the data is short.
fn samples(data: &[u8], w: usize, h: usize, bpc: usize, space: &Space, decode: Option<&[f64]>) -> Option<Vec<u8>> {
    let n = space.components();
    let stride = w.checked_mul(n)?.checked_mul(bpc)?.div_ceil(8);
    if data.len() < stride.checked_mul(h)? {
        return None;
    }
    let max = f64::from((1u32 << bpc) - 1);
    let decode = decode.filter(|d| d.len() >= 2 * n && !matches!(space, Space::Indexed { .. }));
    let mut out = Vec::with_capacity(w.checked_mul(h)?.checked_mul(4)?);
    let mut comps = [0.0f64; 4];
    for row in data.chunks_exact(stride).take(h) {
        for x in 0..w {
            let [r, g, b] = if matches!(space, Space::Indexed { .. }) {
                space.indexed_rgb(sample(row, x, bpc))
            } else {
                for (c, slot) in comps.iter_mut().enumerate().take(n) {
                    let v = f64::from(sample(row, x * n + c, bpc)) / max;
                    *slot = match decode {
                        Some(d) => {
                            let lo = d.get(2 * c).copied().unwrap_or(0.0);
                            let hi = d.get(2 * c + 1).copied().unwrap_or(1.0);
                            lo + v * (hi - lo)
                        }
                        None => v,
                    };
                }
                space.rgb(comps.get(..n)?)
            };
            out.extend([r, g, b, 255]);
        }
    }
    Some(out)
}

/// A one-bit stencil painted in `fill`: a 0 bit paints, unless `invert` (a `/Decode [1 0]`).
fn stencil(data: &[u8], w: usize, h: usize, invert: bool, fill: [f64; 3]) -> Option<Vec<u8>> {
    let stride = w.div_ceil(8);
    if data.len() < stride.checked_mul(h)? {
        return None;
    }
    let [r, g, b] = fill.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
    let mut out = Vec::with_capacity(w.checked_mul(h)?.checked_mul(4)?);
    for row in data.chunks_exact(stride).take(h) {
        for x in 0..w {
            let paint = (sample(row, x, 1) == 0) != invert;
            out.extend([r, g, b, if paint { 255 } else { 0 }]);
        }
    }
    Some(out)
}

/// The stream's data with its filters undone, allowed at least `declared` bytes; `None` for data
/// that is damaged, uses a filter not read or expands past its own allowance, an error when it
/// expands past what the file may still decode.
fn plain(budget: &mut Budget, stream: &Stream, declared: usize) -> Result<Option<Vec<u8>>, PdfError> {
    match budget.decode_image(stream, declared) {
        Ok(data) => Ok(data),
        Err(PdfError::Read(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The bytes an image of `w` by `h` samples of `n` components at `bpc` bits decodes to: rows
/// padded to whole bytes, plus a predictor byte per row.
fn declared_size(w: usize, h: usize, n: usize, bpc: usize) -> usize {
    w.saturating_mul(n).saturating_mul(bpc).div_ceil(8).saturating_add(1).saturating_mul(h)
}

fn numbers(doc: &Document, obj: &Object) -> Option<Vec<f64>> {
    let Object::Array(items) = deref(doc, obj).ok()? else { return None };
    if items.len() > 64 {
        return None;
    }
    items.iter().map(|o| number(doc, o)).collect()
}

/// The image in `stream` as RGBA, charged to `left` (the pixels this page may still decode).
/// `Ok(None)` when the image is of a kind not drawn or is damaged; an error only when a limit of
/// the file is hit. `fill` colours an image mask.
pub(crate) fn decode(
    doc: &Document,
    budget: &mut Budget,
    stream: &Stream,
    resources: Option<&Dictionary>,
    fill: [f64; 3],
    left: &mut usize,
) -> Result<Option<Decoded>, PdfError> {
    decode_inner(doc, budget, stream, resources, fill, left, true)
}

fn decode_inner(
    doc: &Document,
    budget: &mut Budget,
    stream: &Stream,
    resources: Option<&Dictionary>,
    fill: [f64; 3],
    left: &mut usize,
    allow_soft_mask: bool,
) -> Result<Option<Decoded>, PdfError> {
    let d = &stream.dict;
    let side = |key: &[u8]| d.get(key).ok().and_then(|o| number(doc, o)).filter(|v| (1.0..=f64::from(MAX_SIDE)).contains(v)).map(|v| v as usize);
    let (Some(w), Some(h)) = (side(b"Width"), side(b"Height")) else { return Ok(None) };
    let cap = (*left).min(MAX_PDF_IMAGE_PIXELS);
    if w.saturating_mul(h) > cap {
        return Ok(None);
    }
    let mask = d.get(b"ImageMask").ok().and_then(|o| deref(doc, o).ok()).and_then(|o| o.as_bool().ok()).unwrap_or(false);
    let filters: Vec<Vec<u8>> = stream.filters().map(|f| f.into_iter().map(<[u8]>::to_vec).collect()).unwrap_or_default();
    if filters.iter().any(|f| matches!(f.as_slice(), b"JPXDecode" | b"CCITTFaxDecode" | b"JBIG2Decode" | b"Crypt")) {
        return Ok(None);
    }

    let (dw, dh, mut rgba) = if filters.last().is_some_and(|f| matches!(f.as_slice(), b"DCTDecode")) {
        if mask {
            return Ok(None);
        }
        let jpeg = if filters.len() == 1 {
            stream.content.clone()
        } else {
            // Filters before the JPEG data (ASCII or Flate wrappers) come off first.
            let mut inner = stream.clone();
            let before = filters.iter().take(filters.len() - 1).map(|f| Object::Name(f.clone())).collect();
            inner.dict.set(b"Filter".to_vec(), Object::Array(before));
            inner.dict.remove(b"DecodeParms");
            let Some(bytes) = plain(budget, &inner, 0)? else { return Ok(None) };
            bytes
        };
        // A page places the samples as they are stored: PDF gives an Exif orientation no meaning,
        // and a writer that keeps one turns the image in the page's content.
        match glyphcraft_imagery::decode_rgba_as_stored(&jpeg, cap as u64) {
            Ok(img) => (img.width as usize, img.height as usize, img.pixels),
            Err(_) => return Ok(None),
        }
    } else {
        let bpc = if mask { 1 } else { d.get(b"BitsPerComponent").ok().and_then(|o| number(doc, o)).map_or(8, |v| v as usize) };
        if !matches!(bpc, 1 | 2 | 4 | 8 | 16) {
            return Ok(None);
        }
        let space = if mask {
            None
        } else {
            let Some(space) = d.get(b"ColorSpace").ok().and_then(|o| space_of(doc, o, resources, 0)) else { return Ok(None) };
            Some(space)
        };
        let n = space.as_ref().map_or(1, Space::components);
        let Some(data) = plain(budget, stream, declared_size(w, h, n, bpc))? else { return Ok(None) };
        let decode = d.get(b"Decode").ok().and_then(|o| numbers(doc, o));
        let pixels = match &space {
            None => stencil(&data, w, h, decode.as_ref().and_then(|v| v.first()) == Some(&1.0), fill),
            Some(space) => samples(&data, w, h, bpc, space, decode.as_deref()),
        };
        match pixels {
            Some(p) => (w, h, p),
            None => return Ok(None),
        }
    };
    *left = left.saturating_sub(dw.saturating_mul(dh));

    if allow_soft_mask
        && let Some(Object::Stream(soft)) = d.get(b"SMask").ok().and_then(|o| deref(doc, o).ok())
        && let Some(alpha) = decode_inner(doc, budget, soft, resources, [0.0; 3], left, false)?
    {
        let (mw, mh) = (alpha.width as usize, alpha.height as usize);
        for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (i % dw, i / dw);
            let at = (y * mh / dh * mw + x * mw / dw) * 4;
            if let (Some(a), [_, _, _, pa]) = (alpha.rgba.get(at), px) {
                *pa = *a;
            }
        }
    }
    let (Ok(width), Ok(height)) = (u32::try_from(dw), u32::try_from(dh)) else { return Ok(None) };
    Ok(Some(Decoded { width, height, rgba }))
}

/// An inline image's stream: the dictionary's abbreviated keys and filter names spelled out.
pub(crate) fn inline_stream(raw: &Dictionary, data: Vec<u8>) -> Stream {
    let mut dict = Dictionary::new();
    for (key, value) in raw.iter() {
        let full: &[u8] = match key.as_slice() {
            b"BPC" => b"BitsPerComponent",
            b"CS" => b"ColorSpace",
            b"D" => b"Decode",
            b"DP" => b"DecodeParms",
            b"F" => b"Filter",
            b"H" => b"Height",
            b"IM" => b"ImageMask",
            b"I" => b"Interpolate",
            b"W" => b"Width",
            other => other,
        };
        let value = if full == b"Filter" { expand_filters(value) } else { value.clone() };
        dict.set(full.to_vec(), value);
    }
    Stream::new(dict, data)
}

fn expand_filters(value: &Object) -> Object {
    let full = |name: &[u8]| -> Vec<u8> {
        match name {
            b"Fl" => b"FlateDecode".to_vec(),
            b"AHx" => b"ASCIIHexDecode".to_vec(),
            b"A85" => b"ASCII85Decode".to_vec(),
            b"LZW" => b"LZWDecode".to_vec(),
            b"RL" => b"RunLengthDecode".to_vec(),
            b"CCF" => b"CCITTFaxDecode".to_vec(),
            b"DCT" => b"DCTDecode".to_vec(),
            other => other.to_vec(),
        }
    };
    match value {
        Object::Name(n) => Object::Name(full(n)),
        Object::Array(items) => Object::Array(items.iter().map(expand_filters).collect()),
        other => other.clone(),
    }
}

/// How many bytes an unfiltered inline image's data takes, when its dictionary says: the data
/// then ends there, whatever bytes it holds.
pub(crate) fn inline_data_len(raw: &Dictionary) -> Option<usize> {
    if raw.has(b"F") || raw.has(b"Filter") {
        return None;
    }
    let get = |short: &[u8], long: &[u8]| raw.get(short).or_else(|_| raw.get(long)).ok();
    let int = |short: &[u8], long: &[u8]| get(short, long).and_then(|o| o.as_i64().ok()).and_then(|v| usize::try_from(v).ok());
    let (w, h) = (int(b"W", b"Width")?, int(b"H", b"Height")?);
    let (bpc, n) = if get(b"IM", b"ImageMask").and_then(|o| o.as_bool().ok()).unwrap_or(false) {
        (1, 1)
    } else {
        let n = match get(b"CS", b"ColorSpace")? {
            Object::Name(name) => match name.as_slice() {
                b"G" | b"DeviceGray" | b"CalGray" => 1,
                b"RGB" | b"DeviceRGB" | b"CalRGB" => 3,
                b"CMYK" | b"DeviceCMYK" => 4,
                _ => return None,
            },
            Object::Array(items) if matches!(items.first(), Some(Object::Name(n)) if matches!(n.as_slice(), b"I" | b"Indexed")) => 1,
            _ => return None,
        };
        (int(b"BPC", b"BitsPerComponent")?, n)
    };
    w.checked_mul(n)?.checked_mul(bpc)?.div_ceil(8).checked_mul(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_read_every_depth() {
        let gray = Space::Gray;
        // Four 2-bit samples 00 01 10 11 in one byte.
        let out = samples(&[0b0001_1011], 4, 1, 2, &gray, None).unwrap();
        assert_eq!(out, vec![0, 0, 0, 255, 85, 85, 85, 255, 170, 170, 170, 255, 255, 255, 255, 255]);
        // The decode array flips it.
        let out = samples(&[0b0001_1011], 4, 1, 2, &gray, Some(&[1.0, 0.0])).unwrap();
        assert_eq!(out.get(..4), Some(&[255, 255, 255, 255][..]));
        // Short data is refused.
        assert!(samples(&[0], 4, 2, 8, &gray, None).is_none());
        // Indexed: a two-entry palette, one bit a sample.
        let palette = Space::Indexed { base: Box::new(Space::Rgb), hival: 1, table: vec![255, 0, 0, 0, 0, 255] };
        let out = samples(&[0b0100_0000], 2, 1, 1, &palette, None).unwrap();
        assert_eq!(out, vec![255, 0, 0, 255, 0, 0, 255, 255]);
        // An index past hival takes the last entry.
        assert_eq!(palette.indexed_rgb(200), [0, 0, 255]);
    }

    #[test]
    fn stencils_paint_where_the_bit_is_zero() {
        let out = stencil(&[0b1000_0000], 2, 1, false, [1.0, 0.0, 0.0]).unwrap();
        assert_eq!(out, vec![255, 0, 0, 0, 255, 0, 0, 255]);
        let inverted = stencil(&[0b1000_0000], 2, 1, true, [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(inverted, vec![0, 0, 255, 255, 0, 0, 255, 0]);
    }
}
