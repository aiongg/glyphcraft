//! The scripts that have a `GPOS` record because their glyphs are kerned.
//!
//! The generated kerning makes a record for each kerned script, whether or not a `languagesystem` statement of the
//! code lists it. Shapers read one record: a script without one reads that of the default script, with the marks and
//! the other positioning the code and the generators put there. A record that holds the kerning alone would take all
//! of that from the script's text, so [`complete`] gives it what the record it hides has. The kerning itself is not
//! copied: each script has its own. Scripts the code lists keep the record the feature-file rules give them, and so
//! does a script whose record the code writes rules for.
//!
//! The kerning alone does this. Shapers choose the script of `GSUB` apart from that of `GPOS`, and nothing is generated
//! for `GSUB` that makes a record.
//!
//! Which lookups of the finished table are the generated kerning is known from a claim, as for `vkrn`
//! ([`crate::provider`]): the provider registers them for a script of our own too ([`CLAIM_SCRIPT`]), only when there
//! is a script to complete.

use std::collections::{BTreeSet, HashMap};

use write_fonts_052::tables::gpos::Gpos;
use write_fonts_052::tables::layout::{
    Feature, FeatureList, FeatureRecord, FeatureTableSubstitutionRecord, FeatureVariationRecord, LangSys, LangSysRecord, Script, ScriptRecord,
};

use crate::provider::{drop_unreferenced, for_lang_systems};
use crate::{GeneratedLookups, Tag};

/// The script the generated kerning is claimed for until the table is finished.
pub(crate) const CLAIM_SCRIPT: Tag = Tag::new(b"~fk~");

const DEFAULT_SCRIPT: Tag = Tag::new(b"DFLT");
const LATIN: Tag = Tag::new(b"latn");
const DEFAULT_LANGUAGE: Tag = Tag::new(b"dflt");
const NO_FEATURE: u16 = u16::MAX;

/// Most feature and lookup numbers read and written while records are completed.
const MAX_NUMBERS: usize = 4_000_000;

/// The tags of the scripts with two, the one shapers look for first and the one they fall back to.
const OLDER_TAGS: [(Tag, Tag); 10] = [
    (Tag::new(b"bng2"), Tag::new(b"beng")),
    (Tag::new(b"dev2"), Tag::new(b"deva")),
    (Tag::new(b"gjr2"), Tag::new(b"gujr")),
    (Tag::new(b"gur2"), Tag::new(b"guru")),
    (Tag::new(b"knd2"), Tag::new(b"knda")),
    (Tag::new(b"mlm2"), Tag::new(b"mlym")),
    (Tag::new(b"mym2"), Tag::new(b"mymr")),
    (Tag::new(b"ory2"), Tag::new(b"orya")),
    (Tag::new(b"tel2"), Tag::new(b"telu")),
    (Tag::new(b"tml2"), Tag::new(b"taml")),
];

/// The scripts with generated horizontal kerning that the code's language systems (`listed`) leave out. Code without
/// any has `DFLT dflt`.
pub(crate) fn unlisted(generated: &GeneratedLookups, listed: &[(Tag, Tag)]) -> BTreeSet<Tag> {
    let kerning = [Tag::new(b"kern"), Tag::new(b"dist")];
    let is_listed = |script: Tag| if listed.is_empty() { script == DEFAULT_SCRIPT } else { listed.iter().any(|(s, _)| *s == script) };
    generated.features.keys().filter(|key| kerning.contains(&key.feature) && !is_listed(key.script)).map(|key| key.script).collect()
}

/// What the claim tells of a finished table.
#[derive(Default)]
pub(crate) struct Kerned {
    /// The numbers of the generated kerning's lookups.
    lookups: BTreeSet<u16>,
    /// The scripts that hold nothing but it.
    bare: BTreeSet<Tag>,
}

