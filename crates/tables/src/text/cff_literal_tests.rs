//! The CFF literal view on tables whose font dicts, subroutines and hint masks ask for far more
//! work than their size suggests.

use super::cff_literal::dump;
use super::*;

/// A CFF INDEX with 4-byte offsets.
fn index(cff2: bool, items: &[Vec<u8>]) -> Vec<u8> {
    let count = items.len() as u32;
    let mut out = if cff2 { count.to_be_bytes().to_vec() } else { (count as u16).to_be_bytes().to_vec() };
    out.push(4);
    let mut at = 1u32;
    out.extend(at.to_be_bytes());
    for it in items {
        at += it.len() as u32;
        out.extend(at.to_be_bytes());
    }
    for it in items {
        out.extend(it);
    }
    out
}

fn int(v: usize) -> Vec<u8> {
    [vec![29], (v as u32).to_be_bytes().to_vec()].concat()
}

/// A CID-keyed CFF table with one glyph. Every one of its `fds` font dicts names the same Private
/// DICT, `private`, which `subrs` (the bytes of an INDEX) follows.
fn shared_private(glyph: Vec<u8>, private: &[u8], subrs: &[u8], fds: usize) -> Vec<u8> {
    let head = |charstrings: usize, fd_array: usize| {
        let top = [vec![139, 139, 139, 12, 30], int(charstrings), vec![17], int(fd_array), vec![12, 36]].concat();
        [vec![1, 0, 4, 4], index(false, &[b"T".to_vec()]), index(false, &[top]), vec![0, 0, 0, 0]].concat()
    };
    let charstrings = index(false, &[glyph]);
    let private_at = head(0, 0).len();
    let charstrings_at = private_at + private.len() + subrs.len();
    let fd = [int(private.len()), int(private_at), vec![18]].concat();
    let mut d = head(charstrings_at, charstrings_at + charstrings.len());
    d.extend(private);
    d.extend(subrs);
    d.extend(charstrings);
    d.extend(index(false, &vec![fd; fds]));
    d
}

#[test]
fn long_hint_masks_are_skipped_while_stems_are_counted() {
    // 5000 calls to a subroutine of 500 stem coordinates make each hint mask 156,250 bytes long;
    // 2000 calls then run a subroutine that is one such mask.
    let stems = [vec![139u8; 500], vec![18]].concat();
    let mask = [vec![19u8], vec![0; 156_250]].concat();
    let glyph = [[32u8, 10].repeat(5000), [33u8, 10].repeat(2000), vec![14]].concat();
    // The Private DICT is `2 Subrs`: the INDEX follows it.
    let d = shared_private(glyph, &[141, 19], &index(false, &[stems, mask]), 1);
    let started = std::time::Instant::now();
    let text = dump(&d, 0, "c", CffLevel::Values, true, None).unwrap();
    assert_eq!(text.matches("-106 callsubr").count(), 2000);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn font_dicts_that_share_large_data_are_refused() {
    let empty_subrs = [65_000u16.to_be_bytes().to_vec(), vec![1], vec![1; 65_001]].concat();
    let few = shared_private(vec![14], &[141, 19], &empty_subrs, 2);
    assert!(dump(&few, 0, "h", CffLevel::Values, true, None).unwrap().starts_with("### Header"));
    let subrs = shared_private(vec![14], &[141, 19], &empty_subrs, 40);
    let shared = dump(&subrs, 0, "h", CffLevel::Values, true, None);
    assert!(matches!(shared, Err(TablesError::TooLarge { .. })), "{shared:?}");
    let private = shared_private(vec![14], &vec![0u8; 1 << 20], &[], 20);
    let shared = dump(&private, 0, "h", CffLevel::Values, true, None);
    assert!(matches!(shared, Err(TablesError::TooLarge { .. })), "{shared:?}");
}

#[test]
fn private_dicts_shared_by_font_dicts_are_counted_once_per_font_dict() {
    let table = |fds| {
        let mut font = crate::SfntFont::new(crate::Flavour::Cff);
        font.insert(*b"CFF ", shared_private(vec![14], &vec![0u8; 1 << 20], &[], fds));
        font
    };
    assert!(super::txdump::font_dict(&table(2)).unwrap().contains("## FontDict[1]"));
    let dumped = super::txdump::font_dict(&table(20));
    assert!(matches!(dumped, Err(TablesError::TooLarge { .. })), "{dumped:?}");
}

/// A CFF2 glyph may leave the operands of `blend` and `vsindex` on the stack and call a
/// subroutine that starts with the operator.
#[test]
fn subroutines_that_take_blend_operands_from_their_caller_are_listed() {
    let subrs = index(true, &[vec![16, 5], vec![15, 11]]);
    let glyph = vec![139, 33, 29, 139, 139, 21, 149, 159, 140, 140, 140, 140, 141, 32, 29];
    let top_len = 12;
    // The VarStore is one item variation data of two regions, and no region list.
    let store = [vec![0u8, 22, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 12], vec![0, 0, 0, 0, 0, 2, 0, 0, 0, 1]].concat();
    let store_at = 5 + top_len + subrs.len();
    let top = [int(store_at + store.len()), vec![17], int(store_at), vec![24]].concat();
    assert_eq!(top.len(), top_len);
    let d = [vec![2, 0, 5, 0, top_len as u8], top, subrs, store, index(true, &[glyph])].concat();
    let text = dump(&d, 0, "g", CffLevel::Values, true, None).unwrap();
    assert!(text.contains("[-107]={\n  blend\n  rlineto\n}\n[-106]={\n  vsindex\n  return\n}\n"), "{text}");
}
