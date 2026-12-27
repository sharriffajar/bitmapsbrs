//! DVB Subtitling (ETSI EN 300 743) segment parser and pixel-data decoder.
//!
//! Targets FFmpeg `libavcodec/dvbsubdec.c`.

use crate::color::{
    ycbcr_to_rgba_bt601, SubtitleFormat, SubtitleFrame, SubtitleRect, MAX_SUBTITLE_DIM,
};
use crate::error::BitmapError;

/// DVB subtitle sync byte.
pub const DVB_SYNC_BYTE: u8 = 0x0F;
/// Page Composition Segment.
pub const DVB_SEG_PAGE: u8 = 0x10;
/// Region Composition Segment.
pub const DVB_SEG_REGION: u8 = 0x11;
/// CLUT Definition Segment.
pub const DVB_SEG_CLUT: u8 = 0x12;
/// Object Data Segment.
pub const DVB_SEG_OBJECT: u8 = 0x13;
/// End of Display Set Segment.
pub const DVB_SEG_END: u8 = 0x80;

#[derive(Debug, Clone)]
struct DvbPageRegion {
    region_id: u8,
    x: u16,
    y: u16,
}

#[derive(Debug, Clone, Default)]
struct DvbPage {
    regions: Vec<DvbPageRegion>,
}

#[derive(Debug, Clone)]
struct DvbRegionObject {
    object_id: u16,
    x: u16,
    y: u16,
}

#[derive(Debug, Clone)]
struct DvbRegion {
    region_id: u8,
    width: u16,
    height: u16,
    depth: u8,
    clut_id: u8,
    fill_flag: bool,
    bg_pixel: u8,
    objects: Vec<DvbRegionObject>,
}

#[derive(Debug, Clone)]
struct DvbClut {
    clut_id: u8,
    entries_2bit: [[u8; 4]; 4],
    entries_4bit: [[u8; 4]; 16],
    entries_8bit: [[u8; 4]; 256],
}

impl DvbClut {
    fn new(clut_id: u8) -> Self {
        Self {
            clut_id,
            entries_2bit: [[0; 4]; 4],
            entries_4bit: [[0; 4]; 16],
            entries_8bit: [[0; 4]; 256],
        }
    }

    fn rgba_for(&self, depth: u8, idx: u8) -> [u8; 4] {
        match depth {
            2 => self.entries_2bit[usize::from(idx & 0x03)],
            4 => self.entries_4bit[usize::from(idx & 0x0F)],
            _ => self.entries_8bit[usize::from(idx)],
        }
    }
}

#[derive(Debug, Clone)]
struct DvbObject {
    object_id: u16,
    top_field: Vec<u8>,
    bottom_field: Vec<u8>,
}

/// Stateful DVB-SUB decoder implementing page/region/CLUT/object composition.
#[derive(Debug, Default)]
pub struct DvbSubDecoder {
    page: DvbPage,
    regions: Vec<DvbRegion>,
    cluts: Vec<DvbClut>,
    objects: Vec<DvbObject>,
    canvas_width: u16,
    canvas_height: u16,
}

impl DvbSubDecoder {
    /// Creates a new DVB-SUB decoder with a default 720x576 PAL canvas.
    pub fn new() -> Self {
        Self {
            page: DvbPage::default(),
            regions: Vec::new(),
            cluts: Vec::new(),
            objects: Vec::new(),
            canvas_width: 720,
            canvas_height: 576,
        }
    }

    /// Creates a DVB-SUB decoder with explicit canvas dimensions.
    pub fn with_canvas(width: u16, height: u16) -> Self {
        let mut d = Self::new();
        d.canvas_width = width;
        d.canvas_height = height;
        d
    }

    /// Resets decoder state.
    pub fn reset(&mut self) {
        self.page.regions.clear();
        self.regions.clear();
        self.cluts.clear();
        self.objects.clear();
    }

