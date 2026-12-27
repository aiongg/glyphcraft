//! Part of `cmd::features`: what more than one area uses of it.

use glyphcraft_features::{EntryKind, EntryRef};
use glyphcraft_model::{Features, Snippet};

use super::*;
use crate::prelude::*;
use crate::{EngineError, Result};

// ── Entries ─────────────────────────────────────────────────────────────────────────────────────

pub fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Prefix => "prefix",
        EntryKind::Class => "class",
        EntryKind::Feature => "feature",
    }
}

pub fn group(f: &Features, kind: EntryKind) -> &Vec<Snippet> {
    match kind {
        EntryKind::Prefix => &f.prefixes,
        EntryKind::Class => &f.classes,
        EntryKind::Feature => &f.features,
    }
}

pub fn group_mut(f: &mut Features, kind: EntryKind) -> &mut Vec<Snippet> {
    match kind {
        EntryKind::Prefix => &mut f.prefixes,
        EntryKind::Class => &mut f.classes,
        EntryKind::Feature => &mut f.features,
    }
}

pub fn entry_count(f: &Features) -> usize {
    f.prefixes.len() + f.classes.len() + f.features.len()
}

pub fn snippet_mut<'a>(f: &'a mut Features, entry: EntryRef, command: &str) -> Result<&'a mut Snippet> {
    group_mut(f, entry.kind)
        .get_mut(entry.index)
        .ok_or_else(|| EngineError::BadParams { command: command.into(), message: "the entry is gone".into() })
}
