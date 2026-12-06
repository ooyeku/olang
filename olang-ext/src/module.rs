//! A module: its name, its capabilities, its functions and its types.

use crate::convert::FromExt;
use crate::ctx::Ctx;
use crate::object::{ExtObject, Named};
use crate::value::ExtValue;
use std::fmt;
use std::sync::Arc;

/// A capability a function uses: the same names a project's
/// `[capabilities]` grants. olang checks the grant before every call, so
/// a program run with `--deny net` cannot call a function that declares
/// `Net`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cap {
    /// `fs = "read"`.
    FsRead,
    /// `fs = true`: reading and writing.
    FsWrite,
    Net,
    Db,
    Proc,
    Env,
}

impl Cap {
    /// From a manifest's spelling: `"fs.read"`, `"fs"` (read and write),
    /// `"net"`, `"db"`, `"proc"`, `"env"`.
    pub fn parse(name: &str) -> Option<Cap> {
        Some(match name {
            "fs.read" => Cap::FsRead,
            "fs" | "fs.write" => Cap::FsWrite,
            "net" => Cap::Net,
            "db" => Cap::Db,
            "proc" => Cap::Proc,
            "env" => Cap::Env,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Cap::FsRead => "fs.read",
            Cap::FsWrite => "fs",
            Cap::Net => "net",
            Cap::Db => "db",
            Cap::Proc => "proc",
            Cap::Env => "env",
        }
    }
}

/// An error that raises in olang: the caller's mistake, which no program
/// handles (a wrong argument, a length that does not match). A failure a
/// program should handle is a returned `Err` value instead: return a
/// Rust `Result` *as the value* (`ret(result)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raise {
    message: String,
    stopped: bool,
}

impl Raise {
    pub fn new(message: impl Into<String>) -> Raise {
        Raise {
            message: message.into(),
            stopped: false,
        }
    }

    /// The call ended because [`Ctx::should_stop`] said so. olang raises
    /// its own interrupt in its place, as its builtins do.
    pub fn stopped() -> Raise {
        Raise {
            message: "stopped".into(),
            stopped: true,
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }
}

impl fmt::Display for Raise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<String> for Raise {
    fn from(message: String) -> Raise {
        Raise::new(message)
    }
}

impl From<&str> for Raise {
    fn from(message: &str) -> Raise {
        Raise::new(message)
    }
}

/// The arguments of one call.
pub struct Args<'a> {
    function: &'a str,
    params: &'a [&'static str],
    values: &'a [ExtValue],
}

impl<'a> Args<'a> {
    /// Made by olang for each call; an extension's tests can make one.
    pub fn new(function: &'a str, params: &'a [&'static str], values: &'a [ExtValue]) -> Args<'a> {
        Args {
            function,
            params,
            values,
        }
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The `i`th argument as it came.
    pub fn raw(&self, i: usize) -> &'a ExtValue {
        static UNIT: ExtValue = ExtValue::Unit;
        self.values.get(i).unwrap_or(&UNIT)
    }

    fn param(&self, i: usize) -> String {
        match self.params.get(i) {
            Some(p) => p.trim_end_matches('?').to_string(),
            None => format!("argument {}", i + 1),
        }
    }

    /// The `i`th argument as `T`, or a raise that names the function,
    /// the parameter, the type it wants and the type it got.
    pub fn get<T: FromExt>(&self, i: usize) -> Result<T, Raise> {
        let v = self.raw(i);
        T::from_ext(v).ok_or_else(|| {
            Raise::new(format!(
                "{}: {} must be {}, got {}",
                self.function,
                self.param(i),
                with_article(&T::expected()),
                v.type_name()
            ))
        })
    }

    /// The `i`th argument as a value of the extension type `T`, borrowed.
    pub fn obj<T: ExtObject + Named>(&self, i: usize) -> Result<&'a T, Raise> {
        let v = self.raw(i);
        match v {
            ExtValue::Object(o) => o.downcast_ref::<T>(),
            _ => None,
        }
        .ok_or_else(|| {
            Raise::new(format!(
                "{}: {} must be {}, got {}",
                self.function,
                self.param(i),
                with_article(T::NAME),
                v.type_name()
            ))
        })
    }
}

fn with_article(t: &str) -> String {
    if t.starts_with("a ") || t.starts_with("an ") || t.starts_with('(') {
        return t.to_string();
    }
    let vowel = t.chars().next().is_some_and(|c| "AEIOUaeiou".contains(c));
    format!("{} {t}", if vowel { "an" } else { "a" })
}

/// A function's body: the context and the arguments in, a value or a
/// raise out.
pub type ExtFn = Arc<dyn Fn(&Ctx, &Args) -> Result<ExtValue, Raise> + Send + Sync>;

