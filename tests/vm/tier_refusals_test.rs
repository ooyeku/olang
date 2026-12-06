//! A map that crosses the tiers in O(1), a bytecode tier that refuses less
//! and says what it refused, the checker's package-root imports, the cost
//! of a declared function, and the editor-facing pieces of the test runner
//! and the web SDK.

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "olang_tier_refusals_{}_{}",
        std::process::id(),
        tag
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, rel: &str, content: &str) -> PathBuf {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, content).unwrap();
    path
}

fn olang_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> (String, String, i32) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_olang"));
    cmd.args(args).current_dir(dir);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run olang");
    (
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
        out.status.code().unwrap_or(-1),
    )
}

fn olang(dir: &Path, args: &[&str]) -> (String, String, i32) {
    olang_env(dir, args, &[])
}

const STORE: &str = "fn row(i) = fold(0..40, #{ \"id\": i }, (m, k) => map_set(m, \"f\" + to_string(k), k + i))\n\
fn store() = {\n\
    let base = fold(0..200, #{}, (m, k) => map_set(m, \"k\" + to_string(k), k))\n\
    let a = map_set(map_set(base, \"rows\", map(0..100, (i) => row(i))), \"count\", 0)\n\
    map_set(map_set(a, \"recent\", map(0..8, (i) => row(i))), \"by_id\", fold(0..60, #{}, (m, i) => map_set(m, \"id\" + to_string(i), row(i))))\n\
}\n";

#[test]
fn a_store_in_a_cell_costs_the_same_on_the_tier_as_off_it() {
    // The message loop the document measured: the store in a cell, a
    // compiled helper reading one key, `typeof` on the store, a write
    // back. 0.85.0: 1,225 ms with the tier against 27 without.
    let ws = workspace("cellloop");
    let program = format!(
        "{STORE}\
         let state = cell.new(store())\n\
         fn s_get(model, key, fallback) = if map_has_key(model, key) => map_get(model, key) else => fallback\n\
         fn deliver(msg) = {{\n\
             let m = cell.get(state)\n\
             let n = s_get(m, \"count\", 0) + map_get(msg, \"by\")\n\
             let t = typeof(m)\n\
             cell.set(state, map_set(m, \"count\", n))\n\
         }}\n\
         let t0 = time.monotonic_ms()\n\
         let mut i = 0\n\
         while i < 2000 {{ deliver(#{{ \"by\": 1 }}); i = i + 1 }}\n\
         println(to_string(map_get(cell.get(state), \"count\")))\n\
         println(unwrap(json.stringify(map_get(map_get(cell.get(state), \"by_id\"), \"id1\"))) == unwrap(json.stringify(row(1))))\n\
         println(\"MS \" + to_string(time.monotonic_ms() - t0))\n"
    );
    write(&ws, "loop.ol", &program);
    let ms = |args: &[&str]| -> i64 {
        let (out, err, rc) = olang(&ws, args);
        assert_eq!(rc, 0, "{out}{err}");
        let mut lines = out.lines();
        assert_eq!(lines.next(), Some("2000"), "{out}");
        assert_eq!(lines.next(), Some("true"), "{out}");
        lines
            .next()
            .and_then(|l| l.strip_prefix("MS "))
            .and_then(|n| n.parse().ok())
            .expect("a timing line")
    };
    let on = ms(&["run", "loop.ol"]);
    let off = ms(&["--no-ovm", "run", "loop.ol"]);
    // Within 1.5× (it was 45×); the floor keeps a fast machine's
    // single-digit timings from failing on noise.
    assert!(
        on <= (off * 3 / 2).max(off + 60),
        "tier on {on} ms against {off} ms off"
    );
}

