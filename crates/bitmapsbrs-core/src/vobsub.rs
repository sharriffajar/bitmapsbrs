//! DVD VobSub (SPU) control sequence parser and 2-bit nibble RLE decoder.
//!
//! Targets FFmpeg `libavcodec/dvdsubdec.c`.

use crate::color::{SubtitleFormat, SubtitleFrame, SubtitleRect, MAX_SUBTITLE_DIM};
use crate::error::BitmapError;

/// Default DVD 16-color RGBA palette (grayscale ramp + standard highlight colors).
pub fn default_dvd_palette() -> [[u8; 4]; 16] {
    [
        [0, 0, 0, 255],       // 0: black
        [255, 255, 255, 255], // 1: white
        [128, 128, 128, 255], // 2: mid gray
        [255, 255, 0, 255],   // 3: yellow
        [255, 0, 0, 255],     // 4: red
        [0, 255, 0, 255],     // 5: green
        [0, 0, 255, 255],     // 6: blue
        [0, 255, 255, 255],   // 7: cyan
        [255, 0, 255, 255],   // 8: magenta
        [192, 192, 192, 255], // 9: light gray
        [64, 64, 64, 255],    // 10: dark gray
        [255, 165, 0, 255],   // 11: orange
        [128, 0, 0, 255],     // 12: maroon
        [0, 128, 0, 255],     // 13: dark green
        [0, 0, 128, 255],     // 14: navy
        [255, 255, 255, 255], // 15: white
    ]
}

/// Parses a VobSub `.idx` `palette: RRGGBB, ...` line into 16 RGBA colors.
pub fn parse_vobsub_idx_palette(line: &str) -> Result<[[u8; 4]; 16], BitmapError> {
    let trimmed = line.trim();
    let hex_list = trimmed
        .strip_prefix("palette:")
        .unwrap_or(trimmed)
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut palette = [[0u8, 0, 0, 255]; 16];
    let mut count = 0usize;
    for item in hex_list {
        if count >= 16 {
            break;
        }
        if item.len() != 6 {
            return Err(BitmapError::InvalidData("invalid hex color in VobSub palette"));
        }
        let rgb = u32::from_str_radix(item, 16)
            .map_err(|_| BitmapError::InvalidData("non-hex digit in VobSub palette"))?;
        palette[count] = [
            ((rgb >> 16) & 0xFF) as u8,
            ((rgb >> 8) & 0xFF) as u8,
            (rgb & 0xFF) as u8,
            255,
        ];
        count += 1;
    }
    if count < 16 {
        return Err(BitmapError::InvalidData("VobSub palette must contain 16 colors"));
    }
    Ok(palette)
}

/// Parsed DVD SPU control state.
#[derive(Debug, Clone, Default)]
pub struct VobSubControl {
    /// 4 color indices referencing the 16-entry DVD palette (`[c0, c1, c2, c3]`).
    pub color_indices: [u8; 4],
    /// 4 alpha values scaled from 4-bit contrast (`0..=255`).
    pub alpha: [u8; 4],
    /// Display area bounds `(x1, x2, y1, y2)` inclusive.
    pub area: (u16, u16, u16, u16),
    /// Byte offset of top (even) field RLE data.
    pub top_field_offset: usize,
    /// Byte offset of bottom (odd) field RLE data.
    pub bottom_field_offset: usize,
    /// Start display timestamp offset in 90 kHz ticks.
    pub start_pts_offset: u64,
    /// Stop display timestamp offset in 90 kHz ticks.
    pub stop_pts_offset: u64,
    /// True if `FSTA_DSP` forced display was signaled.
    pub forced: bool,
}

