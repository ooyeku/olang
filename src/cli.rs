//! The `olang` command line: every command, the REPL, and running a
//! program. `src/main.rs` calls [`main`]; so does a project's own olang
//! (`olang ext build`), after installing the project's Rust extensions.

use clap::{Parser, Subcommand};
use colored::*;
use std::path::PathBuf;
use std::process;

use crate::{
    log::{Logger, init_logger},
    parallel::{initialize_parallelization, set_parallel_threshold},
    parser::{ErrorSuggestion, Parser as OlangParser, SuggestionSeverity},
    repl::Repl,
};

/// olang command-line interface.
///
/// The bare form runs a program: `olang script.ol [args...]`, or drops into
/// the REPL when no file is given. Everything else is a named command
/// (`olang inspect`, `olang build`, `olang check`, …) listed under Commands.
///
/// Design note: olang is file-first, like `python` and `node` — `olang
/// script.ol` runs a file directly. A word that isn't a known command and
/// isn't a flag is taken as a file to run, so `olang report.ol` and `olang
/// ./build` still run those files even though `build` is a command.
#[derive(Parser)]
#[command(name = "olang")]
#[command(version)]
#[command(
    about = "olang — the Open Language. Run programs, inspect binaries, and prove what code does."
)]
#[command(long_about = None)]
#[command(subcommand_help_heading = "Commands")]
#[command(
    override_usage = "olang [RUN OPTIONS] <FILE> [ARGS]...\n       olang <COMMAND> [ARGS]...\n       olang                       (starts the REPL)"
)]
#[command(after_help = "Examples:
  olang app.ol                 Run a program
  olang app.ol --port 8080     Run, passing --port 8080 to the program
  olang --watch app.ol         Re-run on every save
  olang --deny net app.ol      Run with the network capability withheld
  olang check src/             Type-check a directory
  olang build app.ol -o app    Compile to a self-contained binary
  olang inspect app --source   Print the source embedded in a built binary
  olang inspect app --caps     Show a built binary's capability grant
  olang record app.ol          Run and record inputs to app.olt
  olang replay app.olt         Re-run that recording bit-for-bit
  olang <command> --help       Full help for any command

Run options apply to `olang <file>` and `olang run <file>`. Every command
also honors the OLANG_DENY environment variable. Full reference: docs/tooling.md")]
struct Cli {
    /// Run without the REPL
    #[arg(short, long, help_heading = "Run options")]
    batch: bool,

    /// Print more about what olang is doing
    #[arg(short, long, help_heading = "Run options")]
    verbose: bool,

    /// Show where the start of a run goes: each module found and where,
    /// timed landmarks, and what was compiled (as OLANG_BOOT_TRACE=1)
    #[arg(long, help_heading = "Run options")]
    trace: bool,

    /// Run on the interpreter alone, with the bytecode tier and JIT off
    #[arg(long, help_heading = "Run options")]
    no_ovm: bool,

    /// Run the whole program on a spawned task instead of the main thread,
    /// the way every http worker and `spawn` body runs. `olang bench
    /// --in-task` uses it to compare a task's speed with the main thread's
    #[arg(long, help_heading = "Run options")]
    in_task: bool,

    /// Print bytecode-tier statistics at exit. With `=json[:PATH]`, write
    /// per-function statistics as JSON instead (calls and time per tier,
    /// deopts, refusals, pins), to PATH or ovm-stats.json.
    /// `OLANG_OVM_STATS=json[:PATH]` does the same for any command
    #[arg(
        long,
        help_heading = "Run options",
        value_name = "json[:PATH]",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "text"
    )]
    ovm_stats: Option<String>,

    /// Write live process stats to DIR/<pid>.json while the program runs,
    /// and sample its stacks while DIR/attach exists (an editor attaches by
    /// creating that file). `OLANG_PROFILE_LIVE=DIR` does the same and also
    /// reaches any child processes
    #[arg(long, value_name = "DIR", help_heading = "Run options")]
    profile_live: Option<PathBuf>,

    /// Re-run a sample of JIT-compiled calls on the bytecode VM and compare
    /// the results bit for bit; a difference aborts with a report. RATE is
    /// the share of calls checked, from 0 to 1 (1 checks every call).
    /// Compiled code never changes its caller's state, so the re-run has no
    /// visible effect beyond the time it takes
    #[arg(long, value_name = "RATE", help_heading = "Run options")]
    verify_tiers: Option<f64>,

    /// Re-run the file whenever any .ol or .olmd file in its directory changes
    /// (place before the file: `olang --watch script.ol`)
    #[arg(long, help_heading = "Run options")]
    watch: bool,

    /// Use at most N threads for parallel work. OLANG_PARALLELISM sets the
    /// same
    #[arg(long, value_name = "N", help_heading = "Run options")]
    ovm_parallelism: Option<usize>,

    /// Compile a function to bytecode after N calls (50 when no value is
    /// given). Functions the tier cannot compile stay on the interpreter
    #[arg(long, value_name = "N", num_args = 0..=1, require_equals = true, default_missing_value = "50", help_heading = "Run options")]
    ovm_tier: Option<u32>,

    /// Withhold capabilities for this run, on top of any manifest: a comma
    /// list of fs, fs-write, net, proc, db, env (for example --deny
    /// net,fs-write). OLANG_DENY sets the same
    #[arg(long, value_name = "CAPS", help_heading = "Run options")]
    deny: Option<String>,

    /// Set a notebook parameter (`.olmd`) as NAME=VALUE, overriding the
    /// default in its front matter. VALUE is read as an olang literal when
    /// it is one, and as a string otherwise. Repeatable, and may also follow
    /// the notebook (`olang run x.olmd --param region=west`)
    #[arg(
        long = "param",
        value_name = "NAME=VALUE",
        help_heading = "Run options"
    )]
    param: Vec<String>,

    /// Run a notebook once for each parameter set: NAME=A,B,C (each value of
    /// one parameter or control cell) or a file of sets (.json, .yaml, or
    /// .csv with one set per row). Each run is its own process, printed
    /// under a line naming its set; the exit code is the first failure's
    #[arg(
        long = "for",
        value_name = "NAME=A,B,… | SETS",
        help_heading = "Run options"
    )]
    for_each: Option<String>,

    /// Record this run's nondeterministic inputs to a portable .olt trace.
    /// Replay it bit-for-bit later with `olang replay <trace>`.
    #[arg(long, value_name = "TRACE.olt", help_heading = "Run options")]
    record: Option<String>,

    /// Report which capabilities the program used, then print the smallest
    /// [capabilities] manifest that would let it run
    #[arg(long, help_heading = "Run options")]
    trace_caps: bool,

    /// The deepest a call stack may grow before the run stops with
    /// "maximum call depth exceeded" (default 100000, on every tier)
    #[arg(long, value_name = "N", help_heading = "Run options")]
    max_depth: Option<usize>,

    /// With --trace-caps, write the suggested [capabilities] block into the
    /// package's olang.toml instead of only printing it. Never overwrites an
    /// existing [capabilities] block.
    #[arg(long, help_heading = "Run options")]
    write: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

/// olang's named commands. The catch-all `External` variant is how the
/// file-first form (`olang script.ol`) reaches the runner: any leading word
/// that is neither a known command nor a flag is treated as a file path,
/// with the rest passed through as the program's argv.
#[derive(Subcommand)]
enum Commands {
    /// Print a shell completion script (zsh, bash, fish, elvish)
    Completions {
        /// The shell to generate for
        shell: clap_complete::Shell,
    },
    /// Run a program (the explicit form of `olang <file>`)
    Run {
        /// Program to execute
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// Arguments passed to the program, readable via os.args()
        #[arg(
            value_name = "ARGS",
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        args: Vec<String>,
    },

    /// Start the interactive REPL (the explicit form of bare `olang`)
    Repl {
        /// Serve the REPL to an editor instead: line-delimited JSON over
        /// stdio (evaluate, values by handle, interrupt, reload, render a
        /// Loom view) — docs/tooling.md
        #[arg(long)]
        serve: bool,
        /// With --serve: the session is this notebook's kernel — its params
        /// bound, its front matter's grant applied, its folder the working
        /// directory, and an `eval` with `cell` a cell's (docs/tooling.md)
        #[arg(long, value_name = "NOTEBOOK", requires = "serve")]
        notebook: Option<PathBuf>,
    },

    /// Check a project for problems
    ///
    /// Looks at the manifest, its dependencies, the lock, the browser
    /// runtime this binary carries, and stale runtime copies.
    Doctor {
        /// The project directory (default: the current directory's project)
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
    },

    /// Type-check programs without running them
    Check {
        /// Files or directories to check (default: current directory)
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Also run project lints written as olang functions over the meta AST
        #[arg(long, value_name = "RULES.ol")]
        rules: Option<PathBuf>,
        /// Apply the rewrites whose meaning is unambiguous (today: template
        /// escapes), then report what remains
        #[arg(long)]
        fix: bool,
        /// Compile every function under the bytecode tier's rules and list
        /// what it refuses, with the reason (a refused function runs on
        /// the tree-walker)
        #[arg(long)]
        tier: bool,
        /// `json`: every file's problems as the language server publishes
        /// them (severity, rule, range, message, tags); with --tier, every
        /// function with its verdict, reason, reason code, line and pin
        /// (docs/tooling.md)
        #[arg(long, value_name = "text|json", default_value = "text")]
        format: String,
        /// A notebook's param (`.olmd`) as NAME=VALUE, overriding its
        /// front matter's default (repeatable)
        #[arg(long = "param", value_name = "NAME=VALUE")]
        params: Vec<String>,
        /// Also compare the package's public surface with an earlier
        /// version's (a git tag or revision, `v` prefix tried, or a folder
        /// holding it) and report each `@stable` item removed or changed
        #[arg(long, value_name = "VERSION")]
        against: Option<String>,
    },

    /// Evaluate a line of source and print its value
    ///
    /// Works as the REPL would. Shelf libraries resolve from the current
    /// directory's project.
    Eval {
        /// olang source: the last expression's value is printed
        #[arg(value_name = "SOURCE")]
        source: String,
    },

    /// What holds the heap, by allocation site: show a snapshot, diff two,
    /// or run a program with the heap profile on
    #[command(
        after_help = "Snapshots come from runtime.heap_write(path), or from OLANG_HEAP=1 with OLANG_HEAP_DIR=dir (one every OLANG_HEAP_EVERY seconds).\n\n  olang memory run app.ol          run it, then show what it holds by site\n  olang memory show snap.json      what one snapshot holds\n  olang memory diff a.json b.json  what grew from a to b\n  olang memory diff DIR            what grew from a folder's first snapshot to its newest"
    )]
    Memory {
        /// `run`, `show` or `diff`
        #[arg(value_name = "ACTION")]
        action: String,
        /// A program (run), a snapshot (show), two snapshots or a folder
        /// of them (diff); then the program's arguments
        #[arg(
            value_name = "ARGS",
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        args: Vec<String>,
        /// How many sites to list (default 25)
        #[arg(long, value_name = "N", default_value_t = 25)]
        top: usize,
        /// `text` or `json`
        #[arg(long, value_name = "FORMAT", default_value = "text")]
        format: String,
        /// With `run`: bytes between samples (default 512k; smaller sees
        /// smaller sites and costs more)
        #[arg(long, value_name = "BYTES")]
        rate: Option<String>,
    },

    /// Run a program under the sampling profiler
    Profile {
        /// Program to execute
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// Sampling interval in microseconds (default 1000, once a millisecond)
        #[arg(long, value_name = "US", default_value_t = 1000)]
        interval: u64,
        /// How many functions to list (default 20)
        #[arg(long, value_name = "N", default_value_t = 20)]
        top: usize,
        /// `text` (the report) or `json` (the profile as data: frames with
        /// their files and lines, every path with each frame's tier, the
        /// functions, folded stacks, and the process's series)
        #[arg(long, value_name = "FORMAT", default_value = "text")]
        format: String,
        /// With `--format json`: write the document here instead of stdout
        #[arg(short, long = "output", value_name = "PATH")]
        out: Option<PathBuf>,
        /// With `--format json`: write a snapshot to DIR/<pid>.json while
        /// the program runs (an editor draws it live)
        #[arg(long, value_name = "DIR")]
        live: Option<PathBuf>,
        /// Milliseconds between live snapshots (default 500)
        #[arg(long, value_name = "MS", default_value_t = 500)]
        live_every: u64,
        /// Arguments passed to the program, readable via os.args()
        #[arg(
            value_name = "ARGS",
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        args: Vec<String>,
    },

    /// Format source files in place (or check formatting)
    Fmt {
        /// Files or directories to format (default: current directory)
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Report which files would change and exit non-zero; write nothing
        #[arg(long)]
        check: bool,
    },

    /// Rewrite programs to a newer idiom
    ///
    /// `olang fix maps`: `map_get(x, "k")`
    /// becomes `x.k` and `map_get_or(x, "k", d)` becomes `x.k ?? d`, layout
    /// and comments kept; a default that may have an effect is flagged, not
    /// rewritten. `olang fix guards`: `if x == () => ()
    /// else => x.f` becomes `x.f`, and `x != () && x.f == v` becomes
    /// `x.f == v`. `olang fix defaults`: `if x == () => d else => x` becomes
    /// `x ?? d`. `olang fix first-last`: a length-guarded `xs[len(xs) - 1]`
    /// or `xs[0]` becomes `last(xs)` or `first(xs)`. `olang fix units`:
    /// `to_int(math.floor(e))` becomes `math.floor(e)`.
    Fix {
        /// What to fix: `maps`, `guards`, `defaults`, `first-last`,
        /// `units`
        #[arg(value_name = "WHAT")]
        what: String,
        /// Files or directories (default: current directory)
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Report what would change and exit non-zero; write nothing
        #[arg(long)]
        check: bool,
        /// Print what would change and every candidate left, with why;
        /// write nothing (guards, defaults, first-last, units)
        #[arg(long)]
        dry_run: bool,
        /// A file or directory to leave untouched (repeatable)
        #[arg(long, value_name = "PATH")]
        skip: Vec<PathBuf>,
    },

    /// Discover and run test blocks
    Test {
        /// Files or directories to test (default: current directory)
        #[arg(value_name = "PATH")]
        path: Vec<PathBuf>,
        /// Report line coverage
        #[arg(long)]
        coverage: bool,
        /// Report coverage and list each file's uncovered lines (implies --coverage)
        #[arg(long)]
        coverage_lines: bool,
        /// Re-run the tests whenever a .ol or .olmd file under the target changes
        #[arg(long)]
        watch: bool,
        /// Run only the test blocks whose name contains this text
        #[arg(long, value_name = "SUBSTRING")]
        only: Option<String>,
        /// Print each block's milliseconds, and the slowest five at the end
        #[arg(long)]
        times: bool,
        /// Also run the test blocks of the project's dependencies (shelf and
        /// lock packages, the runtime's embedded modules) as they are imported
        #[arg(long)]
        deps: bool,
        /// `text` (the default), or `json`: line-delimited events as the run
        /// goes, for an editor (docs/tooling.md)
        #[arg(long, value_name = "FORMAT", default_value = "text")]
        format: String,
        /// With `--format json`: after each file, the last call its test
        /// blocks made to each of the project's functions, the arguments as
        /// olang source (`args` events; an editor binds a function's
        /// parameters from them)
        #[arg(long)]
        record_args: bool,
        /// Exit 1 when no test block ran (no file has one, or --only
        /// matched none) instead of passing over nothing
        #[arg(long)]
        fail_if_none: bool,
        /// A notebook's param (`.olmd`) as NAME=VALUE, overriding its
        /// front matter's default (repeatable)
        #[arg(long = "param", value_name = "NAME=VALUE")]
        params: Vec<String>,
        /// Seeds each sim test block runs (a block that runs worlds; default 3)
        #[arg(long, value_name = "N")]
        seeds: Option<u64>,
        /// List every test block as it runs, passing or not, with what the
        /// files print as they print it (by default only failures are
        /// listed, and a file's prints show when it ends)
        #[arg(short, long)]
        verbose: bool,
        /// How many test files run at once, each in a process of its own
        /// (default: two for every three cores; 1 runs them one after
        /// another in this process)
        #[arg(short, long, value_name = "N")]
        jobs: Option<usize>,
    },

    /// Compile a program to a self-contained executable
    Build {
        /// Program to compile
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// Output path (default: the program's file stem)
        #[arg(short, long, value_name = "OUT")]
        output: Option<PathBuf>,
        /// An application: carry every module the program uses (its own
        /// and its dependencies') and the assets its packages declare
        /// (`assets` in olang.toml), so it runs where none of them exist
        #[arg(long)]
        app: bool,
        /// Write the program alone to this file, without the runtime: a
        /// macOS application's Contents/Resources/app.olb, beside a plain
        /// (signable) runtime in Contents/MacOS
        #[arg(long, value_name = "FILE")]
        payload: Option<PathBuf>,
        /// Ship this tier profile (a `.warm` file a run of the program
        /// left, `ovm::warm`), so the built program's first run starts
        /// with its hot functions compiled. Without it nothing of the
        /// build machine's runs goes in, and the same sources build the
        /// same bytes
        #[arg(long, value_name = "FILE")]
        warm: Option<PathBuf>,
    },

    /// Inspect a built binary: embedded source, manifest, capabilities, provenance
    Inspect {
        /// The built binary to inspect
        #[arg(value_name = "BINARY")]
        binary: PathBuf,
        /// Print the embedded source
        #[arg(long)]
        source: bool,
        /// Print the embedded olang.toml manifest
        #[arg(long)]
        manifest: bool,
        /// Print the embedded olang.lock lockfile
        #[arg(long)]
        lockfile: bool,
        /// Print the resolved capability grant
        #[arg(long)]
        caps: bool,
        /// Re-verify every embedded checksum and exit non-zero on mismatch
        #[arg(long)]
        verify: bool,
        /// Prove the binary was built from the source tree in DIR
        #[arg(long, value_name = "DIR")]
        against: Option<PathBuf>,
        /// Extract embedded source/manifest/lockfile into DIR
        #[arg(short, long, value_name = "DIR")]
        output: Option<PathBuf>,
        /// `text` (the summary) or `json` (the same as data, with every
        /// check's verdict)
        #[arg(long, value_name = "FORMAT", default_value = "text")]
        format: String,
    },

    /// Show the capability grant a program or built binary carries
    Caps {
        /// A source file, package directory, or built binary (default: current directory)
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
        /// `text` or `json` (the grant as data)
        #[arg(long, value_name = "FORMAT", default_value = "text")]
        format: String,
    },

    /// Run a program and record its nondeterministic inputs to a .olt trace
    Record {
        /// Program to run and record
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// Trace to write (default: the program's path with a .olt extension)
        #[arg(short, long, value_name = "TRACE.olt")]
        output: Option<PathBuf>,
        /// Arguments passed to the program
        #[arg(
            value_name = "ARGS",
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        args: Vec<String>,
    },

    /// Replay a recorded .olt timeline bit-for-bit
    Replay {
        /// The recorded trace to replay
        #[arg(value_name = "TRACE.olt")]
        trace: PathBuf,
        /// Arguments passed to the replayed program
        #[arg(
            value_name = "ARGS",
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        args: Vec<String>,
    },

    /// Run a program in a simulated world: a virtual clock and a seeded scheduler
    Sim {
        /// The program to run as the world's main program (or a file that
        /// builds worlds); `shrink PLAN` shrinks a saved plan further;
        /// `view PLAN` (or `view FILE --seed S`) draws a run as a timeline
        #[arg(value_name = "FILE")]
        file: Option<PathBuf>,
        /// With `shrink`: the plan file to shrink; with `view`: the plan,
        /// or the file to run with --seed
        #[arg(value_name = "PLAN")]
        target: Option<PathBuf>,
        /// The seed to run (with --seeds: the first of them; default 1)
        #[arg(long, value_name = "S")]
        seed: Option<u64>,
        /// Run this many seeds in turn and report the ones that fail
        #[arg(long, value_name = "N")]
        seeds: Option<u64>,
        /// Stop when this much virtual time has passed (6h, 30m, 10s, 250ms)
        #[arg(long = "for", value_name = "DURATION")]
        run_for: Option<String>,
        /// Print every event of the run (with --seed)
        #[arg(long)]
        events: bool,
        /// Yield points a run may take before it is called a livelock
        #[arg(long, value_name = "N")]
        max_steps: Option<u64>,
        /// Run seeds in this many worker processes (results are the same for any J)
        #[arg(long, value_name = "J")]
        jobs: Option<usize>,
        /// Minimise the first failing seed's faults and schedule, and save it under .sim/
        #[arg(long)]
        shrink: bool,
        /// Runs the shrinker may spend (default 300)
        #[arg(long, value_name = "N")]
        shrink_budget: Option<usize>,
        /// Replay a saved plan (.sim/<seed>.simplan) bit for bit
        #[arg(long, value_name = "PLAN")]
        replay: Option<PathBuf>,
        /// Serve seeds on stdin and results on stdout (used by --jobs)
        #[arg(long, hide = true)]
        worker: bool,
        /// With `view`: write the timeline as one HTML page here (opens nothing)
        #[arg(long, value_name = "OUT")]
        html: Option<PathBuf>,
        /// With `view`: write the timeline's data (lanes, events, faults) as JSON here
        #[arg(long, value_name = "OUT")]
        json: Option<PathBuf>,
        /// With `view`: write the page under .sim/ but do not open it
        #[arg(long)]
        no_open: bool,
    },

    /// Generate HTML or Markdown API documentation
    Doc {
        /// Files or directories to document (default: current directory)
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Output path (default: doc.html)
        #[arg(short, long, value_name = "OUT")]
        output: Option<PathBuf>,
        /// `html` (the default) or `markdown`
        #[arg(long, value_name = "FORMAT", default_value = "html")]
        format: String,
    },

    /// Show a file after macro expansion (docs/macros.md)
    ///
    /// Prints the program as the interpreter will actually run it: every
    /// `@` site replaced by what its `meta fn` returned, and the meta fns
    /// themselves blanked out. A macro-free file prints unchanged.
    Expand {
        /// The .ol file to expand
        file: PathBuf,
        /// Show only the lines that expansion changed, as removed/added
        /// hunks, instead of the whole expanded program
        #[arg(long)]
        diff: bool,
    },

    /// Run benchmarks
    // The runner parses its own flags out of the forwarded arguments, so
    // clap knows nothing about them and prints no options. Spelling them
    // here keeps `--help` from being the one place they are invisible.
    #[command(long_about = "Run benchmarks\n\n\
        Flags are parsed by the benchmark runner itself, so they do not\n\
        appear under Options below:\n\n\
        \x20 --runs N            timed runs per benchmark (default 7)\n\
        \x20 --save FILE         store the medians as a baseline\n\
        \x20 --against FILE      compare against a saved baseline\n\
        \x20 --fail-on-regress   exit non-zero if anything got slower\n\
        \x20 --in-task           run every benchmark on a spawned task\n\
        \x20 --format FORMAT     text (the table) or json (line-delimited events)\n\
        \x20 --profile DIR       profile each file once more, into DIR/<name>.json")]
    Bench {
        /// Arguments forwarded to the benchmark runner
        #[arg(
            value_name = "ARGS",
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        args: Vec<String>,
    },

    /// Export a notebook as a page, pin its outputs, or turn it into an app
    /// (docs/notebooks.md)
    Notebook {
        #[command(subcommand)]
        action: NotebookAction,
    },

    /// Build this project's own olang with its Rust extensions, or list
    /// what an olang carries (docs/extensions.md)
    Ext {
        #[command(subcommand)]
        action: ExtAction,
    },

    /// Start the language server (LSP over stdio)
    Lsp {
        /// Accepted and ignored: LSP clients pass `--stdio` by convention,
        /// and stdio is the only transport
        // Rejecting it stopped the server before its first message, so no
        // editor could start it.
        #[arg(long)]
        stdio: bool,
    },

    /// Run a program file: the short form `olang <file> [args]`
    #[command(external_subcommand)]
    External(Vec<String>),
}

