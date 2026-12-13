//! `olang test [path]` — discover files containing `test` blocks and run
//! them, one fresh interpreter per file, reporting what failed.
//!
//! A "test file" is any `.ol` file with a top-level `test "name" { ... }`
//! block. The whole file executes top to bottom (so fixtures and helper
//! definitions work exactly as they do under `olang file.ol`); in runner
//! mode a failing block records its failure and execution continues, so one
//! red test doesn't hide the rest. Files inside a package get the package's
//! dependency map, so `use` resolves the same way it does when running.
//!
//! The report is quiet by default: a passing block is not listed, and what
//! a file prints while it runs is held until the file ends, then shown as
//! printed when it passes and under its failures when it does not.
//! The run ends with every failed test again and one line of totals.
//! `--verbose` lists every block as it runs, with the program's output as
//! it comes.
//!
//! When more than one file has blocks, each file runs in an `olang test`
//! process of its own, `--jobs` at a time (two for every three cores by
//! default), the longest first by what each took last time
//! (`super::test_plan`): the child writes its results to a file the
//! parent names (`CHILD_REPORT`), and everything it prints goes to a log
//! the parent reads once it ends. The parent reports the files in their
//! order, whatever order they end in. `--jobs 1`, `--coverage` and
//! `--format json` run every file in this process, one after another.

use super::test_plan::Timings;
use super::test_progress::{LiveLine, Slot, State};
use crate::ast::Statement;
use crate::interpreter::TestOutcome;
use crate::{Interpreter, Parser};
use colored::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// How a run is narrowed and reported: `only` keeps the blocks whose name
/// contains it, `times` prints each block's milliseconds and the slowest
/// at the end, `deps` runs the blocks of the project's dependencies too
/// (by default only the project's own files' blocks run).
#[derive(Default)]
pub struct Options {
    pub only: Option<String>,
    pub times: bool,
    pub deps: bool,
    /// `--format json`: the run as line-delimited JSON events
    /// (`super::test_events`) instead of the human report.
    pub json: bool,
    /// `--record-args` (with `--format json`): after each file, the last
    /// call its test blocks made to each of the project's functions, its
    /// arguments as olang source (an `args` event each).
    pub record_args: bool,
    /// `--fail-if-none`: a run in which no test block ran exits 1 — no
    /// file has one, or `--only` matched none — so CI cannot pass over
    /// nothing.
    pub fail_if_none: bool,
    /// `--verbose`: every block as it runs, passing or not, and what the
    /// files print as they print it.
    pub verbose: bool,
    /// `--jobs N`: how many files run at once, each in a process of its
    /// own. `None` is one per core; 1 runs them all in this process.
    pub jobs: Option<usize>,
    /// What a file's own process is given besides its path, `--only` and
    /// `--deps`: the flags that change how a file runs (`--seeds`,
    /// `--param`).
    pub child_args: Vec<String>,
}

/// The file a file's process writes its results to (set by the parent;
/// its presence is what makes a process a file's).
const CHILD_REPORT: &str = "OLANG_TEST_CHILD_REPORT";
/// A file listing every file the parent's run visits, one canonical path
/// a line: the child's `set_test_entries`.
const CHILD_ENTRIES: &str = "OLANG_TEST_CHILD_ENTRIES";
/// `1` when the parent was given files only (a named file runs its own
/// blocks alone).
const CHILD_OWN_BLOCKS: &str = "OLANG_TEST_CHILD_OWN_BLOCKS";
/// Seconds a file's process may run before it is stopped and its file
/// failed (`0`: no limit).
const FILE_TIMEOUT: &str = "OLANG_TEST_TIMEOUT";
/// A file the parent's live line hears from: the child appends each
/// block's start and end to it (`test_progress::events_to_file`).
const CHILD_EVENTS: &str = "OLANG_TEST_CHILD_EVENTS";
/// Below this much free memory no more files' processes start until one
/// ends.
const MEMORY_FLOOR: u64 = 1 << 30;
const DEFAULT_FILE_TIMEOUT_SECONDS: u64 = 900;

/// The project a file belongs to — its package root, canonical; None
/// outside any package, where every file on disk is the project's — and
/// the canonical directories its dependencies resolved to. A dependency
/// that contains the root itself is no dependency of it.
fn project_scope(
    root: Option<&Path>,
    deps: Option<&crate::pkg::DependencyMap>,
) -> (Option<PathBuf>, Vec<PathBuf>) {
    let root = root.map(|r| r.canonicalize().unwrap_or_else(|_| r.to_path_buf()));
    let dirs = deps
        .map(|m| {
            m.values()
                .filter_map(|d| d.canonicalize().ok())
                .filter(|d| root.as_ref().is_none_or(|r| !r.starts_with(d)))
                .collect()
        })
        .unwrap_or_default();
    (root, dirs)
}

/// A file as the JSON events name it: its canonical path.
fn abs_name(file: &Path) -> String {
    file.canonicalize()
        .unwrap_or_else(|_| file.to_path_buf())
        .display()
        .to_string()
}

/// A file's program parsed for the runner. The file's directory anchors
/// its macro expansion: a nested package's file resolves its own `use
/// lib.x` against its package, not the project the runner was started
/// from. A notebook's own problems (`notebook::Program::diagnostics`)
/// fail it as a parse error does.
fn parse_program(
    parser: &Parser,
    file: &Path,
    program: crate::notebook::Program,
) -> Result<crate::ast::Program, String> {
    if !program.diagnostics.is_empty() {
        return Err(crate::notebook::report(file, &program.diagnostics));
    }
    parser
        .parse_with_dir(&program.source, file.parent())
        .map_err(|e| e.to_string())
}

/// Read and parse a file; `None` when it cannot be read (it is passed
/// over, as a file that vanished mid-walk).
fn read_program(parser: &Parser, file: &Path) -> Option<Result<crate::ast::Program, String>> {
    let source = crate::notebook::read(file, crate::notebook::Mode::Run).ok()?;
    Some(parse_program(parser, file, source))
}

fn has_tests(program: &crate::ast::Program) -> bool {
    program
        .statements
        .iter()
        .any(|s| matches!(s.unwrapped(), Statement::TestDecl(_)))
}

/// Does `--only` (if given) keep one of the program's blocks?
fn only_matches(program: &crate::ast::Program, only: Option<&str>) -> bool {
    only.is_none_or(|only| {
        program
            .statements
            .iter()
            .any(|s| matches!(s.unwrapped(), Statement::TestDecl(t) if t.name.contains(only)))
    })
}

