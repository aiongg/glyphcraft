use glyphcraft_model::{Dimension, NodeKind, Path};
use lopdf::{Dictionary, Document, Object, SaveOptions, Stream, dictionary};

use super::*;

const TOP_200: Placement = Placement::Unscaled { top: 200.0 };

fn name(n: &str) -> Object {
    Object::Name(n.as_bytes().to_vec())
}

fn ints(v: &[i64]) -> Object {
    Object::Array(v.iter().map(|x| Object::Integer(*x)).collect())
}

fn stream(dict: Dictionary, content: &[u8], compress: bool) -> Stream {
    let mut s = Stream::new(dict, content.to_vec());
    if compress {
        s.compress().unwrap();
    }
    s
}

/// A document with one page per entry of `contents`, a 200-point square media box and
/// `resources` on the page tree's root, and `page_keys` on the first page.
fn document(contents: &[&[u8]], resources: Dictionary, page_keys: Dictionary, compress: bool) -> Document {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    for (i, c) in contents.iter().enumerate() {
        let content_id = doc.add_object(stream(Dictionary::new(), c, compress));
        let mut page = dictionary! { "Type" => name("Page"), "Parent" => pages_id, "Contents" => content_id };
        if i == 0 {
            for (k, v) in page_keys.iter() {
                page.set(k.clone(), v.clone());
            }
        }
        kids.push(Object::Reference(doc.add_object(page)));
    }
    let count = kids.len() as i64;
    doc.set_object(
        pages_id,
        dictionary! { "Type" => name("Pages"), "Kids" => kids, "Count" => count, "MediaBox" => ints(&[0, 0, 200, 200]), "Resources" => resources },
    );
    let catalog = doc.add_object(dictionary! { "Type" => name("Catalog"), "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc
}

/// Sets the resources of the page tree's root, which its pages inherit.
fn set_resources(doc: &mut Document, resources: Dictionary) {
    let pages = doc.catalog().unwrap().get(b"Pages").unwrap().as_reference().unwrap();
    doc.get_dictionary_mut(pages).unwrap().set("Resources", resources);
}

fn save(mut doc: Document) -> Vec<u8> {
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn one_page(content: &str) -> Vec<u8> {
    save(document(&[content.as_bytes()], Dictionary::new(), Dictionary::new(), false))
}

/// A PDF of `objects` (object 1 the catalog) with a classic cross-reference table.
fn raw_pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.5\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

fn nodes(p: &Path) -> Vec<(f64, f64, NodeKind)> {
    p.nodes.iter().map(|n| (n.x, n.y, n.kind)).collect()
}

fn err(data: &[u8]) -> PdfError {
    read_pdf(data, TOP_200).unwrap_err()
}

use NodeKind::{Curve, Line, OffCurve};

#[test]
fn pdf_first_page_paths_are_read_in_page_space() {
    let first: &[u8] = b"q 1 0 0 1 10 20 cm 0 0 50 50 re f Q\n100 100 m 150 100 l 150 150 150 150 100 150 c h f";
    let second: &[u8] = b"0 0 10 10 re f";
    // Compressed content, object streams and a cross-reference stream, as current apps write.
    let mut doc = document(&[first, second], Dictionary::new(), Dictionary::new(), true);
    let mut modern = Vec::new();
    doc.save_with_options(&mut modern, SaveOptions::builder().use_object_streams(true).use_xref_streams(true).build()).unwrap();
    let classic = save(document(&[first, second], Dictionary::new(), Dictionary::new(), false));
    for bytes in [modern, classic] {
        assert!(looks_like_pdf(&bytes));
        let out = read_pdf(&bytes, TOP_200).unwrap();
        assert_eq!(out.page_box, Some([0.0, 0.0, 200.0, 200.0]));
        // Only the first page is read.
        assert_eq!(out.paths.len(), 2);
        assert!(out.paths.iter().all(|p| p.closed && p.info.attrs.stroke_width.is_none()));
        assert_eq!(nodes(&out.paths[0]), vec![(10.0, 20.0, Line), (60.0, 20.0, Line), (60.0, 70.0, Line), (10.0, 70.0, Line)]);
        assert_eq!(
            nodes(&out.paths[1]),
            vec![(100.0, 100.0, Line), (150.0, 100.0, Line), (150.0, 150.0, OffCurve), (150.0, 150.0, OffCurve), (100.0, 150.0, Curve)]
        );
        assert_eq!(out.dropped.summary(), None);
    }
}

#[test]
fn pdf_stroke_width_becomes_the_paths_stroke_width() {
    let out = read_pdf(&one_page("2 0 0 2 0 0 cm 3 w 10 10 m 40 10 l S 0 w 10 50 m 40 50 l S 1 0 0 RG 1 w 50 50 20 20 re B"), TOP_200).unwrap();
    assert_eq!(out.paths.len(), 3);
    let [thick, hairline, boxed] = &out.paths[..] else { panic!() };
    assert!(!thick.closed);
    assert_eq!(nodes(thick), vec![(20.0, 20.0, Line), (80.0, 20.0, Line)]);
    assert_eq!(thick.info.attrs.stroke_width, Some(Dimension::Number(6.0)));
    assert!(!thick.info.attrs.fill);
    // A hairline keeps a stroke, one unit wide.
    assert_eq!(hairline.info.attrs.stroke_width, Some(Dimension::Number(1.0)));
    // Filled and stroked: closed, with the stroke width and marked as filled.
    assert!(boxed.closed);
    assert_eq!(nodes(boxed), vec![(100.0, 100.0, Line), (140.0, 100.0, Line), (140.0, 140.0, Line), (100.0, 140.0, Line)]);
    assert_eq!(boxed.info.attrs.stroke_width, Some(Dimension::Number(2.0)));
    assert!(boxed.info.attrs.fill);
    assert_eq!(out.dropped.attributes.get("colour"), Some(&1));
}

#[test]
fn pdf_compressed_stream_bomb_is_refused() {
    // A content stream of 10 MiB of spaces compresses about a thousand times.
    let mut bomb = vec![b' '; 10 << 20];
    bomb.extend_from_slice(b"0 0 10 10 re f");
    let content = save(document(&[&bomb], Dictionary::new(), Dictionary::new(), true));
    assert_eq!(err(&content), PdfError::StreamTooLarge);
    assert_eq!(render_pdf(&content, 1.0, 1 << 20).unwrap_err(), PdfError::StreamTooLarge);

    // An object stream is decoded while the file loads; it is held to the same allowance. The
    // writer drops object streams it did not make, so this file is put together by hand.
    let packed = stream(Dictionary::new(), &vec![b'0'; 10 << 20], true).content;
    let mut objstm = format!("<< /Type /ObjStm /N 1 /First 0 /Filter /FlateDecode /Length {} >>\nstream\n", packed.len()).into_bytes();
    objstm.extend_from_slice(&packed);
    objstm.extend_from_slice(b"\nendstream");
    let object_stream = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_vec(),
        b"<< /Length 14 >>\nstream\n0 0 10 10 re f\nendstream".to_vec(),
        objstm,
    ]);
    assert_eq!(err(&object_stream), PdfError::StreamTooLarge);
    assert!(PdfError::StreamTooLarge.to_string().contains("100 times"));
}

#[test]
fn pdf_text_images_shadings_and_clipping_are_left_out() {
    let content: &[u8] = b"BT /F1 12 Tf (Hi \\) there) Tj ET q 0 0 10 10 re W n 1 0 0 rg 20 20 30 30 re f Q /Im1 Do \
        BI /W 1 /H 1 /BPC 8 /CS /G ID x EI /Sh1 sh 5 5 m 6 6 l n";
    let mut doc = document(&[content], Dictionary::new(), Dictionary::new(), false);
    let image = doc.add_object(stream(
        dictionary! { "Type" => name("XObject"), "Subtype" => name("Image"), "Width" => 1, "Height" => 1, "BitsPerComponent" => 8, "ColorSpace" => name("DeviceGray") },
        &[255],
        false,
    ));
    set_resources(&mut doc, dictionary! { "XObject" => dictionary! { "Im1" => image } });
    let out = read_pdf(&save(doc), TOP_200).unwrap();
    assert_eq!(out.paths.len(), 1);
    assert_eq!(nodes(&out.paths[0])[0], (20.0, 20.0, Line));
    let e = &out.dropped.elements;
    assert_eq!(
        (e.get("text"), e.get("clipping path"), e.get("image"), e.get("shading"), e.get("unpainted path")),
        (Some(&1), Some(&1), Some(&2), Some(&1), Some(&1))
    );
    assert_eq!(out.dropped.attributes.get("colour"), Some(&1));
    assert!(out.dropped.summary().unwrap().contains("text"));
}

#[test]
fn pdf_form_xobjects_draw_with_their_matrix_and_cannot_draw_themselves() {
    let mut doc = document(&[b"1 0 0 1 0 100 cm /Fm1 Do /Fm1 Do"], Dictionary::new(), Dictionary::new(), false);
    let form = doc.add_object(stream(
        dictionary! { "Type" => name("XObject"), "Subtype" => name("Form"), "BBox" => ints(&[0, 0, 100, 100]), "Matrix" => ints(&[1, 0, 0, 1, 50, 0]) },
        b"0 0 10 10 re f",
        true,
    ));
    set_resources(&mut doc, dictionary! { "XObject" => dictionary! { "Fm1" => form } });
    let out = read_pdf(&save(doc), TOP_200).unwrap();
    assert_eq!(out.paths.len(), 2);
    for p in &out.paths {
        assert_eq!(nodes(p), vec![(50.0, 100.0, Line), (60.0, 100.0, Line), (60.0, 110.0, Line), (50.0, 110.0, Line)]);
    }

    let mut doc = document(&[b"/Me Do"], Dictionary::new(), Dictionary::new(), false);
    let me = doc.new_object_id();
    doc.set_object(
        me,
        stream(
            dictionary! { "Subtype" => name("Form"), "BBox" => ints(&[0, 0, 1, 1]), "Resources" => dictionary! { "XObject" => dictionary! { "Me" => me } } },
            b"/Me Do",
            false,
        ),
    );
    set_resources(&mut doc, dictionary! { "XObject" => dictionary! { "Me" => me } });
    assert_eq!(err(&save(doc)), PdfError::TooDeep);
}

#[test]
fn pdf_crop_box_rotation_and_fit_em_place_the_page() {
    let rotated =
        save(document(&[b"0 0 10 10 re f"], Dictionary::new(), dictionary! { "MediaBox" => ints(&[0, 0, 400, 200]), "Rotate" => 90 }, false));
    let out = read_pdf(&rotated, Placement::FitEm { units_per_em: 1000.0, ascender: 800.0 }).unwrap();
    assert_eq!(out.page_box, Some([0.0, 0.0, 400.0, 200.0]));
    // Turned a quarter clockwise, the page is 200 wide and 400 high; its height becomes the em.
    assert_eq!(nodes(&out.paths[0]), vec![(0.0, 800.0, Line), (0.0, 775.0, Line), (25.0, 775.0, Line), (25.0, 800.0, Line)]);

    let cropped = save(document(&[b"0 0 10 10 re f"], Dictionary::new(), dictionary! { "CropBox" => ints(&[0, 0, 100, 100]) }, false));
    let out = read_pdf(&cropped, TOP_200).unwrap();
    assert_eq!(out.page_box, Some([0.0, 0.0, 100.0, 100.0]));
    assert_eq!(nodes(&out.paths[0]), vec![(0.0, 100.0, Line), (10.0, 100.0, Line), (10.0, 110.0, Line), (0.0, 110.0, Line)]);

    // Origin puts the frame's bottom-left corner at the glyph's origin.
    let offset = save(document(&[b"60 30 10 10 re f"], Dictionary::new(), dictionary! { "CropBox" => ints(&[50, 20, 150, 120]) }, false));
    let out = read_pdf(&offset, Placement::Origin).unwrap();
    assert_eq!(nodes(&out.paths[0]), vec![(10.0, 10.0, Line), (20.0, 10.0, Line), (20.0, 20.0, Line), (10.0, 20.0, Line)]);
}

#[test]
fn a_page_in_larger_units_is_read_in_points() {
    let page = |unit: Object, rotate: i64| {
        let keys = dictionary! { "MediaBox" => ints(&[0, 0, 100, 50]), "UserUnit" => unit, "Rotate" => rotate };
        save(document(&[b"0 0 10 10 re f"], Dictionary::new(), keys, false))
    };
    let doubled = page(Object::Real(2.0), 0);
    let out = read_pdf(&doubled, Placement::Origin).unwrap();
    assert_eq!(out.page_box, Some([0.0, 0.0, 200.0, 100.0]));
    assert_eq!(nodes(&out.paths[0]), vec![(0.0, 0.0, Line), (20.0, 0.0, Line), (20.0, 20.0, Line), (0.0, 20.0, Line)]);
    assert_eq!(page_size(&doubled).unwrap(), (200.0, 100.0));
    assert_eq!(page_size(&page(Object::Integer(3), 90)).unwrap(), (150.0, 300.0));
    for bad in [Object::Integer(0), Object::Integer(-2), Object::Integer(1_000_000), name("Two")] {
        assert_eq!(page_size(&page(bad, 0)).unwrap(), (100.0, 50.0));
    }
}

#[test]
fn pdf_hostile_input_fails_with_a_message() {
    assert_eq!(err(b"%!PS-Adobe-3.0\n"), PdfError::NotPdf);
    assert_eq!(err(&one_page(&format!("{}0 0 10 10 re f", "q ".repeat(MAX_PDF_DEPTH + 1)))), PdfError::TooDeep);
    assert_eq!(err(&one_page("99999999999 0 m 0 0 l S")), PdfError::NumberOutOfRange);
    assert_eq!(err(&one_page("1000 0 0 1000 0 0 cm 1500 1500 m 0 0 l S")), PdfError::CoordinateOutOfRange);
    assert_eq!(err(&save(document(&[], Dictionary::new(), Dictionary::new(), false))), PdfError::NoPage);
    assert_eq!(
        read_pdf(&one_page("0 0 10 10 re f"), Placement::FitEm { units_per_em: 0.0, ascender: 800.0 }).unwrap_err().to_string(),
        "the placement is not usable: units per em 0 and ascender 800 must be finite, with a positive em"
    );
    // Cut short, unbalanced or garbled files fail or read what they can, without a panic.
    let whole = one_page("0 0 10 10 re f ( unbalanced <ab [ << /K");
    for end in [10, whole.len() / 2, whole.len() - 20] {
        let _ = read_pdf(&whole[..end], TOP_200);
    }
    assert_eq!(read_pdf(&whole, TOP_200).unwrap().paths.len(), 1);
}

#[test]
fn pdf_page_renders_as_an_image() {
    let content = "0 0 0 rg 0 0 100 100 re f 1 1 1 rg 25 25 50 50 re f \
        0 0 1 rg 120 0 60 60 re 135 15 30 30 re f* \
        1 0 0 RG 4 w 100 90 m 190 90 l S";
    let bytes = save(document(&[content.as_bytes()], Dictionary::new(), dictionary! { "MediaBox" => ints(&[0, 0, 200, 100]) }, false));
    let out = render_pdf(&bytes, 1.0, 1 << 20).unwrap();
    assert_eq!((out.image.width, out.image.height, out.pixels_per_point), (200, 100, 1.0));
    let px = |x: usize, row: usize| -> [u8; 4] {
        let at = (row * 200 + x) * 4;
        out.image.pixels[at..at + 4].try_into().unwrap()
    };
    assert_eq!(px(10, 95), [0, 0, 0, 255]);
    assert_eq!(px(50, 50), [255, 255, 255, 255]);
    assert_eq!(px(125, 80), [0, 0, 255, 255]);
    // The even-odd hole and the unpainted corner stay transparent.
    assert_eq!(px(150, 80)[3], 0);
    assert_eq!(px(190, 30)[3], 0);
    assert_eq!(px(150, 10), [255, 0, 0, 255]);

    // A page that would have more pixels than allowed is drawn at a lower resolution.
    let small = render_pdf(&bytes, 4.0, 200 * 100).unwrap();
    assert_eq!((small.image.width, small.image.height, small.pixels_per_point), (200, 100, 1.0));
}

/// A page of a file is drawn by its number; pages past the last are refused.
#[test]
fn any_page_of_a_pdf_is_drawn() {
    let contents: [&[u8]; 3] = [b"1 0 0 rg 0 0 200 200 re f", b"0 1 0 rg 0 0 200 200 re f", b"0 0 1 rg 0 0 200 200 re f"];
    let bytes = save(document(&contents, Dictionary::new(), Dictionary::new(), true));
    let inks = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    for (page, ink) in inks.into_iter().enumerate() {
        let drawn = render_pdf_page(&bytes, page, 0.1, 1 << 20).unwrap();
        let middle = drawn.image.pixels.len() / 8 * 4 + 40;
        assert_eq!(drawn.image.pixels[middle..middle + 4], ink, "page {page}");
    }
    assert_eq!(page_count(&bytes).unwrap(), 3);
    assert_eq!(render_pdf_page(&bytes, 3, 0.1, 1 << 20).unwrap_err(), PdfError::NoPage);
    assert_eq!(render_pdf_page(&bytes, usize::MAX, 0.1, 1 << 20).unwrap_err(), PdfError::NoPage);
}

#[test]
fn pdf_page_drawn_smaller_keeps_its_bottom_edge_on_the_image_bottom() {
    // 100.1 points tall at about half a pixel per point: 49.5 pixel rows in a 50-row image. The
    // bottom 10 points are black and must reach the image's last row whole, as the traced or
    // shown image is placed from its bottom-left corner.
    let page = Object::Array(vec![Object::Integer(0), Object::Integer(0), Object::Integer(20), Object::Real(100.1)]);
    let bytes = save(document(&["0 0 0 rg 0 0 20 10 re f".as_bytes()], Dictionary::new(), dictionary! { "MediaBox" => page }, false));
    let out = render_pdf(&bytes, 4.0, 500).unwrap();
    assert!(out.pixels_per_point < 0.5, "{}", out.pixels_per_point);
    let (w, h) = (out.image.width as usize, out.image.height as usize);
    let alpha = |row: usize| out.image.pixels[(row * w + w / 2) * 4 + 3];
    assert!(alpha(h - 1) >= 250, "the last row is whole: {}", alpha(h - 1));
    let top = (10.0 * out.pixels_per_point).ceil() as usize;
    assert_eq!(alpha(h - 1 - top), 0, "nothing above 10 points");
}

#[test]
fn pdf_parsed_once_for_drawing_and_measuring_and_the_cache_is_bounded() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use crate::cache::{self, PageCache};

    // Drawing and measuring go through the process's cache, which other tests fill at the same
    // time, so only their agreement is checked here.
    let bytes =
        save(document(&["0 0 0 rg 3 7 11 13 re f".as_bytes()], Dictionary::new(), dictionary! { "MediaBox" => ints(&[0, 0, 37, 41]) }, false));
    let drawn = render_pdf(&bytes, 1.0, 1 << 20).unwrap();
    assert_eq!(page_size(&bytes).unwrap(), (37.0, 41.0));
    assert_eq!((drawn.image.width, drawn.image.height), (37, 41), "drawn at the size measured");
    // A file only measured is parsed for its paths and kept out of the drawing cache.
    let measured =
        save(document(&["0 0 0 rg 1 2 3 4 re f".as_bytes()], Dictionary::new(), dictionary! { "MediaBox" => ints(&[0, 0, 23, 29]) }, false));
    assert_eq!(page_size(&measured).unwrap(), (23.0, 29.0));
    assert_eq!(page_size(&measured).unwrap(), (23.0, 29.0));
    assert!(!cache::lock(&cache::SHARED).holds(&measured));

    // A cache of its own counts the parses.
    let mine = Mutex::new(PageCache::new());
    let parses = AtomicUsize::new(0);
    let get = |data: &[u8]| {
        PageCache::get(&mine, data, |d| {
            parses.fetch_add(1, Ordering::Relaxed);
            crate::load::first_page_drawing(d)
        })
    };
    let pdfs: Vec<Vec<u8>> = (0..=MAX_PDF_CACHE_ENTRIES).map(|i| one_page(&format!("0 0 {} 10 re f", i + 1))).collect();
    let a = get(&pdfs[0]).unwrap();
    let b = get(&pdfs[0]).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(parses.load(Ordering::Relaxed), 1, "the same bytes are parsed once");
    // A failure is kept too.
    assert!(get(b"%PDF-1.5\n1 0 obj").is_err());
    assert!(get(b"%PDF-1.5\n1 0 obj").is_err());
    assert_eq!(parses.load(Ordering::Relaxed), 2);
    // Two more files than the cache holds drop the two least recently used.
    for pdf in &pdfs {
        get(pdf).unwrap();
    }
    let held = cache::lock(&mine);
    assert_eq!(held.len(), MAX_PDF_CACHE_ENTRIES);
    assert!(!held.holds(b"%PDF-1.5\n1 0 obj") && !held.holds(&pdfs[0]));
    assert!(pdfs[1..].iter().all(|pdf| held.holds(pdf)));
    assert_eq!(parses.load(Ordering::Relaxed), 2 + MAX_PDF_CACHE_ENTRIES);
}

