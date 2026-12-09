//! Cross-platform microphone and system audio capture.
//!
//! The crate is a thin facade over `koe-capture-core` and one platform
//! backend. The core is `no_std` with `alloc`; the platform backend uses std.
//!
//! # Platform backends
//!
//! The backend is chosen by the target OS at compile time:
//!
//! | Target | Backend |
//! | --- | --- |
//! | Linux + `PulseAudio` | `koe-capture-linux` |
//! | macOS | `koe-capture-macos` |
//! | Windows | `koe-capture-windows` |
//!
//! A target with no backend keeps the full API and reports
//! [`Error::Unsupported`] from every capture call.
//!
//! ```
//! use koe_capture::{Source, StreamSpec};
//!
//! let spec = StreamSpec::new(Source::Microphone, 48_000, 2).expect("valid spec");
//! assert_eq!(spec.channels(), 2);
//! ```

mod platform;

pub use koe_capture_core::{
    CaptureStream, DeviceId, DeviceInfo, Error, MAX_CHANNELS, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE,
    Source, StreamSpec, select_or_default,
};

use koe_capture_core::select;

/// Lists the capture devices the platform reports.
///
/// # Errors
///
/// Returns [`Error::Unsupported`] when no platform feature is enabled, or the
/// backend's error when the audio server cannot be reached.
pub fn devices() -> Result<Vec<DeviceInfo>, Error> {
    platform::devices()
}

/// Returns the default device for `source`.
///
/// # Errors
///
/// Returns [`Error::NoDevice`] when the platform reports no device for the
/// source, and the same errors as [`devices`].
pub fn default_device(source: Source) -> Result<DeviceInfo, Error> {
    let devices = platform::devices()?;
    select(&devices, source, None).cloned()
}

/// Opens the default device for the source named in `spec`.
///
/// This is [`open_requested`] with no requested device, so the source's
/// default is opened.
///
/// # Errors
///
/// Returns the same errors as [`default_device`] and [`open_device`].
pub fn open(spec: &StreamSpec) -> Result<CaptureStream, Error> {
    open_requested(spec, None).map(|(stream, _)| stream)
}

/// Opens `spec`'s source on `requested`, or on that source's default.
///
/// The second value is `true` when the saved device was gone or named the
/// other source and the default opened instead, so a caller can tell the user
/// what is recording.
///
/// # Errors
///
/// Returns the same errors as [`devices`] and [`open_device`].
pub fn open_requested(
    spec: &StreamSpec,
    requested: Option<&DeviceId>,
) -> Result<(CaptureStream, bool), Error> {
    let devices = platform::devices()?;
    let (device, fell_back) = select_or_default(&devices, spec.source(), requested)?;
    let stream = open_device(device, spec)?;
    Ok((stream, fell_back))
}

/// Opens a specific capture device.
///
/// # Errors
///
/// Returns [`Error::WrongSource`] when `device` captures a different source
/// than `spec`, [`Error::DeviceFormat`] when the device cannot deliver the
/// requested rate and channel count, [`Error::UnsupportedSample`] when its
/// native sample type cannot be decoded, and the backend's error when the
/// stream cannot start.
pub fn open_device(
    device: &DeviceInfo,
    spec: &StreamSpec,
) -> Result<CaptureStream, Error> {
    if device.source() != spec.source() {
        return Err(Error::WrongSource {
            expected: spec.source(),
            actual: device.source(),
        });
    }
    let raw = platform::open(device, *spec)?;
    Ok(CaptureStream::new(raw, device.clone(), *spec))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn device(source: Source) -> DeviceInfo {
        DeviceInfo::new(
            DeviceId::new("test").unwrap(),
            "test device",
            source,
            true,
            48_000,
            2,
        )
    }

    #[test]
    fn open_device_rejects_a_source_mismatch_before_touching_the_platform() {
        let spec = StreamSpec::new(Source::SystemAudio, 48_000, 2).unwrap();
        let error = open_device(&device(Source::Microphone), &spec)
            .err()
            .unwrap();
        assert_eq!(
            error,
            Error::WrongSource {
                expected: Source::SystemAudio,
                actual: Source::Microphone,
            }
        );
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    #[test]
    fn a_target_without_a_backend_reports_unsupported() {
        assert_eq!(devices(), Err(Error::Unsupported));
        assert_eq!(default_device(Source::Microphone), Err(Error::Unsupported));
        let spec = StreamSpec::new(Source::Microphone, 48_000, 2).unwrap();
        assert_eq!(open(&spec).err(), Some(Error::Unsupported));
        assert_eq!(open_requested(&spec, None).err(), Some(Error::Unsupported));
        assert_eq!(
            open_device(&device(Source::Microphone), &spec).err(),
            Some(Error::Unsupported)
        );
    }
}