/// `olang ext`'s commands.
#[derive(Subcommand)]
enum ExtAction {
    /// Build the project's olang from olang.toml's [extensions] into
    /// .olang/bin/olang; the olang on PATH hands the project's commands to it
    Build {
        /// The project's folder (default: the nearest olang.toml upward)
        path: Option<PathBuf>,
        /// Build with whole-program LTO, as olang's releases are (slower
        /// to build; for a project's olang you ship)
        #[arg(long)]
        release: bool,
        /// olang's Cargo features to build with (comma-separated)
        #[arg(long, value_delimiter = ',')]
        features: Vec<String>,
        /// Leave out olang's default features (gui, toad, ...): with
        /// --features, a smaller olang
        #[arg(long)]
        no_default_features: bool,
    },
    /// The Rust extensions this olang carries: each module's functions and
    /// the capabilities each needs
    List,
}

/// `olang notebook`'s commands.
#[derive(Subcommand)]
enum NotebookAction {
    /// Run the notebook cell by cell and write it out: a self-contained
    /// HTML page (prose, code, outputs, charts as SVG, controls at their
    /// value; light and dark), a PDF of that page (macOS), or the outputs
    /// as JSON. With no --html, --pdf or --json: <notebook>.html beside it
    Export {
        /// The notebook (.olmd)
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// Write the page here
        #[arg(long, value_name = "OUT.html")]
        html: Option<PathBuf>,
        /// Write the page as a PDF here (WebKit's print, macOS only)
        #[arg(long, value_name = "OUT.pdf")]
        pdf: Option<PathBuf>,
        /// Write the outputs document here, `-` for stdout: each cell's
        /// reply as the kernel gives it (a Frame's schema and first rows, a
        /// chart's SVG in both appearances and its scene), the prose with
        /// its `${…}` values, the params and controls with their defaults
        #[arg(long, value_name = "OUT.json")]
        json: Option<PathBuf>,
        /// The rows a Frame's or Series' output carries
        #[arg(long, value_name = "N", default_value_t = 20)]
        rows: usize,
        /// `transparent`: draw charts on no paper, so the page they land
        /// on shows through (each appearance's paper stays in `svg.paper`)
        #[arg(long, value_name = "PAPER", value_parser = ["transparent"])]
        paper: Option<String>,
        /// Draw these outputs (an outputs document: Studio's run) instead of
        /// running the notebook
        #[arg(long, value_name = "RUN.json")]
        outputs: Option<PathBuf>,
        /// A param or a control cell's value as NAME=VALUE (repeatable)
        #[arg(long = "param", value_name = "NAME=VALUE")]
        params: Vec<String>,
    },
    /// Run the notebook and write each pinned cell's output (`pin: true`)
    /// into the file, in its output block
    Pin {
        /// The notebook (.olmd)
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// Write nothing: say which pinned outputs differ from the run's,
        /// and exit 1 when one does
        #[arg(long)]
        check: bool,
        /// A param or a control cell's value as NAME=VALUE (repeatable)
        #[arg(long = "param", value_name = "NAME=VALUE")]
        params: Vec<String>,
    },
    /// Write the notebook as a web-sdk app: its controls form fields, a
    /// change running again what reads it. Run it with `olang run main.ol`
    App {
        /// The notebook (.olmd)
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// The app's folder (default: <notebook>-app beside it)
        #[arg(short, long, value_name = "DIR")]
        out: Option<PathBuf>,
        /// Where web-sdk is (default: WEB_SDK_DIR, the shelf's `web`, or
        /// olang's own frameworks/web-sdk)
        #[arg(long, value_name = "DIR")]
        web: Option<PathBuf>,
        /// The port it serves on by default
        #[arg(long, default_value = "7700")]
        port: u16,
    },
}

/// The interpreter recurses on the host stack, and its call-depth limit
/// (`--max-depth`, 100,000 by default) needs far more than the default 8 MB
/// main-thread stack. Without this a deep recursion would abort the process
/// instead of reporting "maximum call depth exceeded".
const INTERPRETER_STACK_SIZE: usize = 256 * 1024 * 1024;

/// Run the command line with this process's arguments, and exit.
pub fn main() {
    let spawn = || {
        std::thread::Builder::new()
            // Named, because it is the thread every program starts on and
            // diagnostics that name a thread (cell confinement) should call
            // it what the user would call it.
            .name("main".to_string())
            .stack_size(INTERPRETER_STACK_SIZE)
            .spawn(run)
            .expect("failed to spawn interpreter thread")
    };
    // The process's first thread is left free for the platform's event
    // loop, which macOS requires there: `gui` starts it when a program
    // first opens a window (src/stdlib/gui/platform.rs).
    #[cfg(feature = "gui")]
    let exit_code = crate::stdlib::gui::platform::host(spawn);
    #[cfg(not(feature = "gui"))]
    let exit_code = spawn().join().unwrap_or(1);
    // Whatever ran, the terminal is given back before the process ends
    // (a no-op unless a program entered `tty` and is still in it).
    crate::stdlib::tty::restore_terminal();
    // a task that failed and that no join collected is said, once
    crate::stdlib::task::report_unjoined_failures();
    crate::memory::report_if_asked();
    let _ = crate::profile_live::finish(Some(exit_code));
    // what the run compiled, kept for the next (a moment at most)
    crate::compile_cache::flush();
    crate::boot_trace::finished();
    let exit_code = match crate::tier_stats::finish_run() {
        Some(guard) if exit_code == 0 => guard,
        _ => exit_code,
    };
    process::exit(exit_code);
}

fn run() -> i32 {
    crate::boot_trace::mark("the interpreter's thread started");
    // crash reports armed from the outside (`OLANG_CRASH_DIR`)
    #[cfg(unix)]
    crate::crash::install_from_env();
    // the heap profile from the start (`OLANG_HEAP`), before the program
    // loads, so its frames and its load are seen
    crate::heap_profile::start_from_env();
    // The main interpreter thread joins the stall detector's census:
    // with every olang-running thread counted, "all counted threads
    // parked" proves a deadlock (src/stdlib/chan.rs).
    let _live = crate::stdlib::chan::live_guard();

    // A binary produced by `olang build` carries its program appended
    // after the runtime. Run that and nothing else — checked before any
    // CLI parsing, so the bundled tool's own arguments reach it intact.
    if let Some(bundle) = embedded_program() {
        let bundle = match bundle {
            Ok(b) => b,
            Err(why) => {
                eprintln!("{why}");
                return EXIT_PAYLOAD_MISMATCH;
            }
        };
        let logger = init_logger();
        let _ = initialize_parallelization(crate::parallel::parallelism_from_env());
        set_parallel_threshold(10_000);
        crate::stdio::set_panic_hook();
        return run_embedded(bundle, logger);
    }

    // A project that lists Rust extensions runs in its own olang (`olang
    // ext build`): the olang on PATH hands it the whole command, or says
    // that it must be built first rather than run without them.
    {
        let args: Vec<String> = std::env::args().collect();
        match crate::ext_build::handoff(&args) {
            crate::ext_build::Handoff::Run => {}
            crate::ext_build::Handoff::To(bin) => return crate::ext_build::hand_to(&bin, &args),
            crate::ext_build::Handoff::Stale(why) => {
                eprintln!("olang: {why}");
                return 1;
            }
        }
    }

    // `--version --verbose` reports which binary answered and from
    // where — the question behind most "why is it the old version"
    // confusion, and the same view `otc doctor` gives for every copy
    // on PATH. Handled before clap, whose auto --version exits first.
    {
        let args: Vec<String> = std::env::args().collect();
        // only olang's own options: what follows the program file is the
        // program's (`olang a.ol --version` hands `--version` to a.ol)
        let own = &args[..first_positional(&args).unwrap_or(args.len())];
        let wants_version = own.iter().any(|a| a == "--version" || a == "-V");
        let verbose = own.iter().any(|a| a == "--verbose" || a == "-v");
        if wants_version && verbose {
            println!("olang {}", crate::VERSION);
            if let Ok(exe) = std::env::current_exe() {
                println!("binary: {}", exe.display());
            }
            println!("(otc doctor lists every olang on PATH and which one wins)");
            return 0;
        }
    }

    let mut cli = Cli::parse_from(hoist_run_options(std::env::args().collect()));

    // Tier statistics (`--ovm-stats=json[:PATH]`, `OLANG_OVM_STATS`):
    // kept from here to exit, written by `main` as the process ends (or
    // by `os.exit`). Not in the REPL's protocol mode, which answers them
    // to `stats` instead.
    let serving = matches!(cli.command, Some(Commands::Repl { serve: true, .. }));
    // An armed live profile (`--profile-live DIR`, `OLANG_PROFILE_LIVE`):
    // vital signs from the start, stacks while DIR/attach exists. Not for
    // `olang profile`, which runs its own.
    let profiling = matches!(cli.command, Some(Commands::Profile { .. }));
    if let Some(dir) = cli
        .profile_live
        .clone()
        .or_else(|| std::env::var_os("OLANG_PROFILE_LIVE").map(PathBuf::from))
        && !serving
        && !profiling
    {
        let dir = std::path::absolute(&dir).unwrap_or(dir);
        // SAFETY: single-threaded at this point (as above).
        unsafe { std::env::set_var("OLANG_PROFILE_LIVE", &dir) };
        crate::profile_live::start(crate::profile_live::LiveSpec {
            dir: Some(dir),
            every_ms: std::env::var("OLANG_PROFILE_LIVE_EVERY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(crate::profile_live::DEFAULT_EVERY_MS),
            from_start: false,
            interval_us: crate::profile_live::ATTACH_INTERVAL_US,
            label: std::env::args()
                .skip(1)
                .rfind(|a| a.ends_with(".ol"))
                .map(|a| {
                    std::path::absolute(&a)
                        .map(|p| p.display().to_string())
                        .unwrap_or(a)
                })
                .unwrap_or_default(),
        });
    }
    if let Some(spec) = cli
        .ovm_stats
        .clone()
        .or_else(|| std::env::var("OLANG_OVM_STATS").ok())
        && !serving
    {
        match crate::tier_stats::spec_path(&spec) {
            Some(path) => {
                let path = std::path::absolute(&path).unwrap_or(path);
                // A directory (`json:DIR/`, or one that exists): each
                // process writes its own file there, and the children this
                // one starts (`olang bench`'s runs, a test's `olang`) are
                // told the same directory, so no child's statistics replace
                // another's.
                if crate::tier_stats::is_dir_spec(&path) {
                    // SAFETY: single-threaded at this point — no interpreter
                    // or worker threads have started.
                    unsafe {
                        std::env::set_var("OLANG_OVM_STATS", format!("json:{}/", path.display()))
                    };
                }
                crate::tier_stats::begin_run(path);
            }
            None if spec == "text" => {}
            None => {
                eprintln!(
                    "--ovm-stats: expected `json` or `json:PATH`, got `{}`",
                    spec
                );
                return 2;
            }
        }
    }

    // The tier self-verifier reads its rate from the environment so the
    // VM needs no plumbing from here; the flag simply sets it. Set
    // before any interpreter exists.
    if let Some(rate) = cli.verify_tiers {
        if !(0.0..=1.0).contains(&rate) {
            eprintln!("--verify-tiers expects a rate in 0..=1, got {}", rate);
            return 2;
        }
        // SAFETY: single-threaded at this point — no interpreter or
        // worker threads have started.
        unsafe { std::env::set_var("OLANG_VERIFY_TIERS", format!("{}", rate)) };
    }

    let logger = init_logger();

    let parallelism = cli
        .ovm_parallelism
        .or_else(crate::parallel::parallelism_from_env);
    match initialize_parallelization(parallelism) {
        Err(e) => {
            if cli.verbose {
                logger.warn(
                    "main",
                    &format!("could not start the parallel worker pool: {}", e),
                );
            }
        }
        _ => {
            if cli.verbose {
                logger.info(
                    "main",
                    &format!("{} CPU cores available for parallel work", num_cpus::get()),
                );
            }
        }
    }

    if let Some(n) = cli.ovm_parallelism {
        // the children a run starts get the same count
        // SAFETY: CLI startup, before any worker thread exists.
        unsafe { std::env::set_var("OLANG_PARALLELISM", n.to_string()) };
    }

    // Parallelize only where the work plausibly outweighs thread overhead.
    // Small lists are always cheaper sequentially.
    set_parallel_threshold(10_000);

    if cli.verbose {
        logger.info(
            "main",
            &format!(
                "lists of 10,000 or more items run in parallel across {} cores",
                num_cpus::get()
            ),
        );
    }

    if cli.trace {
        crate::boot_trace::enable();
        crate::boot_trace::mark("the command line read");
    }

    crate::stdio::set_panic_hook();

    // Dispatch. The file-first form `olang <file> [args]` arrives as
    // `Commands::External` (any leading word that is neither a known command
    // nor a flag); every other command is named. No command — or `olang
    // repl` — starts the REPL. Taking `command` out leaves the run options on
    // `cli` for the runner to read.
    let command = cli.command.take();
    if let Some(code) = command.as_ref().and_then(missing_path) {
        return code;
    }
    match command {
        Some(Commands::Completions { shell }) => {
            use clap::CommandFactory;
            clap_complete::generate(shell, &mut Cli::command(), "olang", &mut std::io::stdout());
            0
        }
        Some(Commands::Repl {
            serve: true,
            notebook,
        }) => crate::repl_serve::serve(cli.no_ovm, notebook.clone()),
        None | Some(Commands::Repl { serve: false, .. }) => {
            if let Err(e) = start_repl(cli.verbose, cli.no_ovm, logger) {
                logger.error("main", &format!("REPL error: {}", e));
                return 1;
            }
            0
        }

        Some(Commands::Run { file, args }) => {
            let record = cli.record.clone();
            run_program(&cli, file, args, record, logger)
        }

        Some(Commands::External(mut parts)) => {
            // The catch-all arm: `olang report.ol a b` -> ["report.ol","a","b"].
            // clap guarantees at least one element for an external subcommand.
            let file = PathBuf::from(parts.remove(0));
            let record = cli.record.clone();
            run_program(&cli, file, parts, record, logger)
        }

        Some(Commands::Test {
            path,
            coverage,
            coverage_lines,
            watch,
            only,
            times,
            deps,
            format,
            record_args,
            fail_if_none,
            params,
            seeds,
            verbose,
            jobs,
        }) => {
            if jobs == Some(0) {
                eprintln!("olang test: --jobs is a whole number above 0");
                return 2;
            }
            if let Some(n) = seeds {
                crate::sim::set_test_seeds(n);
            }
            if let Err(code) = notebook_params(&params) {
                return code;
            }
            if format != "text" && format != "json" {
                eprintln!("olang test: --format is `text` or `json`, not `{}`", format);
                return 2;
            }
            // Files under the runner get a bare argv — a program that branches
            // on os.args() takes its no-argument path.
            crate::stdlib::os::set_script_args(vec!["olang-test".to_string()]);
            let target = path.first().cloned().unwrap_or_else(|| PathBuf::from("."));
            if watch {
                // The edit-test loop: each run is a child `olang test` (the
                // same discipline as `--watch` for programs — a crash ends
                // the run, never the watcher).
                let mut argv = vec!["test".to_string(), target.display().to_string()];
                if coverage_lines {
                    argv.push("--coverage-lines".to_string());
                } else if coverage {
                    argv.push("--coverage".to_string());
                }
                if let Some(only) = &only {
                    argv.push("--only".to_string());
                    argv.push(only.clone());
                }
                if let Some(n) = seeds {
                    argv.push("--seeds".to_string());
                    argv.push(n.to_string());
                }
                if times {
                    argv.push("--times".to_string());
                }
                if deps {
                    argv.push("--deps".to_string());
                }
                if verbose {
                    argv.push("--verbose".to_string());
                }
                if let Some(n) = jobs {
                    argv.push("--jobs".to_string());
                    argv.push(n.to_string());
                }
                let dir = if target.is_dir() {
                    target.clone()
                } else {
                    target
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(|p| p.to_path_buf())
                        .unwrap_or_else(|| PathBuf::from("."))
                };
                return watch_argv(&dir, &argv);
            }
            let targets = if path.is_empty() { vec![target] } else { path };
            // what a file's own process needs to run it as this one would
            let mut child_args = Vec::new();
            if let Some(n) = seeds {
                child_args.push("--seeds".to_string());
                child_args.push(n.to_string());
            }
            for p in &params {
                child_args.push("--param".to_string());
                child_args.push(p.clone());
            }
            crate::tools::test_runner::run_paths(
                &targets,
                coverage || coverage_lines,
                coverage_lines,
                &crate::tools::test_runner::Options {
                    only,
                    times,
                    deps,
                    json: format == "json",
                    record_args,
                    fail_if_none,
                    verbose,
                    jobs,
                    child_args,
                },
            )
        }

        Some(Commands::Profile {
            file,
            interval,
            format,
            out,
            live,
            live_every,
            args,
            ..
        }) if format == "json" => {
            let record = cli.record.clone();
            let label = std::path::absolute(&file)
                .unwrap_or(file.clone())
                .display()
                .to_string();
            // what each function allocates, by the heap profile's samples
            // (the functions' `alloc_b`, `allocs_n`: OL-324)
            if !crate::heap_profile::sampling() {
                let _ = crate::heap_profile::start(crate::heap_profile::PROFILE_RATE);
            }
            crate::profile_live::start(crate::profile_live::LiveSpec {
                dir: live.map(|d| std::path::absolute(&d).unwrap_or(d)),
                every_ms: live_every,
                from_start: true,
                interval_us: interval,
                label,
            });
            // written when the program ends, by its return or `os.exit`
            let failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let failed_write = failed.clone();
            crate::profile::on_exit_report(Box::new(move |code| {
                use std::io::Write as _;
                let doc = crate::profile_live::finish(Some(code)).unwrap_or_default();
                let text = doc.to_string();
                match out {
                    Some(path) => {
                        if let Err(e) = std::fs::write(&path, text) {
                            eprintln!("olang profile: cannot write {}: {}", path.display(), e);
                            failed_write.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                    }
                    None => {
                        let mut so = std::io::stdout().lock();
                        let _ = writeln!(so, "{}", text);
                        let _ = so.flush();
                    }
                }
            }));
            let code = run_program(&cli, file, args, record, logger);
            crate::profile::exit_report(code);
            if failed.load(std::sync::atomic::Ordering::SeqCst) {
                return 2;
            }
            code
        }
        Some(Commands::Profile { format, .. }) if format != "text" => {
            eprintln!(
                "olang profile: --format is `text` or `json`, not `{}`",
                format
            );
            2
        }
        Some(Commands::Profile {
            file,
            interval,
            top,
            args,
            ..
        }) => {
            // The profiled run is an ordinary run: same tiers, same
            // capability grant, same argv. Only the shadow-stack flag
            // differs, so what the profile measures is what `olang run`
            // would have done.
            let record = cli.record.clone();
            let file_label = file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| file.display().to_string());
            let session = crate::profile::start(interval);
            let started = std::time::Instant::now();
            // reported when the program ends, by its return or `os.exit`
            crate::profile::on_exit_report(Box::new(move |_code| {
                use std::io::Write as _;
                let elapsed = started.elapsed();
                let mut so = std::io::stdout().lock();
                let _ = writeln!(so, "{}", session.finish(elapsed, top, &file_label));
                let _ = so.flush();
            }));
            let code = run_program(&cli, file, args, record, logger);
            crate::profile::exit_report(code);
            code
        }

        Some(Commands::Memory {
            action,
            args,
            top,
            format,
            rate,
        }) => {
            if action == "run" {
                let Some((file, rest)) = args.split_first() else {
                    eprintln!("olang memory run: which program? `olang memory run app.ol`");
                    return 2;
                };
                let rate = match rate.as_deref().map(crate::heap_profile::parse_bytes) {
                    None => crate::heap_profile::DEFAULT_RATE,
                    Some(Some(r)) => r,
                    Some(None) => {
                        eprintln!(
                            "olang memory: --rate is bytes between samples (512k, 64k, 4096)"
                        );
                        return 2;
                    }
                };
                if !crate::heap_profile::sampling() {
                    let _ = crate::heap_profile::start(rate);
                }
                let json = format == "json";
                crate::heap_profile::at_program_end(Box::new(move || {
                    use std::io::Write as _;
                    let snap = crate::heap_profile::snapshot();
                    let mut so = std::io::stdout().lock();
                    if json {
                        let _ =
                            writeln!(so, "{}", serde_json::to_string(&snap).unwrap_or_default());
                    } else {
                        let _ = write!(so, "\n{}", crate::heap_profile::show_text(&snap, top));
                    }
                    let _ = so.flush();
                }));
                // a program that ends with `os.exit` never returns from its body
                crate::profile::on_exit_report(Box::new(|_code| {
                    crate::heap_profile::program_ended();
                }));
                let record = cli.record.clone();
                let code = run_program(&cli, PathBuf::from(file), rest.to_vec(), record, logger);
                crate::profile::exit_report(code);
                return code;
            }
            crate::heap_profile::cli(&action, &args, top, &format)
        }

        Some(Commands::Doctor { path }) => {
            crate::tools::doctor::run(&path.unwrap_or_else(|| PathBuf::from(".")))
        }
        Some(Commands::Check {
            mut paths,
            rules,
            fix,
            tier,
            format,
            params,
            against,
        }) => {
            if let Err(code) = notebook_params(&params) {
                return code;
            }
            if paths.is_empty() {
                paths.push(PathBuf::from("."));
            }
            if against.is_some() && (tier || format == "json") {
                eprintln!("olang check: --against does not take --tier or --format json");
                return 2;
            }
            if format != "text" && format != "json" {
                eprintln!(
                    "olang check: --format is `text` or `json`, not `{}`",
                    format
                );
                return 2;
            }
            if tier {
                return crate::tools::check::run_tier_as(&paths, format == "json");
            }
            if format == "json" {
                if rules.is_some() || fix {
                    eprintln!("olang check: --format json does not take --rules or --fix");
                    return 2;
                }
                return crate::tools::check::run_json(&paths);
            }
            if fix {
                let fixed = crate::tools::check::fix(&paths);
                for (file, n) in &fixed {
                    println!(
                        "fixed {} template escape{} in {}",
                        n,
                        if *n == 1 { "" } else { "s" },
                        file.display()
                    );
                }
            }
            let code = crate::tools::check::run(&paths, rules.as_deref());
            match against {
                Some(version) => code.max(crate::tools::doc::run_against(&paths[0], &version)),
                None => code,
            }
        }

        Some(Commands::Eval { source }) => run_eval(&cli, &source),

        Some(Commands::Fix {
            what,
            mut paths,
            check,
            dry_run,
            skip,
        }) => {
            if paths.is_empty() {
                paths.push(PathBuf::from("."));
            }
            match what.as_str() {
                "maps" => {
                    std::process::exit(crate::tools::fix::run_maps(&paths, check, dry_run, &skip))
                }
                other => match crate::tools::fix_idioms::Target::from_name(other) {
                    Some(target) => std::process::exit(crate::tools::fix_idioms::run(
                        target, &paths, check, dry_run, &skip,
                    )),
                    None => {
                        eprintln!(
                            "olang fix: nothing called '{other}' to fix (there are: maps, guards, defaults, first-last, units)"
                        );
                        std::process::exit(2)
                    }
                },
            }
        }

        Some(Commands::Fmt { mut paths, check }) => {
            if paths.is_empty() {
                paths.push(PathBuf::from("."));
            }
            crate::tools::fmt::run(&paths, check)
        }

        Some(Commands::Build {
            file,
            output,
            app,
            payload,
            warm,
        }) => {
            let (out, only) = match payload {
                Some(p) => (Some(p), true),
                None => (output, false),
            };
            match build_executable(&file, out.as_deref(), app, only, warm.as_deref()) {
                Ok(out) => {
                    println!("built {}", out);
                    0
                }
                Err(e) => {
                    eprintln!("olang build: {}", e);
                    if e.downcast_ref::<OutputError>().is_some() {
                        2
                    } else {
                        1
                    }
                }
            }
        }

        Some(Commands::Inspect {
            binary,
            source,
            manifest,
            lockfile,
            caps,
            verify,
            against,
            output,
            format,
        }) => {
            let json = match format.as_str() {
                "text" => false,
                "json" => true,
                other => {
                    eprintln!("olang inspect: --format is `text` or `json`, not `{other}`");
                    return 2;
                }
            };
            inspect_binary(&InspectArgs {
                binary,
                source,
                manifest,
                lockfile,
                caps,
                verify,
                against,
                output,
                json,
            })
        }

        Some(Commands::Caps { path, format }) => {
            let json = match format.as_str() {
                "text" => false,
                "json" => true,
                other => {
                    eprintln!("olang caps: --format is `text` or `json`, not `{other}`");
                    return 2;
                }
            };
            show_caps(path.unwrap_or_else(|| PathBuf::from(".")).as_path(), json)
        }

        Some(Commands::Record { file, output, args }) => {
            // The trace path: -o if given, else the program's path with a
            // .olt extension, so the trace lands next to the program it
            // records rather than in the current directory.
            let trace = output
                .unwrap_or_else(|| file.with_extension("olt"))
                .to_string_lossy()
                .to_string();
            eprintln!("olang record: writing trace to {trace}");
            run_program(&cli, file, args, Some(trace), logger)
        }

        Some(Commands::Replay { trace, args }) => run_replay(&trace, &args, logger),

        Some(Commands::Sim {
            file,
            target,
            seed,
            seeds,
            run_for,
            events,
            max_steps,
            jobs,
            shrink,
            shrink_budget,
            replay,
            worker,
            html,
            json,
            no_open,
        }) => {
            let run_for = match run_for.as_deref().map(crate::sim::cli::parse_duration) {
                None => None,
                Some(Ok(ms)) => Some(ms),
                Some(Err(e)) => {
                    eprintln!("olang sim: --for: {e}");
                    return 2;
                }
            };
            if cli.no_ovm {
                crate::sim::set_bytecode_tier(false);
            }
            let opts = crate::sim::cli::Options {
                seed,
                seeds,
                run_for,
                events,
                max_steps,
                jobs,
                shrink,
                shrink_budget,
                replay: replay.clone(),
                worker,
            };
            match (file, target) {
                (Some(f), Some(plan)) if f.as_os_str() == "shrink" => {
                    crate::sim::cli::shrink_plan(&plan, &opts)
                }
                (Some(f), Some(target)) if f.as_os_str() == "view" => {
                    let view = crate::sim::view::ViewOptions {
                        html,
                        json,
                        no_open,
                    };
                    crate::sim::view::main(&target, seed, run_for, max_steps, &view)
                }
                (Some(f), None) if f.as_os_str() == "view" => {
                    eprintln!(
                        "olang sim view: give a plan (olang sim view .sim/5.simplan) or a file \
                         and a seed (olang sim view FILE --seed 5)"
                    );
                    2
                }
                (Some(f), _) => crate::sim::cli::main(&f, &opts),
                (None, _) if replay.is_some() => {
                    crate::sim::cli::main(std::path::Path::new(""), &opts)
                }
                (None, _) => {
                    eprintln!(
                        "olang sim: give a FILE (olang sim FILE --seeds N), or --replay PLAN, \
                         or `olang sim shrink PLAN`"
                    );
                    2
                }
            }
        }

        Some(Commands::Doc {
            mut paths,
            output,
            format,
        }) => {
            let markdown = match format.as_str() {
                "html" => false,
                "markdown" | "md" => true,
                other => {
                    eprintln!("olang doc: --format is `html` or `markdown`, not `{other}`");
                    return 2;
                }
            };
            if paths.is_empty() {
                paths.push(PathBuf::from("."));
            }
            crate::tools::doc::run(&paths, output.as_deref(), markdown)
        }

        Some(Commands::Expand { file, diff }) => {
            // A notebook expands as the program it runs as (its cells on
            // the file's lines, its params bound).
            let read = match crate::notebook::read(&file, crate::notebook::Mode::Run) {
                Ok(p) if !p.diagnostics.is_empty() => {
                    eprintln!("{}", crate::notebook::report(&file, &p.diagnostics));
                    std::process::exit(1)
                }
                other => other.map(|p| p.source),
            };
            let code = match read {
                // Resolve `use`-imported macro libraries against the file's
                // own directory, exactly as `olang run`, `olang check`, and
                // the LSP do — `olang expand` is the command whose whole
                // point is showing the same program those consumers see, so
                // it must not resolve differently just because the CWD is
                // elsewhere.
                Ok(source) => {
                    match crate::expand::expand_source_mapped_with_dir(&source, file.parent())
                        .map(|e| e.text)
                    {
                        Ok(expanded) => {
                            if diff {
                                print_expansion_diff(&source, &expanded);
                            } else {
                                print!("{}", expanded);
                            }
                            0
                        }
                        Err(message) => {
                            eprintln!("olang expand: {}", message);
                            1
                        }
                    }
                }
                Err(e) => {
                    eprintln!("olang expand: cannot read {}: {}", file.display(), e);
                    2
                }
            };
            std::process::exit(code)
        }
        Some(Commands::Bench { args }) => crate::tools::bench::run(&args),

        Some(Commands::Notebook { action }) => notebook_command(action),
        Some(Commands::Ext { action }) => ext_command(action),
        Some(Commands::Lsp { stdio: _ }) => match crate::tools::lsp::run() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("language server error: {e}");
                1
            }
        },
    }
}