/// Every cut and every corrupted byte of a small file, garbled content, structures that refer to
/// themselves, and counts beyond the limits end with a drawing or a message, never a panic.
#[test]
fn pdf_cut_garbled_and_self_referring_files_end_with_a_message() {
    let start = std::time::Instant::now();
    let whole = save(document(&[b"0 0 10 10 re f 1 0 0 rg 5 5 m 9 9 l 20 20 30 30 40 40 c S"], Dictionary::new(), Dictionary::new(), true));
    assert!(read_pdf(&whole, TOP_200).is_ok());
    for end in 0..whole.len() {
        let _ = read_pdf(&whole[..end], TOP_200);
    }
    for i in 0..whole.len() {
        let mut bad = whole.clone();
        bad[i] ^= 0xff;
        let _ = read_pdf(&bad, TOP_200);
        let _ = page_size(&bad);
    }

    // Content that is not text, unterminated strings, names and inline images, and bytes that
    // are not UTF-8.
    let contents: [&[u8]; 9] = [
        b"/\xff\xfe#zz#4 0 0 m \x80\x81 l (\xff\\",
        b"0 0 m 1 1 l S (((((((((",
        b"<abc 0 0 m",
        b"BI /W 1 /H 1 ID \xff\xff\xff",
        b"BI /W 1",
        b"0 0 m 1 1 l S %\xff\xfe comment without an end",
        b"\0\0\0 0 0 10 10 re f",
        b"1e400 0 m 1 1 l S",
        b"nan 0 m inf 1 l S",
    ];
    for content in contents {
        let _ = read_pdf(&save(document(&[content], Dictionary::new(), Dictionary::new(), false)), TOP_200);
    }
    // Operands without an operator, and brackets that never close, stop at the operand limit.
    assert_eq!(err(&one_page(&"[ ".repeat(MAX_PDF_OPERANDS + 1))), PdfError::TooMuchData);
    assert_eq!(err(&one_page(&"<< ".repeat(MAX_PDF_OPERANDS + 1))), PdfError::TooMuchData);
    // More segments than the limit in one path.
    assert_eq!(err(&one_page(&format!("0 0 m {}S", "1 1 l ".repeat(MAX_PDF_SEGMENTS + 1)))), PdfError::TooMuchData);

    // A page tree that lists itself as its own kid, and one too wide to search.
    let cyclic = raw_pdf(&[b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(), b"<< /Type /Pages /Kids [2 0 R 2 0 R] /Count 1 >>".to_vec()]);
    assert!(matches!(err(&cyclic), PdfError::TooDeep | PdfError::TooMuchWork));
    let wide = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{}] /Count 1 >>", "3 0 R ".repeat(MAX_PDF_PAGE_NODES + 1)).into_bytes(),
        b"<< >>".to_vec(),
    ]);
    assert_eq!(err(&wide), PdfError::TooMuchWork);
    // References that point at each other, for the contents and for the page tree.
    let looping = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_vec(),
        b"5 0 R".to_vec(),
        b"4 0 R".to_vec(),
    ]);
    let _ = read_pdf(&looping, TOP_200);
    let looping_root = raw_pdf(&[b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(), b"3 0 R".to_vec(), b"2 0 R".to_vec()]);
    assert!(read_pdf(&looping_root, TOP_200).is_err());
    // Arrays and dictionaries nested far deeper than the parser follows, in the page itself.
    let deep = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /X {}0{} /Y {}0{} >>",
            "[".repeat(100_000),
            "]".repeat(100_000),
            "<< /A ".repeat(50_000),
            " >>".repeat(50_000)
        )
        .into_bytes(),
    ]);
    let _ = read_pdf(&deep, TOP_200);
    // Counts and boxes beyond any range.
    let huge = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 99999999999999999999 /MediaBox [0 0 1e300 -1e300] /Rotate 9223372036854775807 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R /CropBox [5 5 5 5] >>".to_vec(),
        b"<< /Length 99999999999 >>\nstream\n0 0 10 10 re f\nendstream".to_vec(),
    ]);
    let _ = read_pdf(&huge, TOP_200);
    let _ = page_size(&huge);
    let _ = render_pdf(&huge, 1e9, u64::MAX);
    assert!(start.elapsed() < std::time::Duration::from_secs(60), "{:?}", start.elapsed());
}

