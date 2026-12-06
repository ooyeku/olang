//! Native extension values and OVM modules.
//!
//! An OVM module is a Rust component that plugs native value types and
//! native functions into *both* execution tiers at once. The contract is
//! deliberately small — a name, some stdlib-style namespaces, a function
//! dispatcher, and first refusal on binary operators that touch the
//! module's values. See `docs/ods.md` for the full design.
//!
//! The load-bearing property is [`NativeHandle`]: one `Arc` that the
//! interpreter's `Value::Native` and the OVM's `ValueData::Native` hold
//! in common. Crossing the tier boundary is a refcount bump, never a
//! conversion, so the lossy-round-trip failure mode that once kept maps
//! and enums off the bytecode tier is unrepresentable for native values.

use crate::ast::{BinaryOp, BitwiseOp, UnaryOp, Value};
use std::any::Any;
use std::fmt;
use std::sync::Arc;
use std::sync::LazyLock;

/// A value type owned by an OVM module (e.g. an ods array).
///
/// Implementations carry the obligations `Value` already imposes on every
/// variant: a `typeof` name, a display form, structural equality, and a
/// serialized form. `as_any` gives the owning module's kernels their
/// downcast back to the concrete type.
pub trait NativeObject: fmt::Debug + Send + Sync {
    /// The owning module's registered name (e.g. "ods").
    fn module(&self) -> &'static str;

    /// What `typeof` returns for this value.
    fn type_name(&self) -> &'static str;

    /// What `to_string`, `println`, and template interpolation show.
    fn display(&self) -> String;

    /// Structural equality against another native value. Callers pass any
    /// native object; implementations should downcast and return false on
    /// a type mismatch.
    fn native_eq(&self, other: &dyn NativeObject) -> bool;

    /// Downcast support for the owning module's kernels.
    fn as_any(&self) -> &dyn Any;

    /// Is this value confined to one thread? `Some(id)` names the thread
    /// that created it; the default `None` means the value is free to
    /// cross, which is true of every immutable native.
    ///
    /// Confinement is what keeps olang's central guarantee structural: no
    /// two threads can reach the same mutable location, so the absence of
    /// data races is not a matter of discipline. `cell` was the first such
    /// value and the check was written against `CellObject` by name; that
    /// only works until there is a second one, so it asks the value
    /// instead. A new confined native gets `chan.send`'s refusal for free,
    /// which is the crossing most likely to be forgotten.
    fn confined_to(&self) -> Option<std::thread::ThreadId> {
        None
    }

    /// This value's part of `hash(v)`: 64 bits that two values equal by
    /// `native_eq` share, the same in every run. `None` — the default —
    /// means it has no hash (a cell, a channel: compared by identity), and
    /// `hash` raises naming the type.
    fn hash64(&self) -> Option<u64> {
        None
    }

    /// The length `len(value)` reports, when this value has one. `None` —
    /// the default — keeps the language's "len: argument must be ..."
    /// error; a sequence-like native (Bytes) answers here and `len`
    /// works on it in both tiers.
    fn length(&self) -> Option<usize> {
        None
    }

    /// Subscript this value: what `value[key]` evaluates to.
    ///
    /// `None` — the default — means the type is not subscriptable and the
    /// language's own "cannot be indexed" error stands. `Some(Err(..))`
    /// is a native that *is* subscriptable but was given a key it cannot
    /// use, and its message is far more useful than the generic one: a
    /// Frame can say which columns it actually has.
    ///
    /// Reaching a column is the single most repeated gesture in data
    /// code — `ods.column` and `ods.get` are 13% of all `ods` calls in
    /// this repository — so it earns syntax. It stays read-only: there is
    /// no matching `index_set`, because native values here are immutable
    /// and a `f["a"] = x` that silently returned a copy would be a trap.
    fn index(&self, _key: &Value) -> Option<Result<Value, String>> {
        None
    }

    /// A field read: what `value.name` evaluates to, when `name` is not
    /// one of the value's methods (a method's name always means the
    /// method, so `f.sum` never reads a column called `sum`: `f["sum"]`
    /// does). `None` — the default — is the "has no field" error; a
    /// Frame answers with its column.
    fn field(&self, _name: &str) -> Option<Result<Value, String>> {
        None
    }

