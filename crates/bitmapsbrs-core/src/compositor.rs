//! Safe Porter-Duff alpha compositor for RGBA, NV12, and YUV420P frames.

use crate::color::{rgba_to_ycbcr_bt709, SubtitleFrame, SubtitleRect};
use crate::error::BitmapError;

/// Alpha representation of the subtitle rectangle pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlphaMode {
    /// Unpremultiplied straight RGBA (`out = src * a + dst * (1 - a)`).
    Straight,
    /// Premultiplied RGBA (`out = src + dst * (1 - a)`).
    Premultiplied,
}

/// Blends a single decoded [`SubtitleRect`] onto an RGBA8 frame using Porter-Duff `src-over`.
pub fn blend_rect_onto_rgba(
    dst: &mut [u8],
    frame_w: u32,
    frame_h: u32,
    rect: &SubtitleRect,
    mode: AlphaMode,
) -> Result<(), BitmapError> {
    let fw = frame_w as usize;
    let fh = frame_h as usize;
    let needed = fw
        .checked_mul(fh)
        .and_then(|v| v.checked_mul(4))
        .ok_or(BitmapError::PixelOverflow)?;
    if dst.len() < needed {
        return Err(BitmapError::BufferTooSmall {
            needed,
            got: dst.len(),
        });
    }

    let rw = usize::from(rect.width);
    let rh = usize::from(rect.height);
    let src_needed = rw
        .checked_mul(rh)
        .and_then(|v| v.checked_mul(4))
        .ok_or(BitmapError::PixelOverflow)?;
    if rect.rgba.len() < src_needed {
        return Err(BitmapError::BufferTooSmall {
            needed: src_needed,
            got: rect.rgba.len(),
        });
    }

    let rx = usize::from(rect.x);
    let ry = usize::from(rect.y);
    if rx >= fw || ry >= fh {
        return Ok(());
    }
    let copy_w = rw.min(fw - rx);
    let copy_h = rh.min(fh - ry);

    for row in 0..copy_h {
        let dy = ry + row;
        for col in 0..copy_w {
            let s_off = (row * rw + col) * 4;
            let d_off = (dy * fw + (rx + col)) * 4;

            let sr = u32::from(rect.rgba[s_off]);
            let sg = u32::from(rect.rgba[s_off + 1]);
            let sb = u32::from(rect.rgba[s_off + 2]);
            let sa = u32::from(rect.rgba[s_off + 3]);

            if sa == 0 {
                continue;
            }
            if sa == 255 {
                dst[d_off] = sr as u8;
                dst[d_off + 1] = sg as u8;
                dst[d_off + 2] = sb as u8;
                dst[d_off + 3] = 255;
                continue;
            }

            let inv_a = 255 - sa;
            let dr = u32::from(dst[d_off]);
            let dg = u32::from(dst[d_off + 1]);
            let db = u32::from(dst[d_off + 2]);
            let da = u32::from(dst[d_off + 3]);

            let (or, og, ob) = match mode {
                AlphaMode::Straight => (
                    (sr * sa + dr * inv_a + 127) / 255,
                    (sg * sa + dg * inv_a + 127) / 255,
                    (sb * sa + db * inv_a + 127) / 255,
                ),
                AlphaMode::Premultiplied => (
                    (sr + (dr * inv_a + 127) / 255).min(255),
                    (sg + (dg * inv_a + 127) / 255).min(255),
                    (sb + (db * inv_a + 127) / 255).min(255),
                ),
            };
            let oa = (sa + (da * inv_a + 127) / 255).min(255);

            dst[d_off] = or as u8;
            dst[d_off + 1] = og as u8;
            dst[d_off + 2] = ob as u8;
            dst[d_off + 3] = oa as u8;
        }
    }

    Ok(())
}