/// Forms that each draw the one below twice double the work at every level; the work limit
/// stops them, as does a contents array that names one compressed stream many times.
#[test]
fn pdf_doubling_forms_and_repeated_streams_stop_at_a_limit() {
    let start = std::time::Instant::now();
    let mut doc = document(&[b"/F Do"], Dictionary::new(), Dictionary::new(), false);
    let mut inner = doc.add_object(stream(dictionary! { "Subtype" => name("Form"), "BBox" => ints(&[0, 0, 1, 1]) }, b"0 0 1 1 re f", false));
    for _ in 0..40 {
        inner = doc.add_object(stream(
            dictionary! {
                "Subtype" => name("Form"),
                "BBox" => ints(&[0, 0, 1, 1]),
                "Resources" => dictionary! { "XObject" => dictionary! { "A" => inner } },
            },
            b"/A Do /A Do",
            false,
        ));
    }
    set_resources(&mut doc, dictionary! { "XObject" => dictionary! { "F" => inner } });
    let doubling = save(doc);
    assert!(
        matches!(err(&doubling), PdfError::TooMuchWork | PdfError::TooMuchData | PdfError::TooManyPaths | PdfError::TooManyNodes),
        "{:?}",
        err(&doubling)
    );
    let _ = render_pdf(&doubling, 1.0, 1 << 20);

    // One compressed stream of a megabyte of comments that compress little, named 300 times by
    // the page's contents: each part is within its allowance, the parts together are not.
    let mut doc = document(&[b"0 0 10 10 re f"], Dictionary::new(), Dictionary::new(), false);
    let mut noise = Vec::with_capacity((1 << 20) + 64);
    let mut seed = 1u32;
    while noise.len() < 1 << 20 {
        noise.push(b'%');
        for _ in 0..63 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            noise.push(b'a' + (seed >> 16) as u8 % 26);
        }
        noise.push(b'\n');
    }
    let big = doc.add_object(stream(Dictionary::new(), &noise, true));
    let page = doc.get_pages().into_values().next().unwrap();
    doc.get_dictionary_mut(page).unwrap().set("Contents", Object::Array(vec![Object::Reference(big); 300]));
    assert_eq!(err(&save(doc)), PdfError::StreamTooLarge);
    assert!(start.elapsed() < std::time::Duration::from_secs(60), "{:?}", start.elapsed());
}

