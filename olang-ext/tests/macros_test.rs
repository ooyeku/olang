//! What `#[olang_ext::module]` and `#[olang_ext::object]` generate, called
//! the way olang calls it.

use olang_ext::prelude::*;

#[olang_ext::object(name = "Counter")]
pub struct Counter {
    pub n: i64,
}

impl ExtObject for Counter {
    fn type_name(&self) -> &'static str {
        Self::NAME
    }
    fn field(&self, name: &str) -> Option<ExtValue> {
        (name == "n").then_some(ExtValue::Int(self.n))
    }
}

#[olang_ext::module(name = "demo", caps = ["fs.read"], types = [Counter], doc = "A demo.")]
mod demo {
    use super::*;

    /// Add two numbers.
    pub fn add(a: i64, b: i64) -> i64 {
        a + b
    }

    /// The length of a string, borrowed.
    pub fn len(s: &str) -> usize {
        s.len()
    }

    pub fn total(xs: &[f64]) -> f64 {
        xs.iter().sum()
    }

    pub fn counter(n: i64) -> Counter {
        Counter { n }
    }

    pub fn bump(c: &Counter, by: Option<i64>) -> Counter {
        Counter {
            n: c.n + by.unwrap_or(1),
        }
    }

    /// Parse, as olang's Ok/Err.
    pub fn parse(s: String) -> Result<i64, String> {
        s.parse().map_err(|_| format!("not a number: {s}"))
    }

    /// Raise on a bad argument.
    pub fn half(cx: &Ctx, n: i64) -> Result<i64, Raise> {
        if cx.should_stop() {
            return Err(Raise::stopped());
        }
        if n % 2 != 0 {
            return Err(Raise::new("n must be even"));
        }
        Ok(n / 2)
    }

    #[func(caps = ["net"])]
    pub fn fetch(_url: String) {}

    // not pub: a helper, not a function of the module
    #[allow(dead_code)]
    fn helper() {}
}

fn call(m: &Module, name: &str, args: Vec<ExtValue>) -> Result<ExtValue, Raise> {
    let f = m.find(name).unwrap_or_else(|| panic!("no {name}"));
    let full = format!("{}.{}", m.name, name);
    let full: &'static str = Box::leak(full.into_boxed_str());
    let cx = Ctx::for_test(full);
    (f.call)(&cx, &Args::new(full, f.params, &args))
}

#[test]
fn the_module_has_its_name_doc_caps_types_and_public_functions() {
    let m = demo::module();
    m.validate().unwrap();
    assert_eq!(m.name, "demo");
    assert_eq!(m.doc, "A demo.");
    assert_eq!(m.caps, vec![Cap::FsRead]);
    assert_eq!(m.types, vec!["Counter"]);
    let names: Vec<_> = m.funcs.iter().map(|f| f.name).collect();
    assert_eq!(
        names,
        [
            "add", "len", "total", "counter", "bump", "parse", "half", "fetch"
        ]
    );
    let half = m.find("half").unwrap();
    assert_eq!(half.params, ["n"]); // the context is not a parameter
    assert_eq!(half.doc, "Raise on a bad argument.");
    let bump = m.find("bump").unwrap();
    assert_eq!(bump.params, ["c", "by?"]); // a trailing Option may be left out
    assert_eq!(bump.required(), 1);
    let fetch = m.find("fetch").unwrap();
    assert_eq!(fetch.params, ["url"]);
    assert_eq!(m.caps_of(fetch), vec![Cap::FsRead, Cap::Net]);
}

#[test]
fn arguments_and_returns_convert() {
    let m = demo::module();
    use ExtValue::*;
    assert_eq!(call(&m, "add", vec![Int(2), Int(3)]).unwrap(), Int(5));
    assert_eq!(call(&m, "len", vec![Str("hey".into())]).unwrap(), Int(3));
    assert_eq!(
        call(&m, "total", vec![List(vec![Float(1.5), Int(2)])]).unwrap(),
        Float(3.5)
    );
    assert_eq!(
        call(&m, "parse", vec![Str("7".into())]).unwrap(),
        Ok(Box::new(Int(7)))
    );
    assert_eq!(
        call(&m, "parse", vec![Str("x".into())]).unwrap(),
        Err(Box::new(Str("not a number: x".into())))
    );
    assert_eq!(call(&m, "half", vec![Int(8)]).unwrap(), Int(4));
    assert_eq!(call(&m, "fetch", vec![Str("u".into())]).unwrap(), Unit);
}

#[test]
fn extension_types_go_out_and_come_back_borrowed() {
    let m = demo::module();
    let c = call(&m, "counter", vec![ExtValue::Int(1)]).unwrap();
    assert_eq!(c.type_name(), "Counter");
    let c2 = call(&m, "bump", vec![c.clone(), ExtValue::Unit]).unwrap();
    let c3 = call(&m, "bump", vec![c2, ExtValue::Int(10)]).unwrap();
    match c3 {
        ExtValue::Object(o) => assert_eq!(o.downcast_ref::<Counter>().unwrap().n, 12),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_wrong_argument_raises_naming_the_function_and_parameter() {
    let m = demo::module();
    let e = call(&m, "add", vec![ExtValue::Int(1), ExtValue::Str("x".into())]).unwrap_err();
    assert_eq!(e.message(), "demo.add: b must be an Int, got String");
    let e = call(&m, "bump", vec![ExtValue::Int(1), ExtValue::Unit]).unwrap_err();
    assert_eq!(e.message(), "demo.bump: c must be a Counter, got Int");
    let e = call(
        &m,
        "total",
        vec![ExtValue::List(vec![ExtValue::Bool(true)])],
    )
    .unwrap_err();
    assert_eq!(
        e.message(),
        "demo.total: xs must be a List of Float, got List"
    );
    let e = call(&m, "half", vec![ExtValue::Int(3)]).unwrap_err();
    assert_eq!(e.message(), "n must be even");
}