    /// Decodes a DVB-SUB packet buffer containing sync-prefixed segments.
    ///
    /// Returns `Ok(Some(frame))` when an End of Display Set (`0x80`) segment is reached.
    pub fn push_stream(&mut self, mut data: &[u8]) -> Result<Vec<SubtitleFrame>, BitmapError> {
        // Skip optional PES subtitle header (data_identifier 0x20, stream_id 0x00).
        if data.len() >= 2 && data[0] == 0x20 && data[1] == 0x00 {
            data = &data[2..];
        }

        let mut frames = Vec::new();
        while !data.is_empty() {
            if data[0] == 0xFF {
                // Stuffing byte terminates DVB subtitle data.
                break;
            }
            if data[0] != DVB_SYNC_BYTE {
                return Err(BitmapError::InvalidData("missing DVB sync byte 0x0F"));
            }
            if data.len() < 6 {
                return Err(BitmapError::UnexpectedEof);
            }
            let seg_type = data[1];
            let _page_id = u16::from_be_bytes([data[2], data[3]]);
            let seg_len = usize::from(u16::from_be_bytes([data[4], data[5]]));
            let end = 6usize.checked_add(seg_len).ok_or(BitmapError::PixelOverflow)?;
            if data.len() < end {
                return Err(BitmapError::UnexpectedEof);
            }
            let payload = &data[6..end];
            data = &data[end..];

            if let Some(frame) = self.push_segment(seg_type, payload)? {
                frames.push(frame);
            }
        }
        Ok(frames)
    }

    /// Feeds a single DVB-SUB segment payload.
    pub fn push_segment(
        &mut self,
        seg_type: u8,
        payload: &[u8],
    ) -> Result<Option<SubtitleFrame>, BitmapError> {
        match seg_type {
            DVB_SEG_PAGE => {
                self.parse_page(payload)?;
                Ok(None)
            }
            DVB_SEG_REGION => {
                self.parse_region(payload)?;
                Ok(None)
            }
            DVB_SEG_CLUT => {
                self.parse_clut(payload)?;
                Ok(None)
            }
            DVB_SEG_OBJECT => {
                self.parse_object(payload)?;
                Ok(None)
            }
            DVB_SEG_END => Ok(Some(self.build_frame()?)),
            other => Err(BitmapError::InvalidSegmentType(other)),
        }
    }

    fn parse_page(&mut self, data: &[u8]) -> Result<(), BitmapError> {
        if data.len() < 2 {
            return Err(BitmapError::UnexpectedEof);
        }
        let _timeout = data[0];
        let page_state = (data[1] >> 2) & 0x03;
        if page_state == 0x02 {
            // Mode change clears previous acquisition state.
            self.regions.clear();
            self.cluts.clear();
            self.objects.clear();
        }
        let mut regions = Vec::new();
        let mut pos = 2;
        while pos + 6 <= data.len() {
            let region_id = data[pos];
            // data[pos + 1] is reserved.
            let x = u16::from_be_bytes([data[pos + 2], data[pos + 3]]);
            let y = u16::from_be_bytes([data[pos + 4], data[pos + 5]]);
            regions.push(DvbPageRegion { region_id, x, y });
            pos += 6;
        }
        self.page.regions = regions;
        Ok(())
    }

