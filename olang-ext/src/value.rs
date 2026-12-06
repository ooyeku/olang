//! The values that cross between olang and an extension.

use crate::object::Obj;
use std::fmt;

/// An olang value as an extension sees it.
///
/// olang converts its own values to these at the call and back at the
/// return. Lists, maps and strings are copied across; an [`Obj`] is not:
/// it is the same `Arc` on both sides.
#[derive(Clone)]
pub enum ExtValue {
    /// `()`.
    Unit,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    /// olang's `Bytes`.
    Bytes(Vec<u8>),
    List(Vec<ExtValue>),
    Tuple(Vec<ExtValue>),
    /// A map (`#{ "k": v }`), in its keys' order. An object literal
    /// (`{ k: v }`) arrives as a map of its fields too; a map is what
    /// goes back.
    Map(Vec<(String, ExtValue)>),
    /// `Ok(v)`: an operation that succeeded, as a value the program
    /// handles. A Rust `Result` returned from a function becomes one.
    Ok(Box<ExtValue>),
    /// `Err(v)`: an expected failure, as a value the program handles.
    Err(Box<ExtValue>),
    /// A value of an extension's own type.
    Object(Obj),
}

impl ExtValue {
    /// What olang's `typeof` says of this value.
    pub fn type_name(&self) -> &str {
        match self {
            ExtValue::Unit => "Unit",
            ExtValue::Bool(_) => "Bool",
            ExtValue::Int(_) => "Int",
            ExtValue::Float(_) => "Float",
            ExtValue::Str(_) => "String",
            ExtValue::Bytes(_) => "Bytes",
            ExtValue::List(_) => "List",
            ExtValue::Tuple(_) => "Tuple",
            ExtValue::Map(_) => "Map",
            ExtValue::Ok(_) => "Ok",
            ExtValue::Err(_) => "Err",
            ExtValue::Object(o) => o.type_name(),
        }
    }

    /// The value at `key` of a map, if this is a map that has it.
    pub fn get(&self, key: &str) -> Option<&ExtValue> {
        match self {
            ExtValue::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

impl fmt::Debug for ExtValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExtValue::Unit => write!(f, "()"),
            ExtValue::Bool(b) => write!(f, "{b}"),
            ExtValue::Int(i) => write!(f, "{i}"),
            ExtValue::Float(x) => write!(f, "{x:?}"),
            ExtValue::Str(s) => write!(f, "{s:?}"),
            ExtValue::Bytes(b) => write!(f, "Bytes({})", b.len()),
            ExtValue::List(v) => f.debug_list().entries(v).finish(),
            ExtValue::Tuple(v) => {
                let mut t = f.debug_tuple("");
                for x in v {
                    t.field(x);
                }
                t.finish()
            }
            ExtValue::Map(m) => f
                .debug_map()
                .entries(m.iter().map(|(k, v)| (k, v)))
                .finish(),
            ExtValue::Ok(v) => write!(f, "Ok({v:?})"),
            ExtValue::Err(v) => write!(f, "Err({v:?})"),
            ExtValue::Object(o) => write!(f, "{}", o.display()),
        }
    }
}

impl PartialEq for ExtValue {
    fn eq(&self, other: &Self) -> bool {
        use ExtValue::*;
        match (self, other) {
            (Unit, Unit) => true,
            (Bool(a), Bool(b)) => a == b,
            (Int(a), Int(b)) => a == b,
            (Float(a), Float(b)) => a == b,
            (Str(a), Str(b)) => a == b,
            (Bytes(a), Bytes(b)) => a == b,
            (List(a), List(b)) | (Tuple(a), Tuple(b)) => a == b,
            (Map(a), Map(b)) => {
                a.len() == b.len() && a.iter().all(|(k, v)| other.get(k) == Some(v))
            }
            (Ok(a), Ok(b)) | (Err(a), Err(b)) => a == b,
            (Object(a), Object(b)) => a.same_as(b),
            _ => false,
        }
    }
}
