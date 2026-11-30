//! Finds the providers: every `.rs` file in `providers/` is one.

use std::{fmt::Write, path::Path};

fn main() {
    let folder = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("providers");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "rs"))
        .filter_map(|e| Some(e.path().file_stem()?.to_str()?.to_owned()))
        .collect();
    names.sort();
    let mut out = String::new();
    for name in &names {
        let fine = name.starts_with(|c: char| c.is_ascii_lowercase()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        assert!(fine, "{name}.rs: a provider's file is named with a-z, 0-9 and _");
        let path = folder.join(format!("{name}.rs"));
        writeln!(out, "#[path = {:?}]\nmod {name};", path.to_str().expect("a path in plain text")).unwrap();
    }
    writeln!(out, "fn found() -> Vec<rillune_core::plugin::Registration> {{\n    vec![").unwrap();
    for name in &names {
        writeln!(out, "        {name}::provider(),").unwrap();
    }
    writeln!(out, "    ]\n}}").unwrap();
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("found.rs"), out).unwrap();
}
