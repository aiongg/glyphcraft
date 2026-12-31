//! What an agent may write: no file whose text includes something outside the folders.
//!
//! Feature code is read later with the rights of whoever compiles it, so this is asked where the bytes of a request's
//! file are written, whatever the file is called and whichever command writes it. An include that the file at that place
//! already has may stay: saving a font that has one adds nothing.

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::{Component, Path};

/// Longest text between `include` and the closing bracket that is read.
const MAX_STATEMENT: usize = 8192;
/// Most different includes of one file.
const MAX_INCLUDES: usize = 10_000;

/// The paths of the `include(…)` statements in the bytes fed so far.
#[derive(Default)]
struct Includes {
    carry: Vec<u8>,
    found: BTreeSet<String>,
    /// A statement did not end within [`MAX_STATEMENT`], so what it names is not known.
    unended: bool,
    /// Bytes have come.
    started: bool,
}

impl Includes {
    fn feed(&mut self, bytes: &[u8], last: bool) {
        self.carry.extend_from_slice(bytes);
        // A statement that may go on in the next bytes is read then.
        let until = if last { self.carry.len() } else { self.carry.len().saturating_sub(MAX_STATEMENT + 7) };
        let starts = self.carry.windows(7).take(until).enumerate().filter(|(_, word)| *word == b"include");
        for (at, _) in starts {
            let rest = self.carry.get(at.saturating_add(7)..).unwrap_or_default();
            match statement(rest.get(..MAX_STATEMENT).unwrap_or(rest)) {
                Ok(Some(path)) if self.found.len() <= MAX_INCLUDES => {
                    self.found.insert(path);
                }
                Err(Unended) if rest.len() > MAX_STATEMENT => self.unended = true,
                _ => {}
            }
        }
        self.carry.drain(..until);
    }

    /// The includes of a whole file, compressed or not.
    fn of(bytes: &[u8]) -> io::Result<Includes> {
        let mut includes = Includes::default();
        if crate::gzip::is_gzip(bytes) {
            let text = crate::gzip::decompress(bytes).map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;
            includes.feed(&text, true);
        } else {
            // The main file of a font that is a folder has its texts in lines, each a string of its own.
            let strings = crate::folder::strings(bytes);
            strings.iter().for_each(|text| includes.feed(text.as_bytes(), true));
            if strings.is_empty() {
                includes.feed(bytes, true);
            }
        }
        Ok(includes)
    }
}

/// A statement that goes on past the bytes looked at.
struct Unended;

/// The path of a statement that begins after its `include`: blanks, comments and the escaped blanks of JSON, then the path
/// in brackets. The blanks are those of the compiler.
fn statement(mut rest: &[u8]) -> Result<Option<String>, Unended> {
    loop {
        rest = match rest {
            [b' ' | 0x09..=0x0D, more @ ..] | [b'\\', b'n' | b'r' | b't' | b'f', more @ ..] => more,
            [b'\\', b'u', b'0', b'0', b'0', b'b' | b'B' | b'c' | b'C', more @ ..] => more,
            [b'#', more @ ..] => {
                // It ends at a line end, or at one that JSON has escaped.
                let ends = |at: usize| match more.get(at..) {
                    Some([b'\n' | b'\r', ..]) => true,
                    Some([b'\\', next, ..]) => matches!(next, b'n' | b'r'),
                    _ => false,
                };
                more.get((0..more.len()).find(|&at| ends(at)).ok_or(Unended)?..).ok_or(Unended)?
            }
            [b'(', more @ ..] => {
                let inside = more.get(..more.iter().position(|&b| b == b')').ok_or(Unended)?).ok_or(Unended)?;
                let path = std::str::from_utf8(inside).ok().map(str::trim);
                return Ok(path.filter(|path| !path.is_empty()).map(str::to_string));
            }
            [] => return Err(Unended),
            _ => return Ok(None),
        };
    }
}

/// Refuses `found` when it holds an include that leads out of the folders and that the file at `path` doesn't have.
fn judge(path: &Path, includes: &Includes) -> io::Result<()> {
    let found = &includes.found;
    if found.is_empty() && !includes.unended {
        return Ok(());
    }
    let refused = |why: String| io::Error::new(io::ErrorKind::PermissionDenied, why);
    if includes.unended {
        return Err(refused("automation path rejected: an include statement does not end".to_string()));
    }
    if found.len() > MAX_INCLUDES {
        return Err(refused("automation path rejected: too many includes in one file".to_string()));
    }
    let there = crate::access::unguarded(|| std::fs::read(path)).and_then(|bytes| Includes::of(&bytes)).map(|there| there.found).unwrap_or_default();
    let folder = path.parent().unwrap_or(Path::new("."));
    for include in found.difference(&there) {
        let written = Path::new(include);
        // A relative path is looked up from the font's folder as well, so none may climb.
        let climbs = written.components().any(|part| part == Component::ParentDir);
        if climbs || crate::access::check_read(&folder.join(written)).is_err() {
            return Err(refused(format!("automation path rejected: the file would include one outside the folder: {include}")));
        }
    }
    Ok(())
}

/// May `bytes` be written to `path`? Always, without roots in force.
pub fn check(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match crate::access::current() {
        Some(_) => judge(path, &Includes::of(bytes)?),
        None => Ok(()),
    }
}

/// [`check`] for a file that is written piece by piece: everything goes on to `out`, then [`Checked::finish`] judges.
pub(crate) struct Checked<W> {
    out: W,
    includes: Option<Includes>,
    /// All of a compressed file, which is read once it is complete.
    packed: Option<Vec<u8>>,
}

impl<W: Write> Checked<W> {
    pub(crate) fn new(out: W) -> Self {
        Checked { out, includes: crate::access::current().map(|_| Includes::default()), packed: None }
    }

    pub(crate) fn finish(mut self, path: &Path) -> io::Result<()> {
        self.out.flush()?;
        let Some(mut includes) = self.includes else { return Ok(()) };
        match self.packed {
            Some(packed) => judge(path, &Includes::of(&packed)?),
            None => {
                includes.feed(&[], true);
                judge(path, &includes)
            }
        }
    }
}

impl<W: Write> Write for Checked<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.out.write(bytes)?;
        if let Some(includes) = &mut self.includes {
            let bytes = bytes.get(..written).unwrap_or_default();
            // The first write holds the header of a compressed file.
            if self.packed.is_none() && includes.carry.is_empty() && !includes.started && crate::gzip::is_gzip(bytes) {
                self.packed = Some(Vec::new());
            }
            includes.started = true;
            match &mut self.packed {
                Some(packed) => packed.extend_from_slice(bytes),
                None => includes.feed(bytes, false),
            }
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red when the include of a font's main file is judged by another path than the one the compiler reads.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_statement_in_lines_names_its_file() {
        let main = br#"{"format": "glyphcraft", "version": 3, "folder": true, "font": {"features": {"prefixes": [
            {"name": "x", "code": {"lines": ["\r", "include(", "/outside/x.fea);"]}}]}}}"#;
        let found = Includes::of(main).unwrap().found;
        assert_eq!(found.into_iter().collect::<Vec<_>>(), ["/outside/x.fea"]);
    }
}
