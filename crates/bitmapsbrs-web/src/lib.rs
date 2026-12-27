//! Zero-dependency `wasm32-unknown-unknown` bitmap subtitle decoder exports.

use std::cell::RefCell;
use std::slice;

use bitmapsbrs_core::{
    decode_dvbsub_packet, decode_pgs_display_set, decode_vobsub_spu, default_dvd_palette,
    SubtitleFrame,
};

struct WebState {
    rgba: Vec<u8>,
    geom: [u32; 4], // [x, y, width, height]
}

thread_local! {
    static STATE: RefCell<WebState> = const {
        RefCell::new(WebState {
            rgba: Vec::new(),
            geom: [0; 4],
        })
    };
}

fn store_frame(frame: SubtitleFrame) -> usize {
    STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        if let Some(rect) = frame.rects.into_iter().next() {
            let len = rect.rgba.len();
            st.geom = [
                u32::from(rect.x),
                u32::from(rect.y),
                u32::from(rect.width),
                u32::from(rect.height),
            ];
            st.rgba = rect.rgba;
            len
        } else {
            st.geom = [0; 4];
            st.rgba.clear();
            0
        }
    })
}

/// Allocates a scratch input buffer inside WASM linear memory.
#[no_mangle]
pub extern "C" fn alloc_bytes(len: usize) -> *mut u8 {
    let mut buf = Vec::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Frees a scratch input buffer previously returned by `alloc_bytes`.
///
/// # Safety
/// `ptr` must have been allocated by `alloc_bytes(cap)`.
#[no_mangle]
pub unsafe extern "C" fn free_bytes(ptr: *mut u8, cap: usize) {
    if !ptr.is_null() {
        drop(Vec::from_raw_parts(ptr, 0, cap));
    }
}

/// Decodes a PGS display set and returns the decoded RGBA byte length (0 on error).
///
/// # Safety
/// `ptr` must point to `len` valid bytes.
#[no_mangle]
pub unsafe extern "C" fn decode_pgs(ptr: *const u8, len: usize) -> usize {
    if ptr.is_null() || len == 0 {
        return 0;
    }
    let data = slice::from_raw_parts(ptr, len);
    match decode_pgs_display_set(data) {
        Ok(frame) => store_frame(frame),
        Err(_) => 0,
    }
}

/// Decodes a DVB-SUB packet and returns the decoded RGBA byte length (0 on error).
///
/// # Safety
/// `ptr` must point to `len` valid bytes.
#[no_mangle]
pub unsafe extern "C" fn decode_dvbsub(ptr: *const u8, len: usize) -> usize {
    if ptr.is_null() || len == 0 {
        return 0;
    }
    let data = slice::from_raw_parts(ptr, len);
    match decode_dvbsub_packet(data) {
        Ok(frame) => store_frame(frame),
        Err(_) => 0,
    }
}

/// Decodes a VobSub SPU packet using the default DVD palette.
///
/// # Safety
/// `ptr` must point to `len` valid bytes.
#[no_mangle]
pub unsafe extern "C" fn decode_vobsub(ptr: *const u8, len: usize) -> usize {
    if ptr.is_null() || len == 0 {
        return 0;
    }
    let data = slice::from_raw_parts(ptr, len);
    let pal = default_dvd_palette();
    match decode_vobsub_spu(data, &pal) {
        Ok(frame) => store_frame(frame),
        Err(_) => 0,
    }
}

/// Returns a pointer to the most recently decoded RGBA buffer.
#[no_mangle]
pub extern "C" fn last_rgba_ptr() -> *const u8 {
    STATE.with(|cell| cell.borrow().rgba.as_ptr())
}

/// Returns the geometry array `[x, y, width, height]` of the most recent rect.
#[no_mangle]
pub extern "C" fn last_geom_ptr() -> *const u32 {
    STATE.with(|cell| cell.borrow().geom.as_ptr())
}

/// Returns the decoder version code (`major * 10000 + minor * 100 + patch`).
#[no_mangle]
pub extern "C" fn version_code() -> u32 {
    100
}
