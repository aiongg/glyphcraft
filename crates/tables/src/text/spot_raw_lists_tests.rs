//! The `raw` listings of `cmap`, `hmtx`, `vmtx`, `loca`, `VORG`, `kern` and `BASE` on tables
//! built field by field. The expected text is what AFDKO spot 5.0.1 printed (`spot -ngid -t TAG`,
//! or `-t TAG=3` for VORG) for fonts built with fontTools around the same table bytes.
#![allow(clippy::string_slice)]

use super::spot_tests::{NAMES, apple_format0, apple_format3, base_table, kern_table, ms_format0, ms_format2, show, words};
use super::*;
use crate::sfnt::Flavour;
use write_fonts::dump_table;
use write_fonts::tables::maxp::Maxp;
use write_fonts::tables::post::Post;

fn longs(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

fn font(tables: &[(Tag, Vec<u8>)]) -> SfntFont {
    let mut f = SfntFont::new(Flavour::TrueType);
    f.insert(*b"maxp", dump_table(&Maxp::new(NAMES.len() as u16)).unwrap());
    f.insert(*b"post", dump_table(&Post::new_v2(NAMES.iter().copied())).unwrap());
    for (tag, data) in tables {
        f.insert(*tag, data.clone());
    }
    f
}

/// A `head` table with only the units per em and the `loca` format set.
fn head(loca_format: u16) -> Vec<u8> {
    let mut d = vec![0u8; 54];
    d[18..20].copy_from_slice(&1000u16.to_be_bytes());
    d[50..52].copy_from_slice(&loca_format.to_be_bytes());
    d
}

/// A `hhea` or `vhea` table with only the count of long metrics set.
fn hhea(long: u16) -> Vec<u8> {
    let mut d = vec![0u8; 36];
    d[34..36].copy_from_slice(&long.to_be_bytes());
    d
}

fn uvs_record_table() -> Vec<u8> {
    // format 14: one selector (U+FE00) with a default list (U+41) and a non-default list (U+42 -> 2).
    let mut v = words(&[14]);
    v.extend(longs(&[38, 1]));
    v.extend([0x00, 0xFE, 0x00]);
    v.extend(longs(&[21, 29, 1]));
    v.extend([0x00, 0x00, 0x41, 0x00]);
    v.extend(longs(&[1]));
    v.extend([0x00, 0x00, 0x42]);
    v.extend(words(&[2]));
    v
}

/// Six subtables, formats 0, 2, 6, 4, 12 and 14, under six encoding records.
fn cmap_table() -> Vec<u8> {
    let mut f0 = words(&[0, 262, 0]);
    let mut glyphs = vec![0u8; 256];
    for (code, gid) in [(65, 1), (84, 3), (86, 2), (111, 4)] {
        glyphs[code] = gid;
    }
    f0.extend(glyphs);
    let mut keys = [0u16; 256];
    keys[0x81] = 8;
    let mut f2 = words(&[2, 540, 0]);
    f2.extend(words(&keys));
    f2.extend(words(&[0x20, 0x60, 0, 0, 0x40, 2, (-3i16) as u16, 4, 1, 2, 3]));
    let f6 = words(&[6, 18, 0, 65, 4, 1, 2, 3, 4]);
    let f4 = words(&[4, 44, 0, 6, 4, 1, 2, 65, 0x70, 0xFFFF, 0, 0x41, 0x6F, 0xFFFF, (-64i16) as u16, 0, 1, 0, 4, 0, 4, 5]);
    let mut f12 = words(&[12, 0]);
    f12.extend(longs(&[40, 0, 2, 65, 66, 1, 0x1F600, 0x1F601, 5]));
    let subtables = [(1, 0, f0), (1, 1, f2), (0, 3, f6), (3, 1, f4), (3, 10, f12), (0, 5, uvs_record_table())];
    let mut table = words(&[0, subtables.len() as u16]);
    let mut body = Vec::new();
    let first = 4 + 8 * subtables.len();
    for (platform, script, data) in subtables {
        table.extend(words(&[platform, script]));
        table.extend(longs(&[(first + body.len()) as u32]));
        body.extend(data);
    }
    table.extend(body);
    table
}

fn hmtx_table() -> Vec<u8> {
    words(&[500, 10, 600, (-20i16) as u16, 700, 30, 800, 40, 5, (-6i16) as u16, 7])
}

fn vmtx_table() -> Vec<u8> {
    words(&[900, 100, 950, (-110i16) as u16, 1000, 120, 1050, 130, 8, (-9i16) as u16, 10])
}

#[test]
fn cmap_raw_prints_as_spot_does() {
    let f = font(&[(*b"cmap", cmap_table())]);
    // spot -ngid -t cmap
    assert_eq!(show(&f, *b"cmap", "raw", 0xe8), CMAP);
    // -C 3 selects the fourth encoding record only.
    let one = super::view(&f, &ViewOptions { view: "raw".into(), tables: vec![*b"cmap"], cmap_subtable: Some(3), ..Default::default() }).unwrap();
    assert!(
        one.contains("--- encoding[3]\n") && !one.contains("--- encoding[2]") && one.contains("format       =4") && !one.contains("format    =6")
    );
}

#[test]
fn metrics_and_loca_raw_print_as_spot_does() {
    let hm = font(&[(*b"head", head(0)), (*b"hhea", hhea(4)), (*b"hmtx", hmtx_table())]);
    // spot -ngid -t hmtx
    assert_eq!(show(&hm, *b"hmtx", "raw", 0xd0), HMTX);
    let mono = font(&[(*b"head", head(0)), (*b"hhea", hhea(1)), (*b"hmtx", words(&[500, 10, 5, (-6i16) as u16, 7, 8, 9, 1]))]);
    assert_eq!(show(&mono, *b"hmtx", "raw", 0xc0), HMTX_MONO);
    // More long metrics than glyphs: spot warns and takes the glyph count from the table length.
    let mut long = words(&[500, 10, 600, (-20i16) as u16, 700, 30, 800, 40, 900, 50, 910, 51, 920, 52, 930, 53, 940, 54]);
    long.extend(words(&[1, 2, 3]));
    let many = font(&[(*b"head", head(0)), (*b"hhea", hhea(9)), (*b"hmtx", long)]);
    assert_eq!(show(&many, *b"hmtx", "raw", 0xc0), HMTX_MANY);
    let vm = font(&[(*b"head", head(0)), (*b"hhea", hhea(4)), (*b"vhea", hhea(4)), (*b"vmtx", vmtx_table())]);
    assert_eq!(show(&vm, *b"vmtx", "raw", 0x16c), VMTX);
    let short = font(&[(*b"head", head(0)), (*b"loca", words(&[0, 10, 20, 20, 30, 45, 60, 80]))]);
    assert_eq!(show(&short, *b"loca", "raw", 0x108), LOCA_SHORT);
    let long = font(&[(*b"head", head(1)), (*b"loca", longs(&[0, 20, 40, 40, 60, 90, 120, 160]))]);
    assert_eq!(show(&long, *b"loca", "raw", 0xc0), LOCA_LONG);
    // A format other than 0 and 1 leaves the header alone.
    let odd = font(&[(*b"head", head(2)), (*b"loca", words(&[0; 8]))]);
    assert_eq!(show(&odd, *b"loca", "raw", 0x20), "### [loca] (00000020)\n");
}

#[test]
fn vorg_kern_and_base_raw_follow_spot() {
    let v = font(&[(*b"VORG", words(&[1, 0, 880, 3, 1, 900, 4, 860, 2, (-100i16) as u16]))]);
    // spot -ngid -t VORG=3
    assert_eq!(show(&v, *b"VORG", "raw", 0xbc), VORG);
    // kern=3 is the `indices` listing.
    let k = font(&[(*b"kern", kern_table(false, &[apple_format0(), apple_format3()]))]);
    assert_eq!(show(&k, *b"kern", "raw", 0x290), show(&k, *b"kern", "indices", 0x290));
    let m = font(&[(*b"kern", kern_table(true, &[ms_format0(), ms_format2()]))]);
    assert_eq!(show(&m, *b"kern", "raw", 0), show(&m, *b"kern", "indices", 0));
    // spot -t BASE=3 prints nothing, so raw is the `list` listing.
    let b = font(&[(*b"BASE", base_table())]);
    assert_eq!(show(&b, *b"BASE", "raw", 0x318), show(&b, *b"BASE", "list", 0x318));
}

// Expected text, from spot -ngid on the same table bytes.
const CMAP: &str = r#"### [cmap] (000000e8)
version   =0000
nEncodings=0006
--- encoding[0]
platformId=1 [Macintosh]
scriptId  =0 [Roman]
offset    =00000034
--- encoding[1]
platformId=1 [Macintosh]
scriptId  =1 [Japanese]
offset    =0000013a
--- encoding[2]
platformId=0 [Unicode]
scriptId  =3 [UTF-16 BMP]
offset    =00000356
--- encoding[3]
platformId=3 [Microsoft]
scriptId  =1 [Unicode BMP only]
offset    =00000368
--- encoding[4]
platformId=3 [Microsoft]
scriptId  =10 [Unicode UCS-4]
offset    =00000394
--- encoding[5]
platformId=0 [Unicode]
scriptId  =5 [Unicode Variation Sequences]
offset    =000003bc
--- mapping[00000034]
format    =0
length    =0106
languageId=0 [Unspecific]
--- glyphId[code]=glyphId
[0]=0 [1]=0 [2]=0 [3]=0 [4]=0 [5]=0 [6]=0 [7]=0 [8]=0 [9]=0 [10]=0 [11]=0 [12]=0 [13]=0 [14]=0 [15]=0 [16]=0 [17]=0 [18]=0 [19]=0 [20]=0 [21]=0 [22]=0 [23]=0 [24]=0 [25]=0 [26]=0 [27]=0 [28]=0 [29]=0 [30]=0 [31]=0 [32]=0 [33]=0 [34]=0 [35]=0 [36]=0 [37]=0 [38]=0 [39]=0 [40]=0 [41]=0 [42]=0 [43]=0 [44]=0 [45]=0 [46]=0 [47]=0 [48]=0 [49]=0 [50]=0 [51]=0 [52]=0 [53]=0 [54]=0 [55]=0 [56]=0 [57]=0 [58]=0 [59]=0 [60]=0 [61]=0 [62]=0 [63]=0 [64]=0 [65]=1 [66]=0 [67]=0 [68]=0 [69]=0 [70]=0 [71]=0 [72]=0 [73]=0 [74]=0 [75]=0 [76]=0 [77]=0 [78]=0 [79]=0 [80]=0 [81]=0 [82]=0 [83]=0 [84]=3 [85]=0 [86]=2 [87]=0 [88]=0 [89]=0 [90]=0 [91]=0 [92]=0 [93]=0 [94]=0 [95]=0 [96]=0 [97]=0 [98]=0 [99]=0 [100]=0 [101]=0 [102]=0 [103]=0 [104]=0 [105]=0 [106]=0 [107]=0 [108]=0 [109]=0 [110]=0 [111]=4 [112]=0 [113]=0 [114]=0 [115]=0 [116]=0 [117]=0 [118]=0 [119]=0 [120]=0 [121]=0 [122]=0 [123]=0 [124]=0 [125]=0 [126]=0 [127]=0 [128]=0 [129]=0 [130]=0 [131]=0 [132]=0 [133]=0 [134]=0 [135]=0 [136]=0 [137]=0 [138]=0 [139]=0 [140]=0 [141]=0 [142]=0 [143]=0 [144]=0 [145]=0 [146]=0 [147]=0 [148]=0 [149]=0 [150]=0 [151]=0 [152]=0 [153]=0 [154]=0 [155]=0 [156]=0 [157]=0 [158]=0 [159]=0 [160]=0 [161]=0 [162]=0 [163]=0 [164]=0 [165]=0 [166]=0 [167]=0 [168]=0 [169]=0 [170]=0 [171]=0 [172]=0 [173]=0 [174]=0 [175]=0 [176]=0 [177]=0 [178]=0 [179]=0 [180]=0 [181]=0 [182]=0 [183]=0 [184]=0 [185]=0 [186]=0 [187]=0 [188]=0 [189]=0 [190]=0 [191]=0 [192]=0 [193]=0 [194]=0 [195]=0 [196]=0 [197]=0 [198]=0 [199]=0 [200]=0 [201]=0 [202]=0 [203]=0 [204]=0 [205]=0 [206]=0 [207]=0 [208]=0 [209]=0 [210]=0 [211]=0 [212]=0 [213]=0 [214]=0 [215]=0 [216]=0 [217]=0 [218]=0 [219]=0 [220]=0 [221]=0 [222]=0 [223]=0 [224]=0 [225]=0 [226]=0 [227]=0 [228]=0 [229]=0 [230]=0 [231]=0 [232]=0 [233]=0 [234]=0 [235]=0 [236]=0 [237]=0 [238]=0 [239]=0 [240]=0 [241]=0 [242]=0 [243]=0 [244]=0 [245]=0 [246]=0 [247]=0 [248]=0 [249]=0 [250]=0 [251]=0 [252]=0 [253]=0 [254]=0 [255]=0 
--- mapping[0000013a]
format       =2
length       =021c
languageId   =0 [Unspecific]
--- segmentKeys[index]=key
[0]=0 [1]=0 [2]=0 [3]=0 [4]=0 [5]=0 [6]=0 [7]=0 [8]=0 [9]=0 [10]=0 [11]=0 [12]=0 [13]=0 [14]=0 [15]=0 [16]=0 [17]=0 [18]=0 [19]=0 [20]=0 [21]=0 [22]=0 [23]=0 [24]=0 [25]=0 [26]=0 [27]=0 [28]=0 [29]=0 [30]=0 [31]=0 [32]=0 [33]=0 [34]=0 [35]=0 [36]=0 [37]=0 [38]=0 [39]=0 [40]=0 [41]=0 [42]=0 [43]=0 [44]=0 [45]=0 [46]=0 [47]=0 [48]=0 [49]=0 [50]=0 [51]=0 [52]=0 [53]=0 [54]=0 [55]=0 [56]=0 [57]=0 [58]=0 [59]=0 [60]=0 [61]=0 [62]=0 [63]=0 [64]=0 [65]=0 [66]=0 [67]=0 [68]=0 [69]=0 [70]=0 [71]=0 [72]=0 [73]=0 [74]=0 [75]=0 [76]=0 [77]=0 [78]=0 [79]=0 [80]=0 [81]=0 [82]=0 [83]=0 [84]=0 [85]=0 [86]=0 [87]=0 [88]=0 [89]=0 [90]=0 [91]=0 [92]=0 [93]=0 [94]=0 [95]=0 [96]=0 [97]=0 [98]=0 [99]=0 [100]=0 [101]=0 [102]=0 [103]=0 [104]=0 [105]=0 [106]=0 [107]=0 [108]=0 [109]=0 [110]=0 [111]=0 [112]=0 [113]=0 [114]=0 [115]=0 [116]=0 [117]=0 [118]=0 [119]=0 [120]=0 [121]=0 [122]=0 [123]=0 [124]=0 [125]=0 [126]=0 [127]=0 [128]=0 [129]=8 [130]=0 [131]=0 [132]=0 [133]=0 [134]=0 [135]=0 [136]=0 [137]=0 [138]=0 [139]=0 [140]=0 [141]=0 [142]=0 [143]=0 [144]=0 [145]=0 [146]=0 [147]=0 [148]=0 [149]=0 [150]=0 [151]=0 [152]=0 [153]=0 [154]=0 [155]=0 [156]=0 [157]=0 [158]=0 [159]=0 [160]=0 [161]=0 [162]=0 [163]=0 [164]=0 [165]=0 [166]=0 [167]=0 [168]=0 [169]=0 [170]=0 [171]=0 [172]=0 [173]=0 [174]=0 [175]=0 [176]=0 [177]=0 [178]=0 [179]=0 [180]=0 [181]=0 [182]=0 [183]=0 [184]=0 [185]=0 [186]=0 [187]=0 [188]=0 [189]=0 [190]=0 [191]=0 [192]=0 [193]=0 [194]=0 [195]=0 [196]=0 [197]=0 [198]=0 [199]=0 [200]=0 [201]=0 [202]=0 [203]=0 [204]=0 [205]=0 [206]=0 [207]=0 [208]=0 [209]=0 [210]=0 [211]=0 [212]=0 [213]=0 [214]=0 [215]=0 [216]=0 [217]=0 [218]=0 [219]=0 [220]=0 [221]=0 [222]=0 [223]=0 [224]=0 [225]=0 [226]=0 [227]=0 [228]=0 [229]=0 [230]=0 [231]=0 [232]=0 [233]=0 [234]=0 [235]=0 [236]=0 [237]=0 [238]=0 [239]=0 [240]=0 [241]=0 [242]=0 [243]=0 [244]=0 [245]=0 [246]=0 [247]=0 [248]=0 [249]=0 [250]=0 [251]=0 [252]=0 [253]=0 [254]=0 [255]=0 
--- segment[index]={code,count,delta,offset}
[0]={32,96,0,0000} [1]={64,2,-3,0004} 
--- glyphId[index]=code
[0]=1 [1]=2 [2]=3 
--- mapping[00000356]
format    =6
length    =0012
languageId=0 [Default]
firstCode =65
entryCount=4
--- glyphId[code]=glyphId
[0]=1 [1]=2 [2]=3 [3]=4 
--- mapping[00000368]
format       =4
length       =002c
languageId   =0 [--vers--]
segCountX2   =6
searchRange  =4
entrySelector=1
rangeShift   =2
--- endCode[index]=code
[0]=65 [1]=112 [2]=65535 
password=0
--- startCode[index]=code
[0]=65 [1]=111 [2]=65535 
--- idDelta[index]=code
[0]=-64 [1]=0 [2]=1 
--- idRangeOffset[index]=code
[0]=0000 [1]=0004 [2]=0000 
--- glyphId[index]=glyphId
[0]=4 [1]=5 
--- mapping[00000394]
format    =12
length    =0028
languageId=0 [--vers--]
nGroups=2
--- Group[index]={startCharCode,endCharCode,startGlyphID}  
[0]={65,66,1} [1]={128512,128513,5} 
--- mapping[000003bc]
format    =14
length    =0026
number Variation Sequence Records   =1 
---UVS Record [ndex]={uvs, default UVS Table Offset  non-default UVS Table Offset}  
[0]={fe00,0015,001d} 

---UVS Record [0]
   Default entry offset [0015] numEntries 1.  Default UVS Entry[index] = {uv, additonal UV count}
   [0]={0041,0} 

   Extended entry offset [001d] numEntries 1.  Extended UVS Entry[index] = {uv, glyphID}
   [0]={0042,2} 


"#;
const HMTX: &str = r#"### [hmtx] (000000d0)
--- hMetrics[index]={advanceWidth,lsb}
[0]={500,10} [1]={600,-20} [2]={700,30} [3]={800,40} 
--- leftSideBearing[index]=value
[0]=5 [1]=-6 [2]=7 
"#;
const HMTX_MONO: &str = r#"### [hmtx] (000000c0)
--- hMetrics[index]={advanceWidth,lsb}
[0]={500,10} 
--- leftSideBearing[index]=value
[0]=5 [1]=-6 [2]=7 [3]=8 [4]=9 [5]=1 
"#;
const VMTX: &str = r#"### [vmtx] (0000016c)
--- vMetrics[index]={advanceHeight,topSideBearing}
[0]={900,100} [1]={950,-110} [2]={1000,120} [3]={1050,130} 
--- topSideBearing[index]=value
[0]=8 [1]=-9 [2]=10 
"#;
const LOCA_SHORT: &str = r#"### [loca] (00000108)
--- offsets[index]=short (byte offset)
[0]=0000 (00000000) [1]=000a (00000014) [2]=0014 (00000028) [3]=0014 (00000028) [4]=001e (0000003c) [5]=002d (0000005a) [6]=003c (00000078) [7]=0050 (000000a0) 
"#;
const LOCA_LONG: &str = r#"### [loca] (000000c0)
--- offsets[index]=long
[0]=00000000 [1]=00000014 [2]=00000028 [3]=00000028 [4]=0000003c [5]=0000005a [6]=00000078 [7]=000000a0 
"#;
const VORG: &str = r#"--- vertOriginYMetrics[index]=(glyphIndex,vertOriginY)
[0]=(1,900) 
[1]=(4,860) 
[2]=(2,-100) 

"#;
const HMTX_MANY: &str = r#"spot [Warning]: ifont data is inconsistent - there are more nLongHorMetrics in hmtx table than there are glyphs.
### [hmtx] (000000c0)
--- hMetrics[index]={advanceWidth,lsb}
[0]={500,10} [1]={600,-20} [2]={700,30} [3]={800,40} [4]={900,50} [5]={910,51} [6]={920,52} [7]={930,53} [8]={940,54} 
--- leftSideBearing[index]=value
[0]=1 [1]=2 [2]=3 
"#;
