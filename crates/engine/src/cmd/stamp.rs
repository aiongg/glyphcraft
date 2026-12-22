//! `head.modified` of a compiled font a command rewrites (row `cli.global.timestamp`): the
//! `timestamp` parameter `"keep"`, `"now"` or seconds since 1970. Without it the time is
//! `SOURCE_DATE_EPOCH`, else the clock, and only a font whose data changed gets it, so running a
//! command on its own result gives the same bytes. `head.created` is never touched.

use glyphcraft_tables::SfntFont;
use serde_json::Value;

use crate::Result;
use crate::params::Params;

/// What a command does to `head.modified`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stamp {
    Keep,
    /// A time the caller asked for, in seconds since 1970, set whether or not anything changed.
    At(i64),
    /// The default time, set only on a font whose data changed.
    IfChanged(i64),
}

impl Stamp {
    pub(super) fn from_params(p: &Params<'_>) -> Result<Self> {
        match p.get("timestamp") {
            // The browser has no clock to read here.
            None | Some(Value::Null) if cfg!(target_arch = "wasm32") => Ok(Self::Keep),
            None | Some(Value::Null) => Ok(Self::IfChanged(super::shared::default_timestamp())),
            Some(Value::String(s)) if s == "keep" => Ok(Self::Keep),
            Some(Value::String(s)) if s == "now" => Ok(Self::At(super::shared::clock())),
            // Years 1904 to 9999, which is what the head table's date can sensibly hold.
            Some(Value::Number(_)) => Ok(p.opt_int("timestamp", -2_082_844_800, 253_402_300_799)?.map_or(Self::Keep, Self::At)),
            Some(_) => Err(p.bad("`timestamp` must be keep, now or whole seconds since 1970")),
        }
    }

    /// Refuses a time given for `what`, which holds no `head` table to put it in. "keep" is what
    /// happens there anyway.
    pub(super) fn refuse(p: &Params<'_>, what: &str) -> Result<()> {
        match Self::from_params(p)? {
            Self::At(_) => Err(p.bad(format!("`timestamp` sets the time in a compiled font, not in {what}"))),
            Self::Keep | Self::IfChanged(_) => Ok(()),
        }
    }

    /// The time for a font that is new, not an edit of one input: `None` for "keep".
    pub(super) fn time(self) -> Option<i64> {
        match self {
            Self::Keep => None,
            Self::At(t) | Self::IfChanged(t) => Some(t),
        }
    }

    /// Sets `head.modified` of `after`, an edit of `before`. A font without `head` is left alone.
    pub(super) fn apply(self, before: &SfntFont, after: &mut SfntFont) {
        let time = match self {
            Self::Keep => return,
            Self::At(t) => t,
            Self::IfChanged(_) if same_data(before, after) => return,
            Self::IfChanged(t) => t,
        };
        super::instance::set_modified(after, time);
    }
}

/// Whether two fonts hold the same data, `head.checkSumAdjustment` (which writing computes) aside.
fn same_data(a: &SfntFont, b: &SfntFont) -> bool {
    a.flavour == b.flavour
        && a.tables.len() == b.tables.len()
        && a.tables
            .iter()
            .zip(&b.tables)
            .all(|((tag, x), (other, y))| tag == other && (x == y || (*tag == *b"head" && x.get(..8) == y.get(..8) && x.get(12..) == y.get(12..))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_tables::Flavour;
    use serde_json::json;

    fn font(glyf: u8) -> SfntFont {
        let tables = [(*b"head", vec![0u8; 54]), (*b"glyf", vec![glyf])].into_iter().collect();
        SfntFont { flavour: Flavour::TrueType, tables, order: Vec::new() }
    }

    fn modified(font: &SfntFont) -> Vec<u8> {
        font.get(*b"head").and_then(|h| h.get(28..36)).map(<[u8]>::to_vec).unwrap_or_default()
    }

    #[test]
    fn the_default_stamps_only_a_changed_font() {
        let before = font(1);
        let mut same = before.clone();
        if let Some(sum) = same.tables.get_mut(b"head").and_then(|h| h.get_mut(8..12)) {
            sum.fill(7);
        }
        Stamp::IfChanged(0).apply(&before, &mut same);
        assert_eq!(modified(&same), [0; 8], "a new checksum alone is no change");

        let epoch_1970 = 2_082_844_800_i64.to_be_bytes();
        let mut changed = font(2);
        Stamp::IfChanged(0).apply(&before, &mut changed);
        assert_eq!(modified(&changed), epoch_1970);
        let mut kept = font(2);
        Stamp::Keep.apply(&before, &mut kept);
        assert_eq!(modified(&kept), [0; 8]);
        let mut asked = before.clone();
        Stamp::At(0).apply(&before, &mut asked);
        assert_eq!(modified(&asked), epoch_1970, "an explicit time is set without a change");
    }

    #[test]
    fn the_parameter_reads_keep_and_times() {
        let read = |v: serde_json::Value| Params::new("t", &v).and_then(|p| Stamp::from_params(&p)).ok();
        assert_eq!(read(json!({"timestamp": "keep"})), Some(Stamp::Keep));
        assert_eq!(read(json!({"timestamp": 5})), Some(Stamp::At(5)));
        assert_eq!(read(json!({"timestamp": "yesterday"})), None);
        assert_eq!(read(json!({"timestamp": 1.5})), None);
    }
}
