fn main() {
    // The .rc resource (window/exe icon + manifest) is a Windows-only artefact.
    // On other targets there is nothing to compile; a Linux desktop picks the
    // icon up from the .desktop file / App ID instead.
    println!("cargo:rerun-if-changed=windows.rc");
    println!("cargo:rerun-if-changed=assets/rillune.ico");
    if !std::env::var("TARGET")
        .unwrap_or_default()
        .contains("windows")
    {
        return;
    }

    use std::{path::PathBuf, process::Command};
    let sdk = PathBuf::from(std::env::var_os("ProgramFiles(x86)").expect("Windows SDK location"))
        .join("Windows Kits/10/bin");
    let rc = std::fs::read_dir(sdk)
        .expect("Windows SDK")
        .flatten()
        .map(|e| e.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .max()
        .expect("Windows resource compiler");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let resource = out.join("rillune.res");
    // The version stands in Cargo.toml and nowhere else.
    let version = std::env::var("CARGO_PKG_VERSION").expect("a version");
    let commas = version.split(['.', '-']).take(3).chain(["0"]).collect::<Vec<_>>().join(",");
    let script = std::fs::read_to_string("windows.rc").expect("windows.rc").replace("@VERSION@", &version).replace("@COMMAS@", &commas);
    let filled = out.join("rillune.rc");
    std::fs::write(&filled, script).expect("write the resource script");
    assert!(
        Command::new(rc)
            .arg("/nologo")
            .arg("/fo")
            .arg(&resource)
            .arg("/i")
            .arg(std::env::current_dir().expect("the package folder"))
            .arg(&filled)
            .status()
            .expect("compile app icon")
            .success()
    );
    println!("cargo:rustc-link-arg-bin=rillune={}", resource.display());
    // The main thread builds the whole window in one call, and a debug build keeps
    // every temporary of it on the stack; Windows' default of 1 MiB ran out. Linux
    // already gives a main thread 8 MiB, so Windows is given the same.
    if std::env::var("TARGET").unwrap_or_default().contains("msvc") {
        println!("cargo:rustc-link-arg-bin=rillune=/STACK:8388608");
    }
}
