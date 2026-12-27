use std::time::Instant;

use bitmapsbrs_core::{
    blend_frame_onto_rgba, blend_rect_onto_nv12, blend_rect_onto_rgba, blend_rect_onto_yuv420p,
    decode_dvbsub_packet, decode_pgs_display_set, decode_vobsub_spu, default_dvd_palette,
    ycbcr_to_rgba_bt601, ycbcr_to_rgba_bt709, AlphaMode,
};

struct BitWriter {
    bytes: Vec<u8>,
    cur: u8,
    bits: u8,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            cur: 0,
            bits: 0,
        }
    }

    fn write_bits(&mut self, value: u32, count: u8) {
        for i in (0..count).rev() {
            let bit = ((value >> i) & 1) as u8;
            self.cur = (self.cur << 1) | bit;
            self.bits += 1;
            if self.bits == 8 {
                self.bytes.push(self.cur);
                self.cur = 0;
                self.bits = 0;
            }
        }
    }

    fn align_byte(&mut self) {
        if self.bits != 0 {
            self.cur <<= 8 - self.bits;
            self.bytes.push(self.cur);
            self.cur = 0;
            self.bits = 0;
        }
    }
}

fn push_pgs_seg(dst: &mut Vec<u8>, pts: u32, seg_type: u8, payload: &[u8]) {
    dst.extend_from_slice(b"PG");
    dst.extend_from_slice(&pts.to_be_bytes());
    dst.extend_from_slice(&0u32.to_be_bytes());
    dst.push(seg_type);
    dst.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    dst.extend_from_slice(payload);
}

fn encode_pgs_rle(indices: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for y in 0..height {
        let mut x = 0;
        while x < width {
            let c = indices[y * width + x];
            let mut run = 1usize;
            while x + run < width && indices[y * width + x + run] == c && run < 16383 {
                run += 1;
            }
            if c == 0 {
                if run <= 63 {
                    out.push(0x00);
                    out.push(run as u8);
                } else {
                    out.push(0x00);
                    out.push(0x40 | ((run >> 8) as u8));
                    out.push((run & 0xFF) as u8);
                }
            } else if run == 1 {
                out.push(c);
            } else if run <= 63 {
                out.push(0x00);
                out.push(0x80 | (run as u8));
                out.push(c);
            } else {
                out.push(0x00);
                out.push(0xC0 | ((run >> 8) as u8));
                out.push((run & 0xFF) as u8);
                out.push(c);
            }
            x += run;
        }
        out.push(0x00);
        out.push(0x00);
    }
    out
}

