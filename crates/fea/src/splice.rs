//! What is written into the files before anything else reads them: the code of include
//! statements fea-rs cannot follow, and glyph names for CIDs.
//!
//! fea-rs follows an include statement outside every block and directly in a feature block
//! (`fea.include.contexts`), and reads the file as top-level code anywhere else. The code of a
//! file included in a block of any kind is put in the statement's place here, for what it does
//! depends on the block around it: the script, language and lookup flags in force, the rules
//! before it. In a CID-keyed font `\101` and ranges such as `[\1-\31]` are
//! written as the names of the glyphs with those CIDs (`fea.cid`, `fea.glyphRange.cid`),
//! which fea-rs, knowing each glyph by one name, needs.
//!
//! [`SpliceMap`] takes a place in the result back to the file it came from.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use crate::lift::{Kind, Tok, anonymous_block, next_token, word};
use crate::resolve::{Loaded, View, byte_order_mark, check_nesting, include_statements, parent, resolve};
use crate::{Diagnostic, GlyphOrder, Limits, Severity};

/// The files of one compile with the code put in place.
pub(crate) struct Spliced {
    /// The files fea-rs still reads: the root and what it includes by a statement left as it is.
    pub(crate) files: Loaded,
    pub(crate) map: SpliceMap,
    /// Warnings, placed in the files as written.
    pub(crate) warnings: Vec<Diagnostic>,
}

/// Where each stretch of a changed file came from.
#[derive(Default)]
pub(crate) struct SpliceMap {
    files: HashMap<String, Vec<Piece>>,
}

/// `out` of the new text stands for `source` of `file`: a copy when both are the same length.
struct Piece {
    out: Range<usize>,
    file: String,
    source: Range<usize>,
}

impl SpliceMap {
    /// The file, and the byte offset in it, of the text that starts at `pos` of `file`.
    pub(crate) fn position(&self, file: &str, pos: usize) -> (String, usize) {
        let piece = self.files.get(file).and_then(|pieces| pieces.get(pieces.partition_point(|p| p.out.start <= pos).checked_sub(1)?));
        match piece {
            Some(p) => (p.file.clone(), p.source.start.saturating_add(pos.saturating_sub(p.out.start)).min(p.source.end)),
            None => (file.to_string(), pos),
        }
    }

    /// [`SpliceMap::position`] for the end of a stretch.
    fn end_position(&self, file: &str, end: usize) -> (String, usize) {
        let piece = self.files.get(file).and_then(|pieces| pieces.get(pieces.partition_point(|p| p.out.start < end).checked_sub(1)?));
        match piece {
            Some(p) => {
                let copy = p.out.len() == p.source.len();
                let at = if copy { p.source.start.saturating_add(end.saturating_sub(p.out.start)).min(p.source.end) } else { p.source.end };
                (p.file.clone(), at)
            }
            None => (file.to_string(), end),
        }
    }

    /// The file and range of `span` of `file`. A stretch that runs on into another file ends
    /// where it starts.
    pub(crate) fn locate(&self, file: &str, span: Range<usize>) -> (String, Range<usize>) {
        let (from, start) = self.position(file, span.start);
        if span.is_empty() {
            return (from, start..start);
        }
        let (to, end) = self.end_position(file, span.end);
        let end = if from == to { end.max(start) } else { start };
        (from, start..end)
    }
}

/// The text being written for one file.
#[derive(Default)]
struct Output {
    text: String,
    pieces: Vec<Piece>,
    changed: bool,
}

struct Splicer<'a> {
    files: &'a Loaded,
    order: &'a GlyphOrder,
    limits: &'a Limits,
    /// Why a file has no text ([`crate::resolve::missing`]).
    missing: &'static str,
    root_dir: &'a str,
    /// The bytes written so far, over all files.
    written: usize,
    warnings: Vec<Diagnostic>,
}

