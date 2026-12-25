//! Glyph programs kept from an opened hinted TrueType font (`hinting.tt.import.glyphPrograms`).
//!
//! Opening the font stores each glyph's program on its layer as assembly text
//! ([`IMPORTED_GLYPH_PROGRAM_KEY`]) beside a fingerprint of the outline it was written for
//! ([`IMPORTED_OUTLINE_KEY`]). Export writes the program back only while the layer's outline still
//! has that fingerprint: the program names points by number, so any change to the points, their
//! order or their on-curve flags, or to the components, makes it meaningless.
//!
//! The fingerprint covers what decides point numbers and positions in `glyf`: each path's
//! closedness and its nodes in order (on-curve flag and coordinates rounded to whole units), and
//! each component's base glyph and transform. It is FNV-1a over that data, written as 16
//! hexadecimal digits, so it stays the same across builds and platforms.
//!
//! A program numbers the nodes of the layer's paths either as they are or as [`Path::turn`] puts
//! them. The second is so for a font opened with its contours turned into the direction sources
//! are drawn in ([`turn_layer`]): the program still numbers the points of the font. The stored
//! fingerprint, always that of the paths as they are, then ends in ` turned`.

use std::borrow::Cow;

use glyphcraft_model::plist::{Str, Value};
use glyphcraft_model::{Font, Layer, Path, Shape};

use crate::settings::{IMPORTED_GLYPH_PROGRAM_KEY, IMPORTED_OUTLINE_KEY};

/// The imported program of a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportedProgram<'a> {
    /// The layer has none.
    Absent,
    /// The program, as assembly text, for the layer's outline as it is.
    Current(&'a str),
    /// The layer has a program, but its outline changed since the font was opened.
    Stale,
}

/// Ends the stored fingerprint of a program that numbers the nodes of the paths turned round.
const TURNED: &str = " turned";

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

struct Fnv(u64);

impl Fnv {
    fn bytes(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(FNV_PRIME);
        }
    }

    fn int(&mut self, v: i64) {
        self.bytes(&v.to_le_bytes());
    }
}

/// A whole number for hashing; the model keeps coordinates finite, and `as` saturates.
fn whole(v: f64) -> i64 {
    (v + 0.5).floor() as i64
}

/// The fingerprint of the layer's outline (see the module notes). A super-smooth node counts where the
/// outline passes it.
pub fn outline_fingerprint(layer: &Layer) -> String {
    let mut h = Fnv(FNV_OFFSET);
    for shape in &layer.shapes {
        match shape {
            Shape::Path(p) => {
                h.bytes(if p.closed { b"P" } else { b"p" });
                h.int(i64::try_from(p.nodes.len()).unwrap_or(i64::MAX));
                for n in &p.resolved().nodes {
                    h.bytes(if n.on_curve() { b"1" } else { b"0" });
                    h.int(whole(n.x));
                    h.int(whole(n.y));
                }
            }
            Shape::Component(c) => {
                h.bytes(b"C");
                h.int(i64::try_from(c.glyph.len()).unwrap_or(i64::MAX));
                h.bytes(c.glyph.as_bytes());
                // Transform values to 1/10,000, finer than F2Dot14 and whole-unit offsets.
                for v in c.transform.affine().as_coeffs() {
                    h.int(whole(v * 10_000.0));
                }
            }
            // An image is no outline.
            Shape::Image(_) => {}
            _ => h.bytes(b"?"),
        }
    }
    format!("{:016x}", h.0)
}

/// The layer's imported program and whether it still belongs to the outline.
pub fn imported_program(layer: &Layer) -> ImportedProgram<'_> {
    let data = &layer.info.user_data;
    let Some(text) = data.get(IMPORTED_GLYPH_PROGRAM_KEY).and_then(Value::as_str) else { return ImportedProgram::Absent };
    match data.get(IMPORTED_OUTLINE_KEY).and_then(Value::as_str) {
        Some(stored) if stored.strip_suffix(TURNED).unwrap_or(stored) == outline_fingerprint(layer) => ImportedProgram::Current(text),
        _ => ImportedProgram::Stale,
    }
}

