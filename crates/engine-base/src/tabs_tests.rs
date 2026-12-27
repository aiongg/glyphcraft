use crate::tabs::{MAX_CLOSED_TABS, TabError, TabSet};

fn three() -> (TabSet<&'static str>, [u64; 3]) {
    let mut t = TabSet::new();
    let a = t.open("a").unwrap();
    let b = t.open("b").unwrap();
    let c = t.open("c").unwrap();
    (t, [a, b, c])
}