fn ext_command(action: ExtAction) -> i32 {
    match action {
        ExtAction::List => {
            print!("{}", crate::ext_build::list());
            0
        }
        ExtAction::Build {
            path,
            release,
            features,
            no_default_features,
        } => {
            let start = match path {
                Some(p) => p,
                None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            };
            let Some(root) = crate::pkg::manifest::Manifest::find_root(&start) else {
                eprintln!(
                    "olang ext build: no olang.toml in {} or above it",
                    start.display()
                );
                return 1;
            };
            let opts = crate::ext_build::BuildOptions {
                features,
                no_default_features,
                release,
            };
            match crate::ext_build::build(&root, &opts) {
                Ok(bin) => {
                    let shown = bin.strip_prefix(&root).unwrap_or(&bin);
                    println!(
                        "built {}: `olang` in {} runs it",
                        shown.display(),
                        root.display()
                    );
                    0
                }
                Err(e) => {
                    eprintln!("olang ext build: {e}");
                    1
                }
            }
        }
    }
}

/// Run a program file with the given run options (`olang <file>` and `olang
/// run <file>` both land here). `args` is the program's argv after the file.
/// `olang eval '<source>'`: parse, run with the default execution model,
/// print the final value unless it is Unit. Modules resolve as they would
/// for a file in the working directory's project — the shelf libraries a
/// project depends on are reachable from a probe typed at its root, which
/// a scratch file elsewhere could never see.
fn run_eval(cli: &Cli, source: &str) -> i32 {
    let program = match OlangParser::new().parse(source) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("olang eval: {}", e);
            return 1;
        }
    };
    let mut interpreter = crate::Interpreter::new();
    if !cli.no_ovm {
        interpreter.enable_bytecode_tier(1, false);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let probe = cwd.join("<eval>.ol");
    interpreter.set_current_file(&probe);
    if let Some(root) = crate::pkg::manifest::Manifest::find_root(&cwd) {
        let opts = crate::pkg::InstallOptions {
            registry: std::env::var("OLANG_REGISTRY")
                .ok()
                .map(std::path::PathBuf::from),
            ..Default::default()
        };
        let (map, missing) = crate::pkg::install_lenient(&root, &opts);
        interpreter.set_missing_dependencies(missing.into_iter().collect());
        let mut map: std::collections::HashMap<_, _> = map.into_iter().collect();
        if let Ok(m) = crate::pkg::manifest::Manifest::load(&root) {
            map.entry(m.package.name.clone()).or_insert(root.clone());
        }
        interpreter.set_dependency_map(map);
    }
    // --deny and OLANG_DENY hold `olang eval` as they hold a run: an olang
    // started by restricted code is handed its grant as OLANG_DENY
    // (OL-623), and `olang eval` ran with none.
    let mut deny: Option<crate::caps::Caps> = None;
    for (from, list) in [
        ("--deny", cli.deny.clone()),
        ("OLANG_DENY", std::env::var("OLANG_DENY").ok()),
    ] {
        if let Some(list) = list {
            match crate::caps::parse_deny(&list) {
                Ok(c) => deny = Some(deny.map_or(c, |d| d.intersect(c))),
                Err(e) => {
                    eprintln!("olang eval ({from}): {e}");
                    return 2;
                }
            }
        }
    }
    if let Some(d) = deny {
        interpreter.set_capabilities_for_run(crate::caps::CapTable {
            extensions: Vec::new(),
            app: d,
            deps: Vec::new(),
            fixed: false,
        });
    }
    // REPL semantics: the value of a trailing *expression* is printed;
    // a declaration (`let x = 1`) evaluates to its value internally but
    // is not an answer to show.
    let ends_in_expression = matches!(
        program.statements.last().map(|st| st.unwrapped()),
        Some(crate::ast::Statement::Expression(_))
    );
    let outcome = interpreter.eval_program(program);
    crate::stdlib::tty::restore_terminal();
    match outcome {
        Ok(value) if ends_in_expression && !matches!(value, crate::Value::Unit) => {
            println!("{}", value);
            0
        }
        Ok(_) => 0,
        Err(e) => {
            let location = interpreter.take_error_location();
            // the code came from the command line: placed at `<eval>:line:col`,
            // never a file in the working folder (OL-406)
            show_classic_interpreter_error(
                &e,
                std::path::Path::new("<eval>"),
                &interpreter,
                location,
                source,
            );
            1
        }
    }
}

/// `--param NAME=VALUE`s, read and kept for every notebook this process
/// reads. A malformed one is misuse (exit 2).
fn notebook_params(params: &[String]) -> Result<(), i32> {
    let mut parsed = Vec::with_capacity(params.len());
    for p in params {
        match crate::notebook::parse_param_flag(p) {
            Ok(kv) => parsed.push(kv),
            Err(e) => {
                eprintln!("olang: {}", e);
                return Err(2);
            }
        }
    }
    crate::notebook::set_param_overrides(parsed);
    Ok(())
}

/// The run options that take a value as the next argument (`--deny net`);
/// `--ovm-stats` and `--ovm-tier` take theirs only after `=`.
const RUN_OPTIONS_WITH_VALUE: &[&str] = &[
    "--param",
    "--for",
    "--profile-live",
    "--verify-tiers",
    "--ovm-parallelism",
    "--deny",
    "--record",
    "--max-depth",
];

/// Whether `arg` is one of olang's run options (`Cli`'s own flags).
fn is_run_option(arg: &str) -> bool {
    use clap::CommandFactory;
    let name = arg.split_once('=').map(|(n, _)| n).unwrap_or(arg);
    if let Some(long) = name.strip_prefix("--") {
        Cli::command()
            .get_arguments()
            .any(|a| a.get_long() == Some(long))
    } else if let Some(short) = name.strip_prefix('-') {
        let mut cs = short.chars();
        matches!((cs.next(), cs.next()), (Some(c), None) if Cli::command().get_arguments().any(|a| a.get_short() == Some(c)))
    } else {
        false
    }
}

/// The index of the first argument that is not one of olang's leading
/// options or their values: the command, or the program file.
fn first_positional(args: &[String]) -> Option<usize> {
    let mut i = 1;
    while i < args.len() {
        let a = &args[i];
        if a == "--" || !a.starts_with('-') || a == "-" {
            return Some(i);
        }
        if RUN_OPTIONS_WITH_VALUE.contains(&a.as_str()) {
            i += 1;
        }
        i += 1;
    }
    None
}

/// `olang run --deny net app.ol`: run options written after `run` are
/// moved before it, where clap reads them, so `olang run [RUN OPTIONS]
/// <FILE>` is the same run as `olang [RUN OPTIONS] <FILE>`. Only the
/// options between `run` and the file move; what follows the file is the
/// program's.
fn hoist_run_options(mut args: Vec<String>) -> Vec<String> {
    let Some(at) = first_positional(&args) else {
        return args;
    };
    if args[at] != "run" {
        return args;
    }
    let mut moved = Vec::new();
    let mut i = at + 1;
    while i < args.len() && args[i] != "--" && args[i].starts_with('-') && is_run_option(&args[i]) {
        moved.push(args[i].clone());
        if RUN_OPTIONS_WITH_VALUE.contains(&args[i].as_str()) && i + 1 < args.len() {
            i += 1;
            moved.push(args[i].clone());
        }
        i += 1;
    }
    if moved.is_empty() {
        return args;
    }
    args.drain(at + 1..i);
    for (k, m) in moved.into_iter().enumerate() {
        args.insert(at + k, m);
    }
    args
}

/// A path a command was given that does not exist: said, with exit code 2
/// (misuse), before the command runs. For the file-first form, a word that
/// is no file and is close to a command name is suggested as the command
/// (`olang chek` → `olang check`); a script whose name is a command runs
/// as `olang ./name`.
fn missing_path(command: &Commands) -> Option<i32> {
    use clap::CommandFactory;
    let say = |cmd: &str, path: &std::path::Path| {
        eprintln!("olang {cmd}: no such file or directory: {}", path.display());
        Some(2)
    };
    let gone = |p: &std::path::Path| !p.exists();
    match command {
        Commands::External(parts) => {
            let word = parts.first()?;
            let path = std::path::Path::new(word);
            if !gone(path) {
                return None;
            }
            let commands: Vec<String> = Cli::command()
                .get_subcommands()
                .map(|c| c.get_name().to_string())
                .collect();
            let near = (!word.contains('/') && !word.contains('.'))
                .then(|| {
                    commands
                        .iter()
                        .map(|c| {
                            (
                                crate::interpreter::IntuitiveErrorFormatter::levenshtein_distance(
                                    word, c,
                                ),
                                c,
                            )
                        })
                        .filter(|(d, c)| *d <= 2 && *d < c.len())
                        .min()
                        .map(|(_, c)| c.clone())
                })
                .flatten();
            match near {
                Some(c) => {
                    eprintln!("olang: no such file or command: {word} — did you mean `olang {c}`?")
                }
                None => {
                    let args: Vec<String> = std::env::args().collect();
                    let before = args
                        .iter()
                        .position(|a| a == word)
                        .and_then(|i| i.checked_sub(1))
                        .map(|i| args[i].as_str());
                    match before {
                        Some(flag @ ("--ovm-stats" | "--ovm-tier")) => eprintln!(
                            "olang: no such file or directory: {word} ({flag} takes its value after `=`: {flag}={word})"
                        ),
                        _ => eprintln!("olang: no such file or directory: {word}"),
                    }
                }
            }
            Some(2)
        }
        Commands::Run { file, .. } if gone(file) => say("run", file),
        Commands::Profile { file, .. } if gone(file) => say("profile", file),
        Commands::Build { file, .. } if gone(file) => say("build", file),
        Commands::Record { file, .. } if gone(file) => say("record", file),
        Commands::Expand { file, .. } if gone(file) => say("expand", file),
        Commands::Replay { trace, .. } if gone(trace) => say("replay", trace),
        Commands::Sim {
            file: Some(file), ..
        } if file.as_os_str() != "shrink" && file.as_os_str() != "view" && gone(file) => {
            say("sim", file)
        }
        Commands::Inspect { binary, .. } if gone(binary) => say("inspect", binary),
        Commands::Doctor { path: Some(p) } if gone(p) => say("doctor", p),
        Commands::Caps { path: Some(p), .. } if gone(p) => say("caps", p),
        Commands::Check { paths, .. } => {
            paths.iter().find(|p| gone(p)).and_then(|p| say("check", p))
        }
        Commands::Fmt { paths, .. } => paths.iter().find(|p| gone(p)).and_then(|p| say("fmt", p)),
        Commands::Fix { paths, .. } => paths.iter().find(|p| gone(p)).and_then(|p| say("fix", p)),
        Commands::Test { path, .. } => path.iter().find(|p| gone(p)).and_then(|p| say("test", p)),
        Commands::Doc { paths, .. } => paths.iter().find(|p| gone(p)).and_then(|p| say("doc", p)),
        _ => None,
    }
}

