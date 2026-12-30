Pinned upstream: crates.io `libredwg-sys` 0.18.0 (the LibreDWG build used by `uncad`).

Chromink change, one file: `vendor-config/config.h` declared `direct.h`, `malloc.h` and
`winsock2.h` unconditionally, so the C build failed on macOS ("'malloc.h' file not found").
They are now guarded by `_WIN32` (and `malloc.h` also by `__linux__`), marked with a
`Chromink:` comment. The workspace uses this copy through `[patch.crates-io]`.
`Cargo.toml.orig` and `.cargo_vcs_info.json` from the published package are removed.
LibreDWG sources, `NOTICE.md`, `patches/` and the GPL-3.0-or-later `LICENSE` are unchanged.
