//! Feature code colouring as a query (Font Info › Features code editor, H3.q.8).
//!
//! Command: `font.features.highlight`. Row: `spec/inventory/06-font-info.toml`.
//!
//! The coloured stretches come from `glyphcraft_features::edit::highlight`, which caps the text it
//! reads and the stretches it returns; code over the entry size is refused here instead of being
//! coloured in part. Offsets are given in UTF-8 bytes and in UTF-16 code units (the unit text
//! editors of other frameworks count in). The diagnostics are those of the last compile that fall
//! in the stored entry; code that differs from the stored text has none, because their ranges
//! describe the stored text.

use glyphcraft_features::edit::{self, HighlightKind};
use glyphcraft_features::{EntryRef, MAX_ENTRY_BYTES};
use serde_json::{Value, json};

use super::features::group;
use super::features_compile::{diagnostics_json, entry_param};
use super::*;
use crate::feature_state::SessionFeaturesExt as _;
use crate::params::Params;
use crate::{Result, Session};

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.features.highlight",
        "Colour Feature Code",
        [],
        None,
        "{kind?: \"prefix\"|\"class\"|\"feature\", name?: string, index?: number, code?: string (the editor's unsaved text; at most 4 MB)} the stretches of feature code to colour, from the entry `kind` and `name` (its stored code, or `code` when given) or from `code` alone; the diagnostics of the last compile that fall in the entry, placed by line and column. Text not covered by a span is plain → {spans: [{kind: \"keyword\"|\"tag\"|\"glyphName\"|\"className\"|\"lookupName\"|\"number\"|\"string\"|\"comment\"|\"token\"|\"punctuation\", start, end (UTF-8 byte offsets), startUtf16, endUtf16}], count, truncated: bool (the coloured text ended at a cap), diagnostics: [{id, severity, message, range, line, column}], current: bool (the last compile still describes the font), stale: bool (`code` differs from the stored text, so no diagnostics are given)}. Refused: neither `kind` nor `code`, code over 4 MB",
        has_doc,
        highlight
    )]
}

fn kind_label(kind: HighlightKind) -> &'static str {
    match kind {
        HighlightKind::Keyword => "keyword",
        HighlightKind::Tag => "tag",
        HighlightKind::GlyphName => "glyphName",
        HighlightKind::ClassName => "className",
        HighlightKind::LookupName => "lookupName",
        HighlightKind::Number => "number",
        HighlightKind::String => "string",
        HighlightKind::Comment => "comment",
        HighlightKind::Token => "token",
        HighlightKind::Punctuation => "punctuation",
    }
}

/// UTF-16 offsets of byte offsets asked for in increasing order, in one pass over the text.
struct Utf16<'a> {
    chars: std::str::CharIndices<'a>,
    byte: usize,
    units: usize,
    pending: Option<(usize, char)>,
}

impl<'a> Utf16<'a> {
    fn new(text: &'a str) -> Self {
        Utf16 { chars: text.char_indices(), byte: 0, units: 0, pending: None }
    }

    /// The UTF-16 offset of byte `at`; `at` must not be before the previous call's.
    fn at(&mut self, at: usize) -> usize {
        while self.byte < at {
            let next = self.pending.take().or_else(|| self.chars.next());
            let Some((i, c)) = next else { break };
            if i + c.len_utf8() > at {
                self.pending = Some((i, c));
                break;
            }
            self.byte = i + c.len_utf8();
            self.units += c.len_utf16();
        }
        self.units
    }
}

fn highlight(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.highlight", raw)?;
    let font = s.font()?;
    let entry: Option<EntryRef> = entry_param(&p, &font.features, false)?;
    let draft = p.opt_str("code")?;
    if let Some(c) = draft
        && c.len() > MAX_ENTRY_BYTES
    {
        return Err(p.bad(format!("`code` has {} bytes, more than the {MAX_ENTRY_BYTES} one entry may hold", c.len())));
    }
    let stored = entry.and_then(|r| group(&font.features, r.kind).get(r.index)).map(|e| e.code.as_str());
    let code = match (draft, stored) {
        (Some(c), _) => c,
        (None, Some(c)) => c,
        (None, None) => return Err(p.bad("give `kind` and `name`, or `code`")),
    };
    let found = edit::highlight(code);
    let mut utf16 = Utf16::new(code);
    let mut spans = Vec::with_capacity(found.len());
    for h in &found {
        let (start, end) = (h.range.start, h.range.end);
        let start16 = utf16.at(start);
        let end16 = utf16.at(end);
        spans.push(json!({
            "kind": kind_label(h.kind),
            "start": start,
            "end": end,
            "startUtf16": start16,
            "endUtf16": end16,
        }));
    }
    let truncated = found.len() >= edit::MAX_HIGHLIGHTS;
    let stale = entry.is_some() && draft.is_some_and(|d| Some(d) != stored);
    let state = if entry.is_some() { s.feature_state() } else { None };
    let (diagnostics, current) = match (entry, state) {
        (Some(entry), Some(state)) => {
            let current = state.is_current(s, s.doc()?);
            let list = if stale || !current {
                Vec::new()
            } else {
                diagnostics_json(&s.font()?.features, &state, Some(entry), &Default::default())
                    .into_iter()
                    .map(|mut d| {
                        if let Some(o) = d.as_object_mut() {
                            o.remove("entry");
                            o.remove("fixes");
                        }
                        d
                    })
                    .collect()
            };
            (list, current)
        }
        _ => (Vec::new(), false),
    };
    Ok(json!({
        "spans": spans,
        "count": spans.len(),
        "truncated": truncated,
        "diagnostics": diagnostics,
        "current": current,
        "stale": stale,
    }))
}