    fn parse_region(&mut self, data: &[u8]) -> Result<(), BitmapError> {
        if data.len() < 10 {
            return Err(BitmapError::UnexpectedEof);
        }
        let region_id = data[0];
        let fill_flag = (data[1] & 0x08) != 0;
        let width = u16::from_be_bytes([data[2], data[3]]);
        let height = u16::from_be_bytes([data[4], data[5]]);
        if width == 0 || height == 0 || width > MAX_SUBTITLE_DIM || height > MAX_SUBTITLE_DIM {
            return Err(BitmapError::DimensionsOutOfRange { width, height });
        }
        let depth_code = (data[6] >> 2) & 0x07;
        let depth = match depth_code {
            1 => 2,
            2 => 4,
            3 => 8,
            other => return Err(BitmapError::UnsupportedDepth(other)),
        };
        let clut_id = data[7];
        let bg_8bit = data[8];
        let bg_4bit = (data[9] >> 4) & 0x0F;
        let bg_2bit = (data[9] >> 2) & 0x03;
        let bg_pixel = match depth {
            2 => bg_2bit,
            4 => bg_4bit,
            _ => bg_8bit,
        };

        let mut objects = Vec::new();
        let mut pos = 10;
        while pos + 6 <= data.len() {
            let object_id = u16::from_be_bytes([data[pos], data[pos + 1]]);
            let object_type = (data[pos + 2] >> 6) & 0x03;
            let x = u16::from_be_bytes([data[pos + 2] & 0x0F, data[pos + 3]]);
            let y = u16::from_be_bytes([data[pos + 4] & 0x0F, data[pos + 5]]);
            pos += 6;
            if object_type == 0x01 || object_type == 0x02 {
                // Character object has 2 extra bytes (fg/bg pixel codes).
                if pos + 2 > data.len() {
                    return Err(BitmapError::UnexpectedEof);
                }
                pos += 2;
            }
            objects.push(DvbRegionObject { object_id, x, y });
        }

        let region = DvbRegion {
            region_id,
            width,
            height,
            depth,
            clut_id,
            fill_flag,
            bg_pixel,
            objects,
        };

        if let Some(existing) = self.regions.iter_mut().find(|r| r.region_id == region_id) {
            *existing = region;
        } else {
            self.regions.push(region);
        }
        Ok(())
    }

    fn parse_clut(&mut self, data: &[u8]) -> Result<(), BitmapError> {
        if data.len() < 2 {
            return Err(BitmapError::UnexpectedEof);
        }
        let clut_id = data[0];
        let mut clut = self
            .cluts
            .iter()
            .find(|c| c.clut_id == clut_id)
            .cloned()
            .unwrap_or_else(|| DvbClut::new(clut_id));

        let mut pos = 2;
        while pos + 2 <= data.len() {
            let entry_id = usize::from(data[pos]);
            let flags = data[pos + 1];
            pos += 2;

            let is_2bit = (flags & 0x80) != 0;
            let is_4bit = (flags & 0x40) != 0;
            let is_8bit = (flags & 0x20) != 0;
            let full_range = (flags & 0x01) != 0;

            let rgba = if full_range {
                if pos + 4 > data.len() {
                    return Err(BitmapError::UnexpectedEof);
                }
                let y = data[pos];
                let cr = data[pos + 1];
                let cb = data[pos + 2];
                let t = data[pos + 3];
                pos += 4;
                ycbcr_to_rgba_bt601(y, cr, cb, 255 - t)
            } else {
                if pos + 2 > data.len() {
                    return Err(BitmapError::UnexpectedEof);
                }
                let v = u16::from_be_bytes([data[pos], data[pos + 1]]);
                pos += 2;
                let y = ((v >> 10) & 0x3F) as u8;
                let y = (y << 2) | (y >> 4);
                let cr = ((v >> 6) & 0x0F) as u8;
                let cr = (cr << 4) | cr;
                let cb = ((v >> 2) & 0x0F) as u8;
                let cb = (cb << 4) | cb;
                let t = (v & 0x03) as u8;
                let alpha = 255 - (t * 85);
                ycbcr_to_rgba_bt601(y, cr, cb, alpha)
            };

            if is_2bit && entry_id < 4 {
                clut.entries_2bit[entry_id] = rgba;
            }
            if is_4bit && entry_id < 16 {
                clut.entries_4bit[entry_id] = rgba;
            }
            if is_8bit && entry_id < 256 {
                clut.entries_8bit[entry_id] = rgba;
            }
        }

        if let Some(existing) = self.cluts.iter_mut().find(|c| c.clut_id == clut_id) {
            *existing = clut;
        } else {
            self.cluts.push(clut);
        }
        Ok(())
    }

