//! What an agent may write: no file whose text includes something outside the folders.
//!
//! Feature code is read later with the rights of whoever compiles it, so this is asked where the bytes of a request's
//! file are written, whatever the file is called and whichever command writes it. An include that the file at that place
//! already has may stay: saving a font that has one adds nothing.
//!
//! The paths are those the compiler takes from the text as a reader has it, with the escapes of its strings resolved. The
//! compiler looks a relative one up from the folder beside the font first, also when a file that the font includes names it,
//! so it is judged from the file's folder and from every folder above it that may be read.

use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

/// Longest text between `include` and the closing bracket that is read.
const MAX_STATEMENT: usize = 8192;
/// How much of a file tells whether it is a font in one file.
const HEAD: usize = 4096;
/// Most different includes of one file.
const MAX_INCLUDES: usize = 10_000;
/// The files that make a folder a font of another format, and the endings of such a folder's name, which counts while its
/// files are still being written.
const OTHER_MAINS: [&str; 3] = ["metainfo.plist", "fontinfo.plist", "font.props"];
const OTHER_ENDINGS: [&str; 3] = ["ufo", "glyphspackage", "sfdir"];

/// The paths of the `include(…)` statements in the bytes fed so far.
#[derive(Default)]
struct Includes {
    carry: Vec<u8>,
    found: BTreeSet<String>,
    /// A statement did not end within [`MAX_STATEMENT`], so what it names is not known.
    unended: bool,
    /// Bytes have come.
    started: bool,
    /// The file is the main one of a font that is a folder.
    main: bool,
    /// The file is a font by itself, so its folder is none by it, whatever its name.
    single: bool,
    /// The quoted string that the bytes are in.
    string: Quoted,
}

/// Reads the quoted strings of JSON and of property lists as their bytes come.
#[derive(Default)]
struct Quoted {
    state: State,
    text: Vec<u8>,
    /// The first half of a character that is written as two escapes.
    half: Option<u32>,
}

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Outside,
    Inside,
    Escape,
    /// An escaped number: its base, how many digits may follow, and the value so far.
    Number(u32, u8, u32),
}

impl Quoted {
    /// The string that ends with `byte`, if one does.
    fn take(&mut self, byte: u8) -> Option<Vec<u8>> {
        if let State::Number(base, left, value) = self.state {
            let digit = char::from(byte).to_digit(base);
            let value = digit.map_or(value, |digit| value.saturating_mul(base).saturating_add(digit));
            if digit.is_some() && left > 1 {
                self.state = State::Number(base, left - 1, value);
                return None;
            }
            self.state = State::Inside;
            self.push(value);
            if digit.is_some() {
                return None;
            }
        }
        match self.state {
            State::Outside if byte == b'"' => self.state = State::Inside,
            State::Outside | State::Number(..) => {}
            State::Inside => match byte {
                b'"' => {
                    self.state = State::Outside;
                    return Some(std::mem::take(&mut self.text));
                }
                b'\\' => self.state = State::Escape,
                _ => self.text.push(byte),
            },
            State::Escape => {
                self.state = State::Inside;
                match byte {
                    b'n' => self.text.push(b'\n'),
                    b'r' => self.text.push(b'\r'),
                    b't' => self.text.push(b'\t'),
                    b'f' => self.text.push(0x0C),
                    b'b' => self.text.push(0x08),
                    b'u' | b'U' => self.state = State::Number(16, 4, 0),
                    b'0'..=b'7' => self.state = State::Number(8, 2, u32::from(byte - b'0')),
                    _ => self.text.push(byte),
                }
            }
        }
        None
    }

    fn push(&mut self, value: u32) {
        let value = match (self.half.take(), value) {
            (_, 0xD800..=0xDBFF) => {
                self.half = Some(value);
                return;
            }
            (Some(high), 0xDC00..=0xDFFF) => 0x10000_u32.saturating_add((high.saturating_sub(0xD800) << 10) | (value & 0x3FF)),
            _ => value,
        };
        let mut bytes = [0; 4];
        self.text.extend_from_slice(char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER).encode_utf8(&mut bytes).as_bytes());
    }
}

impl Includes {
    fn feed(&mut self, bytes: &[u8], last: bool) {
        for &byte in bytes {
            if let Some(text) = self.string.take(byte) {
                self.compiled(&text);
                self.scan(&text, text.len());
            }
        }
        let mut carry = std::mem::take(&mut self.carry);
        carry.extend_from_slice(bytes);
        // A statement that may go on in the next bytes is read then.
        let until = if last { carry.len() } else { carry.len().saturating_sub(MAX_STATEMENT + 7) };
        self.scan(&carry, until);
        carry.drain(..until);
        self.carry = carry;
    }

