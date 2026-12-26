//! Sound files, anyone's, made into samples: the native client's reader
//! (`native/src/sounds.rs`) and nothing of its own.

#[allow(dead_code)]
mod film;
#[allow(dead_code)]
#[path = "../../../../native/src/sounds.rs"]
mod sounds;

pub use sounds::{MAX_BYTES, MAX_SECONDS, decode};
