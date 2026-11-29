//! The C++ library the sound code needs is linked in, so the app ships one file; on
//! Android it comes in two halves, and the second one has to be named.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg=-lc++_static");
        println!("cargo:rustc-link-arg=-lc++abi");
    }
}
