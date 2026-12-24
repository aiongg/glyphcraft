//! Behaviour of the window with places.
#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn every_place_has_its_own_id_and_key() {
    for (i, a) in PLACES.iter().enumerate() {
        for b in PLACES.iter().skip(i + 1) {
            assert_ne!(a.id, b.id);
            assert!(a.key.is_none() || a.key != b.key, "{} and {}", a.id, b.id);
        }
        assert!(def(a.id).is_some());
    }
}