/// Takes the claim out of `gpos`, with the features only it has.
pub(crate) fn take_claim(gpos: &mut Gpos) -> Kerned {
    let scripts = &mut gpos.script_list.script_records;
    let Some(at) = scripts.iter().position(|r| r.script_tag == CLAIM_SCRIPT) else { return Kerned::default() };
    let mut claimed: BTreeSet<u16> = BTreeSet::new();
    for_lang_systems(&mut scripts.remove(at).script, |lang| claimed.extend(lang.feature_indices.iter().copied()));
    let features = &gpos.feature_list;
    let lookups: BTreeSet<u16> = claimed.iter().flat_map(|i| lookups_of(features, *i).iter().copied()).collect();
    let only_kerning = |lang: &LangSys| {
        let kerning = |i: &u16| {
            let own = lookups_of(features, *i);
            !own.is_empty() && own.iter().all(|l| lookups.contains(l))
        };
        lang.required_feature_index == NO_FEATURE && lang.feature_indices.iter().all(kerning)
    };
    let bare = scripts.iter().filter(|r| systems(&r.script).all(|(_, lang)| only_kerning(lang))).map(|r| r.script_tag).collect();
    drop_unreferenced(gpos, claimed);
    Kerned { lookups, bare }
}

/// Gives the records of the scripts `unlisted` that hold the generated kerning alone what the record they hide has,
/// language by language. The table stays as it is, with the reason, when that is too much.
pub(crate) fn complete(gpos: &mut Gpos, kerned: &Kerned, unlisted: &BTreeSet<Tag>) -> Result<(), String> {
    if kerned.bare.is_disjoint(unlisted) {
        return Ok(());
    }
    let scripts = &gpos.script_list.script_records;
    let mut records = Records {
        kerning: &kerned.lookups,
        features: gpos.feature_list.feature_records.clone(),
        conditions: gpos.feature_variations.as_ref().map(|v| v.feature_variation_records.clone()).unwrap_or_default(),
        made: HashMap::new(),
        room: MAX_NUMBERS,
    };
    let mut completed: Vec<(Tag, Script)> = Vec::new();
    for own in scripts.iter().filter(|r| unlisted.contains(&r.script_tag) && kerned.bare.contains(&r.script_tag)) {
        let Some(hidden) = hidden_by(own.script_tag, scripts, kerned, unlisted) else { continue };
        let script = records
            .script(&own.script, &hidden.script)
            .ok_or_else(|| format!("the positioning of the script `{}` is too large to repeat for the other kerned scripts", hidden.script_tag))?;
        completed.push((own.script_tag, script));
    }
    if completed.is_empty() {
        return Ok(());
    }
    let Records { mut features, mut conditions, .. } = records;
    let numbers = sort(&mut features);
    let renumber = |i: &mut u16| *i = numbers.get(usize::from(*i)).copied().unwrap_or(*i);
    for (tag, script) in completed {
        if let Some(record) = gpos.script_list.script_records.iter_mut().find(|r| r.script_tag == tag) {
            record.script.set(script);
        }
    }
    for record in &mut gpos.script_list.script_records {
        for_lang_systems(&mut record.script, |lang| {
            if lang.required_feature_index != NO_FEATURE {
                renumber(&mut lang.required_feature_index);
            }
            lang.feature_indices.iter_mut().for_each(renumber);
            lang.feature_indices.sort_unstable();
        });
    }
    for table in conditions.iter_mut().filter_map(|r| r.feature_table_substitution.as_mut()) {
        table.substitutions.iter_mut().for_each(|s| renumber(&mut s.feature_index));
        table.substitutions.sort_by_key(|s| s.feature_index);
    }
    gpos.feature_list.feature_records = features;
    if let Some(variations) = gpos.feature_variations.as_mut() {
        variations.feature_variation_records = conditions;
    }
    Ok(())
}

/// The record shapers would read for the script `tag` if it had none: that of the script's older tag, that of the
/// default script, or Latin's in code that lists Latin without the default script. One that holds kerning alone has
/// nothing to give.
fn hidden_by<'a>(tag: Tag, scripts: &'a [ScriptRecord], kerned: &Kerned, unlisted: &BTreeSet<Tag>) -> Option<&'a ScriptRecord> {
    let older = OLDER_TAGS.iter().find(|(new, _)| *new == tag).map(|(_, old)| *old);
    let latin = unlisted.contains(&DEFAULT_SCRIPT).then_some(LATIN);
    let record = |wanted: Tag| scripts.iter().find(|r| r.script_tag == wanted && wanted != tag && !kerned.bare.contains(&wanted));
    [older, Some(DEFAULT_SCRIPT), latin].into_iter().flatten().find_map(record)
}