#[test]
fn ordinary_code_compiles_and_a_refusal_no_longer_takes_its_callers() {
    let ws = workspace("refusals");
    write(
        &ws,
        "olang.toml",
        "[package]\nname = \"t\"\nversion = \"0.1.0\"\n",
    );
    write(
        &ws,
        "lib/other.ol",
        "share fn other(v) = str_of(v)\nfn str_of(v) = \"o\" + to_string(v)\n",
    );
    write(
        &ws,
        "lib/weft.ol",
        "use lib.other { other }\n\
         share fn read(m, k) = get_or(m, k, \"none\")\n\
         fn get_or(m, k, fallback) = if map_has_key(m, k) => map_get(m, k) else => fallback\n\
         share fn uses_attempt(f) = match attempt(f) { Ok(v) => v, Err(e) => \"raised\" }\n\
         share fn uses_drop(xs) = drop(xs, 1)\n\
         share fn uses_map_get_in(m) = map_get_in(m, [\"a\", \"b\"])\n\
         share fn in_lambda(xs) = map(xs, (x) => str_of(x))\n\
         fn str_of(v) = if typeof(v) == \"String\" => v else => to_string(v)\n",
    );
    write(
        &ws,
        "main.ol",
        "use lib.weft { read, uses_attempt, uses_drop, uses_map_get_in, in_lambda }\n\
         fn uncompilable(x) = { let t = spawn { x + 1 }; unwrap(task.join(t)) }\n\
         fn caller(x) = uncompilable(x) * 2\n\
         fn dispatch(n) = a0(n) + a1(n) + a2(n) + a3(n)\n\
         fn a0(n) = n\nfn a1(n) = n + 1\nfn a2(n) = n + 2\nfn a3(n) = n + 3\n\
         let m = #{ \"a\": #{ \"b\": 7 }, \"k\": \"v\" }\n\
         let mut acc = 0\n\
         for i in range(0, 60) {\n\
             acc = acc + len(read(m, \"k\")) + len(uses_drop([1, 2, 3])) + uses_map_get_in(m) + len(in_lambda([1, 2]))\n\
             if uses_attempt(() => i) != i => { acc = acc - 1000 } else => ()\n\
         }\n\
         println(to_string(acc))\n\
         for i in range(0, 40) { acc = caller(i) + dispatch(i) }\n\
         println(to_string(acc))\n",
    );
    let (tiered, err, rc) = olang_env(&ws, &["run", "main.ol"], &[("OLANG_TIER_STATS", "1")]);
    assert_eq!(rc, 0, "{tiered}{err}");
    let (plain, _, _) = olang(&ws, &["--no-ovm", "run", "main.ol"]);
    assert_eq!(tiered, plain);
    // Each shape the document found refused now compiles.
    for name in [
        "read",
        "get_or",
        "uses_attempt",
        "uses_drop",
        "uses_map_get_in",
        "in_lambda",
        "caller",
        "dispatch",
    ] {
        assert!(
            err.contains(&format!("tier-fn: {name} ")),
            "{name} did not reach the tier:\n{err}"
        );
    }
    // The one real refusal is reported with its reason — and did not
    // take `caller` with it.
    assert!(err.contains("tier-refused: uncompilable: "), "{err}");
    assert!(err.contains("`spawn`"), "{err}");
    assert!(!err.contains("tier-refused: caller"), "{err}");
}

#[test]
fn check_tier_lists_refusals_ahead_of_time() {
    let ws = workspace("checktier");
    write(
        &ws,
        "olang.toml",
        "[package]\nname = \"t\"\nversion = \"0.1.0\"\n",
    );
    write(
        &ws,
        "lib/a.ol",
        "share fn fine(x) = helper(x) + 1\n\
         fn helper(x) = x * 2\n\
         share fn starts(x) = { let t = spawn { x }; unwrap(task.join(t)) }\n\
         share fn leaks(x) = never_imported(x)\n",
    );
    let (out, err, rc) = olang(&ws, &["check", "--tier", "lib"]);
    assert_eq!(rc, 0, "{out}{err}");
    assert!(out.contains("`starts` stays on the tree-walker"), "{out}");
    assert!(out.contains("`spawn`"), "{out}");
    assert!(out.contains("`leaks` stays on the tree-walker"), "{out}");
    assert!(out.contains("nothing in its scope defines"), "{out}");
    assert!(!out.contains("`fine`"), "{out}");
    assert!(out.contains("2 functions refused"), "{out}");
    // Promoted, a refusal fails the check.
    write(
        &ws,
        "olang.toml",
        "[package]\nname = \"t\"\nversion = \"0.1.0\"\n\n[check]\npromote = [\"tier\"]\n",
    );
    let (out, _, rc) = olang(&ws, &["check", "--tier", "lib"]);
    assert_eq!(rc, 1, "{out}");
    // A clean file says so.
    write(
        &ws,
        "lib/a.ol",
        "share fn fine(x) = helper(x) + 1\nfn helper(x) = x * 2\n",
    );
    let (out, _, rc) = olang(&ws, &["check", "--tier", "lib"]);
    assert_eq!(rc, 0, "{out}");
    assert!(out.contains("every function compiles"), "{out}");
    // A file whose declarations need an effect to load is not checked,
    // and the summary says so, never "every function compiles" (OL-252).
    write(
        &ws,
        "lib/eff.ol",
        "let _e = os.set_env(\"X_OL252\", \"1\")\nshare fn h() = 1\n",
    );
    write(&ws, "tool.ol", "use lib.eff { h }\nfn f(x) = x + 1\n");
    let (out, _, _) = olang(&ws, &["check", "--tier", "tool.ol"]);
    assert!(out.contains("capability 'env' denied"), "{out}");
    assert!(out.contains("1 file not checked"), "{out}");
    assert!(!out.contains("every function compiles"), "{out}");
}

