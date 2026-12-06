//! What `install` refuses, and that it installs once. One process, so
//! one test: the registry is the process's.

use olang::olang_ext::prelude::*;

fn noop(_: &Ctx, _: &Args) -> Result<ExtValue, Raise> {
    ret(())
}

#[test]
fn install_refuses_clashes_and_malformed_modules_then_installs_once() {
    use olang::ext::install;
    // the name of a stdlib module, native or embedded
    let e = install(vec![Module::new("json")]).unwrap_err();
    assert!(e.contains("has the name of an olang module"), "{e}");
    let e = install(vec![Module::new("ods")]).unwrap_err();
    assert!(e.contains("has the name of an olang module"), "{e}");
    // a name olang code could not call
    let e = install(vec![Module::new("Fast-Math")]).unwrap_err();
    assert!(e.contains("must be lowercase"), "{e}");
    // a function twice
    let e = install(vec![Module::new("one").func("f", &[], noop).func(
        "f",
        &[],
        noop,
    )])
    .unwrap_err();
    assert!(e.contains("one.f is defined twice"), "{e}");
    // two modules, one name; two modules, one type
    let e = install(vec![Module::new("one"), Module::new("one")]).unwrap_err();
    assert!(e.contains("two extensions are named `one`"), "{e}");
    let e = install(vec![Module::new("one").ty("T"), Module::new("two").ty("T")]).unwrap_err();
    assert!(e.contains("both define the type T"), "{e}");
    // built for another API version
    let mut old = Module::new("old");
    old.api = (1, 0);
    let e = install(vec![old]).unwrap_err();
    assert!(e.contains("built for olang-ext 1.0"), "{e}");

    install(vec![olang_ext_demo::module()]).unwrap();
    assert!(olang::ext::is_extension("fastmath"));
    let e = install(vec![Module::new("again")]).unwrap_err();
    assert!(e.contains("already installed"), "{e}");
    // the stdlib sees it, and the registry is now fixed
    assert!(olang::stdlib::get_stdlib().contains_key("fastmath"));
    let e = install(vec![Module::new("late")]).unwrap_err();
    assert!(e.contains("before olang starts"), "{e}");
}
