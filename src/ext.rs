//! Rust extensions (olang-ext): modules a project builds into its own
//! olang (`olang ext build`).
//!
//! A project's olang calls [`install`] before anything runs. Each module
//! becomes an [`OvmModule`] in the native registry, so it is in scope in
//! every program and both tiers call it through the one dispatch path
//! `ods` takes. Values cross as `olang_ext::ExtValue`: plain values are
//! converted at the call and the return, and a value of an extension's
//! own type is one shared `Arc` on both sides ([`ExtNative`]).
//!
//! What a function may touch is its module's declared capabilities,
//! checked by the same gate as the stdlib's (`effects::cap_of`,
//! `caps::check`): a program run with `--deny net` cannot call a
//! function that declares `net`.

use crate::ast::{BinaryOp, BuiltinFunction, Value, ValueMap};
use crate::caps::CapUse;
use crate::native::{NativeHandle, NativeObject, OvmModule};
use olang_ext::{Args, Cap, Ctx, ExtValue, Module, Obj};
use rustc_hash::FxHashMap;
use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::ThreadId;

/// The installed extensions, in the order the project listed them.
static EXTENSIONS: OnceLock<Vec<Arc<Installed>>> = OnceLock::new();

/// Set once the native registry is built: installing after that would
/// leave the two tiers' view of the module set different.
static FROZEN: AtomicBool = AtomicBool::new(false);

/// Every installed function's capabilities, by full name
/// (`image.resize`). The gate asks this for every call that is not the
/// stdlib's, so it is one hash lookup.
static CAPS_BY_FULL_NAME: OnceLock<FxHashMap<&'static str, &'static [CapUse]>> = OnceLock::new();

/// An installed module, with what dispatch needs ready.
pub struct Installed {
    module: Module,
    /// Each function's index in `module.funcs` and its full name
    /// (`image.resize`, for errors and `Ctx`), by its short name.
    funcs_by_name: FxHashMap<&'static str, (usize, &'static str)>,
}

/// Which module owns each extension type, by `typeof` name: its methods
/// are that module's functions.
static TYPE_OWNERS: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();

/// Install a project's extensions. Called once, before the first program
/// runs; a second call, or a call after the registry was built, is an
/// error, and so is a module that is malformed or whose name or type
/// clashes with the stdlib's or another extension's.
pub fn install(modules: Vec<Module>) -> Result<(), String> {
    if FROZEN.load(Ordering::SeqCst) {
        return Err("extensions must be installed before olang starts running code".into());
    }
    let reserved = reserved_names();
    let mut owners: HashMap<&'static str, &'static str> = HashMap::new();
    let mut installed = Vec::new();
    let mut caps_by_full_name: FxHashMap<&'static str, &'static [CapUse]> = FxHashMap::default();
    for m in modules {
        m.validate()?;
        if reserved.contains(m.name) {
            return Err(format!(
                "extension `{}` has the name of an olang module: rename it",
                m.name
            ));
        }
        if installed
            .iter()
            .any(|i: &Arc<Installed>| i.module.name == m.name)
        {
            return Err(format!("two extensions are named `{}`", m.name));
        }
        for t in &m.types {
            if let Some(other) = owners.insert(t, m.name) {
                return Err(format!(
                    "extensions `{other}` and `{}` both define the type {t}",
                    m.name
                ));
            }
        }
        let mut funcs_by_name = FxHashMap::default();
        for (index, f) in m.funcs.iter().enumerate() {
            let full: &'static str = Box::leak(format!("{}.{}", m.name, f.name).into_boxed_str());
            let caps: Vec<CapUse> = m.caps_of(f).into_iter().map(cap_use).collect();
            funcs_by_name.insert(f.name, (index, full));
            caps_by_full_name.insert(full, Box::leak(caps.into_boxed_slice()));
        }
        installed.push(Arc::new(Installed {
            module: m,
            funcs_by_name,
        }));
    }
    EXTENSIONS
        .set(installed)
        .map_err(|_| "extensions are already installed".to_string())?;
    let _ = CAPS_BY_FULL_NAME.set(caps_by_full_name);
    let _ = TYPE_OWNERS.set(owners);
    Ok(())
}

/// The installed extensions (none in a plain olang).
pub fn installed() -> &'static [Arc<Installed>] {
    EXTENSIONS.get().map(Vec::as_slice).unwrap_or(&[])
}

