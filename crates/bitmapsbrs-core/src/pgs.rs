//! Blu-ray Presentation Graphic Stream (PGS) segment parser and RLE decoder.
//!
//! Targets FFmpeg `libavcodec/pgssubdec.c`.

use crate::color::{ycbcr_to_rgba_bt709, SubtitleFormat, SubtitleFrame, SubtitleRect, MAX_SUBTITLE_DIM};
use crate::error::BitmapError;

/// Palette Definition Segment.
pub const SEG_PDS: u8 = 0x14;
/// Object Definition Segment.
pub const SEG_ODS: u8 = 0x15;
/// Presentation Composition Segment.
pub const SEG_PCS: u8 = 0x16;
/// Window Definition Segment.
pub const SEG_WDS: u8 = 0x17;
/// End of Display Set Segment.
pub const SEG_END: u8 = 0x80;

/// Maximum assembled ODS object payload size (16 MiB).
const MAX_ODS_PAYLOAD: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone)]
struct PgsPalette {
    entries: [[u8; 4]; 256],
}

impl Default for PgsPalette {
    fn default() -> Self {
        Self {
            entries: [[0, 0, 0, 0]; 256],
        }
    }
}

#[derive(Debug)]
#[allow(dead_code)]
struct PgsWindow {
    id: u8,
    x: u16,
    y: u16,
    width: u16,
    height: u16,
}

#[derive(Debug, Clone)]
struct PgsCompositionObject {
    object_id: u16,
    window_id: u8,
    x: u16,
    y: u16,
    crop: Option<(u16, u16, u16, u16)>,
}

#[derive(Debug, Clone, Default)]
struct PgsPresentation {
    width: u16,
    height: u16,
    palette_id: u8,
    composition_state: u8,
    objects: Vec<PgsCompositionObject>,
}

#[derive(Debug, Clone)]
struct PgsObject {
    width: u16,
    height: u16,
    rle_data: Vec<u8>,
    expected_len: usize,
    complete: bool,
}

/// Stateful Blu-ray PGS decoder handling multi-fragment ODS assembly.
#[derive(Debug, Default)]
pub struct PgsDecoder {
    palettes: Vec<(u8, PgsPalette)>,
    windows: Vec<PgsWindow>,
    objects: Vec<(u16, PgsObject)>,
    presentation: PgsPresentation,
    last_pts_90khz: u64,
}

impl PgsDecoder {
    /// Creates a new empty PGS decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Resets all cached palettes, windows, objects, and composition state.
    pub fn reset(&mut self) {
        self.palettes.clear();
        self.windows.clear();
        self.objects.clear();
        self.presentation = PgsPresentation::default();
        self.last_pts_90khz = 0;
    }

    /// Feeds a single raw PGS segment (without the 13-byte `PG` header).
    ///
    /// Returns `Ok(Some(frame))` when an `END` (`0x80`) segment completes a display set.
    pub fn push_segment(
        &mut self,
        seg_type: u8,
        payload: &[u8],
        pts_90khz: u64,
    ) -> Result<Option<SubtitleFrame>, BitmapError> {
        self.last_pts_90khz = pts_90khz;
        match seg_type {
            SEG_PDS => {
                self.parse_pds(payload)?;
                Ok(None)
            }
            SEG_ODS => {
                self.parse_ods(payload)?;
                Ok(None)
            }
            SEG_PCS => {
                self.parse_pcs(payload)?;
                Ok(None)
            }
            SEG_WDS => {
                self.parse_wds(payload)?;
                Ok(None)
            }
            SEG_END => Ok(Some(self.build_frame()?)),
            other => Err(BitmapError::InvalidSegmentType(other)),
        }
    }