fn pixel(out: &PdfRaster, x: usize, row: usize) -> [u8; 4] {
    let at = (row * out.image.width as usize + x) * 4;
    out.image.pixels[at..at + 4].try_into().unwrap()
}

fn image_dict(w: i64, h: i64, space: &str, bpc: i64) -> Dictionary {
    dictionary! {
        "Type" => name("XObject"), "Subtype" => name("Image"), "Width" => w, "Height" => h, "BitsPerComponent" => bpc, "ColorSpace" => name(space)
    }
}

/// A document of `content` over a 200-point square, with `xobjects` named in its resources.
fn page_with_images(content: &[u8], xobjects: Vec<(&str, Stream)>) -> Vec<u8> {
    let mut doc = document(&[content], Dictionary::new(), Dictionary::new(), false);
    let mut names = Dictionary::new();
    for (key, image) in xobjects {
        let id = doc.add_object(image);
        names.set(key, id);
    }
    set_resources(&mut doc, dictionary! { "XObject" => names });
    save(doc)
}

#[test]
fn pdf_image_xobjects_are_drawn_where_they_are_placed() {
    // A 2 × 2 image, its first row red then green, its second blue then white, over 50..150.
    let data = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
    let bytes = page_with_images(b"q 100 0 0 100 50 50 cm /Im1 Do Q", vec![("Im1", stream(image_dict(2, 2, "DeviceRGB", 8), &data, true))]);
    let out = render_pdf(&bytes, 1.0, 1 << 20).unwrap();
    assert_eq!((pixel(&out, 60, 60), pixel(&out, 140, 60)), ([255, 0, 0, 255], [0, 255, 0, 255]));
    assert_eq!((pixel(&out, 60, 140), pixel(&out, 140, 140)), ([0, 0, 255, 255], [255, 255, 255, 255]));
    assert_eq!(pixel(&out, 10, 10)[3], 0, "nothing outside the image");
    assert!(!out.dropped.elements.contains_key("image"), "{:?}", out.dropped);
    // The outline reader still reports the image it does not read.
    assert_eq!(read_pdf(&bytes, TOP_200).unwrap().dropped.elements.get("image"), Some(&1));

    // Turned a quarter counter-clockwise: the image's first row (red, green) lies along the left
    // edge, bottom to top, and its second row (blue, white) along the right edge.
    let turned = page_with_images(b"q 0 100 -100 0 150 50 cm /Im1 Do Q", vec![("Im1", stream(image_dict(2, 2, "DeviceRGB", 8), &data, false))]);
    let out = render_pdf(&turned, 1.0, 1 << 20).unwrap();
    assert_eq!(pixel(&out, 60, 140), [255, 0, 0, 255]);
    assert_eq!(pixel(&out, 140, 140), [0, 0, 255, 255]);
}