/// The features of a table while records of them are added.
struct Records<'a> {
    kerning: &'a BTreeSet<u16>,
    features: Vec<FeatureRecord>,
    conditions: Vec<FeatureVariationRecord>,
    /// The records made of a hidden feature and the script's own of the same tag.
    made: HashMap<(u16, Option<u16>), u16>,
    room: usize,
}

impl Records<'_> {
    /// `own` with what `hidden` has, for the languages of either: a language the one does not name reads its default.
    fn script(&mut self, own: &Script, hidden: &Script) -> Option<Script> {
        let named = |script: &Script| script.lang_sys_records.iter().map(|l| l.lang_sys_tag).collect::<BTreeSet<Tag>>();
        let nothing = LangSys::default();
        let mut out = Script::default();
        let languages = named(own).into_iter().chain(named(hidden)).collect::<BTreeSet<_>>();
        for language in std::iter::once(DEFAULT_LANGUAGE).chain(languages) {
            self.spend(1)?;
            let mine = system(own, language).unwrap_or(&nothing);
            let theirs = system(hidden, language).unwrap_or(&nothing);
            let joined = self.joined(mine, theirs)?;
            if language == DEFAULT_LANGUAGE {
                out.default_lang_sys.set(joined);
            } else {
                out.lang_sys_records.push(LangSysRecord::new(language, joined));
            }
        }
        Some(out)
    }

    fn joined(&mut self, own: &LangSys, hidden: &LangSys) -> Option<LangSys> {
        let mut out = own.clone();
        let required = Some(hidden.required_feature_index).filter(|i| *i != NO_FEATURE);
        for index in required.into_iter().chain(hidden.feature_indices.iter().copied()) {
            self.spend(own.feature_indices.len().saturating_add(1))?;
            if own.feature_indices.contains(&index) {
                continue;
            }
            let tag = self.features.get(usize::from(index))?.feature_tag;
            let same = own.feature_indices.iter().copied().find(|i| self.features.get(usize::from(*i)).is_some_and(|r| r.feature_tag == tag));
            let Some(added) = self.added(index, same)? else { continue };
            out.feature_indices.retain(|i| Some(*i) != same);
            if required == Some(index) {
                out.required_feature_index = added;
            } else {
                out.feature_indices.push(added);
            }
        }
        Some(out)
    }

    /// The feature that has the rules of the feature `hidden` without its generated kerning, and those of `own`, the
    /// script's feature of the same tag. `Some(None)` when `hidden` is generated kerning alone, `None` when there is no
    /// room.
    fn added(&mut self, hidden: u16, own: Option<u16>) -> Option<Option<u16>> {
        if let Some(known) = self.made.get(&(hidden, own)) {
            return Some(Some(*known));
        }
        let record = self.features.get(usize::from(hidden))?.clone();
        let everywhere = &record.feature.lookup_list_indices;
        let conditional: Vec<Option<Vec<u16>>> = self.conditions.iter().map(|r| substituted(r, hidden)).collect();
        let lists = || std::iter::once(everywhere).chain(conditional.iter().flatten());
        self.spend(lists().fold(conditional.len(), |size, list| size.saturating_add(list.len())))?;
        let has_kerning = lists().flatten().any(|l| self.kerning.contains(l));
        if has_kerning && lists().flatten().all(|l| self.kerning.contains(l)) {
            return Some(None);
        }
        if !has_kerning && own.is_none() {
            return Some(Some(hidden));
        }
        let own_everywhere = own.and_then(|i| self.features.get(usize::from(i))).map(|r| r.feature.lookup_list_indices.clone()).unwrap_or_default();
        let kerning = self.kerning;
        let join = |hidden: &[u16], own: &[u16]| -> Vec<u16> {
            let by_hand = hidden.iter().copied().filter(|l| !kerning.contains(l));
            by_hand.chain(own.iter().copied()).collect::<BTreeSet<_>>().into_iter().collect()
        };
        let under: Vec<Option<Vec<u16>>> = self
            .conditions
            .iter()
            .zip(&conditional)
            .map(|(condition, theirs)| {
                let mine = own.and_then(|i| substituted(condition, i));
                if theirs.is_none() && mine.is_none() {
                    return None;
                }
                Some(join(theirs.as_deref().unwrap_or(everywhere), mine.as_deref().unwrap_or(&own_everywhere)))
            })
            .collect();
        let mut feature = Feature::new(None, join(everywhere, &own_everywhere));
        feature.feature_params = record.feature.feature_params.clone();
        let feature = FeatureRecord::new(record.feature_tag, feature);
        self.spend(self.features.len())?;
        self.spend(under.iter().flatten().fold(own_everywhere.len(), |size, list| size.saturating_add(list.len())))?;
        let number = match self.find(&feature, &under) {
            Some(number) => number,
            None => {
                let number = u16::try_from(self.features.len()).ok().filter(|n| *n != NO_FEATURE)?;
                self.features.push(feature);
                for (condition, lookups) in self.conditions.iter_mut().zip(under) {
                    if let (Some(table), Some(lookups)) = (condition.feature_table_substitution.as_mut(), lookups) {
                        table.substitutions.push(FeatureTableSubstitutionRecord::new(number, Feature::new(None, lookups)));
                    }
                }
                number
            }
        };
        self.made.insert((hidden, own), number);
        Some(Some(number))
    }

    /// The feature that is `wanted` and has the lookups `under` in the conditions.
    fn find(&self, wanted: &FeatureRecord, under: &[Option<Vec<u16>>]) -> Option<u16> {
        let same = |number: &u16| self.conditions.iter().zip(under).all(|(condition, lookups)| substituted(condition, *number) == *lookups);
        let equal = self.features.iter().enumerate().filter(|(_, record)| *record == wanted);
        equal.filter_map(|(number, _)| u16::try_from(number).ok()).find(same)
    }

    fn spend(&mut self, numbers: usize) -> Option<()> {
        self.room = self.room.checked_sub(numbers)?;
        Some(())
    }
}

