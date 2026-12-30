//! The PDF a drawing app puts on the system clipboard when it puts no text there. The clipboard's text reader carries only
//! text, so the PDF is read per platform: through the system clipboard's own interface on Windows (module `windows`) and
//! macOS (module `macos`), and through the desktop's clipboard tools on Linux and BSD (module `tools`). It is handed on as
//! text (`PDF_FORMAT`), so that it goes where a paste of shapes goes.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(windows, target_os = "macos")))]
mod tools;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
use self::macos as platform;
#[cfg(not(any(windows, target_os = "macos")))]
use self::tools as platform;
#[cfg(windows)]
use self::windows as platform;

use base64::Engine as _;
use glyphcraft_kit::engine::cmd::PDF_FORMAT;

/// What reading the clipboard's PDF gave: the PDF, `None` when the clipboard holds none, or why it could not be read.
pub type PdfRead = Result<Option<Vec<u8>>, String>;

/// The largest PDF that is taken: as base64 it stays under the largest text a paste reads.
const MAX_PDF: usize = 11 << 20;

/// The PDF Mime as const
const PDF_MIME: &str = "application/pdf";

/// The clipboard's PDF as the text of a paste; nothing when there is none, or it is too large.
pub fn pdf() -> Option<String> {
    let pdf = platform::read_flavour(PDF_MIME, MAX_PDF).ok().flatten()?;
    Some(format!(r#"{{"format":"{PDF_FORMAT}","pdf":"{}"}}"#, base64::engine::general_purpose::STANDARD.encode(pdf)))
}

/// The data of the first of `names` the clipboard holds, for a system clipboard that names its
/// formats (Windows) or types (macOS) itself.
///
/// `find` looks a name up and answers what `size` and `copy` need, or `None` when the
/// clipboard holds nothing under it; `size` gives the bytes held, so that more than `max` are
/// refused before they are copied; `copy` gives the bytes. A name whose data is empty is passed
/// over.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code, reason = "only Windows and macOS name their formats"))]
fn read_named<H>(
    names: &[&str],
    max: usize,
    mut find: impl FnMut(&str) -> Option<H>,
    size: impl Fn(&H) -> usize,
    mut copy: impl FnMut(H) -> Result<Vec<u8>, String>,
) -> PdfRead {
    for &name in names {
        let Some(held) = find(name) else { continue };
        if size(&held) > max {
            return Err(too_large(max));
        }
        let data = copy(held)?;
        // The size was read before the copy; a copy is never allowed to give more.
        if data.len() > max {
            return Err(too_large(max));
        }
        if !data.is_empty() {
            return Ok(Some(data));
        }
    }
    Ok(None)
}

fn too_large(max: usize) -> String {
    format!("it is larger than {} MiB", max >> 20)
}

#[cfg(test)]
mod tests {
    use super::read_named;

    /// A clipboard holding `(name, data)` pairs.
    fn read(held: &[(&str, &[u8])], names: &[&str], max: usize) -> super::PdfRead {
        let find = |name: &str| held.iter().find(|(n, _)| *n == name).map(|(_, data)| data.to_vec());
        read_named(names, max, find, Vec::len, Ok)
    }

    #[test]
    fn the_first_name_held_is_read_and_more_than_the_cap_is_refused() {
        let names = ["Portable Document Format", "PDF"];
        assert_eq!(read(&[("PDF", b"%PDF-b"), ("Portable Document Format", b"%PDF-a")], &names, 16), Ok(Some(b"%PDF-a".to_vec())));
        assert_eq!(
            read(&[("Portable Document Format", b""), ("PDF", b"%PDF-b")], &names, 16),
            Ok(Some(b"%PDF-b".to_vec())),
            "empty data passed over"
        );
        assert_eq!(read(&[("public.utf8-plain-text", b"text")], &names, 16), Ok(None), "no PDF");
        assert!(read(&[("PDF", b"%PDF-1.7 and more")], &names, 8).is_err(), "over the cap");
        // A copy that gives more than the size said is refused too.
        let grows = read_named(&names, 8, |_| Some(()), |_| 4, |_| Ok(vec![0x25; 9]));
        assert!(grows.is_err(), "a copy over the cap");
    }
}
