//! Typed conversions between Rust values and [`ExtValue`].
//!
//! A wrong type on the way in raises in olang, naming the function, the
//! parameter and what it got: `fastmath.dot: b must be a List of Float,
//! got String`.

use crate::module::Raise;
use crate::object::Obj;
use crate::value::ExtValue;
use std::collections::{BTreeMap, HashMap};

/// A Rust value an argument converts to.
pub trait FromExt: Sized {
    /// How an error names the expected type: `"Int"`, `"List of Float"`.
    fn expected() -> String;

    /// The value, or `None` when it is not of this type (the caller
    /// writes the error).
    fn from_ext(v: &ExtValue) -> Option<Self>;
}

/// A Rust value a function returns.
pub trait IntoExt {
    fn into_ext(self) -> ExtValue;
}

/// Wrap a return value: `ret(x)` is `Ok(x.into_ext())`.
pub fn ret<T: IntoExt>(value: T) -> Result<ExtValue, Raise> {
    Ok(value.into_ext())
}

macro_rules! scalar {
    ($t:ty, $name:literal, $pat:pat => $out:expr, $into:expr) => {
        impl FromExt for $t {
            fn expected() -> String {
                $name.to_string()
            }
            fn from_ext(v: &ExtValue) -> Option<Self> {
                match v {
                    $pat => Some($out),
                    _ => None,
                }
            }
        }
        impl IntoExt for $t {
            fn into_ext(self) -> ExtValue {
                #[allow(clippy::redundant_closure_call)]
                ($into)(self)
            }
        }
    };
}

scalar!(i64, "Int", ExtValue::Int(i) => *i, ExtValue::Int);
scalar!(bool, "Bool", ExtValue::Bool(b) => *b, ExtValue::Bool);
scalar!(String, "String", ExtValue::Str(s) => s.clone(), ExtValue::Str);

// An Int is accepted where a Float is wanted, as olang's own math does.
impl FromExt for f64 {
    fn expected() -> String {
        "Float".into()
    }
    fn from_ext(v: &ExtValue) -> Option<Self> {
        match v {
            ExtValue::Float(x) => Some(*x),
            ExtValue::Int(i) => Some(*i as f64),
            _ => None,
        }
    }
}
impl IntoExt for f64 {
    fn into_ext(self) -> ExtValue {
        ExtValue::Float(self)
    }
}

// Narrower integers: in range, or a type error naming the range.
macro_rules! int {
    ($($t:ty),*) => {$(
        impl FromExt for $t {
            fn expected() -> String {
                format!("Int in {}..={}", <$t>::MIN, <$t>::MAX)
            }
            fn from_ext(v: &ExtValue) -> Option<Self> {
                match v {
                    ExtValue::Int(i) => <$t>::try_from(*i).ok(),
                    _ => None,
                }
            }
        }
        impl IntoExt for $t {
            fn into_ext(self) -> ExtValue {
                ExtValue::Int(self as i64)
            }
        }
    )*};
}
int!(i32, u32, u16, u8, usize);

impl IntoExt for &str {
    fn into_ext(self) -> ExtValue {
        ExtValue::Str(self.to_string())
    }
}

impl IntoExt for f32 {
    fn into_ext(self) -> ExtValue {
        ExtValue::Float(self as f64)
    }
}

impl IntoExt for () {
    fn into_ext(self) -> ExtValue {
        ExtValue::Unit
    }
}

impl FromExt for ExtValue {
    fn expected() -> String {
        "a value".into()
    }
    fn from_ext(v: &ExtValue) -> Option<Self> {
        Some(v.clone())
    }
}
impl IntoExt for ExtValue {
    fn into_ext(self) -> ExtValue {
        self
    }
}

impl FromExt for Obj {
    fn expected() -> String {
        "a value of an extension type".into()
    }
    fn from_ext(v: &ExtValue) -> Option<Self> {
        match v {
            ExtValue::Object(o) => Some(o.clone()),
            _ => None,
        }
    }
}
impl IntoExt for Obj {
    fn into_ext(self) -> ExtValue {
        ExtValue::Object(self)
    }
}