    /// The statements that begin in the first `until` bytes of `text`: also those that only another compiler follows.
    fn scan(&mut self, text: &[u8], until: usize) {
        for (at, _) in text.windows(7).take(until).enumerate().filter(|(_, word)| *word == b"include") {
            let rest = text.get(at.saturating_add(7)..).unwrap_or_default();
            match statement(rest.get(..MAX_STATEMENT).unwrap_or(rest)) {
                Ok(Some(path)) => self.add(&path),
                Err(Unended) if rest.len() > MAX_STATEMENT => self.unended = true,
                _ => {}
            }
        }
    }

    /// The paths that the compiler reads from `text`, a whole piece of feature code.
    fn compiled(&mut self, text: &[u8]) {
        for path in glyphcraft_fea::included_paths(&String::from_utf8_lossy(text)) {
            self.add(path);
        }
    }

    fn add(&mut self, path: &str) {
        if self.found.len() <= MAX_INCLUDES {
            self.found.insert(path.to_string());
        }
    }

    /// The includes of a whole file, compressed or not.
    fn of(bytes: &[u8]) -> io::Result<Includes> {
        let mut includes = Includes { single: crate::folder::is_single(bytes.get(..HEAD).unwrap_or(bytes)), ..Includes::default() };
        if crate::gzip::is_gzip(bytes) {
            let text = crate::gzip::decompress(bytes).map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;
            includes.compiled(&text);
            includes.feed(&text, true);
        } else {
            // The main file of a font that is a folder has its texts in lines, each a string of its own.
            match crate::folder::strings(bytes) {
                Some(Ok(strings)) => {
                    includes.main = true;
                    for text in &strings {
                        includes.compiled(text.as_bytes());
                        includes.scan(text.as_bytes(), text.len());
                    }
                }
                Some(Err(e)) => return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("automation path rejected: {e}"))),
                None => {
                    includes.compiled(bytes);
                    includes.feed(bytes, true);
                }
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

fn refused(why: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("automation path rejected: {why}"))
}

/// Refuses `includes` when one leads out of the folders that the file at `path` doesn't have.
///
/// The compiler looks up a relative path beside a font that is a folder, not in it, whatever its format. So where the folder
/// beside such a font may not be read, the font gets no include it doesn't have.
fn judge(path: &Path, includes: &Includes) -> io::Result<()> {
    if includes.found.is_empty() && !includes.unended {
        return Ok(());
    }
    if includes.unended {
        return Err(refused("an include statement does not end"));
    }
    if includes.found.len() > MAX_INCLUDES {
        return Err(refused("too many includes in one file"));
    }
    let place = place(path)?;
    let fonts: Vec<&Path> =
        place.ancestors().skip(1).filter(|folder| (is_main_of(&place, folder) && !includes.single) || holds_main(folder)).collect();
    // What stands in a folder that is no font yet is not what a person gave the font.
    let counts = fonts.first().is_none_or(|font| is_font(font));
    let there = if counts {
        crate::access::unguarded(|| std::fs::read(&place)).and_then(|bytes| Includes::of(&bytes)).map(|there| there.found)
    } else {
        Ok(BTreeSet::new())
    };
    let there = there.unwrap_or_default();
    let closed = place
        .ancestors()
        .skip(1)
        .filter(|folder| fonts.contains(folder) || is_other_font(folder))
        .any(|font| font.parent().is_none_or(|beside| crate::access::check_read(beside).is_err()));
    // The file's own folder counts whether it may be read or not; those above it as far as they may.
    let above = path.ancestors().skip(2).chain(place.ancestors().skip(2));
    let above = above.filter(|folder| !folder.as_os_str().is_empty() && crate::access::check_read(folder).is_ok());
    let folders: BTreeSet<&Path> = path.parent().into_iter().chain(place.parent()).chain(above).collect();
    for include in includes.found.difference(&there) {
        let written = Path::new(include);
        // A relative path is looked up from the font's folder as well, so none may climb.
        let climbs = written.components().any(|part| part == Component::ParentDir);
        if closed || climbs || folders.iter().any(|folder| crate::access::check_read(&folder.join(written)).is_err()) {
            return Err(refused(format!("the file would include one outside the folder: {include}")));
        }
    }
    Ok(())
}

/// Where `path` is, absolute and with its links and `..` followed, inside the folder that may be written.
fn place(path: &Path) -> io::Result<PathBuf> {
    let Some(roots) = crate::access::current() else { return std::path::absolute(path) };
    let text = path.to_str().ok_or_else(|| refused(format!("not a UTF-8 path: {}", path.display())))?;
    roots.resolved(text, crate::access::Access::Write).map_err(|why| io::Error::new(io::ErrorKind::PermissionDenied, why))
}

/// Whether the file `path` has the place and the name of the main file of a font that is `folder`.
fn is_main_of(path: &Path, folder: &Path) -> bool {
    path.parent() == Some(folder) && path.file_name().is_some_and(is_main_name)
}

fn is_main_name(name: &std::ffi::OsStr) -> bool {
    name.eq_ignore_ascii_case(crate::folder::MAIN)
}

/// Whether `folder` has a file with the name of a font's main file, whatever is in it but a font in one file.
fn holds_main(folder: &Path) -> bool {
    let main = folder.join(crate::folder::MAIN);
    crate::access::unguarded(|| {
        let mut head = Vec::new();
        let read = std::fs::File::open(&main).and_then(|file| file.take(HEAD as u64).read_to_end(&mut head));
        // One that can't be read counts.
        main.is_file() && (read.is_err() || !crate::folder::is_single(&head))
    })
}

/// Whether `folder` is, or by its name is about to be, a font of another format that is a folder.
fn is_other_font(folder: &Path) -> bool {
    let ending = folder.extension().and_then(|e| e.to_str());
    ending.is_some_and(|ending| OTHER_ENDINGS.iter().any(|other| ending.eq_ignore_ascii_case(other)))
        || crate::access::unguarded(|| OTHER_MAINS.iter().any(|main| folder.join(main).is_file()))
}

/// Whether `folder` is a font: one of those that [`holds_main`] finds, so that no main file counts in one place only.
fn is_font(folder: &Path) -> bool {
    holds_main(folder)
        && crate::access::unguarded(|| std::fs::read(folder.join(crate::folder::MAIN))).is_ok_and(|bytes| crate::folder::strings(&bytes).is_some())
}

/// Refuses to make a font of the very folder that everything is kept to. `font` is a [`place`].
fn check_new_font(font: &Path) -> io::Result<()> {
    let out = |beside: &Path| crate::access::check_read(beside).is_err() && crate::access::check_write(beside).is_err();
    if font.parent().is_none_or(out) && !is_font(font) {
        return Err(refused(format!("the folder itself cannot become a font, only one in it: {}", font.display())));
    }
    Ok(())
}

/// May `bytes` be written to `path`? Always, without roots in force.
pub fn check(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if crate::access::current().is_none() {
        return Ok(());
    }
    let includes = Includes::of(bytes)?;
    // The reader takes a folder for a font by any main file that is not a font by itself.
    if includes.main || path.file_name().is_some_and(is_main_name) && !includes.single {
        let place = place(path)?;
        if let Some(font) = place.parent().filter(|font| is_main_of(&place, font)) {
            check_new_font(font)?;
            // What was written there before was judged by its own place, not as a file of a font.
            if !is_font(font) && !crate::access::unguarded(|| crate::output::is_free(font)) {
                return Err(refused(format!("the folder is not empty and no font: {}", font.display())));
            }
        }
    }
    judge(path, &includes)
}

/// [`check`] for the `files` of a font that is, or is about to be, the folder `font`.
pub fn check_folder(font: &Path, files: &crate::folder::Files) -> io::Result<()> {
    if crate::access::current().is_none() {
        return Ok(());
    }
    let font = place(font)?;
    check_new_font(&font)?;
    let font_is_there = is_font(&font);
    // A path below a file can't be followed: the folder that replaces a font in one file is judged by a name beside it, as it is
    // made there.
    let replaces = crate::access::unguarded(|| font.is_file());
    let made = if replaces { font.with_file_name(format!(".{}.new", font.file_name().unwrap_or_default().to_string_lossy())) } else { font.clone() };
    let beside_is_open = font.parent().is_some_and(|beside| crate::access::check_read(beside).is_ok());
    for (path, bytes) in files.iter().filter(|(path, _)| *path == crate::folder::MAIN || path.ends_with(".fea")) {
        let includes = Includes::of(bytes)?;
        judge(&made.join(path), &includes)?;
        // The folder is no font on the disk yet, so its files are judged beside it here.
        if !font_is_there {
            let leads_out = |include: &&String| {
                let beside = font.parent().map(|beside| beside.join(include.as_str()));
                !beside_is_open || beside.is_none_or(|file| crate::access::check_read(&file).is_err())
            };
            if let Some(include) = includes.found.iter().find(leads_out) {
                return Err(refused(format!("the file would include one outside the folder: {include}")));
            }
        }
    }
    Ok(())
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
                // Only fonts in one file are written piece by piece.
                includes.single = true;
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
        // The reader does not look at what it has no use for, so the rest of such a file counts.
        let odd = String::from_utf8_lossy(main).replace("\"folder\"", "\"generator\": 1e999, \"folder\"");
        assert!(Includes::of(odd.as_bytes()).is_err());
    }