/// A module's name and, for each function, its name and the
/// capabilities it needs.
pub type Description = (&'static str, Vec<(&'static str, Vec<&'static str>)>);

/// Each installed module, for `olang ext list` and `:help`.
pub fn describe() -> Vec<Description> {
    installed()
        .iter()
        .map(|i| {
            let funcs = i
                .module
                .funcs
                .iter()
                .map(|f| {
                    (
                        f.name,
                        i.module.caps_of(f).into_iter().map(Cap::name).collect(),
                    )
                })
                .collect();
            (i.module.name, funcs)
        })
        .collect()
}

/// Whether `module` is an installed extension's name.
pub fn is_extension(module: &str) -> bool {
    installed().iter().any(|i| i.module.name == module)
}

/// The native registry is being built: no installing after this.
pub(crate) fn freeze() {
    FROZEN.store(true, Ordering::SeqCst);
}

/// The registry's adapters, one per installed module.
pub(crate) fn modules() -> Vec<Arc<dyn OvmModule>> {
    installed()
        .iter()
        .map(|i| Arc::new(Adapter(i.clone())) as Arc<dyn OvmModule>)
        .collect()
}

/// The capabilities the extension function `full_name` needs, or None
/// when it is not one. The gate asks this after the stdlib's own table.
pub fn caps_of(full_name: &str) -> Option<&'static [CapUse]> {
    CAPS_BY_FULL_NAME.get()?.get(full_name).copied()
}

fn cap_use(c: Cap) -> CapUse {
    match c {
        Cap::FsRead => CapUse::FsRead,
        Cap::FsWrite => CapUse::FsWrite,
        Cap::Net => CapUse::Net,
        Cap::Db => CapUse::Db,
        Cap::Proc => CapUse::Proc,
        Cap::Env => CapUse::Env,
    }
}

/// Names an extension cannot take: every stdlib module, native or
/// embedded.
fn reserved_names() -> std::collections::HashSet<String> {
    let mut names: std::collections::HashSet<String> =
        crate::stdlib::builtin_stdlib().keys().cloned().collect();
    for m in crate::native::compiled_modules() {
        for (n, _) in m.namespaces() {
            names.insert(n);
        }
    }
    for n in crate::stdlib::embedded::public_names() {
        names.insert(n.to_string());
    }
    names
}

/// An installed module as the registry sees it.
struct Adapter(Arc<Installed>);

impl OvmModule for Adapter {
    fn name(&self) -> &'static str {
        self.0.module.name
    }

    fn namespaces(&self) -> Vec<(String, Value)> {
        let m = &self.0.module;
        let mut ns = ValueMap::default();
        for f in &m.funcs {
            ns.insert(
                f.name.to_string(),
                Value::Builtin(BuiltinFunction {
                    name: format!("{}.{}", m.name, f.name),
                    // the fewest arguments a call takes, as the stdlib's
                    arity: f.required(),
                }),
            );
        }
        vec![(
            m.name.to_string(),
            Value::Struct {
                type_name: "Module".into(),
                fields: Arc::new(ns).into(),
            },
        )]
    }

    fn dispatch(&self, func: &str, args: Vec<Value>) -> Result<Value, String> {
        let m = &self.0.module;
        let Some(&(index, full)) = self.0.funcs_by_name.get(func) else {
            return Err(format!("{} has no function {func}", m.name));
        };
        let f = &m.funcs[index];
        let (least, most) = (f.required(), f.params.len());
        if args.len() < least || args.len() > most {
            let n = if least == most {
                format!("{most}")
            } else {
                format!("{least} to {most}")
            };
            return Err(format!(
                "{full} takes {n} argument{}, got {}",
                if most == 1 { "" } else { "s" },
                args.len()
            ));
        }
        let mut values = Vec::with_capacity(most);
        for (i, a) in args.iter().enumerate() {
            values.push(to_ext(a).map_err(|what| format!("{full}: {} {what}", f.param_name(i)))?);
        }
        // a parameter left out is ()
        values.resize(most, ExtValue::Unit);
        let cx = Ctx::new(full, crate::interrupt::should_stop);
        let a = Args::new(full, f.params, &values);
        match (f.call)(&cx, &a) {
            Ok(v) => Ok(from_ext(v, m.name)),
            Err(r) if r.is_stopped() || crate::interrupt::should_stop() => {
                Err(crate::interrupt::stop_message())
            }
            Err(r) => {
                let msg = r.message();
                Err(if msg.starts_with(full) {
                    msg.to_string()
                } else {
                    format!("{full}: {msg}")
                })
            }
        }
    }

    fn binary_op(&self, _: &BinaryOp, _: &Value, _: &Value) -> Option<Result<Value, String>> {
        // Operators on extension types are not part of the API yet.
        None
    }
}

