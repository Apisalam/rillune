use std::path::Path;

// Upstream also runs bindgen over src/wrapper.h, which needs libclang on every
// machine that builds. The C API is eleven functions, so src/lib.rs declares them
// by hand and only the C++ is compiled here (MSVC, or the Android NDK's clang).
fn main() {
    println!("cargo::rerun-if-changed=src/wrapper.h");
    println!("cargo::rerun-if-changed=src/wrapper.cpp");
    println!("cargo::rerun-if-changed=signalsmith-stretch/signalsmith-stretch.h");
    cc::Build::new()
        .file(Path::new("src").join("wrapper.cpp"))
        .include(Path::new("signalsmith-stretch"))
        .include(Path::new("."))
        .cpp(true)
        .std("c++14")
        .warnings(false)
        .compile("signalsmith-stretch");
}
