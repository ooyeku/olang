//! The module system: loading and executing module files, selective and
//! wildcard imports, dependency-map resolution (packages), the module
//! cache, and dependency/circularity tracking.

use super::{
    CacheCleanupStats, CacheStatistics, Environment, Interpreter, InterpreterError,
    ModuleCacheEntry, ModuleDebugConfig, ModuleDependencyTracker,
};
use crate::analyze::AnalysisReport;
use crate::ast::{Pattern, Program, ShareDecl, UseDecl, Value};
use crate::clock::{Instant, system_now};
use sha2::Digest;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

impl Interpreter {
    /// A cached module, if its file has not changed since it was loaded.
    pub(crate) fn get_cached_module(
        &mut self,
        module_path: &str,
    ) -> Result<Option<ModuleCacheEntry>, InterpreterError> {
        let has_entry = self.module_cache.contains_key(module_path);
        if !has_entry {
            self.cache_statistics.cache_misses += 1;
            return Ok(None);
        }

        // Get file path from the cached entry itself to avoid recursion
        // (calling resolve_module_path here would cause infinite recursion)
        let (should_validate, current_hash) =
            if let Some(entry) = self.module_cache.get(module_path) {
                if let Some(ref path) = entry.file_path {
                    if self.smart_cache_config.enable_content_hashing && path.exists() {
                        // Unchanged by its metadata (written at the same
                        // moment, the same length): not read and hashed
                        // again. Every `use` of a loaded module did, which
                        // was a large program's every import re-reading
                        // and hashing its file (an editor: hundreds).
                        let meta = std::fs::metadata(path).ok();
                        let unchanged = entry.last_modified.is_some()
                            && entry.file_len.is_some()
                            && meta.as_ref().and_then(|m| m.modified().ok()) == entry.last_modified
                            && meta.as_ref().map(|m| m.len()) == entry.file_len;
                        if unchanged {
                            (false, None)
                        } else {
                            (true, Some(self.calculate_file_hash(path)?))
                        }
                    } else {
                        (false, None)
                    }
                } else {
                    (false, None)
                }
            } else {
                (false, None)
            };

        // Now safely access the cache entry
        if let Some(entry) = Arc::make_mut(&mut self.module_cache).get_mut(module_path) {
            // Update access statistics
            entry.access_count += 1;
            entry.last_accessed = system_now();
            self.cache_statistics.cache_hits += 1;

            // Validate if needed
            if should_validate
                && let Some(hash) = current_hash
                && hash != entry.content_hash
            {
                // Content changed, invalidate cache
                self.cache_statistics.invalidations += 1;
                Arc::make_mut(&mut self.module_cache).remove(module_path);
                return Ok(None);
            }

            Ok(Some(entry.clone()))
        } else {
            Ok(None)
        }
    }

    /// Cache a loaded module.
    pub(crate) fn cache_module(
        &mut self,
        module_path: String,
        module: Value,
        file_path: Option<std::path::PathBuf>,
        dependencies: Vec<String>,
    ) -> Result<(), InterpreterError> {
        self.cache_module_with_options(
            module_path,
            module,
            file_path,
            dependencies,
            None,
            None,
            Duration::default(),
            None,
        )
    }

    /// Cache a loaded module, recording its hash, size and load time.
    #[allow(clippy::too_many_arguments)] // caching knobs; a config struct is future work
    pub(crate) fn cache_module_with_options(
        &mut self,
        module_path: String,
        module: Value,
        file_path: Option<std::path::PathBuf>,
        dependencies: Vec<String>,
        ast_cache: Option<Program>,
        analysis_cache: Option<AnalysisReport>,
        compilation_time: Duration,
        // What the load already knew of the file (its stamp taken before
        // it was read, and the hash of what was read): not read again.
        read: Option<FileRead>,
    ) -> Result<(), InterpreterError> {
        let (content_hash, last_modified, file_len) = match read {
            Some(r) => (r.hash, r.modified, r.len),
            None => {
                let meta = file_path.as_ref().and_then(|p| std::fs::metadata(p).ok());
                let last_modified = meta.as_ref().and_then(|m| m.modified().ok());
                let file_len = meta.as_ref().map(|m| m.len());
                // The content hash tells a changed file from a touched one
                let content_hash = if let Some(ref path) = file_path {
                    self.calculate_file_hash(path)?
                } else {
                    // For stdlib modules, use module path as hash
                    self.calculate_string_hash(&module_path)
                };
                (content_hash, last_modified, file_len)
            }
        };

        let memory_size = self.estimate_module_memory_size(&module, &ast_cache, &analysis_cache);

        let cache_entry = ModuleCacheEntry {
            module,
            file_path,
            last_modified,
            file_len,
            dependencies,
            content_hash,
            compilation_time,
            access_count: 1,
            last_accessed: system_now(),
            cache_generation: 1,
            memory_size,
        };

        Arc::make_mut(&mut self.module_cache).insert(module_path.clone(), cache_entry);
        crate::log::get_logger().debug(
            "interpreter",
            &format!("cached module: {} ({}KB)", module_path, memory_size / 1024),
        );
        Ok(())
    }

    /// SHA-256 of a file's content, for change detection.
    pub(crate) fn calculate_file_hash(
        &self,
        file_path: &std::path::Path,
    ) -> Result<String, InterpreterError> {
        use std::io::Read;

        // Virtual modules (embedded olang builtins, native stdlib structs)
        // have no file on disk. Their source is fixed for the life of the
        // binary, so hash the path — a stable, always-available identity.
        let as_str = file_path.to_string_lossy();
        if as_str.starts_with("__embedded__/") || as_str.starts_with("__stdlib__/") {
            return Ok(self.calculate_string_hash(&as_str));
        }
        // A built application's module: its bytes are in the binary.
        if let Some(bytes) = crate::vfs::read(file_path) {
            return Ok(format!("{:x}", sha2::Sha256::digest(&bytes[..])));
        }

        let mut file =
            std::fs::File::open(file_path).map_err(|e| InterpreterError::RuntimeError {
                message: format!("Failed to open file for hashing: {}", e),
            })?;

        let mut hasher = sha2::Sha256::new();
        let mut buffer = [0u8; 4096];

        loop {
            let bytes_read =
                file.read(&mut buffer)
                    .map_err(|e| InterpreterError::RuntimeError {
                        message: format!("Failed to read file for hashing: {}", e),
                    })?;

            if bytes_read == 0 {
                break;
            }

            hasher.update(&buffer[..bytes_read]);
        }

        Ok(format!("{:x}", hasher.finalize()))
    }

