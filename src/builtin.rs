//! The global builtin functions (`len`, `map`, `filter`, `range`, ...),
//! the ones a program calls without importing a module.

use crate::ast::{BuiltinFunction, Value};
use crate::interpreter::InterpreterError;
use crate::parallel::should_parallelize;
#[cfg(feature = "native")]
use rayon::prelude::*;

// Sequential stand-ins for rayon's API on the wasm (playground) build, so
// the `should_parallelize(..)` call sites compile unchanged. They are never
// hot: should_parallelize is always false without the native feature.
#[cfg(not(feature = "native"))]
trait SeqParIter {
    type Item;
    fn par_iter(&self) -> std::slice::Iter<'_, Self::Item>;
}
#[cfg(not(feature = "native"))]
impl<T> SeqParIter for [T] {
    type Item = T;
    fn par_iter(&self) -> std::slice::Iter<'_, T> {
        self.iter()
    }
}
#[cfg(not(feature = "native"))]
trait SeqFindAny: Iterator + Sized {
    fn find_any<P: FnMut(&Self::Item) -> bool>(mut self, p: P) -> Option<Self::Item> {
        self.find(p)
    }
}
#[cfg(not(feature = "native"))]
impl<I: Iterator> SeqFindAny for I {}
use std::collections::HashMap;

pub struct BuiltinFunctions {
    functions: HashMap<String, BuiltinFunction>,
}

impl Default for BuiltinFunctions {
    fn default() -> Self {
        Self::new()
    }
}

