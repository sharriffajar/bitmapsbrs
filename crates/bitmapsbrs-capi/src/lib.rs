//! Quarantined C ABI layer for `bitmapsbrs` (target SONAME `libbitmapsub.so.0`).
//!
//! All exported functions use `catch_unwind` and validate pointers before dereferencing.

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::slice;

use bitmapsbrs_core::{
    blend_frame_onto_rgba, blend_rect_onto_nv12, decode_dvbsub_packet, decode_pgs_display_set,
    decode_vobsub_spu, default_dvd_palette, AlphaMode, SubtitleFrame,
};

static VERSION_C: &[u8] = concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes();

/// Opaque handle holding a decoded [`SubtitleFrame`].
pub struct BitmapSubResult {
    frame: SubtitleFrame,
}

/// Returns the crate version as a null-terminated C string.
#[no_mangle]
pub extern "C" fn bitmapsbrs_version() -> *const c_char {
    VERSION_C.as_ptr().cast()
}

/// Decodes a Blu-ray PGS display set byte stream.
///
/// Returns `NULL` on null input, malformed data, or if no END segment is present.
/// The returned handle must be released with [`bitmapsub_result_free`].
#[no_mangle]
pub extern "C" fn bitmapsub_decode_pgs(data: *const u8, len: usize) -> *mut BitmapSubResult {
    catch_unwind(|| {
        if data.is_null() || len == 0 {
            return ptr::null_mut();
        }
        // SAFETY: caller guarantees `data` is valid for `len` bytes.
        let bytes = unsafe { slice::from_raw_parts(data, len) };
        match decode_pgs_display_set(bytes) {
            Ok(frame) => Box::into_raw(Box::new(BitmapSubResult { frame })),
            Err(_) => ptr::null_mut(),
        }
    })
    .unwrap_or(ptr::null_mut())
}

/// Decodes a DVB-SUB packet byte stream.
///
/// Returns `NULL` on null input, malformed data, or if no END segment is present.
/// The returned handle must be released with [`bitmapsub_result_free`].
#[no_mangle]
pub extern "C" fn bitmapsub_decode_dvbsub(data: *const u8, len: usize) -> *mut BitmapSubResult {
    catch_unwind(|| {
        if data.is_null() || len == 0 {
            return ptr::null_mut();
        }
        // SAFETY: caller guarantees `data` is valid for `len` bytes.
        let bytes = unsafe { slice::from_raw_parts(data, len) };
        match decode_dvbsub_packet(bytes) {
            Ok(frame) => Box::into_raw(Box::new(BitmapSubResult { frame })),
            Err(_) => ptr::null_mut(),
        }
    })
    .unwrap_or(ptr::null_mut())
}

/// Decodes a DVD VobSub SPU packet.
///
/// `palette_rgba` may point to 64 bytes (16 RGBA entries), or be `NULL` to use the
/// built-in default DVD palette.
/// The returned handle must be released with [`bitmapsub_result_free`].
#[no_mangle]
pub extern "C" fn bitmapsub_decode_vobsub(
    data: *const u8,
    len: usize,
    palette_rgba: *const u8,
) -> *mut BitmapSubResult {
    catch_unwind(|| {
        if data.is_null() || len == 0 {
            return ptr::null_mut();
        }
        // SAFETY: caller guarantees `data` is valid for `len` bytes.
        let bytes = unsafe { slice::from_raw_parts(data, len) };
        let palette = if palette_rgba.is_null() {
            default_dvd_palette()
        } else {
            // SAFETY: caller guarantees `palette_rgba` is valid for 64 bytes when non-null.
            let raw = unsafe { slice::from_raw_parts(palette_rgba, 64) };
            let mut pal = [[0u8; 4]; 16];
            for (i, entry) in pal.iter_mut().enumerate() {
                let off = i * 4;
                entry.copy_from_slice(&raw[off..off + 4]);
            }
            pal
        };
        match decode_vobsub_spu(bytes, &palette) {
            Ok(frame) => Box::into_raw(Box::new(BitmapSubResult { frame })),
            Err(_) => ptr::null_mut(),
        }
    })
    .unwrap_or(ptr::null_mut())
}

/// Returns the number of decoded subtitle rectangles in `res` (0 if `res` is null).
#[no_mangle]
pub extern "C" fn bitmapsub_result_rect_count(res: *const BitmapSubResult) -> usize {
    catch_unwind(|| {
        if res.is_null() {
            return 0;
        }
        // SAFETY: pointer checked non-null and owned by caller.
        let r = unsafe { &*res };
        r.frame.rects.len()
    })
    .unwrap_or(0)
}

/// Returns the logical canvas width of `res` (0 if `res` is null).
#[no_mangle]
pub extern "C" fn bitmapsub_result_canvas_width(res: *const BitmapSubResult) -> u16 {
    catch_unwind(|| {
        if res.is_null() {
            return 0;
        }
        // SAFETY: pointer checked non-null and owned by caller.
        let r = unsafe { &*res };
        r.frame.width
    })
    .unwrap_or(0)
}

/// Returns the logical canvas height of `res` (0 if `res` is null).
#[no_mangle]
pub extern "C" fn bitmapsub_result_canvas_height(res: *const BitmapSubResult) -> u16 {
    catch_unwind(|| {
        if res.is_null() {
            return 0;
        }
        // SAFETY: pointer checked non-null and owned by caller.
        let r = unsafe { &*res };
        r.frame.height
    })
    .unwrap_or(0)
}

