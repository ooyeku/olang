//! The fastmath extension in a real olang (`olang-demo`): each program
//! runs on the bytecode tier and on the interpreter, and the two must
//! print the same.

use std::process::Command;

fn run(src: &str, args: &[&str]) -> (bool, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("main.ol");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_olang-demo"))
        .args(args)
        .arg(&file)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn both_tiers(src: &str) -> String {
    let (ok, vm, err) = run(src, &[]);
    assert!(ok, "bytecode tier: {err}");
    let (ok, interp, err) = run(src, &["--no-ovm"]);
    assert!(ok, "interpreter: {err}");
    assert_eq!(vm, interp, "the tiers disagree");
    vm
}

#[test]
fn plain_values_cross_both_ways() {
    let out = both_tiers(
        r#"
println(fastmath.dot([1.0, 2.0, 3.0], [4, 5, 6]))
println(fastmath.primes_below(100000))
println(fastmath.stats([3.0, 1.0, 2.0]))
println(fastmath.parse_int(" 42 "))
println(fastmath.parse_int("x"))
"#,
    );
    assert_eq!(
        out,
        "32.0\n9592\n#{\"max\": 3.0, \"min\": 1.0}\nOk(42)\nErr(\"invalid digit found in string\")\n"
    );
}

#[test]
fn a_hot_loop_calls_the_same_rust() {
    let out = both_tiers(
        r#"
fn total(n) = {
    let mut s = 0.0
    for i in 0..n { s = s + fastmath.dot([1.0, 2.0], [to_float(i), 1.0]) }
    s
}
println(total(5000))
"#,
    );
    assert_eq!(out, "12507500.0\n");
}

#[test]
fn an_extension_type_has_a_name_fields_equality_and_methods() {
    let out = both_tiers(
        r#"
let a = fastmath.acc([1.0, 2.0, 3.0])
println(a)
println(typeof(a))
println(a.total)
println(a.count)
println(a.add(4.0).mean())
println(fastmath.mean(fastmath.acc([])))
println(fastmath.acc([1.0]) == fastmath.acc([1.0]))
println(fastmath.acc([1.0]) == fastmath.acc([2.0]))
println(task.join(spawn { a.mean() }))
"#,
    );
    assert_eq!(
        out,
        "Acc(6 over 3)\nAcc\n6.0\n3\n2.5\n()\ntrue\nfalse\nOk(2.0)\n"
    );
}

#[test]
fn a_wrong_call_raises_naming_the_function_and_the_parameter() {
    let out = both_tiers(
        r#"
println(attempt(() => fastmath.dot([1.0], "x")))
println(attempt(() => fastmath.dot([1.0], [1.0, 2.0])))
println(attempt(() => fastmath.dot([1.0], [(x) => x])))
println(attempt(() => fastmath.dot([1.0])))
println(attempt(() => fastmath.add(1, 2.0)))
"#,
    );
    assert_eq!(
        out,
        "Err(\"fastmath.dot: b must be a List of Float, got String\")\n\
         Err(\"fastmath.dot: lengths differ: 1 and 2\")\n\
         Err(\"fastmath.dot: b is a function: extensions do not call olang functions (not yet)\")\n\
         Err(\"fastmath.dot takes 2 arguments, got 1\")\n\
         Err(\"fastmath.add: acc must be an Acc, got Int\")\n"
    );
}

#[test]
fn a_declared_capability_is_checked_on_every_call() {
    let src = "println(typeof(fastmath.home()))\n";
    assert_eq!(both_tiers(src), "String\n");
    for tier in [&["--deny", "env"][..], &["--deny", "env", "--no-ovm"][..]] {
        let (ok, _, err) = run(src, tier);
        assert!(!ok);
        assert!(
            err.contains("capability 'env' denied: fastmath.home requires it"),
            "{err}"
        );
    }
    // a function that declares nothing is not gated
    let (ok, out, err) = run(
        "println(fastmath.dot([2.0], [3.0]))\n",
        &["--deny", "env,net,fs,proc,db"],
    );
    assert!(ok, "{err}");
    assert_eq!(out, "6.0\n");
}

#[test]
fn a_long_call_stops_when_its_budget_runs_out() {
    let out = both_tiers(
        r#"
let r = runtime.call_budget(() => fastmath.spin(), [], 150)
println(r.ok)
println(r.over)
println(r.error)
println(fastmath.dot([1.0], [2.0]))
"#,
    );
    assert_eq!(
        out,
        "false\ntrue\nstopped: over its time budget of 150 ms\n2.0\n"
    );
}

#[test]
fn image_works_from_olang_with_methods_fields_bytes_and_optional_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir
        .path()
        .join("a.png")
        .to_string_lossy()
        .replace('\\', "/");
    let src = format!(
        r#"
let img = image.new(40, 20, [255, 0, 0, 255])
println(img)
println(typeof(img))
println(img.width)
println(img.thumbnail(10, 10).height)
println(img.crop(0, 0, 4, 2).rotate(90))
println(img.grayscale().pixel(0, 0))
let png = img.encode("png")
println(typeof(png))
println(unwrap(image.decode(png)) == img)
println(img.encode("jpeg", 70) |> typeof)
println(unwrap(img.save("{path}")))
println(unwrap(image.open("{path}")) == img)
println(image.decode(bytes.from_string("no")) |> is_err)
println(attempt(() => img.resize(0, 1)))
println(attempt(() => image.new(1)))
"#
    );
    let out = both_tiers(&src);
    assert_eq!(
        out,
        "Image(40x20)\nImage\n40\n5\nImage(2x4)\n[76, 76, 76, 255]\nBytes\ntrue\nBytes\n()\ntrue\ntrue\n\
         Err(\"image.resize: width must be 1 to 65536, got 0\")\n\
         Err(\"image.new takes 2 to 3 arguments, got 1\")\n"
    );
    // reading and writing files are fs's
    let (ok, _, err) = run(&src, &["--deny", "fs"]);
    assert!(!ok);
    assert!(
        err.contains("capability 'fs' denied: image.save requires it"),
        "{err}"
    );
}

