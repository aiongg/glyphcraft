//! What an axis of the font is called in the window.

use craft::ui::runtime::env::Env;
use egui::Ui;

craft::ui::words! {
    /// The names of the registered axes.
    pub struct AxisNames {
        weight: "glyphcraftAxisNames.weight" = "Weight";
        width: "glyphcraftAxisNames.width" = "Width";
        slant: "glyphcraftAxisNames.slant" = "Slant";
        italic: "glyphcraftAxisNames.italic" = "Italic";
        optical: "glyphcraftAxisNames.optical" = "Optical size";
    }
}

/// The name of the axis `tag`: a registered one has the window's own, whatever the font calls it; any other has the
/// `name` the font gives it, or its tag where it has none.
pub fn called(ui: &Ui, tag: &str, name: &str) -> String {
    let words = Env::of(ui).words::<AxisNames>();
    let known = match tag {
        "wght" => &words.weight,
        "wdth" => &words.width,
        "slnt" => &words.slant,
        "ital" => &words.italic,
        "opsz" => &words.optical,
        _ => return if name.trim().is_empty() { tag.to_string() } else { name.to_string() },
    };
    known.as_str().to_string()
}
