//! The sources attached to this build: one file each in `providers/`, found by
//! `build.rs`. See README.md.

include!(concat!(env!("OUT_DIR"), "/found.rs"));

/// Make them known to the player. None of their code runs until the listener picks one.
pub fn register() {
    for about in found() {
        let name = about.name;
        if let Err(e) = rillune_core::plugin::manager().register(about) {
            rillune_core::secret::log(format_args!("Rillune: the source {name:?} was not attached: {e}"));
        }
    }
}
