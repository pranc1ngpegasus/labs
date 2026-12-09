//! Platform backend selection.
//!
//! Exactly one backend compiles, chosen by the target OS. There is no feature
//! to forget, and `--all-features` cannot select two at once.

#[cfg(target_os = "linux")]
pub use koe_capture_linux::{devices, open};

#[cfg(target_os = "macos")]
pub use koe_capture_macos::{devices, open};

#[cfg(target_os = "windows")]
pub use koe_capture_windows::{devices, open};

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod unsupported;

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub use unsupported::{devices, open};
