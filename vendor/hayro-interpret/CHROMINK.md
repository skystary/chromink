# Chromink image extraction adapter

Upstream: Hayro-interpret 0.9.0, exact registry source (commit recorded in .cargo_vcs_info.json). MIT / Apache-2.0 notices and original sources retained. Changes:

- `BitmapData` / `decode_bitmap` at the end of `src/lib.rs` is the only application adapter.
- PDF colour spaces (`src/color`), PDF functions (`src/function`) and the object cache (`src/cache.rs`) were moved to the `chromink-color` workspace crate (visibility widened to `pub`, upstream unit tests dropped) so colour handling has one home; this crate re-exports those modules.
- The `CacheKey` impl for `hayro_font::GlyphIdentifier` was removed (orphan rule after the move); nothing used it through the trait.
- Default features (`embed-fonts`, `embed-cmaps`) are off, examples and dev-dependencies are dropped from `Cargo.toml`.

The adapter directly uses ImageXObject decoding and color-space resolution, with no page interpreter, font lookup or Device. It retains decoding arrays, ICC/CMYK/Indexed conversion, stencil and image masks, CCITT/JBIG2/JPEG2000 filters. Unused upstream APIs are removed from the application binary by LTO.
