//! The language additions of 1.2.0 (docs/roadmap.md): field shorthand in
//! record literals (OL-592), compound assignment (OL-311) and slices
//! (OL-309). Each is built by the parser as a form every tier already
//! runs, so each is pinned on the tree-walker, the bytecode tier and the
//! default tiers, which must print the same.

use std::process::Command;

use olang::{Interpreter, Parser};

fn olang() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_olang"));
    // Never the user's own state.
    c.env(
        "OLANG_HOME",
        std::env::temp_dir().join("olang-language-additions-home"),
    );
    c
}

fn script(name: &str, source: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "olang-language-additions-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(name);
    std::fs::write(&path, source).expect("write");
    path
}

const TIERS: [&[&str]; 3] = [&["--no-ovm"], &["--ovm-tier=1"], &[]];

/// What a program prints, the same on every tier.
fn stdout(name: &str, source: &str) -> String {
    let path = script(name, source);
    let mut seen: Option<String> = None;
    for flags in TIERS {
        let o = olang().args(flags).arg(&path).output().expect("runs");
        assert!(
            o.status.success(),
            "{flags:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        match &seen {
            None => seen = Some(out),
            Some(first) => assert_eq!(&out, first, "{flags:?} differs from --no-ovm"),
        }
    }
    seen.expect("ran")
}

/// The error a program stops with, on every tier.
fn stderr_of_failure(name: &str, source: &str) -> Vec<String> {
    let path = script(name, source);
    TIERS
        .iter()
        .map(|flags| {
            let o = olang().args(*flags).arg(&path).output().expect("runs");
            assert!(!o.status.success(), "{flags:?}: ran");
            String::from_utf8_lossy(&o.stderr).into_owned()
        })
        .collect()
}

fn parse_error(src: &str) -> String {
    match Parser::new().parse(src) {
        Ok(_) => panic!("parsed: {src}"),
        Err(e) => e.to_string(),
    }
}

// ── field shorthand (OL-592) ─────────────────────────────────────────

#[test]
fn shorthand_fields_read_the_name_they_spell() {
    let src = r#"
let holes = 3
let depth = 7
println({ holes, depth })
println({ name: "board", holes, depth: depth + 1 })
println({ holes, })
let base = { name: "x" }
println({ ...base, holes })
println({
    holes,
    depth,
})
fn pack(holes, depth) = { holes, depth }
println(pack(1, 2))
let mk = (holes) => { holes, depth }
println(mk(9))
"#;
    assert_eq!(
        stdout("shorthand.ol", src),
        "{ holes: 3, depth: 7 }\n\
         { name: \"board\", holes: 3, depth: 8 }\n\
         { holes: 3 }\n\
         { name: \"x\", holes: 3 }\n\
         { holes: 3, depth: 7 }\n\
         { holes: 1, depth: 2 }\n\
         { holes: 9, depth: 7 }\n"
    );
}

#[test]
fn a_declared_struct_takes_shorthand_fields() {
    let src = r#"
type Board = struct { holes: Int, depth: Int }
let holes = 3
let depth = 4
let b = Board { holes, depth }
println(b, typeof(b))
type One = struct { holes: Int }
println(One { holes })
"#;
    assert_eq!(
        stdout("shorthand_struct.ol", src),
        "Board { holes: 3, depth: 4 } Board\nOne { holes: 3 }\n"
    );
}

#[test]
fn a_lone_name_in_braces_is_still_a_block() {
    // `{ x }` answered `x` before shorthand and still does; an object of
    // one shorthand field is written `{ x, }`.
    let src = r#"
let x = 5
println({ x })
let f = (x) => { x }
println(f(6))
fn g(x) = { x }
println(g(7))
println({
    x
})
let mut seen = []
for x in [1, 2] { x }
let ys = [1, 2]
for y in ys { seen = seen + [y] }
println(seen)
let mut i = 0
while i < 3 { i = i + 1 }
println(i)
"#;
    assert_eq!(
        stdout("lone_name.ol", src),
        "5\n6\n7\n5\n[1, 2]\n3\n"
    );
}

#[test]
fn a_shorthand_field_with_no_binding_is_the_undefined_name() {
    for err in stderr_of_failure("shorthand_undefined.ol", "let a = 1\nprintln({ a, nope })\n") {
        assert!(err.contains("nope"), "{err}");
    }
}

#[test]
fn shorthand_builds_the_long_form() {
    let p = Parser::new();
    assert_eq!(
        p.parse_raw("let r = { holes, depth: 2 }").unwrap(),
        p.parse_raw("let r = { holes: holes, depth: 2 }").unwrap()
    );
    assert_eq!(
        p.parse_raw("let r = P { holes }").unwrap(),
        p.parse_raw("let r = P { holes: holes }").unwrap()
    );
}

// ── compound assignment (OL-311) ─────────────────────────────────────

#[test]
fn compound_assignment_is_the_operator_then_the_assignment() {
    let src = r#"
let mut n = 1
n += 4
n *= 3
n -= 1
n /= 2
n %= 4
println(n)
let mut x = 1.5
x += 1
println(x)
let mut s = "a"
s += "b"
println(s)
let mut acc = []
for k in 0..4 { acc += [k * k] }
println(acc)
let mut total = 0
for k in 0..1000 { total += k }
println(total)
"#;
    assert_eq!(
        stdout("compound.ol", src),
        "3\n2.5\nab\n[0, 1, 4, 9]\n499500\n"
    );
}

