//! The `raw` listings of `EBLC`, `feat`, `META`, `fdsc`, `SING`, `TYP1`, `CID ` and `MMVR` on
//! tables built byte by byte. The expected text follows AFDKO spot's dump functions at level 4.

use super::spot_tests::{font, show, words};
use super::*;

fn eblc_table() -> Vec<u8> {
    let mut d = vec![0, 2, 0, 0, 0, 0, 0, 1];
    d.extend([0, 0, 0, 0x38, 0, 0, 0, 20, 0, 0, 0, 1, 0, 0, 0, 0]);
    d.extend([12, 0xFC, 10, 1, 0, 0, 0, 1, 12, 0xFC, 0, 0]);
    d.extend([0; 12]);
    d.extend([0, 1, 0, 3, 16, 16, 1, 1]);
    d
}

#[test]
fn eblc_lists_each_bitmap_size_table() {
    let zeros = "\tascender     =0\n\tdescender    =0\n\twidthMax     =0\n\tcaretNumer   =0\n\tcaretDenom   =0\n\tcaretOffset  =0\n\
                 \tminOriginSB  =0\n\tminAdvanceSB =0\n\tmaxBeforeBL  =0\n\tminAfterBL   =0\n";
    let expected = format!(
        "### [EBLC] (00000000)\nVersion     =2.0 (00020000)\nnumSizes     =1\n--- bitmapSizeTable[0]\n\
         indexSubTableArrayOffset (00000038)\nindexSubTableArraySize =20\nnumberofIndexSubTables =1\ncolorRef =0\n\
         \x20 HorizontalLineMetrics:\n\
         \tascender     =12\n\tdescender    =-4\n\twidthMax     =10\n\tcaretNumer   =1\n\tcaretDenom   =0\n\tcaretOffset  =0\n\
         \tminOriginSB  =0\n\tminAdvanceSB =1\n\tmaxBeforeBL  =12\n\tminAfterBL   =-4\n\
         \x20 VerticalLineMetrics:\n{zeros}\
         startGlyphIndex =1\nendGlyphIndex   =3\nppemX           =16\nppemY           =16\nbitDepth        =1\nflags           =HORIZONTAL\n"
    );
    assert_eq!(show(&font(*b"EBLC", eblc_table()), *b"EBLC", "raw", 0), expected);
    // spot lists bloc with the same code, under the EBLC header.
    assert_eq!(show(&font(*b"bloc", eblc_table()), *b"bloc", "raw", 0), expected);
}

#[test]
fn feat_lists_feature_names_and_settings_in_stored_order() {
    let mut d = words(&[1, 0, 2, 0, 0, 0]);
    d.extend(words(&[1, 2, 0, 36, 0x8000, 256]));
    d.extend(words(&[37, 0, 0, 44, 0, 259]));
    d.extend(words(&[0, 257, 1, 258]));
    assert_eq!(
        show(&font(*b"feat", d), *b"feat", "raw", 0),
        "### [feat] (00000000)\nversion  =1.0 (00010000)\nnNames   =2\nnSets    =0\nsetOffset=00000000\n\
         --- featureNames[index]={feature,nSettings,settingOffset,featureFlags,nameId}\n\
         [ 0]={ 1, 2,00000024,8000,256}\n[ 1]={37, 0,0000002c,0000,259}\n\
         --- setting[feature+setting]={setting,nameId}\n[0+0]={0,257} [0+1]={1,258} \n\n"
    );
}

#[test]
fn meta_lists_records_and_escapes_unprintable_bytes() {
    let mut d = words(&[1, 0, 1, 0, 0, 40100, 0, 1]);
    d.extend(words(&[2, 1, 22]));
    d.extend(words(&[5, 4, 28]));
    d.extend(b"Ab\x01c");
    assert_eq!(
        show(&font(*b"META", d), *b"META", "raw", 0),
        "### [META] (00000000)\ntableVersionMajor      =1\ntableVersionMinor      =0\nmetaEntriesVersionMajor=1\n\
         metaEntriesVersionMinor=0\nunicodeVersion         =4.1.0 (40100) (0x00009ca4)\nmetaFlags              =0000\n\
         nMetaRecs              =1\n--- Record (0)\nglyphID    =2\nnMetaEntry =1\nhdrOffset  =22\n\
         String #000 <FoundryName>\tID=  5 Len=  4 \t<Ab\\01c>\n"
    );
}