/// How many test blocks a program declares that `--only` keeps.
fn blocks_kept(program: &crate::ast::Program, only: Option<&str>) -> usize {
    program
        .statements
        .iter()
        .filter(|s| {
            matches!(s.unwrapped(), Statement::TestDecl(t) if only.is_none_or(|o| t.name.contains(o)))
        })
        .count()
}

/// Where the timings of the run's project are kept: by the package root
/// above `path`, or the folder itself outside any package.
fn timings_path(path: &Path) -> Option<PathBuf> {
    let abs = path.canonicalize().ok()?;
    let root = crate::pkg::manifest::Manifest::find_root(&abs).unwrap_or_else(|| {
        if abs.is_dir() {
            abs.clone()
        } else {
            abs.parent().map(Path::to_path_buf).unwrap_or(abs.clone())
        }
    });
    Timings::path_for(&root)
}

/// Should the run draw the live line? Only for the quiet human report on
/// a terminal (`test_progress::wanted`).
fn live_wanted(options: &Options, coverage: bool) -> bool {
    !options.json && !coverage && !options.verbose && super::test_progress::wanted()
}

pub fn run(path: &Path, coverage: bool, show_missing: bool) -> i32 {
    run_with(path, coverage, show_missing, &Options::default())
}

pub fn run_with(path: &Path, coverage: bool, show_missing: bool, options: &Options) -> i32 {
    run_paths(&[path.to_path_buf()], coverage, show_missing, options)
}

/// What running one file in this process left: its blocks' outcomes,
/// the error that stopped its top level, and what the JSON report and
/// coverage want from the interpreter.
struct Executed {
    results: Vec<TestOutcome>,
    run_error: Option<String>,
    location: Option<crate::ast::ErrorLocation>,
    calls: Vec<crate::interpreter::TestCallArgs>,
    coverage: Option<HashMap<String, BTreeSet<u32>>>,
}

/// Run one parsed test file in a fresh interpreter, as `olang <file>`
/// would run it: its package's dependencies and capabilities, from its
/// project's root.
fn execute_file(
    file: &Path,
    program: crate::ast::Program,
    options: &Options,
    own_blocks: bool,
    entries: std::sync::Arc<HashSet<PathBuf>>,
    coverage: bool,
) -> Executed {
    let mut interpreter = Interpreter::new();
    interpreter.enable_test_mode();
    interpreter.narrow_tests(options.only.clone(), own_blocks);
    interpreter.set_test_entries(entries);
    // Programs can tell: the web SDK's `dispatch` runs handlers on a
    // task thread under `olang test`, so a captured cell fails in the
    // test that exercises it instead of in production.
    unsafe { std::env::set_var("OLANG_TEST", "1") };
    if coverage {
        // Coverage instruments the AST walk (a promoted function would
        // run past the hook unrecorded), so run on the interpreter tier
        // — the semantic oracle — instead of the bytecode tier.
        interpreter.enable_coverage();
    } else {
        // Run tests through the bytecode tier, exactly as `olang <file>`
        // does by default — so tests execute at production speed and
        // exercise the tier that ships (promotion threshold 1, default).
        interpreter.enable_bytecode_tier(1, false);
    }
    let absolute = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    interpreter.set_current_file(&absolute);
    if options.json && options.record_args {
        interpreter.enable_arg_recording();
    }

    // Resolve the file's package dependencies, as `olang <file>` would.
    let package_root = crate::pkg::manifest::Manifest::find_root(&absolute);
    // A dependency that does not resolve is said where a `use` names
    // it, with the reason, as under `olang <file>`; the rest still map.
    let deps_map = package_root.as_deref().map(|root| {
        let (map, missing) =
            crate::pkg::install_lenient(root, &crate::pkg::InstallOptions::default());
        interpreter.set_missing_dependencies(missing.into_iter().collect());
        map
    });
    if !options.deps {
        let (root, dirs) = project_scope(package_root.as_deref(), deps_map.as_ref());
        interpreter.set_test_scope(root, dirs);
    }
    let deny = std::env::var("OLANG_DENY")
        .ok()
        .and_then(|list| crate::caps::parse_deny(&list).ok());
    // A notebook's front matter grant, taken with OLANG_DENY's: both
    // only remove, and the manifest's applies below.
    let notebook_caps = crate::notebook::is_notebook(file)
        .then(|| crate::notebook::read(file, crate::notebook::Mode::Run).ok())
        .flatten()
        .and_then(|p| p.capabilities);
    let deny = match (deny, notebook_caps) {
        (Some(d), Some(c)) => Some(d.intersect(c)),
        (d, c) => d.or(c),
    };
    let mut caps_installed = false;
    if let Some(map) = deps_map {
        let mut map: HashMap<_, _> = map.into_iter().collect();
        // A package is known by its own name from within itself, as
        // under `olang <file>` (`use own_name`, `asset.read(own_name, …)`).
        if let Some(root) = package_root.as_deref()
            && let Ok(m) = crate::pkg::manifest::Manifest::load(root)
        {
            map.entry(m.package.name.clone())
                .or_insert_with(|| root.to_path_buf());
        }
        // The manifest's grant, attenuated per dependency, as
        // `olang <file>` applies it: a test runs under the capabilities
        // the program runs under (and OLANG_DENY on top).
        let config = package_root.as_deref().and_then(|root| {
            crate::pkg::manifest::Manifest::load_for_capabilities(root)
                .ok()
                .flatten()
                .and_then(|m| m.capabilities)
        });
        if let Some(config) = config
            && let Ok(mut table) = crate::caps::CapTable::build(&config, &map)
        {
            if let Some(d) = deny {
                table.app = table.app.intersect(d);
                for entry in &mut table.deps {
                    entry.2 = entry.2.intersect(d);
                }
            }
            interpreter.set_capabilities(table);
            caps_installed = true;
        }
        interpreter.set_dependency_map(map);
    }
    if !caps_installed && let Some(d) = deny {
        interpreter.set_capabilities(crate::caps::CapTable {
            extensions: Vec::new(),
            app: d,
            deps: Vec::new(),
            fixed: false,
        });
    }

    // Run from the project's root — the folder with the olang.toml
    // above the file — as the project's own commands are run, so a
    // relative path in a test (`fixtures/a.png`, `tests/fixtures/…`)
    // means the same whichever folder `olang test` was started in.
    // A file in no project runs from its own folder, and a notebook
    // always does: it runs in its own folder wherever it is run
    // (docs/tooling.md, docs/notebooks.md).
    let saved_cwd = std::env::current_dir().ok();
    let run_dir = match package_root.as_deref() {
        Some(root) if !crate::notebook::is_notebook(file) => Some(root.to_path_buf()),
        _ => absolute.parent().map(|d| d.to_path_buf()),
    };
    if let Some(dir) = run_dir {
        let _ = std::env::set_current_dir(dir);
    }
    let run_error = interpreter.eval_program(program).err();
    if let Some(cwd) = saved_cwd {
        let _ = std::env::set_current_dir(cwd);
    }
    let results = interpreter.take_test_results();
    let calls = if options.json && options.record_args {
        interpreter.take_test_calls()
    } else {
        Vec::new()
    };
    let coverage = interpreter.take_coverage();
    let location = if run_error.is_some() {
        interpreter.take_error_location()
    } else {
        None
    };
    Executed {
        results,
        run_error: run_error.map(|e| e.to_string()),
        location,
        calls,
        coverage,
    }
}

