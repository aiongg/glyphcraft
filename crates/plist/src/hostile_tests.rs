//! Truncated, corrupted and oversized property lists: every reader returns `Ok` or an error with
//! a position, never panics, and refuses nesting past [`MAX_DEPTH`] without overflowing the stack.

use crate::{Error, MAX_DEPTH, Num, Value, openstep, xmlplist};

/// A source in the shape the reference's format version 3 writes: masters, a glyph with a
/// component and anchors, kerning and feature code.
const GLYPHS: &str = r#"{
.appVersion = "3260";
.formatVersion = 3;
familyName = "Hostile Sans";
fontMaster = (
{
id = m01;
name = Light;
axesValues = (
100
);
},
{
id = m02;
name = "Bold \"Heavy\"";
axesValues = (
900
);
}
);
glyphs = (
{
glyphname = Aacute;
unicode = 193;
layers = (
{
layerId = m01;
anchors = (
{
name = top;
pos = (300,720);
}
);
shapes = (
{
ref = A;
},
{
pos = (120,40);
ref = acutecomb;
}
);
width = 600;
}
);
}
);
features = (
{
tag = kern;
code = "pos A V -40;\012sub a by a.alt; # \U00e9";
}
);
kerningLTR = {
m01 = {
A = {
V = -40;
};
};
};
userData = {
blob = <0aff 10>;
note = "\UD83D\UDE00";
};
}
"#;

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>public.glyphOrder</key>
  <array>
    <string>A</string>
    <string>&amp;&#x41;&#65;</string>
  </array>
  <key>com.example.real</key>
  <real>1.5</real>
  <key>com.example.int</key>
  <integer>-3</integer>
  <key>com.example.flag</key>
  <true/>
  <key>com.example.data</key>
  <data>CqA=</data>
  <key>com.example.date</key>
  <date>2026-10-08T12:00:00Z</date>
</dict>
</plist>
"#;

fn placed(e: &Error, text: &str) {
    let lines = text.lines().count() + 1;
    assert!(e.line >= 1 && e.line <= lines && e.column >= 1, "{e} in {} bytes", text.len());
    assert!(!e.message.is_empty());
}

fn open(text: &str) {
    if let Err(e) = openstep::parse(text) {
        placed(&e, text);
    }
}

fn xml(text: &str) {
    if let Err(e) = xmlplist::parse(text) {
        placed(&e, text);
    }
}

/// Every prefix that ends on a character boundary, and each character at every 7th position
/// replaced by each of `junk`.
fn sweep(text: &str, junk: &[char], read: fn(&str)) {
    for (i, _) in text.char_indices() {
        if let Some(prefix) = text.get(..i) {
            read(prefix);
        }
    }
    let chars: Vec<char> = text.chars().collect();
    for i in (0..chars.len()).step_by(7) {
        for &j in junk {
            let mut c = chars.clone();
            if let Some(slot) = c.get_mut(i) {
                *slot = j;
            }
            read(&c.into_iter().collect::<String>());
        }
    }
}

/// Runs `f` on a thread with the stack the app's main thread has, so a nesting limit that is
/// too deep for it shows as a failure rather than as a test-harness crash.
fn on_big_stack(f: impl FnOnce() + Send + 'static) {
    let worker = std::thread::Builder::new().stack_size(8 << 20).spawn(f).unwrap();
    worker.join().unwrap();
}

#[test]
fn the_sample_sources_parse() {
    let doc = openstep::parse(GLYPHS).unwrap();
    assert!(matches!(doc.root, Value::Dict(_)));
    let doc = xmlplist::parse(XML).unwrap();
    assert!(matches!(doc.root, Value::Dict(_)));
}

#[test]
fn a_truncated_or_corrupted_openstep_source_fails_cleanly() {
    sweep(GLYPHS, &['"', '\\', '(', '{', ';', '\u{0}'], open);
}

#[test]
fn a_truncated_or_corrupted_xml_plist_fails_cleanly() {
    sweep(XML, &['<', '>', '&', '"', '/', '\u{0}'], xml);
}

#[test]
fn nesting_past_the_limit_is_an_error_not_a_stack_overflow() {
    on_big_stack(|| {
        let n = MAX_DEPTH + 44;
        let arrays = "(".repeat(n) + &")".repeat(n);
        assert!(openstep::parse(&arrays).unwrap_err().message.contains("nested"));
        let dicts = "{a=".repeat(n) + "1" + &";}".repeat(n);
        assert!(openstep::parse(&dicts).unwrap_err().message.contains("nested"));
        // Unclosed: the limit is reached before the end of the input is.
        assert!(openstep::parse(&"{a=".repeat(n)).unwrap_err().message.contains("nested"));
        let deep = format!("<plist>{}{}</plist>", "<array>".repeat(n), "</array>".repeat(n));
        let e = xmlplist::parse(&deep).unwrap_err();
        assert!(e.message.contains("deeper"), "{e}");
    });
}

