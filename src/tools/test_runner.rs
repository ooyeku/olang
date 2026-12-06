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
//! The report is quiet by default: a passing file says nothing, and what a
//! file prints while it runs is held and shown only under its failures.
//! The run ends with every failed test again and one line of totals.
//! `--verbose` lists every block as it runs, with the program's output as
//! it comes.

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
}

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
    /// `file: test` for each failure, in the order they were reported.
    failures: Vec<String>,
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
        self.failures.push(format!("{}: parse error", name));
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
                    self.failures.push(format!("{}: {}", name, outcome.name));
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
            self.failures.push(format!("{}: file error", name));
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

        let failed = run.error.is_some() || run.outcomes.iter().any(|o| o.error.is_some());
        if !self.verbose
            && failed
            && let Some(out) = output
        {
            println!("  {}", format!("output of {}:", name).dimmed());
            for line in out.lines() {
                println!("    {}", line);
            }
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
        for failure in &self.failures {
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
                    human.parse_error(file, &e);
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
        if hold {
            crate::stdio::capture_begin(None);
        }
        let executed = execute_file(
            file,
            program,
            options,
            own_blocks,
            entries.clone(),
            coverage,
        );
        let output = hold.then(|| held_text(crate::stdio::capture_end()));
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
            human.file(
                file,
                &FileRun::from_executed(file, &executed),
                output.as_deref(),
                named,
            );
        }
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