#[test]
fn the_checker_resolves_imports_from_the_package_root_and_flags_shape_writes() {
    let ws = workspace("pkgroot");
    write(
        &ws,
        "olang.toml",
        "[package]\nname = \"ck\"\nversion = \"0.1.0\"\n",
    );
    write(
        &ws,
        "lib/app.ol",
        "share type Task = { title: String }\nshare fn two(a, b) = a + b\n",
    );
    write(
        &ws,
        "lib/client/view.ol",
        "use lib.app { Task, two }\n\
         share fn render(t: Task) = map_set(t, \"titel\", two(1))\n",
    );
    // From the nested directory, and from the root: the import resolves
    // against the package, so the arity and the shape are checked.
    for (dir, target) in [(ws.join("lib/client"), "view.ol"), (ws.clone(), ".")] {
        let (out, err, _) = olang(&dir, &["check", target]);
        let all = out + &err;
        assert!(all.contains("Missing required argument: b"), "{all}");
        assert!(
            all.contains("`titel` is not a key of the declared"),
            "{all}"
        );
        assert!(all.contains("map_set adds"), "{all}");
    }
}

// --- Item 3: what a declared function costs ---

/// `n` one-line functions, each calling the one before it, as a module.
fn many_functions(n: usize) -> String {
    let mut src = String::from("share fn f0(x) = x\n");
    for i in 1..n {
        src.push_str(&format!("share fn f{i}(x) = f{}(x) + 1\n", i - 1));
    }
    src
}

