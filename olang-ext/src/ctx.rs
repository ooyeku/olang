//! What a call can ask of olang while it runs.

/// olang's answer to "should this call stop now?".
pub type StopFn = fn() -> bool;

/// The call's context, passed to every function.
pub struct Ctx {
    function: &'static str,
    stop: StopFn,
}

impl Ctx {
    /// Made by olang for each call. An extension's own tests can make
    /// one with [`Ctx::for_test`].
    pub fn new(function: &'static str, stop: StopFn) -> Ctx {
        Ctx { function, stop }
    }

    /// A context that never asks to stop, for unit tests.
    pub fn for_test(function: &'static str) -> Ctx {
        Ctx {
            function,
            stop: || false,
        }
    }

    /// The function being called, as olang names it: `"image.resize"`.
    pub fn function(&self) -> &'static str {
        self.function
    }

    /// Whether the program asked this call to stop: Ctrl-C, a
    /// `runtime.call_budget` that ran out, or a cancelled task. A long
    /// loop asks between steps (it is a relaxed atomic load when nothing
    /// was asked) and returns `Err(Raise::stopped())` when it is true.
    #[inline]
    pub fn should_stop(&self) -> bool {
        (self.stop)()
    }
}