    fn parse_object(&mut self, data: &[u8]) -> Result<(), BitmapError> {
        if data.len() < 3 {
            return Err(BitmapError::UnexpectedEof);
        }
        let object_id = u16::from_be_bytes([data[0], data[1]]);
        let coding_method = (data[2] >> 2) & 0x03;
        if coding_method != 0 {
            // Only pixel-data objects (0x00) are decoded into bitmaps.
            return Ok(());
        }
        if data.len() < 7 {
            return Err(BitmapError::UnexpectedEof);
        }
        let top_len = usize::from(u16::from_be_bytes([data[3], data[4]]));
        let bot_len = usize::from(u16::from_be_bytes([data[5], data[6]]));
        let top_end = 7usize.checked_add(top_len).ok_or(BitmapError::PixelOverflow)?;
        let bot_end = top_end.checked_add(bot_len).ok_or(BitmapError::PixelOverflow)?;
        if data.len() < bot_end {
            return Err(BitmapError::UnexpectedEof);
        }
        let top_field = data[7..top_end].to_vec();
        let bottom_field = data[top_end..bot_end].to_vec();

        let obj = DvbObject {
            object_id,
            top_field,
            bottom_field,
        };
        if let Some(existing) = self.objects.iter_mut().find(|o| o.object_id == object_id) {
            *existing = obj;
        } else {
            self.objects.push(obj);
        }
        Ok(())
    }

    fn build_frame(&self) -> Result<SubtitleFrame, BitmapError> {
        let mut rects = Vec::with_capacity(self.page.regions.len());

        for pr in &self.page.regions {
            let Some(region) = self.regions.iter().find(|r| r.region_id == pr.region_id) else {
                continue;
            };
            let w = usize::from(region.width);
            let h = usize::from(region.height);
            let pixels = w.checked_mul(h).ok_or(BitmapError::PixelOverflow)?;
            let mut indices = if region.fill_flag {
                vec![region.bg_pixel; pixels]
            } else {
                vec![0u8; pixels]
            };

            for ro in &region.objects {
                let Some(obj) = self.objects.iter().find(|o| o.object_id == ro.object_id) else {
                    continue;
                };
                decode_dvb_pixel_block(
                    &obj.top_field,
                    &mut indices,
                    w,
                    h,
                    usize::from(ro.x),
                    usize::from(ro.y),
                    false,
                    region.depth,
                )?;
                let bottom_src = if obj.bottom_field.is_empty() {
                    &obj.top_field
                } else {
                    &obj.bottom_field
                };
                decode_dvb_pixel_block(
                    bottom_src,
                    &mut indices,
                    w,
                    h,
                    usize::from(ro.x),
                    usize::from(ro.y),
                    true,
                    region.depth,
                )?;
            }

            let default_clut = DvbClut::new(region.clut_id);
            let clut = self
                .cluts
                .iter()
                .find(|c| c.clut_id == region.clut_id)
                .unwrap_or(&default_clut);

            let mut rgba = vec![0u8; pixels.checked_mul(4).ok_or(BitmapError::PixelOverflow)?];
            for (dst_px, &idx) in rgba.chunks_exact_mut(4).zip(indices.iter()) {
                let c = clut.rgba_for(region.depth, idx);
                dst_px.copy_from_slice(&c);
            }

            rects.push(SubtitleRect {
                x: pr.x,
                y: pr.y,
                width: region.width,
                height: region.height,
                rgba,
            });
        }

        Ok(SubtitleFrame {
            width: self.canvas_width,
            height: self.canvas_height,
            pts_90khz: 0,
            rects,
            format: SubtitleFormat::DvbSub,
        })
    }
}

