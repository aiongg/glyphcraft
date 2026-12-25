//! What writing a file holds in memory. A test binary of its own: the peak is that of the whole process.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Result, Write};

use glyphcraft_model::{Font, Glyph, GlyphTable, Layer, Node, NodeKind, Path, Shape};

/// A line of `/proc/self/status`, in bytes.
fn status(key: &str) -> u64 {
    let text = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = text.lines().find_map(|l| l.strip_prefix(key)).unwrap();
    line.trim().trim_end_matches("kB").trim().parse::<u64>().unwrap() * 1024
}

struct Nowhere;

impl Write for Nowhere {
    fn write(&mut self, data: &[u8]) -> Result<usize> {
        Ok(data.len())
    }
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// The font as one tree would take some ten times the size of the file, and its text the size again.
#[test]
fn a_file_is_written_in_less_memory_than_it_has_bytes() {
    let mut font = Font::new("Many");
    let master = font.masters.first().unwrap().id.clone();
    let glyphs = (0..6_000u32).map(|g| {
        let node = |n: u32| Node::new(f64::from(g * 7 + n * 13 % 997), f64::from(n * 31 % 991) + 0.5, NodeKind::Line);
        let mut layer = Layer::new(master.clone(), 500.0);
        layer.shapes = (0..4).map(|c| Shape::Path(Path::new(true, (0..30).map(|n| node(c * 30 + n)).collect()))).collect();
        let mut glyph = Glyph::new(format!("g{g}"));
        glyph.layers = vec![layer];
        std::sync::Arc::new(glyph)
    });
    font.glyphs = GlyphTable::from_glyphs(glyphs.collect());
    for compressed in [false, true] {
        font.source.compressed = compressed;
        // Sets the peak back to what is in use now.
        std::fs::write("/proc/self/clear_refs", "5").unwrap();
        let before = status("VmRSS:");
        let written = glyphcraft_format::write_to(&font, &mut Nowhere).unwrap();
        let more = status("VmHWM:").saturating_sub(before);
        let text = 6_000 * 120 * 54;
        assert!(compressed || written > text, "{written}");
        assert!(more < text, "{} MB more for a file of {} MB, compressed: {compressed}", more >> 20, written >> 20);
    }
}