/// `clamp` of Floats: one body for the builtin and native code (the
/// JIT calls it), so both answer a NaN or a signed zero alike.
#[inline(never)]
pub(crate) fn clamp_f64(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

/// `map_set_in`'s write: the value at the end of `keys` set in `at`, each
/// level written in place when nothing else holds it (`Arc::make_mut`), a
/// missing level made a new map. Shared with the VM, which writes an
/// interpreter map it holds wrapped the same way.
pub(crate) fn set_in(at: &mut Value, keys: &[String], value: Value) -> Result<(), String> {
    let fields = match at {
        Value::Map(fields) => std::sync::Arc::make_mut(fields),
        Value::Struct { fields, .. } => fields.make_mut(),
        other => {
            return Err(format!(
                "map_set_in: cannot set key '{}' in {}",
                keys[0],
                other.type_name()
            ));
        }
    };
    if keys.len() == 1 {
        fields.insert(keys[0].clone(), value);
        return Ok(());
    }
    let next = fields.entry(keys[0].clone()).or_insert(Value::Unit);
    if matches!(next, Value::Unit) {
        *next = Value::Map(std::sync::Arc::new(crate::ast::ValueMap::default()));
    }
    set_in(next, &keys[1..], value)
}

impl BuiltinFunctions {
    /// Every bare name the dispatcher accepts — the registration table's
    /// keys. The help-coverage test diffs this against the help registry,
    /// and the language server treats the registry as the single source
    /// for what a builtin is, so the two must not drift.
    /// The builtins a program names. `__spread` is not one: it is how
    /// the parser builds a literal with a spread, never written.
    pub fn global_names() -> Vec<String> {
        Self::new()
            .functions
            .into_keys()
            .filter(|name| !crate::parser::is_hidden_builtin(name))
            .collect()
    }

    pub fn new() -> Self {
        let mut functions = HashMap::new();

        // The bare assertion forms — registered so they resolve as
        // callables in EXPRESSION positions (match arms, lambda
        // bodies), where the grammar's statement rewrite cannot reach.
        for assert_name in [
            "assert_eq",
            "assert_ne",
            "assert",
            "assert_true",
            "assert_false",
            "assert_close",
        ] {
            functions.insert(
                assert_name.to_string(),
                BuiltinFunction {
                    name: assert_name.to_string(),
                    arity: 0, // variadic: optional trailing message
                },
            );
        }

        // Core I/O functions
        functions.insert(
            "println".to_string(),
            BuiltinFunction {
                name: "println".to_string(),
                arity: 0, // 0 means variadic (any number of arguments)
            },
        );

        functions.insert(
            "print".to_string(),
            BuiltinFunction {
                name: "print".to_string(),
                arity: 1,
            },
        );
        // `eprint` / `eprintln`: the same, to standard error.
        for (name, arity) in [("eprint", 1), ("eprintln", 0)] {
            functions.insert(
                name.to_string(),
                BuiltinFunction {
                    name: name.to_string(),
                    arity,
                },
            );
        }

        // List functions
        functions.insert(
            "map".to_string(),
            BuiltinFunction {
                name: "map".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "filter".to_string(),
            BuiltinFunction {
                name: "filter".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "par_map".to_string(),
            BuiltinFunction {
                name: "par_map".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "par_filter".to_string(),
            BuiltinFunction {
                name: "par_filter".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "reduce".to_string(),
            BuiltinFunction {
                name: "reduce".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "fold".to_string(),
            BuiltinFunction {
                name: "fold".to_string(),
                arity: 3,
            },
        );

        functions.insert(
            "len".to_string(),
            BuiltinFunction {
                name: "len".to_string(),
                arity: 1,
            },
        );

        for name in ["first", "last"] {
            functions.insert(
                name.to_string(),
                BuiltinFunction {
                    name: name.to_string(),
                    arity: 1,
                },
            );
        }
        functions.insert(
            "head".to_string(),
            BuiltinFunction {
                name: "head".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "tail".to_string(),
            BuiltinFunction {
                name: "tail".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "cons".to_string(),
            BuiltinFunction {
                name: "cons".to_string(),
                arity: 2,
            },
        );

        // Type conversion functions
        functions.insert(
            "to_string".to_string(),
            BuiltinFunction {
                name: "to_string".to_string(),
                arity: 1,
            },
        );

        // to_int / to_float were dispatched in call() but never registered
        // here, so they worked from the tier but were "undefined variable"
        // as plain identifiers
        functions.insert(
            "to_int".to_string(),
            BuiltinFunction {
                name: "to_int".to_string(),
                arity: 1,
            },
        );
        functions.insert(
            "to_float".to_string(),
            BuiltinFunction {
                name: "to_float".to_string(),
                arity: 1,
            },
        );

        // Utility functions
        functions.insert(
            "range".to_string(),
            BuiltinFunction {
                name: "range".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "zip".to_string(),
            BuiltinFunction {
                name: "zip".to_string(),
                arity: 2,
            },
        );

        // A structural hash that agrees with == (OL-425)
        functions.insert(
            "hash".to_string(),
            BuiltinFunction {
                name: "hash".to_string(),
                arity: 1,
            },
        );

        // Identity: one allocation, not two equal values (OL-471)
        functions.insert(
            "same".to_string(),
            BuiltinFunction {
                name: "same".to_string(),
                arity: 2,
            },
        );

        // Type introspection
        functions.insert(
            "typeof".to_string(),
            BuiltinFunction {
                name: "typeof".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "implements".to_string(),
            BuiltinFunction {
                name: "implements".to_string(),
                arity: 2,
            },
        );

        // List manipulation utilities
        functions.insert(
            "reverse".to_string(),
            BuiltinFunction {
                name: "reverse".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "sort".to_string(),
            BuiltinFunction {
                name: "sort".to_string(),
                arity: 1,
            },
        );

        // String/List conversion utilities
        functions.insert(
            "join".to_string(),
            BuiltinFunction {
                name: "join".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "split".to_string(),
            BuiltinFunction {
                name: "split".to_string(),
                arity: 2,
            },
        );

        // Search and query utilities
        functions.insert(
            "contains".to_string(),
            BuiltinFunction {
                name: "contains".to_string(),
                arity: 2,
            },
        );

        // === New Built-ins (v0.5 draft) ===
        functions.insert(
            "sum".to_string(),
            BuiltinFunction {
                name: "sum".to_string(),
                arity: 1,
            },
        );
        functions.insert(
            "average".to_string(),
            BuiltinFunction {
                name: "average".to_string(),
                arity: 1,
            },
        );
        functions.insert(
            "min".to_string(),
            BuiltinFunction {
                name: "min".to_string(),
                arity: 1,
            },
        );
        functions.insert(
            "max".to_string(),
            BuiltinFunction {
                name: "max".to_string(),
                arity: 1,
            },
        );
        functions.insert(
            "clamp".to_string(),
            BuiltinFunction {
                name: "clamp".to_string(),
                arity: 3,
            },
        );
        // `abs`, `all` and `any` beside `min`, `max` and `clamp`: the
        // same functions as `math.abs`, `col.all` and `col.any`.
        for (name, arity) in [("abs", 1), ("all", 2), ("any", 2)] {
            functions.insert(
                name.to_string(),
                BuiltinFunction {
                    name: name.to_string(),
                    arity,
                },
            );
        }
        functions.insert(
            "flatten".to_string(),
            BuiltinFunction {
                name: "flatten".to_string(),
                arity: 1,
            },
        );
        functions.insert(
            "chunk".to_string(),
            BuiltinFunction {
                name: "chunk".to_string(),
                arity: 2,
            },
        );
        functions.insert(
            "enumerate".to_string(),
            BuiltinFunction {
                name: "enumerate".to_string(),
                arity: 1,
            },
        );
        functions.insert(
            "find".to_string(),
            BuiltinFunction {
                name: "find".to_string(),
                arity: 2,
            },
        );
        functions.insert(
            "starts_with".to_string(),
            BuiltinFunction {
                name: "starts_with".to_string(),
                arity: 2,
            },
        );
        functions.insert(
            "ends_with".to_string(),
            BuiltinFunction {
                name: "ends_with".to_string(),
                arity: 2,
            },
        );
        functions.insert(
            "group_by".to_string(),
            BuiltinFunction {
                name: "group_by".to_string(),
                arity: 2,
            },
        );

        // Parallel control functions
        functions.insert(
            "set_parallel".to_string(),
            BuiltinFunction {
                name: "set_parallel".to_string(),
                arity: 1,
            },
        );

        // Lazy evaluation functions
        functions.insert(
            "take".to_string(),
            BuiltinFunction {
                name: "take".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "skip".to_string(),
            BuiltinFunction {
                name: "skip".to_string(),
                arity: 2,
            },
        );
        // `drop` is `skip` under the name most languages pair with
        // `take`; it was "Undefined variable" for every arrival.
        functions.insert(
            "drop".to_string(),
            BuiltinFunction {
                name: "drop".to_string(),
                arity: 2,
            },
        );

        // List concatenation function
        functions.insert(
            "concat".to_string(),
            BuiltinFunction {
                name: "concat".to_string(),
                arity: 2,
            },
        );

        // Fused map+filter function
        functions.insert(
            "map_filtered".to_string(),
            BuiltinFunction {
                name: "map_filtered".to_string(),
                arity: 3,
            },
        );

        // Display rendering and iteration helpers
        functions.insert(
            "show".to_string(),
            BuiltinFunction {
                name: "show".to_string(),
                arity: 1,
            },
        );
        functions.insert(
            "entries".to_string(),
            BuiltinFunction {
                name: "entries".to_string(),
                arity: 1,
            },
        );

        // Map functions
        functions.insert(
            "map_get".to_string(),
            BuiltinFunction {
                name: "map_get".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "map_get_or".to_string(),
            BuiltinFunction {
                name: "map_get_or".to_string(),
                arity: 3,
            },
        );
        for (name, arity) in [
            ("map_get_in", 2),
            ("map_set_in", 3),
            ("map_update", 3),
            (crate::parser::SPREAD_BUILTIN, 0),
            (crate::parser::INDEX_SET_BUILTIN, 3),
            (crate::parser::INDEX_SET_IN_BUILTIN, 4),
            (crate::parser::MATMUL_BUILTIN, 2),
            (crate::parser::SLICE_BUILTIN, 4),
        ] {
            functions.insert(
                name.to_string(),
                BuiltinFunction {
                    name: name.to_string(),
                    arity,
                },
            );
        }

        functions.insert(
            "map_set".to_string(),
            BuiltinFunction {
                name: "map_set".to_string(),
                arity: 3,
            },
        );

        functions.insert(
            "map_has_key".to_string(),
            BuiltinFunction {
                name: "map_has_key".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "map_keys".to_string(),
            BuiltinFunction {
                name: "map_keys".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "map_values".to_string(),
            BuiltinFunction {
                name: "map_values".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "map_remove".to_string(),
            BuiltinFunction {
                name: "map_remove".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "map_len".to_string(),
            BuiltinFunction {
                name: "map_len".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "map_clear".to_string(),
            BuiltinFunction {
                name: "map_clear".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "map_merge".to_string(),
            BuiltinFunction {
                name: "map_merge".to_string(),
                arity: 2,
            },
        );

        // Result type utility functions
        functions.insert(
            "unwrap".to_string(),
            BuiltinFunction {
                name: "unwrap".to_string(),
                arity: 1,
            },
        );
        functions.insert(
            "attempt".to_string(),
            BuiltinFunction {
                name: "attempt".to_string(),
                arity: 1,
            },
        );
        functions.insert(
            "raise".to_string(),
            BuiltinFunction {
                name: "raise".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "unwrap_or".to_string(),
            BuiltinFunction {
                name: "unwrap_or".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "unwrap_or_else".to_string(),
            BuiltinFunction {
                name: "unwrap_or_else".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "is_ok".to_string(),
            BuiltinFunction {
                name: "is_ok".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "is_err".to_string(),
            BuiltinFunction {
                name: "is_err".to_string(),
                arity: 1,
            },
        );

        functions.insert(
            "result_map".to_string(),
            BuiltinFunction {
                name: "result_map".to_string(),
                arity: 2,
            },
        );

        functions.insert(
            "result_map_err".to_string(),
            BuiltinFunction {
                name: "result_map_err".to_string(),
                arity: 2,
            },
        );

        Self { functions }
    }

    pub fn get_functions(&self) -> &HashMap<String, BuiltinFunction> {
        &self.functions
    }

    pub fn call(
        builtins: &BuiltinFunctions,
        name: &str,
        arguments: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        let result = Self::call_internal(builtins, name, arguments, interpreter)?;
        // A declared struct written through a map builtin is held to its
        // declaration as a literal is (OL-356): no field it does not
        // declare, each value of its field's type.
        if matches!(name, "map_set" | "map_merge" | "map_set_in" | "map_update")
            && let Value::Struct { .. } = &result
        {
            interpreter.check_struct_write(name, &result)?;
        }
        Ok(result)
    }

    fn call_internal(
        builtins: &BuiltinFunctions,
        name: &str,
        mut arguments: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        // The capability gate: one branch when no manifest is loaded;
        // otherwise the effectful modules check the caller's grant before
        // dispatch. Purity is never gated — see caps::check.
        if let Some(message) = interpreter.capability_denial(name) {
            return Err(InterpreterError::RuntimeError { message });
        }
        // A module loaded at run time (a plugin) is held to its scope too:
        // the host's builtins, its folders, its programs.
        if let Some(message) = interpreter.scope_denial(name, &mut arguments) {
            return Err(InterpreterError::RuntimeError { message });
        }
        // The expansion purity gate (meta mode): same chokepoint, same
        // reasoning — every builtin passes here on either tier.
        if let Some(message) = interpreter.expansion_denial(name) {
            return Err(InterpreterError::RuntimeError { message });
        }
        // The filesystem sub-gate: a `db.open` on a file, or a `db` query
        // running `ATTACH`, touches the filesystem and must satisfy `fs`
        // too — otherwise `db` would be a latent filesystem capability.
        if let Some(message) = interpreter.implied_fs_denial(name, &arguments) {
            return Err(InterpreterError::RuntimeError { message });
        }
        // --trace-caps: record the demand this call makes, so a profile of
        // exercised capabilities can be reported at end of run. A no-op
        // unless profiling is on.
        interpreter.record_caps_use(name);

        // A child process started by restricted code (OL-623): with `env`
        // denied it gets no environment past PATH, HOME, LANG and TMPDIR;
        // its starter's grant goes with it as OLANG_DENY; and a module may
        // not hand it the dynamic loader's variables (DYLD_*, LD_*), which
        // would run a library of its choosing inside an allowed program.
        let _child_policy = if crate::caps::required(name) == Some(crate::caps::CapUse::Proc)
            && name != "os.exit"
        {
            let policy = interpreter.child_policy();
            if let Some(p) = policy
                && p.module
                && let Some(var) = loader_var_in_options(&arguments)
            {
                return Err(InterpreterError::RuntimeError {
                    message: format!(
                        "capability 'proc' denied: {name} sets {var} in the child's env, and a module may not set the dynamic loader's variables (DYLD_*, LD_*)"
                    ),
                });
            }
            Some(crate::caps::child_policy_scope(policy))
        } else {
            None
        };
        // A database a module held to `fs_roots` opens is inside them (the
        // gate checked the path), and `ATTACH` would reach any other file:
        // its connection allows no attached database (OL-624).
        let _rooted = (name == "db.open").then(|| {
            crate::caps::rooted_scope(
                interpreter
                    .current_module_grant()
                    .is_some_and(|g| g.fs_roots.is_some()),
            )
        });

        // A simulated world (`sim`): inside one, the world answers the
        // clock, randomness and the scheduler's operations, and refuses
        // every effect it does not simulate — before any of them can
        // reach the real world. One thread-local read outside a world.
        if crate::sim::in_world()
            && let Some(answer) = crate::sim::intercept(name, &arguments, interpreter)
        {
            return answer;
        }

        // The Open Timeline: in replay mode a recorded nondeterministic
        // call returns its logged result and the real effect is skipped;
        // in record mode the real call runs and its result is logged just
        // below. One branch when no timeline is attached.
        match interpreter.timeline_replay(name, &arguments) {
            Some(Ok(value)) => return Ok(value),
            Some(Err(message)) => return Err(InterpreterError::RuntimeError { message }),
            None => {}
        }
        let timeline_active = interpreter.timeline_recording();
        if timeline_active {
            // Fingerprint the arguments before they are consumed, but only
            // for a recorded op (record mode is opt-in, so this is cheap).
            let args_fp = if crate::timeline::Timeline::is_recorded(name) {
                crate::timeline::Timeline::fingerprint(&arguments)
            } else {
                String::new()
            };
            let result = Self::call_internal_inner(builtins, name, arguments, interpreter)?;
            interpreter.timeline_record(name, &args_fp, &result);
            return Ok(result);
        }

        // A builtin that runs user code (map, fold, sort_by — anything
        // handed a function) gets a profiling frame, so the lambda it
        // calls has a visible caller. Builtins that take no function
        // leave no frame: they are Rust, and a frame per `len` would
        // bury the profile in noise.
        let profiled = crate::profile::enabled()
            && arguments
                .iter()
                .any(|a| matches!(a, Value::Function(_) | Value::Builtin(_)))
            && crate::profile::push_builtin(name);
        let result = Self::call_internal_inner(builtins, name, arguments, interpreter);
        if profiled {
            crate::profile::pop();
        }
        result
    }

    fn call_internal_inner(
        builtins: &BuiltinFunctions,
        name: &str,
        mut arguments: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        // Handle filesystem functions
        #[cfg(feature = "native")]
        if let Some(fs_function) = name.strip_prefix("fs.") {
            // Remove "fs." prefix
            return crate::stdlib::fs::call_fs_function(fs_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle HTTP functions
        #[cfg(feature = "native")]
        if let Some(http_function) = name.strip_prefix("http.") {
            // `serve` runs a blocking server that calls back into an olang
            // handler on every request, so it needs the interpreter — it
            // cannot go through the interpreter-less dispatch below.
            if http_function == "serve" {
                return crate::stdlib::http::serve_blocking(arguments, interpreter);
            }
            return crate::stdlib::http::call_http_function(http_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Without the native feature (the browser playground), whole module
        // families don't exist: say so plainly instead of "unknown function".
        #[cfg(not(feature = "native"))]
        for gated in ["fs.", "http.", "os.", "db.", "tty.", "gui.", "pty.", "vt."] {
            if name.starts_with(gated) {
                return Err(InterpreterError::RuntimeError {
                    message: format!(
                        "{} is not available in the playground (no filesystem, network, \
                         processes, terminal, or database in the browser sandbox)",
                        name
                    ),
                });
            }
        }

        // Handle math functions
        if let Some(math_function) = name.strip_prefix("math.") {
            // Remove "math." prefix
            return crate::stdlib::math::call_math_function(math_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle bigint functions
        if let Some(bigint_function) = name.strip_prefix("bigint.") {
            return crate::stdlib::bigint::call_bigint_function(bigint_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle dates functions
        if let Some(vec_function) = name.strip_prefix("vec.") {
            return crate::stdlib::vec::call_vec_function(vec_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        if let Some(dates_function) = name.strip_prefix("dates.") {
            // Remove "dates." prefix
            return crate::stdlib::dates::call_dates_function(dates_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle random functions
        if let Some(random_function) = name.strip_prefix("random.") {
            // Remove "random." prefix
            return crate::stdlib::random::call_random_function(random_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle csv functions
        if let Some(csv_function) = name.strip_prefix("csv.") {
            // Remove "csv." prefix
            return crate::stdlib::csv::call_csv_function(csv_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle json functions
        if let Some(json_function) = name.strip_prefix("json.") {
            // Remove "json." prefix
            return crate::stdlib::json::call_json_function(json_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // The simulator's own surface (`sim.world`, `w.run_fn`, durations)
        if let Some(sim_function) = name.strip_prefix("sim.") {
            return crate::sim::surface::call(sim_function, arguments, interpreter);
        }

        // Handle task functions
        if let Some(task_function) = name.strip_prefix("task.") {
            return crate::stdlib::task::call_task_function(task_function, arguments);
        }

        // Handle cell functions. Takes the interpreter because
        // `cell.update` applies a caller-supplied function.
        if let Some(cell_function) = name.strip_prefix("cell.") {
            return crate::stdlib::cell::call_cell_function(cell_function, arguments, interpreter);
        }

        // `peg`'s native matcher. Takes the interpreter: a grammar's
        // actions are olang functions, called bottom up as its tree is made.
        if let Some(peg_function) = name.strip_prefix("__peg.") {
            return crate::stdlib::peg::call(peg_function, arguments, interpreter);
        }

        // A shared reference across threads. Takes the interpreter:
        // `shared.swap` applies a caller-supplied function.
        if let Some(f) = name.strip_prefix("shared.") {
            return crate::stdlib::shared::call_shared_function(f, arguments, interpreter);
        }

        // Persistent collections
        if let Some(f) = name.strip_prefix("pmap.") {
            return crate::stdlib::persistent::call_keyed("pmap", f, arguments)
                .map_err(InterpreterError::runtime);
        }
        if let Some(f) = name.strip_prefix("psorted.") {
            return crate::stdlib::persistent::call_keyed("psorted", f, arguments)
                .map_err(InterpreterError::runtime);
        }
        if let Some(f) = name.strip_prefix("pvec.") {
            return crate::stdlib::persistent::call_vec(f, arguments)
                .map_err(InterpreterError::runtime);
        }

        // The binary value codec
        if let Some(f) = name.strip_prefix("value.") {
            return crate::stdlib::value_codec::call_value_function(f, arguments)
                .map_err(InterpreterError::runtime);
        }

        // Weak references
        if let Some(f) = name.strip_prefix("weak.") {
            return crate::stdlib::weak::call_weak_function(f, arguments)
                .map_err(InterpreterError::runtime);
        }

        // Cancellation tokens
        if let Some(f) = name.strip_prefix("cancel.") {
            return crate::stdlib::cancel::call_cancel_function(f, arguments)
                .map_err(InterpreterError::runtime);
        }

        // Handle chan functions
        if let Some(chan_function) = name.strip_prefix("chan.") {
            return crate::stdlib::chan::call_chan_function(chan_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle toml functions
        if let Some(toml_function) = name.strip_prefix("toml.") {
            return crate::stdlib::toml_mod::call_toml_function(toml_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle meta (Open AST) functions
        if let Some(meta_function) = name.strip_prefix("meta.") {
            // `meta.eval` at plain runtime is real evaluation: the child
            // inherits this run's capability table and module context, and
            // effects are allowed. The pure sandbox in the stdlib path
            // applies only during macro expansion (and to non-string
            // arguments, which fall through for its error messages).
            if meta_function == "eval"
                && !interpreter.in_meta_mode()
                && let Some(Value::String(src)) = arguments.first()
            {
                let src = src.clone();
                let budget = crate::stdlib::meta::eval_budget(&arguments)
                    .map_err(|e| InterpreterError::runtime(e.to_string()))?;
                return Ok(interpreter.eval_source_at_runtime(&src, budget));
            }
            // During expansion it stays a pure sandbox, but one that knows
            // the expansion scope's functions.
            if meta_function == "eval"
                && interpreter.in_meta_mode()
                && let Some(Value::String(src)) = arguments.first()
            {
                let src = src.clone();
                let budget = crate::stdlib::meta::eval_budget(&arguments)
                    .map_err(|e| InterpreterError::runtime(e.to_string()))?;
                return Ok(interpreter.eval_source_at_expansion(&src, budget));
            }
            return crate::stdlib::meta::call_meta_function(meta_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Markdown: `md.render` with hooks calls them on this interpreter
        if let Some(md_function) = name.strip_prefix("md.") {
            if md_function == "render" {
                return md_render(arguments, interpreter);
            }
            return crate::stdlib::md::call_md_function(md_function, arguments)
                .map_err(InterpreterError::runtime);
        }

        // Handle bytes functions
        if let Some(bytes_function) = name.strip_prefix("bytes.") {
            return crate::stdlib::bytes::call_bytes_function(bytes_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }
        if let Some(compress_function) = name.strip_prefix("compress.") {
            return crate::stdlib::compress::call_compress_function(compress_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle base64 functions
        if let Some(asset_function) = name.strip_prefix("asset.") {
            return crate::stdlib::asset::call_asset_function(asset_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }
        if let Some(base64_function) = name.strip_prefix("base64.") {
            // Remove "base64." prefix
            return crate::stdlib::base64::call_base64_function(base64_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle dom functions (browser-only; native errors clearly)
        if let Some(dom_function) = name.strip_prefix("dom.") {
            return crate::stdlib::dom::call_dom_function(dom_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle time functions
        if let Some(time_function) = name.strip_prefix("time.") {
            return crate::stdlib::time::call_time_function(time_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle os functions
        #[cfg(feature = "native")]
        // `os.on_shutdown(handler)`: the handler runs on SIGINT/SIGTERM
        // against a thread-safe clone of this program — the same worker
        // pattern `spawn` uses — so a server can drain before it exits.
        #[cfg(feature = "native")]
        if name == "os.on_shutdown" {
            if arguments.len() != 1 {
                return Err(InterpreterError::ArityMismatch {
                    expected: 1,
                    got: arguments.len(),
                });
            }
            if !matches!(arguments[0], Value::Function(_) | Value::Builtin(_)) {
                return Err(InterpreterError::TypeError {
                    message: format!(
                        "os.on_shutdown: expected a function, got {}",
                        arguments[0].type_name()
                    ),
                });
            }
            let clone = interpreter.thread_safe_clone();
            return match crate::stdlib::os::register_shutdown_handler(clone, arguments[0].clone()) {
                Ok(()) => Ok(Value::Ok(Box::new(Value::Unit))),
                Err(e) => Ok(Value::Err(Box::new(Value::String(std::sync::Arc::new(
                    format!("os.on_shutdown: could not install handler: {}", e),
                ))))),
            };
        }

        #[cfg(feature = "native")]
        if let Some(os_function) = name.strip_prefix("os.") {
            // Remove "os." prefix
            return crate::stdlib::os::call_os_function(os_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }
        // a control a host binds, in every build (src/controls.rs)
        if name == "runtime.bind" {
            return crate::controls::bind(arguments).map_err(InterpreterError::runtime);
        }
        if name == "runtime.preset" {
            return crate::controls::preset(arguments).map_err(InterpreterError::runtime);
        }
        if name == "runtime.features" {
            return crate::stdlib::features::call(&arguments).map_err(InterpreterError::runtime);
        }
        #[cfg(feature = "native")]
        if let Some(runtime_function) = name.strip_prefix("runtime.") {
            if let Some(result) =
                crate::stdlib::runtime::call_host(runtime_function, &arguments, interpreter)
            {
                return result;
            }
            return crate::stdlib::runtime::call_runtime_function(runtime_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle tty functions (the terminal as an interactive device)
        #[cfg(feature = "native")]
        if let Some(tty_function) = name.strip_prefix("tty.") {
            return crate::stdlib::tty::call_tty_function(tty_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle gui functions (windows drawn by olang: a UI framework's engine)
        #[cfg(feature = "gui")]
        if let Some(gui_function) = name.strip_prefix("gui.") {
            return crate::stdlib::gui::call_gui_function(gui_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle toad functions (the game engine's kernels and swarms)
        #[cfg(feature = "toad")]
        if let Some(toad_function) = name.strip_prefix("toad.") {
            // a kernel's outside names: its own module file's, else here
            let scope = |file: Option<&str>, n: &str| {
                file.and_then(|f| interpreter.module_lookup(f, n))
                    .or_else(|| interpreter.lookup(n))
            };
            return crate::stdlib::toad::call_toad_function(toad_function, arguments, &scope)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle proc functions (child processes + pipelines)
        #[cfg(feature = "native")]
        if let Some(proc_function) = name.strip_prefix("proc.") {
            return crate::stdlib::proc::call_proc_function(proc_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle pty functions (a child on a pseudo-terminal)
        #[cfg(feature = "native")]
        if let Some(pty_function) = name.strip_prefix("pty.") {
            return crate::stdlib::pty::call_pty_function(pty_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle vt functions (a terminal's screen)
        #[cfg(feature = "native")]
        if let Some(vt_function) = name.strip_prefix("vt.") {
            return crate::stdlib::vt::call_vt_function(vt_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle crypto functions
        if let Some(crypto_function) = name.strip_prefix("crypto.") {
            // Remove "crypto." prefix
            return crate::stdlib::crypto::call_crypto_function(crypto_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // `db.transaction(conn, f)` calls `f` — begin, run, then commit on
        // anything but an Err, roll back on an Err or a raise. It lives
        // here because only the interpreter can call a function value.
        #[cfg(feature = "native")]
        if name == "db.transaction" {
            return db_transaction(arguments, interpreter);
        }

        // Handle db (SQLite) functions
        #[cfg(feature = "native")]
        if let Some(db_function) = name.strip_prefix("db.") {
            return crate::stdlib::db::call_db_function(db_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle col (collections) functions — higher-order, so they take
        // the interpreter to invoke their function arguments
        if let Some(col_function) = name.strip_prefix("col.") {
            return crate::stdlib::collections::call_collections_function(
                col_function,
                arguments,
                interpreter,
            );
        }

        // Handle str functions
        if let Some(str_function) = name.strip_prefix("str.") {
            return crate::stdlib::string::call_string_function(str_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // Handle re functions
        #[cfg(feature = "regex-module")]
        if let Some(re_function) = name.strip_prefix("re.") {
            return crate::stdlib::regex_mod::call_regex_function(re_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }
        #[cfg(not(feature = "regex-module"))]
        if let Some(re_function) = name.strip_prefix("re.") {
            return Err(InterpreterError::runtime(format!(
                "re.{}: regular expressions are not in this build (the browser runtime omits the `re` module)",
                re_function
            )));
        }

        // `caps` answers from the *caller's* grant, so it resolves
        // through the interpreter rather than from a static table — the
        // same resolution the gate above already performed.
        if let Some(caps_function) = name.strip_prefix("caps.") {
            let grant = interpreter.effective_caps();
            return crate::stdlib::caps_mod::call(caps_function, arguments, &grant)
                .map_err(|message| InterpreterError::RuntimeError { message });
        }

        // `attempt(f)`: the boundary-recovery form. `f()` runs; a raise
        // inside it becomes `Err(message)` and any other outcome `Ok(value)`
        // — so a long-lived loop answers "500" instead of "goodbye". Control
        // flow (`return`, `break`, `?`) passes through untouched: it is not
        // a failure, and the enclosing construct owns it.
        if name == "attempt" {
            if arguments.len() != 1 {
                return Err(InterpreterError::ArityMismatch {
                    expected: 1,
                    got: arguments.len(),
                });
            }
            if !matches!(arguments[0], Value::Function(_) | Value::Builtin(_)) {
                return Err(InterpreterError::TypeError {
                    message: format!(
                        "attempt: expected a function, got {}",
                        arguments[0].type_name()
                    ),
                });
            }
            crate::errtrace::begin();
            // A Rust panic inside is this attempt's Err too ("internal
            // error: …"), not the end of the process.
            return match interpreter.call_function_contained(
                arguments[0].clone(),
                Vec::new(),
                "attempt",
            ) {
                Ok(value) => Ok(Value::Ok(Box::new(value))),
                Err(e) if crate::interpreter::Interpreter::is_control_signal(&e) => Err(e),
                Err(e) => {
                    interpreter.clear_pending_error();
                    let message = strip_error_prefixes(&e.to_string());
                    // Where it went, for `runtime.last_error()`.
                    crate::errtrace::caught(&message);
                    Ok(Value::Err(Box::new(Value::String(std::sync::Arc::new(
                        message,
                    )))))
                }
            };
        }

        // `testing.snapshot(name, value)`: the value's `show` form against
        // `__snapshots__/<name>.snap` beside the file under test — written
        // on the first run, compared after, refreshed when
        // OLANG_UPDATE_SNAPSHOTS is set. Lives here for the file's path.
        if name == "testing.snapshot" {
            return testing_snapshot(arguments, interpreter);
        }
        // `testing.snapshot_dir()`: where snapshots of the file under test
        // live, for a library keeping its own kind (a UI framework's pixels).
        // `testing.snapshot_failed(info)`: a library that compares its own
        // snapshots (a UI framework's pixels) says one differs, for `olang test
        // --format json`'s `snapshot` event. Nothing otherwise.
        if name == "testing.snapshot_failed" {
            if arguments.len() != 1 {
                return Err(InterpreterError::runtime(format!(
                    "testing.snapshot_failed expects 1 argument (the snapshot's facts), got {}",
                    arguments.len()
                )));
            }
            if let Some(info) = arguments.first() {
                // a relative path is the test file's folder's, whatever
                // folder the run stands in
                let beside = snapshot_dir(interpreter).parent().map(|d| d.to_path_buf());
                crate::tools::test_events::note_snapshot(info, beside.as_deref());
            }
            return Ok(Value::Unit);
        }
        if name == "testing.snapshot_dir" {
            if !arguments.is_empty() {
                return Err(InterpreterError::runtime(format!(
                    "testing.snapshot_dir expects no arguments, got {}",
                    arguments.len()
                )));
            }
            return Ok(Value::String(std::sync::Arc::new(
                snapshot_dir(interpreter).to_string_lossy().to_string(),
            )));
        }

        // Handle testing functions
        if let Some(testing_function) = name.strip_prefix("testing.") {
            // Remove "testing." prefix
            return crate::stdlib::testing::call_testing_function(testing_function, arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string()));
        }

        // OVM extension modules (ods, ...): "<module>.<func>" dispatches
        // through the module registry. After the fixed prefixes above so
        // no existing module name can be shadowed.
        // `by.apply(fn)`: one call of the function per group, on this
        // tier; the groups and the combining are the module's.
        if name == "ods.apply" && arguments.len() == 2 && crate::ods::apply_callable(&arguments[1])
        {
            let (groups, state) = crate::ods::apply_groups(&arguments)
                .map_err(|message| InterpreterError::RuntimeError { message })?;
            let mut results = Vec::with_capacity(groups.len());
            for g in groups {
                results.push(interpreter.call_function_optimized(&arguments[1], vec![g])?);
            }
            return crate::ods::apply_finish(state, results)
                .map_err(|message| InterpreterError::RuntimeError { message });
        }
        if let Some((module_name, module_function)) = name.split_once('.')
            && let Some(module) = crate::native::module_named(module_name)
        {
            // A short call takes its trailing defaults (`ods.head(f)`,
            // `stats.norm.cdf(1.96)`): the signature's, on both tiers.
            crate::native_sig::fill_defaults(name, &mut arguments);
            return module
                .dispatch(module_function, arguments)
                .map_err(|message| InterpreterError::RuntimeError { message });
        }

        match name {
            // The bare assertion forms. The grammar rewrites
            // `assert_eq(...)` to a dedicated statement everywhere a
            // STATEMENT can stand — but a match arm, a lambda body, or
            // any other expression position parses it as an ordinary
            // call, which used to die with "Undefined variable:
            // assert_eq". These builtins give that call the identical
            // raising semantics, so an assertion works wherever a call
            // does.
            "assert_eq" | "assert_ne" => {
                if arguments.len() < 2 {
                    return Err(InterpreterError::RuntimeError {
                        message: format!("{} expects (actual, expected, message?)", name),
                    });
                }
                let equal = crate::interpreter::ops::assert_eq_holds(&arguments[0], &arguments[1]);
                let want_equal = name == "assert_eq";
                if equal != want_equal {
                    crate::tools::test_events::note_values(name, &arguments[1], &arguments[0]);
                    let message = arguments
                        .get(2)
                        .and_then(|m| match m {
                            Value::String(s) => Some(s.as_str().to_string()),
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            format!(
                                "Assertion failed: {} {} {}",
                                crate::interpreter::ops::assert_form(&arguments[0]),
                                if want_equal { "!=" } else { "==" },
                                crate::interpreter::ops::assert_form(&arguments[1])
                            )
                        });
                    return Err(InterpreterError::RuntimeError { message });
                }
                Ok(Value::Unit)
            }
            "assert_close" => {
                if arguments.len() < 3 {
                    return Err(InterpreterError::RuntimeError {
                        message: "assert_close expects (actual, expected, tolerance, message?)"
                            .to_string(),
                    });
                }
                let num = |v: &Value, which: &str| match v {
                    Value::Integer(i) => Ok(*i as f64),
                    Value::Float(f) => Ok(*f),
                    other => Err(InterpreterError::RuntimeError {
                        message: format!(
                            "assert_close: {} must be a number, got {}",
                            which,
                            other.type_name()
                        ),
                    }),
                };
                let actual = num(&arguments[0], "actual")?;
                let expected = num(&arguments[1], "expected")?;
                let tolerance = num(&arguments[2], "tolerance")?;
                if tolerance < 0.0 {
                    return Err(InterpreterError::RuntimeError {
                        message: format!(
                            "assert_close: tolerance must be non-negative, got {}",
                            crate::ast::format_float(tolerance)
                        ),
                    });
                }
                // A NaN on either side compares false and fails the
                // assertion (with the difference rendered as NaN), the
                // same direction every comparison in the language takes.
                let difference = (actual - expected).abs();
                if difference.is_nan() || difference > tolerance {
                    let message = arguments
                        .get(3)
                        .and_then(|m| match m {
                            Value::String(s) => Some(s.as_str().to_string()),
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            format!(
                                "Assertion failed: {} is not within {} of {} (difference {:?})",
                                crate::interpreter::ops::assert_form(&arguments[0]),
                                crate::interpreter::ops::assert_form(&arguments[2]),
                                crate::interpreter::ops::assert_form(&arguments[1]),
                                difference
                            )
                        });
                    return Err(InterpreterError::RuntimeError { message });
                }
                Ok(Value::Unit)
            }
            "assert" | "assert_true" | "assert_false" => {
                let Some(first) = arguments.first() else {
                    return Err(InterpreterError::RuntimeError {
                        message: format!("{} expects (condition, message?)", name),
                    });
                };
                let truthy = matches!(first, Value::Boolean(true));
                let want = name != "assert_false";
                if truthy != want {
                    let message = arguments
                        .get(1)
                        .and_then(|m| match m {
                            Value::String(s) => Some(s.as_str().to_string()),
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            format!(
                                "Assertion failed: {}",
                                crate::interpreter::ops::assert_form(first)
                            )
                        });
                    return Err(InterpreterError::RuntimeError { message });
                }
                Ok(Value::Unit)
            }
            "println" => builtins.println(arguments),
            "eprintln" => Self::eprint_values(arguments, true),
            "eprint" => {
                if arguments.len() != 1 {
                    return Err(InterpreterError::ArityMismatch {
                        expected: 1,
                        got: arguments.len(),
                    });
                }
                Self::eprint_values(arguments, false)
            }
            "raise" => Self::raise(arguments),
            "print" => builtins.print(arguments),
            "map" => builtins.map(arguments, interpreter),
            "filter" => builtins.filter(arguments, interpreter),
            "par_map" => builtins.par_map(arguments, interpreter),
            "par_filter" => builtins.par_filter(arguments, interpreter),
            "reduce" => builtins.reduce(arguments, interpreter),
            "fold" => builtins.fold(arguments, interpreter),
            "len" => builtins.len(arguments),
            "head" => builtins.head(arguments),
            "first" => builtins.first_or_last(arguments, true),
            "last" => builtins.first_or_last(arguments, false),
            "tail" => builtins.tail(arguments),
            "cons" => builtins.cons(arguments),
            "to_string" => builtins.to_string(arguments),
            "to_int" => builtins.to_int(arguments),
            "to_float" => builtins.to_float(arguments),
            "range" => builtins.range(arguments),
            "zip" => builtins.zip(arguments),
            "typeof" => builtins.type_of(arguments),
            "hash" => {
                if arguments.len() != 1 {
                    return Err(InterpreterError::ArityMismatch {
                        expected: 1,
                        got: arguments.len(),
                    });
                }
                crate::value_hash::hash_value(&arguments[0])
                    .map(Value::Integer)
                    .map_err(InterpreterError::runtime)
            }
            "same" => {
                if arguments.len() != 2 {
                    return Err(InterpreterError::ArityMismatch {
                        expected: 2,
                        got: arguments.len(),
                    });
                }
                Ok(Value::Boolean(arguments[0].same(&arguments[1])))
            }
            "implements" => {
                if arguments.len() != 2 {
                    return Err(InterpreterError::ArityMismatch {
                        expected: 2,
                        got: arguments.len(),
                    });
                }
                let trait_name = match &arguments[1] {
                    Value::String(s) => s.to_string(),
                    other => {
                        return Err(InterpreterError::TypeError {
                            message: format!(
                                "implements: second argument must be a trait name string, got {}",
                                other.type_name()
                            ),
                        });
                    }
                };
                Ok(Value::Boolean(
                    interpreter.value_implements(&arguments[0], &trait_name),
                ))
            }
            "reverse" => builtins.reverse(arguments),
            "sort" => builtins.sort(arguments),
            "join" => builtins.join(arguments),
            "split" => builtins.split(arguments),
            "contains" => builtins.contains(arguments),
            "sum" => builtins.sum(arguments),
            "average" => builtins.average(arguments),
            "min" => builtins.min_value(arguments),
            "max" => builtins.max_value(arguments),
            "clamp" => builtins.clamp(arguments),
            "abs" => crate::stdlib::math::call_math_function("abs", arguments)
                .map_err(|e| InterpreterError::runtime(e.to_string())),
            "all" | "any" => {
                crate::stdlib::collections::call_collections_function(name, arguments, interpreter)
            }
            "flatten" => builtins.flatten(arguments),
            "chunk" => builtins.chunk(arguments),
            "enumerate" => builtins.enumerate_list(arguments),
            "find" => builtins.find(arguments, interpreter),
            "starts_with" => builtins.starts_with(arguments),
            "ends_with" => builtins.ends_with(arguments),
            "group_by" => builtins.group_by(arguments, interpreter),
            "set_parallel" => builtins.set_parallel(arguments),
            "take" => builtins.take_lazy(arguments, interpreter),
            "skip" => builtins.skip_lazy(arguments, interpreter),
            "drop" => builtins.skip_lazy(arguments, interpreter),
            "concat" => builtins.concat_lazy(arguments, interpreter),
            "map_filtered" => builtins.map_filtered(arguments, interpreter),
            "show" => builtins.show(arguments),
            "entries" => builtins.entries(arguments),
            "map_get" => builtins.map_get(arguments),
            "map_get_or" => builtins.map_get_or(arguments),
            "map_get_in" => builtins.map_get_in(arguments, "map_get_in"),
            "map_set_in" => builtins.map_set_in(arguments),
            "map_update" => builtins.map_update(arguments, interpreter),
            crate::parser::SPREAD_BUILTIN => builtins.spread(arguments),
            crate::parser::INDEX_SET_BUILTIN => Self::index_set(arguments),
            crate::parser::INDEX_SET_IN_BUILTIN => Self::index_set_in(arguments),
            crate::parser::SLICE_BUILTIN => Self::slice(arguments),
            crate::parser::MATMUL_BUILTIN => match arguments.as_slice() {
                [a, b] => crate::native::matmul(a, b)
                    .map_err(|message| InterpreterError::RuntimeError { message }),
                _ => Err(InterpreterError::ArityMismatch {
                    expected: 2,
                    got: arguments.len(),
                }),
            },
            "map_set" => builtins.map_set(arguments),
            "map_has_key" => builtins.map_has_key(arguments),
            "map_keys" => builtins.map_keys(arguments),
            "map_values" => builtins.map_values(arguments),
            "map_remove" => builtins.map_remove(arguments),
            "map_len" => builtins.map_len(arguments),
            "map_clear" => builtins.map_clear(arguments),
            "map_merge" => builtins.map_merge(arguments),
            "unwrap" => builtins.unwrap_result(arguments),
            "unwrap_or" => builtins.unwrap_or(arguments),
            "unwrap_or_else" => builtins.unwrap_or_else(arguments, interpreter),
            "is_ok" => builtins.is_ok(arguments),
            "is_err" => builtins.is_err(arguments),
            "result_map" => builtins.result_map(arguments, interpreter),
            "result_map_err" => builtins.result_map_err(arguments, interpreter),
            _ => Err(InterpreterError::RuntimeError {
                message: format!("Unknown builtin function: {}", name),
            }),
        }
    }

    /// `raise(message)`: a runtime error with `message` as its text,
    /// intact — what `attempt` answers as `Err(message)` and what an
    /// uncaught one prints. A value other than a String is raised as
    /// `show` writes it.
    fn raise(args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }
        let message = match &args[0] {
            Value::String(s) => s.as_str().to_string(),
            other => format!("{}", other),
        };
        Err(InterpreterError::RuntimeError { message })
    }

    /// `eprint` and `eprintln`: as `print` and `println` render, to
    /// standard error (in the browser, beside the output).
    fn eprint_values(args: Vec<Value>, newline: bool) -> Result<Value, InterpreterError> {
        let mut text = args
            .iter()
            .map(|arg| match arg {
                Value::String(s) => s.as_str().to_string(),
                _ => format!("{}", arg),
            })
            .collect::<Vec<String>>()
            .join(" ");
        if newline {
            text.push('\n');
        }
        crate::output::emit_err(&text);
        Ok(Value::Unit)
    }

    fn println(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.is_empty() {
            crate::output::emit_line("");
        } else {
            // Force evaluation of any lazy values before printing
            let output = args
                .iter()
                .map(|arg| match arg {
                    // Print raw string content without quotes for a nicer UX
                    Value::String(s) => s.as_str().to_string(),
                    _ => format!("{}", arg),
                })
                .collect::<Vec<String>>()
                .join(" ");
            crate::output::emit_line(&output);
        }
        Ok(Value::Unit)
    }

    fn print(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::String(s) => crate::output::emit(s.as_str()),
            other => crate::output::emit(&format!("{}", other)),
        }
        Ok(Value::Unit)
    }

    fn map(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let list = &args[0];
        let function = &args[1];

        // Work with references instead of copying the entire list
        let list_ref = match list {
            Value::List(items) => items.as_ref(),
            Value::Range {
                start,
                end,
                inclusive,
            } => {
                // For ranges, we still need to materialize, but only once
                let end_val = if *inclusive {
                    end.saturating_add(1)
                } else {
                    *end
                };
                let range_size = end_val.saturating_sub(*start).max(0) as usize;

                // MEMORY MONITORING: Check if range is too large before creating
                if range_size > 10_000_000 {
                    return Err(InterpreterError::RuntimeError {
                        message: format!(
                            "Range size ({}) too large, this could cause memory issues. Maximum range size is 10000000.",
                            range_size
                        ),
                    });
                }

                // The VM iterates a range itself: no boxed materialization,
                // a typed result, and a constant kernel is a fill.
                if let Some(result) =
                    interpreter.tier_hof_range("map", function, *start, *end, *inclusive)
                {
                    return result;
                }
                let range_vec: Vec<Value> = (*start..end_val).map(Value::Integer).collect();

                return Self::process_map_range(range_vec, function, interpreter);
            }
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "map: first argument must be a list or range".to_string(),
                });
            }
        };

        // A provably pure kernel over a large list fans out automatically:
        // pure + order-preserving concat means the result is bit-identical
        // to the sequential one, so the only observable difference is the
        // wall clock. Anything the purity walk cannot vouch for — a user
        // function, an effect, an unknown construct — stays sequential.
        if Self::auto_parallel_eligible(list_ref.len(), function, interpreter) {
            let results = Self::parallel_apply(list_ref, function, interpreter)?;
            return Ok(Value::List(results.into()));
        }

        // The whole loop on the compiled tier when it will take it: one
        // list conversion in, one native loop, one conversion out — where
        // the per-element route pays a full boundary per item.
        if let Some(result) = interpreter.tier_hof("map", function, list_ref) {
            return result;
        }

        let mut result = Vec::with_capacity(list_ref.len());
        for item in list_ref.iter() {
            let value = interpreter.call_function_optimized(function, vec![item.clone()])?;
            result.push(value);
        }

        Ok(Value::List(result.into()))
    }

    fn process_map_range(
        range_vec: Vec<Value>,
        function: &Value,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if Self::auto_parallel_eligible(range_vec.len(), function, interpreter) {
            let results = Self::parallel_apply(&range_vec, function, interpreter)?;
            return Ok(Value::List(results.into()));
        }
        if let Some(result) = interpreter.tier_hof("map", function, &range_vec) {
            return result;
        }
        let mut result = Vec::with_capacity(range_vec.len());
        for item in range_vec.iter() {
            let value = interpreter.call_function_optimized(function, vec![item.clone()])?;
            result.push(value);
        }
        Ok(Value::List(result.into()))
    }

    fn process_filter_range(
        range_vec: Vec<Value>,
        function: &Value,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if Self::auto_parallel_eligible(range_vec.len(), function, interpreter) {
            let verdicts = Self::parallel_apply(&range_vec, function, interpreter)?;
            let kept: Vec<Value> = range_vec
                .into_iter()
                .zip(verdicts)
                .filter_map(|(item, v)| matches!(v, Value::Boolean(true)).then_some(item))
                .collect();
            return Ok(Value::List(kept.into()));
        }
        let mut result = Vec::with_capacity(range_vec.len());
        for item in range_vec.iter() {
            let pred = interpreter.call_function_optimized(function, vec![item.clone()])?;
            if let Value::Boolean(true) = pred {
                result.push(item.clone())
            }
        }
        Ok(Value::List(result.into()))
    }

    fn filter(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let list = &args[0];
        let function = &args[1];

        // Work with references instead of copying the entire list
        let list_ref = match list {
            Value::List(items) => items.as_ref(),
            Value::Range {
                start,
                end,
                inclusive,
            } => {
                // For ranges, we still need to materialize, but only once
                let end_val = if *inclusive {
                    end.saturating_add(1)
                } else {
                    *end
                };
                let range_size = end_val.saturating_sub(*start).max(0) as usize;

                // MEMORY MONITORING: Check if range is too large before creating
                if range_size > 10_000_000 {
                    return Err(InterpreterError::RuntimeError {
                        message: format!(
                            "Range size ({}) too large, this could cause memory issues. Maximum range size is 10000000.",
                            range_size
                        ),
                    });
                }

                if let Some(result) =
                    interpreter.tier_hof_range("filter", function, *start, *end, *inclusive)
                {
                    return result;
                }
                let range_vec: Vec<Value> = (*start..end_val).map(Value::Integer).collect();
                return Self::process_filter_range(range_vec, function, interpreter);
            }
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "filter: first argument must be a list or range".to_string(),
                });
            }
        };

        // Same auto-parallel rule as map: a provably pure predicate over a
        // large list computes verdicts across cores; the zip preserves
        // order, so the kept set is identical to the sequential one.
        if Self::auto_parallel_eligible(list_ref.len(), function, interpreter) {
            let verdicts = Self::parallel_apply(list_ref, function, interpreter)?;
            let kept: Vec<Value> = list_ref
                .iter()
                .zip(verdicts)
                .filter_map(|(item, v)| matches!(v, Value::Boolean(true)).then(|| item.clone()))
                .collect();
            return Ok(Value::List(kept.into()));
        }

        if let Some(result) = interpreter.tier_hof("filter", function, list_ref) {
            return result;
        }

        let mut result = Vec::with_capacity(list_ref.len());
        for item in list_ref.iter() {
            let pred = interpreter.call_function_optimized(function, vec![item.clone()])?;
            if let Value::Boolean(true) = pred {
                result.push(item.clone())
            }
        }

        Ok(Value::List(result.into()))
    }

    /// Materialize `par_map`/`par_filter`'s first argument, mirroring the
    /// sequential builtins' checks and messages.
    fn parallel_input(op: &str, value: &Value) -> Result<Vec<Value>, InterpreterError> {
        match value {
            Value::List(items) => Ok(items.as_ref().to_vec()),
            Value::Range {
                start,
                end,
                inclusive,
            } => {
                let end_val = if *inclusive {
                    end.saturating_add(1)
                } else {
                    *end
                };
                let range_size = end_val.saturating_sub(*start).max(0) as usize;
                if range_size > 10_000_000 {
                    return Err(InterpreterError::RuntimeError {
                        message: format!(
                            "Range size ({}) too large, this could cause memory issues. Maximum range size is 10000000.",
                            range_size
                        ),
                    });
                }
                Ok((*start..end_val).map(Value::Integer).collect())
            }
            _ => Err(InterpreterError::TypeError {
                message: format!("{}: first argument must be a list or range", op),
            }),
        }
    }

    /// Apply `function` to every item, fanning contiguous chunks out to one
    /// interpreter clone per worker thread (this is the fix for why `map`
    /// went sequential: cloning per *element* was ruinous; cloning per
    /// *worker* is O(cores) and im-map clones are cheap). Order is
    /// preserved. On error, the one reported is the error the sequential
    /// twin would have hit first (lowest index) — but unlike the sequential
    /// twin, later elements may already have been evaluated.
    ///
    /// Every chunk runs on a clone — including the single-threaded
    /// fallback — so `function` always sees spawn's snapshot semantics:
    /// mutations to enclosing state never reach the caller, on any machine.
    /// Auto-parallel threshold: below this, thread fan-out costs more
    /// than it returns even for free kernels (measured crossover ~50k on
    /// an M5 Pro with the cheapest possible kernel; heavier kernels win
    /// earlier, so the conservative bound is taken from the cheapest).
    const AUTO_PAR_MIN: usize = 50_000;

    /// May this map/filter fan out automatically? Requires: enough
    /// elements, parallelism enabled, not macro expansion (threads are
    /// banned there), not a coverage run (workers do not record), and a
    /// kernel PROVABLY pure — in which case the parallel result is
    /// bit-identical to the sequential one, so the fan-out is invisible:
    /// same values, same order, same first error, nothing recorded,
    /// nothing gated, tier agreement untouched.
    fn auto_parallel_eligible(
        len: usize,
        function: &Value,
        interpreter: &crate::interpreter::Interpreter,
    ) -> bool {
        let r = len >= Self::AUTO_PAR_MIN
            && crate::parallel::get_config().enabled
            && crate::parallel::get_config().max_threads > 1
            && !interpreter.in_meta_mode()
            && !interpreter.coverage_active()
            && !crate::sim::in_world()
            && Self::kernel_provably_pure(function);
        // OLANG_DEBUG_AUTOPAR=1 answers "why didn't this parallelize?"
        if std::env::var("OLANG_DEBUG_AUTOPAR").is_ok() {
            eprintln!(
                "autopar? len={} enabled={} thr={} meta={} cov={} pure={} -> {}",
                len,
                crate::parallel::get_config().enabled,
                crate::parallel::get_config().max_threads,
                interpreter.in_meta_mode(),
                interpreter.coverage_active(),
                Self::kernel_provably_pure(function),
                r
            );
        }
        r
    }

    /// Conservative purity proof over a kernel's AST, cached by body
    /// identity. The rule is a WHITELIST: anything not recognized — an
    /// unknown construct, a call to any user function, a builtin outside
    /// the pure set — is impure, and the operation stays sequential. A
    /// false negative costs a missed speedup; a false positive would
    /// reorder observable effects, so the walk only ever errs sequential.
    #[doc(hidden)]
    pub fn kernel_provably_pure(function: &Value) -> bool {
        use std::collections::HashMap;
        use std::sync::{LazyLock, Mutex, Weak};
        // Address alone is not identity: a freed body's allocation can be
        // reused, handing a new kernel a stale verdict (this happened —
        // an effectful lambda inherited `pure` from a dead one at the
        // same address). The Weak upgrade + ptr_eq is the same liveness
        // discipline the HOF cache uses.
        type VerdictCache = HashMap<usize, (Weak<crate::ast::Expr>, bool)>;
        static VERDICTS: LazyLock<Mutex<VerdictCache>> =
            LazyLock::new(|| Mutex::new(HashMap::new()));
        let Value::Function(f) = function else {
            return false;
        };
        let key = std::sync::Arc::as_ptr(&f.body) as usize;
        if let Some((live, v)) = VERDICTS.lock().unwrap().get(&key)
            && let Some(body) = live.upgrade()
            && std::sync::Arc::ptr_eq(&body, &f.body)
        {
            return *v;
        }
        let verdict = Self::expr_is_pure(&f.body);
        let mut cache = VERDICTS.lock().unwrap();
        if cache.len() >= 1024 {
            cache.retain(|_, (w, _)| w.strong_count() > 0);
        }
        cache.insert(key, (std::sync::Arc::downgrade(&f.body), verdict));
        verdict
    }

    /// Builtins a pure kernel may call bare. Every entry computes a value
    /// from its arguments and touches nothing else — no I/O, no clock, no
    /// randomness, no thread-confined state, no stdout.
    const PURE_KERNEL_CALLS: &'static [&'static str] = &[
        "len",
        "show",
        "to_string",
        "to_int",
        "to_float",
        "typeof",
        "same",
        "hash",
        "head",
        "tail",
        "cons",
        "concat",
        "reverse",
        "sort",
        "take",
        "skip",
        "flatten",
        "zip",
        "enumerate",
        "chunk",
        "range",
        "sum",
        "min",
        "max",
        "average",
        "contains",
        "split",
        "join",
        "starts_with",
        "ends_with",
        "is_ok",
        "is_err",
        "unwrap",
        "unwrap_or",
        "clamp",
        "map_get",
        "map_get_or",
        "map_get_in",
        "map_set_in",
        "map_update",
        "__spread",
        "map_has_key",
        "map_keys",
        "map_values",
        "map_len",
        "map_set",
        "map_remove",
        "map_merge",
        "map_clear",
        "entries",
        "implements",
        "map",
        "filter",
        "fold",
        "reduce",
        "find",
        "map_filtered",
    ];

    /// Modules whose every function is pure computation.
    const PURE_KERNEL_MODULES: &'static [&'static str] = &[
        "math", "str", "json", "toml", "base64", "re", "col", "bigint",
    ];

    fn call_target_is_pure(callee: &crate::ast::Expr) -> bool {
        use crate::ast::Expr;
        match callee {
            Expr::Identifier(name) => Self::PURE_KERNEL_CALLS.contains(&name.as_str()),
            Expr::FieldAccess { object, field: _ } => matches!(
                object.as_ref(),
                Expr::Identifier(m) if Self::PURE_KERNEL_MODULES.contains(&m.as_str())
            ),
            Expr::Lambda { body, .. } => Self::expr_is_pure(body),
            _ => false,
        }
    }

    fn stmt_is_pure(stmt: &crate::ast::Statement) -> bool {
        use crate::ast::Statement;
        match stmt.unwrapped() {
            Statement::Expression(e) => Self::expr_is_pure(e),
            Statement::LetDecl(l) => l.value.as_ref().is_none_or(Self::expr_is_pure),
            _ => false,
        }
    }

    pub(crate) fn expr_is_pure(e: &crate::ast::Expr) -> bool {
        use crate::ast::{Argument, Expr};
        match e {
            Expr::Integer(_) | Expr::Float(_) | Expr::String(_) | Expr::Boolean(_) => true,
            Expr::Identifier(_) => true,
            // The slot-resolution pass rewrites identifiers into resolved
            // references; a resolved read is as pure as the name it was.
            Expr::LocalRef { .. } => true,
            Expr::List(items) => items.iter().all(Self::expr_is_pure),
            Expr::Tuple(items) => items.iter().all(Self::expr_is_pure),
            Expr::Range { start, end, .. } => Self::expr_is_pure(start) && Self::expr_is_pure(end),
            Expr::BinaryOp { left, right, .. } => {
                Self::expr_is_pure(left) && Self::expr_is_pure(right)
            }
            Expr::UnaryOp { operand, .. } => Self::expr_is_pure(operand),
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                Self::expr_is_pure(condition)
                    && Self::expr_is_pure(then_branch)
                    && else_branch.as_deref().is_none_or(Self::expr_is_pure)
            }
            Expr::Match { value, arms } => {
                Self::expr_is_pure(value)
                    && arms.iter().all(|arm| {
                        arm.guard.as_deref().is_none_or(Self::expr_is_pure)
                            && Self::expr_is_pure(&arm.expression)
                    })
            }
            Expr::Block(stmts) => stmts.iter().all(Self::stmt_is_pure),
            Expr::Call { callee, arguments } => {
                Self::call_target_is_pure(callee)
                    && arguments.iter().all(|a| match a {
                        Argument::Positional(e) => Self::expr_is_pure(e),
                        Argument::Named { value, .. } => Self::expr_is_pure(value),
                    })
            }
            Expr::Pipeline { left, right } => {
                Self::expr_is_pure(left)
                    && match right.as_ref() {
                        Expr::Call { callee, arguments } => {
                            Self::call_target_is_pure(callee)
                                && arguments.iter().all(|a| match a {
                                    Argument::Positional(e) => Self::expr_is_pure(e),
                                    Argument::Named { value, .. } => Self::expr_is_pure(value),
                                })
                        }
                        other => Self::call_target_is_pure(other),
                    }
            }
            Expr::Lambda { body, .. } => Self::expr_is_pure(body),
            Expr::FieldAccess { object, .. } => Self::expr_is_pure(object),
            Expr::Index { object, index } => {
                Self::expr_is_pure(object) && Self::expr_is_pure(index)
            }
            Expr::TemplateString { parts } => parts.iter().all(|p| match p {
                crate::ast::TemplatePart::Literal(_) => true,
                crate::ast::TemplatePart::Interpolation(e) => Self::expr_is_pure(e),
            }),
            Expr::ResultOk(inner) | Expr::ResultErr(inner) | Expr::Try(inner) => {
                Self::expr_is_pure(inner)
            }
            Expr::StructLiteral(lit) => lit.fields.iter().all(|f| Self::expr_is_pure(&f.value)),
            Expr::AnonymousObject { fields } => fields.iter().all(|f| Self::expr_is_pure(&f.value)),
            Expr::MapLiteral { entries } => entries
                .iter()
                .all(|e| Self::expr_is_pure(&e.key) && Self::expr_is_pure(&e.value)),
            Expr::ForLoop { iterable, body, .. } => {
                Self::expr_is_pure(iterable) && Self::expr_is_pure(body)
            }
            Expr::WhileLoop { condition, body } => {
                Self::expr_is_pure(condition) && Self::expr_is_pure(body)
            }
            Expr::Loop { body } => Self::expr_is_pure(body),
            Expr::Assignment { value, .. } | Expr::LocalAssign { value, .. } => {
                Self::expr_is_pure(value)
            }
            // Everything else — spawn, par for, macro remnants, constructs
            // this walk does not know — is impure by default.
            _ => false,
        }
    }

    fn parallel_apply(
        items: &[Value],
        function: &Value,
        interpreter: &crate::interpreter::Interpreter,
    ) -> Result<Vec<Value>, InterpreterError> {
        if items.is_empty() {
            return Ok(Vec::new());
        }

        #[cfg(feature = "native")]
        {
            let cfg = crate::parallel::get_config();
            // `set_parallel(false)` must actually disable the fan-out; the
            // flag used to be ignored here, so it never did.
            // In a simulated world, in order on this thread: one task
            // runs at a time there, and the world's order is the seed's.
            let workers = if cfg.enabled && !crate::sim::in_world() {
                cfg.max_threads.clamp(1, items.len())
            } else {
                1
            };
            if workers > 1 {
                let chunk_size = items.len().div_ceil(workers);
                // the caller's frames, carried onto each worker so its
                // samples and allocations name where the map was called
                let inherited = crate::profile::inherit();
                let inherited = &inherited;
                let joined: Vec<Result<Vec<Value>, (usize, InterpreterError)>> =
                    std::thread::scope(|scope| {
                        let handles: Vec<_> = items
                            .chunks(chunk_size)
                            .enumerate()
                            .map(|(chunk_idx, chunk)| {
                                let mut worker = interpreter.thread_safe_clone();
                                if std::env::var("OLANG_DEBUG_AUTOPAR").is_ok() && chunk_idx == 0 {
                                    eprintln!(
                                        "worker tier present: {}",
                                        worker.bytecode_tier_present()
                                    );
                                }
                                // A per-worker copy of the kernel with fresh
                                // body/closure Arcs: every call verifies the
                                // HOF cache through those Arcs' weak counts,
                                // and twelve cores sharing one kernel value
                                // serialize on its atomics. Localizing makes
                                // them core-local — measured 10x on a cheap
                                // lambda kernel.
                                let function = match function {
                                    Value::Function(f) => {
                                        Value::Function(std::sync::Arc::new(f.thread_localized()))
                                    }
                                    other => other.clone(),
                                };
                                scope.spawn(move || {
                                    let _frames = inherited.as_ref().map(|f| f.enter());
                                    // Whole-chunk native first: one boundary
                                    // per chunk instead of one per element.
                                    // parallel_apply is always map-shaped
                                    // (filter zips verdicts afterwards), so
                                    // "map" is the right kernel either way.
                                    if let Some(result) = worker.tier_hof("map", &function, chunk) {
                                        return match result {
                                            Ok(Value::List(ref items)) => {
                                                Ok(items.as_ref().clone())
                                            }
                                            Ok(other) => Ok(vec![other]),
                                            Err(e) => Err((chunk_idx * chunk_size, e)),
                                        };
                                    }
                                    let mut out = Vec::with_capacity(chunk.len());
                                    for (i, item) in chunk.iter().enumerate() {
                                        match worker
                                            .call_function_optimized(&function, vec![item.clone()])
                                        {
                                            Ok(v) => out.push(v),
                                            Err(e) => return Err((chunk_idx * chunk_size + i, e)),
                                        }
                                    }
                                    if std::env::var("OLANG_DEBUG_AUTOPAR").is_ok()
                                        && chunk_idx == 0
                                    {
                                        eprintln!(
                                            "worker tier stats: {:?}",
                                            worker.bytecode_tier_stats()
                                        );
                                    }
                                    Ok(out)
                                })
                            })
                            .collect();
                        handles
                            .into_iter()
                            .map(|h| {
                                h.join().unwrap_or_else(|_| {
                                    Err((
                                        usize::MAX,
                                        InterpreterError::RuntimeError {
                                            message: "parallel worker thread panicked".to_string(),
                                        },
                                    ))
                                })
                            })
                            .collect()
                    });

                let mut chunks_ok = Vec::new();
                let mut first_err: Option<(usize, InterpreterError)> = None;
                for result in joined {
                    match result {
                        Ok(values) => chunks_ok.push(values),
                        Err((idx, e)) => {
                            if first_err.as_ref().is_none_or(|(seen, _)| idx < *seen) {
                                first_err = Some((idx, e));
                            }
                        }
                    }
                }
                if let Some((_, e)) = first_err {
                    return Err(e);
                }
                return Ok(chunks_ok.concat());
            }
        }

        // One core, or the playground (no threads): same snapshot
        // semantics on a single clone, and a worker's standing towards
        // the caller's cells.
        let _worker = crate::stdlib::cell::stand_in_worker();
        let mut worker = interpreter.thread_safe_clone();
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push(worker.call_function_optimized(function, vec![item.clone()])?);
        }
        Ok(out)
    }

    fn par_map(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let items = Self::parallel_input("par_map", &args[0])?;
        let results = Self::parallel_apply(&items, &args[1], interpreter)?;
        Ok(Value::List(results.into()))
    }

    fn par_filter(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let items = Self::parallel_input("par_filter", &args[0])?;
        let verdicts = Self::parallel_apply(&items, &args[1], interpreter)?;
        // Same acceptance rule as filter: keep on Boolean(true), drop on
        // anything else.
        let kept: Vec<Value> = items
            .into_iter()
            .zip(verdicts)
            .filter_map(|(item, verdict)| matches!(verdict, Value::Boolean(true)).then_some(item))
            .collect();
        Ok(Value::List(kept.into()))
    }

    /// `reduce(xs, f)`: `fold` from the first element, with no initial
    /// value; an empty list (or range) answers `()`.
    fn reduce(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let mut args = args.into_iter();
        let (Some(xs), Some(function)) = (args.next(), args.next()) else {
            unreachable!("two arguments checked")
        };
        match xs {
            Value::Range {
                start,
                end,
                inclusive,
            } => {
                let empty = if inclusive { start > end } else { start >= end };
                if empty {
                    return Ok(Value::Unit);
                }
                if start == end || (!inclusive && start.checked_add(1) == Some(end)) {
                    return Ok(Value::Integer(start));
                }
                self.fold(
                    vec![
                        Value::Range {
                            start: start + 1,
                            end,
                            inclusive,
                        },
                        Value::Integer(start),
                        function,
                    ],
                    interpreter,
                )
            }
            Value::List(ref items) => match items.split_first() {
                None => Ok(Value::Unit),
                Some((first, rest)) => self.fold(
                    vec![Value::List(rest.to_vec().into()), first.clone(), function],
                    interpreter,
                ),
            },
            _ => Err(InterpreterError::TypeError {
                message: "reduce: first argument must be a list".to_string(),
            }),
        }
    }

    fn fold(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 3 {
            return Err(InterpreterError::ArityMismatch {
                expected: 3,
                got: args.len(),
            });
        }
        // A range folds without being materialized: the VM's range kernel
        // threads the accumulator natively, and the interpreter's own loop
        // below walks the integers when the tier declines.
        if let Value::Range {
            start,
            end,
            inclusive,
        } = &args[0]
        {
            if let Some(result) = interpreter.tier_hof_range_with(
                "fold",
                &args[2],
                *start,
                *end,
                *inclusive,
                Some(&args[1]),
            ) {
                return result;
            }
            let end_val = if *inclusive {
                end.saturating_add(1)
            } else {
                *end
            };
            let mut acc = args[1].clone();
            let function = &args[2];
            let mut n = *start;
            while n < end_val {
                acc = interpreter.call_function(function.clone(), vec![acc, Value::Integer(n)])?;
                n += 1;
            }
            return Ok(acc);
        }
        let list_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "fold: first argument must be a list".to_string(),
                });
            }
        };
        let list = list_rc.as_ref();
        // The whole fold on the compiled tier when it will take it —
        // the accumulator threads natively instead of crossing the
        // boundary twice per element.
        if let Some(result) = interpreter.tier_hof_with("fold", &args[2], list, Some(&args[1])) {
            return result;
        }
        let mut acc = args[1].clone();
        let function = &args[2];
        for item in list.iter() {
            acc = interpreter.call_function(function.clone(), vec![acc, item.clone()])?;
        }
        Ok(acc)
    }

    fn len(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::List(items) => Ok(Value::Integer(items.len() as i64)),
            Value::String(s) => Ok(Value::Integer(s.chars().count() as i64)),
            Value::Tuple(items) => Ok(Value::Integer(items.len() as i64)),
            // A native value may declare a length (Bytes does); one that
            // doesn't keeps the error below.
            Value::Native(h) if h.0.length().is_some() => {
                Ok(Value::Integer(h.0.length().unwrap_or(0) as i64))
            }
            _ => Err(InterpreterError::TypeError {
                message: "len: argument must be a list, string, or tuple".to_string(),
            }),
        }
    }

    /// `first(xs)` / `last(xs)`: the first or last element of a list (or
    /// a tuple, or the character of a string), or `()` when it is empty —
    /// the read a negative index once made, with absence as `()`.
    fn first_or_last(&self, args: Vec<Value>, first: bool) -> Result<Value, InterpreterError> {
        let name = if first { "first" } else { "last" };
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }
        let pick = |items: &[Value]| {
            if first { items.first() } else { items.last() }
                .cloned()
                .unwrap_or(Value::Unit)
        };
        match &args[0] {
            Value::List(items) | Value::Tuple(items) => Ok(pick(items)),
            Value::String(s) => Ok(if first {
                s.chars().next()
            } else {
                s.chars().next_back()
            }
            .map(|c| Value::String(c.to_string().into()))
            .unwrap_or(Value::Unit)),
            // a byte, as `b[0]` reads it (OL-181)
            other if crate::stdlib::bytes::bytes_of(other).is_ok() => {
                let b = crate::stdlib::bytes::bytes_of(other).unwrap_or(&[]);
                Ok(if first { b.first() } else { b.last() }
                    .map(|&x| Value::Integer(x as i64))
                    .unwrap_or(Value::Unit))
            }
            other => Err(InterpreterError::TypeError {
                message: format!(
                    "{}: argument must be a list, tuple, string or Bytes, got {}",
                    name,
                    other.type_name()
                ),
            }),
        }
    }

    fn head(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::List(items) => {
                if items.is_empty() {
                    Err(InterpreterError::RuntimeError {
                        message: "head: cannot get head of empty list".to_string(),
                    })
                } else {
                    Ok(items[0].clone())
                }
            }
            _ => Err(InterpreterError::TypeError {
                message: "head: argument must be a list".to_string(),
            }),
        }
    }

    fn tail(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::List(items) => {
                if items.is_empty() {
                    Err(InterpreterError::RuntimeError {
                        message: "tail: cannot get tail of empty list".to_string(),
                    })
                } else {
                    Ok(Value::List(items[1..].to_vec().into()))
                }
            }
            _ => Err(InterpreterError::TypeError {
                message: "tail: argument must be a list".to_string(),
            }),
        }
    }

    fn cons(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let head = &args[0];
        let tail_rc = match &args[1] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "cons: second argument must be a list".to_string(),
                });
            }
        };
        let tail = tail_rc.as_ref();

        let mut new_list = vec![head.clone()];
        new_list.extend(tail.iter().cloned());
        Ok(Value::List(new_list.into()))
    }

    fn to_string(&self, mut args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        // A string is already its own text: `to_string("open")` is
        // `open`, not `"open"`. The quoted, escaped form is `show`'s job;
        // generic code that stringified values read from maps grew
        // quotes and stopped comparing equal.
        match args.swap_remove(0) {
            text @ Value::String(_) => Ok(text),
            other => Ok(Value::String(other.to_string().into())),
        }
    }

    fn to_int(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::Integer(n) => Ok(Value::Integer(*n)),
            // `as i64` saturates NaN to 0 and infinities to i64::MIN/MAX,
            // silently inventing a number. A non-finite float has no integer
            // value, so reject it instead.
            Value::Float(x) => {
                // Truncates toward zero; a Float whose integer part is
                // outside the Int range raises, as integer overflow does
                // (`as i64` saturated it to the largest Int).
                let t = x.trunc();
                if x.is_finite()
                    && (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&t)
                {
                    Ok(Value::Integer(t as i64))
                } else if x.is_finite() {
                    Err(InterpreterError::RuntimeError {
                        message: format!(
                            "to_int: {} is outside the Int range (bigint.of gives arbitrary precision)",
                            crate::ast::format_float(*x)
                        ),
                    })
                } else {
                    Err(InterpreterError::TypeError {
                        message: format!(
                            "to_int: cannot convert {} to an integer",
                            crate::ast::format_float(*x)
                        ),
                    })
                }
            }
            // Surrounding whitespace is no part of the number, as for
            // `str.parse_int`, the Result form of this (OL-382).
            Value::String(s) => s.trim().parse::<i64>().map(Value::Integer).map_err(|_| {
                InterpreterError::TypeError {
                    message: format!("Cannot convert string '{}' to integer", s),
                }
            }),
            _ => Err(InterpreterError::TypeError {
                message: "to_int: cannot convert value to integer".to_string(),
            }),
        }
    }

    fn to_float(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::Integer(n) => Ok(Value::Float(*n as f64)),
            Value::Float(x) => Ok(Value::Float(*x)),
            // Surrounding whitespace trimmed, as `str.parse_float` does.
            Value::String(s) => match s.trim().parse::<f64>() {
                // A Float is never inf or NaN: "1e999" is out of range.
                Ok(x) if x.is_nan() => Err(InterpreterError::TypeError {
                    message: format!("to_float: '{}' is not a number: a Float is never NaN", s),
                }),
                Ok(x) if !x.is_finite() => Err(InterpreterError::TypeError {
                    message: format!("to_float: '{}' is out of range for a float", s),
                }),
                Ok(x) => Ok(Value::Float(x)),
                Err(_) => Err(InterpreterError::TypeError {
                    message: format!("Cannot convert string '{}' to float", s),
                }),
            },
            _ => Err(InterpreterError::TypeError {
                message: "to_float: cannot convert value to float".to_string(),
            }),
        }
    }

    fn range(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        fn too_long(who: &str, n: i64) -> InterpreterError {
            InterpreterError::RuntimeError {
                message: format!(
                    "{}: {} elements is more than a list holds ({} at most)",
                    who,
                    n,
                    crate::builtin::MAX_BUILT_LEN
                ),
            }
        }
        match args.len() {
            1 => {
                // range(n) -> [0, 1, 2, ..., n-1]
                let end = match &args[0] {
                    Value::Integer(n) => *n,
                    _ => {
                        return Err(InterpreterError::TypeError {
                            message: "range: argument must be an integer".to_string(),
                        });
                    }
                };

                if end > crate::builtin::MAX_BUILT_LEN {
                    return Err(too_long("range", end));
                }
                range_list(0, end, 1)
            }
            2 => {
                // range(start, end) -> [start, start+1, ..., end-1]
                let start = match &args[0] {
                    Value::Integer(n) => *n,
                    _ => {
                        return Err(InterpreterError::TypeError {
                            message: "range: arguments must be integers".to_string(),
                        });
                    }
                };

                let end = match &args[1] {
                    Value::Integer(n) => *n,
                    _ => {
                        return Err(InterpreterError::TypeError {
                            message: "range: arguments must be integers".to_string(),
                        });
                    }
                };

                if end.saturating_sub(start) > crate::builtin::MAX_BUILT_LEN {
                    return Err(too_long("range", end.saturating_sub(start)));
                }
                range_list(start, end, 1)
            }
            3 => {
                // range(start, end, step) -> [start, start+step, start+2*step, ...]
                let start = match &args[0] {
                    Value::Integer(n) => *n,
                    _ => {
                        return Err(InterpreterError::TypeError {
                            message: "range: arguments must be integers".to_string(),
                        });
                    }
                };

                let end = match &args[1] {
                    Value::Integer(n) => *n,
                    _ => {
                        return Err(InterpreterError::TypeError {
                            message: "range: arguments must be integers".to_string(),
                        });
                    }
                };

                let step = match &args[2] {
                    Value::Integer(n) => *n,
                    _ => {
                        return Err(InterpreterError::TypeError {
                            message: "range: arguments must be integers".to_string(),
                        });
                    }
                };

                if step == 0 {
                    return Err(InterpreterError::RuntimeError {
                        message: "range: step cannot be zero".to_string(),
                    });
                }

                // the count, as i128 so no span or step overflows it
                let span = (end as i128 - start as i128) / step as i128;
                if span > crate::builtin::MAX_BUILT_LEN as i128 {
                    return Err(too_long("range", span.min(i64::MAX as i128) as i64));
                }
                // a step past i64's end stops the range (it wrapped round,
                // looping forever, before)
                range_list(start, end, step)
            }
            _ => Err(InterpreterError::ArityMismatch {
                expected: 2, // range takes 1 to 3 arguments; the error names 2
                got: args.len(),
            }),
        }
    }

    fn zip(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let list1_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "zip: arguments must be lists".to_string(),
                });
            }
        };
        let list1 = list1_rc.as_ref();

        let list2_rc = match &args[1] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "zip: arguments must be lists".to_string(),
                });
            }
        };
        let list2 = list2_rc.as_ref();

        let min_len = std::cmp::min(list1.len(), list2.len());
        let mut result = Vec::new();

        for i in 0..min_len {
            result.push(Value::Tuple(
                vec![list1[i].clone(), list2[i].clone()].into(),
            ));
        }

        Ok(Value::List(result.into()))
    }

    fn type_of(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        Ok(Value::String(args[0].type_name().into()))
    }

    fn reverse(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        let list_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "reverse: argument must be a list".to_string(),
                });
            }
        };
        let list = list_rc.as_ref();

        // Use parallel processing for larger lists
        if should_parallelize(list.len()) {
            // PARALLEL VERSION - collect in reverse order using parallel iterator
            let result: Vec<Value> =
                crate::parallel::install(|| list.par_iter().rev().cloned().collect());
            Ok(Value::List(result.into()))
        } else {
            // SEQUENTIAL VERSION for small lists
            let mut result = Vec::new();
            for item in list.iter().rev() {
                result.push(item.clone());
            }
            Ok(Value::List(result.into()))
        }
    }

    fn sort(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        let list_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "sort: argument must be a list".to_string(),
                });
            }
        };
        let list = list_rc.as_ref();

        // Sorting needs a total order over comparable elements. Numbers
        // (Int/Float) compare with each other and strings compare with
        // strings, but a list mixing numbers and strings (or containing
        // booleans, lists, structs, …) has no meaningful order — the old
        // comparator silently declared such pairs Equal and returned a
        // half-sorted list. Reject a heterogeneous list up front.
        #[derive(PartialEq)]
        enum SortClass {
            Numeric,
            Str,
            Tuple,
            List,
            Date,
            Other,
        }
        fn class_of(v: &Value) -> SortClass {
            match v {
                Value::Integer(_) | Value::Float(_) => SortClass::Numeric,
                Value::String(_) => SortClass::Str,
                Value::Tuple(_) => SortClass::Tuple,
                Value::List(_) => SortClass::List,
                v if crate::stdlib::dates::date_ordering(v, v).is_some() => SortClass::Date,
                _ => SortClass::Other,
            }
        }
        if let Some(first) = list.first() {
            let cls = class_of(first);
            if cls == SortClass::Other {
                return Err(InterpreterError::TypeError {
                    message: format!("sort: cannot compare values of type {}", first.type_name()),
                });
            }
            for item in list.iter() {
                if class_of(item) != cls {
                    return Err(InterpreterError::TypeError {
                        message: "sort: cannot compare values of different types (a list of numbers, of strings, of dates, of tuples or of lists)".to_string(),
                    });
                }
            }
        }

        let mut result: Vec<Value> = list.to_vec();

        // Tuples and lists order lexicographically, as `<` orders them
        // (OL-487); a pair `<` cannot order is its error. Dates order
        // chronologically by the same rule (OL-654).
        if list.first().is_some_and(|v| {
            matches!(
                class_of(v),
                SortClass::Tuple | SortClass::List | SortClass::Date
            )
        }) {
            let mut failure = None;
            result.sort_by(|a, b| match crate::interpreter::ops::value_ordering(a, b) {
                Ok(o) => o,
                Err(e) => {
                    failure.get_or_insert(e);
                    std::cmp::Ordering::Equal
                }
            });
            if let Some(InterpreterError::TypeError { message }) = failure {
                return Err(InterpreterError::TypeError {
                    message: format!("sort: {}", message),
                });
            }
            return Ok(Value::List(result.into()));
        }

        fn sort_cmp(a: &Value, b: &Value) -> std::cmp::Ordering {
            match (a, b) {
                // total_cmp (not partial_cmp) gives floats a *total* order:
                // partial_cmp returns None for NaN, and the old
                // unwrap_or(Equal) made NaN compare equal to everything,
                // which is inconsistent and leaves even the finite elements
                // unsorted. total_cmp keeps finite values correctly ordered
                // and sinks NaN to one end.
                (Value::Integer(x), Value::Integer(y)) => x.cmp(y),
                (Value::Float(x), Value::Float(y)) => x.total_cmp(y),
                (Value::String(x), Value::String(y)) => x.cmp(y),
                // exactly, as `<` orders them (OL-359)
                (Value::Integer(x), Value::Float(y)) => {
                    crate::interpreter::ops::int_float_cmp(*x, *y)
                        .unwrap_or_else(|| (*x as f64).total_cmp(y))
                }
                (Value::Float(x), Value::Integer(y)) => {
                    crate::interpreter::ops::int_float_cmp(*y, *x)
                        .map(std::cmp::Ordering::reverse)
                        .unwrap_or_else(|| x.total_cmp(&(*y as f64)))
                }
                _ => std::cmp::Ordering::Equal,
            }
        }

        // Parallel sort for larger lists; always sequential without rayon.
        #[cfg(feature = "native")]
        if should_parallelize(result.len()) {
            crate::parallel::install(|| result.par_sort_by(sort_cmp));
        } else {
            result.sort_by(sort_cmp);
        }
        #[cfg(not(feature = "native"))]
        result.sort_by(sort_cmp);

        Ok(Value::List(result.into()))
    }

    fn join(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let list_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "join: first argument must be a list".to_string(),
                });
            }
        };
        let list = list_rc.as_ref();

        let separator_rc = match &args[1] {
            Value::String(s) => s,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "join: second argument must be a string".to_string(),
                });
            }
        };
        let separator = separator_rc.as_ref();

        let result = list
            .iter()
            .map(|item| match item {
                // Render string elements by their content, not their quoted
                // debug form — `join(["a", "b"], ",")` is `a,b`, not `"a","b"`.
                Value::String(s) => s.as_ref().clone(),
                other => other.to_string(),
            })
            .collect::<Vec<String>>();
        Ok(Value::String(result.join(separator).into()))
    }

    fn split(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let string_rc = match &args[0] {
            Value::String(s) => s,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "split: first argument must be a string".to_string(),
                });
            }
        };
        let string = string_rc.as_ref();

        let separator_rc = match &args[1] {
            Value::String(s) => s,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "split: second argument must be a string".to_string(),
                });
            }
        };
        let separator = separator_rc.as_ref();

        let result = string
            .split(separator)
            .map(|s| Value::String(s.to_string().into()))
            .collect::<Vec<Value>>();
        Ok(Value::List(result.into()))
    }

    fn contains(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let list_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "contains: first argument must be a list".to_string(),
                });
            }
        };
        let list = list_rc.as_ref();
        let item = &args[1];

        // Membership is `==` (`ops::search_eq`): `contains([1, 2], 1.0)`
        // is true as `1 == 1.0` is.
        let eq = crate::interpreter::ops::search_eq;
        let hit = |i: &Value| eq(i, item);
        let found = if should_parallelize(list.len()) {
            crate::parallel::install(|| {
                list.par_iter()
                    .map(hit)
                    .find_any(|r| !matches!(r, Ok(false)))
                    .unwrap_or(Ok(false))
            })
        } else {
            list.iter()
                .map(hit)
                .find(|r| !matches!(r, Ok(false)))
                .unwrap_or(Ok(false))
        };
        found
            .map(Value::Boolean)
            .map_err(|message| InterpreterError::TypeError { message })
    }

    fn sum(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        let (list_values, _should_use_parallel) = match &args[0] {
            Value::List(items) => (items.as_ref().to_vec(), should_parallelize(items.len())),
            Value::Range {
                start,
                end,
                inclusive,
            } => {
                // The sum of a range is arithmetic, not a materialized
                // list: (first + last) * count / 2, in i128 so a
                // ten-million-element range cannot overflow on the way.
                let end_val = if *inclusive {
                    end.saturating_add(1)
                } else {
                    *end
                };
                if end_val <= *start {
                    return Ok(Value::Integer(0));
                }
                let count = (end_val - *start) as i128;
                let total = (*start as i128 + (end_val - 1) as i128) * count / 2;
                return match i64::try_from(total) {
                    Ok(v) => Ok(Value::Integer(v)),
                    Err(_) => Err(InterpreterError::RuntimeError {
                        message: "sum: integer overflow".to_string(),
                    }),
                };
            }
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "sum: argument must be a list or range".to_string(),
                });
            }
        };

        // Parallelism follows the configured threshold like every other
        // builtin — no operation-specific hardcoded cutoffs.
        let should_use_parallel = crate::parallel::should_parallelize(list_values.len());

        if should_use_parallel {
            // PARALLEL VERSION - parallel sum with fold and reduce.
            // (rayon's try_fold/try_reduce have no sequential lookalike, so
            // this arm is compiled out on the wasm build, where
            // should_parallelize is always false.)
            #[cfg(not(feature = "native"))]
            unreachable!("should_parallelize is false without the native feature");
            #[cfg(feature = "native")]
            {
                let result = crate::parallel::install(|| {
                    list_values
                        .par_iter()
                        .try_fold(
                            || (0i64, 0.0f64, false), // (int_acc, float_acc, is_float)
                            |mut acc, item| match item {
                                Value::Integer(n) => {
                                    if acc.2 {
                                        acc.1 += *n as f64;
                                    } else {
                                        acc.0 = acc.0.checked_add(*n).ok_or_else(|| {
                                            InterpreterError::RuntimeError {
                                                message: "sum: integer overflow".to_string(),
                                            }
                                        })?;
                                    }
                                    Ok(acc)
                                }
                                Value::Float(f) => {
                                    if !acc.2 {
                                        // Zero the int accumulator when promoting so the
                                        // reduce step doesn't add it a second time
                                        acc.1 = acc.0 as f64;
                                        acc.0 = 0;
                                        acc.2 = true;
                                    }
                                    acc.1 += f;
                                    Ok(acc)
                                }
                                _ => Err(InterpreterError::TypeError {
                                    message: "sum: list must contain only numbers".to_string(),
                                }),
                            },
                        )
                        .try_reduce(
                            || (0i64, 0.0f64, false),
                            |mut acc1, acc2| {
                                if acc1.2 || acc2.2 {
                                    acc1.1 += acc1.0 as f64 + acc2.1 + acc2.0 as f64;
                                    acc1.0 = 0;
                                    acc1.2 = true;
                                } else {
                                    acc1.0 = acc1.0.checked_add(acc2.0).ok_or_else(|| {
                                        InterpreterError::RuntimeError {
                                            message: "sum: integer overflow".to_string(),
                                        }
                                    })?;
                                }
                                Ok(acc1)
                            },
                        )
                })?;

                if result.2 {
                    sum_float(result.1)
                } else {
                    Ok(Value::Integer(result.0))
                }
            }
        } else {
            // SEQUENTIAL VERSION (for small lists)
            let mut int_acc: i64 = 0;
            let mut float_acc: f64 = 0.0;
            let mut is_float = false;
            for item in list_values.iter() {
                match item {
                    Value::Integer(n) => {
                        if is_float {
                            float_acc += *n as f64;
                        } else {
                            int_acc = int_acc.checked_add(*n).ok_or_else(|| {
                                InterpreterError::RuntimeError {
                                    message: "sum: integer overflow".to_string(),
                                }
                            })?;
                        }
                    }
                    Value::Float(f) => {
                        if !is_float {
                            float_acc = int_acc as f64;
                            is_float = true;
                        }
                        float_acc += *f;
                    }
                    _ => {
                        return Err(InterpreterError::TypeError {
                            message: "sum: list must contain only numbers".to_string(),
                        });
                    }
                }
            }
            if is_float {
                sum_float(float_acc)
            } else {
                Ok(Value::Integer(int_acc))
            }
        }
    }

    fn average(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }
        let list_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "average: argument must be a list".to_string(),
                });
            }
        };
        if list_rc.is_empty() {
            return Err(InterpreterError::TypeError {
                message: "average: cannot take average of an empty list".to_string(),
            });
        }
        // The sum's errors are the average's; a sum of Ints past i64 still
        // has a mean (it is taken in i128 then).
        let sum_val = match self.sum(vec![Value::List(list_rc.clone())]) {
            Ok(v) => v,
            Err(InterpreterError::RuntimeError { message })
                if message == "sum: integer overflow"
                    && list_rc.iter().all(|v| matches!(v, Value::Integer(_))) =>
            {
                let total: i128 = list_rc
                    .iter()
                    .map(|v| match v {
                        Value::Integer(n) => *n as i128,
                        _ => 0,
                    })
                    .sum();
                return Ok(Value::Float(total as f64 / list_rc.len() as f64));
            }
            Err(InterpreterError::RuntimeError { message }) => {
                return Err(InterpreterError::RuntimeError {
                    message: message.replacen("sum:", "average:", 1),
                });
            }
            Err(InterpreterError::TypeError { message }) => {
                return Err(InterpreterError::TypeError {
                    message: message.replacen("sum:", "average:", 1),
                });
            }
            Err(e) => return Err(e),
        };
        match sum_val {
            Value::Integer(s) => Ok(Value::Float(s as f64 / list_rc.len() as f64)),
            Value::Float(f) => Ok(Value::Float(f / list_rc.len() as f64)),
            _ => unreachable!(),
        }
    }

    fn min_value(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        // One list, or two-plus scalars (`min(a, b)` — the clamp idiom
        // every other language accepts). A lone scalar is still an error:
        // there is nothing to compare it against.
        let scalars;
        let list_rc = match args.as_slice() {
            [Value::List(items)] => items,
            [_, _, ..] if !args.iter().any(|a| matches!(a, Value::List(_))) => {
                scalars = std::sync::Arc::new(args.clone());
                &scalars
            }
            [_] => {
                return Err(InterpreterError::TypeError {
                    message: "min: pass a list (min([a, b])) or two or more values (min(a, b))"
                        .to_string(),
                });
            }
            [] => {
                return Err(InterpreterError::ArityMismatch {
                    expected: 1,
                    got: 0,
                });
            }
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "min: pass one list, or scalars — not a mix".to_string(),
                });
            }
        };
        if list_rc.is_empty() {
            return Err(InterpreterError::TypeError {
                message: "min: cannot take min of an empty list".to_string(),
            });
        }
        extreme("min", list_rc, std::cmp::Ordering::Less)
    }

    fn max_value(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        // One list, or two-plus scalars (`max(a, b)` — the clamp idiom
        // every other language accepts). A lone scalar is still an error:
        // there is nothing to compare it against.
        let scalars;
        let list_rc = match args.as_slice() {
            [Value::List(items)] => items,
            [_, _, ..] if !args.iter().any(|a| matches!(a, Value::List(_))) => {
                scalars = std::sync::Arc::new(args.clone());
                &scalars
            }
            [_] => {
                return Err(InterpreterError::TypeError {
                    message: "max: pass a list (max([a, b])) or two or more values (max(a, b))"
                        .to_string(),
                });
            }
            [] => {
                return Err(InterpreterError::ArityMismatch {
                    expected: 1,
                    got: 0,
                });
            }
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "max: pass one list, or scalars — not a mix".to_string(),
                });
            }
        };
        if list_rc.is_empty() {
            return Err(InterpreterError::TypeError {
                message: "max: cannot take max of an empty list".to_string(),
            });
        }
        extreme("max", list_rc, std::cmp::Ordering::Greater)
    }

    fn clamp(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 3 {
            return Err(InterpreterError::ArityMismatch {
                expected: 3,
                got: args.len(),
            });
        }
        let (x, lo, hi) = (&args[0], &args[1], &args[2]);
        match (x, lo, hi) {
            (Value::Integer(v), Value::Integer(l), Value::Integer(h)) => {
                Ok(Value::Integer((*v).max(*l).min(*h)))
            }
            (Value::Float(v), Value::Float(l), Value::Float(h)) => {
                Ok(Value::Float(clamp_f64(*v, *l, *h)))
            }
            (Value::Integer(v), Value::Float(l), Value::Float(h)) => {
                Ok(Value::Float(clamp_f64(*v as f64, *l, *h)))
            }
            (Value::Float(v), Value::Integer(l), Value::Integer(h)) => {
                Ok(Value::Float(clamp_f64(*v, *l as f64, *h as f64)))
            }
            _ => Err(InterpreterError::TypeError {
                message: "clamp: all arguments must be numeric and comparable".to_string(),
            }),
        }
    }

    fn flatten(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }
        let outer_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "flatten: argument must be a list".to_string(),
                });
            }
        };
        let outer_list = outer_rc.as_ref();

        // Use parallel processing for larger lists
        if should_parallelize(outer_list.len()) {
            // PARALLEL VERSION - parallel flatten
            let result: Vec<Value> = crate::parallel::install(|| {
                outer_list
                    .par_iter()
                    .flat_map(|elem| match elem {
                        Value::List(inner_rc) => inner_rc.iter().cloned().collect::<Vec<_>>(),
                        other => vec![other.clone()],
                    })
                    .collect()
            });
            Ok(Value::List(result.into()))
        } else {
            // SEQUENTIAL VERSION for small lists
            let mut result = Vec::new();
            for elem in outer_list.iter() {
                match elem {
                    Value::List(inner_rc) => result.extend(inner_rc.iter().cloned()),
                    other => result.push(other.clone()),
                }
            }
            Ok(Value::List(result.into()))
        }
    }

    fn chunk(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let list_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "chunk: first argument must be a list".to_string(),
                });
            }
        };
        let size = match &args[1] {
            Value::Integer(n) if *n > 0 => *n as usize,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "chunk: size must be a positive integer".to_string(),
                });
            }
        };
        let mut chunks = Vec::new();
        let mut idx = 0;
        let list = list_rc.as_ref();
        while idx < list.len() {
            let end = (idx + size).min(list.len());
            chunks.push(Value::List(list[idx..end].to_vec().into()));
            idx = end;
        }
        Ok(Value::List(chunks.into()))
    }

    fn enumerate_list(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }
        let list_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "enumerate: argument must be a list".to_string(),
                });
            }
        };
        let mut result = Vec::new();
        for (idx, item) in list_rc.iter().enumerate() {
            result.push(Value::Tuple(
                vec![Value::Integer(idx as i64), item.clone()].into(),
            ));
        }
        Ok(Value::List(result.into()))
    }

    fn find(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let list_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "find: first argument must be a list".to_string(),
                });
            }
        };
        let predicate = &args[1];
        for item in list_rc.iter() {
            let res = interpreter.call_function(predicate.clone(), vec![item.clone()])?;
            if matches!(res, Value::Boolean(true)) {
                return Ok(item.clone());
            }
        }
        // Absence is `()`, as every lookup's is.
        Ok(Value::Unit)
    }

    fn starts_with(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let text = match &args[0] {
            Value::String(s) => s,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "starts_with: first argument must be a string".to_string(),
                });
            }
        };
        let prefix = match &args[1] {
            Value::String(s) => s,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "starts_with: second argument must be a string".to_string(),
                });
            }
        };
        Ok(Value::Boolean(text.starts_with(prefix.as_str())))
    }

    fn ends_with(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let text = match &args[0] {
            Value::String(s) => s,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "ends_with: first argument must be a string".to_string(),
                });
            }
        };
        let suffix = match &args[1] {
            Value::String(s) => s,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "ends_with: second argument must be a string".to_string(),
                });
            }
        };
        Ok(Value::Boolean(text.ends_with(suffix.as_str())))
    }

    fn group_by(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let list_rc = match &args[0] {
            Value::List(items) => items,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "group_by: first argument must be a list".to_string(),
                });
            }
        };
        let key_fn = &args[1];
        use std::collections::HashMap;
        // Group by the key's VALUE, preserving its type (an Int key stays an
        // Int, a String key stays a bare string), in first-seen order so the
        // result is deterministic. The HashMap holds only a type-tagged
        // canonical string to locate a group in O(1); the emitted key is the
        // original value. (Tagging keeps `0` and `"0"` in separate groups.)
        fn canonical_key(v: &Value) -> String {
            match v {
                Value::Integer(i) => format!("i:{i}"),
                Value::Float(f) => format!("f:{}", f.to_bits()),
                Value::String(s) => format!("s:{s}"),
                Value::Boolean(b) => format!("b:{b}"),
                Value::Unit => "u:".to_string(),
                other => format!("o:{other}"),
            }
        }
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut order: Vec<(Value, Vec<Value>)> = Vec::new();
        for item in list_rc.iter() {
            let key_val = interpreter.call_function(key_fn.clone(), vec![item.clone()])?;
            let canon = canonical_key(&key_val);
            match index.get(&canon) {
                Some(&pos) => order[pos].1.push(item.clone()),
                None => {
                    index.insert(canon, order.len());
                    order.push((key_val, vec![item.clone()]));
                }
            }
        }
        let out: Vec<Value> = order
            .into_iter()
            .map(|(k, v)| Value::Tuple(vec![k, Value::List(v.into())].into()))
            .collect();
        Ok(Value::List(out.into()))
    }

    fn set_parallel(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::Boolean(enabled) => {
                crate::parallel::set_parallel_enabled(*enabled);
                // The data-stack engine fans out on its own (sorts, join
                // probes, group-by scatters); the switch governs it too.
                olang_ods::set_parallel_enabled(*enabled);
                Ok(Value::Unit)
            }
            _ => Err(InterpreterError::TypeError {
                message: "set_parallel: argument must be boolean".to_string(),
            }),
        }
    }

    fn take_lazy(
        &self,
        args: Vec<Value>,
        _interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let n = match &args[1] {
            Value::Integer(i) if *i >= 0 => *i as usize,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "take: second argument must be a non-negative integer".to_string(),
                });
            }
        };
        match &args[0] {
            Value::List(items) => {
                let taken: Vec<_> = items.iter().take(n).cloned().collect();
                Ok(Value::List(taken.into()))
            }
            _ => Err(InterpreterError::TypeError {
                message: "take: argument must be a list".to_string(),
            }),
        }
    }

    fn skip_lazy(
        &self,
        args: Vec<Value>,
        _interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let n = match &args[1] {
            Value::Integer(i) if *i >= 0 => *i as usize,
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "skip: second argument must be a non-negative integer".to_string(),
                });
            }
        };
        match &args[0] {
            Value::List(items) => {
                let skipped: Vec<_> = items.iter().skip(n).cloned().collect();
                Ok(Value::List(skipped.into()))
            }
            _ => Err(InterpreterError::TypeError {
                message: "skip: argument must be a list".to_string(),
            }),
        }
    }

    fn concat_lazy(
        &self,
        args: Vec<Value>,
        _interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let list1 = &args[0];
        let list2 = &args[1];

        let (a, b) = match (list1, list2) {
            (Value::List(a), Value::List(b)) => (a, b),
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "concat: arguments must be lists".to_string(),
                });
            }
        };
        let mut combined: Vec<Value> = a.as_ref().to_vec();
        combined.extend(b.iter().cloned());
        Ok(Value::List(combined.into()))
    }

    fn map_filtered(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 3 {
            return Err(InterpreterError::ArityMismatch {
                expected: 3,
                got: args.len(),
            });
        }
        let list = &args[0];
        let predicate = &args[1];
        let function = &args[2];

        let list_values = match list {
            Value::List(items) => items.as_ref().to_vec(),
            Value::Range {
                start,
                end,
                inclusive,
            } => {
                // Convert range to vector of integers
                let end_val = if *inclusive {
                    end.saturating_add(1)
                } else {
                    *end
                };
                (*start..end_val).map(Value::Integer).collect()
            }
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "map_filtered: first argument must be a list or range".to_string(),
                });
            }
        };

        let mut result = Vec::new();
        for item in list_values.iter() {
            let pred = interpreter.call_function(predicate.clone(), vec![item.clone()])?;
            if matches!(pred, Value::Boolean(true)) {
                let func_res = interpreter.call_function(function.clone(), vec![item.clone()])?;
                result.push(func_res);
            }
        }
        Ok(Value::List(result.into()))
    }

    /// A read-only field-map view over a map or any struct-like value.
    /// Lets the `map_*` accessors work uniformly on maps, anonymous objects,
    /// structs, and parsed JSON objects — anything with named fields reads the
    /// same way, so dynamic key access on parsed JSON is possible.
    fn field_map(value: &Value) -> Option<&crate::ast::ValueMap> {
        match value {
            Value::Map(m) => Some(m.as_ref()),
            Value::Struct { fields, .. } => Some(fields),
            _ => None,
        }
    }

    /// Display rendering: strings render bare (no quotes), everything else
    /// exactly as `to_string`. `to_string` keeps its repr form — `show` is
    /// what you want when building output for people.
    fn show(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }
        let text = match &args[0] {
            Value::String(s) => s.as_ref().clone(),
            other => other.to_string(),
        };
        Ok(Value::String(std::sync::Arc::new(text)))
    }

    /// The (key, value) pairs of a map or any struct-like value, as a list
    /// of tuples in the map's order (each key where it was first set),
    /// made for `for (k, v) in entries(m)`.
    fn entries(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }
        let map = match Self::field_map(&args[0]) {
            Some(map) => map,
            None => {
                return Err(InterpreterError::TypeError {
                    message: "entries: argument must be a map or object".to_string(),
                });
            }
        };
        let pairs: Vec<Value> = map
            .iter()
            .map(|(k, v)| {
                Value::Tuple(std::sync::Arc::from(vec![
                    Value::String(std::sync::Arc::new(k.clone())),
                    v.clone(),
                ]))
            })
            .collect();
        Ok(Value::List(std::sync::Arc::from(pairs)))
    }

    fn map_get(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        // `v[k]` reads the same way (`index_key`); the two must agree.
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        // An absent record's key is absent: `map_get((), k)` is `()`, as
        // `().k` is.
        if matches!(args[0], Value::Unit) {
            return Ok(Value::Unit);
        }
        if !matches!(args[0], Value::Map(_) | Value::Struct { .. }) {
            return Err(InterpreterError::TypeError {
                message: "map_get: first argument must be a map or object".to_string(),
            });
        }

        let key = match &args[1] {
            Value::String(s) => s.as_ref(),
            Value::Integer(i) => &i.to_string(),
            Value::Float(f) => &f.to_string(),
            Value::Boolean(b) => &b.to_string(),
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "map_get: key must be string, integer, float, or boolean".to_string(),
                });
            }
        };

        // A struct the VM built reads the one field where it is.
        Ok(match &args[0] {
            Value::Struct { fields, .. } => fields.get_value(key),
            other => Self::field_map(other).and_then(|m| m.get(key).cloned()),
        }
        .unwrap_or(Value::Unit))
    }

    /// `map_get_or(m, k, default)` — the value at `k`, or `default` when
    /// there is nothing there. "Nothing there" means absent *or* Unit:
    /// under the absence convention (Unit is absence — the value a missing
    /// key, a JSON null, and an empty branch all produce), a stored Unit
    /// is not distinguishable from a missing key on purpose, and this
    /// function is the one-call form of the `map_has_key` guard dance.
    fn map_get_or(&self, mut args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 3 {
            return Err(InterpreterError::ArityMismatch {
                expected: 3,
                got: args.len(),
            });
        }
        let default = args.pop().expect("len checked");
        if matches!(args[0], Value::Unit) {
            return Ok(default);
        }

        let map = match Self::field_map(&args[0]) {
            Some(map) => map,
            None => {
                return Err(InterpreterError::TypeError {
                    message: "map_get_or: first argument must be a map or object".to_string(),
                });
            }
        };
        let key = match &args[1] {
            Value::String(s) => s.as_ref(),
            Value::Integer(i) => &i.to_string(),
            Value::Float(f) => &f.to_string(),
            Value::Boolean(b) => &b.to_string(),
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "map_get_or: key must be string, integer, float, or boolean"
                        .to_string(),
                });
            }
        };
        Ok(match map.get(key) {
            None | Some(Value::Unit) => default,
            Some(present) => present.clone(),
        })
    }

    /// `map_get_in(m, [k1, k2, ...])` — a nested read in one call: the
    /// value at the end of the key path, Unit at the first missing hop.
    /// Every hop reads like `map_get` (maps, objects, structs, parsed
    /// JSON), so `map_get(map_get(map_get(e, "issue"), "fields"),
    /// "estimate")` is `map_get_in(e, ["issue", "fields", "estimate"])`,
    /// with the same absence-as-Unit safety at each level.
    fn map_get_in(&self, args: Vec<Value>, who: &str) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let keys = match &args[1] {
            Value::List(keys) => keys.clone(),
            other => {
                return Err(InterpreterError::TypeError {
                    message: format!(
                        "{}: the path must be a list of keys, got {}",
                        who,
                        other.type_name()
                    ),
                });
            }
        };
        let mut current = args[0].clone();
        for key in keys.iter() {
            let key_text = match key {
                Value::String(s) => s.as_ref().clone(),
                Value::Integer(n) => n.to_string(),
                Value::Float(f) => crate::ast::float_key_text(*f),
                Value::Boolean(b) => b.to_string(),
                other => {
                    return Err(InterpreterError::TypeError {
                        message: format!(
                            "{}: keys must be strings, integers, floats, or booleans, got {}",
                            who,
                            other.type_name()
                        ),
                    });
                }
            };
            current = match &current {
                Value::Map(m) => m.get(&key_text).cloned().unwrap_or(Value::Unit),
                // Objects, structs, and parsed JSON objects are all
                // struct-shaped values.
                Value::Struct { fields, .. } => {
                    fields.get(&key_text).cloned().unwrap_or(Value::Unit)
                }
                Value::Unit => return Ok(Value::Unit),
                other => {
                    return Err(InterpreterError::TypeError {
                        message: format!(
                            "{}: cannot read key '{}' from {}",
                            who,
                            key_text,
                            other.type_name()
                        ),
                    });
                }
            };
        }
        Ok(current)
    }

    /// A path's keys as strings, each coerced as `map_set` coerces a key.
    fn path_keys(who: &str, path: &Value) -> Result<Vec<String>, InterpreterError> {
        let Value::List(keys) = path else {
            return Err(InterpreterError::TypeError {
                message: format!(
                    "{}: the path must be a list of keys, got {}",
                    who,
                    path.type_name()
                ),
            });
        };
        keys.iter().map(|k| Self::key_text(who, k)).collect()
    }

    fn key_text(who: &str, key: &Value) -> Result<String, InterpreterError> {
        Ok(match key {
            Value::String(s) => s.as_ref().clone(),
            Value::Integer(n) => n.to_string(),
            Value::Float(f) => crate::ast::float_key_text(*f),
            Value::Boolean(b) => b.to_string(),
            other => {
                return Err(InterpreterError::TypeError {
                    message: format!(
                        "{}: keys must be strings, integers, floats, or booleans, got {}",
                        who,
                        other.type_name()
                    ),
                });
            }
        })
    }

    /// `map_set_in(m, [k1, k2, …], v)`: `m` with the value at the end of
    /// the key path set — each level a new value of its own kind, a
    /// missing level a new map. Every level nothing else holds is written
    /// in place, as `map_set` writes a sole-owner map.
    fn map_set_in(&self, mut args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 3 {
            return Err(InterpreterError::ArityMismatch {
                expected: 3,
                got: args.len(),
            });
        }
        let value = args.pop().expect("len checked");
        let path = args.pop().expect("len checked");
        let mut target = args.pop().expect("len checked");
        let keys = Self::path_keys("map_set_in", &path)?;
        if keys.is_empty() {
            return Err(InterpreterError::TypeError {
                message: "map_set_in: the path is empty — it names no key to set".to_string(),
            });
        }
        set_in(&mut target, &keys, value)
            .map_err(|message| InterpreterError::TypeError { message })?;
        Ok(target)
    }

    /// `map_update(m, k, f)`: `m` with `k` set to `f(m.k)` (`f` is given
    /// `()` for an absent key). The old value is moved into `f` when
    /// nothing else holds the map, so `f` can extend it in place.
    fn map_update(
        &self,
        mut args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 3 {
            return Err(InterpreterError::ArityMismatch {
                expected: 3,
                got: args.len(),
            });
        }
        let f = args.pop().expect("len checked");
        let key = Self::key_text("map_update", &args[1])?;
        let mut target = args.swap_remove(0);
        let old = match &mut target {
            Value::Map(_) | Value::Struct { .. } => match target.record_fields_owned() {
                Some(owned) => owned
                    .get_mut(&key)
                    .map(|v| std::mem::replace(v, Value::Unit))
                    .unwrap_or(Value::Unit),
                None => target
                    .record_fields()
                    .and_then(|f| f.get(&key).cloned())
                    .unwrap_or(Value::Unit),
            },
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "map_update: first argument must be a map or object".to_string(),
                });
            }
        };
        let new = interpreter.call_function(f, vec![old])?;
        match target.record_fields_mut() {
            Some(fields) => {
                fields.insert(key, new);
            }
            None => unreachable!("checked above"),
        }
        Ok(target)
    }

    /// A literal with spreads (`#{ ...m, "k": v }`, `{ ...o, k: v }`), as
    /// the parser builds it: the first argument an empty literal of the
    /// literal's kind, each later one a spread value or a run of written
    /// entries, laid over it in order — a later key wins.
    fn spread(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        let mut args = args.into_iter();
        let Some(mut target) = args.next() else {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: 0,
            });
        };
        for part in args {
            let Some(entries) = Self::field_map(&part) else {
                return Err(InterpreterError::TypeError {
                    message: format!(
                        "a spread `...` takes a map or an object, got {}",
                        part.type_name()
                    ),
                });
            };
            match target.record_fields_mut() {
                Some(fields) => {
                    for (key, value) in entries.iter() {
                        fields.insert(key.clone(), value.clone());
                    }
                }
                None => {
                    return Err(InterpreterError::TypeError {
                        message: "a spread builds a map or an object".to_string(),
                    });
                }
            }
        }
        Ok(target)
    }

    /// `xs[i] = v`'s list (the parser builds the assignment as
    /// `xs = __index_set(xs, i, v)`): `xs` with element `i` replaced; a
    /// negative `i` is out of range, as a read's is. In place when
    /// nothing else holds the list.
    /// `xs[a..b]` (the parser's `__slice(xs, a, b, inclusive)`, OL-309):
    /// the elements of a list, the characters of a string or the bytes of
    /// a Bytes from `a` up to `b`, by the slices' one rule (`col.slice`,
    /// `str.substring`, `bytes.slice`): a bound past the end stops at the
    /// end, `a` at or past `b` is empty, a negative bound raises. A bound
    /// left out (`xs[a..]`, `xs[..b]`) is `()`: the start or the end.
    pub(crate) fn slice(args: Vec<Value>) -> Result<Value, InterpreterError> {
        let [target, from, to, inclusive] = <[Value; 4]>::try_from(args).map_err(|args| {
            InterpreterError::ArityMismatch {
                expected: 4,
                got: args.len(),
            }
        })?;
        let len = match &target {
            Value::List(items) => items.len(),
            Value::String(s) => s.chars().count(),
            other => match crate::stdlib::bytes::bytes_len(other) {
                Some(n) => n,
                None => {
                    return Err(InterpreterError::TypeError {
                        message: format!(
                            "`[a..b]` slices a list, a string or Bytes, got {}",
                            other.type_name()
                        ),
                    });
                }
            },
        };
        let bound = |v: &Value, what: &str, default: usize| -> Result<usize, InterpreterError> {
            match v {
                Value::Unit => Ok(default),
                Value::Integer(n) if *n < 0 => Err(InterpreterError::RuntimeError {
                    message: format!(
                        "a slice's {what} {n} is negative: a position counts from 0"
                    ),
                }),
                Value::Integer(n) => Ok((*n as u64).min(len as u64) as usize),
                other => Err(InterpreterError::TypeError {
                    message: format!(
                        "a slice's {what} must be an Int, got {}",
                        other.type_name()
                    ),
                }),
            }
        };
        let from = bound(&from, "start", 0)?;
        let mut to = bound(&to, "end", len)?;
        if matches!(inclusive, Value::Boolean(true)) && to < len {
            to += 1;
        }
        let to = to.max(from);
        Ok(match &target {
            Value::List(items) => {
                if from == 0 && to == items.len() {
                    Value::List(items.clone())
                } else {
                    Value::List(items[from..to].to_vec().into())
                }
            }
            Value::String(s) => {
                Value::String(crate::stdlib::string::substring(s, from, to).to_string().into())
            }
            other => crate::stdlib::bytes::slice_view(other, from, to)
                .expect("a Bytes: its length was read above"),
        })
    }

    pub(crate) fn index_set(mut args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 3 {
            return Err(InterpreterError::ArityMismatch {
                expected: 3,
                got: args.len(),
            });
        }
        let value = args.pop().expect("three arguments");
        let index = args.pop().expect("three arguments");
        let mut target = args.pop().expect("three arguments");
        let i = Self::subscript_index(&target, &index)?;
        let Value::List(items) = &mut target else {
            unreachable!("subscript_index answers for a list only")
        };
        let at = Self::subscript_position(i, items.len())?;
        std::sync::Arc::make_mut(items)[at] = value;
        Ok(target)
    }

    /// The index `xs[i] = v` writes at, or the error it raises: the same
    /// words a read's `xs[i]` uses.
    pub(crate) fn subscript_index(target: &Value, index: &Value) -> Result<i64, InterpreterError> {
        match (target, index) {
            (Value::List(_), Value::Integer(i)) => Ok(*i),
            (Value::List(_), _) => Err(InterpreterError::TypeError {
                message: "Index must be an integer".to_string(),
            }),
            (Value::Map(_), _) => Err(InterpreterError::TypeError {
                message: "`m[k] = v` does not write a map (`m[k]` reads one): write a key \
                          with `map_set(m, key, value)` or `#{ ...m, key: value }`"
                    .to_string(),
            }),
            (other, _) => Err(InterpreterError::TypeError {
                message: format!(
                    "`[i] =` writes an element of a list, not of a {}",
                    other.type_name()
                ),
            }),
        }
    }

    /// A subscript's position in a list of `len`, or the read's error.
    pub(crate) fn subscript_position(i: i64, len: usize) -> Result<usize, InterpreterError> {
        // A negative index is out of range, as a read's is.
        let at = i;
        if at < 0 || at as usize >= len {
            return Err(InterpreterError::RuntimeError {
                message: format!("Index {} out of bounds for list of length {}", i, len),
            });
        }
        Ok(at as usize)
    }

    /// `m.k[i] = v`'s record (`m = __index_set_in(m, "k", i, v)`): `m`
    /// with the list at `k` written as `xs[i] = v` writes. In place when
    /// nothing else holds `m` or its list.
    pub(crate) fn index_set_in(mut args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 4 {
            return Err(InterpreterError::ArityMismatch {
                expected: 4,
                got: args.len(),
            });
        }
        let value = args.pop().expect("four arguments");
        let index = args.pop().expect("four arguments");
        let key = match &args.pop().expect("four arguments") {
            Value::String(k) => k.as_ref().clone(),
            _ => unreachable!("the parser passes the key as a string"),
        };
        let mut target = args.pop().expect("four arguments");
        if !matches!(target, Value::Map(_) | Value::Struct { .. }) {
            return Err(InterpreterError::TypeError {
                message: format!(
                    "`.{key}[i] =` writes a list held in a map or object, not in a {}",
                    target.type_name()
                ),
            });
        }
        let fields = target.record_fields_mut().expect("a map or object");
        let held = fields
            .get_mut(&key)
            .map(|slot| std::mem::replace(slot, Value::Unit))
            .unwrap_or(Value::Unit);
        let restore = held.clone();
        match Self::index_set(vec![held, index, value]) {
            Ok(list) => {
                fields.insert(key, list);
                Ok(target)
            }
            Err(e) => {
                if let Some(slot) = fields.get_mut(&key) {
                    *slot = restore;
                }
                Err(e)
            }
        }
    }

    fn map_set(&self, mut args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 3 {
            return Err(InterpreterError::ArityMismatch {
                expected: 3,
                got: args.len(),
            });
        }

        let key = match &args[1] {
            Value::String(s) => s.as_ref().clone(),
            Value::Integer(i) => i.to_string(),
            Value::Float(f) => crate::ast::float_key_text(*f),
            Value::Boolean(b) => b.to_string(),
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "map_set: key must be string, integer, float, or boolean".to_string(),
                });
            }
        };

        let value = args[2].clone();

        // Writers mirror the readers' struct-likeness: updating a map yields
        // a map; updating an object, struct, or parsed JSON object yields a
        // new value of the same kind with the field set. A sole-owner
        // receiver (the move-call fusion's whole point) inserts in place;
        // an aliased one copies, exactly like the list writes.
        let mut target = args.swap_remove(0);
        match target.record_fields_mut() {
            Some(fields) => {
                fields.insert(key, value);
                Ok(target)
            }
            None => Err(InterpreterError::TypeError {
                message: "map_set: first argument must be a map or object".to_string(),
            }),
        }
    }

    fn map_has_key(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let map = match Self::field_map(&args[0]) {
            Some(map) => map,
            None => {
                return Err(InterpreterError::TypeError {
                    message: "map_has_key: first argument must be a map or object".to_string(),
                });
            }
        };

        let key = match &args[1] {
            Value::String(s) => s.as_ref(),
            Value::Integer(i) => &i.to_string(),
            Value::Float(f) => &f.to_string(),
            Value::Boolean(b) => &b.to_string(),
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "map_has_key: key must be string, integer, float, or boolean"
                        .to_string(),
                });
            }
        };

        Ok(Value::Boolean(map.contains_key(key)))
    }

    fn map_keys(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        let map = match Self::field_map(&args[0]) {
            Some(map) => map,
            None => {
                return Err(InterpreterError::TypeError {
                    message: "map_keys: argument must be a map or object".to_string(),
                });
            }
        };

        // In the map's order (each key where it was first set): the same
        // in every process, so record/replay and anything that hashes or
        // serializes iterated output stay deterministic. `entries` and
        // `map_values` walk the same order, so the three agree elementwise.
        let keys: Vec<Value> = map
            .keys()
            .map(|k| Value::String(std::sync::Arc::new(k.clone())))
            .collect();

        Ok(Value::List(std::sync::Arc::from(keys)))
    }

    fn map_values(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        let map = match Self::field_map(&args[0]) {
            Some(map) => map,
            None => {
                return Err(InterpreterError::TypeError {
                    message: "map_values: argument must be a map or object".to_string(),
                });
            }
        };

        // In the map's order, matching `map_keys`/`entries`, so the three
        // accessors correspond elementwise.
        let values: Vec<Value> = map.values().cloned().collect();

        Ok(Value::List(std::sync::Arc::from(values)))
    }

    fn map_remove(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let key = match &args[1] {
            Value::String(s) => s.as_ref().clone(),
            Value::Integer(i) => i.to_string(),
            Value::Float(f) => crate::ast::float_key_text(*f),
            Value::Boolean(b) => b.to_string(),
            _ => {
                return Err(InterpreterError::TypeError {
                    message: "map_remove: key must be string, integer, float, or boolean"
                        .to_string(),
                });
            }
        };

        // Like map_set, removal works on any struct-like value and returns a
        // new value of the same kind without the key. A map the call holds
        // alone (`m = map_remove(m, k)`, the argument moved in) loses the
        // key in place, as map_set inserts in place (OL-524); one anything
        // else holds is copied, and the holder keeps the key.
        let mut args = args;
        if let Value::Map(map_ref) = &mut args[0] {
            std::sync::Arc::make_mut(map_ref).shift_remove(&key);
            return Ok(std::mem::replace(&mut args[0], Value::Unit));
        }
        match &args[0] {
            Value::Struct { type_name, fields } => {
                let mut new_fields = fields.as_ref().clone();
                new_fields.shift_remove(&key);
                Ok(Value::Struct {
                    type_name: type_name.clone(),
                    fields: std::sync::Arc::new(new_fields).into(),
                })
            }
            _ => Err(InterpreterError::TypeError {
                message: "map_remove: first argument must be a map or object".to_string(),
            }),
        }
    }

    fn map_len(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }
        // A map's entries, an object's or a parsed JSON object's fields:
        // every `map_*` builtin takes the three alike.
        match Self::field_map(&args[0]) {
            Some(map) => Ok(Value::Integer(map.len() as i64)),
            None => Err(InterpreterError::TypeError {
                message: "map_len: argument must be a map or object".to_string(),
            }),
        }
    }

    fn map_clear(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }
        // An empty value of the same kind, as the other writers answer.
        match &args[0] {
            Value::Map(_) => Ok(Value::Map(std::sync::Arc::new(
                crate::ast::ValueMap::default(),
            ))),
            Value::Struct { type_name, .. } => Ok(Value::Struct {
                type_name: type_name.clone(),
                fields: std::sync::Arc::new(crate::ast::ValueMap::default()).into(),
            }),
            _ => Err(InterpreterError::TypeError {
                message: "map_clear: argument must be a map or object".to_string(),
            }),
        }
    }

    fn map_merge(&self, mut args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }
        let second = args.pop().expect("len checked");
        let mut target = args.pop().expect("len checked");
        if Self::field_map(&target).is_none() {
            return Err(InterpreterError::TypeError {
                message: "map_merge: first argument must be a map or object".to_string(),
            });
        }
        let Some(entries) = Self::field_map(&second) else {
            return Err(InterpreterError::TypeError {
                message: "map_merge: second argument must be a map or object".to_string(),
            });
        };
        // A new value of the first argument's kind with the second's
        // entries winning, as map_set answers; a sole-owner first
        // argument is extended in place.
        match &mut target {
            Value::Map(_) | Value::Struct { .. } => {
                if !entries.is_empty() {
                    let fields = target.record_fields_mut().expect("a map or object");
                    for (key, value) in entries.iter() {
                        fields.insert(key.clone(), value.clone());
                    }
                }
                Ok(target)
            }
            _ => unreachable!("checked above"),
        }
    }

    // Result type utility functions

    /// Unwrap a Result value, panicking on Err
    /// Usage: unwrap(result) -> T
    fn unwrap_result(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::Ok(inner) => Ok(*inner.clone()),
            Value::Err(err) => Err(InterpreterError::RuntimeError {
                message: format!("Unwrap failed on error: {}", err),
            }),
            _ => Err(InterpreterError::TypeError {
                message: "unwrap: argument must be a Result type (Ok or Err)".to_string(),
            }),
        }
    }

    /// Unwrap a Result value with a default value for Err
    /// Usage: unwrap_or(result, default_value) -> T
    fn unwrap_or(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::Ok(inner) => Ok(*inner.clone()),
            Value::Err(_) => Ok(args[1].clone()),
            _ => Err(InterpreterError::TypeError {
                message: "unwrap_or: first argument must be a Result type (Ok or Err)".to_string(),
            }),
        }
    }

    /// Unwrap a Result value with a function to handle Err
    /// Usage: unwrap_or_else(result, error_handler_fn) -> T
    fn unwrap_or_else(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::Ok(inner) => Ok(*inner.clone()),
            Value::Err(err) => {
                let handler = &args[1];
                interpreter.call_function(handler.clone(), vec![*err.clone()])
            }
            _ => Err(InterpreterError::TypeError {
                message: "unwrap_or_else: first argument must be a Result type (Ok or Err)"
                    .to_string(),
            }),
        }
    }

    /// Check if a Result is Ok
    /// Usage: is_ok(result) -> Bool
    fn is_ok(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::Ok(_) => Ok(Value::Boolean(true)),
            Value::Err(_) => Ok(Value::Boolean(false)),
            _ => Err(InterpreterError::TypeError {
                message: "is_ok: argument must be a Result type (Ok or Err)".to_string(),
            }),
        }
    }

    /// Check if a Result is Err
    /// Usage: is_err(result) -> Bool
    fn is_err(&self, args: Vec<Value>) -> Result<Value, InterpreterError> {
        if args.len() != 1 {
            return Err(InterpreterError::ArityMismatch {
                expected: 1,
                got: args.len(),
            });
        }

        match &args[0] {
            Value::Ok(_) => Ok(Value::Boolean(false)),
            Value::Err(_) => Ok(Value::Boolean(true)),
            _ => Err(InterpreterError::TypeError {
                message: "is_err: argument must be a Result type (Ok or Err)".to_string(),
            }),
        }
    }

    /// Map a function over the Ok value of a Result
    /// Usage: result_map(result, fn) -> Result<U, E>
    fn result_map(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let function = &args[1];

        match &args[0] {
            Value::Ok(inner) => {
                let mapped_value =
                    interpreter.call_function(function.clone(), vec![*inner.clone()])?;
                Ok(Value::Ok(Box::new(mapped_value)))
            }
            Value::Err(err) => Ok(Value::Err(err.clone())),
            _ => Err(InterpreterError::TypeError {
                message: "result_map: first argument must be a Result type (Ok or Err)".to_string(),
            }),
        }
    }

    /// Map a function over the Err value of a Result
    /// Usage: result_map_err(result, fn) -> Result<T, F>
    fn result_map_err(
        &self,
        args: Vec<Value>,
        interpreter: &mut crate::interpreter::Interpreter,
    ) -> Result<Value, InterpreterError> {
        if args.len() != 2 {
            return Err(InterpreterError::ArityMismatch {
                expected: 2,
                got: args.len(),
            });
        }

        let function = &args[1];

        match &args[0] {
            Value::Ok(inner) => Ok(Value::Ok(inner.clone())),
            Value::Err(err) => {
                let mapped_error =
                    interpreter.call_function(function.clone(), vec![*err.clone()])?;
                Ok(Value::Err(Box::new(mapped_error)))
            }
            _ => Err(InterpreterError::TypeError {
                message: "result_map_err: first argument must be a Result type (Ok or Err)"
                    .to_string(),
            }),
        }
    }
}