fn run_program(
    cli: &Cli,
    file_path: PathBuf,
    args: Vec<String>,
    record: Option<String>,
    logger: &Logger,
) -> i32 {
    // Watch mode: run the script in a child process (so os.exit and crashes
    // end the run, not the watcher) and rerun when any .ol file in the
    // script's directory changes.
    if cli.watch {
        return watch_loop(&file_path, cli.deny.as_deref(), &args);
    }
    IN_TASK.store(cli.in_task, std::sync::atomic::Ordering::Relaxed);
    // A notebook's params: `--param` before the file, and after it (a
    // notebook's own arguments are its params, not os.args()'s).
    let mut args = args;
    let mut params = cli.param.clone();
    let mut for_each = cli.for_each.clone();
    if crate::notebook::is_notebook(&file_path) {
        let mut rest = Vec::new();
        let mut it = std::mem::take(&mut args).into_iter();
        while let Some(a) = it.next() {
            if a == "--param" || a == "--for" {
                match it.next() {
                    Some(v) if a == "--param" => params.push(v),
                    Some(v) => for_each = Some(v),
                    None => {
                        eprintln!(
                            "olang: {} expects {}",
                            a,
                            if a == "--param" {
                                "NAME=VALUE"
                            } else {
                                "NAME=A,B,… or a file of sets"
                            }
                        );
                        return 2;
                    }
                }
            } else if let Some(v) = a.strip_prefix("--param=") {
                params.push(v.to_string());
            } else if let Some(v) = a.strip_prefix("--for=") {
                for_each = Some(v.to_string());
            } else {
                rest.push(a);
            }
        }
        args = rest;
    } else if !params.is_empty() || for_each.is_some() {
        eprintln!(
            "olang: {} sets a notebook's params; {} is no notebook (.olmd)",
            if params.is_empty() {
                "--for"
            } else {
                "--param"
            },
            file_path.display()
        );
        return 2;
    }
    if let Some(spec) = for_each {
        return run_for_each(cli, &file_path, &spec, &params, &args);
    }
    if let Err(code) = notebook_params(&params) {
        return code;
    }
    // Program's argv: the script path, then everything after it. Read via
    // os.args() inside the program.
    let mut argv = vec![file_path.to_string_lossy().to_string()];
    argv.extend(args);
    crate::stdlib::os::set_script_args(argv);

    // Capability restriction for this run: --deny and OLANG_DENY intersect
    // (both can only remove). A typo in either refuses to run rather than
    // running wide open.
    let deny = {
        let flag = match cli.deny.as_deref().map(crate::caps::parse_deny) {
            Some(Ok(c)) => Some(c),
            Some(Err(e)) => {
                eprintln!("olang: {}", e);
                return 2;
            }
            None => None,
        };
        let env = match std::env::var("OLANG_DENY")
            .ok()
            .as_deref()
            .map(crate::caps::parse_deny)
        {
            Some(Ok(c)) => Some(c),
            Some(Err(e)) => {
                eprintln!("olang (OLANG_DENY): {}", e);
                return 2;
            }
            None => None,
        };
        match (flag, env) {
            (Some(a), Some(b)) => Some(a.intersect(b)),
            (a, b) => a.or(b),
        }
    };

    // Recording builds a timeline over the program source (from `--record`
    // or the `olang record` command).
    let timeline = match &record {
        Some(out) => {
            // A trace that could not be written is a misuse (exit 2), found
            // before the program runs rather than after it (OL-346).
            if let Err(e) = check_output_path(std::path::Path::new(out)) {
                eprintln!("olang record: cannot write {}: {}", out, e);
                return 2;
            }
            match crate::notebook::read(&file_path, crate::notebook::Mode::Run).map(|p| p.source) {
                Ok(src) => Some(crate::timeline::Timeline::record(
                    PathBuf::from(out),
                    file_path.to_string_lossy().to_string(),
                    src.clone(),
                    sha256_hex(src.as_bytes()),
                )),
                Err(e) => {
                    eprintln!("olang --record: cannot read {}: {}", file_path.display(), e);
                    return 1;
                }
            }
        }
        None => None,
    };

    if let Err(e) = execute_file(
        &file_path,
        cli.verbose,
        cli.no_ovm,
        cli.ovm_stats.as_deref() == Some("text"),
        cli.ovm_tier,
        cli.max_depth,
        deny,
        timeline,
        if cli.trace_caps {
            Some(cli.write)
        } else {
            None
        },
        logger,
    ) {
        logger.error("main", &format!("Error executing file: {}", e));
        return 1;
    }
    if TRACE_WRITE_FAILED.load(std::sync::atomic::Ordering::SeqCst) {
        return 2;
    }
    0
}

/// Set when a recorded trace could not be written at the end of a run, so
/// the run exits 2 instead of reporting success without its trace.
static TRACE_WRITE_FAILED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Whether an output file can be created at `path`: its folder exists and is
/// a folder, and the path itself is not a folder. Checked before a command
/// does its work, so a bad `-o` is reported (exit 2) up front.
fn check_output_path(path: &std::path::Path) -> Result<(), String> {
    if path.is_dir() {
        return Err("it is a directory".to_string());
    }
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => std::path::Path::new("."),
    };
    if !parent.exists() {
        return Err(format!("no such directory {}", parent.display()));
    }
    if !parent.is_dir() {
        return Err(format!("{} is not a directory", parent.display()));
    }
    Ok(())
}

/// `olang --watch script.ol` -- the edit-run loop. Each run is a child
/// process of this same binary (without --watch): a crash, a panic, or
/// os.exit ends the run, never the watcher. Changes are detected by
/// polling the newest mtime of every .ol file at or below the script's
/// directory -- no dependency, and a save mid-run queues an immediate
/// rerun. Ctrl+C stops watcher and child together (same process group).
/// `NAME=VALUE` flags read, or the message.
fn param_pairs(params: &[String]) -> Result<Vec<(String, String)>, String> {
    params
        .iter()
        .map(|p| crate::notebook::parse_param_flag(p))
        .collect()
}

/// `olang notebook export | pin | app`.
fn notebook_command(action: NotebookAction) -> i32 {
    let abs = |p: &std::path::Path| std::path::absolute(p).unwrap_or(p.to_path_buf());
    let need_notebook = |f: &std::path::Path| -> Result<PathBuf, i32> {
        let f = abs(f);
        if !f.is_file() || !crate::notebook::is_notebook(&f) {
            eprintln!(
                "olang notebook: {} is no notebook (an .olmd file)",
                f.display()
            );
            return Err(2);
        }
        Ok(f)
    };
    match action {
        NotebookAction::Export {
            file,
            html,
            pdf,
            json,
            rows,
            paper,
            outputs,
            params,
        } => {
            let file = match need_notebook(&file) {
                Ok(f) => f,
                Err(c) => return c,
            };
            let overrides = match param_pairs(&params) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("olang: {}", e);
                    return 2;
                }
            };
            let html = html.map(|p| abs(&p));
            let pdf = pdf.map(|p| abs(&p));
            let json_out = json.map(|p| if p.as_os_str() == "-" { p } else { abs(&p) });
            let html = if html.is_none() && pdf.is_none() && json_out.is_none() {
                Some(file.with_extension("html"))
            } else {
                html
            };
            let text = match std::fs::read_to_string(&file) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("olang notebook export: {}: {}", file.display(), e);
                    return 1;
                }
            };
            let doc = match &outputs {
                Some(o) => match std::fs::read_to_string(abs(o))
                    .map_err(|e| e.to_string())
                    .and_then(|t| {
                        serde_json::from_str::<serde_json::Value>(&t).map_err(|e| e.to_string())
                    }) {
                    Ok(d) => d,
                    Err(e) => {
                        eprintln!("olang notebook export: --outputs {}: {}", o.display(), e);
                        return 1;
                    }
                },
                None => match crate::repl_serve::run_notebook(
                    &file,
                    &overrides,
                    &crate::repl_serve::RunOptions {
                        rows,
                        twins: true,
                        transparent: paper.is_some(),
                    },
                ) {
                    Ok(d) => d,
                    Err(e) => {
                        eprintln!("{}", e);
                        return 1;
                    }
                },
            };
            let text = doc
                .get("text")
                .and_then(|t| t.as_str())
                .map(str::to_string)
                .unwrap_or(text);
            // what it writes, into folders made as needed
            for p in [&json_out, &html, &pdf].into_iter().flatten() {
                if p.as_os_str() != "-"
                    && let Some(d) = p.parent().filter(|d| !d.as_os_str().is_empty())
                {
                    let _ = std::fs::create_dir_all(d);
                }
            }
            if let Some(j) = &json_out {
                let body = serde_json::to_string(&doc).unwrap_or_default();
                if j.as_os_str() == "-" {
                    println!("{}", body);
                } else if let Err(e) = std::fs::write(j, body) {
                    eprintln!("olang notebook export: {}: {}", j.display(), e);
                    return 1;
                } else {
                    eprintln!("wrote {}", j.display());
                }
            }
            let page = crate::notebook_export::page_html(
                &text,
                &file,
                &doc,
                crate::notebook_export::Mode::Export,
            );
            if let Some(h) = &html {
                if let Err(e) = std::fs::write(h, &page) {
                    eprintln!("olang notebook export: {}: {}", h.display(), e);
                    return 1;
                }
                eprintln!("wrote {}", h.display());
            }
            if let Some(p) = &pdf {
                match print_pdf(&page, p) {
                    Ok(()) => eprintln!("wrote {}", p.display()),
                    Err(e) => {
                        eprintln!("olang notebook export --pdf: {}", e);
                        return 1;
                    }
                }
            }
            0
        }
        NotebookAction::Pin {
            file,
            check,
            params,
        } => {
            let file = match need_notebook(&file) {
                Ok(f) => f,
                Err(c) => return c,
            };
            let overrides = match param_pairs(&params) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("olang: {}", e);
                    return 2;
                }
            };
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let doc = match crate::repl_serve::run_notebook(
                &file,
                &overrides,
                &crate::repl_serve::RunOptions::default(),
            ) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("{}", e);
                    return 1;
                }
            };
            let nb = crate::notebook::parse(&text);
            let entries = crate::notebook_export::cell_entries(&nb, &doc);
            let mut pins = Vec::new();
            for (c, e) in nb.cells.iter().zip(entries) {
                if !c.options.pin {
                    continue;
                }
                let Some(name) = c.options.name.clone() else {
                    continue;
                };
                let out = e
                    .and_then(|e| e.get("reply"))
                    .filter(|r| !r.is_null())
                    .and_then(|r| crate::notebook_export::pin_of(r, None));
                pins.push((name, out));
            }
            let after = crate::notebook::with_pins(&text, &pins);
            let names: Vec<&str> = pins.iter().map(|p| p.0.as_str()).collect();
            if check {
                let before: Vec<(String, String)> = crate::notebook::pinned_outputs(&text)
                    .into_iter()
                    .map(|(o, b)| (o.cell, b))
                    .collect();
                let now: Vec<(String, String)> = crate::notebook::pinned_outputs(&after)
                    .into_iter()
                    .map(|(o, b)| (o.cell, b))
                    .collect();
                let differ: Vec<&str> = names
                    .iter()
                    .copied()
                    .filter(|n| {
                        before.iter().find(|(c, _)| c == n).map(|x| &x.1)
                            != now.iter().find(|(c, _)| c == n).map(|x| &x.1)
                    })
                    .collect();
                if differ.is_empty() {
                    println!(
                        "{}: {} pinned output{} as kept",
                        file.display(),
                        names.len(),
                        if names.len() == 1 { "" } else { "s" }
                    );
                    0
                } else {
                    println!(
                        "{}: pinned output{} differ from the run: {}",
                        file.display(),
                        if differ.len() == 1 { "" } else { "s" },
                        differ.join(", ")
                    );
                    1
                }
            } else {
                if after != text
                    && let Err(e) = std::fs::write(&file, &after)
                {
                    eprintln!("olang notebook pin: {}: {}", file.display(), e);
                    return 1;
                }
                if names.is_empty() {
                    println!("{}: no cell is pinned (`pin: true`)", file.display());
                } else {
                    println!("{}: pinned {}", file.display(), names.join(", "));
                }
                0
            }
        }
        NotebookAction::App {
            file,
            out,
            web,
            port,
        } => {
            let file = match need_notebook(&file) {
                Ok(f) => f,
                Err(c) => return c,
            };
            let Some(web) = crate::notebook_export::web_sdk_dir(web.as_deref()) else {
                eprintln!(
                    "olang notebook app: web-sdk is not found. Name its folder (the one holding olang.toml and lib/server.ol), for example\n  olang notebook app {} --web ~/src/olang/frameworks/web-sdk\nor set WEB_SDK_DIR to it, or shelve it once (`otc shelf add <that folder>`).",
                    file.display()
                );
                return 1;
            };
            let stem = file
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("notebook")
                .to_string();
            let out = out
                .map(|o| abs(&o))
                .unwrap_or_else(|| file.with_file_name(format!("{}-app", stem)));
            match crate::notebook_export::write_app(&file, &out, &web, port) {
                Ok(files) => {
                    for f in files {
                        println!("wrote {}", f.display());
                    }
                    println!("run it: olang run {}", out.join("main.ol").display());
                    0
                }
                Err(e) => {
                    eprintln!("{}", e);
                    1
                }
            }
        }
    }
}

/// A page printed to a PDF through WebKit (macOS's own, by `osascript`):
/// paginated as Safari prints it, margins of half an inch, light.
fn print_pdf(page: &str, out: &std::path::Path) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err(
            "a PDF is printed by macOS's WebKit: on this system, print the HTML page".to_string(),
        );
    }
    let dir = std::env::temp_dir().join(format!("olang-pdf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let html = dir.join("page.html");
    let js = dir.join("print.js");
    std::fs::write(&html, page).map_err(|e| e.to_string())?;
    std::fs::write(&js, crate::notebook_export::PDF_SCRIPT).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(out);
    let run = std::process::Command::new("/usr/bin/osascript")
        .arg("-l")
        .arg("JavaScript")
        .arg(&js)
        .arg(&html)
        .arg(out)
        .output()
        .map_err(|e| format!("osascript: {}", e));
    let _ = std::fs::remove_dir_all(&dir);
    let run = run?;
    let said = String::from_utf8_lossy(&run.stdout).trim().to_string();
    if out.is_file() && said == "ok" {
        Ok(())
    } else {
        Err(format!(
            "WebKit printed nothing ({}{})",
            said,
            String::from_utf8_lossy(&run.stderr).trim()
        ))
    }
}

/// `olang run x.olmd --for …`: the notebook run once a parameter set, each
/// a child `olang run` with the set's `--param`s after the ones given (a
/// set's name replaces a given param of the same name), under a line that
/// says the set. The exit is the first failing run's (0 when all pass).
fn run_for_each(
    cli: &Cli,
    file: &std::path::Path,
    spec: &str,
    params: &[String],
    args: &[String],
) -> i32 {
    use std::io::Write as _;
    let sets = match crate::notebook::param_sets(spec) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("olang: {}", e);
            return 2;
        }
    };
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("olang --for: cannot find its own executable: {}", e);
            return 1;
        }
    };
    let mut worst = 0;
    for (k, set) in sets.iter().enumerate() {
        let said = set
            .iter()
            .map(|(n, v)| format!("{} = {}", n, v))
            .collect::<Vec<_>>()
            .join(" · ");
        if k > 0 {
            println!();
        }
        println!("── {} ({} of {})", said, k + 1, sets.len());
        let _ = std::io::stdout().flush();
        let mut cmd = std::process::Command::new(&exe);
        if let Some(d) = cli.deny.as_deref() {
            cmd.arg("--deny").arg(d);
        }
        if cli.no_ovm {
            cmd.arg("--no-ovm");
        }
        cmd.arg("run").arg(file);
        for p in params {
            let name = p.split_once('=').map(|x| x.0.trim()).unwrap_or("");
            if !set.iter().any(|(n, _)| n == name) {
                cmd.arg("--param").arg(p);
            }
        }
        for (n, v) in set {
            cmd.arg("--param").arg(format!("{}={}", n, v));
        }
        cmd.args(args);
        let code = match cmd.status() {
            Ok(st) => st.code().unwrap_or(1),
            Err(e) => {
                eprintln!("olang --for: {}", e);
                1
            }
        };
        if code != 0 && worst == 0 {
            worst = code;
        }
    }
    worst
}

