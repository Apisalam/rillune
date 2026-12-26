//! Compiles Classic's window in `ui/`. The edition is pinned to 1.19, as in rillune-slim.

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_edition((1, 19));
    slint_build::compile_with_config("ui/classic.slint", config).expect("the Slint UI compiles");
}