    /// Parses a byte buffer containing one or more PGS segments.
    ///
    /// Accepts either `.sup` format (`b"PG"` + PTS + DTS + type + len + payload)
    /// or raw PES segment format (type + len + payload).
    pub fn push_stream(&mut self, mut data: &[u8]) -> Result<Vec<SubtitleFrame>, BitmapError> {
        let mut frames = Vec::new();
        while !data.is_empty() {
            let (pts, seg_type, seg_len, header_len) = if data.len() >= 13 && data[0] == b'P' && data[1] == b'G' {
                let pts = u32::from_be_bytes([data[2], data[3], data[4], data[5]]);
                let seg_type = data[10];
                let seg_len = usize::from(u16::from_be_bytes([data[11], data[12]]));
                (u64::from(pts), seg_type, seg_len, 13usize)
            } else if data.len() >= 3 {
                let seg_type = data[0];
                let seg_len = usize::from(u16::from_be_bytes([data[1], data[2]]));
                (self.last_pts_90khz, seg_type, seg_len, 3usize)
            } else {
                return Err(BitmapError::UnexpectedEof);
            };

            let end = header_len
                .checked_add(seg_len)
                .ok_or(BitmapError::PixelOverflow)?;
            if data.len() < end {
                return Err(BitmapError::UnexpectedEof);
            }
            let payload = &data[header_len..end];
            data = &data[end..];

            if let Some(frame) = self.push_segment(seg_type, payload, pts)? {
                frames.push(frame);
            }
        }
        Ok(frames)
    }

    fn parse_pds(&mut self, data: &[u8]) -> Result<(), BitmapError> {
        if data.len() < 2 {
            return Err(BitmapError::UnexpectedEof);
        }
        let palette_id = data[0];
        let _version = data[1];
        let mut palette = PgsPalette::default();
        let entries = &data[2..];
        let mut i = 0;
        while i + 5 <= entries.len() {
            let idx = usize::from(entries[i]);
            let y = entries[i + 1];
            let cr = entries[i + 2];
            let cb = entries[i + 3];
            let alpha = entries[i + 4];
            palette.entries[idx] = ycbcr_to_rgba_bt709(y, cr, cb, alpha);
            i += 5;
        }
        if let Some((_, existing)) = self.palettes.iter_mut().find(|(id, _)| *id == palette_id) {
            *existing = palette;
        } else {
            self.palettes.push((palette_id, palette));
        }
        Ok(())
    }

    fn parse_wds(&mut self, data: &[u8]) -> Result<(), BitmapError> {
        if data.is_empty() {
            return Err(BitmapError::UnexpectedEof);
        }
        let num_windows = usize::from(data[0]);
        let mut pos = 1;
        for _ in 0..num_windows {
            if pos + 9 > data.len() {
                return Err(BitmapError::UnexpectedEof);
            }
            let window_id = data[pos];
            let x = u16::from_be_bytes([data[pos + 1], data[pos + 2]]);
            let y = u16::from_be_bytes([data[pos + 3], data[pos + 4]]);
            let width = u16::from_be_bytes([data[pos + 5], data[pos + 6]]);
            let height = u16::from_be_bytes([data[pos + 7], data[pos + 8]]);
            let win = PgsWindow {
                id: window_id,
                x,
                y,
                width,
                height,
            };
            if let Some(existing) = self.windows.iter_mut().find(|w| w.id == window_id) {
                *existing = win;
            } else {
                self.windows.push(win);
            }
            pos += 9;
        }
        Ok(())
    }