fn field(json: &str, key: &str) -> i64 {
    let at = json
        .find(&format!("\"{key}\":"))
        .unwrap_or_else(|| panic!("no {key} in {json}"));
    json[at + key.len() + 3..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or_else(|_| panic!("{key} is not a number in {json}"))
}

#[test]
fn a_declared_function_costs_kilobytes_not_tens_of_them() {
    // 0.85.0 held a version of the scope map per declaration: 32 KB a
    // function, 137 MB resident for a file of 4,000. A run of
    // declarations now shares one closure, and `runtime.memory()` is how
    // a program sees the result.
    let ws = workspace("fnmem");
    write(&ws, "lib/many.ol", &many_functions(2000));
    write(
        &ws,
        "main.ol",
        "use lib.many { f1999 }\n\
         println(to_string(f1999(0)))\n\
         println(unwrap(json.stringify(runtime.memory())))\n",
    );
    for flags in [&["main.ol"][..], &["--no-ovm", "main.ol"][..]] {
        let (out, err, code) = olang(&ws, flags);
        assert_eq!(code, 0, "{flags:?}: {err}");
        let mut lines = out.lines();
        assert_eq!(
            lines.next(),
            Some("1999"),
            "{flags:?}: every sibling resolves"
        );
        let memory = lines.next().expect("the memory line");
        let program = field(memory, "program");
        let per_function = program / 2000;
        assert!(
            per_function < 8 * 1024,
            "{flags:?}: {per_function} bytes a function ({program} for 2,000)"
        );
        let heap = field(memory, "heap");
        // the runtime's own code is counted apart from values (OL-418)
        assert_eq!(
            heap,
            program + field(memory, "code") + field(memory, "values"),
            "{memory}"
        );
    }
}

#[test]
fn a_shared_closure_keeps_what_a_snapshot_per_declaration_meant() {
    // The three things the per-declaration snapshot guaranteed, in both
    // tiers, on the main thread, in a task, and through a lambda: an
    // earlier sibling is the one that was declared THEN (a file declares
    // each function once now), a sibling shadows a builtin of
    // its name, and a binding between two declarations is seen by the
    // second only.
    let ws = workspace("runs");
    write(
        &ws,
        "main.ol",
        "fn helper(x) = x + 1\n\
         fn go(xs) = xs |> map(helper) |> sum\n\
         fn via_lambda(xs) = map(xs, (x) => helper(x)) |> sum\n\
         fn clamp(n) = n + 1000\n\
         fn use_it(n) = clamp(n)\n\
         fn before_k() = if map_has_key(#{}, \"k\") => 0 else => 7\n\
         let k = 5\n\
         fn after_k() = k\n\
         let xs = [10, 20, 30]\n\
         let first = go(xs)\n\
         fn helper_later(x) = x + 1000\n\
         fn late(xs) = xs |> map(helper_later) |> sum\n\
         println(to_string(first) + \" \" + to_string(go(xs)) + \" \" + to_string(via_lambda(xs)))\n\
         println(to_string(late(xs)))\n\
         println(to_string(use_it(1)))\n\
         println(to_string(before_k() + after_k()))\n\
         println(to_string(unwrap(task.join(spawn go(xs)))))\n",
    );
    for flags in [&["main.ol"][..], &["--no-ovm", "main.ol"][..]] {
        let (out, err, code) = olang(&ws, flags);
        assert_eq!(code, 0, "{flags:?}: {err}");
        assert_eq!(out, "63 63 63\n3060\n1001\n12\n63\n", "{flags:?}");
    }
}

#[test]
fn memory_names_its_tasks_and_the_embedded_runtime_costs_no_heap() {
    let ws = workspace("memory");
    write(
        &ws,
        "main.ol",
        "let before = map_get(runtime.memory(), \"heap\")\n\
         let rt = runtime.wasm()\n\
         let after = map_get(runtime.memory(), \"heap\")\n\
         println(to_string(after - before < 262144))\n\
         let t = spawn { let xs = map(0..50000, (i) => i * 2); time.sleep(300); len(xs) }\n\
         time.sleep(120)\n\
         let m = runtime.memory()\n\
         let tasks = map_get(m, \"tasks\")\n\
         println(to_string(len(tasks)))\n\
         println(map_get(tasks[0], \"name\"))\n\
         println(to_string(map_get(tasks[0], \"bytes\") > 1000000))\n\
         println(to_string(unwrap(task.join(t))))\n\
         println(to_string(len(map_get(runtime.memory(), \"tasks\"))))\n",
    );
    // `heap` is the whole process's: with the real home's compile cache the
    // read-ahead thread decodes a pack while the program measures (once
    // 1.2 MB inside the window), so the run gets a home of its own and no
    // compile cache, and the only thing between the two reads is the call
    let home = ws.join("home");
    let home = home.to_str().unwrap();
    let (out, err, code) = olang_env(
        &ws,
        &["main.ol"],
        &[("OLANG_HOME", home), ("OLANG_COMPILE_CACHE", "0")],
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "true\n1\nolang-spawn-1\ntrue\n50000\n0\n", "{err}");
}

// --- Item 4: repaints, counted and cheap to keep ---

const REPAINT_CLIENT: &str = r##"use web { mount, apply, action, paint_stats, unwatch, memo, memo_list, div, button, ul, li, el, text }

fn view(s) = div(#{}, [
    button(#{ "data-action": "inc" }, ["+"]),
    memo("panel", [map_get(s, "n")], () => div(#{ "class": "panel" }, [to_string(map_get(s, "n"))])),
    ul(#{}, memo_list("rows", map_get(s, "rows"), (r) => map_get(r, "id"), (r) => r,
        (r) => li(#{}, [map_get(r, "t")]))),
    if map_get(s, "open") => memo("drawer", [1], () => el("aside", #{}, ["drawer"])) else => text("")
])

unwatch(["live"])
action("inc", (ev) => apply((s) => map_set(s, "n", map_get(s, "n") + 1)))
action("idle", (ev) => ())
action("beat", (ev) => apply((s) => map_set(s, "live", map_get(s, "live") + 1)))
action("retitle", (ev) => apply((s) => map_set(s, "rows",
    map(map_get(s, "rows"), (r) => if map_get(r, "id") == 2 => map_set(r, "t", "renamed") else => r))))
action("toggle", (ev) => apply((s) => map_set(s, "open", !map_get(s, "open"))))
action("stats", (ev) => dom.set_text(dom.query("#log"), unwrap(json.stringify(paint_stats()))))

mount("#app", view, #{ "n": 0, "live": 0, "open": false,
    "rows": [#{ "id": 1, "t": "one" }, #{ "id": 2, "t": "two" }, #{ "id": 3, "t": "three" }] })
"##;

#[test]
fn the_harness_pins_repaint_counts_against_the_sdk() {
    // One repaint for a handled action, none for a handler that changes
    // nothing or a change no view reads, a memo_list that keeps the rows
    // that did not move, and a stale `keep` that heals in one extra pass
    // — counted where the patches arrive, in the dom harness, over a
    // client bundled as `serve` bundles it (from this checkout's SDK, not
    // the machine's shelf). Skips where node or the wasm artifact is
    // absent.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let wasm = root.join("target/wasm32-unknown-unknown/release/olang_playground.wasm");
    if !wasm.exists() || Command::new("node").arg("--version").output().is_err() {
        eprintln!("skipping: needs node and the wasm artifact (cargo xtask wasm)");
        return;
    }
    let ws = workspace("repaints");
    write(&ws, "client.ol", REPAINT_CLIENT);
    write(
        &ws,
        "bundle.ol",
        "use lib.server { bundle_clients_in }\n\
         let dir = os.args()[1]\n\
         unwrap(fs.write_file(dir + \"/bundle.ol\", bundle_clients_in(\".\", [unwrap(fs.read_file(dir + \"/client.ol\"))])))\n",
    );
    let script = ws.join("bundle.ol").to_string_lossy().to_string();
    let dir = ws.to_string_lossy().to_string();
    let (out, err, rc) = olang(&root.join("frameworks/web-sdk"), &["run", &script, &dir]);
    assert_eq!(rc, 0, "{out}{err}");
    let run = Command::new("node")
        .arg(root.join("playground/dom_harness.mjs"))
        .arg(&wasm)
        .arg("--repaints")
        .arg(ws.join("bundle.ol"))
        .output()
        .expect("node");
    let text = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let stats: serde_json::Value = serde_json::from_str(text.lines().last().unwrap_or(""))
        .unwrap_or_else(|_| panic!("{text}"));
    // mount, inc, retitle, three toggles: six asked for; one healed.
    assert_eq!(stats["repaints"], 6, "{stats}");
    assert_eq!(stats["healed"], 1, "{stats}");
    assert_eq!(stats["skipped"], 1, "{stats}");
    assert!(stats["nodes"].as_i64().unwrap() > 0, "{stats}");
    assert!(stats["memo_hits"].as_i64().unwrap() >= 4, "{stats}");
    assert!(stats["last"]["nodes"].as_i64().unwrap() > 0, "{stats}");
}

// --- Item 6: the smaller gaps ---

#[test]
fn the_test_runner_filters_times_and_keeps_a_named_file_to_its_own_blocks() {
    let ws = workspace("runner");
    write(
        &ws,
        "olang.toml",
        "[package]\nname = \"runner\"\nversion = \"0.1.0\"\n",
    );
    write(
        &ws,
        "lib/helper.ol",
        "share fn twice(n) = n * 2\n\
         test \"helper doubles\" { assert_eq(twice(2), 4) }\n",
    );
    write(
        &ws,
        "tests/app.ol",
        "use lib.helper { twice }\n\
         test \"app uses the helper\" { assert_eq(twice(3), 6) }\n\
         test \"app rate limit\" { assert_eq(1, 1) }\n",
    );
    // A named file: its own two blocks, not the helper's.
    let (out, err, code) = olang(&ws, &["test", "tests/app.ol"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("2 passed, 0 failed"), "{out}");
    assert!(!out.contains("helper doubles"), "{out}");
    // A directory: every file's blocks, the helper's once.
    let (out, _, code) = olang(&ws, &["test", "."]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("3 passed, 0 failed"), "{out}");
    // The same when the importer is visited before the module it imports:
    // the module's block ran at the import and again as its own file, and
    // two tests reported three.
    write(
        &ws,
        "a_first/early.ol",
        "use lib.helper { twice }\ntest \"early importer\" { assert_eq(twice(1), 2) }\n",
    );
    let (out, _, code) = olang(&ws, &["test", ".", "--verbose"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("4 passed, 0 failed"), "{out}");
    assert_eq!(out.matches("helper doubles").count(), 1, "{out}");
    std::fs::remove_dir_all(ws.join("a_first")).unwrap();
    // --only: one block, and only its file is named.
    let (out, _, code) = olang(&ws, &["test", ".", "--only", "rate limit", "--verbose"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("1 passed, 0 failed"), "{out}");
    assert!(
        out.contains("app rate limit") && !out.contains("helper.ol"),
        "{out}"
    );
    let (out, _, _) = olang(&ws, &["test", ".", "--only", "no such block"]);
    assert!(out.contains("no test block's name contains"), "{out}");
    // --times: milliseconds beside each block and the slowest at the end.
    let (out, _, code) = olang(&ws, &["test", ".", "--times"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(" ms") && out.contains("slowest:"), "{out}");
}

#[test]
fn a_local_named_like_a_module_is_an_error_when_shadow_is_promoted() {
    let ws = workspace("shadowclass");
    write(
        &ws,
        "olang.toml",
        "[package]\nname = \"shadowclass\"\nversion = \"0.1.0\"\n\n[check]\npromote = [\"shadow\"]\n",
    );
    write(
        &ws,
        "main.ol",
        "fn f() = {\n    let cell = 1\n    cell.get(cell)\n}\nprintln(to_string(f()))\n",
    );
    let (out, err, code) = olang(&ws, &["check", "main.ol"]);
    let all = format!("{out}{err}");
    assert_ne!(code, 0, "{all}");
    assert!(all.contains("shadows the stdlib module"), "{all}");
    assert!(all.contains("promoted to an"), "{all}");
    // The span's label is the shadow's own, not the annotation checker's.
    assert!(all.contains("shadows the module from here"), "{all}");
    assert!(!all.contains("the annotation's promise"), "{all}");
}

#[test]
fn file_info_answers_the_modification_time_without_reading_the_file() {
    let ws = workspace("fileinfo");
    write(&ws, "data.txt", "hello");
    write(
        &ws,
        "main.ol",
        "let info = unwrap(fs.file_info(\"data.txt\"))\n\
         let age = time.now_ms() - info.modified_ms\n\
         println(to_string(info.size) + \" \" + to_string(age >= 0 && age < 600000))\n\
         println(to_string(unwrap(fs.file_size(\"data.txt\"))))\n",
    );
    let (out, err, code) = olang(&ws, &["main.ol"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "5 true\n5\n", "{err}");
}

#[test]
fn transactions_on_a_shared_connection_do_not_interleave() {
    // Eight tasks, one connection, each transaction a read-modify-write
    // with a pause between the read and the write. Interleaved — as
    // 0.85.0 ran them — a second BEGIN failed inside the first's
    // transaction or an update was lost; serialized, every one lands.
    let ws = workspace("txlock");
    write(
        &ws,
        "main.ol",
        "let conn = unwrap(db.open(\":memory:\"))\n\
         unwrap(db.execute(conn, \"CREATE TABLE c (n INTEGER)\", []))\n\
         unwrap(db.execute(conn, \"INSERT INTO c VALUES (0)\", []))\n\
         fn bump(i) = db.transaction(conn, (c) => {\n\
             let n = map_get(unwrap(db.query(c, \"SELECT n FROM c\", []))[0], \"n\")\n\
             time.sleep(5)\n\
             db.execute(c, \"UPDATE c SET n = ?\", [n + 1])\n\
         })\n\
         let tasks = map(range(0, 8), (i) => spawn bump(i))\n\
         let failed = filter(map(tasks, (t) => unwrap(task.join(t))), (r) => match r { Err(e) => true, _ => false })\n\
         println(to_string(len(failed)) + \" \" + to_string(map_get(unwrap(db.query(conn, \"SELECT n FROM c\", []))[0], \"n\")))\n",
    );
    let (out, err, code) = olang(&ws, &["main.ol"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "0 8\n", "{err}");
}

#[test]
fn meta_eval_inside_a_meta_fn_sees_the_functions_the_expansion_sees() {
    // A meta fn could call an imported shared function directly and not
    // through `meta.eval`, which evaluated in an empty world. The child
    // is still pure: functions only, meta mode, no effects.
    let ws = workspace("metaeval");
    write(
        &ws,
        "olang.toml",
        "[package]\nname = \"metaeval\"\nversion = \"0.1.0\"\n",
    );
    write(
        &ws,
        "lib/names.ol",
        "share fn label_of(n) = \"item-\" + to_string(n)\n",
    );
    write(
        &ws,
        "main.ol",
        "use lib.names { label_of }\n\
         fn local_helper(n) = n * 10\n\
         meta fn labels(n) = {\n\
             let direct = label_of(2)\n\
             let through_eval = unwrap(meta.eval(\"label_of(3)\"))\n\
             let local = unwrap(meta.eval(\"local_helper(4)\"))\n\
             let effect = meta.eval(\"fs.read_file(\\\"main.ol\\\")\")\n\
             let refused = match effect { Err(e) => true, _ => false }\n\
             meta.lit([direct, through_eval, local, refused])\n\
         }\n\
         println(show(@labels(1)))\n",
    );
    let (out, err, code) = olang(&ws, &["main.ol"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "[\"item-2\", \"item-3\", 40, true]\n", "{err}");
}

#[test]
fn the_allocation_counter_does_not_serialize_parallel_workers() {
    // `runtime.memory()`'s counter once had one slot for every thread
    // that claimed none, so the workers of a `par_map` wrote the same
    // cache line on every allocation: eight blocks took 1,987 ms in
    // parallel against 2,170 alone on the interpreter, and an example ran
    // for two minutes. Each thread now has its own; the same blocks take
    // 573 ms. The bound is loose (three quarters of the sequential time,
    // best of two) and needs four cores to mean anything.
    if std::thread::available_parallelism().map_or(1, |n| n.get()) < 4 {
        eprintln!("skipping: needs four cores");
        return;
    }
    let ws = workspace("parcount");
    write(
        &ws,
        "main.ol",
        "fn work(block) = {\n\
             let mut count = 0\n\
             let mut n = block * 4000 + 2\n\
             let hi = n + 4000\n\
             while n < hi {\n\
                 let mut d = 2\n\
                 let mut prime = true\n\
                 while d * d <= n { if n % d == 0 => { prime = false; break }; d = d + 1 }\n\
                 if prime => { count = count + 1 }\n\
                 n = n + 1\n\
             }\n\
             count\n\
         }\n\
         let blocks = range(0, 8)\n\
         let mut best = 1000.0\n\
         for attempt in range(0, 2) {\n\
             let t0 = time.monotonic_ms()\n\
             let a = map(blocks, work)\n\
             let t1 = time.monotonic_ms()\n\
             let b = par_map(blocks, work)\n\
             let t2 = time.monotonic_ms()\n\
             let ratio = to_float(t2 - t1) / to_float(max(t1 - t0, 1))\n\
             if a == b && ratio < best => { best = ratio }\n\
         }\n\
         println(to_string(best < 0.75) + \" \" + to_string(best))\n",
    );
    let (out, err, code) = olang(&ws, &["--no-ovm", "main.ol"]);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.starts_with("true"),
        "par_map / map on the interpreter: {out}{err}"
    );
}

// --- Release close-out ---

#[test]
fn a_closure_captures_what_it_can_name_and_means_what_it_meant() {
    // A closure used to copy every accessible binding — three hundred
    // entries, 20 µs and up to 140 KB each on the interpreter — and now
    // captures the names its body and parameter defaults mention. What it
    // means is unchanged: by value at creation, inner scopes over outer,
    // templates and nested lambdas included, and a function declared
    // further down resolved at the call.
    let ws = workspace("captures");
    write(
        &ws,
        "main.ol",
        "let greeting = \"hi\"\n\
         fn make(i) = {\n\
             let mut n = i\n\
             let by_value = () => n\n\
             n = n + 100\n\
             let shadow = (greeting) => greeting + \"!\"\n\
             let templated = () => `${greeting} ${i}`\n\
             let nested = () => map([1, 2], (k) => k + i + later(k))\n\
             let defaulted = (x, y = i * 2) => x + y\n\
             [by_value(), shadow(\"yo\"), templated(), nested(), defaulted(1)]\n\
         }\n\
         fn later(k) = k * 10\n\
         println(show(make(3)))\n\
         let handlers = map(range(0, 20000), (i) => { let a = i + 1; (ev) => a + i })\n\
         let heap = map_get(runtime.memory(), \"heap\")\n\
         println(to_string(handlers[7](0)) + \" \" + to_string(heap / 20000 < 8192))\n",
    );
    for flags in [&["main.ol"][..], &["--no-ovm", "main.ol"][..]] {
        let (out, err, code) = olang(&ws, flags);
        assert_eq!(code, 0, "{flags:?}: {err}");
        assert_eq!(
            out, "[3, \"yo!\", \"hi 3\", [14, 25], 7]\n15 true\n",
            "{flags:?}: {err}"
        );
    }
}

fn ol_files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if !matches!(name.as_str(), "target" | "node_modules" | ".git" | "dist") {
                ol_files_under(&path, out);
            }
        } else if name.ends_with(".ol") {
            out.push(path);
        }
    }
}

#[test]
fn a_source_parsed_in_chunks_is_the_source_parsed_whole() {
    // Large sources are parsed a run of top-level statements at a time so
    // the grammar's token queue — a hundred bytes per byte of source — is
    // bounded by a chunk. Every olang file in the repository, split at
    // every boundary the scanner offers 200 bytes or more apart, must
    // build the same tree, positions included, as parsing it whole.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in [
        "examples",
        "frameworks",
        "benchmarks",
        "benches",
        "src/stdlib/embedded",
        "otc",
    ] {
        ol_files_under(&root.join(dir), &mut files);
    }
    assert!(files.len() > 100, "found only {} files", files.len());
    let parser = olang::Parser::new();
    let (mut compared, mut declined) = (0usize, Vec::new());
    for file in &files {
        let Ok(source) = std::fs::read_to_string(file) else {
            continue;
        };
        let source = source.strip_prefix('\u{feff}').unwrap_or(&source);
        let Ok(whole) = parser.parse_raw(source) else {
            continue; // a fixture that is meant not to parse
        };
        match parser.parse_raw_chunked(source, 200) {
            Some(chunked) => {
                assert!(
                    chunked == whole,
                    "{} parses differently in chunks",
                    file.display()
                );
                compared += 1;
            }
            None => declined.push(file.display().to_string()),
        }
    }
    eprintln!(
        "chunked parse: {compared} files agree, {} declined",
        declined.len()
    );
    assert!(compared > 100, "compared only {compared}");
    // Declining is always safe; it should also be rare.
    assert!(
        declined.len() * 20 <= compared,
        "{} of {} files could not be parsed in chunks:\n{}",
        declined.len(),
        compared + declined.len(),
        declined.join("\n")
    );
}

#[test]
fn a_program_profiles_itself_and_reads_the_counts_back() {
    // `olang profile` wraps a whole run; a served app wants a window it
    // opens and closes itself, and the answer as data. Waiting — here a
    // sleep, in a server the accept loop and its idle workers — is
    // counted as blocked, not charged to a function.
    let ws = workspace("selfprofile");
    write(
        &ws,
        "main.ol",
        "fn busy(n) = { let mut t = 0; let mut i = 0; while i < n { t = t + i % 7; i = i + 1 }; t }\n\
         println(show(runtime.profile_stop()))\n\
         unwrap(runtime.profile_start())\n\
         println(show(runtime.profile_start()))\n\
         let total = busy(20000000)\n\
         time.sleep(80)\n\
         let p = unwrap(runtime.profile_stop())\n\
         let top = map_get(p, \"rows\")[0]\n\
         println(map_get(top, \"function\") + \" \" + to_string(map_get(top, \"share\") > 0.8) +\n\
             \" \" + to_string(map_get(p, \"blocked\") > 0) + \" \" + to_string(map_get(p, \"samples\") > 0))\n\
         let a = time.monotonic()\n\
         let b = time.monotonic()\n\
         println(typeof(a) + \" \" + to_string(b >= a))\n",
    );
    let (out, err, code) = olang(&ws, &["main.ol"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        "Err(\"no profile is running (runtime.profile_start starts one)\")\n\
         Err(\"a profile is already running\")\n\
         busy true true true\n\
         Float true\n",
        "{err}"
    );
}

#[test]
fn the_checker_means_what_the_file_imported() {
    // Resolving imports gave the checker every function of every
    // module a file touches, keyed by bare name — so a local `p` was the
    // SDK's `p(attrs, children)`, a function the file never imported had
    // a say, and of two packages' `watch` the wrong one was checked.
    let ws = workspace("checkscope");
    write(
        &ws,
        "olang.toml",
        "[package]\nname = \"checkscope\"\nversion = \"0.1.0\"\n",
    );
    write(
        &ws,
        "lib/html.ol",
        "share fn p(attrs, children) = [attrs, children]\nshare fn watch(keys) = keys\n",
    );
    write(
        &ws,
        "lib/follow.ol",
        "share fn watch(conn, cfg, id, who) = [conn, cfg, id, who]\n",
    );
    write(
        &ws,
        "main.ol",
        "use lib.html { p }\n\
         use lib.follow { watch }\n\
         fn run(table, e) = {\n\
             let p = map_get(table, \"k\")\n\
             if p == () => () else => p(e)\n\
         }\n\
         let followed = watch(1, 2, 3, 4)\n\
         println(show(p(#{}, [])))\n",
    );
    let (out, err, code) = olang(&ws, &["check", "main.ol"]);
    assert_eq!(code, 0, "{out}{err}");
    // What it still catches: the imported function, called wrongly.
    write(&ws, "bad.ol", "use lib.html { p }\nprintln(show(p(#{})))\n");
    let (out, err, code) = olang(&ws, &["check", "bad.ol"]);
    let all = format!("{out}{err}");
    assert_ne!(code, 0, "{all}");
    assert!(all.contains("Missing required argument: children"), "{all}");
}

#[test]
fn a_lambda_with_an_early_return_compiles_and_a_refused_one_names_its_construct() {
    // OL-251: "Lambda body uses constructs the bytecode tier cannot
    // analyze" named neither the lambda nor the construct; an early
    // `return` (which a `fn`'s body compiles) was one of them.
    let ws = workspace("lambda_construct");
    write(
        &ws,
        "olang.toml",
        "[package]\nname = \"t\"\nversion = \"0.1.0\"\n",
    );
    write(
        &ws,
        "lib/a.ol",
        "fn lo_on(m) = m > 0\n\
         share fn arms() = #{ \"a\": (m) => { if !lo_on(m) => return (m, []); (m + 1, [m]) } }\n\
         share fn weird() = { let f = (x) => { type T = Int; x }; f(1) }\n",
    );
    let (out, _, _) = olang(&ws, &["check", "--tier", "lib"]);
    assert!(!out.contains("`arms`"), "{out}");
    assert!(
        out.contains("`weird` stays on the tree-walker")
            && out.contains("a lambda uses a type declaration"),
        "{out}"
    );
    write(
        &ws,
        "main.ol",
        "use lib.a { arms }\nlet t = arms()\nlet mut s = 0\nfor i in range(-3, 300) { s = s + t.a(i)[0] }\nprintln(s)\n",
    );
    let (a, _, _) = olang(&ws, &["main.ol"]);
    let (b, _, _) = olang(&ws, &["--no-ovm", "main.ol"]);
    assert_eq!(a, b);
    assert_eq!(a.trim(), "45143");
}