fn watch_loop(script: &std::path::Path, deny: Option<&str>, script_args: &[String]) -> i32 {
    use std::time::{Duration, SystemTime};
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("--watch: cannot find own executable: {}", e);
            return 1;
        }
    };
    let dir = script
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."))
        .to_path_buf();
    let latest_mtime = || -> SystemTime {
        let mut newest = SystemTime::UNIX_EPOCH;
        for f in crate::tools::discover_sources(&dir) {
            if let Ok(meta) = std::fs::metadata(&f)
                && let Ok(m) = meta.modified()
                && m > newest
            {
                newest = m;
            }
        }
        newest
    };
    loop {
        let baseline = latest_mtime();
        eprintln!("-- watch: running {} --", script.display());
        let mut cmd = std::process::Command::new(&exe);
        if let Some(d) = deny {
            cmd.arg("--deny").arg(d);
        }
        let status = cmd.arg(script).args(script_args).status();
        match status {
            Ok(s) => eprintln!(
                "-- watch: exited {} -- waiting for changes (Ctrl+C quits) --",
                s.code()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "by signal".to_string())
            ),
            Err(e) => {
                eprintln!("--watch: failed to run {}: {}", script.display(), e);
                return 1;
            }
        }
        while latest_mtime() <= baseline {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// `olang test --watch`: re-run `olang <argv>` whenever a .ol file under
/// `dir` changes. The same loop `--watch` runs for a program, over any
/// subcommand.
fn watch_argv(dir: &std::path::Path, argv: &[String]) -> i32 {
    use std::time::{Duration, SystemTime};
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("--watch: cannot find own executable: {}", e);
            return 1;
        }
    };
    let latest_mtime = || -> SystemTime {
        let mut newest = SystemTime::UNIX_EPOCH;
        for f in crate::tools::discover_sources(dir) {
            if let Ok(meta) = std::fs::metadata(&f)
                && let Ok(m) = meta.modified()
                && m > newest
            {
                newest = m;
            }
        }
        newest
    };
    loop {
        let baseline = latest_mtime();
        eprintln!("-- watch: olang {} --", argv.join(" "));
        match std::process::Command::new(&exe).args(argv).status() {
            Ok(s) => eprintln!(
                "-- watch: exited {} -- waiting for changes (Ctrl+C quits) --",
                s.code()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "by signal".to_string())
            ),
            Err(e) => {
                eprintln!("--watch: failed to run olang {}: {}", argv.join(" "), e);
                return 1;
            }
        }
        while latest_mtime() <= baseline {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// Print an error from running a file.
fn show_file_parse_error(
    error: &crate::parser::ParseError,
    file_path: &std::path::Path,
    source: &str,
) {
    eprintln!("\n{}", "═══ Parse Error ═══".bright_red().bold());
    eprintln!(
        "  {}: {}",
        "File".bright_blue().bold(),
        file_path.display().to_string().bright_white()
    );

    match error {
        crate::parser::ParseError::InvalidSyntaxWithPosition {
            message,
            line,
            column,
            snippet,
        } => {
            eprintln!(
                "  {}: {}",
                "Error".bright_red().bold(),
                message.bright_white()
            );
            eprintln!(
                "  {}: Line {}, Column {}",
                "Location".bright_yellow().bold(),
                line.to_string().bright_cyan(),
                column.to_string().bright_cyan()
            );

            if !snippet.trim().is_empty() {
                eprintln!("\n  {}", "Code Context:".bright_blue().bold());
                show_highlighted_snippet(snippet);
            }
        }
        crate::parser::ParseError::UnexpectedTokenWithPosition {
            token,
            line,
            column,
            snippet,
        } => {
            eprintln!(
                "  {}: Unexpected token '{}'",
                "Error".bright_red().bold(),
                token.bright_yellow().bold()
            );
            eprintln!(
                "  {}: Line {}, Column {}",
                "Location".bright_yellow().bold(),
                line.to_string().bright_cyan(),
                column.to_string().bright_cyan()
            );

            if !snippet.trim().is_empty() {
                eprintln!("\n  {}", "Code Context:".bright_blue().bold());
                show_highlighted_snippet(snippet);
            }
        }
        _ => {
            eprintln!("  {}: {}", "Error".bright_red().bold(), error);
        }
    }

    // Get suggestions
    let parser = OlangParser::new();
    let suggestions = parser.get_suggestions(error, source);

    if !suggestions.is_empty() {
        eprintln!("\n  {}", "Suggestions:".bright_cyan().bold());
        for suggestion in suggestions {
            show_suggestion(&suggestion);
        }
    }

    // Show help topics
    eprintln!("\n  {}", "Help:".bright_cyan().bold());
    eprintln!("    • Type {} for syntax help", "olang -h".bright_cyan());

    eprintln!();
}

/// Print an interpreter error with its context and suggestions.
fn show_classic_interpreter_error(
    error: &crate::interpreter::InterpreterError,
    file_path: &std::path::Path,
    interpreter: &crate::interpreter::Interpreter,
    location: Option<crate::ast::ErrorLocation>,
    source: &str,
) {
    // Restore before reporting (idempotent; the callers restore already).
    crate::stdlib::tty::restore_terminal();
    eprintln!("\n{}", "═══ Execution Error ═══".bright_red().bold());

    let formatted_error = interpreter.format_error(error);

    if let Some(loc) = location {
        // Located: render the source line with a caret through miette so
        // the error points at where it happened, then the call stack. An
        // error raised inside an imported module names that module's
        // file and shows its line — not the importer's `use` statement.
        let module_source = loc.file.as_deref().and_then(|f| {
            std::fs::read_to_string(f)
                .ok()
                .map(|src| (f.to_string(), src))
        });
        let (display_name, display_source): (String, &str) = match &module_source {
            Some((name, src)) => (name.clone(), src.as_str()),
            None => (file_path.display().to_string(), source),
        };
        let offset = byte_offset_of(display_source, loc.line as usize, loc.column as usize);
        let mut diagnostic = miette::MietteDiagnostic::new(formatted_error.clone()).with_label(
            miette::LabeledSpan::at_offset(offset, "error occurred here"),
        );
        if let Some(hint) = &loc.hint {
            diagnostic = diagnostic.with_help(hint.clone());
        }
        let report = miette::Report::new(diagnostic).with_source_code(
            crate::diag_source::CharSource::new(display_name, display_source.to_string()),
        );
        eprintln!("{:?}", report);
        if !loc.call_stack.is_empty() {
            eprintln!("  {}", "Call stack (outermost first):".bright_blue().bold());
            for name in &loc.call_stack {
                eprintln!("    → {}", name.bright_white());
            }
            eprintln!();
        }
    } else {
        eprintln!(
            "  {}: {}",
            "File".bright_blue().bold(),
            file_path.display().to_string().bright_white()
        );
        eprintln!("\n{}", formatted_error);
        eprintln!();
    }
}

/// Byte offset of a 1-based (line, column) position in `source` — what
/// miette's span labels want. Clamped to the source length.
fn byte_offset_of(source: &str, line: usize, column: usize) -> usize {
    let mut offset = 0usize;
    for (i, l) in source.split('\n').enumerate() {
        if i + 1 == line {
            // Column is 1-based and counted in characters; walk the line.
            let col_bytes: usize = l
                .chars()
                .take(column.saturating_sub(1))
                .map(|c| c.len_utf8())
                .sum();
            return (offset + col_bytes).min(source.len());
        }
        offset += l.len() + 1;
    }
    offset.min(source.len())
}

/// Print an interpreter error with its context and suggestions.
fn show_highlighted_snippet(snippet: &str) {
    let lines: Vec<&str> = snippet.lines().collect();

    for line in lines {
        if line.trim().is_empty() {
            continue;
        }

        if line.contains("^") {
            // This is the error pointer line - highlight it specially
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() >= 2 {
                let line_num = parts[0].trim();
                let pointer = parts[1];
                println!(
                    "    {}{}│ {}",
                    line_num.bright_black(),
                    " ".repeat(4 - line_num.len().min(4)),
                    pointer.bright_red().bold()
                );
            }
        } else {
            // Regular code line - apply basic syntax highlighting
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() >= 2 {
                let line_num = parts[0].trim();
                let code = parts[1];

                // Basic syntax highlighting
                let highlighted_code = apply_basic_highlighting(code);

                println!(
                    "    {}{}│ {}",
                    line_num.bright_blue(),
                    " ".repeat(4 - line_num.len().min(4)),
                    highlighted_code
                );
            }
        }
    }
}

fn apply_basic_highlighting(code: &str) -> String {
    let mut result = String::new();
    let mut chars = code.chars().peekable();
    let mut current_word = String::new();

    while let Some(ch) = chars.next() {
        match ch {
            // String literals
            '"' => {
                if !current_word.is_empty() {
                    result.push_str(&highlight_word(&current_word));
                    current_word.clear();
                }
                result.push_str(&format!("{}", "\"".bright_green()));

                // Consume the string content
                while let Some(str_ch) = chars.next() {
                    if str_ch == '"' {
                        result.push_str(&format!("{}", str_ch.to_string().bright_green()));
                        break;
                    } else if str_ch == '\\' {
                        result.push_str(&format!("{}", str_ch.to_string().bright_green()));
                        if let Some(escaped) = chars.next() {
                            result.push_str(&format!("{}", escaped.to_string().bright_green()));
                        }
                    } else {
                        result.push_str(&format!("{}", str_ch.to_string().bright_green()));
                    }
                }
            }
            // Numbers
            c if c.is_ascii_digit() => {
                current_word.push(c);

                // Look ahead to consume the full number
                while let Some(&next_ch) = chars.peek() {
                    if next_ch.is_ascii_digit() || next_ch == '.' || next_ch == '_' {
                        current_word.push(chars.next().unwrap());
                    } else {
                        break;
                    }
                }

                result.push_str(&format!("{}", current_word.bright_magenta()));
                current_word.clear();
            }
            // Identifiers and keywords
            c if c.is_alphabetic() || c == '_' => {
                current_word.push(c);
            }
            // Operators and punctuation
            '=' | '+' | '-' | '*' | '/' | '%' | '<' | '>' | '!' | '&' | '|' => {
                if !current_word.is_empty() {
                    result.push_str(&highlight_word(&current_word));
                    current_word.clear();
                }

                // Look ahead for compound operators
                let mut op = ch.to_string();
                if let Some(&next_ch) = chars.peek()
                    && ((next_ch == '=' && matches!(ch, '=' | '!' | '<' | '>'))
                        || (ch == '&' && next_ch == '&')
                        || (ch == '|' && next_ch == '|'))
                {
                    op.push(chars.next().unwrap());
                }
                result.push_str(&format!("{}", op.bright_yellow()));
            }
            // Brackets and parentheses
            '(' | ')' | '[' | ']' | '{' | '}' => {
                if !current_word.is_empty() {
                    result.push_str(&highlight_word(&current_word));
                    current_word.clear();
                }
                result.push_str(&format!("{}", ch.to_string().bright_cyan()));
            }
            // Other characters
            _ => {
                if !current_word.is_empty() {
                    result.push_str(&highlight_word(&current_word));
                    current_word.clear();
                }
                result.push(ch);
            }
        }
    }

    // Handle any remaining word
    if !current_word.is_empty() {
        result.push_str(&highlight_word(&current_word));
    }

    result
}

fn highlight_word(word: &str) -> String {
    match word {
        // Keywords
        "let" | "fn" | "if" | "else" | "match" | "for" | "while" | "loop" | "break"
        | "continue" | "true" | "false" | "import" | "export" | "type" | "async" | "await"
        | "try" | "catch" => {
            format!("{}", word.bright_blue().bold())
        }
        // Built-in functions
        "println" | "print" | "to_string" | "to_int" | "to_float" => {
            format!("{}", word.bright_green())
        }
        // Types
        "String" | "Int" | "Float" | "Bool" | "List" | "Map" => {
            format!("{}", word.bright_yellow())
        }
        // Default
        _ => word.to_string(),
    }
}

fn show_suggestion(suggestion: &ErrorSuggestion) {
    let severity_icon = match suggestion.severity {
        SuggestionSeverity::Error => "ERROR",
        SuggestionSeverity::Warning => "WARNING",
        SuggestionSeverity::Hint => "HINT",
        SuggestionSeverity::Info => "INFO",
    };

    let severity_color = match suggestion.severity {
        SuggestionSeverity::Error => "red",
        SuggestionSeverity::Warning => "yellow",
        SuggestionSeverity::Hint => "cyan",
        SuggestionSeverity::Info => "blue",
    };

    println!(
        "    {} {}",
        severity_icon,
        suggestion.message.color(severity_color).bold()
    );

    if let Some(fix) = &suggestion.fix {
        println!("      {}: {}", "Fix".bright_green().bold(), fix);
    }

    if let Some(help) = &suggestion.help {
        println!("      {}: {}", "Help".bright_blue().bold(), help);
    }
}

/// Trailer marking an `olang build` executable. The program is appended
/// to the runtime as `[source bytes][source len: u64 LE][MAGIC: 8]`, so
/// a build never touches a linker — a byte copy and an append suffice.
/// Rung A bundle: raw olang source appended, parsed at startup.
const OLANG_BUNDLE_MAGIC: &[u8; 8] = b"oLaNgBnd";
/// Rung B bundle: the *parsed* AST appended alongside the source, so a
/// built tool deserializes its program at startup instead of re-parsing it
/// (deserialize is ~20× faster than the parser for a real program). The
/// source travels too, only so runtime error snippets still render.
const OLANG_AST_MAGIC: &[u8; 8] = b"oLaNgAsT";
/// Rung "transparent binary": [source][ast][meta][3 x u64 lens][magic].
const OLANG_META_MAGIC: &[u8; 8] = b"oLaNgMeT";
/// The highest meta format this build knows how to interpret. A bundle
/// claiming more is refused rather than guessed at: `format` selects
/// which bytes the digest covers, so reading a future layout under
/// today's rules would print "verified" about a check that never
/// examined what the newer format binds.
const OLANG_META_FORMAT: u32 = 4;

/// The exit code of a built program whose payload another runtime made
/// (another olang version, AST format or commit): it is refused, never
/// guessed at (OL-443).
const EXIT_PAYLOAD_MISMATCH: i32 = 65;

/// The transparency record a built binary carries alongside its program:
/// enough for `olang inspect` to reproduce, verify, and reason about the
/// artifact without any external context.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
struct BundleMeta {
    /// Meta format version, for forward compatibility.
    format: u32,
    /// The olang that built this binary.
    olang_version: String,
    /// Format 4: the shape of the AST it carries (`crate::version::AST_FORMAT`)
    /// and the commit of the olang that built it. A runtime runs a payload
    /// only when the version, this and (when both know it) the commit are
    /// its own.
    #[serde(default)]
    ast_format: String,
    #[serde(default)]
    build_commit: String,
    /// The path the source was built from (basename context only).
    source_path: String,
    /// sha256 (hex) of the embedded source bytes alone. Kept for a
    /// human-legible per-file checksum and for reading pre-`digest` bundles.
    sha256: String,
    /// sha256 (hex) over the *whole* transparency payload. Format 4: the
    /// runtime identity (version, AST format, commit) ‖ source ‖ AST ‖
    /// manifest ‖ lockfile ‖ the application section's sha256. Format 3:
    /// source ‖ AST ‖ manifest ‖ lockfile — binds the executed AST, so a
    /// swapped program is caught. Format 2: source ‖ manifest ‖ lockfile
    /// (no AST; verified with `payload_digest_v2`). Empty on pre-digest
    /// bundles (fall back to `sha256`). The `format` field selects which.
    #[serde(default)]
    digest: String,
    /// The package's olang.toml, verbatim, when the source lived in one.
    #[serde(default)]
    manifest: Option<String>,
    /// The package's olang.lock, verbatim, when present.
    #[serde(default)]
    lockfile: Option<String>,
    /// The operating system the binary was built on (`std::env::consts::OS`,
    /// e.g. "macos", "linux"). Informational provenance: unlike
    /// `olang_version`, it is not part of the integrity digest. Empty when
    /// read from a binary built before this field existed. A native `olang
    /// build` binary is platform-specific; this tells you which platform if
    /// it turns up on another machine.
    #[serde(default)]
    built_os: String,
    /// The CPU architecture the binary was built on
    /// (`std::env::consts::ARCH`, e.g. "aarch64", "x86_64").
    #[serde(default)]
    built_arch: String,
    /// The tier profile (`ovm::warm` TOML) the build machine's sidecar
    /// held for this source, when one existed — a run of the source
    /// before building leaves it. The built binary installs it at
    /// startup, so its first run on any machine pre-compiles and
    /// pre-specializes the proven-hot functions. A hint like every warm
    /// profile: it can never change a result, so it is provenance, not
    /// integrity — and deliberately outside the digest, like `built_os`.
    #[serde(default)]
    warm: Option<String>,
    /// An application's section (`olang build --app`): its length (it sits
    /// just before the source), its sha256, and the absolute path its
    /// entry had, which the program runs as so its `use`s resolve as they
    /// did when it was built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app: Option<AppMeta>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct AppMeta {
    len: u64,
    sha256: String,
    entry: String,
    files: usize,
}

/// An application's files (virtual path, bytes), its dependency map
/// (virtual roots) and its entry's virtual path.
type AppFiles = (
    Vec<(PathBuf, Vec<u8>)>,
    std::collections::HashMap<String, PathBuf>,
    PathBuf,
);

/// The files an application carries and its dependency map: every module
/// the entry's `use`s load (found by loading them, not running the
/// entry), each package's olang.toml, and the assets they declare.
fn collect_app(
    source_abs: &std::path::Path,
    program: &crate::ast::Program,
) -> anyhow::Result<AppFiles> {
    use std::collections::{BTreeSet, HashMap};
    let mut interp = crate::Interpreter::new();
    interp.set_current_file(source_abs);
    let mut deps: HashMap<String, PathBuf> = HashMap::new();
    let root = crate::pkg::manifest::Manifest::find_root(source_abs);
    if let Some(root) = &root {
        let (map, missing) =
            crate::pkg::install_lenient(root, &crate::pkg::InstallOptions::default());
        if let Some((name, reason)) = missing.into_iter().next() {
            anyhow::bail!("dependency '{}' cannot be resolved: {}", name, reason);
        }
        deps.extend(map);
        if let Ok(m) = crate::pkg::manifest::Manifest::load(root) {
            deps.entry(m.package.name.clone())
                .or_insert_with(|| root.clone());
        }
    }
    interp.set_dependency_map(deps.clone());
    let loaded = interp
        .preload_uses(program)
        .map_err(|e| anyhow::anyhow!("loading the program's modules: {}", e))?;
    // Every path by its real place: a dependency named through a symbolic
    // link (`../../libraries/ui`, the link in a worktree) had some of
    // its files loaded by the link's path and some by the real one, so
    // the latter were carried outside the package and its own `use
    // lib.x` found nothing in the application (OL-537).
    let real = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let deps: HashMap<String, PathBuf> = deps.iter().map(|(n, p)| (n.clone(), real(p))).collect();
    let root = root.map(|r| real(&r));
    let mut paths: BTreeSet<PathBuf> = loaded
        .into_iter()
        .filter(|p| p.is_file())
        .map(|p| real(&p))
        .collect();
    paths.insert(real(source_abs));
    let source_abs = &real(source_abs);
    let mut roots: BTreeSet<PathBuf> = deps.values().cloned().collect();
    if let Some(r) = &root {
        roots.insert(r.clone());
    }
    for r in &roots {
        for f in ["olang.toml", "olang.lock"] {
            if r.join(f).is_file() {
                paths.insert(r.join(f));
            }
        }
        if let Ok(m) = crate::pkg::manifest::Manifest::load(r) {
            for a in &m.package.assets {
                let at = r.join(a);
                if at.is_file() {
                    paths.insert(at);
                } else if at.is_dir() {
                    let mut stack = vec![at];
                    while let Some(d) = stack.pop() {
                        for entry in std::fs::read_dir(&d)?.flatten() {
                            let p = entry.path();
                            if p.is_dir() {
                                stack.push(p);
                            } else if p.is_file() {
                                paths.insert(p);
                            }
                        }
                    }
                } else {
                    anyhow::bail!(
                        "{}: the asset \"{}\" does not exist",
                        r.join("olang.toml").display(),
                        a
                    );
                }
            }
        }
    }
    // Every path the application carries is virtual: a package's files
    // under its name, wherever the build machine kept it (the checkout,
    // OLANG_HOME's shelf), so the same sources build the same bytes.
    let entry_dir = root
        .clone()
        .or_else(|| source_abs.parent().map(|p| p.to_path_buf()))
        .unwrap_or_default();
    let layout = crate::vfs::virtual_layout(&deps, &entry_dir);
    let mut files = Vec::new();
    for p in paths {
        let bytes =
            std::fs::read(&p).map_err(|e| anyhow::anyhow!("reading {}: {}", p.display(), e))?;
        files.push((crate::vfs::virtualize(&layout, &p, &entry_dir), bytes));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let virtual_deps = deps
        .iter()
        .map(|(name, real)| {
            (
                name.clone(),
                crate::vfs::virtualize(&layout, real, &entry_dir),
            )
        })
        .collect();
    let entry = crate::vfs::virtualize(&layout, source_abs, &entry_dir);
    Ok((files, virtual_deps, entry))
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// Length-framed sha256 over a sequence of byte parts: each part's length
/// (u64 LE) then its bytes, so no concatenation boundary is ambiguous and
/// an empty part hashes distinctly from an absent one.
fn digest_hex(parts: &[&[u8]]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for part in parts {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part);
    }
    format!("{:x}", h.finalize())
}

/// The transparency digest (format 3): sha256 over the whole executed
/// payload — source, the compiled **AST** (the bytes that actually run),
/// the manifest, and the lockfile. Binding the AST is what makes
/// `inspect --verify` catch a swapped program: the source is only *shown*,
/// the AST is what *executes*, so a checksum over source alone left the
/// running code unauthenticated.
fn payload_digest(
    source: &[u8],
    ast: &[u8],
    manifest: Option<&str>,
    lockfile: Option<&str>,
) -> String {
    digest_hex(&[
        source,
        ast,
        manifest.unwrap_or("").as_bytes(),
        lockfile.unwrap_or("").as_bytes(),
    ])
}

/// The format-4 digest: the runtime identity the payload was built for,
/// then everything format 3 binds, then the application section's sha256
/// (empty for a plain build). Binding the version means a payload cannot
/// be relabelled for another runtime and still verify.
fn payload_digest_v4(meta: &BundleMeta, source: &[u8], ast: &[u8]) -> String {
    let app = meta.app.as_ref().map(|a| a.sha256.as_str()).unwrap_or("");
    digest_hex(&[
        b"olang-payload-4",
        meta.olang_version.as_bytes(),
        meta.ast_format.as_bytes(),
        meta.build_commit.as_bytes(),
        source,
        ast,
        meta.manifest.as_deref().unwrap_or("").as_bytes(),
        meta.lockfile.as_deref().unwrap_or("").as_bytes(),
        app.as_bytes(),
    ])
}

/// The digest a bundle's record should carry, by its format, and what it
/// covers.
fn digest_for(meta: &BundleMeta, source: &[u8], ast: &[u8]) -> (String, &'static str) {
    if meta.format >= 4 {
        (
            payload_digest_v4(meta, source, ast),
            "runtime version + AST format + commit + source + AST + manifest + lockfile + app files",
        )
    } else if meta.format == 3 {
        (
            payload_digest(
                source,
                ast,
                meta.manifest.as_deref(),
                meta.lockfile.as_deref(),
            ),
            "source + AST + manifest + lockfile",
        )
    } else {
        (
            payload_digest_v2(source, meta.manifest.as_deref(), meta.lockfile.as_deref()),
            "source + manifest + lockfile (format 2: AST unbound)",
        )
    }
}

/// Why this runtime must not run a payload, if it must not: another olang
/// version, another AST format, or another commit (when both know theirs).
/// A payload with no record (an old rung-B bundle) carries an AST of no
/// known shape, and one older than format 4 says no AST format: both are
/// refused too. A rung-A bundle is source, parsed here, and always runs.
fn runtime_mismatch(meta: Option<&BundleMeta>) -> Option<String> {
    let Some(m) = meta else {
        return Some("it was built by an olang too old to say which".to_string());
    };
    if m.olang_version != crate::VERSION {
        return Some(format!(
            "it was built by olang {}, and this runtime is olang {}",
            m.olang_version,
            crate::VERSION
        ));
    }
    if m.format < 4 {
        return Some(format!(
            "it was built by an olang {} from before payloads named their AST format",
            m.olang_version
        ));
    }
    if m.ast_format != crate::version::AST_FORMAT {
        return Some(format!(
            "its program is in AST format {}, and this runtime reads {}",
            if m.ast_format.is_empty() {
                "(none)"
            } else {
                &m.ast_format
            },
            crate::version::AST_FORMAT
        ));
    }
    let here = crate::version::BUILD_COMMIT;
    if !m.build_commit.is_empty() && !here.is_empty() && m.build_commit != here {
        return Some(format!(
            "it was built by olang {} at commit {}, and this runtime is commit {}",
            m.olang_version,
            short_commit(&m.build_commit),
            short_commit(here)
        ));
    }
    None
}

fn short_commit(c: &str) -> &str {
    &c[..c.len().min(12)]
}

/// The pre-0.59-hardening digest layout (source ‖ manifest ‖ lockfile, no
/// AST), kept so `--verify` still validates format-2 bundles built before
/// the AST was bound in. New builds are format 3.
fn payload_digest_v2(source: &[u8], manifest: Option<&str>, lockfile: Option<&str>) -> String {
    digest_hex(&[
        source,
        manifest.unwrap_or("").as_bytes(),
        lockfile.unwrap_or("").as_bytes(),
    ])
}

/// Does the embedded source parse to exactly the AST the binary runs? A
/// built binary executes its embedded AST, not its source, so this is the
/// check that makes the printed source honest: the program a reviewer reads
/// is the program that runs. A tamperer who swaps the AST but keeps the
/// clean source fails here — forcing their code into the visible source.
fn source_matches_ast(source: &str, program: &crate::ast::Program) -> bool {
    matches!(OlangParser::new().parse(source), Ok(reparsed) if &reparsed == program)
}

/// A program bundled into an `olang build` executable.
enum Bundle {
    /// Rung A: just the source (older bundles, or a fallback).
    Source(String),
    /// Rung B: the pre-parsed AST, with the source kept for error rendering.
    /// `ast_bytes` is the raw on-disk AST JSON — retained (not re-serialized)
    /// so `inspect --verify` can hash exactly what executes; a re-serialize
    /// could differ byte-for-byte for the same program (serde is not
    /// canonical), which would make the digest lie.
    Ast {
        meta: Option<Box<BundleMeta>>,
        program: Box<crate::ast::Program>,
        source: String,
        ast_bytes: Vec<u8>,
        /// An application's section, its checksum verified.
        app: Option<Vec<u8>>,
    },
}

/// If this executable was produced by `olang build`, return the program
/// appended to it — the pre-parsed AST (rung B) when present, else the raw
/// source (rung A). `None` for the plain `olang` binary.
fn embedded_program() -> Option<Result<Bundle, String>> {
    let exe = std::env::current_exe().ok()?;
    // A code layer outside the bundle, when the application names one and
    // its active layer passes every check (src/layers.rs): its verified
    // bytes run, read from memory. Otherwise the bundled program below.
    if let Some(bytes) = crate::layers::choose(&exe, |bytes| {
        let mut c = std::io::Cursor::new(bytes);
        match bundle_record_from(&mut c, bytes.len() as u64) {
            Some(BundleRecord::Ast(meta)) => match runtime_mismatch(meta.as_ref()) {
                None => Ok(()),
                Some(why) => Err(why),
            },
            Some(BundleRecord::Source) => Ok(()),
            None => Err("its app.olb is not an olang payload".to_string()),
        }
    }) {
        let total = bytes.len() as u64;
        if let Some(b) = read_bundle_from(&mut std::io::Cursor::new(bytes), total, false) {
            crate::boot_trace::mark("the application's code layer read and checked");
            return Some(Ok(b));
        }
    }
    let sidecar = app_sidecar(&exe);
    let candidates = std::iter::once(exe).chain(sidecar);
    for at in candidates {
        // The payload's record is read, and its runtime checked, before
        // its AST is: an AST another runtime wrote may not even parse
        // here, and must never be run as if it meant what it meant there.
        match bundle_record(&at) {
            None => continue,
            Some(BundleRecord::Source) => {}
            Some(BundleRecord::Ast(meta)) => {
                if let Some(why) = runtime_mismatch(meta.as_ref()) {
                    return Some(Err(format!(
                        "olang: refusing to run {}: {}. Rebuild it with this olang \
                         (`olang build`), or run it with the olang that built it.",
                        at.display(),
                        why
                    )));
                }
            }
        }
        // to run: a section that says each file's sum is checked a file at
        // a time as the program reads them, not whole before it starts
        if let Some(b) = read_bundle_with(&at, false) {
            crate::boot_trace::mark("the application's program read and checked");
            return Some(Ok(b));
        }
    }
    None
}

/// What a bundle's footer says before its program is read.
#[allow(clippy::large_enum_variant)] // one, read once at start
enum BundleRecord {
    /// Rung A: source, parsed by whichever runtime runs it.
    Source,
    /// An AST payload, with its transparency record when it has one
    /// (rung B has none).
    Ast(Option<BundleMeta>),
}

/// The kind of bundle `path` ends with, and its record: only the footer
/// and the record are read. `None` when it carries no bundle, or its
/// record does not read.
fn bundle_record(path: &std::path::Path) -> Option<BundleRecord> {
    let mut f = std::fs::File::open(path).ok()?;
    let total = f.metadata().ok()?.len();
    bundle_record_from(&mut f, total)
}

fn bundle_record_from<R: std::io::Read + std::io::Seek>(
    f: &mut R,
    total: u64,
) -> Option<BundleRecord> {
    use std::io::SeekFrom;
    if total < 16 {
        return None;
    }
    f.seek(SeekFrom::End(-8)).ok()?;
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic).ok()?;
    if &magic == OLANG_BUNDLE_MAGIC {
        return Some(BundleRecord::Source);
    }
    if &magic == OLANG_AST_MAGIC {
        return Some(BundleRecord::Ast(None));
    }
    if &magic != OLANG_META_MAGIC || total < 32 {
        return None;
    }
    f.seek(SeekFrom::End(-32)).ok()?;
    let mut lens = [0u8; 24];
    f.read_exact(&mut lens).ok()?;
    let meta_len = u64::from_le_bytes(lens[16..24].try_into().ok()?);
    if meta_len == 0 || meta_len.checked_add(32)? > total {
        return None;
    }
    f.seek(SeekFrom::End(-(32 + meta_len as i64))).ok()?;
    let mut buf = vec![0u8; meta_len as usize];
    f.read_exact(&mut buf).ok()?;
    let meta: BundleMeta = serde_json::from_slice(&buf).ok()?;
    validate_meta(&meta)?;
    Some(BundleRecord::Ast(Some(meta)))
}

/// The name a plain runtime is installed under: started by this name it
/// is olang itself, whatever lies beside it.
#[cfg(all(unix, not(target_os = "macos")))]
const PLAIN_RUNTIME_NAME: &str = "olang";

/// Linux (and other Unix that is not macOS): an application's program
/// beside the runtime, found by the name the runtime was started under.
/// A package installs the runtime once as `olang`, the program as
/// `<Name>.olb` (`olang build --payload`) and a link `<Name>` to `olang`
/// in the same folder; started as `<Name>`, olang runs `<Name>.olb`
/// (OL-664: a package no longer carries the runtime twice). The running
/// file itself is found through the link (`/proc/self/exe`), so the
/// folder is the runtime's, not one a caller names. Started as `olang`
/// it is a plain olang: a stray `.olb` beside it never runs in its place.
#[cfg(all(unix, not(target_os = "macos")))]
fn named_sidecar(exe: &std::path::Path) -> Option<PathBuf> {
    let started_as = std::env::args_os().next()?;
    let name = std::path::Path::new(&started_as)
        .file_name()?
        .to_str()?
        .to_string();
    if name == PLAIN_RUNTIME_NAME || name.is_empty() {
        return None;
    }
    let sidecar = exe.parent()?.join(format!("{name}.olb"));
    sidecar.is_file().then_some(sidecar)
}

/// A macOS application's program, beside its executable: a signed
/// executable must end where its Mach-O ends, so an app bundler puts the
/// plain runtime in `Contents/MacOS/` and the program (`olang build
/// --payload`) in `Contents/Resources/app.olb`. Only that layout: a
/// stray file beside an ordinary `olang` never runs in its place.
fn app_sidecar(exe: &std::path::Path) -> Option<PathBuf> {
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(sidecar) = named_sidecar(exe) {
        return Some(sidecar);
    }
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    if macos.file_name()? != "MacOS"
        || contents.file_name()? != "Contents"
        || bundle.extension()? != "app"
    {
        return None;
    }
    let sidecar = contents.join("Resources").join("app.olb");
    sidecar.is_file().then_some(sidecar)
}

/// Read a bundled program from any file — the shared reader behind both
/// self-execution and `olang inspect <binary>`.
/// Is this a plausible sha256 hex digest?
fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Field-level validation of a bundle's transparency record.
///
/// `read_bundle` already checks the *frame* — lengths, overflow, bounds —
/// so the payload cannot drive a bad allocation. This checks the
/// *contents*, which the frame says nothing about. Returning None makes
/// the bundle unreadable, which is the correct outcome: a transparency
/// record that cannot be interpreted must not produce a verdict, because
/// the only verdict worse than "unverifiable" is a confident wrong one.
fn validate_meta(meta: &BundleMeta) -> Option<()> {
    // An unknown format is the important one. `format` decides which
    // bytes the digest covers, and `>= 3` would silently accept a
    // format 9 bundle as if it were 3.
    if meta.format == 0 || meta.format > OLANG_META_FORMAT {
        return None;
    }
    // Digests are checked by string comparison, so a non-hex value could
    // never match and would report a mismatch that is really a malformed
    // record. Empty is legitimate: pre-digest bundles carry none.
    if !meta.digest.is_empty() && !is_sha256_hex(&meta.digest) {
        return None;
    }
    if !meta.sha256.is_empty() && !is_sha256_hex(&meta.sha256) {
        return None;
    }
    Some(())
}

fn read_bundle(path: &std::path::Path) -> Option<Bundle> {
    read_bundle_with(path, true)
}

/// `whole`: an application's section checked whole against its sha256
/// (`inspect`); else, when it says each file's sum, its files are checked
/// as they are read (a launch).
fn read_bundle_with(path: &std::path::Path, whole: bool) -> Option<Bundle> {
    let mut f = std::fs::File::open(path).ok()?;
    let total = f.metadata().ok()?.len();
    read_bundle_from(&mut f, total, whole)
}

/// `read_bundle_with` over any seekable bytes: a file, or a code layer
/// already read and verified (src/layers.rs), so what runs is exactly
/// what was checked.
fn read_bundle_from<R: std::io::Read + std::io::Seek>(
    f: &mut R,
    total: u64,
    whole: bool,
) -> Option<Bundle> {
    use std::io::SeekFrom;
    if total < 16 {
        return None;
    }
    // The last 8 bytes are the format marker.
    f.seek(SeekFrom::End(-8)).ok()?;
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic).ok()?;

    // Transparent binary: [source][ast][meta][src_len][ast_len][meta_len][MAGIC].
    if &magic == OLANG_META_MAGIC {
        if total < 32 {
            return None;
        }
        f.seek(SeekFrom::End(-32)).ok()?;
        let mut lens = [0u8; 24];
        f.read_exact(&mut lens).ok()?;
        let source_len = u64::from_le_bytes(lens[0..8].try_into().ok()?);
        let ast_len = u64::from_le_bytes(lens[8..16].try_into().ok()?);
        let meta_len = u64::from_le_bytes(lens[16..24].try_into().ok()?);
        // Checked arithmetic: the lengths are attacker-controlled on a
        // hostile file, and an overflowing sum could pass the bounds check
        // and then drive a multi-exabyte allocation below.
        let payload = source_len
            .checked_add(ast_len)
            .and_then(|s| s.checked_add(meta_len))?;
        if source_len == 0 || ast_len == 0 || meta_len == 0 || payload.checked_add(32)? > total {
            return None;
        }
        f.seek(SeekFrom::End(-(32 + payload as i64))).ok()?;
        let mut source_buf = vec![0u8; source_len as usize];
        f.read_exact(&mut source_buf).ok()?;
        let mut ast_buf = vec![0u8; ast_len as usize];
        f.read_exact(&mut ast_buf).ok()?;
        let mut meta_buf = vec![0u8; meta_len as usize];
        f.read_exact(&mut meta_buf).ok()?;
        let source = String::from_utf8(source_buf).ok()?;
        let program: crate::ast::Program = serde_json::from_slice(&ast_buf).ok()?;
        let meta: BundleMeta = serde_json::from_slice(&meta_buf).ok()?;
        // Validate the record before anything trusts a field of it. The
        // bytes came off disk and nothing has authenticated them yet:
        // the digest is checked *using* these fields, so a malformed
        // record must be refused here rather than steering the check.
        validate_meta(&meta)?;
        // An application's section sits just before the source; a
        // section whose checksum fails is no application.
        let app = match &meta.app {
            Some(a) => {
                let start = payload.checked_add(32)?.checked_add(a.len)?;
                if start > total {
                    return None;
                }
                f.seek(SeekFrom::End(-(start as i64))).ok()?;
                let mut buf = vec![0u8; a.len as usize];
                f.read_exact(&mut buf).ok()?;
                if (whole || !crate::vfs::per_file_sums(&buf)) && sha256_hex(&buf) != a.sha256 {
                    return None;
                }
                Some(buf)
            }
            None => None,
        };
        return Some(Bundle::Ast {
            meta: Some(Box::new(meta)),
            program: Box::new(program),
            source,
            ast_bytes: ast_buf,
            app,
        });
    }

    // Rung B: [source][ast_json][source_len u64][ast_len u64][AST_MAGIC].
    if &magic == OLANG_AST_MAGIC {
        if total < 24 {
            return None;
        }
        f.seek(SeekFrom::End(-24)).ok()?;
        let mut lens = [0u8; 16];
        f.read_exact(&mut lens).ok()?;
        let source_len = u64::from_le_bytes(lens[0..8].try_into().ok()?);
        let ast_len = u64::from_le_bytes(lens[8..16].try_into().ok()?);
        let footer_end = source_len
            .checked_add(ast_len)
            .and_then(|s| s.checked_add(24))?;
        if source_len == 0 || ast_len == 0 || footer_end > total {
            return None;
        }
        f.seek(SeekFrom::End(-(24 + ast_len as i64 + source_len as i64)))
            .ok()?;
        let mut source_buf = vec![0u8; source_len as usize];
        f.read_exact(&mut source_buf).ok()?;
        let mut ast_buf = vec![0u8; ast_len as usize];
        f.read_exact(&mut ast_buf).ok()?;
        let source = String::from_utf8(source_buf).ok()?;
        let program: crate::ast::Program = serde_json::from_slice(&ast_buf).ok()?;
        return Some(Bundle::Ast {
            meta: None,
            program: Box::new(program),
            source,
            ast_bytes: ast_buf,
            app: None,
        });
    }

    // Rung A: [source][source_len u64][BUNDLE_MAGIC].
    if &magic == OLANG_BUNDLE_MAGIC {
        f.seek(SeekFrom::End(-16)).ok()?;
        let mut footer = [0u8; 16];
        f.read_exact(&mut footer).ok()?;
        let src_len = u64::from_le_bytes(footer[0..8].try_into().ok()?);
        if src_len == 0 || src_len.checked_add(16)? > total {
            return None;
        }
        f.seek(SeekFrom::End(-(16 + src_len as i64))).ok()?;
        let mut buf = vec![0u8; src_len as usize];
        f.read_exact(&mut buf).ok()?;
        return Some(Bundle::Source(String::from_utf8(buf).ok()?));
    }

    None
}

