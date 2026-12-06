//! olang-ext: olang modules written in Rust.
//!
//! An extension is an ordinary crate that depends on this one. It builds
//! a [`Module`] — a name, the capabilities it uses, and its functions —
//! and a project's own olang (made by `olang ext build`) registers it at
//! start. From then on the module is in scope in every program, as `math`
//! and `json` are, and both of olang's execution tiers call the same Rust.
//!
//! This crate does not depend on olang. Values cross as [`ExtValue`], and
//! olang converts them at the boundary; a value of the extension's own
//! type ([`ExtObject`]) crosses as one shared `Arc`, never copied.
//!
//! ```
//! use olang_ext::prelude::*;
//!
//! fn dot(_cx: &Ctx, args: &Args) -> Result<ExtValue, Raise> {
//!     let a: Vec<f64> = args.get(0)?;
//!     let b: Vec<f64> = args.get(1)?;
//!     if a.len() != b.len() {
//!         return Err(Raise::new(format!("lengths differ: {} and {}", a.len(), b.len())));
//!     }
//!     ret(a.iter().zip(&b).map(|(x, y)| x * y).sum::<f64>())
//! }
//!
//! pub fn module() -> Module {
//!     Module::new("fastmath").func("dot", &["a", "b"], dot)
//! }
//! ```
//!
//! The API is Experimental in olang 1.2: a minor release may change it,
//! with a CHANGELOG note saying what to change. Its version moves in
//! lockstep with olang's (olang-ext 1.2.x is olang 1.2.x).

mod convert;
mod ctx;
mod module;
mod object;
mod value;

pub use convert::{Bytes, FromExt, IntoExt, ret};
pub use ctx::{Ctx, StopFn};
pub use module::{Args, Cap, ExtFn, Func, Module, Raise};
pub use object::{ExtObject, Named, Obj, obj};
pub use value::ExtValue;

/// `#[olang_ext::module]` and `#[olang_ext::object]`: a module written as
/// plain typed Rust functions (see each for what it generates).
pub use olang_ext_macros::{module, object};

/// The version of this API. olang refuses a module built against another
/// minor version, naming both.
pub const API_VERSION: (u32, u32) = (1, 2);

/// Everything an extension usually needs.
pub mod prelude {
    pub use crate::{
        Args, Bytes, Cap, Ctx, ExtObject, ExtValue, FromExt, IntoExt, Module, Named, Obj, Raise,
        obj, ret,
    };
}
