# vendor/xattr — why this exists

`gpui 0.2.2` → `gpui_http_client` → `zed-async-tar 0.5.0-zed` (only version published) → `xattr 0.2.3` (last 0.2.x).

`xattr 0.2.3`'s `src/sys/mod.rs` resolves `::libc::ENOATTR` for every supported
platform. Modern `libc` exports `ENOATTR` only on BSD/macOS/AIX/Haiku/Fuchsia;
for `x86_64-unknown-linux-gnu` it is gone. Result: the dependency graph fails to
compile on Linux with `error[E0425]: cannot find value ENOATTR in crate ::libc`,
which blocks the whole Linux build before any of our code is reached.

## The patch

One substitution, matching what upstream xattr 1.x does for Linux:

```rust
#[cfg(any(target_os = "linux", target_os = "android", target_os = "hurd"))]
const fn libc_enoattr() -> ::libc::c_int { ::libc::ENODATA }

#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "hurd")))]
const fn libc_enoattr() -> ::libc::c_int { ::libc::ENOATTR }
```

and inside the `platforms!` macro, `pub const ENOATTR = libc_enoattr();`.

`ENODATA` (61) is the errno that `getxattr(2)`/`lgetxattr(2)` actually return on
Linux when the named attribute does not exist, so the behaviour of
`extract_noattr()` is correct, not merely compiling. Windows builds are
unaffected: the crate is not compiled there.

Everything else in the crate is byte-for-byte the crates.io 0.2.3 sources
(`MIT/Apache-2.0`, © Steven Allen). Nothing is wired to gpui or Rillune; only
`src/sys/mod.rs` differs. Wired up in the root `Cargo.toml` under
`[patch.crates-io]`. Remove the patch once a newer `zed-async-tar` is published.