/// Run a bundled program. Its argv is the whole process argv, so the
/// tool's own flags reach `os.args()` / `cli.args()` exactly as they
/// would for a normal script. A rung-B bundle runs its pre-parsed AST
/// directly; a rung-A bundle parses its source first.
fn run_embedded(bundle: Bundle, logger: &Logger) -> i32 {
    crate::stdlib::os::set_script_args(std::env::args().collect());
    let path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("program"));
    // A built binary honors the capabilities its embedded manifest
    // declares (base grant; per-dependency attenuation is a project-run
    // concern — a bundle is a single source). OLANG_DENY restricts
    // further from the outside; a bundle's own argv belongs to the tool.
    let deny = std::env::var("OLANG_DENY")
        .ok()
        .and_then(|list| crate::caps::parse_deny(&list).ok());
    let result = match bundle {
        Bundle::Ast {
            meta,
            program,
            source,
            app,
            ..
        } => {
            // An application: its modules and assets, from the binary,
            // and its entry run as the file it was built from.
            let mut path = path.clone();
            if let (Some(bytes), Some(m)) =
                (app.as_ref(), meta.as_ref().and_then(|m| m.app.as_ref()))
            {
                match crate::vfs::decode(bytes) {
                    Some((files, deps)) => {
                        crate::vfs::install_checked(
                            files,
                            crate::vfs::sums_of(bytes).unwrap_or_default(),
                            deps,
                        );
                        crate::boot_trace::mark("the application's files installed");
                        path = PathBuf::from(&m.entry);
                    }
                    None => {
                        eprintln!("olang: this application's files do not read back");
                        return 1;
                    }
                }
            }
            // Install the build-time tier profile before execution; a
            // sidecar left by a previous run here still wins inside
            // warm::load.
            if let Some(text) = meta.as_ref().and_then(|m| m.warm.as_deref())
                && let Ok(profile) = toml::from_str::<crate::ovm::warm::WarmProfile>(text)
            {
                crate::ovm::warm::set_embedded(profile);
            }
            // A carried manifest that declares capabilities and cannot be
            // read, or resolved, refuses to run rather than run wide open.
            let manifest_text = meta.as_ref().and_then(|m| m.manifest.as_deref());
            let manifest_caps = match manifest_text {
                None => None,
                Some(text) => match crate::pkg::manifest::Manifest::from_toml(text) {
                    Ok(m) => match m.capabilities.map(|c| c.base.resolve()) {
                        None => None,
                        Some(Ok(caps)) => Some(caps),
                        Some(Err(e)) => {
                            eprintln!(
                                "Error: {}; refusing to run without the capabilities it declares",
                                e
                            );
                            return 1;
                        }
                    },
                    Err(e) if crate::pkg::manifest::Manifest::declares_capabilities(text) => {
                        eprintln!(
                            "Error: {}; refusing to run without the capabilities it declares",
                            e
                        );
                        return 1;
                    }
                    Err(_) => None,
                },
            };
            let effective = match (manifest_caps, deny) {
                (Some(a), Some(b)) => Some(a.intersect(b)),
                (Some(a), None) => Some(a),
                (None, d) => d,
            };
            execute_program(
                *program, &source, &path, false, false, false, None, None, effective, None, None,
                logger, None, None,
            )
        }
        Bundle::Source(source) => execute_source(
            &source, &path, false, false, false, None, None, deny, None, None, logger, None,
        ),
    };
    match result {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

/// `olang inspect <binary>` — read the transparency record out of a built
/// executable. An olang binary is open by construction: it carries its
/// exact source, its manifest and lockfile, and a checksum — this command
/// is the reader. Flags:
///   --source            print the embedded source
///   --manifest          print the embedded olang.toml
///   --lockfile          print the embedded olang.lock
///   --caps              print the resolved capability grant
///   --verify            recompute the payload digest; nonzero on mismatch
///   --against DIR       prove the binary was built from the source in DIR
///   -o DIR              extract source/manifest/lockfile into DIR
/// Typed arguments for `olang inspect` (mirrors `Commands::Inspect`).
struct InspectArgs {
    binary: PathBuf,
    source: bool,
    manifest: bool,
    lockfile: bool,
    caps: bool,
    verify: bool,
    against: Option<PathBuf>,
    output: Option<PathBuf>,
    /// `--format json`: the summary (or `--caps`) as one document.
    json: bool,
}

fn inspect_binary(args: &InspectArgs) -> i32 {
    let show_source = args.source;
    let show_manifest = args.manifest;
    let show_lockfile = args.lockfile;
    let show_caps = args.caps;
    let verify = args.verify;
    let out_dir = args.output.as_deref();
    let against = args.against.as_deref();
    let target = args.binary.to_string_lossy().to_string();
    let path = args.binary.as_path();
    let Some(bundle) = read_bundle(path) else {
        eprintln!(
            "olang inspect: {} carries no olang bundle (not built with `olang build`?)",
            target
        );
        return 1;
    };
    let (source, meta) = match &bundle {
        Bundle::Ast { meta, source, .. } => (source.clone(), meta.clone()),
        Bundle::Source(source) => (source.clone(), None),
    };
    // The executed program and its raw on-disk AST bytes, for the integrity
    // checks. A rung-A source bundle has neither (its source IS what runs).
    let (program, ast_bytes): (Option<&crate::ast::Program>, &[u8]) = match &bundle {
        Bundle::Ast {
            program, ast_bytes, ..
        } => (Some(program.as_ref()), ast_bytes.as_slice()),
        Bundle::Source(_) => (None, &[]),
    };

    // Focused outputs print raw and exit, so they compose with pipes.
    if show_source {
        print!("{}", source);
        return 0;
    }
    if show_manifest {
        match meta.as_ref().and_then(|m| m.manifest.as_ref()) {
            Some(text) => {
                print!("{}", text);
                return 0;
            }
            None => {
                eprintln!("olang inspect: no manifest embedded");
                return 1;
            }
        }
    }
    if show_lockfile {
        match meta.as_ref().and_then(|m| m.lockfile.as_ref()) {
            Some(text) => {
                print!("{}", text);
                return 0;
            }
            None => {
                eprintln!("olang inspect: no lockfile embedded");
                return 1;
            }
        }
    }

    let caps_config = meta
        .as_ref()
        .and_then(|m| m.manifest.as_deref())
        .and_then(|text| crate::pkg::manifest::Manifest::from_toml(text).ok())
        .and_then(|m| m.capabilities);
    let abs_binary = std::path::absolute(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string();
    if show_caps && args.json {
        let mut doc = match &caps_config {
            Some(config) => match crate::caps::Caps::config_json(config) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("olang inspect: {}", e);
                    return 1;
                }
            },
            None => serde_json::json!({
                "grant": crate::caps::Caps::default().to_json(),
                "declared": false,
                "dependencies": {},
            }),
        };
        doc["format"] = 1.into();
        doc["kind"] = "caps".into();
        doc["path"] = abs_binary.clone().into();
        doc["manifest"] = serde_json::Value::Null;
        doc["package"] = meta
            .as_ref()
            .and_then(|m| m.manifest.as_deref())
            .and_then(|t| crate::pkg::manifest::Manifest::from_toml(t).ok())
            .map(|m| serde_json::Value::from(m.package.name))
            .unwrap_or(serde_json::Value::Null);
        println!("{}", doc);
        return 0;
    }
    if show_caps {
        match &caps_config {
            Some(config) => match config.base.resolve() {
                Ok(caps) => {
                    println!("{}", caps.summary());
                    for (name, spec) in &config.dependencies {
                        match spec.resolve() {
                            Ok(dep_caps) => println!(
                                "dependency {}: {}",
                                name,
                                dep_caps.intersect(caps).summary()
                            ),
                            Err(e) => println!("dependency {}: invalid ({})", name, e),
                        }
                    }
                    return 0;
                }
                Err(e) => {
                    eprintln!("olang inspect: {}", e);
                    return 1;
                }
            },
            None => {
                println!(
                    "{} (no manifest: full capability)",
                    crate::caps::Caps::default().summary()
                );
                return 0;
            }
        }
    }

    // `--against DIR`: does this binary come from *that* source tree?
    // `--verify` proves a binary is internally consistent; this proves it
    // is the binary a given checkout builds — the provenance question.
    // (For a git ref, check it out first, then point --against at it.)
    if let Some(dir) = against {
        return inspect_against(dir, &source, meta.as_deref(), program);
    }

    if let Some(dir) = out_dir {
        if let Err(e) = std::fs::create_dir_all(dir) {
            eprintln!("olang inspect: {}: {}", dir.display(), e);
            return 1;
        }
        let source_name = meta
            .as_ref()
            .map(|m| {
                std::path::Path::new(&m.source_path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "program.ol".to_string())
            })
            .unwrap_or_else(|| "program.ol".to_string());
        let mut wrote = vec![source_name.clone()];
        if let Err(e) = std::fs::write(dir.join(&source_name), &source) {
            eprintln!(
                "olang inspect: cannot write {}: {}",
                dir.join(&source_name).display(),
                e
            );
            return 2;
        }
        if let Some(m) = &meta {
            if let Some(text) = &m.manifest {
                let _ = std::fs::write(dir.join("olang.toml"), text);
                wrote.push("olang.toml".into());
            }
            if let Some(text) = &m.lockfile {
                let _ = std::fs::write(dir.join("olang.lock"), text);
                wrote.push("olang.lock".into());
            }
        }
        println!("extracted {} into {}", wrote.join(", "), dir.display());
        return 0;
    }

    if args.json {
        return inspect_json(
            &abs_binary,
            &source,
            meta.as_deref(),
            ast_bytes,
            program,
            caps_config.as_ref(),
            verify,
        );
    }

    // The default: a human summary. --verify folds in as the verdict.
    println!("olang bundle: {}", target);
    match &meta {
        Some(m) => {
            println!("  built with:   olang {}", m.olang_version);
            if m.format >= 4 {
                println!(
                    "  runtime:      AST format {}, commit {}",
                    m.ast_format,
                    if m.build_commit.is_empty() {
                        "(unknown)"
                    } else {
                        short_commit(&m.build_commit)
                    }
                );
            }
            match runtime_mismatch(Some(m)) {
                None => println!("  runs here:    yes, this olang is its runtime"),
                Some(why) => println!("  runs here:    no: {why}"),
            }
            println!("  built from:   {}", m.source_path);
            // Build host platform: a native binary only runs on a matching
            // OS/arch, so this flags a binary that turned up off-platform.
            // Empty on binaries built before the field existed.
            if !m.built_os.is_empty() || !m.built_arch.is_empty() {
                let os = if m.built_os.is_empty() {
                    "unknown"
                } else {
                    &m.built_os
                };
                let arch = if m.built_arch.is_empty() {
                    "unknown"
                } else {
                    &m.built_arch
                };
                let here = os == std::env::consts::OS && arch == std::env::consts::ARCH;
                println!(
                    "  built on:     {}/{}{}",
                    os,
                    arch,
                    if here {
                        "  [this platform]"
                    } else {
                        "  [foreign — native binaries are platform-specific]"
                    }
                );
            }
            println!(
                "  source:       {} bytes  (--source to print)",
                source.len()
            );
            let actual_src = sha256_hex(source.as_bytes());
            let src_ok = actual_src == m.sha256;
            println!(
                "  sha256:       {}  [{}]",
                m.sha256,
                if src_ok { "verified" } else { "MISMATCH" }
            );
            if !src_ok {
                println!("  actual:       {}", actual_src);
            }
            // The payload digest is the authoritative integrity check.
            // Format 3 binds the AST (what runs); format 2 covers only
            // source+manifest+lockfile. Pre-digest bundles carry none — the
            // source sha is the only verdict there.
            let digest_ok = if m.digest.is_empty() {
                true
            } else {
                let (actual, covers) = digest_for(m, source.as_bytes(), ast_bytes);
                let ok = actual == m.digest;
                println!(
                    "  digest:       {}  [{}]",
                    m.digest,
                    if ok { "verified" } else { "MISMATCH" }
                );
                if !ok {
                    println!("  actual:       {}", actual);
                    println!("  digest covers {}", covers);
                }
                ok
            };
            // Source faithfulness: the embedded source must parse to the AST
            // that runs. This is what makes `--source` honest — a binary
            // whose AST was swapped while the source was kept clean fails
            // here, even if the attacker recomputed the digest.
            let faithful = match program {
                Some(p) => {
                    let ok = source_matches_ast(&source, p);
                    println!(
                        "  program:      {}",
                        if ok {
                            "source parses to the embedded AST  [faithful]"
                        } else {
                            "source does NOT match the executed AST  [DIVERGES]"
                        }
                    );
                    ok
                }
                None => true,
            };
            let ok = src_ok && digest_ok && faithful;
            println!(
                "  manifest:     {}",
                if m.manifest.is_some() {
                    "embedded (--manifest to print)"
                } else {
                    "none"
                }
            );
            println!(
                "  lockfile:     {}",
                if m.lockfile.is_some() {
                    "embedded (--lockfile to print)"
                } else {
                    "none"
                }
            );
            match &caps_config {
                Some(config) => match config.base.resolve() {
                    Ok(caps) => println!("  capabilities: {}", caps.summary()),
                    Err(e) => println!("  capabilities: invalid ({})", e),
                },
                None => println!("  capabilities: full (no [capabilities] manifest)"),
            }
            if verify && !ok {
                return 1;
            }
        }
        None => {
            println!("  format:       pre-transparency bundle (rung A/B)");
            println!("  source:       {} bytes (--source to print)", source.len());
            println!("  sha256:       none recorded — rebuild with this olang to add one");
            if verify {
                eprintln!("olang inspect: nothing to verify in a pre-transparency bundle");
                return 1;
            }
        }
    }
    0
}

