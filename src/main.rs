// The `olang` binary: the command line, which lives in the library
// (`olang::cli`) so that a project's own olang, with its Rust extensions
// installed first, runs the very same code.
fn main() {
    olang::cli::main();
}
