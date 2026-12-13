//! Native code that hands back more values than the calling convention
//! returns in registers (two integers and two floats on x86-64 System V,
//! eight of each on aarch64): an OSR region with many live-outs, and a
//! function returning a tuple, return through a buffer their caller
//! passes. Before, Cranelift refused the signature ("Too many return
//! values to fit in registers") and the code stayed on bytecode on
//! x86-64. The contract here: the code runs natively, and the answer is
//! exactly the interpreter's.

use std::path::PathBuf;
use std::process::Command;

fn olang() -> &'static str {
    env!("CARGO_BIN_EXE_olang")
}

fn write_script(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("olang_wide_returns_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, source).unwrap();
    path
}

fn run(script: &PathBuf, args: &[&str], envs: &[(&str, &str)]) -> (String, String) {
    let mut cmd = Command::new(olang());
    cmd.arg("run").args(args).arg(script);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Eleven integer and three float accumulators live out of the loop:
/// past the return registers of every target, so the region's tuple
/// comes back through memory on aarch64 too.
#[test]
fn a_loop_with_many_live_outs_enters_natively_and_agrees() {
    let script = write_script(
        "many_outs.ol",
        "fn accs(n) = {\n\
             println(\"start\")\n\
             let mut a = 0 let mut b = 1 let mut c = 2 let mut d = 3 let mut e = 4\n\
             let mut f = 5 let mut g = 6 let mut h = 7 let mut j = 8 let mut k = 9\n\
             let mut x = 0.5 let mut y = 1.5 let mut z = 2.5\n\
             let mut i = 0\n\
             while i < n {\n\
                 a = (a + i) % 9973 b = (b + a) % 9973 c = (c + b) % 9973\n\
                 d = (d + c) % 9973 e = (e + d) % 9973 f = (f + e) % 9973\n\
                 g = (g + f) % 9973 h = (h + g) % 9973 j = (j + h) % 9973\n\
                 k = (k + j) % 9973\n\
                 x = x * 0.5 + 1.0 y = y + x * 0.25 z = z - y * 0.001\n\
                 i = i + 1\n\
             }\n\
             [a, b, c, d, e, f, g, h, j, k, i, x, y, z]\n\
         }\n\
         println(accs(100000))\n",
    );
    let (on_out, on_err) = run(
        &script,
        &[],
        &[("OLANG_OSR_DEBUG", "1"), ("OLANG_JIT_DEBUG", "1")],
    );
    let (off_out, _) = run(&script, &[], &[("OLANG_OSR_OFF", "1")]);
    assert!(!on_err.contains("Too many return values"), "{on_err}");
    assert!(on_err.contains("loop entered natively"), "{on_err}");
    assert_eq!(on_out, off_out, "OSR must not change the answer");
}

/// A three-element tuple from a function compiled on its own (its loop
/// keeps it out of line), destructured by a native caller: the call
/// passes a slot of its frame, the entry wrapper passes its out buffer.
#[test]
fn a_tuple_returning_function_runs_natively_and_agrees() {
    let script = write_script(
        "tuple_fn.ol",
        "fn three(i) = {\n\
             let mut a = 0\n\
             let mut j = 0\n\
             while j < 3 { a = a + i j = j + 1 }\n\
             (a, a * 2, a * 3)\n\
         }\n\
         fn halves(x) = {\n\
             let mut a = 0.0\n\
             let mut j = 0\n\
             while j < 2 { a = a + x j = j + 1 }\n\
             (a, a / 2.0, a / 4.0, j)\n\
         }\n\
         fn drive(n) = {\n\
             let mut s = 0\n\
             let mut fs = 0.0\n\
             let mut x = 0.0\n\
             let mut i = 0\n\
             while i < n {\n\
                 let (a, b, c) = three(i)\n\
                 s = (s + a + b + c) % 1000003\n\
                 let (p, q, r, m) = halves(x)\n\
                 fs = fs + p - q + r\n\
                 s = (s + m) % 1000003\n\
                 x = x + 0.5\n\
                 i = i + 1\n\
             }\n\
             (s, fs)\n\
         }\n\
         let mut t = 0\n\
         let mut ft = 0.0\n\
         let mut k = 0\n\
         while k < 50 { let (s, fs) = drive(2000) t = t + s ft = ft + fs k = k + 1 }\n\
         println(t)\n\
         println(ft)\n",
    );
    let (on_out, on_err) = run(&script, &["--ovm-stats"], &[("OLANG_JIT_DEBUG", "1")]);
    let (off_out, _) = run(&script, &[], &[("OLANG_NO_JIT", "1")]);
    assert!(!on_err.contains("Too many return values"), "{on_err}");
    assert!(
        on_out.contains(" 0 instructions, 50 native calls"),
        "the calls ran natively: {on_out}{on_err}"
    );
    let answer = |out: &str| out.lines().take(2).collect::<Vec<_>>().join("\n");
    assert_eq!(
        answer(&on_out),
        answer(&off_out),
        "the JIT must not change the answer"
    );
}