/// Writes the geometry `(x, y, width, height)` of rectangle `idx`.
///
/// Returns `0` on success, `-1` on null handle or out-of-range index.
#[no_mangle]
pub extern "C" fn bitmapsub_result_rect_geom(
    res: *const BitmapSubResult,
    idx: usize,
    out_x: *mut u16,
    out_y: *mut u16,
    out_w: *mut u16,
    out_h: *mut u16,
) -> i32 {
    catch_unwind(|| {
        if res.is_null() {
            return -1;
        }
        // SAFETY: pointer checked non-null and owned by caller.
        let r = unsafe { &*res };
        let Some(rect) = r.frame.rects.get(idx) else {
            return -1;
        };
        // SAFETY: each output pointer is checked for null before writing.
        unsafe {
            if !out_x.is_null() {
                *out_x = rect.x;
            }
            if !out_y.is_null() {
                *out_y = rect.y;
            }
            if !out_w.is_null() {
                *out_w = rect.width;
            }
            if !out_h.is_null() {
                *out_h = rect.height;
            }
        }
        0
    })
    .unwrap_or(-1)
}

/// Returns a pointer to the straight-alpha RGBA8 pixel buffer of rectangle `idx`.
///
/// Writes the byte length to `out_len` if non-null. Returns `NULL` on invalid handle or index.
#[no_mangle]
pub extern "C" fn bitmapsub_result_rect_rgba(
    res: *const BitmapSubResult,
    idx: usize,
    out_len: *mut usize,
) -> *const u8 {
    catch_unwind(|| {
        if res.is_null() {
            return ptr::null();
        }
        // SAFETY: pointer checked non-null and owned by caller.
        let r = unsafe { &*res };
        let Some(rect) = r.frame.rects.get(idx) else {
            return ptr::null();
        };
        if !out_len.is_null() {
            // SAFETY: out_len checked non-null.
            unsafe {
                *out_len = rect.rgba.len();
            }
        }
        rect.rgba.as_ptr()
    })
    .unwrap_or(ptr::null())
}

/// Blends all rectangles in `res` onto an RGBA8 destination buffer (`dst_w * dst_h * 4` bytes).
///
/// Returns `0` on success, `-1` on invalid arguments or insufficient buffer.
#[no_mangle]
pub extern "C" fn bitmapsub_blend_rgba(
    dst: *mut u8,
    dst_w: u32,
    dst_h: u32,
    res: *const BitmapSubResult,
    premultiplied: i32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if dst.is_null() || res.is_null() || dst_w == 0 || dst_h == 0 {
            return -1;
        }
        let Some(byte_len) = (dst_w as usize)
            .checked_mul(dst_h as usize)
            .and_then(|v| v.checked_mul(4))
        else {
            return -1;
        };
        // SAFETY: caller guarantees `dst` is writable for `byte_len` bytes and `res` is valid.
        let buf = unsafe { slice::from_raw_parts_mut(dst, byte_len) };
        let r = unsafe { &*res };
        let mode = if premultiplied != 0 {
            AlphaMode::Premultiplied
        } else {
            AlphaMode::Straight
        };
        match blend_frame_onto_rgba(buf, dst_w, dst_h, &r.frame, mode) {
            Ok(()) => 0,
            Err(_) => -1,
        }
    }))
    .unwrap_or(-1)
}

/// Blends all rectangles in `res` onto an NV12 frame (`y_plane` and interleaved `uv_plane`).
///
/// Returns `0` on success, `-1` on invalid arguments or insufficient buffers.
#[no_mangle]
pub extern "C" fn bitmapsub_blend_nv12(
    y_plane: *mut u8,
    uv_plane: *mut u8,
    dst_w: u32,
    dst_h: u32,
    res: *const BitmapSubResult,
    premultiplied: i32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if y_plane.is_null() || uv_plane.is_null() || res.is_null() || dst_w == 0 || dst_h == 0 {
            return -1;
        }
        let fw = dst_w as usize;
        let fh = dst_h as usize;
        let Some(y_len) = fw.checked_mul(fh) else {
            return -1;
        };
        let Some(uv_len) = (fw / 2).checked_mul(fh / 2).and_then(|v| v.checked_mul(2)) else {
            return -1;
        };
        // SAFETY: caller guarantees planes are writable for the computed byte lengths.
        let y_buf = unsafe { slice::from_raw_parts_mut(y_plane, y_len) };
        let uv_buf = unsafe { slice::from_raw_parts_mut(uv_plane, uv_len) };
        let r = unsafe { &*res };
        let mode = if premultiplied != 0 {
            AlphaMode::Premultiplied
        } else {
            AlphaMode::Straight
        };
        for rect in &r.frame.rects {
            if blend_rect_onto_nv12(y_buf, uv_buf, dst_w, dst_h, rect, mode).is_err() {
                return -1;
            }
        }
        0
    }))
    .unwrap_or(-1)
}

/// Releases a [`BitmapSubResult`] handle allocated by a decode function.
///
/// Passing `NULL` is a safe no-op.
#[no_mangle]
pub extern "C" fn bitmapsub_result_free(res: *mut BitmapSubResult) {
    let _ = catch_unwind(|| {
        if !res.is_null() {
            // SAFETY: pointer was produced by Box::into_raw in this crate.
            unsafe {
                drop(Box::from_raw(res));
            }
        }
    });
}