    fn parse_pcs(&mut self, data: &[u8]) -> Result<(), BitmapError> {
        if data.len() < 11 {
            return Err(BitmapError::UnexpectedEof);
        }
        let width = u16::from_be_bytes([data[0], data[1]]);
        let height = u16::from_be_bytes([data[2], data[3]]);
        let _frame_rate = data[4];
        let _comp_num = u16::from_be_bytes([data[5], data[6]]);
        let comp_state = data[7];
        let _palette_update_flag = data[8];
        let palette_id = data[9];
        let num_objects = usize::from(data[10]);

        // Epoch start clears prior objects/windows.
        if comp_state == 0x80 {
            self.objects.clear();
            self.windows.clear();
        }

        let mut objects = Vec::with_capacity(num_objects);
        let mut pos = 11;
        for _ in 0..num_objects {
            if pos + 8 > data.len() {
                return Err(BitmapError::UnexpectedEof);
            }
            let object_id = u16::from_be_bytes([data[pos], data[pos + 1]]);
            let window_id = data[pos + 2];
            let cropped_flag = data[pos + 3];
            let x = u16::from_be_bytes([data[pos + 4], data[pos + 5]]);
            let y = u16::from_be_bytes([data[pos + 6], data[pos + 7]]);
            pos += 8;

            let crop = if (cropped_flag & 0x80) != 0 {
                if pos + 8 > data.len() {
                    return Err(BitmapError::UnexpectedEof);
                }
                let cx = u16::from_be_bytes([data[pos], data[pos + 1]]);
                let cy = u16::from_be_bytes([data[pos + 2], data[pos + 3]]);
                let cw = u16::from_be_bytes([data[pos + 4], data[pos + 5]]);
                let ch = u16::from_be_bytes([data[pos + 6], data[pos + 7]]);
                pos += 8;
                Some((cx, cy, cw, ch))
            } else {
                None
            };

            objects.push(PgsCompositionObject {
                object_id,
                window_id,
                x,
                y,
                crop,
            });
        }

        self.presentation = PgsPresentation {
            width,
            height,
            palette_id,
            composition_state: comp_state,
            objects,
        };
        Ok(())
    }

    fn parse_ods(&mut self, data: &[u8]) -> Result<(), BitmapError> {
        if data.len() < 4 {
            return Err(BitmapError::UnexpectedEof);
        }
        let object_id = u16::from_be_bytes([data[0], data[1]]);
        let _version = data[2];
        let seq_flag = data[3];
        let is_first = (seq_flag & 0x80) != 0;
        let is_last = (seq_flag & 0x40) != 0;

        if is_first {
            if data.len() < 11 {
                return Err(BitmapError::UnexpectedEof);
            }
            let data_len = ((usize::from(data[4]) << 16)
                | (usize::from(data[5]) << 8)
                | usize::from(data[6]))
            .saturating_sub(4);
            let width = u16::from_be_bytes([data[7], data[8]]);
            let height = u16::from_be_bytes([data[9], data[10]]);
            if width == 0 || height == 0 || width > MAX_SUBTITLE_DIM || height > MAX_SUBTITLE_DIM {
                return Err(BitmapError::DimensionsOutOfRange { width, height });
            }
            if data_len > MAX_ODS_PAYLOAD {
                return Err(BitmapError::InvalidData("ODS payload exceeds limit"));
            }
            let fragment = &data[11..];
            let mut rle_data = Vec::with_capacity(data_len.min(fragment.len().max(64)));
            rle_data.extend_from_slice(fragment);

            let obj = PgsObject {
                width,
                height,
                rle_data,
                expected_len: data_len,
                complete: is_last,
            };

            if let Some((_, existing)) = self.objects.iter_mut().find(|(id, _)| *id == object_id) {
                *existing = obj;
            } else {
                self.objects.push((object_id, obj));
            }
        } else {
            let fragment = &data[4..];
            let Some((_, obj)) = self.objects.iter_mut().find(|(id, _)| *id == object_id) else {
                return Err(BitmapError::InvalidData(
                    "continuation ODS without initial fragment",
                ));
            };
            if obj.rle_data.len().saturating_add(fragment.len()) > MAX_ODS_PAYLOAD {
                return Err(BitmapError::InvalidData("ODS continuation exceeds limit"));
            }
            obj.rle_data.extend_from_slice(fragment);
            if is_last || (obj.expected_len > 0 && obj.rle_data.len() >= obj.expected_len) {
                obj.complete = true;
            }
        }
        Ok(())
    }