/// Decodes a single DVD VobSub SPU packet into a [`SubtitleFrame`].
pub fn decode_vobsub_spu(
    data: &[u8],
    palette_16: &[[u8; 4]; 16],
) -> Result<SubtitleFrame, BitmapError> {
    if data.len() < 4 {
        return Err(BitmapError::UnexpectedEof);
    }
    let spu_size = usize::from(u16::from_be_bytes([data[0], data[1]]));
    let control_offset = usize::from(u16::from_be_bytes([data[2], data[3]]));
    if spu_size < 4 || spu_size > data.len() {
        return Err(BitmapError::InvalidData("invalid SPU packet size"));
    }
    if control_offset < 4 || control_offset >= spu_size {
        return Err(BitmapError::InvalidData("invalid SPU control sequence offset"));
    }

    let spu = &data[..spu_size];
    let ctrl = parse_control_sequence(spu, control_offset)?;

    let (x1, x2, y1, y2) = ctrl.area;
    if x2 < x1 || y2 < y1 {
        return Err(BitmapError::InvalidData("invalid SPU display area"));
    }
    let width = x2 - x1 + 1;
    let height = y2 - y1 + 1;
    if width == 0 || height == 0 || width > MAX_SUBTITLE_DIM || height > MAX_SUBTITLE_DIM {
        return Err(BitmapError::DimensionsOutOfRange { width, height });
    }
    if ctrl.top_field_offset >= spu.len() || ctrl.bottom_field_offset >= spu.len() {
        return Err(BitmapError::InvalidData("SPU field offset out of bounds"));
    }

    let w = usize::from(width);
    let h = usize::from(height);
    let total_pixels = w.checked_mul(h).ok_or(BitmapError::PixelOverflow)?;
    let mut indices = vec![0u8; total_pixels];

    // Top field covers even rows (0, 2, 4, ...).
    let top_slice = &spu[ctrl.top_field_offset..control_offset.min(spu.len())];
    decode_vobsub_rle_field(top_slice, &mut indices, w, h, 0)?;

    // Bottom field covers odd rows (1, 3, 5, ...).
    let bot_end = if ctrl.bottom_field_offset < control_offset {
        control_offset
    } else {
        spu.len()
    };
    let bot_slice = &spu[ctrl.bottom_field_offset..bot_end];
    decode_vobsub_rle_field(bot_slice, &mut indices, w, h, 1)?;

    // Build 4-entry local RGBA palette from SET_COLOR and SET_CONTR.
    let mut local_pal = [[0u8; 4]; 4];
    for i in 0..4 {
        let idx = usize::from(ctrl.color_indices[i] & 0x0F);
        let base = palette_16[idx];
        local_pal[i] = [base[0], base[1], base[2], ctrl.alpha[i]];
    }

    let mut rgba = vec![0u8; total_pixels.checked_mul(4).ok_or(BitmapError::PixelOverflow)?];
    for (i, &px_idx) in indices.iter().enumerate() {
        let c = local_pal[usize::from(px_idx & 0x03)];
        let off = i * 4;
        rgba[off..off + 4].copy_from_slice(&c);
    }

    Ok(SubtitleFrame {
        width: 720,
        height: 480,
        pts_90khz: ctrl.start_pts_offset,
        rects: vec![SubtitleRect {
            x: x1,
            y: y1,
            width,
            height,
            rgba,
        }],
        format: SubtitleFormat::VobSub,
    })
}

fn parse_control_sequence(spu: &[u8], start_offset: usize) -> Result<VobSubControl, BitmapError> {
    let mut ctrl = VobSubControl {
        color_indices: [0, 1, 2, 3],
        alpha: [0, 255, 255, 255],
        ..VobSubControl::default()
    };

    let mut offset = start_offset;
    for _ in 0..64 {
        if offset + 4 > spu.len() {
            return Err(BitmapError::UnexpectedEof);
        }
        let date = u16::from_be_bytes([spu[offset], spu[offset + 1]]);
        let next_offset = usize::from(u16::from_be_bytes([spu[offset + 2], spu[offset + 3]]));
        let mut pos = offset + 4;
        let pts_offset = u64::from(date) * 1024;

        while pos < spu.len() {
            let cmd = spu[pos];
            pos += 1;
            match cmd {
                0x00 => {
                    // FSTA_DSP (forced start display)
                    ctrl.forced = true;
                    ctrl.start_pts_offset = pts_offset;
                }
                0x01 => {
                    // STA_DSP (start display)
                    ctrl.start_pts_offset = pts_offset;
                }
                0x02 => {
                    // STP_DSP (stop display)
                    ctrl.stop_pts_offset = pts_offset;
                }
                0x03 => {
                    // SET_COLOR: e2, e1, p, b nibbles -> index [b, p, e1, e2]
                    if pos + 2 > spu.len() {
                        return Err(BitmapError::UnexpectedEof);
                    }
                    let b0 = spu[pos];
                    let b1 = spu[pos + 1];
                    pos += 2;
                    ctrl.color_indices = [b1 & 0x0F, (b1 >> 4) & 0x0F, b0 & 0x0F, (b0 >> 4) & 0x0F];
                }
                0x04 => {
                    // SET_CONTR: e2, e1, p, b alpha nibbles scaled 0..=15 -> 0..=255
                    if pos + 2 > spu.len() {
                        return Err(BitmapError::UnexpectedEof);
                    }
                    let b0 = spu[pos];
                    let b1 = spu[pos + 1];
                    pos += 2;
                    ctrl.alpha = [
                        (b1 & 0x0F) * 17,
                        ((b1 >> 4) & 0x0F) * 17,
                        (b0 & 0x0F) * 17,
                        ((b0 >> 4) & 0x0F) * 17,
                    ];
                }
                0x05 => {
                    // SET_DAREA: x1, x2, y1, y2 (each 12 bits)
                    if pos + 6 > spu.len() {
                        return Err(BitmapError::UnexpectedEof);
                    }
                    let b = &spu[pos..pos + 6];
                    pos += 6;
                    let x1 = (u16::from(b[0]) << 4) | u16::from(b[1] >> 4);
                    let x2 = (u16::from(b[1] & 0x0F) << 8) | u16::from(b[2]);
                    let y1 = (u16::from(b[3]) << 4) | u16::from(b[4] >> 4);
                    let y2 = (u16::from(b[4] & 0x0F) << 8) | u16::from(b[5]);
                    ctrl.area = (x1, x2, y1, y2);
                }
                0x06 => {
                    // SET_DSPXA: top and bottom field offsets
                    if pos + 4 > spu.len() {
                        return Err(BitmapError::UnexpectedEof);
                    }
                    ctrl.top_field_offset = usize::from(u16::from_be_bytes([spu[pos], spu[pos + 1]]));
                    ctrl.bottom_field_offset =
                        usize::from(u16::from_be_bytes([spu[pos + 2], spu[pos + 3]]));
                    pos += 4;
                }
                0x07 => {
                    // CHG_COLCON: 2-byte size including length field
                    if pos + 2 > spu.len() {
                        return Err(BitmapError::UnexpectedEof);
                    }
                    let len = usize::from(u16::from_be_bytes([spu[pos], spu[pos + 1]]));
                    if len < 2 || pos + len > spu.len() {
                        return Err(BitmapError::InvalidData("invalid CHG_COLCON length"));
                    }
                    pos += len;
                }
                0xFF => break,
                _ => return Err(BitmapError::InvalidData("unknown VobSub control command")),
            }
        }

        if next_offset == offset || next_offset >= spu.len() {
            break;
        }
        offset = next_offset;
    }

    Ok(ctrl)
}

