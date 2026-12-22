//! Field-by-field reading of a table's bytes, for the tables shown without a typed reader. Offsets
//! count from the start of the table. Every read is checked: past the end of the table it leaves an
//! `error` node and returns `None`.

use std::fmt::Display;

use super::{Kids, MAX_LIST_ITEMS, MAX_SHOW_WORK, ShowNode, Tree, hex16, hex32, join};

/// The type of a field, as the specification writes it.
#[derive(Clone, Copy)]
pub(super) enum Ty {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    Fixed,
    F2Dot14,
    FWord,
    UfWord,
    Tag,
    Offset16,
    Offset24,
    Offset32,
    Gid,
    NameId,
    Hex16,
    Hex32,
    Version,
}

impl Ty {
    pub(super) fn size(self) -> usize {
        match self {
            Ty::U8 | Ty::I8 => 1,
            Ty::U16 | Ty::I16 | Ty::F2Dot14 | Ty::FWord | Ty::UfWord | Ty::Offset16 | Ty::Gid | Ty::NameId | Ty::Hex16 => 2,
            Ty::Offset24 => 3,
            Ty::U32 | Ty::I32 | Ty::Fixed | Ty::Tag | Ty::Offset32 | Ty::Hex32 | Ty::Version => 4,
        }
    }

    pub(super) fn kind(self) -> &'static str {
        match self {
            Ty::U8 => "uint8",
            Ty::I8 => "int8",
            Ty::U16 | Ty::NameId | Ty::Hex16 => "uint16",
            Ty::I16 => "int16",
            Ty::U32 | Ty::Hex32 => "uint32",
            Ty::I32 => "int32",
            Ty::Fixed => "Fixed",
            Ty::F2Dot14 => "F2DOT14",
            Ty::FWord => "FWORD",
            Ty::UfWord => "UFWORD",
            Ty::Tag => "Tag",
            Ty::Offset16 => "Offset16",
            Ty::Offset24 => "Offset24",
            Ty::Offset32 => "Offset32",
            Ty::Gid => "GlyphID",
            Ty::Version => "Version16Dot16",
        }
    }
}

/// The big-endian value of type `ty` at `at`, signed types sign-extended.
pub(super) fn peek(d: &[u8], at: usize, ty: Ty) -> Option<i64> {
    let bytes = d.get(at..at.checked_add(ty.size())?)?;
    let v = bytes.iter().fold(0u32, |acc, b| (acc << 8) | u32::from(*b));
    Some(match ty {
        Ty::I8 => i64::from(v as u8 as i8),
        Ty::I16 | Ty::FWord | Ty::F2Dot14 => i64::from(v as u16 as i16),
        Ty::I32 | Ty::Fixed => i64::from(v as i32),
        _ => i64::from(v),
    })
}

/// An unsigned field as a count or offset; 0 when it lies outside the table (the field's own read
/// reports that).
pub(super) fn count(d: &[u8], at: usize, ty: Ty) -> usize {
    peek(d, at, ty).and_then(|v| usize::try_from(v).ok()).unwrap_or(0)
}

/// `at + index * stride`, saturating, so a hostile offset lands outside the table.
pub(super) fn nth(at: usize, index: usize, stride: usize) -> usize {
    at.saturating_add(index.saturating_mul(stride))
}

