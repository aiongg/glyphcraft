//! The `raw` listings of `head`, `hhea`, `vhea`, `maxp`, `post`, `OS/2`, `gasp`, `LTSH`, `hdmx`,
//! `trak` and `fvar` on tables built field by field. The expected text is what AFDKO spot 5.0.1
//! printed (`spot -t TAG`) for a font holding the same table bytes.

use super::*;
use crate::sfnt::Flavour;

fn font(tables: &[(&Tag, &[u8])]) -> SfntFont {
    let mut f = SfntFont::new(Flavour::TrueType);
    for (tag, data) in tables {
        f.insert(**tag, data.to_vec());
    }
    f
}

fn raw(f: &SfntFont, tag: &Tag, offset: u32) -> String {
    super::view(f, &ViewOptions { view: "raw".into(), tables: vec![*tag], table_offsets: vec![(*tag, offset)], ..Default::default() }).unwrap()
}

fn font_a() -> SfntFont {
    font(&[
        (
            b"head",
            &[
                0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x80, 0x00, 0xde, 0xad, 0xbe, 0xef, 0x5f, 0x0f, 0x3c, 0xf5, 0x00, 0x0b, 0x03, 0xe8, 0x00, 0x00,
                0x00, 0x00, 0xe2, 0x1f, 0x0a, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x05, 0x00, 0x01, 0xff, 0xce, 0xff, 0x38, 0x03, 0xe8, 0x03, 0x20,
                0x00, 0x03, 0x00, 0x08, 0x00, 0x02, 0x00, 0x01, 0x00, 0x00,
            ],
        ),
        (
            b"hhea",
            &[
                0x00, 0x01, 0x00, 0x00, 0x03, 0x20, 0xff, 0x38, 0x00, 0x5a, 0xfd, 0xe8, 0xff, 0xec, 0xff, 0xe2, 0x03, 0xb6, 0x00, 0x01, 0x00, 0x00,
                0xff, 0xfd, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03,
            ],
        ),
        (
            b"vhea",
            &[
                0x00, 0x01, 0x10, 0x00, 0x03, 0x20, 0xff, 0x38, 0x00, 0x5a, 0xfd, 0xe8, 0xff, 0xec, 0xff, 0xe2, 0x03, 0xb6, 0x00, 0x01, 0x00, 0x00,
                0xff, 0xfd, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03,
            ],
        ),
        (
            b"maxp",
            &[
                0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x64, 0x00, 0x0a, 0x00, 0x78, 0x00, 0x0c, 0x00, 0x02, 0x00, 0x08, 0x00, 0x10, 0x00, 0x04,
                0x00, 0x40, 0x00, 0xc8, 0x00, 0x06, 0x00, 0x02, 0x00, 0x01,
            ],
        ),
        (
            b"post",
            &[
                0x00, 0x02, 0x00, 0x00, 0xff, 0xf3, 0x80, 0x00, 0xff, 0x9c, 0x00, 0x32, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x05, 0x80, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00, 0x03, 0x00, 0x00, 0x01, 0x02, 0x01, 0x03, 0x03, 0x66, 0x6f, 0x6f,
                0x03, 0x62, 0x2e, 0x63,
            ],
        ),
        (
            b"OS/2",
            &[
                0x00, 0x05, 0x01, 0xf4, 0x02, 0xbc, 0x00, 0x05, 0x00, 0x08, 0x02, 0x8a, 0x02, 0x58, 0x00, 0x00, 0x00, 0x4b, 0x02, 0x8a, 0x02, 0x58,
                0x00, 0x00, 0x01, 0x5e, 0x00, 0x32, 0x01, 0x02, 0x08, 0x05, 0x02, 0x0b, 0x06, 0x04, 0x02, 0x02, 0x02, 0x02, 0x02, 0x04, 0x80, 0x00,
                0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x01, 0x41, 0x62, 0x00, 0x00, 0x00, 0x41, 0x00, 0x20,
                0xfb, 0x02, 0x03, 0x20, 0xff, 0x38, 0x00, 0x5a, 0x03, 0xe8, 0x00, 0xfa, 0x00, 0x00, 0x00, 0x01, 0x80, 0x00, 0x00, 0x00, 0x01, 0xf4,
                0x02, 0xbc, 0x00, 0x20, 0x00, 0x20, 0x00, 0x03, 0x00, 0x00, 0x02, 0xd0,
            ],
        ),
        (b"gasp", &[0x00, 0x01, 0x00, 0x03, 0x00, 0x08, 0x00, 0x02, 0x00, 0x10, 0x00, 0x01, 0xff, 0xff, 0x00, 0x0f]),
        (b"LTSH", &[0x00, 0x00, 0x00, 0x03, 0x01, 0x02, 0xff]),
        (
            b"hdmx",
            &[
                0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x08, 0x0b, 0x06, 0x05, 0x06, 0x06, 0x00, 0x00, 0x00, 0x0c, 0x07, 0x06, 0x07, 0x07, 0x00,
                0x00, 0x00,
            ],
        ),
        (
            b"trak",
            &[
                0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x34, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x00, 0x12, 0x34, 0xff, 0xff,
                0x00, 0x00, 0x01, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x30, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00,
                0xff, 0xfd, 0xff, 0xff, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x80, 0x00, 0x01, 0x02,
                0x00, 0x4c, 0x00, 0x09, 0x00, 0x00, 0x00, 0x12, 0x00, 0x00, 0xff, 0xfb, 0x00, 0x05,
            ],
        ),
        (
            b"fvar",
            &[
                0x00, 0x01, 0x00, 0x00, 0x00, 0x10, 0x00, 0x02, 0x00, 0x02, 0x00, 0x14, 0x00, 0x02, 0x00, 0x0e, 0x77, 0x67, 0x68, 0x74, 0x00, 0x64,
                0x00, 0x00, 0x01, 0x90, 0x00, 0x00, 0x03, 0x84, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x77, 0x64, 0x74, 0x68, 0x00, 0x4b, 0x00, 0x00,
                0x00, 0x64, 0x00, 0x00, 0x00, 0x7d, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x01, 0x02, 0x00, 0x00, 0x01, 0x2c, 0x00, 0x00, 0x00, 0x64,
                0x00, 0x00, 0x01, 0x03, 0x01, 0x04, 0x00, 0x00, 0x03, 0x84, 0x00, 0x00, 0x00, 0x7d, 0x00, 0x00, 0xff, 0xff,
            ],
        ),
    ])
}

