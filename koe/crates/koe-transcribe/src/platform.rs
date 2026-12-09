//! Platform backend selection.
//!
//! Exactly one backend compiles, chosen by the target OS. There is no feature
//! to forget, and `--all-features` cannot select two at once.

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub use koe_transcribe_ggml::engine;

#[cfg(target_os = "macos")]
pub use koe_transcribe_macos::engine;

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod unsupported;

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub use unsupported::engine;
