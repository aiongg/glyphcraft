//! The As Exported section of the Exports tab (M7.32): what the export of the first selected entry writes, read only:
//! its file name, the `name` records, classes and style flags, the style-linked family with the exports linked in it,
//! and a variable font's named instances and axis values. What other active exports take too, and the tokens of the font
//! or a master that name nothing, show in the warning tone.

use craft::theme::variant::Tone;
use craft::ui::contract::{Props as _, Show as _, ShowContainer as _};
use craft::ui::display::{Shade, Text};
use craft::ui::form::Field;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::sections::Section;
use egui::Ui;

use crate::app::models::exported_names::{ExportedModel, ExportedName};
use crate::app::models::font_exports::sentence;
use crate::app::tongue::Tongue;

craft::ui::words! {
    /// The words of the As Exported section.
    pub struct ExportedWords {
        title: "glyphcraftExported.title" = "As Exported";
        file: "glyphcraftExported.file" = "File Name";
        classes: "glyphcraftExported.classes" = "Weight, Width Class";
        selection: "glyphcraftExported.selection" = "Style Flags";
        group: "glyphcraftExported.group" = "Style-linked Family";
        linked: "glyphcraftExported.linked" = "Linked Exports";
        named: "glyphcraftExported.named" = "Named Instances";
        stat: "glyphcraftExported.stat" = "Axis Values";
        failed: template "glyphcraftExported.failed" = "This entry cannot be exported: {why}";
        same_file: template "glyphcraftExported.sameFile" = "Same file name as {entry}: {name}";
        same_postscript: template "glyphcraftExported.samePostscript" = "Same PostScript name as {entry}: {name}";
        same_slot: template "glyphcraftExported.sameSlot" = "Same style-linked style as {entry}: {name}";
        /// The mark of an entry of the list.
        conflict: "glyphcraftExported.conflict" = "Another active export has the same file name, PostScript name or style-linked style";
        copyright: "glyphcraftExported.copyright" = "Copyright";
        family: "glyphcraftExported.family" = "Family";
        subfamily: "glyphcraftExported.subfamily" = "Subfamily";
        unique: "glyphcraftExported.unique" = "Unique ID";
        full: "glyphcraftExported.full" = "Full Name";
        version: "glyphcraftExported.version" = "Version";
        postscript: "glyphcraftExported.postscript" = "PostScript Name";
        trademark: "glyphcraftExported.trademark" = "Trademark";
        manufacturer: "glyphcraftExported.manufacturer" = "Manufacturer";
        designer: "glyphcraftExported.designer" = "Designer";
        description: "glyphcraftExported.description" = "Description";
        vendor_url: "glyphcraftExported.vendorUrl" = "Manufacturer URL";
        designer_url: "glyphcraftExported.designerUrl" = "Designer URL";
        license: "glyphcraftExported.license" = "License";
        license_url: "glyphcraftExported.licenseUrl" = "License URL";
        typo_family: "glyphcraftExported.typoFamily" = "Typographic Family";
        typo_subfamily: "glyphcraftExported.typoSubfamily" = "Typographic Subfamily";
        compatible_full: "glyphcraftExported.compatibleFull" = "Compatible Full Name";
        sample: "glyphcraftExported.sample" = "Sample Text";
        cid: "glyphcraftExported.cid" = "CID findfont Name";
        wws_family: "glyphcraftExported.wwsFamily" = "WWS Family";
        wws_subfamily: "glyphcraftExported.wwsSubfamily" = "WWS Subfamily";
        light_palette: "glyphcraftExported.lightPalette" = "Light Background Palette";
        dark_palette: "glyphcraftExported.darkPalette" = "Dark Background Palette";
        prefix: "glyphcraftExported.prefix" = "Variations PostScript Prefix";
        name: "glyphcraftExported.name" = "Name";
    }
}

