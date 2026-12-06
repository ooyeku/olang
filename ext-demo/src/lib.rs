//! `fastmath`: a small Rust extension, and the tests that run it in a real
//! olang on both tiers. Written the way an extension usually is, with
//! `#[olang_ext::module]`; one function (`stats`) is registered by hand
//! with the builder, to show both.

use olang_ext::prelude::*;

/// A running total kept in Rust: a value of the extension's own type,
/// with a display, fields, equality and methods.
#[olang_ext::object(name = "Acc")]
pub struct Acc {
    pub total: f64,
    pub count: i64,
}

impl ExtObject for Acc {
    fn type_name(&self) -> &'static str {
        Self::NAME
    }
    fn display(&self) -> String {
        format!("Acc({} over {})", self.total, self.count)
    }
    fn equals(&self, other: &dyn ExtObject) -> bool {
        other
            .downcast_ref::<Acc>()
            .is_some_and(|o| o.total == self.total && o.count == self.count)
    }
    fn field(&self, name: &str) -> Option<ExtValue> {
        match name {
            "total" => Some(ExtValue::Float(self.total)),
            "count" => Some(ExtValue::Int(self.count)),
            _ => None,
        }
    }
    fn fields(&self) -> &'static [&'static str] {
        &["total", "count"]
    }
}

#[olang_ext::module(name = "fastmath", types = [Acc], doc = "Small numeric kernels in Rust: an example extension.")]
mod fastmath {
    use super::*;

    /// The dot product of two lists of numbers.
    pub fn dot(a: &[f64], b: &[f64]) -> Result<f64, Raise> {
        if a.len() != b.len() {
            return Err(Raise::new(format!(
                "lengths differ: {} and {}",
                a.len(),
                b.len()
            )));
        }
        Ok(a.iter().zip(b).map(|(x, y)| x * y).sum())
    }

    /// How many primes there are below `n`.
    pub fn primes_below(cx: &Ctx, n: i64) -> Result<i64, Raise> {
        let n = n.max(2) as usize;
        let mut is = vec![true; n];
        is[0] = false;
        is[1] = false;
        let mut i = 2;
        while i * i < n {
            if i.is_multiple_of(1024) && cx.should_stop() {
                return Err(Raise::stopped());
            }
            if is[i] {
                (i * i..n).step_by(i).for_each(|j| is[j] = false);
            }
            i += 1;
        }
        Ok(is.iter().filter(|&&p| p).count() as i64)
    }

    /// Busy until asked to stop: what a long call does with `should_stop`.
    pub fn spin(cx: &Ctx) -> Result<(), Raise> {
        let mut n: u64 = 0;
        loop {
            n = n.wrapping_add(1);
            if n.is_multiple_of(4096) && cx.should_stop() {
                return Err(Raise::stopped());
            }
        }
    }

    /// An Int read from text, as `Ok` or `Err`: an expected failure is a
    /// value the program handles, not a raise.
    pub fn parse_int(s: &str) -> Result<i64, String> {
        s.trim().parse::<i64>().map_err(|e| e.to_string())
    }

    /// A running total of `xs`.
    pub fn acc(xs: &[f64]) -> Acc {
        Acc {
            total: xs.iter().sum(),
            count: xs.len() as i64,
        }
    }

    /// `acc` with `x` added: `a.add(x)`.
    pub fn add(acc: &Acc, x: f64) -> Acc {
        Acc {
            total: acc.total + x,
            count: acc.count + 1,
        }
    }

    /// The mean so far, or `()` before any value.
    pub fn mean(acc: &Acc) -> Option<f64> {
        (acc.count > 0).then(|| acc.total / acc.count as f64)
    }

    /// The HOME variable: a function that declares a capability.
    #[func(caps = ["env"])]
    pub fn home() -> Option<String> {
        std::env::var("HOME").ok()
    }
}

/// The smallest and largest of `xs`, registered with the builder.
fn stats(_cx: &Ctx, args: &Args) -> Result<ExtValue, Raise> {
    let xs: Vec<f64> = args.get(0)?;
    let mut m = std::collections::BTreeMap::new();
    m.insert(
        "min".to_string(),
        xs.iter().copied().fold(f64::INFINITY, f64::min),
    );
    m.insert(
        "max".to_string(),
        xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    );
    ret(m)
}

/// What a project's olang installs.
pub fn module() -> Module {
    fastmath::module().func("stats", &["xs"], stats)
}
