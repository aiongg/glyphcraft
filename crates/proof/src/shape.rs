//! Text for the proofs shaped through `glyphcraft-shaping` (harfrust): the font's `GSUB` and
//! `GPOS` features, mark positioning, and bidirectional and script runs, in place of the plain
//! `cmap` lookup with pair kerning.
//!
//! A line is split into runs of one direction (UAX #9, in visual order), each run into runs of
//! one script; each script run is shaped with the proof's features and language. The glyphs come
//! out in visual order with advances and offsets in font units, stretched by the face's scale.
//!
//! A font or text the shaper refuses (see [`glyphcraft_shaping::ShapeError`]) gives `None`, and
//! the caller sets the line by `cmap` and pair kerning as before.

use std::sync::Arc;

use glyphcraft_shaping::{Direction, FeatureSetting, ShapeRequest, ShapingFont, Tag, bidi, script, shape};

use crate::ProofOptions;
use crate::font::Face;

/// Most characters shaped in one line; longer lines are set by `cmap`.
const MAX_LINE_CHARS: usize = 100_000;

/// One shaped glyph: its id, its advance and its offset from the pen, in font units with y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    pub gid: u32,
    pub advance: f64,
    pub dx: f64,
    pub dy: f64,
}

/// The proof's font at its location with the features and language to shape with.
pub(crate) struct Shaper {
    font: Option<ShapingFont>,
    features: Vec<FeatureSetting>,
    language: Option<String>,
    scale: [f64; 2],
}

impl Shaper {
    /// A shaper for `face`; `palt` turns the `palt` feature on (the text sheet's `palt_in_kern`). A font the shaper cannot read leaves it without one: every line then
    /// comes back `None`.
    pub(crate) fn new(face: &Face<'_>, options: &ProofOptions, palt: bool) -> Self {
        Self::at(face, &options.location, options, palt)
    }

    /// [`Shaper::new`] at `location` (axis tag, user value) in place of the proof's: a font of a
    /// text run is shaped at its default location.
    pub(crate) fn at(face: &Face<'_>, location: &[([u8; 4], f64)], options: &ProofOptions, palt: bool) -> Self {
        let bytes: Arc<[u8]> = Arc::from(face.font.data().as_bytes());
        let font = ShapingFont::new(bytes, &[]).ok().map(|f| {
            if location.is_empty() {
                f
            } else {
                let location: Vec<(Tag, f32)> = location.iter().map(|(tag, v)| (Tag::new(tag), *v as f32)).collect();
                f.at_location(&location)
            }
        });
        let mut features: Vec<FeatureSetting> =
            options.shape_features.iter().map(|(tag, value)| FeatureSetting { tag: Tag::new(tag), value: *value, range: None }).collect();
        // `palt` adds the left glyph's proportional advance change.
        if palt && !options.shape_features.iter().any(|(tag, _)| tag == b"palt") {
            features.push(FeatureSetting::global(Tag::new(b"palt"), true));
        }
        Shaper { font, features, language: options.language.clone(), scale: face.scale }
    }

    /// The glyphs of `text` in visual order; `None` when the line cannot be shaped.
    pub(crate) fn line(&self, text: &str) -> Option<Vec<Placed>> {
        self.line_with(text, &[], None)
    }

    /// [`Shaper::line`] with `extra` features after the proof's (a later setting of a tag wins)
    /// and `language` in place of the proof's when given.
    pub(crate) fn line_with(&self, text: &str, extra: &[([u8; 4], u32)], language: Option<&str>) -> Option<Vec<Placed>> {
        let font = self.font.as_ref()?;
        let mut features = self.features.clone();
        features.extend(extra.iter().map(|(tag, value)| FeatureSetting { tag: Tag::new(tag), value: *value, range: None }));
        let language = language.or(self.language.as_deref());
        if text.chars().take(MAX_LINE_CHARS + 1).count() > MAX_LINE_CHARS {
            return None;
        }
        let mut out = Vec::new();
        for run in bidi::paragraph_runs(text, None) {
            let part = text.get(run.range.clone())?;
            let mut scripts = script::itemize(part);
            if run.direction == Direction::RightToLeft {
                scripts.reverse();
            }
            for s in scripts {
                let slice = part.get(s.range.clone())?;
                let request =
                    ShapeRequest { direction: run.direction, script: Some(s.script), language, features: &features, ..ShapeRequest::new(slice) };
                for g in shape(font, &request).ok()? {
                    out.push(Placed {
                        gid: u32::from(g.glyph),
                        advance: f64::from(g.x_advance) * self.scale[0],
                        dx: f64::from(g.x_offset) * self.scale[0],
                        dy: f64::from(g.y_offset) * self.scale[1],
                    });
                }
            }
        }
        Some(out)
    }
}