fn build_synthetic_pgs(width: u16, height: u16, split_ods: bool) -> (Vec<u8>, Vec<u8>) {
    let pal_ycbcr: [(u8, u8, u8, u8, u8); 4] = [
        (0, 16, 128, 128, 0),
        (1, 235, 128, 128, 255),
        (2, 200, 146, 40, 255),
        (3, 82, 240, 90, 180),
    ];
    let mut pal_rgba = [[0u8; 4]; 256];
    for &(idx, y, cr, cb, a) in &pal_ycbcr {
        pal_rgba[usize::from(idx)] = ycbcr_to_rgba_bt709(y, cr, cb, a);
    }

    let w = usize::from(width);
    let h = usize::from(height);
    let mut indices = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            indices[y * w + x] = if y < 2 || y >= h - 2 || x < 2 || x >= w - 2 {
                1
            } else if ((x / 4) + (y / 4)) % 2 == 0 {
                2
            } else {
                3
            };
        }
    }

    let mut expected = Vec::with_capacity(w * h * 4);
    for &idx in &indices {
        expected.extend_from_slice(&pal_rgba[usize::from(idx)]);
    }

    let mut stream = Vec::new();
    let mut pcs = vec![0u8; 19];
    pcs[0..2].copy_from_slice(&1920u16.to_be_bytes());
    pcs[2..4].copy_from_slice(&1080u16.to_be_bytes());
    pcs[4] = 0x10;
    pcs[7] = 0x80;
    pcs[9] = 0;
    pcs[10] = 1;
    pcs[11..13].copy_from_slice(&0u16.to_be_bytes());
    pcs[15..17].copy_from_slice(&120u16.to_be_bytes());
    pcs[17..19].copy_from_slice(&880u16.to_be_bytes());
    push_pgs_seg(&mut stream, 90_000, 0x16, &pcs);

    let mut wds = vec![1, 0];
    wds.extend_from_slice(&120u16.to_be_bytes());
    wds.extend_from_slice(&880u16.to_be_bytes());
    wds.extend_from_slice(&width.to_be_bytes());
    wds.extend_from_slice(&height.to_be_bytes());
    push_pgs_seg(&mut stream, 90_000, 0x17, &wds);

    let mut pds = vec![0u8, 0u8];
    for &(idx, y, cr, cb, a) in &pal_ycbcr {
        pds.extend_from_slice(&[idx, y, cr, cb, a]);
    }
    push_pgs_seg(&mut stream, 90_000, 0x14, &pds);

    let rle = encode_pgs_rle(&indices, w, h);
    let total_len = (4 + rle.len()) as u32;
    if split_ods && rle.len() > 8 {
        let mid = rle.len() / 2;
        let mut ods1 = vec![0, 0, 0, 0x80];
        ods1.push(((total_len >> 16) & 0xFF) as u8);
        ods1.push(((total_len >> 8) & 0xFF) as u8);
        ods1.push((total_len & 0xFF) as u8);
        ods1.extend_from_slice(&width.to_be_bytes());
        ods1.extend_from_slice(&height.to_be_bytes());
        ods1.extend_from_slice(&rle[..mid]);
        push_pgs_seg(&mut stream, 90_000, 0x15, &ods1);

        let mut ods2 = vec![0, 0, 0, 0x40];
        ods2.extend_from_slice(&rle[mid..]);
        push_pgs_seg(&mut stream, 90_000, 0x15, &ods2);
    } else {
        let mut ods = vec![0, 0, 0, 0xC0];
        ods.push(((total_len >> 16) & 0xFF) as u8);
        ods.push(((total_len >> 8) & 0xFF) as u8);
        ods.push((total_len & 0xFF) as u8);
        ods.extend_from_slice(&width.to_be_bytes());
        ods.extend_from_slice(&height.to_be_bytes());
        ods.extend_from_slice(&rle);
        push_pgs_seg(&mut stream, 90_000, 0x15, &ods);
    }

    push_pgs_seg(&mut stream, 90_000, 0x80, &[]);
    (stream, expected)
}