#[test]
fn compound_assignment_to_an_element_evaluates_its_index_once() {
    let src = r#"
let calls = cell(0)
fn at(i) = { cell.update(calls, (c) => c + 1); i }
let mut xs = [10, 20, 30]
xs[1] += 5
xs[at(2)] *= 2
let i = 0
xs[i] -= 1
println(xs, cell.get(calls))
let mut board = { cells: [1, 2] }
board.cells[at(0)] += 40
println(board, cell.get(calls))
let mut grid = [0, 0, 0]
for k in 0..3 { grid[k] += k + 1 }
println(grid)
"#;
    assert_eq!(
        stdout("compound_index.ol", src),
        "[9, 25, 60] 1\n{ cells: [41, 2] } 2\n[1, 2, 3]\n"
    );
}

#[test]
fn compound_assignment_follows_the_assignment_rules() {
    // An immutable binding is refused before the program runs, as `n = n + 1` is.
    for err in stderr_of_failure("compound_immutable.ol", "let n = 1\nn += 1\n") {
        assert!(err.contains("not declared mutable"), "{err}");
    }
    let o = olang()
        .arg("check")
        .arg(script("compound_check.ol", "let n = 1\nn += 1\n"))
        .output()
        .expect("runs");
    assert!(!o.status.success());
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("not declared mutable")
            || String::from_utf8_lossy(&o.stdout).contains("not declared mutable")
    );
    for err in stderr_of_failure("compound_bounds.ol", "let mut xs = [1]\nxs[3] += 1\n") {
        assert!(err.contains("out of bounds"), "{err}");
    }
}

#[test]
fn compound_assignment_builds_the_long_form() {
    let p = Parser::new();
    assert_eq!(
        p.parse_raw("let mut n = 1\nn += 2").unwrap(),
        p.parse_raw("let mut n = 1\nn = n + 2").unwrap()
    );
    assert_eq!(
        p.parse_raw("let mut xs = [1]\nxs[0] += 2").unwrap(),
        p.parse_raw("let mut xs = [1]\nxs[0] = xs[0] + 2").unwrap()
    );
    // `==` after a name is still a comparison, `+ =` no operator
    assert!(p.parse("let n = 1\nn == 1").is_ok());
    assert!(p.parse("let mut n = 1\nn + = 1").is_err());
}

// ── slices (OL-309) ──────────────────────────────────────────────────

#[test]
fn slices_of_lists_strings_and_bytes() {
    let src = r#"
let xs = [1, 2, 3, 4, 5]
println(xs[1..3], xs[1..=3], xs[..2], xs[3..], xs[..=1])
println(xs[2..99], xs[4..1], xs[5..], xs[0..0])
let n = 2
println(xs[n - 1..n + 1], xs[len(xs) - 2..])
println("héllo"[1..3], "héllo"[2..], "héllo"[..=1])
let b = bytes.from_string("abcdef")
println(unwrap(bytes.to_string(b[1..4])), len(b[..2]))
let rows = [[1, 2], [3, 4], [5, 6]]
println(rows[1..][0], first(rows[..1]))
fn tail(ys) = ys[1..]
println(tail([7, 8, 9]))
"#;
    assert_eq!(
        stdout("slices.ol", src),
        "[2, 3] [2, 3, 4] [1, 2] [4, 5] [1, 2]\n\
         [3, 4, 5] [] [] []\n\
         [2, 3] [4, 5]\n\
         él llo hé\n\
         bcd 2\n\
         [3, 4] [1, 2]\n\
         [8, 9]\n"
    );
}

#[test]
fn a_slice_bound_is_a_position_from_zero() {
    for err in stderr_of_failure("slice_negative.ol", "let xs = [1, 2]\nprintln(xs[-1..])\n") {
        assert!(err.contains("negative"), "{err}");
    }
    for err in stderr_of_failure("slice_float.ol", "let xs = [1, 2]\nprintln(xs[0..1.5])\n") {
        assert!(err.contains("Int"), "{err}");
    }
    for err in stderr_of_failure("slice_int.ol", "println(5[0..1])\n") {
        assert!(err.contains("slices a list, a string or Bytes"), "{err}");
    }
    assert!(parse_error("let xs = [1]\nxs[0..=]").contains("xs[a..]"));
}

#[test]
fn a_subscript_is_still_a_subscript() {
    let src = r#"
let xs = [10, 20, 30]
let i = 1
println(xs[i], xs[i + 1], [[1, 2], [3, 4]][1][0], "abc"[2])
let m = #{ "a": 1 }
println(m["a"])
"#;
    assert_eq!(stdout("subscript.ol", src), "20 30 3 c\n1\n");
}

#[test]
fn the_three_together() {
    let src = r#"
fn chunks(xs, size) = {
    let mut out = []
    let mut at = 0
    while at < len(xs) {
        let part = xs[at..at + size]
        out += [{ at, part }]
        at += size
    }
    out
}
println(chunks([1, 2, 3, 4, 5], 2))
"#;
    assert_eq!(
        stdout("together.ol", src),
        "[{ at: 0, part: [1, 2] }, { at: 2, part: [3, 4] }, { at: 4, part: [5] }]\n"
    );
    // A program the interpreter API runs the same.
    let program = Parser::new()
        .parse("let mut n = 0\nfor k in [1, 2, 3][1..] { n += k }\n{ n, }")
        .expect("parse");
    let v = Interpreter::new().eval_program(program).expect("eval");
    assert_eq!(v.to_string(), "{ n: 5 }");
}