fn font_b() -> SfntFont {
    font(&[
        (b"maxp", &[0x00, 0x00, 0x50, 0x00, 0x00, 0x03]),
        (
            b"post",
            &[
                0x00, 0x02, 0x50, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0xff, 0x02,
            ],
        ),
        (
            b"OS/2",
            &[
                0x00, 0x01, 0x01, 0xf4, 0x02, 0xbc, 0x00, 0x05, 0x00, 0x08, 0x02, 0x8a, 0x02, 0x58, 0x00, 0x00, 0x00, 0x4b, 0x02, 0x8a, 0x02, 0x58,
                0x00, 0x00, 0x01, 0x5e, 0x00, 0x32, 0x01, 0x02, 0x05, 0x01, 0x03, 0x00, 0x03, 0x09, 0x05, 0x03, 0x0b, 0x01, 0x02, 0x03, 0x80, 0x00,
                0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x01, 0x41, 0x62, 0x00, 0x00, 0x00, 0x21, 0x00, 0x20,
                0xfb, 0x02, 0x03, 0x20, 0xff, 0x38, 0x00, 0x5a, 0x03, 0xe8, 0x00, 0xfa, 0x00, 0x00, 0x00, 0x01, 0x80, 0x00, 0x00, 0x00,
            ],
        ),
    ])
}

