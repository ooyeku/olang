# Standard library reference

Part of [the olang book](README.md) · [A tour of olang](tour.md) ·
[Language reference](language.md) · [The data stack](ods.md) ·
[olang in the browser](wasm.md) ·
[Packages and dependencies](packages.md) ·
[Stability and compatibility](stability.md)

olang comes with a large standard library, so most programs need nothing
else. This chapter documents all of it: the global functions that are
always available, and the modules, some written in Rust and some written
in olang and built into the binary. It is meant for looking things up.
Each section starts with a short explanation, followed by tables of what
each function takes and returns.

As in the [language reference](language.md), every `olang` block here is
run by the test suite. Blocks marked `no-run` are only checked for
syntax, because they need a file system, a network or a browser.

Every function has a stable anchor, so a link can point straight at it.
A module's function is `#module-name`, with the dots of a longer path
also written as dashes: `stdlib.md#str-split`, `stdlib.md#fs-read_file`,
`stdlib.md#collections-heap-push`. A global builtin is its bare name:
`stdlib.md#len`, `stdlib.md#map_keys`. The anchor sits on the row or
the sentence that documents the function in its module's section.

## Table of contents

- [Conventions](#conventions)
- [Global builtins](#global-builtins)
- [`str` — strings](#str--strings)
- [`col` / `colx` — collections](#col--colx--collections)
- [`math` / `mathx` — mathematics](#math--mathx--mathematics)
- [`vec` — vectors over lists](#vec--vectors-over-lists)
- [`bigint` — arbitrary precision](#bigint--arbitrary-precision)
- [`asset` — a package's files](#asset--a-packages-files)
- [Collections, in olang](#collections-in-olang)
- [`json` — JSON](#json--json)
- [`value` — values as bytes](#value--values-as-bytes)
- [`toml` — TOML](#toml--toml)
- [`csv` — CSV](#csv--csv)
- [`md` — Markdown](#md--markdown)
- [`re` — regular expressions](#re--regular-expressions)
- [`peg` — grammars for structured text](#peg--grammars-for-structured-text)
- [`dates` — dates and times](#dates--dates-and-times)
- [`time` — clocks and sleeping](#time--clocks-and-sleeping)
- [`task` — background threads](#task--background-threads)
- [`cell` — mutable locations](#cell--mutable-locations)
- [`chan` — channels](#chan--channels)
- [`cancel` — cancellation tokens](#cancel--cancellation-tokens)
- [`shared` — one value, every thread](#shared--one-value-every-thread)
- [`weak` — weak references](#weak--weak-references)
- [`pmap`, `pvec`, `psorted` — persistent collections](#pmap-pvec-psorted--persistent-collections)
- [`random` — randomness](#random--randomness)
- [`crypto` — hashing and encryption](#crypto--hashing-and-encryption)
- [`bytes` — binary data](#bytes--binary-data)
- [`compress` — gzip, brotli and deflate](#compress--gzip-brotli-and-deflate)
- [`base64` — base64](#base64--base64)
- [`fs` — file system](#fs--file-system)
- [`meta` — the program as data](#meta--the-program-as-data-the-open-ast)
- [`runtime` — what this binary carries](#runtime--what-this-binary-carries)
- [`caps` — what this code was granted](#caps--what-this-code-was-granted)
- [`os` — operating system](#os--operating-system)
- [`proc` — child processes and pipelines](#proc--child-processes-and-pipelines)
- [`pty` — a child on a pseudo-terminal](#pty--a-child-on-a-pseudo-terminal)
- [`vt` — a terminal's screen](#vt--a-terminals-screen)
- [`cli` — command-line argument parsing](#cli--command-line-argument-parsing)
- [`term` — the terminal toolkit](#term--the-terminal-toolkit)
- [`ui`, `viz` and `dash` — views, charts and dashboards](#ui-viz-and-dash--views-charts-and-dashboards)
- [`tty` — the terminal as an interactive device](#tty--the-terminal-as-an-interactive-device)
- [`gui` — windows drawn by olang](#gui--windows-drawn-by-olang)
- [`http` — HTTP](#http--http)
- [`db` — SQLite](#db--sqlite)
- [`dom` — the browser](#dom--the-browser)
- [`testing` — assertions](#testing--assertions)
- [`sim` — simulated worlds](#sim--simulated-worlds)
- [`ods` — Series and Frames](#ods--series-and-frames)
- [`mat` — matrices](#mat--matrices)
- [`stats` — statistical inference](#stats--statistical-inference)
- [`learn` and `ml` — machine learning](#learn-and-ml--machine-learning)
- [`plot` — charts as SVG text](#plot--charts-as-svg-text)
- [`gg` — a grammar of graphics](#gg--a-grammar-of-graphics)

## Conventions

**Modules are always in scope.** `str.trim(...)`, `json.parse(...)`, and the
rest work without any `use`. The exception is the code written in olang
itself and embedded in the binary: the modules `colx` and `mathx` and
the packages `cli`, `term`, `ui`, `viz`, `dash`, `ml`, `gg` and `peg`
are imported with a bare `use colx` / `use term`, which binds the namespace
alone: `term.bold(...)`, `gg.plot(...)`. List names for short ones
(`use gg { aes, labs }`, `use gg { plot as ggplot }`); an import never
rebinds a stdlib module's name (`plot` stays the plot module) unless it
lists it. The one embedded module that needs no
`use` is [`collections`](#collections-in-olang), which loads on first
touch. A `use str` is accepted, and keeps a file's import list
explicit, but is never required for the native modules.

**One environment note:** `fs`, `os`, `proc`, `pty`, `tty`, `gui`,
`http`, and `db` need an operating system and are absent from the
[browser build](wasm.md), where calling them reports exactly that.
`dom` is the reverse: browser-only, an error everywhere else.

### What a function returns, and when it raises

Three rules hold across every module, so a function's shape follows
from what it does.

**1. An operation that cannot fail returns its value.** `os.args()`,
`math.sqrt(x)`, `str.trim(s)`, `fs.exists(p)`, `crypto.sha256(s)` — no
wrapper, nothing to unwrap:

```olang
let args = os.args()
println(to_string(len(args)) + " " + os.arch())
```

**2. An operation that can fail for reasons you could handle returns
`Result`.** A missing file, an absent environment variable, malformed
input, a network that is down. Unwrap it, pattern match it, or propagate
with `?`:

```olang
let n = unwrap(str.parse_int("42"))          // trust it
let m = unwrap_or(str.parse_int("nope"), 0)  // with a default
println(to_string(n + m))
```

**3. An operation *called wrongly* raises.** A wrong argument count, a
wrong type, an index outside the collection — these are bugs in the
calling program, and no caller can sensibly recover from its own bug.
Returning `Err` for them would invite exactly that:

```text
os.arch(1, 2)
// error: os.arch expects 0 arguments, got 2
```

Because misuse raises rather than answering `Err`, a default such as
`unwrap_or(fs.read_file(path), "")` covers a missing file but never hides
a wrong call: a `Result` is always a real condition worth handling.

### Absence is Unit

A fourth rule covers *lookups* — operations where "not there" is an
ordinary answer rather than a failure: **a lookup returns the value, or
`Unit` when there is nothing there.** `m.k` or `m[k]` on a missing key,
`str.index_of` on an absent substring, a JSON `null` crossing in — all
produce the same `()`, tested with `== ()` / `!= ()`. A module's
member is not a lookup: a member it lacks raises, read or called, and
suggests the nearest (`math.pi` → "module 'math' has no member 'pi'; did
you mean 'PI'?"). `map_get(module, "name")` is the lookup: the member,
or `()`.

The same holds where an operation looks for something and finds
nothing: `re.find` with no match is `Ok(())`, a capture group that took
no part is `()`, `str.char_at` past the end is `()`, `http.parse_url`'s
missing port is `()`. And **"nothing yet" is `Ok(())` everywhere**: a
`chan.try_recv` with nothing waiting, a `pty.read` that timed out, a
`pty.wait` while the process runs. Three strings are the contract
where a wait or a stream ends instead, and stay as they are:

| Sentinel | Meaning | From |
|---|---|---|
| `Err("eof")` | the stream ended | `os.read_line`, `proc.read_line`, `pty.read` |
| `Err("timed out")` | the wait's time ran out | `task.join_timeout`, `chan.recv_timeout`, the http client past its `timeout_ms` |
| `Err("channel is closed")` | the channel is closed and drained | `chan.recv`, `chan.try_recv`, `chan.recv_timeout`, `chan.send` |

A program may match these strings; any other error's text is for
people and may change. `os.get_env(name)` keeps its `Err` for a
variable that is not set (a configuration that must be there), and
`os.env(name)` is the lookup: the value, or `()`.

The three shapes never mix: a lookup says `Unit`, a parse or I/O
operation says `Result`, a misused call raises. And because Unit *is*
absence, a stored Unit and a missing key are deliberately the same
answer — when the distinction matters, ask `map_has_key`. For the common
lookup-with-fallback, `m.key ?? d` is the one-expression form, and
`map_get_or(m, k, d)` the form for a computed key:

```olang
let m = #{ "a": 1 }
println(to_string(m.a ?? 0))   // 1
println(to_string(m.z ?? 0))   // 0
```

**Keys mean one thing everywhere.** A record's and an option's keys
are the same words in every module: `line` and `column` are 1-based (a
search hit, a frame, a hover in a styled field, a lens), a function is
`function`, a file on disk is `path`, a wait's limit is `timeout_ms`
(every function that waits with a limit takes it as a number of
milliseconds or as `#{ timeout_ms }`),
and an environment is `env` (a name given `()` removed) with
`clear_env`.

**Names follow three rules.** A function that raises on bad input and
has a legitimate use over data the program does not control gets a
`try_` twin returning `Result` (`ods.series` / `ods.try_series`,
`ods.frame_from_records` / `ods.try_frame_from_records`); a function that
already returns `Result` gets no twin. (`chan.try_recv` is not such a
twin: `chan.recv` already answers a `Result`, and `try_recv` is the
form that does not wait.)
A precision or unit variant carries its unit as a suffix
(`dates.stamp` / `dates.stamp_ms`, `time.sleep` in milliseconds,
`_bytes` for the binary form of a text function). And a name lives in
exactly one module — the `col.` prefixes of the global collection
helpers are aliases of the same function, never a second definition.

## Global builtins

### Output

| Function | Description |
|---|---|
| <a id="print"></a>`print(v)` | write without newline |
| <a id="println"></a>`println(...)` | write with newline; several arguments print space-separated |
| <a id="eprint"></a><a id="eprintln"></a>`eprint(v)` / `eprintln(...)` | the same, to standard error: diagnostics stay out of `prog > out.csv` (in the browser they join the output) |

### Introspection and conversion

| Function | Description |
|---|---|
| <a id="typeof"></a>`typeof(v)` | runtime type name as a string |
| <a id="show"></a>`show(v)` | the value as olang source writes it ([How values print](language.md#how-values-print)); a String is its text |
| <a id="to_string"></a>`to_string(v)` | the same text as `show` (a String is its text) |
| <a id="to_int"></a>`to_int(v)` | string/float → Int (floats truncate toward zero); a string that is not a number raises (`str.parse_int` is the `Result` form, and both read the same text: whitespace around the number is trimmed, so `to_int(" 42\n")` is 42), and so does a Float outside the Int range (`to_int(1e30)`) or not finite |
| <a id="to_float"></a>`to_float(v)` | string/int → Float; a string that is not a number raises (`str.parse_float` is the `Result` form, which reads the same text, whitespace around the number trimmed) |
| <a id="len"></a>`len(v)` | length of a list, a string (in characters), a tuple, or `Bytes`; a map raises, and its entry count is `map_len` |
| <a id="implements"></a>`implements(v, "Trait")` | does the value's type implement the trait? |
| <a id="hash"></a>`hash(v)` | a 64-bit Int hash of the value, the same for values that are `==`, and the same in every run |
| <a id="same"></a>`same(a, b)` | are `a` and `b` one value in memory, not just two equal ones? For an Int, a Float, a Bool or `()`, which have no identity, it is `==` |

`to_string` and `show` render the same text: a string is returned as
itself (`to_string("hi")` is `hi`, never `"hi"`), and every other value
takes its printed form — the form `println` and template interpolation
use. Strings *inside* a container keep their quotes in that form, so
`to_string(["hi"])` is `["hi"]`:

```olang
println(to_string("hi") + " " + show("hi") + " " + to_string(["hi"]))
println(typeof(3.5) + " " + show(to_int(3.9)) + " " + show(to_float("2.5")))
println(show(len([1, 2, 3])) + " " + show(len("abcd")))
```

`hash` agrees with `==`: a map hashes the same whatever order its keys
were added in, a parsed JSON object the same as the map with its keys
and values, a whole Float the same as its Int. It is XXH3 over a fixed
encoding of the value, so a hash stored on disk in one run finds its
entry in the next, and in later releases. Unequal values may share a
hash, rarely, so a hash table still compares the values that collide. A
function has no hash, nor has a cell or a channel (they are compared by
identity), and hashing one raises.

```olang
println(hash(#{ "x": 1, "y": 2 }) == hash(#{ "y": 2, "x": 1 }))  // true
println(hash(1) == hash(1.0))                                    // true
println(hash([1, 2]) == hash([2, 1]))                            // false
```

`same` is the cheap first question to ask before a deep comparison:
when it answers `true`, the two are equal and nothing needs comparing.
A `false` says nothing about equality, since an equal copy, built
separately, is a different value. It is a hint for skipping work, never
something a program's meaning should rest on; the two tiers may keep
one value where the other made a copy.

```olang
let xs = [1, 2, 3]
let ys = xs
println(`${same(xs, ys)} ${same(xs, [1, 2] + [3])} ${xs == [1, 2] + [3]}`)  // true false true
```

### Lists

| Function | Description |
|---|---|
| <a id="range"></a>`range(n)` / `range(a, b)` / `range(a, b, step)` | list of integers from `a` (default 0) up to, excluding, `b`, by `step` (default 1) |
| <a id="head"></a><a id="tail"></a>`head(xs)` / `tail(xs)` | first element / all but the first |
| <a id="first"></a><a id="last"></a>`first(xs)` / `last(xs)` | the first / last element, or `()` when the list is empty (also of a tuple, and the first / last character of a string) |
| <a id="take"></a><a id="skip"></a><a id="drop"></a>`take(xs, n)` / `skip(xs, n)` | first `n` / all but the first `n` (`drop` is `skip` under the name most languages pair with `take`) |
| <a id="reverse"></a><a id="sort"></a>`reverse(xs)` / `sort(xs)` | reversed / ascending copy (numbers, strings, dates, and tuples or lists, which order lexicographically, as `<` orders them); the sort is stable: elements that compare equal keep their order |
| <a id="contains"></a>`contains(xs, v)` | membership test |
| <a id="concat"></a>`concat(a, b)` | join two lists (or use `a + b`) |
| <a id="cons"></a>`cons(v, xs)` | prepend an element |
| <a id="chunk"></a>`chunk(xs, n)` | split into sublists of size `n` |
| <a id="flatten"></a>`flatten(xss)` | flatten one level of nesting |
| <a id="enumerate"></a>`enumerate(xs)` | pair each element with its index: a list of `(i, v)` tuples |
| <a id="zip"></a>`zip(a, b)` | pair elements: list of tuples, shortest wins |
| <a id="group_by"></a>`group_by(xs, f)` | list of `(key, [members])` tuples |

```olang
println(to_string(range(1, 5)))
println(`${cons(0, [1, 2])} ${flatten([[1], [2, 3]])}`)
println(to_string(chunk([1, 2, 3, 4, 5], 2)))
println(to_string(zip([1, 2], ["a", "b"])))
println(to_string(group_by([1, 2, 3, 4], (x) => x % 2)))
```

Most list helpers are also reachable under `col.` (`col.take`,
`col.drop`, `col.contains`, `col.map`, `col.fold`, …); the global
spelling is the short form. The ones that exist only as globals are
`range`, `chunk`, `cons`, `concat`, `enumerate`, `group_by`, `find`,
`reduce`, `par_map`, `par_filter`, `map_filtered`, `average`, `clamp`,
and `abs`. Two helpers exist only under `col.`: `col.index_of(xs, v)`
(position, or Unit) and `col.slice(xs, from, to)` (a half-open sub-list,
by the slices' one rule, `str.substring`'s):

```olang
let xs = [10, 20, 30, 40]
println(`${col.index_of(xs, 30)} ${col.slice(xs, 1, 3)} ${drop(xs, 3)}`)
```

### Aggregates

| Function | Description |
|---|---|
| <a id="sum"></a><a id="min"></a><a id="max"></a>`sum(xs)` / `min(xs)` / `max(xs)` | aggregates over a list — `min` and `max` also take two or more scalars (`max(0, n - 1)`, the clamp idiom). `sum` takes numbers and raises on overflow, an Int's or a Float's, as `+` does; `min` and `max` order as `<` does (numbers, strings, dates, tuples, lists; Bools among Bools) and raise on two values it cannot order (`min([3, "a"])`), as `sort` does |
| <a id="average"></a>`average(xs)` | mean of a numeric list (a Float); raises on a Float overflow, as `sum` does |
| <a id="clamp"></a>`clamp(v, lo, hi)` | bound a number to a range |
| <a id="abs"></a>`abs(x)` | absolute value, an Int for an Int (`math.abs`) |

```olang
let xs = [4, 1, 7]
println(`${sum(xs)} ${min(xs)} ${max(xs)}`)
println(to_string(clamp(15, 0, 10)))
println(`${abs(-3)} ${abs(2.5)}`)   // 3 2.5
```

### Higher-order functions

| Function | Description |
|---|---|
| <a id="map"></a>`map(xs, f)` | transform each element |
| <a id="filter"></a>`filter(xs, pred)` | keep matching elements |
| <a id="par_map"></a>`par_map(xs, f)` | `map` fanned out across OS threads |
| <a id="par_filter"></a>`par_filter(xs, pred)` | `filter` fanned out across OS threads |
| <a id="fold"></a>`fold(xs, init, f)` | combine left to right from the accumulator `init`: `f(acc, x)` for each element |
| <a id="reduce"></a>`reduce(xs, f)` | `fold` from the first element, with no initial value: `reduce([3, 9, 4], max_of)` is `max_of(max_of(3, 9), 4)`; a one-element list answers its element, an empty one `()` |
| <a id="find"></a>`find(xs, pred)` | the first element `pred` accepts, or `()` when none does |
| <a id="all"></a><a id="any"></a>`all(xs, pred)` / `any(xs, pred)` | does every / some element match? Stops at the first that settles it (`col.all` / `col.any`) |
| <a id="map_filtered"></a>`map_filtered(xs, pred, f)` | fused filter-then-map in one pass |

All take the list first, so they chain with `|>`:

```olang
let total = [1, 2, 3, 4, 5]
    |> filter((x) => x % 2 == 1)
    |> map((x) => x * x)
    |> fold(0, (a, x) => a + x)
println(to_string(total))                       // 1 + 9 + 25
println(to_string(find([3, 8, 2], (x) => x > 5)))       // 8
println(to_string(find([3, 8, 2], (x) => x > 9) ?? 0))  // 0: none matched
println(to_string(reduce([3, 9, 4], (a, b) => if a > b => a else => b)))   // 9
println(`${all([2, 4], (x) => x % 2 == 0)} ${any([1, 3], (x) => x > 5)}`)   // true false
```

`par_map` and `par_filter` are the parallel twins of `map` and `filter`:
same arguments, same results in the same order, but the work fans out
across OS threads — one interpreter (with its own bytecode tier) per
worker, no GIL. Use them when `f` does real computation per element;
`examples/concurrency/parmap/` measures the speedup. One deliberate difference: like
`spawn`, the function runs against worker snapshots, so mutating enclosing
state from inside it is not visible to the caller. If several elements
would fail, the error reported is the one `map` would have hit first.
For per-element *effects* rather than values, the language has a
loop-construct twin:
[`par for`](language.md#par-for--parallel-iteration) — the same
fan-out and snapshot semantics, with an implicit barrier. Assigning to an
enclosing binding from inside either one is refused before the program
runs; values come back as results, or over a channel.

```olang
fn weight(n) = {
    let mut acc = 0
    for i in 0..200 { acc = acc + (n * i) % 13 }
    acc
}
let par = 1..50 |> par_map(weight)
println(to_string(par == (1..50 |> map(weight))))   // identical results
println(to_string(par_filter(1..10, (x) => x % 3 == 0)))
```

### Strings (global shortcuts)

| Function | Description |
|---|---|
| <a id="split"></a>`split(s, sep)` | string → list |
| <a id="join"></a>`join(xs, sep)` | list → string (string elements render bare) |
| <a id="starts_with"></a><a id="ends_with"></a>`starts_with(s, p)` / `ends_with(s, p)` | prefix/suffix test |

```olang
println(join(split("a,b,c", ","), " | "))
println(to_string(starts_with("olang", "o")))
```

The full string toolkit lives in [`str`](#str--strings).

### The `map_*` family

Read and update maps. **Every builtin here takes a map, an anonymous
object and a parsed JSON object alike** (and a declared struct), reading
*and* writing: updating a parsed JSON object yields a new JSON object,
updating an object an object, a struct a new struct of the same type:
a writer answers the kind of its first argument. Everything is
immutable, so writers return a new value. A value nothing else holds is
updated in place, so `m = map_set(m, k, v)`, `m = map_set_in(m, path, v)`,
`m = map_update(m, k, f)` and `m = map_merge(m, other)` cost the keys
they write, not the map's size. An identifier key reads as `m.key`
(exactly `map_get(m, "key")`) and defaults with `m.key ?? d` (exactly
`map_get_or(m, "key", d)`, the default evaluated only when used), and
any key as `m[k]` (exactly `map_get(m, k)`).

| Function | Description |
|---|---|
| <a id="map_get"></a>`map_get(m, k)` | value, or `Unit` when absent (and `Unit` when `m` is `()`, as `().k` is) |
| <a id="map_get_or"></a>`map_get_or(m, k, default)` | value, or `default` when absent (or stored Unit) |
| <a id="map_get_in"></a>`map_get_in(m, [k1, k2, …])` | a nested read in one call — the value at the end of the key path, or Unit at the first missing hop; every hop reads like `map_get` |
| <a id="map_set_in"></a>`map_set_in(m, [k1, k2, …], v)` | new value with the end of the key path set — each level a new value of its own kind, a missing level a new map |
| <a id="map_update"></a>`map_update(m, k, f)` | new value with `k` set to `f(m.k)` (`f` is given `()` for an absent key) |
| <a id="map_has_key"></a>`map_has_key(m, k)` | presence test (distinguishes absent from null) |
| <a id="map_keys"></a><a id="map_values"></a>`map_keys(m)` / `map_values(m)` | key/value lists, in the map's order (each key where it was first set; the order `entries` uses) |
| <a id="entries"></a>`entries(m)` | `(key, value)` tuples, in the map's order — for `for (k, v) in` |
| <a id="map_len"></a>`map_len(m)` | entry count (an object's or a JSON object's fields) |
| <a id="map_set"></a>`map_set(m, k, v)` | new value of the same kind with `k` set |
| <a id="map_remove"></a>`map_remove(m, k)` | new value of the same kind without `k` |
| <a id="map_merge"></a>`map_merge(a, b)` | new value of `a`'s kind, `b`'s entries winning (`b` any of the kinds); `#{ ...a, ...b }` is the literal form |
| <a id="map_clear"></a>`map_clear(m)` | an empty value of the same kind |

```olang
let m = #{ "a": 1, "b": 2 }
let m2 = #{ ...m, "c": 3 }
println(show(map_len(m)) + " -> " + show(map_len(m2)))
println(show(map_get({ x: 42 }, "x")))            // objects read like maps
let d = map_set(unwrap(json.parse("{\"a\": 1}")), "b", 2)
println(typeof(d) + " " + show(d.b))              // JSON updates stay JSON
let o = map_merge({ x: 1 }, #{ "y": 2 })
println(typeof(o) + " " + show(map_len(o)))       // Object 2
let s = #{ "pp": #{ "cur": 1 } }
println(show(map_set_in(s, ["pp", "cur"], 2)))    // #{"pp": #{"cur": 2}}
println(show(map_update(s, "n", (v) => (v ?? 0) + 1)))
for (k, v) in entries(m2) { print(k + "=" + show(v) + " ") }
println("")
```

### Results

| Function | Description |
|---|---|
| <a id="unwrap"></a>`unwrap(r)` | value of `Ok`; raises on `Err` (a runtime error, which `attempt` catches) |
| <a id="unwrap_or"></a>`unwrap_or(r, default)` | value or default |
| <a id="unwrap_or_else"></a>`unwrap_or_else(r, f)` | value or `f(error)` |
| <a id="is_ok"></a><a id="is_err"></a>`is_ok(r)` / `is_err(r)` | tests |
| <a id="result_map"></a>`result_map(r, f)` | transform the `Ok` value |
| <a id="result_map_err"></a>`result_map_err(r, f)` | transform the `Err` value |
| <a id="attempt"></a>`attempt(f)` | call `f()`: `Ok(value)`, or `Err(message)` when a runtime error ended it |
| <a id="raise"></a>`raise(message)` | stop with a runtime error whose message is `message`, word for word (a value other than a String as `show` writes it) |

```olang
let r = Ok(10)
println(to_string(result_map(r, (v) => v * 2)))
println(to_string(unwrap_or(Err("nope"), -1)))
println(show(attempt(() => raise("widget: no kind dial"))))   // Err("widget: no kind dial")
```

### Assertions

| Function | Description |
|---|---|
| <a id="assert"></a><a id="assert_eq"></a><a id="assert_ne"></a><a id="assert_true"></a><a id="assert_false"></a><a id="assert_close"></a>`assert(cond[, msg])` · `assert_eq(a, b[, msg])` · `assert_ne(a, b[, msg])` · `assert_true(x[, msg])` · `assert_false(x[, msg])` · `assert_close(actual, expected, tolerance[, msg])` | language-level assertions: each raises on failure, which is what fails a [`test` block](language.md#testing); the [`testing`](#testing--assertions) module holds the `Result`-returning forms |

### Evaluation helpers

| Function | Description |
|---|---|
| <a id="set_parallel"></a>`set_parallel(on)` | `true` or `false`: enable or disable the parallel machinery — explicit (`par_map`) and automatic alike (how many threads: `OLANG_PARALLELISM`) |

## `str` — strings

`str` has everything for working with text. One convention does a lot
of work here: pure transformations (`trim`, `replace`, `to_upper`, ...) return
their value directly and never fail on well-formed arguments
(out-of-range positions clamp, absent substrings report `()`), while
the two genuine *parsers*
(`parse_int`, `parse_float`) return `Result`, because "this text is not
a number" is the caller's decision to make. Strings are immutable, so
every function returns a new string.

| Function | Description |
|---|---|
| <a id="str-length"></a>`str.length(s)` | character count |
| <a id="str-char_at"></a>`str.char_at(s, i)` | 1-char string, `()` past the end; a negative `i` raises |
| <a id="str-char_code"></a>`str.char_code(s)` | the Unicode code point of the first character, `()` for `""` |
| <a id="str-from_char_code"></a>`str.from_char_code(n)` | the character of code point `n`, or the string of a list of them (`[27, 91, 72]` is ESC `[` `H`); a number that is no character raises |
| <a id="str-chars"></a>`str.chars(s)` | list of characters (codepoints) |
| <a id="str-graphemes"></a>`str.graphemes(s)` | list of visible characters (UAX #29 clusters) |
| <a id="str-width"></a>`str.width(s)` | display width in terminal cells (see below) |
| <a id="str-cell_width"></a>`str.cell_width(g)` | the cells one grapheme occupies: 0, 1 or 2; more than one grapheme raises |
| <a id="str-substring"></a>`str.substring(s, from, to)` | half-open slice by the slices' one rule: a position past the end stops at the end, `to` at or before `from` is `""`, a negative position raises (`col.slice` and `bytes.slice` alike) |
| <a id="str-byte_len"></a>`str.byte_len(s)` | bytes the UTF-8 takes, in O(1) (`str.length` counts characters) |
| <a id="str-slice_bytes"></a>`str.slice_bytes(s, a, b)` | bytes `a` to `b`, by the same rule as `substring`; an offset inside a character raises |
| <a id="str-char_to_byte"></a><a id="str-byte_to_char"></a>`str.char_to_byte(s, i)` / `str.byte_to_char(s, b)` | convert a character position to a byte offset and back; past the end answers the end, a byte inside a character raises |
| <a id="str-utf16_len"></a>`str.utf16_len(s)` | UTF-16 code units, as an LSP client or a browser counts (an emoji is 2) |
| <a id="str-encode"></a>`str.encode(s, encoding)` | the text as `Bytes` in `"utf-8"`, `"utf-16le"`, `"utf-16be"` or `"latin1"`: a `Result`, `Err` for a character Latin-1 has no byte for (`bytes.decode` reads it back) |
| <a id="str-chunks"></a>`str.chunks(s, max_bytes, #{prefer})` | pieces of at most `max_bytes` bytes, cut between characters in one pass, so a character wider than `max_bytes` is a piece of its own. With `prefer` (any text, typically `"\n"`), a piece ends after the window's last occurrence of it, when there is one. Joined, they are `s` |
| <a id="str-index_of"></a><a id="str-last_index_of"></a>`str.index_of(s, sub)` / `str.last_index_of` | position, or `()` when absent |
| <a id="str-contains"></a><a id="str-count"></a>`str.contains(s, sub)` / `str.count(s, sub)` | search |
| <a id="str-fuzzy_score"></a>`str.fuzzy_score(query, text)` | a fuzzy finder's score (every query character in order; runs, word starts, the last path segment count more), or `()` |
| <a id="str-starts_with"></a><a id="str-ends_with"></a>`str.starts_with` / `str.ends_with` | affix tests |
| <a id="str-split"></a><a id="str-join"></a>`str.split(s, sep)` / `str.join(xs, sep)` | list conversion |
| <a id="str-lines"></a><a id="str-words"></a>`str.lines(s, #{"keep_ends"})` / `str.words(s)` | split on line breaks (`"\n"` or `"\r\n"`) / whitespace; with `keep_ends: true` each line keeps its own end, so joined they are `s` exactly (a last line without one is the "no newline at end of file" case) |
| <a id="str-line_starts"></a>`str.line_starts(s)` | the byte offset where each line starts: `0` and one past every `"\n"`, so a text ending in a line break has an empty last line, as in an editor |
| <a id="str-stats"></a>`str.stats(s)` | `#{bytes, chars, lines, graphemes, utf16, width, last_line_len}` in one call, at memory speed for ASCII: what each count's own function answers |
| <a id="str-word_bounds"></a><a id="str-line_breaks"></a>`str.word_bounds(s)` / `str.line_breaks(s, #{"hard"})` | byte offsets of the UAX #29 word boundaries, and of the UAX #14 places a line may wrap (only the forced ones with `hard: true`) |
| <a id="str-bidi_runs"></a>`str.bidi_runs(s, #{"direction", "visual"})` | runs of one bidirectional level, `#{start, end, level}` in bytes (an odd level is right-to-left), in logical order or, with `visual: true`, the order a line shows them. `direction` is `"ltr"`, `"rtl"` or `"auto"` (the default: the paragraph's first strong character decides) |
| <a id="str-normalize"></a><a id="str-fold_case"></a>`str.normalize(s, form)` / `str.fold_case(s)` | Unicode normalization (`"nfc"`, `"nfd"`, `"nfkc"`, `"nfkd"`) and full case folding: the forms to compare text in |
| <a id="str-trim"></a><a id="str-trim_start"></a><a id="str-trim_end"></a>`str.trim` / `str.trim_start` / `str.trim_end` | strip whitespace |
| <a id="str-pad_start"></a><a id="str-pad_end"></a>`str.pad_start(s, n, fill)` / `str.pad_end` | pad to width |
| <a id="str-repeat"></a>`str.repeat(s, n)` | repetition |
| <a id="str-replace"></a><a id="str-replace_first"></a>`str.replace(s, from, to)` / `str.replace_first` | substitution |
| <a id="str-to_upper"></a><a id="str-to_lower"></a><a id="str-capitalize"></a>`str.to_upper` / `str.to_lower` / `str.capitalize` | case |
| <a id="str-reverse"></a>`str.reverse(s)` | reversed by visible character — clusters stay whole |
| <a id="str-is_empty"></a>`str.is_empty(s)` | `""` test |
| <a id="str-is_ascii"></a>`str.is_ascii(s)` | every character ASCII? (true for `""`) — one pass over the bytes |
| <a id="str-hash"></a>`str.hash(s)` | the XXH3 hash of the string's UTF-8 as an Int, the same in every run (`crypto.xxh3(s)`) |
| <a id="str-parse_int"></a><a id="str-parse_float"></a>`str.parse_int(s)` / `str.parse_float(s)` | `Result` parses, whitespace around the number trimmed; the text `to_int` / `to_float` read, as an `Err` where they raise |
| <a id="str-fmt"></a>`str.fmt(template, ...)` | fill `{}` placeholders, display form; `{{`/`}}` escape |
| <a id="str-fixed"></a>`str.fixed(x, digits)` | exactly `digits` decimals, never exponent form, never `-0.00` — the column form `to_string` is not |
| <a id="str-thousands"></a>`str.thousands(x, digits)` | `str.fixed` with thousands separators: `1,234,567.89` |
| `str.fmt(x, spec)` | a number by a format spec, Python's mini-language: `".2f"` (`3.14`), `",.0f"` (`1,234,568`), `".1%"` (`12.3%`), `"$,.0f"` (`-$1,234`), `"e"`, `"g"`, `"n"`, `"d"`, `"x"` `"o"` `"b"` (`"X"` `"E"` `"F"` `"G"` upper case), with `[[fill]align][sign][z][#][0][width][,\|_]`: `">8.1f"`, `"02d"` (`05`: the `0` flag pads with zeros after the sign, `"+05d"` `+0005`, grouped too: `"08,d"` `0,001,234`), `"=+8.1f"`, `"#x"` (`0xff`), `"_d"`; `$` before the digits is ours. A Series of numbers gives a String Series (`ods.format`). In a template, `{:.2f}` formats its argument by the spec |
| <a id="str-pct"></a>`str.pct(x, digits = 1)` | a fraction as a percentage: `str.pct(0.1234)` is `"12.3%"` |
| <a id="str-money"></a>`str.money(x, symbol = "$", digits = 0)` | an amount with separators: `str.money(-1234.5, digits: 2)` is `"-$1,234.50"` |

```olang
println(str.pad_start("7", 3, "0"))                 // 007
println(str.substring("olang", 1, 4))               // lan
println(str.replace("a-b-c", "-", "+"))
println(to_string(str.chars("ok")))
println(to_string(unwrap(str.parse_float("2.5")) * 2))
println(str.fmt("{} scored {} ({}%)", "ada", 99, 97.5))
println(str.fmt(0.0731, ".1%"))                       // 7.3%
println(str.fmt("{} of {:,d} ({:.1%})", "won", 12500, 0.42))   // won of 12,500 (42.0%)
println(str.money(1234567.8))                         // $1,234,568
println(str.pct(0.25, 0))                             // 25%
```

**Byte offsets.** Every position above counts characters, which is
what a reader means and costs a walk from the start of the text to
find. An editor, a diff or a rope keeps byte offsets instead, because
slicing at one is O(1). `str.byte_len`, `str.slice_bytes`,
`str.char_to_byte`, `str.byte_to_char` and `str.utf16_len` work in
those units. A byte offset that falls inside a character raises,
because a slice there would not be text. `str.chunks(s, n)` cuts a
text into pieces of at most `n` bytes in a single pass (100 MB in
about the time it takes to copy it). Pass `{ prefer: "\n" }` to end
each piece at a line break where the window has one.

```olang
let s = "naïve café"
println(str.byte_len(s))                  // 12
println(str.char_to_byte(s, 3))           // 4
println(str.slice_bytes(s, 0, 4))         // naï
println(str.chunks("ab\ncd\nefgh", 5, {prefer: "\n"}))  // ["ab\n", "cd\n", "efgh"]
```

**Comparing text as a reader does.** `==` compares code points, so
`"é"` typed as one character and `"e\u{301}"` (an `e` and a combining
accent) differ, and `to_lower` is a display rule, not a comparison one
(`to_lower("İ")` keeps the dot as a separate mark). Normalize both sides
to NFC with `str.normalize` before comparing or storing. To ignore case,
compare `str.fold_case` of both, which also folds `ß` to `ss`. Word motion and
word diffs step over `str.word_bounds`, and wrapping cuts only at
`str.line_breaks`. Right-to-left text is laid out by `str.bidi_runs`.

```olang
println(str.normalize("e\u{301}", "nfc") == "é")              // true
println(str.fold_case("Straße") == str.fold_case("STRASSE"))  // true
println(str.word_bounds("can't stop"))                        // [0, 5, 6, 10]
println(str.lines("a\r\nb\n", {keep_ends: true}) == ["a\r\n", "b\n"])   // true
println(str.line_starts("ab\ncd\n"))                         // [0, 3, 6]
println(str.stats("héllo\nwörld").graphemes)                  // 11
```

**Display width.** `str.length` counts code points and `str.graphemes`
counts what a reader sees as characters; a terminal lays text out in
*cells*, and `str.width` counts those — what padding, truncation, and
column layout must use. The unit is the grapheme cluster, and each is
0, 1, or 2 cells:

- **0** if the cluster contains a control character (C0, DEL, C1 —
  tab and newline included: expand tabs and escape controls before
  measuring);
- otherwise the width the `unicode-width` crate (0.2, Unicode 17.0
  tables) gives it: East Asian Wide and Fullwidth are 2; emoji with
  default emoji presentation, emoji presentation sequences (VS16),
  emoji modifier sequences (skin tones), and fully-qualified ZWJ
  sequences are 2; a text presentation sequence (VS15) of an emoji is
  1; combining marks, default-ignorables (ZWJ, ZWSP, soft hyphen,
  variation selectors), and Hangul medial vowels and final consonants
  are 0; everything else — East Asian Ambiguous included, as terminals
  treat it by default — is 1;
- **capped at 2**, so a flag (two regional indicators) or any other
  multi-character cluster takes the two cells a terminal gives it.

`str.width(s)` is the sum of `str.cell_width(g)` over `str.graphemes(s)`.
Both are pure and available in the browser runtime too.

```olang
println(str.width("中文 ok"))      // 7
println(str.width("e\u{301}"))     // 1
println(str.cell_width("🇯🇵"))      // 2
```

## `col` / `colx` — collections

`col` has the higher-order list operations that didn't make it into the
global builtins. The builtins cover what nearly every program touches (`map`, `filter`, `fold`,
`sort`); `col` holds the rest — quantifiers, partitions, key-function
variants. `colx` (`use colx`) implements the higher-order core of `col`
<a id="colx-all"></a><a id="colx-any"></a><a id="colx-count_by"></a>in olang, embedded in the binary: `all`, `any`, `count_by`,
<a id="colx-drop_while"></a><a id="colx-flat_map"></a><a id="colx-frequencies"></a><a id="colx-last"></a><a id="colx-min_by"></a><a id="colx-max_by"></a>`drop_while`, `flat_map`, `frequencies`, `last`, `max_by`, `min_by`,
<a id="colx-unique"></a><a id="colx-partition"></a><a id="colx-sum_by"></a><a id="colx-take_while"></a><a id="colx-sort_by"></a><a id="colx-window"></a>`partition`, `sort_by`, `sum_by`, `take_while`, `unique`, `window`, and
<a id="colx-zip_with"></a>`zip_with`, each tested against its native twin.

| Function | Description |
|---|---|
| <a id="col-all"></a><a id="col-any"></a>`col.all(xs, p)` / `col.any(xs, p)` | quantifiers (short-circuit) |
| <a id="col-index_of"></a><a id="col-slice"></a>`col.index_of(xs, v)` / `col.slice(xs, from, to)` | position of a value (or Unit) / a half-open sub-list, by `str.substring`'s rule |
| <a id="col-splice"></a>`col.splice(xs, at, n, items)` | the `n` elements from `at` replaced by `items`, in one copy |
| <a id="col-take"></a><a id="col-skip"></a><a id="col-drop"></a><a id="col-contains"></a><a id="col-filter"></a><a id="col-map"></a><a id="col-fold"></a><a id="col-reverse"></a><a id="col-sort"></a><a id="col-sum"></a><a id="col-min"></a><a id="col-max"></a><a id="col-head"></a><a id="col-tail"></a><a id="col-zip"></a><a id="col-flatten"></a>`col.map` `col.filter` `col.fold` `col.sort` `col.contains` `col.reverse` `col.flatten` `col.zip` `col.take` `col.drop` `col.skip` `col.head` `col.tail` `col.sum` `col.min` `col.max` | the global list helpers of the same names, mirrored here: each behaves exactly as its global ([Lists](#lists), [Aggregates](#aggregates), [Higher-order functions](#higher-order-functions)) |
| <a id="col-set"></a><a id="col-swap"></a>`col.set(xs, i, v)` / `col.swap(xs, i, j)` | the list with element `i` replaced / elements `i` and `j` exchanged; `xs = col.set(xs, i, v)` on a list nothing else holds writes in place; an index outside the list, a negative one included, raises |
| <a id="col-filled"></a>`col.filled(n, v)` | a list of `n` copies of `v`, the preallocation primitive |
| <a id="col-unique"></a>`col.unique(xs)` | dedupe by `==`, first-seen order (`1` and `1.0` are one value, `1` and `"1"` two) |
| <a id="col-partition"></a>`col.partition(xs, p)` | `([matching], [rest])` |
| <a id="col-sum_by"></a>`col.sum_by(xs, f)` | total of a projection |
| <a id="col-count_by"></a><a id="col-frequencies"></a>`col.count_by(xs, f)` / `col.frequencies(xs)` | maps of counts |
| <a id="col-min_by"></a><a id="col-max_by"></a>`col.min_by(xs, f)` / `col.max_by(xs, f)` | extremes by key function |
| <a id="col-sort_by"></a>`col.sort_by(xs, f)` | ascending by key function, stable: elements with equal keys keep their order |
| <a id="col-take_while"></a><a id="col-drop_while"></a>`col.take_while(xs, p)` / `col.drop_while(xs, p)` | prefix operations |
| <a id="col-flat_map"></a>`col.flat_map(xs, f)` | map then flatten one level |
| <a id="col-window"></a>`col.window(xs, n)` | sliding windows |
| <a id="col-zip_with"></a>`col.zip_with(a, b, f)` | combine pairwise |
| <a id="col-last"></a>`col.last(xs)` | final element, `()` when empty (as `last`) |

```olang
println(to_string(col.unique([3, 1, 3, 2, 1])))
println(to_string(col.partition([1, 2, 3, 4], (x) => x % 2 == 0)))
println(to_string(col.sum_by([{ v: 2 }, { v: 5 }], (r) => r.v)))
println(to_string(col.frequencies(["a", "b", "a"]).a))
println(to_string(col.window([1, 2, 3, 4], 2)))
println(to_string(col.zip_with([1, 2], [10, 20], (a, b) => a + b)))
```

The quantifiers short-circuit, and the `_by` family takes a key function —
so sorting or picking extremes by a projection needs no comparator:

```olang
println(to_string(col.all([2, 4, 6], (x) => x % 2 == 0)))
println(to_string(col.any([1, 3, 5], (x) => x > 4)))
println(to_string(col.sort_by(["ccc", "a", "bb"], (s) => str.length(s))))
let top = col.max_by([{ name: "a", p: 3 }, { name: "b", p: 9 }], (r) => r.p)
println(top.name)
println(to_string(col.take_while([1, 2, 9, 1], (x) => x < 5)))
println(to_string(col.flat_map([1, 2], (x) => [x, x * 10])))
println(to_string(col.last([1, 2, 3])))
```

## `math` / `mathx` — mathematics

`math` holds plain numeric functions. Every one takes numbers and
returns a number, with no `Result` to unwrap, which lets them run on
the fastest execution paths: in a hot loop the float functions compile
all the way to native code (see [the OVM chapter](ovm.md#the-jit)).

| Group | Functions |
|---|---|
| <a id="math-sqrt"></a><a id="math-cbrt"></a><a id="mathx-sqrt"></a>Basics | `abs` `sign` `min` `max` `pow` `sqrt` `cbrt` |
| Rounding | `floor` `ceil` `round` `trunc` `fract` |
| <a id="math-gcd"></a><a id="math-lcm"></a><a id="math-factorial"></a><a id="mathx-gcd"></a><a id="mathx-lcm"></a><a id="mathx-factorial"></a>Integers | `gcd` `lcm` `factorial` |
| <a id="math-wrapping_add"></a><a id="math-wrapping_sub"></a><a id="math-wrapping_mul"></a><a id="math-wrapping_shl"></a><a id="math-ushr"></a><a id="math-rotl"></a><a id="math-rotr"></a><a id="math-popcount"></a><a id="math-clz"></a><a id="math-ctz"></a>Bits | `wrapping_add` `wrapping_sub` `wrapping_mul` `wrapping_shl` `ushr` `rotl` `rotr` `popcount` `clz` `ctz` |
| <a id="math-exp"></a><a id="math-exp2"></a><a id="math-ln"></a><a id="math-log"></a><a id="math-log2"></a><a id="math-log10"></a>Exp/log | `exp` `exp2` `ln` `log` `log2` `log10` |
| <a id="math-sin"></a><a id="math-cos"></a><a id="math-tan"></a><a id="math-asin"></a><a id="math-acos"></a><a id="math-atan"></a><a id="math-atan2"></a>Trig | `sin` `cos` `tan` `asin` `acos` `atan` `atan2` |
| <a id="math-sinh"></a><a id="math-cosh"></a><a id="math-tanh"></a>Hyperbolic | `sinh` `cosh` `tanh` |
| <a id="math-degrees"></a><a id="math-radians"></a><a id="mathx-radians"></a><a id="mathx-degrees"></a>Angles | `radians` `degrees` |
| <a id="math-PI"></a><a id="math-E"></a><a id="math-TAU"></a><a id="math-SQRT_2"></a><a id="math-SQRT_3"></a><a id="math-LN_2"></a><a id="math-LN_10"></a><a id="math-LOG2_E"></a><a id="math-LOG10_E"></a>Constants | `math.PI` `math.E` `math.TAU` `math.SQRT_2` `math.SQRT_3` `math.LN_2` `math.LN_10` `math.LOG2_E` `math.LOG10_E` |

```olang
println(`${math.pow(2, 10)} ${math.sqrt(2.25)}`)
println(`${math.gcd(12, 18)} ${math.factorial(5)}`)
println(`${math.round(2.6)} ${math.fract(2.75)}`)
println(to_string((math.PI > 3.14159) && (math.TAU > 6.28)))
```

The bit functions treat an Int as its 64 bits. With them, the usual
hash functions can be written in olang; this is FNV-1a over a list of
bytes:

```olang
fn fnv1a(bytes) = fold(bytes, -3750763034362895579, (h, b) => math.wrapping_mul(h ^ b, 1099511628211))
println(fnv1a([104, 105]))                               // 628919584683901914
println(`${math.ushr(-1, 60)} ${math.popcount(255)} ${math.ctz(8)}`)  // 15 8 3
```

What a function answers:

| Function | Answers |
|---|---|
| <a id="math-floor"></a><a id="math-ceil"></a><a id="math-trunc"></a><a id="mathx-trunc"></a><a id="mathx-floor"></a><a id="mathx-ceil"></a><a id="mathx-round"></a>`floor` `ceil` `round` `trunc` | an Int: an Int argument is itself, a Float is rounded (a Float outside the Int range, or NaN, raises) |
| <a id="math-round"></a>`round` | a half away from zero: `math.round(2.5)` is 3, `math.round(-2.5)` is -3. `str.fixed` rounds a half to even (`str.fixed(2.5, 0)` is `"2"`), the way printed decimals usually are |
| <a id="math-pow"></a>`pow` | an Int for two Ints (an overflow raises, as `*` does; a negative exponent raises — pass a Float), else a Float |
| <a id="math-sign"></a><a id="mathx-sign"></a>`sign` | an Int, -1, 0 or 1, for an Int or a Float |
| <a id="math-abs"></a><a id="mathx-abs"></a>`abs` | the kind it is given |
| <a id="math-min"></a><a id="math-max"></a><a id="mathx-min"></a><a id="mathx-max"></a>`min` `max` | as the global `min` and `max`, for numbers: two or more numbers or one list, the first of equal values (`math.min(1, 2.5)` is 1) |
| `wrapping_add` `wrapping_sub` `wrapping_mul` | an Int, the low 64 bits of the answer: where `+`, `-` and `*` raise an overflow, these wrap around, which is what hash functions want |
| `wrapping_shl` `ushr` `rotl` `rotr` | an Int: the 64 bits shifted left (dropping what leaves the top), shifted right filling with zeros, or rotated. The count is 0 to 63; any other count raises |
| `popcount` `clz` `ctz` | an Int: how many bits are set, how many zero bits lead, how many trail. `clz(0)` and `ctz(0)` are 64 |
| <a id="math-fract"></a><a id="mathx-fract"></a>`fract` and the rest | a Float |

`mathx` (`use mathx`) is an olang-source module covering the integer and
rounding core (its rounding answers an Int, and its `min` and `max`
take two numbers): `abs`, `sign`, `min`, `max`, `sqrt`, `floor`, `ceil`,
`round`, `trunc`, `fract`, `gcd`, `lcm`, `factorial`, `radians`,
<a id="mathx-PI"></a><a id="mathx-E"></a><a id="mathx-TAU"></a>`degrees`, and the constants `PI`, `E`, and `TAU`. It is smaller in
scope than `math`, and differential-tested against it.

## `vec` — vectors over lists

`vec` does the arithmetic you would otherwise write as index loops over
<a id="vec-dot"></a><a id="vec-add"></a><a id="vec-sub"></a>lists of Int or Float: `vec.dot(a, b)`, `vec.add(a, b)`, `vec.sub(a, b)`,
<a id="vec-scale"></a><a id="vec-sum"></a><a id="vec-norm"></a><a id="vec-mean"></a>`vec.scale(a, k)`, `vec.sum(a)`, `vec.norm(a)`, `vec.mean(a)`. Results
are Float (or Float lists), but `vec.sum` of a list of Ints is an Int
(0 for an empty list), as the global `sum` is; lengths must agree; a non-finite result
raises like any float overflow. `ods.to_matrix(frame, names)` hands a
frame's columns to them as a list of Float lists.

```olang
let x = [1.0, 2.0, 3.0]
let g = [0.5, 0.5, 0.5]
println(to_string(vec.dot(x, g)))                     // 3.0
println(to_string(vec.add(x, vec.scale(g, -2.0))))    // [0.0, 1.0, 2.0]
println(to_string(vec.norm([3.0, 4.0])))              // 5.0
```

## `bigint` — arbitrary precision

<a id="bigint-of"></a>A BigInt is an integer with no upper limit. `bigint.of` takes an Int or a string of
decimal digits; the value then uses the ordinary operators — `+ - * / %`
and the comparisons — and a plain Int operand promotes to BigInt on
contact. The arithmetic follows the Int rules exactly (division
truncates toward zero, the remainder takes the dividend's sign, the same
zero-divisor errors), so promoting a computation changes its range and
nothing else. When an Int computation does overflow, the error itself
points here.

| Function | Description |
|---|---|
| `of(x)` | Int or digit-string → BigInt; raises on a malformed string |
| <a id="bigint-parse"></a>`parse(s)` | the `Result`-returning twin of `of`, for data you don't control |
| <a id="bigint-to_int"></a>`to_int(b)` | back to a 64-bit Int, as a `Result` — the value may not fit |
| `to_float(b)` | to a Float, rounding to 53 bits — the only door to Float |
| <a id="bigint-abs"></a><a id="bigint-neg"></a>`abs(b)` `neg(b)` | absolute value; negation (unary `-` does not apply to BigInt) |
| <a id="bigint-pow"></a>`pow(b, n)` | `b` to a non-negative Int power |
| <a id="bigint-mod_pow"></a>`mod_pow(b, e, m)` | `bᵉ mod m` without materializing `bᵉ` |
| <a id="bigint-gcd"></a>`gcd(a, b)` | greatest common divisor, always non-negative |

```olang
let f = fold(range(1, 51), bigint.of(1), (acc, i) => acc * i)
println(f)                        // 50! — 65 digits
println(bigint.of(2) + 1)         // 3: Int promotes on contact
println(bigint.mod_pow(bigint.of(7), bigint.of(560), bigint.of(561)))
```

Floats never mix implicitly: a Float has 53 bits of mantissa, so
`big * 0.5` would silently round the very digits BigInt exists to keep.
<a id="bigint-to_float"></a>The operator refuses with a pointer to `bigint.to_float`, the one
sanctioned, explicitly lossy conversion.

## `asset` — a package's files

A package can ship files beside its code, such as fonts, images or
data, and `asset` reads them by the package's name: from its directory when the program runs from
source, and from the application itself when it was built with `olang
build --app` (the package lists them under `assets` in `olang.toml`).
Only those files are read, whether the program runs from source or was
built: a path that is not under one of the package's `assets` is an
`Err` naming the list, so a dependency cannot read another package's
`olang.toml` or `.env` through `asset`. A path stays inside its package
and its asset folder, links followed.

| Function | Description |
|---|---|
| <a id="asset-read"></a>`asset.read(package, path)` | `Ok(Bytes)`, or `Err` naming the package or file it could not find |
| <a id="asset-exists"></a>`asset.exists(package, path)` | whether the package carries the file |
| <a id="asset-path"></a>`asset.path(package, path)` | where the file is (the application's own copy has the path it was built from) |

```olang no-run
let font = unwrap(asset.read("ui", "fonts/Inter.ttf.br"))
```

## Collections, in olang

`collections` is one module with six submodules, written entirely in
olang and compiled into the binary. It is available without a `use`:
<a id="collections-heap-push"></a>the name loads the first time you touch it, so `collections.heap.push(...)` works in a
bare script with no `use`, one name is all the library claims on the
global surface, and a program that never reaches for it never pays for
it. (A binding of your own named `collections` always wins.)

| Submodule | Structure | For |
|---|---|---|
| `collections.heap` | binary min-heap of (priority, item) pairs | Dijkstra, schedulers, top-k, event queues |
| `collections.deque` | double-ended queue over a ring buffer | BFS frontiers, sliding windows, work lists |
| `collections.table` | flat hash table, open addressing | counting, indexing, hot single-table loops |
| `collections.dsu` | disjoint sets (union–find), by rank + compression | connectivity, Kruskal, clustering |
| `collections.bitset` | dense integer set, 64 members per word | sieves, visited-sets, set algebra |
| `collections.alg` | sort / bisect / select / graphs / Dijkstra | the classic algorithms over the above |

Code that leans on a few submodules imports their short names — the
idiomatic form:

```olang
use collections { heap, table }
```

**One calling convention.** Operations that write take the handle first
and return the new handle, and you rebind the same name:

```olang
use collections { heap }
let mut h = heap.new()
h = heap.push(h, 3, "job-a")
h = heap.push(h, 1, "job-b")
println(heap.top_item(h))     // job-b
h = heap.pop(h)
```

The rebind is load-bearing: it lets the runtime pass the handle *by
move* and write in place, so pushes, puts, and unions are O(1)–O(log n)
<a id="collections-heap-size"></a><a id="collections-table-get"></a>memory operations, not copies. Reads (`heap.size`, `table.get`,
<a id="collections-dsu-connected"></a>`dsu.connected`, ...) take the handle without rebinding. Holding an
older handle is always legal and always safe — it is a snapshot, and
the next write through either handle pays a one-time copy; the
language's aliasing guarantee is never suspended, only the speed
changes.

**Each submodule's functions.** A write answers the new handle, to be
rebound; a read answers a value.

| Submodule | Functions |
|---|---|
| <a id="collections-heap-new"></a><a id="collections-heap-is_empty"></a><a id="collections-heap-from_lists"></a><a id="collections-deque-new"></a><a id="collections-deque-size"></a><a id="collections-deque-is_empty"></a><a id="collections-bitset-new"></a><a id="collections-dsu-new"></a><a id="collections-dsu-size"></a><a id="collections-table-new"></a><a id="collections-table-size"></a>`heap` | `new()` · `size(h)` · `is_empty(h)` · `top_prio(h)` / `top_item(h)` — the smallest priority and its item · `push(h, prio, item)` · `pop(h)` — without its smallest pair · `from_lists(prios, items)` — built in O(n) from parallel lists |
| <a id="collections-deque-push_back"></a><a id="collections-deque-push_front"></a><a id="collections-deque-to_list"></a><a id="collections-bitset-to_list"></a>`deque` | `new()` · `size(q)` · `is_empty(q)` · `front(q)` / `back(q)` · `push_back(q, x)` / `push_front(q, x)` · `pop_front(q)` / `pop_back(q)` · `to_list(q)` — front to back |
| <a id="collections-bitset-has"></a><a id="collections-bitset-remove"></a><a id="collections-table-has"></a><a id="collections-table-get_or"></a><a id="collections-table-put"></a><a id="collections-table-remove"></a><a id="collections-table-keys"></a><a id="collections-table-values"></a>`table` | `new()` · `size(t)` · `has(t, k)` · `get(t, k)` — the value or `()` (a stored `()` reads as absent; `has` answers presence) · `get_or(t, k, fallback)` · `put(t, k, v)` · `remove(t, k)` — a no-op when absent · `keys(t)` / `values(t)` — in slot order, stable between writes |
| <a id="collections-bitset-union"></a><a id="collections-dsu-find"></a><a id="collections-dsu-union"></a><a id="collections-dsu-groups"></a>`dsu` | `new(n)` — `n` elements, each its own group · `size(d)` — the element count · `find(d, x)` — the group's representative · `connected(d, a, b)` · `union(d, a, b)` · `groups(d)` — the number of groups |
| <a id="collections-bitset-capacity"></a><a id="collections-bitset-add"></a><a id="collections-bitset-count"></a><a id="collections-bitset-intersect"></a><a id="collections-bitset-difference"></a>`bitset` | `new(n)` — members `0..n-1` · `capacity(b)` · `has(b, i)` · `add(b, i)` · `remove(b, i)` · `count(b)` · `union(a, b)` / `intersect(a, b)` / `difference(a, b)` — of equal capacity · `to_list(b)` — ascending; a position outside the capacity raises |
| <a id="collections-alg-lower_bound"></a><a id="collections-alg-upper_bound"></a><a id="collections-alg-bin_search"></a><a id="collections-alg-select_kth"></a><a id="collections-alg-graph"></a><a id="collections-alg-wgraph"></a><a id="collections-alg-bfs"></a><a id="collections-alg-topo_sort"></a>`alg` | `sort(xs)` — stable merge sort · `sort_by_key(xs, key_fn)` · `lower_bound(xs, x)` / `upper_bound(xs, x)` — insertion points in a sorted list · `bin_search(xs, x)` — the index or `()` · `select_kth(xs, k)` — the k-th smallest, 0-based · `graph(n, edges)` from `[[u, v], …]` and `wgraph(n, edges)` from `[[u, v, w], …]` — flat adjacency handles · `bfs(g, src)` — hop distances, -1 unreachable · `topo_sort(g)` — `Ok(order)` or `Err("cycle")` · `dijkstra(g, src)` — distances over a `wgraph`, -1 unreachable |

**Empty structures.** A read of an element that is not there answers
<a id="collections-heap-top_prio"></a><a id="collections-heap-top_item"></a><a id="collections-deque-front"></a><a id="collections-deque-back"></a>`()`: `heap.top_prio`, `heap.top_item`, `deque.front` and `deque.back`
<a id="collections-heap-pop"></a>on an empty structure. A removal from an empty structure (`heap.pop`,
<a id="collections-deque-pop_front"></a><a id="collections-deque-pop_back"></a>`deque.pop_front`, `deque.pop_back`) answers the handle unchanged, so a
drain loop may test `is_empty` or the read, whichever it holds.

**The representation discipline.** A handle is to be used only through
its submodule's functions: its layout is internal, outside the
[compatibility contract](stability.md), and may change in any release.
Every handle is one flat list with a
small metadata prefix — a heap is `[size, p0, i0, p1, i1, ...]`, a
union-find is `[n, parents..., ranks...]`, a graph is CSR offsets and
targets — so operations are index arithmetic over contiguous memory.
Each module's source documents its own layout; they read as worked
examples of writing fast olang.

<a id="collections-alg-sort_by_key"></a>`alg` prefers **keys to comparators**: `alg.sort_by_key(xs, key_fn)`
calls `key_fn` once per element and sorts on the extracted keys with
<a id="collections-alg-dijkstra"></a>native comparisons. `alg.dijkstra` is the composed showcase — `heap`
over a flat weighted graph, entirely in olang.

The primitives underneath — `col.set`, `col.swap`, `col.filled`, and
the by-move calling convention — are ordinary language surface: your
own data-structure libraries get the same speed by following the same
rebind discipline.

**Measured** (release build, M5 Pro, 200k operations): `table` runs a
put-and-probe workload ~46× faster than driving the builtin persistent
map through the same loop (5.8s against 269s — flat probing against
per-write structural copies); `dsu` unions cost ~6µs each; `heap`
push-and-pop ~36µs a pair. Two limits apply. For *plain* sorting of a
list, the native `sort` builtin remains hundreds of times faster than
<a id="collections-alg-sort"></a>`alg.sort`; reach for `alg` when you need stability, keys, the bisect
family, or selection. And structure operations run on the interpreter
by design (the tier boundary would convert a whole handle
per call), so they are memory-fused microsecond operations, not
nanosecond ones. Where the builtins already cover a shape natively,
they stay the fast path; these modules cover the shapes the builtins
do not.

## `value` — values as bytes

`value.encode(v)` writes a value as `Bytes`, and `value.decode(b)`
reads it back: `Ok` of a value `==` to the one written. Unlike JSON it
keeps everything a value is made of: tuples stay tuples, `Bytes` stay
bytes, `Ok` and `Err`, enums and declared structs come back as
themselves, and an Int is not turned into a Float. It is the format for
data a program writes for itself to read later: a cache on disk, a log
of operations, a memo table.

| Function | Returns |
|---|---|
| <a id="value-encode"></a>`value.encode(v)` / `value.encode(v, #{ canonical: true })` | `Bytes`. Canonical mode writes every map's keys, and every struct's fields, in sorted order, so two `==` values encode to the same bytes, which can then be hashed or compared |
| <a id="value-decode"></a>`value.decode(b)` | `Ok(v)`, or `Err` saying what is wrong with the bytes (cut short, not an encoding, a newer version) |

A function, a cell, a channel or any other handle is code or a place,
not data, and encoding one raises. The bytes start with a header naming
the format and its version, so a later olang that changes the format
can still read what this one wrote, and a file that is not an encoding
is refused.

```olang
let v = { id: (7, "seven"), raw: bytes.from_list([1, 2]), r: Ok([1.5]) }
let b = value.encode(v)
println(unwrap(value.decode(b)) == v)                   // true
let x = value.encode({ a: 1, b: 2 }, { canonical: true })
let y = value.encode({ b: 2, a: 1 }, { canonical: true })
println(x == y)                                          // true
```

## `json` — JSON

`json.parse` turns text into olang values: objects become dot-accessible
(and `map_*`-readable) `JsonObject`s, arrays become lists, `null` becomes
`Unit`. `json.stringify` goes the other way for any olang value.

| Function | Description |
|---|---|
| <a id="json-parse"></a>`json.parse(s)` | `Result` of the parsed value, nested as deep as the text is: whatever `stringify` writes reads back (the playground, whose stack cannot grow, stops at 128 levels) |
| <a id="json-stringify"></a>`json.stringify(v)` | `Result` of compact JSON text; an object's keys in its order (a map's as they were first set) |
| <a id="json-stringify_pairs"></a>`json.stringify_pairs(pairs)` | `Result` of one JSON object whose keys are in the order of `pairs`, a list of `(key, value)`, a key repeated written twice (each value as `stringify` writes it) |
| <a id="json-prettify"></a><a id="json-minify"></a>`json.prettify(s)` / `json.minify(s)` | reformat JSON text |
| <a id="json-is_valid"></a>`json.is_valid(s)` | is the text valid JSON? (at any depth `parse` reads; a number olang cannot hold, `1E400`, is still valid JSON) |
| <a id="json-get"></a><a id="json-set"></a>`json.get(s, key)` / `json.set(s, key, v)` | read or replace one top-level key of JSON text: `Result` of the value / of the new text |
| <a id="json-has_key"></a><a id="json-remove"></a>`json.has_key(s, k)` / `json.remove(s, k)` | text-level operations |
| <a id="json-get_type"></a><a id="json-get_keys"></a><a id="json-get_values"></a>`json.get_keys` `json.get_values` `json.get_type` | text-level inspection |
| <a id="json-array_get"></a><a id="json-array_length"></a><a id="json-array_push"></a>`json.array_get` `json.array_length` `json.array_push` | text-level arrays |
| <a id="json-merge"></a><a id="json-deep_clone"></a>`json.merge(a, b)` / `json.deep_clone(s)` | combine / copy |

The text-level functions (`prettify` through `deep_clone`) read text
nested at most 128 levels deep and answer `Err` past that; `parse` the
text for a deeper document.

```olang
let doc = unwrap(json.parse("{\"name\": \"ada\", \"tags\": [\"x\", \"y\"], \"age\": 36}"))
println(`${doc.name} has ${len(doc.tags)} tags`)
let field = "age"
println(to_string(doc[field]))                   // a computed key
let out = unwrap(json.stringify({ ok: true, n: 1 }))
println(out)                                     // {"ok":true,"n":1}
let row = unwrap(json.stringify_pairs([("id", 7), ("name", "ada"), ("tags", ["x"])]))
println(row)                                     // {"id":7,"name":"ada","tags":["x"]}
```

## `toml` — TOML

TOML is the config format olang's own `olang.toml` files use. The
<a id="toml-parse"></a><a id="toml-stringify"></a><a id="toml-is_valid"></a>module has the same core functions as `json`: `parse`, `stringify`, `is_valid`. Both modules bridge
values through the same conversions, so a table parses to the same Map
shapes JSON objects do — tables become Maps, arrays become Lists,
datetimes become their string rendering. TOML's `inf` and `nan` have no
olang value (a Float is always finite), so `parse` answers `Err` naming
the key rather than reading them as `()`. A TOML document is a table at
the top level, so `stringify` takes a Map (or struct-like value) and
raises for anything else, as misuse; a table holding a value TOML has
no form for (a `()` field) is an `Err`.

```olang
let text = "name = \"cfg\"\n[server]\nport = 7317"
let doc = unwrap(toml.parse(text))
println(show(doc.name) + " on " + show(doc.server.port))

let out = unwrap(toml.stringify({ retries: 3 }))
println(str.trim(out))
println(to_string(toml.is_valid("not [ valid")))
```

## `csv` — CSV

`csv` handles quoted fields, commas inside fields, and header rows.
`parse_with_headers` yields rows as maps keyed by the header (`#{ "name":
"Ada" }`, read `row.name` or `row["first name"]`; all cells
are strings — convert explicitly).

| Function | Description |
|---|---|
| <a id="csv-parse"></a>`csv.parse(s)` | `Ok` of the rows as lists of strings; `Err` for a quoted field that is never closed (naming the line it opens on) or a row whose length differs from the first |
| <a id="csv-parse_with_headers"></a>`csv.parse_with_headers(s)` | `Ok` of the rows as maps keyed by the header; `Err` as `parse`'s, and for a header that names two columns (a map would keep one of them) |
| <a id="csv-stringify"></a><a id="csv-stringify_with_headers"></a>`csv.stringify(rows)` / `csv.stringify_with_headers` | write CSV text: `Ok(text)`, or `Err` for a ragged row or a field that is not text, a number or a bool |
| <a id="csv-get_headers"></a><a id="csv-set_headers"></a>`csv.get_headers(s)` / `csv.set_headers` | header row |
| <a id="csv-row_count"></a><a id="csv-column_count"></a>`csv.row_count(rows)` / `csv.column_count(rows)` | dimensions |
| <a id="csv-read_row"></a><a id="csv-read_column"></a><a id="csv-read_cell"></a><a id="csv-set_cell"></a>`csv.read_row` `csv.read_column` `csv.read_cell` `csv.set_cell` | access |
| <a id="csv-add_row"></a><a id="csv-add_column"></a>`csv.add_row` `csv.add_column` | build tables |
| <a id="csv-filter_rows"></a><a id="csv-sort_by_column"></a>`csv.filter_rows` `csv.sort_by_column` | table operations |
| <a id="csv-to_json"></a>`csv.to_json(rows, with_headers)` | parsed rows → JSON text (`with_headers`: treat row 0 as column names) |
| <a id="csv-from_json"></a>`csv.from_json(json, headers)` | JSON text + header list → CSV rows (headers first) |

```olang
let raw = "name,score\nada,99\nbob,82"
let rows = unwrap(csv.parse_with_headers(raw))
let total = rows |> fold(0, (acc, r) => acc + unwrap(str.parse_int(r.score)))
println(`${rows[0].name}, total ${total}`)
```

## `md` — Markdown

`md` renders Markdown to HTML. It follows CommonMark with GitHub's
extensions (tables, task lists, strikethrough, footnotes and bare-URL
autolinks). Headings get GitHub's anchors, and you can also get the
document's outline and its front matter, or pass hooks that draw code
blocks, links and headings your own way. The parser is pulldown-cmark,
and every build includes it, the browser's too.

| Function | Result |
|---|---|
| <a id="md-render"></a>`md.render(src, opts?)` | `#{ "html", "headings", "title" }`: the HTML; the outline, `[#{ "level", "text", "slug", "html" }]` in order (`text` plain, `html` the heading's inner HTML); and the first level-one heading's text (`""` when none). Every heading carries `id="slug"`, GitHub's anchor, a repeat on the page numbered `-1`, `-2` as GitHub numbers it. Footnotes are gathered at the end in a `<section class="footnotes">`. A front-matter block is skipped (`md.front` reads it) |
| <a id="md-headings"></a>`md.headings(src)` | the outline alone, as `render` answers it |
| <a id="md-slug"></a>`md.slug(text)` | the anchor GitHub gives a heading whose text is `text`: lower-cased; letters, digits, `-` and `_` kept; a space a `-`; the rest dropped |
| <a id="md-front"></a>`md.front(src)` | `Ok(#{ "data", "body", "format" })`: the front matter as a Map, the text after it, and `"yaml"` (a `---` block), `"toml"` (`+++`) or `""` when there is none (`data` is then `#{}`). `Err(message)` naming the line of a block that does not parse |
| <a id="md-text"></a>`md.text(src)` | the document's plain text, a block a line: what a search index or a page description reads |
| <a id="md-parse"></a>`md.parse(src, opts?)` | the document as a tree of nodes, each `#{ "kind", "start", "end", "char_start", "char_end", ... }` with its source range in bytes and in characters. The root is `document`. A container (`paragraph`, `heading` with `level`, `blockquote`, `code_block` with `lang` and `info`, `list` with `ordered` and `first`, `item`, `table` with `align`, `table_head`, `table_row`, `table_cell`, `emphasis`, `strong`, `strikethrough`, `link` and `image` with `url` and `title`, `footnote_def`, `html_block`, `front_matter`) has `children`. A leaf (`text`, `code`, `html`, `inline_html`, `math`, `footnote_ref`, `soft_break`, `hard_break`, `rule`, `task` with `checked`) has its `text`. `{ gfm: false }` reads CommonMark alone, with no tables, strikethrough, task lists or footnotes. `{ events: true }` answers the stream instead: a flat list in document order, each container a `start` and an `end` event (`event` says which) and each leaf a `leaf` event |

`render`'s options, every one optional:

| Option | Meaning |
|---|---|
| `code: (lang, info, text) => html` | draws a code block: `lang` is the fence's first word, `info` the whole info string (`"olang no-run"`), `text` the code without its last line break. `()` keeps the default, `<pre><code class="language-lang">` |
| `link: (url) => url` | every link and image target — written links, autolinks, and `href` and `src` inside raw HTML — rewritten. `()` drops the link and keeps its text (an image keeps its alt text) |
| `heading: (level, slug, html) => html` | draws a heading; `()` keeps `<hN id="slug">html</hN>` |
| `shift: n` | every heading `n` levels down (to `h6` at most); `title` still reads the source's level one |
| `html: "keep" \| "escape" \| "drop"` | raw HTML in the source: written through (the default), shown as text, or left out |
| `safe: true` | for text from strangers: raw HTML is escaped (unless `html: "drop"`), and a link whose scheme is not `http`, `https` or `mailto` is dropped (`data:` PNG, GIF, JPEG and WebP stay for images) |
| `highlight: true` | a block no `code` hook drew is highlighted by `meta.highlight` in its fence's language, when that is one it knows (`olang`, `python`, `rust`, `js`, `sh`, `toml`, `json`, `markdown` and their usual aliases); any other stays escaped text |
| `anchors: false` | headings without ids |
| `inline: true` | a text of one paragraph answers that paragraph's inside, no `<p>`: a title or a summary set in a line |

A hook is an ordinary function, called on the tier that called
`render`; one that raises ends the render with its error. Front matter
is YAML's everyday subset — nested maps and lists by indentation, flow
lists and maps (`[a, b]`, `{ k: v }`), quoted and plain strings,
numbers, Bools, `null`, block scalars (`|`, `>`), comments — or TOML,
read as `toml.parse` reads it. A date stays its text, as in `toml`:
`dates.parse` makes it a `Date`.

```olang
let page = "---\ntitle: Getting started\ntags: [intro, setup]\n---\n# Start\n\nSee [the tour](tour.md) and https://olang.dev.\n\n```olang\nprintln(1)\n```\n"
let f = unwrap(md.front(page))
println(f.data.title)                     // Getting started
println(f.data.tags)                      // ["intro", "setup"]
let doc = md.render(f.body, {
    link: (u) => if str.ends_with(u, ".md") => "/book/" + str.replace(u, ".md", "/") else => u,
    code: (lang, info, text) => if lang == "olang" => "<pre class=\"ol\">" + meta.highlight(text) + "</pre>" else => ()
})
println(doc.title)                        // Start
println(map(doc.headings, (h) => h.slug)) // ["start"]
println(str.contains(doc.html, "href=\"/book/tour/\""))
println(md.slug("`http` — HTTP"))         // http--http
```

`md.parse` is for tools that need to know where things are: an editor
that folds sections, a linter that points at a bad link, a renderer of
its own. Every node carries its range twice: in bytes, for
`str.slice_bytes`, and in characters. With `events: true` the same
document comes as a flat list, which suits a single pass. The
`document` root has no events of its own.

```olang
let src = "# Hi\n\nSome *café* text.\n"
let doc = md.parse(src)
println(doc.kind)                                      // document
let em = doc.children[1].children[1]
println(em.kind)                                       // emphasis
println(str.slice_bytes(src, em.start, em.end))        // *café*
println(`${em.end - em.start} ${em.char_end - em.char_start}`)   // 7 6
let events = md.parse("a *b*", { events: true })
println(map(events, (e) => e.event + " " + e.kind))
// ["start paragraph", "leaf text", "start emphasis", "leaf text", "end emphasis", "end paragraph"]
```

## `re` — regular expressions

`re` uses Rust's regex syntax. It never backtracks, so a pattern runs in
time proportional to its input and a hostile input can't hang your
program. Matching functions return `Result`
because the *pattern* can be malformed — the usual shape is one
`unwrap` around a pattern you wrote yourself, or `re.is_valid` first
for a pattern that arrives at runtime.

The browser runtime the web SDK ships omits this module (the engine and
its Unicode tables are 1.3 MB of a 10 MB runtime, 0.3 MB brotli); a page
that calls `re.*` hears so. The full profile, `runtime.wasm("full")`
(see [olang in the browser](wasm.md)), carries it.

| Function | Description |
|---|---|
| <a id="re-is_match"></a>`re.is_match(pat, s)` | boolean test |
| <a id="re-find"></a>`re.find(pat, s)` | first match text, `Ok(())` when nothing matches |
| <a id="re-find_all"></a>`re.find_all(pat, s)` | all match texts |
| <a id="re-find_spans"></a>`re.find_spans(pat, s)` | where every match is: `(start, end)` character offsets |
| <a id="re-captures"></a>`re.captures(pat, s)` | full match + capture groups (`()` for a group that took no part), `Ok(())` when nothing matches |
| <a id="re-replace"></a>`re.replace(pat, s, rep)` | every match replaced, as `str.replace` replaces every occurrence; `$1` and `${name}` in `rep` name a capture (the longest name after `$`: write `${1}_n` for group 1 then `_n`); a name no group has is an `Err` |
| <a id="re-replace_first"></a>`re.replace_first(pat, s, rep)` | the first match replaced |
| <a id="re-split"></a>`re.split(pat, s)` | split by pattern |
| <a id="re-is_valid"></a>`re.is_valid(pat)` | is the pattern itself well-formed? |

```olang
println(to_string(unwrap(re.find_all("\\d+", "a1 b22 c333"))))
println(to_string(unwrap(re.captures("(\\w+)@(\\w+)", "ada@lovelace"))))
println(unwrap(re.replace("\\s+", "too   many spaces", " ")))
```

## `peg` — grammars for structured text

`use peg` — an embedded olang package — reads text that has a shape (a
query bar, a config line, a formula, a log record, a small notation)
with a grammar of a few lines. A parse answers a tree whose every node
has its position, or an error that says what was expected where and
draws the line with a caret; with actions it answers a value instead of
a tree. A grammar is a parsing expression grammar (PEG): ordered choice,
no ambiguity, left recursion allowed, and a precedence table for
operators.

`peg` is [Experimental](stability.md#experimental--may-change-in-a-minor-release):
the grammar notation, the tree's shape and an error's fields may still
change in a minor release.

```olang
use peg
let g = unwrap(peg.grammar(`
  setting = key:Name "=" val:Num
  Name    = [a-z_]+
  Num     = [0-9]+
  skip    = [ ]+
`))
let t = unwrap(g.parse("width = 80"))
println(t.key.text)                // width
println(t.val.span.column)         // 9
println(g.accepts("width ="))      // false
match g.parse("width = wide") {
    Ok(_) => println("parsed"),
    Err(e) => println(e.message)   // expected Num after "=", found "wide" (1:9)
}
```

| Function | Description |
|---|---|
| <a id="peg-grammar"></a>`peg.grammar(text, actions, options)` | `Ok(grammar)` or `Err(error)`; `actions` (optional) maps a rule or label to a function from its node to a value; `options` (optional): `start` (the rule a parse begins with, else the first), `recover` (sync strings, below), `memo` (`"auto"`, `"all"` or `"none"`), `engine` (for testing peg itself, under How fast) |
| `g.parse(input)` | `Ok(tree)` — or the start rule's value, with actions — or `Err(error)`; the whole input must match, `skip` allowed around it |
| <a id="peg-parse"></a>`g.parse_with(input, opts)` · `peg.parse(g, input, opts)` | the same, with `start` or `recover` for this parse only |
| `g.accepts(input)` | whether the whole input matches, without building a tree |
| <a id="peg-check"></a>`peg.check(g)` · `g.check()` | problems in a grammar: `[#{ "kind", "rule", "message" }]`, empty when there are none |
| <a id="peg-examples"></a>`peg.examples(g, n, seed)` · `g.examples(n, seed)` | up to `n` different texts the grammar accepts, generated from its rules — the same texts for the same seed |
| <a id="peg-dump"></a>`peg.dump(tree)` | a tree as indented text, one node a line, for tests and for looking |

`peg.check` and `peg.examples` also take a grammar's text. A grammar's
`rules`, `start` and `source` (the program it was compiled to, one rule
a line) are there to read.

### The notation

A grammar is rules, `name = expression`, one after another (a rule
ends where the next `name =` begins; `#` and `//` start a comment):

| Form | Matches |
|---|---|
| `"if"` `'if'` | the text itself; `"select"i` ignores ASCII case |
| `[a-z_]` `[^"\\]` | one character of a class: ranges, `^` for none of them, the escapes `\n \t \r \\ \] \- \xNN \u{...}`, and `\d \w \s` |
| `.` | any one character |
| `a b` | `a` then `b` |
| `a / b` | `a`, or else `b`: the first alternative that matches wins |
| `e*` `e+` `e?` | none or more, one or more, one or none — as many as match |
| `&e` `!e` | looks ahead without consuming: `e` must (or must not) match here |
| `(e)` | grouping |
| `key:e` | a label: the node reads `n.key` (below) |
| `precedence(atom) { … }` | an operator table (below) |

The case of a rule's name says how it reads its input. A rule in
**lower case** may have whatever `skip` matches between its parts: with
`skip = [ \t]+`, `pair = Name "=" Num` reads `a=1` and `a = 1` alike. A
rule whose name starts with a **capital** is a **token**: matched as one
piece of text, nothing skipped inside, its node a leaf. A name that
starts with `_` is **silent**: it makes no node of its own, and its
children and labels belong to the rule that uses it. `Name "words" =`
gives a rule the words an error says in its place
(`value "a value" = …`). `skip` is never the start rule, and the parse
skips it before and after the whole input.

A grammar is usually written in a template string, which keeps it
readable over several lines. A template takes no escapes but one: `\\`
is a single backslash. So a grammar's backslashes are written doubled —
the grammar's `"\n"` is `"\\n"` in the template, its `[^"\\]` is
`[^"\\\\]` — which is also what `olang check` asks of a template's
`\n` and `\t`.

**Left recursion** is allowed, directly or through other rules:
`sum = sum "+" term / term` reads `1+2+3` as `(1+2)+3`. **A precedence
table** reads operators without a rule a level:

```olang no-run
expr = precedence(atom) {
    left "||"
    left "&&"
    left "==" "<" ">"
    left "+" "-"
    left "*" "/"
    right "^"
    prefix "-" "!"
    postfix "?"
}
```

The levels run loosest first. `left` and `right` are infix operators of
that associativity; `prefix` and `postfix` are unary. An operator is a
literal, a class or a rule; longer literals are tried first, so `<=`
beats `<`.

### Trees

Each node is a map: its `kind` (the rule's name), its `text`, its
`span` — `line` and `column` (from 1), `start` and `end` (character
offsets, as `str.substring` takes them) — and its `children`, the nodes
of the rules it used, in order. Literals make no node. A **label**
names a part: `key:Name` makes `n.key` the `Name` node, a label on a
repetition (`items:item*`) or used twice holds a list, and a label on
anything other than a rule (`op:("+" / "-")`) makes a node of that
kind for what it matched. A part that matched nothing is `()`. A
precedence table's node has the rule's kind, the operator's text as
`op`, `fixity` (`"infix"`, `"prefix"` or `"postfix"`), and `left` and
`right` or `operand`; an operand alone is its own node.

**Actions** turn nodes into values as the tree is made, bottom up: the
action for a rule (or a label) gets the node, with its children and
labels already turned into theirs, and what it answers takes the node's
place. The start rule's value is the parse's.

### Errors

A failed parse answers the furthest position it reached and what could
have come there, in words, with what was there instead:

```text
expected "," or "]" after "2", found "3" (1:13)
 1 | {"a": [1, 2 3]}
   |             ^
```

That is `e.show()`; `e.message` is its first line. `e.span` (`line`,
`column`, `start`, `end`), `e.expected` (the words, a list), `e.found`
(the text there, `()` at the end) and `e.after` (the piece matched just
before) are data for an application, to underline the place. A token, or
a rule with words of its own, is said as itself where it could not
begin. A grammar with an error is refused the same way, the message
beginning `peg.grammar:` and the caret in the grammar's text: an
undefined rule (with the nearest name), a class that is not closed, a
label inside a token, an action for a name the grammar does not have.

With `recover` — a list of sync strings, given as an option to the
grammar or to one parse — a parse that meets an error skips past the
next sync string and goes on, so one pass finds every error: the `Err`
has `errors` (each an error as above), `tree` (what did parse) and a
`show()` of them all.

```olang
use peg
let g = unwrap(peg.grammar(`
  file = stmt*
  stmt = name:Name "=" val:Num ";"
  Name = [a-z]+
  Num "a number" = [0-9]+
  skip = [ \\n]+
`, #{}, { recover: [";"] }))
match g.parse("a = 1; b = ; c = 3;") {
    Ok(_) => println("parsed"),
    Err(e) => {
        println(len(e.errors))                                    // 1
        println(e.errors[0].message)                              // expected a number after "=", found ";" (1:12)
        println(map(e.tree.children, (s) => s.name.text))         // ["a", "c"]
    }
}
```

### Checks and examples

`peg.check` reports a rule nothing reachable from the start uses, an
alternative an earlier one hides (`"<" / "<="`: the second can never
match), a repetition of something that can match nothing, and left
recursion with no alternative to start from. `peg.examples` walks the
rules with a seeded generator and keeps the texts the grammar accepts:
inputs for fuzzing whatever consumes the trees.

```olang
use peg
println(map(peg.check(`
  cmp  = "<" / "<=" / ">"
  lost = "x"
`), (f) => f.kind))                       // ["unused", "shadowed"]
let g = unwrap(peg.grammar(`
  list = "[" (Num ("," Num)*)? "]"
  Num  = [0-9]+
`))
let xs = peg.examples(g, 3, 7)
println(len(xs))                          // 3
println(col.all(xs, (x) => g.accepts(x))) // true
```

### How fast

A grammar is compiled once, by `peg.grammar`: olang reads and checks
the notation and works out what each rule can start with, which rules
are left-recursive and which an ordered choice may try twice at one
place; a native matcher then runs it — recursive descent over the
compiled rules, an ordered choice that looks at the next character
before trying an alternative, and the tree built straight as olang
values. A rule that an ordered choice may try twice at one position
keeps its last answer; nothing else is memoised, so memory stays flat.
The work that gathers an error's expectations runs only after a parse
has failed. On an M-series Mac, the JSON grammar below recognises a
150 KB document in less time than the built-in `json.parse` takes to
read it, and builds its tree (52,000 nodes, each a map with its text
and span) in about 12 times; nearly all of that is making the maps and
freeing them. An issue tracker's query bar parses to a tree in about
9 µs a query, a sixth of what its hand-written parser takes.
`benchmarks/peg.ol` measures both.

The engine peg had before — the grammar written out as olang functions
and compiled with `meta.eval` — is still there for testing peg itself
(`peg.grammar(text, actions, { engine: "olang" })`): it gives the
same trees and errors, 9 to 25 times slower.

A grammar is an immutable value, so tasks can share one (through a
closure, a channel or `par_map`) and parse with it at the same time.
A parse whose rules nest more than 100,000 deep raises `peg: the input
nests too deeply to parse` instead of overflowing the stack; in the
browser, whose stack cannot grow, the limit is 1,000.

### Three grammars

**JSON**, with actions that give the values `json.parse` gives:

```olang
use peg
let Json = unwrap(peg.grammar(`
  json    = value
  value   "a value" = object / array / String / Number / True / False / Null
  object  = "{" (member ("," member)*)? "}"
  member  = key:String ":" val:value
  array   = "[" (value ("," value)*)? "]"
  String  = "\\"" ([^"\\\\\\x00-\\x1f] / Escape)* "\\""
  Escape  = "\\\\" (["\\\\/bfnrt] / "u" Hex Hex Hex Hex)
  Hex     = [0-9a-fA-F]
  Number  = "-"? ("0" / [1-9] [0-9]*) ("." [0-9]+)? ([eE] [+-]? [0-9]+)?
  True    = "true"
  False   = "false"
  Null    = "null"
  skip    = [ \\t\\n\\r]+
`, {
    json: (m) => m.children[0],
    value: (m) => m.children[0],
    object: (m) => fold(m.children, #{}, (acc, kv) => map_set(acc, kv[0], kv[1])),
    member: (m) => (m.key, m.val),
    array: (m) => m.children,
    String: (m) => unwrap(json.parse(m.text)),
    Number: (m) => unwrap(str.parse_float(m.text)),
    True: (m) => true,
    False: (m) => false,
    Null: (m) => ()
}))
let v = unwrap(Json.parse(`{"tags": ["a", "b"], "size": 2.5, "ok": true}`))
println(v.tags)                            // ["a", "b"]
println(v.size)                            // 2.5
match Json.parse(`{"tags": ["a" "b"]}`) {
    Ok(_) => println("parsed"),
    Err(e) => println(e.message)           // expected "," or "]" after "\"a\"", found "\"" (1:15)
}
```

**An expression language**, evaluated by its actions; the table makes
`-2 ^ 2` read `(-2) ^ 2` (the prefix minus binds tightest) and `2 ^ 3 ^
2` read `2 ^ (3 ^ 2)`:

```olang
use peg
fn power(a, b) = if b == 0 => 1 else => a * power(a, b - 1)
let Calc = unwrap(peg.grammar(`
  expr = precedence(atom) {
    left "+" "-"
    left "*" "/"
    right "^"
    prefix "-"
  }
  atom = Num / "(" expr ")"
  Num  = [0-9]+
  skip = [ ]+
`, {
    expr: (m) => if m.fixity == "prefix" => 0 - m.operand else => match m.op {
        "+" => m.left + m.right,
        "-" => m.left - m.right,
        "*" => m.left * m.right,
        "/" => m.left / m.right,
        _ => power(m.left, m.right),
    },
    atom: (m) => m.children[0],
    Num: (m) => unwrap(str.parse_int(m.text))
}))
println(unwrap(Calc.parse("1 + 2 * 3")))     // 7
println(unwrap(Calc.parse("10 - 4 - 3")))    // 3
println(unwrap(Calc.parse("2 ^ 3 ^ 2")))     // 512
println(unwrap(Calc.parse("-2 ^ 2")))        // 4
println(unwrap(Calc.parse("(1 + 2) * -3")))  // -9
```

**A query bar**, like an issue tracker's: field filters, words, quoted
phrases; the tree is what the application reads, and an error is where
to put the red underline:

```olang
use peg
let Query = unwrap(peg.grammar(`
  query  = term*
  term   = filter / word
  filter = field:Name ":" values:(value ("," value)*)
  value  "a value" = "-"? (Quoted / Bare)
  word   = "-"? (Quoted / Bare)
  Name   = [a-z_]+
  Bare   = [^ \\t",:]+
  Quoted = "\\"" [^"]* "\\""
  skip   = [ \\t]+
`))
let t = unwrap(Query.parse("project: OL is: overdue,-draft \"release notes\""))
println(map(t.children, (part) => part.children[0].kind))   // ["filter", "filter", "word"]
let is = t.children[1].children[0]
println(is.field.text)                                       // is
println(map(is.values.children, (v) => v.text))              // ["overdue", "-draft"]
match Query.parse("project: OL is:") {
    Ok(_) => println("parsed"),
    Err(e) => {
        println(e.message)       // expected a value after ":", found end of input (1:16)
        println(e.span.start)    // 15
    }
}
```

## `dates` — dates and times

A moment is written in RFC 3339 with its offset —
`2026-01-02T03:04:05+00:00`, fractional seconds only when the moment
has them — by `now`, `utc_now`, `datetime`, `parse_datetime` and
`from_timestamp`, and every one of them reads back what the others
write (and `2026-01-02 03:04:05`; text without an offset is UTC). A day
is `2026-01-02`. Fallible operations return `Result`.

The rule for kinds: **what reads the clock answers text** (`now`,
`utc_now`, `today`, `stamp`, `stamp_ms`: Strings, to store and print),
**what builds or parses a day answers a `Date`** (`date`, `parse`,
`from_epoch_day` — each inside a `Result`, since `date(2026, 2, 30)`,
`parse("soon")` and a day past the calendar's range are no day; and
`epoch_day`'s Int likewise, for text that names no day), and a function that takes a day takes either and
<a id="dates-parse"></a>answers in kind. `dates.parse` answers the day a text names, as written:
a time in it is dropped (`dates.parse("2026-01-02T23:30:00-05:00")` is
2026-01-02); keep the text, or `timestamp` it, when the time matters.

| Group | Functions |
|---|---|
| <a id="dates-utc_now"></a><a id="dates-stamp"></a><a id="dates-stamp_ms"></a><a id="dates-today"></a>Now | `now` `utc_now` `today` · `stamp` — the storage form: UTC, second precision, `Z` suffix (`2026-08-31T23:40:06Z`), sortable as text · `stamp_ms` — the same at millisecond precision (`…06.503Z`), the one to key a row's version on: two edits inside one second are identical under `stamp` |
| <a id="dates-datetime"></a><a id="dates-time"></a>Build | `date(y, m, d)` → `Result` of a `Date` · `datetime(y, m, d, h, mi, s)` → a UTC moment's text · `time(h, mi, s)` |
| <a id="dates-parse_date"></a><a id="dates-parse_datetime"></a><a id="dates-parse_time"></a><a id="dates-format_date"></a><a id="dates-format_datetime"></a><a id="dates-format_time"></a>Parse/format | `parse(s)` → `Result` of a `Date` · `parse_date` `parse_datetime` `parse_time` · `format_date(d, fmt)` `format_datetime(dt, fmt)` `format_time(t, fmt)` — `fmt` in strftime's `%` form (`"%B %d, %Y"`); a specifier it does not know, a trailing `%`, or a field the value lacks (`%H` of a date) is an `Err` |
| <a id="dates-year"></a><a id="dates-month"></a><a id="dates-day"></a><a id="dates-hour"></a><a id="dates-minute"></a><a id="dates-second"></a><a id="dates-weekday"></a><a id="dates-iso_weekday"></a>Fields | `year` `month` `day` `hour` `minute` `second` (a moment's own, in its offset) · `weekday` — 0 Sunday, 1 Monday, … 6 Saturday · `iso_weekday` — 1 Monday … 7 Sunday, what a Date column's `weekday()` answers |
| <a id="dates-add_days"></a><a id="dates-add_weeks"></a><a id="dates-add_months"></a><a id="dates-add_years"></a><a id="dates-diff_days"></a>Arithmetic | `add_days` `add_weeks` `add_months` `add_years` · `diff_days(a, b)` — `a` minus `b` in days, positive when `a` is later (`d2 - d1` the same) |
| <a id="dates-start_of_week"></a><a id="dates-start_of_month"></a>Calendar | `start_of_week(d)` — the Monday on or before `d` · `start_of_month(d)` — its first day |
| <a id="dates-epoch_day"></a><a id="dates-from_epoch_day"></a>Day numbers | `epoch_day(d)` → `Result` of the Int days since 1970-01-01 (a stamp's day is the one it is written in; `Err` for text that is no day) · `from_epoch_day(n)` → `Result` of a `Date` (`Err` past the calendar's range) |
| <a id="dates-timestamp_s"></a><a id="dates-from_timestamp"></a><a id="dates-from_timestamp_s"></a>Epoch | `timestamp(dt)` — `Ok` of Unix milliseconds, the unit of every other clock (`time.now_ms`, `modified_ms`); an offset is honoured, a bare day is its midnight UTC; `Err` for text that is not a moment · `timestamp_s(dt)` — the same in Unix seconds · `from_timestamp(ms)` / `from_timestamp_s(s)` → `Ok` of the UTC moment's text (fractional seconds only when the moment has them), `Err` for a moment past the calendar's range · to move a moment by seconds, minutes or hours, move its milliseconds: `dates.from_timestamp(unwrap(dates.timestamp(dt)) + 30 * 60000)` is thirty minutes later, and text written this way compares in time order with the rest |
| <a id="dates-is_leap_year"></a><a id="dates-days_in_month"></a>Facts | `is_leap_year(y)` `days_in_month(y, m)` |

<a id="dates-date"></a>A day is a **`Date` value**: `dates.date(y, m, d)` and `dates.parse(s)`
build one, `typeof` says `Date`, it displays as ISO (`2026-08-07`),
comparisons order chronologically, `d2 - d1` is the day difference, and
`d + n` / `d - n` shift by days. Every date-taking function accepts a
`Date` *or* a date string and answers in kind — string in, string out,
`Date` in, `Date` out. A column of days is a Date Series
([Dates and datetimes](ods.md#dates-and-datetimes)).

```olang
let d = unwrap(dates.date(2026, 8, 7))
let later = d + 30                        // Date + days is a Date
println(`${d} + 30d = ${later}`)
println(`ordered: ${d < later}`)
println(`days apart: ${later - d}`)       // Date - Date is days
println(`leap 2028: ${dates.is_leap_year(2028)}`)
println(`weekday: ${unwrap(dates.weekday(d))}`)

let s = unwrap(dates.add_days("2026-08-07", 30))   // strings still work
println(s)
```

<a id="dates-now"></a><a id="dates-timestamp"></a>`unwrap(dates.timestamp(dates.now()))` is "milliseconds since the
epoch, now" (`timestamp` parses its argument, so it returns a
`Result`; for a plain millisecond clock, `time.now_ms()` is simpler).
A stamp's offset is part of it: `…T16:30:00+02:00` and `…T14:30:00Z`
are the same second.

A **day number** is a day as a coordinate — what a calendar or a
timeline lays out, pans, and snaps to. `epoch_day` and
`from_epoch_day` convert, and the week and the month have their edges:

```olang
let d = unwrap(dates.epoch_day("2026-10-08"))    // an Int
let week = unwrap(dates.epoch_day(unwrap(dates.start_of_week("2026-10-08"))))
println(`${d - week} days into the week`)        // 3 (weeks start on Monday)
println(unwrap(dates.from_epoch_day(d + 30)))    // 2026-11-07, a Date
println(unwrap(dates.start_of_month("2026-10-08")))  // 2026-10-01
```

## `time` — clocks and sleeping

Where `dates` deals with calendars, `time` is for measuring how long
things take and for pacing a program.

| Function | Description |
|---|---|
| <a id="time-now_ms"></a>`time.now_ms()` | milliseconds since the Unix epoch |
| <a id="time-monotonic_ms"></a>`time.monotonic_ms()` | monotonic milliseconds (never goes backwards) — the clock for durations. Natively it reads from the process's start (as the kernel recorded it), so a program can time its own start |
| <a id="time-monotonic"></a>`time.monotonic()` | the same clock as a Float with its fraction, for a duration under a millisecond; in the browser both read the page's `performance.now()`, so a reading and a stamp the page made (a `dom.request` reply's timings) are one clock |
| <a id="time-sleep"></a>`time.sleep(ms)` | block for `ms` milliseconds |

```olang
let t0 = time.monotonic_ms()
time.sleep(25)
println(show(time.monotonic_ms() - t0 >= 20))   // true
```

## `task` — background threads

`spawn expr` runs the expression on its own OS thread and returns a
**task handle** immediately; this module is how you collect the result.
The model is covered in
[the language reference](language.md#spawn-and-taskjoin).

| Function | Returns |
|---|---|
| <a id="task-join"></a>`task.join(t)` | `Ok(value)` when the task returned (a value that is itself an `Err` included), `Err(message)` when it raised, the message as `raise` gave it — blocks until it finishes |
| <a id="task-join_timeout"></a>`task.join_timeout(t, ms)` / `task.join_timeout(t, #{ timeout_ms })` | `Ok` of what `task.join` answers (`Ok(Ok(v))`, `Ok(Err(e))`) if it finished within `ms`, else `Err("timed out")` |
| <a id="task-interrupt"></a>`task.interrupt(t, reason?)` | stop the task: it raises `"interrupted"` (`"interrupted: reason"`) at its next statement, loop iteration or call, or at once when it waits (`chan.recv`, `chan.ask`, a full `chan.send`, `task.join`, `time.sleep`, a `proc` read). Asked once, so an `attempt` in the task can catch it. `true` when asked, `false` when the task had already ended |
| <a id="task-set_qos"></a>`task.set_qos(class)` / `task.set_qos(t, class)` | give the calling thread, or task `t`, a macOS quality-of-service class: `"user-interactive"`, `"user-initiated"`, `"default"`, `"utility"` or `"background"`. A lower class yields the CPU to higher ones under load (on Apple silicon it runs on the efficiency cores). `t` takes it at its next statement, loop iteration or call, or at once in a wait. A task starts with its spawner's class. Answers the class; nothing changes on other systems |
| <a id="task-qos"></a>`task.qos()` | the calling thread's class; `"default"` on other systems |
| <a id="task-set_parallelism"></a>`task.set_parallelism(n)` | at most `n` threads for this program's parallel work (`sort`, `sum`, `contains`, `flatten`, `fs.search` and the like on large inputs); `()` gives back the default, `OLANG_PARALLELISM` or else a thread a core. Not passed to the processes the program starts, as `OLANG_PARALLELISM` is. The pool is made by the first parallel operation and ended after a few idle seconds. Answers the count in effect |
| <a id="task-watch"></a>`task.watch(t, c)` | the channel dies with the task: when `t` ends, however it ends, `c` is closed, so a `chan.recv` on it returns `Err` instead of waiting forever. Ownership is declared here, not inferred — any task may hold either end of a channel |
| <a id="task-list"></a>`task.list()` | every task a live handle still watches: `#{ id, state, elapsed_ms }` |
| <a id="task-parked"></a>`task.parked()` | threads blocked on unbounded waits: `#{ thread, on, waited_ms }` |

`task.join` always answers a `Result`, so a task that raised
(`Err(message)`) is told from one that returned an `Err` (`Ok(Err(…))`),
and one bad worker is a value to handle rather than a crash.
`task.join_timeout` wraps that once more, because "we stopped waiting"
(`Err("timed out")`) is a third thing.

`task.list` reports each watched task's state: `"running"`,
`"interrupting"` (asked to stop, but still inside a system call that
has not returned), `"joining"` (a thread is collecting it), or `"done"`
(finished, with its memoized result still collectible). `task.parked` is the live view
behind [the stall detector](#the-stall-detector)'s report: every thread
currently blocked in an unbounded wait, and what it is waiting on.

```olang
fn work(n) = { time.sleep(10); n * n }

let jobs = [spawn work(2), spawn work(3), spawn work(4)]
println(to_string(jobs |> map((j) => unwrap(task.join(j)))))   // [4, 9, 16]
```

**A timeout bounds the wait, not the work.** A timed-out task keeps
running. Its result is memoized, so a later `task.join` on the same
handle still collects it. To stop the work itself, call
`task.interrupt(t)`: the task raises `"interrupted"` at its next
statement, loop iteration or call, or at once if it is waiting. Code
inside the task can catch that with `attempt` and clean up. For work
that should choose its own stopping point, pass it a
[`cancel`](#cancel--cancellation-tokens) token to check.

```olang
let inbox = chan.new()
let t = spawn {
    match attempt(() => chan.recv(inbox)) {
        Ok(v) => "got a message",
        Err(e) => "stopped: " + e,
    }
}
time.sleep(20)
println(task.interrupt(t, "shutting down"))     // true
println(unwrap(task.join(t)))                   // stopped: interrupted: shutting down
println(task.interrupt(t))                      // false
```

Joining the same handle twice returns the memoized result rather than
re-running anything. A handle dropped without ever being joined is
fire-and-forget: the thread detaches and finishes on its own. If such a
task fails, its failure goes to stderr once nothing can join it; a
failure a `task.join` collects prints nothing
([language.md](language.md#spawn-and-taskjoin)).

## `cell` — mutable locations

A cell holds a value that can be replaced in place. It is the language's
mutable location within one thread
([`shared`](#shared--one-value-every-thread) is the one between
threads), and exists for the case that returning the new
value handles badly: state updated from deep in a call chain, or from a
callback whose signature you do not control. The
[language reference](language.md#cells-mutable-state-within-a-thread) covers
the model; this is the API.

| Function | Returns |
|---|---|
| <a id="cell-new"></a>`cell(v)` / `cell.new(v)` | a new cell holding `v` (the module is callable, so both spellings are the same function) |
| <a id="cell-get"></a>`cell.get(c)` | the current value |
| <a id="cell-set"></a>`cell.set(c, v)` | `()` — replaces the contents |
| <a id="cell-update"></a>`cell.update(c, f)` | the new value, after applying `f` to the current one and storing the result |
| <a id="cell-take"></a>`cell.take(c)` | the value, moved out: the cell holds `()` until set again. Nothing else holds what it answers, so extending it is in place — `cell.set(c, map_set(cell.take(c), k, v))` grows a table in time proportional to its size, where `map_set(cell.get(c), k, v)` copies it on every insert |

None of these return `Result`: there is no expected failure to report.
They raise on misuse — reading a cell from a thread that does not own
it, or touching a cell from inside its own `cell.update`.

```olang
let seen = cell(#{})
fn remember(word) = {
    let counts = cell.get(seen)
    let n = counts[word] ?? 0
    cell.set(seen, map_set(counts, word, n + 1))
    n + 1
}
for w in ["ok", "err", "ok", "ok"] { remember(w) }
println(to_string(cell.get(seen).ok))   // 3
```

**Confinement.** A cell belongs to the thread that created it. Reading
or writing it from another thread raises, and `chan.send` refuses to
send one (including one nested inside a list, map, struct, or `Result`,
and one a closure captured) — the language's no-shared-mutable-state guarantee is what makes
`spawn` and `par_map` lock-free, and cells do not weaken it. Send the
*contents* instead:

```olang
let ch = chan.new()
let c = cell(11)
chan.send(ch, cell.get(c))
println(show(chan.recv(ch)))   // Ok(11)
```

A cell created inside a task and used only there is unremarkable; the
rule concerns crossing, not tasks.

**Loops.** A cell whose contents reach the cell again (a list holding
it, a closure that reads it) still holds itself once nothing else
does. The cycle collector frees such loops as cells are made, and
[`runtime.collect()`](#runtime-collect) frees them at once.

## `chan` — channels

Channels let `spawn`ed tasks pass messages to each other. A channel is
a queue of olang values that any number of tasks can send to and
receive from. `chan.new()` makes an unbounded channel;
`chan.bounded(n)` holds at most `n` in-flight messages, and senders
block when it is full (`chan.bounded(0)` is a rendezvous — a send waits
for its receiver). Handles are plain values, so they cross the `spawn`
boundary like anything else.

| Function | Returns |
|---|---|
| <a id="chan-new"></a>`chan.new()` | a channel |
| <a id="chan-bounded"></a>`chan.bounded(n)` | a channel holding at most `n` messages |
| <a id="chan-send"></a>`chan.send(c, v)` | `Ok(())`, or `Err` when the channel is closed |
| <a id="chan-recv"></a>`chan.recv(c)` | blocks; `Ok(value)`, or `Err` when closed and drained |
| <a id="chan-try_recv"></a>`chan.try_recv(c)` | `Ok(value)`; `Ok(())` when nothing is waiting; `Err("channel is closed")` once closed and drained. A channel that carries `()` cannot tell it from empty this way: use `chan.recv_timeout` |
| <a id="chan-recv_timeout"></a>`chan.recv_timeout(c, ms)` / `chan.recv_timeout(c, #{ timeout_ms })` | like `recv`, plus `Err("timed out")` once `ms` pass — receivers on one channel wait side by side, so the bound is this wait's own, never another waiter's |
| <a id="chan-ask"></a>`chan.ask(service, request)` | the reply pattern in one call: sends `#{ "req": request, "reply": r }` on a fresh reply channel and answers `Ok(reply)` — spinning briefly before it parks, so a service that answers in microseconds costs no thread wake-up |
| <a id="chan-stat"></a>`chan.stat(c)` | a snapshot map: `id`, `queued`, `closed`, `recv_waiting`, `send_waiting` |
| <a id="chan-close"></a>`chan.close(c)` | closes the sending side (idempotent) |
| <a id="chan-on_drop"></a>`chan.on_drop(c, msg)` | a guard: when the last copy of it is dropped, `msg` is sent on `c`. Keep the guard in whatever owns a subscription (its model, its record), and the service hears when the owner goes. A guard is dropped once nothing uses it any more, which can be before the end of the block that made it. The send never blocks: on a full bounded channel, or a closed one, the message is lost |

A message is never copied. Between two compiled functions it does not
even change form: a list of a million Ints a hot function sends reaches
a hot receiver in the time a small one takes. A closure is the
exception (it is converted, as it always was), and so is a message the
interpreter receives, which gets it in its own form, equal to what was
sent.

Closing is cooperative and drains: after `chan.close(c)` new sends
fail, but messages already queued are still received before `recv`
starts reporting the close — so a consumer loop can simply `match` on
`recv` and stop on `Err`. A sender waiting on a full bounded channel,
or on a rendezvous, wakes with `Err("channel is closed")`, and its
value is never queued behind the close.

`chan.on_drop` lets a service learn that a subscriber went away
without the subscriber having to say so. Put the guard inside whatever
owns the subscription. When the last copy of that owner is gone, the
message arrives. A message holding a cell is refused when the guard is
made, as `chan.send` would refuse it.

```olang
let gone = chan.new()
fn open_view(id) = { id: id, guard: chan.on_drop(gone, { closed: id }) }
fn show_once() = {
    let view = open_view(7)
    view.id
}
println(show_once())                          // 7
println(chan.recv_timeout(gone, 1000))        // Ok(#{"closed": 7})
let kept = open_view(8)
println(chan.try_recv(gone))                  // Ok(())
println(kept.id)                              // 8
```

The browser runtime has one thread, so nothing can arrive while it
waits: there `recv` and `ask` on an empty channel, and `send` on a full
bounded one, answer `Err` at once, and `recv_timeout` polls the page's
clock until its limit.

### The stall detector

A `chan.recv` that no live thread can ever satisfy does not hang the
program. The runtime keeps a census of every thread running olang code
and a registry of every unbounded wait — blocking receives, sends
against a full bounded channel, and `task.join`. When every counted
thread has sat blocked in such a wait for two consecutive quarter-second
samples, no internal wake is possible and none can arrive from outside,
so the runtime prints each blocked site and aborts with exit code 101:

```text
deadlock: every live thread is blocked on an unbounded wait — nothing can ever send
  main: task.join on task 1 (waiting 0.5s)
  olang-spawn-1: chan.recv on channel #1 (waiting 0.5s)
```

A program that can still make progress is never interrupted: a thread
that is computing, sleeping, or waiting with a bound (`recv_timeout`,
`join_timeout`, `try_recv`) counts as live but not parked, and a
running `http.serve` disables the abort entirely, because an incoming
request can wake a worker at any time. So does an installed
`os.on_shutdown` handler until it has run: a signal runs it on a thread
of its own, and it may send, so `chan.recv(stop)` waiting for it is not
a deadlock. Two more waits can be ended from outside the program's
threads, so they never count as blocked for good: a wait inside
`runtime.call_budget` or a `meta.eval` with `timeout_ms` (the deadline
will end it), and a receive on a channel that olang's own runtime feeds
from a thread of its own (`gui.events()`, `tty.events()`). An idle
worker pool, whose workers wait on their queue while a timer task waits
with `recv_timeout`, is never stopped. Setting `OLANG_STALL_ABORT=0`
turns the abort off (the program hangs instead), for embedding hosts
that manage their own threads.

```olang
fn producer(ch, n) = {
    let mut i = 1
    while i <= n {
        chan.send(ch, i * i)
        i = i + 1
    }
    chan.close(ch)
    n
}

let pipe = chan.new()
let worker = spawn producer(pipe, 4)
let mut total = 0
let mut going = true
while going {
    match chan.recv(pipe) {
        Ok(v) => { total = total + v }
        Err(e) => { going = false }
    }
}
println(`${total} from ${unwrap(task.join(worker))} squares`)
```

## `cancel` — cancellation tokens

A token is how one task tells another that its work is no longer
wanted: a newer revision arrived, or a query was superseded. It starts
clear and can be set once, from any thread. It holds no value, only
"asked to stop", so it crosses `spawn` and channels like any value.

| Function | Returns |
|---|---|
| <a id="cancel-token"></a>`cancel.token()` | a new token, not set |
| <a id="cancel-set"></a>`cancel.set(t)` | `()`; the token is set from now on (setting it again does nothing) |
| <a id="cancel-is_set"></a>`cancel.is_set(t)` | whether it has been set: one atomic read, cheap enough to check in a tight loop |
| <a id="runtime-call_cancellable"></a>`runtime.call_cancellable(f, args, t)` | `f(args…)`, stopped wherever it is once `t` is set, with its failure caught: `#{ ok, value \| error, frames, cancelled, us }`. A stopped call's `error` is `"cancelled"` |

Work can check the token itself, which lets it stop at a point of its
choosing. `runtime.call_cancellable` stops code that does not check: the
interpreter at its next statement, compiled code at its next loop
iteration or call, and the long builtins between their steps (the file
walks `fs.walk`, `fs.scan` and `fs.search`, `os.exec`, which kills the
child, and an http request while it connects, waits for its answer
or reads the body). It is the same stop `runtime.call_budget` makes
when time runs out, and it stops only the threads running a cancellable
call on that token.

```olang
let t = cancel.token()
fn count_until_stopped(t) = {
    let mut n = 0
    while !cancel.is_set(t) && n < 1000 { n = n + 1 }
    n
}
println(count_until_stopped(t))          // 1000
cancel.set(t)
println(count_until_stopped(t))          // 0
let r = runtime.call_cancellable((x) => x * 2, [21], cancel.token())
println(`${r.ok} ${r.value} ${r.cancelled}`)   // true 42 false
let stopped = runtime.call_cancellable((x) => x * 2, [21], t)
println(`${stopped.ok} ${stopped.error}`)      // false cancelled
```

## `shared` — one value, every thread

A shared reference holds one value that every thread can read, and any
thread can replace. Reading it is cheap and never waits for a writer's
work, so many readers can follow one writer without a channel round
trip.

| Function | Returns |
|---|---|
| <a id="shared-new"></a>`shared.new(v)` | a reference holding `v` |
| <a id="shared-get"></a>`shared.get(s)` | the value it holds now |
| <a id="shared-set"></a>`shared.set(s, v)` | `()`; it holds `v` from now on |
| <a id="shared-swap"></a>`shared.swap(s, f)` | the new value: it holds `f(current)` from now on. If another thread replaced the value while `f` ran, `f` runs again on the newer one, so `f` should only compute |
| <a id="shared-compare_and_set"></a>`shared.compare_and_set(s, old, new)` | `true` if it still held a value equal to `old` and now holds `new`; `false`, changing nothing, if not |

This keeps the rule that threads share no mutable data. The value
inside never changes: what changes is which value the reference holds.
A reader always gets a whole value, the old or the new, and keeps it as
long as it likes. Like a channel, a shared reference refuses a cell.
A shared reference that holds itself, directly or inside a value, is
freed by the cycle collector once nothing else holds it, as a
[cell](#cell--mutable-locations) is.

```olang
let counter = shared.new(0)
let workers = map(range(0, 4), (i) => spawn {
    for k in range(0, 100) { shared.swap(counter, (n) => n + 1) }
})
for w in workers { unwrap(task.join(w)) }
println(shared.get(counter))                              // 400
println(shared.compare_and_set(counter, 400, 0))          // true
println(shared.compare_and_set(counter, 400, 1))          // false
```

## `weak` — weak references

A weak reference refers to a value without keeping it alive. Once
nothing else holds the value, it is freed and the reference answers
`()`. A memo table keyed by them forgets the entries nobody uses any
more.

| Function | Returns |
|---|---|
| <a id="weak-new"></a>`weak.new(v)` | a weak reference to `v` |
| <a id="weak-get"></a>`weak.get(w)` | `v` while something else still holds it, `()` once it has been freed |
| <a id="weak-is_alive"></a>`weak.is_alive(w)` | whether `v` is still held |

Only a value with memory of its own can be freed: a list, a map, a
struct, a tuple, a string, a closure, an enum with a payload, a native
value such as a channel. An Int, a Float, a Bool or `()` is kept, and
`weak.get` always answers it.

```olang
fn make() = map(range(0, 100), (i) => i * i)
let kept = make()
let w = weak.new(kept)
let gone = weak.new(make())
println(`${len(weak.get(w))} ${weak.get(gone)}`)   // 100 ()
```

## `pmap`, `pvec`, `psorted` — persistent collections

A Map or a List is copied whole the first time it changes while an older
version of it is still held. An undo history, a store that keeps its last
snapshot, a cache of earlier results: each pays for a full copy on every
update. The persistent collections share what did not change instead, so
an update with every older version kept costs O(log n), and every version
stays a value that never changes.

- `pmap`: a hash map. Keys are Ints or Strings; any other key raises.
- `pvec`: a vector, with O(log n) `get`, `set`, `push`, `pop`, `slice` and `concat`.
- `psorted`: a map kept in key order (Ints before Strings), with `first`, `last` and `range`.

They behave like the Map and List they stand for. `==` compares what
they hold, at once when both sides are the same object, and a pmap or a
psorted equals a Map with the same entries, a pvec a List with the same
items, at any depth. `hash` and `json.stringify` treat them as the Map
or List they stand for. `value.encode` keeps what they are, so
`value.decode` gives back a pmap, pvec or psorted. `len`, `p[k]`, `p.k` (a pmap or a psorted) and
`for x in v` (a pvec) work as on a Map or a List. `show` writes them as
`pmap#{…}`, `pvec[…]` and `psorted#{…}`, keys in order.

| <a id="pmap-new"></a><a id="pmap-of"></a><a id="pmap-get"></a><a id="pmap-set"></a><a id="pmap-remove"></a><a id="pmap-has"></a><a id="pmap-len"></a><a id="pmap-keys"></a><a id="pmap-values"></a><a id="pmap-entries"></a><a id="pmap-to_map"></a><a id="pmap-diff"></a><a id="psorted-new"></a><a id="psorted-of"></a><a id="psorted-get"></a><a id="psorted-set"></a><a id="psorted-remove"></a><a id="psorted-has"></a><a id="psorted-len"></a><a id="psorted-keys"></a><a id="psorted-values"></a><a id="psorted-entries"></a><a id="psorted-to_map"></a><a id="psorted-diff"></a><a id="psorted-first"></a><a id="psorted-last"></a><a id="psorted-range"></a><a id="pvec-new"></a><a id="pvec-of"></a><a id="pvec-get"></a><a id="pvec-set"></a><a id="pvec-push"></a><a id="pvec-pop"></a><a id="pvec-last"></a><a id="pvec-len"></a><a id="pvec-slice"></a><a id="pvec-concat"></a><a id="pvec-to_list"></a>Function | Returns |
|---|---|
| `pmap.new()`, `pmap.of(m)` | an empty pmap, or one holding a Map's entries (`psorted.new`, `psorted.of`, `pvec.new`, `pvec.of(xs)` alike) |
| `get(p, k)` `has(p, k)` `len(p)` | the value or `()`, whether the key is there, the entry count |
| `set(p, k, v)` `remove(p, k)` | a new version; `p` is unchanged |
| `keys(p)` `values(p)` `entries(p)` `to_map(p)` | lists in key order, or a plain Map |
| `diff(old, new)` | `#{ "added", "removed", "changed" }`, each a list of keys; for a psorted, the walk skips the subtrees both versions share |
| `psorted.first(p)` `psorted.last(p)` `psorted.range(p, lo, hi)` | the pair with the smallest or largest key, or the pairs with `lo <= key < hi` (`()` leaves an end open) |
| `pvec.get(v, i)` `pvec.set(v, i, x)` `pvec.push(v, x)` `pvec.pop(v)` `pvec.last(v)` | an item, or a new version |
| `pvec.slice(v, from, to)` `pvec.concat(a, b)` `pvec.to_list(v)` | a new pvec sharing storage, or a plain List |

```olang
let v1 = pmap.of(#{ "title": "draft", "words": 10 })
let v2 = pmap.set(v1, "words", 12)
println(v1.words, v2.words)                     // 10 12
println(v2 == #{ "title": "draft", "words": 12 })  // true
println(pmap.diff(v1, v2).changed)              // ["words"]
let s = psorted.of(#{ "b": 2, "a": 1, "c": 3 })
println(psorted.range(s, "b", ()))              // [("b", 2), ("c", 3)]
let v = pvec.push(pvec.of([1, 2]), 3)
println(v, v == [1, 2, 3])                      // pvec[1, 2, 3] true
```

## `random` — randomness

`random` has one global generator, and you can seed it. `random.seed(n)`
makes every draw after it predictable, which turns a simulation, a shuffled test fixture,
or a [`stats` sample](#stats--statistical-inference) into something you
can reproduce exactly, so randomized code stays debuggable and
testable.

| Function | Description |
|---|---|
| <a id="random-seed"></a>`random.seed(n)` | make subsequent draws deterministic |
| <a id="random-random"></a>`random.random()` | float in `[0, 1)` |
| <a id="random-uniform"></a><a id="random-gauss"></a>`random.uniform(a, b)` / `random.gauss(mu, sigma)` | distributions |
| <a id="random-randint"></a>`random.randint(a, b)` | integer in `[a, b]` |
| <a id="random-randbool"></a>`random.randbool()` | coin flip |
| <a id="random-choice"></a><a id="random-choices"></a><a id="random-sample"></a>`random.choice(xs)` / `random.choices(xs, k)` / `random.sample(xs, k)` | pick from a list |
| <a id="random-shuffle"></a>`random.shuffle(xs)` | new shuffled list |
| <a id="random-randstr"></a>`random.randstr(n)` | a random string of `n` letters and digits |
| <a id="random-randstr_alpha"></a><a id="random-randstr_numeric"></a><a id="random-randstr_alnum"></a>`random.randstr_alpha(n)` / `random.randstr_alnum(n)` / `random.randstr_numeric(n)` | a random string of `n` letters / letters and digits / digits |

```olang
random.seed(7)
let first = random.randint(1, 100)
random.seed(7)
println(to_string(first == random.randint(1, 100)))   // deterministic

let deck = random.shuffle(range(1, 53))
println(to_string(len(deck)) + " cards, top: " + typeof(random.choice(deck)))
println(to_string(len(random.sample(deck, 5))))
println(to_string(str.length(random.randstr_alpha(8))))
```

### Generators: `random.rng`

<a id="random-rng"></a>`random.rng(seed)` is a generator of its own (PCG64), independent of the
global stream: drawing from it never moves `random.random()`, and the
global `random.seed` never moves it. Its draws with a count are Series,
made in one native pass (in parallel blocks past a million values, the
values the same on any number of threads); without a count, one value.
`random.rng()` with no seed takes one from the global stream.

<a id="random-Rng"></a>Its methods are the functions of `random.Rng`: `g.normal(100)` is
<a id="random-Rng-normal"></a>`random.Rng.normal(g, 100)`.

| Method of a generator `g` | Description |
|---|---|
| `normal(n?, mean = 0.0, std = 1.0)` | normals |
| <a id="random-Rng-uniform"></a>`uniform(n?, low = 0.0, high = 1.0)` | uniforms in `[low, high)` |
| <a id="random-Rng-integers"></a>`integers(n?, low, high)` | integers in `[low, high)` (`high` excluded, as `range`) |
| <a id="random-Rng-poisson"></a>`poisson(n?, lam = 1.0)` | Poisson counts |
| <a id="random-Rng-lognormal"></a>`lognormal(n?, mean = 0.0, sigma = 1.0)` | `exp` of normals with this mean and sd |
| <a id="random-Rng-binomial"></a>`binomial(n?, trials, p)` | binomial counts |
| <a id="random-Rng-choice"></a>`choice(values, n?, weights?, replace = true)` | picks from a List or Series, by `weights` when given; `replace: false` draws distinct positions (by weight, Efraimidis–Spirakis). A Series back when `values` is one or a list a Series can hold |
| <a id="random-Rng-shuffle"></a>`shuffle(values)` | the values in a random order (a List stays a List) |
| <a id="random-Rng-permutation"></a>`permutation(n)` | `0..n` in a random order, an Int Series |
| <a id="random-Rng-spawn"></a>`spawn(k)` | `k` independent child generators, on streams of their own: hand one to each `par_map` task and the results are the same on every run |

The data stack's random verbs take a generator where they take a seed:
`ods.sample(f, n, rng: g)`, `learn.split(f, test: 0.25, rng: g)`,
`stats.norm.sample(n, rng: g)`, `stats.bootstrap(s, rng: g)`. An Int is
accepted as `rng:` too, for a fresh generator of that seed.

```olang
let g = random.rng(42)
let heights = g.normal(1000, 170.0, 8.0)
println(heights.len())                                          // 1000
let tiers = g.choice(["free", "pro", "team"], 5000, weights: [0.7, 0.2, 0.1])
println(tiers.value_counts().n_rows())                          // 3
let orders = g.poisson(5000, 3.0)
println(orders.min() >= 0)                                      // true
let streams = random.rng(7).spawn(4)
let means = par_map(streams, (r) => r.normal(10000).mean())
println(means == par_map(random.rng(7).spawn(4), (r) => r.normal(10000).mean()))   // true
```

## `crypto` — hashing and encryption

The `crypto` module provides digests, HMACs, password hashing, AES and
RSA encryption, and RSA and Ed25519 signatures, with string-friendly conventions: digests return lowercase
hexadecimal strings, and key operations return `Result`. `secure_compare`
compares two strings in constant time; use it in place of `==` when comparing
secrets, because `==` can leak information through its timing.

| Group | Functions |
|---|---|
| <a id="crypto-md5"></a><a id="crypto-sha1"></a><a id="crypto-sha256"></a><a id="crypto-sha512"></a><a id="crypto-blake3"></a>Digests | `md5` `sha1` `sha256` `sha512` `blake3` |
| <a id="crypto-xxh3"></a>Fast hashing | `xxh3`: a 64-bit Int, not a cryptographic digest |
| <a id="crypto-hmac_sha512"></a>MACs | `hmac_sha256` `hmac_sha512` |
| <a id="crypto-hash_password"></a><a id="crypto-verify_password"></a><a id="crypto-derive_key"></a>Passwords | `hash_password` `verify_password` `derive_key` |
| Symmetric | `encrypt_aes` `decrypt_aes` |
| <a id="crypto-encrypt_rsa"></a><a id="crypto-decrypt_rsa"></a><a id="crypto-generate_key_pair"></a><a id="crypto-export_public_key"></a><a id="crypto-import_public_key"></a><a id="crypto-sign_data"></a><a id="crypto-verify_signature"></a>Asymmetric | `generate_key_pair` `encrypt_rsa` `decrypt_rsa` `sign_data` `verify_signature` `export_public_key` `import_public_key` — not in the browser runtime the web SDK ships, which says so when one is called |
| <a id="crypto-ed25519_key_pair"></a><a id="crypto-ed25519_public_key"></a><a id="crypto-ed25519_sign"></a><a id="crypto-ed25519_verify"></a>Ed25519 | `ed25519_key_pair` `ed25519_public_key` `ed25519_sign` `ed25519_verify` — in every build, the browser's too |
| <a id="crypto-hex_encode"></a><a id="crypto-hex_decode"></a><a id="crypto-secure_compare"></a>Utilities | `random_bytes` `random_hex` `hex_encode` `hex_decode` `secure_compare` |

```olang
println(str.substring(crypto.sha256("olang"), 0, 16))
println(to_string(crypto.secure_compare("abc", "abc")))
```

Ed25519 signs and verifies the way update feeds and signed downloads
need (Sparkle's appcasts use it). Keys and signatures are base64 strings,
the form those feeds write; each function also takes them as `Bytes`, and
the data signed may be a String or `Bytes`. The private key is the
32-byte seed. `ed25519_verify` answers `Ok(false)` for a signature that
does not verify (or is not 64 bytes) and `Err` only for a public key that
is not one. `ed25519_key_pair()` answers `Ok` of a `KeyPair` with
`private_key` and `public_key`, and `ed25519_public_key(private_key)`
derives the public key again from a stored seed. A key or signature may
also be written in hex. `ed25519_sign` answers `Err` for a private key
that is not 32 bytes. It is strict: a signature has exactly one form that passes.
`sign_data` and `verify_signature`, the RSA pair, take `Bytes` data too.

```olang
let keys = unwrap(crypto.ed25519_key_pair())
let sig = unwrap(crypto.ed25519_sign("release 1.2.0", keys.private_key))
println(crypto.ed25519_verify("release 1.2.0", sig, keys.public_key))   // Ok(true)
println(crypto.ed25519_verify("release 1.2.1", sig, keys.public_key))   // Ok(false)
```

<a id="crypto-random_hex"></a>`crypto.random_hex(n)` answers `n` random bytes as `2n` hexadecimal
<a id="crypto-random_bytes"></a>characters (at most 1,024 bytes a call), and `crypto.random_bytes(n)` the
same bytes as `Bytes`. Both draw from a cryptographically
secure generator — ChaCha12, seeded from the operating system's entropy
source and reseeded from it periodically; in the browser the seed comes
from the page's `getRandomValues` — so they are the functions to mint a
session secret, a share token, or a nonce. `random`, the module, is the
seedable generator for simulations and is not.

Every digest takes a String (its UTF-8) or `Bytes`. `blake3` is a
cryptographic digest like `sha256`, several times faster. `xxh3` is
not cryptographic: it is the quick 64-bit fingerprint of some bytes,
for a cache key or a change check, where nobody is trying to forge a
collision. It answers an Int, the same in every run and release.

<a id="crypto-hmac_sha256"></a>`crypto.hmac_sha256(key, message)` answers the HMAC as a hexadecimal
string; compare a received MAC against it with `secure_compare`, never
`==`.

```olang no-run
let token = crypto.random_hex(32)                       // 64 hex characters
let mac = crypto.hmac_sha256(secret, payload)
let genuine = crypto.secure_compare(mac, received_mac)
```

<a id="crypto-encrypt_aes"></a>`crypto.encrypt_aes(plaintext, key)` is AES-256-GCM. The key is 32 bytes
written as 64 hexadecimal characters (`crypto.random_hex(32)` makes one;
`derive_key` makes one from a password). The answer is `Ok` of one
hexadecimal string: the 12-byte nonce (24 characters), then the
ciphertext, then the 16-byte authentication tag — so a ciphertext is 56
hexadecimal characters longer than twice its plaintext's bytes, and a
fresh random nonce makes every encryption of the same text different.
<a id="crypto-decrypt_aes"></a>`crypto.decrypt_aes(data, key)` takes that string whole, or `(ciphertext,
key, nonce)` with the nonce apart (both hexadecimal); a wrong key or a
changed byte is an `Err`, never a wrong plaintext. A key, nonce or data
that is not hexadecimal or not the length AES takes is an `Err` too, on
both sides: a key read from a file is input. The plaintext is text
(UTF-8) both ways.

## `bytes` — binary data

Strings are UTF-8 text; `Bytes` is the value for everything
that isn't — an image, an archive, a hash's raw output, a non-UTF-8
file. A `Bytes` value is immutable, `typeof` says `Bytes`, `len(b)` is
the byte count, `b[i]` is the byte at `i` as an Int (a negative `i`
raises, as a list's does), equality is structural, and it displays as a capped hex
preview. `fs.read_bytes`/`fs.write_bytes` move it to and from disk;
`base64` and the `crypto` hashes accept it.

| Function | Description |
|---|---|
| <a id="bytes-from_list"></a><a id="bytes-to_list"></a>`bytes.from_list(ints)` / `bytes.to_list(b)` | to and from a list of Ints 0..=255 |
| <a id="bytes-from_string"></a>`bytes.from_string(s)` | a string's UTF-8 bytes |
| <a id="bytes-to_string"></a>`bytes.to_string(b)` | decode as UTF-8 — `Result`, since bytes may not be text |
| <a id="bytes-to_string_lossy"></a>`bytes.to_string_lossy(b)` | decode as UTF-8, each sequence that is not UTF-8 replaced by U+FFFD (`�`); never fails |
| <a id="bytes-decode"></a>`bytes.decode(b, encoding, #{"lossy"})` | decode as `"utf-8"`, `"utf-16le"`, `"utf-16be"` or `"latin1"`: a `Result`, and always `Ok` with `lossy: true` (U+FFFD for what is not text). Latin-1 never fails, since every byte is a character |
| <a id="bytes-len"></a>`bytes.len(b)` | byte count (the global `len` works too) |
| <a id="bytes-slice"></a>`bytes.slice(b, from, to)` | half-open, by `str.substring`'s rule: past the end stops at the end, a negative position raises. A view: it shares `b`'s memory and copies nothing |
| <a id="bytes-concat"></a>`bytes.concat(a, b)` | concatenation (a new copy of both: to build up bytes piece by piece, use a builder) |
| <a id="bytes-join"></a>`bytes.join(parts)` / `bytes.join(parts, sep)` | the parts (Bytes or Strings) one after another, `sep` between them, in one allocation |
| <a id="bytes-builder"></a><a id="bytes-push"></a><a id="bytes-build"></a>`bytes.builder()`, `bytes.push(bld, x)`, `bytes.build(bld)` | a buffer that grows in place: `push` appends Bytes, a String's UTF-8, one byte (an Int 0..=255) or a list of them, and answers the builder; `build` answers what it holds as Bytes and leaves it empty |
| <a id="bytes-index_of"></a>`bytes.index_of(b, needle)` / `bytes.index_of(b, needle, from)` | where `needle` (Bytes, a String, or one byte) first occurs at or after `from`, or `()` |
| <a id="bytes-compare"></a>`bytes.compare(a, b)` | -1, 0 or 1, comparing byte by byte (a prefix comes first) |
| <a id="bytes-get_u8"></a><a id="bytes-get_i8"></a><a id="bytes-get_u16"></a><a id="bytes-get_i16"></a><a id="bytes-get_u32"></a><a id="bytes-get_i32"></a><a id="bytes-get_u64"></a><a id="bytes-get_i64"></a><a id="bytes-get_f32"></a><a id="bytes-get_f64"></a>`bytes.get_u16(b, at)` / `bytes.get_u16(b, at, "be")`, and `get_u8` `get_i8` `get_i16` `get_u32` `get_i32` `get_u64` `get_i64` `get_f32` `get_f64` | the number stored at byte `at`, little endian unless `"be"` is given; reading past the end raises. A `u64` past the Int range reads as the Int with the same 64 bits (negative) |
| <a id="bytes-pack"></a><a id="bytes-unpack"></a>`bytes.pack(layout, values)` / `bytes.unpack(layout, b)` / `bytes.unpack(layout, b, at)` | numbers to bytes and back by a layout of types: `"u16 u32be f64"` is a little-endian u16, a big-endian u32 and a little-endian f64. The types are `u8` `i8` `u16` `i16` `u32` `i32` `u64` `i64` `f32` `f64`, each little endian unless suffixed `be` (or `le`). A value that does not fit its type raises |
| <a id="bytes-to_hex"></a><a id="bytes-from_hex"></a>`bytes.to_hex(b)` / `bytes.from_hex(s)` | lowercase hex, two digits a byte; `from_hex` reads either case and answers a `Result` (an odd count or a character that is not a digit is `Err`) |

```olang
let b = bytes.from_list([104, 105, 33])
println(`${len(b)} bytes, first ${b[0]}, last ${last(bytes.to_list(b))}`)
println(unwrap(bytes.to_string(b)))                    // hi!
println(show(bytes.to_list(bytes.slice(b, 0, 2))))     // [104, 105]
println(base64.encode(b))                              // aGkh
println(show(bytes.from_string("hi!") == b))           // true
```

**Text that isn't UTF-8.** `fs.read_file` and `bytes.to_string` are
strict: one bad byte makes the whole read an `Err`. That is the right
default for data, but an editor or a diff has to open whatever file a
person has. `fs.read_file(path, { lossy: true })` reads it anyway and
puts U+FFFD where a sequence was not UTF-8. `{ encoding: "latin1" }`
(or `"utf-16le"`, `"utf-16be"`) reads a file written in another
encoding, and `str.encode(s, encoding)` writes one (a `Result`, since
Latin-1 has no byte for most characters).

To tell a binary file from text, look for a zero byte near the start.
Text almost never contains one, and nearly every binary format does:

```olang
fn is_binary(b) = contains(bytes.to_list(bytes.slice(b, 0, 8000)), 0)
println(is_binary(bytes.from_list([137, 80, 78, 71, 0, 0])))   // true
println(bytes.to_string_lossy(bytes.from_list([104, 255, 105])))   // h�i
println(unwrap(bytes.decode(unwrap(str.encode("café", "utf-16le")), "utf-16le")))   // café
```

A builder is how a file format gets written: each `push` adds to the
end in place, so building a megabyte costs a megabyte, where
`b = bytes.concat(b, part)` copies everything so far on every step. A
builder is a place that changes, so like a cell it belongs to the thread
that made it.

```olang
let out = bytes.builder()
bytes.push(out, "PK")
bytes.push(out, bytes.pack("u16 u32", [20, 1024]))
bytes.push(out, [0, 255])
let b = bytes.build(out)
println(len(b))                                      // 10
println(bytes.unpack("u16 u32", b, 2))               // [20, 1024]
println(bytes.get_u32(b, 4))                         // 1024
println(bytes.index_of(b, 255))                      // 9
```

`b[i]` in a compiled function reads the byte directly, as fast as an
element of an Int list. A slice keeps the whole buffer it was cut from
alive; to keep a small piece of a large value without the rest,
`bytes.join([piece])` copies it.

## `compress` — gzip, brotli and deflate

`compress` shrinks data in memory, for sending or for saving. gzip and
deflate are
on every target, the browser runtime's included; brotli is native (its
encoder is nearly a megabyte of wasm, and a page decodes brotli
itself). Every
function takes a string or `Bytes` and answers `Bytes`; the decoders
return `Result`, since arbitrary input may not be compressed data.

| Function | Description |
|---|---|
| <a id="compress-gzip"></a>`compress.gzip(data)` | gzip at the default level (6) |
| <a id="compress-gzip_level"></a>`compress.gzip_level(data, n)` | gzip at level `n`, 0..=9 |
| <a id="compress-brotli"></a>`compress.brotli(data)` | brotli at quality 5 — what `Content-Encoding: br` carries; a quarter of the bytes for a wasm |
| <a id="compress-brotli_level"></a>`compress.brotli_level(data, q)` | brotli at quality `q`, 0..=11: 11 is the smallest output, for a file compressed once and served many times |
| <a id="compress-gunzip"></a><a id="compress-unbrotli"></a>`compress.gunzip(b, opts?)` / `compress.unbrotli(b, opts?)` | `Ok(Bytes)` or `Err(message)` |
| <a id="compress-deflate"></a><a id="compress-inflate"></a>`compress.deflate(data)` / `compress.inflate(b, opts?)` | raw deflate, no gzip header, and its inverse |

The three decoders stop at a size: `#{ "max_bytes": n }` sets it, and
past it they answer `Err("… larger than max_bytes (n bytes)")` instead
of growing. Without the option the limit is the smaller of 1 GiB and
1000 times the input, so a decompression bomb (a 194 KB `.gz` of
200 MB of zeros, a 10 MB request body that would be 10 GB) fails fast
rather than taking the process's memory. Data that really expands more
than that, such as a large file of one repeated byte, passes a larger
`max_bytes`.

An `http.serve` handler that compresses a large JSON body sets
`Content-Encoding` itself; the web SDK's `serve` does this for every
text response of a kilobyte or more when the client accepts gzip (its
`compress` option turns it off).

```olang
let body = str.repeat("- [ ] item\n", 500)
let packed = compress.gzip(body)
println(`${str.length(body)} -> ${len(packed)} bytes`)
println(show(unwrap(bytes.to_string(unwrap(compress.gunzip(packed)))) == body))   // true
```

## `base64` — base64

Base64 turns any data into plain text that is safe to put in a URL, a
JSON document or an email. The module has the three variants you meet
in practice: standard, URL-safe and unpadded. Encoding always succeeds and takes a string or
[`Bytes`](#bytes--binary-data); decoding returns `Result`, since
arbitrary text may not be valid base64 — `decode` yields text,
`decode_bytes` yields raw bytes.

| Function | Description |
|---|---|
| <a id="base64-encode"></a><a id="base64-decode"></a>`base64.encode(s)` / `base64.decode(s)` | standard alphabet (decode returns `Result`) |
| <a id="base64-decode_bytes"></a>`base64.decode_bytes(s)` | decode to `Bytes` for non-text payloads |
| <a id="base64-encode_url_safe"></a><a id="base64-decode_url_safe"></a>`base64.encode_url_safe` / `decode_url_safe` | URL-safe alphabet |
| <a id="base64-encode_no_pad"></a><a id="base64-decode_no_pad"></a>`base64.encode_no_pad` / `decode_no_pad` | without `=` padding |
| <a id="base64-is_valid"></a>`base64.is_valid(s)` | checks |

```olang
let enc = base64.encode("olang")
println(enc + " -> " + unwrap(base64.decode(enc)))
println(show(len(unwrap(base64.decode_bytes(enc)))))   // 5
```

## `fs` — file system

`fs` reads and writes whole files at once: `read_file` returns the
entire contents as one string, and `write_file` replaces them. There are no file handles and no
open/close lifecycle to manage, which fits a language whose programs
transform values. Every function that touches the disk and can fail
returns `Result`, because the file system is the classic source of
failures that are the *caller's* business (missing file, permissions)
rather than bugs. The queries `exists`, `is_file`, and `is_dir` answer
a `Bool`, and the path functions `join`, `dirname`, `basename`, and
`ext` answer a `String`. (Examples are `no-run`: they touch the disk.)

| Group | Functions |
|---|---|
| <a id="fs-read_file"></a><a id="fs-write_file"></a><a id="fs-read_bytes"></a><a id="fs-write_bytes"></a><a id="fs-append_file"></a><a id="fs-remove_file"></a><a id="fs-copy_file"></a>Files | `read_file` `write_file` `append_file` `copy_file` `move_file` `remove_file` `trash` — and `read_bytes` / `write_bytes` for [binary data](#bytes--binary-data) |
| <a id="fs-read_range"></a><a id="fs-chunks"></a><a id="fs-next_chunk"></a>Large files | `read_range(path, offset, len)`: `Ok(Bytes)` of up to `len` bytes from `offset` (fewer at the end, none past it). `chunks(path, size)`: `Ok(reader)`, and `next_chunk(reader)` answers each `size`-byte piece as `Ok(Bytes)`, then `Ok(())` at the end, so a file of any size is read holding one piece |
| <a id="fs-list_dir"></a><a id="fs-create_dir"></a><a id="fs-create_dir_all"></a><a id="fs-remove_dir"></a><a id="fs-remove_dir_all"></a>Directories | `create_dir` `create_dir_all` `list_dir` `walk` `glob` `remove_dir` `remove_dir_all` |
| <a id="fs-exists"></a><a id="fs-is_file"></a><a id="fs-is_dir"></a>Queries | `exists` `is_file` `is_dir` `file_size` `file_info` |
| Durability | `sync(path)`: a file's bytes (fsync), or a folder's entries, on the disk before it returns |
| Watching | `watch` `watch_next` `watch_close`: a folder's whole tree followed as it changes |
| <a id="fs-abs_path"></a><a id="fs-real_path"></a>Paths | `join(parts)` `dirname` `basename` `ext`: pure string surgery, answering the string itself. `abs_path` answers a **`Result`** (`Ok(path)`): it resolves against the current directory, which can fail, and normalizes `.`/`..` without requiring the file to exist. `real_path` (a `Result` too) also resolves symbolic links (`/tmp/x` is `/private/tmp/x` on macOS); for a path that does not exist yet it makes the nearest existing folder real and keeps the rest |

`fs.read_file(path, { lossy: true })` reads a file that is not all
valid UTF-8, and `{ encoding: "latin1" }` one in another encoding
(see [text that isn't UTF-8](#bytes--binary-data)).

A file too large to hold is read a piece at a time:

```olang no-run
let reader = unwrap(fs.chunks("big.log", 1048576))
let mut total = 0
let mut more = true
while more {
    match unwrap(fs.next_chunk(reader)) {
        () => { more = false },
        b => { total = total + len(b) },
    }
}
```

<a id="fs-trash"></a>`fs.trash(path)` moves a file or a folder to the Trash and answers
`Ok(path in the Trash)`. It is never a permanent delete: moving the item
back from there with <a id="fs-move_file"></a>`fs.move_file` puts it back.
Trashing a symbolic link moves the link and leaves what it points to.
On macOS it is the Finder's Move to Trash (NSFileManager). On Linux it
follows the freedesktop.org Trash specification, which the desktops'
file managers and `gio trash` share, so the item shows in the desktop's
Trash and is restored from there. It goes to `$XDG_DATA_HOME/Trash/files`
(`~/.local/share/Trash/files` when that is unset), and
`info/<name>.trashinfo` beside it holds its old path and the time. A
second item of the same name gets a number (`notes.2.txt`). An item on
another mount than the home trash goes to that mount's own trash,
`.Trash/$uid` or `.Trash-$uid` in its top folder, and is an `Err` when
neither can be used: it is never copied across. On other platforms
`fs.trash` is an `Err` that says so.

<a id="fs-sync"></a>`fs.sync(path)` makes what was written durable: a file's bytes, or, for
a folder, the files created, removed or renamed in it. Until then a
write may sit in the operating system's cache, where a power cut loses
it; a program that answers "saved" after `fs.sync` has kept its word.
Inside a `sim` world it is what decides what a crash keeps.

<a id="fs-file_size"></a><a id="fs-file_info"></a>`fs.file_size(path)` answers a file's bytes and `fs.file_info(path)` an
object — `{ size, is_file, is_dir, readonly, modified_ms }`: `size`, `is_file`, `is_dir`, `readonly`, and `modified_ms`
(when the file last changed, in epoch milliseconds, the clock
`time.now_ms()` reads) — both from the file's metadata, without reading
it: what a cache or a change check asks.

<a id="fs-join"></a>`fs.join(["logs", name + ".txt"])` joins segments with the platform
separator (an absolute segment restarts the path, standard join
<a id="fs-dirname"></a><a id="fs-basename"></a><a id="fs-ext"></a>semantics); `fs.dirname`/`fs.basename`/`fs.ext` decompose without
<a id="fs-walk"></a>touching the disk. `fs.walk(dir)` lists every file below a directory
(recursive, sorted);
<a id="fs-glob"></a>`fs.glob(pattern)` filters by a pattern where `*` matches within a path
segment, `?` one character, and `**` any number of segments. `fs.scan(root, opts)` lists a
checkout's files as a person sees them — every `.gitignore` respected
at every level, hidden entries and the folders named in `skip` left
out, `exts` the extensions kept — relative to `root` and sorted,
walked on worker threads (an editor lists a workspace of thousands of
files with it). `fs.search(root, query, opts)` searches those files (or
`opts.files`) for a literal or, with `regex: true`, a regular
expression — `case` and `word` as a find bar has them — in parallel,
answering `Ok` of `#{ path, line, column, end_column, text }` by path
then line (1-based, in characters, `end_column` just past the match).
With `replace` (a template) each match also
says `with`, what it becomes — a regular expression's groups expanded
(`$1`, `${name}`, `$$` a dollar) — for a replace across files to
preview and apply. An option either function does not know raises.
`fs.walk` and `fs.scan` treat a symbolic link alike: a link to a file is
listed as a file, a link to a folder is not followed, and a link that
names nothing is not listed.

| <a id="fs-scan"></a>`fs.scan` option | Meaning (default) |
|---|---|
| `skip` | folder names left out wherever they are (`[]`) |
| `exts` | the extensions kept, without the dot (every file) |
| `hidden` | `true` keeps entries whose name starts with `.` (`false`) |
| `gitignore` | `false` ignores the `.gitignore`s (`true`) |
| `limit` | at most this many files (100,000) |
| `max_depth` | folders deeper than this are not walked (no limit) |
| `within` | only these folders (relative to `root`) and all below them, by the whole walk's rules: a parent's `.gitignore`, the skipped and hidden folders on the way (what a watch's changed folders are read again with) |
| `own` | only these folders' own files, as `within` (`""` the root's) |
| `empty_dirs` | `true` answers the empty folders instead of the files: those the walk enters holding nothing it visits (a hidden or ignored entry does not count; with `max_depth`, none at the limit); `"also"` answers both from one walk, `Ok(#{ files, empty_dirs })` |

| <a id="fs-search"></a>`fs.search` option | Meaning (default) |
|---|---|
| `regex` | the query is a regular expression (`false`: a literal) |
| `case` | match case (`false`) |
| `word` | whole words only (`false`) |
| `limit` | at most this many matches (2,000) |
| `per_file` | at most this many matches a file (200) |
| `files` | search these paths (relative to `root`) instead of walking |
| `replace` | a template each match also answers as `with` |
| `skip` `exts` `hidden` `gitignore` `max_depth` `within` `own` | as `fs.scan`'s, for the walk |

`fs.watch(root, opts)` follows a folder's whole tree as it changes — a
file made in the Finder, a `git checkout`, a build's output — with the
operating system's own notices. On macOS it is FSEvents: one stream for
the tree, on a thread of its own, nothing polled. On Linux it is
inotify: a watch a folder, each folder of the tree added (ignored ones
left out) and a new one as it is made; when the system's watch limit
(the kernel's `max_user_watches`, under `/proc/sys/fs/inotify/`) is reached, the reason is said once on
standard error and the tree is read once a second instead. Other
systems read the tree once a second. It answers `Ok(Watch)`, a handle a
reader task holds. `fs.watch_next(w, opts)` waits up to `timeout_ms` for
a change, then keeps taking more while they come within `settle_ms`
(never past a second), so a burst of thousands of writes is one batch:
`Ok(#{ root, events, rescan })`, each path once as `#{ path, kind, dir }`
— `kind` is `created`, `removed` or `modified` as the disk stands when
the batch is made (a rename is its old path removed and its new one
created), `dir` whether it is a folder, `path` absolute and spelled as
`root` was. When the system dropped notices, or a batch would hold more
than `max` paths, `events` is empty and `rescan` names the folders to
read again. `Ok(())` when nothing changed in time; `Err` once closed.
<a id="fs-watch_close"></a>`fs.watch_close(w)` stops it (a `watch_next` waiting answers `Err`). A
path under a folder named in `ignore` never leaves the watching thread,
so a build writing into `target/` costs nothing downstream; `keep` lets
chosen paths under an ignored folder through (a repository's
`.git/HEAD`, `.git/index`, `.git/refs`, at any depth).

| <a id="fs-watch"></a>`fs.watch` option | Meaning (default) |
|---|---|
| `ignore` | folder names whose contents are never said, wherever they are (`[]`) |
| `keep` | paths from an ignored folder's name down said all the same: `.git/HEAD` (`[]`) |
| `latency_ms` | how long the system gathers notices before handing them over (50) |

| <a id="fs-watch_next"></a>`fs.watch_next` option | Meaning (default) |
|---|---|
| `timeout_ms` | how long to wait for the first change (1,000) |
| `settle_ms` | a burst ends after this long with nothing new (50) |
| `max` | at most this many paths a batch; past it, `rescan` the root (5,000) |

```olang no-run
let w = unwrap(fs.watch("project", { ignore: [".git", "target"], keep: [".git/HEAD"] }))
match fs.watch_next(w, { timeout_ms: 2000 }) {
    Ok(b) => if b != () => { for e in b.events { println(e.kind + " " + e.path) } },
    Err(e) => println("closed")
}
fs.watch_close(w)
```

```olang no-run
let text = unwrap(fs.read_file("data.txt"))
unwrap(fs.write_file("out.txt", str.to_upper(text)))
for source in unwrap(fs.glob("src/**/*.ol")) {
    println(source)
}
println(show(len(unwrap(fs.walk("docs")))) + " files under docs/")
```

## `meta` — the program as data (the Open AST)

`meta.parse(source)` parses olang source and hands the program back as
ordinary olang values: a list of statement maps, each tagged with a
`"kind"`, that you walk with the same `map`/`filter`/`fold`/`match` you
use on any data. Because the syntax is stable, these node shapes are a
stable public format — linters, codemods, and import extractors are
olang scripts, not compiler changes. The toolchain reads the same
format: `olang check` runs a project's own lint rules, written in olang
over these nodes, beside the type checker
([Project rules](tooling.md#project-rules)).

| Function | Result |
|---|---|
| <a id="meta-parse"></a>`meta.parse(source, options?)` | `Ok(list of node maps)` \| `Err(message)` — a syntax error is a normal `Err`, never a crash. `{ recover: true }` answers `#{ "items", "errors" }` instead: when the file does not parse whole, each top-level item is parsed on its own, so a file mid-edit keeps every item but the broken one, and each error is `#{ "kind": "error", "message", "line", "column", "at", "start", "end" }` (`line` and `column` the file's, as are the line the message names and its snippet, so a tool can show the message as it is; `at` the byte the parser stopped at, `start` and `end` the broken item's range). `#{ "byte_offset", "line_offset" }` gives an item parsed on its own (its text sliced out of a file) the spans and lines it has in the file, and its error's message the file's line |
| <a id="meta-parse_items"></a>`meta.parse_items(source)` | `[#{ "kind", "name", "start", "end", "line" }]`, one per top-level item, found by a scan rather than a parse. The byte ranges tile the file (a doc comment goes with the item under it), so an index reparses only the item an edit is in. The scan restarts at a line that opens with a declaration keyword, so a file with an unclosed bracket still shows the items after it |
| <a id="meta-rename"></a>`meta.rename(source, names)` | `Ok(text)`: `source` with each name that is a key of the map `names` renamed to its value wherever it binds or refers to a value — declarations, parameters, pattern binders, uses, template interpolations — and kept where it names something else: a field after `.`, an object's, struct literal's or named argument's key, a struct pattern's field, a type, a variant, a trait's or impl's method, an import. Comments and strings are untouched; `Err` when the source does not parse |
| <a id="meta-eval"></a>`meta.eval(source, options?)` | evaluate source; `options` bounds untrusted code — `{ max_steps: n }` (loop iterations and calls, deterministic) and `{ timeout_ms: ms }` (wall clock) — returning `Err("budget exceeded …")` instead of a hung thread. Bounded code runs on the same tiers as any other code, and each tier counts its steps |
| <a id="meta-expand"></a>`meta.expand(source)` | `Ok(text)` \| `Err(message)` — the program after macro expansion, as source: every `meta fn` removed and every `@` site replaced by what it generated (what `olang expand FILE` prints) |
| <a id="meta-encode"></a>`meta.encode(source, options?)` | `Ok(bytes)` \| `Err(message)` — the parsed program (macros expanded) as a program image: bytes the runtime loads without parsing, behind a header naming the olang version that wrote it, which is the only version that loads it. `{ hot: [names] }` names the functions the loading runtime compiles at declaration rather than at their first call. What the web SDK's `serve` hands the browser in place of the source bundle |
| <a id="meta-unresolved"></a>`meta.unresolved(source)` | `Ok(list)` of every name the program uses that nothing in it defines or imports and the language does not provide, in order of first use; `Err` when the source does not parse. How the web SDK's bundler warns of a module that uses a name it does not import, undefined in the browser as natively |
| <a id="meta-resolve"></a>`meta.resolve(source)` | `Ok([#{ "name", "start", "end", ... }])`, every name in the program in the order the scope walk meets them (a `let`'s value before its name), with what it reads: `def` (`#{ "start", "end" }` of the binding's definition; `is_def` marks the definition itself), or `builtin`, `module` or `unresolved` set to `true`; a top-level binding and its uses carry `top_level: true`. The language server's references and rename walk the same scopes, so the two agree. `Err` when it does not parse. Native only |
| <a id="meta-types"></a>`meta.types(source)` | `Ok([#{ "name", "signature", "doc", "name_start", "line", "column" }])`, each top-level declaration with the signature a hover shows for it (`fn double(x: Int) -> Int`, `let n: Int`) and its `///` doc. The language server's own code. Native only |
| <a id="meta-fingerprint"></a>`meta.fingerprint(item)` | `Ok(#{ "sig", "body" })` for one item, given as its source or its node from `meta.parse`: two 16-digit hex hashes of the node with every position left out, so moving an item, or adding lines above it, changes neither. `sig` covers the declaration without its body (a `fn`'s name, parameters, types and `share`), `body` the body (a `let`'s value); an edit inside a body leaves `sig` as it was |
| <a id="meta-tokens"></a>`meta.tokens(source, lang?)` | the source as tokens that cover it exactly — their `text`s joined are `source` — `[#{ "kind", "text", "start", "end", "line" }]`, `start` and `end` in characters, `line` from 1. `kind` is one of `keyword` `constant` (`true`, `Ok`, an ALL-CAPS name, where it is bound as where it is read) `ident` `function` (a call's or a definition's name) `type` `module` `property` `string` (a template's text pieces; a string a line) `interpolation` (`${` and its `}`) `number` `comment` `operator` `punct` `macro` (`@name`) `space`. Any text lexes, finished or not: the language server's lexer. `lang` names another language, with the same kinds and the same guarantee: `"python"` (`py`), `"rust"` (`rs`), `"js"` (`javascript`, `ts`), `"shell"` (`sh`, `bash`, `console`), `"toml"`, `"json"` or `"markdown"` (`md`); a name it does not know raises. `meta.tokens(source, { packed: true })` answers `#{ "kind", "start", "end", "kinds", "state" }` instead: three Int lists, offsets in bytes and each kind its index in `kinds`, and the lexer's `state` at the end (`"code"`, or `"string"`, `"raw"` or `"template"` when the text ends inside one). `"from"` (a byte offset) and `"state"` (the state there, as an earlier call answered it) lex from a line rather than from the start, which is what an editor relexing after an edit needs. The options map may also name `lang`; `from`, `state` and `packed` are for olang source only. Without `packed`, a lex `from` an offset answers the usual maps, offsets still counted in characters from the start of `source`. An option it does not know raises |
| <a id="meta-highlight"></a>`meta.highlight(source, lang?)` | the source as HTML for inside a `<code>`: each token but a space a `<span class="ol-KIND">`, its text escaped; `lang` as `meta.tokens` takes it. The same in the browser runtime, so a page's build and its playground colour alike |
| <a id="meta-exports"></a>`meta.exports(path)` | at expansion time, `Ok(map)` of the literal values the module the expanding file imports as `path` binds at its top level (`let`/`share let` of a number, string, list, map, or tuple literal), by name; `Err` for a path the file does not import, and at runtime |

Nodes are discriminated-union maps. Statements carry `line` and
`column`. Every statement and expression node also carries `start` and
`end`, its byte range in the source (`str.slice_bytes(source, n.start,
n.end)` is its text), and a statement that names something (`fn`, `let`,
`type`, `meta fn`) carries `name_span`, `#{start, end}` of the name.
Identifiers and calls carry their own: a call's span covers its callee
and arguments, a field access the object and the field. The parts that
are not expressions — an arm, a named argument, a map entry, a field
value, a pattern, a type — carry none; their expressions do. Expressions nest (a `call`'s `callee` and `args` are themselves
node maps; `target` is the dotted callee, like `fs.read_file`). The table
lists every `kind` and the fields a node of it has; a pattern node is
`pattern/<form>` and a type node `type/<form>` (their `kind` is `pattern`
or `type`, and the rest is in `form`). A field shown here may be absent
when the source has no such part: an `if` with no `else`, a `break` or
`return` with no value, an arm with no `guard`, an `index_assign` of a
plain list (`field` is there for `m.k[i] = v`). A parameter, a struct's
field, and a pattern's field are plain maps without a `kind`. Kinds and
fields are only ever added; `tests/tools/meta_parse_nodes_test.rs` holds this
table to what `meta.parse` produces.

<!-- meta.parse nodes -->
| Kind | Fields |
|---|---|
| `arm` | `body`, `guard`, `pattern` |
| `assert` | `value` |
| `assert_eq` | `left`, `right` |
| `assert_false` | `value` |
| `assert_ne` | `left`, `right` |
| `assert_true` | `value` |
| `assign` | `target`, `value` |
| `binop` | `left`, `op`, `right` |
| `block` | `body` |
| `bool` | `value` |
| `break` | `value` |
| `call` | `args`, `callee`, `target` |
| `continue` | — |
| `decorated_type` | `column`, `decl`, `decorators`, `line` |
| `entry` | `key`, `value` |
| `err` | `value` |
| `error` | `column`, `line`, `name` |
| `expr` | `column`, `line`, `value` |
| `field` | `field`, `object` |
| `field_value` | `name`, `value` |
| `float` | `value` |
| `fn` | `body`, `column`, `line`, `name`, `parameters`, `params`, `return_type`, `shared`, `type_params` |
| `for` | `body`, `iterable`, `var` |
| `ident` | `name` |
| `if` | `condition`, `else`, `then` |
| `impl` | `column`, `line`, `trait`, `type` |
| `index` | `index`, `object` |
| `index_assign` | `field`, `index`, `target`, `value` |
| `int` | `value` |
| `lambda` | `body`, `parameters`, `params` |
| `let` | `column`, `line`, `mutable`, `name`, `pattern`, `shared`, `type`, `value` |
| `list` | `items` |
| `loop` | `body` |
| `macro_call` | `args`, `name` |
| `map` | `entries`, `entry_count` |
| `match` | `arm_count`, `arms`, `value` |
| `meta_fn` | `body`, `column`, `line`, `name`, `parameters`, `params`, `return_type`, `shared`, `type_params` |
| `named_arg` | `name`, `value` |
| `object` | `fields` |
| `ok` | `value` |
| `par_for` | `body`, `iterable`, `var` |
| `pattern/enum` | `patterns`, `text`, `variant` |
| `pattern/err` | `inner`, `text` |
| `pattern/ident` | `name`, `text` |
| `pattern/list` | `items`, `rest`, `text` |
| `pattern/literal` | `text`, `value` |
| `pattern/ok` | `inner`, `text` |
| `pattern/or` | `alternatives`, `text` |
| `pattern/range` | `from`, `inclusive`, `text`, `to` |
| `pattern/record` | `fields`, `text` |
| `pattern/struct` | `fields`, `text`, `type` |
| `pattern/tuple` | `items`, `text` |
| `pattern/wildcard` | `text` |
| `pipeline` | `left`, `right` |
| `range` | `from`, `inclusive`, `to` |
| `return` | `value` |
| `spawn` | `value` |
| `spread` | `value` |
| `spread_literal` | `of`, `parts` |
| `str` | `value` |
| `struct` | `fields`, `type` |
| `template` | `parts` |
| `test` | `body`, `column`, `line`, `name` |
| `trait` | `column`, `line`, `name` |
| `try` | `value` |
| `tuple` | `items` |
| `type` | `column`, `definition`, `fields`, `line`, `name`, `type`, `type_params`, `variants` |
| `type/basic` | `name`, `text` |
| `type/function` | `params`, `returns`, `text` |
| `type/generic` | `args`, `base`, `text` |
| `type/list` | `element`, `text` |
| `type/literal` | `text`, `value` |
| `type/named` | `name`, `text` |
| `type/record` | `fields`, `text` |
| `type/tuple` | `text`, `types` |
| `type/union` | `text`, `types` |
| `unary` | `op`, `operand` |
| `use` | `column`, `items`, `line`, `path`, `shared` |
| `while` | `body`, `condition` |
<!-- /meta.parse nodes -->

`spread_literal` is a map or object literal with spreads (`#{ ...m, "k":
v }`): `of` is `map` or `object`, and `parts` the written runs (literal
nodes of that kind) and the spreads (`spread` nodes), in source order.
`index_assign` is `xs[i] = v` or `m.k[i] = v`.

```olang
// A dependency lister — a file's imports — in four lines over meta.parse.
let program = unwrap(meta.parse("use geometry { area }\nuse fmt\nfn f() = 1"))
for node in program |> filter((n) => n.kind == "use") {
    println(node.path + " " + show(node.items))
}
// geometry ["area"]
// fmt ["*"]
```

Every sub-expression is emitted — a `match`'s `arms`, a map's `entries`, a
struct's `fields`, a template's `parts`, and the `spawn`/`assert` interiors
are all walkable node maps — so a tool that filters the node tree cannot
silently miss a call hidden in a subtree. Patterns and type annotations
are nodes too. An arm's `pattern` (and a `let`'s) is `kind: "pattern"`
with a `form` — `ident`, `wildcard`, `literal` (`value`), `enum`
(`variant`, `patterns`), `struct` (`type`, `fields`), `record`
(`fields`), `list` (`items`, `rest`), `tuple` (`items`), `ok`/`err`
(`inner`), `range`, `or` (`alternatives`), `guarded` (`pattern`,
`guard`), `rest` — and its source as `text`. A `fn` or `lambda` carries
`parameters` (each `name`, `type`, `has_default`) beside the bare
`params` names, and a `fn` its `return_type`; a `let` its `type`. A type
node is `kind: "type"` with `text` and a `form` — `basic`/`named`
(`name`), `record` (`fields` of `name` and `type`), `list` (`element`),
`map` (`key`, `value`), `tuple`/`union` (`types`), `result` (`ok`,
`err`), `function` (`params`, `returns`), `generic` (`base`, `args`),
`literal` (`value`) — so an exhaustiveness or shape rule is an olang
program over `meta.parse`. A `type` declaration's alias `type` is such
a node (a record alias's `fields` are the shape), and a struct's
`fields` carry their `type` as text beside a `type_node`. Enough to
*analyze* a program, not to perfectly reconstruct one. See
[`examples/language/metatool`](../examples/language/metatool/main.ol) for a linter that
counts bare `unwrap()` calls per function.

Three functions serve [the macro system](macros.md) and stand on their
own: `meta.eval(source)` evaluates source text in a child interpreter
and returns `Result`. At ordinary runtime effects are allowed — the
child inherits the run's capability table, so evaluated code is judged
by the same grants, and modules resolve from the current file. Inside a
meta fn the same call runs in the pure expansion sandbox (no
filesystem, network, processes, clock, or randomness), keeping macro
expansion deterministic. It takes source text, not `meta.parse` nodes —
nodes summarize patterns and types and cannot be turned back into a
<a id="meta-lit"></a>program. `meta.lit(value)` renders a
value as source text that evaluates back to it, with strings escaped and
<a id="meta-fresh"></a>map keys in the map's order, so the literal makes the same map; and `meta.fresh(prefix)`
yields a name no program writes by hand, for generated temporaries: the
form is `prefix__m<N>`, numbered per expansion, and the expander refuses
a macro-using program that spells a name of that form, so a generated
temporary cannot collide with a hand-written binding. Inside a meta fn,
`meta.exports("lib.decl")` reads the literal top-level bindings of a
module the expanding file imports, so a macro in one file can act on a
declaration written in another.

```olang
println(to_string(unwrap(meta.eval("2 + 3"))))     // 5
println(meta.lit([1, "a"]))                        // [1, "a"]
```

`meta.tokens` is the lexical view `meta.parse` leaves out — comments,
spaces, a string's extent — for a highlighter, a formatter's helper or
an editor:

```olang
let toks = meta.tokens("let n = 1 // one")
println(map(filter(toks, (t) => t.kind != "space"), (t) => t.kind))   // ["keyword", "ident", "operator", "number", "comment"]
println(join(map(toks, (t) => t.text), "") == "let n = 1 // one")      // true
println(meta.highlight("x |> f"))
println(meta.highlight("version = \"1.0\"  # pinned", "toml"))
```

An editor or an indexer works on a file that is being changed, often
mid-edit. `meta.parse_items` finds the items without parsing, so an
edit reparses only its item. `{ recover: true }` keeps every item
that parses, with the broken one reported in place. `meta.types` gives
what a hover shows, and `meta.fingerprint` tells a moved item from a
changed one.

```olang
let src = "/// Twice x.\nfn double(x: Int) -> Int = x * 2\nfn bad( = \nlet n = double(4)\n"
let items = meta.parse_items(src)
println(map(items, (i) => i.name))                         // ["double", "bad", "n"]
let r = meta.parse(src, { recover: true })
println(map(r.items, (n) => n.name))                       // ["double", "n"]
println(`${r.errors[0].line}:${r.errors[0].column}`)       // 3:9
let types = unwrap(meta.types("/// Twice x.\nfn double(x: Int) -> Int = x * 2"))
println(types[0].signature)                                // fn double(x: Int) -> Int
println(types[0].doc)                                      // Twice x.
let before = unwrap(meta.fingerprint("fn f(x) = x + 1"))
let moved = unwrap(meta.fingerprint("\n\nfn f(x) = x + 2"))
println(`${before.sig == moved.sig} ${before.body == moved.body}`)   // true false
```

A highlighter relexes from the line an edit starts on, not from the
top. It keeps the `state` each line ended in and passes it back with
`from`. `meta.resolve` links each use to its definition.

```olang
let line1 = "let b = `one\n"
let head = meta.tokens(line1, { packed: true })
println(head.state)                                         // template
let src = line1 + "two`\nlet c = 3\n"
let rest = meta.tokens(src, { packed: true, from: str.byte_len(line1), state: head.state })
println(rest.kinds[rest.kind[0]])                           // string
println(rest.start[0])                                      // 13
println(rest.state)                                         // code
let uses = filter(unwrap(meta.resolve("let x = 1\nx + x")), (n) => !(n.is_def ?? false))
println(map(uses, (n) => n.def.start))                     // [4, 4]
```

## `runtime` — what this binary carries

The olang binary carries its own browser runtimes, which are olang
compiled for `wasm32-unknown-unknown`: the browser profile the web SDK ships and the
full one, the whole standard library, both embedded at build time from
the artifacts `cargo xtask wasm` builds. The web SDK's `serve` reads it from here, so an app has no
wasm file to build, copy, or keep in step with the binary; a program
that serves its own routes reads the same bytes.

| Function | Result |
|---|---|
| <a id="runtime-wasm"></a>`runtime.wasm()` | `Ok(#{ "bytes", "hash", "gzip", "br", "version", "profile" })` — the browser runtime's bytes, the first sixteen hex digits of their SHA-256 (the name in `/olang.<hash>.wasm` and the ETag), the gzip and brotli forms, the olang version it is, and `"browser"`. Every form and the hash are made when the binary is built and are slices of its own image: the call computes nothing, copies nothing to the heap, and may be made per request; `Err(message)` naming how to build a binary that carries one |
| `runtime.wasm("full")` | the same for the full profile, the whole standard library (`re` and RSA too), for a playground that runs any program: its gzip and brotli forms are slices of the binary; its `bytes` are the brotli form decoded, once per process, on first ask |
| <a id="runtime-features"></a>`runtime.features()` / `runtime.features(profile)` | what a runtime has: `#{ "profile", "modules", "threads", "fs", "net", "processes", "db", "gui", "dom", "jit", "needs" }` — its name, the modules a program can call there (sorted), and whether it can start threads (`spawn`, `task`, `par_map` workers), reach files, the network, processes, SQLite, windows, a page's DOM, and native code. `needs` maps each function of those modules that reaches a power the profile lacks to that power — `#{ "ods.open_csv": "fs", "gg.save": "fs", "spawn": "threads", … }` (`spawn` is the form) — and is empty natively. With no argument, this runtime; any runtime, the browser's included, also answers for `"native"`, `"browser"` and `"full"` |
| <a id="runtime-version"></a>`runtime.version()` | the olang version string |
| <a id="runtime-memory"></a>`runtime.memory()` | `#{ "heap", "program", "code", "values", "embedded", "allocated", "allocations", "tasks" }`, in bytes — where the process's memory is (below) |
| <a id="runtime-heap"></a>`runtime.heap()` | what the heap holds now by the site that allocated it, from the sampled heap profile: `#{ "sites": [#{ "function", "file", "line", "path", "scope", "bytes", "count", "allocated", "allocations", "key" }], "rate", "heap", "values", "sampled", "samples", "tasks", … }`, largest first ([What holds the heap](#what-holds-the-heap-by-site)) |
| <a id="runtime-heap_start"></a>`runtime.heap_start()` `runtime.heap_start(#{ "rate" })` | begin the heap profile: one sample per `rate` bytes allocated on average (524,288). `Ok(())`, or `Err` when it runs. `OLANG_HEAP=1` starts it with the program. Only the program itself may call it |
| <a id="runtime-heap_stop"></a>`runtime.heap_stop()` | end it and forget its samples: `Ok(())`, or `Err` when it is not running |
| <a id="runtime-heap_diff"></a>`runtime.heap_diff(before, after)` | what changed between two `runtime.heap()` snapshots, by site: `#{ "span_ms", "heap_grew", "values_grew", "code_grew", "program_grew", "sampled_grew", "allocated", "sites": [#{ "function", "file", "line", "path", "scope", "before", "after", "grew", "count_grew", "allocated", "key" }] }`, the most grown first |
| <a id="runtime-heap_write"></a>`runtime.heap_write(path)` | a snapshot written to `path` as JSON, for [`olang memory`](tooling.md#olang-memory): `Ok(path)` made absolute, or `Err` |
| <a id="runtime-collect"></a>`runtime.collect()` | `#{ "freed", "scanned", "roots", "ms" }` — frees, now, the loops through cells and shared references that nothing else holds (they are also found on their own as cells are made); `()` when another thread is collecting |
| <a id="runtime-profile_start"></a>`runtime.profile_start()` / `runtime.profile_start(interval_us)` | begin sampling this process with the profiler behind `olang profile` (every 1,000 µs by default): `Ok(())`, or `Err` when a profile is already running |
| <a id="runtime-profile_stop"></a>`runtime.profile_stop()` | end it: `Ok(#{ "interval_us", "ticks", "idle", "blocked", "samples", "rows" })`, where `rows` is `[#{ "function", "tier", "samples", "share" }]`, most first — the functions that were running when the sampler looked, the tier each ran on (`interp`, `vm`, `native`, `builtin`), and its share of the samples that landed in code. `blocked` counts thread-ticks spent parked — a receive, a sleep, a server waiting for a connection, an idle http worker — which are charged to no function. `Err` when no profile is running |
| <a id="runtime-code_layer"></a>`runtime.code_layer()` | how this application booted, when its Info.plist names a code layers folder ([Code layers](tooling.md#code-layers)): `#{ "layers", "active", "running", "tries", "max_tries", "fallback" }`, `running` the layer that runs or `()` when the bundled program does, and `fallback` why the active layer is not running (its tries used up, its signature, another runtime's payload). `()` in any other program |
| <a id="runtime-on_crash"></a>`runtime.on_crash(dir)` `runtime.on_crash(dir, #{ "max_bytes" })` | from now on, a crash leaves a report: a Rust panic that ends the process, or a fatal signal (SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP, SIGABRT), writes one JSON file, `dir/olang-crash-<pid>-<time>.json`, before the process goes, at most `max_bytes` (256 KiB; 16 KiB to 1 MiB). It holds the message and the place in olang's Rust (`location`), the thread, every thread's olang frames (`function`, `file`, `tier`, and for a panic the function's `line`), the crashing thread's native backtrace as addresses with each image's `uuid` and `load_address`, the olang version and commit, the system (`os`: its name and version), the CPU (`arch`) and the time, and never a value, the environment or the arguments. The process still ends as it would have, and stderr names the report. `Ok(dir)`, the folder made absolute. `OLANG_CRASH_DIR=dir` arms it from the start, which also records the frames of functions already running. Only the program itself may call it, not a module loaded with `runtime.load_module`. Unix only; elsewhere it answers `Err` ([Crash reports](tooling.md#crash-reports)) |
| <a id="runtime-profile_live_start"></a>`runtime.profile_live_start(dir)` `runtime.profile_live_start(dir, #{ "every_ms", "interval_us", "label" })` | a live profile of this process from now — what `olang profile --format json --live DIR` makes of a program it runs: stacks sampled by tier every `interval_us` (1,000), and a snapshot of the profile and the vital signs written to `DIR/<pid>.json` every `every_ms` (500, at least 50) in that format ([`olang profile`](tooling.md#olang-profile)), cumulative and replaced atomically. `Ok(())`, or `Err` when a profile already runs (`--profile-live`, `olang profile`, `runtime.profile_start`, an earlier call). Nothing is paid until it is called: an app that draws its own profile turns it on and off |
| <a id="runtime-profile_live_stop"></a>`runtime.profile_live_stop()` | end it: sampling stops, the final snapshot (`"done": true`) is written. `Ok(())`, or `Err` when none runs |
| <a id="runtime-build"></a>`runtime.build()` | what this binary is: `#{ "version", "commit", "branch", "dirty", "date", "profile", "target", "rustc", "features", "crates", "exe" }` — the git commit it was built from (empty outside a checkout; a `debug` or `fasttest` build keeps the commit its sources were last compiled at) and whether tracked files had changes then (`dirty`, `()` when git could not say), when its build script last ran (UTC: the last change to the sources or the lock, and in a release build to the commit), `release` or `debug`, the target triple, `rustc -V`, the Cargo features, the gui engine's and the stdlib's key crates from Cargo.lock as `[#{ "name", "version", "vendored" }]` (`vendored`: a patched copy under vendor/, accesskit_macos), and the binary's path |
| <a id="runtime-load_module"></a>`runtime.load_module(path, grant)` | the olang file at `path` loaded into this program as a module, read afresh (its folder's cached modules forgotten), everything under its folder held to `grant` — `#{ name, fs: false \| "read" \| true, fs_roots: [folders], proc: false \| true \| [programs], net, db, env }`, a key left out denied, never the host's builtins (`gui`, `tty`, loading code, the profiler). `Ok(module)`, or `Err(message)` with the grant before it kept ([Modules loaded at run time](packages.md#modules-loaded-at-run-time)) |
| <a id="runtime-unload_module"></a><a id="runtime-module_grant"></a><a id="runtime-module_permits"></a>`runtime.unload_module(path)` · `runtime.module_grant(path)` · `runtime.module_permits(path, builtin, args)` | unload a module: its grant becomes a tombstone, so its code still running (a closure kept, a thread it started) is refused every capability — "module <dir> was unloaded" — never given the host's, until a `load_module` of the folder grants it again (true when a loaded module was there); the grant as it holds (`()` when none); whether its code would be allowed `builtin(args…)` — `Ok(())` or `Err(why)`, the same gate |
| <a id="runtime-call_budget"></a>`runtime.call_budget(f, args, ms)` | `f(args…)` stopped past `ms` (on this thread only: every thread's budgets are its own) and its failure caught: `#{ ok, value, error, frames, over, us }`. A wait inside it (`chan.recv`, `chan.ask`, `chan.recv_timeout`, a full `chan.send`, `time.sleep`) ends when the time runs out, and so does an `os.exec` it is running |
| <a id="runtime-last_error"></a>`runtime.last_error()` | the error a boundary on this thread caught last (`attempt`, `call_budget`, `load_module`) with its frames, `#{ message, frames: [#{ path, line, function }] }`, innermost first (a function whose body is one expression is placed at its declaration's line, a lambda whose body is one expression at the line the lambda starts on); `()` when none |
| <a id="runtime-shape"></a>`runtime.shape(value)` | a value's shape as text — kind, a map's sorted keys with theirs, a list's first item's — what a host compares to keep a reloaded module's state |
| <a id="runtime-bind"></a>`runtime.bind(node, value)` | a control a host binds (what `ui.slider` and its kin answer): `value` with no host; in a notebook's kernel the value the editor set for the evaluating cell's control while it still fits. Also in the browser build, where `runtime` has this, `preset` and `features` |
| <a id="runtime-preset"></a>`runtime.preset(value, name)` | the next control the program binds with no host answers `value`, held to the control's kind and range or options (an error naming `name` when it does not fit): what `olang run x.olmd --param region=west` sets for a notebook's control cell |

```olang no-run
let rt = unwrap(runtime.wasm())
fn wasm(req, params) = {
    status: 200, body: rt.br,
    headers: #{ "Content-Type": "application/wasm", "Content-Encoding": "br",
                "ETag": "\"" + rt.hash + "\"" }
}
```

Whether a program runs in the browser is a check over its tokens and a
profile's features:

```olang
let browser = runtime.features("browser")
fn runs_in(feat, src) = {
    let toks = filter(meta.tokens(src), (t) => t.kind != "space")
    let modules = map(filter(toks, (t) => t.kind == "module"), (t) => t.text)
    // `m.f` for each module token followed by `.` and a name, and `spawn`
    let calls = map(filter(range(len(toks)), (i) => toks[i].kind == "module" && i + 2 < len(toks) && toks[i + 1].text == "."), (i) => toks[i].text + "." + toks[i + 2].text)
    let reached = calls + map(filter(toks, (t) => t.kind == "keyword" && t.text == "spawn"), (t) => t.text)
    all(modules, (m) => contains(feat.modules, m)) && !any(reached, (c) => map_has_key(feat.needs, c))
}
println(runs_in(browser, "println(str.to_upper(\"hi\"))"))   // true
println(runs_in(browser, "re.find(\"a\", \"abc\")"))     // false
println(runs_in(runtime.features("full"), "re.find(\"a\", \"abc\")"))   // true
println(runs_in(browser, "ods.open_csv(\"big.csv\")"))     // false: it needs files
println(runs_in(browser, "let h = spawn { 1 }"))           // false: it needs threads
```

`runtime.memory()` answers from a counting layer over the system
allocator, so the figures are exact and the call is cheap enough for a
`/profile` route:

| Key | Meaning |
|---|---|
| `heap` | bytes allocated and not yet freed, across every thread |
| `program` | the share the loaded program holds: the heap's growth measured across parsing the entry file and across each outermost `use` with everything it loads |
| `code` | the share the runtime's own code holds once the program runs, measured the same way across that work: functions compiled to bytecode and to machine code, function bodies built the first time they are called, and the interpreters the compiled tiers keep to run builtins. Code the tier lets go of again (a dead closure's) comes back off |
| `values` | `heap - program - code`: what the running program holds — its values, tables and buffers, and the engines it drives (a window's surfaces and text, a database connection) — plus the runtime's fixed tables made at start, a few MB |
| `embedded` | the browser runtime and its compressed forms in the binary's image — file-backed pages, not heap |
| `allocated`, `allocations` | the bytes asked for and the allocations made since the process began, every thread's (a resize counts as one allocation of its new size): exact, counted in every build. Two readings apart give the rate |
| `tasks` | `[#{ "name", "bytes", "held", "allocated", "allocations" }]`, largest `bytes` first: each live spawned task (`olang-spawn-N`) and http worker (`olang-http-N`). `bytes` is what that thread allocated less what it freed itself; `held` what its allocations still hold, wherever they are freed, from the heap profile's samples (`()` until it has run); `allocated` and `allocations` what it has asked for |

`bytes` is attributed by the thread that made each call, allocation and
free alike, so a value a task builds and another thread frees stays on
the task: a task that hands its results on only grows (a pool's loop
read 2.5 GB in a 1.2 GB process). That is the right figure for "how much
has this thread churned", the wrong one for "what does it hold". `held`
answers the second: each sampled allocation is charged to the task that
made it and taken off when it is freed, by whichever thread. When a task
ends its `bytes` fold into the rest of the heap. Resident
memory as the operating system reports it is larger than `heap` — it
includes the binary's image, thread stacks, and pages the allocator has
freed but not yet returned.

```olang no-run
let m = runtime.memory()
let mb = (key) => to_string(m[key] / 1048576) + " MB"
println("program " + mb("program") + ", code " + mb("code") + ", values " + mb("values"))
```

### What holds the heap, by site

`runtime.memory()` says how much is held and whose it is; the heap
profile says where it was allocated. While it runs, each allocation is
sampled with a chance proportional to its size, about one sample per
`rate` bytes allocated (512 KiB by default), and each sample remembers
its **site**: the innermost olang function that made it (`function`,
its `file` and declaration `line`), the innermost frames (`path`,
innermost first, a builtin such as `map` among them), and its `scope`
— `values` (the running program's), `program` (loading it) or `code`
(the runtime compiling it), the split `runtime.memory()` makes. A
sampled block that is freed, by any thread, comes off its site.

| Site key | Meaning |
|---|---|
| `bytes`, `count` | the live bytes and blocks the site's samples stand for |
| `allocated`, `allocations` | the bytes and blocks allocated there since sampling began, freed or not: the rate, beside what is kept |
| `key` | what names the site across snapshots of one program (`scope\|file\|path`) |

The figures are estimates: a block of `s` bytes is sampled with
probability `1 - exp(-s / rate)` and stands for `s / p` bytes, so a
site's estimate is unbiased and its error shrinks as it grows. A site
of 8 MB is about sixteen samples at the default rate, within a quarter
of its size more often than not, and a site under the rate may not be
seen at all. That is the right trade for the question it answers, what
holds hundreds of megabytes; `rate` smaller sees more and costs more.
Only what was allocated after sampling began is seen, so for a whole
day start it with the program: `OLANG_HEAP=1` (or a rate, `OLANG_HEAP=64k`).
A snapshot's `sampled` is what its live samples stand for, beside the
exact `heap`.

What grew between two moments is the diff of two snapshots, the most
grown site first:

```olang
runtime.heap_start(#{ "rate": 65536 })
let cache = cell(#{})
fn remember(i) = cell.set(cache, map_set(cell.take(cache), "k" + to_string(i), [i, "v" + to_string(i)]))
let before = runtime.heap()
for i in 0..20000 { remember(i) }
let d = runtime.heap_diff(before, runtime.heap())
println(first(d.sites).function)                 // remember
```

A program that runs all day need not change to be asked: with
`OLANG_HEAP=1` and `OLANG_HEAP_DIR=dir` a snapshot is written to
`dir/heap-<pid>-<unix ms>.json` every `OLANG_HEAP_EVERY` seconds (300),
and `olang memory diff dir` names what grew from the first to the newest
([`olang memory`](tooling.md#olang-memory)).

**Cost.** Off, an allocation pays one relaxed load more and a free
nothing. On, an allocation pays a thread-local subtraction and a free one
cache-line read of the table of sampled blocks; a sample (one per
`rate` bytes) takes a few microseconds. The profile records olang frames
while it runs, which is the profiler's shadow stack. Measured costs are in
[`olang memory`](tooling.md#olang-memory).

A binary built without the artifact (a fresh checkout's `cargo build`
before `cargo xtask wasm`, or a `cargo install` from crates.io) answers
`Err`; `serve` then serves the shell and answers the runtime's URLs
with a 503 that says what to build.

## `caps` — what this code was granted

A program run under a capability grant (an `olang.toml`'s
`[capabilities]`, a dependency's attenuation, or `--deny`) can ask what
it holds before making a call the gate would stop. The answer is the
**caller's** grant: code in an attenuated dependency hears what that
dependency was given. None of the three functions is itself gated
([Packages and dependencies](packages.md#asking-what-you-were-granted)).

| Function | Description |
|---|---|
| <a id="caps-allowed"></a>`caps.allowed(name)` | whether the capability is held: `"fs"` (at read level or above), `"net"`, `"proc"`, `"db"`, `"env"`; another name raises |
| <a id="caps-level"></a>`caps.level(name)` | the grant's own word for it, as a manifest writes it: `false`, `"read"` or `true` for `"fs"`; `false` or `true` for the others |
| <a id="caps-granted"></a>`caps.granted()` | the whole grant as a map, in the same words: `fs` `false`, `"read"` or `true`, the others a Bool |

```olang
let plan = if caps.allowed("fs") => "cache to disk" else => "in memory"
println(caps.level("net"))
println(typeof(caps.granted().fs))
```

## `os` — operating system

`os` is the program's view of the machine it runs on: its arguments,
the environment, directories, standard input, and running other
programs. Together with `fs` it is what makes olang a practical
scripting language: the
[task CLI](../examples/) and the examples harness are built on little
else.

| Group | Functions |
|---|---|
| <a id="os-pid"></a><a id="os-exe_path"></a><a id="os-exit"></a>Process | `args` `exit(code)` `pid` `exe_path` `exec(argv)` |
| <a id="os-set_env"></a><a id="os-remove_env"></a><a id="os-is_tty"></a><a id="os-stdin_is_tty"></a><a id="os-color_enabled"></a><a id="os-flush"></a>Terminal | `is_tty()` — is stdout a terminal? (`Bool`); `stdin_is_tty()` — is stdin? (`Bool`: `false` reading a pipe or a file); `color_enabled()` — will ANSI styling render? (`CLICOLOR_FORCE` set, or a terminal with `NO_COLOR` unset; decided once, re-decided after the program's own `set_env`/`remove_env`); `flush()` — flush buffered stdout, for progress bars |
| <a id="os-stdin"></a><a id="os-stdin_lines"></a><a id="os-read_line"></a>Input | `read_line()` — one line from stdin as `Ok(line)`, `Err("eof")` at end; `stdin()` — everything to end-of-file as one string; `stdin_lines()` — everything as a list of lines, endings stripped. The stdin pair is what makes olang pipe-friendly: `cat access.log \| olang analyze.ol` |
| <a id="os-get_env"></a><a id="os-env"></a><a id="os-list_env"></a><a id="os-has_env"></a>Environment | `get_env` (`Err` when unset) `env` (the value or `()`) `set_env` `remove_env` `has_env`; `list_env()` — every variable as a map, `#{ "PATH": "…", … }` |
| <a id="os-cwd"></a><a id="os-chdir"></a><a id="os-home_dir"></a><a id="os-temp_dir"></a>Directories | `cwd` `chdir` `home_dir` `temp_dir` |
| <a id="os-hostname"></a><a id="os-username"></a><a id="os-os_type"></a><a id="os-arch"></a><a id="os-family"></a><a id="os-path_separator"></a>System | `hostname` `username` `os_type` `arch` `family` `path_separator` |
| <a id="os-interrupted"></a><a id="os-reset_interrupt"></a>Signals | `on_interrupt()` — trap Ctrl-C (SIGINT) instead of terminating (`Result`: installing the handler can fail); `interrupted()` — has it been pressed? (`Bool`); `reset_interrupt()` — clear the flag; `on_shutdown(handler)` — run `handler("shutdown")` on SIGINT or SIGTERM (below) |

<a id="os-exec"></a>`os.exec(argv)` runs an external program to completion — `argv` is
the program and its arguments as one list, `["git", "status"]`, as
`proc.spawn` and `pty.spawn` take it — and returns
`Ok({ code, signal, stdout, stderr, timed_out })` — or `Err` if it could not be
launched at all (the program was not found, or `cwd` names no
directory: the error says which). An optional second argument configures
the child: `#{ "cwd": dir, "stdin": text, "env": #{ name: value },
"clear_env": true, "timeout_ms": n, "bytes": true }` (any subset; in
`env` a name given `()` is removed from the child's environment, and
`clear_env` starts it with none but `env`'s — as `pty.spawn`,
`proc.spawn` and `proc.pipeline` read them). With `timeout_ms` the program runs in a
process group of its own; if it has not exited and closed its output
within `n` ms, the whole group is killed — a shell and everything it
started — and the answer is `Ok` with `timed_out: true`, `code: ()`, and
the output read before the kill. `code` is the exit code when the
program exited by itself, `()` when it did not (a timeout, or a signal:
`signal` names it, `()` otherwise). (Being in its own group, it does not
receive the terminal's Ctrl-C itself. If a Ctrl-C, SIGTERM or SIGHUP
ends olang, olang kills the group on its way out; a program that traps
the signal decides for itself.) Without `timeout_ms` the run is
unbounded and `timed_out` is `false`. `stdout` and `stderr` are text,
any bytes in them that are not UTF-8 replaced by U+FFFD; with `"bytes":
true` among the options they are `Bytes`, exactly as the program wrote
them.
<a id="os-args"></a>`os.args()` is the program's argv (`[script, arg1, ...]`).

Most of `os` cannot fail, and returns its value directly: `args`, `arch`,
`os_type`, `family`, `pid`, `path_separator`, `temp_dir`, `username`,
`is_tty`, `stdin_is_tty`, `color_enabled`, `flush`, `has_env`, `list_env`, `set_env`, `remove_env`,
`interrupted`, and `reset_interrupt`. The ones that return `Result` can
genuinely fail:
`get_env` (the variable may be absent), `cwd`, `chdir`, `home_dir`,
`hostname`, `exe_path`, `exec`, `read_line`, `stdin`, `stdin_lines`, and
`on_interrupt`.

```olang no-run
let args = os.args()
let target = if len(args) > 1 => args[1] else => "."

let r = unwrap(os.exec(["git", "status", "--short"], { cwd: target }))
if r.code == 0 => print(r.stdout)
else => println("git failed: " + r.stderr)
```

A server that should finish its work when told to stop registers a
<a id="os-on_shutdown"></a>shutdown handler: `os.on_shutdown(handler)` runs `handler("shutdown")`
on SIGINT or SIGTERM, on its own thread against a thread-safe copy of
the program, and `http.shutdown()` from inside it asks every running
`http.serve` to drain — no new connections, in-flight requests finish,
workers exit, `serve` returns `Ok`. A `kill` is then a request, not an
interruption.

A handler that must wait — a long poll, a job whose answer arrives on a
channel — need not hold its worker while it does. `http.defer()` inside
a handler answers a ticket; the handler returns that ticket, the worker
moves to the next connection, and the parked connection costs a socket.
`http.respond(ticket, response)` completes it from wherever the answer
turns up — a spawned task, a channel service, a later request on
another worker — with any value a handler could have returned; it is
`Ok(())`, or `Err` when nothing holds the ticket (answered already) or
the client hung up while it waited. The connection closes after the deferred answer.

```olang no-run
fn handle(req) = if req.path == "/wait" => {
    let ticket = http.defer()
    spawn { let answer = chan.recv(updates); http.respond(ticket, http.response(200, show(answer))) }
    ticket
} else => "quick"
```

<a id="os-on_interrupt"></a>For a long-running loop or server, `os.on_interrupt()` traps Ctrl-C so it
sets a flag instead of killing the process; poll it to shut down cleanly:

```olang no-run
unwrap(os.on_interrupt())
while os.interrupted() == false {
    serve_one_request()
}
println("draining and exiting")
```

## `proc` — child processes and pipelines

Where `os.exec` runs a command to completion and hands back its whole
output, `proc` keeps the child *live*: feed its stdin, read its stdout a
line at a time, wait for its exit code, or kill it. It is the primitive
for streaming filters and long-running tools. Handles are `Process`
values into a process-wide registry (the same pattern as `chan`); stdout
and stderr are drained on background threads, so a chatty child never
deadlocks against a caller reading only one stream. Native-only.

| Group | Functions |
|---|---|
| <a id="proc-spawn"></a><a id="proc-read_line"></a><a id="proc-read_all"></a><a id="proc-stderr"></a>Spawn | `spawn(argv)` / `spawn(argv, #{ cwd, env, clear_env, group, framing, bytes })` → `Ok(Process)` (`argv` the program and its arguments as one list, as `pty.spawn` and a pipeline stage take them; an `env` name given `()` is removed); a `cwd` that names no directory is an `Err` saying so. Output is text, bytes that are not UTF-8 read as U+FFFD; `bytes: true` makes `read_all` and `stderr` answer `Bytes` as written (and `read_line`, which reads text, raise) |
| <a id="proc-write"></a><a id="proc-write_line"></a><a id="proc-write_frame"></a><a id="proc-close_stdin"></a>Input | `write(p, s)` · `write_line(p, s)` · `write_frame(p, s)` (one `Content-Length`-framed message) · `close_stdin(p)` (signals EOF) |
| Output | `read_line(p)` → `Ok(line)` \| `Err("eof")`; `read_all(p)` → the rest of stdout; `stderr(p)` → all stderr (complete after exit) |
| <a id="proc-wait"></a><a id="proc-pid"></a>Lifecycle | `wait(p)` → `Ok({ code, signal })` (the exit code and `()`, or `()` and the signal that ended it) · `kill(p)` (SIGKILL) / `kill(p, signal)` (`"TERM"`, `"INT"`, `"HUP"`, …, or a number: a process asked to end) / `kill(p, #{ tree: true, signal })` · `pid(p)` |
| Pipeline | `pipeline(stages)` / `pipeline(stages, #{ cwd, env, clear_env, stdin, bytes })` — `bytes: true` answers `stdout` and `stderr` as `Bytes` |

```olang no-run
// Stream a filter: feed lines in, read matches back out.
let p = unwrap(proc.spawn(["grep", "olang"]))
proc.write_line(p, "olang rules")
proc.write_line(p, "nope")
proc.close_stdin(p)
println(unwrap(proc.read_line(p)))     // "olang rules"
println(show(unwrap(proc.wait(p)).code))
```

A child that speaks the language server protocol frames its messages by
`Content-Length` headers, not lines (a message's body ends with no line
break). Spawn it with `{ framing: "content-length" }` and each
`read_line` is one whole message body; `write_frame` sends one framed.

```olang no-run
let p = unwrap(proc.spawn(["olang", "lsp"], { framing: "content-length" }))
unwrap(proc.write_frame(p, unwrap(json.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: #{} }))))
println(unwrap(proc.read_line(p)))     // the initialize result, whole
```

<a id="proc-kill"></a>`proc.kill(p)` ends the child alone (SIGKILL); a shell's children
outlive it. To end everything a child started, spawn it with
`{ group: true }` — it leads a process group of its own — and kill
it with `proc.kill(p, { tree: true })`, which kills the whole group
(`taskkill /T` on Windows). A tree kill of a child spawned without
`group` is an `Err`. A grouped child does not receive the terminal's
Ctrl-C. A program that traps Ctrl-C (`os.on_interrupt`,
`os.on_shutdown`) keeps it running, and that is the point of `group`;
a Ctrl-C, SIGTERM or SIGHUP that ends olang kills the group too, so it
never runs on with nobody waiting for it.

```olang no-run
let p = unwrap(proc.spawn(["sh", "-c", "make test"], { group: true }))
// … the deadline passes …
unwrap(proc.kill(p, { tree: true }))   // make, and everything it ran
```

<a id="proc-pipeline"></a>`proc.pipeline` chains commands the way the shell's `a | b | c` does —
each stage is a list `[program, ...args]`, and each one's stdout is wired
to the next one's stdin. It returns `Ok({ code, stdout, stderr, codes })`:
the last stage's stdout, all stderr concatenated, the final exit code, and
the per-stage codes list (a stage ended by a signal has `()`). `opts.stdin` feeds the first stage.

```olang no-run
let r = unwrap(proc.pipeline([
    ["printf", "one\ntwo\nfour\n"],
    ["grep", "o"],
    ["wc", "-l"]
]))
println(str.trim(r.stdout))    // "3"
println(show(r.codes))         // [0, 0, 0]
```

The [`watch` example](../examples/tools/watch/) puts the module together:
it streams a command's output, runs pipelines, and shuts down cleanly on
Ctrl-C.

## `pty` — a child on a pseudo-terminal

Where `proc` pipes a child's stdin and stdout, `pty` gives it a terminal
of its own: the child leads a new session with the pty's slave as its
controlling terminal (job control, `^C`, window sizes and full-screen
programs work), and the program holds the master side. It is what a terminal
emulator runs a shell in. macOS and Linux (an `Err`
elsewhere: `pty.available()`); capability-gated as `proc`.

| Function | Description |
|---|---|
| <a id="pty-spawn"></a>`pty.spawn(argv, opts?)` | start `argv[0]` → `Ok(Pty)`. `opts`: `cwd`, `env` (a map: a String sets a variable, `()` removes one), `clear_env`, `rows`, `cols` (24 × 80). The child's signals are at their defaults (SIGPIPE too) |
| <a id="pty-read"></a>`pty.read(p, opts?)` | what it wrote → `Ok(Bytes)`, `Ok(())` when nothing came within `timeout_ms` (1000), `Err("eof")` once its side closed. Having read something it reads on while more arrives within `settle_ms` (2), up to `max` bytes (1 MiB): a burst is one value. For a reader task of its own |
| <a id="pty-write"></a>`pty.write(p, data)` | a String or Bytes (the keys typed), queued for a writer thread (a large paste never blocks) |
| <a id="pty-resize"></a>`pty.resize(p, rows, cols)` | TIOCSWINSZ: the foreground job hears SIGWINCH |
| <a id="pty-kill"></a>`pty.kill(p, sig?)` | `"HUP"` (the default), `"INT"`, `"TERM"`, `"KILL"`, `"QUIT"`, `"CONT"`, `"STOP"` or a number, to the shell's process group and the foreground job's |
| <a id="pty-wait"></a>`pty.wait(p, ms?)` / `pty.wait(p, #{ timeout_ms })` | `Ok({ code, signal })` once it ended (waiting up to `ms`, 0), `Ok(())` while it runs |
| <a id="pty-foreground"></a>`pty.foreground(p)` | the terminal's foreground job `{ pid, name, shell }` (`shell` while the shell is at its prompt), or `()` once it ended — ask before closing a terminal a program runs in |
| <a id="pty-cwd"></a>`pty.cwd(p)` | the foreground job's working directory (the shell's at its prompt), or `()` |
| <a id="pty-pid"></a><a id="pty-shell"></a><a id="pty-available"></a>`pty.pid(p)` · `pty.shell()` · `pty.available()` | the child's pid; the user's login shell (`$SHELL`, the user database's, `/bin/zsh`); whether ptys exist here |
| <a id="pty-close"></a>`pty.close(p)` | hang up: SIGHUP to its groups, what it writes as it ends read and dropped, the child reaped (SIGKILL after 500 ms), the master closed. At once; the handle is gone |

A terminal that closes waits for what it wrote to be read (macOS): keep
reading until `eof`, then `wait`.

```olang no-run
let p = unwrap(pty.spawn([pty.shell(), "-l"], { cwd: "/tmp", rows: 30, cols: 100, env: #{ "TERM": "xterm-256color" } }))
unwrap(pty.write(p, "ls\r"))
match pty.read(p, { timeout_ms: 500 }) { Ok(b) => println(b), Err(e) => println(e) }
pty.close(p)
```

## `vt` — a terminal's screen

`vt` is the core of a terminal emulator. It reads what a program writes
to a terminal (xterm's escape sequences) into a grid of cells with a
scrollback, and draws that grid as canvas operations. It is written in
Rust, so a megabyte of output costs milliseconds. Screens are `Screen` handles into a registry: one may
be fed on a reader's thread and drawn on the window's.

It reads UTF-8 (wide characters take two cells, combining marks join the
cell before; a sequence split across feeds is kept), C0 controls, ESC
(save/restore the cursor, index, reverse index, next line, reset, the
keypad's modes, character sets with DEC line drawing), CSI (cursor
movement, erase in display and line, insert/delete characters and lines,
scroll up/down, scroll regions, tab stops, repeat; SGR with 16, 256 and
true colours, bold, dim, italic, underline, inverse, hidden,
strikethrough; modes: insert, newline, application cursor keys, origin,
autowrap, the cursor shown, the alternate screen 47/1047/1049, bracketed
paste 2004, mouse reporting 1000/1002/1003 and the SGR encoding 1006,
focus events 1004; the cursor's style; device status, attributes and a
mode's state answered), OSC (0 and 2 a title, 7 the working directory,
8 hyperlinks, 10 and 11 the colours asked) and DCS/SOS/PM/APC read and
ignored. Lines are numbered from the first ever kept, so a selection
stays on its text while the scrollback (10,000 lines) moves; a resize
rewraps the main screen.

| Function | Description |
|---|---|
| <a id="vt-new"></a>`vt.new(rows, cols, opts?)` | a screen. `opts`: `scrollback`, `fg`, `bg` (what OSC 10/11 answer) |
| <a id="vt-feed"></a>`vt.feed(t, data)` | read a String or Bytes → what the terminal answers the program (a cursor report), often `""` |
| <a id="vt-resize"></a><a id="vt-clear"></a><a id="vt-reset"></a>`vt.resize(t, rows, cols)` · `vt.clear(t)` · `vt.reset(t)` | the size (rewrapped); ⌘K's clear (the cursor's line kept as the first); RIS |
| <a id="vt-info"></a>`vt.info(t)` | `{ rows, cols, title, cwd, alt, cursor (line, col), cursor_row, cursor_visible, cursor_style, cursor_blink, app_cursor, app_keypad, bracketed_paste, mouse, mouse_sgr, focus_events, bell, rev, first, screen, last }` |
| <a id="vt-claim"></a>`vt.claim(t)` | true once after each `vt.info`: a reader says "changed" once until the window looks (a burst is a frame) |
| <a id="vt-render"></a>`vt.render(t, opts)` | canvas operations: backgrounds, text runs (bold, italic), underlines, strikes, the cursor (block, bar, underline; hollow; the input method's text). `opts`: `cell_w`, `cell_h`, `size`, `font`, `pad_x`, `pad_y`, `text_dy`, `rows`, `top`, `palette` (16), `fg`, `bg`, `cursor_color`, `cursor_text`, `selection_color`, `find_color`, `find_current_color`, `link_color`, `selection` `(l0, c0, l1, c1)`, `matches` and `match`, `hover`, `cursor`, `hollow`, `cursor_style`, `preedit` |
| <a id="vt-text"></a><a id="vt-line"></a><a id="vt-word_at"></a><a id="vt-link_at"></a><a id="vt-find"></a>`vt.text(t, l0, c0, l1, c1)` · `vt.line(t, l)` · `vt.word_at(t, l, c)` · `vt.link_at(t, l, c)` · `vt.find(t, q, opts?)` | a selection's text; a line's text and each character's column; a double click's word; an OSC 8 link; every match `(line, col, cells)` — a line that wrapped read as one (a match's `cells` may run onto the next row), the newest 2,000 |
| <a id="vt-set_colors"></a><a id="vt-free"></a>`vt.set_colors(t, #{ fg, bg })` · `vt.free(t)` | replace the colours OSC 10/11 answer, as `vt.new`'s `fg` and `bg` set them; release the screen (a later call on it does nothing) |

## `cli` — command-line argument parsing

`use cli` — an embedded olang package — turns a command-line
program's argument surface into a **declarative spec** and does the
parsing for you: typed flags, positional arguments, subcommands,
`--help`, and precise error messages, in the spirit of what `argparse`
or `clap` provide. A spec is a plain map; `cli.parse(spec, argv)`
returns `Ok(values)` — a map holding every flag and argument by name,
plus a boolean `help` — or `Err(message)`. `cli.help(spec)` renders
the usage text, and `cli.args()` is `os.args()` with the program path
already dropped.

| Function | Description |
|---|---|
| <a id="cli-parse"></a>`cli.parse(spec, argv)` | parse an argv list; `Ok(values)` or `Err(diagnostic)` |
| <a id="cli-help"></a>`cli.help(spec)` | the usage/help text as a string |
| <a id="cli-args"></a>`cli.args()` | the program's own arguments (program path removed) |

A spec's `flags` each carry a `name` (the long form and result key), an
optional `short`, a `type` (`"bool"`, `"int"`, `"float"`, or the
default `"string"`), an optional `default`, `required`, `env` (an
environment-variable fallback), and `help`. `args` are positional, in
order, each with `name`, `required`, `default`, and `help`. A spec with
`commands` becomes a subcommand dispatcher — the first token selects the
command, and the result carries `command`. Flags accept both
`--count 3` and `--count=3` (and `-n 3` / `-n=3`); `-h`/`--help`
short-circuits with `help` set true.

```olang no-run
use cli
let spec = {
    name: "greet", about: "Greet someone",
    flags: [
        { name: "loud", short: "l", type: "bool", help: "SHOUT it" },
        { name: "count", short: "n", type: "int", default: 1,
           help: "repeat N times" }
    ],
    args: [ { name: "who", required: true, help: "who to greet" } ]
}
match cli.parse(spec, cli.args()) {
    Err(e) => { println("greet: " + e); os.exit(2) },
    Ok(a) => if a.help => println(cli.help(spec))
        else => {
            let line = a.who
            let shout = if a.loud => str.to_upper(line) else => line
            for i in range(0, a.count) { println("Hello, " + shout + "!") }
        }
}
```

[`examples/tools/taskcli`](../examples/tools/taskcli/) is the worked example — a
small task tracker whose entire command surface (`list`, `open`,
`stats`, `add --priority`) is one `cli` spec; `--help` and the exit
codes come from the package.

## `term` — the terminal toolkit

`use term`, an embedded olang package, does for the terminal what
`plot`/`viz` do for the browser: color and text styling, aligned tables
and rules, progress bars, and interactive prompts. Styling is emitted
**only when it will render** (standard output is a TTY and `NO_COLOR`
is unset) or when `CLICOLOR_FORCE` is set, the convention that also
makes styled output testable through a pipe. The decision is made once
and made again after the program's own `os.set_env`/`os.remove_env`, so
a program's output is colored on a terminal and plain in a pipe or file
with no extra logic.

| Group | Functions |
|---|---|
| <a id="term-black"></a><a id="term-green"></a><a id="term-yellow"></a><a id="term-blue"></a><a id="term-magenta"></a><a id="term-cyan"></a><a id="term-white"></a><a id="term-gray"></a>Color | `red` `green` `yellow` `blue` `magenta` `cyan` `white` `black` `gray` — each wraps a string |
| <a id="term-bold"></a><a id="term-dim"></a><a id="term-italic"></a><a id="term-underline"></a>Attributes | `bold` `dim` `italic` `underline` |
| <a id="term-color"></a><a id="term-style"></a>General | `style(s, opts)` — `opts` is `{ fg: ..., bg: ..., bold: ..., dim: ..., italic: ..., underline: ... }`; `color()` — is styling active (a TTY without `NO_COLOR`, or `CLICOLOR_FORCE`; decided once, re-decided after the program's own `os.set_env`/`os.remove_env`) |
| <a id="term-rule"></a>Structure | `rule(width)` — a horizontal line; `table(headers, rows)` — columns aligned to their widest plain cell, header bold |
| <a id="term-red"></a><a id="term-visible_len"></a>Measure | `visible_len(s)` — the width of `s` on screen, its styling escapes not counted (`visible_len(term.red("hi"))` is 2) |
| <a id="term-bar"></a>Progress | `bar(fraction, width)` — a `[████░░░░]  50%` bar string; print it with a leading `\r` and `os.flush()` to redraw in place |
| <a id="term-prompt"></a><a id="term-confirm"></a><a id="term-select"></a>Input | `prompt(question)` — a line from stdin; `confirm(question)` — yes/no → bool; `select(question, options)` — a numbered menu → `Ok(chosen)` \| `Err` |

Because color falls back to plain automatically, the same program is
correct piped or interactive:

```olang no-run
use term
println(term.green("✓") + " built " + term.bold("olang") + " in " + term.cyan("1.2s"))
println(term.table(["name", "commits"], [["ada", "128"], ["evelyn", "12"]]))

// A download loop redrawing one line in place:
for i in range(0, 21) {
    print("\r" + term.bar(i / 20.0, 24))
    os.flush()
    time.sleep(30)
}
println("")

if term.confirm("deploy now?") => run_deploy()
```

The [`taskcli` example](../examples/tools/taskcli/) uses it for a colored
<a id="term-table"></a>summary and a `term.table` breakdown — both of which print plain when
its output is piped (which is why the examples harness still sees clean
text).

## `ui`, `viz` and `dash` — views, charts and dashboards

Three embedded packages, each imported with `use`, that build HTML and
SVG as strings: pure functions, testable natively, mounted in a page
with `dom` ([olang in the browser](wasm.md)).

| Function | Description |
|---|---|
| <a id="ui-h"></a>`ui.h(tag, attrs, children)` | a node: a map of `tag`, `attrs` and `children` (a String child is a text node) |
| <a id="ui-hk"></a>`ui.hk(key, tag, attrs, children)` | a node with a reconciliation key |
| <a id="ui-esc"></a>`ui.esc(s)` | `s` (a non-String is first written with `to_string`) with `&`, `<`, `>` and `"` escaped for HTML |
| <a id="ui-html"></a>`ui.html(node)` | a tree rendered to an HTML string, its text escaped |
| <a id="ui-render"></a>`ui.render(el, children)` | a keyed list mounted in `el`, diffed against what it rendered last ([wasm.md](wasm.md)) |
| <a id="ui-control"></a>`ui.control(kind, value, spec)` | a control as a node: `html` renders a real HTML control (`input` range, date, text or checkbox; a `select` and its options; a brush's `div`), and the node says its `control` kind and its `spec` (`min`, `max`, `step`, `options`, `chart`) |
| <a id="ui-slider"></a>`ui.slider(value, min, max, step = ())` | a number in [min, max] a host binds (an Int slider when the value and the bounds are Ints) |
| <a id="ui-select"></a>`ui.select(value, options)` | one of `options` a host binds |
| <a id="ui-date"></a><a id="ui-text"></a><a id="ui-toggle"></a>`ui.date(value)` · `ui.text(value)` · `ui.toggle(value)` | a `"YYYY-MM-DD"` String, a String, a Bool a host binds |
| <a id="ui-brush"></a>`ui.brush(chart, value = ())` | a range of a chart's x a host binds: `()` for none, or `[x0, x1]` (Floats); `chart` a `plot` chart's SVG or a [`gg`](#gg--a-grammar-of-graphics) plot (the range along the dragged panel's horizontal axis, in data units: a log10, sqrt or reversed scale undone) |
| <a id="viz-check"></a>`viz.check(spec)` | `Ok(spec)` when a chart spec will render, or `Err` naming an unknown key or the absence of points to draw |
| <a id="viz-chart"></a>`viz.chart(spec)` | a spec compiled to SVG text ([the `viz` grammar](ods.md#the-viz-grammar)) |
| <a id="viz-draw"></a>`viz.draw(canvas, spec)` | the same spec drawn on a canvas, in the browser |
| <a id="viz-tooltip"></a><a id="viz-on_mark"></a><a id="viz-brush"></a>`viz.tooltip(el)` / `viz.on_mark(el, event, handler)` / `viz.brush(el, handler)` | a chart's hover tip, mark events, and a dragged range |
| <a id="dash-kpi"></a><a id="dash-stat"></a>`dash.kpi(label, value, note)` / `dash.stat(label, value, note, accent)` | a number tile (`note` `""` for none; `accent` a color for the value) |
| <a id="dash-card"></a><a id="dash-half"></a><a id="dash-wide"></a>`dash.card(title, inner)` / `dash.half(title, inner)` / `dash.wide(title, inner)` | a titled panel one, two, or every column wide; `inner` is HTML and is not escaped |
| <a id="dash-grid"></a>`dash.grid(cards, columns)` | the tiles and cards in a grid of `columns` columns |
| <a id="dash-styles"></a>`dash.styles()` | the kit's stylesheet, a `<style>` element to prepend once |

**Controls.** `ui.slider` and its kin check their value (a slider's
within its range, a select's one of its options, each its type) and
raise naming what is wrong, then answer `runtime.bind(ui.control(…),
value)`. With no host — `olang run`, `test`, `check`, a plain REPL — a
control is its value, so a notebook runs as a program. A notebook's
kernel is a host: it says each cell's control to the editor, and the
value the editor sets is the control's when the cell runs again, while
it still fits (the same kind and default, within the range or options
now) — see [notebooks](notebooks.md#controls). Binding reaches no
capability: a control cell is pure.

```olang
use ui
use dash
println(ui.html(ui.h("p", { class: "note" }, ["a < b"])))
println(str.contains(dash.kpi("open", "12", ""), "open"))
```

## `tty` — the terminal as an interactive device

`term` styles lines; `tty` takes the terminal over. It is the layer a
full-screen program stands on — a terminal UI framework's runtime
can be built on it — and it gives four things: raw mode and the
terminal's reporting modes, decoded input as events on a channel,
unbuffered output and capability queries, and a **restore guarantee**:
whatever `tty.enter` changes is changed back however the program ends.
Native-only.

| Function | Description |
|---|---|
| <a id="tty-enter"></a>`tty.enter(opts)` | take the terminal → `Ok(handle)`; `Err` when stdin or stdout is not a terminal, or a handle is already entered (one at a time). `opts` below |
| <a id="tty-leave"></a>`tty.leave(h)` | give it back: cooked mode, the main screen, the cursor shown, reporting off, the events channel closed. Idempotent; returns `()` and never fails |
| <a id="tty-events"></a>`tty.events(h)` | the channel of decoded events (below) |
| <a id="tty-size"></a>`tty.size()` | `Ok((cols, rows))`, or `Err` when stdout is not a terminal. Needs no `enter` |
| <a id="tty-write"></a>`tty.write(h, s)` | write a String or Bytes now — after anything `print` left buffered, without waiting for a newline → `Ok(())` / `Err` |
| <a id="tty-query"></a>`tty.query(h, seq, ms)` / `tty.query(h, seq, #{ timeout_ms })` | write a query (`"\u{1b}]11;?\u{1b}\\"` for the background colour, `"\u{1b}[c"` for DA1, `"\u{1b}[?u"` for the kitty flags) → `Ok(reply)` — the reply's raw bytes — or `Err("timeout")` |
| <a id="tty-is_tty"></a>`tty.is_tty()` | stdin and stdout are both terminals — what `enter` needs |
| <a id="tty-suspend"></a>`tty.suspend(h)` | ctrl+z done right: restore, stop, and on `fg` re-enter and deliver `signal` `cont` and a `resize` |

**Options.** `tty.enter` takes a map of Bools, each optional; an
unknown key raises (a typo'd option is a bug, not a preference).

| Option | Default | What it turns on | Undone by |
|---|---|---|---|
| `raw` | `true` | raw mode (`cfmakeraw`): no echo, no line editing; ctrl+c, ctrl+z, ctrl+\\ arrive as keys, not signals; output is not translated, so a line ends `"\r\n"` | the saved settings, restored exactly |
| `alt_screen` | `false` | the alternate screen (`CSI ?1049h`) | `CSI ?1049l` |
| `hide_cursor` | `false` | `CSI ?25l` | `CSI ?25h` (written on every leave) |
| `mouse` | `false` | clicks, drags, and motion, SGR-encoded (`?1000 ?1002 ?1003 ?1006`) | each reset |
| `paste` | `false` | bracketed paste (`?2004`) | `?2004l` |
| `focus` | `false` | focus in/out reports (`?1004`) | `?1004l` |
| `kitty_keys` | `false` | the [kitty keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/), flag 1 (disambiguate: ctrl+i is not tab, esc is unambiguous) — pushed with `CSI >1u`, ignored by a terminal without it | `CSI <u` (pop) |

Every leave also writes `CSI ?2026l` (ends a synchronized update a
crash left open) and `CSI 0m` (resets attributes), so a program that
dies mid-frame leaves neither a frozen nor a coloured terminal.

**Events** are maps with a `"kind"` (read their fields as `ev.kind`, `ev.chord`):

| `kind` | Fields |
|---|---|
| `"key"` | `key` — the character (`"a"`, `"A"`, `"中"`, `"?"`) or a name: `space enter tab backspace esc up down left right home end pgup pgdown insert delete begin f1`…`f35` (and, under the kitty protocol, keypad and modifier keys by name); `text` — what the key types, `""` for a named key or with ctrl/alt/super; `ctrl` `alt` `shift` `super` — Bools; `chord` — the key in one spelling: modifiers in the order ctrl, alt, shift, super, then the key (`"ctrl+d"`, `"alt+enter"`, `"shift+tab"`, `"ctrl+shift+a"`; a capital typed plainly is itself, `"G"`) |
| `"paste"` | `text` — one bracketed paste, whole, CR and CRLF turned into LF |
| `"mouse"` | `action` — `"down"` `"up"` `"move"` (no button) `"drag"` (a button held) `"wheel"`; `button` — `"left"` `"middle"` `"right"` `"none"`, or `"up"` `"down"` `"left"` `"right"` for the wheel; `x`, `y` — zero-based cells; `mods` — `#{ ctrl, alt, shift }` |
| `"resize"` | `cols`, `rows` — after SIGWINCH (Unix) or a console resize (Windows) |
| `"focus"` | `on` — the window gained (`true`) or lost focus |
| `"signal"` | `name` — `"tstp"` and `"cont"` around a stop; `"term"`, `"hup"`, `"int"` when the program trapped the signal (below); `"eof"` when the terminal hangs up (the channel closes after it) |

A window size change arrives as `resize`, not as a `signal`. After
`cont`, repaint everything: the screen may have been used by the shell.

**Esc and alt.** Alt+x arrives as ESC then x, which is also what
pressing Escape then x quickly would send. The decoder waits 25 ms
after a lone ESC (250 ms after a longer partial sequence) for more bytes
before deciding: ESC alone is `esc`; ESC and a key in the same moment is
alt+key. The kitty protocol removes the ambiguity entirely where the
terminal has it.

**Queries.** A reply is taken out of the input stream wherever it
arrives: OSC, DCS and APC strings, CSI replies with a private prefix
(`?` `>` `=`) or an intermediate byte (DA1, DA2, DECRPM, the kitty flags
reply), and cursor position reports while a query waits. A reply that
arrives after its query timed out is dropped — never delivered as keys.
`tty.query` needs `raw` (a cooked terminal echoes the reply and holds it
for a newline). The answer is the first reply, with any that arrived in
the same read; to fence a query the terminal may not answer, send it
followed by DA1 (`"\u{1b}[?u\u{1b}[c"`), which every terminal answers.

```olang no-run
if !tty.is_tty() => { println("needs a terminal"); os.exit(0) }
let h = unwrap(tty.enter({ alt_screen: true, hide_cursor: true, mouse: true, paste: true }))
let events = tty.events(h)
let (cols, rows) = unwrap(tty.size())
tty.write(h, "\u{1b}[2J\u{1b}[H" + show(cols) + "x" + show(rows) + " — q quits\r\n")
let mut going = true
while going {
    match chan.recv(events) {
        Ok(ev) => {
            if ev.kind == "key" && ev.chord == "q" => { going = false }
            else if ev.kind == "key" && ev.chord == "ctrl+z" => { tty.suspend(h) }
            else => { tty.write(h, show(ev) + "\r\n") }
        },
        Err(e) => { going = false }
    }
}
tty.leave(h)
```

### The restore guarantee

`tty.enter` records everything it is about to change — the terminal's
settings and the bytes that undo each mode — in a process-wide guard
*before* changing it. Restoring is one idempotent operation that
exactly one caller performs, and every way a process ends reaches it
without the program's help:

| The program… | Restored by |
|---|---|
| calls `tty.leave(h)` | `leave` |
| finishes without leaving | the runtime, as the program's evaluation returns |
| raises and does not catch it | the runtime, *before* the error is printed — the report lands on the main screen, in a cooked terminal |
| calls `os.exit(n)` | `os.exit`, before exiting |
| ends any other way through `exit` (a deadlock abort, a broken pipe) | an `atexit` handler (Unix) |
| hits a runtime panic, in any thread | the panic hook, before the panic message (also in release builds, where a panic aborts) |
| receives SIGTERM, SIGHUP, or SIGINT | the signal action: restore, then die of the signal exactly as the default action would (the exit status says so) |
| is stopped (SIGTSTP) | the signal action restores and stops; SIGCONT re-enters |

The signal actions restore with `write(2)` and `tcsetattr(3)` on data
recorded in advance — both async-signal-safe — so they work whatever
the program's threads were doing. A program that **traps** the signals
itself (`os.on_interrupt()` or `os.on_shutdown(f)`, called before
`tty.enter`) owns them: the guard does not end the process, the signal
arrives as a `signal` event (`"term"`, `"hup"`, `"int"`), and the
program leaves when it chooses (or `os.exit`s, which restores).

Nothing can restore after SIGKILL or a stack overflow (the runtime
aborts without a hook); `reset` in the shell is the remedy there.

**Platforms.** On Unix (macOS, Linux, the BSDs) the module reads and
decodes stdin itself. On Windows it uses the console's raw mode, mouse
capture and input records, with output as VT sequences (Windows
Terminal and ConPTY consoles); there `tty.query` and `tty.suspend`
answer `Err`, bracketed paste arrives as keys, `kitty_keys` has no
effect, and the guard restores on leave, program end, `os.exit`, raise,
and panic (a console process has no SIGTERM). The restore guarantee is
tested on macOS; the Linux and Windows builds are unverified
([Platforms](stability.md#platforms)).

## `gui` — windows drawn by olang

`gui` is olang's window engine, the layer a desktop UI framework is
built on. A program lays its view out itself and sends `gui` **positioned, keyed
nodes**; `gui` draws them on the GPU (or with the software reference),
edits text fields (input methods included), hit-tests, keeps the
platform's accessibility tree, and sends back events on one channel.
A framework's components, layout, commands, and tests are olang above it.
Native-only; on in the released binaries (the `gui` cargo feature).

| Function | Description |
|---|---|
| <a id="gui-available"></a>`gui.available()` | a window can be opened here: olang's own main thread, and a display (on Linux, a Wayland display) |
| <a id="gui-open"></a>`gui.open(opts)` | open a window → `Ok(window)`, or `Err` when there is no display. `opts`: `title`, `size` `(w, h)`, `min` `(w, h)`, `at` `(x, y)` (where on the screen the window opens: its frame's top left, title bar included, in points), `resizable`, `renderer` (`"gpu"`, the default, or `"software"`; also `LOOM_RENDERER`), `background`, `tabbing` (the windows it may share a tab bar with: macOS's tabbing identifier), `tab_of` (an open window's id: this one opens as that window's tab, macOS), `panel` (a `StatusItem` from `gui.status_item`: the window is that item's panel — borderless and rounded, shown under the item over every other window, and put away by a click outside it or Escape with a `dismiss` event; macOS), `titlebar` (`"unified"`: the content runs under a transparent title bar, the traffic lights kept and the title's text hidden, macOS; `"standard"` the default). A `resize` event with the real size and scale follows at once, and with a unified title bar its `titlebar`, `#{ height, left }` (the bar's height and the lights' right edge, in points; `()` in full screen) |
| <a id="gui-headless"></a>`gui.headless(opts)` | a window with no display: drawn in software, fed by `gui.input`, read by `gui.read`. The same options, plus `scale`. The headless windows a thread made have one key window, as the platform's do: the one opened last is key, a press in another (or `gui.input` `"window_focus"` with `on`) makes that one key, `on: false` leaves none key, and the key window closed hands the key to the one key before it; each change is a `window_focus` event to the window it changes. A field's caret and focus ring are drawn only in the key window (`gui.read(w, "key")`) |
| <a id="gui-close"></a>`gui.close(w)` | close a window. Closing is the program's: the close button only sends `close_requested` |
| <a id="gui-events"></a>`gui.events()` | the channel every window's events arrive on (below) |
| <a id="gui-apply"></a>`gui.apply(w, patch)` | apply a list of operations to the window's tree → `Ok(())`, or `Err` naming the operation and what is wrong with it |
| <a id="gui-measure"></a>`gui.measure(text, style, opts?)` | the size of a text as it would be drawn → `#{ width, height, lines, baseline }`, logical pixels. `style` as a node's; `opts`: `width` (wraps when the style says `wrap`), `scale` |
| <a id="gui-read"></a>`gui.read(w, what, arg?)` | read the window back: `"focus"`, `"key"` (whether it is the key window: a field's caret and focus show only there), `"hover"`, `"size"` → `(w, h, scale)`, `"place"` → `(x, y, w, h)` (where its content is on the screen, in points; `()` where the platform cannot say), `"hit"` `(x, y)` → a key, `"drags"` `(x, y)` → whether a press there moves the window (a node's `drag: "window"`: a unified title bar's row), `"titlebar"` → the unified title bar's `#{ height, left }` or `()`, `"node"` key (its role, text, name, children, scroll `offset`, `bounds`, and `visible`: what of it shows once scrolling and clipping ancestors and the window cut it, or `()`; an `image` whose picture could not be read has `error`, why), `"value"` key and `"selection"` key of a field, `"keys"` (focus order), `"a11y"` (the accessibility tree as maps: each node's `key`, `role`, `name`, `value`, `depth`, states, `actions`, `custom` actions, `description`, `bounds`, `placeholder`, `level`, `expanded`, `live`, `in_set` `(index, size)`, `row`, `column`, a set's `size`, a table's `rows` and `columns`, `range`, a field's `text_runs`, `text_selection` and `caret_box`), `"pixels"` (a PNG, from the software renderer), `"rgba"`, `"caret"` → `(x, y, w, h)` of the caret as the last frame showed it, clipped, or `()`, `"settings"` (the system's settings as the window last heard them), `"animation"` key (an animated picture: `#{ frames, frame, paused, button }`), `"next_frame"` (when an animation in view next changes, on the window's clock), `"motion"` (what transitions are moving: see Transitions), `"render"` (the renderers' frames and memory: see Rendering) |
| <a id="gui-capture"></a>`gui.capture(w, what)` | the window captured as it draws. `what` a map begins it: `dir` (a folder: it gets `frames/NNNNNN.png`, a frame each, and `index.jsonl`, a line `{"t": ms, "f": n}` a frame, `t` from the start), `fps` (at most so many a second: 30), `scale` (the frame against the window's pixels: 0.5), `movie` (`true`: one movie, `movie.mov`, H.264 by the Mac's hardware encoder, written a fragment a second so one cut short still plays, in place of a PNG a frame: 241 frames in 4 s of a 2880 × 1728 frame, none left out, 1.4 MB of changing text; the index is written all the same); answers `true`, and the frame showing is the first. From then each frame the window presents is drawn again at that scale on the GPU and copied to a buffer the render thread does not wait for; a thread of the capture's own writes it (RGB, the Up filter, the fastest deflate), so the window draws as fast as it did (measured, a 1440 × 900 window at 2×, half scale: 60 frames a second, none left out, 250 KB a frame of changing text). A window that draws nothing writes nothing; a writer more than eight frames behind leaves a frame out and counts it. `"stats"` answers what it did so far and `()` ends it (the frames on their way written first) and answers what it did: `#{ frames, bytes, dropped, ms, width, height, error }` (`error`: a frame that could not be written, after which nothing is), `()` when none was on. Only a real window on macOS (one drawn on the render thread) is captured: any other raises, and `gui.read(w, "frame")` is the slow way round |
| <a id="gui-movie"></a>`gui.movie(what)` | a movie played in a window by the system's player (its hardware decoder, its own clock), its frames a live picture an `image` node shows. `#{ open: path, name }` opens it, paused at its start, its frames published as `("live", name)`; `#{ id, play: true | false, rate, at, close }` asks of it, any of: play (at `rate`, 1) or pause, go to `at` (ms, exactly), let it go; `#{ id }` asks nothing. Each answers where it is: `#{ id, live, ms, length, playing, ended, width, height, frames, error }`. At its end it stops there, and play begins it again. A thread of its own a movie, never the window's. macOS; elsewhere it raises |
| <a id="gui-input"></a>`gui.input(w, event)` | send input as the platform would: `#{ kind: "key", key, text?, mods? }` (`"mod": true` is the platform's command key), `"text"`, `"pointer"` (`action` down/up/move/leave, `x`, `y`, `button`, `clicks`), `"wheel"` (`dx`, `dy`, and the modifiers held: `mods` or `mod`, `shift`, `alt`, `ctrl`), `"pinch"` (`delta`, `phase`), `"modifiers"` (the modifier keys now held: `mod`, `shift`, `alt`, `ctrl`; a press with ⌘ held), `"modifier"` (`key` `ctrl`/`alt`/`shift`/`super`, `action` down/up: a modifier key's own press, sends `modifier`), `"compose"` and `"commit"` (an input method), `"resize"`, `"window_focus"`, `"files"` (`action` hover/drop/cancel, `paths`, `x`, `y`: files from another program); and what the platform does around a window: `"close"` (sends `close_requested`), `"menu"` with an `id` (sends `menu`), `"open"` with `paths` (sends `open`), `"open_url"` with `urls` (sends `open_url`), `"new_tab"` (sends `new_tab`), `"quit"` with `why` (sends `quit`, as an external quit `gui.hold_quit` holds), `"clipboard"` with a `text` (the clipboard input through `gui.input` uses, the window's own; no `text` is a clipboard holding none, as a copied picture), `"clock"` with `ms` (a headless window's clock: its animations move only with it), `"appearance"` with `dark`, `contrast`, `reduce_motion`, `reduce_transparency`, `accent` (`"#rrggbb"`) — the window takes them (its pictures stop animating under reduced motion) and sends `appearance`, as a settings change would, `"a11y"` with `key` and `action` (`"click"`, `"focus"`, `"set_value"` with `value`, `"increment"`, `"decrement"`, `"expand"`, `"collapse"`, `"scroll_up"`/`"_down"`/`"_left"`/`"_right"` (a page), `"scroll_into_view"`, `"show_menu"` (VO-⇧M: the node focused, then the Menu key's `key` event), `"custom"` with `index`) — an assistive request, as a screen reader makes it. What tests drive |
| <a id="gui-prepare"></a>`gui.prepare()` | start the platform's event loop now, without waiting for it: the application's start on the main thread (tens of milliseconds on macOS) then overlaps the program's work before its first window opens, which waits for the loop as before. Nothing when it is started already or cannot be (a framework's `run` can ask, for real windows) |
| <a id="gui-wake"></a>`gui.wake()` | a `wake` event on the channel, so a task blocked on `gui.events()` can stop without polling |
| <a id="gui-context"></a>`gui.context()` | the system's settings now: `#{ dark, contrast, reduce_motion, reduce_transparency, accent }` (`accent` the colour chosen in System Settings, `"#rrggbb"`, or `()`). macOS reads them from AppKit — the application's effective appearance (Auto included) and NSWorkspace's accessibility display options — and keeps them live: a window hears `appearance` the moment one changes (AppKit's notices for the display options and the system's colours, and a window's theme changing), with no restart. Elsewhere they are false and `dark` follows a window's theme |
| <a id="gui-platform"></a>`gui.platform()` | what this platform's windows can do, to check rather than find out: `#{ os, native_menu, status_item, notifications, clipboard_image, file_drop, drop_position, window_position, system_settings, primary_selection, modifier_keys, alt_chords, ime, accessibility, window_tabs, open_documents, context_menu, window_titlebar, terminal, group_hover, visible, scroll_bars, wheel_x, transitions, corner, shadow, vector, material, window_material, wide_color, a11y_depth, flash, quit_hold, spell_guesses, replace_text }` (`clipboard_image`: `gui.clipboard_image` and `gui.clipboard_write_image`; `primary_selection`: `gui.primary_read` and `gui.primary_write`; `modifier_keys`: the `modifier` event; `alt_chords`: Alt with a letter in a focused field is a `key` event, never typed; `transitions`: a style's `transition`; `corner`, `shadow`, `material`: a style's own (see Shapes); `vector`: a canvas path's `d`, `cap`, `join`, `dash`, `rule` and a radial gradient; `wheel_x`: a node's `wheel_x`; `visible`: a style's `visible`; `terminal`: the `pty` and `vt` modules, a node's `input` and `ime_area` and the `text` and `preedit` events, a canvas text's `italic`; `context_menu`: `gui.context_menu` and the `context` event; `window_tabs`: `tabbing`, `tab_of`, `tab` and the `tabs` event; `window_titlebar`: `titlebar: "unified"` and a node's `drag: "window"`; `open_documents`: the `open` and `new_tab` events; `quit_hold`: `gui.hold_quit` and the `quit` event — a program asks before it uses them, as an older engine refuses an option it does not know). On macOS all are `true` but `primary_selection` and `alt_chords` (`window_tabs`, `open_documents`, `window_material` and `wide_color` only there); on Windows `native_menu`, `clipboard_image`, `drop_position`, and `system_settings` are `false`; on Linux `clipboard_image`, `primary_selection` and `alt_chords` are `true`, and `file_drop` and `window_position` are `true` under X11 and `false` under Wayland (winit has no Wayland drag and drop, and a Wayland window is never told where it is). `ime`, `accessibility` and `modifier_keys` are `true` everywhere |
| <a id="gui-compare"></a>`gui.compare(a, b, opts?)` | two PNGs compared as a pixel snapshot is: `#{ same, differing, total, worst, diff }`; a pixel differs past `threshold` (32 of 255), the images are the same while at most `ratio` (0.001) of the pixels differ; `diff` is a PNG with the differing pixels in red |
| <a id="gui-hold_quit"></a>`gui.hold_quit(on)` | `true`: a quit from outside the program — the Dock's Quit, AppleScript's `quit app`, a logout, a restart or a shutdown (AppKit's `applicationShouldTerminate:`) — is the program's `quit` event, and the application waits for the program to end, then exits with its status; `false` (the default): such a quit ends the process at once. The wait lasts until the program ends; meanwhile the platform runs no window handler, so `gui.open` and `gui.dialog` answer an error and what is sent to the windows waits. A framework's run loop holds quits and sends the message ⌘Q sends. macOS; `gui.platform()` says `quit_hold`. → `()` |
| <a id="gui-turn"></a>`gui.turn(on)` | a program says a turn begins (`true`) and ends (`false`) — a framework's loop does, around each turn. One that runs past 2 s (`GUI_NOT_RESPONDING_MS`) makes every window show it is waiting (the busy cursor, a veil and a spinner over the frame) until it ends; the engine draws on meanwhile, so scrolls, looks and fields keep the refresh. → `()`. `gui.platform()` says `turn_watch` |
| <a id="gui-set"></a>`gui.set(w, props)` | `title`, `size`, `min`, `at` (where on the screen the window is), `visible`, `cursor`, `focus`, `background`, `zoom` (the text size, 0.5 to 3: the window keeps its pixels and its boxes, reads, and events are in units of `zoom` logical pixels, so a program lays out in less room at a larger size; a `resize` event says the new size), `appearance` (`"light"`, `"dark"`, or `"system"`: the title bar and the platform's own controls in the appearance the program draws in), `scripted` (`true`: a script drives the window through `gui.input`, and a person's keys, pointer, wheel and drops on it are not taken — a test's window is not moved by the mouse passing over it), `tab` (macOS window tabs: `"next"`, `"previous"` tab chosen, `"merge"` every window into this one's tab bar, `"detach"` this tab into a window of its own, `"bar"` the bar shown or hidden; a `tabs` event follows), `corner` (`"continuous"` or `"round"`: the corners of every rounded box whose style says none), `wide` (a map of sRGB colours, `"#rrggbb"`, to the Display P3 ones the GPU draws for them, `"color(display-p3 r g b)"`; `()` none — see Colours), `flash` (`true`: the repaint rainbow — every region a frame draws tinted with that frame's colour, unseen by damage, so a region keeps the tint of the frame that last drew it; `false` draws the window whole again; `gui.platform()` says `flash`), `fullscreen` (`"toggle"`: enters or leaves full screen in its own space, as the green button does; macOS) |
| <a id="gui-fonts"></a>`gui.fonts(sources, opts?)` | register fonts: paths or Bytes, TTF/OTF/TTC, optionally brotli-compressed → the number of faces added. Registered fonts come before the system's. `{ background: true }`: the sources are read now, then decompressed and registered on a thread of their own while the program goes on — whatever shapes or measures text meanwhile waits until they are in — and it answers the number of sources (a framework's `run` can register its bundled fonts so: they were tens of milliseconds of a window's first frame) |
| <a id="gui-clipboard_read"></a><a id="gui-clipboard_write"></a>`gui.clipboard_read()` / `gui.clipboard_write(text)` | the platform clipboard (headless windows' editing uses a private one) |
| <a id="gui-clipboard_image"></a>`gui.clipboard_image()` | the clipboard's image (a screenshot copied, an image copied in another program) → `Ok(#{ png, width, height })`, `png` its PNG Bytes (a TIFF is turned into one), or `Err` when it holds none. macOS and Linux (X11, and Wayland through the data-control protocol or XWayland): elsewhere an `Err` that says so (`gui.platform().clipboard_image`) |
| <a id="gui-clipboard_write_image"></a>`gui.clipboard_write_image(png)` | put an image on the clipboard for another program to paste: `png` is PNG Bytes (a `.png` file's, or `gui.clipboard_image`'s `png`) → `Ok(())`, or `Err` for Bytes that are not a PNG. macOS and Linux, as `gui.clipboard_image` |
| <a id="gui-image_info"></a>`gui.image_info(source)` | a picture's size and format from its header, a path or Bytes → `Ok(#{ width, height, format })` (`"png"`, `"jpeg"`, `"webp"`, `"gif"`, `"svg"`; a JPEG's turned as its EXIF orientation says, an SVG's in its own units), or `Err`. It reads the file: call it from a task |
| <a id="gui-primary_read"></a><a id="gui-primary_write"></a>`gui.primary_read()` / `gui.primary_write(text)` | the PRIMARY selection, which a middle click pastes on Linux: `gui.primary_read()` → `Ok(text)`, what was last selected in any program, or `Err` when it holds none; `gui.primary_write(text)` makes `text` (what the program has selected) the selection for a middle click elsewhere → `Ok(())`. X11's, and Wayland's through the data-control protocol. Linux only: elsewhere an `Err` that says so (`gui.platform().primary_selection`). A middle press arrives as a `pointer` event with `button: "middle"` |
| <a id="gui-dialog"></a>`gui.dialog(kind, opts)` | the platform's dialog: `"open"`, `"open_many"`, `"save"`, `"folder"` (`title`, `directory`, `name`, `filters: [#{ name, extensions }]`) → a path, a list, or `()` when cancelled; `"message"` (`title`, `text`, `level`, `buttons`: `ok`, `ok_cancel`, `yes_no`, `yes_no_cancel`) → the button |
| <a id="gui-spell"></a>`gui.spell(op, word)` | the platform's speller (macOS: NSSpellChecker; no window needed): `"guesses"` → a misspelled word's guesses, best first; `"learn"` (the person's dictionary: every program spells it right from now on, as AppKit's Learn Spelling), `"unlearn"`, `"ignore"` (this process's fields, until it ends) → `true` when taken, every spell-checked field checked again; `"learned"` → whether the person's dictionary has it. `"stand_in"` with `#{ word: [guesses] }` (or `()` to end it): a test's speller instead — its words misspelled, learning and ignoring dropping them, the person's dictionary never written. `gui.platform().spell_guesses` |
| <a id="gui-spelling"></a>`gui.spelling(window, key)` | the misspelled word at a spell-checked field's caret: `#{ key, word, from, to, guesses }` (characters of its value), or `()` |
| <a id="gui-replace_text"></a>`gui.replace_text(window, key, #{ from, to, text })` | characters `from..to` of field `key`'s value replaced by `text` as one edit (its undo takes it back), sent as `changed` as typing is → `true`; `false` off a field, past its end, or read-only. `gui.platform().replace_text` |
| <a id="gui-context_menu"></a>`gui.context_menu(window, items, at)` | a native context menu (macOS: NSMenu `popUpMenuPositioningItem:atLocation:inView:`) over `window` at `at` `#{ x, y }` (the content's logical pixels): `items` `[#{ id, label, keys?, enabled?, checked?, submenu? } or "separator"]`, keys shown as the menu bar shows them. `true` when shown — the window then hears `context` with the chosen item's `id` (`()` when dismissed); `false` on a headless window or a platform without one (`gui.platform().context_menu`): the program draws its own. A script arms a choice with `gui.input(w, #{ kind: "context_pick", label })`: the next menu shows, then closes as though that item was chosen (`picked: true`). ⌃-click arrives as the right button |
| <a id="gui-menu"></a>`gui.menu(spec)` | the macOS menu bar: `[#{ title, items: [#{ id, label, keys?, enabled?, checked? } or "separator"] }]`; an item chosen sends `menu` with its `id`. Elsewhere answers `false` — the program draws the window's menu itself |
| <a id="gui-status_item"></a>`gui.status_item(opts?)` | **Experimental.** An item in the macOS menu bar's right side → `Ok(item)`, a `StatusItem` handle. `opts`: `icon` (`"symbol:NAME"` an SF Symbol, or an image file's path, PNG or PDF, drawn 18 points high; a template image either way, so it follows the menu bar's light and dark), `title` (text beside the icon, its digits all one width so a live readout such as `"1.2 GB · 4%"` keeps its place), `tooltip`, `dot` (a status dot before the title: `"amber"`, `"red"`, `"green"`, a `"#rrggbb"`, or `()` for none). A click on it sends `status`. Starts the platform's loop. Elsewhere `Err("unsupported")` |
| <a id="gui-status_set"></a>`gui.status_set(item, opts)` | change what an item shows: any of `status_item`'s `opts`, the others kept; `()` clears one → `Ok(())`, or `Err` for an item removed |
| <a id="gui-status_set_title"></a><a id="gui-status_set_icon"></a><a id="gui-status_set_tooltip"></a>`gui.status_set_title(item, text)` / `gui.status_set_icon(item, icon)` / `gui.status_set_tooltip(item, text)` | one of them, as `status_set` with that field → `Ok(())` |
| <a id="gui-status_remove"></a>`gui.status_remove(item)` | take the item off the menu bar → `Ok(true)`, `Ok(false)` when it was already gone |
| <a id="gui-accessory"></a>`gui.accessory(on)` | **Experimental.** `true`: the application is an accessory — no Dock icon and no menu bar of its own, not brought forward as it starts; it lives in its status items and their panels, and runs with no window open. Ask before the first window or item (it applies at once to a loop already running). `false` makes it an ordinary application again. macOS; elsewhere `Err("unsupported")` |
| <a id="gui-notify"></a>`gui.notify(opts)` | **Experimental.** A system notification: `title`, `body` (one of them at least), `action` (a string handed back when it is clicked), `sound` (`true`: the default sound) → `Ok(#{ id, clickable })`. In an application bundle it goes through the notification center (the first one asks the person to allow them) and a click on it sends `notification`; a program run as a script has no notification center, so the system shows it for the program and `clickable` is `false`. macOS; elsewhere `Err("unsupported")` |

<a id="gui-flatten"></a><a id="gui-flat_emit"></a><a id="gui-flat_join"></a>`gui.flatten`, the `gui.flat_` family (`flat_emit`, `flat_join`,
<a id="gui-flat_diff"></a><a id="gui-flat_index"></a><a id="gui-flat_arrays"></a><a id="gui-flat_keep"></a><a id="gui-flat_geo"></a><a id="gui-roles"></a>`flat_diff`, `flat_index`, `flat_arrays`, `flat_keep`, `flat_geo`), and `gui.roles`
are layout and diff internals for UI frameworks; they are not part of the surface
a program uses.

**The patch.** Each operation is a map; `op` defaults to `"node"`:

| `op` | Fields |
|---|---|
| `"node"` | insert or replace: `key`, `parent` (none for the window's one root; a parent comes before its children), `index` among the siblings, `role`, `box` `(x, y, w, h)` in logical pixels **relative to the parent's content origin**, `style`, `text`, `name`, `description`, `focusable`, `disabled`, `checked`, `selected`, `expanded`, `value`, `range` `(value, min, max)`, `level` (1 the top), `live` (`"polite"`/`"assertive"`; `"off"` takes a `status`'s or a `log`'s politeness back), `pos` `(index, count)` (its place in its set: a virtualized list's, table's or tree's row, counted from 0; without it a set's items are counted from the tree), `scroll` (the node scrolls its children; the wheel moves it without the program, and says so with `scrolled` — each axis goes to the nearest scroller that can still move along it, so two fingers sideways over a list that scrolls down move a region around it across, and shift turns a mouse wheel sideways; bringing the focus into view says `scrolled` too; a focused `region` that scrolls is moved by the arrows, page keys, space, home and end too, and the key goes on to the program only at its edge), `content` `(w, h)` (what a scrolling node scrolls through when its laid-out children reach less: a virtualized list), `modal` (a dialog, popover, or menu: while one is in the tree the pointer and Tab stay inside the topmost, the focus moves into it, and a press outside sends `outside`), `grab` (the pointer finds the node before its siblings, wherever it sits among them: a divider whose target reaches over the panes beside it; reading and focus keep its place), `draw` (a canvas: a list of operations, below), `wheel` (it hears the wheel and the pinch itself: below), `wheel_x` (it hears the wheel's sideways part only: below), `active` (the key of the node said as its focus: below), `inert` (drawn and said, never under the pointer), `drag` (`"window"`: a press on it, or on what it holds that takes no press itself, moves the window, and a double press zooms it as the system's setting says: a unified title bar's row), `image` (a picture's path or Bytes: below), `fit` (`"contain"`, the default, `"cover"`, `"fill"`, or `"none"`: its own size, below), `edit` (below) |
| `"remove"` | `key`: the node and its subtree |
| `"focus"` | `key`, or none to clear |
| `"scroll"` | `key`, `to` `(x, y)` |
| `"clear"` | everything |

Roles: `window group text heading image button checkbox radio switch
slider input textarea search list listitem table row cell columnheader
tree treeitem tablist tab tabpanel dialog menu menuitem tooltip status
log progressbar region link separator figure`, the landmarks
`navigation main banner complementary contentinfo form` (a `region` is
one only when it has a `name`), and `grid rowheader rowgroup spinbutton
meter toolbar radiogroup` (`gui.platform()` says `a11y_depth`). A role
decides what a pointer or Enter/Space activates and what takes focus by
default, and what the screen reader is told: a table says its rows and
columns (a row whose cells are all column headers is its header, not
one of its rows), a tree's item its level and its place among its
siblings, a slider or spinbutton steps (`a11y` `increment`/`decrement`),
what has `expanded` opens and closes (`expand`/`collapse`), a scroller
scrolls a page the ways it can still go (the engine scrolls, and says
`scrolled`). On macOS VoiceOver's rotor finds headings, links,
landmarks, form controls and tables (`AXUIElementsForSearchPredicate`),
a live node's changed value is announced, and a plain field's text is
text runs over its box, so Zoom follows its caret.

**Canvases.** A node's `draw` is a list of operations in the node's own
logical pixels, drawn in order, each an `op` with its fields: `"rect"`
(`x`, `y`, `w`, `h`, `radius`, one or four; `gradient`, a list of
colours, across or with `dir: "y"` down), `"line"` (`x1`, `y1`, `x2`,
`y2`), `"circle"` (`cx`, `cy`, `r`), `"path"` (`points`, a list of `(x,
y)`; `close`), `"text"` (`x`, `y` the top of the line, `text`, `size`,
`weight`, `align` `"start"`/`"center"`/`"end"` about `x`, `max_w`: cut
with an ellipsis to that width), `"image"` (`src`, a picture's path or
Bytes, `x`, `y`, `w`, `h`, `fit`), and `"push"` (`clip` `(x, y, w, h)`,
`translate` `(x, y)`, `scale` `(kx, ky)` or one number) and `"pop"`, a
stack of clips and transforms. A transform moves and sizes geometry,
never a stroke's width, a corner's radius, or a text's size (a timeline
zooms its days, its labels stay readable). A shape takes `fill`,
`stroke` and `width`; a line's colour is `color` (or `stroke`).
Rectangles, lines along an axis, and text become the window's own
primitives, so a canvas is drawn like as many boxes, and a program draws
what is visible each frame. Paths, circles, and slanted lines are
rasterized on their own bounding box at the window's scale, and kept by
their shape there (the same arrowhead anywhere, or moved by whole
pixels, is one raster); a gradient is a strip of its stops stretched
over its rectangle. An operation with a `hit` value is a hit region: a
`pointer` event over the canvas carries the topmost one under it as
`hit`. A canvas with `wheel: true` hears the wheel and a trackpad's pinch
itself (`wheel`, `pinch` events) before any scrolling node around it; one
with `wheel_x: true` hears only the sideways part (a `wheel` event with
`dy` 0; shift turns a mouse's wheel sideways first) and the rest scrolls
what is around it — lines in a list that scroll across together, when
`gui.platform()` says `wheel_x`. Give
a canvas a `name` (role `figure`) so a screen reader can say what it
shows, and `active: <key>` to have the element `key` (one placed over its
focused shape) said as its focus: its active descendant. A canvas text
may say `italic: true`. A focusable node with `input: true` takes the
keyboard as it is (a terminal): Tab is its own rather than the focus's,
and the input method is allowed while it has the focus — its composed
text arrives as `preedit` events and its committed text as `text`
events, the candidates placed at `ime_area` `(x, y, w, h)` (its own
pixels: the cursor's cell). Ask `gui.platform().terminal` before
using either key.

**Pictures.** An `image` node's source is a file's path or its Bytes:
PNG, JPEG (turned as its EXIF orientation says), WebP, GIF, or SVG
(shapes; text in an SVG is not drawn). A real window
decodes on a decoding thread of the engine's, draws without the picture
until it is ready, then draws again: the window's thread never waits on
a decode. A headless window decodes at once. A picture is kept at the
size it shows — a photo as a thumbnail is held scaled down to the power
of two above the thumbnail's size in display pixels — in a cache of
384 MB of pixels by source and size (a path with its length and
modification time, so a file written again is read again). `fit:
"none"` draws it at its own size from the box's top left, one image
pixel to one display pixel (sharp on every display: on a 2× display
it is half as many logical pixels), an SVG's units as logical pixels
drawn at the display's scale. A picture of more than 100 million pixels
is refused, and one is kept at most 8192 pixels a side.

**Animations.** An animated GIF or WebP shows its first frame, then
plays once its frames are decoded (on the decoding thread; at once in a
headless window): each composited as the format says (a GIF's disposal,
WebP's blending), kept at the size it shows, with its delay (under 20 ms
is 100 ms, as browsers do) and its loop count (a GIF with no loop block
plays once; it rests on its last frame). An animation of more than 48 MB
of frames at that size, or of more than 1,000 frames, stays on its first
frame. The window draws a frame only when one is due and only for a
picture in view — not scrolled away or clipped, the window neither
covered, minimized, nor hidden. Under Reduce Motion it stands on its
first frame with a play button over it (on a picture at least 50 pixels
a side): a press, or an assistive press, plays it, and pauses it again;
neither the press nor its release reaches the program. A headless
window's clock stands still until `gui.input(w, #{ kind: "clock", ms })`
moves it; `gui.read(w, "animation", key)` answers `#{ frames, frame,
paused, button }` and `gui.read(w, "next_frame")` when the next frame
is due.

**Styles.** `bg`, `border`, `border_width`, `radius` (one or four,
top-left first), `color`, `font` (`"body"`, `"mono"`, or a family list),
`size`, `weight`, `italic`, `line_height`, `align` (`start` and `end` follow the text's direction; `left`, `center`, `right` do not), `valign`, `wrap`,
`pad` (one, two, or four), `clip` (children are clipped to the inside of
the border, following its corners), `opacity` (the node and everything
in it — text, boxes, a canvas's drawing, a picture — faded together),
`caret`, `selection`,
`placeholder_color`, `focus_ring` (a colour, or `false`), and the
variants `hover`, `pressed`, `focus` — style maps the engine applies as
the pointer and focus move, with no turn of the program. `group_hover:
true` applies a node's `hover` look while the pointer is over an
ancestor too (a tab's close button shown while the pointer is on the
tab). `visible: false` keeps a node and what is in it in their place but
neither drawn nor under the pointer; set in a variant it too changes
with no turn: `visible: false, group_hover: true, hover: #{ visible:
true }` shows a row's controls while the pointer is on the row (the row
needs a `hover` look of its own, even `#{}`, or a role that activates).

**Shapes.** A style's `corner: "continuous"` draws Apple's continuous
corners (a superellipse reaching 1.528 × the radius along each edge, as
deep at its diagonal as a quarter circle; a capsule's ends stay round)
on its fill, border, focus ring and the clip of its children; `"round"`
quarter circles; unsaid, the window's (`gui.set`'s `corner`). A style's
`shadow: #{ color, blur, x, y, spread }` draws the exact Gaussian blur
of the box's shape under it (`blur` CSS's: twice the sigma). A style's
`material: "sidebar" | "popover" | "sheet" | "hud"` draws what is under
the box blurred, its own (translucent) `bg` over it — on the GPU; the
software renderer and a window under Reduce Transparency draw the `bg`
opaque. `material: "window"` shows the desktop behind the window through
the box (macOS's sidebar vibrancy: an NSVisualEffectView, `.sidebar`
blending behind the window and following its active state, under a
transparent surface where the box's shape is cleared): the box's `bg`
is not drawn there, what is in the box is; in software, in a headless
window and under Reduce Transparency the `bg` is drawn opaque.
`gui.platform()` says `window_material`. Boxes, borders and canvases sit on whole device pixels (a moving
one, mid-transition, glides). A canvas's `path` takes `points` or `d`
(`("M", x, y)`, `("L", x, y)`, `("Q", cx, cy, x, y)`, `("C", …)`,
`("Z")`) and `rule: "evenodd"`; a stroke `cap`, `join`, `dash`,
`dash_offset`; a gradient (mixed in linear light) `dir: "radial"`.

**Transitions.** A style's `transition` — `#{ duration (ms, 200), delay,
curve, bounce, animate, enter, exit }` — has the engine move the node
between frames at the display's refresh, with no turn of the program:
`animate` names what eases when a frame changes it (`"opacity"`,
`"box"` — its place and size, its children with it —, `"color"` — its
background, border and text —, or `"hover"`: its colours only as the
pointer comes and goes; the first three by default); `curve` is
`"ease"`, `"ease_in"`, `"ease_out"`, `"ease_in_out"`, `"linear"` or
`"spring"` (`duration` its response, `bounce` 0 … 0.9; retargeted
mid-way it keeps its velocity). `enter` and `exit` are poses —
`#{ opacity, x, y, scale }` — a node a patch adds comes in from (not in
a window's first frame), and one a patch removes is drawn leaving to,
from what it last showed, over everything, found by neither the pointer
nor assistive output. Only the drawing moves: hit tests, `bounds` and
the accessibility tree are the new frame's at once. Reduce Motion makes
every transition instant, as does a headless window until
`gui.set(w, #{ motion: true })` (then `"clock"` moves them;
`gui.read(w, "motion")` → `#{ moving, enabled, nodes, leaving }`).
`gui.platform()` says `transitions`.

**Scroll bars.** Whatever scrolls further than it shows (a scrolling
node, a styled field) has an overlay bar at its right edge, as the Mac's:
a thin thumb shown while the view moves and for a moment after, faded
(at once under Reduce Motion); the pointer over it while it shows
widens it on a quiet track; the thumb drags the view, a press on the
track pages it (neither reaches the program, which hears `scrolled` or
`viewport` as from the wheel). It stays a second after the view stops
and fades over 250 ms, as an NSScroller's knob. Scrolling itself is
AppKit's: a trackpad's gesture pulls a scrolling node or a styled field
past its ends against a rubber band, springing back as the fingers
lift; its momentum runs to an end and bounces there; a mouse wheel's
notch glides over 160 ms. The program hears offsets inside the view
only. `gui.input`'s `"wheel"` takes `phase` (`began`, `changed`,
`ended`, `momentum_began`, `momentum`, `momentum_ended`) and `precise`
(`false`: a mouse wheel's notch) to play them. A styled field's bar lies in its right
padding and the pointer there finds it whenever it scrolls; a scrolling
node's lies over its content and is found only while it shows. Its
colour is black or white over the background under it.
`gui.platform()` says `scroll_bars` and `group_hover`. Colours are
`"#rgb"`, `"#rrggbb"`, `"#rrggbbaa"`, `"color(display-p3 r g b[ / a])"`
(CSS's form: numbers 0–1 or percentages), or `(r, g, b[, a])`. A
Display P3 colour past sRGB is a wide colour: its sRGB fallback (the
colour clipped to sRGB) in software, in snapshots and on a screen that is
not wide; on the GPU, on a wide screen, itself — the frame is then kept
in extended sRGB (Rgba16Float), the conversion to the screen a matrix
only. `gui.set`'s `wide` names wide colours by sRGB ones (a theme keeps
`#rrggbb` tokens and says which stand for P3 colours): a colour drawn
whose red, green and blue are one of its keys is drawn as that key's P3
colour, at the drawn colour's alpha, a transition between such colours
moving through wide ones. `gui.platform()` says `wide_color`. A focusable
node with no `focus` variant gets a focus ring drawn by the engine.

**Text fields.** A node with `edit: #{ value, placeholder?, multiline?,
secure?, rev? }` is edited by the engine: movement by grapheme, word
(option on macOS, ctrl elsewhere), and line; selection by keyboard and
pointer (double-click a word, triple-click a line); copy, cut, paste,
select all, undo, redo; and the platform's input method, its
composition drawn in place. Each committed edit sends `changed` with the
value, the selection (character offsets), and a revision. The program's
value is the authority: a patch whose value differs is adopted — unless
it is the field's own earlier value at an earlier `rev`, which is the
program catching up, not a reset. Send back the `rev` of the last
`changed` you applied.

**Spelling.** `spellcheck: true` in a field's `edit` underlines its
misspelled words (macOS: NSSpellChecker, in the person's languages; the
word at the caret left until it is done). A right press (⌃-click) on a
misspelled word selects it, and its `pointer` event says `spelling`
`#{ key, word, from, to, guesses }` (`from`, `to`: characters of the
value; `guesses` best first) — as does the `key` event of ⇧F10 and the
Menu key with the caret in one — for the program's context menu.
`gui.replace_text(w, key, #{ from, to, text })` puts a guess in as one
edit the field's undo takes back; `gui.spell("learn" | "ignore", word)`
teaches the speller (every field checked again); `gui.spelling(w, key)`
asks for the word at the caret. `gui.platform().spell_guesses` says so.

**What assistive output reads of a field.** Its text as runs, a run a
visual line (in pieces of 255 characters), each over its line with its
characters' places and widths, and the selection in them: VoiceOver
reads and moves by character, word and line, and Zoom (Follow keyboard
focus) follows the caret itself, not the field. `gui.read(w, "a11y")`
says a field's `caret_box` as the platform works it out from the runs
(logical pixels): where the caret is drawn.

**A styled field** (`rich: true`, a `textarea`) is laid out a paragraph
(a hard line) at a time: `spans` a list a line of `(start, end, style)`,
`styles` the looks (`weight`, `italic`, `font`, `size`, `color`,
`underline` (`wavy` a problem's wave), `strike`, `bg`, `line_bg`,
`ligatures` (`false`: the font's ligatures off in the span, a string's
`->` said as typed)), `select` `(anchor, focus, seq)`
the program's selection, `undo: false` (⌘Z is the program's), `report`
(it says `select` as the selection moves). Only the paragraphs shown,
and the caret's, are laid out (the rest are estimated until they show),
so a 50,000-line text opens and edits at the cost of a page. For a code
editor it also takes `gutter` `#{ numbers, color, current, line_bg,
marks, changes }` — line numbers (the caret's in `current`) and marks `(line,
glyph, colour)` drawn in the field's left padding, the caret's line
behind in `line_bg`, and `changes` `(line, kind, colour)` (`kind`
`"added"`, `"modified"`, `"removed"`: a line's change against a version
kept elsewhere, a repository's index) in a 3-pixel lane between the
numbers and the text — a bar down a changed line, a tick at the edge a
removal came out of; a press in the lane is a `lens` event with `id`
`"change"` on that line, the caret left where it was — `decorations` `[(line, start, end, style)]`
(characters within a line: a style's `bg` behind, its `underline` under,
without restyling the text: a matching bracket, the find's matches, a
problem), `scroll_to` `(line, seq)` (that line first in view, when
`seq` is new; with `glide: true` the view eases there over a quarter
second, only the last three views of a long way, and jumps where motion
is reduced; the wheel or a key stops it where it is), `track`
`[(line, colour)]` (marks on its scroll bar's
track, shown whether or not the thumb is, with the caret's line), and
`past_end` (the share of a view it scrolls past its last line). A
selection over lines is drawn as one shape: each row it covers whole,
out to the right edge. Its `changed` adds `delta` `#{ first, removed, lines, at,
old_len, inserted }` (what changed by line and by character), `caret`,
`top` (the first line in view) and `place` `(anchor line, column, focus
line, column)` (the selection by line, characters within it); `select`
adds `caret`, `top`, `place`, and `click_mod` (the press was made holding the command key: ⌘-click). The
value it reports is shared with the program, not copied, and a value
handed back is known as the field's own earlier one by its identity.

**Events** are maps with a `kind` and the `window` they came from:

| `kind` | Fields |
|---|---|
| `"resize"` | `width`, `height` (logical pixels), `scale` |
| `"close_requested"` | — the window stays until `gui.close` |
| `"key"` | `key` (`"a"`, `"enter"`, `"left"`, `"f5"`), `text`, `chord` (`"ctrl+shift+p"`, `"super+s"`), `mod_chord` (the platform's command key as `mod`: `"mod+s"` on every platform), `mods`, `repeat`, `target` (the focused key), `spelling` (⇧F10 or the Menu key with a field's caret in a misspelled word: see Spelling). A key a text field or the focus used is not sent. On Linux Alt with a letter is never typed in a field: it is sent as the key (`chord` `"alt+f"`), for a drawn menu bar's mnemonic (`gui.platform().alt_chords`); AltGr is not Alt, so what it types (`@`, `{`) is typed. On macOS ⌥ with a letter types a character, as there |
| `"modifier"` | `key` (`"ctrl"`, `"alt"`, `"shift"`, `"super"`: as `chord` spells them; AltGr says nothing), `action` (`"down"`, `"up"`), `alone` (on `"up"`: it went down with no other modifier held, and no key, press or change of window focus came before it came up: Alt pressed alone, which takes a drawn menu bar on Linux and Windows), `target` (the focused key). A modifier key's own press or release, sent as well as the `mods` later events carry |
| `"activate"` | `key`, `source` (`"pointer"`, `"key"`, `"a11y"`) — a click, Enter or Space on a focused control, or an assistive press |
| `"focus"` | `key` (or `()`) — focus moved (Tab, a click, an assistive action, or a `"focus"` op) |
| `"changed"` | `key`, `value`, `selection`, `rev` |
| `"submit"` | `key` — Enter in a single-line field |
| `"text"`, `"preedit"` | `key` (a node with `input: true`), `text` (committed; being composed, with `cursor`) — the input method's |
| `"pointer"` | `action`, `x`, `y`, `button`, `clicks`, `mods` (the modifier keys held: a ⌘-click), `target`, `hit` (over a canvas: its topmost hit region there), `spelling` (a right press on a field's misspelled word: see Spelling), `sx`, `sy` (the place on the screen, what follows a drag into another window; `()` where a window cannot learn where it is — Wayland, `gui.platform().window_position`) |
| `"moved"` | `x`, `y` — the window's content moved on the screen (never sent on Wayland) |
| `"wheel"` | `key` (a node with `wheel: true` under the pointer), `dx`, `dy` (logical pixels; positive moves the view up and left), `x`, `y`, `mod`, `shift`, `alt`, `ctrl` — the wheel or a trackpad's two fingers |
| `"pinch"` | `key` (as `wheel`), `delta` (the change of magnification; positive zooms in), `phase` (`"start"`, `"move"`, `"end"`, `"cancel"`), `x`, `y` — a trackpad's pinch (macOS) |
| `"scrolled"` | `key`, `x`, `y` |
| `"viewport"` | `key`, `top` — a styled field's first line in view moved into another band of 16 lines (the wheel) |
| `"select"` | `key`, `selection`, `place`, `rev`, `caret`, `top`, `click_mod` — a styled field's selection moved (`report`) |
| `"hover"` | `key` (a styled field with `hover: true`), `line` and `column` (1-based, the character the pointer rests on; both `()` when it left the text, `column` `()` and `gutter: true` over the gutter), `rect` |
| `"lens"` | `key`, `line` (1-based: the line the lens sits under), `id`, `hit`, `x`, `y`, `clicks` — a press in a code field's lens (a lens is `#{ line, height, ops, id }`, `line` 1-based); `id` `"sticky"` a pinned scope's line, `"change"` the gutter's changes' lane |
| `"a11y"` | `key`, `action` (`"set_value"`, `"increment"`, `"decrement"`, `"expand"`, `"collapse"`, `"custom"` with `index` and `label`), `value` |
| `"outside"` | `key` (the modal layer), `x`, `y` — a press outside the topmost modal layer |
| `"window_focus"` | `on` |
| `"appearance"` | `dark`, `contrast`, `reduce_motion`, `reduce_transparency`, `accent` (`"#rrggbb"` or `()`), `why` (`"open"`, `"focus"` — a change missed while the window was behind —, `"theme"`, `"settings"`, `"test"`) |
| `"menu"` | `id` |
| `"open"` | `paths` — no `window`: the application was asked to open files and folders (macOS: a document opened with it in the Finder, dropped on its Dock icon, `open -a`; AppKit's `application:openURLs:`). Sent as soon as the platform's loop starts, so a program that starts the loop (`gui.prepare`) hears the documents it was launched with |
| `"open_url"` | `urls` — no `window`: the application was asked to open URLs in a scheme it declares (macOS: a `CFBundleURLTypes` entry in its Info.plist; `open myapp://…`, a link in a browser, another program handing off to it). Sent at launch, as `open` is, and whenever one arrives while it runs |
| `"new_tab"` | — no `window`: a tab bar's + button (macOS `newWindowForTab:`) |
| `"quit"` | `why` (`"quit"`, `"logout"`, `"restart"`, `"shutdown"`) — no `window`: a quit from outside the program, held for it by `gui.hold_quit(true)`; the application ends when the program does |
| `"tabs"` | `tabs` — the window ids shown as tabs with this window, in the bar's order (itself alone without a bar); sent when a window comes forward and after a `tab` set (macOS) |
| `"context"` | a context menu closed (`gui.context_menu`): `id` (the item chosen, or `()`), `items` (the titles as the native menu held them, `"-"` a separator), `picked` (a script's `context_pick` chose it) |
| `"files"` | `action` (`"hover"`: files from another program are over the window; `"drop"`: they were dropped; `"cancel"`: the hover went away), `paths`, `x`, `y` (where: on macOS the pointer's place as the files arrive; elsewhere the pointer's last place in the window — `gui.platform().drop_position`). Not sent on Linux: winit has no Wayland drag and drop (`gui.platform().file_drop`), `target` (the node there). The platform sends a file at a time; the engine sends the files of one gesture as one event |
| `"status"` | `item` (the item's id), `button` (`"left"`, or `"right"` for a right or ⌃-click), `was_open` (a panel of this item was shown as the click came, or was dismissed by it: the program closes rather than opens), `frame` `(x, y, w, h)` (the item on the screen, from its top left, in points) — no `window`: a status item clicked (`gui.status_item`) |
| `"dismiss"` | `window`, `item`, `why` (`"outside"`: a click outside it, the key window moving elsewhere; `"escape"`) — a status item's panel put away (hidden: `gui.set(w, { visible: true })` shows it under its item again, or `gui.close` it so it costs nothing while it is away) |
| `"notification"` | `id`, `action` — no `window`: a notification (`gui.notify`) clicked |

```olang no-run
let w = unwrap(gui.open({ title: "Hello", size: (360, 160) }))
let events = gui.events()
fn view(name) = [
    { key: "root", box: (0, 0, 360, 160), style: { bg: "#ffffff" } },
    { key: "name", parent: "root", role: "input", name: "Name", box: (24, 24, 312, 36),
       edit: { value: name, placeholder: "Your name" },
       style: { border: "#d4d4d8", border_width: 1, radius: 6, pad: (0, 10, 0, 10) } },
    { key: "hi", parent: "root", role: "status", box: (24, 80, 312, 20),
       text: if name == "" => "" else => "Hello, " + name }]
gui.apply(w, view(""))
gui.apply(w, [{ op: "focus", key: "name" }])
let mut going = true
while going {
    let e = unwrap(chan.recv(events))
    let kind = e.kind
    if kind == "changed" => { gui.apply(w, view(e.value)); () }
    else if kind == "close_requested" => { going = false }
}
gui.close(w)
```

**The main thread.** macOS requires the platform's event loop on a
process's first thread. olang runs every program on a thread of its
own, so the first thread is free: the first `gui.open` starts the loop
there, and a program that never opens a window never starts one. When
the program ends — finishing, raising, `os.exit`, or a signal — its
windows go with it. While a window is open, a program waiting on
`gui.events()` is not reported as a deadlock: input can arrive.

**Threads.** The program runs on a thread of its own, the platform's
loop on the main thread, and (on macOS) every GPU window is drawn and
presented on a render thread: the main thread lists a frame and hands
it over whole, so neither a program's long turn nor a slow frame holds
up input — scrolling, hover and pressed looks, fields and transitions
keep the display's refresh while a turn runs. `gui.measure` and
`gui.apply` never wait for a frame being listed: text is shaped by two
systems sharing one cache, and a patch is read before the window's lock
is taken. `GUI_RENDER_THREAD=0` draws on the main thread instead;
`GUI_HOLDS=1` records how long the engine's locks are held and waited
for (a measurement's).

**Rendering.** The GPU renderer (wgpu: Metal, Direct3D 12, Vulkan) is
the default; the software renderer (tiny-skia) is the reference it is
checked against (`tests/gui_test.rs`), the fallback where no GPU adapter
works, and what headless windows draw with. Both blend in sRGB-encoded
space and draw glyphs from the same rasterizer, so they agree to within
antialiasing. Text is shaped by parley — complex scripts, bidi, font
fallback, dictionary word breaks for Chinese, Japanese, and Thai.

A window keeps its last frame and draws only what changed: each frame's
primitives are hashed into 64-pixel tiles, the tiles whose primitives
changed are redrawn over the kept frame, a scroll region scrolled by
whole pixels moves the kept pixels with it (only what it uncovers is
drawn), and a frame that changes no pixel is not presented
(`tests/gui_damage_test.rs` holds damaged frames to whole ones).
`OLANG_GUI_FULL_REDRAW=1` draws every frame whole; `OLANG_GUI_GPU_TIME=1`
says each frame's GPU time and the share it drew. `gui.read(_, "render")`
(any first argument) answers the frames drawn and left unchanged, the
pixels drawn, and the bytes the glyph atlas (up to four 2048² pages,
the least recently drawn emptied), pictures' textures, kept frames and
the glyph and shape caches hold.

**Platforms.** Run on macOS (the GPU renderer, the menu bar, the
accessibility tree as NSAccessibility). Linux is Wayland, and X11 where
there is no Wayland display: with neither `WAYLAND_DISPLAY` nor `DISPLAY`
set, `gui.open` answers `Err`. A Linux window says an application id
(`OLANG_APP_ID`, else the running program's file name), which a desktop
entry names as its `StartupWMClass`. The Linux build compiles and its
windowless parts are tested; no window has been tried on a Linux display
with these changes. Windows builds but is
unverified ([Platforms](stability.md#platforms)).

## `toad` — game kernels, swarms and frames

`toad` is olang's module for games. A game keeps its few things
(the player, the score) in its model; the many (sparks, bullets,
fireflies) live in a **swarm**: columns of numbers the engine owns, moved
by a **kernel**, a plain olang function compiled for the CPU and the GPU.

```olang no-run
fn spark(p, w) = { pos: p.pos + p.vel * w.dt, life: p.life - w.dt, dead: p.life <= 0.0 }
let k = toad.kernel(spark, { pos: (0.0, 0.0), vel: (0.0, 0.0), life: 1.0 }, #{})?
let s = toad.swarm(k, 100000, "show")?
toad.spawn(s, 24, { vel: ("cone", (0.0, 300.0), 0.4), life: ("between", 0.3, 0.8) })
toad.step(s, { dt: 1.0 / 120.0 })
toad.frame([{ swarm: s, color: "#ff9a3c", radius: 6.0 }], { size: (1280, 720), live: "game" })
```

| Function | |
|---|---|
| <a id="toad-kernel"></a>`toad.kernel(f, fields, world)` | compile `fn(p, w) = #{ field: new value }`: `fields` and `world` map names to defaults (a number, or a pair); `"dead"` removes an entity; refused, with the reason, where a GPU cannot follow |
| <a id="toad-swarm"></a>`toad.swarm(kernel, max, kind, seed)` | `"play"`: on the CPU, every core, deterministic, its dead removed; `"show"`: on the GPU, for what is only seen; `seed` starts its random stream (a swarm made again draws the same) |
| <a id="toad-spawn"></a>`toad.spawn(swarm, n, fields)` | values or generators per entity: `("between", lo, hi)`, `("cone", dir, spread)`, `("disc", centre, r)`, `("box", lo, hi)`; `"seed"` restarts the stream |
| <a id="toad-step"></a>`toad.step(swarm, world)` | one step of every entity: `#{ alive, died }` |
| <a id="toad-sync"></a>`toad.sync(swarm)` | wait for a show swarm's queued steps |
| <a id="toad-count"></a>`toad.count(swarm)` | how many entities |
| <a id="toad-read"></a>`toad.read(swarm, field)` | one field of every entity (read back from the GPU for a show swarm) |
| <a id="toad-wgsl"></a>`toad.wgsl(kernel)` | the WGSL a kernel runs as |
| <a id="toad-ops"></a>`toad.ops(kernel)` | how many scalar operations it compiled to |
| <a id="toad-gpu"></a>`toad.gpu()` | the GPU and its backend |
| <a id="toad-input"></a>`toad.input()` | the keyboard, mouse and gamepads as switches: `#{ down, pressed, released }` since the last read, the sticks `left` and `right`, the triggers `lt` and `rt`, `pads` connected, and `mouse` (points from the window's top left) |
| <a id="toad-press"></a>`toad.press(key, down)` | press or let go of a key as a hand would (scripts and tests) |
| <a id="toad-clear"></a>`toad.clear(swarm)` | empty a swarm |
| <a id="toad-wanted"></a>`toad.wanted(name)` | whether the live picture wants a new frame (a window drew the last one); `toad.frame` skips one it does not |
| <a id="toad-shared"></a>`toad.shared(name)` | the ID of the live picture's shared frames (drawn with `"share": true`), for another process's image `("shared", id)`: the frame stays on the GPU (macOS) |
| <a id="toad-scripted"></a>`toad.scripted(on)` | hear only `toad.press`: the windows' keys and the gamepads are ignored (demos and tests) |
| <a id="toad-audio"></a>`toad.audio()` | the sound output: `Ok(#{ device, rate, channels, voices })` or `Err(why it is silent)` |
| <a id="toad-sound"></a>`toad.sound(spec)` | a sound from a `file` (WAV, Ogg Vorbis) or the synth (`wave`, `freq`, `to`, `attack`, `hold`, `decay`, `volume`, `cutoff`, …, or `layers`) |
| <a id="toad-sound_info"></a>`toad.sound_info(sound)` | `#{ seconds, channels, rate, peak }` |
| <a id="toad-play"></a>`toad.play(sound, opts)` | a voice: `volume`, `pan`, `pitch`, `loop`, `music`, `fade`, `at` (begun so many seconds into the sound) |
| <a id="toad-stop"></a>`toad.stop(voice, fade)` | fade a voice out and let it go |
| <a id="toad-tune"></a>`toad.tune(voice, opts)` | change a playing voice's `volume`, `pan`, `pitch` |
| <a id="toad-volume"></a>`toad.volume(bus, v)` | `master`, `fx` or `music` |
| <a id="toad-listen"></a>`toad.listen(sound, seconds)` | mix a sound offline (tests): `#{ peak, rms, voices_left }` |
| <a id="toad-tape"></a>`toad.tape(path)` | what is heard (the mixer's output, every bus, after the limiter) written to `path` as a 16-bit WAV from now, silence too, so its time is the clock's: `#{ rate, channels }`. `toad.tape(())` ends it: `#{ path, frames, rate, channels, ms }`, `()` when none was on. An error with no output device (or `TOAD_MUTE=1`): nothing is mixed there |
| <a id="toad-mic"></a>`toad.mic(path)` | a microphone written to `path` as a WAV from now: `#{ rate, channels, device, kind }`; macOS asks the person the first time. `toad.mic(#{ path, device })` names which (a name of `toad.mics()`); else the one `toad.mics()` says is `chosen`. `toad.mic(())` ends it: `#{ path, frames, rate, channels, ms, peak, device }` — `peak` the loudest sample (0…1), near 0 when nothing was heard. An application that does not say why it wants the microphone (`NSMicrophoneUsageDescription` in its Info.plist) is refused here, not ended by macOS at the ask |
| <a id="toad-mics"></a>`toad.mics()` | the microphones here, opening none: `[#{ name, kind, system, chosen }]` — `kind` how it is connected (`"built-in"`, `"bluetooth"`, `"usb"`, `"other"`: CoreAudio's transport), `system` the one the system's settings name, `chosen` the one `toad.mic` takes when none is named: the system's, unless that is a Bluetooth headset's and the machine has one built in (a headset's own microphone puts the headset in its call mode: what it plays drops to telephone quality with a hiss, and a voice through it is poor) |
| <a id="toad-hold"></a>`toad.hold(keys)` | exactly these keys down, nothing pressed or let go (where a replay left them) |
| <a id="toad-drop"></a>`toad.drop(id)` | let go of a swarm or a physics world |
| <a id="toad-warm"></a>`toad.warm(world)` | build its collision structures now: the first step costs no more than the rest |
| <a id="toad-walk"></a>`toad.walk(world, body, delta, opts)` | walk a kinematic body as a character: walls, slopes (`slope`), steps (`step`), the ground (`snap`), one-way platforms; `#{ moved, grounded, sliding }` |
| <a id="toad-physics"></a>`toad.physics(opts)` | a 2D physics world (`gravity`, `scale`: world units to a metre) |
| <a id="toad-body"></a>`toad.body(world, props)` | a rigid body: `kind`, `shape` (circle, box, capsule, poly, chain), `size`, `at`, `rot`, `vel`, `density`, `friction`, `bounce`, `sensor`, … or `parts` |
| <a id="toad-unbody"></a>`toad.unbody(world, body)` | remove a body and its joints |
| <a id="toad-push"></a>`toad.push(world, body, props)` | `impulse`, `force`, `torque`, `vel`, `spin`, or `at`/`rot` (a teleport; a kinematic body's next place) |
| <a id="toad-joint"></a>`toad.joint(world, a, b, props)` | `pin`, `weld`, `slide`, `rope` or `spring`, anchored at `at_a` and `at_b` |
| <a id="toad-unjoint"></a>`toad.unjoint(world, joint)` | remove a joint |
| <a id="toad-simulate"></a>`toad.simulate(world, dt)` | one step: the touches that started or stopped, `#{ a, b, start, sensor, at, normal }` |
| <a id="toad-pose"></a>`toad.pose(world, body)` | `#{ at, rot, vel, spin, was_at, was_rot }` |
| <a id="toad-ray"></a>`toad.ray(world, from, to, opts)` | the first body a ray meets: `#{ body, at, normal, t }`, or `()` |
| <a id="toad-overlap"></a>`toad.overlap(world, at, radius, opts)` | the bodies within `radius` of `at` |
| <a id="toad-collide"></a>`toad.collide(swarm, world, opts)` | a swarm against the bodies: pushed out, bounced, killed or marked; `#{ hits, died }` (a show swarm collides on the GPU and answers no counts) |
| <a id="toad-meet"></a>`toad.meet(a, b, opts)` | two play swarms meeting: killed or marked; `#{ met, died_a, died_b }` |
| <a id="toad-frame"></a>`toad.frame(layers, view)` | draw swarms, shapes (circle, box, capsule, ring, triangle, line, each with a material) and sprites (pictures or text) in order into an HDR target, lit, bloomed, graded and tone mapped; `"live": name` shows it in a `gui` window as the image `("live", name)`; `"png": true` answers its pixels, `"probe": [(x, y)]` the colours there |

Colours are sRGB as written, `(r, g, b, a)` or `"#rrggbb"`; `glow` takes
a shape past white.

**Light.** A view with `gi` above zero is lit: 2D global illumination
by radiance cascades, at `gi_res` (4: a quarter of the frame). A shape
with `emit: k` gives light, one with `cast: true` blocks it (a soft
shadow behind, its faces lit by what shines on them), and every other
shape is a surface, its colour times the light that reaches it plus
`ambient`. A swarm layer with `light` pools that much light `reach`
world units around each point (no shadow). The finish: `bloom`,
`exposure`, `contrast`, `saturation`, `tint`, `grain`, `vignette`, then
AgX. Show swarms, `toad.gpu` and `toad.frame` need a GPU
(the native build with `gui`); kernels and play swarms run anywhere.

**Materials.** A shape's surface is drawn in code: `pattern` (`noise`,
`stripes`, `dots`, `water`, `rings`, `checker`, `gradient`, `radial`,
`cells`) between `color` and `color2`, `scale` world units across,
moving at `speed` (the view's `time`, seconds), turned by `angle`, from
`seed`; `relief` (a bevel that deep at its edges), `bump` (the pattern
raised) and `gloss` (0 to 1: a highlight). A raised or glossy surface is
shaded from where its light comes from (outside it, for one that casts);
unlit, from a fixed sun at the upper left. These keys can sit in a map
given as the shape's `material`, the shape's own keys winning over it
(`()` takes one away). `lit: false` shows a shape's colour as written.

**Sound.** A small mixer (feature `audio`, native): sounds made in code
by a synth of waves, slides, envelopes, a low-pass and layers (an arcade
game needs no files), or read from WAV and Ogg Vorbis; voices with a
volume, a pan, a pitch and a loop on the effects or the music bus,
faded so nothing clicks, summed through a soft limiter. The output opens
the first time a sound plays; with no device, or `TOAD_MUTE=1`, sounds
play silently.

**Physics.** A world steps rigid bodies (rapier underneath, deterministic
run to run) in the game's own units: `scale` world units make a metre
for the solver, and positions, sizes, speeds and gravity go in and come
out in world units. Bodies and joints are numbered; a body's touches come
back from `toad.simulate` once a step. Play swarms collide by a grid of
their own rather than as bodies: `toad.collide` against a world's
bodies, `toad.meet` against another play swarm. Tens of thousands of
entities a step cost a fraction of a millisecond, the same every run.

**The screen.** A layer with `screen: true` is placed in points from the
window's top left, y down (`ui_scale` pixels a point), drawn over the
finished frame with its colours as written: no camera, no light, no
bloom or grading. A game's menus and HUD are drawn this way. A sprite's
`anchor` says which of its points `at` is ((0, 0) its top left).
Sprites can also give light (`emit`) and block it (`cast`).

**Text in the world.** A sprite with `text` instead of `src` is that
text: `size` is its font size in world units, with `color`, `glow`,
`font` (`"body"`, `"mono"` or a family), `weight`, `italic`, `align` and
`rot`. It is set at the size it shows (a step of a fifth of an octave),
so it stays sharp at any zoom, and shows its colour as written unless
`lit: true`.

## `http` — HTTP

`http` covers both sides of the web: a client for calling APIs, and
`http.serve`, a blocking HTTP/1.1 server with keep-alive and a bounded
worker pool. The design leans on the rest of the language rather
than inventing its own idioms: requests are fallible so they return
`Result`, a response is an ordinary struct-like value, and a server
handler is just a function from request to response. (`no-run`: network.)

A client response (an `HttpResponse`, the shape `http.response` builds)
carries `status` (Int), `body` (String, or Bytes with `"bytes": true`),
`headers` (a map of lowercased header name to its value, a list of the
values for a header sent more than once, as `set-cookie` is), and
`success` (Bool, true for 2xx):

| Function | Description |
|---|---|
| <a id="http-get"></a><a id="http-post"></a><a id="http-put"></a><a id="http-delete"></a>`http.get(url[, opts])` / `http.post(url, body[, opts])` / `http.put` / `http.delete` | requests |
| <a id="http-request"></a>`http.request(method, url, body[, opts])` | any method |
| <a id="http-parse_url"></a>`http.parse_url(url)` | split a URL into parts: `Ok({ scheme, host, port, path, query, fragment })`, `port`, `query` and `fragment` `()` when the URL names none |
| <a id="http-encode_query"></a><a id="http-decode_query"></a>`http.encode_query(map)` / `http.decode_query(s)` | query strings — `encode_query` answers the text (`"q=a%20b&page=2"`, no `?`): it takes a `#{}` map or a `{ }` record, keys in its order, each value a string, a number, a Bool or a list of them (the name repeated for each); anything nested raises. `decode_query` answers a map: a name given once its string, a name given more than once a list of its strings in order (`"t=a&t=b"` is `#{ "t": ["a", "b"] }`) |
| <a id="http-serve"></a>`http.serve(port, handler[, options])` | serve `handler(request)` on a bounded worker pool; blocks the calling program |
| <a id="http-response"></a><a id="http-response_with_headers"></a>`http.response(status, body)` / `http.response_with_headers(status, body, headers)` | build responses: an `HttpResponse` of the client's shape, `{ status, body, headers, success }`, `headers` a map; `body` is text or Bytes (served raw, with `bytes: true` as the client says it) |
| <a id="http-shutdown"></a>`http.shutdown()` | ask every running `http.serve` to drain: no new connections, in-flight requests finish (up to `drain_ms`), and `serve` returns `Ok` — what an [`os.on_shutdown`](#os--operating-system) handler calls |
| <a id="http-defer"></a><a id="http-respond"></a>`http.defer()` / `http.respond(ticket, response)` | park the connection a handler is answering and complete it later, from any thread |
| <a id="http-hold"></a><a id="http-notify"></a><a id="http-notify_all"></a><a id="http-held"></a>`http.hold(topic)` / `http.notify(topic, response)` / `http.notify_all(response)` / `http.held(topic)` | park the current request under a topic; answer every connection held under it (the count answered); count what is parked |

Every client verb takes an optional trailing **options map** — this is
how a request carries headers, a timeout, and authentication:

| Option | Meaning |
|---|---|
| `"headers"` | map of header name → string value |
| `"timeout_ms"` | whole-request timeout in milliseconds (30 s unless given); past it the request answers `Err("timed out")` |
| `"bearer"` | sets `Authorization: Bearer <token>` |
| `"basic"` | `(user, password)` tuple: HTTP basic auth |
| `"bytes"` | `true`: the response `body` is `Bytes`, not text (an image, an archive) |

A request that fails otherwise answers an `Err` that says its cause (a
refused connection, a body cut short, a URL that does not parse).
An unknown option key raises rather than being ignored — a typo'd option
must not become a request that quietly lacked its auth header.

```olang no-run
let resp = unwrap(http.get("https://api.example.com/me", {
    bearer: os.get_env("API_TOKEN") |> unwrap,
    timeout_ms: 5000,
    headers: { accept: "application/json" },
}))
println(to_string(resp.status))
println(show(resp.headers["content-type"]))
let data = unwrap(json.parse(resp.body))
println(data.message)
```

### Serving

`http.serve(port, handler)` binds `127.0.0.1:port` (port `0` picks a free
one, reported on stdout as `listening on http://127.0.0.1:PORT`; the
`bind` option names another address, `"0.0.0.0"` for the machines on
the network) and blocks
the calling program while a bounded worker pool handles independent
connections concurrently. The default worker count is the host's available
parallelism; `OLANG_HTTP_WORKERS` overrides it. Each worker owns an isolated
interpreter clone, while stateful native handles such as SQLite connections
synchronize their own access.

HTTP/1.1 keep-alive is honored, pipelining included: requests a client
sends back to back on one connection are each answered, in order. Idle
connections time out, each connection
has a request cap, and a full bounded queue receives `503` rather than growing
threads or memory without limit. A burst of connections faster than the
server accepts them is held by the kernel's accept queue, which the
server asks to be 4096 long; the kernel caps it (`somaxconn`: 4096 on
Linux, 128 on macOS unless raised), and connections past it are reset
by the kernel, before any `503` can be sent. The handler receives a request struct:

| Field | Contents |
|---|---|
| `req.method` | `"GET"`, `"POST"`, ... (uppercased) |
| `req.path` | the path, without the query string |
| `req.query` | map of decoded query parameters (a name given more than once: a list of its values) |
| `req.headers` | map of headers, keys lowercased (a header sent more than once: a list of its values, in order) |
| `req.body` | the request body as text (bytes that are not UTF-8 read as U+FFFD) |
| `req.body_bytes` | the request body as `Bytes`, exactly as sent (an upload, an image) |
| `req.remote_addr` | client socket address (`ip:port`) |

An optional map/object configures the bounded server:

| Option | Default |
|---|---|
| `workers` | available host parallelism / `OLANG_HTTP_WORKERS` |
| `queue_capacity` | `workers * 64` (minimum 64) |
| `max_requests_per_connection` | `100` |
| `idle_timeout_ms` | `5000` |
| `write_timeout_ms` | `10000` |
| `max_header_bytes` | `65536` |
| `max_body_bytes` | `10485760` (10 MB) |
| `request_timeout_ms` | `30000` |
| `bind` | `"127.0.0.1"` — the address to listen on |
| `trust_proxy` | `false` — when true, `req.remote_addr` is the first entry of `X-Forwarded-For` (a header anyone can send, so only behind a proxy you control) |
| `drain_ms` | `5000` — how long a drain (`http.shutdown()`) waits for the requests in flight before the rest are cut. While draining, every response says `Connection: close` and no further request is read off a kept-alive connection |

The handler returns either a bare string (a `200 text/plain`) or a response
built with `http.response`/`http.response_with_headers` — pass headers as a
map literal so keys like `Content-Type` can contain `-`. A handler error
becomes a `500`; the server keeps running through both.

Abuse is answered precisely, with the connection closed: a malformed
request line, an unparseable `Content-Length`, or two `Content-Length`
values that differ is a `400`, a header block
past `max_header_bytes` a `431`, a declared body past `max_body_bytes` a
`413`, and a request that has not arrived in full within
`request_timeout_ms` a `408` — the whole-request deadline is what stops
a client dribbling one byte at a time from holding a worker forever,
which per-read timeouts alone cannot. Each connection holds a worker
while its request arrives, so as many half-sent requests as there are
workers delay the rest by up to `request_timeout_ms`; lower it for a
server open to clients you do not trust. A body sent with
`Transfer-Encoding: chunked` (a streaming upload) is read whole, and
counts against `max_body_bytes` as it arrives. Chunked together with a
`Content-Length` is a `400`, and any other transfer-coding a `501`. Header values a handler returns
are flattened to one line (CR and LF become spaces), so interpolating
untrusted text into a header cannot split the response or inject
headers. A handler's own `Content-Length`, `Transfer-Encoding`
and `Connection` headers are left out: the server frames the response.

```olang no-run
fn handle(req) = {
    if req.path == "/hello" => "hi, " + (req.query.name ?? "anonymous")
    else if req.method == "POST" =>
        http.response_with_headers(201, req.body, #{ "Content-Type": "application/json" })
    else => http.response(404, "no route for " + req.path)
}
http.serve(8080, handle, { workers: 8, queue_capacity: 512 })
// blocks the calling program; Ctrl-C to stop
```

See [`examples/web/webserver/`](../examples/web/webserver/) for a complete JSON API
with a router (`:id` path parameters) over a SQLite store, and
[`examples/web/app/`](../examples/web/app/) for a full-stack issue tracker — the
same server also delivering its own browser frontend from disk.

## `db` — SQLite

`db` is an embedded SQLite database, so a program can keep structured
data without running a database server. You open a connection and pass
its handle to every call. Opening `:memory:` gives you a fresh database
that lives only in memory, which is how the examples below run in the
test suite.

| Function | Description |
|---|---|
| <a id="db-open"></a>`db.open(path)` / `db.open(path, opts)` | open or create (`":memory:"` for in-memory); options below |
| <a id="db-execute"></a>`db.execute(conn, sql)` / `db.execute(conn, sql, params)` | run a statement; `?` placeholders — `Ok(rows changed)` |
| <a id="db-query"></a>`db.query(conn, sql)` / with `params` | `Ok` of the rows, as a list of maps |
| <a id="db-query_one"></a>`db.query_one(conn, sql)` / with `params` | `Ok(row)`, the first row as a map, or `Ok(())` when there is none (unambiguous, since a row is always a map) |
| <a id="db-query_rows"></a>`db.query_rows(conn, sql)` / with `params` | the columns and the rows as SQL has them: `#{ "columns": [#{ "name", "decltype", "index" }], "rows": [[value, …]] }` |
| <a id="db-query_frame"></a>`db.query_frame(conn, sql, params?, timeout_ms:)` | `Ok` of the rows as a Frame: a column per result column, typed by its values (Int, Float, String; Int and Float together a Float column), a column declared `DATE` a Date and `DATETIME`/`TIMESTAMP` a Datetime (ISO text, or a Datetime's epoch seconds), `BOOLEAN` a Bool; NULL is null. A repeated name gets a suffix (`a`, `a_2`) |
| <a id="db-insert_frame"></a>`db.insert_frame(conn, table, frame, create = true, replace = false)` | every row of a Frame, in one transaction (or the open one): with `create`, the table is made first if missing, its column types from the Frame's (`INTEGER`, `REAL`, `TEXT`, `BOOLEAN`, `DATE`, `DATETIME`); `replace: true` drops it first. Dates and datetimes are written as ISO text, a Category as its level, a null or NaN as NULL — `Ok(rows inserted)`, and `db.query_frame` reads the same Frame back |
| <a id="db-cursor"></a>`db.cursor(conn, sql)` / with `params` | a statement to read a piece at a time — `Ok(cursor)` |
| <a id="db-next"></a>`db.next(cur, n)` | up to `n` more rows of a cursor, each a list; `[]` at the end |
| <a id="db-columns"></a>`db.columns(cur)` | a cursor's columns, as `db.query_rows` has them |
| <a id="db-close_cursor"></a>`db.close_cursor(cur)` | finish a cursor now |
| <a id="db-interrupt"></a>`db.interrupt(conn)` | stop the statement the connection is running, from any task |
| <a id="db-transaction"></a>`db.transaction(conn, f)` | `f(conn)` inside a transaction: commit unless `f` returns an `Err` or raises, which roll back; `f`'s result is handed through. Transactions on one connection are serialized across threads — a second `db.transaction` waits for the first to end — so the http workers of a served app may share a connection; plain statements from another thread do not wait, and join whatever transaction is open |
| <a id="db-migrate"></a>`db.migrate(conn, steps)` | bring the schema to the head of `steps` (a list of versions, each a list of SQL); a `schema_version` table records progress, each version runs in its own transaction, a failing statement is named — `Ok(version)`. A database whose recorded version is past the head of `steps` (a newer program wrote it) is an `Err` naming both versions, and is left as it is |
| <a id="db-begin"></a><a id="db-commit"></a><a id="db-rollback"></a>`db.begin(conn)` / `db.commit(conn)` / `db.rollback(conn)` | transactions by hand |
| <a id="db-close"></a>`db.close(conn)` | close the handle (its open cursors are finished first); a connection no value holds any more closes by itself once its cursors are dropped |

Values: NULL is `()`, INTEGER an `Int`, REAL a `Float`, TEXT a `String`.
A BLOB is `Bytes` from `db.query_rows` and `db.next`; `db.query` and
`db.query_one` answer it as a `String` (invalid UTF-8 replaced). A `Bool` binds as `1`/`0`, `Bytes` as a BLOB.

```olang
let conn = unwrap(db.open(":memory:"))
unwrap(db.execute(conn, "CREATE TABLE scores (name TEXT, points INTEGER)"))
unwrap(db.begin(conn))
unwrap(db.execute(conn, "INSERT INTO scores VALUES (?, ?)", ["ada", 99]))
unwrap(db.execute(conn, "INSERT INTO scores VALUES (?, ?)", ["bob", 82]))
unwrap(db.commit(conn))

let rows = unwrap(db.query(conn, "SELECT name, points FROM scores ORDER BY points DESC"))
for row in rows {
    println(`${row.name}: ${row.points}`)
}
unwrap(db.close(conn))
```

**Frames.** `db.query_frame` reads a result straight into typed
columns and `db.insert_frame` writes one back: no list of maps between
the database and the data stack.

```olang
let c = unwrap(db.open(":memory:"))
let sales = ods.frame({
    day: ods.series(["2026-01-05", "2026-01-06", "2026-01-07"]).to_date(),
    store: ["north", "south", "north"],
    revenue: [1200.5, 980.0, 1410.25],
})
println(unwrap(db.insert_frame(c, "sales", sales)))        // 3
let back = unwrap(db.query_frame(c, "SELECT * FROM sales WHERE revenue > ?", [1000.0]))
println(back["day"].max())                                  // 2026-01-07
println(back["revenue"].sum())                              // 2610.75
unwrap(db.close(c))
```

**Opening.** `db.open(path, { readonly: true, create: false })` —
both optional, and the defaults are read-write and create:

- `readonly: true` opens with `SQLITE_OPEN_READ_ONLY`: SQLite refuses
  every write (`Err("db.execute: attempt to write a readonly
  database")`), and a missing file is refused rather than made.
- `create: false` opens read-write but refuses a missing file:
  `Err("db.open: no database at <path> (create: false)")`.
- `readonly: true` with `create: true` is an `Err`.

A SQLite URI filename is read as a URI, so its parameters work too:
`db.open("file:/data/app.db?mode=ro")` (also `mode=rw`, `mode=rwc`,
`mode=memory`, `cache=shared`, `immutable=1`). Escape `%`, `?`, and `#`
in the path as `%25`, `%3F`, and `%23`. Under a capability manifest, a
read-only open (either way) needs `fs = "read"`; any other file open
needs full `fs`.

**Rows as SQL has them.** A `db.query` row is a map: its keys come in
the SELECT's order (a map keeps its keys' order), but two columns of one
name collapse into one, and a result with no rows says nothing about
its columns. `db.query_rows` keeps all
of it: the columns in order, each with its declared type (`decltype`,
`()` for an expression), repeated names kept, known with zero rows; the
rows as lists in the same order.

```olang
let c = unwrap(db.open(":memory:"))
unwrap(db.execute(c, "CREATE TABLE p (name TEXT, photo BLOB)"))
unwrap(db.execute(c, "INSERT INTO p VALUES (?, ?)", ["ann", bytes.from_list([0, 255])]))
let r = unwrap(db.query_rows(c, "SELECT name, photo, 1 AS name FROM p"))
assert_eq(map(r.columns, (k) => k.name), ["name", "photo", "name"])
assert_eq(map(r.columns, (k) => k.decltype), ["TEXT", "BLOB", ()])
assert_eq(r.rows, [["ann", bytes.from_list([0, 255]), 1]])
unwrap(db.close(c))
```

**Cursors.** `db.query` and `db.query_rows` read a whole result before
they answer. `db.cursor(conn, sql, params?, opts?)` prepares the
statement and reads nothing; each `db.next(cur, n)` steps it for up to
`n` more rows (lists, as `db.query_rows`'s), and answers `[]` once the
rows run out. Reading the first screen of a ten-million-row SELECT
costs that screen, not the rest.

```olang
let c = unwrap(db.open(":memory:"))
let cur = unwrap(db.cursor(c, "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n LIMIT 10000000) SELECT i FROM n"))
assert_eq(map(unwrap(db.columns(cur)), (k) => k.name), ["i"])
assert_eq(unwrap(db.next(cur, 3)), [[1], [2], [3]])
assert_eq(unwrap(db.next(cur, 2)), [[4], [5]])
unwrap(db.close_cursor(cur))
unwrap(db.close(c))
```

A cursor's lifetime:

- It holds its statement until the rows run out (finished then, at
  once), `db.close_cursor(cur)`, the last copy of the handle is dropped
  (finished when the connection is next free — a drop never waits on a
  running statement), or `db.close` of its connection. `db.next` on a
  closed cursor answers `Err("db.next: the cursor is closed")`; after
  `db.close`, `Err("db.next: connection is closed")`. `db.columns` works
  throughout.
- An open cursor is an active read. In SQLite's default
  (rollback-journal) mode it holds a shared lock on the file, so another
  connection's write waits for it (up to the 5 s busy timeout, then
  `Err("… database is locked")`); in WAL mode (`PRAGMA
  journal_mode=WAL`) readers and a writer do not block each other.
  Close a cursor you have finished with.
- The connection stays usable while a cursor is open: other statements
  and other cursors run on it between reads. Writing to the table a
  cursor reads leaves what the cursor reads next undefined (SQLite's
  rule); read to the end, or use a second connection.
- A `db.next` that fails — an SQL error, an interrupt, a timeout —
  finishes the cursor: that call answers the `Err` (the rows it had
  read are dropped), and every later one answers `Err("db.next: the
  cursor failed: <why>")`.
- A cursor may be read from any task; reads of one connection take turns.

**Stopping a statement.** Every statement a connection runs can be
stopped from outside it:

- `db.interrupt(conn)` (or a cursor) stops the statement the connection
  is running at that moment — a `db.query`, `db.execute`,
  `db.query_rows`, or `db.next` on any task. It is meant to be called
  from another task than the one running the statement: it takes no
  lock, so it answers at once, and the stopped call answers
  `Err("db.<fn>: interrupted")` within a few thousand SQLite
  instructions. The connection stays usable, and an interrupt affects
  nothing that starts after the statement it stopped (with nothing
  running, it does nothing). An open cursor between reads is not
  running: close it instead.
- `timeout_ms` bounds one call: `db.query(conn, sql, params, #{
  "timeout_ms": 500 })` answers `Err("db.query: timed out after 500
  ms")` when the statement runs longer. It is taken by `db.execute`,
  `db.query`, `db.query_one`, `db.query_rows`, and `db.cursor` (where
  it bounds each `db.next`). The options map may stand where the params
  would: `db.query(conn, sql, { timeout_ms: 500 })`.

Both work through a progress handler SQLite calls every thousand
virtual-machine instructions, not `sqlite3_interrupt` (whose flag stays
set while any statement on the connection is active — an open cursor
would make one interrupt fail every later statement). A statement
waiting for another connection's lock (the busy timeout) is not running
instructions, so it is not stopped until it gets the lock or gives up.

```olang
let c = unwrap(db.open(":memory:"))
let endless = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT count(*) FROM n"
let t = spawn { time.sleep(50); db.interrupt(c) }
assert_eq(db.query(c, endless), Err("db.query: interrupted"))
task.join(t)
assert_eq(db.query(c, endless, { timeout_ms: 50 }), Err("db.query: timed out after 50 ms"))
assert_eq(len(unwrap(db.query(c, "SELECT 1"))), 1)
unwrap(db.close(c))
```

**Threads.** Each connection has its own lock, held for one statement
(one `db.next`): tasks with their own connections run side by side, and
tasks sharing a connection take turns. `db.interrupt` is the one call
that never waits for that lock.

## `dom` — the browser

When olang runs in a browser (the [WebAssembly build](wasm.md)), the page itself becomes a device the program can drive:
`dom` is that device's API. olang does not wrap the DOM object model:
it treats the page as a *rendering target with controls*. You query
elements, wire events, render by writing HTML, reach for node-level
operations when a full re-render would be too blunt, and schedule work
with timers and animation frames; everything else is ordinary olang.

| Function | Description |
|---|---|
| <a id="dom-available"></a>`dom.available()` | `true` in the browser, `false` in a native build: the one `dom` function that works everywhere, so code shared by both can skip event wiring rather than raise |
| <a id="dom-query"></a>`dom.query(sel)` | first element matching a CSS selector — an error if none matches |
| <a id="dom-set_text"></a><a id="dom-get_text"></a>`dom.get_text(el)` / `dom.set_text(el, s)` | read / write an element's text content |
| <a id="dom-set_html"></a>`dom.set_html(el, html)` | replace an element's inner HTML — the render primitive |
| <a id="dom-value"></a><a id="dom-set_value"></a>`dom.value(el)` / `dom.set_value(el, s)` | read / write a form control's value |
| <a id="dom-focus"></a>`dom.focus(el)` | focus an element; answers whether it holds focus afterwards (a hidden or disabled control does not take it) |
| <a id="dom-active_id"></a>`dom.active_id()` | the id of the focused element, or `""` — the read side of `focus`, so a repaint can leave an in-progress edit alone |
| <a id="dom-prefers_dark"></a>`dom.prefers_dark()` | does the page prefer a dark color scheme — what a themed canvas or SVG needs to pick its palette |
| <a id="dom-confirm"></a>`dom.confirm(message)` | the browser's yes/no dialog, `true` on accept |
| <a id="dom-read_file"></a>`dom.read_file(el, callback)` | the first file a file input holds, delivered to the callback as `#{ "name", "size", "type", "base64" }` (or `#{ "error": … }`) |
| <a id="dom-on"></a>`dom.on(el, event, handler)` | attach an event handler (see below); additive — binding the same element and event again adds a listener |
| <a id="dom-off"></a>`dom.off(el, event)` | detach every handler `dom.on` attached to `el` for `event` (`"*"`: every event) and release them; answers how many |
| <a id="dom-window"></a><a id="dom-document"></a>`dom.window()` / `dom.document()` | handles `dom.on` accepts for the events that fire there and do not bubble to the body: `online`, `offline`, `focus`, `blur` on the window (the first two carry `online` in their event map), `visibilitychange` on the document (carries `hidden`) |
| <a id="dom-on_error"></a>`dom.on_error(handler)` | hear every failed dispatch — a handler that raised, or a trap under one — as `#{ "error", "output", "trap" }`, after the failed dispatch has ended; the session goes on. `window.olangOnError` is the page-side twin |
| <a id="dom-fetch"></a>`dom.fetch(method, path, body, callback)` | asynchronous HTTP from the page — the callback receives the response text |
| <a id="dom-fetch_json"></a>`dom.fetch_json(method, path, body, callback)` | `dom.fetch`, but the callback receives the parsed value directly |
| <a id="dom-request"></a>`dom.request(method, path, body, callback)` | the whole response — `#{ "status", "headers", "body" }`, status `0` with an `"error"` when no server answered — so a handler tells a 404 from a 500 from a network failure; the response also carries `network_ms` (the send to the last byte) and `queue_ms` (the wait for the runtime to be free) |
| <a id="dom-request_with"></a>`dom.request_with(method, path, body, headers, callback)` | `dom.request` with request headers — a bearer token, another content type |
| <a id="dom-find"></a>`dom.find(selector)` | the first match, or `()` when nothing matches — the lookup for an element that may be absent (`dom.query` raises on a miss, and a raise inside a handler takes the page down) |
| <a id="dom-patch"></a>`dom.patch(el, node)` | reconcile the element's children with a `web.html` node tree: the host diffs the data against the live DOM by `data-key`, no markup rendered or parsed; a `memo` subtree whose inputs stand is kept as it is; answers `#{ "missing", "nodes", "bytes", "serialize_ms", "patch_ms" }` — the keys of `keep` markers the page had no element for, and what the repaint cost |
| <a id="dom-morph"></a>`dom.morph(el, html)` | the same reconciliation from markup, for code that renders its own HTML |
| <a id="dom-checked"></a>`dom.checked(el)` | a checkbox's or radio's state; `()` for an element that has no checked state (a select, a div) |
| <a id="dom-selection"></a><a id="dom-set_selection"></a>`dom.selection(el)` / `dom.set_selection(el, from, to)` | a text control's selection as `(from, to)`, and setting it (focusing the control) — inserting at the cursor is set the value, then place the caret |
| <a id="dom-values"></a>`dom.values(el)` | a `<select multiple>`'s chosen option values |
| <a id="dom-query_all"></a>`dom.query_all(selector)` | every match, as a list of handles |
| <a id="dom-get_attr"></a><a id="dom-set_attr"></a><a id="dom-remove_attr"></a>`dom.get_attr(el, name)` / `set_attr(el, name, v)` / `remove_attr(el, name)` | attributes |
| <a id="dom-set_class"></a><a id="dom-class_add"></a><a id="dom-class_remove"></a><a id="dom-class_toggle"></a>`dom.class_add(el, c)` / `class_remove(el, c)` / `class_toggle(el, c)` | class list ops (`set_class` replaces wholesale) |
| <a id="dom-set_style"></a>`dom.set_style(el, prop, v)` | set one style property |
| <a id="dom-measure"></a>`dom.measure(el)` | bounding rect as a Map: `x`, `y`, `width`, `height` |
| <a id="dom-create"></a><a id="dom-append"></a><a id="dom-remove"></a>`dom.create(tag)` / `append(parent, child)` / `remove(el)` | surgical structure edits |
| <a id="dom-scroll_into_view"></a>`dom.scroll_into_view(el)` | scroll an element into view |
| <a id="dom-set_timeout"></a><a id="dom-set_interval"></a><a id="dom-clear_interval"></a>`dom.set_timeout(ms, fn)` / `set_interval(ms, fn)` / `clear_interval(t)` | timers |
| <a id="dom-request_frame"></a>`dom.request_frame(fn)` | one animation frame; re-arm inside the handler for a loop |
| <a id="dom-on_frame"></a>`dom.on_frame(fn)` | the persistent animation loop: register once, called every frame with a millisecond `delta` |
| <a id="dom-draw"></a>`dom.draw(canvas, ops)` | replay a draw-list onto a canvas — the whole scene crosses the boundary once |
| <a id="dom-draw_points"></a>`dom.draw_points(canvas, xs, ys, style)` | the bulk path: coordinates cross as one packed binary buffer (Series or lists; nulls drop pairwise); style takes `mode` (`"points"`/`"path"`), `color`, `size`, `alpha`, a rotation `rot` (radians), and an affine `sx`/`sy`/`tx`/`ty` — all applied host-side |
| <a id="dom-insert_before"></a>`dom.insert_before(parent, child, before)` | position a child (`0` appends) |
| <a id="dom-push_state"></a><a id="dom-location"></a>`dom.push_state(path)` / `dom.location()` | SPA navigation; location is a Map of `path` and `query` |
| <a id="dom-on_route"></a>`dom.on_route(fn)` | the back/forward listener — a `route` event Map with `path` and `query` |
| <a id="dom-storage_get"></a><a id="dom-storage_set"></a><a id="dom-storage_remove"></a>`dom.storage_get(k)` / `storage_set(k, v)` / `storage_remove(k)` | localStorage (missing keys read as `""`); `storage_set` answers whether the value was stored — `false` for a full quota or disabled storage, never a raise |
| <a id="dom-state_get"></a><a id="dom-state_set"></a>`dom.state_get(k)` / `state_set(k, v)` | session state — a JSON-typed, page-lifetime store (a Map/list round-trips; missing keys read as Unit; not persisted) |
| <a id="dom-worker"></a>`dom.worker(path)` | boot a second olang program in a Web Worker; returns a worker handle |
| <a id="dom-worker_send"></a><a id="dom-worker_on"></a>`dom.worker_send(w, value)` / `dom.worker_on(w, handler)` | send a value to / receive values from a worker |
| <a id="dom-worker_close"></a>`dom.worker_close(w)` | terminate a worker |
| <a id="dom-post"></a><a id="dom-on_message"></a>`dom.post(value)` / `dom.on_message(handler)` | the worker-side mirrors: post a value to the page / receive values from it |

**Every event handler receives a structured event Map** — the same
shape for every event type, so handlers pick the fields they need:
`type`, the target's `id` and `value`, `key`, pointer `x`/`y`, the
modifier flags `alt`/`ctrl`/`shift`/`meta`, and `data` (a Map of the
target's `data-*` attributes). Any DOM event name works — `click`,
`input`, `keydown`, `pointermove`, `submit`, `focus`, `wheel`, … — plus
`enter`, the keydown-filtered alias. Delegation is the natural style:
one listener on a container, dispatch on `id` or `data`, re-render
freely without rebinding.

**Rich graphics are a draw-list.** A scene is plain olang data — a
list of op maps — submitted with one `dom.draw` call per frame; the
page replays it onto the canvas 2D context. Ops: `clear` (with a color
for motion trails, or without to wipe), `rect`, `circle`, `line`,
`path` (a `points` list, optionally closed), `text`, and the
transforms `save`/`restore`/`translate`/`rotate`/`scale`. Fill and
stroke take any CSS color; `line_width` sets stroke width. Paired with
`dom.on_frame`, that is a 60fps rendering loop in ordinary olang — see
`examples/web/app/static/orbit.ol`, an animated orbital system served by
the tracker at `/orbit.html`, where a click adds a body at the clicked
radius (structured event coordinates + `dom.measure`).

**Parallelism is a second program.** `dom.worker(path)` fetches an
olang source file and boots it in a Web Worker — its own thread, its
own wasm instance, no DOM. The two sides exchange plain values
(anything `json.stringify` can carry): the page speaks
`dom.worker_send` / `dom.worker_on`, the worker speaks `dom.post` /
`dom.on_message`. Closures do not cross — programs and messages do,
which is the same discipline as `chan` on native. A worker may `post`
mid-computation, so long jobs stream progress while the page's frame
loop never misses a beat. See `examples/web/app/static/primes.ol` and
`primes-worker.ol` — served by the tracker at `/primes.html`, a prime
counter whose progress bar fills while an animation dial proves the
main thread stayed live.

**Declarative views.** The [`ui`](#ui-viz-and-dash--views-charts-and-dashboards)
package builds pages as values, and `ui.render(el, children)` mounts a
keyed list and reconciles it against the previous render: unchanged
children are untouched (input state and focus survive), changed ones
re-render in place, added and removed keys insert and remove
surgically, and reorders reposition without rebuilding. See
`examples/web/app/static/notes.ol` — a small single-page app at
`/notes.html` combining `ui.render`, `push_state`/`on_route`
navigation, and localStorage persistence.

`dom` is the one browser-only module: in a native build every call but
`dom.available` reports that it needs the wasm build, mirroring how
`fs`, `os`, `proc`, `pty`, `tty`, `gui`, `http`, and `db` are absent
from the browser. The example is therefore `no-run`; it runs on a page,
not in the test harness:

```olang no-run
dom.set_html(dom.query("#list"),
    ["a", "b"] |> map((s) => "<li>" + s + "</li>") |> join(""))
dom.on(dom.query("#list"), "click", (e) => select(e.id))
dom.on(dom.query("#new-title"), "enter", (e) => add_item(e.value))
dom.fetch("GET", "/api/items", "", (resp) => render(unwrap(json.parse(resp))))
dom.on_frame((f) => {
    dom.draw(canvas, [
        { op: "clear", color: "rgba(11,14,20,0.35)" },
        { op: "circle", x: 360.0, y: 240.0, r: 16.0, fill: "#f5c542" }
    ])
})
```

The module has its own chapter, **[olang in the browser](wasm.md)**:
element handles and their lifetime, the event payload conventions that
make delegation the natural style, `dom.fetch`'s callback contract, the
stateless-frontend architecture, and a guided reading of
[`examples/web/app/`](../examples/web/app/) — the issue tracker whose frontend
is olang running as WebAssembly.

## `testing` — assertions

olang has two assertion surfaces, and the difference matters. Inside
[`test` blocks](language.md#testing), `assert_eq(a, b, "msg")` and
friends are *language-level* forms that **raise** on failure — that is
what makes a failing test fail. The `testing` module is the other
surface: assertion *functions* that return the outcome as a `Result`
value (`Ok(())` on success, `Err(message)` on failure) so a program can
inspect, collect, and report failures itself, the raw material for a
custom harness. A returned `Err` does nothing on its own; `unwrap` it
(or match it) to act on it. The exception is `testing.snapshot`, which
answers `()` and raises on a mismatch, as a language-level assertion
does.

| Function | Description |
|---|---|
| <a id="testing-assert_eq"></a><a id="testing-assert_ne"></a>`testing.assert_eq(a, b)` / `assert_ne(a, b)` | equality checks |
| <a id="testing-assert_true"></a><a id="testing-assert_false"></a>`testing.assert_true(x)` / `assert_false(x)` | boolean checks (non-boolean input is an `Err`) |
| <a id="testing-assert_ok"></a><a id="testing-assert_err"></a>`testing.assert_ok(r)` / `assert_err(r)` | Result checks |
| <a id="testing-fail"></a>`testing.fail(msg)` | unconditional `Err` |
| <a id="testing-snapshot"></a>`testing.snapshot(name, value[, #{ update }])` | the snapshot test: `value` (a String as its text, else its display form) against `__snapshots__/<name>.snap` beside the file under test. The first run writes the file; a later run answers `()` when it matches and raises with both texts when it does not. `OLANG_UPDATE_SNAPSHOTS=1`, `UPDATE_SNAPSHOTS=1`, or the caller's `update: true` rewrites the file instead |
| <a id="testing-snapshot_dir"></a><a id="testing-snapshot_failed"></a>`testing.snapshot_dir()` / `testing.snapshot_failed(info)` | the `__snapshots__` directory beside the file under test, where a library keeps snapshots of its own kind (a UI framework's pixels); a library's report that one of its snapshots differs (`info`, a record or a map: `name`, `baseline`, `actual`, `diff`, …), carried by `olang test --format json` and otherwise ignored |
| <a id="testing-test_summary"></a><a id="testing-reset_tests"></a>`testing.test_summary()` / `testing.reset_tests()` | the session's assertion tally: `#{ "passed", "failed", "total" }` over every `assert_*` outcome on this thread; `reset_tests()` zeroes it |

```olang
println(to_string(is_ok(testing.assert_eq(2 + 2, 4))))
println(to_string(is_err(testing.assert_eq(2 + 2, 5))))
unwrap(testing.assert_ok(str.parse_int("5")))   // unwrap makes it fatal
println("assertions passed")
```

For ordinary tests, prefer `test` blocks and the language-level
assertions — [`olang test`](tooling.md#olang-test) discovers and runs
them with reporting built in.

## `sim` — simulated worlds

`sim` runs programs inside a simulated world: a virtual clock, a
scheduler and a network driven by a seed, and an in-memory disk for
each node. The same seed always gives the same run, so a failure found
by one seed can be replayed exactly. [Simulating whole systems](sim.md)
teaches it with worked examples, and [`olang sim`](tooling.md#olang-sim)
is the command that searches seeds, shrinks failures and replays them.
Nothing inside a world reaches the real machine: its effects are
simulated or refused (the last section of [the chapter](sim.md#what-a-world-simulates-and-what-it-refuses)
lists which).

`sim` is [Experimental](stability.md#experimental--may-change-in-a-minor-release):
a seed always gives the same run, but the options, a run's fields and
what a world simulates may still change in a minor release.

```olang
let w = sim.world({ seed: 7 })
let run = w.run_fn(() => {
    let start = time.now_ms()
    time.sleep(sim.hours(2))
    time.now_ms() - start
})
println(run.outcome)   // done
println(run.value)     // 7200000
```

### Worlds

| Function | Description |
|---|---|
| <a id="sim-world"></a>`sim.world(opts)` | a new world, a value that can be run as often as asked (each run starts afresh). `opts`: `seed` (an Int; under `olang sim` and `olang test` the command line's seed wins), `start` (the clock's start in epoch ms, 2026-01-01 by default), `max_steps` (yield points before a run is called a livelock, 10,000,000 by default), and `net` (`latency`, a range of ms as `(lo, hi)`; `loss` and `dup`, probabilities) |
| <a id="sim-disk"></a><a id="sim-State-disk"></a>`sim.disk(opts)` | a disk's misbehaviour, for a node's `disk` option: `fsync_lies` (the chance a sync keeps nothing), `torn_writes` (a crash may keep part of an unsynced write), `full_at` (the bytes at which writes fail) and `slow` (how many times slower syncs are) |
| <a id="sim-ms"></a><a id="sim-seconds"></a><a id="sim-minutes"></a><a id="sim-hours"></a>`sim.ms(n)` · `sim.seconds(n)` · `sim.minutes(n)` · `sim.hours(n)` | a duration in virtual milliseconds: `sim.minutes(3)` is `180000` |
| <a id="sim-maybe"></a>`sim.maybe(point)` | a buggify point: `false` outside a world; inside one the seed turns the named point on or off for the run, and one that is on answers `true` a quarter of the times it is reached (each a fault). About a quarter of points are on in a run, so a point reached once fires in about one run in sixteen; each point draws on its own |
| <a id="sim-seed"></a>`sim.seed()` | the seed being run, inside a world or while `olang sim` or `olang test` decides it; `()` otherwise |
| <a id="sim-record"></a>`sim.record(name, op)` | adds `op` to the history `name` (nothing outside a world). An op is `#{ type, f, value }`: `type` is `"invoke"`, `"ok"`, `"fail"` or `"info"` (no answer; it may have happened), `f` names the operation, and `value` is its argument on an invoke and its result on an ok. The world adds `process`, `node`, `t` and `index` |

<a id="sim-World"></a>A world's methods are in `sim.World`; on a world `w`:

| Method | Description |
|---|---|
| <a id="sim-World-run_fn"></a>`run_fn(f, opts)` | starts the world's nodes and hooks, then runs `f()` as the world's main program (the node `main`, which `partition` and `link` can name) and answers the run when `f` returns. `opts`: `for` (virtual ms to stop after) and `props` (properties, below) |
| <a id="sim-World-run"></a>`run(opts)` | runs the world's nodes and answers the run; `opts` is a duration or `#{ for, props }`. The run is `done` when every client has finished (with no clients, every program) |
| <a id="sim-World-node"></a>`node(name, argv, opts)` | adds an olang program as a node: `argv` is `["olang", "file.ol", args...]`, the file relative to the one building the world. `name` is also its host name. `opts`: `env` (a map), `skew` (ms added to its wall clock), `deny` (capabilities, as `"fs,proc"`), `disk` (`sim.disk(...)`), `files` (path to contents, durable from the start), `cwd`, `stdin`, `crash` (`#{ p, restart_after }`: at each of its effects, a crash with chance `p`) and `optional` (the shrinker may leave it out) |
| <a id="sim-World-client"></a>`client(name, f, opts)` | adds a node that runs `f()` on a copy of the interpreter that built the world; the options are `node`'s |
| <a id="sim-World-at"></a><a id="sim-World-every"></a>`at(t, f)` · `every(dt, f)` | runs `f` once at virtual time `t`, or every `dt` ms, on a node of its own (a hook: `hook-1`, `hook-2`, … in the events) |
| <a id="sim-World-link"></a>`link(a, b, opts)` | sets the network between two nodes: `latency`, `loss`, `dup` |
| <a id="sim-World-partition"></a><a id="sim-World-heal"></a>`partition(group_a, group_b)` · `heal()` | cuts every link between two lists of nodes, until `heal`; a message in flight when the cut starts is lost |
| <a id="sim-World-crash"></a><a id="sim-World-kill"></a><a id="sim-World-stop"></a>`crash(n, opts)` · `kill(n, opts)` · `stop(n, opts)` | stops a node as a power cut (only synced data survives), SIGKILL (every write survives) or SIGTERM (its `os.on_shutdown` handlers run first); `opts` is `#{ restart_after }` in ms. Stopping a node that is already down does nothing (an `ignored` event, not a fault) |
| <a id="sim-World-restart"></a>`restart(n)` | starts a stopped node again: a fresh interpreter on the disk the stop left |
| <a id="sim-World-write_stdin"></a><a id="sim-World-close_stdin"></a>`write_stdin(n, text)` · `close_stdin(n)` | adds to a node's standard input, or ends it |
| <a id="sim-World-slow_disk"></a>`slow_disk(n, factor)` | makes a node's syncs `factor` times slower from now on |

Before a run, `link`, `partition` and `heal` set how the network starts;
inside a running world (from a client or a hook) they and the stopping
methods act at that moment.

### Runs

A run is a map: `outcome` (`"done"`, `"failed"`, `"deadline"`,
`"deadlock"`, `"step_limit"` or `"violated"`), `value` and `error` (the
main program's), `now` (the virtual time it ended), `steps`, `tasks`,
`failed_tasks`, `events` (each `#{ t, node, task, kind, detail }`),
<a id="sim-State-history"></a><a id="sim-Run-history"></a>`nodes`, `net` (message counts), `history` (each request the network
carried), `faults` (each fault the world injected), `disks` (each
disk's counts), `violation` (`#{ property, kind, t, step, detail }`),
<a id="sim-Run"></a>`preemptions`, `histories` and `seed`. Its methods are in `sim.Run`:
<a id="sim-Run-check"></a>`history(name)` answers a recorded history, `check(props)` is
`sim.check(run, props)`, and `events()` answers every event as an `ods`
Frame, one row per event in order: `seq`, `t` (virtual ms), `node`,
`task` (`()` for what the network did on its own), `kind`, `detail`,
`peer` and `sent` (a message's other end, and when it was sent),
`inbound` (an arrival rather than a loss as it left) and `fault` (the
world caused it).

### Properties

| Function | Description |
|---|---|
| <a id="sim-always"></a>`sim.always(name, pred)` | `pred(s)` is true at every check |
| <a id="sim-never"></a>`sim.never(name, pred)` | `pred(s)` is false at every check |
| <a id="sim-eventually"></a>`sim.eventually(name, within, pred)` | `pred(s)` is never false for more than `within` ms at a stretch |
| <a id="sim-linearizable"></a>`sim.linearizable(name, history, model)` | the named history (or a list of names) is linearizable for `model`; checked once, when the run ends |
| <a id="sim-check"></a>`sim.check(run, props)` | checks properties after a run made without them, running the same seed again watched; raises naming the property, the time and the step at which it broke |
| <a id="sim-linearize"></a>`sim.linearize(history, model, opts)` | the checker on its own, inside a world or not: `#{ ok, verdict, reason }`, `verdict` being `"linearizable"`, `"violation"` or `"unknown"` (past `max_steps` in `opts`, 2,000,000 by default; `ok` is then `()`) |
| <a id="sim-register"></a>`sim.register(init)` | a model of one value: `write v`, `read` answering `v`, `cas [old, new]` (a result of `false` says it did not swap) |
| <a id="sim-kv"></a>`sim.kv()` | a model of a key-value store: `put [k, v]`, `get [k]`, `add [k, by]` answering the total, `cas [k, old, new]`; its history is checked key by key |

A model of your own is `#{ init, step }`, with `step(state, op)`
answering `Ok(next)` or `Err(why)` for `op` = `#{ f, value, output,
known, process }`.

A property is checked at every instant at which anything ran, and once
more at the end. Its predicate gets the world's state `s` (methods in
<a id="sim-State"></a>`sim.State`): `s.now`, `s.time` (the wall clock), `s.step`, `s.nodes`,
<a id="sim-State-up"></a>`history(name)`, `up(node)`, and `disk(node)`, the node's disk as a
<a id="sim-Disk"></a>power cut now would leave it. That disk's methods are in `sim.Disk`:

| Method | Description |
|---|---|
| <a id="sim-Disk-read"></a><a id="sim-Disk-read_bytes"></a>`read(path)` · `read_bytes(path)` | the synced contents, or `()` when the name itself was never synced |
| <a id="sim-Disk-exists"></a><a id="sim-Disk-list"></a>`exists(path)` · `list(dir)` | the names a power cut would keep |
| <a id="sim-Disk-current"></a>`current(path)` | what the node reads now, synced or not |
| <a id="sim-Disk-query"></a>`query(db, sql, params)` | `Ok(rows)` from the synced image of a SQLite database, recovered as SQLite would after the crash, or `Err` |

A predicate cannot change the world: a call with an effect in it
(`time.now_ms`, `fs`, `http`, `spawn`) breaks the property, naming the
call.

```olang
let history = [
    { process: "p1", type: "invoke", f: "write", value: 1 },
    { process: "p1", type: "ok" },
    { process: "p2", type: "invoke", f: "read" },
    { process: "p2", type: "ok", value: 0 }
]
println(sim.linearize(history, sim.register(0)).verdict)   // violation
```

## `ods` — Series and Frames

The core of the data stack: a **Series** is a typed, null-aware 1-D
column of `Int`, `Float`, `Bool`, `String`, `Date`, `Datetime` or
`Category` over a contiguous native buffer; a **Frame** is a table of
named, equal-length Series. Operators
are vectorized (`s * 2.0` runs one kernel over the whole column;
<a id="ods-filter"></a>`s > 2` yields a Bool mask for `ods.filter`), nulls propagate through
arithmetic and are skipped by reductions, and the Frame verbs —
`read_csv`, `select`, `drop`, `rename`, `with`, `filter`,
`distinct`, `sort_by`, `group_by`, `join`, `to_records` — all chain,
as methods or with `|>`. CSV and JSON lines each have
a text parser, a file reader, a streaming reader, and a serializer; the
calls that reach the filesystem are the module's only ones that demand
the `fs` capability, and the text parsers and serializers stay pure.

```olang
use ods { col }
let sales = ods.read_csv("region,amount,qty\neast,25.5,10\nwest,320.0,3\neast,80.0,4\n")
let summary = sales
    .with({ revenue: col("amount") * col("qty") })
    .group_by("region")
    .agg({ total: col("revenue").sum(), n: ods.count() })
    .sort_by("total", descending: true)
for rec in summary.to_records() {
    println(`${rec.region}: ${rec.total} over ${rec.n} sales`)
}
```

**Bulk operations parallelize themselves when it is invisible to do
so.** A `map` or `filter` over 50,000 or more elements whose kernel is
*provably pure* — a conservative whitelist over its AST: arithmetic,
control flow, the pure builtins and modules (`math`, `str`, `json`,
`re`, …), no user-function calls, no effects — fans out across every
core automatically. Because the kernel is pure and the results are
joined in order, the outcome is bit-identical to the sequential run:
same values, same order, same first error, nothing for record/replay to
see. Anything the proof cannot vouch for stays sequential, so effects
always happen in element order; `set_parallel(false)` disables the
fan-out entirely, and `OLANG_DEBUG_AUTOPAR=1` explains any decision.
Measured on an Apple-silicon Mac (an M5 Pro, 18 cores): a 3M-element
pure map runs ~3.7× faster with no change to the program.

<a id="ods-read_csv"></a>The data stack fans out the same way. `ods.read_csv` splits large text
at record boundaries (quote-aware, so embedded newlines never split a
<a id="ods-read_jsonl"></a>field) and parses the runs concurrently; `ods.read_jsonl` parses lines
concurrently and reports the lowest-numbered bad line, exactly as a
<a id="ods-sort_by"></a><a id="ods-group_by"></a>sequential scan would; `ods.sort_by`, joins, and `ods.group_by` sort,
probe, gather, and aggregate across cores above ~100k rows. Every
fan-out joins in a fixed order, so results are cell-identical to the
sequential run (a grouped float `sum` may differ in the last ULPs), and `set_parallel(false)` turns all of it
off. Measured at 1M rows on the same Mac, against
`set_parallel(false)`: JSONL parse 4.3× faster, CSV parse 2.7×, sort_by
~1.9×.

### Series verbs

Arithmetic, comparison, and math *operators* are vectorized directly
(`s * 2.0`, `s > 2`, `s + t`); the named verbs are:

| Group | Verbs |
|---|---|
| <a id="ods-series"></a><a id="ods-try_series"></a><a id="ods-zeros"></a><a id="ods-linspace"></a><a id="ods-full"></a><a id="ods-ones"></a><a id="ods-arange"></a><a id="ods-full_like"></a><a id="ods-repeat"></a><a id="ods-tile"></a>Create | `series(list\|range)` · `try_series(list)` (the Result form: a mixed-type list is `Err`, not a raise) · `zeros(n)` (n float zeros) · `ones(n)` · `full(n, v)` · `full_like(s, v)` · `linspace(a, b, n)` (n evenly spaced floats, inclusive) · `arange(stop)` / `arange(start, stop, step = 1)` (Int from Ints, else Float; `stop` excluded) · `repeat(s, k)` (each element `k` times, or a list of counts) · `tile(s, k)` (the column `k` times) |
| <a id="ods-map"></a><a id="ods-abs"></a><a id="ods-exp"></a><a id="ods-exp2"></a><a id="ods-expm1"></a><a id="ods-ln"></a><a id="ods-ln1p"></a><a id="ods-log2"></a><a id="ods-log10"></a><a id="ods-sqrt"></a><a id="ods-cbrt"></a><a id="ods-sin"></a><a id="ods-cos"></a><a id="ods-tan"></a><a id="ods-asin"></a><a id="ods-acos"></a><a id="ods-atan"></a><a id="ods-sinh"></a><a id="ods-cosh"></a><a id="ods-tanh"></a><a id="ods-sigmoid"></a><a id="ods-logit"></a><a id="ods-sign"></a><a id="ods-floor"></a><a id="ods-ceil"></a><a id="ods-trunc"></a><a id="ods-pow"></a><a id="ods-round"></a>Math | `abs` `exp` `exp2` `expm1` `ln` `ln1p` `log2` `log10` `sqrt` `cbrt` `sin` `cos` `tan` `asin` `acos` `atan` `sinh` `cosh` `tanh` `sigmoid` `logit` `sign` `floor` `ceil` `trunc` — each `ods.exp(s)`, the scalar `math.*` function over the column (Int widens to Float, except where the answer is whole) · `pow(s, p)` · `round(s, digits = 0)` · `map(s, "sin")` — a math function by name |
| <a id="ods-select"></a><a id="ods-clip"></a><a id="ods-where"></a><a id="ods-between"></a>Conditionals | `where(mask, a, b)` (null mask → null) · `select(masks, values, default = ())` (first mask that holds) · `clip(s, lo, hi = ())` (`()` an open bound) · `between(s, lo, hi, closed = "both")` or `between(s, [lo, hi] \| ())` — `"left"`, `"right"`, `"neither"` |
| <a id="ods-eq"></a><a id="ods-ne"></a>Comparisons | `eq(a, b)` · `ne(a, b)` — elementwise masks between two Series (against a *scalar*, use the `s == v` / `s != v` operators) |
| <a id="ods-null_count"></a><a id="ods-is_null"></a><a id="ods-fill_null"></a><a id="ods-coalesce"></a><a id="ods-not_null"></a><a id="ods-is_nan"></a><a id="ods-interpolate"></a>Nulls | `is_null(s)` · `not_null(s)` · `is_nan(s)` (masks) · `fill_null(s, v)` — `v` a value, a Series, or a method `"ffill"`, `"bfill"`, `"linear"`, `"mean"`, `"median"` (the first three take a `limit`) · `coalesce(a, b, …)` (first non-null) · `interpolate(s, limit = ())` · `null_count(s)` |
| <a id="ods-sum"></a><a id="ods-mean"></a><a id="ods-var"></a><a id="ods-std"></a><a id="ods-min"></a><a id="ods-max"></a><a id="ods-quantile"></a><a id="ods-median"></a><a id="ods-cumsum"></a><a id="ods-dot"></a><a id="ods-cumprod"></a><a id="ods-mode"></a><a id="ods-any"></a><a id="ods-all"></a><a id="ods-first"></a><a id="ods-last"></a>Reductions | `sum` `mean` `var` `std` `min` `max` `median` (skip nulls; `var`/`std` are sample; a Bool mask sums to its count of true) · `quantile(s, q)` · `count(s)` (non-null) · `first(s)` · `last(s)` · `mode(s)` · `any(mask)` · `all(mask)` · `cumsum(s)` · `cumprod(s)` · `dot(a, b)` — a reduction of an expression reads its columns once |
| <a id="ods-argmax"></a><a id="ods-argmin"></a><a id="ods-searchsorted"></a>Positions | `argmax(s)` · `argmin(s)` (first row of the extreme, `()` if none) · `searchsorted(s, v, side = "left")` |
| <a id="ods-shift"></a><a id="ods-cum_max"></a><a id="ods-cum_min"></a><a id="ods-rank"></a><a id="ods-rolling"></a><a id="ods-diff"></a><a id="ods-pct_change"></a><a id="ods-agg"></a><a id="ods-runs"></a><a id="ods-run_id"></a>Windows | `shift(s, by)` (nulls at the edge) · `diff(s, lag = 1)` · `pct_change(s, lag = 1)` · `cum_max` · `cum_min` · `rank(s, method = "min")` — min/max/average/ordinal/dense · `rolling(s, window, agg, center = false, min_periods = (), exact = false)` — `agg` one of count, sum, mean, min, max, median, std, var — null until the window fills (`min_periods:` any window with that many values); O(n) running sums, `exact: true` a fresh sum per window · `runs(s)` — a Frame of each run's `start`, `end`, `length` (a Bool mask: its runs of true) · `run_id(s \| [s, …])` — a run number per row, one more at each change |
| <a id="ods-recode"></a>Recode | `recode(s, mapping, default = keep)` — through a map, an object or `[from, to]` pairs; `()` as the default nulls the unmapped |
| <a id="ods-lower"></a><a id="ods-upper"></a><a id="ods-trim"></a><a id="ods-trim_start"></a><a id="ods-trim_end"></a><a id="ods-replace"></a><a id="ods-replace_re"></a><a id="ods-contains"></a><a id="ods-starts_with"></a><a id="ods-ends_with"></a><a id="ods-len_chars"></a><a id="ods-substring"></a><a id="ods-split_n"></a><a id="ods-pad_start"></a><a id="ods-pad_end"></a><a id="ods-to_int"></a><a id="ods-to_float"></a><a id="ods-to_date"></a><a id="ods-to_datetime"></a>Text | `a + b` on String Series, or a String Series and a String on either side — elementwise concatenation, a null cell staying null · `lower` `upper` `trim` `trim_start` `trim_end` · `replace(s, from, to)` · `replace_re(s, pattern, to)` · `contains(s, text, case = true)` · `starts_with(s, text)` · `ends_with(s, text)` · `len_chars(s)` · `substring(s, start, end = ())` · `split_n(s, sep, i)` (piece `i`, negative from the end; null where there is none) · `pad_start(s, width, fill = " ")` · `pad_end(s, width, fill = " ")` · `to_int(s)` · `to_float(s)` (null where a cell does not read) · `to_date(s, fmt = ())` · `to_datetime(s, fmt = ())` (ISO 8601 without a format, `strptime`'s `%` directives with one; null where a cell does not read) — each over the column's text with no `String` a row, a Category's once per level |
| <a id="ods-head"></a><a id="ods-tail"></a>Head / tail | `head(s, n)` · `tail(s, n)` — the first or last `n` values (the Frame verbs, on a Series) |
| <a id="ods-unique"></a><a id="ods-n_unique"></a><a id="ods-value_counts"></a>Distinct | `unique(s)` (first-seen order) · `n_unique(s)` · `value_counts(s)` → a value/count Frame, most frequent first |
| <a id="ods-date_part"></a><a id="ods-format"></a><a id="ods-year"></a><a id="ods-quarter"></a><a id="ods-month"></a><a id="ods-day"></a><a id="ods-weekday"></a><a id="ods-day_of_year"></a><a id="ods-week"></a><a id="ods-hour"></a><a id="ods-minute"></a><a id="ods-second"></a><a id="ods-is_weekend"></a><a id="ods-date"></a><a id="ods-day_name"></a><a id="ods-month_name"></a><a id="ods-months_between"></a><a id="ods-add_days"></a><a id="ods-add_months"></a>Dates | on a `Date` or `Datetime` column: `year` `quarter` `month` `day` `weekday` (ISO: 1 Monday … 7 Sunday — `dates.weekday` of one Date is 0 Sunday) `day_of_year` `week` (ISO) `hour` `minute` `second` `is_weekend` · `date(s)` (a Datetime's day) · `day_name(s)` · `month_name(s)` (Categories in calendar order) · `floor(s, "1h"\|"1d"\|"1w"\|"1mo"\|"1q"\|"1y"…)` · `add_days(s, n)` · `add_months(s, n)` (the day clamped to the month's end) · `months_between(a, b)` (calendar months from `b` to `a`) · `format(s, fmt)` — and `d + n`, `d - n` (days), `d - d` (an Int of days), `t - t` (Float seconds), comparisons with a Date, a Datetime or ISO text · `date_part(s, "year"\|"month"\|"day")` — the prefix of an ISO date or timestamp String Series, as a String Series |
| <a id="ods-to_category"></a><a id="ods-levels"></a><a id="ods-codes"></a><a id="ods-dummies"></a><a id="ods-interact"></a>Categories | `to_category(s, levels = ())` — codes into its distinct values in their order, or into the levels given (a value not among them null) · `levels(s)` · `codes(s)` · `dummies(s \| f, columns = (), drop_first = true, prefix = (), dtype = "Float")` — indicator columns as a Frame (a Frame's String and Category columns, or those named, each replaced where it stands) · `interact(a, b, sep = ":")` — the pairs of two columns as a Category of the pairs that occur |
| <a id="ods-cast"></a>Convert type | `cast(s, "Float"\|"Int"\|"Bool"\|"String"\|"Date"\|"Datetime"\|"Category")` — what the target cannot hold becomes null, so `null_count` reports what was lost; text reads as ISO 8601 dates, a Date's Int is its days since 1970-01-01, a Datetime's its microseconds |
| <a id="ods-get"></a><a id="ods-sort"></a><a id="ods-argsort"></a><a id="ods-take"></a>Order / select | `sort(s, descending = false)` (nulls last) · `argsort(s, descending = false)` (sorting indices, stable) · `take(s, idx)` (gather) · `get(s, i)` (a negative position raises, as a list's does) |
| <a id="ods-to_list"></a><a id="ods-len"></a>Convert | `to_list(s)` (nulls → `()`) · `len(s)` |

### Frame verbs

| Group | Verbs |
|---|---|
| <a id="ods-frame"></a><a id="ods-frame_from_records"></a><a id="ods-try_frame_from_records"></a>Build | `frame(columns)` (`[name, column]` pairs, or an object `{ a: s, b: [1, 2] }`) · `frame_from_records(records)` · `try_frame_from_records(records)` (the Result form, for records from a file, a request, or a user) · `read_csv(text, sep:, dates:, dtypes:, nulls:)` — `sep` one character, `dates` column names or `"auto"` (ISO dates and datetimes), `dtypes` an object of column: type, `nulls` the cells that are null |
| <a id="ods-read_csv_file"></a><a id="ods-read_jsonl_file"></a><a id="ods-to_csv"></a><a id="ods-write_csv"></a><a id="ods-to_jsonl"></a><a id="ods-write_jsonl"></a>Files | `read_csv_file(path)` (the same options) · `write_csv(f, path, float_fmt = ())` · `to_csv(f, float_fmt = ())` — `float_fmt` `".2f"` or `".3e"` · `read_jsonl(text)` · `read_jsonl_file(path)` (`dates:` and `dtypes:`) · `write_jsonl(f, path)` · `to_jsonl(f)` |
| <a id="ods-open_csv"></a><a id="ods-open_jsonl"></a><a id="ods-next_chunk"></a><a id="ods-rows_read"></a><a id="ods-at_end"></a>Streaming | `open_csv(path)` · `open_jsonl(path)` — then `next_chunk(r, n)` · `rows_read(r)` · `at_end(r)`, the same verbs for either |
| <a id="ods-read_frame"></a><a id="ods-write_frame"></a><a id="ods-frame_info"></a>Native format | `write_frame(f, path)` · `read_frame(path, columns)` · `frame_info(path)` — exact types, faster loads, one column at a time |
| <a id="ods-to_matrix"></a><a id="ods-to_records"></a><a id="ods-columns"></a><a id="ods-n_rows"></a><a id="ods-n_cols"></a><a id="ods-describe"></a><a id="ods-schema"></a>Inspect | `columns(f)` · `n_rows(f)` · `n_cols(f)` · `head(f, n)` · `tail(f, n)` · `describe(f)` · `schema(f)` · `to_records(f)` · `to_matrix(f, names)` — Float/Int columns as a list of Float lists, for `vec` |
| <a id="ods-split"></a><a id="ods-split_at"></a><a id="ods-column"></a>Splits | `split(f, frac)` — a deterministic holdout under `random.seed`, `[kept, rest]` · `split_at(f, column, frac)` — the forward-in-time split: sorted by `column`, the first `frac` first |
| <a id="ods-version"></a>Version | `ods.version()` — the engine's version, the same as `runtime.version()`, worth quoting in a bug report |
| Subscript | `f["name"]` a column · `f[["a", "b"]]` those columns · `f[mask]` the rows a Bool Series keeps · `s[i]` an element (a negative position raises) · `column(f, name)` is the same as `f[name]`, for when a call reads better than a subscript |
| <a id="ods-with_column"></a><a id="ods-rename"></a><a id="ods-drop"></a><a id="ods-with"></a><a id="ods-slice"></a><a id="ods-row"></a><a id="ods-lookup"></a>Shape | `select(f, names and exprs)` · `drop(f, names)` · `rename(f, mapping)` (a map or an object) · `slice(f, start, n)` · `row(f, i)` (a map) · `lookup(f, key_col, key, value_col)` (a hash kept with the Frame; a list of keys gives a Series) · `with_column(f, name, series)` · `with(f, { name: expr, … })` · `filter(f, mask \| expr)` · `sort_by(f, keys, descending = false)` — several keys (names or exprs), `descending` a Bool or one per key |
| <a id="ods-col"></a><a id="ods-lit"></a><a id="ods-over"></a><a id="ods-alias"></a>Expressions | `col(name)` · `lit(v)` · `alias(expr, name)` · `over(agg, keys)` — an aggregation within groups, given back to every row. Every column function and operator takes an expression and gives one; [Expressions](ods.md#expressions--odscol) |
| <a id="ods-distinct"></a><a id="ods-drop_null"></a>Whole rows | `distinct(f, names = all)` · `drop_null(f, names = all)` — duplicates and missing data, first occurrence kept |
| <a id="ods-pivot"></a><a id="ods-unpivot"></a><a id="ods-crosstab"></a>Reshape | `pivot(f, index, columns, values, agg, fill = ())` long→wide · `crosstab(a, b, values = (), agg = "count", normalize = (), name = "row")` — counts (or an aggregate) of each pair of values, `normalize` `"all"`, `"rows"` or `"columns"` · `unpivot(f, ids, value_columns = the rest)` wide→long, emitting `name`/`value` |
| <a id="ods-sample"></a>Sample | `sample(f, n, rng:)` (also on a Series) — n random rows, without replacement, in original order; drawn from `rng` (a [`random.rng`](#generators-randomrng) or an Int seed), else seeded by `random.seed` |
| <a id="ods-concat"></a><a id="ods-join"></a><a id="ods-join_left"></a><a id="ods-join_full"></a><a id="ods-join_semi"></a><a id="ods-join_anti"></a><a id="ods-count"></a><a id="ods-size"></a><a id="ods-transform"></a><a id="ods-apply"></a><a id="ods-groups"></a><a id="ods-asof_join"></a>Aggregate / join | `group_by(f, keys)` → a GroupBy, then `agg(by, { name: expr })` (e.g. `col("x").sum()`, `ods.count()`, `col("x").quantile(0.9)`) · `size(by)` · `transform(by, expr)` · `apply(by, fn)` (once per group) · `groups(by)` (`(key, frame)` pairs) · `sum(by)`, `mean(by)`, … over every column — or `group_by(f, keys, aggs)` with the aggs an object, or `[name, op, column]` triples, op one of count, sum, mean, min, max, median, std, var, first, last, n_unique, any, all, argmax, argmin (`[name, "count"]` counts rows) · `join(a, b, on, on_b = on, how = "inner", suffix = "_right", validate = ())` — `on` a name or a list, `how` inner/left/full/semi/anti, `validate` `"many_to_one"`, `"one_to_many"` or `"one_to_one"` · `join_left` · `join_full` · `join_semi` · `join_anti` (the same, `how` fixed) · `asof_join(a, b, on, by = (), direction = "backward", tolerance = (), suffix = "_right")` — each left row takes the right row nearest at or before it (`"forward"`, `"nearest"`) · `concat(frames)` |
| <a id="ods-resample"></a>Time | `resample(f, on, every, aggs, by = ())` — rows grouped by the start of their `every` bucket (`"15m"`, `"1h"`, `"1d"`, `"1w"`, `"1mo"`, `"1q"`, `"1y"`) of a Date or Datetime column (buckets of its type) or an ISO date/time text column, sorted by time · `floor(s, every)` — each value's bucket start, in the value's shape |
| <a id="ods-matrix"></a><a id="ods-corr"></a><a id="ods-cov"></a>Matrices | `matrix(f, cols = every numeric, nulls = "raise")` — a [Matrix](#mat--matrices) of the columns (or of a list of Series), sharing null-free Float columns; `nulls: "drop"` leaves out rows with a null · `corr(f, cols = every numeric, method = "pearson")` (or `"spearman"`) · `cov(f, cols)` — labelled Frames: a `term` column, then one per variable; a column with nulls pairs over the rows both columns have |
| <a id="ods-all_of"></a><a id="ods-any_of"></a><a id="ods-not"></a><a id="ods-is_in"></a>Masks | `m1 & m2` · `m1 \| m2` · `m1 ^ m2` · `!m` · `eq(s, v)` · `ne(s, v)` · `is_in(s, values)` · `contains(s, text, case = true)` · `all_of(masks)` · `any_of(masks)` · `not(mask)` — three-valued, like SQL; parenthesize a comparison `&` joins |

The stack has its own chapter, **[The data stack](ods.md)**: the
columnar model, every Series and Frame verb with its semantics, null
handling, expressions, joins and grouped aggregation, each explained
with examples. Measured performance is in
[Writing fast olang](performance.md).

## `mat` — matrices

A `Matrix` is a dense, column-major table of Floats: `ods.matrix(f,
cols)` makes one from a Frame's columns without copying them, `@`
multiplies, and `mat` holds the small dense routines. Every `mat`
function is also a method of a Matrix (`X.gram()`, `X.t()`), and a
Matrix prints as a grid.

```olang
let f = ods.frame({ a: [1.0, 2.0, 3.0, 4.0], b: [2.0, 1.0, 0.0, 5.0], y: [3.0, 3.1, 2.9, 9.2] })
let X = ods.matrix(f, ["a", "b"])
let beta = mat.solve(X.gram(), X.t() @ f.y)        // least squares
println(ods.round(X @ beta, 1).to_list())          // [3.1, 3.0, 2.9, 9.2]
println(ods.round(mat.eigh(mat.of([[2.0, 1.0], [1.0, 2.0]])).values, 9).to_list())   // [3.0, 1.0]
println(ods.corr(f, ["a", "y"])["a"].to_list())
```

Arithmetic and the math functions work entry by entry, and always give
back a Matrix of Floats:

```olang
let X = mat.of([[0.25, -2.25], [4.0, 9.0]])
println(mat.sqrt(mat.abs(X)).to_list())   // [[0.5, 1.5], [2.0, 3.0]]
println(mat.floor(X).to_list())           // [[0.0, -3.0], [4.0, 9.0]]
println(mat.sign(X).to_list())            // [[1.0, -1.0], [1.0, 1.0]]
println((X * 2.0 + 1.0).to_list())        // [[1.5, -3.5], [9.0, 19.0]]
```

| Function | Description |
|---|---|
| `ods.matrix(f, cols?, nulls = "raise")` | a Matrix of a Frame's numeric columns (all of them, or the ones named) or of a list of Series; Int and Bool become Float |
| `X @ b`, `v @ X`, `X @ Y` | the product: a Series for a vector `b` (a list or a Series), `vᵀX` for a vector on the left, a Matrix for two matrices |
| <a id="mat-of"></a><a id="mat-identity"></a>`mat.of(rows)` / `mat.identity(n)` | a Matrix of a list of rows / the identity |
| <a id="mat-t"></a><a id="mat-gram"></a><a id="mat-matmul"></a>`mat.t(x)` / `mat.gram(x)` / `mat.matmul(a, b)` | the transpose (free: the same storage) / `XᵀX` in one parallel pass / `a @ b` |
| <a id="mat-col"></a><a id="mat-row"></a><a id="mat-shape"></a>`mat.col(x, j)` / `mat.row(x, i)` / `mat.shape(x)` | column `j` as a Series (shared) / row `i` as a list / `[rows, cols]`; `len(x)` is the row count |
| <a id="mat-mean"></a><a id="mat-std"></a><a id="mat-sum"></a>`mat.sum(x, axis = 0)` / `mat.mean(x, axis = 0)` / `mat.std(x, axis = 0, ddof = 1)` | a Series: one value per column (axis 0) or per row (axis 1) |
| `x + y`, `x - y`, `x * y`, `x / y`, `-x` | elementwise: Matrices of one shape, a number on either side, or a row (`1 × k`) or column (`n × 1`) Matrix, or a Series or list as long as `x` is wide (a row), broadcast as NumPy does |
| <a id="mat-abs"></a><a id="mat-sqrt"></a><a id="mat-cbrt"></a><a id="mat-sign"></a>`mat.abs(x)` `mat.sign(x)` `mat.sqrt(x)` `mat.cbrt(x)` | the absolute value, the sign (-1.0, 0.0 or 1.0), the square root and the cube root of every entry |
| <a id="mat-exp"></a><a id="mat-exp2"></a><a id="mat-expm1"></a>`mat.exp(x)` `mat.exp2(x)` `mat.expm1(x)` | e to the power of each entry, 2 to the power, and `exp(v) - 1`, accurate for entries near zero |
| <a id="mat-ln"></a><a id="mat-ln1p"></a><a id="mat-log2"></a><a id="mat-log10"></a>`mat.ln(x)` `mat.ln1p(x)` `mat.log2(x)` `mat.log10(x)` | the natural logarithm of each entry, `ln(1 + v)` (accurate near zero), and the base-2 and base-10 logarithms |
| <a id="mat-sin"></a><a id="mat-cos"></a><a id="mat-tan"></a><a id="mat-asin"></a><a id="mat-acos"></a><a id="mat-atan"></a>`mat.sin(x)` `mat.cos(x)` `mat.tan(x)` `mat.asin(x)` `mat.acos(x)` `mat.atan(x)` | the trigonometric functions and their inverses, in radians |
| <a id="mat-sinh"></a><a id="mat-cosh"></a><a id="mat-tanh"></a>`mat.sinh(x)` `mat.cosh(x)` `mat.tanh(x)` | the hyperbolic functions |
| <a id="mat-sigmoid"></a><a id="mat-logit"></a>`mat.sigmoid(x)` / `mat.logit(x)` | the logistic function `1 / (1 + e^-v)` of each entry / its inverse, `ln(v / (1 - v))` |
| <a id="mat-floor"></a><a id="mat-ceil"></a><a id="mat-trunc"></a><a id="mat-round"></a>`mat.floor(x)` `mat.ceil(x)` `mat.trunc(x)` / `mat.round(x, digits?)` | each entry rounded down, up, or toward zero (still Floats) / rounded to `digits` places |
| <a id="mat-pow"></a><a id="mat-clip"></a>`mat.clip(x, lo?, hi?)` / `mat.pow(x, e)` | each entry held between `lo` and `hi` / raised to the power `e` |
| <a id="mat-solve"></a><a id="mat-inv"></a>`mat.solve(a, b)` / `mat.inv(a)` | `x` with `a x = b` (LU with partial pivoting; `b` a vector or a Matrix) / the inverse |
| <a id="mat-cholesky"></a>`mat.cholesky(a)` | the lower factor `L` of a symmetric positive-definite `a = L Lᵀ` |
| <a id="mat-eigh"></a>`mat.eigh(a)` | `#{ values, vectors }` of a symmetric matrix, largest first, each vector's largest component positive |
| <a id="mat-cdist"></a>`mat.cdist(x, c, metric = "sqeuclidean")` | distances between the rows of `x` and of `c`, an `n × m` Matrix; `"euclidean"`, `"cityblock"` (`"manhattan"`), `"chebyshev"`, `"cosine"` |
| <a id="mat-to_frame"></a><a id="mat-to_list"></a>`mat.to_frame(x, names?)` / `mat.to_list(x)` | the columns as a Frame (named `0`, `1`, … by default) / the rows as lists |

The elementwise functions each take a Matrix and return a new Matrix of
the same shape, applying the matching `ods` math function to every
column. Each is a method too (`X.tanh()`), and the `ods` form accepts a
Matrix as well (`ods.tanh(X)`).

[Matrices](ods.md#matrices--odsmatrix-and-mat) in the data stack's
chapter explains the storage and the kernels, and compares them with
NumPy.

## `stats` — statistical inference

`stats` covers probability distributions, hypothesis tests, power
calculations, robust statistics, the bootstrap and time series
(`stats.ts`). Every statistic is pinned against SciPy reference
values in the test suite. Tests and fits return maps. Sampling draws
from a generator when given `rng:` (a [`random.rng`](#random--randomness)
or an Int seed), else from the `random` module's seeded stream, so
`random.seed` makes simulations reproducible either way.

```olang
let a = ods.series([5.1, 4.9, 6.2, 5.7, 5.5, 4.8, 5.9, 6.1])
let b = ods.series([4.2, 4.8, 4.5, 5.0, 4.4, 4.1, 4.9])
let t = stats.t_test(a, b)
println(`p = ${t.p_value |> str.fmt(".4f")}, d = ${t.d |> str.fmt(".2f")}`)
println(`difference ${t.diff |> str.fmt(".2f")}, 95% CI ${t.ci[0] |> str.fmt(".2f")} to ${t.ci[1] |> str.fmt(".2f")}`)
println(stats.norm.ppf(0.975) |> str.fmt(".6f"))     // 1.959964
println(stats.norm.cdf(ods.series([-1.96, 0.0, 1.96])).to_list() |> to_string)
let n = stats.n_for_power(0.5, power: 0.8)          // per group, d = 0.5
println(`${math.ceil(n)} per group`)                 // 64 per group
```

<a id="stats-norm-pdf"></a><a id="stats-t-pdf"></a><a id="stats-chi2-pdf"></a><a id="stats-f-pdf"></a><a id="stats-lognorm-pdf"></a><a id="stats-beta-pdf"></a><a id="stats-gamma-pdf"></a>**Distributions.** Each family is a namespace of `pdf` (`pmf` for a
count), `cdf`, `ppf` and `sample`. `x` (or `p`, or `k`) is a number or
a numeric Series: a Series gives a Series, one native pass, nulls kept,
in parallel past the elementwise threshold. A `ppf` outside [0, 1]
raises for a number and is NaN in a column. `sample(n, …, rng:)` is a
Series of `n` draws (Int for `poisson` and `binom`).

| Family | Parameters |
|---|---|
| <a id="stats-norm"></a>`stats.norm` | `mean = 0.0`, `std = 1.0` |
| <a id="stats-t"></a>`stats.t` | `df` |
| <a id="stats-chi2"></a>`stats.chi2` | `df` |
| <a id="stats-f"></a>`stats.f` | `d1`, `d2` |
| <a id="stats-lognorm"></a>`stats.lognorm` | `mu = 0.0`, `sigma = 1.0`: the log is normal with this mean and sd (NumPy's `lognormal`) |
| <a id="stats-beta"></a>`stats.beta` | `a`, `b` |
| <a id="stats-gamma"></a>`stats.gamma` | `shape`, `scale = 1.0` (SciPy's scale) |
| <a id="stats-poisson"></a><a id="stats-norm-cdf"></a><a id="stats-norm-ppf"></a><a id="stats-norm-sample"></a><a id="stats-t-cdf"></a><a id="stats-t-ppf"></a><a id="stats-t-sample"></a><a id="stats-chi2-cdf"></a><a id="stats-chi2-ppf"></a><a id="stats-chi2-sample"></a><a id="stats-f-cdf"></a><a id="stats-f-ppf"></a><a id="stats-f-sample"></a><a id="stats-lognorm-cdf"></a><a id="stats-lognorm-ppf"></a><a id="stats-lognorm-sample"></a><a id="stats-beta-cdf"></a><a id="stats-beta-ppf"></a><a id="stats-beta-sample"></a><a id="stats-gamma-cdf"></a><a id="stats-gamma-ppf"></a><a id="stats-gamma-sample"></a><a id="stats-poisson-pmf"></a><a id="stats-poisson-cdf"></a><a id="stats-poisson-ppf"></a><a id="stats-poisson-sample"></a><a id="stats-binom-pmf"></a><a id="stats-binom-cdf"></a><a id="stats-binom-ppf"></a><a id="stats-binom-sample"></a>`stats.poisson` | `lam` — `pmf`, `cdf`, `ppf`, `sample` |
| <a id="stats-binom"></a>`stats.binom` | `trials`, `p` — `pmf`, `cdf`, `ppf`, `sample` |

**Tests, power and description.**

| Function | Description |
|---|---|
| <a id="stats-describe"></a>`stats.describe(s)` | a map: `count`, `null_count`, `mean`, `std`, `min`, `q25`, `median`, `q75`, `max` |
| <a id="stats-corr"></a><a id="stats-cov"></a>`stats.corr(a, b)` / `stats.cov(a, b)` | Pearson correlation / sample covariance of two Series, over the rows where both are present |
| <a id="stats-t_test"></a>`stats.t_test(a, b, level = 0.95, alternative = "two-sided")` | Welch's two-sample test when `b` is a Series, the one-sample test against the mean `b` when it is a number: a map of `t`, `df`, `p_value`, the means (`mean_a`, `mean_b`, or `mean`), `diff`, `se`, `ci` (the interval of the difference at `level`, a pair; of the mean for one sample, as SciPy and R give it) and `d` (Cohen's d: the difference over the pooled sd). `alternative` is `"two-sided"`, `"greater"` or `"less"` |
| <a id="stats-chi2_test"></a>`stats.chi2_test(observed, expected)` | the χ² goodness-of-fit test of two Series of counts: a map with `chi2`, `df`, `p_value` |
| <a id="stats-lm"></a>`stats.lm(y, xs)` | ordinary least squares with an intercept, a map of coefficients and fit |
| <a id="stats-power_t"></a>`stats.power_t(effect, n, alpha = 0.05, alternative = "two-sided", kind = "two-sample", ratio = 1.0)` | the power of a t-test by the noncentral t (statsmodels' `TTestIndPower`/`TTestPower`): `effect` is Cohen's d, `n` the first group's size (`ratio` the second's over it), `kind` `"two-sample"`, `"one-sample"` or `"paired"` |
| <a id="stats-n_for_power"></a>`stats.n_for_power(effect, power = 0.8, alpha = 0.05, alternative = "two-sided", kind = "two-sample", ratio = 1.0)` | the `n` (a Float, per group) at which `power_t` reaches `power` |
| <a id="stats-mann_whitney"></a>`stats.mann_whitney(a, b, alternative = "two-sided")` | the Mann–Whitney U test by the normal approximation with tie and continuity corrections (SciPy's `method="asymptotic"`): `u` (of `a`), `z`, `p_value`, `effect` (U / n₁n₂, the chance a value of `a` exceeds one of `b`) |
| <a id="stats-prop_z_test"></a>`stats.prop_z_test(count, nobs, value = 0.0, alternative = "two-sided", level = 0.95)` | the z-test of proportions (statsmodels' `proportions_ztest`): two counts of successes out of two `nobs` (each a list of two or a Series) test p₁ − p₂ against `value` with the pooled proportion's variance; one count and one `nobs` test p against `value` with the sample proportion's. A map of `z`, `p_value`, the proportions (`prop_a`, `prop_b`, or `prop`), `diff` (p₁ − p₂, or p − `value`), `se` (the test's) and `ci` (Wald's interval of p₁ − p₂, or of p, at `level`). `alternative` is `"two-sided"`, `"greater"` or `"less"` |
| <a id="stats-spearman"></a>`stats.spearman(a, b)` | Spearman's rank correlation over the complete pairs: `rho`, `p_value`, `n` |

**Robust statistics and the bootstrap.**

| Function | Description |
|---|---|
| <a id="stats-mad"></a>`stats.mad(s, scale = "normal")` | the median absolute deviation, times 1.4826 by default (a normal sample's sd); `scale: 1.0` for the raw MAD |
| <a id="stats-iqr"></a>`stats.iqr(s)` | the interquartile range, q75 − q25 (linear interpolation, as `ods.quantile`) |
| <a id="stats-zscore"></a>`stats.zscore(s, robust = false)` | standard scores: `(x − mean) / sd`, or with `robust: true` `(x − median) / mad`; nulls stay null |
| <a id="stats-tukey_fences"></a>`stats.tukey_fences(s, k = 1.5)` | the pair `(q25 − k·IQR, q75 + k·IQR)` |
| <a id="stats-bootstrap"></a>`stats.bootstrap(s, stat = "mean", n = 2000, seed?, rng?, level = 0.95, compare = "diff")` | `n` resamples, each the statistic (`"mean"`, `"median"`, `"std"`, `"var"`, `"sum"`, or a quantile as a number such as `0.9`), and the percentile interval at `level`: a map of `estimate`, `lo`, `hi`, `ci`, `se` and `draws` (a Series). `s` may be a list of two Series, each resampled on its own: then the statistic is compared by `compare`, `"diff"` (`a − b`) or `"ratio"` (`a / b`). Native and parallel; resample `i` draws from stream `i` of its seed, so the result is the same on any number of threads |

```olang
let r = random.rng(4)
let x = r.normal(500, 10.0, 2.0)
let (lo, hi) = stats.tukey_fences(x, k: 3.0)
println(`a robust sd of ${stats.mad(x) |> str.fmt(".2f")}`)
let boot = stats.bootstrap(x, "median", n: 1000, rng: r)
println(boot.lo < boot.estimate && boot.estimate < boot.hi)   // true
let a = r.normal(400, 50.0, 12.0)
let b = r.normal(400, 52.0, 12.0)
let lift = stats.bootstrap([b, a], compare: "ratio", seed: 2)
println(`lift ${lift.estimate - 1.0 |> str.pct()}`)
```

### `stats.ts` — time series

A series is a numeric Series with no nulls (`interpolate` or `fill_null`
first). The functions are methods of a Series too: `s.acf(48)`.

| Function | Description |
|---|---|
| <a id="stats-ts"></a><a id="stats-ts-acf"></a>`stats.ts.acf(s, lags?, ci = 0.95)` | the autocorrelation at lags 0..=`lags` (default `10·log₁₀ n`), by FFT in O(n log n): a Frame of `lag`, `acf`, and Bartlett's interval `lo`, `hi` at level `ci` (statsmodels' `acf(fft=True, alpha=…)`) |
| <a id="stats-ts-pacf"></a>`stats.ts.pacf(s, lags?, ci = 0.95, method = "yw")` | partial autocorrelations by Yule–Walker (`"yw"`, statsmodels' `ywadjusted`; `"ywm"` its `ywmle`): a Frame of `lag`, `pacf`, `lo`, `hi` (± z/√n) |
| <a id="stats-ts-decompose"></a>`stats.ts.decompose(s, period, model = "additive", time?)` | a centred moving average's `trend`, the phase means of the rest as `seasonal`, and `resid` (statsmodels' `seasonal_decompose`; `"multiplicative"` divides): a Frame of `observed`, `trend`, `seasonal`, `resid` (the trend null where the average does not reach), with a `time` column first when `time:` (a Date or Datetime Series) is given |
| <a id="stats-ts-holt_winters"></a>`stats.ts.holt_winters(s, season?, trend = "add", seasonal = "add", fit = true, alpha?, beta?, gamma?, time?)` | Holt-Winters exponential smoothing: an additive trend (`trend: "none"` for none), and with a `season` an additive or multiplicative (`"mul"`) season of that length (no `season`: Holt's linear method). The rates not given are fitted by bounded Nelder–Mead on the sum of squared one-step errors. The first season (one value without a season) sets the initial state, as Winters' method does. A `HoltWinters` value: `forecast(h)`, and the fields `fitted`, `resid`, `params` (`alpha`, `beta`, `gamma`), `sse`, `level`, `slope`, `season`, `n`, `m` |
| <a id="stats-ts-forecast"></a>`stats.ts.forecast(model, h)` | the `h` forecasts after the series: a Series, or with the model's `time:` a Frame of `time` (continuing the series' step: a day, an hour, a calendar month) and `forecast` |
| <a id="stats-ts-seasonal_naive"></a>`stats.ts.seasonal_naive(s, season, h, time?)` | the last `season` values, repeated over `h` steps (a Series, or a Frame with `time:`) |

```olang
let t = ods.arange(0, 140)
let y = t * 0.5 + 100.0 + (t % 7).cast("Float") * 2.0
let hw = stats.ts.holt_winters(y, season: 7)
println(hw.forecast(3).to_list() |> map((v) => str.fmt(v, ".1f")))   // ["170.0", "172.5", "175.0"]
println(hw.params.alpha >= 0.0 && hw.sse < 1e-6)                      // true
let c = stats.ts.acf(y.diff().fill_null(0.0), 14)
println(c.n_rows())                                                    // 15
```

**[The data stack](ods.md#stats--from-description-to-inference)**
covers the module end to end, including a complete regression workflow
and how to interpret p-values and `r2`.

## `learn` and `ml` — machine learning

`learn` trains, predicts and evaluates models over Frames: splits and
folds, scalers, encoders and imputers, linear and logistic regression,
trees, random forests, gradient boosting, k-nearest neighbours, naive
Bayes, k-means, Gaussian mixtures and PCA, and the metrics to judge
them. Every kernel is Rust (`olang-ods`), parallel past measured sizes,
and pinned against scikit-learn in the test suite. `learn` functions
take their options by name (`learn.forest(f, y: "churn", n_trees: 300,
seed: 1)`) or in one trailing map or object (`{ n_trees: 300 }` and
`{ n_trees: 300 }` are the same options), and an unknown option is an
error naming the options there are. **`use ml`** adds short names for a few
options and the forms that call an olang function (below).

A fit returns a Map: `fit.params.sqft`, `fit.r2`, `fit.coef` (a Frame of
term, estimate, se, t, p, lo, hi) read like fields. Its `model` entry is
what `learn.predict` uses, and its `spec` entry refits it, so
`learn.cross_validate`, `learn.learning_curve` and `learn.grid_search`
refit natively, in parallel over folds. A fit's methods are `learn`'s
functions: `fit.predict(test)`, `fit.summary()`, `fit.importance()`,
`fit.conf_int(0.9)`. A method wins over the fit's entry of the same name,
so `fit.importance` reads the Frame and `fit.importance()` computes it.
Inputs are column names (`()` means every column but the target). A String column is one-hot encoded
with the training levels, and the first level is dropped for models with an
intercept. A Bool becomes 0/1. A row with a null (or NaN) in a used column
is left out of a fit (`fit.dropped` counts them) and predicts null.
Classification or regression follows the target's type (Float is
regression; String, Bool and Int are classes), and `task` overrides it.
Every random choice takes `seed`. Without one, a seed is drawn from the
`random` stream and recorded in the spec. Results do not depend on the
thread count.

```olang
use ml
use ods { col }
let i = ods.arange(120)
let homes = ods.frame({
    sqft: ((i * 37) % 100).cast("Float") * 20.0 + 600.0,
    hood: ods.where(i % 3 == 0, "east", "west"),
    noise: ((i * 13) % 7).cast("Float"),
})
let homes = homes.with({
    price: col("sqft") * 0.2 + 50.0 + ods.where(col("hood") == "east", 30.0, 0.0) + col("noise"),
})
let s = ml.split(homes, test: 0.25, seed: 7)
let fit = ml.linear(s.train, y: "price", x: ["sqft", "hood"])
println(fit.params.sqft > 0.19)                       // true
let pred = ml.predict(fit, s.test)
println(ml.rmse(s.test.price, pred) < 5.0)            // true
println(ml.cross_validate(fit, homes, folds: 4).n_rows())   // 4
```

**On a Frame.** The models are a Frame's methods:
`homes.linear("price ~ sqft + C(hood)")`, `homes.forest(y: "sold",
n_trees: 200)` and `pts.kmeans(k: 4)` are `learn.linear(homes, …)` and
the rest (`linear`, `ridge`, `lasso`, `elastic_net`, `logistic`, `tree`,
`forest`, `boost`, `knn`, `naive_bayes`, `kmeans`, `gmm`, `pca`). The
other learn functions are not methods of a Frame, so a column named
like one (`judged.silhouette`) still reads as a column.

**Formulas.** Every supervised model also takes a formula where `y` and
`x` go: `learn.linear(f, "price ~ sqft + C(hood) + C(kind):C(hour) +
I(sqft^2)")`. The notation is R's and patsy's, parsed natively: `+` adds
a term, `a:b` is an interaction, `a * b` is `a + b + a:b`, `a / b` is
`a + a:b` (b nested in a; `(a + b) / c` is `a + b + a:b:c`), `(a + b +
c)^2` (or `**`) is every interaction of up to two of them, `-` removes a
term, and `- 1` (or `+ 0`) drops the intercept. `C(x)` treats a column
as categorical whatever its type, so an Int hour becomes 24 levels. A
String or Category column named bare is categorical too. `I(…)` is
arithmetic (`+ - * / ^`, numbers, columns), evaluated by the expression
engine, and `log(x)`, `sqrt(x)` and the other math functions are terms
of their own. The response may be an expression too, as in `log(price) ~ …`.
Coding follows patsy, so the design has full rank. A categorical factor
uses treatment contrasts where its margin is already in the model and
is coded in full where it is not, so `C(day):C(hour)` alone gives one
column per cell but one. Columns are named `hood_west` and
`kind_loft:hour_3`. `fit.predict(new)` computes the formula's columns on
the new rows with the training levels. An error points into the
formula:

```olang
let n = 48
let f = ods.frame({
    x: ods.arange(n) * 0.25,
    kind: ods.tile(ods.series(["flat", "house", "loft"]), n / 3),
    hour: ods.arange(n) % 4,
})
let f = f.with({ y: f.x * 2.0 + f.x * f.x * 0.5 + f.hour * 0.1 + 1.0 })
let fit = f.linear("y ~ x + I(x^2) + C(kind):C(hour)")
println(len(fit.features))                       // 13
println(math.round(fit.params["I(x^2)"] * 1000.0) / 1000.0)   // 0.5
println(fit.conf_int(0.9).columns())             // ["term", "lo", "hi"]
println(fit.predict(f, interval: "prediction").n_rows())   // 48
```

| Function | Description |
|---|---|
| <a id="learn-split"></a>`learn.split(f, opts)` | `#{ train, test }`; opts `test` (fraction or rows, 0.25), `stratify` (a column), `shuffle`, `seed` |
| <a id="learn-kfold"></a><a id="learn-folds"></a>`learn.kfold(f \| n, k, opts)` / `learn.folds(f, k, opts)` | fold ids per row / the folds as `#{ fold, train, test }`; opts `shuffle`, `stratify`, `seed` |
| <a id="learn-time_splits"></a>`learn.time_splits(f \| n, n_splits, opts)` | rolling-origin `#{ train, test }` windows (sklearn's `TimeSeriesSplit`); opts `test_size`, `gap`, `max_train` |
| <a id="learn-scaler"></a><a id="learn-one_hot"></a><a id="learn-imputer"></a>`learn.scaler(f, cols, opts)`, `learn.one_hot(f, cols, opts)`, `learn.imputer(f, cols, opts)` | fitted transformers: `method` standard/minmax/robust; `drop_first`; `strategy` mean/median/most_frequent/constant and `fill` |
| <a id="learn-transform"></a>`learn.transform(model, f)` | apply a fitted scaler, encoder, imputer or PCA |
| <a id="learn-poly"></a>`learn.poly(f, cols, degree, opts)` | polynomial columns (`a^2`, `a*b`) appended; `interaction_only` |
| <a id="learn-linear"></a>`learn.linear(f, y, x, opts)` | OLS: `params`, `coef`, `r2`, `adj_r2`, `sigma`, `aic`, `bic`, `fitted`, `resid`; opts `intercept`, `weights`. `y` may be a formula (`"price ~ sqft + C(hood)"`) in this and every supervised model |
| <a id="learn-ridge"></a><a id="learn-lasso"></a><a id="learn-elastic_net"></a>`learn.ridge`, `learn.lasso`, `learn.elastic_net` `(f, y, x, opts)` | penalized regression (sklearn's objectives): `alpha`, `l1_ratio`, `intercept`, `max_iter`, `tol` |
| <a id="learn-logistic"></a>`learn.logistic(f, y, x, opts)` | binary (IRLS) or multinomial (Newton) logistic regression with se, z, p and odds ratios; `C` or `penalty`, `class_weight` (`"balanced"` or a map), `weights` |
| <a id="learn-tree"></a>`learn.tree(f, y, x, opts)` | CART: `max_depth`, `min_samples_split`, `min_samples_leaf`, `criterion` (gini, entropy, squared_error), `max_features`, `task`, `seed` |
| <a id="learn-forest"></a>`learn.forest(f, y, x, opts)` | random forest, trees grown in parallel: the tree options plus `n_trees`, `bootstrap`, `max_samples`, `oob` (gives `oob_score`) |
| <a id="learn-boost"></a>`learn.boost(f, y, x, opts)` | histogram gradient boosting (squared loss, or log loss for a binary target): `n_trees`, `learning_rate`, `max_depth`, `max_leaf_nodes`, `min_samples_leaf`, `l2`, `subsample`, `max_bins`, `early_stopping`, `validation_fraction`, `validation_rows` (row indices held out instead: an explicit validation set), `validation_tail` (the last n rows held out: a time series' most recent), `n_iter_no_change`; the fit says `train_loss`, `valid_loss` (each round's) and `best_iter` |
| <a id="learn-knn"></a><a id="learn-naive_bayes"></a>`learn.knn(f, y, x, opts)` / `learn.naive_bayes(f, y, x, opts)` | k-nearest neighbours (`k`, `weights_by`) / Gaussian naive Bayes (`var_smoothing`) |
| <a id="learn-kmeans"></a><a id="learn-gmm"></a>`learn.kmeans(f, cols, k, opts)` / `learn.gmm(f, cols, k, opts)` | k-means++ (`n_init`, `max_iter`, `seed`): `labels`, `centers`, `inertia` / Gaussian mixture by EM: `means`, `weights`, `bic` |
| <a id="learn-pca"></a>`learn.pca(f, cols, opts)` | principal components (`n_components`, `scale`): `explained_variance`, `explained_variance_ratio`, `components` |
| <a id="learn-silhouette"></a>`learn.silhouette(f, cols, labels, opts)` | mean silhouette coefficient; `sample`, `seed` |
| <a id="learn-conf_int"></a>`learn.conf_int(model, level = 0.95)` | the coefficients' intervals: a Frame of term, lo, hi |
| <a id="learn-predict"></a>`learn.predict(model, f, opts)` | values, class labels or clusters; `interval`: `"confidence"` or `"prediction"` (an OLS interval Frame at `level`); `kind`: `"prob"` (positive class, or a Frame for 3+ classes), `"probs"`, `"link"`, `"confidence"` / `"prediction"` (an OLS interval Frame at `level`); `trees: k` a boosted model's prediction from its first k trees (staged) |
| <a id="learn-importance"></a><a id="learn-summary"></a><a id="learn-params"></a>`learn.importance(model)`, `learn.summary(model, opts)`, `learn.params(model)` | importances (impurity, or abs(coef)) / the model as a Frame / estimates by term |
| <a id="learn-score"></a>`learn.score(model, f, metric)` | one metric against the target column of `f` |
| <a id="learn-spec"></a><a id="learn-fit"></a>`learn.spec(kind, y, x, opts)` / `learn.fit(spec, f)` | how to fit, without fitting (a map of `kind`, `y`, `x` and `options`, the options checked now, as the fit checks them) / fit a spec or refit a model |
| <a id="learn-cross_validate"></a>`learn.cross_validate(spec, f, opts)` | per-fold scores (`folds`, `metrics`, `seed`); stratified for classifiers |
| <a id="learn-permutation_importance"></a>`learn.permutation_importance(model, f, opts)` | `metric`, `repeats`, `seed` |
| <a id="learn-partial_dependence"></a>`learn.partial_dependence(model, f, feature, opts)` | the mean prediction over a grid (`grid`, `points`, `sample`) |
| <a id="learn-learning_curve"></a>`learn.learning_curve(spec, f, opts)` | train and test scores by training size (`sizes`, `folds`, `metric`) |
| <a id="learn-grid_search"></a>`learn.grid_search(spec, f, grid, opts)` | `#{ results, best, best_score, metric, model }`; the grid a map or an object of option to values (`{ max_depth: [2, 3, 4] }`), each key an option of the spec's kind |
| <a id="learn-rmse"></a><a id="learn-mse"></a><a id="learn-mae"></a><a id="learn-mape"></a><a id="learn-r2"></a>`learn.rmse`, `learn.mse`, `learn.mae`, `learn.mape`, `learn.r2` `(y, pred)` | regression metrics |
| <a id="learn-accuracy"></a><a id="learn-precision"></a><a id="learn-recall"></a><a id="learn-f1"></a>`learn.accuracy(y, pred)`, `learn.precision`, `learn.recall`, `learn.f1` `(y, pred, opts)` | label metrics; `average` binary/macro/micro/weighted, `pos` |
| <a id="learn-log_loss"></a><a id="learn-brier"></a><a id="learn-auc"></a><a id="learn-average_precision"></a>`learn.log_loss`, `learn.brier`, `learn.auc`, `learn.average_precision` `(y, p, opts)` | probability metrics; `pos` names the positive class |
| <a id="learn-roc"></a><a id="learn-pr_curve"></a>`learn.roc`, `learn.pr_curve` `(y, p, opts)` | the curves as Frames |
| <a id="learn-confusion"></a><a id="learn-classification_report"></a>`learn.confusion(y, pred)`, `learn.classification_report(y, pred)` | Frames |
| <a id="learn-at_threshold"></a><a id="learn-threshold_sweep"></a>`learn.at_threshold(y, p, opts)` / `learn.threshold_sweep(y, p, opts)` | counts and rates at one `threshold` / at every distinct one |
| <a id="learn-calibration"></a>`learn.calibration(y, p, opts)` | predicted against observed per bin (`bins`, `strategy` uniform/quantile) |

<a id="ml-forest"></a>`use ml` mirrors each of these with keywords (`ml.forest(f, y: "churn",
trees: 300, seed: 1)`; `trees`, `bins`, `validation` and `patience` are the
short names of `n_trees`, `max_bins`, `validation_fraction` and
<a id="ml-boost"></a>`n_iter_no_change`; `ml.boost`'s `validation` may also be a Frame, its
rows appended to the data's and held out, and `validation_rows` or
`validation_tail` turns early stopping on). It adds three more: `prob(model, f)`, the class
probabilities; `fit_transform(model_fn, data)`; and a
`cross_validate(fit, data)` whose `fit` may also be a
`(train) => model` function, called once per fold:

| `ml` function | Purpose |
|---|---|
| <a id="ml-split"></a><a id="ml-kfold"></a><a id="ml-folds"></a><a id="ml-time_splits"></a>`split`, `kfold`, `folds`, `time_splits` | splitting, with `test:`, `k:`, `stratify:`, `seed:` |
| <a id="ml-scaler"></a><a id="ml-one_hot"></a><a id="ml-imputer"></a><a id="ml-transform"></a><a id="ml-fit_transform"></a><a id="ml-poly"></a>`scaler`, `one_hot`, `imputer`, `transform`, `fit_transform`, `poly` | preprocessing |
| <a id="ml-linear"></a><a id="ml-ridge"></a><a id="ml-lasso"></a><a id="ml-elastic_net"></a><a id="ml-logistic"></a>`linear`, `ridge`, `lasso`, `elastic_net`, `logistic` | linear models, `y:` and `x:` |
| <a id="ml-tree"></a><a id="ml-knn"></a><a id="ml-naive_bayes"></a>`tree`, `forest`, `boost`, `knn`, `naive_bayes` | trees, ensembles and the rest |
| <a id="ml-kmeans"></a><a id="ml-gmm"></a><a id="ml-pca"></a><a id="ml-silhouette"></a>`kmeans`, `gmm`, `pca`, `silhouette` | unsupervised |
| <a id="ml-predict"></a><a id="ml-prob"></a><a id="ml-importance"></a><a id="ml-summary"></a><a id="ml-params"></a><a id="ml-score"></a><a id="ml-spec"></a><a id="ml-fit"></a>`predict`, `prob`, `importance`, `summary`, `params`, `score`, `spec`, `fit` | the model interface |
| <a id="ml-cross_validate"></a><a id="ml-permutation_importance"></a><a id="ml-partial_dependence"></a><a id="ml-learning_curve"></a><a id="ml-grid_search"></a>`cross_validate`, `permutation_importance`, `partial_dependence`, `learning_curve`, `grid_search` | evaluation |
| <a id="ml-rmse"></a><a id="ml-mse"></a><a id="ml-mae"></a><a id="ml-mape"></a><a id="ml-r2"></a><a id="ml-accuracy"></a><a id="ml-precision"></a><a id="ml-recall"></a><a id="ml-f1"></a><a id="ml-log_loss"></a><a id="ml-brier"></a><a id="ml-auc"></a><a id="ml-average_precision"></a><a id="ml-roc"></a><a id="ml-pr_curve"></a><a id="ml-confusion"></a><a id="ml-classification_report"></a><a id="ml-at_threshold"></a><a id="ml-threshold_sweep"></a><a id="ml-calibration"></a>`rmse`, `mse`, `mae`, `mape`, `r2`, `accuracy`, `precision`, `recall`, `f1`, `log_loss`, `brier`, `auc`, `average_precision`, `roc`, `pr_curve`, `confusion`, `classification_report`, `at_threshold`, `threshold_sweep`, `calibration` | metrics |

Early stopping on a time series holds out its most recent rows, not a
random tenth: `validation_tail` (or `validation_rows`, or a `validation`
Frame) says which, `valid_loss` is their loss each round, and `trees:`
in `predict` gives the error curve on any rows:

```olang
use ml
let t = ods.arange(400).cast("Float")
let f = ods.frame({ t: t, y: (t / 20.0).sin() + (ods.arange(400) % 7).cast("Float") * 0.05 })
let m = ml.boost(f, y: "y", x: ["t"], trees: 200, validation_tail: 80, patience: 10, seed: 1)
println(len(m.valid_loss) > m.best_iter)                // true: a loss each round
let recent = f.tail(80)
let first = ml.rmse(recent.y, ml.predict(m, recent, trees: 1))
let kept = ml.rmse(recent.y, ml.predict(m, recent))
println(kept < first)                                   // true
```

**[The data stack](ods.md#learn--machine-learning)** walks through a
classification workflow end to end, and gives the benchmarks against
scikit-learn.

## `plot` — charts as SVG text

`plot` draws charts as complete SVG documents, returned as strings. You
can save one with `fs.write_file`, serve it over `http`, or put it on a
<a id="plot-line"></a><a id="plot-scatter"></a><a id="plot-area"></a>page with `dom.set_html`. `plot.line`, `plot.scatter`, `plot.area`,
<a id="plot-lines"></a><a id="plot-xy"></a>`plot.lines` (multi-series with legend), `plot.xy` (layered marks over
<a id="plot-bar"></a><a id="plot-bars"></a><a id="plot-stacked"></a>shared scales), `plot.bar`, `plot.bars` (grouped), `plot.stacked`,
<a id="plot-hist"></a><a id="plot-heatmap"></a><a id="plot-box"></a>`plot.hist`, `plot.heatmap`, and `plot.box` take Series data plus one
options map (`title`, `x_label`, `y_label`, `width`, `height`, `theme`
— `"dark"` re-tunes every color for a dark surface — `paper` and `ink`,
which take the background and the frame's color from the page
(`"transparent"`, `"currentColor"`) instead of the theme, `responsive`,
which sizes the SVG to its container, `font_size` and `font` for the
text — the default 12.5 suits a 720×440 document, a chart drawn into a
narrow column wants less — plus the color system below; unknown keys
are errors). Defaults follow a colorblind-validated
ten-hue palette, so a chart is presentable with `#{}` — and color is
an option, not a fate: `colors` gives a chart its own palette, `vary`
colors bar categories individually, `scale` picks a heatmap ramp
<a id="plot-ramp"></a>(`ocean`/`ember`/`thermal`/`diverging`), and `plot.ramp(name, t)`
hands the same ramps to your code. Every chart carries its description
as data (a `<metadata class="olang-chart">` of JSON after its opening
<a id="plot-describe"></a>tag), and `plot.describe(svg)` answers it as a Map — `Err` for text
that carries none ([the data stack](ods.md#a-charts-description)). A
chart's ids (an area's gradient) start with `vz` and a hash of the
chart, so charts share a page without sharing an id.
<a id="plot-gg"></a>`plot.gg(p)` renders a [`gg`](#gg--a-grammar-of-graphics) plot to SVG
<a id="plot-gg_scene"></a>and `plot.gg_scene(p)` to its scene as JSON (the display list a host
draws natively). In `viz`, `"color_by": "column"`
maps values onto a ramp per point — continuous color encoding on both
the SVG and canvas targets.

One level up, **`use viz`** (an embedded olang package) makes a chart
a *value*: a spec map with data (records or a Frame), a mark, and
column-name encodings — `color` splits series, `layers` composes
marks, and `viz.draw` compiles the same specs to canvas draw-lists in
the browser. A spec's keys are checked: `w` and `h` are accepted as the
short forms of `width` and `height`, and any key the grammar does not
know is an error naming it, so a misspelled option never renders
silently at the default. With `"interactive": true` marks carry their datum as
`data-*` attributes, and `viz.tooltip` / `viz.on_mark` / `viz.brush`
turn hover, click-to-filter, and brush-to-zoom into one-liners. See
[the data stack](ods.md#the-viz-grammar).

| `viz` function | Purpose |
|---|---|
| `chart(spec)` | Render a spec (data + mark + encodings) to a standalone SVG string |
| `draw(el, spec)` | Compile the same spec to canvas draw-lists on a browser element |
| `tooltip(el)` | Attach hover tooltips reading each mark's `data-*` datum |
| `on_mark(el, event, handler)` | Call `handler` with the datum when a mark fires `event` (e.g. click-to-filter) |
| `brush(el, handler)` | Drag-select a range on the chart, calling `handler` with the bounds |

Above both sits **`use dash`** — the dashboard kit. Its helpers build a
dashboard shell as pure, escaped HTML strings (natively tested), and
`dash.styles()` ships the CSS so a page needs none of its own:

| `dash` function | Purpose |
|---|---|
| `kpi(label, value, note)` | A single metric tile |
| `stat(label, value, note, accent)` | Like `kpi`, with an accent color |
| `card(title, inner)` | A titled panel wrapping arbitrary HTML |
| `half(title, inner)` | A two-column-span card for wide content |
| `wide(title, inner)` | A full-width card |
| `grid(cards, columns)` | Lay a list of cards out in an N-column grid |
| `styles()` | The `<style>` block the shell needs |

The wiring pattern stays in your program: fetch, compute, `dom.set_html`
the shell, fill the chart mounts with `viz.chart`. The tracker's
`/board.html` is the complete example: a KPI row, five charts, a
URL-carried status filter, and a 5-second auto-refresh in one source
file.

```olang
let x = ods.linspace(0.0, 6.28, 50)
let svg = plot.line(x, x.sin(), title: "sin(t)", x_label: "t")
println(str.contains(svg, "<svg"))
```

**[The data stack](ods.md#plot--charts-as-svg-text)** covers each chart
type and how each handles nulls.

## `gg` — a grammar of graphics

`gg` describes a plot the way R's ggplot2 does (bring it in with `use
gg`): data, aesthetic mappings,
and layers (a geom drawn from a stat's output after a position), then
scales, a facet, a coordinate system, labels and a theme. A plot is a
value — a map built in steps, each subject-first so it pipes — and
nothing in the module computes: `plot.gg` does it all natively (stats,
scale training, positions, facet layout, legends, text measurement) and
serializes one scene to SVG. A plot that is a notebook cell's or the
REPL's value is drawn natively by an editor (the kernel sends its scene:
[tooling](tooling.md)), with each mark's values on hover and a dragged
<a id="gg-svg"></a><a id="gg-save"></a>range zoomed; `gg.svg(p)` is its SVG text and `gg.save(p, path)` writes
it.

```olang
use gg
let f = ods.frame({
    size: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
    price: [2.1, 3.9, 6.2, 7.8, 10.1, 12.2],
    kind: ["a", "b", "a", "b", "a", "b"],
})
let p = gg.plot(f, gg.aes(x: "size", y: "price", color: "kind"))
    |> gg.point(size: 2)
    |> gg.smooth(method: "lm", se: false)
    |> gg.scale_y_continuous(labels: "dollar")
    |> gg.labs(title: "Price by size")
assert(str.starts_with(gg.svg(p), "<svg"))
```

A mapping names a column (`"price"`), holds a Series of the frame's
length, or names a variable the layer's stat computes:
<a id="gg-aes"></a><a id="gg-after_stat"></a>`gg.aes(y: gg.after_stat("density"))`. A number or a Bool in `aes`, or
`gg.constant(value)`, is a constant *mapping*: one value for every row
that still groups and keys a legend, as ggplot's `aes(group = 1)` and
<a id="gg-line"></a>`aes(colour = "all")` do (`gg.line(gg.aes(group: 1))` joins a line across
a categorical x; a String in `aes` always names a column, so a constant
String says `gg.constant("all")`). A mapped `group` is the grouping
alone, not crossed with the other categories. A constant look goes to
<a id="gg-point"></a>the layer instead (`gg.point(color: "steelblue", alpha: 0.4, size: 2)`): colours
are names or `#hex`, sizes are ggplot's units (a point's `size` 1.5, a
line's `linewidth` 0.5), a text's `size` is pixels. Strings mapped to a
position that all read as ISO dates (`2024-03-01`, `2024-03-01 14:30`)
make a date axis; other strings are categories, sorted naturally unless a
scale's `limits` orders them. A Category column keeps its levels' order
(`to_category(levels: ["Jan", "Feb", "Mar"])`) on an axis, in a legend and
in a facet's panels; `limits` still overrides it. Errors say what is wrong and what exists: a
missing column lists the frame's.

| Building | Purpose |
|---|---|
| <a id="gg-plot"></a>`plot(data, mapping)` | a plot of a Frame (or records) with a default mapping |
| `aes(x, y, color, fill, size, shape, alpha, linetype, linewidth, group, label, xmin, xmax, ymin, ymax, xend, yend, weight, sample, xintercept, yintercept)` | the mappings (`colour` too) |
| `after_stat(name)` | a stat's variable as a mapping: `count`, `density`, `ncount`, `ndensity`, `scaled`, `prop`, `ecdf`, … |
| <a id="gg-constant"></a>`constant(value)` | one value for every row, as a mapping (`color: gg.constant("all")`): a group and a legend key |
| <a id="gg-layer"></a>`layer(p, geom, stat, position, mapping, data, params)` | any geom with any stat and position |
| <a id="gg-scene"></a>`svg(p)` · `save(p, path)` · `scene(p)` | the SVG text, written to a file; the scene as JSON (what a host draws) |

Every geom takes `mapping` and `data` (a layer's own, else the plot's;
`inherit: false` leaves the plot's mapping out), its constants, and
`legend: false` to keep it out of the legends.

| Geom | Draws |
|---|---|
| <a id="gg-jitter"></a>`point(p, …)` · `jitter(p, width, height, seed, …)` | points; points moved at random (seeded) |
| <a id="gg-path"></a><a id="gg-step"></a>`line(p, …)` · `path(p, …)` · `step(p, direction, …)` | lines in x order, in data order, as a staircase (`"hv"`, `"vh"`) |
| <a id="gg-area"></a><a id="gg-ribbon"></a>`area(p, …)` · `ribbon(p, …)` | an area from zero (stacked by group), a band from `ymin` to `ymax` |
| <a id="gg-bar"></a><a id="gg-col"></a>`bar(p, …)` · `col(p, …)` | bars counting each x, bars of height y (stacked; `position: "dodge"` or `"fill"`) |
| <a id="gg-histogram"></a><a id="gg-freqpoly"></a>`histogram(p, bins, binwidth, boundary, center, breaks, …)` · `freqpoly(p, …)` | binned counts as bars, as a line |
| <a id="gg-density"></a>`density(p, bw, adjust, kernel, n, trim, linewidth, linetype, …)` | a kernel density estimate: `bw` `"nrd0"` (Silverman's rule, the default), `"nrd"`, `"scott"` or a number; kernels gaussian, epanechnikov, rectangular, triangular, biweight |
| <a id="gg-boxplot"></a>`boxplot(p, width, coef, outliers, linewidth, …)` | median, hinges, whiskers at 1.5 IQR, outliers |
| <a id="gg-violin"></a>`violin(p, scale, trim, bw, adjust, draw_quantiles, …)` | each group's density mirrored (`scale` `"area"`, `"count"`, `"width"`) |
| <a id="gg-errorbar"></a><a id="gg-pointrange"></a><a id="gg-linerange"></a><a id="gg-crossbar"></a><a id="gg-position_dodge"></a>`errorbar(p, width, position, …)` · `pointrange(p, position, …)` · `linerange(p, position, …)` · `crossbar(p, width, position, …)` | intervals from `ymin` to `ymax`; `position: gg.position_dodge(width: 0.5)` sets groups side by side (each with `alpha`, `linewidth`) |
| <a id="gg-summary"></a>`summary(p, fun, level, mult, geom, alpha, fill, linewidth, position, …)` | y summarised at each x: `fun` `"mean_se"` (default), `"mean_cl_normal"` (a t interval at `level`), `"mean_sdl"`, `"median_hilow"`, `"mean"`, `"median"`, drawn as a point range (or `geom`: `"errorbar"`, `"crossbar"`, `"point"`, `"line"`, `"col"`, styled as that geom is) |
| <a id="gg-smooth"></a>`smooth(p, method, se, level, span, degree, k, n, fullrange, …)` | a smoother and its standard-error band: `"lm"` (a polynomial of `degree`), `"loess"` (local quadratic, `span` 0.75), `"gam"` (penalized cubic regression spline, smoothness by REML as ggplot asks of mgcv; `k` 10, or a third of the distinct x when fewer than 30, at least 4), `"auto"` (loess under 1,000 points, gam over) |
| <a id="gg-text"></a><a id="gg-label"></a>`text(p, label, size, hjust, vjust, nudge_x, nudge_y, check_overlap, fontface, …)` · `label(p, …)` | text at each point; text on a box. Without a colour, text on a filled tile, bar or rect beneath it (or a label's own fill) takes the dark ink or the light, whichever reads, in either appearance |
| <a id="gg-tile"></a><a id="gg-raster"></a><a id="gg-rect"></a>`tile(p, width, height, …)` · `raster(p, …)` · `rect(p, …)` | heatmap tiles; tiles that abut; rectangles from `xmin`… (an edge not mapped is the panel's) |
| <a id="gg-hline"></a><a id="gg-vline"></a><a id="gg-abline"></a>`hline(p, yintercept)` · `vline(p, xintercept)` · `abline(p, slope, intercept)` | reference lines (a number or a list); an abline is cut to its panel (a coord's limits, a fixed ratio) |
| <a id="gg-rug"></a><a id="gg-segment"></a>`rug(p, sides, length, …)` · `segment(p, …)` | ticks along the axes; segments to (`xend`, `yend`) |
| <a id="gg-hex"></a><a id="gg-bin2d"></a>`hex(p, bins, binwidth)` · `bin2d(p, bins, binwidth)` | 2-D bins filled by count |
| <a id="gg-ecdf"></a><a id="gg-qq"></a><a id="gg-qq_line"></a>`ecdf(p, …)` · `qq(p, mean, sd, …)` · `qq_line(p, …)` | the empirical cdf; a normal Q-Q plot of `sample` and its quartile line |
| <a id="gg-annotate"></a>`annotate(p, geom, x, y, xend, yend, xmin, xmax, ymin, ymax, label, …)` | one mark from constants: a note, a band, a line. A rect's edge left out is the panel's, as ggplot's `-Inf`/`Inf` are: `annotate(p, "rect", xmin: 3, xmax: 5)` is a band the panel's full height (an infinite value is its edge too) |

<a id="gg-position_stack"></a>Positions: a layer's `position` is a name or one of `position_stack(reverse)`,
<a id="gg-position_fill"></a><a id="gg-position_dodge2"></a>`position_fill(reverse)`, `position_dodge(width)`, `position_dodge2(width, padding)`,
<a id="gg-position_jitter"></a><a id="gg-position_nudge"></a>`position_jitter(width, height, seed)`, `position_nudge(x, y)`. A dodge's
`width` is the space the groups at an x spread over (by default the mark's
own); each mark keeps its own width shared among them, as ggplot dodges
(`errorbar(width: 0.2, position: gg.position_dodge(width: 0.6))`).

Scales (a later one for the same aesthetic replaces the earlier):

| Scale | Purpose |
|---|---|
| <a id="gg-scale_x_continuous"></a><a id="gg-scale_y_continuous"></a>`scale_x_continuous(p, name, breaks, labels, limits, expand, trans, prefix, suffix)` · `scale_y_continuous` | an axis: `labels` `"percent"`, `"comma"`, `"dollar"`, `"short"` (1.5k, 2M), `"scientific"`, `"plain"`, or a list; `breaks` a list or a count; `limits` `[lo, hi]` (either `()`); `trans` `"log10"`, `"sqrt"`, `"reverse"` |
| <a id="gg-scale_x_log10"></a><a id="gg-scale_y_log10"></a><a id="gg-scale_x_sqrt"></a><a id="gg-scale_y_sqrt"></a><a id="gg-scale_x_reverse"></a><a id="gg-scale_y_reverse"></a>`scale_x_log10` · `scale_y_log10` · `scale_x_sqrt` · `scale_y_sqrt` · `scale_x_reverse` · `scale_y_reverse` | a transformed axis (log10: breaks at powers of ten) |
| <a id="gg-scale_x_discrete"></a><a id="gg-scale_y_discrete"></a>`scale_x_discrete(p, name, limits, labels, breaks)` · `scale_y_discrete` | categories: `limits` their order, `labels` a list or a map |
| <a id="gg-scale_x_date"></a><a id="gg-scale_y_date"></a><a id="gg-scale_x_datetime"></a><a id="gg-scale_y_datetime"></a>`scale_x_date(p, name, date_breaks, date_labels, limits, breaks)` · `scale_y_date` · `scale_x_datetime` · `scale_y_datetime` | dates: `date_breaks` `"1 month"`, `"2 weeks"`, `"6 hours"`; `date_labels` strftime (`%Y %m %d %b %B %H %M %S %e %j %a %A`) |
| <a id="gg-scale_color_manual"></a><a id="gg-scale_fill_manual"></a>`scale_color_manual(p, values, …)` · `scale_fill_manual` | colours by hand: a list, or a map of level to colour |
| <a id="gg-scale_color_discrete"></a><a id="gg-scale_fill_discrete"></a>`scale_color_discrete(p, palette, …)` · `scale_fill_discrete` | categories from `"quiet"` (the default: ten hues tuned per appearance) or a viridis option |
| <a id="gg-scale_color_viridis_d"></a><a id="gg-scale_fill_viridis_d"></a><a id="gg-scale_color_viridis_c"></a><a id="gg-scale_fill_viridis_c"></a>`scale_color_viridis_d(p, option, begin, end, direction, …)` · `scale_fill_viridis_d` · `scale_color_viridis_c` · `scale_fill_viridis_c` | the viridis family: `option` viridis, magma, inferno, plasma, cividis, mako, rocket |
| <a id="gg-scale_color_gradient"></a><a id="gg-scale_fill_gradient"></a><a id="gg-scale_color_gradientn"></a><a id="gg-scale_fill_gradientn"></a>`scale_color_gradient(p, low, high, …)` · `scale_fill_gradient` · `scale_color_gradientn(p, colors)` · `scale_fill_gradientn` | sequential colours |
| <a id="gg-scale_color_gradient2"></a><a id="gg-scale_fill_gradient2"></a>`scale_color_gradient2(p, low, mid, high, midpoint, …)` · `scale_fill_gradient2` | diverging colours centred on `midpoint` (0) |
| <a id="gg-scale_color_grey"></a><a id="gg-scale_fill_grey"></a><a id="gg-scale_color_identity"></a><a id="gg-scale_fill_identity"></a>`scale_color_grey(p, start, end)` · `scale_fill_grey` · `scale_color_identity(p)` · `scale_fill_identity` | greys; the column's values as the colours |
| <a id="gg-scale_size"></a><a id="gg-scale_alpha"></a><a id="gg-scale_shape"></a><a id="gg-scale_linetype"></a>`scale_size(p, range, …)` · `scale_alpha(p, range, …)` · `scale_shape(p, values, …)` · `scale_linetype(p, values, …)` | sizes by area, opacities, glyphs (circle, triangle, square, diamond, open ones, plus, cross), dashes |
| <a id="gg-scale_linewidth"></a>`scale_linewidth(p, range, name, breaks, labels, limits, trans, guide)` | line widths for a `linewidth` mapping: `range` [thinnest, thickest] in linewidth units (default [0.25, 2]) |

Every colour scale takes `name`, `labels`, `limits`, `breaks` and
`guide: "none"`. Legends merge: aesthetics mapped to one variable under
one title (colour and shape, say) share a legend; a continuous colour is a
colour bar.

| Layout | Purpose |
|---|---|
| <a id="gg-facet_wrap"></a>`facet_wrap(p, facets, ncol, nrow, scales)` | a panel per value of a column (or a list of them); `scales` `"fixed"`, `"free"`, `"free_x"`, `"free_y"` (a free scale's panels each bin a histogram, and grid a density, over their own range) |
| <a id="gg-facet_grid"></a>`facet_grid(p, rows, cols, scales)` | a grid of panels, rows by columns |
| <a id="gg-coord_flip"></a><a id="gg-coord_fixed"></a><a id="gg-coord_cartesian"></a>`coord_flip(p, xlim, ylim)` · `coord_fixed(p, ratio)` · `coord_cartesian(p, xlim, ylim)` | the axes swapped; a fixed aspect; a zoom that drops no data |
| <a id="gg-labs"></a><a id="gg-ggtitle"></a><a id="gg-xlab"></a><a id="gg-ylab"></a>`labs(p, title, subtitle, caption, x, y, color, fill, size, shape, alpha, linetype, linewidth)` · `ggtitle(p, title, subtitle)` · `xlab(p, title)` · `ylab(p, title)` | titles (`""` hides an axis's) |
| <a id="gg-theme"></a>`theme(p, name, appearance, base_size, legend_position, width, height, grid, font, paper, ink, id)` | the look: `"minimal"` (the default — hairline grid, no ticks, one type scale), `"classic"`, `"bw"`, `"gray"`, `"linedraw"`, `"void"`; `appearance` `"light"`, `"dark"`, `"contrast"` (else the host's: a notebook's follows its editor's); `paper` the background and `ink` every word and line, as CSS colours (`"transparent"` and `"currentColor"` take the page's); `id` the prefix of the SVG's ids |

The vertical axis's title reads across, over its labels; a plot is 720
pixels wide and as tall as its panels need unless the theme says.

Every id an SVG names (a panel's clip path) starts with one prefix:
the theme's `id`, else `gg` and a hash of the SVG's content. Two
different plots on one page, or one plot's light and dark appearances,
never share an id, and the same plot always writes the same ids; the
same plot drawn twice on a page takes an `id` each. Its description is
the `<metadata class="olang-chart">` after the opening tag.