    const MAIN_FILE: &str = r#"{"format": "glyphcraft", "version": 3, "folder": true, "font": {}}"#;

    /// Red when an agent writes a file first and makes its folder a font afterwards, so that the file includes another one
    /// than it was judged by.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_folder_of_an_agent_does_not_become_a_font() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-includes-new-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let roots = crate::access::AutomationRoots::new(Some(&dir), Some(&dir)).unwrap();
        let files: crate::folder::Files = [(crate::folder::MAIN.to_string(), MAIN_FILE.as_bytes().to_vec())].into();
        crate::access::confine(roots.as_ref(), || {
            for text in ["include(secret.fea);", MAIN_FILE] {
                assert!(check(&dir.join(crate::folder::MAIN), text.as_bytes()).is_err());
            }
            assert!(check_folder(&dir, &files).is_err() && check_folder(&dir.join("sub/.."), &files).is_err());
            let mut files = files.clone();
            files.insert("features/liga.fea".to_string(), b"include(near.fea);".to_vec());
            assert!(check_folder(&dir.join("Font.glyphcraft"), &files).is_ok());
            // In the place of a font in one file.
            std::fs::write(dir.join("One.glyphcraft"), "{}").unwrap();
            assert!(check_folder(&dir.join("One.glyphcraft"), &files).is_ok());
        });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Red when the check and the compiler take an include to name different files, for any kind of font.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_check_answers_for_what_the_compiler_opens() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-includes-table-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let (kept, outside) = (dir.join("kept"), dir.join("outside"));
        let beside = kept.join("sub");
        std::fs::create_dir_all(&beside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(beside.join("x.fea"), "# near").unwrap();
        std::fs::write(outside.join("x.fea"), "# far").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, beside.join("link")).unwrap();