impl Clone for BuiltinFunctions {
    fn clone(&self) -> Self {
        Self {
            functions: self.functions.clone(),
        }
    }
}

/// `db.transaction(conn, f)`: `f(conn)` inside BEGIN … COMMIT. An `Err`
/// returned by `f` rolls back and is handed through; a raise inside `f`
/// rolls back and propagates; anything else commits and is returned.
/// Transactions on one connection are serialized across threads.
#[cfg(feature = "native")]
fn db_transaction(
    arguments: Vec<Value>,
    interpreter: &mut crate::interpreter::Interpreter,
) -> Result<Value, InterpreterError> {
    if arguments.len() != 2 {
        return Err(InterpreterError::ArityMismatch {
            expected: 2,
            got: arguments.len(),
        });
    }
    let conn = arguments[0].clone();
    let f = arguments[1].clone();
    let db = |name: &str, args: Vec<Value>| {
        crate::stdlib::db::call_db_function(name, args)
            .map_err(|e| InterpreterError::runtime(e.to_string()))
    };
    // One transaction at a time on this connection, across threads: held
    // until this function returns, whichever way it ends.
    let _slot = crate::stdlib::db::transaction_enter(&conn);
    let begun = db("begin", vec![conn.clone()])?;
    if matches!(begun, Value::Err(_)) {
        return Ok(begun);
    }
    match interpreter.call_function(f, vec![conn.clone()]) {
        Ok(failed @ Value::Err(_)) => {
            let _ = db("rollback", vec![conn]);
            Ok(failed)
        }
        Ok(value) => match db("commit", vec![conn])? {
            failed @ Value::Err(_) => Ok(failed),
            _ => Ok(value),
        },
        Err(raised) => {
            let _ = db("rollback", vec![conn]);
            Err(raised)
        }
    }
}