    /// The values this one holds, for the cycle collector
    /// (`crate::cycles`): `visit` once for each value it holds a
    /// reference of its own to, then `true`. The default `false` means
    /// the value does not say, and the collector takes whatever it holds
    /// as held from outside: a loop through it is never freed, and
    /// nothing is freed wrongly. Must not block (take locks with
    /// `try_lock`, answering `false` when one is busy) and must not run
    /// olang code.
    fn trace(&self, _visit: &mut dyn FnMut(Traced<'_>)) -> bool {
        false
    }

    /// Let go of what this value holds: the collector found it in a loop
    /// nothing outside reaches. Only a value that answers `trace` is
    /// asked. Must not block.
    fn break_cycle(&self) {}
}

/// A value a native holds, as `NativeObject::trace` reports it.
pub enum Traced<'a> {
    Value(&'a Value),
    Ovm(&'a crate::ovm::value::OvmValue),
}

/// Shared handle to a native value: the single allocation both tiers hold.
///
/// The inner Box keeps this a *thin* pointer (8 bytes): OvmValue is pinned
/// at 16 bytes because registers copy it on every VM move, and a fat
/// `Arc<dyn>` would push it to 24. The extra indirection is paid once per
/// kernel call, never per element or per register move.
#[derive(Clone)]
pub struct NativeHandle(pub Arc<Box<dyn NativeObject>>);

/// How many thread-confined natives (cells, row readers: those whose
/// `confined_to` is `Some`) are alive in the process. While it is 0 no
/// value can hold one, so `chan.send` skips the walk that looks for one
/// and a send costs the same for any message size (OL-429).
static CONFINED_LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Held by every confined native for as long as it lives: counted in
/// [`CONFINED_LIVE`] while it is.
pub struct ConfinedLive(());

impl ConfinedLive {
    pub fn new() -> ConfinedLive {
        CONFINED_LIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ConfinedLive(())
    }
}

impl Default for ConfinedLive {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ConfinedLive {
    fn drop(&mut self) {
        CONFINED_LIVE.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Whether any thread-confined native is alive in the process. A value
/// made on another thread is visible here only after a send or a join,
/// which synchronises, so a confined value inside a value in hand is
/// always counted.
pub fn any_confined_live() -> bool {
    CONFINED_LIVE.load(std::sync::atomic::Ordering::Relaxed) != 0
}

impl NativeHandle {
    pub fn new(obj: impl NativeObject + 'static) -> Self {
        Self(Arc::new(Box::new(obj)))
    }

    /// Identity, not structural equality — true only for the same allocation.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for NativeHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NativeHandle({:?})", self.0)
    }
}

impl PartialEq for NativeHandle {
    fn eq(&self, other: &Self) -> bool {
        self.0.native_eq(other.0.as_ref().as_ref())
    }
}

// A native value serializes as an opaque tagged record — the payload lives
// in Rust, not in data, so deserialization is refused rather than silently
// producing a different value.
impl serde::Serialize for NativeHandle {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = serializer.serialize_struct("Native", 3)?;
        st.serialize_field("__native__", self.0.module())?;
        st.serialize_field("type", self.0.type_name())?;
        st.serialize_field("repr", &self.0.display())?;
        st.end()
    }
}

impl<'de> serde::Deserialize<'de> for NativeHandle {
    fn deserialize<D: serde::Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(serde::de::Error::custom(
            "native values cannot be deserialized",
        ))
    }
}

/// An OVM module: native types plus native functions, plugged into both
/// tiers through one registry.
pub trait OvmModule: Send + Sync {
    /// Stable name; doubles as the namespace prefix (`ods.foo`).
    fn name(&self) -> &'static str;

    /// Stdlib-style namespaces to register — the same shape
    /// `stdlib::get_stdlib` entries have (a "Module" struct of builtins).
    fn namespaces(&self) -> Vec<(String, Value)>;

    /// Called by both tiers' builtin dispatch for `<name>.<func>` calls.
    fn dispatch(&self, func: &str, args: Vec<Value>) -> Result<Value, String>;

    /// First refusal on a binary operator with a Native operand of this
    /// module. `None` means "not mine" and falls through to the normal
    /// type-error path — identically in both tiers.
    fn binary_op(&self, op: &BinaryOp, lhs: &Value, rhs: &Value) -> Option<Result<Value, String>>;

    /// First refusal on `-v` and `!v` with `v` a Native of this module.
    /// `None` falls through to the language's own type error.
    fn unary_op(&self, _op: &UnaryOp, _value: &Value) -> Option<Result<Value, String>> {
        None
    }

    /// First refusal on `a & b`, `a | b`, `a ^ b` (and the shifts) with a
    /// Native operand of this module: a Bool Series' masks combine here.
    fn bitwise_op(
        &self,
        _op: &BitwiseOp,
        _lhs: &Value,
        _rhs: &Value,
    ) -> Option<Result<Value, String>> {
        None
    }
}

/// Every module: the compiled-in ones (Cargo features decide the set) and
/// a project's Rust extensions. Built once, so both tiers observe the
/// identical registry with no locks.
pub fn registered_modules() -> &'static [Arc<dyn OvmModule>] {
    static MODULES: LazyLock<Vec<Arc<dyn OvmModule>>> = LazyLock::new(|| {
        // From here on the module set is fixed: a project's Rust
        // extensions (crate::ext) are installed before anything runs.
        crate::ext::freeze();
        let mut modules = compiled_modules();
        modules.extend(crate::ext::modules());
        modules
    });
    &MODULES
}

/// The modules compiled into olang itself, without a project's
/// extensions.
#[allow(clippy::vec_init_then_push)] // push sites are cfg-gated per module
pub fn compiled_modules() -> Vec<Arc<dyn OvmModule>> {
    #[allow(unused_mut)]
    let mut modules: Vec<Arc<dyn OvmModule>> = Vec::new();
    modules.push(Arc::new(crate::ods::OdsModule));
    modules.push(Arc::new(crate::ods::StatsModule));
    modules.push(Arc::new(crate::ods::PlotModule));
    modules.push(Arc::new(crate::ods::LearnModule));
    modules.push(Arc::new(crate::ods::MatModule));
    // Operators for Date values only — the `dates` builtin namespace
    // itself dispatches through the stdlib path.
    modules.push(Arc::new(crate::stdlib::dates::DatesModule));
    // Operators for BigInt values — same arrangement as dates.
    modules.push(Arc::new(crate::stdlib::bigint::BigIntModule));
    // `==` for pmap, pvec and psorted against Maps and Lists.
    modules.push(Arc::new(crate::stdlib::persistent::PersistentModule));
    modules
}

pub fn module_named(name: &str) -> Option<&'static Arc<dyn OvmModule>> {
    registered_modules().iter().find(|m| m.name() == name)
}

