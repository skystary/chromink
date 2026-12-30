//! Export encoders. Callers pass a format name and get one canonical
//! extension plus bytes; JPEG alpha is flattened over white.
//!
//! When a source is given its ICC profile and EXIF go into any output
//! format (pixels stay in the source colour space, so the profile still
//! describes them). The caller states which orientation the exported pixels
//! need: the source's own value when it exports stored pixels from the
//! viewer, upright when it saves what an editor showed. That value is
//! written into the copied EXIF; when there is no tag to carry it, the pixels
//! are turned instead so the file still displays correctly. Container-specific
//! text — PNG text chunks, JPEG comments and XMP — is copied only between the
//! same container.
use crate::{
    container,
    metadata::{self, Blocks as Metadata},
    Encoded, Format, Orientation,
};
use image::RgbaImage;
#[cfg(not(target_vendor = "apple"))]
use image::{ExtendedColorType, ImageEncoder};
#[cfg(target_vendor = "apple")]
#[path = "../vendor/image-webp/encoder.rs"]
#[allow(dead_code)]
mod webp;
use std::path::Path;

/// Update an existing orientation tag in the exported copy only.
fn set_orientation(exif: &mut [u8], value: u16) -> bool {
    let Some((offset, little)) = metadata::orientation_slot(exif) else {
        return false;
    };
    let bytes = if little {
        value.to_le_bytes()
    } else {
        value.to_be_bytes()
    };
    exif[offset..offset + 2].copy_from_slice(&bytes);
    true
}

#[cfg(not(target_vendor = "apple"))]
fn write(
    mut encoder: impl ImageEncoder,
    metadata: &Metadata,
    pixels: &[u8],
    width: u32,
    height: u32,
    color: ExtendedColorType,
) -> Result<(), String> {
    // Encoders that cannot embed a block simply drop it.
    if let Some(icc) = &metadata.icc {
        let _ = encoder.set_icc_profile(icc.clone());
    }
    if let Some(exif) = &metadata.exif {
        let _ = encoder.set_exif_metadata(exif.clone());
    }
    encoder
        .write_image(pixels, width, height, color)
        .map_err(|error| error.to_string())
}

/// Insert same-container metadata after the header the encoder wrote.
fn splice_passthrough(metadata: &Metadata, output: &mut Vec<u8>, format: Format) {
    if metadata.passthrough.is_empty() || metadata.container != Some(format) {
        return;
    }
    let at = match format {
        // Text chunks may go anywhere after IHDR.
        Format::Png => container::png_chunks(output)
            .find(|chunk| &chunk.kind == b"IHDR")
            .map(|chunk| chunk.range.end),
        // After the encoder's own APPn segments, before the tables.
        Format::Jpeg => Some(
            container::jpeg_apps(output)
                .last()
                .map_or(2, |(_, range)| range.end),
        ),
        _ => None,
    };
    if let Some(at) = at {
        output.splice(at..at, metadata.passthrough.iter().copied());
    }
}