/// `__snapshots__` beside the file being run.
/// `md.render(src, opts)`: the hooks in `opts` are olang functions, run
/// here on the calling interpreter; one that raises ends the render with
/// its own error.
fn md_render(
    arguments: Vec<Value>,
    interpreter: &mut crate::interpreter::Interpreter,
) -> Result<Value, InterpreterError> {
    use crate::stdlib::md;
    md::check_arity("render", &arguments).map_err(InterpreterError::runtime)?;
    let src = match &arguments[0] {
        Value::String(s) => s.clone(),
        other => {
            return Err(InterpreterError::runtime(format!(
                "md.render: the text must be a string, got {}",
                other.type_name()
            )));
        }
    };
    let (opts, hooks) = md::read_options(arguments.get(1)).map_err(InterpreterError::runtime)?;

    struct Interp<'a> {
        interpreter: &'a mut crate::interpreter::Interpreter,
        code: Option<Value>,
        link: Option<Value>,
        heading: Option<Value>,
        raised: Option<InterpreterError>,
    }
    fn s(v: &str) -> Value {
        Value::String(std::sync::Arc::new(v.to_string()))
    }
    impl Interp<'_> {
        fn call(
            &mut self,
            hook: &str,
            f: Value,
            args: Vec<Value>,
        ) -> Result<Option<String>, String> {
            let answer = match self.interpreter.call_function_optimized(&f, args) {
                Ok(v) => v,
                Err(e) => {
                    let message = e.to_string();
                    self.raised = Some(e);
                    return Err(message);
                }
            };
            match &answer {
                Value::String(t) => Ok(Some(t.as_ref().clone())),
                Value::Unit => Ok(None),
                other => {
                    let message = format!(
                        "md.render: the `{hook}` hook must answer a String or (), got {}",
                        other.type_name()
                    );
                    self.raised = Some(InterpreterError::runtime(message.clone()));
                    Err(message)
                }
            }
        }
    }
    impl md::Hooks for Interp<'_> {
        fn has_link(&self) -> bool {
            self.link.is_some()
        }
        fn code(&mut self, lang: &str, info: &str, text: &str) -> Result<Option<String>, String> {
            match self.code.clone() {
                Some(f) => self.call("code", f, vec![s(lang), s(info), s(text)]),
                None => Ok(None),
            }
        }
        fn link(&mut self, url: &str) -> Result<md::LinkAnswer, String> {
            match self.link.clone() {
                Some(f) => Ok(match self.call("link", f, vec![s(url)])? {
                    Some(u) => md::LinkAnswer::To(u),
                    None => md::LinkAnswer::Drop,
                }),
                None => Ok(md::LinkAnswer::Keep),
            }
        }
        fn heading(&mut self, level: u8, slug: &str, html: &str) -> Result<Option<String>, String> {
            match self.heading.clone() {
                Some(f) => self.call(
                    "heading",
                    f,
                    vec![Value::Integer(level as i64), s(slug), s(html)],
                ),
                None => Ok(None),
            }
        }
    }
    let mut h = Interp {
        interpreter,
        code: hooks.get("code").cloned(),
        link: hooks.get("link").cloned(),
        heading: hooks.get("heading").cloned(),
        raised: None,
    };
    match md::render(&src, opts, &mut h) {
        Ok(r) => Ok(md::rendered_value(r)),
        Err(message) => Err(h
            .raised
            .take()
            .unwrap_or_else(|| InterpreterError::runtime(message))),
    }
}

