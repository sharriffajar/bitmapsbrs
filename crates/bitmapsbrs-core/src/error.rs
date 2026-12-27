//! Error types for `bitmapsbrs-core`.

use std::fmt;

/// Errors returned by bitmap subtitle decoders and compositors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BitmapError {
    /// Input slice ended before a required field or run was complete.
    UnexpectedEof,
    /// Encountered an unknown or unsupported segment type.
    InvalidSegmentType(u8),
    /// Malformed stream structure or invalid field value.
    InvalidData(&'static str),
    /// Palette or CLUT index fell outside the valid range.
    PaletteIndexOutOfBounds(usize),
    /// Subtitle width or height exceeded safe decoder limits.
    DimensionsOutOfRange { width: u16, height: u16 },
    /// Decoded pixel count or coordinate arithmetic overflowed.
    PixelOverflow,
    /// Unsupported DVB pixel depth or coding method.
    UnsupportedDepth(u8),
    /// Destination frame buffer was smaller than required.
    BufferTooSmall { needed: usize, got: usize },
}

impl fmt::Display for BitmapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => write!(f, "unexpected end of bitmap subtitle data"),
            Self::InvalidSegmentType(t) => write!(f, "invalid segment type: 0x{t:02x}"),
            Self::InvalidData(msg) => write!(f, "invalid subtitle data: {msg}"),
            Self::PaletteIndexOutOfBounds(idx) => {
                write!(f, "palette index out of bounds: {idx}")
            }
            Self::DimensionsOutOfRange { width, height } => {
                write!(f, "subtitle dimensions out of range: {width}x{height}")
            }
            Self::PixelOverflow => write!(f, "pixel count overflow"),
            Self::UnsupportedDepth(d) => write!(f, "unsupported pixel depth: {d}"),
            Self::BufferTooSmall { needed, got } => {
                write!(f, "buffer too small: needed {needed} bytes, got {got}")
            }
        }
    }
}

impl std::error::Error for BitmapError {}