/// Whether the layer's imported program numbers the nodes of its paths turned round
/// ([`Path::turn`]) and not as they are.
pub fn numbers_turned(layer: &Layer) -> bool {
    layer.info.user_data.get(IMPORTED_OUTLINE_KEY).and_then(Value::as_str).is_some_and(|stored| stored.ends_with(TURNED))
}

/// Whether a program stored on `layer` of `font` from now on numbers the nodes of its paths turned
/// round: as the one it replaces, current or not; the first one in an opened TrueType font as that
/// font does.
pub fn new_program_numbers_turned(font: &Font, layer: &Layer) -> bool {
    match imported_program(layer) {
        ImportedProgram::Absent => font.source.truetype_outlines,
        ImportedProgram::Current(_) | ImportedProgram::Stale => numbers_turned(layer),
    }
}

/// Says which way round the layer's imported program, which belongs to the outline as it is now,
/// numbers the nodes ([`numbers_turned`]). A layer without a program stays as it is.
pub fn set_numbers_turned(layer: &mut Layer, turned: bool) {
    if layer.info.user_data.get(IMPORTED_GLYPH_PROGRAM_KEY).is_none() {
        return;
    }
    let stored = format!("{}{}", outline_fingerprint(layer), if turned { TURNED } else { "" });
    layer.info.user_data.0.insert(IMPORTED_OUTLINE_KEY, Value::String(Str::new(stored)));
}

/// Turns every path of the layer round ([`Path::turn`]). An imported program that belongs to the
/// outline goes on numbering the points it did; one that does not is still left out.
pub fn turn_layer(layer: &mut Layer) {
    let turned = matches!(imported_program(layer), ImportedProgram::Current(_)).then(|| !numbers_turned(layer));
    for shape in &mut layer.shapes {
        if let Shape::Path(p) = shape {
            p.turn();
        }
    }
    if let Some(turned) = turned {
        set_numbers_turned(layer, turned);
    }
}

/// `path` with its nodes in the order a program numbers them.
pub fn numbered(path: &Path, turned: bool) -> Cow<'_, Path> {
    if !turned {
        return Cow::Borrowed(path);
    }
    let mut p = path.clone();
    p.turn();
    Cow::Owned(p)
}

/// Stores `assembly` as the layer's imported program, for the outline the layer has now, its nodes
/// numbered as they are.
pub fn set_imported_program(layer: &mut Layer, assembly: String) {
    let fingerprint = outline_fingerprint(layer);
    let data = &mut layer.info.user_data.0;
    data.insert(IMPORTED_GLYPH_PROGRAM_KEY, Value::String(Str::new(assembly)));
    data.insert(IMPORTED_OUTLINE_KEY, Value::String(Str::new(fingerprint)));
}