        let json = |code: &str| serde_json::to_string(code).unwrap();
        let single = |code: &str| format!(r#"{{"format": "glyphcraft", "version": 3, "font": {{"code": {}}}}}"#, json(code));
        let plist = |code: &str| format!("{{ features = ( {{ code = {}; }} ); }}", json(code).replace("\\n", "\\012"));
        let text = |code: &str| code.to_string();
        type Written<'a> = &'a dyn Fn(&str) -> String;
        // The kind, the file that holds the code, and how it holds it.
        let kinds: [(&str, &str, Written); 5] = [
            ("single file", "One.glyphcraft", &single),
            ("folder", "Font.glyphcraft/features/liga.fea", &text),
            ("UFO", "Font.ufo/features.fea", &text),
            ("package", "Font.glyphspackage/fontinfo.plist", &plist),
            (".glyphs", "Font.glyphs", &plist),
        ];
        let far = outside.join("x.fea");
        let far = far.to_str().unwrap();
        // The way it is written, the file the compiler of this app opens for it, and whether the check lets it pass.
        let mut ways = vec![
            ("relative", "include(x.fea);".to_string(), Some(beside.join("x.fea")), true),
            ("..", "include(../../outside/x.fea);".to_string(), Some(outside.join("x.fea")), false),
            // It reads no absolute path; other compilers do.
            ("absolute", format!("include({far});"), None, false),
            ("lines and spaces", format!("include(\n  {far}  \n);"), None, false),
        ];
        if cfg!(unix) {
            ways.push(("link", "include(\n link/x.fea );".to_string(), Some(outside.join("x.fea")), false));
        }
        let roots = crate::access::AutomationRoots::new(Some(&kept), Some(&kept)).unwrap();
        for (kind, file, written) in &kinds {
            for (way, code, opens, passes) in &ways {
                let files = glyphcraft_fea::VirtualFiles::new("features.fea", code).unwrap().with_include_dir(beside.clone());
                let opened = glyphcraft_fea::included_files(&files, &glyphcraft_fea::Limits::default());
                let opened = opened.into_iter().find_map(|file| file.path);
                assert_eq!(&opened, opens, "{kind}, {way}: what the compiler opens");
                let bytes = written(code);
                let answer = crate::access::confine(roots.as_ref(), || check(&beside.join(file), bytes.as_bytes()));
                assert_eq!(answer.is_ok(), *passes, "{kind}, {way}: {answer:?}");
            }
        }

        // Kept to a font that is a folder: the compiler looks beside it, where the agent may not.
        for (kept_to, file, bytes) in
            [("Font.ufo", "features.fea", "include(x.fea);".to_string()), ("P.glyphspackage", "fontinfo.plist", plist("include(x.fea);"))]
        {
            let font = beside.join(kept_to);
            std::fs::create_dir_all(&font).unwrap();
            let roots = crate::access::AutomationRoots::new(Some(&font), Some(&font)).unwrap();
            let answer = crate::access::confine(roots.as_ref(), || check(&font.join(file), bytes.as_bytes()));
            assert!(answer.is_err(), "{kept_to}");
        }
        // A link beside a font, named by a file deeper in the folder that holds the font: looked up beside the font first.
        #[cfg(unix)]
        {
            let deeper = beside.join("more/code.fea");
            let answer = crate::access::confine(roots.as_ref(), || check(&deeper, b"include(link/x.fea);"));
            assert!(answer.is_err());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Red when an agent whose folder is the font itself gets a file beside the font into it.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn an_include_in_a_font_folder_is_looked_up_beside_the_font() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-includes-{}", std::process::id()));
        let font = dir.join("Font.glyphcraft");
        std::fs::create_dir_all(font.join("features")).unwrap();
        std::fs::write(font.join(crate::folder::MAIN), MAIN_FILE).unwrap();
        let of = |root: &Path| {
            let roots = crate::access::AutomationRoots::new(Some(root), Some(root)).unwrap();
            let files = [("features/liga.fea".to_string(), b"include(secret.fea);".to_vec())].into();
            crate::access::confine(roots.as_ref(), || {
                (check(&font.join("features/liga.fea"), b"include(secret.fea);").is_ok(), check_folder(&font, &files).is_ok())
            })
        };
        assert_eq!((of(&font), of(&dir)), ((false, false), (true, true)));
        // A font inside the font is no way round, nor is a path with `..`.
        let inner = font.join("Inner.glyphcraft");
        std::fs::create_dir_all(inner.join("features")).unwrap();
        std::fs::write(inner.join(crate::folder::MAIN), MAIN_FILE).unwrap();
        let roots = crate::access::AutomationRoots::new(Some(&font), Some(&font)).unwrap();
        let refused = |path: &Path| crate::access::confine(roots.as_ref(), || check(path, b"include(secret.fea);").is_err());
        assert!(refused(&inner.join("features/x.fea")));
        assert!(refused(&font.join("Inner.glyphcraft/../features/x.fea")));
        // One the file has already may stay.
        std::fs::write(font.join("features/old.fea"), "include(secret.fea);").unwrap();
        assert!(!refused(&font.join("features/old.fea")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Red when files written into a folder that is no font come into one with a main file written after them, or when a font
    /// in one file that has the name of a main file can't be saved with the include it has.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_main_file_makes_no_font_of_a_folder_with_files() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-includes-steps-{}", std::process::id()));
        let font = dir.join("F");
        std::fs::create_dir_all(font.join("features")).unwrap();
        // It may write the folder beside the font, but not read it.
        let roots = crate::access::AutomationRoots::new(Some(&font), Some(&dir)).unwrap();
        let ok = |path: &Path, text: &str| crate::access::confine(roots.as_ref(), || check(path, text.as_bytes()).is_ok());
        let (main, code) = (font.join(crate::folder::MAIN), font.join("features/x.fea"));
        assert!(ok(&main, MAIN_FILE), "an empty folder");
        assert!(ok(&code, "include(secret.fea);"));
        std::fs::write(&code, "include(secret.fea);").unwrap();
        assert!(!ok(&main, MAIN_FILE) && !ok(&main, "{}"));
        let single = r#"{"format": "glyphcraft", "version": 3, "font": {"code": "include(common.fea);"}}"#;
        std::fs::write(&main, single).unwrap();
        assert!(ok(&main, single) && ok(&font.join("Other.glyphcraft"), single));
        assert!(!ok(&main, MAIN_FILE));
        // A folder font by its keys, one in a single file by its first bytes.
        std::fs::write(&main, MAIN_FILE.replace("folder", "f\\u006flder")).unwrap();
        assert!(!ok(&main, MAIN_FILE));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