fn snapshot_dir(interpreter: &mut crate::interpreter::Interpreter) -> std::path::PathBuf {
    interpreter
        .current_file_for_snapshots()
        .and_then(|f| f.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("__snapshots__")
}

/// `testing.snapshot(name, value)`: the snapshot test. The value's display
/// form is compared with `__snapshots__/<name>.snap` next to the file
/// being run; a missing file is written and the assertion passes (the
/// first run records); a mismatch fails the assertion with both texts;
/// `OLANG_UPDATE_SNAPSHOTS=1` rewrites instead of failing.
fn testing_snapshot(
    arguments: Vec<Value>,
    interpreter: &mut crate::interpreter::Interpreter,
) -> Result<Value, InterpreterError> {
    if arguments.len() != 2 && arguments.len() != 3 {
        return Err(InterpreterError::ArityMismatch {
            expected: 2,
            got: arguments.len(),
        });
    }
    // `#{ "update": true }`: the caller's own flag (a library's
    // `HEDDLE_UPDATE_SNAPSHOTS`), beside the variables read below.
    let caller_update = match arguments.get(2) {
        None | Some(Value::Unit) => false,
        Some(v @ (Value::Map(_) | Value::Struct { .. })) => {
            let m = v.record_fields().expect("a map or object");
            for key in m.keys() {
                if key != "update" {
                    return Err(InterpreterError::RuntimeError {
                        message: format!(
                            "testing.snapshot: unknown option \"{}\" (it takes update)",
                            key
                        ),
                    });
                }
            }
            match m.get("update") {
                None | Some(Value::Unit) => false,
                Some(Value::Boolean(b)) => *b,
                Some(other) => {
                    return Err(InterpreterError::TypeError {
                        message: format!(
                            "testing.snapshot: update must be true or false, got {}",
                            other.type_name()
                        ),
                    });
                }
            }
        }
        Some(other) => {
            return Err(InterpreterError::TypeError {
                message: format!(
                    "testing.snapshot: the options must be a map (#{{ \"update\": true }}), got {}",
                    other.type_name()
                ),
            });
        }
    };
    let name = match &arguments[0] {
        Value::String(s) => s.to_string(),
        other => {
            return Err(InterpreterError::TypeError {
                message: format!(
                    "testing.snapshot: the name must be a string, got {}",
                    other.type_name()
                ),
            });
        }
    };
    if name.is_empty()
        || name
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.'))
    {
        return Err(InterpreterError::RuntimeError {
            message: format!(
                "testing.snapshot: '{}' is not a snapshot name (letters, digits, _ - . only)",
                name
            ),
        });
    }
    // A String is kept as its text; any other value as `show` writes it.
    // (A String was written quoted before 0.88; such a snapshot still
    // matches, and an update rewrites it bare.)
    let (actual, quoted) = match &arguments[1] {
        Value::String(text) => (text.to_string(), Some(format!("\"{}\"", text))),
        other => (format!("{}", other), None),
    };
    let dir = snapshot_dir(interpreter);
    let path = dir.join(format!("{}.snap", name));
    let on = |var: &str| std::env::var(var).is_ok_and(|v| !v.is_empty() && v != "0");
    let update = caller_update || on("OLANG_UPDATE_SNAPSHOTS") || on("UPDATE_SNAPSHOTS");
    let write = |text: &str| -> Result<(), InterpreterError> {
        std::fs::create_dir_all(&dir).map_err(|e| InterpreterError::RuntimeError {
            message: format!("testing.snapshot: cannot create {}: {}", dir.display(), e),
        })?;
        std::fs::write(&path, text).map_err(|e| InterpreterError::RuntimeError {
            message: format!("testing.snapshot: cannot write {}: {}", path.display(), e),
        })
    };
    match std::fs::read_to_string(&path) {
        Ok(expected) if expected == actual => {
            crate::stdlib::testing::record_pass();
            Ok(Value::Unit)
        }
        Ok(expected) if Some(&expected) == quoted.as_ref() && !update => {
            crate::stdlib::testing::record_pass();
            Ok(Value::Unit)
        }
        Ok(expected) if update => {
            write(&actual)?;
            crate::stdlib::testing::record_pass();
            let _ = expected;
            Ok(Value::Unit)
        }
        Ok(expected) => {
            crate::stdlib::testing::record_fail();
            crate::tools::test_events::note_values(
                "snapshot",
                &Value::String(std::sync::Arc::new(expected.clone())),
                &Value::String(std::sync::Arc::new(actual.clone())),
            );
            Err(InterpreterError::RuntimeError {
                message: format!(
                    "snapshot '{}' changed ({}):\n── recorded ──\n{}\n── now ──\n{}\nset OLANG_UPDATE_SNAPSHOTS=1 (or UPDATE_SNAPSHOTS=1, or pass #{{ \"update\": true }}) to accept the new form",
                    name,
                    path.display(),
                    expected,
                    actual
                ),
            })
        }
        // In CI (`OLANG_SNAPSHOTS=ci`) a snapshot never recorded fails:
        // written and passed, a deleted or uncommitted one kept the run
        // green (OL-176).
        Err(_)
            if !update
                && std::env::var("OLANG_SNAPSHOTS").is_ok_and(|v| v.eq_ignore_ascii_case("ci")) =>
        {
            crate::stdlib::testing::record_fail();
            Err(InterpreterError::RuntimeError {
                message: format!(
                    "snapshot '{}' is not recorded ({} does not exist) and OLANG_SNAPSHOTS=ci: record it with a run without it, and commit it",
                    name,
                    path.display()
                ),
            })
        }
        Err(_) => {
            write(&actual)?;
            crate::stdlib::testing::record_pass();
            Ok(Value::Unit)
        }
    }
}

/// An error's text without the category prefixes the reporter adds
/// ("Runtime error: ", "Type error: ") — the message an `attempt` hands
/// back is the cause, as a `raise` would have printed it.
pub(crate) fn strip_error_prefixes(text: &str) -> String {
    let mut t = text;
    loop {
        let next = ["Runtime error: ", "Type error: "]
            .iter()
            .find_map(|p| t.strip_prefix(p));
        match next {
            Some(rest) => t = rest,
            None => return t.to_string(),
        }
    }
}

/// The most elements a builtin builds a list of, or bytes a string, from a
/// count it is given (`range`, `col.filled`, `str.repeat`, `str.pad_*`):
/// past it the answer is an error, not an allocation that aborts the
/// process (a meta fn's `str.repeat("x", 1 << 62)` killed the language
/// server; release builds abort on any panic).
pub const MAX_BUILT_LEN: i64 = 1 << 28;

/// A range's integers as a list, built so it can fail rather than end the
/// process: its room asked for first (an allocation refused is an error),
/// and a stop asked for (an interrupt, a plugin's `call_budget` past its
/// time) heard every million elements.
fn range_list(start: i64, end: i64, step: i64) -> Result<Value, InterpreterError> {
    let count = if (step > 0 && start < end) || (step < 0 && start > end) {
        ((end as i128 - start as i128).abs() + step.unsigned_abs() as i128 - 1)
            / step.unsigned_abs() as i128
    } else {
        0
    };
    let mut result: Vec<Value> = Vec::new();
    result
        .try_reserve_exact(count as usize)
        .map_err(|_| InterpreterError::RuntimeError {
            message: format!("range: no memory for {count} elements"),
        })?;
    let mut i = start;
    let mut n: u64 = 0;
    while (step > 0 && i < end) || (step < 0 && i > end) {
        result.push(Value::Integer(i));
        n += 1;
        if n & 0xF_FFFF == 0 && crate::interrupt::pending() {
            return Err(crate::interrupt::interpreter_error());
        }
        match i.checked_add(step) {
            Some(x) => i = x,
            None => break,
        }
    }
    Ok(Value::List(result.into()))
}

/// What `v[k]` on a map, an object or a struct says when `k` is not a key:
/// every tier words it the same (tier agreement).
pub const INDEX_KEY_ERROR: &str =
    "a map or object is indexed by a key: a String (or an Int, Float or Bool, read as its text)";

/// The key `v[k]` reads on a map, an object or a struct — `map_get`'s:
/// a string as itself, an integer, float or boolean as its text. None for
/// anything else.
pub fn index_key(key: &Value) -> Option<std::borrow::Cow<'_, str>> {
    use std::borrow::Cow;
    match key {
        Value::String(s) => Some(Cow::Borrowed(s.as_str())),
        Value::Integer(i) => Some(Cow::Owned(i.to_string())),
        Value::Float(f) => Some(Cow::Owned(crate::ast::float_key_text(*f))),
        Value::Boolean(b) => Some(Cow::Owned(b.to_string())),
        _ => None,
    }
}

