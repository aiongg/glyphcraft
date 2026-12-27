//! Part of `cmd::attachment_match`: what more than one area uses of it.

use glyphcraft_model::Hint;
use glyphcraft_model::attach::{Attachment, attachment};
use glyphcraft_model::corner::{CornerTarget, corner_hint};

use super::*;

/// The kinds of attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attached {
    Corner,
    Cap,
    Segment,
    Brush,
}

/// Where a hint sits, the same on every compatible layer.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Corner(CornerTarget),
    Node(usize, usize),
}

impl Attached {
    pub const ALL: [Attached; 4] = [Attached::Corner, Attached::Cap, Attached::Segment, Attached::Brush];

    /// The parameter that lists hints of this kind.
    pub fn key(self) -> &'static str {
        match self {
            Attached::Corner => "corners",
            Attached::Cap => "caps",
            Attached::Segment => "segmentComponents",
            Attached::Brush => "brushes",
        }
    }

    pub fn noun(self) -> &'static str {
        match self {
            Attached::Corner => "corner",
            Attached::Cap => "cap",
            Attached::Segment => "segment component",
            Attached::Brush => "brush",
        }
    }

    /// The place of `hint`; `None` when it is not a readable hint of this kind.
    pub fn place(self, hint: &Hint) -> Option<Place> {
        if self == Attached::Corner {
            return corner_hint(hint).ok().flatten().map(|c| Place::Corner(c.target));
        }
        match (self, attachment(hint).ok().flatten()?) {
            (Attached::Cap, Attachment::Cap(c)) => Some(Place::Node(c.shape, c.node)),
            (Attached::Segment, Attachment::Segment(s)) | (Attached::Brush, Attachment::Brush(s)) => Some(Place::Node(s.shape, s.node)),
            _ => None,
        }
    }
}