/// A grey baseline JPEG stored as 16 × 8 pixels, its left half 128 and its right half 228,
/// whose Exif data states `orientation`.
fn photo(orientation: u8) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xE1, 0, 34];
    b.extend(b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01");
    b.extend([0, orientation, 0, 0, 0, 0, 0, 0]);
    b.extend([0xFF, 0xDB, 0, 0x43, 0]);
    b.extend([1; 64]);
    b.extend([0xFF, 0xC0, 0, 11, 8, 0, 8, 0, 16, 1, 1, 0x11, 0]);
    // DC differences of 0 and 10 bits, and end of block as the one AC code.
    b.extend([0xFF, 0xC4, 0, 21, 0x00, 1, 1]);
    b.extend([0; 14]);
    b.extend([0, 10]);
    b.extend([0xFF, 0xC4, 0, 20, 0x10, 1]);
    b.extend([0; 15]);
    b.push(0);
    b.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
    // The first block's difference is 0, the second's 800: 100 above the first.
    b.extend([0x2C, 0x81, 0xFF, 0xD9]);
    b
}

/// A page places the pixels as they are stored: PDF gives an Exif orientation no meaning.
#[test]
fn a_jpeg_in_a_pdf_is_drawn_as_it_is_stored() {
    let mut dict = image_dict(16, 8, "DeviceGray", 8);
    dict.set("Filter", name("DCTDecode"));
    let bytes = page_with_images(b"q 100 0 0 100 50 50 cm /Im1 Do Q", vec![("Im1", stream(dict, &photo(6), false))]);
    let out = render_pdf(&bytes, 1.0, 1 << 20).unwrap();
    let (left, right) = (pixel(&out, 60, 60)[0], pixel(&out, 140, 60)[0]);
    assert!(left < 150 && right > 200, "{left} {right}");
}

