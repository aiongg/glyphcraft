//! Rules that lose their effect because another rule of the same lookup takes their place.
//!
//! fea-rs keeps one value for each glyph, glyph pair, or mark class and base glyph of a lookup:
//! of two single substitutions, positions or anchors for the same glyph the later one counts, of
//! two pairs of the same glyphs the earlier one, and it says nothing in either case. The other
//! compilers report such code (AFDKO's `addfeatures` as warnings or errors, feaLib as errors), so
//! this pass does, as warnings: the font is what the code says once the repetition is settled.
//! Rules that say the same thing twice change nothing and are not reported.
//!
//! One case is an error: glyphs in two different `MarkAttachmentType` classes. A glyph has one
//! mark attachment class in `GDEF`, the specification forbids the overlap, and which class
//! fea-rs then writes is not the same from one run to the next.
//!
//! The pass runs on code that fea-rs has validated and [`crate::check`] has found within the
//! limits, which bound the glyphs and rules looked at here. It ends a lookup at least wherever
//! fea-rs may (`check.rs`, `count_lookups`), so it can miss a conflict but does not report rules
//! of two lookups.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use fea_rs::{Kind, Node, NodeOrToken};

use crate::check::{flag_key, is_glyph_item, tag_text};
use crate::{GlyphId16, GlyphOrder, Severity};

/// Most conflicts reported for one compile.
const MAX_FOUND: usize = 100;
/// Most `MarkAttachmentType` classes: a lookup flag names the class in one byte.
const MAX_MARK_ATTACHMENT_CLASSES: usize = 255;

/// A message about a stretch of the code of the whole tree (included files in place).
pub(crate) struct Conflict {
    pub(crate) range: Range<usize>,
    pub(crate) severity: Severity,
    pub(crate) message: String,
}

pub(crate) fn find(root: &Node, order: &GlyphOrder) -> Vec<Conflict> {
    let mut pass = Pass {
        order,
        classes: HashMap::new(),
        marks: HashMap::new(),
        attachment: HashMap::new(),
        attachment_sets: HashSet::new(),
        tables: HashSet::new(),
        texts: HashMap::new(),
        found: Vec::new(),
    };
    pass.block(root, 0, &mut Current::default());
    pass.found
}

type Glyphs = Rc<Vec<u16>>;

struct Pass<'a> {
    order: &'a GlyphOrder,
    /// The named glyph classes defined so far; `None` for one whose glyphs this pass does not
    /// work out (a glyph predicate).
    classes: HashMap<String, Option<Glyphs>>,
    /// The mark classes defined so far: each glyph with the number of its anchor's text.
    marks: HashMap<String, HashMap<u16, u32>>,
    /// The `MarkAttachmentType` class each glyph is in, by the class's number.
    attachment: HashMap<u16, usize>,
    attachment_sets: HashSet<BTreeSet<u16>>,
    /// The kinds of table block met so far.
    tables: HashSet<Kind>,
    /// A number for each distinct value.
    texts: HashMap<String, u32>,
    found: Vec<Conflict>,
}

/// The lookup that the rules being read go to, as far as this pass follows it.
#[derive(Default)]
struct Current {
    kind: Option<Kind>,
    flags: Option<String>,
    /// The value each glyph (`(glyph, 0)`), glyph pair or base glyph and mark class has.
    values: HashMap<(u32, u32), u32>,
    pairs: ClassPairs,
}

impl Current {
    fn end(&mut self) {
        self.kind = None;
        self.values.clear();
        self.pairs = ClassPairs::default();
    }
}

/// The class pairs of a pair lookup, in the subtables fea-rs puts them in: a rule starts a new
/// subtable when one of its classes shares a glyph with another class of the last one.
#[derive(Default)]
struct ClassPairs {
    last: ClassSubtable,
    /// The first glyphs of the subtables before the last: a shaper that finds a glyph there
    /// need not look further.
    covered: HashSet<u16>,
    /// Whether a rule of the last subtable has been reported as covered.
    reported: bool,
}

