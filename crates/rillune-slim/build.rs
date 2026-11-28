//! Compiles the Slint UI in `ui/` at build time. The edition is pinned to 1.19 so the
//! compiler applies 1.19's language behaviour (and stops warning that none is set).

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_edition((1, 19))
        .with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("the Slint UI compiles");
}
