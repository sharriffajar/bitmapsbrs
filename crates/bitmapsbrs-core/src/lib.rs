//! Core pure-Rust engine for `bitmapsbrs`.
//! Targets FFmpeg surface: `libavcodec/pgssubdec.c, dvbsubdec.c, dvdsubdec.c`.

#![forbid(unsafe_code)]

pub mod color;
pub mod compositor;
pub mod dvb;
pub mod error;
pub mod pgs;
pub mod vobsub;

pub use color::{
    rgba_to_ycbcr_bt709, ycbcr_to_rgba_bt601, ycbcr_to_rgba_bt709, SubtitleFormat, SubtitleFrame,
    SubtitleRect, MAX_SUBTITLE_DIM,
};
pub use compositor::{
    blend_frame_onto_rgba, blend_rect_onto_nv12, blend_rect_onto_rgba, blend_rect_onto_yuv420p,
    AlphaMode,
};
pub use dvb::{decode_dvbsub_packet, DvbSubDecoder};
pub use error::BitmapError;
pub use pgs::{decode_pgs_display_set, decode_pgs_rle, PgsDecoder};
pub use vobsub::{
    decode_vobsub_rle_field, decode_vobsub_spu, default_dvd_palette, parse_vobsub_idx_palette,
    VobSubControl,
};

/// Crate version string.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// FFmpeg rewrite map node ID.
pub const MAP_ID: &str = "sub-bitmap";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_present() {
        assert!(!VERSION.is_empty());
        assert_eq!(MAP_ID, "sub-bitmap");
    }
}
