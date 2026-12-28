//! Automix: songs that run into each other as a good DJ lets them.
//!
//! `analyse` listens to a song's samples and writes down its tempo, beats, key, loudness
//! and where it begins and ends. `plan` decides, from two such notes, how one song goes
//! over into the next. `deck` plays that inside the engine, sample by sample. `keep` finds
//! the notes again another day, `order` puts a list of songs into a smooth order, and `live`
//! is what a window asks for all of it. `decks` are two songs the listener mixes by hand, and
//! `table` is their sound.
//! Everything is worked out on this computer or phone; nothing is asked of anybody.

pub mod analyse;
pub mod deck;
pub mod decks;
pub mod fft;
pub mod gather;
pub mod keep;
pub mod key;
pub mod live;
pub mod order;
pub mod plan;
mod table;
#[cfg(test)]
pub(crate) mod synth;
#[cfg(test)]
mod tests;

pub use analyse::{Analyser, Analysis, Kind};
pub use deck::Turn;
pub use keep::{About, Notes};
pub use key::Key;
pub use live::{Ask, Join, Live, Row};
pub use order::smooth_order;
pub use plan::{Around, ByHand, Style, Transition, plan, plan_by_hand};
