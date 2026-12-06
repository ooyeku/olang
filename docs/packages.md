# Packages and dependencies

Part of [the olang book](README.md) · [A tour of olang](tour.md) ·
[Language reference](language.md) · [Standard library reference](stdlib.md)

Once a program grows past one file, or starts using code someone else
wrote, it becomes a package. In olang a package is simply a folder of
`.ol` files with an `olang.toml` file describing it. There is no build
step and nothing compiled to ship around. Dependencies arrive as source
code and are found by the same `use` statement as your own modules, so
using a library feels exactly like using code from your own project.

Projects are managed by `otc`, the companion to `olang`. The split is
simple: `olang` works on files (running, testing, formatting, checking;
see [Command-line tooling](tooling.md)), and `otc` works on projects.
It is local-first. Your own libraries live on your own machine and are
used by name, and git or a registry come into it only for a dependency
that lives somewhere else.

This chapter covers starting a project, the manifest, dependencies and
the library shelf, the home folder and toolchains, benchmarks, the
lockfile, capabilities, and the self-describing binaries `olang build`
writes.

## Table of contents

- [Starting a package](#starting-a-package)
- [The manifest](#the-manifest)
- [Commands](#commands)
  - [Which copy a dependency gets, and why](#which-copy-a-dependency-gets-and-why)
  - [Libraries from GitHub](#libraries-from-github)
  - [Outdated and upgrade](#outdated-and-upgrade)
  - [otc as data](#otc-as-data)
- [The library shelf](#the-library-shelf)
  - [The starter libraries](#the-starter-libraries)
  - [Pinning and drift](#pinning-and-drift)
- [The home directory](#the-home-directory)
- [Updating and toolchains](#updating-and-toolchains)
- [Benchmarks](#benchmarks)
- [In the REPL](#in-the-repl)
- [The lockfile](#the-lockfile)
- [Version resolution (MVS)](#version-resolution-mvs)
- [The registry](#the-registry)
- [Trust model](#trust-model)
- [Capabilities](#capabilities)
- [The transparent binary](#the-transparent-binary)

## Starting a package

`otc new` scaffolds a project — an application by default, a library with
`--lib`, a full-stack web app with `--web`:

```bash
otc new myapp             # application: olang.toml + src/main.ol
otc new geometry --lib    # library: olang.toml + index.ol + lib/
otc new dashboard --web   # web app: JSON API + sqlite + wasm frontend
```

The `--web` shape is one process serving a SQLite-backed JSON API, the
page, and the frontend's own olang source, which the browser runs
against the DOM through the wasm runtime — built on [the web
SDK](web-sdk.md), so it is three files: `main.ol` (migrations, rpc
routes, `serve` with the server-rendered first paint), `lib/pages.ol`
(the view, rendered by the server into the shell and by the browser on
every change), and `client.ol` (`mount`, `action`, `call`). The
manifest depends on the shelf's `web` and `validate`; `otc install`
resolves them. `--web-bare` writes the same application on the raw
stdlib, with the router, static routes, escaping and schema written by
hand, for studying what the SDK provides. Its README covers the one
artifact the scaffold cannot write from source: the wasm runtime, which
the scaffold copies in when it can find one (`OLANG_WASM`, or beside
`otc`); the API works without it.

A name may be hyphenated (`otc new date-range-query --lib`): the
directory keeps it, and the package is imported by the identifier form
(`use date_range_query`), which the manifest records and the usage hint
prints. Outside a git repository the scaffold ends with a one-line
reminder to `git init`.

All shapes come with a README, a `.gitignore`, and a working `test`
block, and the generated source is parse-checked before it is written.
The difference is the entry point. An application's life is
`olang src/main.ol`; a library's public API lives in `index.ol`, over
implementation modules in `lib/`:

```text
geometry/
  olang.toml
  index.ol        the public API — what `use geometry` finds
  lib/area.ol     implementation
```

`index.ol` has to sit at the package root, because that is where the
resolver looks. Keeping it to imports and re-exports means the package's
whole surface reads in one screen:

```olang no-run
// geometry/index.ol
use lib.area { area }

share fn rectangle(w, h) = area(w, h)
share let ORIGIN = (0, 0)
```

```olang no-run
// geometry/lib/area.ol — `share` here makes a name visible to the rest
// of the package; only what index.ol re-exports is public.
share fn area(w, h) = w * h

fn helper(x) = x + 1        // private even within the package

test "area works" {
    assert_eq(area(3, 4), 12)
}
```

Nothing forces the split: a one-file library that `share`s directly from
`index.ol` is a valid package too.

That is all a consumable library is: an `olang.toml` (so the resolver can
find the package and name it) plus a root module with `share`d bindings.

The root module is the package's boundary. From outside the package,
`use geometry` resolves and `use geometry.lib.area` does not: a module
below the root is internal to its package, `share` or no `share`, and a
`use` of one from another package is refused, at run time and by
`olang check`, with the fix in the message. Inside the package every
module stays reachable, by a relative path (`use lib.area`) or by the
package's own name (`use geometry.lib.area`, as its tests do).

A package that means a second module to be public says so in its
manifest, by dotted path relative to the package:

```toml
[package]
name = "geometry"
version = "0.1.0"
public = ["shapes.circle", "testing.*"]   # testing.* is every module below testing
```

Then `use geometry.shapes.circle` resolves from anywhere. Everything not
listed stays internal, so a library can rearrange its `lib/` without
breaking anyone.

`olang doc` given the package's root documents exactly this surface,
and a `/// @stable` or `/// @experimental` line in an item's doc says
what it promises; `olang check --against <version>` reports each
`@stable` item a later version removed or changed ([`olang
doc`](tooling.md#olang-doc), [Stable items across
versions](tooling.md#stable-items-across-versions)).

## The manifest

```toml
[package]
name = "app"
version = "0.1.0"        # strict semver: three components
description = "..."      # optional, as are authors and license

[dependencies]
geometry = { path = "../geometry" }                        # local directory
httplib  = { git = "https://github.com/u/httplib", tag = "v1.2.0" }
json     = "^1.0"                                          # registry version
```

**The olang it is written for.** `olang = "1.0"` under `[package]` names
the oldest olang the package runs on, as Cargo's `rust-version` names the
oldest Rust: `"1"` and `"1.0"` are 1.0.0 or newer (every 1.x satisfies
them), `"1.2.1"` that release or newer. It is a version of one to three
numbers and nothing else; `olang check` reports any other value. An olang older than the pin still runs the
project, and says so on standard error first. `otc
install` resolves it to the newest installed toolchain that satisfies it
(see [Updating and toolchains](#updating-and-toolchains)) and records that
version in `olang.lock`; `otc toolchain which` prints the binary a
project's pin resolves to. A pin nothing installed satisfies is said, with
the command that installs one (`otc toolchain install 1.0.0`), which is
never run for you. An editor runs the project's children with the pinned
toolchain when it is installed.

A path dependency's own path dependencies are followed, at any depth,
each resolved against the manifest that names it: an application that
names `ui = { path = "../ui" }` gets the `layout` dependency that `ui`
names in its own manifest, without naming it too. A name the application (or a nearer
package) already maps keeps that mapping.

Git dependencies take one of `tag`, `rev`, `branch` — or none, meaning the
default branch's head. Registry requirements accept the usual semver
operator syntax (`^1.0`, `>=1.2, <2.0`, an exact `1.4.0`).

Then use a dependency like any module — a `use` whose first segment is a
dependency name resolves inside that package:

```olang no-run
use geometry { area, ORIGIN }
println(to_string(area(5, 5)))
```

### Other sections

| Section | Holds | Described in |
|---|---|---|
| `[package] lock` | `"auto"` or `"never"`: whether incidental runs may write `olang.lock` | [The lockfile](#the-lockfile) |
| `[package] assets` | files and folders a built application carries | [`olang build`](tooling.md#olang-build) |
| `[package] public` | modules besides the root that other packages may `use` | [Starting a package](#starting-a-package) |
| `[capabilities]` | what the package's code may touch, and each dependency's attenuation | [Capabilities](#capabilities) |
| `[check] rules` | rules files (`rules = ["tools/rules.ol"]`, relative to the project root) that `olang check` runs with no `--rules` | [Project rules](tooling.md#project-rules) |
| `[check] promote` | advisory classes `olang check` treats as errors | [Promoting advisories](tooling.md#promoting-advisories) |
| `[check] native` | functions pinned to native code | [What the tier refuses](tooling.md#what-the-tier-refuses) |

```toml
[check]
rules = ["tools/rules.ol"]
promote = ["exhaustiveness", "shape"]
```

`olang check` and `olang doctor` warn about a key or section they do
not read (a near miss such as `[dependancies]`), and leave other tools'
sections alone.

### How `use` finds a package

Dependency names win over local files, so `use geometry` always means the
package, never a sibling `geometry.ol`. Within the dependency's
directory, a bare `use geometry` resolves the root module — the first of
`index.ol`, `mod.ol`, `geometry.ol`, `src/index.ol` that exists — and a
dotted path like `use geometry.shapes.circle` resolves below it
(`shapes/circle.ol`, or `shapes/circle/index.ol`, `shapes/circle/mod.ol`,
`src/shapes/circle.ol`) when the `use` is inside the package or the
package lists `shapes.circle` under `[package] public`. A package can
also `use` itself by name, which is what lets its own tests import any
of its modules.

## Commands

otc keeps three things, with the same verbs for each: the olang versions
on this machine (`otc use`, `otc toolchain …`), the shelf of libraries
(`otc shelf …`), and each project's dependencies (`otc add`, `list`,
`upgrade`, …). `list` shows what is here, `add` puts something here,
`use` makes it what runs, `outdated` and `upgrade` move it forward,
`remove` and `prune` take it away.

```bash
otc status                   # what olang runs here and why, this project, the shelf, what to do next
otc                          # the same

otc new NAME --lib            # scaffold a project (--web: a web app)
otc add ../my-lib            # a dependency by folder
otc add geometry             # a library on your shelf, or in the registry
otc add geometry@1.2         # a version of one
otc add ooyeku/geometry      # a library from GitHub: its newest release
otc add ooyeku/geometry@v1.2.0   # a tag (@main a branch, @9b03e7d a commit)
otc remove geometry          # drop a dependency (the shelf keeps its copies)
otc list                     # each dependency, the copy it got, and which rule chose it
otc install                  # resolve and write olang.lock
otc install --frozen         # fail if resolution would rewrite the lock (CI)
otc install --update         # re-resolve everything, rewrite the lock
otc outdated                 # what each has, the newest allowed, the newest there is
otc upgrade --dry-run        # what upgrade would change
otc upgrade                  # move the lock to the newest allowed
otc upgrade geometry --major # past the requirement: edits olang.toml too
otc search [words]           # what the registry holds
otc publish                  # write this library's release into the registry's index
otc withdraw NAME@VERSION    # mark a published release as not to be chosen
otc bench                    # the project benchmark harness (below)
```

Every command takes `--format json` and every change `--dry-run` (see
[otc as data](#otc-as-data)). Every failure ends with a `next:` line
naming the command that fixes it or shows more:

```text
error: 'geometry' is not on your shelf (on your shelf: markdown, textkit, validate)
next: otc shelf add <folder> (or otc add <owner>/geometry from GitHub)
```

Every command finds the project root by walking up to the nearest
`olang.toml`, and `otc add` in a directory with none **creates one**:
there is no separate init step. `add` takes one argument and says which
of three readings it took: anything that exists as a folder here (or
starts with `.` or `/`) is a **folder**, recorded relative to the
project root; `owner/repo` (or `https://github.com/owner/repo`) is a
**GitHub repository**; a bare name is a library on your **shelf**,
`name@1.2` a version of it. A name the shelf does not have, or a
version it holds none of, is asked of [the registry](#the-registry) when
one is configured. It shows the capabilities the library asks
for before adding it, and nothing of the library runs. The dependency is
validated at `add` time and resolution runs immediately, so the lockfile
is never left behind the manifest, and changing an existing
dependency's source requires `--force`. A folder must hold an
`olang.toml` or a root module (`index.ol`, `mod.ol`, `<name>.ol` or
`src/index.ol`), the same test `olang doctor` makes. A failed `add`
changes nothing: the `olang.toml` it would have started in a fresh
directory is written only once the dependency checks out, and one it
edited is put back if resolution fails.

A dependency in a git repository that is not on GitHub is written into
`olang.toml` directly (`{ git = "URL", tag = "v1.0" }`), and `otc
install` resolves it with the same lockfile discipline.

You rarely need `otc install` day to day: **running a file inside a
package resolves dependencies automatically**. `olang main.ol` reads
`olang.toml`, installs (replaying the lockfile — see below), and runs.

### Which copy a dependency gets, and why

A library on the shelf can be held in several versions at once, and the
rule for which one a project gets fits in three lines:

1. **locked** — what the project's `olang.lock` pins, while the manifest
   still asks for the same thing;
2. **asked** — what the manifest asks for: a version (`geometry =
   "1.2"`, `{ shelf = "geometry", version = "^1" }`), or for a GitHub
   library a version, tag, branch or commit (`{ github =
   "ooyeku/geometry", tag = "v1.2.0" }`); the newest held copy that
   matches, fetched from GitHub when none is held;
3. with nothing asked: this machine's **default** (`otc shelf use
   geometry@1.2.0`), else the **local** folder when one is registered
   (your working copy is the most up to date), else the newest **remote**
   copy held.

`otc list` prints the rule beside each dependency:

```text
app 0.1.0
├── geometry 1.2.0 /Users/me/.olang/shelf/geometry/1.2.0 (asked: olang.toml asks for ooyeku/geometry ^1.2.0)
└── textkit 1.0.0-rc.8 /Users/me/.olang/shelf/textkit/1.0.0-rc.8 (remote: the newest copy the shelf holds)
```

A version you write is a prefix: `"1.1"` is any 1.1.x, `"1"` any 1.x,
`"1.1.0"` exactly that. With an operator (`^1.1`, `~1.1.2`, `>=1.0`,
`=1.1.0`) it is a semver requirement; `otc add owner/repo` writes
`^<version>`. A version asked of a GitHub library picks among that
repository's copies; one asked of a plain shelf name counts the local
folder too. Two projects on two versions never disturb each other, since
each lock names its own copy. One project needing two versions of one
name is refused, naming both requirers: one project uses one version of a
name.

### Libraries from GitHub

`otc add owner/repo` (and `otc shelf add owner/repo`, which shelves it
without adding it to a project) fetches with your own `git`, so a
private repository works through your git credentials and otc stores
none. With no `@`, it takes the newest release tag (a tag that reads as a
version, a stable one before a prerelease), else the default branch's
head. What is fetched is checked before anything is kept: the
repository must be an olang project, holding an `olang.toml` with a
`[package]` or an `index.ol`; anything else is refused in one line:

```text
error: ooyeku/notes was refused: it is not an olang library: it has no olang.toml with a [package] and no index.ol; nothing was kept
next: otc new <name> --lib (an olang library has an olang.toml with [package])
```

The copy goes onto the shelf, read-only, with its commit and a checksum
of its sources, and the lockfile records the same commit, checksum and
repository, so another machine fetches exactly that commit. An install
from the lockfile needs no network when the shelf holds the commit. A
tag that later names another commit is noticed when it is next fetched
(`otc shelf add`, `otc shelf upgrade`, `otc upgrade`) and refused until
accepted:

```bash
otc shelf add ooyeku/geometry@v1.2.0 --accept-moved
```

### Outdated and upgrade

`otc outdated` lists each shelf or GitHub dependency: what it has, the
newest its requirement allows, and the newest there is (it reads GitHub
for GitHub libraries; `--offline` uses only what the shelf holds). A
dependency pinned to a folder at a commit shows the commits since.

`otc upgrade [name…]` moves the lock to the newest each requirement
allows. It prints each change first — from and to, the tag, the
library's description — and any capability the new version asks for
that the old did not; a new capability is not taken without `--yes`.
`--dry-run` shows the change and writes nothing; `--major` goes past the
requirement and writes the new one into `olang.toml`. A failed upgrade
leaves `olang.toml` and `olang.lock` as they were. The shelf keeps the
old copy, so other projects on it are untouched.

### otc as data

`--format json` answers with one JSON object on stdout (words for a
person go to stderr), always `#{ format: 1, kind, … }`:

| Command | `kind` | Holds |
|---|---|---|
| `otc status` | `status` | `olang` (what runs, the default, a shadowing line and its fix), `project` (root, pin, version, dependencies), `shelf` (file, libraries, size), `next` (at most three commands) |
| `otc toolchain list` | `toolchains` | `default`, `active`, `shadowed`, `fix`, `project`, `toolchains` (each `#{ version, olang, real, kind, folder, active, default, on_path, linked }`), and with `--available`: `available` (each `#{ version, date, prerelease, installed, default, active, newer }`), `available_age_s`, `available_note` |
| `otc list` | `deps` | `package`, `version`, `root`, `olang`, `dependencies` (each `#{ name, source, spec, version, dir, rev, rule, dependencies, problem }`) |
| `otc shelf list` | `shelf` | `shelf`, `home`, `size`, `libraries` (each `#{ name, gives, default, local, copies }`, a copy `#{ version, source, from, ref, commit, checksum, dir, fetched, size, present, users }`) |
| `otc shelf info NAME` | `library` | one library as in `shelf`, with `capabilities` and `doc` |
| `otc outdated`, `otc shelf outdated` | `outdated` | `scope` (`project` or `shelf`), one row per dependency or library |
| any change | `change` | `command`, `dry_run`, `changes` (each `#{ action, what, detail }`), `now` (what is in use after) |
| any failure | `error` | `command`, `error`, `next` (exit code 1) |

## The library shelf

Most of us end up with a few bits of code we reuse everywhere: a date
helper, a formatting module, a small client for some service. The shelf
is olang's place for those, and for the libraries you take from GitHub.
It is your catalog of libraries on this machine, kept by name, so any
project can say "I use `geometry`" without recording where on your disk
`geometry` lives. A shelvable library is a directory with an `index.ol`
(the entry point `use` resolves) or an `olang.toml` naming it; `otc new
<name> --lib` scaffolds that shape.

A name on the shelf holds at most one **local folder** — your working
copy, referenced where it is and never copied — and any number of
**copies**: read-only trees the shelf owns, one per version, each
recording where it came from (GitHub with its tag and commit, a folder at
a commit, or a starter library shipped with olang) and a checksum.

```bash
otc shelf add ~/code/geometry              # a local folder, under its package name
otc shelf add . --name geo                 # the current directory, under a chosen name
otc shelf add ~/code/sdk --rev 4f2a91c     # the library as it stands at that commit (a copy)
otc shelf add ooyeku/geometry@v1.1.0       # a copy from GitHub
otc shelf list                             # every library: versions, sources, sizes, users
otc shelf list geometry                    # one library, with every project using each version
otc shelf info geometry                    # versions, users, the capabilities it asks for, its docs
otc shelf use geometry@1.1.0               # this machine's default for a bare `geometry`
otc shelf use geometry                     # back to the rule: the local folder, else the newest
otc shelf outdated                         # newer releases of GitHub libraries
otc shelf upgrade                          # fetch them; older copies stay until pruned
otc shelf remove geometry@1.1.0            # one version (says what uses it first)
otc shelf remove geometry --yes            # the whole library, although projects use it
otc shelf prune                            # what nothing uses, and how much (removes nothing)
otc shelf prune --yes                      # remove it
otc shelf restore textkit                  # put a starter back (or refresh it)
```

Then, from any project:

```bash
otc add geometry       # the manifest gains geometry = { shelf = "geometry" }
```

The manifest records only the name, so `olang.toml` stays free of
machine-specific paths and means the same thing on every machine that
has a `geometry` on its shelf. The lockfile pins what the name resolved
to — the copy's commit and a checksum of its contents — so a library that
moves or disappears is noticed at the next install (see
[Pinning and drift](#pinning-and-drift)).

`otc shelf list` explains every folder under `~/.olang/shelf`:

```text
geometry  gives the local folder (local)
  local  1.3.0      /Users/me/code/geometry  (referenced, not copied) · 1 user
  copy   1.1.0      github ooyeku/geometry v1.1.0 @0c4e9f2a  4.1 KB · 1 user
  copy   1.2.0      github ooyeku/geometry v1.2.0 @9b03e7d5  4.3 KB · unused
textkit  gives 1.0.0-rc.8 (remote)
  copy   1.0.0-rc.8 starter  18.2 KB · 2 users
```

What uses a copy is known from the projects otc has installed for (a
small index in `~/.olang/state/projects.json`, which `otc install`, `add`,
`remove` and `upgrade` keep; a project gone from disk drops out) and from
the locks of the libraries the shelf holds. A local folder that has gone
is marked with the three ways out: `otc shelf add <its new place>`,
`otc shelf remove <name>@local`, or `otc shelf restore <name>` for a
starter.

Removing never deletes a local folder, only forgets it. Removing a copy
that known projects use names them first and needs `--yes`; they keep
their lockfile pin, and their next install says what is missing.
`otc shelf prune` removes the copies no known project's lock names and
that are not what their name gives a new project; without `--yes` it
says what and how much, and `otc clean --shelf` (or `--all`) does the
same as `prune --yes`. `otc doctor` checks the shelf: a copy changed
since it was fetched, a folder recorded nowhere, an entry pointing
nowhere.

| Path or variable | Holds |
|---|---|
| `~/.olang/shelf.toml` | the shelf's index. Its first line, `version = 2`, is the format version; every installed toolchain shares the file, and one that finds a newer version refuses it by name rather than rewriting it. A library with only a local folder is one line, `greeter = "/path"`. |
| `~/.olang/shelf/<name>/<version>/` | the copies (a second commit of one version is `<name>/<commit>/`) |
| `OLANG_SHELF` | the shelf file's location (the copies go in `shelf/` beside it) |
| `OLANG_HOME` | the whole `~/.olang` root, the shelf included ([the home directory](#the-home-directory)) |
| `OLANG_GITHUB`, `OLANG_GITHUB_API` | where GitHub is (default `https://github.com`, `https://api.github.com`); the test suite points them at a local fake |

A shelf is seeded with the starter libraries once, when its file is
first created. Starters removed on purpose are not reseeded.

### The starter libraries

Three libraries ship with every shelf, so a new installation can `otc
add textkit` at once. Each is pure olang, with no capabilities and no
effects, documented with `///` comments and tested by its own `test`
blocks. Their sources are compiled into the binary, so seeding works
offline, and the materialized copies are versioned with the toolchain
that wrote them.

#### textkit — text layout and humane formatting

| Function | Does |
|---|---|
| `rpad(s, w)` / `lpad(s, w)` | pad right/left with spaces to width `w`; longer strings pass through |
| `center(s, w)` | center in width `w`, extra space to the right |
| `rule(w)` | a horizontal rule of `w` box-drawing dashes |
| `wrap(text, width)` | greedy word wrap, returned as a list of lines |
| `columns(rows, gap)` | align rows of cells into columns, `gap` spaces apart |
| `table(headers, rows)` | a finished table: headers, rule, aligned body |
| `money(cents)` | integer cents as currency: exact, comma-grouped, negative-safe |
| `human_bytes(n)` | a byte count at a readable scale: `"1.5 KB"` |
| `human_duration(ms)` | milliseconds as people say it: `"3.2s"`, `"5m 07s"` |
| `slugify(s)` | a URL- and filename-safe slug: `"hello-world"` |

```olang no-run
use textkit { money, table, human_duration }

println(money(123456789))     // $1,234,567.89
println(money(-150))          // -$1.50
println(table(["op", "time"],
    [["parse", human_duration(3200)], ["run", human_duration(412)]]))
// op     time
// ────────────
// parse  3.2s
// run    412ms
```

Amounts kept in integer cents stay exact; `money` is the display edge.

#### validate — declarative checks for map-shaped input

Data from a form, a JSON body, a CSV row or a config file is a map of
unknowns. `validate.check` holds it against a rule list and reports
every problem, each naming its field.

| Function | Does |
|---|---|
| `check(m, rules)` | `Ok(m)`, or `Err(problems)`: one `"field: problem"` string per failure |
| `ok(m, rules)` | the verdict alone, as a Bool |

A rule is `[field, kind]` or `[field, kind, opts]`. Kinds: `"str"`,
`"int"`, `"float"`, `"num"`, `"bool"`, `"list"`, `"map"`, `"any"`, and
`"date"` (an ISO day the value must parse as). Options: `required: false`
(absent is fine; present still checks), `min`/`max` (numeric bounds,
length bounds for strings and lists, ISO days for a date), `one_of` (an
allowed-values list), `pattern` (a regex the whole string must match),
and `where` (a function of the value answering a `Result`, whose `Err`
message becomes the field's problem). The input is a map or a parsed
JSON object.

```olang no-run
use validate { check, ok }

let rules = [
    ["date",   "str", { pattern: "^[0-9]{4}-[0-9]{2}-[0-9]{2}$" }],
    ["amount", "int", { min: 1 }],
    ["kind",   "str", { one_of: ["expense", "income"] }],
    ["note",   "str", { required: false, max: 200 }],
]

match check({ date: "2026-8-25", amount: 0, kind: "loan" }, rules) {
    Ok(row) => println("valid"),
    Err(problems) => for p in problems { println(p) }
}
// date: does not match ^[0-9]{4}-[0-9]{2}-[0-9]{2}$
// amount: below minimum 1
// kind: must be one of ["expense", "income"]

let even = [["n", "int", { where: (v) => if v % 2 == 0 => Ok(v) else => Err("must be even") }]]
println(show(check({ n: 3 }, even)))   // Err(["n: must be even"])
```

#### markdown — a Markdown renderer

`markdown.to_html(text)` turns a Markdown document into HTML: headings,
paragraphs, `` `code` `` spans and fenced blocks, **strong**,
*emphasis*, links, bulleted and numbered lists, block quotes and
horizontal rules. Inline markers nest; an unmatched marker is literal
text; everything else is escaped, so untrusted input renders as text
rather than markup. GitHub-style task lists render as disabled
checkboxes (`<li class="task">`, `class="task done"` for `[x]`), in
source order, so a click in the page maps back to the n-th task line.

| Function | Does |
|---|---|
| `to_html(md)` | a whole Markdown document, as HTML |
| `render_inline(s)` | one line's inline spans, for a caller with its own block structure |
| `escape(s)` | HTML-escape text: `&`, `<`, `>` become entities |

```olang no-run
use markdown { to_html }

println(to_html("# Notes\n\nShip the **shelf** first."))
// <h1>Notes</h1>
// <p>Ship the <strong>shelf</strong> first.</p>
```

#### Documentation in the REPL

Shelved libraries are olang source, so their `///` comments answer
`:help` in the REPL once a library is imported, and `olang doc` renders
them as an API page:

```text
olang> use textkit { money }
olang> :help money

═══ money ═══

  share fn money(cents)

  Integer cents as currency, negative-safe and comma-grouped:
  `money(123456789)` is "$1,234,567.89", `money(-150)` is "-$1.50".
  Keeping amounts in cents end to end is what makes them exact.
```

### Pinning and drift

`otc add` and `otc install` write `olang.lock` with the directory the
shelf resolved and a checksum of its contents. From there:

- **A moved or deleted library** fails the next install, naming the
  library and the path that stopped existing.
- **An edited library** is normal development: the change is reported
  at install, never treated as tampering, and the lock re-pins.
- **`otc install --frozen`** replays the lockfile exactly and fails on
  any drift.
- **A version asked for keeps its copy.** A dependency that asks for a
  version, tag, branch or commit keeps the copy its lock pins, whatever
  the shelf gains, until `otc upgrade` moves it or the manifest asks for
  something else. A bare name follows the shelf: the next `otc install`
  re-pins it to what the name gives now, and says so.
- **A library shelved at a commit** does not follow its checkout. `otc
  shelf add <path> --rev <commit>` writes the repository's tree at that
  commit into a copy the shelf owns (`shelf/<name>/<version>/`),
  registers the name there, and records the full commit id and the
  repository it came from. The lock of every project that depends on
  the name then carries `rev`, and the lock is the source of truth: a
  run, `olang test`, `olang check`, the language server and the REPL use
  that commit's snapshot whatever commit the shelf holds the name at
  now. The shelf keeps every copy it made; one that is
  gone is made again from the repository at that commit. The snapshot's
  checksum is verified as a fetched dependency's is, and a mismatch is
  refused. A commit this machine cannot produce fails, naming the
  library, the locked commit, the shelf's commit and the fix:

  ```text
  the lock pins shelf library 'sdk' at 4f2a91c03e1b, which this machine
  does not hold (no copy of that commit, and the shelf knows no
  repository to make it from); the shelf gives it at 9b03e7d5a210.
  Run `otc install` to move the lock to the shelf's pin, or shelve that
  commit: `otc shelf add <path> --rev 4f2a91c03e1b`
  ```

  Registering the name's folder without `--rev` makes the name follow the folder again (the copy stays, for the locks that pin it). Two machines
  resolve the same library this way from checkouts each keeps moving.
- **A dependency's own lock pins its shelf libraries.** A library that
  depends on another by shelf name, and ships an `olang.lock` pinning
  it, gets the commit its lock names in every project that uses it,
  resolved and verified the same way. The project's lock pins the
  library, and the library's lock pins the rest.
- **Re-shelving is picked up by `otc install`.** After `otc shelf add
  <path> --rev <new-sha>`, or `otc shelf add <path>` to follow the
  directory again, the next `otc install` reports the move (`shelf
  library 'sdk' moved: the lock had it at 4f2a91c…, the shelf has it at
  9b03e7d… — re-pinning`) and re-resolves that entry; `--frozen` refuses
  the drift. Until then the project runs the commit its lock pins, and
  `otc doctor`, run in the project, says so as a note, not a problem
  (`note: olang.lock has shelf library 'sdk' at 4f2a91c03e1b, the shelf
  has it at 9b03e7d5a210; its snapshot is here and is what runs`). A
  library that follows its directory has no directory in the lock, so
  re-registering it at another path needs no re-pin.

A lockfile pin on a starter behaves like any other: after `otc shelf
restore`, the next `otc install` in each project re-pins it, visibly.

## The home directory

Everything the toolchain writes under the user's home lives in
`~/.olang`, whose layout is part of the stability promise:

```text
~/.olang/
  bin/              shims pointing at the default olang
  toolchains/       <version>/bin/{olang, otc} — the installed releases
  toolchains.toml   the default, the one before it, linked local builds
  shelf.toml        the shelf's index
  shelf/            <name>/<version>/ — the shelf's copies of libraries
  cache/            git mirrors and checkouts, the releases list (prunable)
  state/            warm hints, REPL history, known projects (regenerable)
```

`OLANG_HOME` relocates the whole tree (tests use this). Three commands
manage it:

- **`otc doctor`** audits an installation: every `olang`/`otc` on
  PATH with its version and origin (cargo, Homebrew, olang-home) and
  which copy wins; version agreement between `olang` and `otc`; files
  and directories the layout does not hold; the shelf (copies changed
  since they were fetched, folders recorded nowhere, entries pointing
  nowhere); a project lock (the one the working directory is in) behind
  the shelf, as a note; and the sizes of the prunable parts. The default
  run is read-only; `otc doctor --fix` applies the safe repairs (stray
  files removed, the REPL history moved into `state/`, an old layout
  moved to this one) and never touches installations owned by other
  package managers.
- **`otc clean`** reclaims the prunable parts: the dependency cache by
  default, `--state` for regenerable runtime state, `--shelf` for the
  shelf's copies nothing uses, `--all` for all three. Sizes are reported
  as they are reclaimed; `--dry-run` only says them. The toolchains are
  never clean's business (`otc toolchain prune`).
- **`otc use`** and **`otc update`** install releases. See the next
  section.

**From an older layout.** A home written by olang 1.0.x keeps shelf
snapshots in `shelf/pins/<name>-<sha>/`, starters in `shelf/<name>/`,
and linked builds as toolchain folders holding a symlink. 1.1 reads that
shelf as it is, so one home serves 1.0.x and 1.1: a pinned library gives
its snapshot, and a lock's commit is found among the snapshots. The file
stays in 1.0's format until 1.1 changes the shelf (`otc shelf add`, or a
copy fetched for a lock); from then on it is format 2, which 1.0.x does
not read. `otc doctor` reports the old layout and `otc doctor --fix`
moves it: each snapshot and starter becomes a copy
`shelf/<name>/<version>/`, the shelf file becomes format 2, and each
linked folder becomes a linked build named by its checkout's branch.
Locks that pinned a snapshot keep working: its commit is found among
the copies.

## Updating and toolchains

One command switches olang:

```bash
otc use 1.0.0-rc.8          # install it if needed (verified), make it the default
otc use rc                  # the newest prerelease; stable the newest stable, latest the newest
otc use 0.88                # the newest 0.88.x: installed ones answer at once, with no network
otc use main                # a linked local build, by name
otc use -                   # the one before
otc use 0.88 --project      # pin this project instead: [package] olang and olang.lock
otc update                  # otc use latest
otc update --check          # only say what the newest is
```

`otc use` ends by saying what `olang --version` now answers, and from
where. When something else on PATH runs ahead of the shims (a cargo or
Homebrew install), it says so and how to fix it:

```text
installed olang 1.0.0-rc.8: downloaded from GitHub, checksum verified
switched to olang 1.0.0-rc.8: the shims in ~/.olang/bin point at it
`olang --version` now answers olang 1.0.0-rc.8 (/Users/me/.olang/bin/olang)
```

A version argument is an exact version, a series (`1.0` is 1.0.x and
its prereleases, `1` every 1.x: the newest installed match, else the
newest release), `latest` (the newest release), `stable` (the newest
non-prerelease), `rc` (the newest prerelease), a linked build's name, or
`-`. An installed match is used without the network; anything else reads
the list of releases.

Everything else about versions is under `otc toolchain`:

```bash
otc toolchain list                    # every olang here, which one runs and why (also: otc toolchain)
otc toolchain list --available        # and every release on GitHub, newest first
otc toolchain list --available --stable   # without prereleases
otc toolchain list --available --offline  # the releases as last fetched, no network
otc toolchain add 0.88.0              # install without switching (alias: install)
otc toolchain remove 0.80.0           # remove one; names the projects that pin it first
otc toolchain prune                   # what no project pins and is not the default (removes nothing)
otc toolchain prune --yes             # remove those
otc toolchain link ../olang           # a checkout's build as a toolchain, named by its branch
otc toolchain link ../olang --name work   # under another name
otc toolchain unlink main             # forget it (the checkout is untouched)
otc toolchain which                   # the olang this project's pin resolves to
```

`otc toolchain list --available` reads olang's releases from GitHub and
lists them newest first with their dates, prereleases marked, and each
release that is installed, the default, active, or newer than the olang
that runs. It is the only listing that reaches the network; the answer
is kept for an hour, `--offline` shows it as last fetched with its age,
and with no network the list says so and shows what it has rather than
failing.

`otc update` and `otc use` download a release for the platform, verify
it against the release's `SHA256SUMS` and `SHA256SUMS` against its
signature (`SHA256SUMS.sig`) by olang's release key, which `otc` carries
pinned, install it under `~/.olang/toolchains/<version>/`, and atomically
repoint the shims in `~/.olang/bin` — the running binaries are never
overwritten in place.
`otc update` never goes down: when the release the server names is
older than the olang running it, nothing changes and it says so
(`otc use <version>` takes an older release on purpose).
`otc update --check` reports the current and latest versions without
installing anything.

A release whose signature does not verify is refused and nothing is
installed, as is a release without one from the first signed release
on (`OLANG_ALLOW_UNSIGNED=1` lets an unsigned one through; a bad
signature never). An older release, from before signing began,
installs on its checksum with a note. Releases are signed from 1.0.0 on
([`dist/signing/README.md`](../dist/signing/README.md)).

olang 1.0 is built, tested and supported on macOS; the installer also runs on Linux and Windows, where olang is an
unsupported preview ([Stability](stability.md#platforms)).

**A local build** is a toolchain of its own. `otc toolchain link
../olang` records the checkout by name (its branch: `main`), and the
toolchain is always that checkout's current `target/release/olang`,
never a copy, so a rebuild is in use at once. `list` shows it with its
commit and how far it is from the last release, and says when the build
is older than the source:

```text
    1.0.0-rc.8  linked              /Users/me/code/olang/target/release/olang (main)
      1.0.0-rc.8+39e27324 (main, 41 commits past v1.0.0-rc.8)
      built 2 days before the last commit: `cargo build --release` in /Users/me/code/olang
```

A checkout that has moved, been deleted or has no build is marked
missing, with the command that relinks or unlinks it. A linked build
never satisfies a project's version pin; a project picks one only by
name, and only in its own `olang.lock`, because the name means nothing
on another machine: `otc use main --project` refuses and names `otc use
main --project --local`.

A project's olang is chosen in this order: its lock's `olang` (an exact
version, or a linked build's name) while the manifest's `[package] olang`
still allows it; else the newest installed release satisfying that
minimum; else the olang running, when it does; else none, and `otc`
names the command that installs one. `[package] olang` takes a series
(`"0.88"`) or a full version (`"1.0.0-rc.8"`).

`otc toolchain list` shows every olang on the machine, one row per
binary however many ways reach it: the installed releases and linked
builds, the shims' default in `~/.olang/bin`, and every `olang` on
PATH (cargo, Homebrew, a checkout's build). Each version is the
binary's own answer to `--version`, never a folder's name (a folder
named otherwise is shown beside it). The olang a bare `olang` runs, the
first on PATH, is marked `active` (→); the shims' is `default`. When
they differ, one line says which shadows which and the fix:

```
  → 0.88.0  cargo     active          /Users/me/.cargo/bin/olang
    1.0.0   shims     default         /Users/me/.olang/bin/olang
    0.80.0  managed                   /Users/me/.olang/toolchains/0.80.0/bin/olang
/Users/me/.cargo/bin/olang (cargo, 0.88.0) is ahead of the shims on PATH, so `olang` runs it, not the default 1.0.0: export PATH="/Users/me/.olang/bin:$PATH" (or remove it: cargo uninstall olang; the default 1.0.0 then runs. To get olang back later use the install script, or `cargo install --path .` in a checkout. `cargo install olang` is not olang: on crates.io the name is another project's)
```

The fix depends on which of the two is newer. When the shadowing olang
is the newer one, the line says to keep it and gives `otc update`, which
installs the latest release and makes it the default:

```
/Users/me/.cargo/bin/olang (cargo, 1.0.2) is ahead of the shims on PATH, so `olang` runs it, not the default 0.88.0: otc update (it is the newer olang, so keep it: this installs the latest release and makes it the default)
```

Removing the shadowing olang is offered only when it is not the newer
one and `~/.olang/bin` is on PATH, so that the default runs once it is
gone. On crates.io the name `olang` belongs to another project, so
`cargo install olang` installs something else; Cargo installs olang from
its repository (`cargo install --locked --git
https://github.com/ooyeku/olang.git olang otc`, as
[Installing olang](installation.md) says).

Inside a project one more line says what its pin resolves to.
Installations from Homebrew or cargo are independent of this machinery:
the list shows them, and removing them is left to their own package
managers. `otc doctor` shows how the copies of olang and otc on PATH
shadow one another, and `olang --version --verbose` reports which binary
answered and from where.

Shell completion scripts for both tools come from the tools
themselves: `otc completions zsh` and `olang completions zsh` (also
`bash`, `fish`, `elvish`) print a script to install in the shell's
completion directory.

## Benchmarks

`otc bench` runs the project's benches — ordinary olang programs in
`bench/`, each a fresh subprocess — and adds what a stopwatch cannot:

```bash
otc bench                        # every bench in bench/
otc bench sums --runs 7          # filter by name, more repetitions (default 5)
otc bench --sizes 1000,4000      # override every bench's sizes
otc bench --save base.json       # store medians as a baseline
otc bench --against base.json --fail-on-regress   # the CI gate
otc bench --profile              # rerun the slowest point under `olang profile`
```

A bench declares a **scaling curve** with a comment directive, and the
harness runs it once per size (the size arrives as `os.args()[1]`),
fits the growth on the medians, and names it:

```olang no-run
// bench: sizes = 200000, 800000, 3200000
let n = unwrap(str.parse_int(os.args()[1]))
fn total(n) = {
    let mut acc = 0
    let mut i = 0
    while i < n { acc = (acc + i * 3) % 1000003 i = i + 1 }
    acc
}
let t0 = time.monotonic_ms()
let out = total(n)
println(`TIME ${time.monotonic_ms() - t0}`)
println(`CHECKSUM ${out}`)
```

```text
  sums
    n=200000         1.0 ms  (cv  0.0%, rss    13 MB)  checksum 520003
    n=800000         2.0 ms  (cv  0.0%, rss    13 MB)  checksum 920015
    n=3200000        8.0 ms  (cv  0.7%, rss    13 MB)  checksum 120153
    growth: ~O(n) (exponent 1.00)
```

An accidentally quadratic bench announces itself:
`⚠ growth: ~O(n²) — check for a copy-per-iteration (exponent 1.99)`.

The two output lines are part of the harness's contract. A `CHECKSUM`
line must agree across every repetition or the measurement is refused:
a timing whose answer wobbles is measuring something else. A `TIME`
line (milliseconds) makes the bench self-timed, excluding interpreter
startup and setup; without one the harness uses wall clock and
subtracts a measured startup baseline from the growth fit. Each point
reports the median, the coefficient of variation, and peak memory (the
child's actual RSS). Baselines record a machine fingerprint, and
comparing against another machine's baseline warns instead of
pretending; a point only counts as changed when it moves more than
max(5%, 2×CV) — beneath that is noise, not news.

`// bench: setup = gen_data.ol` names a program to run once before
timing (dataset generation), receiving the largest size as its
argument.

## In the REPL

Start `olang` from a directory inside a package (one containing an
`olang.toml`, or any subdirectory of it) and the REPL resolves its
dependencies automatically:

```text
$ cd examples/language/packages/demo
$ olang
Package 'demo' loaded — its dependencies are available via `use`

olang> use geometry { circle, area }
olang> area(circle(2.0))
12.5663706
```

A `use` still binds the names — the package context just makes it
resolvable. `:cd` into another package re-resolves; `:pkg` re-resolves the
current one (after editing `olang.toml`) or reports that there is no
package here.

To use a package **without cd-ing into it**, load it by path:

```text
olang> :pkg load ../geometry          # or an absolute path
Loaded package 'geometry' — use it with `use geometry`
olang> use geometry { * }             # import everything it shares
olang> area(circle(2.0))
12.5663706
```

`:pkg load` is additive — load several packages by path and they are all
available. (Running a *file* needs no such step: `olang path/to/main.ol`
resolves that file's package from anywhere, regardless of your directory.)

An import lists what it binds: `use geometry { circle, area }` brings in
only those two names; `use geometry { * }` (or bare `use geometry`) imports
everything the package `share`s, and `use geometry {}` only the
namespace. A wildcard never replaces a name the program already binds
nor a stdlib module's name — those exports stay reachable as
`geometry.name` — and a listed name the program already binds is an
error; [the language guide](language.md#importing-with-use) has the
rules.

After importing, the module name is a namespace you can inspect and call:
`geometry.area(...)`, or `:help geometry` in the REPL to list its functions.
This works for the embedded `colx` collections module too (`:help colx`).

## The lockfile

`olang.lock` records, for every package in the dependency graph, exactly
which source produced it: the path for a path dependency (relative to
the manifest, a dependency's own path dependency too); the shelf name for a shelf dependency, so another
machine resolves it through its own shelf rather than a path that only
existed here; the git URL, the resolved commit, and the ref the
manifest asked for; the resolved version for a registry dependency —
plus a checksum of the source tree and the package's own direct
dependencies — and `olang`, the toolchain version a `[package] olang`
pin resolved to. An install keeps a lock's `olang` when the manifest names
none, and re-resolves when the manifest's pin no longer allows it.
Commit it. A lock that names a path this machine does not
have is not an error: `otc install` says which entry it is re-resolving
and rewrites the lock.

The lock's first line is its format version (`version = 1`). A lock
whose version is newer than this olang reads was written by a newer
toolchain and may hold what this one cannot represent, so it is refused
by name — `olang.lock is format version 2, written by a newer olang` —
and left untouched, rather than replayed in part and rewritten without
what it held. Upgrade olang (`otc update`), or delete the lock to
resolve afresh.

One dependency that cannot be resolved does not stop the others: a
program's modules that never import the missing package run, and the
`use` that needs it is told which package is missing and why
(`dependency 'web' is declared in olang.toml but could not be resolved:
… not on your shelf`).

The mental model has one moving part: **a lockfile either *covers* the
manifest or it doesn't**, and every install starts by asking which.

- **Covered → replay.** `otc install` (and every implicit install —
  `olang main.ol`, the REPL) fetches exactly what the lock pins and
  leaves the file byte-for-byte untouched. No resolution runs, nothing
  is consulted over the network that isn't already needed for the
  pinned sources, and with a warm cache the whole operation is offline.
  Repeated runs are reproducible by construction.
- **Not covered → re-resolve.** Resolution runs against the manifest,
  the graph is fetched, and `olang.lock` is rewritten. This is the
  *only* path that writes the lock.

"Covers" is checked dependency by dependency:

- a **path** dependency is covered when the lock has a path entry with
  the same path;
- a **git** dependency is covered when the URL matches *and* the lock's
  recorded ref matches what the manifest now requests — so retagging or
  repointing a git dependency in the manifest re-resolves it, but a
  branch dependency stays on its pinned commit until you ask to move
  (`otc install --update` is that ask);
- a **registry** dependency is covered when the locked version satisfies
  the manifest's requirement — so loosening a requirement changes
  nothing, and tightening it past the locked version re-resolves;
- a lock entry for a package the manifest no longer needs (and that no
  other locked package depends on) breaks coverage, so removals clean
  the lock up rather than leaving fossils.

`otc install --update` skips the coverage question entirely: it always
re-resolves and rewrites the lock — the explicit "move everything
forward" action. `--frozen` guards the other direction in CI: if
resolution runs and would change an existing lock, the command fails
with `lockfile is out of date` instead of writing. (With no lockfile at
all, `--frozen` writes the first one — pair it with a committed lock.)
`OLANG_LOCK_READONLY=1` resolves as usual but never writes the lock: an
editor sets it for the children it runs on its own (a language server,
a REPL, `olang check`), so opening a project without a lockfile leaves
the project as it was.

A project can say the same of itself in its manifest — for a test
fixture, whose committed lock (or deliberate lack of one) must not drift
when someone runs `olang test` or `olang main.ol` in it by hand:

```toml
[package]
name = "fixture"
version = "0.1.0"
lock = "never"   # "auto" (the default) or "never"
```

With `lock = "never"` every *incidental* install — a run, `olang test`,
the REPL, the language server, `olang check --tier` — treats the project
as `OLANG_LOCK_READONLY=1` does: a lock that covers the manifest is
replayed, a stale one is resolved past in memory and left byte-for-byte
as it was, and a project without one gets none. The *explicit* commands
`otc install`, `otc add` and `otc remove` still write the lock, and say
that they did so on purpose — the flag is about writes nobody asked for,
not about forbidding the lock. `olang check` warns about any other
value, which reads as `"auto"`.

Fetched sources are cached content-addressed by commit under
`~/.olang/cache` (override with `OLANG_CACHE`), so any given revision is
downloaded once and shared across every project on the machine. Path
dependencies are used in place, never copied.

## Version resolution (MVS)

Registry dependencies resolve by **Minimal Version Selection**: for each
package, olang picks the *lowest* version satisfying every requirement across
the whole graph — the maximum of all the minimum-version floors. This is the
Go-modules algorithm. It is reproducible by construction (no "latest
compatible" drift), needs no backtracking solver, and makes upgrades
explicit: to move to a newer version, raise the requirement in `olang.toml`.

An unsatisfiable requirement is a clear error naming the package and the
constraint; there is no silent duplication of incompatible versions.

## The registry

A registry is a git repository of TOML index files: one `<name>.toml`
per package, listing each published version with the repository its
source is in, the commit and a checksum. The source stays in the
library's own repository; the index points at it. There is no public
registry yet: you name the one to use.

```bash
export OLANG_REGISTRY=https://github.com/you/index    # a git address
export OLANG_REGISTRY=~/code/index                     # or a folder
```

A git address (`https://…`, `git@…`, `file://…`) is cloned into
`~/.olang/cache/registry/` and brought up to date by `otc add`, `otc
search` and `otc install --update`, and whenever a name or a version is
not in the copy held. A folder is read in place. The registry protocol
is Experimental ([stability.md](stability.md)).

```bash
otc search                 # every library in the registry: name, newest version, description
otc search json parse      # those whose name or description holds every word
otc add textkit            # the newest release, written as textkit = "^1.0.0"
otc add textkit@1.2        # a requirement of your own
```

An entry looks like this:

```toml
description = "lengths between units"
license = "MIT"

[[release]]
version = "0.4.0"
git = "https://github.com/you/measure"
rev = "43936177fca4e9493b62af43a519bdcd89ab1b51"
subdir = "libs/measure"       # only when the package is not at the repository's root
checksum = "e060398860d9242f1009585e403cae68d0d59a6230e26bd5c1e1103542822587"

[release.dependencies]
units = "^1.0"
```

An entry records the release's *registry* dependencies so MVS can
resolve through it without fetching first. An install then checks the
entry against what it fetched, and refuses a release that has no
checksum, whose source does not match the checksum, whose `olang.toml`
says another name or version, or whose `olang.toml` depends on a
registry library the entry leaves out.

### Publishing

`otc publish`, run in a library's folder, checks the library and writes
its release into a checkout of the index:

```bash
git clone https://github.com/you/index ~/code/index
cd ~/code/measure
otc publish --index ~/code/index
```

It says everything that is not ready together, and writes nothing until
all of it passes:

- `olang.toml` has a `description` and a `license`, and the folder has a
  README and a LICENSE file;
- every dependency is a registry version that the index already holds
  (a path, a git address or a library on your shelf is nothing another
  machine can install; the three starter libraries are on every shelf
  and are allowed);
- the tracked files are committed, and the commit can be fetched from
  the repository's `origin` (or `--git <address>`);
- the library's own dependencies install, and `olang check .` and
  `olang test` pass (`--no-test` skips those two);
- the version is not in the index already. A release is never rewritten
  (`--force` does it deliberately).

The checksum is taken from the commit as fetched from that address, so
it is of what an install receives. `--dry-run` does all of this and
writes nothing.

`otc publish` commits nothing and sends nothing. The release is
published once the entry's file is in the index's repository: commit it
in the checkout and push it, or open a pull request for an index that is
not yours.

### Withdrawing a release

```bash
otc withdraw measure@0.4.0 --reason "wrong answers below zero" --index ~/code/index
otc withdraw measure@0.4.0 --restore --index ~/code/index
```

A withdrawn release stays in the index. No new resolution chooses it,
and `otc add` passes over it; a project whose lockfile already names it
still installs it, and `otc install` says it was withdrawn and why. Like
`publish`, it writes the entry's file and leaves the commit to you.

## Trust model

The first fetch of a git or registry dependency is trust-on-first-use.
From then on the checksums bite: the lockfile records a sha256 of each
fetched source tree, and **every later install re-verifies fetched
(git/registry) content against it** — a mismatch is a hard error, not a
warning. A registry release's published checksum is likewise enforced at
fetch time, and an already-published version in an index is never
rewritten. Path and shelf
dependencies report drift informationally — editing one is normal
development. Pin
git dependencies by `rev` (not just `tag`) when you need the source to be
immutable, since a tag can be moved and a rev cannot.

## Capabilities

In most languages any line of code can read your files or talk to the
network, including code in a library you installed last week. olang
lets a package say what it is allowed to touch, and holds it to that.
These permissions are called capabilities.

They live in a `[capabilities]` block in `olang.toml`, and they cover
the parts of the standard library that reach outside the program: files
(`fs`), the network through `http` (`net`), databases (`db`), processes
(`proc`), and the environment functions of `os` (`env`). Plain
computation is never restricted; only effects are.

`proc` means "may affect processes", including this one: it covers the
`proc` module, `os.exec`, and `os.exit`, so a dependency refused `proc`
can neither start a child nor end the host.

```toml
[capabilities]
fs = "read"        # false | "read" | true
net = false
proc = false
db = true
env = true
```

Without a `[capabilities]` block, nothing is restricted: a program with
no manifest, or a manifest that doesn't mention capabilities, can do
anything. Once the block is there, a call it doesn't allow stops the
program with an error that names the capability, the call, and the grant
that refused it. Here is a program that reads a file, run with file
access denied:

```text
$ olang --deny fs peek.ol
  × Runtime error: capability 'fs' denied: fs.read_file requires it, and this
  │ program is granted fs=false net=true proc=true db=true env=true
  │ ([capabilities] manifest or --deny)
```

A grant that cannot be honoured is refused, never ignored. A key
`[capabilities]` does not know (a misspelling, or a capability a later
olang added), a value the gate does not take, or an `olang.toml` that
does not parse while it declares `[capabilities]`, stops the program
before it runs, and `olang check` fails on it. The same holds for the
manifest a built binary carries.

You can also give a single dependency less than the rest of the
application (never more). We call this attenuation:

```toml
[capabilities.dependencies.leftpad]
fs = false         # this dependency cannot touch the filesystem,
net = false        # even if a future version tries to
```

The grant governs every way the package's code runs: `olang main.ol`,
`olang test` (a test runs under the capabilities the program runs under,
`OLANG_DENY` on top), and a binary `olang build --app` makes, whose
carried manifest keeps each dependency's attenuation with its sources
gone. The REPL and the language server run code with full capability:
they are the author's own tools, not the program.

File access that happens *through* another module is confined under `fs`
too, so `db`, `net`, and `ods` are not latent filesystem capabilities:
opening a file-backed database (`db.open` on a path, or a `db` query that
runs `ATTACH`) requires `fs`, and an `http.serve` handler that returns a
`body_file` is refused unless the program may read files. An in-memory
database (`:memory:`) needs no `fs`. The same holds outside the
effectful modules: `gui.image_info` needs `fs` read, and `gui.fonts`,
`gui.movie` and `toad.sound` need it when given a path (bytes need
nothing); `gui.capture` and `testing.snapshot` write, and need `fs`
write. A database that a module held to `fs_roots` opens may attach no
other (`ATTACH` refused), and the handles a program is given (processes,
terminals, database connections, watches, `http.defer`'s ticket) carry
random ids, so code cannot name one it was not handed.

The data stack is gated the same way and at the level it actually uses.
`ods.read_csv_file`, `ods.read_jsonl_file`, `ods.open_csv`, and
`ods.open_jsonl` require `fs` at read level; `ods.write_csv` and
`ods.write_jsonl` require it at write level. Every other function in
`ods`, `stats`, and `plot` — including the parsers that take text,
`ods.read_csv` and `ods.read_jsonl` — reaches nothing and needs no grant.

### Asking what you were granted

A denial stops the program: it is not a `Result` to recover from. A
program that can run with less access checks its grant before making the
call. The `caps` module reports it:

```olang
let plan = if caps.allowed("fs") => "cache to disk" else => "in memory"
println(caps.level("fs"))        // the grant's word: false, "read" or true
let all = caps.granted()         // the whole grant, as a map
println(show(all.net))
```

`caps.allowed` answers for the **caller**, not the application: code in an
attenuated dependency sees what *that dependency* was given, which is the
same set the gate would enforce a moment later.

None of the three is itself gated, so a program can ask under the
tightest restriction.

Enforcement is by *attribution*: when code that lives in `leftpad`'s
directory calls a gated builtin, `leftpad`'s grant applies — the
intersection of the app's capabilities and the attenuation. A
supply-chain compromise that adds `fs` or `net` behavior to a dependency
that was never granted those capabilities is stopped at the boundary rather
than taking effect. A named attenuation for a package that is not actually a
dependency is
an error, so a typo can never silently grant nothing to the wrong
name.

A Rust extension's module is attenuated the same way, by its module
name, under `[capabilities.extensions.<name>]`: a call to one of its
functions holds its caller's grant and the attenuation
([Rust extensions](extensions.md#capabilities)).

For a runnable demonstration — the same app run twice against a malicious
dependency, blocked in one variant and not the other — see
[`examples/language/capabilities`](../examples/language/capabilities/).

`--deny` restricts any run further, on top of any manifest, from the
command line (also read from `OLANG_DENY`):

```bash
olang --deny net,fs-write program.ol   # remove network + write access
```

To determine the minimal manifest for a program, run it with
`--trace-caps`. This flag reports the capabilities the program used and
prints a corresponding least-privilege `[capabilities]` block:

```bash
olang --trace-caps program.ol
# ── capability profile (--trace-caps) ──
# exercised: fs (read), net
#
# suggested least-privilege manifest:
#
#   [capabilities]
#   fs = "read"
#   net = true
#   db = false
#   proc = false
#   env = false
```

Capabilities the program did not use are set to their most restrictive
value, so applying the generated block can only reduce access. The trace
sees every effect on every tier, so a compiled function's demands appear
beside an interpreted one's.

Add `--write` to fold the block directly into the package's `olang.toml`:

```bash
olang --trace-caps --write program.ol
```

`--write` never overwrites an existing `[capabilities]` block, so a
hand-tuned grant is left alone; if the program is not in a package it
prints the block instead. To read the grant a package *declares* (the
static counterpart to the observed profile), use `olang caps`:

```bash
olang caps                 # the current package's grant, and each dependency's
olang caps path/to/pkg     # or a specific package directory
olang caps ./tool          # a built binary (defers to inspect --caps)
```

Capabilities are enforced on every tier, at the one dispatch point
every builtin passes through. A compiled function carries the file it was
declared in, the bytecode VM keeps a stack of those files as it
executes, and the gate reads the innermost one, the same attribution the
interpreter takes from its own call stack. A compiled function in an
attenuated dependency is therefore judged by that dependency's grant,
and this holds across threads: a dependency's code reached through
`spawn`, `par_map`, `par for`, or an `http.serve` handler runs on a
worker whose tiers carry the same gate. A capability-restricted run
keeps every tier and its full speed.

### Modules loaded at run time

A host can load code it did not write into its own running program — a
plugin — and hold that code to a grant of its own:

```olang no-run
let grant = { name: "tier-map", fs: "read", fs_roots: ["/work/project"], proc: ["wc"] }
match runtime.load_module("/work/plugins/tier-map/plugin.ol", grant) {
    Ok(m) => {
        let r = runtime.call_budget(m.on, [state, event], 250)
        if r.ok => r.value else => println(r.error)
    },
    Err(e) => println("did not load: " + e)
}
```

- **The grant is attributed by folder**, as a dependency's attenuation
  is: everything defined under the loaded file's folder — its functions,
  the lambdas they make, the files it imports from there — answers to it;
  the host's own functions (the API it hands the module) answer to the
  host's. A key left out of the grant is denied. Within an app that has
  a manifest, a module gets no more than the app.
- **Finer than a dependency's.** `fs_roots` holds the filesystem grant
  under those folders only (a path's `..` resolved, its real path
  compared); `proc` may be a list of the programs it may run, matched by
  file name or whole path.
- **`proc` is every capability.** A program a module may start runs
  outside the gate, with whatever it can reach. Granting `proc`, or
  naming an interpreter or a program that runs others in its allow-list
  (`olang`, `sh`, `python`, `node`, `git` through `-c core.sshCommand`,
  `env`, `xargs`), amounts to granting everything: the child can read,
  write, connect and run what it likes. List only programs that do one
  fixed thing with their arguments (`wc`, `gzip`). olang narrows what it
  can: a child of code denied `env` starts with only `PATH`, `HOME`,
  `LANG` and `TMPDIR` from the environment (and what the call's own
  `env` option sets); a module may not set `DYLD_*` or `LD_*` in a
  child's `env`; and restricted code's grant goes to its child as
  `OLANG_DENY`, so an `olang` child (a run or `olang eval`) is held to
  it. A child that is not olang is held to none of it.
- **Never the host's.** `gui`, `tty`, loading and unloading modules and
  the process's own profiler are refused a loaded module (capability
  `host`): its code cannot draw, take the terminal, or grant itself more.
- **Afresh, and safely replaced.** A load forgets the modules cached from
  that folder first, so an edited file is read again; a load that fails
  keeps the grant before it, and the module value the host already holds
  still runs. `runtime.module_grant` says the grant; `runtime.module_permits(path, builtin,
  args)` asks the same gate before the host performs an effect on the
  module's behalf (a process it asked for).
- **Unloaded is refused, not the host's.** `runtime.unload_module`
  leaves a tombstone for the folder: code defined under it that still
  runs — a closure the host kept, the module's functions, a thread it
  started, a `par_map` over its closure — is refused every capability
  ("module <dir> was unloaded"), on every tier, rather than running with
  the host's authority. Its pure computation still answers. A later
  `load_module` of the folder replaces the tombstone with the new grant.
- **A time budget per call.** `runtime.call_budget(f, args, ms)` stops
  the call past `ms`, catches its failure, and answers
  `#{ ok, value | error, frames, over, us }`. Each thread has its own
  budgets: one task's long budget never holds back another's short one,
  and the program's other threads run on. Every tier stops: the
  interpreter, the VM, and native code, including code compiled before
  the first budget. A wait stops too: `chan.recv`, `chan.ask`, a full
  `chan.send`, `chan.recv_timeout` and `time.sleep` end as soon as the
  budget runs out. A thread the module starts is not under the budget.
- **Where a failure happened.** A caught error's frames — each `#{ file,
  line, fn }`, innermost first — come with `call_budget`'s answer, and
  `runtime.last_error()` keeps the last one any boundary on the thread
  caught (`attempt` too). `runtime.shape(value)` describes a value's
  structure, for a host deciding whether a reloaded module's state still
  fits it.

## The transparent binary

When someone hands you a program, you usually have to take it on trust.
An executable written by [`olang build`](tooling.md#olang-build) is
different: it carries its complete source code, its `olang.toml` and
`olang.lock`, its capability grant, and a checksum (a fingerprint of the
contents) over all of them. `olang inspect` reads those back out and
verifies them, with nothing else needed:

```bash
olang inspect ./tool             # a summary: version, checksum, capabilities
olang inspect ./tool --source    # the embedded source
olang inspect ./tool --manifest  # the embedded olang.toml
olang inspect ./tool --lockfile  # the embedded olang.lock
olang inspect ./tool --caps      # the resolved capability grant
olang inspect ./tool --format json  # the summary as data, every check's verdict
olang inspect ./tool --verify    # verify the checksum
olang inspect ./tool --against . # compare the binary to a source tree
olang inspect ./tool -o dir/     # extract source, manifest, and lockfile
```

The `--verify` checksum covers the olang the binary was built for (its
version, AST format and commit), the source, the compiled **AST** (the
bytes that run), the manifest, the lockfile and an application's files, so verification fails if the
executed program or the capability grant is changed, not only the source
text. Both `--verify` and `--against` also confirm that the embedded
source **parses to the AST that runs**, so `--source` shows what runs: a
binary whose AST was swapped while its source was left clean is reported
as `DIVERGES`. `--against <dir>` compares the embedded source, manifest,
and lockfile to a checkout, reports each file as match, differ or
missing, and exits non-zero on any mismatch: it answers whether the
binary was built from that source tree.

### The runtime it runs on

A built program's AST is read back by the runtime that runs it, and only
the olang that wrote it is sure to read it the same way. So the record
names that olang: its version, the format of its AST, and the commit it
was built from. At start a built program compares them with the runtime
it finds itself on, before it reads the program, and refuses to start
when any of them differs, with exit code 65 and a message on standard
error that says which. A plain `olang build` copies the runtime that
builds it, so the two always agree; what this catches is a payload built
with `--payload` (an application's `app.olb`) put beside another
runtime. The commit is compared only when both olangs know theirs (an
olang built outside a git checkout does not). A payload built before
the record named an AST format is refused too: rebuild it. `olang
inspect` says whether the olang running it is the payload's runtime
(`runs here:`).

A transparent binary is also a software bill of materials, since it
records its exact sources and dependency versions, and it enforces the
capability manifest it carries, so a restricted tool stays restricted
wherever it runs. `olang caps ./tool` prints that grant.