/// Offer a binary operation to the module owning a Native operand.
///
/// Both tiers call this — the interpreter from `eval_binary_op`, the VM
/// from `execute_binary_op` — on the same Arc-shared values, so operator
/// behavior cannot diverge across the tier boundary. Returns `None` when
/// neither operand is native, or when the owning module declines; equality
/// between two natives then falls back to structural `native_eq` so `==`
/// works even for types whose module defines no operators.
pub fn binary_op_hook(op: &BinaryOp, lhs: &Value, rhs: &Value) -> Option<Result<Value, String>> {
    let owner = match (lhs, rhs) {
        (Value::Native(h), _) => h.0.module(),
        (_, Value::Native(h)) => h.0.module(),
        _ => return None,
    };
    if let Some(module) = module_named(owner)
        && let Some(result) = module.binary_op(op, lhs, rhs)
    {
        return Some(result);
    }
    if let (Value::Native(a), Value::Native(b)) = (lhs, rhs) {
        match op {
            BinaryOp::Equal => return Some(Ok(Value::Boolean(a == b))),
            BinaryOp::NotEqual => return Some(Ok(Value::Boolean(a != b))),
            _ => {}
        }
    }
    None
}

/// The module owning a Native operand of a binary form, left first.
fn owner_of<'a>(lhs: &'a Value, rhs: &'a Value) -> Option<&'static str> {
    match (lhs, rhs) {
        (Value::Native(h), _) => Some(h.0.module()),
        (_, Value::Native(h)) => Some(h.0.module()),
        _ => None,
    }
}

/// Offer `-v` / `!v` to the module owning a Native operand. Both tiers
/// call this, the interpreter from `eval_unary_op` and the VM from its
/// Neg and Not instructions, on the same Arc-shared value.
pub fn unary_op_hook(op: &UnaryOp, value: &Value) -> Option<Result<Value, String>> {
    let Value::Native(h) = value else { return None };
    module_named(h.0.module())?.unary_op(op, value)
}

/// Offer a bitwise operator to the module owning a Native operand.
pub fn bitwise_op_hook(op: &BitwiseOp, lhs: &Value, rhs: &Value) -> Option<Result<Value, String>> {
    module_named(owner_of(lhs, rhs)?)?.bitwise_op(op, lhs, rhs)
}

/// `a @ b`: the product, which only a native value defines (a Matrix, or
/// two Series for their dot product). Plain values have no product.
pub fn matmul(lhs: &Value, rhs: &Value) -> Result<Value, String> {
    if let Some(owner) = owner_of(lhs, rhs)
        && let Some(module) = module_named(owner)
        && let Some(result) = module.binary_op(&BinaryOp::MatMul, lhs, rhs)
    {
        return result;
    }
    Err(format!(
        "`@` needs a Matrix or Series on each side, got {} and {}",
        lhs.type_name(),
        rhs.type_name()
    ))
}

/// `value.name` on a native value: its field, unless `name` is one of its
/// methods (then the read is a mistake for the call, and says so).
pub fn field_hook(h: &NativeHandle, name: &str) -> Result<Value, String> {
    let type_name = h.0.type_name();
    if let Some(full) = crate::native_sig::method_target(h.0.module(), type_name, name) {
        let column = match h.0.field(name) {
            Some(Ok(_)) => format!(" — a column of that name is read as `value[\"{}\"]`", name),
            _ => String::new(),
        };
        return Err(format!(
            "'{}' is a method of a {} ({}): call it, `value.{}(…)`{}",
            name, type_name, full, name, column
        ));
    }
    match h.0.field(name) {
        Some(result) => result,
        None => Err(format!("a {} has no field '{}'", type_name, name)),
    }
}