/// Builds a realistic sparse anti-aliased PGS subtitle with cropping and 2 composition objects.
fn build_realistic_pgs_aa(width: u16, height: u16) -> (Vec<u8>, Vec<u8>) {
    let w = usize::from(width);
    let h = usize::from(height);
    let mut pal_rgba = [[0u8; 4]; 256];
    let mut pds = vec![0u8, 0u8];
    // 0: transparent, 1..=15: anti-aliased white alpha ramp, 16: drop shadow
    pds.extend_from_slice(&[0, 16, 128, 128, 0]);
    for a_step in 1u8..=15 {
        let alpha = a_step.saturating_mul(17);
        pal_rgba[usize::from(a_step)] = ycbcr_to_rgba_bt709(235, 128, 128, alpha);
        pds.extend_from_slice(&[a_step, 235, 128, 128, alpha]);
    }
    pal_rgba[16] = ycbcr_to_rgba_bt709(16, 128, 128, 160);
    pds.extend_from_slice(&[16, 16, 128, 128, 160]);

    // Sparse glyph-like bitmap (mostly transparent index 0).
    let mut indices = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let in_glyph_band = (14..h.saturating_sub(14)).contains(&y);
            let col_mod = x % 24;
            if in_glyph_band && (4..18).contains(&col_mod) {
                let edge_dist = (y - 14)
                    .min(h.saturating_sub(15) - y)
                    .min(col_mod - 4)
                    .min(17 - col_mod);
                indices[y * w + x] = if edge_dist == 0 {
                    6
                } else if edge_dist == 1 {
                    11
                } else {
                    15
                };
            } else if in_glyph_band && (6..20).contains(&col_mod) && y >= 16 {
                indices[y * w + x] = 16; // drop shadow
            }
        }
    }

    // Cropped region: (16, 8, width-32, height-16)
    let (cx, cy, cw, ch) = (16usize, 8usize, w - 32, h - 16);
    let mut expected_cropped = Vec::with_capacity(cw * ch * 4);
    for y in cy..cy + ch {
        for x in cx..cx + cw {
            expected_cropped.extend_from_slice(&pal_rgba[usize::from(indices[y * w + x])]);
        }
    }

    let mut stream = Vec::new();
    // PCS with 1 cropped object
    let mut pcs = vec![0u8; 27];
    pcs[0..2].copy_from_slice(&1920u16.to_be_bytes());
    pcs[2..4].copy_from_slice(&1080u16.to_be_bytes());
    pcs[4] = 0x10;
    pcs[7] = 0x80;
    pcs[9] = 0;
    pcs[10] = 1;
    pcs[11..13].copy_from_slice(&0u16.to_be_bytes());
    pcs[13] = 0;
    pcs[14] = 0x80; // cropped
    pcs[15..17].copy_from_slice(&768u16.to_be_bytes());
    pcs[17..19].copy_from_slice(&920u16.to_be_bytes());
    pcs[19..21].copy_from_slice(&(cx as u16).to_be_bytes());
    pcs[21..23].copy_from_slice(&(cy as u16).to_be_bytes());
    pcs[23..25].copy_from_slice(&(cw as u16).to_be_bytes());
    pcs[25..27].copy_from_slice(&(ch as u16).to_be_bytes());
    push_pgs_seg(&mut stream, 180_000, 0x16, &pcs);
    push_pgs_seg(&mut stream, 180_000, 0x14, &pds);

    let rle = encode_pgs_rle(&indices, w, h);
    let total_len = (4 + rle.len()) as u32;
    let mut ods = vec![0, 0, 0, 0xC0];
    ods.push(((total_len >> 16) & 0xFF) as u8);
    ods.push(((total_len >> 8) & 0xFF) as u8);
    ods.push((total_len & 0xFF) as u8);
    ods.extend_from_slice(&width.to_be_bytes());
    ods.extend_from_slice(&height.to_be_bytes());
    ods.extend_from_slice(&rle);
    push_pgs_seg(&mut stream, 180_000, 0x15, &ods);
    push_pgs_seg(&mut stream, 180_000, 0x80, &[]);
    (stream, expected_cropped)
}

fn push_dvb_seg(dst: &mut Vec<u8>, seg_type: u8, payload: &[u8]) {
    dst.push(0x0F);
    dst.push(seg_type);
    dst.extend_from_slice(&1u16.to_be_bytes());
    dst.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    dst.extend_from_slice(payload);
}

