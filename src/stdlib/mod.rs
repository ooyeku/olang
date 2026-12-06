//! The standard library: each module (`fs`, `http`, `json`, `ods`, ...)
//! and the table a program's `use` and dotted calls resolve against.

use crate::ast::Value;
use std::sync::Arc;

pub mod asset;
pub mod base64;
pub mod bigint;
pub mod bytes;
pub mod cancel;
pub mod caps_mod;
pub mod cell;
pub mod chan;
pub mod collections;
pub mod compress;
pub mod crypto;
pub mod csv;
pub mod dates;
#[cfg(feature = "native")]
pub mod db;
pub mod dom;
pub mod embedded;
pub mod features;
#[cfg(feature = "native")]
pub mod fs;
#[cfg(feature = "native")]
pub mod fs_scan;
// The freedesktop.org Trash, which `fs.trash` uses on Linux. Compiled on
// every Unix so its tests run on a Mac; only Linux calls it.
#[cfg(all(feature = "native", unix))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod fs_trash;
#[cfg(feature = "native")]
pub mod fs_watch;
#[cfg(feature = "gui")]
pub mod gui;
#[cfg(feature = "native")]
pub mod http;
pub mod json;
pub mod lexers;
pub mod math;
pub mod md;
pub mod meta;
#[cfg(feature = "native")]
pub mod os;
pub mod peg;
pub mod persistent;
#[cfg(feature = "native")]
pub mod proc;
#[cfg(feature = "native")]
pub(crate) mod proc_reader;
#[cfg(feature = "native")]
pub mod pty;
pub mod random;
#[cfg(feature = "regex-module")]
pub mod regex_mod;
#[cfg(feature = "native")]
pub mod runtime;
pub mod shared;
pub mod string;
pub mod task;
pub mod testing;
pub mod text;
pub mod time;
#[cfg(feature = "toad")]
pub mod toad;
pub mod tokens;
pub mod toml_mod;
#[cfg(feature = "native")]
pub mod tty;
pub mod value_codec;
pub mod vec;
#[cfg(feature = "native")]
pub mod vt;
pub mod weak;

/// The native modules' names (`str`, `math`, `ods`, `plot`, ...) and each
/// one's members, built once per process from `get_stdlib`.
pub fn native_members() -> &'static std::collections::HashMap<String, Vec<String>> {
    static NAMES: std::sync::OnceLock<std::collections::HashMap<String, Vec<String>>> =
        std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        get_stdlib()
            .iter()
            .map(|(name, module)| {
                let members = match module {
                    crate::ast::Value::Struct { fields, .. } => fields.keys().cloned().collect(),
                    _ => Vec::new(),
                };
                (name.clone(), members)
            })
            .collect()
    })
}

/// Whether `name` names a stdlib module: a native one (`plot`, `str`) or
/// an embedded one of the advertised surface (`gg`, `ml`, `ui`). An import
/// never rebinds such a name to anything but the module itself — `use gg`
/// leaves `plot` the plot module, `use gg { plot }` is refused (alias
/// it: `use gg { plot as ggplot }`).
pub fn is_module_name(name: &str) -> bool {
    native_members().contains_key(name) || embedded::is_public(name)
}

pub fn get_stdlib() -> crate::ast::ValueMap {
    let mut stdlib = builtin_stdlib();
    // OVM extension modules (ods, ...) and a project's Rust extensions
    // contribute their namespaces through the registry, so both tiers and
    // the stdlib agree on one module set.
    for module in crate::native::registered_modules() {
        for (name, value) in module.namespaces() {
            stdlib.insert(name, value);
        }
    }
    stdlib
}

