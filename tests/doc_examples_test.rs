//! Every olang code block in the documentation must work.
//!
//! Extracts fenced code blocks from README.md and the book's chapters
//! (one test per chapter below) and runs them through
//! the real parser and interpreter (with the bytecode tier, the default
//! execution model). Fence conventions:
//!
//! - ```olang          — must parse AND evaluate successfully
//! - ```olang no-run   — must parse; not evaluated (needs files, network,
//!                       or modules that don't exist in the test environment)
//! - anything else     — ignored (shell, text, REPL transcripts, ...)
//!
//! If an example needs context to run, the fix is to make the example
//! self-contained in the doc — readers copy-paste these.

use olang::{Interpreter, Parser};

struct DocBlock {
    file: &'static str,
    /// 1-based line where the block's code starts
    line: usize,
    code: String,
    no_run: bool,
}

fn extract_blocks(file: &'static str, content: &str) -> Vec<DocBlock> {
    let mut blocks = Vec::new();
    let mut in_block = false;
    let mut no_run = false;
    let mut start_line = 0;
    let mut code = String::new();

    for (idx, line) in content.lines().enumerate() {
        if let Some(info) = line.strip_prefix("```") {
            if in_block {
                blocks.push(DocBlock {
                    file,
                    line: start_line,
                    code: std::mem::take(&mut code),
                    no_run,
                });
                in_block = false;
            } else {
                let info = info.trim();
                let mut words = info.split_whitespace();
                if words.next() == Some("olang") {
                    in_block = true;
                    no_run = info.contains("no-run");
                    start_line = idx + 2;
                }
            }
        } else if in_block {
            code.push_str(line);
            code.push('\n');
        }
    }
    blocks
}

fn run_doc_file(file: &'static str, content: &str) {
    let blocks = extract_blocks(file, content);
    assert!(
        !blocks.is_empty(),
        "{}: no olang blocks found — extraction broken?",
        file
    );

    let parser = Parser::new();
    let mut failures = Vec::new();

    for block in &blocks {
        let program = match parser.parse(&block.code) {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!(
                    "{}:{} does not PARSE: {}\n---\n{}---",
                    block.file, block.line, e, block.code
                ));
                continue;
            }
        };

        if block.no_run {
            continue;
        }

        // Fresh interpreter per block: examples must be self-contained
        let mut interpreter = Interpreter::new();
        interpreter.enable_bytecode_tier(1, false);
        if let Err(e) = interpreter.eval_program(program) {
            failures.push(format!(
                "{}:{} does not RUN: {}\n---\n{}---",
                block.file, block.line, e, block.code
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "{} documentation example(s) failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

#[test]
fn readme_examples_work() {
    run_doc_file("README.md", include_str!("../README.md"));
}

#[test]
fn introduction_chapter_examples_work() {
    run_doc_file(
        "docs/introduction.md",
        include_str!("../docs/introduction.md"),
    );
}

#[test]
fn language_reference_examples_work() {
    run_doc_file("docs/language.md", include_str!("../docs/language.md"));
}

#[test]
fn stdlib_reference_examples_work() {
    run_doc_file("docs/stdlib.md", include_str!("../docs/stdlib.md"));
}

#[test]
fn tour_examples_work() {
    run_doc_file("docs/tour.md", include_str!("../docs/tour.md"));
}

#[test]
fn coming_from_oop_examples_work() {
    run_doc_file(
        "docs/coming-from-oop.md",
        include_str!("../docs/coming-from-oop.md"),
    );
}

#[test]
fn types_chapter_examples_work() {
    run_doc_file("docs/types.md", include_str!("../docs/types.md"));
}

#[test]
fn ods_chapter_examples_work() {
    run_doc_file("docs/ods.md", include_str!("../docs/ods.md"));
}

#[test]
fn wasm_chapter_examples_work() {
    run_doc_file("docs/wasm.md", include_str!("../docs/wasm.md"));
    // The web SDK's `@store` reaches its chapter through `use web`, which
    // the expander resolves via the shelf. Register this checkout's copy
    // on a private shelf so the test does not depend on the developer's.
    let shelf_dir = std::env::temp_dir().join(format!("olang_doc_shelf_{}", std::process::id()));
    std::fs::create_dir_all(&shelf_dir).expect("mkdir");
    std::fs::write(
        shelf_dir.join("shelf.toml"),
        format!(
            "[libraries]\nweb = \"{}/frameworks/web-sdk\"\n",
            env!("CARGO_MANIFEST_DIR")
        ),
    )
    .expect("write shelf");
    // SAFETY: test-only env mutation; the shelf is read at parse time
    // within this call and the variable is cleared right after.
    unsafe { std::env::set_var("OLANG_SHELF", shelf_dir.join("shelf.toml")) };
    run_doc_file("docs/web-sdk.md", include_str!("../docs/web-sdk.md"));
    unsafe { std::env::remove_var("OLANG_SHELF") };
}

#[test]
fn pitfalls_chapter_examples_work() {
    run_doc_file("docs/pitfalls.md", include_str!("../docs/pitfalls.md"));
}

#[test]
fn idioms_chapter_examples_work() {
    run_doc_file("docs/idioms.md", include_str!("../docs/idioms.md"));
}

#[test]
fn sim_chapter_examples_work() {
    run_doc_file("docs/sim.md", include_str!("../docs/sim.md"));
}

#[test]
fn performance_chapter_examples_work() {
    run_doc_file(
        "docs/performance.md",
        include_str!("../docs/performance.md"),
    );
}

#[test]
fn macros_chapter_examples_work() {
    run_doc_file("docs/macros.md", include_str!("../docs/macros.md"));
}

// The packaging and tooling chapters: the instructions a new user
// follows first.
#[test]
fn packages_chapter_examples_work() {
    run_doc_file("docs/packages.md", include_str!("../docs/packages.md"));
}

#[test]
fn tooling_chapter_examples_work() {
    run_doc_file("docs/tooling.md", include_str!("../docs/tooling.md"));
}

#[test]
fn llms_chapter_examples_work() {
    run_doc_file("docs/llms.md", include_str!("../docs/llms.md"));
}

#[test]
fn extensions_chapter_examples_work() {
    run_doc_file("docs/extensions.md", include_str!("../docs/extensions.md"));
}