impl Tree<'_> {
    /// Charges `n` steps of work that make no node; false (and truncated) past the limit.
    pub(super) fn charge(&mut self, n: usize) -> bool {
        self.work = self.work.saturating_add(n);
        if self.work >= MAX_SHOW_WORK {
            self.truncated = true;
            return false;
        }
        true
    }

    pub(super) fn show_value(&self, ty: Ty, v: i64) -> String {
        match ty {
            Ty::Fixed => (v as f64 / 65_536.0).to_string(),
            Ty::F2Dot14 => (v as f64 / 16_384.0).to_string(),
            Ty::Tag => String::from_utf8_lossy(&(v as u32).to_be_bytes()).into_owned(),
            Ty::Gid => self.glyph(v as u32),
            Ty::Hex16 => hex16(v as u16),
            Ty::Hex32 => hex32(v as u32),
            Ty::Version => format!("{}.{}", v >> 16, (v >> 12) & 0xF),
            _ => v.to_string(),
        }
    }

    /// A leaf that says where in the table it starts.
    pub(super) fn leaf_at(&mut self, name: impl Into<String>, kind: &'static str, at: usize, value: impl Display) -> Option<ShowNode> {
        let at = at.min(self.table_len);
        let mut node = self.leaf(name, kind, value)?;
        if !self.counting {
            node.offset = Some(at);
        }
        Some(node)
    }

    pub(super) fn error_at(&mut self, k: &mut Kids, name: impl Into<String>, at: usize, message: impl Display) {
        k.extend(self.leaf_at(name, "error", at, message));
    }

    pub(super) fn cut(&mut self, k: &mut Kids, name: impl Into<String>, at: usize) {
        self.error_at(k, name, at, "the table ends before the end of this field");
    }

    /// Shows one field and returns its value.
    pub(super) fn field(&mut self, k: &mut Kids, d: &[u8], at: usize, name: &str, ty: Ty) -> Option<i64> {
        let Some(v) = peek(d, at, ty) else {
            self.cut(k, name, at);
            return None;
        };
        let text = self.show_value(ty, v);
        k.extend(self.leaf_at(name, ty.kind(), at, text));
        Some(v)
    }

    /// Shows consecutive fields from `at` and returns the offset after them.
    pub(super) fn record(&mut self, k: &mut Kids, d: &[u8], at: usize, fields: &[(&str, Ty)]) -> Option<usize> {
        let mut at = at;
        for (name, ty) in fields {
            self.field(k, d, at, name, *ty)?;
            at = at.saturating_add(ty.size());
        }
        Some(at)
    }

    /// `count` values of one type as one list leaf; false when they do not fit in the table.
    pub(super) fn list(&mut self, k: &mut Kids, d: &[u8], at: usize, name: &str, ty: Ty, count: usize) -> bool {
        let end = nth(at, count, ty.size());
        if d.get(at..end).is_none() {
            self.cut(k, name, at);
            return false;
        }
        let shown = count.min(MAX_LIST_ITEMS + 1);
        self.charge(shown / 16);
        let text = join((0..shown).filter_map(|i| peek(d, nth(at, i, ty.size()), ty)).map(|v| self.show_value(ty, v)));
        k.extend(self.leaf_at(name, "array", at, text));
        true
    }

    /// A subtable at `at`; an `error` node when `at` is outside the table.
    pub(super) fn sub(
        &mut self,
        k: &mut Kids,
        name: impl Into<String>,
        kind: &'static str,
        at: usize,
        build: impl FnOnce(&mut Self, &mut Kids, usize),
    ) {
        if at >= self.table_len {
            self.error_at(k, name, at, format!("offset {at} is outside the table"));
            return;
        }
        k.extend(self.group(name, kind, Some(at), |t, k| build(t, k, at)));
    }

    /// Shows the offset field `field` at `at` and, when it is not zero, the subtable `name` it
    /// points to from `base`. Returns the offset after the field.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn follow(
        &mut self,
        k: &mut Kids,
        d: &[u8],
        at: usize,
        field: &str,
        ty: Ty,
        base: usize,
        name: impl Into<String>,
        kind: &'static str,
        build: impl FnOnce(&mut Self, &mut Kids, usize),
    ) -> Option<usize> {
        let v = self.field(k, d, at, field, ty)?;
        if v != 0 {
            let target = base.saturating_add(usize::try_from(v).unwrap_or(usize::MAX));
            self.sub(k, name, kind, target, build);
        }
        Some(at.saturating_add(ty.size()))
    }

    /// An array of `count` entries. `each` returns false to stop, having reported why.
    pub(super) fn array(&mut self, k: &mut Kids, name: &str, at: usize, count: usize, mut each: impl FnMut(&mut Self, &mut Kids, usize) -> bool) {
        let offset = Some(at.min(self.table_len));
        k.extend(self.group(name, "array", offset, |t, k| {
            for i in 0..count {
                if t.truncated || !t.charge(1) || !each(t, k, i) {
                    break;
                }
            }
        }));
    }

    /// An array of fixed-size records from `at`, each a group of `fields`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn records(&mut self, k: &mut Kids, d: &[u8], at: usize, name: &str, kind: &'static str, count: usize, fields: &[(&str, Ty)]) {
        let stride: usize = fields.iter().map(|(_, ty)| ty.size()).sum();
        self.array(k, name, at, count, |t, k, i| {
            let start = nth(at, i, stride);
            if d.get(start..start.saturating_add(stride)).is_none() {
                t.cut(k, i.to_string(), start);
                return false;
            }
            k.extend(t.group(i.to_string(), kind, Some(start), |t, k| {
                t.record(k, d, start, fields);
            }));
            true
        });
    }
}
