# Design: bitmapsbrs

## 1. Objective

Pure-Rust Blu-ray PGS, DVB-SUB, and DVD VobSub RLE subtitle parser and alpha compositor complementing subrs for full subtitle coverage.

Target surface: `libavcodec/pgssubdec.c, dvbsubdec.c, dvdsubdec.c` (FFmpeg map node `sub-bitmap`).

## 2. What It Eliminates

Unsafe RLE packet parsers and palette bounds bugs in C subtitle decoders.

## 3. Architecture

4-crate workspace matching NVM Lab drop-in conventions:

1. `bitmapsbrs-core`: pure-Rust engine with `#![forbid(unsafe_code)]`.
2. `bitmapsbrs`: idiomatic safe Rust facade crate.
3. `bitmapsbrs-capi`: quarantined C ABI layer exporting locked `libbitmapsub.so.0` symbols with `catch_unwind`.
4. `bitmapsbrs-diff-test`: differential parity & throughput benchmark runner against system reference binaries/libraries.

## 4. Verification Criteria

- Unit tests green across all crates.
- Zero `unsafe` outside `bitmapsbrs-capi`.
- Differential parity verified against system FFmpeg / C library.
- Clean `DT_NEEDED` without unnecessary C++ or OpenMP runtime libraries.
