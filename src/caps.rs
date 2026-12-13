//! Capability manifests: what a program — and each of its dependencies —
//! is allowed to touch.
//!
//! olang's stdlib is cleanly module-gated (`fs`, `http`, `db`, `proc`, and
//! the environment surface of `os` are distinct modules), so capability
//! enforcement is one check at the builtin dispatch boundary. A package
//! declares its needs in `olang.toml`:
//!
//! ```toml
//! [capabilities]
//! fs = "read"        # false | "read" | true
//! net = false
//! proc = false
//! db = true
//! env = true
//!
//! [capabilities.dependencies.somelib]
//! fs = false         # attenuation: a dependency's grant can only shrink
//!
//! [capabilities.extensions.image]
//! fs = "read"        # a Rust extension's functions, shrunk the same way
//! ```
//!
//! Enforcement is fail-closed and attributed: when dependency code (by the
//! executing function's `def_file`) calls a gated builtin, the *dependency's*
//! grant applies — the intersection of the app's capabilities and the
//! attenuation, so a dependency can never exceed the app. No manifest means
//! full capability (backward compatible); `--deny` restricts any run from
//! the command line. Pure helpers inside gated modules (path joins, URL
//! parsing) are never gated — capabilities police *effects*, not arithmetic.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Filesystem access level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FsCap {
    /// No filesystem access (pure path helpers still work).
    None,
    /// Read-only: reads, listings, walks, globs — no writes, no chdir.
    Read,
    /// Full read/write access.
    #[default]
    Full,
}

/// One resolved capability set. The default is everything allowed —
/// capabilities are opt-in restriction, never surprise breakage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub fs: FsCap,
    pub net: bool,
    pub proc: bool,
    pub db: bool,
    pub env: bool,
}

impl Default for Caps {
    fn default() -> Self {
        Caps {
            fs: FsCap::Full,
            net: true,
            proc: true,
            db: true,
            env: true,
        }
    }
}

impl Caps {
    /// Nothing allowed: no filesystem, network, process, database or
    /// environment. What a pure computation needs (`repl --serve`'s
    /// `pure`: a lens re-run on save only when it touches none of these).
    pub fn none() -> Caps {
        Caps {
            fs: FsCap::None,
            net: false,
            proc: false,
            db: false,
            env: false,
        }
    }

    /// The intersection of two capability sets: the result allows only
    /// what both allow. Attenuation composes through this, so a grant can
    /// only ever shrink.
    pub fn intersect(self, other: Caps) -> Caps {
        Caps {
            fs: match (self.fs, other.fs) {
                (FsCap::None, _) | (_, FsCap::None) => FsCap::None,
                (FsCap::Read, _) | (_, FsCap::Read) => FsCap::Read,
                _ => FsCap::Full,
            },
            net: self.net && other.net,
            proc: self.proc && other.proc,
            db: self.db && other.db,
            env: self.env && other.env,
        }
    }

    /// Human-readable one-line summary ("fs=read net=false proc=false ...").
    /// The grant as data: `#{ fs, net, proc, db, env }`, `fs` the grant
    /// word (`true`, `"read"`, `false`, as `caps.level` answers), the rest
    /// Bools. What `olang caps --format json` and `olang inspect --format
    /// json` print.
    pub fn to_json(&self) -> serde_json::Value {
        let fs = match self.fs {
            FsCap::Full => serde_json::Value::Bool(true),
            FsCap::None => serde_json::Value::Bool(false),
            FsCap::Read => serde_json::Value::String("read".to_string()),
        };
        serde_json::json!({ "fs": fs, "net": self.net, "proc": self.proc, "db": self.db, "env": self.env })
    }

    /// A `[capabilities]` block as data: the package's grant and each
    /// dependency's, attenuated by it (`#{ error }` for one that does not
    /// resolve).
    pub fn config_json(config: &CapsConfig) -> Result<serde_json::Value, String> {
        let caps = config.base.resolve()?;
        let mut deps = serde_json::Map::new();
        for (name, spec) in &config.dependencies {
            deps.insert(
                name.clone(),
                match spec.resolve() {
                    Ok(d) => d.intersect(caps).to_json(),
                    Err(e) => serde_json::json!({ "error": e }),
                },
            );
        }
        let mut exts = serde_json::Map::new();
        for (name, spec) in &config.extensions {
            exts.insert(
                name.clone(),
                match spec.resolve() {
                    Ok(e) => e.intersect(caps).to_json(),
                    Err(e) => serde_json::json!({ "error": e }),
                },
            );
        }
        let mut out =
            serde_json::json!({ "grant": caps.to_json(), "declared": true, "dependencies": deps });
        if !exts.is_empty() {
            out["extensions"] = serde_json::Value::Object(exts);
        }
        Ok(out)
    }

    pub fn summary(&self) -> String {
        format!(
            "fs={} net={} proc={} db={} env={}",
            match self.fs {
                FsCap::None => "false",
                FsCap::Read => "read",
                FsCap::Full => "true",
            },
            self.net,
            self.proc,
            self.db,
            self.env
        )
    }
}

impl FsCap {
    fn rank(self) -> u8 {
        match self {
            FsCap::None => 0,
            FsCap::Read => 1,
            FsCap::Full => 2,
        }
    }
    /// Does this grant permit an operation that needs at least `needed`?
    /// (`Full` ⊇ `Read` ⊇ `None`.)
    pub fn allows(self, needed: FsCap) -> bool {
        self.rank() >= needed.rank()
    }
    /// The manifest word for this level.
    pub fn word(self) -> &'static str {
        match self {
            FsCap::None => "false",
            FsCap::Read => "\"read\"",
            FsCap::Full => "true",
        }
    }
}

/// True for a SQLite path that opens no file (in-memory / temporary), so
/// `db.open` on it touches no filesystem.
fn is_in_memory_db(path: &str) -> bool {
    let p = path.trim();
    p.is_empty() || p == ":memory:" || p.starts_with("file::memory:") || p.contains("mode=memory")
}

/// True if a SQL string runs an `ATTACH` statement — which reaches the
/// filesystem (`ATTACH '/path' AS x`) regardless of the `db` grant. Matched
/// as a token, not a substring, so a column like `attachment` never trips.
fn has_attach(sql: &str) -> bool {
    sql.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|tok| tok.eq_ignore_ascii_case("attach"))
}

