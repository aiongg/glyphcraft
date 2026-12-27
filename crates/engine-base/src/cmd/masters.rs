//! Part of `cmd::masters`: what more than one area uses of it.

use glyphcraft_model::Layer;

use super::*;

/// The 25 built-in master icons: a lowercase n at five weights and five widths. The normal width
/// is spelled by the weight alone, the others `Weight_Width`, as source files store them.
pub const MASTER_ICONS: [&str; 25] = [
    "Light_Condensed",
    "Light_SemiCondensed",
    "Light",
    "Light_SemiExtended",
    "Light_Extended",
    "Regular_Condensed",
    "Regular_SemiCondensed",
    "Regular",
    "Regular_SemiExtended",
    "Regular_Extended",
    "Medium_Condensed",
    "Medium_SemiCondensed",
    "Medium",
    "Medium_SemiExtended",
    "Medium_Extended",
    "SemiBold_Condensed",
    "SemiBold_SemiCondensed",
    "SemiBold",
    "SemiBold_SemiExtended",
    "SemiBold_Extended",
    "Bold_Condensed",
    "Bold_SemiCondensed",
    "Bold",
    "Bold_SemiExtended",
    "Bold_Extended",
];

/// Takes the layers at `indices`, in ascending order, out of `layers`.
pub fn remove_layers(layers: &mut Vec<Layer>, indices: &[usize]) {
    for &i in indices.iter().rev() {
        if i < layers.len() {
            layers.remove(i);
        }
    }
}