fn encode_dvb_field(indices: &[u8], width: usize, height: usize, first_row: usize, depth: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut y = first_row;
    while y < height {
        match depth {
            2 => {
                out.push(0x10);
                let mut bw = BitWriter::new();
                for x in 0..width {
                    let c = indices[y * width + x] & 0x03;
                    if c != 0 {
                        bw.write_bits(u32::from(c), 2);
                    } else {
                        bw.write_bits(0b00_01, 4);
                    }
                }
                bw.write_bits(0b00_00_00, 6);
                bw.align_byte();
                out.extend_from_slice(&bw.bytes);
            }
            4 => {
                out.push(0x11);
                let mut bw = BitWriter::new();
                for x in 0..width {
                    let c = indices[y * width + x] & 0x0F;
                    if c != 0 {
                        bw.write_bits(u32::from(c), 4);
                    } else {
                        bw.write_bits(0b0000_1100, 8);
                    }
                }
                bw.write_bits(0b0000_0000, 8);
                bw.align_byte();
                out.extend_from_slice(&bw.bytes);
            }
            _ => {
                out.push(0x12);
                let mut bw = BitWriter::new();
                for x in 0..width {
                    let c = indices[y * width + x];
                    if c != 0 {
                        bw.write_bits(u32::from(c), 8);
                    } else {
                        bw.write_bits(0x00, 8);
                        bw.write_bits(0x01, 8);
                    }
                }
                bw.write_bits(0x00, 8);
                bw.write_bits(0x00, 8);
                bw.align_byte();
                out.extend_from_slice(&bw.bytes);
            }
        }
        out.push(0xF0);
        y += 2;
    }
    out
}

fn build_synthetic_dvb(width: u16, height: u16, depth: u8) -> (Vec<u8>, Vec<u8>) {
    let w = usize::from(width);
    let h = usize::from(height);
    let colors: [(u8, u8, u8, u8, u8); 4] = [
        (0, 16, 128, 128, 255),
        (1, 235, 128, 128, 0),
        (2, 180, 128, 220, 0),
        (3, 120, 220, 90, 64),
    ];
    let mut pal = [[0u8; 4]; 256];
    for &(idx, y, cr, cb, t) in &colors {
        pal[usize::from(idx)] = ycbcr_to_rgba_bt601(y, cr, cb, 255 - t);
    }

    let mut indices = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            indices[y * w + x] = ((x + y) % 4) as u8;
        }
    }
    let mut expected = Vec::with_capacity(w * h * 4);
    for &idx in &indices {
        expected.extend_from_slice(&pal[usize::from(idx)]);
    }

    let mut pkt = Vec::new();
    let mut page = vec![10, 0x08];
    page.push(0);
    page.push(0);
    page.extend_from_slice(&40u16.to_be_bytes());
    page.extend_from_slice(&60u16.to_be_bytes());
    push_dvb_seg(&mut pkt, 0x10, &page);

    let depth_code = match depth {
        2 => 1u8,
        4 => 2u8,
        _ => 3u8,
    };
    let mut reg = vec![0u8, 0x00];
    reg.extend_from_slice(&width.to_be_bytes());
    reg.extend_from_slice(&height.to_be_bytes());
    reg.push((depth_code << 5) | (depth_code << 2));
    reg.push(0);
    reg.push(0);
    reg.push(0);
    reg.extend_from_slice(&1u16.to_be_bytes());
    reg.extend_from_slice(&0u16.to_be_bytes());
    reg.extend_from_slice(&0u16.to_be_bytes());
    push_dvb_seg(&mut pkt, 0x11, &reg);

    let mut clut = vec![0u8, 0u8];
    for &(idx, y, cr, cb, t) in &colors {
        clut.push(idx);
        clut.push(0xE1);
        clut.extend_from_slice(&[y, cr, cb, t]);
    }
    push_dvb_seg(&mut pkt, 0x12, &clut);

    let top = encode_dvb_field(&indices, w, h, 0, depth);
    let bot = encode_dvb_field(&indices, w, h, 1, depth);
    let mut obj = Vec::new();
    obj.extend_from_slice(&1u16.to_be_bytes());
    obj.push(0x00);
    obj.extend_from_slice(&(top.len() as u16).to_be_bytes());
    obj.extend_from_slice(&(bot.len() as u16).to_be_bytes());
    obj.extend_from_slice(&top);
    obj.extend_from_slice(&bot);
    push_dvb_seg(&mut pkt, 0x13, &obj);
    push_dvb_seg(&mut pkt, 0x80, &[]);
    (pkt, expected)
}

