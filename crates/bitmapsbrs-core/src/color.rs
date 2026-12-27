//! Color conversion helpers and decoded subtitle frame types.

/// Maximum width or height allowed for a single decoded subtitle bitmap.
pub const MAX_SUBTITLE_DIM: u16 = 4096;

/// Source format of a decoded subtitle frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleFormat {
    /// Blu-ray Presentation Graphic Stream (PGS).
    Pgs,
    /// Digital Video Broadcasting Subtitling (DVB-SUB).
    DvbSub,
    /// DVD VobSub (SPU).
    VobSub,
}

/// A decoded subtitle rectangle with straight-alpha RGBA8 pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleRect {
    /// Horizontal offset on the composition canvas in pixels.
    pub x: u16,
    /// Vertical offset on the composition canvas in pixels.
    pub y: u16,
    /// Rectangle width in pixels.
    pub width: u16,
    /// Rectangle height in pixels.
    pub height: u16,
    /// Straight-alpha RGBA8 pixels (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

/// A complete decoded subtitle presentation frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleFrame {
    /// Logical canvas width in pixels.
    pub width: u16,
    /// Logical canvas height in pixels.
    pub height: u16,
    /// Presentation timestamp in 90 kHz clock ticks.
    pub pts_90khz: u64,
    /// Decoded subtitle rectangles for this frame.
    pub rects: Vec<SubtitleRect>,
    /// Subtitle format that produced this frame.
    pub format: SubtitleFormat,
}

#[inline]
fn clamp_u8(v: i32) -> u8 {
    if v < 0 {
        0
    } else if v > 255 {
        255
    } else {
        v as u8
    }
}

/// Converts limited-range BT.709 YCrCb + alpha to straight-alpha RGBA8.
///
/// Uses fixed-point integer arithmetic matching standard HD Blu-ray PGS conversion.
#[inline]
pub fn ycbcr_to_rgba_bt709(y: u8, cr: u8, cb: u8, a: u8) -> [u8; 4] {
    let c = (i32::from(y) - 16).max(0);
    let d = i32::from(cb) - 128;
    let e = i32::from(cr) - 128;

    let y_term = 298 * c;
    let r = clamp_u8((y_term + 459 * e + 128) >> 8);
    let g = clamp_u8((y_term - 55 * d - 136 * e + 128) >> 8);
    let b = clamp_u8((y_term + 541 * d + 128) >> 8);
    [r, g, b, a]
}

/// Converts limited-range BT.601 YCrCb + alpha to straight-alpha RGBA8.
///
/// Used for SD DVB-SUB and DVD VobSub palettes.
#[inline]
pub fn ycbcr_to_rgba_bt601(y: u8, cr: u8, cb: u8, a: u8) -> [u8; 4] {
    let c = (i32::from(y) - 16).max(0);
    let d = i32::from(cb) - 128;
    let e = i32::from(cr) - 128;

    let y_term = 298 * c;
    let r = clamp_u8((y_term + 409 * e + 128) >> 8);
    let g = clamp_u8((y_term - 100 * d - 208 * e + 128) >> 8);
    let b = clamp_u8((y_term + 516 * d + 128) >> 8);
    [r, g, b, a]
}

/// Converts straight-alpha RGBA8 to limited-range BT.709 YCbCr.
#[inline]
pub fn rgba_to_ycbcr_bt709(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let ri = i32::from(r);
    let gi = i32::from(g);
    let bi = i32::from(b);
    let y = clamp_u8(((47 * ri + 157 * gi + 16 * bi + 128) >> 8) + 16);
    let cb = clamp_u8(((-26 * ri - 87 * gi + 112 * bi + 128) >> 8) + 128);
    let cr = clamp_u8(((112 * ri - 102 * gi - 10 * bi + 128) >> 8) + 128);
    (y, cb, cr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bt709_white_and_black() {
        assert_eq!(ycbcr_to_rgba_bt709(235, 128, 128, 255), [255, 255, 255, 255]);
        assert_eq!(ycbcr_to_rgba_bt709(16, 128, 128, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn bt601_white_and_black() {
        assert_eq!(ycbcr_to_rgba_bt601(235, 128, 128, 255), [255, 255, 255, 255]);
        assert_eq!(ycbcr_to_rgba_bt601(16, 128, 128, 128), [0, 0, 0, 128]);
    }

    #[test]
    fn bt709_clamps_out_of_range() {
        let p = ycbcr_to_rgba_bt709(255, 255, 0, 200);
        assert_eq!(p[0], 255);
        assert_eq!(p[3], 200);
    }
}