impl ExportedWords {
    fn name_label(&self, id: u64) -> &Label {
        match id {
            0 => &self.copyright,
            1 => &self.family,
            2 => &self.subfamily,
            3 => &self.unique,
            4 => &self.full,
            5 => &self.version,
            6 => &self.postscript,
            7 => &self.trademark,
            8 => &self.manufacturer,
            9 => &self.designer,
            10 => &self.description,
            11 => &self.vendor_url,
            12 => &self.designer_url,
            13 => &self.license,
            14 => &self.license_url,
            16 => &self.typo_family,
            17 => &self.typo_subfamily,
            18 => &self.compatible_full,
            19 => &self.sample,
            20 => &self.cid,
            21 => &self.wws_family,
            22 => &self.wws_subfamily,
            23 => &self.light_palette,
            24 => &self.dark_palette,
            25 => &self.prefix,
            _ => &self.name,
        }
    }

    /// `4 Full Name`, with the language of a record that is not the English Windows one: `4 Full Name DEU`.
    fn record(&self, r: &ExportedName) -> String {
        let label = format!("{} {}", r.id, self.name_label(r.id).as_str());
        if r.place.is_empty() { label } else { format!("{label} {}", r.place) }
    }
}

/// One read-only line.
fn line(ui: &mut Ui, label: impl Into<Label>, salt: (&str, usize), text: impl Into<Label>) {
    let text: Label = text.into();
    Field::new(label).id_salt(salt).show(ui, |ui, _| {
        Text::new(text.clone()).show(ui);
    });
}

fn warn(ui: &mut Ui, text: String) {
    Text::new(text).tone(Tone::Warn).show(ui);
}

pub fn view(ui: &mut Ui, model: &ExportedModel) {
    let (words, t) = (Env::of(ui).words::<ExportedWords>(), Tongue::of(ui));
    Section::new(words.title.clone()).id_salt("exportsAsExported").show(ui, |ui, _| {
        if let Some(error) = &model.error {
            warn(ui, words.failed.fill(&[("why", &sentence(&t.message(error)))]));
            return;
        }
        for c in &model.conflicts {
            let values = [("entry", c.with.as_str()), ("name", c.value.as_str())];
            let text = match c.field.as_str() {
                "fileName" => words.same_file.fill(&values),
                "postscriptName" => words.same_postscript.fill(&values),
                _ => words.same_slot.fill(&values),
            };
            warn(ui, text);
        }
        for token in &model.tokens {
            warn(ui, t.message(token).into_owned());
        }
        line(ui, words.file.clone(), ("exportedFile", 0), model.file.clone());
        if let (Some(weight), Some(width)) = (model.weight_class, model.width_class) {
            line(ui, words.classes.clone(), ("exportedClasses", 0), format!("{weight}, {width}"));
        }
        line(ui, words.selection.clone(), ("exportedSelection", 0), model.selection.iter().map(|flag| t.name(flag)).collect::<Vec<_>>().join(", "));
        if let Some(group) = &model.group {
            line(ui, words.group.clone(), ("exportedGroup", 0), format!("{} ({})", group.family, group.style));
            for (at, (style, name)) in group.others.iter().enumerate() {
                line(ui, words.linked.clone(), ("exportedLinked", at), format!("{style}: {name}"));
            }
        }
        for (at, record) in model.names.iter().enumerate() {
            line(ui, words.record(record), ("exportedName", at), record.text.clone());
        }
        if !model.named.is_empty() {
            Text::new(words.named.clone()).shade(Shade::Muted).show(ui);
        }
        for (at, i) in model.named.iter().enumerate() {
            let text = if i.postscript.is_empty() { i.location.clone() } else { format!("{} ({})", i.location, i.postscript) };
            line(ui, i.name.clone(), ("exportedInstance", at), text);
        }
        if !model.stat.is_empty() {
            Text::new(words.stat.clone()).shade(Shade::Muted).show(ui);
        }
        for (at, (axis, values)) in model.stat.iter().enumerate() {
            line(ui, axis.clone(), ("exportedStat", at), values.clone());
        }
    });
}