/// The lookups `record` gives the feature `index`.
fn substituted(record: &FeatureVariationRecord, index: u16) -> Option<Vec<u16>> {
    let table = record.feature_table_substitution.as_ref()?;
    let found = table.substitutions.iter().find(|s| s.feature_index == index)?;
    Some(found.alternate_feature.lookup_list_indices.clone())
}

fn lookups_of(features: &FeatureList, index: u16) -> &[u16] {
    features.feature_records.get(usize::from(index)).map(|r| r.feature.lookup_list_indices.as_slice()).unwrap_or_default()
}

/// The language systems of a script, each with its language.
fn systems(script: &Script) -> impl Iterator<Item = (Tag, &LangSys)> {
    let default = script.default_lang_sys.as_ref().map(|lang| (DEFAULT_LANGUAGE, lang));
    default.into_iter().chain(script.lang_sys_records.iter().map(|l| (l.lang_sys_tag, &*l.lang_sys)))
}

/// The language system text in `language` reads.
fn system(script: &Script, language: Tag) -> Option<&LangSys> {
    systems(script).find(|(tag, _)| *tag == language).map(|(_, lang)| lang).or(script.default_lang_sys.as_ref())
}

/// Sorts features by tag, those of a tag in the order they have. Returns the new number of each.
fn sort(features: &mut [FeatureRecord]) -> Vec<u16> {
    let mut order: Vec<usize> = (0..features.len()).collect();
    order.sort_by_key(|i| features.get(*i).map(|r| r.feature_tag));
    let mut numbers = vec![0; features.len()];
    for (new, old) in order.into_iter().enumerate() {
        if let (Some(number), Ok(new)) = (numbers.get_mut(old), u16::try_from(new)) {
            *number = new;
        }
    }
    features.sort_by_key(|r| r.feature_tag);
    numbers
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use write_fonts_052::tables::gpos::PositionLookupList;
    use write_fonts_052::tables::layout::{FeatureTableSubstitution, FeatureVariations, ScriptList};

    use super::*;
    use crate::{
        Anchor, CompileRequest, FeatureKey, GeneratedLookup, GeneratedRules, GlyphOrder, GlyphPair, LookupFlags, Value, VirtualFiles, compile,
    };

    /// The features of each language system of `code`, each with the number of its lookups. One generated kerning
    /// lookup goes to `kerned`, one generated mark lookup to `marked`: feature, script and language.
    fn systems(code: &str, kerned: &[(&[u8; 4], &[u8; 4], &[u8; 4])], marked: &[(&[u8; 4], &[u8; 4])]) -> BTreeMap<String, String> {
        let order = GlyphOrder::new([".notdef", "a", "b", "acute"].map(String::from).to_vec()).unwrap();
        let gid = |name: &str| order.id(name).unwrap();
        let lookup =
            |class: &str, rules| GeneratedLookup { class: class.into(), flags: LookupFlags::default(), filter_set: None, rules, joined: false };
        let value = Value { x_advance: Some((-30).into()), ..Value::default() };
        let pair = GeneratedRules::Pair { glyph_pairs: vec![GlyphPair { left: gid("a"), right: gid("b"), value }], class_pairs: Vec::new() };
        let at = |x: i16| Anchor { x: x.into(), y: 500.into() };
        let mark = GeneratedRules::MarkToBase { marks: vec![(gid("acute"), at(0))], bases: vec![(gid("a"), at(250))] };
        let mut generated = GeneratedLookups { lookups: vec![lookup("", pair), lookup("top", mark)], ..GeneratedLookups::default() };
        for (feature, script, language) in kerned {
            generated.features.insert(FeatureKey { feature: Tag::new(feature), script: Tag::new(script), language: Tag::new(language) }, vec![0]);
        }
        for (script, language) in marked {
            generated.features.insert(FeatureKey { feature: Tag::new(b"mark"), script: Tag::new(script), language: Tag::new(language) }, vec![1]);
        }
        let files = VirtualFiles::new("features.fea", code).unwrap();
        let mut request = CompileRequest::new(&files, &order);
        request.generated = Some(&generated);
        let compiled = compile(&request).unwrap();
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for feature in &compiled.features {
            for (script, language) in &feature.language_systems {
                out.entry(format!("{script}/{language}")).or_default().push(format!("{} {}", feature.tag, feature.lookups));
            }
        }
        out.into_iter().map(|(system, features)| (system, features.join(", "))).collect()
    }

    fn all(rows: &[(&str, &str)]) -> BTreeMap<String, String> {
        rows.iter().map(|(system, features)| (system.to_string(), features.to_string())).collect()
    }

    const KERN: [(&[u8; 4], &[u8; 4], &[u8; 4]); 3] = [(b"kern", b"DFLT", b"dflt"), (b"kern", b"latn", b"dflt"), (b"kern", b"hebr", b"dflt")];
    const DFLT: (&[u8; 4], &[u8; 4]) = (b"DFLT", b"dflt");

    #[test]
    fn a_kerned_script_the_code_does_not_list_has_what_the_default_script_has() {
        let marks = "kern 1, mark 1";
        assert_eq!(systems("", &KERN, &[DFLT]), all(&[("DFLT/dflt", marks), ("latn/dflt", marks), ("hebr/dflt", marks)]));
        // Features a person wrote reach it too, also a `kern` the generated kerning joins.
        let hand = "feature cpsp { pos a 5; } cpsp;\nfeature kern { pos b a 5;\n# Automatic Code\n} kern;";
        let both = "cpsp 1, kern 2, mark 1";
        assert_eq!(systems(hand, &KERN, &[DFLT]), all(&[("DFLT/dflt", both), ("latn/dflt", both), ("hebr/dflt", both)]));
        // Of two scripts one is listed.
        let latin = "languagesystem DFLT dflt; languagesystem latn dflt;";
        let found = systems(latin, &KERN, &[DFLT, (b"latn", b"dflt")]);
        assert_eq!(found, all(&[("DFLT/dflt", marks), ("latn/dflt", marks), ("hebr/dflt", marks)]));
    }

    #[test]
    fn a_script_the_code_lists_or_writes_rules_for_stays_as_it_is() {
        // Listed without marks: the code's own decision.
        let listed = "languagesystem DFLT dflt; languagesystem latn dflt; languagesystem hebr dflt;";
        let found = systems(listed, &KERN, &[DFLT]);
        assert_eq!(found, all(&[("DFLT/dflt", "kern 1, mark 1"), ("latn/dflt", "kern 1"), ("hebr/dflt", "kern 1")]));
        let own = systems("feature cpsp { script hebr; pos a 5; } cpsp;", &KERN, &[DFLT]);
        assert_eq!(own.get("hebr/dflt").map(String::as_str), Some("cpsp 1, kern 1"), "{own:?}");
        assert_eq!(own.get("latn/dflt").map(String::as_str), Some("kern 1, mark 1"), "{own:?}");
    }

    /// Devanagari text reads `dev2` before `deva`, so kerning under the newer tag hides the older one.
    #[test]
    fn the_newer_tag_of_a_script_has_what_its_older_one_has_in_every_language() {
        let code = "languagesystem DFLT dflt; languagesystem deva dflt; languagesystem deva MAR;\n\
                    feature cpsp { script deva; pos a 5; language MAR; pos b 5; } cpsp;";
        let kerned: [(&[u8; 4], &[u8; 4], &[u8; 4]); 3] = [(b"dist", b"dev2", b"dflt"), (b"dist", b"deva", b"dflt"), (b"dist", b"deva", b"MAR ")];
        let found = systems(code, &kerned, &[DFLT, (b"deva", b"dflt"), (b"deva", b"MAR ")]);
        for language in ["dflt", "MAR "] {
            let older = found.get(&format!("deva/{language}"));
            assert!(older.is_some_and(|features| features.contains("cpsp") && features.contains("mark 1")), "{found:?}");
            assert_eq!(found.get(&format!("dev2/{language}")), older, "{found:?}");
        }
        assert_eq!(found.get("DFLT/dflt").map(String::as_str), Some("mark 1"), "{found:?}");
    }

    /// Kerning rules a person wrote stand under conditions too, beside the script's own generated kerning.
    #[test]
    fn rules_under_conditions_are_joined_to_the_kerning_of_the_script() {
        let kern = Tag::new(b"kern");
        let feature = |lookups: &[u16]| Feature::new(None, lookups.to_vec());
        let script = |tag: Tag, index: u16| ScriptRecord::new(tag, Script::new(Some(LangSys::new(vec![index])), Vec::new()));
        // Lookups 0 and 2 are written by hand, 1 and 3 generated.
        let features = [[0, 1], [1, 3]].iter().map(|lookups| FeatureRecord::new(kern, feature(lookups))).collect();
        let scripts = ScriptList::new(vec![script(DEFAULT_SCRIPT, 0), script(LATIN, 1)]);
        let mut gpos = Gpos::new(scripts, FeatureList::new(features), PositionLookupList::default());
        let substitution = FeatureTableSubstitution::new(vec![FeatureTableSubstitutionRecord::new(0, feature(&[0, 1, 2]))]);
        gpos.feature_variations.set(FeatureVariations::new(vec![FeatureVariationRecord::new(None, Some(substitution))]));
        let kerned = Kerned { lookups: BTreeSet::from([1, 3]), bare: BTreeSet::from([LATIN]) };
        complete(&mut gpos, &kerned, &BTreeSet::from([LATIN])).unwrap();

        let latin = gpos.script_list.script_records[1].script.default_lang_sys.as_ref().unwrap().feature_indices.clone();
        assert_eq!(latin, [2]);
        assert_eq!(lookups_of(&gpos.feature_list, 2), [0, 1, 3]);
        assert_eq!(lookups_of(&gpos.feature_list, 0), [0, 1]);
        let conditions = &gpos.feature_variations.as_ref().unwrap().feature_variation_records;
        assert_eq!((substituted(&conditions[0], 0), substituted(&conditions[0], 2)), (Some(vec![0, 1, 2]), Some(vec![0, 1, 2, 3])));
    }
}
