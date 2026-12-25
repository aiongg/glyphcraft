//! Which one of a list is the same thing once the list changed, for what has no id: a style, an axis, a point of a map.
//!
//! Whoever keeps a choice by its place in a list takes it along with [`followed`] each time the list is read anew. Else the
//! place says another thing after Undo, or once the list has another order.

/// The place in `list` of the one that `is` says, if there is one only.
pub fn only<T>(list: &[T], is: impl Fn(&T) -> bool) -> Option<usize> {
    let mut found = list.iter().enumerate().filter(|(_, one)| is(one)).map(|(i, _)| i);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// Where the one at the place `i` of `before` stands in `now`. In this order: at the same place, where no other one changed and
/// the one there is still `akin` to it, since several steps taken back at once can put another one there; the only equal one;
/// the only one that is `called` as it is. `None` when none of these tells which one it is.
pub fn followed<T: PartialEq>(before: &[T], now: &[T], i: usize, called: impl Fn(&T, &T) -> bool, akin: impl Fn(&T, &T) -> bool) -> Option<usize> {
    let own = before.get(i)?;
    let others_stay = before.len() == now.len() && before.iter().zip(now).enumerate().all(|(nth, (a, b))| nth == i || a == b);
    if others_stay {
        return now.get(i).filter(|one| akin(one, own)).map(|_| i);
    }
    // One that is like another says nothing, in either list.
    let known = |is: &dyn Fn(&T) -> bool| only(before, is).and_then(|_| only(now, is));
    known(&|one| one == own).or_else(|| known(&|one| called(one, own)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_of_a_list_is_followed_only_where_something_tells_which_it_is() {
        // A thing here is its name and a value.
        let list = |all: &[(&'static str, i32)]| all.to_vec();
        let before = list(&[("a", 1), ("b", 2), ("b", 3), ("", 4)]);
        let cases = [
            // It got another value or another name, and nothing else changed. With both it is another one.
            (1, list(&[("a", 1), ("b", 9), ("b", 3), ("", 4)]), Some(1)),
            (1, list(&[("a", 1), ("z", 2), ("b", 3), ("", 4)]), Some(1)),
            (1, list(&[("a", 1), ("z", 9), ("b", 3), ("", 4)]), None),
            // Another order; one before it is new, or gone.
            (0, list(&[("b", 2), ("b", 3), ("", 4), ("a", 1)]), Some(3)),
            (1, list(&[("n", 0), ("a", 1), ("b", 2), ("b", 3), ("", 4)]), Some(2)),
            (3, list(&[("b", 2), ("b", 3), ("", 4)]), Some(2)),
            // It changed with others: its name tells, if there is one and only one has it.
            (0, list(&[("b", 5), ("a", 6), ("b", 7), ("", 8)]), Some(1)),
            (1, list(&[("a", 6), ("b", 5), ("b", 7), ("", 8)]), None),
            (3, list(&[("a", 6), ("b", 5), ("b", 7), ("", 8)]), None),
            // It is gone, and its place is that of another one.
            (0, list(&[("b", 2), ("b", 3), ("", 4)]), None),
            (3, list(&[("a", 1), ("b", 2), ("b", 3)]), None),
            (0, Vec::new(), None),
            (4, before.clone(), None),
        ];
        for (i, now, there) in cases {
            let called = |a: &(&str, i32), b: &(&str, i32)| !a.0.is_empty() && a.0 == b.0;
            assert_eq!(followed(&before, &now, i, called, |a, b| a.0 == b.0 || a.1 == b.1), there, "{i} in {now:?}");
        }
        // Two that are equal can't be told apart once the order is another one.
        let twins = list(&[("a", 1), ("a", 1), ("b", 2)]);
        assert_eq!(followed(&twins, &list(&[("b", 2), ("a", 1), ("a", 1)]), 0, |a, b| a.0 == b.0, |_, _| true), None);
    }
}