fn font_c() -> SfntFont {
    font(&[
        (
            b"maxp",
            &[
                0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x64, 0x00, 0x0a, 0x00, 0x78, 0x00, 0x0c, 0x00, 0x02, 0x00, 0x08, 0x00, 0x10, 0x00, 0x04,
                0x00, 0x40, 0x00, 0xc8, 0x00, 0x06, 0x00, 0x02, 0x00, 0x01,
            ],
        ),
        (
            b"post",
            &[
                0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x01, 0x00, 0x03,
            ],
        ),
        (
            b"OS/2",
            &[
                0x00, 0x00, 0x01, 0xf4, 0x02, 0xbc, 0x00, 0x05, 0x00, 0x08, 0x02, 0x8a, 0x02, 0x58, 0x00, 0x00, 0x00, 0x4b, 0x02, 0x8a, 0x02, 0x58,
                0x00, 0x00, 0x01, 0x5e, 0x00, 0x32, 0x01, 0x02, 0x06, 0x12, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x41, 0x62, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20,
                0xfb, 0x02, 0x03, 0x20, 0xff, 0x38, 0x00, 0x5a, 0x03, 0xe8, 0x00, 0xfa,
            ],
        ),
    ])
}

fn font_d() -> SfntFont {
    font(&[
        (
            b"maxp",
            &[
                0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x64, 0x00, 0x0a, 0x00, 0x78, 0x00, 0x0c, 0x00, 0x02, 0x00, 0x08, 0x00, 0x10, 0x00, 0x04,
                0x00, 0x40, 0x00, 0xc8, 0x00, 0x06, 0x00, 0x02, 0x00, 0x01,
            ],
        ),
        (
            b"post",
            &[
                0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            ],
        ),
        (
            b"OS/2",
            &[
                0x00, 0x02, 0x01, 0xf4, 0x02, 0xbc, 0x00, 0x05, 0x00, 0x08, 0x02, 0x8a, 0x02, 0x58, 0x00, 0x00, 0x00, 0x4b, 0x02, 0x8a, 0x02, 0x58,
                0x00, 0x00, 0x01, 0x5e, 0x00, 0x32, 0x01, 0x02, 0x0a, 0x07, 0x04, 0x02, 0x05, 0x03, 0x01, 0x04, 0x05, 0x02, 0x03, 0x02, 0x80, 0x00,
                0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x01, 0x41, 0x62, 0x00, 0x00, 0x00, 0x7f, 0x00, 0x20,
                0xfb, 0x02, 0x03, 0x20, 0xff, 0x38, 0x00, 0x5a, 0x03, 0xe8, 0x00, 0xfa, 0x00, 0x00, 0x00, 0x01, 0x80, 0x00, 0x00, 0x00, 0x01, 0xf4,
                0x02, 0xbc, 0x00, 0x20, 0x00, 0x20, 0x00, 0x03,
            ],
        ),
        (
            b"hdmx",
            &[
                0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x08, 0x0b, 0x06, 0x05, 0x06, 0x06, 0x00, 0x00, 0x00, 0x0c, 0x07, 0x06, 0x07, 0x07, 0x00,
                0x00, 0x00,
            ],
        ),
    ])
}