/// The stdlib's own modules, without the registry's: what an extension's
/// name is checked against before the registry exists.
pub fn builtin_stdlib() -> crate::ast::ValueMap {
    let mut stdlib = crate::ast::ValueMap::default();
    stdlib.insert("asset".to_string(), asset::create_asset_module());
    stdlib.insert("base64".to_string(), base64::create_base64_module());
    stdlib.insert("bigint".to_string(), bigint::create_bigint_module());
    stdlib.insert("bytes".to_string(), bytes::create_bytes_module());
    stdlib.insert("compress".to_string(), compress::create_compress_module());
    stdlib.insert("meta".to_string(), meta::create_meta_module());
    stdlib.insert("md".to_string(), md::create_md_module());
    stdlib.insert("col".to_string(), collections::create_collections_module());
    stdlib.insert("crypto".to_string(), crypto::create_crypto_module());
    #[cfg(feature = "native")]
    stdlib.insert("db".to_string(), db::create_db_module());
    stdlib.insert("csv".to_string(), csv::create_csv_module());
    stdlib.insert("dates".to_string(), dates::create_dates_module());
    stdlib.insert("vec".to_string(), vec::create_vec_module());
    #[cfg(feature = "native")]
    stdlib.insert("fs".to_string(), fs::create_fs_module());
    #[cfg(feature = "native")]
    stdlib.insert("http".to_string(), http::create_http_module());
    stdlib.insert("json".to_string(), json::create_json_module());
    stdlib.insert("toml".to_string(), toml_mod::create_toml_module());
    stdlib.insert("chan".to_string(), chan::create_chan_module());
    stdlib.insert("caps".to_string(), caps_mod::create_caps_module());
    stdlib.insert("cell".to_string(), cell::create_cell_module());
    stdlib.insert("cancel".to_string(), cancel::create_cancel_module());
    stdlib.insert("weak".to_string(), weak::create_weak_module());
    stdlib.insert("shared".to_string(), shared::create_shared_module());
    stdlib.insert("pmap".to_string(), persistent::create_pmap_module());
    stdlib.insert("pvec".to_string(), persistent::create_pvec_module());
    stdlib.insert("psorted".to_string(), persistent::create_psorted_module());
    stdlib.insert("value".to_string(), value_codec::create_value_module());
    stdlib.insert("task".to_string(), task::create_task_module());
    stdlib.insert("math".to_string(), math::create_math_module());
    #[cfg(feature = "native")]
    stdlib.insert("os".to_string(), os::create_os_module());
    #[cfg(feature = "native")]
    stdlib.insert("runtime".to_string(), runtime::create_runtime_module());
    // the browser's: `bind` alone, so `ui`'s controls work there
    #[cfg(not(feature = "native"))]
    stdlib.insert("runtime".to_string(), crate::controls::bind_only_module());
    #[cfg(feature = "native")]
    stdlib.insert("proc".to_string(), proc::create_proc_module());
    #[cfg(feature = "native")]
    stdlib.insert("pty".to_string(), pty::create_pty_module());
    #[cfg(feature = "native")]
    stdlib.insert("vt".to_string(), vt::create_vt_module());
    stdlib.insert("random".to_string(), random::create_random_module());
    #[cfg(feature = "native")]
    stdlib.insert("sim".to_string(), crate::sim::surface::create_sim_module());
    stdlib.insert("testing".to_string(), testing::create_testing_module());
    stdlib.insert("str".to_string(), string::create_string_module());
    #[cfg(feature = "regex-module")]
    stdlib.insert("re".to_string(), regex_mod::create_regex_module());
    stdlib.insert("time".to_string(), time::create_time_module());
    #[cfg(feature = "native")]
    stdlib.insert("tty".to_string(), tty::create_tty_module());
    #[cfg(feature = "gui")]
    stdlib.insert("gui".to_string(), gui::create_gui_module());
    #[cfg(feature = "toad")]
    stdlib.insert("toad".to_string(), toad::create_toad_module());
    stdlib.insert("dom".to_string(), dom::create_dom_module());
    // `peg`'s native matching core: internal, `peg.ol` its only caller
    stdlib.insert("__peg".to_string(), peg::create_module());
    stdlib
}

/// Standardized error utilities for stdlib modules
/// Misuse errors: a wrong argument count or type.
///
/// These **raise** rather than returning `Err(...)` as a value. The
/// distinction is the stdlib's governing convention as of 0.64:
///
/// - An operation that cannot fail returns its value directly.
/// - An operation that can fail for reasons the caller could reasonably
///   handle — a missing file, an absent environment variable, malformed
///   input — returns `Result`.
/// - An operation *called wrongly* raises, because no caller can sensibly
///   recover from its own bug, and a returned `Err` invites exactly that:
///   `unwrap_or(fs.read_file(), "")` would quietly swallow a typo'd call
///   the same way it swallows a missing file.
///
/// A Rust `Err` from a stdlib function becomes an olang runtime error at
/// the dispatch boundary, which is what makes these raise.
pub mod misuse {
    use super::Value;

    /// Wrong number of arguments. `expected` is rendered verbatim, so it
    /// can read "2", "1 or 2", or "at least 1".
    pub fn arity(function: &str, expected: &str, got: usize) -> Box<dyn std::error::Error> {
        format!("{function} expects {expected} argument(s), got {got}").into()
    }

    /// Wrong argument type, named by position or parameter name.
    pub fn arg_type(
        function: &str,
        which: &str,
        expected: &str,
        got: &Value,
    ) -> Box<dyn std::error::Error> {
        format!(
            "{function}: {which} must be {expected}, got {}",
            got.type_name()
        )
        .into()
    }

    /// An argument that is the right type but outside the allowed range.
    pub fn arg_value(function: &str, detail: &str) -> Box<dyn std::error::Error> {
        format!("{function}: {detail}").into()
    }
}

pub mod error_utils {
    use super::*;

