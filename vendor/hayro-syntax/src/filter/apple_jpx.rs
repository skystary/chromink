use crate::object::stream::{FilterResult, ImageColorSpace, ImageData, ImageDecodeParams};
use alloc::borrow::Cow;

pub(crate) fn decode(data: &[u8], _: &ImageDecodeParams) -> Option<FilterResult<'static>> {
    let image = chromink_platform::imageio::pdf_pixels(data)?;
    let color_space = match image.channels {
        1 => ImageColorSpace::Gray,
        3 => ImageColorSpace::Rgb,
        4 => ImageColorSpace::Cmyk,
        _ => return None,
    };
    Some(FilterResult {
        data: Cow::Owned(image.pixels),
        image_data: Some(ImageData {
            alpha: image.alpha,
            color_space: Some(color_space),
            bits_per_component: 8,
            width: image.width,
            height: image.height,
        }),
    })
}
