//! Alignment zones that overlap or lie too close together. The checks of a source and of a font file and the export ask
//! [`close_zones`].

/// Most zones of one master or list that are compared.
pub const MAX_COMPARED_ZONES: usize = 256;

/// A zone as its lower and its upper edge.
pub type Span = (f64, f64);

/// Two zones that lie closer together than they should, the lower first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloseZones {
    pub low: Span,
    pub high: Span,
    /// The distance between them; below 0 where they overlap, 0 where they touch.
    pub gap: f64,
}

impl CloseZones {
    pub fn overlap(&self) -> bool {
        self.gap < 0.0
    }
}

/// The zones given by two edges each, from the lowest up. A zone that is there twice is one zone, as for a master whose
/// ascender and cap height have one position and one overshoot. Edges that aren't finite are left out, and what comes after
/// the first [`MAX_COMPARED_ZONES`].
pub fn zone_spans(edges: impl IntoIterator<Item = (f64, f64)>) -> Vec<Span> {
    let finite = edges.into_iter().filter(|(a, b)| a.is_finite() && b.is_finite());
    let mut spans: Vec<Span> = finite.take(MAX_COMPARED_ZONES).map(|(a, b)| (a.min(b), a.max(b))).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    spans.dedup();
    spans
}

/// Every two of `spans` ([`zone_spans`]) with less than `min_gap` between them.
pub fn close_zones(spans: &[Span], min_gap: f64) -> Vec<CloseZones> {
    let mut out = Vec::new();
    for (i, &low) in spans.iter().enumerate() {
        for &high in spans.iter().skip(i + 1) {
            let gap = high.0 - low.1;
            if gap < min_gap {
                out.push(CloseZones { low, high, gap });
            }
        }
    }
    out
}
