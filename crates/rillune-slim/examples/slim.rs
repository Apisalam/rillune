//! Performance mode on its own, for working on the Slint UI without building the
//! GPUI app: `cargo run -p rillune-slim --example slim`. Point `RILLUNE_DATA_DIR` at a
//! copy of the library. The shipped way in is `rillune --slim`.

fn main() -> anyhow::Result<()> {
    rillune_slim::run()
}
