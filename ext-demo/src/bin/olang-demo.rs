// An olang with the fastmath extension installed: what `olang ext build`
// writes for a project, by hand.
fn main() {
    if let Err(e) = olang::ext::install(vec![olang_ext_demo::module()]) {
        eprintln!("olang: {e}");
        std::process::exit(2);
    }
    olang::cli::main();
}