impl Splicer<'_> {
    fn too_large(&self, path: &str, at: Range<usize>) -> Diagnostic {
        let message = format!("the feature code with its includes comes to more than {} bytes", self.limits.text_bytes);
        Diagnostic::at(path, at, Severity::Error, message)
    }

    /// Adds `with`, which stands for `source` of `path`.
    fn write(&mut self, path: &str, source: Range<usize>, with: &str, out: &mut Output) -> Result<(), Diagnostic> {
        self.written = self.written.saturating_add(with.len());
        if self.written > self.limits.text_bytes {
            return Err(self.too_large(path, source));
        }
        let start = out.text.len();
        out.text.push_str(with);
        out.pieces.push(Piece { out: start..out.text.len(), file: path.to_string(), source });
        Ok(())
    }

    fn copy(&mut self, path: &str, text: &str, range: Range<usize>, out: &mut Output) -> Result<(), Diagnostic> {
        match text.get(range.clone()) {
            Some(part) if !part.is_empty() => self.write(path, range, part, out),
            _ => Ok(()),
        }
    }

    /// Adds `path` to `out`. `open` counts the blocks open around it, `depth` the files.
    fn file(&mut self, path: &str, open: &mut usize, depth: usize, out: &mut Output) -> Result<(), Diagnostic> {
        let Some(text) = self.files.get(path).cloned() else { return Ok(()) };
        // What a file at the top leaves open, no other file sees.
        if depth <= 1 && !self.order.is_cid_keyed() && !text.contains("include") {
            return self.copy(path, &text, 0..text.len(), out);
        }
        let bytes = text.as_bytes();
        let mut pos = byte_order_mark(&text);
        // What of the text is in `out`, and the first token of the statement being read. The mark of
        // a file put into another is left out: one is only skipped at the start of a file.
        let mut copied = if depth > 1 { pos } else { 0 };
        let mut first: Option<Tok> = None;
        let mut brackets = 0usize;
        while let Some(tok) = next_token(bytes, pos) {
            pos = tok.end.max(pos + 1);
            match tok.kind {
                Kind::Punct(b'{') => {
                    if *open == 0
                        && let Some(start) = first.filter(|t| matches!(word(&text, *t), "anon" | "anonymous"))
                        && let Some(span) = anonymous_block(&text, start.start)
                    {
                        pos = span.end.max(pos);
                    } else {
                        *open = open.saturating_add(1);
                    }
                    first = None;
                }
                Kind::Punct(b'}') => {
                    *open = open.saturating_sub(1);
                    first = None;
                }
                Kind::Punct(b';') => first = None,
                Kind::Punct(b'[') => brackets = brackets.saturating_add(1),
                Kind::Punct(b']') => brackets = brackets.saturating_sub(1),
                Kind::Word if word(&text, tok) == "include" && next_token(bytes, tok.end).is_some_and(|t| t.is(b'(')) => {
                    let Some(start) = next_token(bytes, tok.end).map(|t| t.end) else { break };
                    // The path may hold any character.
                    let Some(len) = bytes.get(start..).and_then(|rest| rest.iter().position(|b| *b == b')')) else { break };
                    let end = start.saturating_add(len).saturating_add(1);
                    pos = end;
                    // In a file whose code goes elsewhere no statement can stay, for a path is looked up
                    // from the file it stands in.
                    if *open == 0 && depth <= 1 {
                        continue;
                    }
                    let raw = text.get(start..start.saturating_add(len)).unwrap_or("").trim_matches(|c: char| c.is_ascii_whitespace());
                    let Some(target) = resolve(self.root_dir, path, raw, |p| self.files.contains_key(p)) else {
                        return Err(Diagnostic::at(path, tok.start..end, Severity::Error, format!("the included file `{raw}` was {}", self.missing)));
                    };
                    if depth >= self.limits.include_depth.min(crate::MAX_INCLUDE_DEPTH) {
                        return Err(Diagnostic::at(path, tok.start..end, Severity::Error, "includes are nested too deep"));
                    }
                    // The statement's semicolon goes with it: an empty statement is an error.
                    let after = next_token(bytes, end).filter(|t| t.is(b';')).map_or(end, |t| t.end);
                    self.copy(path, &text, copied..tok.start, out)?;
                    out.changed = true;
                    self.file(&target, open, depth + 1, out)?;
                    // A comment on the file's last line must not run on into this one.
                    if !out.text.ends_with('\n') {
                        self.write(path, after..after, "\n", out)?;
                    }
                    copied = after;
                    pos = after;
                    first = None;
                }
                Kind::Word if self.order.is_cid_keyed() && word(&text, tok).starts_with('\\') && cid_like(word(&text, tok)) => {
                    let (end, names) = self.cid(path, &text, tok, brackets > 0)?;
                    if let Some(names) = names {
                        self.copy(path, &text, copied..tok.start, out)?;
                        self.write(path, tok.start..end, &names, out)?;
                        out.changed = true;
                        copied = end;
                    }
                    pos = end.max(pos);
                }
                Kind::Word => first = first.or(Some(tok)),
                _ => {}
            }
        }
        self.copy(path, &text, copied..text.len(), out)
    }

    /// The CID or CID range that starts with `tok`: where it ends, and the names to write for it.
    /// `None` leaves it to fea-rs, whose messages then name the CID.
    fn cid(&mut self, path: &str, text: &str, tok: Tok, in_class: bool) -> Result<(usize, Option<String>), Diagnostic> {
        let bytes = text.as_bytes();
        let following = |at: usize| next_token(bytes, at).filter(|t| t.kind == Kind::Word);
        let whole = word(text, tok);
        // Outside brackets there are no ranges: the hyphen of `pos \1 \2 -20;` is a minus sign.
        if !in_class {
            let (first, end) = match whole.split_once('-') {
                Some((a, b)) if !b.starts_with('\\') => (a, tok.start.saturating_add(a.len())),
                _ => (whole, tok.end),
            };
            return Ok((end, cid_number(first).and_then(|cid| self.order.cid_name(cid)).map(written)));
        }
        // `\1`, `\1-\3`, `\1- \3`, `\1 -\3` and `\1 - \3`.
        let (first, last, end) = match whole.split_once('-') {
            Some((a, "")) => match following(tok.end) {
                Some(b) => (a, Some(word(text, b)), b.end),
                None => (a, None, tok.end),
            },
            Some((a, b)) => (a, Some(b), tok.end),
            None => match following(tok.end).map(|t| (t, word(text, t))) {
                Some((dash, "-")) => match following(dash.end) {
                    Some(b) => (whole, Some(word(text, b)), b.end),
                    None => (whole, None, tok.end),
                },
                Some((rest, w)) if w.starts_with('-') => (whole, w.get(1..), rest.end),
                _ => (whole, None, tok.end),
            },
        };
        let Some(first) = cid_number(first) else { return Ok((end, None)) };
        let Some(last) = last else {
            return Ok((end, self.order.cid_name(first).map(written)));
        };
        let Some(last) = cid_number(last).filter(|last| *last > first) else { return Ok((end, None)) };
        let mut names = String::new();
        let mut found = 0usize;
        for name in self.order.cid_names(first..=last) {
            names.push_str(&written(name));
            found += 1;
            if names.len() > self.limits.text_bytes {
                return Err(self.too_large(path, tok.start..end));
            }
        }
        if found == 0 {
            return Ok((end, None));
        }
        let missing = usize::from(last - first).saturating_add(1).saturating_sub(found);
        if missing > 0 && self.warnings.len() < self.limits.diagnostics.max(1) {
            let message = format!("the CID range \\{first}-\\{last} leaves out CIDs the font does not have ({missing})");
            self.warnings.push(Diagnostic::at(path, tok.start..end, Severity::Warning, message));
        }
        Ok((end, Some(names)))
    }
}