/// The filesystem level a builtin call implies from its *argument*,
/// independent of the call's own module capability. Some effectful modules
/// take a filesystem path: `db.open` on a file creates/writes it, and a
/// `db` query that runs `ATTACH` reads/writes an arbitrary file. Without
/// this, `db` (and, for served files, `net`) would each be a latent
/// filesystem capability — a program with `fs = false` could still touch
/// the disk through them. `arg` is the call's relevant string argument (the
/// path for `db.open`, the SQL for `db.execute`/`db.query`/`db.query_one`/
/// `db.query_rows`/`db.cursor`). A read-only open is narrowed to `Read`
/// by the caller, which sees the options ([`db_open_is_readonly`]).
/// Returns the required `fs` level, or None when the call touches no file.
pub fn implied_fs(full_name: &str, arg: Option<&str>) -> Option<FsCap> {
    let arg = arg?;
    match full_name {
        "db.open" => {
            if is_in_memory_db(arg) {
                None
            } else {
                Some(FsCap::Full) // opening a file db can create and write it
            }
        }
        "db.execute" | "db.query" | "db.query_one" | "db.query_rows" | "db.query_frame"
        | "db.cursor" => {
            if has_attach(arg) {
                Some(FsCap::Full)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Does a `db.open` only read? True for `#{ "readonly": true }` and for a
/// URI filename opened `mode=ro` — then the call needs `fs = "read"`, not
/// full access.
pub fn db_open_is_readonly(path: &str, readonly_option: bool) -> bool {
    readonly_option
        || (path.starts_with("file:")
            && path
                .split_once('?')
                .is_some_and(|(_, q)| q.split('&').any(|kv| kv == "mode=ro")))
}

/// A capability value as written in TOML: `true`, `false`, or a level
/// string like `"read"`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum CapValue {
    Flag(bool),
    Level(String),
}

/// The `[capabilities]` (or `[capabilities.dependencies.<name>]`) table as
/// written: every field optional, absent means unchanged from the default.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct CapsSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fs: Option<CapValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proc: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub db: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<bool>,
}

impl CapsSpec {
    /// Resolve the written spec against the wide-open default.
    pub fn resolve(&self) -> Result<Caps, String> {
        let mut caps = Caps::default();
        if let Some(v) = &self.fs {
            caps.fs = match v {
                CapValue::Flag(true) => FsCap::Full,
                CapValue::Flag(false) => FsCap::None,
                CapValue::Level(s) if s == "read" => FsCap::Read,
                CapValue::Level(s) => {
                    return Err(format!(
                        "capabilities: fs = {:?} is not one of true, false, \"read\"",
                        s
                    ));
                }
            };
        }
        if let Some(v) = self.net {
            caps.net = v;
        }
        if let Some(v) = self.proc {
            caps.proc = v;
        }
        if let Some(v) = self.db {
            caps.db = v;
        }
        if let Some(v) = self.env {
            caps.env = v;
        }
        Ok(caps)
    }
}

/// The whole `[capabilities]` block: the package's own grant plus
/// per-dependency attenuations.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct CapsConfig {
    #[serde(flatten)]
    pub base: CapsSpec,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dependencies: BTreeMap<String, CapsSpec>,
    /// Attenuations for Rust extension modules, by module name: a call to
    /// one of the module's functions holds the caller's grant and this.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, CapsSpec>,
}

/// The runtime enforcement table: the app's resolved grant, and each
/// dependency's resolved grant keyed by the directory its code lives in
/// (matched against the executing function's `def_file`).
#[derive(Debug, Clone, Default)]
pub struct CapTable {
    pub app: Caps,
    /// (package dir, package name, resolved caps) — longest dir match wins.
    pub deps: Vec<(PathBuf, String, Caps)>,
    /// (extension module name, its attenuation): a call into the module
    /// holds the caller's grant intersected with this.
    pub extensions: Vec<(String, Caps)>,
    /// The table is the run's for its whole length (`olang run`): never
    /// narrowed or replaced, so the bytecode tier may decide its verdicts
    /// as it compiles (pre-granted calls, `caps.allowed` folded). A
    /// table a session puts in force for a while (a notebook kernel, the
    /// REPL's `:run`, a pure evaluation) is not: code compiled under it
    /// may run under another, and asks the gate at every call.
    pub fixed: bool,
}

impl CapTable {
    /// Build the table from a parsed config and the resolved dependency
    /// map (name -> source directory). A named attenuation for a package
    /// that is not a dependency is an error — a typo there would silently
    /// grant nothing to the wrong name.
    #[allow(clippy::type_complexity)]
    pub fn build(
        config: &CapsConfig,
        dep_dirs: &std::collections::HashMap<String, PathBuf>,
    ) -> Result<CapTable, String> {
        let app = config.base.resolve()?;
        let mut deps = Vec::new();
        for (name, spec) in &config.dependencies {
            let dir = dep_dirs.get(name).ok_or_else(|| {
                format!(
                    "capabilities: attenuation for '{}' names no known dependency",
                    name
                )
            })?;
            // Canonicalize so `app/../leftpad` and the loader's view of the
            // same directory compare equal — attribution is by real path.
            let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
            // Attenuation intersects with the app grant: shrink-only.
            let attenuated = spec.resolve()?.intersect(app);
            deps.push((dir, name.clone(), attenuated));
        }
        // Longest path first, so nested package dirs attribute correctly.
        deps.sort_by_key(|d| std::cmp::Reverse(d.0.as_os_str().len()));
        let mut extensions = Vec::new();
        for (name, spec) in &config.extensions {
            // As with a dependency, a name that matches nothing is a
            // typo that would restrict nothing: refused.
            if !crate::ext::is_extension(name) {
                return Err(format!(
                    "capabilities: attenuation for extension '{}' names no extension this olang carries (olang ext list)",
                    name
                ));
            }
            extensions.push((name.clone(), spec.resolve()?.intersect(app)));
        }
        Ok(CapTable {
            app,
            deps,
            extensions,
            fixed: false,
        })
    }

    /// The attenuation olang.toml puts on the extension module that
    /// `full_name` (`image.save`) belongs to, if any.
    pub fn extension_grant(&self, full_name: &str) -> Option<(&str, &Caps)> {
        if self.extensions.is_empty() {
            return None;
        }
        let (module, _) = full_name.split_once('.')?;
        self.extensions
            .iter()
            .find(|(name, _)| name == module)
            .map(|(name, caps)| (name.as_str(), caps))
    }

    /// The capability set that governs code defined in `def_file`
    /// (None / unknown files fall to the app grant).
    pub fn caps_for(&self, def_file: Option<&std::path::Path>) -> (&Caps, Option<&str>) {
        if let Some(path) = def_file {
            for (dir, name, caps) in &self.deps {
                if path.starts_with(dir) {
                    return (caps, Some(name.as_str()));
                }
            }
        }
        (&self.app, None)
    }
}

// ── modules loaded at run time ──────────────────────────────────────
//
// A host (an editor) loads code it did not write into its own running
// VM — a plugin — with `runtime.load_module(path, grant)`. The grant is
// attributed exactly as a dependency's is, by the directory the code was
// defined in, so the module's functions, the lambdas they make, and
// anything else under its folder answer to it; the host's own functions
// (the narrow API it hands the module) answer to the host's. It is finer
// than a dependency's in two ways a plugin needs:
//
// - `fs_roots`: the filesystem grant holds only under these folders (a
//   plugin may read the project open, not the home folder);
// - `proc_allow`: `proc` holds only for these programs (a plugin may run
//   `olang`, and nothing else) — matched by the program's file name, or
//   its whole path.
//
// A module loaded at run time is never the host: `gui`, `tty`, loading
// and unloading modules and the process's own profiler are refused it
// (capability "host").
//
// The registry is the process's, not one interpreter's: the VM reaches
// builtins through bridge interpreters, and every one must see the same
// grants. It costs nothing until a module is loaded (one relaxed load).

/// A module loaded at run time and what it may do.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleGrant {
    /// The folder whose code answers to this grant (canonical).
    pub dir: PathBuf,
    /// The name errors and `caps.granted()` say.
    pub name: String,
    pub caps: Caps,
    /// Where the filesystem grant holds (canonical); None: everywhere.
    pub fs_roots: Option<Vec<PathBuf>>,
    /// The programs `proc` may run; None: any.
    pub proc_allow: Option<Vec<String>>,
    /// The module was unloaded (`runtime.unload_module`): a tombstone. Its
    /// code may still run — a closure the host holds, a thread it started
    /// — and is refused every capability, never the host's authority.
    pub unloaded: bool,
}

