//! A save in another format version says what is different in the file it writes.

use std::cell::Cell;

use super::as_read::replaced;
use super::*;

/// The lines for `text` saved in version `to` after `edit`.
fn lines(text: &str, to: u32, edit: impl Fn(&mut Font)) -> Vec<String> {
    let mut font = read(text).unwrap();
    edit(&mut font);
    font.source.set_glyphs_version(to);
    let (font, _) = crate::in_written_version(&font);
    crate::read_back_losses(&font, &|| false).unwrap()
}

/// The lines of what reads back differently, without those of what the version has no key for.
fn different(mut lines: Vec<String>) -> Vec<String> {
    lines.retain(|l| l.contains(": different when "));
    lines
}

pub(super) fn v4(text: &str) -> String {
    replaced(&replaced(text, ".formatVersion = 3;", ".formatVersion = 4;"), "familyName = \"Test Sans\";\n", "")
}

/// A value after the last one, of a font as read from a file.
macro_rules! one_more {
    ($values:expr, $value:expr) => {{
        let values = &mut $values;
        *values = Keyed::as_read(values.values().cloned().chain([$value]).collect());
    }};
}
pub(super) use one_more;

#[test]
fn a_font_every_version_can_say_reads_back_without_a_difference() {
    let design = v3_design();
    let cases = [(2, V2.to_string()), (3, V3.to_string()), (3, design.clone()), (4, v4(V3)), (4, v4(&design))];
    for (from, text) in &cases {
        for to in [2, 3, 4] {
            // The design fixture has a hidden instance and a variable one, which version 2 has no keys for.
            let instances = |l: &String| l.contains("version 2 files have no place for this") && l.contains("(instance `");
            let mut found = lines(text, to, |_| {});
            assert_eq!(found.iter().filter(|l| instances(l)).count(), if to == 2 && text.contains("type = variable;") { 2 } else { 0 }, "{found:?}");
            found.retain(|l| !instances(l));
            assert_eq!(found, Vec::<String>::new(), "from {from} to {to}: {text}");
        }
    }
}

#[test]
fn a_value_the_version_drops_is_named_with_what_it_belongs_to() {
    type Edit = fn(&mut Font);
    let master = |f: &mut Font, edit: fn(&mut Master)| edit(&mut Arc::make_mut(&mut f.masters)[0]);
    // (the version written, what no definition is for, the kind the line starts with)
    let cases: [(u32, Edit, &str); 4] = [
        (2, |f| one_more!(Arc::make_mut(&mut f.masters)[0].stem_values, 7.0), "stems"),
        (2, |f| one_more!(Arc::make_mut(&mut f.masters)[0].number_values, 7.0), "numbers"),
        (2, |f| one_more!(Arc::make_mut(&mut f.masters)[0].location, 7.0), "axis values"),
        (2, |f| one_more!(Arc::make_mut(&mut f.masters)[0].metric_values, glyphcraft_model::MetricValue { pos: 7.0, over: 0.0 }), "metrics"),
    ];
    for (to, edit, what) in cases {
        let expected = format!("{what}: different when the version {to} file is opened (master `Regular`)");
        assert_eq!(different(lines(&v3_design(), to, edit)), [expected]);
        // The same version has nothing to compare; later ones write the value.
        assert_eq!(lines(&v3_design(), 4, edit), Vec::<String>::new(), "{what}");
    }
    // A master without a name is named by its id.
    let unnamed = different(lines(&v3_design(), 2, |f| {
        master(f, |m| {
            m.name.clear();
            one_more!(m.number_values, 7.0);
        });
    }));
    assert_eq!(unnamed, ["numbers: different when the version 2 file is opened (master `m01`)"]);
}

#[test]
fn many_glyphs_give_one_line_and_the_check_can_be_stopped() {
    let mut font = read(V3).unwrap();
    let mut glyph = (**font.glyphs.iter().next().unwrap()).clone();
    // A component before a path, which version 2 writes after it.
    glyph.layers[0].shapes.reverse();
    let glyphs = (0..1000).map(|i| {
        let mut g = glyph.clone();
        g.name = format!("g{i}");
        g.unicodes.clear();
        Arc::new(g)
    });
    font.glyphs = GlyphTable::from_glyphs(glyphs.collect());
    font.source.set_glyphs_version(2);
    let (font, _) = crate::in_written_version(&font);
    let asked = Cell::new(0);
    let ask = |limit: usize| {
        asked.set(0);
        crate::read_back_losses(&font, &|| {
            asked.set(asked.get() + 1);
            asked.get() > limit
        })
    };
    let all = ask(usize::MAX).unwrap();
    assert_eq!(
        all,
        ["the order of paths and components: different when the version 2 file is opened (glyphs `g0`, `g1`, `g2`, `g3`, `g4` and 995 more)"]
    );
    let times = asked.get();
    assert!(times > 2, "asked between the parts");
    for limit in [0, 1, times - 1] {
        assert_eq!(ask(limit), Err(crate::NoComparison::Stopped));
    }
}