    fn build_frame(&self) -> Result<SubtitleFrame, BitmapError> {
        let palette = self
            .palettes
            .iter()
            .find(|(id, _)| *id == self.presentation.palette_id)
            .map(|(_, p)| &p.entries);
        let default_palette = [[0u8; 4]; 256];
        let pal = palette.unwrap_or(&default_palette);

        let mut rects = Vec::with_capacity(self.presentation.objects.len());
        for comp in &self.presentation.objects {
            let Some((_, obj)) = self.objects.iter().find(|(id, _)| *id == comp.object_id) else {
                continue;
            };
            if !obj.complete {
                continue;
            }
            let rle_slice = if obj.expected_len > 0 && obj.expected_len <= obj.rle_data.len() {
                &obj.rle_data[..obj.expected_len]
            } else {
                &obj.rle_data
            };
            let full_rgba = decode_pgs_rle(rle_slice, obj.width, obj.height, pal)?;
            let _win = self.windows.iter().find(|w| w.id == comp.window_id);
            let _state = self.presentation.composition_state;

            if let Some((cx, cy, cw, ch)) = comp.crop {
                let cropped = crop_rgba(&full_rgba, obj.width, obj.height, cx, cy, cw, ch)?;
                rects.push(SubtitleRect {
                    x: comp.x,
                    y: comp.y,
                    width: cw,
                    height: ch,
                    rgba: cropped,
                });
            } else {
                rects.push(SubtitleRect {
                    x: comp.x,
                    y: comp.y,
                    width: obj.width,
                    height: obj.height,
                    rgba: full_rgba,
                });
            }
        }

        Ok(SubtitleFrame {
            width: self.presentation.width,
            height: self.presentation.height,
            pts_90khz: self.last_pts_90khz,
            rects,
            format: SubtitleFormat::Pgs,
        })
    }
}

/// Decodes a single PGS display set byte stream and returns the first completed frame.
pub fn decode_pgs_display_set(data: &[u8]) -> Result<SubtitleFrame, BitmapError> {
    let mut decoder = PgsDecoder::new();
    let frames = decoder.push_stream(data)?;
    frames
        .into_iter()
        .next()
        .ok_or(BitmapError::InvalidData("no END segment found in PGS stream"))
}

/// Bounds-checked Blu-ray PGS RLE decoder producing straight-alpha RGBA8 pixels.
pub fn decode_pgs_rle(
    data: &[u8],
    width: u16,
    height: u16,
    palette: &[[u8; 4]; 256],
) -> Result<Vec<u8>, BitmapError> {
    if width == 0 || height == 0 || width > MAX_SUBTITLE_DIM || height > MAX_SUBTITLE_DIM {
        return Err(BitmapError::DimensionsOutOfRange { width, height });
    }
    let w = usize::from(width);
    let h = usize::from(height);
    let total_pixels = w.checked_mul(h).ok_or(BitmapError::PixelOverflow)?;
    let total_bytes = total_pixels.checked_mul(4).ok_or(BitmapError::PixelOverflow)?;
    let mut out = vec![0u8; total_bytes];

    let mut pos = 0usize;
    let mut x = 0usize;
    let mut y = 0usize;

    while pos < data.len() && y < h {
        let code = data[pos];
        pos += 1;

        if code != 0 {
            if x < w {
                let px = palette[usize::from(code)];
                let off = (y * w + x) * 4;
                out[off..off + 4].copy_from_slice(&px);
                x += 1;
            }
            continue;
        }

        if pos >= data.len() {
            return Err(BitmapError::UnexpectedEof);
        }
        let b2 = data[pos];
        pos += 1;

        if b2 == 0 {
            // End of line: advance to start of next row (remaining pixels are already 0).
            x = 0;
            y += 1;
            continue;
        }

        let (run_len, color_idx) = if (b2 & 0xC0) == 0 {
            // 00 00xxxxxx -> run of color 0 (1..=63)
            (usize::from(b2 & 0x3F), 0u8)
        } else if (b2 & 0xC0) == 0x40 {
            // 00 01xxxxxx yyyyyyyy -> long run of color 0
            if pos >= data.len() {
                return Err(BitmapError::UnexpectedEof);
            }
            let b3 = data[pos];
            pos += 1;
            ((usize::from(b2 & 0x3F) << 8) | usize::from(b3), 0u8)
        } else if (b2 & 0xC0) == 0x80 {
            // 00 10xxxxxx cccccccc -> short run of color c
            if pos >= data.len() {
                return Err(BitmapError::UnexpectedEof);
            }
            let color = data[pos];
            pos += 1;
            (usize::from(b2 & 0x3F), color)
        } else {
            // 00 11xxxxxx yyyyyyyy cccccccc -> long run of color c
            if pos + 1 >= data.len() {
                return Err(BitmapError::UnexpectedEof);
            }
            let b3 = data[pos];
            let color = data[pos + 1];
            pos += 2;
            ((usize::from(b2 & 0x3F) << 8) | usize::from(b3), color)
        };

        let px = palette[usize::from(color_idx)];
        let max_run = w.saturating_sub(x);
        let draw = run_len.min(max_run);
        if draw > 0 {
            if color_idx != 0 || px != [0, 0, 0, 0] {
                let row_base = (y * w + x) * 4;
                let row_end = row_base + draw * 4;
                for dst_px in out[row_base..row_end].chunks_exact_mut(4) {
                    dst_px.copy_from_slice(&px);
                }
            }
            x += draw;
        }
    }

    Ok(out)
}

