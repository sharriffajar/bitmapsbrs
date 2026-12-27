use std::ffi::CStr;
use std::ptr;

use bitmapsub::{
    bitmapsub_blend_nv12, bitmapsub_blend_rgba, bitmapsub_decode_dvbsub, bitmapsub_decode_pgs,
    bitmapsub_decode_vobsub, bitmapsub_result_canvas_height, bitmapsub_result_canvas_width,
    bitmapsub_result_free, bitmapsub_result_rect_count, bitmapsub_result_rect_geom,
    bitmapsub_result_rect_rgba, bitmapsbrs_version,
};

#[test]
fn version_string_is_valid_cstr() {
    let p = bitmapsbrs_version();
    assert!(!p.is_null());
    let s = unsafe { CStr::from_ptr(p) }.to_str().unwrap();
    assert!(!s.is_empty());
}

#[test]
fn null_and_empty_inputs_are_safe() {
    assert!(bitmapsub_decode_pgs(ptr::null(), 0).is_null());
    assert!(bitmapsub_decode_pgs(ptr::null(), 16).is_null());
    assert!(bitmapsub_decode_dvbsub(ptr::null(), 0).is_null());
    assert!(bitmapsub_decode_vobsub(ptr::null(), 0, ptr::null()).is_null());

    let empty: [u8; 0] = [];
    assert!(bitmapsub_decode_pgs(empty.as_ptr(), 0).is_null());
    assert!(bitmapsub_decode_dvbsub(empty.as_ptr(), 0).is_null());
    assert!(bitmapsub_decode_vobsub(empty.as_ptr(), 0, ptr::null()).is_null());

    assert_eq!(bitmapsub_result_rect_count(ptr::null()), 0);
    assert_eq!(bitmapsub_result_canvas_width(ptr::null()), 0);
    assert_eq!(bitmapsub_result_canvas_height(ptr::null()), 0);
    assert_eq!(
        bitmapsub_result_rect_geom(
            ptr::null(),
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut()
        ),
        -1
    );
    assert!(bitmapsub_result_rect_rgba(ptr::null(), 0, ptr::null_mut()).is_null());
    assert_eq!(bitmapsub_blend_rgba(ptr::null_mut(), 0, 0, ptr::null(), 0), -1);
    assert_eq!(
        bitmapsub_blend_nv12(ptr::null_mut(), ptr::null_mut(), 0, 0, ptr::null(), 0),
        -1
    );
    bitmapsub_result_free(ptr::null_mut());
}

#[test]
fn fuzz_truncated_and_corrupted_packets_never_panic() {
    let mut state: u64 = 0x5EED_CAFE_BABE_1234;
    let mut next_u8 = || -> u8 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 32) as u8
    };

    for len in [1usize, 2, 3, 4, 7, 13, 24, 64, 128] {
        for _ in 0..32 {
            let mut buf = vec![0u8; len];
            for b in &mut buf {
                *b = next_u8();
            }

            let h1 = bitmapsub_decode_pgs(buf.as_ptr(), buf.len());
            if !h1.is_null() {
                bitmapsub_result_free(h1);
            }
            let h2 = bitmapsub_decode_dvbsub(buf.as_ptr(), buf.len());
            if !h2.is_null() {
                bitmapsub_result_free(h2);
            }
            let h3 = bitmapsub_decode_vobsub(buf.as_ptr(), buf.len(), ptr::null());
            if !h3.is_null() {
                bitmapsub_result_free(h3);
            }
        }
    }
}

#[test]
fn valid_pgs_round_trip_and_blend_via_capi() {
    let mut stream = Vec::new();
    let push_seg = |dst: &mut Vec<u8>, seg_type: u8, payload: &[u8]| {
        dst.push(seg_type);
        dst.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        dst.extend_from_slice(payload);
    };

    // PCS: 16x16 canvas, palette 0, 1 object (id 0, win 0, at 2,3)
    let mut pcs = vec![0u8; 19];
    pcs[0..2].copy_from_slice(&16u16.to_be_bytes());
    pcs[2..4].copy_from_slice(&16u16.to_be_bytes());
    pcs[7] = 0x80; // epoch start
    pcs[9] = 0; // palette_id
    pcs[10] = 1; // num_objects
    pcs[11..13].copy_from_slice(&0u16.to_be_bytes());
    pcs[13] = 0; // window_id
    pcs[14] = 0; // not cropped
    pcs[15..17].copy_from_slice(&2u16.to_be_bytes());
    pcs[17..19].copy_from_slice(&3u16.to_be_bytes());
    push_seg(&mut stream, 0x16, &pcs);

    // PDS: palette 0, entry 1 = white opaque (Y=235, Cr=128, Cb=128, A=255)
    let pds = [0, 0, 1, 235, 128, 128, 255];
    push_seg(&mut stream, 0x14, &pds);

    // ODS: 2x2 object of palette index 1
    let rle = [1, 1, 0x00, 0x00, 1, 1, 0x00, 0x00];
    let data_len = (4 + rle.len()) as u32;
    let mut ods = vec![0, 0, 0, 0xC0];
    ods.push(((data_len >> 16) & 0xFF) as u8);
    ods.push(((data_len >> 8) & 0xFF) as u8);
    ods.push((data_len & 0xFF) as u8);
    ods.extend_from_slice(&2u16.to_be_bytes());
    ods.extend_from_slice(&2u16.to_be_bytes());
    ods.extend_from_slice(&rle);
    push_seg(&mut stream, 0x15, &ods);

    // END
    push_seg(&mut stream, 0x80, &[]);

    let res = bitmapsub_decode_pgs(stream.as_ptr(), stream.len());
    assert!(!res.is_null());
    assert_eq!(bitmapsub_result_rect_count(res), 1);
    assert_eq!(bitmapsub_result_canvas_width(res), 16);
    assert_eq!(bitmapsub_result_canvas_height(res), 16);

    let (mut x, mut y, mut w, mut h) = (0u16, 0u16, 0u16, 0u16);
    assert_eq!(
        bitmapsub_result_rect_geom(res, 0, &mut x, &mut y, &mut w, &mut h),
        0
    );
    assert_eq!((x, y, w, h), (2, 3, 2, 2));

    let mut len = 0usize;
    let rgba_ptr = bitmapsub_result_rect_rgba(res, 0, &mut len);
    assert!(!rgba_ptr.is_null());
    assert_eq!(len, 16);

    let mut canvas = vec![0u8; 16 * 16 * 4];
    assert_eq!(bitmapsub_blend_rgba(canvas.as_mut_ptr(), 16, 16, res, 0), 0);
    let px = (3 * 16 + 2) * 4;
    assert_eq!(&canvas[px..px + 4], &[255, 255, 255, 255]);

    let mut y_plane = vec![16u8; 16 * 16];
    let mut uv_plane = vec![128u8; 8 * 8 * 2];
    assert_eq!(
        bitmapsub_blend_nv12(y_plane.as_mut_ptr(), uv_plane.as_mut_ptr(), 16, 16, res, 0),
        0
    );
    assert_eq!(y_plane[3 * 16 + 2], 235);

    // Out-of-bounds rect index returns error safely.
    assert!(bitmapsub_result_rect_rgba(res, 99, &mut len).is_null());
    assert_eq!(
        bitmapsub_result_rect_geom(res, 99, &mut x, &mut y, &mut w, &mut h),
        -1
    );

    bitmapsub_result_free(res);
}