/// Blends all rectangles in a [`SubtitleFrame`] onto an RGBA8 frame.
pub fn blend_frame_onto_rgba(
    dst: &mut [u8],
    frame_w: u32,
    frame_h: u32,
    frame: &SubtitleFrame,
    mode: AlphaMode,
) -> Result<(), BitmapError> {
    for rect in &frame.rects {
        blend_rect_onto_rgba(dst, frame_w, frame_h, rect, mode)?;
    }
    Ok(())
}

/// Blends a single decoded [`SubtitleRect`] onto an NV12 frame (Y plane + interleaved UV plane).
pub fn blend_rect_onto_nv12(
    y_plane: &mut [u8],
    uv_plane: &mut [u8],
    frame_w: u32,
    frame_h: u32,
    rect: &SubtitleRect,
    mode: AlphaMode,
) -> Result<(), BitmapError> {
    let fw = frame_w as usize;
    let fh = frame_h as usize;
    let y_needed = fw.checked_mul(fh).ok_or(BitmapError::PixelOverflow)?;
    let uv_needed = (fw / 2)
        .checked_mul(fh / 2)
        .and_then(|v| v.checked_mul(2))
        .ok_or(BitmapError::PixelOverflow)?;
    if y_plane.len() < y_needed {
        return Err(BitmapError::BufferTooSmall {
            needed: y_needed,
            got: y_plane.len(),
        });
    }
    if uv_plane.len() < uv_needed {
        return Err(BitmapError::BufferTooSmall {
            needed: uv_needed,
            got: uv_plane.len(),
        });
    }

    let rw = usize::from(rect.width);
    let rh = usize::from(rect.height);
    let rx = usize::from(rect.x);
    let ry = usize::from(rect.y);
    if rx >= fw || ry >= fh {
        return Ok(());
    }
    let copy_w = rw.min(fw - rx);
    let copy_h = rh.min(fh - ry);

    for row in 0..copy_h {
        let dy = ry + row;
        for col in 0..copy_w {
            let s_off = (row * rw + col) * 4;
            if s_off + 3 >= rect.rgba.len() {
                break;
            }
            let sa = u32::from(rect.rgba[s_off + 3]);
            if sa == 0 {
                continue;
            }
            let (sy, su, sv) = rgba_to_ycbcr_bt709(
                rect.rgba[s_off],
                rect.rgba[s_off + 1],
                rect.rgba[s_off + 2],
            );
            let dx = rx + col;
            let yi = dy * fw + dx;
            y_plane[yi] = blend_channel(y_plane[yi], sy, sa, mode);

            if (dy & 1) == 0 && (dx & 1) == 0 {
                let uvi = ((dy / 2) * (fw / 2) + (dx / 2)) * 2;
                if uvi + 1 < uv_plane.len() {
                    uv_plane[uvi] = blend_channel(uv_plane[uvi], su, sa, mode);
                    uv_plane[uvi + 1] = blend_channel(uv_plane[uvi + 1], sv, sa, mode);
                }
            }
        }
    }

    Ok(())
}

