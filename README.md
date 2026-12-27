# bitmapsbrs

**Pure-Rust Bitmap Subtitle Decoder & Compositor (PGS / DVB-SUB / VobSub)**

Pure-Rust Blu-ray PGS, DVB-SUB, and DVD VobSub RLE subtitle parser and alpha compositor complementing subrs for full subtitle coverage.

- **FFmpeg Map Target:** `sub-bitmap` (`libavcodec/pgssubdec.c, dvbsubdec.c, dvdsubdec.c`)
- **Target SONAME:** `libbitmapsub.so.0`
- **Design Doc:** [docs/designs/bitmapsbrs_pure_rust_engine.md](docs/designs/bitmapsbrs_pure_rust_engine.md)
- **Roadmap:** [docs/ROADMAP.md](docs/ROADMAP.md)
- **Locked ABI Symbols:** [docs/abi_symbols_lock.txt](docs/abi_symbols_lock.txt)
- **License:** Dual-licensed under MIT or Apache-2.0.

## Workspace Structure

- **`crates/bitmapsbrs`**: Public facade crate (`#![forbid(unsafe_code)]`).
- **`crates/bitmapsbrs-core`**: Pure-Rust core engine (`#![forbid(unsafe_code)]`).
- **`crates/bitmapsbrs-capi`**: C ABI layer (`cdylib` + `rlib`, target SONAME `libbitmapsub.so.0`). All `unsafe` code is isolated here with `catch_unwind` and null-pointer guards.
- **`crates/bitmapsbrs-diff-test`**: Dev-only differential parity and benchmark harness.

## Quick Check

```bash
cargo test --workspace
```