static MODULES_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn modules() -> &'static std::sync::RwLock<Vec<ModuleGrant>> {
    static M: std::sync::OnceLock<std::sync::RwLock<Vec<ModuleGrant>>> = std::sync::OnceLock::new();
    M.get_or_init(|| std::sync::RwLock::new(Vec::new()))
}

/// Whether any module loaded at run time holds a grant.
#[inline]
pub fn modules_active() -> bool {
    MODULES_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
}

/// The grant of the module `path` (a canonical file path) belongs to.
pub fn module_for(path: &std::path::Path) -> Option<ModuleGrant> {
    if !modules_active() {
        return None;
    }
    let ms = modules().read().unwrap();
    ms.iter().find(|g| path.starts_with(&g.dir)).cloned()
}

/// The grant registered for `dir` exactly, if any (an unloaded module's
/// tombstone is none).
pub fn module_at(dir: &std::path::Path) -> Option<ModuleGrant> {
    modules()
        .read()
        .unwrap()
        .iter()
        .find(|g| g.dir == dir && !g.unloaded)
        .cloned()
}

/// Register (or replace) a module's grant; the one it replaced back.
pub fn register_module(grant: ModuleGrant) -> Option<ModuleGrant> {
    let mut ms = modules().write().unwrap();
    let old = ms
        .iter()
        .position(|g| g.dir == grant.dir)
        .map(|i| ms.remove(i));
    ms.push(grant);
    // Longest first, so a module nested in another's folder answers to
    // its own grant.
    ms.sort_by_key(|g| std::cmp::Reverse(g.dir.as_os_str().len()));
    MODULES_ACTIVE.store(true, std::sync::atomic::Ordering::SeqCst);
    old
}

/// Unload the module at `dir`: its grant becomes a tombstone, so code
/// defined under the folder that still runs (a closure the host kept, a
/// thread the module started) is refused every capability rather than
/// falling to the host's grant. A later `register_module` of the folder
/// replaces it. Whether a loaded module was there.
pub fn unregister_module(dir: &std::path::Path) -> bool {
    let mut ms = modules().write().unwrap();
    let Some(g) = ms.iter_mut().find(|g| g.dir == dir && !g.unloaded) else {
        return false;
    };
    g.caps = Caps::none();
    g.fs_roots = Some(Vec::new());
    g.proc_allow = Some(Vec::new());
    g.unloaded = true;
    true
}

/// Forget the grant at `dir` altogether (a load that failed puts the
/// previous one back); whether there was one.
pub fn remove_module(dir: &std::path::Path) -> bool {
    let mut ms = modules().write().unwrap();
    let before = ms.len();
    ms.retain(|g| g.dir != dir);
    if ms.is_empty() {
        MODULES_ACTIVE.store(false, std::sync::atomic::Ordering::SeqCst);
    }
    ms.len() != before
}

/// Whether code defined in `file` belongs to the language itself — a
/// stdlib module written in olang and carried in the binary (`gg`, `cli`,
/// …: `__embedded__/<name>`), or a native one (`__stdlib__/<name>`). Such
/// code is transparent to the gate, as a native builtin is: `gg.save`
/// writes with the grant of the code that called it, never with the
/// process's. Attributed by its own (folder-less) name it fell to the
/// app's grant, and a module loaded under `fs_roots`, or a dependency
/// held to `fs = false`, wrote anywhere through it.
pub fn is_transparent_file(file: &str) -> bool {
    file.starts_with("__embedded__/") || file.starts_with("__stdlib__/")
}

/// The builtins only the host may call: the window and the terminal,
/// loading code, and the process's own profiler.
pub fn host_only(full_name: &str) -> bool {
    full_name.starts_with("gui.")
        || full_name.starts_with("tty.")
        || matches!(
            full_name,
            "runtime.load_module"
                | "runtime.unload_module"
                | "runtime.profile_start"
                | "runtime.profile_stop"
                | "runtime.profile_live_start"
                | "runtime.profile_live_stop"
                | "runtime.heap_start"
                | "runtime.heap_stop"
                | "runtime.heap_write"
                | "runtime.on_crash"
        )
}

/// The builtins that take two paths (a source and a destination).
fn two_paths(full_name: &str) -> bool {
    let f = full_name.strip_prefix("fs.").unwrap_or("");
    f.contains("copy") || f.contains("rename") || f.contains("move") || f.contains("link")
}

/// A path as the gate compares it: absolute, and where the system would
/// take it — resolved a component at a time, each existing link followed
/// before a `..` after it is applied (so `root/link/../x` is placed where
/// the link leads, not lexically back in `root`), a part not yet on disk
/// placed by its folder.
pub fn gate_path(p: &str) -> PathBuf {
    let raw = PathBuf::from(p);
    let abs = if raw.is_absolute() {
        raw
    } else {
        std::env::current_dir().unwrap_or_default().join(raw)
    };
    gate_resolve(abs, 0)
}

fn gate_resolve(abs: PathBuf, depth: u32) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(&abs) {
        return real;
    }
    let mut at = PathBuf::new();
    // once a part is missing nothing below it exists: the rest is lexical
    let mut missing = false;
    for c in abs.components() {
        match c {
            std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                at.push(c.as_os_str())
            }
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                // `at` is real (no link left in it) while nothing is missing
                at.pop();
            }
            std::path::Component::Normal(name) => {
                at.push(name);
                if !missing {
                    match std::fs::canonicalize(&at) {
                        Ok(real) => at = real,
                        Err(_) => {
                            // a link to nothing yet: a write would make
                            // its target, so it is placed there
                            let target = std::fs::symlink_metadata(&at)
                                .ok()
                                .filter(|m| m.file_type().is_symlink())
                                .and_then(|_| std::fs::read_link(&at).ok());
                            match target {
                                Some(t) if depth < 40 => {
                                    let base =
                                        at.parent().map(|b| b.to_path_buf()).unwrap_or_default();
                                    at = gate_resolve(base.join(t), depth + 1);
                                }
                                _ => {}
                            }
                            missing = true;
                        }
                    }
                }
            }
        }
    }
    at
}

/// The executable file a bare `program` names on `path`, looked for in
/// its absolute folders only (an empty or relative entry is skipped, as
/// `command_for` explains); None when no folder holds one.
pub fn find_on_path(program: &str, path: &str) -> Option<std::path::PathBuf> {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    for dir in path.split(':') {
        if !dir.starts_with('/') {
            continue;
        }
        let cand = std::path::Path::new(dir).join(program);
        if let Ok(meta) = std::fs::metadata(&cand)
            && meta.is_file()
        {
            #[cfg(unix)]
            if meta.permissions().mode() & 0o111 == 0 {
                continue;
            }
            return Some(cand);
        }
    }
    None
}

