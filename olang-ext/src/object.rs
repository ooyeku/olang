//! Values of an extension's own type: a decoded image, a connection, a
//! parser's state. They stay in Rust; olang holds them by reference.

use crate::value::ExtValue;
use std::any::Any;
use std::fmt;
use std::sync::Arc;

/// A type an extension owns.
///
/// olang shows it with [`display`](ExtObject::display), compares it with
/// [`equals`](ExtObject::equals), reads `value.name` through
/// [`field`](ExtObject::field), and calls its methods as the module's
/// functions: `img.resize(64, 64)` is `image.resize(img, 64, 64)`. The
/// module names its types with [`Module::ty`](crate::Module::ty).
///
/// A value is immutable as far as olang is concerned. A type that holds
/// state it changes (behind a lock) answers `true` from
/// [`confined`](ExtObject::confined), and olang keeps it on the thread
/// that made it: `spawn` and `chan.send` refuse it.
pub trait ExtObject: Any + Send + Sync {
    /// What `typeof` returns: `"Image"`. Unique among the extensions a
    /// project builds in.
    fn type_name(&self) -> &'static str;

    /// What `println`, `to_string` and interpolation show.
    fn display(&self) -> String {
        format!("<{}>", self.type_name())
    }

    /// `==` against another value of an extension type. The default is
    /// identity: the same value, not an equal one.
    fn equals(&self, other: &dyn ExtObject) -> bool {
        std::ptr::addr_eq(self as *const Self, other as *const dyn ExtObject)
    }

    /// `value.name`: `Some` for a field this type has. Methods win: a
    /// field named like one of the module's functions is not reachable
    /// this way.
    fn field(&self, _name: &str) -> Option<ExtValue> {
        None
    }

    /// The field names `field` answers, for the checker and `:help`.
    fn fields(&self) -> &'static [&'static str] {
        &[]
    }

    /// `hash(value)`: 64 bits equal values share. `None`, the default,
    /// means the type cannot be hashed (or used as a set member).
    fn hash64(&self) -> Option<u64> {
        None
    }

    /// Whether the value must stay on the thread that made it.
    fn confined(&self) -> bool {
        false
    }
}

/// The `typeof` name of an extension type, known without a value: what
/// an argument error says it wanted. `type_name` returns the same.
pub trait Named {
    const NAME: &'static str;
}

impl dyn ExtObject {
    /// This value as `T`, when it is one.
    pub fn downcast_ref<T: ExtObject>(&self) -> Option<&T> {
        (self as &dyn Any).downcast_ref::<T>()
    }
}

/// A shared value of an extension type: one `Arc`, the same on both sides
/// of the boundary.
#[derive(Clone)]
pub struct Obj(Arc<dyn ExtObject>);

impl Obj {
    pub fn new<T: ExtObject>(value: T) -> Obj {
        Obj(Arc::new(value))
    }

    /// Wraps a value already shared.
    pub fn from_arc(value: Arc<dyn ExtObject>) -> Obj {
        Obj(value)
    }

    pub fn as_dyn(&self) -> &dyn ExtObject {
        &*self.0
    }

    pub fn arc(&self) -> &Arc<dyn ExtObject> {
        &self.0
    }

    pub fn downcast_ref<T: ExtObject>(&self) -> Option<&T> {
        self.as_dyn().downcast_ref::<T>()
    }

    pub fn type_name(&self) -> &'static str {
        self.0.type_name()
    }

    pub fn display(&self) -> String {
        self.0.display()
    }

    /// The same value (not merely an equal one), or equal by its type.
    pub fn same_as(&self, other: &Obj) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.equals(other.as_dyn())
    }
}

impl fmt::Debug for Obj {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.display())
    }
}

/// A value of an extension type, ready to return: `ret(obj(img))` or
/// `Ok(obj(img))`.
pub fn obj<T: ExtObject>(value: T) -> ExtValue {
    ExtValue::Object(Obj::new(value))
}
