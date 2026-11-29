//! Platforms other than macOS and Windows: everything is refused.

super::stub::refusing_desktop!(Unsupported, super::PlatformError::Unsupported);