/// The least (`keep` Less) or greatest (Greater) of `items`, the first of
/// equal ones winning, by `<`'s order (`ops::value_ordering`: numbers, an
/// Int and a Float exactly; strings; Dates; tuples and lists element by
/// element),
/// Bools among Bools too. Two values `<` cannot order raise, as `sort`
/// does (OL-338, OL-391): `min([3, "a"])` has no answer, whatever the
/// order of the list.
fn extreme(
    name: &str,
    items: &[Value],
    keep: std::cmp::Ordering,
) -> Result<Value, InterpreterError> {
    let mut best = &items[0];
    for item in &items[1..] {
        let ord = match (item, best) {
            (Value::Boolean(a), Value::Boolean(b)) => a.cmp(b),
            _ => crate::interpreter::ops::value_ordering(item, best).map_err(|e| match e {
                InterpreterError::TypeError { message } => InterpreterError::TypeError {
                    message: format!("{name}: {message}"),
                },
                other => other,
            })?,
        };
        if ord == keep {
            best = item;
        }
    }
    Ok(best.clone())
}

/// A Float sum as `sum` answers it: finite, or the overflow `+` raises
/// (OL-355). Once past f64 a sum never comes back, so the total tells.
fn sum_float(total: f64) -> Result<Value, InterpreterError> {
    if total.is_finite() {
        Ok(Value::Float(total))
    } else {
        Err(InterpreterError::RuntimeError {
            message: format!("sum: {}", crate::ast::float_overflow_message("addition")),
        })
    }
}

/// The first `DYLD_*` / `LD_*` variable an options map's `env` names, in
/// any argument of a call that starts a process.
fn loader_var_in_options(arguments: &[Value]) -> Option<String> {
    arguments.iter().find_map(|a| {
        let env = a.record_fields()?.get("env")?.record_fields()?;
        env.keys()
            .find(|k| crate::caps::is_loader_var(k))
            .map(|k| k.to_string())
    })
}