/// `olang inspect --format json`: the summary as one document — `#{
/// format: 1, kind: "inspect", binary, bundle, olang, source_path,
/// built_os, built_arch, source_bytes, sha256, digest, checks, manifest,
/// lockfile, app, capabilities, verified }`. `bundle` is the bundle's own
/// format number (`()` for a pre-transparency bundle, whose other fields
/// are `()`); `checks` `#{ sha256, digest, program }`, each `true`,
/// `false` or `()` (nothing to check); `capabilities` as `olang caps
/// --format json`'s `grant` (`()` when invalid). With `--verify`, exit 1
/// when `verified` is false.
fn inspect_json(
    binary: &str,
    source: &str,
    meta: Option<&BundleMeta>,
    ast_bytes: &[u8],
    program: Option<&crate::ast::Program>,
    caps_config: Option<&crate::caps::CapsConfig>,
    verify: bool,
) -> i32 {
    use serde_json::{Value, json};
    let Some(m) = meta else {
        println!(
            "{}",
            json!({ "format": 1, "kind": "inspect", "binary": binary, "bundle": Value::Null,
                "source_bytes": source.len(), "verified": false })
        );
        return if verify { 1 } else { 0 };
    };
    let sha_ok = sha256_hex(source.as_bytes()) == m.sha256;
    let digest_ok = if m.digest.is_empty() {
        None
    } else {
        Some(digest_for(m, source.as_bytes(), ast_bytes).0 == m.digest)
    };
    let faithful = program.map(|p| source_matches_ast(source, p));
    let verified = sha_ok && digest_ok != Some(false) && faithful != Some(false);
    let capabilities = match caps_config {
        Some(c) => c.base.resolve().map(|c| c.to_json()).unwrap_or(Value::Null),
        None => crate::caps::Caps::default().to_json(),
    };
    println!(
        "{}",
        json!({
            "format": 1,
            "kind": "inspect",
            "binary": binary,
            "bundle": m.format,
            "olang": m.olang_version,
            "ast_format": m.ast_format,
            "olang_commit": m.build_commit,
            "runs_here": runtime_mismatch(Some(m)).is_none(),
            "source_path": m.source_path,
            "built_os": m.built_os,
            "built_arch": m.built_arch,
            "source_bytes": source.len(),
            "sha256": m.sha256,
            "digest": m.digest,
            "checks": { "sha256": sha_ok, "digest": digest_ok, "program": faithful },
            "manifest": m.manifest.is_some(),
            "lockfile": m.lockfile.is_some(),
            "app": m.app.is_some(),
            "capabilities": capabilities,
            "verified": verified,
        })
    );
    if verify && !verified { 1 } else { 0 }
}

/// `olang inspect <binary> --against <dir>` — prove the binary was built
/// from the source tree in `dir`. Diffs the embedded source, manifest, and
/// lockfile against the files on disk and reports each. Exit 0 iff every
/// embedded artifact byte-matches its on-disk counterpart.
fn inspect_against(
    dir: &std::path::Path,
    source: &str,
    meta: Option<&BundleMeta>,
    program: Option<&crate::ast::Program>,
) -> i32 {
    if !dir.is_dir() {
        eprintln!(
            "olang inspect --against: {} is not a directory",
            dir.display()
        );
        return 2;
    }
    let Some(meta) = meta else {
        eprintln!(
            "olang inspect --against: pre-transparency bundle carries no source path — rebuild with this olang first"
        );
        return 1;
    };
    println!("olang inspect: comparing against {}", dir.display());

    // One artifact's verdict. `matched` is None when there is nothing to
    // compare (not embedded, or absent on both sides); Some(false) is a
    // real mismatch and fails the check.
    let mut all_ok = true;
    let mut any_compared = false;
    let mut compare = |label: &str, embedded: Option<&str>, path: std::path::PathBuf| {
        match embedded {
            None => {} // not carried by this bundle — nothing to assert
            Some(want) => match std::fs::read_to_string(&path) {
                Ok(have) if have == want => {
                    any_compared = true;
                    println!("  {:<12} match   ({})", label, path.display());
                }
                Ok(_) => {
                    any_compared = true;
                    all_ok = false;
                    println!("  {:<12} DIFFERS ({})", label, path.display());
                }
                Err(_) => {
                    any_compared = true;
                    all_ok = false;
                    println!("  {:<12} MISSING ({})", label, path.display());
                }
            },
        }
    };

    // The source lives at its recorded path relative to the checkout, with
    // a basename fallback — for a build invoked with an absolute path (a
    // relative join would ignore `dir` entirely) or from elsewhere in the
    // tree.
    let src_rel = std::path::Path::new(&meta.source_path);
    let basename = src_rel
        .file_name()
        .unwrap_or(std::ffi::OsStr::new("program.ol"));
    let src_path = {
        let at_rel = dir.join(src_rel);
        if !src_rel.is_absolute() && at_rel.is_file() {
            at_rel
        } else {
            dir.join(basename)
        }
    };
    compare("source", Some(source), src_path);
    compare(
        "olang.toml",
        meta.manifest.as_deref(),
        dir.join("olang.toml"),
    );
    compare(
        "olang.lock",
        meta.lockfile.as_deref(),
        dir.join("olang.lock"),
    );

    // Provenance is only meaningful if the binary actually runs the source
    // we just diffed: the embedded AST must be what that source parses to.
    // Without this, a matching source proves nothing — the executed AST
    // could have been swapped.
    if let Some(p) = program {
        any_compared = true;
        if source_matches_ast(source, p) {
            println!(
                "  {:<12} match   (executed AST == parse(source))",
                "program"
            );
        } else {
            all_ok = false;
            println!(
                "  {:<12} DIVERGES (binary runs an AST that is not this source)",
                "program"
            );
        }
    }

    if !any_compared {
        eprintln!(
            "olang inspect --against: nothing to compare — is {} the right source tree?",
            dir.display()
        );
        return 1;
    }
    if all_ok {
        println!("  → this binary matches the source tree");
        0
    } else {
        println!("  → this binary does NOT match the source tree");
        1
    }
}

/// `olang build <program.ol> [-o output]` — copy this runtime and append
/// the program, producing a self-contained executable with no external
/// olang install required. The source is parse-checked first, so a
/// broken program is never shipped. Bundles a single source file: a
/// program that `use`s local files should be a package built with all
/// its sources inlined, or restrict itself to stdlib and the embedded
/// packages (cli, term, ui, viz, dash, …), which travel in the runtime.
fn build_executable(
    source_path: &std::path::Path,
    output_arg: Option<&std::path::Path>,
    app: bool,
    payload_only: bool,
    warm_file: Option<&std::path::Path>,
) -> anyhow::Result<String> {
    // A tier profile to ship (`--warm FILE`): checked as one, then carried
    // verbatim.
    let warm = match warm_file {
        None => None,
        Some(p) => {
            let text = std::fs::read_to_string(p)
                .map_err(|e| anyhow::anyhow!("--warm {}: {}", p.display(), e))?;
            toml::from_str::<crate::ovm::warm::WarmProfile>(&text).map_err(|e| {
                anyhow::anyhow!("--warm {}: not a tier profile: {}", p.display(), e)
            })?;
            Some(text)
        }
    };
    let src = std::fs::read_to_string(source_path)
        .map_err(|e| anyhow::anyhow!("cannot read {}: {}", source_path.display(), e))?;
    // Parse-check up front (a broken program is never shipped) and keep the
    // AST: the built binary embeds it so startup skips the parser (rung B).
    let program = OlangParser::new()
        .parse(&src)
        .map_err(|e| anyhow::anyhow!("{} does not parse:\n{}", source_path.display(), e))?;
    let ast_json =
        serde_json::to_vec(&program).map_err(|e| anyhow::anyhow!("serialize AST: {}", e))?;

    let output = match output_arg {
        Some(p) => p.to_string_lossy().to_string(),
        None => source_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "program".to_string()),
    };
    // An output that cannot be written is a misuse (exit 2), reported
    // before the work is done (OL-346).
    check_output_path(std::path::Path::new(&output))
        .map_err(|e| OutputError(format!("cannot write {}: {}", output, e)))?;

    // The transparency record: checksum, provenance, and — when the
    // source lives in a package — its manifest and lockfile, verbatim.
    // Every built binary carries its own source and its own paper trail;
    // `olang inspect` reads them back out.
    let source_abs =
        std::fs::canonicalize(source_path).unwrap_or_else(|_| source_path.to_path_buf());
    let (manifest_text, lockfile_text) =
        match crate::pkg::manifest::Manifest::find_root(&source_abs) {
            Some(root) => (
                std::fs::read_to_string(root.join("olang.toml")).ok(),
                std::fs::read_to_string(root.join("olang.lock")).ok(),
            ),
            None => (None, None),
        };
    // A manifest with capabilities must parse — a build never ships a
    // grant it cannot enforce.
    if let Some(text) = &manifest_text {
        let parsed: crate::pkg::manifest::Manifest =
            crate::pkg::manifest::Manifest::from_toml(text)
                .map_err(|e| anyhow::anyhow!("olang.toml: {}", e))?;
        if let Some(config) = &parsed.capabilities {
            config
                .base
                .resolve()
                .map_err(|e| anyhow::anyhow!("olang.toml: {}", e))?;
        }
    }
    // An application carries its modules and assets (a section before
    // the source); a plain build, one file.
    // A plain build carries the one file: a program that `use`s its own
    // modules or a dependency would run only beside those sources (from
    // the folder it was built in), so it is refused, not shipped (OL-369).
    if !app {
        let mut interp = crate::Interpreter::new();
        interp.set_current_file(&source_abs);
        let beyond = interp.uses_beyond_runtime(&program);
        if !beyond.is_empty() {
            anyhow::bail!(
                "{} uses {}, which a plain build does not carry: the binary would run only beside these sources. Build it as an application with `olang build --app`",
                source_path.display(),
                beyond
                    .iter()
                    .map(|n| format!("`{n}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    let app_section = if app {
        let (files, deps, entry) = collect_app(&source_abs, &program)?;
        let count = files.len();
        Some((crate::vfs::encode(&files, &deps), count, entry))
    } else {
        None
    };
    let mut meta = BundleMeta {
        app: app_section.as_ref().map(|(bytes, count, entry)| AppMeta {
            len: bytes.len() as u64,
            sha256: sha256_hex(bytes),
            entry: entry.to_string_lossy().to_string(),
            files: *count,
        }),
        format: OLANG_META_FORMAT,
        olang_version: crate::VERSION.to_string(),
        ast_format: crate::version::AST_FORMAT.to_string(),
        build_commit: crate::version::BUILD_COMMIT.to_string(),
        // where the source sits in its package (or its name alone): never
        // the build machine's absolute path
        source_path: crate::pkg::manifest::Manifest::find_root(&source_abs)
            .and_then(|r| source_abs.strip_prefix(&r).ok().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| {
                source_abs
                    .file_name()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| source_path.to_path_buf())
            })
            .to_string_lossy()
            .to_string(),
        sha256: sha256_hex(src.as_bytes()),
        // Filled below, over the finished record: the digest binds the
        // runtime identity and the AST, the bytes that actually execute,
        // so a swapped or relabelled program cannot pass `--verify`.
        digest: String::new(),
        manifest: manifest_text,
        lockfile: lockfile_text,
        // The build host's platform: a native binary only runs on a matching
        // OS/arch, so `olang inspect` can flag one that wandered off-platform.
        built_os: std::env::consts::OS.to_string(),
        built_arch: std::env::consts::ARCH.to_string(),
        // The tier profile named by `--warm FILE`, and nothing else: the
        // profile a run left on this machine would make two builds of the
        // same sources differ.
        warm,
    };
    meta.digest = payload_digest_v4(&meta, src.as_bytes(), &ast_json);
    let meta_json =
        serde_json::to_vec(&meta).map_err(|e| anyhow::anyhow!("serialize meta: {}", e))?;

    let exe = if payload_only {
        None
    } else {
        Some(std::env::current_exe()?)
    };
    let write_out = || -> std::io::Result<()> {
        use std::io::Write;
        match &exe {
            // the program alone: the runtime is shipped beside it
            None => std::fs::write(&output, b"")?,
            Some(exe) => {
                std::fs::copy(exe, &output)?;
            }
        }
        // Transparent-binary footer:
        // [source][ast][meta][src_len][ast_len][meta_len][META_MAGIC].
        // The source travels as a feature, not a debugging convenience:
        // an olang binary is open by construction.
        let mut f = std::fs::OpenOptions::new().append(true).open(&output)?;
        if let Some((bytes, _, _)) = &app_section {
            f.write_all(bytes)?;
        }
        f.write_all(src.as_bytes())?;
        f.write_all(&ast_json)?;
        f.write_all(&meta_json)?;
        f.write_all(&(src.len() as u64).to_le_bytes())?;
        f.write_all(&(ast_json.len() as u64).to_le_bytes())?;
        f.write_all(&(meta_json.len() as u64).to_le_bytes())?;
        f.write_all(OLANG_META_MAGIC)?;
        f.flush()?;
        #[cfg(unix)]
        if !payload_only {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&output)?.permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&output, perms)?;
        }
        Ok(())
    };
    write_out().map_err(|e| OutputError(format!("cannot write {}: {}", output, e)))?;
    Ok(output)
}

/// An output file a command could not write: exit 2 (misuse), as
/// docs/tooling.md "Exit codes" says, rather than 1 (OL-346).
#[derive(Debug)]
struct OutputError(String);

impl std::fmt::Display for OutputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OutputError {}

/// `olang caps [path]` — show the capability grant a program is *declared*
/// to have, read from its `olang.toml` (base grant plus each dependency's
/// attenuation). This is the static counterpart to the dynamic
/// `--trace-caps` profiler: "what is this allowed to do" versus "what does
/// it actually use". `path` is a package directory or a file inside one
/// (default: the current directory); for a built binary it defers to
/// `inspect --caps`.
fn show_caps(path: &std::path::Path, json: bool) -> i32 {
    // A built binary carries its own manifest — reuse the inspect reader.
    if path.is_file() && read_bundle(path).is_some() {
        return inspect_binary(&InspectArgs {
            binary: path.to_path_buf(),
            source: false,
            manifest: false,
            lockfile: false,
            caps: true,
            verify: false,
            against: None,
            output: None,
            json,
        });
    }

    let abs = std::fs::canonicalize(path)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_default().join(path));
    if json {
        // `#{ format: 1, kind: "caps", path, manifest, package, grant,
        // declared, dependencies }`
        let root = crate::pkg::manifest::Manifest::find_root(&abs);
        let manifest = match root
            .as_ref()
            .map(|r| crate::pkg::manifest::Manifest::load(r))
        {
            Some(Err(e)) => {
                eprintln!("olang caps: {}", e);
                return 1;
            }
            Some(Ok(m)) => Some(m),
            None => None,
        };
        let mut doc = match manifest.as_ref().and_then(|m| m.capabilities.as_ref()) {
            Some(config) => match crate::caps::Caps::config_json(config) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("olang caps: {}", e);
                    return 1;
                }
            },
            None => serde_json::json!({
                "grant": crate::caps::Caps::default().to_json(),
                "declared": false,
                "dependencies": {},
            }),
        };
        doc["format"] = 1.into();
        doc["kind"] = "caps".into();
        doc["path"] = abs.display().to_string().into();
        doc["manifest"] = root
            .map(|r| serde_json::Value::from(r.join("olang.toml").display().to_string()))
            .unwrap_or(serde_json::Value::Null);
        doc["package"] = manifest
            .map(|m| serde_json::Value::from(m.package.name))
            .unwrap_or(serde_json::Value::Null);
        println!("{}", doc);
        return 0;
    }
    let full = crate::caps::Caps::default().summary();
    let Some(root) = crate::pkg::manifest::Manifest::find_root(&abs) else {
        println!("{}  (no olang.toml — full capability)", full);
        return 0;
    };
    let manifest = match crate::pkg::manifest::Manifest::load(&root) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("olang caps: {}", e);
            return 1;
        }
    };
    let Some(config) = manifest.capabilities else {
        println!(
            "{}  (no [capabilities] in {} — full capability)",
            full,
            root.join("olang.toml").display()
        );
        return 0;
    };
    match config.base.resolve() {
        Ok(caps) => {
            println!("package {}: {}", manifest.package.name, caps.summary());
            for (name, spec) in &config.dependencies {
                match spec.resolve() {
                    Ok(dep) => {
                        println!("  dependency {}: {}", name, dep.intersect(caps).summary())
                    }
                    Err(e) => println!("  dependency {}: invalid ({})", name, e),
                }
            }
            0
        }
        Err(e) => {
            eprintln!("olang caps: {}", e);
            1
        }
    }
}