fn build_multi_region_dvb(depth: u8) -> Vec<u8> {
    let (w, h) = (128u16, 24u16);
    let indices: Vec<u8> = (0..(w as usize * h as usize))
        .map(|i| ((i % 7) % 4) as u8)
        .collect();
    let top = encode_dvb_field(&indices, w as usize, h as usize, 0, depth);
    let bot = encode_dvb_field(&indices, w as usize, h as usize, 1, depth);

    let mut pkt = Vec::new();
    // Page with 2 regions stacked vertically
    let mut page = vec![15, 0x08];
    page.extend_from_slice(&[0, 0]);
    page.extend_from_slice(&100u16.to_be_bytes());
    page.extend_from_slice(&420u16.to_be_bytes());
    page.extend_from_slice(&[1, 0]);
    page.extend_from_slice(&100u16.to_be_bytes());
    page.extend_from_slice(&460u16.to_be_bytes());
    push_dvb_seg(&mut pkt, 0x10, &page);

    let depth_code = match depth {
        2 => 1u8,
        4 => 2u8,
        _ => 3u8,
    };
    for region_id in [0u8, 1u8] {
        let mut reg = vec![region_id, 0x00];
        reg.extend_from_slice(&w.to_be_bytes());
        reg.extend_from_slice(&h.to_be_bytes());
        reg.push((depth_code << 5) | (depth_code << 2));
        reg.push(0);
        reg.push(0);
        reg.push(0);
        reg.extend_from_slice(&(u16::from(region_id) + 1).to_be_bytes());
        reg.extend_from_slice(&0u16.to_be_bytes());
        reg.extend_from_slice(&0u16.to_be_bytes());
        push_dvb_seg(&mut pkt, 0x11, &reg);
    }

    let mut clut = vec![0u8, 0u8];
    for (idx, y, cr, cb, t) in [
        (0u8, 16u8, 128u8, 128u8, 255u8),
        (1, 235, 128, 128, 0),
        (2, 180, 128, 220, 48),
        (3, 120, 220, 90, 96),
    ] {
        clut.extend_from_slice(&[idx, 0xE1, y, cr, cb, t]);
    }
    push_dvb_seg(&mut pkt, 0x12, &clut);

    for obj_id in [1u16, 2u16] {
        let mut obj = Vec::new();
        obj.extend_from_slice(&obj_id.to_be_bytes());
        obj.push(0x00);
        obj.extend_from_slice(&(top.len() as u16).to_be_bytes());
        obj.extend_from_slice(&(bot.len() as u16).to_be_bytes());
        obj.extend_from_slice(&top);
        obj.extend_from_slice(&bot);
        push_dvb_seg(&mut pkt, 0x13, &obj);
    }
    push_dvb_seg(&mut pkt, 0x80, &[]);
    pkt
}

fn encode_vobsub_field(indices: &[u8], width: usize, height: usize, first_row: usize) -> Vec<u8> {
    let mut nibbles = Vec::new();
    let mut y = first_row;
    while y < height {
        let mut x = 0;
        while x < width {
            let c = indices[y * width + x] & 0x03;
            let mut run = 1usize;
            while x + run < width && (indices[y * width + x + run] & 0x03) == c && run < 63 {
                run += 1;
            }
            let code = (run << 2) | usize::from(c);
            if run <= 3 {
                nibbles.push(code as u8);
            } else if run <= 15 {
                nibbles.push(((code >> 4) & 0x0F) as u8);
                nibbles.push((code & 0x0F) as u8);
            } else {
                nibbles.push(((code >> 8) & 0x0F) as u8);
                nibbles.push(((code >> 4) & 0x0F) as u8);
                nibbles.push((code & 0x0F) as u8);
            }
            x += run;
        }
        if (nibbles.len() & 1) != 0 {
            nibbles.push(0);
        }
        y += 2;
    }
    let mut bytes = Vec::with_capacity(nibbles.len() / 2);
    for pair in nibbles.chunks_exact(2) {
        bytes.push((pair[0] << 4) | pair[1]);
    }
    bytes
}

