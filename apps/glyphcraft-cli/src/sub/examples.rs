//! Examples of each subcommand, printed at the end of its `--help` (`cli.global.help`). Each is
//! the command line after `glyphcraft-cli`; an argument holds no spaces.

/// The examples of every subcommand, by name.
pub const EXAMPLES: &[(&str, &[&str])] = &[
    ("commands", &["commands outline", "commands --cli --json"]),
    (
        "run",
        &[
            r#"run --cmd glyph.newGlyph --params {"name":"A.alt"} --export Font.ttf"#,
            "run --in Font.glyphcraft --script steps.json --save",
            "run --connect --script steps.json",
        ],
    ),
    ("convert", &["convert Font.glyphs Font.designspace", "convert Font.ufo Font.ttf --timestamp 0"]),
    ("compile", &["compile Font.glyphcraft", "compile Font.designspace --format variable --container woff2 --output-dir fonts"]),
    ("info", &["info Font.ttf", "info Font.ttc --face Sample-Bold --section names,metrics --json"]),
    ("tables", &["tables list Font.ttf", "tables list Font.ttc --face all --sort size"]),
    (
        "glyphs",
        &[
            "glyphs list Font.ttf --one-per-line",
            "glyphs rename Font.ttf A=A.alt -o Renamed.ttf",
            "glyphs reorder Font.ttf --order-file order.txt --in-place",
        ],
    ),
    ("mcp", &["mcp", "mcp --headless", "mcp --connect 127.0.0.1:7985 --read-only"]),
    ("control", &["control --listen 7985", "control --headless --read-only"]),
    ("oracle", &["oracle Font.glyphs --against fontc", "oracle --corpus --json"]),
    ("dump", &["dump Font.ttf -t head -t name", "dump Font.ttf -o Font.ttx"]),
    ("metrics", &["metrics Font.ttf", "metrics Regular.ttf Bold.ttf --format csv"]),
    ("subset", &["subset Font.ttf --unicodes=U+0020-007E -o Latin.ttf", "subset Font.ttf --text=Hello --no-hinting --timestamp keep"]),
    ("instance", &["instance Variable.ttf wght=700 -o Bold.ttf", "instance Variable.ttf wght=300:700 --output-dir limited"]),
    ("merge", &["merge Latin.ttf Greek.ttf -o Merged.ttf", "merge Base.ttf Other.ttf --glyphs A,B -o Merged.ttf"]),
    ("transform", &["transform Font.ttf --upem 2048 -o Scaled.ttf", "transform Regular.ttf Bold.ttf --upem 1000 --output-dir scaled"]),
    ("optimize", &["optimize Font.ttf -o Smaller.ttf", "optimize Font.otf --in-place --timestamp keep"]),
    (
        "collection",
        &["collection list Font.ttc", "collection pack Regular.ttf Bold.ttf -o Family.ttc", "collection unpack Family.ttc --output-dir fonts"],
    ),
    ("woff", &["woff compress Font.ttf", "woff decompress Font.woff2 -o Font.ttf"]),
    ("extensions", &["extensions list --state installed", "extensions update"]),
    ("diff", &["diff Old.ttf New.ttf", "diff Old.ttf New.ttf -t GSUB --normalize compiler --color never"]),
    ("outlines", &["outlines remove-overlaps Font.ttf -o Clean.ttf", "outlines round Regular.ufo Bold.ufo --output-dir rounded"]),
    ("autohint", &["autohint Font.otf -o Hinted.otf", "autohint Font.ufo --glyphs A,B --report-only"]),
    ("stems", &["stems Font.otf", "stems Font.otf --zones --json"]),
    ("dehint", &["dehint Font.ttf -o Unhinted.ttf", "dehint Font.otf --in-place"]),
    ("check", &["check Font.ttf", "check Font.ttf --fix -o Fixed.ttf"]),
    ("proof", &["proof Font.ttf -o proof.pdf", "proof Font.glyphcraft --glyphs A,B,C --size 24 -o proof.pdf"]),
    (
        "features",
        &[
            "features list Font.ttf --lookups",
            "features compile features.fea --font Font.ttf -o Laid.ttf",
            "features freeze Font.ttf Frozen.ttf -f smcp,onum",
        ],
    ),
    ("variations", &["variations map Variable.ttf wght=600", "variations build-avar Variable.ttf Font.designspace -o Mapped.ttf"]),
    ("bench", &["bench info Font.ttf", "bench --runs 20 compile Font.glyphcraft"]),
    ("completion", &["completion zsh", "completion bash"]),
    ("sources", &["sources diff Old.glyphs New.glyphs", "sources merge Base.ufo Other.ufo --take-all -o Merged.ufo"]),
];
