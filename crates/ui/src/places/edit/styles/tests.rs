//! The Styles panel, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use serde_json::json;

use crate::places::testing::{go, started, two_axes};
use crate::testing::TestApp;

mod axes;
mod heights;
mod list;

/// Edit at n with the Styles panel open at `page`, over the font with two widths.
fn panel(page: &str) -> TestApp {
    let mut t = started();
    t.app.session = two_axes();
    t.frames(3);
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": 0, "styles": page}));
    t.frames(3);
    t
}
