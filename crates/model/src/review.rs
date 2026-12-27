//! The marks To Review and Reviewed of a glyph. They are kept in the glyph's user data, which every
//! source format saves and no compiled font has.

use glyphcraft_plist::Value;

use crate::GlyphInfo;

/// The key of the mark in a glyph's user data.
pub const KEY: &str = "com.glyphcraft.review";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Review {
    ToReview,
    Reviewed,
}

impl Review {
    pub fn as_str(self) -> &'static str {
        match self {
            Review::ToReview => "toReview",
            Review::Reviewed => "reviewed",
        }
    }

    pub fn parse(text: &str) -> Option<Review> {
        [Review::ToReview, Review::Reviewed].into_iter().find(|r| r.as_str() == text)
    }
}

impl GlyphInfo {
    pub fn review(&self) -> Option<Review> {
        self.user_data.get(KEY).and_then(Value::as_str).and_then(Review::parse)
    }

    pub fn set_review(&mut self, review: Option<Review>) {
        match review {
            Some(review) => {
                self.user_data.0.insert(KEY, Value::String(review.as_str().into()));
            }
            None => {
                self.user_data.0.retain(|key, _| key != KEY);
            }
        }
    }
}
