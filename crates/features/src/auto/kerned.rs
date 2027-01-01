//! The kerned scripts that the Languagesystems prefix lists for the sake of their marks.
//!
//! Rows: `autoFeature.languageSystems`.
//!
//! The kern writer makes a `GPOS` record for each script it kerns, whether the code lists the script
//! or not; the mark writer registers its features for the scripts the code lists. Shapers read one
//! record, that of the text's script. `glyphcraft_fea` gives the record the kerning brings the marks of
//! the default script; the reference compilers don't, so in a font they build from the code a script that
//! is not listed has no attached marks. The scripts come from the kern writer itself ([`crate::kerned_script_tags`]),
//! run with what it reads at export: the kerning of every master and the substitutions of the code,
//! which tell the script of a glyph without a code point (`beh-ar.init`, `a.sc`).

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_fea::{CompileRequest, GlyphOrder, Tag};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Glyph, Snippet, glyph_props};
use glyphcraft_spacing::kerning::KernIndex;

use super::{chosen_glyphs, langsys};
use crate::lower::top_level;
use crate::marks::{MarkAnchor, MarkGlyph, MarkInput, MarkLimits, MarkRequest, MasterAnchors, generate_marks, mark_tags};
use crate::properties::{ot_tag_to_script, script_to_ot_tags};
use crate::var_info::StaticLocation;
use crate::{
    FEATURE_WRITERS_KEY, FeatureError, KernGlyph, KernLimits, KernRequest, MarkSpacing, MasterValues, Target, append_tags, assemble, kern_tags,
    kerned_script_tags,
};

/// The features that attach glyphs to each other.
const ATTACHING: [&str; 5] = ["mark", "mkmk", "abvm", "blwm", "curs"];

/// A font whose kerning may call for language systems, as [`super::AutoContext::from_font`] got it.
pub(super) struct Source {
    pub(super) font: Font,
    pub(super) data: GlyphData,
    /// The export target's glyphs; `None` for the exporting ones.
    pub(super) glyphs: Option<Vec<String>>,
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Source").field("family", &self.font.family_name).finish_non_exhaustive()
    }
}

/// A script to list: its tag as feature code writes it and, for a script with a newer shaping
/// model, the older tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KernedScript {
    pub(super) tag: String,
    pub(super) older: Option<String>,
}

impl Source {
    /// The scripts, in tag order, that get a record from the kerning generated beside `features`, when
    /// the font has attachment to lose; `prefix` is the Languagesystems prefix without them. None when
    /// the code does not compile or the kerning cannot be written: such a font does not export, or
    /// exports without kerning. Vertical kerning brings no record of its own for a script.
    pub(super) fn kerned_scripts(&self, features: &Features, prefix: &str) -> Vec<KernedScript> {
        let kerning = &self.font.kerning;
        let kerned =
            !kerning.context.is_empty() || [&kerning.ltr, &kerning.rtl].into_iter().any(|table| table.0.iter().any(|m| !m.firsts.is_empty()));
        // Language systems written by hand are all the font has.
        let by_hand = features.prefixes.iter().any(|p| !p.automatic && !p.disabled && top_level(&p.code).languagesystem);
        if !kerned || by_hand || !(attaches_by_hand(features) || self.attaches()) {
            return Vec::new();
        }
        let Ok(tags) = self.tags(features, prefix) else { return Vec::new() };
        let text = |tag: &Tag| tag.to_string().trim_end().to_string();
        let mut out = Vec::new();
        for tag in &tags {
            let all: Vec<Tag> = ot_tag_to_script(*tag).map(|script| script_to_ot_tags(&script).collect()).unwrap_or_default();
            match all.as_slice() {
                [newer, older] if older == tag && tags.contains(newer) => {}
                [newer, older] if newer == tag => out.push(KernedScript { tag: text(newer), older: Some(text(older)) }),
                _ => out.push(KernedScript { tag: text(tag), older: None }),
            }
        }
        out
    }