#[test]
fn pdf_inline_images_masks_and_soft_masks_are_drawn() {
    // Inline: a 2 × 1 gray image, black then white, its data holding bytes that look like markers.
    let mut content = b"q 100 0 0 100 50 50 cm BI /W 2 /H 1 /BPC 8 /CS /G ID ".to_vec();
    content.extend([0x00, 0xFF]);
    content.extend(b"\nEI Q 1 0 0 rg 0 0 10 10 re f");
    let out = render_pdf(&page_with_images(&content, vec![]), 1.0, 1 << 20).unwrap();
    assert_eq!((pixel(&out, 60, 100), pixel(&out, 140, 100)), ([0, 0, 0, 255], [255, 255, 255, 255]));
    // The path after the inline image is still read.
    assert_eq!(pixel(&out, 5, 195), [255, 0, 0, 255]);

    // An inline image with an indexed palette and a filter name in its short form.
    let mut indexed = b"q 100 0 0 100 50 50 cm BI /W 2 /H 1 /BPC 8 /CS [/I /RGB 1 <FF0000 0000FF>] /F /AHx ID 0001> EI Q".to_vec();
    indexed.push(b'\n');
    let out = render_pdf(&page_with_images(&indexed, vec![]), 1.0, 1 << 20).unwrap();
    assert_eq!((pixel(&out, 60, 100), pixel(&out, 140, 100)), ([255, 0, 0, 255], [0, 0, 255, 255]));

    // An image mask is painted in the fill colour where its bit is 0.
    let mut mask = Dictionary::new();
    mask.set("Subtype", name("Image"));
    mask.set("Width", 2);
    mask.set("Height", 1);
    mask.set("ImageMask", true);
    mask.set("BitsPerComponent", 1);
    let bytes = page_with_images(b"0 0 1 rg q 100 0 0 100 50 50 cm /Im1 Do Q", vec![("Im1", stream(mask, &[0b1000_0000], false))]);
    let out = render_pdf(&bytes, 1.0, 1 << 20).unwrap();
    assert_eq!((pixel(&out, 60, 100)[3], pixel(&out, 140, 100)), (0, [0, 0, 255, 255]));

    // A soft mask sets the alpha, here from a mask of another size.
    let mut doc = document(&[b"q 100 0 0 100 50 50 cm /Im1 Do Q"], Dictionary::new(), Dictionary::new(), false);
    let soft = doc.add_object(stream(image_dict(4, 1, "DeviceGray", 8), &[0, 0, 255, 255], false));
    let mut dict = image_dict(2, 1, "DeviceRGB", 8);
    dict.set("SMask", soft);
    let image = doc.add_object(stream(dict, &[10, 20, 30, 10, 20, 30], false));
    set_resources(&mut doc, dictionary! { "XObject" => dictionary! { "Im1" => image } });
    let out = render_pdf(&save(doc), 1.0, 1 << 20).unwrap();
    assert_eq!((pixel(&out, 60, 100)[3], pixel(&out, 140, 100)), (0, [10, 20, 30, 255]));
}