/// Whether `word` starts like a CID.
fn cid_like(word: &str) -> bool {
    word.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
}

fn cid_number(word: &str) -> Option<u16> {
    word.strip_prefix('\\').filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()
}

/// A glyph name as code, apart from what is around it.
pub(crate) fn written(name: &str) -> String {
    if name.starts_with('.') { format!(" {name} ") } else { format!(" \\{name} ") }
}

/// The files reached from `root`, with the code put in place.
pub(crate) fn splice(root: &str, files: &Loaded, order: &GlyphOrder, limits: &Limits, missing: &'static str) -> Result<Spliced, Vec<Diagnostic>> {
    let cids = order.is_cid_keyed();
    if !cids && !files.values().any(|text| text.contains("include")) {
        return Ok(Spliced { files: files.clone(), map: SpliceMap::default(), warnings: Vec::new() });
    }
    let root_dir = parent(root);
    let mut splicer = Splicer { files, order, limits, missing, root_dir, written: 0, warnings: Vec::new() };
    let mut result: BTreeMap<String, Arc<str>> = BTreeMap::new();
    let mut map = SpliceMap::default();
    let mut changed = false;
    let mut waiting = vec![root.to_string()];
    let mut seen: BTreeSet<String> = waiting.iter().cloned().collect();
    while let Some(path) = waiting.pop() {
        let mut out = Output::default();
        // Its messages are placed in the files as written already.
        splicer.file(&path, &mut 0, 1, &mut out).map_err(|d| vec![d])?;
        for (raw, _) in include_statements(&out.text, View::Written) {
            if let Some(target) = resolve(root_dir, &path, raw, |p| files.contains_key(p))
                && seen.insert(target.clone())
            {
                waiting.push(target);
            }
        }
        match files.get(&path) {
            Some(text) if !out.changed => {
                result.insert(path, text.clone());
            }
            _ => {
                changed = true;
                let nesting = check_nesting(&path, &out.text, View::Written, limits.nesting_depth.min(crate::MAX_NESTING_DEPTH));
                map.files.insert(path.clone(), out.pieces);
                nesting.map_err(|d| vec![located(&map, d)])?;
                result.insert(path, Arc::from(out.text));
            }
        }
    }
    let files = if changed || result.len() != files.len() { Arc::new(result) } else { files.clone() };
    Ok(Spliced { files, map, warnings: splicer.warnings })
}

