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
}

impl Includes {
    fn feed(&mut self, bytes: &[u8], last: bool) {
        self.carry.extend_from_slice(bytes);
        // A statement that may go on in the next bytes is read then.
        let until = if last { self.carry.len() } else { self.carry.len().saturating_sub(MAX_STATEMENT) };
        let starts = self.carry.windows(7).take(until).enumerate().filter(|(_, word)| *word == b"include");
        for (at, _) in starts {
            let rest = self.carry.get(at.saturating_add(7)..).unwrap_or_default();
            if let Some(path) = statement(rest.get(..MAX_STATEMENT).unwrap_or(rest))
                && self.found.len() <= MAX_INCLUDES
            {
                self.found.insert(path);
            }
        }
        self.carry.drain(..until);
    }

    fn of(bytes: &[u8]) -> BTreeSet<String> {
        let mut includes = Includes::default();
        includes.feed(bytes, true);
        includes.found
    }
}

/// The path of a statement that begins after its `include`: blanks, comments and the escaped line ends of JSON, then the
/// path in brackets.
fn statement(mut rest: &[u8]) -> Option<String> {
    loop {
        rest = match rest {
            [b' ' | b'\t' | b'\r' | b'\n', more @ ..] | [b'\\', b'n' | b'r' | b't', more @ ..] => more,
            [b'#', more @ ..] => more.get(more.iter().position(|&b| b == b'\n' || b == b'\\')?..)?,
            [b'(', more @ ..] => {
                let inside = more.get(..more.iter().position(|&b| b == b')')?)?;
                let path = std::str::from_utf8(inside).ok()?.trim();
                return (!path.is_empty()).then(|| path.to_string());
            }
            _ => return None,
        };
    }
}

/// Refuses `found` when it holds an include that leads out of the folders and that the file at `path` doesn't have.
fn judge(path: &Path, found: &BTreeSet<String>) -> io::Result<()> {
    if found.is_empty() {
        return Ok(());
    }
    let refused = |why: String| io::Error::new(io::ErrorKind::PermissionDenied, why);
    if found.len() > MAX_INCLUDES {
        return Err(refused("automation path rejected: too many includes in one file".to_string()));
    }
    let there = crate::access::unguarded(|| std::fs::read(path)).map(|bytes| Includes::of(&bytes)).unwrap_or_default();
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
        Some(_) => judge(path, &Includes::of(bytes)),
        None => Ok(()),
    }
}

/// [`check`] for a file that is written piece by piece: everything goes on to `out`, then [`Checked::finish`] judges.
pub(crate) struct Checked<W> {
    out: W,
    includes: Option<Includes>,
}

impl<W: Write> Checked<W> {
    pub(crate) fn new(out: W) -> Self {
        Checked { out, includes: crate::access::current().map(|_| Includes::default()) }
    }

    pub(crate) fn finish(mut self, path: &Path) -> io::Result<()> {
        self.out.flush()?;
        let Some(mut includes) = self.includes else { return Ok(()) };
        includes.feed(&[], true);
        judge(path, &includes.found)
    }
}

impl<W: Write> Write for Checked<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.out.write(bytes)?;
        if let Some(includes) = &mut self.includes {
            includes.feed(bytes.get(..written).unwrap_or_default(), false);
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