/// One function of a module.
#[derive(Clone)]
pub struct Func {
    pub name: &'static str,
    /// Parameter names, for errors and `:help`. A name ending in `?`
    /// (`"quality?"`) may be left out of a call, and is `()` when it is;
    /// only trailing parameters can be.
    pub params: &'static [&'static str],
    /// The capabilities it uses, beside the module's own.
    pub caps: Vec<Cap>,
    /// One line for `:help`.
    pub doc: &'static str,
    pub call: ExtFn,
}

impl Func {
    /// The fewest arguments a call takes.
    pub fn required(&self) -> usize {
        self.params.iter().filter(|p| !p.ends_with('?')).count()
    }

    /// The `i`th parameter's name, without its `?`.
    pub fn param_name(&self, i: usize) -> &'static str {
        self.params
            .get(i)
            .map(|p| p.trim_end_matches('?'))
            .unwrap_or("an argument")
    }
}

/// An olang module written in Rust.
#[derive(Clone)]
pub struct Module {
    pub name: &'static str,
    /// Capabilities every function of the module uses.
    pub caps: Vec<Cap>,
    pub funcs: Vec<Func>,
    /// The type names (`typeof`) this module's values have: their
    /// methods are its functions.
    pub types: Vec<&'static str>,
    pub doc: &'static str,
    /// The olang-ext version it was built against.
    pub api: (u32, u32),
}

impl Module {
    /// A module named as olang code calls it: `image` for `image.open`.
    /// Lowercase letters, digits and `_`, starting with a letter.
    pub fn new(name: &'static str) -> Module {
        Module {
            name,
            caps: Vec::new(),
            funcs: Vec::new(),
            types: Vec::new(),
            doc: "",
            api: crate::API_VERSION,
        }
    }

    pub fn doc(mut self, doc: &'static str) -> Module {
        self.doc = doc;
        self
    }

    /// Capabilities every function uses.
    pub fn caps(mut self, caps: &[Cap]) -> Module {
        self.caps.extend_from_slice(caps);
        self
    }

    /// A function with no capability of its own.
    pub fn func<F>(self, name: &'static str, params: &'static [&'static str], f: F) -> Module
    where
        F: Fn(&Ctx, &Args) -> Result<ExtValue, Raise> + Send + Sync + 'static,
    {
        self.func_with(name, params, &[], "", f)
    }

    /// A function with its own capabilities and a line of help.
    pub fn func_with<F>(
        mut self,
        name: &'static str,
        params: &'static [&'static str],
        caps: &[Cap],
        doc: &'static str,
        f: F,
    ) -> Module
    where
        F: Fn(&Ctx, &Args) -> Result<ExtValue, Raise> + Send + Sync + 'static,
    {
        self.funcs.push(Func {
            name,
            params,
            caps: caps.to_vec(),
            doc,
            call: Arc::new(f),
        });
        self
    }

    /// A type this module's values have, by its `typeof` name.
    pub fn ty(mut self, type_name: &'static str) -> Module {
        self.types.push(type_name);
        self
    }

    pub fn find(&self, name: &str) -> Option<&Func> {
        self.funcs.iter().find(|f| f.name == name)
    }

    /// What a function needs: the module's capabilities and its own.
    pub fn caps_of(&self, func: &Func) -> Vec<Cap> {
        let mut all: Vec<Cap> = self.caps.iter().chain(&func.caps).copied().collect();
        all.sort();
        all.dedup();
        all
    }

    /// Whether the module is well formed: a valid name, no function
    /// named twice, parameter names unique. olang checks it at start and
    /// refuses to run with a malformed module, naming what is wrong.
    pub fn validate(&self) -> Result<(), String> {
        let ok_ident = |s: &str| {
            let mut cs = s.chars();
            cs.next().is_some_and(|c| c.is_ascii_lowercase())
                && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        };
        if !ok_ident(self.name) {
            return Err(format!(
                "extension module name `{}` must be lowercase letters, digits and _, starting with a letter",
                self.name
            ));
        }
        if self.api.0 != crate::API_VERSION.0 || self.api.1 != crate::API_VERSION.1 {
            return Err(format!(
                "extension `{}` was built for olang-ext {}.{}, this olang uses {}.{}",
                self.name,
                self.api.0,
                self.api.1,
                crate::API_VERSION.0,
                crate::API_VERSION.1
            ));
        }
        for (i, f) in self.funcs.iter().enumerate() {
            if !ok_ident(f.name) {
                return Err(format!(
                    "{}.{}: a function name must be a lowercase identifier",
                    self.name, f.name
                ));
            }
            if self.funcs[..i].iter().any(|g| g.name == f.name) {
                return Err(format!("{}.{} is defined twice", self.name, f.name));
            }
            for (j, p) in f.params.iter().enumerate() {
                if f.params[..j].contains(p) {
                    return Err(format!(
                        "{}.{}: parameter `{p}` is named twice",
                        self.name, f.name
                    ));
                }
            }
        }
        Ok(())
    }
}