/// `(font, table, offset in the file spot read, expected text)`.
#[allow(clippy::type_complexity)]
fn cases() -> Vec<(SfntFont, &'static Tag, u32, &'static str)> {
    vec![
        (
            font_a(),
            b"head",
            0x1a4,
            "### [head] (000001a4)\nversion           =1.0 (00010000)\nfontRevision      =1.500 (00018000)\ncheckSumAdjustment=deadbeef\nmagicNumber       =5f0f3cf5\nflags             =000b\nunitsPerEm        =1000\ncreated           =0000e21fa80 (Tue Mar 19 09:25:20 2024)\nmodified          =00000501 (Mon Jan 04 19:01:21 1904)\nxMin              =-50\nyMin              =-200\nxMax              =1000\nyMax              =800\nmacStyle          =0003\nlowestRecPPEM     =8\nfontDirectionHint =2\nindexToLocFormat  =1\nglyphDataFormat   =0\n",
        ),
        (
            font_a(),
            b"hhea",
            0x1dc,
            "### [hhea] (000001dc)\nversion               =1.0 (00010000)\nascender              =800\ndescender             =-200\nlineGap               =90\nadvanceWidthMax       =65000\nminLeftSideBearing    =-20\nminRightSideBearing   =-30\nxMaxExtent            =950\ncaretSlopeRise        =1\ncaretSlopeRun         =0\ncaretOffset           =-3\nreserved[0]           =0\nreserved[1]           =0\nreserved[2]           =0\nreserved[3]           =0\nmetricDataFormat      =0\nnumberOfLongHorMetrics=3\n",
        ),
        (
            font_a(),
            b"vhea",
            0x2a0,
            "### [vhea] (000002a0)\nversion               =1.1 (00011000)\nvertTypoAscender      =800\nvertTypoDescender     =-200\nvertTypoLineGap       =90\nadvanceHeightMax      =65000\nminTopSideBearing     =-20\nminBottomSideBearing  =-30\nyMaxExtent            =950\ncaretSlopeRise        =1\ncaretSlopeRun         =0\ncaretOffset           =-3\nreserved[0]           =0\nreserved[1]           =0\nreserved[2]           =0\nreserved[3]           =0\nmetricDataFormat      =0\nnumberOfLongVerMetrics=3\n",
        ),
        (
            font_a(),
            b"maxp",
            0x200,
            "### [maxp] (00000200)\nversion              =1.0 (00010000)\nnumGlyphs            =3\nmaxPoints            =100\nmaxContours          =10\nmaxCompositePoints   =120\nmaxCompositeContours =12\nmaxZones             =2\nmaxTwilightPoints    =8\nmaxStorage           =16\nmaxFunctionDefs      =4\nmaxInstructionDefs   =64\nmaxStackElements     =200\nmaxSizeOfInstructions=6\nmaxComponentElements =2\nmaxComponentDepth    =1\n",
        ),
        (
            font_a(),
            b"post",
            0x220,
            "### [post] (00000220)\nversion           =2.0 (00020000)\nitalicAngle       =-12.500 (fff38000)\nunderlinePosition =-100\nunderlineThickness=50\nisFixedPitch      =0\nminMemType42      =5\nmaxMemType42      =2147483648\nminMemType1       =0\nmaxMemType1       =7\n--- format 2.0\nnumberGlyphs=3\n--- glyphNameIndex[glyphId]=value\n[0]=0 [1]=258 [2]=259 \n--- names[index]={len,<name>}\n[0]={3,<foo>} [1]={3,<b.c>} \n",
        ),
        (
            font_a(),
            b"OS/2",
            0xc4,
            "### [OS/2] (000000c4)\nversion           =5\naverageWidth      =500\nweightClass       =700       (Bold)\nwidthClass        =5         (Medium/Normal (100% of normal))\ntype              =0008\nsubscriptXSize    =650\nsubscriptYSize    =600\nsubscriptXOffset  =0\nsubscriptYOffset  =75\nsuperscriptXSize  =650\nsuperscriptYSize  =600\nsuperscriptXOffset=0\nsuperscriptYOffset=350\nstrikeoutSize     =50\nstrikeoutPosition =258\nfamilyClass       =0805       (class   =Sans Serif\n                               subclass=Neo-grotesque Gothic (e.g., Helvetica))\npanose            =2b64222224 (Family Kind      (2)=Text & Display\n                               Serif Style      (b)=Normal Sans\n                               Weight           (6)=Medium\n                               Proportion       (4)=Even Width\n                               Contrast         (2)=None\n                               Stroke Variation (2)=Gradual/Diagonal\n                               Arm Style        (2)=Straight Arms/Horizontal\n                               Letterform       (2)=Normal/Contact\n                               Midline          (2)=Standard/Trimmed\n                               X-height         (4)=Constant/Large)\nunicodeRange1     =80000003   (Basic Latin\n                               Latin-1 Supplement\n                               General Punctuation)\nunicodeRange2     =00000000\nunicodeRange3     =00000020   (Specials)\nunicodeRange4     =00000001   (Buginese)\nvendor            =Ab\nselection         =0041       (ITALIC\n                               REGULAR)\nfirstChar         =U+0020\nlastChar          =U+FB02\nTypoAscender =800\nTypoDescender=-200\nTypoLineGap  =90\nwindowsAscent     =1000\nwindowsDescent    =250\ncodePageRange1    =00000001   (Latin 1 (1252))\ncodePageRange2    =80000000   (US (437))\nxHeight           =500\ncapHeight         =700\ndefaultChar       =U+0020\nbreakChar         =U+0020\nmaxContext        =3\nusLowerOpticalPointSize    = 0 (TWIPS), 0.00 (pts)\nusUpperOpticalPointSize    = 720 (TWIPS), 36.00 (pts)\n",
        ),
        (
            font_a(),
            b"gasp",
            0x17c,
            "### [gasp] (0000017c)\nversion=1\nnumRanges=3\n--- gaspRange[index]={rangeMaxPPEM,rangeGaspBehavior}\n[0]={8,0002 [DOGRAY]} [1]={16,0001 [GRIDFIT]} [2]={65535,000f } \n",
        ),
        (font_a(), b"LTSH", 0xbc, "### [LTSH] (000000bc)\nversion  =0\nnumGlyphs=3\n--- yPels[index]=value\n[0]=1 [1]=2 [2]=255 \n"),
        (
            font_a(),
            b"hdmx",
            0x18c,
            "### [hdmx->] (0000018c)\nversion   =0\nnRecords  =2\nrecordSize=8\n--- device record[0]\npixelsPerEm=11\nmaxWidth   =6\n--- widths[index]=value\n[0]=5 [1]=6 [2]=6 \n--- device record[1]\npixelsPerEm=12\nmaxWidth   =7\n--- widths[index]=value\n[0]=6 [1]=7 [2]=7 \n",
        ),
        (
            font_a(),
            b"trak",
            0x250,
            "### [trak] (00000250)\nversion    =1.0 (00010000)\nformat     =0\nhorizOffset=000c\nvertOffset =0034\nreserved   =0\n--- horiz\nnTracks   =2\nnSizes    =2\nsizeOffset=00001234\n--- track[index]={level,nameId,offset}\n[0]={-1.000 (ffff0000),256,002c} [1]={0.000 (00000000),257,0030} \n--- size[index]=value\n[0]=12.000 (000c0000) [1]=24.000 (00180000) \n--- value[index]=value\n[0]=-3 [1]=-1 [2]=0 [3]=2 \n--- vert\nnTracks   =1\nnSizes    =2\nsizeOffset=00000000\n--- track[index]={level,nameId,offset}\n[0]={1.500 (00018000),258,004c} \n--- size[index]=value\n[0]=9.000 (00090000) [1]=18.000 (00120000) \n--- value[index]=value\n[0]=-5 [1]=5 \n",
        ),
        (
            font_a(),
            b"fvar",
            0x128,
            "### [fvar] (00000128)\nversion       =1.0 (00010000)\noffsetToData  =0010\ncountSizePairs=2\naxisCount     =2\naxisSize      =20\ninstanceCount =2\ninstanceSize  =14\n--- axis[0]\naxisTag     =wght\nminValue    =100.000 (00640000)\ndefaultValue=400.000 (01900000)\nmaxValue    =900.000 (03840000)\nflags       =0000\nnameId      =256\n--- axis[1]\naxisTag     =wdth\nminValue    =75.000 (004b0000)\ndefaultValue=100.000 (00640000)\nmaxValue    =125.000 (007d0000)\nflags       =0000\nnameId      =257\n--- instance[0]\nnameId=258\nflags= 0000\ncoord[0]=012c0000 (300.000)\ncoord[1]=00640000 (100.000)\npsNameId=259\n--- instance[1]\nnameId=260\nflags= 0000\ncoord[0]=03840000 (900.000)\ncoord[1]=007d0000 (125.000)\n",
        ),
        (font_b(), b"maxp", 0x94, "### [maxp] (00000094)\nversion              =0.5 (00005000)\nnumGlyphs            =3\n"),
        (
            font_b(),
            b"post",
            0x9c,
            "### [post] (0000009c)\nversion           =2.5 (00025000)\nitalicAngle       =0.000 (00000000)\nunderlinePosition =0\nunderlineThickness=0\nisFixedPitch      =0\nminMemType42      =0\nmaxMemType42      =0\nminMemType1       =0\nmaxMemType1       =0\n--- format 2.5\nnumberGlyphs=3\n--- offset[glyphId]=value\n[0]=0 [1]=4294967295 [2]=2 \n",
        ),
        (
            font_b(),
            b"OS/2",
            0x3c,
            "### [OS/2] (0000003c)\nversion           =1\naverageWidth      =500\nweightClass       =700       (Bold)\nwidthClass        =5         (Medium/Normal (100% of normal))\ntype              =0008\nsubscriptXSize    =650\nsubscriptYSize    =600\nsubscriptXOffset  =0\nsubscriptYOffset  =75\nsuperscriptXSize  =650\nsuperscriptYSize  =600\nsuperscriptXOffset=0\nsuperscriptYOffset=350\nstrikeoutSize     =50\nstrikeoutPosition =258\nfamilyClass       =0501       (class   =Slab Serifs\n                               subclass=Monotone (e.g., ITC Lubalin))\npanose            =303953b123 (Family Kind      (3)=Script\n                               Tool Kind        (0)=Any\n                               Weight           (3)=Light\n                               Spacing          (9)=Unknown\n                               Aspect Ratio     (5)=Expanded\n                               Contrast         (3)=Very Low\n                               Topology         (b)=Unknown\n                               Form             (1)=No Fit\n                               Finial           (2)=None / No loops\n                               X-ascent         (3)=Low)\nunicodeRange1     =80000003   (Basic Latin\n                               Latin-1 Supplement\n                               General Punctuation)\nunicodeRange2     =00000000\nunicodeRange3     =00000020   (Specials)\nunicodeRange4     =00000001   (Buginese)\nvendor            =Ab\nselection         =0021       (ITALIC\n                               BOLD)\nfirstChar         =U+0020\nlastChar          =U+FB02\nTypoAscender =800\nTypoDescender=-200\nTypoLineGap  =90\nwindowsAscent     =1000\nwindowsDescent    =250\ncodePageRange1    =00000001   (Latin 1 (1252))\ncodePageRange2    =80000000   (US (437))\n",
        ),
        (
            font_c(),
            b"post",
            0xac,
            "### [post] (000000ac)\nversion           =4.0 (00040000)\nitalicAngle       =0.000 (00000000)\nunderlinePosition =0\nunderlineThickness=0\nisFixedPitch      =0\nminMemType42      =0\nmaxMemType42      =0\nminMemType1       =0\nmaxMemType1       =0\n--- format 4.0\n--- code[glyphId]=code\n[0]=256 [1]=257 [2]=3 \n",
        ),
        (
            font_c(),
            b"OS/2",
            0x3c,
            "### [OS/2] (0000003c)\nversion           =0\naverageWidth      =500\nweightClass       =700       (Bold)\nwidthClass        =5         (Medium/Normal (100% of normal))\ntype              =0008\nsubscriptXSize    =650\nsubscriptYSize    =600\nsubscriptXOffset  =0\nsubscriptYOffset  =75\nsuperscriptXSize  =650\nsuperscriptYSize  =600\nsuperscriptXOffset=0\nsuperscriptYOffset=350\nstrikeoutSize     =50\nstrikeoutPosition =258\nfamilyClass       =0612       (class   =Reserved)\nOTFProof [WARNING]: unknown Family Kind in Panose[0]:7.\nunicodeRange1     =00000000\nunicodeRange2     =00000000\nunicodeRange3     =00000000\nunicodeRange4     =00000000\nvendor            =Ab\nselection         =0000\nfirstChar         =U+0020\nlastChar          =U+FB02\nTypoAscender =800\nTypoDescender=-200\nTypoLineGap  =90\nwindowsAscent     =1000\nwindowsDescent    =250\n",
        ),
        (
            font_d(),
            b"post",
            0xe4,
            "### [post] (000000e4)\nversion           =3.0 (00030000)\nitalicAngle       =0.000 (00000000)\nunderlinePosition =0\nunderlineThickness=0\nisFixedPitch      =0\nminMemType42      =0\nmaxMemType42      =0\nminMemType1       =0\nmaxMemType1       =0\n",
        ),
        (
            font_d(),
            b"OS/2",
            0x4c,
            "### [OS/2] (0000004c)\nversion           =2\naverageWidth      =500\nweightClass       =700       (Bold)\nwidthClass        =5         (Medium/Normal (100% of normal))\ntype              =0008\nsubscriptXSize    =650\nsubscriptYSize    =600\nsubscriptXOffset  =0\nsubscriptYOffset  =75\nsuperscriptXSize  =650\nsuperscriptYSize  =600\nsuperscriptXOffset=0\nsuperscriptYOffset=350\nstrikeoutSize     =50\nstrikeoutPosition =258\nfamilyClass       =0a07       (class   =Scripts\n                               subclass=Formal Unjoined (e.g., Virtuosa))\npanose            =4253145232 (Family Kind      (4)=Decorative\n                               Class            (2)=Non-standard Topology\n                               Weight           (5)=Book\n                               Aspect           (3)=Very Condensed\n                               Contrast         (1)=No Fit\n                               Serif Variant    (4)=Square Cove\n                               Treatment        (5)=Complex Fill\n                               Lining           (2)=None\n                               Topology         (3)=Square\n                               Range of characters (2)=Extended Collection)\nunicodeRange1     =80000003   (Basic Latin\n                               Latin-1 Supplement\n                               General Punctuation)\nunicodeRange2     =00000000\nunicodeRange3     =00000020   (Specials)\nunicodeRange4     =00000001   (Buginese)\nvendor            =Ab\nselection         =007f       (ITALIC\n                               UNDERSCORE\n                               NEGATIVE\n                               OUTLINED\n                               STRIKEOUT\n                               BOLD\n                               REGULAR)\nfirstChar         =U+0020\nlastChar          =U+FB02\nTypoAscender =800\nTypoDescender=-200\nTypoLineGap  =90\nwindowsAscent     =1000\nwindowsDescent    =250\ncodePageRange1    =00000001   (Latin 1 (1252))\ncodePageRange2    =80000000   (US (437))\nxHeight           =500\ncapHeight         =700\ndefaultChar       =U+0020\nbreakChar         =U+0020\nmaxContext        =3\n",
        ),
    ]
}

#[test]
fn raw_listings_print_as_spot_does() {
    for (f, tag, offset, expected) in cases() {
        assert_eq!(raw(&f, tag, offset), expected, "{}", crate::sfnt::tag_str(*tag));
    }
}

#[test]
fn raw_listings_of_cut_tables_fail_with_a_message() {
    for (f, tag, offset, _) in cases() {
        let data = f.get(*tag).unwrap().to_vec();
        for len in 0..data.len() {
            let mut g = f.clone();
            g.insert(*tag, data[..len].to_vec());
            let _ =
                super::view(&g, &ViewOptions { view: "raw".into(), tables: vec![*tag], table_offsets: vec![(*tag, offset)], ..Default::default() });
        }
    }
}