#[test]
fn fdsc_sing_and_the_obsolete_adobe_tables_list_their_fields() {
    let mut d = words(&[1, 0, 0, 1]);
    d.extend(b"wght");
    d.extend(words(&[1, 0x8000]));
    let text = show(&font(*b"fdsc", d), *b"fdsc", "raw", 0);
    assert_eq!(
        text,
        "### [fdsc] (00000000)\nversion     =1.0 (00010000)\nnDescriptors=1\n--- descriptor[index]={tag,value}\n[0]={wght,1.500 (00018000)}\n"
    );

    let mut d = words(&[1, 1, 3, 0, 1, 1000, 1000, 880]);
    let mut name = b"Glyphlet".to_vec();
    name.resize(28, 0);
    d.extend(name);
    d.extend(0u8..16);
    d.push(5);
    d.extend(b"uni4E");
    let text = show(&font(*b"SING", d), *b"SING", "raw", 0);
    assert!(text.starts_with("### [SING] (00000000)\ntableVersionMajor =1\ntableVersionMinor =1\nglyphletVersion   =3\n"), "{text}");
    assert!(text.contains("\nvertOrigin        =880\nuniqueName        =<Glyphlet>\n"), "{text}");
    assert!(text.contains("\nMD5 signature of META table = {00,01,02,03,04,05,06,07,08,09,0A,0B,0C,0D,0E,0F}\n"), "{text}");
    assert!(text.ends_with("\nnameLength        =5\nbaseGlyphName     =<uni4E>\n"), "{text}");

    let d = words(&[1, 0, 0x10, 5, 0, 100, 0, 60, 0, 40, 0, 900]);
    let text = show(&font(*b"TYP1", d.clone()), *b"TYP1", "raw", 0);
    assert_eq!(
        text,
        "### [TYP1] (00000000)\nVersion      =1.0 (00010000)\nFlags        =0010\nGlyphCount   =5\nTotalLength  =00000064\n\
         AsciiLength  =0000003c\nBinaryLength =00000028\nSubrMaxLength=00000384\n"
    );
    let text = show(&font(*b"CID ", d), *b"CID ", "raw", 0);
    assert!(text.starts_with("### [CID ] (00000000)\nVersion     =1.0 (00010000)\n"), "{text}");
    assert!(text.ends_with("\nBinaryLength=00000028\nFDCount     =0\n"), "{text}");

    let mut d = words(&[1, 0, 0, 1]);
    d.extend(b"wght");
    d.extend(words(&[400, 2]));
    let text = show(&font(*b"MMVR", d), *b"MMVR", "raw", 0);
    assert_eq!(
        text,
        "### [MMVR] (00000000)\nVersion  =1.0 (00010000)\nFlags    =0000\nAxisCount=1\n--- axis[0]\nTag    =wght\nDefault=400\nScale  =2\n"
    );
}

#[test]
fn rare_listings_refuse_cut_tables_and_stop_at_the_output_cap() {
    let eblc = eblc_table();
    for cut in [0, 6, 20, 50, 55] {
        assert!(super::spot_raw_rare::eblc(eblc.get(..cut).unwrap(), 0, &mut Out::new()).is_err(), "EBLC cut at {cut}");
    }
    // A count far past the data stops at the data.
    let mut huge = eblc.clone();
    huge[4..8].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(super::spot_raw_rare::eblc(&huge, 0, &mut Out::new()).is_err());
    assert!(matches!(super::spot_raw_rare::eblc(&eblc, 0, &mut Out::with_limit(100)), Err(TablesError::TooLarge { .. })));
    let feat = words(&[1, 0, 3, 0, 0, 0, 1, 2, 0, 0, 0, 0]);
    assert!(super::spot_raw_rare::feat(&feat, 0, &mut Out::new()).is_err());
    let meta = words(&[1, 0, 1, 0, 0, 0, 0, 9]);
    assert!(super::spot_raw_rare::meta(&meta, 0, &mut Out::new()).is_err());
    assert!(super::spot_raw_rare::sing(&[0; 40], 0, &mut Out::new()).is_err());
    assert!(super::spot_raw_rare::fdsc(&words(&[1, 0, 0xFFFF, 0xFFFF]), 0, &mut Out::new()).is_err());
    assert!(super::spot_raw_rare::mmvr(&words(&[1, 0, 0, 2, 0, 0]), 0, &mut Out::new()).is_err());
    assert!(super::spot_raw_rare::typ1(&[0; 21], 0, &mut Out::new()).is_err());
}
