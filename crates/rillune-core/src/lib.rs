//! Rillune's player core: the audio engine, the library and its store, the music
//! services, lyrics, imports and the desktop integrations. Nothing here draws; the
//! GPUI player and the lightweight classic window both sit on top of it.
#![recursion_limit = "256"]
pub mod audio;
pub mod better;
pub mod download;
pub mod dsp;
pub mod exclusive;
pub mod imports;
pub mod integrations;
pub mod library;
pub mod lyrics;
pub mod model;
pub mod pack;
pub mod palette;
pub mod pcm;
pub mod process;
pub mod provider;
pub mod recommend;
pub mod source;
pub mod spectrum;
pub mod stats;
pub mod store;
pub mod stream;
pub mod theme;
pub mod tools;
pub mod update;
pub mod work;