    /// SHA-256 of a string.
    pub(crate) fn calculate_string_hash(&self, content: &str) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(content.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    /// A rough estimate of a cached module's memory use.
    fn estimate_module_memory_size(
        &self,
        module: &Value,
        ast_cache: &Option<Program>,
        analysis_cache: &Option<AnalysisReport>,
    ) -> usize {
        let mut size = 0;

        match module {
            Value::Struct { fields, .. } => {
                size += fields.len() * 64; // rough estimate per field
            }
            _ => size += 64, // base size
        }

        // Add AST cache size estimate
        if let Some(ast) = ast_cache {
            size += ast.statements.len() * 256; // rough estimate per statement
        }

        // Add analysis cache size estimate
        if let Some(_analysis) = analysis_cache {
            size += 1024; // rough estimate for analysis data
        }

        size
    }

    /// Bind module imports to current environment
    /// Whether `name` is bound in the current scope by the program itself:
    /// a `let`, a `fn`, a parameter, a notebook's input — not by an import
    /// (whose value the binding still holds) and not by the prelude (a
    /// builtin or a stdlib module, which an import may rebind).
    fn bound_by_program(&self, name: &str) -> bool {
        let Some(current) = self.environment.get_here(name) else {
            return false;
        };
        if self
            .imported
            .get(name)
            .is_some_and(|v| same_binding(v, &current))
        {
            return false;
        }
        if self.environment.parent.is_none()
            && self
                .prelude()
                .get(name)
                .is_some_and(|v| same_binding(v, &current))
        {
            return false;
        }
        true
    }

    /// Bind `name` to an imported `value`, remembering that the import
    /// made the binding.
    fn define_imported(&mut self, name: String, value: Value) {
        Arc::make_mut(&mut self.imported).insert(name.clone(), value.clone());
        self.environment.define(name, value);
    }

    /// Bind what a `use` lists. Two rules keep an import from replacing
    /// a name it was not asked for:
    ///
    /// - a wildcard (`use m { * }`, or a bare `use m` of a file or a
    ///   package) skips a name that names a stdlib module (`plot`, `str`,
    ///   `gg`) unless what it binds is that kind of module, and skips a
    ///   name the program itself bound in this scope (`let folds = 3`
    ///   before `use ml { * }` keeps `folds`) — `olang check` says so;
    /// - a listed name (`use m { f }`) the program itself bound in this
    ///   scope is an error naming both: alias it (`use m { f as m_f }`).
    ///   A listed stdlib module name is the program's explicit choice
    ///   (a UI framework's `use lib.effects { task }`) and binds.
    pub(crate) fn bind_module_imports(
        &mut self,
        module: &Value,
        module_name: &str,
        items: &Option<Vec<crate::ast::UseItem>>,
    ) -> Result<(), InterpreterError> {
        match items {
            Some(item_list) => {
                // Check for wildcard imports
                let has_wildcard = item_list
                    .iter()
                    .any(|item| matches!(item, crate::ast::UseItem::Wildcard));

                if has_wildcard {
                    // Import all shared objects from the module
                    if let Value::Struct { fields, .. } = module {
                        for (name, value) in fields.iter() {
                            if name.starts_with("__") {
                                continue;
                            }
                            if crate::stdlib::is_module_name(name) && !is_module_value(value) {
                                continue;
                            }
                            if self.bound_by_program(name) {
                                continue;
                            }
                            self.define_imported(name.clone(), value.clone());
                            crate::log::get_logger().debug(
                                "interpreter",
                                &format!("Wildcard imported {} from module", name),
                            );
                        }
                    } else {
                        return Err(InterpreterError::RuntimeError {
                            message: "Cannot perform wildcard import on non-struct module"
                                .to_string(),
                        });
                    }
                } else {
                    // Import specific items: use module { func1, func2 }
                    for item in item_list {
                        // An aliased item looks up the export under its
                        // source name and binds under the alias; a plain
                        // item binds under its own name.
                        let (item_name, bind_name) = match item {
                            crate::ast::UseItem::Specific(n) => (n, n),
                            crate::ast::UseItem::Aliased { name, alias } => (name, alias),
                            crate::ast::UseItem::Wildcard => continue,
                        };
                        // A name the module declares (or re-exports) as a
                        // meta fn has no runtime value: the `@` sites that
                        // use it were expanded before this program ran.
                        // The import is satisfied by having happened.
                        if self.get_module_export(module, item_name).is_none()
                            && module_declares_macro(module, item_name)
                        {
                            continue;
                        }
                        if self.bound_by_program(bind_name) {
                            return Err(InterpreterError::RuntimeError {
                                message: format!(
                                    "importing `{item}` would replace `{bind}`, which this program \
already binds — an import never replaces a program's own name. Alias the import \
(`{item_name} as other_name`) or rename the binding",
                                    item = match item {
                                        crate::ast::UseItem::Aliased { name, alias } =>
                                            format!("{name} as {alias}"),
                                        _ => item_name.clone(),
                                    },
                                    bind = bind_name,
                                ),
                            });
                        }
                        {
                            match self.get_module_export(module, item_name) {
                                Some(value) => {
                                    // Importing an enum type name also brings its
                                    // variant constructors into scope, so the ADT is
                                    // usable for construction (`Text(..)`) and not
                                    // only as a type reference. Variants are bare
                                    // names with no qualified form to reach otherwise.
                                    if let Value::TypeInfo(info) = &value
                                        && let crate::ast::TypeDefinition::Enum { variants } =
                                            &info.definition
                                    {
                                        for variant in variants {
                                            if let Some(ctor) =
                                                self.get_module_export(module, &variant.name)
                                            {
                                                self.define_imported(variant.name.clone(), ctor);
                                            }
                                        }
                                    }
                                    self.define_imported(bind_name.clone(), value);
                                    crate::log::get_logger().debug(
                                        "interpreter",
                                        &format!("Imported {} from module", item_name),
                                    );
                                }
                                _ => {
                                    // A missing function, with near-miss suggestions
                                    let mut available_functions = Vec::new();
                                    let current_file = self.current_module_path.clone();

                                    // Collect available functions from the module
                                    if let Value::Struct { fields, .. } = module {
                                        available_functions.extend(fields.keys().cloned());
                                    }

                                    // Generate suggestions for the missing function
                                    let suggestions = self
                                        .error_formatter
                                        .generate_suggestions(item_name, &available_functions);

                                    // the module imported from, as the `use`
                                    // names it: the importing file is the
                                    // report's place (OL-267)
                                    let module_path = module_name.to_string();

                                    return Err(InterpreterError::FunctionNotFoundInModule {
                                        function_name: item_name.clone(),
                                        module_path,
                                        available_functions,
                                        suggestions,
                                        file_path: current_file,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            None => {
                // This shouldn't happen with the new system, but handle gracefully
                return Err(InterpreterError::RuntimeError {
                    message: "Wildcard imports not supported in new module system".to_string(),
                });
            }
        }
        Ok(())
    }

    /// Clear the module cache.
    pub fn clear_module_cache(&mut self) {
        Arc::make_mut(&mut self.module_cache).clear();
        self.dependency_tracker = Arc::new(ModuleDependencyTracker::new());
        self.cache_statistics = CacheStatistics::default();
        crate::log::get_logger().debug("interpreter", "module cache cleared");
    }

    /// Estimated memory held by the module cache.
    fn calculate_total_cache_memory(&self) -> usize {
        self.module_cache
            .values()
            .map(|entry| entry.memory_size)
            .sum()
    }

    /// Evict the least valuable entries once the cache passes its limits.
    pub fn perform_intelligent_cache_cleanup(
        &mut self,
    ) -> Result<CacheCleanupStats, InterpreterError> {
        let mut cleanup_stats = CacheCleanupStats::default();
        let start_time = Instant::now();

        // Get cache size limits
        let max_memory_mb = self.smart_cache_config.max_cache_size_mb;
        let max_entries = self.smart_cache_config.max_cache_entries;
        let current_memory = self.calculate_total_cache_memory();
        let current_entries = self.module_cache.len();

        if current_memory > max_memory_mb * 1024 * 1024 || current_entries > max_entries {
            // Collect entries with their scores for sorting
            let mut entries_with_scores: Vec<_> = self
                .module_cache
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        self.calculate_cache_priority_score(v),
                        v.memory_size,
                    )
                })
                .collect();
            entries_with_scores
                .sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

            // Remove least important entries
            let target_entries = max_entries * 80 / 100; // Keep 80% of max
            let entries_to_remove = current_entries.saturating_sub(target_entries);

            for (module_path, _score, memory_size) in
                entries_with_scores.iter().take(entries_to_remove)
            {
                cleanup_stats.bytes_freed += memory_size;
                cleanup_stats.files_removed += 1;
                Arc::make_mut(&mut self.module_cache).remove(module_path);
            }
        }

        cleanup_stats.cleanup_time = start_time.elapsed();
        self.cache_statistics.cleanup_operations += 1;

        Ok(cleanup_stats)
    }

    /// How much an entry is worth keeping (higher keeps it longer).
    fn calculate_cache_priority_score(&self, entry: &ModuleCacheEntry) -> f64 {
        let _now = system_now();
        let hours_since_access = entry
            .last_accessed
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_secs() as f64
            / 3600.0;

        let recency_score = 1.0 / (1.0 + hours_since_access);
        let frequency_score = (entry.access_count as f64).ln();
        let compilation_cost_score = entry.compilation_time.as_millis() as f64 / 1000.0;

        // Combine scores: recent + frequent + expensive to compile = higher priority
        recency_score * 0.4 + frequency_score * 0.4 + compilation_cost_score * 0.2
    }

    /// Get modules that depend on a given module
    pub fn get_module_dependents(&self, module_path: &str) -> Vec<String> {
        self.dependency_tracker
            .dependents
            .get(module_path)
            .cloned()
            .unwrap_or_default()
    }

    /// Check if a module dependency would create a circular dependency
    pub fn would_create_circular_dependency(&self, from: &str, to: &str) -> bool {
        self.dependency_tracker.check_circular_dependency(from, to)
    }

    /// Get all modules in the dependency chain for a given module
    pub fn get_dependency_chain(&self, module_path: &str) -> Vec<String> {
        let mut chain = Vec::new();
        let mut visited = HashSet::new();
        self.collect_dependency_chain(module_path, &mut chain, &mut visited);
        chain
    }

    /// Recursively collect dependency chain
    fn collect_dependency_chain(
        &self,
        module_path: &str,
        chain: &mut Vec<String>,
        visited: &mut HashSet<String>,
    ) {
        if visited.contains(module_path) {
            return;
        }

        visited.insert(module_path.to_string());

        if let Some(dependencies) = self.dependency_tracker.dependencies.get(module_path) {
            for dep in dependencies {
                self.collect_dependency_chain(dep, chain, visited);
                if !chain.contains(dep) {
                    chain.push(dep.clone());
                }
            }
        }
    }

    /// Invalidate a module and all its dependents from cache
    pub fn invalidate_module(&mut self, module_path: &str) {
        let dependents = self.get_module_dependents(module_path);

        // Remove the module from cache
        Arc::make_mut(&mut self.module_cache).remove(module_path);
        crate::log::get_logger().debug(
            "interpreter",
            &format!("Invalidated module: {}", module_path),
        );

        // Recursively invalidate dependents
        for dependent in dependents {
            self.invalidate_module(&dependent);
        }
    }

    /// Check if a module is cached
    pub fn is_module_cached(&self, module_path: &str) -> bool {
        self.module_cache.contains_key(module_path)
    }

    /// Get module cache statistics
    pub fn get_module_cache_stats(&self) -> (usize, usize, usize) {
        let cached_modules = self.module_cache.len();
        let total_dependencies = self
            .dependency_tracker
            .dependencies
            .values()
            .map(|v| v.len())
            .sum();
        let total_dependents = self
            .dependency_tracker
            .dependents
            .values()
            .map(|v| v.len())
            .sum();

        (cached_modules, total_dependencies, total_dependents)
    }

    /// Export module dependency information for debugging
    pub fn export_dependency_graph(&self) -> HashMap<String, Vec<String>> {
        self.dependency_tracker.dependencies.clone()
    }

    /// Whether a `use` of `module_path` finds a module, as the run would
    /// look for it from the current file, without loading it: `olang
    /// check`'s question (OL-354). The error is the run's own first line
    /// (`Cannot find module 'lib.nothere'`, or why a declared dependency
    /// did not resolve).
    pub fn resolve_use(&mut self, module_path: &str) -> Result<(), String> {
        self.resolve_use_file(module_path).map(|_| ())
    }

    /// The file a `use` of `module_path` loads, as `resolve_use` finds it
    /// (an embedded or stdlib module answers its virtual path).
    pub fn resolve_use_file(&mut self, module_path: &str) -> Result<std::path::PathBuf, String> {
        self.resolve_module_path(module_path).map_err(|e| {
            // the run's own words, as its error formatter says them
            let text = super::errors::IntuitiveErrorFormatter::default().format_error(&e);
            let first = text
                .lines()
                .map(|l| l.trim())
                .find(|l| !l.is_empty())
                .unwrap_or("")
                .to_string();
            first.strip_prefix("Error: ").unwrap_or(&first).to_string()
        })
    }

    /// Load a module from the file system or standard library
    pub(crate) fn load_module_from_file(
        &mut self,
        module_path: &str,
    ) -> Result<Value, InterpreterError> {
        // Resolve first: the cache and the loading stack are keyed by the
        // resolved file, never by the dotted name. Two packages may each
        // have a `lib.state` — keyed by name, the second importer received
        // the first package's module, and a dependency's internal imports
        // worked only when its index.ol happened to cache the name first.
        let file_path = self.resolve_module_path(module_path)?;
        self.load_module_resolved(file_path, module_path)
    }

    /// A module from a file named by its path (`runtime.load_module`):
    /// loaded afresh — every module cached from its folder forgotten
    /// first, so an edited plugin is read again, its own imports too.
    ///
    /// A reload that fails puts back what it forgot: the module before
    /// it runs on, and its functions — whose frames read their module's
    /// scope by its file — keep their imports (they lost every one, and
    /// raised `Undefined variable` on the interpreter tier).
    pub fn load_module_at(&mut self, file: &std::path::Path) -> Result<Value, InterpreterError> {
        let dir = file.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        self.add_project_dependencies(&dir);
        let forgotten = self.take_modules_under(&dir);
        let name = file.to_string_lossy().to_string();
        let loaded = self.load_module_resolved(file.to_path_buf(), &name);
        if loaded.is_err() {
            let (cache, scopes, names) = forgotten;
            for (k, e) in cache {
                Arc::make_mut(&mut self.module_cache).insert(k, e);
            }
            for (k, sc) in scopes {
                self.module_scopes.insert(k, sc);
            }
            for (k, f) in names {
                Arc::make_mut(&mut self.module_name_index).insert(k, f);
            }
        }
        loaded
    }

    /// Forget every cached module whose file is under `dir`.
    pub fn forget_modules_under(&mut self, dir: &std::path::Path) {
        let _ = self.take_modules_under(dir);
    }

    /// `forget_modules_under`, answering what it forgot: the cache's
    /// entries, the modules' scopes and the names that led to them.
    #[allow(clippy::type_complexity)]
    fn take_modules_under(
        &mut self,
        dir: &std::path::Path,
    ) -> (
        Vec<(String, ModuleCacheEntry)>,
        Vec<(String, Arc<im::HashMap<String, Value>>)>,
        Vec<(String, std::path::PathBuf)>,
    ) {
        let keys: Vec<String> = self
            .module_cache
            .iter()
            .filter(|(k, e)| {
                std::path::Path::new(k.as_str()).starts_with(dir)
                    || e.file_path.as_ref().is_some_and(|f| f.starts_with(dir))
            })
            .map(|(k, _)| k.clone())
            .collect();
        let mut cache = Vec::new();
        let mut scopes = Vec::new();
        for k in keys {
            if let Some(e) = Arc::make_mut(&mut self.module_cache).remove(&k) {
                cache.push((k.clone(), e));
            }
            if let Some(sc) = self.module_scopes.remove(&k) {
                scopes.push((k, sc));
            }
        }
        let names: Vec<(String, std::path::PathBuf)> = self
            .module_name_index
            .iter()
            .filter(|(_, f)| f.starts_with(dir))
            .map(|(k, f)| (k.clone(), f.clone()))
            .collect();
        Arc::make_mut(&mut self.module_name_index).retain(|_, f| !f.starts_with(dir));
        (cache, scopes, names)
    }

    fn load_module_resolved(
        &mut self,
        file_path: std::path::PathBuf,
        module_path: &str,
    ) -> Result<Value, InterpreterError> {
        let file_path_str = file_path.to_string_lossy().to_string();
        // its compiled functions, read ahead while it loads
        crate::compile_cache::prefetch(Some(&file_path_str));
        // What this load leaves on the heap is the program's, not its
        // values' (`runtime.memory()`).
        let _load = crate::memory::load_scope();
        let _frame =
            crate::profile::frame_guard(|| format!("use {module_path}"), Some(&file_path_str));
        Arc::make_mut(&mut self.module_name_index)
            .entry(module_path.to_string())
            .or_insert_with(|| file_path.clone());

        // Refuse an import cycle before loading anything
        if self.module_loading_stack.contains(&file_path_str) {
            // Build cycle path for clear error message
            let cycle_start = self
                .module_loading_stack
                .iter()
                .position(|m| *m == file_path_str)
                .unwrap_or(0);
            let mut cycle_path = self.module_loading_stack[cycle_start..].to_vec();
            cycle_path.push(file_path_str.clone());

            return Err(InterpreterError::CircularDependencyDetected {
                cycle_path: cycle_path.join(" → "),
            });
        }

        // Check cache first. A `Unit` entry is a placeholder — the entry
        // file's directory marker or a module mid-load — not a module.
        if let Ok(Some(cached)) = self.get_cached_module(&file_path_str)
            && !matches!(cached.module, Value::Unit)
        {
            return Ok(cached.module);
        }

        // Handle standard library modules
        if file_path.to_string_lossy().starts_with("__stdlib__/") {
            let stdlib_name = file_path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| InterpreterError::RuntimeError {
                    message: format!("Invalid stdlib module path: {}", file_path.display()),
                })?;

            let stdlib = crate::stdlib::get_stdlib();
            if let Some(module) = stdlib.get(stdlib_name) {
                // Cache the stdlib module
                self.cache_module(file_path_str, module.clone(), None, Vec::new())?;
                return Ok(module.clone());
            } else {
                return Err(InterpreterError::RuntimeError {
                    message: format!("Standard library module '{}' not found", stdlib_name),
                });
            }
        }

        // Load time, kept with the cache entry
        let start_time = Instant::now();
        // The start's trace counts the outermost load (its imports in it)
        let _boot = self
            .module_loading_stack
            .is_empty()
            .then(|| crate::boot_trace::Span::start(crate::boot_trace::Counter::ModuleLoad));

        // The module source is either an embedded olang builtin (compiled into
        // the binary) or a file on disk. Embedded packages come from a
        // process-wide parsed-AST cache — their source never changes, so the
        // cold-start parse is paid once per process rather than once per
        // `use` in every fresh interpreter (each CLI run, each test file,
        // each playground run). On-disk files are read and parsed as usual.
        let embedded_name = file_path
            .to_string_lossy()
            .strip_prefix("__embedded__/")
            .map(|s| s.to_string());

        let mut declared_macros: Vec<String> = Vec::new();
        let mut file_read: Option<FileRead> = None;
        let program = if let Some(name) = &embedded_name {
            crate::boot_trace::add(crate::boot_trace::Counter::Embedded, 0);
            match crate::stdlib::embedded::parsed(name).map_err(|e| {
                InterpreterError::RuntimeError {
                    message: format!("Failed to parse module {}:\n{}", file_path.display(), e),
                }
            })? {
                Some(cached) => (*cached).clone(),
                None => {
                    return Err(InterpreterError::RuntimeError {
                        message: format!("Embedded module '{}' not found", name),
                    });
                }
            }
        } else {
            // A built application carries its modules (crate::vfs).
            // The file's stamp before it is read: an edit after the read
            // moves it, and the next `use` hashes the file again.
            let meta = std::fs::metadata(&file_path).ok();
            let stamp = (
                meta.as_ref().and_then(|m| m.modified().ok()),
                meta.as_ref().map(|m| m.len()),
            );
            let content = crate::vfs::read_to_string(&file_path).map_err(|e| {
                InterpreterError::RuntimeError {
                    message: format!("Failed to read module file {}: {}", file_path.display(), e),
                }
            })?;
            // The module's macro names, before expansion strips them: a
            // `use m { when }` that names a meta fn is satisfied at
            // expansion time, so the runtime import of that name is not a
            // miss (see `bind_module_imports`).
            declared_macros = macro_names_in(&content);
            file_read = Some(FileRead {
                hash: format!("{:x}", sha2::Sha256::digest(content.as_bytes())),
                modified: stamp.0,
                len: stamp.1,
            });
            // Expansion resolves the module's own imports from its
            // directory (and its package root), not the working directory.
            // A module this build parsed before, unchanged, is read back
            // (crate::parse_cache); else parsed, and kept for next time.
            let read = crate::boot_trace::Span::start(crate::boot_trace::Counter::CacheRead);
            match crate::parse_cache::load(&file_path, &content) {
                Some(program) => program,
                None => {
                    read.cancel();
                    let parse = crate::boot_trace::Span::start(crate::boot_trace::Counter::Parsed);
                    let (program, plain) = crate::parser::Parser::new()
                        .parse_module(&content, file_path.parent())
                        .map_err(|e| InterpreterError::RuntimeError {
                            message: format!(
                                "Failed to parse module {}:\n{}",
                                file_path.display(),
                                e
                            ),
                        })?;
                    drop(parse);
                    // kept only when no macro made it (an expansion reads
                    // other files): the tree is then the text's alone
                    if plain {
                        let _store =
                            crate::boot_trace::Span::start(crate::boot_trace::Counter::CacheStored);
                        crate::parse_cache::store(&file_path, &content, &program);
                    }
                    program
                }
            }
        };

        let mut module_env = Environment::new();
        module_env.variables = self.prelude();

        // Mark the module as loading, to catch a cycle
        self.module_loading_stack.push(file_path_str.clone());
        let stack_size_before = self.module_loading_stack.len();

        // Save current environment and module path
        let saved_env = std::mem::replace(&mut self.environment, module_env);
        let saved_imported = std::mem::take(&mut self.imported);
        let saved_module_path = self.current_module_path.clone();
        // The importer's functions declared on first use are its own: the
        // module's code never reaches them.
        let saved_pending = std::mem::take(&mut self.pending_top_level);
        let saved_early = std::mem::take(&mut self.declared_early);

        // Set current module path to the FULL file path (not just module name)
        // This allows nested imports to resolve relative to this file's directory
        self.current_module_path = Some(file_path_str.clone());

        // Pre-cache a placeholder entry so nested imports can find this module's directory
        // The full module value will be added after the module is fully loaded
        let (content_hash, last_modified, file_len) = match &file_read {
            Some(r) => (r.hash.clone(), r.modified, r.len),
            None => {
                let content_hash = if file_path.exists() {
                    self.calculate_file_hash(&file_path).unwrap_or_default()
                } else {
                    String::new()
                };
                let meta = file_path.metadata().ok();
                (
                    content_hash,
                    meta.as_ref().and_then(|m| m.modified().ok()),
                    meta.as_ref().map(|m| m.len()),
                )
            }
        };
        let placeholder_entry = ModuleCacheEntry {
            module: Value::Unit, // Placeholder until full load
            file_path: Some(file_path.clone()),
            last_modified,
            file_len,
            dependencies: vec![],
            content_hash,
            compilation_time: std::time::Duration::default(),
            access_count: 0,
            last_accessed: system_now(),
            cache_generation: 0,
            memory_size: 0,
        };
        Arc::make_mut(&mut self.module_cache).insert(file_path_str.clone(), placeholder_entry);

        // Execute the module and collect exports. A closure, not a block: a
        // `?` or `return` inside stops the module, not this function, so
        // the importer's environment is always given back below (a failed
        // load once left the importer inside the failed module's scope).
        #[allow(clippy::redundant_closure_call)]
        let result = (|| -> Result<Value, InterpreterError> {
            let mut exports = crate::ast::ValueMap::default();
            let mut dependencies = Vec::new();

            // Names that arrived via `share use` re-export: their
            // closures belong to their OWN module's scope and must not
            // be re-closed over this one (which cannot see the source
            // module's private helpers).
            let mut reexported: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            // A function declared twice in the file is refused, as in a
            // program file (`scoping::duplicate_functions`).
            if let Some(dup) = crate::scoping::duplicate_functions(&program.statements).first() {
                Arc::make_mut(&mut self.module_cache).remove(&file_path_str);
                return Err(InterpreterError::RuntimeError {
                    message: format!("{}:{}: {}", file_path_str, dup.line, dup.message),
                });
            }
            // Aliases are usable above their declaration in a module too.
            self.register_type_aliases(&program.statements);
            // A module's test blocks run after every declaration of the
            // file has been made, not in statement order: a test above the
            // function it calls (imported under `olang test`, where the
            // module's tests run at load) would otherwise meet a name the
            // module has not declared yet.
            let mut deferred_tests: Vec<crate::ast::Statement> = Vec::new();
            // Process all statements in the module
            for statement in &program.statements {
                // Coverage: a module's top-level statements execute right
                // here, at load. Record each one under the module's own path
                // (set just above) — the share/use dispatch below unwraps
                // past the `Located` hook that normally does this, so without
                // this a loaded module's declaration lines would read as
                // never-run even though loading executed them.
                if self.coverage.is_some()
                    && let crate::ast::Statement::Located { line, .. } = statement
                {
                    let owner = self.current_module_path.clone();
                    if let (Some(cov), Some(owner)) = (self.coverage.as_mut(), owner) {
                        cov.entry(owner).or_default().insert(*line);
                    }
                }
                match statement.unwrapped() {
                    crate::ast::Statement::TestDecl(_) => {
                        deferred_tests.push(statement.clone());
                    }
                    crate::ast::Statement::ShareDecl(share_decl) => {
                        match share_decl {
                            ShareDecl::Function(func_decl) => {
                                let value = self.eval_function_decl(func_decl.clone())?;
                                exports.insert(func_decl.name.clone(), value);
                            }
                            ShareDecl::Let(let_decl) => {
                                let value = self.eval_let_decl(let_decl)?;
                                if let Pattern::Identifier(name) = &let_decl.pattern {
                                    exports.insert(name.clone(), value);
                                }
                            }
                            ShareDecl::Type(type_decl) => {
                                self.eval_type_decl(type_decl.clone())?;
                                // Export type information as a special Type value
                                let type_info = Value::type_info(
                                    type_decl.name.clone(),
                                    type_decl.definition.clone(),
                                );
                                exports.insert(type_decl.name.clone(), type_info);

                                // For an enum, also export each variant
                                // constructor. `eval_type_decl` bound them into
                                // the module environment; exporting them lets an
                                // importer *construct* a shared ADT (`Text("x")`),
                                // not just pattern-match it. Patterns use bare
                                // names and never needed the import, but there is
                                // no qualified `Type::Variant` syntax, so the bare
                                // constructor must cross the module boundary.
                                if let crate::ast::TypeDefinition::Enum { variants } =
                                    &type_decl.definition
                                {
                                    for variant in variants {
                                        if let Some(ctor) = self.environment.get(&variant.name) {
                                            exports.insert(variant.name.clone(), ctor);
                                        }
                                    }
                                }
                            }
                            // Traits/impls register globally (not as exports);
                            // loading this module is enough to make them apply.
                            ShareDecl::Trait(trait_decl) => {
                                self.eval_trait_decl(trait_decl.clone())?;
                            }
                            ShareDecl::Impl(impl_decl) => {
                                self.eval_impl_decl(impl_decl.clone())?;
                            }
                            ShareDecl::Use(use_decl) => {
                                // Handle transitive sharing: re-export items from another module
                                let dep_module_path = use_decl.path.join(".");
                                let module = self.load_module_from_file(&dep_module_path)?;

                                // Re-export the specified items
                                for item in &use_decl.items {
                                    match item {
                                        crate::ast::UseItem::Specific(name) => {
                                            if let Some(value) =
                                                self.get_module_export(&module, name)
                                            {
                                                exports.insert(name.clone(), value);
                                                reexported.insert(name.clone());
                                            } else if module_declares_macro(&module, name) {
                                                // A re-exported macro: this
                                                // module's front door offers
                                                // it too.
                                                declared_macros.push(name.clone());
                                            }
                                        }
                                        crate::ast::UseItem::Aliased { name, alias } => {
                                            if let Some(value) =
                                                self.get_module_export(&module, name)
                                            {
                                                exports.insert(alias.clone(), value);
                                                reexported.insert(alias.clone());
                                            }
                                        }
                                        crate::ast::UseItem::Wildcard => {
                                            // For wildcard re-exports, import all exports from the module
                                            if let Value::Struct { fields, .. } = &module {
                                                for (name, value) in fields.iter() {
                                                    exports.insert(name.clone(), value.clone());
                                                    reexported.insert(name.clone());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    crate::ast::Statement::UseDecl(use_decl) => {
                        dependencies.push(use_decl.path.join("."));
                        self.eval_statement(&crate::ast::Statement::UseDecl(use_decl.clone()))?;
                    }
                    _ => {
                        self.eval_statement(statement)?;
                    }
                }
            }

            // Create module struct
            // Re-close every exported function over the *complete* module
            // environment. A function's closure is snapshotted when it is
            // declared, so a shared function that calls a private helper
            // declared later in the file wouldn't otherwise see it. After the
            // whole module has run, module_env holds every binding (shared and
            // private); rebinding exported functions' closures to it gives them
            // full visibility of their siblings — matching how top-level
            // functions in a single file can call one another regardless of
            // order.
            self.close_fn_run();
            let module_scope = self.environment.flat_snapshot();
            // The complete table is also how a frame of this file resolves
            // a sibling its closure predates (a private helper declared
            // later, a nested fn's forward reference), on any thread.
            let scope_table = Arc::new(module_scope.clone());
            self.module_scopes
                .insert(file_path_str.clone(), scope_table.clone());
            if let Some(tier) = self.bytecode_tier.as_mut() {
                tier.note_module_scope(file_path_str.clone(), scope_table);
            }
            // One `Arc` for every export, not one per function.
            let shared_scope = Arc::new(module_scope.clone());
            for (name, value) in exports.iter_mut() {
                if reexported.contains(name) {
                    // A `share use` re-export keeps the closure its own
                    // module gave it — re-closing it here would strip
                    // access to that module's private helpers.
                    continue;
                }
                if let Value::Function(func) = value {
                    Arc::make_mut(func).closure = shared_scope.clone();
                }
            }
            // The tier recorded each of these functions at declaration,
            // BEFORE this re-closing — with a closure that lacks any
            // sibling declared later in the file. Re-note them so
            // bare-name resolution through the VM (the bridge, escaped
            // lambda forms) carries the same sibling-complete closure
            // the interpreter resolves through. Without this, a
            // VM-executed path that falls back to the recorded value
            // hits "Undefined variable" on exactly the mutual
            // references the re-closing exists to serve.
            // The module's test blocks, with every declaration in place.
            for test in &deferred_tests {
                self.eval_statement(test)?;
            }
            if let Some(tier) = self.bytecode_tier.as_mut() {
                for (name, value) in exports.iter() {
                    if let Value::Function(func) = value {
                        tier.note_function(name.clone(), func.clone());
                    }
                }
            }

            if !declared_macros.is_empty() {
                declared_macros.sort();
                declared_macros.dedup();
                exports.insert(
                    "__macros__".to_string(),
                    Value::List(std::sync::Arc::from(
                        declared_macros
                            .into_iter()
                            .map(|n| Value::String(std::sync::Arc::new(n)))
                            .collect::<Vec<_>>(),
                    )),
                );
            }
            let module = Value::Struct {
                type_name: "Module".into(),
                fields: std::sync::Arc::new(exports).into(),
            };

            // Cache the module
            let compilation_time = start_time.elapsed();
            self.cache_module_with_options(
                file_path_str,
                module.clone(),
                Some(file_path),
                dependencies,
                // the tree is not kept (it was cloned whole only to be
                // counted for a size estimate)
                None,
                None, // Analysis cache can be added later
                compilation_time,
                file_read,
            )?;

            Ok(module)
        })();

        // Restore original environment and module path
        self.environment = saved_env;
        self.imported = saved_imported;
        self.current_module_path = saved_module_path;
        self.pending_top_level = saved_pending;
        self.declared_early = saved_early;

        // Pop the loading stack, removing only the module this call added
        if self.module_loading_stack.len() >= stack_size_before {
            self.module_loading_stack.truncate(stack_size_before - 1);
        }

        result
    }

    /// Resolve module path to actual file path using dependency-free discovery
    ///
    /// Discovery rules:
    /// 1. Relative to current file - `use sibling_file { function }`
    /// 2. Relative to project root - `use utils.helpers { function }`
    /// 3. Standard library - `use std.io { println }` (built-in)
    /// 4. Current directory first - Always check same folder first
    ///
    /// The file a `use` names, its path normalized: a module reached as
    /// `app/../dep/lib/x.ol` through one import and `dep/lib/x.ol` through
    /// another is one module, loaded once. (Keyed by the spelling, a
    /// dependency's files loaded twice — two copies of every function,
    /// whose same names then made the bytecode tier resolve them through
    /// closures that lacked later siblings.)
    pub(crate) fn resolve_module_path(
        &mut self,
        module_path: &str,
    ) -> Result<std::path::PathBuf, InterpreterError> {
        self.resolve_module_path_as_spelled(module_path)
            .map(|p| crate::vfs::normalize(&p))
    }

    fn resolve_module_path_as_spelled(
        &mut self,
        module_path: &str,
    ) -> Result<std::path::PathBuf, InterpreterError> {
        let debug_config = self.module_debug_config.clone();
        let _start_time = if debug_config.show_resolution_timing {
            Some(Instant::now())
        } else {
            None
        };

        // Embedded olang-source stdlib modules (builtin packages compiled
        // into the binary) resolve to a special path handled below.
        if crate::stdlib::embedded::is_embedded(module_path) {
            if crate::boot_trace::on() {
                crate::boot_trace::mark(&format!("use {}: built into olang", module_path));
            }
            return Ok(std::path::PathBuf::from(format!(
                "__embedded__/{}",
                module_path
            )));
        }

        // Package dependencies win first: `use foo.bar` where `foo` is a
        // declared dependency resolves inside that dependency's directory.
        //
        // When the head names a known dependency, its failure is *final* —
        // propagate it instead of falling through to the generic search.
        // Falling through replaced a precise diagnosis ("that package has
        // no root module; here is what it does export") with "Module 'foo'
        // not found", which sent readers looking for the wrong problem.
        let head = module_path.split('.').next().unwrap_or("");
        if let Some(reason) = self.missing_dependencies.get(head) {
            return Err(InterpreterError::RuntimeError {
                message: format!(
                    "dependency '{}' is declared in olang.toml but could not be resolved: {}",
                    head, reason
                ),
            });
        }
        let head_is_dependency = self.dependency_map.contains_key(head);
        match self.discover_module_dependency(module_path) {
            Ok(path) => {
                if crate::boot_trace::on() {
                    crate::boot_trace::mark(&format!(
                        "use {}: {} (a dependency)",
                        module_path,
                        path.display()
                    ));
                }
                return Ok(path);
            }
            Err(e) if head_is_dependency => return Err(e),
            Err(_) => {}
        }

        // Try discovery algorithms in order of priority
        if let Ok(path) = self.discover_module_same_directory(module_path) {
            if crate::boot_trace::on() {
                crate::boot_trace::mark(&format!(
                    "use {}: {} (beside the importing file)",
                    module_path,
                    path.display()
                ));
            }
            return Ok(path);
        }

        // The loading module's own package comes before the entry project:
        // a dependency's `lib/view.ol` doing `use lib.state` means the
        // dependency's lib/state.ol, whatever the consumer keeps in its
        // own lib/. (For the entry project's files this is the project
        // root, checked again below from the working directory.)
        if let Some(root) = self.current_package_root()
            && let Ok(path) = self.try_resolve_in_directory(&root, module_path)
        {
            if crate::boot_trace::on() {
                crate::boot_trace::mark(&format!(
                    "use {}: {} (the importing module's package)",
                    module_path,
                    path.display()
                ));
            }
            return Ok(path);
        }

        // A dependency's `use` resolves inside its own package and its
        // declared dependencies, never the program's project root: a file
        // found there lives in the app's folder and would run with the
        // app's grant, so a dependency held to `proc = false` (or one with
        // `fs` write that drops a module beside the program) would get
        // every capability back (OL-618).
        if !self.importing_from_a_dependency()
            && let Ok(path) = self.discover_module_project_root(module_path)
        {
            if crate::boot_trace::on() {
                crate::boot_trace::mark(&format!(
                    "use {}: {} (the project)",
                    module_path,
                    path.display()
                ));
            }
            return Ok(path);
        }

        if let Ok(path) = self.discover_module_stdlib(module_path) {
            if crate::boot_trace::on() {
                crate::boot_trace::mark(&format!(
                    "use {}: {} (the standard library)",
                    module_path,
                    path.display()
                ));
            }
            return Ok(path);
        }

        // The error lists where the module was looked for
        self.create_module_not_found_error(module_path, &debug_config)
    }

    /// Dependencies the manifest declares that did not resolve, with the
    /// reason each failed. A `use` of one names the package and the
    /// reason instead of "Cannot find module".
    pub fn set_missing_dependencies(&mut self, missing: HashMap<String, String>) {
        self.missing_dependencies = missing;
    }

    pub fn set_dependency_map(&mut self, map: HashMap<String, std::path::PathBuf>) {
        crate::vfs::note_package_roots(&map);
        self.dependency_map = map;
        if let Some(tier) = self.bytecode_tier.as_mut() {
            tier.set_dependency_map(self.dependency_map.clone());
        }
    }

    /// The dependencies of the project holding `dir` (its nearest
    /// `olang.toml`), added where the map has no package of that name: a
    /// module loaded from another project (`runtime.load_module`: an editor's
    /// canvas running an app) finds its own packages, `use toad` the
    /// project's own `toad` package rather than the standard module of that name.
    pub fn add_project_dependencies(&mut self, dir: &std::path::Path) {
        let Some(root) = crate::pkg::manifest::Manifest::find_root(dir) else {
            return;
        };
        let opts = crate::pkg::InstallOptions {
            registry: std::env::var("OLANG_REGISTRY")
                .ok()
                .map(std::path::PathBuf::from),
            ..Default::default()
        };
        let (map, _missing) = crate::pkg::install_lenient(&root, &opts);
        let fresh: HashMap<String, std::path::PathBuf> = map
            .into_iter()
            .filter(|(k, _)| !self.dependency_map.contains_key(k))
            .collect();
        if !fresh.is_empty() {
            self.add_to_dependency_map(fresh);
        }
    }

    /// Merge entries into the dependency map without clearing existing ones,
    /// so several packages can be made available by path (e.g. `:pkg load`).
    pub fn add_to_dependency_map(&mut self, map: HashMap<String, std::path::PathBuf>) {
        crate::vfs::note_package_roots(&map);
        self.dependency_map.extend(map);
        if let Some(tier) = self.bytecode_tier.as_mut() {
            tier.set_dependency_map(self.dependency_map.clone());
        }
    }

    /// If the first segment of the module path is a declared dependency,
    /// resolve the remaining path inside that dependency's directory. A bare
    /// Dotted module paths a package actually offers, one level deep:
    /// top-level `.ol` files (excluding `main.ol`, which is an entry point,
    /// not an import) and `dir/file` for each subdirectory. Used to turn
    /// "not found" into a list of what *is* there.
    pub fn importable_modules(root: &std::path::Path) -> Vec<String> {
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(root) else {
            return out;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = entry.file_name().to_str().map(|s| s.to_string()) else {
                continue;
            };
            if path.is_file() && name.ends_with(".ol") && name != "main.ol" {
                out.push(name.trim_end_matches(".ol").to_string());
            } else if path.is_dir()
                && !name.starts_with('.')
                && name != "target"
                && let Ok(inner) = std::fs::read_dir(&path)
            {
                for sub in inner.flatten() {
                    if let Some(sub_name) = sub.file_name().to_str()
                        && sub_name.ends_with(".ol")
                        && sub.path().is_file()
                    {
                        out.push(format!("{}.{}", name, sub_name.trim_end_matches(".ol")));
                    }
                }
            }
        }
        out.sort();
        out
    }

    /// `use foo` resolves to the dependency's package root (its index.ol,
    /// mod.ol, or foo.ol).
    pub(crate) fn discover_module_dependency(
        &mut self,
        module_path: &str,
    ) -> Result<std::path::PathBuf, InterpreterError> {
        let mut parts = module_path.split('.');
        let head = parts.next().unwrap_or("");
        let dep_dir = self.dependency_map.get(head).cloned().ok_or_else(|| {
            InterpreterError::RuntimeError {
                message: format!("'{}' is not a dependency", head),
            }
        })?;

        let rest: Vec<&str> = parts.collect();
        // A package's internals are its own: from outside it, only its
        // root module and the modules its `[package] public` lists resolve.
        if !rest.is_empty() {
            let module = rest.join(".");
            if !self.importer_is_inside(&dep_dir)
                && !crate::pkg::manifest::Manifest::load(&dep_dir)
                    .is_ok_and(|m| m.lists_public(&module))
            {
                return Err(InterpreterError::RuntimeError {
                    message: format!(
                        "'{module_path}' is internal to package '{head}': from outside a \
                         package only its root module (`use {head}`) and the modules its \
                         olang.toml lists in [package] public can be imported. Import what \
                         {head}'s index.ol re-exports (`use {head} {{ ... }}`), or, if \
                         '{module}' is meant to be public, add \"{module}\" to `public` \
                         under [package] in {}",
                        dep_dir.join("olang.toml").display()
                    ),
                });
            }
        }
        let mut candidates: Vec<std::path::PathBuf> = Vec::new();
        if rest.is_empty() {
            // `use foo` -> the package's public root
            candidates.push(dep_dir.join("index.ol"));
            candidates.push(dep_dir.join("mod.ol"));
            candidates.push(dep_dir.join(format!("{}.ol", head)));
            candidates.push(dep_dir.join("src").join("index.ol"));
        } else {
            // `use foo.bar.baz` -> foo/{bar/baz.ol, bar/baz/index.ol}
            let sub = rest.join("/");
            candidates.push(dep_dir.join(format!("{}.ol", sub)));
            candidates.push(dep_dir.join(&sub).join("index.ol"));
            candidates.push(dep_dir.join(&sub).join("mod.ol"));
            candidates.push(dep_dir.join("src").join(format!("{}.ol", sub)));
        }

        for candidate in candidates {
            if crate::vfs::exists(&candidate) {
                return Ok(candidate);
            }
        }
        // Name what the package *does* offer. The common case is an
        // application package — `main.ol` plus a `lib/` — which has no
        // public root module, so `use <pkg>` can never work and the reader
        // needs to be pointed at `use <pkg>.lib.<module>` instead.
        // what may be imported from here: everything from inside the
        // package, its public modules from outside
        let mut importable = Self::importable_modules(&dep_dir);
        if !self.importer_is_inside(&dep_dir) {
            let manifest = crate::pkg::manifest::Manifest::load(&dep_dir).ok();
            importable.retain(|m| manifest.as_ref().is_some_and(|mf| mf.lists_public(m)));
        }
        let mut message = if rest.is_empty() {
            format!(
                "package '{head}' has no root module: `use {head}` needs one of \
                 index.ol, mod.ol, {head}.ol, or src/index.ol at {}",
                dep_dir.display()
            )
        } else {
            format!(
                "module '{module_path}' not found in package '{head}' at {}",
                dep_dir.display()
            )
        };
        if !importable.is_empty() {
            message.push_str(&format!(
                ". Importable modules there: {}",
                importable
                    .iter()
                    .map(|m| format!("{head}.{m}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        Err(InterpreterError::RuntimeError { message })
    }

    /// Is the module doing the importing part of the package at `dep_dir`
    /// (its nearest package root is that one)? A package `use`s its own
    /// modules by its name freely: its tests and its entry do.
    fn importer_is_inside(&self, dep_dir: &std::path::Path) -> bool {
        let canon = |p: &std::path::Path| {
            std::fs::canonicalize(p).unwrap_or_else(|_| crate::vfs::normalize(p))
        };
        let dep = canon(dep_dir);
        let own = match self.current_package_root() {
            Some(root) => root,
            None => {
                // no module current (a REPL, a check of a folder): the
                // working directory's package
                let Ok(mut dir) = crate::clock::current_dir() else {
                    return false;
                };
                loop {
                    if crate::vfs::exists(&dir.join("olang.toml")) {
                        break dir;
                    }
                    if !dir.pop() {
                        return false;
                    }
                }
            }
        };
        canon(&own) == dep
    }

    /// 1. Check same directory as current file
    fn discover_module_same_directory(
        &mut self,
        module_path: &str,
    ) -> Result<std::path::PathBuf, InterpreterError> {
        // The current module path is the loading file's full path (set by
        // load_module_from_file and set_current_file); its directory is
        // the base. Stdlib and embedded modules have no directory.
        let current_file_dir = match self.current_module_path.as_deref() {
            Some(current) if !current.starts_with("__") => std::path::Path::new(current)
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .map(|d| d.to_path_buf()),
            _ => None,
        };
        let current_file_dir = match current_file_dir {
            Some(dir) => dir,
            None => crate::clock::current_dir().map_err(|e| InterpreterError::RuntimeError {
                message: format!("Failed to get current directory: {}", e),
            })?,
        };

        self.try_resolve_in_directory(&current_file_dir, module_path)
    }

    /// The root of the package the current module belongs to: the nearest
    /// ancestor directory holding an `olang.toml`, or the dependency root
    /// the file sits under. A module inside a dependency resolves its own
    /// `use lib.x` here — against its package, not the consuming project.
    /// None for stdlib/embedded modules and when no module is current.
    fn current_package_root(&self) -> Option<std::path::PathBuf> {
        let current = self.current_module_path.as_deref()?;
        if current.starts_with("__") {
            return None;
        }
        let dep_roots: Vec<std::path::PathBuf> = self
            .dependency_map
            .values()
            .map(|root| std::fs::canonicalize(root).unwrap_or_else(|_| root.clone()))
            .collect();
        let start = std::path::Path::new(current);
        let start = std::fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
        let mut dir = start.parent()?.to_path_buf();
        loop {
            if crate::vfs::exists(&dir.join("olang.toml")) || dep_roots.contains(&dir) {
                return Some(dir);
            }
            dir = dir.parent()?.to_path_buf();
        }
    }

    /// Whether the module doing the `use` lives inside a declared
    /// dependency's package (its real location under a dependency root).
    fn importing_from_a_dependency(&self) -> bool {
        let Some(current) = self.current_module_path.as_deref() else {
            return false;
        };
        if current.starts_with("__") {
            return false;
        }
        let start = std::path::Path::new(current);
        let start = std::fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
        self.dependency_map.values().any(|root| {
            let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
            start.starts_with(&root)
        })
    }

    /// 2. Check relative to project root
    fn discover_module_project_root(
        &self,
        module_path: &str,
    ) -> Result<std::path::PathBuf, InterpreterError> {
        let project_root = self.detect_project_root()?;
        self.try_resolve_in_directory(&project_root, module_path)
    }

    /// 3. Check standard library
    fn discover_module_stdlib(
        &self,
        module_path: &str,
    ) -> Result<std::path::PathBuf, InterpreterError> {
        let stdlib = crate::stdlib::get_stdlib();
        if stdlib.contains_key(module_path) {
            // A marker path that load_module_from_file recognises.
            return Ok(std::path::PathBuf::from(format!(
                "__stdlib__/{}",
                module_path
            )));
        }

        // Check for std.* prefix
        if let Some(stdlib_name) = module_path.strip_prefix("std.") {
            // Remove "std." prefix
            if stdlib.contains_key(stdlib_name) {
                return Ok(std::path::PathBuf::from(format!(
                    "__stdlib__/{}",
                    stdlib_name
                )));
            }
        }

        Err(InterpreterError::RuntimeError {
            message: format!("Not a standard library module: {}", module_path),
        })
    }

    /// Detect project root by looking for common project indicators
    fn detect_project_root(&self) -> Result<std::path::PathBuf, InterpreterError> {
        let current_dir =
            crate::clock::current_dir().map_err(|e| InterpreterError::RuntimeError {
                message: format!("Failed to get current directory: {}", e),
            })?;

        // Look for project indicators in current and parent directories
        let mut dir = current_dir;
        loop {
            // Check for common project files
            let indicators = vec![
                "Cargo.toml",       // Rust project
                "package.json",     // Node.js project
                "requirements.txt", // Python project
                "go.mod",           // Go project
                ".git",             // Git repository
                "olang.toml",       // a project manifest
                "main.ol",          // olang entry point
            ];

            for indicator in indicators {
                if crate::vfs::exists(&dir.join(indicator)) {
                    return Ok(dir);
                }
            }

            // Move to parent directory
            if let Some(parent) = dir.parent() {
                dir = parent.to_path_buf();
            } else {
                // Reached filesystem root, use original current directory
                return crate::clock::current_dir().map_err(|e| InterpreterError::RuntimeError {
                    message: format!("Failed to get current directory: {}", e),
                });
            }
        }
    }

    /// Try to resolve a module in a specific directory
    fn try_resolve_in_directory(
        &self,
        base_dir: &std::path::Path,
        module_path: &str,
    ) -> Result<std::path::PathBuf, InterpreterError> {
        // Handle dotted paths by splitting on . and joining with /
        let file_parts: Vec<String> = module_path.split('.').map(|s| s.to_string()).collect();
        let file_name = format!("{}.ol", file_parts.last().unwrap_or(&String::new()));
        let dir_path = if file_parts.len() > 1 {
            file_parts[..file_parts.len() - 1].join("/")
        } else {
            String::new()
        };

        // Generate candidates in order of preference
        let mut candidates = Vec::new();

        // Direct file path
        if !dir_path.is_empty() {
            let target_dir = base_dir.join(&dir_path);
            candidates.push(target_dir.join(&file_name));

            // A directory resolves to its index file
            candidates.push(target_dir.join("index.ol"));
            candidates.push(target_dir.join("mod.ol"));
        } else {
            candidates.push(base_dir.join(&file_name));

            // Importing a directory directly (e.g., `use utils { ... }`)
            // resolves to a user-written index.ol / mod.ol — never a generated
            // one.
            let target_dir = base_dir.join(module_path);
            if crate::vfs::is_dir(&target_dir) {
                candidates.push(target_dir.join("index.ol"));
                candidates.push(target_dir.join("mod.ol"));
            }
        }

        // Try src/ subdirectory as well
        if !dir_path.is_empty() {
            let src_target_dir = base_dir.join("src").join(&dir_path);
            candidates.push(src_target_dir.join(&file_name));
            candidates.push(src_target_dir.join("mod.ol"));
            candidates.push(src_target_dir.join("index.ol"));
        } else {
            candidates.push(base_dir.join("src").join(&file_name));
        }

        // Check each candidate
        for candidate in &candidates {
            if crate::vfs::is_file(candidate) {
                return Ok(candidate.clone());
            }
        }

        Err(InterpreterError::RuntimeError {
            message: format!(
                "Module '{}' not found in directory {}",
                module_path,
                base_dir.display()
            ),
        })
    }

    /// A module-not-found error, with where it looked and near-miss suggestions.
    fn create_module_not_found_error(
        &self,
        module_path: &str,
        _debug_config: &ModuleDebugConfig,
    ) -> Result<std::path::PathBuf, InterpreterError> {
        let mut searched_paths = Vec::new();
        let mut available_modules = Vec::new();

        // Collect search paths
        if let Ok(current_dir) = crate::clock::current_dir() {
            searched_paths.push(format!("Same directory: {}", current_dir.display()));
        }

        if self.importing_from_a_dependency() {
            searched_paths.push(
                "The dependency's own package and its dependencies (never the program's project root)"
                    .to_string(),
            );
        } else if let Ok(project_root) = self.detect_project_root() {
            searched_paths.push(format!("Project root: {}", project_root.display()));
        }

        searched_paths.push("Standard library modules".to_string());
        searched_paths.push("Shelf libraries (otc shelf list)".to_string());

        // Get available modules from stdlib
        let stdlib = crate::stdlib::get_stdlib();
        available_modules.extend(stdlib.keys().map(|s| s.to_string()));

        // Shelf libraries import by bare name too — a near-miss on one of
        // them is the most common cause of this error, so they belong in
        // the suggestion pool.
        if let Ok(shelf) = crate::pkg::shelf::Shelf::load() {
            available_modules.extend(shelf.libraries.keys().cloned());
        }

        // Get available modules from current directory (if any .ol files exist)
        if let Ok(current_dir) = crate::clock::current_dir()
            && let Ok(entries) = std::fs::read_dir(&current_dir)
        {
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str()
                    && name.ends_with(".ol")
                    && name != "main.ol"
                {
                    available_modules.push(name.trim_end_matches(".ol").to_string());
                }
            }
        }

        // Generate suggestions using the error formatter
        let suggestions = self
            .error_formatter
            .generate_suggestions(module_path, &available_modules);

        Err(InterpreterError::ModuleNotFound {
            module_path: module_path.to_string(),
            searched_paths,
            available_modules,
            suggestions,
        })
    }

    /// Get an export from a loaded module
    pub(crate) fn get_module_export(&self, module: &Value, export_name: &str) -> Option<Value> {
        if export_name.starts_with("__") {
            return None;
        }
        match module {
            Value::Struct { fields, .. } => fields.get(export_name).cloned(),
            _ => None,
        }
    }

    pub(crate) fn eval_use_decl(&mut self, use_decl: UseDecl) -> Result<Value, InterpreterError> {
        let module_path = use_decl.path.join(".");
        // A `use` in a function body runs when the function is called, by
        // which time the file loading is the caller's: it resolves against
        // the file that defines the function, as a top-level `use` there
        // would (OL-538).
        let owner = self.defining_file();
        let saved = self.current_module_path.clone();
        if owner.is_some() && owner != saved {
            self.current_module_path = owner;
        }
        let module = self.load_module_from_file(&module_path);
        self.current_module_path = saved;
        let module = module?;
        self.bind_module_imports(&module, &module_path, &Some(use_decl.items.clone()))?;

        // Also bind the module's own name as a namespace, so an imported
        // module is inspectable and callable as `name.fn(...)` — matching the
        // native stdlib modules (`col`, `math`, ...), which are always bound.
        if let Some(leaf) = use_decl.path.last() {
            // A path import names what it means: `use lib.csv` binds `csv`
            // even when the stdlib module of that name is already bound —
            // the explicit path wins over the ambient name (it used to
            // lose silently, and `csv.to_records` reached the stdlib). A
            // one-segment `use csv` is that stdlib module itself, and any
            // other existing binding — a value, an earlier import — is
            // left alone.
            let existing = self.environment.get(leaf);
            let shadows_ambient_module = use_decl.path.len() >= 2
                && matches!(&existing, Some(Value::Struct { type_name, .. }) if type_name == "Module")
                && crate::stdlib::get_stdlib().contains_key(leaf.as_str());
            // A re-run `use` refreshes the namespace it bound — never an
            // item this `use` just bound under the same name
            // (`use lib.theme { theme }`).
            let listed = use_decl
                .items
                .iter()
                .any(|i| i.bound_name() == Some(leaf.as_str()));
            let refresh = !listed
                && existing.as_ref().is_some_and(|v| {
                    is_module_value(v)
                        && self
                            .imported
                            .get(leaf)
                            .is_some_and(|mine| same_binding(mine, v))
                });
            if existing.is_none() || shadows_ambient_module || refresh {
                self.define_imported(leaf.clone(), module.clone());
            }
        }

        Ok(Value::Unit)
    }
}

/// The names of the `meta fn`s a module's source declares — read from the
/// text, since expansion has stripped them from the parsed program.
pub(crate) fn macro_names_in(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in source.lines() {
        let t = line.trim_start();
        let Some(rest) = t.strip_prefix("meta fn ") else {
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() {
            out.push(name);
        }
    }
    out
}

/// Does this module value declare (or re-export) a meta fn of this name?
fn module_declares_macro(module: &Value, name: &str) -> bool {
    match module {
        Value::Struct { fields, .. } => match fields.get("__macros__") {
            Some(Value::List(items)) => items
                .iter()
                .any(|v| matches!(v, Value::String(s) if s.as_str() == name)),
            _ => false,
        },
        _ => false,
    }
}

/// What a module's load knew of its file: the hash of the text it read,
/// and the file's stamp (modified, length) taken before the read.
pub(crate) struct FileRead {
    hash: String,
    modified: Option<std::time::SystemTime>,
    len: Option<u64>,
}

/// A stdlib-style module value (`Module` struct): what a name of a
/// stdlib module may be bound to by an import (`collections`' `table`).
fn is_module_value(v: &Value) -> bool {
    matches!(v, Value::Struct { type_name, .. } if type_name == "Module")
}

/// Whether two values are the same binding — the one an import made, or
/// the prelude's — by identity where values are shared, so that no large
/// value is compared element by element.
fn same_binding(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Function(x), Value::Function(y)) => std::sync::Arc::ptr_eq(x, y),
        (Value::Builtin(x), Value::Builtin(y)) => x.name == y.name,
        (Value::Struct { fields: x, .. }, Value::Struct { fields: y, .. }) => {
            crate::ast::StructFields::ptr_eq(x, y)
        }
        (Value::TypeInfo(x), Value::TypeInfo(y)) => std::sync::Arc::ptr_eq(x, y),
        // An enum's variants, which importing its type binds too.
        (Value::EnumConstructor(x), Value::EnumConstructor(y)) => std::sync::Arc::ptr_eq(x, y),
        (Value::Enum(x), Value::Enum(y)) => std::sync::Arc::ptr_eq(x, y),
        (Value::Native(x), Value::Native(y)) => std::sync::Arc::ptr_eq(&x.0, &y.0),
        (Value::List(x), Value::List(y)) => std::sync::Arc::ptr_eq(x, y),
        (Value::Map(x), Value::Map(y)) => std::sync::Arc::ptr_eq(x, y),
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Integer(x), Value::Integer(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => x.to_bits() == y.to_bits(),
        (Value::Boolean(x), Value::Boolean(y)) => x == y,
        (Value::Unit, Value::Unit) => true,
        _ => false,
    }
}
