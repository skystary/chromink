/*!
A crate for interpreting PDF files.

This crate provides an abstraction to interpret the content of a PDF file and render them
into an abstract [`Device`], which clients can implement as needed. This allows you, for
example, to render PDF files to bitmaps (which is what the `hayro` crate does), or other formats
such as SVG.

It should be noted that this crate is still very much in development. Therefore it currently
lacks pretty much any documentation on how to use it. It's current API also only really makes it
useful for rendering to PNG or SVG, though this will be improved upon in the future.

# Examples
See the `examples` folder on the GitHub repository. Apart from that, you can also consult
the implementation of `hayro` and `hayro-svg` to get an idea on how to use this crate.

# Safety
This crate forbids unsafe code via a crate-level attribute.

# Cargo features
This crate has one optional feature:
- `embed-fonts`: PDF processors are required to support 14 predefined fonts that do not need to be
  embedded into a PDF file. If you enable this feature, hayro will embed a (permissively-licensed)
  substitute for each font, so that you don't have to implement your custom font loading logic. This
  will add around ~240KB to your binary.
*/

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub(crate) use chromink_color::{cache, function};

pub use chromink_color::pdf as color;

mod context;
mod convert;
mod device;
mod interpret;
mod ocg;
mod types;
mod x_object;

pub mod encode;
pub mod font;
pub mod gradient;
pub mod pattern;
pub mod shading;
pub mod util;

pub use chromink_color::cache::CacheKey;
pub use chromink_color::function::{Function, TransferFunction};
pub use context::*;
pub use device::*;
pub use hayro_cmap;
pub use hayro_syntax;
pub use interpret::*;
pub use kurbo;
pub use types::*;
pub use util::{RectExt, TransformExt};
pub use x_object::soft_mask::*;

/// A decoded PDF bitmap, without page graphics, fonts or annotations.
pub enum BitmapData {
    /// Native color samples and an optional image alpha mask.
    Raster(ImageData, Option<LumaData>),
    /// Native stencil coverage; callers select the foreground color.
    Stencil(LumaData),
}

/// Decode one image stream at its original pixel dimensions.
/// Resource names are resolved in the image's actual page or enclosing Form.
/// This entry point does not create an interpreter, font loader or drawing device.
pub fn decode_bitmap<'a>(
    stream: &hayro_syntax::object::Stream<'a>,
    resources: &hayro_syntax::page::Resources<'a>,
) -> Option<BitmapData> {
    let cache = cache::Cache::new();
    let warnings: WarningSinkFn = std::sync::Arc::new(|_| {});
    let image = x_object::ImageXObject::new(
        stream,
        |name| {
            resources
                .get_color_space(name)
                .and_then(|object| color::ColorSpace::new(object, &cache))
        },
        &warnings,
        &cache,
        None,
    )?;
    if let Some(mask) = image.decoded_mask(None) {
        return Some(BitmapData::Stencil(mask.luma));
    }
    let raster = image.decoded_image(None)?;
    Some(BitmapData::Raster(raster.image, raster.alpha))
}