#[derive(Default)]
struct ClassSubtable {
    first: ClassSide,
    second: ClassSide,
    values: HashMap<(Vec<u16>, Vec<u16>), u32>,
}

/// The classes on one side of a class pair subtable, each sorted and without repeats.
#[derive(Default)]
struct ClassSide {
    classes: HashSet<Vec<u16>>,
    glyphs: HashSet<u16>,
}

impl ClassSide {
    fn takes(&self, class: &[u16]) -> bool {
        self.classes.contains(class) || class.iter().all(|g| !self.glyphs.contains(g))
    }

    fn add(&mut self, class: &[u16]) {
        self.classes.insert(class.to_vec());
        self.glyphs.extend(class);
    }
}

impl Pass<'_> {
    fn report(&mut self, range: Range<usize>, severity: Severity, message: String) {
        // An error is kept whatever the number of warnings.
        if self.found.len() < MAX_FOUND || (severity == Severity::Error && self.found.len() < 2 * MAX_FOUND) {
            self.found.push(Conflict { range, severity, message });
        }
    }

    fn warn(&mut self, range: Range<usize>, message: String) {
        self.report(range, Severity::Warning, message);
    }

    /// Reads the statements of the file or of a feature or lookup block that starts at `start`.
    /// Offsets are counted from the text lengths, as in `split.rs`.
    fn block(&mut self, block: &Node, start: usize, current: &mut Current) {
        let mut at = start;
        for child in block.iter_children() {
            let begin = at;
            at = at.saturating_add(child.text_len());
            let Some(node) = child.as_node() else { continue };
            let range = begin.saturating_add(lead(node))..at;
            match node.kind() {
                Kind::GlyphClassDefNode => self.class_def(node),
                Kind::MarkClassNode => self.mark_class(node, range),
                Kind::LookupFlagNode => {
                    let flags = flag_key(node);
                    if flags.is_none() || flags != current.flags {
                        current.end();
                    }
                    current.flags = flags;
                    self.mark_attachment(node, range);
                }
                Kind::FeatureNode => {
                    // `aalt` collects alternates and `size` holds no rules.
                    if !matches!(tag_text(node).as_deref(), Some("aalt" | "size")) {
                        self.block(node, begin, &mut Current { flags: Some("0".into()), ..Current::default() });
                    }
                }
                Kind::LookupBlockNode => {
                    current.end();
                    self.block(node, begin, &mut Current::default());
                    // Flags set in the block stay in force after it.
                    current.flags = None;
                }
                Kind::SubtableNode | Kind::ScriptNode | Kind::LanguageNode => current.end(),
                Kind::CvParametersKw => self.repeated_names(node, range),
                kind if is_table(kind) => {
                    if !self.tables.insert(kind) {
                        let name = tag_text(node).unwrap_or_default();
                        self.warn(
                            range.clone(),
                            format!(
                                "this `table {name}` block takes the place of the earlier one, whose values are lost; put all statements in one block"
                            ),
                        );
                    }
                    if kind == Kind::BaseTableNode {
                        self.repeated_base_lists(node, range);
                    }
                }
                kind if crate::check::is_rule(kind) => {
                    if current.kind != Some(kind) {
                        current.end();
                        current.kind = Some(kind);
                    }
                    self.rule(node, range, current);
                }
                _ => {}
            }
        }
    }

    // -- glyphs ------------------------------------------------------------------------------

    fn class_def(&mut self, node: &Node) {
        let mut items = node.iter_children().filter(|c| is_glyph_item(c.kind()));
        let Some(name) = items.next().and_then(NodeOrToken::token_text).map(str::to_string) else { return };
        let glyphs = items.next().and_then(|item| self.glyphs(item));
        self.classes.insert(name, glyphs);
    }

    /// The glyphs of a glyph name or class, in the order written; `None` when this pass does not
    /// work them out.
    fn glyphs(&self, item: &NodeOrToken) -> Option<Glyphs> {
        let id = |name: &str| self.order.id(name.trim_start_matches('\\')).map(|g| g.to_u16());
        match item {
            NodeOrToken::Token(t) if t.kind == Kind::GlyphName => Some(Rc::new(vec![id(t.as_str())?])),
            NodeOrToken::Token(t) if t.kind == Kind::NamedGlyphClass => match self.classes.get(t.as_str()) {
                Some(glyphs) => glyphs.clone(),
                None => {
                    let mut glyphs: Vec<u16> = self.marks.get(t.as_str())?.keys().copied().collect();
                    glyphs.sort_unstable();
                    Some(Rc::new(glyphs))
                }
            },
            NodeOrToken::Node(n) if n.kind() == Kind::GlyphClass => {
                let mut out = Vec::new();
                for member in n.iter_children().filter(|c| is_glyph_item(c.kind())) {
                    out.extend(self.glyphs(member)?.iter());
                }
                Some(Rc::new(out))
            }
            NodeOrToken::Node(n) if n.kind() == Kind::GlyphRange => {
                let mut ends = n.iter_children().filter(|c| c.kind() == Kind::GlyphName).filter_map(NodeOrToken::token_text);
                let names = crate::lift::expand(ends.next()?, ends.next()?)?;
                names.iter().map(|n| id(n)).collect::<Option<Vec<u16>>>().map(Rc::new)
            }
            _ => None,
        }
    }

    fn name(&self, glyph: u16) -> &str {
        self.order.name(GlyphId16::new(glyph)).unwrap_or("?")
    }

    /// The number of a value: the glyph id itself, or the number of a text past the glyph ids.
    fn text(&mut self, text: String) -> u32 {
        let next = 0x1_0000u32.saturating_add(u32::try_from(self.texts.len()).unwrap_or(u32::MAX));
        *self.texts.entry(text).or_insert(next)
    }

    fn sequence(&mut self, glyphs: &[u16]) -> u32 {
        match glyphs {
            [one] => u32::from(*one),
            _ => self.text(format!("{glyphs:?}")),
        }
    }

    // -- definitions -------------------------------------------------------------------------

    fn mark_class(&mut self, node: &Node, range: Range<usize>) {
        let items: Vec<&NodeOrToken> = node.iter_children().filter(|c| is_glyph_item(c.kind())).collect();
        let [glyphs, name] = items.as_slice() else { return };
        let Some(name) = name.token_text().map(str::to_string) else { return };
        let glyphs = self.glyphs(glyphs).unwrap_or_default();
        let anchor = node.iter_children().find(|c| c.kind() == Kind::AnchorNode).and_then(NodeOrToken::as_node).map(plain).unwrap_or_default();
        let value = self.text(anchor);
        let class = self.marks.entry(name.clone()).or_default();
        let mut moved = None;
        for &glyph in glyphs.iter() {
            if class.insert(glyph, value).is_some_and(|old| old != value) {
                moved = moved.or(Some(glyph));
            }
        }
        if let Some(glyph) = moved {
            let message = format!("`{}` is already in the mark class {name} with another anchor; this one counts", self.name(glyph));
            self.warn(range, message);
        }
    }

    fn mark_attachment(&mut self, node: &Node, range: Range<usize>) {
        let mut items = node.iter_children().skip_while(|c| c.kind() != Kind::MarkAttachmentTypeKw);
        let Some(class) = items.find(|c| is_glyph_item(c.kind())) else { return };
        let Some(glyphs) = self.glyphs(class) else { return };
        let set: BTreeSet<u16> = glyphs.iter().copied().collect();
        if !self.attachment_sets.insert(set.clone()) {
            return;
        }
        let number = self.attachment_sets.len();
        if number == MAX_MARK_ATTACHMENT_CLASSES + 1 {
            let message = format!("the code uses more than {MAX_MARK_ATTACHMENT_CLASSES} different MarkAttachmentType classes");
            self.report(range.clone(), Severity::Error, message);
        }
        let mut shared = None;
        for glyph in set {
            if self.attachment.insert(glyph, number).is_some() {
                shared = shared.or(Some(glyph));
            }
        }
        if let Some(glyph) = shared {
            let message = format!(
                "`{}` is in another MarkAttachmentType class already, and a glyph can be in one only; UseMarkFilteringSet has no such limit",
                self.name(glyph)
            );
            self.report(range, Severity::Error, message);
        }
    }

    /// fea-rs reads the first block of each kind of name and leaves the others out.
    fn repeated_names(&mut self, node: &Node, range: Range<usize>) {
        const ONCE: [Kind; 3] = [Kind::FeatUiLabelNameIdKw, Kind::FeatUiTooltipTextNameIdKw, Kind::SampleTextNameIdKw];
        let mut seen = HashSet::new();
        self.repeated(node, range, |n| {
            let keyword = n.iter_tokens().find(|t| ONCE.contains(&t.kind)).filter(|_| n.kind() == Kind::CvParamsNameNode)?;
            (!seen.insert(keyword.kind)).then(|| keyword.as_str().to_string())
        });
    }

    fn repeated_base_lists(&mut self, node: &Node, range: Range<usize>) {
        let mut seen = HashSet::new();
        self.repeated(node, range, |n| {
            let keyword = n.iter_tokens().find(|t| !matches!(t.kind, Kind::Whitespace | Kind::Comment))?;
            let list = matches!(n.kind(), Kind::BaseTagListNode | Kind::BaseScriptListNode);
            (list && !seen.insert(keyword.kind)).then(|| keyword.as_str().to_string())
        });
    }

    /// Reports the statements of a block for which `again` gives a name.
    fn repeated(&mut self, block: &Node, range: Range<usize>, mut again: impl FnMut(&Node) -> Option<String>) {
        // The block's own leading space is part of its text but not of its range.
        let mut at = range.end.saturating_sub(block.text_len());
        for child in block.iter_children() {
            let start = at;
            at = at.saturating_add(child.text_len());
            let Some(node) = child.as_node() else { continue };
            if let Some(name) = again(node) {
                self.warn(start.saturating_add(lead(node))..at, format!("{name} is given a second time; only the first one counts"));
            }
        }
    }

    // -- rules -------------------------------------------------------------------------------

    fn rule(&mut self, node: &Node, range: Range<usize>, current: &mut Current) {
        match node.kind() {
            Kind::GsubType1 | Kind::GsubType2 | Kind::GsubType3 => self.substitution(node, range, current),
            Kind::GposType1 => {
                let Some(glyphs) = first_item(node).and_then(|item| self.glyphs(item)) else { return };
                let value = self.values_text(node);
                self.set_all(range, current, &glyphs, value, "has another position in this lookup already; this one counts");
            }
            Kind::GposType2 => self.pair(node, range, current),
            Kind::GposType3 => {
                let Some(glyphs) = first_item(node).and_then(|item| self.glyphs(item)) else { return };
                let anchors: Vec<String> = nodes(node, Kind::AnchorNode).map(plain).collect();
                let value = self.text(anchors.join("|"));
                self.set_all(range, current, &glyphs, value, "has other cursive anchors in this lookup already; these count");
            }
            Kind::GposType4 | Kind::GposType6 => self.attachments(node, range, current),
            Kind::GposType5 => {
                let Some(glyphs) = first_item(node).and_then(|item| self.glyphs(item)) else { return };
                let mut components = Vec::new();
                for component in nodes(node, Kind::LigatureComponentNode) {
                    let mut anchors: HashMap<String, String> = HashMap::new();
                    for (class, anchor) in nodes(component, Kind::AnchorMarkNode).filter_map(attachment) {
                        let old = anchors.insert(class.clone(), anchor.clone());
                        if old.is_some_and(|old| old != anchor) {
                            self.warn(range.clone(), format!("a component has two anchors for the mark class {class}; the later one counts"));
                        }
                    }
                    let mut anchors: Vec<(String, String)> = anchors.into_iter().collect();
                    anchors.sort();
                    components.push(anchors);
                }
                let value = self.text(format!("{components:?}"));
                self.set_all(range, current, &glyphs, value, "has other ligature anchors in this lookup already, which this rule takes the place of");
            }
            _ => {}
        }
    }

    /// Gives every glyph of a rule one value; a glyph that had another is reported, one for the
    /// whole rule.
    fn set_all(&mut self, range: Range<usize>, current: &mut Current, glyphs: &[u16], value: u32, what: &str) {
        let mut changed = None;
        for &glyph in glyphs {
            let old = current.values.insert((u32::from(glyph), 0), value);
            if old.is_some_and(|old| old != value) {
                changed = changed.or(Some(glyph));
            }
        }
        if let Some(glyph) = changed {
            let message = format!("`{}` {what}", self.name(glyph));
            self.warn(range, message);
        }
    }

    fn substitution(&mut self, node: &Node, range: Range<usize>, current: &mut Current) {
        let Some(targets) = first_item(node).and_then(|item| self.glyphs(item)) else { return };
        let after = node.iter_children().skip_while(|c| !matches!(c.kind(), Kind::ByKw | Kind::FromKw)).filter(|c| is_glyph_item(c.kind()));
        let Some(replacements) = after.map(|c| self.glyphs(c)).collect::<Option<Vec<Glyphs>>>() else { return };
        let alternates = node.kind() == Kind::GsubType3;
        let mut changed = None;
        for (i, &glyph) in targets.iter().enumerate() {
            let value = match replacements.as_slice() {
                [set] if alternates => self.sequence(set),
                // A class of one glyph stands for that glyph, a larger one for one glyph for each
                // target.
                list => {
                    let glyphs: Vec<u16> = list.iter().filter_map(|r| if r.len() == 1 { r.first() } else { r.get(i) }).copied().collect();
                    self.sequence(&glyphs)
                }
            };
            let old = current.values.insert((u32::from(glyph), 0), value);
            if old.is_some_and(|old| old != value) {
                changed = changed.or(Some(glyph));
            }
        }
        if let Some(glyph) = changed {
            let message = format!("`{}` is replaced by another rule of this lookup already; this one counts", self.name(glyph));
            self.warn(range, message);
        }
    }

    fn pair(&mut self, node: &Node, range: Range<usize>, current: &mut Current) {
        let items: Vec<&NodeOrToken> = node.iter_children().filter(|c| is_glyph_item(c.kind())).take(2).collect();
        let [first, second] = items.as_slice() else { return };
        let is_class = |c: &NodeOrToken| matches!(c.kind(), Kind::GlyphClass | Kind::NamedGlyphClass);
        let classes = is_class(first) || is_class(second);
        let enumerated = node.iter_children().any(|c| c.kind() == Kind::EnumKw);
        let (Some(first), Some(second)) = (self.glyphs(first), self.glyphs(second)) else { return };
        let value = self.values_text(node);
        if classes && !enumerated {
            return self.class_pair(&first, &second, value, range, current);
        }
        let mut lost = None;
        for &a in first.iter() {
            for &b in second.iter() {
                let key = (u32::from(a), u32::from(b));
                let old = *current.values.entry(key).or_insert(value);
                // An `enum` rule after a pair with a value of its own is how exceptions are
                // written; a pair after an `enum` rule that holds it comes too late.
                if old != value && !enumerated {
                    lost = lost.or(Some((a, b)));
                }
            }
        }
        if let Some((a, b)) = lost {
            let message =
                format!("the pair `{}` `{}` has another value in this lookup already, which counts; this one does not", self.name(a), self.name(b));
            self.warn(range, message);
        }
    }

    fn class_pair(&mut self, first: &[u16], second: &[u16], value: u32, range: Range<usize>, current: &mut Current) {
        let sorted = |glyphs: &[u16]| glyphs.iter().copied().collect::<BTreeSet<u16>>().into_iter().collect::<Vec<u16>>();
        let (first, second) = (sorted(first), sorted(second));
        let pairs = &mut current.pairs;
        if !pairs.last.first.takes(&first) || !pairs.last.second.takes(&second) {
            let before = std::mem::take(&mut pairs.last);
            pairs.covered.extend(before.first.glyphs);
            pairs.reported = false;
        }
        pairs.last.first.add(&first);
        pairs.last.second.add(&second);
        let covered = first.iter().copied().find(|g| pairs.covered.contains(g)).filter(|_| !pairs.reported);
        pairs.reported |= covered.is_some();
        let old = pairs.last.values.insert((first, second), value);
        if old.is_some_and(|old| old != value) {
            self.warn(range.clone(), "these two classes have another value in this lookup already; this one counts".into());
        }
        if let Some(glyph) = covered {
            let message = format!(
                "the classes here share glyphs with other classes of this lookup, so the rule starts a new subtable, and its pairs that start with \
                 `{}` may never be used: an earlier subtable has that glyph too",
                self.name(glyph)
            );
            self.warn(range, message);
        }
    }

    fn attachments(&mut self, node: &Node, range: Range<usize>, current: &mut Current) {
        let Some(bases) = first_item(node).and_then(|item| self.glyphs(item)) else { return };
        for (class, anchor) in nodes(node, Kind::AnchorMarkNode).filter_map(attachment) {
            let (key, value) = (self.text(class.clone()), self.text(anchor));
            let mut changed = None;
            for &base in bases.iter() {
                let old = current.values.insert((u32::from(base), key), value);
                if old.is_some_and(|old| old != value) {
                    changed = changed.or(Some(base));
                }
            }
            if let Some(base) = changed {
                let message = format!("`{}` has another anchor for the mark class {class} in this lookup already; this one counts", self.name(base));
                self.warn(range.clone(), message);
            }
        }
    }

    /// The number of a rule's value records. One number is an advance: `10` and `<0 0 10 0>` are
    /// the same value (in a vertical feature the two differ, and are then not told apart).
    fn values_text(&mut self, node: &Node) -> u32 {
        let record = |n: &Node| {
            let text = plain(n);
            if text.parse::<i32>().is_ok() { format!("< 0 0 {text} 0 >") } else { text }
        };
        let text = nodes(node, Kind::ValueRecordNode).map(record).collect::<Vec<_>>().join("|");
        self.text(text)
    }
}

