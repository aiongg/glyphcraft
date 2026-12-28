//! The faces the window is written in (`build.rs`).

use egui::{FontData, FontTweak};

/// Regular and semibold.
static FACES: Option<[&[u8]; 2]> = include!(concat!(env!("OUT_DIR"), "/faces.rs"));

/// The small letters of Source Sans 3 are lower than those of the faces the sizes of the window and of craft are made for.
const SCALE: f32 = 1.08;

/// `None` in a build without them: craft's own face then.
pub fn faces() -> Option<[FontData; 2]> {
    let tweak = || FontTweak { scale: SCALE, ..FontTweak::default() };
    Some(FACES?.map(|bytes| FontData::from_static(bytes).tweak(tweak())))
}