/// Decodes a DVB-SUB packet stream and returns the first completed subtitle frame.
pub fn decode_dvbsub_packet(data: &[u8]) -> Result<SubtitleFrame, BitmapError> {
    let mut decoder = DvbSubDecoder::new();
    let frames = decoder.push_stream(data)?;
    frames
        .into_iter()
        .next()
        .ok_or(BitmapError::InvalidData("no END segment found in DVB-SUB packet"))
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_pos: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_pos: 0,
        }
    }

    fn read_bits(&mut self, count: u8) -> Result<u32, BitmapError> {
        if count == 8 && self.bit_pos == 0 {
            if self.byte_pos >= self.data.len() {
                return Err(BitmapError::UnexpectedEof);
            }
            let b = self.data[self.byte_pos];
            self.byte_pos += 1;
            return Ok(u32::from(b));
        }
        let mut val = 0u32;
        for _ in 0..count {
            if self.byte_pos >= self.data.len() {
                return Err(BitmapError::UnexpectedEof);
            }
            let bit = (self.data[self.byte_pos] >> (7 - self.bit_pos)) & 1;
            val = (val << 1) | u32::from(bit);
            self.bit_pos += 1;
            if self.bit_pos == 8 {
                self.bit_pos = 0;
                self.byte_pos += 1;
            }
        }
        Ok(val)
    }

    fn align_byte(&mut self) {
        if self.bit_pos != 0 {
            self.bit_pos = 0;
            self.byte_pos += 1;
        }
    }

    fn remaining_bytes(&self) -> usize {
        self.data.len().saturating_sub(self.byte_pos)
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_dvb_pixel_block(
    data: &[u8],
    dst: &mut [u8],
    stride: usize,
    height: usize,
    start_x: usize,
    start_y: usize,
    is_bottom_field: bool,
    depth: u8,
) -> Result<(), BitmapError> {
    let mut pos = 0usize;
    let mut x = start_x;
    let mut y = start_y + usize::from(is_bottom_field);

    let mut map_2_to_4: [u8; 4] = [0x00, 0x07, 0x08, 0x0F];
    let mut map_2_to_8: [u8; 4] = [0x00, 0x77, 0x88, 0xFF];
    let mut map_4_to_8: [u8; 16] = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD,
        0xEE, 0xFF,
    ];

    while pos < data.len() {
        let data_type = data[pos];
        pos += 1;
        match data_type {
            0x10 => {
                // 2-bit pixel code string
                let mut br = BitReader::new(&data[pos..]);
                loop {
                    let bits = br.read_bits(2)?;
                    let (run, color) = if bits != 0 {
                        (1usize, bits as u8)
                    } else if br.read_bits(1)? == 1 {
                        let run = (br.read_bits(3)? + 3) as usize;
                        let c = br.read_bits(2)? as u8;
                        (run, c)
                    } else if br.read_bits(1)? == 1 {
                        (1usize, 0u8)
                    } else {
                        match br.read_bits(2)? {
                            0 => break, // end of 2-bit pixel string
                            1 => (2usize, 0u8),
                            2 => {
                                let run = (br.read_bits(4)? + 12) as usize;
                                let c = br.read_bits(2)? as u8;
                                (run, c)
                            }
                            _ => {
                                let run = (br.read_bits(8)? + 29) as usize;
                                let c = br.read_bits(2)? as u8;
                                (run, c)
                            }
                        }
                    };
                    let mapped = match depth {
                        4 => map_2_to_4[usize::from(color & 0x03)],
                        8 => map_2_to_8[usize::from(color & 0x03)],
                        _ => color,
                    };
                    write_run(dst, stride, height, &mut x, y, run, mapped);
                }
                br.align_byte();
                pos = pos.saturating_add(br.byte_pos);
            }
            0x11 => {
                // 4-bit pixel code string
                let mut br = BitReader::new(&data[pos..]);
                loop {
                    let bits = br.read_bits(4)?;
                    let (run, color) = if bits != 0 {
                        (1usize, bits as u8)
                    } else if br.read_bits(1)? == 0 {
                        let r = br.read_bits(3)?;
                        if r == 0 {
                            break; // end of 4-bit pixel string
                        }
                        ((r + 2) as usize, 0u8)
                    } else if br.read_bits(1)? == 0 {
                        let run = (br.read_bits(2)? + 4) as usize;
                        let c = br.read_bits(4)? as u8;
                        (run, c)
                    } else {
                        match br.read_bits(2)? {
                            0 => (1usize, 0u8),
                            1 => (2usize, 0u8),
                            2 => {
                                let run = (br.read_bits(4)? + 9) as usize;
                                let c = br.read_bits(4)? as u8;
                                (run, c)
                            }
                            _ => {
                                let run = (br.read_bits(8)? + 25) as usize;
                                let c = br.read_bits(4)? as u8;
                                (run, c)
                            }
                        }
                    };
                    let mapped = if depth == 8 {
                        map_4_to_8[usize::from(color & 0x0F)]
                    } else {
                        color
                    };
                    write_run(dst, stride, height, &mut x, y, run, mapped);
                }
                br.align_byte();
                pos = pos.saturating_add(br.byte_pos);
            }
            0x12 => {
                // 8-bit pixel code string
                let mut br = BitReader::new(&data[pos..]);
                loop {
                    let byte = br.read_bits(8)? as u8;
                    let (run, color) = if byte != 0 {
                        (1usize, byte)
                    } else if br.read_bits(1)? == 0 {
                        let r = br.read_bits(7)?;
                        if r == 0 {
                            break; // end of 8-bit pixel string
                        }
                        (r as usize, 0u8)
                    } else {
                        let run = br.read_bits(7)? as usize;
                        let c = br.read_bits(8)? as u8;
                        (run, c)
                    };
                    write_run(dst, stride, height, &mut x, y, run, color);
                    if br.remaining_bytes() == 0 && br.bit_pos == 0 {
                        break;
                    }
                }
                br.align_byte();
                pos = pos.saturating_add(br.byte_pos);
            }
            0x20 => {
                // 2-to-4 bit map table
                if pos + 2 > data.len() {
                    return Err(BitmapError::UnexpectedEof);
                }
                map_2_to_4[0] = (data[pos] >> 4) & 0x0F;
                map_2_to_4[1] = data[pos] & 0x0F;
                map_2_to_4[2] = (data[pos + 1] >> 4) & 0x0F;
                map_2_to_4[3] = data[pos + 1] & 0x0F;
                pos += 2;
            }
            0x21 => {
                // 2-to-8 bit map table
                if pos + 4 > data.len() {
                    return Err(BitmapError::UnexpectedEof);
                }
                map_2_to_8.copy_from_slice(&data[pos..pos + 4]);
                pos += 4;
            }
            0x22 => {
                // 4-to-8 bit map table
                if pos + 16 > data.len() {
                    return Err(BitmapError::UnexpectedEof);
                }
                map_4_to_8.copy_from_slice(&data[pos..pos + 16]);
                pos += 16;
            }
            0xF0 => {
                // End of object line (step by 2 for interlaced field).
                x = start_x;
                y = y.saturating_add(2);
            }
            _ => {
                // Unknown data_type ends block safely.
                break;
            }
        }
    }
    Ok(())
}

#[inline(always)]
fn write_run(
    dst: &mut [u8],
    stride: usize,
    height: usize,
    x: &mut usize,
    y: usize,
    run: usize,
    color: u8,
) {
    if y >= height || *x >= stride {
        return;
    }
    let count = run.min(stride - *x);
    let base = y * stride + *x;
    dst[base..base + count].fill(color);
    *x += count;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_missing_sync_byte() {
        assert!(decode_dvbsub_packet(&[0x00, 0x10, 0x00, 0x00, 0x00, 0x00]).is_err());
    }

    #[test]
    fn reject_truncated_segment() {
        assert!(decode_dvbsub_packet(&[DVB_SYNC_BYTE, DVB_SEG_PAGE, 0x00, 0x01, 0x00, 0x10]).is_err());
    }
}