    /// Create a standardized argument count error
    pub fn arity_error(function_name: &str, expected: usize, got: usize) -> Value {
        Value::Err(Box::new(Value::String(Arc::new(format!(
            "{} expects {} argument{}, got {}",
            function_name,
            expected,
            if expected == 1 { "" } else { "s" },
            got
        )))))
    }

    /// Create a standardized type error
    pub fn type_error(
        function_name: &str,
        argument_name: &str,
        expected_type: &str,
        actual_type: &str,
    ) -> Value {
        Value::Err(Box::new(Value::String(Arc::new(format!(
            "{}: {} must be {}, got {}",
            function_name, argument_name, expected_type, actual_type
        )))))
    }

    /// Create a standardized validation error
    pub fn validation_error(function_name: &str, message: &str) -> Value {
        Value::Err(Box::new(Value::String(Arc::new(format!(
            "{}: {}",
            function_name, message
        )))))
    }

    /// Create a standardized operation error
    pub fn operation_error(function_name: &str, operation: &str, details: &str) -> Value {
        Value::Err(Box::new(Value::String(Arc::new(format!(
            "{} failed to {}: {}",
            function_name, operation, details
        )))))
    }

    /// Create a standardized not found error
    pub fn not_found_error(function_name: &str, item_type: &str, identifier: &str) -> Value {
        Value::Err(Box::new(Value::String(Arc::new(format!(
            "{}: {} '{}' not found",
            function_name, item_type, identifier
        )))))
    }

    /// Create a standardized success result
    pub fn success(value: Value) -> Value {
        Value::Ok(Box::new(value))
    }

    /// Get the type name of a value for error messages
    pub fn get_type_name(value: &Value) -> &'static str {
        match value {
            Value::Integer(_) => "integer",
            Value::Float(_) => "float",
            Value::String(_) => "string",
            Value::Boolean(_) => "boolean",
            Value::List(_) => "list",
            Value::Tuple(_) => "tuple",
            Value::Struct { .. } => "struct",
            Value::Function(_) => "function",
            Value::Builtin(_) => "builtin function",
            Value::Range { .. } => "range",
            Value::Unit => "unit",
            Value::Ok(_) => "Ok",
            Value::Err(_) => "Err",
            Value::Enum(_) => "enum",
            Value::EnumConstructor(_) => "enum_constructor",
            Value::Map(_) => "map",
            Value::TypeInfo(_) => "type",
            Value::Native(handle) => handle.0.type_name(),
        }
    }
}

/// A wait's limit, where a function takes one: a non-negative number
/// of milliseconds, or the options form every timeout shares,
/// `#{ "timeout_ms": n }` (its only key). `None` for anything else.
pub(crate) fn timeout_ms_arg(v: &crate::ast::Value) -> Option<u64> {
    use crate::ast::Value;
    fn ms(v: &Value) -> Option<u64> {
        match v {
            Value::Integer(n) if *n >= 0 => Some(*n as u64),
            Value::Float(f) if f.is_finite() && *f >= 0.0 => Some(*f as u64),
            _ => None,
        }
    }
    let fields = match v {
        Value::Map(m) => m.as_ref(),
        Value::Struct { fields, .. } => fields.as_ref(),
        other => return ms(other),
    };
    match (fields.len(), fields.get("timeout_ms")) {
        (1, Some(n)) => ms(n),
        _ => None,
    }
}

/// A call with more arguments than `module.name` takes, said as stdlib.md
/// rule 3 says it: `str.split expects at most 2 arguments, got 3`. `table`
/// is the module's most arguments by function; a name it does not list
/// is not checked here.
pub(crate) fn too_many_args(
    module: &str,
    name: &str,
    given: usize,
    table: &[(&str, usize)],
) -> Option<String> {
    let most = table.iter().find(|(n, _)| *n == name)?.1;
    (given > most).then(|| {
        format!(
            "{module}.{name} expects at most {most} argument{}, got {given}",
            if most == 1 { "" } else { "s" }
        )
    })
}

#[cfg(test)]
mod max_args_tests {
    /// Each module's table says what its functions' help says: a
    /// parameter the help lists is one a call may pass.
    #[test]
    fn help_and_max_args_agree() {
        let help = crate::help::HelpSystem::new();
        for (module, table) in [
            ("str", super::string::MAX_ARGS),
            ("str", super::text::MAX_ARGS),
            ("re", super::regex_mod::MAX_ARGS),
            ("col", super::collections::MAX_ARGS),
        ] {
            for (name, most) in table {
                let Some(doc) = help.get_function(&format!("{module}.{name}")) else {
                    continue;
                };
                let inner =
                    &doc.syntax[doc.syntax.find('(').unwrap() + 1..doc.syntax.rfind(')').unwrap()];
                let params = if inner.trim().is_empty() {
                    0
                } else {
                    inner.split(',').count()
                };
                assert_eq!(params, *most, "{module}.{name}: help says {}", doc.syntax);
            }
        }
    }
}