/// Blends a single decoded [`SubtitleRect`] onto a planar YUV420P frame.
pub fn blend_rect_onto_yuv420p(
    y_plane: &mut [u8],
    u_plane: &mut [u8],
    v_plane: &mut [u8],
    frame_w: u32,
    frame_h: u32,
    rect: &SubtitleRect,
    mode: AlphaMode,
) -> Result<(), BitmapError> {
    let fw = frame_w as usize;
    let fh = frame_h as usize;
    let y_needed = fw.checked_mul(fh).ok_or(BitmapError::PixelOverflow)?;
    let uv_w = fw / 2;
    let uv_h = fh / 2;
    let uv_needed = uv_w.checked_mul(uv_h).ok_or(BitmapError::PixelOverflow)?;
    if y_plane.len() < y_needed {
        return Err(BitmapError::BufferTooSmall {
            needed: y_needed,
            got: y_plane.len(),
        });
    }
    if u_plane.len() < uv_needed {
        return Err(BitmapError::BufferTooSmall {
            needed: uv_needed,
            got: u_plane.len(),
        });
    }
    if v_plane.len() < uv_needed {
        return Err(BitmapError::BufferTooSmall {
            needed: uv_needed,
            got: v_plane.len(),
        });
    }

    let rw = usize::from(rect.width);
    let rh = usize::from(rect.height);
    let rx = usize::from(rect.x);
    let ry = usize::from(rect.y);
    if rx >= fw || ry >= fh {
        return Ok(());
    }
    let copy_w = rw.min(fw - rx);
    let copy_h = rh.min(fh - ry);

    for row in 0..copy_h {
        let dy = ry + row;
        for col in 0..copy_w {
            let s_off = (row * rw + col) * 4;
            if s_off + 3 >= rect.rgba.len() {
                break;
            }
            let sa = u32::from(rect.rgba[s_off + 3]);
            if sa == 0 {
                continue;
            }
            let (sy, su, sv) = rgba_to_ycbcr_bt709(
                rect.rgba[s_off],
                rect.rgba[s_off + 1],
                rect.rgba[s_off + 2],
            );
            let dx = rx + col;
            let yi = dy * fw + dx;
            y_plane[yi] = blend_channel(y_plane[yi], sy, sa, mode);

            if (dy & 1) == 0 && (dx & 1) == 0 {
                let uvi = (dy / 2) * uv_w + (dx / 2);
                if uvi < uv_needed {
                    u_plane[uvi] = blend_channel(u_plane[uvi], su, sa, mode);
                    v_plane[uvi] = blend_channel(v_plane[uvi], sv, sa, mode);
                }
            }
        }
    }

    Ok(())
}

#[inline]
fn blend_channel(dst: u8, src: u8, alpha: u32, mode: AlphaMode) -> u8 {
    if alpha >= 255 {
        return src;
    }
    let inv = 255 - alpha;
    let d = u32::from(dst);
    let s = u32::from(src);
    match mode {
        AlphaMode::Straight => ((s * alpha + d * inv + 127) / 255) as u8,
        AlphaMode::Premultiplied => (s + (d * inv + 127) / 255).min(255) as u8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_straight_alpha_rgba() {
        let mut frame = vec![0u8; 4 * 4 * 4];
        // Fill frame with opaque blue.
        for px in frame.chunks_exact_mut(4) {
            px.copy_from_slice(&[0, 0, 255, 255]);
        }
        let rect = SubtitleRect {
            x: 1,
            y: 1,
            width: 2,
            height: 2,
            rgba: [255, 0, 0, 128].repeat(4),
        };
        blend_rect_onto_rgba(&mut frame, 4, 4, &rect, AlphaMode::Straight).unwrap();
        let px = &frame[(4 + 1) * 4..(4 + 1) * 4 + 4];
        assert_eq!(px[0], 128);
        assert_eq!(px[1], 0);
        assert_eq!(px[2], 127);
        assert_eq!(px[3], 255);
        // Outside rect stays blue.
        assert_eq!(&frame[0..4], &[0, 0, 255, 255]);
    }

    #[test]
    fn blend_nv12_and_yuv420p_bounds() {
        let rect = SubtitleRect {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            rgba: [255, 255, 255, 255].repeat(4),
        };
        let mut y = vec![16u8; 4 * 4];
        let mut uv = vec![128u8; 2 * 2 * 2];
        blend_rect_onto_nv12(&mut y, &mut uv, 4, 4, &rect, AlphaMode::Straight).unwrap();
        assert_eq!(y[0], 235);

        let mut y2 = vec![16u8; 4 * 4];
        let mut u = vec![128u8; 4];
        let mut v = vec![128u8; 4];
        blend_rect_onto_yuv420p(&mut y2, &mut u, &mut v, 4, 4, &rect, AlphaMode::Straight).unwrap();
        assert_eq!(y2[0], 235);
    }
}