    /// Whether the mark writer attaches anything in some master. The glyphs that do not export count
    /// too: composites take the anchors of their parts.
    fn attaches(&self) -> bool {
        let font = &self.font;
        let anchors = |glyph: &Glyph| -> Vec<MasterAnchors> {
            let of = |id: &str| glyph.layer(id).map(|l| l.anchors.iter().map(|a| MarkAnchor { name: a.name.clone(), x: a.x, y: a.y }).collect());
            font.masters.iter().filter_map(|m| Some(MasterAnchors { master: m.id.clone(), anchors: of(&m.id)? })).collect()
        };
        let glyphs: Vec<MarkGlyph> = font
            .glyphs
            .iter()
            .map(|glyph| {
                let props = glyph_props(glyph, &self.data, false);
                MarkGlyph {
                    name: glyph.name.clone(),
                    codepoints: glyph.unicodes.clone(),
                    category: props.category.value,
                    sub_category: props.sub_category.value,
                    opentype_category: None,
                    anchors: anchors(glyph),
                }
            })
            .collect();
        let input = MarkInput { glyphs, explicit_classes: false, language_systems: Vec::new() };
        font.masters.iter().any(|m| {
            let tags = mark_tags(font.info.user_data.get(FEATURE_WRITERS_KEY).or_else(|| m.user_data.get(FEATURE_WRITERS_KEY)), &mut Vec::new());
            let request = MarkRequest { input: &input, master: &m.id, tags, limits: MarkLimits::default(), gsub: None };
            generate_marks(&request, &mut Vec::new()).is_ok_and(|marks| !marks.lookups.is_empty())
        })
    }

    /// The tags the kern writer registers features for, given `features` with `prefix` as their
    /// language systems.
    fn tags(&self, features: &Features, prefix: &str) -> Result<BTreeSet<Tag>, FeatureError> {
        let font = &self.font;
        let Some(master) = font.masters.first() else { return Ok(BTreeSet::new()) };
        let mut chosen = chosen_glyphs(font, self.glyphs.as_deref());
        if let Some(shaped) = crate::large::shaped_with(font, Some(&self.data), features) {
            chosen.retain(|g| shaped.contains(&g.name));
        }
        let props: Vec<_> = chosen.iter().map(|g| glyph_props(g, &self.data, false)).collect();

        let mut code = features.clone();
        code.prefixes.retain(|p| p.name != langsys::NAME);
        code.prefixes.insert(0, Snippet { name: langsys::NAME.into(), code: prefix.into(), automatic: true, ..Snippet::default() });
        let unusable = |d: glyphcraft_fea::Diagnostic| FeatureError::Unsupported(d.message);
        let productions = chosen.iter().zip(&props).filter_map(|(g, p)| Some((g.name.as_str(), p.production_name.value.as_deref()?)));
        let order = GlyphOrder::new(chosen.iter().map(|g| g.name.clone()).collect()).map_err(unusable)?.with_production_names(productions);
        let order = crate::left_out::with_left_out(order, font, Some(&self.data), &BTreeMap::new());
        let values = MasterValues::new(font, &self.data, &master.id)?;
        let assembly = assemble(font, &code, &Target::Master(master.id.clone()), &values)?;
        let location = StaticLocation::of_target(&values);
        let mut request = CompileRequest::new(&assembly.files, &order);
        request.overlaid = &assembly.conditions;
        request.instance = location.as_ref().map(StaticLocation::instance);
        let first = glyphcraft_fea::first_pass(&request)
            .map_err(|found| found.into_iter().next().map_or(FeatureError::Unsupported("the feature code does not compile".into()), unusable))?;

        let setting = font.info.user_data.get(FEATURE_WRITERS_KEY).or_else(|| master.user_data.get(FEATURE_WRITERS_KEY));
        let append = append_tags(setting);
        let declared: Vec<String> = first.features.iter().filter(|(_, marker)| !marker).map(|(tag, _)| tag.to_string()).collect();
        let declared: Vec<&str> = declared.iter().map(|t| t.trim_end()).filter(|t| !append.contains(t)).collect();
        let glyphs: Vec<KernGlyph> = chosen
            .iter()
            .zip(&props)
            .map(|(g, p)| {
                let mark = p.category.value.as_deref() == Some("Mark")
                    && matches!(p.sub_category.value.as_deref(), Some("Nonspacing" | "Spacing Combining"));
                KernGlyph { name: &g.name, codepoints: &g.unicodes, mark: mark.then_some(MarkSpacing::NonSpacing) }
            })
            .collect();
        kerned_script_tags(&KernRequest {
            font,
            index: &KernIndex::new(font),
            master: &master.id,
            glyphs: &glyphs,
            tags: kern_tags(setting, &mut Vec::new()).without(&declared),
            limits: KernLimits::default(),
            language_systems: &first.language_systems,
            gsub: first.gsub.as_deref(),
            variable: None,
            alternates: None,
        })
    }
}

/// Whether the code writes a feature that attaches glyphs.
fn attaches_by_hand(features: &Features) -> bool {
    features.features.iter().any(|f| !f.disabled && ATTACHING.contains(&f.name.as_str()))
        || features.prefixes.iter().filter(|p| !p.disabled).any(|p| {
            let written = top_level(&p.code).features;
            ATTACHING.iter().any(|tag| written.contains(*tag))
        })
}