/// `--trace-caps --write`: fold the suggested least-privilege
/// `[capabilities]` block into the package's olang.toml. Safe by
/// construction: it never overwrites an existing `[capabilities]` block
/// (a hand-tuned grant is left alone), and it prints the block instead of
/// writing when the program is not in a package.
fn write_caps_manifest(
    script_path: &std::path::Path,
    used: &std::collections::BTreeSet<crate::caps::CapUse>,
) {
    let block = crate::caps::suggested_block(used);
    let Some(root) = crate::pkg::manifest::Manifest::find_root(script_path) else {
        eprintln!("olang --write: not in a package (no olang.toml found); block not written");
        return;
    };
    let toml_path = root.join("olang.toml");
    let existing = std::fs::read_to_string(&toml_path).unwrap_or_default();
    if existing
        .lines()
        .any(|l| l.trim_start().starts_with("[capabilities"))
    {
        eprintln!(
            "olang --write: {} already has a [capabilities] block; left unchanged",
            toml_path.display()
        );
        return;
    }
    // Append as a new top-level table — valid regardless of what precedes.
    let sep = if existing.is_empty() || existing.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let updated = format!("{}{}\n{}", existing, sep, block);
    match std::fs::write(&toml_path, updated) {
        Ok(()) => eprintln!("olang: wrote [capabilities] to {}", toml_path.display()),
        Err(e) => eprintln!(
            "olang --write: could not write {}: {}",
            toml_path.display(),
            e
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn execute_file(
    file_path: &PathBuf,
    verbose: bool,
    no_ovm: bool,
    ovm_stats: bool,
    ovm_tier: Option<u32>,
    max_depth: Option<usize>,
    deny: Option<crate::caps::Caps>,
    timeline: Option<crate::timeline::Timeline>,
    trace_caps: Option<bool>,
    logger: &Logger,
) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(file_path)
        .map_err(|e| anyhow::anyhow!("cannot read '{}': {}", file_path.display(), e))?;
    if !crate::notebook::is_notebook(file_path) {
        return execute_source(
            &text, file_path, verbose, no_ovm, ovm_stats, ovm_tier, max_depth, deny, timeline,
            trace_caps, logger, None,
        );
    }
    // A notebook runs as its program: the cells' code on the file's own
    // lines, the params bound, under its front matter's grant (taken
    // with --deny's: both only remove, and the manifest's applies below).
    let program = crate::notebook::program(&text, crate::notebook::Mode::Run);
    if !program.diagnostics.is_empty() {
        eprintln!(
            "{}",
            crate::notebook::report(file_path, &program.diagnostics)
        );
        return Err(anyhow::anyhow!(
            "the notebook has problems; refusing to run it"
        ));
    }
    let deny = match (deny, program.capabilities) {
        (Some(d), Some(c)) => Some(d.intersect(c)),
        (d, c) => d.or(c),
    };
    execute_source(
        &program.source,
        file_path,
        verbose,
        no_ovm,
        ovm_stats,
        ovm_tier,
        max_depth,
        deny,
        timeline,
        trace_caps,
        logger,
        Some(&text),
    )
}

/// Print only what expansion changed: consecutive differing lines as one
/// hunk, original lines prefixed `-`, expanded lines `+`. Line-based and
/// deliberately simple — expansion preserves line count everywhere except
/// decorator splices and multi-line expression output, so hunks stay
/// small and aligned in practice.
fn print_expansion_diff(original: &str, expanded: &str) {
    let a: Vec<&str> = original.lines().collect();
    let b: Vec<&str> = expanded.lines().collect();
    let n = a.len().max(b.len());
    let mut i = 0;
    while i < n {
        if a.get(i) == b.get(i) {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && a.get(i) != b.get(i) {
            i += 1;
        }
        println!("@@ line {} @@", start + 1);
        for line in a.iter().take(i.min(a.len())).skip(start) {
            println!("- {}", line);
        }
        for line in b.iter().take(i.min(b.len())).skip(start) {
            println!("+ {}", line);
        }
    }
}

/// Run a program from source already in hand (a file's contents, or the
/// program bundled into an `olang build` executable). `file_path` names
/// it for error messages and cwd-relative module resolution.
#[allow(clippy::too_many_arguments)]
fn execute_source(
    source: &str,
    file_path: &PathBuf,
    verbose: bool,
    no_ovm: bool,
    ovm_stats: bool,
    ovm_tier: Option<u32>,
    max_depth: Option<usize>,
    deny: Option<crate::caps::Caps>,
    timeline: Option<crate::timeline::Timeline>,
    trace_caps: Option<bool>,
    logger: &Logger,
    // A notebook's text: shown around an error in place of the program,
    // whose lines are the file's but with the prose made empty.
    shown: Option<&str>,
) -> anyhow::Result<()> {
    // Macro-bearing programs run as their *expanded* text, so every span
    // a runtime error carries points into text we can actually show.
    // Expand here, hand the expanded source to both the parser and the
    // error display, and say so once — otherwise an error inside
    // generated code would print context from the file on disk with the
    // wrong lines under it.
    let original_source = source;
    let expanded_holder;
    let mut line_map: Option<Vec<crate::expand::LineOrigin>> = None;
    let mut did_expand = false;
    let source = if source.contains('@') || crate::expand::has_meta_fn_token(source) {
        match crate::expand::expand_source_mapped_with_dir(source, file_path.parent()) {
            Ok(expansion) if expansion.text != source => {
                did_expand = true;
                line_map = Some(expansion.line_origins);
                expanded_holder = expansion.text;
                expanded_holder.as_str()
            }
            Ok(same) => {
                expanded_holder = same.text;
                expanded_holder.as_str()
            }
            // the file itself does not parse: the parser below says
            // where, as for any file
            Err(message) if crate::expand::is_source_parse_error(&message) => source,
            Err(message) => {
                eprintln!("olang: {}", message);
                return Err(anyhow::anyhow!("Macro expansion failed"));
            }
        }
    } else {
        source
    };
    // The parsed entry file is the program's share of the heap
    // (`runtime.memory()`).
    let load = crate::memory::load_scope();
    let frame = crate::profile::frame_guard(
        || format!("load {}", file_path.display()),
        file_path.to_str(),
    );
    let parsed = OlangParser::new().parse(source);
    drop(frame);
    drop(load);
    crate::boot_trace::mark("the entry file parsed");
    let program = match parsed {
        Ok(program) => program,
        Err(e) => {
            show_file_parse_error(&e, file_path, shown.unwrap_or(source));
            if did_expand {
                eprintln!(
                    "note: this program contains macros — line numbers and code context \
                     refer to the expanded program (`olang expand {}`)",
                    file_path.display()
                );
            }
            return Err(anyhow::anyhow!("Parse failed"));
        }
    };
    // Runtime errors translate through the line map back into the file
    // the author is looking at, so the note is only needed on the parse
    // path above, where no map exists yet.
    let _ = did_expand;
    execute_program(
        program,
        source,
        file_path,
        verbose,
        no_ovm,
        ovm_stats,
        ovm_tier,
        max_depth,
        deny,
        timeline,
        trace_caps,
        logger,
        line_map.as_deref().map(|m| (original_source, m)),
        shown,
    )
}

/// `--in-task`: the program body runs on a worker thread against a
/// thread-safe clone of the interpreter, exactly as a `spawn` body does.
static IN_TASK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Run an already-parsed program. `source` is retained only for error
/// snippets (parse is already done). This is the shared tail of running a
/// file and running a bundle whose AST was embedded by `olang build`, so a
/// built tool never re-parses at startup.
#[allow(clippy::too_many_arguments)]
fn execute_program(
    program: crate::ast::Program,
    source: &str,
    file_path: &PathBuf,
    verbose: bool,
    no_ovm: bool,
    ovm_stats: bool,
    ovm_tier: Option<u32>,
    max_depth: Option<usize>,
    deny: Option<crate::caps::Caps>,
    timeline: Option<crate::timeline::Timeline>,
    trace_caps: Option<bool>,
    logger: &Logger,
    // When the program ran as expanded macro output: the ORIGINAL source
    // and the expansion's line map, so a runtime error can point into
    // the file the author wrote instead of the text the runtime ran.
    expansion: Option<(&str, &[crate::expand::LineOrigin])>,
    // A notebook's text, shown around an error (`execute_source`).
    shown: Option<&str>,
) -> anyhow::Result<()> {
    // Get absolute path for module resolution
    let absolute_path = if file_path.is_absolute() {
        file_path.clone()
    } else {
        std::env::current_dir().unwrap_or_default().join(file_path)
    };
    // A notebook (`shown` is its text) runs in its own folder, as `olang
    // test` runs every file: `data/sales.csv` in a cell is the notebook's,
    // wherever it is run from.
    if shown.is_some()
        && let Some(dir) = absolute_path.parent()
        && let Err(e) = std::env::set_current_dir(dir)
    {
        return Err(anyhow::anyhow!("cannot enter {}: {}", dir.display(), e));
    }

    // One execution model: the interpreter with the bytecode tier enabled,
    // promoting eligible functions on their first call. --no-ovm disables
    // the tier for a pure tree-walk (debugging / semantics reference);
    // --ovm-tier=N raises the promotion threshold.
    let mut interpreter = crate::interpreter::Interpreter::new();

    if !no_ovm {
        let threshold = ovm_tier.unwrap_or(1);
        interpreter.enable_bytecode_tier(threshold, verbose);
        // Warm start: replay what a previous run of this exact source
        // learned — proven-hot functions compile and specialize at
        // declaration instead of at first call. Hints only; the tier's
        // own qualification runs unchanged.
        if let Some(profile) = crate::ovm::warm::load(source) {
            interpreter.set_warm_profile(profile);
        }
    }

    if let Some(depth) = max_depth {
        interpreter.set_max_call_depth(depth);
    }

    // Set file context for proper module resolution
    interpreter.set_current_file(&absolute_path);

    let mut caps_installed = false;
    // If the file lives in a package (an olang.toml is found by walking up),
    // resolve its dependencies and hand the interpreter the dependency map so
    // `use <dep>` paths resolve. Path and cached-git deps are cheap; a missing
    // dependency surfaces when the `use` is evaluated, not here.
    // The file's own project first; failing that, the working directory's
    // — so a scratch script outside any project still reaches the shelf
    // libraries the project it is run from depends on.
    let project_root = crate::pkg::manifest::Manifest::find_root(&absolute_path).or_else(|| {
        std::env::current_dir()
            .ok()
            .and_then(|cwd| crate::pkg::manifest::Manifest::find_root(&cwd))
    });
    if let Some(root) = project_root {
        let opts = crate::pkg::InstallOptions {
            registry: std::env::var("OLANG_REGISTRY")
                .ok()
                .map(std::path::PathBuf::from),
            ..Default::default()
        };
        // One dependency that cannot be resolved must not fail every
        // module: the resolvable ones are handed over, and the missing
        // ones are named — by package and reason — at the `use` that
        // needs them.
        // A built application knows its dependencies already: their
        // directories are in the binary, not on this machine.
        let (map, missing) = match crate::vfs::dependencies() {
            Some(deps) => (deps.into_iter().collect(), Vec::new()),
            None => crate::pkg::install_lenient(&root, &opts),
        };
        if verbose {
            for (name, reason) in &missing {
                logger.warn("main", &format!("dependency '{}': {}", name, reason));
            }
        }
        interpreter.set_missing_dependencies(missing.into_iter().collect());
        {
            {
                let mut map: std::collections::HashMap<_, _> = map.into_iter().collect();
                // A package is referable by its own name from within itself,
                // so a single-file package can `use <own_name> { ... }`.
                // A manifest that declares capabilities but cannot be read
                // refuses to run: its restriction cannot be honoured.
                let manifest = crate::pkg::manifest::Manifest::load_for_capabilities(&root)
                    .map_err(|e| {
                        anyhow::anyhow!(
                            "{}; refusing to run without the capabilities it declares",
                            e
                        )
                    })?;
                if let Some(m) = &manifest {
                    map.entry(m.package.name.clone())
                        .or_insert_with(|| root.clone());
                    // an olang older than the project's pin runs it, and says so
                    if let Some(warning) = m
                        .package
                        .olang
                        .as_deref()
                        .and_then(crate::pkg::toolchain::too_old_warning)
                    {
                        eprintln!("{}", warning);
                    }
                }
                // Capabilities: the manifest's grant, attenuated per
                // dependency, intersected with any --deny/OLANG_DENY.
                // A bad capabilities block refuses to run — an
                // unenforceable grant must never silently run wide open.
                let config = manifest.as_ref().and_then(|m| m.capabilities.clone());
                if let Some(config) = config {
                    match crate::caps::CapTable::build(&config, &map) {
                        Ok(mut table) => {
                            if let Some(d) = deny {
                                table.app = table.app.intersect(d);
                                for entry in &mut table.deps {
                                    entry.2 = entry.2.intersect(d);
                                }
                            }
                            interpreter.set_capabilities_for_run(table);
                            caps_installed = true;
                        }
                        Err(e) => return Err(anyhow::anyhow!("{}", e)),
                    }
                }
                interpreter.set_dependency_map(map);
            }
        }
    }

    // A --deny/OLANG_DENY restriction applies to every run, package or
    // not — a bare script gets a deny-only table.
    if !caps_installed && let Some(d) = deny {
        interpreter.set_capabilities_for_run(crate::caps::CapTable {
            extensions: Vec::new(),
            app: d,
            deps: Vec::new(),
            fixed: false,
        });
    }

    // The Open Timeline: record or replay this run's nondeterministic
    // inputs. Attaching a timeline forces the interpreter tier.
    let recording = timeline
        .as_ref()
        .map(|t| t.mode() == crate::timeline::Mode::Record)
        .unwrap_or(false);
    if let Some(t) = timeline {
        interpreter.set_timeline(t);
    }

    // --trace-caps: record which capabilities the program exercises, so the
    // author can write a least-privilege manifest instead of guessing. Like
    // the gate, it observes at the dispatch choke point (interpreter tier).
    if trace_caps.is_some() {
        interpreter.enable_caps_trace();
    }

    // Whatever happens, a recorded trace is written — a crashed run is
    // exactly the run you want to replay.
    let write_trace = |interp: &mut crate::interpreter::Interpreter, _logger: &Logger| {
        if let Some(t) = interp.take_timeline() {
            match t.finish() {
                Ok(Some(path)) => eprintln!(
                    "olang: recorded {} event(s) to {}",
                    t.total_events(),
                    path.display()
                ),
                Ok(None) => {}
                Err(e) => {
                    let shown = t
                        .out_path()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    eprintln!("olang record: cannot write {}: {}", shown, e);
                    TRACE_WRITE_FAILED.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
        }
    };

    // Print the capability profile after the run — a crashed run still
    // reports what it touched before it died. With --write, also fold the
    // suggested block into the package's olang.toml.
    let write_manifest = trace_caps == Some(true);
    let report_caps = |interp: &mut crate::interpreter::Interpreter| {
        if let Some(used) = interp.take_caps_trace() {
            print!("{}", crate::caps::trace_report(&used));
            if write_manifest {
                write_caps_manifest(&absolute_path, &used);
            }
        }
    };

    let outcome = if IN_TASK.load(std::sync::atomic::Ordering::Relaxed) {
        // The same worker a `spawn` body gets: a thread-safe clone with
        // its own tier, replayed from the parent's knowledge. The clone
        // comes back so the reports below read the run that happened.
        let mut worker = interpreter.thread_safe_clone();
        let joined = std::thread::Builder::new()
            .name("olang-main-task".to_string())
            .stack_size(64 * 1024 * 1024)
            .spawn(move || {
                let result = worker.eval_program(program);
                (result, worker)
            })
            .map_err(|e| anyhow::anyhow!("--in-task: could not start the worker: {}", e))?
            .join();
        match joined {
            Ok((result, worker)) => {
                interpreter = worker;
                result
            }
            Err(_) => {
                return Err(anyhow::anyhow!("--in-task: the worker thread panicked"));
            }
        }
    } else {
        crate::boot_trace::mark("the program starts (its packages resolved)");
        interpreter.eval_program(program)
    };
    // The program is over: a terminal it entered with `tty` is restored
    // now, before anything below prints — an uncaught error must land on
    // the main screen in cooked mode, not in a vanished alternate screen.
    crate::stdlib::tty::restore_terminal();
    // `olang memory run`: what the program holds, while it still holds it
    crate::heap_profile::program_ended();
    match outcome {
        Ok(result) => {
            if verbose {
                logger.info("main", &format!("Result: {:?}", result));
            }
            report_caps(&mut interpreter);
            // Leave the warm profile for the next run of this source.
            crate::ovm::warm::save(source, &interpreter.collect_warm_profile());
            // `OLANG_TIER_STATS=1`: machine-readable tier counters on
            // stderr, one aggregate line and one line per VM-callable
            // function. Deterministic (counters, not samples) — the
            // tier-floor regression suite parses these to assert that
            // hot shapes actually reach the compiled tiers.
            if matches!(std::env::var("OLANG_TIER_STATS").as_deref(), Ok("1"))
                && let Some(tier) = interpreter.bytecode_tier_stats()
            {
                eprintln!(
                    "tier-stats: promoted={} rejected={} bytecode_calls={} instructions={} native_calls={}",
                    tier.promoted,
                    tier.rejected,
                    tier.bytecode_calls,
                    tier.instructions_executed,
                    tier.jit_native_calls
                );
                for (name, native_calls, kinds) in interpreter.tier_report() {
                    eprintln!(
                        "tier-fn: {} native_calls={} kinds={}",
                        name,
                        native_calls,
                        kinds.join(",")
                    );
                }
                // What stayed on the tree-walker, and why — the line that
                // was only ever visible in the REPL's `:ovm`.
                for (name, reason) in interpreter.tier_refusals() {
                    eprintln!("tier-refused: {}: {}", name, reason);
                }
                for (name, calls, us) in crate::ovm::bytecode::bridge_calls() {
                    eprintln!("bridge-call: {} calls={} us={}", name, calls, us);
                }
                eprintln!(
                    "bridge-builds: {} ({} ms)",
                    crate::ovm::bytecode::BRIDGE_BUILDS.load(std::sync::atomic::Ordering::Relaxed),
                    crate::ovm::bytecode::BRIDGE_BUILD_MICROS
                        .load(std::sync::atomic::Ordering::Relaxed)
                        / 1000
                );
            }
            if ovm_stats {
                match interpreter.bytecode_tier_stats() {
                    Some(tier) => println!(
                        "Bytecode tier: {} promoted, {} rejected, {} bytecode calls, {} instructions, {} native calls",
                        tier.promoted,
                        tier.rejected,
                        tier.bytecode_calls,
                        tier.instructions_executed,
                        tier.jit_native_calls
                    ),
                    None => println!("Bytecode tier: disabled (--no-ovm)"),
                }
            }
            if recording {
                write_trace(&mut interpreter, logger);
            }
            Ok(())
        }
        Err(e) => {
            if recording {
                write_trace(&mut interpreter, logger);
            }
            report_caps(&mut interpreter);
            let mut location = interpreter.take_error_location();
            let mut display_source = shown.unwrap_or(source);
            // Source-map the error through the expansion, when there is
            // one: a line of untouched source points at its original
            // line (identical content, exact column); a generated line
            // points at the @ site that produced it, with the macro
            // named and `olang expand` offered for the generated text.
            if let (Some((original, map)), Some(loc)) = (expansion, location.as_mut())
                && loc.file.is_none()
            {
                match map.get(loc.line as usize - 1) {
                    Some(crate::expand::LineOrigin::Original(m)) => {
                        loc.line = *m as u32;
                        display_source = shown.unwrap_or(original);
                    }
                    Some(crate::expand::LineOrigin::Generated {
                        macro_name,
                        site_line,
                    }) => {
                        let expanded_line = loc.line;
                        loc.line = *site_line as u32;
                        loc.column = 1;
                        let note = format!(
                            "the error is inside code generated by @{} at this site \
                             (expanded line {} — run `olang expand {}` to see it)",
                            macro_name,
                            expanded_line,
                            file_path.display()
                        );
                        loc.hint = Some(match loc.hint.take() {
                            Some(h) => format!("{note}\n{h}"),
                            None => note,
                        });
                        display_source = shown.unwrap_or(original);
                    }
                    None => {}
                }
            }
            show_classic_interpreter_error(&e, file_path, &interpreter, location, display_source);
            Err(anyhow::anyhow!("Execution failed"))
        }
    }
}

/// `olang replay <trace.olt>` — re-run the program embedded in a trace,
/// serving every recorded nondeterministic call from the log. A clean
/// finish means the run was fully determined by the recorded inputs; a
/// divergence means the program changed or has uncaptured nondeterminism.
fn run_replay(trace_path: &std::path::Path, args: &[String], logger: &Logger) -> i32 {
    let trace = match crate::timeline::Timeline::load_trace(trace_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("olang replay: {}", e);
            return 1;
        }
    };
    // Warn (do not refuse) if the source changed since recording: a
    // divergence will pinpoint where, which is more useful than a hard stop.
    let live_sha = sha256_hex(trace.source.as_bytes());
    if live_sha != trace.program_sha256 {
        logger.warn(
            "replay",
            "the trace's recorded checksum does not match its embedded source",
        );
    }
    // The replayed program's argv is its own; recorded os.args() results
    // replay from the log regardless, so this only shapes any live reads.
    let mut argv = vec![trace.program_path.clone()];
    argv.extend(args.iter().cloned());
    crate::stdlib::os::set_script_args(argv);

    let program = match OlangParser::new().parse(&trace.source) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("olang replay: the trace's source no longer parses: {}", e);
            return 1;
        }
    };
    let events = trace.events.len();
    let timeline = crate::timeline::Timeline::replay(trace.clone());
    let path = PathBuf::from(&trace.program_path);
    match execute_program(
        program,
        &trace.source,
        &path,
        false,
        false,
        false,
        None,
        None,
        None,
        Some(timeline),
        None,
        logger,
        None,
        None,
    ) {
        Ok(()) if crate::timeline::any_thread_diverged() => {
            eprintln!(
                "olang replay: a spawned task diverged from the trace (its line is above); the main thread's {} event(s) reproduced",
                events
            );
            1
        }
        Ok(()) => {
            eprintln!(
                "olang replay: clean — {} recorded event(s) reproduced",
                events
            );
            0
        }
        Err(_) => 1,
    }
}

fn start_repl(verbose: bool, no_ovm: bool, _logger: &Logger) -> anyhow::Result<()> {
    // One REPL: the interpreter with the bytecode tier enabled by default;
    // --no-ovm gives the pure tree-walker.
    let mut repl = Repl::with_tier(verbose, !no_ovm)?;
    Ok(repl.run()?)
}