pub(crate) fn encode(
    image: &RgbaImage,
    format: &str,
    quality: u8,
    source: Option<(&Path, Orientation)>,
) -> Result<Encoded, String> {
    let mut metadata = source
        .map(|(path, _)| metadata::blocks(path))
        .unwrap_or_default();
    let format = format.to_ascii_lowercase();
    // A JPEG APP1 length is 16-bit, including the two-byte length and Exif prefix.
    // Without a writable block the pixels themselves must be turned.
    if matches!(format.as_str(), "jpg" | "jpeg")
        && metadata.exif.as_ref().is_some_and(|v| v.len() > 65527)
    {
        metadata.exif = None;
    }
    let orientation = source.map_or(Orientation::NoTransforms, |(_, orientation)| orientation);
    let declared = metadata
        .exif
        .as_mut()
        .is_some_and(|exif| set_orientation(exif, orientation.to_exif().into()));
    let turned;
    let image = if declared || orientation == Orientation::NoTransforms {
        image
    } else {
        turned = crate::orient(image.clone(), orientation);
        &turned
    };
    let (width, height) = image.dimensions();
    let mut output = Vec::new();
    let (extension, container) = match format.as_str() {
        "jpeg" | "jpg" => {
            let mut rgb = Vec::with_capacity((width * height * 3) as usize);
            for pixel in image.pixels() {
                let alpha = u32::from(pixel[3]);
                let blend = |channel: u8| {
                    ((u32::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
                };
                rgb.extend_from_slice(&[blend(pixel[0]), blend(pixel[1]), blend(pixel[2])]);
            }
            #[cfg(target_vendor = "apple")]
            {
                output = chromink_platform::imageio::encode(
                    &rgb,
                    width,
                    height,
                    chromink_platform::imageio::Format::Jpeg(quality),
                    metadata.icc.as_deref(),
                )?;
            }
            #[cfg(not(target_vendor = "apple"))]
            {
                let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                    &mut output,
                    quality.clamp(1, 100),
                );
                write(
                    encoder,
                    &metadata,
                    &rgb,
                    width,
                    height,
                    ExtendedColorType::Rgb8,
                )?;
            }
            ("jpg", Format::Jpeg)
        }
        "png" => {
            #[cfg(target_vendor = "apple")]
            {
                output = chromink_platform::imageio::encode(
                    image.as_raw(),
                    width,
                    height,
                    chromink_platform::imageio::Format::Png,
                    metadata.icc.as_deref(),
                )?;
            }
            #[cfg(not(target_vendor = "apple"))]
            {
                let encoder = image::codecs::png::PngEncoder::new_with_quality(
                    &mut output,
                    image::codecs::png::CompressionType::Default,
                    image::codecs::png::FilterType::Adaptive,
                );
                write(
                    encoder,
                    &metadata,
                    image.as_raw(),
                    width,
                    height,
                    ExtendedColorType::Rgba8,
                )?;
            }
            ("png", Format::Png)
        }
        "webp" => {
            #[cfg(target_vendor = "apple")]
            {
                let mut encoder = webp::WebPEncoder::new(&mut output);
                if let Some(icc) = metadata.icc.take() {
                    encoder.set_icc_profile(icc);
                }
                if let Some(exif) = metadata.exif.take() {
                    encoder.set_exif_metadata(exif);
                }
                encoder
                    .encode(image.as_raw(), width, height, webp::ColorType::Rgba8)
                    .map_err(|e| e.to_string())?;
            }
            #[cfg(not(target_vendor = "apple"))]
            {
                let encoder = image::codecs::webp::WebPEncoder::new_lossless(&mut output);
                write(
                    encoder,
                    &metadata,
                    image.as_raw(),
                    width,
                    height,
                    ExtendedColorType::Rgba8,
                )?;
            }
            ("webp", Format::WebP)
        }
        _ => return Err("不支持的导出格式".into()),
    };
    // Preserve the original TIFF block, including private tags ImageIO does not expose.
    #[cfg(target_vendor = "apple")]
    if let Some(exif) = metadata
        .exif
        .as_ref()
        .filter(|v| v.len() <= metadata::MAX_METADATA_BYTES)
    {
        match container {
            Format::Png => {
                let at = container::png_chunks(&output)
                    .next()
                    .ok_or("缺少 PNG 文件头")?
                    .range
                    .end;
                // ImageIO can add its own eXIf chunk even when given only pixels.
                let slot = container::png_chunks(&output)
                    .find(|chunk| &chunk.kind == b"eXIf")
                    .map_or(at..at, |chunk| chunk.range);
                output.splice(slot, container::png_chunk(b"eXIf", exif));
            }
            Format::Jpeg => {
                let mut segment = vec![0xff, 0xe1];
                segment.extend_from_slice(&((exif.len() + 8) as u16).to_be_bytes());
                segment.extend_from_slice(b"Exif\0\0");
                segment.extend_from_slice(exif);
                let mut slot = 2..2;
                for (id, range) in container::jpeg_apps(&output) {
                    if id == 0xe1 && output[range.start + 4..range.end].starts_with(b"Exif\0\0") {
                        slot = range;
                        break;
                    }
                    if id == 0xe0 {
                        slot = range.end..range.end;
                    }
                }
                output.splice(slot, segment);
            }
            _ => {}
        }
    }
    splice_passthrough(&metadata, &mut output, container);
    Ok(Encoded {
        extension,
        bytes: output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn updates_only_a_real_inline_orientation() {
        let mut exif = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        assert!(set_orientation(&mut exif, 1));
        assert_eq!(&exif[18..20], b"\0\x01");
        exif[17] = 2;
        let before = exif.clone();
        assert!(!set_orientation(&mut exif, 6));
        assert_eq!(exif, before);
    }

    #[test]
    fn png_export_copies_text_and_changes_only_the_exported_orientation() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.png");
        let copy = dir.path().join("copy.png");
        let mut data = container::PNG_SIGNATURE.to_vec();
        data.extend(container::png_chunk(
            b"eXIf",
            b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0",
        ));
        data.extend(container::png_chunk(b"tEXt", b"parameters\0fox"));
        data.extend(container::png_chunk(b"IEND", &[]));
        std::fs::write(&source, &data).unwrap();
        let pixels = RgbaImage::from_pixel(2, 1, image::Rgba([24, 36, 48, 255]));
        let result = encode(
            &pixels,
            "png",
            95,
            Some((&source, Orientation::NoTransforms)),
        )
        .unwrap();
        std::fs::write(&copy, result.bytes()).unwrap();
        let fields = crate::info(&copy);
        assert_eq!(
            container::png_chunks(result.bytes())
                .filter(|c| &c.kind == b"eXIf")
                .count(),
            1
        );
        assert_eq!(fields.exif[0].value, "正常");
        assert_eq!(fields.sections[0].text, "fox");
        assert_eq!(std::fs::read(&source).unwrap(), data);
        assert_eq!(crate::info(&source).exif[0].value, "顺时针 90°");
        assert_eq!(crate::items(&copy).unwrap()[0].upright_size(), (2, 1));
        for format in ["jpeg", "webp"] {
            let result =
                encode(&pixels, format, 95, Some((&source, Orientation::Rotate90))).unwrap();
            if format == "jpeg" {
                assert_eq!(
                    container::jpeg_apps(result.bytes())
                        .filter(|(id, range)| *id == 0xe1
                            && result.bytes()[range.start + 4..range.end].starts_with(b"Exif\0\0"))
                        .count(),
                    1
                );
            }
            std::fs::write(&copy, result.bytes()).unwrap();
            let info = crate::info(&copy);
            assert_eq!(
                info.exif.first().map(|f| f.value.as_str()),
                Some("顺时针 90°"),
                "{format}"
            );
            assert!(info.sections.is_empty());
        }
    }
}