fn located(map: &SpliceMap, d: Diagnostic) -> Diagnostic {
    let (file, span) = map.locate(&d.file, d.span.clone());
    Diagnostic { file, span, ..d }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spliced(files: &[(&str, &str)], order: &GlyphOrder) -> Spliced {
        let files: Loaded = Arc::new(files.iter().map(|(p, t)| (p.to_string(), Arc::from(*t))).collect());
        splice("root.fea", &files, order, &Limits::default(), "not found").unwrap_or_else(|d| panic!("{d:?}"))
    }

    fn order() -> GlyphOrder {
        let names = [".notdef", "a", "b", "c"].iter().map(|s| s.to_string()).collect();
        GlyphOrder::new(names).unwrap_or_default().with_cids([("a", 1), ("b", 2), ("c", 4)])
    }

    #[test]
    fn included_code_goes_into_the_block_and_places_lead_back() {
        for block in ["lookup", "feature"] {
            let root = format!("{block} L {{ include(one.fea); }} L;\ninclude(top.fea);");
            included_code_goes_into(block, &root);
        }
    }

    fn included_code_goes_into(block: &str, root: &str) {
        let one = "sub a by b; # last line";
        let out = spliced(&[("root.fea", root), ("one.fea", one), ("top.fea", "@x = [a];")], &GlyphOrder::default());
        let text = out.files.get("root.fea").cloned().unwrap_or_default();
        assert_eq!(&*text, format!("{block} L {{ sub a by b; # last line\n }} L;\ninclude(top.fea);"));
        // The included file is read no more; the one fea-rs includes still is.
        assert_eq!(out.files.keys().collect::<Vec<_>>(), ["root.fea", "top.fea"]);
        let at = |needle: &str| text.find(needle).unwrap_or(0);
        assert_eq!(out.map.locate("root.fea", at("sub")..at("sub") + 3), ("one.fea".to_string(), 0..3));
        let close = root.find(" }").unwrap_or(0);
        assert_eq!(out.map.locate("root.fea", at(" }")..at(" }") + 2), ("root.fea".to_string(), close..close + 2));
    }

    #[test]
    fn cids_and_ranges_are_written_as_names_in_every_spelling() {
        for code in ["[\\1-\\4]", "[\\1 - \\4]", "[\\1- \\4]", "[\\1 -\\4]"] {
            let out = spliced(&[("root.fea", code)], &order());
            let text = out.files.get("root.fea").cloned().unwrap_or_default();
            assert_eq!(text.split_whitespace().collect::<Vec<_>>(), ["[", "\\a", "\\b", "\\c", "]"], "{code}");
            assert_eq!(out.warnings.len(), 1, "{code}");
        }
        let out = spliced(&[("root.fea", "sub \\0 \\2' by \\9; name \"\\0041\";")], &order());
        let text = out.files.get("root.fea").cloned().unwrap_or_default();
        assert_eq!(&*text, "sub  .notdef   \\b ' by \\9; name \"\\0041\";");
    }

    #[test]
    fn broken_code_is_passed_on_without_a_panic() {
        for code in ["include(", "lookup L { include( } L;", "[\\1 -", "[\\1-", "\\99999999", "} } include(x.fea)", "anon x {", "[\\4-\\1]"] {
            let files: Loaded = Arc::new(BTreeMap::from([("root.fea".to_string(), Arc::from(code))]));
            let _ = splice("root.fea", &files, &order(), &Limits::default(), "not found");
        }
    }
}
