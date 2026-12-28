//! Backgrounds beyond the one a layer holds itself, and what a layer is named and dated by.
//!
//! The first background of a drawing is [`crate::LayerInfo::background`]. Every further one is a layer of the glyph without
//! special attributes that says in its user data that it is there to draw on, so no export writes it and every source format
//! keeps it. It lies behind the drawings of its master, or behind those of all masters; one for all masters is still tied to
//! a master, because every layer of a source file is.
//!
//! Everything here is user data of the layer, under keys of our own.

use glyphcraft_plist::{Str, Value};

use crate::{Glyph, Layer, UserData};

/// The layer is a background.
pub const DRAWING_LAYER: &str = "com.glyphcraft.drawingLayer";
/// Which drawings the background lies behind, when not only those of its master: [`ALL_MASTERS`].
pub const DRAWING_PLACE: &str = "com.glyphcraft.drawingPlace";
pub const ALL_MASTERS: &str = "allMasters";
/// The file, glyph and style the outlines of a background came from.
pub const BACKGROUND_SOURCE: &str = "com.glyphcraft.backgroundSource";
/// The group of a background.
pub const DRAWING_GROUP: &str = "com.glyphcraft.drawingGroup";
/// The name of the background the layer holds itself.
pub const BACKGROUND_NAME: &str = "com.glyphcraft.backgroundName";
/// The name of the alternate shape the layer draws; every layer of the shape says it.
pub const SHAPE_NAME: &str = "com.glyphcraft.shapeName";
/// When a version was kept, written as the last change of a glyph is.
pub const KEPT: &str = "com.glyphcraft.kept";

/// Whether the user data of a layer has [`DRAWING_LAYER`] as [`Layer::is_marked_background`] describes it.
pub fn is_marked(data: &UserData) -> bool {
    let value = data.get(DRAWING_LAYER);
    value.is_some_and(|v| v.as_bool() == Some(true) || v.as_num().is_some_and(|n| n.as_f64() == 1.0))
}

impl Glyph {
    /// The layer whose picture is meant when one works on `layer`: itself, else the first shown background behind it
    /// that has one.
    pub fn picture_layer<'g>(&'g self, layer: &'g Layer) -> Option<&'g Layer> {
        let behind = |other: &&Layer| other.info.image.is_some() && other.info.visible && other.lies_behind(&layer.master);
        layer.info.image.as_ref().map(|_| layer).or_else(|| self.layers.iter().find(behind))
    }
}

impl Layer {
    /// Whether the layer is a background and not a drawing of the glyph or a version.
    pub fn is_background_layer(&self) -> bool {
        self.is_backup_layer() && self.is_marked_background()
    }

    /// Whether the user data says that the layer is a background: true, or 1, which is how a `.glyphs` file writes it. Any
    /// other value says nothing. On a layer with special attributes the mark has no effect.
    pub fn is_marked_background(&self) -> bool {
        is_marked(&self.info.user_data)
    }

    /// Whether the layer is a background of all masters.
    pub fn is_for_all_masters(&self) -> bool {
        self.is_background_layer() && self.own_text(DRAWING_PLACE) == Some(ALL_MASTERS)
    }

    /// Whether the layer is a kept version of a drawing.
    pub fn is_version(&self) -> bool {
        self.is_backup_layer() && !self.is_background_layer()
    }

    /// Whether the background lies behind the drawings of `master`.
    pub fn lies_behind(&self, master: &str) -> bool {
        self.is_background_layer() && (self.master == master || self.is_for_all_masters())
    }

    /// The text the layer's user data has under a key of this module; `None` for an empty one.
    pub fn own_text(&self, key: &str) -> Option<&str> {
        self.info.user_data.get(key)?.as_str().filter(|text| !text.trim().is_empty())
    }

    pub fn set_own_text(&mut self, key: &str, text: Option<&str>) {
        match text {
            Some(text) => self.info.user_data.0.insert(key, Value::String(Str::from(text))),
            None => self.forget(&[key]),
        }
    }

    /// Makes the layer a background: of all masters, or of its own.
    pub fn make_background(&mut self, for_all: bool) {
        self.info.user_data.0.insert(DRAWING_LAYER, Value::Bool(true));
        self.set_own_text(DRAWING_PLACE, for_all.then_some(ALL_MASTERS));
    }

    /// Takes away what says that the layer is a background, a version or part of a named shape. For a copy that becomes
    /// something else.
    pub fn forget_role(&mut self) {
        self.forget(&[DRAWING_LAYER, DRAWING_PLACE, DRAWING_GROUP, SHAPE_NAME, KEPT]);
    }

    fn forget(&mut self, keys: &[&str]) {
        // Asked first: most layers have no data of their own, and writing would give them some.
        if keys.iter().any(|key| self.info.user_data.get(key).is_some()) {
            self.info.user_data.0.entries.retain(|(key, _)| !keys.contains(&key.as_str()));
        }
    }
}

impl Glyph {
    /// Removes the layers of the masters that `gone` names. A background of all masters goes on under the master `heir`.
    pub fn remove_masters(&mut self, gone: impl Fn(&str) -> bool, heir: Option<&str>) {
        if let Some(heir) = heir {
            for layer in self.layers.iter_mut().filter(|layer| gone(&layer.master) && layer.is_for_all_masters()) {
                layer.master = heir.to_owned();
            }
        }
        self.layers.retain(|layer| !gone(&layer.master));
    }
}