#[test]
fn pdf_axial_shadings_fill_the_page_or_the_clip() {
    let shading = dictionary! {
        "ShadingType" => 2,
        "ColorSpace" => name("DeviceRGB"),
        "Coords" => ints(&[0, 0, 200, 0]),
        "Extend" => Object::Array(vec![Object::Boolean(true), Object::Boolean(true)]),
        "Function" => dictionary! {
            "FunctionType" => 2, "Domain" => ints(&[0, 1]), "C0" => ints(&[0, 0, 0]), "C1" => ints(&[1, 0, 0]), "N" => 1
        }
    };
    let build = |content: &[u8]| {
        let mut doc = document(&[content], Dictionary::new(), Dictionary::new(), false);
        set_resources(&mut doc, dictionary! { "Shading" => dictionary! { "Sh1" => shading.clone() } });
        render_pdf(&save(doc), 1.0, 1 << 20).unwrap()
    };
    // With no clip, the whole page: black on the left, red on the right, half red in the middle.
    let out = build(b"/Sh1 sh");
    assert_eq!(pixel(&out, 0, 100)[3], 255);
    assert!(pixel(&out, 2, 100)[0] < 6 && pixel(&out, 197, 100)[0] > 250);
    let middle = pixel(&out, 100, 100);
    assert!((125..=130).contains(&middle[0]) && middle[1] == 0 && middle[3] == 255, "{middle:?}");
    assert!(!out.dropped.elements.contains_key("shading"));

    // Through a clipping path, only inside it, and not beyond a later `Q`.
    let out = build(b"q 0 0 100 200 re W n /Sh1 sh Q 0 0 1 rg 150 0 50 50 re f");
    assert_eq!((pixel(&out, 50, 100)[3], pixel(&out, 150, 100)[3]), (255, 0));
    assert_eq!(pixel(&out, 175, 175), [0, 0, 255, 255]);
}

#[test]
fn pdf_shading_kinds_and_functions_not_drawn_are_counted() {
    let mesh = dictionary! { "ShadingType" => 4, "ColorSpace" => name("DeviceRGB") };
    let sampled = dictionary! {
        "ShadingType" => 2, "ColorSpace" => name("DeviceRGB"), "Coords" => ints(&[0, 0, 1, 0]),
        "Function" => dictionary! { "FunctionType" => 0, "Domain" => ints(&[0, 1]) }
    };
    let mut doc = document(&[b"/M sh /S sh /Missing sh"], Dictionary::new(), Dictionary::new(), false);
    set_resources(&mut doc, dictionary! { "Shading" => dictionary! { "M" => mesh, "S" => sampled } });
    let out = render_pdf(&save(doc), 1.0, 1 << 20).unwrap();
    assert_eq!(out.dropped.elements.get("shading"), Some(&3));
    assert_eq!(pixel(&out, 100, 100)[3], 0);
}

