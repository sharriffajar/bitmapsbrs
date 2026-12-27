# bitmapsbrs Roadmap

Target FFmpeg node: `sub-bitmap` (`libavcodec/pgssubdec.c, dvbsubdec.c, dvdsubdec.c`).
Goal: Eliminate unsafe RLE packet parsers and palette bounds bugs in C subtitle decoders.

## Phases

- [x] **Phase 0:** PGS segment parser (`PCS`/`WDS`/`PDS`/`ODS`/`END`), multi-fragment ODS assembly, BT.709 palette decoding, and bounds-checked RLE decoding
- [x] **Phase 1:** DVB-SUB region/CLUT/object composition state machine with 2/4/8-bit pixel-data strings
- [x] **Phase 2:** VobSub (DVD SPU) 2-bit nibble RLE decoder, control sequence parser, and `.idx` palette parser
- [x] **Phase 3:** Safe Porter-Duff alpha compositor (RGBA/NV12/YUV420P), C ABI (`libbitmapsub.so.0`) with hardening tests, synthetic round-trip/benchmark harness, and zero-dependency WASM previewer
- [ ] **Release v0.1.0:** Differential parity vs system FFmpeg binaries on real-world streams and showcase page published on `nvm.web.id/bitmapsbrs/`.