struct NibbleReader<'a> {
    data: &'a [u8],
    nibble_pos: usize,
}

impl<'a> NibbleReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            nibble_pos: 0,
        }
    }

    fn read_nibble(&mut self) -> Option<u32> {
        let byte_idx = self.nibble_pos / 2;
        if byte_idx >= self.data.len() {
            return None;
        }
        let b = self.data[byte_idx];
        let val = if (self.nibble_pos & 1) == 0 {
            (b >> 4) & 0x0F
        } else {
            b & 0x0F
        };
        self.nibble_pos += 1;
        Some(u32::from(val))
    }

    fn align_byte(&mut self) {
        if (self.nibble_pos & 1) != 0 {
            self.nibble_pos += 1;
        }
    }
}

/// Decodes one interlaced DVD VobSub 2-bit nibble RLE field into `indices`.
pub fn decode_vobsub_rle_field(
    data: &[u8],
    indices: &mut [u8],
    width: usize,
    height: usize,
    first_row: usize,
) -> Result<(), BitmapError> {
    let mut nr = NibbleReader::new(data);
    let mut y = first_row;

    while y < height {
        let mut x = 0usize;
        while x < width {
            let Some(mut v) = nr.read_nibble() else {
                return Ok(());
            };
            if v < 4 {
                v = (v << 4) | nr.read_nibble().ok_or(BitmapError::UnexpectedEof)?;
                if v < 16 {
                    v = (v << 4) | nr.read_nibble().ok_or(BitmapError::UnexpectedEof)?;
                    if v < 64 {
                        v = (v << 4) | nr.read_nibble().ok_or(BitmapError::UnexpectedEof)?;
                    }
                }
            }

            let color = (v & 0x03) as u8;
            let raw_len = (v >> 2) as usize;
            let run_len = if raw_len == 0 {
                width - x
            } else {
                raw_len.min(width - x)
            };

            let row_base = y * width + x;
            for i in 0..run_len {
                indices[row_base + i] = color;
            }
            x += run_len;
        }
        nr.align_byte();
        y = y.saturating_add(2);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_idx_palette_valid() {
        let line = "palette: 000000, ffffff, 808080, ffff00, ff0000, 00ff00, 0000ff, 00ffff, ff00ff, c0c0c0, 404040, ffa500, 800000, 008000, 000080, 112233";
        let pal = parse_vobsub_idx_palette(line).unwrap();
        assert_eq!(pal[0], [0, 0, 0, 255]);
        assert_eq!(pal[1], [255, 255, 255, 255]);
        assert_eq!(pal[15], [0x11, 0x22, 0x33, 255]);
    }

    #[test]
    fn reject_short_spu() {
        let pal = default_dvd_palette();
        assert!(decode_vobsub_spu(&[0x00, 0x02], &pal).is_err());
    }
}
