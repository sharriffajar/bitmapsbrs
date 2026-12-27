//! Core pure-Rust engine for `bitmapsbrs`.
//! Targets FFmpeg surface: `libavcodec/pgssubdec.c, dvbsubdec.c, dvdsubdec.c`.

#![forbid(unsafe_code)]

/// Crate version string.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// FFmpeg rewrite map node ID.
pub const MAP_ID: &str = "sub-bitmap";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_present() {
        assert!(!VERSION.is_empty());
        assert_eq!(MAP_ID, "sub-bitmap");
    }
}