/// Where a bare `program` is found on this process's own PATH (execvp's
/// default when it has none): what a module held to a list of programs
/// runs, whatever PATH it hands its child (`caps::scope_denial`).
pub fn find_on_own_path(program: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    find_on_path(program, &path)
}

/// The programs a process-starting call names: its argv's first item
/// (each stage's, for a pipeline — `heads`, None for one that is not a
/// string), else a command line's first word.
fn programs_of(
    full_name: &str,
    first: Option<&str>,
    heads: &[Option<&str>],
) -> Vec<Option<String>> {
    if !heads.is_empty() {
        return heads.iter().map(|h| h.map(|s| s.to_string())).collect();
    }
    match first {
        Some(s) if full_name != "os.exit" => s
            .split_whitespace()
            .next()
            .map(|w| vec![Some(w.to_string())])
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Does the program `prog` match the allow-list? A bare name by name,
/// wherever this process's PATH finds it (the gate has the call run that
/// one: `pinned_program`); a path when listed whole, or when it is the
/// very file its listed name finds on this process's PATH (`olang`
/// allows `/usr/local/bin/olang` when that is the `olang` on PATH, never
/// another file that is merely called `olang`).
pub fn program_allowed(allow: &[String], prog: &str) -> bool {
    if !prog.contains('/') {
        return allow.iter().any(|a| a == prog);
    }
    // A relative path is judged here against this process's folder but
    // run by the child from the `cwd` the call gives it: `bin/olang` (or
    // `../../…/olang` that lands on the real one from here) with `cwd`
    // set to the module's own folder ran a file the module shipped. Only
    // a bare name or an absolute path names one program wherever it runs.
    if !std::path::Path::new(prog).is_absolute() {
        return false;
    }
    if allow.iter().any(|a| a == prog) {
        return true;
    }
    let Some(base) = std::path::Path::new(prog)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
    else {
        return false;
    };
    if !allow.contains(&base) {
        return false;
    }
    match (
        find_on_own_path(&base).and_then(|p| std::fs::canonicalize(p).ok()),
        std::fs::canonicalize(prog).ok(),
    ) {
        (Some(listed), Some(named)) => listed == named,
        _ => false,
    }
}

/// The file a bare program name a module held to a list of programs
/// runs: the one this process's PATH finds, whatever PATH (or none) the
/// call hands its child — so a module cannot put a file of its own
/// first on its child's PATH under an allowed name. None for a path
/// (judged whole by `program_allowed`) or a name found nowhere.
pub fn pinned_program(prog: &str) -> Option<PathBuf> {
    if prog.contains('/') || prog.is_empty() {
        return None;
    }
    find_on_own_path(prog)
}

/// The scope gate for code of a module loaded at run time: the host's
/// builtins, the filesystem outside its roots, a program outside its
/// allow-list. `strings` are the call's string arguments in order and
/// `heads` the programs its first argument names when that is an argv
/// (one) or a pipeline's stages (one each; None for one not a string).
/// None when allowed; otherwise the denial's message.
/// What a call from an unloaded module's code is refused with.
pub fn unloaded_denial(grant: &ModuleGrant, full_name: &str) -> String {
    format!(
        "module {} was unloaded: {} is refused to its code (runtime.unload_module)",
        grant.dir.display(),
        full_name
    )
}

pub fn scope_denial(
    grant: &ModuleGrant,
    full_name: &str,
    strings: &[Option<&str>],
    heads: &[Option<&str>],
) -> Option<String> {
    if grant.unloaded && (host_only(full_name) || required(full_name).is_some()) {
        return Some(unloaded_denial(grant, full_name));
    }
    if host_only(full_name) {
        return Some(format!(
            "capability 'host' denied: {} is the host's, and module '{}' was loaded by it (runtime.load_module)",
            full_name, grant.name
        ));
    }
    match required(full_name) {
        Some(CapUse::FsRead) | Some(CapUse::FsWrite) => {
            let roots = grant.fs_roots.as_ref()?;
            // the arguments that are paths: an `ods` writer's comes
            // second, after the frame (it went unchecked, a write
            // anywhere from a module held to its roots)
            let at_args: &[usize] = if two_paths(full_name) {
                &[0, 1]
            } else if full_name.starts_with("ods.write_") {
                &[1]
            } else {
                &[0]
            };
            for p in at_args
                .iter()
                .filter_map(|i| strings.get(*i).copied().flatten())
            {
                let at = gate_path(p);
                if !roots.iter().any(|r| at.starts_with(r)) {
                    return Some(format!(
                        "capability 'fs' denied: {} reaches {}, outside what module '{}' is granted ({})",
                        full_name,
                        at.display(),
                        grant.name,
                        roots
                            .iter()
                            .map(|r| r.display().to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
            None
        }
        // A database is a file: `db.open` from a module held to its
        // roots opens one inside them (it opened one anywhere). An
        // in-memory one is no file; a SQLite URI (`file:…`) names its
        // file in a form the gate does not read, so it is refused.
        Some(CapUse::Db) if full_name == "db.open" => {
            let roots = grant.fs_roots.as_ref()?;
            let p = strings.first().copied().flatten()?;
            if p.is_empty() || p == ":memory:" {
                return None;
            }
            let roots_list = || {
                roots
                    .iter()
                    .map(|r| r.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            if p.starts_with("file:") {
                return Some(format!(
                    "capability 'fs' denied: db.open of a SQLite URI ({p}) from module '{}', which is granted only {}: open the file by its path",
                    grant.name,
                    roots_list()
                ));
            }
            let at = gate_path(p);
            (!roots.iter().any(|r| at.starts_with(r))).then(|| {
                format!(
                    "capability 'fs' denied: db.open reaches {}, outside what module '{}' is granted ({})",
                    at.display(),
                    grant.name,
                    roots_list()
                )
            })
        }
        Some(CapUse::Proc) => {
            let allow = grant.proc_allow.as_ref()?;
            if full_name == "os.exit" {
                return Some(format!(
                    "capability 'proc' denied: os.exit ends the host, and module '{}' may only run {}",
                    grant.name,
                    allow.join(", ")
                ));
            }
            let may = || {
                if allow.is_empty() {
                    "nothing".to_string()
                } else {
                    allow.join(", ")
                }
            };
            // A handle (proc.wait, proc.kill on a process it started)
            // names no program: it carries the authority its start was
            // granted. A pipeline names one in every stage.
            for prog in programs_of(full_name, strings.first().copied().flatten(), heads) {
                let Some(prog) = prog else {
                    return Some(format!(
                        "capability 'proc' denied: {} names a program that is not a string, and module '{}' may only run {}",
                        full_name,
                        grant.name,
                        may()
                    ));
                };
                if !program_allowed(allow, &prog) {
                    return Some(format!(
                        "capability 'proc' denied: {} runs {}, and module '{}' may only run {}",
                        full_name,
                        prog,
                        grant.name,
                        may()
                    ));
                }
                if !prog.contains('/') && pinned_program(&prog).is_none() {
                    return Some(format!(
                        "capability 'proc' denied: {} runs {}, which this process's PATH does not hold, and module '{}' may only run {} from there",
                        full_name,
                        prog,
                        grant.name,
                        may()
                    ));
                }
            }
            None
        }
        _ => None,
    }
}

/// A grant as a program writes it (`runtime.load_module`'s second
/// argument): `#{ name, fs: false | "read" | true, fs_roots: [..], proc:
/// bool | [programs], net, db, env }`, every key optional and absent
/// meaning *denied* — a module gets what its host says, nothing more.
pub fn grant_from_value(
    dir: PathBuf,
    default_name: &str,
    v: &crate::ast::Value,
) -> Result<ModuleGrant, String> {
    use crate::ast::Value;
    // a grant given as a record reads as the map of its fields (OL-599)
    let opts = v.as_options();
    let v = opts.as_ref();
    let get = |k: &str| -> Option<Value> {
        match v {
            Value::Map(m) => m.get(k).cloned(),
            Value::Unit => None,
            _ => None,
        }
    };
    if !matches!(v, Value::Map(_) | Value::Unit) {
        return Err(format!(
            "runtime.load_module: the grant must be a map or a record, got {}",
            v.type_name()
        ));
    }
    let flag = |k: &str| -> Result<bool, String> {
        match get(k) {
            None | Some(Value::Unit) => Ok(false),
            Some(Value::Boolean(b)) => Ok(b),
            Some(other) => Err(format!(
                "runtime.load_module: grant '{}' must be true or false, got {}",
                k,
                other.type_name()
            )),
        }
    };
    let fs = match get("fs") {
        None | Some(Value::Unit) | Some(Value::Boolean(false)) => FsCap::None,
        Some(Value::Boolean(true)) => FsCap::Full,
        Some(Value::String(ref s)) if s.as_str() == "read" => FsCap::Read,
        Some(other) => {
            return Err(format!(
                "runtime.load_module: grant 'fs' must be false, \"read\" or true, got {}",
                other
            ));
        }
    };
    let strings = |k: &str| -> Result<Option<Vec<String>>, String> {
        match get(k) {
            None | Some(Value::Unit) => Ok(None),
            Some(Value::List(ref items)) => items
                .iter()
                .map(|i| match i {
                    Value::String(s) => Ok(s.to_string()),
                    other => Err(format!(
                        "runtime.load_module: grant '{}' must list strings, got {}",
                        k,
                        other.type_name()
                    )),
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Some),
            Some(other) => Err(format!(
                "runtime.load_module: grant '{}' must be a list, got {}",
                k,
                other.type_name()
            )),
        }
    };
    let (proc_, proc_allow) = match get("proc") {
        None | Some(Value::Unit) | Some(Value::Boolean(false)) => (false, None),
        Some(Value::Boolean(true)) => (true, None),
        Some(Value::List(_)) => (true, strings("proc")?),
        Some(other) => {
            return Err(format!(
                "runtime.load_module: grant 'proc' must be true, false or a list of programs, got {}",
                other.type_name()
            ));
        }
    };
    let fs_roots = strings("fs_roots")?.map(|rs| rs.iter().map(|r| gate_path(r)).collect());
    let name = match get("name") {
        Some(Value::String(ref s)) => s.to_string(),
        _ => default_name.to_string(),
    };
    Ok(ModuleGrant {
        dir,
        name,
        caps: Caps {
            fs,
            net: flag("net")?,
            proc: proc_,
            db: flag("db")?,
            env: flag("env")?,
        },
        fs_roots,
        proc_allow,
        unloaded: false,
    })
}

/// A grant as olang values (what `runtime.module_grant` answers).
pub fn grant_value(g: &ModuleGrant) -> crate::ast::Value {
    use crate::ast::Value;
    use std::sync::Arc;
    let s = |t: &str| Value::String(Arc::new(t.to_string()));
    let mut m = crate::ast::ValueMap::default();
    m.insert("name".into(), s(&g.name));
    m.insert("dir".into(), s(&g.dir.to_string_lossy()));
    m.insert(
        "fs".into(),
        match g.caps.fs {
            FsCap::None => Value::Boolean(false),
            FsCap::Read => s("read"),
            FsCap::Full => Value::Boolean(true),
        },
    );
    m.insert(
        "fs_roots".into(),
        match &g.fs_roots {
            None => Value::Unit,
            Some(rs) => Value::List(Arc::from(
                rs.iter()
                    .map(|r| s(&r.to_string_lossy()))
                    .collect::<Vec<_>>(),
            )),
        },
    );
    m.insert(
        "proc".into(),
        match (&g.proc_allow, g.caps.proc) {
            (Some(list), true) => {
                Value::List(Arc::from(list.iter().map(|p| s(p)).collect::<Vec<_>>()))
            }
            (_, b) => Value::Boolean(b),
        },
    );
    m.insert("net".into(), Value::Boolean(g.caps.net));
    m.insert("db".into(), Value::Boolean(g.caps.db));
    m.insert("env".into(), Value::Boolean(g.caps.env));
    Value::Map(Arc::new(m))
}

/// What a denied call was denied for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapDenial {
    /// The capability name ("fs", "net", "proc", "db", "env").
    pub capability: &'static str,
    /// The attenuated dependency responsible, if the caller was dep code.
    pub package: Option<String>,
}

/// The gate: does `caps` permit the builtin `full_name` (e.g.
/// "fs.write_file")? Returns the denied capability, or None when allowed.
/// Anything not explicitly gated is allowed — capabilities restrict the
/// effectful surface, not computation.
pub fn check(caps: &Caps, full_name: &str) -> Option<&'static str> {
    // Defined *in terms of* `required`, not alongside it. These used to be
    // two independent walks over the builtin surface that happened to
    // agree, with a comment claiming they could not disagree — until a new
    // gated function was added to one and not the other, and the gate
    // silently allowed what the profiler was already reporting as an
    // effect. One classification, two questions asked of it.
    // A Rust extension's function may declare more than one capability,
    // and is refused when any of them is not granted.
    if let Some(uses) = crate::ext::caps_of(full_name) {
        return uses.iter().find_map(|u| denied(caps, *u));
    }
    denied(caps, required(full_name)?)
}

/// The capability `u` names, when `caps` does not grant it.
fn denied(caps: &Caps, u: CapUse) -> Option<&'static str> {
    match u {
        CapUse::FsRead => match caps.fs {
            FsCap::Full | FsCap::Read => None,
            FsCap::None => Some("fs"),
        },
        CapUse::FsWrite => match caps.fs {
            FsCap::Full => None,
            _ => Some("fs"),
        },
        CapUse::Net => (!caps.net).then_some("net"),
        CapUse::Db => (!caps.db).then_some("db"),
        CapUse::Proc => (!caps.proc).then_some("proc"),
        CapUse::Env => (!caps.env).then_some("env"),
    }
}

/// A capability a builtin call exercises, for the `--trace-caps` profiler.
/// Finer than the gate's yes/no verdict: `fs` splits read from write, so a
/// suggested manifest can propose `fs = "read"` when nothing wrote. `Ord`
/// so the used set collects into a stable, deduplicated `BTreeSet`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CapUse {
    FsRead,
    FsWrite,
    Net,
    Db,
    Proc,
    Env,
}

/// What capability the builtin `full_name` exercises, or None for a pure
/// helper / benign call. This is the profiler's dual of `check`: `check`
/// asks "does this grant permit the call?"; `required` asks "what would the
/// call need?" — the two share the same purity predicates so they never
/// disagree about what counts as an effect.
pub fn required(full_name: &str) -> Option<CapUse> {
    // The classification itself lives in `crate::effects` — ONE table for
    // this gate, macro-expansion purity, and record/replay, so the three
    // policies cannot drift (they did: the expansion denylist missed the
    // `ods` file I/O and `dates.now` for two releases). Reasoning behind
    // individual rows is documented there.
    // Only the capability: `classify` would work out the record/replay
    // half too, and this runs on every builtin call.
    crate::effects::cap_of(full_name)
}

/// Render a `--trace-caps` report from the set of capabilities a run
/// exercised: a human summary plus a ready-to-paste least-privilege
/// `[capabilities]` manifest. Every capability the program did *not* touch
/// is pinned shut, so pasting the block can only tighten, never loosen.
pub fn trace_report(used: &std::collections::BTreeSet<CapUse>) -> String {
    let fs = if used.contains(&CapUse::FsWrite) {
        FsCap::Full
    } else if used.contains(&CapUse::FsRead) {
        FsCap::Read
    } else {
        FsCap::None
    };
    let net = used.contains(&CapUse::Net);
    let db = used.contains(&CapUse::Db);
    let proc = used.contains(&CapUse::Proc);
    let env = used.contains(&CapUse::Env);

    let mut out = String::new();
    out.push_str("\n── capability profile (--trace-caps) ──\n");
    if used.is_empty() {
        out.push_str("this program exercised no gated capabilities.\n");
    } else {
        let touched: Vec<&str> = [
            (fs != FsCap::None).then_some(match fs {
                FsCap::Full => "fs (read+write)",
                _ => "fs (read)",
            }),
            net.then_some("net"),
            db.then_some("db"),
            proc.then_some("proc"),
            env.then_some("env"),
        ]
        .into_iter()
        .flatten()
        .collect();
        out.push_str(&format!("exercised: {}\n", touched.join(", ")));
    }
    out.push_str("\nsuggested least-privilege manifest:\n\n");
    // Indent the shared block for display.
    for line in suggested_block(used).lines() {
        out.push_str("  ");
        out.push_str(line);
        out.push('\n');
    }
    if proc {
        out.push_str(
            "\nnote: proc lets the program spawn other processes, which run outside olang's\n\
             capability sandbox — grant it only to code you trust with the whole machine.\n",
        );
    }
    out
}

/// The suggested least-privilege `[capabilities]` block a used-set implies,
/// as TOML text ready to write into an olang.toml (no indentation). Every
/// capability the run did not exercise is set to its most restrictive value,
/// so applying the block can only tighten access.
pub fn suggested_block(used: &std::collections::BTreeSet<CapUse>) -> String {
    let fs = if used.contains(&CapUse::FsWrite) {
        "true"
    } else if used.contains(&CapUse::FsRead) {
        "\"read\""
    } else {
        "false"
    };
    format!(
        "[capabilities]\nfs = {}\nnet = {}\ndb = {}\nproc = {}\nenv = {}\n",
        fs,
        used.contains(&CapUse::Net),
        used.contains(&CapUse::Db),
        used.contains(&CapUse::Proc),
        used.contains(&CapUse::Env),
    )
}

/// Parse a `--deny` list ("fs,net" or "fs=read") into a restriction set
/// to intersect with whatever the manifest grants.
impl Caps {
    /// The `--deny` / `OLANG_DENY` list that narrows a full grant to this
    /// one: `"fs-write,proc,env"`. Empty for the full grant.
    pub fn deny_list(&self) -> String {
        let mut out: Vec<&str> = Vec::new();
        match self.fs {
            FsCap::None => out.push("fs"),
            FsCap::Read => out.push("fs-write"),
            FsCap::Full => {}
        }
        for (allowed, word) in [
            (self.net, "net"),
            (self.proc, "proc"),
            (self.db, "db"),
            (self.env, "env"),
        ] {
            if !allowed {
                out.push(word);
            }
        }
        out.join(",")
    }
}

/// What a child process started by restricted code gets (OL-623): the
/// grant of the code that starts it, and whether that code is a module
/// (a dependency, or one loaded with `runtime.load_module`) rather than
/// the program itself. Set by the builtin gate around a `proc` call, read
/// where the child's environment is made. None (unrestricted code) leaves
/// children as they always were.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChildPolicy {
    pub caps: Caps,
    pub module: bool,
}

thread_local! {
    static CHILD_POLICY: std::cell::Cell<Option<ChildPolicy>> = const { std::cell::Cell::new(None) };
}

/// Puts the previous policy back when dropped.
pub struct ChildPolicyScope(Option<ChildPolicy>);

impl Drop for ChildPolicyScope {
    fn drop(&mut self) {
        CHILD_POLICY.with(|c| c.set(self.0));
    }
}

/// Hold `policy` for children started on this thread until the scope ends.
pub fn child_policy_scope(policy: Option<ChildPolicy>) -> ChildPolicyScope {
    ChildPolicyScope(CHILD_POLICY.with(|c| c.replace(policy)))
}

/// The policy for a child started now on this thread.
pub fn child_policy() -> Option<ChildPolicy> {
    CHILD_POLICY.with(|c| c.get())
}

thread_local! {
    static ROOTED_CALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Puts the previous "rooted" mark back when dropped.
pub struct RootedScope(bool);

impl Drop for RootedScope {
    fn drop(&mut self) {
        ROOTED_CALL.with(|c| c.set(self.0));
    }
}

/// Mark the builtin call running on this thread as made by a module held
/// to `fs_roots` (or not), until the scope ends.
pub fn rooted_scope(rooted: bool) -> RootedScope {
    RootedScope(ROOTED_CALL.with(|c| c.replace(rooted)))
}

/// Whether the builtin call running here was made by a module held to
/// `fs_roots`: a database it opens gets no `ATTACH` (OL-624).
pub fn in_rooted_call() -> bool {
    ROOTED_CALL.with(|c| c.get())
}

/// The variables a child keeps when its starter is denied `env`: enough
/// to find programs, a home, a locale and a temporary folder, and none of
/// the secrets the environment holds.
pub const CHILD_ENV_KEPT: &[&str] = &["PATH", "HOME", "LANG", "TMPDIR"];

/// Whether `name` is a variable the dynamic loader reads (`DYLD_*` on
/// macOS, `LD_*` elsewhere): set in a child's environment it loads a
/// library of the setter's choosing into any program it is allowed.
pub fn is_loader_var(name: &str) -> bool {
    name.starts_with("DYLD_") || name.starts_with("LD_")
}

/// The environment `policy` gives a child, applied to `command` after the
/// call's own options: a starter denied `env` passes on only
/// [`CHILD_ENV_KEPT`] from this process (and what its options set), and a
/// restricted starter's grant goes to the child as `OLANG_DENY`, so an
/// olang child is held to it too.
pub fn apply_child_policy(
    command: &mut std::process::Command,
    policy: Option<ChildPolicy>,
    set: &[(String, String)],
) {
    let Some(policy) = policy else {
        return;
    };
    if !policy.caps.env {
        command.env_clear();
        for k in CHILD_ENV_KEPT {
            if let Some(v) = std::env::var_os(k) {
                command.env(k, v);
            }
        }
        for (k, v) in set {
            command.env(k, v);
        }
    }
    let deny = policy.caps.deny_list();
    if !deny.is_empty() {
        command.env("OLANG_DENY", deny);
    }
}

/// A handle's id: random, not counted (53 bits, so it stays an exact
/// Int anywhere a number travels). A handle is a struct or an Int any
/// code can write, and the call on it acts on whatever it names, so a
/// counted id let a module name the host's own process, connection or
/// deferred request (`http.respond(1, …)`): only code a handle was given
/// can name it (OL-624).
pub fn unguessable_id(taken: impl Fn(i64) -> bool) -> i64 {
    loop {
        let id = (rand::random::<u64>() >> 11) as i64;
        if id != 0 && !taken(id) {
            return id;
        }
    }
}

pub fn parse_deny(list: &str) -> Result<Caps, String> {
    let mut caps = Caps::default();
    for item in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        match item {
            "fs" => caps.fs = FsCap::None,
            "fs-write" => caps.fs = FsCap::Read,
            "net" => caps.net = false,
            "proc" => caps.proc = false,
            "db" => caps.db = false,
            "env" => caps.env = false,
            other => {
                return Err(format!(
                    "--deny: unknown capability '{}' (known: fs, fs-write, net, proc, db, env)",
                    other
                ));
            }
        }
    }
    Ok(caps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_wide_open_and_specs_restrict() {
        assert_eq!(CapsSpec::default().resolve().unwrap(), Caps::default());
        let spec = CapsSpec {
            fs: Some(CapValue::Level("read".into())),
            net: Some(false),
            ..Default::default()
        };
        let caps = spec.resolve().unwrap();
        assert_eq!(caps.fs, FsCap::Read);
        assert!(!caps.net);
        assert!(caps.proc && caps.db && caps.env);
        assert!(
            CapsSpec {
                fs: Some(CapValue::Level("write".into())),
                ..Default::default()
            }
            .resolve()
            .is_err()
        );
    }

    #[test]
    fn intersection_only_shrinks() {
        let read_only = Caps {
            fs: FsCap::Read,
            ..Caps::default()
        };
        let no_net = Caps {
            net: false,
            ..Caps::default()
        };
        let both = read_only.intersect(no_net);
        assert_eq!(both.fs, FsCap::Read);
        assert!(!both.net);
        // widening is impossible
        assert_eq!(both.intersect(Caps::default()), both);
    }

    #[test]
    fn the_gate_polices_effects_not_computation() {
        let sealed = Caps {
            fs: FsCap::None,
            net: false,
            proc: false,
            db: false,
            env: false,
        };
        // effects denied, with the right capability named
        assert_eq!(check(&sealed, "fs.read_file"), Some("fs"));
        assert_eq!(check(&sealed, "fs.write_file"), Some("fs"));
        assert_eq!(check(&sealed, "http.get"), Some("net"));
        assert_eq!(check(&sealed, "db.open"), Some("db"));
        assert_eq!(check(&sealed, "proc.spawn"), Some("proc"));
        assert_eq!(check(&sealed, "os.exec"), Some("proc"));
        assert_eq!(check(&sealed, "os.get_env"), Some("env"));
        assert_eq!(check(&sealed, "os.chdir"), Some("fs"));
        // pure helpers and benign os calls always pass
        assert_eq!(check(&sealed, "fs.join"), None);
        assert_eq!(check(&sealed, "http.parse_url"), None);
        assert_eq!(check(&sealed, "os.args"), None);
        assert_eq!(check(&sealed, "os.is_tty"), None);
        assert_eq!(check(&sealed, "str.trim"), None);
        // read level splits the fs surface
        let ro = Caps {
            fs: FsCap::Read,
            ..Caps::default()
        };
        assert_eq!(check(&ro, "fs.read_file"), None);
        assert_eq!(check(&ro, "fs.glob"), None);
        assert_eq!(check(&ro, "fs.write_file"), Some("fs"));
        assert_eq!(check(&ro, "os.chdir"), Some("fs"));
    }

    #[test]
    fn attenuation_attributes_by_directory() {
        let mut dirs = std::collections::HashMap::new();
        dirs.insert("lp".to_string(), PathBuf::from("/deps/lp"));
        let config = CapsConfig {
            base: CapsSpec {
                net: Some(true),
                ..Default::default()
            },
            dependencies: [(
                "lp".to_string(),
                CapsSpec {
                    net: Some(false),
                    ..Default::default()
                },
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let table = CapTable::build(&config, &dirs).unwrap();
        let (app_caps, none) = table.caps_for(Some(std::path::Path::new("/src/main.ol")));
        assert!(app_caps.net);
        assert!(none.is_none());
        let (dep_caps, who) = table.caps_for(Some(std::path::Path::new("/deps/lp/index.ol")));
        assert!(!dep_caps.net);
        assert_eq!(who, Some("lp"));
        // unknown attenuation target is an error, not a silent no-op
        let bad = CapsConfig {
            dependencies: [("ghost".to_string(), CapsSpec::default())]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        assert!(CapTable::build(&bad, &dirs).is_err());
    }

    #[test]
    fn implied_fs_confines_db_to_the_filesystem_grant() {
        // A file database implies a full-fs effect (open can create/write).
        assert_eq!(implied_fs("db.open", Some("/tmp/x.db")), Some(FsCap::Full));
        // In-memory / temporary databases touch no file.
        assert_eq!(implied_fs("db.open", Some(":memory:")), None);
        assert_eq!(implied_fs("db.open", Some("")), None);
        assert_eq!(
            implied_fs("db.open", Some("file::memory:?cache=shared")),
            None
        );
        // ATTACH through the row-keeping and streaming readers too.
        assert_eq!(
            implied_fs("db.query_rows", Some("ATTACH '/x' AS e")),
            Some(FsCap::Full)
        );
        assert_eq!(
            implied_fs("db.cursor", Some("attach '/x' as e")),
            Some(FsCap::Full)
        );
        // A read-only open (an option, or a URI's mode=ro) only reads.
        assert!(db_open_is_readonly("file:/x.db?mode=ro", false));
        assert!(db_open_is_readonly("/x.db", true));
        assert!(!db_open_is_readonly("/x.db", false));
        assert!(!db_open_is_readonly("file:/x.db?mode=rw", false));
        // ATTACH in SQL reaches the filesystem; a benign query does not.
        assert_eq!(
            implied_fs("db.execute", Some("ATTACH DATABASE '/x' AS e")),
            Some(FsCap::Full)
        );
        assert_eq!(
            implied_fs("db.query", Some("attach '/x' as e")),
            Some(FsCap::Full)
        );
        assert_eq!(implied_fs("db.execute", Some("SELECT * FROM t")), None);
        // A column named `attachment` is a token, not `ATTACH` — no trip.
        assert_eq!(
            implied_fs("db.query", Some("SELECT attachment FROM t")),
            None
        );
        // Non-db calls imply nothing here.
        assert_eq!(implied_fs("fs.read_file", Some("/x")), None);
        // The level ordering used by the gate.
        assert!(FsCap::Full.allows(FsCap::Read));
        assert!(!FsCap::Read.allows(FsCap::Full));
        assert!(!FsCap::None.allows(FsCap::Read));
    }

    #[cfg(unix)]
    #[test]
    fn gate_path_follows_a_link_before_its_dotdot() {
        // root/l -> outside/sub; root/l/../secret is outside/secret to the
        // system, so the gate must place it there, not back in root
        let base = std::env::temp_dir().join(format!("olang-gate-{}", std::process::id()));
        let root = base.join("root");
        let outside = base.join("outside");
        std::fs::create_dir_all(root.join("in")).unwrap();
        std::fs::create_dir_all(outside.join("sub")).unwrap();
        std::fs::write(outside.join("secret"), "x").unwrap();
        let _ = std::fs::remove_file(root.join("l"));
        let _ = std::fs::remove_file(root.join("dl"));
        std::os::unix::fs::symlink(outside.join("sub"), root.join("l")).unwrap();
        std::os::unix::fs::symlink(outside.join("made"), root.join("dl")).unwrap();
        let root_real = std::fs::canonicalize(&root).unwrap();
        let out_real = std::fs::canonicalize(&outside).unwrap();
        let g = |p: &std::path::Path| gate_path(p.to_str().unwrap());
        // the file exists: the system's answer
        assert_eq!(g(&root.join("l/../secret")), out_real.join("secret"));
        // nothing there yet: still placed past the link
        assert!(g(&root.join("l/../not-yet")).starts_with(&out_real));
        // a dangling link: where a write would land
        assert!(g(&root.join("dl")).starts_with(&out_real));
        // lexical .. inside the root stays inside
        assert!(g(&root.join("in/../in/new.txt")).starts_with(&root_real));
        assert_eq!(g(&root.join("in/../in")), root_real.join("in"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn required_classifies_the_effect_surface() {
        assert_eq!(required("fs.read_file"), Some(CapUse::FsRead));
        assert_eq!(required("fs.glob"), Some(CapUse::FsRead));
        assert_eq!(required("fs.write_file"), Some(CapUse::FsWrite));
        assert_eq!(required("os.chdir"), Some(CapUse::FsWrite));
        assert_eq!(required("http.get"), Some(CapUse::Net));
        assert_eq!(required("db.open"), Some(CapUse::Db));
        // ods is pure except at the two points it touches the filesystem
        assert_eq!(required("ods.read_csv_file"), Some(CapUse::FsRead));
        assert_eq!(required("ods.open_csv"), Some(CapUse::FsRead));
        assert_eq!(required("ods.read_jsonl_file"), Some(CapUse::FsRead));
        assert_eq!(required("ods.open_jsonl"), Some(CapUse::FsRead));
        assert_eq!(required("ods.read_frame"), Some(CapUse::FsRead));
        // Reading only a header still opens the file.
        assert_eq!(required("ods.frame_info"), Some(CapUse::FsRead));
        // The text parsers reach nothing and stay ungated.
        assert_eq!(required("ods.read_jsonl"), None);
        // `next_chunk` reads from a handle already obtained under a grant,
        // the way a Unix read(2) needs no fresh permission for an open fd.
        // Acquisition is the gate; the handle carries the authority, and
        // passing one to a dependency is deliberate delegation.
        assert_eq!(required("ods.next_chunk"), None);
        assert_eq!(required("ods.write_csv"), Some(CapUse::FsWrite));
        assert_eq!(required("ods.write_jsonl"), Some(CapUse::FsWrite));
        assert_eq!(required("ods.write_frame"), Some(CapUse::FsWrite));
        assert_eq!(required("ods.read_csv"), None);
        assert_eq!(required("ods.to_csv"), None);
        assert_eq!(required("ods.group_by"), None);
        assert_eq!(required("proc.spawn"), Some(CapUse::Proc));
        assert_eq!(required("os.exec"), Some(CapUse::Proc));
        assert_eq!(required("os.get_env"), Some(CapUse::Env));
        // pure / benign: no demand
        assert_eq!(required("fs.join"), None);
        assert_eq!(required("http.parse_url"), None);
        assert_eq!(required("os.args"), None);
        assert_eq!(required("str.trim"), None);
    }

    #[test]
    fn suggested_block_is_valid_toml_and_shrink_only() {
        let used: std::collections::BTreeSet<CapUse> =
            [CapUse::FsRead, CapUse::Env].into_iter().collect();
        let block = suggested_block(&used);
        // Parses as a manifest capabilities table, and grants exactly the
        // exercised set with everything else shut.
        let manifest: crate::pkg::manifest::Manifest = crate::pkg::manifest::Manifest::from_toml(
            &format!("[package]\nname = \"x\"\nversion = \"0.1.0\"\n\n{}", block),
        )
        .unwrap();
        let caps = manifest.capabilities.unwrap().base.resolve().unwrap();
        assert_eq!(caps.fs, FsCap::Read);
        assert!(caps.env);
        assert!(!caps.net && !caps.db && !caps.proc);
        // A write demand upgrades fs to full.
        let w: std::collections::BTreeSet<CapUse> = [CapUse::FsWrite].into_iter().collect();
        assert!(suggested_block(&w).contains("fs = true"));
    }

    #[test]
    fn trace_report_suggests_a_shrink_only_manifest() {
        // A read + net program suggests fs="read", net=true, the rest shut.
        let used: std::collections::BTreeSet<CapUse> =
            [CapUse::FsRead, CapUse::Net].into_iter().collect();
        let report = trace_report(&used);
        assert!(report.contains("fs = \"read\""));
        assert!(report.contains("net = true"));
        assert!(report.contains("db = false"));
        assert!(report.contains("proc = false"));
        // A write demand upgrades fs to true.
        let w: std::collections::BTreeSet<CapUse> = [CapUse::FsWrite].into_iter().collect();
        assert!(trace_report(&w).contains("fs = true"));
        // proc carries the escape-hatch warning.
        let p: std::collections::BTreeSet<CapUse> = [CapUse::Proc].into_iter().collect();
        assert!(trace_report(&p).contains("outside olang's"));
        // An empty run pins everything shut.
        let empty = std::collections::BTreeSet::new();
        let r = trace_report(&empty);
        assert!(r.contains("no gated capabilities"));
        assert!(r.contains("fs = false"));
    }

    #[test]
    fn deny_lists_parse_and_reject_typos() {
        let d = parse_deny("fs-write, net").unwrap();
        assert_eq!(d.fs, FsCap::Read);
        assert!(!d.net);
        assert!(d.proc);
        assert!(parse_deny("networ").is_err());
    }
}