/// A file's results as the human report shows them, from this process or
/// from a file's own.
struct FileRun {
    outcomes: Vec<TestOutcome>,
    error: Option<FileError>,
}

/// An error outside any test block: the message, and where the statement
/// that raised it is (`path:line:col`).
struct FileError {
    message: String,
    at: Option<String>,
}

impl FileRun {
    fn from_executed(file: &Path, executed: &Executed) -> FileRun {
        FileRun {
            outcomes: executed.results.clone(),
            error: executed.run_error.as_ref().map(|message| FileError {
                message: message.clone(),
                at: executed.location.as_ref().map(|loc| match &loc.file {
                    Some(f) => format!("{}:{}:{}", f, loc.line, loc.column),
                    None => format!("{}:{}:{}", file.display(), loc.line, loc.column),
                }),
            }),
        }
    }

    /// A file whose process gave no results: it crashed, was stopped, or
    /// could not start.
    fn failed(message: String) -> FileRun {
        FileRun {
            outcomes: Vec::new(),
            error: Some(FileError { message, at: None }),
        }
    }

    fn ran(&self) -> bool {
        !self.outcomes.is_empty() || self.error.is_some()
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "outcomes": self.outcomes.iter().map(|o| serde_json::json!({
                "name": o.name, "error": o.error, "ms": o.ms, "module": o.module,
            })).collect::<Vec<_>>(),
            "error": self.error.as_ref().map(|e| serde_json::json!({
                "message": e.message, "at": e.at,
            })),
        })
    }

    fn from_json(value: &serde_json::Value) -> Option<FileRun> {
        let text = |v: &serde_json::Value| v.as_str().map(str::to_string);
        let outcomes = value
            .get("outcomes")?
            .as_array()?
            .iter()
            .map(|o| {
                Some(TestOutcome {
                    name: text(o.get("name")?)?,
                    error: o.get("error").and_then(text),
                    ms: o.get("ms").and_then(|v| v.as_f64()).unwrap_or(0.0),
                    module: o.get("module").and_then(text),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let error = match value.get("error") {
            Some(e) if !e.is_null() => Some(FileError {
                message: text(e.get("message")?)?,
                at: e.get("at").and_then(text),
            }),
            _ => None,
        };
        Some(FileRun { outcomes, error })
    }
}

/// The human report as the run goes: the totals, every failure to list
/// again at the end, the slowest blocks under `--times`.
struct Human<'a> {
    options: &'a Options,
    verbose: bool,
    passed: usize,
    failed: usize,
    file_errors: usize,
    parse_errors: usize,
    /// `file: test` for each failure, with the place of its file in the
    /// run (`order`): the recap lists them in the files' order whatever
    /// order the files ended in.
    failures: Vec<(usize, String)>,
    order: usize,
    slowest: Vec<(f64, String, String)>,
    /// Anything printed above the totals (a quiet run that passes prints
    /// the totals alone).
    said_any: bool,
}

impl<'a> Human<'a> {
    fn new(options: &'a Options, verbose: bool) -> Self {
        Human {
            options,
            verbose,
            passed: 0,
            failed: 0,
            file_errors: 0,
            parse_errors: 0,
            failures: Vec::new(),
            order: 0,
            slowest: Vec::new(),
            said_any: false,
        }
    }

    fn heading(&mut self, file: &Path) {
        println!("{}", file.display().to_string().bright_blue());
        self.said_any = true;
    }

    /// A file that fails to parse is a real error, not "no tests here":
    /// silently skipping it lets a syntax error in a test file pass CI.
    fn parse_error(&mut self, file: &Path, message: &str) {
        self.parse_errors += 1;
        let name = file.display().to_string();
        if self.verbose {
            println!("  {} {}", "✗".red().bold(), name);
        } else {
            println!(
                "  {} {}",
                "✗".red().bold(),
                format!("{}: parse error", name).bold()
            );
        }
        println!("      {}", message.red());
        self.failures
            .push((self.order, format!("{}: parse error", name)));
        self.said_any = true;
    }

    /// One file's results. `named`: its heading is out already (verbose).
    /// `output`: what the file printed, when it was held; quiet, it is
    /// shown only under the file's failures, and verbose under its
    /// heading.
    fn file(&mut self, file: &Path, run: &FileRun, output: Option<&str>, mut named: bool) {
        let name = file.display().to_string();
        let output = output.filter(|o| !o.trim().is_empty());
        if self.verbose
            && let Some(out) = output
        {
            if !named {
                self.heading(file);
                named = true;
            }
            print!("{}", out);
            if !out.ends_with('\n') {
                println!();
            }
        }
        for outcome in &run.outcomes {
            let took = if self.options.times {
                format!("  {}", format!("{:.0} ms", outcome.ms).dimmed())
            } else {
                String::new()
            };
            if self.options.times {
                self.slowest
                    .push((outcome.ms, outcome.name.clone(), name.clone()));
            }
            match &outcome.error {
                None => {
                    self.passed += 1;
                    if self.verbose {
                        if !named {
                            self.heading(file);
                            named = true;
                        }
                        println!("  {} {}{}", "✓".green(), outcome.name, took);
                    }
                }
                Some(msg) => {
                    self.failed += 1;
                    self.failures
                        .push((self.order, format!("{}: {}", name, outcome.name)));
                    if self.verbose {
                        if !named {
                            self.heading(file);
                            named = true;
                        }
                        println!("  {} {}{}", "✗".red().bold(), outcome.name.bold(), took);
                    } else {
                        println!(
                            "  {} {}{}",
                            "✗".red().bold(),
                            format!("{}: {}", name, outcome.name).bold(),
                            took
                        );
                    }
                    println!("      {}", msg.red());
                    self.said_any = true;
                }
            }
        }

        // An error outside any test block (setup code failed) is its own
        // failure — the file's tests can't be trusted to have all run.
        if let Some(e) = &run.error {
            self.file_errors += 1;
            self.failures
                .push((self.order, format!("{}: file error", name)));
            if self.verbose {
                // the error is this file's: its heading comes first (OL-349)
                if !named {
                    self.heading(file);
                }
                println!("  {} {}", "✗".red().bold(), "file error".bold());
            } else {
                println!(
                    "  {} {}",
                    "✗".red().bold(),
                    format!("{}: file error", name).bold()
                );
            }
            println!("      {}", e.message.red());
            // Name the statement that ran: a top-level effect the module
            // author did not expect `olang test` to execute (a `mount`, a
            // timer) is the usual cause, and "file error" alone sends them
            // looking at the test blocks instead.
            if let Some(at) = &e.at {
                println!(
                    "      {}",
                    format!(
                        "at {} — a top-level statement outside any test block; guard \
                         effects that only make sense when run (`if dom.available()`, a \
                         `main` the runner never calls), or move them below the tests",
                        at
                    )
                    .dimmed()
                );
            }
            self.said_any = true;
        }

        // Quiet, what a file prints is still the program's (the 1.x
        // promise): a file that passes shows it as printed, one that fails
        // shows it under its failures.
        let failed = run.error.is_some() || run.outcomes.iter().any(|o| o.error.is_some());
        if !self.verbose
            && let Some(out) = output
        {
            if failed {
                println!("  {}", format!("output of {}:", name).dimmed());
                for line in out.lines() {
                    println!("    {}", line);
                }
            } else {
                print!("{}", out);
                if !out.ends_with('\n') {
                    println!();
                }
            }
            self.said_any = true;
        }
    }

    /// The end of the report: the failures again, one line of totals, the
    /// slowest blocks. Answers the exit code.
    fn finish(mut self, end: &RunEnd) -> i32 {
        let none_ran = self.options.fail_if_none && self.passed + self.failed == 0;
        if none_ran {
            eprintln!("olang test --fail-if-none: no test block ran");
        }
        if self.verbose || self.said_any || end.test_files == 0 {
            println!("{}", "─".repeat(40));
        }
        if end.test_files == 0 {
            println!(
                "  no test blocks found under {} ({} file{} scanned)",
                end.path.display(),
                end.scanned,
                if end.scanned == 1 { "" } else { "s" }
            );
            // Unparseable files still make the run fail, even with no test blocks.
            return if self.parse_errors > 0 || none_ran {
                1
            } else {
                0
            };
        }
        self.failures.sort_by_key(|(order, _)| *order);
        for (_, failure) in &self.failures {
            println!("  {} {}", "✗".red().bold(), failure);
        }
        let shown_files = if self.options.only.is_some() {
            end.files_ran
        } else {
            end.test_files
        };
        let summary = format!(
            "  {} passed, {} failed  ({} test file{}, {}ms)",
            self.passed,
            self.failed + self.file_errors,
            shown_files,
            if shown_files == 1 { "" } else { "s" },
            end.elapsed_ms
        );
        let failed = self.failed + self.file_errors + self.parse_errors > 0;
        if failed {
            println!("{}", summary.red().bold());
        } else {
            println!("{}", summary.green());
        }
        if let Some(only) = &self.options.only
            && self.passed + self.failed == 0
        {
            println!("  no test block's name contains {:?}", only);
        }
        if self.options.times && self.slowest.len() > 1 {
            self.slowest.sort_by(|a, b| b.0.total_cmp(&a.0));
            println!("  slowest:");
            for (ms, name, file) in self.slowest.iter().take(5) {
                println!("    {:>7.0} ms  {}  {}", ms, name, file.dimmed());
            }
        }
        if failed || none_ran { 1 } else { 0 }
    }
}

/// What the end of the human report needs besides the tallies.
struct RunEnd<'a> {
    path: &'a Path,
    scanned: usize,
    test_files: usize,
    files_ran: usize,
    elapsed_ms: u128,
}

/// What the program said while a capture was open, in order.
fn held_text(captured: crate::stdio::Captured) -> String {
    captured.into_iter().map(|(_, text)| text).collect()
}

/// `olang test a.ol tests/a_test.ol`: several files (or directories) in
/// one run — an editor's "this file and its tests" — each file once.
pub fn run_paths(paths: &[PathBuf], coverage: bool, show_missing: bool, options: &Options) -> i32 {
    // An `os.exit` a test reaches raises from here on instead of ending
    // the run (OL-351). The browser's runtime has no os module.
    #[cfg(feature = "native")]
    crate::stdlib::os::set_exit_raises(true);
    // A file's own process, started by a parallel run.
    #[cfg(feature = "native")]
    if let Some(report) = std::env::var_os(CHILD_REPORT) {
        return processes::run_child(paths, Path::new(&report), options);
    }
    let started = crate::clock::Instant::now();
    let path: &Path = match paths.first() {
        Some(p) => p,
        None => Path::new("."),
    };
    // A named file runs its own blocks; a directory runs every file in it
    // (an imported module's blocks once, as before).
    let own_blocks = paths.iter().all(|p| p.is_file());

    // Aggregated coverage across every test file: source path -> the set of
    // lines executed in it. Empty (and left untouched) unless `--coverage`.
    let mut coverage_hits: HashMap<String, BTreeSet<u32>> = HashMap::new();

    // A path the user named that doesn't exist is a mistake, not "no tests":
    // reporting success for a typo'd path lets CI pass over nothing.
    if let Some(missing) = paths.iter().find(|p| !p.exists()) {
        eprintln!("error: path not found: {}", missing.display());
        return 2;
    }
    let mut files = super::discover_sources(path);
    for more in paths.iter().skip(1) {
        for f in super::discover_sources(more) {
            let c = f.canonicalize().ok();
            if !files
                .iter()
                .any(|g| g == &f || (c.is_some() && g.canonicalize().ok() == c))
            {
                files.push(f);
            }
        }
    }
    // A dependency vendored inside the project (a path dependency below
    // its root) is walked past too, unless `--deps` asks for it.
    if !options.deps
        && let Ok(abs) = path.canonicalize()
        && let Some(root) = crate::pkg::manifest::Manifest::find_root(&abs)
        && let Ok(map) = crate::pkg::install(&root, &crate::pkg::InstallOptions::default())
    {
        let (_, dep_dirs) = project_scope(Some(&root), Some(&map));
        if !dep_dirs.is_empty() {
            files.retain(|f| {
                f.canonicalize()
                    .map(|c| !dep_dirs.iter().any(|d| c.starts_with(d)))
                    .unwrap_or(true)
            });
        }
    }

    // the JSON report's tallies (the human report keeps its own)
    let mut total_passed = 0usize;
    let mut total_failed = 0usize;
    let mut file_errors = 0usize;
    let mut parse_errors = 0usize;
    let mut test_files = 0usize;
    // the files whose blocks ran (under `--only`, not every file scanned: OL-397)
    let mut files_ran = 0usize;
    let json = options.json;
    // `--coverage` keeps the full listing: its report is the run's point.
    let verbose = options.verbose || coverage;
    let mut human = Human::new(options, verbose);

    let parser = Parser::new();
    // `--format json` says up front which files hold blocks and how many:
    // the files are parsed once, here, and the walk below reuses them.
    let mut parsed: HashMap<PathBuf, Result<crate::ast::Program, String>> = HashMap::new();
    if json {
        super::test_events::enable();
        super::test_events::set_aliases(paths);
        let mut with_tests = Vec::new();
        let mut count = 0usize;
        for file in &files {
            let Some(program) = read_program(&parser, file) else {
                continue;
            };
            if let Ok(p) = &program {
                let blocks = p
                    .statements
                    .iter()
                    .filter_map(|s| match s.unwrapped() {
                        Statement::TestDecl(t) => Some(t),
                        _ => None,
                    })
                    .filter(|t| options.only.as_deref().is_none_or(|o| t.name.contains(o)))
                    .count();
                if has_tests(p) {
                    with_tests.push(abs_name(file));
                    count += blocks;
                }
            } else {
                with_tests.push(abs_name(file));
            }
            parsed.insert(file.clone(), program);
        }
        super::test_events::run_started(&with_tests, count, options.only.as_deref());
    }
    // Every file the walk will visit: a module among them runs its blocks
    // as a file of its own, not again when another file imports it.
    let entries: std::sync::Arc<HashSet<PathBuf>> =
        std::sync::Arc::new(files.iter().filter_map(|f| f.canonicalize().ok()).collect());

    // More than one file to run, and more than one job: a process a file.
    #[cfg(feature = "native")]
    {
        let jobs = options.jobs.unwrap_or_else(processes::default_jobs).max(1);
        if !json && !coverage && jobs > 1 && files.len() > 1 {
            for file in &files {
                if let Some(program) = read_program(&parser, file) {
                    parsed.insert(file.clone(), program);
                }
            }
            let runnable = parsed
                .values()
                .filter(|p| {
                    p.as_ref()
                        .is_ok_and(|p| has_tests(p) && only_matches(p, options.only.as_deref()))
                })
                .count();
            if runnable > 1 {
                let mut line = LiveLine::none();
                let ran = processes::run_files(
                    &files,
                    &mut parsed,
                    &entries,
                    own_blocks,
                    jobs,
                    options,
                    &mut human,
                    &mut line,
                    live_wanted(options, coverage),
                    timings_path(path).as_deref(),
                );
                line.end();
                return match ran {
                    Ok((test_files, files_ran)) => human.finish(&RunEnd {
                        path,
                        scanned: files.len(),
                        test_files,
                        files_ran,
                        elapsed_ms: started.elapsed().as_millis(),
                    }),
                    Err(code) => code,
                };
            }
        }
    }

    // The live line, for a run in this process: the files are parsed
    // here to count those with blocks to run.
    let timings_at = (!coverage && !json).then(|| timings_path(path)).flatten();
    let kept = timings_at.as_deref().map(Timings::read).unwrap_or_default();
    let mut this_run = Timings::default();
    let mut line = LiveLine::none();
    if live_wanted(options, coverage) {
        let mut total = 0usize;
        let mut blocks = 0usize;
        let mut expected = Some(0.0f64);
        for file in &files {
            if !parsed.contains_key(file)
                && let Some(program) = read_program(&parser, file)
            {
                parsed.insert(file.clone(), program);
            }
            if let Some(Ok(p)) = parsed.get(file)
                && has_tests(p)
                && only_matches(p, options.only.as_deref())
            {
                total += 1;
                blocks += blocks_kept(p, options.only.as_deref());
                let known = file
                    .canonicalize()
                    .ok()
                    .and_then(|c| kept.files.get(&c).copied());
                expected = expected.zip(known).map(|(a, b)| a + b);
            }
        }
        line = LiveLine::start(State {
            files_total: total,
            blocks_total: blocks,
            pending_ms: expected,
            total_ms: expected,
            jobs: 1,
            ..State::default()
        });
        line.hear_blocks();
        // Ctrl-C ends the run as before, with the line cleared and the
        // cursor shown again.
        #[cfg(feature = "native")]
        let _ = ctrlc::set_handler(|| {
            use std::io::Write;
            let mut out = std::io::stdout();
            let _ = out.write_all(b"\r\x1b[2K\x1b[?25h");
            let _ = out.flush();
            std::process::exit(130);
        });
    }

    for file in &files {
        let program = match parsed.remove(file).or_else(|| read_program(&parser, file)) {
            Some(p) => p,
            None => continue,
        };
        let program = match program {
            Ok(p) => p,
            Err(e) => {
                parse_errors += 1;
                if json {
                    let fail = super::test_events::Failure {
                        message: e,
                        file: None,
                        line: None,
                        col: None,
                        frames: Vec::new(),
                        stmt: None,
                    };
                    super::test_events::file_done(&abs_name(file), 0, 0, Some(fail), "parse");
                } else {
                    line.above(|| human.parse_error(file, &e));
                }
                continue;
            }
        };
        if !has_tests(&program) {
            continue;
        }
        test_files += 1;
        // Under `--only` a file none of whose blocks match is not run at
        // all: its top-level code is not the test asked for, so its setup
        // error can neither fail the filtered run nor print under another
        // file's heading (OL-349). JSON still says what it left out.
        if !only_matches(&program, options.only.as_deref()) {
            if json {
                let name = abs_name(file);
                for s in &program.statements {
                    let line = match s {
                        Statement::Located { line, .. } => *line,
                        _ => 0,
                    };
                    if let Statement::TestDecl(t) = s.unwrapped() {
                        super::test_events::test_skipped(&name, &t.name, line);
                    }
                }
                super::test_events::file_done(&name, 0, 0, None, "error");
            }
            continue;
        }

        // Verbose, a file is named before it runs (under `--only`, when
        // one of its blocks ran); quiet, what it prints is held.
        let named = options.only.is_none() && verbose && !json;
        if named {
            human.heading(file);
        }
        let hold = !json && !verbose;
        let canonical = file.canonicalize().ok();
        let expected = canonical.as_ref().and_then(|c| kept.files.get(c).copied());
        line.update(|state| {
            state.running = vec![Slot::new(0, file.display().to_string(), expected)];
        });
        if hold {
            crate::stdio::capture_begin(None);
        }
        let file_started = crate::clock::Instant::now();
        let executed = execute_file(
            file,
            program,
            options,
            own_blocks,
            entries.clone(),
            coverage,
        );
        let output = hold.then(|| held_text(crate::stdio::capture_end()));
        let took = file_started.elapsed().as_secs_f64() * 1000.0;
        if let Some(c) = canonical
            && timings_at.is_some()
            && options.only.is_none()
        {
            this_run.files.insert(c, took);
        }
        line.update(|state| {
            state.running.clear();
            state.files_done += 1;
            state.passed += executed
                .results
                .iter()
                .filter(|o| o.error.is_none())
                .count();
            state.failed += executed
                .results
                .iter()
                .filter(|o| o.error.is_some())
                .count()
                + usize::from(executed.run_error.is_some());
            if let (Some(pending), Some(e)) = (state.pending_ms, expected) {
                state.pending_ms = Some((pending - e).max(0.0));
                state.done_ms += e;
            }
        });
        if !executed.results.is_empty() || executed.run_error.is_some() {
            files_ran += 1;
        }
        for call in &executed.calls {
            super::test_events::args(call);
        }

        // Fold this file's recorded lines into the run-wide tally. Keyed by
        // the file that owns each line, so a helper defined in one file and
        // exercised by a test in another lands under the file it lives in.
        if let Some(hits) = &executed.coverage {
            for (file, lines) in hits {
                coverage_hits
                    .entry(file.clone())
                    .or_default()
                    .extend(lines.iter().copied());
            }
        }

        if json {
            let file_passed = executed
                .results
                .iter()
                .filter(|o| o.error.is_none())
                .count();
            let file_failed = executed.results.len() - file_passed;
            total_passed += file_passed;
            total_failed += file_failed;
            let fail = executed.run_error.as_ref().map(|e| {
                let loc = executed.location.as_ref();
                super::test_events::Failure {
                    message: e.clone(),
                    file: loc.and_then(|l| l.file.clone()),
                    line: loc.map(|l| l.line),
                    col: loc.map(|l| l.column),
                    frames: loc.map(|l| l.call_stack.clone()).unwrap_or_default(),
                    stmt: None,
                }
            });
            file_errors += usize::from(fail.is_some());
            super::test_events::file_done(&abs_name(file), file_passed, file_failed, fail, "error");
        } else {
            line.above(|| {
                human.file(
                    file,
                    &FileRun::from_executed(file, &executed),
                    output.as_deref(),
                    named,
                )
            });
        }
    }
    line.end();
    if let Some(at) = &timings_at
        && !this_run.files.is_empty()
    {
        this_run.merge_into(at);
    }

    let elapsed = started.elapsed().as_millis();
    if json {
        let none_ran = options.fail_if_none && total_passed + total_failed == 0;
        let failed = total_failed + file_errors + parse_errors > 0 || none_ran;
        let code = if failed { 1 } else { 0 };
        super::test_events::finished(
            total_passed,
            total_failed + file_errors + parse_errors,
            test_files,
            elapsed,
            code,
        );
        return code;
    }
    let code = human.finish(&RunEnd {
        path,
        scanned: files.len(),
        test_files,
        files_ran,
        elapsed_ms: elapsed,
    });

    // Coverage is a report, not a gate: it never changes the exit code, so
    // a green suite with thin coverage still passes (and can be tightened
    // later). `--coverage-lines` additionally lists the uncovered lines.
    if coverage && test_files > 0 {
        super::coverage::print_report(&coverage_hits, show_missing);
    }
    code
}

/// Running each file in an `olang test` process of its own, several at
/// once.
#[cfg(feature = "native")]
mod processes {
    use super::*;
    use std::process::{Child, Command, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    /// Two jobs for every three cores. A test file is seldom one thread
    /// (the runtime's, and what the tests start), so a job a core
    /// oversubscribes the machine: Studio's suite took about 70 s at 18
    /// jobs on 18 cores and about 60 s at 12.
    pub(super) fn default_jobs() -> usize {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        (cores * 2).div_ceil(3).max(1)
    }

    /// A file's own process: run the one file in this process and write
    /// its results where the parent asked. Everything it prints goes to
    /// the parent's log of it.
    pub(super) fn run_child(paths: &[PathBuf], report: &Path, options: &Options) -> i32 {
        let entries: HashSet<PathBuf> = std::env::var_os(CHILD_ENTRIES)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|text| text.lines().map(PathBuf::from).collect())
            .unwrap_or_default();
        let own_blocks = std::env::var(CHILD_OWN_BLOCKS).is_ok_and(|v| v == "1");
        if let Some(events) = std::env::var_os(CHILD_EVENTS) {
            super::super::test_progress::events_to_file(Path::new(&events));
        }
        // The program's own `olang test` runs (a test of a test runner)
        // are runs of their own, not files of this one.
        unsafe {
            std::env::remove_var(CHILD_REPORT);
            std::env::remove_var(CHILD_ENTRIES);
            std::env::remove_var(CHILD_OWN_BLOCKS);
            std::env::remove_var(CHILD_EVENTS);
        }
        let Some(file) = paths.first() else {
            return 2;
        };
        let run = match read_program(&Parser::new(), file) {
            None => FileRun::failed(format!("cannot read {}", file.display())),
            Some(Err(e)) => FileRun::failed(e),
            Some(Ok(program)) => {
                let executed =
                    execute_file(file, program, options, own_blocks, Arc::new(entries), false);
                FileRun::from_executed(file, &executed)
            }
        };
        super::super::test_progress::events_off();
        let text = serde_json::to_string(&run.to_json()).unwrap_or_default();
        if std::fs::write(report, text).is_err() {
            eprintln!("olang test: cannot write {}", report.display());
            return 1;
        }
        0
    }

    /// A file's process under way.
    struct Running {
        job: usize,
        child: Child,
        started: Instant,
        /// How much of its events file has been read.
        events_read: u64,
    }

    /// Run the files with blocks a process each, `jobs` at a time, the
    /// longest first (by what each took last time), and report them
    /// through `human`: in the files' order, or with the live line, each
    /// as it ends. Answers the test files and the files whose blocks ran,
    /// or the exit code of a run that was interrupted.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run_files(
        files: &[PathBuf],
        parsed: &mut HashMap<PathBuf, Result<crate::ast::Program, String>>,
        entries: &HashSet<PathBuf>,
        own_blocks: bool,
        jobs: usize,
        options: &Options,
        human: &mut Human,
        line: &mut LiveLine,
        live: bool,
        timings_at: Option<&Path>,
    ) -> Result<(usize, usize), i32> {
        // What the report says, in the files' order: a parse error now, a
        // file's results once its process ends.
        enum Slot {
            ParseError(PathBuf, String),
            Job(usize),
        }
        let mut slots = Vec::new();
        let mut job_files: Vec<PathBuf> = Vec::new();
        let mut blocks_total = 0usize;
        let mut test_files = 0usize;
        for file in files {
            match parsed.remove(file) {
                None => {}
                Some(Err(e)) => slots.push(Slot::ParseError(file.clone(), e)),
                Some(Ok(program)) => {
                    if !has_tests(&program) {
                        continue;
                    }
                    test_files += 1;
                    if only_matches(&program, options.only.as_deref()) {
                        slots.push(Slot::Job(job_files.len()));
                        job_files.push(file.clone());
                        blocks_total += blocks_kept(&program, options.only.as_deref());
                    }
                }
            }
        }
        let job_slot: HashMap<usize, usize> = slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match s {
                Slot::Job(job) => Some((*job, i)),
                Slot::ParseError(..) => None,
            })
            .collect();

        // What each file took last time: the order to start them in (the
        // longest first, so none is left running alone at the end), and
        // what the line says is left.
        let kept = timings_at.map(Timings::read).unwrap_or_default();
        let expected: Vec<Option<f64>> = job_files
            .iter()
            .map(|f| {
                f.canonicalize()
                    .ok()
                    .and_then(|c| kept.files.get(&c).copied())
            })
            .collect();
        let start_order = super::super::test_plan::longest_first(&expected);
        let mut this_run = Timings::default();

        let scratch = std::env::temp_dir().join(format!(
            "olang-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let prepared = std::fs::create_dir_all(&scratch).and_then(|_| {
            let list: String = entries
                .iter()
                .map(|p| format!("{}\n", p.display()))
                .collect();
            std::fs::write(scratch.join("entries"), list)?;
            std::env::current_exe()
        });
        let exe = match prepared {
            Ok(exe) => exe,
            Err(e) => {
                eprintln!("olang test: cannot start the files' processes: {}", e);
                let _ = std::fs::remove_dir_all(&scratch);
                return Err(2);
            }
        };
        let log_of = |job: usize| scratch.join(format!("{}.log", job));
        let report_of = |job: usize| scratch.join(format!("{}.json", job));
        let events_of = |job: usize| scratch.join(format!("{}.events", job));

        // Ctrl-C (and a TERM or HUP) stops the files' processes: each is
        // in a process group of its own, so the terminal's interrupt
        // reaches this process alone.
        let interrupted = Arc::new(AtomicBool::new(false));
        {
            let flag = interrupted.clone();
            let _ = ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst));
        }
        let limit = std::env::var(FILE_TIMEOUT)
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_FILE_TIMEOUT_SECONDS);

        let spawn = |job: usize| -> std::io::Result<Child> {
            let log = std::fs::File::create(log_of(job))?;
            let mut command = Command::new(&exe);
            command.arg("test");
            if let Some(only) = &options.only {
                command.arg("--only").arg(only);
            }
            if options.deps {
                command.arg("--deps");
            }
            command
                .args(&options.child_args)
                .arg("--")
                .arg(&job_files[job])
                .env(CHILD_REPORT, report_of(job))
                .env(CHILD_ENTRIES, scratch.join("entries"))
                .env(CHILD_OWN_BLOCKS, if own_blocks { "1" } else { "0" })
                .stdin(Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log);
            if live {
                command.env(CHILD_EVENTS, events_of(job));
            }
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                command.process_group(0);
            }
            command.spawn()
        };

        // The live line: what is left is known when every file's time is.
        let all_known = expected.iter().all(|e| e.is_some());
        let expected_total: f64 = expected.iter().flatten().sum();
        if live {
            *line = LiveLine::start(State {
                files_total: job_files.len(),
                blocks_total,
                pending_ms: all_known.then_some(expected_total),
                total_ms: all_known.then_some(expected_total),
                jobs,
                ..State::default()
            });
            // a parse error is known now: it is said first
            for (i, slot) in slots.iter().enumerate() {
                if let Slot::ParseError(file, e) = slot {
                    human.order = i;
                    line.above(|| human.parse_error(file, e));
                }
            }
        }

        let mut done: Vec<Option<(FileRun, String)>> = (0..job_files.len()).map(|_| None).collect();
        let mut reported_job = vec![false; job_files.len()];
        let mut running: Vec<Running> = Vec::new();
        let mut next = 0usize;
        let mut reported = 0usize;
        let mut files_ran = 0usize;
        let mut last_events = Instant::now();
        // Blocks of an imported module (not a file of the run) count once,
        // as in one process: the first file reported that ran them.
        let mut module_blocks: HashSet<(String, String)> = HashSet::new();
        loop {
            while running.len() < jobs && next < job_files.len() {
                // Memory is short: start no more until some end (one
                // always runs).
                if !running.is_empty()
                    && super::super::test_plan::available_memory()
                        .is_some_and(|free| free < MEMORY_FLOOR)
                {
                    break;
                }
                let job = start_order[next];
                match spawn(job) {
                    Ok(child) => {
                        let name = job_files[job].display().to_string();
                        let expected = expected[job];
                        line.update(|state| {
                            if let Some(e) = expected {
                                state.pending_ms = state.pending_ms.map(|p| (p - e).max(0.0));
                            }
                            state
                                .running
                                .push(super::super::test_progress::Slot::new(job, name, expected));
                        });
                        running.push(Running {
                            job,
                            child,
                            started: Instant::now(),
                            events_read: 0,
                        })
                    }
                    Err(e) => {
                        done[job] = Some((
                            FileRun::failed(format!("could not start the file's process: {}", e)),
                            String::new(),
                        ))
                    }
                }
                next += 1;
            }
            if interrupted.load(Ordering::SeqCst) {
                line.end();
                stop_all(&mut running);
                let _ = std::fs::remove_dir_all(&scratch);
                eprintln!("olang test: interrupted");
                return Err(130);
            }
            // what the running processes' blocks are doing, for the line
            if live && last_events.elapsed() >= Duration::from_millis(40) {
                last_events = Instant::now();
                for r in running.iter_mut() {
                    let fresh = read_events(&events_of(r.job), &mut r.events_read);
                    if fresh.is_empty() {
                        continue;
                    }
                    let id = r.job;
                    line.update(|state| {
                        if let Some(slot) = state.running.iter_mut().find(|s| s.id == id) {
                            for text in fresh.lines() {
                                if let Some((kind, block)) =
                                    super::super::test_progress::parse_event(text)
                                {
                                    slot.event(kind, block);
                                }
                            }
                        }
                    });
                }
            }
            let mut i = 0;
            while i < running.len() {
                let finished = match running[i].child.try_wait() {
                    Ok(Some(status)) => Some(Ok(status)),
                    Ok(None) if limit > 0 && running[i].started.elapsed().as_secs() >= limit => {
                        stop(&mut running[i].child);
                        Some(Err(limit))
                    }
                    Ok(None) => None,
                    Err(e) => {
                        stop(&mut running[i].child);
                        Some(Ok(exit_of(e)))
                    }
                };
                let Some(finished) = finished else {
                    i += 1;
                    continue;
                };
                let ended = running.swap_remove(i);
                let job = ended.job;
                let took = ended.started.elapsed().as_secs_f64() * 1000.0;
                let output = std::fs::read(log_of(job))
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                let report = std::fs::read_to_string(report_of(job))
                    .ok()
                    .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                    .and_then(|v| FileRun::from_json(&v));
                let run = match (finished, report) {
                    (Err(seconds), _) => FileRun::failed(format!(
                        "stopped after {} s: the file's process ran past {}'s limit",
                        seconds, FILE_TIMEOUT
                    )),
                    (Ok(_), Some(run)) => run,
                    (Ok(status), None) => FileRun::failed(format!(
                        "the file's process ended without its results ({})",
                        status
                    )),
                };
                // what a file took, kept for the next run's plan (not
                // under --only, whose files run only some of their blocks)
                if options.only.is_none()
                    && run.ran()
                    && let Ok(canonical) = job_files[job].canonicalize()
                {
                    this_run.files.insert(canonical, took);
                }
                let expected = expected[job];
                line.update(|state| {
                    state.running.retain(|s| s.id != job);
                    state.files_done += 1;
                    state.done_ms += expected.unwrap_or(0.0);
                    state.passed += run.outcomes.iter().filter(|o| o.error.is_none()).count();
                    state.failed += run.outcomes.iter().filter(|o| o.error.is_some()).count()
                        + usize::from(run.error.is_some());
                });
                done[job] = Some((run, output));
            }

            // Say the files that are done: with the line, each as it ends;
            // without, in order, up to the first that is not.
            let mut say = |job: usize, human: &mut Human, mut run: FileRun, output: String| {
                if run.ran() {
                    files_ran += 1;
                }
                run.outcomes.retain(|o| match &o.module {
                    Some(m) => module_blocks.insert((m.clone(), o.name.clone())),
                    None => true,
                });
                let file = &job_files[job];
                let named = options.only.is_none() && human.verbose;
                human.order = job_slot.get(&job).copied().unwrap_or(0);
                line.above(|| {
                    if named {
                        human.heading(file);
                    }
                    human.file(file, &run, Some(&output), named);
                });
            };
            let all_started = running.is_empty() && next >= job_files.len();
            if live {
                for job in 0..job_files.len() {
                    if !reported_job[job]
                        && let Some((run, output)) = done[job].take()
                    {
                        reported_job[job] = true;
                        say(job, human, run, output);
                    }
                }
                if all_started && reported_job.iter().all(|r| *r) {
                    break;
                }
            } else {
                while reported < slots.len() {
                    match &slots[reported] {
                        Slot::ParseError(file, e) => {
                            human.order = reported;
                            human.parse_error(file, e)
                        }
                        Slot::Job(job) => {
                            let Some((run, output)) = done[*job].take() else {
                                break;
                            };
                            say(*job, human, run, output);
                        }
                    }
                    reported += 1;
                }
                if all_started && reported == slots.len() {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_dir_all(&scratch);
        if let Some(at) = timings_at
            && !this_run.files.is_empty()
        {
            this_run.merge_into(at);
        }
        Ok((test_files, files_ran))
    }

    /// What a file's events file holds past `read`, whole lines only.
    fn read_events(path: &Path, read: &mut u64) -> String {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(mut file) = std::fs::File::open(path) else {
            return String::new();
        };
        if file.seek(SeekFrom::Start(*read)).is_err() {
            return String::new();
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return String::new();
        }
        let Some(end) = bytes.iter().rposition(|b| *b == b'\n') else {
            return String::new();
        };
        bytes.truncate(end + 1);
        *read += bytes.len() as u64;
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// The status a process that could not be waited on is said to end
    /// with.
    fn exit_of(e: std::io::Error) -> std::process::ExitStatus {
        eprintln!("olang test: lost a file's process: {}", e);
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            std::process::ExitStatus::from_raw(1 << 8)
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::ExitStatusExt;
            std::process::ExitStatus::from_raw(1)
        }
    }

    /// Stop a file's process and what it started (its process group).
    fn stop(child: &mut Child) {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    /// An interrupt: pass it on to every file's process group, give them a
    /// moment to end, then stop what is left.
    fn stop_all(running: &mut [Running]) {
        #[cfg(unix)]
        for r in running.iter() {
            unsafe {
                libc::kill(-(r.child.id() as i32), libc::SIGINT);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline
            && running
                .iter_mut()
                .any(|r| matches!(r.child.try_wait(), Ok(None)))
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        for r in running.iter_mut() {
            stop(&mut r.child);
        }
    }
}