/// The tables fea-rs keeps the last block of. (`name` blocks add up, and `vmtx` blocks are read
/// by `lift.rs`.)
fn is_table(kind: Kind) -> bool {
    use Kind::*;
    matches!(kind, HeadTableNode | HheaTableNode | VheaTableNode | Os2TableNode | BaseTableNode | GdefTableNode | StatTableNode)
}

/// The length of the space and comments before a node's first token.
fn lead(node: &Node) -> usize {
    node.iter_tokens().take_while(|t| matches!(t.kind, Kind::Whitespace | Kind::Comment)).map(|t| t.as_str().len()).sum()
}

fn nodes(node: &Node, kind: Kind) -> impl Iterator<Item = &Node> {
    node.iter_children().filter_map(NodeOrToken::as_node).filter(move |n| n.kind() == kind)
}

fn first_item(node: &Node) -> Option<&NodeOrToken> {
    node.iter_children().find(|c| is_glyph_item(c.kind()))
}

/// The mark class and the anchor's text of an `<anchor …> mark @CLASS` clause.
fn attachment(clause: &Node) -> Option<(String, String)> {
    let class = clause.iter_children().find(|c| c.kind() == Kind::NamedGlyphClass)?.token_text()?.to_string();
    Some((class, plain(nodes(clause, Kind::AnchorNode).next()?)))
}

/// A node's text with one space between its tokens and no comments.
fn plain(node: &Node) -> String {
    let words: Vec<&str> = node.iter_tokens().filter(|t| !matches!(t.kind, Kind::Whitespace | Kind::Comment)).map(|t| t.as_str()).collect();
    words.join(" ")
}