/// An olang value as an extension sees it; Err says what was wrong with
/// it, to follow the parameter's name.
pub fn to_ext(v: &Value) -> Result<ExtValue, String> {
    Ok(match v {
        Value::Unit => ExtValue::Unit,
        Value::Boolean(b) => ExtValue::Bool(*b),
        Value::Integer(i) => ExtValue::Int(*i),
        Value::Float(x) => ExtValue::Float(*x),
        Value::String(s) => ExtValue::Str(s.as_str().to_string()),
        Value::List(items) => ExtValue::List(items.iter().map(to_ext).collect::<Result<_, _>>()?),
        Value::Tuple(items) => ExtValue::Tuple(items.iter().map(to_ext).collect::<Result<_, _>>()?),
        Value::Map(m) => ExtValue::Map(map_entries(m)?),
        Value::Struct { fields, .. } => ExtValue::Map(map_entries(fields)?),
        Value::Ok(x) => ExtValue::Ok(Box::new(to_ext(x)?)),
        Value::Err(x) => ExtValue::Err(Box::new(to_ext(x)?)),
        Value::Native(h) => {
            if let Some(n) = h.0.as_any().downcast_ref::<ExtNative>() {
                ExtValue::Object(n.obj.clone())
            } else if let Ok(b) = crate::stdlib::bytes::bytes_of(v) {
                ExtValue::Bytes(b.to_vec())
            } else {
                return Err(format!(
                    "is a {}, which cannot be passed to an extension",
                    h.0.type_name()
                ));
            }
        }
        Value::Function(_) | Value::Builtin(_) => {
            return Err("is a function: extensions do not call olang functions (not yet)".into());
        }
        Value::Range {
            start,
            end,
            inclusive,
        } => {
            let end = if *inclusive { *end + 1 } else { *end };
            ExtValue::List((*start..end).map(ExtValue::Int).collect())
        }
        Value::Enum(_) => {
            return Err("is an enum value, which cannot be passed to an extension".into());
        }
        Value::EnumConstructor(_) | Value::TypeInfo(_) => {
            return Err("is a type, which cannot be passed to an extension".into());
        }
        #[allow(unreachable_patterns)]
        _ => return Err("cannot be passed to an extension".into()),
    })
}

fn map_entries(m: &ValueMap) -> Result<Vec<(String, ExtValue)>, String> {
    m.iter().map(|(k, v)| Ok((k.clone(), to_ext(v)?))).collect()
}

/// An extension's value as an olang value. `module` owns a type the
/// module did not declare (it returned a value of another's type).
pub fn from_ext(v: ExtValue, module: &'static str) -> Value {
    match v {
        ExtValue::Unit => Value::Unit,
        ExtValue::Bool(b) => Value::Boolean(b),
        ExtValue::Int(i) => Value::Integer(i),
        ExtValue::Float(x) => Value::Float(x),
        ExtValue::Str(s) => Value::String(Arc::new(s)),
        ExtValue::Bytes(b) => crate::stdlib::bytes::to_value(b),
        ExtValue::List(items) => Value::List(Arc::new(
            items.into_iter().map(|x| from_ext(x, module)).collect(),
        )),
        ExtValue::Tuple(items) => Value::Tuple(Arc::new(
            items.into_iter().map(|x| from_ext(x, module)).collect(),
        )),
        ExtValue::Map(entries) => {
            let mut m = ValueMap::default();
            for (k, x) in entries {
                m.insert(k, from_ext(x, module));
            }
            Value::Map(Arc::new(m))
        }
        ExtValue::Ok(x) => Value::Ok(Box::new(from_ext(*x, module))),
        ExtValue::Err(x) => Value::Err(Box::new(from_ext(*x, module))),
        ExtValue::Object(obj) => {
            let owner = TYPE_OWNERS
                .get()
                .and_then(|o| o.get(obj.type_name()).copied())
                .unwrap_or(module);
            Value::Native(NativeHandle::new(ExtNative::new(obj, owner)))
        }
    }
}

/// A value of an extension type, inside olang.
pub struct ExtNative {
    obj: Obj,
    module: &'static str,
    /// The thread that made it, when the type is confined to one.
    owner: Option<ThreadId>,
    _live: Option<crate::native::ConfinedLive>,
}

impl ExtNative {
    fn new(obj: Obj, module: &'static str) -> ExtNative {
        let confined = obj.as_dyn().confined();
        ExtNative {
            obj,
            module,
            owner: confined.then(|| std::thread::current().id()),
            _live: confined.then(crate::native::ConfinedLive::new),
        }
    }

    pub fn obj(&self) -> &Obj {
        &self.obj
    }
}

impl std::fmt::Debug for ExtNative {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.obj.display())
    }
}

impl NativeObject for ExtNative {
    fn module(&self) -> &'static str {
        self.module
    }

    fn type_name(&self) -> &'static str {
        self.obj.type_name()
    }

    fn display(&self) -> String {
        self.obj.display()
    }

    fn native_eq(&self, other: &dyn NativeObject) -> bool {
        other
            .as_any()
            .downcast_ref::<ExtNative>()
            .is_some_and(|o| self.obj.same_as(&o.obj))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn confined_to(&self) -> Option<ThreadId> {
        self.owner
    }

    fn hash64(&self) -> Option<u64> {
        self.obj.as_dyn().hash64()
    }

    fn field(&self, name: &str) -> Option<Result<Value, String>> {
        self.obj
            .as_dyn()
            .field(name)
            .map(|v| Ok(from_ext(v, self.module)))
    }
}