#[test]
fn nesting_just_inside_the_limit_parses() {
    on_big_stack(|| {
        let n = MAX_DEPTH - 1;
        assert!(openstep::parse(&("{a=".repeat(n) + "1" + &";}".repeat(n))).is_ok());
        // `<plist>` and the value reader's own level count take a few levels of the XML tree.
        let n = MAX_DEPTH - 8;
        let deep = format!("<plist>{}{}</plist>", "<array>".repeat(n), "</array>".repeat(n));
        assert!(xmlplist::parse(&deep).is_ok());
    });
}

#[test]
fn ten_megabyte_strings_are_read_or_refused() {
    let big = "a".repeat(10 << 20);
    match openstep::parse(&format!("\"{big}\"")).unwrap() {
        openstep::Document { root: Value::String(s), .. } => assert_eq!(s.as_str().len(), 10 << 20),
        other => panic!("{other:?}"),
    }
    open(&format!("\"{big}"));
    open(&format!("{{a = {big};}}"));
    open(&format!("<{big}>"));
    match xmlplist::parse(&format!("<plist><string>{big}</string></plist>")).unwrap().root {
        Value::String(s) => assert_eq!(s.as_str().len(), 10 << 20),
        other => panic!("{other:?}"),
    }
    xml(&format!("<plist><string>{big}"));
    xml(&format!("<plist><string>&{big};</string></plist>"));
}

#[test]
fn bad_unicode_escapes_become_replacement_characters() {
    let s = |text: &str| match openstep::parse_value(text) {
        Ok(Value::String(s)) => s.as_str().to_string(),
        other => panic!("{text}: {other:?}"),
    };
    assert_eq!(s(r#""\UD800""#), "\u{fffd}", "a lone high surrogate");
    assert_eq!(s(r#""\UDC00""#), "\u{fffd}", "a lone low surrogate");
    assert_eq!(s(r#""\UD800\U0041""#), "\u{fffd}A", "a high surrogate before a non-surrogate");
    assert_eq!(s(r#""\U""#), "\u{fffd}", "no digits");
    assert_eq!(s(r#""\UFFFFF""#), "\u{ffff}F", "four digits at most");
    assert_eq!(s(r#""\777""#), "\u{1ff}", "three octal digits at most");
    assert!(openstep::parse_value(r#""\"#).is_err());
    assert!(openstep::parse_value(r#""\UD800\"#).is_err());
    for text in ["&#x110000;", "&#xD800;", "&#xFFFFFFFFFF;", "&#99999999999;", "&#x;", "&#;", "&;", "&nope;"] {
        xml(&format!("<plist><string>{text}</string></plist>"));
    }
}

#[test]
fn out_of_range_numbers_are_never_infinite() {
    let finite = |v: &Value| match v {
        Value::Number(n) => match n.value() {
            Num::Float(f) => f.is_finite(),
            Num::Int(_) => true,
        },
        _ => true,
    };
    for token in ["1e400", "-0", "nan", "inf", "-inf", "1.0e-400", "99999999999999999999999", "-.", ".", "-"] {
        if let Ok(v) = openstep::parse_value(&format!("({token})")) {
            let Value::Array(a) = &v else { panic!("{token}: {v:?}") };
            assert!(a.items.iter().all(finite), "{token}: {v:?}");
        }
        for tag in ["real", "integer"] {
            if let Ok(d) = xmlplist::parse(&format!("<plist><{tag}>{token}</{tag}></plist>")) {
                assert!(finite(&d.root), "<{tag}>{token}: {:?}", d.root);
            }
        }
    }
    let Ok(Value::Array(a)) = openstep::parse_value("(400000000000000000000000000000)") else { panic!() };
    assert!(a.items.iter().all(finite));
}

#[test]
fn entity_declarations_are_refused() {
    let text =
        "<?xml version=\"1.0\"?>\n<!DOCTYPE plist [<!ENTITY a \"aaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]>\n<plist><string>&b;</string></plist>";
    let e = xmlplist::parse(text).unwrap_err();
    assert!(e.message.contains("entity"), "{e}");
    placed(&e, text);
}