/// Removes the layer's imported program and its fingerprint; whether there was anything to remove.
pub fn remove_imported_program(layer: &mut Layer) -> bool {
    let data = &mut layer.info.user_data.0;
    let mut removed = false;
    for key in [IMPORTED_GLYPH_PROGRAM_KEY, IMPORTED_OUTLINE_KEY] {
        while let Some(i) = data.entries.iter().position(|(k, _)| k.as_str() == key) {
            data.remove_at(i);
            removed = true;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Component, Node, NodeKind, Transform};

    use super::*;

    fn layer() -> Layer {
        let mut l = Layer::new("m01", 500.0);
        let n = |x, y, k| Node::new(x, y, k);
        l.shapes.push(Shape::Path(Path::new(
            true,
            vec![n(0.0, 0.0, NodeKind::Line), n(100.0, 0.0, NodeKind::Line), n(150.0, 50.0, NodeKind::OffCurve), n(100.0, 100.0, NodeKind::QCurve)],
        )));
        l
    }

    #[test]
    fn a_program_belongs_to_the_outline_it_was_stored_with() {
        let mut l = layer();
        assert_eq!(imported_program(&l), ImportedProgram::Absent);
        set_imported_program(&mut l, "SVTCA[0]".into());
        assert_eq!(imported_program(&l), ImportedProgram::Current("SVTCA[0]"));

        // A move below half a unit keeps the exported points, so the program still applies.
        let mut nudged = l.clone();
        let Shape::Path(p) = &mut nudged.shapes[0] else { panic!() };
        p.nodes[1].x += 0.2;
        assert_eq!(imported_program(&nudged), ImportedProgram::Current("SVTCA[0]"));

        for change in 0..3 {
            let mut edited = l.clone();
            match change {
                0 => {
                    let Shape::Path(p) = &mut edited.shapes[0] else { panic!() };
                    p.nodes[1].x += 1.0;
                }
                1 => {
                    let Shape::Path(p) = &mut edited.shapes[0] else { panic!() };
                    p.nodes.rotate_left(1);
                }
                _ => edited.shapes.push(Shape::Component(Component {
                    id: Default::default(),
                    glyph: "a".into(),
                    transform: Transform::Matrix([1.0, 0.0, 0.0, 1.0, 10.0, 0.0]),
                    info: Default::default(),
                    extra: Default::default(),
                })),
            }
            assert_eq!(imported_program(&edited), ImportedProgram::Stale, "change {change}");
        }

        assert!(remove_imported_program(&mut l));
        assert_eq!(imported_program(&l), ImportedProgram::Absent);
        assert!(l.info.user_data.is_empty());
        assert!(!remove_imported_program(&mut l));
    }

    #[test]
    fn a_turned_layer_keeps_its_program_and_turns_back_exactly() {
        let n = |x, y, k| Node::new(x, y, k);
        let (off, line, quad) = (NodeKind::OffCurve, NodeKind::Line, NodeKind::QCurve);
        let mut l = layer();
        // One that starts off-curve, and one without an on-curve node.
        l.shapes.push(Shape::Path(Path::new(
            true,
            vec![n(0.0, 300.0, off), n(0.0, 0.0, quad), n(200.0, 0.0, line), n(200.0, 400.0, off), n(100.0, 700.0, off), n(0.0, 600.0, quad)],
        )));
        l.shapes.push(Shape::Path(Path::new(true, vec![n(0.0, 0.0, off), n(50.0, 0.0, off), n(60.0, 70.0, off)])));
        set_imported_program(&mut l, "SVTCA[0]".into());
        let before = l.clone();
        turn_layer(&mut l);
        let nodes = |l: &Layer, i: usize| -> Vec<(f64, f64, NodeKind)> {
            let Shape::Path(p) = &l.shapes[i] else { panic!() };
            p.nodes.iter().map(|n| (n.x, n.y, n.kind)).collect()
        };
        assert_eq!(nodes(&l, 0), [(0.0, 0.0, line), (100.0, 100.0, line), (150.0, 50.0, off), (100.0, 0.0, quad)]);
        assert_eq!(
            nodes(&l, 1),
            [(0.0, 300.0, off), (0.0, 600.0, quad), (100.0, 700.0, off), (200.0, 400.0, off), (200.0, 0.0, quad), (0.0, 0.0, line)]
        );
        assert_eq!(nodes(&l, 2), [(60.0, 70.0, off), (50.0, 0.0, off), (0.0, 0.0, off)]);
        assert_eq!((imported_program(&l), numbers_turned(&l)), (ImportedProgram::Current("SVTCA[0]"), true));

        // Reversed by hand, the outline is no longer the program's, though its nodes are in the font's order again.
        let mut reversed = l.clone();
        for s in &mut reversed.shapes {
            let Shape::Path(p) = s else { panic!() };
            p.turn();
        }
        assert_eq!(imported_program(&reversed), ImportedProgram::Stale);

        turn_layer(&mut l);
        assert_eq!(l, before);
    }

    #[test]
    fn the_fingerprint_is_stable() {
        // Stored in saved files: a change here strands every imported program.
        assert_eq!(outline_fingerprint(&Layer::new("m01", 0.0)), format!("{FNV_OFFSET:016x}"));
        assert_eq!(outline_fingerprint(&layer()), outline_fingerprint(&layer()));
    }
}
