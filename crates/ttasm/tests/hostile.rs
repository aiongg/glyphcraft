//! Programs made to make the analysis run away: long, deeply called, recursive or nested.
//! Each must return (a limit, an error or an uncertain result) in a short time, never panic.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::time::{Duration, Instant};

use glyphcraft_ttasm::{FunctionTable, MAX_PROGRAM_BYTES, analyse, assemble};

const FDEF: u8 = 0x2C;
const ENDF: u8 = 0x2D;
const CALL: u8 = 0x2B;
const LOOPCALL: u8 = 0x2A;
const IF: u8 = 0x58;
const ELSE: u8 = 0x1B;
const EIF: u8 = 0x59;
/// A loose bound for debug builds: the point is to catch work that grows with the square of the
/// input, which takes minutes here.
const BUDGET: Duration = Duration::from_secs(10);

/// `PUSHW[1] n`.
fn push(n: u16) -> Vec<u8> {
    vec![0xB8, (n >> 8) as u8, n as u8]
}

fn within_budget(what: &str, start: Instant) {
    assert!(start.elapsed() < BUDGET, "{what} took {:?}", start.elapsed());
}

/// `PUSHW[1] n; FDEF; <body>; ENDF`.
fn function(n: u16, body: &[u8]) -> Vec<u8> {
    let mut out = push(n);
    out.push(FDEF);
    out.extend_from_slice(body);
    out.push(ENDF);
    out
}

#[test]
fn a_million_pushed_values_are_analysed_in_linear_time() {
    // NPUSHB of 255 bytes, again and again, up to the program size limit.
    let mut program = Vec::new();
    while program.len() + 257 <= MAX_PROGRAM_BYTES {
        program.extend([0x40, 255]);
        program.extend(std::iter::repeat_n(1u8, 255));
    }
    let start = Instant::now();
    let limits = analyse(&program, &FunctionTable::default()).unwrap();
    assert_eq!(limits.max_stack_elements, u16::MAX, "the count saturates");
    let table = FunctionTable::from_fpgm(&function(0, &program[..257 * 200])).unwrap();
    assert_eq!(table.functions.len(), 1);
    within_budget("a million pushes", start);

    // The same as text.
    let text = format!("NPUSHB[ ] {}\n", vec!["1"; 255].join(" ")).repeat(2000);
    let program = assemble(&text).unwrap();
    analyse(&program, &FunctionTable::default()).unwrap();
}

#[test]
fn a_long_call_chain_is_cut_at_the_call_depth() {
    // Function i calls i + 1, for 5000 functions.
    let mut fpgm = Vec::new();
    for i in 0..5000u16 {
        let mut body = push(i + 1);
        body.push(CALL);
        fpgm.extend(function(i, &body));
    }
    let start = Instant::now();
    let table = FunctionTable::from_fpgm(&fpgm).unwrap();
    assert_eq!(table.functions.len(), 5000);
    let mut glyph = push(0);
    glyph.push(CALL);
    let limits = analyse(&glyph, &table).unwrap();
    assert!(limits.max_function_defs <= 5000);
    // Calls in a row: each call walks no body again.
    let calls: Vec<u8> = (0..30_000).flat_map(|i| [push((i % 5000) as u16), vec![CALL]].concat()).collect();
    analyse(&calls, &table).unwrap();
    within_budget("a call chain", start);
}

#[test]
fn recursive_functions_stop_and_are_uncertain() {
    let call = |n: u16| {
        let mut b = push(n);
        b.push(CALL);
        b
    };
    // 0 calls itself; 1 and 2 call each other; 3 loops over itself.
    let mut fpgm = function(0, &call(0));
    fpgm.extend(function(1, &call(2)));
    fpgm.extend(function(2, &call(1)));
    let mut looped = push(5);
    looped.extend(push(3));
    looped.push(LOOPCALL);
    fpgm.extend(function(3, &looped));
    let start = Instant::now();
    let table = FunctionTable::from_fpgm(&fpgm).unwrap();
    for n in 0..4 {
        assert!(table.functions.get(&n).unwrap().uncertain, "function {n}");
    }
    let program: Vec<u8> = (0..4u16).flat_map(call).collect();
    assert!(analyse(&program, &table).unwrap().uncertain);
    within_budget("recursion", start);
}

#[test]
fn nested_branches_with_big_stacks_stay_linear() {
    // 60 levels of IF … ELSE … EIF, 200 pushed values in every arm.
    let arm = {
        let mut a = vec![0x40, 200];
        a.extend(std::iter::repeat_n(7u8, 200));
        a
    };
    let mut program = Vec::new();
    for _ in 0..60 {
        program.extend(push(1));
        program.push(IF);
        program.extend(&arm);
    }
    for _ in 0..60 {
        program.push(ELSE);
        program.extend(&arm);
        program.push(EIF);
    }
    let start = Instant::now();
    analyse(&program, &FunctionTable::default()).unwrap();
    // Many siblings, each copying a large stack.
    let mut program = Vec::new();
    for _ in 0..255 {
        program.extend([0x40, 255]);
        program.extend(std::iter::repeat_n(7u8, 255));
    }
    for _ in 0..4000 {
        program.extend(push(1));
        program.extend([IF, ELSE, EIF]);
    }
    analyse(&program, &FunctionTable::default()).unwrap();
    within_budget("branches", start);
}

#[test]
fn nested_definitions_and_stray_ends_are_errors() {
    let start = Instant::now();
    // FDEF inside FDEF, 10 000 deep, never closed.
    let open: Vec<u8> = (0..10_000u16).flat_map(|i| [push(i), vec![FDEF]].concat()).collect();
    assert!(FunctionTable::from_fpgm(&open).is_err());
    assert!(analyse(&open, &FunctionTable::default()).is_err());
    // The same, closed.
    let mut closed = open.clone();
    closed.extend(std::iter::repeat_n(ENDF, 10_000));
    let _ = FunctionTable::from_fpgm(&closed);
    let _ = analyse(&closed, &FunctionTable::default());
    // ENDF, ELSE and EIF with nothing open.
    for stray in [ENDF, ELSE, EIF] {
        assert!(analyse(&[stray; 100], &FunctionTable::default()).is_err());
    }
    within_budget("definitions", start);
}

#[test]
fn a_huge_loop_count_is_arithmetic() {
    let table = FunctionTable::from_fpgm(&function(0, &[0xB0, 1])).unwrap();
    let mut program = push(65_535);
    program.extend(push(0));
    program.push(LOOPCALL);
    program.extend(push(u16::MAX));
    program.extend(push(0));
    program.push(LOOPCALL);
    let start = Instant::now();
    analyse(&program, &table).unwrap();
    within_budget("loop counts", start);
}