fn build_synthetic_vobsub(width: u16, height: u16, forced_multi_ctrl: bool) -> (Vec<u8>, Vec<u8>) {
    let palette_16 = default_dvd_palette();
    let color_map = [0usize, 1, 3, 4];
    let alpha_nibbles = [0u8, 15, 15, 10];

    let w = usize::from(width);
    let h = usize::from(height);
    let mut indices = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            indices[y * w + x] = if y == 0 || y == h - 1 || x == 0 || x == w - 1 {
                1
            } else if (x / 2 + y) % 2 == 0 {
                2
            } else {
                3
            };
        }
    }

    let mut expected = Vec::with_capacity(w * h * 4);
    for &idx in &indices {
        let base = palette_16[color_map[usize::from(idx)]];
        expected.extend_from_slice(&[base[0], base[1], base[2], alpha_nibbles[usize::from(idx)] * 17]);
    }

    let top = encode_vobsub_field(&indices, w, h, 0);
    let bot = encode_vobsub_field(&indices, w, h, 1);

    let top_off = 4usize;
    let bot_off = top_off + top.len();
    let ctrl_off = bot_off + bot.len();

    let x1 = 10u16;
    let x2 = x1 + width - 1;
    let y1 = 20u16;
    let y2 = y1 + height - 1;

    let mut ctrl = Vec::new();
    ctrl.extend_from_slice(&0u16.to_be_bytes());
    ctrl.extend_from_slice(&(ctrl_off as u16).to_be_bytes()); // placeholder next_off
    ctrl.push(if forced_multi_ctrl { 0x00 } else { 0x01 }); // FSTA_DSP or STA_DSP
    ctrl.push(0x03);
    ctrl.push((color_map[3] as u8) << 4 | (color_map[2] as u8));
    ctrl.push((color_map[1] as u8) << 4 | (color_map[0] as u8));
    ctrl.push(0x04);
    ctrl.push((alpha_nibbles[3] << 4) | alpha_nibbles[2]);
    ctrl.push((alpha_nibbles[1] << 4) | alpha_nibbles[0]);
    ctrl.push(0x05);
    ctrl.push((x1 >> 4) as u8);
    ctrl.push((((x1 & 0x0F) << 4) | (x2 >> 8)) as u8);
    ctrl.push((x2 & 0xFF) as u8);
    ctrl.push((y1 >> 4) as u8);
    ctrl.push((((y1 & 0x0F) << 4) | (y2 >> 8)) as u8);
    ctrl.push((y2 & 0xFF) as u8);
    ctrl.push(0x06);
    ctrl.extend_from_slice(&(top_off as u16).to_be_bytes());
    ctrl.extend_from_slice(&(bot_off as u16).to_be_bytes());
    ctrl.push(0xFF);

    if forced_multi_ctrl {
        let stop_off = ctrl_off + ctrl.len();
        ctrl[2..4].copy_from_slice(&(stop_off as u16).to_be_bytes());
        ctrl.extend_from_slice(&180u16.to_be_bytes()); // stop date
        ctrl.extend_from_slice(&(stop_off as u16).to_be_bytes());
        ctrl.push(0x02); // STP_DSP
        ctrl.push(0xFF);
    }

    let spu_size = ctrl_off + ctrl.len();
    let mut spu = Vec::with_capacity(spu_size);
    spu.extend_from_slice(&(spu_size as u16).to_be_bytes());
    spu.extend_from_slice(&(ctrl_off as u16).to_be_bytes());
    spu.extend_from_slice(&top);
    spu.extend_from_slice(&bot);
    spu.extend_from_slice(&ctrl);
    (spu, expected)
}