fn crop_rgba(
    src: &[u8],
    src_w: u16,
    src_h: u16,
    cx: u16,
    cy: u16,
    cw: u16,
    ch: u16,
) -> Result<Vec<u8>, BitmapError> {
    let sw = usize::from(src_w);
    let sh = usize::from(src_h);
    let x0 = usize::from(cx);
    let y0 = usize::from(cy);
    let w = usize::from(cw);
    let h = usize::from(ch);
    if x0.saturating_add(w) > sw || y0.saturating_add(h) > sh {
        return Err(BitmapError::InvalidData("crop rect out of bounds"));
    }
    let mut dst = vec![0u8; w.checked_mul(h).and_then(|v| v.checked_mul(4)).ok_or(BitmapError::PixelOverflow)?];
    for row in 0..h {
        let s_off = ((y0 + row) * sw + x0) * 4;
        let d_off = row * w * 4;
        dst[d_off..d_off + w * 4].copy_from_slice(&src[s_off..s_off + w * 4]);
    }
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rle_decodes_literals_and_runs() {
        let mut pal = [[0u8; 4]; 256];
        pal[1] = [255, 0, 0, 255];
        pal[2] = [0, 255, 0, 255];
        // Row 0: [1, 1, 2, 0] -> literal 1, literal 1, literal 2, 1x color 0, EOL
        // Row 1: [2, 2, 2, 2] -> 0x00 0x84 0x02, EOL
        let rle = [1, 1, 2, 0x00, 0x01, 0x00, 0x00, 0x00, 0x84, 0x02, 0x00, 0x00];
        let rgba = decode_pgs_rle(&rle, 4, 2, &pal).unwrap();
        assert_eq!(rgba.len(), 4 * 2 * 4);
        assert_eq!(&rgba[0..4], &pal[1]);
        assert_eq!(&rgba[4..8], &pal[1]);
        assert_eq!(&rgba[8..12], &pal[2]);
        assert_eq!(&rgba[12..16], &pal[0]);
        for col in 0..4 {
            assert_eq!(&rgba[(4 + col) * 4..(4 + col) * 4 + 4], &pal[2]);
        }
    }

    #[test]
    fn rle_rejects_truncated_escape() {
        let pal = [[0u8; 4]; 256];
        assert!(decode_pgs_rle(&[0x00], 2, 2, &pal).is_err());
        assert!(decode_pgs_rle(&[0x00, 0x82], 2, 2, &pal).is_err());
        assert!(decode_pgs_rle(&[0x00, 0xC1, 0x00], 2, 2, &pal).is_err());
    }

    #[test]
    fn rle_rejects_zero_dimensions() {
        let pal = [[0u8; 4]; 256];
        assert!(decode_pgs_rle(&[], 0, 10, &pal).is_err());
        assert!(decode_pgs_rle(&[], 10, 0, &pal).is_err());
    }
}