#[test]
fn pdf_hostile_images_are_left_out_or_refused() {
    // Too large, too short for their size, a soft mask that is itself, an inline image whose
    // dictionary nests too deep, and one with an unclosed string.
    let mut doc = document(
        &[b"q 100 0 0 100 0 0 cm /Big Do /Short Do /Me Do /Sh9 sh Q BI /W 2 /H 1 /CS [ [ [ [ [ [ ID x EI BI /W 1 /H 1 /CS (abc ID"],
        Dictionary::new(),
        Dictionary::new(),
        false,
    );
    let big = doc.add_object(stream(image_dict(100_000, 100_000, "DeviceGray", 8), &[0], false));
    let short = doc.add_object(stream(image_dict(4, 4, "DeviceGray", 8), &[0, 0, 0], false));
    let me = doc.new_object_id();
    let mut dict = image_dict(1, 1, "DeviceGray", 8);
    dict.set("SMask", me);
    doc.set_object(me, stream(dict, &[200], false));
    set_resources(&mut doc, dictionary! { "XObject" => dictionary! { "Big" => big, "Short" => short, "Me" => me } });
    let bytes = save(doc);
    let out = render_pdf(&bytes, 1.0, 1 << 20).unwrap();
    assert_eq!((out.dropped.elements.get("image"), out.dropped.elements.get("shading")), (Some(&4), Some(&1)));
    assert_eq!(pixel(&out, 50, 150)[3], 200, "the self-masked image is drawn once, with its own alpha");
    assert!(read_pdf(&bytes, TOP_200).is_ok());

    // A flat-colour image compresses far past the usual expansion; it may decode to its declared
    // size, so it is drawn.
    let zeros = vec![0u8; 8 << 20];
    let flat = page_with_images(b"q 100 0 0 100 0 0 cm /Im1 Do Q", vec![("Im1", stream(image_dict(2048, 4096, "DeviceGray", 8), &zeros, true))]);
    let out = render_pdf(&flat, 1.0, 1 << 20).unwrap();
    assert_eq!(out.dropped.elements.get("image"), None);
    assert_eq!(pixel(&out, 50, 150), [0, 0, 0, 255]);
    // A small image whose stream expands past both its declared size and the usual expansion is
    // left out; the rest of the page still draws, and the page still measures.
    let bomb = page_with_images(b"0 0 10 10 re f /Im1 Do", vec![("Im1", stream(image_dict(16, 16, "DeviceGray", 8), &zeros, true))]);
    let out = render_pdf(&bomb, 1.0, 1 << 20).unwrap();
    assert_eq!(out.dropped.elements.get("image"), Some(&1));
    assert_eq!(pixel(&out, 5, 195)[3], 255, "the square is drawn");
    assert_eq!(page_size(&bomb).unwrap(), (200.0, 200.0));
    // Without pictures wanted the same file reads as outlines.
    assert!(read_pdf(&bomb, TOP_200).is_ok());

    // Every prefix of a page with an inline image draws or fails, without a panic.
    let whole = page_with_images(b"q 100 0 0 100 50 50 cm BI /W 2 /H 1 /BPC 8 /CS /G /F [/Fl] ID \x00\xFF EI Q", vec![]);
    for end in (0..whole.len()).step_by(37) {
        let _ = render_pdf(&whole[..end], 1.0, 1 << 20);
    }
}

#[test]
fn a_form_that_leaves_its_states_unbalanced_does_not_move_what_follows() {
    // One form saves more states than it restores, the other restores more than it saved.
    for form in ["q 1 0 0 1 50 50 cm q 1 0 0 1 9 9 cm", "Q Q Q"] {
        let mut doc = document(&[b"q 1 0 0 1 10 0 cm /F Do 0 0 20 20 re f Q 0 0 5 5 re f"], Dictionary::new(), Dictionary::new(), false);
        let id = doc.add_object(stream(dictionary! { "Type" => name("XObject"), "Subtype" => name("Form") }, form.as_bytes(), false));
        set_resources(&mut doc, dictionary! { "XObject" => dictionary! { "F" => id } });
        let out = read_pdf(&save(doc), Placement::Origin).unwrap();
        let lefts: Vec<f64> = out.paths.iter().map(|p| p.nodes.iter().map(|n| n.x).fold(f64::MAX, f64::min)).collect();
        assert_eq!(lefts, vec![10.0, 0.0], "{form}");
    }
}

#[test]
fn a_spot_colour_is_drawn_as_ink() {
    let resources = dictionary! {
        "ColorSpace" => dictionary! { "Spot" => vec![name("Separation"), name("Black"), name("DeviceGray"), Object::Null] }
    };
    let pixel = |content: &str| {
        let page = save(document(&[content.as_bytes()], resources.clone(), Dictionary::new(), false));
        let r = render_pdf_page(&page, 0, 1.0, 1 << 20).unwrap();
        r.image.pixels[..4].to_vec()
    };
    assert_eq!(pixel("/Spot cs 1 scn 0 0 200 200 re f"), [0, 0, 0, 255]);
    assert_eq!(pixel("/Spot cs 0 scn 0 0 200 200 re f"), [255, 255, 255, 255]);
    assert_eq!(pixel("1 g /Spot cs 0 0 200 200 re f"), [0, 0, 0, 255], "a new space starts at full ink");
    assert_eq!(pixel("/Spot cs 1 g 0 0 200 200 re f"), [255, 255, 255, 255], "`g` leaves the space");
}

#[test]
fn a_crop_box_ends_at_the_media_box() {
    let page = |crop: &[i64]| save(document(&[b"0 0 10 10 re f"], Dictionary::new(), dictionary! { "CropBox" => ints(crop) }, false));
    assert_eq!(page_size(&page(&[-50, 100, 500, 900])).unwrap(), (200.0, 100.0));
    assert_eq!(page_size(&page(&[300, 300, 400, 400])).unwrap(), (200.0, 200.0), "a crop box outside the media box says nothing");
}