/// olang's `Bytes`, as an argument or a return value.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Bytes(pub Vec<u8>);

impl FromExt for Bytes {
    fn expected() -> String {
        "Bytes".into()
    }
    fn from_ext(v: &ExtValue) -> Option<Self> {
        match v {
            ExtValue::Bytes(b) => Some(Bytes(b.clone())),
            _ => None,
        }
    }
}
impl IntoExt for Bytes {
    fn into_ext(self) -> ExtValue {
        ExtValue::Bytes(self.0)
    }
}

impl<T: FromExt> FromExt for Vec<T> {
    fn expected() -> String {
        format!("List of {}", T::expected())
    }
    fn from_ext(v: &ExtValue) -> Option<Self> {
        match v {
            ExtValue::List(items) => items.iter().map(T::from_ext).collect(),
            _ => None,
        }
    }
}
impl<T: IntoExt> IntoExt for Vec<T> {
    fn into_ext(self) -> ExtValue {
        ExtValue::List(self.into_iter().map(IntoExt::into_ext).collect())
    }
}

/// `()` is `None`; anything else is the value.
impl<T: FromExt> FromExt for Option<T> {
    fn expected() -> String {
        format!("{} or ()", T::expected())
    }
    fn from_ext(v: &ExtValue) -> Option<Self> {
        match v {
            ExtValue::Unit => Some(None),
            other => T::from_ext(other).map(Some),
        }
    }
}
impl<T: IntoExt> IntoExt for Option<T> {
    fn into_ext(self) -> ExtValue {
        match self {
            Some(v) => v.into_ext(),
            None => ExtValue::Unit,
        }
    }
}

/// A Rust `Result` is olang's `Ok`/`Err`: a failure the program handles.
/// To raise instead (the caller's own mistake), return `Err(Raise)` from
/// the function itself.
impl<T: IntoExt, E: IntoExt> IntoExt for Result<T, E> {
    fn into_ext(self) -> ExtValue {
        match self {
            Ok(v) => ExtValue::Ok(Box::new(v.into_ext())),
            Err(e) => ExtValue::Err(Box::new(e.into_ext())),
        }
    }
}

macro_rules! map_impl {
    ($m:ident) => {
        impl<T: FromExt> FromExt for $m<String, T> {
            fn expected() -> String {
                format!("Map of {}", T::expected())
            }
            fn from_ext(v: &ExtValue) -> Option<Self> {
                match v {
                    ExtValue::Map(entries) => entries
                        .iter()
                        .map(|(k, v)| T::from_ext(v).map(|v| (k.clone(), v)))
                        .collect(),
                    _ => None,
                }
            }
        }
        impl<T: IntoExt> IntoExt for $m<String, T> {
            fn into_ext(self) -> ExtValue {
                ExtValue::Map(self.into_iter().map(|(k, v)| (k, v.into_ext())).collect())
            }
        }
    };
}
map_impl!(BTreeMap);
map_impl!(HashMap);

macro_rules! tuple {
    ($n:literal; $($t:ident $i:tt),+) => {
        impl<$($t: FromExt),+> FromExt for ($($t,)+) {
            fn expected() -> String {
                let parts: Vec<String> = vec![$($t::expected()),+];
                format!("({})", parts.join(", "))
            }
            fn from_ext(v: &ExtValue) -> Option<Self> {
                match v {
                    ExtValue::Tuple(items) | ExtValue::List(items) if items.len() == $n => {
                        Some(($($t::from_ext(&items[$i])?,)+))
                    }
                    _ => None,
                }
            }
        }
        impl<$($t: IntoExt),+> IntoExt for ($($t,)+) {
            fn into_ext(self) -> ExtValue {
                ExtValue::Tuple(vec![$(self.$i.into_ext()),+])
            }
        }
    };
}
tuple!(2; A 0, B 1);
tuple!(3; A 0, B 1, C 2);
tuple!(4; A 0, B 1, C 2, D 3);