fn run_in_project(toml: &str, src: &str, args: &[&str]) -> (bool, String, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("olang.toml"),
        format!("[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n{toml}"),
    )
    .unwrap();
    let file = dir.path().join("main.ol");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_olang-demo"))
        .args(args)
        .arg(&file)
        .env("OLANG_NO_HANDOFF", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

#[test]
fn olang_toml_attenuates_one_extension_below_the_program_s_grant() {
    let toml = "[capabilities.extensions.image]\nfs = \"read\"\n";
    let src = r#"
let img = image.new(4, 4)
println(fs.exists("main.ol"))
println(attempt(() => img.save("out.png")))
"#;
    for tier in [&[][..], &["--no-ovm"][..]] {
        let (ok, out, err) = run_in_project(toml, src, tier);
        assert!(ok, "{err}");
        // the program itself keeps fs; image may only read
        assert!(out.starts_with("true\nErr(\"capability 'fs' denied: image.save requires it, and extension 'image' is granted"), "{out}");
        assert!(out.contains("[capabilities.extensions.image]"), "{out}");
    }
    // an attenuation can only shrink: fs = true under a read-only program is read-only
    let toml = "[capabilities]\nfs = \"read\"\n\n[capabilities.extensions.image]\nfs = true\n";
    let (ok, out, _) = run_in_project(
        toml,
        "println(attempt(() => image.new(1, 1).save(\"x.png\")) |> is_err)\n",
        &[],
    );
    assert!(ok);
    assert_eq!(out, "true\n");
    // a name that is no extension is refused, as a dependency's typo is
    let (ok, _, err) = run_in_project(
        "[capabilities.extensions.imgae]\nfs = false\n",
        "println(1)\n",
        &[],
    );
    assert!(!ok);
    assert!(
        err.contains("names no extension this olang carries"),
        "{err}"
    );
}
