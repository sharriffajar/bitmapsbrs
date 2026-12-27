# bitmapsbrs Roadmap

Target FFmpeg node: `sub-bitmap` (`libavcodec/pgssubdec.c, dvbsubdec.c, dvdsubdec.c`).
Goal: Unsafe RLE packet parsers and palette bounds bugs in C subtitle decoders.

## Phases

- [ ] **Phase 0:** PGS segment parser (PCS/WDS/PDS/ODS/END) with RLE decoding
- [ ] **Phase 1:** DVB-SUB region/CLUT/object composition state machine
- [ ] **Phase 2:** VobSub (.idx/.sub) 2-bit RLE decoder and YCrCb-to-RGBA palette conversion
- [ ] **Phase 3:** Differential alpha-blend parity vs FFmpeg decoders + WASM previewer
- [ ] **Release v0.1.0:** Differential parity green, WASM studio demo built, showcase page published on `nvm.web.id/bitmapsbrs/`.
