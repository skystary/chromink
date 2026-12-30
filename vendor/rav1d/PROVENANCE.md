Pinned upstream: crates.io `rav1d` 1.1.0 (memorysafety/rav1d, tag v1.1.0).

Chromink changes:
- Added `src/arm/asm-offsets.h` from the upstream repository at tag v1.1.0, unchanged
  (BSD-2-Clause, VideoLAN and dav1d authors). The published package omits it, so the
  ARM assembly (`asm` feature) fails to build; with it the NEON kernels build and decode
  bit-exactly like the Rust path.
- `lib.rs` starts with `#![allow(warnings)]` so the vendored crate is not linted here.
- `Cargo.toml.orig` and `.cargo_vcs_info.json` from the published package are removed.
The workspace uses this copy through `[patch.crates-io]`.
