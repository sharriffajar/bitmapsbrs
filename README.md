# bitmapsbrs

**Pure-Rust Bitmap Subtitle Decoder & Compositor (PGS / DVB-SUB / VobSub)**

Pure-Rust Blu-ray PGS, DVB-SUB, and DVD VobSub RLE subtitle parser and safe Porter-Duff alpha compositor complementing `subrs` for full subtitle coverage.

- **FFmpeg Map Target:** `sub-bitmap` (`libavcodec/pgssubdec.c, dvbsubdec.c, dvdsubdec.c`)
- **Target SONAME:** `libbitmapsub.so.0`
- **Design Doc:** [docs/designs/bitmapsbrs_pure_rust_engine.md](docs/designs/bitmapsbrs_pure_rust_engine.md)
- **Roadmap:** [docs/ROADMAP.md](docs/ROADMAP.md)
- **Locked ABI Symbols:** [docs/abi_symbols_lock.txt](docs/abi_symbols_lock.txt)
- **License:** Dual-licensed under MIT or Apache-2.0.

## Workspace Structure

- **`crates/bitmapsbrs`**: Public safe Rust facade crate (`#![forbid(unsafe_code)]`).
- **`crates/bitmapsbrs-core`**: Zero-dependency pure-Rust engine (`#![forbid(unsafe_code)]`):
  - **PGS (Blu-ray):** Full segment parser (`PCS`, `WDS`, `PDS`, `ODS`, `END`), multi-fragment ODS assembly, BT.709 YCrCb-to-RGBA palette decoding, cropping, and bounds-checked RLE decoding.
  - **DVB-SUB:** Page/region/CLUT/object composition state machine with 2/4/8-bit pixel-data string decoding, bit-map tables, and interlaced top/bottom field rendering.
  - **VobSub (DVD):** Control sequence parser (`FSTA_DSP`, `STA_DSP`, `STP_DSP`, `SET_COLOR`, `SET_CONTR`, `SET_DAREA`, `SET_DSPXA`, `CHG_COLCON`, `CMD_END`), 2-bit nibble RLE decoder, and `.idx` palette parser.
  - **Compositor:** Safe Porter-Duff straight/premultiplied alpha blending onto RGBA8, NV12, and YUV420P frames.
- **`crates/bitmapsbrs-capi`**: Quarantined C ABI layer (`libbitmapsub.so.0`) with `catch_unwind`, null-pointer guards, and fuzz-like hardening tests.
- **`crates/bitmapsbrs-diff-test`**: Synthetic PGS/DVB-SUB/VobSub generator, pixel-exact round-trip verification suite, malformed-packet stress sweep, and throughput benchmark.
- **`crates/bitmapsbrs-web` & `web/`**: Zero-dependency `wasm32-unknown-unknown` bitmap subtitle inspector and obsidian `#070709` preview UI (`web/bitmapsbrs_web.wasm`).

## Verification & Benchmarks

Verified on `x86_64-unknown-linux-gnu` (`rustc 1.101.0`, release profile) via `bitmapsbrs-diff-test`:

- **Corpus parity:** PGS single/multi-fragment ODS (64x24), PGS anti-aliased cropped glyph bitmap (384x72 -> 352x56), DVB-SUB 2/4/8-bit (32x16), DVB-SUB multi-region 8-bit (2x 128x24), VobSub 2-bit nibble RLE (48x20), VobSub multi-control (`FSTA_DSP` + `STP_DSP`, 240x48), Porter-Duff RGBA/NV12/YUV420P compositor on 1080p, and 2,100 malformed packets (0 panics).
- **Before vs after optimization (replacing 262 KB stack palette/window arrays in `PgsDecoder` with sparse `Vec`s, slice `chunks_exact_mut`/`fill` loops, byte-aligned DVB 8-bit reads, and bit-exact fixed-point `div255`):**
  - PGS (64x24, 20k iters): `36,599` -> `204,060` rects/sec (**5.58x faster**)
  - DVB-SUB 4-bit (32x16, 20k iters): `87,751` -> `78,127` rects/sec
  - VobSub (48x20, 20k iters): `194,029` -> `181,901` rects/sec
  - Realistic HD (352x56 on 1080p, 5k iters): PGS-AA `8,549` rects/sec | RGBA blend `14,418` rects/sec | NV12 blend `12,590` rects/sec
  - C ABI hardening fuzz test (`tests/hardening.rs`): `0.07s` -> `0.00s`
  - WASM bundle (`web/bitmapsbrs_web.wasm`): `55 KB`

## Quick Check

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
cargo run --release -p bitmapsbrs-diff-test
cargo build -p bitmapsbrs-web --target wasm32-unknown-unknown --release
```