fn main() {
    println!(
        "bitmapsbrs corpus & optimization suite (map node: {})",
        bitmapsbrs_core::MAP_ID
    );
    println!("Target FFmpeg surface: libavcodec/pgssubdec.c, dvbsubdec.c, dvdsubdec.c");

    // 1. Baseline round-trip tests
    let (pgs_single, pgs_expected) = build_synthetic_pgs(64, 24, false);
    let pgs_frame = decode_pgs_display_set(&pgs_single).expect("decode PGS single");
    assert_eq!(pgs_frame.rects[0].rgba, pgs_expected);
    println!("[PASS] PGS single-fragment ODS round-trip (64x24, pixel-exact)");

    let (pgs_multi, _) = build_synthetic_pgs(64, 24, true);
    let pgs_multi_frame = decode_pgs_display_set(&pgs_multi).expect("decode PGS multi");
    assert_eq!(pgs_multi_frame.rects[0].rgba, pgs_expected);
    println!("[PASS] PGS multi-fragment ODS round-trip (64x24, pixel-exact)");

    let mut dvb_samples = Vec::new();
    for depth in [2u8, 4, 8] {
        let (pkt, expected) = build_synthetic_dvb(32, 16, depth);
        let frame = decode_dvbsub_packet(&pkt).expect("decode DVB-SUB");
        assert_eq!(frame.rects[0].rgba, expected);
        println!("[PASS] DVB-SUB {depth}-bit round-trip (32x16, pixel-exact)");
        if depth == 4 {
            dvb_samples = pkt;
        }
    }

    let (spu, vob_expected) = build_synthetic_vobsub(48, 20, false);
    let pal = default_dvd_palette();
    let vob_frame = decode_vobsub_spu(&spu, &pal).expect("decode VobSub");
    assert_eq!(vob_frame.rects[0].rgba, vob_expected);
    println!("[PASS] VobSub 2-bit nibble RLE round-trip (48x20, pixel-exact)");

    // 2. Rich realistic corpus tests
    let (pgs_aa, pgs_aa_expected) = build_realistic_pgs_aa(384, 72);
    let pgs_aa_frame = decode_pgs_display_set(&pgs_aa).expect("decode PGS AA cropped");
    assert_eq!(pgs_aa_frame.rects.len(), 1);
    assert_eq!(pgs_aa_frame.rects[0].width, 352);
    assert_eq!(pgs_aa_frame.rects[0].height, 56);
    assert_eq!(pgs_aa_frame.rects[0].rgba, pgs_aa_expected);
    println!("[PASS] PGS realistic AA cropped glyph bitmap (384x72 -> 352x56, pixel-exact)");

    let dvb_multi_8 = build_multi_region_dvb(8);
    let dvb_multi_frame = decode_dvbsub_packet(&dvb_multi_8).expect("decode multi-region DVB 8b");
    assert_eq!(dvb_multi_frame.rects.len(), 2);
    println!("[PASS] DVB-SUB multi-region 8-bit (2x 128x24 regions)");

    let (spu_multi, spu_multi_expected) = build_synthetic_vobsub(240, 48, true);
    let vob_multi_frame = decode_vobsub_spu(&spu_multi, &pal).expect("decode multi-ctrl VobSub");
    assert_eq!(vob_multi_frame.rects[0].rgba, spu_multi_expected);
    println!("[PASS] VobSub multi-control sequence (240x48, FSTA_DSP + STP_DSP, pixel-exact)");

    // 3. Compositor checks (RGBA, NV12, YUV420P)
    let mut rgba_canvas = vec![0u8; 1920 * 1080 * 4];
    blend_frame_onto_rgba(&mut rgba_canvas, 1920, 1080, &pgs_aa_frame, AlphaMode::Straight)
        .expect("blend RGBA");
    let mut y_plane = vec![16u8; 1920 * 1080];
    let mut uv_plane = vec![128u8; 960 * 540 * 2];
    blend_rect_onto_nv12(
        &mut y_plane,
        &mut uv_plane,
        1920,
        1080,
        &pgs_aa_frame.rects[0],
        AlphaMode::Straight,
    )
    .expect("blend NV12");
    let mut u_plane = vec![128u8; 960 * 540];
    let mut v_plane = vec![128u8; 960 * 540];
    blend_rect_onto_yuv420p(
        &mut y_plane,
        &mut u_plane,
        &mut v_plane,
        1920,
        1080,
        &pgs_aa_frame.rects[0],
        AlphaMode::Premultiplied,
    )
    .expect("blend YUV420P");
    println!("[PASS] Porter-Duff compositor (RGBA, NV12, YUV420P) on 1080p frame");

    // 4. Bounds-safety stress sweep
    let mut state: u64 = 0xD1FF_7E57_9001_CAFE;
    for len in [1usize, 3, 7, 13, 31, 64, 128] {
        for _ in 0..100 {
            let buf: Vec<u8> = (0..len)
                .map(|_| {
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                    (state >> 32) as u8
                })
                .collect();
            let _ = decode_pgs_display_set(&buf);
            let _ = decode_dvbsub_packet(&buf);
            let _ = decode_vobsub_spu(&buf, &pal);
        }
    }
    println!("[PASS] Bounds-safety stress sweep (2100 malformed packets, 0 panics)");

    // 5. Throughput benchmark (baseline sizes for direct before/after comparison)
    let iters = 20_000usize;
    let t0 = Instant::now();
    for _ in 0..iters {
        std::hint::black_box(decode_pgs_display_set(&pgs_single).unwrap());
    }
    let pgs_rate = iters as f64 / t0.elapsed().as_secs_f64();

    let t1 = Instant::now();
    for _ in 0..iters {
        std::hint::black_box(decode_dvbsub_packet(&dvb_samples).unwrap());
    }
    let dvb_rate = iters as f64 / t1.elapsed().as_secs_f64();

    let t2 = Instant::now();
    for _ in 0..iters {
        std::hint::black_box(decode_vobsub_spu(&spu, &pal).unwrap());
    }
    let vob_rate = iters as f64 / t2.elapsed().as_secs_f64();

    println!(
        "[BENCH] Baseline sizes ({iters} iters): PGS {pgs_rate:.0} rects/sec | DVB-SUB(4b) {dvb_rate:.0} rects/sec | VobSub {vob_rate:.0} rects/sec"
    );

    // 6. Realistic HD corpus & compositor throughput
    let comp_iters = 5_000usize;
    let tc0 = Instant::now();
    for _ in 0..comp_iters {
        blend_rect_onto_rgba(
            &mut rgba_canvas,
            1920,
            1080,
            &pgs_aa_frame.rects[0],
            AlphaMode::Straight,
        )
        .unwrap();
    }
    let rgba_comp_rate = comp_iters as f64 / tc0.elapsed().as_secs_f64();

    let tc1 = Instant::now();
    for _ in 0..comp_iters {
        blend_rect_onto_nv12(
            &mut y_plane,
            &mut uv_plane,
            1920,
            1080,
            &pgs_aa_frame.rects[0],
            AlphaMode::Straight,
        )
        .unwrap();
    }
    let nv12_comp_rate = comp_iters as f64 / tc1.elapsed().as_secs_f64();

    let t_aa = Instant::now();
    for _ in 0..comp_iters {
        std::hint::black_box(decode_pgs_display_set(&pgs_aa).unwrap());
    }
    let pgs_aa_rate = comp_iters as f64 / t_aa.elapsed().as_secs_f64();

    println!(
        "[BENCH] Realistic HD (352x56 on 1080p, {comp_iters} iters): PGS-AA {pgs_aa_rate:.0} rects/sec | RGBA blend {rgba_comp_rate:.0} rects/sec | NV12 blend {nv12_comp_rate:.0} rects/sec"
    );
}
