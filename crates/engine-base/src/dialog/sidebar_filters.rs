//! Part of `dialog::sidebar_filters`: what more than one area uses of it.

/// Most numbered names tried for a new filter.
const MAX_FILTERS: usize = 1024;

/// `base`, or `base 2`, `base 3`…: the first of them not in `taken`.
pub fn unique_name(taken: &[String], base: &str) -> String {
    (1..=MAX_FILTERS + 1)
        .map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") })
        .find(|n| !taken.contains(n))
        .unwrap_or_else(|| base.to_string())
}
