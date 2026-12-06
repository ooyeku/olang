# Rust extensions

Part of [the olang book](README.md) · [Command-line tooling](tooling.md) ·
[Packages and dependencies](packages.md) ·
[Stability and compatibility](stability.md)

Sometimes the library you need already exists in Rust, or a loop is hot
enough that you want it in Rust. An extension is how you get there: a
Rust crate that defines an olang module. A project lists the crates it
wants in its `olang.toml`, `olang ext build` builds the project its own
olang with those modules inside, and from then on every program in the
project can call them, as it calls `math` or `json`.

Extensions are new in olang 1.1.2. Any change to the API is recorded in
the CHANGELOG with what to change.

## Table of contents

- [Using an extension](#using-an-extension)
- [Writing an extension](#writing-an-extension)
- [Values that cross](#values-that-cross)
- [Types of your own](#types-of-your-own)
- [Errors](#errors)
- [Capabilities](#capabilities)
- [Long calls and stopping](#long-calls-and-stopping)
- [Without the macros](#without-the-macros)
- [Testing an extension](#testing-an-extension)
- [How it works](#how-it-works)
- [What extensions do not do yet](#what-extensions-do-not-do-yet)

## Using an extension

List the crates under `[extensions]`, then build:

```toml
# olang.toml
[package]
name = "gallery"
version = "0.1.0"

[extensions]
olang-image = "1.1"                                        # crates.io
fastmath = { git = "https://github.com/someone/fastmath", tag = "v1" }
local = { path = "rust/local" }                            # a crate in the project
```

```bash
olang ext build              # builds .olang/bin/olang, the project's own olang
olang main.ol                # runs on it, with image, fastmath and local in scope
olang ext list               # the modules it carries, their functions and capabilities
```

An entry is a Cargo dependency: a version string, or a table with
`version`, `git` (with `branch`, `tag` or `rev`), `path`, `package`
(when the crate's name differs from the key), `features` and
`default-features`. Any other key is refused by name. A `path` is read
from the project's folder.

`olang ext build` needs Rust and Cargo ([rustup.rs](https://rustup.rs)).
It writes a small Cargo project under `.olang/ext/`, builds it, and puts
the result at `.olang/bin/olang`; `.olang/` gets a `.gitignore` so none
of it is committed. The first build compiles olang itself and takes a few
minutes; later builds reuse it. `--release` builds with full
optimization, and `--features` and `--no-default-features` choose
olang's own features, as they would for `cargo build`.

From then on the `olang` on your PATH, run anywhere in the project,
hands every command to the project's olang: running, `test`, `check`,
the REPL, the language server. You keep typing `olang`. If
`[extensions]` changed since the last build, it stops and says to run
`olang ext build` again rather than run without the modules the code
expects. `OLANG_NO_HANDOFF=1` runs the PATH olang anyway.

`olang build` of a program in such a project bundles the project's olang,
so the executable it makes carries the extensions and runs on a machine
with no Rust and no olang installed.

Once built, an extension's module reads like any other:

```olang no-run
let img = unwrap(image.open("photo.jpg"))
println(img)                         // Image(4032x3024)
println(img.width)                   // 4032
let small = img.thumbnail(320, 320)
unwrap(small.save("thumb.png"))
```

## Writing an extension

An extension is a library crate that depends on `olang-ext` and has a
`pub fn module() -> olang_ext::Module` at its root. `olang-ext` does not
depend on olang, so an extension builds and tests quickly on its own.
Its version moves with olang's: `olang-ext` 1.1 is olang 1.1.

```toml
# Cargo.toml
[package]
name = "fastmath"
version = "0.1.0"
edition = "2024"

[dependencies]
olang-ext = "1.1"
```

The usual way to write one is `#[olang_ext::module]` over a Rust module
of plain typed functions:

```rust
use olang_ext::prelude::*;

#[olang_ext::module(name = "fastmath", doc = "Small numeric kernels.")]
mod fastmath {
    use super::*;

    /// The dot product of two lists of numbers.
    pub fn dot(a: &[f64], b: &[f64]) -> Result<f64, Raise> {
        if a.len() != b.len() {
            return Err(Raise::new(format!("lengths differ: {} and {}", a.len(), b.len())));
        }
        Ok(a.iter().zip(b).map(|(x, y)| x * y).sum())
    }

    /// `text` as an integer, or an error saying why not.
    pub fn parse_int(text: &str) -> Result<i64, String> {
        text.trim().parse().map_err(|e| format!("{e}"))
    }

    /// `x` raised by `by`, 1 when no `by` is given.
    pub fn bump(x: i64, by: Option<i64>) -> i64 {
        x + by.unwrap_or(1)
    }
}

pub use fastmath::module;
```

```olang no-run
println(fastmath.dot([1.0, 2.0], [3.0, 4.0]))   // 11.0
println(fastmath.parse_int("42"))               // Ok(42)
println(fastmath.parse_int("x"))                // Err("invalid digit found in string")
println(fastmath.bump(1))                       // 2
println(fastmath.bump(1, 10))                   // 11
```

Every `pub fn` in the module is a function of the olang module, with the
same name; other items are left alone. Its parameters say what it takes:

| Parameter | What olang passes |
|---|---|
| `x: T` | The argument, converted to `T` ([below](#values-that-cross)) |
| `s: &str`, `xs: &[T]` | The argument converted to `String` or `Vec<T>`, then borrowed |
| `img: &Image` | A value of the extension's own type, borrowed, not copied |
| `x: Option<T>` at the end | An optional argument: `None` when the call leaves it out |
| `cx: &Ctx` | Not an argument: the call's context, for [stopping](#long-calls-and-stopping) |

The return converts back to olang. A plain value is returned as it is;
a Rust `Result<T, E>` becomes olang's `Ok`/`Err`, so a caller can `match`
it or `unwrap` it. `Result<T, Raise>` is different: its `Err` raises an
error in the program instead of returning one ([Errors](#errors)).

A call with too few or too many arguments raises, naming the function
and the counts (`image.new takes 2 to 3 arguments, got 1`), and an
argument of the wrong type raises naming the parameter
(`fastmath.dot: a must be a List of Float, got String`).

The attribute takes `name` (the olang module's name, required), `doc`,
`caps` ([Capabilities](#capabilities)) and `types`
([Types of your own](#types-of-your-own)). A module's name must be an
identifier and may not be one olang already has: `install` refuses
`math`, a stdlib package's name, or a name another extension took.

## Values that cross

Arguments and results cross as `ExtValue`, and these Rust types convert
both ways:

| olang | Rust |
|---|---|
| `()` | `()` |
| `Bool` | `bool` |
| `Int` | `i64`, and the narrower integers (out of range raises) |
| `Float` | `f64`, `f32`; an `Int` converts to a float too |
| `String` | `String` (`&str` as a parameter) |
| `Bytes` | `olang_ext::Bytes` |
| `List` | `Vec<T>` (`&[T]` as a parameter) |
| a tuple | `(A, B)`, up to four |
| `Map` with string keys | `BTreeMap<String, T>`, `HashMap<String, T>` |
| `()` or a value | `Option<T>` |
| `Ok(x)` / `Err(e)` | `Result<T, E>` |
| a value of the extension's type | `&T` as a parameter, `T` as a result |
| anything | `ExtValue`, unconverted |

Plain values are copied as they cross, so a Rust function never sees an
olang value change under it. A value of the extension's own type is
never copied: olang holds the same `Arc` the Rust code made.

## Types of your own

An extension often needs a value olang does not have: an image, a
parser's state, a handle. Give the type `#[olang_ext::object]`, implement
`ExtObject` for it, and name it in the module's `types`:

```rust
#[olang_ext::object(name = "Acc")]
pub struct Acc {
    pub total: f64,
    pub count: i64,
}

impl ExtObject for Acc {
    fn type_name(&self) -> &'static str { Self::NAME }
    fn display(&self) -> String { format!("Acc({} over {})", self.total, self.count) }
    fn equals(&self, other: &dyn ExtObject) -> bool {
        other.downcast_ref::<Acc>().is_some_and(|o| o.total == self.total && o.count == self.count)
    }
    fn field(&self, name: &str) -> Option<ExtValue> {
        match name {
            "total" => Some(ExtValue::Float(self.total)),
            "count" => Some(ExtValue::Int(self.count)),
            _ => None,
        }
    }
    fn fields(&self) -> &'static [&'static str] { &["total", "count"] }
}

#[olang_ext::module(name = "fastmath", types = [Acc])]
mod fastmath {
    use super::*;

    /// An empty running total.
    pub fn acc() -> Acc { Acc { total: 0.0, count: 0 } }

    /// `a` with `x` added.
    pub fn add(a: &Acc, x: f64) -> Acc { Acc { total: a.total + x, count: a.count + 1 } }

    /// The mean so far.
    pub fn mean(a: &Acc) -> f64 { a.total / a.count.max(1) as f64 }
}
```

In olang the value has its own type name, its display, equality and
fields, and the module's functions whose first parameter takes it are its
methods:

```olang no-run
let a = fastmath.acc().add(2.0).add(4.0)
println(a)              // Acc(6 over 2)
println(typeof(a))      // Acc
println(a.count)        // 2
println(a.mean())       // 3.0
println(a == fastmath.acc().add(2.0).add(4.0))   // true
```

`ExtObject`'s methods all have defaults except `type_name`: without
`display` a value prints as its type name, without `equals` two values
are equal only when they are the same value, and without `field` it has
none. `hash64` lets a value be a map key or a set member. A value may
cross threads (`thread.spawn`, channels); return `true` from `confined`
for one that must stay on the thread that made it, and olang refuses to
move it.

Operators and indexing on an extension's type (`a + b`, `a[i]`) are not
supported yet.

## Errors

There are two kinds of failure, and the return type picks one:

- **An expected failure** the caller should handle (a file that is not
  an image, text that is not a number) returns a Rust `Result<T, E>`:
  olang sees `Ok(value)` or `Err(e)`.
- **A mistake** (a negative width, a list of the wrong length) returns
  `Err(Raise::new(message))`: the program gets a runtime error, which
  `attempt` catches like any other, and olang names the function
  in front of the message (`image.resize: width must be 1 to 65536, got
  0`).

A function can do both: `Result<Result<(), String>, Raise>` raises on a
mistake and returns olang's `Err` on a failure to handle.

A Rust panic inside an extension is a bug in the extension, and it ends
the program; make every failure a `Result`.

## Capabilities

An extension that touches the outside world says so, and olang holds it
to the same rules as its own modules. Name the capabilities in the
module's `caps`, or on one function with `#[func(caps = [...])]`:

```rust
#[olang_ext::module(name = "image", types = [Image])]
mod image {
    use super::*;

    /// Open a PNG or JPEG file.
    #[func(caps = ["fs.read"])]
    pub fn open(path: &str) -> Result<Image, String> { /* ... */ }

    /// Write the image to a file, its format chosen by the extension.
    #[func(caps = ["fs"])]
    pub fn save(img: &Image, path: &str) -> Result<(), String> { /* ... */ }
}
```

The names are olang's: `fs` (and `fs.read` for reading only), `net`,
`db`, `proc` and `env`. A function with capabilities is checked on every
call, exactly as `fs.write_file` is: `--deny fs`, a project's
`[capabilities]` and a dependency's attenuation all apply, the error
names the function (`capability 'fs' denied: image.save requires it`),
and `--trace-caps` reports it. A function with none is
pure and always allowed.

The declaration is a promise the extension makes, and olang cannot see
inside Rust to check it. Read an extension before you trust it with a
capability its manifest does not name.

A project can give one extension less than the rest of the program,
never more, as it can a dependency. The table is the extension's module
name:

```toml
[capabilities.extensions.image]
fs = "read"        # image may open files, and may not write them
```

A call to one of the module's functions then holds what its caller holds
and this, both: `img.save(path)` raises `capability 'fs' denied:
image.save requires it, and extension 'image' is granted ...`, while the
program's own `fs.write_file` still works. A name that is no extension
this olang carries is an error, so a typo cannot attenuate nothing.

## Long calls and stopping

A call runs on the thread that made it, and the program waits for it.
A call that may run long should take `cx: &Ctx` and ask
`cx.should_stop()` now and then; when it is true, return
`Err(Raise::stopped())`. It becomes true on Ctrl-C, when a `budget`'s
time or calls run out, and when a cancelled task is being stopped, so a
long Rust loop stops the way an olang loop does:

```rust
pub fn primes_below(cx: &Ctx, n: i64) -> Result<i64, Raise> {
    // ...
    while i * i < n {
        if i % 1024 == 0 && cx.should_stop() {
            return Err(Raise::stopped());
        }
        // ...
    }
    // ...
}
```

`should_stop` is cheap, but not free: ask every thousand or so steps,
not every one.

## Without the macros

The macros write a builder call, and you can write it yourself. A
function takes the context and the arguments and returns an `ExtValue`:

```rust
use olang_ext::prelude::*;

fn mean(_cx: &Ctx, args: &Args) -> Result<ExtValue, Raise> {
    let xs: Vec<f64> = args.get(0)?;
    if xs.is_empty() {
        return Err(Raise::new("no values"));
    }
    ret(xs.iter().sum::<f64>() / xs.len() as f64)
}

pub fn module() -> Module {
    Module::new("stats2")
        .doc("Statistics written by hand.")
        .func("mean", &["xs"], mean)
}
```

`args.get::<T>(i)` converts an argument (raising with the parameter's
name when it cannot), `args.obj::<T>(i)` borrows a value of the
extension's type, and `args.raw(i)` is the `ExtValue` itself. A
parameter name ending in `?` is optional. `func_with` takes a
function's capabilities and doc too, `caps` sets the module's, and `ty`
names a type the module makes.

## Testing an extension

Test the Rust as Rust: the functions the macros leave are ordinary
functions, and `module()` returns a value to look into.

```rust
#[test]
fn dot_multiplies_and_sums() {
    assert_eq!(fastmath::dot(&[1.0, 2.0], &[3.0, 4.0]).unwrap(), 11.0);
    let m = fastmath::module();
    assert!(m.validate().is_ok());
    assert_eq!(m.find("bump").unwrap().params, ["x", "by?"]);
}
```

To test it from olang, make a project that lists it by `path`, run
`olang ext build`, and run `olang test` there.

## How it works

olang has no runtime loading of native code; an extension is compiled
in. `olang ext build` writes `.olang/ext/` as a Cargo project whose
whole `main` is:

```rust
fn main() {
    olang::ext::install(vec![image::module(), fastmath::module()])
        .unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) });
    olang::cli::main();
}
```

`olang` here is olang itself as a library (`olangc` on crates.io, at
exactly the running olang's version), so the project's olang is the
same olang with modules added. `install` checks every module (its name,
its functions' parameters, the API version it was built for, clashes
with olang's own names and with each other) before any program runs,
and refuses a bad one by name.

Both of olang's tiers, the tree-walker and the bytecode VM, call an
extension's functions through the same table as the built-in modules,
so a call costs what a call to `math.sqrt` costs plus the conversion of
its arguments.

## What extensions do not do yet

- **Call back into olang.** An extension cannot call an olang function:
  passing one raises (`is a function: extensions do not call olang
  functions`). Callbacks are planned for a later minor.
- **Operators and indexing** on an extension's type.
- **Async.** A call blocks its thread; run a slow one in `thread.spawn`.
- **Load at runtime.** An extension is compiled into the project's olang,
  never loaded from a shared library.
